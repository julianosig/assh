//! Command-line interface: argument definitions and dispatch to each mode.
use crate::{
    access, agent, backup,
    config::{self, Config},
    i18n::{self, Lang, Text},
    remote::{ssh, transfer},
    state,
    terminal::async_io,
    tunnel, ui,
};
use anyhow::{Context, Result, bail};
use clap::{Arg, ArgAction, Command, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The English texts here document the code; what a user reads comes from
/// the catalog through [`localized`], and a test keeps the two identical.
#[derive(Parser)]
#[command(
    version,
    about = "SSH workspace in Rust: resumable terminals and supervised tunnels"
)]
struct Cli {
    /// TOML configuration (default: ~/.config/assh/config.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// State directory (default: ~/.local/state/assh).
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,
    /// Interface language: en or pt-BR (default: the saved choice, then the locale).
    #[arg(long, global = true, value_name = "LANG", value_parser = parse_lang)]
    lang: Option<Lang>,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Sends a file over SSH and prints its new remote path.
    Upload { host: String, path: PathBuf },
    /// Downloads a remote file to ~/Downloads/assh.
    Download { host: String, path: String },
    /// Per-user remote agent: starts automatically when a session attaches.
    Agent {
        #[arg(long, global = true)]
        runtime: Option<PathBuf>,
        #[command(subcommand)]
        action: AgentAction,
    },
    /// Transfers the binary compatible with the server, without sudo.
    Deploy {
        host: String,
        #[arg(long)]
        binary: PathBuf,
    },
    /// Terminal with direct protocol pass-through, with no emulation in between.
    #[command(visible_alias = "c")]
    Connect {
        #[arg(required_unless_present = "last")]
        host: Option<String>,
        #[arg(long, conflicts_with = "last")]
        name: Option<String>,
        /// Opens the tab used most recently instead of a host
        #[arg(long, conflicts_with = "host")]
        last: bool,
    },
    /// Binary transfer over SSH, without scp/sftp on the server.
    File {
        #[command(subcommand)]
        action: FileAction,
    },
    /// Opens the dashboard (also the default action).
    Dashboard {
        /// Opens the history without reconnecting saved sessions automatically.
        #[arg(long)]
        no_restore: bool,
    },
    /// Lists literal ssh_config aliases, without connecting.
    Hosts,
    /// Validates the configuration, host discovery and OpenSSH availability.
    Check,
    /// Creates an example configuration; never overwrites files.
    Init,
    /// Supervises tunnels only, without the TUI. Use it with a service manager.
    Supervise,
    /// Changes the access password.
    Password,
    /// Lists the saved states kept before tabs or mirrors were removed, or adds back those of one.
    Recover {
        /// The state whose missing tabs and mirrors to add back.
        number: Option<u64>,
    },
    /// Encrypted backup of this installation to Cloudflare R2.
    Backup {
        #[command(subcommand)]
        action: backup::command::Action,
    },
}

#[derive(Subcommand)]
enum AgentAction {
    Serve,
    Attach {
        name: String,
    },
    Metrics,
    List,
    Kill {
        name: String,
    },
    // The server's folders, for the file browser of session `name`.
    Browse {
        name: String,
    },
    // The browser itself, as the user `browse` made it, between agents only.
    #[command(hide = true)]
    BrowseHere {
        #[arg(long)]
        home: PathBuf,
        // The processes whose working folders to start in, best first.
        #[arg(long)]
        start: Vec<u32>,
    },
}

#[derive(Subcommand)]
enum FileAction {
    Put {
        // The size the client sends: progress is reported on stderr, and
        // any other length is refused. Between client and agent only.
        #[arg(long, hide = true)]
        size: Option<u64>,
        // The tab the upload is for: its foreground user, after `su` or
        // `sudo` another one, must be able to read it. Between client and
        // agent only, as is the agent's runtime directory that finds it.
        #[arg(long, hide = true)]
        session: Option<String>,
        #[arg(long, hide = true, requires = "session")]
        runtime: Option<PathBuf>,
        name: String,
    },
    Get {
        path: PathBuf,
    },
}

fn parse_lang(value: &str) -> Result<Lang, String> {
    Lang::parse(value).ok_or_else(|| {
        let available: Vec<_> = Lang::ALL.iter().map(|lang| lang.code()).collect();
        (i18n::t().cli.lang_unsupported)(value, &available.join(", "))
    })
}

