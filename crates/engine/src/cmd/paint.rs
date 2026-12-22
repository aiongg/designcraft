//! Fill and stroke paint on an object by name: an object on a spread, one anchored in text, or the
//! image inside a frame.

use designcraft_color::swatch::{NONE, resolve_gradient};
use designcraft_doc::{AnchoredSel, CellAddr, Document, Fill, Graphic, Item, ItemId, StoryId};
use serde_json::{Value, json};

use super::style::SwatchHere;
use super::{CommandSpec, bad, cmd, has_doc, str_param, targets, typed_param};
use crate::{EngineError, Result, Session};

const LOCKED: &str = "That object is locked";
pub(super) const SWATCH_GONE: &str = "That swatch is no longer in the document.";
pub(super) const NO_IMAGE_STROKE: &str = "A placed image takes no stroke. Select the frame to stroke it.";
const NO_IMAGE_GRADIENT: &str = "A gradient can't colour an image. Use the frame's fill.";
const NO_IMAGE_COLOUR: &str = "Only greyscale and bitmap images take a colour. Select the frame to colour the area behind it.";
const NO_IMAGE_FILE: &str = "The image's file can't be read, so it can't take a colour.";

/// A refusal in words for the user, without the name of the command.
fn refusal(msg: &str) -> EngineError {
    EngineError::Other(msg.into())
}

/// How `object.applyPaint` (`to`) and `document.hit` name an object: its id, or for an object
/// anchored in text `{story, index, id}` with `table, row, col` in a table cell or `note` in a footnote.
pub fn target_ref(id: ItemId, anchored: Option<AnchoredSel>) -> Value {
    let Some(a) = anchored else { return json!(id.0) };
    let mut v = json!({"story": a.story.0, "index": a.index, "id": id.0});
    match a.cell {
        Some(c) if c.footnote_id().is_some() => v["note"] = json!(c.footnote_id()),
        Some(c) => (v["table"], v["row"], v["col"]) = (json!(c.table), json!(c.row), json!(c.col)),
        None => {}
    }
    v
}

/// The parameter `key` of a colour command; one given as null is left out.
pub(crate) fn given<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

/// Whether the call names its objects, so the selection doesn't matter.
pub(crate) fn names_objects(p: &Value) -> bool {
    ["ids", "id", "anchored"].iter().any(|key| given(p, key).is_some())
}

/// An object a colour command changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Painted {
    /// An object on a spread or, when no spread has the id, one anchored in text.
    Item(ItemId),
    /// `id` in the anchored object `sel`: that object or a member of its group.
    Anchored { sel: AnchoredSel, id: ItemId },
}

impl Painted {
    pub(crate) fn id(self) -> ItemId {
        match self {
            Painted::Item(id) | Painted::Anchored { id, .. } => id,
        }
    }

    pub(crate) fn item(self, d: &Document) -> Option<&Item> {
        match self {
            Painted::Item(id) => d.item(id).or_else(|| d.anchored_item(id)),
            Painted::Anchored { sel, id } => sel.object(d)?.item.descendant(id),
        }
    }

    pub(crate) fn item_mut(self, d: &mut Document) -> Option<&mut Item> {
        match self {
            Painted::Item(id) => match d.find(id) {
                Some(loc) => d.item_mut_at(&loc),
                None => d.anchored_item_mut(id),
            },
            Painted::Anchored { sel, id } => sel.object_mut(d)?.item.descendant_mut(id),
        }
    }

    pub(crate) fn is_anchored(self, d: &Document) -> bool {
        match self {
            Painted::Item(id) => d.find(id).is_none() && d.anchored_item(id).is_some(),
            Painted::Anchored { .. } => true,
        }
    }
}

/// The object [`target_ref`] names, as `cmd`'s parameter `key`.
fn painted_param(d: &Document, v: &Value, cmd: &str, key: &str) -> Result<Painted> {
    if let Some(id) = v.as_u64() {
        let p = Painted::Item(ItemId(id));
        return if p.item(d).is_some() { Ok(p) } else { Err(bad(cmd, format!("{key}: no object with id {id}"))) };
    }
    let whole = |k: &str| match v.get(k).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(x) => x.as_u64().map(Some).ok_or_else(|| bad(cmd, format!("{key}.{k} must be a nonnegative integer"))),
    };
    let shape = || bad(cmd, format!("{key} must be an object id or {{story, index}}"));
    let index = usize::try_from(whole("index")?.ok_or_else(shape)?).map_err(|_| shape())?;
    let sel = match whole("note")? {
        Some(note) => AnchoredSel { story: StoryId(whole("story")?.ok_or_else(shape)?), index, cell: Some(CellAddr::footnote(note)) },
        None => {
            let (story, cell) = super::anchored::story_cell_param(d, v, cmd)?.ok_or_else(shape)?;
            AnchoredSel { story, index, cell }
        }
    };
    let object = sel.object(d).ok_or_else(|| bad(cmd, format!("{key}: no such anchored object")))?;
    let id = whole("id")?.map_or(object.item.id, ItemId);
    let p = Painted::Anchored { sel, id };
    if p.item(d).is_some() { Ok(p) } else { Err(bad(cmd, format!("{key}: no object with id {} in that anchored object", id.0))) }
}

