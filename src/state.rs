use crate::config::valid_host;
use crate::i18n::{self, Lang};
use crate::vault::{self, Key, file::VaultFile};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SavedTunnel {
    pub host: String,
    pub remote_port: u16,
    pub local_port: Option<u16>,
    pub enabled: bool,
    /// The local port asked for when it is not `remote_port`: the first one
    /// tried. Left out of the file otherwise, which keeps it as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_local_port: Option<u16>,
}
/// How many local ports a mirror may try, its remote port included.
pub const MIRROR_PORTS: u16 = 100;
/// The local ports a mirror may use, from the `first` one, in the order they
/// are tried.
pub fn mirror_ports(first: u16) -> std::ops::RangeInclusive<u16> {
    first..=first.saturating_add(MIRROR_PORTS - 1)
}
impl SavedTunnel {
    /// The local port tried first.
    pub fn first_local(&self) -> u16 {
        self.first_local_port.unwrap_or(self.remote_port)
    }
    /// The local port in use, or else the one that will be tried first.
    pub fn local(&self) -> u16 {
        self.local_port.unwrap_or_else(|| self.first_local())
    }
    /// Makes the mirror start from local port `first`, `None` being its
    /// remote port. Unless that port is already the one in use, the port in
    /// use is forgotten and `true` says the mirror must start over.
    pub fn ask_local_port(&mut self, first: Option<u16>) -> bool {
        self.first_local_port = first;
        if self.local_port == Some(self.first_local()) {
            return false;
        }
        self.local_port = None;
        true
    }
    pub fn validate(&self) -> Result<()> {
        if !valid_host(&self.host)
            || self.remote_port == 0
            || self.first_local() == 0
            || self
                .local_port
                .is_some_and(|p| !mirror_ports(self.first_local()).contains(&p))
        {
            bail!(i18n::t().msg.mirror_invalid);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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

/// The saved tabs and tunnels of one state directory.
///
/// Opening it takes the instance lock; reading or saving anything also
/// needs the vault unlocked with [`Store::unlock`] or created with
/// [`Store::install`]. What is saved lives in memory as well, and every
/// change rewrites the vault file in one atomic step.
pub struct Store {
    dir: PathBuf,
    _lock: File,
    inner: Mutex<Inner>,
    /// Makes the directory's entries durable; replaced in tests, which
    /// cannot make a real disk fail.
    sync: fn(&Path) -> std::io::Result<()>,
}

#[derive(Default)]
struct Inner {
    vault: Option<VaultFile>,
    open: Option<Open>,
}

/// What an unlocked store keeps: the key of the state section only, never
/// the local key it came from.
struct Open {
    key: Key,
    image: Image,
    /// Whether backup settings exist, as authenticated when the password
    /// was entered: the size of a section proves nothing.
    has_backup: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    sessions: Vec<SavedSession>,
    tunnels: Vec<SavedTunnel>,
    /// A development build kept the last tab here, which earlier builds
    /// refuse to read. It is still accepted and never written again: the
    /// next save gives the vault the layout every build reads.
    #[serde(default, rename = "last", skip_serializing)]
    _last: Option<serde::de::IgnoredAny>,
}

impl Image {
    fn validate(&self) -> Result<()> {
        for session in &self.sessions {
            session.validate()?;
        }
        let mut keys = std::collections::HashSet::new();
        for tunnel in &self.tunnels {
            tunnel.validate()?;
            if !keys.insert((&tunnel.host, tunnel.remote_port)) {
                bail!(i18n::t().msg.tunnel_duplicate);
            }
        }
        Ok(())
    }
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
        let vault = match read_private(&dir.join(VAULT_FILE), vault::file::FILE_LIMIT)? {
            Some(bytes) => Some(VaultFile::parse(&bytes)?),
            None => None,
        };
        Ok(Self {
            dir: dir.to_path_buf(),
            _lock: lock,
            inner: Mutex::new(Inner { vault, open: None }),
            sync: sync_dir,
        })
    }
    /// The state directory this store holds the lock of.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// A copy of the vault for checking a password off the async runtime,
    /// or `None` when this state directory has no password yet.
    pub fn vault(&self) -> Option<VaultFile> {
        self.inner().vault.clone()
    }
    /// Opens the saved state with the local key a password yielded.
    pub fn unlock(&self, local: &Key) -> Result<()> {
        let mut inner = self.inner();
        let vault = inner.vault.as_ref().context(i18n::t().msg.vault_locked)?;
        let key = vault.state_key(local);
        let image: Image = match vault.open_state(&key)? {
            Some(bytes) => serde_json::from_slice(&bytes).context(i18n::t().msg.history_invalid)?,
            None => Image::default(),
        };
        image.validate()?;
        let legacy = image._last.is_some();
        // The backup settings are opened too, although nothing here needs
        // them: this is the one moment their key exists, and a section that
        // was cut or altered must stop the start, not quietly end backups.
        let has_backup = vault.open_remote(&vault.remote_key(local))?.is_some();
        inner.open = Some(Open {
            key,
            image,
            has_backup,
        });
        drop(inner);
        // A vault with the development layout is written again at once, in
        // the layout every build reads, before a password change or a backup
        // could carry the old bytes along.
        if legacy {
            self.write(|_| {})?;
        }
        // Plaintext left by a migration that was interrupted after the vault
        // was committed; the vault already holds its content.
        self.remove_plaintext();
        Ok(())
    }
    /// Makes `vault` the vault of this directory and unlocks it. A vault
    /// that holds no state yet receives the history that earlier versions
    /// kept in plaintext; those files are deleted only after the vault is
    /// safely on disk.
    pub fn install(&self, mut vault: VaultFile, local: &Key) -> Result<()> {
        let key = vault.state_key(local);
        if vault.open_state(&key)?.is_none() {
            let image = Image {
                sessions: read_plaintext(&self.dir.join(PLAIN_SESSIONS))
                    .context(i18n::t().msg.history_invalid)?,
                tunnels: read_plaintext(&self.dir.join(PLAIN_TUNNELS))
                    .context(i18n::t().msg.tunnel_history_invalid)?,
                _last: None,
            };
            image.validate()?;
            vault.seal_state(&key, &serde_json::to_vec(&image)?)?;
        }
        let synced = self.commit(&vault)?;
        self.inner().vault = Some(vault);
        self.unlock(local)?;
        synced.into_result()
    }
    /// Whether this installation has a backup configured. The settings
    /// themselves stay sealed; only their presence is visible.
    pub fn has_backup(&self) -> bool {
        self.inner()
            .open
            .as_ref()
            .is_some_and(|open| open.has_backup)
    }
    /// Stores a `remote` section sealed for the current vault, leaving the
    /// saved state as it is.
    pub fn set_remote(&self, sealed: Vec<u8>) -> Result<()> {
        let mut inner = self.inner();
        let vault = inner.vault.as_mut().context(i18n::t().msg.vault_locked)?;
        let mut next = vault.clone();
        next.set_sealed_remote(sealed);
        let synced = self.commit(&next)?;
        *vault = next;
        if let Some(open) = &mut inner.open {
            open.has_backup = true;
        }
        synced.into_result()
    }
    pub fn load(&self) -> Result<Vec<SavedSession>> {
        self.read(|image| image.sessions.clone())
    }
    pub fn save(&self, sessions: &[SavedSession]) -> Result<()> {
        self.write(|image| image.sessions = sessions.to_vec())
    }
    /// The fingerprint of `session` under this vault's state key.
    fn fingerprint(&self, session: &SavedSession) -> Result<String> {
        let inner = self.inner();
        let open = inner.open.as_ref().context(i18n::t().msg.vault_locked)?;
        Ok(vault::tab_fingerprint(
            &open.key,
            &session.host,
            &session.name,
        ))
    }
    /// The saved tab used most recently, if it is still saved. The hint
    /// lives in the preferences file, not in the vault, so that every build
    /// keeps reading the vault; a tab removed since is simply not found.
    /// It reads that file: call it off the async runtime.
    pub fn last(&self) -> Result<Option<SavedSession>> {
        let Some(wanted) = saved_last_tab(&self.dir) else {
            return Ok(None);
        };
        for session in self.load()? {
            if self.fingerprint(&session)? == wanted {
                return Ok(Some(session));
            }
        }
        Ok(None)
    }
    /// Records `session` as the tab used most recently, if it is a saved
    /// tab. Off the async runtime: it writes and syncs a file.
    pub fn set_last(&self, session: &SavedSession) -> Result<()> {
        let saved = self
            .load()?
            .iter()
            .any(|s| s.host == session.host && s.name == session.name);
        if !saved {
            return Ok(());
        }
        let fingerprint = self.fingerprint(session)?;
        if saved_last_tab(&self.dir).as_deref() == Some(&fingerprint) {
            return Ok(());
        }
        update_settings(&self.dir, &[(LAST_TAB, fingerprint.into())])
    }
    /// After a password change the state key is new, and so is every
    /// fingerprint: the hint written under `old_key` is written again under
    /// the current one.
    pub fn carry_last_over(&self, old_key: &Key) -> Result<()> {
        // The tabs whose end awaits the server are marked the same way.
        let ending = saved_ending_tabs(&self.dir);
        if !ending.is_empty() {
            let still: Vec<_> = self
                .load()?
                .into_iter()
                .filter(|s| ending.contains(&vault::tab_fingerprint(old_key, &s.host, &s.name)))
                .collect();
            self.set_ending(&still.iter().collect::<Vec<_>>())?;
        }
        let Some(wanted) = saved_last_tab(&self.dir) else {
            return Ok(());
        };
        let found = self
            .load()?
            .into_iter()
            .find(|s| vault::tab_fingerprint(old_key, &s.host, &s.name) == wanted);
        match found {
            Some(session) => self.set_last(&session),
            None => Ok(()),
        }
    }
    /// Whether `session` was waiting for its server to confirm that its
    /// shell ended when assh last ran. The marks live in the preferences
    /// file, keyed like the last tab, so the vault keeps its layout. It
    /// reads that file: call it off the async runtime.
    pub fn is_ending(&self, session: &SavedSession) -> Result<bool> {
        let ending = saved_ending_tabs(&self.dir);
        Ok(!ending.is_empty() && ending.contains(&self.fingerprint(session)?))
    }
    /// Records which saved tabs wait for their server to confirm that
    /// their shell ended, so a restart keeps waiting instead of attaching a
    /// new shell under the same name. Off the async runtime: it writes and
    /// syncs a file, and only when the set changed.
    pub fn set_ending(&self, sessions: &[&SavedSession]) -> Result<()> {
        let mut wanted = sessions
            .iter()
            .map(|session| self.fingerprint(session))
            .collect::<Result<Vec<_>>>()?;
        wanted.sort_unstable();
        wanted.dedup();
        let mut saved: Vec<_> = saved_ending_tabs(&self.dir).into_iter().collect();
        saved.sort_unstable();
        if saved == wanted {
            return Ok(());
        }
        update_settings(&self.dir, &[(ENDING_TABS, wanted.into())])
    }
    /// Replaces the tabs and the tunnels in one write: both change, or
    /// neither does.
    #[cfg(test)]
    pub fn save_all(&self, sessions: &[SavedSession], tunnels: &[SavedTunnel]) -> Result<()> {
        let image = Image {
            sessions: sessions.to_vec(),
            tunnels: tunnels.to_vec(),
            _last: None,
        };
        image.validate()?;
        self.write(|current| {
            current.sessions = image.sessions;
            current.tunnels = image.tunnels;
        })
    }
    pub fn load_tunnels(&self) -> Result<Vec<SavedTunnel>> {
        self.read(|image| image.tunnels.clone())
    }
    pub fn save_tunnels(&self, tunnels: &[SavedTunnel]) -> Result<()> {
        for tunnel in tunnels {
            tunnel.validate()?;
        }
        self.write(|image| image.tunnels = tunnels.to_vec())
    }

    /// A store that is already unlocked, for tests that are not about the
    /// password.
    #[cfg(test)]
    pub fn open_unlocked(dir: &Path) -> Self {
        let (vault, local) = test_vault();
        let store = Self::open(dir).unwrap();
        store.install(vault, &local).unwrap();
        store
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A panic while saving leaves nothing half-changed in memory worth
        // refusing: the image is replaced only after the file is.
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
    fn read<T>(&self, get: impl FnOnce(&Image) -> T) -> Result<T> {
        let inner = self.inner();
        let open = inner.open.as_ref().context(i18n::t().msg.vault_locked)?;
        Ok(get(&open.image))
    }
    /// Applies `change` to a copy of the state, writes it, and only then
    /// lets memory see it: a failed save leaves both as they were.
    fn write(&self, change: impl FnOnce(&mut Image)) -> Result<()> {
        let mut inner = self.inner();
        let Inner {
            vault: Some(vault),
            open: Some(open),
        } = &mut *inner
        else {
            bail!(i18n::t().msg.vault_locked);
        };
        let mut image = Image {
            sessions: open.image.sessions.clone(),
            tunnels: open.image.tunnels.clone(),
            _last: None,
        };
        change(&mut image);
        let mut next = vault.clone();
        next.seal_state(&open.key, &serde_json::to_vec(&image)?)?;
        let bytes = encode(&next)?;
        // A save that drops a tab or a mirror keeps the vault it replaces,
        // so what was dropped by mistake can be brought back.
        let kept = drops_something(&open.image, &image)
            .then(|| self.keep_current())
            .flatten();
        let synced = match self.replace(&bytes) {
            Ok(synced) => synced,
            Err(error) => {
                // Nothing was replaced: the copy would only push an older
                // one out of the history.
                if let Some(kept) = kept {
                    let _ = fs::remove_file(kept);
                }
                return Err(error);
            }
        };
        if kept.is_some() {
            self.prune_history();
        }
        // From here the file on disk is the new one, so memory must be too,
        // even when making it durable failed: otherwise the next save would
        // start from the old state and undo this one.
        *vault = next;
        open.image = image;
        synced.into_result()
    }
    /// Replaces the vault file. An error means the file is unchanged; the
    /// returned value says whether the replacement is also durable.
    fn commit(&self, vault: &VaultFile) -> Result<Written> {
        self.replace(&encode(vault)?)
    }
    /// Replaces the vault file with `bytes` from [`encode`].
    fn replace(&self, bytes: &[u8]) -> Result<Written> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = self.dir.join(VAULT_FILE);
        let temp_name = || {
            self.dir.join(format!(
                "{VAULT_FILE}.{}.{}.tmp",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ))
        };
        Ok(write_atomic_with(&path, bytes, temp_name, self.sync)?)
    }
    /// Deletes the history earlier versions kept in the clear, once the
    /// vault that replaces it is known to be durable. Until then the
    /// plaintext is the only copy a crash is sure to leave, so it stays,
    /// and the next start tries again.
    fn remove_plaintext(&self) {
        let files = [PLAIN_SESSIONS, PLAIN_TUNNELS].map(|name| self.dir.join(name));
        if !files.iter().any(|file| file.exists()) || (self.sync)(&self.dir).is_err() {
            return;
        }
        for file in files {
            // Deleting cannot erase what the disk already stored; it keeps
            // the files from being read or trusted again.
            let _ = fs::remove_file(file);
        }
    }

    /// The earlier states kept in the history, newest first, at most
    /// [`HISTORY_KEEP`]. Copies that this password does not open, because
    /// it was changed or because they are damaged, are left out.
    pub fn history(&self) -> Result<Vec<Earlier>> {
        let inner = self.inner();
        let open = inner.open.as_ref().context(i18n::t().msg.vault_locked)?;
        let Some(dir) = self.history_dir(false)? else {
            return Ok(vec![]);
        };
        let mut found = Vec::new();
        for number in history_numbers(&dir)?.into_iter().rev().take(HISTORY_KEEP) {
            let path = dir.join(history_name(number));
            let Ok(Some(bytes)) = read_private(&path, vault::file::FILE_LIMIT) else {
                continue;
            };
            let Ok(Some(state)) =
                VaultFile::parse(&bytes).and_then(|earlier| earlier.open_state(&open.key))
            else {
                continue;
            };
            let Ok(image) = serde_json::from_slice::<Image>(&state) else {
                continue;
            };
            if image.validate().is_err() {
                continue;
            }
            found.push(Earlier {
                number,
                saved_at: fs::symlink_metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .ok(),
                sessions: image.sessions,
                tunnels: image.tunnels,
            });
        }
        Ok(found)
    }
    /// Adds back the tabs and mirrors of the earlier state `number` that
    /// are not saved now; see [`Store::add_missing`].
    pub fn recover(&self, number: u64) -> Result<(usize, usize)> {
        let earlier = self
            .history()?
            .into_iter()
            .find(|earlier| earlier.number == number)
            .with_context(|| (i18n::t().msg.history_not_found)(number))?;
        self.add_missing(earlier.sessions, earlier.tunnels)
    }
    /// Adds the tabs and mirrors that are not saved yet, in one write.
    /// Nothing saved is removed or changed: a tab is the same tab when host
    /// and name match, a mirror when host and remote port match. Returns
    /// how many of each were added.
    pub fn add_missing(
        &self,
        sessions: Vec<SavedSession>,
        tunnels: Vec<SavedTunnel>,
    ) -> Result<(usize, usize)> {
        // What comes from a backup or an old copy is checked like anything
        // read from disk.
        for session in &sessions {
            session.validate()?;
        }
        for tunnel in &tunnels {
            tunnel.validate()?;
        }
        let mut added = (0, 0);
        self.write(|image| {
            for session in sessions {
                if !image
                    .sessions
                    .iter()
                    .any(|known| known.host == session.host && known.name == session.name)
                {
                    image.sessions.push(session);
                    added.0 += 1;
                }
            }
            for tunnel in tunnels {
                if !image.tunnels.iter().any(|known| {
                    known.host == tunnel.host && known.remote_port == tunnel.remote_port
                }) {
                    image.tunnels.push(tunnel);
                    added.1 += 1;
                }
            }
        })?;
        Ok(added)
    }
    /// Deletes every earlier state. A password change calls it before the
    /// new password takes over, so that no copy that opens with the old one
    /// is left behind.
    pub fn forget_history(&self) -> Result<()> {
        let Some(dir) = self.history_dir(false)? else {
            return Ok(());
        };
        for number in history_numbers(&dir)? {
            match fs::remove_file(dir.join(history_name(number))) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        (self.sync)(&dir)?;
        Ok(())
    }

    /// The history directory, created first when `create` is set, or
    /// `None` when there is none. Anything at that name that is not a
    /// private directory of this user, such as a symbolic link, is an
    /// error: nothing is linked into it, read from it or deleted in it.
    fn history_dir(&self, create: bool) -> Result<Option<PathBuf>> {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        let path = self.dir.join(HISTORY_DIR);
        if create {
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                // The new directory is an entry of the state directory.
                Ok(()) => (self.sync)(&self.dir)?,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata)
                if metadata.is_dir()
                    && metadata.uid() == crate::platform::effective_uid()
                    && metadata.mode() & 0o077 == 0 =>
            {
                Ok(Some(path))
            }
            Ok(_) => bail!((i18n::t().msg.history_not_private)(
                &path.display().to_string()
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    /// Links the current vault file into the history under the next
    /// number, before a save replaces it, and returns the new name. No byte
    /// is copied and nothing is overwritten. A copy that cannot be made is
    /// skipped: it must never stop the save.
    fn keep_current(&self) -> Option<PathBuf> {
        let current = self.dir.join(VAULT_FILE);
        if !fs::symlink_metadata(&current).ok()?.file_type().is_file() {
            return None;
        }
        let dir = self.history_dir(true).ok()??;
        // Numbers rather than times: the instance lock makes this the only
        // writer, and a clock set back cannot reorder the copies.
        let next = match history_numbers(&dir).ok()?.last() {
            Some(last) => last.checked_add(1)?,
            None => 1,
        };
        let kept = dir.join(history_name(next));
        fs::hard_link(&current, &kept).ok()?;
        let _ = (self.sync)(&dir);
        Some(kept)
    }
    /// Keeps the newest [`HISTORY_KEEP`] earlier states.
    fn prune_history(&self) {
        let Ok(Some(dir)) = self.history_dir(false) else {
            return;
        };
        let Ok(numbers) = history_numbers(&dir) else {
            return;
        };
        let excess = numbers.len().saturating_sub(HISTORY_KEEP);
        for number in &numbers[..excess] {
            let _ = fs::remove_file(dir.join(history_name(*number)));
        }
        if excess > 0 {
            let _ = (self.sync)(&dir);
        }
    }
}

/// Where the vaults replaced by saves that dropped something are kept.
const HISTORY_DIR: &str = "history";
/// How many of them are kept.
pub const HISTORY_KEEP: usize = 20;

/// The saved state as it was before a save that dropped tabs or mirrors.
pub struct Earlier {
    /// Its place in the history: higher is newer.
    pub number: u64,
    /// When this state was saved, if the file system says.
    pub saved_at: Option<std::time::SystemTime>,
    pub sessions: Vec<SavedSession>,
    pub tunnels: Vec<SavedTunnel>,
}

fn history_name(number: u64) -> String {
    format!("{VAULT_FILE}.{number}")
}

/// The numbers of the copies in `dir`, ascending. Only names this code
/// writes count; anything else there is left alone.
fn history_numbers(dir: &Path) -> std::io::Result<Vec<u64>> {
    let mut numbers = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let Some(number) = name
            .to_str()
            .and_then(|name| name.strip_prefix(VAULT_FILE)?.strip_prefix('.'))
            .and_then(|digits| {
                digits
                    .parse::<u64>()
                    .ok()
                    .filter(|n| n.to_string() == digits)
            })
        else {
            continue;
        };
        numbers.push(number);
    }
    numbers.sort_unstable();
    Ok(numbers)
}

/// Whether `after` lacks a tab or a mirror that `before` has.
fn drops_something(before: &Image, after: &Image) -> bool {
    before.sessions.iter().any(|old| {
        !after
            .sessions
            .iter()
            .any(|new| new.host == old.host && new.name == old.name)
    }) || before.tunnels.iter().any(|old| {
        !after
            .tunnels
            .iter()
            .any(|new| new.host == old.host && new.remote_port == old.remote_port)
    })
}

/// The bytes of `vault`, refused when they could not be read back: a vault
/// that could not be opened must never replace one that can, so the limit
/// is checked on the way out as it is on the way in.
fn encode(vault: &VaultFile) -> Result<Vec<u8>> {
    let bytes = vault.to_bytes();
    if bytes.len() as u64 > vault::file::FILE_LIMIT {
        bail!(i18n::t().msg.vault_too_large);
    }
    Ok(bytes)
}

/// One vault per test process, reused by every test in it: deriving a key
/// from a password is slow on purpose.
#[cfg(test)]
pub fn test_vault() -> (VaultFile, Key) {
    static VAULT: std::sync::OnceLock<(Vec<u8>, [u8; 32])> = std::sync::OnceLock::new();
    let (bytes, key) = VAULT.get_or_init(|| {
        let (vault, local) = VaultFile::create(TEST_PASSWORD).unwrap();
        (vault.to_bytes(), *local.expose())
    });
    (
        VaultFile::parse(bytes).unwrap(),
        Key::from_slice(key).unwrap(),
    )
}
#[cfg(test)]
pub const TEST_PASSWORD: &str = "the password of the tests";

/// The saved tabs of `dir` as JSON, read with `password` and without
/// taking the instance lock: every save replaces the vault file whole, so a
/// reader sees one complete version. An empty string when the directory has
/// no vault yet. It exists for the integration tests, which watch the
/// history of a running instance from outside.
pub fn peek_sessions(dir: &Path, password: &str) -> Result<String> {
    let Some(bytes) = read_private(&dir.join(VAULT_FILE), vault::file::FILE_LIMIT)? else {
        return Ok(String::new());
    };
    let vault = VaultFile::parse(&bytes)?;
    let local = vault.unlock(password)?.context(i18n::t().access.wrong)?;
    let image: Image = match vault.open_state(&vault.state_key(&local))? {
        Some(bytes) => serde_json::from_slice(&bytes)?,
        None => Image::default(),
    };
    Ok(serde_json::to_string(&image.sessions)?)
}

const VAULT_FILE: &str = "vault";
/// Where versions before the vault kept the history, unencrypted.
const PLAIN_SESSIONS: &str = "sessions.json";
const PLAIN_TUNNELS: &str = "tunnels.json";

/// The records of a plaintext history file; none when it does not exist.
fn read_plaintext<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    match read_private(path, vault::file::FILE_LIMIT)? {
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
        None => Ok(vec![]),
    }
}

/// The content of the regular file at exactly `path`, or `None` when
/// nothing is there. A symbolic link, a FIFO or a file larger than `limit`
/// is an error, never followed, waited for or read in part.
fn read_private(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).context((i18n::t().msg.state_file_unreadable)(
                &path.display().to_string(),
            ));
        }
    };
    let metadata = file.metadata()?;
    let mut bytes = Vec::new();
    // The file may grow after the check, so the read is bounded as well.
    if !metadata.is_file()
        || metadata.len() > limit
        || file.take(limit + 1).read_to_end(&mut bytes)? as u64 > limit
    {
        bail!((i18n::t().msg.state_file_unreadable)(
            &path.display().to_string()
        ));
    }
    Ok(Some(bytes))
}

/// Preferences chosen in the interface, kept beside the session history,
/// as a JSON object. Each one is read on its own, so a malformed one does
/// not cost the others; every build keeps the fields it does not know, so
/// fields added later survive a run of an earlier build.
type Settings = serde_json::Map<String, serde_json::Value>;

/// The language field, as written by every build.
const LANGUAGE: &str = "language";
/// The fingerprint of the tab used most recently, see
/// [`vault::tab_fingerprint`].
const LAST_TAB: &str = "last_tab";

fn read_settings(dir: &Path) -> Settings {
    settings_bytes(dir)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Changes the preferences file and keeps everything else in it. Writers in
/// this process take turns; the instance lock keeps other processes out.
fn update_settings(dir: &Path, fields: &[(&str, serde_json::Value)]) -> Result<()> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|poison| poison.into_inner());
    let mut settings = read_settings(dir);
    for (field, value) in fields {
        settings.insert(field.to_string(), value.clone());
    }
    write_json(&settings_path(dir), &settings)
}

