//! The worker side: answers requests from inside the sandbox.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::fd::{FromRawFd, OwnedFd};

use kommissar_model::{Job, Kind};
use kommissar_pdf::Viewer;

use crate::protocol::{
    Answer, Call, ErrorCode, Hello, Outcome, PROTOCOL_VERSION, Request, Response, read_message,
    write_message,
};
use crate::{sandbox, scan};

/// Exit code when the sandbox could not be set up.
pub const EXIT_NO_SANDBOX: i32 = 71;
/// Exit code after a panic.
pub const EXIT_PANIC: i32 = 70;
/// Exit code when the other side broke the protocol.
pub const EXIT_PROTOCOL: i32 = 65;

/// Runs a worker on standard input and output, and returns its exit code.
///
/// `files` says how many documents the caller has opened for the worker, from
/// descriptor 3 onwards: none, an input, or an input and an output.
///
/// Restricts the whole process, so it must be the only thing the process does.
#[must_use]
pub fn run(files: u32) -> i32 {
    hide_panic_messages();
    let documents = Documents::take(files);
    if let Err(error) = sandbox::enter(files) {
        eprintln!("cannot start the sandbox: {error}");
        return EXIT_NO_SANDBOX;
    }
    match serve(&mut io::stdin().lock(), &mut io::stdout().lock(), documents) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("worker stopped: {error}");
            EXIT_PROTOCOL
        }
    }
}

/// Files opened by the caller.
#[derive(Default)]
struct Documents {
    /// Read once, on the first request that needs it.
    input: Option<File>,
    bytes: Option<Vec<u8>>,
    viewer: Option<Viewer>,
    output: Option<File>,
}

impl Documents {
    #[allow(unsafe_code)]
    fn take(files: u32) -> Self {
        let file = |index: u32, fd: libc::c_int| {
            // SAFETY: only asks whether the descriptor is open.
            let open = index < files && unsafe { libc::fcntl(fd, libc::F_GETFD) } != -1;
            // SAFETY: the descriptor is open, and by agreement with the caller
            // nothing else in this process uses it.
            open.then(|| unsafe { OwnedFd::from_raw_fd(fd) }.into())
        };
        Self {
            input: file(0, 3),
            output: file(1, 4),
            ..Self::default()
        }
    }

    fn read(&mut self) -> Result<&[u8], ErrorCode> {
        if let Some(input) = self.input.take() {
            let mut bytes = Vec::new();
            // One byte over the limit is enough for the document to be refused.
            let read = input
                .take(kommissar_pdf::MAX_FILE as u64 + 1)
                .read_to_end(&mut bytes);
            read.map_err(|_| ErrorCode::File)?;
            self.bytes = Some(bytes);
        }
        self.bytes.as_deref().ok_or(ErrorCode::File)
    }

    /// Replaces what is in the output.
    fn write(&mut self, bytes: &[u8]) -> Result<(), ErrorCode> {
        let output = self.output.as_mut().ok_or(ErrorCode::File)?;
        let written = output.rewind().and_then(|()| output.write_all(bytes));
        written.map_err(|_| ErrorCode::File)
    }

    fn open(&mut self) -> Result<&Viewer, ErrorCode> {
        if self.viewer.is_none() {
            let viewer = Viewer::new(self.read()?).map_err(ErrorCode::Refused)?;
            self.viewer = Some(viewer);
        }
        self.viewer.as_ref().ok_or(ErrorCode::File)
    }

    fn page(&mut self, page: u32, width: u32) -> Result<Answer, ErrorCode> {
        let drawn = self.open()?.render(page, width);
        let (size, pixels) = drawn.map_err(ErrorCode::Refused)?;
        self.write(&pixels)?;
        Ok(Answer::Rendered(size))
    }

    fn scan(&mut self, kinds: &[Kind]) -> Result<Answer, ErrorCode> {
        let contents = kommissar_pdf::contents(self.read()?);
        let contents = contents.map_err(ErrorCode::Refused)?;
        Ok(Answer::Scan(scan::scan(contents, kinds)))
    }

    fn redact(&mut self, job: &Job) -> Result<Answer, ErrorCode> {
        let done = kommissar_pdf::redact(self.read()?, job);
        let (bytes, report) = done.map_err(ErrorCode::Refused)?;
        self.write(&bytes)?;
        Ok(Answer::Report(report))
    }

