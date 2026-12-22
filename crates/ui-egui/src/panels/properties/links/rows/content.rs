//! The rows that are no link to a file: linked objects and stories (`content.links`), and the placed pages of layout
//! documents with the links that came with them.

use craft_ui_widgets::table::{MetadataGroup, MetadataRow};
use designcraft_doc::{ItemId, StoryId};
use serde_json::Value;

use super::{LinkKey, LinkStatus, Row, nested_links, row_of, text, time_text};
use crate::i18n::{tr, tr_context};

/// What stands for a value that isn't known.
const NO_VALUE: &str = "—";

/// The state of the linked content `row`.
pub(super) fn status_of(row: &Value) -> LinkStatus {
    let edited = row["localEdits"].as_array().is_some_and(|parts| !parts.is_empty());
    match row["status"].as_str() {
        Some("missing") => LinkStatus::MissingParent,
        Some("modified") => LinkStatus::Modified,
        Some("checking") => LinkStatus::Checking,
        _ if !edited => LinkStatus::Ok,
        _ if row["story"].is_u64() => LinkStatus::TextEdited,
        _ => LinkStatus::Edited,
    }
}

/// The key of the row `value` makes; `None` for a link to a file.
pub(super) fn key_of(value: &Value) -> Option<LinkKey> {
    let item = || value["item"].as_u64().map(ItemId);
    if value["placedPage"] == true {
        return item().map(LinkKey::Page);
    }
    if value["contentLink"] != true {
        return None;
    }
    item().map(LinkKey::LinkedItem).or_else(|| value["story"].as_u64().map(|id| LinkKey::LinkedStory(StoryId(id))))
}

/// The key of the link `key` as it is listed in the placed page of group `page`.
pub(super) fn in_page(key: LinkKey, page: ItemId) -> LinkKey {
    match key {
        LinkKey::Asset(asset) => LinkKey::PageAsset(page, asset),
        LinkKey::Story(story) => LinkKey::PageStory(page, story),
        other => other,
    }
}

