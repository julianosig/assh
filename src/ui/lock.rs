//! The lock view: what the interface shows, and the only thing it accepts,
//! once nobody has typed for the configured time.
//!
//! Tunnels and sessions keep running behind it. Nothing typed here can reach
//! them: the view owns every key until a password opens the vault again.

use crate::{
    i18n::Text,
    terminal::async_io::{Task, changed},
    vault::{Key, file::VaultFile},
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Flex, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};
use tokio::sync::oneshot;
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroizing;

/// The name drawn above the box when there is room, in half blocks: two
/// rows, each letter doubled in width for weight. It is the brand, so it is
/// not translated. The A is the first [`A_WIDTH`] columns, which is how it gets
/// its own colour.
const WORDMARK: [&str; 2] = ["▄▄▀▀██  ██▀▀  ██▀▀  ██  ██", "██▀▀██  ▄▄██  ▄▄██  ██▀▀██"];
const A_WIDTH: usize = 6;
/// The A's blue: 39 in the 256-colour palette (#00afff), near the site's
/// accent and shown by terminals without true colour, such as Terminal.app.
const BLUE: Color = Color::Indexed(39);

/// Columns the wordmark needs: its rows plus a column of margin each side.
fn wordmark_width() -> u16 {
    WORDMARK.iter().map(|row| row.width()).max().unwrap_or(0) as u16 + 2
}

/// The wordmark as lines: the A blue, SSH in the terminal's own text colour,
/// so it is white on a dark background and black on a light one, whatever
/// colour is drawn under it.
pub(super) fn wordmark() -> Vec<Line<'static>> {
    styled(&WORDMARK, A_WIDTH)
}

/// The same name about a third narrower, for the top of the dashboard: one
/// column a pixel instead of two, the A and the H keeping a wider middle.
/// It cannot be shorter: each letter is four half-block pixels tall.
const SMALL_WORDMARK: [&str; 2] = ["▄▀▀█ █▀▀ █▀▀ █  █", "█▀▀█ ▄▄█ ▄▄█ █▀▀█"];
const SMALL_A_WIDTH: usize = 4;

/// The narrower wordmark, coloured alike.
/// After it, on its second row, `word` in plain text: on the letters'
/// baseline, in the terminal's own colour.
pub(super) fn small_wordmark(word: &str) -> Vec<Line<'static>> {
    let mut lines = styled(&SMALL_WORDMARK, SMALL_A_WIDTH);
    if let Some(last) = lines.last_mut() {
        last.spans.push(Span::styled(
            format!("  {word}"),
            Style::default().fg(Color::Reset),
        ));
    }
    lines
}

