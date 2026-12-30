//! The box over the middle of the shell that lists the shortcuts while the
//! prefix (`Ctrl+B`) waits for its key: one per line, the key and what it
//! does in a few plain words.
use crate::{
    i18n::Text,
    terminal::{
        footer::text_width,
        progress::{Rect, framed, padded},
    },
};

/// The narrowest box worth showing: a key and a few words.
const WIDTH_MIN: u16 = 24;

/// The keys and what they do, in the order shown; the last, how to close
/// the box, is always shown, and on a short screen the ones before it are
/// cut from the end.
fn entries(text: &Text) -> Vec<(&'static str, &'static str)> {
    let s = &text.term.shortcuts;
    vec![
        ("d", s.dashboard),
        ("[ ]", s.switch),
        ("← →", s.pick),
        ("0-99", s.open),
        (",", s.rename),
        ("h", s.header),
        ("f", s.footer),
        ("p", s.paste),
        ("g", s.download),
        ("t", s.tunnel),
        ("m", s.select),
        ("r", s.reconnect),
        ("q", s.quit),
        ("Ctrl+B", s.prefix),
        ("Esc", s.close),
    ]
}

/// The box's place in a shell area of `rows` by `cols`, from 0, and its
/// lines, each exactly as wide as the box; none when it does not fit.
pub fn layout(text: &Text, rows: u16, cols: u16) -> Option<(Rect, Vec<String>)> {
    let mut entries = entries(text);
    let key = entries
        .iter()
        .map(|(key, _)| text_width(key))
        .max()
        .unwrap_or(0);
    let words = entries
        .iter()
        .map(|(_, words)| text_width(words))
        .max()
        .unwrap_or(0);
    // A space, the key, two spaces, the words, a space; and the border.
    let wanted = u16::try_from(key + words + 6).unwrap_or(u16::MAX);
    let width = wanted.min(cols.saturating_sub(4));
    // The border, the way to close it and at least one shortcut.
    if width < WIDTH_MIN || rows < 4 {
        return None;
    }
    let shown = usize::from(rows - 2);
    if entries.len() > shown {
        let close = entries.pop();
        entries.truncate(shown - 1);
        entries.extend(close);
    }
    let inner = usize::from(width - 2);
    let words_room = inner.saturating_sub(key + 4);
    let body = entries
        .iter()
        .map(|(name, words)| {
            // The key in the colour the footer gives keys, its words plain,
            // on the box's background.
            format!(
                " \x1b[1;38;5;81m{}\x1b[22;38;5;252m  {} ",
                padded(name, key),
                padded(words, words_room)
            )
        })
        .collect();
    let lines = framed(text.term.shortcuts.title, body, width);
    let height = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let rect = Rect {
        top: (rows - height) / 2,
        left: (cols - width) / 2,
        width,
        height,
    };
    Some((rect, lines))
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
    fn every_shortcut_is_listed_inside_the_box() {
        for lang in Lang::ALL {
            let text = lang.text();
            let (rect, lines) = layout(text, 24, 80).unwrap();
            assert_eq!(usize::from(rect.height), lines.len());
            assert!(rect.left + rect.width <= 80 && rect.top + rect.height <= 24);
            for line in &lines {
                assert_eq!(
                    text_width(&shown(line)),
                    usize::from(rect.width),
                    "{line:?}"
                );
            }
            let all: String = lines.iter().map(|line| shown(line)).collect();
            assert!(all.contains(text.term.shortcuts.title));
            for (key, words) in entries(text) {
                assert!(
                    all.contains(key) && all.contains(words),
                    "{lang:?}: {key} {words}"
                );
            }
        }
    }

    #[test]
    fn a_small_shell_keeps_the_first_shortcuts_and_how_to_close() {
        for lang in Lang::ALL {
            let text = lang.text();
            let (rect, lines) = layout(text, 6, 30).unwrap();
            assert_eq!(rect.height, 6);
            let all: String = lines.iter().map(|line| shown(line)).collect();
            assert!(all.contains(" d ") && all.contains("Esc"), "{all}");
            for line in &lines {
                assert_eq!(text_width(&shown(line)), 26, "{line:?}");
            }
            assert!(layout(text, 3, 80).is_none());
            assert!(layout(text, 24, 20).is_none());
        }
    }
}
