//! Reserve help rows while forwarding the original terminal protocols.
use crate::hints::{self, Row};
use crate::i18n::Text;
use crate::terminal::status::{Notice, Tone};
use std::io::{self, Write};
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy)]
struct Margins {
    top: u16,
    bottom: u16,
    origin: bool,
}
enum Decode {
    Ground,
    Escape,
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
    needs_reserve: bool,
    owned_screen: bool,
    selection: bool,
    /// The catalog the frame and the help rows are drawn with.
    text: &'static Text,
}
impl Footer {
    pub fn new(cols: u16, rows: u16, text: &'static Text) -> Self {
        let content = content_rows(rows);
        Self {
            text,
            tabs: vec![],
            current_tab: 0,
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
            needs_reserve: true,
            owned_screen: false,
            selection: false,
        }
    }
    pub fn content_rows(&self) -> u16 {
        content_rows(self.rows)
    }
    pub fn header_rows(&self) -> u16 {
        header_rows(self.rows)
    }
    pub fn set_tabs(&mut self, current: usize, titles: Vec<String>) {
        self.tabs = titles;
        self.current_tab = current;
        self.dirty = true;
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
        true
    }
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }
    /// Keep the physical alternate screen owned by assh, including when a
    /// remote application enters or leaves its own logical alternate screen.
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
    pub fn paint_view(&self, screen: &vt100::Screen, out: &mut impl Write) -> io::Result<()> {
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0m")?;
        let mut previous = None;
        for row in 0..self.content_rows() {
            write!(out, "\x1b[{};1H", row + self.header_rows() + 1)?;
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
                );
                if previous != Some(style) {
                    out.write_all(b"\x1b[0m")?;
                    for (on, code) in [(style.2, 1), (style.3, 3), (style.4, 4), (style.5, 7)] {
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
            }
        }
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
    pub fn output(
        &mut self,
        bytes: &[u8],
        parser: &mut vt100::Parser,
        out: &mut impl Write,
    ) -> io::Result<()> {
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
                Decode::Escape => match byte {
                    b'[' => self.decode = Decode::Csi(vec![]),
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
                            parser.process(&bytes[parsed..=index]);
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
                        parser.process(&bytes[parsed..=index]);
                        parsed = index + 1;
                        self.csi(&sequence, parser.screen(), &mut forwarded)?;
                    } else if sequence.len() > 256 {
                        forwarded.push(b'[');
                        forwarded.extend(&sequence);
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
        parser.process(&bytes[parsed..]);
        out.write_all(&forwarded)?;
        self.dirty = true;
        Ok(())
    }
    fn csi(
        &mut self,
        sequence: &[u8],
        screen: &vt100::Screen,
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
                        self.paint_view(screen, out)?;
                        self.reserve(screen, out)?;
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
        if last == b'm' {
            if body.is_empty() || body == b"0" {
                self.sgr.clear();
            }
            self.sgr.extend(b"\x1b[");
            self.sgr.extend(sequence);
            if self.sgr.len() > 65536 {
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
        Ok(())
    }
    pub fn draw(
        &mut self,
        screen: &vt100::Screen,
        host: &str,
        status: &Notice,
        prefix: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        if !self.dirty || !self.safe_boundary() {
            return Ok(());
        }
        if self.needs_reserve {
            self.reserve(screen, out)?;
        }
        let height = self
            .rows
            .saturating_sub(self.content_rows() + self.header_rows());
        if height == 0 {
            return Ok(());
        }
        out.write_all(b"\x1b[?25l\x1b[?6l\x1b]8;;\x1b\\\x1b[0m\x1b[48;5;236m\x1b[38;5;252m")?;
        self.draw_header(host, out)?;
        for offset in 0..height {
            write!(
                out,
                "\x1b[{};1H\x1b[0;48;5;235;38;5;252m\x1b[2K",
                self.header_rows() + self.content_rows() + offset + 1
            )?;
            self.draw_help_row(offset, height, host, status, prefix, out)?;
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
            "\x1b[?6l\x1b[0m\x1b[48;5;236m\x1b[38;5;252m\x1b[{};1H\x1b[2K{}\x1b[?25h",
            self.header_rows() + self.content_rows() + 1,
            line
        )?;
        out.flush()?;
        self.invalidate();
        Ok(())
    }
    fn draw_header(&self, host: &str, out: &mut impl Write) -> io::Result<()> {
        let height = self.header_rows();
        if height == 0 {
            return Ok(());
        }
        let count = self.tabs.len().max(1);
        let index = self.current_tab.min(count - 1);
        let title = self.tabs.get(index).map(String::as_str).unwrap_or(host);
        let legend = format!(" {} ", (self.text.term.tab_legend)(index + 1, count, title));
        let inner = self.cols.saturating_sub(3);
        let title = fit(&legend, inner);
        let padding = usize::from(inner).saturating_sub(text_width(&title));
        let top = format!("╭{}{}╮", title, "─".repeat(padding));
        write!(
            out,
            "\x1b[1;1H\x1b[2K\x1b[0;1;38;5;81;48;5;235m{}",
            fit(&top, self.cols.saturating_sub(1))
        )?;
        if height >= 2 {
            write!(out, "\x1b[2;1H\x1b[2K\x1b[0;38;5;81;48;5;235m│")?;
            let mut remaining = usize::from(inner);
            let start = index.saturating_sub(1);
            for (i, name) in self.tabs.iter().enumerate().skip(start) {
                if remaining < 4 {
                    break;
                }
                let text = if i == index {
                    format!(" [{}: {}] ", i + 1, name)
                } else {
                    format!(" {}: {} ", i + 1, name)
                };
                let budget = if i < index { remaining / 3 } else { remaining };
                let text = fit(&text, budget as u16);
                remaining = remaining.saturating_sub(text_width(&text));
                if i == index {
                    out.write_all(b"\x1b[1;38;5;159;48;5;24m")?;
                } else {
                    out.write_all(b"\x1b[0;38;5;246;48;5;235m")?;
                }
                out.write_all(text.as_bytes())?;
            }
            write!(out, "\x1b[0;38;5;81;48;5;235m{}│", " ".repeat(remaining))?;
        }
        if height >= 3 {
            write!(
                out,
                "\x1b[3;1H\x1b[2K\x1b[0;38;5;81;48;5;235m╰{}╯",
                "─".repeat(usize::from(inner))
            )?;
        }
        Ok(())
    }
    fn draw_help_row(
        &self,
        row: u16,
        height: u16,
        host: &str,
        status: &Notice,
        prefix: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let width = self.cols.saturating_sub(1);
        if row == 0 {
            let guide = format!(
                " {} ",
                if prefix {
                    self.text.term.prefix_active
                } else {
                    self.text.term.prefix_hint
                }
            );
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
                " ".repeat(
                    usize::from(width).saturating_sub(text_width(&left) + text_width(guide))
                ),
                fit(guide, width)
            )?;
            return Ok(());
        }
        let rows = if height >= 3 {
            help_rows(self.text)
        } else {
            vec![essential_rows(self.text)]
        };
        let lines = hints::flow(&rows, usize::from(width));
        let Some(line) = lines.into_iter().nth(usize::from(row) - 1) else {
            return Ok(());
        };
        // Tabs in the colour the dashboard gives sessions, actions in cyan.
        let color = if row == 1 { 141 } else { 81 };
        out.write_all(b" ")?;
        if !line.title.is_empty() {
            write!(
                out,
                "\x1b[1;38;5;{color}m{}\x1b[22;38;5;252m{}",
                line.title,
                hints::GAP
            )?;
        }
        for (index, cell) in line.cells.iter().enumerate() {
            if index > 0 {
                out.write_all(hints::GAP.as_bytes())?;
            }
            write!(
                out,
                "\x1b[1;38;5;{color}m{}\x1b[22;38;5;252m {}",
                cell.key, cell.label
            )?;
        }
        Ok(())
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
/// The two help rows of a full footer, from the most to the least
/// descriptive labels. The first hints of each row are the ones kept when
/// the terminal is too narrow for all of them.
fn help_rows(text: &Text) -> Vec<Vec<Row<'_>>> {
    let (t, k) = (&text.term, &text.keys);
    let long = vec![
        Row {
            title: t.tabs_title,
            hints: vec![
                ("d", k.dashboard),
                ("[ ]", k.switch),
                ("1-9", k.open),
                (",", k.rename),
            ],
        },
        Row {
            title: t.session_title,
            hints: vec![
                ("p", k.paste),
                ("g", k.download),
                ("t", k.mirror_port),
                ("m", k.select),
                ("r", k.reconnect),
                ("q", k.quit),
            ],
        },
    ];
    let short = |tabs, session| {
        vec![
            Row {
                title: tabs,
                hints: vec![
                    ("d", k.dashboard),
                    ("[ ]", k.switch),
                    ("1-9", k.open),
                    (",", k.rename_short),
                ],
            },
            Row {
                title: session,
                hints: vec![
                    ("p", k.paste),
                    ("g", k.download),
                    ("t", k.tunnel),
                    ("m", k.select_short),
                    ("r", k.reconnect_short),
                    ("q", k.quit),
                ],
            },
        ]
    };
    vec![long, short(t.tabs_title, t.session_title), short("", "")]
}

/// The single help row of a terminal too short for both.
fn essential_rows(text: &Text) -> Vec<Row<'_>> {
    let k = &text.keys;
    vec![Row {
        title: "",
        hints: vec![
            ("d", k.dashboard),
            ("p", k.paste),
            ("[ ]", k.tabs),
            ("t", k.tunnel),
            ("r", k.reconnect_short),
            ("q", k.quit),
        ],
    }]
}

fn header_rows(rows: u16) -> u16 {
    3.min(rows.saturating_sub(5))
}
pub fn content_rows(rows: u16) -> u16 {
    rows.saturating_sub(header_rows(rows) + 3.min(rows.saturating_sub(2)))
        .max(1)
}
fn text_width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}
fn fit(text: &str, width: u16) -> String {
    let mut used = 0;
    text.chars()
        .filter(|c| !c.is_control())
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used <= usize::from(width)
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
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
        assert!(
            p.screen()
                .rows(0, 90)
                .next()
                .unwrap()
                .contains("Tab 1 of 1")
        );
        assert!(p.screen().rows(0, 90).nth(12).unwrap().contains("Ctrl+B"));
        let mut view = l.screen().clone();
        view.set_scrollback(1);
        let mut out = Vec::new();
        f.paint_view(&view, &mut out).unwrap();
        p.process(&out);
        assert!(
            p.screen()
                .rows(0, 90)
                .next()
                .unwrap()
                .contains("Tab 1 of 1")
        );
        assert!(p.screen().rows(0, 90).nth(12).unwrap().contains("Ctrl+B"));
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
        footer.output(bytes, logical, &mut output).unwrap();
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
    #[test]
    fn help_rows_keep_the_most_useful_keys_as_the_terminal_shrinks() {
        for lang in Lang::ALL {
            let t = lang.text();
            // Wide enough: both groups, titled, with every key.
            for cols in [80, 90, 120, 200] {
                let rows = drawn(cols, 24, "dev", lang);
                let (tabs, session) = (&rows[22], &rows[23]);
                assert!(tabs.contains(t.term.tabs_title), "{cols}: {tabs:?}");
                assert!(
                    session.contains(t.term.session_title),
                    "{cols}: {session:?}"
                );
                for key in [" d ", "[ ]", "1-9", " , "] {
                    assert!(tabs.contains(key), "{cols}: {key:?} in {tabs:?}");
                }
                for key in [" p ", " g ", " t ", " m ", " r ", " q "] {
                    assert!(session.contains(key), "{cols}: {key:?} in {session:?}");
                }
            }
            // Narrow: the dashboard key and the transfer keys survive;
            // quitting stays reachable through the dashboard.
            for cols in [40, 50, 60] {
                let rows = drawn(cols, 24, "dev", lang);
                assert!(rows[22].contains("d "), "{cols}: {:?}", rows[22]);
                for key in ["p ", " g ", " t "] {
                    assert!(rows[23].contains(key), "{cols}: {key:?} in {:?}", rows[23]);
                }
            }
            // Two footer rows: the status line plus one row of essentials.
            let rows = drawn(80, 4, "dev", lang);
            assert!(rows[2].contains("dev"), "{:?}", rows[2]);
            for key in ["d ", " p ", "[ ]", " t ", " r ", " q "] {
                assert!(rows[3].contains(key), "{key:?} in {:?}", rows[3]);
            }
            // One footer row: only the status line, never a clipped help row.
            let rows = drawn(80, 3, "dev", lang);
            assert!(rows[2].contains("dev") && rows[2].contains("Ctrl+B"));
        }
    }
    #[test]
    fn frame_and_prefix_chip_are_translated() {
        let english = drawn(80, 24, "dev", Lang::En);
        assert!(english[0].contains("Tab 1 of 1: dev"), "{:?}", english[0]);
        assert!(english[21].contains("Ctrl+B → key"), "{:?}", english[21]);
        let portuguese = drawn(80, 24, "dev", Lang::PtBr);
        assert!(
            portuguese[0].contains("Aba 1 de 1: dev"),
            "{:?}",
            portuguese[0]
        );
        assert!(
            portuguese[21].contains("Ctrl+B → tecla"),
            "{:?}",
            portuguese[21]
        );
        assert!(portuguese[23].contains("q sair"), "{:?}", portuguese[23]);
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
        assert!(p.screen().rows(0, 90).nth(12).unwrap().contains("Ctrl+B"));
        feed(
            &mut f,
            &mut l,
            &mut p,
            b"\x1b[?1049h\x1b[r\x1b[2J\x1b[12;1HFULLSCREEN",
        );
        assert!(
            p.screen()
                .rows(0, 90)
                .nth(11)
                .unwrap()
                .contains("FULLSCREEN")
        );
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("q quit"));
        feed(&mut f, &mut l, &mut p, b"\x1b[?1049l");
        assert!(p.screen().rows(0, 90).nth(14).unwrap().contains("q quit"));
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
        f.output(b"\x1b_Ga=T;AAAA", &mut l, &mut raw).unwrap();
        let length = raw.len();
        f.draw(l.screen(), "eveo", &Notice::ok("ativo"), false, &mut raw)
            .unwrap();
        assert_eq!(raw.len(), length);
        f.output(b"BBBB\x1b\\", &mut l, &mut raw).unwrap();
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
    #[test]
    fn title_frame_active_tab_and_terminal_replies_use_reserved_geometry() {
        let (mut f, mut l, mut p) = setup();
        f.set_tabs(
            1,
            vec!["Logs".into(), "Banco principal".into(), "Web".into()],
        );
        feed(&mut f, &mut l, &mut p, b"\x1b[Hshell");
        let rows = p.screen().rows(0, 90).collect::<Vec<_>>();
        assert!(rows[0].contains("Tab 2 of 3: Banco principal"));
        assert!(rows[1].contains("[2: Banco principal]"));
        assert!(rows[3].starts_with("shell"));
        assert_eq!(f.input(b"\x1b[5;10R").unwrap(), b"\x1b[2;10R");
        assert_eq!(f.input(b"\x1b[8;15;90t").unwrap(), b"\x1b[8;9;90t");
        assert_eq!(f.input(b"\x1b[<0;10;5M").unwrap(), b"\x1b[<0;10;2M");
        assert!(f.input(b"\x1b[<0;10;2M").is_none());
        assert!(f.input(b"\x1b[<0;10;14M").is_none());
        f.rename_current("Produção".into());
        feed(&mut f, &mut l, &mut p, b"\x1b[2J");
        assert!(p.screen().rows(0, 90).next().unwrap().contains("Produção"));
    }
}
