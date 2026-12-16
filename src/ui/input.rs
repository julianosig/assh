//! The dashboard's keys, decoded from the terminal's bytes by assh itself.
//!
//! crossterm's reader keeps bytes it has read and not yet turned into an
//! event, such as the start of a paste, where nothing else can see them:
//! a tab that opened then received the rest of the paste as typed keys,
//! and the lock could not drop a paste that spanned it. Decoding here
//! keeps every byte in view, so what has begun can be handed to the tab
//! that opens, or dropped up to its end.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A lone Escape is the key once this long passes without the rest of a
/// sequence, as a terminal sends a sequence in one go.
pub const ESCAPE_WAIT: Duration = Duration::from_millis(30);
/// A paste kept for the dashboard is cut off past this size: the rest is
/// dropped, never turned into keys.
const PASTE_LIMIT: usize = 64 * 1024 * 1024;
/// An unfinished sequence longer than this is not one: it is dropped.
const SEQUENCE_LIMIT: usize = 4096;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Default)]
pub struct Decoder {
    /// Bytes of a key or a sequence that has not ended yet.
    pending: Vec<u8>,
    pending_since: Option<Instant>,
    /// A paste under way: its text so far, without the opening marker.
    paste: Option<Vec<u8>>,
    /// Whether the paste under way is dropped when it ends.
    dropping: bool,
    events: VecDeque<Event>,
}

/// What the start of `pending` is.
enum Parsed {
    /// Not complete yet.
    Incomplete,
    /// `len` bytes that make `event`, or nothing the dashboard uses, such
    /// as a reply the terminal sent by itself.
    Done { event: Option<Event>, len: usize },
    /// `len` bytes that open a paste.
    PasteStart { len: usize },
}

impl Decoder {
    /// Decodes `bytes`, which came after everything fed before.
    pub fn feed(&mut self, bytes: &[u8], now: Instant) {
        for &byte in bytes {
            if let Some(paste) = &mut self.paste {
                if paste.len() < PASTE_LIMIT + PASTE_END.len() {
                    paste.push(byte);
                } else {
                    // Only the end marker is looked for from here on.
                    paste.drain(..paste.len() - PASTE_END.len());
                    paste.push(byte);
                    self.dropping = true;
                }
                if paste.ends_with(PASTE_END) {
                    let mut text = self.paste.take().unwrap_or_default();
                    text.truncate(text.len() - PASTE_END.len());
                    if !std::mem::take(&mut self.dropping) {
                        self.events
                            .push_back(Event::Paste(String::from_utf8_lossy(&text).into_owned()));
                    }
                }
                continue;
            }
            if self.pending.is_empty() {
                self.pending_since = Some(now);
            }
            self.pending.push(byte);
            self.decode();
        }
    }

    fn decode(&mut self) {
        while !self.pending.is_empty() && self.paste.is_none() {
            match parse(&self.pending) {
                Parsed::Incomplete if self.pending.len() <= SEQUENCE_LIMIT => return,
                Parsed::Incomplete => self.pending.clear(),
                Parsed::Done { event, len } => {
                    self.pending.drain(..len);
                    self.events.extend(event);
                }
                Parsed::PasteStart { len } => {
                    self.pending.drain(..len);
                    // What followed the marker is the paste's text.
                    let rest = std::mem::take(&mut self.pending);
                    self.pending_since = None;
                    self.paste = Some(vec![]);
                    self.feed(&rest, Instant::now());
                    return;
                }
            }
        }
        if self.pending.is_empty() {
            self.pending_since = None;
        }
    }

