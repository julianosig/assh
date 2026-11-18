use crate::config::valid_host;
use crate::i18n::{self, Lang};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SavedTunnel {
    pub host: String,
    pub remote_port: u16,
    pub local_port: Option<u16>,
    pub enabled: bool,
}
impl SavedTunnel {
    pub fn validate(&self) -> Result<()> {
        if !valid_host(&self.host)
            || self.remote_port == 0
            || self.local_port.is_some_and(|p| {
                p != self.remote_port && Some(p) != self.remote_port.checked_add(1)
            })
        {
            bail!(i18n::t().msg.mirror_invalid);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedSession {
    pub host: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl SavedSession {
    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.host)
    }
    pub fn set_title(&mut self, title: &str) -> Result<()> {
        if title.chars().any(char::is_control) {
            bail!(i18n::t().msg.name_control_chars);
        }
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 80 || title.chars().any(char::is_control) {
            bail!(i18n::t().msg.name_length);
        }
        self.title = Some(title.to_string());
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        if !valid_host(&self.host)
            || self.name.is_empty()
            || !self
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            bail!(i18n::t().msg.saved_session_invalid);
        }
        if let Some(title) = &self.title {
            let mut check = self.clone();
            check.set_title(title)?;
        }
        Ok(())
    }
}

pub struct Store {
    pub path: PathBuf,
    dir: PathBuf,
    _lock: File,
}
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("instance.lock"))?;
        lock.try_lock().context(i18n::t().msg.state_dir_in_use)?;
        Ok(Self {
            path: dir.join("sessions.json"),
            dir: dir.to_path_buf(),
            _lock: lock,
        })
    }
    /// The state directory this store holds the lock of.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn load(&self) -> Result<Vec<SavedSession>> {
        if !self.path.exists() {
            return Ok(vec![]);
        }
        let sessions: Vec<SavedSession> = serde_json::from_slice(&fs::read(&self.path)?)
            .context(i18n::t().msg.history_invalid)?;
        for session in &sessions {
            session.validate()?;
        }
        Ok(sessions)
    }
    pub fn save(&self, sessions: &[SavedSession]) -> Result<()> {
        write_json(&self.path, sessions)
    }
    pub fn load_tunnels(&self) -> Result<Vec<SavedTunnel>> {
        let path = self.path.with_file_name("tunnels.json");
        if !path.exists() {
            return Ok(vec![]);
        }
        let tunnels: Vec<SavedTunnel> = serde_json::from_slice(&fs::read(path)?)
            .context(i18n::t().msg.tunnel_history_invalid)?;
        let mut keys = std::collections::HashSet::new();
        for tunnel in &tunnels {
            tunnel.validate()?;
            if !keys.insert((&tunnel.host, tunnel.remote_port)) {
                bail!(i18n::t().msg.tunnel_duplicate);
            }
        }
        Ok(tunnels)
    }
    pub fn save_tunnels(&self, tunnels: &[SavedTunnel]) -> Result<()> {
        for tunnel in tunnels {
            tunnel.validate()?;
        }
        write_json(&self.path.with_file_name("tunnels.json"), tunnels)
    }
}
/// Preferences chosen in the interface, kept beside the session history.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
}

/// Saves the language chosen in the dashboard. Call it while the [`Store`]
/// of `dir` is open, and off the async runtime: it syncs the file to disk.
pub fn save_language(dir: &Path, lang: Lang) -> Result<()> {
    write_json(
        &settings_path(dir),
        &Settings {
            language: Some(lang.code().to_string()),
        },
    )
}

fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// The largest preferences file that is read; a real one is a few dozen bytes.
const SETTINGS_LIMIT: u64 = 64 * 1024;

/// The language saved from the dashboard, if any. Reading it must never get
/// in the way of starting, not even of printing help: it creates nothing,
/// takes no lock, and treats as no preference a file that is missing,
/// malformed, larger than [`SETTINGS_LIMIT`], or anything but a regular file
/// at that exact path. It still reads from disk, so call it off the runtime.
pub fn saved_language(dir: &Path) -> Option<Lang> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NOFOLLOW refuses a symbolic link, and O_NONBLOCK keeps a FIFO from
    // blocking the open until someone writes to it.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(settings_path(dir))
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > SETTINGS_LIMIT {
        return None;
    }
    // The file may grow after the check above, so the read is bounded too.
    let bytes = read_bounded(file)?;
    let settings: Settings = serde_json::from_slice(&bytes).ok()?;
    Lang::parse(&settings.language?)
}

