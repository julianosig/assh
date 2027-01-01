use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Agent(Child);
impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
/// Connects to the agent, waiting until it accepts connections. The socket
/// file appears when the agent binds it, slightly before it starts listening,
/// so the file existing is not enough.
fn connect(dir: &Path) -> UnixStream {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match UnixStream::connect(dir.join("agent.sock")) {
            Ok(socket) => return socket,
            Err(error) => {
                assert!(Instant::now() < deadline, "agent never accepted: {error}");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}
fn frame(socket: &mut UnixStream, tag: u8, bytes: &[u8]) {
    socket.write_all(&[tag]).unwrap();
    socket
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .unwrap();
    socket.write_all(bytes).unwrap();
}
fn query(dir: &Path) -> serde_json::Value {
    let mut socket = connect(dir);
    frame(&mut socket, b'l', b"");
    let mut bytes = vec![];
    socket.read_to_end(&mut bytes).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn attach(dir: &Path) -> UnixStream {
    let mut socket = connect(dir);
    frame(
        &mut socket,
        b'a',
        br#"{"name":"test-session","rows":24,"cols":80}"#,
    );
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
}
fn read_until(socket: &mut UnixStream, needle: &[u8]) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut output = vec![];
    loop {
        let mut buf = [0; 8192];
        let n = socket.read(&mut buf).unwrap_or_else(|error| {
            panic!(
                "{error} waiting for {:?} in {:?}",
                String::from_utf8_lossy(needle),
                String::from_utf8_lossy(&output)
            )
        });
        assert!(n > 0);
        output.extend(&buf[..n]);
        if output.windows(needle.len()).any(|w| w == needle) {
            return output;
        }
        assert!(Instant::now() < deadline);
    }
}
#[test]
fn detach_preserves_shell_and_original_protocol_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime", runtime.to_str().unwrap(), "serve"])
        .env("HOME", dir.path())
        .env("SHELL", "/bin/sh")
        .env("ASSH_LANG", "en")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let _agent = Agent(child);
    let mut first = attach(&runtime);
    frame(
        &mut first,
        b'i',
        b"export ASSH_TOKEN=preserved\nprintf '\\nREADY_NATIVE\\n'\n",
    );
    read_until(&mut first, b"\r\nREADY_NATIVE\r\n");
    let before = query(&runtime)[0]["pid"].clone();
    first.shutdown(std::net::Shutdown::Both).unwrap();
    drop(first);
    let mut second = attach(&runtime);
    // The screen as it was, drawn again.
    read_until(&mut second, b"READY_NATIVE");
    frame(&mut second,b'i',b"printf '\\nTOKEN=%s\\n' \"$ASSH_TOKEN\"\nprintf '\\033]52;c;dGVzdA==\\007\\033_Gi=31;OK\\033\\\\'\n");
    let bytes = read_until(&mut second, b"\x1b_Gi=31;OK\x1b\\");
    assert!(
        bytes
            .windows(b"\x1b]52;c;dGVzdA==\x07".len())
            .any(|w| w == b"\x1b]52;c;dGVzdA==\x07")
    );
    assert!(
        bytes
            .windows(b"TOKEN=preserved".len())
            .any(|w| w == b"TOKEN=preserved")
    );
    assert_eq!(query(&runtime)[0]["pid"], before);
    let mut kill = connect(&runtime);
    kill.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    frame(&mut kill, b'k', b"test-session");
    let mut response = vec![];
    kill.read_to_end(&mut response).unwrap();
    assert_eq!(query(&runtime).as_array().unwrap().len(), 0);
    assert!(fs::metadata(runtime.join("agent.pid")).is_ok());
}

/// Two terminals on one shell at once, as two people with the same login
/// share it: both see what either types, and the shell is one.
#[test]
fn two_attached_clients_share_one_shell() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime", runtime.to_str().unwrap(), "serve"])
        .env("HOME", dir.path())
        .env("SHELL", "/bin/sh")
        .env("ASSH_LANG", "en")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let _agent = Agent(child);
    let mut first = attach(&runtime);
    frame(&mut first, b'i', b"printf '\\nREADY_%s\\n' SHARED\n");
    read_until(&mut first, b"READY_SHARED");
    let mut second = attach(&runtime);
    read_until(&mut second, b"READY_SHARED");
    let list = query(&runtime);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["clients"], 2, "{list}");
    for (from, word) in [(0, "ONE"), (1, "TWO")] {
        let sender = if from == 0 { &mut first } else { &mut second };
        frame(
            sender,
            b'i',
            format!("printf 'FROM_%s\\n' {word}\n").as_bytes(),
        );
        let needle = format!("FROM_{word}");
        read_until(&mut first, needle.as_bytes());
        read_until(&mut second, needle.as_bytes());
    }
    // One leaving keeps the shell for the other.
    first.shutdown(std::net::Shutdown::Both).unwrap();
    drop(first);
    frame(&mut second, b'i', b"printf 'STILL_%s\\n' HERE\n");
    read_until(&mut second, b"STILL_HERE");
}

/// Clients tell a stopped daemon from a failure by this exact output, so it
/// must not change with the language.
#[test]
fn stopped_daemon_is_reported_identically_in_every_language() {
    for lang in ["en", "pt-BR"] {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_assh"))
            .args(["agent", "--runtime"])
            .arg(dir.path().join("runtime"))
            .arg("list")
            .env("ASSH_LANG", lang)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{lang}");
        assert!(output.stdout.is_empty(), "{lang}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr
                .lines()
                .any(|line| line == "Error: Agente indisponível"),
            "{lang}: {stderr}"
        );
    }
}

/// A failure whose message quotes a path must not be readable as the
/// stopped-daemon report, even if the path was chosen to look like it.
#[test]
fn a_runtime_path_cannot_forge_the_stopped_daemon_report() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("x\nError: Agente indisponível");
    fs::create_dir(&runtime).unwrap();
    // Not private, so the agent refuses it and reports the path.
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime"])
        .arg(&runtime)
        .arg("list")
        .env("ASSH_LANG", "en")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("must be a private directory"), "{stderr}");
    assert!(
        !stderr
            .lines()
            .any(|line| line == "Error: Agente indisponível"),
        "{stderr}"
    );
}

/// `agent metrics` prints samples without touching the runtime directory,
/// and stops once nobody reads them. Off Linux it has nothing to sample.
#[test]
fn metrics_stream_samples_and_need_no_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("never-created");
    let mut child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime"])
        .arg(&runtime)
        .arg("metrics")
        .env("HOME", dir.path())
        .env("ASSH_LANG", "en")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    // Killed and reaped whatever happens below.
    let mut agent = Agent(child);
    // The output is read on a thread, so every wait has a deadline.
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = Vec::new();
        let mut byte = [0];
        while !line.ends_with(b"\n") && line.len() <= 160 {
            match stdout.read(&mut byte) {
                Ok(1) => line.push(byte[0]),
                _ => break,
            }
        }
        let _ = tx.send(line);
        // Dropped here: nobody reads any more.
    });
    let line = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("no output in time");
    reader.join().unwrap();
    if cfg!(target_os = "linux") {
        let line = String::from_utf8(line).unwrap();
        let fields: Vec<&str> = line.trim_end().split(';').collect();
        assert_eq!(fields.len(), 7, "{line}");
        assert_eq!(fields[0], "1", "{line}");
        assert!(
            fields[1..].iter().all(|f| f.parse::<u64>().is_ok()),
            "{line}"
        );
    } else {
        assert!(line.is_empty(), "{line:?}");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = agent.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "metrics kept running unread");
        thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    assert!(!runtime.exists(), "the runtime directory was created");
}

