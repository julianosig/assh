//! Exercise real process/PTY boundaries with a fake ssh executable. Never connects to a server.
use portable_pty::{CommandBuilder, PtySize};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn fixture(script: &str, tunnels: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let routing = "#!/bin/sh\ncase \"$*\" in *'agent list'*) if [ -f \"$ASSH_TEST_DIR/remote-sessions.json\" ]; then cat \"$ASSH_TEST_DIR/remote-sessions.json\"; else printf '[]\\n'; fi; exit 0;; esac\n";
    fs::write(
        dir.path().join("ssh"),
        script.replacen("#!/bin/sh\n", routing, 1),
    )
    .unwrap();
    fs::set_permissions(dir.path().join("ssh"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        dir.path().join("ssh_config"),
        "Host fixture\n  HostName example.invalid\n",
    )
    .unwrap();
    let config = format!(
        "auto_install = false\nssh_config = {:?}\n{}",
        dir.path().join("ssh_config").to_str().unwrap(),
        if tunnels {
            "[[tunnels]]\nname = 'test'\nhost = 'fixture'\nkind = 'local'\nforward = '127.0.0.1:15432:localhost:5432'\n"
        } else {
            ""
        }
    );
    fs::write(dir.path().join("config.toml"), config).unwrap();
    dir
}

fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for process lifecycle"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

fn lines(path: &Path) -> usize {
    fs::read_to_string(path).unwrap_or_default().lines().count()
}

#[test]
fn tunnel_reconnects_and_releases_child_on_shutdown() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$$\" >> \"$ASSH_TEST_DIR/starts\"\nif [ ! -f \"$ASSH_TEST_DIR/failed\" ]; then\n touch \"$ASSH_TEST_DIR/failed\"\n echo 'connection lost' >&2\n exit 255\nfi\necho 'Authenticated to fixture' >&2\nexec sleep 30\n",
        true,
    );
    let mut process = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args([
            "--config",
            dir.path().join("config.toml").to_str().unwrap(),
            "--state-dir",
            dir.path().join("state").to_str().unwrap(),
            "supervise",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env("ASSH_TEST_DIR", dir.path())
        .env("ASSH_LANG", "en")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until(|| lines(&dir.path().join("starts")) >= 2);
    let pids = fs::read_to_string(dir.path().join("starts")).unwrap();
    let tunnel_pid = pids.lines().last().unwrap();
    assert!(
        Command::new("/bin/kill")
            .args(["-TERM", &process.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    wait_until(|| process.try_wait().unwrap().is_some());
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", tunnel_pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success(),
        "ssh child leaked"
    );
}

struct Workspace {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    input: Box<dyn Write + Send>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    _output: mpsc::Receiver<Vec<u8>>,
}
impl Workspace {
    fn wait_text(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains(text) {
            assert!(Instant::now() < deadline, "missing {text}");
            match self._output.recv_timeout(Duration::from_millis(200)) {
                Ok(bytes) => output.extend(bytes),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(error) => panic!(
                    "missing {text}: {error}: {}",
                    String::from_utf8_lossy(&output)
                ),
            }
        }
    }
    fn start(dir: &Path) -> Self {
        Self::start_mode(dir, false)
    }
    fn start_mode(dir: &Path, connect: bool) -> Self {
        // The assertions read English text whatever the host locale is.
        Self::start_with(dir, connect, Some("en"))
    }
    /// With `lang` unset the process sees an English locale and no explicit
    /// language, so a saved choice is what decides.
    fn start_with(dir: &Path, connect: bool, lang: Option<&str>) -> Self {
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_assh"));
        command.args([
            "--config",
            dir.join("config.toml").to_str().unwrap(),
            "--state-dir",
            dir.join("state").to_str().unwrap(),
        ]);
        if connect {
            command.args(["connect", "fixture", "--name", "named-session"]);
        }
        command.env("PATH", format!("{}:/usr/bin:/bin", dir.display()));
        command.env("ASSH_TEST_DIR", dir);
        command.env("TERM", "xterm-256color");
        for name in ["ASSH_LANG", "LC_ALL", "LC_MESSAGES"] {
            command.env_remove(name);
        }
        command.env("LANG", "en_US.UTF-8");
        if let Some(lang) = lang {
            command.env("ASSH_LANG", lang);
        }
        let mut reader = pair.master.try_clone_reader().unwrap();
        let input = pair.master.take_writer().unwrap();
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let (tx, rx) = mpsc::sync_channel(256);
        thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let _ = tx.try_send(buf[..n].to_vec());
            }
        });
        Self {
            child,
            input,
            _master: pair.master,
            _output: rx,
        }
    }
    fn send(&mut self, bytes: &[u8]) {
        self.input.write_all(bytes).unwrap();
        self.input.flush().unwrap();
    }
    fn quit(&mut self) {
        self.send(b"\0q");
        wait_until(|| self.child.try_wait().unwrap().is_some());
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn mouse_scroll_stays_local_and_selection_does_not_type_into_the_shell() {
    let dir = fixture(
        "#!/bin/sh\ni=0; while [ $i -lt 80 ]; do printf 'history line %s\\r\\n' \"$i\"; i=$((i+1)); done\nprintf 'SCROLL_READY\\r\\n'\nIFS= read -r line\nprintf '%s' \"$line\" > \"$ASSH_TEST_DIR/input\"\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("SCROLL_READY");
    workspace.send(b"\x1b[<64;10;6M");
    workspace.wait_text("HISTORY");
    workspace.send(b"\x02m");
    workspace.wait_text("SELECTION");
    workspace.send(b"should-not-reach-shell");
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    workspace.send(b"hello\r");
    wait_until(|| fs::read_to_string(dir.path().join("input")).unwrap_or_default() == "hello");
    workspace.quit();
}

#[test]
fn remote_application_receives_fragmented_wheel_with_adjusted_coordinates() {
    let dir = fixture(
        "#!/bin/sh\nstty raw -echo\nprintf '\\033[?1000h\\033[?1006hMOUSE_READY'\ndd bs=1 count=11 of=\"$ASSH_TEST_DIR/mouse\" 2>/dev/null\nprintf '\\033[?1000l\\033[?1006l'\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("MOUSE_READY");
    workspace.send(b"\x1b[<64;");
    workspace.send(b"10;6M");
    wait_until(|| fs::read(dir.path().join("mouse")).unwrap_or_default() == b"\x1b[<64;10;3M");
    workspace.quit();
}

#[test]
fn terminal_reconnects_and_restores_same_remote_session() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/starts\"\nif [ ! -f \"$ASSH_TEST_DIR/failed\" ]; then\n touch \"$ASSH_TEST_DIR/failed\"\n exit 255\nfi\nprintf 'READY\\r\\n'\nread line\nprintf '%s' \"$line\" > \"$ASSH_TEST_DIR/input\"\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start(dir.path());
    // Wait until the TUI is ready to consume input.
    workspace
        ._output
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    workspace.send(b"\r");
    wait_until(|| lines(&dir.path().join("starts")) == 2);
    workspace.send(b"hello\r");
    wait_until(|| fs::read_to_string(dir.path().join("input")).unwrap_or_default() == "hello");
    workspace.quit();
    let sessions = fs::read_to_string(dir.path().join("state/sessions.json")).unwrap();
    assert!(sessions.contains("assh-"));
    let mut restored = Workspace::start(dir.path());
    wait_until(|| lines(&dir.path().join("starts")) == 3);
    restored.quit();
    let starts = fs::read_to_string(dir.path().join("starts")).unwrap();
    let commands: Vec<_> = starts.lines().collect();
    assert_eq!(commands[0], commands[1]);
    assert_eq!(
        commands[1], commands[2],
        "restore must reattach the same native session"
    );
}

#[test]
fn connect_command_keeps_dashboard_and_history_available() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nprintf '%s\\n' \"$$\" > \"$ASSH_TEST_DIR/started\"\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    wait_until(|| dir.path().join("started").exists());
    workspace.wait_text("Tab 1 of 1");
    workspace.send(b"\x02d");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut output = vec![];
    while !output
        .windows(b"tab saved".len())
        .any(|bytes| bytes == b"tab saved")
    {
        assert!(Instant::now() < deadline);
        output.extend(
            workspace
                ._output
                .recv_timeout(Duration::from_secs(3))
                .unwrap(),
        );
    }
    assert!(
        fs::read_to_string(dir.path().join("state/sessions.json"))
            .unwrap()
            .contains("named-session")
    );
    workspace.quit();
}

#[test]
fn ctrl_d_closes_tab_but_dashboard_detach_keeps_it() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$$\" >> \"$ASSH_TEST_DIR/starts\"\nexec /bin/sh -i\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    wait_until(|| lines(&dir.path().join("starts")) == 1);
    workspace.wait_text("Tab 1 of 1");
    workspace.send(b"\x02d");
    // Wait for the explicit dashboard detach before selecting the saved tab.
    let mut output = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !String::from_utf8_lossy(&output).contains("tab saved") {
        assert!(Instant::now() < deadline);
        output.extend(
            workspace
                ._output
                .recv_timeout(Duration::from_secs(3))
                .unwrap(),
        );
    }
    let history = dir.path().join("state/sessions.json");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&history).unwrap()).unwrap();
    assert_eq!(
        saved.as_array().unwrap().len(),
        1,
        "dashboard detach preserves tab"
    );
    workspace.send(b"1");
    output.clear();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !String::from_utf8_lossy(&output).contains("Tab 1 of 1") {
        assert!(Instant::now() < deadline);
        output.extend(
            workspace
                ._output
                .recv_timeout(Duration::from_secs(3))
                .unwrap(),
        );
    }
    assert_eq!(
        lines(&dir.path().join("starts")),
        1,
        "resume must reuse the SSH transport"
    );
    workspace.send(b"\x04");
    wait_until(|| fs::read_to_string(&history).is_ok_and(|s| s.trim() == "[]"));
    workspace.quit();
    let mut restarted = Workspace::start(dir.path());
    restarted
        ._output
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    restarted.quit();
    assert_eq!(
        lines(&dir.path().join("starts")),
        1,
        "closed tab must not restore"
    );
}

