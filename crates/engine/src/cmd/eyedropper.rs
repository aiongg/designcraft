//! The Eyedropper: it picks up the attributes of an object, a text or a placed graphic, stays loaded with them, and
//! applies them to other objects and texts, in any open document. What it holds is a snapshot in the [`Session`], outside
//! every document: no undo step, nothing saved, and it outlives the document it came from.

mod look;
mod options;
#[cfg(test)]
mod tests;
mod type_look;

use std::sync::Arc;

use designcraft_color::Swatch;
use designcraft_doc::{CellAddr, CharAttrs, CharFormat, Document, ItemId, Selection, SpreadRef, StoryId, SwatchAdoption, SwatchClash, TextSel};
use designcraft_geom::Point;
use designcraft_tools::EyedropperLoad;
use serde_json::{Value, json};

pub(crate) use look::Look;
pub use options::{ATTRIBUTES, Attribute, AttributeSet, EyedropperOptions};
use options::{Attr, Attrs};
use type_look::TypeLook;

use super::paint::Painted;
use super::text::Target;
use super::{CommandSpec, always, bad, bool_or, cmd, has_doc, id_param, point_param, spread_param, str_param};
use crate::{EngineError, Result, Session};

const NONE_CHOSEN: &str = "No attributes are chosen in Eyedropper Options";
const LOCKED: &str = "That object is locked";
const TEXT_LOCKED: &str = "That text is locked";
const TYPE_ONLY: &str = "The loaded attributes are type attributes. Click or drag over text.";
const ONE_STORY: &str = "Select within one story";
const EMPTY: &str = "The Eyedropper is empty. Click an object or text to load it.";
const NO_EPS: &str = "EPS graphics can't be sampled. Place a PDF or SVG instead.";
const NOT_HELD: &str = "The Eyedropper doesn't hold the attributes to apply";
const UNCHANGED: &str = "Nothing changed: the attributes were already there";
const SOME_LOCKED: &str = "Locked objects were left as they are";
const NO_TARGET: &str = "Select objects or text to give the attributes to";
const NOT_ONE: &str = "Select one object, or text, to pick up its attributes";
const NO_FILL: &str = "That object has no fill color";
const NO_STROKE: &str = "That object has no stroke color";

/// The fill or the stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Fill,
    Stroke,
}

impl Slot {
    /// `target` of the call: the box in front in the toolbox.
    fn param(p: &Value, id: &str) -> Result<Slot> {
        match p.get("target").filter(|t| !t.is_null()).map(|t| t.as_str()) {
            None | Some(Some("fill")) => Ok(Slot::Fill),
            Some(Some("stroke")) => Ok(Slot::Stroke),
            Some(_) => Err(bad(id, "`target` must be fill or stroke")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Slot::Fill => "fill",
            Slot::Stroke => "stroke",
        }
    }

    /// The options of its colour and tint.
    fn attrs(self) -> (Attr, Attr) {
        match self {
            Slot::Fill => (Attr::FillColor, Attr::FillTint),
            Slot::Stroke => (Attr::StrokeColor, Attr::StrokeTint),
        }
    }

    fn color_only(self) -> Attrs {
        let (color, tint) = self.attrs();
        Attrs::of(&[color, tint])
    }
}

/// What the attributes came from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Object(ItemId),
    /// The frame of the graphic whose colour was sampled.
    Graphic(ItemId),
    Text {
        story: StoryId,
        cell: Option<CellAddr>,
        para: usize,
        format: Box<CharFormat>,
    },
}

#[derive(Clone, Debug)]
enum Load {
    Object(Box<Look>),
    Text(Box<TypeLook>),
}

#[derive(Debug)]
struct Loaded {
    load: Load,
    source: Source,
    /// The source document ([`crate::DocState::uid`]).
    doc: u64,
    /// Loaded with Shift: only this colour.
    color_only: Option<Slot>,
    /// A document with only the source's styles and swatches, for what the attributes name.
    library: Document,
}

impl Loaded {
    /// The source document's own swatches are used as they are now; another's come in under the clash rule.
    fn clash(&self, s: &Session) -> SwatchClash {
        if s.active().is_some_and(|d| d.uid == self.doc) { SwatchClash::Keep } else { SwatchClash::Number }
    }

