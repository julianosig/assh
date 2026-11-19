//! When the interface locks: a deadline that only a person's input moves.

use std::time::{Duration, Instant};

/// The moment the interface locks unless someone types before it.
pub struct Idle {
    limit: Duration,
    at: Instant,
}

impl Idle {
    pub fn new(limit: Duration) -> Self {
        Self {
            limit,
            at: Instant::now() + limit,
        }
    }
    /// Someone typed: the deadline starts over.
    pub fn touch(&mut self) {
        self.at = Instant::now() + self.limit;
    }
    pub fn expired(&self) -> bool {
        Instant::now() >= self.at
    }
    /// Completes at the deadline. Racing a wait against this is what keeps
    /// a stalled read or write from postponing the lock.
    pub async fn wait(&self) {
        tokio::time::sleep_until(tokio::time::Instant::from_std(self.at)).await;
    }
}

/// Tells what a person typed from what the terminal answered on its own.
///
/// Programs on the server ask the terminal questions (where is the cursor,
/// what are your colours) and the answers arrive on the same input as the
/// keyboard. They must not count as activity, or a program that polls the
/// terminal would keep an abandoned session unlocked forever. When in doubt
/// a sequence is treated as an answer: locking too early costs a password,
/// never a secret.
///
/// Sequences that begin with ESC reach [`Activity::is_user`] whole. A
/// program can also switch the terminal to 8-bit controls, whose answers
/// then arrive one byte at a time, so those are followed here.
#[derive(Default)]
pub struct Activity {
    /// A sequence that is arriving byte by byte, and when it began.
    pending: Option<(Pending, Instant)>,
    /// Continuation bytes still expected of the current UTF-8 character,
    /// and whether it began with 0xC2, the lead byte of the C1 controls.
    utf8_remaining: u8,
    utf8_c2: bool,
}

enum Pending {
    /// The body of a string answer (OSC, DCS, SOS, PM or APC).
    String,
    /// The parameters of an 8-bit control sequence, up to its final byte.
    Control(Vec<u8>),
    /// The one byte that completes a VT52 answer.
    Byte,
}

/// What one byte amounts to once UTF-8 is taken into account.
#[derive(PartialEq, Eq)]
enum Unit {
    /// The middle of a character; its last byte will be judged.
    Partial,
    /// One of the control characters U+0080 to U+009F, as a raw byte or
    /// encoded in UTF-8.
    C1(u8),
    Other,
}

/// An answer arrives in one burst. Past this long, whoever is sending bytes
/// is typing, whatever state an unfinished sequence left behind.
const BURST: Duration = Duration::from_millis(200);

impl Activity {
    /// Whether `bytes`, one unit of terminal input, came from a person.
    pub fn is_user(&mut self, bytes: &[u8]) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() >= BURST)
        {
            self.pending = None;
        }
        let [byte] = bytes else {
            // A whole sequence: no character is half-way any more.
            self.utf8_remaining = 0;
            return self.sequence(bytes);
        };
        let unit = self.unit(*byte);
        match self.pending.take() {
            Some((Pending::String, since)) => {
                if *byte != 0x07 && unit != Unit::C1(0x9c) {
                    self.pending = Some((Pending::String, since));
                }
                return false;
            }
            // Whatever follows `ESC /` at once is the rest of the answer.
            Some((Pending::Byte, _)) => return false,
            Some((Pending::Control(mut parameters), since)) => match byte {
                0x20..=0x3f => {
                    parameters.push(*byte);
                    self.pending = Some((Pending::Control(parameters), since));
                    return false;
                }
                0x40..=0x7e => return is_key(&parameters, *byte),
                // Not a control sequence after all; judge the byte itself.
                _ => {}
            },
            None => {}
        }
        match unit {
            Unit::Partial => false,
            Unit::C1(0x9b) => self.begin(Pending::Control(vec![])),
            Unit::C1(0x90 | 0x98 | 0x9d | 0x9e | 0x9f) => self.begin(Pending::String),
            // No key sends any other C1 control.
            Unit::C1(_) => false,
            Unit::Other => true,
        }
    }

    fn begin(&mut self, pending: Pending) -> bool {
        self.pending = Some((pending, Instant::now()));
        false
    }

    /// Judges a sequence that begins with ESC and arrived whole.
    fn sequence(&mut self, bytes: &[u8]) -> bool {
        if let Some((Pending::String, _)) = &self.pending {
            if bytes == [0x1b, b'\\'] {
                self.pending = None;
            }
            return false;
        }
        self.pending = None;
        match bytes {
            [0x1b, b']' | b'P' | b'X' | b'_' | b'^'] => self.begin(Pending::String),
            // In VT52 mode a terminal identifies itself with `ESC / Z`. It
            // looks like Alt+/ followed by a letter, which is given up.
            [0x1b, b'/'] => self.begin(Pending::Byte),
            // The legacy mouse report: three coordinate bytes after `M`.
            [0x1b, b'[', b'M', _, _, _] => true,
            [0x1b, b'[', parameters @ .., last] => is_key(parameters, *last),
            _ => !bytes.is_empty(),
        }
    }

    fn unit(&mut self, byte: u8) -> Unit {
        if self.utf8_remaining > 0 && (0x80..=0xbf).contains(&byte) {
            self.utf8_remaining -= 1;
            if self.utf8_remaining > 0 {
                return Unit::Partial;
            }
            return if std::mem::take(&mut self.utf8_c2) && byte <= 0x9f {
                Unit::C1(byte)
            } else {
                Unit::Other
            };
        }
        self.utf8_c2 = byte == 0xc2;
        self.utf8_remaining = match byte {
            0xc2..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf4 => 3,
            _ => 0,
        };
        if self.utf8_remaining > 0 {
            Unit::Partial
        } else if (0x80..=0x9f).contains(&byte) {
            Unit::C1(byte)
        } else {
            Unit::Other
        }
    }
}

