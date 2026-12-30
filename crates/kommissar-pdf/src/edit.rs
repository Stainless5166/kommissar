//! Decides how each drawing instruction has to change.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use hayro_interpret::kurbo::{Affine, Point, Rect};
use kommissar_model::Obstacle;
use lopdf::content::Operation;
use lopdf::{Object, StringFormat};

use crate::analyse::{Glyph, PageView, Raster, Reader, touches};
use crate::matching::Terms;
use crate::normalize::{Item, Kind, State, Tree, float};
use crate::{PageResult, number};

/// Where an instruction is: page, node and item.
pub(crate) type Place = (usize, usize, usize);

pub(crate) enum Edit {
    Drop,
    Replace(Operation),
    Image(Raster),
}

#[derive(Default)]
pub(crate) struct PageEdits {
    /// By node and item.
    pub edits: HashMap<(usize, usize), Edit>,
    /// Black boxes, as corners in PDF page coordinates.
    pub boxes: Vec<[Point; 4]>,
    /// For each character of the page, whether it was removed.
    pub removed: Vec<bool>,
    pub term_matches: Vec<u32>,
    /// The same, with those that are kept as part of something else.
    pub terms_present: Vec<u32>,
    pub images_erased: u32,
    pub artwork_removed: u32,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn page(
    tree: &Tree,
    tags: &[Place],
    reader: &Reader,
    index: usize,
    view: &PageView,
    terms: &Terms,
    areas: &[Rect],
    remove_unseen: bool,
) -> PageResult<PageEdits> {
    // Which characters did each instruction draw?
    let mut drawn: HashMap<(usize, usize), Range<usize>> = HashMap::new();
    let mut hidden = vec![false; view.glyphs.len()];
    for (i, glyph) in view.glyphs.iter().enumerate() {
        let place = glyph.tag.and_then(|t| tags.get(t));
        let Some(&(page, node, item)) = place else {
            return Err(Obstacle::Text);
        };
        let range = drawn.entry((node, item)).or_insert(i..i);
        if page != index || range.end != i {
            return Err(Obstacle::Text);
        }
        range.end = i + 1;
        hidden[i] = tree.nodes[node].items[item].hidden;
    }

    let mut matches = terms.find(number(index + 1), &view.glyphs, |i| hidden[i]);
    let mut removed: Vec<bool> = (view.glyphs.iter().enumerate())
        .map(|(i, g)| {
            let unseen = remove_unseen && g.unseen.is_some();
            hidden[i] || matches.matched[i] || unseen || g.is_in(areas)
        })
        .collect();
    // Removing something brings what was around it together, and that can form
    // another match: "Ann" and "Smith" on either side of an address.
    loop {
        let more = terms.find(number(index + 1), &view.glyphs, |i| removed[i]);
        if !more.matched.contains(&true) {
            break;
        }
        for (count, n) in matches.counts.iter_mut().zip(more.counts) {
            *count += n;
        }
        for (i, _) in more.matched.iter().enumerate().filter(|(_, m)| **m) {
            matches.matched[i] = true;
            removed[i] = true;
        }
    }
    let mut result = PageEdits {
        term_matches: matches.counts,
        terms_present: matches.present,
        removed,
        ..PageEdits::default()
    };

    let mut images = Vec::new();
    for (n, node) in tree.nodes.iter().enumerate() {
        let mut path_start = None;
        for (i, item) in node.items.iter().enumerate() {
            let at = (n, i);
            match item.kind {
                Kind::Show => {
                    let range = drawn.get(&at).cloned().unwrap_or(0..0);
                    let glyphs = &view.glyphs[range.clone()];
                    let removed = &result.removed[range];
                    if let Some(op) = show(item, glyphs, removed)? {
                        result.edits.insert(at, Edit::Replace(op));
                    }
                }
                Kind::Path => {
                    path_start.get_or_insert(i);
                }
                Kind::Paint(clips) => {
                    let start = path_start.take().unwrap_or(i);
                    if item.hidden {
                        result
                            .edits
                            .insert(at, Edit::Replace(Operation::new("n", vec![])));
                    } else {
                        let path = &node.items[start..i];
                        let only_clips = item.op.operator == "n";
                        for part in covered_parts(path, view.to_display, areas)? {
                            if only_clips && (part.simple || !clips) {
                                continue;
                            }
                            if clips {
                                return Err(Obstacle::Clipping);
                            }
                            for covered in part.items {
                                result.edits.insert((n, start + covered), Edit::Drop);
                            }
                            result.artwork_removed += 1;
                        }
                    }
                }
                Kind::Image if !item.hidden => {
                    let placement = view.to_display * item.state.ctm;
                    let extent = placement.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0));
                    if areas.iter().any(|a| touches(*a, extent)) {
                        images.push((at, placement));
                    }
                }
                Kind::Image | Kind::Shading if item.hidden => {
                    result.edits.insert(at, Edit::Drop);
                }
                Kind::Image | Kind::Shading | Kind::Form(_) | Kind::Other => {}
            }
        }
    }

    if !images.is_empty() {
        let tag_of: HashMap<Place, usize> = tags
            .iter()
            .enumerate()
            .map(|(t, place)| (*place, t))
            .collect();
        let tag =
            |(n, i): (usize, usize)| tag_of.get(&(index, n, i)).copied().ok_or(Obstacle::Image);
        let wanted = images
            .iter()
            .map(|(at, _)| tag(*at))
            .collect::<PageResult<HashSet<_>>>()?;
        let mut rasters = reader.page(index, &wanted).rasters;
        for (at, placement) in images {
            let mut raster = rasters.remove(&tag(at)?).ok_or(Obstacle::Image)?;
            if erase(&mut raster, placement, areas) {
                result.images_erased += 1;
                result.edits.insert(at, Edit::Image(raster));
            }
        }
    }

    let to_page = view.to_display.inverse();
    let covered: Vec<bool> = (matches.matched.iter().zip(&hidden))
        .map(|(m, h)| *m && !h)
        .collect();
    result.boxes = term_boxes(&view.glyphs, &covered)
        .into_iter()
        .chain(areas.iter().map(|a| corners(*a, Affine::IDENTITY)))
        .map(|corners| corners.map(|p| to_page * p))
        .collect();
    Ok(result)
}

