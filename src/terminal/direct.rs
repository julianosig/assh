//! Transparent terminal stream. Render through the real terminal, without VT100 re-encoding.
use crate::{
    config::Config,
    i18n::Text,
    remote::{ssh::Backoff, transfer, upload::Progress},
    terminal::{
        idle::{Activity, Idle},
        session::Session,
        status::{Notice, SessionStatus},
    },
};
use anyhow::Result;
use std::{io::Write, time::Instant};

struct RawGuard;
impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = std::io::stdout().write_all(
            b"\x18\x1b\\\x1b[r\x1b[?6l\x1b[?1007h\x1b[?9;1000;1002;1003;1005;1006;1015;1016l\x1b[?2004l\x1b[<99u\x1b[?1004l\x1b[?7h\x1b[0 q\x1b(B\x1b)B\x0f\x1b[?1049l\x1b[<99u\x1b[0m\x1b[?25h",
        );
    }
}

#[derive(Debug)]
pub enum Exit {
    Tunnel,
    Dashboard,
    SessionEnded,
    Failed(u32, String),
    Quit,
    /// Nobody typed for the configured time: the caller locks the
    /// interface and attaches this tab again after the password.
    Locked,
    /// Opens the next or the previous tab; `rest` holds the keys that came
    /// after the shortcut in the same read: they belong to that tab.
    Next {
        rest: Vec<u8>,
    },
    Previous {
        rest: Vec<u8>,
    },
    /// Opens the tab with this number. `typed_enter` says the number was
    /// confirmed with Enter; otherwise the Enter that may follow is still
    /// the number's.
    /// `rest` holds the keys that came after the number in the same read:
    /// they belong to the tab it opens.
    Select {
        tab: usize,
        typed_enter: bool,
        rest: Vec<u8>,
    },
    /// The tab frame or the footer was shown or hidden: the caller attaches
    /// this same tab again, which lays the screen out anew as a tab switch
    /// does. The choice itself is in [`Tabs::chrome`].
    Relayout,
}

enum OperationResult {
    Paste(String),
    /// Where the file went, and whether it is on the clipboard too.
    Download {
        path: std::path::PathBuf,
        copied: bool,
    },
}
struct Operation {
    result: tokio::sync::oneshot::Receiver<Result<OperationResult>>,
    _task: crate::terminal::async_io::Task<()>,
}
fn operation(future: impl Future<Output = Result<OperationResult>> + Send + 'static) -> Operation {
    let (tx, result) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let _ = tx.send(future.await);
        crate::terminal::async_io::changed();
    });
    Operation {
        result,
        _task: crate::terminal::async_io::Task(task),
    }
}

/// The upload box as last drawn: where, and what it said.
/// Follows the terminal's size: the footer, the shell and the view take
/// it, and what the footer reserves is laid out again.
fn follow_size(
    footer: &mut crate::terminal::footer::Footer,
    session: &mut Session,
    viewport: &mut crate::terminal::scroll::View,
    overlay: &mut Option<Overlay>,
    output: &mut Vec<u8>,
) -> Result<()> {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let resized = footer.resize(cols, rows);
    session.resize(footer.content_rows(), cols);
    if resized {
        viewport.resize(footer.content_rows(), cols);
        footer.reserve(session.parser.screen(), output)?;
        // The box was laid out for the old size: the whole shell area is
        // painted back, and the box drawn again where it now goes.
        if overlay.take().is_some() && !viewport.active() {
            footer.paint_view(session.parser.screen(), session.stream.autowrap(), output)?;
        }
    }
    Ok(())
}

struct Overlay {
    rect: crate::terminal::progress::Rect,
    lines: Vec<String>,
}

/// Paints back what the upload box covers, if it is drawn.
fn erase(
    overlay: &mut Option<Overlay>,
    footer: &crate::terminal::footer::Footer,
    screen: &vt100::Screen,
    output: &mut Vec<u8>,
) -> Result<()> {
    if let Some(drawn) = overlay.take() {
        footer.paint_rows(screen, drawn.rect.top, drawn.rect.height, output)?;
    }
    Ok(())
}

/// Draws the upload box for `upload`, unless it already shows just that.
fn show_overlay(
    overlay: &mut Option<Overlay>,
    footer: &crate::terminal::footer::Footer,
    screen: &vt100::Screen,
    wanted: Option<(crate::terminal::progress::Rect, Vec<String>)>,
    output: &mut Vec<u8>,
) -> Result<()> {
    let Some((rect, lines)) = wanted else {
        return erase(overlay, footer, screen, output);
    };
    if overlay
        .as_ref()
        .is_some_and(|drawn| drawn.rect == rect && drawn.lines == lines)
    {
        return Ok(());
    }
    if overlay.as_ref().is_some_and(|drawn| drawn.rect != rect) {
        erase(overlay, footer, screen, output)?;
    }
    if footer.draw_overlay(screen, rect, &lines, output)? {
        *overlay = Some(Overlay { rect, lines });
    }
    Ok(())
}

/// The upload box for the upload under way, placed for the terminal's size
/// now, once it has run long enough to show; at once when a box is already
/// drawn, as it moves on to the next file.
fn upload_box(
    text: &Text,
    footer: &crate::terminal::footer::Footer,
    uploading: Option<&Progress>,
    drawn: bool,
) -> Option<(crate::terminal::progress::Rect, Vec<String>)> {
    let upload = uploading?.snapshot()?;
    if !drawn && upload.started.elapsed() < crate::terminal::progress::SHOW_AFTER {
        return None;
    }
    let rect = crate::terminal::progress::place(footer.content_rows(), footer.cols())?;
    let lines = crate::terminal::progress::lines(text, &upload, rect.width);
    Some((rect, lines))
}

