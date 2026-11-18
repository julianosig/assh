//! First-connection installation from trusted binaries bundled with the client.
use crate::i18n;
use crate::{
    config::Config,
    remote::ssh::{remote_command, shell_path, ssh_command},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex, OnceLock},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

include!(concat!(env!("OUT_DIR"), "/agent_payloads.rs"));

pub async fn ensure(config: &Config, host: &str) -> Result<()> {
    prepare(config, host, false).await.map(|_| ())
}

#[derive(Default)]
struct PreparedHost {
    installed: bool,
    ended: Option<HashSet<String>>,
}
type HostCache = HashMap<String, Arc<tokio::sync::Mutex<PreparedHost>>>;
static HOSTS: OnceLock<Mutex<HostCache>> = OnceLock::new();

pub fn invalidate(config: &Config, host: &str) {
    if let (Some(hosts), Ok(key)) = (HOSTS.get(), serde_json::to_string(&(config, host))) {
        hosts.lock().unwrap().remove(&key);
    }
}

/// Whether a failed `agent list` only means that no daemon is running yet.
/// A stopped daemon has no inventory, which says nothing about saved shells;
/// any other failure must not be mistaken for it.
fn agent_stopped(code: Option<i32>, stderr: &str) -> bool {
    // The agent exits through `main`, which prints the error on a line of its
    // own. Requiring the whole line keeps other errors that merely mention
    // the text, such as one quoting a path, from being read as a stop.
    let report = format!("Error: {}", crate::agent::UNAVAILABLE);
    code == Some(1) && stderr.lines().any(|line| line == report)
}

/// Shared, cancellable preparation. Each host is probed once per client run.
pub async fn prepare(
    config: &Config,
    host: &str,
    inspect_sessions: bool,
) -> Result<HashSet<String>> {
    let key = serde_json::to_string(&(config, host))?;
    let entry = {
        let mut hosts = HOSTS.get_or_init(Mutex::default).lock().unwrap();
        hosts.entry(key).or_default().clone()
    };
    let mut state = entry.lock().await;
    if !state.installed {
        ensure_remote(config, host).await?;
        state.installed = true;
    }
    if inspect_sessions && state.ended.is_none() {
        let command = remote_command(config, &["agent", "list"]);
        let output = run_ssh(ssh_command(config, host, &command)?, None).await?;
        if !output.status.success() {
            // A stopped daemon has no inventory yet. Attach can start it;
            // absence is not evidence that a particular saved shell ended.
            let stderr = String::from_utf8_lossy(&output.stderr);
            if agent_stopped(output.status.code(), &stderr) {
                return Ok(HashSet::new());
            }
            bail!((i18n::t().msg.sessions_query_failed)(stderr.trim()));
        }
        #[derive(serde::Deserialize)]
        struct Remote {
            name: String,
            ended: bool,
        }
        let sessions: Vec<Remote> =
            serde_json::from_slice(&output.stdout).context(i18n::t().msg.agent_response_invalid)?;
        state.ended = Some(
            sessions
                .into_iter()
                .filter(|s| s.ended)
                .map(|s| s.name)
                .collect(),
        );
    }
    Ok(state.ended.clone().unwrap_or_default())
}

struct ProcessGroup(Option<u32>);
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            crate::platform::kill_process_group(pid);
        }
    }
}