    /// The adoption that brings the swatches of one command into the active document `d`, shared by all its targets. In the
    /// source document a swatch gone by name was renamed when `d` has one the source hadn't with the same definition.
    fn adoption(&self, s: &Session, d: &Document) -> SwatchAdoption {
        let mut op = SwatchAdoption::new(self.clash(s));
        if op.clash != SwatchClash::Keep {
            return op;
        }
        let mut gone: Vec<Swatch> = self.library.swatches.iter().filter(|w| d.swatch(&w.name).is_none()).cloned().collect();
        let new: Vec<&Swatch> = d.swatches.iter().filter(|w| self.library.swatch(&w.name).is_none()).collect();
        // A tint or gradient is found once what it is made from is.
        loop {
            let found: Vec<(String, String)> =
                gone.iter().filter_map(|w| new.iter().find(|n| n.same_definition(w)).map(|n| (w.name.clone(), n.name.clone()))).collect();
            if found.is_empty() {
                return op;
            }
            gone.retain(|w| !found.iter().any(|(was, _)| *was == w.name));
            for w in &mut gone {
                w.map_references(&mut |name| {
                    if let Some((_, now)) = found.iter().find(|(was, _)| was == name) {
                        name.clone_from(now);
                    }
                });
            }
            op.renamed.extend(found);
        }
    }

    fn on(&self) -> Attrs {
        match &self.load {
            Load::Object(l) => l.on,
            Load::Text(t) => t.on,
        }
    }
}

/// Something the Eyedropper did, for the status line and the live region. `text` is English, to translate; `value` stands
/// for its `{}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EyedropperNotice {
    pub text: &'static str,
    pub value: Option<String>,
}

impl From<&'static str> for EyedropperNotice {
    fn from(text: &'static str) -> Self {
        EyedropperNotice { text, value: None }
    }
}

/// The Eyedropper's state, in the [`Session`].
#[derive(Debug, Default)]
pub(crate) struct Eyedropper {
    loaded: Option<Arc<Loaded>>,
    notices: Vec<EyedropperNotice>,
}

impl Session {
    /// What the Eyedropper holds.
    pub fn eyedropper_load(&self) -> Option<EyedropperLoad> {
        self.eyedropper.loaded.as_ref().map(|l| match l.load {
            Load::Object(_) => EyedropperLoad::Object,
            Load::Text(_) => EyedropperLoad::Text,
        })
    }

    /// The names of the attribute lists it holds something of (`fill`, `stroke`, `character`…), in the dialog's order.
    pub fn eyedropper_sets(&self) -> Vec<&'static str> {
        let on = self.eyedropper.loaded.as_ref().map(|l| l.on()).unwrap_or_default();
        AttributeSet::ALL.into_iter().filter(|set| on.list().any(|a| a.set == *set)).map(AttributeSet::name).collect()
    }

    /// What the last Eyedropper command did, unless it was taken already.
    pub fn take_eyedropper_notices(&mut self) -> Vec<EyedropperNotice> {
        std::mem::take(&mut self.eyedropper.notices)
    }

    pub(crate) fn empty_eyedropper(&mut self) {
        if self.eyedropper.loaded.take().is_some() {
            self.eyedropper.notices = vec!["Eyedropper empty".into()];
        }
    }
}

fn is_loaded(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.eyedropper.loaded.is_some() { Ok(()) } else { Err(EMPTY.into()) }
}

/// Whether `eyedropper.pickUp` without `from` has a selection to load from, or why not.
pub fn can_pick_up_selection(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    let one = s.active().is_some_and(|st| match selected_objects(st) {
        Some(objects) => objects.len() == 1,
        None => st.selection.text.is_some(),
    });
    if one { Ok(()) } else { Err(NOT_ONE.into()) }
}

