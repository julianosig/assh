mod agent;
mod async_io;
mod bootstrap;
#[cfg(target_os = "macos")]
mod clipboard;
mod config;
mod direct;
mod footer;
mod scroll;
mod session;
mod share;
mod ssh;
mod state;
mod transfer;
mod tunnel;
mod ui;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use config::Config;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Parser)]
#[command(
    version,
    about = "SSH workspace em Rust: terminais retomáveis e túneis supervisionados"
)]
struct Cli {
    /// Configuração TOML (padrão: ~/.config/assh/config.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Diretório de estado (padrão: ~/.local/state/assh).
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Envia um arquivo pelo SSH e imprime seu novo caminho remoto.
    Upload { host: String, path: PathBuf },
    /// Baixa um arquivo remoto para ~/Downloads/assh.
    Download { host: String, path: String },
    /// Agente remoto por usuário: inicia automaticamente ao anexar uma sessão.
    Agent {
        #[arg(long, global = true)]
        runtime: Option<PathBuf>,
        #[command(subcommand)]
        action: AgentAction,
    },
    /// Transfere o binário compatível com o servidor, sem sudo.
    Deploy {
        host: String,
        #[arg(long)]
        binary: PathBuf,
    },
    /// Terminal com passagem direta de protocolos, sem emulação intermediária.
    Connect {
        host: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// Transferência binária pelo SSH, sem scp/sftp no servidor.
    File {
        #[command(subcommand)]
        action: FileAction,
    },
    /// Abre o dashboard (também é a ação padrão).
    Dashboard {
        /// Abre o histórico sem reconectar sessões salvas automaticamente.
        #[arg(long)]
        no_restore: bool,
    },
    /// Lista aliases literais do ssh_config, sem conectar.
    Hosts,
    /// Valida configuração, descoberta de hosts e disponibilidade do OpenSSH.
    Check,
    /// Cria configuração de exemplo; não sobrescreve arquivos.
    Init,
    /// Supervisiona somente túneis, sem TUI. Use com um gerenciador de serviços.
    Supervise,
}

#[derive(Subcommand)]
enum AgentAction {
    Serve,
    Attach { name: String },
    List,
    Kill { name: String },
}
#[derive(Subcommand)]
enum FileAction {
    Put { name: String },
    Get { path: PathBuf },
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Remote modes do not load user SSH config or start the local dashboard.
    match &cli.command {
        Some(Action::Agent { runtime, action }) => {
            let dir = agent::runtime(runtime.clone())?;
            return match action {
                AgentAction::Serve => agent::serve(&dir),
                AgentAction::Attach { name } => agent::attach(&dir, name.clone()),
                AgentAction::List => agent::query(&dir, b'l', ""),
                AgentAction::Kill { name } => agent::query(&dir, b'k', name),
            };
        }
        Some(Action::File { action }) => {
            return match action {
                FileAction::Put { name } => transfer::receive(name),
                FileAction::Get { path } => transfer::send(path),
            };
        }
        _ => {}
    }
    let home = dirs::home_dir().context("Diretório home indisponível")?;
    let explicit_config = cli.config.is_some();
    let path = cli
        .config
        .unwrap_or_else(|| home.join(".config/assh/config.toml"));
    if matches!(cli.command, Some(Action::Init)) {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| {
                format!(
                    "Não foi possível criar {} (arquivos existentes são preservados)",
                    path.display()
                )
            })?;
        file.write_all(include_bytes!("../config.example.toml"))?;
        println!(
            "Configuração criada em {}. Edite os aliases antes de ativar túneis.",
            path.display()
        );
        return Ok(());
    }
    if explicit_config && !path.is_file() {
        bail!("Arquivo de configuração não encontrado: {}", path.display());
    }
    let config = Config::load(&path)?;
    let hosts = config::discover_hosts(&config.ssh_config)?;
    match cli.command {
        Some(Action::Upload { host, path }) => {
            println!("{}", transfer::upload(&config, &host, &path).await?)
        }
        Some(Action::Download { host, path }) => {
            println!(
                "{}",
                transfer::download(&config, &host, &path).await?.display()
            )
        }
        Some(Action::Deploy { host, binary }) => transfer::deploy(&config, &host, &binary)?,
        Some(Action::Hosts) => {
            for host in hosts {
                println!("{host}");
            }
        }
        Some(Action::Check) => {
            let output = std::process::Command::new("ssh")
                .arg("-V")
                .output()
                .context("OpenSSH não encontrado no PATH")?;
            if !output.status.success() {
                bail!("ssh -V falhou");
            }
            println!("{}", String::from_utf8_lossy(&output.stderr).trim());
            println!(
                "Configuração válida · {} aliases · {} túneis",
                hosts.len(),
                config.tunnels.len()
            );
            println!("SSH config: {}", config.ssh_config.display());
            println!("Sem conexões de rede. O binário assh precisa estar disponível no servidor.");
        }
        command => {
            let dir = cli
                .state_dir
                .unwrap_or_else(|| home.join(".local/state/assh"));
            let store = state::Store::open(&dir)?;
            let running = Arc::new(AtomicBool::new(true));
            let signal = running.clone();
            let mut interrupt =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
            let _signals = async_io::Task(tokio::spawn(async move {
                tokio::select! { _ = interrupt.recv() => {}, _ = terminate.recv() => {} }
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
                let mut last = String::new();
                while running.load(Ordering::Relaxed) {
                    tunnel::tick_all(&config, &mut tunnels, &store)?;
                    let status = tunnels
                        .iter()
                        .map(|t| {
                            format!(
                                "{}: {} · {}",
                                ssh::safe_text(&t.spec.name),
                                t.status,
                                t.last_error
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if status != last {
                        println!("{status}");
                        last = status;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            } else {
                let restore = config.restore_sessions
                    && !matches!(command, Some(Action::Dashboard { no_restore: true }));
                let initial = if let Some(Action::Connect { host, name }) = &command {
                    let name = name.clone().unwrap_or_else(|| {
                        format!(
                            "assh-{}",
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos()
                        )
                    });
                    let saved = state::SavedSession {
                        host: host.clone(),
                        name,
                        title: None,
                    };
                    saved.validate()?;
                    Some(saved)
                } else {
                    None
                };
                ui::run(config, hosts, tunnels, store, restore, running, initial).await?;
            }
        }
    }
    Ok(())
}
