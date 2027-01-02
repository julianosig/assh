use crate::i18n;
use crate::terminal::async_io::{Task, TerminalFd, changed};
use crate::terminal::parser::new_parser;
use crate::terminal::status::SessionStatus;
use crate::{
    config::Config,
    remote::ssh::{Backoff, common_args},
    state::SavedSession,
};
use anyhow::Result;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    process::{Child, Command},
    sync::{mpsc, oneshot},
};

pub(crate) struct Process {
    master: Arc<TerminalFd>,
    pub(crate) child: Child,
    input: mpsc::UnboundedSender<Vec<u8>>,
    pub(crate) output: mpsc::Receiver<Vec<u8>>,
    _reader: Task<()>,
    _writer: Task<()>,
}
/// How long the last output of an ssh that exited is waited for: what it
/// printed may still be on its way from the terminal, and a process it
/// left behind may keep the terminal open.
const FINAL_OUTPUT_WAIT: Duration = Duration::from_millis(300);
/// The most pieces of it kept: enough for any error, bounded for one that
/// left something printing.
const FINAL_OUTPUT_PIECES: usize = 256;
impl Process {
    /// What the process printed after it exited, up to its terminal's end
    /// or [`FINAL_OUTPUT_WAIT`], whichever comes first.
    pub(crate) async fn final_output(&mut self) -> Vec<Vec<u8>> {
        drain(&mut self.output, FINAL_OUTPUT_WAIT).await
    }
}
/// The pieces `output` still brings until it closes or `wait` passes.
async fn drain(output: &mut mpsc::Receiver<Vec<u8>>, wait: Duration) -> Vec<Vec<u8>> {
    let deadline = tokio::time::Instant::now() + wait;
    let mut pieces = Vec::new();
    while pieces.len() < FINAL_OUTPUT_PIECES
        && let Ok(Some(bytes)) = tokio::time::timeout_at(deadline, output.recv()).await
    {
        pieces.push(bytes);
    }
    pieces
}
impl Drop for Process {
    fn drop(&mut self) {
        if let Some(pid) = self.child.id() {
            // spawn_pty creates a private session; include SSH ProxyCommand children.
            crate::platform::kill_process_group(pid);
        }
        let _ = self.child.start_kill();
    }
}

pub struct Session {
    pub saved: SavedSession,
    pub parser: vt100::Parser,
    /// What its screen keeps to itself of the output: see
    /// [`crate::terminal::stream::Stream`].
    pub stream: crate::terminal::stream::Stream,
    pub status: SessionStatus,
    pub(crate) process: Option<Process>,
    retry_at: Instant,
    started: Instant,
    backoff: Backoff,
    pub stopped: bool,
    pub ended: bool,
    pub failed: bool,
    pub check_remote: bool,
    preparation: Option<Preparation>,
    rows: u16,
    cols: u16,
    pub deferred_input: Option<Vec<u8>>,
    /// The attached terminal has received output over the current transport:
    /// the tab has shown it works, which a transport just spawned has not.
    pub attached: bool,
    /// The last attachment ended cleanly: a shell the agent no longer
    /// lists, after `agent kill` say, ended too, and is not started anew.
    confirming_end: bool,
    /// The login user's sudo password, once the file browser was given it
    /// to list as the user the tab runs as; forgotten when the tab connects
    /// again, as the host may now be another server, and on the lock.
    pub sudo: Option<crate::terminal::browse::Secret>,
    /// The server turned out newer than this client: the tab stopped, and
    /// the dashboard has yet to say why.
    pub outdated: Option<crate::remote::bootstrap::Outdated>,
}
struct Preparation {
    result: oneshot::Receiver<Result<bool>>,
    _task: Task<()>,
}

/// Whether the shell `name` ended, by what its server answered. After a
/// clean exit (`confirming`) the answer must be positive either way: an
/// agent that is not running cannot confirm anything, and a shell it no
/// longer lists was removed, so it is not started anew.
fn ended(shells: crate::remote::bootstrap::Shells, name: &str, confirming: bool) -> Result<bool> {
    use crate::remote::bootstrap::Shells;
    match shells {
        Shells::Listed(inventory) => Ok(inventory.get(name).copied().unwrap_or(confirming)),
        Shells::AgentStopped if confirming => {
            anyhow::bail!((i18n::t().msg.sessions_query_failed)(
                crate::agent::UNAVAILABLE
            ))
        }
        Shells::AgentStopped | Shells::Unchecked => Ok(false),
    }
}

