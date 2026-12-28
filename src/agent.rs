//! Per-user, detached PTY owner. SSH bridges attach to its private Unix socket.
use crate::i18n;
use crate::remote::ssh::safe_text;
use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};

const LIMIT: usize = 1024 * 1024;
const HISTORY_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
pub struct Attach {
    pub name: String,
    pub rows: u16,
    pub cols: u16,
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What `agent list` and `agent kill` print on stderr, with exit code 1, when
/// no daemon is running. Clients match this exact text to tell a stopped
/// daemon from a failure, so it is part of the protocol with installed
/// agents: never translate or reword it.
pub const UNAVAILABLE: &str = "Agente indisponível";

pub fn runtime(path: Option<PathBuf>) -> Result<PathBuf> {
    let path = path.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("assh-{}", crate::platform::effective_uid()))
    });
    match fs::create_dir(&path) {
        Ok(()) => fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_dir()
        || metadata.uid() != crate::platform::effective_uid()
        || metadata.mode() & 0o077 != 0
    {
        // Control characters are dropped so that a path cannot put a line of
        // its own choosing, such as `UNAVAILABLE`, on stderr.
        bail!((i18n::t().msg.runtime_not_private)(&safe_text(
            &path.display().to_string()
        )));
    }
    Ok(path)
}

pub fn write_frame(writer: &mut impl Write, tag: u8, data: &[u8]) -> Result<()> {
    if data.len() > LIMIT {
        bail!(i18n::t().msg.frame_too_large);
    }
    writer.write_all(&[tag])?;
    writer.write_all(&(data.len() as u32).to_be_bytes())?;
    writer.write_all(data)?;
    writer.flush()?;
    Ok(())
}
pub fn read_frame(reader: &mut impl Read) -> Result<(u8, Vec<u8>)> {
    let mut header = [0; 5];
    reader.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header[1..].try_into()?) as usize;
    if len > LIMIT {
        bail!(i18n::t().msg.frame_too_large);
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes)?;
    Ok((header[0], bytes))
}

struct RemoteSession {
    master: Box<dyn MasterPty + Send>,
    input: Box<dyn Write + Send>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    pid: Option<u32>,
    parser: vt100::Parser,
    history: Vec<u8>,
    truncated: bool,
    clients: Vec<(u64, SyncSender<Vec<u8>>)>,
    ended: bool,
    /// The PTY's size now, as rows and columns: that of whoever typed or
    /// resized last.
    size: (u16, u16),
}
impl RemoteSession {
    fn resize(&mut self, (rows, cols): (u16, u16)) -> Result<()> {
        self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        self.parser
            .screen_mut()
            .set_size(rows.try_into()?, cols.try_into()?);
        self.size = (rows, cols);
        Ok(())
    }
}
impl Drop for RemoteSession {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
type Sessions = Arc<Mutex<HashMap<String, Arc<Mutex<RemoteSession>>>>>;

fn spawn(spec: &Attach) -> Result<Arc<Mutex<RemoteSession>>> {
    if !valid_name(&spec.name) {
        bail!(i18n::t().msg.session_name_invalid);
    }
    let rows = spec.rows.clamp(1, 500);
    let cols = spec.cols.clamp(1, 1000);
    let pair = portable_pty::native_pty_system().openpty(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let mut command = CommandBuilder::new(shell);
    command.arg("-l");
    command.env(
        "TERM",
        std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into()),
    );
    command.env("ASSH_SESSION", &spec.name);
    let mut reader = pair.master.try_clone_reader()?;
    let input = pair.master.take_writer()?;
    let child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let session = Arc::new(Mutex::new(RemoteSession {
        master: pair.master,
        input,
        pid: child.process_id(),
        child: Some(child),
        parser: crate::terminal::parser::new_parser(rows, cols),
        history: vec![],
        truncated: false,
        clients: vec![],
        ended: false,
        size: (rows, cols),
    }));
    let output = session.clone();
    thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let Ok(mut state) = output.lock() else { return };
            state.parser.process(&buf[..n]);
            if !state.truncated {
                if state.history.len() + n <= HISTORY_LIMIT {
                    state.history.extend_from_slice(&buf[..n]);
                } else {
                    state.history.clear();
                    state.truncated = true;
                }
            }
            // A stalled client is disconnected instead of blocking every PTY or losing bytes.
            state
                .clients
                .retain(|(_, client)| client.try_send(buf[..n].to_vec()).is_ok());
        }
        let child = if let Ok(mut state) = output.lock() {
            state.ended = true;
            state.clients.clear();
            state.child.take()
        } else {
            None
        };
        if let Some(mut child) = child {
            let _ = child.wait();
        }
    });
    Ok(session)
}

