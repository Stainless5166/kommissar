//! Searches a finished file for leftovers.

use std::collections::HashSet;

use hayro_interpret::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, Stream};
use kommissar_model::{Job, Leftovers};

use crate::analyse::{Reader, areas_on};
use crate::matching::Terms;
use crate::{Result, note_unchecked, number};

/// Keys whose names come from a font. They describe the typeface, and any
/// embedded font repeats them in a form that is not inspected either.
const FONT_NAMES: &[&str] = &[
    "BaseFont",
    "CharProcs",
    "CharSet",
    "Differences",
    "FontFamily",
    "FontName",
];

/// Names defined by the PDF standard that contain an ordinary word.
const STANDARD_NAMES: &str = "\
    Alpha Annot Ascent Background Black Border BaseEncoding BitsPerComponent BitsPerCoordinate \
    BitsPerFlag BitsPerSample BlackPoint BlendMode Border Bounds CalGray CalRGB CapHeight Catalog \
    CIDFontType0 CIDFontType2 CIDSystemInfo CIDToGIDMap Color ColorBurn ColorDodge Colorants Colors \
    ColorSpace ColorTransform Columns Component Compatible Contents Coords Count CropBox Cyan Darken \
    DamagedRowsBeforeError Decode DecodeParms Default DefaultCMYK DefaultGray DefaultRGB \
    DescendantFonts Descent DeviceCMYK DeviceGray DeviceN DeviceRGB Difference Domain Encode \
    EncodedByteAlign Encoding EndOfBlock EndOfLine Exclusion Extend ExtGState FirstChar FlateDecode \
    Flags Font FontBBox FontDescriptor FontFile FontFile2 FontFile3 FontMatrix FontStretch FontWeight \
    Form FormType Function Functions FunctionType Gamma Group Halftone HalftoneName HalftoneType \
    HardLight Height Hue ICCBased Identity Identity-H Identity-V Image ImageMask Index Indexed \
    Intent Interpolate ItalicAngle JBIG2Decode JBIG2Globals JPXDecode Kids LastChar Leading Length \
    Length1 Length2 Length3 Lighten Luminosity MacExpertEncoding MacRomanEncoding Magenta Mask Matrix \
    Matte MaxWidth MediaBox MissingWidth MMType1 Multiply Normal ObjStm Order Ordering Outline \
    Overlay Page Pages PaintType Parent Pattern PatternType Perceptual Predictor Process Range \
    Registry RelativeColorimetric Resources Root Rotate Rows RunLengthDecode Saturation Screen \
    Separation Shading ShadingType Size SMask SMaskInData SoftLight Solidity Spacing StandardEncoding \
    StemH StemV Subtype Supplement TilingType ToUnicode TransferFunction Transparency TrueType Type \
    Type0 Type1 Type1C Type3 UserUnit VerticesPerRow WhitePoint Width Widths WinAnsiEncoding \
    XHeight XObject XRef XStep Yellow YStep";

const MAX_DEPTH: usize = 64;

pub(crate) fn check(input: &[u8], job: &Job) -> Result<Leftovers> {
    let terms = Terms::of(job)?;
    // The content of pages holds what is kept, often in pieces, so there only
    // the texts without exceptions can be searched for.
    let strict = terms.without_exceptions(job)?;
    let reader = Reader::new(input)?;
    let mut leftovers = Leftovers::default();
    for index in 0..reader.page_count() {
        let page = number(index + 1);
        let view = reader.page(index, &HashSet::new());
        let areas = areas_on(job, page);
        if terms
            .find(page, &view.glyphs, |_| false)
            .matched
            .contains(&true)
        {
            leftovers.pages_with_terms.push(page);
        }
        if view.glyphs.iter().any(|g| g.is_in(&areas)) {
            leftovers.pages_with_text_in_areas.push(page);
        }
        note_unchecked(&mut leftovers.not_checked, page, &view);
    }

    let mut search = Search {
        terms: &terms,
        strict: &strict,
        found: false,
        hidden_parts: false,
    };
    for object in reader.pdf.objects() {
        search.object(&object, 0);
    }
    // Search between the objects too, in case something is not part of any.
    search.data(&skeleton(input));
    leftovers.terms_in_hidden_data = search.found;
    leftovers.has_hidden_parts = search.hidden_parts || count(input, b"%%EOF") != 1;
    Ok(leftovers)
}

struct Search<'a> {
    terms: &'a Terms,
    strict: &'a Terms,
    found: bool,
    hidden_parts: bool,
}

