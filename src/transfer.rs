use crate::{
    config::{Config, valid_host},
    ssh::common_args,
};
use anyhow::{Context, Result, bail};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn shell_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        format!("\"$HOME\"/{}", shell_words::quote(rest))
    } else {
        shell_words::quote(path).into_owned()
    }
}
pub fn remote_command(config: &Config, args: &[&str]) -> String {
    let mut command = shell_path(&config.remote_binary);
    for arg in args {
        command.push(' ');
        command.push_str(&shell_words::quote(arg));
    }
    if args.first() == Some(&"agent")
        && let Some(runtime) = &config.remote_runtime
    {
        command.push_str(" --runtime ");
        command.push_str(&shell_words::quote(runtime));
    }
    command
}
pub fn ssh_command(config: &Config, host: &str, remote: &str) -> Result<Command> {
    if !valid_host(host) {
        bail!("Host inválido");
    }
    let mut command = Command::new("ssh");
    command.args(common_args(config)).args([
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "RemoteCommand=none",
        "-o",
        "SessionType=default",
        host,
        remote,
    ]);
    Ok(command)
}
pub fn deploy(config: &Config, host: &str, binary: &Path) -> Result<()> {
    let destination = shell_path(&config.remote_binary);
    let remote = format!(
        "set -eu; umask 077; dst={destination}; mkdir -p \"$(dirname \"$dst\")\"; tmp=\"$dst.upload.$$\"; trap 'rm -f \"$tmp\"' EXIT; cat > \"$tmp\"; chmod 700 \"$tmp\"; \"$tmp\" --version; mv -f \"$tmp\" \"$dst\""
    );
    let status = ssh_command(config, host, &remote)?
        .stdin(fs::File::open(binary)?)
        .status()?;
    if !status.success() {
        bail!("Deploy falhou: confirme o SO/arquitetura do binário e as permissões do usuário");
    }
    println!("Binário instalado no usuário remoto, sem sudo.");
    Ok(())
}
fn uploads() -> Result<PathBuf> {
    let dir = dirs::home_dir()
        .context("HOME indisponível")?
        .join(".local/share/assh/uploads");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub fn receive(name: &str) -> Result<()> {
    let filename = Path::new(name)
        .file_name()
        .context("Nome de arquivo inválido")?
        .to_string_lossy();
    if filename.is_empty() || filename == "." || filename == ".." || filename.contains(['\n', '\r'])
    {
        bail!("Nome inválido");
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let name = format!("{id}-{}", std::process::id());
    use std::os::unix::fs::PermissionsExt;
    // Programa em primeiro plano com outro usuário (su/sudo): o upload precisa ser legível por ele.
    let shared = crate::share::recipient().and_then(|recipient| {
        let dir = crate::share::base().ok()?.join(&name);
        fs::create_dir(&dir).ok()?;
        let granted = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(anyhow::Error::from)
            .and_then(|()| crate::share::grant(&fs::File::open(&dir)?, recipient, true));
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
            crate::share::grant(&output, recipient, false)?;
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
        bail!("Somente arquivos regulares");
    }
    std::io::copy(&mut file, &mut std::io::stdout().lock())?;
    Ok(())
}
pub async fn upload(config: &Config, host: &str, path: &Path) -> Result<String> {
    if !path.is_file() {
        bail!("Selecione um arquivo regular: {}", path.display());
    }
    crate::bootstrap::ensure(config, host).await?;
    let filename = path.file_name().context("Nome inválido")?.to_string_lossy();
    let command = remote_command(config, &["file", "put", &filename]);
    let output = crate::bootstrap::output(config, host, &command, Some(path.to_owned())).await?;
    if !output.status.success() {
        bail!("Upload falhou: {}", String::from_utf8_lossy(&output.stderr));
    }
    let remote = String::from_utf8(output.stdout)?.trim_end().to_string();
    if !remote.starts_with('/') || remote.contains(['\n', '\r']) {
        bail!("Resposta de upload inválida");
    }
    Ok(remote)
}
pub async fn download(config: &Config, host: &str, path: &str) -> Result<PathBuf> {
    crate::bootstrap::ensure(config, host).await?;
    let name = Path::new(path).file_name().context("Nome inválido")?;
    let dir = dirs::home_dir()
        .context("HOME indisponível")?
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
        bail!("Download falhou");
    }
    Ok(destination)
}

#[cfg(target_os = "macos")]
enum ClipboardContent {
    Files(Vec<String>),
    Image(clipboard_rs::common::RustImageData),
    Text(String),
}
#[cfg(target_os = "macos")]
fn clipboard_content(clipboard: &crate::clipboard::Clipboard) -> Result<ClipboardContent> {
    if let Ok(files) = clipboard.files()
        && !files.is_empty()
    {
        return Ok(ClipboardContent::Files(files));
    }
    if let Ok(image) = clipboard.image() {
        return Ok(ClipboardContent::Image(image));
    }
    Ok(ClipboardContent::Text(clipboard.text()?))
}
#[cfg(target_os = "macos")]
pub async fn clipboard_paste(config: &Config, host: &str) -> Result<String> {
    let content =
        tokio::task::spawn_blocking(|| clipboard_content(&crate::clipboard::Clipboard::general()))
            .await??;
    paste_content(config, host, content).await
}
#[cfg(all(target_os = "macos", test))]
async fn clipboard_paste_from(
    config: &Config,
    host: &str,
    clipboard: &crate::clipboard::Clipboard,
) -> Result<String> {
    paste_content(config, host, clipboard_content(clipboard)?).await
}
#[cfg(target_os = "macos")]
async fn paste_content(config: &Config, host: &str, content: ClipboardContent) -> Result<String> {
    use clipboard_rs::common::RustImage;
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
        ClipboardContent::Image(image) => {
            let (dir, temp) = tokio::task::spawn_blocking(move || -> Result<_> {
                let dir = std::env::temp_dir().join(format!(
                    "assh-clipboard-{}-{}",
                    std::process::id(),
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
                ));
                fs::create_dir(&dir)?;
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
                let temp = dir.join("clipboard.png");
                image
                    .save_to_path(temp.to_str().context("Caminho inválido")?)
                    .map_err(|e| anyhow::anyhow!("Imagem: {e}"))?;
                Ok((dir, temp))
            })
            .await??;
            struct Temp(PathBuf);
            impl Drop for Temp {
                fn drop(&mut self) {
                    let _ = fs::remove_dir_all(&self.0);
                }
            }
            let _temp = Temp(dir);
            upload(config, host, &temp)
                .await
                .map(|p| shell_words::quote(&p).into_owned())
        }
        ClipboardContent::Text(text) => Ok(text),
    }
}
#[cfg(not(target_os = "macos"))]
pub async fn clipboard_paste(_config: &Config, _host: &str) -> Result<String> {
    bail!("Clipboard nativo disponível no cliente macOS; use upload/download para arquivos")
}

#[cfg(target_os = "macos")]
pub fn copy_download(path: &Path) -> Result<()> {
    crate::clipboard::Clipboard::general().set_download(path)
}
#[cfg(not(target_os = "macos"))]
pub fn copy_download(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_path_does_not_interpolate_shell_input() {
        assert_eq!(
            shell_path("~/bin/a; touch evil"),
            "\"$HOME\"/'bin/a; touch evil'"
        );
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
        let board = crate::clipboard::Clipboard::private();
        let png = include_bytes!("../tests/fixtures/pixel.png");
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