/// Whether `eyedropper.apply` without `to` has attributes to give and a selection that can take them, or why not.
pub fn can_apply_to_selection(s: &Session) -> std::result::Result<(), String> {
    is_loaded(s)?;
    let Some(st) = s.active() else { return Ok(()) };
    let objects = selected_objects(st).is_some_and(|objects| !objects.is_empty());
    let text = st.selection.text.is_some() || st.selection.cells.is_some();
    match s.eyedropper_load() {
        Some(EyedropperLoad::Text) if !text => Err(TYPE_ONLY.into()),
        Some(EyedropperLoad::Object) if !text && !objects => Err(NO_TARGET.into()),
        _ => Ok(()),
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "tool.eyedropperSettings",
            "Eyedropper Options…",
            [],
            None,
            "{set?: {<attribute>: bool}, reset?: true} → {<attribute>: bool} — which attributes the Eyedropper copies: fill.color, stroke.weight, character.font, paragraph.tabs, object.dropShadow… (the result lists all of them); `reset` puts back the defaults first",
            always,
            settings
        ),
        cmd!(
            "eyedropper.pickUp",
            "Load Eyedropper",
            [],
            None,
            "{from?: id | {frame, point} (the text there) | {at: [x,y] (spread coords), spread?, id?} (the colour of the placed graphic there, with the attributes of its frame; where none shows, the attributes of object `id`), doc?: index of the open document `from` is in, target?: fill|stroke (which colour `shift` and a sampled colour mean, default fill), shift?: bool (only that colour, or of text only the paragraph attributes), apply?: bool (to the selection; with nothing selected, to new objects; default: when the Eyedropper is empty)} → {loaded: {object, text, colour}, applied: how many objects or texts changed} — loads the Eyedropper with the attributes chosen in tool.eyedropperSettings; without `from`, those of the selected object or the start of the selected text, applied to nothing",
            has_doc,
            pick_up
        ),
        cmd!(
            "eyedropper.apply",
            "Eyedropper",
            [],
            None,
            "{to?: id | [ids] | {frame, point} (the paragraph there) | {frame, point, end, endFrame?} (the text between two points) | {at, spread?, id} (as id), target?: fill|stroke (the colour `shift` means, default fill), shift?: bool (only that colour, or of type attributes only the paragraph's), onSource?: pickUp (on the very object or text the attributes came from: load it again and apply it to the selection)} → {applied: how many objects or texts changed} — gives the loaded attributes to `to`, which becomes the selection, or without `to` to the selection",
            is_loaded,
            apply
        ),
        cmd!(noundo "eyedropper.clear", "Empty the Eyedropper", [], None, "{} — empties the Eyedropper", always, |s, _| {
            s.empty_eyedropper();
            Ok(state(s))
        }),
        cmd!(
            query "eyedropper.state",
            "Eyedropper State",
            [],
            None,
            "{} → {loaded: bool, source: {doc: index of the open document (null once closed), kind: object|text|graphic}, object: [attribute], text: [attribute], colour: fill|stroke|null (loaded with only that colour)}",
            always,
            |s, _| Ok(state(s))
        ),
        cmd!(
            noundo "eyedropper.selectText",
            "Select Text",
            [],
            None,
            "{frame, point, end, endFrame?} — selects the text between two points, as a drag with the loaded Eyedropper does; with the points in different stories the selection stays",
            has_doc,
            |s, p| {
                if let Some(t) = dragged(s, p, "eyedropper.selectText")? {
                    let st = s.doc_mut()?;
                    st.selection = Selection::text(t);
                    st.bump_revision();
                }
                super::ok()
            }
        ),
    ]
}

fn settings(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "tool.eyedropperSettings";
    let mut options = if bool_or(p, "reset", false) { EyedropperOptions::default() } else { s.prefs.eyedropper };
    match p.get("set") {
        None | Some(Value::Null) => {}
        Some(Value::Object(set)) => {
            for (k, v) in set {
                let on = v.as_bool().ok_or_else(|| bad(ID, format!("`{k}` must be true or false")))?;
                if !options.set(k, on) {
                    return Err(bad(ID, format!("unknown attribute `{k}`")));
                }
            }
        }
        Some(_) => return Err(bad(ID, "`set` must be an object of attributes")),
    }
    s.prefs.eyedropper = options;
    Ok(options.to_json())
}