    fn verify(&mut self, job: &Job) -> Result<Answer, ErrorCode> {
        let leftovers = kommissar_pdf::verify(self.read()?, job);
        leftovers.map(Answer::Leftovers).map_err(ErrorCode::Refused)
    }
}

/// Makes a panic report only where it happened, then exit. The usual message
/// can contain document text.
pub fn hide_panic_messages() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(at) = info.location() {
            eprintln!("worker panicked at {}:{}", at.file(), at.line());
        }
        std::process::exit(EXIT_PANIC);
    }));
}

/// Answers requests until the input ends.
///
/// # Errors
/// Fails if a message is malformed or the connection breaks.
fn serve(
    input: &mut impl Read,
    output: &mut impl Write,
    mut documents: Documents,
) -> io::Result<()> {
    let mut greeted = false;
    while let Some(request) = read_message::<Request>(input)? {
        let result = match request.call {
            Call::Hello { protocol } if protocol != PROTOCOL_VERSION => {
                Err(ErrorCode::UnsupportedProtocol)
            }
            Call::Hello { .. } if greeted => Err(ErrorCode::UnexpectedRequest),
            Call::Hello { .. } => {
                greeted = true;
                Ok(Answer::Hello(hello()))
            }
            _ if !greeted => Err(ErrorCode::UnexpectedRequest),
            Call::Open => documents.open().map(|v| Answer::Pages(v.sizes())),
            Call::Page { page, width } => documents.page(page, width),
            Call::Find { text } => documents.open().and_then(|viewer| {
                let found = viewer.find(&text).map_err(ErrorCode::Refused)?;
                Ok(Answer::Occurrences(found))
            }),
            Call::Select { page, from, to } => documents.open().and_then(|viewer| {
                let selected = viewer.select(page, from, to).map_err(ErrorCode::Refused)?;
                Ok(Answer::Selection(selected))
            }),
            Call::Scan { kinds } => documents.scan(&kinds),
            Call::Redact(job) => documents.redact(&job),
            Call::Verify(job) => documents.verify(&job),
        };
        let response = Response {
            id: request.id,
            outcome: match result {
                Ok(answer) => Outcome::Result(answer),
                Err(code) => Outcome::Error(code),
            },
        };
        match write_message(output, &response) {
            // Nothing has been written yet in this case.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let outcome = Outcome::<Answer>::Error(ErrorCode::TooManyFindings);
                let id = request.id;
                write_message(output, &Response { id, outcome })?;
            }
            result => result?,
        }
    }
    Ok(())
}

fn hello() -> Hello {
    Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").into(),
        sandbox: vec!["landlock".into(), "seccomp".into()],
        formats: vec!["pdf".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(versions: &[u32]) -> Vec<Outcome<Hello>> {
        let mut input = Vec::new();
        for protocol in versions.iter().copied() {
            let call = Call::Hello { protocol };
            write_message(&mut input, &Request { id: 7, call }).unwrap();
        }
        let mut output = Vec::new();
        serve(&mut input.as_slice(), &mut output, Documents::default()).unwrap();
        let mut output = output.as_slice();
        std::iter::from_fn(|| read_message::<Response<Hello>>(&mut output).unwrap())
            .map(|r| {
                assert_eq!(r.id, 7);
                r.outcome
            })
            .collect()
    }

    #[test]
    fn answers_hello_once() {
        let unexpected = Outcome::Error(ErrorCode::UnexpectedRequest);
        assert_eq!(exchange(&[1, 1]), [Outcome::Result(hello()), unexpected]);
    }

    #[test]
    fn documents_need_a_greeting_and_a_file() {
        let request = |id, call| Request { id, call };
        let mut input = Vec::new();
        let verify = Call::Verify(Job::default());
        write_message(&mut input, &request(1, verify.clone())).unwrap();
        write_message(&mut input, &request(2, Call::Hello { protocol: 1 })).unwrap();
        write_message(&mut input, &request(3, verify)).unwrap();
        let mut output = Vec::new();
        serve(&mut input.as_slice(), &mut output, Documents::default()).unwrap();
        let output = String::from_utf8_lossy(&output);
        assert!(output.contains(r#"{"id":1,"error":"unexpected_request"}"#));
        assert!(output.contains(r#"{"id":3,"error":"file"}"#), "{output}");
    }

    #[test]
    fn refuses_other_protocol_versions() {
        let refused = Outcome::Error(ErrorCode::UnsupportedProtocol);
        assert_eq!(exchange(&[0, 2]), [refused.clone(), refused]);
    }
}
