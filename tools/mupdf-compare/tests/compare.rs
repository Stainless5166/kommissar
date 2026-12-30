//! These tests need `mutool` on the PATH and fail without it.

use std::fs;
use std::path::PathBuf;

/// Writes a PDF whose pages have the given content streams.
fn pdf(name: &str, pages: &[&str]) -> PathBuf {
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 4 + i * 2))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]>>",
            pages.len(),
            kids.join(" ")
        ),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
    ];
    for (i, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 200]/Contents {} 0 R/Resources<</Font<</F 3 0 R>>>>>>",
            5 + i * 2
        ));
        objects.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let xref = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        out += &format!("{offset:010} 00000 n \n");
    }
    out += &format!(
        "trailer<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, out).unwrap();
    path
}

const ORIGINAL: &str = "BT /F 12 Tf 20 100 Td (Patient ) Tj (Zebedee Quill) Tj ET BT /F 12 Tf 20 60 Td (Seen on Monday) Tj ET";
const REDACTED: &str =
    "BT /F 12 Tf 20 100 Td (Patient ) Tj ET BT /F 12 Tf 20 60 Td (Seen on Monday) Tj ET";

fn failures(name: &str, original: &[&str], candidate: &[&str]) -> Vec<String> {
    let original = pdf(&format!("{name}-original.pdf"), original);
    let candidate = pdf(&format!("{name}-candidate.pdf"), candidate);
    mupdf_compare::compare(&original, &candidate, &["Zebedee Quill".into()])
        .unwrap()
        .failures
}

fn assert_only(failures: &[String], expected: &str) {
    assert!(!failures.is_empty(), "nothing was reported");
    assert!(
        failures.iter().all(|f| f.contains(expected)),
        "{failures:?}"
    );
}

#[test]
fn accepts_removed_text() {
    assert_eq!(failures("good", &[ORIGINAL], &[REDACTED]), [""; 0]);
}

#[test]
fn accepts_removed_text_with_a_box_over_it() {
    let boxed = format!("{REDACTED} 65 97 72 12 re f");
    assert_eq!(failures("boxed", &[ORIGINAL], &[&boxed]), [""; 0]);
}

#[test]
fn rejects_a_box_drawn_over_text() {
    let covered = format!("{ORIGINAL} 65 97 72 12 re f");
    assert_only(
        &failures("covered", &[ORIGINAL], &[&covered]),
        "still readable",
    );
}

#[test]
fn rejects_a_leak_on_a_later_page() {
    let found = failures("page2", &[ORIGINAL, ORIGINAL], &[REDACTED, ORIGINAL]);
    assert_only(&found, "page 2: \"Zebedee Quill\" is still readable");
}

#[test]
fn rejects_lost_text() {
    let found = failures(
        "lost",
        &[ORIGINAL],
        &["BT /F 12 Tf 20 100 Td (Patient ) Tj ET"],
    );
    assert!(
        found
            .iter()
            .any(|f| f.contains("text lost or moved: \"SeenonMonday\"")),
        "{found:?}"
    );
}

#[test]
fn rejects_moved_text() {
    let moved = REDACTED.replace("20 60 Td", "26 60 Td");
    let found = failures("moved", &[ORIGINAL], &[&moved]);
    for expected in ["lost or moved", "was not there", "pixels differ"] {
        assert!(found.iter().any(|f| f.contains(expected)), "{found:?}");
    }
}

#[test]
fn rejects_a_missing_page() {
    assert_only(
        &failures("count", &[ORIGINAL, ORIGINAL], &[REDACTED]),
        "page count",
    );
}

#[test]
fn reports_an_error_when_the_term_is_not_in_the_original() {
    let file = pdf("absent.pdf", &[REDACTED]);
    assert!(mupdf_compare::compare(&file, &file, &["Zebedee Quill".into()]).is_err());
}

#[test]
fn the_original_decides_and_not_mupdfs_redaction() {
    // Characters this close reach into the area of a match, and MuPDF takes
    // them away with it.
    let tight = "BT /F 12 Tf -1 Tc 20 100 Td (OOZebedee QuillOO) Tj ET";
    let original = pdf("tight-original.pdf", &[tight]);
    let compare = |candidate: &str| {
        let candidate = pdf("tight-candidate.pdf", &[candidate]);
        mupdf_compare::compare(&original, &candidate, &["Zebedee Quill".into()]).unwrap()
    };
    // The widths in Helvetica are 9.336 for an O and 74.7 for the name, each less
    // 1 per character.
    let kept = "BT /F 12 Tf -1 Tc 20 100 Td (OO) Tj 78.372 0 Td (OO) Tj ET";
    let report = compare(kept);
    assert_eq!(report.failures, [""; 0]);
    assert!(
        report.notes.iter().any(|n| n.contains("next to terms")),
        "{report:?}"
    );
    // The same loss is a failure in the candidate.
    let report = compare("BT /F 12 Tf -1 Tc 20 100 Td (OO) Tj ET");
    assert!(
        report.failures[0].contains("text lost or moved: \"OO\""),
        "{report:?}"
    );
}
