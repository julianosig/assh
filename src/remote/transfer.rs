use crate::i18n;
use crate::remote::upload::{Outcome, Progress};
use crate::{
    config::Config,
    remote::ssh::{remote_command, shell_path, ssh_command},
};
use anyhow::{Context, Result, bail};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// How the deploy script says that the binary sent is older than the agent
/// installed there, which it leaves in place.
const DEPLOY_OLDER: i32 = 3;

/// Puts the binary read on standard input at `destination`, unless the
/// agent there is newer: a server is never taken back to an older version.
/// An agent whose version cannot be read is replaced, as deploy is also how
/// a broken one is mended.
fn deploy_command(destination: &str) -> String {
    format!(
        "set -eu; umask 077; dst={destination}; mkdir -p \"$(dirname \"$dst\")\"; tmp=\"$dst.upload.$$\"; trap 'rm -f \"$tmp\"' EXIT; cat > \"$tmp\"; chmod 700 \"$tmp\"; v=$(\"$tmp\" --version) || exit 1; b=$(\"$dst\" --version 2>/dev/null) || b=; older=$(printf '%s\\n%s\\n' \"$v\" \"$b\" | awk 'NR == 1 {{ split($2, n, \".\") }} NR == 2 && NF == 2 && $1 == \"assh\" {{ split($2, o, \".\"); for (i = 1; i <= 3; i++) {{ if (n[i] + 0 < o[i] + 0) {{ print 1; exit }} if (n[i] + 0 > o[i] + 0) exit }} }}'); if [ -n \"$older\" ]; then exit {DEPLOY_OLDER}; fi; printf '%s\\n' \"$v\"; mv -f \"$tmp\" \"$dst\""
    )
}

