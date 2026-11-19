//! The backup as two people's machines would use it: two installations
//! with different passwords sharing one object in a bucket.
//!
//! The bucket is a listener on the loopback interface inside this test
//! process, speaking just enough of the S3 protocol; nothing leaves the
//! machine.
use super::lifecycle::{PASSWORD, Workspace, fixture, wait_until};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const LAPTOP: &str = "the laptop's own password";
const DESKTOP: &str = "the desktop has another";

/// One object with ETags and conditional writes.
struct Bucket {
    endpoint: String,
    object: Arc<Mutex<Option<Vec<u8>>>>,
}
fn bucket() -> Bucket {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let object = Arc::new(Mutex::new(None::<Vec<u8>>));
    let shared = object.clone();
    thread::spawn(move || {
        let mut version = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                head.push_str(&line.to_ascii_lowercase());
            }
            let header = |name: &str| {
                head.lines()
                    .find_map(|line| line.strip_prefix(&format!("{name}: ")))
                    .map(|value| value.trim().to_string())
            };
            let length = header("content-length").map_or(0, |n| n.parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut object = shared.lock().unwrap();
            let etag = format!("\"v{version}\"");
            let empty = |status: &str| {
                format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .into_bytes()
            };
            let reply = if head.starts_with("get ") {
                match object.as_ref() {
                    Some(bytes) => {
                        let mut reply = format!(
                            "HTTP/1.1 200 OK\r\netag: {etag}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .into_bytes();
                        reply.extend_from_slice(bytes);
                        reply
                    }
                    None => empty("404 Not Found"),
                }
            } else {
                let allowed = match (header("if-none-match"), header("if-match")) {
                    (Some(any), _) if any == "*" => object.is_none(),
                    (_, Some(expected)) => object.is_some() && expected == etag,
                    _ => false,
                };
                if allowed {
                    *object = Some(body);
                    version += 1;
                    empty("200 OK")
                } else {
                    empty("412 Precondition Failed")
                }
            };
            let _ = stream.write_all(&reply);
        }
    });
    Bucket { endpoint, object }
}

/// A machine: a home directory with an SSH setup of its own.
fn machine(key: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join(".ssh")).unwrap();
    fs::write(
        home.path().join(".ssh/config"),
        "Host prod\n  IdentityFile ~/.ssh/id_ed25519\n",
    )
    .unwrap();
    fs::write(home.path().join(".ssh/id_ed25519"), key).unwrap();
    fs::set_permissions(
        home.path().join(".ssh/id_ed25519"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let ssh = home.path().join("ssh");
    fs::write(&ssh, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    home
}

/// Runs `assh` on a machine with `input` on standard input.
fn assh(home: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["--state-dir", home.join("state").to_str().unwrap()])
        .args(args)
        .env("HOME", home)
        .env("PATH", home)
        .env("ASSH_LANG", "en")
        // A proxy that cannot be reached: the bucket is on this machine, so
        // a request that went looking for the proxy would fail.
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("assh {args:?} did not finish in time");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}
fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}
fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn ok(output: Output) -> String {
    assert!(output.status.success(), "{}{}", out(&output), err(&output));
    out(&output)
}
/// The answers `backup setup` reads after the password: endpoint, bucket,
/// object name (default), access key, secret, installation name.
fn answers(bucket: &Bucket, label: &str) -> String {
    format!(
        "{}\nbackups\n\nAKIAEXAMPLE\nthe secret access key\n{label}\n",
        bucket.endpoint
    )
}

