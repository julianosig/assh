use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::Path,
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
        let n = socket.read(&mut buf).unwrap();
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
    read_until(&mut second, b"\r\nREADY_NATIVE\r\n");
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
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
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

/// One shell on two terminals of different sizes takes the size of the one
/// typing into it: its lines are never broken at the other one's width.
#[test]
fn a_shared_shell_takes_the_size_of_the_terminal_typing_into_it() {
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
    connect(&runtime);
    let mut small = Terminal::attach(&runtime, dir.path(), 24, 80);
    assert_eq!(small.size("A0"), "24 80");
    let mut large = Terminal::attach(&runtime, dir.path(), 40, 120);
    large.wait_for("A0=:");
    assert_eq!(large.size("B0"), "40 120");
    // Turns of any speed: each answer is its own terminal's size.
    for round in 1..=3 {
        assert_eq!(small.size(&format!("A{round}")), "24 80", "round {round}");
        assert_eq!(large.size(&format!("B{round}")), "40 120", "round {round}");
    }
}

/// The daemon itself gives the shell the size of the connection typing,
/// with its keys and in one step, even when that connection sends no size
/// with them.
#[test]
fn the_daemon_applies_the_typing_connections_size_with_its_keys() {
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
    let mut small = open(24, 80);
    frame(&mut small, b'i', b"echo \"S0\"'=:'\"$(stty size)\":\n");
    read_until(&mut small, b"S0=:24 80:");
    let mut large = open(40, 120);
    frame(&mut large, b'i', b"echo \"L0\"'=:'\"$(stty size)\":\n");
    read_until(&mut large, b"L0=:40 120:");
    // Keys alone, no size frame: still this connection's size.
    frame(&mut small, b'i', b"echo \"S1\"'=:'\"$(stty size)\":\n");
    read_until(&mut small, b"S1=:24 80:");
    // A size frame changes the connection's own size for its next keys.
    frame(&mut large, b'r', &[0, 30, 0, 100]);
    frame(&mut large, b'i', b"echo \"L1\"'=:'\"$(stty size)\":\n");
    read_until(&mut large, b"L1=:30 100:");
}