fn state(s: &Session) -> Value {
    let Some(l) = &s.eyedropper.loaded else { return json!({"loaded": false, "source": null, "object": [], "text": [], "colour": null}) };
    let kind = match l.source {
        Source::Object(_) => "object",
        Source::Graphic(_) => "graphic",
        Source::Text { .. } => "text",
    };
    let keys: Vec<&str> = l.on().list().map(|a| a.key).collect();
    let (object, text) = if matches!(l.load, Load::Object(_)) { (keys, vec![]) } else { (vec![], keys) };
    json!({
        "loaded": true,
        "source": {"doc": s.documents().iter().position(|d| d.uid == l.doc), "kind": kind},
        "object": object,
        "text": text,
        "colour": l.color_only.map(Slot::name),
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// Picking up

/// What a click points at.
enum Place {
    Objects(Vec<ItemId>),
    Text {
        frame: ItemId,
        point: Point,
    },
    /// A point over a placed graphic, and the object clicked there.
    Graphic {
        spread: SpreadRef,
        at: Point,
        id: Option<ItemId>,
    },
}

impl Place {
    /// `from` or `to` of the call; None when it has none.
    fn param(p: &Value, key: &str, id: &str) -> Result<Option<Place>> {
        let wrong = || bad(id, format!("`{key}` must be an object id, {{frame, point}} or {{at}}"));
        let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        if let Some(n) = v.as_u64() {
            return Ok(Some(Place::Objects(vec![ItemId(n)])));
        }
        if let Some(a) = v.as_array() {
            let ids: Option<Vec<ItemId>> = a.iter().map(|v| v.as_u64().map(ItemId)).collect();
            return ids.filter(|ids| !ids.is_empty()).map(|ids| Some(Place::Objects(ids))).ok_or_else(wrong);
        }
        let point = |key: &str| point_param(v, key).filter(|p| p.x.is_finite() && p.y.is_finite());
        if let (Some(frame), Some(point)) = (id_param(v, "frame"), point("point")) {
            return Ok(Some(Place::Text { frame, point }));
        }
        let at = point("at").ok_or_else(wrong)?;
        Ok(Some(Place::Graphic { spread: spread_param(v, id)?, at, id: id_param(v, "id") }))
    }
}

/// How a call reads the front box and Shift.
#[derive(Clone, Copy)]
struct Mode {
    slot: Slot,
    shift: bool,
}

impl Mode {
    fn param(p: &Value, id: &str) -> Result<Mode> {
        Ok(Mode { slot: Slot::param(p, id)?, shift: bool_or(p, "shift", false) })
    }

    /// The ticked object attributes.
    fn objects(self, s: &Session) -> Attrs {
        let on = Attrs::objects().and(s.prefs.eyedropper.on);
        if self.shift { on.and(self.slot.color_only()) } else { on }
    }

    /// The ticked type attributes.
    fn text(self, s: &Session) -> Attrs {
        let sets = if self.shift { Attrs::in_sets(&[AttributeSet::Paragraph]) } else { Attrs::text() };
        sets.and(s.prefs.eyedropper.on)
    }
}

fn chosen(on: Attrs) -> Result<Attrs> {
    if on.is_empty() { Err(EngineError::Other(NONE_CHOSEN.into())) } else { Ok(on) }
}

/// The attributes to apply: the `ticked` ones the Eyedropper holds.
fn held(holds: Attrs, ticked: Attrs) -> Result<Attrs> {
    let on = chosen(ticked)?.and(holds);
    if on.is_empty() { Err(EngineError::Other(NOT_HELD.into())) } else { Ok(on) }
}

fn pick_up(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "eyedropper.pickUp";
    let from = Place::param(p, "from", ID)?;
    let mode = Mode::param(p, ID)?;
    let other = match p.get("doc").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < s.documents().len());
            Some(i.ok_or_else(|| bad(ID, "no such document"))?).filter(|i| Some(*i) != s.active_index())
        }
    };
    // The selection is the source then, not the target.
    let apply = from.is_some() && p.get("apply").and_then(Value::as_bool).unwrap_or(s.eyedropper.loaded.is_none());
    load_and_apply(s, from.as_ref(), other, mode, apply)
}

/// Load the Eyedropper from `from` (the selection without it) in document `other` (the active one without it), then apply it to the selection.
fn load_and_apply(s: &mut Session, from: Option<&Place>, other: Option<usize>, mode: Mode, apply: bool) -> Result<Value> {
    s.step_label = Some("Eyedropper");
    // The objects about to be coloured don't tint the colour sampled for them.
    let hidden = if apply && other.is_none() { selected_objects(s.doc()?).into_iter().flatten().map(Painted::id).collect() } else { vec![] };
    let mut notices = Vec::new();
    let loaded = match other {
        Some(i) => s.in_document(i, |s| load(s, from, mode, vec![], &mut notices)),
        None => load(s, from, mode, hidden, &mut notices),
    }?;
    let loaded = Arc::new(loaded);
    s.eyedropper.loaded = Some(loaded.clone());
    notices.insert(0, "Eyedropper loaded".into());
    let applied = if apply {
        match apply_to_selection(s, &loaded, mode.slot) {
            Ok((n, said)) => {
                notices.extend(said);
                n
            }
            // The Eyedropper is loaded all the same.
            Err(EngineError::Other(why)) => {
                notices.push(EyedropperNotice { text: "{}", value: Some(why) });
                0
            }
            Err(e) => return Err(e),
        }
    } else {
        0
    };
    s.eyedropper.notices = notices;
    Ok(json!({
        "loaded": {
            "object": matches!(loaded.load, Load::Object(_)),
            "text": matches!(loaded.load, Load::Text(_)),
            "colour": loaded.color_only.map(Slot::name),
        },
        "applied": applied,
    }))
}

