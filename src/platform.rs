//! Operating-system integrations that have no portable equivalent.
#[cfg(target_os = "macos")]
pub mod clipboard;
pub mod share;
#[cfg(target_os = "linux")]
pub mod x11_clipboard;

/// What `Ctrl+B`, `p` takes from the clipboard, in the order it looks.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[derive(Debug, PartialEq)]
pub enum ClipboardContent {
    Files(Vec<std::path::PathBuf>),
    /// The image as PNG bytes.
    Image(Vec<u8>),
    Text(String),
}

/// Space on the filesystem that holds `path`, as `df` counts it: bytes in
/// use, and bytes in use plus those an unprivileged user may still take.
pub fn filesystem_usage(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a NUL-terminated string that outlives the call, and
    // `stat` points to writable memory sized for one `statvfs`.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs returned 0, so it filled in the whole structure.
    let stat = unsafe { stat.assume_init() };
    #[allow(
        clippy::unnecessary_cast,
        reason = "the field types differ between Linux and macOS"
    )]
    let (fragment, blocks, free, available) = (
        stat.f_frsize as u64,
        stat.f_blocks as u64,
        stat.f_bfree as u64,
        stat.f_bavail as u64,
    );
    let used = blocks.saturating_sub(free).checked_mul(fragment)?;
    let total = used.checked_add(available.checked_mul(fragment)?)?;
    Some((used, total))
}

/// Makes the program `command` starts lead a session of its own, with no
/// controlling terminal: nothing it starts, an SSH `ProxyCommand` included,
/// can read the user's terminal, and its whole group can be killed at once.
pub fn detach_session(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs between fork and exec and only calls setsid,
    // which is async-signal-safe, without allocating.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// The effective user id of this process.
pub fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// An account, as the system's user database has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub gid: u32,
    pub home: std::path::PathBuf,
}

/// The account of `uid`; none when the user database has no such user or
/// its name or home are not text.
pub fn account(uid: u32) -> Option<Account> {
    use std::ffi::CStr;
    let mut buffer = vec![0u8; 16 * 1024];
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: `entry` and `buffer` are writable for the sizes given and
    // outlive the call; `found` receives a pointer into `entry` or null.
    let result = unsafe {
        libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &raw mut found,
        )
    };
    if result != 0 || found.is_null() {
        return None;
    }
    // SAFETY: getpwuid_r succeeded and found an entry, so it filled in
    // `entry`, whose strings point into `buffer`, still alive here.
    let entry = unsafe { entry.assume_init() };
    // SAFETY: the name and home are NUL-terminated strings in `buffer`.
    let (name, home) = unsafe { (CStr::from_ptr(entry.pw_name), CStr::from_ptr(entry.pw_dir)) };
    Some(Account {
        name: name.to_str().ok()?.to_owned(),
        gid: entry.pw_gid,
        home: std::path::PathBuf::from(home.to_str().ok()?),
    })
}

