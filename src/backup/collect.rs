//! Gathering what a backup contains: assh's configuration, the ssh_config
//! file with what it includes, and the private keys it uses.
//!
//! The list of files comes from ssh_config, which other programs and
//! dotfile managers also write, so nothing in it is trusted to be small, to
//! be a regular file, or to stay inside the home directory. Every candidate
//! is resolved, checked against the home directory, opened without
//! following a link or waiting on a FIFO, checked again on the open
//! descriptor, and read up to a limit.

use super::archive::{Entry, valid_path};
use std::{
    collections::BTreeSet,
    io::Read,
    path::{Component, Path, PathBuf},
};
use zeroize::Zeroizing;

/// The largest single file that is backed up.
pub const FILE_LIMIT: u64 = 1024 * 1024;
/// The most files one snapshot holds.
pub const MAX_FILES: usize = 256;
/// The most bytes one snapshot holds.
pub const TOTAL_LIMIT: u64 = 16 * 1024 * 1024;
/// How many ssh_config files are followed through `Include`.
const MAX_CONFIGS: usize = 64;

const DEFAULT_IDENTITIES: [&str; 5] = [
    "id_rsa",
    "id_ecdsa",
    "id_ecdsa_sk",
    "id_ed25519",
    "id_ed25519_sk",
];

/// How far a path is trusted to name something that belongs in a backup.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// Named by the person: assh's configuration and the ssh_config file
    /// it points to. Anywhere under the home directory.
    Named,
    /// Found inside ssh_config, through `Include` or `IdentityFile`, or a
    /// default identity. ssh_config is also written by other programs, so
    /// what it names is taken only from the SSH directory: a line pointing
    /// at `~/.aws/credentials` does not put that file in the backup.
    Discovered,
    /// Listed in `[backup] include`: wherever it is.
    Approved,
}

/// Why a file that was asked for is not in the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skipped {
    /// Resolves outside the home directory and is not listed in
    /// `[backup] include`.
    OutsideHome,
    /// Named inside ssh_config but resolves outside `~/.ssh`, and is not
    /// listed in `[backup] include`.
    OutsideSsh,
    /// A directory, FIFO, socket or device.
    NotRegular,
    TooLarge,
    /// The file or snapshot limit was reached before this file.
    LimitReached,
    /// `IdentityFile` with a token only OpenSSH can expand, or relative.
    Unresolvable,
    Unreadable,
}

#[derive(Default)]
pub struct Collected {
    pub entries: Vec<Entry>,
    pub skipped: BTreeSet<(String, Skipped)>,
    total: u64,
}

/// What the collector reads from.
pub struct Sources<'a> {
    pub home: &'a Path,
    /// assh's configuration file; missing is fine.
    pub config: &'a Path,
    pub ssh_config: &'a Path,
    /// Files approved in `[backup] include`, wherever they are.
    pub include: &'a [PathBuf],
}

impl Collected {
    /// Adds data that has no file of its own, such as the saved tabs.
    pub fn add_data(&mut self, path: &str, bytes: Vec<u8>) {
        let bytes = Zeroizing::new(bytes);
        if self.entries.len() >= MAX_FILES || self.total + bytes.len() as u64 > TOTAL_LIMIT {
            self.skipped.insert((path.into(), Skipped::LimitReached));
            return;
        }
        self.total += bytes.len() as u64;
        self.entries.push(Entry {
            path: path.into(),
            mode: 0o600,
            bytes,
        });
    }

    /// Adds the file at `path`. `required` files are reported when missing;
    /// optional ones, such as default identities, are simply absent.
    fn add_file(&mut self, sources: &Sources, path: &Path, trust: Trust, required: bool) {
        let stored = stored_path(sources.home, path);
        if self.entries.iter().any(|entry| entry.path == stored) {
            return;
        }
        // A name a restore would refuse is never written in the first place.
        if !valid_path(&stored) {
            if required {
                self.skipped.insert((stored, Skipped::Unresolvable));
            }
            return;
        }
        // A file approved by name stays approved however it was found.
        let trust = if sources
            .include
            .iter()
            .any(|approved| expand_home_in(sources.home, &approved.to_string_lossy()) == path)
        {
            Trust::Approved
        } else {
            trust
        };
        match read(sources.home, path, trust) {
            Ok(Some((mode, bytes))) => {
                if self.entries.len() >= MAX_FILES || self.total + bytes.len() as u64 > TOTAL_LIMIT
                {
                    self.skipped.insert((stored, Skipped::LimitReached));
                    return;
                }
                self.total += bytes.len() as u64;
                self.entries.push(Entry {
                    path: stored,
                    mode,
                    bytes,
                });
            }
            Ok(None) if required => {
                self.skipped.insert((stored, Skipped::Unreadable));
            }
            Ok(None) => {}
            Err(reason) => {
                self.skipped.insert((stored, reason));
            }
        }
    }
}