/// The attributes at `from` in the active document, or of its selection.
fn load(s: &Session, from: Option<&Place>, mode: Mode, hidden: Vec<ItemId>, notices: &mut Vec<EyedropperNotice>) -> Result<Loaded> {
    let st = s.doc()?;
    let d = &st.doc;
    let (load, source) = match from {
        None => match (selected_objects(st).as_deref(), st.selection.text) {
            (Some([one]), _) => (object_load(s, d, one.id(), mode, None, notices)?, Source::Object(one.id())),
            (None, Some(t)) => {
                // The first selected character, or the one a caret is at.
                let text = &d.text_story(t.story, t.cell).ok_or(designcraft_doc::DocError::NoStory(t.story))?.text;
                let at = if t.is_caret() { super::text::char_shown_at(text, t.focus) } else { t.range().start };
                type_load(s, d, (t.story, at, t.cell), mode)?
            }
            _ => return Err(EngineError::Other(NOT_ONE.into())),
        },
        Some(Place::Objects(ids)) => {
            let id = *ids.first().ok_or_else(|| EngineError::Other(EMPTY.into()))?;
            (object_load(s, d, id, mode, None, notices)?, Source::Object(id))
        }
        Some(Place::Graphic { spread, at, id }) => match super::style::sampled_color(d, &s.cache, *spread, *at, hidden) {
            Some((graphic, color)) => (object_load(s, d, graphic, mode, Some(color), notices)?, Source::Graphic(graphic)),
            None => {
                let id = id.ok_or_else(|| bad("eyedropper.pickUp", "no placed graphic shows at the point"))?;
                let load = object_load(s, d, id, mode, None, notices)?;
                let eps = Painted::Item(id).item(d).and_then(|it| it.graphic()).and_then(|g| d.assets.get(&g.asset)).is_some_and(|a| a.is_eps());
                if eps {
                    notices.push(NO_EPS.into());
                }
                (load, Source::Graphic(id))
            }
        },
        Some(Place::Text { frame, point }) => type_load(s, d, super::text::char_under(s, *frame, *point, "eyedropper.pickUp")?, mode)?,
    };
    let color_only = (mode.shift && matches!(load, Load::Object(_))).then_some(mode.slot);
    let mut library = Document::new(&designcraft_doc::build::NewDocument::default());
    library.styles = d.styles.clone();
    library.swatches = d.swatches.clone();
    Ok(Loaded { load, source, doc: st.uid, color_only, library })
}

/// The type attributes of the character at a byte of a story or cell story.
fn type_load(s: &Session, d: &Document, (story, at, cell): (StoryId, usize, Option<CellAddr>), mode: Mode) -> Result<(Load, Source)> {
    let on = chosen(mode.text(s))?;
    let text = d.text_story(story, cell).ok_or(designcraft_doc::DocError::NoStory(story))?;
    let look = TypeLook::of(d, text, at, on).ok_or(designcraft_doc::DocError::NoStory(story))?;
    Ok((Load::Text(Box::new(look)), Source::Text { story, cell, para: text.para_at(at), format: Box::new(text.char_format_of(at).clone()) }))
}

/// The attributes of object `id`, its front colour replaced by `sampled`.
fn object_load(
    s: &Session,
    d: &Document,
    id: ItemId,
    mode: Mode,
    sampled: Option<super::style::ScreenColor>,
    notices: &mut Vec<EyedropperNotice>,
) -> Result<Load> {
    let src = Painted::Item(id).item(d).ok_or(designcraft_doc::DocError::NoItem(id))?;
    let mut on = chosen(mode.objects(s))?;
    let sampled = sampled.filter(|_| on.has(mode.slot.attrs().0)).map(|c| (mode.slot, c));
    // A shape can still name a deleted swatch.
    for (color, swatch, slot, says) in [
        (Attr::FillColor, &src.fill.swatch, Some(Slot::Fill), "The fill swatch `{}` is not in the document"),
        (Attr::StrokeColor, &src.stroke.swatch, Some(Slot::Stroke), "The stroke swatch `{}` is not in the document"),
        (Attr::GapColor, &src.stroke.gap_swatch, None, "The gap swatch `{}` is not in the document"),
    ] {
        let replaced = slot.is_some() && sampled.map(|(at, _)| at) == slot;
        if on.has(color) && !replaced && swatch != designcraft_color::swatch::NONE && d.swatch(swatch).is_none() {
            on = on.with(color, false);
            if mode.shift {
                return Err(EngineError::Other(says.replace("{}", swatch)));
            }
            notices.push(EyedropperNotice { text: says, value: Some(swatch.clone()) });
        }
    }
    let look = Look::of(src, on);
    Ok(Load::Object(Box::new(match sampled {
        Some((slot, color)) => look.with_sampled(slot, color),
        None => look,
    })))
}

// ---------------------------------------------------------------------------------------------------------------------
// Applying

/// How many objects or texts an apply changed, and what to say about it.
type Applied = (usize, Vec<EyedropperNotice>);

fn applied_to_objects(changed: usize, locked: bool) -> Applied {
    let mut said = vec![match changed {
        0 => UNCHANGED.into(),
        1 => "Applied to 1 object".into(),
        _ => EyedropperNotice { text: "Applied to {} objects", value: Some(changed.to_string()) },
    }];
    if locked {
        said.push(SOME_LOCKED.into());
    }
    (changed, said)
}

fn applied_to_text(changed: usize) -> Applied {
    (changed, vec![if changed == 0 { UNCHANGED } else { "Applied to the text" }.into()])
}

