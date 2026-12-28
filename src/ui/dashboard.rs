//! Dashboard layout. The direct SSH stream keeps its own protocol-aware chrome.
use super::{App, PortPrompt, render_terminal};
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
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph},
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
    // The terminal's own background shows through: nothing here sets one.
    frame.render_widget(Block::new().style(Style::default().fg(TEXT)), area);
    if area.width < 60 || area.height < 20 {
        compact_workspace(app, frame, area);
        if let Some(prompt) = &app.port_prompt {
            modal(prompt, app.text, frame);
        }
        return;
    }
    // With no tab open the sessions get a titled section like the others;
    // an open tab keeps the tabs row alone, so its terminal keeps its size.
    let titled = app.active.is_none();
    let title = titled.then(|| sessions_title(app, area.width as usize));
    let top = title.as_ref().map_or(0, |lines| lines.len() as u16 + 1) + 2;
    // The idle footer is the notice alone: the keys sit by their titles.
    let bottom = if footer_idle(app) { 2 } else { 5 };
    let areas = Layout::vertical([
        Constraint::Length(top),
        Constraint::Min(4),
        Constraint::Length(bottom),
    ])
    .split(area);
    let tabs = if let Some(lines) = title {
        let height = lines.len() as u16;
        frame.render_widget(Paragraph::new(lines), Rect { height, ..areas[0] });
        Rect {
            y: areas[0].y + height + 1,
            height: 2,
            ..areas[0]
        }
    } else {
        areas[0]
    };
    header(app, frame, tabs);
    if let Some(i) = app.active {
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
        let divider = dashboard(app, frame, areas[1]);
        footer(app, frame, areas[2], false);
        // The divider meets the footer's line in a joint, not a gap.
        if let Some(cell) = frame.buffer_mut().cell_mut((divider, areas[2].y)) {
            cell.set_symbol("┴");
        }
    }
    if let Some(prompt) = &app.port_prompt {
        modal(prompt, app.text, frame);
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
    app.port_prompt.is_none() && !app.prefix && !opening && !failed
}

/// Whether the sections show their keys: the dashboard takes them, and no
/// tab number is being typed, whose Enter opens that tab instead.
fn section_keys(app: &App) -> bool {
    footer_idle(app) && app.tab_number.is_none()
}

/// A section's title and, when the dashboard takes keys, its shortcuts after
/// it, wrapped onto more rows when the column is narrow: no key is dropped.
fn section_lines(
    title: String,
    color: Color,
    keys: &[(&str, &str)],
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![];
    let mut used = 1 + title.width();
    let mut spans = vec![span(" ", TEXT), bold(title, color)];
    for (key, label) in keys {
        let mut cell = key.width() + 1 + label.width();
        let gap = hints::GAP.width();
        if used + gap + cell > width && used > 1 {
            lines.push(Line::from(std::mem::take(&mut spans)));
            spans.push(span(" ", TEXT));
            used = 1;
        } else {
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
fn sessions_title(app: &App, width: usize) -> Vec<Line<'static>> {
    let (t, k) = (&app.text.ui, &app.text.keys);
    let keys: &[(&str, &str)] = if section_keys(app) {
        &[("0–99", k.open), ("Tab", k.next), ("r", k.reconnect)]
    } else {
        &[]
    };
    section_lines(
        format!("{} · {}", t.sessions_title, app.sessions.len()),
        PURPLE,
        keys,
        width.saturating_sub(1),
    )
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
            let style = if app.active == Some(i) {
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
    let (start, end) = visible_tabs(&widths, app.active, inner.width as usize);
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

/// A column with its title and keys on top and one blank row under them;
/// returns the rows below.
fn section(lines: Vec<Line<'static>>, frame: &mut Frame, area: Rect) -> Rect {
    let height = (lines.len() as u16 + 1).min(area.height);
    let rows = Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).split(area);
    frame.render_widget(Paragraph::new(lines), rows[0]);
    rows[1]
}

/// Draws the two columns; returns the divider's column.
fn dashboard(app: &App, frame: &mut Frame, area: Rect) -> u16 {
    let cols = Layout::horizontal([
        Constraint::Percentage(30),
        Constraint::Length(2),
        Constraint::Min(0),
    ])
    .split(area);
    hosts(app, frame, cols[0]);
    frame.render_widget(
        Block::new()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(BORDER)),
        cols[1],
    );
    tunnels(app, frame, cols[2]);
    cols[1].x
}

fn hosts(app: &App, frame: &mut Frame, area: Rect) {
    let t = &app.text.ui;
    let label = if area.width < 24 {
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
    let title = format!("{label} · {}", app.hosts.len());
    let lines = section_lines(title, CYAN, keys, area.width as usize);
    let inner = section(lines, frame, area);
    if app.hosts.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(" {}\n {}", t.no_alias, t.check_ssh_config))
                .style(Style::default().fg(MUTED)),
            inner,
        );
        return;
    }
    let rows = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(if inner.height >= 14 { 2 } else { 0 }),
    ])
    .split(inner);
    let width = inner.width.saturating_sub(6) as usize;
    let items = app
        .hosts
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let name = fit(h, width);
            // The selected server: an arrow in front of its bullet, and its
            // name bold in cyan.
            ListItem::new(Line::from(if i == app.selected_host {
                vec![bold(format!(" {ARROW} ◆ "), CYAN), bold(name, CYAN)]
            } else {
                vec![span("   ◆ ", CYAN), span(name, TEXT)]
            }))
        })
        .collect::<Vec<_>>();
    let mut state = ListState::default().with_selected(Some(app.selected_host));
    frame.render_stateful_widget(List::new(items), rows[0], &mut state);
    if rows[1].height > 0 {
        let host = app
            .hosts
            .get(app.selected_host)
            .map(String::as_str)
            .unwrap_or("");
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(span(format!(" ─ {} ─", t.selected), BORDER)),
                Line::from(bold(
                    format!(" {}", fit(host, inner.width.saturating_sub(2) as usize)),
                    CYAN,
                )),
            ]),
            rows[1],
        );
    }
}

