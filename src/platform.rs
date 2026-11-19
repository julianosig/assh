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

/// Keeps this process from leaving a core file behind. A core is a copy of
/// memory on disk, and the modes that call this hold keys in memory.
pub fn disable_core_dumps() {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit reads one `rlimit` through the pointer, and `none`
    // lives across the call. A failure leaves the limit as it was.
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &none);
    }
}