pub fn args(config: &Config, saved: &SavedSession) -> Result<Vec<String>> {
    saved.validate()?;
    let mut args = common_args(config);
    args.extend(
        [
            "-tt",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "RemoteCommand=none",
            "-o",
            "SessionType=default",
            &saved.host,
        ]
        .map(str::to_owned),
    );
    args.push(crate::remote::ssh::remote_command(
        config,
        &["agent", "attach", &saved.name],
    ));
    Ok(args)
}

impl Session {
    pub fn new(saved: SavedSession) -> Self {
        Self {
            saved,
            parser: new_parser(24, 80),
            stream: crate::terminal::stream::Stream::default(),
            status: SessionStatus::Waiting,
            process: None,
            retry_at: Instant::now(),
            started: Instant::now(),
            backoff: Backoff::default(),
            stopped: false,
            ended: false,
            failed: false,
            check_remote: false,
            preparation: None,
            rows: 24,
            cols: 80,
            deferred_input: None,
            attached: false,
            confirming_end: false,
            sudo: None,
            outdated: None,
        }
    }
    /// Poll preparation without waiting for a network connection on the UI thread.
    pub fn prepare(&mut self, config: &Config) -> Result<bool> {
        if self.ended {
            return Ok(false);
        }
        if self.process.is_some() {
            return Ok(true);
        }
        if !config.auto_install && !self.check_remote {
            return Ok(true);
        }
        if self.preparation.is_none() {
            let (tx, result) = oneshot::channel();
            let config = config.clone();
            let saved = self.saved.clone();
            let inspect = self.check_remote;
            let confirming = self.confirming_end;
            let task = tokio::spawn(async move {
                let result = crate::remote::bootstrap::prepare(&config, &saved.host, inspect)
                    .await
                    .and_then(|shells| ended(shells, &saved.name, confirming));
                let _ = tx.send(result);
                changed();
            });
            self.preparation = Some(Preparation {
                result,
                _task: Task(task),
            });
            self.status = SessionStatus::Checking;
        }
        match self.preparation.as_mut().unwrap().result.try_recv() {
            Ok(result) => {
                self.preparation = None;
                // Settled only by an answer: a failed check keeps asking.
                self.ended = result?;
                self.confirming_end = false;
                self.check_remote = false;
                if self.ended {
                    self.stopped = true;
                    self.status = SessionStatus::EndedOnServer;
                }
                Ok(!self.ended)
            }
            Err(oneshot::error::TryRecvError::Empty) => Ok(false),
            Err(oneshot::error::TryRecvError::Closed) => {
                self.preparation = None;
                anyhow::bail!(i18n::t().msg.remote_check_interrupted);
            }
        }
    }
    pub(crate) async fn spawn(&mut self, config: &Config) -> Result<()> {
        let mut command = Command::new("ssh");
        command
            .args(args(config, &self.saved)?)
            .env("TERM", "xterm-256color");
        let (master, child) = crate::terminal::async_io::spawn_pty(command, self.rows, self.cols)?;
        let (tx, output) = mpsc::channel(128);
        let reader = master.clone();
        let task = tokio::spawn(async move {
            let mut bytes = vec![0; 32768];
            while let Ok(n) = reader.read(&mut bytes).await {
                if n == 0 {
                    break;
                }
                if tx.send(bytes[..n].to_vec()).await.is_err() {
                    break;
                }
                changed();
            }
            changed();
        });
        let (input, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let writer = master.clone();
        let write_task = tokio::spawn(async move {
            while let Some(mut bytes) = rx.recv().await {
                while bytes.len() < 65536 {
                    let Ok(next) = rx.try_recv() else { break };
                    bytes.extend(next);
                }
                if writer.write_all(&bytes).await.is_err() {
                    break;
                }
            }
        });
        self.parser = new_parser(self.rows, self.cols);
        self.sudo = None;
        self.process = Some(Process {
            master,
            child,
            input,
            output,
            _reader: Task(task),
            _writer: Task(write_task),
        });
        self.started = Instant::now();
        self.status = SessionStatus::Running;
        // A new transport has shown nothing yet.
        self.attached = false;
        Ok(())
    }
    pub async fn tick(&mut self, config: &Config) {
        if let Some(process) = &mut self.process {
            for _ in 0..64 {
                let Ok(output) = process.output.try_recv() else {
                    break;
                };
                self.stream.feed(&output);
                self.parser.process(self.stream.shown(&output));
                self.attached = true;
            }
            match process.child.try_wait() {
                Ok(None) => {
                    if self.started.elapsed() > Duration::from_secs(60) {
                        self.backoff.reset();
                    }
                    return;
                }
                Ok(Some(status)) => {
                    // Drain final diagnostics before removing the PTY.
                    for output in process.final_output().await {
                        self.stream.feed(&output);
                        self.parser.process(self.stream.shown(&output));
                    }
                    self.status = SessionStatus::Exited(status.to_string());
                    // 255 is OpenSSH's transport error: reconnect. Anything
                    // else is decided by the server's inventory, asked
                    // afresh: a clean exit is also what a client the daemon
                    // dropped sees while its shell lives on, and a tab is
                    // removed only when the server says its shell ended.
                    match status.code().unwrap_or(1) {
                        // The server is asked its version again: another
                        // computer may have updated it meanwhile.
                        255 => crate::remote::bootstrap::invalidate(config, &self.saved.host),
                        0 => self.confirm_end(config),
                        _ => {
                            crate::remote::bootstrap::invalidate(config, &self.saved.host);
                            self.check_remote = true;
                            self.stopped = true;
                            self.failed = true;
                        }
                    }
                }
                Err(error) => {
                    self.status = SessionStatus::Io(error.to_string());
                    self.stopped = true;
                    self.failed = true;
                }
            }
            self.process = None;
            self.attached = false;
            self.retry_at = Instant::now() + self.backoff.next(config.reconnect_max_seconds);
        }
        if self.stopped {
            // A tab that failed stays and is tried again once its backoff
            // has passed; one paused by the person is not.
            if !self.failed || Instant::now() < self.retry_at {
                return;
            }
            crate::remote::bootstrap::refresh_inventory(config, &self.saved.host);
            self.failed = false;
            self.stopped = false;
            self.check_remote = true;
        }
        if Instant::now() < self.retry_at {
            self.status = SessionStatus::RetryIn(
                self.retry_at
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    + 1,
            );
        } else {
            let result = match self.prepare(config) {
                Ok(true) => self.spawn(config).await,
                Ok(false) => Ok(()),
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                self.failed_with(config, error);
            }
        }
    }
    /// Marks the tab failed with `error`, as [`Session::fail`] does, except
    /// on a server newer than this client: it stops there, not tried again
    /// until the person opens it, and keeps why for the dashboard to say.
    pub fn failed_with(&mut self, config: &Config, error: anyhow::Error) {
        let status = SessionStatus::CheckFailed(error.to_string());
        match crate::remote::bootstrap::outdated(&error) {
            Some(found) => {
                crate::remote::bootstrap::invalidate(config, &self.saved.host);
                self.outdated = Some(found.clone());
                self.pause();
                self.check_remote = true;
                self.status = status;
            }
            None => self.fail(config, status),
        }
    }
    /// Marks the tab failed with `status`. It stays saved, shows why, and
    /// is tried again after a backoff that grows up to the configured
    /// maximum, checking the server's inventory first.
    pub fn fail(&mut self, config: &Config, status: SessionStatus) {
        // The next try probes the server again, so a missing agent is
        // installed again.
        crate::remote::bootstrap::invalidate(config, &self.saved.host);
        self.pause();
        self.failed = true;
        self.check_remote = true;
        self.retry_at = Instant::now() + self.backoff.next(config.reconnect_max_seconds);
        self.status = status;
    }
    /// The transport ended cleanly: the server's inventory, asked afresh,
    /// says whether the shell ended or the tab attaches again.
    pub fn confirm_end(&mut self, config: &Config) {
        crate::remote::bootstrap::refresh_inventory(config, &self.saved.host);
        self.preparation = None;
        self.process = None;
        self.attached = false;
        self.stopped = false;
        self.failed = false;
        self.check_remote = true;
        self.retry_at = Instant::now();
        self.confirming_end = true;
    }
    /// Whether a clean exit of this tab still waits for the server to say
    /// whether its shell ended.
    pub fn confirming_end(&self) -> bool {
        self.confirming_end
    }
    /// Takes up a confirmation a previous run left unfinished: until the
    /// server answers, a shell it no longer lists is not started anew.
    pub fn resume_confirming_end(&mut self) {
        self.confirming_end = true;
        self.check_remote = true;
    }
    /// Stops the tab until the person opens it again; a pause is not a
    /// failure, so it is not retried on its own.
    pub fn pause(&mut self) {
        self.preparation = None;
        self.process = None;
        self.attached = false;
        self.stopped = true;
        self.failed = false;
        self.status = SessionStatus::Saved;
    }
    pub fn reconnect(&mut self) {
        self.preparation = None;
        self.process = None;
        self.attached = false;
        self.stopped = false;
        self.ended = false;
        self.failed = false;
        self.retry_at = Instant::now();
        self.backoff.reset();
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if let Some(deferred) = &mut self.deferred_input {
            deferred.extend_from_slice(bytes);
            return Ok(());
        }
        if let Some(process) = &mut self.process {
            process
                .input
                .send(bytes.to_vec())
                .map_err(|_| anyhow::anyhow!(i18n::t().msg.ssh_input_closed))?;
        }
        Ok(())
    }
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(1), cols.max(1));
        if (rows, cols) == (self.rows, self.cols) {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        self.parser
            .screen_mut()
            .set_size(rows.try_into().unwrap(), cols.try_into().unwrap());
        if let Some(process) = &mut self.process {
            let _ = process.master.resize(rows, cols);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What ssh prints a moment after it exited (from a process it left
    /// with the terminal open) is still taken, and a terminal that never
    /// closes holds nothing up past the wait.
    #[tokio::test]
    async fn the_last_output_is_waited_for_but_not_forever() {
        let (tx, mut rx) = mpsc::channel(4);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tx.send(b"late".to_vec()).await.unwrap();
        });
        assert_eq!(
            drain(&mut rx, Duration::from_secs(5)).await,
            [b"late".to_vec()]
        );
        let (tx, mut rx) = mpsc::channel(4);
        tx.send(b"early".to_vec()).await.unwrap();
        let started = Instant::now();
        assert_eq!(
            drain(&mut rx, Duration::from_millis(200)).await,
            [b"early".to_vec()]
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(tx);
    }
    fn saved() -> SavedSession {
        SavedSession {
            host: "prod".into(),
            name: "assh-42".into(),
            title: Some("work".into()),
        }
    }
    #[test]
    fn a_failure_keeps_the_tab_waiting_to_be_tried_again() {
        let config = Config::default();
        let mut session = Session::new(saved());
        let before = Instant::now();
        session.fail(&config, SessionStatus::CheckFailed("down".into()));
        assert!(session.failed && session.stopped && session.check_remote);
        assert!(!session.ended);
        // Retried after a backoff, not at once.
        assert!(session.retry_at > before);
        let first = session.retry_at - before;
        session.fail(&config, SessionStatus::CheckFailed("down".into()));
        assert!(session.retry_at - Instant::now() >= first);
        // A pause by the person is not a failure and is not retried.
        session.pause();
        assert!(!session.failed && session.stopped);
    }
    #[tokio::test]
    async fn a_newer_server_stops_the_tab_instead_of_retrying_it() {
        let config = Config::default();
        let mut session = Session::new(saved());
        let found = crate::remote::bootstrap::Outdated {
            host: "prod".into(),
            theirs: "9.0.0".into(),
        };
        session.failed_with(&config, anyhow::Error::from(found.clone()).context("check"));
        assert_eq!(session.outdated.as_ref(), Some(&found));
        assert!(session.stopped && !session.failed && session.check_remote);
        assert!(matches!(session.status, SessionStatus::CheckFailed(_)));
        // Left alone, as a pause is: nothing connects to that server again.
        session.retry_at = Instant::now();
        session.tick(&config).await;
        assert!(session.preparation.is_none() && session.process.is_none());
        // Any other failure is still tried again.
        session.failed_with(&config, anyhow::anyhow!("down"));
        assert!(session.failed);
    }
    #[test]
    fn only_a_clear_answer_ends_a_tab() {
        use crate::remote::bootstrap::Shells;
        let listed = |pairs: &[(&str, bool)]| {
            Shells::Listed(pairs.iter().map(|(n, e)| (n.to_string(), *e)).collect())
        };
        for confirming in [false, true] {
            assert!(ended(listed(&[("a", true)]), "a", confirming).unwrap());
            assert!(!ended(listed(&[("a", false)]), "a", confirming).unwrap());
            assert!(!ended(Shells::Unchecked, "a", confirming).unwrap());
        }
        // A name the agent no longer lists ended only after a clean exit.
        assert!(!ended(listed(&[]), "a", false).unwrap());
        assert!(ended(listed(&[]), "a", true).unwrap());
        // A stopped agent confirms nothing after a clean exit: the tab stays.
        assert!(!ended(Shells::AgentStopped, "a", false).unwrap());
        assert!(ended(Shells::AgentStopped, "a", true).is_err());
    }
    #[test]
    fn a_clean_exit_asks_the_server_before_the_tab_ends() {
        let mut session = Session::new(saved());
        session.pause();
        session.confirm_end(&Config::default());
        assert!(!session.ended && !session.stopped && !session.failed);
        assert!(session.check_remote);
    }
    #[test]
    fn resume_command_uses_stable_name_and_disables_duplicate_forwards() {
        let args = args(
            &Config::default(),
            &SavedSession {
                host: "prod".into(),
                name: "assh-42".into(),
                title: None,
            },
        )
        .unwrap();
        assert!(args.last().unwrap().contains("agent attach assh-42"));
        assert!(args.iter().any(|s| s == "ClearAllForwardings=yes"));
    }
}
