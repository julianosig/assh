//! The server's folders for the attached terminal's file browser. One SSH
//! connection runs `agent browse <session>`. The agent first says, in a
//! [`Greeting`], which user it lists as; when that takes a sudo password it
//! asks for one and reads one line. Then it answers one JSON line for each
//! JSON line it reads, until its input ends; a file asked for with `fetch`
//! follows its reply as raw bytes.
//!
//! The lines are protocol between this client and the agent of the same
//! version: an error travels as a code, and the client words it.
use crate::{
    config::Config,
    i18n,
    remote::ssh::{remote_command, ssh_command},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

/// The most entries one listing carries; a folder with more is cut there.
pub const ENTRY_LIMIT: usize = 10_000;
/// The longest path a request may name.
const PATH_LIMIT: usize = 4096;
/// The longest request line: a path, quoted, and its field name.
const REQUEST_LIMIT: u64 = 4 * PATH_LIMIT as u64;
/// The longest reply line: a full listing of long names.
const REPLY_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Request {
    /// Absolute, or starting with `~`. Empty asks for the start folder.
    path: String,
    /// Sends the file's bytes after the reply, instead of naming it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fetch: bool,
}

/// How the agent lists for the tab, which may run as another user than
/// the one SSH logged in as.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// The tab runs as the login user, who lists.
    Own,
    /// The tab's user lists.
    User,
    /// sudo asks for the login user's password: the agent reads one line,
    /// the password or nothing to go on as the login user.
    Password,
    /// The same, after a password sudo refused.
    Wrong,
    /// The login user cannot become the tab's user and lists instead.
    Denied,
    /// The login user lists, as the client chose.
    Login,
}

/// The agent's first line, and its answer to a password.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Greeting {
    pub access: Access,
    /// The tab's user.
    #[serde(default)]
    pub user: String,
    /// The user SSH logged in as.
    #[serde(default)]
    pub login: String,
}

/// The longest account name a greeting carries.
const NAME_LIMIT: usize = 256;
/// The longest password line the agent reads.
pub const PASSWORD_LIMIT: usize = 1024;

/// Writes `greeting` as one line.
pub fn greet(output: &mut impl Write, greeting: &Greeting) -> Result<()> {
    serde_json::to_writer(&mut *output, greeting)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Dir,
    File,
    /// Neither, or a link that leads nowhere.
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// Bytes, for a file.
    #[serde(default)]
    pub size: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Problem {
    Missing,
    Denied,
    /// Neither a file nor a folder.
    Unsupported,
    Failed,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    /// The folder the path leads to, its links resolved.
    Listing {
        dir: String,
        entries: Vec<Entry>,
        truncated: bool,
    },
    /// The path is a regular file, here with its links resolved.
    File {
        path: String,
    },
    Error {
        problem: Problem,
    },
    /// The file asked for with `fetch`: exactly `size` bytes follow.
    Data {
        size: u64,
    },
}

/// Answers requests from `input` until it ends. An empty one asks for the
/// first folder of `start` that can be listed, or else `home`; `start` is
/// looked up only then.
pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    home: &Path,
    start: impl Fn() -> Vec<PathBuf>,
) -> Result<()> {
    loop {
        let mut line = Vec::new();
        std::io::Read::take(&mut input, REQUEST_LIMIT + 1).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            bail!(i18n::t().msg.browse_request_invalid);
        }
        let reply = match serde_json::from_slice::<Request>(&line) {
            Ok(request) if request.fetch => {
                match expand(&request.path, home).ok_or(Problem::Failed) {
                    Ok(path) => send(&path, &mut output)?,
                    Err(problem) => write_reply(&mut output, &Reply::Error { problem })?,
                }
                continue;
            }
            Ok(request) if request.path.is_empty() => start()
                .iter()
                .filter_map(|dir| answer(dir).ok())
                .find(|reply| matches!(reply, Reply::Listing { .. }))
                .map_or_else(|| answer(home), Ok),
            Ok(request) => match expand(&request.path, home) {
                Some(path) => answer(&path),
                None => Err(Problem::Failed),
            },
            Err(_) => Err(Problem::Failed),
        };
        write_reply(
            &mut output,
            &reply.unwrap_or_else(|problem| Reply::Error { problem }),
        )?;
    }
}