/// The open tabs as the top frame lists them, and which one this is.
pub struct Tabs {
    pub current: usize,
    pub titles: Vec<String>,
    /// The latest load sample of the tab's server, kept by a watcher that
    /// outlives this attachment; `None` shows no gauges.
    pub gauges: Option<crate::remote::metrics::Slot>,
    /// Which parts of the frame are shown. A toggle writes the new choice
    /// here at once, so the caller keeps it whatever ends the attachment.
    pub chrome: std::sync::Arc<std::sync::Mutex<crate::terminal::footer::Chrome>>,
    /// Until when an Enter that comes first is taken as meant for the tab
    /// number that opened this tab, and dropped.
    pub late_enter: Option<Instant>,
    /// The keys assh read, such as those that switch tabs, whose release
    /// in the kitty keyboard's encoding is still to come: it is no
    /// program's, and is dropped wherever it comes. Kept here, so the
    /// caller keeps it whatever ends the attachment.
    pub unreleased: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    /// Keys that came after the number, in the read that opened this tab,
    /// and what the dashboard read of a sequence or paste that has begun:
    /// read first, before the terminal.
    pub input: Vec<u8>,
    /// How far this attachment is into a paste (see
    /// `PasteRouter::shared_state`): when it ends in the middle of one, the
    /// dashboard drops its rest.
    pub paste_state: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

/// A sample older than this is drawn as no longer current.
const GAUGES_STALE: std::time::Duration = std::time::Duration::from_secs(6);

/// What the gauges' row shows from `slot`: nothing yet, a current sample or
/// an old one.
fn gauges_view(slot: &crate::remote::metrics::Slot) -> crate::terminal::gauges::View {
    let latest = *slot.lock().unwrap_or_else(|poison| poison.into_inner());
    crate::terminal::gauges::View {
        sample: latest.map(|(sample, _)| sample),
        stale: latest.is_some_and(|(_, at)| at.elapsed() > GAUGES_STALE),
    }
}

pub async fn run(
    config: &Config,
    session: &mut Session,
    running: &std::sync::atomic::AtomicBool,
    tabs: Tabs,
    text: &'static Text,
    idle: &mut Idle,
    rename: impl FnMut(&str) -> Result<String>,
) -> Result<Exit> {
    let result = run_inner(config, session, running, tabs, text, idle, rename).await;
    // Cancelling a transfer must not leave subsequent keyboard input deferred.
    session.deferred_input = None;
    if matches!(
        result,
        Ok(Exit::Dashboard
            | Exit::Tunnel
            | Exit::Next { .. }
            | Exit::Previous { .. }
            | Exit::Select { .. }
            | Exit::Relayout
            | Exit::Locked)
    ) && session.outdated.is_none()
    {
        session.status = SessionStatus::SavedConnected;
    }
    result
}

async fn run_inner(
    config: &Config,
    session: &mut Session,
    running: &std::sync::atomic::AtomicBool,
    tabs: Tabs,
    text: &'static Text,
    idle: &mut Idle,
    mut rename: impl FnMut(&str) -> Result<String>,
) -> Result<Exit> {
    let t = &text.term;
    let saved = session.saved.clone();
    saved.validate()?;
    let restoring = session.process.is_some();
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let mut footer = crate::terminal::footer::Footer::new(cols, rows, text);
    let Tabs {
        current: tab_index,
        titles,
        gauges,
        chrome: chosen,
        late_enter: reserved_enter,
        unreleased: owed,
        input: mut carried,
        paste_state,
    } = tabs;
    let mut paste_shared = 0u8;
    // The frame this attachment is laid out with.
    let chrome = *chosen.lock().unwrap_or_else(|poison| poison.into_inner());
    footer = footer.with_chrome(chrome);
    // The gauges' row is there from the start, filled in as samples come,
    // so the shell is never resized for it in the middle of its output.
    if let Some(slot) = &gauges {
        footer = footer.with_gauges_row();
        footer.set_gauges(gauges_view(slot));
    }
    let mut current_title = titles
        .get(tab_index)
        .cloned()
        .unwrap_or_else(|| saved.display_title().to_string());
    let titles_len = titles.len();
    footer.set_tabs(tab_index, titles);
    session.resize(footer.content_rows(), cols);
    if restoring {
        if let Some(process) = &mut session.process {
            for _ in 0..128 {
                let Ok(bytes) = process.output.try_recv() else {
                    break;
                };
                session.stream.feed(&bytes);
                session.parser.process(session.stream.shown(&bytes));
            }
        }
    } else {
        session.spawn(config).await?;
    }
    // The connection pasted files go through, ready before the first paste.
    crate::remote::mux::warm(config, &saved.host);
    session.stopped = false;
    // Opened by the person: no longer waiting to be retried.
    session.failed = false;
    crossterm::terminal::enable_raw_mode()?;
    let _guard = RawGuard;
    let input = crate::terminal::async_io::TerminalFd::duplicate(0)?;
    let display = crate::terminal::async_io::TerminalFd::duplicate(1)?;
    let mut output = Vec::new();
    footer.own_screen(session.parser.screen(), &mut output)?;
    footer.reserve(session.parser.screen(), &mut output)?;
    if restoring {
        footer.bring_back(session.parser.screen(), &session.stream, &mut output)?;
    }
    let mut status = if restoring {
        Notice::ok(t.resumed)
    } else {
        Notice::busy(text.status.connecting)
    };
    let mut awaiting_output = !restoring;
    let mut prefix = false;
    // A tab number typed after the prefix, until Enter opens that tab. It
    // lives in this loop, so a number and its Enter that arrive in one read
    // are handled like keys typed one by one.
    let mut tab_number: Option<String> = None;
    // Whether a change of the frame waits to be applied.
    let mut relayout = false;
    // The terminal's modes as a frozen view began: output while it lasts
    // reaches no terminal, so a change to them attaches the tab again as
    // it ends, as a tab switch does.
    let mut frozen_modes: Option<Modes> = None;
    let mut modes_changed = false;
    // When the number opens by itself, if no other digit comes first.
    let mut number_due: Option<Instant> = None;
    // Until when an Enter is taken as meant for a number that opened
    // nothing by itself, instead of reaching the shell.
    let mut late_enter: Option<Instant> = reserved_enter;
    let mut unreleased = Owed::take(owed);
    let mut replies = Replies::default();
    // Since when the number has been waiting for a sequence to settle; one
    // whose end never comes stops being waited for.
    let mut number_postponed: Option<Instant> = None;
    // A sequence the terminal sent while a number is being typed, such as a
    // reply or a mouse report: skipped whole, and the number stays.
    // Bounded, so a sequence that never ends cannot swallow the keyboard.
    let mut skipping: Option<(Sequence, usize)> = None;
    // Whether what is skipped began in what the dashboard handed over: an
    // opener in it goes back to the paste handling as one waited on long.
    let mut skipped_handed = false;
    // Whether it began with no connection: an opener in it goes back as
    // one that cannot be sent, should the connection come back meanwhile.
    let mut skipped_unsent = false;
    // When an Esc that may be a key of its own arrived; if nothing follows it
    // soon, it was the key, and it cancels the number.
    let mut number_escape: Option<Instant> = None;
    let mut prefix_byte = 0u8;
    // The tab chosen with the arrows after the prefix, opened by Enter.
    let mut picking: Option<usize> = None;
    let mut paste = PasteRouter::default();
    let mut activity = Activity::default();
    let mut backoff = Backoff::default();
    let mut retry_at = Instant::now();
    let mut started = Instant::now();
    let mut viewport = crate::terminal::scroll::View::default();
    let mut select_requested = false;
    let mut live_requested = false;
    let mut pending: Option<Operation> = None;
    // How far the pending upload is, and the box that shows it, if drawn.
    let mut uploading: Option<std::sync::Arc<Progress>> = None;
    let mut overlay: Option<Overlay> = None;
    let mut refresh = tokio::time::interval(std::time::Duration::from_millis(100));
    while running.load(std::sync::atomic::Ordering::Relaxed) {
        // What a pending number set aside of a paste's opener is shared
        // too, so that it is not lost whatever ends this attachment.
        publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
        if idle.expired() {
            return Ok(Exit::Locked);
        }
        if let Some(job) = &mut pending
            && let Ok(result) = job.result.try_recv()
        {
            pending = None;
            uploading = None;
            erase(&mut overlay, &footer, session.parser.screen(), &mut output)?;
            let deferred = session.deferred_input.take();
            match result {
                Ok(OperationResult::Paste(text)) => {
                    paste_text(session, &text)?;
                    status = Notice::ok(t.clipboard_sent);
                }
                Ok(OperationResult::Download { path, copied }) => {
                    status = Notice::ok((t.file_saved)(&home_relative(&path), copied));
                }
                Err(error) if crate::remote::bootstrap::outdated(&error).is_some() => {
                    // Stopped on a server newer than this client: the
                    // dashboard says why.
                    session.failed_with(config, error);
                    publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                    return Ok(Exit::Dashboard);
                }
                Err(error) => status = Notice::error((t.transfer_error)(&error.to_string())),
            }
            if let Some(bytes) = deferred {
                write_input(session, &bytes)?;
            }
            footer.invalidate();
        }
        follow_size(
            &mut footer,
            session,
            &mut viewport,
            &mut overlay,
            &mut output,
        )?;
        // The gauges follow every sample. Under a frozen view only their row
        // is drawn again; otherwise the footer draws it with the rest.
        if let Some(slot) = &gauges
            && footer.set_gauges(gauges_view(slot))
            && viewport.active()
        {
            footer.draw_gauges_only(&mut output)?;
        }
        match (&frozen_modes, viewport.active()) {
            (None, true) => {
                frozen_modes = Some(terminal_modes(session.parser.screen(), &session.stream));
            }
            (Some(modes), false) => {
                modes_changed |= *modes != terminal_modes(session.parser.screen(), &session.stream);
                frozen_modes = None;
            }
            _ => {}
        }
        if let Some(process) = &mut session.process {
            for _ in 0..4 {
                let Ok(bytes) = process.output.try_recv() else {
                    break;
                };
                if awaiting_output {
                    status = Notice::ok(t.active);
                    awaiting_output = false;
                }
                session.attached = true;
                // The display must match the shell's screen before its
                // output moves things around.
                erase(&mut overlay, &footer, session.parser.screen(), &mut output)?;
                let start = output.len();
                footer.output(
                    &bytes,
                    &mut session.parser,
                    &mut session.stream,
                    &mut output,
                )?;
                if viewport.active() {
                    output.truncate(start);
                }
            }
            output.flush()?;
            if started.elapsed().as_secs() > 60 {
                backoff.reset();
            }
            if let Some(exit_status) = process.child.try_wait()? {
                erase(&mut overlay, &footer, session.parser.screen(), &mut output)?;
                for bytes in process.final_output().await {
                    footer.output(
                        &bytes,
                        &mut session.parser,
                        &mut session.stream,
                        &mut output,
                    )?;
                }
                output.flush()?;
                if exit_status.code().unwrap_or(1) != 255 {
                    return Ok(if exit_status.code().unwrap_or(1) == 0 {
                        Exit::SessionEnded
                    } else {
                        Exit::Failed(
                            exit_status.code().unwrap_or(1) as u32,
                            session.parser.screen().contents(),
                        )
                    });
                }
                session.process = None;
                session.attached = false;
                // The server is asked its version again before the next
                // try: another computer may have updated it meanwhile.
                crate::remote::bootstrap::invalidate(config, &session.saved.host);
                retry_at = Instant::now() + backoff.next(config.reconnect_max_seconds);
                footer.reset_stream(&mut output)?;
                status = Notice::busy(t.reconnecting_retry);
            }
        } else if Instant::now() >= retry_at {
            let ready = match session.prepare(config) {
                Ok(ready) => ready,
                // Stopped on a server newer than this client, which
                // another computer updated meanwhile: the dashboard says why.
                Err(error) if crate::remote::bootstrap::outdated(&error).is_some() => {
                    session.failed_with(config, error);
                    publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                    return Ok(Exit::Dashboard);
                }
                Err(error) => return Err(error),
            };
            match if ready {
                session.spawn(config).await
            } else {
                Ok(())
            } {
                Ok(()) => {
                    started = Instant::now();
                    awaiting_output = true;
                    footer.reserve(session.parser.screen(), &mut output)?;
                }
                Err(error) => {
                    status = Notice::error((t.failure)(&error.to_string()));
                    footer.invalidate();
                    retry_at = Instant::now() + backoff.next(config.reconnect_max_seconds);
                }
            }
        }
        // A frame change asked for: the tab is attached again with it, but
        // never in the middle of a sequence of the shell's output, nor while
        // a transfer it would cancel is under way.
        if footer.boundary() {
            if live_requested {
                viewport.live();
                live_requested = false;
                select_requested = false;
            }
            if select_requested {
                viewport.select(session.parser.screen());
                select_requested = false;
            }
            if viewport.dirty {
                footer.select_locally(viewport.selection, session.parser.screen(), &mut output)?;
                footer.paint_view(
                    viewport.screen(session.parser.screen()),
                    session.stream.autowrap(),
                    &mut output,
                )?;
                overlay = None;
                footer.invalidate();
                let message = if viewport.active() {
                    Notice::ok(viewport.status(text))
                } else {
                    status.clone()
                };
                footer.draw(
                    viewport.screen(session.parser.screen()),
                    &saved.host,
                    &message,
                    prefix,
                    &mut output,
                )?;
                if viewport.active() {
                    output.extend_from_slice(b"\x1b[?25l");
                }
                viewport.dirty = false;
            }
        }
        if !viewport.active() {
            let typing = tab_number
                .as_deref()
                .map(|digits| Notice::ok((t.tab_number)(digits)));
            footer.draw(
                session.parser.screen(),
                &saved.host,
                typing.as_ref().unwrap_or(&status),
                prefix,
                &mut output,
            )?;
            let wanted = if prefix {
                crate::terminal::shortcuts::layout(text, footer.content_rows(), footer.cols())
            } else {
                upload_box(text, &footer, uploading.as_deref(), overlay.is_some())
            };
            show_overlay(
                &mut overlay,
                &footer,
                session.parser.screen(),
                wanted,
                &mut output,
            )?;
        }
        // Every wait below races the lock deadline, so neither a terminal
        // that stopped reading nor a silent keyboard can postpone the lock.
        tokio::select! {
            written = display.write_all(&output) => written?,
            () = idle.wait() => return Ok(Exit::Locked),
        }
        output.clear();
        // A change of the frame asked for is applied once what the shell
        // sent so far is on screen, the stream is at a safe point, and no
        // paste or transfer would be cut short by attaching again.
        if (relayout || modes_changed)
            && footer.boundary()
            && pending.is_none()
            && paste.is_idle()
            // A shortcut, a tab number or a tab chosen with the arrows,
            // half done, finishes first.
            && !prefix
            && tab_number.is_none()
            && picking.is_none()
        {
            return Ok(Exit::Relayout);
        }
        let mut bytes = [0; 8192];
        let escape_deadline = paste.deadline().map(tokio::time::Instant::from_std);
        let lone_escape = number_escape
            .filter(|_| matches!(skipping, Some((Sequence::Start, _))))
            .map(|time| {
                tokio::time::Instant::from_std(time + std::time::Duration::from_millis(30))
            });
        let number_deadline = number_due
            .filter(|_| tab_number.is_some())
            .map(tokio::time::Instant::from_std);
        // Output still queued goes out on the next round at once: the
        // notification that it came may already have been taken.
        let output_waiting = session
            .process
            .as_ref()
            .is_some_and(|process| !process.output.is_empty());
        // Keys typed after a number in the read that switched to this tab
        // come first, as if they had just been read here.
        let n = if !carried.is_empty() {
            carried.len()
        } else {
            tokio::select! {
                n = input.read(&mut bytes) => n?,
                _ = async { if let Some(deadline) = number_deadline { tokio::time::sleep_until(deadline).await; } else { std::future::pending::<()>().await; } } => {
                    // The lock comes first, and an Esc still being told apart
                    // from a sequence decides before the number does.
                    if idle.expired() {
                        return Ok(Exit::Locked);
                    }
                    // A sequence still arriving (an Esc, a paste's opener) is
                    // settled first: it may end the number.
                    let since = *number_postponed.get_or_insert_with(Instant::now);
                    if skipping.is_some() && since.elapsed() < std::time::Duration::from_millis(250) {
                        number_due = Some(Instant::now() + std::time::Duration::from_millis(31));
                        continue;
                    }
                    // The start of a paste's opener the number had set aside:
                    // whoever reads next drops the paste it opens.
                    let opener = skipping
                        .take()
                        .and_then(|(sequence, _)| sequence.opener_len())
                        .filter(|_| paste.is_idle());
                    number_escape = None;
                    number_postponed = None;
                    number_due = None;
                    footer.invalidate();
                    if let Some(mut digits) = tab_number.take() {
                        match number_key(&mut digits, b'\r', titles_len) {
                            NumberKey::Open(index) if index != tab_index => {
                                // The opener goes with the switch, as a paste
                                // in its read does: its rest follows it there.
                                let rest = opener.map_or_else(Vec::new, |len| {
                                    b"\x1b[200~"[..usize::from(len)].to_vec()
                                });
                                // It is no longer this tab's to share.
                                publish(&paste_state, &mut paste_shared, &paste, None);
                                return Ok(Exit::Select {
                                    tab: index,
                                    typed_enter: false,
                                    rest,
                                });
                            }
                            // This very tab: nothing to switch, but the Enter
                            // that may follow is still the number's.
                            NumberKey::Open(_) => {
                                late_enter = Some(Instant::now() + LATE_ENTER);
                            }
                            NumberKey::Missing(typed) => {
                                status = Notice::error((t.no_such_tab)(&typed));
                                late_enter = Some(Instant::now() + LATE_ENTER);
                            }
                            _ => {}
                        }
                    }
                    // Staying here, the opener goes back to this tab's paste
                    // handling, so the paste's rest is read as a paste.
                    if let Some(len) = opener {
                        paste.began_unsent = skipped_unsent;
                        for &byte in &b"\x1b[200~"[..usize::from(len)] {
                            paste.push(byte);
                            paste.begin_unsent(session.process.is_some());
                        }
                        if skipped_handed {
                            paste.inherit();
                        }
                        paste_shared = paste.shared_state();
                        paste_state.store(paste_shared, std::sync::atomic::Ordering::Relaxed);
                    }
                    continue;
                },
                _ = async { if let Some(deadline) = lone_escape { tokio::time::sleep_until(deadline).await; } else { std::future::pending::<()>().await; } } => {
                    skipping = None;
                    number_escape = None;
                    tab_number = None;
                    footer.invalidate();
                    continue;
                },
                () = idle.wait() => return Ok(Exit::Locked),
                _ = refresh.tick() => { continue; },
                () = std::future::ready(()), if output_waiting => { continue; },
                _ = crate::terminal::async_io::CHANGED.notified() => { continue; },
                _ = async { if let Some(deadline) = escape_deadline { tokio::time::sleep_until(deadline).await; } else { std::future::pending::<()>().await; } } => {
                    if let Some(bytes) = paste.flush_escape() { if viewport.active() { live_requested=true; } else { write_input(session, &bytes)?; } }
                    let state = paste.shared_state();
                    if state != paste_shared {
                        paste_shared = state;
                        paste_state.store(state, std::sync::atomic::Ordering::Relaxed);
                    }
                    continue;
                },
            }
        };
        if n == 0 {
            return Ok(Exit::Dashboard);
        }
        // Keys typed right after the window changed size, or its font, go
        // to a shell of the new size: what they run is laid out for it.
        follow_size(
            &mut footer,
            session,
            &mut viewport,
            &mut overlay,
            &mut output,
        )?;
        // A queue rather than the read itself, so that a paste opener the
        // number skipped can be handed back to the paste handling below.
        // What was handed over is read whole, in one go: a tab that stopped
        // between parts of it would leave the rest unaccounted for.
        let handed = !carried.is_empty();
        let mut queue: std::collections::VecDeque<u8> = if carried.is_empty() {
            bytes[..n].iter().copied().collect()
        } else {
            // What the dashboard shared for it holds until it is read, from
            // here: this tab's own state replaces it before every byte.
            paste_shared = paste_state.load(std::sync::atomic::Ordering::Relaxed);
            std::mem::take(&mut carried).into()
        };
        // Input that arrives past the deadline is dropped unread: it may be
        // the first keys of whoever found the terminal unattended. Where a
        // paste in it begins or ends is still kept, for the lock to drop
        // the rest of one, and only up to its end.
        if idle.expired() {
            leave_unread(&mut queue, &mut paste);
            publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
            return Ok(Exit::Locked);
        }
        if paste.paste.is_some() {
            paste.paste_since = Some(Instant::now());
        }
        let mut handled = 0usize;
        while let Some(mut byte) = queue.pop_front() {
            // A long run of input, such as a large paste handed over, lets
            // the runtime go on now and then, and stops at the lock.
            handled += 1;
            if handled.is_multiple_of(HANDED_CHUNK) {
                tokio::task::yield_now().await;
                if idle.expired() {
                    queue.push_front(byte);
                    leave_unread(&mut queue, &mut paste);
                    publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                    return Ok(Exit::Locked);
                }
            }
            // As of the bytes before this one, which may end here.
            publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
            // A program that asked for the kitty keyboard's encoding gets
            // keys as sequences, the prefix included: those assh reads, the
            // prefix and what follows it, are read as the keys they are, and
            // their releases are not keys. Before the late Enter, which may
            // be one.
            if byte == 0x1b
                && paste.is_idle()
                && skipping.is_none()
                && let Some((key, length)) = kitty_key(queue.make_contiguous())
            {
                let reading = prefix || tab_number.is_some();
                // And the Enter a tab's number reserved, which no key let go
                // takes the place of.
                let late = late_enter.is_some() && (key.byte == Some(b'\r') || key.released);
                let read = key.released && key.byte.is_some_and(|key| unreleased.contains(&key));
                if reading
                    || late
                    || read
                    || key.byte.is_some_and(|key| PREFIX_BYTES.contains(&key))
                {
                    if key.released {
                        unreleased.retain(|&owed| Some(owed) != key.byte);
                        queue.drain(..length);
                        continue;
                    }
                    if let Some(key) = key.byte {
                        queue.drain(..length);
                        byte = key;
                        owe_release(&mut unreleased, key);
                    }
                } else if let Some(pressed) = key.byte.filter(|_| !key.released) {
                    // Pressed again for the program: the release is its.
                    unreleased.retain(|&owed| owed != pressed);
                }
            }
            // Only the very next key may be the late Enter. Replies the
            // terminal sends by itself, such as a mouse report or a colour,
            // are not keys and leave it waiting.
            if late_enter.is_some() && replies.key_ends(byte) {
                let until = late_enter.take();
                if matches!(byte, b'\r' | b'\n')
                    && until.is_some_and(|until| Instant::now() < until)
                {
                    continue;
                }
            }
            // Neither a skipped sequence nor the Esc that starts one counts
            // as typing: the terminal sends them by itself, and they must not
            // keep an unattended terminal from locking.
            if let Some(skipped) = &mut skipping {
                let step = take_skipped(skipped, &mut number_escape, byte, Instant::now());
                if skipped.0 == Sequence::Paste {
                    // A paste opener that arrived in pieces: the number ends
                    // and the opener goes back to be handled as a paste.
                    skipping = None;
                    number_escape = None;
                    tab_number = None;
                    footer.invalidate();
                    paste.began_unsent = skipped_unsent;
                    for &byte in b"\x1b[200~".iter().rev() {
                        queue.push_front(byte);
                    }
                    continue;
                }
                match step {
                    Step::More if skipped.1 <= 4096 => continue,
                    Step::More | Step::Done => {
                        skipping = None;
                        number_escape = None;
                        continue;
                    }
                    Step::NotSequence => {
                        // The Esc was a key of its own: it cancels the number,
                        // and this byte goes on as usual.
                        skipping = None;
                        number_escape = None;
                        tab_number = None;
                        footer.invalidate();
                    }
                }
            }
            if byte == 27 && tab_number.is_some() {
                if queue.iter().take(5).eq(b"[200~".iter()) {
                    // A paste ends the number and is handled as a paste.
                    tab_number = None;
                    footer.invalidate();
                } else {
                    skipping = Some((Sequence::Start, 0));
                    skipped_handed = handed;
                    skipped_unsent = session.process.is_none();
                    number_escape = Some(Instant::now());
                    continue;
                }
            }
            if let Some(digits) = &mut tab_number {
                idle.touch();
                footer.invalidate();
                match number_key(digits, byte, titles_len) {
                    NumberKey::Typing => {
                        number_due = Some(Instant::now() + TAB_NUMBER_IDLE);
                        continue;
                    }
                    NumberKey::Cancel => {
                        tab_number = None;
                        continue;
                    }
                    NumberKey::Open(index) => {
                        tab_number = None;
                        if index != tab_index {
                            return Ok(Exit::Select {
                                tab: index,
                                typed_enter: true,
                                rest: queue.drain(..).collect(),
                            });
                        }
                        continue;
                    }
                    NumberKey::Missing(typed) => {
                        tab_number = None;
                        status = Notice::error((t.no_such_tab)(&typed));
                        continue;
                    }
                    NumberKey::Other => tab_number = None,
                }
            }
            // A tab chosen with the arrows: more arrows move the choice, Enter
            // opens it and Esc gives up. Any other key gives up too, and goes
            // on as it would have; a report the terminal sends by itself, a
            // mouse's or the cursor's, goes on and leaves the choice. The
            // rest of a sequence already begun is gathered as usual.
            if let Some(picked) = picking
                && paste.is_idle()
            {
                if byte == 0x1b {
                    if let Some((key, length)) = arrow(queue.make_contiguous()) {
                        queue.drain(..length);
                        if !key.released {
                            idle.touch();
                            picking = Some(step_tab(picked, key.forward, titles_len));
                            footer.set_picked(picking);
                        }
                        continue;
                    }
                    // Enter and Esc as the kitty keyboard sends them; any
                    // other key it sends stays as it is, for the program.
                    if let Some((key, length)) = kitty_key(queue.make_contiguous())
                        && let Some(pressed @ (0x1b | b'\r')) = key.byte
                    {
                        queue.drain(..length);
                        if key.released {
                            unreleased.retain(|&owed| owed != pressed);
                            continue;
                        }
                        owe_release(&mut unreleased, pressed);
                        idle.touch();
                        picking = None;
                        footer.set_picked(None);
                        if pressed == b'\r' && picked != tab_index {
                            return Ok(Exit::Select {
                                tab: picked,
                                typed_enter: true,
                                rest: queue.drain(..).collect(),
                            });
                        }
                        continue;
                    }
                    // A lone Esc: never the program's.
                    if queue.is_empty() {
                        idle.touch();
                        picking = None;
                        footer.set_picked(None);
                        continue;
                    }
                }
                if !(byte == 0x1b && is_report(queue.make_contiguous())) {
                    picking = None;
                    footer.set_picked(None);
                    if byte == b'\r' {
                        idle.touch();
                        if picked != tab_index {
                            return Ok(Exit::Select {
                                tab: picked,
                                typed_enter: true,
                                rest: queue.drain(..).collect(),
                            });
                        }
                        continue;
                    }
                }
            }
            if paste.is_idle() && PREFIX_BYTES.contains(&byte) && !prefix {
                idle.touch();
                prefix = true;
                prefix_byte = byte;
                footer.invalidate();
                continue;
            }
            // The key after the prefix, whatever it does, closes the box of
            // shortcuts first: a prompt or a download may take a while
            // before the next drawing.
            if prefix && overlay.is_some() {
                erase(&mut overlay, &footer, session.parser.screen(), &mut output)?;
                if !show(&display, &output, idle).await? {
                    queue.push_front(byte);
                    leave_unread(&mut queue, &mut paste);
                    publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                    return Ok(Exit::Locked);
                }
                output.clear();
            }
            // An arrow after the prefix chooses the next or previous tab,
            // which Enter opens; with only this tab, it does nothing.
            if prefix
                && byte == 0x1b
                && let Some((key, length)) = arrow(queue.make_contiguous())
            {
                queue.drain(..length);
                if !key.released {
                    idle.touch();
                    prefix = false;
                    footer.invalidate();
                    if titles_len > 1 {
                        picking = Some(step_tab(tab_index, key.forward, titles_len));
                        footer.set_picked(picking);
                    }
                }
                continue;
            }
            // An Escape after the prefix ends the shortcut unused. Alone, it
            // only closes the box, and never reaches the program, which it
            // would interrupt; with more after it, it may open a paste,
            // which is read below as one.
            if prefix && byte == 0x1b {
                prefix = false;
                footer.invalidate();
                if queue.is_empty() {
                    continue;
                }
            }
            if prefix {
                idle.touch();
                prefix = false;
                footer.invalidate();
                if byte == prefix_byte {
                    write_input(session, &[byte])?;
                    continue;
                }
                if byte == b'm' {
                    if viewport.selection {
                        live_requested = true;
                    } else {
                        select_requested = true;
                    }
                    continue;
                }
                if viewport.active() {
                    live_requested = true;
                }
                match byte {
                    b't' => {
                        leave_unread(&mut queue, &mut paste);
                        publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                        return Ok(Exit::Tunnel);
                    }
                    // Applied once the stream is at a safe point and no
                    // transfer is under way, below.
                    b'h' | b'f' => {
                        let mut wanted = chosen.lock().unwrap_or_else(|poison| poison.into_inner());
                        if byte == b'h' {
                            wanted.header = !wanted.header;
                        } else {
                            wanted.footer = !wanted.footer;
                        }
                        // Toggled back before it applied: nothing to redo.
                        relayout = *wanted != chrome;
                    }
                    b'd' => {
                        leave_unread(&mut queue, &mut paste);
                        publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                        return Ok(Exit::Dashboard);
                    }
                    b'q' => return Ok(Exit::Quit),
                    b']' | b'/' => {
                        return Ok(Exit::Next {
                            rest: queue.drain(..).collect(),
                        });
                    }
                    b'[' => {
                        return Ok(Exit::Previous {
                            rest: queue.drain(..).collect(),
                        });
                    }
                    // With no tab of two digits the number is complete at
                    // once; what came with it in the same read goes to the
                    // tab it opens, a paste included.
                    digit @ b'0'..=b'9' if titles_len <= SINGLE_DIGIT_TABS => {
                        let index = usize::from(digit - b'0');
                        if index >= titles_len {
                            status = Notice::error((t.no_such_tab)(&char::from(digit).to_string()));
                        } else if index != tab_index {
                            let mut rest: Vec<u8> = queue.drain(..).collect();
                            // An Enter typed for the number is used up here,
                            // so it can never reach the tab however long the
                            // tab takes to open.
                            let typed_enter = take_first_enter(&mut rest, &mut unreleased);
                            return Ok(Exit::Select {
                                tab: index,
                                typed_enter,
                                rest,
                            });
                        }
                        // Also on this very tab: the Enter that may follow
                        // is the number's.
                        late_enter = Some(Instant::now() + LATE_ENTER);
                    }
                    digit @ b'0'..=b'9' => {
                        tab_number = Some(char::from(digit).to_string());
                        number_due = Some(Instant::now() + TAB_NUMBER_IDLE);
                        number_postponed = None;
                    }
                    b',' => {
                        let Some(title) = prompt(
                            &(t.tab_name_prompt)(&current_title),
                            &mut footer,
                            (session.parser.screen(), &session.stream),
                            (&input, &display),
                            (&mut queue, &mut paste),
                            idle,
                        )
                        .await?
                        else {
                            leave_unread(&mut queue, &mut paste);
                            publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                            return Ok(Exit::Locked);
                        };
                        if !title.trim().is_empty() {
                            match rename(&title) {
                                Ok(title) => {
                                    current_title = title.clone();
                                    session.saved.set_title(&title)?;
                                    footer.rename_current(title);
                                    status = Notice::ok(t.name_saved);
                                }
                                Err(error) => {
                                    status = Notice::error((t.rename_error)(&error.to_string()));
                                }
                            }
                        }
                    }
                    b'r' => {
                        // The alias may name another server now: uploads
                        // must follow the terminal there. Not under an
                        // upload, which would be cut.
                        if pending.is_none() {
                            crate::remote::mux::discard(config, &saved.host);
                            crate::remote::mux::warm(config, &saved.host);
                        }
                        session.process = None;
                        session.attached = false;
                        retry_at = Instant::now();
                        backoff.reset();
                        footer.reset_stream(&mut output)?;
                        status = Notice::busy(t.reconnecting);
                    }
                    b'p' => {
                        if pending.is_none() {
                            let config = config.clone();
                            let host = saved.host.clone();
                            let name = saved.name.clone();
                            session.deferred_input = Some(Vec::new());
                            let progress = std::sync::Arc::new(Progress::default());
                            uploading = Some(progress.clone());
                            pending = Some(operation(async move {
                                transfer::clipboard_paste(
                                    &config,
                                    &host,
                                    Some(&name),
                                    Some(&progress),
                                )
                                .await
                                .map(OperationResult::Paste)
                            }));
                            status = Notice::ok(t.transferring_clipboard);
                        }
                    }
                    b'g' => {
                        // Checked first, so that no choice is made only to
                        // be thrown away.
                        if pending.is_some() {
                            status = Notice::error(t.transfer_busy);
                            continue;
                        }
                        // The browser draws over the shell, which must not
                        // be in the middle of a sequence of its output.
                        if !viewport.active() {
                            match settle(session, &mut footer, &display, idle).await? {
                                Some(true) => {}
                                Some(false) => {
                                    status = Notice::error(t.screen_busy);
                                    continue;
                                }
                                None => {
                                    leave_unread(&mut queue, &mut paste);
                                    publish(
                                        &paste_state,
                                        &mut paste_shared,
                                        &paste,
                                        skipping.as_ref(),
                                    );
                                    return Ok(Exit::Locked);
                                }
                            }
                        }
                        let remote = Remote {
                            config,
                            host: &saved.host,
                            session: &saved.name,
                        };
                        let Some(choice) = browse(
                            remote,
                            &mut footer,
                            session,
                            (&input, &display),
                            (&mut queue, &mut paste),
                            idle,
                            text,
                        )
                        .await?
                        else {
                            leave_unread(&mut queue, &mut paste);
                            publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                            return Ok(Exit::Locked);
                        };
                        if let Some(error) = choice.outdated {
                            session.failed_with(config, error);
                            leave_unread(&mut queue, &mut paste);
                            publish(&paste_state, &mut paste_shared, &paste, skipping.as_ref());
                            return Ok(Exit::Dashboard);
                        }
                        // Painted back as a view of the shell is, once its
                        // output, taken in meanwhile, is at a safe point.
                        viewport.dirty = true;
                        if choice.shell_wrote && awaiting_output {
                            status = Notice::ok(t.active);
                            awaiting_output = false;
                        }
                        if let Some((path, name)) = choice.choice {
                            let config = config.clone();
                            let host = saved.host.clone();
                            let connection = choice.connection;
                            pending = Some(operation(async move {
                                let path = match connection {
                                    Some(connection) => {
                                        transfer::download_over(connection, &path, &name).await?
                                    }
                                    // The browser could not list: the path
                                    // typed goes as the login user.
                                    None => {
                                        transfer::download_here(&config, &host, &path, &name)
                                            .await?
                                    }
                                };
                                let copied = {
                                    let path = path.clone();
                                    // A clipboard that fails leaves the file
                                    // saved all the same.
                                    tokio::task::spawn_blocking(move || {
                                        transfer::copy_download(&path).unwrap_or(false)
                                    })
                                    .await?
                                };
                                Ok(OperationResult::Download { path, copied })
                            }));
                            status = Notice::ok(t.downloading);
                        }
                    }
                    _ => {
                        status = Notice::error(t.unknown_shortcut);
                    }
                }
                continue;
            }
            let pasted = paste.push(byte);
            paste.begin_unsent(session.process.is_some());
            let state = paste.shared_state();
            if state != paste_shared {
                paste_shared = state;
                paste_state.store(state, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(event) = pasted {
                if is_input(&event, &mut activity) {
                    idle.touch();
                }
                if matches!(event, PasteEvent::TooLarge) {
                    status = Notice::error(t.paste_too_large);
                    continue;
                }
                if session.process.is_none() {
                    continue;
                }
                if matches!(event, PasteEvent::Paste(_)) && std::mem::take(&mut paste.unsent) {
                    if let PasteEvent::Paste(mut text) = event {
                        zeroize::Zeroize::zeroize(&mut text);
                    }
                    continue;
                }
                match event {
                    PasteEvent::TooLarge => {}
                    PasteEvent::Bytes(bytes) => {
                        if footer.boundary() {
                            match viewport.mouse(&bytes, session.parser.screen(), &footer) {
                                crate::terminal::scroll::Mouse::Local => continue,
                                crate::terminal::scroll::Mouse::Remote(bytes) => {
                                    write_input(session, &bytes)?;
                                    continue;
                                }
                                crate::terminal::scroll::Mouse::Unrelated => {}
                            }
                        } else if bytes.starts_with(b"\x1b[<") {
                            continue;
                        }
                        if viewport.selection {
                            if matches!(bytes.as_slice(), [3] | [13] | [10]) {
                                live_requested = true;
                            }
                            continue;
                        }
                        if viewport.active() {
                            live_requested = true;
                        }
                        if let Some(bytes) = footer.input(&bytes) {
                            write_input(session, &bytes)?;
                        }
                    }
                    PasteEvent::Paste(bytes) => {
                        if viewport.selection {
                            continue;
                        }
                        if viewport.active() {
                            live_requested = true;
                        }
                        // Looking the paths up may wait on a slow disk: off
                        // the runtime, and for a moment at most, after
                        // which the paste is text, as it most likely is.
                        let replacement = match std::str::from_utf8(&bytes) {
                            Ok(text) => {
                                let text = text.to_owned();
                                look_up(move || local_files(&text), PATH_LOOKUP).await
                            }
                            Err(_) => None,
                        };
                        if let Some(files) = replacement.filter(|_| pending.is_none()) {
                            let config = config.clone();
                            let host = saved.host.clone();
                            let name = saved.name.clone();
                            session.deferred_input = Some(Vec::new());
                            let progress = std::sync::Arc::new(Progress::default());
                            uploading = Some(progress.clone());
                            pending = Some(operation(async move {
                                let mut paths = Vec::new();
                                for file in files {
                                    paths.push(
                                        shell_words::quote(
                                            &transfer::upload(
                                                &config,
                                                &host,
                                                Some(&name),
                                                std::path::Path::new(&file),
                                                Some(&progress),
                                            )
                                            .await?,
                                        )
                                        .into_owned(),
                                    );
                                }
                                Ok(OperationResult::Paste(paths.join(" ")))
                            }));
                            status = Notice::ok(t.uploading);
                            footer.invalidate();
                        } else {
                            write_input(session, b"\x1b[200~")?;
                            write_input(session, &bytes)?;
                            write_input(session, b"\x1b[201~")?;
                        }
                    }
                }
            }
        }
        // What the dashboard handed over may end in the start of a paste's
        // opener it waited on as long as a paste: so does this tab.
        if handed {
            paste.inherit();
        }
    }
    Ok(Exit::Quit)
}

/// What one more byte does to an escape sequence being skipped.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Part of the sequence, which goes on.
    More,
    /// The last byte of the sequence.
    Done,
    /// Not part of it: the Esc before was a key of its own.
    NotSequence,
}
/// Where an escape sequence being skipped is, to find its last byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sequence {
    /// Just after Esc.
    Start,
    /// Just after `Esc [`.
    CsiStart,
    /// After `Esc [` and parameters: more until a final byte.
    Csi,
    /// After `Esc [ M`, a legacy mouse report: three bytes more.
    Mouse(u8),
    /// After `Esc [ 2`, `Esc [ 20` and `Esc [ 200`: on the way to a paste
    /// opener, `Esc [ 200 ~`.
    PastePrefix(u8),
    /// A whole paste opener.
    Paste,
    /// After `Esc O`: one byte more.
    Ss3,
    /// After `Esc ]`, `Esc P` or `Esc _`: text until BEL or `Esc \`.
    Text,
    /// Esc inside text: `\` ends it.
    TextEscape,
}
impl Sequence {
    /// How many bytes of a paste's opener were read, when this may still
    /// become one.
    fn opener_len(self) -> Option<u8> {
        match self {
            Self::Start => Some(1),
            Self::CsiStart => Some(2),
            Self::PastePrefix(digits) => Some(2 + digits),
            // The Escape may end the text and open a paste.
            Self::TextEscape => Some(1),
            _ => None,
        }
    }
    /// Takes the next byte.
    fn next(&mut self, byte: u8) -> Step {
        let (next, step) = match (*self, byte) {
            // A fresh Escape before the final byte starts over: it may open
            // a paste.
            (
                Self::CsiStart | Self::Csi | Self::PastePrefix(_) | Self::Ss3 | Self::Mouse(_),
                0x1b,
            ) => (Self::Start, Step::More),
            // Escape and anything but `\` inside text ends the text there and
            // starts a sequence of its own.
            (Self::TextEscape, byte) if byte != b'\\' => {
                let mut start = Self::Start;
                let step = start.next(byte);
                *self = start;
                return step;
            }
            (Self::Start, b'[') => (Self::CsiStart, Step::More),
            (Self::CsiStart, b'M') => (Self::Mouse(3), Step::More),
            (Self::CsiStart, b'2') => (Self::PastePrefix(1), Step::More),
            (Self::CsiStart, 0x40..=0x7e) => (Self::Csi, Step::Done),
            (Self::CsiStart, _) => (Self::Csi, Step::More),
            (Self::PastePrefix(1 | 2), b'0') => match *self {
                Self::PastePrefix(seen) => (Self::PastePrefix(seen + 1), Step::More),
                _ => (Self::Csi, Step::More),
            },
            (Self::PastePrefix(3), b'~') => (Self::Paste, Step::Done),
            (Self::PastePrefix(_), 0x40..=0x7e) => (Self::Csi, Step::Done),
            (Self::PastePrefix(_), _) => (Self::Csi, Step::More),
            (Self::Paste, _) => (Self::Paste, Step::Done),
            (Self::Mouse(1), _) => (Self::Mouse(0), Step::Done),
            (Self::Mouse(left), _) => (Self::Mouse(left.saturating_sub(1)), Step::More),
            (Self::Start, b'O') => (Self::Ss3, Step::More),
            (Self::Start, b']' | b'P' | b'_') => (Self::Text, Step::More),
            (Self::Start, _) => (Self::Start, Step::NotSequence),
            (Self::Csi, 0x40..=0x7e) => (Self::Csi, Step::Done),
            (Self::Csi, _) => (Self::Csi, Step::More),
            (Self::Ss3, _) => (Self::Ss3, Step::Done),
            (Self::Text, 7) => (Self::Text, Step::Done),
            (Self::Text, 27) => (Self::TextEscape, Step::More),
            (Self::Text, _) => (Self::Text, Step::More),
            (Self::TextEscape, b'\\') => (Self::Text, Step::Done),
            (Self::TextEscape, _) => (Self::Text, Step::Done),
        };
        *self = next;
        step
    }
}

/// What a byte does to a tab number being typed after the prefix.
#[derive(Debug, PartialEq, Eq)]
enum NumberKey {
    /// A digit or a correction: keep typing.
    Typing,
    /// Esc: forget the number.
    Cancel,
    /// Enter on the number of an existing tab.
    Open(usize),
    /// Enter on a number with no tab; carries what was typed.
    Missing(String),
    /// Any other key forgets the number and acts as usual.
    Other,
}
/// How long a tab number waits for another digit before it opens by
/// itself: longer than the pause between two keys typed one after the
/// other, short enough not to feel like waiting. Enter opens it at once.
pub const TAB_NUMBER_IDLE: std::time::Duration = std::time::Duration::from_millis(600);
/// Up to this many tabs every tab number has one digit, so a digit after
/// the prefix opens its tab at once.
pub const SINGLE_DIGIT_TABS: usize = 10;
/// How long after a number that opened nothing, or a tab it opened, an
/// Enter is still taken as meant for that number.
pub const LATE_ENTER: std::time::Duration = std::time::Duration::from_secs(1);
/// Tab numbers have at most two digits.
const TAB_NUMBER_DIGITS: usize = 2;
/// Digits kept while typing: more than a number has, so that a number typed
/// too long is refused whole instead of being cut to a shorter one.
const TAB_NUMBER_TYPED: usize = 8;
/// Marks a number typed past that: nothing typed after it, Backspace
/// included, can make it a number again, and Enter refuses it.
pub(crate) const TOO_LONG: char = '…';
fn number_key(digits: &mut String, byte: u8, tabs: usize) -> NumberKey {
    match byte {
        b'0'..=b'9' => {
            if !digits.ends_with(TOO_LONG) {
                digits.push(char::from(byte));
                if digits.len() > TAB_NUMBER_TYPED {
                    digits.pop();
                    digits.push(TOO_LONG);
                }
            }
            NumberKey::Typing
        }
        // A number already too long stays so until Enter or Esc.
        127 | 8 if digits.ends_with(TOO_LONG) => NumberKey::Typing,
        127 | 8 => {
            digits.pop();
            if digits.is_empty() {
                NumberKey::Cancel
            } else {
                NumberKey::Typing
            }
        }
        b'\r' | b'\n' => match digits.parse::<usize>() {
            Ok(index) if digits.len() <= TAB_NUMBER_DIGITS && index < tabs => {
                NumberKey::Open(index)
            }
            _ => NumberKey::Missing(std::mem::take(digits)),
        },
        27 | 3 => NumberKey::Cancel,
        _ => NumberKey::Other,
    }
}

/// The terminal a prompt reads from and draws on.
type Terminal<'a> = (
    &'a crate::terminal::async_io::TerminalFd,
    &'a crate::terminal::async_io::TerminalFd,
);
/// What was read with the shortcut and not used yet, and the paste
/// handling it goes through: a prompt reads it before the terminal.
type Unread<'a> = (&'a mut std::collections::VecDeque<u8>, &'a mut PasteRouter);

