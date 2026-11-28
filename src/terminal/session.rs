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
}
struct Preparation {
    result: oneshot::Receiver<Result<bool>>,
    _task: Task<()>,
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
            let task = tokio::spawn(async move {
                let result = crate::remote::bootstrap::prepare(&config, &saved.host, inspect)
                    .await
                    .map(|ended| ended.contains(&saved.name));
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
                self.ended = result?;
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
                self.parser.process(&output);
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
                    for _ in 0..128 {
                        let Ok(output) = process.output.try_recv() else {
                            break;
                        };
                        self.parser.process(&output);
                    }
                    self.status = SessionStatus::Exited(status.to_string());
                    // 255 is OpenSSH's transport error; normal detach/exit must not reconnect.
                    self.stopped = status.code().unwrap_or(1) != 255;
                    self.ended = status.code().unwrap_or(1) == 0;
                    if self.stopped && !self.ended {
                        crate::remote::bootstrap::invalidate(config, &self.saved.host);
                        self.check_remote = true;
                        self.failed = true;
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
            return;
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
                self.fail(SessionStatus::CheckFailed(error.to_string()));
            }
        }
    }
    pub fn fail(&mut self, status: SessionStatus) {
        self.pause();
        self.failed = true;
        self.status = status;
    }
    pub fn pause(&mut self) {
        self.preparation = None;
        self.process = None;
        self.attached = false;
        self.stopped = true;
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
