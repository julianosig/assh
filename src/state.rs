use crate::config::valid_host;
use crate::i18n::{self, Lang};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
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
            _lock: lock,
        })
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

fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// The language saved from the dashboard, if any. Reading it must never get
/// in the way of starting: it creates nothing, takes no lock, and treats a
/// missing, unreadable or malformed file as no preference.
pub fn saved_language(dir: &Path) -> Option<Lang> {
    let bytes = fs::read(settings_path(dir)).ok()?;
    let settings: Settings = serde_json::from_slice(&bytes).ok()?;
    Lang::parse(&settings.language?)
}

fn write_json(path: &Path, value: &(impl Serialize + ?Sized)) -> Result<()> {
    let temp = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    fs::rename(temp, path)?;
    Ok(())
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
        assert!(Store::open(dir.path()).is_ok());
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
