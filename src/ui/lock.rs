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
/// the dashboard's rows with the same margin and colours. `inline` ends it
/// beside the second row, two columns on, for a prompt to follow where the
/// dashboard has its word; otherwise a blank line follows it.
pub(crate) fn wordmark_ansi(inline: bool) -> String {
    let rows: Vec<String> = SMALL_WORDMARK
        .iter()
        .map(|row| {
            let split = row
                .char_indices()
                .nth(SMALL_A_WIDTH)
                .map_or(row.len(), |(at, _)| at);
            format!(
                " \x1b[1;38;5;39m{}\x1b[0;1m{}\x1b[0m",
                &row[..split],
                &row[split..]
            )
        })
        .collect();
    if inline {
        format!("{}  ", rows.join("\n"))
    } else {
        format!("{}\n\n", rows.join("\n"))
    }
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
        let (title, prompt, short, enter, leave, leave_key) = if self.cancellable {
            (
                Some(text.lock.backup_title),
                text.lock.backup_reason,
                text.lock.backup_short,
                text.keys.backup,
                text.keys.cancel,
                "Esc",
            )
        } else {
            (
                None,
                text.lock.type_password,
                text.lock.type_password_short,
                text.keys.unlock,
                text.keys.quit,
                "Ctrl+C",
            )
        };
        // One line says what to do and that typing shows nothing: no field,
        // not even the password's length. A narrow window gets it short.
        let instruction = if self.checking.is_some() {
            Span::styled(text.lock.checking, dim)
        } else if prompt.width() <= usize::from(area.width) {
            Span::raw(prompt)
        } else {
            Span::raw(short)
        };
        let mut lines = vec![
            Line::from(instruction),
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
        // Short terminals keep the instruction alone; a backup's password
        // says what it is for in a title above it.
        if area.height < 7 {
            lines.truncate(1);
        } else if let Some(title) = title {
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

    /// What the lock asks, as the screen shows it at `width`: the whole
    /// instruction, or its short form when the window is narrower.
    fn instruction(lock: &Lock, text: &Text, width: u16) -> &'static str {
        let (full, short) = if lock.cancellable {
            (text.lock.backup_reason, text.lock.backup_short)
        } else {
            (text.lock.type_password, text.lock.type_password_short)
        };
        if full.width() <= usize::from(width) {
            full
        } else {
            short
        }
    }

    #[test]
    fn the_view_fits_every_size_in_every_language_and_hides_the_password() {
        for lang in Lang::ALL {
            let text = lang.text();
            for mut lock in [Lock::default(), Lock::for_backup()] {
                typed(&mut lock, "hunter2 secret");
                lock.problem = Some(text.access.wrong.into());
                for (width, height) in [(120, 30), (60, 20), (40, 14), (30, 6), (20, 3)] {
                    let screen = screen(&lock, lang, width, height);
                    // Nothing typed shows, not even how much of it.
                    assert!(!screen.contains("hunter2"), "{lang:?} {width}x{height}");
                    assert!(!screen.contains("secret") && !screen.contains('•'));
                    // The instruction is whole, in its long or short form.
                    let asked = instruction(&lock, text, width);
                    assert!(
                        screen.contains(asked),
                        "{lang:?} {width}x{height}: {asked:?} in\n{screen}"
                    );
                    if width >= 60 && height >= 7 {
                        for expected in [text.access.wrong, "Enter"] {
                            assert!(screen.contains(expected), "{lang:?} {width}x{height}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn checking_the_password_takes_the_instructions_place() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = rt.enter();
        for lang in Lang::ALL {
            let text = lang.text();
            let lock = checking();
            for (width, height) in [(80, 24), (30, 6)] {
                let screen = screen(&lock, lang, width, height);
                assert!(screen.contains(text.lock.checking), "{lang:?}\n{screen}");
                assert!(!screen.contains(text.lock.type_password));
                assert!(!screen.contains(text.lock.type_password_short));
                assert_eq!(screen.contains(text.keys.unlock), height >= 7);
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
            assert!(!screen.contains(text.lock.type_password), "{screen}");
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
        // One blank row, then the backup's title, or the instruction.
        let text = lang.text();
        assert_eq!(rows[top + WORDMARK.len()].trim(), "");
        let first = &rows[top + WORDMARK.len() + 1];
        if lock.cancellable && height >= 7 {
            assert_eq!(first.trim(), text.lock.backup_title);
        } else {
            assert_eq!(first.trim(), instruction(lock, text, width), "{first}");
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
                // The text and the name with a blank row between them fit
                // in seven rows; under seven, the instruction alone does
                // from four.
                let tall = lock_height(&lock, lang) + WORDMARK.len() as u16 + 1;
                assert!(tall <= 7, "{tall}");
                for (width, height) in [(120, 30), (80, 24), (28, 7), (28, 4), (28, 5), (28, 6)] {
                    assert!(
                        wordmark_at(&lock, lang, width, height).is_some(),
                        "{lang:?} {width}x{height}"
                    );
                }
                for (width, height) in [(27, 30), (27, 7), (40, 3)] {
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
        // Inline, the cursor stays two columns past the second row.
        let inline = wordmark_ansi(true);
        assert!(inline.ends_with("\x1b[0m  ") && inline.matches('\n').count() == 1);
        let text = wordmark_ansi(false);
        assert_eq!(text, format!("{}\n\n", inline.trim_end_matches(' ')));
        let rows: Vec<&str> = text.split('\n').collect();
        // Two rows, a blank line, and nothing after it.
        assert_eq!(rows.len(), 4, "{text:?}");
        assert_eq!((rows[2], rows[3]), ("", ""));
        for (row, mark) in rows.iter().zip(SMALL_WORDMARK) {
            // A column of margin, the A blue, SSH in the terminal's colour,
            // and the colours reset before the line ends.
            assert!(row.starts_with(" \x1b[1;38;5;39m"), "{row:?}");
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
        let first = if lock.cancellable {
            text.lock.backup_title
        } else {
            text.lock.type_password
        };
        let screen = screen(lock, lang, 120, 30);
        let rows: Vec<&str> = screen.lines().collect();
        let top = rows.iter().position(|row| row.trim() == first).unwrap();
        let bottom = rows.iter().position(|row| row.contains("Enter")).unwrap();
        (bottom - top + 1) as u16
    }

    #[test]
    fn the_lock_is_text_alone_and_only_a_backup_has_a_title() {
        for lang in Lang::ALL {
            let text = lang.text();
            for lock in [Lock::default(), Lock::for_backup()] {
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
                    // No "locked" word and no password field.
                    assert!(!all.contains(text.access.password.trim_end()), "{all}");
                    let asked = instruction(&lock, text, width);
                    let y = rows
                        .iter()
                        .position(|row| row.contains(asked))
                        .unwrap_or_else(|| panic!("{lang:?} {width}x{height}:\n{all}"));
                    if height < 7 {
                        // Only the instruction, under the name if it fits.
                        let shown = rows
                            .iter()
                            .filter(|row| !row.trim().is_empty())
                            .filter(|row| !WORDMARK.iter().any(|mark| row.contains(mark)))
                            .count();
                        assert_eq!(shown, 1, "{lang:?} {width}x{height}:\n{all}");
                        continue;
                    }
                    // The keys two rows under it, from 7 rows up.
                    let (enter, leave, key) = if lock.cancellable {
                        (text.keys.backup, text.keys.cancel, "Esc")
                    } else {
                        (text.keys.unlock, text.keys.quit, "Ctrl+C")
                    };
                    let keys = &rows[y + 2];
                    for expected in ["Enter", key] {
                        assert!(keys.contains(expected), "{lang:?} {width}x{height}: {keys}");
                    }
                    if width >= 60 {
                        assert!(keys.contains(enter) && keys.contains(leave), "{keys}");
                    }
                    // A backup's title, bold yellow and centred, right above
                    // the instruction; the lock has none.
                    let above = &rows[y - 1];
                    if !lock.cancellable {
                        assert!(
                            above.trim().is_empty() || WORDMARK.iter().any(|m| above.contains(m)),
                            "{lang:?} {width}x{height}: {above:?}"
                        );
                        continue;
                    }
                    let title = text.lock.backup_title;
                    assert_eq!(above.trim(), title, "{lang:?} {width}x{height}");
                    let left = above.chars().take_while(|&c| c == ' ').count();
                    let right = above.chars().count() - left - title.width();
                    assert!(left.abs_diff(right) <= 1, "{lang:?} {width}: {above:?}");
                    let cell = &buffer[(left as u16, (y - 1) as u16)];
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
