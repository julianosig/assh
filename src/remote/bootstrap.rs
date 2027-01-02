//! First-connection installation from trusted binaries bundled with the client.
use crate::i18n;
use crate::{
    config::Config,
    remote::ssh::{remote_command, shell_path, ssh_command},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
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
    inventory: Option<Inventory>,
}
/// The shells a server's agent knows, by name, and whether each ended. A
/// name it does not list is unknown to it: killed, or never started.
pub type Inventory = HashMap<String, bool>;

/// What a preparation learnt of the server's shells.
pub enum Shells {
    /// The inventory was not asked for.
    Unchecked,
    /// The agent is not running: it holds no shell, and attaching starts it.
    AgentStopped,
    Listed(Inventory),
}
#[derive(Default)]
struct HostEntry {
    state: tokio::sync::Mutex<PreparedHost>,
    /// The inventory must be asked again before it is used: a shell may
    /// have ended since, even while a query is under way.
    stale: std::sync::atomic::AtomicBool,
}
type HostCache = HashMap<String, Arc<HostEntry>>;
static HOSTS: OnceLock<Mutex<HostCache>> = OnceLock::new();

/// The servers whose agent is being sent right now, so that a screen
/// waiting on one can say it is updating, not stuck.
/// Each counts the updates under way, as a host forgotten meanwhile may
/// start a second one.
static UPDATING: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

/// Whether this client is sending its agent to `host` right now.
pub fn updating(config: &Config, host: &str) -> bool {
    serde_json::to_string(&(config, host)).is_ok_and(|key| {
        UPDATING
            .get()
            .is_some_and(|set| set.lock().unwrap().contains_key(&key))
    })
}

/// Marks `host` as updating until dropped, whichever way the update ends.
struct Updating(Option<String>);
impl Updating {
    fn start(config: &Config, host: &str) -> Self {
        let key = serde_json::to_string(&(config, host)).ok();
        if let Some(key) = &key {
            UPDATING
                .get_or_init(Mutex::default)
                .lock()
                .unwrap()
                .entry(key.clone())
                .and_modify(|count| *count += 1)
                .or_insert(1);
        }
        Self(key)
    }
}
impl Drop for Updating {
    fn drop(&mut self) {
        if let (Some(key), Some(set)) = (&self.0, UPDATING.get()) {
            let mut set = set.lock().unwrap_or_else(|poison| poison.into_inner());
            if let Some(count) = set.get_mut(key) {
                *count -= 1;
                if *count == 0 {
                    set.remove(key);
                }
            }
        }
    }
}

pub fn invalidate(config: &Config, host: &str) {
    if let (Some(hosts), Ok(key)) = (HOSTS.get(), serde_json::to_string(&(config, host))) {
        hosts.lock().unwrap().remove(&key);
    }
}