/// Writes `bytes` to the display; false when the lock came first.
async fn show(
    display: &crate::terminal::async_io::TerminalFd,
    bytes: &[u8],
    idle: &mut Idle,
) -> Result<bool> {
    tokio::select! {
        written = display.write_all(bytes) => written?,
        () = idle.wait() => return Ok(false),
    }
    Ok(true)
}

/// Readies the keyboard for a prompt or the browser: a paste must come
/// marked, so its lines never submit anything. Says whether the program's
/// own choice already marked them; none when the lock came.
async fn modal_start(
    screen: &vt100::Screen,
    display: &crate::terminal::async_io::TerminalFd,
    paste: &mut PasteRouter,
    idle: &mut Idle,
) -> Result<Option<bool>> {
    let bracketed = screen.bracketed_paste();
    // Plain keys and no focus reports while assh reads them; `modal_end`
    // sets the program's again.
    let mut start = b"\x1b[<99u\x1b[?1004l\x1b[?7h".to_vec();
    if !bracketed {
        start.extend(b"\x1b[?2004h");
    }
    if !show(display, &start, idle).await? {
        return Ok(None);
    }
    // Alt+[ means nothing to a prompt, so `ESC [` may wait for the rest of
    // a paste's opener as long as its third byte would.
    paste.in_prompt = true;
    Ok(Some(bracketed))
}

