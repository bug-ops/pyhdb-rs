//! Client of the Lean oracle executable.
//!
//! The executable is `formal/.lake/build/bin/oracle`; `mise run formal:diff` builds it
//! and passes its path in `FORMAL_ORACLE`. It reads one JSON request per line on stdin and
//! writes one JSON [`Reply`] per line on stdout.

use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use crate::wire::{Outcome, Reply, Request};

/// Environment variable that names the oracle executable.
pub const ORACLE_ENV: &str = "FORMAL_ORACLE";

/// Why the oracle could not answer.
#[derive(Debug, thiserror::Error)]
pub enum OracleError {
    /// `FORMAL_ORACLE` is not set.
    #[error(
        "{ORACLE_ENV} is not set: build the oracle and run the tests with `mise run formal:diff`"
    )]
    NotConfigured,
    /// The executable could not be started.
    #[error("cannot start the oracle at {path}: {source}; build it with `mise run formal:build`")]
    Spawn {
        /// Path from `FORMAL_ORACLE`.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
    /// Talking to the running process failed or it exited.
    #[error("oracle process I/O failed: {0}")]
    Io(#[from] io::Error),
    /// The answer line was not valid protocol JSON.
    #[error("oracle answered with an invalid line {line:?}: {source}")]
    Protocol {
        /// The offending line.
        line: String,
        /// Parse error.
        source: serde_json::Error,
    },
    /// The oracle rejected the request.
    #[error("oracle reported an error: {0}")]
    Reported(String),
    /// A request could not be serialized.
    #[error("cannot serialize the request: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// A running oracle process with its pipes.
#[derive(Debug)]
pub struct Oracle {
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: BufReader<ChildStdout>,
}

impl Oracle {
    /// Starts the executable named by [`ORACLE_ENV`].
    ///
    /// # Errors
    ///
    /// [`OracleError::NotConfigured`] or [`OracleError::Spawn`], each with the command
    /// that fixes it.
    pub fn from_env() -> Result<Self, OracleError> {
        let path = std::env::var_os(ORACLE_ENV)
            .map(PathBuf::from)
            .ok_or(OracleError::NotConfigured)?;
        Self::spawn(path)
    }

    /// Starts the executable at `path`.
    ///
    /// # Errors
    ///
    /// [`OracleError::Spawn`] when the process cannot start.
    pub fn spawn(path: PathBuf) -> Result<Self, OracleError> {
        let spawned = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        let mut child = spawned.map_err(|source| OracleError::Spawn {
            path: path.clone(),
            source,
        })?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let Some((stdin, stdout)) = pipes else {
            return Err(OracleError::Spawn {
                path,
                source: io::Error::other("the oracle pipes are unavailable"),
            });
        };
        Ok(Self {
            child,
            stdin: Some(BufWriter::new(stdin)),
            stdout: BufReader::new(stdout),
        })
    }

    /// Sends one request and waits for its answer.
    ///
    /// # Errors
    ///
    /// Any [`OracleError`]; [`OracleError::Reported`] means the oracle refused the input.
    pub fn evaluate(&mut self, request: &Request) -> Result<Outcome, OracleError> {
        self.send(request)?;
        self.flush()?;
        self.receive()
    }

    /// Sends up to [`BATCH_LIMIT`] requests before it reads their answers, which keeps both
    /// pipes below their capacity and avoids one round trip per request.
    ///
    /// # Errors
    ///
    /// The first [`OracleError`]; answers after it are not read.
    pub fn evaluate_batch(&mut self, requests: &[Request]) -> Result<Vec<Outcome>, OracleError> {
        let mut outcomes = Vec::with_capacity(requests.len());
        for chunk in requests.chunks(BATCH_LIMIT) {
            for request in chunk {
                self.send(request)?;
            }
            self.flush()?;
            for _ in chunk {
                outcomes.push(self.receive()?);
            }
        }
        Ok(outcomes)
    }

    fn send(&mut self, request: &Request) -> Result<(), OracleError> {
        let line = serde_json::to_string(request)?;
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("the oracle input is already closed"))?;
        writeln!(stdin, "{line}")?;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), OracleError> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("the oracle input is already closed"))?;
        stdin.flush()?;
        Ok(())
    }

    fn receive(&mut self) -> Result<Outcome, OracleError> {
        let mut answer = String::new();
        if self.stdout.read_line(&mut answer)? == 0 {
            let status = self.child.try_wait()?;
            return Err(OracleError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("the oracle closed its output (exit status {status:?})"),
            )));
        }
        let reply: Reply =
            serde_json::from_str(answer.trim_end()).map_err(|source| OracleError::Protocol {
                line: answer.trim_end().to_owned(),
                source,
            })?;
        match reply {
            Reply::Ok(outcome) => Ok(outcome),
            Reply::Error(message) => Err(OracleError::Reported(message)),
        }
    }
}

/// Requests sent before their answers are read: 256 lines of about 100 bytes stay below
/// the smallest pipe buffer in either direction.
pub const BATCH_LIMIT: usize = 256;

/// How long a closed oracle may take to exit before it is killed.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

impl Drop for Oracle {
    fn drop(&mut self) {
        // Closing stdin is the oracle's signal to exit; kill only a process that ignores it.
        drop(self.stdin.take());
        let deadline = Instant::now() + EXIT_TIMEOUT;
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(self.child.kill());
        drop(self.child.wait());
    }
}
