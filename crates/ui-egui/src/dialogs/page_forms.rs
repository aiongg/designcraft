//! Move Pages, and what it shares with Insert Pages: the field that names one page, and what a refusal does.

use std::sync::Arc;

use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing, Validity};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::{Field, FieldGroup, Help};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::ComboBox;
use craft_ui_widgets::runtime::env::Message;
use craft_ui_widgets::text::TextField;
use designcraft_doc::Document;
use designcraft_doc::page_range::{PageNumbering, format_page_range, page_references, resolve_page_reference};
use egui::Ui;
use serde_json::{Value, json};

use super::Form;
use super::parent_forms::say;
use super::simple_forms::{check, choice, status, tr};
use crate::DesignApp;
use crate::dialogs::command_form::other_documents;
use crate::dialogs::{Dialog, MovePagesSource, apply_parent_pages, apply_parent_pages_text, typed_page_numbering};

/// Move Pages: which pages, before or after which page of which open document, and whether they leave this one.
pub(crate) const MOVE: &str = "movePages";
pub(crate) const MOVE_FORM: Form = Form::new(move_pages).width(440.0).ready(can_move);

/// The names of the places pages go to, for the dialogs' menus.
pub(super) const PLACES: [(&str, &str); 4] =
    [("after", "After Page"), ("before", "Before Page"), ("start", "At Start of Document"), ("end", "At End of Document")];

/// The draft field that names the page the pages go before or after: a number is an index in the document, text the name
/// or number of a page as Go to Page reads it.
const PAGE: &str = "page";

/// Whether the draft's place `key` is before or after a page, which its page field names.
fn takes_page(d: &Dialog, key: &str) -> bool {
    !matches!(d.s(key).as_str(), "start" | "end")
}

/// The page of `doc` the page field names, as an index; an index past the end is the last page.
fn named_page(app: &DesignApp, doc: &Document, d: &Dialog) -> Result<usize, String> {
    let count = doc.page_count();
    let text = match d.fields.get(PAGE) {
        None | Some(Value::Null) => return Ok(0),
        Some(Value::Number(n)) => return Ok((n.as_f64().unwrap_or(0.0).max(0.0) as usize).min(count.saturating_sub(1))),
        Some(Value::String(text)) => text.trim(),
        Some(_) => "",
    };
    resolve_page_reference(Some(doc), text, count, typed_page_numbering(app))
        .map(|pages| *pages.start())
        .map_err(|_| tr(app, "No page \"{name}\"").replace("{name}", text))
}

/// The gap of `doc`, as the index of the page after it, that the draft's place `key` and page field name.
pub(crate) fn named_gap(app: &DesignApp, doc: &Document, d: &Dialog, key: &str) -> Result<usize, String> {
    Ok(match d.s(key).as_str() {
        "start" => 0,
        "end" => doc.page_count(),
        "before" => named_page(app, doc, d)?,
        _ => named_page(app, doc, d)?.saturating_add(1),
    })
}

/// The text `shown` of a field, invalid with `refused` as the reason unless that is empty.
fn checked(shown: String, refused: String) -> Bind<'static, String> {
    Bind::given(shown).check_with(refused, |refused: &String, _: &String| {
        if refused.is_empty() { Validity::Ok } else { Validity::Error(Message::new(refused.clone())) }
    })
}

/// The page field: a page of `doc`, typed or picked. It takes one while the draft's place `key` is before or after a page,
/// and reads invalid, with why under it in the `Field` around it, while no page has the name typed.
pub(super) fn page_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, doc: &Document, key: &str) {
    let names = page_references(doc, typed_page_numbering(app));
    let enabled = takes_page(d, key);
    let named = named_page(app, doc, d);
    let shown = match (d.fields.get(PAGE), &named) {
        (Some(Value::String(text)), _) => text.clone(),
        (_, Ok(page)) => names.get(*page).cloned().unwrap_or_default(),
        _ => String::new(),
    };
    let refused = named.err().filter(|_| enabled).unwrap_or_default();
    let options: Vec<Entry<String>> = names.iter().map(|name| Entry::new(name.clone(), name.clone())).collect();
    let out = ComboBox::new(tr(app, "Page"), checked(shown.clone(), refused), &options).id_salt("page_forms_page").enabled(enabled).show(ui);
    let mut next = shown.clone();
    for event in out.edit.events {
        event.apply(&mut next);
    }
    if next != shown {
        d.fields.insert(PAGE.into(), Value::String(next));
    }
}