/// What a colour command acts on: `anchored`, else `ids` or `id`, else the selected objects or the
/// selected anchored object.
pub(crate) struct PaintTargets {
    pub(crate) objects: Vec<Painted>,
    /// The images inside the frames named, not the frames (Direct Selection, or `content: true`).
    content: bool,
    /// The call says `content: true`, so an object that is no image frame is no target.
    images_only: bool,
}

/// The targets of colour command `cmd`. An object anchored in text is refused when it, or anything
/// that holds it, is locked, whichever way the call names it.
pub(crate) fn paint_targets(s: &Session, p: &Value, cmd: &str) -> Result<PaintTargets> {
    let st = s.doc()?;
    let content = match given(p, "content") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| bad(cmd, "content must be true or false"))?),
    };
    let by_id = match (given(p, "ids"), given(p, "id")) {
        (Some(ids), _) if !ids.as_array().is_some_and(|a| a.iter().all(|id| id.as_u64().is_some())) => {
            return Err(bad(cmd, format!("ids must be a list of object ids, not {ids}")));
        }
        (None, Some(id)) if id.as_u64().is_none() => return Err(bad(cmd, format!("id must be an object id, not {id}"))),
        (ids, id) => ids.or(id).is_some(),
    };
    let objects: Vec<Painted> = match (given(p, "anchored"), st.selection.anchored) {
        (Some(_), _) if by_id => return Err(bad(cmd, "give ids or anchored, not both")),
        (Some(a), _) => vec![painted_param(&st.doc, a, cmd, "anchored")?],
        (None, Some(sel)) if !by_id => sel.object(&st.doc).map(|o| Painted::Anchored { sel, id: o.item.id }).into_iter().collect(),
        _ => targets(s, p)?.into_iter().map(Painted::Item).collect(),
    };
    let locked = |o: &Painted| o.is_anchored(&st.doc) && super::anchored::paint_locked(&st.doc, &s.cache, o.id());
    if st.doc.has_anchored_items() && objects.iter().any(locked) {
        return Err(refusal(LOCKED));
    }
    let selected = !names_objects(p) && st.selection.content;
    Ok(PaintTargets { objects, content: content.unwrap_or(selected), images_only: content == Some(true) })
}

impl PaintTargets {
    /// The targets as images inside their frames, and as objects.
    pub(crate) fn split(&self, d: &Document) -> (Vec<Painted>, Vec<Painted>) {
        if !self.content {
            return (Vec::new(), self.objects.clone());
        }
        let is_image = |p: &Painted| p.item(d).is_some_and(|it| it.graphic().is_some());
        let (images, objects): (Vec<Painted>, Vec<Painted>) = self.objects.iter().copied().partition(is_image);
        (images, if self.images_only { Vec::new() } else { objects })
    }

    /// The objects whose stroke a colour may change: the image inside a frame has none.
    pub(crate) fn stroked(&self, d: &Document) -> Result<Taken> {
        self.but_images(d, NO_IMAGE_STROKE)
    }

    /// The objects whose fill or stroke a gradient may change: an image takes none.
    pub(crate) fn gradient_objects(&self, d: &Document) -> Result<Taken> {
        self.but_images(d, NO_IMAGE_GRADIENT)
    }

    /// The targets that aren't images inside their frames, which don't take the paint because of
    /// `why`. With only images named, that is the error.
    pub(crate) fn but_images(&self, d: &Document, why: &'static str) -> Result<Taken> {
        let (images, objects) = self.split(d);
        let left = !images.is_empty() || self.images_only;
        if left && objects.is_empty() { Err(refusal(why)) } else { Ok(Taken { objects, refusal: left.then_some(why) }) }
    }

    /// The images and objects whose fill takes `paint`.
    pub(crate) fn filled(&self, d: &Document, paint: FillPaint) -> Result<Filled> {
        let (images, objects) = self.split(d);
        let total = images.len();
        let mut why = if self.images_only && total == 0 { Some(NO_IMAGE_COLOUR) } else { None };
        let images: Vec<Painted> = images
            .into_iter()
            .filter(|p| match p.item(d).and_then(Item::graphic).map(|g| image_refuses(d, g, paint)) {
                Some(None) => true,
                Some(Some(reason)) => {
                    why.get_or_insert(reason);
                    false
                }
                None => false,
            })
            .collect();
        match why {
            Some(reason) if images.is_empty() && objects.is_empty() => Err(refusal(reason)),
            _ => Ok(Filled { images, total, objects }),
        }
    }
}