#[test]
fn restored_closed_and_failed_tabs_are_removed_from_history() {
    for code in [0, 1] {
        let dir = fixture(
            &format!("#!/bin/sh\nprintf started > \"$ASSH_TEST_DIR/started\"\nexit {code}\n"),
            false,
        );
        fs::create_dir(dir.path().join("state")).unwrap();
        let history = dir.path().join("state/sessions.json");
        fs::write(&history, r#"[{"host":"fixture","name":"old-session"}]"#).unwrap();
        let mut workspace = Workspace::start(dir.path());
        wait_until(|| dir.path().join("started").exists());
        wait_until(|| fs::read_to_string(&history).unwrap().trim() == "[]");
        workspace.quit();
    }
}

#[test]
fn agent_confirmed_closed_history_disappears_without_reattaching() {
    let dir = fixture(
        "#!/bin/sh\nprintf bad > \"$ASSH_TEST_DIR/attached\"\nexit 1\n",
        false,
    );
    fs::create_dir(dir.path().join("state")).unwrap();
    let history = dir.path().join("state/sessions.json");
    fs::write(&history, r#"[{"host":"fixture","name":"old-session"}]"#).unwrap();
    fs::write(
        dir.path().join("remote-sessions.json"),
        r#"[{"name":"old-session","ended":true}]"#,
    )
    .unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| fs::read_to_string(&history).unwrap().trim() == "[]");
    assert!(!dir.path().join("attached").exists());
    workspace.quit();
}

#[test]
fn slow_remote_preparation_never_blocks_dashboard_or_quit() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s' \"$$\" > \"$ASSH_TEST_DIR/probe-pid\"\nexec sleep 30\n",
        false,
    );
    let config = dir.path().join("config.toml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("auto_install = false", "auto_install = true"),
    )
    .unwrap();
    fs::create_dir(dir.path().join("state")).unwrap();
    let sessions = (0..6)
        .map(|i| serde_json::json!({"host":"fixture","name":format!("slow-{i}")}))
        .collect::<Vec<_>>();
    fs::write(
        dir.path().join("state/sessions.json"),
        serde_json::to_vec(&sessions).unwrap(),
    )
    .unwrap();
    let started = Instant::now();
    let mut workspace = Workspace::start(dir.path());
    let mut output = Vec::new();
    while !String::from_utf8_lossy(&output).contains("dashboard") {
        output.extend(
            workspace
                ._output
                .recv_timeout(Duration::from_secs(1))
                .expect("dashboard must render before network preparation"),
        );
    }
    assert!(started.elapsed() < Duration::from_secs(1));
    wait_until(|| dir.path().join("probe-pid").exists());
    let quit = Instant::now();
    workspace.quit();
    assert!(
        quit.elapsed() < Duration::from_secs(1),
        "quit must cancel pending SSH probes"
    );
    let pid = fs::read_to_string(dir.path().join("probe-pid")).unwrap();
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success(),
        "preparation child leaked"
    );
}

