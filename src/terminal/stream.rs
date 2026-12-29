//! What a terminal's screen keeps to itself or forgets of the output that
//! drew it, followed in the output: the margins, origin mode and screen,
//! synchronized updates and where the output stands, and what sets them
//! again on a terminal that takes the output as it comes next.
use std::time::Instant;

/// The margins and origin mode of one screen, which the screen keeps to
/// itself: `None` for the whole screen.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    pub region: Option<(u16, u16)>,
    pub origin: bool,
}
/// What is followed of the output itself, as the screen keeps it to
/// itself or forgets it: each screen's margins and origin mode, which a
/// terminal that takes the output as it comes next must have, and a reset
/// of the whole terminal (`ESC c`), which ends them all; and the modes of
/// the terminal itself a program set, which a terminal whose own are not
/// known must be given.
#[derive(Default)]
pub struct Stream {
    scan: Scan,
    /// The main screen's, then the alternate one's.
    margins: [Margins; 2],
    alternate: bool,
    /// Since when a program has been updating its screen in one go.
    pub synchronized: Option<Instant>,
    /// The bytes still to come of a character in UTF-8.
    utf8: u8,
    /// The kitty keyboard's stacks of flags, the current last: the main
    /// screen's, then the alternate one's, which the protocol keeps apart.
    kitty: [Vec<u16>; 2],
    /// Whether focus changes are reported (`?1004`).
    focus: bool,
    /// Whether a program turned autowrap off (`?7l`).
    no_autowrap: bool,
    /// Whether the main screen's scrollback was cleared (`CSI 3 J`, as
    /// `clear` sends): see [`Stream::feed_to_clear`].
    pub history_cleared: bool,
    /// The buffer a control sequence is scanned into, kept between them.
    spare: Vec<u8>,
    /// Whether DEC's line drawing set is designated as G0 and as G1, and
    /// whether G1 is shifted in (SO), which a vt100 screen does not follow.
    graphics: [bool; 2],
    shifted: bool,
    /// Those the main screen's and the alternate one's saved cursor keeps
    /// (`ESC 7`, `?1049h`), and sets again when restored.
    saved_charsets: [([bool; 2], bool); 2],
    /// The bytes last followed with line drawing as Unicode, when there
    /// was any: see [`Stream::shown`].
    shown: Vec<u8>,
    drew_lines: bool,
    /// Whether the sequence just followed was a soft reset.
    soft_reset: bool,
    /// The bytes of a sequence or a character the output so far ends in
    /// the middle of, up to [`UNFINISHED`], without the controls in it,
    /// which the screen already shows done: see [`Stream::unfinished`].
    unfinished: Vec<u8>,
}
/// The most bytes kept of an unfinished sequence: enough for a terminal to
/// be in the same one.
const UNFINISHED: usize = 4096;
/// The most entries of a kitty keyboard's stack kept, as kitty keeps.
const KITTY_STACK: usize = 16;
#[derive(Default)]
enum Scan {
    #[default]
    Ground,
    Escape,
    /// A control sequence's bytes after `ESC [`, up to its last.
    Csi(Vec<u8>),
    /// One too long to follow, until its last byte.
    LongCsi,
    /// After `ESC (` or `ESC )`, which designates a set as G0 or G1.
    Designate(usize),
    /// After another intermediate, such as `#` in `ESC # 8`, until the
    /// last byte.
    Intermediate,
    /// A string (OSC, DCS, APC, PM, SOS), until BEL or ST; whether its last
    /// byte was ESC.
    Text(bool),
}
/// What a vt100 screen, which knows no soft reset (`CSI ! p`), is given for
/// its last byte: that byte, then what the reset does that the screen
/// keeps, as xterm does it: no origin mode or margins, the cursor staying
/// where it is (vt100 takes it home for those, so it is saved around
/// them), the cursor shown, replace mode, plain attributes and character
/// sets, the usual cursor keys and keypad, and autowrap.
const SOFT_RESET: &str =
    "p\x1b7\x1b[?6l\x1b[r\x1b8\x1b[?25h\x1b[4l\x1b[0m\x1b(B\x1b)B\x0f\x1b[?1l\x1b>\x1b[?7h";