/// Makes the next preparation for `host` ask its agent's inventory again,
/// keeping the installation check. Tabs of one host that refresh together
/// share the query, which runs under the host's lock.
pub fn refresh_inventory(config: &Config, host: &str) {
    if let (Some(hosts), Ok(key)) = (HOSTS.get(), serde_json::to_string(&(config, host)))
        && let Some(entry) = hosts.lock().unwrap().get(&key)
    {
        entry
            .stale
            .store(true, std::sync::atomic::Ordering::Relaxed);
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
pub async fn prepare(config: &Config, host: &str, inspect_sessions: bool) -> Result<Shells> {
    let key = serde_json::to_string(&(config, host))?;
    let entry = {
        let mut hosts = HOSTS.get_or_init(Mutex::default).lock().unwrap();
        hosts.entry(key).or_default().clone()
    };
    let mut state = entry.state.lock().await;
    if entry
        .stale
        .swap(false, std::sync::atomic::Ordering::Relaxed)
    {
        state.inventory = None;
    }
    if !state.installed {
        ensure_remote(config, host).await?;
        state.installed = true;
    }
    if inspect_sessions && state.inventory.is_none() {
        let command = remote_command(config, &["agent", "list"]);
        let output = run_ssh(ssh_command(config, host, &command)?, None).await?;
        if !output.status.success() {
            // A stopped daemon has no inventory yet. Attach can start it;
            // absence is not evidence that a particular saved shell ended.
            let stderr = String::from_utf8_lossy(&output.stderr);
            if agent_stopped(output.status.code(), &stderr) {
                return Ok(Shells::AgentStopped);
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
        state.inventory = Some(sessions.into_iter().map(|s| (s.name, s.ended)).collect());
    }
    Ok(match &state.inventory {
        Some(inventory) => Shells::Listed(inventory.clone()),
        None => Shells::Unchecked,
    })
}

/// A shell the server's agent holds open, as the dashboard offers it to
/// join.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Shell {
    pub name: String,
    /// How many terminals are attached to it now.
    #[serde(default)]
    pub clients: usize,
    #[serde(default)]
    ended: bool,
    /// The title this computer gave it, when it was one of its tabs: the
    /// server keeps no title.
    #[serde(skip)]
    pub title: Option<String>,
}

/// Why the shells on a server could not be listed.
#[derive(Debug)]
pub enum ShellsError {
    /// The server could not be prepared, as opening a tab there needs: a
    /// new tab would fail the same way.
    Unprepared(anyhow::Error),
    /// The server is ready, but its list could not be read.
    Unlisted(anyhow::Error),
}

/// The shells open on `host`, after installing or updating its agent as
/// opening a tab does. An agent that is not running holds none.
pub async fn shells(config: &Config, host: &str) -> Result<Vec<Shell>, ShellsError> {
    prepare(config, host, false)
        .await
        .map_err(ShellsError::Unprepared)?;
    list_shells(config, host)
        .await
        .map_err(ShellsError::Unlisted)
}

async fn list_shells(config: &Config, host: &str) -> Result<Vec<Shell>> {
    let command = remote_command(config, &["agent", "list"]);
    let output = run_ssh(ssh_command(config, host, &command)?, None).await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if agent_stopped(output.status.code(), &stderr) {
            return Ok(vec![]);
        }
        bail!((i18n::t().msg.sessions_query_failed)(stderr.trim()));
    }
    parse_shells(&output.stdout)
}

/// The live shells in an agent's list. A name this client would not give a
/// shell, or one that reads as an option, is not offered: the server chose
/// it, and it goes into commands.
fn parse_shells(reply: &[u8]) -> Result<Vec<Shell>> {
    let shells: Vec<Shell> =
        serde_json::from_slice(reply).context(i18n::t().msg.agent_response_invalid)?;
    Ok(shells
        .into_iter()
        .filter(|shell| {
            !shell.ended && crate::agent::valid_name(&shell.name) && !shell.name.starts_with('-')
        })
        .collect())
}

/// Kills the process group of a command left behind, `ProxyCommand`
/// included; cleared once the command has exited.
pub(crate) struct ProcessGroup(pub(crate) Option<u32>);
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            crate::platform::kill_process_group(pid);
        }
    }
}

/// The most a command run here may print on each stream: what the server
/// answers is read whole, so a server that never stops is cut off.
const OUTPUT_LIMIT: u64 = 4 << 20;

/// Reads `reader` to its end into `into`, or stops the command's process
/// group past [`OUTPUT_LIMIT`], which ends the other stream and the wait.
async fn bounded(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    into: &mut Vec<u8>,
    pid: Option<u32>,
) -> std::io::Result<()> {
    reader.take(OUTPUT_LIMIT + 1).read_to_end(into).await?;
    if into.len() as u64 > OUTPUT_LIMIT {
        if let Some(pid) = pid {
            crate::platform::kill_process_group(pid);
        }
        return Err(std::io::Error::other(i18n::t().msg.ssh_output_too_long));
    }
    Ok(())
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
    let pid = child.id();
    let (status, read_out, read_err, sent) = tokio::join!(
        child.wait(),
        bounded(&mut stdout, &mut out, pid),
        bounded(&mut stderr, &mut err, pid),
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

/// The `--version` line of this build; a server's agent that prints it
/// speaks the same protocol with its daemon and with this client.
const VERSION_LINE: &str = concat!("assh ", env!("CARGO_PKG_VERSION"));

/// A server whose agent is newer than this client. It is never replaced by
/// an older one, and this client stops there until it is updated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outdated {
    pub host: String,
    /// The server's version, `A.B.C` in plain decimals.
    pub theirs: String,
}
impl std::fmt::Display for Outdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::t().msg.remote_version_newer)
    }
}
impl std::error::Error for Outdated {}