/// Whether the attached terminal hides its tab frame and its footer.
const HIDE_HEADER: &str = "hide_header";
const HIDE_FOOTER: &str = "hide_footer";

/// Saves which parts of the attached terminal's frame are hidden, both in
/// one write. Off the async runtime: it syncs the file to disk.
pub fn save_hidden(dir: &Path, header: bool, footer: bool) -> Result<()> {
    update_settings(
        dir,
        &[(HIDE_HEADER, header.into()), (HIDE_FOOTER, footer.into())],
    )
}

/// Which parts of the frame were hidden, as (header, footer). Anything
/// missing or malformed counts as shown. It reads a file.
pub fn saved_hidden(dir: &Path) -> (bool, bool) {
    let settings = read_settings(dir);
    let flag = |name| settings.get(name).and_then(serde_json::Value::as_bool) == Some(true);
    (flag(HIDE_HEADER), flag(HIDE_FOOTER))
}

/// Saves the language chosen in the dashboard. Call it while the [`Store`]
/// of `dir` is open, and off the async runtime: it syncs the file to disk.
pub fn save_language(dir: &Path, lang: Lang) -> Result<()> {
    update_settings(dir, &[(LANGUAGE, lang.code().into())])
}

/// The last tab's fingerprint in the preferences file, if it looks like one.
/// The fingerprints of the tabs that wait for their server to confirm that
/// their shell ended; malformed entries are ignored.
const ENDING_TABS: &str = "ending_tabs";