async fn run_ssh(mut command: Command, payload: Option<Payload>) -> Result<Output> {
    use std::os::unix::process::CommandExt;
    command
        .stdin(if payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .spawn()?;
    let mut group = ProcessGroup(child.id());
    let mut stdout = child.stdout.take().context(i18n::t().msg.ssh_no_stdout)?;
    let mut stderr = child.stderr.take().context(i18n::t().msg.ssh_no_stderr)?;
    let input = child.stdin.take();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let send = async move {
        if let (Some(mut input), Some(payload)) = (input, payload) {
            match payload {
                Payload::Bytes(bytes) => input.write_all(bytes).await?,
                Payload::File(path) => {
                    tokio::io::copy(&mut tokio::fs::File::open(path).await?, &mut input).await?;
                }
            }
            input.shutdown().await?;
        }
        Ok::<_, std::io::Error>(())
    };
    let (status, read_out, read_err, sent) = tokio::join!(
        child.wait(),
        stdout.read_to_end(&mut out),
        stderr.read_to_end(&mut err),
        send
    );
    let status = status?;
    group.0 = None;
    read_out?;
    read_err?;
    if status.success() {
        sent?;
    }
    Ok(Output {
        status,
        stdout: out,
        stderr: err,
    })
}

pub async fn output(
    config: &Config,
    host: &str,
    command: &str,
    file: Option<PathBuf>,
) -> Result<Output> {
    run_ssh(ssh_command(config, host, command)?, file.map(Payload::File)).await
}

async fn ensure_remote(config: &Config, host: &str) -> Result<()> {
    if !config.auto_install {
        return Ok(());
    }
    let dst = shell_path(&config.remote_binary);
    let probe = format!(
        "dst={dst}; if [ -e \"$dst\" ]; then \"$dst\" --version; else printf 'ASSH_MISSING\\n'; uname -s; uname -m; fi"
    );
    let output = run_ssh(ssh_command(config, host, &probe)?, None).await?;
    if !output.status.success() {
        bail!((i18n::t().msg.remote_check_failed)(
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let reply = String::from_utf8(output.stdout)?;
    let lines: Vec<_> = reply.lines().collect();
    if lines.first() == Some(&concat!("assh ", env!("CARGO_PKG_VERSION"))) {
        return Ok(());
    }
    if lines.first() != Some(&"ASSH_MISSING") {
        bail!(i18n::t().msg.remote_version_mismatch);
    }
    let os = *lines.get(1).context(i18n::t().msg.server_no_os)?;
    let arch = *lines.get(2).context(i18n::t().msg.server_no_arch)?;
    let payload = payload(os, arch)?;
    install(config, host, payload).await?;
    Ok(())
}

enum Payload {
    Bytes(&'static [u8]),
    File(PathBuf),
}
fn payload(os: &str, arch: &str) -> Result<Payload> {
    let local_os = match std::env::consts::OS {
        "macos" => "Darwin",
        "linux" => "Linux",
        other => other,
    };
    let target_arch = match arch {
        "arm64" => "aarch64",
        "amd64" => "x86_64",
        other => other,
    };
    if os == local_os && target_arch == std::env::consts::ARCH {
        return Ok(Payload::File(std::env::current_exe()?));
    }
    if os == "Linux"
        && target_arch == "x86_64"
        && let Some(bytes) = LINUX_X86_64
    {
        return Ok(Payload::Bytes(bytes));
    }
    // Development/unbundled clients can use a sibling agent; distributed macOS
    // binaries embed this payload and do not depend on this fallback.
    let label = match (os, target_arch) {
        ("Linux", "x86_64") => "assh-linux-x86_64",
        _ => {
            bail!((i18n::t().msg.no_bundled_agent)(os, arch))
        }
    };
    let path = std::env::current_exe()?
        .parent()
        .context(i18n::t().msg.exe_dir_unavailable)?
        .join(label);
    if path.is_file() {
        return Ok(Payload::File(path));
    }
    if cfg!(debug_assertions) {
        let development = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dist")
            .join(label);
        if development.is_file() {
            return Ok(Payload::File(development));
        }
    }
    bail!((i18n::t().msg.client_without_agent)(os, arch, label))
}

async fn install(config: &Config, host: &str, payload: Payload) -> Result<()> {
    let destination = shell_path(&config.remote_binary);
    // Never replace a destination another connection installed in the meantime.
    let remote = format!(
        "set -eu; umask 077; dst={destination}; mkdir -p \"$(dirname \"$dst\")\"; tmp=\"$dst.upload.$$\"; trap 'rm -f \"$tmp\"' EXIT; cat > \"$tmp\"; chmod 700 \"$tmp\"; \"$tmp\" --version >/dev/null; if [ ! -e \"$dst\" ]; then ln \"$tmp\" \"$dst\" 2>/dev/null || [ -e \"$dst\" ]; fi; \"$dst\" --version"
    );
    let output = run_ssh(ssh_command(config, host, &remote)?, Some(payload)).await?;
    if !output.status.success() {
        bail!((i18n::t().msg.auto_install_failed)(
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if String::from_utf8_lossy(&output.stdout).trim() != concat!("assh ", env!("CARGO_PKG_VERSION"))
    {
        bail!(i18n::t().msg.remote_version_unexpected);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_protocol_marker_means_a_stopped_agent() {
        // What `assh agent list` prints when no daemon is running.
        let stopped = "Error: Agente indisponível\n\nCaused by:\n    No such file or directory";
        assert!(agent_stopped(Some(1), stopped));
        // ssh may add its own lines around the agent's report.
        assert!(agent_stopped(
            Some(1),
            "Warning: Permanently added 'host' to known hosts.\r\nError: Agente indisponível\r\n"
        ));
        // The same exit code with any other diagnostic is a real failure,
        // whatever language the remote side speaks.
        for other in [
            "Error: The agent is already running",
            // The marker inside another message, here as part of a path.
            "Error: The runtime must be a private directory of the user: /tmp/Agente indisponível",
            "Error: Agente indisponível: unexpected suffix",
            "Error: Agente indisponível ",
            " Error: Agente indisponível",
            "Agente indisponível",
            "Error: Runtime precisa ser um diretório privado do usuário: /tmp/x",
            "Error: The runtime must be a private directory of the user: /tmp/x",
            "",
        ] {
            assert!(!agent_stopped(Some(1), other), "{other:?}");
        }
        assert!(!agent_stopped(Some(255), stopped));
        assert!(!agent_stopped(None, stopped));
    }
    #[test]
    fn unsupported_architecture_is_explicit() {
        assert!(payload("UnknownOS", "x86_64").is_err());
    }
}
