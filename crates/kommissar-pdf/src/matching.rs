//! Finds terms in drawn text.
//!
//! A PDF has no words or lines, only characters at positions, and a name can
//! be drawn in pieces and in any order. So the text is searched twice: in the
//! order it was drawn, and in the order it appears on the page.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization;

use crate::analyse::Glyph;
use crate::number;

/// Shortest term, in characters, that is looked for in data.
const SHORTEST_IN_DATA: usize = 4;

pub(crate) struct Terms(Vec<Vec<char>>);

pub(crate) struct Matches {
    /// Matches per term.
    pub counts: Vec<u32>,
    /// For each character, whether it belongs to a match.
    pub matched: Vec<bool>,
}

impl Terms {
    pub fn new(terms: &[String]) -> Self {
        Self(terms.iter().map(|t| simplify(t).collect()).collect())
    }

    /// Whether there is nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Vec::is_empty)
    }

    pub fn find(&self, glyphs: &[Glyph], skip: impl Fn(usize) -> bool) -> Matches {
        let mut result = Matches {
            counts: vec![0; self.0.len()],
            matched: vec![false; glyphs.len()],
        };
        let drawn: Vec<usize> = (0..glyphs.len()).filter(|i| !skip(*i)).collect();
        let visual = reading_order(glyphs, &drawn);
        let orders = [characters(glyphs, &drawn), characters(glyphs, &visual)];
        for (term, count) in self.0.iter().zip(&mut result.counts) {
            let mut found: Vec<Vec<usize>> = Vec::new();
            for text in &orders {
                for start in occurrences(text, term) {
                    let mut owners: Vec<usize> = text[start..start + term.len()]
                        .iter()
                        .map(|(_, i)| *i)
                        .collect();
                    owners.sort_unstable();
                    owners.dedup();
                    found.push(owners);
                }
            }
            found.sort();
            found.dedup();
            *count = number(found.len());
            for index in found.into_iter().flatten() {
                result.matched[index] = true;
            }
        }
        result
    }

    /// Whether data contains a term. Very short terms are ignored, because
    /// they occur everywhere by chance.
    pub fn occur_in(&self, data: &str) -> bool {
        let text: Vec<(char, usize)> = simplify(data).map(|c| (c, 0)).collect();
        let mut terms = self.0.iter().filter(|t| t.len() >= SHORTEST_IN_DATA);
        terms.any(|t| occurrences(&text, t).next().is_some())
    }

    /// Whether a piece of text has a term as one of its words.
    pub fn is_word_in(&self, text: &str) -> bool {
        !text.chars().any(char::is_control)
            && text.split(|c: char| !c.is_alphanumeric()).any(|word| {
                let word: Vec<char> = simplify(word).collect();
                !word.is_empty() && self.0.contains(&word)
            })
    }
}

/// Start of every occurrence of `term`.
fn occurrences<'a>(
    text: &'a [(char, usize)],
    term: &'a [char],
) -> impl Iterator<Item = usize> + 'a {
    // `windows` does not accept a length of zero.
    let windows = text.windows(term.len().max(1)).enumerate();
    windows
        .filter(move |(_, w)| !term.is_empty() && w.iter().map(|(c, _)| c).eq(term))
        .map(|(start, _)| start)
}

/// Lower case, without accents, spaces, hyphens or ligatures.
fn simplify(text: &str) -> impl Iterator<Item = char> + '_ {
    let combining = |c: char| ('\u{300}'..='\u{36f}').contains(&c);
    let hyphen = |c: char| matches!(c, '-' | '\u{ad}' | '\u{2010}'..='\u{2015}' | '\u{2212}');
    let quote = |c: char| {
        if matches!(c, '\u{2018}' | '\u{2019}' | '\u{2bc}') {
            '\''
        } else {
            c
        }
    };
    text.nfkd()
        .filter(move |c| !combining(*c) && !hyphen(*c) && !c.is_whitespace() && !c.is_control())
        .flat_map(char::to_lowercase)
        .map(quote)
}

/// The simplified characters of the glyphs in `order`, each with its glyph.
fn characters(glyphs: &[Glyph], order: &[usize]) -> Vec<(char, usize)> {
    let texts = order
        .iter()
        .filter_map(|i| Some((*i, glyphs[*i].text.as_deref()?)));
    texts
        .flat_map(|(i, text)| simplify(text).map(move |c| (c, i)))
        .collect()
}

