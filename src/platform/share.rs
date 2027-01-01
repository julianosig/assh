//! Delivers uploads to the user who is actually using the session.
//!
//! It is common to log in over SSH as one user and switch to another with
//! `su`/`sudo -u`. The foreground program (for example, Claude Code) then runs
//! as that second user and cannot read the SSH user's private files. When that
//! happens, the upload goes to `/tmp/assh-share-<uid>` and the SSH owner grants
//! access to that user only: `chown` when root, a POSIX ACL otherwise.

#![cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "recipient selection only runs on the Linux agent but is unit-tested everywhere"
    )
)]

use std::{path::Path, time::SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recipient {
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub pgrp: i32,
    /// The session it belongs to: its own pid when it leads one.
    pub sid: i32,
    pub tty_nr: i32,
    pub tpgid: i32,
    pub uid: u32,
    pub gid: u32,
    pub argv: Vec<String>,
}

/// Fields of `/proc/<pid>/stat`: (ppid, pgrp, session, tty_nr, tpgid).
pub fn parse_stat(stat: &str) -> Option<(i32, i32, i32, i32, i32)> {
    // `comm` is in parentheses and may hold spaces or ')'.
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // state ppid pgrp session tty_nr tpgid
    Some((
        fields.get(1)?.parse().ok()?,
        fields.get(2)?.parse().ok()?,
        fields.get(3)?.parse().ok()?,
        fields.get(4)?.parse().ok()?,
        fields.get(5)?.parse().ok()?,
    ))
}

/// Effective UID/GID from the `Uid:`/`Gid:` lines of `/proc/<pid>/status`.
pub fn parse_ids(status: &str) -> Option<(u32, u32)> {
    let field = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|ids| ids.split_whitespace().nth(1))
            .and_then(|id| id.parse().ok())
    };
    Some((field("Uid:")?, field("Gid:")?))
}

fn is_agent(proc: &Proc, owner: u32) -> bool {
    proc.uid == owner
        && proc.argv.len() >= 3
        && proc.argv.last().is_some_and(|arg| arg == "serve")
        && proc.argv.iter().any(|arg| arg == "agent")
        && Path::new(&proc.argv[0])
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("assh"))
}

/// Shells that are not listed in `/etc/shells` on every system.
pub const USUAL_SHELLS: &[&str] = &[
    "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "ash",
];

/// Whether `proc` is a shell: its program, a login shell's leading `-`
/// left out, is one of `shells`.
fn is_shell(proc: &Proc, shells: &[String]) -> bool {
    proc.argv.first().is_some_and(|program| {
        let program = program.strip_prefix('-').unwrap_or(program);
        let name = Path::new(program)
            .file_name()
            .map(|name| name.to_string_lossy());
        name.is_some_and(|name| shells.iter().any(|shell| *shell == name))
    })
}

/// What the terminal of a tab's shell is running, as [`current`] finds it.
#[derive(Debug, Clone, Copy)]
pub struct Current<'a> {
    /// What leads the foreground, in the innermost terminal.
    pub leader: &'a Proc,
    /// The nearest shell at or above `leader`, the tab's own at most.
    pub shell: &'a Proc,
}

impl<'a> Current<'a> {
    /// The process whose user the tab is running as: the foreground's,
    /// except that a command run as root by `sudo` from another user's
    /// shell leaves that shell's.
    pub fn account(&self) -> &'a Proc {
        if self.leader.uid == 0 && self.shell.uid != 0 {
            self.shell
        } else {
            self.leader
        }
    }

    pub fn uid(&self) -> u32 {
        self.account().uid
    }
}

