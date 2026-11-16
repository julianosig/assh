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
