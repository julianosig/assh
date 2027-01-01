//! `agent browse` as the user the tab runs as. After `su` or `sudo su -`
//! that is another user than the one SSH logged in as, whose files the
//! login user may not read. The agent then starts `agent browse-here` as
//! that user and relays to it: as root by dropping to the user, and
//! otherwise through `sudo -u`, asking the client for the login user's
//! password when sudo wants it. When neither works, the login user lists.
//!
//! No code of assh runs as root for this unless the login user is root:
//! sudo starts the browser as the tab's user directly.
use crate::remote::browse::{Access, Greeting, PASSWORD_LIMIT, greet};
use anyhow::{Context, Result, bail};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use zeroize::Zeroizing;

/// What sudo shows when it wants the password, looked for on its stderr.
/// Without `%`, which sudo would expand.
const PROMPT: &str = "[assh-sudo-password]";
/// What `agent browse-here` writes on stderr once it serves.
pub const READY: &str = "assh-browse-ready";
/// How long sudo has to ask for the password or start the browser.
const START_LIMIT: Duration = Duration::from_secs(20);
/// How many times sudo is started again after giving up on wrong passwords.
const RESTARTS: usize = 2;

/// What the browser's stderr said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// sudo asks for the password.
    Prompt,
    /// The browser serves.
    Ready,
    /// Nothing more will come.
    Closed,
}