/// What updates assh on this computer; the same as in the messages.
pub const INSTALL_COMMAND: &str = "curl -fsSL https://assh.space/install.sh | sh";

/// The [`Outdated`] behind `error`, whatever context was added to it.
pub fn outdated(error: &anyhow::Error) -> Option<&Outdated> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<Outdated>())
}

/// The oldest agent this build replaces on its own: from here on the agent
/// speaks the protocol this build speaks, so a daemon left running on an
/// older file keeps working with it. A change to that protocol must raise
/// this to its own version.
const UPGRADES_FROM: (u64, u64, u64) = (0, 1, 0);

/// The version in a `--version` line: `assh A.B.C` in plain decimals, and
/// nothing else.
fn version(line: &str) -> Option<(u64, u64, u64)> {
    let mut parts = line.strip_prefix("assh ")?.split('.');
    let mut next = || {
        let part = parts.next()?;
        let plain = part.bytes().all(|b| b.is_ascii_digit())
            && !part.is_empty()
            && (part == "0" || !part.starts_with('0'));
        plain.then(|| part.parse::<u64>().ok()).flatten()
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Prints the installed agent's version line (or `ASSH_MISSING`), the
/// system and architecture, and, when a hashing tool exists, the SHA-256 of
/// the installed file.
fn probe_command(destination: &str) -> String {
    format!(
        "{SHA256} dst={destination}; if [ -e \"$dst\" ]; then v=$(\"$dst\" --version 2>/dev/null) || v={UNUSABLE}; case \"$v\" in *\"\n\"*|'') v={UNUSABLE};; esac; printf '%s\\n' \"$v\"; else printf 'ASSH_MISSING\\n'; fi; uname -s; uname -m; if [ -f \"$dst\" ]; then assh_sha256 \"$dst\" | {{ read -r h _ && printf 'ASSH_SHA256 %s\\n' \"$h\"; }} || true; fi"
    )
}

/// Defines `assh_sha256 FILE`, which prints `<hex digest> ...` for FILE with
/// whichever tool the server has, or fails when it has none. The file goes
/// in on standard input, so no tool sees its name, whatever it contains.
const SHA256: &str = "assh_sha256() { sha256sum < \"$1\" 2>/dev/null || shasum -a 256 < \"$1\" 2>/dev/null || openssl dgst -sha256 -r < \"$1\" 2>/dev/null; };";

/// What the replacement script prints on standard error when it refuses:
/// protocol between this client and the script, shown translated.
const DIRECTORY: &str = "ASSH_UPDATE_DIRECTORY";
const DAMAGED: &str = "ASSH_UPDATE_DAMAGED";
const BROKEN: &str = "ASSH_UPDATE_BROKEN";
/// The installed agent changed since it was looked at: another client
/// updated it meanwhile, and its update is not undone.
const RACED: &str = "ASSH_UPDATE_RACED";
/// What the probe prints for an installed agent whose `--version` fails or
/// says more than one line.
const UNUSABLE: &str = "ASSH_UNUSABLE";

/// What the probe found on the server.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    /// The installed agent's version line, or `None` when nothing is there.
    version: Option<String>,
    os: String,
    arch: String,
    /// The installed file's SHA-256, when the server could compute it.
    sha256: Option<String>,
}

fn parse_probe(reply: &str) -> Result<Found> {
    let lines: Vec<&str> = reply.lines().map(str::trim_end).collect();
    let first = *lines.first().context(i18n::t().msg.server_no_os)?;
    let os = lines
        .get(1)
        .context(i18n::t().msg.server_no_os)?
        .to_string();
    let arch = lines
        .get(2)
        .context(i18n::t().msg.server_no_arch)?
        .to_string();
    let sha256 = lines
        .iter()
        .find_map(|line| line.strip_prefix("ASSH_SHA256 "))
        .map(str::to_ascii_lowercase)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    Ok(Found {
        version: (first != "ASSH_MISSING").then(|| first.to_string()),
        os,
        arch,
        sha256,
    })
}

/// What to do about the server's agent.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Already this build, or nothing better can be told: leave it.
    Keep,
    /// Nothing is installed.
    Install,
    /// The same version but another build: replace it in place.
    Replace,
    /// An older version that speaks this protocol: replaced by this build.
    Upgrade,
    /// A newer version: never replaced by an older one.
    Newer,
    /// A version that may speak another protocol with the daemon that holds
    /// the open sessions, or none that can be read: not replaced behind
    /// their back.
    Mismatch,
}