/// The row of `value`, whose key is `key`.
pub(super) fn row(value: &Value, key: LinkKey, lang: &str) -> Row {
    let status = LinkStatus::of(value);
    let tip = match (status, value["reason"].as_str()) {
        (LinkStatus::MissingParent, Some(reason)) => format!("{}: {}", tr(lang, status.words()), tr(lang, reason)),
        (LinkStatus::Modified, _) => tr(lang, "Modified: the parent changed after it was copied.").to_owned(),
        _ => tr(lang, status.tip()).to_owned(),
    };
    let name = text(&value["name"]);
    let uses = match key {
        LinkKey::LinkedItem(item) | LinkKey::Page(item) => vec![item],
        _ => value["frames"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(ItemId).collect(),
    };
    let children = match key {
        LinkKey::Page(page) => nested_links(value).iter().filter_map(|nested| file_in(nested, page, lang)).collect(),
        _ => Vec::new(),
    };
    let path = if matches!(key, LinkKey::Page(_)) { &value["path"] } else { &value["parent"]["path"] };
    Row {
        key,
        asset: None,
        file: name.clone(),
        name,
        path: text(path),
        folder: String::new(),
        status: Some((status, tip)),
        drawn: None,
        page: text(&value["page"]),
        page_index: value["pageIndex"].as_u64().and_then(|page| usize::try_from(page).ok()),
        layer: text(&value["layer"]),
        kind: tr(lang, value["type"].as_str().unwrap_or_default()).to_owned(),
        color_space: String::new(),
        actual_ppi: None,
        effective_ppi: None,
        bytes: None,
        modified: updated_at(value),
        uses,
        accessible: String::new(),
        children,
    }
}

/// The row of a link listed in the placed page `page`: one line, whatever the number of its placements there.
fn file_in(value: &Value, page: ItemId, lang: &str) -> Option<Row> {
    let mut row = row_of(value, lang)?;
    row.key = in_page(row.key, page);
    row.children.clear();
    Some(row)
}

/// When the content was last taken from its parent, in milliseconds since 1970; a link of an older build doesn't say.
fn updated_at(value: &Value) -> Option<i64> {
    value["updatedAt"].as_i64().filter(|at| *at > 0).map(|at| at.saturating_mul(1000))
}

/// The parts of linked content by the ids the engine gives them, with their names (i18n keys).
pub(crate) const PARTS: [(&str, &str); 5] = [
    ("appearance", "Appearance"),
    ("sizeShape", "Size and Shape"),
    ("interactivity", "Interactivity"),
    ("frameContent", "Frame Content"),
    ("others", "Others"),
];

fn part_name(id: &str, lang: &str) -> String {
    let name = PARTS.iter().find(|(part, _)| *part == id).map_or("Text", |(_, name)| name);
    tr_context(lang, name, "links").to_owned()
}

/// "Warns before overwriting; preserves Appearance, Others".
fn options_text(options: &Value, story: bool, lang: &str) -> String {
    let on = |key: &str| options[key] == true;
    let kept: Vec<String> =
        PARTS.iter().filter(|(part, _)| !story && options["preserve"][*part] == true).map(|(part, _)| part_name(part, lang)).collect();
    let mut said = vec![tr(lang, if on("warnOnOverwrite") { "Warns before overwriting" } else { "Overwrites without asking" }).to_owned()];
    if !kept.is_empty() {
        said.push(tr(lang, "preserves {parts}").replace("{parts}", &kept.join(", ")));
    }
    let more = [
        ("updateOnSave", "updates when saving"),
        ("removeForcedLineBreaks", "removes forced line breaks"),
        ("customStyleMapping", "custom style mapping"),
    ];
    said.extend(more.into_iter().filter(|(key, _)| on(key)).map(|(_, text)| tr(lang, text).to_owned()));
    said.join("; ")
}

/// What Link Info shows for a row that is no link to a file.
pub(in crate::panels::properties::links) fn groups(value: &Value, key: LinkKey, lang: &str) -> Vec<MetadataGroup> {
    let row = |name: &str, value: String| {
        let value = if value.is_empty() { NO_VALUE.to_owned() } else { value };
        MetadataRow::new(tr_context(lang, name, "links"), value)
    };
    let status = LinkStatus::of(value);
    let mut rows = vec![
        row("Name", text(&value["name"])),
        row("Type", tr(lang, value["type"].as_str().unwrap_or_default()).to_owned()),
        row("Status", tr(lang, status.words()).to_owned()),
    ];
    let mut last_known = false;
    if matches!(key, LinkKey::Page(_)) {
        last_known = status == LinkStatus::Missing;
        rows.push(row("Path", text(&value["path"])));
        rows.push(row("Document Page", value["documentPage"].as_u64().map(|page| page.to_string()).unwrap_or_default()));
        rows.push(row("Page", text(&value["page"])));
    } else {
        let story = matches!(key, LinkKey::LinkedStory(_));
        last_known |= value["lastKnown"] == true && status != LinkStatus::Checking;
        if let Some(reason) = value["reason"].as_str() {
            rows.push(row("Reason", tr(lang, reason).to_owned()));
        }
        let parent = &value["parent"];
        let document = parent["document"].as_str().map_or_else(|| tr(lang, "This document").to_owned(), str::to_owned);
        let label = text(&parent["label"]);
        let object = if parent["object"]["story"].is_u64() { tr(lang, "Story: {text}").replace("{text}", &label) } else { label };
        let page = parent["page"].as_str().map(|page| tr(lang, "Page {n}").replace("{n}", page));
        rows.push(row("Parent", [document, object].into_iter().chain(page).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")));
        if parent["documentId"].is_string() {
            rows.push(row("Parent File", text(&parent["path"])));
        }
        rows.push(row("Page", text(&value["page"])));
        rows.push(row("Last Updated", updated_at(value).map(time_text).unwrap_or_default()));
        let edits: Vec<String> =
            value["localEdits"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|id| part_name(id, lang)).collect();
        rows.push(row("Local Edits", if edits.is_empty() { tr(lang, "None").to_owned() } else { edits.join(", ") }));
        rows.push(row("Options", options_text(&value["options"], story, lang)));
    }
    let title = tr(lang, "Link");
    let title = if last_known { tr(lang, "{title} (Last known)").replace("{title}", title) } else { title.to_owned() };
    vec![MetadataGroup::new(title, rows)]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use craft_behavior::DisplayOrder as _;
    use designcraft_doc::AssetId;
    use serde_json::json;

    use super::super::Model;
    use super::*;

    fn linked(id: &str, status: &str, edits: &[&str]) -> Value {
        json!({"contentLink": true, "story": 7, "frames": [70, 71], "type": id, "name": "Original", "status": status, "localEdits": edits, "page": "2", "pageIndex": 1,
            "layer": "Art", "updatedAt": 1_700_000_000, "options": {"warnOnOverwrite": true, "preserve": {"appearance": true}},
            "parent": {"document": "a.designcraft", "documentId": "ab", "path": "/job/a.designcraft", "object": {"story": 3}, "label": "Original", "page": "1"}, "lastKnown": false})
    }

    /// A graphic listed in a placed page and on its own is two rows, each selectable; what they say of its uses differs.
    #[test]
    fn a_placed_page_lists_its_links_beside_the_files_own_rows() {
        let used = |id: u64| json!({"id": id, "name": "", "page": "1", "pageIndex": 0});
        let file = |uses: Vec<Value>| json!({"asset": 1, "name": "a.png", "path": "/job/a.png", "status": "ok", "uses": uses});
        let page = json!({"placedPage": true, "item": 5, "name": "b.indd", "path": "/job/b.indd", "documentPage": 3, "status": "missing", "type": "Placed Page",
            "page": "1", "pageIndex": 0, "children": [file(vec![used(51), used(52)])]});
        let values = Arc::new(vec![file(vec![used(11), used(51), used(52)]), page, linked("Linked Story", "ok", &[])]);
        let model = Model::new(&values, None, "");
        let (group, inside) = (LinkKey::Page(ItemId(5)), LinkKey::PageAsset(ItemId(5), AssetId(1)));
        let lines = model.lines(&HashSet::from([group]), 34.0);
        let keys: Vec<LinkKey> = (0..lines.len()).map(|at| lines.key(at)).collect();
        assert_eq!(keys, [LinkKey::Asset(AssetId(1)), group, inside, LinkKey::LinkedStory(StoryId(7))]);
        let uses = |key: LinkKey| model.value(key).unwrap()["uses"].as_array().unwrap().len();
        assert_eq!((uses(LinkKey::Asset(AssetId(1))), uses(inside)), (3, 2));
        assert_eq!((model.content_showing(ItemId(71)), model.content_showing(ItemId(5))), (Some(LinkKey::LinkedStory(StoryId(7))), Some(group)));
        assert_eq!(model.row_showing(ItemId(71)), None, "a linked story is no file");
        assert!(model.summary("").contains("1 missing"));
    }

    #[test]
    fn local_edits_show_only_while_the_parent_is_unchanged() {
        let status = |status: &str, edits: &[&str]| LinkStatus::of(&linked("Linked Story", status, edits)).words();
        assert_eq!(status("ok", &["text"]), "Text Modified");
        assert_eq!(status("modified", &["text"]), "Modified");
        assert_eq!(status("missing", &["text"]), "Missing Parent");
        let shown = groups(&linked("Linked Story", "modified", &["text"]), LinkKey::LinkedStory(StoryId(7)), "");
        let field = |name: &str| shown[0].rows.iter().find(|row| row.name == name).map(|row| row.value.as_str()).unwrap_or_default();
        assert_eq!(field("Local Edits"), "Text", "Link Info says so whatever the status is");
        assert_eq!(field("Parent"), "a.designcraft, Story: Original, Page 1");
        assert_eq!(field("Options"), "Warns before overwriting", "a story keeps no parts");
    }
}
