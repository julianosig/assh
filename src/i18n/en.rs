use super::catalog::{Keys, Status, Text, Ui};

pub static TEXT: Text = Text {
    keys: Keys {
        space: "Space",
        select: "select",
        open_ssh: "open SSH",
        mirror_port: "mirror port",
        reload: "reload",
        on_pause: "on/pause",
        remove: "remove",
        open: "open",
        next: "next",
        reconnect: "reconnect",
        quit: "quit",
        cancel: "cancel",
        dashboard: "dashboard",
        new_session: "new session",
        switch_tab: "switch tab",
        open_tab: "open tab",
        host: "host",
        hosts: "hosts",
        tunnel: "tunnel",
        tabs: "tabs",
        on_off: "on/off",
        reconnect_short: "recon.",
    },
    ui: Ui {
        hosts_title: "HOSTS",
        servers_title: "SERVERS",
        tunnels_title: "TUNNELS",
        sessions_title: "SESSIONS",
        in_ssh_config: "in SSH config",
        listening: "listening",
        listening_of_enabled: |enabled| format!("listening / {enabled} enabled"),
        saved: "saved",
        no_alias: "No alias found.",
        check_ssh_config: "Check ~/.ssh/config",
        selected: "selected",
        mirror_a_port: "Mirror a port",
        mirror_how: "Select a host and press t.",
        mirror_restored: "Your tunnels come back when you reopen.",
        paused: "paused",
        reconnections: |count| format!("{count} reconnections · keepalive on"),
        keepalive: "keepalive + automatic reconnection",
        sessions_empty: "Enter opens the selected host.",
        sessions_saved_hint: "Tabs are saved automatically.",
        badge_failed: "failed",
        badge_checking: "checking",
        badge_resume: "resume",
        prefix_title: "PREFIX",
        opening_title: "OPENING",
        prefix_notice: "Esc cancels · Ctrl+B sends the prefix to SSH",
        idle_notice: "State is saved automatically · Ctrl+B inside SSH opens the local commands",
        compact_title: "COMPACT WORKSPACE",
        no_hosts: "no hosts",
        tunnel_label: "Tunnel",
        counts: |tunnels, sessions| format!("{tunnels} tunnels · {sessions} sessions"),
        enlarge: "Enlarge to 60×20 to see the panels.",
        mirror_port_title: "MIRROR PORT",
        port_example: "e.g. 5432",
        port_on_server: "Port on the server:",
        port_rule: "Local → same port; if taken, port + 1.",
        port_saved: "Saved automatically for the next start.",
        open_and_save: "open and save",
        welcome: "Tunnels stay up while this process is open. Ctrl+B,d returns here; p pastes the clipboard; g downloads a file.",
        failed_tabs_removed: |count| {
            if count == 1 {
                "Failed tab removed from the history.".into()
            } else {
                format!("{count} failed tabs removed from the history.")
            }
        },
        shells_ended: |count| {
            if count == 1 {
                "Remote shell ended. Tab removed from the resume list.".into()
            } else {
                format!("{count} remote shells ended. Tabs removed from the resume list.")
            }
        },
        mirror_saved: "Mirror saved. The active port is in the list and is restored when you reopen.",
        tab_removed: "Tab removed from the history; the remote session was kept.",
        port_invalid: "Enter a port between 1 and 65535.",
        ssh_input: |error: &str| format!("SSH input: {error}"),
        aliases_reloaded: "SSH aliases reloaded.",
        resume_failed_tab: |tab, code, detail: &str| {
            format!("Could not resume tab {tab} (code {code}): {detail}")
        },
    },
    status: Status {
        waiting: "waiting",
        paused: "paused",
        connecting: "connecting",
        authenticated: "SSH authenticated",
        listening_on: |port| format!("active on 127.0.0.1:{port}"),
        retry_in: |seconds| format!("reconnecting in {seconds}s"),
        port_unavailable: "local port unavailable",
        spawn_failed: "could not start ssh",
        ssh_exited: |status: &str| format!("ssh exited: {status}"),
        ports_unavailable: |detail: &str| format!("Could not open the local ports ({detail})"),
        checking: "checking the session on the server… · Esc cancels",
        ended_on_server: "ended on the server",
        running: "SSH running",
        session_retry_in: |seconds| format!("reconnecting in {seconds}s · Ctrl+B, r to try now"),
        saved: "tab saved · 1–9 to resume",
        saved_connected: "tab saved · SSH connection kept",
        restore_paused: "restore paused · r to connect",
        check_failed: |error: &str| format!("Check failed: {error}"),
        resume_failed: |code, detail: &str| match code {
            Some(code) => format!("Could not resume (code {code}): {detail}"),
            None => format!("Could not resume: {detail}"),
        },
    },
};
