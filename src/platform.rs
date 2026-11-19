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
        // SAFETY: PR_SET_DUMPABLE takes integers and touches no memory.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
