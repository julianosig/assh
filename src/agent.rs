//! Per-user, detached PTY owner. SSH bridges attach to its private Unix socket.
use crate::i18n;
use crate::remote::ssh::safe_text;
use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};

const LIMIT: usize = 1024 * 1024;
/// Input frames that may wait for a shell that is not reading: with frames
/// of at most [`LIMIT`], a bound on the memory it can take.
const INPUT_FRAMES: usize = 16;
const HISTORY_LIMIT: usize = 16 * 1024 * 1024;
/// How often a terminal larger than its shell is drawn again at most: the
/// output of a burst within it is shown at once.
const FRAME: Duration = Duration::from_millis(20);

#[derive(Deserialize, Serialize)]
pub struct Attach {
    pub name: String,
    pub rows: u16,
    pub cols: u16,
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What `agent list` and `agent kill` print on stderr, with exit code 1, when
/// no daemon is running. Clients match this exact text to tell a stopped
/// daemon from a failure, so it is part of the protocol with installed
/// agents: never translate or reword it.
pub const UNAVAILABLE: &str = "Agente indisponível";

pub fn runtime(path: Option<PathBuf>) -> Result<PathBuf> {
    let path = path.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("assh-{}", crate::platform::effective_uid()))
    });
    match fs::create_dir(&path) {
        Ok(()) => fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_dir()
        || metadata.uid() != crate::platform::effective_uid()
        || metadata.mode() & 0o077 != 0
    {
        // Control characters are dropped so that a path cannot put a line of
        // its own choosing, such as `UNAVAILABLE`, on stderr.
        bail!((i18n::t().msg.runtime_not_private)(&safe_text(
            &path.display().to_string()
        )));
    }
    Ok(path)
}

pub fn write_frame(writer: &mut impl Write, tag: u8, data: &[u8]) -> Result<()> {
    if data.len() > LIMIT {
        bail!(i18n::t().msg.frame_too_large);
    }
    writer.write_all(&[tag])?;
    writer.write_all(&(data.len() as u32).to_be_bytes())?;
    writer.write_all(data)?;
    writer.flush()?;
    Ok(())
}
pub fn read_frame(reader: &mut impl Read) -> Result<(u8, Vec<u8>)> {
    let mut header = [0; 5];
    reader.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header[1..].try_into()?) as usize;
    if len > LIMIT {
        bail!(i18n::t().msg.frame_too_large);
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes)?;
    Ok((header[0], bytes))
}