fn styled(rows: &[&'static str], a_width: usize) -> Vec<Line<'static>> {
    let a = Style::default().fg(BLUE).add_modifier(Modifier::BOLD);
    let ssh = Style::default()
        .fg(Color::Reset)
        .add_modifier(Modifier::BOLD);
    rows.iter()
        .map(|row| {
            let split = row
                .char_indices()
                .nth(a_width)
                .map_or(row.len(), |(at, _)| at);
            Line::from(vec![
                Span::styled(&row[..split], a),
                Span::styled(&row[split..], ssh),
            ])
        })
        .collect()
}

/// The narrower wordmark for a plain terminal, before the dashboard exists:
/// the dashboard's rows with the same margin and colours, then a blank line.
pub(crate) fn wordmark_ansi(word: &str) -> String {
    let mut out = String::new();
    for (i, row) in SMALL_WORDMARK.iter().enumerate() {
        let split = row
            .char_indices()
            .nth(SMALL_A_WIDTH)
            .map_or(row.len(), |(at, _)| at);
        // The word on the second row, as on the dashboard.
        let after = if i + 1 == SMALL_WORDMARK.len() {
            format!("  {word}")
        } else {
            String::new()
        };
        out.push_str(&format!(
            " \x1b[1;38;5;39m{}\x1b[0;1m{}\x1b[0m{after}\n",
            &row[..split],
            &row[split..]
        ));
    }
    out.push('\n');
    out
}

#[derive(Default)]
pub(super) struct Lock {
    /// The person asked for a backup, which needs the password; nobody was
    /// away, so they may change their mind. An idle lock cannot be left.
    pub cancellable: bool,
    input: Zeroizing<String>,
    /// What went wrong with the last attempt, already in the user's language.
    problem: Option<String>,
    checking: Option<Check>,
}

struct Check {
    result: oneshot::Receiver<Result<Option<Key>>>,
    _task: Task<()>,
}

/// What a key did to the lock view.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    Nothing,
    /// The person asked to leave assh instead of unlocking it.
    Quit,
    /// The person gave up on what the password was asked for.
    Cancel,
}

impl Lock {
    /// A password prompt for a backup the person asked for.
    pub fn for_backup() -> Self {
        Self {
            cancellable: true,
            ..Self::default()
        }
    }

    /// Handles one key. `vault` is asked for only when a password is
    /// submitted; checking it runs off the async runtime.
    pub fn key(&mut self, key: KeyEvent, vault: impl FnOnce() -> Option<VaultFile>) -> Pressed {
        if key.kind == KeyEventKind::Release {
            return Pressed::Nothing;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if control => return Pressed::Quit,
            KeyCode::Esc if self.cancellable => return Pressed::Cancel,
            // One check at a time: a held Enter must not queue derivations.
            _ if self.checking.is_some() => {}
            KeyCode::Enter if !self.input.is_empty() => {
                let password = std::mem::take(&mut self.input);
                self.problem = None;
                if let Some(vault) = vault() {
                    self.checking = Some(check(vault, password));
                }
            }
            KeyCode::Char('u') if control => self.input.clear(),
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(c) if !control => self.input.push(c),
            _ => {}
        }
        Pressed::Nothing
    }

    /// A paste goes into the password field, for password managers; like
    /// every other input here, it goes nowhere else.
    /// Whether a password is being checked.
    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn paste(&mut self, text: &str) {
        if self.checking.is_none() {
            self.input.extend(text.chars().filter(|c| !c.is_control()));
        }
    }

    /// The local key once a submitted password has opened the vault. A wrong
    /// password, or a failure to check it, stays in the view as a message.
    pub fn poll(&mut self, text: &Text) -> Option<Key> {
        let check = self.checking.as_mut()?;
        let result = match check.result.try_recv() {
            Ok(result) => result,
            Err(oneshot::error::TryRecvError::Empty) => return None,
            Err(oneshot::error::TryRecvError::Closed) => Ok(None),
        };
        self.checking = None;
        match result {
            Ok(Some(key)) => return Some(key),
            Ok(None) => self.problem = Some(text.access.wrong.into()),
            Err(error) => self.problem = Some(error.to_string()),
        }
        None
    }

    pub fn draw(&self, text: &Text, frame: &mut Frame) {
        let area = frame.area();
        frame.render_widget(Clear, area);
        let dim = Style::default().fg(Color::DarkGray);
        let field = if self.checking.is_some() {
            Span::styled(text.lock.checking, dim)
        } else {
            // The length is shown, never the characters.
            Span::raw("•".repeat(self.input.chars().count().min(48)))
        };
        let (title, reason, enter, leave, leave_key) = if self.cancellable {
            (
                text.lock.backup_title,
                text.lock.backup_reason,
                text.keys.backup,
                text.keys.cancel,
                "Esc",
            )
        } else {
            (
                text.lock.title,
                text.lock.still_running,
                text.keys.unlock,
                text.keys.quit,
                "Ctrl+C",
            )
        };
        let mut lines = vec![
            Line::from(Span::styled(reason, dim)),
            Line::default(),
            Line::from(vec![Span::raw(text.access.password), field]),
            Line::from(Span::styled(
                self.problem.clone().unwrap_or_default(),
                Style::default().fg(Color::Red),
            )),
            Line::from(vec![
                Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {enter}   "), dim),
                Span::styled(leave_key, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {leave}"), dim),
            ]),
        ];
        // Short terminals keep the password line above all; the others get
        // the title on top, with no box around any of it.
        if area.height < 7 {
            lines = vec![lines.swap_remove(2)];
        } else {
            lines.insert(
                0,
                Line::from(Span::styled(
                    title,
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                )),
            );
        }
        let height = lines.len() as u16;
        // The wordmark and a blank row go above the text only when all of it
        // fits; a smaller terminal keeps exactly the text.
        let banner = WORDMARK.len() as u16 + 1;
        let room = area.height >= height + banner && area.width >= wordmark_width();
        let row = if room {
            let [mark, _, row] = Layout::vertical([
                Constraint::Length(WORDMARK.len() as u16),
                Constraint::Length(1),
                Constraint::Length(height),
            ])
            .flex(Flex::Center)
            .areas(area);
            frame.render_widget(
                Paragraph::new(wordmark()).alignment(Alignment::Center),
                mark,
            );
            row
        } else {
            let [row] = Layout::vertical([Constraint::Length(height.min(area.height))])
                .flex(Flex::Center)
                .areas(area);
            row
        };
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), row);
    }
}

