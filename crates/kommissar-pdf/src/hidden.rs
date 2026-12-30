//! Lists what is in a file but cannot be seen on its pages.

use std::collections::HashSet;

use hayro_interpret::kurbo::Rect;
use kommissar_model::{Area, HiddenKind, HiddenPart, Passage};
use lopdf::{Dictionary, Object, ObjectId, decode_text_string};

use crate::analyse::{Glyph, PageView, Reader};
use crate::assemble::Output;
use crate::normalize::{Source, Tree, is_name, plain};
use crate::passages::passage;
use crate::{PageResult, Result, number};

/// Longest text given for one part, in characters.
const LONGEST: usize = 4000;
/// Most entries read from one list or tree, in case it refers to itself.
const MOST: usize = 20_000;
/// Most earlier versions that are read.
const VERSIONS: usize = 5;

pub(crate) fn find(
    input: &[u8],
    source: &Source,
    trees: &[PageResult<Tree>],
    views: &[PageView],
    passages: &[Passage],
) -> Result<Vec<HiddenPart>> {
    let mut list = List::default();
    for (page, view) in (1..).zip(views) {
        for kind in [
            HiddenKind::InvisibleText,
            HiddenKind::CoveredText,
            HiddenKind::WhiteText,
            HiddenKind::OffPageText,
        ] {
            list.add_glyphs(kind, page, &view.glyphs, |g| g.unseen == Some(kind));
        }
        for text in &view.alternatives {
            let text = Object::string_literal(text.clone());
            list.add(HiddenKind::AlternativeText, "", &read(Some(&text)));
        }
    }
    layers(&mut list, source, trees)?;
    metadata(&mut list, source);
    names(&mut list, source);
    bookmarks(&mut list, source);
    for (page, id) in (1..).zip(&source.pages) {
        annotations(&mut list, source, page, *id);
    }
    structure(&mut list, source);
    unused(&mut list, source);
    versions(&mut list, input, passages);
    Ok(list.0)
}

#[derive(Default)]
struct List(Vec<HiddenPart>);

impl List {
    fn add(&mut self, kind: HiddenKind, label: &str, text: &str) {
        self.add_at(kind, label, text, vec![]);
    }

    fn add_at(&mut self, kind: HiddenKind, label: &str, text: &str, areas: Vec<Area>) {
        let text = text.trim();
        if text.is_empty() && label.is_empty() {
            return;
        }
        let shortened = text.chars().nth(LONGEST).is_some();
        self.0.push(HiddenPart {
            kind,
            label: label.chars().take(200).collect(),
            text: text.chars().take(LONGEST).collect(),
            shortened,
            areas,
            optional: matches!(
                kind,
                HiddenKind::InvisibleText
                    | HiddenKind::CoveredText
                    | HiddenKind::WhiteText
                    | HiddenKind::OffPageText
            ),
        });
    }

    /// Adds the text of the characters that `wanted` accepts.
    fn add_glyphs(
        &mut self,
        kind: HiddenKind,
        page: u32,
        glyphs: &[Glyph],
        wanted: impl Fn(&Glyph) -> bool,
    ) {
        let some: Vec<usize> = (0..glyphs.len()).filter(|i| wanted(&glyphs[*i])).collect();
        let passage = passage(page, glyphs, &some);
        let areas = passage.locate(&(0..passage.text.len()));
        self.add_at(kind, "", &passage.text, areas);
    }
}

/// Reads a text string. Anything else counts as empty.
fn read(object: Option<&Object>) -> String {
    let text = object
        .and_then(|o| decode_text_string(o).ok())
        .unwrap_or_default();
    text.trim_matches('\0').into()
}

/// The content of a stream, if it is text.
fn read_stream(object: Option<&Object>) -> String {
    let data = object.and_then(|o| plain(o.as_stream().ok()?).ok());
    let text = data
        .and_then(|d| String::from_utf8(d).ok())
        .unwrap_or_default();
    let binary = |c: char| c.is_control() && !c.is_whitespace();
    if text.contains(binary) {
        String::new()
    } else {
        text
    }
}

fn catalog(source: &Source) -> Option<&Dictionary> {
    source.doc.catalog().ok()
}

/// Text in layers that are switched off, which no reader reports.
fn layers(list: &mut List, source: &Source, trees: &[PageResult<Tree>]) -> Result<()> {
    let is_hidden = |tree: &Tree| tree.nodes.iter().flat_map(|n| &n.items).any(|i| i.hidden);
    if !trees.iter().flatten().any(is_hidden) {
        return Ok(());
    }
    // A copy without layers shows everything, and its tags say what is what.
    let tagged = Output::tagged(source, trees)?;
    let reader = Reader::new(&tagged.bytes)?;
    for (index, tree) in trees.iter().enumerate() {
        let Ok(tree) = tree else { continue };
        let view = reader.page(index, &HashSet::new());
        let hidden = |glyph: &Glyph| {
            let place = glyph.tag.and_then(|t| tagged.tags.get(t));
            place.is_some_and(|(_, node, item)| tree.nodes[*node].items[*item].hidden)
        };
        list.add_glyphs(
            HiddenKind::LayerText,
            number(index + 1),
            &view.glyphs,
            hidden,
        );
    }
    Ok(())
}

