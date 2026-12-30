//! Compares a redacted PDF with the result MuPDF gives for the same terms.
//!
//! MuPDF is only ever run as the external `mutool` program. It is not linked,
//! bundled or downloaded.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

const REDACT_JS: &str = include_str!("redact.js");
const DPI: f64 = 144.0;
/// Points added around each redacted area before pixels are compared, so that
/// differences in box style or glyph overhang are not reported.
const MARGIN: f64 = 3.0;
/// Grey-level difference below which two pixels count as equal.
const PIXEL_TOLERANCE: u8 = 48;
/// Differing pixels allowed per page, to absorb antialiasing noise.
const MAX_PIXELS: usize = 20;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Default)]
pub struct Report {
    /// Problems with the candidate. Empty means it is compatible.
    pub failures: Vec<String>,
    /// Observations that do not affect the result.
    pub notes: Vec<String>,
}

struct Page {
    text: String,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

struct Area {
    page: usize,
    rect: [f64; 4],
}

/// Redacts `terms` from `original` with MuPDF and compares `candidate` to it.
pub fn compare(original: &Path, candidate: &Path, terms: &[String]) -> Result<Report> {
    if terms.is_empty() || terms.iter().any(|t| squash(t).is_empty()) {
        return Err("at least one term is needed, and none may be blank".into());
    }
    let dir = TempDir::new()?;
    let mut report = Report::default();

    let reference = dir.0.join("reference.pdf");
    let areas = redact(original, &reference, terms, &dir.0)?;
    if areas.is_empty() {
        return Err("MuPDF found none of the terms in the original".into());
    }

    let (want, _) = load(&reference, &dir.0, "reference")?;
    let (got, warnings) = load(candidate, &dir.0, "candidate")?;
    if warnings.contains("repair") {
        report
            .failures
            .push("MuPDF had to repair the candidate file".into());
    }

    // Leaks are judged on the candidate alone, because MuPDF's redaction can
    // itself leave text behind, for example in form fields.
    for term in terms {
        let needle = squash(term);
        for (i, page) in got.iter().enumerate() {
            if squash(&page.text).contains(&needle) {
                report
                    .failures
                    .push(format!("page {}: {term:?} is still readable", i + 1));
            }
        }
        if want.iter().any(|p| squash(&p.text).contains(&needle)) {
            report
                .notes
                .push(format!("MuPDF's own redaction left {term:?} readable"));
        }
    }

    if want.len() != got.len() {
        report.failures.push(format!(
            "page count is {}, expected {}",
            got.len(),
            want.len()
        ));
        return Ok(report);
    }

    for (i, (want, got)) in want.iter().zip(&got).enumerate() {
        let n = i + 1;
        let (missing, extra) = word_difference(&want.text, &got.text, terms);
        if !missing.is_empty() {
            report
                .failures
                .push(format!("page {n}: text lost: {}", missing.join(" ")));
        }
        if !extra.is_empty() {
            report.failures.push(format!(
                "page {n}: text MuPDF removed but candidate kept: {}",
                extra.join(" ")
            ));
        }
        if (want.width, want.height) != (got.width, got.height) {
            report.failures.push(format!("page {n}: page size changed"));
            continue;
        }
        let changed = pixel_difference(want, got, areas.iter().filter(|a| a.page == n));
        if changed > MAX_PIXELS {
            report.failures.push(format!(
                "page {n}: {changed} pixels differ outside the redacted areas"
            ));
        }
    }
    Ok(report)
}

/// Lower-cases and drops whitespace, so text split across lines still matches.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Words in `want` but not `got`, and the reverse. Words belonging to the
/// redacted terms are ignored, as leaks are reported separately.
fn word_difference(want: &str, got: &str, terms: &[String]) -> (Vec<String>, Vec<String>) {
    let ignored: Vec<&str> = terms.iter().flat_map(|t| t.split_whitespace()).collect();
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for word in want.split_whitespace() {
        *counts.entry(word).or_default() += 1;
    }
    for word in got.split_whitespace() {
        *counts.entry(word).or_default() -= 1;
    }
    counts.retain(|word, n| *n != 0 && !ignored.iter().any(|i| i.eq_ignore_ascii_case(word)));
    let pick = |sign: i64| {
        counts
            .iter()
            .filter(|(_, n)| n.signum() == sign)
            .map(|(w, _)| w.to_string())
            .collect()
    };
    (pick(1), pick(-1))
}

fn pixel_difference<'a>(want: &Page, got: &Page, areas: impl Iterator<Item = &'a Area>) -> usize {
    let scale = DPI / 72.0;
    let masks: Vec<[f64; 4]> = areas
        .map(|a| {
            let [x0, y0, x1, y1] = a.rect;
            [x0 - MARGIN, y0 - MARGIN, x1 + MARGIN, y1 + MARGIN].map(|v| v * scale)
        })
        .collect();
    want.pixels
        .iter()
        .zip(&got.pixels)
        .enumerate()
        .filter(|(i, (a, b))| {
            let (x, y) = ((i % want.width) as f64, (i / want.width) as f64);
            a.abs_diff(**b) > PIXEL_TOLERANCE
                && !masks
                    .iter()
                    .any(|m| x >= m[0] && y >= m[1] && x <= m[2] && y <= m[3])
        })
        .count()
}

