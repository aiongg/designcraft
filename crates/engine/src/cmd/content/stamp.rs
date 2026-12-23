//! Stamps: a short hash of what a linked object or story shows, by which a changed parent and a
//! locally edited child are told apart. A stamp depends on the content alone, so undoing an edit
//! gives the old one back. Where an object is, its layer, name, lock and visibility are no part of
//! it.
//!
//! [`take`] is the one list of which property belongs to which [`LinkPart`]: an update copies a part
//! with it, and a stamp hashes what it copies.

use std::collections::HashMap;

use designcraft_doc::{
    Asset, AssetId, Content, Document, Item, ItemId, LayerId, LinkPart, LinkedObject, PartStamps, Shape, SourceKey, Story, StoryId, TextFrame,
    TextFrameOptions,
};
use serde_json::{Map, Value, json};

/// Objects nested deeper than this count as unchanged.
const MAX_DEPTH: usize = 64;

/// The content hashes of assets whose record has none, by the bytes' key: hashing a picture again
/// for every stamp would take too long.
pub type AssetHashes = HashMap<SourceKey, String>;

/// Copies the properties of `part` from `from` to `to`, two objects of one document. The content of
/// a text frame is its story, which stays the caller's; the options of the frame belong to
/// [`LinkPart::SizeShape`] and [`LinkPart::Others`].
pub(super) fn take(to: &mut Item, from: &Item, part: LinkPart) {
    // A group has no path of its own: the outline goes with the content where only one is a group.
    let same_nature = to.is_group() == from.is_group();
    match part {
        LinkPart::Appearance => {
            to.fill.clone_from(&from.fill);
            to.stroke.clone_from(&from.stroke);
            to.corners.clone_from(&from.corners);
            to.opacity = from.opacity;
            to.blend = from.blend;
            to.effects.clone_from(&from.effects);
            to.levels.clone_from(&from.levels);
            to.object_style.clone_from(&from.object_style);
        }
        LinkPart::SizeShape => {
            if same_nature {
                to.shape = from.shape;
                to.path.clone_from(&from.path);
            }
            let [a, b, c, d, _, _] = from.xf.as_coeffs();
            let [_, _, _, _, x, y] = to.xf.as_coeffs();
            to.xf = designcraft_geom::Affine::new([a, b, c, d, x, y]);
        }
        LinkPart::Interactivity => {
            to.states.clone_from(&from.states);
            to.active_state = from.active_state;
            to.button.clone_from(&from.button);
            // A field keeps the name it has here: fields of one name fill together.
            let name = to.form_field.as_ref().map(|f| f.name.clone());
            to.form_field.clone_from(&from.form_field);
            if let (Some(field), Some(name)) = (to.form_field.as_mut(), name) {
                field.name = name;
            }
            to.hidden_until_triggered = from.hidden_until_triggered;
        }
        LinkPart::FrameContent => {
            if !same_nature {
                to.shape = from.shape;
                to.path.clone_from(&from.path);
            }
            to.media.clone_from(&from.media);
            to.pdf_hidden_layers.clone_from(&from.pdf_hidden_layers);
            to.pdf_layer_override = from.pdf_layer_override;
            to.live_caption.clone_from(&from.live_caption);
            to.graphic_type = from.graphic_type;
            to.placed_page.clone_from(&from.placed_page);
            if !(to.is_text_frame() && from.is_text_frame()) {
                to.content.clone_from(&from.content);
            }
        }
        LinkPart::Others => {
            to.wrap.clone_from(&from.wrap);
            to.export_options.clone_from(&from.export_options);
            to.alt_text.clone_from(&from.alt_text);
            to.xml_tag.clone_from(&from.xml_tag);
            to.liquid.clone_from(&from.liquid);
            to.flex.clone_from(&from.flex);
            to.isolate = from.isolate;
            to.knockout = from.knockout;
            to.nonprinting = from.nonprinting;
        }
    }
    if let (Content::Text(to), Content::Text(from)) = (&mut to.content, &from.content) {
        take_frame_options(&mut to.options, &from.options, part);
    }
}

/// [`take`] for the options of a text frame.
fn take_frame_options(to: &mut TextFrameOptions, from: &TextFrameOptions, part: LinkPart) {
    // Every option belongs to one of the two parts: the one asked for comes from `from`.
    let kept = match part {
        LinkPart::SizeShape => std::mem::replace(to, from.clone()),
        LinkPart::Others => from.clone(),
        _ => return,
    };
    // `kept` now holds the values of Others, `to` those of Size and Shape.
    to.vertical_justification = kept.vertical_justification;
    to.vj_paragraph_spacing_limit = kept.vj_paragraph_spacing_limit;
    to.first_baseline = kept.first_baseline;
    to.first_baseline_min = kept.first_baseline_min;
    to.ignore_wrap = kept.ignore_wrap;
    to.auto_size = kept.auto_size;
    to.auto_size_ref = kept.auto_size_ref;
    to.auto_size_use_min_height = kept.auto_size_use_min_height;
    to.auto_size_min_height = kept.auto_size_min_height;
    to.auto_size_use_min_width = kept.auto_size_use_min_width;
    to.auto_size_min_width = kept.auto_size_min_width;
    to.auto_size_no_line_breaks = kept.auto_size_no_line_breaks;
    to.baseline_grid = kept.baseline_grid;
    to.path = kept.path;
}

