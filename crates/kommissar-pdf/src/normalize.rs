//! Reads pages into trees of drawing instructions.
//!
//! Every use of a nested content block becomes its own node, so that one use
//! can be changed without affecting another. Annotations and form fields are
//! turned into ordinary content.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use hayro_interpret::kurbo::{Affine, Point, Rect};
use kommissar_model::{Dropped, Hint, Obstacle, Origin, Refusal};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream};

use crate::{MAX_FILE, PageResult, Result};

/// Most a single stream may expand to.
const MAX_STREAM: usize = 256 * 1024 * 1024;
/// Most instructions in a document, counting repeated use of nested content.
const MAX_ITEMS: usize = 5_000_000;
const MAX_DEPTH: usize = 24;

/// Instructions that are kept. Everything else, including marked content with
/// its hidden replacement text, is left out.
const KEPT: &[&str] = &[
    "q", "Q", "cm", "w", "J", "j", "M", "d", "ri", "i", "gs", "CS", "cs", "SC", "SCN", "sc", "scn",
    "G", "g", "RG", "rg", "K", "k", "BT", "ET", "Tc", "Tw", "Tz", "TL", "Tf", "Tr", "Ts", "Td",
    "TD", "Tm", "T*",
];

/// The part of the graphics state that is needed to place things.
#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    /// To unrotated page coordinates.
    pub ctm: Affine,
    pub font_size: f64,
    pub char_space: f64,
    pub word_space: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Other,
    /// `Tj` or `TJ`.
    Show,
    /// Part of a path.
    Path,
    /// Ends a path. True if the path also becomes a clip.
    Paint(bool),
    Shading,
    /// An image, either named or inline.
    Image,
    /// A nested content block: index into [`Tree::nodes`].
    Form(usize),
}

#[derive(Debug)]
pub(crate) struct Item {
    pub op: Operation,
    pub kind: Kind,
    pub state: State,
    /// Part of a layer that is not shown.
    pub hidden: bool,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub items: Vec<Item>,
    pub resources: Dictionary,
    /// Entries for a nested content block; empty for the page itself.
    pub form: Dictionary,
}

/// A page. Node 0 is the page itself.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    pub has_pattern_or_mask: bool,
    /// Whether viewers show an annotation for which the file has no drawing.
    pub has_undrawn: bool,
}

/// What a pattern, mask or glyph description contains.
#[derive(Debug, Clone, Copy)]
struct Auxiliary {
    has_text: bool,
}

pub(crate) struct Source {
    pub doc: Document,
    pages: Vec<ObjectId>,
    /// Layers that are switched off, or `None` if the file has no layers.
    hidden_layers: Option<HashSet<ObjectId>>,
    budget: Cell<usize>,
    auxiliary: RefCell<HashMap<ObjectId, Auxiliary>>,
}

impl Source {
    pub fn load(input: &[u8]) -> Result<Self> {
        if input.len() > MAX_FILE {
            return Err(Refusal::TooLarge);
        }
        let options = LoadOptions {
            max_decompressed_size: Some(MAX_STREAM),
            ..LoadOptions::default()
        };
        let doc = Document::load_mem_with_options(input, options).map_err(|error| match error {
            lopdf::Error::Decryption(_) | lopdf::Error::InvalidPassword => Refusal::Encrypted,
            _ => Refusal::Damaged,
        })?;
        if doc.is_encrypted() || doc.was_encrypted() {
            return Err(Refusal::Encrypted);
        }
        let pages: Vec<_> = doc.get_pages().into_values().collect();
        if pages.is_empty() {
            return Err(Refusal::Damaged);
        }
        let hidden_layers = hidden_layers(&doc);
        Ok(Self {
            doc,
            pages,
            hidden_layers,
            budget: Cell::new(MAX_ITEMS),
            auxiliary: RefCell::default(),
        })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn has_layers(&self) -> bool {
        self.hidden_layers.is_some()
    }

    /// Streams outside the page trees whose instructions need filtering.
    pub fn auxiliary_streams(&self) -> Vec<ObjectId> {
        self.auxiliary.borrow().keys().copied().collect()
    }

    /// Entries of the page that decide its size and orientation.
    pub fn page_geometry(&self, index: usize) -> Dictionary {
        let mut geometry = Dictionary::new();
        for key in ["MediaBox", "CropBox", "Rotate", "UserUnit"] {
            if let Some(value) = self.inherited(self.pages[index], key.as_bytes()) {
                geometry.set(key, self.resolved(value));
            }
        }
        geometry
    }

    /// An array or value with references inside arrays resolved.
    fn resolved(&self, value: &Object) -> Object {
        match self.follow(value) {
            Object::Array(items) => {
                Object::Array(items.iter().map(|i| self.follow(i).clone()).collect())
            }
            other => other.clone(),
        }
    }

    fn follow<'a>(&'a self, object: &'a Object) -> &'a Object {
        self.doc
            .dereference(object)
            .map_or(&Object::Null, |(_, o)| o)
    }

    fn entry<'a>(&'a self, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
        dict.get(key)
            .ok()
            .map(|o| self.follow(o))
            .filter(|o| !o.is_null())
    }

