use crate::i18n::{self, Lang, Text};
use crate::remote::bootstrap::{Shell, ShellsError};
use crate::terminal::status::SessionStatus;
use crate::{
    backup::{Background, Job, command::Paths},
    config::Config,
    state::{SavedSession, Store},
    terminal::{idle::Idle, session::Session},
    tunnel::ManagedTunnel,
    vault::Key,
};
use anyhow::{Context, Result};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind},
    execute,
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Span,
};
use zeroize::{Zeroize, Zeroizing};
mod dashboard;
mod discarding;
pub(crate) mod input;
pub(crate) use lock::wordmark_ansi;
mod lock;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The dashboard column the arrows act in: ← and → move between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Column {
    #[default]
    Servers,
    Sessions,
    Tunnels,
}

/// Asking a server which shells it holds, after Enter on it.
struct Lookup {
    host: String,
    /// When the question went out: the wait's spinner turns from it.
    started: Instant,
    /// Whether the server is being sent this version's agent first.
    updating: bool,
    result: tokio::sync::oneshot::Receiver<Result<Vec<Shell>, ShellsError>>,
    _task: crate::terminal::async_io::Task<()>,
}

/// The shells open on a server that are not among the tabs: one to join,
/// as another person with the same login there opened it, or row 0 for a
/// new one.
pub(crate) struct Picker {
    pub(crate) host: String,
    pub(crate) shells: Vec<Shell>,
    pub(crate) selected: usize,
    /// Why the server could not be asked: then no shell is offered.
    pub(crate) error: Option<String>,
    /// Whether a new tab may open there. Not when the server could not be
    /// prepared, as a tab would fail the same way: Enter asks again.
    pub(crate) new_allowed: bool,
}

/// The most shells the list offers: more than anyone keeps open by hand.
const SHELLS_SHOWN: usize = 100;

/// When a shell named by this client started: the nanoseconds in its name.
fn opened_at(name: &str) -> Option<u128> {
    name.strip_prefix("assh-")?.parse().ok()
}

/// How many minutes before `now` a shell named by this client started.
/// Other names, and times ahead, have none.
pub(crate) fn opened_minutes(name: &str, now: SystemTime) -> Option<u64> {
    let now = now.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    u64::try_from(now.checked_sub(opened_at(name)?)? / 60_000_000_000).ok()
}

struct App {
    port_prompt: Option<PortPrompt>,
    lookup: Option<Lookup>,
    picker: Option<Picker>,
    /// Enter on a server asks it for its open shells first. Off where no
    /// server may be reached, as in unit tests: a new tab opens at once.
    look_up_shells: bool,
    config: Config,
    hosts: Vec<String>,
    tunnels: Vec<ManagedTunnel>,
    sessions: Vec<Session>,
    store: Store,
    selected_host: usize,
    selected_tunnel: usize,
    /// The tab the sessions column points at; kept within the tabs.
    selected_session: usize,
    focus: Column,
    active: Option<usize>,
    prefix: bool,
    /// The byte the prefix was typed as: Ctrl+B, or NUL for Ctrl+Space.
    prefix_byte: u8,
    /// The tab chosen with the arrows after the prefix, by its host and
    /// name, as the tabs may change before Enter opens it.
    tab_pick: Option<(String, String)>,
    direct_requested: bool,
    message: String,
    /// The catalog every part of the dashboard is drawn with.
    text: &'static Text,
    /// A language chosen with `l` that the main loop still has to hand to
    /// its [`LanguageSaver`].
    unsaved_language: Option<Lang>,
    /// The lock view, while the interface is locked.
    lock: Option<lock::Lock>,
    /// When the interface locks unless someone types.
    idle: Idle,
    /// Where a backup reads from, and the one that may be running.
    paths: Paths,
    backup: Background,
    /// A tab number being typed, until Enter opens that tab.
    tab_number: Option<TabNumber>,
    /// The tab used most recently in this run, saved for `connect --last`
    /// when assh ends rather than on every switch.
    last_used: Option<SavedSession>,
    /// One connection per server that has tabs and has been attached to,
    /// following its load for the terminal's gauges. Kept across tab
    /// switches, dropped with the server's last tab.
    watchers: std::collections::HashMap<String, crate::remote::metrics::Watcher>,
    /// Until when an Enter belongs to a number that opened nothing.
    late_enter: Option<Instant>,
    /// Keys read in a tab whose release, still to come, is no tab's.
    unreleased: Arc<std::sync::Mutex<Vec<u8>>>,
    /// Keys typed after a number in the read that switched tabs, for the
    /// tab it opens and no other.
    carried_input: Option<Carried>,
    /// How much of a paste begun at the lock has been dropped, and since
    /// when, while it waits for its end: drawn as a notice.
    discarding: Option<(u64, Instant)>,
    /// Which parts of the attached terminal's frame are shown; kept across
    /// attachments and saved when it changes.
    chrome: crate::terminal::footer::Chrome,
}
/// The digits typed so far, and the tabs they were typed against: a tab that
/// ends meanwhile renumbers the rest, and the number would open another one.
struct TabNumber {
    digits: String,
    tabs: Vec<(String, String)>,
    /// The tabs changed after the first digit: Enter opens nothing.
    stale: bool,
    /// When it opens by itself, unless another digit comes first.
    due: Instant,
}
use crate::terminal::direct::{LATE_ENTER, step_tab};
/// Tab numbers have at most two digits.
const TAB_NUMBER_DIGITS: usize = 2;
/// Digits kept while typing: more than a number has, so that a number typed
/// too long is refused whole instead of being cut to a shorter one.
const TAB_NUMBER_TYPED: usize = 8;
use crate::terminal::direct::TOO_LONG;
/// Digits in a port.
const PORT_DIGITS: usize = 5;
/// The mirror question: first the port on the server, then the local one.
struct PortPrompt {
    host: String,
    input: String,
    error: String,
    /// The port on the server once it is given: the local one is asked next.
    remote: Option<u16>,
    /// `input` is a suggestion that the first digit typed or pasted replaces.
    prefilled: bool,
}
impl PortPrompt {
    /// Adds `digits`, whole or not at all.
    fn type_digits(&mut self, digits: &str) {
        let kept = if self.prefilled { "" } else { &self.input };
        if kept.len() + digits.len() <= PORT_DIGITS {
            self.input = format!("{kept}{digits}");
            self.prefilled = false;
            self.error.clear();
        }
    }
}

type Write<T> = dyn Fn(&Path, T) -> Result<()> + Send + Sync;

/// Saves a preference in the background, one write at a time, so the
/// dashboard keeps drawing and reading keys while a file is synced to disk.
/// Only the latest choice is written; an older one still pending is dropped.
struct Saver<T> {
    dir: PathBuf,
    /// The latest choice not yet handed to a write; older ones are obsolete.
    pending: Option<T>,
    running: Option<tokio::task::JoinHandle<Result<()>>>,
    /// Performs one write; replaced in tests to control its timing.
    write: Arc<Write<T>>,
}
type LanguageSaver = Saver<Lang>;
impl LanguageSaver {
    fn new(dir: &Path) -> Self {
        Saver::with(dir, Arc::new(crate::state::save_language))
    }
}
/// Saves which parts of the attached terminal's frame are hidden.
fn chrome_saver(dir: &Path) -> Saver<crate::terminal::footer::Chrome> {
    Saver::with(
        dir,
        Arc::new(|dir: &Path, chrome: crate::terminal::footer::Chrome| {
            crate::state::save_hidden(dir, !chrome.header, !chrome.footer)
        }),
    )
}
impl<T: Send + 'static> Saver<T> {
    fn with(dir: &Path, write: Arc<Write<T>>) -> Self {
        Self {
            dir: dir.to_path_buf(),
            pending: None,
            running: None,
            write,
        }
    }
    fn request(&mut self, value: T) {
        self.pending = Some(value);
    }
    /// Collects a write that has finished and starts the next one. Never
    /// waits for the disk. Returns the error of a write that failed.
    async fn poll(&mut self) -> Option<anyhow::Error> {
        let mut failure = None;
        if self.running.as_ref().is_some_and(|task| task.is_finished())
            && let Some(task) = self.running.take()
        {
            failure = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r)
                .err();
        }
        if self.running.is_none()
            && let Some(value) = self.pending.take()
        {
            let dir = self.dir.clone();
            let write = self.write.clone();
            self.running = Some(tokio::task::spawn_blocking(move || {
                let saved = write(&dir, value);
                // Wake the dashboard so it collects the result.
                crate::terminal::async_io::changed();
                saved
            }));
        }
        failure
    }
    /// Waits for every requested write, for use before the state lock is
    /// released on the way out.
    async fn finish(&mut self) -> Option<anyhow::Error> {
        let mut failure = None;
        while self.running.is_some() || self.pending.is_some() {
            if let Some(task) = self.running.take() {
                failure = task
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r)
                    .err()
                    .or(failure);
            }
            failure = self.poll().await.or(failure);
        }
        failure
    }
}

