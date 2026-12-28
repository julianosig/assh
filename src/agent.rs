//! Per-user, detached PTY owner. SSH bridges attach to its private Unix socket.
use crate::i18n;
use crate::remote::ssh::safe_text;
use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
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
    time::{Duration, Instant},
};

const LIMIT: usize = 1024 * 1024;
/// Input frames that may wait for a shell that is not reading: with frames
/// of at most [`LIMIT`], a bound on the memory it can take.
const INPUT_FRAMES: usize = 16;
/// The lines kept for a terminal that attaches, the newest: at most this
/// many, and at most [`HISTORY_BYTES`].
const HISTORY_LINES: usize = 5000;
const HISTORY_BYTES: usize = 1024 * 1024;
/// How often a terminal larger than its shell is drawn again at most: the
/// output of a burst within it is shown at once.
const FRAME: Duration = Duration::from_millis(20);
/// How long a shell that ended waits for a terminal that fell behind to
/// take its last screen.
const FINAL_WAIT: Duration = Duration::from_secs(1);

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
    /// The lines gone off the top of the main screen, formatted, for a
    /// terminal that attaches: see [`RemoteSession::collect`].
    history: VecDeque<String>,
    history_bytes: usize,
    /// How many lines ever went to the history: each terminal knows up to
    /// which of them it has (see [`Client::lines`]).
    scrolled: u64,
    /// What the screen does not tell of the output: see [`Stream`].
    stream: Stream,
    clients: Vec<Client>,
    ended: bool,
    /// The PTY's size now, as rows and columns: see [`RemoteSession::fit`].
    size: (u16, u16),
    /// Whether the screen changed since the terminals larger than the
    /// shell were last drawn, or one fell behind: see
    /// [`RemoteSession::draw`].
    changed: bool,
    /// Wakes the thread that draws them: see [`RemoteSession::changed`].
    wake: Arc<Condvar>,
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
    /// Whether it fell behind: its queue was full, so it gets nothing more
    /// until it can take the screen drawn whole (see `draw`), as tmux and
    /// zellij redraw a client that could not keep up instead of dropping
    /// it. One that stops reading for long is disconnected by its writer.
    stale: bool,
    /// Up to which of the lines gone to the history (see
    /// [`RemoteSession::scrolled`]) it has in its scrollback.
    lines: u64,
}
impl Client {
    /// Sends it `bytes`, unless it fell behind or does now.
    fn send(&mut self, bytes: Vec<u8>) {
        if !self.stale {
            self.stale = self.output.try_send(bytes).is_err();
        }
    }
}
impl RemoteSession {
    /// Has the terminals drawn again within a frame.
    fn changed(&mut self) {
        if !self.changed {
            self.changed = true;
            self.wake.notify_one();
        }
    }
    fn resize(&mut self, (rows, cols): (u16, u16)) -> Result<()> {
        self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        // Rows a smaller size pushes off go to the history too.
        self.parser.set_size(rows.try_into()?, cols.try_into()?);
        self.stream.resized();
        self.size = (rows, cols);
        self.collect();
        Ok(())
    }
    /// Gives the PTY the fewest rows and the fewest columns of the
    /// terminals attached, as zellij does, so that each of them shows all
    /// of it and typing on one never resizes it. With none attached it
    /// keeps its size; a resize that fails keeps the old one until the next
    /// change. After a change every terminal is drawn again from the screen
    /// as it is now, as each was drawing the old size its own way.
    fn fit(&mut self) {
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
        // Sent under the lock the shell's output takes, so it comes before
        // whatever the shell draws at the new size. CAN and ST first end
        // any sequence a terminal was in the middle of, so that the redraw
        // is not read as part of it.
        let mut redraw = b"\x18\x1b\\\x1b[2J\x1b[H".to_vec();
        redraw.extend(render(self.parser.screen(), None));
        // A terminal is drawn whole when the size changed, each having drawn
        // the old one its own way, and when it starts being drawn from the
        // screen. It takes the output as it comes again with a new size,
        // which the shell's programs draw anew, margins and all, as the
        // redraw cannot set those; on the alternate screen, only once the
        // program leaves it (see `draw`), as the main one it would go back
        // to was never drawn on it (see `draw` for both). One that fell
        // behind is drawn whole when it catches up.
        let (size, screen) = (self.size, self.parser.screen());
        // Nor while the shell's output so far ends inside a sequence or a
        // character, which the rest of would come apart from it.
        let rest = self.stream.at_rest();
        for client in self.clients.iter_mut().filter(|client| !client.stale) {
            let drawn = client.size != size
                || !rest
                || client.drawn.is_some() && (!resized || screen.alternate_screen());
            if !resized && drawn == client.drawn.is_some() {
                continue;
            }
            // One drawn on the other screen than the shell's goes over to
            // it first, as the redraw does not change screens.
            let mut sent = screen_change(client.drawn.as_ref(), screen).to_vec();
            sent.extend(&redraw);
            client.drawn = drawn.then(|| screen.clone());
            client.send(sent);
        }
        self.stalled();
    }
    /// Has one that just fell behind drawn whole once it can take it.
    fn stalled(&mut self) {
        if self.clients.iter().any(|client| client.stale) {
            self.changed();
        }
    }
    /// Brings every terminal larger than the shell up to its screen, with
    /// what changed since it was last drawn, as tmux and zellij draw a
    /// pane on each client. The shell's output as it comes is meant for a
    /// terminal of its size: on a larger one, what it scrolls, clears or
    /// moves relative to the bottom lands elsewhere.
    ///
    /// One that fell behind is drawn whole, with the terminal's modes and,
    /// to take the output as it comes, the margins, once it can take it:
    /// until then this runs every frame.
    ///
    /// A program updating its screen in one go (synchronized output,
    /// `?2026`) is drawn when it is done, or after [`SYNCHRONIZED`] at most,
    /// as terminals do, and each frame reaches the terminal in one go too.
    fn draw(&mut self) {
        self.changed = false;
        if self
            .stream
            .synchronized
            .is_some_and(|since| since.elapsed() < SYNCHRONIZED)
        {
            self.changed();
            return;
        }
        let Self {
            clients,
            parser,
            stream,
            size,
            history,
            scrolled,
            ..
        } = self;
        let (size, screen, scrolled) = (*size, parser.screen(), *scrolled);
        let history = history.make_contiguous();
        for client in clients.iter_mut() {
            // The lines gone off the screen since it was last drawn go to
            // its scrollback first, with the screen then drawn whole.
            let lines = since(history, scrolled, client.lines);
            let raw = takes_raw(client.size, size, screen, stream);
            let frame = if client.stale {
                let how = Whole {
                    shown: None,
                    rows: client.size.0,
                    lines,
                    modes: Some(&parser.callbacks().modes),
                    margins: raw.then(|| stream.margins(false)),
                };
                client.stale = false;
                whole(screen, how)
            } else if let Some(drawn) = &client.drawn {
                let how = Whole {
                    shown: Some(drawn),
                    rows: client.size.0,
                    lines,
                    modes: None,
                    // One of the shell's size goes back to the output as it
                    // comes once that can follow on what it shows.
                    margins: raw.then(|| stream.margins(false)),
                };
                if lines.is_empty() && !raw {
                    render(screen, Some(drawn))
                } else {
                    whole(screen, how)
                }
            } else {
                continue;
            };
            if !frame.is_empty() {
                client.send(synchronized(frame));
            }
            if !client.stale {
                client.drawn = (!raw).then(|| screen.clone());
                client.lines = scrolled;
            }
        }
        // One that fell behind is tried again in a frame.
        self.stalled();
    }
    /// Passes on to the terminals drawn from the screen what the shell
    /// sent that the screen keeps no trace of: the terminal's own modes and
    /// what is copied to the clipboard go to each of them, and, with no terminal getting the output as it
    /// comes, the questions to one, whose answer goes back as typed, and
    /// where the cursor is is answered here. They are drawn first, so that
    /// what is asked about is what they show.
    fn pass_on(&mut self) {
        let mut passed = self.collect();
        passed.modes.append(&mut passed.copies);
        // Those drawn before this read: drawing it may take one back to the
        // output as it comes, but only from the next read. One that fell
        // behind gets the modes when it catches up, and no question.
        let drawn: Vec<u64> = self
            .clients
            .iter()
            .filter(|client| client.drawn.is_some() && !client.stale)
            .map(|client| client.id)
            .collect();
        let raw = self
            .clients
            .iter()
            .any(|client| client.drawn.is_none() && !client.stale);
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
        let mut oldest = true;
        for client in &mut self.clients {
            if !drawn.contains(&client.id) {
                continue;
            }
            let mut sent = passed.modes.clone();
            // The one on the shell longest answers, so that one answer comes.
            if !raw && std::mem::take(&mut oldest) {
                sent.extend(&passed.queries);
            }
            if !sent.is_empty() {
                client.send(sent);
            }
        }
        self.stalled();
    }
    /// Takes what the parser collected since it was last asked: the lines
    /// gone off the top go to the history, the newest kept, and the rest
    /// is returned to be passed on.
    fn collect(&mut self) -> Events {
        let mut events = std::mem::take(&mut self.parser.callbacks_mut().events);
        for line in events.scrolled.drain(..) {
            self.scrolled += 1;
            self.history_bytes += line.len();
            self.history.push_back(line);
            while self.history.len() > HISTORY_LINES || self.history_bytes > HISTORY_BYTES {
                let Some(old) = self.history.pop_front() else {
                    break;
                };
                self.history_bytes -= old.len();
            }
        }
        events
    }
}
/// What the parser hands the agent beyond the screen: see
/// [`RemoteSession::collect`] and [`RemoteSession::pass_on`].
#[derive(Default)]
struct Passed {
    /// What it collected since it was last asked.
    events: Events,
    /// The terminal's modes the screen does not keep, as they stand.
    modes: Modes,
}
/// What the shell's programs send the terminal that its screen keeps no
/// trace of, collected while its output is read.
#[derive(Default)]
struct Events {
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
    /// The rows gone off the top of the main screen, formatted.
    scrolled: Vec<String>,
}
/// The terminal's modes a program set that the screen does not keep, for
/// a terminal that comes to the shell late or lost some of its output.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
struct Modes {
    /// Whether focus changes are reported (`?1004`).
    focus: bool,
    /// The kitty keyboard's stack of flags, the current last.
    kitty: Vec<u16>,
}
/// The most entries of the kitty keyboard's stack kept, as kitty keeps.
const KITTY_STACK: usize = 16;
impl Modes {
    /// Sets these modes on a terminal whose own are not known.
    fn restore(&self) -> String {
        // Whatever it had pushed is popped first.
        let mut out = String::from("\x1b[<99u");
        for flags in &self.kitty {
            out.push_str(&format!("\x1b[>{flags}u"));
        }
        out.push_str(if self.focus {
            "\x1b[?1004h"
        } else {
            "\x1b[?1004l"
        });
        out
    }
    /// Follows `CSI > flags u` (push), `CSI < n u` (pop) and
    /// `CSI = flags ; how u` (set: 1 to, 2 add, 3 remove).
    fn kitty(&mut self, mark: u8, params: &[&[u16]]) {
        let param = |at: usize, default: u16| {
            params
                .get(at)
                .and_then(|param| param.first().copied())
                .unwrap_or(default)
        };
        match mark {
            b'>' => {
                if self.kitty.len() == KITTY_STACK {
                    self.kitty.remove(0);
                }
                self.kitty.push(param(0, 0));
            }
            b'<' => {
                let keep = self
                    .kitty
                    .len()
                    .saturating_sub(usize::from(param(0, 1).max(1)));
                self.kitty.truncate(keep);
            }
            _ => {
                let flags = param(0, 0);
                if self.kitty.is_empty() {
                    self.kitty.push(0);
                }
                if let Some(top) = self.kitty.last_mut() {
                    *top = match param(1, 1) {
                        2 => *top | flags,
                        3 => *top & !flags,
                        _ => flags,
                    };
                }
            }
        }
    }
}
/// The most bytes kept of each from one read of the output.
const PASSED_LIMIT: usize = 4096;
impl vt100::Callbacks for Passed {
    fn on_scroll(&mut self, row: vt100::capture::RowContents<'_>, alternate: bool) {
        // The alternate screen has no scrollback.
        if alternate {
            return;
        }
        let mut line = String::new();
        let mut state = vt100::capture::BasicFormattedCaptureState::new();
        if row.write_formatted_basic(&mut line, &mut state).is_ok() {
            line.push_str("\x1b[0m");
            self.events.scrolled.push(line);
        }
    }
    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, kind: &[u8], data: &[u8]) {
        // Both checked by the parser: selection letters and base64.
        let copy = [b"\x1b]52;", kind, b";", data, b"\x1b\\"].concat();
        if self.events.copies.len() + copy.len() <= LIMIT {
            self.events.copies.extend(copy);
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
        let events = &mut self.events;
        let (list, params): (&mut Vec<u8>, &[&[u16]]) = match (first, second, last, params) {
            (None, None, 'n', [[5]]) => {
                add(&mut events.answers, b"\x1b[0n");
                return;
            }
            (None, None, 'n', [[6]]) => {
                // Past the last column, waiting to wrap, it is still on it.
                let (row, col) = screen.cursor_position();
                let col = col.min(screen.size().1.get() - 1);
                let answer = format!("\x1b[{};{}R", row + 1, col + 1);
                add(&mut events.answers, answer.as_bytes());
                return;
            }
            // Device attributes, the kitty keyboard's flags, the
            // terminal's version, mode reports.
            (None | Some(b'>' | b'='), None, 'c', _)
            | (Some(b'?'), None, 'u' | 'n', _)
            | (Some(b'>'), None, 'q', _)
            | (Some(b'$'), None, 'p', _)
            | (Some(b'?'), Some(b'$'), 'p', _) => (&mut events.queries, params),
            // The kitty keyboard's flags pushed, popped or set.
            (Some(mark @ (b'>' | b'<' | b'=')), None, 'u', _) => {
                self.modes.kitty(mark, params);
                (&mut events.modes, params)
            }
            // Focus reports, among modes the screen does not keep.
            (Some(b'?'), None, 'h' | 'l', _) if params.contains(&&[1004][..]) => {
                self.modes.focus = last == 'h';
                (&mut events.modes, &[&[1004][..]][..])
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
        add(list, sequence.as_bytes());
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
        add(&mut self.events.queries, &query);
    }
}
/// Adds `sequence` to `list` while it stays within [`PASSED_LIMIT`].
fn add(list: &mut Vec<u8>, sequence: &[u8]) {
    if list.len() + sequence.len() <= PASSED_LIMIT {
        list.extend_from_slice(sequence);
    }
}
/// The margins and origin mode of one screen, which the screen keeps to
/// itself: `None` for the whole screen.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
struct Margins {
    region: Option<(u16, u16)>,
    origin: bool,
}
/// What the agent follows of the output itself, as the screen keeps it to
/// itself or forgets it: each screen's margins and origin mode, which a
/// terminal that takes the output as it comes next must have, and a reset
/// of the whole terminal (`ESC c`), which ends the modes in [`Modes`].
#[derive(Default)]
struct Stream {
    scan: Scan,
    /// The main screen's, then the alternate one's.
    margins: [Margins; 2],
    alternate: bool,
    /// Since when a program has been updating its screen in one go.
    synchronized: Option<Instant>,
    /// The bytes still to come of a character in UTF-8.
    utf8: u8,
}
#[derive(Default)]
enum Scan {
    #[default]
    Ground,
    Escape,
    /// A control sequence's bytes after `ESC [`, up to its last.
    Csi(Vec<u8>),
    /// A string (OSC, DCS, APC, PM, SOS), until BEL or ST; whether its last
    /// byte was ESC.
    Text(bool),
}
/// The longest control sequence followed; a longer one is not one of those.
const SCANNED: usize = 64;
impl Stream {
    /// Follows `bytes`; true if they reset the terminal.
    fn feed(&mut self, bytes: &[u8]) -> bool {
        let mut reset = false;
        for &byte in bytes {
            self.utf8 = match byte {
                0x80..=0xbf => self.utf8.saturating_sub(1),
                0xc0..=0xdf => 1,
                0xe0..=0xef => 2,
                0xf0..=0xf7 => 3,
                _ => 0,
            };
            self.scan = match (std::mem::take(&mut self.scan), byte) {
                // CAN and SUB end any sequence.
                (_, 0x18 | 0x1a) => Scan::Ground,
                (Scan::Text(escaped), _) => match byte {
                    0x07 => Scan::Ground,
                    b'\\' if escaped => Scan::Ground,
                    _ => Scan::Text(byte == 0x1b),
                },
                (_, 0x1b) => Scan::Escape,
                (Scan::Ground, _) => Scan::Ground,
                (Scan::Escape, b'[') => Scan::Csi(vec![]),
                (Scan::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Scan::Text(false),
                // An intermediate such as `(` in `ESC ( B`, before the last.
                (Scan::Escape, 0x20..=0x2f) => Scan::Escape,
                (Scan::Escape, b'c') => {
                    *self = Self::default();
                    reset = true;
                    Scan::Ground
                }
                (Scan::Escape, _) => Scan::Ground,
                (Scan::Csi(mut sequence), 0x40..=0x7e) => {
                    sequence.push(byte);
                    self.csi(&sequence);
                    Scan::Ground
                }
                (Scan::Csi(mut sequence), _) if sequence.len() < SCANNED => {
                    sequence.push(byte);
                    Scan::Csi(sequence)
                }
                (Scan::Csi(_), _) => Scan::Ground,
            };
        }
        reset
    }
    fn csi(&mut self, sequence: &[u8]) {
        let Some((&last, body)) = sequence.split_last() else {
            return;
        };
        let numbers = |text: &[u8]| -> Vec<u16> {
            text.split(|&byte| byte == b';')
                .map(|number| {
                    std::str::from_utf8(number)
                        .ok()
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(0)
                })
                .collect()
        };
        let current = usize::from(self.alternate);
        match (last, body.first()) {
            // DECSTBM; with nothing, or from the top to nothing, the whole
            // screen.
            (b'r', None | Some(b'0'..=b'9' | b';')) => {
                let region = match numbers(body)[..] {
                    [] | [0 | 1] | [0 | 1, 0] => None,
                    [top] => Some((top, 0)),
                    [top, bottom, ..] => Some((top, bottom)),
                };
                self.margins[current].region = region;
            }
            // DECSTR, a soft reset, ends them.
            (b'p', Some(b'!')) => self.margins[current] = Margins::default(),
            (b'h' | b'l', Some(b'?')) => {
                let set = last == b'h';
                for mode in numbers(&body[1..]) {
                    match mode {
                        6 => self.margins[usize::from(self.alternate)].origin = set,
                        // 1049 clears the alternate screen's margins with it.
                        1049 => {
                            self.alternate = set;
                            if set {
                                self.margins[1] = Margins::default();
                            }
                        }
                        47 | 1047 => self.alternate = set,
                        2026 if set => {
                            self.synchronized.get_or_insert_with(Instant::now);
                        }
                        2026 => self.synchronized = None,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    /// Whether the output so far ends between sequences and characters, so
    /// that what follows can be taken as it comes.
    fn at_rest(&self) -> bool {
        matches!(self.scan, Scan::Ground) && self.utf8 == 0
    }
    /// A new size gives both screens their whole height, as the parser does.
    fn resized(&mut self) {
        self.margins = [Margins::default(); 2];
    }
    /// The margins of the main or the alternate screen.
    fn margins(&self, alternate: bool) -> Margins {
        self.margins[usize::from(alternate)]
    }
}
/// Whether a terminal of size `own` can take the shell's output as it
/// comes from now on: of the shell's size, on the main screen, which it
/// can be drawn on whole with the margins, and with the output so far
/// ending between sequences and characters. Any other is drawn from the
/// screen.
fn takes_raw(own: (u16, u16), size: (u16, u16), screen: &vt100::Screen, stream: &Stream) -> bool {
    own == size && !screen.alternate_screen() && stream.at_rest()
}
/// The lines of `history`, which ends with the `scrolled`th, after the
/// `seen`th: those still kept.
fn since(history: &[String], scrolled: u64, seen: u64) -> &[String] {
    let first = scrolled - history.len() as u64;
    let skip = usize::try_from(seen.saturating_sub(first)).unwrap_or(usize::MAX);
    history.get(skip..).unwrap_or_default()
}
/// The longest a program's synchronized update holds the drawing back.
const SYNCHRONIZED: Duration = Duration::from_millis(250);
/// `frame` as one update, which a terminal that knows synchronized output
/// shows at once and any other ignores.
fn synchronized(frame: Vec<u8>) -> Vec<u8> {
    [&b"\x1b[?2026h"[..], &frame, b"\x1b[?2026l"].concat()
}
/// How [`whole`] brings a terminal to the shell's state.
struct Whole<'a> {
    /// The screen it shows, when known; otherwise it may be in the middle
    /// of a sequence, on either screen.
    shown: Option<&'a vt100::Screen>,
    /// Its rows.
    rows: u16,
    /// Lines for its scrollback first, oldest first.
    lines: &'a [String],
    /// The terminal's modes, for one whose own are not known.
    modes: Option<&'a Modes>,
    /// The margins, for one that takes the output as it comes next, which
    /// gets the saved cursor too.
    margins: Option<Margins>,
}
/// Everything that brings a terminal to the shell's exact state, as
/// described by `how`.
fn whole(screen: &vt100::Screen, how: Whole<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut alternate = match how.shown {
        // CAN and ST end a sequence it may be in the middle of.
        None => {
            out.extend(b"\x18\x1b\\\x1b[?1049l");
            false
        }
        Some(shown) => shown.alternate_screen(),
    };
    if !how.lines.is_empty() {
        // Only the main screen keeps lines, and only a scroll of all of it.
        if alternate {
            out.extend(b"\x1b[?1049l");
            alternate = false;
        }
        out.extend(b"\x1b[?6l\x1b[r\x1b[0m\x1b[2J\x1b[H");
        // Written as they came, a line wider than this terminal wraps as
        // its own would; then each is scrolled into its scrollback.
        for (index, line) in how.lines.iter().enumerate() {
            if index > 0 {
                out.extend(b"\r\n");
            }
            out.extend(line.as_bytes());
        }
        out.extend("\r\n".repeat(usize::from(how.rows)).as_bytes());
    }
    if screen.alternate_screen() != alternate {
        out.extend(switch_to(screen.alternate_screen()));
    }
    out.extend(render(screen, None));
    if let Some(modes) = how.modes {
        out.extend(modes.restore().as_bytes());
    }
    if let Some(margins) = how.margins {
        // The cursor a program saved (`ESC 7`), which the screen keeps to
        // itself, as restoring it on a copy shows.
        let mut probe = vt100::Parser::new(std::num::NonZeroU16::MIN, std::num::NonZeroU16::MIN, 0);
        *probe.screen_mut() = screen.clone();
        probe.process(b"\x1b8");
        let saved = probe.screen();
        let (row, col) = saved.cursor_position();
        out.extend(format!("\x1b[{};{}H\x1b[0m", row + 1, col + 1).as_bytes());
        out.extend(saved.attributes_formatted().as_bytes());
        out.extend(b"\x1b7");
        // Setting the margins moves the cursor too, which goes back where
        // it was as the screen's own state puts it, waiting to wrap at the
        // end of a full line included.
        let top = match margins.region {
            Some((top, 0)) => {
                out.extend(format!("\x1b[{top}r").as_bytes());
                top
            }
            Some((top, bottom)) => {
                out.extend(format!("\x1b[{top};{bottom}r").as_bytes());
                top
            }
            None => 1,
        };
        out.extend(b"\x1b[0m");
        out.extend(screen.cursor_state_formatted().as_bytes());
        out.extend(screen.attributes_formatted().as_bytes());
        // Origin mode moves it home as it is set: it goes back counted from
        // the top margin.
        if margins.origin {
            let (row, col) = screen.cursor_position();
            let row = (row + 1).saturating_sub(top.max(1) - 1);
            out.extend(format!("\x1b[?6h\x1b[{row};{}H", col + 1).as_bytes());
        }
    }
    out
}
/// What takes a terminal that shows `shown` to the screen, main or
/// alternate, that `screen` is on: nothing for one that is on it already
/// or that takes the output as it comes, which changes screens with it.
fn screen_change(shown: Option<&vt100::Screen>, screen: &vt100::Screen) -> &'static [u8] {
    match shown {
        Some(shown) if shown.alternate_screen() != screen.alternate_screen() => {
            switch_to(screen.alternate_screen())
        }
        _ => b"",
    }
}
/// What takes a terminal to the alternate screen, or back to the main one.
fn switch_to(alternate: bool) -> &'static [u8] {
    if alternate {
        b"\x1b[?1049h"
    } else {
        b"\x1b[?1049l"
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
    // Wakes the thread drawing the terminals larger than the shell.
    let wake = Arc::new(Condvar::new());
    let session = Arc::new(Mutex::new(RemoteSession {
        master: pair.master,
        input,
        pid: child.process_id(),
        child: Some(child),
        // No scrollback: the history keeps the lines gone, and the screen
        // is copied for each terminal drawn from it.
        parser: vt100::Parser::new_with_callbacks(
            rows.try_into()?,
            cols.try_into()?,
            0,
            Passed::default(),
        ),
        history: VecDeque::new(),
        history_bytes: 0,
        scrolled: 0,
        stream: Stream::default(),
        clients: vec![],
        ended: false,
        size: (rows, cols),
        changed: false,
        wake: wake.clone(),
    }));
    let output = session.clone();
    thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let Ok(mut state) = output.lock() else { return };
            // A reset ends the modes a program set before it.
            if state.stream.feed(&buf[..n]) {
                state.parser.callbacks_mut().modes = Modes::default();
            }
            state.parser.process(&buf[..n]);
            // A terminal drawn whole with this read takes the output as it
            // comes from the next one.
            let raw: Vec<u64> = state
                .clients
                .iter()
                .filter(|client| client.drawn.is_none() && !client.stale)
                .map(|client| client.id)
                .collect();
            state.pass_on();
            if state.clients.iter().any(|client| client.drawn.is_some()) {
                state.changed();
            }
            // One that cannot keep up falls behind instead of blocking
            // every shell, and is drawn whole when it catches up. One that
            // caught up with this read already has it.
            let scrolled = state.scrolled;
            for client in &mut state.clients {
                if raw.contains(&client.id) {
                    client.send(buf[..n].to_vec());
                    if !client.stale {
                        client.lines = scrolled;
                    }
                }
            }
            state.stalled();
        }
        // What the shell printed last is shown before it ends, also to one
        // that fell behind if it catches up soon.
        let deadline = Instant::now() + FINAL_WAIT;
        let child = loop {
            let Ok(mut state) = output.lock() else {
                break None;
            };
            // Nothing more comes to end an update in one go.
            state.stream.synchronized = None;
            state.draw();
            if state.changed && Instant::now() < deadline {
                drop(state);
                thread::sleep(FRAME);
                continue;
            }
            state.ended = true;
            state.clients.clear();
            state.wake.notify_one();
            break state.child.take();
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
        let wake = state.wake.clone();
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
        // It comes as one behind on everything, with no line of the history
        // yet: once the shell takes its size into account, it is drawn
        // whole as one that caught up, with the kept lines in its
        // scrollback first (see `draw`). Nothing of the output itself is
        // replayed, so no question to the terminal or copy to the
        // clipboard runs again.
        state.clients.push(Client {
            id,
            output: tx,
            size: own,
            drawn: None,
            stale: true,
            lines: 0,
        });
        state.fit();
        state.draw();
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
