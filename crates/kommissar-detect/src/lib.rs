//! Finds personal data in text.
//!
//! **This is a placeholder.** A few patterns stand in for the real scanner so
//! that everything around it can be built. They do not validate what they
//! find, and they do not find names.
//!
//! Detectors see only text. They know nothing about file formats, and report
//! byte ranges that the caller maps back to places in the document.

use std::ops::Range;

use kommissar_model::Kind;
use regex::Regex;

/// Something that looks like personal data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    /// What it looks like.
    pub kind: Kind,
    /// Where it is, in bytes.
    pub range: Range<usize>,
}

/// A set of detectors, ready for use on any number of texts.
#[derive(Debug)]
pub struct Scanner {
    patterns: Vec<(Kind, Regex)>,
}

impl Scanner {
    /// Prepares the detectors for `kinds`.
    #[must_use]
    pub fn new(kinds: &[Kind]) -> Self {
        let pattern = |kind: &Kind| {
            // The patterns are constant, and the tests use every one.
            #[allow(clippy::expect_used)]
            let regex = Regex::new(pattern(*kind)).expect("valid pattern");
            (*kind, regex)
        };
        Self {
            patterns: kinds.iter().map(pattern).collect(),
        }
    }

    /// Finds everything in `text`, in order and without overlaps. Where two
    /// detections overlap, the longer one is kept.
    #[must_use]
    pub fn scan(&self, text: &str) -> Vec<Detection> {
        let mut all: Vec<Detection> = Vec::new();
        for (kind, regex) in &self.patterns {
            all.extend(regex.find_iter(text).map(|m| Detection {
                kind: *kind,
                range: m.range(),
            }));
        }
        all.sort_by_key(|d| std::cmp::Reverse(d.range.len()));
        let mut kept: Vec<Detection> = Vec::new();
        for detection in all {
            let r = &detection.range;
            if kept
                .iter()
                .all(|k| r.end <= k.range.start || k.range.end <= r.start)
            {
                kept.push(detection);
            }
        }
        kept.sort_by_key(|d| d.range.start);
        kept
    }
}

fn pattern(kind: Kind) -> &'static str {
    match kind {
        Kind::Email => r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+",
        Kind::Phone => r"(?:\+\d{1,3}|\b0)(?:[\s()-]{0,2}\d){8,12}\b",
        Kind::NationalInsurance => {
            r"(?i)\b[A-CEGHJ-PR-TW-Z][A-CEGHJ-NPR-TW-Z](?:\s?\d{2}){3}\s?[A-D]\b"
        }
        Kind::NhsNumber => r"\b\d{3}[\s-]?\d{3}[\s-]?\d{4}\b",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(text: &str) -> Vec<(Kind, &str)> {
        let found = Scanner::new(Kind::ALL).scan(text);
        found
            .into_iter()
            .map(|d| (d.kind, &text[d.range]))
            .collect()
    }

    #[test]
    fn finds_each_kind() {
        let text =
            "Write to z.quill@example.org or 01632 960 123,\nNI qq 12 34 56 c, NHS 943 476\n5919.";
        assert_eq!(
            find(text),
            [
                (Kind::Email, "z.quill@example.org"),
                (Kind::Phone, "01632 960 123"),
                (Kind::NhsNumber, "943 476\n5919"),
            ]
        );
        assert_eq!(
            find("AB 12 34 56 C"),
            [(Kind::NationalInsurance, "AB 12 34 56 C")]
        );
    }

    #[test]
    fn overlaps_are_reported_once() {
        assert_eq!(
            find("+44 943 476 5919"),
            [(Kind::Phone, "+44 943 476 5919")]
        );
    }

    #[test]
    fn looks_only_for_what_was_asked() {
        assert!(
            Scanner::new(&[Kind::Phone])
                .scan("a@example.org")
                .is_empty()
        );
    }
}