/// Make `doc` the document, when it `changed`, and `selection` the selection. Nothing changed leaves no undo step.
fn finish(s: &mut Session, doc: Document, changed: bool, selection: Option<Selection>) -> Result<()> {
    if changed {
        return s.edit(|d, sel| {
            *d = doc;
            if let Some(new) = selection {
                *sel = new;
            }
            Ok(())
        });
    }
    if let Some(new) = selection {
        let st = s.doc_mut()?;
        st.selection = new;
        st.bump_revision();
    }
    Ok(())
}

/// The selected objects: those on spreads, else the one anchored in text (none when it is gone). None with no object
/// selected.
fn selected_objects(st: &crate::DocState) -> Option<Vec<Painted>> {
    let sel = &st.selection;
    if !sel.items.is_empty() {
        return Some(sel.items.iter().copied().map(Painted::Item).collect());
    }
    let anchored = sel.anchored?;
    Some(anchored.object(&st.doc).map(|o| Painted::Anchored { sel: anchored, id: o.item.id }).into_iter().collect())
}

/// Refuses `targets` when a frame their text runs through is locked, itself, by what holds it or by its layer.
pub(super) fn check_text_unlocked(s: &Session, targets: &[Target]) -> Result<()> {
    let d = &s.doc()?.doc;
    let locked = |t: &Target| d.story(t.story).is_some_and(|st| st.frames.iter().any(|f| super::anchored::paint_locked(d, &s.cache, *f)));
    if targets.iter().any(locked) { Err(EngineError::Other(TEXT_LOCKED.into())) } else { Ok(()) }
}

/// Give `targets` the look, leaving out the locked ones and the one it came from. With `select`, those on spreads become
/// the selection.
fn apply_to_objects(s: &mut Session, l: &Loaded, look: &Look, targets: &[Painted], select: bool) -> Result<Applied> {
    let st = s.doc()?;
    let from_here = st.uid == l.doc;
    let source = |id: ItemId| from_here && matches!(l.source, Source::Object(src) | Source::Graphic(src) if src == id);
    if let Some(gone) = targets.iter().find(|t| t.item(&st.doc).is_none()) {
        return Err(designcraft_doc::DocError::NoItem(gone.id()).into());
    }
    let others: Vec<Painted> = targets.iter().copied().filter(|t| !source(t.id())).collect();
    if others.is_empty() {
        return Ok((0, Vec::new()));
    }
    let open: Vec<Painted> = others.iter().copied().filter(|t| !super::anchored::paint_locked(&st.doc, &s.cache, t.id())).collect();
    if open.is_empty() {
        return Err(EngineError::Other(LOCKED.into()));
    }
    let mut d = (*st.doc).clone();
    let on_spreads: Vec<ItemId> = open.iter().filter(|t| !t.is_anchored(&d)).map(|t| t.id()).collect();
    let mut swatches = l.adoption(s, &d);
    let changed = look.apply(&mut d, &l.library, &mut swatches, &open);
    finish(s, d, changed > 0, (select && !on_spreads.is_empty()).then(|| Selection::items(on_spreads)))?;
    Ok(applied_to_objects(changed, open.len() < others.len()))
}

/// Give the selected text (characters or cells) the look's fill or stroke colour.
fn apply_color_to_text(s: &mut Session, l: &Loaded, look: &Look, slot: Slot) -> Result<Applied> {
    if !look.shows(slot) {
        return Err(EngineError::Other(match slot {
            Slot::Fill => NO_FILL.into(),
            Slot::Stroke => NO_STROKE.into(),
        }));
    }
    let targets = super::text::format_targets_pub(s);
    check_text_unlocked(s, &targets)?;
    let mut d = (*s.doc()?.doc).clone();
    let mut swatches = l.adoption(s, &d);
    let swatches_before = d.swatches.len();
    let (swatch, tint) = look.text_color(&mut d, &l.library, &mut swatches, slot).ok_or_else(|| EngineError::Other(NOT_HELD.into()))?;
    if matches!(targets.as_slice(), [t] if t.range.is_empty()) {
        // A caret: the colour is for the next typing, once its swatch exists.
        let added = d.swatches.len() != swatches_before;
        finish(s, d, added, None)?;
        let (color_key, tint_key) = if slot == Slot::Fill { ("fill", "fillTint") } else { ("stroke", "strokeTint") };
        let mut attrs = serde_json::Map::from_iter([(color_key.to_string(), json!(swatch))]);
        if let Some(tint) = tint {
            attrs.insert(tint_key.into(), json!(tint));
        }
        super::text::format_chars(s, &Value::Object(attrs))?;
        return Ok(applied_to_text(1));
    }
    let attrs = match slot {
        Slot::Fill => CharAttrs { fill: Some(swatch), fill_tint: tint, ..Default::default() },
        Slot::Stroke => CharAttrs { stroke: Some(swatch), stroke_tint: tint, ..Default::default() },
    };
    let changed = targets.iter().filter(|t| text_lacks(&d, t, &attrs)).count();
    super::text::apply_char_attrs(&mut d, &targets, &attrs, &[]);
    finish(s, d, changed > 0, None)?;
    Ok(applied_to_text(changed))
}

