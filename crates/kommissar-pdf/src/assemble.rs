//! Writes new documents from trees of drawing instructions.

use std::collections::HashMap;

use kommissar_model::Refusal;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use crate::analyse::{Raster, tag_name};
use crate::edit::{Edit, PageEdits, Place};
use crate::flatten::Picture;
use crate::normalize::{Kind, Source, Tree, filter_auxiliary};
use crate::{PageResult, Result};

/// Entries that never influence how a page looks and can carry other data.
const DROPPED_KEYS: &[&[u8]] = &[
    b"AF",
    b"Alternates",
    b"CharSet",
    b"FontFamily",
    b"LastModified",
    b"Measure",
    b"Metadata",
    b"OC",
    b"OPI",
    b"PieceInfo",
    b"ProcSet",
    b"Properties",
    b"PtData",
    b"StructParent",
    b"StructParents",
    b"Thumb",
];

pub(crate) enum PageOutput {
    Edited(PageEdits),
    Picture(Picture),
}

/// A copy in which every text and image instruction is tagged.
pub(crate) struct Output {
    pub bytes: Vec<u8>,
    /// Where the instruction with each tag is.
    pub tags: Vec<Place>,
}

impl Output {
    pub fn tagged(source: &Source, trees: &[PageResult<Tree>]) -> Result<Self> {
        let mut writer = Writer::new(source);
        let mut tags = Vec::new();
        let mut pages = Vec::new();
        for (index, tree) in trees.iter().enumerate() {
            let mut page = source.page_geometry(index);
            if let Ok(tree) = tree {
                let mut mode = Mode::Tagged {
                    page: index,
                    tags: &mut tags,
                };
                writer.fill(&mut page, tree, &mut mode)?;
            }
            pages.push(page);
        }
        let bytes = writer.finish(pages)?;
        Ok(Self { bytes, tags })
    }
}

/// Writes the redacted document.
pub(crate) fn finished(
    source: &Source,
    trees: &[PageResult<Tree>],
    outputs: Vec<PageOutput>,
) -> Result<Vec<u8>> {
    let mut writer = Writer::new(source);
    let mut pages = Vec::new();
    for (index, (tree, output)) in trees.iter().zip(outputs).enumerate() {
        pages.push(match (tree, output) {
            (Ok(tree), PageOutput::Edited(edits)) => {
                let mut page = source.page_geometry(index);
                writer.fill(&mut page, tree, &mut Mode::Edited(&edits))?;
                page
            }
            (_, PageOutput::Picture(picture)) => writer.picture(picture)?,
            (Err(_), PageOutput::Edited(_)) => return Err(Refusal::NotClean),
        });
    }
    for id in source.auxiliary_streams() {
        if let Ok(stream) = writer
            .doc
            .get_object_mut(id)
            .and_then(Object::as_stream_mut)
        {
            filter_auxiliary(stream).map_err(|_| Refusal::Damaged)?;
        }
    }
    writer.finish(pages)
}

enum Mode<'a> {
    Tagged {
        page: usize,
        tags: &'a mut Vec<Place>,
    },
    Edited(&'a PageEdits),
}

struct Writer {
    doc: Document,
    /// Nested content that was already written, to share identical copies.
    written: HashMap<(Vec<u8>, String), ObjectId>,
}

impl Writer {
    fn new(source: &Source) -> Self {
        Self {
            doc: source.doc.clone(),
            written: HashMap::new(),
        }
    }

    fn fill(&mut self, page: &mut Dictionary, tree: &Tree, mode: &mut Mode<'_>) -> Result<()> {
        let (mut content, resources) = self.node(tree, 0, mode)?;
        if let Mode::Edited(edits) = mode {
            content.extend(black_boxes(edits));
        }
        let content = self.doc.add_object(Stream::new(Dictionary::new(), content));
        page.set("Resources", resources);
        page.set("Contents", content);
        Ok(())
    }

    fn node(
        &mut self,
        tree: &Tree,
        n: usize,
        mode: &mut Mode<'_>,
    ) -> Result<(Vec<u8>, Dictionary)> {
        let node = &tree.nodes[n];
        let mut operations = Vec::with_capacity(node.items.len());
        let mut named = Dictionary::new();
        for (i, item) in node.items.iter().enumerate() {
            let edit = match mode {
                Mode::Edited(edits) => edits.edits.get(&(n, i)),
                Mode::Tagged { .. } => None,
            };
            let mut op = match edit {
                Some(Edit::Drop) => continue,
                Some(Edit::Replace(op)) => op.clone(),
                _ => item.op.clone(),
            };
            let target = match (item.kind, edit) {
                (_, Some(Edit::Image(raster))) => {
                    op = Operation::new("Do", vec![]);
                    Some(self.image(raster)?)
                }
                (Kind::Form(child), _) => {
                    let (content, resources) = self.node(tree, child, mode)?;
                    Some(self.form(&tree.nodes[child].form, content, resources))
                }
                (Kind::Image, _) if op.operator == "Do" => {
                    let id = op.operands.first().and_then(|o| o.as_reference().ok());
                    Some(id.ok_or(Refusal::Damaged)?)
                }
                _ => None,
            };
            if let Some(target) = target {
                let name = format!("X{}", named.len());
                named.set(name.as_str(), target);
                op.operands = vec![Object::Name(name.into_bytes())];
            }
            match mode {
                Mode::Tagged { page, tags } if matches!(item.kind, Kind::Show | Kind::Image) => {
                    let tag = Object::Name(tag_name(tags.len()).into_bytes());
                    tags.push((*page, n, i));
                    operations.push(Operation::new("BMC", vec![tag]));
                    operations.push(op);
                    operations.push(Operation::new("EMC", vec![]));
                }
                _ => operations.push(op),
            }
        }
        let mut resources = node.resources.clone();
        if !named.is_empty() {
            resources.set("XObject", named);
        }
        let content = Content { operations }
            .encode()
            .map_err(|_| Refusal::Damaged)?;
        Ok((content, resources))
    }

