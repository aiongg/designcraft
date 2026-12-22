//! Type on a Path: a story set along any path (lines, curves, shapes), with Type on a Path
//! Options (start, flip, alignment) and Delete Type from Path.

use designcraft_doc::{Content, Document, Item, ItemId, PathAlign, PathEffect, PathSide, PathType, Selection, Story, StoryId, TextFrame, TextSel};
use designcraft_geom::warp::PathWarp;
use designcraft_geom::{Affine, Point};
use designcraft_tools::path_centre::{FILLS_PATH, FLIP_TYPE, MOVE_TYPE, SLIDE_TYPE};
use designcraft_tools::path_marks::{PathMark, PathMarks, Placing};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, id_param, point_param, text_param};
use crate::{EngineError, Result, Session};

const ON_PATH: &str = "type.onPath";
const OPTIONS: &str = "type.pathOptions";
/// Why a command finds no type on a path: nothing is selected, or none of what is selected is.
pub const NOTHING_SELECTED: &str = "Select type on a path first.";
pub const NOT_PATH_TYPE: &str = "This is not type on a path.";
const LOCKED: &str = "This object is locked.";

fn not_path_type() -> EngineError {
    EngineError::Other(NOT_PATH_TYPE.into())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "type.onPath",
            "Type on a Path",
            ["Type", "Type on a Path"],
            None,
            "{id?: an empty open or closed path of one piece (default: the selected one), text?, start?: distance along the path, end?: distance along the path or null (the path's end; on a closed path all the way round to start), flip?, align?: baseline|ascender|descender|center} → {story} — the text cursor goes into it. On a closed path an end before the start runs over its first point",
            has_doc,
            on_path
        ),
        cmd!(
            "type.pathOptions",
            "Type on a Path Options…",
            ["Type", "Type on a Path"],
            None,
            "{id?, start?, end?: distance along the path or null (the path's end; on a closed path all the way round to start), flip?, align?: baseline|ascender|descender|center, effect?: rainbow|skew|ribbon3d|stairStep|gravity (how the letters follow the path), toPath?: top|center|bottom (the side of the path's stroke the type is aligned to), spacing?: 0 to 100 points the letters close up where the path bends sharply, delete?: true (Delete Type from Path: from id, or from every selected type on a path)} — start and end are the brackets, both on the path: start ≤ end on an open path; on a closed path start > end wraps across its first point. A changed flip turns the reading direction round and keeps the stretch of the path the type covers: the brackets are measured from the path's other end (start and end given with it are in the new direction). Without id every selected type on a path changes. → {start, end, flip, align, effect, toPath, spacing} of the first one, or for delete {deleted: true, objects: their ids, invisible: how many of them have neither a fill nor a stroke}. Deleting keeps the text of a story that has other frames",
            has_doc,
            path_options
        ),
        cmd!(
            "type.pathSlide",
            "Slide Type",
            [],
            None,
            "{id?, by: points along the path, the way the type reads; negative is back} → {start, end} — moves the type along its path, the stretch it covers as long as before. On a closed path it goes round over the first point, unless the document composes by the first rules, where it stops there; on an open path it stops at the path's end, and type from end to end of the path can't move. Without id every selected type on a path moves, and the result is the first one's",
            has_doc,
            path_slide
        ),
        cmd!(
            query "type.pathPlace",
            "Place Type on a Path",
            [],
            None,
            "{id, from: [x, y], to?: [x, y]} → {start, end} — the brackets the Type on a Path tool gives type on path `id` for a click at `from`, or a drag from `from` to `to` (spread coordinates). On a closed path the drag goes the shorter way round",
            has_doc,
            path_place
        ),
        cmd!(
            query "type.pathMarks",
            "Marks of Type on a Path",
            [],
            None,
            "{id?, zoom?: screen pixels per point (default 1)} → {start, end, centre: distances along the path, startPoint, endPoint, centrePoint, inPort, outPort: [x, y] in spread coordinates} — where the brackets, the centre mark and the thread ports of type on a path stand; the ports keep their size on the screen, so their place depends on the zoom",
            has_doc,
            path_marks
        ),
    ]
}