/// A server whose agent is another build of this version, or an older
/// version, gets this build in its place on the next connection, and the
/// connection goes on with it.
#[test]
fn an_outdated_agent_is_replaced_by_this_build() {
    let current = format!("assh {}", env!("CARGO_PKG_VERSION"));
    replaced_on_connection(&current);
    if current != "assh 0.1.0" {
        replaced_on_connection("assh 0.1.0");
    }
}

fn replaced_on_connection(version: &str) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("server");
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    // The server: runs the remote command locally, at home, as sshd would.
    let ssh = dir.path().join("ssh");
    fs::write(
        &ssh,
        format!(
            "#!/bin/sh\nfor arg; do last=$arg; done\ncd '{home}'\nHOME='{home}' exec sh -c \"$last\"\n",
            home = home.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    // Another build, already installed: it answers like an agent, and only
    // that.
    let outdated = format!("#!/bin/sh\nprintf '%s\\n' '{version}'\n");
    fs::write(bin.join("assh"), &outdated).unwrap();
    fs::set_permissions(bin.join("assh"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        dir.path().join("ssh_config"),
        "Host fixture\n  HostName example.invalid\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("config.toml"),
        format!(
            "ssh_config = {:?}\n",
            dir.path().join("ssh_config").to_str().unwrap()
        ),
    )
    .unwrap();
    let file = dir.path().join("note.txt");
    fs::write(&file, "hello").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["--config"])
        .arg(dir.path().join("config.toml"))
        .args(["--state-dir"])
        .arg(dir.path().join("state"))
        .args(["upload", "fixture"])
        .arg(&file)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env("HOME", dir.path())
        .env("ASSH_LANG", "en")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The agent there is now this very build, and the upload went through it.
    assert_eq!(
        fs::read(bin.join("assh")).unwrap(),
        fs::read(env!("CARGO_BIN_EXE_assh")).unwrap()
    );
    let remote = String::from_utf8(output.stdout).unwrap();
    assert_eq!(fs::read_to_string(remote.trim()).unwrap(), "hello");
}

/// An upload names the tab it is for, so that the user that tab runs as can
/// read it; a tab no daemon knows leaves the upload the login user's.
#[test]
fn an_upload_for_a_tab_the_daemon_does_not_know_is_kept_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let mut put = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args([
            "file",
            "put",
            "--size",
            "5",
            "--session",
            "nosuch",
            "--runtime",
        ])
        .arg(&runtime)
        .args(["--", "note.txt"])
        .env("HOME", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    put.stdin.take().unwrap().write_all(b"hello").unwrap();
    let output = put.wait_with_output().unwrap();
    assert!(output.status.success());
    let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(path.starts_with(dir.path().join(".local/share/assh/uploads")));
    assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
    let mode = fs::metadata(path.parent().unwrap())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

/// The browser the agent starts as the tab's user says on stderr that it
/// serves, then lists and sends files as whoever runs it.
#[test]
fn the_browser_started_as_the_tabs_user_says_it_is_ready_and_serves() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    fs::write(home.join("note.txt"), "hello").unwrap();
    let mut browse = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "browse-here", "--home"])
        .arg(&home)
        .args(["--start", "999999999"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    browse
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"path\":\"\"}\n{\"path\":\"~/note.txt\",\"fetch\":true}\n")
        .unwrap();
    let output = browse.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr, b"assh-browse-ready\n");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines();
    let listing: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(listing["listing"]["dir"], home.to_str().unwrap());
    assert_eq!(lines.next(), Some("{\"data\":{\"size\":5}}"));
    assert_eq!(lines.next(), Some("hello"));
}

/// Where `agent browse` starts for the session of [`attach`].
#[cfg(target_os = "linux")]
fn browse_start(runtime: &Path, home: &Path) -> String {
    let mut browse = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime", runtime.to_str().unwrap()])
        .args(["browse", "test-session"])
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    browse
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"path\":\"\"}\n")
        .unwrap();
    let output = browse.wait_with_output().unwrap();
    let mut lines = output.stdout.split(|&byte| byte == b'\n');
    // First, which user lists: the shells here are all this one's.
    let greeting: serde_json::Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
    assert_eq!(greeting["access"], "own");
    let reply: serde_json::Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
    reply["listing"]["dir"].as_str().unwrap().to_owned()
}

/// The shells are all of one user here: the folder of another user's, which
/// only root may read, is not covered.
#[cfg(target_os = "linux")]
#[test]
fn the_file_browser_starts_where_the_inner_shell_is() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let runtime = home.join("agent");
    fs::create_dir(home.join("outer")).unwrap();
    fs::create_dir(home.join("inner")).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime", runtime.to_str().unwrap(), "serve"])
        .env("HOME", &home)
        .env("SHELL", "/bin/sh")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _agent = Agent(child);
    let mut shell = attach(&runtime);
    frame(
        &mut shell,
        b'i',
        b"cd \"$HOME/outer\"; printf 'OUT%s\\n' ER\n",
    );
    read_until(&mut shell, b"OUTER");
    assert_eq!(
        browse_start(&runtime, &home),
        home.join("outer").to_str().unwrap()
    );
    frame(
        &mut shell,
        b'i',
        b"/bin/sh -i\ncd \"$HOME/inner\"; printf 'INN%s\\n' ER\n",
    );
    read_until(&mut shell, b"INNER");
    assert_eq!(
        browse_start(&runtime, &home),
        home.join("inner").to_str().unwrap()
    );
    frame(&mut shell, b'i', b"exit\nprintf 'BA%s\\n' CK\n");
    read_until(&mut shell, b"BACK");
    assert_eq!(
        browse_start(&runtime, &home),
        home.join("outer").to_str().unwrap()
    );
}

