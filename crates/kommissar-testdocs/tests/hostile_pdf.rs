//! Checks the generator itself. Needs `pdftotext`, `pdfinfo`, `pdfdetach` and
//! `mutool`, which are in the development container.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::Command;

use kommissar_testdocs::{PDF_MARKERS, hostile_pdf, marker};

fn file(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, hostile_pdf()).unwrap();
    path.to_str().unwrap().into()
}

/// Runs a tool and returns its output and its warnings.
fn run(program: &str, args: &[&str]) -> (String, String) {
    let out = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
    assert!(out.status.success(), "{program}: {}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

#[test]
fn every_marker_is_in_the_file() {
    let pdf = String::from_utf8(hostile_pdf()).unwrap();
    for (place, surname) in PDF_MARKERS {
        // This one is split in two on purpose; readers have to join it.
        if *place != "text split across fonts" {
            assert!(pdf.contains(surname), "{place}");
        }
    }
}

#[test]
fn readers_see_the_markers_where_they_should() {
    let path = file("readers.pdf");
    let (text, warnings) = run("pdftotext", &[&path, "-"]);
    assert_eq!(warnings, "", "Poppler thinks the file is damaged");
    for place in [
        "page text",
        "invisible text",
        "text split across fonts",
        "nested content block",
    ] {
        assert!(text.contains(&marker(place)), "{place}: {text}");
    }
    assert!(!text.contains(&marker("earlier revision")));

    assert!(
        run("pdfinfo", &[&path])
            .0
            .contains(&marker("document information"))
    );
    assert!(
        run("pdfinfo", &["-meta", &path])
            .0
            .contains(&marker("XMP metadata"))
    );
    assert!(
        run("pdfinfo", &["-js", &path])
            .0
            .contains(&marker("JavaScript"))
    );
    assert!(
        run("mutool", &["show", &path, "18"])
            .0
            .contains(&marker("alternative text"))
    );
    assert!(run("pdfdetach", &["-list", &path]).0.contains("note.txt"));
    assert!(
        run("mutool", &["show", &path, "outline"])
            .0
            .contains(&marker("bookmark"))
    );
}

#[test]
fn mupdf_opens_it_without_repairs() {
    let path = file("mupdf.pdf");
    let (_, warnings) = run("mutool", &["draw", "-F", "txt", "-o", "/dev/null", &path]);
    assert!(
        !warnings.contains("repair") && !warnings.contains("error"),
        "{warnings}"
    );
}
