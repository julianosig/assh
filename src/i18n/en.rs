use super::Lang;
use super::catalog::{
    Access, Backup, Cli, Keys, Lock, Messages, OsMessages, Shortcuts, Status, Term, Text, Ui,
};

pub static TEXT: Text = Text {
    lang: Lang::En,
    name: "English",
    keys: Keys {
        space: "Space",
        select: "select",
        columns: "columns",
        open_ssh: "open SSH",
        mirror_port: "mirror port",
        reload: "reload",
        on_pause: "on/pause",
        remove: "remove",
        open: "open",
        next: "next",
        reconnect: "reconnect",
        quit: "quit",
        unlock: "unlock",
        backup: "backup",
        cancel: "cancel",
        dashboard: "dashboard",
        new_session: "new session",
        retry: "try again",
        open_tab: "open tab",
        choose_tab: "first/last tab",
        tunnel: "tunnel",
        tabs: "tabs",
        on_off: "on/off",
        language: "language",
    },
    ui: Ui {
        hosts_title: "HOSTS",
        servers_title: "SERVERS",
        tunnels_title: "TUNNELS",
        sessions_title: "SESSIONS",
        listening: "listening",
        no_alias: "No alias found.",
        check_ssh_config: "Check ~/.ssh/config",
        mirror_a_port: "Mirror a port",
        mirror_how: "Select a host and press t.",
        mirror_restored: "Your tunnels come back when you reopen.",
        paused: "paused",
        sessions_empty: "No tabs yet: Enter on a server opens one.",
        badge_failed: "failed",
        prefix_title: "PREFIX",
        opening_title: "OPENING",
        failed_tab_title: "NOT OPEN",
        prefix_notice: "Esc cancels the prefix",
        idle_notice: "State is saved automatically · Ctrl+B inside SSH opens the local commands",
        compact_title: "COMPACT WORKSPACE",
        no_hosts: "no hosts",
        tunnel_label: "Tunnel",
        counts: |tunnels, sessions| format!("{tunnels} tunnels · {sessions} sessions"),
        enlarge: "Enlarge to 60×20 to see the panels.",
        mirror_port_title: "MIRROR PORT",
        port_example: "e.g. 5432",
        port_on_server: "Port on the server:",
        port_rule: "Next you choose the port on this computer.",
        port_saved: "Saved automatically for the next start.",
        port_local: "Port on this computer:",
        port_local_rule: "If taken, the next free one above it is used.",
        port_continue: "continue",
        open_and_save: "open and save",
        tunnels_note: "Tunnels stay up while this process is open.",
        workspace_word: "workspace",
        shells_title: "OPEN SESSIONS",
        shells_looking: |host: &str| format!("Looking for sessions open on {host}…"),
        shells_updating: |host: &str| format!("Updating ASSH on {host}…"),
        shells_updating_note: "The server gets this version once; then the sessions are listed.",
        shells_failed: "The server could not be asked which sessions are open there:",
        shells_new: "New session",
        shells_note: "Join one and you both see and type in the same terminal.",
        shells_age: |minutes: Option<u64>| match minutes {
            None => "earlier".into(),
            Some(0) => "just now".into(),
            Some(m) if m < 60 => format!("{m}m ago"),
            Some(m) if m < 24 * 60 => format!("{}h ago", m / 60),
            Some(m) => format!("{}d ago", m / (24 * 60)),
        },
        shells_unnamed: "unnamed",
        sessions_more: |count| format!("+{count} more"),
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
        language_changed: |name: &str| format!("Language: {name}. Saved for the next start."),
        language_not_saved: |error: &str| {
            format!("The language changed, but it could not be saved: {error}")
        },
        layout_not_saved: |error: &str| {
            format!("The layout changed, but it could not be saved: {error}")
        },
        last_not_saved: |error: &str| {
            format!("Could not remember this tab as the last one: {error}")
        },
        tab_number: |digits: &str| {
            format!("Tab {digits}▏ · opens in a moment, or Enter · Esc cancels")
        },
        no_such_tab: |digits: &str| format!("There is no tab {digits}"),
        tabs_changed: "The tabs changed while you typed; type the number again",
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
        saved: "tab saved · its number to resume",
        saved_connected: "tab saved · SSH connection kept",
        restore_paused: "restore paused · r to connect",
        check_failed: |error: &str| format!("Check failed: {error}"),
        resume_failed: |code, detail: &str| match code {
            Some(code) => format!("Could not resume (code {code}): {detail}"),
            None => format!("Could not resume: {detail}"),
        },
    },
    term: Term {
        metrics_cpu: "CPU",
        metrics_memory: "RAM",
        metrics_disk: "DISK",
        prefix_hint: "Ctrl+B → shortcuts",
        prefix_active: "PREFIX ACTIVE",
        pick_hint: "Enter opens · Esc cancels",
        shortcuts: Shortcuts {
            title: "Shortcuts",
            dashboard: "Back to the dashboard",
            pick: "Choose a tab, Enter opens it",
            open: "Go to a tab by its number",
            rename: "Rename this tab",
            header: "Show or hide the tabs on top",
            footer: "Show or hide the bar at the bottom",
            paste: "Paste copied files, images or text",
            download: "Download a file from the server",
            tunnel: "Open a server port on this computer",
            select: "Select and copy text",
            reconnect: "Connect again",
            quit: "Quit (sessions keep running)",
            prefix: "Send Ctrl+B to the server",
            close: "Close",
        },
        active: "SSH active",
        resumed: "SSH active · session resumed",
        reconnecting: "reconnecting…",
        reconnecting_retry: "reconnecting… r tries now",
        failure: |error: &str| format!("failed: {error}"),
        clipboard_sent: "clipboard sent",
        file_saved: |path: &str, copied: bool| {
            if copied {
                format!("saved to {path} · copied to the clipboard")
            } else {
                format!("saved to {path}")
            }
        },
        transfer_busy: "another transfer is under way",
        screen_busy: "the screen is busy drawing; try again",
        transfer_error: |error: &str| format!("transfer error: {error}"),
        transferring_clipboard: "transferring the clipboard… · shortcuts still work",
        upload_box_title: |name: &str| format!("Sending {name}"),
        upload_box_amount: |done: &str, total: &str| format!("{done} of {total}"),
        downloading: "downloading the file… · shortcuts still work",
        uploading: "uploading files… · shortcuts still work",
        name_saved: "name saved",
        rename_error: |error: &str| format!("could not rename: {error}"),
        unknown_shortcut: "Unknown shortcut. See the keys below.",
        paste_too_large: "Paste too large to send: it was dropped.",
        tab_name_prompt: |current: &str| format!("Tab name (current: {current}): "),
        tab_number: |digits: &str| {
            format!("Tab {digits}▏ · opens in a moment, or Enter · Esc cancels")
        },
        no_such_tab: |digits: &str| format!("There is no tab {digits}"),
        browse_input: "Path or filter: ",
        browse_hints: "↑↓ move · Enter open or download · ← up · Esc close",
        browse_loading: "loading…",
        browse_empty: "empty folder",
        browse_no_match: "nothing matches · Enter tries it as a path",
        browse_truncated: |count: usize| format!("showing the first {count} entries"),
        browse_missing: "not found",
        browse_denied: "permission denied",
        browse_unsupported: "neither a file nor a folder",
        browse_failed: "could not be read",
        browse_unavailable: "this server's folders cannot be listed · type a path and press Enter",
        gate_password_title: "sudo password",
        gate_password_text: |user: &str, login: &str| {
            format!(
                "This tab runs as {user}. To show and download {user}'s files, assh uses sudo as {login}, the user SSH logged in as."
            )
        },
        gate_password_field: "Password for sudo:",
        gate_password_wrong: "Wrong password, try again.",
        gate_password_hint: |login: &str| format!("Enter confirms · Esc shows {login}'s files"),
        gate_denied_title: "No permission",
        gate_denied_text: |user: &str, login: &str| {
            format!(
                "This tab runs as {user}, but {login}, the user SSH logged in as, can only become {user} as root or with sudo, and it has neither. The list shows what {login} can read."
            )
        },
        gate_denied_hint: "Enter OK",
        outdated_title: "Update assh",
        outdated_text: |host: &str, theirs: &str, ours: &str| {
            format!(
                "{host} has assh {theirs}, newer than this computer's {ours}. assh stopped there, so that the server is never taken back to an older version. Update this computer, then open the tab again:"
            )
        },
        outdated_hint: "Enter OK",
        selection: "SELECTION · drag and copy in the terminal · Esc returns to live",
        history: |lines| format!("HISTORY · {lines} lines above · Esc live · Ctrl+B,m select"),
    },
    msg: Messages {
        frame_too_large: "Frame exceeds 1 MiB",
        session_name_invalid: "Invalid session name",
        protocol_invalid: "Invalid protocol",
        name_invalid: "Invalid name",
        input_frame_invalid: "Invalid input frame",
        agent_running: "The agent is already running",
        timing_not_positive: "Keep-alive, timeout, the reconnection limit and the auto-lock time must be greater than zero",
        too_many_includes: "More than 256 SSH Include files",
        mirror_invalid: "Invalid port mirror",
        no_last_tab: "No saved tab has been used yet; give a host instead",
        name_control_chars: "The name cannot contain control characters",
        name_length: "The name must have 1 to 80 characters, without control characters",
        saved_session_invalid: "Invalid saved session",
        state_dir_in_use: "Another assh is already using this state directory",
        history_invalid: "Invalid history; the file was kept",
        tunnel_history_invalid: "Invalid tunnel history; the file was kept",
        tunnel_duplicate: "Duplicate tunnel in the history",
        agent_response_invalid: "Invalid response from the remote agent",
        ssh_no_stdout: "SSH has no stdout",
        ssh_output_too_long: "The server sent more than this client reads",
        ssh_no_stderr: "SSH has no stderr",
        ssh_no_stdin: "SSH has no stdin",
        remote_version_mismatch: "The existing remote binary does not match this client's version; use deploy explicitly to update it",
        server_no_os: "The server did not report its system",
        server_no_arch: "The server did not report its architecture",
        exe_dir_unavailable: "The executable's directory is unavailable",
        remote_version_newer: "The server has a newer ASSH than this computer; update this one: curl -fsSL https://assh.space/install.sh | sh",
        remote_version_unexpected: "Unexpected remote version after installation",
        host_invalid: "Invalid host",
        deploy_failed: "Deploy failed: check the binary's OS/architecture and the user's permissions",
        deploy_older: "The server has a newer assh than this binary: deploy never takes it back to an older version",
        home_unavailable: "The home directory is unavailable",
        file_name_invalid: "Invalid file name",
        regular_files_only: "Only regular files",
        upload_response_invalid: "Invalid upload response",
        upload_incomplete: "The upload did not arrive whole",
        upload_changed: "The file changed while it was being sent",
        upload_not_started: "The server did not start receiving the upload",
        browse_request_invalid: "Invalid file browser request",
        browse_reply_invalid: "Invalid reply from the server's file browser",
        download_failed: "Download failed",
        remote_check_interrupted: "The remote check was interrupted",
        terminal_keys_failed: "Could not read the keys typed in the terminal",
        ssh_input_closed: "SSH input closed",
        deploy_done: "Binary installed for the remote user, without sudo.",
        runtime_not_private: |a: &str| {
            format!("The runtime must be a private directory of the user: {a}")
        },
        agent_not_started: |a: &str| format!("The agent did not start; see {a}"),
        config_invalid: |a: &str| format!("Invalid configuration: {a}"),
        ssh_config_missing: |a: &str| format!("SSH config file not found: {a}"),
        tunnel_invalid: |a: &str| format!("Invalid tunnel or duplicate name: {a}"),
        ssh_include: |a: &str| format!("SSH Include: {a}"),
        ssh_line_invalid: |a: &str| format!("Invalid SSH line in {a}"),
        sessions_query_failed: |a: &str| format!("Querying the remote sessions failed: {a}"),
        remote_check_failed: |a: &str| format!("The remote check failed: {a}"),
        no_bundled_agent: |a: &str, b: &str| {
            format!("No bundled agent for {a}/{b}; provide a compatible binary with deploy")
        },
        client_without_agent: |a: &str, b: &str, c: &str| {
            format!(
                "This client has no bundled agent for {a}/{b}. Use the distributed binary or place {c} next to the executable"
            )
        },
        agent_update_directory: "The agent's destination on the server is a directory",
        agent_update_damaged: "The agent sent to the server arrived damaged",
        agent_update_broken: "The agent sent to the server does not run there",
        agent_update_raced: "Another computer updated the agent on the server meanwhile; connect again",
        auto_install_failed: |a: &str| format!("Automatic installation failed: {a}"),
        select_regular_file: |a: &str| format!("Select a regular file: {a}"),
        upload_failed: |a: &str| format!("Upload failed: {a}"),
        upload_stalled: |seconds: u64| {
            format!("The upload stopped: nothing arrived for {seconds} s")
        },
        upload_agent_outdated: |host: &str| {
            format!(
                "Outdated agent on the server: update it with `assh deploy {host} --binary FILE`"
            )
        },
        vault_damaged: "The vault file is damaged or is not an assh vault; it was kept as it is",
        vault_locked: "The saved state is locked",
        vault_too_large: "The saved state would be larger than assh can read back; nothing was changed",
        not_durable: "The change was saved, but it could not be made durable: a power loss now could undo it",
        vault_seal_failed: "Encryption failed",
        vault_kdf_out_of_range: "The vault asks for password-hashing parameters outside the accepted range",
        vault_kdf_failed: "Could not derive the key from the password",
        random_unavailable: "The system random number generator is unavailable",
        state_file_unreadable: |a: &str| format!("Not a readable regular file: {a}"),
        history_not_private: |a: &str| {
            format!("Not a private directory of this user, left untouched: {a}")
        },
        history_not_found: |n| {
            format!("There is no earlier state number {n}; run assh recover to list them")
        },
    },
    access: Access {
        intro: |min| {
            format!(
                "assh now asks for a password on every start and keeps saved tabs and tunnels encrypted with it.\nChoose one with at least {min} characters. It cannot be recovered: if it is forgotten, what it protects is lost."
            )
        },
        password: "Password: ",
        new_password: "New password: ",
        repeat_password: "Repeat the password: ",
        wrong: "Wrong password",
        mismatch: "The passwords do not match",
        too_short: |min| format!("Use at least {min} characters"),
        too_long: "The password is too long",
        repeated: "A password cannot be one character repeated",
        unprintable: "A password cannot contain tabs or other control characters",
        required: "A password is required: run assh in a terminal, or send the password as the first line of standard input",
        cancelled: "Cancelled",
        too_many_attempts: "Too many wrong passwords",
        changed: "Password changed",
    },
    lock: Lock {
        type_password: "Type your password. Nothing appears as you type.",
        type_password_short: "Password (hidden):",
        backup_title: "BACKUP",
        backup_reason: "A backup needs your password. Nothing appears as you type.",
        backup_short: "Backup password:",
        checking: "Checking…",
        discarding_title: "DROPPING A PASTE",
        discarding_reason: "A paste begun at the lock is dropped up to its end.",
        discarding_count: |size: &str| format!("{size} dropped"),
        discarding_wait: "Keys work again once the paste ends.",
    },
    backup: Backup {
        damaged: "The backup object is damaged or is not an assh backup; it was left as it is",
        compress_failed: "Could not compress the backup",
        too_large: "The backup would be larger than assh can read back; the one in the bucket was left as it is",
        endpoint_invalid: "Give a Cloudflare account id (32 hexadecimal digits) or an https:// endpoint URL without a path",
        bucket_invalid: "Invalid bucket name",
        account_invalid: "The bucket, object name, access key, secret and installation name must be filled in, without control characters",
        server_refused: |status| {
            format!(
                "The storage refused the request (HTTP {status}); check the bucket and the access key"
            )
        },
        server_no_version: "The storage sent the object without a version (ETag)",
        connection_failed: |a: &str| format!("Could not reach the storage: {a}"),
        missing: "The backup object this installation used is gone from the bucket. Run `assh backup sync --recreate` to start it again",
        rolled_back: |found, seen| {
            format!(
                "The backup in the bucket is version {found}, older than version {seen} this installation already saw: an old copy was put back. Run `assh backup sync --accept-older` to continue from it"
            )
        },
        not_ours: "The object in the bucket does not open with this installation's backup key: it is another backup, or it was re-keyed elsewhere. Run `assh backup setup` to join it with a password that opens it",
        contended: "Other installations kept writing to the backup; try again in a moment",
        not_configured: "No backup is configured. Run `assh backup setup`",
        interrupted: "The operation was interrupted",
        setup_intro: "The backup is sealed on this machine and stored as one object in a Cloudflare R2 bucket. Create an R2 API token with read and write access to that bucket.",
        ask_endpoint: "Cloudflare account id (or endpoint URL): ",
        ask_bucket: "Bucket: ",
        ask_object: |default| format!("Object name [{default}]: "),
        ask_access_key: "Access key id: ",
        ask_secret: "Secret access key: ",
        ask_label: |default| format!("Name of this installation [{default}]: "),
        ask_existing_password: "A backup already exists there. Password of an installation that opens it: ",
        enrolled_new: "No backup existed there: this installation starts it.",
        enrolled_joined: "Joined the existing backup: this installation's password now opens it too.",
        created: |files| format!("Backup created with {files} files"),
        pushed: |files| format!("Backup updated: {files} files in this installation's snapshot"),
        unchanged: "Backup already up to date",
        skipped: |path, reason| format!("  not included: {path} ({reason})"),
        skipped_outside_home: "outside the home directory; list it under [backup] include to allow it",
        skipped_outside_ssh: "named in ssh_config but outside ~/.ssh; list it under [backup] include to allow it",
        skipped_not_regular: "not a regular file",
        skipped_too_large: "larger than 1 MiB",
        skipped_limit: "the snapshot limit was reached",
        skipped_unresolvable: "only OpenSSH can tell where this IdentityFile points",
        skipped_unreadable: "missing or unreadable",
        status_place: |endpoint, bucket, object| format!("Backup: {bucket}/{object} at {endpoint}"),
        status_installation: |label| format!("This installation: {label}"),
        status_tls_post_quantum: "Transport: TLS 1.3, post-quantum key exchange (X25519MLKEM768)",
        status_tls_classical: "Transport: TLS 1.3, classical key exchange (X25519); the post-quantum handshake was refused",
        status_never: "Last backup: never",
        status_last_sync: |when| format!("Last backup: {when}"),
        status_absent: "The bucket holds no backup object yet",
        status_object: |bytes, generation, passwords| {
            format!(
                "In the bucket: {bytes} bytes, version {generation}, {passwords} enrolled passwords"
            )
        },
        status_row: |label, snapshots, files, when| {
            format!("  {label}: {snapshots} snapshots, latest {when} with {files} files")
        },
        rekeyed: "The backup has a new key. Only this installation's password opens it; run `assh backup setup` on the others to join again",
        password_changed_note: "The next backup replaces this installation's password in the backup too. If the old password may be known to someone else, also run `assh backup rekey`.",
        no_snapshot: "The backup has no such snapshot",
        installation_unknown: |name| format!("No installation in the backup is called {name}"),
        installation_ambiguous: |name| {
            format!("More than one installation matches {name}; use its full name")
        },
        restore_dir_exists: |dir| {
            format!(
                "Could not create {dir}: a restore only writes into a directory that does not exist yet"
            )
        },
        restore_parent_shared: |dir| {
            format!(
                "Other users can write to {dir}, so a restore there could be redirected; choose a directory of your own"
            )
        },
        restored: |label, when, files, dir| {
            format!("Snapshot of {label} from {when}: {files} files extracted to {dir}")
        },
        restored_file: |staged, original| format!("  {staged}  (was {original})"),
        restore_note: "Nothing outside that directory was changed. Move the files you want into place yourself; private keys need mode 600.",
        restored_tabs: |tabs, mirrors| {
            format!("Added {tabs} tabs and {mirrors} mirrors to this installation")
        },
        failed: |a: &str| format!("Backup failed: {a}"),
        skipped_count: |n| format!("({n} files not included; `assh backup sync` lists them)"),
        started: "Backing up…",
    },
    os: OsMessages {
        clipboard_no_files: "No files on the clipboard",
        clipboard_no_image: "No image on the clipboard",
        clipboard_no_image_data: "No image data on the clipboard",
        clipboard_no_text: "No text on the clipboard",
        url_invalid: "Invalid URL",
        clipboard_rejected_url: "The clipboard rejected the file URL",
        clipboard_rejected_image: "The clipboard rejected the image",
        clipboard_rejected_content: "The clipboard rejected the content",
        clipboard_rejected_png: "The clipboard rejected the PNG",
        upload_chown: "chown of the upload",
        upload_acl: "ACL of the upload",
        share_linux_only: "Upload sharing is available only on Linux",
        path_invalid: "Invalid path",
        clipboard_unsupported: "The clipboard is available on the macOS and Linux clients; use upload/download for files",
        clipboard_empty: "The clipboard has no text, file or image",
        clipboard_no_display: "No graphical clipboard here: run assh in a desktop session (X11, or Wayland with XWayland)",
        clipboard_timeout: "The program holding the clipboard did not hand it over in time",
        clipboard_too_large: "What is on the clipboard is too large to paste",
        not_ssh_owner: |a: &str| format!("{a} does not belong to the SSH user"),
        image_error: |a: &str| format!("Image: {a}"),
    },
    cli: Cli {
        about: "SSH workspace in Rust: resumable terminals and supervised tunnels",
        config: "TOML configuration (default: ~/.config/assh/config.toml)",
        state_dir: "State directory (default: ~/.local/state/assh)",
        lang: "Interface language: en or pt-BR (default: the saved choice, then the locale)",
        upload: "Sends a file over SSH and prints its new remote path",
        download: "Downloads a remote file to ~/Downloads/assh",
        agent: "Per-user remote agent: starts automatically when a session attaches",
        deploy: "Transfers the binary compatible with the server, without sudo",
        connect: "Terminal with direct protocol pass-through, with no emulation in between",
        connect_last: "Opens the tab used most recently instead of a host",
        file: "Binary transfer over SSH, without scp/sftp on the server",
        dashboard: "Opens the dashboard (also the default action)",
        no_restore: "Opens the history without reconnecting saved sessions automatically",
        hosts: "Lists literal ssh_config aliases, without connecting",
        check: "Validates the configuration, host discovery and OpenSSH availability",
        init: "Creates an example configuration; never overwrites files",
        supervise: "Supervises tunnels only, without the TUI. Use it with a service manager",
        password: "Changes the access password",
        recover: "Lists the saved states kept before tabs or mirrors were removed, or adds back those of one",
        recover_number: "The state whose missing tabs and mirrors to add back",
        recover_no_vault: "This installation has no password yet, so there is nothing to recover",
        recover_none: "No earlier state is kept: nothing was removed since the password was last set",
        recover_entry: |number, when: &str, tabs, mirrors| {
            format!("{number}  {when}  {tabs} tabs, {mirrors} mirrors")
        },
        recover_hint: "assh recover NUMBER adds back the tabs and mirrors of that state that are missing now; nothing saved is removed or changed",
        recover_done: |tabs, mirrors| format!("Added back {tabs} tabs and {mirrors} mirrors"),
        backup: "Encrypted backup of this installation to Cloudflare R2",
        backup_setup: "Connects this installation to a backup: starts a new one, or joins the one already stored there with a password that opens it",
        backup_sync: "Backs up now",
        backup_status: "Shows where the backup is and what it holds",
        backup_rekey: "Replaces the backup key; only this installation's password stays enrolled until the others join again",
        recreate: "Starts a new backup object when the previous one is gone",
        accept_older: "Accepts a backup object older than the last one seen",
        backup_restore: "Extracts a snapshot into a new directory, without replacing anything",
        restore_from: "The installation to restore, by its name (default: the one that backed up last)",
        restore_snapshot: "How far back: 1 is the newest snapshot",
        restore_to: "The directory to create (default: ~/assh-restore-TIME)",
        restore_tabs: "Also adds the snapshot's tabs and mirrors to this installation",
        help_command: "Print this message or the help of the given subcommand(s)",
        help_flag: "Print help",
        version_flag: "Print version",
        usage: "Usage:",
        commands: "Commands",
        arguments: "Arguments",
        options: "Options",
        unknown_command: |name: &str| format!("Unknown command: {name}"),
        lang_unsupported: |value: &str, available: &str| {
            format!("unsupported language '{value}' (available: {available})")
        },
        config_not_found: |path: &str| format!("Configuration file not found: {path}"),
        config_create_failed: |path: &str| {
            format!("Could not create {path} (existing files are kept)")
        },
        config_created: |path: &str| {
            format!("Configuration created at {path}. Edit the aliases before enabling tunnels.")
        },
        openssh_missing: "OpenSSH was not found on PATH",
        ssh_version_failed: "ssh -V failed",
        check_summary: |aliases, tunnels| {
            format!("Configuration is valid · {aliases} aliases · {tunnels} tunnels")
        },
        check_ssh_config: |path: &str| format!("SSH config: {path}"),
        check_no_network: "No network connection was made. The assh binary must be available on the server.",
    },
};
