//! Draws pages without producing a picture, to learn what each instruction
//! puts where.

use std::collections::{HashMap, HashSet};

use hayro_interpret::font::{Glyph as DrawnGlyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::Dict;
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Shape};
use hayro_interpret::util::TransformExt;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use kommissar_model::{Job, Refusal};

use crate::Result;

/// Furthest a character may move, in points, and still count as unmoved.
const TOLERANCE: f64 = 0.05;

/// One character as drawn. Positions are in points from the top left of the
/// page as displayed.
#[derive(Debug, Clone)]
pub(crate) struct Glyph {
    pub code: u32,
    /// What the character means, if the file says.
    pub text: Option<String>,
    /// Width in thousandths of the font size.
    pub advance: Option<f64>,
    /// From thousandths of the font size to the page.
    pub transform: Affine,
    /// Area covered by ink, or by the space itself if there is none.
    pub bounds: Rect,
    pub vertical: bool,
    /// Tag of the instruction that drew it.
    pub tag: Option<usize>,
}

impl Glyph {
    pub fn origin(&self) -> Point {
        self.transform * Point::ZERO
    }

    /// The character's cell, relative to its own origin.
    pub fn cell(&self) -> Rect {
        Rect::new(0.0, -250.0, self.advance.unwrap_or(500.0), 900.0)
    }

    pub fn is_unreadable(&self) -> bool {
        let unknown =
            |c: char| c == '\u{fffd}' || ('\u{e000}'..='\u{f8ff}').contains(&c) || c == '\0';
        self.text
            .as_ref()
            .is_none_or(|t| t.is_empty() || t.chars().any(unknown))
    }

    /// Whether the character reaches into any of `areas` by more than a trace.
    pub fn is_in(&self, areas: &[Rect]) -> bool {
        let (dx, dy) = (self.bounds.width() * 0.1, self.bounds.height() * 0.1);
        let core = self.bounds.inset((-dx, -dy));
        areas.iter().any(|a| touches(*a, core))
    }
}

/// Like `Rect::overlaps`, but also true for shapes without width or height.
pub(crate) fn touches(a: Rect, b: Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

/// The decoded pixels of an image, in the order they are stored.
#[derive(Debug, Clone)]
pub(crate) struct Raster {
    pub width: u32,
    pub height: u32,
    /// Colour channels per pixel: 3, 1, or 0 for a stencil.
    pub channels: usize,
    pub pixels: Vec<u8>,
    /// Transparency with its own size, or the shape of a stencil.
    pub alpha: Option<(u32, u32, Vec<u8>)>,
}

#[derive(Debug, Default)]
pub(crate) struct PageView {
    pub glyphs: Vec<Glyph>,
    pub images: usize,
    pub has_shapes: bool,
    /// From PDF page coordinates to the page as displayed.
    pub to_display: Affine,
    pub rasters: HashMap<usize, Raster>,
}

impl PageView {
    pub fn has_unreadable_text(&self) -> bool {
        self.glyphs.iter().any(Glyph::is_unreadable)
    }

    /// Whether two readings of a page agree.
    pub fn same_content(&self, other: &Self) -> bool {
        self.images == other.images && same_glyphs(&self.glyphs, &other.glyphs)
    }
}

pub(crate) fn same_glyphs(a: &[Glyph], b: &[Glyph]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.code == b.code && a.origin().distance(b.origin()) <= TOLERANCE)
}

pub(crate) struct Reader {
    pub pdf: Pdf,
}

impl Reader {
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let pdf = Pdf::new(bytes.to_vec()).map_err(|_| Refusal::Damaged)?;
        Ok(Self { pdf })
    }

    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Reads a page, decoding the images drawn by the instructions in `wanted`.
    pub fn page(&self, index: usize, wanted: &HashSet<usize>) -> PageView {
        let page = &self.pdf.pages()[index];
        let to_display = page.initial_transform(true).to_kurbo();
        let (width, height) = page.render_dimensions();
        let cache = InterpreterCache::new();
        let mut context = Context::new(
            to_display,
            Rect::new(0.0, 0.0, width.into(), height.into()),
            &cache,
            self.pdf.xref(),
            InterpreterSettings::default(),
        );
        let mut recorder = Recorder {
            view: PageView {
                to_display,
                ..PageView::default()
            },
            sections: Vec::new(),
            wanted,
        };
        interpret_page(page, &mut context, &mut recorder);
        recorder.view
    }
}

