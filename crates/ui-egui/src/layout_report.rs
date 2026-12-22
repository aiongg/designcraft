//! What a command that moved the objects of its pages did, as a sentence: the `adjusted` counts of its result for a layout
//! adjustment and the `adapted` counts for liquid page rules, on the status line and in the polite live region.

use crate::DesignApp;
use crate::i18n::tr;
use serde_json::Value;

/// Said of a page over 200 in on a side.
pub(crate) const LARGE_PAGE: &str = "A page over 200 in on a side may not print or export.";

/// `one` for a single object and `many` for any other number, with `{n}` filled in.
fn counted(lang: &str, n: u64, one: &str, many: &str) -> String {
    tr(lang, if n == 1 { one } else { many }).replace("{n}", &n.to_string())
}

fn count(counts: &Value, key: &str) -> u64 {
    counts.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// What changed by `counts`, leaving out what did not: "12 objects moved, 3 resized". Empty when nothing did.
fn changes(lang: &str, counts: &Value) -> String {
    let count = |key: &str| count(counts, key);
    let (moved, resized) = (count("moved"), count("resized"));
    let mut changes = Vec::new();
    if moved > 0 {
        changes.push(counted(lang, moved, "{n} object moved", "{n} objects moved"));
    }
    if resized > 0 {
        // After the moved objects the number alone is enough.
        changes.push(if moved > 0 {
            tr(lang, "{n} resized").replace("{n}", &resized.to_string())
        } else {
            counted(lang, resized, "{n} object resized", "{n} objects resized")
        });
    }
    for (key, one, many) in [
        ("scaledText", "text scaled in {n} story", "text scaled in {n} stories"),
        ("guidesMoved", "{n} guide moved", "{n} guides moved"),
        ("pasteboardCleared", "{n} pasteboard object moved clear of the pages", "{n} pasteboard objects moved clear of the pages"),
    ] {
        let n = count(key);
        if n > 0 {
            changes.push(counted(lang, n, one, many));
        }
    }
    changes.join(", ")
}

/// The sentence for the `adapted` counts of a command's result.
pub(crate) fn rules_sentence(lang: &str, adapted: &Value) -> String {
    let changes = changes(lang, adapted);
    if changes.is_empty() {
        return tr(lang, "Liquid rules applied: nothing needed to change.").to_owned();
    }
    let pages = count(adapted, "pages");
    counted(lang, pages, "Liquid rule applied to 1 page: {changes}.", "Liquid rules applied to {n} pages: {changes}.").replace("{changes}", &changes)
}

/// The sentence for the `adjusted` counts of a command's result: what changed, then the objects left alone when there are
/// any.
pub(crate) fn sentence(lang: &str, adjusted: &Value) -> String {
    let count = |key: &str| count(adjusted, key);
    let changes = changes(lang, adjusted);
    let done = if changes.is_empty() {
        tr(lang, "No objects needed adjusting.").to_owned()
    } else {
        tr(lang, "Layout adjusted: {changes}.").replace("{changes}", &changes)
    };
    let kept = match (count("keptLocked"), count("keptHidden")) {
        (0, 0) => return done,
        (locked, 0) => counted(lang, locked, "{n} locked object left alone.", "{n} locked objects left alone."),
        (0, hidden) => counted(lang, hidden, "{n} hidden object left alone.", "{n} hidden objects left alone."),
        (locked, hidden) => tr(lang, "{locked} locked and {hidden} hidden objects left alone.")
            .replace("{locked}", &locked.to_string())
            .replace("{hidden}", &hidden.to_string()),
    };
    format!("{done} {kept}")
}

/// The sentences for the result of `layout.createAlternate` on layout `source`: the layout made, what its page rules did
/// and what its reflow took out.
pub(crate) fn created_sentences(lang: &str, source: &str, result: &Value) -> String {
    let pages = count(result, "pages");
    let side = |k: usize| {
        let points = format!("{:.2}", result.get("size").and_then(|size| size.get(k)).and_then(Value::as_f64).unwrap_or(0.0));
        points.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let made = counted(
        lang,
        pages,
        "Alternate layout \"{name}\" created from \"{source}\": 1 page, {size}.",
        "Alternate layout \"{name}\" created from \"{source}\": {n} pages, {size}.",
    );
    let made = made
        .replace("{size}", &format!("{} × {} pt", side(0), side(1)))
        .replace("{source}", source)
        .replace("{name}", result.get("layout").and_then(Value::as_str).unwrap_or_default());
    let adapted = result.get("adapted").filter(|counts| counts.is_object()).map(|adapted| rules_sentence(lang, adapted));
    let reflowed = result.get("reflowed").and_then(|counts| reflow_sentence(lang, counts));
    [Some(made), adapted, reflowed].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// "Text reflow: 14 line breaks and 3 hyphens removed, 2 kerning values reset." `None` when nothing was there to take out.
fn reflow_sentence(lang: &str, counts: &Value) -> Option<String> {
    let named = |key: &str, one: &str, many: &str| Some(count(counts, key)).filter(|n| *n > 0).map(|n| counted(lang, n, one, many));
    let breaks = named("lineBreaks", "{n} line break", "{n} line breaks");
    let hyphens = named("hyphens", "{n} hyphen", "{n} hyphens");
    let removed = match (breaks, hyphens) {
        (Some(breaks), Some(hyphens)) => {
            Some(tr(lang, "{breaks} and {hyphens} removed").replace("{breaks}", &breaks).replace("{hyphens}", &hyphens))
        }
        (breaks, hyphens) => breaks.or(hyphens).map(|what| tr(lang, "{what} removed").replace("{what}", &what)),
    };
    let reset = named("kerning", "{n} kerning value reset", "{n} kerning values reset");
    let changes: Vec<String> = removed.into_iter().chain(reset).collect();
    (!changes.is_empty()).then(|| tr(lang, "Text reflow: {changes}.").replace("{changes}", &changes.join(", ")))
}

impl DesignApp {
    /// Says what an adjustment and page rules did in the command whose result is `result`, if either ran, and that it
    /// made a page over 200 in on a side.
    pub(crate) fn layout_adjusted_notice(&mut self, result: &Value) {
        let lang = &self.ui.language;
        let counts = |key: &str| result.get(key).filter(|counts| counts.is_object());
        let adjusted = counts("adjusted").map(|adjusted| sentence(lang, adjusted));
        let adapted = counts("adapted").map(|adapted| rules_sentence(lang, adapted));
        let warnings = result.get("warnings").and_then(Value::as_array);
        let large = warnings.is_some_and(|w| w.iter().any(|code| code == "pageSizeOver200in")).then(|| tr(lang, LARGE_PAGE).to_string());
        let said: Vec<String> = adjusted.into_iter().chain(adapted).chain(large).collect();
        if !said.is_empty() {
            self.status_announced(said.join(" "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::table_layout_kit as kit;
    use serde_json::json;

    #[test]
    fn the_sentence_names_what_changed_and_what_was_left_alone() {
        for (adjusted, want) in [
            (
                json!({"pages": 2, "moved": 12, "resized": 3, "guidesMoved": 2, "keptLocked": 4, "keptHidden": 1}),
                "Layout adjusted: 12 objects moved, 3 resized, 2 guides moved. 4 locked and 1 hidden objects left alone.",
            ),
            (
                json!({"pages": 1, "moved": 1, "guidesMoved": 1, "keptHidden": 1}),
                "Layout adjusted: 1 object moved, 1 guide moved. 1 hidden object left alone.",
            ),
            (json!({"pages": 1, "moved": 0, "resized": 1}), "Layout adjusted: 1 object resized."),
            (json!({"pages": 1, "moved": 0, "resized": 0, "keptLocked": 2}), "No objects needed adjusting. 2 locked objects left alone."),
            (json!({"pages": 3}), "No objects needed adjusting."),
        ] {
            assert_eq!(sentence("en", &adjusted), want, "{adjusted}");
        }
    }

    #[test]
    fn page_rules_have_a_sentence_of_their_own() {
        for (adapted, want) in [
            (
                json!({"pages": 2, "moved": 12, "resized": 3, "guidesMoved": 2}),
                "Liquid rules applied to 2 pages: 12 objects moved, 3 resized, 2 guides moved.",
            ),
            (json!({"pages": 1, "moved": 0, "resized": 1, "guidesMoved": 0}), "Liquid rule applied to 1 page: 1 object resized."),
            (json!({"pages": 1, "moved": 0, "resized": 0, "guidesMoved": 0}), "Liquid rules applied: nothing needed to change."),
        ] {
            assert_eq!(rules_sentence("en", &adapted), want, "{adapted}");
        }
    }

    #[test]
    fn a_new_layout_is_named_with_its_size_and_what_changed_in_it() {
        let made = "Alternate layout \"Tablet H\" created from \"Print\": ";
        for (more, want) in [
            (json!({"pages": 3}), "3 pages, 1024 × 768.5 pt."),
            (json!({"pages": 1, "reflowed": {"lineBreaks": 0, "hyphens": 0, "kerning": 0}}), "1 page, 1024 × 768.5 pt."),
            (
                json!({"pages": 1, "reflowed": {"lineBreaks": 14, "hyphens": 3, "kerning": 2}, "adapted": {"pages": 1, "moved": 1}}),
                "1 page, 1024 × 768.5 pt. Liquid rule applied to 1 page: 1 object moved. \
                 Text reflow: 14 line breaks and 3 hyphens removed, 2 kerning values reset.",
            ),
            (json!({"pages": 1, "reflowed": {"lineBreaks": 1}}), "1 page, 1024 × 768.5 pt. Text reflow: 1 line break removed."),
            (
                json!({"pages": 1, "reflowed": {"hyphens": 2, "kerning": 1}}),
                "1 page, 1024 × 768.5 pt. Text reflow: 2 hyphens removed, 1 kerning value reset.",
            ),
            (json!({"pages": 1, "reflowed": {"kerning": 1}}), "1 page, 1024 × 768.5 pt. Text reflow: 1 kerning value reset."),
        ] {
            let mut result = json!({"layout": "Tablet H", "size": [1024.0, 768.5]});
            result.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            assert_eq!(created_sentences("en", "Print", &result), format!("{made}{want}"), "{more}");
        }
    }

    /// One page is adjusted and the other follows its rule: both are said.
    #[test]
    fn a_page_size_change_says_what_the_adjustment_and_the_rules_did() {
        let mut app = kit::app(2, false);
        for spread in [0, 1] {
            app.run("frame.create", json!({"spread": spread, "rect": [36, 36, 200, 200]})).unwrap();
        }
        app.run("liquid.pageRule", json!({"rule": "reCenter", "pages": [2]})).unwrap();
        app.run("layout.pageSize", json!({"pages": [1], "height": 700})).unwrap();
        assert_eq!(app.ui.status_announce, None, "neither ran");
        app.run("layout.pageSize", json!({"pages": [2], "height": 700})).unwrap();
        assert_eq!(app.ui.status, "Liquid rule applied to 1 page: 1 object moved.");
        app.run("layout.adjustment", json!({"enabled": true})).unwrap();
        app.run("layout.pageSize", json!({"pages": [1, 2], "width": 500})).unwrap();
        let said = &app.ui.status;
        assert!(said.starts_with("Layout adjusted: ") && said.ends_with(". Liquid rule applied to 1 page: 1 object moved."), "{said}");
        assert_eq!(app.ui.status_announce.as_ref(), Some(&app.ui.status));
    }

    /// Guards where the sentence is said: a command that adjusted the layout says it on the status line and aloud, and a
    /// live preview of the same command stays quiet.
    #[test]
    fn a_command_that_adjusts_says_so_and_its_preview_does_not() {
        let mut app = kit::app(1, false);
        app.run("frame.create", json!({"rect": [36, 36, 200, 200]})).unwrap();
        app.run("layout.adjustment", json!({"enabled": true})).unwrap();
        let margins = json!({"pages": [0], "margins": 72});
        app.run("edit.preview", json!({"label": "Margins", "command": "layout.marginsAndColumns", "params": margins})).unwrap();
        assert_eq!(app.ui.status_announce, None);
        app.run("edit.cancelPreview", json!({})).unwrap();
        app.run("layout.marginsAndColumns", margins).unwrap();
        assert!(!app.ui.status.is_empty());
        assert_eq!(app.ui.status_announce.as_ref(), Some(&app.ui.status));
    }
}