/// `assh agent attach` in a terminal of its own size, with what it prints
/// collected as it comes.
struct Terminal {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    output: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    /// Held so that the terminal stays open.
    _master: Box<dyn portable_pty::MasterPty + Send>,
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Terminal {
    fn attach(runtime: &Path, home: &Path, rows: u16, cols: u16) -> Self {
        use portable_pty::{CommandBuilder, PtySize};
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_assh"));
        command.args([
            "agent",
            "--runtime",
            runtime.to_str().unwrap(),
            "attach",
            "shared",
        ]);
        command.env("HOME", home);
        command.env("SHELL", "/bin/sh");
        command.env("ASSH_LANG", "en");
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let output = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let collected = output.clone();
        thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                collected.lock().unwrap().extend(&buf[..n]);
            }
        });
        let writer = pair.master.take_writer().unwrap();
        Self {
            child,
            writer,
            output,
            _master: pair.master,
        }
    }
    fn resize(&self, rows: u16, cols: u16) {
        self._master
            .resize(portable_pty::PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
    }
    fn wait_for(&self, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if String::from_utf8_lossy(&self.output.lock().unwrap()).contains(needle) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{needle:?} not in {:?}",
                String::from_utf8_lossy(&self.output.lock().unwrap())
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
    /// Asks the shell its size, tagged so that the answer is this one's.
    fn size(&mut self, tag: &str) -> String {
        // The tag is split in the command so that its echo never matches.
        writeln!(self.writer, "echo \"{tag}\"'=:'\"$(stty size)\":").unwrap();
        self.writer.flush().unwrap();
        let needle = format!("{tag}=:");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = String::from_utf8_lossy(&self.output.lock().unwrap()).to_string();
            if let Some(at) = text.rfind(&needle)
                && let Some(end) = text[at + needle.len()..].find(':')
            {
                return text[at + needle.len()..at + needle.len() + end].to_string();
            }
            assert!(Instant::now() < deadline, "no {needle} in {text:?}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn serve(runtime: &Path, home: &Path) -> Agent {
    let child = Command::new(env!("CARGO_BIN_EXE_assh"))
        .args(["agent", "--runtime", runtime.to_str().unwrap(), "serve"])
        .env("HOME", home)
        .env("SHELL", "/bin/sh")
        .env("ASSH_LANG", "en")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let agent = Agent(child);
    connect(runtime);
    agent
}

/// How many terminals the agent at `runtime` has on `name`.
fn clients(runtime: &Path, name: &str) -> u64 {
    query(runtime)
        .as_array()
        .unwrap()
        .iter()
        .find(|shell| shell["name"] == name)
        .map_or(0, |shell| shell["clients"].as_u64().unwrap())
}

/// One shell on two terminals of different sizes takes the fewest rows and
/// the fewest columns of the two, as tmux does: each shows all of it, and
/// typing on either never resizes it. It grows back when one leaves.
#[test]
fn a_shared_shell_takes_the_smallest_size_of_its_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    // Crossed: neither terminal is the smaller in both directions.
    let mut tall = Terminal::attach(&runtime, dir.path(), 40, 100);
    assert_eq!(tall.size("A0"), "40 100");
    let mut wide = Terminal::attach(&runtime, dir.path(), 30, 120);
    wide.wait_for("A0=:");
    assert_eq!(wide.size("B0"), "30 100");
    for round in 1..=3 {
        assert_eq!(tall.size(&format!("A{round}")), "30 100", "round {round}");
        assert_eq!(wide.size(&format!("B{round}")), "30 100", "round {round}");
    }
    drop(wide);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "shared") != 1 {
        assert!(Instant::now() < deadline, "the second terminal never left");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(tall.size("A9"), "40 100");
}

/// The daemon itself keeps each connection's size: keys alone change
/// nothing, and a new size from one counts at once.
#[test]
fn the_daemon_sizes_a_shell_to_the_smallest_of_its_connections() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let open = |rows: u16, cols: u16| {
        let mut socket = connect(&runtime);
        let spec = serde_json::json!({ "name": "sized", "rows": rows, "cols": cols });
        frame(&mut socket, b'a', spec.to_string().as_bytes());
        // A wrong size must fail the wait, not hang it.
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
    };
    let ask = |socket: &mut UnixStream, tag: &str, expected: &str| {
        frame(
            socket,
            b'i',
            format!("echo \"{tag}\"'=:'\"$(stty size)\":\n").as_bytes(),
        );
        read_until(socket, format!("{tag}=:{expected}:").as_bytes());
    };
    let mut tall = open(40, 100);
    ask(&mut tall, "T0", "40 100");
    let mut wide = open(30, 120);
    ask(&mut wide, "W0", "30 100");
    // The size changed: the one already on it is drawn again from scratch,
    // after whatever sequence it was in the middle of is ended.
    const REDRAW: &[u8] = b"\x18\x1b\\\x1b(B\x1b)B\x0f\x1b[2J\x1b[H";
    read_until(&mut tall, REDRAW);
    ask(&mut tall, "T1", "30 100");
    // A size from one, smaller in rows and larger in columns.
    frame(&mut wide, b'r', &[0, 20, 0, 150]);
    read_until(&mut tall, REDRAW);
    ask(&mut tall, "T2", "20 100");
    frame(&mut tall, b'r', &[0, 50, 0, 90]);
    read_until(&mut wide, REDRAW);
    ask(&mut wide, "W1", "20 90");
    // One that attaches at that size later gets the screen as it is.
    let mut late = open(20, 90);
    read_until(&mut late, b"W1=:20 90:");
    ask(&mut late, "L0", "20 90");
    drop(late);
    drop(wide);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "sized") != 1 {
        assert!(
            Instant::now() < deadline,
            "the second connection never left"
        );
        thread::sleep(Duration::from_millis(20));
    }
    ask(&mut tall, "T3", "50 90");
}

/// `assh agent attach` sends a size only when its terminal changed, and
/// then ahead of the keys typed after it: a daemon that started before
/// 0.1.2 resizes on every size it gets.
#[test]
fn attach_sends_a_size_only_when_it_changed_and_before_the_next_keys() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    fs::create_dir(&runtime).unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    // A daemon of our own that records the frames it gets.
    let listener = std::os::unix::net::UnixListener::bind(runtime.join("agent.sock")).unwrap();
    let mut terminal = Terminal::attach(&runtime, dir.path(), 24, 80);
    // Bounded: an attach that fails before connecting fails the test.
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "attach never connected");
                assert!(
                    terminal.child.try_wait().unwrap().is_none(),
                    "attach exited before connecting"
                );
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("{error}"),
        }
    };
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut next = || {
        let mut header = [0; 5];
        socket.read_exact(&mut header).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(header[1..].try_into().unwrap()) as usize];
        socket.read_exact(&mut bytes).unwrap();
        (header[0], bytes)
    };
    assert_eq!(next().0, b'a');
    assert_eq!(next(), (b'r', vec![0, 24, 0, 80]));
    // Keys one after another, with time between them: no size with them.
    for key in [b"a", b"b", b"c"] {
        terminal.writer.write_all(key).unwrap();
        terminal.writer.flush().unwrap();
        assert_eq!(next(), (b'i', key.to_vec()));
        thread::sleep(Duration::from_millis(150));
    }
    // Resized, then a key at once: the new size first, once.
    terminal.resize(30, 100);
    terminal.writer.write_all(b"d").unwrap();
    terminal.writer.flush().unwrap();
    assert_eq!(next(), (b'r', vec![0, 30, 0, 100]));
    assert_eq!(next(), (b'i', b"d".to_vec()));
    thread::sleep(Duration::from_millis(250));
    terminal.writer.write_all(b"e").unwrap();
    terminal.writer.flush().unwrap();
    assert_eq!(next(), (b'i', b"e".to_vec()));
}

