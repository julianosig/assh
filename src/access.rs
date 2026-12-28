//! Asking for the access password on the terminal: the first password of a
//! state directory, and the one that unlocks it on every start.
//!
//! The password is read without echo when standard input is a terminal.
//! Otherwise one line of standard input is the password, so a service
//! manager can supply it; it is never taken from arguments or from the
//! environment, where other processes could read it.
//!
//! Everything here blocks, and checking a password runs Argon2id: callers
//! on the async runtime use [`unlock`], which moves the work off it.

use crate::{
    i18n,
    state::Store,
    vault::{self, Key, Weak, file::VaultFile},
};
use anyhow::{Result, bail};
use std::io::{BufRead, IsTerminal, Write};
use zeroize::Zeroizing;

/// How many wrong passwords a terminal session may enter before assh exits.
/// It is no defence: whoever has the vault file guesses offline. It only
/// keeps a mistyped password from ending the program at once.
const ATTEMPTS: usize = 3;

/// Shows the name above the first prompt, when a person is there to see
/// both: a password piped in, or messages sent to a file, get nothing new.
/// It is only decoration, so a terminal that refuses it stops nothing.
fn banner() {
    if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        let mut error = std::io::stderr();
        let _ = error
            .write_all(crate::ui::wordmark_ansi(i18n::t().ui.workspace_word).as_bytes())
            .and_then(|()| error.flush());
    }
}

/// Asks for the password of `store` and unlocks it, creating the vault the
/// first time. Returns the local key for work that needs more than the
/// saved state.
pub async fn unlock(store: &Store) -> Result<Key> {
    Ok(unlock_as(store, false).await?.1)
}

/// Like [`unlock`], with the name above the prompt: how the workspace
/// starts.
pub async fn unlock_workspace(store: &Store) -> Result<Key> {
    Ok(unlock_as(store, true).await?.1)
}

/// Like [`unlock`], also returning the password itself, for the one thing
/// that needs it: wrapping another key under it.
pub async fn unlock_with_password(store: &Store) -> Result<(Zeroizing<String>, Key)> {
    unlock_as(store, false).await
}

async fn unlock_as(store: &Store, named: bool) -> Result<(Zeroizing<String>, Key)> {
    // From here on this process holds a password and keys.
    crate::platform::disable_core_dumps()?;
    let existing = store.vault();
    let (password, created, local) = tokio::task::spawn_blocking(move || {
        // Written where blocking is allowed, like the prompt under it.
        if named {
            banner();
        }
        match existing {
            Some(vault) => {
                let (password, local) = ask_password(&vault)?;
                Ok::<_, anyhow::Error>((password, None, local))
            }
            None => {
                let text = &i18n::t().access;
                eprintln!("{}", (text.intro)(vault::MIN_PASSWORD_CHARS));
                let password = choose()?;
                let (vault, local) = VaultFile::create(&password)?;
                Ok((password, Some(vault), local))
            }
        }
    })
    .await??;
    match created {
        Some(vault) => store.install(vault, &local)?,
        None => store.unlock(&local)?,
    }
    Ok((password, local))
}

/// Replaces the password of `store`: asks for the current one, then for
/// the new one twice. The saved state moves under a new key as well, so the
/// old password and an old copy of the vault open nothing saved afterwards.
pub async fn change(store: &Store) -> Result<()> {
    let Some(vault) = store.vault() else {
        // Choosing the first password is the same act.
        unlock(store).await?;
        return Ok(());
    };
    crate::platform::disable_core_dumps()?;
    let (vault, local, old_state) = tokio::task::spawn_blocking(move || {
        let local = ask(&vault)?;
        let old_state = vault.state_key(&local);
        let password = choose()?;
        let (mut vault, local) = vault.rekeyed(&local, &password)?;
        // The backup must keep opening with this installation's password.
        crate::backup::password_changed(&mut vault, &local, &password)?;
        Ok::<_, anyhow::Error>((vault, local, old_state))
    })
    .await??;
    // Earlier states are sealed under the old password: they go first, and
    // if they cannot, the old password stays.
    tokio::task::block_in_place(|| store.forget_history())?;
    store.install(vault, &local)?;
    // The last tab's hint was written under the old key. The new password
    // is in place whatever happens here, so a failure is only reported.
    if let Err(error) = tokio::task::block_in_place(|| store.carry_last_over(&old_state)) {
        eprintln!("{}", (i18n::t().ui.last_not_saved)(&error.to_string()));
    }
    println!("{}", i18n::t().access.changed);
    if store.has_backup() {
        println!("{}", i18n::t().backup.password_changed_note);
    }
    Ok(())
}

/// Asks for the password of an existing vault until it opens.
pub fn ask(vault: &VaultFile) -> Result<Key> {
    Ok(ask_password(vault)?.1)
}

fn ask_password(vault: &VaultFile) -> Result<(Zeroizing<String>, Key)> {
    let text = &i18n::t().access;
    for _ in 0..attempts() {
        let password = secret(text.password)?;
        if let Some(local) = vault.unlock(&password)? {
            return Ok((password, local));
        }
        eprintln!("{}", text.wrong);
    }
    bail!(text.too_many_attempts)
}

