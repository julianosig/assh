//! Sending one file with `file put --size`, following the agent's count of
//! what has arrived.
use crate::i18n;
use crate::remote::transfer::PROGRESS;
use anyhow::{Context, Result, bail};
use std::{
    path::Path,
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

/// An upload under way, as the screen shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub started: Instant,
}

/// Shared between the uploads of one paste and the screen that shows them.
#[derive(Debug, Default)]
pub struct Progress(Mutex<Option<Upload>>);
impl Progress {
    pub fn snapshot(&self) -> Option<Upload> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
    /// Starts over for the next file.
    pub(crate) fn start(&self, name: &str, total: u64) {
        *self.0.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(Upload {
            name: name.to_owned(),
            done: 0,
            total,
            started: Instant::now(),
        });
    }
    pub(crate) fn update(&self, change: impl FnOnce(&mut Upload)) {
        if let Some(upload) = self
            .0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_mut()
        {
            change(upload);
        }
    }
}

/// How long an upload may wait on the agent.
pub(crate) struct Limits {
    /// For its first count, before anything is sent.
    pub start: Duration,
    /// For a new count while bytes are still owed.
    pub stall: Duration,
}

#[derive(Debug)]
pub(crate) enum Outcome {
    /// The agent's reply: where the file is.
    Done(String),
    /// The agent refused the command line, as one of an older build that
    /// does not know `--size` would, with what it said; nothing was sent.
    Rejected(String),
    /// No count came in time; nothing was sent.
    NotStarted,
    /// ssh itself failed before any count, with what it said; nothing was
    /// sent.
    Unreachable(String),
}

