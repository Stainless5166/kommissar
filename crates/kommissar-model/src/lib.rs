//! What callers ask the engine to do, and what it answers.
//!
//! The way of a document through these types:
//!
//! 1. A format crate turns it into [`Contents`]: text, hidden parts, and
//!    which pages need the slow stages.
//! 2. Detectors search the text, and [`Passage::locate`] maps what they find
//!    back to the page. The result is a [`Scan`] with [`Finding`]s.
//! 3. The user accepts findings, whose texts become [`Job::found`], and adds
//!    terms and areas by hand.
//! 4. The format crate carries out the [`Job`] and returns a [`Report`].
//! 5. Two [`Reviews`] of the finished file tell the user what to look at.
//!
//! Only a [`Scan`] contains text from the document, because the user has to see
//! it. It must never be logged.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// What to remove from a document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Text to remove wherever it appears. Case, accents, spacing, hyphens and
    /// line breaks are ignored, and parts of longer words match too.
    #[serde(default)]
    pub terms: Vec<Target>,
    /// Texts of accepted findings. Removed in the same way as terms, but the
    /// job is refused if one of them is not there: the scan was then of a
    /// different document, or read it differently.
    #[serde(default)]
    pub found: Vec<Target>,
    /// Texts that stay, such as findings the user unticked.
    ///
    /// They protect every shorter text inside them: with an email address in
    /// here, a name to remove stays where it is part of the address. A choice
    /// for single places beats one for the whole document. In all other cases
    /// of doubt, and under [`Job::areas`], removal wins.
    #[serde(default)]
    pub keep: Vec<Target>,
    /// Areas to erase.
    #[serde(default)]
    pub areas: Vec<Area>,
    /// Remove text that is drawn but cannot be seen. See [`HiddenPart::optional`].
    #[serde(default)]
    pub hidden_text: bool,
    /// Replace pages that cannot be rewritten safely with a picture, instead
    /// of refusing the document.
    #[serde(default)]
    pub flatten: bool,
}

impl Job {
    /// Whether the job names nothing to remove. Hidden parts go in any case.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.texts().next().is_none() && self.areas.is_empty() && !self.hidden_text
    }

    /// Every text to remove: the terms, then the accepted findings.
    pub fn texts(&self) -> impl Iterator<Item = &Target> {
        self.terms.iter().chain(&self.found)
    }
}

/// A text, and which part of it a job is about.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Target {
    /// The text.
    pub text: String,
    /// One area for each single occurrence that is meant, or empty for all.
    #[serde(default)]
    pub places: Vec<Area>,
    /// Characters of the text that stay when the rest is removed, such as the
    /// initial of a last name. Counted from 0.
    #[serde(default)]
    pub kept_characters: Vec<u32>,
}

impl<T: Into<String>> From<T> for Target {
    fn from(text: T) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// A rectangle on a page as it is displayed: in points, from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// Page number, starting at 1.
    pub page: u32,
    /// Left edge.
    pub x0: f64,
    /// Top edge.
    pub y0: f64,
    /// Right edge.
    pub x1: f64,
    /// Bottom edge.
    pub y1: f64,
}

/// Size of a page as displayed, in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

/// Where a text occurs on the pages.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Occurrences {
    /// Every occurrence, with one area for each line it covers.
    pub places: Vec<Vec<Area>>,
}

/// A point on a page, in points from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    /// Distance from the left edge.
    pub x: f64,
    /// Distance from the top edge.
    pub y: f64,
}

/// The text between two points of a page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    /// The text, with a line break after each line but the last.
    pub text: String,
    /// One area for each line.
    pub areas: Vec<Area>,
}

/// Size of a drawn page, in pixels of four bytes: red, green, blue, unused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rendered {
    /// Pixels per row.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
}

/// What was done to a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Number of pages.
    pub pages: u32,
    /// Matches removed for each term, in the order the terms were given.
    pub term_matches: Vec<u32>,
    /// The same for the accepted findings. Zero if each is part of a text that
    /// is kept.
    pub found_matches: Vec<u32>,
    /// Characters removed.
    pub characters: u32,
    /// Images that had pixels erased.
    pub images_erased: u32,
    /// Pieces of vector artwork removed.
    pub artwork_removed: u32,
    /// Pages replaced by a picture.
    pub flattened: Vec<u32>,
    /// Parts of the file that are never kept, and were present.
    pub dropped: Vec<Dropped>,
    /// Pages with form fields or marks that viewers would show, but that the
    /// file has no drawing of. They are missing from the result.
    pub pages_with_missing_content: Vec<u32>,
    /// What could not be inspected.
    pub not_checked: NotChecked,
}

