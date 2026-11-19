//! Operating-system integrations that have no portable equivalent.
#[cfg(target_os = "macos")]
pub mod clipboard;
pub mod share;

/// The effective user id of this process.
pub fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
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