/// A paste into a program that prints and reads nothing holds up only the
/// connection pasting: the shell's output, other connections and the
/// agent's list go on, and every byte arrives once the program reads.
#[test]
fn a_paste_into_a_program_that_is_not_reading_blocks_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut socket = connect(&runtime);
    frame(
        &mut socket,
        b'a',
        br#"{"name":"paste","rows":24,"cols":80}"#,
    );
    // Everything it prints is read at once, so that output never waits.
    let mut reader = socket.try_clone().unwrap();
    let printed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = printed.clone();
    thread::spawn(move || {
        let mut buf = [0; 65536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut seen = seen.lock().unwrap();
            seen.extend(&buf[..n]);
            // Only the end matters.
            if seen.len() > 1 << 20 {
                let cut = seen.len() - (1 << 16);
                seen.drain(..cut);
            }
        }
    });
    const LINES: usize = 10_000;
    const LINE: usize = 100;
    let out = dir.path().join("out");
    let go = dir.path().join("go");
    // Prints without end and reads nothing until `go` exists, in raw mode
    // so that the terminal keeps every byte for it.
    let command = format!(
        "stty raw -echo; while [ ! -e {go} ]; do printf '%0200d\\n' 0; done; head -c {total} > {out}; stty sane; echo \"PASTE\"'=:'DONE\n",
        go = go.display(),
        out = out.display(),
        total = LINES * LINE,
    );
    frame(&mut socket, b'i', command.as_bytes());
    // Wait for the loop to run.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !String::from_utf8_lossy(&printed.lock().unwrap()).contains(&"0".repeat(200)) {
        assert!(Instant::now() < deadline, "the loop never started");
        thread::sleep(Duration::from_millis(20));
    }
    let mut writer = socket.try_clone().unwrap();
    let paste = thread::spawn(move || {
        let line = format!("{}\n", "p".repeat(LINE - 1));
        let chunk = line.repeat(LINES / 10);
        for _ in 0..10 {
            frame(&mut writer, b'i', chunk.as_bytes());
        }
    });
    // Long enough for the paste to fill the terminal's input.
    thread::sleep(Duration::from_millis(500));
    let (answered, answer) = std::sync::mpsc::channel();
    let list_runtime = runtime.clone();
    thread::spawn(move || {
        let _ = answered.send(query(&list_runtime));
    });
    let listed = answer
        .recv_timeout(Duration::from_secs(5))
        .expect("the agent stopped answering while a paste waited");
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "paste")
    );
    fs::write(&go, "").unwrap();
    paste.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !String::from_utf8_lossy(&printed.lock().unwrap()).contains("PASTE=:DONE") {
        assert!(
            Instant::now() < deadline,
            "the program never got the whole paste"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let got = fs::read(&out).unwrap();
    assert_eq!(got.len(), LINES * LINE);
    assert!(
        got.chunks(LINE)
            .all(|line| line == format!("{}\n", "p".repeat(LINE - 1)).as_bytes())
    );
}

/// What a connection shows, kept as its terminal would draw it.
struct Shown {
    socket: UnixStream,
    parser: vt100::Parser,
    /// Every byte it got.
    raw: Vec<u8>,
    closed: bool,
}
impl Shown {
    fn open(runtime: &Path, name: &str, rows: u16, cols: u16) -> Self {
        let mut socket = connect(runtime);
        let spec = serde_json::json!({ "name": name, "rows": rows, "cols": cols });
        frame(&mut socket, b'a', spec.to_string().as_bytes());
        socket
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        // Scrollback as a terminal keeps it, for the lines it is given.
        let parser = vt100::Parser::new(rows.try_into().unwrap(), cols.try_into().unwrap(), 10_000);
        Self {
            socket,
            parser,
            raw: vec![],
            closed: false,
        }
    }
    /// Every line it keeps, its scrollback's then its screen's.
    fn lines(&mut self) -> Vec<String> {
        let cols = self.parser.screen().size().1.get();
        let screen = self.parser.screen_mut();
        screen.set_scrollback(usize::MAX);
        let kept = screen.scrollback();
        let mut lines = vec![];
        for offset in (1..=kept).rev() {
            screen.set_scrollback(offset);
            lines.extend(screen.rows(0, cols).next());
        }
        screen.set_scrollback(0);
        lines.extend(screen.rows(0, cols));
        lines
    }
    /// Waits until it shows `text`.
    fn wait_for(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.parser.screen().contents().contains(text) {
            let shown = self.parser.screen().contents();
            assert!(Instant::now() < deadline, "missing {text:?} in {shown}");
            self.read();
        }
    }
    /// Takes what has arrived.
    fn read(&mut self) {
        let mut buf = [0; 65536];
        while !self.closed
            && let Ok(n) = self.socket.read(&mut buf)
        {
            self.closed = n == 0;
            self.parser.process(&buf[..n]);
            self.raw.extend(&buf[..n]);
        }
    }
    /// Its rows within the first `rows` and `cols`.
    fn rows(&self, rows: usize, cols: u16) -> Vec<String> {
        self.parser.screen().rows(0, cols).take(rows).collect()
    }
}

/// A terminal larger than the shell shows the shell's screen as it is, at
/// the top left, also after the shell scrolled it and wrote at places
/// counted from the top: the raw output, meant for the shell's size, would
/// put them elsewhere on it.
#[test]
fn a_terminal_larger_than_its_shell_shows_the_shell_screen() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "mirror", 30, 100);
    let mut large = Shown::open(&runtime, "mirror", 40, 120);
    frame(
        &mut small.socket,
        b'i',
        // Line 45 is longer than the shell is wide, and wraps.
        b"clear; i=0; while [ $i -lt 50 ]; do i=$((i+1)); echo line$i; [ $i = 45 ] && printf '%0150d\\n' 0; done; printf '\\033[1;1HTOP\\033[30;1HBOT\\033[5;20r\\033[?6h'; sleep 5\n",
    );
    let shell = same_screen(&mut small, &mut large, |shell| {
        shell[0].starts_with("TOP") && shell[29].starts_with("BOT")
    });
    assert!(shell.iter().any(|row| row == &"0".repeat(100)), "{shell:?}");
    // Below and beside the shell's screen it shows nothing.
    let shown = large.rows(40, 120);
    assert!(
        shown[30..].iter().all(|row| row.trim().is_empty()),
        "{shown:?}"
    );
    // One that comes later is drawn whole the same way, whatever origin
    // mode and margins the history it replays left.
    let mut late = Shown::open(&runtime, "mirror", 40, 120);
    same_screen(&mut small, &mut late, |shell| shell[0].starts_with("TOP"));
}

/// Waits until `shown` shows, within the shell's 30 rows and 100 columns,
/// what `shell` shows, once that is `ready`; returns it.
fn same_screen(
    shell: &mut Shown,
    shown: &mut Shown,
    ready: impl Fn(&[String]) -> bool,
) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        shell.read();
        shown.read();
        let expected = shell.rows(30, 100);
        let got = shown.rows(30, 100);
        if ready(&expected) && got == expected {
            return expected;
        }
        assert!(
            Instant::now() < deadline,
            "the larger terminal shows\n{}\ninstead of\n{}",
            got.join("\n"),
            expected.join("\n")
        );
    }
}