/// Checks `password` against `vault` on the blocking pool.
fn check(vault: VaultFile, password: Zeroizing<String>) -> Check {
    let (send, result) = oneshot::channel();
    let task = tokio::spawn(async move {
        let outcome = tokio::task::spawn_blocking(move || vault.unlock(&password))
            .await
            .unwrap_or_else(|error| Err(error.into()));
        let _ = send.send(outcome);
        changed();
    });
    Check {
        result,
        _task: Task(task),
    }
}

/// A lock whose password is being checked, for as long as the runtime it
/// was made on runs.
#[cfg(test)]
pub(super) fn checking() -> Lock {
    let (send, result) = oneshot::channel();
    let task = tokio::spawn(async move {
        std::future::pending::<()>().await;
        drop(send);
    });
    Lock {
        checking: Some(Check {
            result,
            _task: Task(task),
        }),
        ..Lock::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        i18n::Lang,
        state::{TEST_PASSWORD, test_vault},
    };
    use ratatui::{Terminal, backend::TestBackend};

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn control(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    fn typed(lock: &mut Lock, text: &str) {
        for c in text.chars() {
            assert_eq!(lock.key(press(KeyCode::Char(c)), || None), Pressed::Nothing);
        }
    }
    fn screen(lock: &Lock, lang: Lang, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| lock.draw(lang.text(), frame))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    async fn settle(lock: &mut Lock) -> Option<Key> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while lock.checking.is_some() {
            if let Some(key) = lock.poll(Lang::En.text()) {
                return Some(key);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the check never ended"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        None
    }

    #[test]
    fn editing_keys_change_only_the_password_field() {
        let mut lock = Lock::default();
        typed(&mut lock, "abcd");
        lock.key(press(KeyCode::Backspace), || None);
        assert_eq!(&**lock.input, "abc");
        lock.paste("de\nf\x1b");
        assert_eq!(&**lock.input, "abcdef");
        lock.key(control('u'), || None);
        assert_eq!(&**lock.input, "");
        // Enter on an empty field checks nothing.
        lock.key(press(KeyCode::Enter), || panic!("no password to check"));
        assert!(lock.checking.is_none());
        // Keys the dashboard acts on are plain characters here.
        typed(&mut lock, "q1 l");
        assert_eq!(&**lock.input, "q1 l");
        assert_eq!(lock.key(control('c'), || None), Pressed::Quit);
    }

    #[tokio::test]
    async fn only_the_right_password_yields_the_key() {
        let (vault, local) = test_vault();
        let mut lock = Lock::default();
        typed(&mut lock, "not the password of tests");
        lock.key(press(KeyCode::Enter), || Some(vault.clone()));
        assert!(lock.input.is_empty(), "a submitted password is not kept");
        // While the check runs, typing is ignored and nothing else starts.
        typed(&mut lock, "x");
        lock.paste("y");
        lock.key(press(KeyCode::Enter), || panic!("a second check started"));
        assert!(lock.input.is_empty());
        assert!(settle(&mut lock).await.is_none());
        assert_eq!(lock.problem.as_deref(), Some("Wrong password"));

        typed(&mut lock, TEST_PASSWORD);
        lock.key(press(KeyCode::Enter), || Some(vault));
        assert!(lock.problem.is_none());
        let key = settle(&mut lock).await.expect("the vault did not open");
        assert_eq!(key.expose(), local.expose());
    }

    #[test]
    fn the_view_fits_every_size_in_every_language_and_hides_the_password() {
        for lang in Lang::ALL {
            let text = lang.text();
            let mut lock = Lock::default();
            typed(&mut lock, "hunter2 secret");
            lock.problem = Some(text.access.wrong.into());
            for (width, height) in [(120, 30), (60, 20), (40, 14), (30, 6), (20, 3)] {
                let screen = screen(&lock, lang, width, height);
                assert!(!screen.contains("hunter2"), "{lang:?} {width}x{height}");
                assert!(!screen.contains("secret"));
                if width >= 60 {
                    for expected in [
                        text.lock.title,
                        text.lock.still_running,
                        text.access.password.trim_end(),
                        text.access.wrong,
                        text.keys.unlock,
                        "•••••••••••••• ",
                    ] {
                        assert!(
                            screen.contains(expected),
                            "{lang:?} {width}x{height}: {expected:?} in\n{screen}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_password_asked_for_a_backup_can_be_declined_and_says_what_it_is_for() {
        let mut idle = Lock::default();
        assert_eq!(idle.key(press(KeyCode::Esc), || None), Pressed::Nothing);
        let mut backup = Lock::for_backup();
        typed(&mut backup, "half a password");
        assert_eq!(backup.key(press(KeyCode::Esc), || None), Pressed::Cancel);
        for lang in Lang::ALL {
            let text = lang.text();
            let screen = screen(&backup, lang, 80, 24);
            for expected in [
                text.lock.backup_title,
                text.lock.backup_reason,
                text.keys.backup,
                text.keys.cancel,
                "Esc",
            ] {
                assert!(
                    screen.contains(expected),
                    "{lang:?}: {expected:?}\n{screen}"
                );
            }
            assert!(!screen.contains(text.lock.title), "{screen}");
            assert!(!screen.contains("half a password"));
        }
    }

    /// Where the wordmark starts on screen, if it is drawn.
    fn wordmark_at(lock: &Lock, lang: Lang, width: u16, height: u16) -> Option<(u16, u16)> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| lock.draw(lang.text(), frame))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let rows: Vec<String> = (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect();
        let top = rows.iter().position(|row| row.contains(WORDMARK[0]))?;
        for (i, line) in WORDMARK.iter().enumerate() {
            assert!(rows[top + i].contains(line), "{lang:?} {width}x{height}");
        }
        // One blank row, then the title.
        let text = lang.text();
        let title = if lock.cancellable {
            text.lock.backup_title
        } else {
            text.lock.title
        };
        assert_eq!(rows[top + WORDMARK.len()].trim(), "");
        // Below 7 rows only the password line is left to follow it.
        let first = &rows[top + WORDMARK.len() + 1];
        if height < 7 {
            assert!(first.contains(text.access.password.trim_end()), "{first}");
        } else {
            assert_eq!(first.trim(), title);
        }
        // Both rows are as wide and start with a letter, so the first says
        // where the wordmark begins.
        let left = rows[top].chars().take_while(|&c| c == ' ').count() as u16;
        // The A is blue and SSH in the terminal's text colour, all bold.
        let width = WORDMARK[0].width() as u16;
        for i in 0..WORDMARK.len() as u16 {
            let y = top as u16 + i;
            for x in (left..left + width).filter(|&x| buffer[(x, y)].symbol() != " ") {
                let want = if x < left + A_WIDTH as u16 {
                    BLUE
                } else {
                    Color::Reset
                };
                assert_eq!(buffer[(x, y)].fg, want, "{x},{y}");
                assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
            }
        }
        Some((left, top as u16))
    }

    #[test]
    fn the_name_sits_above_the_text_only_when_all_of_it_fits() {
        assert!(
            WORDMARK
                .iter()
                .all(|row| row.width() == WORDMARK[0].width())
        );
        assert_eq!(wordmark_width(), 28);
        for lang in Lang::ALL {
            for lock in [Lock::default(), Lock::for_backup()] {
                let tall = lock_height(&lock, lang) + WORDMARK.len() as u16 + 1;
                for (width, height) in [(120, 30), (80, 24), (28, tall), (28, 4), (28, 5), (28, 6)]
                {
                    assert!(
                        wordmark_at(&lock, lang, width, height).is_some(),
                        "{lang:?} {width}x{height}"
                    );
                }
                for (width, height) in [(27, tall), (28, tall - 1), (40, 3)] {
                    assert_eq!(
                        wordmark_at(&lock, lang, width, height),
                        None,
                        "{lang:?} {width}x{height}"
                    );
                }
            }
        }
    }

    /// Rows of the text alone: from the title to the keys.
    #[test]
    fn the_plain_wordmark_matches_the_dashboards() {
        let text = wordmark_ansi("workspace");
        let rows: Vec<&str> = text.split('\n').collect();
        // Two rows, a blank line, and nothing after it.
        assert_eq!(rows.len(), 4, "{text:?}");
        assert!(rows[1].ends_with("\x1b[0m  workspace") && !rows[0].contains("workspace"));
        assert_eq!((rows[2], rows[3]), ("", ""));
        for (row, mark) in rows.iter().zip(SMALL_WORDMARK) {
            // A column of margin, the A blue, SSH in the terminal's colour,
            // and the colours reset before the line ends.
            assert!(row.starts_with(" \x1b[1;38;5;39m"), "{row:?}");
            // The word follows the reset on the second row only.
            let row = row.strip_suffix("  workspace").unwrap_or(row);
            assert!(row.ends_with("\x1b[0m"), "{row:?}");
            let glyphs: String = row
                .replace("\x1b[1;38;5;39m", "")
                .replace("\x1b[0;1m", "")
                .replace("\x1b[0m", "");
            assert_eq!(glyphs, format!(" {mark}"));
        }
    }

    fn lock_height(lock: &Lock, lang: Lang) -> u16 {
        let text = lang.text();
        let title = if lock.cancellable {
            text.lock.backup_title
        } else {
            text.lock.title
        };
        let screen = screen(lock, lang, 120, 30);
        let rows: Vec<&str> = screen.lines().collect();
        let top = rows.iter().position(|row| row.trim() == title).unwrap();
        let bottom = rows.iter().position(|row| row.contains("Enter")).unwrap();
        (bottom - top + 1) as u16
    }

    #[test]
    fn the_lock_is_text_alone_with_its_title_on_top() {
        for lang in Lang::ALL {
            let text = lang.text();
            for (lock, title) in [
                (Lock::default(), text.lock.title),
                (Lock::for_backup(), text.lock.backup_title),
            ] {
                for (width, height) in [
                    (120, 30),
                    (60, 20),
                    (60, 7),
                    (40, 14),
                    (30, 7),
                    (30, 6),
                    (20, 3),
                ] {
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|frame| lock.draw(text, frame)).unwrap();
                    let buffer = terminal.backend().buffer().clone();
                    let rows: Vec<String> = (0..height)
                        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
                        .collect();
                    let all = rows.join("\n");
                    for border in ['┌', '┐', '└', '┘', '│', '─'] {
                        assert!(!all.contains(border), "{lang:?} {width}x{height}:\n{all}");
                    }
                    let password = rows
                        .iter()
                        .position(|row| row.contains(text.access.password.trim_end()))
                        .unwrap_or_else(|| panic!("{lang:?} {width}x{height}:\n{all}"));
                    if height < 7 {
                        // Only the password line, under the name if it fits.
                        let shown = rows
                            .iter()
                            .filter(|row| !row.trim().is_empty())
                            .filter(|row| !WORDMARK.iter().any(|mark| row.contains(mark)))
                            .count();
                        assert_eq!(shown, 1, "{lang:?} {width}x{height}:\n{all}");
                        continue;
                    }
                    // Everything else is there too, from 7 rows up.
                    let (reason, enter, leave, key) = if lock.cancellable {
                        (
                            text.lock.backup_reason,
                            text.keys.backup,
                            text.keys.cancel,
                            "Esc",
                        )
                    } else {
                        (
                            text.lock.still_running,
                            text.keys.unlock,
                            text.keys.quit,
                            "Ctrl+C",
                        )
                    };
                    if width >= 60 {
                        for expected in [reason, enter, leave, key, "Enter"] {
                            assert!(
                                all.contains(expected),
                                "{lang:?} {width}x{height}: {expected}"
                            );
                        }
                    }
                    // The title, bold yellow and centred, three rows above
                    // the password.
                    let y = password - 3;
                    let row = &rows[y];
                    assert_eq!(row.trim(), title, "{lang:?} {width}x{height}");
                    let left = row.chars().take_while(|&c| c == ' ').count();
                    let right = row.chars().count() - left - title.width();
                    assert!(left.abs_diff(right) <= 1, "{lang:?} {width}: {row:?}");
                    let cell = &buffer[(left as u16, y as u16)];
                    assert_eq!(cell.fg, Color::Yellow);
                    assert!(cell.modifier.contains(Modifier::BOLD));
                }
            }
        }
    }

    #[test]
    fn nothing_of_the_dashboard_shows_through() {
        // Whatever was on screen is cleared, not just covered in the middle.
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let filler = "prod-database ".repeat(200);
                frame.render_widget(
                    Paragraph::new(filler).wrap(ratatui::widgets::Wrap { trim: false }),
                    frame.area(),
                );
            })
            .unwrap();
        terminal
            .draw(|frame| Lock::default().draw(Lang::En.text(), frame))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let all: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(!all.contains("prod"), "{all}");
    }
}