/// Whether Insert Pages names a place for the pages.
pub(super) fn can_insert(app: &DesignApp, d: &Dialog) -> bool {
    app.session.active().is_some_and(|st| named_gap(app, &st.doc, d, "insert").is_ok())
}

/// Why OK was refused, under the fields.
pub(super) fn refusal(app: &DesignApp, ui: &mut Ui, d: &Dialog) {
    if let Some(message) = status(app, d) {
        Text::new(message).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
    }
}

/// Keeps the dialog `d` open when `r` is a refusal, which it shows and says.
pub(crate) fn settle(app: &mut DesignApp, mut d: Dialog, r: Result<Value, String>) -> Result<Value, String> {
    if let Err(e) = &r {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    r
}

/// The parameters of `layout.pages.insert` for the draft of Insert Pages.
pub(crate) fn insert_params(app: &DesignApp, d: &Dialog) -> Result<Value, String> {
    let doc = &app.session.active().ok_or("no document open")?.doc;
    let count = d.n("count").unwrap_or(1.0).clamp(1.0, 9999.0) as u64;
    // A parent's id, or [None].
    let parent = d.s("parent").parse::<u64>().ok();
    let gap = named_gap(app, doc, d, "insert")?;
    let place = d.s("insert");
    let mut p = json!({"count": count, "parent": parent});
    match place.as_str() {
        "before" | "start" => p["before"] = json!(gap),
        _ => p["after"] = json!(gap.saturating_sub(1)),
    }
    // A spread at that end of the document that doesn't shuffle takes pages put next to one of its own; these get spreads of
    // their own.
    let at_end = match place.as_str() {
        "start" => doc.spreads.first(),
        "end" => doc.spreads.last(),
        _ => None,
    };
    if at_end.is_some_and(|sp| !sp.allow_shuffle) {
        p["join"] = json!(false);
    }
    Ok(p)
}

/// Move Pages with `fields` for the active document: `pages` as Go to Page names them, `destination` (after, before, start,
/// end), `page`, `to` (the uid of another open document, or empty) and `deleteAfterMoving`. Left out, `pages` are the ones
/// the Pages panel has selected.
pub(crate) fn move_dialog(app: &DesignApp, fields: Value) -> Dialog {
    let mut d = Dialog::new(MOVE, fields);
    let last = app.session.active().map_or(0, |st| st.doc.page_count().saturating_sub(1));
    if !d.fields.contains_key("pages")
        && let Some(st) = app.session.active()
    {
        let chosen = crate::panels::pages::chosen_pages(app);
        d.fields.insert("pages".into(), json!(format_page_range(&st.doc, &chosen, typed_page_numbering(app))));
    }
    for (key, value) in [("destination", json!("after")), (PAGE, json!(last)), ("to", json!("")), ("deleteAfterMoving", json!(true))] {
        d.fields.entry(key).or_insert(value);
    }
    d.move_pages_source = app.session.active().map(MovePagesSource::capture);
    d
}

/// Move Pages… for the 0-based `pages`.
pub(crate) fn open_move(app: &mut DesignApp, pages: &[usize]) {
    let Some(st) = app.session.active() else { return };
    let pages = format_page_range(&st.doc, pages, typed_page_numbering(app));
    app.ui.dialog = Some(move_dialog(app, json!({"pages": pages})));
}

/// Move Pages to Document…: Move Pages for the 0-based `pages`, to the end of the first other open document.
pub(crate) fn open_move_to_document(app: &mut DesignApp, pages: &[usize]) {
    let Some((uid, _)) = other_documents(app).into_iter().next() else {
        // Quick Apply and the shortcut list offer the command with one document open.
        let message = tr(app, "Open another document to move pages to it.");
        app.status(message);
        return;
    };
    open_move(app, pages);
    if let Some(d) = app.ui.dialog.as_mut() {
        d.fields.insert("to".into(), json!(uid.to_string()));
        d.fields.insert("destination".into(), json!("end"));
    }
}

/// The document the pages go to: its index and contents, and whether it is another one than the active one. None once it
/// has closed.
fn target(app: &DesignApp, d: &Dialog) -> Option<(usize, Arc<Document>, bool)> {
    let to = d.s("to");
    let active = app.session.active_index()?;
    let index = if to.is_empty() { active } else { app.session.documents().iter().position(|st| st.uid.to_string() == to)? };
    Some((index, app.session.documents().get(index)?.doc.clone(), index != active))
}

/// Whether Move Pages names pages, and a place for them.
fn can_move(app: &DesignApp, d: &Dialog) -> bool {
    apply_parent_pages(app, &apply_parent_pages_text(d)).is_ok()
        && target(app, d).is_some_and(|(_, doc, _)| named_gap(app, &doc, d, "destination").is_ok())
}

fn pages_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, label: String) {
    let shown = apply_parent_pages_text(d);
    let refused = apply_parent_pages(app, &shown).err().unwrap_or_default();
    let mut next = shown.clone();
    let field = TextField::new(label, checked(shown.clone(), refused)).id_salt("page_forms_pages").limit(None::<usize>);
    for event in field.show(ui).events {
        event.apply(&mut next);
    }
    if next != shown {
        d.fields.insert("pages".into(), Value::String(next));
    }
}

