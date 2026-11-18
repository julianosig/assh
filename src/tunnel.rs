use crate::i18n::Text;
use crate::state::{SavedTunnel, Store};
use crate::terminal::async_io::{Task, changed};
use crate::{
    config::{Config, Tunnel},
    remote::ssh::{Backoff, common_args, safe_text},
};
use std::{
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::mpsc::{self, Receiver},
};

/// Where a tunnel is in its lifecycle. Rendered to text only when shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunnelState {
    Waiting,
    Paused,
    Connecting,
    Authenticated,
    /// The local port of a mirror that is accepting connections.
    Listening(u16),
    /// Seconds until the next reconnection attempt.
    RetryIn(u64),
    PortUnavailable,
    SpawnFailed,
}
impl TunnelState {
    pub fn text(&self, text: &Text) -> String {
        let t = &text.status;
        match self {
            Self::Waiting => t.waiting.into(),
            Self::Paused => t.paused.into(),
            Self::Connecting => t.connecting.into(),
            Self::Authenticated => t.authenticated.into(),
            Self::Listening(port) => (t.listening_on)(*port),
            Self::RetryIn(seconds) => (t.retry_in)(*seconds),
            Self::PortUnavailable => t.port_unavailable.into(),
            Self::SpawnFailed => t.spawn_failed.into(),
        }
    }
}

/// The most recent problem of a tunnel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunnelError {
    /// A diagnostic line printed by `ssh`, or an operating-system error.
    Raw(String),
    /// `ssh` ended without printing a diagnostic; carries its exit status.
    Exited(String),
    /// No candidate local port could be bound; carries the per-port errors.
    PortsUnavailable(String),
}
impl TunnelError {
    pub fn text(&self, text: &Text) -> String {
        match self {
            Self::Raw(message) => message.clone(),
            Self::Exited(status) => (text.status.ssh_exited)(status),
            Self::PortsUnavailable(detail) => (text.status.ports_unavailable)(detail),
        }
    }
}

pub struct ManagedTunnel {
    pub mirror: Option<SavedTunnel>,
    pub spec: Tunnel,
    pub enabled: bool,
    pub state: TunnelState,
    pub last_error: Option<TunnelError>,
    pub restarts: u64,
    child: Option<Child>,
    logs: Option<Receiver<String>>,
    reader: Option<Task<()>>,
    retry_at: Instant,
    started: Instant,
    backoff: Backoff,
}

pub fn args(config: &Config, spec: &Tunnel) -> Vec<String> {
    let mut args = common_args(config);
    args.extend(
        [
            "-v",
            "-N",
            "-T",
            "-n",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "SessionType=none",
            spec.kind.flag(),
            &spec.forward,
            &spec.host,
        ]
        .map(str::to_owned),
    );
    args
}

