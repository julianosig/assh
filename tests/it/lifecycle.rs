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

pub(crate) fn fixture(script: &str, tunnels: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    // The connection uploads share holds on until the client goes, as the
    // real one does, and does nothing else.
    // `agent metrics` has a connection of its own: it repeats the lines in
    // `metrics` when a test writes that file, and otherwise answers like an
    // agent that does not know the command, so other tests never see it.
    // `agent list` fails while `list-fails` exists, and otherwise answers
    // with `remote-sessions.json` when a test writes it; otherwise, like the real agent, it reports ended every shell whose
    // attachment exited cleanly. The test's script runs as `body`, as a
    // child for an attachment, so its exit can be recorded.
    let routing = "#!/bin/sh\ncase \"$*\" in *ControlMaster=yes*) exec cat >/dev/null;; *'agent list'*) if [ -f \"$ASSH_TEST_DIR/list-fails\" ]; then printf 'down\\n' >&2; exit 1; fi; if [ -f \"$ASSH_TEST_DIR/remote-sessions.json\" ]; then cat \"$ASSH_TEST_DIR/remote-sessions.json\"; elif [ -f \"$ASSH_TEST_DIR/ended\" ]; then printf '['; sep=; while read -r n; do printf '%s{\"name\":\"%s\",\"ended\":true}' \"$sep\" \"$n\"; sep=,; done < \"$ASSH_TEST_DIR/ended\"; printf ']\\n'; else printf '[]\\n'; fi; exit 0;; *'agent metrics'*) [ -f \"$ASSH_TEST_DIR/metrics\" ] || exit 2; printf '%s\\n' \"$$\" >> \"$ASSH_TEST_DIR/metrics-connections\"; while :; do cat \"$ASSH_TEST_DIR/metrics\" || exit 0; sleep 2; done;; *'agent attach'*) \"$ASSH_TEST_DIR/body\" \"$@\"; code=$?; if [ \"$code\" = 0 ]; then for a; do last=$a; done; printf '%s\\n' \"${last##* }\" >> \"$ASSH_TEST_DIR/ended\"; fi; exit \"$code\";; esac\nexec \"$ASSH_TEST_DIR/body\" \"$@\"\n";
    fs::write(dir.path().join("ssh"), routing).unwrap();
    fs::write(dir.path().join("body"), script).unwrap();
    fs::set_permissions(dir.path().join("body"), fs::Permissions::from_mode(0o755)).unwrap();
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

pub(crate) fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for process lifecycle"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

/// The access password every fixture uses.
pub(crate) const PASSWORD: &str = "lifecycle test password";

/// The saved tabs as JSON, or nothing before the first password exists.
/// The history is sealed, so it is read the way assh reads it.
fn history(dir: &Path) -> String {
    assh::peek_sessions(&dir.join("state"), PASSWORD).unwrap()
}

fn lines(path: &Path) -> usize {
    fs::read_to_string(path).unwrap_or_default().lines().count()
}

/// What the lock shows, in English: a word of the instruction that replaced
/// its title. One word, as a redraw moves over spaces already on screen
/// instead of writing them.
const LOCKED: &str = "appears";

/// What the attached view writes for its selected tab: the tab is open and
/// drawn, at `index`.
fn open_tab(index: usize) -> String {
    // The selected tab's colours, as `terminal::footer::TAB_SELECTED`.
    format!("\x1b[0;1;38;5;141m {index} ")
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
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Without a terminal the password arrives on standard input; a new
    // state directory asks for it twice.
    process
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{PASSWORD}\n{PASSWORD}\n").as_bytes())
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

pub(crate) struct Workspace {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    input: Box<dyn Write + Send>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    _output: mpsc::Receiver<Vec<u8>>,
    /// Output the waits below have received, and how far they have read:
    /// two texts that arrive together are both still found, in order.
    seen: Vec<u8>,
    read: usize,
    /// While set, nothing is read from the terminal: its output queue
    /// fills and whoever writes to it stalls, as with a frozen window.
    stalled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Workspace {
    pub(crate) fn wait_text(&mut self, text: &str) {
        self.wait_any(&[text]);
    }
    /// Waits for any of `texts` and returns the one that appeared first.
    fn wait_any<'a>(&mut self, texts: &[&'a str]) -> &'a str {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let unread = &self.seen[self.read..];
            let found = texts
                .iter()
                .filter_map(|text| {
                    unread
                        .windows(text.len())
                        .position(|window| window == text.as_bytes())
                        .map(|at| (at, *text))
                })
                .min_by_key(|(at, _)| *at);
            if let Some((at, text)) = found {
                self.read += at + text.len();
                return text;
            }
            let unread = String::from_utf8_lossy(unread).into_owned();
            assert!(Instant::now() < deadline, "missing {texts:?} in {unread}");
            // None of the texts starts in what was scanned, except possibly
            // in its last bytes: skip the rest, so a long output is not
            // scanned again for every piece that arrives.
            let longest = texts.iter().map(|text| text.len()).max().unwrap_or(1);
            self.read = self.read.max(self.seen.len().saturating_sub(longest - 1));
            match self._output.recv_timeout(Duration::from_millis(200)) {
                Ok(bytes) => self.seen.extend(bytes),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(error) => panic!("missing {texts:?}: {error}: {unread}"),
            }
        }
    }
    /// Answers the password prompts of a start: twice for a state directory
    /// that has no password yet, once otherwise, in whichever language.
    fn enter_password(&mut self) {
        let prompt = self.wait_any(&["New password: ", "Password: ", "Senha: "]);
        self.send(format!("{PASSWORD}\r").as_bytes());
        if prompt == "New password: " {
            self.wait_text("Repeat the password: ");
            self.send(format!("{PASSWORD}\r").as_bytes());
        }
    }
    pub(crate) fn start(dir: &Path) -> Self {
        Self::start_mode(dir, false)
    }
    /// Starts without answering the password prompts.
    fn start_locked(dir: &Path) -> Self {
        Self::spawn(dir, false, Some("en"))
    }
    fn start_mode(dir: &Path, connect: bool) -> Self {
        // The assertions read English text whatever the host locale is.
        Self::start_with(dir, connect, Some("en"))
    }
    /// With `lang` unset the process sees an English locale and no explicit
    /// language, so a saved choice is what decides.
    fn start_with(dir: &Path, connect: bool, lang: Option<&str>) -> Self {
        let mut workspace = Self::spawn(dir, connect, lang);
        workspace.enter_password();
        workspace
    }
    /// Starts with `args` after the configuration options and enters the
    /// password.
    fn start_args(dir: &Path, args: &[&str]) -> Self {
        let mut workspace = Self::spawn_args(dir, args, Some("en"));
        workspace.enter_password();
        workspace
    }
    fn spawn(dir: &Path, connect: bool, lang: Option<&str>) -> Self {
        let args: &[&str] = if connect {
            &["connect", "fixture", "--name", "named-session"]
        } else {
            &[]
        };
        Self::spawn_args(dir, args, lang)
    }
    fn spawn_args(dir: &Path, args: &[&str], lang: Option<&str>) -> Self {
        Self::spawn_inner(dir, args, lang, false)
    }
    /// Starts the dashboard in the terminal with the password on standard
    /// input, from a pipe: the terminal is still the controlling one.
    fn start_password_piped(dir: &Path) -> Self {
        Self::spawn_inner(dir, &[], Some("en"), true)
    }
    fn spawn_inner(dir: &Path, args: &[&str], lang: Option<&str>, piped: bool) -> Self {
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut command = if piped {
            // Asked twice on a new state directory, so given twice. From a
            // file, as a password is never put in the environment.
            let passwords = dir.join("passwords");
            fs::write(&passwords, format!("{PASSWORD}\n{PASSWORD}\n")).unwrap();
            let mut shell = CommandBuilder::new("/bin/sh");
            shell.args([
                "-c",
                "exec \"$0\" \"$@\" < \"$ASSH_TEST_PASSWORDS\"",
                env!("CARGO_BIN_EXE_assh"),
            ]);
            shell.env("ASSH_TEST_PASSWORDS", &passwords);
            shell
        } else {
            CommandBuilder::new(env!("CARGO_BIN_EXE_assh"))
        };
        command.args([
            "--config",
            dir.join("config.toml").to_str().unwrap(),
            "--state-dir",
            dir.join("state").to_str().unwrap(),
        ]);
        command.args(args);
        command.env("PATH", format!("{}:/usr/bin:/bin", dir.display()));
        command.env("ASSH_TEST_DIR", dir);
        // Nothing the program writes where it was started lands outside
        // the fixture.
        command.cwd(dir);
        // The fixture directory is the whole world of the process: nothing
        // is read from the home directory of whoever runs the tests.
        command.env("HOME", dir);
        // Sockets of shared connections go in the fixture too.
        command.env("TMPDIR", dir);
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
        let stalled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let paused = stalled.clone();
        thread::spawn(move || {
            let mut buf = [0; 8192];
            loop {
                while paused.load(std::sync::atomic::Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(10));
                }
                let Ok(n) = reader.read(&mut buf) else { break };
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
            seen: Vec::new(),
            read: 0,
            stalled,
        }
    }
    pub(crate) fn send(&mut self, bytes: &[u8]) {
        self.input.write_all(bytes).unwrap();
        self.input.flush().unwrap();
    }
    /// Gives the terminal another size, as a window resized or a font
    /// changed does.
    fn resize(&mut self, rows: u16, cols: u16) {
        self._master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
    }
    pub(crate) fn quit(&mut self) {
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
    // Fifth row, under the two rows of tabs: the shell's third.
    workspace.send(b"\x1b[<64;");
    workspace.send(b"10;5M");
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
    // Wait until the TUI is ready to consume input: output alone no longer
    // means that, since the password prompt writes before the TUI exists.
    workspace.wait_text("SERVERS");
    workspace.send(b"\r");
    wait_until(|| lines(&dir.path().join("starts")) == 2);
    workspace.send(b"hello\r");
    wait_until(|| fs::read_to_string(dir.path().join("input")).unwrap_or_default() == "hello");
    workspace.quit();
    assert!(history(dir.path()).contains("assh-"));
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
    workspace.wait_text(&open_tab(0));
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
    assert!(history(dir.path()).contains("named-session"));
    workspace.quit();
}

#[test]
fn c_last_reopens_the_tab_used_most_recently_but_not_one_that_failed() {
    // Every attachment is logged. The tab named `broken` fails to attach,
    // `flaky` keeps losing its transport, so it keeps reconnecting, and
    // `silent` connects but never shows anything.
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/calls\"\ncase \"$*\" in *broken*) printf 'refused\\n' >&2; exit 7;; *flaky*) exit 255;; *silent*) exec sleep 30;; esac\nprintf 'READY\\r\\n'\nexec sleep 30\n",
        false,
    );
    // Only the tab that is asked for attaches on start.
    let config = dir.path().join("config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{text}restore_sessions = false\n")).unwrap();
    let attached = |name: &str| {
        fs::read_to_string(dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(name) && !line.contains("agent list"))
            .count()
    };
    for name in ["first", "second"] {
        let mut workspace = Workspace::start_args(dir.path(), &["c", "fixture", "--name", name]);
        workspace.wait_text("READY");
        workspace.quit();
    }
    // A tab that never attached does not become the last one.
    let mut workspace = Workspace::start_args(dir.path(), &["c", "fixture", "--name", "broken"]);
    wait_until(|| attached("broken") > 0);
    // assh's own report of the failure, not just the server's words: quit
    // before assh saw the exit, the tab would still look usable.
    workspace.wait_text("Could not resume tab");
    workspace.quit();
    // Nor does one left while it was still reconnecting.
    let mut workspace = Workspace::start_args(dir.path(), &["c", "fixture", "--name", "flaky"]);
    wait_until(|| attached("flaky") > 0);
    workspace.wait_text("reconnecting");
    workspace.quit();
    // Nor one quit before anything arrived over its transport.
    let mut workspace = Workspace::start_args(dir.path(), &["c", "fixture", "--name", "silent"]);
    wait_until(|| attached("silent") > 0);
    workspace.quit();
    let (first, second) = (attached("first"), attached("second"));
    let mut workspace = Workspace::start_args(dir.path(), &["c", "--last"]);
    workspace.wait_text("READY");
    workspace.quit();
    assert!(
        attached("second") > second,
        "--last must open the second tab"
    );
    assert_eq!(attached("first"), first, "only the last tab attaches");
}

