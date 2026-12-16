use crate::i18n;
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

pub fn deploy(config: &Config, host: &str, binary: &Path) -> Result<()> {
    let destination = shell_path(&config.remote_binary);
    let remote = format!(
        "set -eu; umask 077; dst={destination}; mkdir -p \"$(dirname \"$dst\")\"; tmp=\"$dst.upload.$$\"; trap 'rm -f \"$tmp\"' EXIT; cat > \"$tmp\"; chmod 700 \"$tmp\"; \"$tmp\" --version; mv -f \"$tmp\" \"$dst\""
    );
    let status = ssh_command(config, host, &remote)?
        .stdin(fs::File::open(binary)?)
        .status()?;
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
pub fn receive(name: &str) -> Result<()> {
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
    let shared = crate::platform::share::recipient().and_then(|recipient| {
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
        std::io::copy(&mut std::io::stdin().lock(), &mut output)?;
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
pub async fn upload(config: &Config, host: &str, path: &Path) -> Result<String> {
    if !path.is_file() {
        bail!((i18n::t().msg.select_regular_file)(
            &path.display().to_string()
        ));
    }
    crate::remote::bootstrap::ensure(config, host).await?;
    let filename = path
        .file_name()
        .context(i18n::t().msg.name_invalid)?
        .to_string_lossy();
    let command = remote_command(config, &["file", "put", &filename]);
    let output =
        crate::remote::bootstrap::output(config, host, &command, Some(path.to_owned())).await?;
    if !output.status.success() {
        bail!((i18n::t().msg.upload_failed)(&String::from_utf8_lossy(
            &output.stderr
        )));
    }
    let remote = String::from_utf8(output.stdout)?.trim_end().to_string();
    if !remote.starts_with('/') || remote.contains(['\n', '\r']) {
        bail!(i18n::t().msg.upload_response_invalid);
    }
    Ok(remote)
}
pub async fn download(config: &Config, host: &str, path: &str) -> Result<PathBuf> {
    crate::remote::bootstrap::ensure(config, host).await?;
    let name = Path::new(path)
        .file_name()
        .context(i18n::t().msg.name_invalid)?;
    let dir = dirs::home_dir()
        .context(i18n::t().msg.home_unavailable)?
        .join("Downloads/assh")
        .join(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .to_string(),
        );
    fs::create_dir_all(&dir)?;
    let destination = dir.join(name);
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&destination)?;
    let command = remote_command(config, &["file", "get", path]);
    let status = tokio::process::Command::from(ssh_command(config, host, &command)?)
        .kill_on_drop(true)
        .stdout(output)
        .status()
        .await?;
    if !status.success() {
        let _ = fs::remove_file(&destination);
        bail!(i18n::t().msg.download_failed);
    }
    Ok(destination)
}

#[cfg(target_os = "macos")]
enum ClipboardContent {
    Files(Vec<String>),
    /// The image as PNG bytes.
    Image(Vec<u8>),
    Text(String),
}
#[cfg(target_os = "macos")]
fn clipboard_content(
    clipboard: &crate::platform::clipboard::Clipboard,
) -> Result<ClipboardContent> {
    if let Ok(files) = clipboard.files()
        && !files.is_empty()
    {
        return Ok(ClipboardContent::Files(files));
    }
    if let Ok(png) = clipboard.png() {
        return Ok(ClipboardContent::Image(png));
    }
    Ok(ClipboardContent::Text(clipboard.text()?))
}
#[cfg(target_os = "macos")]
pub async fn clipboard_paste(config: &Config, host: &str) -> Result<String> {
    let content = tokio::task::spawn_blocking(|| {
        clipboard_content(&crate::platform::clipboard::Clipboard::general())
    })
    .await??;
    paste_content(config, host, content).await
}
#[cfg(all(target_os = "macos", test))]
async fn clipboard_paste_from(
    config: &Config,
    host: &str,
    clipboard: &crate::platform::clipboard::Clipboard,
) -> Result<String> {
    paste_content(config, host, clipboard_content(clipboard)?).await
}
#[cfg(target_os = "macos")]
async fn paste_content(config: &Config, host: &str, content: ClipboardContent) -> Result<String> {
    match content {
        ClipboardContent::Files(files) => {
            let mut paths = Vec::new();
            for file in files {
                paths.push(
                    shell_words::quote(&upload(config, host, Path::new(&file)).await?).into_owned(),
                );
            }
            Ok(paths.join(" "))
        }
        ClipboardContent::Image(png) => {
            // The worker hands back the guard that owns the directory. If the
            // paste is cancelled meanwhile, Tokio drops that result, and with
            // it the directory, on the worker's thread.
            let temp = tokio::task::spawn_blocking(move || TempImage::write(&png)).await??;
            upload(config, host, &temp.file)
                .await
                .map(|p| shell_words::quote(&p).into_owned())
        }
        ClipboardContent::Text(text) => Ok(text),
    }
}
/// A pasted image waiting for its upload, in a private directory of its
/// own that goes away with it.
#[cfg(target_os = "macos")]
struct TempImage {
    dir: PathBuf,
    file: PathBuf,
}
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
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
#[cfg(not(target_os = "macos"))]
pub async fn clipboard_paste(_config: &Config, _host: &str) -> Result<String> {
    bail!(i18n::t().os.clipboard_macos_only)
}

#[cfg(target_os = "macos")]
pub fn copy_download(path: &Path) -> Result<()> {
    crate::platform::clipboard::Clipboard::general().set_download(path)
}
#[cfg(not(target_os = "macos"))]
pub fn copy_download(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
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