/// The help layout Clap uses by default, with a translated usage heading in
/// Clap's heading style.
fn help_template(usage: &str) -> String {
    format!(
        "{{before-help}}{{about-with-newline}}\n\x1b[1m\x1b[4m{usage}\x1b[0m {{usage}}\n\n{{all-args}}{{after-help}}"
    )
}

/// Translates the headings of `command` and of everything below it.
fn localize_headings(mut command: Command, text: &'static Text) -> Command {
    let c = &text.cli;
    let arguments: Vec<_> = command
        .get_arguments()
        .map(|arg| (arg.get_id().clone(), arg.is_positional()))
        .collect();
    for (id, positional) in arguments {
        let heading = if positional { c.arguments } else { c.options };
        command = command.mut_arg(id, |arg| arg.help_heading(heading));
    }
    let subcommands: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect();
    for name in subcommands {
        command = command.mut_subcommand(name, |sub| localize_headings(sub, text));
    }
    command
        .help_template(help_template(c.usage))
        .subcommand_help_heading(c.commands)
}

/// The command definition with every help text taken from `text`.
///
/// Clap generates its help and version flags and its `help` subcommand with
/// fixed English descriptions, so they are replaced by equivalents that the
/// catalog describes. Clap's own parse errors remain in English.
fn localized(text: &'static Text) -> Command {
    let c = &text.cli;
    let command = Cli::command()
        .about(c.about)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .mut_arg("config", |arg| arg.help(c.config))
        .mut_arg("state_dir", |arg| arg.help(c.state_dir))
        .mut_arg("lang", |arg| arg.help(c.lang))
        .mut_subcommand("upload", |sub| sub.about(c.upload))
        .mut_subcommand("download", |sub| sub.about(c.download))
        .mut_subcommand("agent", |sub| sub.about(c.agent))
        .mut_subcommand("deploy", |sub| sub.about(c.deploy))
        .mut_subcommand("connect", |sub| {
            sub.about(c.connect)
                .mut_arg("last", |arg| arg.help(c.connect_last))
        })
        .mut_subcommand("file", |sub| sub.about(c.file))
        .mut_subcommand("dashboard", |sub| {
            sub.about(c.dashboard)
                .mut_arg("no_restore", |arg| arg.help(c.no_restore))
        })
        .mut_subcommand("hosts", |sub| sub.about(c.hosts))
        .mut_subcommand("check", |sub| sub.about(c.check))
        .mut_subcommand("init", |sub| sub.about(c.init))
        .mut_subcommand("supervise", |sub| sub.about(c.supervise))
        .mut_subcommand("password", |sub| sub.about(c.password))
        .mut_subcommand("recover", |sub| {
            sub.about(c.recover)
                .mut_arg("number", |arg| arg.help(c.recover_number))
        })
        .mut_subcommand("backup", |sub| {
            sub.about(c.backup)
                .mut_subcommand("setup", |sub| sub.about(c.backup_setup))
                .mut_subcommand("sync", |sub| {
                    sub.about(c.backup_sync)
                        .mut_arg("recreate", |arg| arg.help(c.recreate))
                        .mut_arg("accept_older", |arg| arg.help(c.accept_older))
                })
                .mut_subcommand("status", |sub| sub.about(c.backup_status))
                .mut_subcommand("rekey", |sub| sub.about(c.backup_rekey))
                .mut_subcommand("restore", |sub| {
                    sub.about(c.backup_restore)
                        .mut_arg("from", |arg| arg.help(c.restore_from))
                        .mut_arg("snapshot", |arg| arg.help(c.restore_snapshot))
                        .mut_arg("to", |arg| arg.help(c.restore_to))
                        .mut_arg("tabs", |arg| arg.help(c.restore_tabs))
                        .mut_arg("accept_older", |arg| arg.help(c.accept_older))
                })
        })
        .subcommand(help_subcommand().about(c.help_command))
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .global(true)
                .action(ArgAction::Help)
                .help(c.help_flag),
        )
        .arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(c.version_flag),
        );
    localize_headings(command, text)
}

/// `assh help [COMMAND]...`, in place of the one Clap would generate.
fn help_subcommand() -> Command {
    Command::new("help").arg(
        Arg::new("command")
            .value_name("COMMAND")
            .action(ArgAction::Append),
    )
}

