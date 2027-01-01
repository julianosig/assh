//! The file browser Ctrl+B g opens over an attached terminal: what it shows
//! and what each key does. The connection to the server and the keyboard
//! are the caller's.
use crate::i18n::Text;
use crate::remote::browse::{Entry, Kind, Problem, Reply};
use crate::terminal::footer::{fit, fit_end, text_width};
use crate::terminal::gauges::human_bytes;
use std::io::Write;

/// The longest line that can be typed or pasted, in bytes.
const TYPED_LIMIT: usize = 4096;

/// A key, already told apart from the sequence it came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Left,
    Right,
    Enter,
    Backspace,
    /// A byte of typed text.
    Byte(u8),
    Paste(Vec<u8>),
}

/// The login user's sudo password the file browser was given, and for
/// which users: it is offered again only when the agent asks for the same.
pub struct Secret {
    pub login: String,
    pub user: String,
    pub password: zeroize::Zeroizing<String>,
}

/// What the caller does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Asks the server what this path is.
    Ask(String),
    /// Downloads the server's `path` as the local file `name`.
    Download {
        path: String,
        name: String,
    },
}

/// What is said where the key hints go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Note {
    Problem(Problem),
    /// The server cannot list folders: a typed path is downloaded as it is.
    Unavailable,
}

/// One row of the list.
#[derive(Clone, Copy)]
enum Row<'a> {
    Parent,
    Entry(&'a Entry),
}

pub struct Browser {
    host: String,
    /// The user it lists as, when not the one SSH logged in as.
    user: Option<String>,
    /// The folder listed, once one is.
    dir: Option<String>,
    entries: Vec<Entry>,
    truncated: bool,
    typed: Vec<u8>,
    selected: usize,
    scroll: usize,
    /// How many rows of the list fit.
    page: usize,
    note: Option<Note>,
    /// A request is under way.
    busy: bool,
    /// The local name for the file the request under way may turn out to
    /// be: the one the person chose, not the one links resolve to.
    asked_name: Option<String>,
    /// The folder just left by going up, to be selected in its parent.
    came_from: Option<String>,
    /// The request under way is for the typed path: its listing replaces
    /// the typed text. Any other keeps what was typed meanwhile.
    typed_led: bool,
    /// A path typed and confirmed while a request was under way: opened
    /// once that is answered, so a path pasted at once is not lost. An
    /// Enter on a filter or on the list is not kept: it would choose among
    /// rows not yet seen.
    enter_waiting: Option<String>,
}

impl Browser {
    /// A browser for `host` waiting for its first listing.
    pub fn new(host: &str) -> Self {
        Self {
            host: host.to_owned(),
            user: None,
            dir: None,
            entries: Vec::new(),
            truncated: false,
            typed: Vec::new(),
            selected: 0,
            scroll: 0,
            page: 1,
            note: None,
            busy: true,
            asked_name: None,
            came_from: None,
            typed_led: false,
            enter_waiting: None,
        }
    }

    /// Names the user it lists as, shown before the host.
    pub fn set_user(&mut self, user: &str) {
        self.user = Some(user.chars().filter(|c| !c.is_control()).take(64).collect());
    }

    /// Takes the rows the overlay has, as drawn by [`Browser::render`].
    pub fn resize(&mut self, height: u16) {
        self.page = usize::from(list_rows(height)).max(1);
        self.keep_visible();
    }

    fn typed_text(&self) -> String {
        String::from_utf8_lossy(&self.typed).into_owned()
    }

    /// The typed text as a filter of the listing, lower-cased; none when it
    /// is empty or names a path.
    fn filter(&self) -> Option<String> {
        let typed = self.typed_text();
        (!typed.is_empty() && !is_path(&typed)).then(|| typed.to_lowercase())
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let filter = self.filter();
        let parent = filter.is_none() && self.dir.as_deref().is_some_and(|dir| dir != "/");
        let entries = self.entries.iter().filter(|entry| {
            filter
                .as_deref()
                .is_none_or(|filter| entry.name.to_lowercase().contains(filter))
        });
        parent
            .then_some(Row::Parent)
            .into_iter()
            .chain(entries.map(Row::Entry))
            .collect()
    }

    fn keep_visible(&mut self) {
        let count = self.rows().len();
        self.selected = self.selected.min(count.saturating_sub(1));
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + self.page {
            self.scroll = self.selected + 1 - self.page;
        }
        self.scroll = self.scroll.min(count.saturating_sub(self.page));
    }