/// What the terminal of the tab's `shell` runs in its foreground. A program
/// such as `sudo` (with `use_pty`) or `su --pty` runs what it starts on a
/// terminal of its own, which then is followed: only through the
/// foreground group, and only when exactly one such terminal is there.
pub fn current<'a>(procs: &'a [Proc], shell: &'a Proc, shells: &[String]) -> Option<Current<'a>> {
    let mut terminal = shell;
    let mut leader = None;
    for _ in 0..8 {
        if terminal.tty_nr == 0 || terminal.tpgid <= 0 {
            break;
        }
        let group: Vec<&Proc> = procs
            .iter()
            .filter(|p| p.pgrp == terminal.tpgid && p.tty_nr == terminal.tty_nr)
            .collect();
        let Some(first) = group.iter().min_by_key(|p| p.pid != terminal.tpgid) else {
            break;
        };
        leader = Some(*first);
        let inner: Vec<&Proc> = procs
            .iter()
            .filter(|p| {
                p.pid == p.sid
                    && p.tty_nr != 0
                    && p.tty_nr != terminal.tty_nr
                    && p.tpgid > 0
                    && group.iter().any(|member| member.pid == p.ppid)
            })
            .collect();
        match inner[..] {
            [one] => terminal = one,
            _ => break,
        }
    }
    let leader = leader?;
    let mut above = leader;
    for _ in 0..64 {
        if above.pid == shell.pid || is_shell(above, shells) {
            return Some(Current {
                leader,
                shell: above,
            });
        }
        above = procs.iter().find(|p| p.pid == above.ppid)?;
    }
    None
}

/// The basenames of the shells `/etc/shells` lists, and the usual ones.
pub fn parse_shells(text: &str) -> Vec<String> {
    let listed = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .filter_map(|line| Path::new(line).file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let mut shells: Vec<String> = USUAL_SHELLS
        .iter()
        .map(|shell| (*shell).to_owned())
        .chain(listed)
        .collect();
    shells.sort();
    shells.dedup();
    shells
}

/// Who a tab's terminal runs as, for the file browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub uid: u32,
    /// The processes whose working folders to start in, best first.
    pub folders: Vec<u32>,
}

/// The user a file shared with the foreground goes to, when it must be
/// shared at all: the owner itself and root can already read it.
fn recipient_of(current: &Current<'_>, owner: u32) -> Option<Recipient> {
    let account = current.account();
    Some(Recipient {
        uid: account.uid,
        gid: account.gid,
    })
    .filter(|r| r.uid != owner && r.uid != 0)
}

/// Picks the foreground user of the most recently used assh terminal.
/// `last_input` returns the atime of the session shell's terminal.
pub fn choose(
    procs: &[Proc],
    owner: u32,
    shells: &[String],
    last_input: impl Fn(&Proc) -> Option<SystemTime>,
) -> Option<Recipient> {
    let agents: Vec<i32> = procs
        .iter()
        .filter(|p| is_agent(p, owner))
        .map(|p| p.pid)
        .collect();
    procs
        .iter()
        .filter(|shell| agents.contains(&shell.ppid) && shell.tty_nr != 0 && shell.tpgid > 0)
        .filter_map(|shell| Some((last_input(shell)?, current(procs, shell, shells)?)))
        .max_by_key(|(time, _)| *time)
        .and_then(|(_, current)| recipient_of(&current, owner))
}

const ACL_USER_OBJ: u16 = 0x01;
const ACL_USER: u16 = 0x02;
const ACL_GROUP_OBJ: u16 = 0x04;
const ACL_MASK: u16 = 0x10;
const ACL_OTHER: u16 = 0x20;
const ACL_UNDEFINED_ID: u32 = u32::MAX;