/// Prints the help of the subcommand named by `path`, as `assh help` does.
fn print_help(text: &'static Text, path: &[String]) -> Result<()> {
    let mut command = localized(text);
    command.build();
    let mut target = &mut command;
    for name in path {
        target = target
            .find_subcommand_mut(name)
            // The name comes from the command line: show it without the
            // control characters a terminal would act on.
            .with_context(|| (text.cli.unknown_command)(&ssh::safe_text(name)))?;
    }
    target.print_help()?;
    Ok(())
}

/// What the arguments say before anything is read from disk.
#[derive(Debug, Default, PartialEq, Eq)]
struct Probe {
    lang: Option<Lang>,
    state_dir: Option<PathBuf>,
    /// The `agent` and `file` modes run on the server and print the version
    /// probe: neither may depend on the client's saved preferences.
    reads_preferences: bool,
}

/// A first pass over the arguments, with the same grammar as the real parse
/// but tolerant of errors and free of side effects: help, version and
/// mistakes are left for the real parse to report in the right language.
fn probe(args: &[OsString]) -> Probe {
    let tolerant = Cli::command()
        .ignore_errors(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .subcommand(help_subcommand())
        // Counted, because the real parse accepts these flags repeated.
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .global(true)
                .action(ArgAction::Count),
        )
        .arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Count),
        );
    // Help is printed as soon as the real parse meets its flag, even when a
    // mistake follows, while the tolerant parse stops at the mistake. A plain
    // scan recovers the options it did not reach.
    let scanned_lang = scan_option(args, "--lang")
        .and_then(|value| value.to_str())
        .and_then(Lang::parse);
    let scanned_state_dir = scan_option(args, "--state-dir").map(PathBuf::from);
    let Ok(matches) = tolerant.try_get_matches_from(args) else {
        return Probe {
            lang: scanned_lang,
            state_dir: scanned_state_dir,
            reads_preferences: true,
        };
    };
    // A value given after a subcommand is stored at that level.
    let mut level = &matches;
    let mut lang = None;
    let mut state_dir = None;
    loop {
        // `try_get_one`: with errors ignored, a rejected value is not a `Lang`.
        if let Ok(Some(value)) = level.try_get_one::<Lang>("lang") {
            lang = Some(*value);
        }
        if let Ok(Some(value)) = level.try_get_one::<PathBuf>("state_dir") {
            state_dir = Some(value.clone());
        }
        match level.subcommand() {
            Some((_, sub)) => level = sub,
            None => break,
        }
    }
    let remote = matches!(matches.subcommand_name(), Some("agent" | "file"));
    let version = version_runs(args);
    Probe {
        lang: lang.or(scanned_lang),
        state_dir: state_dir.or(scanned_state_dir),
        reads_preferences: !remote && !version,
    }
}

/// Whether the arguments ask for the version before they ask for help:
/// whichever flag the parser meets first is the one that runs.
fn version_runs(args: &[OsString]) -> bool {
    for arg in args.iter().skip(1).filter_map(|arg| arg.to_str()) {
        match arg {
            "--" => break,
            "--version" => return true,
            "--help" => return false,
            // assh has no other short options, so this is a cluster of flags.
            _ if arg.starts_with('-') && !arg.starts_with("--") => {
                match arg.chars().find(|c| matches!(c, 'h' | 'V')) {
                    Some('V') => return true,
                    Some(_) => return false,
                    None => {}
                }
            }
            _ => {}
        }
    }
    false
}

/// The last value given to the long option `name`, as `--name value` or
/// `--name=value`, among the arguments before a `--` separator.
fn scan_option<'a>(args: &'a [OsString], name: &str) -> Option<&'a std::ffi::OsStr> {
    let mut found = None;
    let mut rest = args.iter().skip(1);
    while let Some(arg) = rest.next() {
        if arg == "--" {
            break;
        }
        if arg == name {
            // The separator ends the options even where a value is missing.
            match rest.next() {
                Some(value) if value != "--" => found = Some(value.as_os_str()),
                _ => break,
            }
        } else if let Some(value) = arg
            .to_str()
            .and_then(|text| text.strip_prefix(name)?.strip_prefix('='))
        {
            // The value is UTF-8 here, so it is a suffix of the argument.
            let start = arg.len() - value.len();
            found = Some(std::ffi::OsStr::new(&arg.to_str()?[start..]));
        }
    }
    found
}

