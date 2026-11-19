//! Encrypted backup of this installation to one object in Cloudflare R2.
//!
//! What goes in: assh's configuration and saved tabs and tunnels, the
//! ssh_config file with what it includes, and the private keys it names.
//! Everything is sealed on this machine under the backup key before it
//! leaves; the storage sees one opaque object.
//!
//! The backup key is wrapped once per enrolled password, so every
//! installation opens the backup with its own password. The key and the R2
//! credentials rest in the vault's `remote` section, which opens only with
//! the local key a password yields: a backup can only be made at the
//! moment the password is entered.

pub mod archive;
pub mod collect;
pub mod command;
pub mod remote;
pub mod restore;
pub mod sync;

use crate::{
    config::Config,
    i18n,
    vault::{Key, Slot, file::VaultFile, hex},
};
use anyhow::{Context, Result, bail};
use archive::Archive;
use collect::{Collected, Skipped, Sources};
use remote::Remote;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Everything this installation needs to reach and open its backup. It is
/// stored only sealed, in the vault's `remote` section.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub endpoint: String,
    pub bucket: String,
    pub object: String,
    pub access_key_id: String,
    pub secret_access_key: Zeroizing<String>,
    /// No longer consulted: classical TLS is fallen back to without
    /// asking. The field stays because it is part of the sealed settings,
    /// which builds before and after this one must both be able to read;
    /// new settings carry `false`.
    pub allow_classical_tls: bool,
    #[serde(with = "hex")]
    pub backup_id: Vec<u8>,
    #[serde(with = "secret_hex")]
    pub backup_key: Zeroizing<Vec<u8>>,
    pub epoch: u64,
    /// A re-keying that was started and not yet known to have finished.
    pub pending: Option<Pending>,
    #[serde(with = "hex")]
    pub installation: Vec<u8>,
    pub label: String,
    /// This installation's password slot in the backup.
    pub slot: Slot,
    /// Slots of earlier passwords of this installation, to be removed from
    /// the backup on the next synchronisation.
    pub retired_slots: Vec<String>,
    /// The highest generation of the backup this installation has seen.
    pub generation: u64,
    /// Seconds since the Unix epoch; zero before the first synchronisation.
    pub last_sync: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    #[serde(with = "secret_hex")]
    pub key: Zeroizing<Vec<u8>>,
    pub slot: Slot,
}

/// Secret byte strings as hexadecimal in the sealed settings.
mod secret_hex {
    use crate::vault::hex;
    use serde::{Deserialize, Deserializer, Serializer};
    use zeroize::Zeroizing;

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&Zeroizing::new(hex::encode(bytes)))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Zeroizing<Vec<u8>>, D::Error> {
        let text = Zeroizing::new(String::deserialize(deserializer)?);
        hex::decode(&text)
            .map(Zeroizing::new)
            .ok_or_else(|| serde::de::Error::custom("not hexadecimal"))
    }
}

impl Settings {
    /// The settings of `vault`, or `None` when no backup is configured.
    pub fn load(vault: &VaultFile, local: &Key) -> Result<Option<Settings>> {
        match vault.open_remote(&vault.remote_key(local))? {
            Some(json) => Ok(Some(
                serde_json::from_slice(&json).context(i18n::t().msg.vault_damaged)?,
            )),
            None => Ok(None),
        }
    }

    /// These settings sealed for `vault`, ready for the store to install.
    pub fn sealed(&self, vault: &VaultFile, local: &Key) -> Result<Vec<u8>> {
        let json = Zeroizing::new(serde_json::to_vec(self)?);
        vault.sealed_remote(&vault.remote_key(local), &json)
    }

    /// Carries over what `previous`, the settings this installation had,
    /// knew about the same backup. Settings of another backup carry
    /// nothing over.
    pub fn inherit(&mut self, previous: Settings) {
        if previous.backup_id != self.backup_id {
            return;
        }
        self.installation = previous.installation.clone();
        self.generation = self.generation.max(previous.generation);
        self.last_sync = previous.last_sync;
        self.retired_slots = previous.retired_slots.clone();
        // The slot enrolled before is superseded by the one just made.
        self.retired_slots.push(hex::encode(&previous.slot.id));
        // A candidate key matters only while the key it would replace is
        // still the key; after a re-keying elsewhere it is history.
        if previous.backup_key == self.backup_key {
            self.pending = previous.pending.clone();
        }
    }