#[test]
fn closing_the_terminal_still_saves_the_last_tab() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/calls\"\nprintf 'READY\\r\\n'\nexec sleep 30\n",
        false,
    );
    let config = dir.path().join("config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{text}restore_sessions = false\n")).unwrap();
    let attached = |name: &str| {
        fs::read_to_string(dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(name) && !line.contains("agent list"))
            .count()
    };
    let mut workspace = Workspace::start_args(dir.path(), &["c", "fixture", "--name", "kept"]);
    workspace.wait_text("READY");
    // What the system sends when the window is closed.
    let pid = workspace.child.process_id().unwrap();
    assert!(
        Command::new("kill")
            .args(["-HUP", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
    let before = attached("kept");
    let mut workspace = Workspace::start_args(dir.path(), &["c", "--last"]);
    workspace.wait_text("READY");
    workspace.quit();
    assert!(
        attached("kept") > before,
        "--last must open the tab left by the hang-up"
    );
}

#[test]
fn an_opener_set_aside_by_a_number_reaches_the_shell_as_a_paste() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    // Eleven tabs, so that a `1` waits to see whether a `0` follows.
    for tab in 1..11 {
        workspace.send(b"\x02d");
        workspace.wait_text("SESSIONS");
        workspace.send(b"n");
        workspace.wait_text(&open_tab(tab));
    }
    workspace.send(b"\x021");
    workspace.wait_text(&open_tab(1));
    // The number of this very tab, then three bytes of a paste's opener:
    // the number sets them aside and opens nothing when its time is up.
    workspace.send(b"\x021\x1b[2");
    // Nothing shows that the number's time is up, so time has to pass:
    // past its 0.6 s and the 0.25 s it waits for a sequence, and short of
    // the 2 s an opener waits for its rest.
    thread::sleep(Duration::from_millis(1300));
    workspace.send(b"00~pasted\x1b[201~marker\n");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("marker"));
    assert!(
        typed().contains("\x1b[200~pasted\x1b[201~marker"),
        "{:?}",
        typed()
    );
    // A number that switches when its time is up takes the opener along,
    // and the paste's rest follows it to the tab it opens.
    workspace.send(b"\x020");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x021\x1b[2");
    thread::sleep(Duration::from_millis(1300));
    workspace.send(b"00~second\x1b[201~other\n");
    workspace.wait_text(&open_tab(1));
    wait_until(|| typed().contains("other"));
    assert!(
        typed().contains("\x1b[200~second\x1b[201~other"),
        "{:?}",
        typed()
    );
    // Handed over with a switch, `ESC [` alone set aside by a number is
    // still waited on as an opener once the number's time is up: the
    // paste's rest, a shortcut in it included, reaches the shell whole.
    workspace.send(b"\x020");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02]\x021\x1b[");
    workspace.wait_text(&open_tab(1));
    thread::sleep(Duration::from_millis(1300));
    workspace.send(b"200~x\x02dy\x1b[201~again\n");
    wait_until(|| typed().contains("again"));
    assert!(
        typed().contains("\x1b[200~x\x02dy\x1b[201~again"),
        "{:?}",
        typed()
    );
    workspace.quit();
}

#[test]
fn a_paste_begun_in_the_read_that_switches_tabs_reaches_the_new_tab_whole() {
    // Each shell keeps what it receives in a file named after its tab.
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed-$name\"\n",
        false,
    );
    let typed_in = |tab: usize| {
        let mut text = String::new();
        for entry in fs::read_dir(dir.path()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let Some(shell) = name.strip_prefix("typed-") else {
                continue;
            };
            if (shell == "named-session") == (tab == 0) {
                text += &fs::read_to_string(entry.path()).unwrap_or_default();
            }
        }
        text
    };
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02d");
    workspace.wait_text("SESSIONS");
    workspace.send(b"n");
    workspace.wait_text(&open_tab(1));
    // The number, then a paste that the terminal sends in two parts; the
    // second may be read by the dashboard before tab 0 opens.
    workspace.send(b"\x020\x1b[200~par");
    workspace.send(b"tial\x1b[201~marker\n");
    wait_until(|| typed_in(0).contains("marker"));
    assert!(
        typed_in(0).contains("\x1b[200~partial\x1b[201~marker"),
        "{:?}",
        typed_in(0)
    );
    assert!(!typed_in(1).contains("partial"), "{:?}", typed_in(1));
    // The same with the shortcut to the next tab.
    workspace.send(b"\x02]\x1b[200~sec");
    workspace.send(b"ond\x1b[201~other\n");
    wait_until(|| typed_in(1).contains("other"));
    assert!(
        typed_in(1).contains("\x1b[200~second\x1b[201~other"),
        "{:?}",
        typed_in(1)
    );
    assert!(!typed_in(0).contains("second"), "{:?}", typed_in(0));
    workspace.quit();
}

#[test]
fn a_tab_number_and_its_enter_in_one_read_switch_tabs_and_reach_no_shell() {
    // Whatever a shell receives is kept, in all and per tab, to show the
    // number never got there and where the rest went.
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nprintf 'READY\\r\\n'\nexec cat | tee -a \"$ASSH_TEST_DIR/typed-$name\" >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    // Tab 0 is the one the workspace starts with; tab 1 has any other name.
    let typed_in = |tab: usize| {
        let mut text = String::new();
        for entry in fs::read_dir(dir.path()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let Some(shell) = name.strip_prefix("typed-") else {
                continue;
            };
            if (shell == "named-session") == (tab == 0) {
                text += &fs::read_to_string(entry.path()).unwrap_or_default();
            }
        }
        text
    };
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02d");
    workspace.wait_text("tab saved");
    workspace.send(b"n");
    workspace.wait_text(&open_tab(1));
    // The prefix, the number and Enter, as one write; what follows them in
    // that write goes to the tab they open.
    workspace.send(b"\x020\rcarried\r");
    workspace.wait_text(&open_tab(0));
    wait_until(|| typed_in(0).contains("carried"));
    assert!(!typed_in(1).contains("carried"));
    // Without the Enter as well: the digit opens the tab at once and the
    // letters after it go there, not to the tab that was left.
    workspace.send(b"\x021also\r");
    workspace.wait_text(&open_tab(1));
    wait_until(|| typed_in(1).contains("also"));
    assert!(!typed_in(0).contains("also"));
    workspace.send(b"\x020");
    workspace.wait_text(&open_tab(0));
    // A mouse report the terminal sends between the digit and Enter does
    // not end the number.
    workspace.send(b"\x021\x1b[<35;10;5M\r");
    workspace.wait_text(&open_tab(1));
    // With no tab of two digits, a digit typed on its own opens at once,
    // and the Enter typed after it out of habit does not reach the shell.
    workspace.send(b"\x020");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\r");
    workspace.send(b"\x021");
    workspace.wait_text(&open_tab(1));
    // A mouse report the terminal sends by itself does not use up the
    // reservation: the Enter after it is still the number's.
    workspace.send(b"\x1b[<35;10;5M");
    workspace.send(b"\r");
    // The number of this very tab reserves its Enter too.
    workspace.send(b"\x021");
    workspace.send(b"\r");
    // A number with no tab: the Enter typed for it does not reach the shell.
    workspace.send(b"\x029");
    workspace.wait_text("There is no tab 9");
    workspace.send(b"\r");
    // A paste ends the number and reaches the shell as a paste.
    workspace.send(b"\x020\x1b[200~pasted\x1b[201~");
    workspace.send(b"marker\n");
    wait_until(|| {
        fs::read_to_string(dir.path().join("typed"))
            .unwrap_or_default()
            .contains("marker")
    });
    // The number opens tab 0, and the paste that came with it goes there.
    assert!(typed_in(0).contains("pasted"), "{:?}", typed_in(0));
    assert!(!typed_in(1).contains("pasted"), "{:?}", typed_in(1));
    let typed = fs::read_to_string(dir.path().join("typed")).unwrap();
    let typed = typed.replace("\x1b[200~", "").replace("\x1b[201~", "");
    assert_eq!(
        typed.trim_end(),
        "carried\nalso\npastedmarker",
        "the number or its Enter reached a shell"
    );
    workspace.quit();
}