    fn dict<'a>(&'a self, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
        match self.entry(dict, key)? {
            Object::Dictionary(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }

    fn inherited(&self, page: ObjectId, key: &[u8]) -> Option<&Object> {
        let mut dict = self.doc.get_dictionary(page).ok()?;
        for _ in 0..64 {
            if let Some(value) = self.entry(dict, key) {
                return Some(value);
            }
            dict = self.dict(dict, b"Parent")?;
        }
        None
    }

    /// Lists the parts that will not be carried over.
    pub fn dropped(&self) -> Vec<Dropped> {
        let doc = &self.doc;
        let mut found = Vec::new();
        let mut note = |present: bool, what: Dropped| {
            if present {
                found.push(what);
            }
        };
        let Ok(catalog) = doc.catalog() else {
            return found;
        };
        let has = |key: &[u8]| self.entry(catalog, key).is_some();
        let names = self.dict(catalog, b"Names");
        let named = |key: &[u8]| names.is_some_and(|n| self.entry(n, key).is_some());
        let mut annotations = false;
        for page in &self.pages {
            if let Ok(page) = doc.get_dictionary(*page) {
                let list = self.entry(page, b"Annots").and_then(|a| a.as_array().ok());
                annotations |= list.is_some_and(|a| {
                    a.iter().any(|annotation| {
                        let widget = self
                            .follow(annotation)
                            .as_dict()
                            .and_then(|d| d.get(b"Subtype"));
                        !widget.is_ok_and(|s| s.as_name().is_ok_and(|n| n == b"Widget"))
                    })
                });
            }
        }
        note(
            has(b"Metadata") || doc.trailer.has(b"Info"),
            Dropped::Metadata,
        );
        note(named(b"EmbeddedFiles") || has(b"AF"), Dropped::Attachments);
        note(
            named(b"JavaScript") || has(b"OpenAction") || has(b"AA"),
            Dropped::Scripts,
        );
        note(
            has(b"Outlines") || has(b"Dests") || named(b"Dests"),
            Dropped::Bookmarks,
        );
        note(has(b"AcroForm"), Dropped::FormFields);
        note(annotations, Dropped::Annotations);
        note(has(b"StructTreeRoot"), Dropped::Structure);
        note(self.has_layers(), Dropped::Layers);
        found
    }

    /// Collects text from outside the pages that says who or what the document
    /// is about.
    pub fn hints(&self) -> Vec<Hint> {
        let mut hints = Vec::new();
        let mut add = |origin, label: Option<&Object>, text: Option<&Object>| {
            let read = |object: &Object| lopdf::decode_text_string(object).ok();
            let text = text.and_then(read).unwrap_or_default();
            if !text.trim().is_empty() {
                hints.push(Hint {
                    origin,
                    label: label.and_then(read).unwrap_or_default(),
                    text,
                });
            }
        };
        for (key, value) in self.dict(&self.doc.trailer, b"Info").into_iter().flatten() {
            let label = Object::string_literal(key.clone());
            add(Origin::Metadata, Some(&label), Some(self.follow(value)));
        }
        for page in &self.pages {
            let page = self.doc.get_dictionary(*page).ok();
            let list = page.and_then(|p| self.entry(p, b"Annots")?.as_array().ok());
            for annotation in list.into_iter().flatten() {
                let Object::Dictionary(annotation) = self.follow(annotation) else {
                    continue;
                };
                let entry = |key: &[u8]| self.entry(annotation, key);
                if is_name(annotation, b"Subtype", b"Widget") {
                    // Several widgets can belong to one field.
                    let parent = self.dict(annotation, b"Parent");
                    let either = |key| entry(key).or_else(|| self.entry(parent?, key));
                    add(Origin::FormField, either(b"T"), either(b"V"));
                } else {
                    let label = |text: &str| Object::string_literal(text);
                    add(Origin::Annotation, Some(&label("Author")), entry(b"T"));
                    add(Origin::Annotation, Some(&label("Text")), entry(b"Contents"));
                }
            }
        }
        hints
    }

    pub fn page(&self, index: usize) -> PageResult<Tree> {
        let id = self.pages[index];
        let page = self.doc.get_dictionary(id).map_err(|_| Obstacle::Content)?;
        let content = self.page_content(page)?;
        let resources = match self.inherited(id, b"Resources") {
            Some(Object::Dictionary(d)) => d.clone(),
            _ => Dictionary::new(),
        };
        let mut tree = Tree::default();
        let state = State {
            ctm: Affine::IDENTITY,
            font_size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
        };
        self.node(
            &mut tree,
            &content,
            &resources,
            Dictionary::new(),
            state,
            false,
            0,
        )?;
        // Annotations are placed on the page itself, whatever state it is left in.
        let bracket = |operator| Item {
            op: Operation::new(operator, vec![]),
            kind: Kind::Other,
            state,
            hidden: false,
        };
        tree.nodes[0].items.insert(0, bracket("q"));
        tree.nodes[0].items.push(bracket("Q"));
        self.annotations(&mut tree, page, state)?;
        Ok(tree)
    }

    fn page_content(&self, page: &Dictionary) -> PageResult<Vec<u8>> {
        let parts: Vec<&Object> = match self.entry(page, b"Contents") {
            None => return Ok(Vec::new()),
            Some(Object::Array(parts)) => parts.iter().map(|p| self.follow(p)).collect(),
            Some(single) => vec![single],
        };
        let mut content = Vec::new();
        for part in parts {
            let stream = part.as_stream().map_err(|_| Obstacle::Content)?;
            content.extend(plain(stream)?);
            content.push(b'\n');
        }
        Ok(content)
    }

    #[allow(clippy::too_many_arguments)]
    fn node(
        &self,
        tree: &mut Tree,
        content: &[u8],
        resources: &Dictionary,
        form: Dictionary,
        mut state: State,
        hidden: bool,
        depth: usize,
    ) -> PageResult<usize> {
        if depth > MAX_DEPTH {
            return Err(Obstacle::Content);
        }
        let index = tree.nodes.len();
        let kept = self.check_resources(tree, resources)?;
        tree.nodes.push(Node {
            items: Vec::new(),
            resources: kept,
            form,
        });

        let mut items = Vec::new();
        let mut saved = Vec::new();
        // One entry per open marked-content section: is it a hidden layer?
        let mut sections = Vec::new();
        let mut clip = false;
        let mut open_path = false;

        for op in operations(content)? {
            let left = self.budget.get().checked_sub(1).ok_or(Obstacle::Content)?;
            self.budget.set(left);
            let hidden = hidden || sections.contains(&true);
            let mut push = |op: Operation, kind: Kind, state: State| {
                items.push(Item {
                    op,
                    kind,
                    state,
                    hidden,
                });
            };
            match op.operator.as_str() {
                "q" => {
                    saved.push(state);
                    push(op, Kind::Other, state);
                }
                "Q" => {
                    // A restore without a save would affect what follows.
                    if let Some(previous) = saved.pop() {
                        state = previous;
                        push(op, Kind::Other, state);
                    }
                }
                "cm" => {
                    state.ctm *= matrix(&op.operands)?;
                    push(op, Kind::Other, state);
                }
                "Tf" => {
                    state.font_size = value(&op, 1)?;
                    push(op, Kind::Other, state);
                }
                "Tc" => {
                    state.char_space = value(&op, 0)?;
                    push(op, Kind::Other, state);
                }
                "Tw" => {
                    state.word_space = value(&op, 0)?;
                    push(op, Kind::Other, state);
                }
                "gs" => {
                    let name = name(&op)?;
                    let settings = self
                        .dict(resources, b"ExtGState")
                        .and_then(|d| self.dict(d, name));
                    if settings.is_some_and(|s| s.has(b"Font")) {
                        return Err(Obstacle::Text);
                    }
                    push(op, Kind::Other, state);
                }
                "Tj" | "TJ" => push(op, Kind::Show, state),
                "'" | "\"" => {
                    let mut operands = op.operands;
                    let text = operands.pop().ok_or(Obstacle::Content)?;
                    if let [word, char] = operands.as_slice() {
                        state.word_space = float(word)?;
                        state.char_space = float(char)?;
                        push(Operation::new("Tw", vec![word.clone()]), Kind::Other, state);
                        push(Operation::new("Tc", vec![char.clone()]), Kind::Other, state);
                    }
                    push(Operation::new("T*", vec![]), Kind::Other, state);
                    push(Operation::new("Tj", vec![text]), Kind::Show, state);
                }
                "m" | "l" | "c" | "v" | "y" | "h" | "re" => {
                    open_path = true;
                    push(op, Kind::Path, state);
                }
                "W" | "W*" => {
                    clip = true;
                    open_path = true;
                    push(op, Kind::Path, state);
                }
                "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "S" | "s" | "n" => {
                    push(op, Kind::Paint(clip), state);
                    clip = false;
                    open_path = false;
                }
                "sh" => push(op, Kind::Shading, state),
                "BI" => push(op, Kind::Image, state),
                "Do" => {
                    let name = name(&op)?;
                    let reference = self
                        .dict(resources, b"XObject")
                        .and_then(|d| d.get(name).ok());
                    // A missing target draws nothing.
                    let Some(reference) = reference else { continue };
                    let Ok(target) = self.follow(reference).as_stream() else {
                        continue;
                    };
                    // From here on the target is named directly.
                    let op = Operation::new("Do", vec![reference.clone()]);
                    let hidden = hidden || self.is_hidden(target.dict.get(b"OC").ok())?;
                    match target.dict.get(b"Subtype").and_then(Object::as_name) {
                        Ok(b"Image") => items.push(Item {
                            op,
                            kind: Kind::Image,
                            state,
                            hidden,
                        }),
                        Ok(b"Form") => {
                            let child = self.form(tree, target, resources, state, hidden, depth)?;
                            items.push(Item {
                                op,
                                kind: Kind::Form(child),
                                state,
                                hidden,
                            });
                        }
                        _ => {}
                    }
                }
                "BMC" => sections.push(false),
                "BDC" => {
                    let is_layer =
                        op.operands.first().and_then(|t| t.as_name().ok()) == Some(b"OC");
                    let layer = match op.operands.get(1) {
                        Some(Object::Name(name)) if is_layer => self
                            .dict(resources, b"Properties")
                            .and_then(|d| d.get(name).ok()),
                        _ => None,
                    };
                    sections.push(self.is_hidden(layer)?);
                }
                "EMC" => {
                    sections.pop();
                }
                known if KEPT.contains(&known) => push(op, Kind::Other, state),
                _ => {}
            }
        }
        if open_path {
            // It would otherwise join, or clip, whatever is drawn next.
            items.push(Item {
                op: Operation::new("n", vec![]),
                kind: Kind::Paint(clip),
                state,
                hidden: false,
            });
        }
        for state in saved.into_iter().rev() {
            items.push(Item {
                op: Operation::new("Q", vec![]),
                kind: Kind::Other,
                state,
                hidden: false,
            });
        }
        tree.nodes[index].items = items;
        Ok(index)
    }