    pub fn remote(&self) -> Result<remote::R2> {
        remote::R2::new(&remote::Location {
            endpoint: &self.endpoint,
            bucket: &self.bucket,
            object: &self.object,
            access_key_id: &self.access_key_id,
            secret_access_key: &self.secret_access_key,
        })
    }
}

/// Where a backup lives and how this installation is called in it: what a
/// person provides when setting it up.
pub struct Account {
    pub endpoint: String,
    pub bucket: String,
    pub object: String,
    pub access_key_id: String,
    pub secret_access_key: Zeroizing<String>,
    pub label: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Enrolled {
    /// Nothing was stored there: this installation starts the backup.
    New,
    /// An existing backup was opened and this installation's password added.
    Joined,
}

/// Builds the settings of this installation for the backup at `remote`.
///
/// When a backup already exists there, it must be opened first: with this
/// installation's own password if that happens to be enrolled, otherwise
/// with one `ask` provides, tried until it opens or `ask` gives up. The
/// installation then enrols its own password, so both open the backup from
/// then on. Nothing is written remotely here; the first synchronisation
/// does that. Runs Argon2id.
pub fn enrol(
    account: &Account,
    remote: &dyn Remote,
    password: &str,
    ask: &mut dyn FnMut() -> Result<Zeroizing<String>>,
) -> Result<(Settings, Enrolled)> {
    let (backup_id, key, epoch, generation, enrolled) = match remote.get()? {
        None => (
            archive::new_backup_id()?,
            Key::random()?,
            0,
            0,
            Enrolled::New,
        ),
        Some(object) => {
            let archive = Archive::parse(&object.bytes)?;
            let key = match archive.unlock(password)? {
                Some(key) => key,
                None => loop {
                    if let Some(key) = archive.unlock(&ask()?)? {
                        break key;
                    }
                    eprintln!("{}", i18n::t().access.wrong);
                },
            };
            let contents = archive.open(&key)?.context(i18n::t().backup.damaged)?;
            (
                archive.backup_id().to_vec(),
                key,
                archive.epoch(),
                contents.manifest.generation,
                Enrolled::Joined,
            )
        }
    };
    let slot = Slot::wrap(password, &key, &archive::slot_context(&backup_id))?;
    let settings = Settings {
        endpoint: account.endpoint.clone(),
        bucket: account.bucket.clone(),
        object: account.object.clone(),
        access_key_id: account.access_key_id.clone(),
        secret_access_key: account.secret_access_key.clone(),
        allow_classical_tls: false,
        backup_id,
        backup_key: Zeroizing::new(key.expose().to_vec()),
        epoch,
        pending: None,
        installation: crate::vault::random_bytes(8)?,
        label: account.label.clone(),
        slot,
        retired_slots: vec![],
        generation,
        last_sync: 0,
    };
    Ok((settings, enrolled))
}

/// Keeps the backup opening with this installation's password after that
/// password changed: wraps the backup key under the new one and marks the
/// old slot for removal. `vault` is the vault already under the new local
/// key. Without a configured backup this does nothing. Runs Argon2id.
pub fn password_changed(vault: &mut VaultFile, local: &Key, password: &str) -> Result<()> {
    let Some(mut settings) = Settings::load(vault, local)? else {
        return Ok(());
    };
    let key = Key::from_slice(&settings.backup_key)?;
    let slot = Slot::wrap(password, &key, &archive::slot_context(&settings.backup_id))?;
    let old = std::mem::replace(&mut settings.slot, slot);
    settings.retired_slots.push(hex::encode(&old.id));
    // A re-keying that may still land carries a slot under the old password
    // too. Left as it was, it would become this installation's slot again
    // the moment that re-keying is found to have landed.
    if let Some(pending) = &mut settings.pending {
        let key = Key::from_slice(&pending.key)?;
        let slot = Slot::wrap(password, &key, &archive::slot_context(&settings.backup_id))?;
        let old = std::mem::replace(&mut pending.slot, slot);
        settings.retired_slots.push(hex::encode(&old.id));
    }
    let sealed = settings.sealed(vault, local)?;
    vault.set_sealed_remote(sealed);
    Ok(())
}

/// What one backup run works from. It owns everything it needs, so it can
/// run on another thread while the interface carries on.
pub struct Job {
    pub vault: VaultFile,
    pub local: Key,
    pub home: PathBuf,
    /// assh's configuration file.
    pub config: PathBuf,
    pub state_dir: PathBuf,
    /// The saved tabs and tunnels, as JSON, read from the unlocked store.
    pub sessions: Vec<u8>,
    pub tunnels: Vec<u8>,
    pub options: sync::Options,
}

pub struct Report {
    pub outcome: sync::Outcome,
    pub files: usize,
    pub skipped: Vec<(String, Skipped)>,
}

/// The result of a [`Job`].
pub struct Done {
    /// The `remote` section to store: the settings changed, also on failure.
    pub sealed: Vec<u8>,
    pub result: Result<Report, String>,
}

/// The files and data of this installation, as a snapshot would hold them.
pub fn snapshot(job: &Job) -> Collected {
    // A configuration that no longer loads is still backed up as a file;
    // only what it would have said about ssh_config is unknown.
    // It is read the way everything else here is read: bounded, never
    // through a link swapped in on the way, never waiting on a FIFO. A
    // backup starts by itself, so nothing in it may be able to hang it.
    let text = collect::read_text(&job.config);
    let config = Config::parse(text.as_deref(), &job.config).unwrap_or_default();
    // The default ssh_config belongs to the home directory this job was
    // given, which is the one everything else is measured against.
    let ssh_config = if config.ssh_config == Config::default().ssh_config {
        job.home.join(".ssh/config")
    } else {
        config.ssh_config.clone()
    };
    let mut collected = collect::collect(&Sources {
        home: &job.home,
        config: &job.config,
        ssh_config: &ssh_config,
        include: &config.backup.include,
    });
    collected.add_data("assh/sessions.json", job.sessions.clone());
    collected.add_data("assh/tunnels.json", job.tunnels.clone());
    // Read like assh itself reads it: never through a link, never waiting
    // on a FIFO, never more than a preferences file can be.
    if let Some(settings) = crate::state::settings_bytes(&job.state_dir) {
        collected.add_data("assh/settings.json", settings);
    }
    collected
}

impl Job {
    /// A job for the installation `store` belongs to, with its saved tabs
    /// and tunnels as they are now. The store must be unlocked.
    pub fn new(
        store: &crate::state::Store,
        paths: &command::Paths,
        local: Key,
        options: sync::Options,
    ) -> Result<Job> {
        Ok(Job {
            vault: store.vault().context(i18n::t().msg.vault_locked)?,
            local,
            home: paths.home.clone(),
            config: paths.config.clone(),
            state_dir: paths.state_dir.clone(),
            sessions: serde_json::to_vec(&store.load()?)?,
            tunnels: serde_json::to_vec(&store.load_tunnels()?)?,
            options,
        })
    }
}

/// A backup running on a thread of its own, one at a time, so that the
/// interface never waits for the network. The thread is detached on
/// purpose: leaving assh must not wait for a request to time out, and a
/// backup cut short is simply found unfinished by the next one.
#[derive(Default)]
pub struct Background {
    running: Option<std::sync::mpsc::Receiver<Result<Option<Done>>>>,
}

impl Background {
    /// Starts `work` unless a backup is already running. Returns whether it
    /// started.
    pub fn start(&mut self, work: impl FnOnce() -> Result<Option<Done>> + Send + 'static) -> bool {
        if self.running.is_some() {
            return false;
        }
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(work());
            crate::terminal::async_io::changed();
        });
        self.running = Some(receive);
        true
    }

    /// The result of the backup that was running, once it has ended.
    pub fn poll(&mut self) -> Option<Result<Option<Done>>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.running.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!(i18n::t().backup.interrupted)),
        };
        self.running = None;
        Some(result)
    }
}