fn tunnels(app: &App, frame: &mut Frame, area: Rect) {
    let t = &app.text.ui;
    let k = &app.text.keys;
    let keys: &[(&str, &str)] = if section_keys(app) {
        &[("←→", k.select), (k.space, k.on_pause), ("x", k.remove)]
    } else {
        &[]
    };
    let title = format!(
        "{} · {}/{}",
        t.tunnels_title,
        if app.tunnels.is_empty() {
            0
        } else {
            app.selected_tunnel + 1
        },
        app.tunnels.len()
    );
    let lines = section_lines(title, GREEN, keys, area.width as usize);
    let inner = section(lines, frame, area);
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
            // The selected tunnel: an arrow in front of its bullet, and its
            // name bold in green.
            let selected = i == app.selected_tunnel;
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
            // A second row only when it says something: why it failed, or
            // how often it reconnected. Tunnels sit one after another.
            let detail = if let Some(error) = &tunnel.last_error {
                Some((fit(&error.text(app.text), width.saturating_sub(5)), RED))
            } else if tunnel.restarts > 0 {
                Some(((t.reconnections)(tunnel.restarts), MUTED))
            } else {
                None
            };
            if let Some((detail, color)) = detail {
                lines.push(Line::from(span(format!("     {detail}"), color)));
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
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = inner.width as usize;
    // The same order in which `App::key` decides who gets a key.
    let dialog = app.port_prompt.is_some();
    let opening = app.direct_requested && app.active.is_some();
    // A tab that failed to open, still selected: only a few keys act on it.
    let failed = !app.direct_requested
        && app
            .active
            .is_some_and(|i| app.sessions.get(i).is_some_and(|s| s.process.is_none()));
    let idle = !dialog && !app.prefix && !opening && !failed;
    let (t, k) = (&app.text.ui, &app.text.keys);
    let (variants, colors): (Vec<Vec<Row>>, Vec<Color>) = if dialog {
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
                    hints: vec![("[ ]", k.switch_tab), ("0–99", k.open_tab), ("q", k.quit)],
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
    } else if compact {
        (
            vec![vec![
                Row {
                    title: "",
                    hints: vec![
                        ("↑↓", k.host),
                        ("Enter", "SSH"),
                        ("q", k.quit),
                        ("t", k.tunnel),
                        ("Tab", k.tabs),
                    ],
                },
                Row {
                    title: "",
                    hints: vec![
                        ("←→", k.tunnel),
                        (k.space, k.on_off),
                        ("x", k.remove),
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
    // Keys that belong to no panel stay at the right edge of the notice row.
    let global = if idle && !compact {
        vec![
            bold("b", MUTED),
            span(format!(" {}{}", k.backup, hints::GAP), TEXT),
            bold("l", MUTED),
            span(
                format!(" {}: {}{}", k.language, app.text.lang.code(), hints::GAP),
                TEXT,
            ),
            bold("q", MUTED),
            span(format!(" {} ", k.quit), TEXT),
        ]
    } else {
        vec![]
    };
    let reserved: usize = global.iter().map(|s| s.content.width()).sum();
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
    let mut lines = vec![Line::from(bold(
        format!(
            " Host: {}",
            fit(host, inner.width.saturating_sub(7) as usize)
        ),
        CYAN,
    ))];
    if let Some(tunnel) = app.tunnels.get(app.selected_tunnel) {
        lines.push(Line::from(span(
            format!(
                " {}: {}",
                t.tunnel_label,
                fit(
                    &tunnel.spec.name,
                    (inner.width as usize).saturating_sub(t.tunnel_label.width() + 3)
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            port_prompt: None,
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
                    "←→".to_string(),
                    format!("{} {}", k.space, k.on_pause),
                    format!("x {}", k.remove),
                    format!("0–99 {}", k.open),
                    format!("Tab {}", k.next),
                    format!("r {}", k.reconnect),
                ] {
                    assert!(
                        body.contains(&key),
                        "{lang:?} {width}x{height}: {key:?} in\n{body}"
                    );
                }
                let footer = rows[usize::from(height) - 1].as_str();
                for key in [" b ", " l ", " q ", "NOTICE"] {
                    assert!(footer.contains(key), "{lang:?} {width}: {footer}");
                }
                assert!(rows[usize::from(height) - 2].starts_with('─'));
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
            (40, 14, &["↑↓", "Enter", " q ", " t "][..]),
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
    fn port_dialog_footer_lists_only_the_keys_the_dialog_takes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir.path()),
            selected_host: 0,
            selected_tunnel: 0,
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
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

    fn tabs_app(dir: &std::path::Path) -> App {
        App {
            config: Config::default(),
            hosts: vec!["dev".into(), "eveo".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open_unlocked(dir),
            selected_host: 0,
            selected_tunnel: 0,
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            port_prompt: None,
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

    /// The row the tabs are drawn on: under the sessions' title and a blank
    /// row on the full dashboard, on top otherwise.
    fn tabs_y(app: &App, width: u16, height: u16) -> u16 {
        if width < 60 || height < 20 || app.active.is_some() {
            0
        } else {
            sessions_title(app, width as usize).len() as u16 + 1
        }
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
                for active in [None, Some(0), Some(1)] {
                    app.active = active;
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|f| draw(&mut app, f)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let y = tabs_y(&app, width, height);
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
    fn the_dashboard_has_plain_titles_and_one_divider() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        app.sessions = vec![tab("api", SessionStatus::Saved)];
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            let rows = screen(&mut app, 120, 30);
            // The sessions' title, a blank row, the tabs, a blank row, then
            // the columns' titles; the footer's line is the third row from
            // the bottom.
            let y = usize::from(tabs_y(&app, 120, 30));
            assert!(rows[0].contains(t.sessions_title), "{}", rows[0]);
            assert_eq!(rows[y - 1].trim(), "", "{}", rows[y - 1]);
            assert!(rows[y].contains("0 api"), "{}", rows[y]);
            assert_eq!(rows[y + 1].trim(), "", "{}", rows[y + 1]);
            let top = y + 2;
            assert!(rows[top].contains(t.servers_title) && rows[top].contains(t.tunnels_title));
            let body = rows[top..28].join("\n");
            assert!(
                body.contains(&format!(" {} · 2", t.servers_title)),
                "{body}"
            );
            assert!(
                body.contains(&format!(" {} · 0/0", t.tunnels_title)),
                "{body}"
            );
            // No boxes around the columns, no numbered titles, no summary.
            for absent in ["╭", "╰", "01 ", "02 ", "03 "] {
                assert!(!body.contains(absent), "{absent:?} in\n{body}");
            }
            // One vertical line between the columns, on every body row.
            let divider = rows[top].chars().position(|c| c == '│').unwrap();
            for row in &rows[top..28] {
                assert_eq!(row.chars().nth(divider), Some('│'), "{row}");
            }
            // It joins the footer's line, which runs from edge to edge.
            assert_eq!(rows[28].chars().nth(divider), Some('┴'), "{}", rows[28]);
            assert!(rows[28].starts_with('─') && rows[28].ends_with('─'));
            // The selected server has an arrow in front of its bullet.
            assert!(body.contains(&format!(" {ARROW} ◆ dev")), "{body}");
            assert!(body.contains("   ◆ eveo"), "{body}");
        }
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
            for (host, tunnel) in [(0, 0), (1, 1)] {
                app.selected_host = host;
                app.selected_tunnel = tunnel;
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
                // The selected server and tunnel: an arrow in front of the
                // bullet, then a bold name.
                let name = ["dev", "eveo"][host];
                let (x, y) = find(&format!("{ARROW} ◆ {name}"));
                assert_eq!(buffer[(x, y)].fg, CYAN);
                assert!(buffer[(x + 4, y)].modifier.contains(Modifier::BOLD));
                let other = ["eveo", "dev"][host];
                let (x, y) = find(&format!("   ◆ {other}"));
                assert!(!buffer[(x + 5, y)].modifier.contains(Modifier::BOLD));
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
                let row_of = |text: &str| rows.iter().position(|r| r.contains(text)).unwrap();
                let first = row_of("eveo:5432");
                assert_eq!(row_of("eveo:8080"), first + 1, "{}", rows.join("\n"));
                assert_eq!(row_of("refused"), first + 2);
                assert!(!rows.iter().any(|r| r.contains("127.0.0.1")));
            }
        }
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
    fn without_tabs_the_top_row_says_how_to_open_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = tabs_app(dir.path());
        for lang in Lang::ALL {
            app.text = lang.text();
            for (width, height) in [(120, 30), (80, 24), (40, 14)] {
                let rows = screen(&mut app, width, height);
                // One column of margin, then the hint; a blank row below.
                let hint = format!(" {}", app.text.ui.sessions_empty);
                let shown = fit(&hint, usize::from(width) - 1);
                let y = usize::from(tabs_y(&app, width, height));
                assert!(rows[y].starts_with(&shown), "{lang:?} {width}: {}", rows[y]);
                assert_eq!(rows[y + 1].trim(), "", "{lang:?} {width}: {}", rows[y + 1]);
            }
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            port_prompt: None,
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            port_prompt: None,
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
                assert!(text.contains("0 API"), "{name}: missing tabs");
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
        assert!(text.contains("Enter opens the selected host."));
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
                carried_input: None,
                discarding: None,
                chrome: Default::default(),
                port_prompt: None,
            };
            for (name, failed) in [
                ("easi", false),
                ("easi-hetzner-failed", true),
                ("eveo", false),
            ] {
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
            assert_eq!(saved[1].title.as_deref(), Some("easi-hetzner-failed"));
            assert!(app.message.is_empty(), "{}", app.message);
            app.active = None;
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|f| app.draw(f)).unwrap();
            // The failed tab says so, in red, on its own tab; the others,
            // not selected, are grey.
            let buffer = terminal.backend().buffer();
            let y = tabs_y(&app, 100, 30);
            let header = (0..100)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>();
            let failed = format!("1 easi-hetzner-failed · {}", text.ui.badge_failed);
            assert!(header.contains(&failed), "{header}");
            let color_of = |label: &str| {
                let at = header.find(label).unwrap();
                buffer[(header[..at].chars().count() as u16, y)].fg
            };
            assert_eq!(color_of(&failed), RED);
            assert_eq!(color_of("0 easi"), MUTED);
            assert_eq!(color_of("2 eveo"), MUTED);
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
            carried_input: None,
            discarding: None,
            chrome: Default::default(),
            port_prompt: None,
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
            footer.output("Saída longa da aplicação remota: acompanhando os serviços e preservando o terminal durante a execução. ".repeat(3).as_bytes(), &mut logical, &mut output).unwrap();
            footer.output(b"\r\n", &mut logical, &mut output).unwrap();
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
            .output(table.as_bytes(), &mut logical, &mut output)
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
        assert!(text.contains("rename"));
        export("ssh", terminal.backend().buffer());
    }
}