fn align_param(p: &Value, cmd: &str) -> Result<Option<PathAlign>> {
    p.get("align").map(|v| serde_json::from_value(v.clone()).map_err(|e| bad(cmd, format!("align: {e}")))).transpose()
}

/// The options for how the letters stand on the path that `type.pathOptions` is given.
struct LetterOptions {
    effect: Option<PathEffect>,
    to_path: Option<PathSide>,
    spacing: Option<f64>,
}

impl LetterOptions {
    fn read(p: &Value) -> Result<Self> {
        fn named<T: serde::de::DeserializeOwned>(p: &Value, key: &str) -> Result<Option<T>> {
            p.get(key).map(|v| serde_json::from_value(v.clone()).map_err(|_| bad(OPTIONS, format!("{key}: unknown value")))).transpose()
        }
        let points = |v: &Value| v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| bad(OPTIONS, "spacing: a number of points"));
        Ok(Self { effect: named(p, "effect")?, to_path: named(p, "toPath")?, spacing: p.get("spacing").map(points).transpose()? })
    }

    fn apply(&self, pt: &mut PathType) {
        pt.effect = self.effect.unwrap_or(pt.effect);
        pt.to_path = self.to_path.unwrap_or(pt.to_path);
        pt.spacing = self.spacing.map_or(pt.spacing, PathType::spacing_in_range);
    }
}

/// The `end` param: `None` when it isn't given, else a distance or null.
fn end_param(p: &Value, cmd: &str) -> Result<Option<Option<f64>>> {
    match p.get("end") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).map(|v| Some(Some(v))).ok_or_else(|| bad(cmd, "end: a distance or null")),
    }
}

/// Moves the brackets of `pt` to `start` and `end` where they are given, onto the path `warp`. On an
/// open path they can't cross: the one being moved stops at the other. On a closed path an end
/// before the start runs over the first anchor.
fn move_brackets(pt: &mut PathType, warp: &PathWarp, start: Option<f64>, end: Option<Option<f64>>) {
    let len = warp.length();
    let on_path = |v: f64| v.max(0.0).min(len);
    if let Some(v) = start {
        pt.start = on_path(v);
    }
    if let Some(e) = end {
        pt.end = e.filter(|e| warp.is_closed() || *e < len - 0.01).map(on_path);
    }
    if !warp.is_closed()
        && let Some(e) = pt.end
        && pt.start > e
    {
        if end.is_some() {
            pt.end = Some(pt.start);
        } else {
            pt.start = e;
        }
    }
}

fn on_path(s: &mut Session, p: &Value) -> Result<Value> {
    let id = match id_param(p, "id") {
        Some(id) => id,
        None => match s.doc()?.selection.items[..] {
            [id] => id,
            _ => return Err(bad(ON_PATH, "missing id: select one path")),
        },
    };
    let text = text_param(p, "text");
    let start = p.get("start").and_then(Value::as_f64).filter(|v| v.is_finite());
    let end = end_param(p, ON_PATH)?;
    let mut pt = PathType { flip: p.get("flip").and_then(Value::as_bool).unwrap_or(false), ..Default::default() };
    if let Some(a) = align_param(p, ON_PATH)? {
        pt.align = a;
    }
    s.edit(|d, sel| {
        if let Some(reason) = d.refuses_path_type(id) {
            return Err(EngineError::Other(reason.into()));
        }
        let warp = d.path_type_warp(d.item(id).ok_or(designcraft_doc::DocError::NoItem(id))?, &pt);
        move_brackets(&mut pt, &warp, start, end);
        let sid = StoryId(d.alloc());
        let mut st = Story::with_text(sid, &text, Default::default());
        st.direction = d.new_story_direction();
        st.frames = vec![id];
        d.stories.insert(sid, std::sync::Arc::new(st));
        let it = d.item_mut(id).ok_or(designcraft_doc::DocError::NoItem(id))?;
        let mut tf = TextFrame { story: sid, options: Default::default() };
        tf.options.path = Some(pt);
        it.content = Content::Text(tf);
        *sel = Selection::default();
        let end = text.len();
        sel.text = Some(TextSel { story: sid, anchor: end, focus: end, cell: None, frame: Some(id) });
        Ok(json!({"story": sid.0}))
    })
}