    fn form(&mut self, entries: &Dictionary, content: Vec<u8>, resources: Dictionary) -> ObjectId {
        let mut dict = entries.clone();
        dict.set("Type", "XObject");
        dict.set("Subtype", "Form");
        dict.set("Resources", resources);
        let key = (content, format!("{dict:?}"));
        if let Some(id) = self.written.get(&key) {
            return *id;
        }
        let id = self.doc.add_object(Stream::new(dict, key.0.clone()));
        self.written.insert(key, id);
        id
    }

    fn image(&mut self, raster: &Raster) -> Result<ObjectId> {
        let entries = |width: u32, height: u32| {
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(width),
                "Height" => i64::from(height),
                "BitsPerComponent" => 8,
            }
        };
        let mut dict = entries(raster.width, raster.height);
        if raster.channels == 0 {
            let (width, _, shape) = raster.alpha.as_ref().ok_or(Refusal::Damaged)?;
            dict.set("BitsPerComponent", 1);
            dict.set("ImageMask", true);
            // A set bit paints.
            dict.set("Decode", vec![1.into(), 0.into()]);
            let bits = shape
                .chunks((*width).max(1) as usize)
                .flat_map(|row| row.chunks(8).map(pack_bits))
                .collect();
            return Ok(self.doc.add_object(Stream::new(dict, bits)));
        }
        if let Some((width, height, alpha)) = &raster.alpha {
            let mut mask = entries(*width, *height);
            mask.set("ColorSpace", "DeviceGray");
            let mask = self.doc.add_object(Stream::new(mask, alpha.clone()));
            dict.set("SMask", mask);
        }
        let space = if raster.channels == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        dict.set("ColorSpace", space);
        Ok(self
            .doc
            .add_object(Stream::new(dict, raster.pixels.clone())))
    }

    fn picture(&mut self, picture: Picture) -> Result<Dictionary> {
        let (width, height) = (picture.page_width, picture.page_height);
        let image = self.image(&picture.raster)?;
        let content = format!("q {width} 0 0 {height} 0 0 cm /X0 Do Q");
        let content = self
            .doc
            .add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        Ok(dictionary! {
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(width), Object::Real(height)],
            "Resources" => dictionary! { "XObject" => dictionary! { "X0" => image } },
            "Contents" => content,
        })
    }

    /// Gives the document a new root, and drops everything not reached from it.
    fn finish(mut self, pages: Vec<Dictionary>) -> Result<Vec<u8>> {
        let root = self.doc.new_object_id();
        let list = self.doc.new_object_id();
        let mut kids = Vec::with_capacity(pages.len());
        for mut page in pages {
            page.set("Type", "Page");
            page.set("Parent", list);
            kids.push(Object::Reference(self.doc.add_object(page)));
        }
        let count = i64::try_from(kids.len()).map_err(|_| Refusal::TooLarge)?;
        let pages = dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids };
        self.doc.objects.insert(list, pages.into());
        let catalog = dictionary! { "Type" => "Catalog", "Pages" => list };
        self.doc.objects.insert(root, catalog.into());
        self.doc.trailer = dictionary! { "Root" => root };

        self.doc.objects.values_mut().for_each(sweep);
        self.doc.prune_objects();
        self.doc.renumber_objects();
        self.doc.compress();
        self.doc.version = "1.7".into();
        let mut bytes = Vec::new();
        self.doc.save_to(&mut bytes).map_err(|_| Refusal::Damaged)?;
        Ok(bytes)
    }
}

fn sweep(object: &mut Object) {
    let dict = match object {
        Object::Array(items) => return items.iter_mut().for_each(sweep),
        Object::Dictionary(dict) => dict,
        Object::Stream(stream) => &mut stream.dict,
        _ => return,
    };
    for key in DROPPED_KEYS {
        dict.remove(key);
    }
    dict.iter_mut().for_each(|(_, value)| sweep(value));
}

fn pack_bits(pixels: &[u8]) -> u8 {
    (pixels.iter().enumerate()).fold(0, |bits, (i, p)| bits | u8::from(*p >= 128) << (7 - i))
}

fn black_boxes(edits: &PageEdits) -> Vec<u8> {
    let mut content = String::from("\nq 0 g");
    for corners in &edits.boxes {
        for (point, operator) in corners.iter().zip(["m", "l", "l", "l"]) {
            content += &format!(" {:.3} {:.3} {operator}", point.x, point.y);
        }
        content += " h f";
    }
    content += " Q";
    content.into_bytes()
}