/// The language for this run, in order of precedence: `--lang`, `ASSH_LANG`,
/// the choice saved from the dashboard, the POSIX locale, English.
fn startup_language(
    probe: &Probe,
    env: impl Fn(&str) -> Option<String>,
    saved: impl FnOnce() -> Option<Lang>,
) -> Lang {
    probe
        .lang
        .or_else(|| i18n::explicit_env(&env))
        .or_else(|| probe.reads_preferences.then(saved).flatten())
        .or_else(|| i18n::locale(&env))
        .unwrap_or(Lang::En)
}

fn default_state_dir(home: &Path) -> PathBuf {
    home.join(".local/state/assh")
}

/// Parses the process arguments and runs the selected mode to completion.
pub async fn run() -> Result<()> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let probe = probe(&args);
    // The saved choice is read from disk, so the decision runs off the runtime.
    let lang = tokio::task::spawn_blocking(move || {
        startup_language(
            &probe,
            |name| std::env::var(name).ok(),
            || {
                let dir = probe
                    .state_dir
                    .clone()
                    .or_else(|| dirs::home_dir().map(|home| default_state_dir(&home)))?;
                state::saved_language(&dir)
            },
        )
    })
    .await?;
    i18n::set(lang);
    let text = i18n::t();
    let matches = localized(text).get_matches_from(&args);
    if let Some(("help", sub)) = matches.subcommand() {
        let path: Vec<String> = sub
            .get_many::<String>("command")
            .map(|names| names.cloned().collect())
            .unwrap_or_default();
        return print_help(text, &path);
    }
    let cli = Cli::from_arg_matches(&matches)?;
    // Remote modes do not load user SSH config or start the local dashboard.
    let command = match cli.command {
        Some(Action::Agent { runtime, action }) => return run_agent(runtime, action),
        Some(Action::File { action }) => {
            return match action {
                // Blocking copies of stdin and stdout, off the runtime.
                FileAction::Put {
                    size,
                    session,
                    runtime,
                    name,
                } => {
                    let tab = session.map(|session| (runtime, session));
                    tokio::task::spawn_blocking(move || transfer::receive(&name, size, tab)).await?
                }
                FileAction::Get { path } => {
                    tokio::task::spawn_blocking(move || transfer::send(&path)).await?
                }
            };
        }
        command => command,
    };
    let home = dirs::home_dir().context(text.msg.home_unavailable)?;
    let explicit_config = cli.config.is_some();
    let path = cli
        .config
        .unwrap_or_else(|| home.join(".config/assh/config.toml"));
    if matches!(command, Some(Action::Init)) {
        return init(&path);
    }
    // The password belongs to the state directory, not to the configuration:
    // changing it must work even when config.toml no longer loads.
    if matches!(command, Some(Action::Password)) {
        let state_dir = cli
            .state_dir
            .clone()
            .unwrap_or_else(|| default_state_dir(&home));
        return access::change(&state::Store::open(&state_dir)?).await;
    }
    if let Some(&Action::Recover { number }) = command.as_ref() {
        let state_dir = cli
            .state_dir
            .clone()
            .unwrap_or_else(|| default_state_dir(&home));
        return recover(&state::Store::open(&state_dir)?, number).await;
    }
    // The backup is what restores a machine whose configuration is gone,
    // so its commands do not depend on that configuration loading.
    let state_dir = cli.state_dir.unwrap_or_else(|| default_state_dir(&home));
    let paths = backup::command::context(&home, state_dir, Some(&path));
    let command = match command {
        Some(Action::Backup { action }) => return backup::command::run(action, paths).await,
        command => command,
    };
    if explicit_config && !path.is_file() {
        bail!((text.cli.config_not_found)(&path.display().to_string()));
    }
    let config = Config::load(&path)?;
    let hosts = config::discover_hosts(&config.ssh_config)?;
    match command {
        Some(Action::Upload { host, path }) => {
            println!(
                "{}",
                transfer::upload(&config, &host, None, &path, None).await?
            );
        }
        Some(Action::Download { host, path }) => {
            println!(
                "{}",
                transfer::download(&config, &host, &path).await?.display()
            );
        }
        Some(Action::Deploy { host, binary }) => transfer::deploy(&config, &host, &binary)?,
        Some(Action::Hosts) => {
            for host in hosts {
                println!("{host}");
            }
        }
        Some(Action::Check) => check(&config, &hosts)?,
        command => workspace(config, hosts, paths, command).await?,
    }
    Ok(())
}