fn move_pages(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let places = PLACES.map(|(value, caption)| (value.to_owned(), tr(app, caption)));
    let mut documents = vec![(String::new(), tr(app, "This Document"))];
    documents.extend(other_documents(app).into_iter().map(|(uid, title)| (uid.to_string(), title)));
    let (title, pages, destination, to, delete) = (
        tr(app, "Move Pages"),
        tr(app, "Move Pages:"),
        tr(app, "Destination:"),
        tr(app, "Move to:"),
        tr(app, "Delete Pages After Moving"),
    );
    let help = tr(app, "Page names as the Pages panel shows them, e.g. 1-5, 8 or all; +3 is the third page");
    let target = target(app, d);
    Stack::new().id_salt("page_forms_move").fill_width().show(ui, |ui, _| {
        FieldGroup::new(title.clone()).show(ui, |ui, _| {
            Field::new(pages.clone()).id_salt("page_forms_move_pages").help(Help::Text(help.clone().into())).show(ui, |ui, _| {
                pages_field(app, ui, d, pages.clone());
            });
            Field::new(destination.clone()).id_salt("page_forms_move_where").show(ui, |ui, _| {
                Row::new().id_salt("page_forms_move_where_row").fill_width().show(ui, |ui, _| {
                    choice(ui, d, "destination", destination.clone(), &places, true);
                    if let Some((_, doc, _)) = &target {
                        page_field(app, ui, d, doc, "destination");
                    }
                });
            });
            Field::new(to.clone()).id_salt("page_forms_move_to").show(ui, |ui, _| choice(ui, d, "to", to.clone(), &documents, true));
        });
        // Within one document the pages always leave their old place.
        check(ui, d, "deleteAfterMoving", delete.clone(), target.as_ref().is_some_and(|(_, _, other)| *other));
        refusal(app, ui, d);
    });
    None
}

/// OK of Move Pages. A refusal keeps the dialog open and says why.
pub(crate) fn confirm_move(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let r = run_move(app, &d);
    settle(app, d, r)
}