/// Reads `stderr` on a thread of its own, telling each prompt and the ready
/// line as they come, and drains it to its end so that the child is never
/// held up writing there.
fn watch(mut stderr: impl Read + Send + 'static) -> mpsc::Receiver<Event> {
    let (events, received) = mpsc::channel();
    std::thread::spawn(move || {
        let mut seen: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut ready = false;
        loop {
            let read = match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            if ready {
                continue;
            }
            seen.extend_from_slice(&chunk[..read]);
            loop {
                let prompt = find(&seen, PROMPT.as_bytes());
                let done = find(&seen, READY.as_bytes());
                let (event, end) = match (prompt, done) {
                    (Some(p), Some(r)) if r < p => (Event::Ready, r + READY.len()),
                    (Some(p), _) => (Event::Prompt, p + PROMPT.len()),
                    (None, Some(r)) => (Event::Ready, r + READY.len()),
                    (None, None) => break,
                };
                seen.drain(..end);
                ready = event == Event::Ready;
                if events.send(event).is_err() || ready {
                    break;
                }
            }
            // Only the tail can still be the start of either.
            let keep = PROMPT.len().max(READY.len());
            if seen.len() > keep {
                seen.drain(..seen.len() - keep);
            }
        }
        let _ = events.send(Event::Closed);
    });
    received
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// How starting the browser as the tab's user ended.
#[derive(Debug)]
pub enum Outcome {
    /// It serves: its output is relayed.
    Ready(Child),
    /// The client chose to go on as the login user.
    Declined,
    /// The login user cannot become the tab's user.
    Denied,
}

/// Starts the browser with `spawn` until it serves. A password goes only
/// to the sudo that asked for it, in answer to its own prompt: each prompt
/// is put to the client as a `password` greeting (`wrong` after a refused
/// one), whose line `read_line` gives; an empty line declines. A sudo that
/// gave up on wrong passwords is started again, [`RESTARTS`] times at most.
pub fn converse(
    spawn: &mut dyn FnMut() -> std::io::Result<Child>,
    read_line: &mut dyn FnMut() -> Result<Option<Zeroizing<Vec<u8>>>>,
    output: &mut impl Write,
    names: (&str, &str),
    limit: Duration,
) -> Result<Outcome> {
    let greeting = |access| Greeting {
        access,
        user: names.0.to_owned(),
        login: names.1.to_owned(),
    };
    let mut refused = false;
    for _ in 0..=RESTARTS {
        let Ok(mut child) = spawn() else {
            return Ok(Outcome::Denied);
        };
        let Some(stderr) = child.stderr.take() else {
            stop(&mut child);
            return Ok(Outcome::Denied);
        };
        let events = watch(stderr);
        let mut answered = false;
        loop {
            match events.recv_timeout(limit) {
                Ok(Event::Ready) => return Ok(Outcome::Ready(child)),
                Ok(Event::Prompt) => {
                    refused |= answered;
                    let access = if refused {
                        Access::Wrong
                    } else {
                        Access::Password
                    };
                    greet(output, &greeting(access))?;
                    let line = match read_line()? {
                        Some(line) if !line.is_empty() => line,
                        _ => {
                            stop(&mut child);
                            return Ok(Outcome::Declined);
                        }
                    };
                    let mut answer = Zeroizing::new(Vec::with_capacity(line.len() + 1));
                    answer.extend_from_slice(&line);
                    answer.push(b'\n');
                    answered = true;
                    // One that stopped reading is told by its stderr ending.
                    if let Some(stdin) = child.stdin.as_mut() {
                        let _ = stdin.write_all(&answer).and_then(|()| stdin.flush());
                    }
                }
                Ok(Event::Closed) => {
                    stop(&mut child);
                    if !answered {
                        return Ok(Outcome::Denied);
                    }
                    refused = true;
                    break;
                }
                Err(_) => {
                    stop(&mut child);
                    return Ok(Outcome::Denied);
                }
            }
        }
    }
    Ok(Outcome::Denied)
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// One line of at most [`PASSWORD_LIMIT`] bytes from standard input, read a
/// byte at a time so that no buffer but this one ever holds it; none at the
/// input's end.
fn password_line() -> Result<Option<Zeroizing<Vec<u8>>>> {
    let mut line = Zeroizing::new(Vec::with_capacity(64));
    loop {
        match crate::platform::read_byte(0)? {
            None => return Ok(None),
            Some(b'\n') => return Ok(Some(line)),
            Some(_) if line.len() == PASSWORD_LIMIT => {
                bail!(crate::i18n::t().msg.browse_request_invalid)
            }
            Some(byte) => line.push(byte),
        }
    }
}

/// The agent binary, where the tab's user can run it: a copy in the login
/// user's share folder, which only that user may change.
#[cfg(target_os = "linux")]
fn shared_copy() -> Result<PathBuf> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let base = crate::platform::share::base()?;
    let exe = std::env::current_exe()?;
    let binary = std::fs::read(&exe)?;
    let target = base.join(format!("assh-{}", env!("CARGO_PKG_VERSION")));
    let owner = crate::platform::effective_uid();
    if let Ok(metadata) = std::fs::symlink_metadata(&target)
        && metadata.is_file()
        && metadata.uid() == owner
        && metadata.mode() & 0o7777 == 0o755
        && std::fs::read(&target).is_ok_and(|copy| copy == binary)
    {
        return Ok(target);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temporary = base.join(format!(".assh-{}-{nanos}", std::process::id()));
    let written = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&temporary)?;
        file.write_all(&binary)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        file.sync_all()?;
        std::fs::rename(&temporary, &target)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written.map(|()| target)
}

#[cfg(not(target_os = "linux"))]
fn shared_copy() -> Result<PathBuf> {
    bail!(crate::i18n::t().os.share_linux_only)
}

/// Starts `agent browse-here` as `user`, starting in the folders of
/// `folders`: dropping to it when the agent is root, else through sudo.
fn spawn_browser(
    user: &crate::platform::Account,
    uid: u32,
    folders: &[u32],
) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    // The agent's own binary may be in a folder only the login user opens.
    let program = shared_copy().map_err(std::io::Error::other)?;
    let mut command = if crate::platform::effective_uid() == 0 {
        let mut command = Command::new(program);
        // The standard library clears the groups when dropping from root.
        command.uid(uid).gid(user.gid);
        command
    } else {
        let mut command = Command::new("sudo");
        command
            .args(["-S", "-p", PROMPT, "-u", &user.name, "--"])
            .arg(program);
        command
    };
    command
        .args(["agent", "browse-here", "--home"])
        .arg(&user.home);
    for pid in folders {
        command.arg("--start").arg(pid.to_string());
    }
    command
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Relays between the client and the browser until the browser is done.
fn relay(mut child: Child, output: &mut impl Write) -> Result<()> {
    let mut stdin = child
        .stdin
        .take()
        .context(crate::i18n::t().msg.ssh_input_closed)?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut stdin);
    });
    let mut from = child
        .stdout
        .take()
        .context(crate::i18n::t().msg.ssh_no_stdout)?;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = from.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        output.write_all(&chunk[..read])?;
        output.flush()?;
    }
    child.wait()?;
    Ok(())
}

