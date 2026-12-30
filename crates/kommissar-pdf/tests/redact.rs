//! Redacts awkward documents and reads the results with other programs.
//!
//! Needs `pdftotext`, `pdftoppm`, `mutool` and, for PDFium, `python3` with the
//! module `pypdfium2`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use kommissar_model::{
    Area, Dropped, HiddenKind, Job, Obstacle, Position, Refusal, Report, Selection, Target,
};
use kommissar_pdf::{Viewer, contents, redact, verify};
use kommissar_testdocs::{FIRST_NAME, PDF_MARKERS, Pdf, hostile_pdf, marker};

const NAME: &str = "Zebedee Quill";

fn terms(terms: &[&str]) -> Job {
    Job {
        terms: terms.iter().map(|t| (*t).into()).collect(),
        ..Job::default()
    }
}

fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Job {
    let page = 1;
    Job {
        areas: vec![Area {
            page,
            x0,
            y0,
            x1,
            y1,
        }],
        ..Job::default()
    }
}

/// A one-page, 200 by 100 point document. `resources` go next to the fonts,
/// which are /H (Helvetica) and /T (Times). `more` are objects from number 10.
fn page(content: &str, resources: &str, more: &[(&str, &str)]) -> Vec<u8> {
    page_with("", content, resources, more)
}

fn page_with(entries: &str, content: &str, resources: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let mut pdf = Pdf::default();
    pdf.object(1, "<</Type/Catalog/Pages 2 0 R>>");
    pdf.object(2, "<</Type/Pages/Kids[3 0 R]/Count 1>>");
    pdf.object(
        3,
        &format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R{entries}\
             /Resources<</Font<</H 5 0 R/T 6 0 R>>{resources}>>>>"
        ),
    );
    pdf.stream(4, "", content);
    pdf.object(
        5,
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    );
    pdf.object(
        6,
        "<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding>>",
    );
    for (number, (dict, data)) in (10..).zip(more) {
        if data.is_empty() {
            pdf.object(number, dict);
        } else {
            pdf.stream(number, dict, data);
        }
    }
    pdf.finish()
}

fn run(program: &str, args: &[&str]) -> Vec<u8> {
    let out = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{program}: {errors}");
    let harmless = |l: &str| l.contains("ICC support") || l.trim().is_empty();
    assert!(errors.lines().all(harmless), "{program}: {errors}");
    out.stdout
}

fn save(bytes: &[u8]) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "{}-{}.pdf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().into()
}

const PDFIUM: &str = "import sys, pypdfium2
for page in pypdfium2.PdfDocument(sys.argv[1]):
    sys.stdout.buffer.write(page.get_textpage().get_text_range().encode())";

/// The text three other programs see, without spaces: Poppler, `MuPDF` and `PDFium`.
fn text(bytes: &[u8]) -> [String; 3] {
    let path = save(bytes);
    [
        run("pdftotext", &["-raw", &path, "-"]),
        run("mutool", &["draw", "-q", "-F", "txt", &path]),
        run("python3", &["-c", PDFIUM, &path]),
    ]
    .map(|t| String::from_utf8_lossy(&t).split_whitespace().collect())
}

/// Grey levels as drawn by Poppler, one pixel per point.
struct Picture {
    width: usize,
    pixels: Vec<u8>,
}

impl Picture {
    fn of(bytes: &[u8]) -> Self {
        let image = run("pdftoppm", &["-cropbox", "-r", "72", "-gray", &save(bytes)]);
        let mut parts = image.splitn(4, |b| *b == b'\n');
        parts.next();
        let size = String::from_utf8(parts.next().unwrap().to_vec()).unwrap();
        let width = size.split(' ').next().unwrap().parse().unwrap();
        parts.next();
        Self {
            width,
            pixels: parts.next().unwrap().to_vec(),
        }
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x]
    }
}

fn clean(input: &[u8], job: &Job) -> (Vec<u8>, Report) {
    let (output, report) = redact(input, job).unwrap();
    assert!(verify(&output, job).unwrap().is_clean());
    (output, report)
}