fn saved_ending_tabs(dir: &Path) -> std::collections::HashSet<String> {
    let Some(serde_json::Value::Array(values)) = read_settings(dir).remove(ENDING_TABS) else {
        return Default::default();
    };
    values
        .iter()
        .filter_map(|value| value.as_str())
        .filter(|fingerprint| {
            fingerprint.len() == 32 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .map(str::to_string)
        .collect()
}

fn saved_last_tab(dir: &Path) -> Option<String> {
    let fingerprint = read_settings(dir).remove(LAST_TAB)?;
    let fingerprint = fingerprint.as_str()?;
    (fingerprint.len() == 32 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| fingerprint.to_string())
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
    Lang::parse(read_settings(dir).get(LANGUAGE)?.as_str()?)
}

/// The preferences file as it is on disk, under the same conditions as
/// [`saved_language`]: for the backup, which stores it without reading it.
pub fn settings_bytes(dir: &Path) -> Option<Vec<u8>> {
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
    read_bounded(file)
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
    })?
    .into_result()
}

/// How far a write that replaced its file got.
#[derive(Debug)]
enum Written {
    /// Replaced and synced: it survives a crash.
    Durable,
    /// Replaced, but the directory could not be synced: the new file is
    /// what a reader sees now, yet a power loss could bring the old one back.
    Unsynced(std::io::Error),
}
impl Written {
    fn into_result(self) -> Result<()> {
        match self {
            Written::Durable => Ok(()),
            Written::Unsynced(error) => Err(error).context(i18n::t().msg.not_durable),
        }
    }
}

