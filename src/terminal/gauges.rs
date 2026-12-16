//! The row of gauges under the attached terminal's footer: a server's CPU,
//! memory and disk, each as a bar and a number a person reads at a glance.
use crate::i18n::Text;
use crate::metrics::{Metrics, permille};
use unicode_width::UnicodeWidthStr;

/// What the row shows: the latest sample, if any has come, and whether it
/// is too old to trust as current.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub sample: Option<Metrics>,
    pub stale: bool,
}

/// Colours, as the rest of the footer uses them.
const BACKGROUND: u8 = 235;
const LABEL: u8 = 110;
const VALUE: u8 = 252;
const TRACK: u8 = 238;
const DIM: u8 = 242;
const SEPARATOR: u8 = 240;

/// The colour of a share: calm, busy, nearly full.
fn tone(share: u16) -> u8 {
    match share {
        0..600 => 114,
        600..850 => 221,
        _ => 210,
    }
}

/// `used/total` in binary units that suit `total`, one decimal under ten:
/// `3.1/7.7 GiB`, `44/80 GiB`.
pub fn pair(used: u64, total: u64) -> String {
    let unit = unit_of(total);
    let (used, _) = scaled(used, unit);
    let (total, name) = scaled(total, unit);
    format!("{used}/{total} {name}")
}

const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

/// `bytes` in the largest unit it reaches, such as "12.3 KiB".
pub fn human_bytes(bytes: u64) -> String {
    let (amount, name) = scaled(bytes, unit_of(bytes));
    format!("{amount} {name}")
}

fn unit_of(bytes: u64) -> usize {
    let mut unit = 0;
    while unit + 1 < UNITS.len() && bytes >= 1u64 << (10 * (unit + 1)) {
        unit += 1;
    }
    unit
}

fn scaled(bytes: u64, unit: usize) -> (String, &'static str) {
    if unit == 0 {
        return (bytes.to_string(), UNITS[0]);
    }
    // Tenths of the unit, rounded, in integers: exact at any size.
    let divisor = 1u128 << (10 * unit);
    let tenths = (u128::from(bytes) * 10 + divisor / 2) / divisor;
    let text = if tenths < 100 {
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        ((tenths + 5) / 10).to_string()
    };
    (text, UNITS[unit])
}

/// A bar `cells` wide, filled to `share` (in tenths of a percent) in
/// eighths of a cell.
fn bar(share: u16, cells: usize, colour: u8) -> String {
    const PARTS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let eighths = (usize::from(share.min(1000)) * cells * 8 + 500) / 1000;
    let (full, part) = (eighths / 8, eighths % 8);
    let mut drawn = "█".repeat(full);
    let mut used = full;
    if part > 0 && used < cells {
        drawn.push_str(PARTS[part]);
        used += 1;
    }
    format!(
        "\x1b[38;5;{colour};48;5;{TRACK}m{drawn}{}\x1b[48;5;{BACKGROUND}m",
        " ".repeat(cells - used)
    )
}

struct Gauge {
    label: String,
    share: u16,
    value: String,
}

/// The gauges' row for a terminal `width` cells wide, with its colours.
/// Narrower rows shorten the bars, then drop them, then drop the gauges at
/// the end; the text never takes more than `width` cells.
pub fn row(view: &View, text: &Text, width: usize) -> String {
    let t = &text.term;
    let gauges = match view.sample {
        Some(m) => [
            Gauge {
                label: format!("{} {}×", t.metrics_cpu, m.cpus),
                share: m.cpu_permille,
                value: format!("{}%", (u32::from(m.cpu_permille) + 5) / 10),
            },
            Gauge {
                label: t.metrics_memory.to_string(),
                share: permille(m.mem_used, m.mem_total),
                value: pair(m.mem_used, m.mem_total),
            },
            Gauge {
                label: t.metrics_disk.to_string(),
                share: permille(m.disk_used, m.disk_total),
                value: pair(m.disk_used, m.disk_total),
            },
        ],
        // Nothing yet, or a server that cannot tell: the gauges are there,
        // empty, so the row does not jump when the first sample comes.
        None => [t.metrics_cpu, t.metrics_memory, t.metrics_disk].map(|label| Gauge {
            label: label.to_string(),
            share: 0,
            value: "—".to_string(),
        }),
    };
    let stale = view.stale || view.sample.is_none();
    for count in (1..=gauges.len()).rev() {
        for cells in [12, 10, 8, 6, 4, 0] {
            let shown = &gauges[..count];
            if layout_width(shown, cells) <= width {
                return render(shown, cells, stale);
            }
        }
    }
    String::new()
}

const GAP: &str = "   ";

/// The cells a row of `gauges` takes with bars `cells` wide.
fn layout_width(gauges: &[Gauge], cells: usize) -> usize {
    let each: usize = gauges
        .iter()
        .map(|g| 1 + g.label.width() + 1 + if cells > 0 { cells + 1 } else { 0 } + g.value.width())
        .sum();
    each + GAP.width() * gauges.len().saturating_sub(1)
}