fn run_agent(runtime: Option<PathBuf>, action: AgentAction) -> Result<()> {
    if let AgentAction::Metrics = action {
        // Needs no runtime directory and must not create one. It sleeps
        // between samples, so it runs where blocking is allowed; a stdout
        // nobody drains cannot keep it alive past its lifetime.
        if cfg!(target_os = "linux") {
            std::thread::spawn(|| {
                std::thread::sleep(crate::metrics::LIFETIME);
                std::process::exit(0);
            });
        }
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        return tokio::task::block_in_place(|| {
            crate::metrics::stream(&mut std::io::stdout().lock(), &home)
        });
    }
    if let AgentAction::BrowseHere { home, start } = action {
        // As another user than the agent's: no runtime directory of its own.
        return tokio::task::block_in_place(|| crate::remote::runas::browse_here(&home, &start));
    }
    let dir = agent::runtime(runtime)?;
    match action {
        AgentAction::Serve => agent::serve(&dir),
        AgentAction::Attach { name } => agent::attach(&dir, name),
        AgentAction::Metrics => Ok(()),
        AgentAction::List => agent::query(&dir, b'l', ""),
        AgentAction::Kill { name } => agent::query(&dir, b'k', &name),
        AgentAction::Browse { name } => {
            if !agent::valid_name(&name) {
                bail!(i18n::t().msg.session_name_invalid);
            }
            // Reads its input, the filesystem and sudo as they come, where
            // blocking is allowed.
            tokio::task::block_in_place(|| crate::remote::runas::browse(&dir, &name))
        }
        AgentAction::BrowseHere { .. } => Ok(()),
    }
}

/// Writes the example configuration, refusing to replace an existing file.
fn init(path: &Path) -> Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| (i18n::t().cli.config_create_failed)(&path.display().to_string()))?;
    file.write_all(include_bytes!("../config.example.toml"))?;
    println!(
        "{}",
        (i18n::t().cli.config_created)(&path.display().to_string())
    );
    Ok(())
}

/// Reports the local setup without opening any network connection.
fn check(config: &Config, hosts: &[String]) -> Result<()> {
    let output = std::process::Command::new("ssh")
        .arg("-V")
        .output()
        .context(i18n::t().cli.openssh_missing)?;
    if !output.status.success() {
        bail!(i18n::t().cli.ssh_version_failed);
    }
    println!("{}", String::from_utf8_lossy(&output.stderr).trim());
    println!(
        "{}",
        (i18n::t().cli.check_summary)(hosts.len(), config.tunnels.len())
    );
    println!(
        "{}",
        (i18n::t().cli.check_ssh_config)(&config.ssh_config.display().to_string())
    );
    println!("{}", i18n::t().cli.check_no_network);
    Ok(())
}

/// Lists the earlier states the history keeps, or adds back the missing
/// tabs and mirrors of one. Like the password, it belongs to the state
/// directory and works without the configuration.
async fn recover(store: &state::Store, number: Option<u64>) -> Result<()> {
    let text = &i18n::t().cli;
    // Unlocking would otherwise choose a first password, whose key opens
    // none of the copies.
    if store.vault().is_none() {
        bail!(text.recover_no_vault);
    }
    access::unlock(store).await?;
    if let Some(number) = number {
        let (tabs, mirrors) = tokio::task::block_in_place(|| store.recover(number))?;
        println!("{}", (text.recover_done)(tabs, mirrors));
        return Ok(());
    }
    let earlier = tokio::task::block_in_place(|| store.history())?;
    if earlier.is_empty() {
        println!("{}", text.recover_none);
        return Ok(());
    }
    for state in &earlier {
        let when = state
            .saved_at
            .and_then(|time| jiff::Timestamp::try_from(time).ok())
            .map_or_else(|| "?".into(), |time| time.to_string());
        println!(
            "{}",
            (text.recover_entry)(
                state.number,
                &when,
                state.sessions.len(),
                state.tunnels.len()
            )
        );
        for session in &state.sessions {
            println!("    {}  {}", session.host, session.display_title());
        }
    }
    println!("{}", text.recover_hint);
    Ok(())
}

