//! Find/Change › Object, the Color section: the swatch to find, the one to put in its place, and where to look. The page's
//! buttons then go through objects, text, styles and the colors of new objects with one request.
//!
//! An unnamed color, which the Swatches panel doesn't list, can be picked while something uses it. New Color Swatch… opens
//! that dialog in place of Find/Change, whose draft waits in it, and the swatch made last becomes the Change Color.

use std::sync::{Arc, Weak};

use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::{FocusTarget, request};
use designcraft_doc::Document;
use egui::Ui;
use serde_json::{Map, Value, json};

use super::frame_forms::{field, message};
use super::{Dialog, swatch_forms};
use crate::DesignApp;
use crate::color_entry::srgba;
use crate::i18n::tr;
use crate::panels::swatches::counted;

const FIND: &str = "colorFind";
const CHANGE: &str = "colorChange";
const SCOPE: &str = "colorScope";
/// The Look in boxes: field, the engine's parameter, caption, and whether the box starts on.
const LOOK: [(&str, &str, &str, bool); 4] = [
    ("colorObjects", "objects", "Objects", true),
    ("colorText", "text", "Text", true),
    ("colorStyles", "styles", "Styles", true),
    ("colorDefaults", "defaults", "New-object defaults", false),
];
/// Set by a pick of New Color Swatch…: the dialog opens once this pass has been drawn.
const NEW_SWATCH: &str = "colorNewSwatch";
/// Set until Change Color has the keyboard again.
const REFOCUS: &str = "colorRefocus";
/// In the New Color Swatch dialog: the draft of the Find/Change it opened from.
const UNDER: &str = "findChangeUnder";
/// The entry of Change Color that opens the dialog. No swatch has this name: names are trimmed.
const NEW_ENTRY: &str = " new";

/// The request of the Color section with the page's other `criteria`; `None` while no Find Color is set.
pub(super) fn request_of(d: &Dialog, criteria: &Value) -> Option<Value> {
    let find = d.s(FIND);
    if find.is_empty() {
        return None;
    }
    let mut p = criteria.as_object().cloned().unwrap_or_default();
    p.insert("color".into(), json!({"swatch": find}));
    for (key, param, _, on) in LOOK {
        p.insert(param.into(), json!(looks(d, key, on)));
    }
    let scope = d.s(SCOPE);
    p.insert("scope".into(), json!(if scope.is_empty() { "document".to_owned() } else { scope }));
    Some(Value::Object(p))
}

fn looks(d: &Dialog, key: &str, unset: bool) -> bool {
    d.fields.get(key).and_then(Value::as_bool).unwrap_or(unset)
}

/// `change`, the Change Object Format, with the Change Color; `None` while neither is set.
pub(super) fn change_of(d: &Dialog, change: Option<Value>) -> Option<Value> {
    let to = d.s(CHANGE);
    if to.is_empty() || d.s(FIND).is_empty() {
        return change;
    }
    let mut change = change.unwrap_or_else(|| json!({}));
    change["color"] = json!({"swatch": to});
    Some(change)
}

/// The swatches of `doc` to pick from: the listed ones in the Swatches panel's order, then the unnamed colors in use.
/// `lang` words the heading.
fn entries(doc: &Document, lang: &str) -> Vec<Entry<String>> {
    let entry = |name: &str, label: String| {
        let entry = Entry::new(name.to_owned(), label);
        match doc.resolve_color(name, 1.0) {
            Some(color) => entry.swatch(srgba(&color)),
            None => entry.empty_swatch(),
        }
    };
    let mut out: Vec<Entry<String>> = doc.swatch_display_order().iter().map(|name| entry(name, name.clone())).collect();
    let unnamed = unnamed_colors(doc);
    if !unnamed.is_empty() {
        out.push(Entry::separator());
        out.push(Entry::heading(tr(lang, "Unnamed colors").to_owned()));
        out.extend(unnamed.iter().map(|(name, label)| entry(name, tr(lang, "Unnamed color {name}").replace("{name}", label))));
    }
    out
}

