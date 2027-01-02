//! Dashboard layout. The direct SSH stream keeps its own protocol-aware chrome.
use super::{App, Column, Picker, PortPrompt, opened_minutes, render_terminal};
use crate::hints::{self, Row};
use crate::i18n::Text;
use crate::remote::ssh::safe_text;
use crate::terminal::session::Session;
use crate::terminal::status::{SessionStatus, Tone};
use crate::tunnel::TunnelState;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const BORDER: Color = Color::Indexed(60);
const TEXT: Color = Color::Indexed(252);
const MUTED: Color = Color::Indexed(245);
const CYAN: Color = Color::Indexed(81);
const GREEN: Color = Color::Indexed(114);
const PURPLE: Color = Color::Indexed(141);
const AMBER: Color = Color::Indexed(221);
const RED: Color = Color::Indexed(210);
/// Columns between two tabs.
const TAB_GAP: usize = 3;
/// Rows of the name over the dashboard: its two and a blank one.
const NAME_ROWS: u16 = 3;
/// The screen height from which the name is drawn: shorter ones keep the
/// rows for the lists.
const NAME_MIN_ROWS: u16 = 24;
/// What marks the selected server or tunnel, in place of its bullet.
const ARROW: &str = "▸";

fn span(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(color))
}
fn bold(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(
        text.into(),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
}
fn fit(text: &str, width: usize) -> String {
    let text = safe_text(text);
    if text.width() <= width {
        return text;
    }
    let mut result = String::new();
    let mut used = 0;
    for c in text.chars() {
        let size = c.width().unwrap_or(0);
        if used + size >= width {
            break;
        }
        result.push(c);
        used += size;
    }
    if width > 0 {
        result.push('…');
    }
    result
}
fn panel(title: String, color: Color) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().fg(TEXT))
        .title(Line::from(bold(format!(" {title} "), color)))
}
fn hint(key: &str, action: &str, color: Color) -> Vec<Span<'static>> {
    vec![
        bold(format!(" {key} "), color),
        span(format!("{action}  "), TEXT),
    ]
}

pub(super) fn draw(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    // While a tab is open, the sessions column points at it.
    if let Some(i) = app.active {
        app.selected_session = i;
    }
    // The terminal's own background shows through: nothing here sets one.
    frame.render_widget(Block::new().style(Style::default().fg(TEXT)), area);
    if area.width < 60 || area.height < 20 {
        compact_workspace(app, frame, area);
        if let Some(prompt) = &app.port_prompt {
            modal(prompt, app.text, frame);
        }
        if let Some(picker) = &app.picker {
            picker_modal(picker, app.text, frame);
        }
        if let Some(lookup) = &app.lookup {
            lookup_modal(lookup, app.text, frame);
        }
        if let Some(found) = &app.outdated {
            outdated_modal(found, app.text, frame);
        }
        return;
    }
    // With no tab open the sessions are a column like the others, under
    // the name when the screen is tall enough for it; an open tab keeps the
    // tabs row above it.
    let named = app.active.is_none() && area.height >= NAME_MIN_ROWS;
    let top = if app.active.is_some() {
        2
    } else if named {
        NAME_ROWS
    } else {
        0
    };
    // The idle footer is the notice alone: the keys sit by their titles.
    let bottom = if footer_idle(app) { 2 } else { 5 };
    let areas = Layout::vertical([
        Constraint::Length(top),
        Constraint::Min(4),
        Constraint::Length(bottom),
    ])
    .split(area);
    if named {
        let name = Rect {
            x: areas[0].x + 1,
            width: areas[0].width.saturating_sub(1),
            height: NAME_ROWS - 1,
            ..areas[0]
        };
        let mark = super::lock::small_wordmark(app.text.ui.workspace_word);
        frame.render_widget(Paragraph::new(mark), name);
    }
    if let Some(i) = app.active {
        header(app, frame, areas[0]);
        let session = &mut app.sessions[i];
        let block = panel(
            format!(
                "{} · {}",
                safe_text(session.saved.display_title()),
                safe_text(&session.status.text(app.text))
            ),
            CYAN,
        );
        let inner = block.inner(areas[1]);
        session.resize(inner.height, inner.width);
        frame.render_widget(block, areas[1]);
        render_terminal(frame, inner, session.parser.screen());
        footer(app, frame, areas[2], false);
    } else {
        dashboard(app, frame, areas[1]);
        footer(app, frame, areas[2], false);
    }
    if let Some(prompt) = &app.port_prompt {
        modal(prompt, app.text, frame);
    }
    if let Some(picker) = &app.picker {
        picker_modal(picker, app.text, frame);
    }
    if let Some(lookup) = &app.lookup {
        lookup_modal(lookup, app.text, frame);
    }
    if let Some(found) = &app.outdated {
        outdated_modal(found, app.text, frame);
    }
}

/// Whether the footer shows only the notice: the dashboard is waiting for
/// its own keys, which sit beside the section titles.
fn footer_idle(app: &App) -> bool {
    let failed = !app.direct_requested
        && app
            .active
            .is_some_and(|i| app.sessions.get(i).is_some_and(|s| s.process.is_none()));
    let opening = app.direct_requested && app.active.is_some();
    app.port_prompt.is_none() && app.picker.is_none() && !app.prefix && !opening && !failed
}

/// Whether the sections show their keys: the dashboard takes them, and no
/// tab number is being typed, whose Enter opens that tab instead.
fn section_keys(app: &App) -> bool {
    footer_idle(app) && app.tab_number.is_none()
}

/// A section's title and, when the dashboard takes keys, its shortcuts on
/// the rows under it, wrapped when the column is narrow: no key is dropped.
fn section_lines(
    title: String,
    color: Color,
    keys: &[(&str, &str)],
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(vec![span(" ", TEXT), bold(title, color)])];
    if keys.is_empty() {
        return lines;
    }
    let mut used = 1;
    let mut spans = vec![span(" ", TEXT)];
    for (key, label) in keys {
        let mut cell = key.width() + 1 + label.width();
        let gap = hints::GAP.width();
        if used + gap + cell > width && used > 1 {
            lines.push(Line::from(std::mem::take(&mut spans)));
            spans.push(span(" ", TEXT));
            used = 1;
        } else if used > 1 {
            spans.push(span(hints::GAP, TEXT));
            used += gap;
        }
        // A key and label wider than the column keep the key, cut the label.
        let label = if used + cell > width {
            fit(label, width.saturating_sub(used + key.width() + 1))
        } else {
            label.to_string()
        };
        cell = key.width() + 1 + label.width();
        spans.push(bold(key.to_string(), color));
        spans.push(span(format!(" {label}"), TEXT));
        used += cell;
    }
    lines.push(Line::from(spans));
    lines
}

/// The sessions' title, with their keys when the dashboard takes them.
fn sessions_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let (t, k) = (&app.text.ui, &app.text.keys);
    let keys: &[(&str, &str)] = if section_keys(app) {
        &[
            ("↑↓", k.select),
            ("Enter/0–99", k.open),
            ("Tab", k.next),
            ("r", k.reconnect),
        ]
    } else {
        &[]
    };
    section_lines(
        format!(
            "{} · {}",
            t.sessions_title,
            position(app.selected_session, app.sessions.len())
        ),
        PURPLE,
        keys,
        width,
    )
}

/// The tabs, one a row: a bullet in the tab's colour, its number, its title
/// and, when it failed, the word that says so. When they do not all fit,
/// the rows show the selected one and its neighbours, and the last row
/// counts the others, in red when one of them failed.
fn sessions(app: &App, frame: &mut Frame, area: Rect) {
    let t = &app.text.ui;
    if app.sessions.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(" {}", t.sessions_empty))
                .style(Style::default().fg(MUTED))
                .wrap(ratatui::widgets::Wrap { trim: false }),
            area,
        );
        return;
    }
    let (rows, width) = (area.height as usize, area.width as usize);
    let total = app.sessions.len();
    let selected = app.selected_session.min(total - 1);
    // The count needs a row of its own, and the selected tab comes first.
    let shown = if total <= rows {
        total
    } else {
        rows.saturating_sub(1).max(1).min(total)
    };
    let start = selected.saturating_sub(shown - 1).min(total - shown);
    let number_width = (total - 1).to_string().len();
    let focused = app.focus == Column::Sessions;
    let mut lines = (start..start + shown)
        .map(|i| {
            let session = &app.sessions[i];
            let (color, badge) = tab_state(app, session);
            let badge = badge.map(|word| format!("  {word}")).unwrap_or_default();
            let number = format!("{i:>number_width$}  ");
            let room = width.saturating_sub(5 + number.width() + badge.width());
            let title = fit(session.saved.display_title(), room.max(1));
            // The selected tab, while its column has the arrows: an arrow in
            // front of its bullet, and its title bold in purple.
            let mut line = if focused && i == selected {
                vec![bold(format!(" {ARROW} "), PURPLE), bold("■ ", color)]
            } else {
                vec![span("   ", TEXT), span("■ ", color)]
            };
            line.push(span(number, PURPLE));
            line.push(if focused && i == selected {
                bold(title, PURPLE)
            } else {
                span(title, TEXT)
            });
            line.push(span(badge, RED));
            Line::from(line)
        })
        .collect::<Vec<_>>();
    let hidden = total - shown;
    if hidden > 0 && rows > shown {
        let failed = app.sessions[..start]
            .iter()
            .chain(&app.sessions[start + shown..])
            .any(|s| tab_state(app, s).0 == RED);
        let more = (t.sessions_more)(hidden);
        lines.push(Line::from(span(
            format!("   {}", fit(&more, width.saturating_sub(3))),
            if failed { RED } else { MUTED },
        )));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// A tab's colour, and the word it adds to its title when it failed: the
/// same order the old session list used, an error first, then a check.
fn tab_state(app: &App, session: &Session) -> (Color, Option<&'static str>) {
    // A paused tab still checks when it is opened, but is not checking now.
    let checking =
        (session.check_remote && !session.stopped) || session.status == SessionStatus::Checking;
    if session.status.tone() == Tone::Error {
        (RED, Some(app.text.ui.badge_failed))
    } else if checking {
        (AMBER, None)
    } else {
        (PURPLE, None)
    }
}

/// The tabs shown, `start..end`, in `room` columns: as many as fit, starting
/// early enough that the selected one is among them. Tabs are
/// [`TAB_GAP`] columns apart; hidden tabs at either side take a two-column
/// marker.
fn visible_tabs(widths: &[usize], active: Option<usize>, room: usize) -> (usize, usize) {
    // Widths summed once, so each test below is constant time.
    let before = std::iter::once(0)
        .chain(widths.iter().scan(0, |sum, w| {
            *sum += w;
            Some(*sum)
        }))
        .collect::<Vec<_>>();
    let fits = |start: usize, end: usize| {
        let tabs = before[end] - before[start] + TAB_GAP * (end - start).saturating_sub(1);
        let markers = 2 * (usize::from(start > 0) + usize::from(end < widths.len()));
        tabs + markers <= room
    };
    let mut start = 0;
    if let Some(active) = active.filter(|&a| a < widths.len()) {
        while start < active && !fits(start, active + 1) {
            start += 1;
        }
    }
    let mut end = start;
    while end < widths.len() && fits(start, end + 1) {
        end += 1;
    }
    // Even a tab too wide for the row is shown, clipped, rather than none.
    (start, end.max((start + 1).min(widths.len())))
}

/// The tabs, on the top row with a column of margin; the row below is left
/// blank, so what follows does not touch them.
fn header(app: &App, frame: &mut Frame, area: Rect) {
    let inner = Rect {
        x: area.x + 1,
        width: area.width.saturating_sub(2),
        height: area.height.min(1),
        ..area
    };
    if app.sessions.is_empty() {
        let hint = span(app.text.ui.sessions_empty, MUTED);
        frame.render_widget(Paragraph::new(Line::from(hint)), inner);
        return;
    }
    // The open tab, or the selected one while the sessions have the arrows.
    let marked =
        app.active.or((app.focus == Column::Sessions)
            .then(|| app.selected_session.min(app.sessions.len() - 1)));
    let tabs = app
        .sessions
        .iter()
        .enumerate()
        .map(|(i, session)| {
            let (color, badge) = tab_state(app, session);
            // The title is cut, never the word that says the tab failed: it
            // gets what the row leaves after the number, the word and the
            // markers for hidden tabs, up to 20 columns.
            let badge = badge.map(|word| format!(" · {word}")).unwrap_or_default();
            let number = format!("{i} ");
            let room = (inner.width as usize)
                .saturating_sub(number.width() + badge.width() + 4)
                .clamp(1, 20);
            let title = format!(
                "{number}{}{badge}",
                fit(session.saved.display_title(), room)
            );
            // The selected tab is bold in its colour; the others are grey,
            // unless failing or checking says something.
            let style = if marked == Some(i) {
                Style::default().fg(color).add_modifier(Modifier::BOLD)
            } else if color == PURPLE {
                Style::default().fg(MUTED)
            } else {
                Style::default().fg(color)
            };
            (title, style, color)
        })
        .collect::<Vec<_>>();
    let widths = tabs
        .iter()
        .map(|(title, ..)| title.width())
        .collect::<Vec<_>>();
    let (start, end) = visible_tabs(&widths, marked, inner.width as usize);
    // A hidden tab's marker is red when any tab it stands for failed.
    let marker = |hidden: &[(String, Style, Color)], text: &str| {
        let failed = hidden.iter().any(|(.., color)| *color == RED);
        bold(text.to_string(), if failed { RED } else { MUTED })
    };
    let mut line = vec![];
    if start > 0 {
        line.push(marker(&tabs[..start], "‹ "));
    }
    for (n, (title, style, _)) in tabs[start..end].iter().enumerate() {
        if n > 0 {
            line.push(Span::raw(" ".repeat(TAB_GAP)));
        }
        line.push(Span::styled(title.clone(), *style));
    }
    if end < tabs.len() {
        line.push(marker(&tabs[end..], " ›"));
    }
    frame.render_widget(Paragraph::new(Line::from(line)), inner);
}

/// Where the selection is in a list of `len`, as a column's title shows it:
/// `3/15`, counted from one, and `0/0` for an empty list. A selection left
/// past the end by a list that shrank counts as the last.
fn position(selected: usize, len: usize) -> String {
    format!("{}/{len}", selected.saturating_add(1).min(len))
}

/// A column with its title and keys on top, in `height` rows so that the
/// columns side by side start their lists on the same row, and one blank
/// row under them; returns the rows below.
fn section(lines: Vec<Line<'static>>, height: u16, frame: &mut Frame, area: Rect) -> Rect {
    let height = (height + 1).min(area.height);
    let rows = Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).split(area);
    frame.render_widget(Paragraph::new(lines), rows[0]);
    rows[1]
}

