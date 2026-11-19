//! The backup object: one file that holds every installation's snapshots.
//!
//! ```text
//! magic | u32 len | header JSON | sealed( zstd( u32 len | manifest JSON | blobs ) )
//! ```
//!
//! The header is public: it names the backup and carries one password slot
//! per enrolled password, each wrapping the same backup key. The body is
//! sealed under that key and authenticates the header, so nobody without a
//! password can add, remove or alter a slot without closing the body.
//!
//! Inside the body, file contents are stored once per distinct content: a
//! key that two installations share, or that did not change between
//! snapshots, costs nothing extra. Everything read from the object is
//! bounded before it is allocated, because the object comes from storage
//! that may be hostile.

use crate::{
    i18n,
    vault::{self, Key, Slot, hex},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"ASSHBAK\x01";
const BACKUP_ID: usize = 16;
/// The largest object that is downloaded or parsed.
pub const OBJECT_LIMIT: usize = 64 * 1024 * 1024;
/// The header is parsed before anything authenticates it.
const HEADER_LIMIT: usize = 64 * 1024;
/// The most the body may expand to when decompressed.
const BODY_LIMIT: u64 = 64 * 1024 * 1024;
/// How many snapshots each installation keeps; older ones are dropped.
pub const KEEP_SNAPSHOTS: usize = 20;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(with = "hex")]
    backup_id: Vec<u8>,
    /// Counts re-keyings: a higher epoch means older keys no longer open it.
    epoch: u64,
    slots: Vec<Slot>,
}

/// What the backup holds, readable only after the body is opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Counts writes. An object with a lower number than one already seen
    /// is an old copy put back.
    pub generation: u64,
    /// By installation id, in hexadecimal.
    pub installations: BTreeMap<String, Installation>,
    blobs: Vec<BlobRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub label: String,
    /// Oldest first.
    pub snapshots: Vec<Snapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Seconds since the Unix epoch.
    pub time: u64,
    pub files: Vec<FileRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRef {
    pub path: String,
    pub mode: u32,
    #[serde(with = "hex")]
    pub sha256: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlobRef {
    #[serde(with = "hex")]
    sha256: Vec<u8>,
    len: u64,
}

/// One file to back up: where it belongs, its permissions and its content.
pub struct Entry {
    pub path: String,
    pub mode: u32,
    pub bytes: Zeroizing<Vec<u8>>,
}

/// The opened body: the manifest and every distinct file content.
#[derive(Default)]
pub struct Contents {
    pub manifest: Manifest,
    blobs: BTreeMap<Vec<u8>, Zeroizing<Vec<u8>>>,
}

impl Snapshot {
    /// Identifies the set of files regardless of when it was taken.
    pub fn digest(&self) -> [u8; 32] {
        digest(self.files.iter())
    }
}

/// The digest [`Snapshot::digest`] would give for these entries.
pub fn digest_of(entries: &[Entry]) -> [u8; 32] {
    let files: Vec<FileRef> = entries.iter().map(file_ref).collect();
    digest(files.iter())
}

fn digest<'a>(files: impl Iterator<Item = &'a FileRef>) -> [u8; 32] {
    let sorted: BTreeSet<&FileRef> = files.collect();
    let mut bytes = Vec::new();
    for file in sorted {
        bytes.extend_from_slice(&(file.path.len() as u64).to_le_bytes());
        bytes.extend_from_slice(file.path.as_bytes());
        bytes.extend_from_slice(&file.mode.to_le_bytes());
        bytes.extend_from_slice(&file.sha256);
    }
    vault::sha256(&bytes)
}

fn file_ref(entry: &Entry) -> FileRef {
    FileRef {
        path: entry.path.clone(),
        mode: entry.mode,
        sha256: vault::sha256(&entry.bytes).to_vec(),
    }
}

impl Contents {
    /// Records `entries` as the newest snapshot of `installation`, drops
    /// its snapshots beyond [`KEEP_SNAPSHOTS`], and forgets contents no
    /// snapshot refers to any more.
    pub fn add_snapshot(&mut self, installation: &str, label: &str, time: u64, entries: &[Entry]) {
        let mut files: Vec<FileRef> = entries.iter().map(file_ref).collect();
        files.sort();
        for (entry, file) in entries.iter().zip(entries.iter().map(file_ref)) {
            self.blobs
                .entry(file.sha256)
                .or_insert_with(|| entry.bytes.clone());
        }
        let record = self
            .manifest
            .installations
            .entry(installation.to_string())
            .or_default();
        record.label = label.to_string();
        record.snapshots.push(Snapshot { time, files });
        let excess = record.snapshots.len().saturating_sub(KEEP_SNAPSHOTS);
        record.snapshots.drain(..excess);
        self.forget_unused();
    }