/// Sorts glyphs into lines, and lines into reading order.
fn reading_order(glyphs: &[Glyph], indices: &[usize]) -> Vec<usize> {
    struct Placed {
        index: usize,
        angle: i64,
        /// Distance along and across the direction of writing.
        along: f64,
        across: f64,
        size: f64,
    }
    let mut placed: Vec<Placed> = indices
        .iter()
        .filter_map(|&index| {
            let [a, b, c, d, x, y] = glyphs[index].transform.as_coeffs();
            let length = a.hypot(b);
            let usable = length > 0.0 && [a, b, c, d, x, y].iter().all(|v| v.is_finite());
            usable.then(|| {
                let (cos, sin) = (a / length, b / length);
                #[allow(clippy::cast_possible_truncation)]
                let angle = sin.atan2(cos).to_degrees().round() as i64;
                Placed {
                    index,
                    angle,
                    along: x * cos + y * sin,
                    across: y * cos - x * sin,
                    size: 1000.0 * c.hypot(d),
                }
            })
        })
        .collect();
    let by = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    placed.sort_by(|a, b| a.angle.cmp(&b.angle).then(by(a.across, b.across)));
    let mut order = Vec::with_capacity(placed.len());
    let mut rest = placed.as_mut_slice();
    while let Some(first) = rest.first() {
        // Characters belong to one line while each sits close to the last.
        let mut end = 1;
        while end < rest.len()
            && rest[end].angle == first.angle
            && rest[end].across - rest[end - 1].across
                <= 0.2 * rest[end].size.min(rest[end - 1].size)
        {
            end += 1;
        }
        let (line, after) = rest.split_at_mut(end);
        line.sort_by(|a, b| by(a.along, b.along));
        order.extend(line.iter().map(|p| p.index));
        rest = after;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro_interpret::kurbo::{Affine, Rect};

    fn glyph(c: char, x: f64, y: f64) -> Glyph {
        Glyph {
            code: 0,
            text: Some(c.into()),
            advance: Some(500.0),
            transform: Affine::new([0.01, 0.0, 0.0, -0.01, x, y]),
            bounds: Rect::ZERO,
            vertical: false,
            tag: None,
        }
    }

    fn write(text: &str, x: f64, y: f64) -> Vec<Glyph> {
        let place = |(i, c): (u32, char)| glyph(c, x + 5.0 * f64::from(i), y);
        (0..).zip(text.chars()).map(place).collect()
    }

    fn count(term: &str, glyphs: &[Glyph]) -> u32 {
        Terms::new(&[term.into()]).find(glyphs, |_| false).counts[0]
    }

    #[test]
    fn ignores_case_accents_spacing_and_hyphens() {
        let text = write("JOSÉ  O\u{2019}Quill-Smith", 0.0, 0.0);
        assert_eq!(count("jose o'quill smith", &text), 1);
        assert_eq!(count("José O’QuillSmith", &text), 1);
        assert_eq!(count("Josef", &text), 0);
    }

    #[test]
    fn finds_ligatures() {
        assert_eq!(count("Griffin", &write("Gri\u{fb03}n", 0.0, 0.0)[..4]), 0);
        assert_eq!(count("Griffin", &write("Gri\u{fb03}n", 0.0, 0.0)), 1);
        assert_eq!(count("Griffin", &write("Gr\u{fb03}n", 0.0, 0.0)), 0);
        assert_eq!(count("Griffin", &write("Gri\u{fb00}in", 0.0, 0.0)), 1);
    }

    #[test]
    fn finds_names_split_across_lines_and_drawn_out_of_order() {
        let mut lines = write("Zebedee", 100.0, 10.0);
        lines.extend(write("Quill", 0.0, 30.0));
        assert_eq!(count("Zebedee Quill", &lines), 1);

        let mut reversed = write("Quill", 40.0, 10.3);
        reversed.extend(write("Zebedee", 0.0, 10.0));
        assert_eq!(count("Zebedee Quill", &reversed), 1);
        reversed.reverse();
        assert_eq!(count("Zebedee Quill", &reversed), 1);
    }

    #[test]
    fn counts_each_place_once() {
        assert_eq!(count("anna", &write("anna Hannah anna", 0.0, 0.0)), 3);
        assert_eq!(count("", &write("anna", 0.0, 0.0)), 0);
    }
}
