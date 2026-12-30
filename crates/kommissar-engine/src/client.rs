//! The caller side, used by the command line. The desktop application has its
//! own implementation in C++.

use std::io;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::protocol::{
    Call, Hello, Outcome, PROTOCOL_VERSION, Request, Response, read_message, write_message,
};

/// A running worker. It is stopped when this is dropped.
#[derive(Debug)]
pub struct Worker {
    child: Child,
    hello: Hello,
}

impl Worker {
    /// Starts `program` as a worker and greets it.
    ///
    /// # Errors
    /// Fails if the worker does not start or does not answer correctly.
    pub fn start(program: &Path) -> io::Result<Self> {
        let mut child = Command::new(program)
            .arg("worker")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("worker has no pipes"));
        };
        match greet(&mut stdin, &mut stdout) {
            Ok(hello) => Ok(Self { child, hello }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    /// What the worker said about itself.
    #[must_use]
    pub fn hello(&self) -> &Hello {
        &self.hello
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn greet(stdin: &mut ChildStdin, stdout: &mut ChildStdout) -> io::Result<Hello> {
    let call = Call::Hello {
        protocol: PROTOCOL_VERSION,
    };
    write_message(stdin, &Request { id: 1, call })?;
    let answer = read_message::<Response<Hello>>(stdout)?;
    match answer {
        Some(Response {
            id: 1,
            outcome: Outcome::Result(hello),
        }) if hello.protocol == PROTOCOL_VERSION => Ok(hello),
        Some(_) => Err(io::Error::other("worker refused the connection")),
        None => Err(io::Error::other("worker stopped before answering")),
    }
}
