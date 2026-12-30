//! Turns drawn characters into text that can be searched.

use std::collections::HashSet;

use hayro_interpret::kurbo::Point;
use kommissar_model::{Area, Contents, Mark, Passage, Triage};

use crate::analyse::{Glyph, Reader};
use crate::normalize::Source;
use crate::{Result, matching, note_unchecked, number};

/// Narrowest gap that counts as a space, as a part of the font size.
const SPACE: f64 = 0.15;

pub(crate) fn read(input: &[u8]) -> Result<Contents> {
    // Refuses the same files as redaction does, and for the same reasons.
    let source = Source::load(input)?;
    let reader = Reader::new(input)?;
    let mut contents = Contents {
        hints: source.hints(),
        ..Contents::default()
    };
    for index in 0..reader.page_count() {
        let page = number(index + 1);
        let view = reader.page(index, &HashSet::new());
        note_unchecked(&mut contents.not_checked, page, &view);
        let passage = passage(page, &view.glyphs);
        let language = passage.text.contains(char::is_alphanumeric);
        // Drawings next to text are usually lines and logos. On a page without
        // any text they may be the text.
        let ocr = view.images > 0 || view.has_unreadable_text() || (!language && view.has_shapes);
        contents.pages.push(Triage {
            page,
            language,
            ocr,
        });
        contents.passages.push(passage);
    }
    Ok(contents)
}

fn passage(page: u32, glyphs: &[Glyph]) -> Passage {
    let mut passage = Passage::default();
    let all: Vec<usize> = (0..glyphs.len()).collect();
    for (line, indices) in (0..).zip(matching::lines(glyphs, &all)) {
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

/// Whether there is a gap between two characters of a line.
fn is_apart(left: &Glyph, right: &Glyph) -> bool {
    // Measured in the left character's own direction and size.
    let start = left.transform.inverse() * right.origin();
    let end = Point::new(left.cell().x1, 0.0);
    start.x - end.x > SPACE * 1000.0
}
