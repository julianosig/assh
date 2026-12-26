//! Dashboard layout. The direct SSH stream keeps its own protocol-aware chrome.
use super::{App, PortPrompt, render_terminal};
use crate::hints::{self, Row};
use crate::i18n::Text;
use crate::remote::ssh::safe_text;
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

const BG: Color = Color::Indexed(233);
const PANEL: Color = Color::Indexed(234);
const BORDER: Color = Color::Indexed(60);
const TEXT: Color = Color::Indexed(252);
const MUTED: Color = Color::Indexed(245);
const CYAN: Color = Color::Indexed(81);
const GREEN: Color = Color::Indexed(114);
const PURPLE: Color = Color::Indexed(141);
const AMBER: Color = Color::Indexed(221);
const RED: Color = Color::Indexed(210);
const SELECTED: Color = Color::Indexed(24);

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
        .style(Style::default().bg(PANEL).fg(TEXT))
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
    frame.render_widget(Block::new().style(Style::default().bg(BG).fg(TEXT)), area);
    if area.width < 60 || area.height < 20 {
        compact_workspace(app, frame, area);
        if let Some(prompt) = &app.port_prompt {
            modal(prompt, app.text, frame);
        }
        return;
    }
    let areas = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(4),
        Constraint::Length(5),
    ])
    .split(area);
    header(app, frame, areas[0]);
    summary(app, frame, areas[1]);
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
        let inner = block.inner(areas[2]);
        session.resize(inner.height, inner.width);
        frame.render_widget(block, areas[2]);
        render_terminal(frame, inner, session.parser.screen());
    } else {
        dashboard(app, frame, areas[2]);
    }
    footer(app, frame, areas[3], false);
    if let Some(prompt) = &app.port_prompt {
        modal(prompt, app.text, frame);
    }
}

fn header(app: &App, frame: &mut Frame, area: Rect) {
    let block = panel(app.text.ui.title.into(), CYAN).border_style(Style::default().fg(CYAN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut tabs = vec![Span::styled(
        format!(" {} ", app.text.keys.dashboard),
        Style::default()
            .fg(if app.active.is_none() { BG } else { CYAN })
            .bg(if app.active.is_none() { CYAN } else { PANEL })
            .add_modifier(Modifier::BOLD),
    )];
    for (i, session) in app.sessions.iter().enumerate() {
        tabs.push(span("  │ ", BORDER));
        let title = format!("{} {}", i, fit(session.saved.display_title(), 20));
        tabs.push(if app.active == Some(i) {
            Span::styled(
                title,
                Style::default()
                    .fg(BG)
                    .bg(PURPLE)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            span(title, PURPLE)
        });
    }
    frame.render_widget(Paragraph::new(Line::from(tabs)), inner);
}

fn summary(app: &App, frame: &mut Frame, area: Rect) {
    let enabled = app.tunnels.iter().filter(|t| t.enabled).count();
    let listening = app
        .tunnels
        .iter()
        .filter(|t| t.enabled && matches!(t.state, TunnelState::Listening(_)))
        .count();
    let t = &app.text.ui;
    let cols = Layout::horizontal([Constraint::Ratio(1, 3); 3]).split(area);
    // (title, count, what the count means, the same in one word, colour)
    for (rect, (title, value, detail, brief, color)) in cols.iter().zip([
        (
            t.hosts_title,
            app.hosts.len(),
            t.in_ssh_config.to_string(),
            app.text.keys.hosts,
            CYAN,
        ),
        (
            t.tunnels_title,
            listening,
            (t.listening_of_enabled)(enabled),
            t.listening,
            GREEN,
        ),
        (
            t.sessions_title,
            app.sessions.len(),
            t.saved.to_string(),
            t.saved,
            PURPLE,
        ),
    ]) {
        let block = panel(title.into(), color);
        let inner = block.inner(*rect);
        frame.render_widget(block, *rect);
        // The full description when it fits, whatever its length is in the
        // selected language; otherwise one word.
        let full = format!(" {value}  {detail}");
        let text = if full.width() <= inner.width as usize {
            full
        } else {
            format!(" {value} {brief}")
        };
        frame.render_widget(Paragraph::new(Line::from(bold(text, color))), inner);
    }
}

fn dashboard(app: &App, frame: &mut Frame, area: Rect) {
    let cols =
        Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)]).split(area);
    hosts(app, frame, cols[0]);
    let right =
        Layout::vertical([Constraint::Percentage(58), Constraint::Percentage(42)]).split(cols[1]);
    tunnels(app, frame, right[0]);
    sessions(app, frame, right[1]);
}