fn run_move(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let st = app.session.active().ok_or("no document open")?;
    if d.move_pages_source.as_ref().is_some_and(|source| !source.matches(st)) {
        return Err(tr(app, "The document or its pages changed. Reopen Move Pages to move the current pages."));
    }
    let was = st.doc.clone();
    let pages = apply_parent_pages(app, &apply_parent_pages_text(d))?;
    let (document, doc, other) = target(app, d).ok_or_else(|| tr(app, "The document you picked was closed. Choose another."))?;
    let gap = named_gap(app, &doc, d, "destination")?;
    if other {
        let delete = d.b("deleteAfterMoving");
        let params = json!({"pages": pages, "document": document, "before": gap, "deleteAfterMoving": delete});
        let result = app.run(crate::dialogs::MOVE_PAGES_TO_DOCUMENT, params)?;
        say_moved(app, document, delete, &result);
        return Ok(result);
    }
    let result = app.run("layout.pages.move", json!({"pages": pages, "before": gap}))?;
    let text = if pages.len() == 1 { tr(app, "Moved 1 page") } else { tr(app, "Moved {n} pages").replace("{n}", &pages.len().to_string()) };
    app.status_announced(text);
    crate::panels::pages::settle_moved(app, &was, &pages);
    Ok(result)
}

/// Says how many pages went to the open document `document`, where they are there, and how many of their linked graphics are
/// missing, which the status bar then offers to find.
pub(crate) fn say_moved(app: &mut DesignApp, document: usize, delete: bool, result: &Value) {
    let Some((uid, title, doc)) = app.session.documents().get(document).map(|st| (st.uid, st.title(), st.doc.clone())) else { return };
    let number = |key: &str| result.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let (n, first) = (number("pages"), number("page"));
    let label = match typed_page_numbering(app) {
        PageNumbering::Section => doc.page_name(first),
        PageNumbering::Absolute => first.saturating_add(1).to_string(),
    };
    let text = match (delete, n) {
        (true, 1) => "Moved 1 page to {title}, page {label}",
        (true, _) => "Moved {n} pages to {title}, from page {label}",
        (false, 1) => "Copied 1 page to {title}, page {label}",
        (false, _) => "Copied {n} pages to {title}, from page {label}",
    };
    let mut text = tr(app, text).replace("{n}", &n.to_string()).replace("{label}", &label).replace("{title}", &title);
    let missing = result.pointer("/links/missing").and_then(Value::as_array).map_or(0, Vec::len);
    if missing > 0 {
        let note = if missing == 1 { "1 linked graphic is missing" } else { "{n} linked graphics are missing" };
        text = format!("{text}; {}", tr(app, note).replace("{n}", &missing.to_string()));
    }
    say(app, text, result);
    app.ui.missing_links_offer = (missing > 0).then(|| (uid, app.ui.status.clone()));
}

#[cfg(test)]
mod tests {
    use super::super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;

    fn ids(app: &DesignApp, document: usize) -> Vec<u64> {
        app.session.documents()[document].doc.pages().map(|(_, _, page)| page.id.0).collect()
    }

    /// Pages go after the page named, in one undo step. A place that changes nothing is refused, with the dialog open.
    #[test]
    fn move_pages_moves_a_range_after_a_page_and_refuses_where_it_is() {
        let mut app = kit::app(10, false);
        let old = ids(&app, 0);
        open_move(&mut app, &[0]);
        let mut h = kit::harness(app);
        kit::type_and_commit(&mut h, "Move Pages:", 0, "3-5");
        kit::type_and_commit(&mut h, "Page", 0, "9");
        assert!(kit::disabled(&h, kit::TOGGLE, "Delete Pages After Moving", 0));
        let steps = kit::undo_steps(&h);
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        let moved: Vec<u64> = [1, 2, 6, 7, 8, 9, 3, 4, 5, 10].map(|n: usize| old[n - 1]).into();
        assert_eq!((ids(h.state(), 0), kit::undo_steps(&h)), (moved.clone(), steps + 1));

        open_move(h.state_mut(), &[1]);
        kit::steps(&mut h, 3);
        kit::pick(&mut h, "Destination:", "Before Page");
        kit::type_and_commit(&mut h, "Page", 0, "2");
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert!(kit::draft(&h).s("status").contains("The pages are already there"));
        assert_eq!((ids(h.state(), 0), kit::undo_steps(&h)), (moved, steps + 1));
    }

