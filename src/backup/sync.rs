//! Bringing the backup object up to date: read it, merge this
//! installation's snapshot and password slot into it, and write it back
//! only if nobody else wrote in between.
//!
//! Nothing here touches the disk or asks anyone anything. The caller owns
//! the settings and saves them when they change; [`rekey`] says exactly
//! when, because a crash between the two halves of a re-keying must leave
//! enough behind to tell which key the stored object is under.

use super::{
    Settings,
    archive::{self, Archive, Contents, Entry},
    remote::{Condition, Put, Remote},
};
use crate::{
    i18n,
    vault::{Key, Slot, hex},
};
use anyhow::Result;
use zeroize::Zeroizing;

/// How many times a write that lost a race is tried again.
const ATTEMPTS: usize = 5;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Start a new object when the one seen before is gone.
    pub recreate: bool,
    /// Accept an object older than the last one seen.
    pub accept_older: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The object did not exist and now holds this installation's snapshot.
    Created,
    /// The object was updated.
    Pushed,
    /// The object already held this snapshot and slot.
    Unchanged,
}

/// Why a synchronisation stopped without changing anything remote.
#[derive(Debug)]
pub enum Failure {
    /// The object this installation has seen before no longer exists.
    Missing,
    /// The object is older than the last one seen: an old copy put back.
    RolledBack {
        seen: u64,
        found: u64,
    },
    /// The object is another backup, or this installation's key no longer
    /// opens it (it was re-keyed elsewhere): enrol again.
    NotOurs,
    /// Other writers won every attempt.
    Contended,
    Other(anyhow::Error),
}

impl Failure {
    pub fn text(&self) -> String {
        let text = &i18n::t().backup;
        match self {
            Failure::Missing => text.missing.into(),
            Failure::RolledBack { seen, found } => (text.rolled_back)(*found, *seen),
            Failure::NotOurs => text.not_ours.into(),
            Failure::Contended => text.contended.into(),
            Failure::Other(error) => format!("{error:#}"),
        }
    }
}
impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Failure::Other(error)
    }
}
impl From<Failure> for anyhow::Error {
    fn from(failure: Failure) -> Self {
        anyhow::anyhow!(failure.text())
    }
}

/// The object as this installation can read it.
pub struct Opened {
    pub archive: Archive,
    pub contents: Contents,
    pub etag: String,
}

/// Reads the object and opens it with the settings' key.
///
/// A re-keying whose write may still be in flight leaves a candidate key in
/// the settings. If that key opens the object, the write landed and the
/// candidate becomes the key. If the old key opens it, nothing is concluded:
/// the write may land yet, or this may be an old copy put back, so the
/// candidate is kept until a later write of this installation settles it.
fn open(settings: &mut Settings, remote: &dyn Remote) -> Result<Option<Opened>, Failure> {
    let Some(object) = remote.get()? else {
        return Ok(None);
    };
    let archive = Archive::parse(&object.bytes)?;
    if archive.backup_id() != settings.backup_id {
        return Err(Failure::NotOurs);
    }
    let mut contents = archive.open(&Key::from_slice(&settings.backup_key)?)?;
    if contents.is_none()
        && let Some(pending) = &settings.pending
        && let Some(opened) = archive.open(&Key::from_slice(&pending.key)?)?
    {
        // Freshness is judged before anything is given up for this key:
        // an old copy must leave the settings exactly as they were.
        let found = opened.manifest.generation;
        if found < settings.generation {
            return Err(Failure::RolledBack {
                seen: settings.generation,
                found,
            });
        }
        settings.backup_key = pending.key.clone();
        settings.slot = pending.slot.clone();
        settings.pending = None;
        contents = Some(opened);
    }
    let contents = contents.ok_or(Failure::NotOurs)?;
    settings.epoch = archive.epoch();
    Ok(Some(Opened {
        archive,
        contents,
        etag: object.etag,
    }))
}

/// Reads the backup for a command that only looks at it or builds on it:
/// an object that is gone, or older than one already seen, is refused
/// unless `accept_older` says an old copy is what is wanted.
pub fn fetch(
    settings: &mut Settings,
    remote: &dyn Remote,
    accept_older: bool,
) -> Result<Opened, Failure> {
    let opened = open(settings, remote)?.ok_or(Failure::Missing)?;
    let found = opened.contents.manifest.generation;
    if found < settings.generation && !accept_older {
        return Err(Failure::RolledBack {
            seen: settings.generation,
            found,
        });
    }
    // What was authenticated is remembered, and never forgotten again: an
    // accepted older copy does not lower what counts as "already seen".
    settings.generation = settings.generation.max(found);
    Ok(opened)
}