#[test]
fn removes_every_marker_from_the_hostile_pdf() {
    let names: Vec<String> = PDF_MARKERS.iter().map(|(place, _)| marker(place)).collect();
    let job = Job {
        terms: names.into_iter().map(Into::into).collect(),
        ..Job::default()
    };
    let before = verify(&hostile_pdf(), &job).unwrap();
    assert!(before.terms_in_hidden_data && before.has_hidden_parts);
    assert_eq!(before.pages_with_terms, [1]);

    let (output, report) = clean(&hostile_pdf(), &job);
    for text in text(&output) {
        assert!(text.contains("Patient,seenonMonday"), "{text}");
        assert!(text.contains("Nested"), "{text}");
        assert!(!text.contains(FIRST_NAME), "{text}");
    }
    // Decompressed by a third party, so that nothing depends on our own reader.
    let path = save(&output);
    let mut plain = String::from_utf8_lossy(&run("mutool", &["show", &path, "grep"])).into_owned();
    let objects = plain.lines().filter(|l| l.contains(" obj ")).count();
    for number in (1..=objects).map(|n| n.to_string()) {
        let object = run("mutool", &["show", &path, &number]);
        if String::from_utf8_lossy(&object).contains("\nstream") {
            let data = run("mutool", &["show", "-b", &path, &number]);
            plain += &String::from_utf8_lossy(&data);
        }
    }
    assert!(plain.contains("BT"), "no page content was read");
    assert!(!plain.contains(FIRST_NAME));
    for (place, surname) in PDF_MARKERS {
        assert!(!plain.contains(surname), "{place}");
    }
    use Dropped::{
        Annotations, Attachments, Bookmarks, FormFields, Layers, Metadata, Scripts, Structure,
    };
    assert_eq!(
        report.dropped,
        [
            Metadata,
            Attachments,
            Scripts,
            Bookmarks,
            FormFields,
            Annotations,
            Structure,
            Layers
        ]
    );
}

#[test]
fn hidden_parts_go_even_when_the_job_is_about_something_else() {
    let (output, _) = clean(&hostile_pdf(), &terms(&["Monday"]));
    let everything = terms(&[
        "Layerby",
        "Altringham",
        "Fieldhouser",
        "Notewell",
        "Replyton",
        "Markbury",
        "Clipstone",
        "Scriptley",
        "Infoworth",
        "Exempleton",
        "Orphanage",
        "Pastmore",
    ]);
    assert!(verify(&output, &everything).unwrap().is_clean());
    // What was visible stays visible, including the form field.
    for text in text(&output) {
        for place in [
            "page text",
            "text split across fonts",
            "form field appearance",
        ] {
            let name: String = marker(place).split_whitespace().collect();
            assert!(text.contains(&name), "{place}: {text}");
        }
    }
}

#[test]
fn text_around_a_removed_name_does_not_move() {
    let content = "BT /H 12 Tf 1.5 Tc 4 Tw 80 Tz 10 50 Td [(Dear Zebedee) -300 ( Quill, hello)] TJ ( again) Tj \
                   T* 14 TL (next) ' 2 1 (Zebedee Quill last) \" ET";
    let input = page(content, "", &[]);
    let (output, report) = clean(&input, &terms(&[NAME]));
    assert_eq!(report.term_matches, [2]);
    let positions = |bytes: &[u8]| {
        let html = run("pdftotext", &["-bbox", &save(bytes), "-"]);
        let html = String::from_utf8(html).unwrap();
        let line = |word: &str| {
            let line = html.lines().find(|l| l.contains(&format!(">{word}<")));
            line.unwrap_or_else(|| panic!("{word}: {html}"))
                .trim()
                .to_string()
        };
        ["hello", "again", "next", "last"].map(line)
    };
    let number = |line: &str| -> f64 { line.split('"').nth(1).unwrap().parse().unwrap() };
    for (before, after) in positions(&input).iter().zip(positions(&output)) {
        assert!(
            (number(before) - number(&after)).abs() < 0.01,
            "{before} {after}"
        );
    }
}