fn render(gauges: &[Gauge], cells: usize, stale: bool) -> String {
    let mut out = String::new();
    for (index, gauge) in gauges.iter().enumerate() {
        if index > 0 {
            out.push_str(&format!("\x1b[22;38;5;{SEPARATOR}m{GAP}"));
        }
        // An old sample is not passed off as current: its bar empties and
        // its number gives way to a dash as wide.
        let (label, value, colour, share) = if stale {
            (DIM, DIM, DIM, 0)
        } else {
            (LABEL, VALUE, tone(gauge.share), gauge.share)
        };
        out.push_str(&format!(" \x1b[1;38;5;{label}m{}\x1b[22m ", gauge.label));
        if cells > 0 {
            out.push_str(&bar(share, cells, colour));
            out.push(' ');
        }
        let shown = if stale {
            format!("{:^width$}", "—", width = gauge.value.width())
        } else {
            gauge.value.clone()
        };
        out.push_str(&format!("\x1b[38;5;{value}m{shown}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    /// What a terminal shows of `styled`: the escape sequences removed.
    fn visible(styled: &str) -> String {
        let mut out = String::new();
        let mut chars = styled.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    fn sample() -> Metrics {
        Metrics {
            cpus: 8,
            cpu_permille: 355,
            mem_used: 3_328_599_654,
            mem_total: 8_267_812_454,
            disk_used: 44 << 30,
            disk_total: 80 << 30,
        }
    }

    #[test]
    fn sizes_read_as_a_person_would_write_them() {
        assert_eq!(pair(1023, 1023), "1023/1023 B");
        assert_eq!(pair(1024, 1536), "1.0/1.5 KiB");
        assert_eq!(pair(100 << 20, 512 << 20), "100/512 MiB");
        assert_eq!(pair(3_328_599_654, 8_267_812_454), "3.1/7.7 GiB");
        assert_eq!(pair(512 << 20, 8 << 30), "0.5/8.0 GiB");
        assert_eq!(pair(44 << 30, 80 << 30), "44/80 GiB");
        assert_eq!(pair(u64::MAX, u64::MAX), "16/16 EiB");
        assert_eq!(pair(0, 1), "0/1 B");
    }

    #[test]
    fn bars_fill_in_eighths_and_never_overflow_their_cells() {
        for share in [0, 1, 62, 125, 355, 500, 999, 1000] {
            for cells in [1, 4, 10] {
                let drawn = visible(&bar(share, cells, 114));
                assert_eq!(drawn.width(), cells, "{share} {cells}: {drawn:?}");
            }
        }
        assert_eq!(visible(&bar(0, 4, 114)), "    ");
        assert_eq!(visible(&bar(1000, 4, 114)), "████");
        assert_eq!(visible(&bar(500, 4, 114)), "██  ");
        assert_eq!(visible(&bar(355, 4, 114)), "█▍  ");
    }

    #[test]
    fn the_colour_says_how_loaded_a_gauge_is() {
        assert_eq!(tone(0), 114);
        assert_eq!(tone(599), 114);
        assert_eq!(tone(600), 221);
        assert_eq!(tone(849), 221);
        assert_eq!(tone(850), 210);
        assert_eq!(tone(1000), 210);
    }

    #[test]
    fn before_the_first_sample_the_gauges_wait_empty() {
        for lang in Lang::ALL {
            let text = lang.text();
            let waiting = visible(&row(&View::default(), text, 120));
            for label in [
                text.term.metrics_cpu,
                text.term.metrics_memory,
                text.term.metrics_disk,
            ] {
                assert!(waiting.contains(label), "{waiting}");
            }
            assert!(waiting.contains('—'), "{waiting}");
            assert!(
                !waiting.contains('█') && !waiting.contains('%'),
                "{waiting}"
            );
            for width in 0..=120 {
                assert!(visible(&row(&View::default(), text, width)).width() <= width);
            }
        }
    }

    #[test]
    fn the_row_fits_every_width_in_every_language() {
        for lang in Lang::ALL {
            let text = lang.text();
            for stale in [false, true] {
                let view = View {
                    sample: Some(sample()),
                    stale,
                };
                let wide = visible(&row(&view, text, 120));
                assert!(wide.contains("CPU 8×"), "{wide}");
                assert!(wide.contains(text.term.metrics_memory), "{wide}");
                assert!(wide.contains(text.term.metrics_disk), "{wide}");
                for number in ["36%", "3.1/7.7 GiB", "44/80 GiB"] {
                    // An old sample shows dashes, never its numbers.
                    assert_eq!(wide.contains(number), !stale, "{wide}");
                }
                assert_eq!(wide.contains('█'), !stale, "{wide}");
                for width in 0..=160 {
                    let shown = visible(&row(&view, text, width));
                    assert!(shown.width() <= width, "{width}: {shown:?}");
                }
                // Before any gauge is dropped, its bar goes.
                let without_bars = visible(&row(&view, text, 60));
                assert!(
                    without_bars.contains(text.term.metrics_disk),
                    "{without_bars}"
                );
                assert!(!without_bars.contains('█'), "{without_bars}");
                // A narrow terminal still shows the processors.
                let narrow = visible(&row(&view, text, 16));
                assert!(narrow.contains("CPU"), "{narrow}");
                assert_eq!(narrow.contains("36%"), !stale, "{narrow}");
            }
        }
    }
}