/// Puts `entries` in the backup as this installation's newest snapshot and
/// makes sure its password slot is enrolled. `settings` is updated with
/// what was learned and must be saved afterwards, also after a failure.
pub fn sync(
    settings: &mut Settings,
    remote: &dyn Remote,
    entries: &[Entry],
    now: u64,
    options: Options,
) -> Result<Outcome, Failure> {
    let installation = hex::encode(&settings.installation);
    let wanted = archive::digest_of(entries);
    let mut last_error = None;
    for _ in 0..ATTEMPTS {
        // An older copy that was accepted is never left as it is: it is
        // written again with a newer number, so that the next ordinary sync
        // does not have to be told to accept it once more.
        let mut stale = false;
        let (mut contents, mut slots, condition) = match open(settings, remote)? {
            Some(opened) => {
                let found = opened.contents.manifest.generation;
                stale = found < settings.generation;
                if stale && !options.accept_older {
                    return Err(Failure::RolledBack {
                        seen: settings.generation,
                        found,
                    });
                }
                // Remembered at once, not only when this sync succeeds: a
                // write that loses its race must not leave room for an
                // older copy to be accepted on the next turn.
                settings.generation = settings.generation.max(found);
                (
                    opened.contents,
                    opened.archive.slots().to_vec(),
                    Condition::Unchanged(opened.etag),
                )
            }
            None if settings.generation > 0 && !options.recreate => {
                return Err(Failure::Missing);
            }
            None => (Contents::default(), vec![], Condition::Absent),
        };
        let before = slots.clone();
        slots.retain(|slot| !settings.retired_slots.contains(&hex::encode(&slot.id)));
        if !slots.contains(&settings.slot) {
            slots.retain(|slot| slot.id != settings.slot.id);
            slots.push(settings.slot.clone());
        }
        let current = contents.latest_digest(&installation) == Some(wanted);
        if current && slots == before && !stale {
            settings.generation = settings.generation.max(contents.manifest.generation);
            settings.retired_slots.clear();
            settings.last_sync = now;
            return Ok(Outcome::Unchanged);
        }
        if !current {
            contents.add_snapshot(&installation, &settings.label, now, entries);
            contents.fit(&installation);
        }
        // Never below what was seen, so an accepted older copy moves forward.
        let generation = contents.manifest.generation.max(settings.generation) + 1;
        contents.manifest.generation = generation;
        let key = Key::from_slice(&settings.backup_key)?;
        let archive = Archive::seal(&settings.backup_id, settings.epoch, slots, &key, &contents)?;
        match remote.put(&archive.to_bytes(), &condition) {
            Ok(Put::Stored) => {
                settings.generation = generation;
                settings.retired_slots.clear();
                settings.last_sync = now;
                // This write replaced the version an unfinished re-keying
                // was conditioned on, so that re-keying can no longer land.
                settings.pending = None;
                return Ok(match condition {
                    Condition::Absent => Outcome::Created,
                    Condition::Unchanged(_) => Outcome::Pushed,
                });
            }
            // Someone else wrote first: read their version and merge again.
            Ok(Put::Conflict) => last_error = None,
            // The write may or may not have landed. The next read tells:
            // if it did, the object already holds this snapshot.
            Err(error) => last_error = Some(error),
        }
    }
    // Say what actually stood in the way: a network that kept failing is
    // not other installations winning.
    Err(last_error.map_or(Failure::Contended, Failure::Other))
}

