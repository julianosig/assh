//! Follows a server's load over an SSH connection of its own, which carries
//! nothing else: `agent metrics` prints a line every two seconds.
//!
//! The attached terminal's connection is not used: its PTY also carries
//! OpenSSH's diagnostics and prompts, so nothing on it is byte-clean.
use crate::config::Config;
use crate::metrics::{LINE_LIMIT, Metrics};
use crate::remote::ssh::{Backoff, remote_command, ssh_command};
use crate::terminal::async_io::{Task, changed};
use std::{
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

/// The latest sample of a host and when it arrived.
pub type Slot = Arc<Mutex<Option<(Metrics, Instant)>>>;

/// How long to wait for the first sample of a connection, and for each one
/// after it, before the connection is given up and started again.
#[derive(Clone, Copy)]
struct Patience {
    first: Duration,
    next: Duration,
}
const PATIENCE: Patience = Patience {
    first: Duration::from_secs(20),
    next: Duration::from_secs(10),
};
/// The longest wait between two connections, as when the server's agent is
/// too old to know `agent metrics`.
const MAX_BACKOFF: u64 = 60;
/// The server samples every two seconds. Lines coming much faster than that
/// are not from an agent: past this many in one interval, the connection is
/// dropped instead of keeping the interface busy.
const MAX_LINES_PER_INTERVAL: u32 = 8;

/// Keeps a connection to one host open, and opens it again when it ends,
/// for as long as it lives.
pub struct Watcher {
    slot: Slot,
    _task: Task<()>,
}
impl Watcher {
    pub fn start(config: &Config, host: &str) -> Self {
        let slot = Slot::default();
        let task = tokio::spawn(watch(
            config.clone(),
            host.to_string(),
            slot.clone(),
            "ssh".into(),
            PATIENCE,
        ));
        Self {
            slot,
            _task: Task(task),
        }
    }
    pub fn slot(&self) -> Slot {
        self.slot.clone()
    }
}

async fn watch(
    config: Config,
    host: String,
    slot: Slot,
    program: std::ffi::OsString,
    patience: Patience,
) {
    let mut backoff = Backoff::default();
    loop {
        if follow(&config, &host, &slot, &program, patience).await {
            backoff.reset();
        }
        tokio::time::sleep(backoff.next(MAX_BACKOFF)).await;
    }
}

/// Kills the connection's whole group, `ProxyCommand` included, when the
/// connection is left behind for any reason.
struct Group(Option<u32>);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            crate::platform::kill_process_group(pid);
        }
    }
}