#[test]
fn one_use_of_shared_content_can_change_alone() {
    let content = "q /F Do Q q 1 0 0 1 0 -40 cm /F Do Q";
    let form = "/Type/XObject/Subtype/Form/BBox[0 0 200 100]/Resources<</Font<</H 5 0 R>>>>";
    let inner = "BT /H 12 Tf 10 70 Td (Zebedee Quill) Tj ET";
    let input = page(content, "/XObject<</F 10 0 R>>", &[(form, inner)]);
    // The second use is drawn 40 points lower.
    let (output, _) = clean(&input, &area(0.0, 55.0, 200.0, 80.0));
    for text in text(&output) {
        assert_eq!(text, "ZebedeeQuill");
    }
    let (output, report) = clean(&input, &terms(&[NAME]));
    assert_eq!(report.term_matches, [2]);
    assert_eq!(text(&output), ["", "", ""]);
}

#[test]
fn areas_follow_rotation_and_cropping() {
    let content = "BT /H 12 Tf 60 45 Td (secret) Tj ET BT /H 12 Tf 60 75 Td (public) Tj ET";
    // Rotated by 90 degrees and cropped, the page is 60 wide and 150 high. The
    // word starts at (x - 0) = 45 - 20 from the left and 60 - 40 from the top.
    let input = page_with("/Rotate 90/CropBox[40 20 190 80]", content, "", &[]);
    let (output, _) = clean(&input, &area(20.0, 15.0, 40.0, 60.0));
    for text in text(&output) {
        assert_eq!(text, "public");
    }
    let picture = Picture::of(&output);
    assert_eq!(picture.width, 60);
    assert!(picture.at(30, 40) < 10 && picture.at(10, 40) > 245);
}

#[test]
fn image_pixels_under_an_area_are_erased() {
    // 4 by 1 pixels: white, grey, white, grey. Drawn 200 points wide.
    let image = "/Type/XObject/Subtype/Image/Width 4/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray/Filter/ASCIIHexDecode";
    let input = page(
        "q 200 0 0 100 0 0 cm /I Do Q",
        "/XObject<</I 10 0 R>>",
        &[(image, "FF80FF80>")],
    );
    let (output, report) = clean(&input, &area(60.0, 10.0, 90.0, 20.0));
    assert_eq!(
        (
            report.images_erased,
            &report.not_checked.pages_with_images[..]
        ),
        (1, &[1][..])
    );
    // The whole second pixel is gone from the file, not just the covered part.
    let picture = Picture::of(&output);
    let row = [25, 75, 125, 175].map(|x| picture.at(x, 80));
    assert_eq!(row, [255, 0, 255, 128]);
}

#[test]
fn inline_images_and_stencils_are_erased_too() {
    let content = "1 0 0 rg q 100 0 0 100 0 0 cm BI /W 8 /H 1 /IM true /BPC 1 /F /AHx ID 0F> EI Q \
                   q 100 0 0 100 100 0 cm BI /W 2 /H 1 /CS /G /BPC 8 /F /AHx ID 40C0> EI Q";
    let input = page(content, "", &[]);
    let before = Picture::of(&input);
    let (output, report) = clean(&input, &area(80.0, 10.0, 120.0, 20.0));
    assert_eq!(report.images_erased, 2);
    let after = Picture::of(&output);
    // Untouched parts look the same: painted and unpainted stencil, grey pixel.
    for x in [20, 180] {
        assert_eq!(before.at(x, 80), after.at(x, 80), "at {x}");
    }
    assert_eq!(after.at(125, 80), 0);
}

#[test]
fn artwork_goes_but_borders_and_backgrounds_stay() {
    let content = "0.8 g 0 0 200 100 re f 0 G 10 10 180 80 re S \
                   20 40 m 40 70 60 70 80 40 c S 120 40 m 140 70 160 70 180 40 c S";
    let input = page(content, "", &[]);
    let (output, report) = clean(&input, &area(30.0, 30.0, 70.0, 65.0));
    assert_eq!(report.artwork_removed, 1);
    let content = run(
        "mutool",
        &["show", "-b", &save(&output), "pages/1/Contents"],
    );
    let content = String::from_utf8(content).unwrap();
    assert!(!content.contains("60 70 80 40 c"), "{content}");
    assert!(
        content.contains("160 70 180 40 c") && content.contains("180 80 re"),
        "{content}"
    );
}