fn hosts(app: &App, frame: &mut Frame, area: Rect) {
    let t = &app.text.ui;
    let label = if area.width < 24 {
        t.hosts_title
    } else {
        t.servers_title
    };
    let block = panel(format!("01 {label} · {}", app.hosts.len()), CYAN);
    let inner = block.inner(area);
    frame.render_widget(block, area);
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
    let items = app
        .hosts
        .iter()
        .map(|h| {
            ListItem::new(Line::from(vec![
                span(" ◆ ", CYAN),
                span(fit(h, inner.width.saturating_sub(6) as usize), TEXT),
            ]))
        })
        .collect::<Vec<_>>();
    let mut state = ListState::default().with_selected(Some(app.selected_host));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_symbol("▸ ")
            .highlight_style(Style::default().bg(SELECTED).add_modifier(Modifier::BOLD)),
        rows[0],
        &mut state,
    );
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
    let block = panel(
        format!(
            "02 {} · {}/{}",
            t.tunnels_title,
            if app.tunnels.is_empty() {
                0
            } else {
                app.selected_tunnel + 1
            },
            app.tunnels.len()
        ),
        GREEN,
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);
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
    let width = inner.width.saturating_sub(4) as usize;
    let items = app
        .tunnels
        .iter()
        .map(|tunnel| {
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
            let status = status.as_str();
            let name_width = width.saturating_sub(status.width().min(22) + 5);
            let mut lines = vec![Line::from(vec![
                bold("● ", color),
                bold(fit(&tunnel.spec.name, name_width), TEXT),
                span(format!("  {}", fit(status, 22)), color),
            ])];
            let route = if let Some(m) = &tunnel.mirror {
                format!("127.0.0.1:{} → {}:{}", m.local(), m.host, m.remote_port)
            } else {
                format!("{} {}", tunnel.spec.kind.flag(), tunnel.spec.forward)
            };
            lines.push(Line::from(span(
                format!("  {}", fit(&route, width.saturating_sub(2))),
                CYAN,
            )));
            if inner.height >= 8 {
                let detail = if let Some(error) = &tunnel.last_error {
                    fit(&error.text(app.text), width.saturating_sub(2))
                } else if tunnel.restarts > 0 {
                    (t.reconnections)(tunnel.restarts)
                } else {
                    t.keepalive.into()
                };
                lines.push(Line::from(span(
                    format!("  {detail}"),
                    if tunnel.last_error.is_none() {
                        MUTED
                    } else {
                        RED
                    },
                )));
                lines.push(Line::from(""));
            }
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    let mut state = ListState::default().with_selected(Some(app.selected_tunnel));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_symbol("▸ ")
            .highlight_style(Style::default().bg(Color::Indexed(236))),
        inner,
        &mut state,
    );
}

