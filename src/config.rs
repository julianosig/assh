use crate::i18n;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub auto_install: bool,
    pub remote_binary: String,
    pub remote_runtime: Option<String>,
    pub ssh_config: PathBuf,
    pub restore_sessions: bool,
    pub keep_alive_seconds: u32,
    pub keep_alive_count: u32,
    pub connect_timeout_seconds: u32,
    pub reconnect_max_seconds: u64,
    /// Seconds without input after which the interface locks.
    pub auto_lock_seconds: u64,
    pub backup: Backup,
    pub tunnels: Vec<Tunnel>,
}

/// Options of the encrypted backup that are safe to keep in plain text.
/// Where the backup lives and its credentials are not here: they rest
/// sealed in the vault.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backup {
    /// Files outside the home directory that the backup may include.
    pub include: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_install: true,
            remote_binary: "~/.local/bin/assh".into(),
            remote_runtime: None,
            ssh_config: dirs::home_dir().unwrap_or_default().join(".ssh/config"),
            restore_sessions: true,
            keep_alive_seconds: 15,
            keep_alive_count: 3,
            connect_timeout_seconds: 10,
            reconnect_max_seconds: 60,
            auto_lock_seconds: 300,
            backup: Backup::default(),
            tunnels: vec![],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tunnel {
    pub name: String,
    pub host: String,
    pub kind: TunnelKind,
    /// OpenSSH forwarding specification, for example 127.0.0.1:5433:localhost:5432.
    pub forward: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TunnelKind {
    Local,
    Remote,
    Dynamic,
}
impl TunnelKind {
    pub fn flag(self) -> &'static str {
        match self {
            Self::Local => "-L",
            Self::Remote => "-R",
            Self::Dynamic => "-D",
        }
    }
}

pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && !host.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = if path.exists() {
            Some(fs::read_to_string(path)?)
        } else {
            None
        };
        Self::parse(text.as_deref(), path)
    }

    /// The configuration that `text`, the content of the file at `path`,
    /// describes; the defaults when there is no file. For a caller that
    /// must read the file its own way before trusting it.
    pub fn parse(text: Option<&str>, path: &Path) -> Result<Self> {
        let mut config = match text {
            Some(text) => toml::from_str::<Self>(text)
                .with_context(|| (i18n::t().msg.config_invalid)(&path.display().to_string()))?,
            None => Self::default(),
        };
        config.ssh_config = expand_home(&config.ssh_config);
        if config.ssh_config.is_relative() {
            config.ssh_config = path
                .parent()
                .unwrap_or(Path::new("."))
                .join(&config.ssh_config);
        }
        if config.ssh_config != Self::default().ssh_config && !config.ssh_config.is_file() {
            bail!((i18n::t().msg.ssh_config_missing)(
                &config.ssh_config.display().to_string()
            ));
        }
        if config.keep_alive_seconds == 0
            || config.keep_alive_count == 0
            || config.connect_timeout_seconds == 0
            || config.reconnect_max_seconds == 0
            || config.auto_lock_seconds == 0
        {
            bail!(i18n::t().msg.timing_not_positive);
        }
        let mut names = HashSet::new();
        for tunnel in &config.tunnels {
            if !valid_host(&tunnel.host)
                || tunnel.name.is_empty()
                || !names.insert(&tunnel.name)
                || tunnel.forward.is_empty()
                || tunnel.forward.chars().any(char::is_whitespace)
            {
                bail!((i18n::t().msg.tunnel_invalid)(&tunnel.name));
            }
        }
        Ok(config)
    }
}

pub fn expand_home(path: &Path) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix("~/")) {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => path.to_path_buf(),
    }
}