/// One box per stretch of neighbouring characters, on the page as displayed.
pub(crate) fn term_boxes(glyphs: &[Glyph], matched: &[bool]) -> Vec<[Point; 4]> {
    let mut boxes = Vec::new();
    let mut open: Option<(Affine, Rect, Option<usize>)> = None;
    for (glyph, matched) in glyphs.iter().zip(matched) {
        let same = matches!(open, Some((_, _, tag)) if tag == glyph.tag);
        if (!matched || !same)
            && let Some((transform, rect, _)) = open.take()
        {
            boxes.push(corners(rect, transform));
        }
        if !matched || glyph.transform.determinant() == 0.0 {
            continue;
        }
        open = Some(match open {
            None => (glyph.transform, glyph.cell(), glyph.tag),
            Some((transform, rect, tag)) => {
                let cell =
                    (transform.inverse() * glyph.transform).transform_rect_bbox(glyph.cell());
                (transform, rect.union(cell), tag)
            }
        });
    }
    if let Some((transform, rect, _)) = open {
        boxes.push(corners(rect, transform));
    }
    boxes
}

fn corners(rect: Rect, transform: Affine) -> [Point; 4] {
    [
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ]
    .map(|p| transform * p)
}

/// Removes characters from a text instruction, leaving gaps of equal width.
fn show(item: &Item, glyphs: &[Glyph], removed: &[bool]) -> PageResult<Option<Operation>> {
    let elements = match item.op.operands.first() {
        Some(Object::Array(elements)) => elements.as_slice(),
        Some(text @ Object::String(..)) => std::slice::from_ref(text),
        _ => return Err(Obstacle::Content),
    };
    let bytes: Vec<u8> = elements
        .iter()
        .filter_map(|e| e.as_str().ok())
        .flatten()
        .copied()
        .collect();
    let lengths = code_lengths(&bytes, glyphs).ok_or(Obstacle::Text)?;
    if !removed.contains(&true) {
        return Ok(None);
    }

    let mut output = Vec::new();
    let mut next = 0;
    for element in elements {
        let Ok(text) = element.as_str() else {
            output.push(element.clone());
            continue;
        };
        let mut kept = Vec::new();
        let mut gap = 0.0;
        let mut at = 0;
        while at < text.len() {
            let length = *lengths.get(next).ok_or(Obstacle::Text)?;
            // A character must not continue in the next string.
            let code = text.get(at..at + length).ok_or(Obstacle::Text)?;
            if removed[next] {
                if !kept.is_empty() {
                    output.push(Object::String(
                        std::mem::take(&mut kept),
                        StringFormat::Hexadecimal,
                    ));
                }
                gap += width(&glyphs[next], code, item.state)?;
            } else {
                if gap != 0.0 {
                    output.push(Object::Real(-std::mem::take(&mut gap)));
                }
                kept.extend_from_slice(code);
            }
            at += length;
            next += 1;
        }
        if gap != 0.0 {
            output.push(Object::Real(-gap));
        }
        if !kept.is_empty() {
            output.push(Object::String(kept, StringFormat::Hexadecimal));
        }
    }
    Ok(Some(Operation::new("TJ", vec![Object::Array(output)])))
}

/// How far a character moves the text position, in thousandths of the font size.
fn width(glyph: &Glyph, code: &[u8], state: State) -> PageResult<f64> {
    if glyph.vertical || state.font_size == 0.0 {
        return Err(Obstacle::Text);
    }
    let word = if code == b" " { state.word_space } else { 0.0 };
    let advance = glyph.advance.ok_or(Obstacle::Text)?;
    Ok(advance + (state.char_space + word) * 1000.0 / state.font_size)
}