/// Stores what a finished backup learned and describes it in one line, for
/// a notice. `None` when no backup is configured.
pub fn finish(store: &crate::state::Store, result: Result<Option<Done>>) -> Option<String> {
    let text = &i18n::t().backup;
    let done = match result {
        Ok(Some(done)) => done,
        Ok(None) => return None,
        Err(error) => return Some((text.failed)(&format!("{error:#}"))),
    };
    if let Err(error) = store.set_remote(done.sealed) {
        return Some((text.failed)(&format!("{error:#}")));
    }
    Some(match done.result {
        Ok(report) if report.skipped.is_empty() => {
            command::outcome_text(report.outcome, report.files)
        }
        Ok(report) => format!(
            "{} {}",
            command::outcome_text(report.outcome, report.files),
            (text.skipped_count)(report.skipped.len())
        ),
        Err(reason) => (text.failed)(&reason),
    })
}

/// Runs a backup against R2. `None` when no backup is configured.
pub fn run(job: Job) -> Result<Option<Done>> {
    let Some(settings) = Settings::load(&job.vault, &job.local)? else {
        return Ok(None);
    };
    let remote = settings.remote()?;
    run_with(job, settings, &remote).map(Some)
}

/// Runs a backup against `remote`.
pub fn run_with(job: Job, mut settings: Settings, remote: &dyn Remote) -> Result<Done> {
    let collected = snapshot(&job);
    let result = sync::sync(
        &mut settings,
        remote,
        &collected.entries,
        now(),
        job.options,
    )
    .map(|outcome| Report {
        outcome,
        files: collected.entries.len(),
        skipped: collected.skipped.iter().cloned().collect(),
    })
    .map_err(|failure| failure.text());
    Ok(Done {
        sealed: settings.sealed(&job.vault, &job.local)?,
        result,
    })
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// A name for an object in a bucket: no control characters, and not so
/// long or oddly shaped that a typo becomes a different place.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 512
        && !name.starts_with('/')
        && !name.chars().any(|c| c.is_control())
}