fn is_path_type(d: &Document, id: ItemId) -> bool {
    d.item(id).and_then(Item::text_frame).is_some_and(|tf| tf.options.path.is_some())
}

/// The selected type on a path, or the one with the caret in it: what `type.pathOptions` without an
/// id changes, first the one whose options it reads.
pub fn selected(s: &Session) -> Vec<ItemId> {
    targets(s, &Value::Null).unwrap_or_default()
}

/// The type on a path the command is about: `id`, else the selected ones, else the one with the
/// caret in it.
fn targets(s: &Session, p: &Value) -> Result<Vec<ItemId>> {
    let st = s.doc()?;
    let on_paths = |ids: &[ItemId]| ids.iter().copied().filter(|id| is_path_type(&st.doc, *id)).collect::<Vec<_>>();
    let found = match id_param(p, "id") {
        Some(id) => {
            st.doc.item(id).ok_or(designcraft_doc::DocError::NoItem(id))?;
            on_paths(&[id])
        }
        None if !st.selection.items.is_empty() => on_paths(&st.selection.items),
        None => {
            let frame = designcraft_tools::caret_frame(&st.doc, &s.cache, &st.selection).ok_or_else(|| EngineError::Other(NOTHING_SELECTED.into()))?;
            on_paths(&[frame])
        }
    };
    if found.is_empty() { Err(not_path_type()) } else { Ok(found) }
}

fn path_options(s: &mut Session, p: &Value) -> Result<Value> {
    let ids = targets(s, p)?;
    if p.get("delete").and_then(Value::as_bool).unwrap_or(false) {
        return delete_type(s, ids);
    }
    let change = Change {
        flip: p.get("flip").and_then(Value::as_bool),
        start: p.get("start").and_then(Value::as_f64).filter(|v| v.is_finite()),
        end: end_param(p, OPTIONS)?,
        align: align_param(p, OPTIONS)?,
        letters: LetterOptions::read(p)?,
    };
    s.edit(|d, _| {
        refuse_locked(d, &ids)?;
        let mut first = None;
        for id in &ids {
            let now = change.apply(d, *id)?;
            first.get_or_insert(now);
        }
        first.ok_or_else(not_path_type)
    })
}

/// The options `type.pathOptions` was given.
struct Change {
    flip: Option<bool>,
    start: Option<f64>,
    end: Option<Option<f64>>,
    align: Option<PathAlign>,
    letters: LetterOptions,
}

impl Change {
    /// Changes the type on path `id`; its options after that. The direction turns before the brackets
    /// are set, so the ones given are in the new direction.
    fn apply(&self, d: &mut Document, id: ItemId) -> Result<Value> {
        let (warp, pt) = measured(d, id)?;
        if self.flip.is_some_and(|flip| flip != pt.flip) {
            (pt.start, pt.end) = warp.mirrored(pt.start, pt.end);
            pt.flip = !pt.flip;
        }
        move_brackets(pt, &warp, self.start, self.end);
        if let Some(a) = self.align {
            pt.align = a;
        }
        self.letters.apply(pt);
        Ok(json!({
            "start": pt.start,
            "end": pt.end,
            "flip": pt.flip,
            "align": pt.align,
            "effect": pt.effect,
            "toPath": pt.to_path,
            "spacing": pt.spacing,
        }))
    }
}