struct RemoteSession {
    master: Box<dyn MasterPty + Send>,
    /// Keys for the shell, written by a thread of their own: a shell that
    /// stops reading them must not hold the lock its output needs.
    input: SyncSender<Vec<u8>>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    pid: Option<u32>,
    parser: vt100::Parser<Passed>,
    history: Vec<u8>,
    truncated: bool,
    clients: Vec<Client>,
    ended: bool,
    /// The PTY's size now, as rows and columns: see [`RemoteSession::fit`].
    size: (u16, u16),
    /// Whether the screen changed since the terminals larger than the
    /// shell were last drawn: see [`RemoteSession::draw`].
    changed: bool,
}
/// A terminal attached to a shell.
struct Client {
    id: u64,
    output: SyncSender<Vec<u8>>,
    /// Its size, as rows and columns.
    size: (u16, u16),
    /// What it shows, when it is larger than the shell: the screen as it
    /// was last drawn on it. A terminal the shell's size gets the shell's
    /// output as it comes instead.
    drawn: Option<vt100::Screen>,
}
impl RemoteSession {
    fn resize(&mut self, (rows, cols): (u16, u16)) -> Result<()> {
        self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        self.parser
            .screen_mut()
            .set_size(rows.try_into()?, cols.try_into()?);
        self.size = (rows, cols);
        Ok(())
    }
    /// Gives the PTY the fewest rows and the fewest columns of the
    /// terminals attached, as zellij does, so that each of them shows all
    /// of it and typing on one never resizes it. With none attached it
    /// keeps its size; a resize that fails keeps the old one until the next
    /// change. After a change every terminal is drawn again from the screen
    /// as it is now, as each was drawing the old size its own way.
    fn fit(&mut self) {
        loop {
            let Some(rows) = self.clients.iter().map(|client| client.size.0).min() else {
                return;
            };
            let cols = self
                .clients
                .iter()
                .map(|client| client.size.1)
                .min()
                .unwrap_or(self.size.1);
            let resized = (rows, cols) != self.size && self.resize((rows, cols)).is_ok();
            // Sent under the lock the shell's output takes, so it comes
            // before whatever the shell draws at the new size. CAN and ST
            // first end any sequence a terminal was in the middle of, so
            // that the redraw is not read as part of it.
            let mut redraw = b"\x18\x1b\\\x1b[2J\x1b[H".to_vec();
            redraw.extend(render(self.parser.screen(), None));
            if resized {
                // A terminal that attaches later replays it with the rest.
                self.keep(&redraw);
            }
            // A terminal is drawn whole when the size changed, each having
            // drawn the old one its own way, and when it starts being drawn
            // from the screen. It takes the output as it comes again with a
            // new size, which the shell's programs draw anew, margins and
            // all, as the redraw cannot set those; on the alternate screen,
            // only once the program leaves it (see `draw`), as the main one
            // it would go back to was never drawn on it. One that cannot
            // take it is dropped, as for output; the size may then change
            // again.
            let before = self.clients.len();
            let (size, screen) = (self.size, self.parser.screen());
            self.clients.retain_mut(|client| {
                let drawn = client.size != size
                    || client.drawn.is_some() && (!resized || screen.alternate_screen());
                if !resized && drawn == client.drawn.is_some() {
                    return true;
                }
                // One drawn on the other screen than the shell's goes over
                // to it first, as the redraw does not change screens.
                let mut sent = screen_change(client.drawn.as_ref(), screen).to_vec();
                sent.extend(&redraw);
                client.drawn = drawn.then(|| screen.clone());
                client.output.try_send(sent).is_ok()
            });
            if self.clients.len() == before {
                return;
            }
        }
    }
    /// Brings every terminal larger than the shell up to its screen, with
    /// what changed since it was last drawn, as tmux and zellij draw a
    /// pane on each client. The shell's output as it comes is meant for a
    /// terminal of its size: on a larger one, what it scrolls, clears or
    /// moves relative to the bottom lands elsewhere.
    fn draw(&mut self) {
        self.changed = false;
        if self.clients.iter().all(|client| client.drawn.is_none()) {
            return;
        }
        let (size, screen) = (self.size, self.parser.screen());
        let before = self.clients.len();
        self.clients.retain_mut(|client| {
            let Some(drawn) = &mut client.drawn else {
                return true;
            };
            let diff = render(screen, Some(drawn));
            if diff.is_empty() {
                return true;
            }
            // One that cannot keep up is dropped, as for output.
            if client.output.try_send(diff).is_err() {
                return false;
            }
            // One of the shell's size that waited for the program to leave
            // the alternate screen has just had the main one drawn whole.
            let left = drawn.alternate_screen() && !screen.alternate_screen();
            client.drawn = (client.size != size || !left).then(|| screen.clone());
            true
        });
        if self.clients.len() != before {
            self.fit();
        }
    }
    /// Passes on to the terminals drawn from the screen what the shell
    /// sent that the screen keeps no trace of: the terminal's own modes and
    /// what is copied to the clipboard go to each of them, and, with no terminal getting the output as it
    /// comes, the questions to one, whose answer goes back as typed, and
    /// where the cursor is is answered here. They are drawn first, so that
    /// what is asked about is what they show.
    fn pass_on(&mut self) {
        let mut passed = std::mem::take(self.parser.callbacks_mut());
        passed.modes.append(&mut passed.copies);
        // Those drawn before this read: drawing it may take one back to the
        // output as it comes, but only from the next read.
        let drawn: Vec<u64> = self
            .clients
            .iter()
            .filter(|client| client.drawn.is_some())
            .map(|client| client.id)
            .collect();
        let raw = drawn.len() < self.clients.len();
        if passed.modes.is_empty()
            && (raw || passed.queries.is_empty() && passed.answers.is_empty())
        {
            return;
        }
        self.draw();
        if !raw && !passed.answers.is_empty() {
            // Dropped if the shell's input is full, as no terminal would
            // answer it either.
            let _ = self.input.try_send(passed.answers);
        }
        let before = self.clients.len();
        let mut oldest = true;
        self.clients.retain(|client| {
            if !drawn.contains(&client.id) {
                return true;
            }
            let mut sent = passed.modes.clone();
            // The one on the shell longest answers, so that one answer comes.
            if !raw && std::mem::take(&mut oldest) {
                sent.extend(&passed.queries);
            }
            sent.is_empty() || client.output.try_send(sent).is_ok()
        });
        if self.clients.len() != before {
            self.fit();
        }
    }
    /// Keeps `bytes` in the history a terminal that attaches replays, as
    /// long as it fits; past that, the screen alone is replayed.
    fn keep(&mut self, bytes: &[u8]) {
        if self.truncated {
            return;
        }
        if self.history.len() + bytes.len() <= HISTORY_LIMIT {
            self.history.extend_from_slice(bytes);
        } else {
            self.history.clear();
            self.truncated = true;
        }
    }
}
/// What the shell's programs send the terminal that its screen keeps no
/// trace of, collected while its output is read: see
/// [`RemoteSession::pass_on`].
#[derive(Default)]
struct Passed {
    /// Questions for the terminal (which terminal it is, its colours, its
    /// modes), whose answers come back as typed.
    queries: Vec<u8>,
    /// Modes of the terminal itself: the kitty keyboard's and focus
    /// reports.
    modes: Vec<u8>,
    /// Answers the agent gives itself, from the screen when asked: where
    /// the cursor is, wherever the terminal draws it.
    answers: Vec<u8>,
    /// Text a program copies to the clipboard (OSC 52), up to [`LIMIT`].
    copies: Vec<u8>,
}
/// The most bytes kept of each from one read of the output.
const PASSED_LIMIT: usize = 4096;
impl vt100::Callbacks for Passed {
    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, kind: &[u8], data: &[u8]) {
        // Both checked by the parser: selection letters and base64.
        let copy = [b"\x1b]52;", kind, b";", data, b"\x1b\\"].concat();
        if self.copies.len() + copy.len() <= LIMIT {
            self.copies.extend(copy);
        }
    }
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        last: char,
    ) {
        let (list, params): (&mut Vec<u8>, &[&[u16]]) = match (first, second, last, params) {
            (None, None, 'n', [[5]]) => {
                keep(&mut self.answers, b"\x1b[0n");
                return;
            }
            (None, None, 'n', [[6]]) => {
                // Past the last column, waiting to wrap, it is still on it.
                let (row, col) = screen.cursor_position();
                let col = col.min(screen.size().1.get() - 1);
                let answer = format!("\x1b[{};{}R", row + 1, col + 1);
                keep(&mut self.answers, answer.as_bytes());
                return;
            }
            // Device attributes, the kitty keyboard's flags, the
            // terminal's version, mode reports.
            (None | Some(b'>' | b'='), None, 'c', _)
            | (Some(b'?'), None, 'u' | 'n', _)
            | (Some(b'>'), None, 'q', _)
            | (Some(b'$'), None, 'p', _)
            | (Some(b'?'), Some(b'$'), 'p', _) => (&mut self.queries, params),
            // The kitty keyboard's flags pushed, popped or set.
            (Some(b'>' | b'<' | b'='), None, 'u', _) => (&mut self.modes, params),
            // Focus reports, among modes the screen does not keep.
            (Some(b'?'), None, 'h' | 'l', _) if params.contains(&&[1004][..]) => {
                (&mut self.modes, &[&[1004][..]][..])
            }
            _ => return,
        };
        let marks = |range: std::ops::RangeInclusive<u8>| -> String {
            [first, second]
                .into_iter()
                .flatten()
                .filter(|byte| range.contains(byte))
                .map(char::from)
                .collect()
        };
        // A lone 0 is what no parameter means.
        let params = match params {
            [[0]] => String::new(),
            params => params
                .iter()
                .map(|param| {
                    param
                        .iter()
                        .map(u16::to_string)
                        .collect::<Vec<_>>()
                        .join(":")
                })
                .collect::<Vec<_>>()
                .join(";"),
        };
        // Private marks such as `?` come before the parameters, the others
        // such as `$` after them.
        let sequence = format!(
            "\x1b[{}{params}{}{last}",
            marks(0x3c..=0x3f),
            marks(0x20..=0x2f)
        );
        keep(list, sequence.as_bytes());
    }
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        // A color asked for: `OSC 11 ; ?` for the background, `OSC 4 ; n ; ?`
        // for one of the palette.
        let [number, rest @ .., b"?"] = params else {
            return;
        };
        let color = matches!(*number, b"4" | b"10" | b"11" | b"12");
        if !color
            || !rest
                .iter()
                .all(|param| param.iter().all(u8::is_ascii_digit))
        {
            return;
        }
        let mut query = b"\x1b]".to_vec();
        query.extend(params.join(&b';'));
        query.extend(b"\x1b\\");
        keep(&mut self.queries, &query);
    }
}
/// Adds `sequence` to `list` while it stays within [`PASSED_LIMIT`].
fn keep(list: &mut Vec<u8>, sequence: &[u8]) {
    if list.len() + sequence.len() <= PASSED_LIMIT {
        list.extend_from_slice(sequence);
    }
}
/// What takes a terminal that shows `shown` to the screen, main or
/// alternate, that `screen` is on: nothing for one that is on it already
/// or that takes the output as it comes, which changes screens with it.
fn screen_change(shown: Option<&vt100::Screen>, screen: &vt100::Screen) -> &'static [u8] {
    match shown {
        Some(shown) if shown.alternate_screen() != screen.alternate_screen() => {
            if screen.alternate_screen() {
                b"\x1b[?1049h"
            } else {
                b"\x1b[?1049l"
            }
        }
        _ => b"",
    }
}
/// The screen drawn on a terminal larger than the shell: from nothing, or
/// with what changed since `before`. Every row is placed where it goes,
/// as one the shell's width wraps would go on beside it on a wider
/// terminal. Empty when nothing changed.
fn render(screen: &vt100::Screen, before: Option<&vt100::Screen>) -> Vec<u8> {
    use std::fmt::Write as _;
    // The terminal changes screens with the shell's, so that one taking the
    // output as it comes again is on the screen the program leaves.
    let change = screen_change(before, screen);
    if !change.is_empty() {
        let mut out = change.to_vec();
        out.extend(render(screen, None));
        return out;
    }
    let (rows, cols) = screen.size();
    let blank;
    let (before, modes, mut out) = match before {
        Some(before) => (before, screen.input_mode_diff(before), String::new()),
        None => {
            blank = vt100::Parser::new(rows, cols, 0);
            let modes = screen.input_mode_formatted();
            // Origin mode and margins left by the history it replayed would
            // move the rows placed below.
            let start = "\x1b[?25l\x1b[?6l\x1b[r\x1b[0m\x1b[2J";
            (blank.screen(), modes, String::from(start))
        }
    };
    for (row, line) in screen.rows_diff(before, 0, cols.get()).enumerate() {
        if line.is_empty() {
            continue;
        }
        if out.is_empty() {
            // Hidden while it moves; the cursor's state below sets it.
            out.push_str("\x1b[?25l");
        }
        let _ = write!(out, "\x1b[0m\x1b[{};1H{line}", row + 1);
    }
    let attributes = screen.attributes_formatted();
    if out.is_empty()
        && modes.is_empty()
        && screen.cursor_position() == before.cursor_position()
        && screen.hide_cursor() == before.hide_cursor()
        && attributes == before.attributes_formatted()
    {
        return vec![];
    }
    out.push_str(&modes);
    // The cursor's state may draw the last column again, with no
    // attributes; the screen's own come after it.
    out.push_str("\x1b[0m");
    out.push_str(&screen.cursor_state_formatted());
    out.push_str(&attributes);
    out.into_bytes()
}
impl Drop for RemoteSession {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
type Sessions = Arc<Mutex<HashMap<String, Arc<Mutex<RemoteSession>>>>>;

fn spawn(spec: &Attach) -> Result<Arc<Mutex<RemoteSession>>> {
    if !valid_name(&spec.name) {
        bail!(i18n::t().msg.session_name_invalid);
    }
    let rows = spec.rows.clamp(1, 500);
    let cols = spec.cols.clamp(1, 1000);
    let pair = portable_pty::native_pty_system().openpty(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let mut command = CommandBuilder::new(shell);
    command.arg("-l");
    command.env(
        "TERM",
        std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into()),
    );
    command.env("ASSH_SESSION", &spec.name);
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    // At most this many frames wait for a shell that reads no input; past
    // that the connection typing waits too, and nothing else does.
    let (input, keys) = mpsc::sync_channel::<Vec<u8>>(INPUT_FRAMES);
    thread::spawn(move || {
        for bytes in keys {
            if writer
                .write_all(&bytes)
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
    let child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let session = Arc::new(Mutex::new(RemoteSession {
        master: pair.master,
        input,
        pid: child.process_id(),
        child: Some(child),
        // No scrollback: the history replays the lines gone, and the screen
        // is copied for each terminal drawn from it.
        parser: vt100::Parser::new_with_callbacks(
            rows.try_into()?,
            cols.try_into()?,
            0,
            Passed::default(),
        ),
        history: vec![],
        truncated: false,
        clients: vec![],
        ended: false,
        size: (rows, cols),
        changed: false,
    }));
    // Wakes the thread drawing the terminals larger than the shell.
    let wake = Arc::new(Condvar::new());
    let output = session.clone();
    let woken = wake.clone();
    thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let Ok(mut state) = output.lock() else { return };
            state.parser.process(&buf[..n]);
            state.keep(&buf[..n]);
            // A terminal drawn whole with this read takes the output as it
            // comes from the next one.
            let raw: Vec<u64> = state
                .clients
                .iter()
                .filter(|client| client.drawn.is_none())
                .map(|client| client.id)
                .collect();
            state.pass_on();
            if !state.changed && state.clients.iter().any(|client| client.drawn.is_some()) {
                state.changed = true;
                woken.notify_one();
            }
            // A stalled client is disconnected instead of blocking every PTY or losing bytes.
            let before = state.clients.len();
            state.clients.retain(|client| {
                !raw.contains(&client.id) || client.output.try_send(buf[..n].to_vec()).is_ok()
            });
            // Its size no longer holds the others back.
            if state.clients.len() != before {
                state.fit();
            }
        }
        let child = if let Ok(mut state) = output.lock() {
            // What the shell printed last is shown before it ends.
            state.draw();
            state.ended = true;
            state.clients.clear();
            woken.notify_one();
            state.child.take()
        } else {
            None
        };
        if let Some(mut child) = child {
            let _ = child.wait();
        }
    });
    let drawing = session.clone();
    thread::spawn(move || {
        let Ok(mut state) = drawing.lock() else {
            return;
        };
        loop {
            while !state.changed && !state.ended {
                let Ok(next) = wake.wait(state) else { return };
                state = next;
            }
            if state.ended {
                return;
            }
            // What the shell prints within a frame is drawn once.
            drop(state);
            thread::sleep(FRAME);
            let Ok(next) = drawing.lock() else { return };
            state = next;
            state.draw();
        }
    });
    Ok(session)
}

fn handle(mut socket: UnixStream, sessions: Sessions) -> Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    let (tag, bytes) = read_frame(&mut socket)?;
    if tag == b'l' {
        let states = sessions.lock().unwrap();
        let list: Vec<_>=states.iter().map(|(name,s)| {let s=s.lock().unwrap(); serde_json::json!({"name":name,"pid":s.pid,"ended":s.ended,"clients":s.clients.len(),"connections":s.clients.iter().map(|client|client.id).collect::<Vec<_>>()})}).collect();
        socket.write_all(&serde_json::to_vec(&list)?)?;
        return Ok(());
    }
    if tag == b'k' {
        let name = String::from_utf8(bytes)?;
        let session = sessions.lock().unwrap().remove(&name);
        if let Some(session) = session {
            let child = {
                let mut s = session.lock().unwrap();
                s.ended = true;
                s.clients.clear();
                s.child.take()
            };
            if let Some(mut child) = child {
                child.kill()?;
                let _ = child.wait();
            }
        }
        return Ok(());
    }
    if tag != b'a' {
        bail!(i18n::t().msg.protocol_invalid);
    }
    let spec: Attach = serde_json::from_slice(&bytes)?;
    if !valid_name(&spec.name) {
        bail!(i18n::t().msg.name_invalid);
    }
    let session = {
        let mut sessions = sessions.lock().unwrap();
        if !sessions.contains_key(&spec.name) {
            sessions.insert(spec.name.clone(), spawn(&spec)?);
        }
        sessions[&spec.name].clone()
    };
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(256);
    // This terminal's size, which the shell's size takes into account.
    let own = (spec.rows.clamp(1, 500), spec.cols.clamp(1, 1000));
    {
        let mut state = session.lock().unwrap();
        if state.ended {
            return Ok(());
        }
        let mut snapshot = b"\x1b[2J\x1b[H".to_vec();
        if state.truncated {
            snapshot.extend(state.parser.screen().state_formatted().as_bytes());
        } else {
            snapshot.extend(&state.history);
        }
        tx.send(snapshot)?;
        state.clients.push(Client {
            id,
            output: tx,
            size: own,
            drawn: None,
        });
        state.fit();
    }
    struct Subscription {
        session: Arc<Mutex<RemoteSession>>,
        id: u64,
    }
    impl Drop for Subscription {
        fn drop(&mut self) {
            if let Ok(mut session) = self.session.lock() {
                session.clients.retain(|client| client.id != self.id);
                // The shell grows back when a smaller terminal leaves.
                session.fit();
            }
        }
    }
    let _subscription = Subscription {
        session: session.clone(),
        id,
    };
    socket.set_read_timeout(None)?;
    let mut writer = socket.try_clone()?;
    writer.set_write_timeout(Some(Duration::from_secs(10)))?;
    thread::spawn(move || {
        for bytes in rx {
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = writer.shutdown(std::net::Shutdown::Both);
    });
    while let Ok((tag, bytes)) = read_frame(&mut socket) {
        let mut state = session.lock().unwrap();
        match tag {
            b'i' => {
                // Sent once the lock is released: waiting for a shell that
                // reads no input holds up only this connection.
                let input = state.input.clone();
                drop(state);
                if input.send(bytes).is_err() {
                    break;
                }
            }
            b'r' if bytes.len() == 4 => {
                let rows = u16::from_be_bytes(bytes[..2].try_into()?).clamp(1, 500);
                let cols = u16::from_be_bytes(bytes[2..].try_into()?).clamp(1, 1000);
                // One that was disconnected for stalling counts no more.
                if let Some(client) = state.clients.iter_mut().find(|client| client.id == id) {
                    client.size = (rows, cols);
                }
                state.fit();
            }
            _ => bail!(i18n::t().msg.input_frame_invalid),
        }
    }
    Ok(())
}

pub fn serve(dir: &Path) -> Result<()> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(dir.join("agent.lock"))?;
    lock.try_lock().context(i18n::t().msg.agent_running)?;
    fs::write(dir.join("agent.pid"), std::process::id().to_string())?;
    let path = dir.join("agent.sock");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let sessions: Sessions = Arc::new(Mutex::new(HashMap::new()));
    for socket in listener.incoming() {
        let sessions = sessions.clone();
        if let Ok(socket) = socket {
            thread::spawn(move || {
                if let Err(e) = handle(socket, sessions) {
                    eprintln!("agent: {e:#}");
                }
            });
        }
    }
    Ok(())
}

