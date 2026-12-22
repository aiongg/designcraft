//! What the status line says about linked content and the conveyor: what a command left undone, and what changed away from
//! the keyboard focus.

use serde_json::Value;

use crate::i18n::tr;

fn texts(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn joined(lang: &str, list: &Value) -> Option<String> {
    let notes: Vec<&str> = texts(list).into_iter().map(|note| tr(lang, note)).collect();
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// The line about the `result` of command `id`; `None` for a command that says nothing here.
pub(crate) fn notice(lang: &str, id: &str, result: &Value) -> Option<String> {
    let count = |key: &str| result[key].as_u64().unwrap_or_default().to_string();
    match id {
        "conveyor.load" => Some(match result["note"].as_str() {
            Some(note) => tr(lang, note).to_owned(),
            None => tr(lang, "Added {n}, skipped {m}").replace("{n}", &count("added")).replace("{m}", &count("skipped")),
        }),
        "conveyor.collect" => Some(tr(lang, "Items on the conveyor: {n}").replace("{n}", &count("count"))),
        "content.placeAndLink" if result["loaded"].is_u64() => Some(tr(lang, "Click or drag on a page to place the linked item").to_owned()),
        "conveyor.place" | "content.placeAndLink" => joined(lang, &result["warnings"]),
        "file.save" | "file.saveAs" => joined(lang, &result["linkWarnings"]),
        _ => None,
    }
}

/// The line about an update: `name` is the link's, for an update of one.
pub(crate) fn updated(lang: &str, name: Option<&str>, result: &Value) -> String {
    let mut parts = Vec::new();
    match (result["updated"].as_u64().unwrap_or_default(), name) {
        (0, _) => {}
        (1, Some(name)) => parts.push(tr(lang, "Updated {name}").replace("{name}", name)),
        (n, _) => parts.push(tr(lang, "Links updated: {n}").replace("{n}", &n.to_string())),
    }
    for skipped in result["skipped"].as_array().into_iter().flatten() {
        let (name, reason) = (skipped["name"].as_str().unwrap_or_default(), skipped["reason"].as_str().unwrap_or_default());
        parts.push(tr(lang, "{name} was not updated: {reason}").replace("{name}", name).replace("{reason}", tr(lang, reason)));
    }
    parts.extend(joined(lang, &result["warnings"]));
    if parts.is_empty() { tr(lang, "Nothing to update").to_owned() } else { parts.join("; ") }
}
