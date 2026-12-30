//! Replaces a page with a picture of itself.

use hayro::vello_cpu::Pixmap;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render as render_page};
use hayro_interpret::InterpreterSettings;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::kurbo::{Point, Rect};
use kommissar_model::{Obstacle, Refusal, Rendered};

use crate::analyse::{PageView, Raster, Reader};
use crate::edit::term_boxes;
use crate::matching::Terms;
use crate::{PageResult, Result, number};

const DPI: f32 = 200.0;
/// Largest side of a page on the screen, in pixels.
const MAX_VIEW: f32 = 6_000.0;
/// Largest side of a picture, in pixels.
const MAX_SIDE: f32 = 14_000.0;

pub(crate) struct Picture {
    pub raster: Raster,
    /// In points.
    pub page_width: f64,
    pub page_height: f64,
    pub term_matches: Vec<u32>,
    pub terms_present: Vec<u32>,
}

/// Draws the page and blackens the areas and every match that can be located.
pub(crate) fn page(
    reader: &Reader,
    index: usize,
    view: &PageView,
    terms: &Terms,
    areas: &[Rect],
) -> PageResult<Picture> {
    let page = &reader.pdf.pages()[index];
    let (width, height) = page.render_dimensions();
    let scale = (DPI / 72.0).min(MAX_SIDE / width.max(height));
    let pixmap = draw(page, scale)?;
    let (columns, rows) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    let mut pixels: Vec<u8> = pixmap.data().iter().flat_map(|p| [p.r, p.g, p.b]).collect();

    let matches = terms.find(number(index + 1), &view.glyphs, |_| false);
    let scale = f64::from(scale);
    let boxes = term_boxes(&view.glyphs, &matches.matched)
        .into_iter()
        .map(|corners| bounds(&corners))
        .chain(areas.iter().copied())
        .map(|r| Rect::new(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale).expand());
    for area in boxes {
        for y in clamp(area.y0, rows)..clamp(area.y1, rows) {
            let row = y * columns as usize;
            let (from, to) = (row + clamp(area.x0, columns), row + clamp(area.x1, columns));
            pixels[from * 3..to * 3].fill(0);
        }
    }
    Ok(Picture {
        raster: Raster {
            width: columns,
            height: rows,
            channels: 3,
            pixels,
            alpha: None,
        },
        page_width: width.into(),
        page_height: height.into(),
        term_matches: matches.counts,
        terms_present: matches.present,
    })
}

pub(crate) fn bounds(corners: &[Point; 4]) -> Rect {
    let first = Rect::from_points(corners[0], corners[0]);
    corners.iter().fold(first, |r, p| r.union_pt(*p))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn clamp(value: f64, limit: u32) -> usize {
    value.clamp(0.0, limit.into()) as usize
}

/// Draws a page for display.
pub(crate) fn render(reader: &Reader, page: u32, width: u32) -> Result<(Rendered, Vec<u8>)> {
    let index = (page as usize).wrapping_sub(1);
    let page = reader.pdf.pages().get(index).ok_or(Refusal::BadJob)?;
    let (page_width, page_height) = page.render_dimensions();
    #[allow(clippy::cast_precision_loss)]
    let scale = (width.max(1) as f32 / page_width).min(MAX_VIEW / page_width.max(page_height));
    let pixmap = draw(page, scale).map_err(|_| Refusal::Damaged)?;
    let size = Rendered {
        width: pixmap.width().into(),
        height: pixmap.height().into(),
    };
    let pixels = pixmap.data().iter().flat_map(|p| [p.r, p.g, p.b, 255]);
    Ok((size, pixels.collect()))
}

fn draw(page: &Page<'_>, scale: f32) -> PageResult<Pixmap> {
    let (width, height) = page.render_dimensions();
    if !scale.is_finite() || !(1.0..1e6).contains(&width) || !(1.0..1e6).contains(&height) {
        return Err(Obstacle::Content);
    }
    let settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    Ok(render_page(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &settings,
    ))
}