    /// Drops the oldest snapshots of `installation`, keeping at least the
    /// newest, until the body fits what a reader accepts. History gives way
    /// before the backup becomes one that cannot be opened again.
    pub fn fit(&mut self, installation: &str) {
        while self.encoded_len() > BODY_LIMIT {
            let Some(record) = self.manifest.installations.get_mut(installation) else {
                return;
            };
            if record.snapshots.len() <= 1 {
                return;
            }
            record.snapshots.remove(0);
            self.forget_unused();
        }
    }

    /// An upper bound of what [`Contents::encode`] produces.
    fn encoded_len(&self) -> u64 {
        let blobs: u64 = self.blobs.values().map(|bytes| bytes.len() as u64).sum();
        let files: u64 = self
            .manifest
            .installations
            .values()
            .flat_map(|installation| &installation.snapshots)
            .map(|snapshot| {
                64 + snapshot
                    .files
                    .iter()
                    .map(|file| file.path.len() as u64 + 128)
                    .sum::<u64>()
            })
            .sum();
        blobs + files + self.blobs.len() as u64 * 128 + 4096
    }

    fn forget_unused(&mut self) {
        let used: BTreeSet<&Vec<u8>> = self
            .manifest
            .installations
            .values()
            .flat_map(|installation| &installation.snapshots)
            .flat_map(|snapshot| &snapshot.files)
            .map(|file| &file.sha256)
            .collect();
        self.blobs.retain(|sha256, _| used.contains(sha256));
    }

    /// The digest of the newest snapshot of `installation`, if it has one.
    pub fn latest_digest(&self, installation: &str) -> Option<[u8; 32]> {
        let snapshots = &self.manifest.installations.get(installation)?.snapshots;
        snapshots.last().map(Snapshot::digest)
    }

    /// The content `file` refers to.
    pub fn content(&self, file: &FileRef) -> Option<&[u8]> {
        self.blobs.get(&file.sha256).map(|bytes| bytes.as_slice())
    }

    fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut manifest = self.manifest.clone();
        manifest.blobs = self
            .blobs
            .iter()
            .map(|(sha256, bytes)| BlobRef {
                sha256: sha256.clone(),
                len: bytes.len() as u64,
            })
            .collect();
        let json = serde_json::to_vec(&manifest)?;
        let mut payload = Zeroizing::new(Vec::new());
        payload.extend_from_slice(&(json.len() as u32).to_le_bytes());
        payload.extend_from_slice(&json);
        for bytes in self.blobs.values() {
            payload.extend_from_slice(bytes);
        }
        Ok(payload)
    }

    /// Rebuilds the contents from an authenticated payload. Authentication
    /// proves a key holder wrote it, not that it is well formed, so every
    /// length, path and reference is still checked.
    fn decode(payload: &[u8]) -> Result<Contents> {
        let damaged = || anyhow::anyhow!(i18n::t().backup.damaged);
        let (length, rest) = payload.split_first_chunk::<4>().ok_or_else(damaged)?;
        let length = u32::from_le_bytes(*length) as usize;
        if rest.len() < length {
            return Err(damaged());
        }
        let (json, mut rest) = rest.split_at(length);
        let mut manifest: Manifest = serde_json::from_slice(json).map_err(|_| damaged())?;
        let mut blobs = BTreeMap::new();
        for blob in std::mem::take(&mut manifest.blobs) {
            let length = usize::try_from(blob.len).map_err(|_| damaged())?;
            if rest.len() < length {
                return Err(damaged());
            }
            let (bytes, tail) = rest.split_at(length);
            rest = tail;
            if vault::sha256(bytes).as_slice() != blob.sha256 {
                return Err(damaged());
            }
            blobs.insert(blob.sha256, Zeroizing::new(bytes.to_vec()));
        }
        if !rest.is_empty() {
            return Err(damaged());
        }
        for file in manifest
            .installations
            .values()
            .flat_map(|installation| &installation.snapshots)
            .flat_map(|snapshot| &snapshot.files)
        {
            if !valid_path(&file.path) || !blobs.contains_key(&file.sha256) {
                return Err(damaged());
            }
        }
        Ok(Contents { manifest, blobs })
    }
}

