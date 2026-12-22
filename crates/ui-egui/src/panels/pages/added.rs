//! Adding and duplicating a page from the panel, the menus and the shortcut: which page is meant, and what follows a new
//! page. It is selected, it is the target, and the live region names it.

use designcraft_doc::{Document, PageId};
use serde_json::{Value, json};

use super::moved::target;
use super::selection::{explicit_selection, select_pages, select_parent};
use crate::DesignApp;

/// The page Add Page follows and Insert Pages opens on: the last page selected in the panel, else the current page. None
/// while parents are edited and no page is selected.
pub(crate) fn active_page(app: &DesignApp) -> Option<usize> {
    let doc = &app.session.active()?.doc;
    let picked = explicit_selection(app, doc).and_then(|pages| pages.last().copied());
    picked.or_else(|| crate::canvas::current_page(app))
}

/// Adds one page after page `after`.
pub(crate) fn add_page(app: &mut DesignApp, after: usize) {
    let _ = app.run("layout.pages.add", json!({"page": after}));
}

/// Why Duplicate Page can't run on several pages.
pub(super) const ONE_PAGE: &str = "Select one page, or use Duplicate Spread";

/// The pages a page command of the menus acts on: the selected ones, else the current page.
pub(crate) fn chosen_pages(app: &DesignApp) -> Vec<usize> {
    let picked = app.session.active().and_then(|st| explicit_selection(app, &st.doc)).filter(|pages| !pages.is_empty());
    picked.unwrap_or_else(|| crate::canvas::current_page(app).into_iter().collect())
}

/// Duplicate Page where no page is named (Quick Apply, a shortcut).
pub(crate) fn duplicate_page(app: &mut DesignApp) {
    let pages = chosen_pages(app);
    if let [page] = pages.as_slice() {
        let _ = app.run("layout.pages.duplicatePage", json!({"page": page}));
    } else {
        let why = crate::i18n::tr(&app.ui.language, ONE_PAGE).to_owned();
        app.status_announced(why);
    }
}

/// Settles the panel after command `id`, which gave `done`, when it is one that adds a page.
pub(crate) fn settle_added(app: &mut DesignApp, id: &str, done: &Value) {
    if !matches!(id, "layout.pages.add" | "layout.pages.addAtEnd" | "layout.pages.duplicatePage") {
        return;
    }
    let Some(page) = done.get("page").and_then(Value::as_u64).and_then(|page| usize::try_from(page).ok()) else { return };
    let Some(doc) = app.session.active().map(|st| st.doc.clone()) else { return };
    let Some(new) = doc.page(page).map(|page| page.id) else { return };
    settle_new(app, &doc, vec![new]);
    let text = crate::i18n::tr(&app.ui.language, "Added page {label}").replace("{label}", &app.session.page_label(page));
    app.status_announced(text);
}

/// Selects the pages `new` of the active document `doc` and targets the first.
pub(super) fn settle_new(app: &mut DesignApp, doc: &Document, new: Vec<PageId>) {
    let Some(first) = new.first().copied() else { return };
    select_parent(app, None);
    select_pages(app, new);
    target(app, doc, first);
}
