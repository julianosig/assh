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
    widgets::{Block, Borders, Clear, Paragraph},
};
use tokio::sync::oneshot;
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroizing;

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
        // Narrow or short terminals keep the password line above all.
        if area.height < 7 {
            lines = vec![lines.swap_remove(2)];
        }
        let width = lines
            .iter()
            .map(|line| line.to_string().width())
            .max()
            .unwrap_or(0)
            .max(title.width() + 4) as u16
            + 4;
        let height = lines.len() as u16 + 2;
        let [row] = Layout::vertical([Constraint::Length(height.min(area.height))])
            .flex(Flex::Center)
            .areas(area);
        let [cell] = Layout::horizontal([Constraint::Length(width.min(area.width))])
            .flex(Flex::Center)
            .areas(row);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .title(Span::styled(
                format!(" {title} "),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ))
            .title_alignment(Alignment::Center);
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .block(block),
            cell,
        );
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