/// The rows of the tallest heading among `columns`.
fn tallest(columns: &[&Vec<Line<'static>>]) -> u16 {
    columns.iter().map(|lines| lines.len()).max().unwrap_or(0) as u16
}

/// Servers, sessions and tunnels side by side, two blank columns apart.
/// Under a hundred columns the sessions go under the servers, so the
/// tunnels keep room for their port, name and state.
fn dashboard(app: &App, frame: &mut Frame, area: Rect) {
    let gap = Constraint::Length(2);
    if area.width >= 100 {
        let cols = Layout::horizontal([
            Constraint::Percentage(30),
            gap,
            Constraint::Percentage(26),
            gap,
            Constraint::Min(0),
        ])
        .split(area);
        let h = hosts_lines(app, cols[0].width as usize);
        let s = sessions_lines(app, cols[2].width as usize);
        let t = tunnels_lines(app, cols[4].width as usize);
        let height = tallest(&[&h, &s, &t]);
        let inner = section(h, height, frame, cols[0]);
        hosts(app, frame, inner);
        let inner = section(s, height, frame, cols[2]);
        sessions(app, frame, inner);
        let inner = section(t, height, frame, cols[4]);
        tunnels(app, frame, inner);
        return;
    }
    let cols =
        Layout::horizontal([Constraint::Percentage(30), gap, Constraint::Min(0)]).split(area);
    let h = hosts_lines(app, cols[0].width as usize);
    let t = tunnels_lines(app, cols[2].width as usize);
    let s = sessions_lines(app, cols[0].width as usize);
    let height = tallest(&[&h, &t]);
    // A blank row, the heading, a blank row and the tabs, in at most half
    // the column.
    let rows = if app.sessions.is_empty() {
        wrap(
            app.text.ui.sessions_empty,
            (cols[0].width as usize).saturating_sub(1),
        )
        .len()
    } else {
        app.sessions.len()
    };
    let wanted = 1 + s.len() + 1 + rows;
    let below = wanted.min(usize::from(cols[0].height / 2)) as u16;
    let left = Layout::vertical([Constraint::Min(0), Constraint::Length(below)]).split(cols[0]);
    let inner = section(h, height, frame, left[0]);
    hosts(app, frame, inner);
    let lower = Rect {
        y: left[1].y + 1,
        height: left[1].height.saturating_sub(1),
        ..left[1]
    };
    let rows = s.len() as u16;
    let inner = section(s, rows, frame, lower);
    sessions(app, frame, inner);
    let inner = section(t, height, frame, cols[2]);
    tunnels(app, frame, inner);
}

/// The servers' title, with their keys when the dashboard takes them.
fn hosts_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let t = &app.text.ui;
    let label = if width < 24 {
        t.hosts_title
    } else {
        t.servers_title
    };
    let k = &app.text.keys;
    let keys: &[(&str, &str)] = if section_keys(app) {
        &[
            ("↑↓", k.select),
            ("Enter", k.open_ssh),
            ("t", k.mirror_port),
            ("h", k.reload),
        ]
    } else {
        &[]
    };
    let title = format!("{label} · {}", position(app.selected_host, app.hosts.len()));
    section_lines(title, CYAN, keys, width)
}

/// The servers, one a row; `inner` is the column under its heading.
fn hosts(app: &App, frame: &mut Frame, inner: Rect) {
    let t = &app.text.ui;
    if app.hosts.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(" {}\n {}", t.no_alias, t.check_ssh_config))
                .style(Style::default().fg(MUTED)),
            inner,
        );
        return;
    }
    let width = inner.width.saturating_sub(6) as usize;
    let items = app
        .hosts
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let name = fit(h, width);
            // The selected server, while its column has the arrows: an arrow
            // in front of its bullet, and its name bold in cyan.
            ListItem::new(Line::from(
                if i == app.selected_host && app.focus == Column::Servers {
                    vec![bold(format!(" {ARROW} ◆ "), CYAN), bold(name, CYAN)]
                } else {
                    vec![span("   ◆ ", CYAN), span(name, TEXT)]
                },
            ))
        })
        .collect::<Vec<_>>();
    let mut state = ListState::default().with_selected(Some(app.selected_host));
    frame.render_stateful_widget(List::new(items), inner, &mut state);
}

/// The tunnels' title, with their keys when the dashboard takes them, and
/// what keeps them up.
fn tunnels_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let t = &app.text.ui;
    let k = &app.text.keys;
    let keys: &[(&str, &str)] = if section_keys(app) {
        &[("↑↓", k.select), (k.space, k.on_pause), ("x", k.remove)]
    } else {
        &[]
    };
    let title = format!(
        "{} · {}",
        t.tunnels_title,
        position(app.selected_tunnel, app.tunnels.len())
    );
    let mut lines = section_lines(title, GREEN, keys, width);
    lines.extend(
        wrap(t.tunnels_note, width.saturating_sub(1))
            .into_iter()
            .map(|row| Line::from(span(format!(" {row}"), MUTED))),
    );
    lines
}

/// `text` in rows of at most `width` columns, broken between words; a word
/// longer than a row is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match rows.last_mut() {
            Some(row) if row.width() + 1 + word.width() <= width => {
                row.push(' ');
                row.push_str(word);
            }
            _ => rows.push(fit(word, width.max(1))),
        }
    }
    rows
}

/// The tunnels, one a row; `inner` is the column under its heading.
fn tunnels(app: &App, frame: &mut Frame, inner: Rect) {
    let t = &app.text.ui;
    if app.tunnels.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(bold(format!("  {}", t.mirror_a_port), GREEN)),
                Line::from(span(format!("  {}", t.mirror_how), TEXT)),
                Line::from(span(format!("  {}", t.mirror_restored), MUTED)),
            ]),
            inner,
        );
        return;
    }
    let width = inner.width as usize;
    // The local ports line up: the column is as wide as the widest mirror's.
    let port_width = app
        .tunnels
        .iter()
        .filter_map(|tunnel| tunnel.mirror.as_ref())
        .map(|m| m.local().to_string().width())
        .max()
        .unwrap_or(0);
    let items = app
        .tunnels
        .iter()
        .enumerate()
        .map(|(i, tunnel)| {
            let listening = matches!(tunnel.state, TunnelState::Listening(_));
            let color = if !tunnel.enabled {
                MUTED
            } else if tunnel.last_error.is_some() {
                RED
            } else if listening {
                GREEN
            } else {
                AMBER
            };
            let status = if !tunnel.enabled {
                t.paused.to_string()
            } else if listening {
                t.listening.to_string()
            } else {
                tunnel.state.text(app.text)
            };
            let status = fit(&status, 22);
            // Where it listens, in blue before the name: a mirror's local
            // port, or a configured forward with its kind, cut so that the
            // name and the state keep their room.
            let port = if let Some(m) = &tunnel.mirror {
                format!("{:>port_width$}", m.local())
            } else {
                let spec = safe_text(&format!(
                    "{} {}",
                    tunnel.spec.kind.flag(),
                    tunnel.spec.forward
                ));
                fit(
                    &spec,
                    width
                        .saturating_sub(5 + status.width() + 2 + 12)
                        .clamp(4, 24),
                )
            };
            let name_width = width.saturating_sub(5 + port.width() + 2 + status.width() + 2);
            // A mirror's remote port is never cut: only its server's name is.
            let name = match &tunnel.mirror {
                Some(m) => {
                    let port = format!(":{}", m.remote_port);
                    let host = fit(&m.host, name_width.saturating_sub(port.width()).max(1));
                    format!("{host}{port}")
                }
                None => fit(&tunnel.spec.name, name_width),
            };
            // The selected tunnel, while its column has the arrows: an arrow
            // in front of its bullet, and its name bold in green.
            let selected = i == app.selected_tunnel && app.focus == Column::Tunnels;
            let mut first = if selected {
                vec![bold(format!(" {ARROW} "), GREEN), bold("● ", color)]
            } else {
                vec![span("   ", TEXT), span("● ", color)]
            };
            first.push(span(format!("{port}  "), CYAN));
            first.push(if selected {
                bold(name, GREEN)
            } else {
                span(name, TEXT)
            });
            first.push(span(format!("  {status}"), color));
            let mut lines = vec![Line::from(first)];
            // A second row only when it says why it failed. Tunnels sit one
            // after another.
            if let Some(error) = &tunnel.last_error {
                let detail = fit(&error.text(app.text), width.saturating_sub(5));
                lines.push(Line::from(span(format!("     {detail}"), RED)));
            }
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    let mut state = ListState::default().with_selected(Some(app.selected_tunnel));
    frame.render_stateful_widget(List::new(items), inner, &mut state);
}

/// Styles laid-out hints: one colour per row for its title and keys.
fn hint_lines(lines: Vec<hints::Line>, colors: &[Color]) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .zip(colors)
        .map(|(line, &color)| {
            let mut spans = vec![span(" ", TEXT)];
            if !line.title.is_empty() {
                spans.push(bold(line.title, color));
                spans.push(span(hints::GAP, TEXT));
            }
            for (index, cell) in line.cells.into_iter().enumerate() {
                if index > 0 {
                    spans.push(span(hints::GAP, TEXT));
                }
                spans.push(bold(cell.key, color));
                spans.push(span(format!(" {}", cell.label), TEXT));
            }
            Line::from(spans)
        })
        .collect()
}

