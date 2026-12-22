//! The Swatches panel with no document open: it lists and edits the swatches new documents start with.

use std::sync::Arc;

use designcraft_color::Swatch;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, Styles, SwatchList, SwatchOrder};
use serde_json::{Value, json};

use super::menu::{Act, execute, say, select, select_made};
use super::rows::{RowKey, swatch_names};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;
pub(super) use crate::list_select::NO_DOCUMENT;

/// What the panel lists: the active document, or with none open a document that holds the default swatches.
pub(crate) fn shown(app: &DesignApp) -> (Arc<Document>, DocKey) {
    if let Some(st) = app.session.active() {
        return (st.doc.clone(), (st.uid, st.identity_epoch));
    }
    let swatches = app.session.prefs.new_document_swatches();
    let mut held = app.default_swatches_doc.borrow_mut();
    let doc = match held.as_ref().filter(|doc| doc.swatches == swatches) {
        Some(doc) => doc.clone(),
        None => {
            let mut doc = Document::new(&NewDocument::default());
            doc.swatches = swatches;
            held.insert(Arc::new(doc)).clone()
        }
    };
    (doc, NO_DOCUMENT)
}

/// Changes the default swatches with `f`. A refusal goes to the status line and the live region.
fn edit<T>(app: &mut DesignApp, f: impl FnOnce(&mut SwatchList<'_>) -> Result<T, String>) -> Option<T> {
    let before = app.session.prefs.new_document_swatches();
    let (mut swatches, mut groups) = (before.clone(), Vec::new());
    let done = f(&mut SwatchList { swatches: &mut swatches, groups: &mut groups, mixed_groups: &mut Vec::new() })
        .map_err(|e| app.status_announced(e))
        .ok()?;
    if swatches != before {
        execute(app, "swatch.setDefaults", json!({ "swatches": swatches }))?;
    }
    Some(done)
}

/// Runs `swatch.create` or `swatch.options` on what the panel lists: the active document, or with none open the default
/// swatches.
pub(crate) fn run_on_shown(app: &mut DesignApp, id: &str, params: Value) -> Result<Value, String> {
    if app.session.active().is_some() {
        return app.run(id, params);
    }
    let mut doc = (*shown(app).0).clone();
    let done = designcraft_engine::cmd::edit_swatches(&mut doc, id, &params).map_err(|e| e.to_string())?;
    app.run("swatch.setDefaults", json!({ "swatches": doc.swatches }))?;
    Ok(done)
}

/// Does what `act` asks for to the default swatches. What needs a document does nothing.
pub(super) fn run(app: &mut DesignApp, act: Act) {
    match act {
        Act::Run(id @ ("swatches.view" | "swatch.setDefaults" | "app.newColorSwatchDialog" | "app.swatchOptionsDialog"), params) => {
            execute(app, id, params);
        }
        Act::New(_) => {
            let made = edit(app, |list| {
                let w = Swatch::cmyk(0.0, 0.5, 1.0, 0.0);
                let name = Styles::unique_name(|n| list.swatches.iter().any(|w| w.name == n), &w.name);
                list.swatches.push(Swatch { name: name.clone(), ..w });
                Ok(name)
            });
            select(app, made.as_deref());
        }
        Act::Duplicate { names, spot } => {
            if let Some(made) = edit(app, |list| list.duplicate(&names, spot)) {
                select_made(app, &made);
            }
        }
        Act::Delete(names) => {
            edit(app, |list| {
                if list.swatches.iter().any(|w| w.locked && names.contains(&w.name)) {
                    return Err("special swatches can't be deleted".into());
                }
                list.remove(&names);
                Ok(())
            });
        }
        Act::Merge(names) => {
            let merged = edit(app, |list| {
                let merge = list.plan_merge(&names, None)?;
                list.merge(&merge);
                Ok(merge.into)
            });
            if merged.is_some() {
                select(app, merged.as_deref());
            }
        }
        Act::Sort { by, only } => {
            let by = if by == "value" { SwatchOrder::Value } else { SwatchOrder::Name };
            if edit(app, |list| Ok(list.sort(by, only.as_deref()))) == Some(0) {
                say(app, "Swatches already in order.");
            }
        }
        Act::Move { keys, to } => {
            edit(app, |list| list.move_to(&swatch_names(&keys), None, to.before.as_deref()));
        }
        _ => {}
    }
}

/// Renames the default swatch `name`; its tints and the gradient stops on it follow.
pub(super) fn rename(app: &mut DesignApp, name: &str, to: &str) {
    let taken = tr(&app.ui.language, "A swatch named {name} exists").replace("{name}", &crate::rtl::isolate(to));
    let renamed = edit(app, |list| {
        if list.swatches.iter().any(|w| w.name == to) {
            return Err(taken);
        }
        for w in list.swatches.iter_mut() {
            w.map_references(&mut |v| {
                if v == name {
                    *v = to.to_owned();
                }
            });
            if w.name == name {
                w.name = to.to_owned();
                w.named = true;
            }
        }
        Ok(())
    });
    if renamed.is_some() {
        let row = |name: &str| RowKey::Swatch { group: None, name: name.to_owned() };
        app.ui.lists.swatches.of(NO_DOCUMENT).rename(&row(name), row(to));
    }
}

/// The panel menu's Reset Default Swatches.
pub(super) fn reset() -> Act {
    Act::Run("swatch.setDefaults", json!({ "swatches": Value::Null }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::swatches::rows::Landing;

    /// With no document open the panel's actions change what the next new document starts with, keep a
    /// tint's base through a rename, and leave its special swatches alone.
    #[test]
    fn actions_with_no_document_change_what_new_documents_start_with() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        let names = |app: &DesignApp| shown(app).0.swatches.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
        let factory = names(&app);
        let own = factory[shown(&app).0.swatches.iter().take_while(|w| w.locked).count()..].to_vec();
        run(&mut app, Act::Duplicate { names: vec![own[0].clone()], spot: false });
        let copy = names(&app).into_iter().find(|n| !factory.contains(n)).unwrap();
        rename(&mut app, &copy, "House Blue");
        rename(&mut app, "House Blue", &own[1]);
        run(&mut app, Act::Delete(vec![own[2].clone()]));
        run(&mut app, Act::Delete(vec![factory[0].clone()]));
        let row = |name: &str| RowKey::Swatch { group: None, name: name.to_owned() };
        run(&mut app, Act::Move { keys: vec![row("House Blue")], to: Landing { before: None, group: None } });

        let mut expected = factory.clone();
        expected.retain(|n| *n != own[2]);
        expected.push("House Blue".into());
        assert_eq!(names(&app), expected, "the refused rename and delete changed nothing");
        app.run("file.new", json!({})).unwrap();
        assert_eq!(names(&app), expected, "the new document's own list");

        app.run("file.close", json!({})).unwrap();
        run(&mut app, reset());
        assert_eq!(names(&app), factory);
    }
}