/// The swatches the Swatches panel doesn't list and something uses: name, and the color's values.
pub(super) fn unnamed_colors(doc: &Document) -> Vec<(String, String)> {
    let hidden: Vec<String> = doc.swatches.iter().filter(|w| w.hidden).map(|w| w.name.clone()).collect();
    if hidden.is_empty() {
        return Vec::new();
    }
    let used = doc.swatch_usages(&hidden).into_iter().filter(|usage| usage.in_use());
    used.map(|usage| {
        let label = match doc.swatch(&usage.name).map(|w| &w.value) {
            Some(designcraft_color::SwatchValue::Color { color, .. }) => designcraft_color::swatch::value_name(*color),
            _ => usage.name.clone(),
        };
        (usage.name, label)
    })
    .collect()
}

/// What was worked out from a document, and for what.
#[derive(Clone)]
struct Kept<T> {
    doc: Weak<Document>,
    of: String,
    value: T,
}

/// `make` of `doc`, kept while the document and `of` stay as they are: it walks the whole document.
fn kept<T: Send + Sync + 'static>(ui: &Ui, salt: &str, doc: &Arc<Document>, of: &str, make: impl FnOnce() -> T) -> Arc<T> {
    let id = egui::Id::unique(("find_color_kept", salt));
    let doc = Arc::downgrade(doc);
    if let Some(found) = ui.data(|m| m.get_temp::<Kept<Arc<T>>>(id)).filter(|k| k.of == of && k.doc.ptr_eq(&doc)) {
        return found.value;
    }
    let value = Arc::new(make());
    ui.data_mut(|m| m.insert_temp(id, Kept { doc, of: of.to_owned(), value: Arc::clone(&value) }));
    value
}

/// Draws the section. `filtered`: other criteria are set, which only objects can meet.
pub(super) fn section(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, lang: &str, filtered: bool) {
    let Some(doc) = app.session.active().map(|st| Arc::clone(&st.doc)) else { return };
    let entries = kept(ui, "entries", &doc, lang, || entries(&doc, lang));
    FieldGroup::new(tr(lang, "Color").to_owned()).id_salt("find_color").show(ui, |ui, _| {
        let any = Entry::new(String::new(), tr(lang, "(any)").to_owned());
        let find: Vec<Entry<String>> = std::iter::once(any).chain(entries.iter().cloned()).collect();
        picker(ui, d, FIND, tr(lang, "Find Color:"), &find);
        let keep = Entry::new(String::new(), tr(lang, "(leave)").to_owned());
        let new = [Entry::separator(), Entry::new(NEW_ENTRY.to_owned(), tr(lang, "New Color Swatch…").to_owned())];
        let change: Vec<Entry<String>> = std::iter::once(keep).chain(entries.iter().cloned()).chain(new).collect();
        picker(ui, d, CHANGE, tr(lang, "Change Color:"), &change);
        let set = !d.s(FIND).is_empty();
        let look_in = tr(lang, "Look in:");
        field(ui, look_in, "find_color_look", |ui| {
            for (key, _, caption, on) in LOOK {
                let objects = key == LOOK[0].0;
                let shown = looks(d, key, on) && (objects || !filtered);
                let caption = tr(lang, caption);
                let mut check = Checkbox::new(Bind::given(shown))
                    .label(caption.to_owned())
                    .id_salt(("find_color_look", key))
                    .enabled(set && (objects || !filtered));
                if filtered && !objects {
                    let why = tr(lang, "Only objects can have the other settings to find").to_owned();
                    check = check.tooltip(TooltipSpec::new(caption.to_owned()).disabled_text(why.clone())).description(why);
                }
                if let Some(next) = check.show(ui).events.committed().copied().filter(|next| *next != shown) {
                    d.fields.insert(key.into(), json!(next));
                }
            }
        });
        let scopes = [("document", "Document"), ("selection", "Selection"), ("allDocuments", "All Documents")]
            .map(|(value, caption)| Entry::new(value.to_owned(), tr(lang, caption).to_owned()));
        let label = tr(lang, "Search:");
        field(ui, label, SCOPE, |ui| {
            let current = Some(d.s(SCOPE)).filter(|s| !s.is_empty()).unwrap_or_else(|| "document".to_owned());
            let select = Select::new(label.to_owned(), Bind::given(current.clone()), &scopes).keeps_name(true).id_salt(SCOPE).enabled(set);
            if let Some(next) = select.show(ui).events.committed().filter(|next| **next != current) {
                d.fields.insert(SCOPE.into(), json!(next));
            }
        });
        if set {
            message(ui, tr(lang, "Paragraph rules and shading aren't searched"));
        }
    });
}

