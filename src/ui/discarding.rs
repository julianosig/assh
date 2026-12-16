//! The notice shown while a paste begun at the lock is being dropped: the
//! keys go into it until it ends, so the person sees why they do nothing.

use crate::i18n::Text;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Flex, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

/// A paste dropped this quickly ends before anyone could read a notice.
pub const SHOWN_AFTER: Duration = Duration::from_millis(300);

/// Cells of the moving bar.
const BAR: usize = 24;
/// Cells of the part that moves along it.
const RUNNER: usize = 6;

/// The moving bar after `elapsed`: a block that sweeps back and forth, as
/// how much is left cannot be known.
pub fn bar(elapsed: Duration) -> String {
    let span = BAR - RUNNER;
    let step = (elapsed.as_millis() / 80) as usize % (2 * span);
    let at = if step <= span { step } else { 2 * span - step };
    let mut bar = "░".repeat(at);
    bar.push_str(&"█".repeat(RUNNER));
    bar.push_str(&"░".repeat(BAR - RUNNER - at));
    bar
}

/// Draws the notice at the bottom of the screen, over whatever is there.
pub fn draw(text: &Text, frame: &mut Frame, dropped: u64, elapsed: Duration) {
    let area = frame.area();
    let dim = Style::default().fg(Color::DarkGray);
    let size = crate::terminal::gauges::human_bytes(dropped);
    let mut lines = vec![
        Line::from(Span::styled(text.lock.discarding_reason, dim)),
        Line::from(vec![
            Span::styled(bar(elapsed), Style::default().fg(Color::Yellow)),
            Span::raw(" "),
            Span::raw((text.lock.discarding_count)(&size)),
        ]),
        Line::from(Span::styled(text.lock.discarding_wait, dim)),
    ];
    // A short terminal keeps the moving bar, which shows that it is alive.
    if area.height < 7 {
        lines = vec![lines.swap_remove(1)];
    }
    let title = text.lock.discarding_title;
    let width = lines
        .iter()
        .map(|line| line.to_string().width())
        .max()
        .unwrap_or(0)
        .max(title.width() + 4) as u16
        + 4;
    let height = (lines.len() as u16 + 2).min(area.height);
    let [_, row] = Layout::vertical([Constraint::Fill(1), Constraint::Length(height)]).areas(area);
    let [cell] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(row);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Yellow))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .title_alignment(Alignment::Center);
    frame.render_widget(Clear, cell);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .alignment(Alignment::Center),
        cell,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(lang: Lang, width: u16, height: u16, elapsed: Duration) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| draw(lang.text(), frame, 12_600, elapsed))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_notice_fits_in_every_language_and_its_bar_moves() {
        for lang in Lang::ALL {
            let text = lang.text();
            let wide = screen(lang, 100, 24, Duration::ZERO);
            for expected in [
                text.lock.discarding_title,
                text.lock.discarding_reason,
                text.lock.discarding_wait,
                &(text.lock.discarding_count)(&crate::terminal::gauges::human_bytes(12_600)),
            ] {
                assert!(wide.contains(expected), "{lang:?}: {expected}\n{wide}");
            }
            for (width, height) in [(60, 20), (40, 6), (20, 3)] {
                let small = screen(lang, width, height, Duration::ZERO);
                assert!(small.contains("█"), "{lang:?} {width}x{height}\n{small}");
            }
        }
        assert_ne!(bar(Duration::ZERO), bar(Duration::from_millis(400)));
        for millis in (0..5000).step_by(37) {
            let drawn = bar(Duration::from_millis(millis));
            assert_eq!(drawn.chars().count(), BAR);
            assert_eq!(drawn.matches('█').count(), RUNNER);
        }
    }
}