/// `agent browse <session>`: as the tab's user when the agent can become
/// it, else as the login user, saying which first.
pub fn browse(runtime: &Path, session: &str) -> Result<()> {
    let mut output = std::io::stdout();
    let owner = crate::platform::effective_uid();
    let login = crate::platform::account(owner);
    let login_name = login
        .as_ref()
        .map_or_else(|| owner.to_string(), |account| account.name.clone());
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| login.map(|account| account.home))
        .unwrap_or_else(|| PathBuf::from("/"));
    // Where the system cannot tell who the tab runs as, the login user.
    let tab = crate::agent::shell_pid(runtime, session).map(|shell| {
        crate::platform::share::tab(shell).unwrap_or(crate::platform::share::Tab {
            uid: owner,
            folders: vec![shell],
        })
    });
    let folders = tab
        .as_ref()
        .map_or_else(Vec::new, |tab| tab.folders.clone());
    let serve_as_login = |access, user: &str, output: &mut std::io::Stdout| -> Result<()> {
        greet(
            output,
            &Greeting {
                access,
                user: user.to_owned(),
                login: login_name.clone(),
            },
        )?;
        crate::remote::browse::serve(std::io::stdin().lock(), output, &home, || {
            directories(&folders)
        })
    };
    let Some(tab) = tab.filter(|tab| tab.uid != owner) else {
        return serve_as_login(Access::Own, &login_name, &mut output);
    };
    let Some(user) = crate::platform::account(tab.uid) else {
        return serve_as_login(Access::Denied, &tab.uid.to_string(), &mut output);
    };
    let outcome = converse(
        &mut || spawn_browser(&user, tab.uid, &tab.folders),
        &mut password_line,
        &mut output,
        (&user.name, &login_name),
        START_LIMIT,
    )?;
    match outcome {
        Outcome::Ready(child) => {
            greet(
                &mut output,
                &Greeting {
                    access: Access::User,
                    user: user.name.clone(),
                    login: login_name.clone(),
                },
            )?;
            relay(child, &mut output)
        }
        Outcome::Declined => serve_as_login(Access::Login, &user.name, &mut output),
        Outcome::Denied => serve_as_login(Access::Denied, &user.name, &mut output),
    }
}

/// The working folders of `pids` that the system shows.
fn directories(pids: &[u32]) -> Vec<PathBuf> {
    pids.iter()
        .filter_map(|&pid| crate::platform::process_directory(pid))
        .collect()
}