/// Whether giving `attrs` to the text `t` changes it.
pub(super) fn text_lacks(d: &Document, t: &Target, attrs: &CharAttrs) -> bool {
    let has = |f: &CharFormat| {
        let mut with = f.over.clone();
        with.merge(attrs);
        with == f.over
    };
    d.text_story(t.story, t.cell)
        .is_some_and(|st| st.runs().any(|(r, f)| (r.start < t.range.end && r.end > t.range.start || st.is_empty()) && !has(f)))
}

/// Give `targets` the type attributes in `on`.
fn apply_to_text(s: &mut Session, l: &Loaded, look: &TypeLook, on: Attrs, targets: &[Target], selection: Option<Selection>) -> Result<Applied> {
    check_text_unlocked(s, targets)?;
    let mut d = (*s.doc()?.doc).clone();
    let mut swatches = l.adoption(s, &d);
    let changed = targets.iter().filter(|t| look.apply(&mut d, &l.library, &mut swatches, t, on)).count();
    if changed > 0 {
        s.typing_format = None;
    }
    finish(s, d, changed > 0, selection)?;
    Ok(applied_to_text(changed))
}

/// Apply what was just loaded to the selection. `slot` is the box in front.
fn apply_to_selection(s: &mut Session, l: &Loaded, slot: Slot) -> Result<Applied> {
    let sel = s.doc()?.selection.clone();
    let slot = l.color_only.unwrap_or(slot);
    if let Some(objects) = selected_objects(s.doc()?) {
        return match &l.load {
            Load::Object(look) => apply_to_objects(s, l, look, &objects, false),
            Load::Text(_) => Err(EngineError::Other(TYPE_ONLY.into())),
        };
    }
    match &l.load {
        Load::Object(look) if sel.text.is_some() || sel.cells.is_some() => apply_color_to_text(s, l, look, slot),
        Load::Object(look) => {
            let mut d = (*s.doc()?.doc).clone();
            let mut swatches = l.adoption(s, &d);
            let changed = look.apply_to_new_objects(&mut d, &l.library, &mut swatches);
            finish(s, d, changed, None)?;
            Ok((0, changed.then(|| "New objects take its fill and stroke".into()).into_iter().collect()))
        }
        Load::Text(look) if sel.text.is_some() || sel.cells.is_some() => {
            let targets = super::text::format_targets_pub(s);
            // A caret has no text to format.
            if sel.cells.is_none() && targets.iter().all(|t| t.range.is_empty()) {
                return Ok((0, Vec::new()));
            }
            apply_to_text(s, l, look, look.on, &targets, None)
        }
        Load::Text(_) => Ok((0, Vec::new())),
    }
}

/// The text between `point` in `frame` and `end` in `endFrame` (the same frame without it), of the call's `p`. None when
/// they are in different stories.
fn dragged(s: &Session, p: &Value, id: &str) -> Result<Option<TextSel>> {
    let frame = id_param(p, "frame").ok_or_else(|| bad(id, "missing frame"))?;
    let point = point_param(p, "point").ok_or_else(|| bad(id, "missing point"))?;
    let end = point_param(p, "end").ok_or_else(|| bad(id, "missing end"))?;
    let end_frame = id_param(p, "endFrame").unwrap_or(frame);
    super::text::text_between(s, (frame, point), (end_frame, end), id)
}

/// Whether `to` is the very object or text the attributes came from.
fn is_source(s: &Session, l: &Loaded, to: &Place) -> bool {
    let Some(st) = s.active().filter(|st| st.uid == l.doc) else { return false };
    let object = |id: ItemId| matches!(l.source, Source::Object(src) | Source::Graphic(src) if src == id);
    match (to, &l.source) {
        (Place::Objects(ids), _) => matches!(ids.as_slice(), [id] if object(*id)),
        // Through an unfilled frame in front of the graphic too.
        (Place::Graphic { spread, at, id }, Source::Graphic(src)) => {
            id.is_some_and(object)
                || super::style::sampled_color(&st.doc, &s.cache, *spread, *at, st.selection.items.clone())
                    .is_some_and(|(graphic, _)| graphic == *src)
        }
        (Place::Graphic { id, .. }, _) => id.is_some_and(object),
        (Place::Text { frame, point }, Source::Text { story, cell, para, format }) => super::text::char_under(s, *frame, *point, "eyedropper.apply")
            .is_ok_and(|(at_story, at, at_cell)| {
                (at_story, at_cell) == (*story, *cell)
                    && st.doc.text_story(at_story, at_cell).is_some_and(|t| t.para_at(at) == *para && t.char_format_of(at) == &**format)
            }),
        (Place::Text { frame, .. }, _) => object(*frame),
    }
}

fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "eyedropper.apply";
    let l = s.eyedropper.loaded.clone().ok_or_else(|| EngineError::Other(EMPTY.into()))?;
    let mode = Mode::param(p, ID)?;
    let to = Place::param(p, "to", ID)?;
    let drag = p.get("to").filter(|to| to.get("end").is_some_and(|e| !e.is_null()));
    let again = match str_param(p, "onSource") {
        None => false,
        Some("pickUp") => true,
        Some(_) => return Err(bad(ID, "`onSource` must be pickUp")),
    };
    if again
        && drag.is_none()
        && let Some(to) = &to
        && is_source(s, &l, to)
    {
        // With nothing else selected there is nothing to apply it to: new objects keep what they have.
        let sel = &s.doc()?.selection;
        let others = sel.text.is_some()
            || sel.cells.is_some()
            || sel.anchored.is_some()
            || sel.items.iter().any(|id| !matches!(l.source, Source::Object(src) | Source::Graphic(src) if src == *id));
        return load_and_apply(s, Some(to), None, mode, others);
    }
    // Loaded with only one colour: that one, whichever box is in front.
    let mode = Mode { slot: l.color_only.unwrap_or(mode.slot), ..mode };
    let (n, notices) = match &l.load {
        Load::Object(look) => {
            let look = look.only(held(look.on, mode.objects(s))?);
            apply_look(s, &l, &look, mode.slot, to)?
        }
        Load::Text(look) => {
            let on = held(look.on, mode.text(s))?;
            apply_type(s, &l, look, on, to, drag)?
        }
    };
    s.eyedropper.notices = notices;
    Ok(json!({"applied": n}))
}

/// `eyedropper.apply` with an object's attributes.
fn apply_look(s: &mut Session, l: &Loaded, look: &Look, slot: Slot, to: Option<Place>) -> Result<Applied> {
    const ID: &str = "eyedropper.apply";
    let ids = match to {
        None => {
            if let Some(objects) = selected_objects(s.doc()?) {
                return apply_to_objects(s, l, look, &objects, false);
            }
            let sel = &s.doc()?.selection;
            if sel.text.is_some() || sel.cells.is_some() {
                return apply_color_to_text(s, l, look, slot);
            }
            return Err(EngineError::Other(NO_TARGET.into()));
        }
        Some(Place::Objects(ids)) => ids,
        Some(Place::Graphic { id, .. }) => vec![id.ok_or_else(|| bad(ID, "missing `to.id`"))?],
        // On the selected text its colour, elsewhere the frame.
        Some(Place::Text { frame, point }) => {
            let selected = s.doc()?.selection.text.filter(|t| !t.is_caret());
            let over = selected.is_some_and(|t| {
                super::text::char_under(s, frame, point, ID)
                    .is_ok_and(|(story, at, cell)| (story, cell) == (t.story, t.cell) && t.range().contains(&at))
            });
            if over {
                return apply_color_to_text(s, l, look, slot);
            }
            vec![frame]
        }
    };
    let targets: Vec<Painted> = ids.into_iter().map(Painted::Item).collect();
    apply_to_objects(s, l, look, &targets, true)
}

/// `eyedropper.apply` with type attributes; `drag` is its `to` when that is the text between two points.
fn apply_type(s: &mut Session, l: &Loaded, look: &TypeLook, on: Attrs, to: Option<Place>, drag: Option<&Value>) -> Result<Applied> {
    const ID: &str = "eyedropper.apply";
    let (frame, point) = match to {
        Some(Place::Text { frame, point }) => (frame, point),
        None if s.doc()?.selection.text.is_some() || s.doc()?.selection.cells.is_some() => {
            let targets = super::text::format_targets_pub(s);
            return apply_to_text(s, l, look, on, &targets, None);
        }
        _ => return Err(EngineError::Other(TYPE_ONLY.into())),
    };
    let mut t = match drag {
        Some(to) => dragged(s, to, ID)?.ok_or_else(|| EngineError::Other(ONE_STORY.into()))?,
        None => {
            let (story, at, cell) = super::text::char_under(s, frame, point, ID)?;
            TextSel { story, anchor: at, focus: at, frame: Some(frame), cell }
        }
    };
    let d = &s.doc()?.doc;
    if t.is_caret()
        && let Some(text) = d.text_story(t.story, t.cell)
        && let Some((_, r)) = text.paras_touching(t.anchor..t.anchor).into_iter().next()
    {
        // A click takes the paragraph, with its return.
        (t.anchor, t.focus) = (r.start, (r.end + 1).min(text.len()));
    }
    let target = Target { story: t.story, cell: t.cell, range: t.range() };
    apply_to_text(s, l, look, on, &[target], Some(Selection::text(t)))
}
