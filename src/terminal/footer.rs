//! Reserve help rows while forwarding the original terminal protocols.

use crate::i18n::Text;
use crate::terminal::gauges;
use crate::terminal::status::{Notice, Tone};
use crate::terminal::stream::Stream;
use std::io::{self, Write};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy)]
struct Margins {
    top: u16,
    bottom: u16,
    origin: bool,
}
enum Decode {
    Ground,
    Escape,
    /// After an intermediate such as `(` in `ESC ( B`, until the last
    /// byte: nothing goes in between.
    EscapeIntermediate,
    Csi(Vec<u8>),
    String {
        osc: bool,
        escaped: bool,
        bytes: Vec<u8>,
    },
}

pub struct Footer {
    tabs: Vec<String>,
    current_tab: usize,
    /// The tab chosen with the arrows after the prefix, not opened yet.
    picked: Option<usize>,
    cols: u16,
    rows: u16,
    margins: [Margins; 2],
    alternate: usize,
    decode: Decode,
    utf8_tail: u8,
    sgr: Vec<u8>,
    saved_sgr: Vec<u8>,
    hyperlink: Vec<u8>,
    dirty: bool,
    /// The host, status and prefix it was last drawn with: another of them
    /// draws it again.
    drawn_with: Option<(String, Notice, bool)>,
    needs_reserve: bool,
    owned_screen: bool,
    selection: bool,
    /// The buffer a control sequence is read into, kept between them.
    spare: Vec<u8>,
    /// The character sets the shell's output left, which the chrome is
    /// drawn without: see [`Stream::charsets`].
    charsets: &'static str,
    /// The catalog the frame and the help rows are drawn with.
    text: &'static Text,
    /// The server's gauges and whether they have a row: decided when the
    /// attachment starts, so the shell area never changes for them later.
    gauges: gauges::View,
    gauges_row: bool,
    /// Which parts of the frame are shown; chosen before the attachment
    /// draws anything, like the gauges' row.
    chrome: Chrome,
}
impl Footer {
    pub fn new(cols: u16, rows: u16, text: &'static Text) -> Self {
        let content = content_rows(rows, false, Chrome::default());
        Self {
            text,
            tabs: vec![],
            current_tab: 0,
            picked: None,
            cols: cols.max(1),
            rows: rows.max(1),
            margins: [Margins {
                top: 1,
                bottom: content,
                origin: false,
            }; 2],
            alternate: 0,
            decode: Decode::Ground,
            utf8_tail: 0,
            sgr: vec![],
            saved_sgr: vec![],
            hyperlink: vec![],
            dirty: true,
            drawn_with: None,
            needs_reserve: true,
            owned_screen: false,
            selection: false,
            spare: Vec::new(),
            charsets: "",
            gauges: gauges::View::default(),
            gauges_row: false,
            chrome: Chrome::default(),
        }
    }
    pub fn content_rows(&self) -> u16 {
        content_rows(self.rows, self.gauges_row, self.chrome)
    }
    /// The terminal's columns, as last given to [`Footer::resize`].
    pub fn cols(&self) -> u16 {
        self.cols
    }
    /// And its rows.
    pub fn rows(&self) -> u16 {
        self.rows
    }
    /// Shows or hides the tab frame and the footer. Only before the
    /// attachment draws anything: the shell area is sized once with it.
    pub fn with_chrome(mut self, chrome: Chrome) -> Self {
        let old = self.content_rows();
        self.chrome = chrome;
        self.relayout(old);
        self
    }
    /// Shows `view` in the gauges' row, if there is one. Returns whether
    /// the row has to be drawn again.
    pub fn set_gauges(&mut self, view: gauges::View) -> bool {
        if view == self.gauges {
            return false;
        }
        self.gauges = view;
        self.dirty = self.dirty || self.gauges_row;
        self.gauges_row
    }
    /// Draws the gauges' row alone and leaves the cursor hidden: for a
    /// frozen view, where nothing else of the footer changed and the live
    /// cursor and margins must not be restored over it.
    pub fn draw_gauges_only(&self, out: &mut impl Write) -> io::Result<()> {
        if !self.gauges_row || !self.chrome.footer || self.rows < GAUGES_MIN_ROWS {
            return Ok(());
        }
        write!(
            out,
            "\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[{};1H\x1b[0;38;5;252m\x1b[2K{}\x1b[0m",
            // Above the status row, which stays last.
            self.rows.saturating_sub(1),
            gauges::row(
                &self.gauges,
                self.text,
                usize::from(self.cols.saturating_sub(1))
            )
        )?;
        out.flush()
    }
    /// Gives the gauges a row of their own. Only before the attachment
    /// draws anything: the shell area is sized once, with the row in it.
    pub fn with_gauges_row(mut self) -> Self {
        let old = self.content_rows();
        self.gauges_row = true;
        self.relayout(old);
        self
    }
    pub fn header_rows(&self) -> u16 {
        header_rows(self.rows, self.chrome)
    }
    pub fn set_tabs(&mut self, current: usize, titles: Vec<String>) {
        self.tabs = titles;
        self.current_tab = current;
        self.dirty = true;
    }
    /// Marks the tab chosen with the arrows, which the frame shows as the
    /// selected one and the status row names, or none.
    pub fn set_picked(&mut self, picked: Option<usize>) {
        if picked != self.picked {
            self.picked = picked;
            self.dirty = true;
        }
    }
    pub fn rename_current(&mut self, title: String) {
        if let Some(current) = self.tabs.get_mut(self.current_tab) {
            *current = title;
        }
        self.dirty = true;
    }
    pub fn resize(&mut self, cols: u16, rows: u16) -> bool {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if (cols, rows) == (self.cols, self.rows) {
            return false;
        }
        let old = self.content_rows();
        self.cols = cols;
        self.rows = rows;
        self.relayout(old);
        true
    }
    /// Moves the scroll margins from a shell area `old` rows tall to the
    /// current one, keeping a margin the application set inside it.
    fn relayout(&mut self, old: u16) {
        let content = self.content_rows();
        for margin in &mut self.margins {
            margin.top = margin.top.min(content.saturating_sub(1).max(1));
            margin.bottom = if margin.bottom == old {
                content
            } else {
                margin.bottom.min(content).max(margin.top + 1)
            };
        }
        self.dirty = true;
        self.needs_reserve = true;
    }
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }
    /// Keep the physical alternate screen owned by assh, including when a
    /// remote application enters or leaves its own logical alternate screen.
    /// Brings the terminal back to a tab's shell, which shows `screen` and
    /// whose output `stream` followed: the screen it is on, the screen,
    /// what it keeps to itself, and the modes of the terminal a program
    /// set; then the sequence or character the output ends in the middle
    /// of, so that what comes next ends it here too. A throwaway parser
    /// takes them: the real one, with its scrollback, has them already.
    pub fn bring_back(
        &mut self,
        screen: &vt100::Screen,
        stream: &Stream,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        let alternate = screen.alternate_screen();
        let mut parser = crate::terminal::parser::new_parser(self.content_rows(), self.cols);
        let mut scratch = Stream::default();
        let mut restored = Vec::new();
        // The main screen's margins, then the alternate one, which the
        // screen's own state does not change to.
        if alternate {
            restored.extend(crate::terminal::stream::margins(stream.margins(false)));
            restored.extend(b"\x1b[?1049h");
        }
        restored.extend(screen.state_formatted().into_bytes());
        restored.extend(crate::terminal::stream::raw_state(
            screen,
            stream.margins(alternate),
        ));
        // The character sets last, after the screen's text, which has the
        // lines they draw already as Unicode.
        restored.extend(stream.charsets().as_bytes());
        self.output(&restored, &mut parser, &mut scratch, out)?;
        out.extend(stream.keyboard(alternate).as_bytes());
        out.extend(stream.focus().as_bytes());
        out.extend(stream.autowrap_mode().as_bytes());
        self.output(stream.unfinished(), &mut parser, &mut scratch, out)
    }
    pub fn own_screen(&mut self, screen: &vt100::Screen, out: &mut impl Write) -> io::Result<()> {
        self.owned_screen = true;
        out.write_all(b"\x1b[?1049h\x1b[?1007l\x1b[2J\x1b[H")?;
        self.mouse_capture(screen, out)
    }
    pub fn boundary(&self) -> bool {
        self.safe_boundary()
    }
    pub fn select_locally(
        &mut self,
        selected: bool,
        screen: &vt100::Screen,
        out: &mut impl Write,
    ) -> io::Result<()> {
        self.selection = selected;
        self.mouse_capture(screen, out)
    }
    fn mouse_capture(&self, screen: &vt100::Screen, out: &mut impl Write) -> io::Result<()> {
        if !self.owned_screen {
            return Ok(());
        }
        out.write_all(b"\x1b[?9;1000;1002;1003;1005;1006;1015;1016l\x1b[?1007l")?;
        if !self.selection {
            let tracking = match screen.mouse_protocol_mode() {
                vt100::MouseProtocolMode::AnyMotion => 1003,
                vt100::MouseProtocolMode::ButtonMotion => 1002,
                _ => 1000,
            };
            write!(out, "\x1b[?{tracking};1006h")?;
        }
        Ok(())
    }
    /// Draw only the application rows. The live parser and its scrollback
    /// remain untouched, and the header/footer never enter terminal history.
    /// With the terminal's `autowrap` on, a row that goes on in the next is
    /// written into it, as tmux redraws one, so that the terminal copies a
    /// long line selected across them as one.
    pub fn paint_view(
        &self,
        screen: &vt100::Screen,
        autowrap: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        self.plain_text(out)?;
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0m")?;
        // Margins of all the rows, so that a row written into the next one
        // never scrolls a program's region instead.
        let header = self.header_rows();
        write!(out, "\x1b[{};{}r", header + 1, header + self.content_rows())?;
        let mut previous = None;
        // Whether the row before was written to its last column, leaving
        // the cursor waiting to wrap.
        let mut filled = false;
        for row in 0..self.content_rows() {
            if !(autowrap && filled && row > 0 && screen.row_wrapped(row - 1)) {
                write!(out, "\x1b[{};1H", row + self.header_rows() + 1)?;
            }
            let mut written = 0;
            for col in 0..self.cols {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let style = (
                    cell.fgcolor(),
                    cell.bgcolor(),
                    cell.bold(),
                    cell.italic(),
                    cell.underline(),
                    cell.inverse(),
                    cell.dim(),
                );
                if previous != Some(style) {
                    out.write_all(b"\x1b[0m")?;
                    for (on, code) in [
                        (style.2, 1),
                        (style.6, 2),
                        (style.3, 3),
                        (style.4, 4),
                        (style.5, 7),
                    ] {
                        if on {
                            write!(out, "\x1b[{code}m")?;
                        }
                    }
                    for (color, base) in [(style.0, 38), (style.1, 48)] {
                        match color {
                            vt100::Color::Default => {}
                            vt100::Color::Idx(index) => write!(out, "\x1b[{base};5;{index}m")?,
                            vt100::Color::Rgb(r, g, b) => {
                                write!(out, "\x1b[{base};2;{r};{g};{b}m")?
                            }
                        }
                    }
                    previous = Some(style);
                }
                out.write_all(if cell.has_contents() {
                    cell.contents().as_bytes()
                } else {
                    b" "
                })?;
                written += if cell.is_wide() { 2 } else { 1 };
            }
            filled = written == self.cols;
        }
        let margin = self.margins[self.alternate];
        write!(
            out,
            "\x1b[{};{}r",
            margin.top + header,
            margin.bottom + header
        )?;
        self.restore(screen, out)
    }
    pub fn reset_stream(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.decode = Decode::Ground;
        self.utf8_tail = 0;
        self.sgr.clear();
        self.hyperlink.clear();
        self.alternate = 0;
        self.margins = [Margins {
            top: 1,
            bottom: self.content_rows(),
            origin: false,
        }; 2];
        if self.owned_screen {
            out.write_all(b"\x18\x1b\\\x1b[?6l")?;
        } else {
            out.write_all(b"\x18\x1b\\\x1b[?1049l\x1b[?6l")?;
        }
        self.dirty = true;
        Ok(())
    }
    pub fn reserve(&mut self, screen: &vt100::Screen, out: &mut impl Write) -> io::Result<()> {
        if !self.safe_boundary() {
            return Ok(());
        }
        let margin = self.margins[self.alternate];
        write!(
            out,
            "\x1b[{};{}r",
            margin.top + self.header_rows(),
            margin.bottom + self.header_rows()
        )?;
        self.restore(screen, out)?;
        self.mouse_capture(screen, out)?;
        self.needs_reserve = false;
        Ok(())
    }
    /// Protocol strings (OSC/DCS/APC), CSI and UTF-8 may be split over any reads.
    /// Never inject a footer inside one of these units.
    /// Passes the shell's output on, kept off the chrome, as `parser` and
    /// `stream` follow it.
    pub fn output(
        &mut self,
        bytes: &[u8],
        parser: &mut vt100::Parser,
        stream: &mut Stream,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let process = |range: &[u8], parser: &mut vt100::Parser, stream: &mut Stream| {
            stream.feed(range);
            parser.process(stream.shown(range));
            stream.charsets()
        };
        let mut forwarded = Vec::with_capacity(bytes.len() + 128);
        let mut parsed = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            let state = std::mem::replace(&mut self.decode, Decode::Ground);
            match state {
                Decode::Ground => {
                    if byte == 27 {
                        self.decode = Decode::Escape;
                    } else {
                        self.track_utf8(byte);
                    }
                    forwarded.push(byte);
                }
                Decode::EscapeIntermediate => {
                    forwarded.push(byte);
                    if (0x20..=0x2f).contains(&byte) {
                        self.decode = Decode::EscapeIntermediate;
                    }
                }
                Decode::Escape => match byte {
                    b'[' => self.decode = Decode::Csi(std::mem::take(&mut self.spare)),
                    0x20..=0x2f => {
                        forwarded.push(byte);
                        self.decode = Decode::EscapeIntermediate;
                    }
                    b']' | b'P' | b'_' | b'^' | b'X' => {
                        forwarded.push(byte);
                        self.decode = Decode::String {
                            osc: byte == b']',
                            escaped: false,
                            bytes: vec![27, byte],
                        };
                    }
                    _ => {
                        forwarded.push(byte);
                        if byte == b'7' {
                            self.saved_sgr = self.sgr.clone();
                        }
                        if byte == b'8' {
                            self.sgr = self.saved_sgr.clone();
                        }
                        if byte == b'c' {
                            self.charsets = process(&bytes[parsed..=index], parser, stream);
                            parsed = index + 1;
                            self.sgr.clear();
                            self.hyperlink.clear();
                            self.alternate = 0;
                            self.margins = [Margins {
                                top: 1,
                                bottom: self.content_rows(),
                                origin: false,
                            }; 2];
                            if self.owned_screen {
                                self.own_screen(parser.screen(), &mut forwarded)?;
                            }
                            self.reserve(parser.screen(), &mut forwarded)?;
                        }
                    }
                },
                Decode::Csi(mut sequence) => {
                    sequence.push(byte);
                    if (0x40..=0x7e).contains(&byte) {
                        self.charsets = process(&bytes[parsed..=index], parser, stream);
                        parsed = index + 1;
                        self.csi(&sequence, parser.screen(), stream, &mut forwarded)?;
                        sequence.clear();
                        self.spare = sequence;
                    } else if sequence.len() > 256 {
                        forwarded.push(b'[');
                        forwarded.extend(&sequence);
                        sequence.clear();
                        self.spare = sequence;
                    } else {
                        self.decode = Decode::Csi(sequence);
                    }
                }
                Decode::String {
                    osc,
                    escaped,
                    mut bytes,
                } => {
                    forwarded.push(byte);
                    if bytes.len() < 8192 {
                        bytes.push(byte);
                    }
                    if (osc && byte == 7) || (escaped && byte == b'\\') {
                        if osc && bytes.starts_with(b"\x1b]8;") && bytes.len() < 8192 {
                            self.hyperlink = bytes;
                        }
                    } else {
                        self.decode = Decode::String {
                            osc,
                            escaped: byte == 27,
                            bytes,
                        };
                    }
                }
            }
        }
        self.charsets = process(&bytes[parsed..], parser, stream);
        out.write_all(&forwarded)?;
        // Text alone stays within the shell's rows, whose margins keep it
        // off the chrome: only a control or an escape can reach it.
        if bytes.iter().any(|&byte| reaches_chrome(byte)) {
            self.dirty = true;
        }
        Ok(())
    }
    fn csi(
        &mut self,
        sequence: &[u8],
        screen: &vt100::Screen,
        stream: &Stream,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        let (&last, body) = sequence.split_last().unwrap();
        if self.owned_screen && matches!(last, b'h' | b'l') && body.starts_with(b"?") {
            let set = last == b'h';
            let modes = String::from_utf8_lossy(&body[1..]);
            let mut first = true;
            for mode in modes.split(';') {
                if !first {
                    out.push(27);
                }
                first = false;
                match mode {
                    "47" | "1047" | "1049" => {
                        out.extend(b"[?6l");
                        if mode == "1049" {
                            if set {
                                self.saved_sgr = self.sgr.clone();
                            } else {
                                self.sgr = self.saved_sgr.clone();
                            }
                        }
                        self.alternate = usize::from(set);
                        self.paint_view(screen, stream.autowrap(), out)?;
                        self.reserve(screen, out)?;
                        // The terminal stays on one screen: each of the
                        // shell's has its own keyboard flags, set here.
                        out.extend(stream.keyboard(set).as_bytes());
                    }
                    "9" | "1000" | "1002" | "1003" | "1005" | "1006" | "1007" | "1015" | "1016" => {
                        out.extend(b"[?1007l");
                        self.mouse_capture(screen, out)?;
                    }
                    _ => {
                        write!(out, "[?{mode}{}", char::from(last))?;
                        if mode == "6" {
                            self.margins[self.alternate].origin = set;
                        }
                    }
                }
            }
            return Ok(());
        }
        if last == b'r' && body.iter().all(|b| b.is_ascii_digit() || *b == b';') {
            let text = String::from_utf8_lossy(body);
            let mut parts = text.split(';');
            let top = parts
                .next()
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| *n > 0)
                .unwrap_or(1)
                .min(self.content_rows().saturating_sub(1).max(1));
            let bottom = parts
                .next()
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| *n > 0)
                .unwrap_or(self.content_rows())
                .min(self.content_rows())
                .max(top + 1);
            self.margins[self.alternate].top = top;
            self.margins[self.alternate].bottom = bottom;
            write!(
                out,
                "[{};{}r",
                top + self.header_rows(),
                bottom + self.header_rows()
            )?;
            return Ok(());
        }
        if matches!(last, b'H' | b'f' | b'd' | b'A' | b'B' | b'E' | b'F' | b'e')
            && body.iter().all(|b| b.is_ascii_digit() || *b == b';')
        {
            let (row, col) = screen.cursor_position();
            let row = if self.margins[self.alternate].origin {
                row.saturating_sub(self.margins[self.alternate].top - 1) + 1
            } else {
                row + self.header_rows() + 1
            };
            write!(
                out,
                "[{};{}H",
                row,
                col.min(self.cols.saturating_sub(1)) + 1
            )?;
            return Ok(());
        }
        out.push(b'[');
        out.extend(sequence);
        // A soft reset (`CSI ! p`, as `reset` sends) gives the terminal the
        // whole screen to scroll: the shell's rows are reserved again.
        if sequence == b"!p" {
            self.sgr.clear();
            self.margins[self.alternate] = Margins {
                top: 1,
                bottom: self.content_rows(),
                origin: false,
            };
            return self.reserve(screen, out);
        }
        if last == b'm' {
            // One that starts with a reset, as `0;32m` does, replaces all
            // that came before it.
            if body.is_empty() || body == b"0" || body.starts_with(b"0;") || body.starts_with(b";")
            {
                self.sgr.clear();
            }
            self.sgr.extend(b"\x1b[");
            self.sgr.extend(sequence);
            // Past that, what the screen knows of them stands for them.
            if self.sgr.len() > SGR_LIMIT {
                self.sgr = screen.attributes_formatted().into_bytes();
            }
        }
        if (last == b'h' || last == b'l') && body.starts_with(b"?") {
            let set = last == b'h';
            for mode in String::from_utf8_lossy(&body[1..]).split(';') {
                match mode {
                    "6" => self.margins[self.alternate].origin = set,
                    "47" | "1047" | "1049" => {
                        if mode == "1049" {
                            if set {
                                self.saved_sgr = self.sgr.clone();
                            } else {
                                self.sgr = self.saved_sgr.clone();
                            }
                        }
                        self.alternate = usize::from(set);
                        self.reserve(screen, out)?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn track_utf8(&mut self, byte: u8) {
        if self.utf8_tail > 0 && byte & 0xc0 == 0x80 {
            self.utf8_tail -= 1;
            return;
        }
        self.utf8_tail = match byte {
            0xc2..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf4 => 3,
            _ => 0,
        };
    }
    fn safe_boundary(&self) -> bool {
        matches!(self.decode, Decode::Ground) && self.utf8_tail == 0
    }
    /// Takes the terminal out of a line drawing set the shell's output
    /// may have left it in, for text of its own; [`Footer::restore`] puts
    /// back the one it is in. Always, as output held back, as in the
    /// history view, may have left the terminal in another one.
    fn plain_text(&self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(b"\x1b(B\x1b)B\x0f")
    }
    fn restore(&self, screen: &vt100::Screen, out: &mut impl Write) -> io::Result<()> {
        let margin = self.margins[self.alternate];
        // Do not use DECSC/DECRC: the remote application owns its saved cursor.
        let mut cursor = screen.cursor_state_formatted();
        if margin.origin {
            out.write_all(b"\x1b[?6h")?;
        }
        cursor = translate_cursor(
            &cursor,
            if margin.origin { margin.top } else { 1 },
            if margin.origin { 0 } else { self.header_rows() },
        );
        out.write_all(cursor.as_bytes())?;
        out.write_all(screen.attributes_formatted().as_bytes())?;
        out.write_all(&self.sgr)?;
        if !self.hyperlink.is_empty() {
            out.write_all(&self.hyperlink)?;
        }
        out.write_all(self.charsets.as_bytes())
    }
    pub fn draw(
        &mut self,
        screen: &vt100::Screen,
        host: &str,
        status: &Notice,
        prefix: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let same =
            self.drawn_with
                .as_ref()
                .is_some_and(|(drawn_host, drawn_status, drawn_prefix)| {
                    drawn_host == host && drawn_status == status && *drawn_prefix == prefix
                });
        if !same {
            self.dirty = true;
        }
        if !self.dirty || !self.safe_boundary() {
            return Ok(());
        }
        self.drawn_with = Some((host.to_string(), status.clone(), prefix));
        if self.needs_reserve {
            self.reserve(screen, out)?;
        }
        let height = self
            .rows
            .saturating_sub(self.content_rows() + self.header_rows());
        if height == 0 && self.header_rows() == 0 {
            self.dirty = false;
            return Ok(());
        }
        self.plain_text(out)?;
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0;38;5;252m")?;
        // The header is drawn even when the footer is hidden, and the other
        // way round.
        self.draw_header(host, out)?;
        // The status row is the last, so status and prompts stay where
        // they always are; the gauges sit above it, a blank row apart from
        // the shell.
        let gauges = self.gauges_row && self.chrome.footer && self.rows >= GAUGES_MIN_ROWS;
        for offset in 0..height {
            write!(
                out,
                "\x1b[{};1H\x1b[0;38;5;252m\x1b[2K",
                self.header_rows() + self.content_rows() + offset + 1
            )?;
            let below = height - offset;
            if gauges && below == 2 {
                let width = usize::from(self.cols.saturating_sub(1));
                out.write_all(gauges::row(&self.gauges, self.text, width).as_bytes())?;
            } else if !gauges || below == 1 {
                self.draw_status_row(host, status, prefix, out)?;
            }
        }
        self.restore(screen, out)?;
        out.flush()?;
        self.dirty = false;
        Ok(())
    }
    pub fn prompt_line(
        &mut self,
        screen: &vt100::Screen,
        label: &str,
        text: &str,
        out: &mut impl Write,
    ) -> io::Result<()> {
        self.invalidate();
        self.draw(screen, "", &Notice::ok(""), false, out)?;
        let line = fit(&format!("{label}{text}"), self.cols.saturating_sub(1));
        write!(
            out,
            // A hyperlink the shell left open must not take the prompt in.
            "\x1b[?6l\x1b]8;;\x1b\\\x1b[0;38;5;252m\x1b[{};1H\x1b[2K{}\x1b[?25h",
            self.prompt_row(),
            line
        )?;
        out.flush()?;
        self.invalidate();
        Ok(())
    }
    /// The row a prompt is typed on, the last: the status row, or, with the
    /// footer hidden, the shell's last, which the caller paints back
    /// afterwards.
    fn prompt_row(&self) -> u16 {
        self.rows
    }
    /// Paints the shell's last row back from `screen`, after a prompt wrote
    /// over it with the footer hidden.
    pub fn repaint_prompt_row(
        &self,
        screen: &vt100::Screen,
        out: &mut impl Write,
    ) -> io::Result<()> {
        if self.chrome.footer {
            return Ok(());
        }
        let row = self.prompt_row() - self.header_rows() - 1;
        self.plain_text(out)?;
        write!(
            out,
            // The row comes back without the shell's open hyperlink, which
            // the restore below opens again for what the shell writes next.
            "\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0m\x1b[{};1H\x1b[2K",
            self.prompt_row()
        )?;
        if let Some(line) = screen.rows_formatted(0, self.cols).nth(usize::from(row)) {
            out.write_all(line.as_ref())?;
        }
        out.write_all(b"\x1b[0m")?;
        self.restore(screen, out)?;
        out.flush()
    }
    /// Draws `lines` over the shell's rows at `rect`, when the shell's
    /// output is at a point where that is safe; says whether it was drawn.
    pub fn draw_overlay(
        &self,
        screen: &vt100::Screen,
        rect: crate::terminal::progress::Rect,
        lines: &[String],
        out: &mut impl Write,
    ) -> io::Result<bool> {
        if !self.safe_boundary() {
            return Ok(false);
        }
        self.plain_text(out)?;
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0;48;5;236;38;5;252m")?;
        for (row, line) in (rect.top..rect.top.saturating_add(rect.height)).zip(lines) {
            if row >= self.content_rows() {
                break;
            }
            write!(
                out,
                "\x1b[{};{}H{line}",
                self.header_rows() + row + 1,
                rect.left + 1
            )?;
        }
        out.write_all(b"\x1b[0m")?;
        self.restore(screen, out)?;
        Ok(true)
    }
    /// Paints the shell's rows `first..first + count` back from `screen`,
    /// after something was drawn over them.
    pub fn paint_rows(
        &self,
        screen: &vt100::Screen,
        first: u16,
        count: u16,
        out: &mut impl Write,
    ) -> io::Result<()> {
        self.plain_text(out)?;
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0m")?;
        let end = first.saturating_add(count).min(self.content_rows());
        for (row, line) in screen
            .rows_formatted(0, self.cols)
            .enumerate()
            .skip(usize::from(first))
            .take(usize::from(end.saturating_sub(first)))
        {
            // Rows are few and short: the index always fits.
            let row = u16::try_from(row).unwrap_or(u16::MAX);
            write!(
                out,
                "\x1b[{};1H\x1b[0m\x1b[2K",
                self.header_rows() + row + 1
            )?;
            out.write_all(line.as_ref())?;
        }
        out.write_all(b"\x1b[0m")?;
        self.restore(screen, out)
    }
    fn draw_header(&self, host: &str, out: &mut impl Write) -> io::Result<()> {
        let height = self.header_rows();
        if height == 0 {
            return Ok(());
        }
        // The dashboard's tabs: on the terminal's own background, the
        // selected one bold in purple, the rest grey, then a blank row.
        let fallback = [host.to_string()];
        let titles = if self.tabs.is_empty() {
            &fallback[..]
        } else {
            &self.tabs[..]
        };
        let index = self
            .picked
            .unwrap_or(self.current_tab)
            .min(titles.len() - 1);
        out.write_all(b"\x1b[1;1H\x1b[0m\x1b[2K")?;
        let width = usize::from(self.cols.saturating_sub(1));
        for piece in tab_strip(titles, index, width) {
            out.write_all(if piece.active {
                TAB_SELECTED
            } else {
                TAB_OTHER
            })?;
            out.write_all(piece.text.as_bytes())?;
        }
        if height >= 2 {
            out.write_all(b"\x1b[2;1H\x1b[0m\x1b[2K")?;
        }
        // The footer is drawn next, in its own colours.
        out.write_all(b"\x1b[0;38;5;252m")?;
        Ok(())
    }
    /// The status row: the host, what is going on, and how to get the
    /// shortcuts.
    fn draw_status_row(
        &self,
        host: &str,
        status: &Notice,
        prefix: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let width = self.cols.saturating_sub(1);
        let picked = self.picked.and_then(|i| Some((i, self.tabs.get(i)?)));
        let guide = if let Some((i, title)) = picked {
            // Named here too, as the frame may be hidden.
            let room = usize::from(width / 3).max(8);
            let title = fit(title, u16::try_from(room).unwrap_or(u16::MAX));
            format!(" ← {i} {title} → · {} ", self.text.term.pick_hint)
        } else if prefix {
            format!(" {} ", self.text.term.prefix_active)
        } else {
            format!(" {} ", self.text.term.prefix_hint)
        };
        let guide = guide.as_str();
        let remaining = usize::from(width).saturating_sub(text_width(guide) + 1);
        let left = fit(&format!(" ● {host}  ·  {}", status.text), remaining as u16);
        let color = match status.tone {
            Tone::Error => 210,
            Tone::Busy => 221,
            Tone::Ok => 114,
        };
        write!(
            out,
            "\x1b[38;5;{color}m{}{}\x1b[1;38;5;159;48;5;24m{}",
            left,
            " ".repeat(usize::from(width).saturating_sub(text_width(&left) + text_width(guide))),
            fit(guide, width)
        )
    }
    /// Translate terminal replies/mouse positions from the physical viewport.
    pub fn input(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.starts_with(b"\x1b[")
            && bytes.ends_with(b"R")
            && !self.margins[self.alternate].origin
        {
            let body = std::str::from_utf8(&bytes[2..bytes.len() - 1]).ok()?;
            let (private, body) = if let Some(rest) = body.strip_prefix('?') {
                ("?", rest)
            } else {
                ("", body)
            };
            if let Some((row, col)) = body.split_once(';')
                && let Ok(row) = row.parse::<u16>()
            {
                return Some(
                    format!(
                        "\x1b[{private}{};{col}R",
                        row.saturating_sub(self.header_rows()).max(1)
                    )
                    .into_bytes(),
                );
            }
        }
        if bytes.starts_with(b"\x1b[8;") && bytes.ends_with(b"t") {
            return Some(format!("\x1b[8;{};{}t", self.content_rows(), self.cols).into_bytes());
        }
        if bytes.starts_with(b"\x1b[<") && matches!(bytes.last(), Some(b'M' | b'm')) {
            let body = std::str::from_utf8(&bytes[3..bytes.len() - 1]).ok()?;
            let parts: Vec<_> = body.split(';').collect();
            if parts.len() == 3
                && let Ok(row) = parts[2].parse::<u16>()
            {
                if row <= self.header_rows() || row > self.header_rows() + self.content_rows() {
                    return None;
                }
                return Some(
                    format!(
                        "\x1b[<{};{};{}{}",
                        parts[0],
                        parts[1],
                        row - self.header_rows(),
                        *bytes.last().unwrap() as char
                    )
                    .into_bytes(),
                );
            }
        }
        if bytes.starts_with(b"\x1b[M") && bytes.len() == 6 {
            let row = u16::from(bytes[5].saturating_sub(32));
            if row <= self.header_rows() || row > self.header_rows() + self.content_rows() {
                return None;
            }
            let mut result = bytes.to_vec();
            result[5] = bytes[5].saturating_sub(self.header_rows() as u8);
            return Some(result);
        }
        Some(bytes.to_vec())
    }
}
/// Which parts of the attached terminal's frame are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    /// The tab frame at the top.
    pub header: bool,
    /// Status, keys and gauges at the bottom.
    pub footer: bool,
}
impl Default for Chrome {
    fn default() -> Self {
        Self {
            header: true,
            footer: true,
        }
    }
}

fn header_rows(rows: u16, chrome: Chrome) -> u16 {
    if !chrome.header {
        return 0;
    }
    2.min(rows.saturating_sub(5))
}
/// The selected tab's colours, and the others': the dashboard's purple and
/// grey on the terminal's own background.
/// The most bytes of the program's SGR kept to set them again after the
/// chrome is drawn.
const SGR_LIMIT: usize = 4096;
const TAB_SELECTED: &[u8] = b"\x1b[0;1;38;5;141m";
const TAB_OTHER: &[u8] = b"\x1b[0;38;5;245m";
/// The fewest rows a terminal needs for the gauges to get a row.
const GAUGES_MIN_ROWS: u16 = 12;
fn footer_rows(rows: u16, gauges: bool, chrome: Chrome) -> u16 {
    if !chrome.footer {
        return 0;
    }
    // The status row: the shortcuts show in a box while the prefix is on.
    // Above it the gauges, a blank row apart from the shell.
    1.min(rows.saturating_sub(2)) + 2 * u16::from(gauges && rows >= GAUGES_MIN_ROWS)
}
pub fn content_rows(rows: u16, gauges: bool, chrome: Chrome) -> u16 {
    rows.saturating_sub(header_rows(rows, chrome) + footer_rows(rows, gauges, chrome))
        .max(1)
}
/// The pieces of `text` a terminal draws in one place: a character with
/// the marks and selectors that follow it and whatever a joiner ties to
/// it. Measuring and cutting go by these, because a selector can widen
/// the character before it (`❤️` takes two cells, `❤` alone one) and half
/// of a piece is not what was written.
fn clusters(text: &str) -> impl Iterator<Item = &str> {
    const JOINER: char = '\u{200d}';
    let mut rest = text;
    std::iter::from_fn(move || {
        let mut chars = rest.char_indices();
        let (_, first) = chars.next()?;
        let mut joined = first == JOINER;
        let end = chars
            .find(|(_, c)| {
                // A control character is nobody's mark: it stands alone.
                let attached = joined || c.width() == Some(0);
                joined = *c == JOINER;
                !attached
            })
            .map_or(rest.len(), |(at, _)| at);
        let (cluster, after) = rest.split_at(end);
        rest = after;
        Some(cluster)
    })
}
/// The cells to set aside for one of those pieces. A character on its
/// own, which is nearly all of them, is as wide as it says; a control
/// character takes none.
///
/// Terminals do not agree about the rest: one draws `👩‍💻` as a single
/// picture two cells wide, another as two pictures side by side. The wider
/// reading is the one budgeted, since text that turns out narrower leaves
/// a gap and text that turns out wider breaks the line.
fn cluster_width(cluster: &str) -> usize {
    let mut chars = cluster.chars();
    match (chars.next(), chars.next()) {
        (Some(alone), None) => alone.width().unwrap_or(0),
        _ => {
            let apart: usize = cluster.chars().map(|c| c.width().unwrap_or(0)).sum();
            cluster.width().max(apart)
        }
    }
}
pub(crate) fn text_width(text: &str) -> usize {
    clusters(text).map(cluster_width).sum()
}
/// `text` without control characters, its end kept: what does not fit is
/// cut from the start and marked with `…`.
pub(crate) fn fit_end(text: &str, width: u16) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    if text_width(&clean) <= usize::from(width) {
        return clean;
    }
    let room = usize::from(width).saturating_sub(1);
    let mut used = 0;
    let mut kept: Vec<&str> = clusters(&clean)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take_while(|cluster| {
            used += cluster_width(cluster);
            used <= room
        })
        .collect();
    kept.reverse();
    if width == 0 {
        return String::new();
    }
    format!("…{}", kept.concat())
}
pub(crate) fn fit(text: &str, width: u16) -> String {
    let mut used = 0;
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    clusters(&clean)
        .take_while(|cluster| {
            used += cluster_width(cluster);
            used <= usize::from(width)
        })
        .collect()
}
/// One stretch of the tab row: a tab, or a note of how many are hidden.
#[derive(Debug, PartialEq, Eq)]
struct Piece {
    text: String,
    active: bool,
}

/// The label of tab `number`, no wider than `cap`: ` 2 name  `, as the
/// dashboard draws it. A name that does not fit ends in `…`, then goes
/// altogether, and what is left is cut as a last resort.
///
/// A tab as the dashboard draws it: a column of margin, its number, its
/// name cut to [`TAB_NAME`] columns, and two columns that, with the next
/// tab's margin, keep tabs three apart. The selected one differs only in
/// its colour.
fn tab_label(number: usize, name: &str, active: bool, cap: usize) -> String {
    let (open, close) = (" ", "  ");
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = if text_width(&name) > TAB_NAME {
        format!("{}…", fit(&name, cells(TAB_NAME - 1)))
    } else {
        name
    };
    let full = format!("{open}{number} {name}{close}");
    if text_width(&full) <= cap {
        return full;
    }
    let bare = bare_tab_label(number, active);
    // What the name may take: the label less the space and the `…`.
    let room = cap.saturating_sub(text_width(&bare) + 2);
    let cut = fit(&name, cells(room));
    let shortened = format!("{open}{number} {cut}…{close}");
    // A name is shown by something that can be seen, and a mark that
    // takes no cell of its own is not that.
    if text_width(&cut) > 0 && text_width(&shortened) <= cap {
        shortened
    } else {
        fit(&bare, cells(cap))
    }
}

/// A width as the fitting of text takes it.
fn cells(width: usize) -> u16 {
    u16::try_from(width).unwrap_or(u16::MAX)
}

/// The label of a tab without its name.
fn bare_tab_label(number: usize, _active: bool) -> String {
    format!(" {number}  ")
}
/// The most a tab's name takes, as on the dashboard.
const TAB_NAME: usize = 20;

/// The tab row for `width` cells, as a browser lays its tabs out: all of
/// them, in order, while they fit; then with the long names shortened; and
/// only when there are too many even so, the run of tabs around the
/// current one, with `‹3` and `5›` counting those left out on each side.
/// The current tab is always there.
fn tab_strip(titles: &[String], current: usize, width: usize) -> Vec<Piece> {
    if titles.is_empty() || width == 0 {
        return vec![];
    }
    let current = current.min(titles.len() - 1);
    let names = titles;
    let label = |i: usize, cap: usize| tab_label(i, &names[i], i == current, cap);
    let whole: Vec<String> = (0..names.len()).map(|i| label(i, usize::MAX)).collect();
    let full: Vec<usize> = whole.iter().map(|label| text_width(label)).collect();
    if full.iter().sum::<usize>() <= width {
        // The usual case: room for everything as it is.
        return whole
            .into_iter()
            .enumerate()
            .map(|(i, text)| Piece {
                text,
                active: i == current,
            })
            .collect();
    }
    // A tab never asks for more than its whole label, and never gives up
    // more than leaves its number and the start of its name: tabs are
    // hidden only when they would not fit even so.
    let floor: Vec<usize> = (0..names.len())
        .map(|i| {
            let first = clusters(&names[i])
                .map(cluster_width)
                .find(|width| *width > 0)
                .unwrap_or(0);
            // The bare label, the space, what starts the name and the `…`.
            let shortest = text_width(&bare_tab_label(i, i == current)) + 2 + first;
            full[i].min(shortest)
        })
        .collect();
    // What each label takes on the row at a cap. A cut name can leave a
    // cell unused when its next character is two cells wide.
    let taken = |i: usize, cap: usize| match cap.max(floor[i]) {
        cap if full[i] <= cap => full[i],
        cap => text_width(&label(i, cap)),
    };
    let before = |start: usize| match start {
        0 => String::new(),
        hidden => format!("‹{hidden}"),
    };
    let after = |end: usize| match titles.len() - end {
        0 => String::new(),
        hidden => format!("{hidden}›"),
    };
    let narrowest: Vec<usize> = (0..names.len()).map(|i| taken(i, 0)).collect();
    // What a run of tabs takes at the narrowest, counts of the rest included.
    let needs = |start: usize, end: usize| {
        narrowest[start..end].iter().sum::<usize>()
            + text_width(&before(start))
            + text_width(&after(end))
    };

    let (mut start, mut end) = (0, titles.len());
    if needs(start, end) > width {
        (start, end) = (current, current + 1);
        if needs(start, end) > width {
            // The current tab cannot keep the start of its name. It keeps
            // the counts beside it while its number fits between them,
            // and otherwise stands alone, cut to what there is.
            let counts = text_width(&before(start)) + text_width(&after(end));
            let bare = text_width(&bare_tab_label(current + 1, true));
            let room = match width.checked_sub(counts) {
                Some(room) if room >= bare => room,
                _ => {
                    return vec![Piece {
                        text: label(current, width),
                        active: true,
                    }];
                }
            };
            return [
                (before(start), false),
                (label(current, room), true),
                (after(end), false),
            ]
            .into_iter()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, active)| Piece { text, active })
            .collect();
        }
        // Grow to both sides in turn, so the current tab sits in the
        // middle of the run unless the run reaches an end of the row.
        loop {
            let mut grew = false;
            if end < titles.len() && needs(start, end + 1) <= width {
                end += 1;
                grew = true;
            }
            if start > 0 && needs(start - 1, end) <= width {
                start -= 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
    }
    // The widest that labels may be for this run to fit. A wider cap
    // never makes a label narrower, and the narrowest is known to fit.
    let fits = |cap: usize| {
        (start..end).map(|i| taken(i, cap)).sum::<usize>()
            + text_width(&before(start))
            + text_width(&after(end))
            <= width
    };
    let widest = full[start..end].iter().copied().max().unwrap_or(0);
    let (mut cap, mut over) = (0, widest.min(width) + 1);
    while over - cap > 1 {
        let middle = cap + (over - cap) / 2;
        if fits(middle) {
            cap = middle;
        } else {
            over = middle;
        }
    }

    let note = |text: String| Piece {
        text,
        active: false,
    };
    let mut pieces = vec![];
    if start > 0 {
        pieces.push(note(before(start)));
    }
    pieces.extend((start..end).map(|i| Piece {
        text: label(i, cap.max(floor[i])),
        active: i == current,
    }));
    if end < titles.len() {
        pieces.push(note(after(end)));
    }
    pieces
}
fn translate_cursor(text: &str, top: u16, offset: u16) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("\x1b[") {
        result.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        let Some(end) = rest.find(|c: char| ('@'..='~').contains(&c)) else {
            result.push_str("\x1b[");
            result.push_str(rest);
            return result;
        };
        let body = &rest[..end];
        let last = rest.as_bytes()[end];
        result.push_str("\x1b[");
        if last == b'H'
            && let Some((row, col)) = body.split_once(';')
            && let Ok(row) = row.parse::<u16>()
        {
            result.push_str(&format!(
                "{};{}H",
                row.saturating_sub(top).saturating_add(1) + offset,
                col
            ));
        } else if last == b'H' && body.is_empty() {
            result.push_str(&format!("{};1H", offset + 1));
        } else {
            result.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    result
}

/// Whether `byte` in a shell's output may move what it draws onto the
/// header or the footer: an escape, or a control other than the ones that
/// only move within a row or to the next. A UTF-8 terminal reads no 8-bit
/// controls, so the bytes of `─` and `ç` are text.
fn reaches_chrome(byte: u8) -> bool {
    match byte {
        b'\r' | b'\n' | 0x07 | 0x08 | b'\t' => false,
        0x00..=0x1f | 0x7f => true,
        _ => false,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    /// Typed text and its echo leave the chrome as it is; what may move
    /// the shell's drawing onto it, or a new status, has it drawn again.
    #[test]
    fn only_output_that_may_reach_the_chrome_draws_it_again() {
        let (mut f, mut l, _) = setup();
        let mut out = vec![];
        f.draw(l.screen(), "eveo", &Notice::ok("ok"), false, &mut out)
            .unwrap();
        for (bytes, redraws) in [
            (&b"plain text, tabs\tand lines\r\n"[..], false),
            ("acentuação ─ │".as_bytes(), false),
            (b"\x1b[2J\x1b[H", true),
            (b"\x0e", true),
        ] {
            let mut output = vec![];
            f.output(bytes, &mut l, &mut Stream::default(), &mut output)
                .unwrap();
            let before = output.len();
            f.draw(l.screen(), "eveo", &Notice::ok("ok"), false, &mut output)
                .unwrap();
            assert_eq!(output.len() > before, redraws, "{bytes:?}");
        }
        // A new status is drawn without any output.
        let mut output = vec![];
        f.draw(l.screen(), "eveo", &Notice::ok("other"), false, &mut output)
            .unwrap();
        assert!(!output.is_empty());
    }
    #[test]
    fn colours_set_with_a_reset_first_replace_those_before() {
        let (mut f, mut l, _) = setup();
        let mut output = vec![];
        for _ in 0..1000 {
            f.output(
                b"\x1b[0;32mgreen\x1b[;1mbold",
                &mut l,
                &mut Stream::default(),
                &mut output,
            )
            .unwrap();
        }
        f.output(b"\x1b[9m", &mut l, &mut Stream::default(), &mut output)
            .unwrap();
        assert_eq!(f.sgr, b"\x1b[;1m\x1b[9m");
        // A long run with no reset in it is bounded.
        for _ in 0..1000 {
            f.output(
                b"\x1b[32m\x1b[1m",
                &mut l,
                &mut Stream::default(),
                &mut output,
            )
            .unwrap();
        }
        assert!(f.sgr.len() <= SGR_LIMIT + 16, "{}", f.sgr.len());
    }
    #[test]
    fn each_screen_of_the_shell_gets_its_own_keyboard_flags() {
        let (mut f, mut l, _) = setup();
        let mut stream = Stream::default();
        let mut out = Vec::new();
        f.own_screen(l.screen(), &mut out).unwrap();
        f.output(b"\x1b[>1u\x1b[?1049h", &mut l, &mut stream, &mut out)
            .unwrap();
        // A program that leaves its screen without popping its flags.
        f.output(b"\x1b[>3u", &mut l, &mut stream, &mut out)
            .unwrap();
        let mut left = Vec::new();
        f.output(b"\x1b[?1049l", &mut l, &mut stream, &mut left)
            .unwrap();
        let left = String::from_utf8_lossy(&left);
        assert!(left.ends_with("\x1b[<99u\x1b[>1u"), "{left:?}");
    }
    /// A soft reset, which gives the terminal the whole screen to scroll,
    /// has the shell's rows reserved again.
    #[test]
    fn a_soft_reset_keeps_the_chrome_out_of_the_scroll() {
        let (mut f, mut l, _) = setup();
        let mut stream = Stream::default();
        let mut out = Vec::new();
        f.output(b"\x1b[2;5r\x1b[8;5H", &mut l, &mut stream, &mut out)
            .unwrap();
        out.clear();
        f.output(b"\x1b[!p", &mut l, &mut stream, &mut out).unwrap();
        let header = f.header_rows();
        let reserved = format!("\x1b[!p\x1b[{};{}r", header + 1, header + f.content_rows());
        let out = String::from_utf8_lossy(&out);
        assert!(out.starts_with(&reserved));
        // The cursor stays where the shell left it, as a soft reset keeps
        // it.
        assert!(out.contains(&format!("\x1b[{};5H", header + 8)));
        assert_eq!(l.screen().cursor_position(), (7, 4));
    }
    /// The chrome is drawn in the usual character sets, and the shell's
    /// set back after it.
    #[test]
    fn the_chrome_is_not_drawn_in_line_drawing() {
        let (mut f, mut l, _) = setup();
        let mut stream = Stream::default();
        let mut out = Vec::new();
        f.output(b"\x1b(0lqq", &mut l, &mut stream, &mut out)
            .unwrap();
        assert!(l.screen().contents().starts_with("┌──"));
        let mut chrome = Vec::new();
        f.invalidate();
        f.draw(l.screen(), "host", &Notice::ok("ok"), false, &mut chrome)
            .unwrap();
        let chrome = String::from_utf8_lossy(&chrome);
        let plain = chrome.find("\x1b(B\x1b)B\x0f").unwrap();
        assert!(plain < chrome.find("host").unwrap());
        assert!(chrome.ends_with("\x1b(0"));
        // Out of it, the chrome still takes the terminal out of a set it
        // may be in.
        f.output(b"\x1b(B", &mut l, &mut stream, &mut out).unwrap();
        let mut chrome = Vec::new();
        f.invalidate();
        f.draw(l.screen(), "host", &Notice::ok("ok"), false, &mut chrome)
            .unwrap();
        assert!(String::from_utf8_lossy(&chrome).contains("\x1b(B\x1b)B\x0f"));
    }
    #[test]
    fn nothing_goes_between_an_escape_intermediate_and_its_last_byte() {
        let (mut f, mut l, _) = setup();
        let mut stream = Stream::default();
        let mut out = Vec::new();
        f.output(b"\x1b(", &mut l, &mut stream, &mut out).unwrap();
        assert!(!f.boundary());
        f.output(b"0q\x1b(B", &mut l, &mut stream, &mut out)
            .unwrap();
        assert!(f.boundary());
    }
    #[test]
    fn dim_text_painted_again_stays_dim() {
        let (f, mut l, mut p) = setup();
        l.process(b"\x1b[2msuggested\x1b[0m typed");
        let mut out = Vec::new();
        f.paint_view(l.screen(), true, &mut out).unwrap();
        p.process(&out);
        let row = f.header_rows();
        assert!(p.screen().cell(row, 0).unwrap().dim());
        assert!(!p.screen().cell(row, 10).unwrap().dim());
    }
    #[test]
    fn a_long_line_painted_again_goes_on_in_the_next_row() {
        let (mut f, mut l, _) = setup();
        let mut p = crate::terminal::parser::new_parser(15, 90);
        let mut stream = Stream::default();
        // A program's region set after a long line, on whose last row it
        // wraps: kept while painting, the row written into the next would
        // scroll it.
        let mut text = b"\x1b[3;1H".to_vec();
        text.extend([b'A'; 100]);
        text.extend(b"\x1b[1;3r");
        f.output(&text, &mut l, &mut stream, &mut Vec::new())
            .unwrap();
        assert!(l.screen().row_wrapped(2));
        // Painted on a terminal with nothing on it but the region.
        let mut out = Vec::new();
        f.reserve(l.screen(), &mut out).unwrap();
        f.paint_view(l.screen(), true, &mut out).unwrap();
        p.process(&out);
        let first = f.header_rows();
        let rows: Vec<String> = p.screen().rows(0, 90).collect();
        for (row, shown) in l.screen().rows(0, 90).enumerate() {
            let row = u16::try_from(row).unwrap();
            assert_eq!(
                rows[usize::from(first + row)].trim_end(),
                shown,
                "row {row}"
            );
            assert_eq!(
                p.screen().row_wrapped(first + row),
                l.screen().row_wrapped(row),
                "row {row}"
            );
        }
        // With autowrap off, each row on its own.
        let (f, _, mut p) = setup();
        let mut out = Vec::new();
        f.paint_view(l.screen(), false, &mut out).unwrap();
        p.process(&out);
        assert!(!p.screen().row_wrapped(f.header_rows() + 2));
    }
    #[test]
    fn a_tab_brought_back_on_the_alternate_screen_keeps_both_screens_apart() {
        let (mut f, mut l, _) = setup();
        let mut stream = Stream::default();
        let mut out = Vec::new();
        let program = b"\x1b[?1049h\x1b[5;10rIN-PROGRAM";
        l.process(program);
        stream.feed(program);
        f.own_screen(l.screen(), &mut out).unwrap();
        f.bring_back(l.screen(), &stream, &mut out).unwrap();
        assert_eq!(f.alternate, 1);
        let main = f.margins[0];
        assert_eq!((main.top, main.bottom), (1, f.content_rows()));
        // The program leaves: the shell scrolls in all of its rows.
        f.output(b"\x1b[?1049l", &mut l, &mut stream, &mut out)
            .unwrap();
        let main = f.margins[0];
        assert_eq!((main.top, main.bottom), (1, f.content_rows()));
    }
    #[test]
    fn owned_screen_survives_remote_screen_and_mouse_mode_changes() {
        let (mut f, mut l, mut p) = setup();
        let mut out = Vec::new();
        f.own_screen(l.screen(), &mut out).unwrap();
        f.reserve(l.screen(), &mut out).unwrap();
        p.process(&out);
        feed(&mut f, &mut l, &mut p, b"MAIN VIEW\r\n");
        assert!(p.screen().alternate_screen());
        feed(
            &mut f,
            &mut l,
            &mut p,
            b"\x1b[?1049h\x1b[?1000;1006h\x1b[2J\x1b[HFULLSCREEN",
        );
        assert!(p.screen().alternate_screen());
        feed(&mut f, &mut l, &mut p, b"\x1b[?1000;1006l\x1b[?1049l");
        assert!(
            p.screen().alternate_screen(),
            "remote app must not expose the terminal's main history"
        );
        assert_eq!(
            p.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::PressRelease
        );
        assert_eq!(
            p.screen().mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Sgr
        );
        assert!(p.screen().contents().contains("MAIN VIEW"));
        assert!(p.screen().rows(0, 90).next().unwrap().contains(" 0 eveo  "));
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("Ctrl+B"));
        let mut view = l.screen().clone();
        view.set_scrollback(1);
        let mut out = Vec::new();
        f.paint_view(&view, true, &mut out).unwrap();
        p.process(&out);
        assert!(p.screen().rows(0, 90).next().unwrap().contains(" 0 eveo  "));
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("Ctrl+B"));
        let mut out = Vec::new();
        f.select_locally(true, l.screen(), &mut out).unwrap();
        p.process(&out);
        assert_eq!(
            p.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::None
        );
        let mut out = Vec::new();
        f.select_locally(false, l.screen(), &mut out).unwrap();
        p.process(&out);
        assert_eq!(
            p.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::PressRelease
        );
    }
    fn feed(
        footer: &mut Footer,
        logical: &mut vt100::Parser,
        physical: &mut vt100::Parser,
        bytes: &[u8],
    ) {
        let mut output = vec![];
        footer
            .output(bytes, logical, &mut Stream::default(), &mut output)
            .unwrap();
        footer
            .draw(
                logical.screen(),
                "eveo",
                &Notice::ok("SSH ativo"),
                false,
                &mut output,
            )
            .unwrap();
        physical.process(&output);
    }
    fn setup() -> (Footer, vt100::Parser, vt100::Parser) {
        let mut f = Footer::new(90, 15, Lang::En.text());
        let logical = crate::terminal::parser::new_parser(f.content_rows(), 90);
        let mut physical = crate::terminal::parser::new_parser(15, 90);
        let mut output = vec![];
        f.reserve(logical.screen(), &mut output).unwrap();
        physical.process(&output);
        (f, logical, physical)
    }
    /// The physical screen of a `cols`x`rows` terminal after one draw.
    fn drawn(cols: u16, rows: u16, host: &str, lang: Lang) -> Vec<String> {
        let mut footer = Footer::new(cols, rows, lang.text());
        let logical = crate::terminal::parser::new_parser(footer.content_rows(), cols);
        let mut physical = crate::terminal::parser::new_parser(rows, cols);
        let mut output = vec![];
        footer.reserve(logical.screen(), &mut output).unwrap();
        footer
            .draw(
                logical.screen(),
                host,
                &Notice::ok("ok"),
                false,
                &mut output,
            )
            .unwrap();
        physical.process(&output);
        physical.screen().rows(0, cols).collect()
    }
    /// The footer is the status row alone, on the terminal's own
    /// background: the shortcuts show in a box while the prefix is on.
    #[test]
    fn the_footer_is_one_status_row_on_the_terminals_background() {
        for lang in Lang::ALL {
            let t = lang.text();
            let mut footer = Footer::new(80, 24, t);
            assert_eq!(footer.content_rows(), 21);
            let logical = crate::terminal::parser::new_parser(footer.content_rows(), 80);
            let mut physical = crate::terminal::parser::new_parser(24, 80);
            let mut output = vec![];
            footer.reserve(logical.screen(), &mut output).unwrap();
            footer
                .draw(
                    logical.screen(),
                    "dev",
                    &Notice::ok("ok"),
                    false,
                    &mut output,
                )
                .unwrap();
            physical.process(&output);
            let screen = physical.screen();
            let status: String = screen.rows(0, 80).nth(23).unwrap();
            assert!(status.contains("dev") && status.contains(t.term.prefix_hint));
            for col in 0..10 {
                let cell = screen.cell(23, col).unwrap();
                assert_eq!(cell.bgcolor(), vt100::Color::Default, "{lang:?} {col}");
            }
            // Smaller, still only the status row.
            assert!(drawn(80, 3, "dev", lang)[2].contains("dev"));
        }
    }
    /// With the gauges, the footer is a blank row, the gauges and the
    /// status row last, where prompts are typed.
    #[test]
    fn the_gauges_sit_between_a_blank_row_and_the_status() {
        for lang in Lang::ALL {
            let t = lang.text();
            let mut footer = Footer::new(80, 24, t).with_gauges_row();
            assert_eq!(footer.content_rows(), 19);
            let logical = crate::terminal::parser::new_parser(footer.content_rows(), 80);
            let mut physical = crate::terminal::parser::new_parser(24, 80);
            let mut output = vec![];
            footer.reserve(logical.screen(), &mut output).unwrap();
            footer
                .draw(
                    logical.screen(),
                    "dev",
                    &Notice::ok("ok"),
                    false,
                    &mut output,
                )
                .unwrap();
            physical.process(&output);
            let rows: Vec<String> = physical.screen().rows(0, 80).collect();
            assert_eq!(rows[21].trim(), "", "{lang:?}");
            assert!(
                rows[22].contains(t.term.metrics_cpu),
                "{lang:?}: {:?}",
                rows[22]
            );
            assert!(rows[23].contains("dev"), "{lang:?}: {:?}", rows[23]);
            assert_eq!(footer.prompt_row(), 24);
            let mut output = vec![];
            footer.draw_gauges_only(&mut output).unwrap();
            physical.process(&output);
            let rows: Vec<String> = physical.screen().rows(0, 80).collect();
            assert!(rows[22].contains(t.term.metrics_cpu) && rows[23].contains("dev"));
        }
    }
    /// The tab chosen with the arrows is drawn as the selected one and
    /// named in the status row; each move and giving up draw again.
    #[test]
    fn the_tab_chosen_with_the_arrows_is_marked_and_named() {
        for lang in Lang::ALL {
            let t = lang.text();
            let mut footer = Footer::new(80, 24, t);
            footer.set_tabs(0, vec!["logs".into(), "db".into(), "web".into()]);
            let logical = crate::terminal::parser::new_parser(footer.content_rows(), 80);
            let mut physical = crate::terminal::parser::new_parser(24, 80);
            let mut output = vec![];
            footer.reserve(logical.screen(), &mut output).unwrap();
            physical.process(&output);
            let mut draw = |footer: &mut Footer| {
                let mut output = vec![];
                footer
                    .draw(
                        logical.screen(),
                        "dev",
                        &Notice::ok("ok"),
                        false,
                        &mut output,
                    )
                    .unwrap();
                physical.process(&output);
                let screen = physical.screen();
                let tabs: String = screen.rows(0, 80).next().unwrap();
                let bold = tabs.find(" db").map(|at| {
                    let at = u16::try_from(at + 1).unwrap();
                    screen.cell(0, at).unwrap().bold()
                });
                (bold, screen.rows(0, 80).nth(23).unwrap())
            };
            for _ in 0..2 {
                footer.set_picked(Some(1));
                let (bold, status) = draw(&mut footer);
                assert_eq!(bold, Some(true), "{lang:?}");
                assert!(status.contains("← 1 db →") && status.contains(t.term.pick_hint));
                footer.set_picked(None);
                let (bold, status) = draw(&mut footer);
                assert_eq!(bold, Some(false), "{lang:?}");
                assert!(status.contains(t.term.prefix_hint), "{status:?}");
            }
        }
    }
    #[test]
    fn frame_and_prefix_chip_are_translated() {
        let english = drawn(80, 24, "dev", Lang::En);
        assert!(english[0].starts_with(" 0 dev"), "{:?}", english[0]);
        assert!(
            english[23].contains("Ctrl+B → shortcuts"),
            "{:?}",
            english[23]
        );
        let portuguese = drawn(80, 24, "dev", Lang::PtBr);
        assert!(portuguese[0].starts_with(" 0 dev"), "{:?}", portuguese[0]);
        assert!(
            portuguese[23].contains("Ctrl+B → atalhos"),
            "{:?}",
            portuguese[23]
        );
    }
    #[test]
    fn footer_never_writes_past_the_last_column() {
        // Wide characters in the host must not push text off screen.
        let host = "servidor-東京-生産環境";
        for lang in Lang::ALL {
            for cols in [20, 40, 60, 80, 120] {
                for rows in [3, 4, 8, 24] {
                    let mut footer = Footer::new(cols, rows, lang.text());
                    let logical = crate::terminal::parser::new_parser(footer.content_rows(), cols);
                    let mut output = vec![];
                    footer.reserve(logical.screen(), &mut output).unwrap();
                    footer
                        .draw(
                            logical.screen(),
                            host,
                            &Notice::ok("ok"),
                            false,
                            &mut output,
                        )
                        .unwrap();
                    // On a terminal one column wider the extra column stays empty.
                    let mut wider = crate::terminal::parser::new_parser(rows, cols + 1);
                    wider.process(&output);
                    for row in 0..rows {
                        let cell = wider.screen().cell(row, cols).unwrap();
                        assert_eq!(cell.contents(), "", "{cols}x{rows} row {row}");
                    }
                }
            }
        }
    }
    #[test]
    fn footer_survives_scrolling_alternate_screen_and_clear() {
        let (mut f, mut l, mut p) = setup();
        for i in 0..70 {
            feed(&mut f, &mut l, &mut p, format!("linha {i}\r\n").as_bytes());
        }
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("Ctrl+B"));
        feed(
            &mut f,
            &mut l,
            &mut p,
            b"\x1b[?1049h\x1b[r\x1b[2J\x1b[12;1HFULLSCREEN",
        );
        assert!(
            p.screen()
                .rows(0, 90)
                .nth(13)
                .unwrap()
                .contains("FULLSCREEN")
        );
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("Ctrl+B"));
        feed(&mut f, &mut l, &mut p, b"\x1b[?1049l");
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("Ctrl+B"));
    }
    #[test]
    fn remote_saved_cursor_and_wrap_are_preserved() {
        let (mut f, mut l, mut p) = setup();
        feed(&mut f, &mut l, &mut p, b"\x1b[3;5H\x1b7\x1b[7;9H");
        feed(&mut f, &mut l, &mut p, b"\x1b8X");
        assert_eq!(
            p.screen().cell(2 + f.header_rows(), 4).unwrap().contents(),
            "X"
        );
        feed(&mut f, &mut l, &mut p, &[b'a'; 90]);
        feed(&mut f, &mut l, &mut p, b"Z");
        let (row, col) = l.screen().cursor_position();
        assert_eq!(p.screen().cursor_position(), (row + f.header_rows(), col));
    }
    #[test]
    fn no_footer_inside_graphics_or_fragmented_utf8() {
        let (mut f, mut l, mut p) = setup();
        let mut raw = vec![];
        f.output(b"\x1b_Ga=T;AAAA", &mut l, &mut Stream::default(), &mut raw)
            .unwrap();
        let length = raw.len();
        f.draw(l.screen(), "eveo", &Notice::ok("ativo"), false, &mut raw)
            .unwrap();
        assert_eq!(raw.len(), length);
        f.output(b"BBBB\x1b\\", &mut l, &mut Stream::default(), &mut raw)
            .unwrap();
        assert_eq!(raw, b"\x1b_Ga=T;AAAABBBB\x1b\\");
        feed(&mut f, &mut l, &mut p, b"\xc3");
        assert_eq!(f.utf8_tail, 1);
        feed(&mut f, &mut l, &mut p, b"\xa9");
        assert_eq!(f.utf8_tail, 0);
    }
    #[test]
    fn origin_mode_restores_cursor() {
        let (mut f, mut l, mut p) = setup();
        feed(&mut f, &mut l, &mut p, b"\x1b[3;10r\x1b[?6h\x1b[2;5Htest");
        let (row, col) = l.screen().cursor_position();
        assert_eq!(p.screen().cursor_position(), (row + f.header_rows(), col));
        feed(&mut f, &mut l, &mut p, b"X");
        assert_eq!(
            p.screen().cell(3 + f.header_rows(), 8).unwrap().contents(),
            "X"
        );
    }
    fn titles(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }
    fn row(pieces: &[Piece]) -> String {
        pieces.iter().map(|piece| piece.text.as_str()).collect()
    }
    /// The tab numbers on a row, the hidden counts beside them, and the
    /// number of the tab drawn as current.
    fn read_strip(pieces: &[Piece]) -> (Vec<usize>, usize, usize, Option<usize>) {
        let digits = |text: &str| -> usize {
            let digits: String = text
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().unwrap()
        };
        let (mut numbers, mut before, mut after, mut active) = (vec![], 0, 0, None);
        for piece in pieces {
            if piece.text.starts_with('‹') {
                before = digits(&piece.text);
            } else if piece.text.ends_with('›') {
                after = digits(&piece.text);
            } else {
                numbers.push(digits(&piece.text));
                if piece.active {
                    assert_eq!(active.replace(digits(&piece.text)), None);
                }
            }
        }
        (numbers, before, after, active)
    }

    #[test]
    fn every_tab_is_on_the_row_while_there_is_room_whichever_is_current() {
        let tabs = titles(&["web", "db", "logs", "cache", "queue", "deploy"]);
        for current in 0..tabs.len() {
            let pieces = tab_strip(&tabs, current, 87);
            let row = row(&pieces);
            for (i, name) in tabs.iter().enumerate() {
                // Every tab alike, as on the dashboard; the current one
                // differs only in its colour.
                let label = format!(" {i} {name}  ");
                assert!(row.contains(&label), "{current}: {label:?} in {row:?}");
            }
            assert!(!row.contains(['‹', '›', '…']), "{row:?}");
        }
        // Nothing to show and a position past the end are both tolerated.
        assert_eq!(tab_strip(&[], 3, 87), []);
        assert_eq!(row(&tab_strip(&titles(&["web"]), 9, 87)), " 0 web  ");
        assert_eq!(tab_strip(&tabs, 0, 0), []);
    }

    #[test]
    fn long_names_give_way_before_any_tab_is_hidden() {
        let long = "production-database-primary";
        let tabs = titles(&["web", long, "db", long, long, "logs", long, long]);
        for current in 0..tabs.len() {
            let pieces = tab_strip(&tabs, current, 87);
            let (numbers, before, after, active) = read_strip(&pieces);
            assert_eq!(numbers, [0, 1, 2, 3, 4, 5, 6, 7]);
            assert_eq!((before, after, active), (0, 0, Some(current)));
            let used = text_width(&row(&pieces));
            // Within the row, and wasting less than a cell per long name.
            assert!((83..=87).contains(&used), "{used}");
            let mut cut = vec![];
            for (piece, name) in pieces.iter().zip(&tabs) {
                // Only a shortened name gains the mark of one.
                assert_eq!(piece.text.contains('…'), name == long, "{piece:?}");
                assert_eq!(piece.text.contains(name.as_str()), name != long);
                if name == long {
                    assert!(piece.text.contains(" prod"), "{piece:?}");
                    cut.push(text_width(&piece.text));
                }
            }
            // The long names are cut alike, the current one too.
            assert!(cut.iter().all(|width| *width == cut[0]), "{pieces:?}");
        }
    }

    #[test]
    fn too_many_tabs_show_the_ones_around_the_current_and_count_the_rest() {
        let tabs: Vec<String> = (0..40).map(|i| format!("server-{i}")).collect();
        for current in [0, 1, 19, 38, 39] {
            let pieces = tab_strip(&tabs, current, 60);
            assert!(text_width(&row(&pieces)) <= 60);
            let (numbers, before, after, active) = read_strip(&pieces);
            assert_eq!(active, Some(current));
            assert_eq!(before + numbers.len() + after, 40);
            assert_eq!(numbers[0], before);
            assert!(numbers.windows(2).all(|pair| pair[1] == pair[0] + 1));
            assert!(numbers.len() >= 4, "{pieces:?}");
            // A count appears only where something is hidden.
            assert_eq!(before == 0, current <= 1, "{pieces:?}");
            assert_eq!(after == 0, current >= 38, "{pieces:?}");
        }
        // In the middle, the neighbours on both sides stay in sight.
        let (numbers, ..) = read_strip(&tab_strip(&tabs, 19, 60));
        assert!(
            numbers.contains(&19) && numbers.contains(&21),
            "{numbers:?}"
        );
    }

    #[test]
    fn the_counts_are_dropped_exactly_when_the_current_tab_cannot_keep_them() {
        // The narrowest the current tab gets with a name is seven cells; a
        // count on each side takes two more.
        let tabs = titles(&["abcdefghij"; 5]);
        let texts = |pieces: &[Piece]| -> Vec<String> {
            pieces.iter().map(|piece| piece.text.clone()).collect()
        };
        assert_eq!(texts(&tab_strip(&tabs, 2, 11)), ["‹2", " 2 a…  ", "2›"]);
        // Short of that the name goes, and the counts stay for as long
        // as the tab's number fits between them.
        for width in 8..=10 {
            assert_eq!(texts(&tab_strip(&tabs, 2, width)), ["‹2", " 2  ", "2›"]);
        }
        let alone = tab_strip(&tabs, 2, 7);
        assert_eq!(texts(&alone), [" 2 a…  "]);
        assert!(alone[0].active);
        // At either end there is one count to keep, not two.
        assert_eq!(texts(&tab_strip(&tabs, 0, 7)), [" 0  ", "4›"]);
        assert_eq!(texts(&tab_strip(&tabs, 4, 7)), ["‹4", " 4  "]);
        // A tab is hidden only when it would not fit with one character
        // of its name: fourteen cells hold two tabs, thirteen do not.
        let two = titles(&["abcdefghij"; 2]);
        assert_eq!(row(&tab_strip(&two, 1, 14)), " 0 a…   1 a…  ");
        assert_eq!(row(&tab_strip(&two, 1, 13)), "‹1 1 abcde…  ");
        // Numbers with more digits need more, and get it.
        let tabs = vec!["abcdefghij".to_string(); 1200];
        assert_eq!(
            texts(&tab_strip(&tabs, 1000, 19)),
            ["‹1000", " 1000 a…  ", "199›"]
        );
        for width in [16, 18] {
            assert_eq!(row(&tab_strip(&tabs, 1000, width)), "‹1000 1000  199›");
        }
        assert_eq!(row(&tab_strip(&tabs, 1000, 15)), " 1000 abcdef…  ");
        // Less than a whole label: the name goes, then the label is cut.
        assert_eq!(row(&tab_strip(&tabs, 1000, 8)), " 1000  ");
        assert_eq!(row(&tab_strip(&tabs, 1000, 3)), " 10");
    }

    #[test]
    fn a_name_in_wide_characters_keeps_its_first_one_and_wastes_no_cell() {
        // Ten tabs that fit only at their narrowest: the tenth, current,
        // takes a cell more to keep a character that is two cells wide.
        let mut tabs = vec!["abcdefghijk".to_string(); 9];
        tabs.push("服务器服务器".into());
        let narrowest = 9 * 7 + 8;
        let pieces = tab_strip(&tabs, 9, narrowest);
        assert_eq!(pieces.len(), 10, "{pieces:?}");
        assert_eq!(pieces[9].text, " 9 服…  ");
        assert_eq!(pieces[0].text, " 0 a…  ");
        // One cell short, and a tab leaves the row instead of a name.
        let pieces = tab_strip(&tabs, 9, narrowest - 1);
        assert!(pieces[0].text.starts_with('‹'), "{pieces:?}");
        assert!(row(&pieces).contains("服"), "{pieces:?}");

        // An odd cap cuts the wide name to an even width, one cell short.
        // The row is charged what was drawn, so the other name keeps the
        // character the spare cell has room for.
        let tabs = titles(&["服务器服务器", "abcdefghijk"]);
        let pieces = tab_strip(&tabs, 0, 21);
        assert_eq!(pieces[0].text, " 0 服务…  ");
        assert_eq!(pieces[1].text, " 1 abcde…  ");
        assert_eq!(text_width(&row(&pieces)), 21);
    }

    #[test]
    fn the_tab_row_never_outgrows_its_width_and_always_holds_the_current_tab() {
        let kinds: [fn(usize) -> String; 7] = [
            |i| format!("srv{}", "x".repeat(i % 9)),
            |i| format!("produção-{}", "ã".repeat(i % 7)),
            |i| "服务器".repeat(1 + i % 4),
            // A mark that takes no cell of its own, first and throughout.
            |i| format!("\u{301}we\u{301}b{}", "e\u{301}".repeat(i % 5)),
            |i| "\u{301}".repeat(i % 3),
            // Characters a selector widens, and ones a joiner ties together.
            |i| format!("{}api", "❤\u{fe0f}".repeat(1 + i % 4)),
            |i| format!("a{}", "👩\u{200d}💻".repeat(i % 3)),
        ];
        for kind in kinds {
            for cap in 0..=40 {
                for (number, active) in [(1, true), (7, false), (10, true), (1000, false)] {
                    let label = tab_label(number, &kind(number), active, cap);
                    assert!(text_width(&label) <= cap, "{cap}: {label:?}");
                }
            }
            for count in [1, 2, 3, 5, 8, 13, 40] {
                let tabs: Vec<String> = (0..count).map(kind).collect();
                // Every position and width for a short row; a long one
                // costs more to lay out and gets its ends, its middle and
                // every third width.
                let positions: Vec<usize> = match count {
                    13 | 40 => vec![0, count / 2, count - 1],
                    _ => (0..count).collect(),
                };
                for width in (0..=120).step_by(if count == 40 { 3 } else { 1 }) {
                    for &current in &positions {
                        let pieces = tab_strip(&tabs, current, width);
                        let seen = || format!("{count} tabs, {current}, {width}: {pieces:?}");
                        assert!(text_width(&row(&pieces)) <= width, "{}", seen());
                        if width == 0 {
                            assert!(pieces.is_empty(), "{}", seen());
                            continue;
                        }
                        let active = pieces.iter().filter(|piece| piece.active).count();
                        assert_eq!(active, 1, "{}", seen());
                        if let [alone] = &pieces[..] {
                            // The current tab alone, cut to the width.
                            let label = tab_label(current, &tabs[current], true, width);
                            assert_eq!(alone.text, label, "{}", seen());
                            continue;
                        }
                        let (numbers, before, after, active) = read_strip(&pieces);
                        assert_eq!(active, Some(current), "{}", seen());
                        assert_eq!(before + numbers.len() + after, count, "{}", seen());
                        assert_eq!(numbers[0], before, "{}", seen());
                        assert!(
                            numbers.windows(2).all(|pair| pair[1] == pair[0] + 1),
                            "{}",
                            seen()
                        );
                    }
                }
            }
        }
    }

    /// The physical screen after the frame is drawn with `tabs`, and the
    /// pieces to draw it again after a change.
    fn framed(
        (cols, rows): (u16, u16),
        lang: Lang,
        tabs: &[&str],
        current: usize,
    ) -> (Footer, vt100::Parser, vt100::Parser) {
        let mut footer = Footer::new(cols, rows, lang.text());
        footer.set_tabs(current, titles(tabs));
        let logical = crate::terminal::parser::new_parser(footer.content_rows(), cols);
        let mut physical = crate::terminal::parser::new_parser(rows, cols);
        let mut output = vec![];
        footer.reserve(logical.screen(), &mut output).unwrap();
        physical.process(&output);
        redraw(&mut footer, &logical, &mut physical);
        (footer, logical, physical)
    }
    fn redraw(footer: &mut Footer, logical: &vt100::Parser, physical: &mut vt100::Parser) {
        let mut output = vec![];
        footer.invalidate();
        footer
            .draw(
                logical.screen(),
                "host",
                &Notice::ok("ok"),
                false,
                &mut output,
            )
            .unwrap();
        physical.process(&output);
    }

    /// Whether the shell area of `physical` shows what `logical` holds,
    /// cell by cell, cursor included.
    fn shows(footer: &Footer, logical: &vt100::Parser, physical: &vt100::Parser) -> bool {
        let (logical, physical) = (logical.screen(), physical.screen());
        let top = footer.header_rows();
        let cell = |screen: &vt100::Screen, row, col| {
            screen.cell(row, col).map(|cell| {
                (
                    cell.contents().to_string(),
                    cell.fgcolor(),
                    cell.bgcolor(),
                    cell.bold(),
                    cell.inverse(),
                )
            })
        };
        let (row, col) = logical.cursor_position();
        (0..footer.content_rows()).all(|row| {
            (0..footer.cols).all(|col| cell(logical, row, col) == cell(physical, row + top, col))
        }) && physical.cursor_position() == (row + top, col)
    }

    #[test]
    fn the_upload_box_leaves_the_shell_as_it_was_when_it_goes() {
        let (mut footer, mut logical, mut physical) = framed((60, 20), Lang::En, &["a"], 0);
        let mut output = vec![];
        let shell =
            b"\x1b[1;31mred\x1b[0m line\r\n\x1b[44mblue \xe6\x97\xa5\xe6\x9c\xac\x1b[0m\r\n"
                .repeat(6);
        footer
            .output(&shell, &mut logical, &mut Stream::default(), &mut output)
            .unwrap();
        physical.process(&output);
        assert!(shows(&footer, &logical, &physical));
        let rect = crate::terminal::progress::place(footer.content_rows(), 60).unwrap();
        let upload = crate::remote::upload::Upload {
            name: "clipboard.png".into(),
            done: 5,
            total: 10,
            started: std::time::Instant::now(),
        };
        let lines = crate::terminal::progress::lines(Lang::En.text(), &upload, rect.width);
        let mut output = vec![];
        assert!(
            footer
                .draw_overlay(logical.screen(), rect, &lines, &mut output)
                .unwrap()
        );
        physical.process(&output);
        assert!(!shows(&footer, &logical, &physical));
        let row = physical
            .screen()
            .rows(0, 60)
            .nth(usize::from(footer.header_rows() + rect.top + 1));
        assert!(row.unwrap().contains("50%"));
        // Shell output while the box shows: painted back first, then the
        // output, then the box again; once it goes, nothing of it is left.
        let mut output = vec![];
        footer
            .paint_rows(logical.screen(), rect.top, rect.height, &mut output)
            .unwrap();
        footer
            .output(
                b"more\r\nand \x1b[7mmore\x1b[0m",
                &mut logical,
                &mut Stream::default(),
                &mut output,
            )
            .unwrap();
        assert!(
            footer
                .draw_overlay(logical.screen(), rect, &lines, &mut output)
                .unwrap()
        );
        footer
            .paint_rows(logical.screen(), rect.top, rect.height, &mut output)
            .unwrap();
        physical.process(&output);
        assert!(shows(&footer, &logical, &physical));
        // Never inside a sequence the shell has not finished.
        let mut output = vec![];
        footer
            .output(b"\x1b[3", &mut logical, &mut Stream::default(), &mut output)
            .unwrap();
        assert!(
            !footer
                .draw_overlay(logical.screen(), rect, &lines, &mut output)
                .unwrap()
        );
    }

    #[test]
    fn the_tab_row_lists_every_tab_as_the_dashboard_does_in_every_language() {
        let names = ["web", "db", "logs", "cache", "queue", "deploy"];
        for lang in Lang::ALL {
            // On the last tab, where the first ones used to vanish.
            let (mut footer, logical, mut physical) = framed((90, 15), lang, &names, 5);
            let tabs = |physical: &vt100::Parser, cols: u16| -> String {
                let rows: Vec<String> = physical.screen().rows(0, cols).collect();
                // No box: the tabs, then a blank row; the last column free.
                assert!(rows[0].width() < usize::from(cols), "{rows:?}");
                assert!(!rows[0].contains(['│', '─', '[']), "{rows:?}");
                assert_eq!(rows[1], "", "{rows:?}");
                rows[0].clone()
            };
            let row = tabs(&physical, 90);
            assert!(
                row.starts_with(" 0 web   1 db   2 logs   3 cache   4 queue   5 deploy"),
                "{row:?}"
            );
            // The current tab is bold purple, the others grey, all on the
            // terminal's own background.
            let screen = physical.screen();
            let at = |col: usize| screen.cell(0, col as u16).unwrap();
            let current = at(row.find('5').unwrap());
            assert!(current.bold());
            assert_eq!(current.fgcolor(), vt100::Color::Idx(141));
            let other = at(row.find('0').unwrap());
            assert!(!other.bold());
            assert_eq!(other.fgcolor(), vt100::Color::Idx(245));
            for col in 0..89 {
                assert_eq!(at(col).bgcolor(), vt100::Color::Default, "{col}");
                assert_eq!(
                    screen.cell(1, col as u16).unwrap().bgcolor(),
                    vt100::Color::Default
                );
            }

            footer.rename_current("deploy-production".into());
            redraw(&mut footer, &logical, &mut physical);
            assert!(tabs(&physical, 90).contains("   4 queue   5 deploy-production"));

            // Narrower: the long name shortens, every tab stays.
            footer.resize(60, 15);
            let mut physical = crate::terminal::parser::new_parser(15, 60);
            redraw(&mut footer, &logical, &mut physical);
            let row = tabs(&physical, 60);
            for label in [" 0 web ", " 1 db ", " 4 queue ", " 5 deploy-pr…"] {
                assert!(row.contains(label), "{label:?} in {row:?}");
            }

            // Narrower still: the tabs around the current one, and a count.
            footer.resize(30, 15);
            let mut physical = crate::terminal::parser::new_parser(15, 30);
            redraw(&mut footer, &logical, &mut physical);
            let row = tabs(&physical, 30);
            assert!(row.starts_with('‹') && row.contains(" 5 d"), "{row:?}");
        }
    }

    #[test]
    fn a_tab_row_too_narrow_for_a_tab_stays_on_its_own_row() {
        for lang in Lang::ALL {
            for cols in 1..=4 {
                let (mut footer, mut logical, mut physical) =
                    framed((cols, 15), lang, &["web", "db"], 1);
                feed(&mut footer, &mut logical, &mut physical, b"\x1b[Hx");
                let rows: Vec<String> = physical.screen().rows(0, cols).collect();
                assert!(
                    rows[0].width() < usize::from(cols.max(2)),
                    "{cols}: {rows:?}"
                );
                assert_eq!(rows[1], "", "{cols}: {rows:?}");
                // Nothing spilled into the shell's first row.
                assert_eq!(rows[2], "x", "{cols}: {rows:?}");
            }
        }
    }

    #[test]
    fn a_name_that_takes_no_cell_cannot_push_the_tabs_into_the_shell() {
        // A name that begins with a mark drawn over what precedes it.
        for lang in Lang::ALL {
            for cols in 4..=14 {
                let (mut footer, mut logical, mut physical) =
                    framed((cols, 7), lang, &["\u{301}web", "\u{301}"], 0);
                assert_eq!(footer.header_rows(), 2);
                feed(&mut footer, &mut logical, &mut physical, b"\x1b[Hx");
                let rows: Vec<String> = physical.screen().rows(0, cols).collect();
                let tabs = rows[0].chars().filter(|c| *c != '\u{301}').count();
                assert!(tabs < usize::from(cols), "{cols}: {rows:?}");
                assert_eq!(rows[1], "", "{cols}: {rows:?}");
                assert_eq!(rows[2], "x", "{cols}: {rows:?}");
            }
        }
    }

    #[test]
    fn text_is_measured_and_cut_by_what_a_terminal_draws_in_one_place() {
        let pieces = |text| clusters(text).collect::<Vec<_>>();
        assert_eq!(pieces("ab"), ["a", "b"]);
        assert_eq!(pieces("e\u{301}a"), ["e\u{301}", "a"]);
        assert_eq!(pieces("\u{301}a"), ["\u{301}", "a"]);
        assert_eq!(pieces("❤\u{fe0f}❤"), ["❤\u{fe0f}", "❤"]);
        assert_eq!(pieces("👩\u{200d}💻x"), ["👩\u{200d}💻", "x"]);
        assert_eq!(pieces(""), [""; 0]);
        // The selector makes the heart two cells wide; alone it is one.
        assert_eq!(text_width("❤"), 1);
        assert_eq!(text_width("❤\u{fe0f}"), 2);
        assert_eq!(text_width("e\u{301}"), 1);
        assert_eq!(text_width("服务"), 4);
        assert_eq!(text_width("a\x1b\tb"), 2);
        // Two pictures or one, depending on the terminal: room for two.
        assert_eq!(text_width("👩\u{200d}💻"), 4);
        assert_eq!(fit("a👩\u{200d}💻b", 4), "a");
        assert_eq!(fit("a👩\u{200d}💻b", 5), "a👩\u{200d}💻");
        // Cutting keeps whole pieces: no heart without its selector, no
        // letter without its accent, and no control character at all.
        assert_eq!(fit("a❤\u{fe0f}b", 2), "a");
        assert_eq!(fit("a❤\u{fe0f}b", 3), "a❤\u{fe0f}");
        assert_eq!(fit("e\u{301}e\u{301}", 1), "e\u{301}");
        assert_eq!(fit("a\x1b[31mb", 9), "a[31mb");
    }

    #[test]
    fn a_name_is_never_passed_off_as_whole_when_part_of_it_is_left_out() {
        // One letter, and tied to it more than the row can hold.
        let tied = format!("a{}", "\u{200d}b".repeat(14));
        let pieces = tab_strip(&[tied], 0, 12);
        assert_eq!(row(&pieces), " 0  ");
        // The same with room for it is the name itself.
        let tied = format!("a{}", "\u{200d}b".repeat(2));
        let pieces = tab_strip(std::slice::from_ref(&tied), 0, 12);
        assert_eq!(row(&pieces), format!(" 0 {tied}  "));
    }

    #[test]
    fn a_name_drawn_wider_than_its_characters_keeps_the_tabs_in_place() {
        // The terminal gives each of these hearts two cells, and draws
        // the joined pair as two pictures.
        let cases: [(&[&str], usize); 3] = [
            (&["❤\u{fe0f}❤\u{fe0f}❤\u{fe0f}", "web", "db"], 2),
            (&["👩\u{200d}💻"], 0),
            (&["web", "👩\u{200d}💻👩\u{200d}💻", "db"], 1),
        ];
        for (lang, (names, current)) in Lang::ALL
            .into_iter()
            .flat_map(|lang| cases.map(|case| (lang, case)))
        {
            for cols in 6..=40 {
                let (mut footer, mut logical, mut physical) =
                    framed((cols, 7), lang, names, current);
                assert_eq!(footer.header_rows(), 2);
                feed(&mut footer, &mut logical, &mut physical, b"\x1b[Hshell");
                let screen = physical.screen();
                let rows: Vec<String> = screen.rows(0, cols).collect();
                // The last column is free, the blank row stays blank, and
                // the shell's row is the shell's.
                assert_eq!(screen.cell(0, cols - 1).unwrap().contents(), "", "{rows:?}");
                assert_eq!(rows[1], "", "{rows:?}");
                assert!("shell".starts_with(rows[2].as_str()), "{cols}: {rows:?}");
                assert!(!rows[2].is_empty(), "{cols}: {rows:?}");
            }
        }
    }

    #[test]
    fn tabs_active_tab_and_terminal_replies_use_reserved_geometry() {
        let (mut f, mut l, mut p) = setup();
        f.set_tabs(
            1,
            vec!["Logs".into(), "Banco principal".into(), "Web".into()],
        );
        feed(&mut f, &mut l, &mut p, b"\x1b[Hshell");
        let rows = p.screen().rows(0, 90).collect::<Vec<_>>();
        assert!(rows[0].starts_with(" 0 Logs   1 Banco principal   2 Web"));
        assert_eq!(rows[1], "");
        assert!(rows[2].starts_with("shell"));
        assert_eq!(f.input(b"\x1b[4;10R").unwrap(), b"\x1b[2;10R");
        assert_eq!(f.input(b"\x1b[8;15;90t").unwrap(), b"\x1b[8;12;90t");
        assert_eq!(f.input(b"\x1b[<0;10;4M").unwrap(), b"\x1b[<0;10;2M");
        assert!(f.input(b"\x1b[<0;10;2M").is_none());
        assert!(f.input(b"\x1b[<0;10;15M").is_none());
        f.rename_current("Produção".into());
        feed(&mut f, &mut l, &mut p, b"\x1b[2J");
        assert!(p.screen().rows(0, 90).next().unwrap().contains("Produção"));
    }

    #[test]
    fn hiding_the_frame_gives_its_rows_to_the_shell() {
        let text = Lang::En.text();
        let content = |header, footer, gauges: bool| {
            let mut f = Footer::new(120, 30, text).with_chrome(Chrome { header, footer });
            if gauges {
                f = f.with_gauges_row();
            }
            f.content_rows()
        };
        assert_eq!(content(true, true, false), 27);
        assert_eq!(content(false, true, false), 29);
        assert_eq!(content(true, false, false), 28);
        assert_eq!(content(false, false, false), 30);
        // The gauges belong to the footer and go with it.
        assert_eq!(content(true, true, true), 25);
        assert_eq!(content(true, false, true), 28);
        // Tiny terminals keep at least one row of shell, whatever is shown.
        for rows in 1..8 {
            for header in [false, true] {
                for footer in [false, true] {
                    let f = Footer::new(40, rows, text).with_chrome(Chrome { header, footer });
                    assert!(f.content_rows() >= 1);
                    assert!(f.content_rows() + f.header_rows() <= rows.max(1));
                }
            }
        }
    }

    #[test]
    fn what_is_hidden_is_not_drawn_and_the_rest_still_is() {
        for lang in Lang::ALL {
            what_is_hidden_is_not_drawn_in(lang);
        }
    }
    fn what_is_hidden_is_not_drawn_in(lang: Lang) {
        let text = lang.text();
        // The header is the tab row: the one tab, as the dashboard draws it.
        let legend = " 0 web  ".to_string();
        let chip = text.term.prefix_hint;
        let screen = |chrome: Chrome| {
            // With the gauges' row too, which goes with the footer.
            let mut f = Footer::new(90, 20, text)
                .with_chrome(chrome)
                .with_gauges_row();
            f.set_tabs(0, vec!["web".into()]);
            let logical = crate::terminal::parser::new_parser(f.content_rows(), 90);
            let mut physical = crate::terminal::parser::new_parser(20, 90);
            let mut out = vec![];
            f.draw(
                logical.screen(),
                "web",
                &Notice::ok("ready"),
                false,
                &mut out,
            )
            .unwrap();
            physical.process(&out);
            physical.screen().contents()
        };
        let both = screen(Chrome::default());
        assert!(both.contains(&legend) && both.contains(chip), "{both}");
        let no_footer = screen(Chrome {
            header: true,
            footer: false,
        });
        assert!(no_footer.contains(&legend), "{no_footer}");
        assert!(!no_footer.contains(chip), "{no_footer}");
        let no_header = screen(Chrome {
            header: false,
            footer: true,
        });
        assert!(!no_header.contains(&legend), "{no_header}");
        assert!(no_header.contains(chip), "{no_header}");
        let none = screen(Chrome {
            header: false,
            footer: false,
        });
        assert!(none.trim().is_empty(), "{none:?}");
    }

    #[test]
    fn with_the_header_hidden_the_shell_starts_at_the_first_row() {
        let f = Footer::new(90, 20, Lang::En.text()).with_chrome(Chrome {
            header: false,
            footer: true,
        });
        assert_eq!(f.header_rows(), 0);
        // A click on the first row is the shell's first row, unchanged.
        assert_eq!(
            f.input(b"\x1b[<0;5;1M").as_deref(),
            Some(&b"\x1b[<0;5;1M"[..])
        );
        // With the footer hidden, a prompt goes on the last row.
        let f = Footer::new(90, 20, Lang::En.text()).with_chrome(Chrome {
            header: true,
            footer: false,
        });
        assert_eq!(f.prompt_row(), 20);
    }
}
