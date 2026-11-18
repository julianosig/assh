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