/// Writes `bytes` to a temporary file named by `temp_name` and renames it
/// over `path`, syncing the file and then its directory, so the change
/// survives a crash once this returns [`Written::Durable`]. An error means
/// `path` was not touched.
///
/// The temporary file is created exclusively with private permissions, so a
/// file or symbolic link that someone else placed in the directory is never
/// opened, followed or removed: on a name collision the next name is tried,
/// and only a file this call created is cleaned up after a failure.
fn write_atomic(
    path: &Path,
    bytes: &[u8],
    temp_name: impl FnMut() -> PathBuf,
) -> std::io::Result<Written> {
    write_atomic_with(path, bytes, temp_name, sync_dir)
}

fn write_atomic_with(
    path: &Path,
    bytes: &[u8],
    mut temp_name: impl FnMut() -> PathBuf,
    sync: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<Written> {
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
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    // The rename itself lives in the directory: without this, a power loss
    // right after a successful return could still bring the old file back.
    Ok(match sync(path.parent().unwrap_or(Path::new("."))) {
        Ok(()) => Written::Durable,
        Err(error) => Written::Unsynced(error),
    })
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
    fn session(name: &str) -> SavedSession {
        SavedSession {
            host: "prod".into(),
            name: name.into(),
            title: None,
        }
    }
    fn wait_for_lock(dir: &Path) -> Store {
        // The lock goes away with the last descriptor. A process another
        // test is spawning holds a copy from fork until exec, so the release
        // can lag by a moment when tests share one process.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match Store::open(dir) {
                Ok(store) => return store,
                Err(error) => assert!(
                    std::time::Instant::now() < deadline,
                    "the lock was not released: {error:#}"
                ),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn locking_and_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        assert!(Store::open(dir.path()).is_err());
        store.save(&[session("assh-1")]).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-1");
        drop(store);
        let store = wait_for_lock(dir.path());
        // A reopened store knows nothing until its key is presented.
        assert!(store.load().is_err());
        assert!(store.save(&[]).is_err());
        assert!(store.load_tunnels().is_err());
        store.unlock(&test_vault().1).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-1");
    }
    #[test]
    fn the_password_opens_a_reopened_store_and_a_wrong_one_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-1")]).unwrap();
        drop(store);
        let store = wait_for_lock(dir.path());
        let vault = store.vault().unwrap();
        assert!(vault.unlock("not the password of tests").unwrap().is_none());
        let local = vault.unlock(TEST_PASSWORD).unwrap().unwrap();
        store.unlock(&local).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-1");
        // Another vault's key is refused and leaves the store locked.
        drop(store);
        let store = wait_for_lock(dir.path());
        assert!(store.unlock(&Key::random().unwrap()).is_err());
        assert!(store.load().is_err());
    }
    #[test]
    fn nothing_saved_is_readable_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let mut titled = session("assh-secret-name");
        titled.set_title("Production database").unwrap();
        store.save(&[titled]).unwrap();
        store
            .save_tunnels(&[SavedTunnel {
                host: "db-internal".into(),
                remote_port: 5432,
                local_port: Some(5433),
                first_local_port: None,
                enabled: true,
            }])
            .unwrap();
        for entry in fs::read_dir(dir.path()).unwrap().flatten() {
            let bytes = fs::read(entry.path()).unwrap();
            for secret in ["assh-secret-name", "Production", "db-internal", "prod"] {
                assert!(
                    !bytes
                        .windows(secret.len())
                        .any(|window| window == secret.as_bytes()),
                    "{secret} in {:?}",
                    entry.file_name()
                );
            }
        }
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path().join(VAULT_FILE)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
    #[test]
    fn plaintext_history_moves_into_the_vault_and_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(PLAIN_SESSIONS),
            br#"[{"host":"prod","name":"assh-original"}]"#,
        )
        .unwrap();
        fs::write(
            dir.path().join(PLAIN_TUNNELS),
            br#"[{"host":"prod","remote_port":5432,"local_port":5433,"enabled":false}]"#,
        )
        .unwrap();
        let store = Store::open_unlocked(dir.path());
        assert_eq!(store.load().unwrap()[0].name, "assh-original");
        assert_eq!(store.load_tunnels().unwrap()[0].local_port, Some(5433));
        assert!(!dir.path().join(PLAIN_SESSIONS).exists());
        assert!(!dir.path().join(PLAIN_TUNNELS).exists());
        drop(store);
        let store = wait_for_lock(dir.path());
        store.unlock(&test_vault().1).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-original");
    }
    #[test]
    fn plaintext_is_kept_until_the_vault_that_replaces_it_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        let plaintext = dir.path().join(PLAIN_SESSIONS);
        fs::write(&plaintext, br#"[{"host":"prod","name":"assh-original"}]"#).unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        // The vault is written, but the disk refuses to make it durable:
        // after a crash the old directory could be all that is left.
        store.sync = |_| Err(std::io::Error::other("the disk went away"));
        let (vault, local) = test_vault();
        let error = store.install(vault, &local).unwrap_err();
        assert_eq!(error.to_string(), i18n::t().msg.not_durable);
        assert!(plaintext.exists(), "the only durable copy was deleted");
        // The session goes on with the migrated history all the same.
        assert_eq!(store.load().unwrap()[0].name, "assh-original");
        // Unlocking again while the disk still fails keeps it as well.
        store.unlock(&local).unwrap();
        assert!(plaintext.exists());
        drop(store);
        // The next start finds a disk that works, and only then lets go.
        let store = wait_for_lock(dir.path());
        store.unlock(&local).unwrap();
        assert!(!plaintext.exists());
        assert_eq!(store.load().unwrap()[0].name, "assh-original");
    }
    #[test]
    fn plaintext_left_by_an_interrupted_migration_is_dropped_for_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-in-the-vault")]).unwrap();
        drop(store);
        // The state a crash leaves between committing the vault and deleting
        // the old files.
        fs::write(
            dir.path().join(PLAIN_SESSIONS),
            br#"[{"host":"prod","name":"assh-stale"}]"#,
        )
        .unwrap();
        let store = wait_for_lock(dir.path());
        assert!(dir.path().join(PLAIN_SESSIONS).exists());
        store.unlock(&test_vault().1).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-in-the-vault");
        assert!(!dir.path().join(PLAIN_SESSIONS).exists());
    }
    #[test]
    fn invalid_plaintext_history_stops_the_migration_and_is_kept() {
        for (name, content) in [
            (PLAIN_SESSIONS, &br#"{"not":"a list"}"#[..]),
            (
                PLAIN_SESSIONS,
                br#"[{"host":"-oProxyCommand=x","name":"a"}]"#,
            ),
            (
                PLAIN_TUNNELS,
                br#"[{"host":"prod","remote_port":0,"enabled":true}]"#,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(name), content).unwrap();
            let store = Store::open(dir.path()).unwrap();
            let (vault, local) = test_vault();
            assert!(store.install(vault, &local).is_err(), "{name}");
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), content);
            // No vault was committed, so the next start asks again.
            assert!(!dir.path().join(VAULT_FILE).exists());
            assert!(store.load().is_err());
        }
    }
    #[test]
    fn a_damaged_vault_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-1")]).unwrap();
        drop(store);
        let path = dir.path().join(VAULT_FILE);
        let original = fs::read(&path).unwrap();
        // The file ends with the empty `remote` section: a length, a nonce
        // and a tag. The byte just before those belongs to the sealed state.
        let mut altered = original.clone();
        let last = altered.len() - (4 + 24 + 16) - 1;
        altered[last] ^= 1;
        fs::write(&path, &altered).unwrap();
        let store = wait_for_lock(dir.path());
        assert!(store.unlock(&test_vault().1).is_err());
        assert!(store.load().is_err());
        assert_eq!(fs::read(&path).unwrap(), altered);
        drop(store);
        fs::write(&path, &original[..original.len() / 2]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let error = Store::open(dir.path()).err().unwrap().to_string();
            if error == i18n::t().msg.vault_damaged {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{error}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(fs::read(&path).unwrap().len(), original.len() / 2);
    }
    #[test]
    fn backup_settings_that_were_cut_or_altered_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        assert!(!store.has_backup());
        let (vault, local) = test_vault();
        let sealed = vault
            .sealed_remote(&vault.remote_key(&local), b"{\"bucket\":\"b\"}")
            .unwrap();
        let length = sealed.len();
        store.set_remote(sealed).unwrap();
        assert!(store.has_backup());
        drop(store);
        let path = dir.path().join(VAULT_FILE);
        let original = fs::read(&path).unwrap();
        // The remote section is the end of the file, after its length.
        let start = original.len() - length;
        let with_remote = |remote: &[u8]| {
            let mut bytes = original[..start - 4].to_vec();
            bytes.extend_from_slice(&(remote.len() as u32).to_le_bytes());
            bytes.extend_from_slice(remote);
            bytes
        };
        // Intact, the settings are there after a restart.
        let store = wait_for_lock(dir.path());
        assert!(!store.has_backup(), "nothing is known before the password");
        store.unlock(&local).unwrap();
        assert!(store.has_backup());
        drop(store);
        // Cut out, shortened to the size of an empty section, or altered:
        // the password no longer opens a store that would not back up.
        let empty = with_remote(&[]);
        let shortened = with_remote(&original[start..start + 40]);
        let mut altered = original.clone();
        *altered.last_mut().unwrap() ^= 1;
        for damaged in [empty, shortened, altered] {
            fs::write(&path, &damaged).unwrap();
            let store = wait_for_lock(dir.path());
            assert!(store.unlock(&local).is_err());
            assert!(store.load().is_err());
            assert!(!store.has_backup());
            drop(store);
        }
    }
    fn tunnel(port: u16) -> SavedTunnel {
        SavedTunnel {
            host: "prod".into(),
            remote_port: port,
            local_port: None,
            first_local_port: None,
            enabled: true,
        }
    }
    fn copies(dir: &Path) -> Vec<u64> {
        history_numbers(&dir.join(HISTORY_DIR)).unwrap_or_default()
    }
    #[test]
    fn only_a_save_that_drops_something_keeps_the_state_it_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let mut titled = session("assh-2");
        titled.title = Some("work".into());
        // Adding, retitling and saving the same list keep no copy.
        store.save(&[session("assh-1")]).unwrap();
        store.save(&[session("assh-1"), session("assh-2")]).unwrap();
        store.save(&[session("assh-1"), titled.clone()]).unwrap();
        store.save_tunnels(&[tunnel(5432)]).unwrap();
        assert!(copies(dir.path()).is_empty());
        // Removing a tab keeps one, private.
        store.save(&[session("assh-1")]).unwrap();
        assert_eq!(copies(dir.path()), [1]);
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path().join(HISTORY_DIR)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o700);
        // Removing a mirror keeps another.
        store.save_tunnels(&[]).unwrap();
        assert_eq!(copies(dir.path()), [1, 2]);
        let earlier = store.history().unwrap();
        assert_eq!(earlier.iter().map(|e| e.number).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(earlier[1].sessions, [session("assh-1"), titled.clone()]);
        assert_eq!(earlier[1].tunnels, [tunnel(5432)]);
        // Adding back what is missing changes nothing that is saved, and
        // a second time adds nothing.
        store.save(&[session("assh-3")]).unwrap();
        assert_eq!(store.recover(1).unwrap(), (2, 1));
        assert_eq!(
            store.load().unwrap(),
            [session("assh-3"), session("assh-1"), titled]
        );
        assert_eq!(store.load_tunnels().unwrap(), [tunnel(5432)]);
        assert_eq!(store.recover(1).unwrap(), (0, 0));
        assert!(store.recover(99).is_err());
        // The copies survive a restart and open with the same password.
        let count = copies(dir.path()).len();
        drop(store);
        let store = wait_for_lock(dir.path());
        let (_, local) = test_vault();
        store.unlock(&local).unwrap();
        assert_eq!(store.history().unwrap().len(), count);
    }
    #[test]
    fn the_history_keeps_the_newest_copies_and_skips_what_it_cannot_open() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        for round in 0..HISTORY_KEEP + 3 {
            store.save(&[session(&format!("assh-{round}"))]).unwrap();
            store.save(&[]).unwrap();
        }
        let kept = copies(dir.path());
        assert_eq!(kept.len(), HISTORY_KEEP);
        // Numbering goes on after older copies were dropped.
        assert_eq!(*kept.last().unwrap(), (HISTORY_KEEP + 3) as u64);
        let history = dir.path().join(HISTORY_DIR);
        // A damaged copy and names this code never writes are skipped and
        // left alone.
        let newest = kept.last().unwrap() + 1;
        fs::write(history.join(history_name(newest)), b"damaged").unwrap();
        fs::write(history.join("vault.007"), b"other").unwrap();
        fs::write(history.join("notes"), b"other").unwrap();
        let earlier = store.history().unwrap();
        assert!(earlier.iter().all(|e| e.number != newest));
        assert_eq!(
            earlier[0].sessions,
            [session(&format!("assh-{}", HISTORY_KEEP + 2))]
        );
        store.forget_history().unwrap();
        assert!(copies(dir.path()).is_empty());
        assert!(history.join("vault.007").exists() && history.join("notes").exists());
        assert!(store.history().unwrap().is_empty());
    }
    #[test]
    fn a_history_that_is_not_a_private_directory_is_never_used() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("vault.1"), b"untouched").unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join(HISTORY_DIR)).unwrap();
        store.save(&[session("assh-1")]).unwrap();
        // The save goes through without a copy, and nothing is followed.
        store.save(&[]).unwrap();
        assert_eq!(store.load().unwrap(), []);
        assert!(store.history().is_err());
        assert!(store.forget_history().is_err());
        let names: Vec<_> = fs::read_dir(&elsewhere).unwrap().flatten().collect();
        assert_eq!(names.len(), 1);
        assert_eq!(fs::read(elsewhere.join("vault.1")).unwrap(), b"untouched");
    }
    #[test]
    fn a_save_that_fails_leaves_the_history_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-1"), session("assh-2")]).unwrap();
        store.save(&[session("assh-1")]).unwrap();
        assert_eq!(copies(dir.path()), [1]);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let failed = store.save(&[]);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        if failed.is_ok() {
            // A user who ignores directory permissions cannot run this test.
            return;
        }
        assert_eq!(copies(dir.path()), [1]);
        assert_eq!(store.load().unwrap(), [session("assh-1")]);
    }
    #[test]
    fn a_failed_save_changes_neither_the_file_nor_what_is_loaded() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-kept")]).unwrap();
        let before = fs::read(dir.path().join(VAULT_FILE)).unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let failed = store.save(&[session("assh-lost")]);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        if failed.is_ok() {
            // A user who ignores directory permissions cannot run this test.
            return;
        }
        assert_eq!(store.load().unwrap()[0].name, "assh-kept");
        assert_eq!(fs::read(dir.path().join(VAULT_FILE)).unwrap(), before);
        store.save(&[session("assh-next")]).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-next");
    }
    #[test]
    fn saving_never_follows_a_planted_link_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let victim = dir.path().join("victim");
        fs::write(&victim, "untouched").unwrap();
        // The destination itself, replaced by a link to another file.
        fs::remove_file(dir.path().join(VAULT_FILE)).unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join(VAULT_FILE)).unwrap();
        store.save(&[session("assh-1")]).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
        // The link was replaced by a regular private file.
        let saved = fs::symlink_metadata(dir.path().join(VAULT_FILE)).unwrap();
        assert!(saved.file_type().is_file());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(saved.permissions().mode() & 0o777, 0o600);
        assert_eq!(store.load().unwrap()[0].name, "assh-1");
        store.save(&[]).unwrap();
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
    #[test]
    fn a_vault_that_is_a_link_or_a_fifo_is_never_opened() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "untouched").unwrap();
        let state = dir.path().join("state");
        fs::create_dir(&state).unwrap();
        std::os::unix::fs::symlink(&victim, state.join(VAULT_FILE)).unwrap();
        assert!(Store::open(&state).is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
        fs::remove_file(state.join(VAULT_FILE)).unwrap();
        crate::platform::make_fifo(&state.join(VAULT_FILE));
        // The open must fail at once instead of waiting for a writer.
        let (done, opened) = std::sync::mpsc::channel();
        let state_dir = state.clone();
        std::thread::spawn(move || done.send(Store::open(&state_dir).is_err()));
        assert_eq!(
            opened.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(true),
            "opening a FIFO blocked or succeeded"
        );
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
        crate::platform::make_fifo(&settings);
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
    fn a_replacement_that_could_not_be_synced_is_told_apart_from_a_failed_one() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("vault");
        fs::write(&target, "old").unwrap();
        let temp = dir.path().join("vault.tmp");
        // The file is replaced; only making that durable failed.
        let written = write_atomic_with(
            &target,
            b"new",
            || temp.clone(),
            |_| Err(std::io::Error::other("the disk went away")),
        )
        .unwrap();
        assert!(matches!(written, Written::Unsynced(_)));
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(written.into_result().is_err());
        // A write that never replaced the file is an error, and leaves it.
        let missing = dir.path().join("no-such-directory/vault.tmp");
        assert!(write_atomic_with(&target, b"newer", || missing.clone(), sync_dir).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"new");
        let durable = write_atomic(&target, b"newest", || temp.clone()).unwrap();
        assert!(matches!(durable, Written::Durable));
    }
    #[test]
    fn a_vault_too_large_to_read_back_never_replaces_one_that_can() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-kept")]).unwrap();
        let before = fs::read(dir.path().join(VAULT_FILE)).unwrap();
        let mut title = session("x");
        title.set_title(&"t".repeat(80)).unwrap();
        let huge: Vec<SavedSession> = (0..150_000)
            .map(|index| SavedSession {
                name: format!("assh-{index}"),
                ..title.clone()
            })
            .collect();
        assert!(serde_json::to_vec(&huge).unwrap().len() as u64 > vault::file::FILE_LIMIT);
        let error = store.save(&huge).unwrap_err();
        assert_eq!(error.to_string(), i18n::t().msg.vault_too_large);
        assert_eq!(fs::read(dir.path().join(VAULT_FILE)).unwrap(), before);
        assert_eq!(store.load().unwrap()[0].name, "assh-kept");
    }
    #[test]
    fn an_oversized_migration_keeps_the_plaintext_it_could_not_move() {
        let dir = tempfile::tempdir().unwrap();
        // Each file is under the limit that is read; together they are not
        // under the limit of the vault they would become.
        let sessions: Vec<_> = (0..120_000)
            .map(|index| {
                format!(
                    r#"{{"host":"prod","name":"assh-{index}","title":"{}"}}"#,
                    "t".repeat(60)
                )
            })
            .collect();
        let tunnels: Vec<_> = (0..100_000)
            .map(|index| {
                format!(
                    r#"{{"host":"a-rather-long-host-name-{}","remote_port":{},"local_port":null,"enabled":true}}"#,
                    index / 60_000,
                    index % 60_000 + 1
                )
            })
            .collect();
        let sessions = format!("[{}]", sessions.join(","));
        let tunnels = format!("[{}]", tunnels.join(","));
        assert!((sessions.len() as u64) < vault::file::FILE_LIMIT);
        assert!((tunnels.len() as u64) < vault::file::FILE_LIMIT);
        assert!((sessions.len() + tunnels.len()) as u64 > vault::file::FILE_LIMIT);
        fs::write(dir.path().join(PLAIN_SESSIONS), &sessions).unwrap();
        fs::write(dir.path().join(PLAIN_TUNNELS), &tunnels).unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (vault, local) = test_vault();
        assert!(store.install(vault, &local).is_err());
        assert!(!dir.path().join(VAULT_FILE).exists());
        assert_eq!(
            fs::read_to_string(dir.path().join(PLAIN_SESSIONS)).unwrap(),
            sessions
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(PLAIN_TUNNELS)).unwrap(),
            tunnels
        );
    }
    #[test]
    fn tabs_and_tunnels_saved_together_change_together_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-before")]).unwrap();
        let tunnel = |port| SavedTunnel {
            host: "prod".into(),
            remote_port: port,
            local_port: None,
            first_local_port: None,
            enabled: true,
        };
        store
            .save_all(&[session("assh-after")], &[tunnel(5432)])
            .unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-after");
        assert_eq!(store.load_tunnels().unwrap().len(), 1);
        // Two mirrors of the same port are one too many: nothing is saved.
        let result = store.save_all(&[session("assh-lost")], &[tunnel(1), tunnel(1)]);
        assert!(result.is_err());
        assert_eq!(store.load().unwrap()[0].name, "assh-after");
        assert_eq!(store.load_tunnels().unwrap()[0].remote_port, 5432);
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
    fn renaming_preserves_remote_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-original")]).unwrap();
        let mut sessions = store.load().unwrap();
        assert_eq!(sessions[0].display_title(), "prod");
        sessions[0].set_title(" Banco de dados ").unwrap();
        store.save(&sessions).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded[0].display_title(), "Banco de dados");
        assert_eq!(loaded[0].name, "assh-original");
        assert_eq!(loaded[0].host, "prod");
        assert!(sessions[0].set_title("x\x1b[31m").is_err());
    }
    #[test]
    fn tunnel_intent_persists_port_and_paused_state_without_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        assert!(store.load_tunnels().unwrap().is_empty());
        let tunnel = SavedTunnel {
            host: "prod".into(),
            remote_port: 5432,
            local_port: Some(5433),
            first_local_port: None,
            enabled: false,
        };
        store.save_tunnels(std::slice::from_ref(&tunnel)).unwrap();
        assert_eq!(store.load_tunnels().unwrap(), [tunnel]);
        let far = SavedTunnel {
            host: "prod".into(),
            remote_port: 5173,
            local_port: Some(5173 + MIRROR_PORTS - 1),
            first_local_port: None,
            enabled: true,
        };
        store.save_tunnels(std::slice::from_ref(&far)).unwrap();
        drop(store);
        // Read back from the file, where every mirror is validated again.
        let store = wait_for_lock(dir.path());
        store.unlock(&test_vault().1).unwrap();
        assert_eq!(store.load_tunnels().unwrap(), std::slice::from_ref(&far));
        let beyond = SavedTunnel {
            local_port: Some(5173 + MIRROR_PORTS),
            first_local_port: None,
            ..far
        };
        assert!(beyond.validate().is_err());
        assert!(
            SavedTunnel {
                host: "prod".into(),
                remote_port: 65535,
                local_port: Some(65535),
                first_local_port: None,
                enabled: true
            }
            .validate()
            .is_ok()
        );
        assert!(
            SavedTunnel {
                host: "prod".into(),
                remote_port: 65535,
                local_port: Some(1),
                first_local_port: None,
                enabled: true
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn a_chosen_local_port_is_kept_and_left_out_when_it_is_the_remote_one() {
        let plain = SavedTunnel {
            host: "prod".into(),
            remote_port: 5432,
            local_port: Some(5433),
            enabled: true,
            first_local_port: None,
        };
        // As older versions wrote it, byte for byte.
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"host":"prod","remote_port":5432,"local_port":5433,"enabled":true}"#
        );
        let chosen = SavedTunnel {
            local_port: Some(6001),
            first_local_port: Some(6000),
            ..plain.clone()
        };
        let json = serde_json::to_string(&chosen).unwrap();
        assert_eq!(serde_json::from_str::<SavedTunnel>(&json).unwrap(), chosen);
        chosen.validate().unwrap();
        assert_eq!((chosen.first_local(), chosen.local()), (6000, 6001));
        // The local port must come from the range of the chosen one.
        for local in [5432, 5999, 6000 + MIRROR_PORTS] {
            let wrong = SavedTunnel {
                local_port: Some(local),
                ..chosen.clone()
            };
            assert!(wrong.validate().is_err(), "{local}");
        }
        for (remote, first) in [(0, Some(6000)), (5432, Some(0))] {
            let zero = SavedTunnel {
                remote_port: remote,
                local_port: None,
                first_local_port: first,
                ..plain.clone()
            };
            assert!(zero.validate().is_err(), "{remote} {first:?}");
        }
    }
    #[test]
    fn the_last_tab_survives_a_restart_and_is_forgotten_with_its_tab() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        assert!(store.last().unwrap().is_none());
        // A tab that is not saved cannot become the last one.
        store.set_last(&session("assh-unsaved")).unwrap();
        assert!(store.last().unwrap().is_none());
        store.save(&[session("assh-a"), session("assh-b")]).unwrap();
        store.set_last(&session("assh-b")).unwrap();
        drop(store);
        let store = wait_for_lock(dir.path());
        store.unlock(&test_vault().1).unwrap();
        assert_eq!(store.last().unwrap().unwrap().name, "assh-b");
        // A tab removed since is not found.
        store.save(&[session("assh-a")]).unwrap();
        assert!(store.last().unwrap().is_none());
    }
    #[test]
    fn the_vault_keeps_the_layout_every_build_reads() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-a")]).unwrap();
        store.set_last(&session("assh-a")).unwrap();
        // The decrypted state has exactly the fields earlier builds know.
        let image = store
            .read(|image| serde_json::to_value(image).unwrap())
            .unwrap();
        let keys: Vec<&String> = image.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["sessions", "tunnels"]);
        // A vault a development build wrote with the last tab inside opens,
        // and is written again at once without it, before anything else
        // (a password change, a backup) could carry those bytes along.
        let dir = tempfile::tempdir().unwrap();
        let (mut vault, local) = test_vault();
        let key = vault.state_key(&local);
        let legacy = br#"{"sessions":[{"host":"prod","name":"assh-a"}],"tunnels":[],"last":{"host":"prod","name":"assh-a"}}"#;
        vault.seal_state(&key, legacy).unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.install(vault, &local).unwrap();
        assert_eq!(store.load().unwrap()[0].name, "assh-a");
        let on_disk = VaultFile::parse(&fs::read(dir.path().join(VAULT_FILE)).unwrap()).unwrap();
        let state = on_disk.open_state(&key).unwrap().unwrap();
        let state: serde_json::Value = serde_json::from_slice(&state).unwrap();
        let keys: Vec<&String> = state.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["sessions", "tunnels"]);
    }
    #[test]
    fn the_preferences_file_names_the_last_tab_without_revealing_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let tab = SavedSession {
            host: "db-internal".into(),
            name: "assh-secret-name".into(),
            title: None,
        };
        store.save(std::slice::from_ref(&tab)).unwrap();
        save_language(dir.path(), Lang::PtBr).unwrap();
        store.set_last(&tab).unwrap();
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        for secret in ["db-internal", "assh-secret-name"] {
            assert!(!text.contains(secret), "{text}");
        }
        // The language survives the last tab, and the last tab survives a
        // language change, as does anything a later build adds.
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["theme"] = "dark".into();
        fs::write(settings_path(dir.path()), value.to_string()).unwrap();
        save_language(dir.path(), Lang::En).unwrap();
        assert_eq!(store.last().unwrap().unwrap().name, "assh-secret-name");
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(text.contains("\"theme\""), "{text}");
        // What an earlier build writes when it changes the language: the
        // hint is gone, and there is simply no last tab.
        fs::write(settings_path(dir.path()), r#"{"language":"en"}"#).unwrap();
        assert!(store.last().unwrap().is_none());
        // A malformed hint costs nothing else: the language still reads and
        // survives the next write.
        fs::write(
            settings_path(dir.path()),
            r#"{"language":"pt-BR","last_tab":5}"#,
        )
        .unwrap();
        assert!(store.last().unwrap().is_none());
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        store.set_last(&tab).unwrap();
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        assert_eq!(store.last().unwrap().unwrap().name, "assh-secret-name");
        // The frame's choices are kept beside them, and read on their own.
        assert_eq!(saved_hidden(dir.path()), (false, false));
        save_hidden(dir.path(), true, false).unwrap();
        assert_eq!(saved_hidden(dir.path()), (true, false));
        assert_eq!(saved_language(dir.path()), Some(Lang::PtBr));
        assert_eq!(store.last().unwrap().unwrap().name, "assh-secret-name");
        // Not a fingerprint: no last tab, no error.
        for junk in [r#"{"last_tab":"zz"}"#, r#"{"last_tab":5}"#, "garbage"] {
            fs::write(settings_path(dir.path()), junk).unwrap();
            assert!(store.last().unwrap().is_none(), "{junk}");
        }
    }
    #[test]
    fn a_new_password_keeps_the_last_tab() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        store.save(&[session("assh-a"), session("assh-b")]).unwrap();
        store.set_last(&session("assh-b")).unwrap();
        let (vault, local) = test_vault();
        let old_state = vault.state_key(&local);
        let (vault, local) = store
            .vault()
            .unwrap()
            .rekeyed(&local, "another password for tests")
            .unwrap();
        store.install(vault, &local).unwrap();
        // Under the new key the old hint matches nothing...
        assert!(store.last().unwrap().is_none());
        // ...until it is written again.
        store.carry_last_over(&old_state).unwrap();
        assert_eq!(store.last().unwrap().unwrap().name, "assh-b");
    }
    #[test]
    fn tabs_waiting_for_their_end_are_marked_and_survive_a_new_password() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let (a, b) = (session("assh-a"), session("assh-b"));
        store.save(&[a.clone(), b.clone()]).unwrap();
        assert!(!store.is_ending(&a).unwrap());
        store.set_ending(&[&b]).unwrap();
        assert!(!store.is_ending(&a).unwrap() && store.is_ending(&b).unwrap());
        // Neither host nor name is readable in the preferences file.
        let settings = fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!settings.contains("assh-b") && !settings.contains("prod"));
        let (vault, local) = test_vault();
        let old_state = vault.state_key(&local);
        let (vault, local) = store
            .vault()
            .unwrap()
            .rekeyed(&local, "another password for tests")
            .unwrap();
        store.install(vault, &local).unwrap();
        assert!(!store.is_ending(&b).unwrap());
        store.carry_last_over(&old_state).unwrap();
        assert!(store.is_ending(&b).unwrap() && !store.is_ending(&a).unwrap());
        store.set_ending(&[]).unwrap();
        assert!(!store.is_ending(&b).unwrap());
    }
}