pub fn deploy(config: &Config, host: &str, binary: &Path) -> Result<()> {
    let destination = shell_path(&config.remote_binary);
    let status = ssh_command(config, host, &deploy_command(&destination))?
        .stdin(fs::File::open(binary)?)
        .status()?;
    if status.code() == Some(DEPLOY_OLDER) {
        bail!(i18n::t().msg.deploy_older);
    }
    if !status.success() {
        bail!(i18n::t().msg.deploy_failed);
    }
    println!("{}", i18n::t().msg.deploy_done);
    Ok(())
}
fn uploads() -> Result<PathBuf> {
    let dir = dirs::home_dir()
        .context(i18n::t().msg.home_unavailable)?
        .join(".local/share/assh/uploads");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
/// What `file put --size` writes on stderr before each count of bytes
/// received. Protocol: the client reads it.
pub const PROGRESS: &str = "assh-progress";
/// How often a count is reported while bytes keep arriving.
const REPORT_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// Copies `input` to `output`, refusing anything but exactly `size` bytes,
/// and reports the count received on `report`: once at the start, at most
/// every [`REPORT_EVERY`] meanwhile, and once at the end.
fn copy_reporting(
    mut input: impl std::io::Read,
    mut output: impl std::io::Write,
    size: u64,
    mut report: impl std::io::Write,
) -> Result<()> {
    let mut count = |done: u64| -> Result<()> {
        writeln!(report, "{PROGRESS} {done}")?;
        report.flush()?;
        Ok(())
    };
    count(0)?;
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0u64;
    let mut reported = std::time::Instant::now();
    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        done = done.saturating_add(read as u64);
        if done > size {
            bail!(i18n::t().msg.upload_incomplete);
        }
        output.write_all(&buffer[..read])?;
        if reported.elapsed() >= REPORT_EVERY {
            count(done)?;
            reported = std::time::Instant::now();
        }
    }
    if done != size {
        bail!(i18n::t().msg.upload_incomplete);
    }
    count(done)
}
/// Receives an upload on stdin. `tab` is the runtime directory and the
/// session it is for, whose foreground user must be able to read it.
pub fn receive(
    name: &str,
    size: Option<u64>,
    tab: Option<(Option<PathBuf>, String)>,
) -> Result<()> {
    let filename = Path::new(name)
        .file_name()
        .context(i18n::t().msg.file_name_invalid)?
        .to_string_lossy();
    if filename.is_empty() || filename == "." || filename == ".." || filename.contains(['\n', '\r'])
    {
        bail!(i18n::t().msg.name_invalid);
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let name = format!("{id}-{}", std::process::id());
    use std::os::unix::fs::PermissionsExt;
    // Foreground program running as another user (su/sudo): the upload must be readable by it.
    // A tab that cannot be found keeps the upload private, rather than
    // sharing it with whoever another tab runs as.
    let recipient = match tab {
        Some((runtime, session)) => crate::agent::runtime(runtime)
            .ok()
            .and_then(|runtime| crate::agent::shell_pid(&runtime, &session))
            .and_then(|shell| crate::platform::share::recipient(Some(shell))),
        None => crate::platform::share::recipient(None),
    };
    let shared = recipient.and_then(|recipient| {
        let dir = crate::platform::share::base().ok()?.join(&name);
        fs::create_dir(&dir).ok()?;
        let granted = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(anyhow::Error::from)
            .and_then(|()| crate::platform::share::grant(&fs::File::open(&dir)?, recipient, true));
        if granted.is_err() {
            let _ = fs::remove_dir(&dir);
            return None;
        }
        Some((dir, recipient))
    });
    let (dir, recipient) = match shared {
        Some((dir, recipient)) => (dir, Some(recipient)),
        None => {
            let dir = uploads()?.join(&name);
            fs::create_dir(&dir)?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
            (dir, None)
        }
    };
    let path = dir.join(filename.as_ref());
    let result = (|| -> Result<()> {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        if let Some(recipient) = recipient {
            crate::platform::share::grant(&output, recipient, false)?;
        }
        match size {
            Some(size) => copy_reporting(
                std::io::stdin().lock(),
                &mut output,
                size,
                std::io::stderr().lock(),
            )?,
            None => {
                std::io::copy(&mut std::io::stdin().lock(), &mut output)?;
            }
        }
        output.sync_all()?;
        println!("{}", path.display());
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
}
pub fn send(path: &Path) -> Result<()> {
    let path = crate::config::expand_home(path);
    let mut file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        bail!(i18n::t().msg.regular_files_only);
    }
    std::io::copy(&mut file, &mut std::io::stdout().lock())?;
    Ok(())
}
/// Uploads `path` to `host`, readable by the foreground user of `session`
/// when that is given.
pub async fn upload(
    config: &Config,
    host: &str,
    session: Option<&str>,
    path: &Path,
    progress: Option<&Progress>,
) -> Result<String> {
    // Asked without blocking: a pasted path may be on a slow network mount.
    let Some(metadata) = tokio::fs::metadata(path)
        .await
        .ok()
        .filter(fs::Metadata::is_file)
    else {
        bail!((i18n::t().msg.select_regular_file)(
            &path.display().to_string()
        ));
    };
    crate::remote::bootstrap::ensure(config, host).await?;
    let filename = path
        .file_name()
        .context(i18n::t().msg.name_invalid)?
        .to_string_lossy();
    let total = metadata.len();
    if let Some(progress) = progress {
        progress.start(&filename, total);
    }
    let size = total.to_string();
    let mut args = vec!["file", "put", "--size", &size];
    if let Some(session) = session {
        args.extend(["--session", session]);
        if let Some(runtime) = &config.remote_runtime {
            args.extend(["--runtime", runtime]);
        }
    }
    args.extend(["--", &filename]);
    let command = remote_command(config, &args);
    let connect = std::time::Duration::from_secs(config.connect_timeout_seconds.into());
    let socket = crate::remote::mux::socket(config, host);
    let attempt = |socket: Option<PathBuf>| {
        let limits = crate::remote::upload::Limits {
            // Over the shared connection only a channel has to open; on a
            // connection of its own, connecting and logging in come first.
            start: if socket.is_some() {
                connect
            } else {
                connect * 3
            },
            stall: connect.max(std::time::Duration::from_secs(30)),
        };
        let base = ssh_command(config, host, &command);
        async move {
            let base = base?;
            let mut ssh = std::process::Command::new(base.get_program());
            if let Some(socket) = &socket {
                ssh.args(crate::remote::mux::client_args(socket));
            }
            ssh.args(base.get_args());
            crate::remote::upload::send(ssh, path, total, progress, limits).await
        }
    };
    let mut outcome = attempt(socket.clone()).await?;
    // A shared connection that cannot open a channel is dead: nothing was
    // sent, so the upload goes again over a connection of its own.
    if matches!(outcome, Outcome::NotStarted | Outcome::Unreachable(_)) && socket.is_some() {
        crate::remote::mux::discard(config, host);
        outcome = attempt(None).await?;
    }
    match outcome {
        Outcome::Done(remote) => Ok(remote),
        Outcome::NotStarted => bail!(i18n::t().msg.upload_not_started),
        Outcome::Unreachable(said) => bail!((i18n::t().msg.upload_failed)(&said)),
        // An agent of this version from an older build, one put there by
        // hand that assh does not replace: it must be updated.
        Outcome::Rejected => bail!((i18n::t().msg.upload_agent_outdated)(&shell_words::quote(
            host
        ))),
    }
}
/// Downloads remote `path` to `~/Downloads/assh`, in a folder of its own.
pub async fn download(config: &Config, host: &str, path: &str) -> Result<PathBuf> {
    let name = Path::new(path)
        .file_name()
        .context(i18n::t().msg.name_invalid)?
        .to_string_lossy()
        .into_owned();
    let dir = dirs::home_dir()
        .context(i18n::t().msg.home_unavailable)?
        .join("Downloads/assh")
        .join(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .to_string(),
        );
    let created = dir.clone();
    tokio::task::spawn_blocking(move || fs::create_dir_all(created)).await??;
    download_into(
        config,
        host,
        path,
        dir,
        name,
        std::process::Stdio::inherit(),
    )
    .await
}

/// The folder assh was started in, where the attached terminal's downloads
/// go; `~/Downloads` when it is gone.
async fn download_folder() -> Result<PathBuf> {
    tokio::task::spawn_blocking(|| {
        std::env::current_dir().or_else(|_| {
            dirs::home_dir()
                .map(|home| home.join("Downloads"))
                .context(i18n::t().msg.home_unavailable)
        })
    })
    .await?
}

/// Downloads remote `path` as `name` into the folder assh was started in,
/// for the attached terminal: nothing of SSH reaches its screen.
pub async fn download_here(config: &Config, host: &str, path: &str, name: &str) -> Result<PathBuf> {
    download_into(
        config,
        host,
        path,
        download_folder().await?,
        name.to_owned(),
        std::process::Stdio::null(),
    )
    .await
}

/// Downloads remote `path` as `name` into the folder assh was started in,
/// over the file browser's `connection`: as the user it lists as.
pub async fn download_over(
    mut connection: crate::remote::browse::Connection,
    path: &str,
    name: &str,
) -> Result<PathBuf> {
    let dir = download_folder().await?;
    let name = name.to_owned();
    let (partial, output) =
        tokio::task::spawn_blocking(move || create_guarded(&dir, &name)).await??;
    let mut output = tokio::fs::File::from_std(output);
    connection.fetch(path, &mut output).await?;
    output.sync_all().await?;
    partial.keep().context(i18n::t().msg.download_failed)
}

/// Downloads remote `path` into `dir` as `name`, or, when that is taken,
/// as `name` with a number before its extension. What was written of a
/// download that fails or is given up is removed.
async fn download_into(
    config: &Config,
    host: &str,
    path: &str,
    dir: PathBuf,
    name: String,
    diagnostics: std::process::Stdio,
) -> Result<PathBuf> {
    crate::remote::bootstrap::ensure(config, host).await?;
    let mut command = ssh_command(
        config,
        host,
        &remote_command(config, &["file", "get", path]),
    )?;
    // Nothing it starts, a ProxyCommand included, may read the keyboard.
    crate::platform::detach_session(&mut command);
    // The guard exists as soon as the file does, so a download given up
    // while it is being created leaves nothing either.
    let (partial, output) =
        tokio::task::spawn_blocking(move || create_guarded(&dir, &name)).await??;
    let status = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(output)
        .stderr(diagnostics)
        .status()
        .await?;
    if !status.success() {
        bail!(i18n::t().msg.download_failed);
    }
    partial.keep().context(i18n::t().msg.download_failed)
}

/// A file being downloaded: removed unless kept, also when the download is
/// given up halfway, by a tab switch or the lock.
struct Partial(Option<PathBuf>);
impl Partial {
    fn keep(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}
impl Drop for Partial {
    fn drop(&mut self) {
        let Some(path) = self.0.take() else { return };
        // Off the runtime when there is one to take it.
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn_blocking(move || fs::remove_file(path));
            }
            Err(_) => {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// [`create_numbered`], with the guard that removes the file unless kept.
fn create_guarded(dir: &Path, name: &str) -> Result<(Partial, fs::File)> {
    let (path, file) = create_numbered(dir, name)?;
    Ok((Partial(Some(path)), file))
}

/// How many numbered names are tried before giving up.
const NUMBERED_NAMES: usize = 10_000;

/// `name` as the `number`th copy: `report.1.pdf`, or `notes.1` for a name
/// with no extension. The first is `name` itself.
fn numbered(name: &str, number: usize) -> String {
    if number == 0 {
        return name.to_owned();
    }
    let path = Path::new(name);
    match (
        path.file_stem().and_then(|stem| stem.to_str()),
        path.extension().and_then(|extension| extension.to_str()),
    ) {
        (Some(stem), Some(extension)) => format!("{stem}.{number}.{extension}"),
        _ => format!("{name}.{number}"),
    }
}

/// Creates the first free numbered name for `name` in `dir`, readable by
/// its owner only. A name taken by anything, a link included, is skipped,
/// never written through.
fn create_numbered(dir: &Path, name: &str) -> Result<(PathBuf, fs::File)> {
    if name.contains('\0') || Path::new(name).file_name() != Some(std::ffi::OsStr::new(name)) {
        bail!(i18n::t().msg.name_invalid);
    }
    for number in 0..NUMBERED_NAMES {
        let path = dir.join(numbered(name, number));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!(i18n::t().msg.name_invalid)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::platform::ClipboardContent;
#[cfg(target_os = "macos")]
fn clipboard_content(
    clipboard: &crate::platform::clipboard::Clipboard,
) -> Result<ClipboardContent> {
    if let Ok(files) = clipboard.files()
        && !files.is_empty()
    {
        return Ok(ClipboardContent::Files(
            files.into_iter().map(PathBuf::from).collect(),
        ));
    }
    if let Ok(png) = clipboard.png() {
        return Ok(ClipboardContent::Image(png));
    }
    Ok(ClipboardContent::Text(clipboard.text()?))
}
/// What is on the clipboard now. Blocking: call it off the runtime.
#[cfg(target_os = "macos")]
fn read_clipboard() -> Result<ClipboardContent> {
    clipboard_content(&crate::platform::clipboard::Clipboard::general())
}
#[cfg(target_os = "linux")]
fn read_clipboard() -> Result<ClipboardContent> {
    crate::platform::x11_clipboard::read()
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub async fn clipboard_paste(
    config: &Config,
    host: &str,
    session: Option<&str>,
    progress: Option<&Progress>,
) -> Result<String> {
    let content = tokio::task::spawn_blocking(read_clipboard).await??;
    paste_content(config, host, session, content, progress).await
}
#[cfg(all(target_os = "macos", test))]
async fn clipboard_paste_from(
    config: &Config,
    host: &str,
    clipboard: &crate::platform::clipboard::Clipboard,
) -> Result<String> {
    paste_content(config, host, None, clipboard_content(clipboard)?, None).await
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn paste_content(
    config: &Config,
    host: &str,
    session: Option<&str>,
    content: ClipboardContent,
    progress: Option<&Progress>,
) -> Result<String> {
    match content {
        ClipboardContent::Files(files) => {
            let mut paths = Vec::new();
            for file in files {
                paths.push(
                    shell_words::quote(&upload(config, host, session, &file, progress).await?)
                        .into_owned(),
                );
            }
            Ok(paths.join(" "))
        }
        ClipboardContent::Image(png) => {
            // The worker hands back the guard that owns the directory. If the
            // paste is cancelled meanwhile, Tokio drops that result, and with
            // it the directory, on the worker's thread.
            let temp = tokio::task::spawn_blocking(move || TempImage::write(&png)).await??;
            upload(config, host, session, &temp.file, progress)
                .await
                .map(|p| shell_words::quote(&p).into_owned())
        }
        ClipboardContent::Text(text) => Ok(text),
    }
}
/// A pasted image waiting for its upload, in a private directory of its
/// own that goes away with it.
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct TempImage {
    dir: PathBuf,
    file: PathBuf,
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl TempImage {
    /// Writes `png` to a new private file. Blocking: call it off the
    /// runtime.
    fn write(png: &[u8]) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let dir = std::env::temp_dir().join(format!(
            "assh-clipboard-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        // From here the directory is owned: a failure below removes it.
        let image = Self {
            file: dir.join("clipboard.png"),
            dir,
        };
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&image.file)?;
        std::io::Write::write_all(&mut file, png)?;
        Ok(image)
    }
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for TempImage {
    fn drop(&mut self) {
        // Removed before this returns, so that nothing is left even when
        // the process ends right after; on a runtime worker the runtime is
        // told first that this thread blocks for a moment.
        let remove = || {
            let _ = fs::remove_dir_all(&self.dir);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)
                if runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
            {
                tokio::task::block_in_place(remove)
            }
            _ => remove(),
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub async fn clipboard_paste(
    _config: &Config,
    _host: &str,
    _session: Option<&str>,
    _progress: Option<&Progress>,
) -> Result<String> {
    bail!(i18n::t().os.clipboard_unsupported)
}

/// Puts a downloaded file on the clipboard; says whether there is one to
/// put it on.
#[cfg(target_os = "macos")]
pub fn copy_download(path: &Path) -> Result<bool> {
    crate::platform::clipboard::Clipboard::general().set_download(path)?;
    Ok(true)
}
#[cfg(not(target_os = "macos"))]
pub fn copy_download(_path: &Path) -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod download_tests {
    use super::*;

    #[test]
    fn deploy_never_puts_an_older_agent_over_a_newer_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let agent = |version: &str| format!("#!/bin/sh\nprintf '%s\\n' '{version}'\n");
        let dst = dir.path().join("bin/assh");
        let deploy = |installed: Option<&str>, sent: &str| {
            let _ = fs::remove_file(&dst);
            if let Some(installed) = installed {
                fs::create_dir_all(dst.parent().unwrap()).unwrap();
                fs::write(&dst, installed).unwrap();
                fs::set_permissions(&dst, fs::Permissions::from_mode(0o700)).unwrap();
            }
            let mut child = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(deploy_command(&shell_words::quote(dst.to_str().unwrap())))
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::io::Write::write_all(&mut child.stdin.take().unwrap(), sent.as_bytes()).unwrap();
            let code = child.wait().unwrap().code();
            (code, fs::read_to_string(&dst).unwrap())
        };
        let (old, new) = (agent("assh 0.1.9"), agent("assh 0.2.0"));
        // An older one is refused and the newer one stays, byte for byte.
        for (installed, sent) in [
            ("assh 0.2.0", "assh 0.1.9"),
            ("assh 0.2.0", "assh 0.1.10"),
            ("assh 1.0.0", "assh 0.9.9"),
        ] {
            let (code, left) = deploy(Some(&agent(installed)), &agent(sent));
            assert_eq!(code, Some(DEPLOY_OLDER), "{sent} over {installed}");
            assert_eq!(left, agent(installed));
        }
        // The same, a newer one, nothing there, or one that cannot say its
        // version, as a broken agent, is replaced.
        assert_eq!(deploy(Some(&old), &old), (Some(0), old.clone()));
        assert_eq!(deploy(Some(&old), &new), (Some(0), new.clone()));
        assert_eq!(deploy(None, &old), (Some(0), old.clone()));
        assert_eq!(
            deploy(Some("#!/bin/sh\nexit 1\n"), &old),
            (Some(0), old.clone())
        );
        // A binary that cannot say its version fails, whatever its exit
        // code, and is not taken for an older one.
        assert_eq!(
            deploy(Some(&old), "#!/bin/sh\nexit 3\n"),
            (Some(1), old.clone())
        );
        assert_eq!(
            deploy(Some(&agent("garbage")), &old),
            (Some(0), old.clone())
        );
        // 0.1.10 is newer than 0.1.9, not older.
        assert_eq!(
            deploy(Some(&old), &agent("assh 0.1.10")),
            (Some(0), agent("assh 0.1.10"))
        );
    }

    #[tokio::test]
    async fn only_a_regular_file_is_uploaded() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        // Refused before any connection: nothing here reaches ssh.
        for path in [dir.path().to_owned(), dir.path().join("missing")] {
            let error = upload(&config, "dev", None, &path, None).await.unwrap_err();
            let expected = (i18n::t().msg.select_regular_file)(&path.display().to_string());
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn a_sized_upload_reports_its_progress_and_refuses_another_length() {
        let progress = |report: &[u8]| -> Vec<u64> {
            String::from_utf8(report.to_vec())
                .unwrap()
                .lines()
                .map(|line| {
                    line.strip_prefix("assh-progress ")
                        .unwrap()
                        .parse()
                        .unwrap()
                })
                .collect()
        };
        let (mut output, mut report) = (Vec::new(), Vec::new());
        copy_reporting(&b"hello"[..], &mut output, 5, &mut report).unwrap();
        assert_eq!(output, b"hello");
        assert_eq!(progress(&report), [0, 5]);
        // An empty file still says it started and that it ended.
        let (mut output, mut report) = (Vec::new(), Vec::new());
        copy_reporting(&b""[..], &mut output, 0, &mut report).unwrap();
        assert_eq!(progress(&report), [0, 0]);
        // A connection cut short, or more than was announced, fails.
        for (input, size) in [(&b"hell"[..], 5), (&b"hello!"[..], 5)] {
            let (mut output, mut report) = (Vec::new(), Vec::new());
            assert!(copy_reporting(input, &mut output, size, &mut report).is_err());
            assert!(output.len() <= 5);
        }
    }

    #[test]
    fn the_update_advice_quotes_the_host() {
        let advice =
            (i18n::Lang::En.text().msg.upload_agent_outdated)(&shell_words::quote("dev;touch x"));
        assert!(
            advice.contains("assh deploy 'dev;touch x' --binary"),
            "{advice}"
        );
    }

    #[test]
    fn a_taken_name_gets_a_number_before_its_extension() {
        assert_eq!(numbered("setup.exe", 0), "setup.exe");
        assert_eq!(numbered("setup.exe", 1), "setup.1.exe");
        assert_eq!(numbered("setup.exe", 2), "setup.2.exe");
        assert_eq!(numbered("archive.tar.gz", 1), "archive.tar.1.gz");
        assert_eq!(numbered("notes", 3), "notes.3");
        assert_eq!(numbered(".bashrc", 1), ".bashrc.1");
    }

    #[test]
    fn existing_files_and_links_are_never_written_through() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("setup.exe"), "mine").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("target"),
            dir.path().join("setup.1.exe"),
        )
        .unwrap();
        let (path, _file) = create_numbered(dir.path(), "setup.exe").unwrap();
        assert_eq!(path, dir.path().join("setup.2.exe"));
        assert_eq!(fs::read(dir.path().join("setup.exe")).unwrap(), b"mine");
        assert!(!outside.path().join("target").exists());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_name_that_is_not_one_plain_component_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["", ".", "..", "../up", "a/b", "nul\0"] {
            assert!(create_numbered(dir.path(), name).is_err(), "{name:?}");
        }
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[tokio::test]
    async fn a_download_given_up_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _file) = create_numbered(dir.path(), "big.iso").unwrap();
        drop(Partial(Some(path.clone())));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while path.exists() {
            assert!(std::time::Instant::now() < deadline, "partial file kept");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // Given up while the file is being created: the guard comes with
        // it, and goes with the result nobody waits for.
        let folder = dir.path().to_owned();
        let (start, started) = std::sync::mpsc::channel();
        let (created, done) = std::sync::mpsc::channel();
        let creating = tokio::task::spawn_blocking(move || {
            // Begins only once nobody waits for it any more.
            started.recv().unwrap();
            let guarded = create_guarded(&folder, "late.iso");
            created.send(()).unwrap();
            guarded
        });
        drop(creating);
        start.send(()).unwrap();
        done.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        let late = dir.path().join("late.iso");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while late.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "file created late kept"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let (kept, _file) = create_numbered(dir.path(), "done.bin").unwrap();
        assert_eq!(Partial(Some(kept.clone())).keep(), Some(kept.clone()));
        assert!(kept.exists());
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    #[test]
    fn a_pasted_image_is_private_and_goes_away_with_its_guard() {
        use std::os::unix::fs::PermissionsExt;
        let image = TempImage::write(b"png bytes").unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&image.dir), 0o700);
        assert_eq!(mode(&image.file), 0o600);
        assert_eq!(fs::read(&image.file).unwrap(), b"png bytes");
        let dir = image.dir.clone();
        drop(image);
        assert!(!dir.exists());
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_paste_leaves_no_image_behind() {
        let (sent, created) = tokio::sync::oneshot::channel();
        let (release, cancelled) = std::sync::mpsc::channel::<()>();
        let task = tokio::task::spawn_blocking(move || {
            let image = TempImage::write(b"png bytes")?;
            sent.send(image.dir.clone()).unwrap();
            // The paste is cancelled while the worker still runs.
            let _ = cancelled.recv_timeout(std::time::Duration::from_secs(5));
            Ok::<_, anyhow::Error>(image)
        });
        let dir = tokio::time::timeout(std::time::Duration::from_secs(5), created)
            .await
            .unwrap()
            .unwrap();
        drop(task);
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while dir.exists() {
            assert!(std::time::Instant::now() < deadline, "{dir:?} was left");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "Opt-in: ASSH_LIVE_CONFIG/ASSH_LIVE_HOST select a real SSH test destination"]
    async fn live_private_clipboard() -> Result<()> {
        use clipboard_rs::common::{RustImage, RustImageData};
        let config = Config::load(Path::new(&std::env::var("ASSH_LIVE_CONFIG")?))?;
        let host = std::env::var("ASSH_LIVE_HOST")?;
        struct RemoteFiles<'a> {
            config: &'a Config,
            host: &'a str,
            paths: Vec<String>,
        }
        impl Drop for RemoteFiles<'_> {
            fn drop(&mut self) {
                for path in &self.paths {
                    let command = format!(
                        "rm -f -- {}; rmdir -- {}",
                        shell_words::quote(path),
                        shell_words::quote(&Path::new(path).parent().unwrap().to_string_lossy())
                    );
                    if let Ok(mut ssh) = ssh_command(self.config, self.host, &command) {
                        let _ = ssh.output();
                    }
                }
            }
        }
        let mut remote = RemoteFiles {
            config: &config,
            host: &host,
            paths: vec![],
        };
        let board = crate::platform::clipboard::Clipboard::private();
        let png = include_bytes!("../../tests/fixtures/pixel.png");
        board.set_image(png)?;
        let pasted = clipboard_paste_from(&config, &host, &board).await?;
        let image_path = shell_words::split(&pasted)?.remove(0);
        remote.paths.push(image_path.clone());
        let downloaded = download(&config, &host, &image_path).await?;
        let result = async {
            let expected = RustImageData::from_bytes(png)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .to_rgba8()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let actual = RustImageData::from_path(&downloaded.to_string_lossy())
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .to_rgba8()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            assert_eq!(expected.as_raw(), actual.as_raw());
            board.set_download(&downloaded)?;
            assert_eq!(board.files()?, [downloaded.to_string_lossy()]);
            assert_eq!(
                board
                    .image()?
                    .to_rgba8()
                    .map_err(|e| anyhow::anyhow!("{e}"))?
                    .as_raw(),
                expected.as_raw()
            );
            let fixture = tempfile::tempdir()?;
            let path = fixture.path().join("arquivo com espaços.bin");
            fs::write(&path, b"\0\xffbinary clipboard\r\n")?;
            board.set_download(&path)?;
            let pasted = clipboard_paste_from(&config, &host, &board).await?;
            let path = shell_words::split(&pasted)?.remove(0);
            remote.paths.push(path.clone());
            let output = ssh_command(
                &config,
                &host,
                &remote_command(&config, &["file", "get", &path]),
            )?
            .output()?;
            assert!(output.status.success());
            assert_eq!(output.stdout, b"\0\xffbinary clipboard\r\n");
            Ok(())
        }
        .await;
        let _ = fs::remove_file(&downloaded);
        let _ = fs::remove_dir(downloaded.parent().unwrap());
        result
    }
}