#[test]
fn refuses_what_it_cannot_rewrite_and_flattens_on_request() {
    let pattern = "/Type/Pattern/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 200 100]/XStep 200/YStep 100\
                   /Resources<</Font<</H 5 0 R>>>>";
    let input = page(
        "BT /H 12 Tf 10 20 Td (Zebedee Quill) Tj ET /Pattern cs /P scn 0 0 200 100 re f",
        "/Pattern<</P 10 0 R>>",
        &[(pattern, "BT /H 12 Tf 10 70 Td (in a pattern) Tj ET")],
    );
    let mut job = terms(&[NAME]);
    let reason = Obstacle::NestedText;
    assert_eq!(redact(&input, &job), Err(Refusal::Page { page: 1, reason }));

    job.flatten = true;
    let (output, report) = clean(&input, &job);
    assert_eq!((report.flattened, report.term_matches), (vec![1], vec![1]));
    assert_eq!(text(&output), ["", "", ""]);
    let picture = Picture::of(&output);
    assert_eq!((picture.width, picture.at(40, 77)), (200, 0));
}

/// Found in a real file: a clip that is never completed affects what follows.
#[test]
fn boxes_are_drawn_whatever_state_the_page_is_left_in() {
    let content = "q 5 0 0 5 0 0 cm 1 1 1 rg BT /H 2 Tf 2 10 Td (Zebedee) Tj ET 0 0 1 1 re W";
    let (output, _) = clean(&page(content, "", &[]), &terms(&[FIRST_NAME]));
    assert_eq!(Picture::of(&output).at(30, 47), 0);
}

#[test]
fn reports_form_fields_that_have_no_drawing() {
    let field = |value| format!("<</Subtype/Widget/Rect[0 0 90 9]/FT/Tx/V({value})>>");
    for (value, missing) in [("Zebedee", vec![1]), ("", vec![])] {
        let input = page_with("/Annots[10 0 R]", "", "", &[(&field(value), "")]);
        let (_, report) = clean(&input, &terms(&["Zebedee"]));
        assert_eq!(report.pages_with_missing_content, missing);
    }
}

#[test]
fn an_accepted_finding_has_to_be_there() {
    let input = page("BT /H 12 Tf 10 50 Td (Zebedee Quill) Tj ET", "", &[]);
    let mut job = terms(&["Quill"]);
    job.found = vec!["ZEBEDEE".into()];
    let (_, report) = clean(&input, &job);
    assert_eq!(
        (report.term_matches, report.found_matches),
        (vec![1], vec![1])
    );
    job.found.push("somebody else".into());
    assert_eq!(redact(&input, &job), Err(Refusal::FindingMissing));
}

#[test]
fn passages_give_text_and_places() {
    // Drawn from the bottom up, on a rotated page.
    let content = "BT /H 10 Tf 0 1 -1 0 50 10 Tm (below) Tj 1 0 0 1 0 0 Tm \
                   0 1 -1 0 30 10 Tm [(two) -500 (words)] TJ ET";
    let input = page_with("/Rotate 90", content, "", &[]);
    let passages = contents(&input).unwrap().passages;
    assert_eq!(passages[0].text, "two words\nbelow\n");
    let found = passages[0].locate(&(4..9));
    assert_eq!((found.len(), found[0].page), (1, 1));
    // Removing the area removes exactly that word.
    let Area { x0, y0, x1, y1, .. } = found[0];
    let (output, _) = clean(&input, &area(x0, y0, x1, y1));
    assert_eq!(text(&output)[1], "belowtwo");
}

#[test]
fn what_removal_brings_together_is_removed_too() {
    let input = page(
        "BT /H 12 Tf 10 50 Td (Ann a@b.org Smith, and Annie) Tj ET",
        "",
        &[],
    );
    let (output, _) = clean(&input, &terms(&["a@b.org", "Ann Smith"]));
    assert_eq!(text(&output), [",andAnnie"; 3]);
}