/// The keys that work right now, grouped by the panel they act on, above a
/// notice line. `compact` trades the group titles for one row of essentials.
fn footer(app: &App, frame: &mut Frame, area: Rect, compact: bool) {
    // Set apart from the panels by a blank row, with no line.
    let inner = Rect {
        y: area.y.saturating_add(1),
        height: area.height.saturating_sub(1),
        ..area
    };
    let width = inner.width as usize;
    // The same order in which `App::key` decides who gets a key.
    let dialog = app.port_prompt.is_some();
    let opening = app.direct_requested && app.active.is_some();
    // A tab that failed to open, still selected: only a few keys act on it.
    let failed = !app.direct_requested
        && app
            .active
            .is_some_and(|i| app.sessions.get(i).is_some_and(|s| s.process.is_none()));
    let picking = app.picker.is_some();
    let retrying = app
        .picker
        .as_ref()
        .is_some_and(|picker| !picker.new_allowed);
    // A tab chosen with the arrows is named instead of the idle keys, the
    // arrows among them, which now move the choice.
    let idle = !dialog && !picking && !app.prefix && !opening && !failed;
    let (t, k) = (&app.text.ui, &app.text.keys);
    let (variants, colors): (Vec<Vec<Row>>, Vec<Color>) = if retrying {
        (
            vec![
                vec![Row {
                    title: t.shells_title,
                    hints: vec![("Enter", k.retry), ("Esc", k.cancel)],
                }],
                vec![Row {
                    title: "",
                    hints: vec![("Enter", k.retry), ("Esc", k.cancel)],
                }],
            ],
            vec![CYAN],
        )
    } else if picking {
        (
            vec![
                vec![Row {
                    title: t.shells_title,
                    hints: vec![
                        ("↑↓", k.select),
                        ("Enter", k.open),
                        ("n", k.new_session),
                        ("Esc", k.cancel),
                    ],
                }],
                vec![Row {
                    title: "",
                    hints: vec![("Enter", k.open), ("Esc", k.cancel)],
                }],
            ],
            vec![CYAN],
        )
    } else if dialog {
        (
            vec![vec![Row {
                title: t.mirror_port_title,
                hints: vec![
                    ("Enter", enter_label(app.port_prompt.as_ref(), app.text)),
                    ("Esc", k.cancel),
                ],
            }]],
            vec![GREEN],
        )
    } else if app.prefix {
        (
            vec![vec![
                Row {
                    title: t.prefix_title,
                    hints: vec![
                        ("d", k.dashboard),
                        ("n", k.new_session),
                        ("t", k.mirror_port),
                        ("r", k.reconnect),
                    ],
                },
                Row {
                    title: "",
                    hints: vec![("← →", k.choose_tab), ("0–99", k.open_tab), ("q", k.quit)],
                },
            ]],
            vec![AMBER, AMBER],
        )
    } else if failed {
        (
            vec![vec![
                Row {
                    title: t.failed_tab_title,
                    hints: vec![("Esc", k.dashboard), ("q", k.quit)],
                },
                Row {
                    title: "Ctrl+B",
                    hints: vec![("r", k.reconnect), ("x", k.remove)],
                },
            ]],
            vec![RED, RED],
        )
    } else if opening {
        (
            vec![vec![Row {
                title: t.opening_title,
                hints: vec![("Esc", k.cancel), ("q", k.quit)],
            }]],
            vec![PURPLE],
        )
    } else if compact && idle {
        (
            vec![vec![
                Row {
                    title: "",
                    hints: vec![
                        ("←→", k.columns),
                        ("↑↓", k.select),
                        ("q", k.quit),
                        ("Enter", k.open),
                    ],
                },
                Row {
                    title: "",
                    hints: vec![
                        ("t", k.tunnel),
                        (k.space, k.on_off),
                        ("x", k.remove),
                        ("Tab", k.tabs),
                        ("l", app.text.lang.code()),
                    ],
                },
            ]],
            vec![CYAN, GREEN],
        )
    } else {
        // The idle full layout: each section shows its own keys by its title.
        (vec![], vec![])
    };
    // The compact rows are unrelated lists, so they are not aligned as a table.
    let laid_out = if variants.is_empty() {
        vec![]
    } else if compact && idle {
        hints::flow(&variants, width)
    } else {
        hints::grid(&variants, width)
    };
    let mut lines = hint_lines(laid_out, &colors);
    // The notice always sits on the last row, below the keys.
    lines.resize((inner.height as usize).saturating_sub(1), Line::from(""));
    // A tab that failed says why, in every layout, unless a notice already
    // does.
    let reason = app
        .active
        .filter(|_| failed)
        .and_then(|i| app.sessions.get(i))
        .map(|s| safe_text(&s.status.text(app.text)));
    let notice = if app.prefix && !dialog {
        t.prefix_notice
    } else if !app.message.is_empty() {
        &app.message
    } else if let Some(reason) = &reason {
        reason
    } else {
        t.idle_notice
    };
    // Keys that belong to no panel start the idle row, and a notice, when
    // there is one, follows them.
    let global = if idle && !compact {
        vec![
            bold("←→", MUTED),
            span(format!(" {}{}", k.columns, hints::GAP), TEXT),
            bold("b", MUTED),
            span(format!(" {}{}", k.backup, hints::GAP), TEXT),
            bold("l", MUTED),
            span(
                format!(" {}: {}{}", k.language, app.text.lang.code(), hints::GAP),
                TEXT,
            ),
            bold("q", MUTED),
            span(format!(" {}", k.quit), TEXT),
        ]
    } else {
        vec![]
    };
    if !global.is_empty() {
        let mut last = vec![span(" ", TEXT)];
        last.extend(global);
        let used: usize = last.iter().map(|s| s.content.width()).sum();
        if !app.message.is_empty() {
            let room = width.saturating_sub(used + hints::GAP.width() + 1);
            last.push(span(
                format!("{}{}", hints::GAP, fit(&app.message, room)),
                MUTED,
            ));
        }
        lines.push(Line::from(last));
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }
    let reserved = 0;
    let notice = fit(notice, width.saturating_sub(reserved + 3));
    let padding = width.saturating_sub(1 + notice.width() + reserved);
    let mut last = vec![span(format!(" {notice}{}", " ".repeat(padding)), MUTED)];
    last.extend(global);
    lines.push(Line::from(last));
    frame.render_widget(Paragraph::new(lines), inner);
}

fn compact_workspace(app: &App, frame: &mut Frame, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(4),
    ])
    .split(area);
    header(app, frame, rows[0]);
    let t = &app.text.ui;
    let block = panel(t.compact_title.into(), CYAN);
    let inner = block.inner(rows[1]);
    frame.render_widget(block, rows[1]);
    let host = app
        .hosts
        .get(app.selected_host)
        .map(String::as_str)
        .unwrap_or(t.no_hosts);
    // The line of the focused column has the arrow.
    let mark = |column: Column| {
        if app.focus == column {
            format!("{ARROW} ")
        } else {
            "  ".to_string()
        }
    };
    let mut lines = vec![Line::from(bold(
        format!(
            "{}Host: {}",
            mark(Column::Servers),
            fit(host, inner.width.saturating_sub(8) as usize)
        ),
        CYAN,
    ))];
    if let Some(tunnel) = app.tunnels.get(app.selected_tunnel) {
        // A mirror is told apart by its local port too.
        let name = match &tunnel.mirror {
            Some(m) => format!("{} {}", m.local(), tunnel.spec.name),
            None => tunnel.spec.name.clone(),
        };
        lines.push(Line::from(span(
            format!(
                "{}{}: {}",
                mark(Column::Tunnels),
                t.tunnel_label,
                fit(
                    &name,
                    (inner.width as usize).saturating_sub(t.tunnel_label.width() + 4)
                )
            ),
            GREEN,
        )));
    }
    lines.push(Line::from(span(
        format!(" {}", (t.counts)(app.tunnels.len(), app.sessions.len())),
        PURPLE,
    )));
    lines.push(Line::from(span(format!(" {}", t.enlarge), MUTED)));
    frame.render_widget(Paragraph::new(lines), inner);
    footer(app, frame, rows[2], true);
}

/// What Enter does in the mirror question: go on to the local port, or
/// create the mirror.
fn enter_label(prompt: Option<&PortPrompt>, text: &Text) -> &'static str {
    match prompt.and_then(|p| p.remote) {
        Some(_) => text.ui.open_and_save,
        None => text.ui.port_continue,
    }
}

/// How many of the last characters of `name` tell it apart from every other
/// name in `all`: eight at least, all of it if nothing shorter does.
fn distinct_tail(name: &str, all: &[&str]) -> usize {
    let chars: Vec<char> = name.chars().collect();
    (8..chars.len())
        .find(|&len| {
            let tail: String = chars[chars.len() - len..].iter().collect();
            !all.iter()
                .any(|other| *other != name && other.ends_with(&tail))
        })
        .unwrap_or(chars.len())
}

/// What of `name` fits in `room` columns and still tells it apart from the
/// other names in `all`: its end when the end differs, or else from where
/// it first parts from any of them, as far as room allows.
fn distinct_part(name: &str, all: &[&str], room: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    let room = room.max(3);
    if chars.len() <= room {
        return name.to_string();
    }
    if distinct_tail(name, all) < room {
        let end: String = chars[chars.len() - (room - 1)..].iter().collect();
        return format!("…{end}");
    }
    // The earliest place where it differs from one of the others: from
    // there on it differs from each whose difference falls in the window.
    let parts = all
        .iter()
        .filter(|other| **other != name)
        .map(|other| {
            other
                .chars()
                .zip(&chars)
                .take_while(|(a, b)| a == *b)
                .count()
        })
        .min()
        .unwrap_or(0)
        .min(chars.len() - 1);
    let mut part = String::new();
    if parts > 0 {
        part.push('…');
    }
    let take = room.saturating_sub(part.chars().count() + 1);
    part.extend(&chars[parts..(parts + take).min(chars.len())]);
    if parts + take < chars.len() {
        part.push('…');
    }
    part
}

/// One shell in the list: how long ago it started, a bullet that is green
/// while someone is on it, the title it had as a tab here or `unnamed`,
/// then its name in grey, which tells apart two that started together. On
/// a narrow screen the part of the name that differs from the others'
/// stays, in half the row at most, and the title is cut first.
fn shell_row(
    shell: &crate::remote::bootstrap::Shell,
    (age_width, title_width): (usize, usize),
    all: &[&str],
    text: &Text,
    width: usize,
) -> Vec<Span<'static>> {
    let t = &text.ui;
    // What the name may take when cut, and the least the title keeps.
    let code_room = (width / 2).max(10);
    const TITLE_MIN: usize = 6;
    // On a narrow screen the age gives way first: the title and the part of
    // the name that tells the shells apart stay.
    let age = if age_width + 3 + TITLE_MIN + 2 + code_room <= width {
        let age = shell_age(shell, text);
        format!("{age}{}", " ".repeat(age_width.saturating_sub(age.width())))
    } else {
        String::new()
    };
    // The bullet is green while someone is attached to it.
    let dot = if shell.clients > 0 { GREEN } else { MUTED };
    let (title, title_color) = match &shell.title {
        Some(title) => (safe_text(title), TEXT),
        None => (t.shells_unnamed.to_string(), MUTED),
    };
    let name = safe_text(&shell.name);
    let head = age.width() + 3;
    let dot_text = if age.is_empty() { "● " } else { " ● " };
    let head = head - usize::from(age.is_empty());
    let left = width.saturating_sub(head);
    // The name whole when it fits beside the title; else the part of it
    // that tells it from the others.
    let code = if title.width() + 2 + name.width() <= left {
        name
    } else {
        let room = code_room.min(left.saturating_sub(2 + TITLE_MIN));
        distinct_part(&name, all, room)
    };
    let room = left.saturating_sub(code.width() + 2);
    // The names line up in a column after the titles.
    let title = fit(&title, room);
    let title = format!(
        "{title}{}",
        " ".repeat(title_width.min(room).saturating_sub(title.width()))
    );
    vec![
        span(age, TEXT),
        span(dot_text, dot),
        span(title, title_color),
        span(format!("  {code}"), MUTED),
    ]
}

/// How long ago `shell` started, short.
fn shell_age(shell: &crate::remote::bootstrap::Shell, text: &Text) -> String {
    (text.ui.shells_age)(opened_minutes(&shell.name, std::time::SystemTime::now()))
}

/// The frames of the spinner of a wait, one every [`SPIN_EVERY`].
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPIN_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// The spinner's frame `elapsed` after a wait began.
fn spinner(elapsed: std::time::Duration) -> &'static str {
    let turns = elapsed.as_millis() / SPIN_EVERY.as_millis();
    SPINNER[usize::try_from(turns % SPINNER.len() as u128).unwrap_or(0)]
}