/// With no terminal the shell's size, a program's questions to the
/// terminal (which terminal it is, its colours) still reach one, and one
/// only, so that one answer comes back; where the cursor is is answered
/// by the agent. The terminal's own modes reach both.
#[test]
fn queries_reach_one_terminal_when_none_is_the_shell_size() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    // Crossed: the shell takes 30 rows and 100 columns, neither's size.
    let mut first = Shown::open(&runtime, "queried", 30, 120);
    // On it first, so that it is the one that answers.
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "queried") != 1 {
        assert!(Instant::now() < deadline, "the first never attached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut second = Shown::open(&runtime, "queried", 40, 100);
    // Both on it before anything is asked: neither gets the output as it
    // comes.
    while clients(&runtime, "queried") != 2 {
        assert!(Instant::now() < deadline, "the second never attached");
        thread::sleep(Duration::from_millis(20));
    }
    frame(
        &mut first.socket,
        b'i',
        br#"printf '\033[>c\033]11;?\033\\\033[?2026$p\033[>1u\033[?1004l\033[>5u\033[<u\033[?1004h\033]52;c;dGVzdA==\007'; stty raw -echo; printf '\033[5;10H\033[6n\033[7;3H\033[6n\033[9;100Hx\033[6n'; r=$(dd bs=1 count=21 2>/dev/null); stty sane; echo; echo QUERIED-"$r" | tr -d '\033'
"#,
    );
    let has = |shown: &Shown, sequence: &[u8]| {
        shown
            .raw
            .windows(sequence.len())
            .any(|window| window == sequence)
    };
    let queries = [&b"\x1b[>c"[..], b"\x1b]11;?\x1b\\", b"\x1b[?2026$p"];
    // The modes as they stand after the read, not each change to them.
    let modes = [
        &b"\x1b[<99u\x1b[>1u\x1b[?1004h"[..],
        // A copy to the clipboard, as from an editor.
        b"\x1b]52;c;dGVzdA==\x1b\\",
    ];
    // The cursor's place is the shell's, whatever the terminal shows, as
    // it was at each question, and on the last column once written.
    let answered = |shown: &Shown| {
        shown
            .parser
            .screen()
            .contents()
            .contains("QUERIED-[5;10R[7;3R[9;100R")
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(answered(&first)
        && answered(&second)
        && queries.iter().chain(&modes).all(|query| has(&first, query))
        && modes.iter().all(|mode| has(&second, mode)))
    {
        let text = String::from_utf8_lossy(&first.raw).into_owned();
        assert!(Instant::now() < deadline, "not all passed on: {text:?}");
        first.read();
        second.read();
    }
    second.read();
    for query in queries {
        let text = String::from_utf8_lossy(query);
        assert!(!has(&second, query), "{text:?} reached both");
    }
    for shown in [&first, &second] {
        assert!(
            !has(shown, b"\x1b[6n"),
            "a terminal was asked for the cursor"
        );
    }
}

/// What the shell prints just before it ends reaches a larger terminal too.
#[test]
fn a_larger_terminal_gets_the_last_output_of_a_shell_that_ends() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "ending", 30, 100);
    let mut large = Shown::open(&runtime, "ending", 40, 120);
    frame(
        &mut small.socket,
        b'i',
        b"printf 'LAST''-WORDS'; kill -9 $$\n",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !large.closed {
        assert!(Instant::now() < deadline, "the shell never ended");
        large.read();
    }
    let shown = large.parser.screen().contents();
    assert!(shown.contains("LAST-WORDS"), "{shown}");
    drop(small);
}

/// A terminal drawn from the screen that shrinks to the shell's size stays
/// drawn so until the shell's size changes: the margins and origin mode a
/// program set before are not in a redraw, and the output as it comes
/// would land elsewhere without them.
#[test]
fn a_terminal_that_shrinks_to_the_shell_size_keeps_showing_its_screen() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "shrunk", 30, 100);
    let mut large = Shown::open(&runtime, "shrunk", 40, 120);
    frame(
        &mut small.socket,
        b'i',
        b"clear; printf '\\033[5;20r\\033[?6hSET'; sleep 1; printf '\\033[1;1HORIGIN'; sleep 5\n",
    );
    same_screen(&mut small, &mut large, |shell| {
        shell.iter().any(|row| row.starts_with("SET"))
    });
    // Its window now has the shell's size.
    frame(&mut large.socket, b'r', &[0, 30, 0, 100]);
    let shell = same_screen(&mut small, &mut large, |shell| {
        shell.iter().any(|row| row.starts_with("ORIGIN"))
    });
    assert!(shell[4].starts_with("ORIGIN"), "{shell:?}");
}

/// A terminal drawn from the screen changes screens with the shell's, so
/// that once it takes the output as it comes again, a program leaving the
/// alternate screen leaves nothing of it behind; what the program sends
/// as it leaves, its screen cleared first, reaches it once.
#[test]
fn a_drawn_terminal_follows_the_alternate_screen() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let small = Shown::open(&runtime, "alternate", 30, 100);
    let mut large = Shown::open(&runtime, "alternate", 40, 120);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "alternate") != 2 {
        assert!(Instant::now() < deadline, "the second never attached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut small = small;
    frame(
        &mut small.socket,
        b'i',
        b"clear; echo BEFORE; printf '\\033[?1049h\\033[HIN''-ALTERNATE'; sleep 2; printf '\\033[2J\\033[?1049l\\033[?1004lBACK''-MAIN'; sleep 5\n",
    );
    let shows = |shown: &Shown, text: &str| shown.parser.screen().contents().contains(text);
    while !shows(&large, "IN-ALTERNATE") {
        assert!(Instant::now() < deadline, "the program never started");
        large.read();
    }
    // What it got before, the modes set as it attached among it, aside.
    let started = large.raw.len();
    // The smaller one leaves: the shell takes the larger's size, and the
    // larger the output as it comes.
    drop(small);
    while !shows(&large, "BACK-MAIN") {
        assert!(Instant::now() < deadline, "the program never left");
        large.read();
    }
    let shown = large.parser.screen().contents();
    assert!(!large.parser.screen().alternate_screen(), "{shown}");
    assert!(
        shown.contains("BEFORE") && !shown.contains("IN-ALTERNATE"),
        "{shown}"
    );
    // The focus reports turned off on the way out reach it once.
    let off = b"\x1b[?1004l";
    let times = large.raw[started..]
        .windows(off.len())
        .filter(|window| window == off)
        .count();
    assert_eq!(times, 1, "{:?}", String::from_utf8_lossy(&large.raw));
}

/// A terminal that attaches gets the lines gone off the screen in its
/// scrollback, oldest first, and the screen as it is, but none of the
/// questions to the terminal or copies to the clipboard a program sent
/// before: its terminal would answer them into the shell again.
#[test]
fn attaching_shows_the_lines_gone_by_and_runs_nothing_again() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "history", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"printf '\\033[c\\033]52;c;dGVzdA==\\007'; i=0; while [ $i -lt 100 ]; do i=$((i+1)); echo L$i; done; echo HISTORY''-DONE\n",
    );
    first.wait_for("HISTORY-DONE");
    let mut late = Shown::open(&runtime, "history", 24, 80);
    late.wait_for("HISTORY-DONE");
    for sequence in [&b"\x1b[c"[..], b"\x1b]52;"] {
        let text = String::from_utf8_lossy(sequence);
        assert!(
            !late.raw.windows(sequence.len()).any(|w| w == sequence),
            "{text:?} again"
        );
    }
    let lines = late.lines();
    let numbered: Vec<_> = lines
        .iter()
        .filter_map(|line| line.strip_prefix('L')?.parse::<u32>().ok())
        .collect();
    assert_eq!(numbered, (1..=100).collect::<Vec<_>>(), "{lines:?}");
    // And it shows what the first shows.
    assert_eq!(late.rows(24, 80), first.rows(24, 80));
}