fn picker(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, entries: &[Entry<String>]) {
    field(ui, label, key, |ui| {
        let current = d.s(key);
        let mut select =
            Select::new(label.to_owned(), Bind::given(current.clone()), entries).keeps_name(true).id_salt(("find_color", key)).searchable();
        if !entries.iter().any(|e| e.value() == Some(&current)) {
            select = select.placeholder(current.clone());
        }
        let out = select.show(ui);
        // A measuring run moves no focus, so the request stays until a run takes it.
        if key == CHANGE && takes_focus(d) && !swatch_forms::measuring(ui) && request(ui.ctx(), FocusTarget::Id(out.response.id)) {
            d.fields.remove(REFOCUS);
        }
        match out.events.committed().filter(|next| **next != current) {
            Some(next) if next == NEW_ENTRY => {
                d.fields.insert(NEW_SWATCH.into(), json!(true));
            }
            Some(next) => {
                d.fields.insert(key.into(), json!(next));
            }
            None => {}
        }
    });
}

/// Whether the selection, or the style Find Next stopped at, is a use that Change would change.
pub(super) fn selected_is_use(app: &DesignApp, ui: &Ui, request: &Value) -> bool {
    let Some(st) = app.session.active() else { return false };
    let mut p = request.clone();
    p["selected"] = json!(true);
    let of = format!("{} {p}", st.revision);
    let found = kept(ui, "selected", &st.doc, &of, || {
        designcraft_engine::cmd::color_uses(&app.session, &p).is_ok_and(|v| Counts::found(&v) != Counts::default())
    });
    *found
}

#[derive(Default, PartialEq, Eq)]
struct Counts {
    objects: usize,
    text: usize,
    styles: usize,
    defaults: usize,
}

impl Counts {
    /// Of an answer of `find.objects`, in every document it has.
    fn found(v: &Value) -> Self {
        let mut n = Counts::default();
        let of = |v: &Value, k: &str| v[k].as_array().map_or(0, Vec::len);
        let documents = v["documents"].as_array();
        for v in documents.map_or(std::slice::from_ref(v), Vec::as_slice) {
            n.objects += of(v, "ids") + of(v, "anchored");
            n.text += of(v, "text");
            n.styles += of(v, "styles");
            n.defaults += usize::from(v["defaults"] == true);
        }
        n
    }

    /// Of an answer of `find.changeObjects`.
    fn changed(v: &Value) -> Self {
        let of = |k: &str| number(&v["changed"][k]);
        Counts { objects: of("objects"), text: of("text"), styles: of("styles"), defaults: of("defaults") }
    }

