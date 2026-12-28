//! Local terminal history for inline applications, remote mouse events for
//! applications that request them. The physical screen belongs to assh.
use crate::i18n::Text;
use crate::terminal::footer::Footer;

#[derive(Default)]
pub struct View {
    frozen: Option<vt100::Screen>,
    pub selection: bool,
    pub dirty: bool,
}

pub enum Mouse {
    Unrelated,
    Local,
    Remote(Vec<u8>),
}
impl View {
    pub fn active(&self) -> bool {
        self.frozen.is_some()
    }
    pub fn screen<'a>(&'a self, live: &'a vt100::Screen) -> &'a vt100::Screen {
        self.frozen.as_ref().unwrap_or(live)
    }
    pub fn live(&mut self) {
        self.frozen = None;
        self.selection = false;
        self.dirty = true;
    }
    pub fn select(&mut self, screen: &vt100::Screen) {
        if self.selection {
            self.live();
        } else {
            self.frozen.get_or_insert_with(|| screen.clone());
            self.selection = true;
            self.dirty = true;
        }
    }
    pub fn resize(&mut self, rows: u16, cols: u16) {
        if let Some(screen) = &mut self.frozen {
            screen.set_size(
                rows.max(1).try_into().unwrap(),
                cols.max(1).try_into().unwrap(),
            );
            self.dirty = true;
        }
    }
    pub fn status(&self, text: &Text) -> String {
        if self.selection {
            text.term.selection.into()
        } else {
            (text.term.history)(self.frozen.as_ref().map_or(0, |s| s.scrollback()))
        }
    }
    pub fn mouse(&mut self, bytes: &[u8], live: &vt100::Screen, footer: &Footer) -> Mouse {
        if bytes.starts_with(b"\x1b[M") && bytes.len() == 6 {
            let sgr = format!(
                "\x1b[<{};{};{}M",
                bytes[3].saturating_sub(32),
                bytes[4].saturating_sub(32),
                bytes[5].saturating_sub(32)
            );
            return self.mouse(sgr.as_bytes(), live, footer);
        }
        if !bytes.starts_with(b"\x1b[<") || !matches!(bytes.last(), Some(b'M' | b'm')) {
            return Mouse::Unrelated;
        }
        let Some(mapped) = footer.input(bytes) else {
            return Mouse::Local;
        };
        let Ok(text) = std::str::from_utf8(&mapped[3..mapped.len() - 1]) else {
            return Mouse::Local;
        };
        let fields = text
            .split(';')
            .map(str::parse::<u16>)
            .collect::<Result<Vec<_>, _>>();
        let Ok(fields) = fields else {
            return Mouse::Local;
        };
        let [button, x, y] = fields.as_slice() else {
            return Mouse::Local;
        };
        if self.selection {
            return Mouse::Local;
        }
        if live.mouse_protocol_mode() != vt100::MouseProtocolMode::None {
            if live.mouse_protocol_mode() == vt100::MouseProtocolMode::Press
                && mapped.last() == Some(&b'm')
            {
                return Mouse::Local;
            }
            if self.active() {
                self.live();
            }
            return match live.mouse_protocol_encoding() {
                vt100::MouseProtocolEncoding::Sgr => Mouse::Remote(mapped),
                encoding => {
                    let button = if mapped.last() == Some(&b'm') {
                        (button & !3) | 3
                    } else {
                        *button
                    };
                    let mut result = b"\x1b[M".to_vec();
                    for value in [button, *x, *y] {
                        let value = u32::from(value) + 32;
                        if encoding == vt100::MouseProtocolEncoding::Default {
                            let Ok(value) = u8::try_from(value) else {
                                return Mouse::Local;
                            };
                            result.push(value);
                        } else {
                            let Some(c) = char::from_u32(value) else {
                                return Mouse::Local;
                            };
                            result.extend(c.to_string().as_bytes());
                        }
                    }
                    Mouse::Remote(result)
                }
            };
        }
        if mapped.last() != Some(&b'M') {
            return Mouse::Local;
        }
        let wheel = button & 0xc3;
        if !matches!(wheel, 64 | 65) {
            return Mouse::Local;
        }
        if live.alternate_screen() && live.scrollback_len() == 0 {
            let key = match (wheel == 64, live.application_cursor()) {
                (true, true) => b"\x1bOA",
                (false, true) => b"\x1bOB",
                (true, false) => b"\x1b[A",
                (false, false) => b"\x1b[B",
            };
            return Mouse::Remote(key.repeat(3));
        }
        let screen = self.frozen.get_or_insert_with(|| live.clone());
        let offset = if wheel == 64 {
            screen.scrollback().saturating_add(3)
        } else {
            screen.scrollback().saturating_sub(3)
        };
        screen.set_scrollback(offset);
        self.dirty = true;
        if screen.scrollback() == 0 {
            self.frozen = None;
        }
        Mouse::Local
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn status_line_is_translated() {
        let mut view = View::default();
        assert!(
            view.status(Lang::En.text())
                .starts_with("HISTORY · 0 lines above")
        );
        assert!(
            view.status(Lang::PtBr.text())
                .starts_with("HISTÓRICO · 0 linhas acima")
        );
        view.selection = true;
        assert!(view.status(Lang::En.text()).starts_with("SELECTION"));
        assert!(view.status(Lang::PtBr.text()).starts_with("SELEÇÃO"));
    }
    fn parser() -> vt100::Parser {
        let mut p = crate::terminal::parser::new_parser(9, 90);
        for i in 0..80 {
            p.process(format!("linha {i}\r\n").as_bytes());
        }
        p
    }
    #[test]
    fn inline_scroll_uses_its_own_history_without_touching_live_parser() {
        let p = parser();
        let f = Footer::new(90, 15, Lang::En.text());
        let mut view = View::default();
        let before = p.screen().contents();
        assert!(matches!(
            view.mouse(b"\x1b[<64;10;5M", p.screen(), &f),
            Mouse::Local
        ));
        assert!(view.active());
        assert_eq!(view.screen(p.screen()).scrollback(), 3);
        assert!(!view.screen(p.screen()).contents().contains("linha 79"));
        assert_eq!(p.screen().contents(), before);
        assert_eq!(p.screen().scrollback(), 0);
        view.mouse(b"\x1b[<65;10;5M", p.screen(), &f);
        assert!(!view.active());
        view.mouse(b"\x1b[<64;10;2M", p.screen(), &f);
        assert!(
            !view.active(),
            "header wheel must not reach the application"
        );
        view.mouse(b"\x1b[<64;10;14M", p.screen(), &f);
        assert!(
            !view.active(),
            "footer wheel must not reach the application"
        );
    }
    #[test]
    fn wheel_is_forwarded_in_the_encoding_requested_by_the_remote_application() {
        let mut p = parser();
        let f = Footer::new(90, 15, Lang::En.text());
        let mut view = View::default();
        p.process(b"\x1b[?1000h\x1b[?1006h");
        let Mouse::Remote(bytes) = view.mouse(b"\x1b[<64;10;5M", p.screen(), &f) else {
            panic!()
        };
        // Two rows of tabs above the shell: the fifth row is its third.
        assert_eq!(bytes, b"\x1b[<64;10;3M");
        assert!(!view.active());
        p.process(b"\x1b[?1006l");
        let Mouse::Remote(bytes) = view.mouse(b"\x1b[<65;10;5M", p.screen(), &f) else {
            panic!()
        };
        assert_eq!(bytes, vec![27, b'[', b'M', 97, 42, 35]);
        p.process(b"\x1b[?1005h");
        let Mouse::Remote(bytes) = view.mouse(b"\x1b[<64;300;5M", p.screen(), &f) else {
            panic!()
        };
        assert_eq!(&bytes[..4], b"\x1b[M`");
        assert!(std::str::from_utf8(&bytes[4..]).unwrap().starts_with('Ō'));
    }
    #[test]
    fn frozen_selection_is_stable_while_the_remote_screen_changes() {
        let mut p = parser();
        let f = Footer::new(90, 15, Lang::En.text());
        let mut view = View::default();
        view.select(p.screen());
        let before = view.screen(p.screen()).contents();
        p.process(b"\x1b[2J\x1b[HNEW LIVE OUTPUT");
        assert_eq!(view.screen(p.screen()).contents(), before);
        assert!(matches!(
            view.mouse(b"\x1b[<64;10;5M", p.screen(), &f),
            Mouse::Local
        ));
        view.live();
        assert!(
            view.screen(p.screen())
                .contents()
                .contains("NEW LIVE OUTPUT")
        );
    }
}
