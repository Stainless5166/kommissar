//! The `kommissar` command.

use std::process::ExitCode;

use kommissar_engine::{client::Worker, worker};

const USAGE: &str = "\
Usage: kommissar COMMAND

Commands:
  status     Start the sandboxed engine and show what it supports
  --version  Show the version
  --help     Show this help
";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let args: Vec<_> = args.iter().map(|a| a.to_str()).collect();
    match args[..] {
        // Internal: started by the application and by this program.
        [Some("worker")] => std::process::exit(worker::run()),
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
        Ok(worker) => {
            let hello = worker.hello();
            println!("Engine:   {}", hello.version);
            println!("Protocol: {}", hello.protocol);
            println!("Sandbox:  {}", hello.sandbox.join(", "));
            println!("Formats:  {}", list(&hello.formats));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("kommissar: the engine did not start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn list(items: &[String]) -> String {
    if items.is_empty() {
        "none yet".into()
    } else {
        items.join(", ")
    }
}
