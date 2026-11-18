//! Layout of the key-hint rows in the dashboard footer and in the footer of
//! the attached terminal. It only measures and pads text; each caller styles
//! the result for its own renderer.
use unicode_width::UnicodeWidthStr;

/// What a renderer writes between two cells, and after a group title.
pub const GAP: &str = "   ";

/// One line of hints: a group title followed by `(key, label)` pairs.
pub struct Row<'a> {
    pub title: &'a str,
    pub hints: Vec<(&'a str, &'a str)>,
}

/// A laid-out line. Titles share one width; a renderer writes one column of
/// margin, the title and [`GAP`] when titles are in use, then each cell as
/// `key`, a space and `label`, with [`GAP`] between cells.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub title: String,
    pub cells: Vec<Cell>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Cell {
    pub key: String,
    pub label: String,
}

/// Lays rows out as a table whose columns align across rows, at most `width`
/// columns wide. Uses the first of `variants` whose columns all fit; when
/// none does, uses the last one and drops columns from the right, so the
/// first hints of each row are the ones that must survive. Order the
/// variants from the most to the least descriptive labels.
pub fn grid(variants: &[Vec<Row>], width: usize) -> Vec<Line> {
    let mut last = vec![];
    for rows in variants {
        let title = title_width(rows);
        let columns = rows.iter().map(|r| r.hints.len()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns)
            .map(|index| {
                rows.iter()
                    .filter_map(|r| r.hints.get(index))
                    .map(cell_width)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let kept = fitting(&widths, width.saturating_sub(indent(title)));
        last = rows
            .iter()
            .map(|row| Line {
                title: pad(row.title, title),
                cells: row
                    .hints
                    .iter()
                    .take(kept)
                    .zip(&widths)
                    .map(|((key, label), &cell)| Cell {
                        key: (*key).to_string(),
                        label: pad(label, cell - key.width() - 1),
                    })
                    .collect(),
            })
            .collect();
        if kept == columns {
            break;
        }
    }
    last
}

/// Like [`grid`], but lays each row out on its own, sharing only the title
/// column: for rows whose hints are unrelated to the ones above them.
pub fn flow(variants: &[Vec<Row>], width: usize) -> Vec<Line> {
    let mut last = vec![];
    for rows in variants {
        let title = title_width(rows);
        let available = width.saturating_sub(indent(title));
        let mut complete = true;
        last = rows
            .iter()
            .map(|row| {
                let widths: Vec<usize> = row.hints.iter().map(cell_width).collect();
                let kept = fitting(&widths, available);
                complete &= kept == widths.len();
                Line {
                    title: pad(row.title, title),
                    cells: row
                        .hints
                        .iter()
                        .take(kept)
                        .map(|(key, label)| Cell {
                            key: (*key).to_string(),
                            label: (*label).to_string(),
                        })
                        .collect(),
                }
            })
            .collect();
        if complete {
            break;
        }
    }
    last
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}
fn title_width(rows: &[Row]) -> usize {
    rows.iter().map(|r| r.title.width()).max().unwrap_or(0)
}
/// Columns used before the first cell: the margin, then the title and its gap.
fn indent(title: usize) -> usize {
    1 + if title > 0 { title + GAP.len() } else { 0 }
}
fn cell_width((key, label): &(&str, &str)) -> usize {
    key.width() + 1 + label.width()
}
/// How many leading cells of the given widths fit in `available` columns.
fn fitting(widths: &[usize], available: usize) -> usize {
    let mut used = 0;
    widths
        .iter()
        .enumerate()
        .take_while(|(index, cell)| {
            used += **cell + if *index > 0 { GAP.len() } else { 0 };
            used <= available
        })
        .count()
}

/// The width of a laid-out line as a renderer writes it, ignoring the
/// padding after its last cell.
#[cfg(test)]
pub fn rendered_width(line: &Line) -> usize {
    let cells: usize = line
        .cells
        .iter()
        .map(|c| c.key.width() + 1 + c.label.width())
        .sum();
    let trailing = line
        .cells
        .last()
        .map_or(0, |c| c.label.width() - c.label.trim_end().width());
    indent(line.title.width()) + cells + GAP.len() * line.cells.len().saturating_sub(1) - trailing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row<'static>> {
        vec![
            Row {
                title: "HOSTS",
                hints: vec![
                    ("↑↓", "select"),
                    ("Enter", "open SSH"),
                    ("t", "mirror port"),
                ],
            },
            Row {
                title: "TUNNELS",
                hints: vec![("←→", "select"), ("Space", "on/pause")],
            },
        ]
    }

    #[test]
    fn grid_columns_start_at_the_same_place_in_every_row() {
        let lines = grid(&[rows()], 80);
        assert_eq!(lines[0].title, "HOSTS  ");
        assert_eq!(lines[1].title, "TUNNELS");
        let start = |line: &Line, index: usize| {
            line.cells[..index]
                .iter()
                .map(|c| c.key.width() + 1 + c.label.width() + GAP.len())
                .sum::<usize>()
        };
        assert_eq!(start(&lines[0], 1), start(&lines[1], 1));
        assert_eq!(lines[0].cells[1].key, "Enter");
        assert_eq!(lines[1].cells[1].label, "on/pause");
        assert_eq!(lines[1].cells.len(), 2);
    }

    #[test]
    fn hints_that_do_not_fit_are_dropped_from_the_right() {
        for width in 0..80 {
            for line in grid(&[rows()], width)
                .into_iter()
                .chain(flow(&[rows()], width))
            {
                assert!(
                    line.cells.is_empty() || rendered_width(&line) <= width,
                    "width {width}: {line:?}"
                );
            }
        }
        assert_eq!(grid(&[rows()], 30)[0].cells.len(), 1);
        assert_eq!(grid(&[rows()], 5)[0].cells.len(), 0);
    }

    #[test]
    fn shorter_labels_are_preferred_over_dropping_hints() {
        let variants = || {
            [
                vec![Row {
                    title: "",
                    hints: vec![("r", "reconnect now"), ("q", "quit")],
                }],
                vec![Row {
                    title: "",
                    hints: vec![("r", "retry"), ("q", "quit")],
                }],
            ]
        };
        assert_eq!(flow(&variants(), 40)[0].cells[0].label, "reconnect now");
        let narrow = flow(&variants(), 20);
        assert_eq!(narrow[0].cells[0].label, "retry");
        assert_eq!(narrow[0].cells.len(), 2);
        assert_eq!(flow(&variants(), 10)[0].cells.len(), 1);
        assert_eq!(grid(&variants(), 40)[0].cells[0].label, "reconnect now");
        assert_eq!(grid(&variants(), 20)[0].cells[0].label, "retry");
    }

    #[test]
    fn flow_rows_are_independent_but_share_the_title_column() {
        let lines = flow(&[rows()], 80);
        assert_eq!(lines[0].title.width(), lines[1].title.width());
        assert_eq!(lines[0].cells[0].label, "select");
        assert_eq!(lines[0].cells.len(), 3);
    }
}
