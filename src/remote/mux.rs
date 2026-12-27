//! One SSH connection per server that uploads share, so that a paste does
//! not wait for a new login. This client owns it: it is started here, in a
//! session of its own, never by a command that happens to come first, and
//! it goes away with the client.
use crate::config::Config;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

/// How long the next start waits after a failed one, at first and at most:
/// a server that refuses keys is not asked again and again.
const RETRY_FIRST: Duration = Duration::from_secs(60);
const RETRY_MAX: Duration = Duration::from_secs(30 * 60);
/// A connection that ends sooner than this after it started failed to
/// start; one that ends later was lost, and is started again at once.
const SETTLED: Duration = Duration::from_secs(30);
/// The longest socket path: `sun_path` holds 104 bytes on macOS (108 on
/// Linux), OpenSSH first binds a name 17 bytes longer, and the name ends
/// in a NUL.
const SOCKET_MAX: usize = 104 - 17 - 1;
/// What the connection runs on the server: it reads the pipe this client
/// holds, so it ends, and the connection with it, when the client does.
const HOLD: &str = "exec cat >/dev/null";

enum State {
    Starting,
    Up {
        child: Box<tokio::process::Child>,
        socket: PathBuf,
        since: Instant,
        /// The wait before the next start, should this one have failed.
        delay: Duration,
    },
    Down {
        retry_at: Instant,
        delay: Duration,
    },
}

static MASTERS: OnceLock<Mutex<HashMap<String, State>>> = OnceLock::new();
fn lock() -> MutexGuard<'static, HashMap<String, State>> {
    MASTERS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}
fn key(config: &Config, host: &str) -> Option<String> {
    serde_json::to_string(&(config, host)).ok()
}

/// Starts the shared connection to `host` in the background, unless it is
/// there or on its way, so that the first upload finds it.
pub fn warm(config: &Config, host: &str) {
    connect(config, host, true);
}

/// The socket of the shared connection to `host`, while it is up. Once
/// warmed, a connection that went away is started again for next time.
pub fn socket(config: &Config, host: &str) -> Option<PathBuf> {
    connect(config, host, false)
}

/// The options that make ssh use the shared connection at `socket`, given
/// before any other: OpenSSH keeps the first value of an option. With
/// `ControlMaster=no`, a socket that is gone means a connection of its own.
pub fn client_args(socket: &Path) -> [String; 4] {
    [
        "-o".into(),
        "ControlMaster=no".into(),
        "-o".into(),
        format!("ControlPath={}", socket.display()),
    ]
}

fn connect(config: &Config, host: &str, start: bool) -> Option<PathBuf> {
    let key = key(config, host)?;
    let mut masters = lock();
    let now = Instant::now();
    let delay = match masters.get_mut(&key) {
        None if !start => return None,
        None => RETRY_FIRST,
        Some(State::Starting) => return None,
        Some(State::Up {
            child,
            socket,
            since,
            delay,
        }) => match child.try_wait() {
            Ok(None) => return Some(socket.clone()),
            _ if since.elapsed() < SETTLED => {
                let delay = *delay;
                masters.insert(
                    key,
                    State::Down {
                        retry_at: now + delay,
                        delay: (delay * 2).min(RETRY_MAX),
                    },
                );
                return None;
            }
            _ => RETRY_FIRST,
        },
        Some(State::Down { retry_at, .. }) if now < *retry_at => return None,
        Some(State::Down { delay, .. }) => *delay,
    };
    // Outside a runtime there is nothing to run the start on.
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    masters.insert(key.clone(), State::Starting);
    drop(masters);
    let (config, host) = (config.clone(), host.to_owned());
    runtime.spawn(async move {
        let state = match begin(&config, &host).await {
            Some((child, socket)) => State::Up {
                child: Box::new(child),
                socket,
                since: Instant::now(),
                delay,
            },
            None => State::Down {
                retry_at: Instant::now() + delay,
                delay: (delay * 2).min(RETRY_MAX),
            },
        };
        let mut masters = lock();
        if matches!(masters.get(&key), Some(State::Starting)) {
            masters.insert(key, state);
        } else if let State::Up { child, socket, .. } = state {
            // Forgotten meanwhile: the aliases changed under it.
            end(&child, socket);
        }
    });
    None
}

async fn begin(config: &Config, host: &str) -> Option<(tokio::process::Child, PathBuf)> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let socket = tokio::task::spawn_blocking(move || {
        socket_path(
            &std::env::temp_dir(),
            crate::platform::effective_uid(),
            std::process::id(),
            number,
        )
    })
    .await
    .ok()??;
    let base = crate::remote::ssh::ssh_command(config, host, HOLD).ok()?;
    let mut command = std::process::Command::new("ssh");
    command
        .args(master_args(&socket))
        .args(base.get_args())
        // A ProxyJump child does not inherit BatchMode; it must not open a
        // graphical password prompt either.
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // A session of its own: no cancellation of a command reaches it or its
    // ProxyCommand, and it never reads the user's terminal.
    crate::platform::detach_session(&mut command);
    let child = tokio::process::Command::from(command).spawn().ok()?;
    Some((child, socket))
}

/// The options of the shared connection itself, given before the common
/// ones, which turn sharing off for every other connection. It never
/// forwards the local agent or display, whatever the host's configuration
/// says.
fn master_args(socket: &Path) -> Vec<String> {
    [
        "ControlMaster=yes".to_owned(),
        "ControlPersist=no".to_owned(),
        format!("ControlPath={}", socket.display()),
        "ForwardAgent=no".to_owned(),
        "ForwardX11=no".to_owned(),
    ]
    .into_iter()
    .flat_map(|option| ["-o".to_owned(), option])
    .collect()
}

