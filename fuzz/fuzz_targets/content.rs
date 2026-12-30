//! Any bytes as the drawing instructions of a page and of a block nested in it,
//! in a file that is fine otherwise. Gets much further than whole files do.
#![no_main]

#[path = "../common.rs"]
mod common;

use kommissar_testdocs::Pdf;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let split = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    let (page, nested) = data.split_at(split);
    // The generator takes text. Other bytes are the business of `file`.
    let [page, nested] = [page, nested].map(String::from_utf8_lossy);
    let mut pdf = Pdf::default();
    let resources = "/Resources<</Font<</F 5 0 R/G 6 0 R>>/XObject<</X 7 0 R/I 8 0 R>>>>";
    pdf.object(1, "<</Type/Catalog/Pages 2 0 R>>");
    pdf.object(2, "<</Type/Pages/Count 1/Kids[3 0 R]>>");
    pdf.object(
        3,
        &format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R{resources}>>"),
    );
    pdf.stream(4, "", &page);
    pdf.object(5, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>");
    pdf.object(
        6,
        "<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding>>",
    );
    pdf.stream(
        7,
        &format!("/Type/XObject/Subtype/Form/BBox[0 0 200 100]{resources}"),
        &nested,
    );
    pdf.stream(
        8,
        "/Type/XObject/Subtype/Image/Width 2/Height 2/BitsPerComponent 8/ColorSpace/DeviceGray",
        "abcd",
    );
    common::use_document(&pdf.finish());
});