impl ManagedTunnel {
    pub fn new(spec: Tunnel) -> Self {
        Self {
            mirror: None,
            enabled: spec.enabled,
            spec,
            state: TunnelState::Waiting,
            last_error: None,
            restarts: 0,
            child: None,
            logs: None,
            reader: None,
            retry_at: Instant::now(),
            started: Instant::now(),
            backoff: Backoff::default(),
        }
    }
    pub fn mirror(saved: SavedTunnel) -> Self {
        let local = saved.local_port.unwrap_or(saved.remote_port);
        let mut tunnel = Self::new(Tunnel {
            name: format!("{}:{}", saved.host, saved.remote_port),
            host: saved.host.clone(),
            kind: crate::config::TunnelKind::Local,
            forward: format!("127.0.0.1:{local}:127.0.0.1:{}", saved.remote_port),
            enabled: saved.enabled,
        });
        tunnel.mirror = Some(saved);
        tunnel
    }
    pub fn saved(&self) -> Option<SavedTunnel> {
        self.mirror.as_ref().map(|saved| {
            let mut saved = saved.clone();
            saved.enabled = self.enabled;
            saved
        })
    }
    fn choose_local_port(&mut self) -> Result<(), String> {
        let Some(saved) = &mut self.mirror else {
            return Ok(());
        };
        let port = choose_port(saved.remote_port, saved.local_port)?;
        saved.local_port = Some(port);
        self.spec.forward = format!("127.0.0.1:{port}:127.0.0.1:{}", saved.remote_port);
        Ok(())
    }
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if !self.enabled {
            self.stop();
            self.state = TunnelState::Paused;
        } else {
            self.retry_at = Instant::now();
            self.backoff.reset();
        }
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
        self.logs = None;
        self.reader = None;
    }
    fn retry(&mut self, config: &Config) {
        self.restarts += 1;
        self.retry_at = Instant::now() + self.backoff.next(config.reconnect_max_seconds);
    }
    pub fn tick(&mut self, config: &Config) {
        if !self.enabled {
            self.state = TunnelState::Paused;
            return;
        }
        if let Some(logs) = &mut self.logs {
            for _ in 0..64 {
                let Ok(message) = logs.try_recv() else { break };
                if message.contains("Authenticated to ") {
                    self.state = TunnelState::Authenticated;
                }
                if message.contains("Local forwarding listening on 127.0.0.1 port")
                    && let Some(port) = self.mirror.as_ref().and_then(|m| m.local_port)
                {
                    self.state = TunnelState::Listening(port);
                }
                if !message.starts_with("debug") && !message.contains("Authenticated to ") {
                    self.last_error = diagnostic(&message);
                }
            }
        }
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {
                    if self.started.elapsed() > Duration::from_secs(60) {
                        self.backoff.reset();
                    }
                    return;
                }
                Ok(Some(status)) => {
                    if self.last_error.is_none() {
                        self.last_error = Some(TunnelError::Exited(status.to_string()));
                    }
                }
                Err(error) => self.last_error = Some(TunnelError::Raw(error.to_string())),
            }
            self.stop();
            self.retry(config);
        }
        if Instant::now() < self.retry_at {
            self.state = TunnelState::RetryIn(
                self.retry_at
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    + 1,
            );
            return;
        }
        if let Err(detail) = self.choose_local_port() {
            self.last_error = Some(TunnelError::PortsUnavailable(detail));
            self.state = TunnelState::PortUnavailable;
            self.retry(config);
            return;
        }
        match Command::new("ssh")
            .env("LC_ALL", "C")
            .kill_on_drop(true)
            .args(args(config, &self.spec))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                let stderr = child.stderr.take().expect("piped stderr");
                let (tx, rx) = mpsc::channel(128);
                let reader = tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if tx.send(safe_text(&line)).await.is_err() {
                            break;
                        }
                        changed();
                    }
                    changed();
                });
                self.reader = Some(Task(reader));
                self.logs = Some(rx);
                self.child = Some(child);
                self.started = Instant::now();
                self.state = TunnelState::Connecting;
                self.last_error = None;
            }
            Err(error) => {
                self.last_error = Some(TunnelError::Raw(error.to_string()));
                self.retry(config);
                self.state = TunnelState::SpawnFailed;
            }
        }
    }
}
/// What a line of `ssh` output says went wrong. A blank line says nothing:
/// it clears the previous diagnostic so the exit status can be reported.
fn diagnostic(line: &str) -> Option<TunnelError> {
    let text = safe_text(line);
    (!text.trim().is_empty()).then_some(TunnelError::Raw(text))
}
fn probe_bind(port: u16) -> std::io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    socket.set_reuse_address(true)?;
    socket.bind(&std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)).into())?;
    socket.listen(1)?;
    Ok(socket)
}
/// Prefer the previously selected port on restore; never go beyond remote+1.
/// The error lists why each candidate port could not be bound.
fn choose_port(remote: u16, previous: Option<u16>) -> Result<u16, String> {
    let mut ports = vec![];
    for port in previous
        .into_iter()
        .chain(std::iter::once(remote))
        .chain(remote.checked_add(1))
    {
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    let mut errors = vec![];
    for port in ports {
        match probe_bind(port) {
            Ok(_) => return Ok(port),
            Err(error) => errors.push(format!("{port}: {error}")),
        }
    }
    Err(errors.join("; "))
}
pub fn saved(tunnels: &[ManagedTunnel]) -> Vec<SavedTunnel> {
    tunnels.iter().filter_map(ManagedTunnel::saved).collect()
}
pub fn tick_all(
    config: &Config,
    tunnels: &mut [ManagedTunnel],
    store: &Store,
) -> anyhow::Result<()> {
    let before = saved(tunnels);
    for tunnel in &mut *tunnels {
        tunnel.tick(config);
    }
    let after = saved(tunnels);
    if before != after {
        store.save_tunnels(&after)?;
    }
    Ok(())
}
impl Drop for ManagedTunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TunnelKind;
    #[test]
    fn tunnel_is_foreground_noninteractive_and_fail_fast() {
        let args = args(
            &Config::default(),
            &Tunnel {
                name: "db".into(),
                host: "prod".into(),
                kind: TunnelKind::Local,
                forward: "127.0.0.1:5433:localhost:5432".into(),
                enabled: true,
            },
        );
        assert!(args.iter().any(|s| s == "ExitOnForwardFailure=yes"));
        assert!(args.iter().any(|s| s == "BatchMode=yes"));
        assert_eq!(
            args[args.len() - 3..],
            ["-L", "127.0.0.1:5433:localhost:5432", "prod"]
        );
    }
    #[test]
    fn blank_ssh_output_is_not_a_diagnostic() {
        assert_eq!(
            diagnostic("Connection refused"),
            Some(TunnelError::Raw("Connection refused".into()))
        );
        // Otherwise the tunnel would turn red with no text and the exit
        // status would never be shown.
        for blank in ["", "   ", "\r", "\x1b"] {
            assert_eq!(diagnostic(blank), None, "{blank:?}");
        }
    }
    #[test]
    fn mirrored_port_uses_original_then_next_and_restores_the_choice() {
        let (port, original, next) = (0..100)
            .find_map(|_| {
                let original = probe_bind(0).ok()?;
                let port = original.local_addr().ok()?.as_socket()?.port();
                let next = probe_bind(port.checked_add(1)?).ok()?;
                Some((port, original, next))
            })
            .expect("find two local test ports");
        assert!(choose_port(port, None).is_err());
        drop(next);
        assert_eq!(choose_port(port, None).unwrap(), port + 1);
        let mut mirror = ManagedTunnel::mirror(SavedTunnel {
            host: "eveo".into(),
            remote_port: port,
            local_port: None,
            enabled: true,
        });
        mirror.choose_local_port().unwrap();
        assert_eq!(
            mirror.spec.forward,
            format!("127.0.0.1:{}:127.0.0.1:{port}", port + 1)
        );
        drop(original);
        assert_eq!(choose_port(port, None).unwrap(), port);
        assert_eq!(choose_port(port, Some(port + 1)).unwrap(), port + 1);
        let restored = ManagedTunnel::mirror(mirror.saved().unwrap());
        assert_eq!(restored.saved().unwrap().local_port, Some(port + 1));
    }
}