/// What a byte drawn in DEC's line drawing set stands for, as xterm draws
/// it.
fn line_drawing(byte: u8) -> Option<&'static str> {
    const DRAWN: [&str; 32] = [
        "\u{a0}", "◆", "▒", "␉", "␌", "␍", "␊", "°", "±", "␤", "␋", "┘", "┐", "┌", "└", "┼", "⎺",
        "⎻", "─", "⎼", "⎽", "├", "┤", "┴", "┬", "│", "≤", "≥", "π", "≠", "£", "·",
    ];
    DRAWN.get(usize::from(byte.checked_sub(0x5f)?)).copied()
}
/// The longest control sequence followed; a longer one is not one of those.
const SCANNED: usize = 64;
impl Stream {
    /// Follows `bytes`.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.drew_lines = false;
        for (at, &byte) in bytes.iter().enumerate() {
            self.follow_shown(bytes, at, byte);
        }
    }
    /// Follows `bytes` up to the end of the first sequence that clears the
    /// scrollback, so that what comes after it can be told apart: how many
    /// it took. [`Stream::history_cleared`] says whether one did.
    pub fn feed_to_clear(&mut self, bytes: &[u8]) -> usize {
        self.history_cleared = false;
        self.drew_lines = false;
        for (at, &byte) in bytes.iter().enumerate() {
            self.follow_shown(bytes, at, byte);
            if self.history_cleared {
                return at + 1;
            }
        }
        bytes.len()
    }
    /// What a vt100 screen is given for `followed`, the bytes last
    /// followed: those same bytes, with what was drawn in DEC's line
    /// drawing set as the Unicode it stands for, as the screen knows no
    /// other set than its own, and a soft reset spelled out.
    pub fn shown<'a>(&'a self, followed: &'a [u8]) -> &'a [u8] {
        if self.drew_lines {
            &self.shown
        } else {
            followed
        }
    }
    /// What designates and shifts in the character sets a program left, as
    /// a terminal taking the output as it comes next must have them: none
    /// for the usual ones.
    pub fn charsets(&self) -> &'static str {
        match (self.graphics, self.shifted) {
            ([false, false], false) => "",
            ([false, false], true) => "\x0e",
            ([true, false], false) => "\x1b(0",
            ([true, false], true) => "\x1b(0\x0e",
            ([false, true], false) => "\x1b)0",
            ([false, true], true) => "\x1b)0\x0e",
            ([true, true], false) => "\x1b(0\x1b)0",
            ([true, true], true) => "\x1b(0\x1b)0\x0e",
        }
    }
    /// Keeps the character sets with the current screen's saved cursor.
    fn save_charsets(&mut self) {
        self.saved_charsets[usize::from(self.alternate)] = (self.graphics, self.shifted);
    }
    /// Sets again those the current screen's saved cursor keeps.
    fn restore_charsets(&mut self) {
        (self.graphics, self.shifted) = self.saved_charsets[usize::from(self.alternate)];
    }
    /// Follows `byte`, at `at` in `bytes`, keeping [`Stream::shown`].
    fn follow_shown(&mut self, bytes: &[u8], at: usize, byte: u8) {
        let drawn = self.follow(byte);
        if let Some(line) = drawn {
            if !self.drew_lines {
                self.drew_lines = true;
                self.shown.clear();
                self.shown.extend(&bytes[..at]);
            }
            self.shown.extend(line.as_bytes());
        } else if self.drew_lines {
            self.shown.push(byte);
        }
    }
    /// Follows `byte`: what a vt100 screen is given for it instead, when it
    /// is drawn in DEC's line drawing set or ends a soft reset.
    fn follow(&mut self, byte: u8) -> Option<&'static str> {
        let printed = matches!(self.scan, Scan::Ground) && self.utf8 == 0;
        self.utf8 = match byte {
            0x80..=0xbf => self.utf8.saturating_sub(1),
            0xc0..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf7 => 3,
            _ => 0,
        };
        self.scan = match (std::mem::take(&mut self.scan), byte) {
            // CAN and SUB end any sequence.
            (_, 0x18 | 0x1a) => Scan::Ground,
            (Scan::Text(escaped), _) => match byte {
                0x07 => Scan::Ground,
                b'\\' if escaped => Scan::Ground,
                _ => Scan::Text(byte == 0x1b),
            },
            (_, 0x1b) => Scan::Escape,
            (Scan::Ground, 0x0e | 0x0f) => {
                self.shifted = byte == 0x0e;
                Scan::Ground
            }
            (Scan::Ground, _) => Scan::Ground,
            (Scan::Escape, b'(' | b')') => Scan::Designate(usize::from(byte == b')')),
            (Scan::Designate(set), _) => {
                self.graphics[set] = byte == b'0';
                if (0x20..=0x2f).contains(&byte) {
                    Scan::Intermediate
                } else {
                    Scan::Ground
                }
            }
            (Scan::Escape, b'7') => {
                self.save_charsets();
                Scan::Ground
            }
            (Scan::Escape, b'8') => {
                self.restore_charsets();
                Scan::Ground
            }
            (Scan::Intermediate, 0x20..=0x2f) => Scan::Intermediate,
            (Scan::Intermediate, _) => Scan::Ground,
            (Scan::Escape, b'[') => Scan::Csi(std::mem::take(&mut self.spare)),
            (Scan::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Scan::Text(false),
            (Scan::Escape, 0x20..=0x2f) => Scan::Intermediate,
            (Scan::Escape, b'c') => {
                // What was shown so far of the bytes being followed stays.
                let (shown, drew_lines) = (std::mem::take(&mut self.shown), self.drew_lines);
                *self = Self {
                    shown,
                    drew_lines,
                    ..Self::default()
                };
                Scan::Ground
            }
            (Scan::Escape, _) => Scan::Ground,
            (Scan::Csi(mut sequence), 0x40..=0x7e) => {
                sequence.push(byte);
                self.csi(&sequence);
                sequence.clear();
                self.spare = sequence;
                Scan::Ground
            }
            (Scan::Csi(mut sequence), _) if sequence.len() < SCANNED => {
                sequence.push(byte);
                Scan::Csi(sequence)
            }
            (Scan::LongCsi, 0x40..=0x7e) => Scan::Ground,
            (Scan::Csi(_) | Scan::LongCsi, _) => Scan::LongCsi,
        };
        if self.at_rest() {
            self.unfinished.clear();
        } else if (byte >= 0x20 || byte == 0x1b) && self.unfinished.len() < UNFINISHED {
            self.unfinished.push(byte);
        }
        if std::mem::take(&mut self.soft_reset) {
            return Some(SOFT_RESET);
        }
        let graphics = self.graphics[usize::from(self.shifted)];
        (printed && graphics && matches!(self.scan, Scan::Ground))
            .then(|| line_drawing(byte))
            .flatten()
    }
    /// The bytes that bring a terminal to the middle of the sequence or the
    /// character the output so far ends in, so that what comes next ends
    /// it there too; none at rest.
    pub fn unfinished(&self) -> &[u8] {
        &self.unfinished
    }
    fn csi(&mut self, sequence: &[u8]) {
        let Some((&last, body)) = sequence.split_last() else {
            return;
        };
        let numbers = |text: &[u8]| -> Vec<u16> {
            text.split(|&byte| byte == b';')
                .map(|number| {
                    std::str::from_utf8(number)
                        .ok()
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(0)
                })
                .collect()
        };
        let current = usize::from(self.alternate);
        match (last, body.first()) {
            // DECSTBM; with nothing, or from the top to nothing, the whole
            // screen.
            (b'r', None | Some(b'0'..=b'9' | b';')) => {
                let region = match numbers(body)[..] {
                    [] | [0 | 1] | [0 | 1, 0] => None,
                    [top] => Some((top, 0)),
                    [top, bottom, ..] => Some((top, bottom)),
                };
                self.margins[current].region = region;
            }
            // DECSTR, a soft reset, ends them, the character sets and
            // those the saved cursor keeps, and turns autowrap on, as xterm
            // does; see [`SOFT_RESET`] for the screen's part.
            (b'p', Some(b'!')) => {
                self.margins[current] = Margins::default();
                (self.graphics, self.shifted) = ([false; 2], false);
                self.saved_charsets = Default::default();
                self.no_autowrap = false;
                self.soft_reset = true;
            }
            // ED and DECSED 3: the alternate screen has no scrollback.
            (b'J', _) if !self.alternate => {
                let params = body.strip_prefix(b"?").unwrap_or(body);
                if numbers(params) == [3] {
                    self.history_cleared = true;
                }
            }
            // The kitty keyboard's flags pushed, popped or set.
            (b'u', Some(&mark @ (b'>' | b'<' | b'='))) => {
                let params: Vec<u16> = body[1..]
                    .split(|&byte| byte == b';')
                    .map(|param| {
                        let first = param.split(|&byte| byte == b':').next().unwrap_or_default();
                        std::str::from_utf8(first)
                            .ok()
                            .and_then(|number| number.parse().ok())
                            .unwrap_or(0)
                    })
                    .collect();
                kitty(&mut self.kitty[current], mark, &params);
            }
            (b'h' | b'l', Some(b'?')) => {
                let set = last == b'h';
                for mode in numbers(&body[1..]) {
                    match mode {
                        6 => self.margins[usize::from(self.alternate)].origin = set,
                        // 1049 clears the alternate screen's margins and
                        // keyboard with it.
                        1049 => {
                            if set && !self.alternate {
                                self.save_charsets();
                            }
                            self.alternate = set;
                            if set {
                                self.margins[1] = Margins::default();
                                self.kitty[1].clear();
                            } else {
                                self.restore_charsets();
                            }
                        }
                        1048 if set => self.save_charsets(),
                        1048 => self.restore_charsets(),
                        1004 => self.focus = set,
                        7 => self.no_autowrap = !set,
                        47 | 1047 => self.alternate = set,
                        2026 if set => {
                            self.synchronized.get_or_insert_with(Instant::now);
                        }
                        2026 => self.synchronized = None,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    /// Whether text that reaches the last column goes on in the next row.
    pub fn autowrap(&self) -> bool {
        !self.no_autowrap
    }
    /// What sets autowrap as a program left it, on a terminal whose own is
    /// not known.
    pub fn autowrap_mode(&self) -> &'static str {
        if self.no_autowrap {
            "\x1b[?7l"
        } else {
            "\x1b[?7h"
        }
    }
    /// Whether the output so far ends between sequences and characters, so
    /// that what follows can be taken as it comes.
    pub fn at_rest(&self) -> bool {
        matches!(self.scan, Scan::Ground) && self.utf8 == 0
    }
    /// A new size gives both screens their whole height, as the parser does.
    pub fn resized(&mut self) {
        self.margins = [Margins::default(); 2];
    }
    /// The margins of the main or the alternate screen.
    pub fn margins(&self, alternate: bool) -> Margins {
        self.margins[usize::from(alternate)]
    }
    /// What sets the kitty keyboard's flags of the main or the alternate
    /// screen on a terminal on that screen whose own are not known: what it
    /// had pushed is popped first.
    pub fn keyboard(&self, alternate: bool) -> String {
        let mut out = String::from("\x1b[<99u");
        for flags in &self.kitty[usize::from(alternate)] {
            out.push_str(&format!("\x1b[>{flags}u"));
        }
        out
    }
    /// What sets the focus reports as a program left them.
    pub fn focus(&self) -> &'static str {
        if self.focus {
            "\x1b[?1004h"
        } else {
            "\x1b[?1004l"
        }
    }
}
/// Follows `CSI > flags u` (push), `CSI < n u` (pop) and
/// `CSI = flags ; how u` (set: 1 to, 2 add, 3 remove) on `stack`.
fn kitty(stack: &mut Vec<u16>, mark: u8, params: &[u16]) {
    let param = |at: usize, default: u16| {
        params
            .get(at)
            .copied()
            .filter(|&n| n > 0)
            .unwrap_or(default)
    };
    match mark {
        b'>' => {
            if stack.len() == KITTY_STACK {
                stack.remove(0);
            }
            stack.push(params.first().copied().unwrap_or(0));
        }
        b'<' => {
            let keep = stack.len().saturating_sub(usize::from(param(0, 1)));
            stack.truncate(keep);
        }
        _ => {
            let flags = params.first().copied().unwrap_or(0);
            if stack.is_empty() {
                stack.push(0);
            }
            if let Some(top) = stack.last_mut() {
                *top = match param(1, 1) {
                    2 => *top | flags,
                    3 => *top & !flags,
                    _ => flags,
                };
            }
        }
    }
}
/// What sets `margins`' region; nothing for the whole screen.
pub fn margins(margins: Margins) -> Vec<u8> {
    match margins.region {
        Some((top, 0)) => format!("\x1b[{top}r").into_bytes(),
        Some((top, bottom)) => format!("\x1b[{top};{bottom}r").into_bytes(),
        None => vec![],
    }
}
/// What gives a terminal that shows `screen` and takes the output as it
/// comes next what the screen keeps to itself: the cursor a program saved,
/// the margins and origin mode, with the cursor put back where it is.
pub fn raw_state(screen: &vt100::Screen, margins: Margins) -> Vec<u8> {
    let mut out = Vec::new();
    // The cursor a program saved (`ESC 7`), which the screen keeps to
    // itself, as restoring it on a copy shows.
    let mut probe = vt100::Parser::new(std::num::NonZeroU16::MIN, std::num::NonZeroU16::MIN, 0);
    *probe.screen_mut() = screen.clone();
    probe.process(b"\x1b8");
    let saved = probe.screen();
    let (row, col) = saved.cursor_position();
    out.extend(format!("\x1b[{};{}H\x1b[0m", row + 1, col + 1).as_bytes());
    out.extend(saved.attributes_formatted().as_bytes());
    out.extend(b"\x1b7");
    // Setting the margins moves the cursor too, which goes back where
    // it was as the screen's own state puts it, waiting to wrap at the
    // end of a full line included.
    out.extend(self::margins(margins));
    let top = margins.region.map_or(1, |(top, _)| top);
    out.extend(b"\x1b[0m");
    out.extend(screen.cursor_state_formatted().as_bytes());
    out.extend(screen.attributes_formatted().as_bytes());
    // Origin mode moves it home as it is set: it goes back counted from
    // the top margin.
    if margins.origin {
        let (row, col) = screen.cursor_position();
        let row = (row + 1).saturating_sub(top.max(1) - 1);
        out.extend(format!("\x1b[?6h\x1b[{row};{}H", col + 1).as_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A soft reset, which a vt100 screen ignores, is spelled out for it.
    #[test]
    fn a_soft_reset_is_followed_and_spelled_out() {
        let mut stream = Stream::default();
        stream.feed(b"\x1b[2;5r\x1b(0\x1b[?7l");
        let reset = b"\x1b[!pq";
        stream.feed(reset);
        assert_eq!(stream.margins(false), Margins::default());
        assert_eq!(stream.charsets(), "");
        assert_eq!(stream.autowrap_mode(), "\x1b[?7h");
        let shown = format!("\x1b[!{SOFT_RESET}q");
        assert_eq!(stream.shown(reset), shown.as_bytes());
        let mut screen = crate::terminal::parser::new_parser(10, 20);
        screen.process(b"\x1b[?1h\x1b[31m\x1b[2;5r\x1b[4;3H");
        screen.process(stream.shown(reset));
        // The cursor stays where it was, the `q` after it.
        assert_eq!(screen.screen().cursor_position(), (3, 3));
        assert!(!screen.screen().application_cursor());
        assert_eq!(screen.screen().fgcolor(), vt100::Color::Default);
    }
    #[test]
    fn line_drawing_is_shown_as_unicode() {
        let mut stream = Stream::default();
        let plain = b"\x1b[1mplain text";
        stream.feed(plain);
        assert!(std::ptr::eq(stream.shown(plain), plain.as_slice()));
        let ncurses = b"\x1b(0lqk\x1b(B x\x1b]0;q\x07";
        stream.feed(ncurses);
        let shown = "\x1b(0┌─┐\x1b(B x\x1b]0;q\x07";
        assert_eq!(stream.shown(ncurses), shown.as_bytes());
        assert_eq!(stream.charsets(), "");
        // Across reads, and through G1 shifted in.
        stream.feed(b"\x1b)");
        stream.feed(b"0");
        let shifted = b"\x0eqx\x0fq";
        stream.feed(shifted);
        assert_eq!(stream.shown(shifted), "\x0e─│\x0fq".as_bytes());
        stream.feed(b"\x1b(0\x0e");
        assert_eq!(stream.charsets(), "\x1b(0\x1b)0\x0e");
        stream.feed(b"\x1bc");
        assert_eq!(stream.charsets(), "");
        // A saved cursor keeps them, and `ESC # 8` restores no cursor.
        let restored = b"\x1b7\x1b(0l\x1b8q\x1b(0\x1b[?1049h\x1b(B\x1b[?1049lq\x1b#8q";
        stream.feed(restored);
        let shown = "\x1b7\x1b(0┌\x1b8q\x1b(0\x1b[?1049h\x1b(B\x1b[?1049l─\x1b#8─";
        assert_eq!(stream.shown(restored), shown.as_bytes());
    }

    #[test]
    fn clearing_the_scrollback_and_autowrap_are_followed() {
        let mut stream = Stream::default();
        stream.feed(b"\x1b[2J\x1b[1J");
        assert!(!stream.history_cleared);
        stream.feed(b"\x1b[H\x1b[2J\x1b[3J");
        assert!(std::mem::take(&mut stream.history_cleared));
        // Taken apart where it clears, so what follows can be told apart.
        let bytes = b"before\x1b[3Jafter";
        assert_eq!(stream.feed_to_clear(bytes), 10);
        assert!(stream.history_cleared);
        assert_eq!(stream.feed_to_clear(&bytes[10..]), 5);
        assert!(!stream.history_cleared);
        // Also the selective form; never on the alternate screen, which
        // has no scrollback.
        stream.feed(b"\x1b[?3J");
        assert!(std::mem::take(&mut stream.history_cleared));
        stream.feed(b"\x1b[?1049h\x1b[3J\x1b[?1049l");
        assert!(!stream.history_cleared);
        assert!(stream.autowrap());
        stream.feed(b"\x1b[?7l");
        assert!(!stream.autowrap());
        stream.feed(b"\x1b[?7h");
        assert!(stream.autowrap());
    }
    #[test]
    fn each_screen_keeps_its_own_keyboard_flags() {
        let mut stream = Stream::default();
        stream.feed(b"\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[=4;2u\x1b[>8u\x1b[<u");
        assert_eq!(stream.keyboard(false), "\x1b[<99u\x1b[>1u");
        assert_eq!(stream.keyboard(true), "\x1b[<99u\x1b[>7u");
        // A new alternate screen starts with none of its own.
        stream.feed(b"\x1b[?1049l\x1b[?1049h");
        assert_eq!(stream.keyboard(true), "\x1b[<99u");
        stream.feed(b"\x1b[?1004h");
        assert_eq!(stream.focus(), "\x1b[?1004h");
        // A reset of the terminal ends them all.
        stream.feed(b"\x1bc");
        assert_eq!(stream.keyboard(false), "\x1b[<99u");
        assert_eq!(stream.focus(), "\x1b[?1004l");
    }

    #[test]
    fn what_the_output_ends_in_the_middle_of_is_kept_without_its_controls() {
        let mut stream = Stream::default();
        // A line feed inside a sequence is done at once, on the screen.
        stream.feed(b"text\x1b[1\n;3");
        assert_eq!(stream.unfinished(), b"\x1b[1;3");
        stream.feed(b"1m");
        assert!(stream.at_rest());
        assert_eq!(stream.unfinished(), b"");
        stream.feed("\x1b]0;título\u{7}é".as_bytes());
        stream.feed(&"é".as_bytes()[..1]);
        assert_eq!(stream.unfinished(), &"é".as_bytes()[..1]);
        stream.feed(&"é".as_bytes()[1..]);
        stream.feed(b"\x1b]2;");
        assert_eq!(stream.unfinished(), b"\x1b]2;");
        stream.feed(b"\x07");
        // A sequence too long to follow is still one until its last byte.
        stream.feed(b"\x1b[");
        stream.feed(&[b'1'; 100]);
        assert!(!stream.at_rest());
        assert_eq!(stream.unfinished().len(), 102);
        stream.feed(b"m");
        assert!(stream.at_rest());
    }
}