#[test]
fn pages_are_sorted_by_what_they_need() {
    let image = "q 9 0 0 9 0 0 cm BI /W 1 /H 1 /CS /G /BPC 8 /F /AHx ID 40> EI Q";
    let letter = "10 10 m 20 60 l 30 10 l 25 10 l 20 40 l 15 10 l 10 10 l f";
    for (content, language, ocr) in [
        ("", false, false),
        (
            "0.9 g 0 0 200 100 re f BT /H 9 Tf (- . -) Tj ET",
            false,
            false,
        ),
        ("BT /H 9 Tf (words) Tj ET 0 0 m 9 9 l S", true, false),
        (image, false, true),
        (letter, false, true),
    ] {
        let page = contents(&page(content, "", &[])).unwrap().pages[0];
        assert_eq!((page.language, page.ocr), (language, ocr), "{content}");
    }
}

/// The place of each occurrence, as a scan or search reports it.
fn places(input: &[u8], text: &str) -> Vec<Area> {
    let found = Viewer::new(input).unwrap().find(text).unwrap();
    found.places.iter().map(|p| p[0]).collect()
}

fn words(pdf: &[u8]) -> String {
    let text = contents(pdf).unwrap().passages[0].text.clone();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn what_is_kept_protects_what_is_inside_it() {
    let content = "BT /F 12 Tf 20 50 Td [(z.) 20 (quill@example.org by Quill)] TJ ET";
    let input = page(content, "", &[]);
    let mut job = terms(&["quill"]);
    job.keep = vec!["z.quill@example.org".into()];
    let (output, report) = clean(&input, &job);
    assert_eq!(words(&output), "z.quill@example.org by");
    assert_eq!(report.term_matches, [1]);

    // The other way round, the longer text goes as a whole.
    let mut job = terms(&["z.quill@example.org"]);
    job.keep = vec!["quill".into()];
    assert_eq!(words(&clean(&input, &job).0), "by Quill");

    // A text that only overlaps protects nothing.
    let mut job = terms(&["by Quill"]);
    job.keep = vec!["example.org by".into()];
    assert_eq!(words(&clean(&input, &job).0), "z.quill@example.org");

    // Accepted, but kept everywhere as part of something else: not missing.
    let input = page("BT /F 12 Tf 20 50 Td (z.quill@example.org) Tj ET", "", &[]);
    let job = Job {
        found: vec!["quill".into()],
        keep: vec!["z.quill@example.org".into()],
        ..Job::default()
    };
    assert_eq!(clean(&input, &job).1.found_matches, [0]);
}

#[test]
fn single_places_can_go_or_stay() {
    let content =
        "BT /F 12 Tf 20 80 Td (Ann one) Tj 0 -20 Td (Ann two) Tj 0 -20 Td (Ann three) Tj ET";
    let input = page(content, "", &[]);
    let places = places(&input, "Ann");
    assert_eq!(places.len(), 3);
    let at = |places: &[Area]| Target {
        places: places.into(),
        ..Target::from("Ann")
    };
    let job = Job {
        found: vec![at(&places[1..2])],
        keep: vec![at(&[places[0], places[2]])],
        ..Job::default()
    };
    let (output, report) = clean(&input, &job);
    assert_eq!(words(&output), "Ann one two Ann three");
    assert_eq!(report.found_matches, [1]);
    // The same as an exception to a term for the whole document.
    let mut job = terms(&["ann"]);
    job.keep = vec![at(&places[..1])];
    assert_eq!(words(&clean(&input, &job).0), "Ann one two three");
    // A place where the text is not.
    let mut elsewhere = places[1];
    elsewhere.y0 += 500.0;
    elsewhere.y1 += 500.0;
    let job = Job {
        found: vec![at(&[places[0], elsewhere])],
        ..Job::default()
    };
    assert_eq!(redact(&input, &job), Err(Refusal::FindingMissing));
}

#[test]
fn an_initial_can_stay() {
    let input = page(
        "BT /F 12 Tf 20 50 Td (Dear Zebedee Quill, hello) Tj ET",
        "",
        &[],
    );
    let job = Job {
        terms: vec![Target {
            kept_characters: vec![8],
            ..Target::from("Zebedee Quill")
        }],
        ..Job::default()
    };
    let (output, report) = clean(&input, &job);
    assert_eq!(words(&output), "Dear Q , hello");
    assert_eq!(report.characters, 11);
}

/// Nothing in the test document may escape the user's eye.
#[test]
fn every_hidden_part_is_listed() {
    let hidden = contents(&hostile_pdf()).unwrap().hidden;
    for (place, kind) in [
        ("invisible text", HiddenKind::InvisibleText),
        ("hidden optional layer", HiddenKind::LayerText),
        ("alternative text", HiddenKind::AlternativeText),
        ("form field value", HiddenKind::FormField),
        ("annotation", HiddenKind::Note),
        ("annotation reply", HiddenKind::Note),
        ("bookmark", HiddenKind::Bookmark),
        ("attachment", HiddenKind::Attachment),
        ("JavaScript", HiddenKind::Script),
        ("document information", HiddenKind::Metadata),
        ("XMP metadata", HiddenKind::Metadata),
        ("unused object", HiddenKind::UnusedData),
        ("earlier revision", HiddenKind::EarlierVersion),
    ] {
        let name = marker(place);
        let listed = hidden
            .iter()
            .any(|h| h.kind == kind && h.text.contains(&name));
        assert!(listed, "{place}: {hidden:#?}");
    }
    // And none is left afterwards.
    let job = Job {
        hidden_text: true,
        ..Job::default()
    };
    let (clean, _) = redact(&hostile_pdf(), &job).unwrap();
    assert_eq!(contents(&clean).unwrap().hidden, []);
}

#[test]
fn text_that_cannot_be_seen_is_recognised() {
    let word = "BT /F 12 Tf 20 50 Td (Zebedee) Tj ET";
    for (content, kind) in [
        (
            format!("{word} 0 40 90 30 re f"),
            Some(HiddenKind::CoveredText),
        ),
        (format!("1 g {word}"), Some(HiddenKind::WhiteText)),
        (
            format!("1 0 0 1 0 900 cm {word}"),
            Some(HiddenKind::OffPageText),
        ),
        (
            format!("0 0 5 5 re W n {word}"),
            Some(HiddenKind::OffPageText),
        ),
        (format!("0 40 90 30 re f 1 g {word}"), None),
        (format!("{word} 100 40 90 30 re f"), None),
        // An outline and a line under the text cover nothing.
        (format!("{word} 0 40 90 30 re S 0 40 90 1 re f"), None),
    ] {
        let hidden = contents(&page(&content, "", &[])).unwrap().hidden;
        let kinds: Vec<_> = hidden.iter().map(|h| h.kind).collect();
        assert_eq!(kinds, kind.into_iter().collect::<Vec<_>>(), "{content}");
    }
}

#[test]
fn the_viewer_draws_and_finds() {
    let viewer = Viewer::new(&page(
        "0 0 1 rg 0 0 2000 2000 re f BT 1 g /F 12 Tf 20 50 Td (Ann, ann) Tj ET",
        "",
        &[],
    ))
    .unwrap();
    let size = viewer.sizes()[0];
    let (drawn, pixels) = viewer.render(1, 300).unwrap();
    assert_eq!(drawn.width, 300);
    assert_eq!(pixels.len(), (drawn.width * drawn.height * 4) as usize);
    assert_eq!(pixels[..4], [0, 0, 255, 255]);
    assert_eq!(viewer.render(2, 300), Err(Refusal::BadJob));
    let found = viewer.find("ANN").unwrap();
    assert_eq!(found.places.len(), 2);
    assert!(
        found
            .places
            .concat()
            .iter()
            .all(|a| a.x0 > 19.0 && a.y1 < size.height)
    );
}

#[test]
fn text_can_be_selected_with_two_points() {
    let content = "BT /H 10 Tf 20 70 Td (Dear Ann Quill,) Tj 0 -20 Td (we wrote to you.) Tj ET \
                   BT /H 10 Tf 0 1 -1 0 180 20 Tm (turned) Tj ET";
    let viewer = Viewer::new(&page(content, "", &[])).unwrap();
    let ann = viewer.find("Ann").unwrap().places[0][0];
    let wrote = viewer.find("wrote").unwrap().places[0][0];
    let select = |from: (f64, f64), to: (f64, f64)| {
        let [from, to] = [from, to].map(|(x, y)| Position { x, y });
        viewer.select(1, from, to).unwrap()
    };
    // Exactly one word, in both directions.
    let (start, end) = ((ann.x0 + 0.5, ann.y0 + 2.0), (ann.x1 - 0.5, ann.y1 - 2.0));
    for selected in [select(start, end), select(end, start)] {
        assert_eq!(selected.text, "Ann");
        assert_eq!(selected.areas, [ann]);
    }
    // Over a line break.
    let over = select(start, (wrote.x1 - 0.5, wrote.y1 - 2.0));
    assert_eq!(over.text, "Ann Quill,\nwe wrote");
    assert_eq!(over.areas.len(), 2);
    // What is selected can be found, so it can be removed.
    assert_eq!(viewer.find(&over.text).unwrap().places, [over.areas]);
    // Beside a line, that line is meant.
    assert_eq!(select((0.0, 30.0), (150.0, 30.0)).text, "Dear Ann Quill,");
    assert_eq!(select((176.0, 81.0), (176.0, 40.0)).text, "turned");
    assert_eq!(select(start, start), Selection::default());

    let nowhere = Position { x: 0.0, y: 0.0 };
    assert_eq!(viewer.select(2, nowhere, nowhere), Err(Refusal::BadJob));
    assert_eq!(viewer.select(0, nowhere, nowhere), Err(Refusal::BadJob));
    let empty = Viewer::new(&page("", "", &[])).unwrap();
    let selected = empty.select(1, nowhere, Position { x: 9.0, y: 9.0 });
    assert_eq!(selected, Ok(Selection::default()));
}

#[test]
fn thumbnails_of_pages_are_left_out() {
    let thumbnail = (
        "/Width 4/Height 4/ColorSpace/DeviceGray/BitsPerComponent 8",
        "THUMBNAIL_PIXELS",
    );
    let input = page_with(
        "/Thumb 10 0 R",
        "BT /H 12 Tf 10 50 Td (Ann) Tj ET",
        "",
        &[thumbnail],
    );
    let (output, _) = clean(&input, &terms(&["Ann"]));
    let has = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).any(|w| w == text);
    assert!(has(&input, b"THUMBNAIL_PIXELS"));
    assert!(!has(&output, b"THUMBNAIL_PIXELS") && !has(&output, b"/Thumb"));
}