/// A stored path is `~/…` (under the home directory), `/…` (absolute) or
/// `assh/…` (assh's own data), made only of ordinary components: nothing
/// that could climb out of the directory a restore writes into.
pub fn valid_path(path: &str) -> bool {
    let rest = ["~/", "assh/", "/"]
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix));
    rest.is_some_and(|rest| {
        !rest.is_empty()
            && path.len() <= 4096
            && !path.chars().any(char::is_control)
            && rest
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
    })
}

#[derive(Clone)]
pub struct Archive {
    /// Kept byte for byte: the body authenticates exactly these bytes.
    header_json: Vec<u8>,
    header: Header,
    sealed: Vec<u8>,
}

/// A fresh identifier for a new backup.
pub fn new_backup_id() -> Result<Vec<u8>> {
    vault::random_bytes(BACKUP_ID)
}

/// What a slot of the backup named `backup_id` is bound to.
pub fn slot_context(backup_id: &[u8]) -> Vec<u8> {
    let mut context = b"assh/v1/backup-slot".to_vec();
    context.extend_from_slice(backup_id);
    context
}

impl Archive {
    /// Seals `contents` under `key` with the given slots.
    pub fn seal(
        backup_id: &[u8],
        epoch: u64,
        slots: Vec<Slot>,
        key: &Key,
        contents: &Contents,
    ) -> Result<Archive> {
        if backup_id.len() != BACKUP_ID || slots.is_empty() {
            bail!(i18n::t().backup.damaged);
        }
        vault::validate_slots(&slots)?;
        let header = Header {
            backup_id: backup_id.to_vec(),
            epoch,
            slots,
        };
        let header_json = serde_json::to_vec(&header)?;
        // What is written must be what a reader accepts: an object past a
        // limit, or with a path a restore refuses, would replace a backup
        // that opens with one that never opens again.
        let paths_valid = contents
            .manifest
            .installations
            .values()
            .flat_map(|installation| &installation.snapshots)
            .flat_map(|snapshot| &snapshot.files)
            .all(|file| valid_path(&file.path));
        let payload = contents.encode()?;
        if !paths_valid || header_json.len() > HEADER_LIMIT || payload.len() as u64 > BODY_LIMIT {
            bail!(i18n::t().backup.too_large);
        }
        let compressed = Zeroizing::new(
            zstd::bulk::compress(&payload, 19).context(i18n::t().backup.compress_failed)?,
        );
        let sealed = key.seal(&aad(&header, &header_json), &compressed)?;
        if MAGIC.len() + 4 + header_json.len() + sealed.len() > OBJECT_LIMIT {
            bail!(i18n::t().backup.too_large);
        }
        Ok(Archive {
            header_json,
            header,
            sealed,
        })
    }

