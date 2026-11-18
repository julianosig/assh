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
    pub tty_nr: i32,
    pub tpgid: i32,
    pub uid: u32,
    pub gid: u32,
    pub argv: Vec<String>,
}

/// Fields of `/proc/<pid>/stat`: (ppid, pgrp, tty_nr, tpgid).
pub fn parse_stat(stat: &str) -> Option<(i32, i32, i32, i32)> {
    // `comm` fica entre parênteses e pode conter espaços ou ')'.
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // state ppid pgrp session tty_nr tpgid
    Some((
        fields.get(1)?.parse().ok()?,
        fields.get(2)?.parse().ok()?,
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

/// Picks the foreground user of the most recently used assh terminal.
/// `last_input` returns the atime of the session shell's terminal.
pub fn choose(
    procs: &[Proc],
    owner: u32,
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
        .filter_map(|shell| {
            let foreground = procs
                .iter()
                .filter(|p| p.pgrp == shell.tpgid)
                .min_by_key(|p| p.pid != shell.tpgid)?;
            Some((last_input(shell)?, foreground))
        })
        .max_by_key(|(time, _)| *time)
        .map(|(_, p)| Recipient {
            uid: p.uid,
            gid: p.gid,
        })
        // O próprio dono e root já conseguem ler o upload.
        .filter(|r| r.uid != owner && r.uid != 0)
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
        let (ppid, pgrp, tty_nr, tpgid) = parse_stat(&fs::read_to_string(dir.join("stat")).ok()?)?;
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
            tty_nr,
            tpgid,
            uid,
            gid,
            argv,
        })
    }

    pub fn recipient() -> Option<Recipient> {
        let procs: Vec<Proc> = fs::read_dir("/proc")
            .ok()?
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter_map(read_proc)
            .collect();
        let owner = crate::platform::effective_uid();
        choose(&procs, owner, |shell| {
            let tty = fs::read_link(format!("/proc/{}/fd/0", shell.pid)).ok()?;
            fs::metadata(tty).ok()?.accessed().ok()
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
    use super::Recipient;
    use anyhow::{Result, bail};
    use std::path::PathBuf;

    pub fn recipient() -> Option<Recipient> {
        None
    }
    pub fn base() -> Result<PathBuf> {
        bail!(crate::i18n::t().os.share_linux_only)
    }
    pub fn grant(_file: &std::fs::File, _recipient: Recipient, _dir: bool) -> Result<()> {
        bail!(crate::i18n::t().os.share_linux_only)
    }
}

pub use imp::{base, grant, recipient};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stat_with_spaces_in_comm() {
        let stat = "817055 (claude (x) y) S 809940 817055 809940 34825 817055 4194560 1 2";
        assert_eq!(parse_stat(stat), Some((809940, 817055, 34825, 817055)));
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
            choose(&table(), 0, times),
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
        assert_eq!(choose(&procs, 0, times), None);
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
            choose(&procs, 1000, |_| Some(SystemTime::UNIX_EPOCH)),
            Some(Recipient {
                uid: 1005,
                gid: 1005
            })
        );
    }

    #[test]
    fn acl_entries_are_sorted_and_encoded() {
        let acl = acl_xattr(1002, 6, 4);
        assert_eq!(acl.len(), 4 + 5 * 8);
        assert_eq!(&acl[..4], &2u32.to_le_bytes());
        assert_eq!(&acl[12..20], &[0x02, 0, 4, 0, 0xea, 0x03, 0, 0]);
    }
}