/// `agent browse-here`: serves the browser as whoever runs it, which the
/// agent made the tab's user, with `~` as `home`.
pub fn browse_here(home: &Path, start: &[u32]) -> Result<()> {
    let mut stderr = std::io::stderr();
    writeln!(stderr, "{READY}")?;
    stderr.flush()?;
    crate::remote::browse::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        home,
        || directories(start),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A stand-in for sudo: a shell script with the same pipes.
    fn script(body: &str) -> std::io::Result<Child> {
        Command::new("/bin/sh")
            .args(["-c", body])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }

    /// sudo that wants `secret` and gives three tries.
    const SUDO: &str = "i=0; while [ $i -lt 3 ]; do printf 'Password? [assh-sudo-password]' >&2; read -r p || exit 1; if [ \"$p\" = secret ]; then printf 'assh-browse-ready\\n' >&2; exec cat; fi; printf 'Sorry, try again.\\n' >&2; i=$((i+1)); done; exit 1";

    /// Runs the conversation with `lines` typed in turn; gives its outcome
    /// and the greetings it sent.
    fn run(scripts: &[&str], lines: &[&str], limit: Duration) -> (Outcome, Vec<Access>, usize) {
        let mut scripts: VecDeque<String> = scripts.iter().map(|s| (*s).to_owned()).collect();
        let mut lines: VecDeque<Zeroizing<Vec<u8>>> = lines
            .iter()
            .map(|line| Zeroizing::new(line.as_bytes().to_vec()))
            .collect();
        let mut output = Vec::new();
        let mut spawned = 0;
        let outcome = converse(
            &mut || {
                spawned += 1;
                script(&scripts.pop_front().unwrap_or_else(|| "exit 1".into()))
            },
            &mut || Ok(lines.pop_front()),
            &mut output,
            ("bob", "alice"),
            limit,
        )
        .unwrap();
        let greetings = output
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                let greeting: Greeting = serde_json::from_slice(line).unwrap();
                assert_eq!(
                    (greeting.user.as_str(), greeting.login.as_str()),
                    ("bob", "alice")
                );
                greeting.access
            })
            .collect();
        (outcome, greetings, spawned)
    }

    fn ready(outcome: Outcome) -> Child {
        match outcome {
            Outcome::Ready(child) => child,
            other => panic!("{other:?}"),
        }
    }

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn sudo_without_a_password_starts_the_browser_at_once() {
        let (outcome, greetings, _) =
            run(&["printf 'assh-browse-ready\\n' >&2; exec cat"], &[], LIMIT);
        let mut child = ready(outcome);
        assert!(greetings.is_empty());
        child.stdin.take().unwrap().write_all(b"passed\n").unwrap();
        let mut echoed = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut echoed)
            .unwrap();
        assert_eq!(echoed, "passed\n");
        child.wait().unwrap();
    }

    #[test]
    fn a_refused_password_is_asked_for_again_and_the_right_one_goes_on() {
        let (outcome, greetings, spawned) = run(&[SUDO], &["wrong", "secret"], LIMIT);
        let mut child = ready(outcome);
        assert_eq!(greetings, [Access::Password, Access::Wrong]);
        assert_eq!(spawned, 1);
        // What comes next reaches the browser, not sudo.
        child.stdin.take().unwrap().write_all(b"{}\n").unwrap();
        let mut echoed = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut echoed)
            .unwrap();
        assert_eq!(echoed, "{}\n");
        child.wait().unwrap();
    }

    #[test]
    fn a_sudo_that_gave_up_is_started_again_and_only_answered_when_it_asks() {
        let (outcome, greetings, spawned) = run(&[SUDO, SUDO], &["a", "b", "c", "secret"], LIMIT);
        stop(&mut ready(outcome));
        assert_eq!(
            greetings,
            [
                Access::Password,
                Access::Wrong,
                Access::Wrong,
                Access::Wrong
            ]
        );
        assert_eq!(spawned, 2);
        // Passwordless by the second try: nothing typed is sent to it.
        let (outcome, greetings, spawned) = run(
            &[
                "printf '[assh-sudo-password]' >&2; read -r p; exit 1",
                "printf 'assh-browse-ready\\n' >&2; exec cat",
            ],
            &["wrong", "never sent"],
            LIMIT,
        );
        let mut child = ready(outcome);
        assert_eq!((greetings, spawned), (vec![Access::Password], 2));
        drop(child.stdin.take());
        let mut first = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut first)
            .unwrap();
        assert_eq!(first, "");
        child.wait().unwrap();
    }

    #[test]
    fn an_empty_answer_declines_and_no_sudo_rights_is_denied() {
        let (outcome, greetings, _) = run(&[SUDO], &[""], LIMIT);
        assert!(matches!(outcome, Outcome::Declined), "{outcome:?}");
        assert_eq!(greetings, [Access::Password]);
        let (outcome, _, _) = run(&[SUDO], &[], LIMIT);
        assert!(matches!(outcome, Outcome::Declined), "{outcome:?}");
        let (outcome, greetings, spawned) = run(
            &["printf 'alice is not in the sudoers file.\\n' >&2; exit 1"],
            &["secret"],
            LIMIT,
        );
        assert!(matches!(outcome, Outcome::Denied), "{outcome:?}");
        assert_eq!((greetings, spawned), (vec![], 1));
    }

    #[test]
    fn a_sudo_that_says_nothing_in_time_is_denied() {
        let (outcome, greetings, _) = run(&["sleep 5"], &[], Duration::from_millis(200));
        assert!(matches!(outcome, Outcome::Denied), "{outcome:?}");
        assert!(greetings.is_empty());
    }

    /// Gives its pieces one read each.
    struct Pieces(VecDeque<&'static [u8]>);
    impl Read for Pieces {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let Some(piece) = self.0.pop_front() else {
                return Ok(0);
            };
            buffer[..piece.len()].copy_from_slice(piece);
            Ok(piece.len())
        }
    }

    #[test]
    fn the_prompt_and_the_ready_line_are_found_across_reads() {
        let pieces = [
            &b"Sorry [assh-su"[..],
            b"do-password]noise [assh-sudo-password][assh-sudo-pass",
            b"word] assh-brow",
            b"se-ready\n[assh-sudo-password]",
        ];
        let events = watch(Pieces(pieces.into_iter().collect()));
        let got: Vec<Event> = events.iter().collect();
        assert_eq!(
            got,
            [
                Event::Prompt,
                Event::Prompt,
                Event::Prompt,
                Event::Ready,
                Event::Closed
            ]
        );
    }
}