/// Discover only literal aliases. OpenSSH itself evaluates Host/Match/options at connection time.
pub fn discover_hosts(path: &Path) -> Result<Vec<String>> {
    let mut hosts = HashSet::new();
    let mut visited = HashSet::new();
    if path.exists() {
        discover(path, &mut visited, &mut hosts)?;
    }
    let mut hosts: Vec<_> = hosts.into_iter().collect();
    hosts.sort();
    Ok(hosts)
}

fn discover(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
    hosts: &mut HashSet<String>,
) -> Result<()> {
    let canonical = fs::canonicalize(path)
        .with_context(|| (i18n::t().msg.ssh_include)(&path.display().to_string()))?;
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }
    if visited.len() > 256 {
        bail!(i18n::t().msg.too_many_includes);
    }
    for line in fs::read_to_string(&canonical)?.lines() {
        // shell_words handles quotes and comments; '=' is legal between keyword and value.
        let normalized = line.trim_start();
        let split = normalized.find(|c: char| c.is_whitespace() || c == '=');
        let Some(split) = split else { continue };
        let key = &normalized[..split];
        let values = normalized[split..]
            .trim_start()
            .trim_start_matches('=')
            .trim_start();
        if !(key.eq_ignore_ascii_case("host") || key.eq_ignore_ascii_case("include")) {
            continue;
        }
        let words = shell_words::split(values)
            .with_context(|| (i18n::t().msg.ssh_line_invalid)(&path.display().to_string()))?;
        if key.eq_ignore_ascii_case("host") {
            for host in words {
                if valid_host(&host) && !host.contains(['*', '?', '!', '[', ']']) {
                    hosts.insert(host);
                }
            }
        } else {
            for pattern in words {
                let mut pattern = expand_home(Path::new(&pattern));
                if pattern.is_relative() {
                    // OpenSSH resolves user Include paths against ~/.ssh, not the including file.
                    pattern = dirs::home_dir()
                        .unwrap_or_default()
                        .join(".ssh")
                        .join(pattern);
                }
                for entry in glob::glob(&pattern.to_string_lossy())? {
                    discover(&entry?, visited, hosts)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_includes_cycles_and_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("config");
        let extra = dir.path().join("extra");
        fs::write(
            &root,
            format!(
                "Host=prod staging *.internal !excluded\nInclude \"{}\"\nHost prod # comment\n",
                extra.display()
            ),
        )
        .unwrap();
        fs::write(&extra, format!("Host \"db\"\nInclude {}\n", root.display())).unwrap();
        assert_eq!(discover_hosts(&root).unwrap(), ["db", "prod", "staging"]);
    }
    #[test]
    fn backup_and_lock_options_load_and_a_zero_lock_time_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(dir.path().join("ssh_config"), "Host prod\n").unwrap();
        // A relative ssh_config is resolved against the configuration file,
        // which is what the backup follows to find the keys.
        fs::write(
            &path,
            "ssh_config = \"ssh_config\"\nauto_lock_seconds = 60\n[backup]\ninclude = [\"/etc/ssh/extra.conf\"]\n",
        )
        .unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.ssh_config, dir.path().join("ssh_config"));
        assert_eq!(config.auto_lock_seconds, 60);
        assert_eq!(
            config.backup.include,
            [PathBuf::from("/etc/ssh/extra.conf")]
        );
        assert_eq!(Config::default().auto_lock_seconds, 300);
        assert!(Config::default().backup.include.is_empty());

        fs::write(&path, "auto_lock_seconds = 0\n").unwrap();
        assert!(Config::load(&path).is_err());
        // Where the backup lives is never read from this file.
        fs::write(&path, "[backup]\nbucket = \"x\"\n").unwrap();
        assert!(Config::load(&path).is_err());
        // The shipped example stays loadable.
        let example: Config = toml::from_str(include_str!("../config.example.toml")).unwrap();
        assert_eq!(example.auto_lock_seconds, 300);
    }
    #[test]
    fn rejects_option_hosts() {
        assert!(!valid_host("-oProxyCommand=evil"));
        assert!(!valid_host("a\nb"));
    }
}