/// Content that was not inspected and may still hold personal data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotChecked {
    /// Pages with images. Text in images is not read.
    pub pages_with_images: Vec<u32>,
    /// Pages with characters whose meaning the file does not give.
    pub pages_with_unreadable_text: Vec<u32>,
}

/// Parts of a document that are removed from every output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dropped {
    /// Title, author and similar, including XMP.
    Metadata,
    /// Embedded files.
    Attachments,
    /// Scripts and automatic actions.
    Scripts,
    /// Bookmarks and named destinations.
    Bookmarks,
    /// Form fields. Their visible content is kept as ordinary page content.
    FormFields,
    /// Notes, links and other annotations. Visible content is kept as above.
    Annotations,
    /// Accessibility structure, including alternative text.
    Structure,
    /// Layers, with the content of those that were hidden.
    Layers,
}

/// Why a document was not redacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Refusal {
    /// The file is not a PDF, or is too damaged to read reliably.
    Damaged,
    /// The file is encrypted.
    Encrypted,
    /// The file is too large or too complex.
    TooLarge,
    /// An accepted finding is not in the document.
    FindingMissing,
    /// The job names a page that does not exist, or nothing to remove.
    BadJob,
    /// A page uses something that cannot be rewritten safely.
    Page {
        /// Page number, starting at 1.
        page: u32,
        /// What is in the way.
        reason: Obstacle,
    },
    /// The result did not pass verification, so it was discarded.
    NotClean,
}

/// Something on a page that cannot be rewritten safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstacle {
    /// The page's drawing instructions are malformed or not understood.
    Content,
    /// Text that cannot be matched to the instructions that draw it.
    Text,
    /// Text inside a repeating pattern, a mask or a glyph.
    NestedText,
    /// A pattern or mask on a page with areas to erase.
    PatternOrMask,
    /// Layers with rules that are too complex to evaluate.
    Layers,
    /// An image that cannot be decoded.
    Image,
    /// Artwork under an area is also used to clip other content.
    Clipping,
}

/// What a search of a finished document found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leftovers {
    /// Pages on which a term can be read.
    pub pages_with_terms: Vec<u32>,
    /// Whether a term is in the file outside the page text.
    pub terms_in_hidden_data: bool,
    /// Pages with text inside an area that should be empty.
    pub pages_with_text_in_areas: Vec<u32>,
    /// Whether the file holds parts that Kommissar never writes, such as
    /// attachments, scripts or earlier revisions.
    pub has_hidden_parts: bool,
    /// What could not be inspected.
    pub not_checked: NotChecked,
}

impl Leftovers {
    /// Whether nothing was found. [`Leftovers::not_checked`] still applies.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.pages_with_terms.is_empty()
            && !self.terms_in_hidden_data
            && self.pages_with_text_in_areas.is_empty()
            && !self.has_hidden_parts
    }
}

/// A stretch of text in reading order, with the place of every character.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Passage {
    /// The text. Gaps between words are spaces, and lines end with a newline.
    pub text: String,
    /// Where each visible character is, in the order of the text.
    pub marks: Vec<Mark>,
}

/// The place of one character of a [`Passage`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// First byte in the text.
    pub start: usize,
    /// Number of the line within the passage.
    pub line: u32,
    /// Where the character is drawn.
    pub area: Area,
}

impl Passage {
    /// The areas that a range of the text covers, one for each line.
    #[must_use]
    pub fn locate(&self, range: &Range<usize>) -> Vec<Area> {
        let first = self.marks.partition_point(|m| m.start < range.start);
        let marks = self.marks[first..]
            .iter()
            .take_while(|m| m.start < range.end);
        let mut areas: Vec<(u32, Area)> = Vec::new();
        for mark in marks {
            match areas.last_mut() {
                Some((line, area)) if *line == mark.line => {
                    area.x0 = area.x0.min(mark.area.x0);
                    area.y0 = area.y0.min(mark.area.y0);
                    area.x1 = area.x1.max(mark.area.x1);
                    area.y1 = area.y1.max(mark.area.y1);
                }
                _ => areas.push((mark.line, mark.area)),
            }
        }
        areas.into_iter().map(|(_, area)| area).collect()
    }
}