/// The targets that take a paint, and why the images named beside them don't.
pub(crate) struct Taken {
    pub(crate) objects: Vec<Painted>,
    refusal: Option<&'static str>,
}

impl Taken {
    /// Every target: the images inside frames count as their frames.
    pub(crate) fn frames(targets: PaintTargets) -> Taken {
        Taken { objects: targets.objects, refusal: None }
    }

    /// `out`, what the command returns, with the `refusal`.
    pub(crate) fn told(&self, mut out: Value) -> Value {
        if let Some(why) = self.refusal {
            out["refusal"] = json!(why);
        }
        out
    }
}

/// What a fill command applies, as far as an image cares.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FillPaint {
    None,
    Colour,
    Gradient,
    /// A tint alone, of the swatch already there.
    Tint,
}

impl FillPaint {
    pub(crate) fn of(d: &Document, swatch: Option<&str>) -> FillPaint {
        match swatch {
            None => FillPaint::Tint,
            Some(NONE) => FillPaint::None,
            Some(name) if resolve_gradient(&d.swatches, name).is_some() => FillPaint::Gradient,
            Some(_) => FillPaint::Colour,
        }
    }
}

/// Why the image `g` doesn't take `paint`; `None` when it does. The renderer colours greyscale and
/// bitmap images only; a colour left on another image can still be taken off.
fn image_refuses(d: &Document, g: &Graphic, paint: FillPaint) -> Option<&'static str> {
    match paint {
        FillPaint::Gradient => return Some(NO_IMAGE_GRADIENT),
        FillPaint::None if !g.fill.is_none() => return None,
        _ => {}
    }
    match d.assets.get(&g.asset).and_then(|a| designcraft_render::takes_swatch(&a.data)) {
        Some(true) => None,
        Some(false) => Some(NO_IMAGE_COLOUR),
        None => Some(NO_IMAGE_FILE),
    }
}

/// The targets of a fill: the images that take it, of `total` named, and the objects.
pub(crate) struct Filled {
    images: Vec<Painted>,
    total: usize,
    objects: Vec<Painted>,
}

impl Filled {
    /// The fill of the first target.
    pub(crate) fn first<'a>(&self, d: &'a Document) -> Option<&'a Fill> {
        match self.images.first() {
            Some(p) => p.item(d)?.graphic().map(|g| &g.fill),
            None => self.objects.first()?.item(d).map(|it| &it.fill),
        }
    }

    /// Runs `f` on each target's fill in one edit.
    pub(crate) fn edit(self, s: &mut Session, f: impl Fn(&mut Fill)) -> Result<Value> {
        s.edit(|d, _| Ok(self.apply(d, f)))
    }

    /// [`Filled::edit`] inside an edit; what the command returns.
    pub(crate) fn apply(self, d: &mut Document, f: impl Fn(&mut Fill)) -> Value {
        for p in &self.images {
            if let Some(g) = p.item_mut(d).and_then(Item::graphic_mut) {
                f(&mut g.fill);
            }
        }
        for p in &self.objects {
            if let Some(it) = p.item_mut(d) {
                f(&mut it.fill);
            }
        }
        if self.total > 0 { json!({"changed": self.images.len(), "total": self.total, "target": "graphic"}) } else { changed(d, &self.objects) }
    }
}

/// Runs `f` on each of the targets in one edit.
pub(crate) fn edit_painted(s: &mut Session, targets: &Taken, f: impl Fn(&mut Item)) -> Result<Value> {
    s.edit(|d, _| {
        for p in &targets.objects {
            if let Some(it) = p.item_mut(d) {
                f(it);
            }
        }
        Ok(targets.told(changed(d, &targets.objects)))
    })
}

fn changed(d: &Document, objects: &[Painted]) -> Value {
    let anchored = d.has_anchored_items() && objects.iter().any(|p| p.is_anchored(d));
    json!({"changed": objects.len(), "total": objects.len(), "target": if anchored { "anchored" } else { "object" }})
}

/// The paint `object.applyPaint` was given, before it is in the document.
enum Paint {
    Swatch(String),
    Colour(designcraft_color::Color),
    Gradient(designcraft_color::Gradient),
}

