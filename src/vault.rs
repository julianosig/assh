//! Keys, passwords and sealed data.
//!
//! Everything here is symmetric: a password becomes a key through Argon2id,
//! keys seal data with XChaCha20-Poly1305, and subkeys come from HKDF-SHA256.
//! No public-key cryptography is involved, so nothing rests on factoring or
//! discrete logarithms; 256-bit keys keep a wide margin against Grover.
//!
//! A *slot* is one password's wrapping of a key. Checking a password is
//! opening a slot: no separate password hash exists. Several slots may wrap
//! the same key, which is how more than one password opens one backup.
//!
//! This module does no I/O. Argon2id is slow and memory-hungry on purpose:
//! call [`Slot::wrap`], [`Slot::unwrap`] and [`open_any`] off the async
//! runtime.

pub mod file;

use anyhow::{Context, Result, bail};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::i18n;

const KEY: usize = 32;
const NONCE: usize = 24;
const TAG: usize = 16;
const SLOT_ID: usize = 8;
const SALT: usize = 16;

/// The most slots a header may carry. Each one costs a full Argon2id
/// derivation to try, and headers are read before they are authenticated.
pub const MAX_SLOTS: usize = 8;
/// The fewest characters a new password may have. Whoever holds a copy of
/// the vault or of the backup can guess passwords offline, limited only by
/// the cost of Argon2id, so length is the defence.
pub const MIN_PASSWORD_CHARS: usize = 12;
const MAX_PASSWORD_BYTES: usize = 1024;

/// A 256-bit secret, wiped from memory when dropped. Deliberately neither
/// `Clone` nor `Debug`.
pub struct Key(Zeroizing<[u8; KEY]>);

impl Key {
    /// A fresh key from the operating system's generator.
    pub fn random() -> Result<Self> {
        let mut bytes = Zeroizing::new([0; KEY]);
        fill_random(&mut *bytes)?;
        Ok(Self(bytes))
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut key = Zeroizing::new([0; KEY]);
        if bytes.len() != KEY {
            bail!(i18n::t().msg.vault_damaged);
        }
        key.copy_from_slice(bytes);
        Ok(Self(key))
    }

    /// The raw bytes, for wrapping this key inside another sealed message.
    pub fn expose(&self) -> &[u8; KEY] {
        &self.0
    }

    /// A subkey for one purpose. Knowing a subkey reveals neither this key
    /// nor its other subkeys.
    pub fn derive(&self, salt: &[u8], purpose: &str) -> Key {
        let mut out = Zeroizing::new([0; KEY]);
        hkdf::Hkdf::<Sha256>::new(Some(salt), &*self.0)
            .expand(purpose.as_bytes(), &mut *out)
            // HKDF-SHA256 yields up to 255 blocks; one block cannot fail.
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        Key(out)
    }

    /// Encrypts and authenticates `plaintext`; `aad` is authenticated only.
    /// The result is the random nonce followed by the ciphertext and tag.
    pub fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0; NONCE];
        fill_random(&mut nonce)?;
        let ciphertext = self
            .cipher()
            .encrypt(
                &nonce.into(),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| anyhow::anyhow!(i18n::t().msg.vault_seal_failed))?;
        let mut sealed = Vec::with_capacity(NONCE + ciphertext.len());
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    /// Opens what [`Key::seal`] produced. `None` when the key or `aad` is
    /// not the one used to seal, or the data was altered in any way.
    pub fn open(&self, aad: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        if sealed.len() < NONCE + TAG {
            return None;
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE);
        let nonce: [u8; NONCE] = nonce.try_into().ok()?;
        self.cipher()
            .decrypt(
                &nonce.into(),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .ok()
            .map(Zeroizing::new)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(&(*self.0).into())
    }
}

fn fill_random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes)
        .map_err(|error| anyhow::anyhow!("{error}"))
        .context(i18n::t().msg.random_unavailable)
}