fn handle(mut socket: UnixStream, sessions: Sessions) -> Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    let (tag, bytes) = read_frame(&mut socket)?;
    if tag == b'l' {
        let states = sessions.lock().unwrap();
        let list: Vec<_>=states.iter().map(|(name,s)| {let s=s.lock().unwrap(); serde_json::json!({"name":name,"pid":s.pid,"ended":s.ended,"clients":s.clients.len(),"connections":s.clients.iter().map(|(id,_)|*id).collect::<Vec<_>>()})}).collect();
        socket.write_all(&serde_json::to_vec(&list)?)?;
        return Ok(());
    }
    if tag == b'k' {
        let name = String::from_utf8(bytes)?;
        let session = sessions.lock().unwrap().remove(&name);
        if let Some(session) = session {
            let child = {
                let mut s = session.lock().unwrap();
                s.ended = true;
                s.clients.clear();
                s.child.take()
            };
            if let Some(mut child) = child {
                child.kill()?;
                let _ = child.wait();
            }
        }
        return Ok(());
    }
    if tag != b'a' {
        bail!(i18n::t().msg.protocol_invalid);
    }
    let spec: Attach = serde_json::from_slice(&bytes)?;
    if !valid_name(&spec.name) {
        bail!(i18n::t().msg.name_invalid);
    }
    let session = {
        let mut sessions = sessions.lock().unwrap();
        if !sessions.contains_key(&spec.name) {
            sessions.insert(spec.name.clone(), spawn(&spec)?);
        }
        sessions[&spec.name].clone()
    };
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(256);
    // This terminal's size. A shell on several terminals takes the size of
    // the one typing into it, applied with the keys in one step.
    let mut own = (spec.rows.clamp(1, 500), spec.cols.clamp(1, 1000));
    {
        let mut state = session.lock().unwrap();
        if state.ended {
            return Ok(());
        }
        state.resize(own)?;
        let mut snapshot = b"\x1b[2J\x1b[H".to_vec();
        if state.truncated {
            snapshot.extend(state.parser.screen().state_formatted().as_bytes());
        } else {
            snapshot.extend(&state.history);
        }
        tx.send(snapshot)?;
        state.clients.push((id, tx));
    }
    struct Subscription {
        session: Arc<Mutex<RemoteSession>>,
        id: u64,
    }
    impl Drop for Subscription {
        fn drop(&mut self) {
            if let Ok(mut session) = self.session.lock() {
                session.clients.retain(|(id, _)| *id != self.id);
            }
        }
    }
    let _subscription = Subscription {
        session: session.clone(),
        id,
    };
    socket.set_read_timeout(None)?;
    let mut writer = socket.try_clone()?;
    writer.set_write_timeout(Some(Duration::from_secs(10)))?;
    thread::spawn(move || {
        for bytes in rx {
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = writer.shutdown(std::net::Shutdown::Both);
    });
    while let Ok((tag, bytes)) = read_frame(&mut socket) {
        let mut state = session.lock().unwrap();
        match tag {
            b'i' => {
                if state.size != own {
                    state.resize(own)?;
                }
                state.input.write_all(&bytes)?;
                state.input.flush()?;
            }
            b'r' if bytes.len() == 4 => {
                let rows = u16::from_be_bytes(bytes[..2].try_into()?).clamp(1, 500);
                let cols = u16::from_be_bytes(bytes[2..].try_into()?).clamp(1, 1000);
                own = (rows, cols);
                state.resize(own)?;
            }
            _ => bail!(i18n::t().msg.input_frame_invalid),
        }
    }
    Ok(())
}

pub fn serve(dir: &Path) -> Result<()> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(dir.join("agent.lock"))?;
    lock.try_lock().context(i18n::t().msg.agent_running)?;
    fs::write(dir.join("agent.pid"), std::process::id().to_string())?;
    let path = dir.join("agent.sock");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let sessions: Sessions = Arc::new(Mutex::new(HashMap::new()));
    for socket in listener.incoming() {
        let sessions = sessions.clone();
        if let Ok(socket) = socket {
            thread::spawn(move || {
                if let Err(e) = handle(socket, sessions) {
                    eprintln!("agent: {e:#}");
                }
            });
        }
    }
    Ok(())
}

fn connect(dir: &Path) -> Result<UnixStream> {
    if let Ok(socket) = UnixStream::connect(dir.join("agent.sock")) {
        return Ok(socket);
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join("agent.log"))?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["agent", "--runtime"])
        .arg(dir)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    // setsid detaches from the SSH controlling terminal without root or a service manager.
    // SAFETY: the closure runs between fork and exec and only calls setsid,
    // which is async-signal-safe, without allocating.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    for _ in 0..100 {
        if let Ok(socket) = UnixStream::connect(dir.join("agent.sock")) {
            return Ok(socket);
        }
        thread::sleep(Duration::from_millis(30));
    }
    bail!((i18n::t().msg.agent_not_started)(&safe_text(
        &dir.join("agent.log").display().to_string()
    )))
}