/// A kind of personal data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An email address.
    Email,
    /// A telephone number.
    Phone,
    /// A UK National Insurance number.
    NationalInsurance,
    /// A number of the UK National Health Service.
    NhsNumber,
}

impl Kind {
    /// Every kind.
    pub const ALL: &[Self] = &[
        Self::Email,
        Self::Phone,
        Self::NationalInsurance,
        Self::NhsNumber,
    ];
}

/// Everything a format crate can say about a document without interpreting it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contents {
    /// The text, one passage for each page.
    pub passages: Vec<Passage>,
    /// Size and needs of each page.
    pub pages: Vec<PageInfo>,
    /// What a reader of the pages does not see.
    pub hidden: Vec<HiddenPart>,
    /// What could not be inspected.
    pub not_checked: NotChecked,
}

/// Size of a page, and which of the slow stages it needs. A page that needs none
/// is skipped, so both are left out only if there is certainly nothing to read.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageInfo {
    /// Page number, starting at 1.
    pub page: u32,
    /// Width as displayed, in points.
    pub width: f64,
    /// Height as displayed, in points.
    pub height: f64,
    /// Whether text can be removed from the page. If not, it can only be
    /// turned into a picture.
    pub editable: bool,
    /// The page has text, for the language scan.
    pub language: bool,
    /// The page has images, drawings or unreadable characters that may show
    /// text, for text recognition.
    pub ocr: bool,
}

/// Something in the file that a reader of the page does not see.
///
/// It is shown to the user, and seeds the language scan: metadata often says
/// who a document is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HiddenPart {
    /// What it is.
    pub kind: HiddenKind,
    /// What the file calls it, such as `Author` or the name of an attachment.
    pub label: String,
    /// Its text, as far as there is any.
    pub text: String,
    /// Whether the text was too long to be given completely.
    pub shortened: bool,
    /// Where it is, if it has a place on a page.
    pub areas: Vec<Area>,
    /// Whether it stays unless [`Job::hidden_text`] is set. Everything else is
    /// always removed.
    pub optional: bool,
}

/// Kinds of [`HiddenPart`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HiddenKind {
    /// Title, author and similar.
    Metadata,
    /// An embedded file.
    Attachment,
    /// A program that runs in the viewer.
    Script,
    /// An entry of the table of contents.
    Bookmark,
    /// The target of a link.
    Link,
    /// The value of a form field.
    FormField,
    /// The author or text of a note.
    Note,
    /// A description for screen readers, or a replacement used when copying.
    AlternativeText,
    /// Text in a layer that is switched off.
    LayerText,
    /// Text that is drawn without colour, as text recognition does over scans.
    InvisibleText,
    /// Text under a filled box or an image, such as a failed redaction.
    CoveredText,
    /// White text on the empty page.
    WhiteText,
    /// Text beyond the edge of the page.
    OffPageText,
    /// Text of an earlier version that is not in the current one.
    EarlierVersion,
    /// Data that nothing in the document refers to.
    UnusedData,
}

/// A slow stage of a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Finding names and other data by understanding the text.
    Language,
    /// Reading text in images.
    Ocr,
}

/// What a scan found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    /// One entry for each different text.
    pub findings: Vec<Finding>,
    /// The findings in groups. Each finding is in exactly one.
    pub entities: Vec<Entity>,
    /// Size and needs of each page.
    pub pages: Vec<PageInfo>,
    /// What a reader of the pages does not see.
    pub hidden: Vec<HiddenPart>,
    /// Stages that at least one page needs, but that did not run.
    pub not_run: Vec<Stage>,
    /// What could not be inspected.
    pub not_checked: NotChecked,
}

/// A text that looks like personal data, wherever it occurs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// What it looks like.
    pub kind: Kind,
    /// The text itself. Goes into [`Job::found`] if accepted.
    pub text: String,
    /// Every occurrence.
    pub places: Vec<Vec<Area>>,
}

/// A person or organisation as a language scan understands the document, with
/// the findings about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    /// The most complete form of the name.
    pub name: String,
    /// Index of each finding about it, the name included.
    pub findings: Vec<usize>,
}

/// Findings that the user decides about together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    /// Name of the person or organisation, if this is one.
    pub name: Option<String>,
    /// Whose data this is, if it belongs to more than one.
    pub shared_by: Vec<String>,
    /// Index of each finding.
    pub findings: Vec<usize>,
}