/// Follows one connection until it ends, stalls or misbehaves. Returns
/// whether it delivered any sample.
async fn follow(
    config: &Config,
    host: &str,
    slot: &Slot,
    program: &std::ffi::OsStr,
    patience: Patience,
) -> bool {
    let remote = remote_command(config, &["agent", "metrics"]);
    let Ok(ssh) = ssh_command(config, host, &remote) else {
        return false;
    };
    // The arguments ssh_command built, for the program asked for: `ssh`,
    // or a stand-in in tests.
    let mut command = std::process::Command::new(program);
    // Options given first win in OpenSSH: this connection never forwards
    // the local agent or display, whatever the host's configuration says.
    command
        .args(["-o", "ForwardAgent=no", "-o", "ForwardX11=no"])
        .args(ssh.get_args())
        // A ProxyJump child does not inherit BatchMode; it must not open a
        // graphical password prompt either.
        .env("SSH_ASKPASS_REQUIRE", "never");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::detach_session(&mut command);
    let Ok(mut child) = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .spawn()
    else {
        return false;
    };
    let group = Group(child.id());
    let Some(stdout) = child.stdout.take() else {
        return false;
    };
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::with_capacity(LINE_LIMIT + 2);
    let mut delivered = false;
    let mut due = Instant::now() + patience.first;
    let (mut window, mut lines) = (Instant::now(), 0);
    // Checked on every line as well: a stream that is always readable never
    // lets the timeout below fire.
    while Instant::now() < due {
        line.clear();
        let limit = (LINE_LIMIT + 2) as u64;
        let read = tokio::time::timeout_at(
            due.into(),
            (&mut reader).take(limit).read_until(b'\n', &mut line),
        )
        .await;
        // Stalled, ended, failed, or a line longer than any sample.
        let Ok(Ok(read)) = read else { break };
        if read == 0 || !line.ends_with(b"\n") {
            break;
        }
        if window.elapsed() >= crate::metrics::INTERVAL {
            (window, lines) = (Instant::now(), 0);
        }
        lines += 1;
        if lines > MAX_LINES_PER_INTERVAL {
            break;
        }
        let Some(sample) = std::str::from_utf8(&line).ok().and_then(Metrics::parse) else {
            // Not a sample: ignored, but it does not keep the wait going.
            continue;
        };
        *slot.lock().unwrap_or_else(|poison| poison.into_inner()) = Some((sample, Instant::now()));
        delivered = true;
        due = Instant::now() + patience.next;
        changed();
    }
    drop(group);
    let _ = child.start_kill();
    let _ = child.wait().await;
    delivered
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const QUICK: Patience = Patience {
        first: Duration::from_millis(1500),
        next: Duration::from_millis(1500),
    };
    const LINE: &str = "1;8;355;3221225472;8589934592;44023414784;85899345920";

    /// A stand-in for ssh that runs `script`; its arguments are logged.
    fn fake_ssh(dir: &Path, script: &str) -> PathBuf {
        let ssh = dir.join("ssh");
        let log = dir.join("args");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{script}\n",
                log.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        ssh
    }

    /// Enough for a busy machine to start a script that answers at once.
    const GENEROUS: Patience = Patience {
        first: Duration::from_secs(20),
        next: Duration::from_secs(20),
    };

    async fn run(script: &str, host: &str) -> (bool, Option<Metrics>, tempfile::TempDir) {
        run_with(script, host, GENEROUS).await
    }

    async fn run_with(
        script: &str,
        host: &str,
        patience: Patience,
    ) -> (bool, Option<Metrics>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let ssh = fake_ssh(dir.path(), script);
        let slot = Slot::default();
        let delivered = follow(&Config::default(), host, &slot, ssh.as_os_str(), patience).await;
        let sample = slot.lock().unwrap().map(|(sample, _)| sample);
        (delivered, sample, dir)
    }

    #[tokio::test]
    async fn samples_reach_the_slot_and_the_server_is_asked_for_them() {
        let (delivered, sample, dir) =
            run(&format!("printf 'not a sample\\n{LINE}\\n'"), "devbox").await;
        assert!(delivered);
        assert_eq!(sample, Metrics::parse(LINE));
        let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(args.contains("BatchMode=yes"), "{args}");
        assert!(args.contains("ForwardAgent=no"), "{args}");
        assert!(args.contains("ForwardX11=no"), "{args}");
        assert!(args.lines().any(|arg| arg == "devbox"), "{args}");
        assert!(args.contains("agent metrics"), "{args}");
    }

    #[tokio::test]
    async fn a_hostile_host_never_reaches_ssh() {
        let (delivered, sample, dir) = run("exit 0", "-oProxyCommand=evil").await;
        assert!(!delivered && sample.is_none());
        assert!(!dir.path().join("args").exists());
    }

    #[tokio::test]
    async fn a_peer_that_sends_no_samples_is_given_up_and_its_children_with_it() {
        // Silent, then chatty with nothing valid: both are dropped once the
        // wait for a sample runs out, and everything they started is gone.
        for script in [
            "sleep 30 & echo $! > \"$(dirname \"$0\")/child\"; wait",
            "sleep 30 & echo $! > \"$(dirname \"$0\")/child\"; while :; do echo noise; sleep 0.1; done",
            "sleep 30 & echo $! > \"$(dirname \"$0\")/child\"; yes noise",
        ] {
            let started = Instant::now();
            let (delivered, sample, dir) = run_with(script, "devbox", QUICK).await;
            assert!(!delivered && sample.is_none());
            assert!(started.elapsed() < Duration::from_secs(10), "{script}");
            // Under load the connection can be given up before the script
            // got as far as starting its child: then nothing was left behind.
            let Ok(child) = std::fs::read_to_string(dir.path().join("child")) else {
                continue;
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let alive = std::process::Command::new("kill")
                    .args(["-0", child.trim()])
                    .stderr(Stdio::null())
                    .status()
                    .unwrap()
                    .success();
                if !alive {
                    break;
                }
                assert!(Instant::now() < deadline, "{script}: child left running");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

    #[tokio::test]
    async fn a_connection_that_ends_is_opened_again_into_the_same_slot() {
        let dir = tempfile::tempdir().unwrap();
        // Each connection prints the line in `next`, then ends.
        let next = dir.path().join("next");
        std::fs::write(&next, format!("{LINE}\n")).unwrap();
        let ssh = fake_ssh(dir.path(), &format!("cat '{}'", next.display()));
        let slot = Slot::default();
        let _task = Task(tokio::spawn(watch(
            Config::default(),
            "devbox".into(),
            slot.clone(),
            ssh.into_os_string(),
            QUICK,
        )));
        let sample = |slot: &Slot| slot.lock().unwrap().map(|(sample, _)| sample);
        let deadline = Instant::now() + Duration::from_secs(10);
        while sample(&slot) != Metrics::parse(LINE) {
            assert!(Instant::now() < deadline, "no first sample");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let later = "1;8;900;1;2;1;2";
        std::fs::write(&next, format!("{later}\n")).unwrap();
        while sample(&slot) != Metrics::parse(later) {
            assert!(Instant::now() < deadline, "not reconnected");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn a_peer_faster_than_any_agent_is_dropped() {
        // With all the patience in the world, only the rate can end it.
        let patient = Patience {
            first: Duration::from_secs(60),
            next: Duration::from_secs(60),
        };
        let dir = tempfile::tempdir().unwrap();
        let ssh = fake_ssh(dir.path(), &format!("yes '{LINE}'"));
        let slot = Slot::default();
        let started = Instant::now();
        let delivered = follow(
            &Config::default(),
            "devbox",
            &slot,
            ssh.as_os_str(),
            patient,
        )
        .await;
        // It did deliver, but it was not followed for long.
        assert!(delivered);
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[tokio::test]
    async fn a_line_longer_than_any_sample_ends_the_connection() {
        let long = "1".repeat(LINE_LIMIT * 4);
        let started = Instant::now();
        let (delivered, sample, _dir) =
            run(&format!("printf '{long}\\n{LINE}\\n'; sleep 30"), "devbox").await;
        assert!(!delivered && sample.is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
