//! Colour labels of pages and parents in the Pages panel.

use std::sync::Arc;

use designcraft_doc::PageLabel;

use super::super::parents::parents_param;
use super::super::{CommandSpec, LAYER_COLORS, Result, Value, bad, cmd, has_doc, json};
use super::{distinct_pages, page_indices};

const ID: &str = "layout.pages.colorLabel";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "layout.pages.colorLabel",
        "Color Label",
        ["Layout", "Pages"],
        None,
        "{pages?: [0-based page indices] | parent?: id|\"A-Parent\"|\"A\" | parents?: [id|\"A-Parent\"|\"A\"] (one of the three), color: \"none\" | \"parent\" (pages only: the label of the page's parent) | Light Blue|Red|Green|Blue|Yellow|Magenta|Cyan|Gray|Black|Orange|Dark Green|Teal|Tan|Brown|Violet|Gold} → {labelled} — the colour label the Pages panel shows under a page; a parent's label shows on every page based on it that has none of its own",
        has_doc,
        |s, p| {
            let label = label_param(p)?;
            let doc = &s.doc()?.doc;
            let parents = parents_param(ID, doc, p)?;
            match (p.get("pages").is_some_and(|v| !v.is_null()), &parents) {
                (true, Some(_)) => return Err(bad(ID, "give pages or parent, not both")),
                (false, None) => return Err(bad(ID, "give pages or parent")),
                _ => {}
            }
            if let Some(parents) = parents {
                let Some(label) = label else { return Err(bad(ID, "a parent page has no parent colour")) };
                let own = Some(label).filter(|l| *l != PageLabel::None);
                return s.edit(|d, _| {
                    for id in &parents {
                        let at = d.parent_index(*id).ok_or_else(|| bad(ID, "no such parent"))?;
                        if let Some(info) = d.parents.get_mut(at).and_then(|sp| Arc::make_mut(sp).parent.as_mut()) {
                            info.color_label.clone_from(&own);
                        }
                    }
                    Ok(json!({"labelled": parents.len()}))
                });
            }
            let pages = page_indices(ID, doc.page_count(), p)?;
            if pages.is_empty() {
                return Err(bad(ID, "pages names no page"));
            }
            s.edit(|d, _| {
                for abs in &pages {
                    let Some((si, pi)) = d.page_loc(*abs) else { continue };
                    if let Some(pg) = d.spreads.get_mut(si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(pi)) {
                        pg.color_label.clone_from(&label);
                    }
                }
                Ok(json!({"labelled": distinct_pages(&pages)}))
            })
        }
    )]
}

/// The label `color` asks for; `None` is the parent's.
fn label_param(p: &Value) -> Result<Option<PageLabel>> {
    let c = p.get("color").and_then(Value::as_str).ok_or_else(|| bad(ID, "`color` is a colour name, \"none\" or \"parent\""))?;
    if c.eq_ignore_ascii_case("parent") {
        return Ok(None);
    }
    PageLabel::named(c).map(Some).ok_or_else(|| {
        let shown: String = c.chars().take(40).collect();
        let names: Vec<&str> = LAYER_COLORS.iter().map(|(n, _)| *n).collect();
        bad(ID, format!("unknown colour \"{shown}\"; use one of: {}, none, parent", names.join(", ")))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::Session;

    /// Each page's shown label and where it comes from, as `document.inspect` reports them.
    fn shown(s: &mut Session) -> Vec<(Value, Value)> {
        let r = s.execute("document.inspect", &json!({})).unwrap();
        let pages = r["spreads"].as_array().unwrap().iter().flat_map(|sp| sp["pages"].as_array().unwrap());
        pages.map(|p| (p["colorLabel"].clone(), p["colorLabelFrom"].clone())).collect()
    }

    #[test]
    fn a_label_is_one_undo_step_and_undo_restores_an_explicit_none() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 4})).unwrap();
        let parent = s.doc().unwrap().doc.page(0).unwrap().parent.unwrap().0;
        s.execute("layout.pages.colorLabel", &json!({"parent": parent, "color": "Green"})).unwrap();
        s.execute("layout.pages.colorLabel", &json!({"pages": [1], "color": "none"})).unwrap();
        s.execute("layout.pages.colorLabel", &json!({"pages": [2, 3], "color": "red"})).unwrap();
        let before = shown(&mut s);
        let (own, inherited) = (json!("own"), json!("parent"));
        let label = |c: &str, from: &Value| (json!(c), from.clone());
        assert_eq!(before, [label("Green", &inherited), label("none", &own), label("Red", &own), label("Red", &own)]);
        s.execute("layout.pages.colorLabel", &json!({"pages": [1, 2, 3], "color": "parent"})).unwrap();
        assert!(shown(&mut s).iter().all(|l| *l == label("Green", &inherited)));
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(shown(&mut s), before);
    }

    #[test]
    fn several_parents_are_labelled_in_one_step() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1})).unwrap();
        for prefix in ["B", "C", "D"] {
            s.execute("layout.parents.new", &json!({"prefix": prefix})).unwrap();
        }
        s.execute("layout.pages.colorLabel", &json!({"parent": "B", "color": "Red"})).unwrap();
        let labels = |s: &Session| -> Vec<Option<String>> {
            let parents = &s.doc().unwrap().doc.parents;
            parents.iter().map(|p| p.parent.as_ref().unwrap().color_label.as_ref().map(|l| l.name().to_owned())).collect()
        };
        let before = labels(&s);
        let c = s.doc().unwrap().doc.parents[2].id.0;
        let r = s.execute("layout.pages.colorLabel", &json!({"parents": ["B", c, "D-Parent"], "color": "Teal"})).unwrap();
        assert_eq!(r, json!({"labelled": 3}));
        assert_eq!(labels(&s), [None, Some("Teal"), Some("Teal"), Some("Teal")].map(|l| l.map(str::to_owned)));
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(labels(&s), before, "one step");
    }

    #[test]
    fn a_refused_label_changes_neither_the_document_nor_the_undo_stack() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2})).unwrap();
        let parent = s.doc().unwrap().doc.parents[0].id.0;
        let state = |s: &Session| (s.doc().unwrap().revision, s.doc().unwrap().history.undo.len());
        let before = state(&s);
        for (params, why) in [
            (json!({"parent": parent, "color": "parent"}), "no parent colour"),
            (json!({"pages": [0], "color": "Mauve"}), "Light Blue"),
            (json!({"pages": [0], "parent": parent, "color": "Red"}), "not both"),
            (json!({"pages": [0], "parents": [parent], "color": "Red"}), "not both"),
            (json!({"parents": [parent, 9999], "color": "Red"}), "no parent with id 9999"),
            (json!({"parents": [], "color": "Red"}), "names no parent"),
            (json!({"pages": [0, 7], "color": "Red"}), "no page 7"),
            (json!({"pages": [], "color": "Red"}), "no page"),
            (json!({"color": "Red"}), "give pages or parent"),
            (json!({"pages": [0]}), "color"),
        ] {
            let e = s.execute("layout.pages.colorLabel", &params).unwrap_err().to_string();
            assert!(e.contains(why), "{params}: {e}");
            assert_eq!(state(&s), before, "{params}");
        }
    }
}
