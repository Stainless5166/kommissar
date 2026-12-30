use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;
use std::thread;

use mupdf_compare::{common_word, compare};

const USAGE: &str = "\
usage: mupdf-compare ORIGINAL.pdf REDACTED.pdf TERM...
       mupdf-compare --folder KOMMISSAR FOLDER

The second form redacts the most common word in every PDF below FOLDER with the
given kommissar program, and compares each result.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match &args[..] {
        [option, program, folder] if option == "--folder" => {
            compare_folder(Path::new(program), Path::new(folder))
        }
        [original, candidate, terms @ ..] if !terms.is_empty() => {
            compare_one(Path::new(original), Path::new(candidate), terms)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn compare_one(original: &Path, candidate: &Path, terms: &[String]) -> ExitCode {
    match compare(original, candidate, terms) {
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

/// What became of one file, and lines to show about it.
type Outcome = (&'static str, Vec<String>);

const FAILED: &str = "FAILED";

fn compare_folder(program: &Path, folder: &Path) -> ExitCode {
    let mut files = Vec::new();
    find_pdfs(folder, &mut files);
    files.sort();
    let next = Mutex::new(files.iter());
    let outcomes = Mutex::new(BTreeMap::new());
    let threads = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let file = next.lock().unwrap().next();
                let Some(file) = file else { break };
                let outcome = redact_and_compare(program, file);
                outcomes.lock().unwrap().insert(file, outcome);
            });
        }
    });

    let outcomes = outcomes.into_inner().unwrap();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (file, (outcome, lines)) in &outcomes {
        *counts.entry(outcome).or_default() += 1;
        if !lines.is_empty() {
            println!("{outcome}: {}", file.display());
            lines.iter().for_each(|line| println!("    {line}"));
        }
    }
    println!();
    for (outcome, count) in &counts {
        println!("{count:4} {outcome}");
    }
    // An empty or missing folder must not look like success.
    if counts.contains_key(FAILED) || !counts.contains_key("compatible") {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn redact_and_compare(program: &Path, file: &Path) -> Outcome {
    let word = match common_word(file) {
        Ok(Some(word)) => word,
        Ok(None) => return ("without text", vec![]),
        Err(_) => return ("not readable by MuPDF", vec![]),
    };
    let output = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    let redact = |options: &[&str]| {
        let mut command = Command::new(program);
        command.arg("redact").arg(file).arg("-o").arg(&output);
        command.args(["--force", "--term", &word]).args(options);
        command.output().unwrap()
    };
    let mut result = redact(&[]);
    if !result.status.success() {
        result = redact(&["--flatten"]);
    }
    if !result.status.success() {
        let error = String::from_utf8_lossy(&result.stderr).trim().to_string();
        let expected = ["is encrypted", "not a PDF, or it is damaged"];
        return if expected.iter().any(|e| error.contains(e)) {
            ("refused as encrypted or damaged", vec![])
        } else {
            (FAILED, vec![error])
        };
    }
    match compare(file, &output, &[word]) {
        Err(error) => ("not comparable", vec![error]),
        Ok(report) if report.failures.is_empty() => ("compatible", vec![]),
        Ok(report) => (FAILED, report.failures),
    }
}

fn find_pdfs(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_pdfs(&path, files);
        } else if path.extension().is_some_and(|e| e == "pdf") {
            files.push(path);
        }
    }
}