/// `count` bytes from the operating system's generator.
pub fn random_bytes(count: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; count];
    fill_random(&mut bytes)?;
    Ok(bytes)
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A name for a saved tab that only the holder of `state_key` can compute:
/// 32 hexadecimal digits, from HKDF-SHA256 keyed by the vault's state key.
/// It lets a plaintext file point at a tab without saying its host or name.
pub fn tab_fingerprint(state_key: &Key, host: &str, name: &str) -> String {
    let mut salt = Vec::with_capacity(host.len() + 1 + name.len());
    salt.extend_from_slice(host.as_bytes());
    salt.push(0);
    salt.extend_from_slice(name.as_bytes());
    let key = state_key.derive(&salt, "assh/v1/last-tab");
    key.expose()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Argon2id cost. Stored beside each slot, and bounded when read: a hostile
/// file must not be able to ask for unbounded memory or time, nor to weaken
/// a slot written later with the parameters copied from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kdf {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Kdf {
    /// 128 MiB and three passes: about a fifth of a second on a current
    /// laptop, and the memory is what makes guessing on GPUs expensive.
    pub const DEFAULT: Kdf = Kdf {
        memory_kib: 128 * 1024,
        passes: 3,
        lanes: 1,
    };
    const MEMORY_KIB: std::ops::RangeInclusive<u32> = 64 * 1024..=512 * 1024;
    const PASSES: std::ops::RangeInclusive<u32> = 3..=8;

    pub fn validate(&self) -> Result<()> {
        if !Self::MEMORY_KIB.contains(&self.memory_kib)
            || !Self::PASSES.contains(&self.passes)
            || self.lanes != 1
        {
            bail!(i18n::t().msg.vault_kdf_out_of_range);
        }
        Ok(())
    }

    /// Stretches `password` into a key. The password is normalised to NFC
    /// first, so the same password typed on systems that compose accents
    /// differently yields the same key.
    pub fn derive(&self, password: &str, salt: &[u8]) -> Result<Key> {
        self.validate()?;
        let password = normalize(password);
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(KEY))
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let mut key = Zeroizing::new([0; KEY]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), salt, &mut *key)
            .map_err(|error| anyhow::anyhow!("{error}"))
            .context(i18n::t().msg.vault_kdf_failed)?;
        Ok(Key(key))
    }
}

fn normalize(password: &str) -> Zeroizing<String> {
    Zeroizing::new(password.nfc().collect())
}

/// Why a new password is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weak {
    TooShort,
    TooLong,
    Repeated,
    /// Holds a tab or another control character, which the lock view
    /// cannot type or paste: such a password could never unlock it.
    Unprintable,
}

/// Checks a password someone is choosing. Existing passwords are never
/// checked against this: they only have to open their slot.
pub fn check_new_password(password: &str) -> Result<(), Weak> {
    let password = normalize(password);
    let mut chars = password.chars();
    let first = chars.next();
    if password.chars().any(char::is_control) {
        Err(Weak::Unprintable)
    } else if password.chars().count() < MIN_PASSWORD_CHARS {
        Err(Weak::TooShort)
    } else if password.len() > MAX_PASSWORD_BYTES {
        Err(Weak::TooLong)
    } else if chars.all(|c| Some(c) == first) {
        Err(Weak::Repeated)
    } else {
        Ok(())
    }
}

/// One password's wrapping of a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    #[serde(with = "hex")]
    pub id: Vec<u8>,
    pub kdf: Kdf,
    #[serde(with = "hex")]
    salt: Vec<u8>,
    #[serde(with = "hex")]
    sealed: Vec<u8>,
}