/// A new socket path in a private directory of `temp`, none when the
/// directory is not ours alone or the path could not be passed to ssh as
/// it is. Blocking: call it off the runtime.
fn socket_path(temp: &Path, uid: u32, pid: u32, number: u64) -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let dir = temp.join(format!("assh-{uid}-ssh"));
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return None,
    }
    let metadata = std::fs::symlink_metadata(&dir).ok()?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.permissions().mode() & 0o777 != 0o700
    {
        return None;
    }
    let socket = dir.join(format!("{pid}-{number}"));
    // Nothing ssh would expand (`%`, `~`, `${`) or split (spaces).
    let text = socket.to_str()?;
    if text.len() > SOCKET_MAX
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte))
    {
        return None;
    }
    // One left by an earlier process with this number would stop the bind.
    match std::fs::remove_file(&socket) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    Some(socket)
}

/// Ends a shared connection and removes its socket, which a killed ssh
/// leaves behind.
fn end(child: &tokio::process::Child, socket: PathBuf) {
    if let Some(pid) = child.id() {
        crate::platform::kill_process_group(pid);
    }
    let remove = move || {
        let _ = std::fs::remove_file(socket);
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(remove)),
        Err(_) => remove(),
    }
}

/// Ends the shared connection to `host`, which failed to open a channel:
/// it is dead for every upload. The next one starts it again.
pub fn discard(config: &Config, host: &str) {
    let Some(key) = key(config, host) else {
        return;
    };
    let mut masters = lock();
    if let Some(State::Up { child, socket, .. }) = masters.get(&key) {
        end(child, socket.clone());
        masters.insert(
            key,
            State::Down {
                retry_at: Instant::now(),
                delay: RETRY_FIRST,
            },
        );
    }
}

/// Ends every shared connection: the aliases they were opened with may
/// now name other servers.
pub fn forget_all() {
    for (_, state) in lock().drain() {
        if let State::Up { child, socket, .. } = state {
            end(&child, socket);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_lives_in_a_private_directory_and_is_passed_as_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let uid = crate::platform::effective_uid();
        let socket = socket_path(temp.path(), uid, 42, 7).unwrap();
        assert_eq!(socket, temp.path().join(format!("assh-{uid}-ssh/42-7")));
        let dir = socket.parent().unwrap();
        assert_eq!(
            std::fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // A leftover at the same path is cleared for the bind.
        std::fs::write(&socket, "").unwrap();
        assert_eq!(socket_path(temp.path(), uid, 42, 7), Some(socket.clone()));
        assert!(!socket.exists());
        // A directory others may enter, or another user's, is not used.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(socket_path(temp.path(), uid, 42, 7), None);
        assert_eq!(socket_path(temp.path(), uid.wrapping_add(1), 42, 7), None);
        // Nor one that is a link to somewhere else.
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::set_permissions(elsewhere.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let linked = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(
            elsewhere.path(),
            linked.path().join(format!("assh-{uid}-ssh")),
        )
        .unwrap();
        assert_eq!(socket_path(linked.path(), uid, 42, 7), None);
    }

    #[test]
    fn a_path_ssh_would_expand_split_or_not_bind_is_not_used() {
        let uid = crate::platform::effective_uid();
        for name in ["with space", "per%cent", "home~", "dollar${x}"] {
            let temp = tempfile::tempdir().unwrap();
            let odd = temp.path().join(name);
            std::fs::create_dir(&odd).unwrap();
            assert_eq!(socket_path(&odd, uid, 1, 1), None, "{name}");
        }
        let temp = tempfile::tempdir().unwrap();
        let deep = temp.path().join("d".repeat(SOCKET_MAX));
        // Too long for a socket, whatever the system allows for a folder.
        if std::fs::create_dir(&deep).is_ok() {
            assert_eq!(socket_path(&deep, uid, 1, 1), None);
        }
    }

    #[test]
    fn sharing_options_come_first_and_never_forward() {
        let socket = Path::new("/tmp/assh-1-ssh/2-3");
        assert_eq!(
            client_args(socket),
            [
                "-o",
                "ControlMaster=no",
                "-o",
                "ControlPath=/tmp/assh-1-ssh/2-3"
            ]
        );
        let master = master_args(socket);
        assert_eq!(master[..2], ["-o", "ControlMaster=yes"]);
        for option in ["ControlPersist=no", "ForwardAgent=no", "ForwardX11=no"] {
            assert!(master.iter().any(|arg| arg == option), "{option}");
        }
    }

    #[tokio::test]
    async fn an_ended_connection_takes_its_group_and_socket_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("1-1");
        std::fs::write(&socket, "").unwrap();
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", "sleep 30 & wait"]);
        crate::platform::detach_session(&mut command);
        let mut child = tokio::process::Command::from(command).spawn().unwrap();
        end(&child, socket.clone());
        let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!status.success());
        let deadline = Instant::now() + Duration::from_secs(10);
        while socket.exists() {
            assert!(Instant::now() < deadline, "the socket stayed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[test]
    fn nothing_is_shared_with_a_server_that_was_never_warmed() {
        let config = Config::default();
        assert_eq!(socket(&config, "never-warmed"), None);
        // Outside a runtime nothing starts, and nothing is held either.
        warm(&config, "never-warmed");
        assert_eq!(socket(&config, "never-warmed"), None);
    }
}
