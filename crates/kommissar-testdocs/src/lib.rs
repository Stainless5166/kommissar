//! Synthetic documents for testing redaction.
//!
//! Each place where a PDF can hold text gets its own invented name. If one
//! survives redaction, the name says exactly where the leak is.

use std::fmt::Write;

/// First name shared by every marker. No real person is described.
pub const FIRST_NAME: &str = "Zebedee";

/// A place in the PDF, and the surname planted there.
pub const PDF_MARKERS: &[(&str, &str)] = &[
    ("page text", "Quillfeather"),
    ("invisible text", "Umbrage"),
    ("text split across fonts", "Splitwick"),
    ("nested content block", "Nestlethorpe"),
    ("hidden optional layer", "Layerby"),
    ("alternative text", "Altringham"),
    ("form field value", "Fieldhouser"),
    ("form field appearance", "Seemington"),
    ("annotation", "Notewell"),
    ("annotation reply", "Replyton"),
    ("bookmark", "Markbury"),
    ("attachment", "Clipstone"),
    ("JavaScript", "Scriptley"),
    ("document information", "Infoworth"),
    ("XMP metadata", "Exempleton"),
    ("unused object", "Orphanage"),
    ("earlier revision", "Pastmore"),
];

/// Returns the full marker for a place.
///
/// # Panics
/// If the place is not in [`PDF_MARKERS`].
#[must_use]
pub fn marker(place: &str) -> String {
    let Some((_, surname)) = PDF_MARKERS.iter().find(|(p, _)| *p == place) else {
        panic!("no marker for {place}");
    };
    format!("{FIRST_NAME} {surname}")
}

/// A PDF with every marker in [`PDF_MARKERS`], uncompressed so that a leak can
/// be found by searching the bytes.
#[must_use]
pub fn hostile_pdf() -> Vec<u8> {
    let m = marker;
    let (_, split) = PDF_MARKERS[2];
    let (split_start, split_end) = split.split_at(4);

    let page = format!(
        "BT /F1 12 Tf 72 720 Td (Patient {}, seen on Monday) Tj ET\n\
         BT 3 Tr /F1 12 Tf 72 690 Td (Invisible {}) Tj ET\n\
         BT 0 Tr /F1 12 Tf 72 660 Td (Split {FIRST_NAME} {split_start}) Tj /F2 12 Tf ({split_end}) Tj ET\n\
         /Fm1 Do\n\
         /OC /Layer BDC BT /F1 12 Tf 72 600 Td (Layer {}) Tj ET EMC\n\
         /Figure <</MCID 0>> BDC 72 540 40 30 re f EMC",
        m("page text"),
        m("invisible text"),
        m("hidden optional layer"),
    );
    let nested = format!(
        "BT /F1 12 Tf 72 630 Td (Nested {}) Tj ET",
        m("nested content block")
    );
    let field = format!(
        "/Tx BMC BT /F1 12 Tf 2 5 Td ({}) Tj ET EMC",
        m("form field appearance")
    );
    let xmp = format!(
        "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>\
         </rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>",
        m("XMP metadata")
    );
    let fonts = "/Font<</F1 4 0 R/F2 5 0 R>>";

    let mut pdf = Pdf::default();
    pdf.information(21);
    pdf.object(
        1,
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[8 0 R]/DR<</Font<</F1 4 0 R>>>>/DA(/F1 12 Tf 0 g)>>\
         /Outlines 12 0 R/Names<</EmbeddedFiles<</Names[(note.txt) 14 0 R]>>/JavaScript<</Names[(start) 16 0 R]>>>>\
         /OCProperties<</OCGs[7 0 R]/D<</OFF[7 0 R]>>>>/MarkInfo<</Marked true>>/StructTreeRoot 17 0 R/Metadata 19 0 R>>",
    );
    pdf.object(2, "<</Type/Pages/Kids[3 0 R]/Count 1>>");
    pdf.object(
        3,
        &format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 20 0 R/StructParents 0/Annots[8 0 R 10 0 R 11 0 R]\
             /Resources<<{fonts}/XObject<</Fm1 6 0 R>>/Properties<</Layer 7 0 R>>>>>>"
        ),
    );
    pdf.object(
        4,
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    );
    pdf.object(
        5,
        "<</Type/Font/Subtype/Type1/BaseFont/Times-Bold/Encoding/WinAnsiEncoding>>",
    );
    let form = format!("/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<<{fonts}>>");
    pdf.stream(6, &form, &nested);
    pdf.object(7, "<</Type/OCG/Name(Hidden)>>");
    pdf.object(
        8,
        &format!(
            "<</Type/Annot/Subtype/Widget/FT/Tx/T(name)/V({})/Rect[72 480 300 500]/P 3 0 R/F 4/DA(/F1 12 Tf 0 g)/AP<</N 9 0 R>>>>",
            m("form field value")
        ),
    );
    pdf.stream(
        9,
        &format!("/Type/XObject/Subtype/Form/BBox[0 0 228 20]/Resources<<{fonts}>>"),
        &field,
    );
    pdf.object(
        10,
        &format!(
            "<</Type/Annot/Subtype/Text/Rect[400 700 420 720]/P 3 0 R/Contents({})>>",
            m("annotation")
        ),
    );
    pdf.object(
        11,
        &format!(
            "<</Type/Annot/Subtype/Text/Rect[400 700 420 720]/P 3 0 R/IRT 10 0 R/RT/R/Contents({})>>",
            m("annotation reply")
        ),
    );
    pdf.object(12, "<</Type/Outlines/First 13 0 R/Last 13 0 R/Count 1>>");
    pdf.object(
        13,
        &format!(
            "<</Title(Letter about {})/Parent 12 0 R/Dest[3 0 R/Fit]>>",
            m("bookmark")
        ),
    );
    pdf.object(
        14,
        "<</Type/Filespec/F(note.txt)/UF(note.txt)/EF<</F 15 0 R>>>>",
    );
    pdf.stream(
        15,
        "/Type/EmbeddedFile/Subtype/text#2Fplain",
        &format!("Attached note about {}", m("attachment")),
    );
    pdf.object(
        16,
        &format!("<</S/JavaScript/JS(var name = \"{}\";)>>", m("JavaScript")),
    );
    pdf.object(
        17,
        "<</Type/StructTreeRoot/K 18 0 R/ParentTree<</Nums[0[18 0 R]]>>>>",
    );
    pdf.object(
        18,
        &format!(
            "<</Type/StructElem/S/Figure/P 17 0 R/Pg 3 0 R/K 0/Alt(Photograph of {})>>",
            m("alternative text")
        ),
    );
    pdf.stream(19, "/Type/Metadata/Subtype/XML", &xmp);
    // Replaced by the update below, but still present in the file.
    pdf.stream(
        20,
        "",
        &format!(
            "BT /F1 12 Tf 72 720 Td (Draft for {}) Tj ET",
            m("earlier revision")
        ),
    );
    pdf.object(
        21,
        &format!("<</Title(Letter)/Author({})>>", m("document information")),
    );
    pdf.object(22, &format!("<</Unused({})>>", m("unused object")));
    pdf.finish_revision();
    pdf.stream(20, "", &page);
    pdf.finish()
}

