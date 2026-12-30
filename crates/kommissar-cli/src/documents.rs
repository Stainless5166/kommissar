//! The commands that work on documents.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kommissar_engine::client::Worker;
use kommissar_engine::protocol::ErrorCode;
use kommissar_model::{
    Dropped, HiddenKind, Job, Kind, Leftovers, NotChecked, Obstacle, PageInfo, Refusal, Report,
    Scan, Stage,
};
use tempfile::NamedTempFile;

use crate::options::{self, Options, kind_name};
use crate::settings;

/// Why a command stopped.
enum Stop {
    Usage(String),
    Failed(String),
}

type Outcome = Result<ExitCode, Stop>;

pub(crate) fn scan(args: &[OsString]) -> ExitCode {
    finish(read_options(args).and_then(|options| run_scan(&options)))
}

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

fn run_scan(options: &Options) -> Outcome {
    let job = &options.job;
    let other = !job.is_empty() || job.flatten;
    if options.output.is_some() || options.force || other {
        return Err(Stop::Usage("scan only takes --find and --show".into()));
    }
    let kinds = if options.find.is_empty() {
        Kind::ALL
    } else {
        &options.find
    };
    let scan = find(&program()?, open(&options.input)?, kinds)?;
    print_scan(&scan, options.show);
    Ok(ExitCode::SUCCESS)
}

fn find(program: &Path, input: File, kinds: &[Kind]) -> Result<Scan, Stop> {
    Worker::scan(program, input, kinds.to_vec())
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))
}

/// Adds what a scan finds to the job. Here every finding counts as accepted;
/// the application lets the user choose at this point.
fn add_findings(program: &Path, input: &mut File, options: &Options) -> Result<Job, Stop> {
    let mut job = options.job.clone();
    if !options.find.is_empty() {
        // Not opened again by name, so that it is certainly the same file.
        let file = input.try_clone().map_err(failed("cannot read the file"))?;
        let scan = find(program, file, &options.find)?;
        input.rewind().map_err(failed("cannot read the file"))?;
        job.found = scan.findings.into_iter().map(|f| f.text.into()).collect();
    }
    if job.is_empty() {
        return Err(Stop::Failed(
            "nothing was found, so nothing was written".into(),
        ));
    }
    Ok(job)
}

