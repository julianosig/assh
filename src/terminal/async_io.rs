//! Readiness-driven Unix terminal I/O. PTYs and the local TTY never use
//! blocking reader threads; their descriptors belong to the Tokio reactor.
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    process::Stdio,
    sync::Arc,
};
use tokio::{
    io::{Interest, unix::AsyncFd},
    process::{Child, Command},
};

pub static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
pub fn changed() {
    CHANGED.notify_one();
}

pub struct TerminalFd {
    fd: AsyncFd<OwnedFd>,
    original_flags: Option<i32>,
}
impl TerminalFd {
    pub fn duplicate(fd: RawFd) -> io::Result<Self> {
        // stdin/stdout can be dup()s of the same terminal open description.
        // Reopen the device so O_NONBLOCK never leaks into Ratatui's stdout.
        // SAFETY: isatty only inspects the descriptor and fails with EBADF if it is invalid.
        if unsafe { libc::isatty(fd) } == 1 {
            let mut path = [0 as libc::c_char; 1024];
            // SAFETY: `path` is a writable buffer of exactly `path.len()` bytes.
            if unsafe { libc::ttyname_r(fd, path.as_mut_ptr(), path.len()) } == 0 {
                use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
                // SAFETY: ttyname_r returned 0, so `path` holds a NUL-terminated
                // string inside the buffer, which outlives `name`.
                let name = unsafe { std::ffi::CStr::from_ptr(path.as_ptr()) };
                let file = File::options()
                    .read(true)
                    .write(true)
                    .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC)
                    .open(std::ffi::OsStr::from_bytes(name.to_bytes()))?;
                return Self::new(file.into(), false);
            }
        }
        // SAFETY: F_DUPFD_CLOEXEC takes an integer argument and fails with EBADF
        // if `fd` is invalid.
        let duplicate = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if duplicate < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fcntl just returned this descriptor, so it is open and nothing
        // else owns it.
        let duplicate = unsafe { OwnedFd::from_raw_fd(duplicate) };
        Self::new(duplicate, true)
    }
    fn new(fd: OwnedFd, restore: bool) -> io::Result<Self> {
        // SAFETY: `fd` is an open descriptor owned by this function; F_GETFL
        // takes no argument.
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: same open descriptor; F_SETFL takes an integer flag set.
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the AsyncFd takes ownership of the OwnedFd, which keeps the
        // descriptor open and always returns the same value from as_raw_fd.
        let fd = unsafe { AsyncFd::register(fd)? };
        Ok(Self {
            fd,
            original_flags: restore.then_some(flags),
        })
    }
    pub async fn read(&self, bytes: &mut [u8]) -> io::Result<usize> {
        self.fd
            .async_io(Interest::READABLE, |fd| {
                // SAFETY: `bytes` is an exclusively borrowed buffer of
                // `bytes.len()` writable bytes and `fd` stays open for the call.
                let n =
                    unsafe { libc::read(fd.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
                if n >= 0 {
                    Ok(n as usize)
                } else {
                    let error = io::Error::last_os_error();
                    // Linux PTY masters report EIO when the last slave closes.
                    if error.raw_os_error() == Some(libc::EIO) {
                        Ok(0)
                    } else {
                        Err(error)
                    }
                }
            })
            .await
    }
    /// Reads what is already there without waiting: `None` when nothing is.
    pub fn try_read(&self, bytes: &mut [u8]) -> io::Result<Option<usize>> {
        loop {
            // SAFETY: `bytes` is an exclusively borrowed buffer of
            // `bytes.len()` writable bytes and the descriptor stays open for
            // the call; it does not wait, as it was opened non-blocking.
            let n = unsafe {
                libc::read(
                    self.fd.get_ref().as_raw_fd(),
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                )
            };
            if n >= 0 {
                return Ok(Some(n as usize));
            }
            let error = io::Error::last_os_error();
            match error.kind() {
                io::ErrorKind::Interrupted => {}
                io::ErrorKind::WouldBlock => return Ok(None),
                _ if error.raw_os_error() == Some(libc::EIO) => return Ok(Some(0)),
                _ => return Err(error),
            }
        }
    }
    pub async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let n = self
                .fd
                .async_io(Interest::WRITABLE, |fd| {
                    // SAFETY: `bytes` is a live buffer of `bytes.len()` readable
                    // bytes and `fd` stays open for the call.
                    let n =
                        unsafe { libc::write(fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
                    if n < 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(n as usize)
                    }
                })
                .await?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = &bytes[n..];
        }
        Ok(())
    }
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        let size = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(1),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: TIOCSWINSZ reads one `winsize` through the pointer, and `size`
        // lives across the call.
        if unsafe { libc::ioctl(self.fd.as_raw_fd(), libc::TIOCSWINSZ, &size) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
impl Drop for TerminalFd {
    fn drop(&mut self) {
        if let Some(flags) = self.original_flags {
            // SAFETY: `self.fd` is still open here because fields drop after
            // this body; F_SETFL takes an integer flag set.
            unsafe {
                libc::fcntl(self.fd.as_raw_fd(), libc::F_SETFL, flags);
            }
        }
    }
}

pub fn spawn_pty(
    mut command: Command,
    rows: u16,
    cols: u16,
) -> io::Result<(Arc<TerminalFd>, Child)> {
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: `master` and `slave` are valid out-pointers, the name and termios
    // arguments may be null, and openpty only reads the window size, so
    // passing `&size` as a mutable pointer does not mutate it.
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &size as *const _ as *mut _,
        )
    } < 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded, so `master` is a new open descriptor that
    // nothing else owns.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    // SAFETY: as above, for the `slave` descriptor.
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    let slave = File::from(slave);
    // No descriptor may escape into an unrelated session fork.
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        // SAFETY: both descriptors are open and owned by the values above;
        // F_SETFD takes an integer.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    command
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // SAFETY: the closure runs between fork and exec and only calls setsid and
    // ioctl, which are async-signal-safe, without allocating.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let terminal = Arc::new(TerminalFd::new(master, false)?);
    let child = command.kill_on_drop(true).spawn()?;
    Ok((terminal, child))
}

pub struct Task<T>(pub tokio::task::JoinHandle<T>);
impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