/// Gives the keyboard back to the program after [`modal_start`], with
/// `output`, which paints back what was drawn over. False when the lock
/// came.
async fn modal_end(
    (bracketed, screen, stream): (bool, &vt100::Screen, &crate::terminal::stream::Stream),
    mut output: Vec<u8>,
    display: &crate::terminal::async_io::TerminalFd,
    paste: &mut PasteRouter,
    idle: &mut Idle,
) -> Result<bool> {
    paste.in_prompt = false;
    if !bracketed {
        output.extend(b"\x1b[?2004l");
    }
    output.extend(stream.keyboard(screen.alternate_screen()).as_bytes());
    output.extend(stream.focus().as_bytes());
    output.extend(stream.autowrap_mode().as_bytes());
    show(display, &output, idle).await
}

/// Asks for a line in the footer's first row. With the footer hidden it is
/// asked over the shell's last row, which is painted back afterwards.
async fn prompt(
    label: &str,
    footer: &mut crate::terminal::footer::Footer,
    (screen, stream): (&vt100::Screen, &crate::terminal::stream::Stream),
    terminal: Terminal<'_>,
    (queue, paste): Unread<'_>,
    idle: &mut Idle,
) -> Result<Option<String>> {
    let display = terminal.1;
    let Some(bracketed) = modal_start(screen, display, paste, idle).await? else {
        return Ok(None);
    };
    let answer = prompt_line(label, footer, screen, terminal, (queue, paste), idle).await;
    // Locked meanwhile: the lock covers the screen, and a display that
    // stopped reading must not hold it back.
    if matches!(answer, Ok(None)) {
        paste.in_prompt = false;
        return answer;
    }
    let mut output = Vec::new();
    footer.repaint_prompt_row(screen, &mut output)?;
    if !modal_end((bracketed, screen, stream), output, display, paste, idle).await? {
        return Ok(None);
    }
    answer
}

/// The server, host and session the browser lists the folders of.
struct Remote<'a> {
    config: &'a Config,
    host: &'a str,
    session: &'a str,
}

/// How long the shell's output is given to reach a point where the screen
/// can be drawn over.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Takes in the shell's output until the stream is at a point where the
/// screen can be drawn over, for [`SETTLE`] at most. Says whether it is;
/// none when the lock came.
async fn settle(
    session: &mut Session,
    footer: &mut crate::terminal::footer::Footer,
    display: &crate::terminal::async_io::TerminalFd,
    idle: &mut Idle,
) -> Result<Option<bool>> {
    let deadline = tokio::time::Instant::now() + SETTLE;
    let mut output = Vec::new();
    while !footer.boundary() {
        let Some(process) = &mut session.process else {
            break;
        };
        let bytes = tokio::select! {
            bytes = process.output.recv() => bytes,
            () = tokio::time::sleep_until(deadline) => None,
            () = idle.wait() => return Ok(None),
        };
        let Some(bytes) = bytes else {
            break;
        };
        footer.output(
            &bytes,
            &mut session.parser,
            &mut session.stream,
            &mut output,
        )?;
        if !show(display, &output, idle).await? {
            return Ok(None);
        }
        output.clear();
    }
    Ok(Some(footer.boundary()))
}

/// How the browser ended, when not by the lock.
struct Browsed {
    /// What to download: the server's path and the local name.
    choice: Option<(String, String)>,
    /// The browser's connection, to download over as the user it listed
    /// as; none when it had none.
    connection: Option<crate::remote::browse::Connection>,
    /// The shell wrote meanwhile, into its screen, out of sight.
    shell_wrote: bool,
    /// The server turned out newer than this client: the tab stops there.
    outdated: Option<anyhow::Error>,
}
fn browsed(choice: Option<(String, String)>, shell_wrote: bool) -> Browsed {
    Browsed {
        choice,
        connection: None,
        shell_wrote,
        outdated: None,
    }
}

/// The browser over the shell; none when the lock came. The shell's output
/// goes on into its screen meanwhile; the caller paints that screen back.
async fn browse(
    remote: Remote<'_>,
    footer: &mut crate::terminal::footer::Footer,
    session: &mut Session,
    terminal: Terminal<'_>,
    (queue, paste): Unread<'_>,
    idle: &mut Idle,
    text: &'static Text,
) -> Result<Option<Browsed>> {
    let display = terminal.1;
    if modal_start(session.parser.screen(), display, paste, idle)
        .await?
        .is_none()
    {
        return Ok(None);
    };
    let choice = browse_keys(
        remote,
        footer,
        session,
        terminal,
        (queue, paste),
        idle,
        text,
    )
    .await;
    if matches!(choice, Ok(None)) {
        paste.in_prompt = false;
        return choice;
    }
    footer.invalidate();
    // As the shell wants it now: it may have asked for marked pastes
    // meanwhile, and a paste that is not would run line by line.
    let screen = session.parser.screen();
    let bracketed = screen.bracketed_paste();
    // The same for the keys and the scroll region: what its programs set
    // meanwhile reached only the shell's screen.
    let mut output = Vec::new();
    output.extend_from_slice(if screen.application_cursor() {
        b"\x1b[?1h"
    } else {
        b"\x1b[?1l"
    });
    output.extend_from_slice(if screen.application_keypad() {
        b"\x1b="
    } else {
        b"\x1b>"
    });
    footer.reserve(screen, &mut output)?;
    if !modal_end(
        (bracketed, screen, &session.stream),
        output,
        display,
        paste,
        idle,
    )
    .await?
    {
        return Ok(None);
    }
    choice
}

/// What the server's browser answered.
enum Landed {
    /// Which user it lists as, or that it asks for a sudo password.
    Greeting(crate::remote::browse::Greeting),
    Reply(crate::remote::browse::Reply),
}

/// A request to the server's browser under way, which hands the
/// connection back with its answer; none back when it broke.
type Flight = std::pin::Pin<
    Box<dyn Future<Output = (Option<crate::remote::browse::Connection>, Result<Landed>)> + Send>,
>;

fn ask(mut connection: crate::remote::browse::Connection, path: String) -> Flight {
    Box::pin(async move {
        let reply = connection.ask(&path).await.map(Landed::Reply);
        (reply.is_ok().then_some(connection), reply)
    })
}

/// Answers the agent's question for a sudo password: with `password`, or
/// with none to list as the login user.
fn answer(
    mut connection: crate::remote::browse::Connection,
    password: Option<zeroize::Zeroizing<String>>,
) -> Flight {
    Box::pin(async move {
        let greeting = connection
            .answer(password.as_ref())
            .await
            .map(Landed::Greeting);
        (greeting.is_ok().then_some(connection), greeting)
    })
}

/// What the browser waits for next.
enum BrowseEvent {
    Reply(Box<(Option<crate::remote::browse::Connection>, Result<Landed>)>),
    Read(PromptRead),
    /// What the shell wrote; none once it can write no more.
    Output(Option<Vec<u8>>),
    /// The window changed size.
    Resized,
}