#[test]
fn shortcuts_cancel_a_stalled_upload_without_freezing_terminal() {
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *'file put'*) printf '%s' \"$$\" > \"$ASSH_TEST_DIR/upload-pid\"; exec sleep 30;; esac\nexec /bin/sh -i\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("Tab 1 of 1");
    let path = dir.path().join("payload.bin");
    fs::write(&path, vec![42; 1024 * 1024]).unwrap();
    workspace.send(format!("\x1b[200~{}\x1b[201~", path.display()).as_bytes());
    wait_until(|| dir.path().join("upload-pid").exists());
    let started = Instant::now();
    workspace.send(b"\x02d");
    workspace.wait_text("tab saved");
    assert!(started.elapsed() < Duration::from_secs(1));
    let pid = fs::read_to_string(dir.path().join("upload-pid")).unwrap();
    wait_until(|| {
        !Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    });
    workspace.quit();
}

#[test]
fn continuous_remote_output_does_not_starve_shortcuts() {
    let dir = fixture(
        "#!/bin/sh\nwhile :; do printf 'Streaming remote output keeps flowing.\\n'; done\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("Tab 1 of 1");
    let started = Instant::now();
    workspace.send(b"\x02q");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn failed_verification_is_removed_in_background_and_on_selection() {
    for restore in [true, false] {
        let dir = fixture(
            "#!/bin/sh\nprintf bad > \"$ASSH_TEST_DIR/attached\"\nexec sleep 30\n",
            false,
        );
        fs::create_dir(dir.path().join("state")).unwrap();
        let history = dir.path().join("state/sessions.json");
        fs::write(&history, r#"[{"host":"fixture","name":"bad-session"}]"#).unwrap();
        fs::write(dir.path().join("remote-sessions.json"), "invalid inventory").unwrap();
        if !restore {
            let config = dir.path().join("config.toml");
            let mut text = fs::read_to_string(&config).unwrap();
            text.push_str("restore_sessions = false\n");
            fs::write(config, text).unwrap();
        }
        let mut workspace = Workspace::start(dir.path());
        if !restore {
            workspace.wait_text("dashboard");
            workspace.send(b"1");
        }
        wait_until(|| fs::read_to_string(&history).unwrap().trim() == "[]");
        assert!(!dir.path().join("attached").exists());
        workspace.quit();
        let mut restarted = Workspace::start(dir.path());
        restarted.wait_text("dashboard");
        restarted.quit();
        assert_eq!(fs::read_to_string(history).unwrap().trim(), "[]");
    }
}

#[test]
fn language_chosen_in_the_dashboard_is_saved_and_restored() {
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    let settings = dir.path().join("state/settings.json");
    let mut workspace = Workspace::start_with(dir.path(), false, None);
    workspace.wait_text("SESSIONS");
    workspace.send(b"l");
    // The redraw only repaints the cells that changed, so the new text is
    // not contiguous in the output; the saved file is the observable result.
    wait_until(|| {
        fs::read_to_string(&settings)
            .map(|saved| saved.contains("pt-BR"))
            .unwrap_or(false)
    });
    workspace.quit();
    // The next start reads the saved choice although the locale is English.
    let mut workspace = Workspace::start_with(dir.path(), false, None);
    workspace.wait_text("SESSÕES");
    workspace.quit();
    // An explicit language still wins for one run, without changing it.
    let mut workspace = Workspace::start_with(dir.path(), false, Some("en"));
    workspace.wait_text("SESSIONS");
    workspace.quit();
    assert!(fs::read_to_string(&settings).unwrap().contains("pt-BR"));
}

#[test]
fn unprefixed_l_in_a_session_reaches_the_remote_shell() {
    let dir = fixture("#!/bin/sh\nexec /bin/sh -i\n", false);
    let mut workspace = Workspace::start_with(dir.path(), true, None);
    workspace.wait_text("Tab 1 of 1");
    workspace.send(b"echo l-reached-the-shell\n");
    workspace.wait_text("l-reached-the-shell");
    workspace.quit();
    // Nothing was interpreted as the language key.
    assert!(!dir.path().join("state/settings.json").exists());
}