    pub fn key(&mut self, key: Key) -> Action {
        let last = self.rows().len().saturating_sub(1);
        let action = match key {
            Key::Up => {
                self.selected = self.selected.saturating_sub(1);
                Action::None
            }
            Key::Down => {
                self.selected = (self.selected + 1).min(last);
                Action::None
            }
            Key::PageUp => {
                self.selected = self.selected.saturating_sub(self.page);
                Action::None
            }
            Key::PageDown => {
                self.selected = (self.selected + self.page).min(last);
                Action::None
            }
            Key::Home => {
                self.selected = 0;
                Action::None
            }
            Key::End => {
                self.selected = last;
                Action::None
            }
            Key::Left if self.typed.is_empty() => self.up(),
            Key::Backspace if self.typed.is_empty() => self.up(),
            Key::Left => Action::None,
            Key::Backspace => {
                self.typed.pop();
                while !self.typed.is_empty() && std::str::from_utf8(&self.typed).is_err() {
                    self.typed.pop();
                }
                self.typed_changed();
                Action::None
            }
            Key::Right => match self.rows().get(self.selected) {
                Some(Row::Entry(entry)) if entry.kind == Kind::Dir => {
                    let path = self.child(&entry.name);
                    self.navigate(path)
                }
                _ => Action::None,
            },
            Key::Enter => self.enter(),
            Key::Byte(byte) => {
                if byte >= 32 && byte != 127 && self.typed.len() < TYPED_LIMIT {
                    self.typed.push(byte);
                    self.typed_changed();
                }
                Action::None
            }
            Key::Paste(bytes) => {
                for byte in bytes {
                    if byte >= 32 && byte != 127 && self.typed.len() < TYPED_LIMIT {
                        self.typed.push(byte);
                    }
                }
                self.typed_changed();
                Action::None
            }
        };
        self.keep_visible();
        action
    }

    fn typed_changed(&mut self) {
        self.selected = 0;
        self.scroll = 0;
        if matches!(self.note, Some(Note::Problem(_))) {
            self.note = None;
        }
    }

    /// The path of `name` in the folder listed.
    fn child(&self, name: &str) -> String {
        match self.dir.as_deref() {
            Some(dir) => join(dir, name),
            None => name.to_owned(),
        }
    }

    fn enter(&mut self) -> Action {
        let typed = self.typed_text();
        if self.busy {
            self.enter_waiting = is_path(&typed).then_some(typed);
            return Action::None;
        }
        let rows = self.rows();
        if !typed.is_empty() && (is_path(&typed) || rows.is_empty()) {
            return self.open_typed(&typed);
        }
        match rows.get(self.selected).copied() {
            Some(Row::Parent) => self.up(),
            Some(Row::Entry(entry)) => {
                let (path, name, kind) = (self.child(&entry.name), entry.name.clone(), entry.kind);
                match kind {
                    Kind::Dir => self.navigate(path),
                    Kind::File => Action::Download { path, name },
                    // The server says what it is.
                    Kind::Other => self.ask(path, Some(name)),
                }
            }
            None => Action::None,
        }
    }

    /// A typed path: absolute, from home, or in the folder listed.
    fn open_typed(&mut self, typed: &str) -> Action {
        let path = if typed.starts_with('/') || typed.starts_with('~') {
            typed.to_owned()
        } else {
            self.child(typed)
        };
        let name = base_name(&path);
        if self.note == Some(Note::Unavailable) {
            return match name {
                Some(name) => Action::Download { path, name },
                None => Action::None,
            };
        }
        let action = self.ask(path, name);
        self.typed_led = matches!(action, Action::Ask(_));
        action
    }

    /// Opens the folder `path` chosen from the list; what was typed to
    /// find it has done its work.
    fn navigate(&mut self, path: String) -> Action {
        let action = self.ask(path, None);
        if matches!(action, Action::Ask(_)) {
            self.typed.clear();
        }
        action
    }

    fn up(&mut self) -> Action {
        if self.busy || self.note == Some(Note::Unavailable) {
            return Action::None;
        }
        let Some(dir) = self.dir.clone().filter(|dir| dir != "/") else {
            return Action::None;
        };
        self.came_from = base_name(&dir);
        self.navigate(join(&dir, ".."))
    }

