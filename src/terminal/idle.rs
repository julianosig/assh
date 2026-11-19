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
#[derive(Default)]
pub struct Activity {
    /// Inside the body of a string answer (OSC, DCS, APC or PM).
    string_since: Option<Instant>,
}

impl Activity {
    /// Whether `bytes`, one unit of terminal input, came from a person.
    pub fn is_user(&mut self, bytes: &[u8]) -> bool {
        if let Some(since) = self.string_since {
            // An answer arrives in one burst. Someone who typed Alt+] by
            // hand is typing, not answering, a moment later.
            if since.elapsed() < Duration::from_millis(200) {
                if matches!(bytes, [0x07] | [0x1b, b'\\']) {
                    self.string_since = None;
                }
                return false;
            }
            self.string_since = None;
        }
        match bytes {
            [0x1b, b']' | b'P' | b'_' | b'^'] => {
                self.string_since = Some(Instant::now());
                false
            }
            [0x1b, b'[', parameters @ .., last] => !is_report(parameters, *last),
            _ => !bytes.is_empty(),
        }
    }
}

/// Control sequences a terminal sends unprompted or in answer to a query:
/// cursor position (`R`), device attributes (`c`), status (`n`), focus
/// (`I`, `O`), window size (`t`), mode (`$y`) and keyboard flags (`?u`).
/// Mouse reports end in `M` or `m` and are a person's doing.
fn is_report(parameters: &[u8], last: u8) -> bool {
    match last {
        b'R' | b'c' | b'n' | b'I' | b'O' | b't' | b'y' => true,
        b'u' => parameters.first() == Some(&b'?'),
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
            b"\x1b[A",
            b"\x1b[1;5C",
            b"\x1b[3~",
            b"\x1b[<0;10;5M",
            b"\x1b[<0;10;5m",
            b"\x1b[M !!",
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
            &b"\x1b[24;80R"[..],
            b"\x1b[?62;22c",
            b"\x1b[>0;276;0c",
            b"\x1b[0n",
            b"\x1b[I",
            b"\x1b[O",
            b"\x1b[8;24;80t",
            b"\x1b[?2026;2$y",
            b"\x1b[?1u",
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

    #[test]
    fn an_unfinished_string_does_not_swallow_later_typing() {
        let mut activity = Activity::default();
        assert!(!activity.is_user(b"\x1b]"));
        std::thread::sleep(Duration::from_millis(220));
        assert!(activity.is_user(b"x"));
        assert!(activity.is_user(b"y"));
    }
}
