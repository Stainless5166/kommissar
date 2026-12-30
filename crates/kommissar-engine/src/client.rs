//! The caller side, used by the command line. The desktop application has its
//! own implementation in C++.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use command_fds::{CommandFdExt, FdMapping};
use kommissar_model::{Findings, Job, Report};
use serde::de::DeserializeOwned;

use crate::protocol::{
    Call, ErrorCode, Hello, Outcome, PROTOCOL_VERSION, Request, Response, read_message,
    write_message,
};

/// A running worker. It is stopped when this is dropped.
#[derive(Debug)]
pub struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    last_id: u32,
}

/// What became of a request: the answer, or why the worker refused.
pub type Reply<T> = Result<T, ErrorCode>;

impl Worker {
    /// Starts `program` as a worker, with no access to any file.
    ///
    /// # Errors
    /// Fails if the worker does not start or does not answer correctly.
    pub fn start(program: &Path) -> io::Result<(Self, Hello)> {
        Self::with_files(program, vec![])
    }

    /// Redacts `input` in a worker of its own and writes to `output`.
    ///
    /// # Errors
    /// Fails if the worker does not work correctly.
    pub fn redact(
        program: &Path,
        input: File,
        output: File,
        job: Job,
    ) -> io::Result<Reply<Report>> {
        let (mut worker, _) = Self::with_files(program, vec![input, output])?;
        worker.request(Call::Redact(job))
    }

    /// Searches `input` in a worker of its own.
    ///
    /// # Errors
    /// Fails if the worker does not work correctly.
    pub fn verify(program: &Path, input: File, job: Job) -> io::Result<Reply<Findings>> {
        let (mut worker, _) = Self::with_files(program, vec![input])?;
        worker.request(Call::Verify(job))
    }

    fn with_files(program: &Path, files: Vec<File>) -> io::Result<(Self, Hello)> {
        let mut command = Command::new(program);
        command
            .args(["worker", "--files", &files.len().to_string()])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mappings = (3..).zip(files).map(|(child_fd, file)| FdMapping {
            parent_fd: OwnedFd::from(file),
            child_fd,
        });
        command
            .fd_mappings(mappings.collect())
            .map_err(io::Error::other)?;
        let mut child = command.spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("worker has no pipes"));
        };
        let mut worker = Self {
            child,
            stdin,
            stdout,
            last_id: 0,
        };
        let protocol = PROTOCOL_VERSION;
        match worker.request::<Hello>(Call::Hello { protocol })? {
            Ok(hello) if hello.protocol == protocol => Ok((worker, hello)),
            _ => Err(io::Error::other("worker refused the connection")),
        }
    }

    fn request<T: DeserializeOwned>(&mut self, call: Call) -> io::Result<Reply<T>> {
        self.last_id += 1;
        let id = self.last_id;
        write_message(&mut self.stdin, &Request { id, call })?;
        match read_message::<Response<T>>(&mut self.stdout)? {
            Some(response) if response.id == id => Ok(match response.outcome {
                Outcome::Result(result) => Ok(result),
                Outcome::Error(code) => Err(code),
            }),
            Some(_) => Err(io::Error::other("worker answered another request")),
            None => Err(io::Error::other("worker stopped before answering")),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