fn redact(input: &Path, output: &Path, terms: &[String], dir: &Path) -> Result<Vec<Area>> {
    let script = dir.join("redact.js");
    fs::write(&script, REDACT_JS).map_err(|e| e.to_string())?;
    let out = mutool(
        Command::new("mutool")
            .arg("run")
            .arg(&script)
            .arg(input)
            .arg(output)
            .args(terms),
    )?;
    if !output.exists() {
        return Err(format!(
            "MuPDF could not redact {}: {}",
            input.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| {
            let v: Vec<f64> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            match v[..] {
                [page, x0, y0, x1, y1] => Ok(Area {
                    page: page as usize,
                    rect: [x0, y0, x1, y1],
                }),
                _ => Err(format!("unexpected output from mutool: {line}")),
            }
        })
        .collect()
}

/// Reads text and rendered pixels for every page, plus any warnings.
fn load(pdf: &Path, dir: &Path, name: &str) -> Result<(Vec<Page>, String)> {
    let text_file = dir.join(format!("{name}.txt"));
    let images = dir.join(format!("{name}-%d.pgm"));
    let out = mutool(
        Command::new("mutool")
            .args(["draw", "-F", "txt", "-o"])
            .arg(&text_file)
            .arg(pdf),
    )?;
    mutool(
        Command::new("mutool")
            .args(["draw", "-q", "-F", "pgm", "-r", &DPI.to_string(), "-o"])
            .arg(&images)
            .arg(pdf),
    )?;

    let text = fs::read(&text_file).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&text);
    // mutool ends each page with a form feed.
    let mut texts = text.split('\u{c}');
    let mut pages = Vec::new();
    loop {
        let file = dir.join(format!("{name}-{}.pgm", pages.len() + 1));
        if !file.exists() {
            break;
        }
        let (width, height, pixels) = read_pgm(&fs::read(&file).map_err(|e| e.to_string())?)
            .ok_or_else(|| format!("unreadable image from mutool: {}", file.display()))?;
        let text = texts
            .next()
            .ok_or("mutool returned fewer pages of text than images")?
            .to_string();
        pages.push(Page {
            text,
            width,
            height,
            pixels,
        });
    }
    if pages.is_empty() {
        return Err(format!("no pages in {}", pdf.display()));
    }
    Ok((pages, String::from_utf8_lossy(&out.stderr).into_owned()))
}

/// Parses a binary (P5) greyscale image.
fn read_pgm(data: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut at = 0;
    let mut field = || {
        loop {
            while data.get(at)?.is_ascii_whitespace() {
                at += 1;
            }
            if data[at] != b'#' {
                break;
            }
            while *data.get(at)? != b'\n' {
                at += 1;
            }
        }
        let start = at;
        while !data.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        std::str::from_utf8(&data[start..at]).ok()
    };
    if field()? != "P5" {
        return None;
    }
    let (width, height) = (field()?.parse().ok()?, field()?.parse().ok()?);
    if field()? != "255" {
        return None;
    }
    let pixels = data.get(at + 1..)?.to_vec();
    (width > 0 && pixels.len() == width * height).then_some((width, height, pixels))
}

fn mutool(command: &mut Command) -> Result<Output> {
    let out = command.output().map_err(|e| {
        format!("could not run mutool ({e}); install your distribution's MuPDF tools package")
    })?;
    if out.status.success() {
        Ok(out)
    } else {
        Err(format!(
            "mutool failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("mupdf-compare-{}-{id}", std::process::id()));
        fs::create_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