fn write_reply(output: &mut impl Write, reply: &Reply) -> Result<()> {
    serde_json::to_writer(&mut *output, reply)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

/// The regular file at `path`: its size, then that many bytes. One that
/// turns out shorter while it is read ends the connection, as its bytes
/// can no longer be told from the next reply.
fn send(path: &Path, output: &mut impl Write) -> Result<()> {
    let opened = std::fs::File::open(path).map_err(|error| problem(&error));
    let file = opened.and_then(|file| {
        let metadata = file.metadata().map_err(|error| problem(&error))?;
        if metadata.is_file() {
            Ok((file, metadata.len()))
        } else {
            Err(Problem::Unsupported)
        }
    });
    let (file, size) = match file {
        Ok(file) => file,
        Err(problem) => return write_reply(output, &Reply::Error { problem }),
    };
    write_reply(output, &Reply::Data { size })?;
    let copied = std::io::copy(&mut std::io::Read::take(file, size), output)?;
    if copied != size {
        bail!(i18n::t().msg.download_failed);
    }
    output.flush()?;
    Ok(())
}

/// `path` with a leading `~` as `home`. A relative path names nothing.
fn expand(path: &str, home: &Path) -> Option<PathBuf> {
    if path.len() > PATH_LIMIT || path.contains('\0') {
        return None;
    }
    let path = match path.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) => home.join(rest.strip_prefix('/')?),
        None => PathBuf::from(path),
    };
    path.is_absolute().then_some(path)
}

fn problem(error: &std::io::Error) -> Problem {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => Problem::Missing,
        std::io::ErrorKind::PermissionDenied => Problem::Denied,
        _ => Problem::Failed,
    }
}