    /// Pages are named as the panel shows them, and OK waits until both fields name pages.
    #[test]
    fn move_pages_reads_page_names_and_waits_for_valid_ones() {
        let mut app = kit::app(6, false);
        app.run("layout.section", json!({"page": 4, "style": "lowerLetters", "startNumber": 1})).unwrap();
        let old = ids(&app, 0);
        open_move(&mut app, &[4]);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("pages"), "b");
        let mut h = kit::harness(app);
        kit::type_into(&mut h, "Move Pages:", 0, "z");
        assert!(kit::disabled(&h, &[Role::Button], "OK", 0));
        kit::type_and_commit(&mut h, "Move Pages:", 0, "b");
        kit::pick(&mut h, "Destination:", "At End of Document");
        assert!(kit::disabled(&h, &[Role::ComboBox], "Page", 0));
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert_eq!(ids(h.state(), 0), [0, 1, 2, 3, 5, 4].map(|i: usize| old[i]));
    }

    /// Moving to another document takes the pages out of this one, unless they are to stay; each document gets an undo step.
    #[test]
    fn move_pages_to_another_document_moves_or_copies() {
        for delete in [true, false] {
            let mut app = kit::app(2, false);
            let there = app.session.active().unwrap().uid;
            app.run("file.new", json!({"pages": 5, "facingPages": false})).unwrap();
            let old = ids(&app, 0);
            open_move_to_document(&mut app, &[1, 2]);
            let d = app.ui.dialog.as_mut().unwrap();
            assert_eq!((d.s("pages"), d.s("to")), ("2-3".to_owned(), there.to_string()));
            for (key, value) in [("destination", json!("after")), ("page", json!("1")), ("deleteAfterMoving", json!(delete))] {
                d.fields.insert(key.into(), value);
            }
            crate::dialogs::confirm(&mut app).unwrap();
            let now = ids(&app, 0);
            assert_eq!((now.len(), now[0], now[3]), (4, old[0], old[1]), "the pages are after page 1 there");
            assert_eq!(ids(&app, 1).len(), if delete { 3 } else { 5 });
            assert!(app.ui.status.contains(if delete { "Moved 2 pages" } else { "Copied 2 pages" }), "{}", app.ui.status);
            assert_eq!(app.session.active_index(), Some(1));
        }
    }

    /// Missing graphics that came with the pages are said with them, and the status bar offers to find them while it does.
    #[test]
    fn missing_graphics_of_moved_pages_are_said_and_offered() {
        let mut app = kit::app(1, false);
        let uid = app.session.active().unwrap().uid;
        let missing = json!([{"asset": 7, "name": "x.png"}]);
        say_moved(&mut app, 0, false, &json!({"page": 0, "pages": 1, "links": {"missing": missing, "modified": []}}));
        assert!(app.ui.status.contains("1 linked graphic is missing"), "{}", app.ui.status);
        assert_eq!(app.ui.status_announce.as_ref(), Some(&app.ui.status));
        assert_eq!(app.ui.missing_links_offer, Some((uid, app.ui.status.clone())));
        say_moved(&mut app, 0, false, &json!({"page": 0, "pages": 1, "links": {"missing": [], "modified": []}}));
        assert_eq!(app.ui.missing_links_offer, None);
    }

    #[test]
    fn moving_every_page_to_another_document_is_refused_and_the_dialog_stays() {
        let mut app = kit::app(1, false);
        app.run("file.new", json!({"pages": 2, "facingPages": false})).unwrap();
        open_move_to_document(&mut app, &[0, 1]);
        assert!(crate::dialogs::confirm(&mut app).unwrap_err().contains("at least one page"));
        assert!(app.ui.dialog.as_ref().is_some_and(|d| d.id == MOVE));
        assert_eq!((ids(&app, 0).len(), ids(&app, 1).len()), (1, 2));
    }
}