    /// The next key or paste, oldest first.
    pub fn next(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// When a lone Escape, or the start of a sequence, stops waiting for
    /// the rest.
    pub fn escape_deadline(&self) -> Option<Instant> {
        if self.paste.is_some() {
            return None;
        }
        self.pending_since.map(|since| since + ESCAPE_WAIT)
    }

    /// Settles what waited past its deadline: a lone Escape is the key,
    /// Escape and one byte is that key with Alt, anything else is dropped.
    pub fn expire(&mut self, now: Instant) {
        if self.escape_deadline().is_none_or(|deadline| now < deadline) {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        self.pending_since = None;
        match pending.as_slice() {
            [0x1b] => self.events.push_back(key(KeyCode::Esc, KeyModifiers::NONE)),
            [0x1b, byte] => {
                if let Parsed::Done {
                    event: Some(Event::Key(mut key)),
                    ..
                } = parse_plain(&[*byte])
                {
                    key.modifiers |= KeyModifiers::ALT;
                    self.events.push_back(Event::Key(key));
                }
            }
            _ => {}
        }
    }

    /// Takes what has begun and not ended, as the bytes the terminal sent:
    /// the tab that opens now reads them first, and the rest after them.
    pub fn take_unfinished(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        if let Some(paste) = self.paste.take()
            && !std::mem::take(&mut self.dropping)
        {
            bytes.extend(PASTE_START);
            bytes.extend(paste);
        }
        self.dropping = false;
        bytes.extend(std::mem::take(&mut self.pending));
        self.pending_since = None;
        bytes
    }

    /// Whether a paste under way is being dropped: its rest must not
    /// reach a tab either.
    pub fn dropping_paste(&self) -> bool {
        self.paste.is_some() && self.dropping
    }

    /// Drops every key and paste decoded, what has begun, and the rest of
    /// a paste under way, up to its end.
    pub fn discard(&mut self) {
        self.events.clear();
        self.pending.clear();
        self.pending_since = None;
        if self.paste.is_some() {
            self.paste = Some(vec![]);
            self.dropping = true;
        }
    }

    /// Takes up a paste that someone else was reading when it stopped: its
    /// rest is dropped, never decoded as keys.
    pub fn drop_paste_under_way(&mut self) {
        self.pending.clear();
        self.pending_since = None;
        self.paste = Some(vec![]);
        self.dropping = true;
    }
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn parse(bytes: &[u8]) -> Parsed {
    match bytes {
        [] => Parsed::Incomplete,
        [0x1b] => Parsed::Incomplete,
        [0x1b, b'[', ..] => parse_csi(bytes),
        [0x1b, b'O'] => Parsed::Incomplete,
        [0x1b, b'O', last, ..] => Parsed::Done {
            event: ss3(*last),
            len: 3,
        },
        [0x1b, b']' | b'P' | b'_' | b'^', ..] => parse_string(bytes),
        // Escape typed twice: the first is the key.
        [0x1b, 0x1b, ..] => Parsed::Done {
            event: Some(key(KeyCode::Esc, KeyModifiers::NONE)),
            len: 1,
        },
        [0x1b, rest @ ..] => match parse_plain(rest) {
            Parsed::Done {
                event: Some(Event::Key(mut key)),
                len,
            } => {
                key.modifiers |= KeyModifiers::ALT;
                Parsed::Done {
                    event: Some(Event::Key(key)),
                    len: len + 1,
                }
            }
            Parsed::Done { len, .. } => Parsed::Done {
                event: None,
                len: len + 1,
            },
            other => other,
        },
        _ => parse_plain(bytes),
    }
}

/// One key that is not a sequence, as crossterm decodes it in raw mode.
fn parse_plain(bytes: &[u8]) -> Parsed {
    let none = KeyModifiers::NONE;
    let control = KeyModifiers::CONTROL;
    let one = |event| Parsed::Done {
        event: Some(event),
        len: 1,
    };
    match bytes[0] {
        b'\r' => one(key(KeyCode::Enter, none)),
        b'\t' => one(key(KeyCode::Tab, none)),
        0x7f => one(key(KeyCode::Backspace, none)),
        0x00 => one(key(KeyCode::Char(' '), control)),
        byte @ 0x01..=0x1a => one(key(KeyCode::Char(char::from(byte - 1 + b'a')), control)),
        byte @ 0x1c..=0x1f => one(key(KeyCode::Char(char::from(byte - 0x1c + b'4')), control)),
        0x1b => one(key(KeyCode::Esc, none)),
        first => {
            let len = match first {
                0x00..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => {
                    return Parsed::Done {
                        event: None,
                        len: 1,
                    };
                }
            };
            if bytes.len() < len {
                return Parsed::Incomplete;
            }
            match std::str::from_utf8(&bytes[..len])
                .ok()
                .and_then(|text| text.chars().next())
            {
                Some(c) => {
                    let modifiers = if c.is_uppercase() {
                        KeyModifiers::SHIFT
                    } else {
                        none
                    };
                    Parsed::Done {
                        event: Some(key(KeyCode::Char(c), modifiers)),
                        len,
                    }
                }
                None => Parsed::Done {
                    event: None,
                    len: 1,
                },
            }
        }
    }
}

/// An OSC, DCS, APC or PM string, up to BEL or ST: always a reply.
fn parse_string(bytes: &[u8]) -> Parsed {
    for at in 2..bytes.len() {
        if bytes[at] == 0x07 {
            return Parsed::Done {
                event: None,
                len: at + 1,
            };
        }
        if bytes[at] == b'\\' && bytes[at - 1] == 0x1b {
            return Parsed::Done {
                event: None,
                len: at + 1,
            };
        }
    }
    Parsed::Incomplete
}

fn parse_csi(bytes: &[u8]) -> Parsed {
    // A legacy mouse report: three raw bytes follow `ESC [ M`.
    if bytes.get(2) == Some(&b'M') {
        return if bytes.len() < 6 {
            Parsed::Incomplete
        } else {
            Parsed::Done {
                event: None,
                len: 6,
            }
        };
    }
    let Some(end) = bytes[2..]
        .iter()
        .position(|byte| (0x40..=0x7e).contains(byte))
        .map(|at| at + 2)
    else {
        return Parsed::Incomplete;
    };
    let len = end + 1;
    let params = &bytes[2..end];
    let last = bytes[end];
    if params == b"200" && last == b'~' {
        return Parsed::PasteStart { len };
    }
    Parsed::Done {
        event: csi(params, last),
        len,
    }
}

/// The key a control sequence stands for, or nothing for replies the
/// terminal sends by itself (mouse, cursor position, focus, attributes)
/// and anything else the dashboard has no use for.
fn csi(params: &[u8], last: u8) -> Option<Event> {
    if matches!(params.first(), Some(b'<' | b'?' | b'>' | b'=')) {
        return None;
    }
    let text = std::str::from_utf8(params).ok()?;
    let mut numbers = text.split(';');
    let first: u16 = match numbers.next() {
        Some("") | None => 1,
        Some(number) => number.parse().ok()?,
    };
    let modifiers = match numbers.next() {
        Some(number) => modifiers(number.parse().ok()?),
        None => KeyModifiers::NONE,
    };
    let code = match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'Z' => return Some(key(KeyCode::BackTab, KeyModifiers::SHIFT)),
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'S' => KeyCode::F(4),
        b'~' => match first {
            1 | 7 => KeyCode::Home,
            2 => KeyCode::Insert,
            3 => KeyCode::Delete,
            4 | 8 => KeyCode::End,
            5 => KeyCode::PageUp,
            6 => KeyCode::PageDown,
            11..=15 => KeyCode::F(u8::try_from(first - 10).ok()?),
            17..=21 => KeyCode::F(u8::try_from(first - 11).ok()?),
            23 | 24 => KeyCode::F(u8::try_from(first - 12).ok()?),
            _ => return None,
        },
        // `R` is also a cursor position; mouse, focus and the rest are
        // replies.
        _ => return None,
    };
    Some(key(code, modifiers))
}

fn ss3(last: u8) -> Option<Event> {
    let code = match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'R' => KeyCode::F(3),
        b'S' => KeyCode::F(4),
        _ => return None,
    };
    Some(key(code, KeyModifiers::NONE))
}

/// The modifiers in a sequence's parameter: one more than a bit mask of
/// Shift (1), Alt (2) and Control (4).
fn modifiers(number: u8) -> KeyModifiers {
    let bits = number.saturating_sub(1);
    let mut modifiers = KeyModifiers::NONE;
    if bits & 1 != 0 {
        modifiers |= KeyModifiers::SHIFT;
    }
    if bits & 2 != 0 {
        modifiers |= KeyModifiers::ALT;
    }
    if bits & 4 != 0 {
        modifiers |= KeyModifiers::CONTROL;
    }
    modifiers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Event> {
        let mut decoder = Decoder::default();
        decoder.feed(bytes, Instant::now());
        std::iter::from_fn(|| decoder.next()).collect()
    }

    fn keys(codes: &[(KeyCode, KeyModifiers)]) -> Vec<Event> {
        codes
            .iter()
            .map(|&(code, modifiers)| key(code, modifiers))
            .collect()
    }

    #[test]
    fn keys_decode_as_crossterm_decodes_them() {
        let none = KeyModifiers::NONE;
        let control = KeyModifiers::CONTROL;
        assert_eq!(
            decode(b"aZ\r\t\x7f\x02\x03\x00"),
            keys(&[
                (KeyCode::Char('a'), none),
                (KeyCode::Char('Z'), KeyModifiers::SHIFT),
                (KeyCode::Enter, none),
                (KeyCode::Tab, none),
                (KeyCode::Backspace, none),
                (KeyCode::Char('b'), control),
                (KeyCode::Char('c'), control),
                (KeyCode::Char(' '), control),
            ])
        );
        assert_eq!(decode("é".as_bytes()), keys(&[(KeyCode::Char('é'), none)]));
        assert_eq!(
            decode(b"\x1b[A\x1bOB\x1b[1;5C\x1b[3~\x1b[5~\x1b[15~\x1b[Z\x1bx"),
            keys(&[
                (KeyCode::Up, none),
                (KeyCode::Down, none),
                (KeyCode::Right, control),
                (KeyCode::Delete, none),
                (KeyCode::PageUp, none),
                (KeyCode::F(5), none),
                (KeyCode::BackTab, KeyModifiers::SHIFT),
                (KeyCode::Char('x'), KeyModifiers::ALT),
            ])
        );
    }

    #[test]
    fn replies_the_terminal_sends_by_itself_are_no_keys() {
        assert_eq!(
            decode(b"\x1b[12;40R\x1b[?1;2c\x1b[<0;3;4M\x1b[M #!\x1b[I\x1b]11;rgb:0/0/0\x07q"),
            keys(&[(KeyCode::Char('q'), KeyModifiers::NONE)])
        );
    }

    #[test]
    fn a_paste_is_one_event_whatever_reads_split_it() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"x\x1b[20", now);
        decoder.feed(b"0~rm -rf ", now);
        assert!(decoder.escape_deadline().is_none());
        decoder.feed(b"~\r\x1b[20", now);
        decoder.feed(b"1~y", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(
            events,
            vec![
                key(KeyCode::Char('x'), KeyModifiers::NONE),
                Event::Paste("rm -rf ~\r".into()),
                key(KeyCode::Char('y'), KeyModifiers::NONE),
            ]
        );
    }