fn metadata(list: &mut List, source: &Source) {
    for (key, value) in source
        .dict(&source.doc.trailer, b"Info")
        .into_iter()
        .flatten()
    {
        let label = String::from_utf8_lossy(key);
        list.add(
            HiddenKind::Metadata,
            &label,
            &read(Some(source.follow(value))),
        );
    }
    let xmp = catalog(source).and_then(|c| source.entry(c, b"Metadata"));
    // Only the text between the tags. Lines without any are left out.
    let xmp = read_stream(xmp);
    let text: Vec<&str> = xmp
        .split('<')
        .filter_map(|part| part.split_once('>'))
        .map(|(_, text)| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    if !xmp.is_empty() {
        list.add(HiddenKind::Metadata, "XMP", &text.join("\n"));
    }
}

/// Attachments and scripts that belong to the whole document.
fn names(list: &mut List, source: &Source) {
    let Some(catalog) = catalog(source) else {
        return;
    };
    let names = source.dict(catalog, b"Names");
    let tree = |key: &[u8]| names.and_then(|n| source.dict(n, key));
    for (name, file) in name_tree(source, tree(b"EmbeddedFiles")) {
        attachment(list, source, &name, file);
    }
    for (name, action) in name_tree(source, tree(b"JavaScript")) {
        script(list, source, &name, action);
    }
    if let Some(Object::Dictionary(action)) = source.entry(catalog, b"OpenAction") {
        script(list, source, "OpenAction", action);
    }
}

fn attachment(list: &mut List, source: &Source, name: &str, file: &Dictionary) {
    let title = read(
        source
            .entry(file, b"UF")
            .or_else(|| source.entry(file, b"F")),
    );
    let label = if title.is_empty() { name } else { &title };
    let content = source.dict(file, b"EF").and_then(|e| source.entry(e, b"F"));
    let text = [read(source.entry(file, b"Desc")), read_stream(content)].join("\n");
    let label = if label.is_empty() { "?" } else { label };
    list.add(HiddenKind::Attachment, label, &text);
}

fn script(list: &mut List, source: &Source, name: &str, action: &Dictionary) {
    let code = source.entry(action, b"JS");
    if code.is_some() {
        let text = read(code) + &read_stream(code);
        let label = if name.is_empty() { "?" } else { name };
        list.add(HiddenKind::Script, label, &text);
    }
}

fn name_tree<'a>(
    source: &'a Source,
    root: Option<&'a Dictionary>,
) -> Vec<(String, &'a Dictionary)> {
    let mut found = Vec::new();
    let mut open: Vec<_> = root.into_iter().collect();
    for _ in 0..MOST {
        let Some(node) = open.pop() else { break };
        let array = |key: &[u8]| source.entry(node, key).and_then(|o| o.as_array().ok());
        for pair in array(b"Names").into_iter().flat_map(|a| a.chunks(2)) {
            if let [name, value] = pair
                && let Object::Dictionary(value) = source.follow(value)
            {
                found.push((read(Some(source.follow(name))), value));
            }
        }
        let kids = array(b"Kids").into_iter().flatten();
        open.extend(kids.filter_map(|k| source.follow(k).as_dict().ok()));
    }
    found
}

fn bookmarks(list: &mut List, source: &Source) {
    let root = catalog(source).and_then(|c| source.dict(c, b"Outlines"));
    let mut open: Vec<_> = root
        .and_then(|r| source.dict(r, b"First"))
        .into_iter()
        .collect();
    for _ in 0..MOST {
        let Some(entry) = open.pop() else { break };
        list.add(
            HiddenKind::Bookmark,
            "",
            &read(source.entry(entry, b"Title")),
        );
        open.extend(source.dict(entry, b"Next"));
        open.extend(source.dict(entry, b"First"));
    }
}

