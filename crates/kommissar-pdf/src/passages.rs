//! Turns drawn characters into text that can be searched.

use std::collections::HashSet;

use hayro_interpret::kurbo::Point;
use kommissar_model::{Area, Contents, Mark, PageInfo, Passage, Position, Refusal, Selection};

use crate::analyse::{Glyph, Reader};
use crate::normalize::Source;
use crate::{Result, hidden, matching, note_unchecked, number};

/// Narrowest gap that counts as a space, as a part of the font size.
const SPACE: f64 = 0.15;

pub(crate) fn read(input: &[u8]) -> Result<Contents> {
    // Refuses the same files as redaction does, and for the same reasons.
    let source = Source::load(input)?;
    let reader = Reader::new(input)?;
    let mut contents = Contents {
        ..Contents::default()
    };
    let trees: Vec<_> = (0..source.page_count()).map(|i| source.page(i)).collect();
    if trees.len() != reader.page_count() {
        return Err(Refusal::Damaged);
    }
    let mut views = Vec::with_capacity(trees.len());
    for (index, tree) in trees.iter().enumerate() {
        let page = number(index + 1);
        let view = reader.page(index, &HashSet::new());
        note_unchecked(&mut contents.not_checked, page, &view);
        let all: Vec<usize> = (0..view.glyphs.len()).collect();
        let passage = passage(page, &view.glyphs, &all);
        let language = passage.text.contains(char::is_alphanumeric);
        // Drawings next to text are usually lines and logos. On a page without
        // any text they may be the text.
        let ocr = view.images > 0 || view.has_unreadable_text() || (!language && view.has_shapes);
        contents.pages.push(PageInfo {
            page,
            width: view.size.0,
            height: view.size.1,
            editable: tree.is_ok(),
            language,
            ocr,
        });
        contents.passages.push(passage);
        views.push(view);
    }
    contents.hidden = hidden::find(input, &source, &trees, &views, &contents.passages)?;
    Ok(contents)
}

/// The text of some of the characters on a page.
pub(crate) fn passage(page: u32, glyphs: &[Glyph], indices: &[usize]) -> Passage {
    let mut passage = Passage::default();
    for (line, indices) in (0..).zip(matching::lines(glyphs, indices)) {
        let mut previous: Option<&Glyph> = None;
        for glyph in indices.into_iter().map(|i| &glyphs[i]) {
            let ends_in_space = passage.text.ends_with(char::is_whitespace);
            if previous.is_some_and(|p| is_apart(p, glyph)) && !ends_in_space {
                passage.text.push(' ');
            }
            previous = Some(glyph);
            let cell = glyph.transform.transform_rect_bbox(glyph.cell());
            passage.marks.push(Mark {
                start: passage.text.len(),
                line,
                area: Area {
                    page,
                    x0: cell.x0,
                    y0: cell.y0,
                    x1: cell.x1,
                    y1: cell.y1,
                },
            });
            // Unreadable characters must not join what is around them.
            passage.text += glyph.text.as_deref().unwrap_or("\u{fffd}");
        }
        passage.text.push('\n');
    }
    passage
}

/// The text between two points, in the order in which the page is read.
pub(crate) fn between(page: u32, glyphs: &[Glyph], from: Position, to: Position) -> Selection {
    let all: Vec<usize> = (0..glyphs.len()).collect();
    let order = matching::lines(glyphs, &all).concat();
    let [Some(a), Some(b)] = [from, to].map(|p| caret(glyphs, &order, Point::new(p.x, p.y))) else {
        return Selection::default();
    };
    let passage = passage(page, glyphs, &order[a.min(b)..a.max(b)]);
    let text = passage.text.trim();
    let start = passage.text.len() - passage.text.trim_start().len();
    Selection {
        areas: passage.locate(&(start..start + text.len())),
        text: text.to_owned(),
    }
}

/// How many characters come before a point, seen from the nearest one.
fn caret(glyphs: &[Glyph], order: &[usize], point: Point) -> Option<usize> {
    // Next to a line means that line, even if another one is closer below.
    const ACROSS: f64 = 4.0;
    let distance = |glyph: &Glyph| {
        let cell = glyph.transform.transform_rect_bbox(glyph.cell());
        let x = (cell.x0 - point.x).max(point.x - cell.x1).max(0.0);
        let y = (cell.y0 - point.y).max(point.y - cell.y1).max(0.0);
        x.hypot(ACROSS * y)
    };
    let nearest = (order.iter().enumerate())
        .map(|(at, glyph)| (at, &glyphs[*glyph]))
        .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)));
    nearest.map(|(at, glyph)| {
        // In the character's own direction, so that turned text works as well.
        let along = (glyph.transform.inverse() * point).x;
        at + usize::from(along > glyph.cell().center().x)
    })
}

/// Whether there is a gap between two characters of a line.
fn is_apart(left: &Glyph, right: &Glyph) -> bool {
    // Measured in the left character's own direction and size.
    let start = left.transform.inverse() * right.origin();
    let end = Point::new(left.cell().x1, 0.0);
    start.x - end.x > SPACE * 1000.0
}
