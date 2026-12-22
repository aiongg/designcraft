//! Copy Info: the paths of the selected links as text on the clipboard.

use std::sync::Arc;

use serde_json::{Value, json};

use super::LinkKey;
use super::rows::Model;
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;

const CMD: &str = "links.copyInfo";

/// `links.copyInfo {form}`: copies the path of each selected row, one a line, in the order the panel lists them.
pub(crate) fn copy_info(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let form = p
        .get("form")
        .and_then(Value::as_str)
        .filter(|form| matches!(*form, "full" | "platform" | "folder"))
        .ok_or_else(|| format!("{CMD}: `form` must be full, platform or folder"))?;
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch)).ok_or_else(|| format!("{CMD}: no document is open"))?;
    let mut paths: Vec<String> = Vec::new();
    let mut refused: Option<String> = None;
    for key in picked_in_order(app, doc) {
        let mut params = key.selector();
        params["form"] = json!(form);
        match app.session.execute("links.pathText", &params) {
            Ok(v) => paths.extend(v["text"].as_str().map(str::to_owned)),
            Err(e) => refused = refused.or_else(|| Some(e.to_string())),
        }
    }
    let count = paths.len();
    let text = paths.join("\n");
    let copied = if count == 0 {
        Err(refused.unwrap_or_else(|| tr(&app.ui.language, "Choose a link.").to_owned()))
    } else {
        app.copy_plain_text(text.clone())
    };
    if let Err(e) = copied {
        app.status_error("Copy Info", &e);
        return Err(e);
    }
    let status = tr(&app.ui.language, "Copied {n} path(s)").replace("{n}", &count.to_string());
    app.status_announced(status);
    Ok(json!({"copied": count, "text": text}))
}

/// The selected rows from top to bottom, those in closed groups too.
fn picked_in_order(app: &mut DesignApp, doc: DocKey) -> Vec<LinkKey> {
    let files = listed(app);
    let values = crate::content_links::known_with_content(app, &files);
    let sort = app.ui.links_views.get(doc).and_then(|view| view.sort.clone());
    let model = Model::new(&values, sort.as_ref(), &app.ui.language);
    // Linked objects and stories and placed pages have no path of a linked file.
    app.ui.lists.links.of(doc).keys_in(model.in_order()).into_iter().filter(|key| key.names_file()).collect()
}

/// The links as the panel lists them; before it was shown, as the document alone gives them. No file is asked.
#[cfg(not(target_arch = "wasm32"))]
fn listed(app: &DesignApp) -> Arc<Vec<Value>> {
    let Some(st) = app.session.active() else { return Arc::default() };
    let key = crate::links_worker::Key::new(st.uid, &st.doc, st.path.as_deref());
    if let Some(rows) = app.links_worker.shown_rows(key) {
        return rows;
    }
    let document = st.path.as_deref().map(std::path::Path::new);
    Arc::new(designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, document))
}

#[cfg(target_arch = "wasm32")]
fn listed(app: &mut DesignApp) -> Arc<Vec<Value>> {
    Arc::new(app.session.execute("links.list", &json!({})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default())
}
