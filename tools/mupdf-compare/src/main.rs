use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [original, candidate, terms @ ..] = &args[..] else {
        eprintln!("usage: mupdf-compare ORIGINAL.pdf REDACTED.pdf TERM...");
        return ExitCode::from(2);
    };
    match mupdf_compare::compare(Path::new(original), Path::new(candidate), terms) {
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
        Ok(report) => {
            for note in &report.notes {
                println!("note: {note}");
            }
            for failure in &report.failures {
                println!("FAIL: {failure}");
            }
            if report.failures.is_empty() {
                println!("compatible");
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
    }
}
