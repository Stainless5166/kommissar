//! What callers ask the engine to do, and what it answers.
//!
//! None of the answers contain text from a document.

use serde::{Deserialize, Serialize};

/// What to remove from a document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Text to remove wherever it appears. Case, accents, spacing, hyphens and
    /// line breaks are ignored, and parts of longer words match too.
    #[serde(default)]
    pub terms: Vec<String>,
    /// Areas to erase.
    #[serde(default)]
    pub areas: Vec<Area>,
    /// Replace pages that cannot be rewritten safely with a picture, instead
    /// of refusing the document.
    #[serde(default)]
    pub flatten: bool,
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

/// What was done to a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Number of pages.
    pub pages: u32,
    /// Matches removed for each term, in the order the terms were given.
    pub term_matches: Vec<u32>,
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
pub struct Findings {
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

impl Findings {
    /// Whether nothing was found. [`Findings::not_checked`] still applies.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.pages_with_terms.is_empty()
            && !self.terms_in_hidden_data
            && self.pages_with_text_in_areas.is_empty()
            && !self.has_hidden_parts
    }
}