/// The history keeps the newest lines, the oldest dropped past its limit.
#[test]
fn the_history_keeps_the_newest_lines() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "rolling", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"i=0; while [ $i -lt 6000 ]; do i=$((i+1)); echo L$i; done; echo ROLLING''-DONE\n",
    );
    first.wait_for("ROLLING-DONE");
    let mut late = Shown::open(&runtime, "rolling", 24, 80);
    late.wait_for("ROLLING-DONE");
    let numbered: Vec<u32> = late
        .lines()
        .iter()
        .filter_map(|line| line.strip_prefix('L')?.parse().ok())
        .collect();
    assert_eq!(numbered.last(), Some(&6000));
    assert!(
        numbered.first().is_some_and(|&first| first > 900),
        "{:?}",
        numbered.first()
    );
    assert!(numbered.windows(2).all(|pair| pair[1] == pair[0] + 1));
}

/// Rows a smaller terminal pushes off the shell's screen stay in the
/// history; the modes a program set and the margins it drew in reach a
/// terminal that attaches later.
#[test]
fn attaching_keeps_rows_a_resize_pushed_off_and_the_modes_set() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "kept", 30, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; i=0; while [ $i -lt 25 ]; do i=$((i+1)); echo S$i; done; printf '\\033[>5u\\033[?1004hKEPT''-DONE'; sleep 5\n",
    );
    first.wait_for("KEPT-DONE");
    // A smaller one: the shell shrinks to 10 rows, pushing rows off.
    let mut small = Shown::open(&runtime, "kept", 10, 80);
    small.wait_for("KEPT-DONE");
    let mut late = Shown::open(&runtime, "kept", 10, 80);
    late.wait_for("KEPT-DONE");
    let lines = late.lines();
    for row in ["S1", "S10", "S20"] {
        assert!(lines.iter().any(|line| line == row), "{row} in {lines:?}");
    }
    // The kitty keyboard's flags and focus reports, as the program left them.
    let text = String::from_utf8_lossy(&late.raw).into_owned();
    for modes in [&b"\x1b[?1049l\x1b[<99u\x1b[>5u"[..], b"\x1b[?1004h"] {
        assert!(
            late.raw.windows(modes.len()).any(|w| w == modes),
            "{text:?}"
        );
    }
    drop(first);
}

/// A terminal of the shell's size that attaches takes the output as it
/// comes, with the margins and origin mode a program set, so what it
/// places from the top margin lands where the shell has it.
#[test]
fn a_terminal_that_attaches_gets_the_margins_a_program_set() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "margins", 30, 100);
    frame(
        &mut first.socket,
        b'i',
        b"clear; printf '\\033[5;20r\\033[?6hSET'; sleep 2; printf '\\033[2;1HORIGIN\\033[16;1H\\nSCROLLED'; sleep 5\n",
    );
    first.wait_for("SET");
    let mut late = Shown::open(&runtime, "margins", 30, 100);
    let shell = same_screen(&mut first, &mut late, |shell| {
        shell.iter().any(|row| row.starts_with("SCROLLED"))
    });
    assert!(shell[4].starts_with("ORIGIN"), "{shell:?}");
}

/// A terminal larger than the shell gets the lines that scroll off the
/// shell's screen in its own scrollback, in order, also those scrolled on
/// the main screen between two spells of the alternate one.
#[test]
fn a_larger_terminal_keeps_the_lines_that_scroll_by() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "scrolled", 30, 100);
    let mut large = Shown::open(&runtime, "scrolled", 40, 120);
    frame(
        &mut small.socket,
        b'i',
        b"clear; i=0; while [ $i -lt 100 ]; do i=$((i+1)); echo L$i; done; printf '\\033[?1049hFIRST'; sleep 1; printf '\\033[?1049l'; while [ $i -lt 150 ]; do i=$((i+1)); echo L$i; done; printf '\\033[?1049hSECOND'; sleep 2; printf '\\033[?1049l'; echo LEFT''-ALTERNATE; sleep 5\n",
    );
    large.wait_for("SECOND");
    same_screen(&mut small, &mut large, |shell| {
        shell[0].starts_with("SECOND")
    });
    assert!(large.parser.screen().alternate_screen());
    // Back on the main screen, what it keeps is the lines, in order.
    large.wait_for("LEFT-ALTERNATE");
    assert!(!large.parser.screen().alternate_screen());
    let numbered: Vec<u32> = large
        .lines()
        .iter()
        .filter_map(|line| line.strip_prefix('L')?.parse().ok())
        .collect();
    assert_eq!(numbered, (1..=150).collect::<Vec<_>>());
}

/// A terminal that stops reading for a while, as over a slow link, while
/// the shell prints more than its queue holds, is not disconnected: once
/// it reads again it is drawn whole and shows what the others show.
#[test]
fn a_terminal_that_falls_behind_catches_up() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut fast = Shown::open(&runtime, "behind", 24, 80);
    let mut slow = Shown::open(&runtime, "behind", 24, 80);
    frame(
        &mut fast.socket,
        b'i',
        b"head -c 8000000 /dev/zero | tr '\\0' x; echo; echo CAUGHT''-UP; sleep 10\n",
    );
    fast.wait_for("CAUGHT-UP");
    // Well within the time its writer waits for it.
    slow.wait_for("CAUGHT-UP");
    assert!(!slow.closed);
    same_screen(&mut fast, &mut slow, |shell| {
        shell.iter().any(|row| row.starts_with("CAUGHT-UP"))
    });
}

/// A program that updates its screen in one go (synchronized output) is
/// drawn on a larger terminal only when it is done, and after a quarter of
/// a second at most if it never says so.
#[test]
fn a_drawn_terminal_waits_for_an_update_in_one_go() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "synchronized", 24, 80);
    let mut large = Shown::open(&runtime, "synchronized", 30, 100);
    frame(
        &mut small.socket,
        b'i',
        b"clear; printf '\\033[?2026hFIRST'; sleep 0.15; printf ' SECOND\\033[?2026l'; sleep 1; printf '\\033[?2026hNEVER''-ENDED'; sleep 5\n",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let contents = |shown: &Shown| shown.parser.screen().contents();
    while !contents(&large).contains("SECOND") {
        let shown = contents(&large);
        assert!(!shown.contains("FIRST"), "half an update: {shown}");
        assert!(Instant::now() < deadline);
        large.read();
    }
    large.wait_for("NEVER-ENDED");
}

