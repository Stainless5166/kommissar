//! The commands that work on documents.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kommissar_engine::client::Worker;
use kommissar_engine::protocol::ErrorCode;
use kommissar_model::{Dropped, Findings, NotChecked, Obstacle, Refusal, Report};
use tempfile::NamedTempFile;

use crate::options::{self, Options};

/// Why a command stopped.
enum Stop {
    Usage(String),
    Failed(String),
}

type Outcome = Result<ExitCode, Stop>;

pub(crate) fn redact(args: &[OsString]) -> ExitCode {
    finish(read_options(args).and_then(|options| run_redact(&options)))
}

pub(crate) fn verify(args: &[OsString]) -> ExitCode {
    finish(read_options(args).and_then(run_verify))
}

fn finish(outcome: Outcome) -> ExitCode {
    let (message, code) = match outcome {
        Ok(code) => return code,
        Err(Stop::Usage(message)) => (message + ". See kommissar --help", 2),
        Err(Stop::Failed(message)) => (message, 1),
    };
    eprintln!("kommissar: {message}");
    ExitCode::from(code)
}

fn read_options(args: &[OsString]) -> Result<Options, Stop> {
    let lines = |name: &OsString| {
        let text = if name == "-" {
            let mut text = String::new();
            io::stdin().read_to_string(&mut text).map(|_| text)
        } else {
            fs::read_to_string(name)
        };
        text.map_err(|e| format!("cannot read the terms: {e}"))
    };
    options::parse(args, lines).map_err(Stop::Usage)
}

fn run_redact(options: &Options) -> Outcome {
    let Some(output) = &options.output else {
        return Err(Stop::Usage("no output given: use -o".into()));
    };
    let input = open(&options.input)?;
    if output.exists() {
        let same = |path: &Path| fs::canonicalize(path).ok();
        if same(output) == same(&options.input) {
            return Err(Stop::Failed("the output would replace the input".into()));
        }
        if !options.force {
            return Err(Stop::Failed(
                "the output already exists; use --force to replace it".into(),
            ));
        }
    }
    let folder = match output.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    // Nothing appears under the final name until it has been checked.
    let result = NamedTempFile::new_in(folder).map_err(failed("cannot write the output"))?;
    let file = result.reopen().map_err(failed("cannot write the output"))?;
    let program = program()?;
    let report = Worker::redact(&program, input, file, options.job.clone())
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;

    // A second worker, which never saw the original, checks what is on disk.
    let file = result.reopen().map_err(failed("cannot read the output"))?;
    let findings = Worker::verify(&program, file, options.job.clone())
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;
    if !findings.is_clean() {
        return Err(Stop::Failed(explain(ErrorCode::Refused(Refusal::NotClean))));
    }

    let error = "cannot write the output";
    result.as_file().sync_all().map_err(failed(error))?;
    let saved = if options.force {
        result.persist(output)
    } else {
        result.persist_noclobber(output)
    };
    saved.map_err(|e| failed(error)(e.error))?;
    print_report(&report);
    Ok(ExitCode::SUCCESS)
}