async fn browse_keys(
    remote: Remote<'_>,
    footer: &mut crate::terminal::footer::Footer,
    session: &mut Session,
    (input, display): Terminal<'_>,
    (queue, paste): Unread<'_>,
    idle: &mut Idle,
    text: &'static Text,
) -> Result<Option<Browsed>> {
    use crate::terminal::browse::{Action, Browser, Key, sequence_key};
    let mut window = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    let mut cols = footer.cols();
    let (mut top, mut height) = (footer.header_rows() + 1, footer.content_rows());
    let mut browser = Browser::new(remote.host);
    browser.resize(height);
    let (config, host, name) = (
        remote.config.clone(),
        remote.host.to_owned(),
        remote.session.to_owned(),
    );
    let mut flight: Option<Flight> = Some(Box::pin(async move {
        match crate::remote::browse::Connection::open(&config, &host, &name).await {
            Ok((connection, greeting)) => (Some(connection), Ok(Landed::Greeting(greeting))),
            Err(error) => (None, Err(error)),
        }
    }));
    // The box asking for the sudo password, or saying why the login user
    // lists, over the browser while it shows.
    let mut gate: Option<crate::terminal::gate::Gate> = None;
    // The password sent and not yet answered: kept for the tab once sudo
    // takes it.
    let mut offered: Option<zeroize::Zeroizing<String>> = None;
    let mut connection = None;
    let mut output = Vec::new();
    // Drawn again only when something it shows changed, not for every
    // byte of a paste on its way.
    let mut dirty = true;
    let mut shell_open = true;
    let mut shell_wrote = false;
    // Whether the window changed size, leaving what it showed laid out
    // for the old one.
    let mut resized = false;
    loop {
        if std::mem::take(&mut dirty) {
            output.clear();
            if std::mem::take(&mut resized) {
                output.extend_from_slice(b"\x1b[0m\x1b[2J");
            }
            browser.render(text, top, height, cols, &mut output);
            // Too small for the box: one line over the browser's first says
            // what the keys now go to.
            if let Some(gate) = &gate
                && gate.layout(text, height, cols).is_none()
            {
                let _ = write!(
                    output,
                    "\x1b[{top};1H\x1b[0;48;5;236;38;5;252m{}\x1b[0m\x1b[?25l",
                    gate.line(text, cols.saturating_sub(1))
                );
            }
            if let Some(crate::terminal::gate::Drawn {
                rect,
                lines,
                cursor,
            }) = gate
                .as_ref()
                .and_then(|gate| gate.layout(text, height, cols))
            {
                output.extend_from_slice(b"\x1b[0;48;5;236;38;5;252m");
                for (row, line) in (top + rect.top..).zip(&lines) {
                    let _ = write!(output, "\x1b[{row};{}H{line}", rect.left + 1);
                }
                output.extend_from_slice(b"\x1b[0m");
                match cursor {
                    Some((row, column)) => {
                        let _ = write!(output, "\x1b[{};{}H\x1b[?25h", top + row, column + 1);
                    }
                    None => output.extend_from_slice(b"\x1b[?25l"),
                }
            }
            if !show(display, &output, idle).await? {
                return Ok(None);
            }
        }
        let event = tokio::select! {
            // Taken in, so that a shell that keeps writing is never held
            // up, nor dropped by its server for not being read.
            bytes = async {
                match session.process.as_mut() {
                    Some(process) if shell_open => process.output.recv().await,
                    _ => std::future::pending().await,
                }
            } => BrowseEvent::Output(bytes),
            (back, reply) = async {
                match flight.as_mut() {
                    Some(flight) => flight.await,
                    None => std::future::pending().await,
                }
            } => BrowseEvent::Reply(Box::new((back, reply))),
            read = prompt_byte(queue, input, idle, paste.deadline()) => BrowseEvent::Read(read?),
            _ = window.recv() => BrowseEvent::Resized,
        };
        let keys = match event {
            BrowseEvent::Output(Some(bytes)) => {
                shell_wrote = true;
                session.attached = true;
                output.clear();
                footer.output(
                    &bytes,
                    &mut session.parser,
                    &mut session.stream,
                    &mut output,
                )?;
                continue;
            }
            BrowseEvent::Output(None) => {
                shell_open = false;
                continue;
            }
            BrowseEvent::Resized => {
                // The shell and the footer take the new size as they do
                // outside the browser, which then lays itself out in it.
                let (new_cols, rows) = crossterm::terminal::size().unwrap_or((cols, footer.rows()));
                if footer.resize(new_cols, rows) {
                    session.resize(footer.content_rows(), new_cols);
                }
                cols = footer.cols();
                (top, height) = (footer.header_rows() + 1, footer.content_rows());
                browser.resize(height);
                resized = true;
                dirty = true;
                continue;
            }
            BrowseEvent::Reply(landed) => {
                let (back, landed) = *landed;
                flight = None;
                connection = back;
                match landed {
                    Ok(Landed::Reply(reply)) => vec![Err(Ok(reply))],
                    Err(error) if crate::remote::bootstrap::outdated(&error).is_some() => {
                        return Ok(Some(Browsed {
                            outdated: Some(error),
                            ..browsed(None, shell_wrote)
                        }));
                    }
                    Err(error) => vec![Err(Err(error))],
                    Ok(Landed::Greeting(greeting)) => {
                        use crate::remote::browse::Access;
                        dirty = true;
                        if let Access::Password | Access::Wrong = greeting.access {
                            let wrong = greeting.access == Access::Wrong;
                            if wrong {
                                session.sudo = None;
                            }
                            // Offered once by itself, to the same users.
                            let kept = session
                                .sudo
                                .as_ref()
                                .filter(|kept| {
                                    offered.is_none()
                                        && kept.login == greeting.login
                                        && kept.user == greeting.user
                                })
                                .map(|kept| kept.password.clone());
                            match (kept, connection.take()) {
                                (Some(password), Some(open)) => {
                                    offered = Some(password.clone());
                                    flight = Some(answer(open, Some(password)));
                                }
                                (_, open) => {
                                    connection = open;
                                    offered = None;
                                    gate = Some(crate::terminal::gate::Gate::password(
                                        &greeting.user,
                                        &greeting.login,
                                        wrong,
                                    ));
                                }
                            }
                            continue;
                        }
                        match greeting.access {
                            Access::User => {
                                browser.set_user(&greeting.user);
                                if let Some(password) = offered.take() {
                                    session.sudo = Some(crate::terminal::browse::Secret {
                                        login: greeting.login.clone(),
                                        user: greeting.user.clone(),
                                        password,
                                    });
                                }
                            }
                            Access::Denied => {
                                gate = Some(crate::terminal::gate::Gate::denied(
                                    &greeting.user,
                                    &greeting.login,
                                ));
                            }
                            _ => {}
                        }
                        offered = None;
                        match connection.take() {
                            Some(open) => flight = Some(ask(open, String::new())),
                            None => {
                                browser.reply(Err(anyhow::anyhow!(text.msg.browse_reply_invalid)));
                            }
                        }
                        continue;
                    }
                }
            }
            BrowseEvent::Read(read) => {
                let event = match read {
                    PromptRead::Byte(byte) => {
                        // A paste still arriving is waited for anew.
                        if paste.paste.is_some() {
                            paste.paste_since = Some(Instant::now());
                        }
                        paste.push(byte)
                    }
                    PromptRead::Timeout => paste.flush_escape().map(PasteEvent::Bytes),
                    PromptRead::Closed => return Ok(Some(browsed(None, shell_wrote))),
                    PromptRead::Locked => return Ok(None),
                };
                let Some(event) = event else {
                    continue;
                };
                idle.touch();
                if gate.is_some() {
                    use crate::terminal::gate::{Key as GateKey, Outcome};
                    let keys = match event {
                        PasteEvent::Paste(bytes) => vec![GateKey::Paste(bytes)],
                        PasteEvent::TooLarge => continue,
                        PasteEvent::Bytes(keys) if keys == [27] => vec![GateKey::Escape],
                        PasteEvent::Bytes(keys) if keys.first() == Some(&27) => {
                            if !paste.candidate.is_empty() {
                                continue;
                            }
                            let Some(sequence) =
                                read_sequence(&keys[1..], queue, input, idle).await?
                            else {
                                return Ok(None);
                            };
                            // Esc and a key at once, as Alt sends it; any
                            // other sequence does nothing here.
                            match sequence[..] {
                                [27, byte] if !b"[O]P_".contains(&byte) => vec![GateKey::Escape],
                                _ => continue,
                            }
                        }
                        PasteEvent::Bytes(mut keys) => {
                            let cancel = keys.contains(&3);
                            let mapped = keys
                                .iter()
                                .map(|&key| match key {
                                    b'\r' | b'\n' => GateKey::Enter,
                                    127 | 8 => GateKey::Backspace,
                                    key => GateKey::Byte(key),
                                })
                                .collect();
                            zeroize::Zeroize::zeroize(&mut keys);
                            if cancel {
                                return Ok(Some(browsed(None, shell_wrote)));
                            }
                            mapped
                        }
                    };
                    for key in keys {
                        let Some(open_gate) = gate.as_mut() else {
                            break;
                        };
                        match open_gate.key(key) {
                            Outcome::None => {}
                            Outcome::Close => gate = None,
                            Outcome::Submit(password) => {
                                gate = None;
                                if let Some(open) = connection.take() {
                                    offered = Some(password.clone());
                                    flight = Some(answer(open, Some(password)));
                                }
                            }
                            Outcome::Decline => {
                                gate = None;
                                if let Some(open) = connection.take() {
                                    flight = Some(answer(open, None));
                                }
                            }
                        }
                    }
                    dirty = true;
                    continue;
                }
                match event {
                    PasteEvent::Paste(bytes) => vec![Ok(Key::Paste(bytes))],
                    PasteEvent::TooLarge => continue,
                    // A lone Escape closes at once.
                    PasteEvent::Bytes(keys) if keys == [27] => {
                        return Ok(Some(browsed(None, shell_wrote)));
                    }
                    PasteEvent::Bytes(keys) if keys.first() == Some(&27) => {
                        // Cut short by a fresh Escape the paste handling
                        // holds: that one is not this sequence's.
                        if !paste.candidate.is_empty() {
                            continue;
                        }
                        let Some(sequence) = read_sequence(&keys[1..], queue, input, idle).await?
                        else {
                            return Ok(None);
                        };
                        match sequence_key(&sequence) {
                            Some(key) => vec![Ok(key)],
                            // Esc and a key at once, as Alt sends it: the
                            // Esc closes, as it does a prompt.
                            None if matches!(sequence[..], [27, byte] if !b"[O]P_".contains(&byte)) =>
                            {
                                return Ok(Some(browsed(None, shell_wrote)));
                            }
                            // A report the terminal sent by itself.
                            None => continue,
                        }
                    }
                    PasteEvent::Bytes(keys) => {
                        if keys.contains(&3) {
                            return Ok(Some(browsed(None, shell_wrote)));
                        }
                        keys.into_iter()
                            .map(|key| {
                                Ok(match key {
                                    b'\r' | b'\n' => Key::Enter,
                                    127 | 8 => Key::Backspace,
                                    key => Key::Byte(key),
                                })
                            })
                            .collect()
                    }
                }
            }
        };
        dirty = true;
        for key in keys {
            let action = match key {
                Ok(key) => browser.key(key),
                Err(reply) => browser.reply(reply),
            };
            match action {
                Action::None => {}
                Action::Ask(path) => match connection.take() {
                    Some(open) => flight = Some(ask(open, path)),
                    None => {
                        browser.reply(Err(anyhow::anyhow!(text.msg.browse_reply_invalid)));
                    }
                },
                Action::Download { path, name } => {
                    return Ok(Some(Browsed {
                        connection: connection.take(),
                        ..browsed(Some((path, name)), shell_wrote)
                    }));
                }
            }
        }
    }
}

/// `path` with the home folder as `~`, to be shown.
fn home_relative(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(|rest| rest.to_owned()))
    {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// What a prompt reads next.
enum PromptRead {
    Byte(u8),
    /// Nothing came before the deadline.
    Timeout,
    Closed,
    Locked,
}

/// One byte for a prompt: what came with its shortcut first, then the
/// terminal.
async fn prompt_byte(
    queue: &mut std::collections::VecDeque<u8>,
    input: &crate::terminal::async_io::TerminalFd,
    idle: &mut Idle,
    deadline: Option<Instant>,
) -> Result<PromptRead> {
    // What was read before is held to the lock's deadline as the outer
    // loop holds it, and a long run of it lets the runtime go on.
    if !queue.is_empty() {
        if queue.len().is_multiple_of(HANDED_CHUNK) {
            tokio::task::yield_now().await;
        }
        if idle.expired() {
            return Ok(PromptRead::Locked);
        }
    }
    if let Some(byte) = queue.pop_front() {
        return Ok(PromptRead::Byte(byte));
    }
    let mut byte = [0];
    let read = tokio::select! {
        read = input.read(&mut byte) => read?,
        () = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        } => return Ok(PromptRead::Timeout),
        () = idle.wait() => return Ok(PromptRead::Locked),
    };
    if read == 0 {
        return Ok(PromptRead::Closed);
    }
    // Past the deadline it is left unread, for the lock to account for.
    if idle.expired() {
        queue.push_front(byte[0]);
        return Ok(PromptRead::Locked);
    }
    Ok(PromptRead::Byte(byte[0]))
}

/// How long the rest of a sequence that cancels a prompt is waited for.
const SEQUENCE_REST: std::time::Duration = std::time::Duration::from_millis(500);

/// Reads to its end the sequence that `start`, after its Escape, began,
/// so that none of it is left for the shell. Says whether the lock came.
async fn finish_sequence(
    start: &[u8],
    queue: &mut std::collections::VecDeque<u8>,
    input: &crate::terminal::async_io::TerminalFd,
    idle: &mut Idle,
) -> Result<bool> {
    Ok(read_sequence(start, queue, input, idle).await?.is_none())
}

/// Reads to its end the sequence that `start`, after its Escape, began, and
/// returns it whole, its Escape included; none when the lock came. What
/// follows its end in `start` is left in `queue`.
async fn read_sequence(
    start: &[u8],
    queue: &mut std::collections::VecDeque<u8>,
    input: &crate::terminal::async_io::TerminalFd,
    idle: &mut Idle,
) -> Result<Option<Vec<u8>>> {
    let mut sequence = Sequence::Start;
    let mut bytes = vec![0x1b];
    for (index, &byte) in start.iter().enumerate() {
        bytes.push(byte);
        if sequence.next(byte) != Step::More {
            for &rest in start[index + 1..].iter().rev() {
                queue.push_front(rest);
            }
            return Ok(Some(bytes));
        }
    }
    let deadline = Instant::now() + SEQUENCE_REST;
    for _ in 0..4096 {
        match prompt_byte(queue, input, idle, Some(deadline)).await? {
            // A fresh Escape starts something else, maybe a paste: it is
            // left for the paste handling.
            PromptRead::Byte(0x1b) => {
                queue.push_front(0x1b);
                break;
            }
            PromptRead::Byte(byte) => {
                bytes.push(byte);
                if sequence.next(byte) != Step::More {
                    break;
                }
            }
            PromptRead::Locked => return Ok(None),
            _ => break,
        }
    }
    Ok(Some(bytes))
}

/// Reads a line for `label`. A paste goes into it as text, its lines
/// joined, and any other sequence cancels it, whole: none of either is
/// left for the shell.
async fn prompt_line(
    label: &str,
    footer: &mut crate::terminal::footer::Footer,
    screen: &vt100::Screen,
    (input, display): Terminal<'_>,
    (queue, paste): Unread<'_>,
    idle: &mut Idle,
) -> Result<Option<String>> {
    let mut output = Vec::new();
    footer.prompt_line(screen, label, "", &mut output)?;
    let mut line = vec![];
    loop {
        if !output.is_empty() {
            tokio::select! {
                written = display.write_all(&output) => written?,
                () = idle.wait() => return Ok(None),
            }
            output.clear();
        }
        let event = match prompt_byte(queue, input, idle, paste.deadline()).await? {
            PromptRead::Byte(byte) => {
                // A paste still arriving is waited for anew.
                if paste.paste.is_some() {
                    paste.paste_since = Some(Instant::now());
                }
                paste.push(byte)
            }
            PromptRead::Timeout => paste.flush_escape().map(PasteEvent::Bytes),
            PromptRead::Closed => return Ok(Some(String::new())),
            PromptRead::Locked => return Ok(None),
        };
        let Some(event) = event else {
            continue;
        };
        idle.touch();
        match event {
            PasteEvent::Paste(mut text) => {
                for &byte in text.iter().filter(|&&byte| byte >= 32) {
                    if line.len() < 4096 {
                        line.push(byte);
                    }
                }
                zeroize::Zeroize::zeroize(&mut text);
            }
            PasteEvent::TooLarge => {}
            // A lone Escape cancels at once.
            PasteEvent::Bytes(keys) if keys == [27] => return Ok(Some(String::new())),
            PasteEvent::Bytes(keys) if keys.first() == Some(&27) => {
                // Cut short by a fresh Escape the paste handling holds: that
                // one is not this sequence's, and may open a paste.
                if paste.candidate.is_empty()
                    && finish_sequence(&keys[1..], queue, input, idle).await?
                {
                    return Ok(None);
                }
                return Ok(Some(String::new()));
            }
            PasteEvent::Bytes(keys) => {
                for key in keys {
                    match key {
                        b'\r' | b'\n' => {
                            return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
                        }
                        3 => return Ok(Some(String::new())),
                        127 | 8 => {
                            line.pop();
                            while !line.is_empty() && std::str::from_utf8(&line).is_err() {
                                line.pop();
                            }
                        }
                        key if key >= 32 && line.len() < 4096 => line.push(key),
                        _ => {}
                    }
                }
            }
        }
        footer.prompt_line(screen, label, &String::from_utf8_lossy(&line), &mut output)?;
    }
}
fn write_input(session: &mut Session, bytes: &[u8]) -> Result<()> {
    if session.write(bytes).is_err() {
        session.process = None;
        session.attached = false;
    }
    Ok(())
}

