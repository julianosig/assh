//! The vault file: everything this installation keeps secret, in one file,
//! so that every change is a single atomic replacement.
//!
//! ```text
//! magic | u32 len | header JSON | u32 len | sealed state | u32 len | sealed remote
//! ```
//!
//! The header names the vault and holds the password slots; it is public.
//! Both sections always exist: "nothing saved yet" is an empty message that
//! was sealed like any other, so a section cannot be cut out of the file
//! and pass for an empty one.
//! The two sections are sealed under different subkeys of the local key:
//! `state` (saved tabs and tunnels) under a key the running process keeps,
//! and `remote` (backup settings, credentials and the backup key) under one
//! it holds only while a backup runs. Both authenticate the header, so a
//! slot cannot be added, removed or altered without closing the sections.

use super::{Key, Slot, hex, open_any, random_bytes, sha256, validate_slots};
use crate::i18n;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"ASSHVLT\x01";
const VAULT_ID: usize = 16;
/// The header is parsed before anything authenticates it.
const HEADER_LIMIT: usize = 64 * 1024;
/// The largest vault file that is read at all.
pub const FILE_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(with = "hex")]
    vault_id: Vec<u8>,
    slots: Vec<Slot>,
}

#[derive(Clone)]
pub struct VaultFile {
    /// Kept byte for byte: the sections authenticate exactly these bytes.
    header_json: Vec<u8>,
    header: Header,
    state: Vec<u8>,
    remote: Vec<u8>,
}

impl VaultFile {
    /// A new vault with a fresh local key under `password`, holding no data
    /// yet. Runs Argon2id: call it off the async runtime.
    pub fn create(password: &str) -> Result<(VaultFile, Key)> {
        let local = Key::random()?;
        let vault_id = random_bytes(VAULT_ID)?;
        let slot = Slot::wrap(password, &local, &slot_context(&vault_id))?;
        let header = Header {
            vault_id,
            slots: vec![slot],
        };
        let mut vault = VaultFile {
            header_json: serde_json::to_vec(&header)?,
            header,
            state: vec![],
            remote: vec![],
        };
        vault.seal_state(&vault.state_key(&local), &[])?;
        vault.seal_remote(&vault.remote_key(&local), &[])?;
        Ok((vault, local))
    }

