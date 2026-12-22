//! Snippets: a selection saved in a file of its own, and such a file placed in a document.
//!
//! For the features that keep or place objects: [`selection_snippet`] turns the selected objects into bytes of either
//! [`Form`], [`SnippetSource::read`] reads bytes of either form, and [`place_source`] puts the objects into the active
//! document as a [`Placement`] says. [`snippet_bytes`] and [`snippet_place`] are those with the commands' parameters.

#[cfg(not(target_arch = "wasm32"))]
use super::EngineError;
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{Selection, SpreadRef};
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

/// A snippet written from the selection.
pub(crate) struct Written {
    pub bytes: Vec<u8>,
    /// How many objects were selected.
    pub items: usize,
    /// What the form doesn't keep, in English.
    pub warnings: Vec<String>,
}

/// The selected objects as a snippet; `path` is the file the bytes are for.
pub(crate) fn selection_snippet(s: &Session, form: Form, path: Option<&str>) -> Result<Written> {
    let clip = crate::cmd::edit::clip_doc(s)?;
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
    let native = path.is_some_and(|path| {
        let extension = Path::new(path).extension().and_then(std::ffi::OsStr::to_str);
        extension.is_some_and(|e| craft_file_formats::from_extension(e) == Some(craft_file_formats::Format::DesignCraft))
    });
    let form = match p.get("format").filter(|v| !v.is_null()).map(Value::as_str) {
        None if native => Form::DesignCraft,
        None | Some(Some("idms")) => Form::Idms,
        Some(Some("designcraft")) => Form::DesignCraft,
        Some(_) => return Err(bad(EXPORT, "`format` must be idms or designcraft")),
    };
    let Written { bytes, items, warnings } = selection_snippet(s, form, path)?;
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
    let st = s.doc()?;
    let (doc, active) = (Arc::clone(&st.doc), st.active_layer);
    let target = doc.spread(place.spread).ok_or_else(|| bad(command, "no page to place on"))?;
    let bounds = source.bounds();
    let off = match place.at {
        Some(at) => at - bounds.origin(),
        None if source.from_origin() => Vec2::from(designcraft_idml::spread_origin(target, doc.settings.facing_pages)),
        None => Vec2::ZERO,
    };
    crate::cmd::finite_rect(command, bounds + off)?;
    let conflicts = source.conflicts(&doc);
    // A snippet is no saved document: its button actions keep only targets inside it.
    let mut op = CopiedFieldNames::from_source(CopySource::other(source.document(), None, None));
    // Its links are for the snippet's own folder.
    let mut src = Arc::unwrap_or_clone(crate::cmd::native_links::for_paste(s, Arc::clone(source.document()), source.path().map(Path::new)));
    let entries: Vec<_> = source.objects().into_iter().map(|id| (id, place.spread, off)).collect();
    let (ids, layers, missing) = s.edit(|d, sel| {
        let layers = if place.named_layers { source.give_layers(d, &mut src, active) } else { Layers::default() };
        let (new, stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, &src, &entries, &mut op)?;
        crate::cmd::layout::adopt_styles(d, &src, &new)?;
        source.complete(d, &src)?;
        *sel = Selection::items(new.clone());
        Ok((new, layers, missing_fonts(d, stories.values().copied())))
    })?;
    let mut r = json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>(), "items": ids.len()});
    let lists = [("conflicts", conflicts), ("missingFonts", missing), ("layersCreated", layers.created), ("lockedLayers", layers.locked)];
    for (key, names) in lists {
        if !names.is_empty() {
            r[key] = json!(names);
        }
    }
    Ok(with_warnings(crate::cmd::object::with_dropped_actions(r, &op), source.warnings()))
}