fn connect(dir: &Path) -> Result<UnixStream> {
    if let Ok(socket) = UnixStream::connect(dir.join("agent.sock")) {
        return Ok(socket);
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join("agent.log"))?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["agent", "--runtime"])
        .arg(dir)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    // setsid detaches from the SSH controlling terminal without root or a service manager.
    // SAFETY: the closure runs between fork and exec and only calls setsid,
    // which is async-signal-safe, without allocating.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    for _ in 0..100 {
        if let Ok(socket) = UnixStream::connect(dir.join("agent.sock")) {
            return Ok(socket);
        }
        thread::sleep(Duration::from_millis(30));
    }
    bail!((i18n::t().msg.agent_not_started)(&safe_text(
        &dir.join("agent.log").display().to_string()
    )))
}

pub fn query(dir: &Path, tag: u8, name: &str) -> Result<()> {
    let mut socket = UnixStream::connect(dir.join("agent.sock")).context(UNAVAILABLE)?;
    write_frame(&mut socket, tag, name.as_bytes())?;
    std::io::copy(&mut socket, &mut std::io::stdout())?;
    Ok(())
}

/// The process id of the shell of session `name`, while it lives, as the
/// running daemon lists it. With no daemon, or none that answers, there is
/// none.
pub fn shell_pid(dir: &Path, name: &str) -> Option<u32> {
    let mut socket = UnixStream::connect(dir.join("agent.sock")).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write_frame(&mut socket, b'l', b"").ok()?;
    let mut reply = Vec::new();
    socket.take(LIMIT as u64).read_to_end(&mut reply).ok()?;
    shell_in_list(&reply, name)
}