impl Entity {
    /// Groups `count` findings.
    ///
    /// What belongs to several persons, such as a shared address, belongs to
    /// none of them here. It becomes an entity of its own, so that a decision
    /// about one person never changes what is shown of another.
    #[must_use]
    pub fn group(count: usize, named: &[Named]) -> Vec<Self> {
        let owners: Vec<Vec<&Named>> = (0..count)
            .map(|f| named.iter().filter(|n| n.findings.contains(&f)).collect())
            .collect();
        let persons = named.iter().map(|person| Self {
            name: Some(person.name.clone()),
            shared_by: vec![],
            findings: (0..count)
                .filter(|f| matches!(owners[*f][..], [only] if std::ptr::eq(only, person)))
                .collect(),
        });
        let others = (0..count).filter(|f| owners[*f].len() != 1).map(|f| Self {
            name: None,
            shared_by: owners[f].iter().map(|n| n.name.clone()).collect(),
            findings: vec![f],
        });
        persons
            .filter(|p| !p.findings.is_empty())
            .chain(others)
            .collect()
    }
}

/// Two independent reviews of a finished file.
#[derive(Debug, Clone, PartialEq)]
pub struct Reviews {
    /// Knows what had to be removed, and looks for leftovers of it.
    pub informed: Leftovers,
    /// Knows nothing, and looks at the file as if for the first time.
    pub blind: Scan,
}

impl Reviews {
    /// Whether there is nothing left for the user to look at. A stage that did
    /// not run counts as something to look at.
    ///
    /// This is advice. The user decides about the export, except that
    /// [`Reviews::informed`] has to be clean.
    #[must_use]
    pub fn is_cleared(&self) -> bool {
        self.informed.is_clean()
            && self.blind.findings.is_empty()
            && self.blind.hidden.is_empty()
            && self.blind.not_run.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_complete_and_clean_reviews_clear_a_file() {
        let clean = Reviews {
            informed: Leftovers::default(),
            blind: Scan::default(),
        };
        assert!(clean.is_cleared());

        let mut leftovers = clean.clone();
        leftovers.informed.terms_in_hidden_data = true;
        let mut incomplete = clean.clone();
        incomplete.blind.not_run = vec![Stage::Language];
        let mut found = clean;
        found.blind.findings.push(Finding {
            kind: Kind::Email,
            text: String::new(),
            places: vec![],
        });
        for reviews in [leftovers, incomplete, found] {
            assert!(!reviews.is_cleared(), "{reviews:?}");
        }
    }

    #[test]
    fn shared_data_is_an_entity_of_its_own() {
        let named = |name: &str, findings: &[usize]| Named {
            name: name.into(),
            findings: findings.into(),
        };
        // 0 and 1 are names, 2 is their address, 3 is a number of one of them,
        // and 4 belongs to nobody.
        let people = [named("Ann", &[0, 2]), named("Bob", &[1, 2, 3])];
        let entities = Entity::group(5, &people);
        let entity = |name: Option<&str>, shared: &[&str], findings: &[usize]| Entity {
            name: name.map(Into::into),
            shared_by: shared.iter().map(|s| (*s).into()).collect(),
            findings: findings.into(),
        };
        assert_eq!(
            entities,
            [
                entity(Some("Ann"), &[], &[0]),
                entity(Some("Bob"), &[], &[1, 3]),
                entity(None, &["Ann", "Bob"], &[2]),
                entity(None, &[], &[4]),
            ]
        );
    }

    #[test]
    fn a_range_is_located_line_by_line() {
        let mark = |start, line, x0| Mark {
            start,
            line,
            area: Area {
                page: 1,
                x0,
                y0: 0.0,
                x1: x0 + 5.0,
                y1: 9.0,
            },
        };
        let passage = Passage {
            text: "\u{e9}b c\nd".into(),
            marks: vec![
                mark(0, 0, 0.0),
                mark(2, 0, 5.0),
                mark(4, 0, 20.0),
                mark(6, 1, 0.0),
            ],
        };
        let places = |range| {
            passage
                .locate(&range)
                .iter()
                .map(|a| (a.x0, a.x1))
                .collect::<Vec<_>>()
        };
        assert_eq!(places(2..7), [(5.0, 25.0), (0.0, 5.0)]);
        assert_eq!(places(0..2), [(0.0, 5.0)]);
        assert_eq!(places(3..4), []);
    }
}