    fn form(
        &self,
        tree: &mut Tree,
        stream: &Stream,
        outer: &Dictionary,
        mut state: State,
        hidden: bool,
        depth: usize,
    ) -> PageResult<usize> {
        let mut form = Dictionary::new();
        for key in ["BBox", "Matrix", "Group"] {
            if let Some(value) = self.entry(&stream.dict, key.as_bytes()) {
                form.set(key, self.resolved(value));
            }
        }
        if let Ok(Object::Array(values)) = form.get(b"Matrix") {
            state.ctm *= matrix(values)?;
        }
        let resources = self.dict(&stream.dict, b"Resources").unwrap_or(outer);
        self.node(
            tree,
            &plain(stream)?,
            resources,
            form,
            state,
            hidden,
            depth + 1,
        )
    }

    /// Whether a layer reference means the content is not shown.
    fn is_hidden(&self, layer: Option<&Object>) -> PageResult<bool> {
        let (Some(layer), Some(off)) = (layer, &self.hidden_layers) else {
            return Ok(false);
        };
        if let Ok(id) = layer.as_reference()
            && off.contains(&id)
        {
            return Ok(true);
        }
        let Object::Dictionary(dict) = self.follow(layer) else {
            return Ok(false);
        };
        if !is_name(dict, b"Type", b"OCMD") {
            return Ok(false);
        }
        let member_off = match dict.get(b"OCGs") {
            Ok(Object::Reference(id)) if off.contains(id) => true,
            Ok(list) => match self.follow(list) {
                Object::Array(ids) => ids
                    .iter()
                    .any(|o| o.as_reference().is_ok_and(|id| off.contains(&id))),
                _ => false,
            },
            Err(_) => false,
        };
        if dict.has(b"VE") || member_off || (dict.has(b"P") && !is_name(dict, b"P", b"AnyOn")) {
            return Err(Obstacle::Layers);
        }
        Ok(false)
    }

