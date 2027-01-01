//! The box the file browser shows when the tab runs as another user than
//! the one SSH logged in as and becoming that user needs something: the
//! login user's sudo password, or, when it cannot be done, why the list
//! shows the login user's files instead.
use crate::{
    i18n::Text,
    terminal::{
        footer::{fit, text_width},
        progress::{Rect, framed, padded},
    },
};
use zeroize::Zeroizing;

const WIDTH_MAX: u16 = 64;
const WIDTH_MIN: u16 = 24;
/// The longest password that can be typed, in bytes, as the agent reads it.
const TYPED_LIMIT: usize = crate::remote::browse::PASSWORD_LIMIT;
/// The longest account name shown.
const NAME_LIMIT: u16 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// sudo wants the password; `wrong` after it refused one.
    Password { wrong: bool },
    /// The login user cannot become the tab's user.
    Denied,
}

/// A key, as the browser told it apart.
#[derive(Debug, PartialEq, Eq)]
pub enum Key {
    Byte(u8),
    Paste(Vec<u8>),
    Backspace,
    Enter,
    Escape,
}

/// What the caller does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Sends this password.
    Submit(Zeroizing<String>),
    /// Goes on as the login user.
    Decline,
    /// The notice was read.
    Close,
}

/// The box laid out: where it goes, its lines, each exactly as wide as
/// the box, and where the cursor goes, when it shows.
pub struct Drawn {
    pub rect: Rect,
    pub lines: Vec<String>,
    pub cursor: Option<(u16, u16)>,
}

pub struct Gate {
    kind: Kind,
    user: String,
    login: String,
    typed: Zeroizing<Vec<u8>>,
}

/// `name` as it can be shown: no control characters, cut to fit.
fn shown_name(name: &str) -> String {
    let plain: String = name.chars().filter(|c| !c.is_control()).collect();
    fit(&plain, NAME_LIMIT)
}

impl Gate {
    /// Asks for `login`'s sudo password to list as `user`.
    pub fn password(user: &str, login: &str, wrong: bool) -> Self {
        Self::new(Kind::Password { wrong }, user, login)
    }

    /// Says `login` cannot become `user`.
    pub fn denied(user: &str, login: &str) -> Self {
        Self::new(Kind::Denied, user, login)
    }

    fn new(kind: Kind, user: &str, login: &str) -> Self {
        Self {
            kind,
            user: shown_name(user),
            login: shown_name(login),
            // Never grown, so no copy is left behind where it was.
            typed: Zeroizing::new(Vec::with_capacity(TYPED_LIMIT)),
        }
    }

    pub fn key(&mut self, key: Key) -> Outcome {
        match (self.kind, key) {
            (Kind::Denied, Key::Enter | Key::Escape) => Outcome::Close,
            (Kind::Denied, Key::Paste(mut bytes)) => {
                zeroize::Zeroize::zeroize(&mut bytes);
                Outcome::None
            }
            (Kind::Denied, _) => Outcome::None,
            (Kind::Password { .. }, Key::Escape) => Outcome::Decline,
            (Kind::Password { .. }, Key::Enter) => {
                // Only whole characters were kept, so it is text.
                let text = String::from_utf8_lossy(&self.typed).into_owned();
                self.typed.clear();
                if text.is_empty() {
                    return Outcome::None;
                }
                Outcome::Submit(Zeroizing::new(text))
            }
            (Kind::Password { .. }, Key::Backspace) => {
                self.typed.pop();
                while !self.typed.is_empty() && std::str::from_utf8(&self.typed).is_err() {
                    self.typed.pop();
                }
                Outcome::None
            }
            (Kind::Password { .. }, Key::Byte(byte)) => {
                self.push(byte);
                Outcome::None
            }
            (Kind::Password { .. }, Key::Paste(mut bytes)) => {
                for &byte in &bytes {
                    self.push(byte);
                }
                zeroize::Zeroize::zeroize(&mut bytes);
                Outcome::None
            }
        }
    }

    fn push(&mut self, byte: u8) {
        if byte >= 32 && byte != 127 && self.typed.len() < TYPED_LIMIT {
            self.typed.push(byte);
        }
    }

    /// How many characters were typed, each shown as a dot.
    fn typed_count(&self) -> usize {
        self.typed
            .iter()
            .filter(|&&byte| byte & 0xC0 != 0x80)
            .count()
    }

    /// One line for a window too small for the box: what is asked, and how
    /// many characters were typed; `cols` wide.
    pub fn line(&self, text: &Text, cols: u16) -> String {
        let t = &text.term;
        let said = match self.kind {
            Kind::Password { .. } => format!(
                " {} {}",
                t.gate_password_field,
                "•".repeat(self.typed_count().min(usize::from(cols)))
            ),
            Kind::Denied => format!(" {} · {}", t.gate_denied_title, t.gate_denied_hint),
        };
        padded(&said, usize::from(cols))
    }

