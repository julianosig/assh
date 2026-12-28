use crate::i18n::Text;
use crate::state::{SavedTunnel, Store, mirror_ports};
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

/// Lines of `ssh` output buffered between ticks.
const LOG_LINES: usize = 128;

pub struct ManagedTunnel {
    pub mirror: Option<SavedTunnel>,
    pub spec: Tunnel,
    pub enabled: bool,
    pub state: TunnelState,
    pub last_error: Option<TunnelError>,
    pub restarts: u64,
    child: Option<Child>,
    /// A child killed to start over on another port, until it has exited:
    /// while it lives it may still hold its port, which would look taken.
    stopping: Option<Child>,
    logs: Option<Receiver<String>>,
    reader: Option<Task<()>>,
    retry_at: Instant,
    started: Instant,
    backoff: Backoff,
    /// Local ports that passed the probe but that `ssh` could not bind;
    /// skipped until a forward listens or every candidate has failed.
    failed_ports: Vec<u16>,
    /// When the child was first seen to have exited while its stderr was
    /// still being read.
    exited_at: Option<Instant>,
    /// When `ssh` said it was about to listen on the local port.
    listening_at: Option<Instant>,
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
            stopping: None,
            logs: None,
            reader: None,
            retry_at: Instant::now(),
            started: Instant::now(),
            backoff: Backoff::default(),
            failed_ports: vec![],
            exited_at: None,
            listening_at: None,
        }
    }
    pub fn mirror(saved: SavedTunnel) -> Self {
        let mut tunnel = Self::new(Tunnel {
            name: format!("{}:{}", saved.host, saved.remote_port),
            host: saved.host.clone(),
            kind: crate::config::TunnelKind::Local,
            forward: mirror_forward(&saved),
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
        self.choose_local_port_with(|port| probe_bind(port).map(drop))
    }
    fn choose_local_port_with(
        &mut self,
        mut probe: impl FnMut(u16) -> std::io::Result<()>,
    ) -> Result<(), String> {
        let Some(saved) = &mut self.mirror else {
            return Ok(());
        };
        let (first, previous) = (saved.first_local(), saved.local_port);
        let port = match choose_port_with(first, previous, &self.failed_ports, &mut probe) {
            Ok(port) => port,
            // Every candidate is taken or has failed in ssh: start over, since
            // a failure may have been transient.
            Err(_) if !self.failed_ports.is_empty() => {
                self.failed_ports.clear();
                choose_port_with(first, previous, &[], &mut probe)?
            }
            Err(error) => return Err(error),
        };
        saved.local_port = Some(port);
        self.spec.forward = mirror_forward(saved);
        Ok(())
    }
    /// Makes a mirror start from local port `first`, `None` being its remote
    /// port. Unless it already uses that port, it starts over on the next
    /// tick, without waiting for a retry that was due later.
    pub fn ask_local_port(&mut self, first: Option<u16>) {
        let alive = (self.child.as_mut()).is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        let Some(saved) = &mut self.mirror else {
            return;
        };
        // A port in use only counts while its forward runs.
        let running = alive
            && saved
                .local_port
                .is_some_and(|port| !self.failed_ports.contains(&port));
        if !saved.ask_local_port(first) && running {
            return;
        }
        self.spec.forward = mirror_forward(saved);
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            self.stopping = Some(child);
        }
        self.stop();
        if self.enabled {
            self.state = TunnelState::Waiting;
        }
        self.failed_ports.clear();
        self.last_error = None;
        self.backoff.reset();
        self.retry_at = Instant::now();
    }
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if !self.enabled {
            self.stop();
            self.state = TunnelState::Paused;
        } else {
            self.retry_at = Instant::now();
            self.backoff.reset();
            self.failed_ports.clear();
        }
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
        self.logs = None;
        self.reader = None;
        self.exited_at = None;
        self.listening_at = None;
    }
    fn retry(&mut self, config: &Config) {
        self.restarts += 1;
        self.retry_at = Instant::now() + self.backoff.next(config.reconnect_max_seconds);
    }
    /// Handles up to `limit` lines of `ssh` output.
    fn read_logs(&mut self, limit: usize) {
        let Some(logs) = &mut self.logs else { return };
        let local = self.mirror.as_ref().and_then(|m| m.local_port);
        for _ in 0..limit {
            let Ok(message) = logs.try_recv() else { break };
            if message.contains("Authenticated to ") {
                self.state = TunnelState::Authenticated;
            }
            if let Some(port) = local {
                // OpenSSH prints this just before it binds, so it does not
                // prove the bind worked.
                if message.contains("Local forwarding listening on 127.0.0.1 port") {
                    self.state = TunnelState::Listening(port);
                    self.listening_at.get_or_insert_with(Instant::now);
                }
                if bind_failed(&message, port) {
                    self.listening_at = None;
                    if !self.failed_ports.contains(&port) {
                        self.failed_ports.push(port);
                    }
                }
            }
            // Keep the bind failure over the generic lines that follow it.
            let bind_error = matches!(
                (&self.last_error, local),
                (Some(TunnelError::Raw(text)), Some(port)) if bind_failed(text, port)
            );
            if !bind_error
                && !message.starts_with("debug")
                && !message.contains("Authenticated to ")
            {
                self.last_error = diagnostic(&message);
            }
        }
    }
    pub fn tick(&mut self, config: &Config) {
        if !self.enabled {
            self.state = TunnelState::Paused;
            return;
        }
        if !self.previous_exited() {
            return;
        }
        self.read_logs(64);
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {
                    if self.started.elapsed() > Duration::from_secs(60) {
                        self.backoff.reset();
                    }
                    // Up a minute after reaching the forward means it was set
                    // up: under ExitOnForwardFailure ssh exits at once when it
                    // cannot bind.
                    if self
                        .listening_at
                        .is_some_and(|at| at.elapsed() > Duration::from_secs(60))
                    {
                        self.failed_ports.clear();
                    }
                    return;
                }
                Ok(Some(status)) => {
                    // The reason for the exit may still be on its way from
                    // stderr; wait for the reader to reach the end, briefly.
                    let reading = self.reader.as_ref().is_some_and(|r| !r.0.is_finished());
                    let since = *self.exited_at.get_or_insert_with(Instant::now);
                    if reading && since.elapsed() < Duration::from_secs(2) {
                        return;
                    }
                    self.read_logs(LOG_LINES);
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
        let mut ssh = std::process::Command::new("ssh");
        ssh.env("LC_ALL", "C")
            .args(args(config, &self.spec))
            // A ProxyJump child does not inherit BatchMode; it must not open a
            // graphical password prompt either.
            .env("SSH_ASKPASS_REQUIRE", "never");
        // A session of its own: it runs in the background, so nothing it
        // starts, a jump host's password prompt included, may read the
        // keyboard or write over the dashboard or a tab.
        crate::platform::detach_session(&mut ssh);
        if let Err(error) = self.launch(&mut Command::from(ssh)) {
            self.last_error = Some(TunnelError::Raw(error.to_string()));
            self.retry(config);
            self.state = TunnelState::SpawnFailed;
        }
    }
    /// Whether the child killed to start over is gone, so that its port is
    /// free for the next one.
    fn previous_exited(&mut self) -> bool {
        if let Some(child) = &mut self.stopping
            && matches!(child.try_wait(), Ok(None))
        {
            return false;
        }
        self.stopping = None;
        true
    }
    /// Starts `command` as this tunnel's child and follows its stderr.
    fn launch(&mut self, command: &mut Command) -> std::io::Result<()> {
        match command
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                let stderr = child.stderr.take().expect("piped stderr");
                let (tx, rx) = mpsc::channel(LOG_LINES);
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
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}
/// What a line of `ssh` output says went wrong. A blank line says nothing:
/// it clears the previous diagnostic so the exit status can be reported.
fn diagnostic(line: &str) -> Option<TunnelError> {
    let text = safe_text(line);
    (!text.trim().is_empty()).then_some(TunnelError::Raw(text))
}
/// Whether a line of `ssh` output (run with `LC_ALL=C`) says it could not
/// bind or listen on the mirror's local `port`. Only a line that starts with it counts:
/// errors relayed from the server start with `channel`. A server banner could
/// still print it; the worst it can do is move the mirror to another free port.
fn bind_failed(line: &str, port: u16) -> bool {
    ["bind", "listen"]
        .iter()
        .any(|call| line.starts_with(&format!("{call} [127.0.0.1]:{port}: ")))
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
/// Prefer the previously selected port on restore, then the `first` port and
/// the ones above it, within `mirror_ports`, leaving out `skip`. The error names the previous
/// port's failure and the range scanned with its last failure.
fn choose_port_with(
    first: u16,
    previous: Option<u16>,
    skip: &[u16],
    mut probe: impl FnMut(u16) -> std::io::Result<()>,
) -> Result<u16, String> {
    let previous = previous.filter(|port| !skip.contains(port));
    let mut errors = vec![];
    if let Some(port) = previous {
        match probe(port) {
            Ok(()) => return Ok(port),
            Err(error) => errors.push(format!("{port}: {error}")),
        }
    }
    let mut scanned: Option<(u16, u16, std::io::Error)> = None;
    for port in mirror_ports(first).filter(|&port| Some(port) != previous && !skip.contains(&port))
    {
        match probe(port) {
            Ok(()) => return Ok(port),
            Err(error) => {
                let first = scanned.as_ref().map_or(port, |(first, ..)| *first);
                scanned = Some((first, port, error));
            }
        }
    }
    match scanned {
        Some((first, last, error)) if first == last => errors.push(format!("{first}: {error}")),
        Some((first, last, error)) => errors.push(format!("{first}-{last}: {error}")),
        None => {}
    }
    Err(errors.join("; "))
}
/// The `ssh -L` forward of a mirror, from the local port it uses.
fn mirror_forward(saved: &SavedTunnel) -> String {
    format!(
        "127.0.0.1:{}:127.0.0.1:{}",
        saved.local(),
        saved.remote_port
    )
}
/// Orders tunnels by server, then remote port, so a server's mirrors sit
/// together; the sort is stable, so equal ones keep their order.
pub fn sort(tunnels: &mut [ManagedTunnel]) {
    tunnels.sort_by(|a, b| order(a).cmp(&order(b)));
}
/// The same order for saved mirrors, so the vault lists them as shown.
pub fn sort_saved(saved: &mut [SavedTunnel]) {
    saved.sort_by(|a, b| (&a.host, a.remote_port).cmp(&(&b.host, b.remote_port)));
}
/// By server first, whatever a configured forward is called; on one server
/// its configured forwards come first, in their own order, then its mirrors.
fn order(tunnel: &ManagedTunnel) -> (&str, u16) {
    (
        &tunnel.spec.host,
        tunnel.mirror.as_ref().map_or(0, |m| m.remote_port),
    )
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
    #[test]
    fn tunnels_sort_by_server_with_its_forwards_first_in_their_own_order() {
        let forward = |name: &str, host: &str| {
            ManagedTunnel::new(Tunnel {
                name: name.into(),
                host: host.into(),
                kind: TunnelKind::Local,
                forward: "127.0.0.1:1:localhost:1".into(),
                enabled: true,
            })
        };
        let mirror = |host: &str, port| {
            ManagedTunnel::mirror(SavedTunnel {
                host: host.into(),
                remote_port: port,
                local_port: None,
                first_local_port: None,
                enabled: true,
            })
        };
        let mut tunnels = vec![
            mirror("prod", 9000),
            forward("zeta", "dev"),
            mirror("dev", 80),
            forward("db", "prod"),
            forward("alpha", "prod"),
        ];
        sort(&mut tunnels);
        let names: Vec<_> = tunnels.iter().map(|t| t.spec.name.as_str()).collect();
        assert_eq!(names, ["zeta", "dev:80", "db", "alpha", "prod:9000"]);
    }

    use super::*;
    use crate::config::TunnelKind;
    fn choose_port(remote: u16, previous: Option<u16>, skip: &[u16]) -> Result<u16, String> {
        choose_port_with(remote, previous, skip, |port| probe_bind(port).map(drop))
    }
    fn taken(_: u16) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::AddrInUse))
    }
    fn mirror_of(remote_port: u16) -> ManagedTunnel {
        ManagedTunnel::mirror(SavedTunnel {
            host: "eveo".into(),
            remote_port,
            local_port: None,
            first_local_port: None,
            enabled: true,
        })
    }
    /// Hands `lines` to the tunnel as if `ssh` had printed them.
    fn feed(tunnel: &mut ManagedTunnel, lines: &[String]) {
        let (tx, rx) = mpsc::channel(lines.len().max(1));
        for line in lines {
            tx.try_send(line.clone()).unwrap();
        }
        tunnel.logs = Some(rx);
        tunnel.read_logs(usize::MAX);
    }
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
    /// Reserves `count` consecutive local ports and returns the first.
    fn reserve(count: u16) -> (u16, Vec<socket2::Socket>) {
        (0..100)
            .find_map(|_| {
                let first = probe_bind(0).ok()?;
                let port = first.local_addr().ok()?.as_socket()?.port();
                let mut held = vec![first];
                for offset in 1..count {
                    held.push(probe_bind(port.checked_add(offset)?).ok()?);
                }
                Some((port, held))
            })
            .expect("find consecutive local test ports")
    }
    #[test]
    fn mirrored_port_scans_upward_and_restores_the_choice() {
        let (port, mut held) = reserve(3);
        // Two programs already hold the port and the one above it.
        let third = held.pop().unwrap();
        drop(third);
        assert_eq!(choose_port(port, None, &[]).unwrap(), port + 2);
        let mut mirror = ManagedTunnel::mirror(SavedTunnel {
            host: "eveo".into(),
            remote_port: port,
            local_port: None,
            first_local_port: None,
            enabled: true,
        });
        mirror.choose_local_port().unwrap();
        assert_eq!(
            mirror.spec.forward,
            format!("127.0.0.1:{}:127.0.0.1:{port}", port + 2)
        );
        mirror.saved().unwrap().validate().unwrap();
        // Once they let go, the ports are free again. Checked without them:
        // tests running alongside may be given a port just let go of.
        held.clear();
        let free = |_| Ok(());
        assert_eq!(choose_port_with(port, None, &[], free).unwrap(), port);
        assert_eq!(
            choose_port_with(port, Some(port + 2), &[], free).unwrap(),
            port + 2
        );
        let restored = ManagedTunnel::mirror(mirror.saved().unwrap());
        assert_eq!(restored.saved().unwrap().local_port, Some(port + 2));
    }
    #[test]
    fn a_chosen_local_port_is_tried_first_then_the_free_ones_above_it() {
        let mut mirror = mirror_of(5173);
        mirror.ask_local_port(Some(6000));
        assert_eq!(mirror.spec.forward, "127.0.0.1:6000:127.0.0.1:5173");
        let free_from =
            |first: u16| move |port: u16| if port >= first { Ok(()) } else { taken(port) };
        mirror.choose_local_port_with(free_from(6002)).unwrap();
        assert_eq!(mirror.spec.forward, "127.0.0.1:6002:127.0.0.1:5173");
        let saved = mirror.saved().unwrap();
        saved.validate().unwrap();
        assert_eq!(
            (saved.first_local_port, saved.local_port),
            (Some(6000), Some(6002))
        );
        // Later starts keep the port in use while it is free, and look above
        // the chosen one again when it is not.
        let mut restored = ManagedTunnel::mirror(saved);
        assert_eq!(restored.spec.forward, "127.0.0.1:6002:127.0.0.1:5173");
        restored.choose_local_port_with(|_| Ok(())).unwrap();
        assert_eq!(restored.saved().unwrap().local_port, Some(6002));
        restored
            .choose_local_port_with(|port| if port == 6002 { taken(port) } else { Ok(()) })
            .unwrap();
        assert_eq!(restored.saved().unwrap().local_port, Some(6000));
        // Near the top the range ends at 65535.
        restored.ask_local_port(Some(65534));
        let error = restored.choose_local_port_with(taken).unwrap_err();
        assert!(error.starts_with("65534-65535: "), "{error}");
        restored
            .choose_local_port_with(|port| if port == 65535 { Ok(()) } else { taken(port) })
            .unwrap();
        assert_eq!(restored.saved().unwrap().local_port, Some(65535));
    }
    #[tokio::test]
    async fn asking_for_another_local_port_starts_over_at_once() {
        let mut mirror = mirror_of(5173);
        mirror.choose_local_port_with(|_| Ok(())).unwrap();
        mirror.launch(Command::new("sleep").arg("30")).unwrap();
        mirror.failed_ports = vec![5174];
        mirror.last_error = Some(TunnelError::Raw("old".into()));
        mirror.retry_at = Instant::now() + Duration::from_secs(60);
        // The port in use, asked for again, changes nothing.
        mirror.ask_local_port(None);
        assert!(mirror.child.is_some());
        mirror.ask_local_port(Some(7000));
        assert!(mirror.child.is_none());
        assert!(mirror.failed_ports.is_empty());
        assert_eq!(mirror.last_error, None);
        assert!(mirror.retry_at <= Instant::now());
        let saved = mirror.saved().unwrap();
        assert_eq!(
            (saved.first_local_port, saved.local_port),
            (Some(7000), None)
        );
        assert_eq!(mirror.spec.forward, "127.0.0.1:7000:127.0.0.1:5173");
        // Back to the remote port, which is then left out of the file.
        mirror.ask_local_port(None);
        assert_eq!(mirror.saved().unwrap().first_local_port, None);
        assert_eq!(mirror.spec.forward, "127.0.0.1:5173:127.0.0.1:5173");
    }
    #[tokio::test]
    async fn asking_again_for_a_port_that_was_taken_tries_it_again() {
        // The mirror wanted 5173 and runs on 5174, where it stays on its own.
        let mut mirror = mirror_of(5173);
        mirror
            .choose_local_port_with(|port| if port == 5173 { taken(port) } else { Ok(()) })
            .unwrap();
        mirror.choose_local_port_with(|_| Ok(())).unwrap();
        assert_eq!(mirror.saved().unwrap().local_port, Some(5174));
        mirror.launch(Command::new("sleep").arg("30")).unwrap();
        // Asked for 5173 again, it gives 5174 up to try it.
        mirror.ask_local_port(None);
        assert!(mirror.child.is_none());
        assert!(mirror.stopping.is_some());
        assert_eq!(mirror.saved().unwrap().local_port, None);
        assert_eq!(mirror.spec.forward, "127.0.0.1:5173:127.0.0.1:5173");
        // Nothing starts until the old ssh has gone and let go of 5174.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !mirror.previous_exited() {
            assert!(Instant::now() < deadline, "the old child never exited");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(mirror.stopping.is_none());
        // Asked for the port it runs on, it keeps running there.
        mirror
            .choose_local_port_with(|port| if port == 5173 { taken(port) } else { Ok(()) })
            .unwrap();
        mirror.launch(Command::new("sleep").arg("30")).unwrap();
        mirror.ask_local_port(Some(5174));
        assert!(mirror.child.is_some());
        let saved = mirror.saved().unwrap();
        assert_eq!(
            (saved.first_local_port, saved.local_port),
            (Some(5174), Some(5174))
        );
        saved.validate().unwrap();
        assert_eq!(mirror.spec.forward, "127.0.0.1:5174:127.0.0.1:5173");
        // Nor once its ssh has exited, though it is still being read.
        let mut exited = mirror_of(5173);
        exited.choose_local_port_with(|_| Ok(())).unwrap();
        exited.launch(&mut Command::new("true")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !matches!(exited.child.as_mut().unwrap().try_wait(), Ok(Some(_))) {
            assert!(Instant::now() < deadline, "true never exited");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        exited.state = TunnelState::Listening(5173);
        exited.ask_local_port(None);
        assert!(exited.child.is_none());
        assert_eq!(exited.state, TunnelState::Waiting);
        // Once ssh could not bind it, asking for it again tries it again now.
        mirror.failed_ports = vec![5174];
        mirror.retry_at = Instant::now() + Duration::from_secs(60);
        mirror.ask_local_port(Some(5174));
        assert!(mirror.child.is_none());
        assert!(mirror.failed_ports.is_empty());
        assert!(mirror.retry_at <= Instant::now());
        assert_eq!(mirror.saved().unwrap().local_port, Some(5174));
    }
    #[tokio::test]
    async fn nothing_starts_while_the_killed_child_still_runs() {
        let config = Config::default();
        let mut mirror = mirror_of(5173);
        // Not killed, so that it is sure to be still running.
        mirror.stopping = Some(
            Command::new("sleep")
                .arg("30")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .unwrap(),
        );
        mirror.tick(&config);
        assert!(mirror.child.is_none());
        assert!(mirror.stopping.is_some());
        assert_eq!(mirror.saved().unwrap().local_port, None);
    }
    #[test]
    fn exhausted_ports_are_summarised_as_a_range() {
        let error = choose_port_with(5173, None, &[], taken).unwrap_err();
        assert!(error.starts_with("5173-5272: "), "{error}");
        assert!(!error.contains(';'), "{error}");
        let error = choose_port_with(5173, Some(5200), &[], taken).unwrap_err();
        assert!(error.starts_with("5200: "), "{error}");
        assert!(error.contains("; 5173-5272: "), "{error}");
        let error = choose_port_with(u16::MAX, None, &[], taken).unwrap_err();
        assert!(error.starts_with("65535: "), "{error}");
        let mut tried = vec![];
        let port = choose_port_with(5173, Some(5180), &[], |port| {
            tried.push(port);
            if port < 5175 || port == 5180 {
                taken(port)
            } else {
                Ok(())
            }
        });
        assert_eq!(port, Ok(5175));
        assert_eq!(tried, [5180, 5173, 5174, 5175]);
    }
    #[test]
    fn the_range_stops_at_the_last_port() {
        assert_eq!(mirror_ports(u16::MAX), u16::MAX..=u16::MAX);
        assert_eq!(mirror_ports(5173).count(), 100);
    }
    #[test]
    fn skipped_ports_are_passed_over_even_when_free() {
        let free = |_| Ok(());
        assert_eq!(choose_port_with(5173, None, &[5173], free), Ok(5174));
        assert_eq!(choose_port_with(5173, Some(5174), &[5174], free), Ok(5173));
        assert_eq!(choose_port_with(5173, None, &[5173, 5174], free), Ok(5175));
        // Nothing left to try when every candidate is skipped.
        assert!(choose_port_with(u16::MAX, None, &[u16::MAX], free).is_err());
    }
    #[test]
    fn only_a_bind_failure_on_the_mirror_port_counts() {
        assert!(bind_failed(
            "bind [127.0.0.1]:5174: Address already in use",
            5174
        ));
        assert!(!bind_failed(
            "channel 2: open failed: administratively prohibited: cannot listen to port: 5174",
            5174
        ));
        assert!(!bind_failed(
            "bind [127.0.0.1]:51740: Address already in use",
            5174
        ));
        assert!(!bind_failed(
            "bind [127.0.0.1]:5175: Address already in use",
            5174
        ));
        assert!(!bind_failed("cannot listen to port: 51740", 5174));
        assert!(bind_failed(
            "listen [127.0.0.1]:5174: Address already in use",
            5174
        ));
        assert!(!bind_failed(
            "listen [127.0.0.1]:5175: Address already in use",
            5174
        ));
        assert!(!bind_failed("Could not request local forwarding.", 5174));
        assert!(!bind_failed(
            "channel 2: open failed: connect failed: Connection refused",
            5174
        ));
    }
    #[test]
    fn ports_ssh_cannot_bind_are_skipped_in_turn_and_retried_when_exhausted() {
        let mut mirror = mirror_of(5173);
        let free = |_| Ok(());
        mirror.choose_local_port_with(free).unwrap();
        let local = |m: &ManagedTunnel| m.saved().unwrap().local_port.unwrap();
        assert_eq!(local(&mirror), 5173);
        // Two ports in a row pass the probe and then fail in ssh: the third
        // is tried instead of going back and forth between the first two.
        for (failing, next) in [(5173, 5174), (5174, 5175)] {
            let bind = format!("bind [127.0.0.1]:{failing}: Address already in use");
            // What OpenSSH prints, in order, when the local bind fails.
            mirror.last_error = None;
            feed(
                &mut mirror,
                &[
                    format!("debug1: Local forwarding listening on 127.0.0.1 port {failing}."),
                    bind.clone(),
                    format!("channel_setup_fwd_listener_tcpip: cannot listen to port: {failing}"),
                    "Could not request local forwarding.".into(),
                    "".into(),
                ],
            );
            assert_eq!(mirror.last_error, Some(TunnelError::Raw(bind)));
            mirror.choose_local_port_with(free).unwrap();
            assert_eq!(local(&mirror), next);
        }
        assert_eq!(mirror.failed_ports, [5173, 5174]);
        // When every candidate has failed, the failures are forgotten and the
        // saved port is tried again.
        mirror.failed_ports = mirror_ports(5173).collect();
        mirror
            .choose_local_port_with(|port| if port == 5175 { Ok(()) } else { taken(port) })
            .unwrap();
        assert_eq!(local(&mirror), 5175);
        assert!(mirror.failed_ports.is_empty());
        // Unrelated failures leave the choice alone.
        feed(
            &mut mirror,
            &["channel 2: open failed: connect failed: Connection refused".into()],
        );
        assert!(mirror.failed_ports.is_empty());
    }
    #[tokio::test]
    async fn the_reason_ssh_exits_with_is_read_before_moving_on() {
        let config = Config::default();
        let mut mirror = mirror_of(5173);
        mirror.choose_local_port_with(|_| Ok(())).unwrap();
        // The process is reaped before its reason arrives on stderr, as can
        // happen with ssh and ExitOnForwardFailure under load: a background
        // job holds stderr and prints only once the test has seen the exit.
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("release");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let script = "(read _ < \"$0\"; printf 'bind [127.0.0.1]:5173: Address already in use\\n' >&2) & exit 255";
        mirror
            .launch(Command::new("sh").args(["-c", script]).arg(&fifo))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while mirror.exited_at.is_none() {
            assert!(Instant::now() < deadline, "the exit was never seen");
            // Stop before a retry could start the real ssh.
            assert!(mirror.child.is_some(), "moved on before stderr ended");
            mirror.tick(&config);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(mirror.child.is_some(), "moved on before stderr ended");
        let release = tokio::task::spawn_blocking(move || std::fs::write(fifo, "go\n"));
        while mirror.child.is_some() {
            assert!(Instant::now() < deadline, "the child was never reaped");
            mirror.tick(&config);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        release.await.unwrap().unwrap();
        assert_eq!(mirror.failed_ports, [5173]);
        assert_eq!(
            mirror.last_error,
            Some(TunnelError::Raw(
                "bind [127.0.0.1]:5173: Address already in use".into()
            ))
        );
    }
    #[tokio::test]
    async fn failures_are_forgotten_once_a_forward_stays_up() {
        let config = Config::default();
        let mut mirror = mirror_of(5173);
        mirror.choose_local_port_with(|_| Ok(())).unwrap();
        mirror.launch(Command::new("sleep").arg("30")).unwrap();
        mirror.failed_ports = vec![5174];
        mirror.tick(&config);
        assert_eq!(mirror.failed_ports, [5174]);
        let minute_ago = || Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
        mirror.started = minute_ago();
        // Still connecting after a minute proves nothing about the forward,
        // and neither does the line OpenSSH prints just before it binds.
        mirror.tick(&config);
        let listening = "debug1: Local forwarding listening on 127.0.0.1 port 5173.";
        feed(&mut mirror, &[listening.into()]);
        mirror.tick(&config);
        assert_eq!(mirror.failed_ports, [5174]);
        // A bind failure after it cancels the clock.
        mirror.listening_at = Some(minute_ago());
        feed(
            &mut mirror,
            &["bind [127.0.0.1]:5173: Address already in use".into()],
        );
        mirror.tick(&config);
        assert_eq!(mirror.failed_ports, [5174, 5173]);
        // Listening for a minute does.
        mirror.listening_at = Some(minute_ago());
        mirror.tick(&config);
        assert!(mirror.failed_ports.is_empty());
    }
}