/// The pid of the live session `name` in the daemon's `l` reply. One that
/// ended may have left a pid another process now has.
fn shell_in_list(reply: &[u8], name: &str) -> Option<u32> {
    #[derive(Deserialize)]
    struct Listed {
        name: String,
        pid: Option<u32>,
        #[serde(default)]
        ended: bool,
    }
    serde_json::from_slice::<Vec<Listed>>(reply)
        .ok()?
        .into_iter()
        .find(|listed| listed.name == name && !listed.ended)?
        .pid
}

/// An `r` frame's body: rows, then columns, from crossterm's (columns,
/// rows).
fn size_frame((cols, rows): (u16, u16)) -> Vec<u8> {
    let mut data = rows.to_be_bytes().to_vec();
    data.extend(cols.to_be_bytes());
    data
}

pub fn attach(dir: &Path, name: String) -> Result<()> {
    let mut socket = connect(dir)?;
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    write_frame(
        &mut socket,
        b'a',
        &serde_json::to_vec(&Attach { name, rows, cols })?,
    )?;
    // Also apply the initial dimensions when attaching to an older running daemon.
    write_frame(&mut socket, b'r', &size_frame((cols, rows)))?;
    crossterm::terminal::enable_raw_mode()?;
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
    let _guard = Guard;
    // The socket and the size last sent on it. A size is read and sent
    // under one lock, so an older reading never follows a newer one.
    let link = Arc::new(Mutex::new((socket.try_clone()?, (cols, rows))));
    let resize = link.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(100));
            let mut link = resize.lock().unwrap();
            let Ok(now) = crossterm::terminal::size() else {
                continue;
            };
            if now != link.1 {
                link.1 = now;
                if write_frame(&mut link.0, b'r', &size_frame(now)).is_err() {
                    break;
                }
            }
        }
    });
    let input = link;
    thread::spawn(move || {
        let mut buf = [0; 8192];
        let mut stdin = std::io::stdin().lock();
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
            // A new size goes ahead of the keys typed after it. Sent only
            // when it changed: a daemon that started before 0.1.2 resizes
            // on every size it gets, and two terminals sharing a shell
            // would take turns resizing it with each key.
            let mut link = input.lock().unwrap();
            let now = crossterm::terminal::size().unwrap_or(link.1);
            if now != link.1 {
                link.1 = now;
                if write_frame(&mut link.0, b'r', &size_frame(now)).is_err() {
                    break;
                }
            }
            if write_frame(&mut link.0, b'i', &buf[..n]).is_err() {
                break;
            }
        }
        let _ = input.lock().unwrap().0.shutdown(std::net::Shutdown::Both);
    });
    let mut stdout = std::io::stdout().lock();
    let mut buf = [0; 8192];
    loop {
        let n = socket.read(&mut buf)?;
        if n == 0 {
            break;
        }
        stdout.write_all(&buf[..n])?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A terminal drawn on one screen goes over to the other with the
    /// shell, whether it is drawn next by a diff or whole after a resize;
    /// one on the shell's screen, or taking the output as it comes, stays.
    #[test]
    fn a_drawn_terminal_changes_screens_with_the_shell() {
        let mut main = vt100::Parser::new(5.try_into().unwrap(), 20.try_into().unwrap(), 0);
        main.process(b"main");
        let mut alternate = vt100::Parser::new(5.try_into().unwrap(), 20.try_into().unwrap(), 0);
        alternate.process(b"\x1b[?1049halternate");
        let (main, alternate) = (main.screen(), alternate.screen());
        assert_eq!(screen_change(Some(main), alternate), b"\x1b[?1049h");
        assert_eq!(screen_change(Some(alternate), main), b"\x1b[?1049l");
        assert_eq!(screen_change(Some(alternate), alternate), b"");
        assert_eq!(screen_change(None, alternate), b"");
        // A diff across screens is a change of screens and a whole redraw.
        let diff = render(alternate, Some(main));
        assert!(diff.starts_with(b"\x1b[?1049h\x1b[?25l\x1b[?6l\x1b[r\x1b[0m\x1b[2J"));
        let mut shown = vt100::Parser::new(5.try_into().unwrap(), 20.try_into().unwrap(), 0);
        shown.process(&render(main, None));
        shown.process(&diff);
        assert!(shown.screen().alternate_screen());
        assert_eq!(shown.screen().contents(), alternate.contents());
    }
    #[test]
    fn oversized_frames_are_rejected_before_allocation() {
        let mut frame = vec![b'i'];
        frame.extend(((LIMIT + 1) as u32).to_be_bytes());
        assert!(read_frame(&mut &frame[..]).is_err());
    }
    #[test]
    fn private_runtime_and_valid_names() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("agent");
        runtime(Some(path.clone())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(runtime(Some(path)).is_err());
        assert!(!valid_name("../../oops"));
    }
    #[test]
    fn only_a_live_session_gives_its_shell() {
        let reply = br#"[{"name":"old","pid":7,"ended":true,"clients":0},{"name":"work","pid":42,"ended":false,"clients":1}]"#;
        assert_eq!(shell_in_list(reply, "work"), Some(42));
        assert_eq!(shell_in_list(reply, "old"), None);
        assert_eq!(shell_in_list(reply, "other"), None);
        assert_eq!(shell_in_list(b"not json", "work"), None);
    }
}