impl Slot {
    /// Wraps `key` under `password`. `context` names what the slot belongs
    /// to; a slot only opens with the context it was made for.
    pub fn wrap(password: &str, key: &Key, context: &[u8]) -> Result<Slot> {
        let mut slot = Slot {
            id: random_bytes(SLOT_ID)?,
            kdf: Kdf::DEFAULT,
            salt: random_bytes(SALT)?,
            sealed: vec![],
        };
        let wrapping = slot.kdf.derive(password, &slot.salt)?;
        slot.sealed = wrapping.seal(&slot.aad(context), key.expose())?;
        Ok(slot)
    }

    /// The wrapped key, or `None` when the password is not this slot's.
    /// An error means the slot itself is malformed.
    pub fn unwrap(&self, password: &str, context: &[u8]) -> Result<Option<Key>> {
        self.validate()?;
        let wrapping = self.kdf.derive(password, &self.salt)?;
        wrapping
            .open(&self.aad(context), &self.sealed)
            .map(|key| Key::from_slice(&key))
            .transpose()
    }

    pub fn validate(&self) -> Result<()> {
        self.kdf.validate()?;
        if self.id.len() != SLOT_ID
            || self.salt.len() != SALT
            || self.sealed.len() != NONCE + KEY + TAG
        {
            bail!(i18n::t().msg.vault_damaged);
        }
        Ok(())
    }

    /// Everything about the slot that must not change is authenticated.
    fn aad(&self, context: &[u8]) -> Vec<u8> {
        let mut aad = Vec::with_capacity(context.len() + SLOT_ID + 12 + SALT);
        aad.extend_from_slice(context);
        aad.extend_from_slice(&self.id);
        for value in [self.kdf.memory_kib, self.kdf.passes, self.kdf.lanes] {
            aad.extend_from_slice(&value.to_le_bytes());
        }
        aad.extend_from_slice(&self.salt);
        aad
    }
}

/// Checks a slot list read from a file before any password is tried on it.
pub fn validate_slots(slots: &[Slot]) -> Result<()> {
    if slots.len() > MAX_SLOTS {
        bail!(i18n::t().msg.vault_damaged);
    }
    slots.iter().try_for_each(Slot::validate)
}

/// Tries `password` on each slot in turn, one derivation at a time, and
/// returns the index of the slot that opened with its key.
pub fn open_any(slots: &[Slot], password: &str, context: &[u8]) -> Result<Option<(usize, Key)>> {
    validate_slots(slots)?;
    for (index, slot) in slots.iter().enumerate() {
        if let Some(key) = slot.unwrap(password, context)? {
            return Ok(Some((index, key)));
        }
    }
    Ok(None)
}