impl App {
    /// Removes the tabs whose shell the server reported ended. A tab that
    /// failed is never removed here: it stays, shows why, and is tried
    /// again, so a passing failure cannot cost the saved tabs.
    fn prune_finished_sessions(&mut self) -> Result<()> {
        let count = self.sessions.iter().filter(|s| s.ended).count();
        if count == 0 {
            return Ok(());
        }
        let active = self
            .active
            .and_then(|i| self.sessions.get(i))
            .map(|s| (s.saved.host.clone(), s.saved.name.clone()));
        // The selected tab stays selected; one that ended leaves the
        // selection on the tab that took its place.
        let selected = self
            .selected_session
            .min(self.sessions.len().saturating_sub(1));
        let kept = self.sessions[..selected]
            .iter()
            .filter(|s| !s.ended)
            .count();
        // Saved first: if that fails, the tabs stay, and with them their
        // marks, until the next attempt.
        self.store.save(
            &self
                .sessions
                .iter()
                .filter(|s| !s.ended)
                .map(|s| s.saved.clone())
                .collect::<Vec<_>>(),
        )?;
        self.sessions.retain(|s| !s.ended);
        self.selected_session = kept.min(self.sessions.len().saturating_sub(1));
        self.active = active.and_then(|(host, name)| {
            self.sessions
                .iter()
                .position(|s| s.saved.host == host && s.saved.name == name)
        });
        self.message = (self.text.ui.shells_ended)(count);
        Ok(())
    }
    /// The mirror of `port` on `host`, if there is one.
    fn mirror_index(&self, host: &str, port: u16) -> Option<usize> {
        self.tunnels.iter().position(|t| {
            t.mirror
                .as_ref()
                .is_some_and(|m| m.host == host && m.remote_port == port)
        })
    }
    /// Mirrors `remote` on `host` to the `local` port, or the next free one
    /// above it. A mirror that exists is enabled and given the new local
    /// port instead of being duplicated. Saved before anything changes.
    fn create_mirror(&mut self, host: String, remote: u16, local: u16) -> Result<()> {
        let first = (local != remote).then_some(local);
        let intent = crate::state::SavedTunnel {
            host,
            remote_port: remote,
            local_port: None,
            first_local_port: first,
            enabled: true,
        };
        intent.validate()?;
        let existing = self.mirror_index(&intent.host, remote);
        let mut pending = crate::tunnel::saved(&self.tunnels);
        match existing.and_then(|index| self.tunnels[index].saved()) {
            Some(saved) => {
                if let Some(entry) = pending.iter_mut().find(|m| **m == saved) {
                    entry.enabled = true;
                    entry.ask_local_port(first);
                }
            }
            None => pending.push(intent.clone()),
        }
        crate::tunnel::sort_saved(&mut pending);
        self.store.save_tunnels(&pending)?;
        if let Some(index) = existing {
            self.selected_tunnel = index;
            let tunnel = &mut self.tunnels[index];
            tunnel.ask_local_port(first);
            if !tunnel.enabled {
                tunnel.toggle();
            }
        } else {
            let (host, port) = (intent.host.clone(), intent.remote_port);
            self.tunnels.push(ManagedTunnel::mirror(intent));
            crate::tunnel::sort(&mut self.tunnels);
            self.selected_tunnel = self
                .mirror_index(&host, port)
                .unwrap_or(self.tunnels.len() - 1);
        }
        self.message = self.text.ui.mirror_saved.into();
        Ok(())
    }
    /// Switches the interface language. States are data, so the next frame
    /// renders them in the new language; the notice is replaced because it
    /// was already rendered in the old one.
    fn set_language(&mut self, lang: Lang) {
        self.text = lang.text();
        i18n::set(lang);
        self.message = (self.text.ui.language_changed)(self.text.name);
        self.unsaved_language = Some(lang);
    }
    fn save(&self) -> Result<()> {
        self.store.save(
            &self
                .sessions
                .iter()
                .map(|s| s.saved.clone())
                .collect::<Vec<_>>(),
        )
    }
    /// Back to the dashboard from the open tab, which the sessions column
    /// then points at.
    fn leave_tab(&mut self) {
        if let Some(i) = self.active.take() {
            self.selected_session = i;
        }
    }
    /// Up or down in the focused column, stopping at either end.
    fn step(&mut self, delta: isize) {
        let (index, count) = match self.focus {
            Column::Servers => (&mut self.selected_host, self.hosts.len()),
            Column::Sessions => (&mut self.selected_session, self.sessions.len()),
            Column::Tunnels => (&mut self.selected_tunnel, self.tunnels.len()),
        };
        *index = index
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
    }
    fn open(&mut self) -> Result<()> {
        let Some(host) = self.hosts.get(self.selected_host).cloned() else {
            return Ok(());
        };
        self.new_tab(host)
    }
    /// A tab with a new shell on `host`.
    fn new_tab(&mut self, host: String) -> Result<()> {
        let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        self.open_named(host, format!("assh-{id}"), None, false)
    }
    /// Opens a tab on the shell `name` at `host`. One joined from the
    /// server's list attaches only if the server still lists it when the tab
    /// opens: one that ended since is not started anew under its name.
    fn open_named(
        &mut self,
        host: String,
        name: String,
        title: Option<String>,
        joined: bool,
    ) -> Result<()> {
        let mut session = Session::new(SavedSession { host, name, title });
        session.stopped = true;
        if joined {
            crate::remote::bootstrap::refresh_inventory(&self.config, &session.saved.host);
            session.resume_confirming_end();
        }
        self.sessions.push(session);
        self.active = Some(self.sessions.len() - 1);
        self.direct_requested = true;
        // Sealing and syncing the file blocks, here as from a key.
        match tokio::runtime::Handle::try_current() {
            Ok(_) => tokio::task::block_in_place(|| self.save()),
            Err(_) => self.save(),
        }
    }
    /// Enter on a server: asks it for the shells it holds, to offer joining
    /// one. Where nothing may be asked, a new tab opens at once.
    fn look_up_shells(&mut self) -> Result<()> {
        let Some(host) = self.hosts.get(self.selected_host).cloned() else {
            return Ok(());
        };
        if !self.look_up_shells {
            return self.new_tab(host);
        }
        self.ask_shells(host)
    }
    /// Asks `host` for its shells in the background.
    fn ask_shells(&mut self, host: String) -> Result<()> {
        let (tx, result) = tokio::sync::oneshot::channel();
        let (config, server) = (self.config.clone(), host.clone());
        let task = tokio::spawn(async move {
            let _ = tx.send(crate::remote::bootstrap::shells(&config, &server).await);
            crate::terminal::async_io::changed();
        });
        self.lookup = Some(Lookup {
            host,
            started: Instant::now(),
            updating: false,
            result,
            _task: crate::terminal::async_io::Task(task),
        });
        Ok(())
    }
    /// The titles tabs on `host` had in the saved states the history
    /// keeps, newest first, by shell name. Reading them blocks, as saving
    /// does; a history that cannot be read gives none.
    fn earlier_titles(&self, host: &str) -> std::collections::HashMap<String, String> {
        let history = match tokio::runtime::Handle::try_current() {
            Ok(_) => tokio::task::block_in_place(|| self.store.history()),
            Err(_) => self.store.history(),
        };
        let mut titles = std::collections::HashMap::new();
        for earlier in history.unwrap_or_default() {
            for session in earlier.sessions {
                if session.host == host
                    && let Some(title) = session.title
                {
                    titles.entry(session.name).or_insert(title);
                }
            }
        }
        titles
    }
    /// The server's answer, once it came. A failed question opens nothing:
    /// the list says what went wrong. Where only the list failed, a shell
    /// may be open there all the same and a new one is offered; where the
    /// server could not be prepared, a tab would fail too, and Enter asks
    /// again.
    fn poll_lookup(&mut self) -> Result<()> {
        let Some(lookup) = &mut self.lookup else {
            return Ok(());
        };
        lookup.updating = crate::remote::bootstrap::updating(&self.config, &lookup.host);
        let result = match lookup.result.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return Ok(()),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => Err(ShellsError::Unlisted(
                anyhow::anyhow!(self.text.msg.remote_check_interrupted),
            )),
        };
        let Some(Lookup { host, .. }) = self.lookup.take() else {
            return Ok(());
        };
        match result {
            Ok(shells) => self.found_shells(host, shells),
            Err(error) => {
                let (error, new_allowed) = match error {
                    ShellsError::Unprepared(error) => (error, false),
                    ShellsError::Unlisted(error) => (error, true),
                };
                self.picker = Some(Picker {
                    host,
                    shells: vec![],
                    selected: 0,
                    error: Some(format!("{error:#}")),
                    new_allowed,
                });
                Ok(())
            }
        }
    }
    /// Offers the shells on `host` that are not among the tabs, newest
    /// first; with none, a new tab opens.
    fn found_shells(&mut self, host: String, shells: Vec<Shell>) -> Result<()> {
        let tabs: std::collections::HashSet<&str> = self
            .sessions
            .iter()
            .filter(|tab| tab.saved.host == host)
            .map(|tab| tab.saved.name.as_str())
            .collect();
        let mut shells: Vec<Shell> = shells
            .into_iter()
            .filter(|shell| !tabs.contains(shell.name.as_str()))
            .collect();
        if shells.is_empty() {
            return self.new_tab(host);
        }
        // A shell that was a tab here once keeps the title it had then.
        let titles = self.earlier_titles(&host);
        for shell in &mut shells {
            shell.title = titles.get(&shell.name).cloned();
        }
        // Newest first; names with no time in them after the rest.
        shells.sort_by_key(|shell| std::cmp::Reverse(opened_at(&shell.name)));
        shells.truncate(SHELLS_SHOWN);
        self.picker = Some(Picker {
            host,
            shells,
            selected: 0,
            error: None,
            new_allowed: true,
        });
        Ok(())
    }
    /// A key while the server is asked, or while its shells are offered.
    /// Returns `None` when neither is on screen.
    fn shells_key(&mut self, code: KeyCode) -> Option<Result<bool>> {
        if self.lookup.is_some() {
            match code {
                KeyCode::Esc => self.lookup = None,
                KeyCode::Char('q') => return Some(Ok(false)),
                _ => {}
            }
            return Some(Ok(true));
        }
        let picker = self.picker.as_mut()?;
        match code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Up | KeyCode::Char('k') => picker.selected = picker.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                picker.selected = (picker.selected + 1).min(picker.shells.len());
            }
            // A tab could not open there either: Enter asks again, as after
            // fixing what failed.
            KeyCode::Enter if !picker.new_allowed => {
                let host = self.picker.take()?.host;
                if self.look_up_shells {
                    return Some(self.ask_shells(host).map(|()| true));
                }
            }
            KeyCode::Char('n') if !picker.new_allowed => {}
            KeyCode::Char('n') | KeyCode::Enter => {
                let Picker {
                    host,
                    shells,
                    selected,
                    ..
                } = self.picker.take()?;
                let shell = (code == KeyCode::Enter)
                    .then(|| selected.checked_sub(1).and_then(|i| shells.get(i)))
                    .flatten();
                return Some(
                    match shell {
                        Some(shell) => {
                            self.open_named(host, shell.name.clone(), shell.title.clone(), true)
                        }
                        None => self.new_tab(host),
                    }
                    .map(|()| true),
                );
            }
            _ => {}
        }
        Some(Ok(true))
    }
    fn control(&mut self, event: KeyEvent) -> Result<bool> {
        let key = event.code;
        // With Ctrl or Alt it is none of the dashboard's: for a tab that is
        // opening it is that tab's, as the tab reads it.
        let modified = event
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if modified && self.direct_requested {
            self.carry_shortcut(&event);
            return Ok(true);
        }
        match key {
            KeyCode::Char('q') => return Ok(false),
            KeyCode::Char('d') | KeyCode::Esc => {
                if self.direct_requested
                    && let Some(i) = self.active
                {
                    self.sessions[i].pause();
                }
                self.direct_requested = false;
                self.leave_tab();
            }
            KeyCode::Char('n') => self.open()?,
            KeyCode::Char('t') => {
                if let Some(host) = self.hosts.get(self.selected_host) {
                    self.port_prompt = Some(PortPrompt {
                        host: host.clone(),
                        input: String::new(),
                        error: String::new(),
                        remote: None,
                        prefilled: false,
                    });
                }
            }
            KeyCode::Char('f') => self.direct_requested = self.active.is_some(),
            KeyCode::Char('r') => {
                if let Some(i) = self.active {
                    self.sessions[i].reconnect();
                }
            }
            KeyCode::Char('x') => {
                if let Some(i) = self.active {
                    self.sessions.remove(i);
                    if self.selected_session > i {
                        self.selected_session -= 1;
                    }
                    self.selected_session = self
                        .selected_session
                        .min(self.sessions.len().saturating_sub(1));
                    self.active = if self.sessions.is_empty() {
                        None
                    } else {
                        Some(i.min(self.sessions.len() - 1))
                    };
                    self.save()?;
                    self.message = self.text.ui.tab_removed.into();
                }
            }
            KeyCode::Char(']') | KeyCode::Char('/') | KeyCode::Right | KeyCode::Tab => {
                self.cycle(1)
            }
            KeyCode::Char('[') | KeyCode::Left | KeyCode::BackTab => self.cycle(-1),
            KeyCode::Char(c) if c.is_ascii_digit() => self.begin_tab_number(c),
            // A shortcut of the tab that is opening is that tab's: it reads
            // it, and what follows, once it opens.
            KeyCode::Char(_) if self.direct_requested => self.carry_shortcut(&event),
            _ => {}
        }
        Ok(true)
    }
    /// Keeps the prefix and `event` for the tab that is opening, which
    /// reads them, and what follows, once it opens.
    fn carry_shortcut(&mut self, event: &KeyEvent) {
        if let Some(i) = self.active
            && let Some(mut bytes) = carried_key(event)
        {
            let mut keys = vec![self.prefix_byte];
            keys.extend(&bytes);
            bytes.zeroize();
            let tabs = tab_ids(&self.sessions);
            self.carried_input = Some(Carried::new(&self.sessions[i].saved, keys, tabs));
        }
    }
    fn tab_ids(&self) -> Vec<(String, String)> {
        self.sessions
            .iter()
            .map(|s| (s.saved.host.clone(), s.saved.name.clone()))
            .collect()
    }
    fn begin_tab_number(&mut self, digit: char) {
        self.tab_number = Some(TabNumber {
            digits: digit.to_string(),
            tabs: self.tab_ids(),
            stale: false,
            due: Instant::now() + crate::terminal::direct::TAB_NUMBER_IDLE,
        });
        self.message = (self.text.ui.tab_number)(&digit.to_string());
        // With no tab of two digits the number is complete. The Enter that
        // may follow it is still taken as its own, whether it opened a tab
        // or not.
        if self.sessions.len() <= crate::terminal::direct::SINGLE_DIGIT_TABS {
            self.open_tab_number();
            self.late_enter = Some(Instant::now() + LATE_ENTER);
        }
    }
    /// Handles a key while a tab number is being typed. Returns whether the
    /// key was used; any other key cancels the number and acts as usual.
    fn tab_number_key(&mut self, code: KeyCode) -> bool {
        // A number past its pause opens before the key is looked at, and
        // that key, typed for the dashboard, is not passed on to the tab.
        if self.expire_tab_number(Instant::now()) {
            return true;
        }
        // Only the very next key may be the Enter of a number that opened
        // nothing by itself.
        if let Some(until) = self.late_enter.take()
            && code == KeyCode::Enter
            && Instant::now() < until
        {
            return true;
        }
        let Some(number) = &mut self.tab_number else {
            return false;
        };
        if matches!(code, KeyCode::Char(c) if c.is_ascii_digit()) || code == KeyCode::Backspace {
            number.due = Instant::now() + crate::terminal::direct::TAB_NUMBER_IDLE;
        }
        match code {
            KeyCode::Char(c) if c.is_ascii_digit() => {
                if !number.digits.ends_with(TOO_LONG) {
                    number.digits.push(c);
                    if number.digits.len() > TAB_NUMBER_TYPED {
                        number.digits.pop();
                        number.digits.push(TOO_LONG);
                    }
                }
                if !number.stale {
                    self.message = (self.text.ui.tab_number)(&number.digits);
                }
            }
            // A number already too long stays so until Enter or Esc.
            KeyCode::Backspace if number.digits.ends_with(TOO_LONG) => {}
            KeyCode::Backspace => {
                number.digits.pop();
                if number.digits.is_empty() {
                    self.tab_number = None;
                    self.message.clear();
                } else if !number.stale {
                    self.message = (self.text.ui.tab_number)(&number.digits);
                }
            }
            KeyCode::Enter => {
                self.open_tab_number();
            }
            KeyCode::Esc => {
                self.tab_number = None;
                self.message.clear();
            }
            _ => {
                self.tab_number = None;
                self.message.clear();
                return false;
            }
        }
        true
    }
    /// Opens the tab the number names, if it still names one. Returns
    /// whether it did.
    fn open_tab_number(&mut self) -> bool {
        let Some(number) = self.tab_number.take() else {
            return false;
        };
        let index = number
            .digits
            .parse::<usize>()
            .ok()
            .filter(|_| number.digits.len() <= TAB_NUMBER_DIGITS);
        if number.stale || number.tabs != self.tab_ids() {
            self.message = self.text.ui.tabs_changed.into();
        } else if let Some(i) = index.filter(|&i| i < self.sessions.len()) {
            self.message.clear();
            self.active = Some(i);
            self.direct_requested = true;
            return true;
        } else {
            self.message = (self.text.ui.no_such_tab)(&number.digits);
        }
        false
    }
    /// Opens a number nobody added a digit to for a moment, as Enter would.
    /// One that opens nothing still takes the Enter that may follow it.
    /// Returns whether it opened a tab.
    fn expire_tab_number(&mut self, now: Instant) -> bool {
        if !self
            .tab_number
            .as_ref()
            .is_some_and(|number| now >= number.due)
        {
            return false;
        }
        let opened = self.open_tab_number();
        // Whether it opened a tab or not, the Enter that may follow is the
        // number's.
        self.late_enter = Some(now + LATE_ENTER);
        opened
    }
    /// Ends the connections of servers that no longer have a tab.
    fn drop_unused_watchers(&mut self) {
        let sessions = &self.sessions;
        self.watchers
            .retain(|host, _| sessions.iter().any(|s| &s.saved.host == host));
    }
    /// Marks a number typed against tabs that have changed since. It stays
    /// pending, so the Enter meant for it is used up instead of opening a
    /// new tab, but it opens nothing.
    fn drop_stale_tab_number(&mut self) {
        let ids = self.tab_ids();
        if let Some(number) = &mut self.tab_number
            && !number.stale
            && number.tabs != ids
        {
            number.stale = true;
            self.message = self.text.ui.tabs_changed.into();
        }
    }
    /// Tab `i` could not be opened. It stays selected on the dashboard, not
    /// opened, so that `Ctrl+B`, `r` retries it at once and `Ctrl+B`, `x`
    /// removes it, however quickly each attempt fails.
    /// The tab chosen with the arrows, where it is now; none once it is gone.
    fn picked(&self) -> Option<usize> {
        let (host, name) = self.tab_pick.as_ref()?;
        self.sessions
            .iter()
            .position(|s| &s.saved.host == host && &s.saved.name == name)
    }
    /// Chooses tab `i` with the arrows; on the dashboard the sessions'
    /// column follows it.
    fn pick(&mut self, i: usize) {
        let Some(session) = self.sessions.get(i) else {
            return;
        };
        self.tab_pick = Some((session.saved.host.clone(), session.saved.name.clone()));
        if self.active.is_none() {
            self.focus = Column::Sessions;
            self.selected_session = i;
        }
    }
    /// A key while a tab is chosen with the arrows: they move the choice,
    /// Enter opens it, Esc gives up. Any other key gives up too and is
    /// handled as it would have been. Says whether the key was used up.
    fn pick_key(&mut self, key: KeyCode) -> bool {
        let Some(picked) = self.picked() else {
            // The tab went away meanwhile: Enter opens nothing.
            self.tab_pick = None;
            return key == KeyCode::Enter;
        };
        match key {
            KeyCode::Left | KeyCode::Right => {
                self.pick(step_tab(picked, key == KeyCode::Right, self.sessions.len()));
            }
            KeyCode::Enter => {
                self.tab_pick = None;
                self.active = Some(picked);
                self.direct_requested = true;
            }
            KeyCode::Esc => self.tab_pick = None,
            _ => {
                self.tab_pick = None;
                return false;
            }
        }
        true
    }
    fn cycle(&mut self, delta: isize) {
        if !self.sessions.is_empty() {
            self.active = Some(
                (self.active.map(|i| i as isize).unwrap_or(-1) + delta)
                    .rem_euclid(self.sessions.len() as isize) as usize,
            );
            self.direct_requested = true;
        }
    }
    /// Enter in the mirror question: the port on the server leads to the
    /// local one, suggested as the same or the mirror's current choice; the
    /// local one creates the mirror.
    fn answer_port(&mut self) {
        let Some(prompt) = &mut self.port_prompt else {
            return;
        };
        let Some(port) = prompt.input.parse::<u16>().ok().filter(|p| *p > 0) else {
            prompt.error = self.text.ui.port_invalid.into();
            return;
        };
        let host = prompt.host.clone();
        let Some(remote) = prompt.remote else {
            let local = self
                .mirror_index(&host, port)
                .and_then(|index| self.tunnels[index].mirror.as_ref())
                .map_or(port, crate::state::SavedTunnel::first_local);
            if let Some(prompt) = &mut self.port_prompt {
                prompt.remote = Some(port);
                prompt.input = local.to_string();
                prompt.prefilled = true;
                prompt.error.clear();
            }
            return;
        };
        match self.create_mirror(host, remote, port) {
            Ok(()) => self.port_prompt = None,
            Err(error) => {
                if let Some(prompt) = &mut self.port_prompt {
                    prompt.error = error.to_string();
                }
            }
        }
    }
    fn key(&mut self, key: KeyEvent) -> Result<bool> {
        if key.kind == KeyEventKind::Release {
            return Ok(true);
        }
        if let Some(handled) = self.shells_key(key.code) {
            return handled;
        }
        if let Some(prompt) = &mut self.port_prompt {
            match key.code {
                KeyCode::Esc => self.port_prompt = None,
                KeyCode::Char(c) if c.is_ascii_digit() => {
                    prompt.type_digits(c.encode_utf8(&mut [0; 4]));
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                    prompt.prefilled = false;
                    prompt.error.clear();
                }
                KeyCode::Enter => self.answer_port(),
                _ => {}
            }
            return Ok(true);
        }
        if self.tab_number_key(key.code) {
            return Ok(true);
        }
        if self.tab_pick.is_some() && self.pick_key(key.code) {
            return Ok(true);
        }
        if self.prefix {
            self.prefix = false;
            // The arrows choose a tab, which Enter opens; with only one,
            // they do nothing.
            if matches!(key.code, KeyCode::Left | KeyCode::Right) {
                if self.sessions.len() > 1 {
                    let from = self.active.unwrap_or(self.selected_session);
                    self.pick(step_tab(
                        from,
                        key.code == KeyCode::Right,
                        self.sessions.len(),
                    ));
                }
                return Ok(true);
            }
            return self.control(key);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(
                key.code,
                KeyCode::Char(' ') | KeyCode::Char('@') | KeyCode::Char('b') | KeyCode::Null
            )
        {
            self.prefix = true;
            self.prefix_byte = if key.code == KeyCode::Char('b') {
                crate::terminal::direct::PREFIX_BYTES[0]
            } else {
                0
            };
            return Ok(true);
        }
        if self.direct_requested && matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            if key.code == KeyCode::Char('q') {
                return Ok(false);
            }
            self.control(KeyCode::Esc.into())?;
        } else if let Some(i) = self.active
            && !self.direct_requested
            && self.sessions[i].process.is_none()
        {
            // A tab that failed to open, shown with its reason: nothing
            // typed reaches it. Esc returns to the dashboard and q quits;
            // the Ctrl+B keys above retry or remove it.
            match key.code {
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Esc => self.control(KeyCode::Esc.into()).map(|_| ())?,
                _ => {}
            }
        } else if let Some(i) = self.active {
            let application = self.sessions[i].parser.screen().application_cursor();
            if let Some(bytes) = encode_key(key, application)
                && let Err(error) = self.sessions[i].write(&bytes)
            {
                self.message = (self.text.ui.ssh_input)(&error.to_string());
            }
        } else {
            match key.code {
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Up | KeyCode::Char('k') => self.step(-1),
                KeyCode::Down | KeyCode::Char('j') => self.step(1),
                KeyCode::Left => {
                    self.focus = match self.focus {
                        Column::Tunnels => Column::Sessions,
                        _ => Column::Servers,
                    }
                }
                KeyCode::Right => {
                    self.focus = match self.focus {
                        Column::Servers => Column::Sessions,
                        _ => Column::Tunnels,
                    }
                }
                KeyCode::Enter => match self.focus {
                    Column::Servers => self.look_up_shells()?,
                    Column::Sessions if !self.sessions.is_empty() => {
                        let i = self.selected_session.min(self.sessions.len() - 1);
                        self.message.clear();
                        self.active = Some(i);
                        self.direct_requested = true;
                    }
                    _ => {}
                },
                KeyCode::Char('n') => self.open()?,
                KeyCode::Tab => self.cycle(1),
                KeyCode::Char('t') => {
                    if let Some(host) = self.hosts.get(self.selected_host) {
                        self.port_prompt = Some(PortPrompt {
                            host: host.clone(),
                            input: String::new(),
                            error: String::new(),
                            remote: None,
                            prefilled: false,
                        });
                    }
                }
                KeyCode::Char('T') => {
                    if !self.tunnels.is_empty() {
                        self.selected_tunnel = (self.selected_tunnel + 1) % self.tunnels.len();
                    }
                }
                // A tunnel is paused or removed only from its own column,
                // where the arrow shows which one.
                KeyCode::Char(' ') if self.focus == Column::Tunnels => {
                    if let Some(tunnel) = self.tunnels.get_mut(self.selected_tunnel) {
                        tunnel.toggle();
                    }
                    self.store
                        .save_tunnels(&crate::tunnel::saved(&self.tunnels))?;
                }
                KeyCode::Delete | KeyCode::Char('x') if self.focus == Column::Tunnels => {
                    if self
                        .tunnels
                        .get(self.selected_tunnel)
                        .is_some_and(|t| t.mirror.is_some())
                    {
                        self.tunnels.remove(self.selected_tunnel);
                        self.selected_tunnel = self
                            .selected_tunnel
                            .min(self.tunnels.len().saturating_sub(1));
                        self.store
                            .save_tunnels(&crate::tunnel::saved(&self.tunnels))?;
                    }
                }
                KeyCode::Char('r') => {
                    for session in &mut self.sessions {
                        session.reconnect();
                    }
                }
                KeyCode::Char('l') => self.set_language(self.text.lang.next()),
                KeyCode::Char('b') => {
                    if self.store.has_backup() {
                        // The backup key opens only with the password.
                        self.lock = Some(lock::Lock::for_backup());
                    } else {
                        self.message = self.text.backup.not_configured.into();
                    }
                }
                KeyCode::Char('h') => {
                    self.hosts = crate::config::discover_hosts(&self.config.ssh_config)?;
                    // An alias may now name another server: uploads must
                    // not go on reaching the old one.
                    crate::remote::mux::forget_all();
                    self.selected_host = self.selected_host.min(self.hosts.len().saturating_sub(1));
                    self.message = self.text.ui.aliases_reloaded.into();
                }
                KeyCode::Char(c) if c.is_ascii_digit() => self.begin_tab_number(c),
                _ => {}
            }
        }
        Ok(true)
    }
    fn draw(&mut self, frame: &mut Frame) {
        match &self.lock {
            Some(lock) => lock.draw(self.text, frame),
            None => dashboard::draw(self, frame),
        }
        if let Some((dropped, since)) = self.discarding {
            let elapsed = since.elapsed();
            if elapsed >= discarding::SHOWN_AFTER {
                discarding::draw(self.text, frame, dropped, elapsed);
            }
        }
    }
    /// Opens the tab a number typed in the attached terminal named. The
    /// Enter some still type after a number belongs to it, not to the
    /// shell of the tab it opened, unless an Enter already confirmed it.
    fn select_by_number(&mut self, index: usize, typed_enter: bool) {
        self.active = Some(index);
        self.direct_requested = true;
        self.late_enter = (!typed_enter).then(|| Instant::now() + LATE_ENTER);
    }
    /// Whether a key sequence was started and not finished: a prefix, a
    /// tab number or the mirror port question. A reserved late Enter is not
    /// one: it goes along to the tab that opens.
    /// Whether a tab that could not open is shown, with its reason.
    fn shows_failed_tab(&self) -> bool {
        !self.direct_requested
            && self.active.is_some_and(|i| {
                let session = &self.sessions[i];
                session.process.is_none() && session.deferred_input.is_none()
            })
    }
    fn input_pending(&self) -> bool {
        self.prefix
            || self.tab_pick.is_some()
            || self.tab_number.is_some()
            || self.port_prompt.is_some()
            || self.lookup.is_some()
            || self.picker.is_some()
    }
    /// Locks the interface. Whatever was half typed is abandoned: a prefix
    /// key or a port being entered must not be waiting behind the lock.
    fn engage_lock(&mut self) {
        self.lock = Some(lock::Lock::default());
        // What was on its way to a tab is dropped by the loop, with the rest
        // of a paste it began.
        self.prefix = false;
        self.tab_pick = None;
        self.port_prompt = None;
        self.tab_number = None;
        self.lookup = None;
        self.picker = None;
    }
    /// Applies the idle deadline. Returns whether the interface was locked
    /// just now, in which case whatever input is at hand must be dropped.
    /// A password prompt left open is an abandoned terminal too: past the
    /// deadline it becomes a lock that cannot be dismissed.
    fn enforce_idle(&mut self) -> bool {
        if !self.idle.expired() {
            return false;
        }
        match &mut self.lock {
            None => {
                self.engage_lock();
                true
            }
            Some(lock) => {
                lock.cancellable = false;
                false
            }
        }
    }
    /// Starts a backup with the local key a password has just yielded, if
    /// one is configured. This is the only moment a backup can be made:
    /// the key that opens its settings is not kept.
    fn back_up(&mut self, local: Key) {
        if !self.store.has_backup() {
            return;
        }
        match Job::new(&self.store, &self.paths, local, Default::default()) {
            Ok(job) => {
                if self.backup.start(move || crate::backup::run(job)) {
                    self.message = self.text.backup.started.into();
                }
            }
            Err(error) => self.message = (self.text.backup.failed)(&error.to_string()),
        }
    }
    /// Routes one terminal event. While locked, everything goes to the lock
    /// view and nothing else sees it. Returns `false` to leave assh.
    fn event(&mut self, event: Event) -> Result<bool> {
        if let Some(lock) = &mut self.lock {
            match event {
                Event::Key(key) => {
                    let store = &self.store;
                    match lock.key(key, || store.vault()) {
                        lock::Pressed::Quit => return Ok(false),
                        lock::Pressed::Cancel => self.lock = None,
                        lock::Pressed::Nothing => {}
                    }
                }
                Event::Paste(mut text) => {
                    lock.paste(&text);
                    // It may hold the password.
                    text.zeroize();
                }
                _ => {}
            }
            return Ok(true);
        }
        match event {
            Event::Key(key) => {
                self.idle.touch();
                return self.key(key);
            }
            Event::Paste(text) => {
                self.idle.touch();
                // While a key sequence is under way the paste is meant for the
                // dashboard: a port when the mirror question is open, as a
                // whole or not at all, and otherwise nothing.
                if self.input_pending() {
                    if let Some(prompt) = &mut self.port_prompt {
                        let port = text.trim();
                        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
                            prompt.type_digits(port);
                        }
                    }
                } else if let Some(i) = self.active {
                    // Marked, as a tab sends one: its lines never run as
                    // typed commands.
                    let mut text = format!("\x1b[200~{text}\x1b[201~");
                    // Taken now, or held by the tab until it connects; a tab
                    // that can take nothing, as with keys, gets none of it.
                    let session = &self.sessions[i];
                    if (session.process.is_some() || session.deferred_input.is_some())
                        && let Err(error) = self.sessions[i].write(text.as_bytes())
                    {
                        self.message = error.to_string();
                    }
                    text.zeroize();
                }
            }
            Event::Mouse(mouse) => {
                self.idle.touch();
                // The wheel moves through the servers, on the dashboard only:
                // never while a tab, a dialog or a key sequence has the keys.
                let code = match mouse.kind {
                    MouseEventKind::ScrollUp => KeyCode::Up,
                    MouseEventKind::ScrollDown => KeyCode::Down,
                    _ => return Ok(true),
                };
                if self.active.is_none()
                    && self.port_prompt.is_none()
                    && !self.prefix
                    && !self.input_pending()
                {
                    return self.key(KeyEvent::new(code, KeyModifiers::NONE));
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

fn color(color: vt100::Color) -> Color {
    match color {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(index) => Color::Indexed(index),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn render_terminal(frame: &mut Frame, area: Rect, screen: &vt100::Screen) {
    for row in 0..area.height {
        for col in 0..area.width {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let mut style = Style::default()
                .fg(color(cell.fgcolor()))
                .bg(color(cell.bgcolor()));
            for (on, modifier) in [
                (cell.bold(), Modifier::BOLD),
                (cell.italic(), Modifier::ITALIC),
                (cell.underline(), Modifier::UNDERLINED),
                (cell.inverse(), Modifier::REVERSED),
            ] {
                if on {
                    style = style.add_modifier(modifier);
                }
            }
            let contents = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            frame.render_widget(
                Span::styled(contents, style),
                Rect::new(
                    area.x + col,
                    area.y + row,
                    if cell.is_wide() {
                        2.min(area.width - col)
                    } else {
                        1
                    },
                    1,
                ),
            );
        }
    }
    let (row, col) = screen.cursor_position();
    if !screen.hide_cursor() && row < area.height && col < area.width {
        frame.set_cursor_position((area.x + col, area.y + row));
    }
}

fn encode_key(key: KeyEvent, application: bool) -> Option<Vec<u8>> {
    let mut bytes = match key.code {
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => {
            let c = c.to_ascii_lowercase();
            if ('@'..='_').contains(&c) || c.is_ascii_lowercase() {
                vec![(c as u8) & 0x1f]
            } else {
                return None;
            }
        }
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => vec![127],
        KeyCode::Esc => vec![27],
        KeyCode::Up => if application { b"\x1bOA" } else { b"\x1b[A" }.to_vec(),
        KeyCode::Down => if application { b"\x1bOB" } else { b"\x1b[B" }.to_vec(),
        KeyCode::Right => if application { b"\x1bOC" } else { b"\x1b[C" }.to_vec(),
        KeyCode::Left => if application { b"\x1bOD" } else { b"\x1b[D" }.to_vec(),
        KeyCode::Home => b"\x1b[H".to_vec(),
        KeyCode::End => b"\x1b[F".to_vec(),
        KeyCode::Insert => b"\x1b[2~".to_vec(),
        KeyCode::Delete => b"\x1b[3~".to_vec(),
        KeyCode::PageUp => b"\x1b[5~".to_vec(),
        KeyCode::PageDown => b"\x1b[6~".to_vec(),
        KeyCode::F(n) => match n {
            1 => b"\x1bOP".to_vec(),
            2 => b"\x1bOQ".to_vec(),
            3 => b"\x1bOR".to_vec(),
            4 => b"\x1bOS".to_vec(),
            5 => b"\x1b[15~".to_vec(),
            6 => b"\x1b[17~".to_vec(),
            7 => b"\x1b[18~".to_vec(),
            8 => b"\x1b[19~".to_vec(),
            9 => b"\x1b[20~".to_vec(),
            10 => b"\x1b[21~".to_vec(),
            11 => b"\x1b[23~".to_vec(),
            12 => b"\x1b[24~".to_vec(),
            _ => return None,
        },
        _ => return None,
    };
    if key.modifiers.contains(KeyModifiers::ALT) {
        bytes.insert(0, 27);
    }
    Some(bytes)
}

/// Mouse reports for the dashboard: buttons and the wheel, in SGR form.
/// Taken, the wheel moves the selection instead of the terminal scrolling
/// its own history past the dashboard. Motion is not asked for.
const MOUSE_ON: &[u8] = b"\x1b[?1000h\x1b[?1006h";
const MOUSE_OFF: &[u8] = b"\x1b[?1006l\x1b[?1000l";

fn mouse(on: bool) -> io::Result<()> {
    use std::io::Write;
    let mut out = io::stdout();
    out.write_all(if on { MOUSE_ON } else { MOUSE_OFF })?;
    out.flush()
}

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = mouse(false);
        let _ = execute!(io::stdout(), event::DisableBracketedPaste);
        ratatui::restore();
    }
}

/// Throws away terminal input that has arrived but was not read yet, at
/// the moment the interface changes hands between a person and the lock.
/// What the terminal sent after a switch, from the rest of the read that
/// made it until the tab switched to opens: kept as it came, in order, for
/// that tab alone.
struct Carried {
    host: String,
    name: String,
    keys: Vec<u8>,
    until: Instant,
    /// Follows `keys` to tell where a paste they begin ends.
    reader: input::Decoder,
    /// Where in `keys` a further shortcut begins, outside a paste: the tab
    /// reads it, and what comes after it, so all of that is kept for the
    /// tab in order.
    shortcut: Option<usize>,
    /// The tabs, by host and name, when `keys` were kept: a shortcut in
    /// them means a tab of this list, and nothing else.
    tabs: Vec<(String, String)>,
}

/// The tabs, by host and name, in their order.
fn tab_ids(sessions: &[Session]) -> Vec<(String, String)> {
    sessions
        .iter()
        .map(|session| (session.saved.host.clone(), session.saved.name.clone()))
        .collect()
}

impl Carried {
    fn new(saved: &SavedSession, mut keys: Vec<u8>, tabs: Vec<(String, String)>) -> Self {
        let mut carried = Self {
            host: saved.host.clone(),
            name: saved.name.clone(),
            keys: Vec::new(),
            until: Instant::now() + CARRIED_FOR,
            reader: input::Decoder::follower(),
            shortcut: None,
            tabs,
        };
        carried.push(&keys);
        keys.zeroize();
        carried
    }

    /// Keeps `bytes` after what is kept, noting where a shortcut's prefix
    /// outside a paste or a sequence first comes.
    fn push(&mut self, bytes: &[u8]) {
        let now = Instant::now();
        let mut rest = bytes;
        while self.shortcut.is_none()
            && let Some(at) = rest
                .iter()
                .position(|byte| crate::terminal::direct::PREFIX_BYTES.contains(byte))
        {
            self.reader.feed(&rest[..at], now);
            if !self.reader.under_way() {
                self.shortcut = Some(self.keys.len() + (bytes.len() - rest.len()) + at);
            }
            self.reader.feed(&rest[at..=at], now);
            rest = &rest[at + 1..];
        }
        self.reader.feed(rest, now);
        self.keys.extend(bytes);
    }

    /// How much of `keys` comes before a shortcut's prefix outside a paste.
    fn plain_len(&self) -> usize {
        self.shortcut.unwrap_or(self.keys.len())
    }

    /// Takes from `bytes` the rest of a paste, or of its opener, that
    /// `keys` end in, up to its end, and says how many bytes it took: what
    /// follows is the dashboard's again. After a shortcut, all of it.
    fn take_paste_rest(&mut self, bytes: &[u8]) -> usize {
        if self.shortcut.is_some() {
            self.push(bytes);
            return bytes.len();
        }
        let taken = self.reader.follow(bytes, Instant::now());
        self.keys.extend(&bytes[..taken]);
        taken
    }

    /// Whether a paste in what is kept outgrew what may be sent, or all of
    /// it outgrew what is kept.
    fn too_large(&mut self) -> bool {
        self.reader.take_too_large() || self.keys.len() > 4 * input::PASTE_LIMIT
    }
}

/// The keys kept for `saved`, if they are its own and still fresh, or else
/// the keys that will reach no tab. They are taken either way: keys kept
/// longer would no longer be meant for it.
fn take_carried(
    carried: &mut Option<Carried>,
    saved: &SavedSession,
    tabs: &[(String, String)],
    now: Instant,
) -> Result<Vec<u8>, Vec<u8>> {
    match carried.take() {
        // A shortcut kept is read against the tabs as they were: once they
        // change, a number may mean another server, so it is dropped.
        Some(carried)
            if carried.host == saved.host
                && carried.name == saved.name
                && now < carried.until
                && (carried.shortcut.is_none() || carried.tabs == tabs) =>
        {
            Ok(carried.keys)
        }
        Some(carried) => Err(carried.keys),
        None => Ok(Vec::new()),
    }
}

/// What a tab that opens reads first: the keys kept for it since a switch,
/// then what the dashboard read after them and has not finished.
fn hand_over(mut keys: Vec<u8>, decoder: &mut input::Decoder) -> Vec<u8> {
    keys.extend(decoder.take_unfinished());
    keys
}

/// Settles what was kept for a tab before `event`, which came after it:
/// it reaches that tab first, as keys typed while it opens do, unless the
/// event leaves the tab (Esc, q) or belongs to the lock. Says whether the
/// event went along with it, and is not the dashboard's.
fn settle_carried(app: &mut App, decoder: &mut input::Decoder, event: &Event) -> bool {
    let Some(carried) = &app.carried_input else {
        return false;
    };
    let leaves = app.lock.is_some()
        || matches!(event, Event::Key(key) if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')));
    // After a shortcut kept for the tab, what was decoded with it is that
    // tab's too: it goes along, in order, as the terminal would send it.
    if app.lock.is_none() && carried.shortcut.is_some() {
        // A tab number, and the Enter it reserves, are the dashboard's.
        if let Event::Key(key) = event
            && app.tab_number_key(key.code)
        {
            return true;
        }
        let Some(carried) = &mut app.carried_input else {
            return true;
        };
        match event {
            Event::Key(key) => {
                if let Some(mut bytes) = carried_key(key) {
                    carried.push(&bytes);
                    bytes.zeroize();
                }
            }
            Event::Paste(text) => {
                let mut bytes = format!("\x1b[200~{text}\x1b[201~").into_bytes();
                carried.push(&bytes);
                bytes.zeroize();
            }
            _ => {}
        }
        return true;
    }
    let target = app.active.filter(|&i| {
        let session = &app.sessions[i];
        session.saved.host == carried.host
            && session.saved.name == carried.name
            && session.process.is_some()
    });
    match target {
        Some(i) if !leaves && !carried.reader.under_way() => {
            if let Some(mut carried) = app.carried_input.take() {
                // A shortcut in them is the tab's to read, and what follows
                // it may be meant for yet another tab: from there on they are
                // dropped rather than sent here.
                let plain = carried.plain_len();
                decoder.drop_unfinished(&carried.keys[plain..], Instant::now());
                if let Err(error) = app.sessions[i].write(&carried.keys[..plain]) {
                    app.message = (app.text.ui.ssh_input)(&error.to_string());
                }
                carried.keys.zeroize();
            }
        }
        _ => drop_carried(app, decoder),
    }
    false
}

/// The bytes the terminal sends for `key`, as a tab reads them: Ctrl+Space
/// and Ctrl+@, the other shortcut prefix, are a NUL.
fn carried_key(key: &KeyEvent) -> Option<Vec<u8>> {
    let nul = key.code == KeyCode::Null
        || (key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char(' ') | KeyCode::Char('@')));
    if nul {
        return Some(vec![0]);
    }
    encode_key(*key, false)
}

/// The notice after leaving a tab for the dashboard: the tab list is the
/// header, so the notice says the tab was kept, and how. An error saving the
/// language or the layout matters more, and stays.
fn left_tab_notice(session: &Session, text: &'static Text, save_failed: bool) -> Option<String> {
    (!save_failed).then(|| session.status.text(text))
}

/// Drops what was kept for a tab that will not get it, and the rest of a
/// paste it began.
/// Shows why tab `i` could not open. Nothing kept for it is kept on:
/// a retry must not get what was typed while it could take nothing.
fn failed_to_open(app: &mut App, decoder: &mut input::Decoder, i: usize, status: SessionStatus) {
    app.sessions[i].fail(&app.config, status);
    app.active = Some(i);
    app.direct_requested = false;
    drop_carried(app, decoder);
    // So is a paste under way: it was its.
    drop_under_way(decoder);
}

/// Drops what was kept for a tab that it will no longer get: once the
/// interface locks, the tab is left, or it waited too long.
fn expire_carried(app: &mut App, decoder: &mut input::Decoder, now: Instant) {
    let Some(carried) = &app.carried_input else {
        return;
    };
    let target = app.active.map(|i| &app.sessions[i].saved);
    if app.lock.is_some()
        || now >= carried.until
        || !target.is_some_and(|saved| saved.host == carried.host && saved.name == carried.name)
    {
        // After a shortcut, what was read with it, decoded or not, was the
        // tab's too: it goes with it.
        if carried.shortcut.is_some() {
            decoder.clear_events();
            drop_under_way(decoder);
        }
        drop_carried(app, decoder);
    }
}

/// Drops the paste or sequence under way, held back or not, the rest of a
/// paste to its end.
fn drop_under_way(decoder: &mut input::Decoder) {
    if decoder.paste_kept() {
        decoder.drop_paste();
    } else {
        let mut rest = decoder.take_unfinished();
        decoder.drop_unfinished(&rest, Instant::now());
        rest.zeroize();
    }
}

fn drop_carried(app: &mut App, decoder: &mut input::Decoder) {
    if let Some(mut carried) = app.carried_input.take() {
        decoder.drop_unfinished(&carried.keys, Instant::now());
        carried.keys.zeroize();
    }
}

/// Keeps `rest`, what came after a switch in the read that made it, for
/// the tab switched to, and with it the rest of a paste it ends in, should
/// the terminal send that before the tab opens.
fn carry_rest(app: &mut App, decoder: &mut input::Decoder, rest: Vec<u8>) {
    drop_carried(app, decoder);
    let Some(index) = app.active else {
        decoder.drop_unfinished(&rest, Instant::now());
        return;
    };
    let tabs = tab_ids(&app.sessions);
    app.carried_input = Some(Carried::new(&app.sessions[index].saved, rest, tabs));
}

/// How long keys typed after a tab number wait for the tab to open.
const CARRIED_FOR: Duration = Duration::from_secs(2);

/// Whether a tab still needs its mark: it waits for its server to confirm
/// that its shell ended, or the server did and the tab waits to be removed
/// from the saved list. Unmarked before that removal is saved, a restart
/// would take the tab for one whose shell is new.
fn needs_ending_mark(session: &Session) -> bool {
    session.confirming_end() || session.ended
}

/// Records which tabs wait for their server to confirm that their shell
/// ended, when that changed since `saved`. A failure only costs the marks
/// across a restart, so it is not reported.
fn sync_ending(app: &App, saved: &mut Vec<(String, String)>) {
    let ending: Vec<_> = app
        .sessions
        .iter()
        .filter(|session| needs_ending_mark(session))
        .map(|session| (session.saved.host.clone(), session.saved.name.clone()))
        .collect();
    if ending == *saved {
        return;
    }
    let marked: Vec<_> = app
        .sessions
        .iter()
        .filter(|session| needs_ending_mark(session))
        .map(|session| &session.saved)
        .collect();
    if tokio::task::block_in_place(|| app.store.set_ending(&marked)).is_ok() {
        *saved = ending;
    }
}

/// Drops every key the dashboard has: decoded, begun, and still in the
/// terminal, however many reads that takes, and the rest of a paste under
/// way up to its end, whenever that comes.
fn discard_input(
    terminal: Option<&crate::terminal::async_io::TerminalFd>,
    decoder: &mut input::Decoder,
    bytes: &mut [u8],
) -> Result<()> {
    decoder.discard();
    if let Some(terminal) = terminal {
        // Dropped read by read, so nothing piles up; a terminal that sends
        // without end is not a person typing, and the rest is read later.
        for _ in 0..DISCARD_READS {
            match terminal.try_read(bytes)? {
                Some(read) if read > 0 => {
                    // What begins in it began at the lock: dropped to its
                    // end. What was under way before was dropped above, and
                    // keeps that.
                    decoder.feed(&bytes[..read], Instant::now());
                    bytes[..read].zeroize();
                    decoder.discard_at_lock();
                }
                _ => break,
            }
        }
    }
    Ok(())
}

/// The most reads one discard drops: 32 MiB.
const DISCARD_READS: usize = 4096;

/// A paste that begins while the dashboard waits for more of a key
/// sequence is the dashboard's: a port for the mirror question, or
/// nothing. If the sequence ends first, as a tab number does when it opens
/// its tab, the paste is dropped instead of reaching that tab.
/// A paste or its opener that arrives while the password is checked is
/// dropped to its end, as is anything else typed then.
fn own_paste(app: &App, decoder: &mut input::Decoder) {
    if app.lock.as_ref().is_some_and(lock::Lock::is_checking) {
        // A lone Escape too, as the opener it may begin: should it not be
        // one, what follows is still read by itself.
        decoder.drop_paste_at_lock();
    } else if app.lock.is_some() {
        decoder.mark_at_lock();
    } else if app.shows_failed_tab() && decoder.paste_begun() {
        // A tab that failed takes nothing, nor, should it come back before
        // its end, a paste begun meanwhile.
        decoder.drop_paste();
    } else if decoder.has_events() {
        // Keys decoded before it come first: they may change whose it is.
    } else if app.input_pending() {
        decoder.keep_paste();
    } else if decoder.paste_kept() {
        decoder.drop_paste();
    }
}

/// The failed tab shown, while input read for it is still being handled:
/// it is not retried until then, as that input was typed while it could
/// take nothing, and must not reach it should it come back meanwhile.
fn retry_held(app: &App, decoder: &input::Decoder) -> Option<usize> {
    (app.shows_failed_tab() && (decoder.has_events() || decoder.under_way()))
        .then_some(app.active)
        .flatten()
}

/// What entering the password gave the interface: the unlocked store, the
/// local key (kept only long enough to start the first backup) and where
/// a backup reads from.
pub struct Unlocked {
    pub store: Store,
    pub local: Key,
    pub paths: Paths,
}

pub async fn run(
    config: Config,
    hosts: Vec<String>,
    mut tunnels: Vec<ManagedTunnel>,
    unlocked: Unlocked,
    restore: bool,
    running: Arc<AtomicBool>,
    initial: Option<SavedSession>,
) -> Result<()> {
    let text = i18n::t();
    // The keys come from the terminal even when the password came through
    // a pipe, and so does what an attached tab reads.
    tokio::task::block_in_place(crate::platform::terminal_on_stdin)
        .context(text.msg.terminal_keys_failed)?;
    let Unlocked {
        store,
        local,
        paths,
    } = unlocked;
    let mut sessions: Vec<Session> = store
        .load()?
        .into_iter()
        .map(|saved| {
            // A clean exit the server had not confirmed when assh last ran
            // is still waiting: a shell it no longer lists is not started
            // anew under the same name.
            let ending = tokio::task::block_in_place(|| store.is_ending(&saved)).unwrap_or(false);
            let mut session = Session::new(saved);
            if ending {
                session.resume_confirming_end();
            }
            session.check_remote = true;
            session.stopped = !restore;
            if !restore {
                session.status = SessionStatus::RestorePaused;
            }
            session
        })
        .collect();
    let mut selected_host = 0;
    let active = if let Some(saved) = initial {
        selected_host = hosts
            .iter()
            .position(|host| host == &saved.host)
            .unwrap_or(0);
        let index = if let Some(index) = sessions.iter().position(|session| {
            session.saved.name == saved.name && session.saved.host == saved.host
        }) {
            index
        } else {
            sessions.push(Session::new(saved));
            sessions.len() - 1
        };
        sessions[index].stopped = true;
        Some(index)
    } else {
        None
    };
    crate::tunnel::sort(&mut tunnels);
    let selected_tunnel = tunnels
        .iter()
        .position(|t| t.mirror.is_some() && t.enabled)
        .or_else(|| tunnels.iter().position(|t| t.mirror.is_some()))
        .unwrap_or(0);
    let auto_lock_seconds = config.auto_lock_seconds;
    // The frame as it was left; reading the file blocks.
    let (hide_header, hide_footer) =
        tokio::task::block_in_place(|| crate::state::saved_hidden(store.dir()));
    let mut app = App {
        config,
        hosts,
        tunnels,
        sessions,
        store,
        selected_host,
        selected_tunnel,
        selected_session: 0,
        focus: Column::Servers,
        active,
        prefix: false,
        prefix_byte: 0,
        tab_pick: None,
        direct_requested: active.is_some(),
        port_prompt: None,
        lookup: None,
        picker: None,
        look_up_shells: true,
        message: String::new(),
        text,
        unsaved_language: None,
        lock: None,
        idle: Idle::new(Duration::from_secs(auto_lock_seconds)),
        paths,
        backup: Background::default(),
        tab_number: None,
        last_used: None,
        watchers: Default::default(),
        late_enter: None,
        unreleased: Default::default(),
        carried_input: None,
        discarding: None,
        chrome: crate::terminal::footer::Chrome {
            header: !hide_header,
            footer: !hide_footer,
        },
    };
    app.save()?;
    app.back_up(local);
    let mut terminal = ratatui::init();
    let _guard = TerminalGuard;
    execute!(io::stdout(), event::EnableBracketedPaste)?;
    mouse(true)?;
    terminal.draw(|frame| app.draw(frame))?;
    let mut events = Some(crate::terminal::async_io::TerminalFd::duplicate(0)?);
    let mut refresh = tokio::time::interval(Duration::from_millis(100));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut saver = LanguageSaver::new(app.store.dir());
    let mut chrome_saver = chrome_saver(app.store.dir());
    // The keys typed in the dashboard, decoded from what the terminal
    // sent; crossterm reads no key here, so no byte is out of view.
    let mut decoder = input::Decoder::default();
    // A new size is drawn at once.
    let mut resized =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    // Zeroed after each read, as the lock's password passes through it.
    let mut bytes = Zeroizing::new(vec![0; 8192]);
    // Set by an attachment that ended in the middle of a paste.
    let paste_state = Arc::new(AtomicU8::new(0));
    // The marks as restored: unchanged, they are not written again.
    let mut ending_saved: Vec<(String, String)> = app
        .sessions
        .iter()
        .filter(|session| needs_ending_mark(session))
        .map(|session| (session.saved.host.clone(), session.saved.name.clone()))
        .collect();
    // The loop runs in a block so that every way out of it, errors included,
    // reaches the code below that waits for pending writes.
    let outcome: Result<()> = async {
        while running.load(Ordering::Relaxed) {
            if let Some(lang) = app.unsaved_language.take() {
                saver.request(lang);
            }
            if let Some(error) = saver.poll().await {
                app.message = (app.text.ui.language_not_saved)(&error.to_string());
            }
            if let Some(error) = chrome_saver.poll().await {
                app.message = (app.text.ui.layout_not_saved)(&error.to_string());
            }
            if app.enforce_idle() {
                discard_input(events.as_ref(), &mut decoder, &mut bytes)?;
            }
            if let Some(lock) = &mut app.lock
                && let Some(local) = lock.poll(app.text)
            {
                app.lock = None;
                app.idle.touch();
                // Keys pressed while the password was being checked belong to
                // nobody: they must not act on the dashboard that reappears.
                discard_input(events.as_ref(), &mut decoder, &mut bytes)?;
                // Every time the password is entered, the backup is brought
                // up to date.
                app.back_up(local);
            }
            if let Some(result) = app.backup.poll()
                && let Some(notice) = crate::backup::finish(&app.store, result)
            {
                app.message = notice;
            }
            expire_carried(&mut app, &mut decoder, Instant::now());
            app.drop_stale_tab_number();
            // What was read since is the dashboard's if a sequence waits,
            // before the number's deadline ends that sequence.
            own_paste(&app, &mut decoder);
            app.expire_tab_number(Instant::now());
            own_paste(&app, &mut decoder);
            app.drop_unused_watchers();
            if let Err(error) = app.poll_lookup() {
                app.message = error.to_string();
            }
            // A locked interface attaches to nothing, and neither does one in
            // the middle of a key sequence, whose rest is meant for it: the
            // request waits.
            // Keys already decoded for the dashboard, or still in the
            // terminal, are read before a tab is entered: the Enter typed
            // after a number is one of them, and none of them may wait in
            // the dashboard until it comes back. A paste being dropped is
            // dropped to its end first, so no part of it reaches the tab.
            let queued = app.direct_requested
                && (decoder.has_events()
                    || decoder.holds_paste()
                    || crate::platform::input_waiting(0));
            let direct_ready = if app.direct_requested
                && app.lock.is_none()
                && !app.input_pending()
                && !queued
            {
                if let Some(i) = app.active {
                    match app.sessions[i].prepare(&app.config) {
                        Ok(ready) => {
                            if app.sessions[i].ended {
                                app.leave_tab();
                                app.direct_requested = false;
                            }
                            ready
                        }
                        Err(error) => {
                            failed_to_open(&mut app, &mut decoder, i, SessionStatus::CheckFailed(error.to_string()));
                            app.message = error.to_string();
                            false
                        }
                    }
                } else {
                    app.direct_requested = false;
                    false
                }
            } else {
                false
            };
            if direct_ready {
                app.direct_requested = false;
                if let Some(i) = app.active {
                    let saved = app.sessions[i].saved.clone();
                    // Only the tab they were typed for, and only on the way to
                    // it: keys kept longer would no longer be meant for it.
                    // A paste they began and will not deliver is dropped to
                    // its end before any tab opens.
                    let tabs = tab_ids(&app.sessions);
                    let shortcut = app
                        .carried_input
                        .as_ref()
                        .is_some_and(|carried| carried.shortcut.is_some());
                    let keys = match take_carried(&mut app.carried_input, &saved, &tabs, Instant::now())
                    {
                        Ok(keys) => keys,
                        Err(mut keys) => {
                            // What came after a shortcut was meant for where
                            // it led: it goes with it.
                            if shortcut {
                                keys.extend(decoder.take_unfinished());
                            }
                            decoder.drop_unfinished(&keys, Instant::now());
                            keys.zeroize();
                            if decoder.holds_paste() {
                                app.direct_requested = true;
                                continue;
                            }
                            Vec::new()
                        }
                    };
                    // What has begun in the dashboard goes on in the tab,
                    // then what came after a switch to it, and is shared as
                    // begun until the tab has read it. Worked out while the
                    // terminal still marks pastes, however long that takes.
                    let carried = hand_over(keys, &mut decoder);
                    paste_state.store(input::handoff_state(&carried), Ordering::Relaxed);
                    mouse(false)?;
                    execute!(io::stdout(), event::DisableBracketedPaste)?;
                    events.take();
                    ratatui::restore();
                    if let Some(index) = app.hosts.iter().position(|host| host == &saved.host) {
                        app.selected_host = index;
                    }
                    let titles = app
                        .sessions
                        .iter()
                        .map(|session| session.saved.display_title().to_string())
                        .collect();
                    let chosen = Arc::new(std::sync::Mutex::new(app.chrome));
                    let config = &app.config;
                    let gauges = Some(
                        app.watchers
                            .entry(saved.host.clone())
                            .or_insert_with(|| {
                                crate::remote::metrics::Watcher::start(config, &saved.host)
                            })
                            .slot(),
                    );
                    let mut metadata = app
                        .sessions
                        .iter()
                        .map(|s| s.saved.clone())
                        .collect::<Vec<_>>();
                    let (before, rest) = app.sessions.split_at_mut(i);
                    let (session, after) = rest.split_first_mut().unwrap();
                    let (stop, mut stopped) = tokio::sync::oneshot::channel();
                    let tunnels = &mut app.tunnels;
                    let config = &app.config;
                    let store = &app.store;
                    let text = app.text;
                    let idle = &mut app.idle;
                    let mut save_error = None;
                    let mut chrome_error = None;
                    let supervisor = async {
                        let mut timer = tokio::time::interval(Duration::from_millis(100));
                        loop {
                            tokio::select! {
                                _ = &mut stopped => break,
                                _ = timer.tick() => {
                                    // A choice queued behind a slow write must not
                                    // wait for the user to leave the terminal.
                                    if let Some(error) = saver.poll().await {
                                        save_error = Some(error);
                                    }
                                    if let Some(error) = chrome_saver.poll().await {
                                        chrome_error = Some(error);
                                    }
                                    crate::tunnel::tick_all(config, tunnels, store)?;
                                    for session in before.iter_mut().chain(after.iter_mut()) {
                                        session.tick(config).await;
                                        tokio::task::yield_now().await;
                                    }
                                },
                            }
                        }
                        Ok::<_, anyhow::Error>(())
                    };
                    let direct = async {
                        let result = crate::terminal::direct::run(
                            config,
                            session,
                            &running,
                            crate::terminal::direct::Tabs {
                                current: i,
                                titles,
                                gauges,
                                chrome: chosen.clone(),
                                late_enter: app
                                    .late_enter
                                    .take()
                                    .filter(|until| Instant::now() < *until),
                                unreleased: app.unreleased.clone(),
                                input: carried,
                                paste_state: paste_state.clone(),
                            },
                            text,
                            idle,
                            |title| {
                                let previous = metadata[i].clone();
                                metadata[i].set_title(title)?;
                                if let Err(error) = store.save(&metadata) {
                                    metadata[i] = previous;
                                    return Err(error);
                                }
                                Ok(metadata[i].display_title().to_string())
                            },
                        )
                        .await;
                        let _ = stop.send(());
                        result
                    };
                    let result = tokio::try_join!(supervisor, direct).map(|(_, result)| result);
                    // A frame chosen in the attachment is kept and saved, whatever
                    // ended it.
                    let chosen = *chosen.lock().unwrap_or_else(|poison| poison.into_inner());
                    if chosen != app.chrome {
                        app.chrome = chosen;
                        chrome_saver.request(chosen);
                    }
                    // A tab left with its transport open, after output arrived
                    // over it, was usable: it is the one `connect --last` opens.
                    // One that failed, ended, or was still connecting is not.
                    if matches!(
                        &result,
                        Ok(exit) if !matches!(
                            exit,
                            crate::terminal::direct::Exit::SessionEnded
                                | crate::terminal::direct::Exit::Failed(..)
                        )
                    ) && app.sessions[i].process.is_some()
                        && app.sessions[i].attached
                    {
                        app.last_used = Some(app.sessions[i].saved.clone());
                    }
                    // Ending, perhaps because the terminal is gone: save it now,
                    // before anything below touches the terminal and fails. A
                    // failure here is reported by the same write at the end.
                    if !running.load(Ordering::Relaxed)
                        && let Some(last) = &app.last_used
                    {
                        let store = &app.store;
                        let _ = tokio::task::block_in_place(|| store.set_last(last));
                    }
                    let save_failed = save_error.is_some() || chrome_error.is_some();
                    if let Some(error) = save_error {
                        app.message = (app.text.ui.language_not_saved)(&error.to_string());
                    }
                    if let Some(error) = chrome_error {
                        app.message = (app.text.ui.layout_not_saved)(&error.to_string());
                    }
                    // A shell that ended cleanly waits for its server to confirm
                    // it, and so may tabs that ended in the background: marked
                    // before anything below touches the terminal and fails.
                    if matches!(result, Ok(crate::terminal::direct::Exit::SessionEnded)) {
                        app.sessions[i].confirm_end(&app.config);
                    }
                    sync_ending(&app, &mut ending_saved);
                    // What the tab was reading began before any lock: it is
                    // given up once it stops.
                    match paste_state.load(Ordering::Relaxed) {
                        0 => {}
                        state @ 1..10 => {
                            decoder.drop_paste_under_way(usize::from(state - 1), false)
                        }
                        state => decoder.drop_opener_under_way(
                            usize::from(state - 10),
                            false,
                            Instant::now(),
                        ),
                    }
                    terminal = ratatui::init();
                    events = Some(crate::terminal::async_io::TerminalFd::duplicate(0)?);
                    execute!(io::stdout(), event::EnableBracketedPaste)?;
                    mouse(true)?;
                    match result {
                        Ok(crate::terminal::direct::Exit::SessionEnded) => {
                            // Removed once the server confirms the shell ended.
                            app.leave_tab();
                        }
                        Ok(crate::terminal::direct::Exit::Failed(code, diagnostic)) => {
                            crate::remote::bootstrap::invalidate(
                                &app.config,
                                &app.sessions[i].saved.host,
                            );
                            failed_to_open(&mut app, &mut decoder,
                                i,
                                SessionStatus::ResumeFailed {
                                    code: Some(code),
                                    detail: diagnostic.trim().to_string(),
                                },
                            );
                            app.message =
                                (app.text.ui.resume_failed_tab)(i, code, diagnostic.trim());
                        }
                        Ok(crate::terminal::direct::Exit::Locked) => {
                            // The tab stays selected and is attached again once
                            // the password has been entered.
                            app.engage_lock();
                            app.direct_requested = true;
                            discard_input(events.as_ref(), &mut decoder, &mut bytes)?;
                        }
                        Ok(crate::terminal::direct::Exit::Quit) => {
                            running.store(false, Ordering::Relaxed)
                        }
                        Ok(crate::terminal::direct::Exit::Relayout) => {
                            // The same tab, attached again with the new frame.
                            app.active = Some(i);
                            app.direct_requested = true;
                        }
                        Ok(crate::terminal::direct::Exit::Next { rest }) => {
                            app.cycle(1);
                            carry_rest(&mut app, &mut decoder, rest);
                        }
                        Ok(crate::terminal::direct::Exit::Previous { rest }) => {
                            app.cycle(-1);
                            carry_rest(&mut app, &mut decoder, rest);
                        }
                        Ok(crate::terminal::direct::Exit::Tunnel) => {
                            app.leave_tab();
                            app.port_prompt = Some(PortPrompt {
                                host: app.sessions[i].saved.host.clone(),
                                input: String::new(),
                                error: String::new(),
                                remote: None,
                                prefilled: false,
                            });
                        }
                        Ok(crate::terminal::direct::Exit::Select {
                            tab: index,
                            typed_enter,
                            rest,
                        }) if index < app.sessions.len() => {
                            app.select_by_number(index, typed_enter);
                            carry_rest(&mut app, &mut decoder, rest);
                        }
                        Ok(_) => {
                            app.leave_tab();
                            if let Some(notice) = left_tab_notice(&app.sessions[i], app.text, save_failed) {
                                app.message = notice;
                            }
                        }
                        Err(error) => {
                            failed_to_open(&mut app, &mut decoder,
                                i,
                                SessionStatus::ResumeFailed {
                                    code: None,
                                    detail: error.to_string(),
                                },
                            );
                            app.message = error.to_string();
                        }
                    }
                }
            }
            crate::tunnel::tick_all(&app.config, &mut app.tunnels, &app.store)?;
            let held = retry_held(&app, &decoder);
            for (i, session) in app.sessions.iter_mut().enumerate() {
                if Some(i) != held {
                    session.tick(&app.config).await;
                }
            }
            // A tab left selected after it failed to open opens once a retry
            // reconnects it, so what is typed goes where the screen says; not in
            // the middle of a key sequence, whose rest is meant for the dashboard.
            if let Some(i) = app.active
                && !app.direct_requested
                && !app.input_pending()
                && app.sessions[i].process.is_some()
            {
                app.direct_requested = true;
            }
            app.prune_finished_sessions()?;
            sync_ending(&app, &mut ending_saved);
            if app.direct_requested && direct_ready {
                continue;
            }
            app.discarding = decoder.discarding();
            terminal.draw(|frame| app.draw(frame))?;
            let event = match decoder.next() {
                Some(event) => Some(event),
                None => {
                    let escape = decoder.escape_deadline();
                    tokio::select! {
                        read = events.as_ref().unwrap().read(&mut bytes) => {
                            let read = read?;
                            if read == 0 {
                                // The terminal is gone.
                                break;
                            }
                            // The rest of a paste on its way to a tab is that
                            // tab's, in the order it came.
                            let taken = match app.carried_input.as_mut() {
                                Some(carried) => {
                                    // Begun with the shortcut, it is the tab's
                                    // with what follows.
                                    if carried.shortcut.is_some() {
                                        carried.keys.extend(decoder.take_unfinished());
                                    }
                                    // One the dashboard holds back is its own
                                    // to read to its end.
                                    if decoder.holds_paste() {
                                        0
                                    } else {
                                        carried.take_paste_rest(&bytes[..read])
                                    }
                                }
                                None => 0,
                            };
                            // A paste too large to send is dropped to its end
                            // here, as a tab would.
                            if app.carried_input.as_mut().is_some_and(Carried::too_large) {
                                drop_carried(&mut app, &mut decoder);
                                app.message = app.text.term.paste_too_large.into();
                            }
                            decoder.feed(&bytes[taken..read], Instant::now());
                            if decoder.take_too_large() {
                                app.message = app.text.term.paste_too_large.into();
                            }
                            own_paste(&app, &mut decoder);
                            let event = decoder.next();
                            bytes[..read].zeroize();
                            event
                        },
                        _ = async { if let Some(at) = escape { tokio::time::sleep_until(at.into()).await } else { std::future::pending::<()>().await } } => {
                            decoder.expire(Instant::now());
                            decoder.next()
                        },
                        _ = crate::terminal::async_io::CHANGED.notified() => None,
                        _ = resized.recv() => None,
                        _ = refresh.tick() => None,
                    }
                }
            };
            if let Some(event) = event {
                // The wait above may have outlasted the deadline. Input that
                // arrives after it is not the owner's: it is dropped, and it
                // neither postpones the lock nor dismisses a prompt; what was
                // kept for a tab is dropped with it.
                if app.enforce_idle() {
                    drop_carried(&mut app, &mut decoder);
                    discard_input(events.as_ref(), &mut decoder, &mut bytes)?;
                } else {
                    if !settle_carried(&mut app, &mut decoder, &event) && !app.event(event)? {
                        break;
                    }
                }
                own_paste(&app, &mut decoder);
            }
        }
        Ok(())
    }
    .await;
    // Also when the loop ended in an error.
    sync_ending(&app, &mut ending_saved);
    // Finish writing preferences while this process still holds the lock: a
    // write left behind could land after another instance had saved its own.
    if let Some(lang) = app.unsaved_language.take() {
        saver.request(lang);
    }
    let unsaved = saver.finish().await;
    let chrome_unsaved = chrome_saver.finish().await;
    // Saved before anything else can fail, so a run that ends in an error
    // still remembers its last tab. Sealing and syncing the vault blocks, so
    // it runs where blocking is allowed.
    let last_saved = tokio::task::block_in_place(|| {
        app.last_used
            .as_ref()
            .map_or(Ok(()), |last| app.store.set_last(last))
    });
    outcome?;
    app.save()?;
    app.store
        .save_tunnels(&crate::tunnel::saved(&app.tunnels))?;
    if let Some(error) = unsaved {
        anyhow::bail!((app.text.ui.language_not_saved)(&error.to_string()));
    }
    if let Some(error) = chrome_unsaved {
        anyhow::bail!((app.text.ui.layout_not_saved)(&error.to_string()));
    }
    last_saved.map_err(|error| anyhow::anyhow!((app.text.ui.last_not_saved)(&error.to_string())))
}

/// Paths for tests that never run a backup.
#[cfg(test)]
pub(crate) fn test_paths(dir: &Path) -> Paths {
    Paths {
        home: dir.to_path_buf(),
        state_dir: dir.to_path_buf(),
        config: dir.join("config.toml"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn leaving_a_tab_says_it_was_kept_unless_a_save_failed() {
        let mut session = Session::new(SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        });
        session.status = SessionStatus::SavedConnected;
        for lang in Lang::ALL {
            let text = lang.text();
            assert_eq!(
                left_tab_notice(&session, text, false),
                Some(text.status.saved_connected.to_string())
            );
            // The language or layout error already in the notice stays.
            assert_eq!(left_tab_notice(&session, text, true), None);
        }
    }
    use super::*;

    #[test]
    fn what_follows_a_switch_reaches_its_tab_in_order() {
        let saved = SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        };
        // A whole paste came with the switch; the next read starts another.
        let carried = Carried::new(&saved, b"\x1b[200~one\x1b[201~".to_vec(), vec![]);
        let mut decoder = input::Decoder::default();
        decoder.feed(b"\x1b[200~tw", Instant::now());
        assert_eq!(
            hand_over(carried.keys.clone(), &mut decoder),
            b"\x1b[200~one\x1b[201~\x1b[200~tw"
        );
        // Only the rest of a paste is the tab's; what follows its end is not.
        let mut carried = Carried::new(&saved, b"ls\x1b[200~par".to_vec(), vec![]);
        assert_eq!(carried.take_paste_rest(b"tial\x1b[201~q"), 10);
        assert_eq!(carried.keys, b"ls\x1b[200~partial\x1b[201~");
        assert_eq!(carried.take_paste_rest(b"q"), 0);
        // Up to a shortcut outside a paste: a Ctrl+B pasted is text.
        let mut carried = Carried::new(
            &saved,
            b"ls\x1b[200~\x02\x1b[201~\r\x021secret".to_vec(),
            vec![],
        );
        assert_eq!(carried.plain_len(), 16);
        // Everything after that shortcut is the tab's to read, in order.
        assert_eq!(carried.take_paste_rest(b"more"), 4);
        // Read against the tabs as they were, or not at all.
        let tabs = vec![
            ("dev".to_string(), "assh-1".to_string()),
            ("dev".into(), "assh-2".into()),
        ];
        let keep = || Some(Carried::new(&saved, b"\x021secret".to_vec(), tabs.clone()));
        let now = Instant::now();
        assert!(take_carried(&mut keep(), &saved, &tabs, now).is_ok());
        assert!(take_carried(&mut keep(), &saved, &tabs[..1], now).is_err());
    }

    /// After the prefix the arrows choose a tab without opening it, Enter
    /// opens it and Esc gives up; with one tab they do nothing.
    #[test]
    fn the_arrows_after_the_prefix_choose_a_tab_that_enter_opens() {
        let dir = tempfile::tempdir().unwrap();
        let press = |app: &mut App, code: KeyCode| {
            assert!(
                app.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
                    .unwrap()
            );
        };
        let prefix = |app: &mut App| {
            let ctrl_b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
            assert!(app.event(Event::Key(ctrl_b)).unwrap());
        };
        let mut app = dashboard_with_tabs(dir.path(), 3);
        prefix(&mut app);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.picked(), Some(2));
        assert_eq!(app.active, None, "nothing opens before Enter");
        press(&mut app, KeyCode::Right);
        assert_eq!(app.picked(), Some(0), "round the ends");
        press(&mut app, KeyCode::Left);
        assert_eq!(app.picked(), Some(2));
        press(&mut app, KeyCode::Enter);
        assert_eq!((app.active, app.direct_requested), (Some(2), true));
        assert!(app.tab_pick.is_none());

        // Esc gives up and opens nothing.
        drop(app);
        let mut app = dashboard_with_tabs(dir.path(), 3);
        prefix(&mut app);
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Esc);
        assert!(app.tab_pick.is_none());
        assert_eq!(app.active, None);

        // A tab that went away meanwhile: Enter opens nothing.
        drop(app);
        let mut app = dashboard_with_tabs(dir.path(), 3);
        prefix(&mut app);
        press(&mut app, KeyCode::Right);
        let picked = app.picked().unwrap();
        app.sessions.remove(picked);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.active, None);

        // One tab: the arrows do nothing.
        drop(app);
        let mut app = dashboard_with_tabs(dir.path(), 1);
        prefix(&mut app);
        press(&mut app, KeyCode::Right);
        assert!(app.tab_pick.is_none() && !app.prefix);
        assert_eq!(app.active, None);
    }

    #[test]
    fn a_tab_shortcut_typed_while_that_tab_opens_is_kept_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        app.control(KeyCode::Char(',').into()).unwrap();
        let carried = app.carried_input.as_mut().unwrap();
        assert_eq!(carried.keys, b"\x02,");
        // What follows is the tab's too, for its prompt, also when it was
        // decoded in the same read.
        assert_eq!(carried.take_paste_rest(b"name\r"), 5);
        let mut decoder = input::Decoder::default();
        let key = Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(settle_carried(&mut app, &mut decoder, &key));
        assert_eq!(app.carried_input.as_ref().unwrap().keys, b"\x02,name\rx");
    }

    #[test]
    fn a_tab_that_fails_to_open_keeps_nothing_for_a_retry() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        let saved = app.sessions[1].saved.clone();
        let tabs = tab_ids(&app.sessions);
        app.carried_input = Some(Carried::new(&saved, b"\x1b[200~secret".to_vec(), tabs));
        let mut decoder = input::Decoder::default();
        failed_to_open(
            &mut app,
            &mut decoder,
            1,
            SessionStatus::CheckFailed("down".into()),
        );
        assert!(app.carried_input.is_none());
        // The rest of the paste it began is dropped too.
        let w = Some(Event::Key(KeyEvent::new(
            KeyCode::Char('w'),
            KeyModifiers::NONE,
        )));
        decoder.feed(b"rest\x1b[201~w", Instant::now());
        assert_eq!(decoder.next(), w);
        // As is a paste under way, held back for it or not.
        for held in [true, false] {
            let mut decoder = input::Decoder::default();
            decoder.feed(b"\x1b[200~under way", Instant::now());
            if held {
                decoder.keep_paste();
            }
            failed_to_open(
                &mut app,
                &mut decoder,
                1,
                SessionStatus::CheckFailed("down".into()),
            );
            assert!(decoder.take_unfinished().is_empty());
            decoder.feed(b"rest\x1b[201~w", Instant::now());
            assert_eq!(decoder.next(), w);
        }
    }

    #[test]
    fn a_shortcut_kept_for_an_opening_tab_keeps_its_prefix_and_modifiers() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        let space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL);
        let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
        assert!(app.key(space).unwrap());
        assert!(app.key(ctrl_p).unwrap());
        assert_eq!(app.carried_input.as_ref().unwrap().keys, b"\x00\x10");
        let ctrl_b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
        let alt_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT);
        assert!(app.key(ctrl_b).unwrap());
        assert!(app.key(alt_p).unwrap());
        assert_eq!(app.carried_input.as_ref().unwrap().keys, b"\x02\x1bp");
    }

    #[test]
    fn a_modified_shortcut_for_an_opening_tab_runs_nothing_here() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        let ctrl_b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
        for (code, sent) in [('x', 0x18), ('q', 0x11)] {
            assert!(app.key(ctrl_b).unwrap());
            let key = KeyEvent::new(KeyCode::Char(code), KeyModifiers::CONTROL);
            assert!(app.key(key).unwrap(), "it does not quit");
            assert_eq!(app.sessions.len(), 2, "it removes no tab");
            assert_eq!(app.carried_input.as_ref().unwrap().keys, [0x02, sent]);
        }
    }

    #[test]
    fn a_shortcut_that_waited_too_long_takes_what_came_with_it_along() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        let mut decoder = input::Decoder::default();
        decoder.feed(b"\x02,name\r\x1b[200~half", Instant::now());
        for _ in 0..2 {
            let event = decoder.next().unwrap();
            assert!(!settle_carried(&mut app, &mut decoder, &event));
            app.event(event).unwrap();
        }
        assert!(app.carried_input.as_ref().unwrap().shortcut.is_some());
        expire_carried(&mut app, &mut decoder, Instant::now() + CARRIED_FOR);
        assert!(app.carried_input.is_none());
        assert_eq!(decoder.next(), None, "the name and Enter went with it");
        decoder.feed(b"f\r\x1b[201~w", Instant::now());
        assert_eq!(
            decoder.next(),
            Some(Event::Key(KeyEvent::new(
                KeyCode::Char('w'),
                KeyModifiers::NONE
            )))
        );
    }

    #[tokio::test]
    async fn an_escape_typed_at_the_lock_is_its_whenever_the_lock_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 1);
        let now = Instant::now();
        let a = Some(Event::Key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
        )));
        // While the password is checked: a key after it is read by itself.
        app.lock = Some(lock::checking());
        let mut decoder = input::Decoder::default();
        decoder.feed(b"\x1b", now);
        own_paste(&app, &mut decoder);
        assert_eq!(decoder.escape_deadline(), Some(now + input::PASTE_STALL));
        decoder.feed(b"a", now);
        assert_eq!(decoder.next(), a);
        // The opener it begins is the lock's, its paste dropped to its end
        // however late, whether the lock ends while it is checked or the
        // drain at unlock finds it still waiting.
        for checking in [true, false] {
            app.lock = Some(if checking {
                lock::checking()
            } else {
                lock::Lock::default()
            });
            let mut decoder = input::Decoder::default();
            decoder.feed(b"\x1b", now);
            own_paste(&app, &mut decoder);
            app.lock = None;
            if !checking {
                decoder.discard();
            }
            decoder.feed(b"[200~", now + input::PASTE_STALL / 2);
            decoder.expire(now + input::PASTE_STALL * 4);
            decoder.feed(b"secret\x1b[201~a", now + input::PASTE_STALL * 4);
            assert_eq!(decoder.next(), a, "checking: {checking}");
        }
    }

    #[test]
    fn a_paste_begun_on_a_failed_tab_never_reaches_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        let mut decoder = input::Decoder::default();
        decoder.feed(b"\x1b[200~echo hi", Instant::now());
        own_paste(&app, &mut decoder);
        // It comes back before the paste ends: the rest is dropped.
        app.sessions[1].deferred_input = Some(vec![]);
        own_paste(&app, &mut decoder);
        assert!(decoder.take_unfinished().is_empty());
        let key = |c| Some(Event::Key(KeyEvent::new(c, KeyModifiers::NONE)));
        decoder.feed(b" /\x1b[201~w", Instant::now());
        assert_eq!(decoder.next(), key(KeyCode::Char('w')));
        // So is one read after keys that are not taken yet.
        app.sessions[1].deferred_input = None;
        decoder.feed(b"ab\x1b[200~rm", Instant::now());
        own_paste(&app, &mut decoder);
        app.sessions[1].deferred_input = Some(vec![]);
        assert_eq!(decoder.next(), key(KeyCode::Char('a')));
        assert_eq!(decoder.next(), key(KeyCode::Char('b')));
        assert!(decoder.take_unfinished().is_empty());
        // While what was read for it is handled, it is not retried.
        app.sessions[1].deferred_input = None;
        let mut decoder = input::Decoder::default();
        decoder.feed(b"ab\x1b[200~echo hi\x1b[201~", Instant::now());
        assert_eq!(retry_held(&app, &decoder), Some(1));
        while decoder.next().is_some() {}
        assert_eq!(retry_held(&app, &decoder), None);
        // A lone Escape is still the key that goes back.
        app.sessions[1].deferred_input = None;
        let mut decoder = input::Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b", now);
        own_paste(&app, &mut decoder);
        decoder.expire(now + input::ESCAPE_WAIT);
        assert_eq!(decoder.next(), key(KeyCode::Esc));
    }

    #[test]
    fn a_tab_that_takes_nothing_yet_gets_no_paste() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.event(Event::Paste("ls\nrm".into())).unwrap();
        assert!(app.carried_input.is_none());
        assert!(app.sessions[1].deferred_input.is_none());
    }

    #[test]
    fn what_a_kept_shortcut_gets_keeps_its_shortcuts_and_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        app.control(KeyCode::Char(',').into()).unwrap();
        let mut decoder = input::Decoder::default();
        // Ctrl+Space goes along as the NUL it is.
        let space = Event::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
        assert!(settle_carried(&mut app, &mut decoder, &space));
        assert!(app.carried_input.as_ref().unwrap().keys.ends_with(b"\x00"));
        // A shortcut that comes later is noted, and read against the tabs
        // as they are now.
        let saved = app.sessions[1].saved.clone();
        let tabs = tab_ids(&app.sessions);
        let mut carried = Carried::new(&saved, b"ls".to_vec(), tabs.clone());
        assert_eq!(carried.shortcut, None);
        carried.push(b"\x001");
        assert_eq!(carried.shortcut, Some(2));
        let mut kept = Some(carried);
        assert!(take_carried(&mut kept, &saved, &tabs[..1], Instant::now()).is_err());
        // The Enter a number reserves is the number's, not the tab's.
        app.late_enter = Some(Instant::now() + LATE_ENTER);
        let enter = Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(settle_carried(&mut app, &mut decoder, &enter));
        assert!(!app.carried_input.as_ref().unwrap().keys.contains(&b'\r'));
        // A paste kept counts by itself against the limit.
        let mut whole = b"\x1b[200~".to_vec();
        whole.extend(vec![b'a'; input::PASTE_LIMIT]);
        whole.extend(b"\x1b[201~");
        let mut carried = Carried::new(&saved, whole.clone(), vec![]);
        carried.push(&whole);
        assert!(!carried.too_large());
        whole.insert(6, b'a');
        carried.push(&whole);
        assert!(carried.too_large());
    }

    #[test]
    fn keys_after_a_number_reach_only_their_tab_and_only_soon() {
        let tab = |host: &str, name: &str| SavedSession {
            host: host.into(),
            name: name.into(),
            title: None,
        };
        let now = Instant::now();
        let kept = || {
            Some(Carried {
                host: "dev".into(),
                name: "assh-1".into(),
                keys: b"ls\r".to_vec(),
                until: now + CARRIED_FOR,
                reader: input::Decoder::follower(),
                shortcut: None,
                tabs: vec![],
            })
        };
        let mut carried = kept();
        assert_eq!(
            take_carried(&mut carried, &tab("dev", "assh-1"), &[], now),
            Ok(b"ls\r".to_vec())
        );
        assert!(carried.is_none());
        // Another tab, on another host or of the same name elsewhere, gets
        // nothing, and the keys are gone for their own tab as well.
        for other in [tab("dev", "assh-2"), tab("prod", "assh-1")] {
            let mut carried = kept();
            assert_eq!(
                take_carried(&mut carried, &other, &[], now),
                Err(b"ls\r".to_vec())
            );
            assert!(carried.is_none());
        }
        // Too late for the tab they were typed for.
        let mut carried = kept();
        let late = now + CARRIED_FOR + Duration::from_millis(1);
        assert_eq!(
            take_carried(&mut carried, &tab("dev", "assh-1"), &[], late),
            Err(b"ls\r".to_vec())
        );
    }

    #[test]
    fn a_tab_keeps_its_ending_mark_until_it_is_removed() {
        let mut session = Session::new(SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        });
        assert!(!needs_ending_mark(&session));
        session.resume_confirming_end();
        assert!(needs_ending_mark(&session));
        // Confirmed, which ends the wait, but not yet removed from the
        // saved list.
        let mut confirmed = Session::new(session.saved.clone());
        confirmed.ended = true;
        assert!(!confirmed.confirming_end() && needs_ending_mark(&confirmed));
    }

    #[test]
    fn an_ended_tab_stays_while_its_removal_cannot_be_saved() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.save().unwrap();
        app.sessions[0].ended = true;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let failed = app.prune_finished_sessions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(failed.is_err());
        assert_eq!(app.sessions.len(), 2);
        assert!(needs_ending_mark(&app.sessions[0]));
        app.prune_finished_sessions().unwrap();
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.store.load().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn language_is_saved_in_the_background_and_failures_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let _store = Store::open_unlocked(dir.path());
        let mut saver = LanguageSaver::new(dir.path());
        // Rapid changes: only the latest choice has to reach the disk.
        saver.request(Lang::PtBr);
        saver.request(Lang::En);
        saver.request(Lang::PtBr);
        assert!(saver.poll().await.is_none());
        assert!(saver.pending.is_none() && saver.running.is_some());
        // A choice made while a write is running waits its turn.
        saver.request(Lang::En);
        assert!(saver.finish().await.is_none());
        assert_eq!(crate::state::saved_language(dir.path()), Some(Lang::En));

        // A failed write is reported once and the saver keeps working.
        let mut broken = LanguageSaver::new(&dir.path().join("missing"));
        broken.request(Lang::PtBr);
        assert!(broken.finish().await.is_some());
        assert!(broken.poll().await.is_none());
        broken.request(Lang::En);
        assert!(broken.finish().await.is_some());
    }

    #[tokio::test]
    async fn a_choice_queued_behind_a_slow_write_only_needs_polling() {
        use std::sync::{Mutex, mpsc};
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let written = Arc::new(Mutex::new(vec![]));
        let log = written.clone();
        let mut saver = LanguageSaver::new(Path::new("/unused"));
        // The first write stalls until released, like a slow disk. Every
        // wait here has a deadline, so a regression fails instead of hanging.
        let patience = Duration::from_secs(10);
        saver.write = Arc::new(move |_, lang| {
            if lang == Lang::PtBr {
                let _ = gate.lock().unwrap().recv_timeout(patience);
            }
            log.lock().unwrap().push(lang);
            Ok(())
        });
        let prompt = Duration::from_secs(2);
        saver.request(Lang::PtBr);
        let started = tokio::time::timeout(prompt, saver.poll()).await;
        assert!(started.expect("poll waited for the write").is_none());
        saver.request(Lang::En);
        // Polling during the stall neither blocks nor drops the queued choice.
        for _ in 0..3 {
            let polled = tokio::time::timeout(prompt, saver.poll()).await;
            assert!(polled.expect("poll waited for the write").is_none());
        }
        assert!(written.lock().unwrap().is_empty());
        assert_eq!(saver.pending, Some(Lang::En));
        release.send(()).unwrap();
        // Polling alone, as the supervisor does while a terminal is attached,
        // completes both writes in order.
        let deadline = Instant::now() + Duration::from_secs(5);
        while written.lock().unwrap().len() < 2 {
            assert!(Instant::now() < deadline);
            assert!(saver.poll().await.is_none());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(*written.lock().unwrap(), [Lang::PtBr, Lang::En]);
    }

    #[test]
    fn a_paste_during_a_key_sequence_never_reaches_a_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        let written = |app: &App| app.sessions[0].deferred_input.clone().unwrap_or_default();
        // After the prefix the paste is dropped.
        app.prefix = true;
        app.event(Event::Paste("echo hi ~\n".into())).unwrap();
        assert!(written(&app).is_empty());
        app.prefix = false;
        // The mirror question takes a port, whole, and nothing else.
        app.port_prompt = Some(PortPrompt {
            host: "dev".into(),
            input: "8".into(),
            error: String::new(),
            remote: None,
            prefilled: false,
        });
        for refused in ["5173a", "127.0.0.1:80", "123456", ""] {
            app.event(Event::Paste(refused.into())).unwrap();
        }
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "8");
        app.event(Event::Paste(" 080\n".into())).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "8080");
        app.event(Event::Paste("12".into())).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "8080");
        // A suggestion is replaced, but only by a port that fits.
        app.port_prompt.as_mut().unwrap().prefilled = true;
        app.event(Event::Paste("123456".into())).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "8080");
        app.event(Event::Paste("3000".into())).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "3000");
        assert!(written(&app).is_empty());
        // With nothing half typed, a paste goes to the tab as before.
        app.port_prompt = None;
        app.event(Event::Paste("ls".into())).unwrap();
        assert!(!written(&app).is_empty());
    }
    #[test]
    fn a_half_typed_key_sequence_holds_back_a_tab_that_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.prefix = false;
        app.port_prompt = None;
        assert!(!app.input_pending());
        app.prefix = true;
        assert!(app.input_pending());
        app.prefix = false;
        app.tab_number = Some(TabNumber {
            digits: "1".into(),
            tabs: vec![],
            stale: false,
            due: Instant::now(),
        });
        assert!(app.input_pending());
        app.tab_number = None;
        app.port_prompt = Some(PortPrompt {
            host: "dev".into(),
            input: String::new(),
            error: String::new(),
            remote: None,
            prefilled: false,
        });
        assert!(app.input_pending());
        app.port_prompt = None;
        assert!(!app.input_pending());
    }
    fn locked_app(dir: &Path) -> App {
        let mut session = Session::new(SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        });
        // Anything written to the session while it has no process would be
        // silently dropped; a deferred buffer makes every write visible.
        session.deferred_input = Some(vec![]);
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into(), "prod".into()],
            tunnels: vec![],
            sessions: vec![session],
            store: Store::open_unlocked(dir),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: Some(0),
            prefix: true,
            prefix_byte: 2,
            tab_pick: None,
            direct_requested: false,
            message: "a notice".into(),
            text: Lang::En.text(),
            unsaved_language: None,
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: Some(PortPrompt {
                host: "dev".into(),
                input: "54".into(),
                error: String::new(),
                remote: None,
                prefilled: false,
            }),
            lock: None,
            idle: Idle::new(Duration::from_secs(300)),
            paths: test_paths(dir),
            backup: Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
        };
        app.engage_lock();
        app
    }

    /// The dashboard of `locked_app`, unlocked, with `count` tabs and none
    /// of them open.
    fn dashboard_with_tabs(dir: &Path, count: usize) -> App {
        let mut app = locked_app(dir);
        app.lock = None;
        app.active = None;
        app.sessions = (0..count)
            .map(|i| {
                Session::new(SavedSession {
                    host: "dev".into(),
                    name: format!("assh-{i}"),
                    title: None,
                })
            })
            .collect();
        app
    }
    fn type_keys(app: &mut App, keys: &[KeyCode]) {
        for &code in keys {
            app.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
                .unwrap();
        }
    }

    fn shell(name: &str, clients: usize) -> Shell {
        serde_json::from_value(serde_json::json!({ "name": name, "clients": clients })).unwrap()
    }

    #[test]
    fn a_shell_that_was_a_tab_here_keeps_its_title_in_the_list_and_when_joined() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 0);
        // A tab titled `deploy`, then closed: the history keeps it.
        let titled = |name: &str, title: &str| SavedSession {
            host: "dev".into(),
            name: name.into(),
            title: Some(title.into()),
        };
        app.store
            .save(&[titled("assh-7", "deploy"), titled("assh-8", "other host")])
            .unwrap();
        app.store.save(&[]).unwrap();
        // The same name on another server is another shell.
        app.store
            .save(&[SavedSession {
                host: "prod".into(),
                ..titled("assh-9", "prod logs")
            }])
            .unwrap();
        app.store.save(&[]).unwrap();
        app.found_shells("dev".into(), vec![shell("assh-7", 1), shell("assh-9", 0)])
            .unwrap();
        let picker = app.picker.as_ref().unwrap();
        // Newest first: `assh-9` started after `assh-7`.
        let titles: Vec<(&str, Option<&str>)> = picker
            .shells
            .iter()
            .map(|shell| (shell.name.as_str(), shell.title.as_deref()))
            .collect();
        assert_eq!(titles, [("assh-9", None), ("assh-7", Some("deploy"))]);
        type_keys(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.sessions[0].saved.title.as_deref(), Some("deploy"));
    }

    #[test]
    fn a_server_with_no_shell_of_another_opens_a_new_tab_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 1);
        // Only the shell already among the tabs, and one on another host's
        // name: nothing to join, so a new tab opens.
        app.found_shells("dev".into(), vec![shell("assh-0", 1)])
            .unwrap();
        assert!(app.picker.is_none());
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.active, Some(1));
        assert!(app.direct_requested);
        assert_ne!(app.sessions[1].saved.name, "assh-0");
        assert_eq!(app.sessions[1].saved.host, "dev");
        // Without a way to ask the server, Enter opens a new tab at once.
        app.leave_tab();
        app.direct_requested = false;
        app.focus = Column::Servers;
        type_keys(&mut app, &[KeyCode::Enter]);
        assert!(app.lookup.is_none() && app.picker.is_none());
        assert_eq!(app.sessions.len(), 3);
    }

    #[test]
    fn a_shell_open_on_the_server_can_be_joined_or_left_for_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 1);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let older = format!("assh-{}", now - 3 * 3_600_000_000_000);
        let newer = format!("assh-{}", now - 120_000_000_000);
        // Opened in the same minute as the newer one, a second before it:
        // the order goes by the whole time, not the minutes shown.
        let same_minute = format!("assh-{}", now - 121_000_000_000);
        app.found_shells("dev".into(), vec![shell(&same_minute, 0), shell(&newer, 1)])
            .unwrap();
        let picker = app.picker.take().unwrap();
        assert_eq!(picker.shells[0].name, newer);
        app.found_shells(
            "dev".into(),
            vec![
                shell(&older, 0),
                shell("assh-0", 1),
                shell(&newer, 1),
                shell("custom", 0),
            ],
        )
        .unwrap();
        // The tabs' own shell is not offered; the newest comes first, one
        // with no time in its name last.
        let picker = app.picker.as_ref().unwrap();
        let names: Vec<&str> = picker.shells.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, [newer.as_str(), older.as_str(), "custom"]);
        assert_eq!(picker.selected, 0);
        assert!(app.input_pending());
        // The keys move within the list and stop at its ends; nothing else
        // acts meanwhile, not even a tab number.
        type_keys(
            &mut app,
            &[
                KeyCode::Up,
                KeyCode::Char('1'),
                KeyCode::Down,
                KeyCode::Down,
            ],
        );
        assert!(app.tab_number.is_none() && app.active.is_none());
        assert_eq!(app.picker.as_ref().unwrap().selected, 2);
        type_keys(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down]);
        assert_eq!(app.picker.as_ref().unwrap().selected, 3);
        type_keys(&mut app, &[KeyCode::Char('k'), KeyCode::Char('k')]);
        assert_eq!(app.picker.as_ref().unwrap().selected, 1);
        // Enter joins it: a tab on that very shell, saved like any other,
        // that checks the server still has it before attaching.
        type_keys(&mut app, &[KeyCode::Enter]);
        assert!(app.picker.is_none());
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.active, Some(1));
        assert!(app.direct_requested);
        assert_eq!(app.sessions[1].saved.name, newer);
        assert!(app.sessions[1].check_remote);
        assert!(needs_ending_mark(&app.sessions[1]));
        assert!(app.store.load().unwrap().iter().any(|s| s.name == newer));
        // Row 0, or n anywhere in the list, opens a new shell; Esc nothing.
        for keys in [
            &[KeyCode::Enter][..],
            &[KeyCode::Down, KeyCode::Char('n')],
            &[KeyCode::Esc],
        ] {
            app.leave_tab();
            app.direct_requested = false;
            let before = app.sessions.len();
            app.found_shells("dev".into(), vec![shell(&older, 0)])
                .unwrap();
            type_keys(&mut app, keys);
            assert!(app.picker.is_none());
            let opened = app.sessions.len() - before;
            assert_eq!(opened, usize::from(keys != [KeyCode::Esc]), "{keys:?}");
            if opened == 1 {
                let tab = &app.sessions.last().unwrap().saved;
                assert!(tab.name != older && tab.name.starts_with("assh-"));
                assert!(!app.sessions.last().unwrap().check_remote);
            }
        }
        // The lock drops the list.
        app.found_shells("dev".into(), vec![shell(&older, 0)])
            .unwrap();
        app.engage_lock();
        assert!(app.picker.is_none());
    }

    #[test]
    fn while_the_server_is_asked_only_esc_and_q_act() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        // An answer that never comes.
        let (tx, result) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async {});
        app.lookup = Some(Lookup {
            host: "dev".into(),
            started: Instant::now(),
            updating: false,
            result,
            _task: crate::terminal::async_io::Task(task),
        });
        assert!(app.input_pending());
        type_keys(
            &mut app,
            &[
                KeyCode::Char('1'),
                KeyCode::Enter,
                KeyCode::Char('n'),
                KeyCode::Tab,
            ],
        );
        assert!(app.lookup.is_some() && app.active.is_none() && app.tab_number.is_none());
        assert_eq!(app.sessions.len(), 2);
        app.poll_lookup().unwrap();
        assert!(app.lookup.is_some());
        let quit = app
            .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
            .unwrap();
        assert!(!quit);
        // A notice that came during the wait is not the wait's to clear.
        app.message = "backup failed".into();
        type_keys(&mut app, &[KeyCode::Esc]);
        assert!(app.lookup.is_none());
        assert_eq!(app.message, "backup failed");
        // A failed question opens nothing, since a shell may be open there
        // all the same: the list says why and offers only a new one.
        let (tx2, result) = tokio::sync::oneshot::channel();
        app.lookup = Some(Lookup {
            host: "dev".into(),
            started: Instant::now(),
            updating: false,
            result,
            _task: crate::terminal::async_io::Task(tokio::spawn(async {})),
        });
        tx2.send(Err(ShellsError::Unlisted(anyhow::anyhow!(
            "connection refused"
        ))))
        .unwrap();
        app.poll_lookup().unwrap();
        assert!(app.lookup.is_none());
        assert_eq!(app.sessions.len(), 2);
        let picker = app.picker.as_ref().unwrap();
        assert!(picker.shells.is_empty() && picker.new_allowed);
        assert_eq!(picker.error.as_deref(), Some("connection refused"));
        type_keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
        assert!(app.picker.is_none());
        assert_eq!(app.sessions.len(), 3);
        // A server that could not be prepared would fail a new tab the same
        // way: none is offered, and neither `n` nor Enter opens one.
        let (tx3, result) = tokio::sync::oneshot::channel();
        app.lookup = Some(Lookup {
            host: "dev".into(),
            started: Instant::now(),
            updating: false,
            result,
            _task: crate::terminal::async_io::Task(tokio::spawn(async {})),
        });
        tx3.send(Err(ShellsError::Unprepared(anyhow::anyhow!(
            "Permission denied (publickey)."
        ))))
        .unwrap();
        app.poll_lookup().unwrap();
        assert!(!app.picker.as_ref().unwrap().new_allowed);
        type_keys(&mut app, &[KeyCode::Char('n'), KeyCode::Down]);
        assert!(app.picker.is_some());
        type_keys(&mut app, &[KeyCode::Enter]);
        assert!(app.picker.is_none());
        assert_eq!(app.sessions.len(), 3);
        drop(tx);
    }

    #[test]
    fn the_list_is_capped_after_the_tabs_own_shells_leave_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 120);
        // The 120 tabs' shells, then 130 others.
        let shells: Vec<Shell> = (0..250).map(|i| shell(&format!("assh-{i}"), 0)).collect();
        app.found_shells("dev".into(), shells).unwrap();
        let picker = app.picker.as_ref().unwrap();
        assert_eq!(picker.shells.len(), SHELLS_SHOWN);
        assert!(
            picker
                .shells
                .iter()
                .all(|s| opened_at(&s.name).unwrap() >= 120)
        );
        assert_eq!(picker.shells[0].name, "assh-249");
    }

    #[test]
    fn a_shells_age_comes_from_its_name() {
        let now = SystemTime::now();
        let nanos = now.duration_since(UNIX_EPOCH).unwrap().as_nanos();
        assert_eq!(
            opened_minutes(&format!("assh-{}", nanos - 30_000_000_000), now),
            Some(0)
        );
        assert_eq!(
            opened_minutes(&format!("assh-{}", nanos - 125 * 60_000_000_000), now),
            Some(125)
        );
        for name in [
            "work",
            "assh-",
            "assh-x1",
            &format!("assh-{}", nanos + 60_000_000_000),
        ] {
            assert_eq!(opened_minutes(name, now), None, "{name}");
        }
        for lang in Lang::ALL {
            let text = lang.text();
            let ages: Vec<String> = [None, Some(0), Some(5), Some(125), Some(3 * 24 * 60)]
                .into_iter()
                .map(text.ui.shells_age)
                .collect();
            assert_eq!(
                ages.iter().collect::<std::collections::HashSet<_>>().len(),
                5
            );
            assert!(ages[2].contains('5') && ages[3].contains('2') && ages[4].contains('3'));
        }
    }

    #[test]
    fn only_a_number_that_opened_by_itself_takes_the_next_enter() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 3);
        app.select_by_number(1, false);
        assert_eq!(app.active, Some(1));
        assert!(app.direct_requested && app.late_enter.is_some());
        // Confirmed with Enter already: the next Enter is the shell's.
        app.select_by_number(2, true);
        assert_eq!(app.active, Some(2));
        assert!(app.direct_requested && app.late_enter.is_none());
    }

    #[test]
    fn with_no_tab_of_two_digits_a_digit_opens_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 3);
        // Whatever reaches a tab is kept, to show the Enter never does.
        for session in &mut app.sessions {
            session.deferred_input = Some(vec![]);
        }
        type_keys(&mut app, &[KeyCode::Char('2')]);
        assert_eq!(app.active, Some(2));
        assert!(app.direct_requested);
        assert!(app.tab_number.is_none());
        // The Enter some type after the number is its own: it neither
        // reaches the tab nor opens a new one.
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 3);
        assert_eq!(app.active, Some(2));
        assert_eq!(app.sessions[2].deferred_input.as_deref(), Some(&[][..]));
        // A tab that does not exist says so, and takes its Enter too.
        app.active = None;
        app.direct_requested = false;
        type_keys(&mut app, &[KeyCode::Char('7')]);
        assert_eq!(app.message, (app.text.ui.no_such_tab)("7"));
        assert_eq!(app.active, None);
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 3);
        assert_eq!(app.active, None);
        // Ten tabs still have one digit each; eleven do not.
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 10);
        type_keys(&mut app, &[KeyCode::Char('9')]);
        assert_eq!(app.active, Some(9));
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 11);
        for session in &mut app.sessions {
            session.deferred_input = Some(vec![]);
        }
        type_keys(&mut app, &[KeyCode::Char('1')]);
        assert_eq!(app.active, None);
        assert!(app.tab_number.is_some());
        // Once it opens by itself, the Enter after it is still its own.
        app.tab_number.as_mut().unwrap().due = Instant::now();
        assert!(app.expire_tab_number(Instant::now()));
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.active, Some(1));
        assert_eq!(app.sessions.len(), 11);
        assert_eq!(app.sessions[1].deferred_input.as_deref(), Some(&[][..]));
    }

    #[test]
    fn a_paste_read_with_a_shortcut_for_an_opening_tab_is_its_whoever_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 2);
        app.active = Some(1);
        app.direct_requested = true;
        let mut decoder = input::Decoder::default();
        decoder.feed(b"\x02,\x1b[200~partial", Instant::now());
        own_paste(&app, &mut decoder);
        while let Some(event) = decoder.next() {
            if !settle_carried(&mut app, &mut decoder, &event) {
                app.event(event).unwrap();
            }
            own_paste(&app, &mut decoder);
        }
        assert!(app.carried_input.as_ref().unwrap().shortcut.is_some());
        // Not held back, and so not dropped: the tab's prompt gets it.
        assert!(!decoder.holds_paste());
        assert_eq!(decoder.take_unfinished(), b"\x1b[200~partial");
    }

    #[test]
    fn a_paste_begun_with_a_tab_number_pending_never_reaches_the_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 11);
        for session in &mut app.sessions {
            session.deferred_input = Some(vec![]);
        }
        let mut decoder = input::Decoder::default();
        decoder.feed(b"1\x1b[200~echo hi ", Instant::now());
        let digit = decoder.next().unwrap();
        assert!(app.event(digit).unwrap());
        own_paste(&app, &mut decoder);
        assert!(decoder.holds_paste(), "no tab may open meanwhile");
        // The number opens its tab before the paste ends.
        app.tab_number.as_mut().unwrap().due = Instant::now();
        assert!(app.expire_tab_number(Instant::now()));
        own_paste(&app, &mut decoder);
        assert!(decoder.take_unfinished().is_empty());
        decoder.feed(b"~\r\x1b[201~", Instant::now());
        assert!(decoder.next().is_none());
        assert_eq!(app.sessions[1].deferred_input.as_deref(), Some(&[][..]));
    }

    #[test]
    fn a_tab_number_opens_on_enter_and_only_then() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 13);
        type_keys(&mut app, &[KeyCode::Char('1'), KeyCode::Char('2')]);
        assert_eq!(app.active, None, "a digit alone opens nothing");
        assert_eq!(app.message, (app.text.ui.tab_number)("12"));
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.active, Some(12));
        assert!(app.direct_requested);
        assert_eq!(app.sessions.len(), 13, "Enter did not open a new tab");
        // Tab 0 is the first one.
        app.active = None;
        type_keys(&mut app, &[KeyCode::Char('0'), KeyCode::Enter]);
        assert_eq!(app.active, Some(0));
        // Backspace corrects the number.
        app.active = None;
        type_keys(
            &mut app,
            &[
                KeyCode::Char('9'),
                KeyCode::Char('9'),
                KeyCode::Backspace,
                KeyCode::Enter,
            ],
        );
        assert_eq!(app.active, Some(9));
    }

    #[test]
    fn a_tab_number_opens_by_itself_once_no_digit_follows() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 13);
        let idle = crate::terminal::direct::TAB_NUMBER_IDLE;
        type_keys(&mut app, &[KeyCode::Char('1')]);
        // Still within the pause between two keys: it waits.
        app.expire_tab_number(Instant::now() + idle / 2);
        assert_eq!(app.active, None);
        // Another digit starts the wait again: a pause that was about to
        // end is pushed back by a whole one.
        app.tab_number.as_mut().unwrap().due = Instant::now() + idle / 4;
        type_keys(&mut app, &[KeyCode::Char('2')]);
        app.expire_tab_number(Instant::now() + idle / 2);
        assert_eq!(app.active, None);
        app.expire_tab_number(Instant::now() + idle * 2);
        assert_eq!(app.active, Some(12));
        assert!(app.direct_requested);
        assert!(app.tab_number.is_none());
    }

    #[test]
    fn a_number_that_opened_nothing_by_itself_takes_its_late_enter() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 3);
        let idle = crate::terminal::direct::TAB_NUMBER_IDLE;
        type_keys(&mut app, &[KeyCode::Char('7')]);
        app.expire_tab_number(Instant::now() + idle * 2);
        assert_eq!(app.message, (app.text.ui.no_such_tab)("7"));
        // The Enter typed for it opens no new tab...
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 3);
        assert_eq!(app.active, None);
        // ...but only that one Enter, and only as the very next key.
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 4);
        app.active = None;
        app.direct_requested = false;
        type_keys(&mut app, &[KeyCode::Char('7')]);
        app.expire_tab_number(Instant::now() + idle * 2);
        type_keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
        assert_eq!(app.sessions.len(), 5, "the Enter after another key opens");
    }

    #[test]
    fn a_tab_number_that_does_not_fit_opens_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 13);
        // Too long: refused as a whole, not cut to tab 10.
        let typed = [
            KeyCode::Char('1'),
            KeyCode::Char('0'),
            KeyCode::Char('0'),
            KeyCode::Enter,
        ];
        type_keys(&mut app, &typed);
        assert_eq!(app.active, None);
        assert_eq!(app.message, (app.text.ui.no_such_tab)("100"));
        type_keys(
            &mut app,
            &[KeyCode::Char('1'), KeyCode::Char('3'), KeyCode::Enter],
        );
        assert_eq!(app.active, None);
        assert_eq!(app.message, (app.text.ui.no_such_tab)("13"));
        // Past eight digits the number is too long for good: Backspace does
        // not make it shorter, and its Enter opens no new tab either.
        let mut keys: Vec<KeyCode> = "123456789".chars().map(KeyCode::Char).collect();
        keys.extend([KeyCode::Backspace; 7]);
        keys.push(KeyCode::Enter);
        type_keys(&mut app, &keys);
        assert_eq!(app.active, None);
        assert_eq!(app.sessions.len(), 13);
        assert_eq!(app.message, (app.text.ui.no_such_tab)("12345678…"));
        // Esc forgets the number; the Enter after it acts as usual.
        type_keys(&mut app, &[KeyCode::Char('1'), KeyCode::Esc]);
        assert!(app.tab_number.is_none());
        // Another key forgets it and does its own work.
        type_keys(&mut app, &[KeyCode::Char('1'), KeyCode::Down]);
        assert!(app.tab_number.is_none());
        assert_eq!(app.selected_host, 1);
    }

    #[test]
    fn a_tab_number_is_abandoned_when_the_tabs_change_or_the_lock_engages() {
        // With eleven tabs a digit may be the first of two, so it waits.
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 11);
        type_keys(&mut app, &[KeyCode::Char('2')]);
        // Tab 0 ends meanwhile: tab 2 would now be what was tab 3.
        app.sessions.remove(0);
        app.drop_stale_tab_number();
        assert_eq!(app.message, app.text.ui.tabs_changed);
        // The Enter meant for the number is used up: no tab opens, and no
        // new one is created either.
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.active, None);
        assert_eq!(app.sessions.len(), 10);
        assert!(app.tab_number.is_none());
        // Typed against the old tabs, checked again on Enter.
        drop(app);
        let dir = tempfile::tempdir().unwrap();
        let mut app = dashboard_with_tabs(dir.path(), 11);
        type_keys(&mut app, &[KeyCode::Char('1')]);
        app.sessions.swap(0, 1);
        type_keys(&mut app, &[KeyCode::Enter]);
        assert_eq!(app.active, None);
        assert_eq!(app.message, app.text.ui.tabs_changed);
        // The lock throws away a half typed number.
        type_keys(&mut app, &[KeyCode::Char('1')]);
        app.engage_lock();
        assert!(app.tab_number.is_none());
    }

    #[test]
    fn the_backup_key_asks_for_the_password_only_when_a_backup_exists() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        let b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE);
        // Without a backup there is nothing to ask the password for.
        app.event(Event::Key(b)).unwrap();
        assert!(app.lock.is_none());
        assert_eq!(app.message, app.text.backup.not_configured);

        let (vault, local) = crate::state::test_vault();
        let settings = crate::backup::tests::settings(1);
        app.store
            .set_remote(settings.sealed(&vault, &local).unwrap())
            .unwrap();
        app.event(Event::Key(b)).unwrap();
        assert!(app.lock.as_ref().is_some_and(|lock| lock.cancellable));
        // Declining brings the dashboard back untouched.
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.event(Event::Key(esc)).unwrap());
        assert!(app.lock.is_none());
        // An idle lock, by contrast, does not go away with Esc.
        app.engage_lock();
        assert!(app.event(Event::Key(esc)).unwrap());
        assert!(app.lock.is_some());
    }

    #[test]
    fn input_that_arrives_past_the_deadline_neither_acts_nor_postpones_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        app.idle = Idle::new(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(30));
        // What the main loop does with an event it waited too long for.
        assert!(app.enforce_idle(), "the deadline had passed");
        assert!(app.lock.is_some());
        assert!(app.idle.expired(), "locking must not restart the clock");
        // Already locked: nothing more to engage, nothing to drop.
        assert!(!app.enforce_idle());

        // A backup prompt left open past the deadline can no longer be
        // dismissed, so a late Esc does not bring the dashboard back.
        app.lock = Some(lock::Lock::for_backup());
        assert!(!app.enforce_idle());
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.event(Event::Key(esc)).unwrap());
        assert!(app.lock.is_some());
        // Before the deadline nothing is enforced.
        app.lock = None;
        app.idle = Idle::new(Duration::from_secs(300));
        assert!(!app.enforce_idle());
        assert!(app.lock.is_none());
    }

    #[test]
    fn locking_abandons_whatever_was_half_typed() {
        let dir = tempfile::tempdir().unwrap();
        let app = locked_app(dir.path());
        assert!(app.lock.is_some());
        assert!(!app.prefix);
        assert!(app.port_prompt.is_none());
    }

    #[test]
    fn nothing_typed_or_pasted_while_locked_reaches_the_dashboard_or_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        let before = app.store.load().unwrap().len();
        let keys = [
            KeyCode::Char('q'),
            KeyCode::Char('l'),
            KeyCode::Char('t'),
            KeyCode::Char('1'),
            KeyCode::Char('x'),
            KeyCode::Char(' '),
            KeyCode::Down,
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::Esc,
            KeyCode::Delete,
        ];
        for code in keys {
            let key = KeyEvent::new(code, KeyModifiers::NONE);
            assert!(app.event(Event::Key(key)).unwrap(), "{code:?} left assh");
        }
        let prefix = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
        assert!(app.event(Event::Key(prefix)).unwrap());
        assert!(app.event(Event::Paste("echo hi ~\n".into())).unwrap());
        assert!(app.lock.is_some());
        assert_eq!(app.selected_host, 0);
        assert_eq!(app.active, Some(0));
        assert!(!app.prefix);
        assert!(!app.direct_requested);
        assert!(app.port_prompt.is_none());
        assert_eq!(app.unsaved_language, None);
        assert_eq!(app.text.lang, Lang::En);
        assert_eq!(app.message, "a notice");
        assert_eq!(app.store.load().unwrap().len(), before);
        assert_eq!(app.sessions[0].deferred_input.as_deref(), Some(&[][..]));
        // Leaving is the one thing the lock view allows besides a password.
        let quit = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(!app.event(Event::Key(quit)).unwrap());
    }

    #[test]
    fn only_an_unlocked_interface_counts_input_as_activity() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.idle = Idle::new(Duration::from_millis(30));
        std::thread::sleep(Duration::from_millis(40));
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        app.event(Event::Key(key)).unwrap();
        assert!(app.idle.expired(), "typing a password postponed the lock");
        app.lock = None;
        app.active = None;
        app.event(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)))
            .unwrap();
        assert!(!app.idle.expired());
    }

    #[test]
    fn language_key_works_only_in_the_idle_dashboard() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into()],
            tunnels: vec![],
            sessions: vec![Session::new(SavedSession {
                host: "dev".into(),
                name: "assh-1".into(),
                title: None,
            })],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            tab_pick: None,
            direct_requested: false,
            message: "a notice in English".into(),
            text: Lang::En.text(),
            unsaved_language: None,
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            lock: None,
            idle: Idle::new(Duration::from_secs(300)),
            paths: test_paths(dir.path()),
            backup: Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
        };
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let l = key(KeyCode::Char('l'));

        // Idle: the language changes, the stale notice is replaced, and the
        // choice is queued to be saved.
        app.key(l).unwrap();
        assert_eq!(app.text.lang, Lang::PtBr);
        assert_eq!(i18n::current(), Lang::PtBr);
        assert_eq!(
            app.message,
            "Idioma: Português (Brasil). Salvo para a próxima abertura."
        );
        assert_eq!(app.unsaved_language.take(), Some(Lang::PtBr));
        app.key(l).unwrap();
        assert_eq!(app.text.lang, Lang::En);
        assert_eq!(app.unsaved_language.take(), Some(Lang::En));

        // In the port dialog the key is not a digit and does nothing.
        app.key(key(KeyCode::Char('t'))).unwrap();
        app.key(l).unwrap();
        assert!(app.port_prompt.as_ref().unwrap().input.is_empty());
        app.key(key(KeyCode::Esc)).unwrap();
        // After the prefix it is not a command.
        app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL))
            .unwrap();
        app.key(l).unwrap();
        // With a session on screen it belongs to the remote shell.
        app.active = Some(0);
        app.key(l).unwrap();
        app.direct_requested = true;
        app.key(l).unwrap();
        assert_eq!(app.text.lang, Lang::En);
        assert_eq!(app.unsaved_language, None);
    }

    #[test]
    fn create_mirror_from_selected_host_and_remember_toggle_without_toml() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["first".into(), "eveo".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir.path()),
            selected_host: 1,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            tab_pick: None,
            direct_requested: false,
            message: String::new(),
            text: Lang::En.text(),
            unsaved_language: None,
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            lock: None,
            idle: Idle::new(Duration::from_secs(300)),
            paths: test_paths(dir.path()),
            backup: Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
        };
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.key(key(KeyCode::Char('t'))).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().host, "eveo");
        app.key(key(KeyCode::Enter)).unwrap();
        assert!(!app.port_prompt.as_ref().unwrap().error.is_empty());
        for c in "5432".chars() {
            app.key(key(KeyCode::Char(c))).unwrap();
        }
        app.key(key(KeyCode::Enter)).unwrap();
        // The local port is asked next, with the same one suggested.
        let prompt = app.port_prompt.as_ref().unwrap();
        assert_eq!((prompt.remote, prompt.input.as_str()), (Some(5432), "5432"));
        assert!(app.tunnels.is_empty());
        assert!(app.store.load_tunnels().unwrap().is_empty());
        app.key(key(KeyCode::Enter)).unwrap();
        assert!(app.port_prompt.is_none());
        assert_eq!(app.store.load_tunnels().unwrap()[0].first_local_port, None);
        assert_eq!(app.store.load_tunnels().unwrap()[0].host, "eveo");
        assert_eq!(app.store.load_tunnels().unwrap()[0].remote_port, 5432);
        app.create_mirror("eveo".into(), 5432, 5432).unwrap();
        assert_eq!(app.tunnels.len(), 1);
        // Space and x act on a tunnel only from the tunnels' column, where
        // the arrow shows which one.
        app.key(key(KeyCode::Char(' '))).unwrap();
        app.key(key(KeyCode::Char('x'))).unwrap();
        assert!(app.store.load_tunnels().unwrap()[0].enabled);
        app.key(key(KeyCode::Right)).unwrap();
        app.key(key(KeyCode::Right)).unwrap();
        app.key(key(KeyCode::Char(' '))).unwrap();
        assert!(!app.store.load_tunnels().unwrap()[0].enabled);
        app.key(key(KeyCode::Char('x'))).unwrap();
        assert!(app.store.load_tunnels().unwrap().is_empty());
    }

    #[test]
    fn mirrors_are_listed_and_saved_by_server_then_port() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        app.tunnels.clear();
        for (host, port) in [
            ("eveo", 9443),
            ("easi", 9444),
            ("eveo", 5181),
            ("easi", 8080),
        ] {
            app.create_mirror(host.into(), port, port).unwrap();
            // The new one is selected wherever it lands.
            let m = app.tunnels[app.selected_tunnel].mirror.as_ref().unwrap();
            assert_eq!((m.host.as_str(), m.remote_port), (host, port));
        }
        let pairs = |list: Vec<(String, u16)>| list;
        let shown = pairs(
            app.tunnels
                .iter()
                .filter_map(|t| t.mirror.as_ref())
                .map(|m| (m.host.clone(), m.remote_port))
                .collect(),
        );
        let want = [
            ("easi", 8080),
            ("easi", 9444),
            ("eveo", 5181),
            ("eveo", 9443),
        ]
        .map(|(host, port)| (host.to_string(), port))
        .to_vec();
        assert_eq!(shown, want);
        // The vault holds them in the same order, at once.
        let saved = pairs(
            app.store
                .load_tunnels()
                .unwrap()
                .into_iter()
                .map(|m| (m.host, m.remote_port))
                .collect(),
        );
        assert_eq!(saved, want);
    }

    #[test]
    fn the_local_port_of_a_mirror_can_be_chosen_and_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        app.prefix = false;
        app.port_prompt = None;
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let type_text = |app: &mut App, text: &str| {
            for c in text.chars() {
                app.key(key(KeyCode::Char(c))).unwrap();
            }
        };
        let saved = |app: &App| app.store.load_tunnels().unwrap();
        app.key(key(KeyCode::Char('t'))).unwrap();
        type_text(&mut app, "5173");
        app.key(key(KeyCode::Enter)).unwrap();
        // The suggestion goes as soon as a digit is typed.
        type_text(&mut app, "6000");
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "6000");
        app.key(key(KeyCode::Enter)).unwrap();
        assert!(app.port_prompt.is_none());
        assert_eq!(saved(&app)[0].first_local_port, Some(6000));
        assert_eq!(app.tunnels[0].spec.forward, "127.0.0.1:6000:127.0.0.1:5173");

        // Asking again suggests the chosen port; a wrong one is refused and
        // Esc leaves everything as it was.
        app.key(key(KeyCode::Char('t'))).unwrap();
        type_text(&mut app, "5173");
        app.key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "6000");
        for _ in 0..4 {
            app.key(key(KeyCode::Backspace)).unwrap();
        }
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "");
        app.key(key(KeyCode::Enter)).unwrap();
        assert_eq!(
            app.port_prompt.as_ref().unwrap().error,
            app.text.ui.port_invalid
        );
        type_text(&mut app, "70000");
        app.key(key(KeyCode::Enter)).unwrap();
        assert!(!app.port_prompt.as_ref().unwrap().error.is_empty());
        app.key(key(KeyCode::Esc)).unwrap();
        assert_eq!(saved(&app)[0].first_local_port, Some(6000));

        // A pasted port replaces the suggestion, and the same mirror takes
        // the new port instead of being duplicated, paused or not.
        app.tunnels[0].toggle();
        app.key(key(KeyCode::Char('t'))).unwrap();
        app.event(Event::Paste("5173".into())).unwrap();
        app.key(key(KeyCode::Enter)).unwrap();
        app.event(Event::Paste("7000".into())).unwrap();
        assert_eq!(app.port_prompt.as_ref().unwrap().input, "7000");
        app.key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.tunnels.len(), 1);
        assert!(app.tunnels[0].enabled);
        let stored = &saved(&app)[0];
        assert_eq!(
            (stored.first_local_port, stored.enabled),
            (Some(7000), true)
        );
        assert_eq!(app.tunnels[0].spec.forward, "127.0.0.1:7000:127.0.0.1:5173");

        // Back to the server's port, which then is not stored at all.
        app.key(key(KeyCode::Char('t'))).unwrap();
        type_text(&mut app, "5173");
        app.key(key(KeyCode::Enter)).unwrap();
        type_text(&mut app, "5173");
        app.key(key(KeyCode::Enter)).unwrap();
        assert_eq!(saved(&app)[0].first_local_port, None);
        assert_eq!(app.tunnels[0].spec.forward, "127.0.0.1:5173:127.0.0.1:5173");
    }

    #[test]
    fn side_arrows_move_between_columns_and_up_and_down_within_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        app.prefix = false;
        app.port_prompt = None;
        app.hosts = vec!["a".into(), "b".into(), "c".into()];
        app.selected_host = 0;
        for port in [5432, 5433, 5434] {
            app.create_mirror("eveo".into(), port, port).unwrap();
        }
        app.sessions = ["web", "db"]
            .map(|name| {
                let mut session = Session::new(SavedSession {
                    host: "eveo".into(),
                    name: name.into(),
                    title: None,
                });
                session.stopped = true;
                session
            })
            .into();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let press = |app: &mut App, code| app.key(key(code)).unwrap();
        // Servers first; up and down stop at either end.
        assert_eq!(app.focus, Column::Servers);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected_host, 0);
        for _ in 0..5 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(app.selected_host, 2);
        // Left stops at the servers, right at the tunnels.
        press(&mut app, KeyCode::Left);
        assert_eq!(app.focus, Column::Servers);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.focus, Column::Sessions);
        press(&mut app, KeyCode::Down);
        assert_eq!((app.selected_session, app.selected_host), (1, 2));
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.focus, Column::Tunnels);
        app.selected_tunnel = 0;
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected_tunnel, 0);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!((app.selected_tunnel, app.selected_session), (2, 1));
        // The wheel moves in the focused column too.
        let wheel = Event::Mouse(event::MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        app.event(wheel).unwrap();
        assert_eq!((app.selected_tunnel, app.selected_host), (1, 2));
        // Enter on a tunnel does nothing; on a tab it opens that tab.
        press(&mut app, KeyCode::Enter);
        assert_eq!((app.active, app.sessions.len()), (None, 2));
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.active, Some(1));
        assert!(app.direct_requested);
    }

    #[test]
    fn leaving_a_tab_selects_it_and_removing_the_last_keeps_the_selection_in_range() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.sessions = ["a", "b", "c"]
            .map(|name| {
                let mut session = Session::new(SavedSession {
                    host: "eveo".into(),
                    name: name.into(),
                    title: None,
                });
                session.stopped = true;
                session
            })
            .into();
        // A tab opened and left without any drawing in between.
        app.active = Some(1);
        app.leave_tab();
        assert_eq!((app.active, app.selected_session), (None, 1));
        // The last one, selected and removed: the selection moves up with it.
        app.selected_session = 2;
        app.active = Some(2);
        app.prefix = true;
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.selected_session, 1);
        app.active = None;
        app.prefix = false;
        app.focus = Column::Sessions;
        app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.selected_session, 0);
    }

    #[test]
    fn the_selected_tab_stays_selected_when_another_one_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = locked_app(dir.path());
        app.lock = None;
        app.active = None;
        app.sessions = ["a", "b", "c"]
            .map(|name| {
                Session::new(SavedSession {
                    host: "eveo".into(),
                    name: name.into(),
                    title: None,
                })
            })
            .into();
        let names = |app: &App| app.sessions[app.selected_session].saved.name.clone();
        app.selected_session = 1;
        app.sessions[0].ended = true;
        app.prune_finished_sessions().unwrap();
        assert_eq!(names(&app), "b");
        // The selected one ends: the selection goes to the one in its place.
        app.sessions[0].ended = true;
        app.prune_finished_sessions().unwrap();
        assert_eq!((names(&app), app.selected_session), ("c".to_string(), 0));
    }

    #[test]
    fn control_and_application_keys() {
        assert_eq!(
            encode_key(
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
                false
            )
            .unwrap(),
            [3]
        );
        assert_eq!(
            encode_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), true).unwrap(),
            b"\x1bOA"
        );
    }
    #[test]
    fn terminal_renders_unicode_and_colors() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
        let mut parser = crate::terminal::parser::new_parser(4, 20);
        parser.process("\x1b[31mOlá 界".as_bytes());
        terminal
            .draw(|frame| render_terminal(frame, frame.area(), parser.screen()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "O");
        assert_eq!(buffer[(0, 0)].fg, Color::Indexed(1));
        assert_eq!(buffer[(4, 0)].symbol(), "界");
    }
}
