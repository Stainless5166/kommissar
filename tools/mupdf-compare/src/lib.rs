//! Compares a redacted PDF with its original, both read by MuPDF.
//!
//! The original decides what should still be there: every character that is not
//! part of a term, in the same place, and every pixel around the terms. MuPDF's
//! own redaction is a second opinion. It is no reference, because it also
//! removes characters next to a match and misses some matches.
//!
//! MuPDF is only ever run as the external `mutool` program. It is not linked,
//! bundled or downloaded.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const READ_JS: &str = include_str!("read.js");
const REDACT_JS: &str = include_str!("redact.js");
const DPI: f64 = 144.0;
/// How far a character may be from where it was, in points.
const MAX_SHIFT: f64 = 0.5;
/// Added around each redacted character before pixels are compared, as a part of
/// its height. Programs do not agree on how tall the box of a character is.
const MARGIN: f64 = 0.4;
/// The same in points, for small characters.
const MIN_MARGIN: f64 = 3.0;
/// Pixels that are averaged in each direction for pages that were turned into a
/// picture, because every edge is slightly softer there.
const BLOCK: usize = 4;
/// Grey-level difference below which two pixels count as equal.
const PIXEL_TOLERANCE: u8 = 48;
/// The same for pages that were turned into a picture, where thin lines are
/// lighter.
const PICTURE_TOLERANCE: u8 = 80;
/// Differing pixels allowed per page, to absorb antialiasing noise.
const MAX_PIXELS: usize = 40;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Default)]
pub struct Report {
    /// Problems with the candidate. Empty means it is compatible.
    pub failures: Vec<String>,
    /// Observations that do not affect the result.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
struct Character {
    text: char,
    origin: [f64; 2],
    area: [f64; 4],
}

struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

/// What is drawn on a page.
struct Layer {
    /// In the order MuPDF puts them, without spaces.
    characters: Vec<Character>,
    picture: Picture,
}

struct Page {
    /// With annotations and form fields.
    all: Layer,
    /// Only the page itself.
    content: Layer,
}

/// Redacts `terms` from `original` with MuPDF and compares `candidate` to both.
pub fn compare(original: &Path, candidate: &Path, terms: &[String]) -> Result<Report> {
    let needles: Vec<Vec<char>> = terms.iter().map(|t| squash(t)).collect();
    if needles.is_empty() || needles.iter().any(Vec::is_empty) {
        return Err("at least one term is needed, and none may be blank".into());
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut report = Report::default();

    let reference = dir.path().join("reference.pdf");
    let matches = redact(original, &reference, terms, dir.path())?;
    let (before, _) = load(original, dir.path(), "original")?;
    let (after, warnings) = load(candidate, dir.path(), "candidate")?;
    let (second, _) = load(&reference, dir.path(), "reference")?;
    let found = |page: &Page| in_terms(&page.all.characters, &needles);
    if matches == 0 && !before.iter().any(|p| found(p).contains(&true)) {
        return Err("MuPDF found none of the terms in the original".into());
    }
    if warnings.contains("repair") {
        let text = "MuPDF had to repair the candidate file";
        report.failures.push(text.into());
    }
    if before.len() != after.len() {
        report.failures.push(format!(
            "page count is {}, expected {}",
            after.len(),
            before.len()
        ));
    }
    for (i, page) in after.iter().enumerate() {
        for (term, needle) in terms.iter().zip(&needles) {
            let needle = std::slice::from_ref(needle);
            if in_terms(&page.all.characters, needle).contains(&true) {
                let text = format!("page {}: {term:?} is still readable", i + 1);
                report.failures.push(text);
            }
        }
    }
    for (i, (before, after)) in before.iter().zip(&after).enumerate() {
        compare_page(i + 1, before, after, &found(before), &mut report);
    }

    // What the two redactions do differently.
    let left = second.iter().filter(|p| found(p).contains(&true)).count();
    if left > 0 {
        let text = format!("MuPDF's own redaction left terms readable on {left} page(s)");
        report.notes.push(text);
    }
    let too_much: usize = (before.iter().zip(&second))
        .map(|(before, second)| {
            let lost = missing(&before.all.characters, &second.all.characters);
            let matched = found(before);
            lost.iter().filter(|i| !matched[**i]).count()
        })
        .sum();
    if too_much > 0 {
        let text = format!("MuPDF's own redaction removed {too_much} character(s) next to terms");
        report.notes.push(text);
    }
    Ok(report)
}

fn compare_page(n: usize, before: &Page, after: &Page, matched: &[bool], report: &mut Report) {
    let (old, new) = (&before.all, &after.all);
    let same_size = |a: &Picture, b: &Picture| (a.width, a.height) == (b.width, b.height);
    if !same_size(&old.picture, &new.picture) {
        report.failures.push(format!("page {n}: page size changed"));
        return;
    }

    let is_picture = new.characters.is_empty() && matched.contains(&false);
    if is_picture {
        let text = format!("page {n}: was turned into a picture");
        report.notes.push(text);
    } else {
        let lost = missing(&old.characters, &new.characters);
        // Notes and fields that only a viewer draws are left out on purpose.
        let own = |c: &Character| {
            !missing(std::slice::from_ref(c), &before.content.characters).is_empty()
        };
        let (extra, lost): (Vec<usize>, Vec<usize>) = (lost.into_iter())
            .filter(|i| !matched[*i])
            .partition(|i| own(&old.characters[*i]));
        if !lost.is_empty() {
            let text = quote(&old.characters, &lost);
            report
                .failures
                .push(format!("page {n}: text lost or moved: {text}"));
        }
        if !extra.is_empty() {
            let text = quote(&old.characters, &extra);
            report
                .notes
                .push(format!("page {n}: text of annotations left out: {text}"));
        }
    }
    let added = missing(&new.characters, &old.characters);
    if !added.is_empty() {
        let text = quote(&new.characters, &added);
        report
            .failures
            .push(format!("page {n}: text that was not there: {text}"));
    }

    let scale = DPI / 72.0;
    let masks: Vec<[f64; 4]> = (old.characters.iter().zip(matched))
        .filter(|(_, matched)| **matched)
        .map(|(c, _)| {
            let [x0, y0, x1, y1] = c.area;
            let margin = MIN_MARGIN.max(MARGIN * (y1 - y0));
            [x0 - margin, y0 - margin, x1 + margin, y1 + margin].map(|v| v * scale)
        })
        .collect();
    let (block, tolerance) = if is_picture {
        (BLOCK, PICTURE_TOLERANCE)
    } else {
        (1, PIXEL_TOLERANCE)
    };
    let with = differences(&old.picture, &new.picture, (block, tolerance), &masks);
    let without = differences(
        &before.content.picture,
        &new.picture,
        (block, tolerance),
        &masks,
    );
    let changed = (with.iter().zip(&without))
        .filter(|(a, b)| **a && **b)
        .count();
    if changed > MAX_PIXELS {
        // Where to look, in points from the top left.
        let mut places = (0..with.len()).filter(|i| with[*i] && without[*i]);
        let middle = places.nth(changed / 2).unwrap_or_default();
        let columns = old.picture.width / block;
        let [x, y] = [middle % columns, middle / columns].map(|v| (v * block) as f64 / scale);
        report.failures.push(format!(
            "page {n}: {changed} pixels differ outside the redacted text, such as at {x:.0},{y:.0}"
        ));
    }
    let annotations = (with.iter().zip(&without))
        .filter(|(a, b)| **a && !**b)
        .count();
    if annotations > MAX_PIXELS {
        report.notes.push(format!(
            "page {n}: {annotations} pixels of annotations left out"
        ));
    }
}

/// The word of five or more letters that occurs most often in a file.
pub fn common_word(pdf: &Path) -> Result<Option<String>> {
    let out = mutool(
        Command::new("mutool")
            .args(["draw", "-q", "-F", "txt"])
            .arg(pdf),
    )?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let words = text.split(|c: char| !c.is_ascii_alphabetic());
    for word in words.filter(|w| w.len() >= 5) {
        *counts.entry(word).or_default() += 1;
    }
    let common = counts.into_iter().max_by_key(|(word, n)| (*n, *word));
    Ok(common.map(|(word, _)| word.into()))
}

/// Lower-cases and drops whitespace, so text split across lines still matches.
fn squash(s: &str) -> Vec<char> {
    let visible = s.chars().filter(|c| !c.is_whitespace());
    visible.flat_map(char::to_lowercase).collect()
}

/// For each character, whether it is part of a term.
fn in_terms(characters: &[Character], needles: &[Vec<char>]) -> Vec<bool> {
    let mut text = Vec::new();
    let mut owners = Vec::new();
    for (i, c) in characters.iter().enumerate() {
        for lower in c.text.to_lowercase() {
            text.push(lower);
            owners.push(i);
        }
    }
    let mut matched = vec![false; characters.len()];
    for needle in needles {
        for (start, window) in text.windows(needle.len()).enumerate() {
            if window == needle {
                for owner in &owners[start..start + needle.len()] {
                    matched[*owner] = true;
                }
            }
        }
    }
    matched
}

/// Index of every character that has no equal in the same place in `there`.
fn missing(characters: &[Character], there: &[Character]) -> Vec<usize> {
    #[allow(clippy::cast_possible_truncation)]
    let cell = |c: &Character| c.origin.map(|v| v.floor() as i64);
    let mut places: HashMap<[i64; 2], Vec<&Character>> = HashMap::new();
    for c in there {
        places.entry(cell(c)).or_default().push(c);
    }
    let is_there = |c: &Character| {
        let [x, y] = cell(c);
        (x - 1..=x + 1)
            .flat_map(|x| (y - 1..=y + 1).map(move |y| [x, y]))
            .filter_map(|cell| places.get(&cell))
            .flatten()
            .any(|other| {
                let near = |i: usize| (c.origin[i] - other.origin[i]).abs() <= MAX_SHIFT;
                c.text == other.text && near(0) && near(1)
            })
    };
    (0..characters.len())
        .filter(|i| !is_there(&characters[*i]))
        .collect()
}

fn quote(characters: &[Character], indices: &[usize]) -> String {
    let text = indices.iter().take(40).map(|i| characters[*i].text);
    format!("{:?} ({})", text.collect::<String>(), indices.len())
}

/// For each block of pixels, whether it differs and is outside the masks.
///
/// Renderers place characters in steps smaller than a pixel, so a block only
/// differs if it is outside the range of the blocks around it in the other
/// picture, in either direction.
fn differences(
    old: &Picture,
    new: &Picture,
    (block, tolerance): (usize, u8),
    masks: &[[f64; 4]],
) -> Vec<bool> {
    let (old, new) = (old.shrink(block), new.shrink(block));
    let mut different = Vec::with_capacity(old.pixels.len());
    for y in 0..old.height {
        for x in 0..old.width {
            let (before, after) = (old.at(x, y), new.at(x, y));
            let differs = before.abs_diff(after) > tolerance
                && (!old.has_near(x, y, after, tolerance)
                    || !new.has_near(x, y, before, tolerance));
            // A block is masked if any part of it is.
            let [left, top] = [x, y].map(|v| (v * block) as f64);
            let size = (block - 1) as f64;
            let masked = |m: &[f64; 4]| {
                left + size >= m[0] && top + size >= m[1] && left <= m[2] && top <= m[3]
            };
            different.push(differs && !masks.iter().any(masked));
        }
    }
    different
}

impl Picture {
    fn at(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x]
    }

    /// Averages every block of pixels.
    fn shrink(&self, block: usize) -> Self {
        let (width, height) = (self.width / block, self.height / block);
        let average = |i: usize| {
            let (x, y) = (i % width * block, i / width * block);
            let pixels = (0..block * block).map(|i| self.at(x + i % block, y + i / block));
            let sum: usize = pixels.map(usize::from).sum();
            u8::try_from(sum / (block * block)).unwrap_or(u8::MAX)
        };
        Self {
            width,
            height,
            pixels: (0..width * height).map(average).collect(),
        }
    }

    /// Whether a grey level is within the range of a pixel and those around it.
    fn has_near(&self, x: usize, y: usize, level: u8, tolerance: u8) -> bool {
        let rows = y.saturating_sub(1)..=(y + 1).min(self.height - 1);
        let columns = x.saturating_sub(1)..=(x + 1).min(self.width - 1);
        let around = rows.flat_map(|y| columns.clone().map(move |x| self.at(x, y)));
        let (low, high) = around.fold((u8::MAX, 0), |(l, h), v| (l.min(v), h.max(v)));
        level.saturating_add(tolerance) >= low && level <= high.saturating_add(tolerance)
    }
}

/// Redacts with MuPDF and returns the number of matches.
fn redact(input: &Path, output: &Path, terms: &[String], dir: &Path) -> Result<usize> {
    let script = dir.join("redact.js");
    fs::write(&script, REDACT_JS).map_err(|e| e.to_string())?;
    let mut command = Command::new("mutool");
    command.arg("run").arg(&script).arg(input).arg(output);
    let out = mutool(command.args(terms))?;
    let matches = String::from_utf8_lossy(&out.stdout).trim().parse();
    matches.map_err(|_| {
        let error = String::from_utf8_lossy(&out.stderr);
        format!(
            "MuPDF could not redact {}: {}",
            input.display(),
            error.trim()
        )
    })
}

/// Reads every page, and returns the warnings as well.
fn load(pdf: &Path, dir: &Path, name: &str) -> Result<(Vec<Page>, String)> {
    let script = dir.join("read.js");
    fs::write(&script, READ_JS).map_err(|e| e.to_string())?;
    let prefix = dir.join(name);
    let mut command = Command::new("mutool");
    command.arg("run").arg(&script).arg(pdf).arg(&prefix);
    let out = mutool(command.arg(DPI.to_string()))?;

    let unexpected = |line: &str| format!("unexpected output from mutool: {line}");
    let mut layers: Vec<Layer> = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(page) = line.strip_prefix("page ") {
            let file = dir.join(format!("{name}-{}.pgm", page.replace(' ', "-")));
            let image = fs::read(&file).ok();
            let picture = image.as_deref().and_then(read_pgm);
            layers.push(Layer {
                characters: vec![],
                picture: picture.ok_or_else(|| unexpected(line))?,
            });
            continue;
        }
        let numbers: Vec<f64> = line.split(' ').filter_map(|w| w.parse().ok()).collect();
        let [code, x, y, x0, y0, x1, y1] = numbers[..] else {
            return Err(unexpected(line));
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let text = char::from_u32(code as u32).unwrap_or('\u{fffd}');
        let layer = layers.last_mut().ok_or_else(|| unexpected(line))?;
        if !text.is_whitespace() {
            layer.characters.push(Character {
                text,
                origin: [x, y],
                area: [x0, y0, x1, y1],
            });
        }
    }
    let errors = String::from_utf8_lossy(&out.stderr).into_owned();
    if layers.is_empty() {
        return Err(format!("no pages in {}: {}", pdf.display(), errors.trim()));
    }
    let mut layers = layers.into_iter();
    let mut pages = Vec::new();
    while let (Some(all), Some(content)) = (layers.next(), layers.next()) {
        pages.push(Page { all, content });
    }
    Ok((pages, errors))
}

/// Parses a binary (P5) greyscale image.
fn read_pgm(data: &[u8]) -> Option<Picture> {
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
    (width > 0 && pixels.len() == width * height).then_some(Picture {
        width,
        height,
        pixels,
    })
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