/// Runs the modes that own the state directory: the dashboard, a direct
/// connection, or the headless tunnel supervisor.
async fn workspace(
    config: Config,
    hosts: Vec<String>,
    paths: backup::command::Paths,
    command: Option<Action>,
) -> Result<()> {
    let store = state::Store::open(&paths.state_dir)?;
    // Nothing saved can be read, and nothing starts, before the password.
    let local = access::unlock(&store).await?;
    let running = Arc::new(AtomicBool::new(true));
    let signal = running.clone();
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    // Closing the terminal window hangs up: end as on a quit, so what is
    // saved on the way out is saved.
    let mut hangup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
    let _signals = async_io::Task(tokio::spawn(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
            _ = hangup.recv() => {},
        }
        signal.store(false, Ordering::Relaxed);
        async_io::changed();
    }));
    let mut tunnels: Vec<_> = config
        .tunnels
        .iter()
        .cloned()
        .map(tunnel::ManagedTunnel::new)
        .collect();
    tunnels.extend(
        store
            .load_tunnels()?
            .into_iter()
            .map(tunnel::ManagedTunnel::mirror),
    );
    if matches!(command, Some(Action::Supervise)) {
        // Entering the password is what allows a backup, here as well.
        let mut backup = backup::Background::default();
        if store.has_backup() {
            let job = backup::Job::new(&store, &paths, local, Default::default())?;
            backup.start(move || backup::run(job));
        }
        return supervise(&config, &mut tunnels, &store, &running, backup).await;
    }
    let restore =
        config.restore_sessions && !matches!(command, Some(Action::Dashboard { no_restore: true }));
    let initial = initial_session(command, &store)?;
    let unlocked = ui::Unlocked {
        store,
        local,
        paths,
    };
    ui::run(config, hosts, tunnels, unlocked, restore, running, initial).await
}

