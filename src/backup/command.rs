//! The `assh backup` commands.
//!
//! Each one holds the instance lock and asks for the password first: the
//! backup key and the R2 credentials open only with it. Asking, hashing
//! and every request run off the async runtime.

use super::{Account, Done, Enrolled, Job, Settings, collect::Skipped, remote, sync};
use crate::{
    access, i18n,
    remote::ssh::safe_text,
    state::Store,
    vault::{Key, file::VaultFile},
};
use anyhow::{Context, Result, bail};
use clap::Subcommand;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Subcommand)]
pub enum Action {
    /// Connects this installation to a backup: starts a new one, or joins
    /// the one already stored there with a password that opens it.
    Setup,
    /// Backs up now.
    Sync {
        /// Starts a new backup object when the previous one is gone.
        #[arg(long)]
        recreate: bool,
        /// Accepts a backup object older than the last one seen.
        #[arg(long)]
        accept_older: bool,
    },
    /// Shows where the backup is and what it holds.
    Status,
    /// Replaces the backup key; only this installation's password stays
    /// enrolled until the others join again.
    Rekey,
    /// Extracts a snapshot into a new directory, without replacing anything.
    Restore {
        /// The installation to restore, by its name (default: the one that
        /// backed up last).
        #[arg(long, value_name = "NAME")]
        from: Option<String>,
        /// How far back: 1 is the newest snapshot.
        #[arg(long, value_name = "N", default_value_t = 1)]
        snapshot: usize,
        /// The directory to create (default: ~/assh-restore-TIME).
        #[arg(long, value_name = "DIR")]
        to: Option<PathBuf>,
        /// Also adds the snapshot's tabs and mirrors to this installation.
        #[arg(long)]
        tabs: bool,
        /// Accepts a backup object older than the last one seen.
        #[arg(long)]
        accept_older: bool,
    },
}

/// What every backup command starts from.
pub struct Paths {
    pub home: PathBuf,
    pub state_dir: PathBuf,
    /// assh's configuration file.
    pub config: PathBuf,
}

pub async fn run(action: Action, context: Paths) -> Result<()> {
    let store = Store::open(&context.state_dir)?;
    let (password, local) = access::unlock_with_password(&store).await?;
    match action {
        Action::Setup => {
            setup(&store, password, &local).await?;
            report(backup(&store, &context, local, sync::Options::default()).await?)
        }
        Action::Sync {
            recreate,
            accept_older,
        } => {
            let options = sync::Options {
                recreate,
                accept_older,
            };
            report(backup(&store, &context, local, options).await?)
        }
        Action::Status => status(&store, local).await,
        Action::Rekey => rekey(&store, password, local).await,
        Action::Restore {
            from,
            snapshot,
            to,
            tabs,
            accept_older,
        } => {
            let to =
                to.unwrap_or_else(|| context.home.join(format!("assh-restore-{}", super::now())));
            let choice = Choice {
                from,
                back: snapshot,
                accept_older,
            };
            restore(&store, local, choice, to, tabs).await
        }
    }
}

fn vault(store: &Store) -> Result<VaultFile> {
    store.vault().context(i18n::t().msg.vault_locked)
}

fn configured(store: &Store, local: &Key) -> Result<Settings> {
    Settings::load(&vault(store)?, local)?.context(i18n::t().backup.not_configured)
}

/// Asks where the backup lives, enrols this installation and saves the
/// settings. Nothing is written remotely yet.
async fn setup(store: &Store, password: Zeroizing<String>, local: &Key) -> Result<()> {
    let (settings, enrolled) = tokio::task::spawn_blocking(move || {
        let text = &i18n::t().backup;
        eprintln!("{}", text.setup_intro);
        let or = |answer: String, default: &str| {
            if answer.is_empty() {
                default.to_string()
            } else {
                answer
            }
        };
        let default_label = format!(
            "assh-{}",
            crate::vault::hex::encode(&crate::vault::random_bytes(2)?)
        );
        let account = Account {
            endpoint: remote::endpoint(&access::line(text.ask_endpoint)?)?,
            bucket: access::line(text.ask_bucket)?,
            object: or(
                access::line(&(text.ask_object)("assh/backup"))?,
                "assh/backup",
            ),
            access_key_id: access::line(text.ask_access_key)?,
            secret_access_key: access::secret(text.ask_secret)?,
            label: or(
                access::line(&(text.ask_label)(&default_label))?,
                &default_label,
            ),
        };
        super::check_account(&account)?;
        let mut tries = access::attempts_allowed();
        let mut ask = || {
            if tries == 0 {
                bail!(i18n::t().access.too_many_attempts);
            }
            tries -= 1;
            access::secret(text.ask_existing_password)
        };
        let remote = remote::R2::new(&remote::Location {
            endpoint: &account.endpoint,
            bucket: &account.bucket,
            object: &account.object,
            access_key_id: &account.access_key_id,
            secret_access_key: &account.secret_access_key,
        })?;
        super::enrol(&account, &remote, &password, &mut ask)
    })
    .await??;
    // Setting up again for the backup this installation is already in keeps
    // what it knew: who it is there, what it has seen, a re-keying that
    // may still land. Only another backup starts from nothing.
    let mut settings = settings;
    if let Some(previous) = Settings::load(&vault(store)?, local)? {
        settings.inherit(previous);
    }
    store.set_remote(settings.sealed(&vault(store)?, local)?)?;
    let text = &i18n::t().backup;
    println!(
        "{}",
        match enrolled {
            Enrolled::New => text.enrolled_new,
            Enrolled::Joined => text.enrolled_joined,
        }
    );
    Ok(())
}