/// Why sending the file stopped.
enum WriteFailure {
    /// The file grew after its size was announced.
    Changed,
    Io(std::io::Error),
}
impl From<std::io::Error> for WriteFailure {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// What a line of the agent's stderr may hold, and what the reply may.
const LINE_MAX: usize = 4096;
const DIAGNOSTICS_MAX: usize = 64 * 1024;
const REPLY_MAX: usize = 64 * 1024;
/// How long the pipes are drained once ssh has exited: a helper it left,
/// such as a `ProxyCommand`, may still hold them.
const DRAIN: Duration = Duration::from_secs(2);

/// Splits a stream into lines of at most [`LINE_MAX`] bytes; a longer one
/// is cut, and said to be.
#[derive(Default)]
struct Lines {
    line: Vec<u8>,
    cut: bool,
}
impl Lines {
    fn feed(&mut self, bytes: &[u8], mut each: impl FnMut(&[u8], bool)) {
        for &byte in bytes {
            if byte == b'\n' {
                each(&self.line, !self.cut);
                self.line.clear();
                self.cut = false;
            } else if self.line.len() < LINE_MAX {
                self.line.push(byte);
            } else {
                self.cut = true;
            }
        }
    }
    fn finish(&mut self, mut each: impl FnMut(&[u8], bool)) {
        if !self.line.is_empty() {
            each(&self.line, !self.cut);
        }
    }
}

/// The count on a whole line of the agent's stderr, if it is one.
fn count(line: &[u8]) -> Option<u64> {
    let digits = line.strip_prefix(PROGRESS.as_bytes())?.strip_prefix(b" ")?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// Reads the agent's stderr: counts that move forward within `total` go to
/// `counts`, and the rest, bounded, is kept to explain a failure.
async fn read_stderr(
    mut stderr: impl AsyncRead + Unpin,
    total: u64,
    counts: tokio::sync::watch::Sender<Option<u64>>,
) -> String {
    let mut lines = Lines::default();
    let mut diagnostics = String::new();
    let mut buffer = [0u8; 8192];
    let mut each = |line: &[u8], whole: bool| {
        if whole && let Some(done) = count(line) {
            let last = *counts.borrow();
            if done <= total && last.is_none_or(|last| done > last) {
                counts.send_replace(Some(done));
            }
            return;
        }
        let room = DIAGNOSTICS_MAX.saturating_sub(diagnostics.len());
        let text = String::from_utf8_lossy(line);
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end > 0 {
            diagnostics.push_str(&text[..end]);
            diagnostics.push('\n');
        }
    };
    while let Ok(read) = stderr.read(&mut buffer).await {
        if read == 0 {
            break;
        }
        lines.feed(&buffer[..read], &mut each);
    }
    lines.finish(&mut each);
    diagnostics
}

/// The agent's reply, refused when longer than any path it could print.
async fn read_reply(stdout: impl AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut reply = Vec::new();
    stdout
        .take(REPLY_MAX as u64 + 1)
        .read_to_end(&mut reply)
        .await?;
    if reply.len() > REPLY_MAX {
        bail!(i18n::t().msg.upload_response_invalid);
    }
    Ok(reply)
}

/// Runs `command`, an ssh running `file put --size <total>`, and sends it
/// `file` once the agent says it has started.
pub(crate) async fn send(
    mut command: std::process::Command,
    file: &Path,
    total: u64,
    progress: Option<&Progress>,
    limits: Limits,
) -> Result<Outcome> {
    use std::os::unix::process::CommandExt;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .spawn()?;
    let mut group = crate::remote::bootstrap::ProcessGroup(child.id());
    let t = i18n::t();
    let stdout = child.stdout.take().context(t.msg.ssh_no_stdout)?;
    let stderr = child.stderr.take().context(t.msg.ssh_no_stderr)?;
    let mut stdin = child.stdin.take().context(t.msg.ssh_no_stdin)?;
    let (counts_tx, mut counts) = tokio::sync::watch::channel(None);
    let reply = crate::terminal::async_io::Task(tokio::spawn(read_reply(stdout)));
    let diagnostics =
        crate::terminal::async_io::Task(tokio::spawn(read_stderr(stderr, total, counts_tx)));
    // Nothing is sent before the agent says it has started, so that an
    // upload given up here can be tried again without sending twice.
    match tokio::time::timeout(limits.start, counts.changed()).await {
        Err(_) => return Ok(Outcome::NotStarted),
        Ok(Ok(())) => {}
        // Its stderr ended without a count: it exited, or is about to.
        Ok(Err(_)) => {
            let status = tokio::time::timeout(limits.start, child.wait())
                .await
                .ok()
                .context(t.msg.upload_not_started)??;
            group.0 = None;
            let (reply, diagnostics) = drained(reply, diagnostics).await;
            if status.code() == Some(2) && reply.is_ok_and(|reply| reply.is_empty()) {
                return Ok(Outcome::Rejected(diagnostics.trim().to_owned()));
            }
            // 255 is ssh's own: the connection or its channel failed.
            if status.code() == Some(255) {
                return Ok(Outcome::Unreachable(diagnostics.trim().to_owned()));
            }
            bail!((t.msg.upload_failed)(diagnostics.trim()));
        }
    }
    // Exactly what was announced. The last byte goes only once the file is
    // known to end there: one that shrank or grew meanwhile never reaches
    // the announced size, so the agent refuses it instead of keeping it cut.
    let mut input = tokio::fs::File::open(file).await?;
    let writer = async move {
        let head = total.saturating_sub(1);
        tokio::io::copy(&mut (&mut input).take(head), &mut stdin).await?;
        let mut tail = [0u8; 2];
        let mut read = 0;
        while read < tail.len() {
            match input.read(&mut tail[read..]).await? {
                0 => break,
                more => read += more,
            }
        }
        if read as u64 != total - head {
            return Err(WriteFailure::Changed);
        }
        stdin.write_all(&tail[..read]).await?;
        stdin.shutdown().await?;
        Ok(())
    };
    tokio::pin!(writer);
    let (mut written, mut write_error, mut stderr_open) = (false, None, true);
    let mut done = counts.borrow_and_update().unwrap_or(0);
    if let Some(progress) = progress {
        progress.update(|upload| upload.done = done);
    }
    let mut deadline = tokio::time::Instant::now() + limits.stall;
    let status = loop {
        // Watched until every byte is both sent and counted: a count that
        // runs ahead of what was sent does not stop the watch.
        let owed = !written || write_error.is_some() || done < total;
        tokio::select! {
            result = &mut writer, if !written => {
                written = true;
                match result {
                    Ok(()) => {}
                    Err(WriteFailure::Changed) => bail!(t.msg.upload_changed),
                    // A closed pipe means the agent ended: its status says
                    // why.
                    Err(WriteFailure::Io(error)) => write_error = Some(error),
                }
            }
            changed = counts.changed(), if stderr_open => match changed {
                Ok(()) => {
                    done = counts.borrow_and_update().unwrap_or(done);
                    if let Some(progress) = progress {
                        progress.update(|upload| upload.done = done);
                    }
                    deadline = tokio::time::Instant::now() + limits.stall;
                }
                Err(_) => stderr_open = false,
            },
            status = child.wait() => break status?,
            () = tokio::time::sleep_until(deadline), if owed => {
                bail!((t.msg.upload_stalled)(limits.stall.as_secs()));
            }
        }
    };
    group.0 = None;
    // The exit may be seen before the end of the writing that led to it.
    if !written && let Ok(result) = tokio::time::timeout(DRAIN, &mut writer).await {
        written = true;
        match result {
            Ok(()) => {}
            Err(WriteFailure::Changed) => bail!(t.msg.upload_changed),
            Err(WriteFailure::Io(error)) => write_error = Some(error),
        }
    }
    let (reply, diagnostics) = drained(reply, diagnostics).await;
    // The last count may come in just as ssh exits: once stderr is read
    // to its end, it is there.
    if let (Some(progress), Some(done)) = (progress, *counts.borrow()) {
        progress.update(|upload| upload.done = done);
    }
    if !status.success() {
        bail!((t.msg.upload_failed)(diagnostics.trim()));
    }
    // Success means the whole file went and the agent counted all of it.
    if !written || write_error.is_some() || *counts.borrow() != Some(total) {
        bail!(t.msg.upload_incomplete);
    }
    Ok(Outcome::Done(reply_path(reply?)?))
}

/// The path in the agent's reply: one line, absolute. Only the line's end
/// is taken off, since a name may end in a space.
pub(crate) fn reply_path(reply: Vec<u8>) -> Result<String> {
    let reply = String::from_utf8(reply)?;
    let path = reply.strip_suffix('\n').unwrap_or(&reply);
    if !path.starts_with('/') || path.contains(['\n', '\r']) {
        bail!(i18n::t().msg.upload_response_invalid);
    }
    Ok(path.to_owned())
}

/// What the agent printed, once ssh has exited; [`DRAIN`] at most.
async fn drained(
    mut reply: crate::terminal::async_io::Task<Result<Vec<u8>>>,
    mut diagnostics: crate::terminal::async_io::Task<String>,
) -> (Result<Vec<u8>>, String) {
    let deadline = tokio::time::Instant::now() + DRAIN;
    let reply = match tokio::time::timeout_at(deadline, &mut reply.0).await {
        Ok(Ok(reply)) => reply,
        _ => Err(anyhow::anyhow!(i18n::t().msg.upload_response_invalid)),
    };
    let diagnostics = tokio::time::timeout_at(deadline, &mut diagnostics.0)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    (reply, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_well_formed_line_is_a_count() {
        assert_eq!(count(b"assh-progress 0"), Some(0));
        assert_eq!(count(b"assh-progress 1048576"), Some(1_048_576));
        for line in [
            &b"assh-progress"[..],
            b"assh-progress ",
            b"assh-progress -1",
            b"assh-progress 1 ",
            b"assh-progress +1",
            b" assh-progress 1",
            b"assh-progress 99999999999999999999999",
            b"Error: assh-progress 1",
        ] {
            assert_eq!(count(line), None, "{line:?}");
        }
        let mut lines = Lines::default();
        let mut seen = Vec::new();
        let long = format!(
            "assh-progress 1{}\nassh-progress 2\npartial",
            "0".repeat(5000)
        );
        lines.feed(long.as_bytes(), |line, whole| {
            seen.push((line.len(), whole, count(line)))
        });
        lines.finish(|line, whole| seen.push((line.len(), whole, None)));
        // The long line is cut and never read as a count.
        assert_eq!(seen[0].0, LINE_MAX);
        assert!(!seen[0].1);
        assert_eq!(seen[1], (15, true, Some(2)));
        assert_eq!(seen[2], (7, true, None));
    }

    #[tokio::test]
    async fn counts_only_move_forward_within_the_total_and_the_rest_is_bounded() {
        let mut input = b"assh-progress 0\nnoise\nassh-progress 5\nassh-progress 3\nassh-progress 11\nassh-progress 10\n".to_vec();
        input.extend(std::iter::repeat_n(b'x', 3 * DIAGNOSTICS_MAX));
        let (tx, rx) = tokio::sync::watch::channel(None);
        let diagnostics = read_stderr(&input[..], 10, tx).await;
        assert_eq!(*rx.borrow(), Some(10));
        assert!(diagnostics.starts_with("noise\n"));
        assert!(diagnostics.len() <= DIAGNOSTICS_MAX + 2);
    }

    #[test]
    fn a_name_ending_in_a_space_keeps_it() {
        assert_eq!(reply_path(b"/up/a b \n".to_vec()).unwrap(), "/up/a b ");
        assert_eq!(reply_path(b"/up/x".to_vec()).unwrap(), "/up/x");
        for bad in [&b"up/x\n"[..], b"/up/x\n\n", b"/up/x\r\n", b""] {
            assert!(reply_path(bad.to_vec()).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn a_failed_write_never_waits_forever_on_an_agent_that_claims_it_all() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), &vec![b'x'; 4 << 20]);
        // Counts everything at once, stops reading and stays.
        let command = fake(
            dir.path(),
            "echo 'assh-progress 0' >&2; echo 'assh-progress 4194304' >&2; exec 0<&-; sleep 30",
        );
        let started = Instant::now();
        assert!(send(command, &payload, 4 << 20, None, STALL).await.is_err());
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[tokio::test]
    async fn a_reply_longer_than_any_path_is_refused() {
        assert_eq!(read_reply(&b"/tmp/x\n"[..]).await.unwrap(), b"/tmp/x\n");
        let flood = vec![b'/'; REPLY_MAX + 1];
        assert!(read_reply(&flood[..]).await.is_err());
    }

    /// A stand-in for ssh: `script` runs with the file's bytes on stdin.
    fn fake(dir: &Path, script: &str) -> std::process::Command {
        let path = dir.join("ssh");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::process::Command::new(path)
    }

    fn file(dir: &Path, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join("payload");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Generous for an agent that starts, even on a busy machine; short
    /// where the test waits for a limit to pass.
    const PATIENT: Limits = Limits {
        start: Duration::from_secs(20),
        stall: Duration::from_secs(20),
    };
    const NO_START: Limits = Limits {
        start: Duration::from_millis(1500),
        stall: Duration::from_secs(20),
    };
    const STALL: Limits = Limits {
        start: Duration::from_secs(20),
        stall: Duration::from_millis(1500),
    };

    #[tokio::test]
    async fn the_file_is_sent_once_the_agent_starts_and_its_counts_are_shown() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"hello world");
        let received = dir.path().join("received");
        let command = fake(
            dir.path(),
            &format!(
                "echo 'assh-progress 0' >&2; cat > '{}'; echo 'assh-progress 11' >&2; echo /srv/up/payload",
                received.display()
            ),
        );
        let progress = Progress::default();
        progress.start("payload", 11);
        let outcome = send(command, &payload, 11, Some(&progress), PATIENT)
            .await
            .unwrap();
        assert!(matches!(outcome, Outcome::Done(path) if path == "/srv/up/payload"));
        assert_eq!(std::fs::read(&received).unwrap(), b"hello world");
        assert_eq!(progress.snapshot().unwrap().done, 11);
    }

    #[tokio::test]
    async fn nothing_is_sent_to_an_agent_that_never_starts() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"secret");
        let received = dir.path().join("received");
        let command = fake(dir.path(), &format!("cat > '{}'", received.display()));
        let outcome = send(command, &payload, 6, None, NO_START).await.unwrap();
        assert!(matches!(outcome, Outcome::NotStarted));
        // It was left waiting for a file that never came.
        assert!(std::fs::read(&received).map_or(true, |bytes| bytes.is_empty()));
    }

    #[tokio::test]
    async fn an_agent_that_does_not_know_the_size_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"abc");
        let command = fake(
            dir.path(),
            "echo \"error: unexpected argument '--size' found\" >&2; exit 2",
        );
        let outcome = send(command, &payload, 3, None, PATIENT).await.unwrap();
        assert!(matches!(outcome, Outcome::Rejected(said) if said.contains("--size")));
        // Any other failure is reported with what the agent said.
        let command = fake(dir.path(), "echo 'Error: disk full' >&2; exit 1");
        let error = send(command, &payload, 3, None, PATIENT).await.unwrap_err();
        assert!(error.to_string().contains("disk full"), "{error}");
    }

    #[tokio::test]
    async fn ssh_failing_before_a_count_is_told_apart_from_the_agent() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"abc");
        let command = fake(dir.path(), "echo 'mux: session open refused' >&2; exit 255");
        let outcome = send(command, &payload, 3, None, PATIENT).await.unwrap();
        assert!(matches!(outcome, Outcome::Unreachable(said) if said.contains("refused")));
    }

    #[tokio::test]
    async fn only_a_whole_file_counted_whole_is_a_success() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"hello world");
        // Claims success without reading the file or counting it.
        let command = fake(
            dir.path(),
            "echo 'assh-progress 0' >&2; echo /srv/up/payload",
        );
        let error = send(command, &payload, 11, None, PATIENT)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), i18n::t().msg.upload_incomplete);
    }

    #[tokio::test]
    async fn a_file_that_grew_after_its_size_was_announced_is_never_sent_whole() {
        let dir = tempfile::tempdir().unwrap();
        let payload = file(dir.path(), b"hello world, and more");
        let received = dir.path().join("received");
        let command = fake(
            dir.path(),
            &format!("echo 'assh-progress 0' >&2; cat > '{}'", received.display()),
        );
        let error = send(command, &payload, 11, None, PATIENT)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), i18n::t().msg.upload_changed);
        // The agent never got the announced size, so it refuses what came.
        let got = std::fs::read(&received).unwrap_or_default();
        assert!(got.len() < 11, "{got:?}");
    }

    #[tokio::test]
    async fn an_upload_that_stops_moving_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        // Big enough to fill the pipe, so the writer is still blocked when
        // a count that claims everything arrived comes.
        let payload = file(dir.path(), &vec![b'x'; 4 << 20]);
        let command = fake(
            dir.path(),
            "echo 'assh-progress 0' >&2; echo 'assh-progress 4194304' >&2; sleep 30",
        );
        let started = Instant::now();
        let error = send(command, &payload, 4 << 20, None, STALL)
            .await
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(15), "{error}");
        assert!(error.to_string().contains("1 s"), "{error}");
    }
}
