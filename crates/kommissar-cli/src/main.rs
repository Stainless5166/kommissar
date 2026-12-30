//! The `kommissar` command.

mod documents;
mod options;

use std::process::ExitCode;

use kommissar_engine::{client::Worker, worker};

const USAGE: &str = "\
Usage: kommissar COMMAND

Commands:
  scan IN.pdf [--find KINDS] [--show]
             List what looks like personal data. Only a few patterns so far, and
             no names. The texts themselves are shown only with --show
  redact IN.pdf -o OUT.pdf WHAT [--flatten] [--force] [--allow-uncleared]
             Write a copy without WHAT, have it reviewed, and report what was done
  verify FILE.pdf WHAT
             Search a PDF for leftovers of WHAT, and for hidden parts
  status     Start the sandboxed engine and show what it supports
  --version  Show the version
  --help     Show this help

WHAT is any number of:
  --find KINDS              Everything a scan finds (redact only). KINDS is all, or a
                            list such as email,phone,ni-number,nhs-number
  --term TEXT               Text to remove, whatever its case, accents and spacing.
                            Other users of this computer can see it while the
                            command runs; --terms-file avoids that
  --terms-file FILE         The same, one per line; - for standard input
  --area PAGE:X0,Y0,X1,Y1   A rectangle on a page, in points from the top left

Options:
  --flatten  Turn pages that cannot be rewritten safely into pictures, instead
             of stopping. Their text can then no longer be selected
  --allow-uncleared
             Write the result although the reviews did not clear it. Needed for
             nearly every file so far, because the scan for names and the text
             recognition do not exist yet
  --force    Replace OUT.pdf if it exists. The input is never replaced

Exit codes: 0 success, 1 refused, failed or something found, 2 wrong usage
";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = args.iter().map(|a| a.to_str()).collect();
    match words[..] {
        // Internal: started by the application and by this program.
        [Some("worker")] => std::process::exit(worker::run(0)),
        [Some("worker"), Some("--files"), Some(n @ ("0" | "1" | "2"))] => {
            std::process::exit(worker::run(n.parse().unwrap_or(0)))
        }
        [Some("scan"), ..] => documents::scan(&args[1..]),
        [Some("redact"), ..] => documents::redact(&args[1..]),
        [Some("verify"), ..] => documents::verify(&args[1..]),
        [Some("status")] => status(),
        [Some("--version")] => {
            println!("kommissar {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [Some("--help")] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn status() -> ExitCode {
    let started = std::env::current_exe().and_then(|program| Worker::start(&program));
    match started {
        Ok((_worker, hello)) => {
            println!("Engine:   {}", hello.version);
            println!("Protocol: {}", hello.protocol);
            println!("Sandbox:  {}", hello.sandbox.join(", "));
            println!("Formats:  {}", hello.formats.join(", "));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("kommissar: the engine did not start: {error}");
            ExitCode::FAILURE
        }
    }
}