/// Everything `reader` yields, unless that is more than [`SETTINGS_LIMIT`].
/// It reads one byte past the limit so that oversized content is noticed
/// instead of being cut to fit.
fn read_bounded(reader: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(SETTINGS_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= SETTINGS_LIMIT).then_some(bytes)
}

/// Replaces `path` with `value` as JSON, atomically: readers see the old
/// file or the new one, never a partial write.
fn write_json(path: &Path, value: &(impl Serialize + ?Sized)) -> Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let bytes = serde_json::to_vec_pretty(value)?;
    write_atomic(path, &bytes, || {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        path.with_file_name(name)
    })?;
    Ok(())
}

/// Writes `bytes` to a temporary file named by `temp_name` and renames it
/// over `path`, syncing the file and then its directory, so the change
/// survives a crash once this returns.
///
/// The temporary file is created exclusively with private permissions, so a
/// file or symbolic link that someone else placed in the directory is never
/// opened, followed or removed: on a name collision the next name is tried,
/// and only a file this call created is cleaned up after a failure.
fn write_atomic(
    path: &Path,
    bytes: &[u8],
    mut temp_name: impl FnMut() -> PathBuf,
) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut attempts = 0;
    let (temp, mut file) = loop {
        let temp = temp_name();
        match options.open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempts < 16 => {
                attempts += 1;
            }
            Err(error) => return Err(error),
        }
    };
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
        return written;
    }
    // The rename itself lives in the directory: without this, a power loss
    // right after a successful return could still bring the old file back.
    sync_dir(path.parent().unwrap_or(Path::new(".")))
}