    /// Adds what annotations and form fields show to the page.
    fn annotations(&self, tree: &mut Tree, page: &Dictionary, state: State) -> PageResult<()> {
        const HIDDEN: i64 = 1 << 1;
        const NO_VIEW: i64 = 1 << 5;
        let Some(Object::Array(list)) = self.entry(page, b"Annots") else {
            return Ok(());
        };
        let defaults = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| self.dict(c, b"AcroForm"))
            .and_then(|f| self.dict(f, b"DR"))
            .cloned()
            .unwrap_or_default();
        for annotation in list {
            let Object::Dictionary(annotation) = self.follow(annotation) else {
                continue;
            };
            let flags = self
                .entry(annotation, b"F")
                .and_then(|f| f.as_i64().ok())
                .unwrap_or(0);
            let popup = is_name(annotation, b"Subtype", b"Popup");
            if flags & (HIDDEN | NO_VIEW) != 0 || popup {
                continue;
            }
            tree.has_undrawn |= self.is_undrawn(annotation);
            let Some(appearance) = self.appearance(annotation) else {
                continue;
            };
            let Some(rect) = self.rect(annotation, b"Rect") else {
                continue;
            };
            let placement = self.placement(appearance, rect)?;
            let hidden = self.is_hidden(annotation.get(b"OC").ok())?;
            let inner = State {
                ctm: placement,
                ..state
            };
            let child = self.form(tree, appearance, &defaults, inner, hidden, 0)?;
            let numbers = placement.as_coeffs().map(Object::Real).to_vec();
            for (op, kind) in [
                (Operation::new("q", vec![]), Kind::Other),
                (Operation::new("cm", numbers), Kind::Other),
                (Operation::new("Do", vec![]), Kind::Form(child)),
                (Operation::new("Q", vec![]), Kind::Other),
            ] {
                tree.nodes[0].items.push(Item {
                    op,
                    kind,
                    state: inner,
                    hidden,
                });
            }
        }
        Ok(())
    }

    /// Whether an annotation has content that viewers draw by themselves.
    fn is_undrawn(&self, annotation: &Dictionary) -> bool {
        let form = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| self.dict(c, b"AcroForm"));
        let outdated = form
            .and_then(|f| self.entry(f, b"NeedAppearances"))
            .is_some_and(|need| need.as_bool().unwrap_or(false));
        let drawn = self.dict(annotation, b"AP").is_some();
        match annotation.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Link" | b"Text" | b"FileAttachment") => false,
            // The file can ask for its drawings of fields to be replaced.
            Ok(b"Widget") if !drawn || outdated => {
                let mut field = annotation;
                for _ in 0..MAX_DEPTH {
                    if let Some(value) = self.entry(field, b"V") {
                        let empty = value.as_str().is_ok_and(<[u8]>::is_empty);
                        let choice = drawn && value.as_name().is_ok();
                        return !empty && !choice && !is_name(field, b"V", b"Off");
                    }
                    match self.dict(field, b"Parent") {
                        Some(parent) => field = parent,
                        None => break,
                    }
                }
                false
            }
            _ => !drawn,
        }
    }

    fn appearance<'a>(&'a self, annotation: &'a Dictionary) -> Option<&'a Stream> {
        match self.entry(self.dict(annotation, b"AP")?, b"N")? {
            Object::Stream(stream) => Some(stream),
            Object::Dictionary(states) => {
                let state = self
                    .entry(annotation, b"AS")
                    .and_then(|s| s.as_name().ok())
                    .unwrap_or(b"Off");
                self.entry(states, state)?.as_stream().ok()
            }
            _ => None,
        }
    }

    /// Maps an appearance onto its annotation, as the PDF standard describes.
    fn placement(&self, appearance: &Stream, rect: Rect) -> PageResult<Affine> {
        let bbox = self
            .rect(&appearance.dict, b"BBox")
            .ok_or(Obstacle::Content)?;
        let own = match self.entry(&appearance.dict, b"Matrix") {
            Some(Object::Array(values)) => matrix(values)?,
            _ => Affine::IDENTITY,
        };
        let drawn = own.transform_rect_bbox(bbox);
        if drawn.width() <= 0.0 || drawn.height() <= 0.0 {
            return Err(Obstacle::Content);
        }
        let (sx, sy) = (rect.width() / drawn.width(), rect.height() / drawn.height());
        Ok(Affine::new([
            sx,
            0.0,
            0.0,
            sy,
            rect.x0 - sx * drawn.x0,
            rect.y0 - sy * drawn.y0,
        ]))
    }

    fn rect(&self, dict: &Dictionary, key: &[u8]) -> Option<Rect> {
        let Object::Array(values) = self.entry(dict, key)? else {
            return None;
        };
        let values: Option<Vec<f64>> = values.iter().map(|v| float(self.follow(v)).ok()).collect();
        match values?[..] {
            [a, b, c, d] => Some(Rect::from_points(Point::new(a, b), Point::new(c, d))),
            _ => None,
        }
    }

    /// Copies the resource categories that are needed, after checking that no
    /// text hides in patterns, masks or glyph descriptions.
    fn check_resources(&self, tree: &mut Tree, resources: &Dictionary) -> PageResult<Dictionary> {
        let mut kept = Dictionary::new();
        for key in ["Font", "ExtGState", "ColorSpace", "Pattern", "Shading"] {
            if let Some(category) = self.dict(resources, key.as_bytes()) {
                kept.set(key, category.clone());
            }
        }
        for (_, pattern) in self.dict(resources, b"Pattern").into_iter().flatten() {
            if self.follow(pattern).as_stream().is_ok() {
                tree.has_pattern_or_mask = true;
                self.check_auxiliary(pattern, 0)?;
            }
        }
        for (_, settings) in self.dict(resources, b"ExtGState").into_iter().flatten() {
            if let Object::Dictionary(settings) = self.follow(settings)
                && let Some(mask) = self.dict(settings, b"SMask")
                && let Ok(group) = mask.get(b"G")
            {
                tree.has_pattern_or_mask = true;
                self.check_auxiliary(group, 0)?;
            }
        }
        for (_, font) in self.dict(resources, b"Font").into_iter().flatten() {
            if let Object::Dictionary(font) = self.follow(font)
                && let Some(glyphs) = self.dict(font, b"CharProcs")
            {
                for (_, glyph) in glyphs {
                    self.check_auxiliary(glyph, 0)?;
                }
            }
        }
        Ok(kept)
    }

    fn check_auxiliary(&self, object: &Object, depth: usize) -> PageResult<()> {
        let id = object.as_reference().map_err(|_| Obstacle::Content)?;
        let known = self.auxiliary.borrow().get(&id).copied();
        let result = match known {
            Some(result) => result,
            None => {
                if depth > MAX_DEPTH {
                    return Err(Obstacle::Content);
                }
                let stream = self
                    .follow(object)
                    .as_stream()
                    .map_err(|_| Obstacle::Content)?;
                // Recorded first, so that content which refers to itself ends.
                let mut result = Auxiliary { has_text: false };
                self.auxiliary.borrow_mut().insert(id, result);
                for op in operations(&plain(stream)?)? {
                    result.has_text |= matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"");
                }
                self.auxiliary.borrow_mut().insert(id, result);
                let nested = self
                    .dict(&stream.dict, b"Resources")
                    .and_then(|r| self.dict(r, b"XObject"));
                for (_, nested) in nested.into_iter().flatten() {
                    let form = self
                        .follow(nested)
                        .as_stream()
                        .is_ok_and(|s| is_name(&s.dict, b"Subtype", b"Form"));
                    if form {
                        self.check_auxiliary(nested, depth + 1)?;
                    }
                }
                result
            }
        };
        if result.has_text {
            Err(Obstacle::NestedText)
        } else {
            Ok(())
        }
    }
}