fn sessions(app: &App, frame: &mut Frame, area: Rect) {
    let t = &app.text.ui;
    let block = panel(
        format!("03 {} · {}", t.sessions_title, app.sessions.len()),
        PURPLE,
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.sessions.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(span(format!("  {}", t.sessions_empty), TEXT)),
                Line::from(span(format!("  {}", t.sessions_saved_hint), MUTED)),
            ]),
            inner,
        );
        return;
    }
    let items = app
        .sessions
        .iter()
        .enumerate()
        .map(|(i, s)| {
            // A paused tab still checks when it is opened, but is not checking now.
            let checking = (s.check_remote && !s.stopped) || s.status == SessionStatus::Checking;
            let (badge, color) = if s.status.tone() == Tone::Error {
                (t.badge_failed, RED)
            } else if checking {
                (t.badge_checking, AMBER)
            } else if s.stopped || s.process.is_some() {
                (t.badge_resume, PURPLE)
            } else {
                ("SSH", CYAN)
            };
            let width = inner.width.saturating_sub(badge.width() as u16 + 9) as usize;
            let mut lines = vec![Line::from(vec![
                bold(format!(" {} ", i), PURPLE),
                bold(fit(s.saved.display_title(), width), TEXT),
                span(format!("  [{badge}]"), color),
            ])];
            if inner.height >= 5 {
                lines.push(Line::from(span(
                    format!(
                        "   {} · {}",
                        safe_text(&s.saved.host),
                        safe_text(&s.status.text(app.text))
                    ),
                    MUTED,
                )));
            }
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    frame.render_widget(List::new(items), inner);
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
        let short = |hosts, tunnels, sessions| {
            vec![
                Row {
                    title: hosts,
                    hints: vec![
                        ("↑↓", k.host),
                        ("Enter", "SSH"),
                        ("t", k.tunnel),
                        ("h", k.hosts),
                    ],
                },
                Row {
                    title: tunnels,
                    hints: vec![("←→", k.tunnel), (k.space, k.on_off), ("x", k.remove)],
                },
                Row {
                    title: sessions,
                    hints: vec![("0–99", k.open), ("Tab", k.next), ("r", k.reconnect_short)],
                },
            ]
        };
        (
            vec![
                vec![
                    Row {
                        title: t.hosts_title,
                        hints: vec![
                            ("↑↓", k.select),
                            ("Enter", k.open_ssh),
                            ("t", k.mirror_port),
                            ("h", k.reload),
                        ],
                    },
                    Row {
                        title: t.tunnels_title,
                        hints: vec![("←→", k.select), (k.space, k.on_pause), ("x", k.remove)],
                    },
                    Row {
                        title: t.sessions_title,
                        hints: vec![("0–99", k.open), ("Tab", k.next), ("r", k.reconnect)],
                    },
                ],
                short(t.hosts_title, t.tunnels_title, t.sessions_title),
                short("", "", ""),
            ],
            vec![CYAN, GREEN, PURPLE],
        )
    };
    // The compact rows are unrelated lists, so they are not aligned as a table.
    let laid_out = if compact && idle {
        hints::flow(&variants, width)
    } else {
        hints::grid(&variants, width)
    };
    let mut lines = hint_lines(laid_out, &colors);
    // The notice always sits on the last row, below the keys.
    lines.resize((inner.height as usize).saturating_sub(1), Line::from(""));
    let notice = if app.prefix && !dialog {
        t.prefix_notice
    } else if app.message.is_empty() {
        t.idle_notice
    } else {
        &app.message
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
        Constraint::Length(3),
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
        terminal::session::Session,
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
        // Full layout: every key, grouped, above the notice.
        for (width, height) in [(60, 20), (80, 24), (120, 40), (200, 50)] {
            let rows = screen(&mut app, width, height);
            let footer = rows[usize::from(height) - 4..].join("\n");
            for key in [
                "↑↓",
                "Enter",
                " t ",
                " h ",
                "←→",
                " x ",
                "0–99",
                "Tab",
                " r ",
                " b backup",
                " l language: en",
                " q ",
            ] {
                assert!(
                    footer.contains(key),
                    "{width}x{height}: {key:?} in\n{footer}"
                );
            }
            assert!(rows[usize::from(height) - 1].contains("NOTICE"));
        }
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

    #[test]
    fn summary_shows_a_whole_description_or_a_single_word() {
        let dir = tempfile::tempdir().unwrap();
        let mut listening = ManagedTunnel::mirror(SavedTunnel {
            host: "dev".into(),
            remote_port: 5432,
            local_port: Some(5432),
            first_local_port: None,
            enabled: true,
        });
        listening.state = TunnelState::Listening(5432);
        let mut app = App {
            config: Config::default(),
            hosts: vec!["dev".into()],
            tunnels: vec![listening],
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
            port_prompt: None,
        };
        for lang in Lang::ALL {
            app.text = lang.text();
            let t = &app.text.ui;
            let tunnels = (t.listening_of_enabled)(1);
            // What each box shows in its full and in its one-word form.
            let boxes = [
                (
                    format!("1  {}", t.in_ssh_config),
                    format!("1 {}", app.text.keys.hosts),
                ),
                (format!("1  {tunnels}"), format!("1 {}", t.listening)),
                (format!("0  {}", t.saved), format!("0 {}", t.saved)),
            ];
            let mut saw_full = false;
            let mut saw_brief = false;
            for width in 60..=160 {
                // The summary is the second row of the second box.
                let row = &screen(&mut app, width, 24)[4];
                // English at 80 columns used to end in "/ 1 enable": neither
                // the whole description nor the one-word form.
                for (full, brief) in &boxes {
                    assert!(
                        row.contains(full) || row.contains(brief),
                        "{lang:?} at {width}: neither {full:?} nor {brief:?} in {row:?}"
                    );
                }
                saw_full |= row.contains(&boxes[1].0);
                saw_brief |= !row.contains(&boxes[1].0);
            }
            assert!(saw_full && saw_brief, "{lang:?}: both forms must occur");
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
            "tab saved · its number to resume",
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
            "aba salva · o número para retomar",
            "Idioma: Português (Brasil)",
            "idioma: pt-BR",
            "SESSÕES",
            "assh / WORKSPACE SSH",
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
                assert!(text.contains(t.title), "{name}: missing header");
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
                                format!("03 {}", t.sessions_title)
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
            let shown = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            // The failed tab says so; the others are ready to resume.
            assert!(shown.contains(text.ui.badge_failed), "{shown}");
            assert!(shown.contains(text.ui.badge_resume), "{shown}");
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
        assert!(text.contains("Tab 1 · 3 open"));
        assert!(text.contains("Logs de aplicação"));
        assert!(text.contains("Validação do workspace SSH"));
        assert!(text.contains("Ctrl+B"));
        assert!(text.contains("rename"));
        export("ssh", terminal.backend().buffer());
    }
}