    pub fn parse(bytes: &[u8]) -> Result<VaultFile> {
        let damaged = || anyhow::anyhow!(i18n::t().msg.vault_damaged);
        let mut rest = bytes.strip_prefix(MAGIC).ok_or_else(damaged)?;
        let header_json = take_section(&mut rest).ok_or_else(damaged)?;
        if header_json.len() > HEADER_LIMIT {
            return Err(damaged());
        }
        let header: Header = serde_json::from_slice(header_json).map_err(|_| damaged())?;
        if header.vault_id.len() != VAULT_ID || header.slots.is_empty() {
            return Err(damaged());
        }
        validate_slots(&header.slots)?;
        let state = take_section(&mut rest).ok_or_else(damaged)?;
        let remote = take_section(&mut rest).ok_or_else(damaged)?;
        if !rest.is_empty() {
            return Err(damaged());
        }
        Ok(VaultFile {
            header_json: header_json.to_vec(),
            header,
            state: state.to_vec(),
            remote: remote.to_vec(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for section in [&self.header_json, &self.state, &self.remote] {
            // Sections are built here and stay far below 4 GiB.
            bytes.extend_from_slice(&(section.len() as u32).to_le_bytes());
            bytes.extend_from_slice(section);
        }
        bytes
    }

    /// The local key, or `None` when `password` is not this vault's. Runs
    /// Argon2id: call it off the async runtime.
    pub fn unlock(&self, password: &str) -> Result<Option<Key>> {
        let context = slot_context(&self.header.vault_id);
        Ok(open_any(&self.header.slots, password, &context)?.map(|(_, key)| key))
    }

    /// The key of the `state` section; the only one a running process keeps.
    pub fn state_key(&self, local: &Key) -> Key {
        local.derive(&self.header.vault_id, "assh/v1/state")
    }

    /// The key of the `remote` section.
    pub fn remote_key(&self, local: &Key) -> Key {
        local.derive(&self.header.vault_id, "assh/v1/remote")
    }

    /// The saved state, or `None` for a vault that holds none yet.
    pub fn open_state(&self, state_key: &Key) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.open(state_key, "state", &self.state)
    }

    pub fn seal_state(&mut self, state_key: &Key, plaintext: &[u8]) -> Result<()> {
        self.state = state_key.seal(&self.aad("state"), plaintext)?;
        Ok(())
    }

    /// The backup settings, or `None` when no backup is configured.
    pub fn open_remote(&self, remote_key: &Key) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.open(remote_key, "remote", &self.remote)
    }

    pub fn seal_remote(&mut self, remote_key: &Key, plaintext: &[u8]) -> Result<()> {
        self.remote = self.sealed_remote(remote_key, plaintext)?;
        Ok(())
    }

    /// A `remote` section for this vault, sealed but not installed: what a
    /// backup job hands back to the store that owns the file.
    pub fn sealed_remote(&self, remote_key: &Key, plaintext: &[u8]) -> Result<Vec<u8>> {
        remote_key.seal(&self.aad("remote"), plaintext)
    }

    /// Whether the `remote` section holds anything, judged by its size
    /// alone: an empty message seals to a nonce and a tag. Only a hint for
    /// the interface; opening the section is what decides.
    pub fn has_remote(&self) -> bool {
        self.remote.len() > super::NONCE + super::TAG
    }

    /// Installs a `remote` section that [`VaultFile::sealed_remote`] made
    /// for this same vault.
    pub fn set_sealed_remote(&mut self, sealed: Vec<u8>) {
        self.remote = sealed;
    }

    /// The same data under a new local key and a new password: what a
    /// password change writes. A copy of the old file and the old password
    /// open nothing saved afterwards. Runs Argon2id.
    pub fn rekeyed(&self, local: &Key, password: &str) -> Result<(VaultFile, Key)> {
        let state = self.open_state(&self.state_key(local))?;
        let remote = self.open_remote(&self.remote_key(local))?;
        let (mut vault, new_local) = VaultFile::create(password)?;
        if let Some(state) = state {
            vault.seal_state(&vault.state_key(&new_local), &state)?;
        }
        if let Some(remote) = remote {
            vault.seal_remote(&vault.remote_key(&new_local), &remote)?;
        }
        Ok((vault, new_local))
    }

    /// The content of a section, `None` when it was sealed empty. A section
    /// that is missing, altered or under another key is an error.
    fn open(&self, key: &Key, label: &str, sealed: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let content = key
            .open(&self.aad(label), sealed)
            .context(i18n::t().msg.vault_damaged)?;
        Ok((!content.is_empty()).then_some(content))
    }

    fn aad(&self, label: &str) -> Vec<u8> {
        let mut aad = format!("assh/v1/{label}").into_bytes();
        aad.extend_from_slice(&self.header.vault_id);
        aad.extend_from_slice(&sha256(&self.header_json));
        aad
    }
}

fn slot_context(vault_id: &[u8]) -> Vec<u8> {
    let mut context = b"assh/v1/local-slot".to_vec();
    context.extend_from_slice(vault_id);
    context
}

/// Splits one length-prefixed section off the front of `rest`.
fn take_section<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (length, tail) = rest.split_first_chunk::<4>()?;
    let length = u32::from_le_bytes(*length) as usize;
    if tail.len() < length {
        return None;
    }
    let (section, tail) = tail.split_at(length);
    *rest = tail;
    Some(section)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "a long test password";

    fn vault_with_data() -> (VaultFile, Key) {
        let (mut vault, local) = VaultFile::create(PASSWORD).unwrap();
        vault
            .seal_state(&vault.state_key(&local), b"{\"tabs\":[\"prod\"]}")
            .unwrap();
        vault
            .seal_remote(&vault.remote_key(&local), b"{\"bucket\":\"b\"}")
            .unwrap();
        (vault, local)
    }

    #[test]
    fn a_vault_survives_its_file_form_and_opens_with_its_password() {
        let (vault, local) = vault_with_data();
        let bytes = vault.to_bytes();
        // Nothing sealed is readable in the file.
        for secret in [&b"prod"[..], b"bucket", local.expose()] {
            assert!(!bytes.windows(secret.len()).any(|window| window == secret));
        }
        let parsed = VaultFile::parse(&bytes).unwrap();
        assert!(parsed.unlock("not the password!").unwrap().is_none());
        let opened = parsed.unlock(PASSWORD).unwrap().unwrap();
        assert_eq!(opened.expose(), local.expose());
        assert_eq!(
            &**parsed
                .open_state(&parsed.state_key(&opened))
                .unwrap()
                .unwrap(),
            b"{\"tabs\":[\"prod\"]}"
        );
        assert_eq!(
            &**parsed
                .open_remote(&parsed.remote_key(&opened))
                .unwrap()
                .unwrap(),
            b"{\"bucket\":\"b\"}"
        );
    }

    #[test]
    fn the_state_key_cannot_open_the_remote_section() {
        let (vault, local) = vault_with_data();
        let state_key = vault.state_key(&local);
        assert!(vault.open_remote(&state_key).is_err());
        assert!(vault.open_state(&vault.remote_key(&local)).is_err());
    }