/// The areas on one page.
pub(crate) fn areas_on(job: &Job, page: u32) -> Vec<Rect> {
    let on_page = job.areas.iter().filter(|a| a.page == page);
    on_page.map(|a| Rect::new(a.x0, a.y0, a.x1, a.y1)).collect()
}

struct Recorder<'w> {
    view: PageView,
    sections: Vec<Option<usize>>,
    wanted: &'w HashSet<usize>,
}

/// Name of the marked-content section around instruction number `tag`.
pub(crate) fn tag_name(tag: usize) -> String {
    format!("K{tag}")
}

impl Recorder<'_> {
    fn tag(&self) -> Option<usize> {
        self.sections.last().copied().flatten()
    }
}

impl Device<'_> for Recorder<'_> {
    fn draw_path(&mut self, path: &BezPath, _: DrawProps<'_>, _: &DrawMode) {
        // More than a rectangle or a line, so it could be the shape of a letter.
        self.view.has_shapes |= path.elements().len() > 6;
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        let tag = self.tag();
        for glyph in run.glyphs() {
            let transform = props.transform * glyph.transform();
            let (advance, ink) = match &**glyph {
                DrawnGlyph::Outline(g) => (g.advance_width(), g.outline().bounding_box()),
                DrawnGlyph::Type3(g) => (g.advance_width(), Rect::ZERO),
            };
            let advance = advance.map(f64::from);
            let ink = if ink.area() > 0.0 {
                ink
            } else {
                Rect::new(0.0, 0.0, advance.unwrap_or(500.0), 500.0)
            };
            self.view.glyphs.push(Glyph {
                code: glyph.char_code(),
                text: glyph.as_unicode().map(|text| match text {
                    BfString::Char(c) => c.into(),
                    BfString::String(s) => s,
                }),
                advance,
                transform,
                bounds: transform.transform_rect_bbox(ink),
                vertical: run.writing_mode() != WritingMode::Horizontal,
                tag,
            });
        }
    }

    fn draw_image(&mut self, image: Image<'_, '_>, _: ImageDrawProps<'_>) {
        self.view.images += 1;
        let Some(tag) = self.tag().filter(|t| self.wanted.contains(t)) else {
            return;
        };
        let rasters = &mut self.view.rasters;
        match image {
            Image::Stencil(stencil) => stencil.with_stencil(
                |shape, _| {
                    let raster = Raster {
                        width: shape.width,
                        height: shape.height,
                        channels: 0,
                        pixels: Vec::new(),
                        alpha: Some((shape.width, shape.height, shape.data)),
                    };
                    rasters.insert(tag, raster);
                },
                None,
            ),
            Image::Raster(raster) => raster.with_rgba(
                |data, alpha| {
                    let (width, height) = (data.width(), data.height());
                    let (channels, pixels) = match data {
                        ImageData::Rgb(rgb) => (3, rgb.data),
                        ImageData::Luma(luma) => (1, luma.data),
                    };
                    let raster = Raster {
                        width,
                        height,
                        channels,
                        pixels,
                        alpha: alpha.map(|a| (a.width, a.height, a.data)),
                    };
                    rasters.insert(tag, raster);
                },
                None,
            ),
        }
    }

    fn begin_marked_content(&mut self, tag: &[u8], _: Option<&Dict<'_>>) {
        let number = std::str::from_utf8(tag)
            .ok()
            .and_then(|t| t.strip_prefix('K'))
            .and_then(|t| t.parse().ok());
        self.sections.push(number);
    }

    fn end_marked_content(&mut self) {
        self.sections.pop();
    }
}