fn annotations(list: &mut List, source: &Source, page: u32, id: ObjectId) {
    let page_dict = source.doc.get_dictionary(id).ok();
    let annotations = page_dict.and_then(|p| source.entry(p, b"Annots")?.as_array().ok());
    for annotation in annotations.into_iter().flatten() {
        let Object::Dictionary(annotation) = source.follow(annotation) else {
            continue;
        };
        let entry = |key: &[u8]| source.entry(annotation, key);
        let area = source.display_area(id, annotation).map(|r: Rect| Area {
            page,
            x0: r.x0,
            y0: r.y0,
            x1: r.x1,
            y1: r.y1,
        });
        let area: Vec<Area> = area.into_iter().collect();
        let action = source.dict(annotation, b"A");
        if let Some(action) = action {
            script(list, source, "", action);
        }
        if is_name(annotation, b"Subtype", b"Widget") {
            // Several widgets can belong to one field.
            let parent = source.dict(annotation, b"Parent");
            let either = |key: &[u8]| entry(key).or_else(|| source.entry(parent?, key));
            let value = either(b"V");
            let name = value
                .and_then(|v| v.as_name().ok())
                .map(String::from_utf8_lossy);
            let value = name.map_or_else(|| read(value), Into::into);
            if !value.is_empty() {
                list.add_at(HiddenKind::FormField, &read(either(b"T")), &value, area);
            }
        } else if is_name(annotation, b"Subtype", b"Link") {
            let target = action
                .map(|a| read(source.entry(a, b"URI")))
                .unwrap_or_default();
            list.add_at(HiddenKind::Link, "", &target, area);
        } else {
            if let Some(file) = source.dict(annotation, b"FS") {
                attachment(list, source, "", file);
            }
            let (author, text) = (read(entry(b"T")), read(entry(b"Contents")));
            list.add_at(HiddenKind::Note, &author, &text, area);
        }
    }
}

fn structure(list: &mut List, source: &Source) {
    let root = catalog(source).and_then(|c| c.get(b"StructTreeRoot").ok());
    let mut open: Vec<_> = root.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(object) = open.pop() {
        if object.as_reference().is_ok_and(|id| !seen.insert(id)) {
            continue;
        }
        match source.follow(object) {
            Object::Array(kids) => open.extend(kids.iter().rev()),
            Object::Dictionary(element) => {
                for key in ["Alt", "ActualText", "E", "T"] {
                    let text = read(source.entry(element, key.as_bytes()));
                    list.add(HiddenKind::AlternativeText, "", &text);
                }
                open.extend(element.get(b"K").ok());
            }
            _ => {}
        }
    }
}

/// Objects that nothing refers to, with the text they hold.
fn unused(list: &mut List, source: &Source) {
    let mut used = HashSet::new();
    let mut open: Vec<&Object> = source.doc.trailer.iter().map(|(_, o)| o).collect();
    while let Some(object) = open.pop() {
        match object {
            Object::Reference(id) if used.insert(*id) => {
                open.extend(source.doc.get_object(*id).ok())
            }
            Object::Array(items) => open.extend(items),
            Object::Dictionary(dict) => open.extend(dict.iter().map(|(_, o)| o)),
            Object::Stream(stream) => open.extend(stream.dict.iter().map(|(_, o)| o)),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for object in source
        .doc
        .objects
        .iter()
        .filter(|(id, _)| !used.contains(id))
    {
        let mut open = vec![object.1];
        while let Some(object) = open.pop() {
            match object {
                Object::String(..) => texts.push(read(Some(object))),
                Object::Array(items) => open.extend(items),
                Object::Dictionary(dict) => open.extend(dict.iter().map(|(_, o)| o)),
                // Containers of other objects, which are looked at themselves.
                Object::Stream(s)
                    if is_name(&s.dict, b"Type", b"ObjStm")
                        || is_name(&s.dict, b"Type", b"XRef") => {}
                Object::Stream(_) => texts.push(read_stream(Some(object))),
                _ => {}
            }
        }
    }
    texts.retain(|t| t.contains(char::is_alphanumeric));
    list.add(HiddenKind::UnusedData, "", &texts.join("\n"));
}

/// Reads the file as it was before each update that was appended to it.
fn versions(list: &mut List, input: &[u8], passages: &[Passage]) {
    const END: &[u8] = b"%%EOF";
    let ends = input
        .windows(END.len())
        .enumerate()
        .filter(|(_, w)| *w == END);
    let mut ends: Vec<usize> = ends.map(|(at, _)| at + END.len()).collect();
    ends.pop();
    let start = &input[..input.len().min(1024)];
    if start.windows(11).any(|w| w == b"/Linearized") && !ends.is_empty() {
        // The first part of a file that is prepared for the web, not a version.
        ends.remove(0);
    }
    let current: HashSet<&str> = passages.iter().flat_map(|p| p.text.lines()).collect();
    for (version, end) in (1..).zip(ends).take(VERSIONS) {
        let mut lines = Vec::new();
        if let Ok(reader) = Reader::new(&input[..end]) {
            for index in 0..reader.page_count() {
                let glyphs = reader.page(index, &HashSet::new()).glyphs;
                let all: Vec<usize> = (0..glyphs.len()).collect();
                let old = passage(number(index + 1), &glyphs, &all).text;
                lines.extend(
                    old.lines()
                        .filter(|l| !current.contains(l))
                        .map(String::from),
                );
            }
        }
        // Listed even if the pages say the same, because it still is there.
        list.add(
            HiddenKind::EarlierVersion,
            &version.to_string(),
            &lines.join("\n"),
        );
    }
}
