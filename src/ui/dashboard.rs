//! Dashboard layout. The direct SSH stream keeps its own protocol-aware chrome.
use super::{App, PortPrompt, render_terminal};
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
            modal(prompt, frame);
        }
        return;
    }
    let areas = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(4),
        Constraint::Length(4),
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
                safe_text(&session.status.text())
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
    footer(app, frame, areas[3]);
    if let Some(prompt) = &app.port_prompt {
        modal(prompt, frame);
    }
}

fn header(app: &App, frame: &mut Frame, area: Rect) {
    let block = panel("assh / SSH WORKSPACE".into(), CYAN).border_style(Style::default().fg(CYAN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut tabs = vec![Span::styled(
        " dashboard ",
        Style::default()
            .fg(if app.active.is_none() { BG } else { CYAN })
            .bg(if app.active.is_none() { CYAN } else { PANEL })
            .add_modifier(Modifier::BOLD),
    )];
    for (i, session) in app.sessions.iter().enumerate() {
        tabs.push(span("  │ ", BORDER));
        let title = format!("{} {}", i + 1, fit(session.saved.display_title(), 20));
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
    let cols = Layout::horizontal([Constraint::Ratio(1, 3); 3]).split(area);
    for (rect, title, value, detail, color) in [
        (
            cols[0],
            "HOSTS",
            app.hosts.len(),
            "no SSH config".to_string(),
            CYAN,
        ),
        (
            cols[1],
            "TÚNEIS",
            listening,
            format!("ouvindo / {enabled} ligados"),
            GREEN,
        ),
        (
            cols[2],
            "SESSÕES",
            app.sessions.len(),
            "salvas".to_string(),
            PURPLE,
        ),
    ] {
        let block = panel(title.into(), color);
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        let text = if inner.width < 22 {
            format!(
                " {value} {}",
                if title == "TÚNEIS" {
                    "ouvindo"
                } else if title == "HOSTS" {
                    "hosts"
                } else {
                    "salvas"
                }
            )
        } else {
            format!(" {value}  {detail}")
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
    let label = if area.width < 24 {
        "HOSTS"
    } else {
        "SERVIDORES"
    };
    let block = panel(format!("01 {label} · {}", app.hosts.len()), CYAN)
        .title_bottom(Line::from(span(" ↑↓ selecionar ", MUTED)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.hosts.is_empty() {
        frame.render_widget(
            Paragraph::new(" Nenhum alias encontrado.\n Confira ~/.ssh/config")
                .style(Style::default().fg(MUTED)),
            inner,
        );
        return;
    }
    let rows = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(if inner.height >= 14 { 4 } else { 0 }),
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
                Line::from(span(" ─ selecionado ─", BORDER)),
                Line::from(bold(
                    format!(" {}", fit(host, inner.width.saturating_sub(2) as usize)),
                    CYAN,
                )),
                Line::from(span(" Enter  abrir SSH", TEXT)),
                Line::from(span(" t      espelhar porta", TEXT)),
            ]),
            rows[1],
        );
    }
}

fn tunnels(app: &App, frame: &mut Frame, area: Rect) {
    let block = panel(
        format!(
            "02 TÚNEIS · {}/{}",
            if app.tunnels.is_empty() {
                0
            } else {
                app.selected_tunnel + 1
            },
            app.tunnels.len()
        ),
        GREEN,
    )
    .title_bottom(Line::from(span(
        if area.width >= 64 {
            " ←→ selecionar · Espaço pausar · x remover "
        } else {
            " ←→ selecionar · Espaço ligar/pausar "
        },
        MUTED,
    )));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.tunnels.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(bold("  Espelhe uma porta", GREEN)),
                Line::from(span("  Selecione um host e pressione t.", TEXT)),
                Line::from(span("  Seus túneis voltam ao reabrir.", MUTED)),
            ]),
            inner,
        );
        return;
    }
    let width = inner.width.saturating_sub(4) as usize;
    let items = app
        .tunnels
        .iter()
        .map(|t| {
            let listening = matches!(t.state, TunnelState::Listening(_));
            let color = if !t.enabled {
                MUTED
            } else if t.last_error.is_some() {
                RED
            } else if listening {
                GREEN
            } else {
                AMBER
            };
            let status = if !t.enabled {
                "pausado".to_string()
            } else if listening {
                "ouvindo".to_string()
            } else {
                t.state.text()
            };
            let status = status.as_str();
            let name_width = width.saturating_sub(status.width().min(22) + 5);
            let mut lines = vec![Line::from(vec![
                bold("● ", color),
                bold(fit(&t.spec.name, name_width), TEXT),
                span(format!("  {}", fit(status, 22)), color),
            ])];
            let route = if let Some(m) = &t.mirror {
                format!(
                    "127.0.0.1:{} → {}:{}",
                    m.local_port.unwrap_or(m.remote_port),
                    m.host,
                    m.remote_port
                )
            } else {
                format!("{} {}", t.spec.kind.flag(), t.spec.forward)
            };
            lines.push(Line::from(span(
                format!("  {}", fit(&route, width.saturating_sub(2))),
                CYAN,
            )));
            if inner.height >= 8 {
                let detail = if let Some(error) = &t.last_error {
                    fit(&error.text(), width.saturating_sub(2))
                } else if t.restarts > 0 {
                    format!("{} reconexões · keepalive ligado", t.restarts)
                } else {
                    "keepalive + reconexão automática".into()
                };
                lines.push(Line::from(span(
                    format!("  {detail}"),
                    if t.last_error.is_none() { MUTED } else { RED },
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
    let block = panel(format!("03 SESSÕES · {}", app.sessions.len()), PURPLE)
        .title_bottom(Line::from(span(" 1–9 abrir · Tab alternar ", MUTED)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.sessions.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(span("  Enter abre o host selecionado.", TEXT)),
                Line::from(span("  As abas ficam salvas automaticamente.", MUTED)),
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
            let checking = s.check_remote || s.status == SessionStatus::Checking;
            let (badge, color) = if s.status.tone() == Tone::Error {
                ("falha", RED)
            } else if checking {
                ("verificando", AMBER)
            } else if s.stopped || s.process.is_some() {
                ("retomar", PURPLE)
            } else {
                ("SSH", CYAN)
            };
            let width = inner.width.saturating_sub(badge.width() as u16 + 9) as usize;
            let mut lines = vec![Line::from(vec![
                bold(format!(" {} ", i + 1), PURPLE),
                bold(fit(s.saved.display_title(), width), TEXT),
                span(format!("  [{badge}]"), color),
            ])];
            if inner.height >= 5 {
                lines.push(Line::from(span(
                    format!(
                        "   {} · {}",
                        safe_text(&s.saved.host),
                        safe_text(&s.status.text())
                    ),
                    MUTED,
                )));
            }
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    frame.render_widget(List::new(items), inner);
}

fn footer(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.prefix {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(
                    [
                        vec![bold(" PREFIXO ", AMBER)],
                        hint("d", "painel", CYAN),
                        hint("n", "nova", CYAN),
                        hint("t", "túnel", GREEN),
                    ]
                    .concat(),
                ),
                Line::from(
                    [
                        hint("[/]", "abas", PURPLE),
                        hint("1–9", "abrir", PURPLE),
                        hint("r", "reconectar", AMBER),
                        hint("q", "sair", MUTED),
                    ]
                    .concat(),
                ),
                Line::from(span(" Esc cancela · Ctrl+B envia o prefixo ao SSH", MUTED)),
            ]),
            inner,
        );
        return;
    }
    let compact = area.width < 95;
    if area.width < 60 {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(
                    [
                        hint("↑↓", "host", CYAN),
                        hint("Enter", "SSH", CYAN),
                        hint("t", "túnel", GREEN),
                    ]
                    .concat(),
                ),
                Line::from([hint("Tab", "abas", PURPLE), hint("q", "sair", MUTED)].concat()),
                Line::from(span(fit(&app.message, inner.width as usize), MUTED)),
            ]),
            inner,
        );
        return;
    }
    let mut first = hint("↑↓", "host", CYAN);
    first.extend(hint("Enter", "SSH", CYAN));
    first.extend(hint("t", "espelhar porta", GREEN));
    if !compact {
        first.extend(hint("←→", "túnel", GREEN));
    }
    let mut second = if compact {
        hint("←→", "túnel", GREEN)
    } else {
        vec![]
    };
    second.extend(hint("Espaço", "liga/pausa", GREEN));
    second.extend(hint("x", "remove", RED));
    second.extend(hint("Tab", "abas", PURPLE));
    second.extend(hint("q", "sair", MUTED));
    if !compact {
        first.extend(hint("1–9", "abrir aba", PURPLE));
    }
    let message = if app.message.is_empty() {
        "Estado salvo automaticamente · Ctrl+B dentro do SSH abre os comandos locais"
    } else {
        &app.message
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(first),
            Line::from(second),
            Line::from(span(
                format!(" {}", fit(message, inner.width.saturating_sub(1) as usize)),
                MUTED,
            )),
        ]),
        inner,
    );
}