    pub fn parse(bytes: &[u8]) -> Result<Archive> {
        let damaged = || anyhow::anyhow!(i18n::t().backup.damaged);
        if bytes.len() > OBJECT_LIMIT {
            return Err(damaged());
        }
        let rest = bytes.strip_prefix(MAGIC).ok_or_else(damaged)?;
        let (length, rest) = rest.split_first_chunk::<4>().ok_or_else(damaged)?;
        let length = u32::from_le_bytes(*length) as usize;
        if length > HEADER_LIMIT || rest.len() < length {
            return Err(damaged());
        }
        let (header_json, sealed) = rest.split_at(length);
        let header: Header = serde_json::from_slice(header_json).map_err(|_| damaged())?;
        if header.backup_id.len() != BACKUP_ID || header.slots.is_empty() {
            return Err(damaged());
        }
        vault::validate_slots(&header.slots)?;
        Ok(Archive {
            header_json: header_json.to_vec(),
            header,
            sealed: sealed.to_vec(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        // The header is bounded when it is built and when it is parsed.
        bytes.extend_from_slice(&(self.header_json.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&self.header_json);
        bytes.extend_from_slice(&self.sealed);
        bytes
    }

    pub fn backup_id(&self) -> &[u8] {
        &self.header.backup_id
    }
    pub fn epoch(&self) -> u64 {
        self.header.epoch
    }
    pub fn slots(&self) -> &[Slot] {
        &self.header.slots
    }

    /// The backup key, when `password` is one of the enrolled ones. Tries
    /// every slot, one Argon2id derivation each: call it off the runtime.
    pub fn unlock(&self, password: &str) -> Result<Option<Key>> {
        let context = slot_context(&self.header.backup_id);
        Ok(vault::open_any(&self.header.slots, password, &context)?.map(|(_, key)| key))
    }

    /// The contents, or `None` when `key` is not this backup's key or the
    /// object was altered. An error means a key holder wrote it malformed.
    pub fn open(&self, key: &Key) -> Result<Option<Contents>> {
        let Some(compressed) = key.open(&aad(&self.header, &self.header_json), &self.sealed) else {
            return Ok(None);
        };
        let mut payload = Zeroizing::new(Vec::new());
        let read = zstd::stream::read::Decoder::new(compressed.as_slice())
            .and_then(|decoder| decoder.take(BODY_LIMIT + 1).read_to_end(&mut payload));
        if read.is_err() || payload.len() as u64 > BODY_LIMIT {
            bail!(i18n::t().backup.damaged);
        }
        Contents::decode(&payload).map(Some)
    }
}

fn aad(header: &Header, header_json: &[u8]) -> Vec<u8> {
    let mut aad = b"assh/v1/backup".to_vec();
    aad.extend_from_slice(&header.backup_id);
    aad.extend_from_slice(&vault::sha256(header_json));
    aad
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(path: &str, bytes: &[u8]) -> Entry {
        Entry {
            path: path.into(),
            mode: 0o600,
            bytes: Zeroizing::new(bytes.to_vec()),
        }
    }
    /// A slot that no password opens, for tests that are not about slots:
    /// wrapping a real one costs a full derivation.
    pub fn dummy_slot(marker: u8) -> Slot {
        serde_json::from_value(serde_json::json!({
            "id": hex::encode(&[marker; 8]),
            "kdf": {"memory_kib": 131072, "passes": 3, "lanes": 1},
            "salt": hex::encode(&[marker; 16]),
            "sealed": hex::encode(&[marker; 72]),
        }))
        .unwrap()
    }
    fn sealed(key: &Key, contents: &Contents) -> Archive {
        Archive::seal(&[7; 16], 0, vec![dummy_slot(1)], key, contents).unwrap()
    }

    #[test]
    fn contents_survive_sealing_and_the_object_shows_none_of_them() {
        let key = Key::random().unwrap();
        let mut contents = Contents::default();
        contents.manifest.generation = 3;
        let private_key = b"-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n";
        contents.add_snapshot(
            "0a0b",
            "laptop",
            1_700_000_000,
            &[
                entry("~/.ssh/id_ed25519", private_key),
                entry("~/.ssh/config", b"Host prod-database\n  User deploy\n"),
            ],
        );
        let bytes = sealed(&key, &contents).to_bytes();
        for secret in [
            &b"OPENSSH"[..],
            b"prod-database",
            b"id_ed25519",
            b"laptop",
            b".ssh",
        ] {
            assert!(
                !bytes.windows(secret.len()).any(|window| window == secret),
                "{:?} is readable",
                String::from_utf8_lossy(secret)
            );
        }
        let archive = Archive::parse(&bytes).unwrap();
        assert_eq!(archive.backup_id(), [7; 16]);
        let opened = archive.open(&key).unwrap().unwrap();
        assert_eq!(opened.manifest, contents.manifest);
        let snapshot = &opened.manifest.installations["0a0b"].snapshots[0];
        let file = snapshot
            .files
            .iter()
            .find(|file| file.path == "~/.ssh/id_ed25519")
            .unwrap();
        assert_eq!(opened.content(file).unwrap(), private_key);
        assert_eq!(file.mode, 0o600);
        assert!(archive.open(&Key::random().unwrap()).unwrap().is_none());
    }

    #[test]
    fn identical_content_is_stored_once_across_snapshots_and_installations() {
        let key = Key::random().unwrap();
        // Incompressible content, so sizes compare what is stored.
        let big = vault::random_bytes(200_000).unwrap();
        let mut contents = Contents::default();
        contents.add_snapshot("aa", "laptop", 1, &[entry("~/.ssh/id_rsa", &big)]);
        let one = sealed(&key, &contents).to_bytes().len();
        for time in 2..10 {
            contents.add_snapshot(
                "aa",
                "laptop",
                time,
                &[
                    entry("~/.ssh/id_rsa", &big),
                    entry("assh/sessions.json", format!("[{time}]").as_bytes()),
                ],
            );
        }
        contents.add_snapshot("bb", "desktop", 10, &[entry("~/keys/copy_of_id_rsa", &big)]);
        let many = sealed(&key, &contents).to_bytes().len();
        assert!(
            many < one + 4096,
            "ten snapshots of one key took {many} bytes, one took {one}"
        );
        assert_eq!(contents.blobs.len(), 9);
    }

    #[test]
    fn text_is_compressed_before_it_is_sealed() {
        let key = Key::random().unwrap();
        let config = "Host server\n  User deploy\n  IdentityFile ~/.ssh/id_ed25519\n".repeat(400);
        let mut contents = Contents::default();
        contents.add_snapshot(
            "aa",
            "laptop",
            1,
            &[entry("~/.ssh/config", config.as_bytes())],
        );
        let size = sealed(&key, &contents).to_bytes().len();
        assert!(size < config.len() / 10, "{size} of {}", config.len());
    }

    #[test]
    fn old_snapshots_and_the_contents_only_they_used_are_dropped() {
        let mut contents = Contents::default();
        for time in 0..(KEEP_SNAPSHOTS as u64 + 5) {
            contents.add_snapshot(
                "aa",
                "laptop",
                time,
                &[entry(
                    "assh/sessions.json",
                    format!("tab {time}").as_bytes(),
                )],
            );
        }
        let snapshots = &contents.manifest.installations["aa"].snapshots;
        assert_eq!(snapshots.len(), KEEP_SNAPSHOTS);
        assert_eq!(snapshots[0].time, 5);
        assert_eq!(snapshots.last().unwrap().time, KEEP_SNAPSHOTS as u64 + 4);
        assert_eq!(contents.blobs.len(), KEEP_SNAPSHOTS);
        // Another installation's history is untouched by this one's churn.
        contents.add_snapshot("bb", "desktop", 1, &[entry("~/.ssh/config", b"Host x\n")]);
        contents.add_snapshot("aa", "laptop", 99, &[]);
        assert_eq!(contents.manifest.installations["bb"].snapshots.len(), 1);
        assert_eq!(contents.blobs.len(), KEEP_SNAPSHOTS);
    }

    #[test]
    fn nothing_is_sealed_that_a_reader_would_refuse() {
        let key = Key::random().unwrap();
        // A path a restore rejects.
        let mut contents = Contents::default();
        contents.add_snapshot("aa", "laptop", 1, &[entry("~/../outside", b"x")]);
        assert!(Archive::seal(&[7; 16], 0, vec![dummy_slot(1)], &key, &contents).is_err());
        // More than the body may hold, spread over several installations so
        // that no single one can make room.
        let mut contents = Contents::default();
        for installation in ["aa", "bb", "cc", "dd", "ee"] {
            let big = vault::random_bytes(15 * 1024 * 1024).unwrap();
            contents.add_snapshot(installation, "x", 1, &[entry("~/big", &big)]);
            contents.fit(installation);
        }
        assert!(contents.encoded_len() > BODY_LIMIT);
        let error = Archive::seal(&[7; 16], 0, vec![dummy_slot(1)], &key, &contents)
            .err()
            .unwrap();
        assert_eq!(error.to_string(), i18n::t().backup.too_large);
    }

    #[test]
    fn history_gives_way_before_the_backup_outgrows_its_limit() {
        let mut contents = Contents::default();
        for time in 1..=6 {
            let big = vault::random_bytes(15 * 1024 * 1024).unwrap();
            contents.add_snapshot("aa", "laptop", time, &[entry("~/big", &big)]);
            contents.fit("aa");
            assert!(
                contents.encoded_len() <= BODY_LIMIT,
                "after snapshot {time}"
            );
        }
        let snapshots = &contents.manifest.installations["aa"].snapshots;
        // The newest are the ones kept, and their contents with them.
        assert_eq!(snapshots.last().unwrap().time, 6);
        assert_eq!(snapshots.len(), 4);
        assert_eq!(contents.blobs.len(), 4);
        // The estimate never falls short of the real size.
        assert!(contents.encode().unwrap().len() as u64 <= contents.encoded_len());
        // One snapshot alone too large stays: there is nothing older to drop.
        let mut lone = Contents::default();
        lone.add_snapshot("aa", "laptop", 1, &[entry("~/a", b"x")]);
        lone.fit("aa");
        lone.fit("unknown");
        assert_eq!(lone.manifest.installations["aa"].snapshots.len(), 1);
    }

    #[test]
    fn a_snapshot_is_recognised_by_its_files_not_by_its_time_or_order() {
        let first = [entry("~/a", b"1"), entry("~/b", b"2")];
        let reordered = [entry("~/b", b"2"), entry("~/a", b"1")];
        assert_eq!(digest_of(&first), digest_of(&reordered));
        let mut contents = Contents::default();
        contents.add_snapshot("aa", "laptop", 5, &first);
        assert_eq!(contents.latest_digest("aa"), Some(digest_of(&reordered)));
        assert_eq!(contents.latest_digest("bb"), None);
        for changed in [
            [entry("~/a", b"1"), entry("~/b", b"3")],
            [entry("~/a", b"1"), entry("~/c", b"2")],
        ] {
            assert_ne!(digest_of(&first), digest_of(&changed));
        }
        let mut other_mode = [entry("~/a", b"1"), entry("~/b", b"2")];
        other_mode[0].mode = 0o644;
        assert_ne!(digest_of(&first), digest_of(&other_mode));
        // Names and contents cannot be shifted into one another.
        assert_ne!(
            digest_of(&[entry("~/ab", b"c")]),
            digest_of(&[entry("~/a", b"bc")])
        );
    }

    #[test]
    fn every_altered_byte_of_the_object_is_noticed() {
        let key = Key::random().unwrap();
        let mut contents = Contents::default();
        contents.add_snapshot("aa", "laptop", 1, &[entry("~/.ssh/config", b"Host x\n")]);
        let bytes = sealed(&key, &contents).to_bytes();
        for index in 0..bytes.len() {
            let mut altered = bytes.clone();
            altered[index] ^= 1;
            let opened = Archive::parse(&altered).and_then(|archive| archive.open(&key));
            assert!(
                !matches!(opened, Ok(Some(_))),
                "byte {index} changed unnoticed"
            );
        }
        assert!(
            Archive::parse(&bytes[..bytes.len() - 1])
                .and_then(|archive| archive.open(&key))
                .is_ok_and(|opened| opened.is_none())
        );
    }

    #[test]
    fn slots_cannot_be_added_removed_or_swapped_without_the_key() {
        let key = Key::random().unwrap();
        let contents = Contents::default();
        let archive = Archive::seal(
            &[7; 16],
            0,
            vec![dummy_slot(1), dummy_slot(2)],
            &key,
            &contents,
        )
        .unwrap();
        for slots in [
            vec![dummy_slot(1)],
            vec![dummy_slot(1), dummy_slot(2), dummy_slot(3)],
            vec![dummy_slot(2), dummy_slot(1)],
            vec![dummy_slot(1), dummy_slot(9)],
        ] {
            let mut forged = archive.clone();
            forged.header.slots = slots;
            forged.header_json = serde_json::to_vec(&forged.header).unwrap();
            let parsed = Archive::parse(&forged.to_bytes()).unwrap();
            assert!(parsed.open(&key).unwrap().is_none());
        }
        // The epoch and the identifier are authenticated as well.
        let mut forged = archive.clone();
        forged.header.epoch = 5;
        forged.header_json = serde_json::to_vec(&forged.header).unwrap();
        assert!(forged.open(&key).unwrap().is_none());
        // Legitimately resealed with another slot list, it opens again.
        let resealed = Archive::seal(&[7; 16], 0, vec![dummy_slot(1)], &key, &contents).unwrap();
        assert!(resealed.open(&key).unwrap().is_some());
    }

    #[test]
    fn hostile_objects_are_refused_without_large_allocations() {
        let key = Key::random().unwrap();
        for bytes in [
            &b""[..],
            b"ASSHBAK",
            b"ASSHBAK\x02\0\0\0\0",
            b"ASSHBAK\x01\xff\xff\xff\xff",
            b"ASSHBAK\x01\x02\0\0\0{}",
        ] {
            assert!(Archive::parse(bytes).is_err(), "{bytes:?}");
        }
        // A header that claims more slots than allowed, or none.
        for slots in [vec![], vec![dummy_slot(1); vault::MAX_SLOTS + 1]] {
            let header = serde_json::json!({
                "backup_id": hex::encode(&[7; 16]), "epoch": 0, "slots": slots,
            });
            let json = serde_json::to_vec(&header).unwrap();
            let mut bytes = MAGIC.to_vec();
            bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&json);
            assert!(Archive::parse(&bytes).is_err());
        }
        // A body that decompresses past the limit: sealed with the real key,
        // as a key holder gone wrong could, and still refused.
        let header = Header {
            backup_id: vec![7; 16],
            epoch: 0,
            slots: vec![dummy_slot(1)],
        };
        let header_json = serde_json::to_vec(&header).unwrap();
        let bomb = zstd::bulk::compress(&vec![0; BODY_LIMIT as usize + 1], 3).unwrap();
        assert!(bomb.len() < 64 * 1024);
        let archive = Archive {
            sealed: key.seal(&aad(&header, &header_json), &bomb).unwrap(),
            header_json,
            header,
        };
        assert!(archive.open(&key).is_err());
    }

    #[test]
    fn a_malformed_payload_from_a_key_holder_is_still_refused() {
        let good = {
            let mut contents = Contents::default();
            contents.add_snapshot("aa", "laptop", 1, &[entry("~/.ssh/config", b"Host x\n")]);
            contents.encode().unwrap()
        };
        assert!(Contents::decode(&good).is_ok());
        assert!(Contents::decode(&good[..good.len() - 1]).is_err());
        let mut trailing = good.to_vec();
        trailing.push(0);
        assert!(Contents::decode(&trailing).is_err());
        let mut altered = good.to_vec();
        *altered.last_mut().unwrap() ^= 1;
        assert!(
            Contents::decode(&altered).is_err(),
            "content hash unchecked"
        );
        assert!(Contents::decode(&[]).is_err());
        assert!(Contents::decode(&u32::MAX.to_le_bytes()).is_err());

        let payload = |manifest: serde_json::Value, blobs: &[u8]| {
            let json = serde_json::to_vec(&manifest).unwrap();
            let mut payload = (json.len() as u32).to_le_bytes().to_vec();
            payload.extend_from_slice(&json);
            payload.extend_from_slice(blobs);
            payload
        };
        let sha = hex::encode(&vault::sha256(b"x"));
        let manifest = |path: &str, len: u64| {
            serde_json::json!({
                "generation": 1,
                "installations": {"aa": {"label": "l", "snapshots": [
                    {"time": 1, "files": [{"path": path, "mode": 384, "sha256": sha}]}
                ]}},
                "blobs": [{"sha256": sha, "len": len}],
            })
        };
        assert!(Contents::decode(&payload(manifest("~/ok", 1), b"x")).is_ok());
        // A length past the end, a path that climbs, a file without content.
        assert!(Contents::decode(&payload(manifest("~/ok", u64::MAX), b"x")).is_err());
        assert!(Contents::decode(&payload(manifest("~/../etc/passwd", 1), b"x")).is_err());
        let mut orphan = manifest("~/ok", 1);
        orphan["blobs"] = serde_json::json!([]);
        assert!(Contents::decode(&payload(orphan, b"")).is_err());
    }

    #[test]
    fn stored_paths_cannot_leave_the_directory_they_are_restored_into() {
        for path in [
            "~/.ssh/id_ed25519",
            "~/a",
            "/etc/ssh/ssh_config",
            "assh/sessions.json",
            "~/dir with spaces/ação",
        ] {
            assert!(valid_path(path), "{path}");
        }
        for path in [
            "",
            "~",
            "~/",
            "/",
            "relative/path",
            "~/../x",
            "~/a/../../x",
            "~/a/./b",
            "~/a//b",
            "/a/..",
            "assh/../x",
            "~user/x",
            "~/a\nb",
            "~/a\0b",
            "..",
        ] {
            assert!(!valid_path(path), "{path:?}");
        }
        assert!(!valid_path(&format!("~/{}", "a".repeat(5000))));
    }
}