fn paste_text(session: &mut Session, text: &str) -> Result<()> {
    let bracketed = session.parser.screen().bracketed_paste();
    if bracketed {
        write_input(session, b"\x1b[200~")?;
        // An escape in the text could end the paste early with `ESC[201~`
        // and have the shell run the rest as typed.
        let text = text.replace('\x1b', "");
        write_input(session, text.as_bytes())?;
        return write_input(session, b"\x1b[201~");
    }
    write_input(session, text.as_bytes())
}
/// Runs `lookup` on a thread of its own and waits `wait` at most for it:
/// `None` once that is up. The thread is left behind, and nothing waits
/// for it, not even the runtime as the program ends, should a stalled disk
/// never answer it.
async fn look_up<T: Send + 'static>(
    lookup: impl FnOnce() -> Option<T> + Send + 'static,
    wait: std::time::Duration,
) -> Option<T> {
    let (found, answer) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("assh-paths".into())
        .spawn(move || {
            let _ = found.send(lookup());
        })
        .ok()?;
    tokio::time::timeout(wait, answer).await.ok()?.ok()?
}
fn local_files(text: &str) -> Option<Vec<String>> {
    let files = shell_words::split(text).ok()?;
    if files.is_empty()
        || !files
            .iter()
            .all(|path| std::path::Path::new(path).is_file())
    {
        None
    } else {
        Some(files)
    }
}

/// Whether one unit of terminal input is something a person did. Only
/// that moves the lock deadline; what the terminal answers by itself, to
/// questions a program on the server may keep asking, does not.
fn is_input(event: &PasteEvent, activity: &mut Activity) -> bool {
    match event {
        PasteEvent::Bytes(bytes) => activity.is_user(bytes),
        PasteEvent::Paste(_) | PasteEvent::TooLarge => true,
    }
}

/// How long a paste waits at most to learn whether it names local files.
const PATH_LOOKUP: std::time::Duration = std::time::Duration::from_millis(200);
/// How much input is read between looks at the rest of the runtime.
const HANDED_CHUNK: usize = 64 * 1024;
/// What a paste holds at most: a larger one is dropped to its end.
const PASTE_HOLD: usize = crate::ui::input::PASTE_LIMIT;

/// The bytes of Ctrl+B and Ctrl+Space, either of which starts a shortcut.
pub const PREFIX_BYTES: [u8; 2] = [2, 0];

/// Left or right, as a terminal sends the arrow after an Escape.
#[derive(Debug, PartialEq, Eq)]
struct Arrow {
    /// Right, to the next tab.
    forward: bool,
    /// Let go rather than pressed, as the kitty keyboard reports it.
    released: bool,
}

/// The left or right arrow at the start of what follows an Escape, and its
/// length: `[C`, `OC` in the application cursor mode, `[1;5C` with
/// modifiers and `[1;1:3C` with the kitty keyboard's events.
fn arrow(bytes: &[u8]) -> Option<(Arrow, usize)> {
    let forward = |end: u8| match end {
        b'C' => Some(true),
        b'D' => Some(false),
        _ => None,
    };
    match bytes {
        [b'O', end, ..] => Some((
            Arrow {
                forward: forward(*end)?,
                released: false,
            },
            2,
        )),
        [b'[', rest @ ..] => {
            let end = rest
                .iter()
                .take(16)
                .position(|&byte| !matches!(byte, b'0'..=b'9' | b';' | b':'))?;
            let forward = forward(rest[end])?;
            let mut fields = rest[..end].split(|&byte| byte == b';');
            if !matches!(fields.next(), Some(b"" | b"1")) {
                return None;
            }
            let event = fields
                .next()
                .and_then(|modifiers| modifiers.split(|&byte| byte == b':').nth(1));
            Some((
                Arrow {
                    forward,
                    released: event == Some(b"3"),
                },
                end + 2,
            ))
        }
        _ => None,
    }
}

/// Whether the sequence an Escape starts, with `rest` after it, is a report
/// the terminal sends by itself, a mouse's, the cursor's or the focus', and
/// not a key.
fn is_report(rest: &[u8]) -> bool {
    let mut replies = Replies::default();
    if replies.key_ends(0x1b) {
        return false;
    }
    for &byte in rest.iter().take(64) {
        if replies.key_ends(byte) {
            return false;
        }
        if replies.state == ReplyState::Ground {
            return true;
        }
    }
    false
}

/// The tab after `current`, or before it, among `count`, round the ends.
pub(crate) fn step_tab(current: usize, forward: bool, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let current = current.min(count - 1);
    if forward {
        (current + 1) % count
    } else {
        (current + count - 1) % count
    }
}

/// A key as the kitty keyboard's encoding reports it.
#[derive(Debug, PartialEq, Eq)]
struct KittyKey {
    /// The byte a terminal sends for it otherwise, for the keys assh reads:
    /// text, Ctrl with a letter or Space, Enter, Tab, Backspace, Escape.
    byte: Option<u8>,
    /// Whether it is let go rather than pressed or held.
    released: bool,
}

/// The key `CSI code[:alternates] [; modifiers[:event] [; text]] u` that
/// `bytes`, after its ESC, begins with, and how many bytes it takes.
fn kitty_key(bytes: &[u8]) -> Option<(KittyKey, usize)> {
    let rest = bytes.strip_prefix(b"[")?;
    let end = rest
        .iter()
        .take(64)
        .position(|&byte| !matches!(byte, b'0'..=b'9' | b';' | b':'))?;
    if rest[end] != b'u' {
        return None;
    }
    let number = |field: Option<&[u8]>, default: u32| -> u32 {
        field
            .and_then(|field| std::str::from_utf8(field).ok())
            .and_then(|field| field.parse().ok())
            .unwrap_or(default)
    };
    let mut fields = rest[..end].split(|&byte| byte == b';');
    let code = number(fields.next()?.split(|&byte| byte == b':').next(), 0);
    let mut modifiers = fields
        .next()
        .unwrap_or_default()
        .split(|&byte| byte == b':');
    // Caps Lock and Num Lock change nothing here.
    let held = number(modifiers.next(), 1).saturating_sub(1) & !0b1100_0000;
    let released = number(modifiers.next(), 1) == 3;
    let byte = match (held, code) {
        (0, 9 | 13 | 27 | 127) | (0, 0x20..=0x7e) => u8::try_from(code).ok(),
        // Shift with a letter is the capital.
        (1, 0x61..=0x7a) => u8::try_from(code - 0x20).ok(),
        // Ctrl with a letter or Space is its control byte.
        (4, 0x61..=0x7a | 0x20) => u8::try_from(code & 0x1f).ok(),
        _ => None,
    };
    Some((KittyKey { byte, released }, end + 2))
}

/// Leaves what is left of `queue` unread, but not where a paste in it
/// begins or ends: whoever reads next drops the rest of one, never reads
/// it as keys.
fn leave_unread(queue: &mut std::collections::VecDeque<u8>, paste: &mut PasteRouter) {
    for byte in queue.drain(..) {
        if let Some(PasteEvent::Bytes(mut bytes) | PasteEvent::Paste(mut bytes)) = paste.push(byte)
        {
            zeroize::Zeroize::zeroize(&mut bytes);
        }
    }
}

enum PasteEvent {
    Bytes(Vec<u8>),
    Paste(Vec<u8>),
    /// A paste too large to hold began: it is dropped to its end.
    TooLarge,
}
#[derive(Default)]
struct PasteRouter {
    candidate: Vec<u8>,
    paste: Option<Vec<u8>>,
    escape_since: Option<Instant>,
    /// When the paste under way last received bytes.
    paste_since: Option<Instant>,
    /// Whether the paste under way outgrew what is held, and is dropped to
    /// its end: `paste` keeps only what may be the start of that end.
    too_large: bool,
    /// Whether `ESC [` waits as long as a paste for the rest of its opener:
    /// in a prompt, where Alt+[ means nothing.
    in_prompt: bool,
    /// Whether the start of a paste's opener under way came from the
    /// dashboard, which waited on it as long as a paste: so does this tab,
    /// until it settles.
    inherited: bool,
    /// Whether the paste under way began with no connection to send it to:
    /// it is dropped at its end, even should one come back before then.
    unsent: bool,
    /// Whether the opener about to be given back, set aside by a number,
    /// began with no connection.
    began_unsent: bool,
}
impl Drop for PasteRouter {
    /// What it held may be a password pasted into the shell.
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.candidate);
        if let Some(text) = &mut self.paste {
            zeroize::Zeroize::zeroize(text);
        }
    }
}
impl PasteRouter {
    fn is_idle(&self) -> bool {
        self.candidate.is_empty() && self.paste.is_none()
    }
    /// Follows a paste too large to hold by one byte: `paste` keeps only
    /// what may begin its end, and is gone once it ends.
    fn track_end(&mut self, byte: u8) {
        let Some(window) = &mut self.paste else {
            self.too_large = false;
            return;
        };
        window.push(byte);
        if window.ends_with(b"\x1b[201~") {
            zeroize::Zeroize::zeroize(window);
            self.paste = None;
            self.too_large = false;
        } else if window.len() > 5 {
            window.remove(0);
        }
    }
    fn push(&mut self, byte: u8) -> Option<PasteEvent> {
        if self.too_large {
            self.track_end(byte);
            return None;
        }
        if let Some(paste) = &mut self.paste {
            paste.push(byte);
            if paste.ends_with(b"\x1b[201~") {
                paste.truncate(paste.len() - 6);
                return self.paste.take().map(PasteEvent::Paste);
            }
            // Too large to hold: it is dropped to its end, none of it sent,
            // so nothing of it can run. The last bytes stay, as they may
            // begin that end.
            // Bytes that may begin its end are not counted.
            if paste.len() > PASTE_HOLD
                && paste.len() - crate::ui::input::end_marker_matched(paste) > PASTE_HOLD
            {
                let window = paste[paste.len() - 5..].to_vec();
                zeroize::Zeroize::zeroize(paste);
                *paste = window;
                self.too_large = true;
                return Some(PasteEvent::TooLarge);
            }
            return None;
        }
        // A fresh Escape starts a sequence of its own: what came before it
        // goes on as it was.
        if byte == 27 && !self.candidate.is_empty() {
            self.inherited = false;
            self.unsent = false;
            let before = std::mem::replace(&mut self.candidate, vec![27]);
            self.escape_since = Some(Instant::now());
            return Some(PasteEvent::Bytes(before));
        }
        if !self.candidate.is_empty() || byte == 27 {
            // Whether a paste it may open can be sent is settled from here.
            if self.candidate.is_empty() {
                self.unsent = false;
            }
            self.candidate.push(byte);
            // An opener that advances waits anew for its rest.
            if self.candidate.len() == 1 || b"\x1b[200~".starts_with(&self.candidate) {
                self.escape_since = Some(Instant::now());
            } else {
                self.inherited = false;
            }
            if self.candidate == b"\x1b" || self.candidate == b"\x1b[" {
                return None;
            }
            if self.candidate.starts_with(b"\x1b[M") && self.candidate.len() < 6 {
                return None;
            }
            if self.candidate.starts_with(b"\x1b[")
                && self.candidate.len() > 2
                && !((0x40..=0x7e).contains(&byte))
                && self.candidate.len() < 256
                && !self.candidate.starts_with(b"\x1b[M")
            {
                return None;
            }
            if self.candidate == b"\x1b[200~" {
                self.inherited = false;
                self.candidate.clear();
                self.too_large = false;
                self.paste = Some(vec![]);
                self.paste_since = Some(Instant::now());
                return None;
            }
            return Some(PasteEvent::Bytes(std::mem::take(&mut self.candidate)));
        }
        Some(PasteEvent::Bytes(vec![byte]))
    }
    /// When something waits no longer: an Escape for the rest of its
    /// sequence, or a paste that stopped for its end.
    fn deadline(&self) -> Option<Instant> {
        if self.paste.is_some() {
            return self
                .paste_since
                .map(|since| since + crate::ui::input::PASTE_STALL);
        }
        // Three bytes of a paste's opener are not a key: the rest is waited
        // for as long as a paste's.
        let from = if self.in_prompt || self.inherited {
            2
        } else {
            3
        };
        let wait = if self.candidate.len() >= from && b"\x1b[200~".starts_with(&self.candidate) {
            crate::ui::input::PASTE_STALL
        } else {
            std::time::Duration::from_millis(30)
        };
        self.escape_since
            .filter(|_| !self.candidate.is_empty())
            .map(|time| time + wait)
    }
    /// What this tab shares of what it read, for the dashboard to go on
    /// from when the tab stops: 1 + the bytes of a paste's closing marker
    /// read while a paste is under way, 10 + the bytes of an opening
    /// marker read, or 0.
    fn shared_state(&self) -> u8 {
        if let Some(text) = &self.paste {
            // At most five bytes of a six-byte marker.
            return 1 + crate::ui::input::end_marker_matched(text) as u8;
        }
        if !self.candidate.is_empty() && b"\x1b[200~".starts_with(&self.candidate) {
            return 10 + self.candidate.len() as u8;
        }
        0
    }
    fn flush_escape(&mut self) -> Option<Vec<u8>> {
        // A paste that stopped for good is dropped, never turned into keys.
        if self.paste.is_some()
            && self
                .deadline()
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            if let Some(mut text) = self.paste.take() {
                zeroize::Zeroize::zeroize(&mut text);
            }
            self.paste_since = None;
            self.too_large = false;
            return None;
        }
        if self
            .deadline()
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.inherited = false;
            return Some(std::mem::take(&mut self.candidate));
        }
        None
    }

    /// Marks a paste, or its opener, begun while nothing can receive it:
    /// coming back before its end does not make it sent.
    fn begin_unsent(&mut self, connected: bool) {
        let opener = !self.candidate.is_empty() && b"\x1b[200~".starts_with(&self.candidate);
        if opener || self.paste.as_ref().is_some_and(Vec::is_empty) {
            if !connected || self.began_unsent {
                self.unsent = true;
            }
            self.began_unsent = false;
        }
    }

    /// Notes that the start of a paste's opener under way, if any, came
    /// from the dashboard.
    fn inherit(&mut self) {
        self.inherited = self.candidate.len() >= 2 && b"\x1b[200~".starts_with(&self.candidate);
    }
}

/// What a tab shares of a paste it is reading (see
/// `PasteRouter::shared_state`), counting an opener a pending number set
/// aside.
fn shared_state(paste: &PasteRouter, skipping: Option<Sequence>) -> u8 {
    match paste.shared_state() {
        0 => skipping
            .and_then(Sequence::opener_len)
            .map_or(0, |len| 10 + len),
        state => state,
    }
}

/// Gives `byte` to the sequence a pending number is skipping. A fresh
/// Escape that starts it over starts its count and its wait over too, as
/// it may open a paste of its own.
fn take_skipped(
    skipping: &mut (Sequence, usize),
    number_escape: &mut Option<Instant>,
    byte: u8,
    now: Instant,
) -> Step {
    skipping.1 += 1;
    let before = skipping.0;
    let step = skipping.0.next(byte);
    if byte == 0x1b && before != Sequence::Start && skipping.0 == Sequence::Start {
        skipping.1 = 0;
        *number_escape = Some(now);
    }
    step
}