    /// "2 objects, 1 text range, 1 style"; `None` for nothing.
    fn text(&self, lang: &str) -> Option<String> {
        let parts = [
            (self.objects, "1 object", "{n} objects"),
            (self.text, "1 text range", "{n} text ranges"),
            (self.styles, "1 style", "{n} styles"),
            (self.defaults, "new-object defaults", "new-object defaults in {n} documents"),
        ];
        let parts: Vec<String> = parts.into_iter().filter(|(n, _, _)| *n > 0).map(|(n, one, many)| counted(lang, one, many, n)).collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

fn number(v: &Value) -> usize {
    v.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// The status after Find All, and when Find This Color opens the dialog.
pub(super) fn found_status(lang: &str, r: Result<Value, String>) -> String {
    match r {
        Ok(v) => Counts::found(&v).text(lang).unwrap_or_else(|| tr(lang, "No matches").to_owned()),
        Err(e) => e,
    }
}

/// The status after Find Next: a style and the defaults have nothing on the page to select, so it names them.
pub(super) fn next_status(lang: &str, r: Result<Value, String>) -> String {
    let v = match r {
        Ok(Value::Null) => return tr(lang, "No more matches").to_owned(),
        Ok(v) => v,
        Err(e) => return e,
    };
    if v["defaults"] == true {
        return tr(lang, "Found in the new-object defaults").to_owned();
    }
    let Some(name) = v["style"]["name"].as_str() else { return tr(lang, "Found").to_owned() };
    let found = match v["style"]["kind"].as_str() {
        Some("paragraph") => "Found in paragraph style {name}",
        Some("character") => "Found in character style {name}",
        Some("object") => "Found in object style {name}",
        Some("cell") => "Found in cell style {name}",
        _ => "Found in table style {name}",
    };
    tr(lang, found).replace("{name}", &format!("`{}`", crate::rtl::isolate(crate::i18n::style_name(lang, name))))
}

/// The status after Change and Change All: what changed, what was passed over and why, and what still has the color.
pub(super) fn changed_status(lang: &str, r: Result<Value, String>) -> String {
    let v = match r {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut parts = vec![match Counts::changed(&v).text(lang) {
        Some(changed) => tr(lang, "Changed {what}").replace("{what}", &changed),
        None => tr(lang, "Nothing changed").to_owned(),
    }];
    for skipped in v["skipped"].as_array().into_iter().flatten() {
        let (one, many) = match skipped["reason"].as_str() {
            Some("locked") => ("1 not changed: locked", "{n} not changed: locked"),
            _ => ("1 not changed: effects, rules and lines can't use a gradient", "{n} not changed: effects, rules and lines can't use a gradient"),
        };
        parts.push(counted(lang, one, many, number(&skipped["count"])));
    }
    let left = [
        ("styles", "1 style still uses this color", "{n} styles still use this color"),
        ("paragraphs", "1 paragraph rule or shading still uses this color", "{n} paragraph rules or shadings still use this color"),
    ];
    for (key, one, many) in left {
        let n = number(&v["left"][key]);
        if n > 0 {
            parts.push(counted(lang, one, many, n));
        }
    }
    parts.join(", ")
}

/// Whether New Color Swatch… was picked in this pass.
pub(super) fn wants_new_swatch(d: &Dialog) -> bool {
    d.b(NEW_SWATCH)
}

/// Opens New Color Swatch in place of the Find/Change `d`, which comes back when that closes.
pub(super) fn open_new_swatch(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    d.fields.remove(NEW_SWATCH);
    d.fields.insert(REFOCUS.into(), json!(true));
    let opened = swatch_forms::open_new(app, &json!({}));
    match app.ui.dialog.as_mut().filter(|_| opened.is_ok()) {
        Some(new) => {
            new.fields.insert(UNDER.into(), Value::Object(d.fields));
        }
        None => app.ui.dialog = Some(d),
    }
    opened
}

/// Whether Change Color takes the keyboard when the Find/Change `d` opens, in place of its first text field.
pub(super) fn takes_focus(d: &Dialog) -> bool {
    d.b(REFOCUS)
}

/// The Find/Change that `d`, a New Color Swatch dialog that closes, opened from. The swatch it `made` last becomes the
/// Change Color.
pub(super) fn under(d: &Dialog, made: Option<&str>) -> Option<Dialog> {
    if d.id != swatch_forms::NEW_ID {
        return None;
    }
    let mut fields = d.fields.get(UNDER)?.as_object()?.clone();
    if let Some(name) = made {
        fields.insert(CHANGE.into(), json!(name));
    }
    Some(Dialog::new("findChange", Value::Object(fields)))
}

/// `app.findColor {swatch?}`: Find/Change › Object with that Find Color, and how much uses it.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let lang = app.ui.language.clone();
    let doc = app.session.active().map(|st| Arc::clone(&st.doc)).ok_or_else(|| tr(&lang, "Open a document first").to_owned())?;
    let name = match p.get("swatch") {
        None | Some(Value::Null) => crate::panels::swatches::picked(app),
        Some(Value::String(name)) => Some(name.clone()),
        Some(_) => return Err(tr(&lang, "{name} must be text").replace("{name}", "swatch")),
    };
    let name = name.ok_or_else(|| tr(&lang, "Select one swatch").to_owned())?;
    if doc.swatch(&name).is_none() {
        return Err(tr(&lang, "No swatch {name}").replace("{name}", &format!("`{name}`")));
    }
    app.session.reset_find_scope();
    let mut fields = Map::new();
    fields.insert("mode".into(), json!("object"));
    fields.insert(FIND.into(), json!(name));
    let mut d = Dialog::new("findChange", Value::Object(fields));
    if let Some(request) = request_of(&d, &json!({})) {
        let found = designcraft_engine::cmd::color_uses(&app.session, &request).map_err(|e| e.to_string());
        super::find_forms::set_status(&mut d, found_status(&lang, found), false);
    }
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

#[cfg(test)]
#[path = "find_color_tests.rs"]
mod tests;
