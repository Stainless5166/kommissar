//! The `config` command, which the application uses as well.

use std::io;
use std::process::ExitCode;

use kommissar_processors::{Config, Ocr, Processor, Status};
use serde_json::json;

pub(crate) fn show(as_json: bool) -> ExitCode {
    finish(load().map(|config| print(&config, as_json)))
}

/// Replaces all settings with those on standard input.
pub(crate) fn set() -> ExitCode {
    let new = serde_json::from_reader(io::stdin().lock()).map_err(io::Error::other);
    let saved = new.and_then(|config: Config| {
        config.save(&path()?)?;
        Ok(config)
    });
    finish(saved.map(|config| print(&config, true)))
}

/// What to say about text recognition when pages needed it.
pub(crate) fn ocr_note() -> &'static str {
    load().map_or("the settings cannot be read", |c| note(&c.ocr))
}

fn finish(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kommissar: cannot use the settings: {error}");
            ExitCode::FAILURE
        }
    }
}

fn path() -> io::Result<std::path::PathBuf> {
    Config::path().ok_or_else(|| io::Error::other("there is no home folder"))
}

fn load() -> io::Result<Config> {
    Config::load(&path()?)
}

fn print(config: &Config, as_json: bool) {
    if as_json {
        println!(
            "{}",
            json!({"config": config, "ocr_status": config.ocr.status()})
        );
        return;
    }
    let processor = match config.ocr.processor {
        Processor::Off => "off",
        Processor::Internal => "internal",
        Processor::Tesseract => "tesseract",
        Processor::Remote => "remote",
    };
    println!("OCR processor: {processor} ({})", note(&config.ocr));
    if let Some(path) = Config::path() {
        println!("Settings file: {}", path.display());
    }
}

fn note(ocr: &Ocr) -> &'static str {
    match ocr.status() {
        Status::Off => "switched off",
        Status::NotBuilt => "not available in this version",
        Status::ProgramMissing => "the program is not installed",
        Status::BadSettings => "its settings are incomplete or unsafe",
    }
}