    fn ask(&mut self, path: String, name: Option<String>) -> Action {
        if self.busy || self.note == Some(Note::Unavailable) {
            return Action::None;
        }
        self.busy = true;
        self.asked_name = name;
        Action::Ask(path)
    }

    /// Takes the server's answer to the request under way; an error means
    /// the server cannot be asked any more.
    pub fn reply(&mut self, reply: anyhow::Result<Reply>) -> Action {
        self.busy = false;
        let name = self.asked_name.take();
        let came_from = self.came_from.take();
        let typed_led = std::mem::take(&mut self.typed_led);
        let enter_waiting = std::mem::take(&mut self.enter_waiting);
        let action = match reply {
            Ok(Reply::Listing {
                dir,
                entries,
                truncated,
            }) => {
                let parent = usize::from(dir != "/");
                self.dir = Some(dir);
                self.entries = entries;
                self.truncated = truncated;
                if typed_led {
                    self.typed.clear();
                }
                self.note = None;
                self.scroll = 0;
                self.selected = came_from
                    .and_then(|name| self.entries.iter().position(|entry| entry.name == name))
                    .map_or(0, |index| index + parent);
                self.keep_visible();
                Action::None
            }
            // Only a file the person chose is downloaded, under the name
            // they chose: never one the server offers by itself.
            Ok(Reply::File { path }) => match name {
                Some(name) => Action::Download { path, name },
                None => {
                    self.note = Some(Note::Problem(Problem::Unsupported));
                    Action::None
                }
            },
            Ok(Reply::Error { problem }) => {
                self.note = Some(Note::Problem(problem));
                // Shown, rather than acted on with whatever is selected.
                return Action::None;
            }
            // Bytes only ever follow a download asked for.
            Ok(Reply::Data { .. }) | Err(_) => {
                self.note = Some(Note::Unavailable);
                // A path typed now goes as the login user.
                self.user = None;
                Action::None
            }
        };
        if let Some(typed) = enter_waiting
            && action == Action::None
        {
            return self.open_typed(&typed);
        }
        action
    }