/// The stamps of the parts of `object` in `d`; a story has the content stamp alone. `None` when `d`
/// holds no such object.
pub(super) fn part_stamps(d: &Document, object: LinkedObject, assets: &mut AssetHashes) -> Option<PartStamps> {
    let mut stamper = Stamper { d, assets, open: Vec::new() };
    let mut out = PartStamps::default();
    match object {
        LinkedObject::Story(id) => out.frame_content = hash(&stamper.story(d.story(id)?)),
        LinkedObject::Item(id) => {
            let it = d.item(id).or_else(|| d.anchored_item(id))?;
            for part in LinkPart::ALL {
                *out.of_mut(part) = hash(&stamper.part(it, part));
            }
        }
    }
    Some(out)
}

/// The stamp of the whole of `object`, from the stamps of its parts.
pub(super) fn whole(object: LinkedObject, parts: &PartStamps) -> String {
    match object {
        LinkedObject::Story(_) => parts.frame_content.clone(),
        LinkedObject::Item(_) => hash(&json!(LinkPart::ALL.map(|p| parts.of(p)))),
    }
}

/// The first 64 bits of the SHA-256 of `v` as JSON, in hex.
fn hash(v: &Value) -> String {
    let digest = crate::asset_io::content_hash(v.to_string().as_bytes());
    digest.trim_start_matches("sha256:").chars().take(16).collect()
}

struct Stamper<'a> {
    d: &'a Document,
    assets: &'a mut AssetHashes,
    /// The stories being read, each inside the one before: a frame anchored in its own story ends
    /// the walk.
    open: Vec<StoryId>,
}

impl Stamper<'_> {
    /// What `part` of `it` holds: the part taken by an object that has nothing else.
    fn part(&mut self, it: &Item, part: LinkPart) -> Value {
        let mut bare = Item::new(ItemId(0), LayerId(0), Shape::default(), Default::default());
        if it.is_text_frame() {
            bare.content = Content::Text(TextFrame { story: StoryId(0), options: TextFrameOptions::default() });
        }
        take(&mut bare, it, part);
        bare.placed_page = None;
        let mut v = serde_json::to_value(&bare).unwrap_or_default();
        self.scrub(&mut v, 0);
        match it.text_frame() {
            Some(tf) if part == LinkPart::FrameContent => {
                let story = self.d.story(tf.story).map(|st| self.story(st));
                json!([v, story])
            }
            _ => v,
        }
    }

    /// What `st` holds, without what belongs to its place in the document.
    fn story(&mut self, st: &Story) -> Value {
        self.open.push(st.id);
        let mut v = serde_json::to_value(st).unwrap_or_default();
        if let Some(fields) = v.as_object_mut() {
            fields.remove("link");
        }
        self.scrub(&mut v, 0);
        self.open.pop();
        v
    }

    /// Takes out of `v` the ids, counters and display settings that change without the content changing, and puts the
    /// content of the assets and stories it names in the place of their ids.
    fn scrub(&mut self, v: &mut Value, depth: usize) {
        match v {
            Value::Object(fields) => {
                for key in ["id", "layer", "rev", "frames", "locked", "overrides", "contentLink", "fileLink", "placedPage", "display"] {
                    fields.remove(key);
                }
                self.resolve(fields);
                if depth < MAX_DEPTH * 4 {
                    fields.values_mut().for_each(|v| self.scrub(v, depth + 1));
                }
            }
            Value::Array(list) if depth < MAX_DEPTH * 4 => list.iter_mut().for_each(|v| self.scrub(v, depth + 1)),
            _ => {}
        }
    }

    fn resolve(&mut self, fields: &mut Map<String, Value>) {
        for key in ["asset", "poster"] {
            if let Some(slot) = fields.get_mut(key)
                && let Some(id) = slot.as_u64()
            {
                *slot = self.d.assets.get(&AssetId(id)).map_or(Value::Null, |a| self.asset(a));
            }
        }
        if let Some(slot) = fields.get_mut("story")
            && let Some(id) = slot.as_u64()
        {
            let id = StoryId(id);
            let content = self.d.story(id).filter(|_| !self.open.contains(&id) && self.open.len() < MAX_DEPTH);
            *slot = content.map_or(Value::Null, |st| self.story(st));
        }
    }

    /// The bytes of `a` and how they are read, not where its file is.
    fn asset(&mut self, a: &Asset) -> Value {
        let bytes = match &a.link_hash {
            Some(hash) => hash.clone(),
            None => self.assets.entry(a.data.key()).or_insert_with(|| hash_of(a)).clone(),
        };
        json!([bytes, a.page, a.pdf_crop, a.import])
    }
}

/// The content hash of the bytes of `a`; for a file that can't be read, what is known of it.
fn hash_of(a: &Asset) -> String {
    match a.data.load() {
        Ok(bytes) => crate::asset_io::content_hash(&bytes),
        Err(_) => format!("{}:{}", a.name, a.data.len()),
    }
}