/// These people share their names with parts of nearly every PDF.
#[test]
fn names_that_are_also_pdf_words_can_be_removed() {
    let names = [
        "Page", "Roman", "Georgia", "Parent", "Length", "Li", "Times", "Stream",
    ];
    let job = terms(&names);
    let content = "BT /H 12 Tf 10 50 Td (Page Li was here) Tj ET";
    let mut input = page(content, "/ExtGState<</G 10 0 R>>", &[("<</CA 1>>", "")]);
    let (output, report) = clean(&input, &job);
    assert_eq!(report.term_matches[0], 1);
    assert_eq!(text(&output), ["washere"; 3]);

    // The same words are still found where they do not belong.
    let find = "/BaseFont/Helvetica";
    let at = input
        .windows(find.len())
        .position(|w| w == find.as_bytes())
        .unwrap();
    input.splice(at..at, *b"/Owner(Li Ming)");
    assert!(verify(&input, &job).unwrap().terms_in_hidden_data);
}

#[test]
fn refuses_unusable_input() {
    let input = page("", "", &[]);
    assert_eq!(redact(b"not a PDF", &terms(&[NAME])), Err(Refusal::Damaged));
    assert_eq!(redact(&input, &terms(&[" - "])), Err(Refusal::BadJob));
    let mut elsewhere = area(0.0, 0.0, 10.0, 10.0);
    elsewhere.areas[0].page = 2;
    assert_eq!(redact(&input, &elsewhere), Err(Refusal::BadJob));
    let broken = page("BT (unfinished", "", &[]);
    let refused = redact(&broken, &terms(&[NAME]));
    assert!(
        matches!(refused, Err(Refusal::Page { page: 1, .. })),
        "{refused:?}"
    );
}

#[test]
fn damaged_files_never_cause_a_panic() {
    let original = hostile_pdf();
    let job = Job {
        flatten: true,
        ..terms(&[FIRST_NAME])
    };
    for start in (0..original.len()).step_by(97) {
        let mut damaged = original.clone();
        damaged[start] ^= 0x55;
        let _ = redact(&damaged, &job);
        let _ = redact(&original[..start], &job);
    }
}