/// The length of the path of `id` and the options of the type on it.
fn measured(d: &mut Document, id: ItemId) -> Result<(PathWarp, &mut PathType)> {
    let wraps = d.wraps_type_on_paths();
    let it = d.item_mut(id).ok_or(designcraft_doc::DocError::NoItem(id))?;
    let warp = PathWarp::new(&it.path.to_bezpath(), false).wrapping(wraps);
    let pt = it.text_frame_mut().and_then(|tf| tf.options.path.as_mut()).ok_or_else(not_path_type)?;
    Ok((warp, pt))
}

fn refuse_locked(d: &Document, ids: &[ItemId]) -> Result<()> {
    if ids.iter().any(|id| d.is_locked(*id)) { Err(EngineError::Other(LOCKED.into())) } else { Ok(()) }
}

fn path_slide(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "type.pathSlide";
    let by = p.get("by").and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or_else(|| bad(ID, "by: a distance along the path"))?;
    let ids = targets(s, p)?;
    let d = &s.doc()?.doc;
    refuse_locked(d, &ids)?;
    let (mut slid, mut changes, mut stuck) = (Vec::with_capacity(ids.len()), false, true);
    for id in ids {
        let it = d.item(id).ok_or(designcraft_doc::DocError::NoItem(id))?;
        let pt = it.text_frame().and_then(|tf| tf.options.path.as_ref()).ok_or_else(not_path_type)?;
        let warp = d.path_type_warp(it, pt);
        let to = warp.slid(pt.start, pt.end, by);
        stuck &= warp.fills(pt.start, pt.end);
        changes |= to != (pt.start, pt.end);
        slid.push((id, to));
    }
    if stuck {
        return Err(EngineError::Other(FILLS_PATH.into()));
    }
    let (start, end) = slid.first().map(|(_, to)| *to).ok_or_else(not_path_type)?;
    // Type that is at the end of its path already is no undo step.
    if changes {
        s.edit(|d, _| {
            for (id, to) in &slid {
                let (_, pt) = measured(d, *id)?;
                (pt.start, pt.end) = *to;
            }
            Ok(())
        })?;
    }
    Ok(json!({"start": start, "end": end}))
}

/// The undo step of a drag of the centre mark, by what its `type.pathOptions` params change.
pub(crate) fn centre_drag_label(params: &Value) -> &'static str {
    match (params.get("start").is_some(), params.get("flip").is_some()) {
        (_, false) => SLIDE_TYPE,
        (false, true) => FLIP_TYPE,
        (true, true) => MOVE_TYPE,
    }
}

/// Delete Type from Path: the objects stay as empty paths, selected.
fn delete_type(s: &mut Session, ids: Vec<ItemId>) -> Result<Value> {
    s.edit(|d, sel| {
        refuse_locked(d, &ids)?;
        for id in &ids {
            d.delete_type_from_path(*id)?;
        }
        sel.text = None;
        if sel.items.is_empty() {
            *sel = Selection::items(ids.clone());
        }
        let invisible = ids.iter().filter(|id| d.item(**id).is_some_and(|it| it.fill.is_none() && it.stroke.is_none())).count();
        let objects: Vec<u64> = ids.iter().map(|id| id.0).collect();
        Ok(json!({"deleted": true, "objects": objects, "invisible": invisible}))
    })
}

/// Object `id` and the transform from its own space to its spread's.
fn on_spread(d: &Document, id: ItemId) -> Option<(&Item, Affine)> {
    let it = d.item(id)?;
    Some((it, d.parent_xf(&d.find(id)?) * it.xf))
}