impl Search<'_> {
    fn object(&mut self, object: &Object<'_>, depth: usize) {
        if depth > MAX_DEPTH {
            self.hidden_parts = true;
            return;
        }
        match object {
            Object::String(text) => self.text(text.as_bytes()),
            Object::Name(name) => self.name(name.as_ref()),
            Object::Dict(dict) => self.dict(dict, depth),
            Object::Array(array) => self.array(array, depth),
            Object::Stream(stream) => {
                self.dict(stream.dict(), depth);
                self.stream(stream);
            }
            _ => {}
        }
    }

    fn dict(&mut self, dict: &Dict<'_>, depth: usize) {
        for key in [
            "AA",
            "AcroForm",
            "AF",
            "Annots",
            "EF",
            "JS",
            "Metadata",
            "Names",
            "OCProperties",
            "Outlines",
            "PieceInfo",
            "Prev",
            "StructTreeRoot",
        ] {
            self.hidden_parts |= dict.contains_key(key);
        }
        for (key, value) in dict.entries() {
            self.name(key.as_ref());
            if FONT_NAMES.iter().any(|n| n.as_bytes() == key.as_ref()) {
                continue;
            }
            // Referenced objects are visited on their own.
            if let MaybeRef::NotRef(value) = value {
                self.object(&value, depth + 1);
            }
        }
    }

    fn array(&mut self, array: &Array<'_>, depth: usize) {
        for value in array.raw_iter() {
            if let MaybeRef::NotRef(value) = value {
                self.object(&value, depth + 1);
            }
        }
    }

    fn stream(&mut self, stream: &Stream<'_>) {
        let dict = stream.dict();
        let is = |key: &str, names: &[&[u8]]| {
            dict.get::<Name<'_>>(key)
                .is_some_and(|n| names.contains(&n.as_ref()))
        };
        let font = dict.contains_key("Length1")
            || is("Subtype", &[b"Type1C", b"CIDFontType0C", b"OpenType"]);
        if font || is("Subtype", &[b"Image"]) {
            return;
        }
        if let Ok(data) = stream.decoded_data() {
            self.found |= decodings(&data).iter().any(|t| self.strict.occur_in(t));
        }
    }

    fn text(&mut self, bytes: &[u8]) {
        let found = |t: &String| self.terms.occur_in(t) || self.terms.is_word_in(t);
        self.found |= decodings(bytes).iter().any(found);
    }

    fn name(&mut self, name: &[u8]) {
        let standard = STANDARD_NAMES.split(' ').any(|n| n.as_bytes() == name);
        if !standard {
            self.data(name);
        }
    }

    fn data(&mut self, bytes: &[u8]) {
        self.found |= decodings(bytes).iter().any(|t| self.terms.occur_in(t));
    }
}

/// The file without names, keywords and the content of streams.
fn skeleton(input: &[u8]) -> Vec<u8> {
    const KEYWORDS: [&[u8]; 6] = [
        b"startxref",
        b"trailer",
        b"xref",
        b"endobj",
        b"obj",
        b"null",
    ];
    let mut kept = Vec::new();
    let mut rest = input;
    while let Some((&first, after)) = rest.split_first() {
        if let Some(data) = rest.strip_prefix(b"stream") {
            // Without an end, the rest is kept and searched.
            let end = data.windows(9).position(|w| w == b"endstream");
            rest = end.map_or(data, |end| &data[end + 9..]);
        } else if first == b'/' {
            let delimiter = |b: &u8| b.is_ascii_whitespace() || b"/<>[](){}%\0".contains(b);
            let end = after.iter().position(delimiter).unwrap_or(after.len());
            rest = &after[end..];
        } else if let Some(k) = KEYWORDS.iter().find(|k| rest.starts_with(k)) {
            rest = &rest[k.len()..];
        } else {
            kept.push(first);
            rest = after;
            continue;
        }
        // Keeps the parts on either side from forming a word.
        kept.push(b'|');
    }
    kept
}

/// The bytes read as UTF-8 or Latin-1, and as UTF-16 at either alignment.
fn decodings(bytes: &[u8]) -> Vec<String> {
    let plain = match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    let mut decodings = vec![plain];
    if bytes.contains(&0) {
        for start in 0..2 {
            let (units, _) = bytes.get(start..).unwrap_or_default().as_chunks::<2>();
            let units: Vec<u16> = units.iter().map(|c| u16::from_be_bytes(*c)).collect();
            decodings.push(String::from_utf16_lossy(&units));
        }
    }
    decodings
}

fn count(bytes: &[u8], needle: &[u8]) -> usize {
    bytes.windows(needle.len()).filter(|w| *w == needle).count()
}