/// Writes a PDF from numbered objects, with a cross-reference table for each
/// revision. Object 1 has to be the catalog.
#[derive(Debug)]
pub struct Pdf {
    bytes: String,
    offsets: Vec<(usize, usize)>,
    size: usize,
    previous: Option<usize>,
    info: Option<usize>,
}

impl Default for Pdf {
    fn default() -> Self {
        Self {
            bytes: "%PDF-1.7\n".into(),
            offsets: vec![],
            size: 1,
            previous: None,
            info: None,
        }
    }
}

impl Pdf {
    fn push(&mut self, text: &str) {
        self.bytes.push_str(text);
    }

    /// Adds an object.
    pub fn object(&mut self, number: usize, body: &str) {
        self.offsets.push((number, self.bytes.len()));
        self.size = self.size.max(number + 1);
        self.push(&format!("{number} 0 obj\n{body}\nendobj\n"));
    }

    /// Adds a stream. `entries` go into its dictionary, next to the length.
    pub fn stream(&mut self, number: usize, entries: &str, data: &str) {
        let length = data.len();
        self.object(
            number,
            &format!("<<{entries}/Length {length}>>\nstream\n{data}\nendstream"),
        );
    }

    /// Names the object with the document information.
    pub fn information(&mut self, number: usize) {
        self.info = Some(number);
    }

    /// Ends the document and returns it.
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        self.finish_revision();
        self.bytes.into_bytes()
    }

    fn finish_revision(&mut self) {
        let start = self.bytes.len();
        let mut table = String::from("xref\n0 1\n0000000000 65535 f \n");
        for (number, offset) in self.offsets.drain(..) {
            // Writing to a String cannot fail.
            let _ = write!(table, "{number} 1\n{offset:010} 00000 n \n");
        }
        let previous = self
            .previous
            .map(|at| format!("/Prev {at}"))
            .unwrap_or_default();
        let info = self
            .info
            .map(|n| format!("/Info {n} 0 R"))
            .unwrap_or_default();
        self.push(&table);
        self.push(&format!(
            "trailer\n<</Size {}/Root 1 0 R{info}{previous}>>\nstartxref\n{start}\n%%EOF\n",
            self.size
        ));
        self.previous = Some(start);
    }
}