    /// Draws the browser over `height` rows from row `top` (1-based), `cols`
    /// wide, and leaves the cursor at the end of the typed text.
    pub fn render(&self, text: &Text, top: u16, height: u16, cols: u16, out: &mut Vec<u8>) {
        let term = &text.term;
        let width = cols.saturating_sub(1);
        let line = |out: &mut Vec<u8>, row: u16, style: &str, text: &str| {
            let text = fit(text, width);
            let padding = usize::from(width).saturating_sub(text_width(&text));
            let _ = write!(
                out,
                "\x1b[{row};1H\x1b[0;{style}m{text}{}\x1b[K",
                " ".repeat(padding)
            );
        };
        out.extend_from_slice(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\");
        // The end of a long typed path is what is being edited.
        let room = usize::from(width).saturating_sub(text_width(term.browse_input));
        let input = format!(
            "{}{}",
            term.browse_input,
            fit_end(&self.typed_text(), u16::try_from(room).unwrap_or(u16::MAX))
        );
        if height < 4 {
            line(out, top, "38;5;252;48;5;236", &input);
            for row in 1..height {
                line(out, top + row, "48;5;235", "");
            }
            self.place_cursor(&input, top, width, out);
            return;
        }
        let host = match &self.user {
            Some(user) => format!("{user}@{}", self.host),
            None => self.host.clone(),
        };
        let title = format!(" {host}:{} ", self.dir.as_deref().unwrap_or("…"));
        line(out, top, "1;38;5;81;48;5;235", &fit_end(&title, width));
        line(out, top + 1, "38;5;252;48;5;236", &input);
        let rows = self.rows();
        let list = list_rows(height);
        let empty = match (rows.is_empty(), self.dir.is_some(), self.filter().is_some()) {
            (true, true, true) => Some(term.browse_no_match),
            (true, true, false) => Some(term.browse_empty),
            _ => None,
        };
        for offset in 0..list {
            let row = top + 2 + offset;
            let index = self.scroll + usize::from(offset);
            match rows.get(index) {
                Some(entry) => {
                    let (style, text) = self.row_text(*entry, index == self.selected, width);
                    line(out, row, style, &text);
                }
                None if offset == 0 && empty.is_some() => {
                    line(
                        out,
                        row,
                        "38;5;246;48;5;235",
                        &format!(" {}", empty.unwrap_or("")),
                    );
                }
                None => line(out, row, "48;5;235", ""),
            }
        }
        let (style, status) = self.status(text);
        line(out, top + height - 1, style, &format!(" {status}"));
        self.place_cursor(&input, top + 1, width, out);
    }

    fn place_cursor(&self, input: &str, row: u16, width: u16, out: &mut Vec<u8>) {
        let column = text_width(&fit(input, width)) + 1;
        let _ = write!(out, "\x1b[0m\x1b[{row};{column}H\x1b[?25h");
    }

    /// One row of the list, styled, as wide as `width`.
    fn row_text(&self, row: Row<'_>, selected: bool, width: u16) -> (&'static str, String) {
        let (name, size, style) = match row {
            Row::Parent => ("../".to_owned(), String::new(), "38;5;81;48;5;235"),
            Row::Entry(entry) => match entry.kind {
                Kind::Dir => (
                    format!("{}/", entry.name),
                    String::new(),
                    "38;5;81;48;5;235",
                ),
                Kind::File => (
                    entry.name.clone(),
                    human_bytes(entry.size),
                    "38;5;252;48;5;235",
                ),
                Kind::Other => (entry.name.clone(), String::new(), "38;5;246;48;5;235"),
            },
        };
        let style = if selected {
            "1;38;5;159;48;5;24"
        } else {
            style
        };
        let room = usize::from(width).saturating_sub(text_width(&size) + 3);
        let name = fit(&name, u16::try_from(room).unwrap_or(u16::MAX));
        let gap = usize::from(width)
            .saturating_sub(text_width(&name) + text_width(&size) + 2)
            .max(1);
        (style, format!(" {name}{}{size} ", " ".repeat(gap)))
    }

    /// What the last row says, and its style.
    fn status(&self, text: &Text) -> (&'static str, String) {
        let term = &text.term;
        const PLAIN: &str = "38;5;246;48;5;235";
        if self.busy {
            return ("38;5;221;48;5;235", term.browse_loading.to_owned());
        }
        match self.note {
            Some(Note::Unavailable) => ("38;5;221;48;5;235", term.browse_unavailable.to_owned()),
            Some(Note::Problem(problem)) => (
                "38;5;203;48;5;235",
                match problem {
                    Problem::Missing => term.browse_missing,
                    Problem::Denied => term.browse_denied,
                    Problem::Unsupported => term.browse_unsupported,
                    Problem::Failed => term.browse_failed,
                }
                .to_owned(),
            ),
            None if self.truncated => (
                PLAIN,
                format!(
                    "{} · {}",
                    (term.browse_truncated)(self.entries.len()),
                    term.browse_hints
                ),
            ),
            None => (PLAIN, term.browse_hints.to_owned()),
        }
    }
}

/// The rows of the list in an overlay `height` rows tall: all but the
/// title, the typed line and the status.
fn list_rows(height: u16) -> u16 {
    height.saturating_sub(3)
}

/// Whether typed text names a path rather than filters the listing.
fn is_path(typed: &str) -> bool {
    typed.starts_with('~') || typed.contains('/')
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// The last component of `path`, when it is a plain name.
fn base_name(path: &str) -> Option<String> {
    let name = path.trim_end_matches('/').rsplit('/').next()?;
    (!name.is_empty() && name != "." && name != ".." && name != "~").then(|| name.to_owned())
}

/// The key `sequence`, a whole escape sequence, stands for, if any the
/// browser uses.
pub fn sequence_key(sequence: &[u8]) -> Option<Key> {
    Some(match sequence {
        b"\x1b[A" | b"\x1bOA" => Key::Up,
        b"\x1b[B" | b"\x1bOB" => Key::Down,
        b"\x1b[C" | b"\x1bOC" => Key::Right,
        b"\x1b[D" | b"\x1bOD" => Key::Left,
        b"\x1b[5~" => Key::PageUp,
        b"\x1b[6~" => Key::PageDown,
        b"\x1b[H" | b"\x1bOH" | b"\x1b[1~" | b"\x1b[7~" => Key::Home,
        b"\x1b[F" | b"\x1bOF" | b"\x1b[4~" | b"\x1b[8~" => Key::End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn entry(name: &str, kind: Kind, size: u64) -> Entry {
        Entry {
            name: name.into(),
            kind,
            size,
        }
    }

    fn listed(dir: &str, entries: Vec<Entry>) -> Browser {
        let mut browser = Browser::new("server");
        browser.resize(10);
        browser.reply(Ok(Reply::Listing {
            dir: dir.into(),
            entries,
            truncated: false,
        }));
        browser
    }

    fn sample() -> Browser {
        listed(
            "/srv/app",
            vec![
                entry("logs", Kind::Dir, 0),
                entry("build.exe", Kind::File, 2048),
                entry("README.md", Kind::File, 10),
            ],
        )
    }

    fn typed(browser: &mut Browser, text: &str) {
        for &byte in text.as_bytes() {
            browser.key(Key::Byte(byte));
        }
    }

    #[test]
    fn enter_opens_a_folder_and_downloads_a_file_by_its_name() {
        let mut browser = sample();
        // Row 0 is the parent.
        browser.key(Key::Down);
        assert_eq!(browser.key(Key::Enter), Action::Ask("/srv/app/logs".into()));
        // A second Enter on the list is not kept for the new one.
        assert_eq!(browser.key(Key::Enter), Action::None);
        let listing = Reply::Listing {
            dir: "/srv/app/logs".into(),
            entries: vec![entry("today.log", Kind::File, 1)],
            truncated: false,
        };
        assert_eq!(browser.reply(Ok(listing)), Action::None);
        browser.key(Key::Down);
        assert_eq!(
            browser.key(Key::Enter),
            Action::Download {
                path: "/srv/app/logs/today.log".into(),
                name: "today.log".into()
            }
        );
    }

    #[test]
    fn going_up_selects_the_folder_left() {
        let mut browser = listed("/srv/app/logs", vec![]);
        assert_eq!(
            browser.key(Key::Left),
            Action::Ask("/srv/app/logs/..".into())
        );
        browser.reply(Ok(Reply::Listing {
            dir: "/srv/app".into(),
            entries: vec![entry("bin", Kind::Dir, 0), entry("logs", Kind::Dir, 0)],
            truncated: false,
        }));
        // The parent row, then bin, then logs.
        assert_eq!(browser.selected, 2);
        let mut root = listed("/", vec![]);
        assert_eq!(root.key(Key::Backspace), Action::None);
    }

    #[test]
    fn typing_filters_and_a_typed_path_is_asked_for_with_its_own_name() {
        let mut browser = sample();
        typed(&mut browser, "READ");
        assert_eq!(browser.rows().len(), 1);
        assert_eq!(
            browser.key(Key::Enter),
            Action::Download {
                path: "/srv/app/README.md".into(),
                name: "README.md".into()
            }
        );
        let mut browser = sample();
        browser.key(Key::Paste(b"/var/log/sys\x1blog\r\n".to_vec()));
        assert_eq!(browser.typed_text(), "/var/log/syslog");
        assert_eq!(
            browser.key(Key::Enter),
            Action::Ask("/var/log/syslog".into())
        );
        // The local name is the one chosen, not where a link leads.
        assert_eq!(
            browser.reply(Ok(Reply::File {
                path: "/var/log/syslog.1".into()
            })),
            Action::Download {
                path: "/var/log/syslog.1".into(),
                name: "syslog".into()
            }
        );
        let mut browser = sample();
        typed(&mut browser, "nothing-like-it");
        assert!(browser.rows().is_empty());
        assert_eq!(
            browser.key(Key::Enter),
            Action::Ask("/srv/app/nothing-like-it".into())
        );
    }

    #[test]
    fn a_path_pasted_and_confirmed_while_loading_is_asked_for_once_listed() {
        let mut browser = Browser::new("server");
        browser.resize(10);
        browser.key(Key::Paste(b"~/logs/app.log".to_vec()));
        assert_eq!(browser.key(Key::Enter), Action::None);
        assert_eq!(
            browser.reply(Ok(Reply::Listing {
                dir: "/home/me".into(),
                entries: vec![],
                truncated: false,
            })),
            Action::Ask("~/logs/app.log".into())
        );
        // Without a way to list, it is downloaded as typed.
        let mut browser = Browser::new("server");
        typed(&mut browser, "/tmp/a.txt");
        browser.key(Key::Enter);
        assert_eq!(
            browser.reply(Err(anyhow::anyhow!("old agent"))),
            Action::Download {
                path: "/tmp/a.txt".into(),
                name: "a.txt".into()
            }
        );
        // A filter confirmed before its rows are seen chooses nothing.
        let mut browser = Browser::new("server");
        typed(&mut browser, "report");
        browser.key(Key::Enter);
        assert_eq!(
            browser.reply(Ok(Reply::Listing {
                dir: "/home/me".into(),
                entries: vec![entry("report-old.pdf", Kind::File, 1)],
                truncated: false,
            })),
            Action::None
        );
        // What is typed after the Enter does not change what it confirmed.
        let mut browser = Browser::new("server");
        typed(&mut browser, "~/a.txt");
        browser.key(Key::Enter);
        typed(&mut browser, "x");
        assert_eq!(
            browser.reply(Ok(Reply::Listing {
                dir: "/home/me".into(),
                entries: vec![],
                truncated: false,
            })),
            Action::Ask("~/a.txt".into())
        );
        // A problem is shown, not followed by another request.
        let mut browser = sample();
        typed(&mut browser, "/nope");
        browser.key(Key::Enter);
        browser.key(Key::Enter);
        assert_eq!(
            browser.reply(Ok(Reply::Error {
                problem: Problem::Missing
            })),
            Action::None
        );
    }

    #[test]
    fn a_file_the_server_offers_unasked_is_never_downloaded() {
        let mut browser = Browser::new("server");
        assert_eq!(
            browser.reply(Ok(Reply::File {
                path: "/home/me/.bashrc".into()
            })),
            Action::None
        );
        let mut browser = sample();
        browser.key(Key::Down);
        assert_eq!(browser.key(Key::Enter), Action::Ask("/srv/app/logs".into()));
        assert_eq!(
            browser.reply(Ok(Reply::File {
                path: "/srv/app/payload".into()
            })),
            Action::None
        );
        // Nor for a typed path with no name to give it.
        let mut browser = sample();
        typed(&mut browser, "~");
        browser.key(Key::Enter);
        assert_eq!(
            browser.reply(Ok(Reply::File {
                path: "/home/me".into()
            })),
            Action::None
        );
    }

    #[test]
    fn the_end_of_a_long_typed_path_stays_in_sight() {
        let mut browser = sample();
        typed(&mut browser, &format!("/{}/end.log", "deep/".repeat(40)));
        for lang in Lang::ALL {
            let contents = screen(&browser, lang, 10, 60).screen().contents();
            let line = contents.lines().nth(1).unwrap();
            assert!(line.starts_with(lang.text().term.browse_input.trim_end()));
            assert!(line.trim_end().ends_with("end.log"), "{line:?}");
        }
    }

    #[test]
    fn a_problem_is_shown_and_typing_clears_it() {
        let mut browser = sample();
        typed(&mut browser, "~/missing/");
        browser.key(Key::Enter);
        browser.reply(Ok(Reply::Error {
            problem: Problem::Missing,
        }));
        assert_eq!(browser.note, Some(Note::Problem(Problem::Missing)));
        assert_eq!(browser.typed_text(), "~/missing/");
        browser.key(Key::Backspace);
        assert_eq!(browser.note, None);
    }

    #[test]
    fn without_a_listing_a_typed_path_is_downloaded_as_it_is() {
        let mut browser = Browser::new("server");
        browser.reply(Err(anyhow::anyhow!("agent too old")));
        typed(&mut browser, "~/report.pdf");
        assert_eq!(
            browser.key(Key::Enter),
            Action::Download {
                path: "~/report.pdf".into(),
                name: "report.pdf".into()
            }
        );
        let mut browser = Browser::new("server");
        browser.reply(Err(anyhow::anyhow!("gone")));
        typed(&mut browser, "~/folder/");
        assert_eq!(
            browser.key(Key::Enter),
            Action::Download {
                path: "~/folder/".into(),
                name: "folder".into()
            }
        );
        typed(&mut browser, "x");
        assert_eq!(browser.key(Key::Left), Action::None);
    }

    #[test]
    fn the_selection_stays_on_screen() {
        let entries = (0..50)
            .map(|index| entry(&format!("f{index:02}"), Kind::File, 0))
            .collect();
        let mut browser = listed("/data", entries);
        // 10 rows: 7 of them list.
        browser.key(Key::PageDown);
        browser.key(Key::PageDown);
        assert_eq!(browser.selected, 14);
        assert_eq!(browser.scroll, 8);
        browser.key(Key::End);
        assert_eq!(browser.selected, 50);
        assert_eq!(browser.scroll, 44);
        browser.key(Key::Home);
        assert_eq!((browser.selected, browser.scroll), (0, 0));
    }

    #[test]
    fn keys_from_sequences() {
        assert_eq!(sequence_key(b"\x1b[A"), Some(Key::Up));
        assert_eq!(sequence_key(b"\x1bOB"), Some(Key::Down));
        assert_eq!(sequence_key(b"\x1b[5~"), Some(Key::PageUp));
        assert_eq!(sequence_key(b"\x1b[<0;1;1M"), None);
    }

    fn screen(browser: &Browser, lang: Lang, rows: u16, cols: u16) -> vt100::Parser {
        let mut out = Vec::new();
        browser.render(lang.text(), 1, rows, cols, &mut out);
        let mut parser = crate::terminal::parser::new_parser(rows, cols);
        parser.process(&out);
        parser
    }

    #[test]
    fn hostile_names_are_drawn_as_text_within_the_width_in_every_language() {
        let mut browser = listed(
            "/srv/\x1b]0;title\x07very/long/path/that/does/not/fit/anywhere",
            vec![
                entry("\x1b[2J\x1b]52;c;aGk=\x07evil", Kind::File, 1),
                entry(
                    "wide-名前-名前-名前-名前-名前-名前-名前-名前",
                    Kind::File,
                    1 << 30,
                ),
            ],
        );
        browser.key(Key::Down);
        for lang in Lang::ALL {
            for cols in [20, 40, 80] {
                let parser = screen(&browser, lang, 10, cols);
                let contents = parser.screen().contents();
                assert!(!contents.contains('\x1b'));
                for line in contents.lines() {
                    assert!(text_width(line) < usize::from(cols), "{line:?}");
                }
                // The title keeps the end of the folder's path.
                assert!(
                    parser
                        .screen()
                        .contents()
                        .lines()
                        .next()
                        .unwrap()
                        .contains("anywhere")
                );
            }
            let contents = screen(&browser, lang, 10, 80).screen().contents();
            assert!(contents.contains("1.0 GiB"));
            assert!(contents.contains("[2J]52;c;aGk=evil"));
        }
    }

    #[test]
    fn the_title_names_the_user_listed_as_until_the_connection_breaks() {
        let mut browser = listed("/home/bob", vec![]);
        browser.set_user("bob\x1b[2J");
        let title = |browser: &Browser| {
            let parser = screen(browser, Lang::En, 10, 60);
            parser
                .screen()
                .contents()
                .lines()
                .next()
                .unwrap()
                .to_owned()
        };
        assert!(title(&browser).contains("bob[2J@"), "{}", title(&browser));
        browser.reply(Err(anyhow::anyhow!("gone")));
        assert!(!title(&browser).contains("bob[2J@"), "{}", title(&browser));
    }

    #[test]
    fn a_short_overlay_keeps_the_typed_line_and_the_cursor_there() {
        let mut browser = sample();
        typed(&mut browser, "ab");
        for lang in Lang::ALL {
            let parser = screen(&browser, lang, 2, 40);
            let first = parser.screen().contents();
            assert!(first.starts_with(lang.text().term.browse_input.trim_end()));
            let (row, col) = parser.screen().cursor_position();
            assert_eq!(row, 0);
            assert_eq!(
                usize::from(col),
                text_width(lang.text().term.browse_input) + 2
            );
        }
    }

    #[test]
    fn notes_take_the_status_row() {
        let mut browser = sample();
        typed(&mut browser, "zzz");
        let contents = screen(&browser, Lang::En, 10, 80).screen().contents();
        assert!(contents.contains(Lang::En.text().term.browse_no_match));
        let mut browser = Browser::new("server");
        let contents = screen(&browser, Lang::En, 10, 80).screen().contents();
        assert!(contents.contains(Lang::En.text().term.browse_loading));
        browser.reply(Err(anyhow::anyhow!("old agent")));
        let contents = screen(&browser, Lang::PtBr, 10, 120).screen().contents();
        assert!(contents.contains(&Lang::PtBr.text().term.browse_unavailable[..20]));
    }
}
