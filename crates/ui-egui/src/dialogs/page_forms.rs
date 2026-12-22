//! What the dialogs that put pages somewhere share: the field that names one page, and what a refusal does.

use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, Sizing, Validity};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::pickers::ComboBox;
use craft_ui_widgets::runtime::env::Message;
use designcraft_doc::Document;
use designcraft_doc::page_range::{page_references, resolve_page_reference};
use egui::Ui;
use serde_json::{Value, json};

use super::simple_forms::{status, tr};
use crate::DesignApp;
use crate::dialogs::{Dialog, typed_page_numbering};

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
    let value = Bind::given(shown.clone()).check_with(refused, |refused: &String, _: &String| {
        if refused.is_empty() { Validity::Ok } else { Validity::Error(Message::new(refused.clone())) }
    });
    let out = ComboBox::new(tr(app, "Page"), value, &options).id_salt("page_forms_page").enabled(enabled).show(ui);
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