/// The box shown at once while a server is asked for its shells, so that
/// the wait does not look stuck; it says so when the server is being sent
/// this version first, which takes longest.
fn lookup_modal(lookup: &super::Lookup, text: &Text, frame: &mut Frame) {
    let (t, k) = (&text.ui, &text.keys);
    let screen = frame.area();
    let width = screen.width.saturating_sub(4).min(64);
    let inner_width = usize::from(width.saturating_sub(2));
    let room = inner_width.saturating_sub(6);
    let doing = if lookup.updating {
        (t.shells_updating)(&lookup.host)
    } else {
        (t.shells_looking)(&lookup.host)
    };
    let note: Vec<String> = if lookup.updating {
        wrap(t.shells_updating_note, inner_width.saturating_sub(4))
            .into_iter()
            .take(2)
            .collect()
    } else {
        vec![]
    };
    // Borders, a blank row above and below the text, the keys.
    let wanted = 6 + note.len() as u16;
    let height = wanted.min(screen.height);
    if height < 3 || width < 10 {
        return;
    }
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = panel(t.shells_title.to_string(), CYAN).border_style(Style::default().fg(CYAN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let status = Line::from(vec![
        bold(format!("  {} ", spinner(lookup.started.elapsed())), CYAN),
        span(fit(&doing, room), TEXT),
    ]);
    let note: Vec<Line> = note
        .into_iter()
        .map(|line| Line::from(span(format!("    {line}"), MUTED)))
        .collect();
    let keys = Line::from(hint("Esc", k.cancel, MUTED));
    // On a short screen the status goes first, then the key, then the
    // note, and the blank rows only when all of those fit.
    let mut left = usize::from(inner.height);
    let mut fits = |rows: usize| {
        let fits = rows <= left;
        if fits {
            left -= rows;
        }
        fits
    };
    let (status_on, keys_on) = (fits(1), fits(1));
    let note_on = fits(note.len());
    let (top, gap) = (fits(1), fits(1));
    let mut lines = Vec::new();
    if top {
        lines.push(Line::from(""));
    }
    if status_on {
        lines.push(status);
    }
    if note_on {
        lines.extend(note);
    }
    if gap {
        lines.push(Line::from(""));
    }
    if keys_on {
        lines.push(keys);
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Why this client stopped on a server newer than itself, and how to update
/// it: over everything, until Enter.
fn outdated_modal(found: &crate::remote::bootstrap::Outdated, text: &Text, frame: &mut Frame) {
    let t = &text.term;
    let screen = frame.area();
    let width = screen.width.saturating_sub(4).min(68);
    let inner = usize::from(width.saturating_sub(2));
    if width < 10 || screen.height < 3 {
        return;
    }
    let said = (t.outdated_text)(
        &safe_text(&found.host),
        &found.theirs,
        env!("CARGO_PKG_VERSION"),
    );
    let said: Vec<Line> = wrap(&said, inner.saturating_sub(4))
        .into_iter()
        .map(|line| Line::from(span(format!("  {line}"), TEXT)))
        .collect();
    // Broken between its words on a narrow screen, and a word too long for
    // a row goes on in the next: it is copied, so it is never cut.
    let room = inner.saturating_sub(4).max(1);
    let command: Vec<Line> = crate::remote::bootstrap::INSTALL_COMMAND
        .split(' ')
        .flat_map(|word| {
            let chars: Vec<char> = word.chars().collect();
            chars
                .chunks(room)
                .map(|piece| piece.iter().collect::<String>())
                .collect::<Vec<_>>()
        })
        .fold(Vec::<String>::new(), |mut rows, word| {
            match rows.last_mut() {
                Some(row) if row.width() + 1 + word.width() <= room => {
                    row.push(' ');
                    row.push_str(&word);
                }
                _ => rows.push(word),
            }
            rows
        })
        .into_iter()
        .map(|line| Line::from(bold(format!("  {line}"), CYAN)))
        .collect();
    let keys = Line::from(span(format!("  {}", t.outdated_hint), MUTED));
    // On a short screen the command and the key go first, then as much of
    // the text as fits, and the blank rows only when all of it does.
    let mut left = usize::from(screen.height.saturating_sub(3)).saturating_sub(command.len());
    let text_rows = said.len().min(left);
    left -= text_rows;
    let blanks = left.min(3);
    let mut lines = Vec::new();
    if blanks == 3 {
        lines.push(Line::from(""));
    }
    lines.extend(said.into_iter().take(text_rows));
    if blanks >= 1 {
        lines.push(Line::from(""));
    }
    lines.extend(command);
    if blanks >= 2 {
        lines.push(Line::from(""));
    }
    lines.push(keys);
    let height = (lines.len() as u16 + 2).min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = panel(t.outdated_title.to_string(), AMBER).border_style(Style::default().fg(AMBER));
    let body = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), body);
}

/// The shells open on a server, to join one or open a new one.
fn picker_modal(picker: &Picker, text: &Text, frame: &mut Frame) {
    let (t, k) = (&text.ui, &text.keys);
    let screen = frame.area();
    let width = screen.width.saturating_sub(4).min(76);
    let inner_width = (screen.width.saturating_sub(4).min(76)).saturating_sub(2) as usize;
    // What the list says above its rows: why the server could not be
    // asked, or what joining means.
    let notes: Vec<Line> = match &picker.error {
        Some(error) => {
            let width = inner_width.saturating_sub(4);
            let said = wrap(t.shells_failed, width).into_iter().take(2);
            let why = wrap(&safe_text(error), width).into_iter().take(3);
            said.map(|line| Line::from(span(format!("  {line}"), TEXT)))
                .chain(why.map(|line| Line::from(span(format!("  {line}"), RED))))
                .collect()
        }
        None => vec![Line::from(span(
            format!("  {}", fit(t.shells_note, inner_width.saturating_sub(3))),
            MUTED,
        ))],
    };
    // Borders, blank rows, the host, the notes, the keys and the rows:
    // with no row at all, no blank row before the keys either.
    let listed = picker.shells.len() + usize::from(picker.new_allowed);
    let wanted = notes.len() as u16 + if listed > 0 { 7 + listed as u16 } else { 6 };
    let height = wanted.min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = panel(t.shells_title.to_string(), CYAN).border_style(Style::default().fg(CYAN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let row_width = (inner.width as usize).saturating_sub(4);
    let names: Vec<&str> = picker.shells.iter().map(|s| s.name.as_str()).collect();
    // The ages line up in a column.
    let age_width = picker
        .shells
        .iter()
        .map(|shell| shell_age(shell, text).width())
        .max()
        .unwrap_or(0);
    let title_width = picker
        .shells
        .iter()
        .map(|shell| match &shell.title {
            Some(title) => safe_text(title).width(),
            None => t.shells_unnamed.width(),
        })
        .max()
        .unwrap_or(0);
    let mut rows: Vec<Line> = Vec::with_capacity(picker.shells.len() + 1);
    // Row 0, a new session, only where a tab could open.
    for i in usize::from(!picker.new_allowed)..=picker.shells.len() {
        let marker = if i == picker.selected {
            bold(" ▸ ", CYAN)
        } else {
            span("   ", TEXT)
        };
        let mut line = vec![marker];
        match i.checked_sub(1).and_then(|i| picker.shells.get(i)) {
            None => line.push(bold(fit(t.shells_new, row_width), TEXT)),
            Some(shell) => line.extend(shell_row(
                shell,
                (age_width, title_width),
                &names,
                text,
                row_width,
            )),
        }
        rows.push(Line::from(line));
    }
    // The rows that fit, around the selected one; the rest of the box is
    // the keys, the host, the notes and blank rows, as room allows, in that
    // order, with a failure's reason before the host.
    let spare = (inner.height as usize).saturating_sub(rows.len());
    let mut left = spare;
    let mut fits = |need: usize| {
        let fits = left >= need;
        if fits {
            left -= need;
        }
        fits
    };
    let keys = fits(2);
    let (notes_on, gap, host) = if picker.error.is_some() {
        let notes_on = fits(notes.len());
        let gap = listed > 0 && fits(1);
        (notes_on, gap, fits(1))
    } else {
        let gap = fits(1);
        let host = fits(1);
        (fits(notes.len()), gap, host)
    };
    let top = fits(1);
    let mut lines = Vec::new();
    if top {
        lines.push(Line::from(""));
    }
    if host {
        lines.push(Line::from(vec![
            span("  Host  ", MUTED),
            bold(
                fit(&picker.host, inner.width.saturating_sub(10) as usize),
                TEXT,
            ),
        ]));
    }
    if notes_on {
        lines.extend(notes);
    }
    if gap {
        lines.push(Line::from(""));
    }
    let room = (inner.height as usize).saturating_sub(lines.len() + usize::from(keys) * 2);
    let room = room.max(1);
    let first = picker
        .selected
        .saturating_sub(room - 1)
        .min(rows.len().saturating_sub(room));
    lines.extend(rows.into_iter().skip(first).take(room));
    if keys {
        lines.push(Line::from(""));
        lines.push(Line::from(if picker.new_allowed {
            [
                hint("Enter", k.open, CYAN),
                hint("n", k.new_session, MUTED),
                hint("Esc", k.cancel, MUTED),
            ]
            .concat()
        } else {
            [hint("Enter", k.retry, CYAN), hint("Esc", k.cancel, MUTED)].concat()
        }));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn modal(prompt: &PortPrompt, text: &Text, frame: &mut Frame) {
    let (t, k) = (&text.ui, &text.keys);
    let screen = frame.area();
    let width = screen.width.saturating_sub(4).min(70);
    let height = screen.height.min(12);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = panel(
        format!(
            "{} · {}",
            t.mirror_port_title,
            fit(
                &prompt.host,
                (width as usize).saturating_sub(t.mirror_port_title.width() + 10)
            )
        ),
        GREEN,
    )
    .border_style(Style::default().fg(GREEN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let port = if prompt.input.is_empty() {
        t.port_example
    } else {
        &prompt.input
    };
    // Both labels are as wide, so that the ports line up.
    let label_width = t.port_on_server.width().max(t.port_local.width());
    let label = |text: &str, color| {
        let pad = label_width.saturating_sub(text.width());
        span(format!("  {text}{} ", " ".repeat(pad)), color)
    };
    let editing = bold(format!(" {port} ▏ "), CYAN);
    let (server, local, rule) = match prompt.remote {
        None => (
            Line::from(vec![label(t.port_on_server, TEXT), editing]),
            Line::from(""),
            t.port_rule,
        ),
        Some(remote) => (
            Line::from(vec![
                label(t.port_on_server, MUTED),
                span(format!(" {remote}"), MUTED),
            ]),
            Line::from(vec![label(t.port_local, TEXT), editing]),
            t.port_local_rule,
        ),
    };
    let lines = vec![
        Line::from(""),
        Line::from(vec![
            span("  Host  ", MUTED),
            bold(
                fit(&prompt.host, inner.width.saturating_sub(10) as usize),
                TEXT,
            ),
        ]),
        Line::from(""),
        server,
        local,
        Line::from(span(format!("  {rule}"), MUTED)),
        Line::from(span(format!("  {}", t.port_saved), MUTED)),
        Line::from(span(
            format!(
                "  {}",
                fit(&prompt.error, inner.width.saturating_sub(2) as usize)
            ),
            RED,
        )),
        Line::from(
            [
                hint("Enter", enter_label(Some(prompt), text), GREEN),
                hint("Esc", k.cancel, MUTED),
            ]
            .concat(),
        ),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        i18n::Lang,
        state::{SavedSession, SavedTunnel, Store},
        tunnel::ManagedTunnel,
    };
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(app, frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn footer_shows_the_keys_that_work_at_every_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into(), "prod".into()],
            tunnels: vec![ManagedTunnel::mirror(SavedTunnel {
                host: "dev".into(),
                remote_port: 5432,
                local_port: Some(5432),
                first_local_port: None,
                enabled: true,
            })],
            sessions: vec![Session::new(SavedSession {
                host: "dev".into(),
                name: "assh-1".into(),
                title: None,
            })],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            direct_requested: false,
            message: "NOTICE".into(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir.path()),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            outdated: None,
        };
        // Full layout: each section's keys by its title, in every
        // language and at every width; the footer keeps the notice and the
        // keys that belong to no section.
        for lang in Lang::ALL {
            app.text = lang.text();
            let k = &app.text.keys;
            for (width, height) in [(60, 20), (80, 24), (120, 40), (200, 50)] {
                let rows = screen(&mut app, width, height);
                let body = rows[..usize::from(height) - 2].join("\n");
                for key in [
                    "↑↓".to_string(),
                    format!("Enter {}", k.open_ssh),
                    format!("t {}", k.mirror_port),
                    format!("h {}", k.reload),
                    format!("{} {}", k.space, k.on_pause),
                    format!("x {}", k.remove),
                    format!("Enter/0–99 {}", k.open),
                    format!("Tab {}", k.next),
                    format!("r {}", k.reconnect),
                ] {
                    assert!(
                        body.contains(&key),
                        "{lang:?} {width}x{height}: {key:?} in\n{body}"
                    );
                }
                // Each column says ↑↓ moves in it.
                assert_eq!(body.matches("↑↓").count(), 3, "{body}");
                // The last row: the keys of no column first, the notice after.
                let footer = rows[usize::from(height) - 1].as_str();
                assert!(
                    footer.starts_with(&format!(" ←→ {}", k.columns)),
                    "{footer}"
                );
                let at = |key: &str| {
                    footer
                        .find(key)
                        .unwrap_or_else(|| panic!("{key}: {footer}"))
                };
                assert!(at(" b ") < at(" l ") && at(" l ") < at(" q ") && at(" q ") < at("NOTICE"));
                // Set apart by a blank row, with no line.
                assert_eq!(rows[usize::from(height) - 2].trim(), "");
            }
        }
        app.text = Lang::En.text();
        // Compact layout, entered when the screen is narrow or short.
        for (width, height, keys) in [
            (
                59,
                30,
                &["↑↓", "Enter", " q ", " t ", "Tab", "←→", " x "][..],
            ),
            (
                80,
                19,
                &["↑↓", "Enter", " q ", " t ", "Tab", "←→", " x "][..],
            ),
            (40, 14, &["←→", "↑↓", " q ", " t "][..]),
        ] {
            let rows = screen(&mut app, width, height);
            let footer = rows[usize::from(height) - 3..].join("\n");
            for key in keys {
                assert!(
                    footer.contains(key),
                    "{width}x{height}: {key:?} in\n{footer}"
                );
            }
            assert!(rows[usize::from(height) - 1].contains("NOTICE"));
        }
        // While a session is opening only cancelling and quitting work.
        app.active = Some(0);
        app.direct_requested = true;
        let rows = screen(&mut app, 80, 24);
        let footer = rows[20..].join("\n");
        assert!(footer.contains("Esc") && footer.contains(" q "), "{footer}");
        assert!(
            !footer.contains("↑↓") && !footer.contains("Enter"),
            "{footer}"
        );
    }

    #[test]
    fn the_update_box_fits_every_size_and_takes_every_key_until_enter() {
        use crate::remote::bootstrap::{INSTALL_COMMAND, Outdated};
        use crossterm::event::{KeyCode, KeyEvent};
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.active = None;
        app.outdated = Some(Outdated {
            host: "vm-outdated".into(),
            theirs: "9.0.0".into(),
        });
        for lang in Lang::ALL {
            app.text = lang.text();
            let title = app.text.term.outdated_title;
            for (width, height) in [(120, 40), (80, 24), (59, 19), (40, 14), (30, 16)] {
                let all = screen(&mut app, width, height).join("\n");
                assert!(all.contains(title), "{lang:?} {width}x{height}\n{all}");
                assert!(all.contains(app.text.term.outdated_hint), "{all}");
                // Whole, or broken between its words on a narrow screen.
                if width >= 60 {
                    assert!(all.contains(INSTALL_COMMAND), "{all}");
                }
                // Every character of it, in order, across its rows: inside
                // the box, which is centred and at most 68 columns wide.
                let boxed = usize::from(width.saturating_sub(4).min(68));
                let left = (usize::from(width) - boxed) / 2;
                let shown: String = all
                    .lines()
                    .map(|row| {
                        let inside: String = row.chars().skip(left + 1).take(boxed - 2).collect();
                        inside.replace(' ', "")
                    })
                    .collect();
                assert!(
                    shown.contains(&INSTALL_COMMAND.replace(' ', "")),
                    "{width}x{height}\n{all}"
                );
                for said in ["vm-outdated", "9.0.0", env!("CARGO_PKG_VERSION")] {
                    assert!(all.contains(said), "{said} in\n{all}");
                }
            }
        }
        // Nothing reaches the dashboard behind it, q does not quit, and
        // Enter closes it.
        let selected = app.selected_host;
        for code in [KeyCode::Char('q'), KeyCode::Down, KeyCode::Char('n')] {
            assert!(app.key(KeyEvent::from(code)).unwrap());
            assert!(app.outdated.is_some());
        }
        assert_eq!(app.selected_host, selected);
        assert!(app.key(KeyEvent::from(KeyCode::Enter)).unwrap());
        assert!(app.outdated.is_none());
    }

    #[test]
    fn port_dialog_footer_lists_only_the_keys_the_dialog_takes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            outdated: None,
            config: Config::default(),
            hosts: vec!["dev".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            direct_requested: false,
            message: String::new(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir.path()),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: Some(PortPrompt {
                host: "dev".into(),
                input: String::new(),
                error: String::new(),
                remote: None,
                prefilled: false,
            }),
        };
        for lang in Lang::ALL {
            app.text = lang.text();
            for (width, height) in [(80, 24), (120, 40), (50, 16)] {
                let rows = screen(&mut app, width, height);
                let footer = rows[usize::from(height) - 4..].join("\n");
                // On a small screen the dialog covers the footer and shows
                // its keys itself.
                let all = rows.join("\n");
                assert!(all.contains("Enter") && all.contains("Esc"), "{all}");
                // Keys the dialog swallows are not offered.
                for key in ["↑↓", "←→", " l ", " q ", "Tab", " h "] {
                    assert!(!footer.contains(key), "{key:?} in\n{footer}");
                }
            }
        }
    }

    #[test]
    fn the_open_shells_list_fits_every_size_and_tells_shells_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.active = None;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Two started in the same minute, and one with a long name.
        let shells: Vec<crate::remote::bootstrap::Shell> = [
            (format!("assh-{}", now - 1_000_000_000), 1),
            (format!("assh-{}", now - 2_000_000_000), 0),
            (format!("shared-{}-work", "x".repeat(60)), 2),
        ]
        .into_iter()
        .map(|(name, clients)| {
            serde_json::from_value(serde_json::json!({ "name": name, "clients": clients })).unwrap()
        })
        .collect();
        let mut shells = shells;
        shells[0].title = Some("deploy".into());
        // The ends that differ: the seconds of the first two.
        let tails: Vec<String> = shells
            .iter()
            .zip([10, 10, 8])
            .map(|(s, keep)| s.name[s.name.len() - keep..].to_string())
            .collect();
        assert_ne!(tails[0], tails[1]);
        // Long names that differ only at the start, only at the end, or
        // one at the first character and two at the second: each row still
        // shows what tells it apart.
        let long = |head: &str, tail: &str| format!("{head}{}{tail}", "x".repeat(97));
        let short = |head: &str| format!("{head}{}", "x".repeat(40));
        for pair in [
            vec![long("a-", "1"), long("b-", "1")],
            vec![long("s-", "1"), long("s-", "2")],
            vec![short("a1"), short("b1"), short("b2")],
        ] {
            let names: Vec<&str> = pair.iter().map(String::as_str).collect();
            for width in [12, 30, 33, 60] {
                let parts: Vec<String> = names
                    .iter()
                    .map(|n| distinct_part(n, &names, width))
                    .collect();
                let unique: std::collections::HashSet<&String> = parts.iter().collect();
                assert_eq!(unique.len(), parts.len(), "{width}: {parts:?}");
                assert!(
                    parts.iter().all(|p| p.chars().count() <= width),
                    "{parts:?}"
                );
            }
            app.picker = Some(Picker {
                host: "dev".into(),
                shells: pair
                    .iter()
                    .map(|name| {
                        serde_json::from_value(serde_json::json!({ "name": name })).unwrap()
                    })
                    .collect(),
                selected: 0,
                error: None,
                new_allowed: true,
            });
            let rows = screen(&mut app, 120, 40);
            let shown: std::collections::HashSet<&str> = rows
                .iter()
                .filter(|row| row.contains("xxxx"))
                .map(|row| row.trim())
                .collect();
            assert_eq!(shown.len(), pair.len(), "{rows:#?}");
        }
        for lang in Lang::ALL {
            app.text = lang.text();
            let (t, k) = (&app.text.ui, &app.text.keys);
            for (width, height) in [
                (120, 40),
                (80, 24),
                (60, 20),
                (50, 16),
                (40, 14),
                (35, 12),
                (30, 10),
            ] {
                for selected in [0, 3] {
                    app.picker = Some(Picker {
                        host: "dev".into(),
                        shells: shells.clone(),
                        selected,
                        error: None,
                        new_allowed: true,
                    });
                    let rows = screen(&mut app, width, height);
                    let all = rows.join("\n");
                    let at = format!("{lang:?} {width}x{height}");
                    assert!(all.contains(t.shells_title), "{at}\n{all}");
                    // The selected row is drawn, marked.
                    let marked = rows
                        .iter()
                        .find(|row| row.contains(" ▸ ") && row.contains('│'))
                        .unwrap_or_else(|| panic!("{at}\n{all}"));
                    if selected == 0 {
                        assert!(marked.contains(&fit(t.shells_new, 6)[..4]), "{at}\n{all}");
                    } else {
                        assert!(marked.contains(&tails[2]), "{at}\n{all}");
                    }
                    if height >= 14 {
                        // Every row, each with the end of its name.
                        for tail in &tails {
                            assert!(all.contains(tail.as_str()), "{at}: {tail}\n{all}");
                        }
                        assert!(all.contains("Enter") && all.contains("Esc"), "{at}\n{all}");
                    }
                    // However narrow, each row keeps some of its title.
                    if width >= 35 {
                        assert!(all.contains("depl"), "{at}\n{all}");
                        let unnamed: String = t.shells_unnamed.chars().take(4).collect();
                        assert!(all.contains(&unnamed), "{at}\n{all}");
                    }
                    if width >= 80 {
                        assert!(all.contains(&(t.shells_age)(Some(0))), "{at}\n{all}");
                        // A title known here, or none.
                        assert!(
                            all.contains("deploy") && all.contains(t.shells_unnamed),
                            "{at}\n{all}"
                        );
                        assert!(
                            !all.contains("attached") && !all.contains("conectad"),
                            "{at}"
                        );
                        assert!(all.contains(t.shells_note), "{at}\n{all}");
                        // The footer offers only the list's keys.
                        let footer = rows[usize::from(height) - 4..].join("\n");
                        assert!(footer.contains(k.new_session), "{at}\n{footer}");
                        assert!(
                            !footer.contains("←→") && !footer.contains(" l "),
                            "{footer}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn asking_a_server_shows_a_turning_box_that_says_when_it_updates() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.active = None;
        let lookup = |updating: bool, ago: u64| {
            let (_tx, result) = tokio::sync::oneshot::channel();
            super::super::Lookup {
                host: "dev".into(),
                started: std::time::Instant::now() - std::time::Duration::from_millis(ago),
                updating,
                result,
                _task: crate::terminal::async_io::Task(tokio::spawn(async {})),
            }
        };
        // The spinner moves on as time passes, and goes round.
        assert_ne!(
            spinner(std::time::Duration::from_millis(50)),
            spinner(std::time::Duration::from_millis(150))
        );
        assert_eq!(
            spinner(std::time::Duration::ZERO),
            spinner(SPIN_EVERY * SPINNER.len() as u32)
        );
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            for updating in [false, true] {
                let doing = if updating {
                    (t.shells_updating)("dev")
                } else {
                    (t.shells_looking)("dev")
                };
                let start: String = doing.chars().take(12).collect();
                for (width, height) in [(140, 42), (100, 30), (80, 24), (60, 20), (40, 14)] {
                    app.lookup = Some(lookup(updating, 250));
                    let rows = screen(&mut app, width, height);
                    let all = rows.join("\n");
                    let at = format!("{lang:?} {width}x{height} updating={updating}");
                    assert!(all.contains(&start), "{at}: no {start:?}\n{all}");
                    assert!(all.contains(t.shells_title), "{at}: no title\n{all}");
                    assert!(
                        rows.iter().any(|row| row.contains("Esc")),
                        "{at}: no Esc\n{all}"
                    );
                    assert!(SPINNER.iter().any(|s| all.contains(s)), "{at}: no spinner");
                    let note: String = t.shells_updating_note.chars().take(12).collect();
                    assert_eq!(all.contains(&note), updating, "{at}: note\n{all}");
                }
            }
        }
        // Another moment, another frame of the spinner: half a turn apart,
        // so a slow draw cannot make them meet.
        let shown = |app: &mut App, ago: u64| {
            app.lookup = Some(lookup(false, ago));
            let all = screen(app, 100, 30).join("\n");
            SPINNER.iter().find(|s| all.contains(**s)).copied()
        };
        let early = shown(&mut app, 0);
        let later = shown(&mut app, SPIN_EVERY.as_millis() as u64 * 5);
        assert!(early.is_some() && later.is_some());
        assert_ne!(early, later);
        // However short the screen, the status shows before anything else.
        for lang in Lang::ALL {
            app.text = lang.text();
            app.lookup = Some(lookup(true, 0));
            for height in 4..9 {
                let all = screen(&mut app, 60, height).join("\n");
                let start: String = (app.text.ui.shells_updating)("dev")
                    .chars()
                    .take(12)
                    .collect();
                assert!(all.contains(&start), "{lang:?} {height}: {all}");
                assert!(all.contains("Esc"), "{lang:?} {height}: {all}");
            }
        }
    }

    #[test]
    fn a_server_that_could_not_be_asked_says_why_in_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.active = None;
        let reason = "ssh: connect to host dev port 22: Connection refused";
        // Only listing failed: a new tab may still open. Preparing failed:
        // a new tab would fail too, so Enter asks again instead.
        for new_allowed in [true, false] {
            app.picker = Some(Picker {
                host: "dev".into(),
                shells: vec![],
                selected: 0,
                error: Some(reason.into()),
                new_allowed,
            });
            for lang in Lang::ALL {
                app.text = lang.text();
                let (t, k) = (&app.text.ui, &app.text.keys);
                for (width, height) in [(120, 40), (80, 24), (60, 20), (40, 14)] {
                    let rows = screen(&mut app, width, height);
                    let all = rows.join("\n");
                    let at = format!("{lang:?} {width}x{height} new={new_allowed}");
                    // The reason whole, wrapped, and the one way on.
                    for word in reason.split_whitespace() {
                        assert!(all.contains(word), "{at}: {word}\n{all}");
                    }
                    assert_eq!(all.contains(t.shells_new), new_allowed, "{at}\n{all}");
                    assert_eq!(all.contains(k.retry), !new_allowed, "{at}\n{all}");
                    if width >= 60 {
                        for word in t.shells_failed.split_whitespace() {
                            assert!(all.contains(word), "{at}: {word}\n{all}");
                        }
                    }
                }
            }
        }
    }

    fn tabs_app(dir: &std::path::Path) -> App {
        App {
            config: Config::default(),
            hosts: vec!["dev".into(), "eveo".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            direct_requested: false,
            message: String::new(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            outdated: None,
        }
    }

    fn tab(title: &str, status: SessionStatus) -> Session {
        let mut session = Session::new(SavedSession {
            host: "dev".into(),
            name: title.into(),
            title: Some(title.into()),
        });
        session.pause();
        session.status = status;
        session
    }

    #[test]
    fn visible_tabs_keep_the_selected_one_and_mark_the_hidden() {
        // Three tabs of 5 and two gaps of 3: 21 columns, no markers.
        assert_eq!(visible_tabs(&[5, 5, 5], None, 21), (0, 3));
        // One column less: the first two, and room for the right marker.
        assert_eq!(visible_tabs(&[5, 5, 5], None, 20), (0, 2));
        // The selected tab at the end pulls the window along: the last two
        // and the left marker take 15 columns, exactly.
        assert_eq!(visible_tabs(&[5, 5, 5, 5], Some(3), 15), (2, 4));
        assert_eq!(visible_tabs(&[5, 5, 5, 5], Some(3), 14), (3, 4));
        // A tab wider than the row is still shown, clipped.
        assert_eq!(visible_tabs(&[50], Some(0), 10), (0, 1));
        assert_eq!(visible_tabs(&[], None, 10), (0, 0));
        // Ten thousand tabs, the last selected: the window ends at it.
        let many = vec![5; 10_000];
        assert_eq!(visible_tabs(&many, Some(9_999), 15), (9_998, 10_000));
    }

    #[test]
    fn tabs_are_plain_text_without_separators_and_say_when_they_failed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![
            tab("api", SessionStatus::Saved),
            tab(
                "a-title-long-enough-to-be-cut",
                SessionStatus::CheckFailed("down".into()),
            ),
            tab("logs", SessionStatus::Checking),
        ];
        for lang in Lang::ALL {
            app.text = lang.text();
            let failed = format!(
                "1 {} · {}",
                fit("a-title-long-enough-to-be-cut", 20),
                app.text.ui.badge_failed
            );
            // At 32 columns the long failed title is cut further, and the
            // word still shows whole.
            app.active = Some(1);
            let rows = screen(&mut app, 32, 14);
            let word = format!(" · {}", app.text.ui.badge_failed);
            assert!(rows[0].contains(&word), "{lang:?}: {}", rows[0]);
            for (width, height) in [(120, 30), (80, 24), (59, 19)] {
                // The tabs row: above an open tab, or on a small screen.
                let compact = width < 60 || height < 20;
                for active in [None, Some(0), Some(1)] {
                    if active.is_none() && !compact {
                        continue;
                    }
                    app.active = active;
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|f| draw(&mut app, f)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let y = 0;
                    let row = (0..width)
                        .map(|x| buffer[(x, y)].symbol())
                        .collect::<String>();
                    let at = |label: &str| {
                        let found = row
                            .find(label)
                            .unwrap_or_else(|| panic!("{label} in {row}"));
                        &buffer[(row[..found].chars().count() as u16, y)]
                    };
                    // No dashboard tab, no box, no bar and no background:
                    // tabs are text three columns apart.
                    assert!(!row.contains('│') && !row.contains('╭'), "{row}");
                    assert!(!row.contains(app.text.keys.dashboard), "{row}");
                    assert!(row.contains("0 api   1 "), "{lang:?} {width}: {row}");
                    // The selected tab is bold in its colour; the others are
                    // grey unless they failed (red) or are checked (amber).
                    for (label, color, i) in [
                        ("0 api", PURPLE, 0),
                        (failed.as_str(), RED, 1),
                        ("2 logs", AMBER, 2),
                    ] {
                        let cell = at(label);
                        let selected = active == Some(i);
                        let want = if selected || color != PURPLE {
                            color
                        } else {
                            MUTED
                        };
                        assert_eq!(cell.fg, want, "{label}");
                        assert_eq!(cell.bg, Color::Reset, "{label}");
                        assert_eq!(cell.modifier.contains(Modifier::BOLD), selected, "{label}");
                    }
                }
            }
        }
    }

    #[test]
    fn tabs_that_do_not_fit_scroll_to_the_selected_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = (0..12)
            .map(|i| {
                let status = if i == 1 {
                    SessionStatus::CheckFailed("down".into())
                } else {
                    SessionStatus::Saved
                };
                tab(&format!("server-number-{i}"), status)
            })
            .collect();
        app.active = Some(11);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| draw(&mut app, f)).unwrap();
        let buffer = terminal.backend().buffer();
        let row = (0..80).map(|x| buffer[(x, 0)].symbol()).collect::<String>();
        assert!(row.contains("11 server-number-11"), "{row}");
        // The hidden tabs on the left include a failed one: the marker is red.
        let marker = row.chars().position(|c| c == '‹').unwrap();
        assert_eq!(buffer[(marker as u16, 0)].fg, RED, "{row}");
        assert!(!row.contains('›'), "{row}");
    }

    #[test]
    fn servers_sessions_and_tunnels_are_three_columns_without_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            let rows = screen(&mut app, 120, 30);
            // The three titles share a row, under the name, in this order.
            let top = rows
                .iter()
                .position(|r| r.contains(t.servers_title))
                .unwrap();
            assert_eq!(top, usize::from(NAME_ROWS), "{rows:#?}");
            let at = |title: &str| {
                rows[top]
                    .find(title)
                    .unwrap_or_else(|| panic!("{}", rows[top]))
            };
            assert!(at(t.servers_title) < at(t.sessions_title));
            assert!(at(t.sessions_title) < at(t.tunnels_title));
            assert!(rows[top].contains(&format!(" {} · 1/2", t.servers_title)));
            assert!(rows[top].contains(&format!("{} · 1/1", t.sessions_title)));
            assert!(rows[top].contains(&format!("{} · 0/0", t.tunnels_title)));
            // The titles stand alone; each column's keys start on the row
            // under its title.
            assert!(!rows[top].contains("↑↓"), "{}", rows[top]);
            assert_eq!(rows[top + 1].matches("↑↓").count(), 3, "{}", rows[top + 1]);
            // What keeps the tunnels up sits under their title.
            let note = rows[top + 1..top + 4].join("\n");
            assert!(note.contains(&t.tunnels_note[..12]), "{note}");
            // The lists start on the same row, under one blank row.
            let first = rows.iter().position(|r| r.contains("◆ dev")).unwrap();
            assert!(rows[first].contains("■ 0  api"), "{}", rows[first]);
            assert_eq!(rows[first - 1].trim(), "");
            // No boxes, no numbered titles, no lines between the columns,
            // and the old "selected" block is gone.
            let body = rows[top..28].join("\n");
            for absent in ["╭", "╰", "01 ", "│", "┴", "─ "] {
                assert!(!body.contains(absent), "{absent:?} in\n{body}");
            }
            // A blank row sets the footer apart, with no line.
            assert_eq!(rows[28].trim(), "", "{}", rows[28]);
            // Only the focused column has the arrow: the servers at first.
            assert!(body.contains(&format!(" {ARROW} ◆ dev")), "{body}");
            assert!(body.contains("   ◆ eveo"), "{body}");
            assert_eq!(body.matches(ARROW).count(), 1, "{body}");
        }
    }

    #[test]
    fn the_name_heads_the_dashboard_when_there_is_room() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        let mark = super::super::lock::small_wordmark("workspace");
        let row_text = |line: &Line| {
            line.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let first = row_text(&mark[0]);
        let second = row_text(&mark[1]);
        for lang in Lang::ALL {
            app.text = lang.text();
            for (width, height, named) in [
                (100, 24, true),
                (120, 30, true),
                (100, 23, false),
                (59, 24, false),
            ] {
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|f| draw(&mut app, f)).unwrap();
                let buffer = terminal.backend().buffer();
                let rows: Vec<String> = (0..height)
                    .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
                    .collect();
                assert_eq!(
                    rows[0].starts_with(&format!(" {first}")),
                    named,
                    "{width}x{height}"
                );
                if !named {
                    assert!(!rows.iter().any(|r| r.contains(&first)), "{width}x{height}");
                    continue;
                }
                // Two rows with a column of margin, then a blank one; the
                // columns start under it.
                assert!(rows[1].starts_with(&format!(" {second}")));
                assert_eq!(rows[2].trim(), "");
                assert!(rows[3].contains(app.text.ui.servers_title));
                // The A in blue, SSH in the terminal's own colour.
                assert_eq!(buffer[(1, 1)].fg, Color::Indexed(39));
                assert_eq!(buffer[(4, 1)].fg, Color::Indexed(39));
                assert_eq!(buffer[(6, 1)].fg, Color::Reset);
                // About a third narrower than the lock's; the word in plain
                // text after the second row, on the letters' baseline.
                assert_eq!(first.width(), 17);
                assert!(second.ends_with("  workspace"), "{second}");
                assert!(rows[1].trim_end().ends_with("█  workspace"), "{}", rows[1]);
                let word = rows[1].find("workspace").unwrap();
                let cell = &buffer[(rows[1][..word].chars().count() as u16, 1)];
                assert_eq!(cell.fg, Color::Reset);
                assert!(!cell.modifier.contains(Modifier::BOLD));
            }
            // An open tab keeps its tabs row on top instead.
            app.active = Some(0);
            let rows = screen(&mut app, 120, 30);
            assert!(!rows.iter().any(|r| r.contains(&first)));
            app.active = None;
        }
    }

    #[test]
    fn every_title_counts_the_selected_row_and_the_rows() {
        assert_eq!(position(0, 0), "0/0");
        assert_eq!(position(0, 15), "1/15");
        assert_eq!(position(14, 15), "15/15");
        // A list that shrank under the selection, or a stale index.
        assert_eq!(position(20, 15), "15/15");
        assert_eq!(position(usize::MAX, 3), "3/3");
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![
            tab("api", SessionStatus::Saved),
            tab("db", SessionStatus::Saved),
        ];
        app.tunnels = vec![ManagedTunnel::mirror(SavedTunnel {
            host: "eveo".into(),
            remote_port: 80,
            local_port: None,
            first_local_port: None,
            enabled: true,
        })];
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            for (width, height) in [(120, 30), (99, 30), (60, 20)] {
                app.selected_host = 1;
                app.selected_session = 5;
                app.selected_tunnel = 3;
                let text = screen(&mut app, width, height).join("\n");
                // HOSTS stands for SERVERS in a narrow column.
                let servers = if width < 100 && width * 30 / 100 < 24 {
                    t.hosts_title
                } else {
                    t.servers_title
                };
                for title in [
                    format!("{servers} · 2/2"),
                    format!("{} · 2/2", t.sessions_title),
                    format!("{} · 1/1", t.tunnels_title),
                ] {
                    assert!(
                        text.contains(&title),
                        "{lang:?} {width}: {title} in\n{text}"
                    );
                }
            }
            let sessions = std::mem::take(&mut app.sessions);
            let text = screen(&mut app, 120, 30).join("\n");
            assert!(
                text.contains(&format!("{} · 0/0", t.sessions_title)),
                "{text}"
            );
            app.sessions = sessions;
        }
    }

    #[test]
    fn under_a_hundred_columns_the_sessions_go_under_the_servers() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            for (width, height) in [(60, 20), (99, 30)] {
                let rows = screen(&mut app, width, height);
                let top = rows
                    .iter()
                    .position(|r| r.contains(t.tunnels_title))
                    .unwrap();
                assert!(rows[top].contains(t.tunnels_title), "{}", rows[top]);
                assert!(!rows[top].contains(t.sessions_title), "{}", rows[top]);
                let title = rows
                    .iter()
                    .position(|r| r.contains(t.sessions_title))
                    .unwrap();
                let tab = rows.iter().position(|r| r.contains("■ 0  api")).unwrap();
                let server = rows.iter().position(|r| r.contains("◆ eveo")).unwrap();
                assert!(server < title && title < tab, "{rows:#?}");
                // Left of the tunnels' column.
                let column = rows[top].find(t.tunnels_title).unwrap();
                assert!(rows[tab].find('■').unwrap() < column, "{}", rows[tab]);
            }
        }
    }

    #[test]
    fn the_sessions_column_shows_each_tab_and_its_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![
            tab("api", SessionStatus::Saved),
            tab("db", SessionStatus::CheckFailed("down".into())),
            tab("logs", SessionStatus::Checking),
        ];
        for lang in Lang::ALL {
            app.text = lang.text();
            let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
            app.focus = Column::Sessions;
            app.selected_session = 2;
            terminal.draw(|f| draw(&mut app, f)).unwrap();
            let buffer = terminal.backend().buffer();
            let row = |y: u16| {
                (0..120)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            let find = |text: &str| {
                (0..30)
                    .find_map(|y| {
                        let r = row(y);
                        r.find(text).map(|i| (r[..i].chars().count() as u16, y))
                    })
                    .unwrap_or_else(|| panic!("{text}"))
            };
            // The bullet in the tab's colour; the failed one says so in red.
            for (text, color) in [("■ 0  api", PURPLE), ("■ 1  db", RED), ("■ 2  logs", AMBER)]
            {
                let (x, y) = find(text);
                assert_eq!(buffer[(x, y)].fg, color, "{text}");
            }
            let (x, y) = find(app.text.ui.badge_failed);
            assert_eq!((buffer[(x, y)].fg, y), (RED, find("■ 1  db").1));
            // The selected one has the arrow and a bold purple title.
            let (x, y) = find(&format!("{ARROW} ■ 2  logs"));
            assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
            let (x, y) = find("logs");
            assert_eq!(buffer[(x, y)].fg, PURPLE);
            assert_eq!(row(y).matches(ARROW).count(), 1);
            app.focus = Column::Servers;
        }
    }

    #[test]
    fn a_short_sessions_column_keeps_the_selected_tab_and_counts_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = (0..30)
            .map(|i| tab(&format!("tab{i}"), SessionStatus::Saved))
            .collect();
        app.sessions[0].status = SessionStatus::CheckFailed("down".into());
        app.focus = Column::Sessions;
        app.selected_session = 29;
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| draw(&mut app, f)).unwrap();
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..24)
            .map(|y| (0..120).map(|x| buffer[(x, y)].symbol()).collect())
            .collect();
        let text = rows.join("\n");
        assert!(text.contains(&format!("{ARROW} ■ 29  tab29")), "{text}");
        // The failed first tab is out of sight: its count is red.
        let more = rows.iter().position(|r| r.contains("more")).unwrap();
        let x = rows[more].find('+').unwrap();
        assert_eq!(
            buffer[(rows[more][..x].chars().count() as u16, more as u16)].fg,
            RED
        );
        let shown = text.matches("■ ").count();
        assert!(
            rows[more].contains(&format!("+{} more", 30 - shown)),
            "{}",
            rows[more]
        );
    }

    #[test]
    fn selection_is_an_arrow_and_bold_on_the_terminals_own_background() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        for (port, error) in [(5432, false), (8080, true)] {
            let mut tunnel = ManagedTunnel::mirror(SavedTunnel {
                host: "eveo".into(),
                remote_port: port,
                local_port: Some(port),
                first_local_port: None,
                enabled: true,
            });
            tunnel.state = TunnelState::Listening(port);
            if error {
                tunnel.state = TunnelState::RetryIn(3);
                tunnel.last_error = Some(crate::tunnel::TunnelError::Raw("refused".into()));
            }
            app.tunnels.push(tunnel);
        }
        for lang in Lang::ALL {
            app.text = lang.text();
            for ((host, tunnel), focus) in [(0, 0), (1, 1)]
                .into_iter()
                .flat_map(|pair| [(pair, Column::Servers), (pair, Column::Tunnels)])
            {
                app.selected_host = host;
                app.selected_tunnel = tunnel;
                app.focus = focus;
                let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
                terminal.draw(|f| draw(&mut app, f)).unwrap();
                let buffer = terminal.backend().buffer();
                // Nothing the dashboard draws paints a background.
                for cell in &buffer.content {
                    assert_eq!(cell.bg, Color::Reset, "{lang:?}: {:?}", cell.symbol());
                }
                let rows = (0..30)
                    .map(|y| {
                        (0..120)
                            .map(|x| buffer[(x, y)].symbol())
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>();
                let find = |text: &str| {
                    let y = rows.iter().position(|r| r.contains(text)).unwrap();
                    let x = rows[y][..rows[y].find(text).unwrap()].chars().count();
                    (x as u16, y as u16)
                };
                // One arrow, in the focused column.
                assert_eq!(rows.join("").matches(ARROW).count(), 1);
                let row_of = |text: &str| rows.iter().position(|r| r.contains(text)).unwrap();
                let first = row_of("eveo:5432");
                assert_eq!(row_of("eveo:8080"), first + 1, "{}", rows.join("\n"));
                assert_eq!(row_of("refused"), first + 2);
                assert!(!rows.iter().any(|r| r.contains("127.0.0.1")));
                if focus == Column::Tunnels {
                    // The selected server, plain, without the arrow.
                    let name = ["dev", "eveo"][host];
                    let (x, y) = find(&format!("   ◆ {name}"));
                    assert!(!buffer[(x + 5, y)].modifier.contains(Modifier::BOLD));
                } else {
                    let port = ["eveo:5432", "eveo:8080"][tunnel];
                    let (x, y) = find(port);
                    assert!(!buffer[(x, y)].modifier.contains(Modifier::BOLD));
                }
                if focus == Column::Servers {
                    // The selected server: an arrow in front of the bullet, then
                    // a bold name.
                    let name = ["dev", "eveo"][host];
                    let (x, y) = find(&format!("{ARROW} ◆ {name}"));
                    assert_eq!(buffer[(x, y)].fg, CYAN);
                    assert!(buffer[(x + 4, y)].modifier.contains(Modifier::BOLD));
                    let other = ["eveo", "dev"][host];
                    let (x, y) = find(&format!("   ◆ {other}"));
                    assert!(!buffer[(x + 5, y)].modifier.contains(Modifier::BOLD));
                    continue;
                }
                // A tunnel is one row: bullet, local port in blue, name,
                // state; only a failure adds a row with its reason.
                let port = ["eveo:5432", "eveo:8080"][tunnel];
                let local = ["5432", "8080"][tunnel];
                let (x, y) = find(&format!("{ARROW} ● {local}  {port}"));
                assert_eq!(buffer[(x, y)].fg, GREEN);
                assert_eq!(buffer[(x + 2, y)].fg, [GREEN, RED][tunnel], "{port}");
                assert_eq!(buffer[(x + 4, y)].fg, CYAN);
                let name_x = x + 4 + local.len() as u16 + 2;
                assert_eq!(buffer[(name_x, y)].fg, GREEN);
                assert!(buffer[(name_x, y)].modifier.contains(Modifier::BOLD));
                let unselected = ["eveo:8080", "eveo:5432"][tunnel];
                assert!(
                    rows.iter()
                        .any(|r| r.contains(&format!("   ● {} ", &unselected[5..])))
                );
            }
        }
        app.focus = Column::Servers;
    }

    #[test]
    fn the_wheel_moves_through_the_servers_only_on_the_dashboard() {
        use crossterm::event::{Event, MouseEvent, MouseEventKind};
        let scroll = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column: 0,
                row: 0,
                modifiers: crossterm::event::KeyModifiers::NONE,
            })
        };
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.event(scroll(MouseEventKind::ScrollDown)).unwrap();
        assert_eq!(app.selected_host, 1);
        app.event(scroll(MouseEventKind::ScrollUp)).unwrap();
        assert_eq!(app.selected_host, 0);
        // With a tab selected, or a dialog or the prefix waiting, it is
        // nobody's: the selection stays where it was.
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        app.active = Some(0);
        app.event(scroll(MouseEventKind::ScrollDown)).unwrap();
        assert_eq!(app.selected_host, 0);
        app.active = None;
        app.prefix = true;
        app.event(scroll(MouseEventKind::ScrollDown)).unwrap();
        assert_eq!(app.selected_host, 0);
    }

    #[test]
    fn section_keys_show_only_while_the_dashboard_takes_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        let k = &app.text.keys;
        let keys = [
            format!("Enter {}", k.open_ssh),
            format!("x {}", k.remove),
            format!("Tab {}", k.next),
        ];
        let idle = screen(&mut app, 120, 30).join("\n");
        assert!(keys.iter().all(|key| idle.contains(key)), "{idle}");
        // With the prefix waiting, the titles stay and their keys go; the
        // footer says what the prefix takes.
        app.prefix = true;
        let rows = screen(&mut app, 120, 30);
        let body = rows[..25].join("\n");
        assert!(body.contains(app.text.ui.servers_title), "{body}");
        assert!(body.contains(app.text.ui.sessions_title), "{body}");
        assert!(!keys.iter().any(|key| body.contains(key)), "{body}");
        assert!(rows[25..].join("\n").contains(app.text.ui.prefix_title));
    }

    #[test]
    fn a_long_configured_forward_leaves_room_for_the_name_and_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        let mut forward = ManagedTunnel::new(crate::config::Tunnel {
            name: "db".into(),
            host: "eveo".into(),
            kind: crate::config::TunnelKind::Remote,
            forward: "0.0.0.0:15432:database.internal.example:5432".into(),
            enabled: true,
        });
        forward.state = TunnelState::Listening(15432);
        let mut mirror = ManagedTunnel::mirror(SavedTunnel {
            host: "eveo".into(),
            remote_port: 80,
            local_port: Some(8080),
            first_local_port: None,
            enabled: true,
        });
        mirror.state = TunnelState::Listening(8080);
        app.tunnels = vec![forward, mirror];
        crate::tunnel::sort(&mut app.tunnels);
        for lang in Lang::ALL {
            app.text = lang.text();
            let listening = app.text.ui.listening;
            let body = screen(&mut app, 60, 20).join("\n");
            // The forward keeps its kind, cut; its name and state still show,
            // and the mirror's port column stays as narrow as its own port.
            let row = body
                .lines()
                .find(|r| r.contains(" db "))
                .unwrap_or_else(|| panic!("{body}"));
            assert!(row.contains("-R ") && row.contains('…'), "{row}");
            assert!(row.contains(listening), "{lang:?}: {row}");
            assert!(body.contains("● 8080  eveo:80"), "{body}");
        }
    }

    #[test]
    fn a_narrow_column_cuts_the_server_name_never_the_remote_port() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        let mut mirror = ManagedTunnel::mirror(SavedTunnel {
            host: "production-database".into(),
            remote_port: 5432,
            local_port: Some(15432),
            first_local_port: None,
            enabled: true,
        });
        mirror.state = TunnelState::RetryIn(4);
        app.tunnels = vec![mirror];
        for lang in Lang::ALL {
            app.text = lang.text();
            let body = screen(&mut app, 60, 20).join("\n");
            let row = body.lines().find(|r| r.contains("15432")).unwrap();
            assert!(row.contains("…:5432"), "{lang:?}: {row}");
        }
    }

    #[test]
    fn typing_a_tab_number_hides_the_section_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        app.tab_number = Some(super::super::TabNumber {
            digits: "0".into(),
            tabs: vec![],
            stale: false,
            due: std::time::Instant::now() + std::time::Duration::from_secs(60),
        });
        let body = screen(&mut app, 120, 30)[..28].join("\n");
        let k = &app.text.keys;
        for key in [format!("Enter {}", k.open_ssh), format!("Tab {}", k.next)] {
            assert!(!body.contains(&key), "{key:?} in\n{body}");
        }
        assert!(body.contains(app.text.ui.servers_title), "{body}");
    }

    #[test]
    fn without_tabs_the_sessions_say_how_to_open_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        for lang in Lang::ALL {
            app.text = lang.text();
            // In the column, the whole hint, wrapped to it. (At 60x20 the
            // servers keep half of the column, and the hint may be cut.)
            for (width, height) in [(120, 30), (80, 30), (60, 30)] {
                let rows = screen(&mut app, width, height);
                let title = app.text.ui.sessions_title;
                let y = rows.iter().position(|r| r.contains(title)).unwrap();
                let x = rows[y][..rows[y].find(title).unwrap()].chars().count();
                // The column ends where the tunnels' starts, or at 30%.
                let end = if width >= 100 {
                    let tunnels = app.text.ui.tunnels_title;
                    let top = rows.iter().position(|r| r.contains(tunnels)).unwrap();
                    rows[top][..rows[top].find(tunnels).unwrap()]
                        .chars()
                        .count()
                } else {
                    usize::from(width) * 30 / 100
                };
                let column = rows[y..]
                    .iter()
                    .map(|r| r.chars().skip(x - 1).take(end - x + 1).collect::<String>())
                    .collect::<Vec<_>>()
                    .join(" ");
                let words = column.split_whitespace().collect::<Vec<_>>().join(" ");
                assert!(
                    words.contains(app.text.ui.sessions_empty),
                    "{lang:?} {width}: {words}"
                );
            }
            // On a small screen, on the top row.
            let rows = screen(&mut app, 40, 14);
            let hint: String = format!(" {}", app.text.ui.sessions_empty)
                .chars()
                .take(30)
                .collect();
            assert!(rows[0].starts_with(&hint), "{lang:?}: {}", rows[0]);
            assert_eq!(rows[1].trim(), "");
        }
    }

    #[test]
    fn switching_language_redraws_states_and_replaces_the_notice() {
        let dir = tempfile::tempdir().unwrap();
        let mut paused = ManagedTunnel::mirror(SavedTunnel {
            host: "dev".into(),
            remote_port: 6379,
            local_port: Some(6379),
            first_local_port: None,
            enabled: false,
        });
        paused.state = TunnelState::Paused;
        let mut failing = ManagedTunnel::mirror(SavedTunnel {
            host: "dev".into(),
            remote_port: 8080,
            local_port: Some(8080),
            first_local_port: None,
            enabled: true,
        });
        failing.state = TunnelState::RetryIn(4);
        failing.last_error = Some(crate::tunnel::TunnelError::Exited(
            "exit status: 255".into(),
        ));
        let mut session = Session::new(SavedSession {
            host: "dev".into(),
            name: "assh-1".into(),
            title: None,
        });
        session.pause();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into()],
            tunnels: vec![paused, failing],
            sessions: vec![session],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            direct_requested: false,
            message: "Mirror saved.".into(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir.path()),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            outdated: None,
        };
        let english = screen(&mut app, 120, 40).join("\n");
        for expected in [
            "paused",
            "reconnecting in 4s",
            "ssh exited: exit status: 255",
            "Mirror saved.",
            "language: en",
        ] {
            assert!(english.contains(expected), "{expected:?} in\n{english}");
        }
        app.set_language(Lang::PtBr);
        let portuguese = screen(&mut app, 120, 40).join("\n");
        for expected in [
            "pausado",
            "reconecta em 4s",
            "ssh terminou: exit status: 255",
            "Idioma: Português (Brasil)",
            "idioma: pt-BR",
            "SESSÕES",
        ] {
            assert!(
                portuguese.contains(expected),
                "{expected:?} in\n{portuguese}"
            );
        }
        for stale in [
            "paused",
            "reconnecting",
            "ssh exited",
            "tab saved",
            "Mirror saved",
        ] {
            assert!(!portuguese.contains(stale), "{stale:?} in\n{portuguese}");
        }
    }

    #[test]
    fn dashboard_sizes_and_visual_previews() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: [
                "dev",
                "eveo",
                "producao",
                "staging",
                "backup",
                "banco",
                "monitoramento",
                "servidor-com-nome-muito-longo",
            ]
            .map(str::to_owned)
            .to_vec(),
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir.path()),
            selected_host: 1,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: None,
            prefix: false,
            prefix_byte: 0,
            direct_requested: false,
            message: String::new(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir.path()),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            outdated: None,
        };
        for (port, enabled, state) in [
            (5432, true, TunnelState::Listening(5432)),
            (6379, false, TunnelState::Paused),
            (8080, true, TunnelState::RetryIn(4)),
        ] {
            let mut t = ManagedTunnel::mirror(SavedTunnel {
                host: "eveo".into(),
                remote_port: port,
                local_port: Some(port),
                first_local_port: None,
                enabled,
            });
            t.state = state;
            if port == 8080 {
                t.last_error = Some(crate::tunnel::TunnelError::Raw(
                    "Conexão recusada · nova tentativa automática".into(),
                ));
                t.restarts = 2;
            }
            // How often a working tunnel reconnected is not shown.
            if port == 5432 {
                t.restarts = 3;
            }
            app.tunnels.push(t);
        }
        for (i, title) in ["API · produção", "Logs de aplicação", "Deploy"]
            .iter()
            .enumerate()
        {
            let mut s = Session::new(SavedSession {
                host: "eveo".into(),
                name: format!("preview-{i}"),
                title: Some((*title).into()),
            });
            s.status = SessionStatus::Saved;
            s.stopped = true;
            app.sessions.push(s);
        }
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            for (name, width, height, modal) in [
                ("dashboard", 140, 42, false),
                ("compact", 80, 24, false),
                ("selected", 80, 24, false),
                ("prefix", 80, 24, false),
                ("small", 60, 20, false),
                ("tunnel", 100, 30, true),
                ("tunnel-local", 100, 30, true),
                ("tunnel-small", 60, 20, true),
                ("tunnel-local-small", 60, 20, true),
                ("wide", 180, 48, false),
                ("tiny", 40, 14, false),
            ] {
                app.selected_tunnel = if name == "selected" { 2 } else { 0 };
                app.prefix = name == "prefix";
                let local = name.starts_with("tunnel-local");
                app.port_prompt = modal.then(|| PortPrompt {
                    host: "eveo".into(),
                    input: if local { "6000" } else { "5432" }.into(),
                    error: String::new(),
                    remote: local.then_some(5432),
                    prefilled: local,
                });
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|f| app.draw(f)).unwrap();
                let buffer = terminal.backend().buffer();
                let text = buffer
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                for count in [
                    "3 reconnections",
                    "3 reconexões",
                    "2 reconnections",
                    "2 reconexões",
                ] {
                    assert!(!text.contains(count), "{name}: {count}");
                }
                // A dialog may cover the sessions on a small screen.
                assert!(modal || text.contains("API"), "{name}: missing tabs");
                if name == "selected" {
                    assert!(text.contains("eveo:8080"));
                    assert!(text.contains("3/3"));
                }
                if app.prefix {
                    assert!(text.contains(t.prefix_title));
                    // The dashboard drops a second prefix key, so the notice
                    // must not say that it is sent on.
                    assert!(text.contains(t.prefix_notice));
                    assert!(!text.contains("Ctrl+B"), "{name}: {text}");
                }
                if width >= 60 {
                    assert!(
                        text.contains(if app.prefix { t.prefix_title } else { "Enter" }),
                        "{name}: missing keyboard help"
                    );
                    assert!(text.contains("eveo"), "{name}: missing selected host");
                    if local {
                        assert!(text.contains(t.port_local), "{name}: {text}");
                        assert!(text.contains("6000"), "{name}: {text}");
                        assert!(text.contains(t.open_and_save), "{name}: {text}");
                    } else if modal {
                        assert!(text.contains(t.port_continue), "{name}: {text}");
                        assert!(!text.contains(t.open_and_save), "{name}: {text}");
                    }
                    assert!(
                        text.contains(
                            if modal {
                                t.port_on_server.to_string()
                            } else {
                                t.tunnels_title.to_string()
                            }
                            .as_str()
                        ),
                        "{name}: missing panel"
                    );
                }
                // English previews keep the plain name; others add their code.
                let file = if lang == Lang::En {
                    name.to_string()
                } else {
                    format!("{name}-{}", lang.code())
                };
                export(&file, buffer);
            }
        }
        app.text = Lang::En.text();
        app.tunnels.clear();
        app.sessions.clear();
        app.port_prompt = None;
        app.prefix = false;
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(text.contains("Mirror a port"));
        assert!(text.contains("No tabs yet"));
        export("empty", terminal.backend().buffer());
    }
    #[test]
    fn failed_tabs_stay_saved_and_show_why() {
        for lang in Lang::ALL {
            let text = lang.text();
            let dir = tempfile::tempdir().unwrap();
            let mut app = App {
                config: Config::default(),
                hosts: vec!["eveo".into()],
                tunnels: vec![],
                sessions: vec![],
                store: Store::open_unlocked(dir.path()),
                selected_host: 0,
                selected_tunnel: 0,
                selected_session: 0,
                focus: Column::Servers,
                active: Some(2),
                prefix: false,
                prefix_byte: 0,
                direct_requested: false,
                message: String::new(),
                text,
                unsaved_language: None,
                lock: None,
                idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
                paths: crate::ui::test_paths(dir.path()),
                backup: crate::backup::Background::default(),
                tab_number: None,
                last_used: None,
                watchers: Default::default(),
                late_enter: None,
                unreleased: Default::default(),
                carried_input: None,
                discarding: None,
                chrome: Default::default(),
                lookup: None,
                picker: None,
                look_up_shells: false,
                port_prompt: None,
                outdated: None,
            };
            for (name, failed) in [("easi", false), ("web-02-failed", true), ("eveo", false)] {
                let mut session = Session::new(SavedSession {
                    host: "eveo".into(),
                    name: name.into(),
                    title: Some(name.into()),
                });
                session.pause();
                if failed {
                    session.fail(
                        &app.config,
                        SessionStatus::CheckFailed("autenticação recusada".into()),
                    );
                }
                app.sessions.push(session);
            }
            app.save().unwrap();
            app.prune_finished_sessions().unwrap();
            // Nothing is removed, in memory or in the vault, titles included.
            assert_eq!(app.sessions.len(), 3);
            assert_eq!(app.active, Some(2));
            let saved = app.store.load().unwrap();
            assert_eq!(saved.len(), 3);
            assert_eq!(saved[1].title.as_deref(), Some("web-02-failed"));
            assert!(app.message.is_empty(), "{}", app.message);
            app.active = None;
            let mut terminal = Terminal::new(TestBackend::new(160, 30)).unwrap();
            terminal.draw(|f| app.draw(f)).unwrap();
            // The failed tab says so, in red, on its own row; the others'
            // bullets are purple.
            let buffer = terminal.backend().buffer();
            let rows: Vec<String> = (0..30)
                .map(|y| (0..160).map(|x| buffer[(x, y)].symbol()).collect())
                .collect();
            let color_of = |label: &str| {
                let y = rows
                    .iter()
                    .position(|r| r.contains(label))
                    .unwrap_or_else(|| panic!("{label}"));
                let at = rows[y].find(label).unwrap();
                buffer[(rows[y][..at].chars().count() as u16, y as u16)].fg
            };
            let failed = format!("1  web-02-failed  {}", text.ui.badge_failed);
            assert!(rows.iter().any(|r| r.contains(&failed)), "{rows:#?}");
            assert_eq!(color_of(&format!("■ {failed}")), RED);
            let y = rows.iter().position(|r| r.contains(&failed)).unwrap();
            let badge = rows[y][..rows[y].rfind(text.ui.badge_failed).unwrap()]
                .chars()
                .count();
            assert_eq!(buffer[(badge as u16, y as u16)].fg, RED);
            assert_eq!(color_of("■ 0  easi"), PURPLE);
            assert_eq!(color_of("■ 2  eveo"), PURPLE);
            if lang == Lang::En {
                export("failed-kept", terminal.backend().buffer());
            }
        }
    }
    #[test]
    fn a_tab_that_failed_to_open_stays_selected_for_retry_or_removal() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["eveo".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
            selected_session: 0,
            focus: Column::Servers,
            active: Some(1),
            prefix: false,
            prefix_byte: 0,
            direct_requested: true,
            message: String::new(),
            text: Lang::En.text(),
            unsaved_language: None,
            lock: None,
            idle: crate::terminal::idle::Idle::new(std::time::Duration::from_secs(300)),
            paths: crate::ui::test_paths(dir.path()),
            backup: crate::backup::Background::default(),
            tab_number: None,
            last_used: None,
            watchers: Default::default(),
            late_enter: None,
            unreleased: Default::default(),
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            lookup: None,
            picker: None,
            look_up_shells: false,
            port_prompt: None,
            outdated: None,
        };
        for name in ["kept", "broken"] {
            let mut session = Session::new(SavedSession {
                host: "eveo".into(),
                name: name.into(),
                title: None,
            });
            session.pause();
            app.sessions.push(session);
        }
        app.save().unwrap();
        super::super::failed_to_open(
            &mut app,
            &mut super::super::input::Decoder::default(),
            1,
            SessionStatus::CheckFailed("down".into()),
        );
        assert_eq!(app.active, Some(1));
        assert!(!app.direct_requested);
        // Its footer offers what works on it, and none of the dashboard's
        // own keys, in every language and size.
        for lang in Lang::ALL {
            app.text = lang.text();
            for (width, height) in [(80, 24), (120, 40), (50, 16)] {
                let rows = screen(&mut app, width, height);
                let footer = rows[usize::from(height) - 4..].join("\n");
                let keys = &app.text.keys;
                for key in [
                    app.text.ui.failed_tab_title,
                    "Esc",
                    "Ctrl+B",
                    &format!("r {}", keys.reconnect),
                    &format!("x {}", keys.remove),
                ] {
                    assert!(footer.contains(key), "{key} missing:\n{footer}");
                }
                for absent in ["Space", "Tab", "↑↓"] {
                    assert!(!footer.contains(absent), "{absent} offered:\n{footer}");
                }
                // And why it failed, in every layout.
                assert!(footer.contains("down"), "no reason:\n{footer}");
            }
        }
        app.text = Lang::En.text();
        let press = |app: &mut App, code, modifiers| {
            app.key(KeyEvent::new(code, modifiers)).unwrap();
        };
        // Ctrl+B, r tries it again at once, without waiting for the backoff.
        press(&mut app, KeyCode::Char('b'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
        assert!(!app.sessions[1].stopped && !app.sessions[1].failed);
        // Typing reaches nothing while it is not connected, and Esc
        // returns to the dashboard.
        super::super::failed_to_open(
            &mut app,
            &mut super::super::input::Decoder::default(),
            1,
            SessionStatus::CheckFailed("down".into()),
        );
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(app.active, Some(1));
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.active, None);
        // Ctrl+B, x removes it, and only it.
        super::super::failed_to_open(
            &mut app,
            &mut super::super::input::Decoder::default(),
            1,
            SessionStatus::CheckFailed("down".into()),
        );
        press(&mut app, KeyCode::Char('b'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
        let saved = app.store.load().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "kept");
    }
    fn export(name: &str, buffer: &ratatui::buffer::Buffer) {
        if let Ok(path) = std::env::var("ASSH_PREVIEW_DIR") {
            std::fs::create_dir_all(&path).unwrap();
            let cells = buffer.content.iter().map(|c| serde_json::json!({"text":c.symbol(), "fg":format!("{:?}", c.fg), "bg":format!("{:?}", c.bg), "bold":c.modifier.contains(Modifier::BOLD)})).collect::<Vec<_>>();
            let data = serde_json::json!({"width":buffer.area.width,"height":buffer.area.height,"cells":cells});
            std::fs::write(
                std::path::Path::new(&path).join(format!("preview-{name}.json")),
                serde_json::to_vec(&data).unwrap(),
            )
            .unwrap();
        }
    }

    #[test]
    fn ssh_chrome_with_scrolling_tables_visual_preview() {
        let (width, height) = (120, 36);
        let mut footer = crate::terminal::footer::Footer::new(width, height, Lang::En.text());
        footer.set_tabs(
            1,
            vec![
                "API · produção".into(),
                "Logs de aplicação".into(),
                "Deploy".into(),
            ],
        );
        let mut logical = crate::terminal::parser::new_parser(footer.content_rows(), width);
        let mut output = Vec::new();
        footer.reserve(logical.screen(), &mut output).unwrap();
        // Exercise wrapping and scrolling before a table like the user's example.
        for _ in 0..45 {
            footer.output("Saída longa da aplicação remota: acompanhando os serviços e preservando o terminal durante a execução. ".repeat(3).as_bytes(), &mut logical, &mut crate::terminal::stream::Stream::default(), &mut output).unwrap();
            footer
                .output(
                    b"\r\n",
                    &mut logical,
                    &mut crate::terminal::stream::Stream::default(),
                    &mut output,
                )
                .unwrap();
        }
        let top = format!("┌{}┬{}┐", "─".repeat(24), "─".repeat(78));
        let divider = format!("├{}┼{}┤", "─".repeat(24), "─".repeat(78));
        let bottom = format!("└{}┴{}┘", "─".repeat(24), "─".repeat(78));
        let mut lines = vec![
            "\x1b[1;38;5;81mValidação do workspace SSH\x1b[0m".into(),
            String::new(),
            top,
            format!("│ {:<22} │ {:<76} │", "Recurso", "Comportamento"),
            divider,
        ];
        for (label, content) in [
            (
                "Sessões persistentes",
                "Retome o mesmo processo depois de desconectar.",
            ),
            (
                "Transferência",
                "Arquivos e imagens pelo clipboard do macOS.",
            ),
            (
                "Túneis SSH",
                "Keepalive, reconexão e endereço local salvo automaticamente.",
            ),
            (
                "Abas",
                "Título sempre visível; Ctrl+B, vírgula para renomear.",
            ),
        ] {
            lines.push(format!("│ {label:<22} │ {content:<76} │"));
        }
        lines.extend([
            bottom,
            String::new(),
            "\x1b[38;5;114mdebian@eveo\x1b[0m:~/app$ ".into(),
        ]);
        let table = lines.join("\r\n");
        footer
            .output(
                table.as_bytes(),
                &mut logical,
                &mut crate::terminal::stream::Stream::default(),
                &mut output,
            )
            .unwrap();
        footer
            .draw(
                logical.screen(),
                "eveo",
                &crate::terminal::status::Notice::ok("sessão persistente"),
                false,
                &mut output,
            )
            .unwrap();
        let mut physical = crate::terminal::parser::new_parser(height, width);
        physical.process(&output);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|f| render_terminal(f, f.area(), physical.screen()))
            .unwrap();
        let text = physical.screen().contents();
        let tabs = physical.screen().rows(0, width).next().unwrap();
        assert!(tabs.contains(" 1 Logs de aplic"), "{tabs:?}");
        let selected = physical
            .screen()
            .cell(0, tabs.find('1').unwrap() as u16)
            .unwrap();
        assert!(selected.bold() && selected.fgcolor() == vt100::Color::Idx(141));
        assert!(text.contains("Logs de aplicação"));
        assert!(text.contains("Validação do workspace SSH"));
        assert!(text.contains("Ctrl+B"));
        export("ssh", terminal.backend().buffer());
    }
}
