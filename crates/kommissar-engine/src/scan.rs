//! Joins format crates and detectors, which do not know each other.
//!
//! A scan has stages. Only the quick one exists so far. The language scan and
//! text recognition will take [`Contents::pages`] as their work lists and
//! [`Contents::hidden`] and the quick findings as their seeds. Until then they
//! are reported as not run.

use kommissar_detect::Scanner;
use kommissar_model::{Contents, Entity, Finding, Kind, Passage, Scan, Stage};

pub(crate) fn scan(contents: Contents, kinds: &[Kind]) -> Scan {
    let findings = quick(&contents.passages, kinds);
    let mut not_run = Vec::new();
    if contents.pages.iter().any(|p| p.language) {
        not_run.push(Stage::Language);
    }
    if contents.pages.iter().any(|p| p.ocr) {
        not_run.push(Stage::Ocr);
    }
    Scan {
        // The language scan will say who is who. Until then every finding is on
        // its own.
        entities: Entity::group(findings.len(), &[]),
        findings,
        pages: contents.pages,
        hidden: contents.hidden,
        not_run,
        not_checked: contents.not_checked,
    }
}

/// Searches every passage and gathers equal texts into one finding.
fn quick(passages: &[Passage], kinds: &[Kind]) -> Vec<Finding> {
    let scanner = Scanner::new(kinds);
    let mut findings: Vec<Finding> = Vec::new();
    let mut known = std::collections::HashMap::new();
    for passage in passages {
        for detection in scanner.scan(&passage.text) {
            let text = &passage.text[detection.range.clone()];
            let index = *known.entry(text).or_insert_with(|| {
                findings.push(Finding {
                    kind: detection.kind,
                    text: text.into(),
                    places: vec![],
                });
                findings.len() - 1
            });
            findings[index]
                .places
                .push(passage.locate(&detection.range));
        }
    }
    findings
}