fn sync_dir(dir: &Path) -> std::io::Result<()> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locking_and_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(Store::open(dir.path()).is_err());
        store
            .save(&[SavedSession {
                host: "prod".into(),
                name: "assh-1".into(),
                title: None,
            }])
            .unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-1");
        drop(store);
        // The lock goes away with the last descriptor. A process another
        // test is spawning holds a copy from fork until exec, so the release
        // can lag by a moment when tests share one process.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while Store::open(dir.path()).is_err() {
            assert!(
                std::time::Instant::now() < deadline,
                "the lock was not released"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    fn saving_never_follows_a_planted_link_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "untouched").unwrap();
        // The name older versions used for their temporary file, and the
        // destination itself, both planted as links to another file.
        std::os::unix::fs::symlink(&victim, dir.path().join("sessions.json.tmp")).unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("sessions.json")).unwrap();
        let session = SavedSession {
            host: "prod".into(),
            name: "assh-1".into(),
            title: None,
        };
        store.save(std::slice::from_ref(&session)).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
        // The destination link was replaced by a regular private file.
        let saved = fs::symlink_metadata(dir.path().join("sessions.json")).unwrap();
        assert!(saved.file_type().is_file());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(saved.permissions().mode() & 0o777, 0o600);
        assert_eq!(store.load().unwrap()[0].name, session.name);
        store.save(&[]).unwrap();
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp") && name != "sessions.json.tmp")
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
    #[test]
    fn language_preference_round_trips_and_bad_files_mean_no_preference() {
        let dir = tempfile::tempdir().unwrap();
        // Reading never creates anything, not even the directory.
        let missing = dir.path().join("missing");
        assert_eq!(saved_language(&missing), None);
        assert!(!missing.exists());
        let _store = Store::open(dir.path()).unwrap();
        assert_eq!(saved_language(dir.path()), None);
        for lang in Lang::ALL {
            save_language(dir.path(), lang).unwrap();
            assert_eq!(saved_language(dir.path()), Some(lang));
        }
        for contents in [
            "",
            "{ broken",
            "[]",
            r#"{"language":"xx"}"#,
            r#"{"language":7}"#,
        ] {
            fs::write(dir.path().join("settings.json"), contents).unwrap();
            assert_eq!(saved_language(dir.path()), None, "{contents:?}");
        }
        // A newer version may add fields; the language still reads.
        fs::write(
            dir.path().join("settings.json"),
            r#"{"language":"pt-BR","theme":"dark"}"#,
        )
        .unwrap();
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        // A directory that cannot be written reports the error to the caller.
        assert!(save_language(&missing, Lang::En).is_err());
    }
    #[test]
    fn content_past_the_limit_is_rejected_even_if_the_size_check_passed() {
        // A reader stands in for a file that grew after its size was checked.
        let limit = SETTINGS_LIMIT as usize;
        assert_eq!(
            read_bounded(&vec![b' '; limit][..]).map(|b| b.len()),
            Some(limit)
        );
        assert_eq!(read_bounded(&vec![b' '; limit + 1][..]), None);
        assert_eq!(read_bounded(std::io::repeat(b' ')), None);
        assert_eq!(read_bounded(&b"{}"[..]), Some(b"{}".to_vec()));
    }
    #[test]
    fn only_a_small_regular_file_is_read_as_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let valid = dir.path().join("valid.json");
        fs::write(&valid, r#"{"language":"pt-BR"}"#).unwrap();
        // A link, even to a valid file, is not followed.
        std::os::unix::fs::symlink(&valid, &settings).unwrap();
        assert_eq!(saved_language(dir.path()), None);
        fs::remove_file(&settings).unwrap();
        // A FIFO with no writer must not block. The read runs on another
        // thread so that a regression fails here instead of hanging the run.
        // Made with the system call, not the `mkfifo` program: a process
        // spawned here would briefly hold copies of the sockets and locks
        // that other tests of this binary expect to see released.
        let path = std::ffi::CString::new(settings.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: `path` is a NUL-terminated string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (done, result) = std::sync::mpsc::channel();
        let state_dir = dir.path().to_path_buf();
        std::thread::spawn(move || done.send(saved_language(&state_dir)));
        assert_eq!(
            result.recv_timeout(std::time::Duration::from_secs(5)),
            Ok(None),
            "reading a FIFO blocked"
        );
        fs::remove_file(&settings).unwrap();
        fs::create_dir(&settings).unwrap();
        assert_eq!(saved_language(dir.path()), None);
        fs::remove_dir(&settings).unwrap();
        // Valid JSON that is implausibly large is not read into memory, and
        // one byte over the limit is already too large.
        let padding = " ".repeat(SETTINGS_LIMIT as usize);
        fs::write(&settings, format!(r#"{{"language":"pt-BR"{padding}}}"#)).unwrap();
        assert_eq!(saved_language(dir.path()), None);
        let exact = r#"{"language":"pt-BR"}"#;
        let padding = " ".repeat(SETTINGS_LIMIT as usize - exact.len());
        fs::write(&settings, format!("{exact}{padding}")).unwrap();
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        fs::write(&settings, format!("{exact}{padding} ")).unwrap();
        assert_eq!(saved_language(dir.path()), None);
        fs::write(&settings, r#"{"language":"pt-BR"}"#).unwrap();
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
    }
    #[test]
    fn the_directory_of_a_bare_file_name_is_the_current_one() {
        // `Path::parent` of a bare name is empty, which cannot be opened.
        sync_dir(Path::new("")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        sync_dir(dir.path()).unwrap();
        assert!(sync_dir(&dir.path().join("missing")).is_err());
    }
    #[test]
    fn a_colliding_temporary_name_is_skipped_and_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("data.json");
        let taken = dir.path().join("taken.tmp");
        fs::write(&taken, "someone else's").unwrap();
        let mut names = vec![dir.path().join("fresh.tmp"), taken.clone()];
        write_atomic(&target, b"new", || names.pop().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(fs::read_to_string(&taken).unwrap(), "someone else's");
        assert!(!dir.path().join("fresh.tmp").exists());
        // When every name is taken the write fails and still removes nothing.
        let error = write_atomic(&target, b"newer", || taken.clone()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&taken).unwrap(), "someone else's");
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    }
    #[test]
    fn no_remote_shell_injection() {
        assert!(
            SavedSession {
                host: "prod".into(),
                title: None,
                name: "x; touch /tmp/pwn".into()
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn old_history_loads_and_renaming_preserves_remote_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        fs::write(&store.path, br#"[{"host":"eveo","name":"assh-original"}]"#).unwrap();
        let mut sessions = store.load().unwrap();
        assert_eq!(sessions[0].display_title(), "eveo");
        sessions[0].set_title(" Banco de dados ").unwrap();
        store.save(&sessions).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded[0].display_title(), "Banco de dados");
        assert_eq!(loaded[0].name, "assh-original");
        assert_eq!(loaded[0].host, "eveo");
        assert!(sessions[0].set_title("x\x1b[31m").is_err());
    }
    #[test]
    fn tunnel_intent_persists_port_and_paused_state_without_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.load_tunnels().unwrap().is_empty());
        let tunnel = SavedTunnel {
            host: "eveo".into(),
            remote_port: 5432,
            local_port: Some(5433),
            enabled: false,
        };
        store.save_tunnels(std::slice::from_ref(&tunnel)).unwrap();
        assert_eq!(store.load_tunnels().unwrap(), [tunnel]);
        assert!(
            SavedTunnel {
                host: "eveo".into(),
                remote_port: 65535,
                local_port: Some(1),
                enabled: true
            }
            .validate()
            .is_err()
        );
    }
}
