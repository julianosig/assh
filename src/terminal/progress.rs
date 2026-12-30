//! The box over the middle of the shell that shows how far an upload is,
//! and how such boxes are framed.
use crate::{
    i18n::Text,
    remote::upload::Upload,
    terminal::{
        footer::{fit, fit_end, text_width},
        gauges::human_bytes,
    },
};

/// Where the box is, in rows and columns of the shell area, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub top: u16,
    pub left: u16,
    pub width: u16,
    pub height: u16,
}

const HEIGHT: u16 = 4;
const WIDTH_MAX: u16 = 60;
const WIDTH_MIN: u16 = 24;
/// How long an upload runs before the box shows: a small file is done
/// before the box would flash.
pub const SHOW_AFTER: std::time::Duration = std::time::Duration::from_millis(250);

/// The box's place in a shell area of `rows` by `cols`; none when it does
/// not fit.
pub fn place(rows: u16, cols: u16) -> Option<Rect> {
    let width = cols.saturating_sub(4).min(WIDTH_MAX);
    if width < WIDTH_MIN || rows < HEIGHT {
        return None;
    }
    Some(Rect {
        top: (rows - HEIGHT) / 2,
        left: (cols - width) / 2,
        width,
        height: HEIGHT,
    })
}

/// `text` cut and padded to exactly `width` cells.
pub fn padded(text: &str, width: usize) -> String {
    let cut = fit(text, u16::try_from(width).unwrap_or(u16::MAX));
    let used = text_width(&cut);
    format!("{cut}{}", " ".repeat(width.saturating_sub(used)))
}

/// The box's rows for `upload`, each exactly `width` cells wide: a border
/// with the file's name, the bar and its percentage, and how much of how
/// much has arrived.
pub fn lines(text: &Text, upload: &Upload, width: u16) -> Vec<String> {
    let t = &text.term;
    let inner = usize::from(width.saturating_sub(2));
    // The end of a long name is kept: it holds the extension.
    let room = u16::try_from(inner.saturating_sub(4)).unwrap_or(0);
    let name = fit_end(&upload.name, room.saturating_sub(10));
    let (bar, amount) = {
        let total = upload.total.max(1);
        let done = upload.done.min(upload.total);
        let percent = if upload.total == 0 {
            100
        } else {
            done * 100 / total
        };
        let cells = inner.saturating_sub(7);
        let filled = usize::try_from(done.saturating_mul(cells as u64) / total).unwrap_or(cells);
        let filled = if upload.total == 0 { cells } else { filled };
        (
            format!(
                " {}{} {percent:>3}% ",
                "█".repeat(filled),
                "░".repeat(cells - filled)
            ),
            (t.upload_box_amount)(&human_bytes(done), &human_bytes(upload.total)),
        )
    };
    framed(
        &(t.upload_box_title)(&name),
        vec![padded(&bar, inner), padded(&format!(" {amount}"), inner)],
        width,
    )
}

/// A box `width` cells wide: a border with `title` in it, cut to fit, the
/// `rows`, each exactly as wide as its inside, and the border closing it.
pub fn framed(title: &str, rows: Vec<String>, width: u16) -> Vec<String> {
    let inner = usize::from(width.saturating_sub(2));
    let room = u16::try_from(inner.saturating_sub(4)).unwrap_or(0);
    let title = fit(&format!(" {title} "), room);
    let mut lines = vec![format!(
        "┌{title}{}┐",
        "─".repeat(inner - text_width(&title))
    )];
    lines.extend(rows.into_iter().map(|row| format!("│{row}│")));
    lines.push(format!("└{}┘", "─".repeat(inner)));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn upload(name: &str, done: u64, total: u64) -> Upload {
        Upload {
            name: name.into(),
            done,
            total,
            started: std::time::Instant::now(),
        }
    }

    #[test]
    fn the_box_is_centered_and_left_out_when_it_cannot_fit() {
        assert_eq!(
            place(24, 80),
            Some(Rect {
                top: 10,
                left: 10,
                width: 60,
                height: 4
            })
        );
        assert_eq!(
            place(24, 30).map(|rect| (rect.left, rect.width)),
            Some((2, 26))
        );
        assert_eq!(place(3, 80), None);
        assert_eq!(place(24, 27), None);
    }

    #[test]
    fn every_row_has_the_box_width_in_every_language_whatever_the_name() {
        let names = [
            "clipboard.png",
            "relatório final com um nome muito comprido demais para caber.tar.gz",
            "\u{1b}[2J\u{1b}]0;owned\u{7}evil\r\n.png",
            "日本語のファイル名がとても長い場合の表示テスト.png",
            "",
        ];
        for lang in Lang::ALL {
            let text = lang.text();
            for width in [WIDTH_MIN, 31, 45, WIDTH_MAX] {
                for name in names {
                    for (done, total) in [(0, 0), (0, 10), (5, 10), (10, 10), (99, 10)] {
                        let rows = lines(text, &upload(name, done, total), width);
                        assert_eq!(rows.len(), usize::from(HEIGHT));
                        for row in &rows {
                            assert_eq!(text_width(row), usize::from(width), "{lang:?} {row:?}");
                            assert!(!row.chars().any(char::is_control), "{row:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_bar_and_the_percentage_follow_what_arrived() {
        let text = Lang::En.text();
        let row = |done, total| lines(text, &upload("a.png", done, total), 40)[1].clone();
        assert!(row(0, 200).contains("  0%"));
        assert!(row(100, 200).contains(" 50%"));
        assert!(row(200, 200).contains("100%"));
        assert!(!row(200, 200).contains('░'));
        assert!(!row(0, 200).contains('█'));
        // An empty file is done as soon as it starts.
        assert!(row(0, 0).contains("100%"));
        let amount = lines(text, &upload("a.png", 1536, 3 << 20), 40)[2].clone();
        assert!(
            amount.contains("1.5 KiB") && amount.contains("3.0 MiB"),
            "{amount}"
        );
        let name = lines(text, &upload("a-very-long-name-for-a-file.png", 0, 1), 30)[0].clone();
        assert!(name.contains(".png"), "{name}");
    }
}
