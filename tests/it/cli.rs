//! The command line as a person and as a remote client see it: help,
//! version, and the language they are printed in.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Runs `assh` with an empty home, only the given language variables, and a
/// `PATH` whose `ssh` is a fixture in that home, so no real program is run.
/// A run that does not finish in time is killed and fails the test.
fn assh(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let ssh = home.join("ssh");
    if !ssh.exists() {
        fs::write(&ssh, "#!/bin/sh\necho 'OpenSSH_fixture' >&2\n").unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_assh"));
    command
        .args(args)
        .env("HOME", home)
        .env("PATH", home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["ASSH_LANG", "LC_ALL", "LC_MESSAGES", "LANG"] {
        command.env_remove(name);
    }
    let mut child = command.envs(env.iter().copied()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("assh {args:?} did not finish in time");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}
fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn save_language(state: &Path, contents: &str) {
    fs::create_dir_all(state).unwrap();
    fs::write(state.join("settings.json"), contents).unwrap();
}

/// A client compares this line byte for byte to decide whether the agent
/// installed on a server matches its own version.
#[test]
fn version_line_never_depends_on_language_or_preferences() {
    let home = tempfile::tempdir().unwrap();
    let expected = concat!("assh ", env!("CARGO_PKG_VERSION"), "\n");
    let state = home.path().join("state");
    for settings in [None, Some(r#"{"language":"pt-BR"}"#), Some("not json")] {
        if let Some(contents) = settings {
            save_language(&state, contents);
        }
        for flag in ["--version", "-V"] {
            for env in [
                &[][..],
                &[("ASSH_LANG", "pt-BR")],
                &[("LANG", "pt_BR.UTF-8")],
            ] {
                let output = assh(
                    home.path(),
                    &["--state-dir", state.to_str().unwrap(), flag],
                    env,
                );
                assert_eq!(output.status.code(), Some(0), "{settings:?} {flag} {env:?}");
                assert_eq!(stdout(&output), expected, "{settings:?} {flag} {env:?}");
                assert!(output.stderr.is_empty(), "{}", stderr(&output));
            }
        }
    }
}

#[test]
fn help_language_follows_flag_then_variable_then_saved_choice_then_locale() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");
    let state_dir = state.to_str().unwrap();
    let language = |args: &[&str], env: &[(&str, &str)]| {
        let output = assh(home.path(), args, env);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let text = stdout(&output);
        match (text.contains("Usage:"), text.contains("Uso:")) {
            (true, false) => "en",
            (false, true) => "pt-BR",
            _ => panic!("unexpected help:\n{text}"),
        }
    };
    // Nothing set: English. Otherwise the locale decides.
    assert_eq!(language(&["--help"], &[]), "en");
    assert_eq!(language(&["--help"], &[("LANG", "pt_BR.UTF-8")]), "pt-BR");
    assert_eq!(language(&["--help"], &[("LANG", "C")]), "en");
    // A malformed preference file is ignored.
    save_language(&state, "{ broken");
    assert_eq!(
        language(
            &["--state-dir", state_dir, "--help"],
            &[("LANG", "pt_BR.UTF-8")]
        ),
        "pt-BR"
    );
    // The saved choice beats the locale, also for subcommand help.
    save_language(&state, r#"{"language":"pt-BR"}"#);
    let english_locale = [("LANG", "en_US.UTF-8")];
    assert_eq!(
        language(&["--state-dir", state_dir, "--help"], &english_locale),
        "pt-BR"
    );
    assert_eq!(
        language(
            &["--state-dir", state_dir, "connect", "--help"],
            &english_locale
        ),
        "pt-BR"
    );
    assert_eq!(
        language(
            &["help", "connect", "--state-dir", state_dir],
            &english_locale
        ),
        "pt-BR"
    );
    // ASSH_LANG beats the saved choice, and --lang beats ASSH_LANG.
    assert_eq!(
        language(
            &["--state-dir", state_dir, "--help"],
            &[("ASSH_LANG", "en")]
        ),
        "en"
    );
    assert_eq!(
        language(&["--lang", "pt-BR", "--help"], &[("ASSH_LANG", "en")]),
        "pt-BR"
    );
    assert_eq!(
        language(&["hosts", "--lang=en", "--help"], &[("ASSH_LANG", "pt-BR")]),
        "en"
    );
    // Help printed before a mistake is reached honours a language after it.
    assert_eq!(
        language(
            &["--help", "--bogus", "--lang", "pt-BR"],
            &[("ASSH_LANG", "en")]
        ),
        "pt-BR"
    );
    // Help that comes before --version is help, with the saved choice.
    assert_eq!(
        language(
            &["--state-dir", state_dir, "--help", "--version"],
            &english_locale
        ),
        "pt-BR"
    );
    // A repeated help flag is still help, in the requested language.
    assert_eq!(
        language(&["-hh", "--lang", "pt-BR"], &[("ASSH_LANG", "en")]),
        "pt-BR"
    );
}

/// Help must print even when the preferences path holds something that
/// would block or mislead a naive read.
#[test]
fn help_is_not_held_up_by_an_unusual_preferences_file() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");
    fs::create_dir_all(&state).unwrap();
    let settings = state.join("settings.json");
    let args = ["--state-dir", state.to_str().unwrap(), "--help"];
    let made = Command::new("mkfifo").arg(&settings).status().unwrap();
    assert!(made.success());
    let output = assh(home.path(), &args, &[("LANG", "pt_BR.UTF-8")]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("Uso:"));
    fs::remove_file(&settings).unwrap();
    // A link to a valid file is not a preference: the locale still decides.
    let elsewhere = home.path().join("elsewhere.json");
    fs::write(&elsewhere, r#"{"language":"pt-BR"}"#).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &settings).unwrap();
    let output = assh(home.path(), &args, &[("LANG", "en_US.UTF-8")]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("Usage:"));
}

#[test]
fn help_works_without_a_usable_configuration() {
    let home = tempfile::tempdir().unwrap();
    let broken = home.path().join("broken.toml");
    fs::write(&broken, "this is = not [valid").unwrap();
    for args in [
        &["--config", "/nonexistent/config.toml", "--help"][..],
        &["--config", broken.to_str().unwrap(), "--help"],
        &["--config", broken.to_str().unwrap(), "dashboard", "--help"],
        &["agent", "--help"],
        &["-h"],
    ] {
        let output = assh(home.path(), args, &[]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        assert!(stdout(&output).contains("Usage:"), "{args:?}");
    }
    // `assh help` reaches nested commands.
    let output = assh(home.path(), &["help", "agent", "list"], &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("Usage: assh agent list"));
    let output = assh(home.path(), &["help", "nope"], &[("ASSH_LANG", "pt-BR")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Comando desconhecido: nope"));
}

#[test]
fn check_reports_in_the_selected_language() {
    let home = tempfile::tempdir().unwrap();
    let ssh_config = home.path().join("ssh_config");
    fs::write(&ssh_config, "Host one two\n").unwrap();
    let config = home.path().join("config.toml");
    fs::write(
        &config,
        format!("ssh_config = {:?}\n", ssh_config.to_str().unwrap()),
    )
    .unwrap();
    let args = ["--config", config.to_str().unwrap(), "check"];
    let output = assh(home.path(), &args, &[("ASSH_LANG", "pt-BR")]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("OpenSSH_fixture"), "{text}");
    for expected in [
        "Configuração válida · 2 aliases · 0 túneis",
        "Configuração SSH: ",
        "Sem conexões de rede.",
    ] {
        assert!(text.contains(expected), "{expected:?} in\n{text}");
    }
    let text = stdout(&assh(home.path(), &args, &[]));
    for expected in [
        "Configuration is valid · 2 aliases · 0 tunnels",
        "SSH config: ",
        "No network connection was made.",
    ] {
        assert!(text.contains(expected), "{expected:?} in\n{text}");
    }
}

#[test]
fn errors_use_the_selected_language() {
    let home = tempfile::tempdir().unwrap();
    let missing = ["--config", "/nonexistent/config.toml", "hosts"];
    let output = assh(home.path(), &missing, &[("ASSH_LANG", "pt-BR")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("Arquivo de configuração não encontrado: /nonexistent"),
        "{}",
        stderr(&output)
    );
    let output = assh(home.path(), &missing, &[]);
    assert!(
        stderr(&output).contains("Configuration file not found: /nonexistent"),
        "{}",
        stderr(&output)
    );
    // Mistakes in the arguments are reported by the parser, with its exit code.
    let output = assh(home.path(), &["--bogus"], &[("ASSH_LANG", "pt-BR")]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!output.stderr.is_empty());
    let output = assh(home.path(), &["--lang", "xx", "hosts"], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("unsupported language 'xx' (available: en, pt-BR)"),
        "{}",
        stderr(&output)
    );
}