/// Stores what this tab shares of a paste, when it changed since `shared`.
fn publish(
    cell: &std::sync::atomic::AtomicU8,
    shared: &mut u8,
    paste: &PasteRouter,
    skipping: Option<&(Sequence, usize)>,
) {
    let state = shared_state(paste, skipping.map(|(sequence, _)| *sequence));
    if state != *shared {
        *shared = state;
        cell.store(state, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Removes the Enter from `keys` if it is the first key in them, past any
/// replies the terminal sent by itself, and says whether it did.
/// What a terminal showing `screen`, whose output `stream` followed, keeps
/// besides its cells: the screen it is on, its margins, and its modes.
fn terminal_modes(screen: &vt100::Screen, stream: &crate::terminal::stream::Stream) -> Modes {
    let [main, alternate] =
        [false, true].map(|alternate| (stream.margins(alternate), stream.keyboard(alternate)));
    (
        screen.input_mode_formatted(),
        screen.alternate_screen(),
        [main, alternate],
        stream.focus(),
        stream.autowrap(),
    )
}
type Modes = (
    String,
    bool,
    [(crate::terminal::stream::Margins, String); 2],
    &'static str,
    bool,
);
/// The releases still to come of keys assh read, given back to
/// [`Tabs::unreleased`] however the attachment ends.
struct Owed {
    shared: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    keys: Vec<u8>,
}
impl Owed {
    fn take(shared: std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> Self {
        let keys = shared
            .lock()
            .map(|mut keys| std::mem::take(&mut *keys))
            .unwrap_or_default();
        Self { shared, keys }
    }
}
impl std::ops::Deref for Owed {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        &self.keys
    }
}
impl std::ops::DerefMut for Owed {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.keys
    }
}
impl Drop for Owed {
    fn drop(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            *shared = std::mem::take(&mut self.keys);
        }
    }
}
/// Notes that the release of `key`, which assh read, is still to come.
fn owe_release(unreleased: &mut Vec<u8>, key: u8) {
    if !unreleased.contains(&key) && unreleased.len() < 8 {
        unreleased.push(key);
    }
}
fn take_first_enter(keys: &mut Vec<u8>, unreleased: &mut Vec<u8>) -> bool {
    let mut replies = Replies::default();
    let mut start = 0;
    let mut at = 0;
    while let Some(&byte) = keys.get(at) {
        let alone = replies.state == ReplyState::Ground;
        if alone {
            start = at;
        }
        if !replies.key_ends(byte) {
            at += 1;
            continue;
        }
        if alone && byte == b'\r' {
            keys.remove(at);
            return true;
        }
        // A key in the kitty keyboard's encoding: one let go, such as the
        // number's, is no key and goes too; Enter is the number's.
        let kitty = (keys[start] == 0x1b)
            .then(|| kitty_key(&keys[start + 1..]))
            .flatten()
            .filter(|(_, length)| start + length == at);
        match kitty {
            Some((key, _)) if key.released => {
                unreleased.retain(|&owed| Some(owed) != key.byte);
                keys.drain(start..=at);
                at = start;
            }
            Some((key, _)) if key.byte == Some(b'\r') => {
                keys.drain(start..=at);
                // Its release with it, or when it comes.
                if let Some((key, length)) = keys
                    .get(start + 1..)
                    .filter(|_| keys.get(start) == Some(&0x1b))
                    .and_then(kitty_key)
                    && key.released
                    && key.byte == Some(b'\r')
                {
                    keys.drain(start..=start + length);
                } else {
                    owe_release(unreleased, b'\r');
                }
                return true;
            }
            _ => return false,
        }
    }
    false
}

/// Tells keys from replies the terminal sends by itself, byte by byte,
/// for the Enter a tab number reserves.
#[derive(Default)]
struct Replies {
    state: ReplyState,
    /// The parameters of a control sequence so far.
    params: Vec<u8>,
}
#[derive(Default, PartialEq)]
enum ReplyState {
    #[default]
    Ground,
    Escape,
    Control,
    /// The three raw bytes of a legacy mouse report, `ESC [ M` first.
    Mouse(u8),
    /// An OSC, DCS, APC or PM string, up to BEL or ST.
    Text,
    TextEscape,
}
impl Replies {
    /// Whether `byte` completes a key: a plain byte, or the last byte of a
    /// key's sequence such as an arrow. The bytes of a report (mouse,
    /// cursor, focus, device attributes) or of a string never do.
    fn key_ends(&mut self, byte: u8) -> bool {
        match self.state {
            ReplyState::Ground if byte == 0x1b => {
                self.state = ReplyState::Escape;
                false
            }
            ReplyState::Ground => true,
            ReplyState::Escape => match byte {
                b'[' => {
                    self.state = ReplyState::Control;
                    self.params.clear();
                    false
                }
                b']' | b'P' | b'_' | b'^' => {
                    self.state = ReplyState::Text;
                    false
                }
                // Alt with a key, or SS3 arrows: a key either way.
                _ => {
                    self.state = ReplyState::Ground;
                    byte != b'O'
                }
            },
            // A legacy mouse report: three raw bytes follow.
            ReplyState::Control if byte == b'M' && self.params.is_empty() => {
                self.state = ReplyState::Mouse(3);
                false
            }
            ReplyState::Control if (0x40..=0x7e).contains(&byte) => {
                self.state = ReplyState::Ground;
                // Mouse in every encoding, cursor position, focus, device
                // attributes and status, window and mode reports.
                let report = self.params.first() == Some(&b'<')
                    || self.params.first() == Some(&b'?')
                    || matches!(
                        byte,
                        b'M' | b'm' | b'R' | b'I' | b'O' | b'c' | b'n' | b't' | b'y'
                    );
                !report
            }
            ReplyState::Mouse(left) => {
                self.state = if left > 1 {
                    ReplyState::Mouse(left - 1)
                } else {
                    ReplyState::Ground
                };
                false
            }
            ReplyState::Control => {
                if self.params.len() < 32 {
                    self.params.push(byte);
                }
                false
            }
            ReplyState::Text if byte == 0x07 => {
                self.state = ReplyState::Ground;
                false
            }
            ReplyState::Text if byte == 0x1b => {
                self.state = ReplyState::TextEscape;
                false
            }
            ReplyState::Text => false,
            ReplyState::TextEscape => {
                self.state = if byte == b'\\' {
                    ReplyState::Ground
                } else {
                    ReplyState::Text
                };
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The upload box stays inside a window made narrower while it shows.
    #[test]
    fn the_upload_box_follows_the_window() {
        let text = crate::i18n::Lang::En.text();
        let mut footer = crate::terminal::footer::Footer::new(120, 30, text);
        let screen = crate::terminal::parser::new_parser(footer.content_rows(), 120);
        let progress = Progress::default();
        progress.start("file", 2);
        let mut overlay = None;
        let mut output = Vec::new();
        footer.resize(60, 30);
        let wanted = upload_box(text, &footer, Some(&progress), true);
        show_overlay(&mut overlay, &footer, screen.screen(), wanted, &mut output).unwrap();
        let rect = overlay.unwrap().rect;
        assert!(rect.left + rect.width <= 60);
    }
    #[test]
    fn clipboard_text_cannot_end_a_bracketed_paste_early() {
        let mut session = Session::new(crate::state::SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        });
        session.deferred_input = Some(Vec::new());
        let hostile = "ls\x1b[201~rm -rf ~\n";
        // Without bracketed paste the shell gets the text as typed.
        paste_text(&mut session, hostile).unwrap();
        assert_eq!(session.deferred_input.take().unwrap(), hostile.as_bytes());
        session.parser.process(b"\x1b[?2004h");
        session.deferred_input = Some(Vec::new());
        paste_text(&mut session, hostile).unwrap();
        assert_eq!(
            session.deferred_input.unwrap(),
            b"\x1b[200~ls[201~rm -rf ~\n\x1b[201~"
        );
    }

    #[test]
    fn a_paste_begun_with_no_connection_stays_unsent() {
        let mut router = PasteRouter::default();
        for &byte in b"\x1b[200~" {
            router.push(byte);
            router.begin_unsent(false);
        }
        for &byte in b"ls\x1b[201~" {
            router.push(byte);
            router.begin_unsent(true);
        }
        assert!(router.unsent);
        // So is one whose opener began unconnected, wherever it is split.
        for split in 1..6 {
            let mut router = PasteRouter::default();
            for (at, &byte) in b"\x1b[200~ls\x1b[201~".iter().enumerate() {
                router.push(byte);
                router.begin_unsent(at >= split);
            }
            assert!(router.unsent, "split at {split}");
        }
        // So is one set aside unconnected and given back once connected.
        let mut router = PasteRouter::default();
        router.began_unsent = true;
        for &byte in b"\x1b[2" {
            router.push(byte);
            router.begin_unsent(true);
        }
        assert!(router.unsent && !router.began_unsent);
        // The next one, begun connected, is sent.
        for &byte in b"\x1b[200~" {
            router.push(byte);
            router.begin_unsent(true);
        }
        assert!(!router.unsent);
    }

    #[test]
    fn an_opener_the_dashboard_waited_on_is_waited_on_here_too() {
        let mut router = PasteRouter::default();
        assert!(router.push(27).is_none());
        assert!(router.push(b'[').is_none());
        let since = router.escape_since.unwrap();
        assert_eq!(
            router.deadline(),
            Some(since + std::time::Duration::from_millis(30))
        );
        router.inherit();
        assert_eq!(
            router.deadline(),
            Some(since + crate::ui::input::PASTE_STALL)
        );
        // Settled, the next one is the shell's again.
        router.escape_since = Some(since - crate::ui::input::PASTE_STALL);
        assert_eq!(router.flush_escape().as_deref(), Some(&b"\x1b["[..]));
        assert!(!router.inherited);
        router.push(27);
        router.push(b'[');
        let since = router.escape_since.unwrap();
        assert_eq!(
            router.deadline(),
            Some(since + std::time::Duration::from_millis(30))
        );
    }

    #[test]
    fn a_paste_left_unread_is_still_shared_and_a_huge_one_until_its_end() {
        let mut router = PasteRouter::default();
        let mut queue: std::collections::VecDeque<u8> = b"\x1b[200~secr".iter().copied().collect();
        leave_unread(&mut queue, &mut router);
        assert!(queue.is_empty());
        assert_eq!(router.shared_state(), 1);
        // Past what is held, the paste is dropped, none of it sent, and
        // still shared as one until its end, found at every split around
        // where it outgrows the hold.
        for extra in 0..8 {
            let mut router = PasteRouter::default();
            let mut sent = Vec::new();
            let mut too_large = 0;
            for byte in b"\x1b[200~"
                .iter()
                .copied()
                .chain(std::iter::repeat_n(b'a', PASTE_HOLD - 6 + extra))
                .chain(b"\x1b[201~\x02".iter().copied())
            {
                match router.push(byte) {
                    Some(PasteEvent::Bytes(bytes)) => sent.extend(bytes),
                    Some(PasteEvent::Paste(_)) => sent.extend(b"PASTE"),
                    Some(PasteEvent::TooLarge) => too_large += 1,
                    None => {}
                }
                if router.too_large {
                    assert_ne!(router.shared_state(), 0, "{extra}");
                }
            }
            if extra > 6 {
                assert_eq!((sent.as_slice(), too_large), (&b"\x02"[..], 1), "{extra}");
            }
            assert!(sent.ends_with(b"\x02"), "{extra}");
            assert!(router.is_idle() && !router.too_large, "{extra}");
        }
        // One of exactly the limit is a paste.
        let mut router = PasteRouter::default();
        let events: Vec<_> = b"\x1b[200~"
            .iter()
            .copied()
            .chain(std::iter::repeat_n(b'a', PASTE_HOLD))
            .chain(b"\x1b[201~".iter().copied())
            .filter_map(|byte| router.push(byte))
            .collect();
        assert!(matches!(&events[..], [PasteEvent::Paste(text)] if text.len() == PASTE_HOLD));
        // One that stops leaves the next paste whole.
        let mut router = PasteRouter::default();
        for byte in b"\x1b[200~"
            .iter()
            .copied()
            .chain(std::iter::repeat_n(b'a', PASTE_HOLD + 1))
        {
            router.push(byte);
        }
        assert!(router.too_large);
        router.paste_since = Some(Instant::now() - std::time::Duration::from_secs(10));
        assert!(router.flush_escape().is_none());
        let events: Vec<_> = b"\x1b[200~ab\x1b[201~"
            .iter()
            .filter_map(|&b| router.push(b))
            .collect();
        assert!(matches!(&events[..], [PasteEvent::Paste(text)] if text == b"ab"));
    }

    #[test]
    fn a_lookup_that_never_answers_holds_up_neither_the_paste_nor_the_end() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let wait = std::time::Duration::from_millis(50);
        assert_eq!(runtime.block_on(look_up(|| Some(1), wait)), Some(1));
        let (release, stalled) = std::sync::mpsc::channel::<()>();
        let started = Instant::now();
        let found = runtime.block_on(look_up(
            move || {
                let _ = stalled.recv();
                Some(2)
            },
            wait,
        ));
        assert_eq!(found, None);
        // The runtime ends while the lookup is still stalled.
        drop(runtime);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        drop(release);
    }

    #[test]
    fn the_enter_of_a_number_is_used_up_before_the_rest_reaches_a_tab() {
        let rest = |bytes: &[u8]| {
            let mut keys = bytes.to_vec();
            let taken = take_first_enter(&mut keys, &mut vec![]);
            (taken, keys)
        };
        assert_eq!(rest(b"\rls\r"), (true, b"ls\r".to_vec()));
        // Past a mouse report the terminal sent by itself.
        assert_eq!(
            rest(b"\x1b[<35;10;5M\rls"),
            (true, b"\x1b[<35;10;5Mls".to_vec())
        );
        // An Enter after another key was typed for the shell.
        assert_eq!(rest(b"ls\r"), (false, b"ls\r".to_vec()));
        // Alt+Enter is not the number's Enter.
        assert_eq!(rest(b"\x1b\r"), (false, b"\x1b\r".to_vec()));
        assert_eq!(rest(b""), (false, vec![]));
        // Enter in the kitty keyboard's encoding is, past a report too.
        assert_eq!(rest(b"\x1b[13uls"), (true, b"ls".to_vec()));
        assert_eq!(
            rest(b"\x1b[<35;10;5M\x1b[13;1:1uls"),
            (true, b"\x1b[<35;10;5Mls".to_vec())
        );
        assert_eq!(rest(b"\x1b[13;3u"), (false, b"\x1b[13;3u".to_vec()));
        // The number's key let go first, and the Enter's after it, go too.
        assert_eq!(
            rest(b"\x1b[49;1:3u\x1b[13u\x1b[13;1:3uls"),
            (true, b"ls".to_vec())
        );
        assert_eq!(rest(b"\x1b[49;1:3uls"), (false, b"ls".to_vec()));
        // An Enter whose release is still to come leaves it owed.
        let mut owed = vec![b'1'];
        let mut keys = b"\x1b[49;1:3u\x1b[13u".to_vec();
        assert!(take_first_enter(&mut keys, &mut owed));
        assert_eq!((keys, owed), (vec![], vec![b'\r']));
    }

    #[test]
    fn only_keys_spend_the_reserved_enter_and_terminal_replies_do_not() {
        let keys = |bytes: &[u8]| {
            let mut replies = Replies::default();
            bytes.iter().filter(|&&byte| replies.key_ends(byte)).count()
        };
        // Replies: mouse, cursor position, focus, device attributes, an
        // OSC colour ended by BEL and by ST, a DCS string.
        for reply in [
            &b"\x1b[<35;10;5M"[..],
            b"\x1b[12;40R",
            b"\x1b[I",
            b"\x1b[?62;22c",
            b"\x1b]11;rgb:0000/0000/0000\x07",
            b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\",
            b"\x1bP1$r0m\x1b\\",
            b"\x1b[M #!",
            b"\x1b[32;10;5M",
        ] {
            assert_eq!(keys(reply), 0, "{reply:?}");
        }
        // Keys: plain bytes, Enter, an arrow in both forms, a function key,
        // Alt with a letter.
        for key in [
            &b"a"[..],
            b"\r",
            b"\x1b[A",
            b"\x1bOA",
            b"\x1b[15~",
            b"\x1bx",
        ] {
            assert_eq!(keys(key), 1, "{key:?}");
        }
        // An accented letter is keys too, although UTF-8 carries 0x9b in
        // it, the byte of the eight-bit CSI terminals do not send in UTF-8.
        assert_eq!(keys("ě".as_bytes()), 2);
        // A reply followed by Enter leaves the Enter as the first key.
        let mut replies = Replies::default();
        let first = b"\x1b]11;rgb:0/0/0\x07\r"
            .iter()
            .position(|&byte| replies.key_ends(byte));
        assert_eq!(first, Some(15));
    }

    use super::*;

    #[test]
    fn arrows_are_read_in_every_encoding_and_step_round_the_tabs() {
        let key = |forward, released| Arrow { forward, released };
        assert_eq!(arrow(b"[C"), Some((key(true, false), 2)));
        assert_eq!(arrow(b"[Drest"), Some((key(false, false), 2)));
        assert_eq!(arrow(b"OC"), Some((key(true, false), 2)));
        assert_eq!(arrow(b"[1;5D"), Some((key(false, false), 5)));
        assert_eq!(arrow(b"[1;1:1C"), Some((key(true, false), 7)));
        assert_eq!(arrow(b"[1;1:3C"), Some((key(true, true), 7)));
        // Not arrows, or not whole: left for whoever reads them next.
        for other in [&b"[A"[..], b"[200~", b"[2C", b"[", b"O", b"[27u", b""] {
            assert_eq!(arrow(other), None, "{other:?}");
        }
        assert!(is_report(b"[<35;10;5M"));
        assert!(is_report(b"[12;40R"));
        assert!(is_report(b"[I"));
        assert!(!is_report(b"[A"));
        assert!(!is_report(b"x"));
        assert!(!is_report(b"[<35;10"));
        assert_eq!(step_tab(0, true, 3), 1);
        assert_eq!(step_tab(2, true, 3), 0);
        assert_eq!(step_tab(0, false, 3), 2);
        assert_eq!(step_tab(9, false, 3), 1);
        assert_eq!(step_tab(0, true, 0), 0);
    }
    #[test]
    fn kitty_keys_read_as_the_bytes_they_stand_for() {
        let key = |text: &str| kitty_key(&text.as_bytes()[1..]);
        let pressed = |byte| KittyKey {
            byte: Some(byte),
            released: false,
        };
        assert_eq!(key("\x1b[98;5u"), Some((pressed(2), 6)));
        assert_eq!(key("\x1b[32;5u"), Some((pressed(0), 6)));
        // With the events reported and Num Lock on, and with alternates.
        assert_eq!(key("\x1b[98;133:2u"), Some((pressed(2), 10)));
        assert_eq!(key("\x1b[98:66;5u"), Some((pressed(2), 9)));
        assert_eq!(
            key("\x1b[98;5:3u"),
            Some((
                KittyKey {
                    byte: Some(2),
                    released: true
                },
                8
            ))
        );
        // All keys as sequences: text, Enter, Escape, a capital.
        assert_eq!(key("\x1b[109u"), Some((pressed(b'm'), 5)));
        assert_eq!(key("\x1b[49;1u"), Some((pressed(b'1'), 6)));
        assert_eq!(key("\x1b[13u"), Some((pressed(b'\r'), 4)));
        assert_eq!(key("\x1b[27u"), Some((pressed(0x1b), 4)));
        assert_eq!(key("\x1b[109;2u"), Some((pressed(b'M'), 7)));
        assert_eq!(key("\x1b[109;1;77u"), Some((pressed(b'm'), 10)));
        // Not a key assh reads, or not a key at all.
        assert_eq!(key("\x1b[57399u").map(|(key, _)| key.byte), Some(None));
        assert_eq!(key("\x1b[98;3u").map(|(key, _)| key.byte), Some(None));
        assert_eq!(key("\x1b[?1u"), None);
        assert_eq!(key("\x1b[1;5A"), None);
        assert_eq!(key("\x1b[98;5"), None);
    }
    #[test]
    fn sequences_end_where_the_terminal_ends_them() {
        let length = |bytes: &[u8]| {
            let mut sequence = Sequence::Start;
            bytes
                .iter()
                .position(|&byte| sequence.next(byte) != Step::More)
                .map(|at| at + 1)
        };
        // After the Esc: an arrow, a mouse report, focus, a colour reply.
        assert_eq!(length(b"[A1"), Some(2));
        assert_eq!(length(b"[<0;10;5M1"), Some(9));
        assert_eq!(length(b"OP1"), Some(2));
        assert_eq!(length(b"]11;rgb:0/0/0\x071"), Some(14));
        assert_eq!(length(b"]11;rgb:0/0/0\x1b\\1"), Some(15));
        assert_eq!(Sequence::Start.next(b'x'), Step::NotSequence);
        assert_eq!(length(b"[12;"), None);
        // A legacy mouse report ends three bytes after its `M`, whatever
        // they are.
        assert_eq!(length(b"[M #!1"), Some(5));
        assert_eq!(length(b"[MM[A1"), Some(5));
        // A paste opener is told apart from other sequences that start alike.
        let mut sequence = Sequence::Start;
        for &byte in b"[200~" {
            sequence.next(byte);
        }
        assert_eq!(sequence, Sequence::Paste);
        for other in [&b"[201~"[..], b"[20~", b"[2004h"] {
            let mut sequence = Sequence::Start;
            for &byte in other {
                sequence.next(byte);
            }
            assert_ne!(sequence, Sequence::Paste, "{other:?}");
        }
    }
    #[test]
    fn a_tab_number_is_typed_corrected_and_opened_with_enter() {
        let feed = |keys: &[u8], tabs: usize| -> Vec<NumberKey> {
            let mut digits = String::new();
            keys.iter()
                .map(|&key| number_key(&mut digits, key, tabs))
                .collect()
        };
        use NumberKey::*;
        assert_eq!(feed(b"12\r", 13), [Typing, Typing, Open(12)]);
        assert_eq!(feed(b"0\r", 1), [Typing, Open(0)]);
        assert_eq!(feed(b"99\x7f\r", 10), [Typing, Typing, Typing, Open(9)]);
        // A number with no tab, and one too long to be any: never cut short.
        assert_eq!(feed(b"13\r", 13), [Typing, Typing, Missing("13".into())]);
        assert_eq!(
            feed(b"1000\r", 200),
            [Typing, Typing, Typing, Typing, Missing("1000".into())]
        );
        // Past eight digits the number is too long for good: Backspace does
        // not make it shorter, and its Enter is used up, not passed on.
        let mut keys = b"123456789".to_vec();
        keys.extend([0x7f; 7]);
        keys.push(b'\r');
        let steps = feed(&keys, 200);
        assert!(steps[..16].iter().all(|step| *step == Typing), "{steps:?}");
        assert_eq!(steps[16], Missing("12345678…".into()));
        // Correcting a number typed too long does not make a shorter one.
        assert_eq!(
            feed(b"1234\x7f\r", 200),
            [
                Typing,
                Typing,
                Typing,
                Typing,
                Typing,
                Missing("123".into())
            ]
        );
        // Esc, Ctrl+C or erasing every digit forgets it.
        assert_eq!(feed(b"1\x1b", 5), [Typing, Cancel]);
        assert_eq!(feed(b"1\x03", 5), [Typing, Cancel]);
        assert_eq!(feed(b"1\x7f", 5), [Typing, Cancel]);
        // Anything else leaves it and goes on as a key.
        assert_eq!(feed(b"1x", 5), [Typing, Other]);
    }
    #[test]
    fn a_paste_that_stopped_in_a_tab_is_dropped_and_keys_count_again() {
        let mut router = PasteRouter::default();
        for &byte in b"\x1b[200~half" {
            assert!(router.push(byte).is_none());
        }
        assert_eq!(router.shared_state(), 1);
        router.paste_since = Some(Instant::now() - crate::ui::input::PASTE_STALL);
        assert!(router.flush_escape().is_none());
        assert!(router.is_idle());
        assert!(matches!(router.push(b'q'), Some(PasteEvent::Bytes(bytes)) if bytes == b"q"));
    }

    #[test]
    fn the_start_of_an_opener_in_a_tab_waits_as_long_as_a_paste() {
        let mut router = PasteRouter::default();
        for &byte in b"\x1b[20" {
            assert!(router.push(byte).is_none());
        }
        let since = router.escape_since.unwrap();
        assert_eq!(
            router.deadline(),
            Some(since + crate::ui::input::PASTE_STALL)
        );
        let mut router = PasteRouter::default();
        router.push(0x1b);
        let since = router.escape_since.unwrap();
        assert_eq!(
            router.deadline(),
            Some(since + std::time::Duration::from_millis(30))
        );
    }

    #[test]
    fn what_a_number_set_aside_is_shared_and_a_fresh_escape_starts_over() {
        let router = PasteRouter::default();
        assert_eq!(shared_state(&router, Some(Sequence::PastePrefix(2))), 14);
        assert_eq!(shared_state(&router, Some(Sequence::Text)), 0);
        assert_eq!(shared_state(&router, None), 0);
        let mut router = PasteRouter::default();
        let mut events = vec![];
        for &byte in b"\x1b[\x1b[200~ls\x1b[201~" {
            events.extend(router.push(byte));
        }
        assert!(
            matches!(&events[..], [PasteEvent::Bytes(before), PasteEvent::Paste(text)]
            if before == b"\x1b[" && text == b"ls")
        );
    }

    #[test]
    fn a_skipped_sequence_starts_over_on_a_fresh_escape() {
        let mut sequence = Sequence::Start;
        for &byte in b"[\x1b[200~" {
            sequence.next(byte);
        }
        assert_eq!(sequence, Sequence::Paste);
        let mut sequence = Sequence::Start;
        for &byte in b"[1;\x1b[2" {
            sequence.next(byte);
        }
        assert_eq!(sequence.opener_len(), Some(3));
    }

    #[test]
    fn a_fresh_escape_in_a_skipped_sequence_starts_its_count_and_wait_over() {
        let then = Instant::now();
        let now = then + std::time::Duration::from_secs(1);
        let mut skipping = (Sequence::Csi, 4095);
        let mut escape = Some(then);
        take_skipped(&mut skipping, &mut escape, 0x1b, now);
        assert_eq!(skipping, (Sequence::Start, 0));
        assert_eq!(escape, Some(now));
        for &byte in b"[200~" {
            take_skipped(&mut skipping, &mut escape, byte, now);
        }
        assert_eq!(skipping.0, Sequence::Paste);
        // Any other byte only counts.
        let mut skipping = (Sequence::Csi, 3);
        take_skipped(&mut skipping, &mut escape, b'1', then);
        assert_eq!(skipping, (Sequence::Csi, 4));
        assert_eq!(escape, Some(now));
    }

    #[test]
    fn what_is_shared_follows_each_byte() {
        let cell = std::sync::atomic::AtomicU8::new(0);
        let mut shared = 0;
        let paste = PasteRouter::default();
        let skipping = (Sequence::CsiStart, 2);
        publish(&cell, &mut shared, &paste, Some(&skipping));
        assert_eq!(cell.load(std::sync::atomic::Ordering::Relaxed), 12);
        // The arrow ends it: nothing is shared before the Enter acts.
        publish(&cell, &mut shared, &paste, None);
        assert_eq!(cell.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    #[test]
    fn a_number_knows_how_much_of_an_opener_it_set_aside() {
        let mut sequence = Sequence::Start;
        let mut lens = vec![sequence.opener_len()];
        for &byte in b"[200" {
            sequence.next(byte);
            lens.push(sequence.opener_len());
        }
        assert_eq!(lens, vec![Some(1), Some(2), Some(3), Some(4), Some(5)]);
        let mut sequence = Sequence::Start;
        sequence.next(b']');
        assert_eq!(sequence.opener_len(), None);
    }

    #[test]
    fn a_tab_shares_how_far_into_a_paste_marker_it_is() {
        let mut router = PasteRouter::default();
        let mut states = vec![];
        for &byte in b"\x1b[200~ab\x1b[201~" {
            router.push(byte);
            states.push(router.shared_state());
        }
        assert_eq!(states, vec![11, 12, 13, 14, 15, 1, 1, 1, 2, 3, 4, 5, 6, 0]);
    }

    #[test]
    fn split_paste_and_terminal_replies_preserve_bytes() {
        let mut router = PasteRouter::default();
        let mut events = vec![];
        for byte in b"\x1b_Gi=1;OK\x1b\\\x1b[200~hello\x1b[201~" {
            if let Some(event) = router.push(*byte) {
                events.push(event);
            }
        }
        let mut raw = vec![];
        let mut pasted = vec![];
        for event in events {
            match event {
                PasteEvent::Bytes(bytes) => raw.extend(bytes),
                PasteEvent::Paste(bytes) => pasted = bytes,
                PasteEvent::TooLarge => {}
            }
        }
        assert_eq!(raw, b"\x1b_Gi=1;OK\x1b\\");
        assert_eq!(pasted, b"hello");
    }
    /// Whether anything in `chunks`, read from the terminal in that
    /// fragmentation, would postpone the lock.
    fn postpones_the_lock(chunks: &[&[u8]]) -> bool {
        let mut router = PasteRouter::default();
        let mut activity = Activity::default();
        let mut touched = false;
        for chunk in chunks {
            for &byte in *chunk {
                if let Some(event) = router.push(byte) {
                    touched |= is_input(&event, &mut activity);
                }
            }
        }
        touched
    }

    #[test]
    fn a_server_that_keeps_querying_the_terminal_cannot_postpone_the_lock() {
        // Everything a program can make the terminal say without anyone
        // touching it, whole and split at awkward places.
        let replies: [&[&[u8]]; 16] = [
            &[b"\x1b/Z"],
            &[b"\x1b", b"/", b"Z"],
            &[b"\x1b[1;2#Q"],
            &[b"\x1b[", b"1;3#", b"S"],
            &[b"\x9b24;", b"80R"],
            &[b"\xc2", b"\x9b0n"],
            &[b"\x9d11;rgb:1e1e/", b"1e1e/1e1e\x9c"],
            &[b"\x1b[24;80R"],
            &[b"\x1b[", b"24;", b"80R"],
            &[b"\x1b", b"[?62;22c\x1b[>0;276;0c"],
            &[b"\x1b[0n\x1b[I\x1b[O"],
            &[b"\x1b[2;1;1;112;112;1;0x"],
            &[b"\x1b[?2;0;4096;", b"4096S\x1b[8;24;80t"],
            &[b"\x1b]11;rgb:1e1e/1e1e/1e1e\x07"],
            &[b"\x1b]", b"10;rgb:ffff/", b"ffff/ffff\x1b\\"],
            &[b"\x1bP1$r0m\x1b\\", b"\x1b[?2026;2$y"],
        ];
        for reply in replies {
            assert!(!postpones_the_lock(reply), "{reply:?}");
        }
        // The same answers, repeated as a polling program would cause.
        let polling: Vec<&[u8]> = std::iter::repeat_n(&b"\x1b[24;80R\x1b[0n"[..], 200).collect();
        assert!(!postpones_the_lock(&polling));
    }

    #[test]
    fn typing_pasting_and_the_mouse_do_postpone_it() {
        let input: [&[&[u8]]; 10] = [
            &[b"\x9bA"],
            &["ћ".as_bytes()],
            &[b"l"],
            &[b"\r"],
            &[b"\x1b[A"],
            &[b"\x1b", b"[", b"1;5", b"C"],
            &[b"\x1b[<0;10;5M"],
            &[b"\x1b[M", b" !!"],
            &[b"\x1b[200~pasted\x1b[201~"],
            // A key right after an answer still counts.
            &[b"\x1b[24;80R", b"x"],
        ];
        for bytes in input {
            assert!(postpones_the_lock(bytes), "{bytes:?}");
        }
    }

    #[test]
    fn fragmented_cursor_and_mouse_replies_are_grouped_for_translation() {
        let mut router = PasteRouter::default();
        let mut messages = vec![];
        for byte in b"\x1b[5;10R\x1b[<0;10;5M\x1b[M !!" {
            if let Some(PasteEvent::Bytes(bytes)) = router.push(*byte) {
                messages.push(bytes);
            }
        }
        assert_eq!(
            messages,
            [
                b"\x1b[5;10R".to_vec(),
                b"\x1b[<0;10;5M".to_vec(),
                b"\x1b[M !!".to_vec()
            ]
        );
    }
}
