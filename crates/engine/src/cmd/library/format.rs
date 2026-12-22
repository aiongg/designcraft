//! The library file, `.dclib`: JSON text of our own.
//!
//! Version 2 is `{format, version, id, items}`. An item has `id`, `name`, `description` and `snippet`, and what a library
//! shows without reading the snippet: `type`, `objects`, `xml`, `thumb`, `created`, `modified`. Version 1, which has no
//! `version`, holds `{items: [{name, description, snippet}]}`. A build that reads only version 1 opens version 2 too: it
//! passes over the keys it doesn't know, and leaves them out when it saves.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::content;
use super::store::{ItemKind, Library, LibraryItem, MAX_DESCRIPTION, MAX_ITEMS, MAX_NAME};
use crate::Result;

const FORMAT: &str = "designcraft-library";
const VERSION: u64 = 2;

/// The longest id taken from a file.
const MAX_ID: usize = 64;

/// The extensions of another application's libraries.
const FOREIGN: [&str; 2] = ["indl", "inlx"];

/// Why the file called `name` isn't opened, by its name alone.
pub(super) fn foreign(name: &str) -> Option<String> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension)?;
    FOREIGN.iter().any(|foreign| extension.eq_ignore_ascii_case(foreign)).then(|| {
        format!(
            "{name} is a library from another application, which DesignCraft can't read. Place its objects into a document and add them to a DesignCraft library."
        )
    })
}

/// The library in `text`, the content of the file called `name`, and what was changed to make it usable, in English.
/// Nothing is written: a version 1 file gets its ids and types in memory. An item whose snippet can't be read stays,
/// with its [`LibraryItem::problem`]. The error says why the library can't be opened.
pub(super) fn read(name: &str, text: &str) -> std::result::Result<(Library, Vec<String>), String> {
    #[derive(Deserialize)]
    struct Header {
        #[serde(default)]
        format: Value,
        #[serde(default)]
        version: Value,
    }
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        id: Value,
        items: Vec<Map<String, Value>>,
    }
    let refused = |reason: String| format!("not a library: {reason}");
    let text = text.trim_start_matches('\u{FEFF}');
    // A struct could be read from a list too.
    if !text.trim_start().starts_with('{') {
        return Err(refused("it doesn't start with a JSON object".into()));
    }
    let header: Header = serde_json::from_str(text).map_err(|e| refused(e.to_string()))?;
    let ours = header.format.as_str() == Some(FORMAT);
    let version = match (&header.version, header.version.as_u64()) {
        (Value::Null, _) if header.format.is_null() || ours => 1,
        (_, Some(version)) if ours && version > 0 => version,
        _ => return Err(refused(format!("its format isn't {FORMAT}"))),
    };
    if version > VERSION {
        return Err(format!("{name} was made by a newer DesignCraft"));
    }
    let file: File = serde_json::from_str(text).map_err(|e| refused(e.to_string()))?;
    if file.items.len() > MAX_ITEMS {
        return Err(refused(format!("it has more than {MAX_ITEMS} items")));
    }
    let mut library = Library::new(None);
    library.older = version < VERSION;
    if let Some(id) = file.id.as_str().filter(|id| is_id(id)) {
        library.id = id.to_string();
    }
    let mut ids = HashSet::new();
    let mut cut = 0usize;
    for (at, stored) in file.items.into_iter().enumerate() {
        let mut item = item(stored, &mut cut).map_err(|reason| refused(format!("item {}: {reason}", at + 1)))?;
        if !is_id(&item.id) || ids.contains(&item.id) {
            item.id = library.new_item_id();
        }
        ids.insert(item.id.clone());
        library.items.push(item);
    }
    let mut warnings = Vec::new();
    let broken = library.items.iter().filter(|item| item.problem.is_some()).count();
    if broken > 0 {
        warnings.push(format!("items that can't be placed because their objects can't be read: {broken}"));
    }
    if cut > 0 {
        warnings.push(format!("names and descriptions that were too long and are cut: {cut}"));
    }
    Ok((library, warnings))
}

fn is_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The item `stored`. `cut` counts its texts that are longer than an item's can be.
fn item(mut stored: Map<String, Value>, cut: &mut usize) -> std::result::Result<LibraryItem, String> {
    let mut text = |key: &str| match stored.remove(key) {
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(format!("`{key}` must be text")),
        None => Err(format!("`{key}` is missing")),
    };
    let (mut name, mut description, snippet) = (text("name")?, text("description")?, text("snippet")?);
    for (text, longest) in [(&mut name, MAX_NAME), (&mut description, MAX_DESCRIPTION)] {
        let end = text.char_indices().nth(longest).map(|(end, _)| end);
        if let Some(end) = end {
            text.truncate(end);
            *cut = cut.saturating_add(1);
        }
    }
    // What can be found again from the snippet is, when it is missing or makes no sense.
    let count = |key: &str| stored.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let kind = stored.get("type").and_then(Value::as_str).and_then(ItemKind::from_key);
    let known = kind.zip(count("objects")).zip(stored.get("xml").and_then(Value::as_bool));
    let mut problem = None;
    let (derived, objects, xml) = match known {
        Some(((kind, objects), xml)) => (kind, objects, xml),
        None => match content::describe(&snippet) {
            Ok(found) => (found.kind, found.objects, found.xml),
            Err(reason) => {
                problem = Some(reason);
                (ItemKind::default(), 0, false)
            }
        },
    };
    let time = |key: &str| stored.get(key).and_then(Value::as_i64);
    let thumb = stored.get("thumb").and_then(Value::as_str).filter(|thumb| content::is_thumb(thumb)).map(Arc::from);
    Ok(LibraryItem {
        id: stored.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
        name,
        description,
        kind: kind.unwrap_or(derived),
        kind_set: kind.is_some() && stored.get("typeSet").and_then(Value::as_bool) == Some(true),
        created: time("created"),
        modified: time("modified"),
        objects,
        xml,
        thumb,
        no_thumb: false,
        snippet: snippet.into(),
        problem,
    })
}

/// `library` as the text of a version 2 file.
pub(super) fn write(library: &Library) -> Result<String> {
    #[derive(Serialize)]
    struct File<'a> {
        format: &'static str,
        version: u64,
        id: &'a str,
        items: Vec<Item<'a>>,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Item<'a> {
        id: &'a str,
        name: &'a str,
        description: &'a str,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        kind: Option<&'static str>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        type_set: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        created: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        modified: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        objects: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        xml: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        thumb: Option<&'a str>,
        snippet: &'a str,
    }
    let items = library.items.iter().map(|item| {
        // Without these the snippet is read again at the next opening, so an item says then why it can't be placed.
        let known = item.problem.is_none();
        Item {
            id: &item.id,
            name: &item.name,
            description: &item.description,
            kind: (known || item.kind_set).then(|| item.kind.key()),
            type_set: item.kind_set,
            created: item.created,
            modified: item.modified,
            objects: known.then_some(item.objects),
            xml: known.then_some(item.xml),
            thumb: item.thumb.as_deref(),
            snippet: &item.snippet,
        }
    });
    let file = File { format: FORMAT, version: VERSION, id: &library.id, items: items.collect() };
    serde_json::to_string_pretty(&file).map_err(|e| crate::EngineError::Other(e.to_string()))
}