/// Makes the program `command` starts run as `account`, whose id is `uid`,
/// with its group and every group it belongs to, as a login would. For a
/// process running as root.
pub fn run_as(
    command: &mut std::process::Command,
    account: &Account,
    uid: u32,
) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let groups = groups_of(account)?;
    let gid = account.gid;
    // SAFETY: the closure runs between fork and exec and only makes the
    // setgroups, setgid and setuid system calls, which are
    // async-signal-safe, on data it owns, without allocating.
    unsafe {
        command.pre_exec(move || {
            if libc::setgroups(groups.len() as _, groups.as_ptr()) != 0
                || libc::setgid(gid) != 0
                || libc::setuid(uid) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

/// The groups `account` belongs to, its own first.
#[cfg(target_os = "linux")]
fn groups_of(account: &Account) -> std::io::Result<Vec<libc::gid_t>> {
    let name = std::ffi::CString::new(account.name.as_str())?;
    let mut groups: Vec<libc::gid_t> = vec![0; 64];
    loop {
        let mut count = libc::c_int::try_from(groups.len()).unwrap_or(libc::c_int::MAX);
        // SAFETY: `name` is NUL-terminated and `groups` has room for
        // `count` entries; both outlive the call, which sets `count`.
        let found = unsafe {
            libc::getgrouplist(
                name.as_ptr(),
                account.gid,
                groups.as_mut_ptr(),
                &raw mut count,
            )
        };
        let count = usize::try_from(count).unwrap_or(0);
        if found >= 0 {
            groups.truncate(count);
            return Ok(groups);
        }
        if count <= groups.len() || count > 65_536 {
            return Err(std::io::Error::other("getgrouplist"));
        }
        groups.resize(count, 0);
    }
}

/// Elsewhere, its own group only: the tab's user is not known there.
#[cfg(not(target_os = "linux"))]
fn groups_of(account: &Account) -> std::io::Result<Vec<libc::gid_t>> {
    Ok(vec![account.gid])
}

/// The working directory of process `pid`, where the system says it: on
/// Linux, `/proc/<pid>/cwd`. Elsewhere, or for a process of another user,
/// there is none.
pub fn process_directory(pid: u32) -> Option<std::path::PathBuf> {
    if cfg!(target_os = "linux") {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
    } else {
        None
    }
}

/// Whether `fd` has input to read right now. It never waits and reads
/// nothing.
pub fn input_waiting(fd: std::os::fd::RawFd) -> bool {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `poll` points to one initialised pollfd that outlives the
    // call, and a timeout of zero returns at once.
    let ready = unsafe { libc::poll(&mut poll, 1, 0) };
    ready > 0 && poll.revents & libc::POLLIN != 0
}

/// Waits until `fd` has input or `timeout` passes, and says which; with no
/// timeout it waits for input. It reads nothing.
pub fn wait_readable(
    fd: std::os::fd::RawFd,
    timeout: Option<std::time::Duration>,
) -> std::io::Result<bool> {
    let millis = timeout.map_or(-1, |timeout| {
        libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX)
    });
    loop {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `poll` points to one initialised pollfd that outlives the
        // call.
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        if ready >= 0 {
            return Ok(ready > 0);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Reads exactly one byte from `fd`, or none at its end: nothing past it
/// is taken from whoever reads next.
pub fn read_byte(fd: std::os::fd::RawFd) -> std::io::Result<Option<u8>> {
    let mut byte = 0u8;
    loop {
        // SAFETY: `byte` is one writable byte that outlives the call.
        let read = unsafe { libc::read(fd, (&raw mut byte).cast(), 1) };
        match read {
            1 => return Ok(Some(byte)),
            0 => return Ok(None),
            _ => {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}

/// Puts the terminal on standard input when standard input is something
/// else, such as the pipe a password came from, and says whether it did.
/// The terminal is the one standard output or standard error writes to,
/// opened by its own name: the `/dev/tty` alias cannot be watched by
/// kqueue on macOS. Nothing changes when no terminal is found.
pub fn terminal_on_stdin() -> std::io::Result<bool> {
    use std::os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    };
    // SAFETY: isatty only inspects the descriptor.
    if unsafe { libc::isatty(0) } == 1 {
        return Ok(false);
    }
    for fd in [1, 2] {
        let mut path = [0 as libc::c_char; 1024];
        // SAFETY: isatty only inspects the descriptor.
        if unsafe { libc::isatty(fd) } != 1 {
            continue;
        }
        // SAFETY: `path` is a writable buffer of exactly `path.len()` bytes.
        if unsafe { libc::ttyname_r(fd, path.as_mut_ptr(), path.len()) } != 0 {
            continue;
        }
        // SAFETY: ttyname_r returned 0, so `path` holds a NUL-terminated
        // string inside the buffer, which outlives `name`.
        let name = unsafe { std::ffi::CStr::from_ptr(path.as_ptr()) };
        let terminal = std::fs::File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(std::ffi::OsStr::from_bytes(name.to_bytes()))?;
        // SAFETY: both descriptors are open; dup2 closes what 0 was and
        // leaves `terminal` to be closed by its owner.
        if unsafe { libc::dup2(terminal.as_raw_fd(), 0) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        return Ok(true);
    }
    Ok(false)
}

/// Sends SIGKILL to every process in the group led by `pid`.
///
/// Best effort: a group that has already exited is not an error.
pub fn kill_process_group(pid: u32) {
    // SAFETY: kill takes plain integers and touches no memory; a group that
    // no longer exists makes it fail with ESRCH, which is ignored.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// Keeps a copy of this process's memory from reaching the disk, or
/// another process, through a core dump. The modes that call this hold a
/// password and keys; they must not go on if it fails.
pub fn disable_core_dumps() -> std::io::Result<()> {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit reads one `rlimit` through the pointer, and `none`
    // lives across the call.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // On Linux a size limit of zero does not stop a core that is piped to a
    // handler program. Marking the process as not dumpable does, and also
    // keeps other processes of the same user from attaching to it.
    #[cfg(target_os = "linux")]
    {
        // prctl is variadic and reads every argument as an unsigned long.
        let zero: libc::c_ulong = 0;
        // SAFETY: PR_SET_DUMPABLE takes integers and touches no memory.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, zero, zero, zero, zero) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Opens for reading the file at `path`, which must be absolute and already
/// resolved, without following a symbolic link at any step of the way.
///
/// Resolving a path and then opening it leaves a moment in between in which
/// a directory on the way can be replaced by a link to somewhere else.
/// Walking down from the root, one component at a time and never through a
/// link, means that what is opened is the path that was checked or nothing.
/// The open does not wait on a FIFO and never acquires a terminal.
pub fn open_without_links(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    };
    use std::path::Component;
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return Err(invalid());
    }
    let names = components
        .map(|component| match component {
            Component::Normal(name) => {
                std::ffi::CString::new(name.as_bytes()).map_err(|_| invalid())
            }
            _ => Err(invalid()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (last, directories) = names.split_last().ok_or_else(invalid)?;
    let owned = |descriptor: libc::c_int| {
        if descriptor < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the call that returned this descriptor just opened it,
        // and nothing else owns it.
        Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
    };
    let directory = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    // SAFETY: the path is a NUL-terminated literal; the flags are integers.
    let mut current = owned(unsafe { libc::open(c"/".as_ptr(), directory) })?;
    for name in directories {
        // SAFETY: `current` is an open directory descriptor and `name` a
        // NUL-terminated string, both alive across the call.
        current = owned(unsafe {
            libc::openat(
                current.as_raw_fd(),
                name.as_ptr(),
                directory | libc::O_NOFOLLOW,
            )
        })?;
    }
    let file =
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: as above, for the last component.
    let opened = owned(unsafe { libc::openat(current.as_raw_fd(), last.as_ptr(), file) })?;
    Ok(std::fs::File::from(opened))
}

/// Makes a FIFO at `path`, for tests of readers that must not wait on one.
#[cfg(test)]
pub fn make_fifo(path: &std::path::Path) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` is a valid NUL-terminated string that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_byte_is_read_and_the_rest_stays() {
        use std::io::Write;
        let (reader, mut writer) = std::io::pipe().unwrap();
        let fd = std::os::fd::AsRawFd::as_raw_fd(&reader);
        let short = Some(std::time::Duration::from_millis(10));
        assert!(!wait_readable(fd, short).unwrap());
        writer.write_all(b"ab").unwrap();
        assert!(wait_readable(fd, short).unwrap());
        assert_eq!(read_byte(fd).unwrap(), Some(b'a'));
        assert!(input_waiting(fd));
        assert_eq!(read_byte(fd).unwrap(), Some(b'b'));
        drop(writer);
        assert_eq!(read_byte(fd).unwrap(), None);
    }

    #[test]
    fn waiting_input_is_seen_without_reading_or_waiting() {
        use std::io::Write;
        let (reader, mut writer) = std::io::pipe().unwrap();
        let fd = std::os::fd::AsRawFd::as_raw_fd(&reader);
        assert!(!input_waiting(fd));
        writer.write_all(b"x").unwrap();
        assert!(input_waiting(fd));
        // Seen, not taken: it is still there.
        assert!(input_waiting(fd));
    }
    use std::{fs, io::Read, os::unix::fs::symlink};

    #[test]
    fn a_resolved_path_opens_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/b/key"), "KEY").unwrap();
        let mut content = String::new();
        open_without_links(&root.join("a/b/key"))
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "KEY");
        assert!(open_without_links(&root.join("a/b/missing")).is_err());
        // Only an absolute path made of plain names is walked.
        for path in ["relative/key", "/", "", "/a/../b"] {
            assert!(
                open_without_links(std::path::Path::new(path)).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn a_directory_swapped_for_a_link_after_the_check_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("home/.ssh")).unwrap();
        fs::create_dir_all(root.join("elsewhere/.ssh")).unwrap();
        fs::write(root.join("home/.ssh/key"), "MINE").unwrap();
        fs::write(root.join("elsewhere/.ssh/key"), "NOT MINE").unwrap();
        // The path is resolved and judged to be inside the home directory.
        let checked = root.join("home/.ssh/key").canonicalize().unwrap();
        assert!(checked.starts_with(root.join("home")));
        // Then a directory on the way is replaced by a link.
        fs::rename(root.join("home/.ssh"), root.join("home/.ssh.real")).unwrap();
        symlink(root.join("elsewhere/.ssh"), root.join("home/.ssh")).unwrap();
        // Opening by name would read the other file.
        assert_eq!(fs::read_to_string(&checked).unwrap(), "NOT MINE");
        assert!(open_without_links(&checked).is_err());
        // A link as the last step is refused as well.
        symlink(root.join("elsewhere/.ssh/key"), root.join("home/link")).unwrap();
        assert!(open_without_links(&root.join("home/link")).is_err());
    }

    #[test]
    fn opening_a_fifo_does_not_wait_for_a_writer() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().canonicalize().unwrap().join("fifo");
        make_fifo(&fifo);
        let (done, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(open_without_links(&fifo).is_ok()));
        assert_eq!(
            opened.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(true),
            "opening a FIFO blocked"
        );
    }

    #[test]
    fn core_dumps_can_be_switched_off() {
        disable_core_dumps().unwrap();
        let mut limit = libc::rlimit {
            rlim_cur: 1,
            rlim_max: 1,
        };
        // SAFETY: getrlimit writes one `rlimit` through the pointer, and
        // `limit` lives across the call.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) }, 0);
        assert_eq!(limit.rlim_cur, 0);
    }
}
