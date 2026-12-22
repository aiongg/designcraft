//! `links.metadata`: the metadata in a placed graphic's file, to read only.

use designcraft_doc::Unavailable;
use serde_json::{Value, json};

use super::{LinkSelector, graphic_asset, item_asset, link_selector};
use crate::cmd::bad;
use crate::{Result, Session};

const ID: &str = "links.metadata";

pub(super) fn metadata(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let a = match link_selector(p, ID)? {
        LinkSelector::Asset(id) => graphic_asset(d, id, ID)?,
        LinkSelector::Item(id) => item_asset(d, id, ID)?,
        LinkSelector::Story(_) => return Err(bad(ID, "a linked text file has no metadata to read; give asset or item")),
    };
    // Bytes in memory are used as they are. The preview a missing graphic is drawn with is no
    // stand-in: it carries none of the file's metadata.
    let none = || bad(ID, "the graphic has no data to read");
    let bytes = a.data.load().map_err(|e| if e == Unavailable::Missing { none() } else { bad(ID, format!("{}: {e}", a.name)) })?;
    if bytes.is_empty() {
        return Err(none());
    }
    let groups: Vec<Value> = designcraft_images::file_metadata(&bytes)
        .into_iter()
        .map(|g| {
            let rows: Vec<Value> = g.rows.into_iter().map(|(field, value)| json!({"field": field, "value": value})).collect();
            json!({"title": g.title, "rows": rows})
        })
        .collect();
    Ok(json!({"groups": groups, "note": "DesignCraft doesn't write into linked files."}))
}