/// `ours` is the SHA-256 of what this client would install there, if it
/// has anything to install for that system.
fn plan(found: &Found, ours: Option<&str>) -> Plan {
    match (&found.version, ours, &found.sha256) {
        (None, _, _) => Plan::Install,
        (Some(line), _, _) if line != VERSION_LINE => {
            let (Some(theirs), Some(this)) = (version(line), version(VERSION_LINE)) else {
                return Plan::Mismatch;
            };
            match theirs.cmp(&this) {
                std::cmp::Ordering::Greater => Plan::Newer,
                std::cmp::Ordering::Less if theirs >= UPGRADES_FROM && ours.is_some() => {
                    Plan::Upgrade
                }
                _ => Plan::Mismatch,
            }
        }
        (Some(_), Some(ours), Some(theirs)) if ours != theirs => Plan::Replace,
        _ => Plan::Keep,
    }
}

async fn ensure_remote(config: &Config, host: &str) -> Result<()> {
    if !config.auto_install {
        return Ok(());
    }
    let probe = probe_command(&shell_path(&config.remote_binary));
    let output = run_ssh(ssh_command(config, host, &probe)?, None).await?;
    if !output.status.success() {
        bail!((i18n::t().msg.remote_check_failed)(
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let found = parse_probe(&String::from_utf8(output.stdout)?)?;
    // A server this client has no agent for (one deployed by hand, say)
    // keeps what it has, as long as it is the same version.
    let payload = payload(&found.os, &found.arch);
    let ours = match &payload {
        Ok(payload) => Some(digest(payload).await?),
        Err(_) => None,
    };
    let plan = plan(&found, ours.as_deref());
    let _updating = matches!(plan, Plan::Install | Plan::Upgrade | Plan::Replace)
        .then(|| Updating::start(config, host));
    match plan {
        Plan::Keep => Ok(()),
        Plan::Mismatch => bail!(i18n::t().msg.remote_version_mismatch),
        Plan::Newer => Err(Outdated {
            host: host.to_owned(),
            theirs: found
                .version
                .as_deref()
                .and_then(|line| line.strip_prefix("assh "))
                .unwrap_or_default()
                .to_owned(),
        }
        .into()),
        Plan::Install => install(config, host, payload?).await,
        // The old version cannot be used: an upgrade that fails stops here.
        Plan::Upgrade => {
            let ours = ours.context(i18n::t().msg.remote_version_mismatch)?;
            replace(config, host, payload?, &ours, &found).await
        }
        // The agent there works with this client already: an update that
        // cannot be made (a directory the user may not write, say) leaves it
        // in place instead of stopping the connection.
        Plan::Replace => {
            if let (Some(ours), Ok(payload)) = (ours, payload) {
                let _ = replace(config, host, payload, &ours, &found).await;
            }
            Ok(())
        }
    }
}

/// The SHA-256 of a payload, in lowercase hex, computed off the runtime and
/// once per file for the life of the process.
async fn digest(payload: &Payload) -> Result<String> {
    static DIGESTS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let key = match payload {
        Payload::Bytes(bytes) => format!("embedded:{}", bytes.len()),
        Payload::File(path) => format!("file:{}", path.display()),
    };
    if let Some(known) = DIGESTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .get(&key)
    {
        return Ok(known.clone());
    }
    let hex = match payload {
        Payload::Bytes(bytes) => {
            let bytes: &'static [u8] = bytes;
            tokio::task::spawn_blocking(move || hex(&crate::vault::sha256(bytes))).await?
        }
        Payload::File(path) => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || {
                std::fs::read(&path).map(|bytes| hex(&crate::vault::sha256(&bytes)))
            })
            .await??
        }
    };
    DIGESTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .insert(key, hex.clone());
    Ok(hex)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Puts this build in place of `found`, another build of this version or
/// an older version. The upload goes to a new private file beside the
/// destination, made by mktemp so it cannot be a file or link planted in
/// advance; it replaces the destination only once its digest and its
/// version line are exactly this build's, and only if the destination is
/// still what the probe found: another client that updated it meanwhile
/// keeps its update. Renaming over the destination leaves a running daemon
/// on the old file, so the sessions it holds stay open.
fn replace_command(destination: &str, sha256: &str, found: &Found) -> String {
    let expected = shell_words::quote(sha256);
    let version = shell_words::quote(VERSION_LINE);
    let before = shell_words::quote(found.version.as_deref().unwrap_or(UNUSABLE));
    // Without a digest from the probe, its version line is all there is.
    let (digest, changed) = match &found.sha256 {
        Some(digest) => (
            "c=$(assh_sha256 \"$dst\" | { read -r c _ && printf '%s' \"$c\"; }) || c=; ",
            format!("[ \"$c\" != {} ]", shell_words::quote(digest)),
        ),
        None => ("", "false".to_string()),
    };
    format!(
        "set -eu; umask 077; {SHA256} dst={destination}; case \"$dst\" in */*) dir=\"${{dst%/*}}\";; *) dir=.;; esac; if [ -d \"$dst\" ]; then echo {DIRECTORY} >&2; exit 1; fi; tmp=$(mktemp \"$dir/.assh-update.XXXXXX\"); trap 'rm -f -- \"$tmp\"' EXIT; cat > \"$tmp\"; chmod 700 \"$tmp\"; h=$(assh_sha256 \"$tmp\" | {{ read -r h _ && printf '%s' \"$h\"; }}) || h=; if [ \"$h\" != {expected} ]; then echo {DAMAGED} >&2; exit 1; fi; v=$(\"$tmp\" --version) || v=; if [ \"$v\" != {version} ]; then echo {BROKEN} >&2; exit 1; fi; b=$(\"$dst\" --version 2>/dev/null) || b=; {digest}if [ \"$b\" != {before} ] || {changed}; then echo {RACED} >&2; exit 1; fi; mv -f -- \"$tmp\" \"$dst\"; trap - EXIT; \"$dst\" --version"
    )
}

async fn replace(
    config: &Config,
    host: &str,
    payload: Payload,
    sha256: &str,
    found: &Found,
) -> Result<()> {
    let command = replace_command(&shell_path(&config.remote_binary), sha256, found);
    let output = run_ssh(ssh_command(config, host, &command)?, Some(payload)).await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = &i18n::t().msg;
        let reason = [
            (DIRECTORY, msg.agent_update_directory),
            (DAMAGED, msg.agent_update_damaged),
            (BROKEN, msg.agent_update_broken),
            (RACED, msg.agent_update_raced),
        ]
        .into_iter()
        .find(|(marker, _)| stderr.lines().any(|line| line.trim() == *marker))
        .map_or_else(|| stderr.trim().to_string(), |(_, text)| text.to_string());
        bail!((msg.auto_install_failed)(&reason));
    }
    if String::from_utf8_lossy(&output.stdout).trim() != VERSION_LINE {
        bail!(i18n::t().msg.remote_version_unexpected);
    }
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
    fn a_server_is_updating_until_the_last_of_its_updates_ends() {
        let config = Config::default();
        let host = "updating-test-host";
        assert!(!updating(&config, host));
        let first = Updating::start(&config, host);
        let second = Updating::start(&config, host);
        assert!(updating(&config, host) && !updating(&config, "other"));
        drop(first);
        assert!(updating(&config, host));
        drop(second);
        assert!(!updating(&config, host));
    }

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
    /// Runs `command` with sh as a server would, in `home`, with `input`.
    fn run_remote(home: &std::path::Path, command: &str, input: &[u8]) -> Output {
        use std::io::Write;
        let mut child = Command::new("sh")
            .args(["-c", command])
            .current_dir(home)
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    }

    /// An executable that prints `version` for `--version`.
    fn agent(version: &str) -> Vec<u8> {
        format!("#!/bin/sh\nprintf '%s\\n' '{version}'\n").into_bytes()
    }

    #[test]
    fn a_newer_server_is_told_apart_through_any_context() {
        let error = anyhow::Error::from(Outdated {
            host: "fixture".into(),
            theirs: "9.0.0".into(),
        })
        .context("opening the tab");
        assert_eq!(
            outdated(&error).map(|found| found.theirs.as_str()),
            Some("9.0.0")
        );
        assert!(outdated(&anyhow::anyhow!("another failure")).is_none());
    }

    #[test]
    fn the_probe_reports_what_is_there_and_its_digest() {
        let home = tempfile::tempdir().unwrap();
        let destination = "~/.local/bin/assh";
        let probe = probe_command(&shell_path(destination));
        let missing =
            parse_probe(&String::from_utf8(run_remote(home.path(), &probe, b"").stdout).unwrap())
                .unwrap();
        assert_eq!(missing.version, None);
        assert!(!missing.os.is_empty() && !missing.arch.is_empty());
        assert_eq!(missing.sha256, None);
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let bytes = agent(VERSION_LINE);
        std::fs::write(bin.join("assh"), &bytes).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("assh"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let found =
            parse_probe(&String::from_utf8(run_remote(home.path(), &probe, b"").stdout).unwrap())
                .unwrap();
        assert_eq!(found.version.as_deref(), Some(VERSION_LINE));
        assert_eq!(found.sha256, Some(hex(&crate::vault::sha256(&bytes))));
    }

    #[test]
    fn only_another_build_of_the_same_version_is_replaced() {
        let found = |version: Option<&str>, sha256: Option<&str>| Found {
            version: version.map(str::to_string),
            os: "Linux".into(),
            arch: "x86_64".into(),
            sha256: sha256.map(str::to_string),
        };
        let (ours, theirs) = ("a".repeat(64), "b".repeat(64));
        assert_eq!(plan(&found(None, None), Some(&ours)), Plan::Install);
        assert_eq!(
            plan(&found(Some(VERSION_LINE), Some(&ours)), Some(&ours)),
            Plan::Keep
        );
        assert_eq!(
            plan(&found(Some(VERSION_LINE), Some(&theirs)), Some(&ours)),
            Plan::Replace
        );
        // Nothing to compare with: left as it is, never an error.
        assert_eq!(
            plan(&found(Some(VERSION_LINE), None), Some(&ours)),
            Plan::Keep
        );
        assert_eq!(
            plan(&found(Some(VERSION_LINE), Some(&theirs)), None),
            Plan::Keep
        );
        // A version before the protocol this build speaks, or one that
        // cannot be read, may speak another with the running daemon.
        for line in [
            "assh 0.0.9",
            "assh 0.1",
            "assh 0.1.0.1",
            "assh 0.1.x",
            "assh 0.1.+0",
            "assh 0.01.0",
            "assh 0.1.0 ",
            "ASSH_UNUSABLE",
        ] {
            assert_eq!(
                plan(&found(Some(line), Some(&theirs)), Some(&ours)),
                Plan::Mismatch,
                "{line}"
            );
        }
        let (major, minor, patch) = version(VERSION_LINE).unwrap();
        // An older one from that protocol on is upgraded, if there is
        // something to put in its place; a newer one is never downgraded.
        if (major, minor, patch) > UPGRADES_FROM {
            let line = format!(
                "assh {}.{}.{}",
                UPGRADES_FROM.0, UPGRADES_FROM.1, UPGRADES_FROM.2
            );
            assert_eq!(
                plan(&found(Some(&line), Some(&theirs)), Some(&ours)),
                Plan::Upgrade
            );
            assert_eq!(plan(&found(Some(&line), None), Some(&ours)), Plan::Upgrade);
            assert_eq!(
                plan(&found(Some(&line), Some(&theirs)), None),
                Plan::Mismatch
            );
        }
        for newer in [
            format!("assh {major}.{minor}.{}", patch + 1),
            format!("assh {major}.{}.0", minor + 1),
            format!("assh {}.0.0", major + 1),
        ] {
            assert_eq!(
                plan(&found(Some(&newer), Some(&theirs)), Some(&ours)),
                Plan::Newer
            );
        }
        // A reply with junk where the digest goes has no digest.
        let reply = "assh 0.1.0\nLinux\nx86_64\nASSH_SHA256 not-a-digest\n";
        assert_eq!(parse_probe(reply).unwrap().sha256, None);
        assert!(parse_probe("assh 0.1.0\n").is_err());
    }

    #[test]
    fn a_replacement_lands_whole_or_not_at_all() {
        use std::os::unix::fs::PermissionsExt;
        // A destination with a space, a leading dash, a backslash and a
        // newline in its directory.
        for destination in [
            "~/.local/bin/assh",
            "~/-odd dir/assh",
            "~/back\\slash\nline/assh",
            "~/ends in a newline\n/assh",
        ] {
            let home = tempfile::tempdir().unwrap();
            let path = home.path().join(destination.trim_start_matches("~/"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let old = agent(VERSION_LINE);
            std::fs::write(&path, &old).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            let shell = shell_path(destination);
            // What the probe found there.
            let before = found_at(VERSION_LINE, &old);
            let leftovers = |dir: &std::path::Path| {
                std::fs::read_dir(dir)
                    .unwrap()
                    .filter(|e| {
                        e.as_ref()
                            .unwrap()
                            .file_name()
                            .to_string_lossy()
                            .starts_with(".assh-update")
                    })
                    .count()
            };
            let new = format!(
                "{}# another build\n",
                String::from_utf8(agent(VERSION_LINE)).unwrap()
            )
            .into_bytes();
            let digest = hex(&crate::vault::sha256(&new));
            // Damaged on the way: the old agent stays, nothing is left over.
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &digest, &before),
                &new[..new.len() - 3],
            );
            assert!(!output.status.success(), "{destination}");
            assert!(String::from_utf8_lossy(&output.stderr).contains(DAMAGED));
            assert_eq!(std::fs::read(&path).unwrap(), old, "{destination}");
            assert_eq!(leftovers(path.parent().unwrap()), 0);
            // One that prints the right line but fails: refused too.
            let failing = format!(
                "{}exit 3\n",
                String::from_utf8(agent(VERSION_LINE)).unwrap()
            )
            .into_bytes();
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &hex(&crate::vault::sha256(&failing)), &before),
                &failing,
            );
            assert!(!output.status.success(), "{destination}");
            assert!(String::from_utf8_lossy(&output.stderr).contains(BROKEN));
            assert_eq!(std::fs::read(&path).unwrap(), old, "{destination}");
            // A build that does not print this version: refused as well.
            let wrong = agent("assh 9.9.9");
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &hex(&crate::vault::sha256(&wrong)), &before),
                &wrong,
            );
            assert!(!output.status.success(), "{destination}");
            assert_eq!(std::fs::read(&path).unwrap(), old, "{destination}");
            // Another client put another build there since the probe: its
            // build stays, and nothing is left over.
            let theirs = agent("assh 99.0.0");
            std::fs::write(&path, &theirs).unwrap();
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &digest, &before),
                &new,
            );
            assert!(!output.status.success(), "{destination}");
            assert!(String::from_utf8_lossy(&output.stderr).contains(RACED));
            assert_eq!(std::fs::read(&path).unwrap(), theirs, "{destination}");
            assert_eq!(leftovers(path.parent().unwrap()), 0);
            // The same version line from another file counts as a change
            // too, when the probe had the file's digest.
            let same_line = format!(
                "{}# yet another build\n",
                String::from_utf8(old.clone()).unwrap()
            );
            std::fs::write(&path, &same_line).unwrap();
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &digest, &before),
                &new,
            );
            assert!(String::from_utf8_lossy(&output.stderr).contains(RACED));
            std::fs::write(&path, &old).unwrap();
            // The right bytes replace it, and it answers with this version.
            let output = run_remote(
                home.path(),
                &replace_command(&shell, &digest, &before),
                &new,
            );
            assert!(
                output.status.success(),
                "{destination}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), VERSION_LINE);
            assert_eq!(std::fs::read(&path).unwrap(), new, "{destination}");
            assert_eq!(leftovers(path.parent().unwrap()), 0);
        }
        // A directory where the agent should be is never replaced.
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/bin/assh")).unwrap();
        let new = agent(VERSION_LINE);
        let output = run_remote(
            home.path(),
            &replace_command(
                &shell_path("~/.local/bin/assh"),
                &hex(&crate::vault::sha256(&new)),
                &found_at(VERSION_LINE, &new),
            ),
            &new,
        );
        assert!(!output.status.success());
        assert!(home.path().join(".local/bin/assh").is_dir());
    }

    /// What the probe reports for `bytes` installed with `line`.
    fn found_at(line: &str, bytes: &[u8]) -> Found {
        Found {
            version: Some(line.into()),
            os: "Linux".into(),
            arch: "x86_64".into(),
            sha256: Some(hex(&crate::vault::sha256(bytes))),
        }
    }

    #[test]
    fn the_probe_reads_an_installed_version_and_an_unusable_agent() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let shell = shell_path("~/.local/bin/assh");
        let new = agent(VERSION_LINE);
        let digest = hex(&crate::vault::sha256(&new));
        for (old, probed) in [("assh 0.1.0", Some("assh 0.1.0")), ("assh 0.0.1", None)] {
            let bytes = agent(old);
            std::fs::write(bin.join("assh"), &bytes).unwrap();
            std::fs::set_permissions(bin.join("assh"), std::fs::Permissions::from_mode(0o700))
                .unwrap();
            let found = parse_probe(
                &String::from_utf8(run_remote(home.path(), &probe_command(&shell), b"").stdout)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(found.version.as_deref(), Some(old));
            if probed.is_none() {
                // Below the protocol this build speaks: left alone.
                assert_eq!(plan(&found, Some(&digest)), Plan::Mismatch);
                continue;
            }
            // The script takes it only when the probe saw what is there.
            let output = run_remote(home.path(), &replace_command(&shell, &digest, &found), &new);
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(std::fs::read(bin.join("assh")).unwrap(), new);
        }
        // An agent whose --version fails, or says two lines, is unusable,
        // whatever it printed.
        for script in [
            "#!/bin/sh\nprintf '%s\\n' 'assh 0.1.0'\nexit 3\n".to_string(),
            "#!/bin/sh\nprintf 'assh 0.1.0\\nmore\\n'\n".into(),
        ] {
            std::fs::write(bin.join("assh"), &script).unwrap();
            let found = parse_probe(
                &String::from_utf8(run_remote(home.path(), &probe_command(&shell), b"").stdout)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(found.version.as_deref(), Some(UNUSABLE), "{script}");
            assert!(!found.os.is_empty() && !found.arch.is_empty());
            assert_eq!(plan(&found, Some(&digest)), Plan::Mismatch);
        }
    }

    #[test]
    fn only_live_shells_with_names_this_client_gives_are_offered() {
        let reply = br#"[{"name":"assh-1","pid":7,"ended":false,"clients":1},
            {"name":"assh-2","ended":true,"clients":0},
            {"name":"bad name; rm -rf ~","ended":false,"clients":0},
            {"name":"-o","ended":false},
            {"name":"assh-3"}]"#;
        let shells = parse_shells(reply).unwrap();
        let names: Vec<(&str, usize)> = shells
            .iter()
            .map(|s| (s.name.as_str(), s.clients))
            .collect();
        assert_eq!(names, [("assh-1", 1), ("assh-3", 0)]);
        let many = format!(
            "[{}]",
            (0..150)
                .map(|i| format!(r#"{{"name":"assh-{i}","ended":false}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert_eq!(parse_shells(many.as_bytes()).unwrap().len(), 150);
        assert!(parse_shells(b"READY").is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_command_that_prints_without_end_is_cut_off() {
        // Endless output on stdout, then on stderr: neither is kept whole,
        // and neither wait hangs.
        for script in ["yes", "yes >&2"] {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let error =
                tokio::time::timeout(std::time::Duration::from_secs(10), run_ssh(command, None))
                    .await
                    .expect("the command was not stopped")
                    .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(i18n::t().msg.ssh_output_too_long),
                "{error}"
            );
        }
        // Under the limit, all of it.
        let mut command = Command::new("sh");
        command.args(["-c", "printf done"]);
        assert_eq!(run_ssh(command, None).await.unwrap().stdout, b"done");
    }

    #[test]
    fn unsupported_architecture_is_explicit() {
        assert!(payload("UnknownOS", "x86_64").is_err());
    }
}
