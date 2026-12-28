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
/// of the whole terminal (`ESC c`), which ends the modes a program set.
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
}
#[derive(Default)]
enum Scan {
    #[default]
    Ground,
    Escape,
    /// A control sequence's bytes after `ESC [`, up to its last.
    Csi(Vec<u8>),
    /// A string (OSC, DCS, APC, PM, SOS), until BEL or ST; whether its last
    /// byte was ESC.
    Text(bool),
}
/// The longest control sequence followed; a longer one is not one of those.
const SCANNED: usize = 64;
impl Stream {
    /// Follows `bytes`; true if they reset the terminal.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        let mut reset = false;
        for &byte in bytes {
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
                (Scan::Ground, _) => Scan::Ground,
                (Scan::Escape, b'[') => Scan::Csi(vec![]),
                (Scan::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Scan::Text(false),
                // An intermediate such as `(` in `ESC ( B`, before the last.
                (Scan::Escape, 0x20..=0x2f) => Scan::Escape,
                (Scan::Escape, b'c') => {
                    *self = Self::default();
                    reset = true;
                    Scan::Ground
                }
                (Scan::Escape, _) => Scan::Ground,
                (Scan::Csi(mut sequence), 0x40..=0x7e) => {
                    sequence.push(byte);
                    self.csi(&sequence);
                    Scan::Ground
                }
                (Scan::Csi(mut sequence), _) if sequence.len() < SCANNED => {
                    sequence.push(byte);
                    Scan::Csi(sequence)
                }
                (Scan::Csi(_), _) => Scan::Ground,
            };
        }
        reset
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
            // DECSTR, a soft reset, ends them.
            (b'p', Some(b'!')) => self.margins[current] = Margins::default(),
            (b'h' | b'l', Some(b'?')) => {
                let set = last == b'h';
                for mode in numbers(&body[1..]) {
                    match mode {
                        6 => self.margins[usize::from(self.alternate)].origin = set,
                        // 1049 clears the alternate screen's margins with it.
                        1049 => {
                            self.alternate = set;
                            if set {
                                self.margins[1] = Margins::default();
                            }
                        }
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
    let top = match margins.region {
        Some((top, 0)) => {
            out.extend(format!("\x1b[{top}r").as_bytes());
            top
        }
        Some((top, bottom)) => {
            out.extend(format!("\x1b[{top};{bottom}r").as_bytes());
            top
        }
        None => 1,
    };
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