fn path_place(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "type.pathPlace";
    let id = id_param(p, "id").ok_or_else(|| bad(ID, "missing id"))?;
    let point = |key: &str| point_param(p, key).filter(|p| p.x.is_finite() && p.y.is_finite());
    let from = point("from").ok_or_else(|| bad(ID, "from: [x, y]"))?;
    let to = match p.get("to") {
        None | Some(Value::Null) => None,
        Some(_) => Some(point("to").ok_or_else(|| bad(ID, "to: [x, y]"))?),
    };
    let d = &s.doc()?.doc;
    let (it, xf) = on_spread(d, id).ok_or(designcraft_doc::DocError::NoItem(id))?;
    let measured = PathWarp::new(&it.path.to_bezpath(), false).length();
    if xf.determinant().abs() < 1e-12 || !(measured.is_finite() && measured > 0.0) {
        return Err(EngineError::Other("The path has no length.".into()));
    }
    let inverse = xf.inverse();
    let mut placing = Placing::at(d, it, inverse * from);
    if let Some(to) = to {
        placing.go_to(inverse * to);
    }
    let (start, end) = placing.span();
    Ok(json!({"start": start, "end": end}))
}

fn path_marks(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "type.pathMarks";
    let ids = targets(s, p)?;
    let zoom = p.get("zoom").and_then(Value::as_f64).filter(|z| z.is_finite() && *z > 0.0).unwrap_or(1.0);
    let d = &s.doc()?.doc;
    let marks = ids.first().and_then(|id| on_spread(d, *id)).and_then(|(it, xf)| PathMarks::of(d, it, xf, zoom));
    let marks = marks.ok_or_else(not_path_type)?;
    let at = |mark: PathMark| marks.point(mark).map(|Point { x, y }| [x, y]);
    let stretch = marks.stretch();
    Ok(json!({
        "start": stretch.start,
        "end": stretch.end,
        "centre": stretch.centre,
        "startPoint": at(PathMark::Start),
        "endPoint": at(PathMark::End),
        "centrePoint": at(PathMark::Centre),
        "inPort": at(PathMark::InPort),
        "outPort": at(PathMark::OutPort),
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn type_on_a_path_renders_along_the_path() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        // A vertical line: the text must run down it, not across.
        let id = s.execute("line.create", &json!({"a": [300, 100], "b": [300, 600]})).unwrap()["id"].as_u64().unwrap();
        let r = s.execute("type.onPath", &json!({"id": id, "text": "Along the line we go"})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let cs = designcraft_compose::compose_story(&d, sid, &Default::default());
        assert!(cs.overset_at.is_none());
        let it = d.item(designcraft_doc::ItemId(id)).unwrap();
        let designcraft_doc::Content::Text(tf) = &it.content else { panic!() };
        let glyphs = designcraft_compose::path_glyphs(&cs, &cs.frames[0], &it.path.to_bezpath(), tf.options.path.as_ref().unwrap(), 0.0);
        let b = glyphs.iter().map(|(_, bp)| designcraft_geom::kurbo::Shape::bounding_box(bp)).reduce(|a, b| a.union(b)).unwrap();
        assert!(b.height() > b.width() * 3.0, "runs down the line: {b:?}");
        assert!(b.x0 > 280.0 && b.x1 < 320.0);
        // Typing at the cursor adds to it; options; delete.
        s.execute("text.insert", &json!({"text": "!"})).unwrap();
        assert!(s.doc().unwrap().doc.story(sid).unwrap().text.ends_with('!'));
        let r = s.execute("type.pathOptions", &json!({"id": id, "start": 20, "flip": true, "align": "center"})).unwrap();
        assert_eq!(r["align"], "center");
        // Too much text oversets (one line only).
        s.execute("text.insert", &json!({"text": " more words".repeat(60)})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        assert!(designcraft_compose::compose_story(&d, sid, &Default::default()).overset_at.is_some());
        s.execute("type.pathOptions", &json!({"id": id, "delete": true})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        assert!(d.story(sid).is_none());
        assert!(matches!(d.item(designcraft_doc::ItemId(id)).unwrap().content, designcraft_doc::Content::Unassigned));
        // Rendered output has ink along the line.
        let mut s2 = Session::new();
        s2.execute("file.new", &json!({})).unwrap();
        let id = s2.execute("line.create", &json!({"a": [100, 300], "b": [500, 300]})).unwrap()["id"].as_u64().unwrap();
        s2.execute("object.stroke", &json!({"ids": [id], "swatch": "[None]"})).unwrap();
        s2.execute("type.onPath", &json!({"id": id, "text": "MMMMMMMM"})).unwrap();
        let d = s2.doc().unwrap().doc.clone();
        let mut rr = designcraft_render::Renderer::new();
        rr.threads = 0;
        let img = rr.render_page(&d, &s2.cache, 0, 1.0, false, &Default::default()).unwrap();
        let ink = (100..200).filter(|&x| img.pixel(x, 295)[0] < 128).count();
        assert!(ink > 8, "glyphs sit on the line: {ink}");
        assert_eq!((100..200).filter(|&x| img.pixel(x, 306)[0] < 128).count(), 0, "nothing hangs below the baseline");
        let pdf = designcraft_pdf::export_pdf(&d, &s2.cache, &Default::default()).unwrap();
        assert!(pdf.len() > 1000);
    }

    #[test]
    fn the_brackets_set_where_the_text_starts_and_ends() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("line.create", &json!({"a": [100, 300], "b": [500, 300]})).unwrap()["id"].as_u64().unwrap();
        let r = s.execute("type.onPath", &json!({"id": id, "text": "Sixteen letters!"})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let overset = |s: &Session| designcraft_compose::compose_story(&s.doc().unwrap().doc, sid, &Default::default()).overset_at.is_some();
        let undo = s.doc().unwrap().history.undo.len();
        assert!(!overset(&s));
        // The end bracket close to the start: the text no longer fits, and is overset.
        let r = s.execute("type.pathOptions", &json!({"id": id, "start": 50, "end": 70})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].as_f64()), (Some(50.0), Some(70.0)));
        assert!(overset(&s));
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");
        // Brackets can't cross: the start stops at the end, the end at the start.
        let r = s.execute("type.pathOptions", &json!({"id": id, "start": 90})).unwrap();
        assert_eq!(r["start"].as_f64(), Some(70.0));
        let r = s.execute("type.pathOptions", &json!({"id": id, "start": 10, "end": 5})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].as_f64()), (Some(10.0), Some(10.0)));
        // Past the path, or null: the path's end again; the start stays on the path.
        let r = s.execute("type.pathOptions", &json!({"id": id, "end": 1000})).unwrap();
        assert!(r["end"].is_null());
        let r = s.execute("type.pathOptions", &json!({"id": id, "end": 200})).unwrap();
        assert_eq!(r["end"].as_f64(), Some(200.0));
        let r = s.execute("type.pathOptions", &json!({"id": id, "end": null, "start": 5000})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].is_null()), (Some(400.0), true));
        assert!(s.execute("type.pathOptions", &json!({"id": id, "end": "far"})).is_err());
        // Saved with the document.
        let d = s.doc().unwrap().doc.clone();
        let back = crate::cmd::file_from(&crate::cmd::file_bytes(&d).unwrap()).unwrap();
        let path = |d: &designcraft_doc::Document| d.item(designcraft_doc::ItemId(id)).unwrap().text_frame().unwrap().options.path.clone();
        assert_eq!(path(&back), path(&d));

        // On a closed path, start > end wraps across the seam and survives editing other options.
        let rect = s.execute("frame.create", &json!({"rect": [100, 100, 200, 120]})).unwrap()["id"].as_u64().unwrap();
        s.execute("type.onPath", &json!({"id": rect, "text": "Wrapped", "flip": true})).unwrap();
        let r = s.execute("type.pathOptions", &json!({"id": rect, "start": 135, "end": 5})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].as_f64()), (Some(135.0), Some(5.0)));
        let r = s.execute("type.pathOptions", &json!({"id": rect, "align": "center"})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].as_f64()), (Some(135.0), Some(5.0)));
        // Finite end brackets close to the perimeter stay finite on a closed path; past it they stop at
        // the first anchor, while null runs on round to the start.
        let r = s.execute("type.pathOptions", &json!({"id": rect, "start": 239.999, "end": 239.995})).unwrap();
        assert_eq!((r["start"].as_f64(), r["end"].as_f64()), (Some(239.999), Some(239.995)));
        let r = s.execute("type.pathOptions", &json!({"id": rect, "end": 1000.0})).unwrap();
        assert_eq!(r["end"].as_f64(), Some(240.0));
        let r = s.execute("type.pathOptions", &json!({"id": rect, "end": null})).unwrap();
        assert!(r["end"].is_null());
    }

    #[test]
    fn the_type_tool_clicks_and_selects_along_a_curved_path() {
        for flip in [false, true] {
            let mut s = Session::new();
            s.execute("file.new", &json!({})).unwrap();
            // An arch: up from (100, 400) over (300, 200) and down to (500, 400).
            let id = s
                .execute("path.create", &json!({"anchors": [{"p": [100, 400], "out": [100, 250]}, {"p": [300, 200], "in": [200, 200], "out": [400, 200]}, {"p": [500, 400], "in": [500, 250]}]}))
                .unwrap()["id"]
                .as_u64()
                .unwrap();
            let r = s.execute("type.onPath", &json!({"id": id, "text": "AAAA BBBB CCCC DDDD EEEE FFFF GGGG", "flip": flip})).unwrap();
            let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
            // Where each glyph sits on the path, from the composed line.
            let d = s.doc().unwrap().doc.clone();
            let it = d.item(designcraft_doc::ItemId(id)).unwrap();
            let cs = designcraft_compose::compose_story(&d, sid, &Default::default());
            let ft = &cs.frames[0];
            let map = designcraft_compose::PathTextMap::new(it, ft).unwrap();
            let l = &ft.lines[0];
            let glyph = |byte: usize| l.glyphs.iter().find(|g| g.byte == byte).unwrap();
            let on_path = |byte: usize| {
                let g = glyph(byte);
                // A little outside the path, as a click near the letter would be.
                map.to_path(designcraft_geom::Point::new(g.x + g.adv * 0.3, l.baseline - 4.0))
            };
            // A click by the first C (byte 10), on the curve: the caret goes there.
            let p = on_path(10);
            let r = s.execute("text.placeCaret", &json!({"frame": id, "point": [p.x, p.y]})).unwrap();
            assert_eq!(r["pos"], 10, "flip={flip}: {r}");
            // Dragging to the first E (byte 20) selects C to D.
            let q = on_path(20);
            s.execute("text.extendTo", &json!({"frame": id, "point": [q.x, q.y]})).unwrap();
            let t = s.doc().unwrap().selection.text.unwrap();
            assert_eq!(t.range(), 10..20, "flip={flip}");
            // A double-click on a word (its first click places the caret) selects it.
            let w = on_path(16);
            s.execute("text.select", &json!({"story": sid.0, "anchor": 0})).unwrap();
            s.execute("text.selectWord", &json!({"frame": id, "point": [w.x, w.y]})).unwrap();
            assert_eq!(s.doc().unwrap().selection.text.unwrap().range(), 15..19, "flip={flip}");
            // A click on a letter, above the path, hits the frame (the type tool's hit test).
            let above = map.to_path(designcraft_geom::Point::new(glyph(10).x, l.baseline - l.ascent * 0.7));
            let sp = s.doc().unwrap().doc.clone();
            assert_eq!(
                sp.hit_item(0, sp.parent_xf(&sp.find(designcraft_doc::ItemId(id)).unwrap()) * above, 1.0),
                Some(designcraft_doc::ItemId(id)),
                "flip={flip}"
            );
            // The map runs both ways along the path.
            let back = map.to_line(map.to_path(designcraft_geom::Point::new(123.0, l.baseline)));
            assert!((back.x - 123.0).abs() < 0.01, "{back:?}");
        }
    }
}
