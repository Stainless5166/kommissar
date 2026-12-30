//! PDF redaction.
//!
//! The output is a newly built document that takes over only what is known to
//! be needed, so anything unexpected in the input is left behind:
//!
//! 1. [`normalize`] reads every page into a tree of drawing instructions.
//! 2. [`analyse`] draws a copy in which each instruction is tagged, to learn
//!    which characters each one produces, and where.
//! 3. [`matching`] and [`edit`] decide what to remove.
//! 4. [`assemble`] writes the new document.
//! 5. [`verify`] reads the result back.
//!
//! Whenever two views of a page disagree, the page is refused or, on request,
//! replaced by a picture.

mod analyse;
mod assemble;
mod edit;
mod flatten;
mod matching;
mod normalize;
mod passages;
mod verify;

use std::collections::HashSet;

use kommissar_model::{Contents, Job, Leftovers, NotChecked, Obstacle, Refusal, Report};

use analyse::{Glyph, PageView};
use assemble::{Output, PageOutput};
use normalize::Source;

pub(crate) type Result<T> = std::result::Result<T, Refusal>;

/// Why a single page could not be handled, before its number is attached.
pub(crate) type PageResult<T> = std::result::Result<T, Obstacle>;

/// Largest accepted file.
pub const MAX_FILE: usize = 512 * 1024 * 1024;

/// Removes what `job` describes and returns the new file.
///
/// # Errors
/// Returns why the document was refused. No partial result is ever returned.
pub fn redact(input: &[u8], job: &Job) -> Result<(Vec<u8>, Report)> {
    let terms = matching::Terms::new(job.texts())?;
    if terms.is_empty() && job.areas.is_empty() {
        return Err(Refusal::BadJob);
    }
    let source = Source::load(input)?;
    let original = analyse::Reader::new(input)?;
    let count = source.page_count();
    if original.page_count() != count {
        return Err(Refusal::Damaged);
    }
    check_areas(job, count)?;

    let mut report = Report {
        pages: number(count),
        term_matches: vec![0; job.texts().count()],
        dropped: source.dropped(),
        ..Report::default()
    };

    // No images need decoding to look at the text.
    let none = HashSet::new();

    // Read every page and draw the tagged copy.
    let trees: Vec<_> = (0..count).map(|i| source.page(i)).collect();
    let tagged = Output::tagged(&source, &trees)?;
    let reader = analyse::Reader::new(&tagged.bytes)?;

    let mut outputs = Vec::with_capacity(count);
    let mut expected: Vec<Option<Vec<Glyph>>> = Vec::with_capacity(count);
    for (index, tree) in trees.iter().enumerate() {
        let page = number(index + 1);
        let areas = analyse::areas_on(job, page);
        let edited = tree.as_ref().map_err(|e| *e).and_then(|tree| {
            if !areas.is_empty() && tree.has_pattern_or_mask {
                return Err(Obstacle::PatternOrMask);
            }
            let view = reader.page(index, &none);
            // Without layers, both libraries must see the same content.
            if !source.has_layers() && !view.same_content(&original.page(index, &none)) {
                return Err(Obstacle::Text);
            }
            edit::page(tree, &tagged.tags, &reader, index, &view, &terms, &areas).map(|e| (e, view))
        });
        match edited {
            Ok((edits, view)) => {
                note_unchecked(&mut report.not_checked, page, &view);
                if tree.as_ref().is_ok_and(|t| t.has_undrawn) {
                    report.pages_with_missing_content.push(page);
                }
                add(&mut report.term_matches, &edits.term_matches);
                report.characters += number(edits.removed.iter().filter(|r| **r).count());
                report.images_erased += edits.images_erased;
                report.artwork_removed += edits.artwork_removed;
                let kept = view.glyphs.into_iter().zip(&edits.removed);
                expected.push(Some(
                    kept.filter(|(_, removed)| !**removed)
                        .map(|(g, _)| g)
                        .collect(),
                ));
                outputs.push(PageOutput::Edited(edits));
            }
            Err(_) if job.flatten => {
                let view = original.page(index, &none);
                note_unchecked(&mut report.not_checked, page, &view);
                let picture = flatten::page(&original, index, &view, &terms, &areas)
                    .map_err(|reason| Refusal::Page { page, reason })?;
                add(&mut report.term_matches, &picture.term_matches);
                report.flattened.push(page);
                expected.push(None);
                outputs.push(PageOutput::Picture(picture));
            }
            Err(reason) => return Err(Refusal::Page { page, reason }),
        }
    }

    report.found_matches = report.term_matches.split_off(job.terms.len());
    if report.found_matches.contains(&0) {
        return Err(Refusal::FindingMissing);
    }

    let bytes = assemble::finished(&source, &trees, outputs)?;

    // Whatever was not removed must be exactly where it was.
    let result = analyse::Reader::new(&bytes)?;
    if result.page_count() != count {
        return Err(Refusal::NotClean);
    }
    for (index, expected) in expected.iter().enumerate() {
        let view = result.page(index, &none);
        let unchanged = match expected {
            Some(glyphs) => analyse::same_glyphs(glyphs, &view.glyphs),
            None => view.glyphs.is_empty(),
        };
        if !unchanged {
            return Err(Refusal::NotClean);
        }
    }
    if !verify::check(&bytes, job)?.is_clean() {
        return Err(Refusal::NotClean);
    }
    Ok((bytes, report))
}

/// Returns the text of a document and what else a scan needs to know about it.
///
/// Reads the pages in the same way as [`redact`], so that whatever is found in
/// a passage can also be removed. Parts that redaction always drops, such as
/// metadata, are only returned as hints.
///
/// # Errors
/// Returns why the document could not be read.
pub fn contents(input: &[u8]) -> Result<Contents> {
    passages::read(input)
}

/// Searches a document for anything `job` says should not be there.
///
/// # Errors
/// Returns why the document could not be searched.
pub fn verify(input: &[u8], job: &Job) -> Result<Leftovers> {
    verify::check(input, job)
}

fn check_areas(job: &Job, pages: usize) -> Result<()> {
    let valid = job.areas.iter().all(|a| {
        a.page >= 1
            && a.page as usize <= pages
            && [a.x0, a.y0, a.x1, a.y1].iter().all(|v| v.is_finite())
            && a.x0 < a.x1
            && a.y0 < a.y1
    });
    if valid { Ok(()) } else { Err(Refusal::BadJob) }
}

pub(crate) fn note_unchecked(not_checked: &mut NotChecked, page: u32, view: &PageView) {
    if view.images > 0 {
        not_checked.pages_with_images.push(page);
    }
    if view.has_unreadable_text() {
        not_checked.pages_with_unreadable_text.push(page);
    }
}

fn add(totals: &mut [u32], more: &[u32]) {
    for (total, n) in totals.iter_mut().zip(more) {
        *total += n;
    }
}

pub(crate) fn number(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
