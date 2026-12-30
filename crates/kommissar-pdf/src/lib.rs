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
mod hidden;
mod matching;
mod normalize;
mod passages;
mod verify;

use std::cell::RefCell;
use std::collections::HashSet;

use kommissar_model::{
    Contents, Job, Leftovers, NotChecked, Obstacle, Occurrences, PageSize, Position, Refusal,
    Rendered, Report, Selection, Target,
};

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
    let terms = matching::Terms::of(job)?;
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

    let mut present = vec![0; job.texts().count()];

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
            edit::page(
                tree,
                &tagged.tags,
                &reader,
                index,
                &view,
                &terms,
                &areas,
                job.hidden_text,
            )
            .map(|e| (e, view))
        });
        match edited {
            Ok((edits, view)) => {
                note_unchecked(&mut report.not_checked, page, &view);
                if tree.as_ref().is_ok_and(|t| t.has_undrawn) {
                    report.pages_with_missing_content.push(page);
                }
                add(&mut report.term_matches, &edits.term_matches);
                add(&mut present, &edits.terms_present);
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
                add(&mut present, &picture.terms_present);
                report.flattened.push(page);
                expected.push(None);
                outputs.push(PageOutput::Picture(picture));
            }
            Err(reason) => return Err(Refusal::Page { page, reason }),
        }
    }

    report.found_matches = report.term_matches.split_off(job.terms.len());
    let wanted = |target: &Target| number(target.places.len().max(1));
    let mut found = job.found.iter().zip(&present[job.terms.len()..]);
    if found.any(|(target, present)| *present < wanted(target)) {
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
/// metadata, are returned as hidden parts.
///
/// # Errors
/// Returns why the document could not be read.
pub fn contents(input: &[u8]) -> Result<Contents> {
    passages::read(input)
}

/// A document that is open for display.
pub struct Viewer {
    reader: analyse::Reader,
    /// The characters of the last page with a selection, by its index. A
    /// selection follows the mouse, so the same page is needed many times.
    last: RefCell<Option<(usize, Vec<Glyph>)>>,
}

impl Viewer {
    /// Opens a document.
    ///
    /// # Errors
    /// Returns why the document could not be read.
    pub fn new(input: &[u8]) -> Result<Self> {
        Ok(Self {
            reader: analyse::Reader::new(input)?,
            last: RefCell::new(None),
        })
    }

    /// The size of every page.
    #[must_use]
    pub fn sizes(&self) -> Vec<PageSize> {
        let pages = self.reader.pdf.pages().iter();
        let sizes = pages.map(|p| p.render_dimensions());
        let size = |(width, height): (f32, f32)| PageSize {
            width: width.into(),
            height: height.into(),
        };
        sizes.map(size).collect()
    }

    /// Finds a text, in the same way as [`redact`] does.
    ///
    /// # Errors
    /// Fails if the text has no letters or digits.
    pub fn find(&self, text: &str) -> Result<Occurrences> {
        let terms = matching::Terms::new([(&Target::from(text), false)])?;
        if terms.is_empty() {
            return Err(Refusal::BadJob);
        }
        let mut found = Occurrences::default();
        for index in 0..self.reader.page_count() {
            let glyphs = self.reader.page(index, &HashSet::new()).glyphs;
            let page = number(index + 1);
            for occurrence in terms.occurrences_of_first(page, &glyphs) {
                let passage = passages::passage(page, &glyphs, &occurrence);
                found.places.push(passage.locate(&(0..passage.text.len())));
            }
        }
        Ok(found)
    }

    /// The text between two points of a page. Page numbers start at 1.
    ///
    /// # Errors
    /// Fails if there is no such page.
    pub fn select(&self, page: u32, from: Position, to: Position) -> Result<Selection> {
        let index = (page as usize).wrapping_sub(1);
        if index >= self.reader.page_count() {
            return Err(Refusal::BadJob);
        }
        let mut last = self.last.borrow_mut();
        if last.as_ref().is_none_or(|(of, _)| *of != index) {
            *last = Some((index, self.reader.page(index, &HashSet::new()).glyphs));
        }
        let glyphs = last.as_ref().map_or(&[][..], |(_, glyphs)| glyphs);
        Ok(passages::between(page, glyphs, from, to))
    }

    /// Draws a page, `width` pixels wide, on white. Page numbers start at 1.
    ///
    /// # Errors
    /// Fails if there is no such page, or it has no usable size.
    pub fn render(&self, page: u32, width: u32) -> Result<(Rendered, Vec<u8>)> {
        flatten::render(&self.reader, page, width)
    }
}

impl std::fmt::Debug for Viewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Viewer")
    }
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