/// Removes everything but drawing instructions from a pattern, mask or glyph.
pub(crate) fn filter_auxiliary(stream: &mut Stream) -> PageResult<()> {
    let mut kept = Vec::new();
    for op in operations(&plain(stream)?)? {
        let drawing = matches!(
            op.operator.as_str(),
            "m" | "l"
                | "c"
                | "v"
                | "y"
                | "h"
                | "re"
                | "W"
                | "W*"
                | "f"
                | "F"
                | "f*"
                | "B"
                | "B*"
                | "b"
                | "b*"
                | "S"
                | "s"
                | "n"
                | "sh"
                | "BI"
                | "Do"
                | "d0"
                | "d1"
        );
        if drawing || KEPT.contains(&op.operator.as_str()) {
            kept.push(op);
        }
    }
    let content = Content { operations: kept }
        .encode()
        .map_err(|_| Obstacle::Content)?;
    stream.set_plain_content(content);
    Ok(())
}

/// Fails unless all of `content` is understood. The more lenient decoders
/// silently leave out whatever follows a mistake.
fn operations(content: &[u8]) -> PageResult<Vec<Operation>> {
    match Content::decode_strict(content) {
        Ok(content) => Ok(content.operations),
        Err(_) => Err(Obstacle::Content),
    }
}

