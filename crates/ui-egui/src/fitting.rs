//! Object › Fitting in the window: which of its commands the selection takes, and what they say in the status line.

use designcraft_doc::{Graphic, Item};
use designcraft_geom::Rect;
use serde_json::Value;

use crate::DesignApp;
use crate::i18n::tr;

const FIT: &str = "object.fit";
pub(crate) const OPTIONS: &str = "object.fittingOptions";
const CLEAR: &str = "object.clearFittingOptions";

// ---------------------------------------------------------------------------------------------------------------------
// The selection

/// The objects the fitting commands act on: the selected anchored object, else the selected objects.
pub(crate) fn selected(app: &DesignApp) -> Vec<&Item> {
    let Some(st) = app.session.active() else { return Vec::new() };
    match st.selection.anchored {
        Some(anchor) => anchor.object(&st.doc).map(|object| &object.item).into_iter().collect(),
        None => st.selection.items.iter().filter_map(|id| st.doc.item(*id)).collect(),
    }
}

/// Whether `it` is a graphic frame that can be changed.
fn takes_fitting(app: &DesignApp, it: &Item) -> bool {
    let layer_locked = app.session.active().and_then(|st| st.doc.layer(it.layer)).is_some_and(|layer| layer.locked);
    it.graphic().is_some() && !it.locked && !layer_locked
}

/// The selected graphics that can be fitted, each with its frame's inner rectangle.
pub(crate) fn graphics(app: &DesignApp) -> Vec<(&Graphic, Rect)> {
    let items = selected(app).into_iter().filter(|it| takes_fitting(app, it));
    items.filter_map(|it| Some((it.graphic()?, it.inner_bounds()))).collect()
}

/// Whether the menus offer `id`, a command of Object › Fitting or the setting of Object › Display Performance; `None`
/// for any other.
pub(crate) fn menu_enabled(app: &DesignApp, id: &str) -> Option<bool> {
    let engine = |id: &str| designcraft_engine::find_command(id).is_some_and(|c| (c.enabled)(&app.session).is_ok());
    Some(match id {
        // The dialog opens on the first selected object.
        "app.fittingOptions" => engine(OPTIONS) && selected(app).first().is_some_and(|it| takes_fitting(app, it)),
        "fit.frameToContent" => engine(FIT),
        CLEAR | "object.displayQuality" => engine(id) && !graphics(app).is_empty(),
        _ if id.starts_with("fit.") => engine(FIT) && !graphics(app).is_empty(),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// The status line

/// Whether the refusal of `id` is announced: its commands run from menus and keys, away from the status line.
pub(crate) fn announces_refusal(id: &str) -> bool {
    matches!(id, FIT | OPTIONS | CLEAR)
}

/// What the status line says about the `result` of command `id`, which did less than it was asked to: frames it left
/// out, a picture Content-Aware Fit couldn't look at, a selection with nowhere to go.
pub(crate) fn notice(lang: &str, id: &str, result: &Value) -> Option<String> {
    if matches!(id, "select.container" | "select.content") {
        return result.get("reason").and_then(Value::as_str).map(|why| tr(lang, why).to_owned());
    }
    if !matches!(id, FIT | OPTIONS | CLEAR | "object.displayQuality") {
        return None;
    }
    let mut parts = Vec::new();
    if result.get("contentAware").and_then(Value::as_bool) == Some(false) {
        let why = result.get("reason").and_then(Value::as_str).unwrap_or_default();
        parts.push(tr(lang, "Content-Aware Fit used Fill Frame Proportionally: {reason}").replace("{reason}", tr(lang, why)));
    }
    let skipped = result.get("skipped").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if !skipped.is_empty() {
        let mut reasons: Vec<&str> = Vec::new();
        for why in skipped.iter().filter_map(|row| row.get("reason")?.as_str()) {
            let why = tr(lang, why);
            if !reasons.contains(&why) {
                reasons.push(why);
            }
        }
        let text = tr(lang, "Frames left as they are: {n} ({reasons})");
        parts.push(text.replace("{n}", &skipped.len().to_string()).replace("{reasons}", &reasons.join(", ")));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_status_line_counts_what_was_left_out_and_says_why() {
        let row = |why: &str| json!({"id": 1, "reason": why});
        let text = notice("", FIT, &json!({"changed": 1, "skipped": [row("locked"), row("no graphic"), row("locked")]})).unwrap();
        assert!(text.contains('3') && text.contains("locked, no graphic") && text.matches("locked").count() == 1, "{text}");
        let text = notice("", FIT, &json!({"changed": 1, "skipped": [], "contentAware": false, "reason": "vector"})).unwrap();
        assert!(text.ends_with("vector"), "{text}");
        assert_eq!(notice("", FIT, &json!({"changed": 1, "skipped": [], "contentAware": true})), None);
    }
}