    #[test]
    fn a_lone_escape_is_the_key_once_nothing_follows() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b", now);
        assert!(decoder.next().is_none());
        decoder.expire(now);
        assert!(decoder.next().is_none(), "too early");
        decoder.expire(now + ESCAPE_WAIT);
        assert_eq!(decoder.next(), Some(key(KeyCode::Esc, KeyModifiers::NONE)));
        decoder.feed(b"\x1b[", now);
        decoder.expire(now + ESCAPE_WAIT);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('['), KeyModifiers::ALT))
        );
    }

    #[test]
    fn what_has_begun_goes_to_a_tab_as_the_terminal_sent_it() {
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~first half", Instant::now());
        assert_eq!(decoder.take_unfinished(), b"\x1b[200~first half");
        assert!(decoder.take_unfinished().is_empty());
        decoder.feed(b"\x1b[1;", Instant::now());
        assert_eq!(decoder.take_unfinished(), b"\x1b[1;");
    }

    #[test]
    fn a_discarded_paste_is_dropped_up_to_its_end() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"a\x1b[200~echo bad", now);
        decoder.discard();
        assert!(decoder.dropping_paste());
        decoder.feed(b" more\r\x1b[201~b", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(events, vec![key(KeyCode::Char('b'), KeyModifiers::NONE)]);
        // Nothing is handed to a tab from a paste being dropped.
        decoder.feed(b"\x1b[200~x", now);
        decoder.discard();
        assert!(decoder.take_unfinished().is_empty());
        // A paste another reader stopped in the middle of: the rest goes.
        decoder.drop_paste_under_way();
        decoder.feed(b"q\r\x1b[201~w", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(events, vec![key(KeyCode::Char('w'), KeyModifiers::NONE)]);
    }
}
