//! Finds terms in drawn text.
//!
//! A PDF has no words or lines, only characters at positions, and a name can
//! be drawn in pieces and in any order. So the text is searched twice: in the
//! order it was drawn, and in the order it appears on the page.

use std::cmp::Ordering;
use std::ops::Range;

use aho_corasick::AhoCorasick;
use kommissar_model::Refusal;
use unicode_normalization::UnicodeNormalization;

use crate::analyse::Glyph;
use crate::{Result, number};

/// Shortest term, in characters, that is looked for in data.
const SHORTEST_IN_DATA: usize = 4;

pub(crate) struct Terms {
    /// In simplified form. Can be empty.
    texts: Vec<String>,
    /// Finds all terms at once. Its patterns are the terms, by index.
    search: AhoCorasick,
}

pub(crate) struct Matches {
    /// Matches per term.
    pub counts: Vec<u32>,
    /// For each character, whether it belongs to a match.
    pub matched: Vec<bool>,
}

impl Terms {
    pub fn new<'a>(terms: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        let texts: Vec<String> = terms.into_iter().map(|t| simplify(t).collect()).collect();
        // Fails only if there are far too many.
        let search = AhoCorasick::new(&texts).map_err(|_| Refusal::TooLarge)?;
        Ok(Self { texts, search })
    }

    /// Whether there is nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.texts.iter().all(String::is_empty)
    }

    pub fn find(&self, glyphs: &[Glyph], skip: impl Fn(usize) -> bool) -> Matches {
        let drawn: Vec<usize> = (0..glyphs.len()).filter(|i| !skip(*i)).collect();
        let visual = lines(glyphs, &drawn).concat();
        let mut found: Vec<Vec<Vec<usize>>> = vec![Vec::new(); self.texts.len()];
        for order in [&drawn, &visual] {
            let (text, owners) = characters(glyphs, order);
            for (term, range) in self.occurrences(&text) {
                let mut owners = owners[range].to_vec();
                owners.sort_unstable();
                owners.dedup();
                found[term].push(owners);
            }
        }
        let mut matched = vec![false; glyphs.len()];
        let mut count = |found: &mut Vec<Vec<usize>>| {
            found.sort();
            found.dedup();
            found.iter().flatten().for_each(|i| matched[*i] = true);
            number(found.len())
        };
        let counts = found.iter_mut().map(&mut count).collect();
        Matches { counts, matched }
    }

    /// Whether data contains a term. Very short terms are ignored, because
    /// they occur everywhere by chance.
    pub fn occur_in(&self, data: &str) -> bool {
        let text: String = simplify(data).collect();
        let long = |term: usize| self.texts[term].chars().count() >= SHORTEST_IN_DATA;
        self.occurrences(&text).any(|(term, _)| long(term))
    }

    /// Whether a piece of text has a term as one of its words.
    pub fn is_word_in(&self, text: &str) -> bool {
        !text.chars().any(char::is_control)
            && text.split(|c: char| !c.is_alphanumeric()).any(|word| {
                let word: String = simplify(word).collect();
                !word.is_empty() && self.texts.contains(&word)
            })
    }

    /// Every occurrence of every term in simplified text, overlapping or not.
    fn occurrences<'a>(
        &'a self,
        text: &'a str,
    ) -> impl Iterator<Item = (usize, Range<usize>)> + 'a {
        let all = self.search.find_overlapping_iter(text);
        all.filter(|m| !m.is_empty())
            .map(|m| (m.pattern().as_usize(), m.range()))
    }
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

/// The simplified text of the glyphs in `order`, and the glyph of every byte.
fn characters(glyphs: &[Glyph], order: &[usize]) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut owners = Vec::new();
    for &index in order {
        text.extend(simplify(glyphs[index].text.as_deref().unwrap_or("")));
        owners.resize(text.len(), index);
    }
    (text, owners)
}

/// Sorts glyphs into lines, and lines into reading order.
pub(crate) fn lines(glyphs: &[Glyph], indices: &[usize]) -> Vec<Vec<usize>> {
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
    let mut lines = Vec::new();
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
        lines.push(line.iter().map(|p| p.index).collect());
        rest = after;
    }
    lines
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
            unseen: None,
        }
    }

    fn write(text: &str, x: f64, y: f64) -> Vec<Glyph> {
        let place = |(i, c): (u32, char)| glyph(c, x + 5.0 * f64::from(i), y);
        (0..).zip(text.chars()).map(place).collect()
    }

    fn count(term: &str, glyphs: &[Glyph]) -> u32 {
        Terms::new([term]).unwrap().find(glyphs, |_| false).counts[0]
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