fn run_verify(options: Options) -> Outcome {
    if options.output.is_some() || options.force || options.job.flatten {
        return Err(Stop::Usage("verify does not write anything".into()));
    }
    let input = open(&options.input)?;
    let findings = Worker::verify(&program()?, input, options.job)
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;
    print_findings(&findings);
    Ok(if findings.is_clean() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn program() -> Result<PathBuf, Stop> {
    std::env::current_exe().map_err(failed("cannot find the engine"))
}

fn open(path: &Path) -> Result<File, Stop> {
    let file = File::open(path).map_err(failed("cannot open the file"))?;
    let regular = file.metadata().is_ok_and(|m| m.is_file());
    regular
        .then_some(file)
        .ok_or_else(|| Stop::Failed("the input is not a file".into()))
}

fn failed(what: &'static str) -> impl Fn(io::Error) -> Stop {
    move |error| Stop::Failed(format!("{what}: {error}"))
}

fn print_report(report: &Report) {
    for (number, count) in (1..).zip(&report.term_matches) {
        // By number, because output often ends up in logs.
        println!("Term {number}: {count} removed");
    }
    println!("Characters removed: {}", report.characters);
    println!("Images erased in part: {}", report.images_erased);
    println!("Drawings removed: {}", report.artwork_removed);
    if !report.flattened.is_empty() {
        println!("Pages turned into pictures: {}", list(&report.flattened));
    }
    if !report.dropped.is_empty() {
        let names: Vec<_> = report.dropped.iter().map(|d| dropped(*d)).collect();
        println!("Also left out: {}", names.join(", "));
    }
    let pages = &report.pages_with_missing_content;
    if !pages.is_empty() {
        println!("MISSING: form fields or marks on pages {}", list(pages));
        println!("  The file has no drawing of them. Print it to a new PDF first to keep them");
    }
    print_not_checked(&report.not_checked);
}

fn print_findings(findings: &Findings) {
    if findings.is_clean() {
        println!("Nothing found");
    }
    if !findings.pages_with_terms.is_empty() {
        println!("Terms on pages: {}", list(&findings.pages_with_terms));
    }
    if !findings.pages_with_text_in_areas.is_empty() {
        let pages = list(&findings.pages_with_text_in_areas);
        println!("Text inside the areas on pages: {pages}");
    }
    if findings.terms_in_hidden_data {
        println!("Terms outside the page text, such as in metadata");
    }
    if findings.has_hidden_parts {
        println!("Hidden parts, such as metadata, notes or earlier versions");
    }
    print_not_checked(&findings.not_checked);
}

fn print_not_checked(not_checked: &NotChecked) {
    let pages = &not_checked.pages_with_images;
    if !pages.is_empty() {
        println!("NOT CHECKED: text in images on pages {}", list(pages));
    }
    let pages = &not_checked.pages_with_unreadable_text;
    if !pages.is_empty() {
        println!(
            "NOT CHECKED: unreadable characters on pages {}",
            list(pages)
        );
    }
}

fn list(pages: &[u32]) -> String {
    let pages: Vec<_> = pages.iter().map(ToString::to_string).collect();
    pages.join(", ")
}

fn dropped(part: Dropped) -> &'static str {
    match part {
        Dropped::Metadata => "metadata",
        Dropped::Attachments => "attachments",
        Dropped::Scripts => "scripts",
        Dropped::Bookmarks => "bookmarks",
        Dropped::FormFields => "form fields (visible content is kept)",
        Dropped::Annotations => "notes and links (visible content is kept)",
        Dropped::Structure => "accessibility structure",
        Dropped::Layers => "layers (visible content is kept)",
    }
}

fn explain(code: ErrorCode) -> String {
    let refusal = match code {
        ErrorCode::Refused(refusal) => refusal,
        ErrorCode::File => return "the engine could not use the files".into(),
        _ => return "the engine does not match this program".into(),
    };
    match refusal {
        Refusal::Damaged => "this is not a PDF, or it is damaged".into(),
        Refusal::Encrypted => "the PDF is encrypted; remove its protection first".into(),
        Refusal::TooLarge => "the PDF is too large".into(),
        Refusal::BadJob => "an area is not on any page, or a term has no letters or digits".into(),
        Refusal::NotClean => {
            "the result did not pass the final check, so nothing was written".into()
        }
        Refusal::Page { page, reason } => {
            let reason = match reason {
                Obstacle::Content => "has drawing instructions that cannot be understood",
                Obstacle::Text => "has text that cannot be located reliably",
                Obstacle::NestedText => "has text inside a pattern, mask or glyph",
                Obstacle::PatternOrMask => "has a pattern or mask, which areas cannot erase",
                Obstacle::Layers => "has layers with complex rules",
                Obstacle::Image => "has an image in an area that cannot be decoded",
                Obstacle::Clipping => "has a drawing in an area that also shapes other content",
            };
            format!("page {page} {reason}; use --flatten to turn it into a picture")
        }
    }
}
