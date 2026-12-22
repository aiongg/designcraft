//! Snippets: a selection saved in a file of its own, and such a file placed in a document.
//!
//! For the features that keep or place objects: [`selection_snippet`] turns the selected objects into bytes of either
//! [`Form`], [`SnippetSource::read`] reads bytes of either form, and [`place_source`] puts the objects into the active
//! document as a [`Placement`] says; [`place_sources`] does that with several in one edit. [`snippet_bytes`] and [`snippet_place`] are those with the commands' parameters.

#[cfg(not(target_arch = "wasm32"))]
use super::EngineError;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, Selection, SpreadRef, StoryId};
use designcraft_geom::{Point, Vec2};

use super::bytes::{base64_encode, to_bytes};
use super::place::{read_source, with_warnings};
use super::{Result, Session, Value, bad, json, str_param};
use crate::cmd::object::{CopiedFieldNames, CopySource};
use crate::cmd::snippet_source::{Layers, SnippetSource, missing_fonts, snippet_file};

const PLACE: &str = "snippet.place";
const EXPORT: &str = "snippet.export";
/// Why a placement at the pointer went to the original location.
const NO_POINT: &str = "no cursor point; used the original location";

/// What a snippet is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// The snippet file other layout applications read (`.idms`).
    Idms,
    /// A DesignCraft document whose first spread has the objects. Nothing of them is lost.
    DesignCraft,
}

impl Form {
    /// The form `command` writes: the one `format` names, else a DesignCraft document for a `path` with that extension
    /// and the snippet file for the rest.
    pub(crate) fn param(p: &Value, path: Option<&str>, command: &str) -> Result<Form> {
        let native = path.is_some_and(|path| {
            let extension = Path::new(path).extension().and_then(std::ffi::OsStr::to_str);
            extension.is_some_and(|e| craft_file_formats::from_extension(e) == Some(craft_file_formats::Format::DesignCraft))
        });
        match p.get("format").filter(|v| !v.is_null()).map(Value::as_str) {
            None if native => Ok(Form::DesignCraft),
            None | Some(Some("idms")) => Ok(Form::Idms),
            Some(Some("designcraft")) => Ok(Form::DesignCraft),
            Some(_) => Err(bad(command, "`format` must be idms or designcraft")),
        }
    }
}

/// A snippet written from the selection.
pub(crate) struct Written {
    pub bytes: Vec<u8>,
    /// How many objects it has.
    pub items: usize,
    /// What the form doesn't keep, in English.
    pub warnings: Vec<String>,
}

/// The selected objects as a snippet; `path` is the file the bytes are for.
pub(crate) fn selection_snippet(s: &Session, form: Form, path: Option<&str>) -> Result<Written> {
    snippet_of(crate::cmd::edit::clip_doc(s)?, form, path)
}

/// The objects on the first spread of `clip`, a document made for them, as a snippet for the file `path`.
pub(crate) fn snippet_of(clip: Document, form: Form, path: Option<&str>) -> Result<Written> {
    let items = clip.spreads.first().map_or(0, |spread| spread.items.len());
    let (bytes, warnings) = match form {
        Form::Idms => snippet_file(clip)?,
        Form::DesignCraft => {
            let stored = path.and_then(|path| crate::cmd::native_links::stored_links(&clip, Path::new(path)));
            (to_bytes(stored.as_ref().unwrap_or(&clip))?, Vec::new())
        }
    };
    Ok(Written { bytes, items, warnings })
}

/// The selection as `.designcraft` snippet bytes.
pub(crate) fn snippet_bytes(s: &mut Session) -> Result<Vec<u8>> {
    selection_snippet(s, Form::DesignCraft, None).map(|written| written.bytes)
}

/// `snippet.export` runs with objects selected.
pub(super) fn has_objects(s: &Session) -> std::result::Result<(), String> {
    crate::cmd::has_doc(s)?;
    if s.active().is_some_and(|st| !st.selection.items.is_empty()) { Ok(()) } else { Err("Select the objects to save as a snippet".into()) }
}

pub(super) fn snippet_export(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path");
    let form = Form::param(p, path, EXPORT)?;
    delivered(selection_snippet(s, form, path)?, path)
}