/// Runs one backup and stores the settings it returns.
async fn backup(
    store: &Store,
    context: &Paths,
    local: Key,
    options: sync::Options,
) -> Result<Done> {
    let job = Job::new(store, context, local, options)?;
    let done = tokio::task::spawn_blocking(move || super::run(job))
        .await??
        .context(i18n::t().backup.not_configured)?;
    store.set_remote(done.sealed.clone())?;
    Ok(done)
}

/// Prints the result of a backup; a failed one is the command's error.
fn report(done: Done) -> Result<()> {
    let text = &i18n::t().backup;
    let report = done.result.map_err(|reason| anyhow::anyhow!(reason))?;
    println!("{}", outcome_text(report.outcome, report.files));
    for (path, reason) in &report.skipped {
        println!(
            "{}",
            (text.skipped)(&safe_text(path), skipped_text(*reason))
        );
    }
    Ok(())
}

pub fn outcome_text(outcome: sync::Outcome, files: usize) -> String {
    let text = &i18n::t().backup;
    match outcome {
        sync::Outcome::Created => (text.created)(files),
        sync::Outcome::Pushed => (text.pushed)(files),
        sync::Outcome::Unchanged => text.unchanged.into(),
    }
}

fn skipped_text(reason: Skipped) -> &'static str {
    let text = &i18n::t().backup;
    match reason {
        Skipped::OutsideHome => text.skipped_outside_home,
        Skipped::OutsideSsh => text.skipped_outside_ssh,
        Skipped::NotRegular => text.skipped_not_regular,
        Skipped::TooLarge => text.skipped_too_large,
        Skipped::LimitReached => text.skipped_limit,
        Skipped::Unresolvable => text.skipped_unresolvable,
        Skipped::Unreadable => text.skipped_unreadable,
    }
}

/// A moment as people read it; the stored value is seconds since 1970.
fn when(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
        .map_or_else(|| seconds.to_string(), |time| time.to_string())
}

/// How the connection that was just used is protected; nothing to say
/// when there was none, or none with a key exchange.
fn transport_line(
    key_exchange: Option<remote::KeyExchange>,
    text: &'static i18n::Text,
) -> Option<&'static str> {
    key_exchange.map(|key_exchange| match key_exchange {
        remote::KeyExchange::PostQuantum => text.backup.status_tls_post_quantum,
        remote::KeyExchange::Classical => text.backup.status_tls_classical,
    })
}

async fn status(store: &Store, local: Key) -> Result<()> {
    let mut settings = configured(store, &local)?;
    let text = &i18n::t().backup;
    println!(
        "{}",
        (text.status_place)(&settings.endpoint, &settings.bucket, &settings.object)
    );
    println!(
        "{}",
        (text.status_installation)(&safe_text(&settings.label))
    );
    println!(
        "{}",
        if settings.last_sync == 0 {
            text.status_never.to_string()
        } else {
            (text.status_last_sync)(&when(settings.last_sync))
        }
    );
    let vault = vault(store)?;
    let (lines, sealed) = tokio::task::spawn_blocking(move || -> Result<_> {
        let text = &i18n::t().backup;
        let seen = settings.generation;
        // Showing an old copy is harmless and useful; it is said to be one.
        let remote = settings.remote()?;
        let fetched = sync::fetch(&mut settings, &remote, true);
        // Said about the connection just made, whatever came of what it
        // carried: also when the backup turns out missing or unreadable.
        let mut lines: Vec<String> = transport_line(remote.key_exchange(), i18n::t())
            .into_iter()
            .map(String::from)
            .collect();
        let opened = match fetched {
            Ok(opened) => opened,
            Err(sync::Failure::Missing) => {
                lines.push(text.status_absent.into());
                return Ok((lines, Ok(None)));
            }
            Err(failure) => return Ok((lines, Err(failure.into()))),
        };
        let (archive, contents) = (opened.archive, opened.contents);
        lines.push((text.status_object)(
            archive.to_bytes().len(),
            contents.manifest.generation,
            archive.slots().len(),
        ));
        for installation in contents.manifest.installations.values() {
            let latest = installation.snapshots.last();
            lines.push((text.status_row)(
                &safe_text(&installation.label),
                installation.snapshots.len(),
                latest.map_or(0, |snapshot| snapshot.files.len()),
                &latest.map_or_else(String::new, |snapshot| when(snapshot.time)),
            ));
        }
        if contents.manifest.generation < seen {
            lines.push((text.rolled_back)(contents.manifest.generation, seen));
        }
        // Looking also learns: what was authenticated here is what the
        // next sync compares against.
        let sealed = settings.sealed(&vault, &local).map(Some);
        Ok((lines, sealed))
    })
    .await??;
    for line in lines {
        println!("{line}");
    }
    if let Some(sealed) = sealed? {
        store.set_remote(sealed)?;
    }
    Ok(())
}

