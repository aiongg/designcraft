//! Pages dragged from the Pages panel onto another document's tab: they are copied into that document.

use std::sync::Arc;

use craft_ui_widgets::contract::{DropMark, DropOperation, DropTarget};
use craft_ui_widgets::runtime::drag::{self, DropZone};
use craft_ui_widgets::runtime::env::Label;
use designcraft_doc::PageId;
use egui::{Pos2, Rect, Ui};
use serde_json::{Value, json};

use super::PageDrag;
use super::added::settle_new;
use crate::DesignApp;
use crate::i18n::tr;

/// The tab strip while the pointer is on the tab of another document than the active one.
struct OtherTab {
    /// That document's uid.
    uid: u64,
    strip: Rect,
    /// What a drop does, for a screen reader.
    name: String,
}

impl DropTarget<PageDrag> for OtherTab {
    type Drop = Vec<usize>;

    fn accept(&self, payload: &PageDrag, _: Pos2, _: DropOperation) -> Option<Self::Drop> {
        match payload {
            PageDrag::Pages(pages) if !pages.is_empty() => Some(pages.clone()),
            _ => None,
        }
    }

    fn mark(&self, _: &Self::Drop) -> DropMark {
        DropMark::Into(self.strip)
    }

    fn mark_node(&self, _: &Self::Drop) -> Option<(Arc<str>, Label)> {
        Some(("pages_tab_drop".into(), self.name.clone().into()))
    }
}

/// Takes pages dropped on the document tabs in `strip`. `over` is the uid of the document whose tab is under the pointer.
pub(crate) fn take_pages_on_tabs(app: &mut DesignApp, ui: &Ui, strip: Rect, over: Option<u64>) {
    let active = app.session.active().map(|st| st.uid);
    let Some(uid) = over.filter(|uid| active.is_some_and(|active| active != *uid)) else { return };
    let Some(title) = app.session.documents().iter().find(|st| st.uid == uid).map(|st| st.title()) else { return };
    let name = tr(&app.ui.language, "Drop target: copy the pages to {title}").replace("{title}", &title);
    let target = OtherTab { uid, strip, name };
    let zone = DropZone::new(ui.layer_id(), strip);
    if let Some(pages) = drag::zone_target::<PageDrag, _>(ui, ui.scope_id().with("pages_tab_drop"), zone, &target) {
        copy_to(app, target.uid, &pages);
    }
}

/// Copies `pages` of the active document into the open document `uid`, after its current page, and shows them there. When
/// they can't be copied this document stays the active one.
fn copy_to(app: &mut DesignApp, uid: u64, pages: &[usize]) {
    let Some(from) = app.session.active_index() else { return };
    let Some(to) = app.session.documents().iter().position(|st| st.uid == uid) else { return };
    let _ = app.run("file.activate", json!({"index": to}));
    let last = app.session.active().map_or(0, |st| st.doc.page_count().saturating_sub(1));
    let after = crate::canvas::current_page(app).unwrap_or(last);
    let copied = match app.run("layout.pages.copyFromDocument", json!({"document": from, "pages": pages, "after": after})) {
        Ok(copied) => copied,
        Err(refused) => {
            let _ = app.run("file.activate", json!({"index": from}));
            app.status_announced(refused);
            return;
        }
    };
    let Some(doc) = app.session.active().map(|st| st.doc.clone()) else { return };
    let number = |key: &str| copied.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let first = number("page");
    let new: Vec<PageId> = (first..first.saturating_add(number("pages"))).filter_map(|abs| doc.page(abs)).map(|page| page.id).collect();
    settle_new(app, &doc, new);
    crate::dialogs::framework::page_forms::say_moved(app, to, false, &copied);
}

#[cfg(test)]
mod tests {
    use super::super::explicit_selection;
    use super::*;

    /// A document of `pages` pages and an empty one of a page, with the first active; and the other's uid.
    fn two_documents(pages: usize) -> (DesignApp, u64) {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        for pages in [pages, 1] {
            app.run("file.new", json!({"pages": pages, "facingPages": false})).unwrap();
        }
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0)));
        let there = app.session.active().unwrap().uid;
        app.run("file.activate", json!({"index": 0})).unwrap();
        (app, there)
    }

    #[test]
    fn pages_dropped_on_a_tab_are_copied_there_and_selected() {
        let (mut app, there) = two_documents(4);
        copy_to(&mut app, there, &[1, 2]);
        let st = app.session.active().unwrap();
        assert_eq!((st.uid, st.doc.page_count(), app.session.documents()[0].doc.page_count()), (there, 3, 4));
        assert_eq!(explicit_selection(&app, &st.doc), Some(vec![1, 2]));
        assert_eq!(crate::canvas::current_page(&app), Some(1));
        assert!(app.ui.status.contains("Copied 2 pages"), "{}", app.ui.status);
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(app.session.active().unwrap().doc.page_count(), 1);
    }

    /// A document in the middle of a change takes no pages; the document they come from stays the active one.
    #[test]
    fn a_document_with_a_change_in_progress_refuses_dropped_pages() {
        let (mut app, there) = two_documents(2);
        app.run("file.activate", json!({"index": 1})).unwrap();
        app.session.begin_interaction("test").unwrap();
        app.run("file.activate", json!({"index": 0})).unwrap();
        copy_to(&mut app, there, &[0]);
        assert_eq!(app.session.active_index(), Some(0));
        assert!(app.ui.status.contains("finish or cancel it first"), "{}", app.ui.status);
        assert_eq!(app.session.documents()[1].doc.page_count(), 1);
    }

    #[test]
    fn only_dragged_pages_land_on_a_tab() {
        let target = OtherTab { uid: 1, strip: Rect::EVERYTHING, name: String::new() };
        let lands = |payload: PageDrag| target.accept(&payload, Pos2::ZERO, DropOperation::Move);
        assert_eq!(lands(PageDrag::Pages(vec![0, 2])), Some(vec![0, 2]));
        assert_eq!(lands(PageDrag::Parent { parent: None, all: Vec::new(), pages: vec![0] }), None);
    }
}