/// Whether a control sequence, given its parameters and final byte, is one
/// a keyboard or a mouse sends.
///
/// This lists what people do, not what terminals answer: there are many
/// kinds of report (cursor position, device attributes, status, focus,
/// window size, modes, terminal parameters, colours, title stack, graphics)
/// and new ones appear, while keys are few. The whole sequence is checked,
/// not only its last byte: keys carry nothing but numbers, so a report that
/// happens to end like a key (`CSI 1 ; 2 # Q` ends like F2) is not one.
/// Plain F3 is the one key given up: without modifiers some terminals send
/// it as `CSI R`, which is also how a cursor position ends.
fn is_key(parameters: &[u8], last: u8) -> bool {
    let numbers = |bytes: &[u8]| {
        bytes
            .iter()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b';' | b':'))
    };
    match last {
        // Editing and function keys; arrows, Home, End, keypad centre, F1,
        // F2, F4, Shift+Tab; the keys of the extended keyboard protocol.
        b'~' | b'A'..=b'F' | b'H' | b'P' | b'Q' | b'S' | b'Z' | b'u' => numbers(parameters),
        // Mouse reports, with or without the `<` of the extended form.
        b'M' | b'm' => numbers(parameters.strip_prefix(b"<").unwrap_or(parameters)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_input_moves_the_deadline() {
        let mut idle = Idle::new(Duration::from_millis(40));
        assert!(!idle.expired());
        std::thread::sleep(Duration::from_millis(25));
        idle.touch();
        std::thread::sleep(Duration::from_millis(25));
        assert!(!idle.expired(), "the deadline did not start over");
        std::thread::sleep(Duration::from_millis(25));
        assert!(idle.expired());
    }

    #[tokio::test]
    async fn waiting_ends_at_the_deadline_not_before() {
        let idle = Idle::new(Duration::from_millis(30));
        let started = Instant::now();
        idle.wait().await;
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert!(idle.expired());
    }

    #[test]
    fn keys_pastes_and_mouse_are_a_person() {
        let mut activity = Activity::default();
        for input in [
            &b"a"[..],
            b"\r",
            b"\x03",
            b"\x1b",
            b"\x1bx",
            b"\x1bO",
            b"\x1b[A",
            b"\x1b[1;5C",
            b"\x1b[H",
            b"\x1b[F",
            b"\x1b[Z",
            b"\x1b[1;2P",
            b"\x1b[1;2S",
            b"\x1b[3~",
            b"\x1b[15;5~",
            b"\x1b[<0;10;5M",
            b"\x1b[<0;10;5m",
            b"\x1b[M !!",
            b"\x1b[M\x20\x52\x63",
            b"\x1b[13;2u",
            "é".as_bytes(),
        ] {
            assert!(activity.is_user(input), "{input:?}");
        }
    }

    #[test]
    fn what_the_terminal_answers_on_its_own_is_not() {
        let mut activity = Activity::default();
        for input in [
            // Cursor position, plain and DEC.
            &b"\x1b[24;80R"[..],
            b"\x1b[?24;80R",
            // Device attributes, primary and secondary.
            b"\x1b[?62;22c",
            b"\x1b[>0;276;0c",
            // Status and colour-scheme reports.
            b"\x1b[0n",
            b"\x1b[?997;1n",
            // Focus in and out.
            b"\x1b[I",
            b"\x1b[O",
            // Window size and in-band resize.
            b"\x1b[8;24;80t",
            b"\x1b[48;24;80;480;1600t",
            // Mode report.
            b"\x1b[?2026;2$y",
            // Keyboard protocol flags.
            b"\x1b[?1u",
            // Terminal parameters, which xterm sends in VT100 mode.
            b"\x1b[2;1;1;112;112;1;0x",
            // Graphics attributes.
            b"\x1b[?2;0;4096;4096S",
            // Reports that end like a key but carry more than numbers:
            // colours (ends like F2), the title stack (like F4).
            b"\x1b[1;2#Q",
            b"\x1b[1;3#S",
            b"\x1b[?1;2S",
            b"\x1b[>1u",
            b"\x1b[1$u",
            b"\x1b[ A",
            // Nothing this code has heard of counts as a key.
            b"\x1b[1;2;3w",
            b"\x1b[?1;2{",
            b"",
        ] {
            assert!(!activity.is_user(input), "{input:?}");
        }
    }

    #[test]
    fn a_string_answer_is_ignored_to_its_end_however_it_is_split() {
        // A colour answer: ESC ] 11 ; rgb:.... BEL, delivered byte by byte.
        let mut activity = Activity::default();
        assert!(!activity.is_user(b"\x1b]"));
        for byte in b"11;rgb:1e1e/1e1e/1e1e" {
            assert!(!activity.is_user(&[*byte]));
        }
        assert!(!activity.is_user(&[0x07]));
        assert!(activity.is_user(b"x"), "typing after the answer counts");
        // The same answer ended by ESC \ instead of BEL.
        assert!(!activity.is_user(b"\x1bP"));
        assert!(!activity.is_user(b"1$r0m"));
        assert!(!activity.is_user(b"\x1b\\"));
        assert!(activity.is_user(b"x"));
    }

    /// Feeds `bytes` one at a time, as input that does not begin with ESC
    /// arrives, and tells whether any of it counted.
    fn typed(activity: &mut Activity, bytes: &[u8]) -> bool {
        bytes
            .iter()
            .fold(false, |any, byte| activity.is_user(&[*byte]) | any)
    }

    #[test]
    fn answers_in_8_bit_controls_are_followed_byte_by_byte() {
        for answer in [
            // 8-bit CSI, raw and as UTF-8: cursor position, status, colours.
            &b"\x9b24;80R"[..],
            b"\xc2\x9b0n",
            b"\x9b1;2#Q",
            b"\xc2\x9b?62;22c",
            // 8-bit string answers, ended by BEL or by the 8-bit terminator.
            b"\x9d11;rgb:1e1e/1e1e/1e1e\x07",
            b"\xc2\x9d10;rgb:ffff/ffff/ffff\xc2\x9c",
            b"\x901$r0m\x9c",
            // A string answer whose text holds a character ending in 0x9c
            // ("М", D0 9C) is not cut short there.
            b"\x9dl\xd0\x9c\xd0\x9c title\x9c",
        ] {
            let mut activity = Activity::default();
            assert!(!typed(&mut activity, answer), "{answer:?}");
            assert!(typed(&mut activity, b"x"), "typing after {answer:?}");
        }
    }

    #[test]
    fn keys_in_8_bit_controls_and_ordinary_characters_still_count() {
        let mut activity = Activity::default();
        // An arrow and a function key as an 8-bit terminal sends them.
        assert!(typed(&mut activity, b"\x9bA"));
        assert!(typed(&mut activity, b"\xc2\x9b15~"));
        // Characters whose encoding contains bytes that are controls when
        // they stand alone: "ћ" is D1 9B, "М" is D0 9C, "é" is C3 A9.
        for text in ["ћ", "М", "é", "日本", "ação"] {
            let mut activity = Activity::default();
            assert!(typed(&mut activity, text.as_bytes()), "{text}");
            assert!(typed(&mut activity, b"a"), "after {text}");
        }
        // Each character counts once, on its last byte.
        let mut activity = Activity::default();
        assert!(!activity.is_user(&[0xd1]));
        assert!(activity.is_user(&[0x9b]));
    }

    #[test]
    fn the_vt52_identification_is_an_answer_not_alt_slash_and_a_letter() {
        let mut activity = Activity::default();
        for _ in 0..50 {
            assert!(!activity.is_user(b"\x1b/"));
            assert!(!activity.is_user(b"Z"));
        }
        assert!(activity.is_user(b"x"), "typing afterwards counts");
        // Alt with other keys is still a person.
        assert!(activity.is_user(b"\x1bb"));
        assert!(activity.is_user(b"x"));
    }

    #[test]
    fn an_unfinished_string_does_not_swallow_later_typing() {
        let mut activity = Activity::default();
        assert!(!activity.is_user(b"\x1b]"));
        std::thread::sleep(Duration::from_millis(220));
        assert!(activity.is_user(b"x"));
        assert!(activity.is_user(b"y"));
        // The same for an 8-bit control sequence that never ends.
        assert!(!activity.is_user(&[0x9b]));
        assert!(!activity.is_user(b"1"));
        std::thread::sleep(Duration::from_millis(220));
        assert!(activity.is_user(b"2"));
    }
}