pub fn query(dir: &Path, tag: u8, name: &str) -> Result<()> {
    let mut socket = UnixStream::connect(dir.join("agent.sock")).context(UNAVAILABLE)?;
    write_frame(&mut socket, tag, name.as_bytes())?;
    std::io::copy(&mut socket, &mut std::io::stdout())?;
    Ok(())
}

/// The process id of the shell of session `name`, while it lives, as the
/// running daemon lists it. With no daemon, or none that answers, there is
/// none.
pub fn shell_pid(dir: &Path, name: &str) -> Option<u32> {
    let mut socket = UnixStream::connect(dir.join("agent.sock")).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write_frame(&mut socket, b'l', b"").ok()?;
    let mut reply = Vec::new();
    socket.take(LIMIT as u64).read_to_end(&mut reply).ok()?;
    shell_in_list(&reply, name)
}

/// The pid of the live session `name` in the daemon's `l` reply. One that
/// ended may have left a pid another process now has.
fn shell_in_list(reply: &[u8], name: &str) -> Option<u32> {
    #[derive(Deserialize)]
    struct Listed {
        name: String,
        pid: Option<u32>,
        #[serde(default)]
        ended: bool,
    }
    serde_json::from_slice::<Vec<Listed>>(reply)
        .ok()?
        .into_iter()
        .find(|listed| listed.name == name && !listed.ended)?
        .pid
}

/// An `r` frame's body: rows, then columns, from crossterm's (columns,
/// rows).
fn size_frame((cols, rows): (u16, u16)) -> Vec<u8> {
    let mut data = rows.to_be_bytes().to_vec();
    data.extend(cols.to_be_bytes());
    data
}

pub fn attach(dir: &Path, name: String) -> Result<()> {
    let mut socket = connect(dir)?;
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    write_frame(
        &mut socket,
        b'a',
        &serde_json::to_vec(&Attach { name, rows, cols })?,
    )?;
    // Also apply the initial dimensions when attaching to an older running daemon.
    write_frame(&mut socket, b'r', &size_frame((cols, rows)))?;
    crossterm::terminal::enable_raw_mode()?;
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
    let _guard = Guard;
    // The socket and the size last sent on it. A size is read and sent
    // under one lock, so an older reading never follows a newer one.
    let link = Arc::new(Mutex::new((socket.try_clone()?, (cols, rows))));
    let resize = link.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(100));
            let mut link = resize.lock().unwrap();
            let Ok(now) = crossterm::terminal::size() else {
                continue;
            };
            if now != link.1 {
                link.1 = now;
                if write_frame(&mut link.0, b'r', &size_frame(now)).is_err() {
                    break;
                }
            }
        }
    });
    let input = link;
    thread::spawn(move || {
        let mut buf = [0; 8192];
        let mut stdin = std::io::stdin().lock();
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
            // The size goes with the keys: a shell on several terminals
            // takes the size of the one typing, also for a daemon that
            // started before it learnt to keep each terminal's size.
            let mut link = input.lock().unwrap();
            let now = crossterm::terminal::size().unwrap_or(link.1);
            link.1 = now;
            if write_frame(&mut link.0, b'r', &size_frame(now)).is_err()
                || write_frame(&mut link.0, b'i', &buf[..n]).is_err()
            {
                break;
            }
        }
        let _ = input.lock().unwrap().0.shutdown(std::net::Shutdown::Both);
    });
    let mut stdout = std::io::stdout().lock();
    let mut buf = [0; 8192];
    loop {
        let n = socket.read(&mut buf)?;
        if n == 0 {
            break;
        }
        stdout.write_all(&buf[..n])?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_frames_are_rejected_before_allocation() {
        let mut frame = vec![b'i'];
        frame.extend(((LIMIT + 1) as u32).to_be_bytes());
        assert!(read_frame(&mut &frame[..]).is_err());
    }
    #[test]
    fn private_runtime_and_valid_names() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("agent");
        runtime(Some(path.clone())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(runtime(Some(path)).is_err());
        assert!(!valid_name("../../oops"));
    }
    #[test]
    fn only_a_live_session_gives_its_shell() {
        let reply = br#"[{"name":"old","pid":7,"ended":true,"clients":0},{"name":"work","pid":42,"ended":false,"clients":1}]"#;
        assert_eq!(shell_in_list(reply, "work"), Some(42));
        assert_eq!(shell_in_list(reply, "old"), None);
        assert_eq!(shell_in_list(reply, "other"), None);
        assert_eq!(shell_in_list(b"not json", "work"), None);
    }
}