#[test]
fn two_installations_with_different_passwords_share_one_backup() {
    let bucket = bucket();
    let laptop = machine("LAPTOP PRIVATE KEY");
    let desktop = machine("DESKTOP PRIVATE KEY");

    // The laptop has no password yet: it chooses one, then starts the backup.
    let setup = ok(assh(
        laptop.path(),
        &["backup", "setup"],
        &format!("{LAPTOP}\n{LAPTOP}\n{}", answers(&bucket, "laptop")),
    ));
    assert!(setup.contains("this installation starts it"), "{setup}");
    assert!(setup.contains("Backup created with"), "{setup}");
    let stored = bucket.object.lock().unwrap().clone().unwrap();
    for secret in [
        "LAPTOP PRIVATE KEY",
        "id_ed25519",
        "prod",
        "laptop",
        LAPTOP,
        "the secret access key",
    ] {
        assert!(
            !stored.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "{secret:?} is readable in the bucket"
        );
    }
    // Neither does this machine keep the credentials in the clear.
    let vault = fs::read(laptop.path().join("state/vault")).unwrap();
    for secret in ["the secret access key", "AKIAEXAMPLE", "backups"] {
        assert!(!vault.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }

    // The desktop has another password. With a wrong one for the existing
    // backup it is turned away and the bucket is untouched.
    let refused = assh(
        desktop.path(),
        &["backup", "setup"],
        &format!(
            "{DESKTOP}\n{DESKTOP}\n{}not an enrolled password\n",
            answers(&bucket, "desktop")
        ),
    );
    assert!(!refused.status.success());
    assert!(
        err(&refused).contains("Wrong password"),
        "{}",
        err(&refused)
    );
    assert_eq!(bucket.object.lock().unwrap().as_ref(), Some(&stored));

    // With the laptop's password entered once, it joins.
    let joined = ok(assh(
        desktop.path(),
        &["backup", "setup"],
        &format!("{DESKTOP}\n{}{LAPTOP}\n", answers(&bucket, "desktop")),
    ));
    assert!(joined.contains("Joined the existing backup"), "{joined}");
    assert!(joined.contains("Backup updated"), "{joined}");

    // Each installation now opens the backup with its own password.
    for (home, password) in [(laptop.path(), LAPTOP), (desktop.path(), DESKTOP)] {
        let status = ok(assh(home, &["backup", "status"], &format!("{password}\n")));
        assert!(status.contains("2 enrolled passwords"), "{status}");
        assert!(status.contains("laptop: 1 snapshots"), "{status}");
        assert!(status.contains("desktop: 1 snapshots"), "{status}");
        // The bucket is plain HTTP on this machine: no key exchange took
        // place, so none is claimed.
        assert!(!status.contains("Transport"), "{status}");
    }

    // The desktop gets the laptop's files back, staged in a new directory.
    let target = desktop.path().join("restored");
    let restored = ok(assh(
        desktop.path(),
        &[
            "backup",
            "restore",
            "--from",
            "laptop",
            "--to",
            target.to_str().unwrap(),
        ],
        &format!("{DESKTOP}\n"),
    ));
    assert!(restored.contains("Snapshot of laptop"), "{restored}");
    let key = target.join("home/.ssh/id_ed25519");
    assert_eq!(fs::read_to_string(&key).unwrap(), "LAPTOP PRIVATE KEY");
    assert_eq!(
        fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Its own key was not replaced by the restore.
    assert_eq!(
        fs::read_to_string(desktop.path().join(".ssh/id_ed25519")).unwrap(),
        "DESKTOP PRIVATE KEY"
    );
    // Restoring into the same place again is refused.
    let again = assh(
        desktop.path(),
        &["backup", "restore", "--to", target.to_str().unwrap()],
        &format!("{DESKTOP}\n"),
    );
    assert!(!again.status.success());

    // Nothing changed, so backing up again writes nothing.
    let before = bucket.object.lock().unwrap().clone();
    let unchanged = ok(assh(
        laptop.path(),
        &["backup", "sync"],
        &format!("{LAPTOP}\n"),
    ));
    assert!(unchanged.contains("already up to date"), "{unchanged}");
    assert_eq!(*bucket.object.lock().unwrap(), before);
}

#[test]
fn rekeying_shuts_out_the_other_installation_until_it_joins_again() {
    let bucket = bucket();
    let laptop = machine("LAPTOP PRIVATE KEY");
    let desktop = machine("DESKTOP PRIVATE KEY");
    ok(assh(
        laptop.path(),
        &["backup", "setup"],
        &format!("{LAPTOP}\n{LAPTOP}\n{}", answers(&bucket, "laptop")),
    ));
    ok(assh(
        desktop.path(),
        &["backup", "setup"],
        &format!(
            "{DESKTOP}\n{DESKTOP}\n{}{LAPTOP}\n",
            answers(&bucket, "desktop")
        ),
    ));

    let rekeyed = ok(assh(
        laptop.path(),
        &["backup", "rekey"],
        &format!("{LAPTOP}\n"),
    ));
    assert!(rekeyed.contains("new key"), "{rekeyed}");
    let status = ok(assh(
        laptop.path(),
        &["backup", "status"],
        &format!("{LAPTOP}\n"),
    ));
    assert!(status.contains("1 enrolled passwords"), "{status}");
    // Both histories survived the new key.
    assert!(status.contains("desktop: 1 snapshots"), "{status}");

    let before = bucket.object.lock().unwrap().clone();
    let shut_out = assh(desktop.path(), &["backup", "sync"], &format!("{DESKTOP}\n"));
    assert!(!shut_out.status.success());
    assert!(
        err(&shut_out).contains("assh backup setup"),
        "{}",
        err(&shut_out)
    );
    assert_eq!(*bucket.object.lock().unwrap(), before);

    let rejoined = ok(assh(
        desktop.path(),
        &["backup", "setup"],
        &format!("{DESKTOP}\n{}{LAPTOP}\n", answers(&bucket, "desktop")),
    ));
    assert!(
        rejoined.contains("Joined the existing backup"),
        "{rejoined}"
    );
    let status = ok(assh(
        desktop.path(),
        &["backup", "status"],
        &format!("{DESKTOP}\n"),
    ));
    assert!(status.contains("2 enrolled passwords"), "{status}");
}

#[test]
fn a_changed_password_keeps_opening_the_backup_and_the_old_one_stops() {
    let bucket = bucket();
    let laptop = machine("LAPTOP PRIVATE KEY");
    ok(assh(
        laptop.path(),
        &["backup", "setup"],
        &format!("{LAPTOP}\n{LAPTOP}\n{}", answers(&bucket, "laptop")),
    ));
    let changed = ok(assh(
        laptop.path(),
        &["password"],
        &format!("{LAPTOP}\n{DESKTOP}\n{DESKTOP}\n"),
    ));
    assert!(changed.contains("Password changed"), "{changed}");
    assert!(changed.contains("assh backup rekey"), "{changed}");
    let synced = ok(assh(
        laptop.path(),
        &["backup", "sync"],
        &format!("{DESKTOP}\n"),
    ));
    assert!(synced.contains("Backup updated"), "{synced}");

    // A new machine can join only with the new password.
    let other = machine("OTHER PRIVATE KEY");
    let mine = "a third password, unrelated";
    let with_old = assh(
        other.path(),
        &["backup", "setup"],
        &format!("{mine}\n{mine}\n{}{LAPTOP}\n", answers(&bucket, "other")),
    );
    assert!(
        !with_old.status.success(),
        "the old password still opened it"
    );
    let with_new = ok(assh(
        other.path(),
        &["backup", "setup"],
        &format!("{mine}\n{}{DESKTOP}\n", answers(&bucket, "other")),
    ));
    assert!(
        with_new.contains("Joined the existing backup"),
        "{with_new}"
    );
}

#[test]
fn backup_commands_explain_what_is_missing() {
    let laptop = machine("LAPTOP PRIVATE KEY");
    let unconfigured = assh(
        laptop.path(),
        &["backup", "sync"],
        &format!("{LAPTOP}\n{LAPTOP}\n"),
    );
    assert!(!unconfigured.status.success());
    assert!(err(&unconfigured).contains("assh backup setup"));

    // An endpoint that is not HTTPS is refused before anything is sent.
    let plain = assh(
        laptop.path(),
        &["backup", "setup"],
        &format!("{LAPTOP}\nhttp://storage.example.com\nb\n\nk\ns\nl\n"),
    );
    assert!(!plain.status.success());
    assert!(err(&plain).contains("https://"), "{}", err(&plain));

    // A bucket that vanished is not silently started over.
    let bucket = bucket();
    ok(assh(
        laptop.path(),
        &["backup", "setup"],
        &format!("{LAPTOP}\n{}", answers(&bucket, "laptop")),
    ));
    *bucket.object.lock().unwrap() = None;
    let gone = assh(laptop.path(), &["backup", "sync"], &format!("{LAPTOP}\n"));
    assert!(!gone.status.success());
    assert!(err(&gone).contains("--recreate"), "{}", err(&gone));
    assert!(bucket.object.lock().unwrap().is_none());
    let recreated = ok(assh(
        laptop.path(),
        &["backup", "sync", "--recreate"],
        &format!("{LAPTOP}\n"),
    ));
    assert!(recreated.contains("Backup created"), "{recreated}");
}

#[test]
fn entering_the_password_in_the_dashboard_brings_the_backup_up_to_date() {
    let bucket = bucket();
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    let key = dir.path().join(".ssh/id_ed25519");
    fs::create_dir_all(key.parent().unwrap()).unwrap();
    fs::write(&key, "FIRST PRIVATE KEY").unwrap();
    let config = dir.path().join("config.toml");
    ok(assh(
        dir.path(),
        &["--config", config.to_str().unwrap(), "backup", "setup"],
        &format!("{PASSWORD}\n{PASSWORD}\n{}", answers(&bucket, "laptop")),
    ));
    let stored = || bucket.object.lock().unwrap().clone().unwrap();
    let after_setup = stored();

    // Opening the dashboard asks for the password, and the password is
    // what a backup needs: it runs without being asked for.
    fs::write(&key, "SECOND PRIVATE KEY").unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| stored() != after_setup);
    workspace.wait_text("updated:");
    let after_start = stored();

    // The backup key asks for the password again, and Esc declines.
    fs::write(&key, "THIRD PRIVATE KEY").unwrap();
    workspace.send(b"b");
    workspace.wait_text("BACKUP");
    workspace.send(b"\x1b");
    workspace.wait_text("dashboard");
    // That nothing was written for the declined prompt is checked at the
    // end, by counting snapshots: a backup it had started would be one more.

    // A wrong password backs nothing up; the right one does.
    workspace.send(b"b");
    workspace.wait_text("BACKUP");
    workspace.send(b"not the password\r");
    workspace.wait_text("Wrong");
    assert_eq!(stored(), after_start);
    workspace.send(format!("{PASSWORD}\r").as_bytes());
    wait_until(|| stored() != after_start);
    workspace.wait_text("updated:");
    workspace.quit();

    // The three versions of the key are three snapshots, newest first.
    let target = dir.path().join("restored");
    ok(assh(
        dir.path(),
        &[
            "--config",
            config.to_str().unwrap(),
            "backup",
            "restore",
            "--to",
            target.to_str().unwrap(),
        ],
        &format!("{PASSWORD}\n"),
    ));
    assert_eq!(
        fs::read_to_string(target.join("home/.ssh/id_ed25519")).unwrap(),
        "THIRD PRIVATE KEY"
    );
    let status = ok(assh(
        dir.path(),
        &["backup", "status"],
        &format!("{PASSWORD}\n"),
    ));
    assert!(status.contains("laptop: 3 snapshots"), "{status}");
}