/// Writes `written` to the file `path`, or answers with its bytes as `base64` when there is none.
pub(crate) fn delivered(written: Written, path: Option<&str>) -> Result<Value> {
    let Written { bytes, items, warnings } = written;
    let mut r = json!({"bytes": bytes.len(), "items": items, "warnings": warnings});
    match path {
        Some(path) => {
            #[cfg(not(target_arch = "wasm32"))]
            crate::io::write_file(path, &bytes).map_err(EngineError::Other)?;
            r["path"] = json!(path);
        }
        None => r["base64"] = json!(base64_encode(&bytes)),
    }
    Ok(r)
}

/// Where the objects of a snippet go.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    pub spread: SpreadRef,
    /// The point the top left of the objects' union goes to; `None` puts them where they were on their own spread.
    pub at: Option<Point>,
    /// The objects go to the layers of the names they had, new ones where the document has none. Without it they keep
    /// their layers' numbers, as the items of a library do.
    pub named_layers: bool,
}

/// `snippet.place {position}`: where the objects go when the call names a place and a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Position {
    Original,
    Cursor,
}

impl Position {
    pub(super) fn param(p: &Value, command: &str) -> Result<Option<Position>> {
        match p.get("position").filter(|v| !v.is_null()).map(Value::as_str) {
            None => Ok(None),
            Some(Some("original")) => Ok(Some(Position::Original)),
            Some(Some("cursor")) => Ok(Some(Position::Cursor)),
            Some(_) => Err(bad(command, "`position` must be original or cursor")),
        }
    }

    /// Preferences › File Handling › Snippet Import.
    pub(super) fn preferred(s: &Session) -> Position {
        if s.prefs.snippet_import_original_location { Position::Original } else { Position::Cursor }
    }
}

/// The `x` and `y` of `p`, when it has both.
fn point(p: &Value) -> Option<Point> {
    Some(Point::new(p.get("x")?.as_f64()?, p.get("y")?.as_f64()?))
}

/// Places the snippet `p` names at `x` and `y`, else where it was. Library items and conveyor sets come this way: the
/// position preference isn't for them.
pub(crate) fn snippet_place(s: &mut Session, p: &Value) -> Result<Value> {
    let source = source(p)?;
    let place = Placement { spread: crate::cmd::spread_param(p, PLACE)?, at: point(p), named_layers: false };
    place_source(s, &source, place, PLACE)
}

/// The command `snippet.place`.
pub(super) fn place_snippet_file(s: &mut Session, p: &Value) -> Result<Value> {
    let source = source(p)?;
    place_by_rule(s, p, &source, PLACE)
}

/// Places `source` as the parameters `x`, `y`, `spread` and `position` of `command` say, and the preference where they
/// don't.
pub(super) fn place_by_rule(s: &mut Session, p: &Value, source: &SnippetSource, command: &str) -> Result<Value> {
    let spread = crate::cmd::spread_param(p, command)?;
    let asked = Position::param(p, command)?;
    let at = point(p);
    let position = asked.unwrap_or_else(|| if at.is_some() { Position::Cursor } else { Position::preferred(s) });
    if asked == Some(Position::Cursor) && at.is_none() {
        return Err(bad(command, "`position: \"cursor\"` needs `x` and `y`"));
    }
    let at = at.filter(|_| position == Position::Cursor);
    let mut r = place_source(s, source, Placement { spread, at, named_layers: true }, command)?;
    r["position"] = json!(if at.is_some() { "cursor" } else { "original" });
    if position == Position::Cursor && at.is_none() {
        r["note"] = json!(NO_POINT);
    }
    Ok(r)
}

/// The snippet of `{path}` or `{base64, name?}`.
fn source(p: &Value) -> Result<SnippetSource> {
    let file = read_source(p)?;
    let path = str_param(p, "path").filter(|_| str_param(p, "base64").is_none());
    SnippetSource::read(&file.name, &file.bytes, path).map_err(|e| bad(PLACE, e))
}

/// Copies the objects of `source` into the active document and selects them: one edit. The styles, swatches and layers
/// of the document's own that have the names the objects use stay as they are; the ones it lacks come along. Answers
/// `{ids, items}`, and what became of the rest where there is something to say.
pub(crate) fn place_source(s: &mut Session, source: &SnippetSource, place: Placement, command: &str) -> Result<Value> {
    place_sources(s, &[(source, place)], command, |_, _| Ok(()))
}