/// `object.applyPaint`: what a drop on the canvas runs.
fn apply_paint(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.applyPaint";
    let stroke = match str_param(p, "slot") {
        Some("fill") => false,
        Some("stroke") => true,
        _ => return Err(bad(ID, "slot must be fill or stroke")),
    };
    let v = p.get("paint").filter(|v| v.is_object()).ok_or_else(|| bad(ID, "missing paint"))?;
    let tint = match v.get("tint") {
        None | Some(Value::Null) => 1.0,
        Some(t) => t.as_f64().filter(|t| (0.0..=1.0).contains(t)).ok_or_else(|| bad(ID, "paint.tint is 0..1"))? as f32,
    };
    let degrees = typed_param(v, "angle", ID, "a number of degrees", Value::as_f64)?;
    let asked = typed_param(v, "swatch", ID, "a string", Value::as_str)?;
    // Read whole also when the swatch or the color is what's applied: a field of the wrong type is refused.
    let gradient = super::style::gradient_param(v, ID)?;
    let gradient_degrees = gradient.as_ref().and_then(|g| g.angle);
    let d = &s.doc()?.doc;
    let target = painted_param(d, p.get("to").ok_or_else(|| bad(ID, "missing to"))?, ID, "to")?;
    // Applied to a copy first: a drop that changes nothing leaves no undo step and no swatch behind.
    let mut next = (**d).clone();
    let mut brought = super::style::Brought::new();
    let name = match super::style::bring_swatch(s, &mut next, v, ID, &mut brought)? {
        SwatchHere::Own => asked.filter(|n| d.swatch(n).is_some()).map(str::to_string),
        SwatchHere::Brought(name) => Some(name),
        SwatchHere::Gone => None,
    };
    let paint = match (name, v.get("color").filter(|c| !c.is_null()), gradient) {
        (Some(name), _, _) => Paint::Swatch(name),
        (None, Some(c), _) => Paint::Colour(super::style::read_color(c).map_err(|e| bad(ID, format!("paint.color: {e}")))?),
        (None, None, Some(mut g)) => {
            g.bring(s, &mut next, ID, &mut brought)?;
            Paint::Gradient(g.made(&next, ID)?)
        }
        (None, None, None) if asked.is_some() => return Err(refusal(SWATCH_GONE)),
        (None, None, None) => return Err(bad(ID, "paint needs a swatch, a color or a gradient")),
    };
    // An angle that comes with the paint replaces the target's own, and the Gradient Swatch tool's vector with it.
    let angle = match (v.get("angle"), &paint) {
        (Some(_), _) => Some(degrees),
        (None, Paint::Gradient(_)) => Some(gradient_degrees),
        _ => None,
    };
    if super::anchored::paint_locked(d, &s.cache, target.id()) {
        return Err(refusal(LOCKED));
    }
    let anchored = target.is_anchored(d);
    let swatch = match &paint {
        Paint::Swatch(name) => name.clone(),
        Paint::Colour(c) => super::style::color_swatch(&mut next, *c),
        Paint::Gradient(g) => super::style::gradient_swatch_of(&mut next, g),
    };
    let before = target.item(d).cloned();
    let it = target.item_mut(&mut next).ok_or_else(|| bad(ID, "no such object"))?;
    if stroke {
        (it.stroke.swatch, it.stroke.tint) = (swatch.clone(), tint);
        super::object::visible_weight(&mut it.stroke);
        if let Some(a) = angle {
            (it.stroke.gradient_angle, it.stroke.gradient_vector) = (a, None);
        }
    } else {
        (it.fill.swatch, it.fill.tint) = (swatch.clone(), tint);
        if let Some(a) = angle {
            (it.fill.gradient_angle, it.fill.gradient_vector) = (a, None);
        }
    }
    let same = before.as_ref() == Some(&*it);
    if !same {
        s.edit(|d, _| {
            *d = next;
            Ok(())
        })?;
        s.step_label = match paint {
            Paint::Swatch(_) => None,
            Paint::Colour(_) => Some("Apply Color"),
            Paint::Gradient(_) => Some("Apply Gradient"),
        };
    }
    Ok(json!({"changed": u8::from(!same), "swatch": swatch, "target": if anchored { "anchored" } else { "object" }}))
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "object.applyPaint",
        "Apply Swatch",
        [],
        None,
        "{to: id | {story, index, id (default the anchored object, else a member of its group), table, row, col (for an object in a table cell), note (for one in a footnote)}, slot: fill|stroke, paint: {swatch?: name, from?: the open document `swatch` is in when it isn't the active one (its index or [uid, epoch], as swatch.copy), color? (as object.color), gradient?: {kind, stops (as object.gradient), angle?}, angle?: degrees or null, tint?: 0..1 (default 1)}} → {changed: 0|1, swatch, target: object|anchored} — what a color dropped on an object does: one object's fill or stroke takes the paint, selected or not, and the selection stays. `swatch` is used while its document has it, else `color` or `gradient`; a swatch `from` another document is brought in first as swatch.copy does, in the same undo step; a stroke without weight gets the default one; an `angle` replaces the object's own gradient angle and vector. A locked object, or one in a locked group, frame or layer, is refused",
        has_doc,
        apply_paint
    )]
}