/// Asks for a new password until one is acceptable and typed twice alike.
pub fn choose() -> Result<Zeroizing<String>> {
    let text = &i18n::t().access;
    for _ in 0..attempts() {
        let password = secret(text.new_password)?;
        if let Err(weak) = vault::check_new_password(&password) {
            eprintln!("{}", weak_text(weak));
            continue;
        }
        if *secret(text.repeat_password)? == *password {
            return Ok(password);
        }
        eprintln!("{}", text.mismatch);
    }
    bail!(text.cancelled)
}

pub fn weak_text(weak: Weak) -> String {
    let text = &i18n::t().access;
    match weak {
        Weak::TooShort => (text.too_short)(vault::MIN_PASSWORD_CHARS),
        Weak::TooLong => text.too_long.into(),
        Weak::Repeated => text.repeated.into(),
        Weak::Unprintable => text.unprintable.into(),
    }
}

/// Standard input that is not a terminal gets one try: there is nobody to
/// ask again, and reading on would consume lines meant for something else.
fn attempts() -> usize {
    if std::io::stdin().is_terminal() {
        ATTEMPTS
    } else {
        1
    }
}

/// How many tries an interactive question gets.
pub fn attempts_allowed() -> usize {
    attempts()
}

/// Reads one secret without showing it; `label` is shown when someone is
/// there to see it.
pub fn secret(label: &str) -> Result<Zeroizing<String>> {
    if std::io::stdin().is_terminal() {
        read_terminal(label)
    } else {
        read_line(std::io::stdin().lock())
    }
}

/// Reads one line that is not secret, such as a bucket name.
pub fn line(label: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        eprint!("{label}");
        std::io::stderr().flush()?;
    }
    Ok(read_line(std::io::stdin().lock())?.trim().to_string())
}

/// One line of `input` without its line ending. An input that ends before
/// any line is an error, not an empty password.
fn read_line(mut input: impl BufRead) -> Result<Zeroizing<String>> {
    let mut line = Zeroizing::new(String::new());
    if input.read_line(&mut line)? == 0 {
        bail!(i18n::t().access.required);
    }
    let length = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(length);
    Ok(line)
}

/// Restores the terminal mode on every way out of [`read_terminal`].
struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        // Still raw here, so the line ends explicitly.
        eprint!("\r\n");
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn read_terminal(label: &str) -> Result<Zeroizing<String>> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
    // Raw mode comes first: once the label is visible, whatever is typed
    // must already arrive unechoed and key by key.
    crossterm::terminal::enable_raw_mode()?;
    let _raw = Raw;
    let mut error = std::io::stderr();
    write!(error, "{label}")?;
    error.flush()?;
    let mut password = Zeroizing::new(String::new());
    // One byte at a time: what is typed after the Enter stays in the
    // terminal for the dashboard, instead of in a reader's buffer.
    let mut decoder = crate::ui::input::Decoder::default();
    loop {
        let Some(event) = decoder.next() else {
            let wait = decoder
                .escape_deadline()
                .map(|deadline| deadline.saturating_duration_since(std::time::Instant::now()));
            if crate::platform::wait_readable(0, wait)? {
                match crate::platform::read_byte(0)? {
                    Some(byte) => decoder.feed(&[byte], std::time::Instant::now()),
                    None => bail!(i18n::t().access.cancelled),
                }
            } else {
                decoder.expire(std::time::Instant::now());
            }
            continue;
        };
        let Event::Key(key) = event else { continue };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        match key.code {
            KeyCode::Enter => return Ok(password),
            KeyCode::Esc => bail!(i18n::t().access.cancelled),
            KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                bail!(i18n::t().access.cancelled)
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                password.clear();
            }
            KeyCode::Backspace => {
                password.pop();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                password.push(c);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_standard_input_is_the_password_without_its_ending() {
        for (input, expected) in [
            ("a long password\n", "a long password"),
            ("a long password\r\n", "a long password"),
            ("no newline at the end", "no newline at the end"),
            ("  spaces are kept  \n", "  spaces are kept  "),
            ("\n", ""),
        ] {
            assert_eq!(&**read_line(input.as_bytes()).unwrap(), expected);
        }
    }

    #[test]
    fn several_lines_are_read_one_at_a_time() {
        let mut input = "first password\nsecond password\n".as_bytes();
        assert_eq!(&**read_line(&mut input).unwrap(), "first password");
        assert_eq!(&**read_line(&mut input).unwrap(), "second password");
    }

    #[test]
    fn an_input_that_ends_is_not_an_empty_password() {
        let error = read_line(&b""[..]).unwrap_err();
        assert_eq!(error.to_string(), i18n::t().access.required);
    }

    #[test]
    fn every_weakness_has_its_own_explanation() {
        let texts: Vec<_> = [
            Weak::TooShort,
            Weak::TooLong,
            Weak::Repeated,
            Weak::Unprintable,
        ]
        .into_iter()
        .map(weak_text)
        .collect();
        assert!(texts[0].contains("12"));
        assert_ne!(texts[1], texts[2]);
    }
}