fn plain(stream: &Stream) -> PageResult<Vec<u8>> {
    stream
        .get_plain_content_with_limit(MAX_STREAM)
        .map_err(|_| Obstacle::Content)
}

fn resolve<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Object> {
    doc.dereference(object).ok().map(|(_, o)| o)
}

fn hidden_layers(doc: &Document) -> Option<HashSet<ObjectId>> {
    let catalog = doc.catalog().ok()?;
    let layers = resolve(doc, catalog.get(b"OCProperties").ok()?)?
        .as_dict()
        .ok()?;
    let ids = |dict: &Dictionary, key: &[u8]| -> Vec<ObjectId> {
        match dict.get(key).ok().and_then(|o| resolve(doc, o)) {
            Some(Object::Array(list)) => {
                list.iter().filter_map(|o| o.as_reference().ok()).collect()
            }
            _ => Vec::new(),
        }
    };
    let mut off = HashSet::new();
    if let Some(Object::Dictionary(config)) = layers.get(b"D").ok().and_then(|o| resolve(doc, o)) {
        if is_name(config, b"BaseState", b"OFF") {
            off.extend(ids(layers, b"OCGs"));
        }
        for id in ids(config, b"ON") {
            off.remove(&id);
        }
        off.extend(ids(config, b"OFF"));
    }
    Some(off)
}

pub(crate) fn float(object: &Object) -> PageResult<f64> {
    object.as_float_f64().map_err(|_| Obstacle::Content)
}

fn value(op: &Operation, index: usize) -> PageResult<f64> {
    float(op.operands.get(index).ok_or(Obstacle::Content)?)
}

fn name(op: &Operation) -> PageResult<&[u8]> {
    let first = op.operands.first().ok_or(Obstacle::Content)?;
    first.as_name().map_err(|_| Obstacle::Content)
}

fn matrix(values: &[Object]) -> PageResult<Affine> {
    let values = values.iter().map(float).collect::<PageResult<Vec<_>>>()?;
    let six: [f64; 6] = values.try_into().map_err(|_| Obstacle::Content)?;
    Ok(Affine::new(six))
}

fn is_name(dict: &Dictionary, key: &[u8], expected: &[u8]) -> bool {
    dict.get(key)
        .and_then(Object::as_name)
        .is_ok_and(|name| name == expected)
}
