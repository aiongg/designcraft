//! `ui.inspect`'s `linksPanel`: the Links panel as it stands, also while it is hidden.

use std::collections::HashSet;
use std::sync::Arc;

use craft_behavior::DisplayOrder as _;
use designcraft_engine::DocState;
use serde_json::{Value, json};

use super::columns::{self, Column};
use super::rows::Model;
use crate::DesignApp;

/// The `links.list` rows of `st` with the statuses last found, looking at no file: a request must not wait for a disk or
/// a network share.
fn values(app: &DesignApp, st: &DocState) -> Arc<Vec<Value>> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(rows) = app.links_worker.shown_rows(crate::links_worker::Key::new(st.uid, &st.doc, st.path.as_deref())) {
        return rows;
    }
    let document = st.path.as_deref().map(std::path::Path::new);
    Arc::new(designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, document))
}

/// The rows as the list shows them, closed groups closed, with the selection, the shown columns and the options. Without
/// a document there are no rows and nothing is selected.
pub(crate) fn report(app: &DesignApp) -> Value {
    let (mut rows, mut selected, mut sorted) = (Vec::new(), Vec::new(), None);
    if let Some(st) = app.session.active() {
        let view = app.ui.links_views.get((st.uid, st.identity_epoch));
        let sort = view.and_then(|view| view.sort.as_ref());
        let rows_of = crate::content_links::known_with_content(app, &values(app, st));
        let model = Model::new(&rows_of, sort, &app.ui.language);
        let none = HashSet::new();
        let lines = model.lines(view.map_or(&none, |view| &view.open), app.ui.links_row_size.height());
        for line in (0..lines.len()).filter_map(|at| lines.get(at)) {
            let mut row = json!({
                "key": line.row.key.report(),
                "name": line.row.name,
                "status": line.row.status.as_ref().map(|(status, _)| status.id()),
                "depth": line.depth,
            });
            if !line.row.children.is_empty() {
                row["open"] = json!(line.open);
            }
            rows.push(row);
        }
        selected = app.ui.lists.selected_links(st);
        sorted = sort.and_then(|sort| Some(json!({"column": Column::of(&sort.key)?.id(), "descending": sort.descending})));
    }
    json!({
        "rows": rows,
        "selected": selected,
        "columns": columns::shown(&columns::layout(app.ui.links_columns.as_ref())),
        "sort": sorted,
        "rowSize": app.ui.links_row_size.id(),
        "infoShown": app.ui.links_info_shown,
    })
}
