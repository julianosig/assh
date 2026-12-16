//! The access password as a person and as a service manager meet it: the
//! first password, the wrong one, changing it, and the modes that must keep
//! working without any.
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const FIRST: &str = "the first long password";
const SECOND: &str = "another password, longer";

/// Runs `assh` in English with `input` on standard input, an empty home and
/// a fixture `ssh`. A run that does not finish in time fails the test.
fn assh(home: &Path, args: &[&str], input: &str) -> Output {
    let ssh = home.join("ssh");
    if !ssh.exists() {
        fs::write(&ssh, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let state = home.join("state");
    let mut child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["--state-dir", state.to_str().unwrap()])
        .args(args)
        .env("HOME", home)
        .env("PATH", home)
        .env("ASSH_LANG", "en")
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
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("assh {args:?} did not finish in time");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn vault(home: &Path) -> Vec<u8> {
    fs::read(home.join("state/vault")).unwrap_or_default()
}
fn sessions(home: &Path, password: &str) -> anyhow::Result<String> {
    assh::peek_sessions(&home.join("state"), password)
}

#[test]
fn the_first_password_is_chosen_twice_and_seals_the_old_history() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("state")).unwrap();
    let plaintext = home.path().join("state/sessions.json");
    fs::write(&plaintext, r#"[{"host":"prod","name":"old-session"}]"#).unwrap();
    let output = assh(home.path(), &["password"], &format!("{FIRST}\n{FIRST}\n"));
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("cannot be recovered"));
    assert!(!plaintext.exists());
    assert!(
        sessions(home.path(), FIRST)
            .unwrap()
            .contains("old-session")
    );
    assert!(sessions(home.path(), SECOND).is_err());
    let bytes = vault(home.path());
    for secret in ["old-session", "prod", FIRST] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    // Nothing a person typed is echoed back.
    assert!(!stderr(&output).contains(FIRST));
    assert!(output.stdout.is_empty());
}

#[test]
fn a_new_password_must_be_strong_and_typed_twice_alike() {
    for (input, expected) in [
        ("short\nshort\n".to_string(), "at least 12 characters"),
        (
            "aaaaaaaaaaaaaaaa\naaaaaaaaaaaaaaaa\n".to_string(),
            "repeated",
        ),
        (format!("{FIRST}\n{SECOND}\n"), "do not match"),
        (format!("{FIRST}\n"), "A password is required"),
        (String::new(), "A password is required"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let output = assh(home.path(), &["password"], &input);
        assert!(!output.status.success(), "{input:?}");
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
        assert!(vault(home.path()).is_empty(), "{input:?} left a vault");
    }
}

#[test]
fn changing_the_password_needs_the_current_one_and_keeps_the_history() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("state")).unwrap();
    fs::write(
        home.path().join("state/sessions.json"),
        r#"[{"host":"prod","name":"kept-session"}]"#,
    )
    .unwrap();
    assert!(
        assh(home.path(), &["password"], &format!("{FIRST}\n{FIRST}\n"))
            .status
            .success()
    );
    let before = vault(home.path());
    // A copy kept before a save that removed a tab opens with the old
    // password, so the change must take it away.
    let history = home.path().join("state/history");
    fs::create_dir(&history).unwrap();
    fs::set_permissions(&history, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(history.join("vault.1"), &before).unwrap();

    let wrong = assh(
        home.path(),
        &["password"],
        &format!("{SECOND}\n{SECOND}\n{SECOND}\n"),
    );
    assert!(!wrong.status.success());
    assert!(stderr(&wrong).contains("Wrong password"));
    assert_eq!(vault(home.path()), before);
    assert!(history.join("vault.1").exists());

    let changed = assh(
        home.path(),
        &["password"],
        &format!("{FIRST}\n{SECOND}\n{SECOND}\n"),
    );
    assert!(changed.status.success(), "{}", stderr(&changed));
    assert_eq!(
        String::from_utf8_lossy(&changed.stdout).trim(),
        "Password changed"
    );
    assert!(sessions(home.path(), FIRST).is_err());
    assert!(!history.join("vault.1").exists());
    assert!(
        sessions(home.path(), SECOND)
            .unwrap()
            .contains("kept-session")
    );
    // Nothing secret of the old vault survives: the vault id, the salt and
    // the wrapped key are the only runs of 32 hexadecimal digits in the
    // file, and none of them is in the new one.
    let after = vault(home.path());
    let material = |bytes: &[u8]| -> Vec<Vec<u8>> {
        bytes
            .windows(32)
            .filter(|window| window.iter().all(u8::is_ascii_hexdigit))
            .map(<[u8]>::to_vec)
            .collect()
    };
    let old = material(&before);
    assert!(!old.is_empty());
    assert!(material(&after).iter().all(|window| !old.contains(window)));
}

#[test]
fn supervision_needs_the_password_and_takes_it_from_standard_input() {
    let home = tempfile::tempdir().unwrap();
    let absent = assh(home.path(), &["supervise"], "");
    assert!(!absent.status.success());
    assert!(stderr(&absent).contains("A password is required"));
    assert!(
        assh(home.path(), &["password"], &format!("{FIRST}\n{FIRST}\n"))
            .status
            .success()
    );
    let wrong = assh(home.path(), &["supervise"], &format!("{SECOND}\n"));
    assert!(!wrong.status.success());
    assert!(stderr(&wrong).contains("Wrong password"));
}

#[test]
fn modes_that_touch_no_saved_state_ask_for_nothing() {
    let home = tempfile::tempdir().unwrap();
    // Even with a vault in place, and with no standard input to read.
    assert!(
        assh(home.path(), &["password"], &format!("{FIRST}\n{FIRST}\n"))
            .status
            .success()
    );
    for args in [&["hosts"][..], &["check"], &["--version"], &["help"]] {
        let output = assh(home.path(), args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        assert!(!stderr(&output).contains("assword"), "{args:?}");
    }
    // The remote side of a connection never has a password to give.
    let runtime = home.path().join("runtime");
    let output = assh(
        home.path(),
        &["agent", "--runtime", runtime.to_str().unwrap(), "list"],
        "",
    );
    assert!(!stderr(&output).contains("assword"), "{}", stderr(&output));
}
