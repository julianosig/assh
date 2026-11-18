use super::catalog::{Keys, Status, Text, Ui};

pub static TEXT: Text = Text {
    keys: Keys {
        space: "Espaço",
        select: "selecionar",
        open_ssh: "abrir SSH",
        mirror_port: "espelhar porta",
        reload: "recarregar",
        on_pause: "ligar/pausar",
        remove: "remover",
        open: "abrir",
        next: "próxima",
        reconnect: "reconectar",
        quit: "sair",
        cancel: "cancelar",
        dashboard: "painel",
        new_session: "nova sessão",
        switch_tab: "trocar aba",
        open_tab: "abrir aba",
        host: "host",
        hosts: "hosts",
        tunnel: "túnel",
        tabs: "abas",
        on_off: "liga",
        reconnect_short: "recon.",
    },
    ui: Ui {
        hosts_title: "HOSTS",
        servers_title: "SERVIDORES",
        tunnels_title: "TÚNEIS",
        sessions_title: "SESSÕES",
        in_ssh_config: "no SSH config",
        listening: "ouvindo",
        listening_of_enabled: |enabled| format!("ouvindo / {enabled} ligados"),
        saved: "salvas",
        no_alias: "Nenhum alias encontrado.",
        check_ssh_config: "Confira ~/.ssh/config",
        selected: "selecionado",
        mirror_a_port: "Espelhe uma porta",
        mirror_how: "Selecione um host e pressione t.",
        mirror_restored: "Seus túneis voltam ao reabrir.",
        paused: "pausado",
        reconnections: |count| format!("{count} reconexões · keepalive ligado"),
        keepalive: "keepalive + reconexão automática",
        sessions_empty: "Enter abre o host selecionado.",
        sessions_saved_hint: "As abas ficam salvas automaticamente.",
        badge_failed: "falha",
        badge_checking: "verificando",
        badge_resume: "retomar",
        prefix_title: "PREFIXO",
        opening_title: "ABRINDO",
        prefix_notice: "Esc cancela · Ctrl+B envia o prefixo ao SSH",
        idle_notice: "Estado salvo automaticamente · Ctrl+B dentro do SSH abre os comandos locais",
        compact_title: "WORKSPACE COMPACTO",
        no_hosts: "sem hosts",
        tunnel_label: "Túnel",
        counts: |tunnels, sessions| format!("{tunnels} túneis · {sessions} sessões"),
        enlarge: "Amplie para 60×20 para ver os painéis.",
        mirror_port_title: "ESPELHAR PORTA",
        port_example: "ex.: 5432",
        port_on_server: "Porta no servidor:",
        port_rule: "Local → mesma porta; se ocupada, porta + 1.",
        port_saved: "Salvo automaticamente para a próxima abertura.",
        open_and_save: "abrir e salvar",
        welcome: "Túneis são mantidos enquanto este processo estiver aberto. Ctrl+B,d retorna; p cola clipboard; g baixa arquivo.",
        failed_tabs_removed: |count| {
            if count == 1 {
                "Aba com falha removida do histórico.".into()
            } else {
                format!("{count} abas com falha removidas do histórico.")
            }
        },
        shells_ended: |count| {
            if count == 1 {
                "Shell remoto encerrado. Aba removida da lista de retomada.".into()
            } else {
                format!("{count} shells remotos encerrados. Abas removidas da lista de retomada.")
            }
        },
        mirror_saved: "Espelhamento salvo. A porta ativa aparece na lista e será restaurada ao reabrir.",
        tab_removed: "Aba removida do histórico; a sessão remota foi preservada.",
        port_invalid: "Informe uma porta entre 1 e 65535.",
        ssh_input: |error: &str| format!("Entrada SSH: {error}"),
        aliases_reloaded: "Aliases SSH recarregados.",
        resume_failed_tab: |tab, code, detail: &str| {
            format!("Falha ao retomar a aba {tab} (código {code}): {detail}")
        },
    },
    status: Status {
        waiting: "aguardando",
        paused: "pausado",
        connecting: "conectando",
        authenticated: "SSH autenticado",
        listening_on: |port| format!("ativo em 127.0.0.1:{port}"),
        retry_in: |seconds| format!("reconecta em {seconds}s"),
        port_unavailable: "porta local indisponível",
        spawn_failed: "falha ao iniciar ssh",
        ssh_exited: |status: &str| format!("ssh terminou: {status}"),
        ports_unavailable: |detail: &str| {
            format!("Não foi possível abrir as portas locais ({detail})")
        },
        checking: "verificando sessão no servidor… · Esc cancela",
        ended_on_server: "encerrada no servidor",
        running: "SSH em execução",
        session_retry_in: |seconds| {
            format!("reconecta em {seconds}s · Ctrl+B, r para tentar agora")
        },
        saved: "aba salva · 1–9 para retomar",
        saved_connected: "aba salva · conexão SSH preservada",
        restore_paused: "restauração pausada · r para conectar",
        check_failed: |error: &str| format!("Falha ao verificar: {error}"),
        resume_failed: |code, detail: &str| match code {
            Some(code) => format!("Falha ao retomar (código {code}): {detail}"),
            None => format!("Falha ao retomar: {detail}"),
        },
    },
};