    #[test]
    fn empty_sections_mean_no_data_yet() {
        let (vault, local) = VaultFile::create(PASSWORD).unwrap();
        let parsed = VaultFile::parse(&vault.to_bytes()).unwrap();
        assert!(
            parsed
                .open_state(&parsed.state_key(&local))
                .unwrap()
                .is_none()
        );
        assert!(
            parsed
                .open_remote(&parsed.remote_key(&local))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn every_altered_byte_is_noticed() {
        let (vault, local) = vault_with_data();
        let bytes = vault.to_bytes();
        // Checking a password costs a full derivation, so the vault is
        // unlocked only when a change survives everything cheaper. Flipping
        // one bit of every byte covers the magic, each length, the header
        // and both sections.
        let mut survivors = 0;
        for index in 0..bytes.len() {
            let mut altered = bytes.clone();
            altered[index] ^= 1;
            let Ok(parsed) = VaultFile::parse(&altered) else {
                continue;
            };
            let state = parsed.open_state(&parsed.state_key(&local));
            let remote = parsed.open_remote(&parsed.remote_key(&local));
            if state.is_err() && remote.is_err() {
                continue;
            }
            // Only a change inside one section can leave the other intact.
            assert!(state.is_err() || remote.is_err(), "byte {index}");
            survivors += 1;
        }
        // Every byte of each section closed that section.
        assert_eq!(survivors, vault.state.len() + vault.remote.len());
    }

    #[test]
    fn a_section_cut_out_of_the_file_is_not_an_empty_section() {
        let (vault, local) = vault_with_data();
        // Whoever can write the file could otherwise make assh start with
        // no tabs, or stop backing up, without knowing the password.
        for strip_state in [true, false] {
            let mut stripped = vault.clone();
            if strip_state {
                stripped.state.clear();
            } else {
                stripped.remote.clear();
            }
            let parsed = VaultFile::parse(&stripped.to_bytes()).unwrap();
            let state = parsed.open_state(&parsed.state_key(&local));
            let remote = parsed.open_remote(&parsed.remote_key(&local));
            assert_eq!(state.is_err(), strip_state);
            assert_eq!(remote.is_err(), !strip_state);
            assert!(!parsed.has_remote() || strip_state);
        }
        // An empty section of one vault does not pass for the other's.
        let (empty, empty_local) = VaultFile::create(PASSWORD).unwrap();
        let mut swapped = vault.clone();
        swapped.remote = empty.remote.clone();
        assert!(swapped.open_remote(&swapped.remote_key(&local)).is_err());
        assert!(!empty.has_remote());
        assert!(vault.has_remote());
        assert!(
            empty
                .open_remote(&empty.remote_key(&empty_local))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_slot_added_or_removed_closes_the_sections() {
        let (vault, local) = vault_with_data();
        let mut header = vault.header.clone();
        let other = Key::random().unwrap();
        header
            .slots
            .push(Slot::wrap("an intruder's password", &other, b"x").unwrap());
        let mut forged = vault.clone();
        forged.header_json = serde_json::to_vec(&header).unwrap();
        forged.header = header;
        let parsed = VaultFile::parse(&forged.to_bytes()).unwrap();
        assert!(parsed.open_state(&parsed.state_key(&local)).is_err());
        assert!(parsed.open_remote(&parsed.remote_key(&local)).is_err());
    }

    #[test]
    fn truncated_oversized_and_foreign_files_are_refused() {
        let (vault, _) = vault_with_data();
        let bytes = vault.to_bytes();
        for length in [0, 4, MAGIC.len(), MAGIC.len() + 3, bytes.len() - 1] {
            assert!(VaultFile::parse(&bytes[..length]).is_err(), "{length}");
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(VaultFile::parse(&trailing).is_err());
        assert!(VaultFile::parse(b"[]").is_err());
        // A length that points past the end of the file allocates nothing.
        let mut lying = MAGIC.to_vec();
        lying.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(VaultFile::parse(&lying).is_err());
        // A header without slots could never be opened.
        let mut empty = vault.clone();
        empty.header.slots.clear();
        empty.header_json = serde_json::to_vec(&empty.header).unwrap();
        assert!(VaultFile::parse(&empty.to_bytes()).is_err());
    }

    #[test]
    fn changing_the_password_replaces_the_key_and_keeps_the_data() {
        let (vault, local) = vault_with_data();
        let (changed, new_local) = vault.rekeyed(&local, "another long password").unwrap();
        assert_ne!(new_local.expose(), local.expose());
        assert!(changed.unlock(PASSWORD).unwrap().is_none());
        let opened = changed.unlock("another long password").unwrap().unwrap();
        assert_eq!(
            &**changed
                .open_state(&changed.state_key(&opened))
                .unwrap()
                .unwrap(),
            b"{\"tabs\":[\"prod\"]}"
        );
        assert_eq!(
            &**changed
                .open_remote(&changed.remote_key(&opened))
                .unwrap()
                .unwrap(),
            b"{\"bucket\":\"b\"}"
        );
        // The old key opens nothing in the new file.
        assert!(changed.open_state(&changed.state_key(&local)).is_err());
    }
}