/// Works out how many bytes each character takes. `None` if the bytes and the
/// characters do not agree.
fn code_lengths(bytes: &[u8], glyphs: &[Glyph]) -> Option<Vec<usize>> {
    let read = |b: &[u8]| b.iter().fold(0_u32, |n, b| n << 8 | u32::from(*b));
    if glyphs.is_empty() {
        return bytes.is_empty().then(Vec::new);
    }
    // Nearly every font uses the same length throughout.
    let length = bytes.len() / glyphs.len();
    if (1..=4).contains(&length) && length * glyphs.len() == bytes.len() {
        let mut codes = bytes.chunks(length).zip(glyphs);
        if codes.all(|(b, g)| read(b) == g.code) {
            return Some(vec![length; glyphs.len()]);
        }
    }
    let mut rest = bytes;
    let mut lengths = Vec::with_capacity(glyphs.len());
    for glyph in glyphs {
        let length = (1..=rest.len().min(4)).find(|n| read(&rest[..*n]) == glyph.code)?;
        rest = &rest[length..];
        lengths.push(length);
    }
    rest.is_empty().then_some(lengths)
}

struct Part {
    items: Range<usize>,
    simple: bool,
}

/// Finds the separate shapes in a path that have to go.
///
/// Shapes that are only upright rectangles or lines, such as backgrounds and
/// table borders, are kept unless they lie completely inside an area.
fn covered_parts(path: &[Item], to_display: Affine, areas: &[Rect]) -> PageResult<Vec<Part>> {
    let mut covered = Vec::new();
    if areas.is_empty() {
        return Ok(covered);
    }
    let mut start = 0;
    while start < path.len() {
        let mut end = start + 1;
        let is_start = |i: &Item| matches!(i.op.operator.as_str(), "m" | "re" | "W" | "W*");
        while end < path.len() && !is_start(&path[end]) {
            end += 1;
        }
        let mut points = Vec::new();
        let mut straight = true;
        for item in &path[start..end] {
            let v = item
                .op
                .operands
                .iter()
                .map(float)
                .collect::<PageResult<Vec<_>>>()?;
            let place = to_display * item.state.ctm;
            match (item.op.operator.as_str(), &v[..]) {
                ("re", &[x, y, w, h]) => {
                    let rect = Rect::from_points((x, y), (x + w, y + h));
                    points.extend(corners(rect, place));
                }
                ("h" | "W" | "W*", _) => {}
                ("m" | "l", &[x, y]) => points.push(place * Point::new(x, y)),
                ("c" | "v" | "y", v) if v.len() >= 4 && v.len() % 2 == 0 => {
                    straight = false;
                    points.extend(v.chunks(2).map(|p| place * Point::new(p[0], p[1])));
                }
                _ => return Err(Obstacle::Content),
            }
        }
        if let Some(first) = points.first() {
            let upright =
                |p: &[Point]| (p[0].x - p[1].x).abs() < 0.01 || (p[0].y - p[1].y).abs() < 0.01;
            let simple = straight && points.len() <= 5 && points.windows(2).all(upright);
            let bounds = points
                .iter()
                .fold(Rect::from_points(*first, *first), |r, p| r.union_pt(*p));
            let inside = |a: &Rect| a.union(bounds) == *a;
            if areas.iter().any(|a| {
                if simple {
                    inside(a)
                } else {
                    touches(*a, bounds)
                }
            }) {
                covered.push(Part {
                    items: start..end,
                    simple,
                });
            }
        }
        start = end;
    }
    Ok(covered)
}

/// Blackens the pixels that lie under an area. Returns whether there were any.
fn erase(raster: &mut Raster, placement: Affine, areas: &[Rect]) -> bool {
    let mut erased = false;
    let channels = raster.channels;
    if channels > 0 {
        erased |= erase_plane(
            &mut raster.pixels,
            (raster.width, raster.height),
            channels,
            0,
            placement,
            areas,
        );
    }
    if let Some((width, height, alpha)) = &mut raster.alpha {
        // Transparency can show a shape by itself, so it is levelled as well.
        erased |= erase_plane(alpha, (*width, *height), 1, 255, placement, areas);
    }
    erased
}

fn erase_plane(
    data: &mut [u8],
    (width, height): (u32, u32),
    channels: usize,
    fill: u8,
    placement: Affine,
    areas: &[Rect],
) -> bool {
    let mut erased = false;
    let (w, h) = (f64::from(width), f64::from(height));
    let row_length = width as usize * channels;
    if row_length == 0 {
        return false;
    }
    for (y, row) in (0..height).zip(data.chunks_mut(row_length)) {
        // Image space is one unit square with the first row at the top.
        let (top, bottom) = (1.0 - f64::from(y) / h, 1.0 - f64::from(y + 1) / h);
        let extent = placement.transform_rect_bbox(Rect::new(0.0, bottom, 1.0, top));
        if !areas.iter().any(|a| touches(*a, extent)) {
            continue;
        }
        for (x, pixel) in (0..width).zip(row.chunks_mut(channels)) {
            let cell = Rect::new(f64::from(x) / w, bottom, f64::from(x + 1) / w, top);
            let extent = placement.transform_rect_bbox(cell);
            if areas.iter().any(|a| touches(*a, extent)) {
                pixel.fill(fill);
                erased = true;
            }
        }
    }
    erased
}
