//! Finds terms in drawn text.
//!
//! A PDF has no words or lines, only characters at positions, and a name can
//! be drawn in pieces and in any order. So the text is searched twice: in the
//! order it was drawn, and in the order it appears on the page.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;

use aho_corasick::AhoCorasick;
use hayro_interpret::kurbo::Rect;
use kommissar_model::{Area, Job, Refusal, Target};
use unicode_normalization::UnicodeNormalization;

use crate::analyse::Glyph;
use crate::{Result, number};

/// Shortest term, in characters, that is looked for in data.
const SHORTEST_IN_DATA: usize = 4;

pub(crate) struct Terms {
    /// In simplified form. Can be empty.
    texts: Vec<String>,
    rules: Vec<Rule>,
    /// Finds all terms at once. Its patterns are the terms, by index.
    search: AhoCorasick,
}

/// What to do with the occurrences of a text.
struct Rule {
    keep: bool,
    /// Only the occurrences in one of these, if there are any.
    places: Vec<Area>,
    /// For each byte of the simplified text, whether its character stays.
    kept_bytes: Vec<bool>,
}

#[derive(Default)]
pub(crate) struct Matches {
    /// Matches per term from which something has to go.
    pub counts: Vec<u32>,
    /// Matches per term, including those inside a text that is kept.
    pub present: Vec<u32>,
    /// For each character, whether it has to go.
    pub matched: Vec<bool>,
}

/// One occurrence of a text: its characters in ascending order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Occurrence {
    glyphs: Vec<usize>,
    /// Those of them that go.
    going: Vec<usize>,
}

impl Terms {
    /// The texts of a job: what goes, in the order of [`Job::texts`], then what
    /// stays.
    pub fn of(job: &Job) -> Result<Self> {
        let remove = job.texts().map(|t| (t, false));
        let terms = Self::new(remove.chain(job.keep.iter().map(|t| (t, true))))?;
        // A text without letters or digits would silently do nothing.
        if job.texts().next().is_some() && terms.is_empty() {
            return Err(Refusal::BadJob);
        }
        Ok(terms)
    }