fn answer(path: &Path) -> Result<Reply, Problem> {
    let path = std::fs::canonicalize(path).map_err(|error| problem(&error))?;
    let metadata = std::fs::metadata(&path).map_err(|error| problem(&error))?;
    let text = path.to_str().ok_or(Problem::Unsupported)?.to_owned();
    if metadata.is_file() {
        return Ok(Reply::File { path: text });
    }
    if !metadata.is_dir() {
        return Err(Problem::Unsupported);
    }
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(&path).map_err(|error| problem(&error))? {
        let Ok(entry) = entry else { continue };
        if entries.len() == ENTRY_LIMIT {
            truncated = true;
            break;
        }
        // A name that is not UTF-8 cannot be asked for again: left out.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let (kind, size) = match std::fs::metadata(entry.path()) {
            Ok(metadata) if metadata.is_dir() => (Kind::Dir, 0),
            Ok(metadata) if metadata.is_file() => (Kind::File, metadata.len()),
            _ => (Kind::Other, 0),
        };
        entries.push(Entry { name, kind, size });
    }
    entries.sort_by_cached_key(|entry| {
        (
            entry.kind != Kind::Dir,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
    Ok(Reply::Listing {
        dir: text,
        entries,
        truncated,
    })
}

/// How long the agent has to say how it lists, or to answer a password:
/// sudo may take a few seconds, more after a wrong one.
const GREETING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// One `agent browse` on the server, open while the browser is and then
/// for the download chosen in it, which it sends as the same user.
pub struct Connection {
    _child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    output: tokio::io::BufReader<tokio::process::ChildStdout>,
}
impl Connection {
    /// Makes sure the server's agent is this version's, then starts its
    /// browser for the folders of `session`, and gives what it first says.
    pub async fn open(config: &Config, host: &str, session: &str) -> Result<(Self, Greeting)> {
        crate::remote::bootstrap::ensure(config, host).await?;
        let mut command = ssh_command(
            config,
            host,
            &remote_command(config, &["agent", "browse", session]),
        )?;
        // Nothing it starts, a ProxyCommand included, may read the
        // keyboard or write over the attached terminal.
        crate::platform::detach_session(&mut command);
        let mut child = tokio::process::Command::from(command)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context(i18n::t().msg.ssh_input_closed)?;
        let output = child.stdout.take().context(i18n::t().msg.ssh_no_stdout)?;
        let mut connection = Self {
            _child: child,
            input,
            output: tokio::io::BufReader::new(output),
        };
        let greeting = connection.greeting().await?;
        Ok((connection, greeting))
    }

    async fn line(&mut self, limit: u64) -> Result<Vec<u8>> {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt};
        let mut line = Vec::new();
        (&mut self.output)
            .take(limit + 1)
            .read_until(b'\n', &mut line)
            .await?;
        if line.last() != Some(&b'\n') {
            bail!(i18n::t().msg.browse_reply_invalid);
        }
        Ok(line)
    }

    async fn greeting(&mut self) -> Result<Greeting> {
        let line = tokio::time::timeout(GREETING_TIMEOUT, self.line(4 * NAME_LIMIT as u64))
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t().msg.browse_reply_invalid))??;
        let greeting: Greeting =
            serde_json::from_slice(&line).context(i18n::t().msg.browse_reply_invalid)?;
        if !valid_greeting(&greeting) {
            bail!(i18n::t().msg.browse_reply_invalid);
        }
        Ok(greeting)
    }

    /// Answers the agent's `password` or `wrong` greeting: with the login
    /// user's sudo password, or with none to list as the login user.
    pub async fn answer(
        &mut self,
        password: Option<&zeroize::Zeroizing<String>>,
    ) -> Result<Greeting> {
        use tokio::io::AsyncWriteExt;
        let password = password.map_or(&b""[..], |password| password.as_bytes());
        if password.len() > PASSWORD_LIMIT || password.contains(&b'\n') {
            bail!(i18n::t().msg.browse_request_invalid);
        }
        let mut line = zeroize::Zeroizing::new(Vec::with_capacity(password.len() + 1));
        line.extend_from_slice(password);
        line.push(b'\n');
        self.input.write_all(&line).await?;
        self.input.flush().await?;
        self.greeting().await
    }

    async fn request(&mut self, path: &str, fetch: bool) -> Result<Reply> {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_vec(&Request {
            path: path.to_owned(),
            fetch,
        })?;
        line.push(b'\n');
        self.input.write_all(&line).await?;
        self.input.flush().await?;
        let reply = self.line(REPLY_LIMIT).await?;
        let reply: Reply =
            serde_json::from_slice(&reply).context(i18n::t().msg.browse_reply_invalid)?;
        // Bytes follow a download asked for, and only that.
        let expected = match reply {
            Reply::Error { .. } => true,
            Reply::Data { .. } => fetch,
            _ => !fetch,
        };
        if !expected || !valid(&reply) {
            bail!(i18n::t().msg.browse_reply_invalid);
        }
        Ok(reply)
    }

    /// What `path` is; an empty path asks for the start folder.
    pub async fn ask(&mut self, path: &str) -> Result<Reply> {
        self.request(path, false).await
    }

    /// Copies the file at `path` into `file`.
    pub async fn fetch(
        &mut self,
        path: &str,
        file: &mut (impl tokio::io::AsyncWrite + Unpin),
    ) -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let size = match self.request(path, true).await? {
            Reply::Data { size } => size,
            _ => bail!(i18n::t().msg.download_failed),
        };
        let copied = tokio::io::copy(&mut (&mut self.output).take(size), file).await?;
        if copied != size {
            bail!(i18n::t().msg.download_failed);
        }
        file.flush().await?;
        Ok(())
    }
}

/// Whether a reply is one the agent can give: absolute paths, and entry
/// names that are one plain component each.
fn valid(reply: &Reply) -> bool {
    let absolute = |path: &str| path.starts_with('/') && !path.contains('\0');
    match reply {
        Reply::Listing { dir, entries, .. } => {
            absolute(dir)
                && entries.len() <= ENTRY_LIMIT
                && entries.iter().all(|entry| {
                    !entry.name.is_empty()
                        && entry.name != "."
                        && entry.name != ".."
                        && !entry.name.contains(['/', '\0'])
                })
        }
        Reply::File { path } => absolute(path),
        Reply::Error { .. } | Reply::Data { .. } => true,
    }
}