/// A terminal of the shell's size that attaches while the shell's output
/// so far ends inside a sequence or a character is drawn from the screen,
/// so that the rest of it is not shown as text.
#[test]
fn attaching_in_the_middle_of_a_sequence_shows_no_part_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "split", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; printf 'HALF\\033[3'; sleep 1; printf '1mRED\\033[0m \\303'; sleep 1; printf '\\251 SPLIT''-DONE'; sleep 5\n",
    );
    first.wait_for("HALF");
    let mut sequence = Shown::open(&runtime, "split", 24, 80);
    sequence.wait_for("HALF");
    first.wait_for("RED");
    let mut character = Shown::open(&runtime, "split", 24, 80);
    character.wait_for("RED");
    for late in [&mut sequence, &mut character] {
        let shell = same_screen(&mut first, late, |shell| {
            shell.iter().any(|row| row.contains("SPLIT-DONE"))
        });
        assert!(
            shell
                .iter()
                .any(|row| row.starts_with("HALFRED \u{e9} SPLIT-DONE")),
            "{shell:?}"
        );
    }
}

/// A terminal that attaches while lines wait to reach the larger ones gets
/// each line once.
#[test]
fn attaching_while_lines_wait_to_be_drawn_gets_each_once() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "once", 24, 80);
    let _large = Shown::open(&runtime, "once", 30, 100);
    frame(
        &mut small.socket,
        b'i',
        b"clear; printf '\\033[?2026h'; i=0; while [ $i -lt 60 ]; do i=$((i+1)); echo L$i; done; sleep 1; printf '\\033[?2026l'; echo ONCE''-DONE; sleep 5\n",
    );
    small.wait_for("L60");
    let mut late = Shown::open(&runtime, "once", 30, 100);
    late.wait_for("ONCE-DONE");
    let numbered: Vec<u32> = late
        .lines()
        .iter()
        .filter_map(|line| line.strip_prefix('L')?.parse().ok())
        .collect();
    assert_eq!(numbered, (1..=60).collect::<Vec<_>>());
}

/// A terminal that attaches between a program saving the cursor and
/// restoring it gets the saved cursor too, so what the program writes
/// after restoring it lands where the shell has it.
#[test]
fn attaching_keeps_the_cursor_a_program_saved() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "saved", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; printf '\\033[5;10H\\0337\\033[1;1HSAVED'; sleep 1; printf '\\0338RESTORED'; sleep 5\n",
    );
    first.wait_for("SAVED");
    let mut late = Shown::open(&runtime, "saved", 24, 80);
    let shell = same_screen(&mut first, &mut late, |shell| {
        shell.iter().any(|row| row.contains("RESTORED"))
    });
    assert!(shell[4].starts_with("         RESTORED"), "{shell:?}");
}

/// A sequence with an intermediate byte, as `ESC ( B`, split at it is
/// not ended by it either.
#[test]
fn attaching_after_an_intermediate_byte_shows_no_part_of_the_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "intermediate", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; printf 'BEFORE\\033('; sleep 1; printf 'B AFTER'; sleep 5\n",
    );
    first.wait_for("BEFORE");
    let mut late = Shown::open(&runtime, "intermediate", 24, 80);
    let shell = same_screen(&mut first, &mut late, |shell| {
        shell.iter().any(|row| row.contains("AFTER"))
    });
    assert!(shell[0].starts_with("BEFORE AFTER"), "{shell:?}");
}

/// A smaller terminal that attaches keeps the rows its own size pushes off
/// the shell's screen, in its scrollback.
#[test]
fn a_smaller_terminal_that_attaches_keeps_the_rows_it_pushes_off() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "pushed", 30, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; i=0; while [ $i -lt 25 ]; do i=$((i+1)); echo P$i; done; printf PUSHED''-DONE; sleep 5\n",
    );
    first.wait_for("PUSHED-DONE");
    let mut small = Shown::open(&runtime, "pushed", 10, 80);
    small.wait_for("PUSHED-DONE");
    let numbered: Vec<u32> = small
        .lines()
        .iter()
        .filter_map(|line| line.strip_prefix('P')?.parse().ok())
        .collect();
    assert_eq!(numbered, (1..=25).collect::<Vec<_>>());
}

/// A terminal that attaches with the cursor waiting to wrap at the end of
/// a full line wraps what comes next as the shell does.
#[test]
fn attaching_at_the_end_of_a_full_line_wraps_what_comes_next() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "wrap", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; printf '%080d' 0; sleep 1; printf WRAPPED; sleep 5\n",
    );
    first.wait_for("0000000000");
    let mut late = Shown::open(&runtime, "wrap", 24, 80);
    let shell = same_screen(&mut first, &mut late, |shell| {
        shell.iter().any(|row| row.contains("WRAPPED"))
    });
    assert_eq!(shell[0], "0".repeat(80), "{shell:?}");
    assert!(shell[1].starts_with("WRAPPED"), "{shell:?}");
}

/// The kitty keyboard's flags are kept for each screen apart, as the
/// protocol has them: a terminal that attaches while a program runs on
/// the alternate screen gets the shell's flags on the main screen and the
/// program's on the alternate one.
#[test]
fn attaching_sets_the_keyboard_flags_of_each_screen() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "keyboard", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"printf '\\033[>1u\\033[?1049h\\033[>3u\\033[>7u\\033[<uFLAGS''-SET'; sleep 5\n",
    );
    first.wait_for("FLAGS-SET");
    let mut late = Shown::open(&runtime, "keyboard", 24, 80);
    late.wait_for("FLAGS-SET");
    let text = String::from_utf8_lossy(&late.raw).into_owned();
    let main = text.find("\x1b[?1049l\x1b[<99u\x1b[>1u\x1b[").expect(&text);
    let alternate = text.find("\x1b[?1049h\x1b[<99u\x1b[>3u\x1b[").expect(&text);
    assert!(main < alternate, "{text:?}");
}

/// A line longer than the shell's width that scrolled off is given back
/// as one line, so a wider terminal that attaches shows it in rows of its
/// own width instead of the shell's.
#[test]
fn a_long_line_in_the_history_comes_back_whole() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "long", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"clear; head -c 200 /dev/zero | tr '\\0' A; echo; i=0; while [ $i -lt 40 ]; do i=$((i+1)); echo N$i; done; echo LONG''-DONE\n",
    );
    first.wait_for("LONG-DONE");
    let mut late = Shown::open(&runtime, "long", 30, 120);
    late.wait_for("LONG-DONE");
    let lines = late.lines();
    let long: Vec<&String> = lines.iter().filter(|line| line.starts_with('A')).collect();
    assert_eq!(long, [&"A".repeat(120), &"A".repeat(80)], "{lines:?}");
}