    pub fn new<'a>(targets: impl IntoIterator<Item = (&'a Target, bool)>) -> Result<Self> {
        let mut texts = Vec::new();
        let mut rules = Vec::new();
        for (target, keep) in targets {
            let text: String = simplify(&target.text).collect();
            rules.push(Rule {
                keep,
                places: target.places.clone(),
                kept_bytes: kept_bytes(target, &text)?,
            });
            texts.push(text);
        }
        // Fails only if there are far too many.
        let search = AhoCorasick::new(&texts).map_err(|_| Refusal::TooLarge)?;
        Ok(Self {
            texts,
            rules,
            search,
        })
    }

    /// The texts that must not be anywhere in a finished file, so without those
    /// that stay in some places or as part of something else.
    pub fn without_exceptions(&self, job: &Job) -> Result<Self> {
        let kept: Vec<&String> = (self.texts.iter().zip(&self.rules))
            .filter(|(_, rule)| rule.keep)
            .map(|(text, _)| text)
            .collect();
        let strict = job.texts().zip(&self.texts).filter(|(target, text)| {
            target.places.is_empty() && !kept.iter().any(|k| k.contains(*text))
        });
        Self::new(strict.map(|(target, _)| (target, false)))
    }

    /// Whether there is nothing to remove.
    pub fn is_empty(&self) -> bool {
        let mut texts = self.texts.iter().zip(&self.rules);
        texts.all(|(text, rule)| rule.keep || text.is_empty())
    }

    /// Decides about every character of a page.
    pub fn find(&self, page: u32, glyphs: &[Glyph], skip: impl Fn(usize) -> bool) -> Matches {
        let found = self.search_page(page, glyphs, skip);
        // Which kept texts each character belongs to.
        let mut kept: HashMap<usize, Vec<(&[usize], bool)>> = HashMap::new();
        for (rule, occurrences) in self.rules.iter().zip(&found) {
            for occurrence in occurrences.iter().filter(|_| rule.keep) {
                for glyph in &occurrence.glyphs {
                    let entry = (occurrence.glyphs.as_slice(), !rule.places.is_empty());
                    kept.entry(*glyph).or_default().push(entry);
                }
            }
        }
        let mut matches = Matches {
            matched: vec![false; glyphs.len()],
            ..Matches::default()
        };
        for (rule, occurrences) in self.rules.iter().zip(&found).filter(|(r, _)| !r.keep) {
            let placed = !rule.places.is_empty();
            let is_kept = |glyphs: &[usize]| {
                let around = glyphs.first().and_then(|g| kept.get(g));
                around.into_iter().flatten().any(|(outer, outer_placed)| {
                    let contains = glyphs.iter().all(|g| outer.binary_search(g).is_ok());
                    contains && (*outer_placed || !placed)
                        // The same text: only the narrower choice can keep it.
                        && (outer.len() > glyphs.len() || (*outer_placed && !placed))
                })
            };
            let mut count = 0;
            for occurrence in occurrences.iter().filter(|o| !is_kept(&o.glyphs)) {
                count += u32::from(!occurrence.going.is_empty());
                for glyph in &occurrence.going {
                    matches.matched[*glyph] = true;
                }
            }
            matches.counts.push(count);
            matches.present.push(number(occurrences.len()));
        }
        matches
    }

    /// The characters of every occurrence of the first text.
    pub fn occurrences_of_first(&self, page: u32, glyphs: &[Glyph]) -> Vec<Vec<usize>> {
        let found = self.search_page(page, glyphs, |_| false).into_iter().next();
        let glyphs = found.into_iter().flatten().map(|o| o.glyphs);
        glyphs.collect()
    }

    /// Every occurrence of each text, in the places where it is wanted.
    fn search_page(
        &self,
        page: u32,
        glyphs: &[Glyph],
        skip: impl Fn(usize) -> bool,
    ) -> Vec<Vec<Occurrence>> {
        let drawn: Vec<usize> = (0..glyphs.len()).filter(|i| !skip(*i)).collect();
        let visual = lines(glyphs, &drawn).concat();
        let mut found: Vec<Vec<Occurrence>> = self.texts.iter().map(|_| vec![]).collect();
        for order in [&drawn, &visual] {
            let (text, owners) = characters(glyphs, order);
            for (term, range) in self.occurrences(&text) {
                let rule = &self.rules[term];
                let owners = &owners[range];
                let bytes = owners.iter().zip(&rule.kept_bytes);
                // A ligature goes unless all of it stays.
                let mut going: Vec<usize> = bytes.filter(|(_, k)| !**k).map(|(g, _)| *g).collect();
                let mut glyphs_of = owners.to_vec();
                for list in [&mut going, &mut glyphs_of] {
                    list.sort_unstable();
                    list.dedup();
                }
                if rule.applies_at(page, glyphs, &glyphs_of) {
                    found[term].push(Occurrence {
                        glyphs: glyphs_of,
                        going,
                    });
                }
            }
        }
        for occurrences in &mut found {
            occurrences.sort();
            occurrences.dedup();
        }
        found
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

impl Rule {
    fn applies_at(&self, page: u32, glyphs: &[Glyph], occurrence: &[usize]) -> bool {
        self.places.is_empty()
            || occurrence.iter().any(|glyph| {
                let glyph = &glyphs[*glyph];
                let centre = glyph.transform.transform_rect_bbox(glyph.cell()).center();
                self.places
                    .iter()
                    .any(|a| a.page == page && Rect::new(a.x0, a.y0, a.x1, a.y1).contains(centre))
            })
    }
}

/// Maps the characters that stay to the simplified text.
fn kept_bytes(target: &Target, simplified: &str) -> Result<Vec<bool>> {
    if target.kept_characters.is_empty() {
        return Ok(vec![false; simplified.len()]);
    }
    let mut bytes = Vec::new();
    for (index, character) in (0..).zip(target.text.chars()) {
        let kept = target.kept_characters.contains(&index);
        let length: usize = simplify(character.encode_utf8(&mut [0; 4]))
            .map(char::len_utf8)
            .sum();
        bytes.resize(bytes.len() + length, kept);
    }
    // They differ if characters only have a meaning together.
    if bytes.len() == simplified.len() {
        Ok(bytes)
    } else {
        Err(Refusal::BadJob)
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
    use hayro_interpret::kurbo::Affine;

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
        let terms = Terms::new([(&term.into(), false)]).unwrap();
        terms.find(1, glyphs, |_| false).counts[0]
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