/// The copies [`place_sources`] made of the objects of one snippet.
pub(crate) struct Copies {
    /// In the order of [`SnippetSource::objects`].
    pub ids: Vec<ItemId>,
    /// Each story of the snippet's document that was copied, with its copy.
    pub stories: HashMap<StoryId, StoryId>,
}

/// One snippet of a placing, ready to be copied.
struct Prepared<'a> {
    source: &'a SnippetSource,
    named_layers: bool,
    document: Document,
    entries: Vec<(ItemId, SpreadRef, Vec2)>,
    names: CopiedFieldNames,
}

/// The names one placing has to tell about, each once.
#[derive(Default)]
struct Told {
    conflicts: Vec<String>,
    missing_fonts: Vec<String>,
    created: Vec<String>,
    locked: Vec<String>,
}

fn add_names(to: &mut Vec<String>, names: impl IntoIterator<Item = String>) {
    for name in names {
        if !to.contains(&name) {
            to.push(name);
        }
    }
}

/// [`place_source`] for several snippets, in this order, in one edit: when one can't be placed, none is. `then` gets the
/// document with the copies, one entry for each snippet, and belongs to the same edit.
pub(crate) fn place_sources(
    s: &mut Session,
    places: &[(&SnippetSource, Placement)],
    command: &str,
    then: impl FnOnce(&mut Document, &[Copies]) -> Result<()>,
) -> Result<Value> {
    let st = s.doc()?;
    let (doc, active) = (Arc::clone(&st.doc), st.active_layer);
    let no_page = || bad(command, "no page to place on");
    let mut prepared = Vec::with_capacity(places.len());
    for (source, place) in places {
        let off = source.offset(&doc, place.spread, place.at).ok_or_else(no_page)?;
        crate::cmd::finite_rect(command, source.landing(&doc, place.spread, place.at).ok_or_else(no_page)?)?;
        // A snippet is no saved document: its button actions keep only targets inside it.
        let names = CopiedFieldNames::from_source(CopySource::other(source.document(), None, None));
        // Its links are for the snippet's own folder.
        let document = crate::cmd::native_links::for_paste(s, Arc::clone(source.document()), source.path().map(Path::new));
        let entries = source.objects().into_iter().map(|id| (id, place.spread, off)).collect();
        let document = Arc::unwrap_or_clone(document);
        prepared.push(Prepared { source, named_layers: place.named_layers, document, entries, names });
    }
    let (ids, told) = s.edit(|d, sel| {
        let mut told = Told::default();
        let mut copies = Vec::with_capacity(prepared.len());
        for Prepared { source, named_layers, document: src, entries, names } in &mut prepared {
            add_names(&mut told.conflicts, source.conflicts(d));
            let layers = if *named_layers { source.give_layers(d, src, active) } else { Layers::default() };
            let (ids, stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, src, entries, names)?;
            crate::cmd::layout::adopt_styles(d, src, &ids)?;
            source.complete(d, src)?;
            add_names(&mut told.missing_fonts, missing_fonts(d, stories.values().copied()));
            add_names(&mut told.created, layers.created);
            add_names(&mut told.locked, layers.locked);
            copies.push(Copies { ids, stories });
        }
        then(d, &copies)?;
        let ids: Vec<ItemId> = copies.iter().flat_map(|copy| copy.ids.iter().copied()).collect();
        *sel = Selection::items(ids.clone());
        Ok((ids, told))
    })?;
    let mut r = json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>(), "items": ids.len()});
    let lists =
        [("conflicts", told.conflicts), ("missingFonts", told.missing_fonts), ("layersCreated", told.created), ("lockedLayers", told.locked)];
    for (key, names) in lists {
        if !names.is_empty() {
            r[key] = json!(names);
        }
    }
    let actions = prepared.iter().map(|one| one.names.dropped_actions()).sum();
    let links = prepared.iter().map(|one| one.names.dropped_links()).sum();
    let r = crate::cmd::object::with_dropped(r, actions, links);
    let mut warnings = Vec::new();
    for (source, _) in places {
        add_names(&mut warnings, source.warnings().iter().cloned());
    }
    Ok(with_warnings(r, &warnings))
}