#[test]
fn the_server_gauges_fill_the_footer_and_go_with_the_last_tab() {
    let dir = fixture("#!/bin/sh\nexec /bin/sh -i\n", false);
    fs::write(
        dir.path().join("metrics"),
        "1;8;355;3328599654;8267812454;47244640256;85899345920\n",
    )
    .unwrap();
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("CPU 8×");
    workspace.wait_text("3.1/7.7 GiB");
    workspace.wait_text("44/80 GiB");
    let connection = fs::read_to_string(dir.path().join("metrics-connections")).unwrap();
    let pid = connection.lines().next().unwrap().to_string();
    // The shell sees the rows the gauges took, theirs and the blank one
    // above: a terminal two lines shorter.
    workspace.send(b"stty size\n");
    workspace.wait_text("25 120");
    // The server's last tab ends, and its connection with it, for good.
    workspace.send(b"\x04");
    wait_until(|| history(dir.path()) == "[]");
    wait_until(|| {
        !Command::new("kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    });
    let connections = |dir: &Path| {
        fs::read_to_string(dir.join("metrics-connections"))
            .unwrap()
            .lines()
            .count()
    };
    let before = connections(dir.path());
    workspace.quit();
    assert_eq!(
        connections(dir.path()),
        before,
        "a connection was opened again"
    );
}

/// `Ctrl+B` shows the shortcuts in a box; `Esc` closes it and never
/// reaches the program, which it could interrupt.
#[test]
fn the_prefix_shows_the_shortcuts_and_escape_closes_them() {
    let dir = fixture(
        "#!/bin/sh\nstty raw -echo\nprintf 'READY\\r\\n'\nexec cat > \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("READY");
    workspace.send(b"\x02");
    workspace.wait_text(" Shortcuts ");
    workspace.wait_text("Back to the dashboard");
    workspace.send(b"\x1b");
    // Closed: the footer asks for the prefix again.
    workspace.wait_text("Ctrl+B → shortcuts");
    workspace.send(b"after");
    let typed = dir.path().join("typed");
    wait_until(|| fs::read(&typed).is_ok_and(|typed| typed.ends_with(b"after")));
    assert_eq!(fs::read(&typed).unwrap(), b"after");
    workspace.quit();
}

/// After the prefix the arrows choose a tab and Enter opens it; with one
/// tab they do nothing. Neither the arrows nor that Enter reach a shell.
#[test]
fn the_arrows_after_the_prefix_choose_the_tab_enter_opens() {
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nprintf 'READY\\r\\n'\nexec cat > \"$ASSH_TEST_DIR/typed-$name\"\n",
        false,
    );
    // Tab 0 is the one the workspace starts with; tab 1 has any other name.
    let typed_in = |tab: usize| {
        let mut text = String::new();
        for entry in fs::read_dir(dir.path()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let Some(shell) = name.strip_prefix("typed-") else {
                continue;
            };
            if (shell == "named-session") == (tab == 0) {
                text += &fs::read_to_string(entry.path()).unwrap_or_default();
            }
        }
        text
    };
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("READY");
    // One tab: the arrow closes the shortcuts and does nothing else.
    workspace.send(b"\x02");
    workspace.wait_text(" Shortcuts ");
    workspace.send(b"\x1b[C");
    workspace.wait_text("Ctrl+B → shortcuts");
    workspace.send(b"one\r");
    wait_until(|| typed_in(0).contains("one"));
    workspace.send(b"\x02d");
    workspace.wait_text("tab saved");
    workspace.send(b"n");
    workspace.wait_text(&open_tab(1));
    workspace.wait_text("READY");
    // Two tabs: from tab 1, right goes round to tab 0, which Enter opens.
    workspace.send(b"\x02");
    workspace.wait_text(" Shortcuts ");
    workspace.send(b"\x1b[C");
    workspace.wait_text("← 0 ");
    // A report the terminal sends by itself, as when the mouse moves over
    // a program that follows it, leaves the choice.
    workspace.send(b"\x1b[<35;10;5M");
    workspace.send(b"\r");
    workspace.send(b"two\r");
    wait_until(|| typed_in(0).contains("two"));
    // Back on tab 1, what it was typed shows that nothing reached it.
    workspace.send(b"\x021");
    workspace.wait_text(&open_tab(1));
    workspace.send(b"three\r");
    wait_until(|| typed_in(1).contains("three"));
    let tab = typed_in(1);
    assert!(
        tab.ends_with("three\n") && !tab.contains("[C") && !tab.contains("two"),
        "{tab:?}"
    );
    assert_eq!(typed_in(0), "one\ntwo\n");
    workspace.quit();
}

#[test]
fn the_frame_and_the_footer_hide_and_the_choice_is_kept() {
    let dir = fixture("#!/bin/sh\nexec /bin/sh -i\n", false);
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    // 30 rows: two for the tabs, one for the status, one for the gauges
    // and a blank one above them.
    workspace.send(b"stty size\n");
    workspace.wait_text("25 120");
    // Without the footer (and its gauges): the shell runs to the last row.
    // The scroll region the terminal gets says the tab is attached again.
    workspace.send(b"\x02f");
    workspace.wait_text("\x1b[3;30r");
    workspace.send(b"stty size\n");
    workspace.wait_text("28 120");
    // Without the frame as well: the whole terminal.
    workspace.send(b"\x02h");
    workspace.wait_text("\x1b[1;30r");
    workspace.send(b"stty size\n");
    workspace.wait_text("30 120");
    // Renaming still asks, on the last line, with the footer hidden.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"hidden-rename\r");
    wait_until(|| history(dir.path()).contains("hidden-rename"));
    workspace.quit();
    // The next start keeps both hidden.
    let mut restarted = Workspace::start_mode(dir.path(), true);
    restarted.wait_text("\x1b[1;30r");
    restarted.send(b"stty size\n");
    restarted.wait_text("30 120");
    // And the footer comes back on request.
    restarted.send(b"\x02f");
    restarted.wait_text("\x1b[1;27r");
    restarted.send(b"stty size\n");
    restarted.wait_text("27 120");
    restarted.quit();
}

#[test]
fn the_dashboard_takes_the_mouse_and_lets_go_of_it_for_a_tab() {
    const ON: &[u8] = b"\x1b[?1000h\x1b[?1006h";
    const OFF: &[u8] = b"\x1b[?1006l\x1b[?1000l";
    const LEAVE: &[u8] = b"\x1b[?1049l";
    let find = |haystack: &[u8], needle: &[u8], from: usize| {
        haystack[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|at| at + from)
    };
    let dir = fixture("#!/bin/sh\nprintf 'READY\\r\\n'\nexec sleep 30\n", false);
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    let on = find(&workspace.seen, ON, 0).expect("the dashboard asks for the wheel");
    // Opening a tab lets go of the mouse before the dashboard leaves its
    // screen, so the tab starts without it.
    workspace.send(b"\r");
    workspace.wait_text("READY");
    let leave = find(&workspace.seen, LEAVE, on).expect("the dashboard leaves its screen");
    let off = find(&workspace.seen, OFF, on).expect("the mouse is let go");
    assert!(off < leave, "mouse released after leaving the screen");
    // Back on the dashboard, it takes the mouse again.
    workspace.send(b"\x02d");
    workspace.wait_text("SERVERS");
    assert!(
        find(&workspace.seen, ON, leave).is_some(),
        "wheel not taken back"
    );
    workspace.quit();
}

#[test]
fn wheel_turns_sent_with_the_enter_stay_on_the_dashboard() {
    // The shell asks for mouse reports, so the tab would pass a wheel turn
    // on to it: one sent once the tab is open does arrive.
    let dir = fixture(
        "#!/bin/sh\nprintf '\\033[?1000h\\033[?1006hREADY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    // Enter opens the server; the wheel reports in the same read are the
    // dashboard's, not arrows or reports for the shell.
    workspace.send(b"\r\x1b[<64;5;5M\x1b[Ma!!");
    workspace.wait_text("READY");
    workspace.send(b"\x1b[<65;5;5M");
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    let typed = typed();
    assert!(
        typed.contains("\x1b[<65;"),
        "the later turn is the tab's: {typed:?}"
    );
    assert!(
        !typed.contains("[<64") && !typed.contains("!!"),
        "{typed:?}"
    );
    assert!(
        !typed.contains("\x1b[A") && !typed.contains("\x1bOA"),
        "{typed:?}"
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
    workspace.wait_text(&open_tab(0));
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
    let saved: serde_json::Value = serde_json::from_str(&history(dir.path())).unwrap();
    assert_eq!(
        saved.as_array().unwrap().len(),
        1,
        "dashboard detach preserves tab"
    );
    workspace.send(b"0\r");
    output.clear();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !String::from_utf8_lossy(&output).contains(&open_tab(0)) {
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
    wait_until(|| history(dir.path()) == "[]");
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
fn a_restored_tab_whose_shell_ended_is_removed_from_history() {
    let dir = fixture(
        "#!/bin/sh\nprintf started > \"$ASSH_TEST_DIR/started\"\nexit 0\n",
        false,
    );
    fs::create_dir(dir.path().join("state")).unwrap();
    let plaintext = dir.path().join("state/sessions.json");
    let saved = r#"[{"host":"fixture","name":"old-session","title":"my work"}]"#;
    fs::write(&plaintext, saved).unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| dir.path().join("started").exists());
    // Removed once the server's inventory confirms the shell ended.
    wait_until(|| history(dir.path()) == "[]");
    // The history earlier versions kept in the clear moved into the vault.
    assert!(!plaintext.exists());
    workspace.quit();
    // The state from before the removal was kept, and brings the tab back
    // with its title.
    let listed = recover(dir.path(), &[]);
    assert!(listed.contains("1  "), "{listed}");
    assert!(listed.contains("fixture  my work"), "{listed}");
    let done = recover(dir.path(), &["1"]);
    assert!(done.contains("Added back 1 tabs and 0 mirrors"), "{done}");
    assert_eq!(history(dir.path()), saved);
    // Adding back removes nothing, so it keeps no copy of its own, and a
    // second time adds nothing.
    let done = recover(dir.path(), &["1"]);
    assert!(done.contains("Added back 0 tabs"), "{done}");
}

/// Runs `assh recover` with `args`, the password on standard input, and
/// returns what it printed; it must succeed.
fn recover(dir: &Path, args: &[&str]) -> String {
    let mut process = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args([
            "--state-dir",
            dir.join("state").to_str().unwrap(),
            "recover",
        ])
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("ASSH_LANG", "en")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{PASSWORD}\n").as_bytes())
        .unwrap();
    wait_until(|| process.try_wait().unwrap().is_some());
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_clean_exit_of_a_shell_that_lives_on_attaches_it_again() {
    // The daemon dropped this client although its shell runs on: the
    // attachment ends cleanly once, and the inventory says not ended.
    let dir = fixture(
        "#!/bin/sh\nif [ ! -f \"$ASSH_TEST_DIR/dropped\" ]; then touch \"$ASSH_TEST_DIR/dropped\"; exit 0; fi\nprintf ok > \"$ASSH_TEST_DIR/attached\"\nexec sleep 30\n",
        false,
    );
    fs::write(
        dir.path().join("remote-sessions.json"),
        r#"[{"name":"live","ended":false}]"#,
    )
    .unwrap();
    fs::create_dir(dir.path().join("state")).unwrap();
    let saved = r#"[{"host":"fixture","name":"live","title":"work"}]"#;
    fs::write(dir.path().join("state/sessions.json"), saved).unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| dir.path().join("attached").exists());
    assert_eq!(history(dir.path()), saved);
    workspace.quit();
}

#[test]
fn a_shell_killed_on_the_server_is_not_started_anew() {
    // `agent kill` drops the shell from the inventory and ends the
    // attachment cleanly: the tab ends instead of attaching a new shell.
    // Listed as running until the attachment ends, as `agent kill` does.
    let dir = fixture(
        "#!/bin/sh\nprintf x >> \"$ASSH_TEST_DIR/starts\"\nprintf '[]' > \"$ASSH_TEST_DIR/remote-sessions.json\"\nexit 0\n",
        false,
    );
    fs::write(
        dir.path().join("remote-sessions.json"),
        r#"[{"name":"killed","ended":false}]"#,
    )
    .unwrap();
    fs::create_dir(dir.path().join("state")).unwrap();
    fs::write(
        dir.path().join("state/sessions.json"),
        r#"[{"host":"fixture","name":"killed"}]"#,
    )
    .unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| history(dir.path()) == "[]");
    assert_eq!(lines_or_bytes(&dir.path().join("starts")), 1);
    workspace.quit();
}

#[test]
fn a_shell_killed_while_its_server_did_not_answer_is_not_started_after_a_restart() {
    // The shell exits cleanly, and the inventory that would confirm it
    // fails: the tab waits. assh is closed meanwhile, and when it comes
    // back the shell is gone from the server, as after `agent kill`.
    let dir = fixture(
        "#!/bin/sh\nprintf x >> \"$ASSH_TEST_DIR/starts\"\ntouch \"$ASSH_TEST_DIR/list-fails\"\nexit 0\n",
        false,
    );
    fs::write(
        dir.path().join("remote-sessions.json"),
        r#"[{"name":"killed","ended":false}]"#,
    )
    .unwrap();
    fs::create_dir(dir.path().join("state")).unwrap();
    fs::write(
        dir.path().join("state/sessions.json"),
        r#"[{"host":"fixture","name":"killed"}]"#,
    )
    .unwrap();
    let marked = || {
        fs::read_to_string(dir.path().join("state/settings.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|settings| settings["ending_tabs"].as_array().map(Vec::len))
            == Some(1)
    };
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| lines_or_bytes(&dir.path().join("starts")) == 1);
    wait_until(marked);
    workspace.quit();
    assert_eq!(lines_or_bytes(&dir.path().join("starts")), 1);
    fs::remove_file(dir.path().join("list-fails")).unwrap();
    fs::write(dir.path().join("remote-sessions.json"), "[]").unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| history(dir.path()) == "[]");
    assert_eq!(lines_or_bytes(&dir.path().join("starts")), 1);
    // Settled: the mark goes with the tab.
    wait_until(|| {
        fs::read_to_string(dir.path().join("state/settings.json"))
            .is_ok_and(|text| text.contains("\"ending_tabs\": []"))
    });
    workspace.quit();
}

#[test]
fn a_restored_tab_that_fails_is_kept_and_tried_again() {
    // Attaching fails until `healed` exists, as a server that is down for
    // a while would.
    let dir = fixture(
        "#!/bin/sh\nprintf x >> \"$ASSH_TEST_DIR/starts\"\nif [ -f \"$ASSH_TEST_DIR/healed\" ]; then printf ok > \"$ASSH_TEST_DIR/attached\"; exec sleep 30; fi\nprintf 'refused\\n' >&2\nexit 1\n",
        false,
    );
    fs::create_dir(dir.path().join("state")).unwrap();
    fs::write(
        dir.path().join("state/sessions.json"),
        r#"[{"host":"fixture","name":"old-session","title":"work"}]"#,
    )
    .unwrap();
    let saved = r#"[{"host":"fixture","name":"old-session","title":"work"}]"#;
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("failed");
    assert_eq!(history(dir.path()), saved);
    // Tried again on its own, after a backoff.
    wait_until(|| lines_or_bytes(&dir.path().join("starts")) >= 2);
    assert_eq!(history(dir.path()), saved);
    workspace.quit();
    // A new start keeps it too, and attaches once the server answers.
    let mut restarted = Workspace::start(dir.path());
    restarted.wait_text("SERVERS");
    fs::write(dir.path().join("healed"), "").unwrap();
    wait_until(|| dir.path().join("attached").exists());
    assert_eq!(history(dir.path()), saved);
    restarted.quit();
}

fn lines_or_bytes(path: &Path) -> usize {
    fs::read(path).map(|bytes| bytes.len()).unwrap_or_default()
}

#[test]
fn agent_confirmed_closed_history_disappears_without_reattaching() {
    let dir = fixture(
        "#!/bin/sh\nprintf bad > \"$ASSH_TEST_DIR/attached\"\nexit 1\n",
        false,
    );
    fs::create_dir(dir.path().join("state")).unwrap();
    fs::write(
        dir.path().join("state/sessions.json"),
        r#"[{"host":"fixture","name":"old-session"}]"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("remote-sessions.json"),
        r#"[{"name":"old-session","ended":true}]"#,
    )
    .unwrap();
    let mut workspace = Workspace::start(dir.path());
    wait_until(|| history(dir.path()) == "[]");
    assert!(!dir.path().join("attached").exists());
    workspace.quit();
}

#[test]
fn a_server_newer_than_this_client_stops_it_with_a_box_and_is_never_replaced() {
    // The probe finds a newer agent; anything else the client ran there
    // would be an attempt to replace it or to attach.
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/commands\"\ncase \"$*\" in *ASSH_MISSING*) printf 'assh 99.0.0\\nLinux\\nx86_64\\n'; exit 0;; esac\nexit 1\n",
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
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("Update assh");
    workspace.wait_text("99.0.0");
    workspace.wait_text("install.sh");
    let commands = fs::read_to_string(dir.path().join("commands")).unwrap();
    for attempt in ["agent attach", "cat >", "mktemp"] {
        assert!(!commands.contains(attempt), "{attempt} in {commands}");
    }
    // The box takes the keys until Enter closes it; then q quits.
    workspace.send(b"\r");
    workspace.quit();
    let commands = fs::read_to_string(dir.path().join("commands")).unwrap();
    for attempt in ["agent attach", "cat >", "mktemp"] {
        assert!(!commands.contains(attempt), "{attempt} in {commands}");
    }
}

#[test]
fn a_tab_that_reconnects_to_a_server_updated_meanwhile_stops_with_the_box() {
    // The same version at first; once attached, another computer updates
    // the server and the connection drops.
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/commands\"\ncase \"$*\" in *ASSH_MISSING*) if [ -f \"$ASSH_TEST_DIR/updated\" ]; then printf 'assh 99.0.0\\n'; else printf 'assh {}\\n'; fi; printf 'Linux\\nx86_64\\n'; exit 0;; esac\ntouch \"$ASSH_TEST_DIR/updated\"\nprintf 'ATTACHED\\r\\n'\nsleep 1\nexit 255\n",
        env!("CARGO_PKG_VERSION")
    );
    let dir = fixture(&script, false);
    let config = dir.path().join("config.toml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("auto_install = false", "auto_install = true"),
    )
    .unwrap();
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("ATTACHED");
    workspace.wait_text("Update assh");
    workspace.wait_text("99.0.0");
    let commands = fs::read_to_string(dir.path().join("commands")).unwrap();
    // Attached once, and not again once the server was newer.
    assert_eq!(commands.matches("agent attach").count(), 1, "{commands}");
    for attempt in ["cat >", "mktemp"] {
        assert!(!commands.contains(attempt), "{attempt} in {commands}");
    }
    workspace.send(b"\r");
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
    while !String::from_utf8_lossy(&output).contains("SERVERS") {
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
    workspace.wait_text(&open_tab(0));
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
    workspace.wait_text(&open_tab(0));
    let started = Instant::now();
    workspace.send(b"\x02q");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_failed_verification_keeps_the_tab_until_the_server_answers() {
    for restore in [true, false] {
        let dir = fixture(
            "#!/bin/sh\nprintf ok > \"$ASSH_TEST_DIR/attached\"\nexec sleep 30\n",
            false,
        );
        fs::create_dir(dir.path().join("state")).unwrap();
        let saved = r#"[{"host":"fixture","name":"bad-session","title":"work"}]"#;
        fs::write(dir.path().join("state/sessions.json"), saved).unwrap();
        fs::write(dir.path().join("remote-sessions.json"), "invalid inventory").unwrap();
        if !restore {
            let config = dir.path().join("config.toml");
            let mut text = fs::read_to_string(&config).unwrap();
            text.push_str("restore_sessions = false\n");
            fs::write(config, text).unwrap();
        }
        let mut workspace = Workspace::start(dir.path());
        if !restore {
            workspace.wait_text("SERVERS");
            workspace.send(b"0\r");
        }
        // The check fails: the tab says so and stays, unattached.
        workspace.wait_text("failed");
        assert_eq!(history(dir.path()), saved);
        assert!(!dir.path().join("attached").exists());
        workspace.quit();
        let mut restarted = Workspace::start(dir.path());
        restarted.wait_text("SERVERS");
        assert_eq!(history(dir.path()), saved);
        restarted.quit();
        // Once the inventory is readable, a retry attaches it.
        fs::write(dir.path().join("remote-sessions.json"), "[]").unwrap();
        let mut healed = Workspace::start(dir.path());
        if !restore {
            healed.wait_text("SERVERS");
            healed.send(b"0\r");
        }
        wait_until(|| dir.path().join("attached").exists());
        assert_eq!(history(dir.path()), saved);
        healed.quit();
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
    workspace.wait_text(&open_tab(0));
    workspace.send(b"echo l-reached-the-shell\n");
    workspace.wait_text("l-reached-the-shell");
    workspace.quit();
    // Nothing was interpreted as the language key. The file may exist for
    // the last tab's hint, but it holds no language.
    let settings = fs::read_to_string(dir.path().join("state/settings.json")).unwrap_or_default();
    assert!(!settings.contains("language"), "{settings}");
}

#[test]
fn the_dashboard_opens_only_after_the_right_password_and_never_echoes_it() {
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    let mut first = Workspace::start_locked(dir.path());
    first.wait_text("cannot be recovered");
    first.wait_text("New password: ");
    first.send(b"too short\r");
    first.wait_text("Use at least 12 characters");
    first.wait_text("New password: ");
    first.send(format!("{PASSWORD}\r").as_bytes());
    first.wait_text("Repeat the password: ");
    first.send(format!("{PASSWORD}\r").as_bytes());
    first.wait_text("SERVERS");
    first.quit();

    let mut second = Workspace::start_locked(dir.path());
    second.wait_text("Password: ");
    second.send(b"not the right password\r");
    second.wait_text("Wrong password");
    second.wait_text("Password: ");
    second.send(format!("{PASSWORD}\r").as_bytes());
    second.wait_text("SERVERS");
    second.quit();
    for workspace in [&first, &second] {
        let seen = String::from_utf8_lossy(&workspace.seen);
        // The name heads the first prompt once, retries included; the
        // dashboard draws its own afterwards.
        let banner = "\x1b[1;38;5;39m▄▀▀█\x1b[0;1m";
        let prompt = seen.find("assword: ").unwrap();
        let dashboard = seen.find("SERVERS").unwrap();
        assert!(seen.find(banner).unwrap() < prompt, "{seen}");
        // An existing vault's first prompt sits beside the name's second
        // row; a first password is chosen under it.
        assert_eq!(
            seen.contains("\x1b[0m  Password: "),
            std::ptr::eq(workspace, &second),
            "{seen}"
        );
        assert_eq!(seen[..dashboard].matches(banner).count(), 1, "{seen}");
        assert!(!seen.contains(PASSWORD), "the password was echoed");
        assert!(!seen.contains("not the right password"));
        assert!(!seen.contains("too short"));
    }
}

#[test]
fn three_wrong_passwords_end_the_program_without_opening_anything() {
    let dir = fixture(
        "#!/bin/sh\nprintf x > \"$ASSH_TEST_DIR/ssh-ran\"\nexec sleep 30\n",
        true,
    );
    Workspace::start(dir.path()).quit();
    fs::remove_file(dir.path().join("ssh-ran")).ok();
    let mut workspace = Workspace::start_locked(dir.path());
    for _ in 0..3 {
        workspace.wait_text("Password: ");
        workspace.send(b"a wrong password\r");
        workspace.wait_text("Wrong password");
    }
    workspace.wait_text("Too many wrong passwords");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
    // Not even a tunnel from config.toml started before the password.
    assert!(!dir.path().join("ssh-ran").exists());
}

fn lock_after(dir: &Path, seconds: u32) {
    let config = dir.join("config.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(&format!("auto_lock_seconds = {seconds}\n"));
    fs::write(config, text).unwrap();
}

#[test]
fn an_idle_dashboard_locks_and_only_the_password_brings_it_back() {
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    lock_after(dir.path(), 1);
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.wait_text(LOCKED);
    // `q` leaves an unlocked dashboard; here it is only a wrong password.
    workspace.send(b"q");
    thread::sleep(Duration::from_millis(300));
    assert!(workspace.child.try_wait().unwrap().is_none(), "q quit");
    workspace.send(b"\r");
    workspace.wait_text("Wrong password");
    workspace.send(format!("{PASSWORD}\r").as_bytes());
    workspace.wait_text("SERVERS");
    // Unlocking starts the clock again, and Ctrl+C leaves from the lock.
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_key_behind_many_terminal_replies_is_read_before_a_tab_opens() {
    // `n` opens a tab; in the same write come thirty cursor positions, as
    // a program that asked for them may leave behind, and then Enter. The
    // Enter is read before the tab opens: left behind the replies, it
    // would wait in the dashboard's queue and, back there, open a tab.
    let dir = fixture(
        "#!/bin/sh\nprintf x >> \"$ASSH_TEST_DIR/starts\"\nprintf 'READY\\r\\n'\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_with(dir.path(), false, Some("en"));
    workspace.wait_text("SESSIONS");
    let mut keys = b"n".to_vec();
    for _ in 0..30 {
        keys.extend(b"\x1b[12;40R");
    }
    keys.push(b'\r');
    workspace.send(&keys);
    workspace.wait_text("READY");
    workspace.send(b"\x02d");
    workspace.wait_text("tab saved");
    // A key typed now comes after anything still queued: once it has
    // acted, a queued Enter would have opened a tab.
    workspace.send(b"l");
    wait_until(|| {
        fs::read_to_string(dir.path().join("state/settings.json"))
            .is_ok_and(|saved| saved.contains("pt-BR"))
    });
    assert_eq!(lines_or_bytes(&dir.path().join("starts")), 1);
    workspace.quit();
}

#[test]
fn with_the_password_from_a_pipe_an_unfinished_paste_does_not_hold_up_the_dashboard() {
    // The keys come from the terminal although standard input is a pipe.
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    lock_after(dir.path(), 2);
    let mut workspace = Workspace::start_password_piped(dir.path());
    workspace.wait_text("SERVERS");
    // A piped password gets no name above its prompt.
    let seen = String::from_utf8_lossy(&workspace.seen).into_owned();
    assert!(!seen.contains("\x1b[1;38;5;39m▄▀▀█\x1b[0;1m"), "{seen}");
    workspace.send(b"\x1b[200~half a paste");
    workspace.wait_text(LOCKED);
    // The paste may have stopped for good by now; if not, it ends here.
    workspace.send(b"\x1b[201~");
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_paste_split_as_a_tab_opens_never_reaches_the_shell_as_keys() {
    // `n` opens a tab, and a paste starts in the same write; its rest
    // comes only once the tab is open. What the dashboard read of it goes
    // on in the tab, so the shell gets one paste, markers and all, instead
    // of its rest as typed keys.
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SESSIONS");
    workspace.send(b"n\x1b[200~first ");
    // The tab is drawn; its server may still be starting. Waiting for that
    // could outlast the two seconds after which a paste counts as stopped.
    workspace.wait_text(&open_tab(0));
    workspace.send(b"half\r\x1b[201~marker\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("marker"));
    assert!(
        typed().starts_with("\x1b[200~first half\n\x1b[201~marker"),
        "{:?}",
        typed()
    );
    workspace.quit();
}

#[test]
fn a_paste_begun_at_the_lock_never_reaches_the_tab() {
    // The password, then a paste in the same write, whose rest comes once
    // the lock has opened: all of it belongs to nobody.
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    lock_after(dir.path(), 2);
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(LOCKED);
    workspace.send(format!("{PASSWORD}\r\x1b[200~bad ").as_bytes());
    workspace.wait_text("0 fixture");
    workspace.send(b"rest\r\x1b[201~");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    let typed = typed();
    assert!(
        !typed.contains("bad") && !typed.contains("rest"),
        "{typed:?}"
    );
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_paste_begun_at_the_lock_is_dropped_however_long_it_stops() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    // Longer than the pause below, so the lock does not come back in it.
    lock_after(dir.path(), 5);
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(LOCKED);
    workspace.send(format!("{PASSWORD}\r\x1b[200~bad ").as_bytes());
    // The notice says what happens to the keys meanwhile.
    workspace.wait_text("DROPPING A PASTE");
    // Longer than a paste that is not being dropped may stop; nothing
    // shows when that has passed, so time has to.
    thread::sleep(Duration::from_secs(3));
    workspace.send(b"typed meanwhile\r\x1b[201~");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    let typed = typed();
    assert!(
        !typed.contains("bad") && !typed.contains("meanwhile"),
        "{typed:?}"
    );
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_paste_opener_split_while_the_password_is_checked_never_reaches_the_tab() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    lock_after(dir.path(), 2);
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(LOCKED);
    workspace.send(format!("{PASSWORD}\r").as_bytes());
    // Two bytes of the opener while the password is checked, the rest of
    // the paste once the lock has opened.
    workspace.send(b"\x1b[");
    workspace.wait_text("0 fixture");
    workspace.send(b"200~echo bad\r\x1b[201~");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    let typed = typed();
    assert!(!typed.contains("bad"), "{typed:?}");
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn keys_behind_terminal_replies_at_the_lock_are_dropped_on_unlock() {
    // The password, then thirty cursor positions and `q`, in one write:
    // what comes after the password belongs to nobody, so the `q` must
    // not quit the dashboard that reappears.
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    lock_after(dir.path(), 3);
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text(LOCKED);
    let mut keys = format!("{PASSWORD}\r").into_bytes();
    for _ in 0..30 {
        keys.extend(b"\x1b[12;40R");
    }
    keys.push(b'q');
    workspace.send(&keys);
    workspace.wait_text("SERVERS");
    // A key typed now comes after anything still queued: once it has
    // acted, a queued `q` would have quit.
    workspace.send(b"l");
    wait_until(|| {
        fs::read_to_string(dir.path().join("state/settings.json"))
            .is_ok_and(|saved| saved.contains("pt-BR"))
    });
    assert!(workspace.child.try_wait().unwrap().is_none(), "q quit");
    workspace.quit();
}

#[test]
fn a_paste_that_never_ends_does_not_hold_up_the_dashboard() {
    // A terminal that stops in the middle of a paste: the dashboard must
    // keep running, and so lock on time.
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    lock_after(dir.path(), 2);
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.send(b"\x1b[200~half a paste");
    workspace.wait_text(LOCKED);
    // The paste may have stopped for good by now; if not, it ends here.
    workspace.send(b"\x1b[201~");
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_paste_that_stopped_gives_the_keyboard_back() {
    let dir = fixture("#!/bin/sh\nexec sleep 30\n", false);
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.send(b"\x1b[200~half a paste");
    // Nothing shows that the paste was given up, so time has to pass: two
    // seconds without a byte, and a margin.
    thread::sleep(Duration::from_secs(3));
    workspace.send(b"q");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn an_idle_terminal_locks_and_nothing_typed_at_the_lock_reaches_the_server() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'x\\n' >> \"$ASSH_TEST_DIR/starts\"\nprintf 'READY\\r\\n'\n( while printf '.'; do sleep 0.2; done ) &\nwhile read line; do printf '%s\\n' \"$line\" >> \"$ASSH_TEST_DIR/input\"; done\n",
        false,
    );
    lock_after(dir.path(), 2);
    let input = dir.path().join("input");
    let received = || fs::read_to_string(&input).unwrap_or_default();
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"before\r");
    wait_until(|| received().contains("before"));
    // The server keeps printing; only the keyboard counts as activity.
    workspace.wait_text(LOCKED);
    workspace.send(b"typed at the lock\r");
    workspace.wait_text("Wrong password");
    workspace.send(format!("{PASSWORD}\r").as_bytes());
    // The same tab comes back on the same connection.
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    wait_until(|| received().contains("after"));
    assert_eq!(lines(&dir.path().join("starts")), 1, "the lock reconnected");
    let received = received();
    assert!(!received.contains("typed at the lock"), "{received}");
    assert!(!received.contains(PASSWORD), "{received}");
    assert_eq!(received.lines().collect::<Vec<_>>(), ["before", "after"]);
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

#[test]
fn a_terminal_that_stopped_reading_still_locks_and_forwards_nothing_typed_meanwhile() {
    // After its first line the fake server prints without pause, so that a
    // terminal which stops reading makes assh's own output stall.
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nread first\nprintf '%s\\n' \"$first\" >> \"$ASSH_TEST_DIR/input\"\n( while printf '%01024d' 0; do sleep 0.005; done ) &\nwhile read line; do printf '%s\\n' \"$line\" >> \"$ASSH_TEST_DIR/input\"; done\n",
        false,
    );
    lock_after(dir.path(), 2);
    let input = dir.path().join("input");
    let received = || fs::read_to_string(&input).unwrap_or_default();
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace
        .stalled
        .store(true, std::sync::atomic::Ordering::Relaxed);
    workspace.send(b"go\r");
    wait_until(|| received().contains("go"));
    // Nothing can be observed while the terminal is not being read, so the
    // only way to get past the two-second deadline is to let time pass.
    thread::sleep(Duration::from_secs(4));
    workspace.send(b"typed at the lock\r");
    thread::sleep(Duration::from_millis(500));
    assert!(!received().contains("typed at the lock"));
    // The terminal reads again: the first thing to appear is the lock.
    workspace
        .stalled
        .store(false, std::sync::atomic::Ordering::Relaxed);
    workspace.wait_text(LOCKED);
    workspace.send(format!("{PASSWORD}\r").as_bytes());
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    wait_until(|| received().contains("after"));
    let received = received();
    assert!(!received.contains("typed at the lock"), "{received}");
    assert!(!received.contains(PASSWORD), "{received}");
    workspace.wait_text(LOCKED);
    workspace.send(b"\x03");
    wait_until(|| workspace.child.try_wait().unwrap().is_some());
}

/// Output that piled up while the terminal was not reading is shown as
/// soon as it reads again, not a few pieces per tick.
#[test]
fn output_held_back_by_a_stalled_terminal_arrives_at_once_when_it_reads() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nread go\ni=0\nwhile [ $i -lt 3000 ]; do printf 'burst %05d\\r\\n' $i; i=$((i+1)); done\nprintf 'BURST''-END\\r\\n'\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("READY");
    workspace
        .stalled
        .store(true, std::sync::atomic::Ordering::Relaxed);
    workspace.send(b"go\r");
    // The burst fills every queue on the way while nothing is read.
    thread::sleep(Duration::from_secs(2));
    workspace
        .stalled
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let reading = Instant::now();
    workspace.wait_text("BURST-END");
    assert!(
        reading.elapsed() < Duration::from_millis(1500),
        "the rest took {:?}",
        reading.elapsed()
    );
    workspace.quit();
}

#[test]
fn a_second_switch_typed_while_the_first_opens_takes_what_follows() {
    // Each shell keeps what it receives in a file named after its tab.
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed-$name\"\n",
        false,
    );
    let file_with = |text: &str| {
        wait_until(|| {
            fs::read_dir(dir.path()).unwrap().any(|entry| {
                fs::read_to_string(entry.unwrap().path())
                    .unwrap_or_default()
                    .contains(text)
            })
        });
        fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| fs::read_to_string(path).unwrap_or_default().contains(text))
            .unwrap()
    };
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    for (tab, mark) in [(1, "first\n"), (2, "second\n")] {
        workspace.send(b"\x02d");
        workspace.wait_text("SESSIONS");
        workspace.send(b"n");
        workspace.wait_text(&open_tab(tab));
        workspace.send(mark.as_bytes());
    }
    let tab1 = file_with("first");
    let tab2 = file_with("second");
    workspace.send(b"\x020");
    workspace.wait_text(&open_tab(0));
    // To the next tab and on to tab 2 at once, then what is typed there.
    workspace.send(b"\x02]\x022");
    workspace.send(b"secret\n");
    workspace.wait_text(&open_tab(2));
    wait_until(|| fs::read_to_string(&tab2).unwrap().contains("secret"));
    assert!(!fs::read_to_string(&tab1).unwrap().contains("secret"));
    workspace.quit();
}

#[test]
fn an_escape_after_the_prefix_still_opens_a_paste() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    workspace.send(b"\x02\x1b[200~whole\x1b[201~one\n");
    wait_until(|| typed().contains("one"));
    // The opener split from the prefix as well.
    workspace.send(b"\x02\x1b[2");
    workspace.send(b"00~split\x1b[201~two\n");
    wait_until(|| typed().contains("two"));
    assert!(
        typed().contains("\x1b[200~whole\x1b[201~one\n\x1b[200~split\x1b[201~two"),
        "{:?}",
        typed()
    );
    workspace.quit();
}

#[test]
fn a_prompt_reads_what_came_with_its_shortcut_and_pastes_as_text() {
    let dir = fixture(
        "#!/bin/sh\nprintf 'READY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    // The shortcut and the name in one read: the name is the prompt's.
    workspace.send(b"\x02,first-name\r");
    wait_until(|| history(dir.path()).contains("first-name"));
    // A paste into the prompt is text, its lines joined, and runs nothing.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"\x1b[200~pasted\nname\x1b[201~\r");
    wait_until(|| history(dir.path()).contains("pastedname"));
    // An arrow cancels it, whole: none of its bytes reach the shell.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"\x1bOA");
    workspace.send(b"marker\n");
    wait_until(|| typed().contains("marker"));
    assert!(!typed().contains("name"), "{:?}", typed());
    assert_eq!(typed(), "marker\n");
    // A lone Escape cancels at once, and a paste right after it is one.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"\x1b");
    // Past the 30 ms an Escape waits for its rest; nothing shows it.
    thread::sleep(Duration::from_millis(150));
    workspace.send(b"\x1b[200~p\x1b[201~again\n");
    wait_until(|| typed().contains("again"));
    assert_eq!(typed(), "marker\n\x1b[200~p\x1b[201~again\n");
    // A sequence cut short by a paste cancels, and the paste stays one.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"\x1b[1\x1b[200~a\nb\x1b[201~third\n");
    wait_until(|| typed().contains("third"));
    assert!(
        typed().ends_with("again\n\x1b[200~a\nb\x1b[201~third\n"),
        "{:?}",
        typed()
    );
    // A paste's opener split anywhere, each part well past an Escape's
    // wait, is still the prompt's paste: the shell gets none of it.
    workspace.send(b"\x02,");
    workspace.wait_text("Tab name");
    workspace.send(b"\x1b[");
    thread::sleep(Duration::from_millis(150));
    workspace.send(b"2");
    thread::sleep(Duration::from_millis(600));
    workspace.send(b"00~split\nup\x1b[201~\r");
    wait_until(|| history(dir.path()).contains("splitup"));
    workspace.send(b"fourth\n");
    wait_until(|| typed().contains("fourth"));
    assert!(typed().ends_with("third\nfourth\n"), "{:?}", typed());
    workspace.quit();
}

#[test]
fn the_file_browser_lists_the_servers_folders_and_downloads_where_assh_started() {
    // The server is this machine: `agent browse` and `file get` run the
    // real binary, as the agent installed at the usual place.
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done\ncase \"$*\" in *'agent browse'*|*'file get'*) exec /bin/sh -c \"$last\";; esac\nexec /bin/sh -i\n",
        false,
    );
    let root = dir.path();
    fs::create_dir_all(root.join(".local/bin")).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_assh"), root.join(".local/bin/assh")).unwrap();
    let mut config = fs::read_to_string(root.join("config.toml")).unwrap();
    config.push_str(&format!(
        "remote_runtime = {:?}\n",
        root.join("rt").to_str().unwrap()
    ));
    fs::write(root.join("config.toml"), config).unwrap();
    let name = "it's $(touch pwned).pdf";
    fs::create_dir(root.join("remote")).unwrap();
    fs::write(root.join("remote").join(name), b"remote \0bytes").unwrap();
    // Already there where assh started: the download takes another name.
    fs::write(root.join(name), b"mine").unwrap();
    let mut workspace = Workspace::start_mode(root, true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02g");
    // With no daemon to ask, the browser starts at home.
    workspace.wait_text("Path or filter: ");
    workspace.wait_text("remote/");
    workspace.send(b"remot");
    workspace.wait_text("remot");
    workspace.send(b"\r");
    // The title names the folder listed; home has a file of that name too.
    workspace.wait_text("/remote ");
    workspace.wait_text("$(touch pwned).pdf");
    workspace.send(b"\x1b[B");
    if cfg!(target_os = "linux") {
        // The clipboard is touched only where there is none to overwrite.
        workspace.send(b"\r");
        workspace.wait_text("saved to");
        let first = root.join("it's $(touch pwned).1.pdf");
        assert_eq!(fs::read(&first).unwrap(), b"remote \0bytes");
        // A path pasted and confirmed downloads too.
        workspace.send(b"\x02g");
        workspace.wait_text("Path or filter: ");
        workspace.send(format!("\x1b[200~~/remote/{name}\x1b[201~").as_bytes());
        workspace.send(b"\r");
        workspace.wait_text("saved to");
        assert_eq!(
            fs::read(root.join("it's $(touch pwned).2.pdf")).unwrap(),
            b"remote \0bytes"
        );
        assert_eq!(fs::read(root.join(name)).unwrap(), b"mine");
    } else {
        workspace.send(b"\x1b");
        workspace.wait_text("SSH active");
    }
    // Closed, the keyboard is the shell's again.
    workspace.send(b"echo back > typed-after\r");
    wait_until(|| root.join("typed-after").exists());
    assert!(!root.join("pwned").exists());
    assert!(!root.join("remote/pwned").exists());
    workspace.quit();
}

#[test]
fn the_file_browser_asks_for_the_sudo_password_once_and_explains_a_refusal() {
    // The server's agent, as it answers when the tab runs as bob and alice
    // logged in: sudo asks for alice's password, or alice has no sudo.
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *'agent browse'*)\n n=$(cat \"$ASSH_TEST_DIR/runs\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$ASSH_TEST_DIR/runs\"\n if [ $n -ge 3 ]; then printf '{\"access\":\"denied\",\"user\":\"bob\",\"login\":\"alice\"}\\n'; else\n printf '{\"access\":\"password\",\"user\":\"bob\",\"login\":\"alice\"}\\n'\n read -r pw; printf '%s\\n' \"$pw\" >> \"$ASSH_TEST_DIR/passwords\"\n if [ \"$pw\" != right ]; then printf '{\"access\":\"wrong\",\"user\":\"bob\",\"login\":\"alice\"}\\n'; read -r pw; printf '%s\\n' \"$pw\" >> \"$ASSH_TEST_DIR/passwords\"; fi\n printf '{\"access\":\"user\",\"user\":\"bob\",\"login\":\"alice\"}\\n'; fi\n read -r request\n printf '{\"listing\":{\"dir\":\"/srv/work\",\"entries\":[{\"name\":\"deep\",\"kind\":\"dir\",\"size\":0}],\"truncated\":false}}\\n'\n exec cat >/dev/null;;\nesac\nexec /bin/sh -i\n",
        false,
    );
    let root = dir.path();
    let mut workspace = Workspace::start_mode(root, true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02g");
    workspace.wait_text("sudo password");
    workspace.wait_text("Esc shows alice");
    workspace.send(b"nope\r");
    workspace.wait_text("Wrong password");
    workspace.send(b"\x1b[200~ri\x1b[201~ght\r");
    // Listed as bob, where bob's shell is.
    workspace.wait_text("bob@");
    workspace.wait_text("deep/");
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    // Asked again, the tab gives the password it was given, unseen.
    workspace.send(b"\x02g");
    workspace.wait_text("bob@");
    workspace.wait_text("deep/");
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    assert_eq!(
        fs::read_to_string(root.join("passwords")).unwrap(),
        "nope\nright\nright\n"
    );
    let seen = String::from_utf8_lossy(&workspace.seen).into_owned();
    assert!(!seen.contains("nope") && !seen.contains("right"), "{seen}");
    // alice cannot become bob: the box says why, and Enter leaves the list.
    workspace.send(b"\x02g");
    workspace.wait_text("No permission");
    workspace.send(b"\r");
    workspace.wait_text("deep/");
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    workspace.quit();
}

/// Lines of 1 KiB a shell must write to be sure its output was read: more
/// than the client's output queue (128 reads of up to 32 KiB) and the
/// terminal's buffer hold.
const LINES_PAST_THE_QUEUES: u64 = 6_000;

/// How many lines the test shell says it wrote.
fn progress(dir: &Path) -> u64 {
    fs::read_to_string(dir.join("progress"))
        .ok()
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

/// Waits until the test shell wrote `lines`, with a deadline long enough
/// for a loaded machine: the screen model takes a few MiB a second.
fn wait_for_lines(dir: &Path, lines: u64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while progress(dir) <= lines {
        assert!(
            Instant::now() < deadline,
            "the shell stopped at {} lines",
            progress(dir)
        );
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn a_shell_that_keeps_writing_is_read_while_the_file_browser_is_open() {
    // Lines of 1 KiB, and the count of them written so far.
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *'agent browse'*) exit 1;; esac\ni=0; while :; do printf 'line %s %01000d\\r\\n' \"$i\" 0; i=$((i+1)); echo \"$i\" > \"$ASSH_TEST_DIR/progress\"; done\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02g");
    workspace.wait_text("Path or filter: ");
    // Far more than the output queue and the terminal hold: a shell nobody
    // reads would have stopped long before.
    let opened = progress(dir.path());
    wait_for_lines(dir.path(), opened + LINES_PAST_THE_QUEUES);
    workspace.send(b"\x1b");
    // Closed, the shell's screen is shown again with the footer.
    workspace.wait_text("SSH active");
    workspace.quit();
}

#[test]
fn the_file_browser_is_laid_out_again_when_the_window_changes_size() {
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *'agent browse'*) exit 1;; esac\nexec /bin/sh -i\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02g");
    workspace.wait_text("Path or filter: ");
    workspace.resize(16, 70);
    // Cleared and drawn again for the new size.
    workspace.wait_text("\x1b[0m\x1b[2J");
    workspace.wait_text("Path or filter: ");
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    workspace.quit();
}

#[test]
fn modes_the_shell_set_while_browsing_reach_the_terminal_on_close() {
    // The shell asks for marked pastes and application keys only once the
    // browser is open, then writes far more than any queue holds, so the
    // requests have been read.
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *'agent browse'*) exit 1;; esac\nprintf 'READY\\r\\n'\nwhile [ ! -f \"$ASSH_TEST_DIR/browsing\" ]; do sleep 0.05; done\nprintf '\\033[?2004h\\033[?1h\\033='\ni=0; while :; do printf 'line %s %01000d\\r\\n' \"$i\" 0; i=$((i+1)); echo \"$i\" > \"$ASSH_TEST_DIR/progress\"; done\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("READY");
    workspace.send(b"\x02g");
    workspace.wait_text("Path or filter: ");
    fs::write(dir.path().join("browsing"), "").unwrap();
    wait_for_lines(dir.path(), LINES_PAST_THE_QUEUES);
    let closed = workspace.seen.len();
    workspace.send(b"\x1b");
    workspace.wait_text("SSH active");
    let after = &workspace.seen[closed..];
    let has = |sequence: &[u8]| {
        after
            .windows(sequence.len())
            .any(|window| window == sequence)
    };
    assert!(!has(b"\x1b[?2004l"), "marked pastes were switched off");
    assert!(has(b"\x1b[?1h"), "cursor keys left in normal mode");
    assert!(has(b"\x1b="), "keypad left in normal mode");
    workspace.quit();
}

/// A shell the server lists, opened by someone else with the same login
/// there: Enter on the server offers it, and choosing it attaches to it by
/// its name instead of starting a new one.
#[test]
fn enter_on_a_server_offers_its_open_shells_and_joins_the_one_chosen() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/starts\"\nprintf 'READY\\r\\n'\nexec sleep 30\n",
        false,
    );
    let theirs = "assh-1700000000000000000";
    fs::write(
        dir.path().join("remote-sessions.json"),
        format!(r#"[{{"name":"{theirs}","ended":false,"clients":1}}]"#),
    )
    .unwrap();
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.send(b"\r");
    // The wait's box carries the same title: the list is there once its
    // rows are.
    workspace.wait_text("unnamed");
    // Down to that shell, then Enter.
    workspace.send(b"\x1b[B\r");
    wait_until(|| {
        fs::read_to_string(dir.path().join("starts"))
            .unwrap_or_default()
            .contains(&format!("agent attach {theirs}"))
    });
    workspace.wait_text("READY");
    workspace.quit();
    assert!(history(dir.path()).contains(theirs));
    // Only that shell was attached: no new one was started beside it.
    let starts = fs::read_to_string(dir.path().join("starts")).unwrap();
    assert_eq!(starts.lines().count(), 1, "{starts}");
}

/// A shell that ended between the list and the choice is not started anew
/// under its name: whoever chose it would be typing into a shell alone.
#[test]
fn a_listed_shell_that_ended_before_it_was_chosen_is_not_started() {
    let dir = fixture(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ASSH_TEST_DIR/starts\"\nprintf 'READY\\r\\n'\nexec sleep 30\n",
        false,
    );
    let theirs = "assh-1700000000000000000";
    let list = dir.path().join("remote-sessions.json");
    fs::write(
        &list,
        format!(r#"[{{"name":"{theirs}","ended":false,"clients":1}}]"#),
    )
    .unwrap();
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.send(b"\r");
    workspace.wait_text("unnamed");
    fs::write(&list, "[]").unwrap();
    workspace.send(b"\x1b[B\r");
    workspace.wait_text("ended");
    workspace.quit();
    assert!(!dir.path().join("starts").exists());
}

/// The shell in a tab follows the window at once: a command typed right
/// after the window narrows, or a font grows, is laid out for the new
/// width, not the old one. Runs the real agent behind a fake ssh that runs
/// the command where it is.
#[test]
fn a_command_typed_right_after_a_resize_sees_the_new_size() {
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done\nSHELL=/bin/sh exec /bin/sh -c \"$last\"\n",
        false,
    );
    let bin = dir.path().join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_assh"), bin.join("assh")).unwrap();
    // The daemon the first attachment starts ends with the test.
    struct Daemon(std::path::PathBuf);
    impl Drop for Daemon {
        fn drop(&mut self) {
            // Every shell it holds is ended and reaped by it first.
            let agent = |args: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_assh"))
                    .args(["agent", "--runtime"])
                    .arg(&self.0)
                    .args(args)
                    .output()
            };
            let listed = agent(&["list"])
                .ok()
                .and_then(|out| serde_json::from_slice::<serde_json::Value>(&out.stdout).ok());
            for shell in listed
                .as_ref()
                .and_then(|l| l.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(name) = shell["name"].as_str() {
                    let _ = agent(&["kill", name]);
                }
            }
            if let Ok(pid) = fs::read_to_string(self.0.join("agent.pid")) {
                let _ = Command::new("/bin/kill").arg(pid.trim()).status();
            }
        }
    }
    let uid = String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap();
    let _daemon = Daemon(dir.path().join(format!("assh-{}", uid.trim())));
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    workspace.send(b"\r");
    workspace.wait_text(&open_tab(0));
    let ask = |workspace: &mut Workspace, tag: &str| -> String {
        // The tag is split in the command so that its echo never matches.
        workspace.send(format!("echo \"{tag}\"'=:'\"$(stty size)\":\r").as_bytes());
        let needle = format!("{tag}=:");
        workspace.wait_text(&needle);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(bytes) = workspace._output.recv_timeout(Duration::from_millis(50)) {
                workspace.seen.extend(bytes);
            }
            let text = String::from_utf8_lossy(&workspace.seen).to_string();
            if let Some(at) = text.rfind(&needle)
                && let Some(end) = text[at + needle.len()..].find(':')
            {
                return text[at + needle.len()..at + needle.len() + end].to_string();
            }
            assert!(Instant::now() < deadline, "no {needle}");
        }
    };
    let wide = ask(&mut workspace, "W0");
    assert!(wide.ends_with(" 120"), "{wide}");
    for (round, cols) in [(1, 80), (2, 100), (3, 70), (4, 120)] {
        workspace.resize(30, cols);
        let size = ask(&mut workspace, &format!("R{round}"));
        assert!(size.ends_with(&format!(" {cols}")), "round {round}: {size}");
    }
    workspace.quit();
}

/// A program's keyboard flags, focus reports, autowrap and cursor shape
/// are set back
/// when its tab is left and while a dialog reads keys, and set again when the tab
/// comes back, each tab with its own.
#[test]
fn keyboard_modes_follow_the_tab_and_its_dialogs() {
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nif [ \"$name\" = named-session ]; then printf '\\033[>5u\\033[?1004h\\033[?7l\\033[6 qREADY\\r\\n'; else printf '\\033[>3uOTHER\\r\\n'; fi\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("READY");
    // A dialog reads plain keys, and gives the program its modes back.
    workspace.send(b"\x02,");
    workspace.wait_text("\x1b[<99u\x1b[?1004l\x1b[?7h");
    workspace.send(b"\x1b");
    workspace.wait_text("\x1b[<99u\x1b[>5u\x1b[?1004h\x1b[?7l");
    // Leaving the tab turns them off on both screens.
    workspace.send(b"\x02d");
    workspace.wait_text("\x1b[<99u\x1b[?1004l\x1b[?7h\x1b[0 q\x1b(B\x1b)B\x0f\x1b[?1049l\x1b[<99u");
    workspace.wait_text("SESSIONS");
    workspace.send(b"n");
    workspace.wait_text("OTHER");
    // Back on the first tab, its own flags and cursor shape.
    workspace.send(b"\x020\r");
    workspace.wait_text("\x1b[6 q");
    workspace.wait_text("\x1b[<99u\x1b[>5u\x1b[?1004h\x1b[?7l");
    workspace.quit();
}

/// Keys a terminal sends in the kitty keyboard's encoding, as it does for a
/// program that asked for it, still make shortcuts: the prefix, the key
/// after it, with the keys let go in between, and none reaches the shell.
#[test]
fn shortcuts_work_with_keys_in_the_kitty_encoding() {
    let dir = fixture(
        "#!/bin/sh\nprintf '\\033[>9uREADY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("READY");
    workspace.send(b"\x1b[98;5u\x1b[98;5:3u\x1b[100u\x1b[100;1:3u");
    workspace.wait_text("SESSIONS");
    workspace.send(b"0\r");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    assert!(!typed().contains('\x1b'), "{:?}", typed());
    workspace.quit();
}

/// The Enter typed after a tab's number is the number's also in the kitty
/// keyboard's encoding: it never reaches the shell.
#[test]
fn the_enter_of_a_tab_number_in_the_kitty_encoding_reaches_no_shell() {
    let dir = fixture(
        "#!/bin/sh\nprintf '\\033[>9uREADY\\r\\n'\nexec cat >> \"$ASSH_TEST_DIR/typed\"\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.wait_text("READY");
    workspace.send(b"\x1b[98;5u\x1b[48u");
    workspace.send(b"\x1b[13u\x1b[13;1:3u");
    workspace.send(b"after\r");
    let typed = || fs::read_to_string(dir.path().join("typed")).unwrap_or_default();
    wait_until(|| typed().contains("after"));
    assert!(!typed().contains("13"), "{:?}", typed());
    workspace.quit();
}

/// Switching to another tab by its number in the kitty keyboard's
/// encoding: neither the keys let go nor the number's Enter, typed after
/// the switch, reach the tab it opens.
#[test]
fn a_tab_number_in_the_kitty_encoding_leaves_nothing_for_the_tab_it_opens() {
    let dir = fixture(
        "#!/bin/sh\nfor a; do last=$a; done; name=${last##* }\nprintf '\\033[>9uREADY-%s\\r\\n' \"$name\"\nexec cat >> \"$ASSH_TEST_DIR/typed-$name\"\n",
        false,
    );
    let typed_in = |tab: usize| {
        let mut text = String::new();
        for entry in fs::read_dir(dir.path()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let Some(shell) = name.strip_prefix("typed-") else {
                continue;
            };
            if (shell == "named-session") == (tab == 0) {
                text += &fs::read_to_string(entry.path()).unwrap_or_default();
            }
        }
        text
    };
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x02d");
    workspace.wait_text("SESSIONS");
    workspace.send(b"n");
    workspace.wait_text(&open_tab(1));
    workspace.send(b"\x1b[98;5u\x1b[98;5:3u\x1b[48u\x1b[48;1:3u");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x1b[13u\x1b[13;1:3u");
    workspace.send(b"after\r");
    wait_until(|| typed_in(0).contains("after"));
    assert_eq!(typed_in(0), "after\n");
    assert_eq!(typed_in(1), "");
    // Back with the number and its Enter at once, the Enter let go only
    // once the tab opened.
    workspace.send(b"\x1b[98;5u\x1b[98;5:3u\x1b[49u\x1b[49;1:3u\x1b[13u");
    workspace.wait_text(&open_tab(1));
    workspace.send(b"\x1b[13;1:3u");
    workspace.send(b"again\r");
    wait_until(|| typed_in(1).contains("again"));
    assert_eq!(typed_in(1), "again\n");
    // To the next tab, its key let go only once there; back to the
    // previous, its key let go at once.
    workspace.send(b"\x1b[98;5u\x1b[98;5:3u\x1b[93u");
    workspace.wait_text(&open_tab(0));
    workspace.send(b"\x1b[93;1:3umore\r");
    wait_until(|| typed_in(0).contains("more"));
    assert_eq!(typed_in(0), "after\nmore\n");
    workspace.send(b"\x1b[98;5u\x1b[98;5:3u\x1b[91u\x1b[91;1:3u");
    workspace.wait_text(&open_tab(1));
    workspace.send(b"last\r");
    wait_until(|| typed_in(1).contains("last"));
    assert_eq!(typed_in(1), "again\nlast\n");
    workspace.quit();
}

/// Modes a program sets while the tab's history is being read reach the
/// terminal once it is live again, though its output did not.
#[test]
fn modes_set_while_reading_the_history_reach_the_terminal_after() {
    let dir = fixture(
        "#!/bin/sh\ni=0; while [ $i -lt 80 ]; do printf 'history line %s\\r\\n' \"$i\"; i=$((i+1)); done\nprintf 'SCROLL_READY\\r\\n'\nwhile [ ! -f \"$ASSH_TEST_DIR/go\" ]; do sleep 0.05; done\nprintf '\\033[>5u\\033[?2004h'\ntouch \"$ASSH_TEST_DIR/done\"\nexec sleep 30\n",
        false,
    );
    let mut workspace = Workspace::start_mode(dir.path(), true);
    workspace.wait_text("SCROLL_READY");
    workspace.send(b"\x1b[<64;10;6M");
    workspace.wait_text("HISTORY · 3 lines");
    fs::write(dir.path().join("go"), "").unwrap();
    wait_until(|| dir.path().join("done").exists());
    // Read by the time a later wheel turn is.
    workspace.send(b"\x1b[<64;10;6M");
    workspace.wait_text("HISTORY · 6 lines");
    workspace.send(b"\x1b");
    workspace.wait_text("\x1b[?2004h");
    workspace.wait_text("\x1b[<99u\x1b[>5u");
    workspace.quit();
}

/// A tunnel runs in the background: nothing it starts, a jump host's
/// password prompt included, can open the terminal the dashboard is on.
#[test]
fn a_tunnel_has_no_terminal_to_prompt_on() {
    let dir = fixture(
        "#!/bin/sh\ncase \"$*\" in *15432*) if (: < /dev/tty) 2>/dev/null; then echo tty; else echo none; fi > \"$ASSH_TEST_DIR/tunnel-tty\";; esac\nexec sleep 30\n",
        true,
    );
    let mut workspace = Workspace::start(dir.path());
    workspace.wait_text("SERVERS");
    let seen = || fs::read_to_string(dir.path().join("tunnel-tty")).unwrap_or_default();
    wait_until(|| !seen().is_empty());
    assert_eq!(seen(), "none\n");
    workspace.quit();
}