/// Checks what a person entered before any of it is used.
pub fn check_account(account: &Account) -> Result<()> {
    remote::endpoint(&account.endpoint)?;
    if !valid_name(&account.bucket)
        || account.bucket.contains('/')
        || !valid_name(&account.object)
        || !valid_name(&account.access_key_id)
        || account.secret_access_key.is_empty()
        || !valid_name(&account.label)
        || account.label.len() > 80
    {
        bail!(i18n::t().backup.account_invalid);
    }
    Ok(())
}

/// The path of assh's configuration file a job reads, given what the
/// command line said.
pub fn config_path(home: &Path, explicit: Option<&Path>) -> PathBuf {
    explicit.map_or_else(|| home.join(".config/assh/config.toml"), Path::to_path_buf)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        backup::remote::fake::Memory,
        state::{TEST_PASSWORD, test_vault},
    };

    /// Settings of a made-up installation; `n` tells them apart. The slot
    /// opens with nothing: wrapping a real one costs a derivation.
    pub fn settings(n: u8) -> Settings {
        Settings {
            endpoint: "http://127.0.0.1:1".into(),
            bucket: "bucket".into(),
            object: "assh/backup".into(),
            access_key_id: "id".into(),
            secret_access_key: Zeroizing::new("secret".into()),
            allow_classical_tls: false,
            backup_id: vec![n; 16],
            backup_key: Zeroizing::new(vec![n; 32]),
            epoch: 0,
            pending: None,
            installation: vec![n; 8],
            label: format!("installation {n}"),
            slot: archive::tests::dummy_slot(n),
            retired_slots: vec![],
            generation: 0,
            last_sync: 0,
        }
    }
    fn account(label: &str) -> Account {
        Account {
            endpoint: "https://s3.example.com".into(),
            bucket: "bucket".into(),
            object: "assh/backup".into(),
            access_key_id: "AKIAEXAMPLE".into(),
            secret_access_key: Zeroizing::new("very secret access key".into()),
            label: label.into(),
        }
    }
    fn never() -> Result<Zeroizing<String>> {
        bail!("no other password was expected")
    }
    fn job(home: &Path, tabs: &str) -> Job {
        let (vault, local) = test_vault();
        Job {
            vault,
            local,
            home: home.to_path_buf(),
            config: home.join(".config/assh/config.toml"),
            state_dir: home.join("state"),
            sessions: tabs.as_bytes().to_vec(),
            tunnels: b"[]".to_vec(),
            options: sync::Options::default(),
        }
    }

    #[test]
    fn settings_rest_sealed_and_open_only_with_the_local_key() {
        let (mut vault, local) = test_vault();
        assert!(Settings::load(&vault, &local).unwrap().is_none());
        let settings = settings(1);
        let sealed = settings.sealed(&vault, &local).unwrap();
        for secret in [
            &b"secret"[..],
            b"bucket",
            &hex::encode(&[1; 32]).into_bytes(),
        ] {
            assert!(!sealed.windows(secret.len()).any(|window| window == secret));
        }
        vault.set_sealed_remote(sealed);
        let loaded = Settings::load(&vault, &local).unwrap().unwrap();
        assert_eq!(loaded.backup_key, settings.backup_key);
        assert_eq!(&**loaded.secret_access_key, "secret");
        // The key the running interface keeps does not open them.
        assert!(vault.open_remote(&vault.state_key(&local)).is_err());
        assert!(Settings::load(&vault, &Key::random().unwrap()).is_err());
    }

    #[test]
    fn the_settings_keep_the_field_that_other_builds_require() {
        // Classical TLS is no longer something a person allows, but builds
        // from before refuse settings without the field, and settings
        // written by them carry it set either way.
        let written = serde_json::to_value(settings(1)).unwrap();
        assert_eq!(written["allow_classical_tls"], false);
        let mut older = written.clone();
        older["allow_classical_tls"] = true.into();
        assert!(serde_json::from_value::<Settings>(older).is_ok());
        let mut unknown = written;
        unknown["something_else"] = true.into();
        assert!(serde_json::from_value::<Settings>(unknown).is_err());
    }

    #[test]
    fn a_second_installation_joins_with_an_enrolled_password_and_then_both_open() {
        let remote = Memory::default();
        let laptop_password = "the laptop's own password";
        let desktop_password = "the desktop has another";
        // The laptop starts the backup.
        let (mut laptop, enrolled) =
            enrol(&account("laptop"), &remote, laptop_password, &mut never).unwrap();
        assert_eq!(enrolled, Enrolled::New);
        assert!(remote.0.lock().unwrap().object.is_none(), "enrolling wrote");
        let files = [archive::tests::entry("~/.ssh/id_ed25519", b"LAPTOP KEY")];
        sync::sync(&mut laptop, &remote, &files, 1, sync::Options::default()).unwrap();

        // The desktop has a different password. A wrong one is refused,
        // then the laptop's password opens the backup.
        let mut offered = vec![laptop_password, "not a password of it"];
        let (mut desktop, enrolled) =
            enrol(&account("desktop"), &remote, desktop_password, &mut || {
                Ok(Zeroizing::new(offered.pop().unwrap().to_string()))
            })
            .unwrap();
        assert_eq!(enrolled, Enrolled::Joined);
        assert!(
            offered.is_empty(),
            "the enrolled password was not asked for"
        );
        assert_eq!(desktop.backup_key, laptop.backup_key);
        assert_eq!(desktop.backup_id, laptop.backup_id);
        assert_ne!(desktop.installation, laptop.installation);
        assert_eq!(desktop.generation, 1);
        let files = [archive::tests::entry("~/.ssh/id_ed25519", b"DESKTOP KEY")];
        sync::sync(&mut desktop, &remote, &files, 2, sync::Options::default()).unwrap();

        // From the object alone, each password now yields the backup key.
        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        assert_eq!(archive.slots().len(), 2);
        for password in [laptop_password, desktop_password] {
            let key = archive.unlock(password).unwrap().unwrap();
            let contents = archive.open(&key).unwrap().unwrap();
            assert_eq!(contents.manifest.installations.len(), 2);
        }
        assert!(archive.unlock("not a password of it").unwrap().is_none());

        // A third installation whose password is already enrolled joins
        // without being asked for another.
        let (third, enrolled) =
            enrol(&account("third"), &remote, laptop_password, &mut never).unwrap();
        assert_eq!(enrolled, Enrolled::Joined);
        assert_eq!(third.backup_key, laptop.backup_key);
    }

    #[test]
    fn setting_up_again_for_the_same_backup_keeps_what_was_known() {
        let mut previous = settings(1);
        previous.generation = 9;
        previous.last_sync = 77;
        previous.retired_slots = vec!["0a".into()];
        previous.pending = Some(Pending {
            key: Zeroizing::new(vec![5; 32]),
            slot: archive::tests::dummy_slot(5),
        });
        // Enrolled afresh: a new installation id, nothing seen, a new slot.
        let mut fresh = settings(1);
        fresh.installation = vec![7; 8];
        fresh.slot = archive::tests::dummy_slot(8);
        fresh.generation = 4;
        fresh.inherit(previous.clone());
        assert_eq!(fresh.installation, previous.installation);
        assert_eq!(fresh.generation, 9, "what was seen was forgotten");
        assert_eq!(fresh.last_sync, 77);
        assert!(fresh.pending.is_some(), "the candidate key was dropped");
        assert_eq!(
            fresh.retired_slots,
            ["0a".to_string(), hex::encode(&previous.slot.id)]
        );
        // The backup was re-keyed elsewhere: the old candidate is moot.
        let mut rekeyed = settings(1);
        rekeyed.backup_key = Zeroizing::new(vec![3; 32]);
        rekeyed.inherit(previous.clone());
        assert!(rekeyed.pending.is_none());
        assert_eq!(rekeyed.generation, 9);
        // Another backup altogether inherits nothing.
        let mut other = settings(2);
        other.inherit(previous);
        assert_eq!(other.installation, vec![2; 8]);
        assert_eq!(other.generation, 0);
        assert!(other.pending.is_none());
        assert!(other.retired_slots.is_empty());
    }

    #[test]
    fn joining_stops_when_no_password_is_offered_and_changes_nothing() {
        let remote = Memory::default();
        let (mut laptop, _) = enrol(
            &account("laptop"),
            &remote,
            "the laptop's own password",
            &mut never,
        )
        .unwrap();
        sync::sync(&mut laptop, &remote, &[], 1, sync::Options::default()).unwrap();
        let before = remote.0.lock().unwrap().object.clone();
        let result = enrol(
            &account("desktop"),
            &remote,
            "the desktop has another",
            &mut || bail!("cancelled"),
        );
        assert!(result.is_err());
        assert_eq!(remote.0.lock().unwrap().object, before);
        assert_eq!(remote.0.lock().unwrap().puts, 1);
    }

    #[test]
    fn a_changed_password_opens_the_backup_after_the_next_sync_and_the_old_one_stops() {
        let remote = Memory::default();
        let (vault, local) = test_vault();
        let (mut settings, _) =
            enrol(&account("laptop"), &remote, TEST_PASSWORD, &mut never).unwrap();
        sync::sync(&mut settings, &remote, &[], 1, sync::Options::default()).unwrap();
        let mut vault = vault;
        vault.set_sealed_remote(settings.sealed(&vault, &local).unwrap());

        let new_password = "a replacement password";
        let (mut changed, new_local) = vault.rekeyed(&local, new_password).unwrap();
        password_changed(&mut changed, &new_local, new_password).unwrap();
        let mut settings = Settings::load(&changed, &new_local).unwrap().unwrap();
        assert_eq!(settings.retired_slots.len(), 1);
        sync::sync(&mut settings, &remote, &[], 2, sync::Options::default()).unwrap();

        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        assert_eq!(archive.slots().len(), 1);
        assert!(archive.unlock(new_password).unwrap().is_some());
        assert!(archive.unlock(TEST_PASSWORD).unwrap().is_none());
        // Without a backup, changing the password has nothing to do here.
        let (mut plain, plain_local) = test_vault();
        password_changed(&mut plain, &plain_local, new_password).unwrap();
        assert!(Settings::load(&plain, &plain_local).unwrap().is_none());
    }

    #[test]
    fn a_password_changed_during_an_unfinished_rekeying_covers_the_new_key_too() {
        let remote = Memory::default();
        let (mut vault, local) = test_vault();
        let (mut settings, _) =
            enrol(&account("laptop"), &remote, TEST_PASSWORD, &mut never).unwrap();
        sync::sync(&mut settings, &remote, &[], 1, sync::Options::default()).unwrap();
        // The re-keying lands remotely, but the settings on disk still say
        // "pending": the crash came before they were committed.
        let mut on_disk = None;
        let result = sync::rekey(&mut settings, &remote, TEST_PASSWORD, &mut |settings| {
            if on_disk.is_some() {
                bail!("the power went out");
            }
            on_disk = Some(settings.clone());
            Ok(())
        });
        assert!(result.is_err());
        let on_disk = on_disk.unwrap();
        vault.set_sealed_remote(on_disk.sealed(&vault, &local).unwrap());

        let new_password = "a replacement password";
        let (mut changed, new_local) = vault.rekeyed(&local, new_password).unwrap();
        password_changed(&mut changed, &new_local, new_password).unwrap();
        let mut settings = Settings::load(&changed, &new_local).unwrap().unwrap();
        sync::sync(&mut settings, &remote, &[], 2, sync::Options::default()).unwrap();

        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        assert!(archive.unlock(new_password).unwrap().is_some());
        assert!(
            archive.unlock(TEST_PASSWORD).unwrap().is_none(),
            "the old password still opens the re-keyed backup"
        );
        assert_eq!(archive.slots().len(), 1);

        // The same situation, met by running the re-keying again instead
        // of a sync: finding that it had landed is not enough to call it
        // done while the old password's slot is still the one enrolled.
        let remote = Memory::default();
        let (mut vault, local) = test_vault();
        let (mut settings, _) =
            enrol(&account("laptop"), &remote, TEST_PASSWORD, &mut never).unwrap();
        sync::sync(&mut settings, &remote, &[], 1, sync::Options::default()).unwrap();
        let mut on_disk = None;
        let _ = sync::rekey(&mut settings, &remote, TEST_PASSWORD, &mut |settings| {
            if on_disk.is_some() {
                bail!("the power went out");
            }
            on_disk = Some(settings.clone());
            Ok(())
        });
        vault.set_sealed_remote(on_disk.unwrap().sealed(&vault, &local).unwrap());
        let (mut changed, new_local) = vault.rekeyed(&local, new_password).unwrap();
        password_changed(&mut changed, &new_local, new_password).unwrap();
        let mut settings = Settings::load(&changed, &new_local).unwrap().unwrap();
        sync::rekey(&mut settings, &remote, new_password, &mut |_| Ok(())).unwrap();
        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        assert_eq!(archive.epoch(), 1, "it was re-keyed a second time");
        assert!(archive.unlock(new_password).unwrap().is_some());
        assert!(
            archive.unlock(TEST_PASSWORD).unwrap().is_none(),
            "re-keying reported success with the old password still enrolled"
        );
        assert!(settings.retired_slots.is_empty());
    }

    #[test]
    fn a_job_backs_up_files_and_saved_state_and_returns_the_settings_to_store() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ssh")).unwrap();
        std::fs::create_dir_all(home.path().join(".config/assh")).unwrap();
        std::fs::create_dir_all(home.path().join("state")).unwrap();
        let ssh_config = home.path().join(".ssh/config");
        std::fs::write(&ssh_config, "Host prod\n  IdentityFile ~/.ssh/prod_key\n").unwrap();
        std::fs::write(home.path().join(".ssh/prod_key"), "PRIVATE KEY").unwrap();
        std::fs::write(
            home.path().join(".config/assh/config.toml"),
            format!("ssh_config = {:?}\n", ssh_config.to_str().unwrap()),
        )
        .unwrap();
        std::fs::write(
            home.path().join("state/settings.json"),
            r#"{"language":"pt-BR"}"#,
        )
        .unwrap();
        let remote = Memory::default();
        let job = job(home.path(), r#"[{"host":"prod","name":"assh-1"}]"#);
        let (vault, local) = test_vault();
        let done = run_with(job, settings(1), &remote).unwrap();
        let report = done.result.unwrap();
        assert_eq!(report.outcome, sync::Outcome::Created);
        assert_eq!(report.files, 6);
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);

        let mut stored_vault = vault;
        stored_vault.set_sealed_remote(done.sealed);
        let settings = Settings::load(&stored_vault, &local).unwrap().unwrap();
        assert_eq!(settings.generation, 1);
        assert!(settings.last_sync > 0);

        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        let contents = archive
            .open(&Key::from_slice(&settings.backup_key).unwrap())
            .unwrap()
            .unwrap();
        let snapshot = &contents.manifest.installations[&hex::encode(&[1; 8])].snapshots[0];
        let paths: Vec<_> = snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "assh/sessions.json",
                "assh/settings.json",
                "assh/tunnels.json",
                "~/.config/assh/config.toml",
                "~/.ssh/config",
                "~/.ssh/prod_key",
            ]
        );
        let key = snapshot
            .files
            .iter()
            .find(|f| f.path == "~/.ssh/prod_key")
            .unwrap();
        assert_eq!(contents.content(key).unwrap(), b"PRIVATE KEY");
        for secret in [&b"PRIVATE KEY"[..], b"assh-1", b"prod_key", b"pt-BR"] {
            assert!(!bytes.windows(secret.len()).any(|window| window == secret));
        }
    }

    #[test]
    fn a_configuration_that_is_a_fifo_cannot_hang_a_backup() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".config/assh")).unwrap();
        std::fs::create_dir_all(home.path().join(".ssh")).unwrap();
        std::fs::write(home.path().join(".ssh/config"), "Host prod\n").unwrap();
        let fifo = home.path().join(".config/assh/config.toml");
        crate::platform::make_fifo(&fifo);
        let job = job(home.path(), "[]");
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let paths: Vec<String> = snapshot(&job)
                .entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect();
            let _ = done.send(paths);
        });
        let paths = result
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the backup waited on a FIFO");
        // The defaults stand in for the unreadable file: ssh_config is
        // still found, and the FIFO itself is not collected.
        assert!(paths.contains(&"~/.ssh/config".to_string()), "{paths:?}");
        assert!(!paths.iter().any(|path| path.ends_with("config.toml")));
    }

    #[test]
    fn a_failed_job_still_returns_settings_and_says_why() {
        let home = tempfile::tempdir().unwrap();
        let remote = Memory::default();
        remote.0.lock().unwrap().store(b"not a backup".to_vec());
        let done = run_with(job(home.path(), "[]"), settings(1), &remote).unwrap();
        let reason = done.result.err().unwrap();
        assert_eq!(reason, i18n::t().backup.damaged);
        assert!(!done.sealed.is_empty());
        assert_eq!(remote.0.lock().unwrap().puts, 0);
    }

    #[test]
    fn a_background_backup_runs_once_at_a_time_and_its_settings_are_stored() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let store = crate::state::Store::open_unlocked(&state);
        let remote = std::sync::Arc::new(Memory::default());
        let mut background = Background::default();
        assert!(background.poll().is_none());
        let (job, shared) = (job(home.path(), "[]"), remote.clone());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        assert!(background.start(move || {
            wait.recv().ok();
            run_with(job, settings(1), &*shared).map(Some)
        }));
        // A second one does not start while the first is running.
        assert!(!background.start(|| panic!("two backups ran at once")));
        assert!(background.poll().is_none());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let result = loop {
            if let Some(result) = background.poll() {
                break result;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the backup never ended"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(!store.has_backup());
        let notice = finish(&store, result).unwrap();
        assert!(notice.contains("Backup created with 2 files"), "{notice}");
        assert!(store.has_backup(), "the settings were not stored");
        assert!(
            background.start(|| Ok(None)),
            "the next backup could not start"
        );

        // A failure is a notice too, and no configured backup is silence.
        let failed = finish(&store, Err(anyhow::anyhow!("no route to host"))).unwrap();
        assert!(failed.contains("no route to host"), "{failed}");
        assert!(finish(&store, Ok(None)).is_none());
    }

    #[test]
    fn what_a_person_enters_is_checked_before_it_is_used() {
        assert!(check_account(&account("laptop")).is_ok());
        let broken: [fn(&mut Account); 8] = [
            |a| a.endpoint = "http://s3.example.com".into(),
            |a| a.bucket = String::new(),
            |a| a.bucket = "a/b".into(),
            |a| a.object = "/leading".into(),
            |a| a.object = "new\nline".into(),
            |a| a.access_key_id = String::new(),
            |a| a.secret_access_key = Zeroizing::new(String::new()),
            |a| a.label = "x".repeat(81),
        ];
        for breakage in broken {
            let mut account = account("laptop");
            breakage(&mut account);
            assert!(check_account(&account).is_err());
        }
    }
}