fn compact_workspace(app: &App, frame: &mut Frame, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(4),
    ])
    .split(area);
    header(app, frame, rows[0]);
    let block = panel("WORKSPACE COMPACTO".into(), CYAN);
    let inner = block.inner(rows[1]);
    frame.render_widget(block, rows[1]);
    let host = app
        .hosts
        .get(app.selected_host)
        .map(String::as_str)
        .unwrap_or("sem hosts");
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
                " Túnel: {}",
                fit(&tunnel.spec.name, inner.width.saturating_sub(8) as usize)
            ),
            GREEN,
        )));
    }
    lines.push(Line::from(span(
        format!(
            " {} túneis · {} sessões",
            app.tunnels.len(),
            app.sessions.len()
        ),
        PURPLE,
    )));
    lines.push(Line::from(span(
        " Amplie para 60×20 para ver os painéis.",
        MUTED,
    )));
    frame.render_widget(Paragraph::new(lines), inner);
    footer(app, frame, rows[2]);
}

fn modal(prompt: &PortPrompt, frame: &mut Frame) {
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
            "ESPELHAR PORTA · {}",
            fit(&prompt.host, width.saturating_sub(24) as usize)
        ),
        GREEN,
    )
    .border_style(Style::default().fg(GREEN));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let port = if prompt.input.is_empty() {
        "ex.: 5432"
    } else {
        &prompt.input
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
        Line::from(vec![
            span("  Porta no servidor: ", TEXT),
            bold(format!(" {port} ▏ "), CYAN),
        ]),
        Line::from(""),
        Line::from(span("  Local → mesma porta; se ocupada, porta + 1.", MUTED)),
        Line::from(span(
            "  Salvo automaticamente para a próxima abertura.",
            MUTED,
        )),
        Line::from(span(
            format!(
                "  {}",
                fit(&prompt.error, inner.width.saturating_sub(2) as usize)
            ),
            RED,
        )),
        Line::from(
            [
                hint("Enter", "abrir e salvar", GREEN),
                hint("Esc", "cancelar", MUTED),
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
        state::{SavedSession, SavedTunnel, Store},
        terminal::session::Session,
        tunnel::ManagedTunnel,
    };
    use ratatui::{Terminal, backend::TestBackend};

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
            store: Store::open(dir.path()).unwrap(),
            selected_host: 1,
            selected_tunnel: 0,
            active: None,
            prefix: false,
            direct_requested: false,
            message: String::new(),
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
        for (name, width, height, modal) in [
            ("dashboard", 140, 42, false),
            ("compact", 80, 24, false),
            ("selected", 80, 24, false),
            ("prefix", 80, 24, false),
            ("small", 60, 20, false),
            ("tunnel", 100, 30, true),
            ("tunnel-small", 60, 20, true),
            ("wide", 180, 48, false),
            ("tiny", 40, 14, false),
        ] {
            app.selected_tunnel = if name == "selected" { 2 } else { 0 };
            app.prefix = name == "prefix";
            app.port_prompt = modal.then(|| PortPrompt {
                host: "eveo".into(),
                input: "5432".into(),
                error: String::new(),
            });
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| app.draw(f)).unwrap();
            let buffer = terminal.backend().buffer();
            let text = buffer
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            assert!(text.contains("SSH WORKSPACE"), "{name}: missing header");
            if name == "selected" {
                assert!(text.contains("eveo:8080"));
                assert!(text.contains("3/3"));
            }
            if app.prefix {
                assert!(text.contains("PREFIXO"));
            }
            if width >= 60 {
                assert!(
                    text.contains(if app.prefix { "PREFIXO" } else { "Enter" }),
                    "{name}: missing keyboard help"
                );
                assert!(text.contains("eveo"), "{name}: missing selected host");
                assert!(
                    text.contains(if modal {
                        "Porta no servidor:"
                    } else {
                        "03 SESSÕES"
                    }),
                    "{name}: missing panel"
                );
            }
            export(name, buffer);
        }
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
        assert!(text.contains("Espelhe uma porta"));
        assert!(text.contains("Enter abre o host"));
        export("empty", terminal.backend().buffer());
    }
    #[test]
    fn failed_tabs_disappear_and_surviving_tab_keeps_its_identity() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App {
            config: Config::default(),
            hosts: vec!["eveo".into()],
            tunnels: vec![],
            sessions: vec![],
            store: Store::open(dir.path()).unwrap(),
            selected_host: 0,
            selected_tunnel: 0,
            active: Some(2),
            prefix: false,
            direct_requested: false,
            message: String::new(),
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
                session.fail(SessionStatus::CheckFailed("autenticação recusada".into()));
            }
            app.sessions.push(session);
        }
        app.prune_finished_sessions().unwrap();
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.active, Some(1));
        assert_eq!(app.sessions[1].saved.name, "eveo");
        assert_eq!(app.store.load().unwrap().len(), 2);
        app.active = None;
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(!text.contains("[falha]"));
        assert!(text.contains("retomar"));
        export("failed-cleanup", terminal.backend().buffer());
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
        let mut footer = crate::terminal::footer::Footer::new(width, height);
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
        assert!(text.contains("Aba 2 de 3"));
        assert!(text.contains("Logs de aplicação"));
        assert!(text.contains("Validação do workspace SSH"));
        assert!(text.contains("Ctrl+B"));
        assert!(text.contains("renomear"));
        export("ssh", terminal.backend().buffer());
    }
}