fn run_redact(options: &Options) -> Outcome {
    let Some(output) = &options.output else {
        return Err(Stop::Usage("no output given: use -o".into()));
    };
    if options.find.is_empty() {
        needs_a_target(options)?;
    }
    if options.show {
        return Err(Stop::Usage("--show is for scan".into()));
    }
    let mut input = open(&options.input)?;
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
    let job = add_findings(&program, &mut input, options)?;
    let report = Worker::redact(&program, input, file, job.clone())
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;

    // The user's file does not exist under its name until this is decided.
    let copy = || result.reopen().map_err(failed("cannot read the output"));
    let reviews = Worker::review(&program, [copy()?, copy()?], job)
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;
    if !reviews.informed.is_clean() {
        // Something that had to go is still there. This cannot be overridden.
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
    if !reviews.is_cleared() {
        println!("\nPLEASE CHECK. This is still in the result:");
        print_scan(&reviews.blind, false);
    }
    Ok(ExitCode::SUCCESS)
}

fn run_verify(options: Options) -> Outcome {
    if options.output.is_some() || options.force || options.job.flatten || options.job.hidden_text {
        return Err(Stop::Usage("verify does not write anything".into()));
    }
    if !options.find.is_empty() || options.show {
        return Err(Stop::Usage(
            "--find and --show are for scan and redact".into(),
        ));
    }
    needs_a_target(&options)?;
    let input = open(&options.input)?;
    let leftovers = Worker::verify(&program()?, input, options.job)
        .map_err(failed("the engine failed"))?
        .map_err(|code| Stop::Failed(explain(code)))?;
    print_leftovers(&leftovers);
    Ok(if leftovers.is_clean() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn needs_a_target(options: &Options) -> Result<(), Stop> {
    if options.job.is_empty() {
        let message = "nothing to look for: use --find, --term, --terms-file or --area";
        return Err(Stop::Usage(message.into()));
    }
    Ok(())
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

fn print_scan(scan: &Scan, show: bool) {
    if scan.findings.is_empty() {
        println!("Nothing found");
    }
    for (number, finding) in (1..).zip(&scan.findings) {
        let mut pages: Vec<_> = finding.places.iter().flatten().map(|a| a.page).collect();
        pages.dedup();
        let (kind, count) = (kind_name(finding.kind), finding.places.len());
        print!("{number}. {kind}, {count} on pages {}", list(&pages));
        if show {
            // Escaped, because a document could contain terminal commands.
            print!(": {}", finding.text.escape_debug());
        }
        println!();
    }
    let pages = |wanted: fn(&PageInfo) -> bool| {
        let pages = scan.pages.iter().filter(|p| wanted(p));
        list(&pages.map(|p| p.page).collect::<Vec<_>>())
    };
    let skipped = pages(|p| !p.language && !p.ocr);
    if !skipped.is_empty() {
        println!("Empty pages: {skipped}");
    }
    if !scan.hidden.is_empty() {
        println!("Hidden parts:");
    }
    for part in &scan.hidden {
        let mut pages: Vec<_> = part.areas.iter().map(|a| a.page).collect();
        pages.dedup();
        print!("  {}", hidden(part.kind));
        if !pages.is_empty() {
            print!(" on pages {}", list(&pages));
        }
        if show {
            let text = [part.label.as_str(), part.text.as_str()].join(" ");
            print!(": {}", text.trim().escape_debug());
        }
        println!();
    }
    for stage in &scan.not_run {
        match stage {
            Stage::Language => println!(
                "NOT RUN: names and context on pages {}",
                pages(|p| p.language)
            ),
            Stage::Ocr => println!(
                "NOT RUN: text recognition on pages {} ({})",
                pages(|p| p.ocr),
                settings::ocr_note()
            ),
        }
    }
}

fn print_report(report: &Report) {
    for (number, count) in (1..).zip(&report.term_matches) {
        // By number, because output often ends up in logs.
        println!("Term {number}: {count} removed");
    }
    if !report.found_matches.is_empty() {
        let count: u32 = report.found_matches.iter().sum();
        let texts = report.found_matches.len();
        println!("Found and removed: {texts} different texts, {count} in total");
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

fn print_leftovers(leftovers: &Leftovers) {
    if leftovers.is_clean() {
        println!("Nothing found");
    }
    if !leftovers.pages_with_terms.is_empty() {
        println!("Terms on pages: {}", list(&leftovers.pages_with_terms));
    }
    if !leftovers.pages_with_text_in_areas.is_empty() {
        let pages = list(&leftovers.pages_with_text_in_areas);
        println!("Text inside the areas on pages: {pages}");
    }
    if leftovers.terms_in_hidden_data {
        println!("Terms outside the page text, such as in metadata");
    }
    if leftovers.has_hidden_parts {
        println!("Hidden parts, such as metadata, notes or earlier versions");
    }
    print_not_checked(&leftovers.not_checked);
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

fn hidden(kind: HiddenKind) -> &'static str {
    match kind {
        HiddenKind::Metadata => "metadata",
        HiddenKind::Attachment => "attachment",
        HiddenKind::Script => "script",
        HiddenKind::Bookmark => "bookmark",
        HiddenKind::Link => "link target",
        HiddenKind::FormField => "form field",
        HiddenKind::Note => "note",
        HiddenKind::AlternativeText => "alternative text",
        HiddenKind::LayerText => "text in a hidden layer",
        HiddenKind::InvisibleText => "invisible text",
        HiddenKind::CoveredText => "covered text",
        HiddenKind::WhiteText => "white text",
        HiddenKind::OffPageText => "text off the page",
        HiddenKind::EarlierVersion => "earlier version",
        HiddenKind::UnusedData => "unused data",
    }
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
        ErrorCode::TooManyFindings => return "too much was found to report at once".into(),
        ErrorCode::File => return "the engine could not use the files".into(),
        _ => return "the engine does not match this program".into(),
    };
    match refusal {
        Refusal::Damaged => "this is not a PDF, or it is damaged".into(),
        Refusal::Encrypted => "the PDF is encrypted; remove its protection first".into(),
        Refusal::TooLarge => "the PDF is too large".into(),
        Refusal::FindingMissing => {
            "something found by the scan could not be located again, so nothing was written".into()
        }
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
