//! Per-user, detached PTY owner. SSH bridges attach to its private Unix socket.
use crate::i18n;
use crate::remote::ssh::safe_text;
use crate::terminal::stream::{Margins, Stream, raw_state};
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
        atomic::{AtomicU64, AtomicUsize, Ordering},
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
const HISTORY_LINES: usize = crate::terminal::parser::SCROLLBACK;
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
    /// The PTY, closed once the shell ended.
    master: Option<Box<dyn MasterPty + Send>>,
    /// Keys for the shell, written by a thread of their own: a shell that
    /// stops reading them must not hold the lock its output needs.
    input: SyncSender<Vec<u8>>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    pid: Option<u32>,
    parser: vt100::Parser<Passed>,
    /// The lines gone off the top of the main screen, formatted, for a
    /// terminal that attaches: see [`RemoteSession::collect`].
    history: VecDeque<Line>,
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
    /// How many times a program cleared the scrollback: one that fell
    /// behind before its terminal got the last clear gets it when drawn
    /// whole.
    clears: u64,
    /// The terminals drawn from the screen owed the terminal's modes as
    /// they stand, given with the next drawing: see [`RemoteSession::draw`].
    modes_due: Vec<u64>,
}
/// A terminal attached to a shell.
struct Client {
    id: u64,
    output: SyncSender<Frame>,
    /// What its writer shares with the session.
    queue: Arc<Queue>,
    /// Its frames' generation, a new one each time it falls behind.
    generation: u64,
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
    /// How many times the scrollback had been cleared (see
    /// [`RemoteSession::clears`]) as of what it is sent.
    clears: u64,
    /// Whether, drawn from the screen, it is owed a clear of its
    /// scrollback, given with its next drawing on the main screen.
    clear_due: bool,
}
/// The most rows and columns a terminal is taken to have.
const MAX_ROWS: u16 = 500;
const MAX_COLS: u16 = 1000;
/// The most frames a terminal's queue holds.
const OUTPUT_FRAMES: usize = 256;
/// The fewest bytes a terminal's queue holds before it falls behind; see
/// [`output_bytes`].
const OUTPUT_BYTES: usize = 64 * 1024;
/// The bytes a terminal of `size` may have queued before it falls behind
/// and is drawn whole instead, as tmux allows eight a cell: on a slow link,
/// a flood of output is skipped instead of holding up what comes after
/// it, such as the prompt after an interrupt.
fn output_bytes((rows, cols): (u16, u16)) -> usize {
    (usize::from(rows) * usize::from(cols) * 8).max(OUTPUT_BYTES)
}
/// What a terminal is sent, with what its writer needs to know of it.
struct Frame {
    /// The terminal's generation it was sent in: see [`Queue::current`].
    generation: u64,
    /// Up to which line of the history the terminal has with it.
    lines: u64,
    /// How many clears of the scrollback it has with it.
    clears: u64,
    bytes: Vec<u8>,
}
/// What a terminal's writer and the session share of its queue.
#[derive(Default)]
struct Queue {
    /// The frames in it.
    queued: AtomicUsize,
    /// Their bytes.
    bytes: AtomicUsize,
    /// Taken together, as a frame the writer takes must count in `written`
    /// before a recovery reads it.
    taken: Mutex<Taken>,
}
#[derive(Default)]
struct Taken {
    /// The terminal's generation: frames of an earlier one, sent before it
    /// fell behind, are dropped unwritten, as it is drawn whole anyway.
    current: u64,
    /// Up to which line of the history the frames written, or being
    /// written, take it.
    written: u64,
    /// And how many clears of the scrollback.
    clears: u64,
}
impl Client {
    /// Whether its queue holds fewer frames and bytes than it may.
    fn has_room(&self) -> bool {
        self.queue.queued.load(Ordering::Relaxed) < OUTPUT_FRAMES
            && self.queue.bytes.load(Ordering::Relaxed) < output_bytes(self.size)
    }
    /// Sends it `bytes`, which take it up to line `lines` of the history,
    /// unless it fell behind or does now.
    fn send(&mut self, bytes: Vec<u8>, lines: u64) {
        if self.stale {
            return;
        }
        let generation = self.generation;
        let room = self.has_room();
        let len = bytes.len();
        self.queue.queued.fetch_add(1, Ordering::Relaxed);
        self.queue.bytes.fetch_add(len, Ordering::Relaxed);
        if room
            && self
                .output
                .try_send(Frame {
                    generation,
                    lines,
                    clears: self.clears,
                    bytes,
                })
                .is_ok()
        {
            self.lines = lines;
            return;
        }
        self.queue.queued.fetch_sub(1, Ordering::Relaxed);
        self.queue.bytes.fetch_sub(len, Ordering::Relaxed);
        self.stale = true;
        self.generation += 1;
        if let Ok(mut taken) = self.queue.taken.lock() {
            taken.current = self.generation;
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
    /// Lets go of what a shell that ended no longer needs, its terminals,
    /// PTY, keys, screen and history, as tmux frees a pane: the session
    /// stays only to be listed as ended.
    fn end(&mut self) {
        self.ended = true;
        self.clients.clear();
        self.master = None;
        // The thread writing the keys ends with the last sender.
        self.input = mpsc::sync_channel(0).0;
        self.parser = vt100::Parser::new_with_callbacks(
            std::num::NonZeroU16::MIN,
            std::num::NonZeroU16::MIN,
            0,
            Passed::default(),
        );
        self.history = VecDeque::new();
        self.history_bytes = 0;
        self.stream = Stream::default();
        self.wake.notify_one();
    }
    fn resize(&mut self, (rows, cols): (u16, u16)) -> Result<()> {
        if let Some(master) = &self.master {
            master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })?;
        }
        // A taller screen takes back from the top the lines that went off
        // it, as a terminal's own scrollback gives them, and tmux its
        // history: vt100 leaves those rows blank, the cursor moved down
        // past them.
        // Origin mode would move the rows written; the shell never has it.
        // Nor while the output stops inside a sequence or a character, which
        // what is written would come in the middle of.
        let before =
            (rows > self.size.0 && !self.stream.margins(false).origin && self.stream.at_rest())
                .then(|| main_cursor(&mut self.parser).0);
        // Rows a smaller size pushes off go to the history too.
        self.parser.set_size(rows.try_into()?, cols.try_into()?);
        self.stream.resized();
        self.size = (rows, cols);
        self.collect();
        if let Some(before) = before {
            let pulled = main_cursor(&mut self.parser).0.saturating_sub(before);
            self.pull_back(usize::from(pulled));
        }
        Ok(())
    }
    /// Writes the newest lines of the history in the blank rows a taller
    /// screen has at its top, the first `pulled`, and takes them out of
    /// the history, which they come back to when they go off it again.
    fn pull_back(&mut self, pulled: usize) {
        let count = pulled.min(self.history.len());
        if count == 0 {
            return;
        }
        let cols = self.size.1;
        // Each laid out on a row as wide as a terminal gets, then cut at
        // this screen's edge, as vt100 has no autowrap to turn off; one
        // that wrapped at this very width wraps again.
        let widest = std::num::NonZeroU16::new(MAX_COLS).unwrap_or(std::num::NonZeroU16::MAX);
        let mut wide = vt100::Parser::new(std::num::NonZeroU16::MIN, widest, 0);
        let mut bytes = Vec::new();
        let mut joined = false;
        for (at, line) in (pulled - count..).zip(self.history.range(self.history.len() - count..)) {
            wide.process(b"\x1b[0m\x1b[H\x1b[2K");
            wide.process(line.text.as_bytes());
            let screen = wide.screen();
            if !joined {
                bytes.extend(format!("\x1b[{};1H", at + 1).as_bytes());
            }
            bytes.extend(b"\x1b[0m");
            bytes.extend(
                screen
                    .rows_formatted(0, cols)
                    .next()
                    .unwrap_or_default()
                    .as_bytes(),
            );
            let filled = |col| screen.cell(0, col).is_some_and(vt100::Cell::has_contents);
            joined = line.wrapped && filled(cols - 1) && !(cols..MAX_COLS).any(filled);
        }
        on_main(&mut self.parser, |parser| {
            let screen = parser.screen();
            let (row, col) = screen.cursor_position();
            bytes.extend(b"\x1b[0m");
            bytes.extend(screen.attributes_formatted().as_bytes());
            bytes.extend(format!("\x1b[{};{}H", row + 1, col + 1).as_bytes());
            parser.process(&bytes);
        });
        for _ in 0..count {
            if let Some(line) = self.history.pop_back() {
                self.history_bytes -= line.text.len();
            }
        }
        // Counted again when they go off again; a terminal past them has
        // them already.
        self.scrolled -= count as u64;
    }
    /// Gives the PTY the fewest rows and the fewest columns of the
    /// terminals attached, as zellij does, so that each of them shows all
    /// of it and typing on one never resizes it. With none attached it
    /// keeps its size; a resize that fails keeps the old one until the next
    /// change. After a change every terminal is drawn again from the screen
    /// as it is now, as each was drawing the old size its own way, and so is
    /// `resized_client`, one drawn from the screen whose own size changed:
    /// its terminal may have moved what it shows, as a taller one pulls
    /// lines down from its scrollback.
    fn fit(&mut self, resized_client: Option<u64>) {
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
        let mut redraw = b"\x18\x1b\\\x1b(B\x1b)B\x0f\x1b[2J\x1b[H".to_vec();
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
        let charsets = self.stream.charsets();
        let first = first_of_size(&self.clients, size);
        for client in self.clients.iter_mut().filter(|client| !client.stale) {
            let drawn = client.size != size
                || Some(client.id) != first
                || !rest
                || client.drawn.is_some() && (!resized || screen.alternate_screen());
            if !resized && drawn == client.drawn.is_some() && resized_client != Some(client.id) {
                continue;
            }
            // One drawn on the other screen than the shell's goes over to
            // it first, as the redraw does not change screens.
            let mut sent = screen_change(client.drawn.as_ref(), screen).to_vec();
            sent.extend(&redraw);
            if !drawn {
                sent.extend(charsets.as_bytes());
            }
            client.drawn = drawn.then(|| screen.clone());
            client.send(sent, client.lines);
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
            modes_due,
            clears,
            ..
        } = self;
        let (size, screen, scrolled, clears) = (*size, parser.screen(), *scrolled, *clears);
        let history = history.make_contiguous();
        let first = first_of_size(clients, size);
        for client in clients.iter_mut() {
            // The lines gone off the screen since it was last drawn go to
            // its scrollback first, with the screen then drawn whole.
            let mut lines = since(history, scrolled, client.lines);
            let raw = Some(client.id) == first && takes_raw(client.size, size, screen, stream);
            let frame = if client.stale {
                // Drawn once its queue has room, from what was written, as
                // the frames it held are dropped: not before, or the drawing
                // would be made only to be turned away.
                if !client.has_room() {
                    continue;
                }
                let Some((written, cleared)) = client
                    .queue
                    .taken
                    .lock()
                    .ok()
                    .map(|taken| (taken.written, taken.clears))
                else {
                    continue;
                };
                lines = since(history, scrolled, written);
                let how = Whole {
                    shown: None,
                    rows: client.size.0,
                    lines,
                    modes: Some(stream),
                    margins: raw.then(|| stream.margins(false)),
                    autowrap: stream.autowrap_mode(),
                    charsets: if raw { stream.charsets() } else { "" },
                    // A clear of the scrollback among the frames it missed.
                    clear: cleared < clears,
                };
                client.stale = false;
                client.clear_due = false;
                // This frame has every clear so far.
                client.clears = clears;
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
                    autowrap: stream.autowrap_mode(),
                    charsets: if raw { stream.charsets() } else { "" },
                    clear: client.clear_due,
                };
                let frame = if lines.is_empty() && !raw && !client.clear_due {
                    render(screen, Some(drawn))
                } else {
                    whole(screen, how)
                };
                if std::mem::take(&mut client.clear_due) {
                    client.clears = clears;
                }
                frame
            } else {
                continue;
            };
            if !frame.is_empty() {
                client.send(synchronized(frame), scrolled);
            }
            if !client.stale {
                client.drawn = (!raw).then(|| screen.clone());
            }
        }
        // The modes owed, for the screen just drawn; one that fell behind
        // gets them when drawn whole.
        if !modes_due.is_empty() {
            let mut modes = stream.keyboard(screen.alternate_screen());
            modes.push_str(stream.focus());
            for client in clients.iter_mut() {
                if modes_due.contains(&client.id) {
                    client.send(modes.as_bytes().to_vec(), client.lines);
                }
            }
            modes_due.clear();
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
        let passed = self.collect();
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
        if !passed.modes
            && !passed.cleared
            && !passed.bell
            && passed.copies.is_empty()
            && (raw || passed.queries.is_empty() && passed.answers.is_empty())
        {
            return;
        }
        // The modes as they stand go with the drawing of the screen they
        // are for: the operations that set them came in the read with the
        // screen's change, before or after it, and would apply to the other
        // screen if replayed, and an update in one go holds the change of
        // screen back.
        if passed.modes {
            for id in &drawn {
                if !self.modes_due.contains(id) {
                    self.modes_due.push(*id);
                }
            }
        }
        self.draw();
        // What the screen keeps no trace of: copies, and the bell, once
        // for a read however many times it rang.
        let mut traceless = passed.copies;
        if passed.bell {
            traceless.push(0x07);
        }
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
            let mut sent = traceless.clone();
            // The one on the shell longest answers, so that one answer comes.
            if !raw && std::mem::take(&mut oldest) {
                sent.extend(&passed.queries);
            }
            if !sent.is_empty() {
                client.send(sent, client.lines);
            }
        }
        self.stalled();
    }
    /// Takes what the parser collected since it was last asked: the lines
    /// gone off the top go to the history, the newest kept, and the rest
    /// is returned to be passed on.
    fn collect(&mut self) -> Events {
        self.keep_scrolled();
        std::mem::take(&mut self.parser.callbacks_mut().events)
    }
    /// Moves the lines gone off the top to the history, the newest kept.
    fn keep_scrolled(&mut self) {
        let scrolled = std::mem::take(&mut self.parser.callbacks_mut().events.scrolled);
        for line in scrolled {
            self.scrolled += 1;
            self.history_bytes += line.text.len();
            self.history.push_back(line);
            while self.history.len() > HISTORY_LINES || self.history_bytes > HISTORY_BYTES {
                let Some(old) = self.history.pop_front() else {
                    break;
                };
                self.history_bytes -= old.text.len();
            }
        }
    }
    /// Follows the shell's output, taken apart where the scrollback is
    /// cleared, so that the history loses only the lines from before.
    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let taken = self.stream.feed_to_clear(bytes);
            self.parser.process(self.stream.shown(&bytes[..taken]));
            if self.stream.history_cleared {
                self.clear_history();
            }
            bytes = &bytes[taken..];
        }
    }
    /// Clears the history, with what scrolled off before, as a program
    /// cleared the scrollback of the terminals taking the output as it
    /// comes; the count of lines ever kept goes on, and the terminals drawn
    /// from the screen clear theirs before they are drawn next.
    fn clear_history(&mut self) {
        self.keep_scrolled();
        self.history.clear();
        self.history_bytes = 0;
        self.parser.callbacks_mut().events.cleared = true;
        self.clears += 1;
        for client in self.clients.iter_mut().filter(|client| !client.stale) {
            if client.drawn.is_some() {
                client.clear_due = true;
            } else {
                // The output it takes as it comes has the clear.
                client.clears = self.clears;
            }
        }
    }
}
/// What the parser hands the agent beyond the screen: see
/// [`RemoteSession::collect`] and [`RemoteSession::pass_on`].
#[derive(Default)]
struct Passed {
    /// What it collected since it was last asked.
    events: Events,
}
/// Runs `step` on `parser`'s main screen, even while a program shows the
/// alternate one: vt100 changes screens for `?47` and nothing else.
fn on_main<T>(
    parser: &mut vt100::Parser<Passed>,
    step: impl FnOnce(&mut vt100::Parser<Passed>) -> T,
) -> T {
    let alternate = parser.screen().alternate_screen();
    if alternate {
        parser.process(b"\x1b[?47l");
    }
    let done = step(parser);
    if alternate {
        parser.process(b"\x1b[?47h");
    }
    done
}
/// Where `parser`'s main screen has its cursor.
fn main_cursor(parser: &mut vt100::Parser<Passed>) -> (u16, u16) {
    on_main(parser, |parser| parser.screen().cursor_position())
}
/// Takes the first character written, and stops the writing there.
#[derive(Default)]
struct First(Option<char>);
impl std::fmt::Write for First {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        match text.chars().next() {
            Some(first) => {
                self.0 = Some(first);
                Err(std::fmt::Error)
            }
            None => Ok(()),
        }
    }
}
/// A row gone off the top of the main screen.
struct Line {
    /// Formatted, its colours ended.
    text: String,
    /// Whether the line goes on in the next row.
    wrapped: bool,
}
/// What the shell's programs send the terminal that its screen keeps no
/// trace of, collected while its output is read.
#[derive(Default)]
struct Events {
    /// Questions for the terminal (which terminal it is, its colours, its
    /// modes), whose answers come back as typed.
    queries: Vec<u8>,
    /// Whether a program changed modes of the terminal itself: the kitty
    /// keyboard's flags or focus reports, which `Stream` follows.
    modes: bool,
    /// Answers the agent gives itself, from the screen when asked: where
    /// the cursor is, wherever the terminal draws it.
    answers: Vec<u8>,
    /// Text a program copies to the clipboard (OSC 52), up to [`LIMIT`].
    copies: Vec<u8>,
    /// The rows gone off the top of the main screen.
    scrolled: Vec<Line>,
    /// Whether a program cleared the scrollback (`CSI 3 J`).
    cleared: bool,
    /// Whether a program rang the bell, which a terminal drawn from the
    /// screen is rung too: the screen keeps no trace of it.
    bell: bool,
}
/// The most bytes kept of each from one read of the output.
const PASSED_LIMIT: usize = 4096;
impl vt100::Callbacks for Passed {
    fn on_scroll(&mut self, row: vt100::capture::RowContents<'_>, alternate: bool) {
        // The alternate screen has no scrollback.
        if alternate {
            return;
        }
        let mut text = String::new();
        let mut state = vt100::capture::BasicFormattedCaptureState::new();
        if row.write_formatted_basic(&mut text, &mut state).is_err() {
            return;
        }
        text.push_str("\x1b[0m");
        // Written again with the same state, a row begins on a new line
        // only if the one before it did not wrap into it: the first
        // character tells, and the rest is never written.
        let mut first = First::default();
        let _ = row.write_formatted_basic(&mut first, &mut state);
        let wrapped = first.0 != Some('\n');
        self.events.scrolled.push(Line { text, wrapped });
    }
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.events.bell = true;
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
            // The kitty keyboard's flags pushed, popped or set, and focus
            // reports, among modes the screen does not keep.
            (Some(b'>' | b'<' | b'='), None, 'u', _) => {
                events.modes = true;
                return;
            }
            (Some(b'?'), None, 'h' | 'l', _) if params.contains(&&[1004][..]) => {
                events.modes = true;
                return;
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
/// Whether a terminal of size `own` can take the shell's output as it
/// comes from now on: of the shell's size, on the main screen, which it
/// can be drawn on whole with the margins, and with the output so far
/// ending between sequences and characters. Any other is drawn from the
/// screen.
fn takes_raw(own: (u16, u16), size: (u16, u16), screen: &vt100::Screen, stream: &Stream) -> bool {
    own == size && !screen.alternate_screen() && stream.at_rest()
}
/// The terminal on the shell longest of those of its size: the one that
/// may take the output as it comes, so that one terminal answers what the
/// shell's programs ask it, as tmux has it. The others are drawn.
fn first_of_size(clients: &[Client], size: (u16, u16)) -> Option<u64> {
    clients
        .iter()
        .find(|client| client.size == size)
        .map(|client| client.id)
}
/// The lines of `history`, which ends with the `scrolled`th, after the
/// `seen`th: those still kept.
fn since(history: &[Line], scrolled: u64, seen: u64) -> &[Line] {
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
    lines: &'a [Line],
    /// The terminal's modes a program set, for one whose own are not
    /// known.
    modes: Option<&'a Stream>,
    /// The margins, for one that takes the output as it comes next, which
    /// gets the saved cursor too.
    margins: Option<Margins>,
    /// What sets autowrap as the program left it: lines are written with
    /// it on, and one whose own is not known, or that takes the output as
    /// it comes next, gets it after.
    autowrap: &'static str,
    /// Whether to clear its scrollback, on the main screen, before the
    /// lines.
    clear: bool,
    /// The character sets a program left, for one that takes the output
    /// as it comes next.
    charsets: &'static str,
}
/// Everything that brings a terminal to the shell's exact state, as
/// described by `how`.
fn whole(screen: &vt100::Screen, how: Whole<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut alternate = match how.shown {
        // CAN and ST end a sequence it may be in the middle of; the text
        // drawn is in the usual character sets.
        None => {
            out.extend(b"\x18\x1b\\\x1b(B\x1b)B\x0f\x1b[?1049l");
            false
        }
        Some(shown) => shown.alternate_screen(),
    };
    if how.clear {
        // Only the main screen has scrollback.
        if alternate {
            out.extend(b"\x1b[?1049l");
            alternate = false;
        }
        out.extend(b"\x1b[3J");
    }
    // Each screen has its own keyboard flags, set while it is on it.
    if let Some(stream) = how.modes
        && !alternate
    {
        out.extend(stream.keyboard(false).as_bytes());
    }
    if !how.lines.is_empty() {
        // Only the main screen keeps lines, and only a scroll of all of it.
        if alternate {
            out.extend(b"\x1b[?1049l");
            alternate = false;
        }
        out.extend(b"\x1b[?7h\x1b[?6l\x1b[r\x1b[0m\x1b[2J\x1b[H");
        // Written as they came, a line wider than this terminal wraps as
        // its own would, a wrapped one going on in the next row as it did;
        // then each is scrolled into its scrollback.
        let mut wrapped = true;
        for line in how.lines {
            if !wrapped {
                out.extend(b"\r\n");
            }
            out.extend(line.text.as_bytes());
            wrapped = line.wrapped;
        }
        out.extend("\r\n".repeat(usize::from(how.rows)).as_bytes());
    }
    if screen.alternate_screen() != alternate {
        out.extend(switch_to(screen.alternate_screen()));
        if let Some(stream) = how.modes
            && screen.alternate_screen()
        {
            out.extend(stream.keyboard(true).as_bytes());
        }
    }
    out.extend(render(screen, None));
    if let Some(stream) = how.modes {
        out.extend(stream.focus().as_bytes());
    }
    if how.modes.is_some() || how.margins.is_some() || !how.lines.is_empty() {
        out.extend(how.autowrap.as_bytes());
    }
    if let Some(margins) = how.margins {
        out.extend(raw_state(screen, margins));
    }
    out.extend(how.charsets.as_bytes());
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
            // Those it gives only when set, as a program may have set them
            // in frames this one does not follow from.
            let off = "\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[0 q";
            let modes = format!("{off}{}", screen.input_mode_formatted());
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
    let rows = spec.rows.clamp(1, MAX_ROWS);
    let cols = spec.cols.clamp(1, MAX_COLS);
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
        master: Some(pair.master),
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
        clears: 0,
        modes_due: vec![],
    }));
    let output = session.clone();
    thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let Ok(mut state) = output.lock() else { return };
            state.feed(&buf[..n]);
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
                    client.send(buf[..n].to_vec(), scrolled);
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
            state.end();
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
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel::<Frame>(OUTPUT_FRAMES);
    let queue = Arc::new(Queue::default());
    // This terminal's size, which the shell's size takes into account.
    let own = (spec.rows.clamp(1, MAX_ROWS), spec.cols.clamp(1, MAX_COLS));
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
        // A new terminal has no scrollback to clear.
        let clears = state.clears;
        if let Ok(mut taken) = queue.taken.lock() {
            taken.clears = clears;
        }
        state.clients.push(Client {
            id,
            output: tx,
            queue: queue.clone(),
            generation: 0,
            size: own,
            drawn: None,
            stale: true,
            lines: 0,
            clears,
            clear_due: false,
        });
        state.fit(None);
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
                session.fit(None);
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
        for frame in rx {
            queue.queued.fetch_sub(1, Ordering::Relaxed);
            queue.bytes.fetch_sub(frame.bytes.len(), Ordering::Relaxed);
            {
                let Ok(mut taken) = queue.taken.lock() else {
                    break;
                };
                if frame.generation < taken.current {
                    continue;
                }
                taken.written = frame.lines;
                taken.clears = frame.clears;
            }
            if writer.write_all(&frame.bytes).is_err() {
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
                let rows = u16::from_be_bytes(bytes[..2].try_into()?).clamp(1, MAX_ROWS);
                let cols = u16::from_be_bytes(bytes[2..].try_into()?).clamp(1, MAX_COLS);
                let mut changed = None;
                if let Some(client) = state.clients.iter_mut().find(|client| client.id == id)
                    && client.size != (rows, cols)
                {
                    client.size = (rows, cols);
                    changed = Some(id);
                }
                state.fit(changed);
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
    /// A shell that ended keeps no PTY, no thread for its keys, no screen
    /// and no history, only its place in the list.
    /// A session of 24 rows of 80 columns on a PTY with no shell, and the
    /// end its keys reach.
    fn session() -> (RemoteSession, mpsc::Receiver<Vec<u8>>) {
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = portable_pty::native_pty_system().openpty(size).unwrap();
        let (input, keys) = mpsc::sync_channel(1);
        let session = RemoteSession {
            master: Some(pair.master),
            input,
            child: None,
            pid: Some(7),
            parser: vt100::Parser::new_with_callbacks(
                24.try_into().unwrap(),
                80.try_into().unwrap(),
                0,
                Passed::default(),
            ),
            history: VecDeque::new(),
            history_bytes: 0,
            scrolled: 0,
            stream: Stream::default(),
            clients: vec![],
            ended: false,
            size: (24, 80),
            changed: false,
            wake: Arc::new(Condvar::new()),
            clears: 0,
            modes_due: vec![],
        };
        (session, keys)
    }
    /// Clearing the scrollback clears the history of the lines from before
    /// it, and only those, wherever it falls in a read.
    #[test]
    fn clearing_the_scrollback_keeps_what_comes_after_it() {
        let (mut session, _keys) = session();
        let mut output = Vec::new();
        for i in 0..30 {
            output.extend(format!("OLD{i}\r\n").as_bytes());
        }
        output.extend(b"\x1b[H\x1b[2J\x1b[3J");
        for i in 0..40 {
            output.extend(format!("NEW{i}\r\n").as_bytes());
        }
        session.feed(&output);
        let events = session.collect();
        assert!(events.cleared);
        let kept: Vec<&str> = session
            .history
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert!(kept.iter().all(|line| !line.contains("OLD")), "{kept:?}");
        assert!(
            kept.first().is_some_and(|line| line.starts_with("NEW0")),
            "{kept:?}"
        );
        // 7 lines scrolled before it, 17 after.
        assert_eq!(session.scrolled, 7 + 17);
    }
    /// A terminal that fell behind gets a clear of the scrollback it did
    /// not get written when it is drawn whole, and only then.
    #[test]
    fn a_terminal_behind_on_a_clear_gets_it_when_drawn_whole() {
        let (mut session, _keys) = session();
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        let queue = Arc::new(Queue::default());
        session.clients.push(Client {
            id: 1,
            output,
            queue: queue.clone(),
            generation: 0,
            size: (24, 80),
            drawn: None,
            stale: true,
            lines: 0,
            clears: 0,
            clear_due: false,
        });
        session.feed(b"before\x1b[3Jafter");
        let cleared = |frames: &mpsc::Receiver<Frame>| {
            let frame = frames.try_recv().unwrap();
            frame.bytes.windows(4).any(|window| window == b"\x1b[3J")
        };
        // Its terminal: old lines in its scrollback, and on the alternate
        // screen, which it missed a program leaving.
        let mut terminal = crate::terminal::parser::new_parser(24, 80);
        for i in 0..50 {
            terminal.process(format!("old {i}\r\n").as_bytes());
        }
        terminal.process(b"\x1b[?1049h");
        session.draw();
        let frame = frames.try_recv().unwrap();
        terminal.process(&frame.bytes);
        assert!(!terminal.screen().alternate_screen());
        terminal.screen_mut().set_scrollback(100);
        assert_eq!(terminal.screen().scrollback(), 0);
        // Behind again once its writer wrote that frame, as it notes it:
        // no clear comes again.
        if let Ok(mut taken) = queue.taken.lock() {
            taken.written = frame.lines;
            taken.clears = frame.clears;
        }
        session.clients[0].stale = true;
        session.draw();
        assert!(!cleared(&frames));
    }
    /// A terminal drawn from the screen is rung when a program rings the
    /// bell, which the screen keeps no trace of.
    #[test]
    fn a_drawn_terminal_hears_the_bell() {
        let (mut session, _keys) = session();
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        session.clients.push(Client {
            id: 1,
            output,
            queue: Arc::new(Queue::default()),
            generation: 0,
            size: (30, 100),
            drawn: Some(session.parser.screen().clone()),
            stale: false,
            lines: 0,
            clears: 0,
            clear_due: false,
        });
        session.feed(b"done\x07\x07");
        session.pass_on();
        let sent: Vec<u8> = frames.try_iter().flat_map(|frame| frame.bytes).collect();
        assert_eq!(sent.iter().filter(|&&byte| byte == 0x07).count(), 1);
    }
    /// A screen made shorter and then as tall again shows what it showed,
    /// the lines that went off its top taken back from the history, also
    /// while a program has the alternate screen.
    #[test]
    fn a_screen_grown_back_takes_its_lines_back_from_the_history() {
        for program in [false, true] {
            let (mut session, _keys) = session();
            for i in 0..40 {
                session.feed(format!("\x1b[3{}mline {i}\x1b[0m\r\n", i % 8).as_bytes());
            }
            session.feed(b"$ ");
            session.collect();
            let shown = session.parser.screen().contents_formatted();
            let (scrolled, kept) = (session.scrolled, session.history.len());
            if program {
                session.feed(b"\x1b[?1049hEDITOR");
            }
            session.resize((10, 80)).unwrap();
            session.resize((24, 80)).unwrap();
            if program {
                session.feed(b"\x1b[?1049l");
            }
            assert_eq!(session.parser.screen().contents_formatted(), shown);
            assert_eq!((session.scrolled, session.history.len()), (scrolled, kept));
        }
    }
    /// Lines taken back on a narrower screen are cut at its edge, a line
    /// that wrapped at its width wraps again, and nothing is taken back
    /// while the output stops inside a sequence.
    #[test]
    fn lines_taken_back_fit_the_screen() {
        let (mut session, _keys) = session();
        for i in 0..40 {
            session.feed(format!("{i:02} {}\r\n", "x".repeat(60)).as_bytes());
        }
        // One line of 120 characters, wrapped at 80.
        session.feed(format!("{}\r\n", "w".repeat(120)).as_bytes());
        for _ in 0..20 {
            session.feed(b"after\r\n");
        }
        session.collect();
        session.resize((10, 80)).unwrap();
        session.resize((24, 80)).unwrap();
        let screen = session.parser.screen();
        assert!(screen.contents().starts_with("39 x"));
        assert!(screen.row_wrapped(1));
        assert!(screen.contents().contains(&"w".repeat(120)));
        // Narrower, then taller: cut at the edge, the rows below intact.
        session.resize((10, 40)).unwrap();
        session.resize((24, 40)).unwrap();
        let rows: Vec<String> = session.parser.screen().rows(0, 40).collect();
        assert_eq!(rows[0], format!("39 {}", "x".repeat(37)));
        assert_eq!(rows[1], "w".repeat(40));
        assert_eq!(rows[3], "after");
        // Inside a sequence, the rest of which completes it.
        session.resize((10, 40)).unwrap();
        session.feed(b"\x1b[31");
        session.resize((24, 40)).unwrap();
        session.feed(b"mRED");
        let screen = session.parser.screen();
        assert!(!screen.contents().contains("mRED"));
        let (row, col) = screen.cursor_position();
        let red = screen.cell(row, col - 1).map(vt100::Cell::fgcolor);
        assert_eq!(red, Some(vt100::Color::Idx(1)));
    }
    /// The last line taken back, wider than a narrower screen, stops at its
    /// edge instead of running into the row below, which was on it.
    #[test]
    fn a_wide_line_taken_back_leaves_the_row_below() {
        let (mut session, _keys) = session();
        for i in 0..30 {
            session.feed(format!("{i:02} {}\r\n", "x".repeat(57)).as_bytes());
        }
        session.collect();
        session.resize((10, 40)).unwrap();
        session.resize((24, 40)).unwrap();
        let rows: Vec<String> = session.parser.screen().rows(0, 40).collect();
        assert_eq!(rows[13], format!("20 {}", "x".repeat(37)));
        assert_eq!(rows[14], format!("21 {}", "x".repeat(37)));
    }
    /// A terminal whose link cannot keep up with a flood of output falls
    /// behind once its queue holds more bytes than its screen is worth,
    /// not only frames, to be drawn whole when it catches up.
    #[test]
    fn a_terminal_falls_behind_on_the_bytes_it_has_queued() {
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        let mut client = Client {
            id: 1,
            output,
            queue: Arc::new(Queue::default()),
            generation: 0,
            size: (24, 80),
            drawn: None,
            stale: false,
            lines: 0,
            clears: 0,
            clear_due: false,
        };
        let read = vec![b'x'; 8192];
        let mut sent = 0;
        while !client.stale && sent < OUTPUT_FRAMES {
            client.send(read.clone(), 0);
            sent += 1;
        }
        assert!(client.stale);
        assert_eq!(frames.try_iter().count(), OUTPUT_BYTES / read.len());
    }
    /// A terminal that fell behind is drawn whole only once its queue has
    /// room for it in bytes too, not drawn and turned away meanwhile.
    #[test]
    fn a_terminal_behind_waits_for_room_in_bytes() {
        let (mut session, _keys) = session();
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        let queue = Arc::new(Queue::default());
        session.clients.push(Client {
            id: 1,
            output,
            queue: queue.clone(),
            generation: 1,
            size: (24, 80),
            drawn: None,
            stale: true,
            lines: 0,
            clears: 0,
            clear_due: false,
        });
        session.feed(b"SHOWN");
        queue.bytes.store(OUTPUT_BYTES, Ordering::Relaxed);
        session.draw();
        assert!(frames.try_recv().is_err());
        assert!(session.clients[0].stale);
        assert_eq!(session.clients[0].generation, 1);
        queue.bytes.store(0, Ordering::Relaxed);
        session.draw();
        assert!(frames.try_recv().is_ok());
        assert!(!session.clients[0].stale);
    }
    /// Lines drawn in DEC's line drawing set are kept as such, for a
    /// terminal drawn whole, and the set a program left is given to one
    /// taking the output as it comes next.
    #[test]
    fn line_drawing_is_kept_for_a_terminal_drawn_whole() {
        let (mut session, _keys) = session();
        session.feed(b"\x1b(0lqk\x1b(B\r\n\x1b(0x");
        assert!(session.parser.screen().contents().starts_with("┌─┐\n│"));
        let stream = &session.stream;
        let how = Whole {
            shown: None,
            rows: 24,
            lines: &[],
            modes: Some(stream),
            margins: Some(stream.margins(false)),
            autowrap: stream.autowrap_mode(),
            clear: false,
            charsets: stream.charsets(),
        };
        let drawn = whole(session.parser.screen(), how);
        assert!(drawn.starts_with(b"\x18\x1b\\\x1b(B\x1b)B\x0f"));
        assert!(drawn.ends_with(b"\x1b(0"));
    }
    /// A terminal drawn from the screen loses the mouse reporting of a
    /// program that left the alternate screen.
    #[test]
    fn a_drawn_terminal_stops_reporting_the_mouse_with_the_program() {
        let (mut session, _keys) = session();
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        session.clients.push(Client {
            id: 1,
            output,
            queue: Arc::new(Queue::default()),
            generation: 0,
            size: (30, 100),
            drawn: Some(session.parser.screen().clone()),
            stale: false,
            lines: 0,
            clears: 0,
            clear_due: false,
        });
        let mut terminal = crate::terminal::parser::new_parser(30, 100);
        let mut step = |session: &mut RemoteSession, bytes: &[u8]| {
            session.feed(bytes);
            session.pass_on();
            session.draw();
            while let Ok(frame) = frames.try_recv() {
                terminal.process(&frame.bytes);
            }
            terminal.screen().mouse_protocol_mode()
        };
        let editor = step(&mut session, b"\x1b[?1049h\x1b[?1000h\x1b[?1006hEDITOR");
        assert_eq!(editor, vt100::MouseProtocolMode::PressRelease);
        let shell = step(&mut session, b"\x1b[?1000l\x1b[?1006l\x1b[?1049lSHELL");
        assert_eq!(shell, vt100::MouseProtocolMode::None);
    }
    /// A terminal drawn from the screen that grows, pulling lines down
    /// from its scrollback, is drawn again, though the shell keeps its size.
    #[test]
    fn a_drawn_terminal_that_grows_is_drawn_again() {
        let (mut session, _keys) = session();
        let mut frames = vec![];
        for (id, size) in [(1, (24, 80)), (2, (30, 100))] {
            let (output, received) = mpsc::sync_channel(OUTPUT_FRAMES);
            session.clients.push(Client {
                id,
                output,
                queue: Arc::new(Queue::default()),
                generation: 0,
                size,
                drawn: (id == 2).then(|| session.parser.screen().clone()),
                stale: false,
                lines: 0,
                clears: 0,
                clear_due: false,
            });
            frames.push(received);
        }
        let mut terminal = crate::terminal::parser::new_parser(30, 100);
        for i in 0..50 {
            terminal.process(format!("old {i}\r\n").as_bytes());
        }
        terminal.process(b"\x1b[2J\x1b[H");
        session.feed(b"FIRST\r\nSECOND");
        session.pass_on();
        session.draw();
        while let Ok(frame) = frames[1].try_recv() {
            terminal.process(&frame.bytes);
        }
        assert!(terminal.screen().contents().starts_with("FIRST\nSECOND"));
        terminal
            .screen_mut()
            .set_size(40.try_into().unwrap(), 100.try_into().unwrap());
        session.clients[1].size = (40, 100);
        session.fit(Some(2));
        while let Ok(frame) = frames[1].try_recv() {
            terminal.process(&frame.bytes);
        }
        assert!(terminal.screen().contents().starts_with("FIRST\nSECOND"));
    }
    /// A terminal drawn from the screen, on the alternate one when a
    /// program leaves it and `clear` runs, clears the main screen's
    /// scrollback, not the alternate one's.
    #[test]
    fn a_drawn_terminal_clears_the_scrollback_of_the_main_screen() {
        let (mut session, _keys) = session();
        session.feed(b"\x1b[?1049hIN-PROGRAM");
        let (output, frames) = mpsc::sync_channel(OUTPUT_FRAMES);
        session.clients.push(Client {
            id: 1,
            output,
            queue: Arc::new(Queue::default()),
            generation: 0,
            size: (30, 100),
            drawn: Some(session.parser.screen().clone()),
            stale: false,
            lines: 0,
            clears: 0,
            clear_due: false,
        });
        let mut terminal = crate::terminal::parser::new_parser(30, 100);
        for i in 0..50 {
            terminal.process(format!("old {i}\r\n").as_bytes());
        }
        terminal.process(b"\x1b[?1049hIN-PROGRAM");
        session.feed(b"\x1b[?1049l\x1b[H\x1b[2J\x1b[3J");
        session.pass_on();
        while let Ok(frame) = frames.try_recv() {
            terminal.process(&frame.bytes);
        }
        assert!(!terminal.screen().alternate_screen());
        terminal.screen_mut().set_scrollback(100);
        assert_eq!(terminal.screen().scrollback(), 0);
        assert_eq!(session.clients[0].clears, 1);
    }
    #[test]
    fn a_shell_that_ended_lets_go_of_what_it_held() {
        let (mut session, keys) = session();
        session.history.push_back(Line {
            text: "kept".into(),
            wrapped: false,
        });
        session.history_bytes = 4;
        session.end();
        assert!(session.ended && session.master.is_none());
        assert!(session.history.is_empty() && session.history_bytes == 0);
        let (rows, cols) = session.parser.screen().size();
        assert_eq!((rows.get(), cols.get()), (1, 1));
        // No sender is left for the thread that writes the keys.
        assert!(keys.recv().is_err());
        // A size asked for later changes nothing.
        session.resize((30, 100)).unwrap();
    }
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
