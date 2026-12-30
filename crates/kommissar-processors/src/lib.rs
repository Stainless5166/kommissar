//! Who does the optional stages of a scan.
//!
//! The choice is global, for the user and not for a document, and is kept in one
//! file that the application and the command line share. So far there is one such
//! stage, text recognition, and every processor for it is a stand-in: it can be
//! chosen and configured, but answers [`Failure::NotBuilt`].
//!
//! This runs outside the sandbox, because processors start programs or use the
//! network. They get the picture of a page, never a file.

mod config;

pub use config::{Auth, Config, Ocr, Processor, Protocol, Remote, Tesseract};

use std::env;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use kommissar_model::Area;
use serde::{Deserialize, Serialize};

/// The picture of a page, in pixels of three bytes: red, green, blue.
#[derive(Debug, Clone)]
pub struct Picture {
    /// Page number, starting at 1.
    pub page: u32,
    /// Pixels per row.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
    /// The pixels, row by row.
    pub pixels: Vec<u8>,
}

/// A word that was read in a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// The text.
    pub text: String,
    /// Where it is on the page.
    pub area: Area,
}

/// Why a processor did not do its work. The stage then counts as not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// This processor does not exist yet.
    NotBuilt,
}

/// Reads the text in pictures.
///
/// Every processor is behind this, whether it is part of Kommissar, a program or
/// a service. Its answers are not trusted: they are only ever places to look at.
pub trait TextRecognition {
    /// Returns every word in the picture.
    ///
    /// # Errors
    /// Returns why there is no answer.
    fn recognise(&self, picture: &Picture) -> Result<Vec<Word>, Failure>;
}

/// Takes the place of the processors until they are built.
#[derive(Debug)]
struct StandIn;

impl TextRecognition for StandIn {
    fn recognise(&self, _: &Picture) -> Result<Vec<Word>, Failure> {
        Err(Failure::NotBuilt)
    }
}

/// Whether a processor can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The stage is switched off.
    Off,
    /// The settings are fine, but this version cannot use the processor yet.
    NotBuilt,
    /// The program is not installed.
    ProgramMissing,
    /// A setting is missing or wrong.
    BadSettings,
}

impl Ocr {
    /// The chosen processor, or nothing if the stage is switched off.
    #[must_use]
    pub fn connect(&self) -> Option<Box<dyn TextRecognition>> {
        match self.processor {
            Processor::Off => None,
            Processor::Internal | Processor::Tesseract | Processor::Remote => {
                Some(Box::new(StandIn))
            }
        }
    }

    /// Checks the settings, without starting or contacting anything.
    #[must_use]
    pub fn status(&self) -> Status {
        match self.processor {
            Processor::Off => Status::Off,
            Processor::Internal => Status::NotBuilt,
            Processor::Tesseract => {
                let program = &self.tesseract.program;
                if program.is_empty() || self.tesseract.languages.is_empty() {
                    Status::BadSettings
                } else if find_program(program, env::var_os("PATH").as_deref()).is_none() {
                    Status::ProgramMissing
                } else {
                    Status::NotBuilt
                }
            }
            Processor::Remote if self.remote.is_usable() => Status::NotBuilt,
            Processor::Remote => Status::BadSettings,
        }
    }
}

/// Finds a program by name, or by its absolute path.
fn find_program(name: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let runs = |file: &PathBuf| {
        let found = file.metadata();
        found.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if Path::new(name).is_absolute() {
        return Some(PathBuf::from(name)).filter(runs);
    }
    // Relative paths would depend on where Kommissar was started.
    if name.contains('/') {
        return None;
    }
    let folders = path.into_iter().flat_map(env::split_paths);
    folders
        .filter(|f| f.is_absolute())
        .map(|f| f.join(name))
        .find(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_is_off_until_someone_chooses() {
        let mut ocr = Ocr::default();
        assert!(ocr.connect().is_none() && ocr.status() == Status::Off);
        let picture = Picture {
            page: 1,
            width: 1,
            height: 1,
            pixels: vec![0; 3],
        };
        for processor in [Processor::Internal, Processor::Tesseract, Processor::Remote] {
            ocr.processor = processor;
            let answer = ocr.connect().unwrap().recognise(&picture);
            assert_eq!(answer, Err(Failure::NotBuilt));
        }
    }

    #[test]
    fn programs_are_found_in_absolute_folders_only() {
        let path = std::ffi::OsStr::new("relative:/nonexistent:/bin");
        assert_eq!(find_program("sh", Some(path)), Some("/bin/sh".into()));
        assert_eq!(find_program("/bin/sh", None), Some("/bin/sh".into()));
        for name in ["no-such-program", "bin/sh", "/bin", "/etc/passwd"] {
            assert_eq!(find_program(name, Some(path)), None, "{name}");
        }
        let mut ocr = Ocr {
            processor: Processor::Tesseract,
            ..Ocr::default()
        };
        ocr.tesseract.program = "/nonexistent/tesseract".into();
        assert_eq!(ocr.status(), Status::ProgramMissing);
        ocr.tesseract.program = "/bin/sh".into();
        assert_eq!(ocr.status(), Status::NotBuilt);
        ocr.tesseract.languages.clear();
        assert_eq!(ocr.status(), Status::BadSettings);
    }
}
