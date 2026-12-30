//! The `kommissar` command.

mod documents;
mod options;
mod settings;

use std::process::ExitCode;

use kommissar_engine::{client::Worker, worker};

const USAGE: &str = "\
Usage: kommissar COMMAND

Commands:
  scan IN.pdf [--find KINDS] [--show]
             List hidden parts, and what looks like personal data. Only a few
             patterns so far, and no names. The texts themselves are shown only with --show
  redact IN.pdf -o OUT.pdf WHAT [--flatten] [--force]
             Write a copy without WHAT and without hidden parts, and report what
             was done and what may still need a look
  verify FILE.pdf WHAT
             Search a PDF for leftovers of WHAT, and for hidden parts
  config [--json]
             Show the global settings, such as the OCR processor
  config --set-json
             Replace them with JSON from standard input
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
  --hidden-text             Text that is invisible, covered, white, or off the page
  --area PAGE:X0,Y0,X1,Y1   A rectangle on a page, in points from the top left

Options:
  --keep TEXT
             Text that stays, even where something to remove is part of it
  --flatten  Turn pages that cannot be rewritten safely into pictures, instead
             of stopping. Their text can then no longer be selected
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
        [Some("config")] => settings::show(false),
        [Some("config"), Some("--json")] => settings::show(true),
        [Some("config"), Some("--set-json")] => settings::set(),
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