/// Byte strings as lowercase hexadecimal in JSON.
pub mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        if !text.len().is_multiple_of(2) || !text.is_ascii() {
            return None;
        }
        (0..text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
            .collect()
    }

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).ok_or_else(|| serde::de::Error::custom("not hexadecimal"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTEXT: &[u8] = b"assh/test/slot";

    fn fixed_key() -> Key {
        Key::from_slice(&(0..32).collect::<Vec<u8>>()).unwrap()
    }

    // The three vectors below were produced by other implementations (the
    // Argon2 reference library, libsodium and Python's hmac), so they check
    // that the wrappers ask for the algorithms this module claims to use.

    #[test]
    fn argon2id_matches_the_reference_implementation() {
        let salt: Vec<u8> = (0..16).collect();
        let key = Kdf::DEFAULT.derive("correct horse ação", &salt).unwrap();
        assert_eq!(
            hex::encode(key.expose()),
            "b0bf5ced4744e0758620f9c4ea2396cbb282cb97ed79754999cf3be4267428c2"
        );
    }

    #[test]
    fn composed_and_decomposed_passwords_are_the_same_password() {
        let salt: Vec<u8> = (0..16).collect();
        // "ação" typed with combining marks, as some systems deliver it.
        let decomposed = "correct horse ac\u{327}a\u{303}o";
        assert_ne!(decomposed, "correct horse ação");
        let key = Kdf::DEFAULT.derive(decomposed, &salt).unwrap();
        assert_eq!(
            hex::encode(key.expose()),
            "b0bf5ced4744e0758620f9c4ea2396cbb282cb97ed79754999cf3be4267428c2"
        );
    }

    #[test]
    fn xchacha20_poly1305_opens_what_libsodium_sealed() {
        let sealed = hex::decode(
            "404142434445464748494a4b4c4d4e4f5051525354555657a75c641cb5845974f6d4ebd7cdef0af6fbcfc081a62861d32cf4ea4cecebe7ca53e213",
        )
        .unwrap();
        let opened = fixed_key().open(b"assh/test", &sealed).unwrap();
        assert_eq!(&**opened, b"sealed by libsodium");
    }

    #[test]
    fn subkeys_are_hkdf_sha256_and_differ_by_purpose() {
        let state = fixed_key().derive(b"vault-id-16bytes", "assh/v1/state");
        assert_eq!(
            hex::encode(state.expose()),
            "2d6112b6d0a92f9616dacaadaac65b1c25fe5aaebb62f10fda2241c65916623b"
        );
        let remote = fixed_key().derive(b"vault-id-16bytes", "assh/v1/remote");
        let other_vault = fixed_key().derive(b"another-vault-id", "assh/v1/state");
        assert_ne!(state.expose(), remote.expose());
        assert_ne!(state.expose(), other_vault.expose());
    }

    #[test]
    fn sealed_data_round_trips_and_never_reuses_a_nonce() {
        let key = Key::random().unwrap();
        let first = key.seal(b"aad", b"tabs and tunnels").unwrap();
        let second = key.seal(b"aad", b"tabs and tunnels").unwrap();
        assert_ne!(first[..NONCE], second[..NONCE]);
        assert_ne!(first, second);
        assert_eq!(first.len(), NONCE + 16 + TAG);
        assert_eq!(&**key.open(b"aad", &first).unwrap(), b"tabs and tunnels");
        // The plaintext is not visible in the sealed bytes.
        assert!(!first.windows(4).any(|window| window == b"tabs"));
    }

    #[test]
    fn any_change_to_sealed_data_its_label_or_its_key_is_rejected() {
        let key = Key::random().unwrap();
        let sealed = key.seal(b"aad", b"secret").unwrap();
        for index in 0..sealed.len() {
            let mut altered = sealed.clone();
            altered[index] ^= 1;
            assert!(key.open(b"aad", &altered).is_none(), "byte {index}");
        }
        assert!(key.open(b"other", &sealed).is_none());
        assert!(Key::random().unwrap().open(b"aad", &sealed).is_none());
        assert!(key.open(b"aad", &sealed[..sealed.len() - 1]).is_none());
        assert!(key.open(b"aad", &[]).is_none());
    }

    #[test]
    fn a_slot_opens_only_with_its_password_and_context() {
        let key = Key::random().unwrap();
        let slot = Slot::wrap("first long password", &key, CONTEXT).unwrap();
        let opened = slot
            .unwrap("first long password", CONTEXT)
            .unwrap()
            .unwrap();
        assert_eq!(opened.expose(), key.expose());
        assert!(
            slot.unwrap("first long passwore", CONTEXT)
                .unwrap()
                .is_none()
        );
        assert!(
            slot.unwrap("first long password", b"assh/test/other")
                .unwrap()
                .is_none()
        );
        // The slot survives its JSON form, and holds no key in the clear.
        let json = serde_json::to_string(&slot).unwrap();
        assert!(!json.contains(&hex::encode(key.expose())));
        let parsed: Slot = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, slot);
    }

    #[test]
    fn altering_any_part_of_a_slot_closes_it() {
        let key = Key::random().unwrap();
        let slot = Slot::wrap("first long password", &key, CONTEXT).unwrap();
        let mut variants = vec![];
        let mut changed = slot.clone();
        changed.id[0] ^= 1;
        variants.push(changed);
        let mut changed = slot.clone();
        changed.salt[0] ^= 1;
        variants.push(changed);
        let mut changed = slot.clone();
        changed.sealed[30] ^= 1;
        variants.push(changed);
        // Parameters are authenticated too: asking for a different cost
        // within the accepted range still does not open the slot.
        let mut changed = slot.clone();
        changed.kdf.memory_kib = 64 * 1024;
        variants.push(changed);
        for variant in variants {
            assert!(
                variant
                    .unwrap("first long password", CONTEXT)
                    .unwrap()
                    .is_none(),
                "{variant:?}"
            );
        }
    }

    #[test]
    fn hostile_parameters_and_sizes_are_refused_before_any_work() {
        let key = Key::random().unwrap();
        let slot = Slot::wrap("first long password", &key, CONTEXT).unwrap();
        let started = std::time::Instant::now();
        for (memory_kib, passes, lanes) in [
            (8, 1, 1),
            (64 * 1024 - 1, 3, 1),
            (512 * 1024 + 1, 3, 1),
            (u32::MAX, 3, 1),
            (128 * 1024, 2, 1),
            (128 * 1024, 9, 1),
            (128 * 1024, u32::MAX, 1),
            (128 * 1024, 3, 2),
        ] {
            let mut hostile = slot.clone();
            hostile.kdf = Kdf {
                memory_kib,
                passes,
                lanes,
            };
            assert!(hostile.unwrap("first long password", CONTEXT).is_err());
        }
        let mut short = slot.clone();
        short.sealed.pop();
        assert!(short.unwrap("first long password", CONTEXT).is_err());
        let mut long_salt = slot.clone();
        long_salt.salt.push(0);
        assert!(long_salt.unwrap("first long password", CONTEXT).is_err());
        // Nine slots are refused without trying any of them.
        let many = vec![slot; MAX_SLOTS + 1];
        assert!(open_any(&many, "first long password", CONTEXT).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn any_enrolled_password_opens_the_same_key() {
        let key = Key::random().unwrap();
        let slots = vec![
            Slot::wrap("password of the laptop", &key, CONTEXT).unwrap(),
            Slot::wrap("password of the desktop", &key, CONTEXT).unwrap(),
        ];
        let (index, opened) = open_any(&slots, "password of the desktop", CONTEXT)
            .unwrap()
            .unwrap();
        assert_eq!(index, 1);
        assert_eq!(opened.expose(), key.expose());
        let (index, opened) = open_any(&slots, "password of the laptop", CONTEXT)
            .unwrap()
            .unwrap();
        assert_eq!(index, 0);
        assert_eq!(opened.expose(), key.expose());
        assert!(
            open_any(&slots, "password of nobody", CONTEXT)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn new_passwords_must_be_long_and_not_one_repeated_character() {
        assert_eq!(check_new_password("short"), Err(Weak::TooShort));
        assert_eq!(check_new_password("elevenchars"), Err(Weak::TooShort));
        assert_eq!(check_new_password("aaaaaaaaaaaaaaaa"), Err(Weak::Repeated));
        assert_eq!(check_new_password(&"ab".repeat(600)), Err(Weak::TooLong));
        assert_eq!(check_new_password("twelve chars"), Ok(()));
        assert_eq!(
            check_new_password("with a\ttab inside"),
            Err(Weak::Unprintable)
        );
        // Length counts characters, not bytes.
        assert_eq!(check_new_password("ççççççã"), Err(Weak::TooShort));
        assert_eq!(check_new_password("ação e reação"), Ok(()));
    }

    #[test]
    fn hexadecimal_round_trips_and_rejects_malformed_text() {
        assert_eq!(hex::encode(&[0, 15, 255]), "000fff");
        assert_eq!(hex::decode("000fff"), Some(vec![0, 15, 255]));
        assert_eq!(hex::decode("0"), None);
        assert_eq!(hex::decode("zz"), None);
        assert_eq!(hex::decode("é0"), None);
    }
}