/// Value of `system.posix_acl_access`: the owner gets `owner`, `uid` gets `granted`, everyone else gets no access.
pub fn acl_xattr(uid: u32, owner: u16, granted: u16) -> Vec<u8> {
    let mut bytes = 2u32.to_le_bytes().to_vec();
    for (tag, perm, id) in [
        (ACL_USER_OBJ, owner, ACL_UNDEFINED_ID),
        (ACL_USER, granted, uid),
        (ACL_GROUP_OBJ, 0, ACL_UNDEFINED_ID),
        (ACL_MASK, granted, ACL_UNDEFINED_ID),
        (ACL_OTHER, 0, ACL_UNDEFINED_ID),
    ] {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(perm.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use anyhow::{Context, Result, bail};
    use std::{
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt},
        os::{fd::AsRawFd, unix::fs::fchown},
        path::PathBuf,
    };

    fn read_proc(pid: i32) -> Option<Proc> {
        let dir = PathBuf::from(format!("/proc/{pid}"));
        let (ppid, pgrp, sid, tty_nr, tpgid) =
            parse_stat(&fs::read_to_string(dir.join("stat")).ok()?)?;
        let (uid, gid) = parse_ids(&fs::read_to_string(dir.join("status")).ok()?)?;
        let argv = fs::read(dir.join("cmdline"))
            .ok()?
            .split(|b| *b == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        Some(Proc {
            pid,
            ppid,
            pgrp,
            sid,
            tty_nr,
            tpgid,
            uid,
            gid,
            argv,
        })
    }

    fn processes() -> Vec<Proc> {
        let Ok(dir) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter_map(read_proc)
            .collect()
    }

    fn shells() -> Vec<String> {
        parse_shells(&fs::read_to_string("/etc/shells").unwrap_or_default())
    }

    /// Whom an upload is shared with: the foreground user of the terminal
    /// of the tab's `shell` or, when the tab is not known, of the most
    /// recently used assh terminal.
    pub fn recipient(shell: Option<u32>) -> Option<Recipient> {
        let procs = processes();
        let owner = crate::platform::effective_uid();
        let shells = shells();
        match shell {
            Some(pid) => {
                let shell = procs.iter().find(|p| i64::from(p.pid) == i64::from(pid))?;
                recipient_of(&current(&procs, shell, &shells)?, owner)
            }
            None => choose(&procs, owner, &shells, |shell| {
                let tty = fs::read_link(format!("/proc/{}/fd/0", shell.pid)).ok()?;
                fs::metadata(tty).ok()?.accessed().ok()
            }),
        }
    }

    /// Who the terminal of the tab's `shell` runs as, and the processes
    /// whose folders it is in.
    pub fn tab(shell: u32) -> Option<Tab> {
        let procs = processes();
        let shell = procs
            .iter()
            .find(|p| i64::from(p.pid) == i64::from(shell))?;
        let current = current(&procs, shell, &shells())?;
        let pid = |proc: &Proc| u32::try_from(proc.pid).ok();
        Some(Tab {
            uid: current.uid(),
            folders: [current.leader, current.shell, shell]
                .into_iter()
                .filter_map(pid)
                .collect(),
        })
    }

    /// `/tmp/assh-share-<uid>`, owned by the SSH user and traversable without listing.
    pub fn base() -> Result<PathBuf> {
        let owner = crate::platform::effective_uid();
        let base = PathBuf::from(format!("/tmp/assh-share-{owner}"));
        match fs::create_dir(&base) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let meta = fs::symlink_metadata(&base)?;
        if !meta.file_type().is_dir() || meta.uid() != owner {
            bail!((crate::i18n::t().os.not_ssh_owner)(
                &base.display().to_string()
            ));
        }
        fs::set_permissions(&base, fs::Permissions::from_mode(0o711))?;
        Ok(base)
    }

    /// Grants read access (and traversal, for directories) to `recipient` only.
    pub fn grant(file: &fs::File, recipient: Recipient, dir: bool) -> Result<()> {
        if crate::platform::effective_uid() == 0 {
            return fchown(file, Some(recipient.uid), Some(recipient.gid))
                .context(crate::i18n::t().os.upload_chown);
        }
        let (owner, granted) = if dir { (7, 5) } else { (6, 4) };
        let value = acl_xattr(recipient.uid, owner, granted);
        // SAFETY: `file` is open for the call, the attribute name is a
        // NUL-terminated literal and `value` is a live buffer of `value.len()` bytes.
        let result = unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                c"system.posix_acl_access".as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        };
        if result != 0 {
            return Err(std::io::Error::last_os_error()).context(crate::i18n::t().os.upload_acl);
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::{Recipient, Tab};
    use anyhow::{Result, bail};
    use std::path::PathBuf;

    pub fn recipient(_shell: Option<u32>) -> Option<Recipient> {
        None
    }
    pub fn tab(_shell: u32) -> Option<Tab> {
        None
    }
    pub fn base() -> Result<PathBuf> {
        bail!(crate::i18n::t().os.share_linux_only)
    }
    pub fn grant(_file: &std::fs::File, _recipient: Recipient, _dir: bool) -> Result<()> {
        bail!(crate::i18n::t().os.share_linux_only)
    }
}

pub use imp::{base, grant, recipient, tab};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stat_with_spaces_in_comm() {
        let stat = "817055 (claude (x) y) S 809940 817055 809940 34825 817055 4194560 1 2";
        assert_eq!(
            parse_stat(stat),
            Some((809940, 817055, 809940, 34825, 817055))
        );
    }

    #[test]
    fn effective_ids() {
        let status = "Name:\tclaude\nUid:\t1002\t1003\t1002\t1002\nGid:\t1002\t1004\t1002\t1002\n";
        assert_eq!(parse_ids(status), Some((1003, 1004)));
    }

    fn proc(pid: i32, ppid: i32, pgrp: i32, tty: i32, tpgid: i32, uid: u32, argv: &[&str]) -> Proc {
        Proc {
            pid,
            ppid,
            pgrp,
            sid: pgrp,
            tty_nr: tty,
            tpgid,
            uid,
            gid: uid,
            argv: argv.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn table() -> Vec<Proc> {
        vec![
            proc(
                10,
                1,
                10,
                0,
                -1,
                0,
                &[
                    "/root/.local/bin/assh",
                    "agent",
                    "--runtime",
                    "/tmp/assh-0",
                    "serve",
                ],
            ),
            // Older session: su - easi
            proc(20, 10, 20, 5, 22, 0, &["/bin/bash", "-l"]),
            proc(21, 20, 21, 5, 22, 0, &["su", "-", "easi"]),
            proc(22, 21, 22, 5, 22, 1001, &["-bash"]),
            // Recent session: su - keepplugged, Claude Code in the foreground
            proc(30, 10, 30, 9, 33, 0, &["/bin/bash", "-l"]),
            proc(31, 30, 31, 9, 33, 0, &["su", "-", "keepplugged"]),
            proc(32, 31, 32, 9, 33, 1002, &["-bash"]),
            proc(33, 32, 33, 9, 33, 1002, &["claude"]),
            // A process of another user that imitates the agent does not count.
            proc(40, 1, 40, 0, -1, 1001, &["assh", "agent", "serve"]),
            proc(41, 40, 41, 7, 41, 1001, &["-bash"]),
        ]
    }

    fn times(shell: &Proc) -> Option<SystemTime> {
        let secs = match shell.pid {
            20 => 100,
            30 => 200,
            41 => 300,
            _ => return None,
        };
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
    }

    #[test]
    fn picks_foreground_user_of_most_recent_terminal() {
        assert_eq!(
            choose(&table(), 0, &shells(), times),
            Some(Recipient {
                uid: 1002,
                gid: 1002
            })
        );
    }

    #[test]
    fn same_user_needs_no_sharing() {
        let mut procs = table();
        procs.retain(|p| p.pid < 30 || p.pid >= 40);
        procs
            .iter_mut()
            .for_each(|p| p.uid = if p.pid == 22 { 0 } else { p.uid });
        assert_eq!(choose(&procs, 0, &shells(), times), None);
    }

    #[test]
    fn non_root_owner_shares_with_switched_user() {
        let procs = vec![
            proc(
                10,
                1,
                10,
                0,
                -1,
                1000,
                &["/home/debian/.local/bin/assh", "agent", "serve"],
            ),
            proc(20, 10, 20, 3, 22, 1000, &["/bin/bash", "-l"]),
            proc(21, 20, 21, 3, 22, 0, &["sudo", "-iu", "bob"]),
            proc(22, 21, 22, 3, 22, 1005, &["claude"]),
        ];
        assert_eq!(
            choose(&procs, 1000, &shells(), |_| Some(SystemTime::UNIX_EPOCH)),
            Some(Recipient {
                uid: 1005,
                gid: 1005
            })
        );
    }

    fn shells() -> Vec<String> {
        parse_shells("# comment\n/bin/bash\n/usr/bin/zsh\n\n/usr/local/bin/nu\n")
    }

    #[test]
    fn the_shells_are_those_listed_and_the_usual_ones() {
        let shells = shells();
        assert!(
            ["bash", "zsh", "nu", "sh", "fish"]
                .iter()
                .all(|s| shells.contains(&s.to_string()))
        );
        assert!(!shells.iter().any(|s| s.starts_with('#') || s.is_empty()));
    }

    /// A session leader on a terminal of its own, as `sudo` with `use_pty`
    /// starts for what it runs.
    fn leader(pid: i32, ppid: i32, tty: i32, tpgid: i32, uid: u32, argv: &[&str]) -> Proc {
        Proc {
            sid: pid,
            ..proc(pid, ppid, pid, tty, tpgid, uid, argv)
        }
    }

    /// The tab's shell as the login user 1000, with `sudo su - bob` run on
    /// sudo's own terminal (tty 19) and `claude` in its foreground.
    fn sudo_su() -> Vec<Proc> {
        vec![
            proc(
                10,
                1,
                10,
                0,
                -1,
                1000,
                &["/home/alice/.local/bin/assh", "agent", "serve"],
            ),
            leader(20, 10, 5, 21, 1000, &["/bin/bash", "-l"]),
            proc(21, 20, 21, 5, 21, 0, &["sudo", "su", "-", "bob"]),
            leader(22, 21, 19, 25, 0, &["sudo", "su", "-", "bob"]),
            Proc {
                sid: 22,
                ..proc(23, 22, 23, 19, 25, 0, &["su", "-", "bob"])
            },
            Proc {
                sid: 22,
                ..proc(24, 23, 24, 19, 25, 1001, &["-bash"])
            },
            Proc {
                sid: 22,
                ..proc(25, 24, 25, 19, 25, 1001, &["claude"])
            },
        ]
    }

    #[test]
    fn the_tab_user_is_found_through_the_terminal_sudo_opens() {
        let procs = sudo_su();
        let current = current(&procs, &procs[1], &shells()).unwrap();
        assert_eq!(
            (current.leader.pid, current.shell.pid, current.uid()),
            (25, 24, 1001)
        );
        assert_eq!(
            choose(&procs, 1000, &shells(), |_| Some(SystemTime::UNIX_EPOCH)),
            Some(Recipient {
                uid: 1001,
                gid: 1001
            })
        );
    }

    #[test]
    fn a_command_sudo_runs_as_root_leaves_the_shells_user() {
        // `sudo journalctl -f` typed in the login user's shell.
        let procs = vec![
            leader(20, 10, 5, 21, 1000, &["-bash"]),
            proc(21, 20, 21, 5, 21, 0, &["sudo", "journalctl", "-f"]),
            leader(22, 21, 19, 23, 0, &["sudo", "journalctl", "-f"]),
            Proc {
                sid: 22,
                ..proc(23, 22, 23, 19, 23, 0, &["journalctl", "-f"])
            },
        ];
        let current = current(&procs, &procs[0], &shells()).unwrap();
        assert_eq!(
            (current.leader.pid, current.shell.pid, current.uid()),
            (23, 20, 1000)
        );
        // Root reads an upload without being given it.
        assert_eq!(recipient_of(&current, 1000), None);
        // The same in bob's shell, reached by `su - bob`: bob still reads
        // what is pasted, as the browser lists as bob.
        let mut nested = procs.clone();
        (nested[0].uid, nested[0].gid) = (1001, 1001);
        assert_eq!(
            recipient_of(&current_of(&nested), 1000),
            Some(Recipient {
                uid: 1001,
                gid: 1001
            })
        );
        // `sudo -i`: root's own login shell is what the tab runs as.
        let mut procs = procs;
        procs[3].argv = vec!["-bash".into()];
        let current = current_of(&procs);
        assert_eq!((current.shell.pid, current.uid()), (23, 0));
    }

    fn current_of(procs: &[Proc]) -> Current<'_> {
        current(procs, &procs[0], &shells()).unwrap()
    }

    #[test]
    fn only_the_foreground_and_one_inner_terminal_are_followed() {
        let mut procs = sudo_su();
        // A background job of the login shell with a terminal of its own.
        procs.push(proc(30, 20, 30, 5, 21, 1000, &["script", "-q"]));
        procs.push(leader(31, 30, 40, 32, 1002, &["-bash"]));
        assert_eq!(current(&procs, &procs[1], &shells()).unwrap().uid(), 1001);
        // Two terminals below the foreground: which one is meant is not
        // known, so none is followed.
        procs.push(leader(26, 21, 41, 27, 1003, &["-zsh"]));
        let current = current(&procs, &procs[1], &shells()).unwrap();
        assert_eq!((current.leader.pid, current.uid()), (21, 1000));
    }

    #[test]
    fn acl_entries_are_sorted_and_encoded() {
        let acl = acl_xattr(1002, 6, 4);
        assert_eq!(acl.len(), 4 + 5 * 8);
        assert_eq!(&acl[..4], &2u32.to_le_bytes());
        assert_eq!(&acl[12..20], &[0x02, 0, 4, 0, 0xea, 0x03, 0, 0]);
    }
}