/// A greeting the agent can give: names no longer than any account's.
fn valid_greeting(greeting: &Greeting) -> bool {
    greeting.user.len() <= NAME_LIMIT && greeting.login.len() <= NAME_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(home: &Path, start: &[PathBuf], requests: &[&str]) -> Vec<Reply> {
        let mut input = Vec::new();
        for path in requests {
            input.extend(
                serde_json::to_vec(&Request {
                    path: (*path).into(),
                    fetch: false,
                })
                .unwrap(),
            );
            input.push(b'\n');
        }
        let mut output = Vec::new();
        serve(&input[..], &mut output, home, || start.to_vec()).unwrap();
        output
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect()
    }

    fn names(reply: &Reply) -> Vec<(&str, Kind)> {
        let Reply::Listing { entries, .. } = reply else {
            panic!("not a listing: {reply:?}");
        };
        entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind))
            .collect()
    }

    #[test]
    fn a_folder_lists_folders_first_then_names_in_any_case() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        fs::write(root.join("b.txt"), "12345").unwrap();
        fs::write(root.join("A.txt"), "").unwrap();
        fs::create_dir(root.join("zeta")).unwrap();
        std::os::unix::fs::symlink(root.join("zeta"), root.join("link")).unwrap();
        std::os::unix::fs::symlink(root.join("gone"), root.join("broken")).unwrap();
        let replies = run(&root, &[], &[root.to_str().unwrap()]);
        assert_eq!(
            names(&replies[0]),
            [
                ("link", Kind::Dir),
                ("zeta", Kind::Dir),
                ("A.txt", Kind::File),
                ("b.txt", Kind::File),
                ("broken", Kind::Other),
            ]
        );
        let Reply::Listing { dir, entries, .. } = &replies[0] else {
            unreachable!()
        };
        assert_eq!(dir, root.to_str().unwrap());
        assert_eq!(entries[3].size, 5);
    }

    #[test]
    fn a_file_is_named_with_its_links_resolved_and_a_folder_goes_up() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub/real.log"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("sub/real.log"), root.join("latest.log")).unwrap();
        let replies = run(
            &root,
            &[],
            &[
                root.join("latest.log").to_str().unwrap(),
                root.join("sub/..").to_str().unwrap(),
            ],
        );
        assert_eq!(
            replies[0],
            Reply::File {
                path: root.join("sub/real.log").to_str().unwrap().into()
            }
        );
        let Reply::Listing { dir, .. } = &replies[1] else {
            panic!("{:?}", replies[1]);
        };
        assert_eq!(dir, root.to_str().unwrap());
    }

    #[test]
    fn the_start_folder_is_the_first_that_lists_or_else_home() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        fs::create_dir(home.join("work")).unwrap();
        fs::create_dir(home.join("inner")).unwrap();
        fs::write(home.join("file"), "").unwrap();
        let (inner, work) = (home.join("inner"), home.join("work"));
        let first = run(&home, &[inner.clone(), work.clone()], &[""]);
        let shell = run(
            &home,
            &[home.join("removed"), home.join("file"), work],
            &[""],
        );
        let gone = run(&home, &[home.join("removed")], &[""]);
        let none = run(&home, &[], &["", "~", "~/work"]);
        let dir = |reply: &Reply| match reply {
            Reply::Listing { dir, .. } => dir.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(dir(&first[0]), inner.to_str().unwrap());
        assert_eq!(dir(&shell[0]), home.join("work").to_str().unwrap());
        assert_eq!(dir(&gone[0]), home.to_str().unwrap());
        assert_eq!(dir(&none[0]), home.to_str().unwrap());
        assert_eq!(dir(&none[1]), home.to_str().unwrap());
        assert_eq!(dir(&none[2]), home.join("work").to_str().unwrap());
    }

    #[test]
    fn a_fetched_file_follows_its_size_and_the_next_reply_follows_it() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        fs::write(root.join("data.bin"), b"a\nb\0c").unwrap();
        let mut input = Vec::new();
        for (path, fetch) in [
            ("~/data.bin", true),
            ("~/missing", true),
            ("~", false),
            ("~", true),
        ] {
            input.extend(
                serde_json::to_vec(&Request {
                    path: path.into(),
                    fetch,
                })
                .unwrap(),
            );
            input.push(b'\n');
        }
        let mut output = Vec::new();
        serve(&input[..], &mut output, &root, Vec::new).unwrap();
        let mut rest = &output[..];
        let mut next = || {
            let end = rest.iter().position(|&byte| byte == b'\n').unwrap();
            let reply: Reply = serde_json::from_slice(&rest[..end]).unwrap();
            rest = &rest[end + 1..];
            reply
        };
        assert_eq!(next(), Reply::Data { size: 5 });
        // The bytes, newline and all, are not read as a reply.
        let (bytes, after) = output.split_at(output.len() - rest.len() + 5);
        assert_eq!(&bytes[bytes.len() - 5..], b"a\nb\0c");
        rest = after;
        let mut next = || {
            let end = rest.iter().position(|&byte| byte == b'\n').unwrap();
            let reply: Reply = serde_json::from_slice(&rest[..end]).unwrap();
            rest = &rest[end + 1..];
            reply
        };
        assert_eq!(
            next(),
            Reply::Error {
                problem: Problem::Missing
            }
        );
        assert!(matches!(next(), Reply::Listing { .. }));
        assert_eq!(
            next(),
            Reply::Error {
                problem: Problem::Unsupported
            }
        );
    }

    #[test]
    fn problems_travel_as_codes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        fs::write(root.join("file"), "").unwrap();
        let replies = run(
            &root,
            &[],
            &[
                root.join("missing").to_str().unwrap(),
                root.join("file/below").to_str().unwrap(),
                "relative/path",
                "~user/elsewhere",
                "/dev/null",
            ],
        );
        let problems: Vec<_> = replies
            .iter()
            .map(|reply| match reply {
                Reply::Error { problem } => *problem,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            problems,
            [
                Problem::Missing,
                Problem::Missing,
                Problem::Failed,
                Problem::Failed,
                Problem::Unsupported
            ]
        );
    }

    #[test]
    fn an_unreadable_folder_is_denied() {
        use std::os::unix::fs::PermissionsExt;
        if crate::platform::effective_uid() == 0 {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let locked = root.join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let shell = root.join("shell");
        fs::create_dir(&shell).unwrap();
        let replies = run(
            &root,
            &[locked.clone(), shell.clone()],
            &[locked.to_str().unwrap(), ""],
        );
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            replies[0],
            Reply::Error {
                problem: Problem::Denied
            }
        );
        // Nor does it keep the start from the next folder.
        assert!(matches!(
            &replies[1],
            Reply::Listing { dir, .. } if dir == shell.to_str().unwrap()
        ));
    }

    #[test]
    fn a_huge_folder_is_cut_and_says_so() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        for index in 0..=ENTRY_LIMIT {
            fs::write(root.join(index.to_string()), "").unwrap();
        }
        let replies = run(&root, &[], &[root.to_str().unwrap()]);
        let Reply::Listing {
            entries, truncated, ..
        } = &replies[0]
        else {
            panic!();
        };
        assert_eq!(entries.len(), ENTRY_LIMIT);
        assert!(truncated);
    }

    #[test]
    fn names_that_are_not_utf8_are_left_out() {
        use std::os::unix::ffi::OsStrExt;
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        // Some filesystems (APFS) refuse such a name; then there is
        // nothing to leave out.
        let _ = fs::write(root.join(std::ffi::OsStr::from_bytes(b"bad\xff")), "");
        fs::write(root.join("good"), "").unwrap();
        let replies = run(&root, &[], &[root.to_str().unwrap()]);
        assert_eq!(names(&replies[0]), [("good", Kind::File)]);
    }

    #[test]
    fn a_request_line_too_long_ends_the_conversation() {
        let mut input = vec![b'x'; REQUEST_LIMIT as usize + 10];
        input.push(b'\n');
        let mut output = Vec::new();
        assert!(serve(&input[..], &mut output, Path::new("/"), Vec::new).is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_reply_with_a_name_that_climbs_or_nests_is_refused() {
        let listing = |name: &str| Reply::Listing {
            dir: "/srv".into(),
            entries: vec![Entry {
                name: name.into(),
                kind: Kind::File,
                size: 0,
            }],
            truncated: false,
        };
        assert!(valid(&listing("ok.txt")));
        for name in ["", ".", "..", "a/b", "../etc", "nul\0"] {
            assert!(!valid(&listing(name)), "{name:?}");
        }
        assert!(!valid(&Reply::File {
            path: "relative".into()
        }));
        assert!(valid(&Reply::File {
            path: "/srv/a".into()
        }));
    }
}