    /// The box in an area of `rows` by `cols`, from 0; none when it does
    /// not fit.
    pub fn layout(&self, text: &Text, rows: u16, cols: u16) -> Option<Drawn> {
        let t = &text.term;
        let width = cols.saturating_sub(4).min(WIDTH_MAX);
        if width < WIDTH_MIN || rows < 5 {
            return None;
        }
        let inner = usize::from(width - 2);
        let (title, said, hint) = match self.kind {
            Kind::Password { .. } => (
                t.gate_password_title,
                (t.gate_password_text)(&self.user, &self.login),
                (t.gate_password_hint)(&self.login),
            ),
            Kind::Denied => (
                t.gate_denied_title,
                (t.gate_denied_text)(&self.user, &self.login),
                t.gate_denied_hint.to_owned(),
            ),
        };
        let mut body: Vec<String> = wrap(&said, inner - 2)
            .into_iter()
            .map(|line| padded(&format!(" {line}"), inner))
            .collect();
        let mut tail = vec![padded("", inner)];
        let mut cursor = None;
        if let Kind::Password { wrong } = self.kind {
            let label = t.gate_password_field;
            let room = inner.saturating_sub(text_width(label) + 3);
            let dots = "•".repeat(self.typed_count().min(room));
            tail.push(padded(&format!(" {label} {dots}"), inner));
            cursor = Some((tail.len(), 2 + text_width(label) + text_width(&dots)));
            if wrong {
                tail.push(format!(
                    "\x1b[38;5;210m{}\x1b[38;5;252m",
                    padded(&format!(" {}", t.gate_password_wrong), inner)
                ));
            }
        }
        tail.push(format!(
            "\x1b[38;5;246m{}\x1b[38;5;252m",
            padded(&format!(" {hint}"), inner)
        ));
        // The border, and what to do: the explanation gives way first.
        let room = usize::from(rows) - 2;
        if body.len() + tail.len() > room {
            body.truncate(room.saturating_sub(tail.len()));
        }
        let lines_above = body.len();
        body.extend(tail);
        if body.len() > room {
            return None;
        }
        let lines = framed(title, body, width);
        let height = u16::try_from(lines.len()).ok()?;
        let rect = Rect {
            top: (rows - height) / 2,
            left: (cols - width) / 2,
            width,
            height,
        };
        let cursor = cursor.and_then(|(line, column)| {
            let row = rect.top + u16::try_from(lines_above + line).ok()?;
            let column = rect.left + u16::try_from(column.min(inner)).ok()?;
            Some((row, column))
        });
        Some(Drawn {
            rect,
            lines,
            cursor,
        })
    }
}

/// `text` in lines of at most `width` cells, broken between words; a word
/// longer than that is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let cells = u16::try_from(width).unwrap_or(u16::MAX);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let word = fit(word, cells);
        if !line.is_empty() && text_width(&line) + 1 + text_width(&word) > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    /// What `line` shows, without its colours.
    fn shown(line: &str) -> String {
        let mut plain = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                plain.push(c);
            }
        }
        plain
    }

    #[test]
    fn the_password_is_typed_hidden_and_sent_or_declined() {
        let mut gate = Gate::password("bob", "alice", false);
        assert_eq!(gate.key(Key::Enter), Outcome::None);
        for byte in "sé".bytes() {
            gate.key(Key::Byte(byte));
        }
        gate.key(Key::Byte(b'\x1b'));
        gate.key(Key::Paste(b"cr\net".to_vec()));
        gate.key(Key::Backspace);
        assert_eq!(gate.typed_count(), 5);
        let all: String = gate
            .layout(Lang::En.text(), 24, 80)
            .unwrap()
            .lines
            .iter()
            .map(|line| shown(line))
            .collect();
        assert!(all.contains("•••••") && !all.contains("sé"), "{all}");
        assert_eq!(
            gate.key(Key::Enter),
            Outcome::Submit(Zeroizing::new("sécre".into()))
        );
        assert_eq!(gate.typed_count(), 0);
        assert_eq!(gate.key(Key::Escape), Outcome::Decline);
        let mut notice = Gate::denied("bob", "alice");
        assert_eq!(notice.key(Key::Byte(b'x')), Outcome::None);
        assert_eq!(notice.key(Key::Enter), Outcome::Close);
        assert_eq!(notice.key(Key::Escape), Outcome::Close);
    }

    #[test]
    fn every_box_fits_and_names_both_users_in_every_language() {
        let hostile = "\u{1b}]0;owned\u{7}bob\r\nx";
        for lang in Lang::ALL {
            let text = lang.text();
            for gate in [
                Gate::password("bob", "alice", false),
                Gate::password(hostile, "alice", true),
                Gate::denied("bob", "alice"),
            ] {
                for (rows, cols) in [(24, 80), (12, 40), (7, 28), (40, 200)] {
                    let Drawn {
                        rect,
                        lines,
                        cursor,
                    } = gate.layout(text, rows, cols).unwrap();
                    assert_eq!(usize::from(rect.height), lines.len());
                    assert!(rect.left + rect.width <= cols && rect.top + rect.height <= rows);
                    for line in &lines {
                        let plain = shown(line);
                        assert_eq!(text_width(&plain), usize::from(rect.width), "{line:?}");
                        assert!(!plain.chars().any(char::is_control), "{plain:?}");
                    }
                    let all: String = lines.iter().map(|line| shown(line)).collect();
                    if rows >= 12 {
                        assert!(all.contains("alice"), "{lang:?} {rows}x{cols}: {all}");
                    }
                    if let Some((row, column)) = cursor {
                        assert!(row > rect.top && row < rect.top + rect.height - 1);
                        assert!(column > rect.left && column < rect.left + rect.width - 1);
                    }
                    if rows >= 24 {
                        assert!(all.contains("bob"), "{all}");
                    }
                }
                assert!(gate.layout(text, 4, 80).is_none());
                assert!(gate.layout(text, 24, 20).is_none());
                for cols in [1, 10, 20] {
                    let line = gate.line(text, cols);
                    assert_eq!(text_width(&line), usize::from(cols), "{line:?}");
                }
            }
        }
    }

    #[test]
    fn words_are_wrapped_between_them_and_a_long_one_is_cut() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij k", 4).len(), 2);
        assert!(
            wrap("abcdefghij", 4)
                .iter()
                .all(|line| text_width(line) <= 4)
        );
    }
}
