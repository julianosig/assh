//! Getting files back out of a backup.
//!
//! A restore only stages: it writes the files of one snapshot into a new,
//! private directory and says where each one came from. It never replaces
//! a file, never writes into `~/.ssh`, and never follows a path out of the
//! directory it created; moving a key into place stays a deliberate act of
//! the person. The saved tabs and mirrors are the exception that can be
//! merged in directly, because they live inside assh's own vault.

use super::archive::{Contents, FileRef, Snapshot, valid_path};
use crate::{
    i18n,
    state::{SavedSession, SavedTunnel, Store},
};
use anyhow::{Context, Result, bail};
use std::{
    fs::{DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// The snapshot a person asked for: of which installation, and how far
/// back (1 is the newest).
pub fn select<'a>(
    contents: &'a Contents,
    from: Option<&str>,
    back: usize,
) -> Result<(&'a str, &'a Snapshot)> {
    let text = &i18n::t().backup;
    let installations = &contents.manifest.installations;
    let chosen = match from {
        Some(name) => {
            let mut matches = installations
                .iter()
                .filter(|(id, installation)| installation.label == name || id.starts_with(name));
            let first = matches
                .next()
                .with_context(|| (text.installation_unknown)(name))?;
            if matches.next().is_some() {
                bail!((text.installation_ambiguous)(name));
            }
            first.1
        }
        // Whichever installation backed up last.
        None => installations
            .values()
            .max_by_key(|installation| installation.snapshots.last().map(|s| s.time))
            .context(text.no_snapshot)?,
    };
    let snapshot = back
        .checked_sub(1)
        .and_then(|index| chosen.snapshots.iter().rev().nth(index))
        .context(text.no_snapshot)?;
    Ok((&chosen.label, snapshot))
}

/// Where a stored path goes inside the staging directory.
fn staged_path(dir: &Path, stored: &str) -> Result<PathBuf> {
    if !valid_path(stored) {
        bail!(i18n::t().backup.damaged);
    }
    let relative = match stored.strip_prefix("~/") {
        Some(rest) => format!("home/{rest}"),
        None => match stored.strip_prefix('/') {
            Some(rest) => format!("root/{rest}"),
            None => stored.to_string(),
        },
    };
    Ok(dir.join(relative))
}

/// Writes every file of `snapshot` under `dir`, which must not exist yet.
/// Returns each stored path with where it was staged.
///
/// The directory is created here, private, so nothing in it predates this
/// call: no file to overwrite and no link to follow. Files are created
/// exclusively and readable by the owner only, whatever mode was stored.
pub fn stage(
    contents: &Contents,
    snapshot: &Snapshot,
    dir: &Path,
) -> Result<Vec<(String, PathBuf)>> {
    let targets: Vec<(&FileRef, PathBuf)> = snapshot
        .files
        .iter()
        .map(|file| Ok((file, staged_path(dir, &file.path)?)))
        .collect::<Result<_>>()?;
    // Where the directory is created matters as much as how: in a parent
    // that other users may write to, it could be swapped for a link to
    // somewhere else between being created and being filled. A sticky
    // directory such as /tmp does not allow that, so it is accepted.
    let parent = dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mode = std::fs::metadata(parent)
        .with_context(|| (i18n::t().backup.restore_dir_exists)(&dir.display().to_string()))?
        .mode();
    if mode & 0o022 != 0 && mode & 0o1000 == 0 {
        bail!((i18n::t().backup.restore_parent_shared)(
            &parent.display().to_string()
        ));
    }
    let mut private = DirBuilder::new();
    private.mode(0o700);
    private
        .create(dir)
        .with_context(|| (i18n::t().backup.restore_dir_exists)(&dir.display().to_string()))?;
    private.recursive(true);
    let mut staged = Vec::new();
    for (file, target) in targets {
        let bytes = contents.content(file).context(i18n::t().backup.damaged)?;
        if let Some(parent) = target.parent() {
            private.create(parent)?;
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)?
            .write_all(bytes)?;
        staged.push((file.path.clone(), target));
    }
    Ok(staged)
}

/// Adds the tabs and mirrors of `snapshot` that this installation does not
/// have. Nothing saved here is removed or changed: a tab is the same tab
/// when host and name match, a mirror when host and remote port match.
/// Returns how many of each were added.
pub fn merge_state(
    store: &Store,
    contents: &Contents,
    snapshot: &Snapshot,
) -> Result<(usize, usize)> {
    fn records<T: serde::de::DeserializeOwned>(
        contents: &Contents,
        snapshot: &Snapshot,
        path: &str,
    ) -> Result<Vec<T>> {
        let Some(file) = snapshot.files.iter().find(|file| file.path == path) else {
            return Ok(vec![]);
        };
        let bytes = contents.content(file).context(i18n::t().backup.damaged)?;
        serde_json::from_slice(bytes).context(i18n::t().backup.damaged)
    }
    let mut sessions = store.load()?;
    let mut tunnels = store.load_tunnels()?;
    let (before_sessions, before_tunnels) = (sessions.len(), tunnels.len());
    for session in records::<SavedSession>(contents, snapshot, "assh/sessions.json")? {
        // What comes from a backup is checked like anything read from disk.
        session.validate()?;
        if !sessions
            .iter()
            .any(|known| known.host == session.host && known.name == session.name)
        {
            sessions.push(session);
        }
    }
    for tunnel in records::<SavedTunnel>(contents, snapshot, "assh/tunnels.json")? {
        tunnel.validate()?;
        if !tunnels
            .iter()
            .any(|known| known.host == tunnel.host && known.remote_port == tunnel.remote_port)
        {
            tunnels.push(tunnel);
        }
    }
    // One write for both lists: tabs are never merged without the mirrors.
    store.save_all(&sessions, &tunnels)?;
    Ok((
        sessions.len() - before_sessions,
        tunnels.len() - before_tunnels,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::archive::tests::entry;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn contents() -> Contents {
        let mut contents = Contents::default();
        contents.add_snapshot(
            "aa11",
            "laptop",
            10,
            &[entry("~/.ssh/config", b"old laptop\n")],
        );
        contents.add_snapshot(
            "aa11",
            "laptop",
            30,
            &[
                entry("~/.ssh/config", b"Host prod\n"),
                entry("~/.ssh/id_ed25519", b"LAPTOP KEY"),
                entry("/etc/ssh/extra", b"EXTRA"),
                entry(
                    "assh/sessions.json",
                    br#"[{"host":"prod","name":"assh-1"}]"#,
                ),
            ],
        );
        contents.add_snapshot(
            "bb22",
            "desktop",
            20,
            &[entry("~/.ssh/config", b"desktop\n")],
        );
        contents
    }
    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_newest_snapshot_is_the_default_and_others_are_chosen_by_name_and_age() {
        let contents = contents();
        let (label, snapshot) = select(&contents, None, 1).unwrap();
        assert_eq!((label, snapshot.time), ("laptop", 30));
        assert_eq!(select(&contents, None, 2).unwrap().1.time, 10);
        assert_eq!(select(&contents, Some("desktop"), 1).unwrap().1.time, 20);
        assert_eq!(select(&contents, Some("bb"), 1).unwrap().0, "desktop");
        assert!(select(&contents, Some("desktop"), 2).is_err());
        assert!(select(&contents, Some("phone"), 1).is_err());
        assert!(select(&contents, None, 0).is_err());
        // A prefix that fits two installations is not guessed.
        let mut twins = Contents::default();
        twins.add_snapshot("ab01", "one", 1, &[]);
        twins.add_snapshot("ab02", "two", 2, &[]);
        assert!(select(&twins, Some("ab"), 1).is_err());
        assert_eq!(select(&twins, Some("ab02"), 1).unwrap().0, "two");
        assert!(select(&Contents::default(), None, 1).is_err());
    }

    #[test]
    fn files_are_staged_privately_under_a_new_directory() {
        let contents = contents();
        let (_, snapshot) = select(&contents, None, 1).unwrap();
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("restore");
        let staged = stage(&contents, snapshot, &dir).unwrap();
        assert_eq!(staged.len(), 4);
        assert_eq!(
            fs::read(dir.join("home/.ssh/id_ed25519")).unwrap(),
            b"LAPTOP KEY"
        );
        assert_eq!(
            fs::read(dir.join("home/.ssh/config")).unwrap(),
            b"Host prod\n"
        );
        assert_eq!(fs::read(dir.join("root/etc/ssh/extra")).unwrap(), b"EXTRA");
        assert!(dir.join("assh/sessions.json").is_file());
        for path in [
            &dir,
            &dir.join("home"),
            &dir.join("home/.ssh"),
            &dir.join("root/etc"),
        ] {
            assert_eq!(mode(path), 0o700, "{path:?}");
        }
        for (_, path) in &staged {
            assert_eq!(mode(path), 0o600, "{path:?}");
            assert!(path.starts_with(&dir));
        }
        // Only the staging directory appeared.
        let entries: Vec<_> = fs::read_dir(base.path()).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn an_existing_directory_is_never_written_into() {
        let contents = contents();
        let (_, snapshot) = select(&contents, None, 1).unwrap();
        let base = tempfile::tempdir().unwrap();
        fs::write(base.path().join("precious"), "keep").unwrap();
        assert!(stage(&contents, snapshot, base.path()).is_err());
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 1);
        // A link standing where the directory would go is not followed.
        let elsewhere = tempfile::tempdir().unwrap();
        let link = base.path().join("link");
        std::os::unix::fs::symlink(elsewhere.path(), &link).unwrap();
        assert!(stage(&contents, snapshot, &link).is_err());
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_parent_other_users_can_write_to_is_refused_unless_it_is_sticky() {
        let contents = contents();
        let (_, snapshot) = select(&contents, None, 1).unwrap();
        let base = tempfile::tempdir().unwrap();
        let shared = base.path().join("shared");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(stage(&contents, snapshot, &shared.join("restore")).is_err());
        assert_eq!(fs::read_dir(&shared).unwrap().count(), 0);
        // With the sticky bit only the owner of an entry can replace it.
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
        assert!(stage(&contents, snapshot, &shared.join("restore")).is_ok());
        // A parent that does not exist is an error, not a place to create.
        assert!(stage(&contents, snapshot, &base.path().join("no/such/restore")).is_err());
    }

    #[test]
    fn a_path_that_would_leave_the_directory_stops_the_restore_before_it_starts() {
        let mut contents = contents();
        let base = tempfile::tempdir().unwrap();
        for hostile in [
            "~/../outside",
            "/../outside",
            "assh/../../outside",
            "outside",
            "~/a/../../b",
        ] {
            let installation = contents.manifest.installations.get_mut("aa11").unwrap();
            let snapshot = installation.snapshots.last_mut().unwrap();
            snapshot.files[0].path = hostile.into();
            let snapshot = snapshot.clone();
            let dir = base.path().join("restore");
            assert!(stage(&contents, &snapshot, &dir).is_err(), "{hostile}");
            assert!(!dir.exists(), "{hostile} left a directory behind");
        }
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 0);
    }

    #[test]
    fn tabs_and_mirrors_are_added_without_touching_or_duplicating_what_exists() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unlocked(dir.path());
        let mut mine = SavedSession {
            host: "prod".into(),
            name: "assh-1".into(),
            title: None,
        };
        mine.set_title("My own title").unwrap();
        store.save(std::slice::from_ref(&mine)).unwrap();
        store
            .save_tunnels(&[SavedTunnel {
                host: "prod".into(),
                remote_port: 5432,
                local_port: Some(5432),
                enabled: true,
            }])
            .unwrap();
        let mut contents = Contents::default();
        contents.add_snapshot(
            "aa",
            "laptop",
            1,
            &[
                entry(
                    "assh/sessions.json",
                    br#"[{"host":"prod","name":"assh-1","title":"Theirs"},{"host":"dev","name":"assh-2"}]"#,
                ),
                entry(
                    "assh/tunnels.json",
                    br#"[{"host":"prod","remote_port":5432,"local_port":5433,"enabled":false},{"host":"dev","remote_port":6379,"local_port":6379,"enabled":true}]"#,
                ),
            ],
        );
        let snapshot = contents.manifest.installations["aa"].snapshots[0].clone();
        assert_eq!(merge_state(&store, &contents, &snapshot).unwrap(), (1, 1));
        let sessions = store.load().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].display_title(), "My own title");
        assert_eq!(sessions[1].name, "assh-2");
        let tunnels = store.load_tunnels().unwrap();
        assert_eq!(tunnels.len(), 2);
        assert_eq!(tunnels[0].local_port, Some(5432));
        assert!(tunnels[0].enabled);
        // Merging the same snapshot again adds nothing.
        assert_eq!(merge_state(&store, &contents, &snapshot).unwrap(), (0, 0));
        // The merged state is one the store accepts when it is reopened.
        drop(store);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let store = loop {
            match Store::open(dir.path()) {
                Ok(store) => break store,
                Err(_) => assert!(std::time::Instant::now() < deadline),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        store.unlock(&crate::state::test_vault().1).unwrap();
        assert_eq!(store.load_tunnels().unwrap().len(), 2);
    }

    #[test]
    fn invalid_records_in_a_backup_are_refused_and_nothing_is_merged() {
        for (sessions, tunnels) in [
            (r#"[{"host":"-oProxyCommand=x","name":"a"}]"#, "[]"),
            (r#"[{"host":"prod","name":"x; rm -rf ~"}]"#, "[]"),
            (
                r#"[{"host":"ok","name":"fine"}]"#,
                r#"[{"host":"prod","remote_port":0,"local_port":null,"enabled":true}]"#,
            ),
            ("not json", "[]"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open_unlocked(dir.path());
            let mut contents = Contents::default();
            contents.add_snapshot(
                "aa",
                "laptop",
                1,
                &[
                    entry("assh/sessions.json", sessions.as_bytes()),
                    entry("assh/tunnels.json", tunnels.as_bytes()),
                ],
            );
            let snapshot = contents.manifest.installations["aa"].snapshots[0].clone();
            assert!(
                merge_state(&store, &contents, &snapshot).is_err(),
                "{sessions}"
            );
            assert!(store.load().unwrap().is_empty(), "{sessions}");
            assert!(store.load_tunnels().unwrap().is_empty());
        }
    }
}