/// Keeps tunnels alive without a TUI, printing each status change once.
async fn supervise(
    config: &Config,
    tunnels: &mut [tunnel::ManagedTunnel],
    store: &state::Store,
    running: &AtomicBool,
    mut backup: backup::Background,
) -> Result<()> {
    let text = i18n::t();
    // Changes are detected on the states themselves, never on their text.
    let mut last = vec![];
    while running.load(Ordering::Relaxed) {
        if let Some(result) = backup.poll()
            && let Some(notice) = backup::finish(store, result)
        {
            println!("{notice}");
        }
        tunnel::tick_all(config, tunnels, store)?;
        let snapshot: Vec<_> = tunnels
            .iter()
            .map(|t| (t.state.clone(), t.last_error.clone()))
            .collect();
        if snapshot != last {
            for (tunnel, (state, error)) in tunnels.iter().zip(&snapshot) {
                println!(
                    "{}: {} · {}",
                    ssh::safe_text(&tunnel.spec.name),
                    state.text(text),
                    error.as_ref().map(|e| e.text(text)).unwrap_or_default()
                );
            }
            last = snapshot;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// The session `assh connect` opens on startup; unnamed sessions get a unique
/// name, and `--last` reopens the saved tab used most recently.
fn initial_session(
    command: Option<Action>,
    store: &state::Store,
) -> Result<Option<state::SavedSession>> {
    let Some(Action::Connect { host, name, last }) = command else {
        return Ok(None);
    };
    if last {
        // It reads the preferences file, which blocks.
        let last = tokio::task::block_in_place(|| store.last())?;
        return Ok(Some(last.context(i18n::t().msg.no_last_tab)?));
    }
    // Clap requires a host unless `--last` is given.
    let host = host.context(i18n::t().msg.no_last_tab)?;
    let name = name.unwrap_or_else(|| {
        format!(
            "assh-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )
    });
    let saved = state::SavedSession {
        host,
        name,
        title: None,
    };
    saved.validate()?;
    Ok(Some(saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }
    fn help(mut command: Command, path: &[&str]) -> String {
        command.build();
        let mut target = &mut command;
        for name in path {
            target = target.find_subcommand_mut(name).unwrap();
        }
        target.render_help().to_string()
    }

    #[test]
    fn command_definition_is_consistent() {
        Cli::command().debug_assert();
        for lang in Lang::ALL {
            localized(lang.text()).debug_assert();
        }
    }

    #[test]
    fn english_catalog_matches_the_documented_help() {
        // The doc comments on `Cli` and `Action` are what Clap would show on
        // its own; the catalog must say the same, in the same layout. Only
        // commands without subcommands compare equal below the root: Clap
        // would add a `help` subcommand to the others, and assh offers
        // `assh help <command>...` at the root instead.
        for path in [&[][..], &["dashboard"], &["connect"], &["upload"]] {
            assert_eq!(
                help(localized(Lang::En.text()), path),
                help(Cli::command(), path),
                "{path:?}"
            );
        }
    }

    #[test]
    fn help_is_fully_translated() {
        let root = help(localized(Lang::PtBr.text()), &[]);
        for expected in [
            "SSH workspace em Rust",
            "Uso:",
            "Comandos:",
            "Opções:",
            "Mostra a ajuda",
            "Mostra a versão",
            "Mostra esta mensagem",
            "Idioma da interface",
        ] {
            assert!(root.contains(expected), "{expected:?} in\n{root}");
        }
        let nested = help(localized(Lang::PtBr.text()), &["dashboard"]);
        assert!(
            nested.contains("Abre o histórico sem reconectar"),
            "{nested}"
        );
        let connect = help(localized(Lang::PtBr.text()), &["connect"]);
        assert!(connect.contains("Argumentos:"), "{connect}");
        for text in [&root, &nested, &connect] {
            for english in ["Usage:", "Commands:", "Options:", "Arguments:", "Print "] {
                assert!(!text.contains(english), "{english:?} in\n{text}");
            }
        }
    }

    #[test]
    fn help_of_an_unknown_subcommand_is_an_error() {
        let error = print_help(Lang::En.text(), &["nope".into()]).unwrap_err();
        assert_eq!(error.to_string(), "Unknown command: nope");
        // An escape sequence in the name is not passed on to the terminal.
        let error = print_help(Lang::En.text(), &["\x1b[31mred\x07".into()]).unwrap_err();
        assert_eq!(error.to_string(), "Unknown command: [31mred");
    }

    #[test]
    fn probe_reads_the_language_wherever_it_is_given() {
        for list in [
            &["assh", "--lang", "pt-BR"][..],
            &["assh", "--lang=pt-BR", "hosts"],
            &["assh", "hosts", "--lang", "pt-BR"],
            &["assh", "agent", "--lang=pt_BR.UTF-8", "list"],
            &["assh", "--lang", "pt-BR", "--help"],
            &["assh", "connect", "--lang", "pt-BR"],
            &["assh", "help", "connect", "--lang", "pt-BR"],
            &["assh", "-hh", "--lang", "pt-BR"],
            &["assh", "--help", "-h", "--lang=pt-BR"],
            // Help wins before the mistake is reached; the language after
            // it must still be honoured.
            &["assh", "--help", "--bogus", "--lang", "pt-BR"],
            &["assh", "--help", "--bogus", "--lang=pt-BR"],
            &["assh", "hosts", "--help", "extra", "--lang", "pt-BR"],
        ] {
            assert_eq!(probe(&args(list)).lang, Some(Lang::PtBr), "{list:?}");
        }
        for list in [
            &["assh"][..],
            &["assh", "--lang", "xx"],
            &["assh", "--", "--lang", "pt-BR"],
            &["assh", "upload", "--lang"],
            &["assh", "--bogus", "--", "--lang", "pt-BR"],
            &["assh", "--help", "--lang", "--", "--lang", "pt-BR"],
            &["assh", "--language", "pt-BR"],
        ] {
            assert_eq!(probe(&args(list)).lang, None, "{list:?}");
        }
        assert_eq!(
            probe(&args(&["assh", "hosts", "--state-dir", "/tmp/s"])).state_dir,
            Some(PathBuf::from("/tmp/s"))
        );
        assert_eq!(
            probe(&args(&["assh", "--state-dir=/tmp/s"])).state_dir,
            Some(PathBuf::from("/tmp/s"))
        );
        assert_eq!(
            probe(&args(&[
                "assh",
                "--help",
                "--bogus",
                "--state-dir",
                "/tmp/s"
            ]))
            .state_dir,
            Some(PathBuf::from("/tmp/s"))
        );
    }

    #[test]
    fn probe_tells_remote_modes_and_the_version_probe_from_local_use() {
        for list in [
            &["assh"][..],
            &["assh", "--help"],
            &["assh", "dashboard"],
            // `file` and `agent` are option or argument values here.
            &["assh", "--config", "file", "--help"],
            &["assh", "connect", "agent", "--help"],
            &["assh", "upload", "agent", "file"],
            &["assh", "--bogus"],
            // Help comes first, so help is what runs.
            &["assh", "--help", "--version"],
            &["assh", "-hV"],
        ] {
            assert!(probe(&args(list)).reads_preferences, "{list:?}");
        }
        for list in [
            &["assh", "agent", "list"][..],
            &["assh", "agent", "--runtime", "/tmp/r", "serve"],
            &["assh", "file", "put", "name"],
            &["assh", "file", "put", "--size", "3", "--", "-name"],
            &["assh", "--config", "x", "file", "get", "path"],
            &["assh", "--version"],
            &["assh", "-V"],
            &["assh", "-VV"],
            &["assh", "--version", "--help"],
            &["assh", "-Vh"],
        ] {
            assert!(!probe(&args(list)).reads_preferences, "{list:?}");
        }
    }

    #[test]
    fn language_precedence_is_flag_env_saved_locale_english() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_string())
            }
        };
        let local = |lang| Probe {
            lang,
            state_dir: None,
            reads_preferences: true,
        };
        let pt = || Some(Lang::PtBr);
        let en = || Some(Lang::En);
        // The flag beats everything.
        assert_eq!(
            startup_language(&local(Some(Lang::En)), env(&[("ASSH_LANG", "pt-BR")]), pt),
            Lang::En
        );
        // The explicit variable beats the saved choice and the locale.
        assert_eq!(
            startup_language(
                &local(None),
                env(&[("ASSH_LANG", "pt-BR"), ("LANG", "en_US.UTF-8")]),
                en
            ),
            Lang::PtBr
        );
        // The saved choice beats the locale.
        assert_eq!(
            startup_language(&local(None), env(&[("LANG", "en_US.UTF-8")]), pt),
            Lang::PtBr
        );
        // Then the locale, then English.
        assert_eq!(
            startup_language(&local(None), env(&[("LANG", "pt_BR.UTF-8")]), || None),
            Lang::PtBr
        );
        assert_eq!(startup_language(&local(None), env(&[]), || None), Lang::En);
        // Remote modes and the version probe never look at saved preferences.
        let remote = Probe {
            lang: None,
            state_dir: None,
            reads_preferences: false,
        };
        assert_eq!(
            startup_language(&remote, env(&[]), || panic!("must not be read")),
            Lang::En
        );
    }

    #[test]
    fn c_is_a_short_name_for_connect() {
        for lang in Lang::ALL {
            let matches = localized(lang.text())
                .try_get_matches_from(args(&["assh", "c", "devbox", "--name", "work"]))
                .unwrap();
            let (name, sub) = matches.subcommand().unwrap();
            assert_eq!(name, "connect");
            assert_eq!(sub.get_one::<String>("host").unwrap(), "devbox");
            // `assh help c` shows the help of connect.
            assert_eq!(
                help(localized(lang.text()), &["c"]),
                help(localized(lang.text()), &["connect"])
            );
        }
        let cli = Cli::try_parse_from(args(&["assh", "c", "devbox"])).unwrap();
        assert!(
            matches!(cli.command, Some(Action::Connect { host: Some(host), .. }) if host == "devbox")
        );
    }

    #[test]
    fn last_replaces_the_host_and_the_name() {
        let parse = |list: &[&str]| Cli::try_parse_from(args(list)).map(|cli| cli.command);
        assert!(matches!(
            parse(&["assh", "c", "--last"]).unwrap(),
            Some(Action::Connect {
                host: None,
                name: None,
                last: true
            })
        ));
        assert!(parse(&["assh", "c"]).is_err());
        assert!(parse(&["assh", "c", "devbox", "--last"]).is_err());
        assert!(parse(&["assh", "c", "--last", "--name", "work"]).is_err());
        for lang in Lang::ALL {
            let help = help(localized(lang.text()), &["c"]);
            assert!(help.contains(lang.text().cli.connect_last), "{help}");
        }
    }
    #[test]
    fn last_opens_the_tab_used_most_recently() {
        let dir = tempfile::tempdir().unwrap();
        let store = state::Store::open_unlocked(dir.path());
        let tab = |name: &str| state::SavedSession {
            host: "devbox".into(),
            name: name.into(),
            title: None,
        };
        let last = Some(Action::Connect {
            host: None,
            name: None,
            last: true,
        });
        let missing = initial_session(
            Some(Action::Connect {
                host: None,
                name: None,
                last: true,
            }),
            &store,
        );
        assert!(missing.is_err());
        store.save(&[tab("assh-a"), tab("assh-b")]).unwrap();
        store.set_last(&tab("assh-a")).unwrap();
        let opened = initial_session(last, &store).unwrap().unwrap();
        assert_eq!(
            (opened.host.as_str(), opened.name.as_str()),
            ("devbox", "assh-a")
        );
    }
}