async fn rekey(store: &Store, password: Zeroizing<String>, local: Key) -> Result<()> {
    let mut settings = configured(store, &local)?;
    let vault = vault(store)?;
    // The settings are saved from inside the re-keying, before and after
    // the object is replaced. The store is not shared with the blocking
    // thread, so each save travels back here through a channel.
    let (saves, mut saved) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let (stored, confirm) = std::sync::mpsc::channel::<Result<(), String>>();
    let work = tokio::task::spawn_blocking(move || {
        let remote = settings.remote()?;
        sync::rekey(&mut settings, &remote, &password, &mut |settings| {
            saves
                .send(settings.sealed(&vault, &local)?)
                .map_err(|_| anyhow::anyhow!(i18n::t().backup.interrupted))?;
            confirm
                .recv()
                .map_err(|_| anyhow::anyhow!(i18n::t().backup.interrupted))?
                .map_err(|reason| anyhow::anyhow!(reason))
        })
        .map_err(anyhow::Error::from)
    });
    while let Some(sealed) = saved.recv().await {
        let result = store
            .set_remote(sealed)
            .map_err(|error| format!("{error:#}"));
        if stored.send(result).is_err() {
            break;
        }
    }
    work.await??;
    println!("{}", i18n::t().backup.rekeyed);
    Ok(())
}

/// Which snapshot a restore takes.
struct Choice {
    from: Option<String>,
    back: usize,
    accept_older: bool,
}

async fn restore(store: &Store, local: Key, choice: Choice, to: PathBuf, tabs: bool) -> Result<()> {
    let mut settings = configured(store, &local)?;
    let Choice {
        from,
        back,
        accept_older,
    } = choice;
    let directory = to.clone();
    let vault = vault(store)?;
    let (sealed, restored) = tokio::task::spawn_blocking(move || {
        // An old copy put back is not restored from by accident either.
        let remote = settings.remote()?;
        let contents = sync::fetch(&mut settings, &remote, accept_older)
            .map_err(anyhow::Error::from)?
            .contents;
        let sealed = settings.sealed(&vault, &local)?;
        let restored = (|| {
            let (label, snapshot) = super::restore::select(&contents, from.as_deref(), back)?;
            let (label, snapshot) = (label.to_string(), snapshot.clone());
            let staged = super::restore::stage(&contents, &snapshot, &directory)?;
            Ok::<_, anyhow::Error>((contents, snapshot, label, staged))
        })();
        Ok::<_, anyhow::Error>((sealed, restored))
    })
    .await??;
    // What was authenticated is remembered whether or not the rest worked:
    // a restore that fails must not make an older copy acceptable later.
    store.set_remote(sealed)?;
    let (contents, snapshot, label, staged) = restored?;
    let text = &i18n::t().backup;
    println!(
        "{}",
        (text.restored)(
            &safe_text(&label),
            &when(snapshot.time),
            staged.len(),
            &to.display().to_string()
        )
    );
    for (stored, path) in &staged {
        println!(
            "{}",
            (text.restored_file)(&path.display().to_string(), &safe_text(stored))
        );
    }
    println!("{}", text.restore_note);
    if tabs {
        let (sessions, mirrors) = super::restore::merge_state(store, &contents, &snapshot)?;
        println!("{}", (text.restored_tabs)(sessions, mirrors));
    }
    Ok(())
}

/// The context of a command, from what the command line said.
pub fn context(home: &Path, state_dir: PathBuf, config: Option<&Path>) -> Paths {
    Paths {
        home: home.to_path_buf(),
        state_dir,
        config: super::config_path(home, config),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use remote::KeyExchange;

    #[test]
    fn the_status_names_the_key_exchange_that_was_used_and_no_other() {
        for lang in Lang::ALL {
            let text = lang.text();
            // No connection with a key exchange: nothing to claim.
            assert_eq!(transport_line(None, text), None);
            let hybrid = transport_line(Some(KeyExchange::PostQuantum), text).unwrap();
            assert!(hybrid.contains("TLS 1.3"), "{hybrid}");
            assert!(hybrid.contains("X25519MLKEM768"), "{hybrid}");
            let classical = transport_line(Some(KeyExchange::Classical), text).unwrap();
            assert!(classical.contains("TLS 1.3"), "{classical}");
            assert!(classical.contains("(X25519)"), "{classical}");
            assert!(!classical.contains("MLKEM"), "{classical}");
        }
    }
}
