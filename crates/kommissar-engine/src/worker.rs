//! The worker side: answers requests from inside the sandbox.

use std::io::{self, Read, Write};

use crate::protocol::{
    Call, ErrorCode, Hello, Outcome, PROTOCOL_VERSION, Request, Response, read_message,
    write_message,
};
use crate::sandbox;

/// Exit code when the sandbox could not be set up.
pub const EXIT_NO_SANDBOX: i32 = 71;
/// Exit code after a panic.
pub const EXIT_PANIC: i32 = 70;
/// Exit code when the other side broke the protocol.
pub const EXIT_PROTOCOL: i32 = 65;

/// Runs a worker on standard input and output, and returns its exit code.
///
/// Restricts the whole process, so it must be the only thing the process does.
#[must_use]
pub fn run() -> i32 {
    hide_panic_messages();
    if let Err(error) = sandbox::enter() {
        eprintln!("cannot start the sandbox: {error}");
        return EXIT_NO_SANDBOX;
    }
    match serve(&mut io::stdin().lock(), &mut io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("worker stopped: {error}");
            EXIT_PROTOCOL
        }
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
fn serve(input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    let mut greeted = false;
    while let Some(request) = read_message::<Request>(input)? {
        let outcome = match request.call {
            Call::Hello { protocol } if protocol != PROTOCOL_VERSION => {
                Outcome::Error(ErrorCode::UnsupportedProtocol)
            }
            Call::Hello { .. } if greeted => Outcome::Error(ErrorCode::UnexpectedRequest),
            Call::Hello { .. } => {
                greeted = true;
                Outcome::Result(hello())
            }
        };
        let response = Response {
            id: request.id,
            outcome,
        };
        write_message(output, &response)?;
    }
    Ok(())
}

fn hello() -> Hello {
    Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").into(),
        sandbox: vec!["landlock".into(), "seccomp".into()],
        formats: vec![],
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
        serve(&mut input.as_slice(), &mut output).unwrap();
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
    fn refuses_other_protocol_versions() {
        let refused = Outcome::Error(ErrorCode::UnsupportedProtocol);
        assert_eq!(exchange(&[0, 2]), [refused.clone(), refused]);
    }
}
