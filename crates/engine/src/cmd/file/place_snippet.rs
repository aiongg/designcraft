//! File › Place of snippet files: the objects of each go to the page at once, or wait in the place cursor for the click
//! that places them.

use std::sync::Arc;

use serde_json::{Value, json};

use super::place::{Source, advance_place_cursor, cell_target, check_cursor_room, fill_cursor, loaded_count, switch, with_warnings};
use super::place_captions::Caption;
use super::snippets::place_by_rule;
use super::{bad, str_param};
use crate::cmd::file_kind::FileKind;
use crate::cmd::import_param::ImportParam;
use crate::cmd::snippet_source::SnippetSource;
use crate::cmd::{bool_or, id_param};
use crate::place_cursor::{PlacedSnippet, STEP_SNIPPET};
use crate::{LoadedPlace, Result, Session};

const NOT_IN_A_FRAME: &str = "A snippet isn't placed into a frame.";
const NO_CAPTION: &str = "A snippet gets no caption.";

/// `file.place` of the snippet `bytes`, called `name`: into the place cursor with `loadCursor` or a `frame`, else at once
/// as `snippet.place` places it.
pub(super) fn place_file(s: &mut Session, p: &Value, name: &str, bytes: &[u8]) -> Result<Value> {
    const ID: &str = "file.place";
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if let Some(key) = ["width", "height", "rect", "page"].into_iter().find(|key| given(key)) {
        return Err(bad(ID, format!("a snippet keeps its size and goes to `x` and `y` of a `spread`: `{key}` doesn't apply")));
    }
    let snippet = SnippetSource::read(name, bytes, str_param(p, "path")).map_err(|e| bad(ID, e))?;
    let framed = id_param(p, "frame").is_some();
    if framed || bool_or(p, "loadCursor", false) && !given("x") && !given("y") {
        let mut r = load(s, snippet, bool_or(p, "append", false), ID)?;
        if framed {
            r["note"] = json!(NOT_IN_A_FRAME);
        }
        return Ok(r);
    }
    s.step_label = Some(STEP_SNIPPET);
    let r = place_by_rule(s, p, &snippet, ID)?;
    s.end_caption();
    s.placed_snippet = Some(PlacedSnippet::of(&snippet, &r));
    Ok(r)
}

/// `place.load` of the one snippet `source`.
pub(super) fn load_file(s: &mut Session, p: &Value, import: Option<&ImportParam>, source: &Source) -> Result<Value> {
    const ID: &str = "place.load";
    let snippet = entry(str_param(p, "path"), import, source, ID)??;
    load(s, snippet, bool_or(p, "append", false), ID)
}

/// The snippet `source`, read from the file `path`, for `command`. The outer error is a mistake in `import`, the inner one
/// says why this file can't be placed.
pub(super) fn entry(path: Option<&str>, import: Option<&ImportParam>, source: &Source, command: &str) -> Result<Result<SnippetSource>> {
    if let Some(import) = import {
        import.check(FileKind::Snippet, command)?;
    }
    Ok(SnippetSource::read(&source.name, &source.bytes, path).map_err(|e| bad(command, e)))
}

/// Puts `snippet` into the place cursor, which changes nothing in the document.
fn load(s: &mut Session, snippet: SnippetSource, append: bool, command: &str) -> Result<Value> {
    check_cursor_room(s, 1, append, command)?;
    let (name, (width, height), items) = (snippet.name().to_string(), snippet.size(), snippet.objects().len());
    let warnings = snippet.warnings().to_vec();
    fill_cursor(s, [LoadedPlace::Snippet(Arc::new(snippet))].into(), append);
    let r = json!({"name": name, "items": items, "width": width, "height": height, "loaded": true, "remaining": loaded_count(s)});
    Ok(with_warnings(r, &warnings))
}

/// `place.drop` of the snippet in the place cursor.
pub(super) fn drop_snippet(s: &mut Session, p: &Value, snippet: &SnippetSource) -> Result<Value> {
    const ID: &str = "place.drop";
    if switch(p, "allPages", false, ID)? {
        return Err(bad(ID, "a snippet has no pages"));
    }
    if cell_target(p)?.is_some() {
        return Err(bad(ID, "A snippet isn't placed into a table cell."));
    }
    if id_param(p, "frame").is_some() {
        return Err(bad(ID, NOT_IN_A_FRAME));
    }
    let captioned = Caption::param(s, p, Caption::None, ID)?.wanted();
    s.step_label = Some(STEP_SNIPPET);
    let mut r = place_by_rule(s, p, snippet, ID)?;
    s.pending_caption = None;
    advance_place_cursor(s);
    s.placed_snippet = Some(PlacedSnippet::of(snippet, &r));
    if captioned {
        s.place_note = Some(NO_CAPTION);
        r["note"] = json!(NO_CAPTION);
    }
    Ok(r)
}