/// Everything on disk that belongs in a snapshot.
pub fn collect(sources: &Sources) -> Collected {
    let mut collected = Collected::default();
    collected.add_file(sources, sources.config, Trust::Named, false);
    let mut identities = Vec::new();
    let mut visited = BTreeSet::new();
    scan(
        sources,
        sources.ssh_config,
        Trust::Named,
        &mut collected,
        &mut identities,
        &mut visited,
    );
    let ssh = sources.home.join(".ssh");
    for name in DEFAULT_IDENTITIES {
        for path in key_files(&ssh.join(name)) {
            collected.add_file(sources, &path, Trust::Discovered, false);
        }
    }
    for identity in identities {
        for (index, path) in key_files(&identity).into_iter().enumerate() {
            // The key itself was asked for by name; its companions may not exist.
            collected.add_file(sources, &path, Trust::Discovered, index == 0);
        }
    }
    for path in sources.include {
        let path = expand_home_in(sources.home, &path.to_string_lossy());
        collected.add_file(sources, &path, Trust::Approved, true);
    }
    collected
}

/// A private key with the public key and certificate that go with it.
fn key_files(key: &Path) -> [PathBuf; 3] {
    let with = |suffix: &str| {
        let mut name = key.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    [key.to_path_buf(), with(".pub"), with("-cert.pub")]
}

/// Adds one ssh_config file and follows its `Include` and `IdentityFile`
/// lines. Each file is read once, so a cycle of includes ends.
fn scan(
    sources: &Sources,
    path: &Path,
    trust: Trust,
    collected: &mut Collected,
    identities: &mut Vec<PathBuf>,
    visited: &mut BTreeSet<PathBuf>,
) {
    let Ok(canonical) = path.canonicalize() else {
        return;
    };
    if visited.len() >= MAX_CONFIGS || !visited.insert(canonical) {
        return;
    }
    collected.add_file(sources, path, trust, false);
    let stored = stored_path(sources.home, path);
    let Some(entry) = collected.entries.iter().find(|entry| entry.path == stored) else {
        return;
    };
    let text = String::from_utf8_lossy(&entry.bytes).into_owned();
    for line in text.lines() {
        let line = line.trim_start();
        let Some(split) = line.find(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        let (keyword, values) = line.split_at(split);
        let values = values.trim_start().trim_start_matches('=').trim_start();
        let Ok(words) = shell_words::split(values) else {
            continue;
        };
        if keyword.eq_ignore_ascii_case("include") {
            for word in words {
                let mut pattern = expand_home_in(sources.home, &word);
                if pattern.is_relative() {
                    // OpenSSH resolves a relative Include against ~/.ssh.
                    pattern = sources.home.join(".ssh").join(pattern);
                }
                // `**` walks whole trees, through linked directories too;
                // no ssh_config needs it, and nothing here follows it.
                if word.contains("**") {
                    collected.skipped.insert((word, Skipped::Unresolvable));
                    continue;
                }
                let Ok(matches) = glob::glob(&pattern.to_string_lossy()) else {
                    continue;
                };
                // The expansion itself is bounded, not only what is kept.
                for included in matches.flatten().take(MAX_CONFIGS) {
                    scan(
                        sources,
                        &included,
                        Trust::Discovered,
                        collected,
                        identities,
                        visited,
                    );
                }
            }
        } else if keyword.eq_ignore_ascii_case("identityfile") {
            for word in words {
                // `none` is OpenSSH's way of saying "no key file".
                if word.eq_ignore_ascii_case("none") {
                    continue;
                }
                match identity(sources.home, &word) {
                    Some(path) => identities.push(path),
                    None => {
                        collected.skipped.insert((word, Skipped::Unresolvable));
                    }
                }
            }
        }
    }
}

/// Where an `IdentityFile` value points, when that can be known without
/// running OpenSSH: `~` and `%d` are the home directory; any other token
/// depends on the host being connected to.
fn identity(home: &Path, value: &str) -> Option<PathBuf> {
    let value = value.replace("%d", &home.to_string_lossy());
    if value.contains('%') {
        return None;
    }
    let path = expand_home_in(home, &value);
    path.is_absolute().then_some(path)
}

fn expand_home_in(home: &Path, value: &str) -> PathBuf {
    match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(value),
    }
}

/// How a file is named inside the backup: `~/…` when it is under the home
/// directory, so it restores on a machine with another user name, and its
/// absolute path otherwise.
pub fn stored_path(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.components().all(|c| matches!(c, Component::Normal(_))) => {
            format!("~/{}", rest.to_string_lossy())
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

/// The text of the file at `path`, wherever it is, read under the same
/// conditions as a collected file; `None` when it cannot be read so. For
/// assh's own configuration, which is parsed here and not only stored.
pub fn read_text(path: &Path) -> Option<String> {
    let (_, bytes) = read(Path::new("/"), path, Trust::Approved).ok()??;
    String::from_utf8(bytes.to_vec()).ok()
}

/// The permission bits and the content of a file.
type FileData = (u32, Zeroizing<Vec<u8>>);

/// The mode and content of the regular file at `path`; `Ok(None)` when
/// nothing is there.
fn read(home: &Path, path: &Path, trust: Trust) -> Result<Option<FileData>, Skipped> {
    use std::os::unix::fs::MetadataExt;
    // Resolving first gives the real location, which is what the home check
    // must judge: a link under the home directory may point anywhere.
    let canonical = match path.canonicalize() {
        Ok(canonical) => canonical,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Skipped::Unreadable),
    };
    let home = home.canonicalize().map_err(|_| Skipped::Unreadable)?;
    if trust != Trust::Approved && !canonical.starts_with(&home) {
        return Err(Skipped::OutsideHome);
    }
    // The SSH directory may itself be a link (to a dotfiles checkout, say);
    // where it really is, is what "inside it" means.
    if trust == Trust::Discovered {
        let ssh = home.join(".ssh");
        let ssh = ssh.canonicalize().unwrap_or(ssh);
        if !canonical.starts_with(&ssh) {
            return Err(Skipped::OutsideSsh);
        }
    }
    // What is opened is the resolved path itself: every step of it is
    // taken without following a link, so a directory swapped for one after
    // the check above leads nowhere. The open does not wait on a FIFO, and
    // the type is checked on the descriptor, so what is read is what was
    // checked.
    let file = crate::platform::open_without_links(&canonical).map_err(|_| Skipped::Unreadable)?;
    let metadata = file.metadata().map_err(|_| Skipped::Unreadable)?;
    if !metadata.is_file() {
        return Err(Skipped::NotRegular);
    }
    if metadata.len() > FILE_LIMIT {
        return Err(Skipped::TooLarge);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    // The file may grow after the check, so the read is bounded as well.
    let read = file
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Skipped::Unreadable)?;
    if read as u64 > FILE_LIMIT {
        return Err(Skipped::TooLarge);
    }
    Ok(Some((metadata.mode() & 0o777, bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    struct Home {
        dir: tempfile::TempDir,
    }
    impl Home {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("home/.ssh")).unwrap();
            fs::create_dir_all(dir.path().join("home/.config/assh")).unwrap();
            fs::create_dir_all(dir.path().join("outside")).unwrap();
            Self { dir }
        }
        fn home(&self) -> PathBuf {
            self.dir.path().join("home")
        }
        fn write(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.dir.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            path
        }
        fn collect_with(&self, include: &[PathBuf]) -> Collected {
            let home = self.home();
            collect(&Sources {
                home: &home,
                config: &home.join(".config/assh/config.toml"),
                ssh_config: &home.join(".ssh/config"),
                include,
            })
        }
        fn collect(&self) -> Collected {
            self.collect_with(&[])
        }
    }
    fn paths(collected: &Collected) -> Vec<&str> {
        let mut paths: Vec<_> = collected.entries.iter().map(|e| e.path.as_str()).collect();
        paths.sort();
        paths
    }
    fn content<'a>(collected: &'a Collected, path: &str) -> &'a [u8] {
        &collected
            .entries
            .iter()
            .find(|entry| entry.path == path)
            .unwrap_or_else(|| panic!("{path} was not collected"))
            .bytes
    }

    #[test]
    fn configuration_includes_and_keys_are_found_with_home_relative_names() {
        let home = Home::new();
        home.write("home/.config/assh/config.toml", "auto_install = true\n");
        home.write(
            "home/.ssh/config",
            "Include conf.d/*.conf\nHost prod\n  IdentityFile ~/.ssh/prod_key\n  identityfile=\"%d/.ssh/keys/with space\"\n",
        );
        home.write(
            "home/.ssh/conf.d/work.conf",
            "Host work\n  IdentityFile ~/.ssh/work_key\n",
        );
        home.write("home/.ssh/conf.d/ignored.txt", "Host ignored\n");
        home.write("home/.ssh/prod_key", "PROD PRIVATE");
        home.write("home/.ssh/prod_key.pub", "PROD PUBLIC");
        home.write("home/.ssh/prod_key-cert.pub", "PROD CERT");
        home.write("home/.ssh/work_key", "WORK PRIVATE");
        home.write("home/.ssh/keys/with space", "SPACED PRIVATE");
        home.write("home/.ssh/id_ed25519", "DEFAULT PRIVATE");
        home.write("home/.ssh/id_ed25519.pub", "DEFAULT PUBLIC");
        home.write("home/.ssh/unreferenced_key", "NOT ASKED FOR");
        let collected = home.collect();
        assert_eq!(
            paths(&collected),
            [
                "~/.config/assh/config.toml",
                "~/.ssh/conf.d/work.conf",
                "~/.ssh/config",
                "~/.ssh/id_ed25519",
                "~/.ssh/id_ed25519.pub",
                "~/.ssh/keys/with space",
                "~/.ssh/prod_key",
                "~/.ssh/prod_key-cert.pub",
                "~/.ssh/prod_key.pub",
                "~/.ssh/work_key",
            ]
        );
        assert_eq!(content(&collected, "~/.ssh/prod_key"), b"PROD PRIVATE");
        assert_eq!(
            content(&collected, "~/.ssh/keys/with space"),
            b"SPACED PRIVATE"
        );
        assert!(collected.skipped.is_empty(), "{:?}", collected.skipped);
        assert!(collected.entries.iter().all(|entry| entry.mode == 0o600));
    }

    #[test]
    fn nothing_to_collect_is_an_empty_snapshot_not_an_error() {
        let home = Home::new();
        let collected = home.collect();
        assert!(collected.entries.is_empty());
        assert!(collected.skipped.is_empty());
    }

    #[test]
    fn a_file_that_resolves_outside_home_needs_explicit_approval() {
        let home = Home::new();
        let secret = home.write("outside/shadow", "NOT YOURS");
        std::os::unix::fs::symlink(&secret, home.home().join(".ssh/linked_key")).unwrap();
        home.write(
            "home/.ssh/config",
            &format!(
                "IdentityFile ~/.ssh/linked_key\nIdentityFile {}\nInclude {}\n",
                secret.display(),
                home.dir.path().join("outside/extra.conf").display()
            ),
        );
        home.write("outside/extra.conf", "Host outside\n");
        let collected = home.collect();
        assert_eq!(paths(&collected), ["~/.ssh/config"]);
        let reasons: Vec<_> = collected.skipped.iter().map(|(_, why)| *why).collect();
        assert_eq!(
            reasons,
            [Skipped::OutsideHome; 3],
            "{:?}",
            collected.skipped
        );
        // Approved by name, the same file is collected under its real path.
        let approved = home.collect_with(std::slice::from_ref(&secret));
        assert_eq!(content(&approved, &secret.to_string_lossy()), b"NOT YOURS");
    }

    #[test]
    fn ssh_config_cannot_pull_other_secrets_of_the_home_directory_into_the_backup() {
        // Whatever writes ssh_config (an installer, a dotfiles repository,
        // a tool that adds its own Include) must not be able to choose
        // what else gets uploaded.
        let home = Home::new();
        home.write("home/.aws/credentials", "AWS SECRET");
        home.write("home/.gnupg/private.key", "GPG SECRET");
        home.write(
            "home/elsewhere/tool.conf",
            "IdentityFile ~/.gnupg/private.key\n",
        );
        home.write("home/elsewhere/key", "A KEY KEPT ELSEWHERE");
        home.write(
            "home/.ssh/config",
            "IdentityFile ~/.aws/credentials\nInclude ~/elsewhere/tool.conf\nIdentityFile ~/elsewhere/key\n",
        );
        let collected = home.collect();
        assert_eq!(paths(&collected), ["~/.ssh/config"]);
        let skipped: Vec<_> = collected
            .skipped
            .iter()
            .map(|(path, why)| (path.as_str(), *why))
            .collect();
        assert_eq!(
            skipped,
            [
                ("~/.aws/credentials", Skipped::OutsideSsh),
                ("~/elsewhere/key", Skipped::OutsideSsh),
                ("~/elsewhere/tool.conf", Skipped::OutsideSsh),
            ]
        );
        // The person can still say that a key kept elsewhere belongs.
        let approved = home.collect_with(&[PathBuf::from("~/elsewhere/key")]);
        assert_eq!(
            content(&approved, "~/elsewhere/key"),
            b"A KEY KEPT ELSEWHERE"
        );
        assert!(!paths(&approved).contains(&"~/.aws/credentials"));
        // An SSH directory that is itself a link still counts as itself.
        let linked = Home::new();
        fs::remove_dir(linked.home().join(".ssh")).unwrap();
        linked.write("home/dotfiles/ssh/config", "IdentityFile ~/.ssh/k\n");
        linked.write("home/dotfiles/ssh/k", "LINKED KEY");
        std::os::unix::fs::symlink(
            linked.home().join("dotfiles/ssh"),
            linked.home().join(".ssh"),
        )
        .unwrap();
        let collected = linked.collect();
        assert_eq!(content(&collected, "~/.ssh/k"), b"LINKED KEY");
    }

    #[test]
    fn a_name_a_restore_would_refuse_is_never_collected() {
        let home = Home::new();
        home.write("home/.ssh/real", "K");
        home.write("home/.ssh/config", "IdentityFile ~/.ssh/sub/../real\n");
        let collected = home.collect();
        assert_eq!(paths(&collected), ["~/.ssh/config"]);
        assert!(
            collected
                .skipped
                .iter()
                .all(|(_, why)| *why == Skipped::Unresolvable)
        );
        assert_eq!(collected.skipped.len(), 1);
    }

    #[test]
    fn a_link_that_stays_inside_home_is_followed() {
        // Dotfile managers keep the real files elsewhere under the home.
        let home = Home::new();
        let real = home.write("home/dotfiles/ssh_config", "Host linked\n");
        std::os::unix::fs::symlink(&real, home.home().join(".ssh/config")).unwrap();
        let collected = home.collect();
        assert_eq!(content(&collected, "~/.ssh/config"), b"Host linked\n");
    }

    #[test]
    fn fifos_directories_and_oversized_files_are_skipped_without_waiting() {
        let home = Home::new();
        let fifo = home.home().join(".ssh/fifo_key");
        crate::platform::make_fifo(&fifo);
        fs::create_dir(home.home().join(".ssh/dir_key")).unwrap();
        home.write("home/.ssh/huge_key", &"x".repeat(FILE_LIMIT as usize + 1));
        home.write("home/.ssh/exact_key", &"x".repeat(FILE_LIMIT as usize));
        home.write(
            "home/.ssh/config",
            "IdentityFile ~/.ssh/fifo_key\nIdentityFile ~/.ssh/dir_key\nIdentityFile ~/.ssh/huge_key\nIdentityFile ~/.ssh/exact_key\nIdentityFile ~/.ssh/missing_key\n",
        );
        let (done, result) = std::sync::mpsc::channel();
        let home_dir = home.home();
        std::thread::spawn(move || {
            let collected = collect(&Sources {
                home: &home_dir,
                config: &home_dir.join("none"),
                ssh_config: &home_dir.join(".ssh/config"),
                include: &[],
            });
            let _ = done.send(collected);
        });
        let collected = result
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("reading a FIFO blocked the collector");
        assert_eq!(paths(&collected), ["~/.ssh/config", "~/.ssh/exact_key"]);
        let skipped: Vec<_> = collected
            .skipped
            .iter()
            .map(|(path, why)| (path.as_str(), *why))
            .collect();
        assert_eq!(
            skipped,
            [
                ("~/.ssh/dir_key", Skipped::NotRegular),
                ("~/.ssh/fifo_key", Skipped::NotRegular),
                ("~/.ssh/huge_key", Skipped::TooLarge),
                ("~/.ssh/missing_key", Skipped::Unreadable),
            ]
        );
    }

    #[test]
    fn identities_only_openssh_can_resolve_are_reported_not_guessed() {
        let home = Home::new();
        home.write(
            "home/.ssh/config",
            "IdentityFile ~/.ssh/%h_key\nIdentityFile relative/key\nIdentityFile none\nIdentityFile %d/.ssh/ok_key\n",
        );
        home.write("home/.ssh/ok_key", "OK");
        let collected = home.collect();
        assert_eq!(paths(&collected), ["~/.ssh/config", "~/.ssh/ok_key"]);
        let skipped: Vec<_> = collected
            .skipped
            .iter()
            .map(|(path, why)| (path.as_str(), *why))
            .collect();
        assert_eq!(
            skipped,
            [
                ("relative/key", Skipped::Unresolvable),
                ("~/.ssh/%h_key", Skipped::Unresolvable),
            ]
        );
    }

    #[test]
    fn an_include_cannot_send_the_collector_across_the_home_directory() {
        let home = Home::new();
        home.write(
            "home/.ssh/config",
            "Include ~/**/*.conf\nInclude conf.d/*\n",
        );
        home.write("home/deep/tree/a.conf", "IdentityFile ~/.ssh/k\n");
        for index in 0..MAX_CONFIGS + 20 {
            home.write(&format!("home/.ssh/conf.d/{index:03}.conf"), "Host x\n");
        }
        let collected = home.collect();
        assert!(
            collected
                .skipped
                .contains(&("~/**/*.conf".into(), Skipped::Unresolvable))
        );
        assert!(!paths(&collected).iter().any(|path| path.contains("deep")));
        // The main file, then at most as many included ones as are followed.
        assert!(collected.entries.len() <= MAX_CONFIGS);
        assert!(collected.entries.len() > 1);
    }

    #[test]
    fn include_cycles_end_and_each_file_is_collected_once() {
        let home = Home::new();
        home.write(
            "home/.ssh/config",
            "Include ~/.ssh/a.conf\nInclude ~/.ssh/a.conf\n",
        );
        home.write(
            "home/.ssh/a.conf",
            "Include ~/.ssh/config\nInclude ~/.ssh/b.conf\n",
        );
        home.write(
            "home/.ssh/b.conf",
            "Include ~/.ssh/a.conf\nIdentityFile ~/.ssh/k\n",
        );
        home.write("home/.ssh/k", "K");
        let collected = home.collect();
        assert_eq!(
            paths(&collected),
            [
                "~/.ssh/a.conf",
                "~/.ssh/b.conf",
                "~/.ssh/config",
                "~/.ssh/k"
            ]
        );
    }

    #[test]
    fn the_snapshot_is_bounded_in_files_and_in_bytes() {
        let home = Home::new();
        let mut config = String::new();
        for index in 0..MAX_FILES + 10 {
            home.write(&format!("home/.ssh/key{index}"), "k");
            config.push_str(&format!("IdentityFile ~/.ssh/key{index}\n"));
        }
        home.write("home/.ssh/config", &config);
        let collected = home.collect();
        assert_eq!(collected.entries.len(), MAX_FILES);
        assert!(
            collected
                .skipped
                .iter()
                .all(|(_, why)| *why == Skipped::LimitReached)
        );
        assert_eq!(collected.skipped.len(), 11);

        let home = Home::new();
        let mut config = String::new();
        for index in 0..20 {
            home.write(
                &format!("home/.ssh/big{index}"),
                &"x".repeat(FILE_LIMIT as usize),
            );
            config.push_str(&format!("IdentityFile ~/.ssh/big{index}\n"));
        }
        home.write("home/.ssh/config", &config);
        let mut collected = home.collect();
        let total: u64 = collected.entries.iter().map(|e| e.bytes.len() as u64).sum();
        assert!(total <= TOTAL_LIMIT);
        assert!(collected.entries.len() < 20);
        // Data added afterwards obeys the same budget.
        collected.add_data("assh/sessions.json", vec![0; FILE_LIMIT as usize]);
        assert!(
            collected
                .skipped
                .contains(&("assh/sessions.json".into(), Skipped::LimitReached))
        );
    }

    #[test]
    fn stored_names_are_home_relative_only_for_plain_paths_under_home() {
        let home = Path::new("/home/someone");
        for (path, stored) in [
            ("/home/someone/.ssh/id_ed25519", "~/.ssh/id_ed25519"),
            ("/home/someone/a b/c", "~/a b/c"),
            ("/etc/ssh/ssh_config", "/etc/ssh/ssh_config"),
            ("/home/someone-else/x", "/home/someone-else/x"),
            ("/home/someone/../other/x", "/home/someone/../other/x"),
        ] {
            assert_eq!(stored_path(home, Path::new(path)), stored);
        }
    }
}