/// A terminal that fell behind is not sent the output it missed: what it
/// had queued is dropped, and it is drawn whole once it reads again, with
/// every line that scrolled meanwhile in its scrollback, none missing.
#[test]
fn a_terminal_that_falls_behind_skips_what_it_missed_but_no_line() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    // First on it, the slow one takes the output as it comes: the other,
    // of the same size, is drawn.
    let mut slow = Shown::open(&runtime, "skipped", 24, 80);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "skipped") != 1 {
        assert!(Instant::now() < deadline, "the slow one never attached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut fast = Shown::open(&runtime, "skipped", 24, 80);
    while clients(&runtime, "skipped") != 2 {
        assert!(Instant::now() < deadline, "the fast one never attached");
        thread::sleep(Duration::from_millis(20));
    }
    frame(
        &mut fast.socket,
        b'i',
        b"clear; head -c 6000000 /dev/zero | tr '\\0' x | fold -w 4000; awk 'BEGIN { for (i = 1; i <= 3000; i++) print \"L\" i }'; echo SKIPPED''-DONE; sleep 10\n",
    );
    fast.wait_for("SKIPPED-DONE");
    slow.wait_for("SKIPPED-DONE");
    assert!(!slow.closed);
    // The screen and the history, which keeps the last 2000 rows, some
    // 90 KB here; the queue it had held, 256 frames of the output as it
    // came, came on top of them before.
    assert!(slow.raw.len() < 350_000, "{} bytes", slow.raw.len());
    let numbered: Vec<u32> = slow
        .lines()
        .iter()
        .filter_map(|line| line.strip_prefix('L')?.parse().ok())
        .collect();
    assert_eq!(numbered.last(), Some(&3000));
    assert!(
        numbered.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "{numbered:?}"
    );
}

/// A program that pops its keyboard flags and leaves the alternate screen
/// in one go leaves a larger terminal with the shell's flags, not with
/// the pop applied to the main screen after it was drawn.
#[test]
fn a_drawn_terminal_gets_the_keyboard_flags_of_the_screen_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "popped", 24, 80);
    let mut large = Shown::open(&runtime, "popped", 30, 100);
    frame(
        &mut small.socket,
        b'i',
        b"printf '\\033[>1u\\033[?1049h\\033[>3uIN''-PROGRAM'; sleep 1; printf '\\033[<u\\033[?1049lLEFT''-PROGRAM'; sleep 5\n",
    );
    large.wait_for("IN-PROGRAM");
    let started = large.raw.len();
    large.wait_for("LEFT-PROGRAM");
    let after = &large.raw[started..];
    let text = String::from_utf8_lossy(after).into_owned();
    let set = text.rfind("\x1b[<99u").expect(&text);
    assert!(text[set..].starts_with("\x1b[<99u\x1b[>1u"), "{text:?}");
    assert!(!text.contains("\x1b[<u"), "{text:?}");
}

/// Of two terminals of the shell's size, one takes the output as it comes
/// and answers what a program asks the terminal; the other is drawn, so
/// the program never gets two answers.
#[test]
fn queries_reach_one_of_two_terminals_of_the_shell_size() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "twins", 24, 80);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "twins") != 1 {
        assert!(Instant::now() < deadline, "the first never attached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut second = Shown::open(&runtime, "twins", 24, 80);
    while clients(&runtime, "twins") != 2 {
        assert!(Instant::now() < deadline, "the second never attached");
        thread::sleep(Duration::from_millis(20));
    }
    frame(
        &mut second.socket,
        b'i',
        b"printf '\\033[>cASKED''-DONE'; sleep 5\n",
    );
    first.wait_for("ASKED-DONE");
    second.wait_for("ASKED-DONE");
    let asked = |shown: &Shown| shown.raw.windows(4).any(|window| window == b"\x1b[>c");
    assert!(asked(&first), "{:?}", String::from_utf8_lossy(&first.raw));
    assert!(
        !asked(&second),
        "{:?}",
        String::from_utf8_lossy(&second.raw)
    );
}

/// `clear` clears the scrollback too: a terminal attaching later gets none
/// of the lines from before, and one drawn from the screen clears its own.
#[test]
fn clearing_the_scrollback_clears_the_history() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "cleared", 10, 80);
    let deadline = Instant::now() + Duration::from_secs(10);
    while clients(&runtime, "cleared") != 1 {
        assert!(Instant::now() < deadline, "the first never attached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut large = Shown::open(&runtime, "cleared", 20, 100);
    while clients(&runtime, "cleared") != 2 {
        assert!(Instant::now() < deadline, "the second never attached");
        thread::sleep(Duration::from_millis(20));
    }
    frame(
        &mut small.socket,
        b'i',
        // The clear and the screens after it in one write: only what came
        // before it goes.
        b"i=0; while [ $i -lt 40 ]; do echo OLD$i; i=$((i+1)); done; s=$(i=0; while [ $i -lt 40 ]; do echo NEW$i; i=$((i+1)); done); printf '\\033[H\\033[2J\\033[3J%s\\n' \"$s\"; echo CLEARED''-DONE; sleep 5\n",
    );
    small.wait_for("CLEARED-DONE");
    large.wait_for("CLEARED-DONE");
    let find = |raw: &[u8], text: &[u8]| raw.windows(text.len()).rposition(|window| window == text);
    let text = String::from_utf8_lossy(&large.raw).into_owned();
    let cleared = find(&large.raw, b"\x1b[3J").expect(&text);
    assert!(find(&large.raw[cleared..], b"NEW5").is_some(), "{text:?}");
    let mut late = Shown::open(&runtime, "cleared", 10, 80);
    late.wait_for("CLEARED-DONE");
    let text = String::from_utf8_lossy(&late.raw).into_owned();
    assert!(find(&late.raw, b"OLD3").is_none(), "{text:?}");
    assert!(find(&late.raw, b"NEW5").is_some(), "{text:?}");
}

/// A terminal attaching gets autowrap as a program left it.
#[test]
fn attaching_sets_autowrap_as_a_program_left_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut first = Shown::open(&runtime, "unwrapped", 24, 80);
    frame(
        &mut first.socket,
        b'i',
        b"printf '\\033[?7lNO''-WRAP'; sleep 5\n",
    );
    first.wait_for("NO-WRAP");
    let mut late = Shown::open(&runtime, "unwrapped", 24, 80);
    late.wait_for("NO-WRAP");
    let text = String::from_utf8_lossy(&late.raw).into_owned();
    let set = text.rfind("\x1b[?7").expect(&text);
    assert!(text[set..].starts_with("\x1b[?7l"), "{text:?}");
}

/// A program that switches screens and pushes keyboard flags inside an
/// update made in one go has the flags reach a larger terminal once it is
/// on that screen, not before: they would apply to the other one.
#[test]
fn keyboard_flags_wait_for_the_screen_an_update_in_one_go_holds_back() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent");
    let _agent = serve(&runtime, dir.path());
    let mut small = Shown::open(&runtime, "held", 24, 80);
    let mut large = Shown::open(&runtime, "held", 30, 100);
    frame(
        &mut small.socket,
        b'i',
        b"printf '\\033[?2026h\\033[?1049h\\033[>3uIN''-PROGRAM'; sleep 1; printf '\\033[?2026l'; sleep 5\n",
    );
    large.wait_for("IN-PROGRAM");
    let text = String::from_utf8_lossy(&large.raw).into_owned();
    let switched = text.find("\x1b[?1049h").expect(&text);
    let pushed = text.find("\x1b[>3u").expect(&text);
    assert!(switched < pushed, "{text:?}");
}