/// Replaces the backup key, so that nobody holding an older copy of the
/// object's slots, or a password that was removed, can open what is written
/// from now on. Only this installation's password remains enrolled; the
/// others enrol again with it.
///
/// `save` is called with the settings before the object is touched and
/// again after it was replaced. The first save is what makes a crash in
/// between recoverable: the next [`sync`] finds the candidate key there.
pub fn rekey(
    settings: &mut Settings,
    remote: &dyn Remote,
    password: &str,
    save: &mut dyn FnMut(&Settings) -> Result<()>,
) -> Result<(), Failure> {
    // A candidate left by an earlier attempt is the one to go on with: its
    // write may still land, and a second candidate saved over it would
    // leave the backup under a key nobody kept.
    let earlier = settings.pending.clone();
    let mut opened = fetch(settings, remote, false)?;
    let candidate = match (&settings.pending, &earlier) {
        (Some(pending), _) => Key::from_slice(&pending.key)?,
        // That earlier write had landed: reading just made its key the key.
        (None, Some(earlier)) => Key::from_slice(&earlier.key)?,
        (None, None) => Key::random()?,
    };
    let fresh_slot = match &settings.pending {
        Some(pending) => pending.slot.clone(),
        None => {
            let context = archive::slot_context(&settings.backup_id);
            Slot::wrap(password, &candidate, &context)?
        }
    };
    let mut last_error = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            // Reading again settles a turn whose reply was lost. An old
            // copy put back is refused here as everywhere: re-keying it
            // would publish stale history as the newest.
            opened = fetch(settings, remote, false)?;
        }
        // Once the candidate is the key, what is left to make sure of is
        // that this installation's current password is the only one
        // enrolled. It is not when the password changed while the write
        // was in flight: the object then still carries the old one's slot.
        let landed = settings.backup_key.as_slice() == candidate.expose();
        let slot = if landed {
            settings.slot.clone()
        } else {
            fresh_slot.clone()
        };
        if landed && opened.archive.slots() == std::slice::from_ref(&slot) {
            settings.retired_slots.clear();
            save(settings)?;
            return Ok(());
        }
        if !landed {
            settings.pending = Some(super::Pending {
                key: Zeroizing::new(candidate.expose().to_vec()),
                slot: slot.clone(),
            });
            save(settings)?;
        }
        let epoch = opened.archive.epoch() + u64::from(!landed);
        let mut contents = std::mem::take(&mut opened.contents);
        contents.manifest.generation = contents.manifest.generation.max(settings.generation) + 1;
        let archive = Archive::seal(
            &settings.backup_id,
            epoch,
            vec![slot.clone()],
            &candidate,
            &contents,
        )?;
        let condition = Condition::Unchanged(std::mem::take(&mut opened.etag));
        match remote.put(&archive.to_bytes(), &condition) {
            Ok(Put::Stored) => {
                settings.backup_key = Zeroizing::new(candidate.expose().to_vec());
                settings.slot = slot;
                settings.pending = None;
                settings.retired_slots.clear();
                settings.epoch = epoch;
                settings.generation = contents.manifest.generation;
                save(settings)?;
                return Ok(());
            }
            // Lost a race: read the winner's version and try again.
            Ok(Put::Conflict) => last_error = None,
            // The write may or may not have landed; the next read tells.
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.map_or(Failure::Contended, Failure::Other))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::{
        archive::tests::{dummy_slot, entry},
        remote::fake::Memory,
        tests::settings,
    };

    fn files(tab: &str) -> Vec<Entry> {
        vec![
            entry("~/.ssh/config", b"Host prod\n"),
            entry("assh/sessions.json", tab.as_bytes()),
        ]
    }
    fn stored(remote: &Memory, settings: &Settings) -> (Archive, Contents) {
        let bytes = remote.0.lock().unwrap().object.clone().unwrap();
        let archive = Archive::parse(&bytes).unwrap();
        let contents = archive
            .open(&Key::from_slice(&settings.backup_key).unwrap())
            .unwrap()
            .expect("the stored object does not open with the settings' key");
        (archive, contents)
    }
    fn run(settings: &mut Settings, remote: &Memory, tab: &str, now: u64) -> Outcome {
        sync(settings, remote, &files(tab), now, Options::default()).unwrap()
    }

    #[test]
    fn the_first_sync_creates_the_object_and_the_next_one_changes_nothing() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        assert_eq!(run(&mut laptop, &remote, "[]", 100), Outcome::Created);
        assert_eq!(laptop.generation, 1);
        assert_eq!(laptop.last_sync, 100);
        let (archive, contents) = stored(&remote, &laptop);
        assert_eq!(archive.slots(), [laptop.slot.clone()]);
        assert_eq!(contents.manifest.installations.len(), 1);

        assert_eq!(run(&mut laptop, &remote, "[]", 200), Outcome::Unchanged);
        assert_eq!(
            remote.0.lock().unwrap().puts,
            1,
            "nothing changed, yet it wrote"
        );
        assert_eq!(laptop.last_sync, 200);

        assert_eq!(run(&mut laptop, &remote, "[1]", 300), Outcome::Pushed);
        assert_eq!(laptop.generation, 2);
        let (_, contents) = stored(&remote, &laptop);
        let installation = contents.manifest.installations.values().next().unwrap();
        assert_eq!(installation.label, "installation 1");
        assert_eq!(installation.snapshots.len(), 2);
        assert_eq!(installation.snapshots[1].time, 300);
    }

    #[test]
    fn two_installations_share_one_object_without_undoing_each_other() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        let mut desktop = settings(2);
        desktop.backup_id = laptop.backup_id.clone();
        desktop.backup_key = laptop.backup_key.clone();
        run(&mut laptop, &remote, "laptop tabs", 1);
        assert_eq!(
            run(&mut desktop, &remote, "desktop tabs", 2),
            Outcome::Pushed
        );
        assert_eq!(
            run(&mut laptop, &remote, "laptop tabs, more", 3),
            Outcome::Pushed
        );
        let (archive, contents) = stored(&remote, &laptop);
        // Both passwords are enrolled, both histories are there.
        assert_eq!(archive.slots().len(), 2);
        assert!(archive.slots().contains(&laptop.slot));
        assert!(archive.slots().contains(&desktop.slot));
        let ids: Vec<_> = contents.manifest.installations.keys().cloned().collect();
        assert_eq!(ids, [hex::encode(&[1; 8]), hex::encode(&[2; 8])]);
        assert_eq!(contents.manifest.installations[&ids[0]].snapshots.len(), 2);
        assert_eq!(contents.manifest.installations[&ids[1]].snapshots.len(), 1);
        assert_eq!(contents.manifest.generation, 3);
    }

    #[test]
    fn a_writer_that_gets_in_between_is_merged_not_overwritten() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        let mut desktop = settings(2);
        desktop.backup_id = laptop.backup_id.clone();
        desktop.backup_key = laptop.backup_key.clone();
        run(&mut laptop, &remote, "laptop", 1);
        // The desktop's write lands after the laptop read and before it writes.
        let racing = {
            let mut desktop = desktop.clone();
            let before = Memory::default();
            before.0.lock().unwrap().object = remote.0.lock().unwrap().object.clone();
            run(&mut desktop, &before, "desktop", 2);
            before.0.lock().unwrap().object.clone().unwrap()
        };
        remote.0.lock().unwrap().before_put = Some(Box::new(move |state| state.store(racing)));
        assert_eq!(
            run(&mut laptop, &remote, "laptop again", 3),
            Outcome::Pushed
        );
        let (archive, contents) = stored(&remote, &laptop);
        assert_eq!(
            archive.slots().len(),
            2,
            "the racing writer's slot was lost"
        );
        assert_eq!(contents.manifest.installations.len(), 2);
        let state = remote.0.lock().unwrap();
        assert_eq!(state.puts, 3, "one lost write, then one that won");
        drop(state);
        desktop.generation = 0;
        assert_eq!(run(&mut desktop, &remote, "desktop", 4), Outcome::Unchanged);
    }

    #[test]
    fn writers_that_always_win_end_the_attempt_instead_of_looping() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        // Every read is followed by someone else's write.
        struct Busy<'a>(&'a Memory);
        impl Remote for Busy<'_> {
            fn get(&self) -> Result<Option<super::super::remote::Object>> {
                self.0.get()
            }
            fn put(&self, _: &[u8], _: &Condition) -> Result<Put> {
                self.0.0.lock().unwrap().puts += 1;
                Ok(Put::Conflict)
            }
        }
        let result = sync(
            &mut laptop,
            &Busy(&remote),
            &files("two"),
            2,
            Options::default(),
        );
        assert!(matches!(result, Err(Failure::Contended)));
        assert_eq!(remote.0.lock().unwrap().puts, 1 + ATTEMPTS);
        assert_eq!(laptop.generation, 1);
    }

    #[test]
    fn a_write_whose_reply_was_lost_is_not_repeated() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        remote.0.lock().unwrap().lose_reply = true;
        // The write landed although it reported failure: reading again
        // finds the snapshot already there.
        assert_eq!(run(&mut laptop, &remote, "two", 2), Outcome::Unchanged);
        let state = remote.0.lock().unwrap();
        assert_eq!(state.puts, 2);
        drop(state);
        let (_, contents) = stored(&remote, &laptop);
        assert_eq!(
            contents
                .manifest
                .installations
                .values()
                .next()
                .unwrap()
                .snapshots
                .len(),
            2
        );
        assert_eq!(laptop.generation, 2);
    }

    #[test]
    fn a_failed_read_changes_nothing() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        remote.0.lock().unwrap().fail_gets = 1;
        let result = sync(&mut laptop, &remote, &files("two"), 2, Options::default());
        assert!(matches!(result, Err(Failure::Other(_))));
        assert_eq!(remote.0.lock().unwrap().puts, 1);
        assert_eq!(laptop.last_sync, 1);
    }

    #[test]
    fn an_object_that_vanished_is_recreated_only_when_asked() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        remote.0.lock().unwrap().object = None;
        let result = sync(&mut laptop, &remote, &files("one"), 2, Options::default());
        assert!(matches!(result, Err(Failure::Missing)));
        assert!(remote.0.lock().unwrap().object.is_none());
        let options = Options {
            recreate: true,
            ..Options::default()
        };
        let outcome = sync(&mut laptop, &remote, &files("one"), 3, options).unwrap();
        assert_eq!(outcome, Outcome::Created);
        // The count never goes back, so other installations see it as newer.
        assert_eq!(laptop.generation, 2);
    }

    #[test]
    fn an_older_copy_put_back_is_refused_unless_accepted() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        let old = remote.0.lock().unwrap().object.clone().unwrap();
        run(&mut laptop, &remote, "two", 2);
        run(&mut laptop, &remote, "three", 3);
        remote.0.lock().unwrap().store(old.clone());
        let result = sync(&mut laptop, &remote, &files("four"), 4, Options::default());
        assert!(
            matches!(result, Err(Failure::RolledBack { seen: 3, found: 1 })),
            "{result:?}"
        );
        assert_eq!(remote.0.lock().unwrap().object.as_ref(), Some(&old));
        let options = Options {
            accept_older: true,
            ..Options::default()
        };
        assert_eq!(
            sync(&mut laptop, &remote, &files("four"), 5, options).unwrap(),
            Outcome::Pushed
        );
        assert_eq!(laptop.generation, 4);
        let (_, contents) = stored(&remote, &laptop);
        assert_eq!(contents.manifest.generation, 4);
    }

    #[test]
    fn what_was_seen_is_never_forgotten_even_when_an_older_copy_is_accepted() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        let old = remote.0.lock().unwrap().object.clone().unwrap();
        run(&mut laptop, &remote, "two", 2);
        run(&mut laptop, &remote, "three", 3);
        assert_eq!(laptop.generation, 3);
        // Reading with the older copy accepted keeps the mark where it was.
        remote.0.lock().unwrap().store(old.clone());
        assert!(fetch(&mut laptop, &remote, true).is_ok());
        assert_eq!(laptop.generation, 3);
        assert!(matches!(
            fetch(&mut laptop, &remote, false),
            Err(Failure::RolledBack { seen: 3, found: 1 })
        ));
        // Accepting it in a sync that has nothing new to add still writes,
        // above the mark: the copy is no longer "older" for anyone.
        let mut first = settings(1);
        first.generation = 3;
        let accepted = Options {
            accept_older: true,
            ..Options::default()
        };
        let outcome = sync(&mut first, &remote, &files("one"), 4, accepted).unwrap();
        assert_eq!(outcome, Outcome::Pushed);
        assert_eq!(first.generation, 4);
        assert_eq!(stored(&remote, &first).1.manifest.generation, 4);
        assert_eq!(run(&mut first, &remote, "one", 5), Outcome::Unchanged);
        // An authenticated read of something newer raises the mark, so the
        // installation that only looked refuses the old copy afterwards.
        let mut reader = settings(1);
        assert_eq!(reader.generation, 0);
        fetch(&mut reader, &remote, false).unwrap();
        assert_eq!(reader.generation, 4);
        remote.0.lock().unwrap().store(old);
        let result = sync(&mut reader, &remote, &files("x"), 6, Options::default());
        assert!(matches!(
            result,
            Err(Failure::RolledBack { seen: 4, found: 1 })
        ));
    }

    #[test]
    fn a_newer_backup_seen_before_losing_a_race_is_not_forgotten() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        let mut desktop = settings(2);
        desktop.backup_id = laptop.backup_id.clone();
        desktop.backup_key = laptop.backup_key.clone();
        run(&mut laptop, &remote, "one", 1);
        let old = remote.0.lock().unwrap().object.clone().unwrap();
        run(&mut desktop, &remote, "desktop", 2);
        run(&mut desktop, &remote, "desktop, more", 3);
        // The laptop last synced at version 1. It now reads version 3, and
        // right before its write an old copy is put back in its place.
        assert_eq!(laptop.generation, 1);
        let replay = old.clone();
        remote.0.lock().unwrap().before_put = Some(Box::new(move |state| state.store(replay)));
        let result = sync(&mut laptop, &remote, &files("two"), 4, Options::default());
        assert!(
            matches!(result, Err(Failure::RolledBack { seen: 3, found: 1 })),
            "{result:?}"
        );
        assert_eq!(laptop.generation, 3);
        assert_eq!(remote.0.lock().unwrap().object.as_ref(), Some(&old));
    }

    #[test]
    fn an_old_copy_never_costs_the_key_that_opens_the_newer_one() {
        // A candidate key is saved beside the key in use, and what is read
        // opens with the candidate but is older than what was seen.
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        let key_in_use = laptop.backup_key.clone();
        let mut other = laptop.clone();
        other.backup_key = Zeroizing::new(vec![9; 32]);
        other.generation = 0;
        let elsewhere = Memory::default();
        run(&mut other, &elsewhere, "under the candidate", 1);
        let under_candidate = elsewhere.0.lock().unwrap().object.clone().unwrap();
        laptop.pending = Some(crate::backup::Pending {
            key: Zeroizing::new(vec![9; 32]),
            slot: dummy_slot(9),
        });
        laptop.generation = 5;
        remote.0.lock().unwrap().store(under_candidate);
        let result = sync(&mut laptop, &remote, &files("two"), 2, Options::default());
        assert!(matches!(
            result,
            Err(Failure::RolledBack { seen: 5, found: 1 })
        ));
        assert_eq!(laptop.backup_key, key_in_use, "the key in use was dropped");
        assert!(laptop.pending.is_some());
    }

    #[test]
    fn another_backup_or_another_key_is_never_overwritten() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        let before = remote.0.lock().unwrap().object.clone();
        // Same place, a different backup altogether.
        let mut stranger = settings(2);
        let result = sync(&mut stranger, &remote, &files("x"), 2, Options::default());
        assert!(matches!(result, Err(Failure::NotOurs)));
        // The same backup, but a key that does not open it.
        let mut stale = settings(3);
        stale.backup_id = laptop.backup_id.clone();
        let result = sync(&mut stale, &remote, &files("x"), 3, Options::default());
        assert!(matches!(result, Err(Failure::NotOurs)));
        // Not a backup at all.
        assert_eq!(remote.0.lock().unwrap().object, before);
        remote
            .0
            .lock()
            .unwrap()
            .store(b"<html>not found</html>".to_vec());
        let result = sync(&mut laptop, &remote, &files("x"), 4, Options::default());
        assert!(matches!(result, Err(Failure::Other(_))));
        assert_eq!(remote.0.lock().unwrap().puts, 1);
    }

    #[test]
    fn a_changed_password_replaces_this_installations_slot_and_keeps_others() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        let mut desktop = settings(2);
        desktop.backup_id = laptop.backup_id.clone();
        desktop.backup_key = laptop.backup_key.clone();
        run(&mut laptop, &remote, "laptop", 1);
        run(&mut desktop, &remote, "desktop", 2);
        let old = laptop.slot.clone();
        laptop.retired_slots.push(hex::encode(&old.id));
        laptop.slot = dummy_slot(9);
        assert_eq!(run(&mut laptop, &remote, "laptop", 3), Outcome::Pushed);
        let (archive, _) = stored(&remote, &laptop);
        assert_eq!(archive.slots(), [desktop.slot.clone(), dummy_slot(9)]);
        assert!(laptop.retired_slots.is_empty());
        assert_eq!(run(&mut laptop, &remote, "laptop", 4), Outcome::Unchanged);
    }

    #[test]
    fn rekeying_leaves_one_password_and_shuts_out_the_old_key() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        let mut desktop = settings(2);
        desktop.backup_id = laptop.backup_id.clone();
        desktop.backup_key = laptop.backup_key.clone();
        run(&mut laptop, &remote, "laptop", 1);
        run(&mut desktop, &remote, "desktop", 2);
        let old_key = laptop.backup_key.clone();
        let mut saves = vec![];
        rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |settings| {
                saves.push((settings.pending.is_some(), settings.backup_key.clone()));
                Ok(())
            },
        )
        .unwrap();
        // Saved first with the candidate beside the old key, then committed.
        assert_eq!(saves.len(), 2);
        assert!(saves[0].0 && saves[0].1 == old_key);
        assert!(!saves[1].0 && saves[1].1 != old_key);
        let (archive, contents) = stored(&remote, &laptop);
        assert_eq!(archive.epoch(), 1);
        assert_eq!(archive.slots().len(), 1);
        assert_eq!(contents.manifest.installations.len(), 2, "history was lost");
        assert!(
            archive
                .open(&Key::from_slice(&old_key).unwrap())
                .unwrap()
                .is_none()
        );
        let key = archive.unlock("the laptop password!").unwrap().unwrap();
        assert_eq!(key.expose().as_slice(), laptop.backup_key.as_slice());
        // The installation still holding the old key is told to enrol again
        // and cannot write.
        let result = sync(
            &mut desktop,
            &remote,
            &files("desktop"),
            3,
            Options::default(),
        );
        assert!(matches!(result, Err(Failure::NotOurs)));
        assert_eq!(run(&mut laptop, &remote, "laptop", 4), Outcome::Unchanged);
    }

    #[test]
    fn an_interrupted_rekeying_is_settled_by_whichever_key_opens_the_object() {
        // The crash happens after the object was replaced and before the
        // settings were committed: only the first save reached the disk.
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        let mut on_disk = None;
        let result = rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |settings| {
                if on_disk.is_some() {
                    anyhow::bail!("the power went out");
                }
                on_disk = Some(settings.clone());
                Ok(())
            },
        );
        assert!(result.is_err());
        let mut restarted = on_disk.unwrap();
        assert!(restarted.pending.is_some());
        assert_eq!(
            run(&mut restarted, &remote, "laptop", 2),
            Outcome::Unchanged
        );
        assert!(restarted.pending.is_none());
        assert_eq!(restarted.epoch, 1);
        stored(&remote, &restarted);

        // The crash happens before the object was replaced: the candidate
        // key is on disk, the object is still under the old one.
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        let old_key = laptop.backup_key.clone();
        laptop.pending = Some(crate::backup::Pending {
            key: Zeroizing::new(vec![5; 32]),
            slot: dummy_slot(5),
        });
        // Seeing the object still under the old key concludes nothing: the
        // write may be in flight. The candidate is kept...
        assert_eq!(run(&mut laptop, &remote, "laptop", 2), Outcome::Unchanged);
        assert!(
            laptop.pending.is_some(),
            "the candidate key was thrown away"
        );
        assert_eq!(laptop.backup_key, old_key);
        assert_eq!(laptop.epoch, 0);
        // ...until a write of this installation replaces the version the
        // re-keying was conditioned on, after which it cannot land.
        assert_eq!(
            run(&mut laptop, &remote, "laptop, more", 3),
            Outcome::Pushed
        );
        assert!(laptop.pending.is_none());
    }

    #[test]
    fn a_rekeying_that_shows_up_late_is_still_followed() {
        // The settings with the candidate are on disk, the write is on its
        // way, and a read still returns the object under the old key.
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        let old_object = remote.0.lock().unwrap().object.clone().unwrap();
        let mut waiting = None;
        rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |settings| {
                waiting.get_or_insert_with(|| settings.clone());
                Ok(())
            },
        )
        .unwrap();
        let rekeyed_object = remote.0.lock().unwrap().object.clone().unwrap();
        let mut waiting = waiting.unwrap();
        assert!(waiting.pending.is_some());
        remote.0.lock().unwrap().store(old_object);
        assert_eq!(run(&mut waiting, &remote, "laptop", 2), Outcome::Unchanged);
        assert!(waiting.pending.is_some());
        // Then the write shows up, and the kept candidate opens it.
        remote.0.lock().unwrap().store(rekeyed_object);
        run(&mut waiting, &remote, "laptop", 3);
        assert_eq!(waiting.backup_key, laptop.backup_key);
        assert!(waiting.pending.is_none());
        assert_eq!(waiting.epoch, 1);
        stored(&remote, &waiting);
    }

    #[test]
    fn rekeying_and_reading_refuse_an_old_copy_put_back() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        let old = remote.0.lock().unwrap().object.clone().unwrap();
        run(&mut laptop, &remote, "two", 2);
        remote.0.lock().unwrap().store(old.clone());
        let result = rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |_| Ok(()),
        );
        assert!(matches!(
            result,
            Err(Failure::RolledBack { seen: 2, found: 1 })
        ));
        assert_eq!(remote.0.lock().unwrap().object.as_ref(), Some(&old));
        assert!(matches!(
            fetch(&mut laptop, &remote, false),
            Err(Failure::RolledBack { .. })
        ));
        assert!(fetch(&mut laptop, &remote, true).is_ok());
        remote.0.lock().unwrap().object = None;
        assert!(matches!(
            fetch(&mut laptop, &remote, true),
            Err(Failure::Missing)
        ));
    }

    #[test]
    fn a_network_that_keeps_failing_is_reported_as_such() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "one", 1);
        struct Dropping<'a>(&'a Memory);
        impl Remote for Dropping<'_> {
            fn get(&self) -> Result<Option<super::super::remote::Object>> {
                self.0.get()
            }
            fn put(&self, _: &[u8], _: &Condition) -> Result<Put> {
                anyhow::bail!("the connection was reset")
            }
        }
        let result = sync(
            &mut laptop,
            &Dropping(&remote),
            &files("two"),
            2,
            Options::default(),
        );
        let Err(Failure::Other(error)) = result else {
            panic!("a dead connection was reported as contention");
        };
        assert!(error.to_string().contains("reset"));
    }

    /// A remote whose writes go nowhere for now: each one is kept aside, to
    /// be delivered later as a request that was only slow.
    struct Delayed<'a> {
        memory: &'a Memory,
        held: std::sync::Mutex<Vec<(Vec<u8>, Condition)>>,
    }
    impl Remote for Delayed<'_> {
        fn get(&self) -> Result<Option<super::super::remote::Object>> {
            self.memory.get()
        }
        fn put(&self, bytes: &[u8], condition: &Condition) -> Result<Put> {
            self.held
                .lock()
                .unwrap()
                .push((bytes.to_vec(), condition.clone()));
            anyhow::bail!("the request timed out")
        }
    }

    #[test]
    fn a_second_rekeying_goes_on_with_the_first_ones_key_which_may_still_land() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        let slow = Delayed {
            memory: &remote,
            held: Default::default(),
        };
        // The first re-keying times out on every write. Its failure is the
        // timeout, not contention, and its candidate stays in the settings.
        let result = rekey(&mut laptop, &slow, "the laptop password!", &mut |_| Ok(()));
        let Err(Failure::Other(error)) = result else {
            panic!("timeouts were reported as contention");
        };
        assert!(error.to_string().contains("timed out"));
        let first = laptop.pending.clone().expect("the candidate was dropped");

        // The second one, asked for by someone who saw the first fail, must
        // not replace that candidate: one of the slow writes may yet land.
        let mut saved = vec![];
        let result = rekey(
            &mut laptop,
            &slow,
            "the laptop password!",
            &mut |settings| {
                saved.push(settings.pending.clone().map(|pending| pending.key));
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(saved.iter().all(|key| key.as_ref() == Some(&first.key)));
        assert_eq!(laptop.pending.as_ref().unwrap().key, first.key);

        // The very first slow write arrives after all. The key kept in the
        // settings opens what it wrote.
        let (bytes, condition) = slow.held.lock().unwrap().remove(0);
        assert_eq!(remote.put(&bytes, &condition).unwrap(), Put::Stored);
        run(&mut laptop, &remote, "laptop", 2);
        assert_eq!(laptop.backup_key, first.key);
        assert!(laptop.pending.is_none());
        assert_eq!(laptop.epoch, 1);
        stored(&remote, &laptop);

        // Asking again once it has landed is not a second re-keying of a
        // half-known state: it starts cleanly from the new key.
        rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |_| Ok(()),
        )
        .unwrap();
        assert_eq!(laptop.epoch, 2);
        assert_ne!(laptop.backup_key, first.key);
        stored(&remote, &laptop);
    }

    #[test]
    fn a_rekeying_found_to_have_landed_is_not_done_twice() {
        // The reply was lost and the settings on disk still say "pending"
        // when the command is run again.
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        let mut on_disk = None;
        let _ = rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |settings| {
                if on_disk.is_some() {
                    anyhow::bail!("the power went out");
                }
                on_disk = Some(settings.clone());
                Ok(())
            },
        );
        let mut restarted = on_disk.unwrap();
        let candidate = restarted.pending.clone().unwrap().key;
        rekey(&mut restarted, &remote, "the laptop password!", &mut |_| {
            Ok(())
        })
        .unwrap();
        assert_eq!(restarted.backup_key, candidate);
        assert!(restarted.pending.is_none());
        assert_eq!(restarted.epoch, 1, "it was re-keyed a second time");
        assert_eq!(remote.0.lock().unwrap().puts, 2);
    }

    #[test]
    fn a_rekeying_whose_reply_was_lost_does_not_rekey_twice() {
        let remote = Memory::default();
        let mut laptop = settings(1);
        run(&mut laptop, &remote, "laptop", 1);
        remote.0.lock().unwrap().lose_reply = true;
        rekey(
            &mut laptop,
            &remote,
            "the laptop password!",
            &mut |_| Ok(()),
        )
        .unwrap();
        let (archive, _) = stored(&remote, &laptop);
        assert_eq!(archive.epoch(), 1);
        assert_eq!(remote.0.lock().unwrap().puts, 2);
        assert!(laptop.pending.is_none());
    }
}
