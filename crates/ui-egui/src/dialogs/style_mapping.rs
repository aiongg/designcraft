//! Custom Style Mapping (`styleMapping`): which styles of the document take the place of another document's in content that
//! is placed or linked from there. It opens from the Content Conveyor and from Link Options, which it brings back.

use super::frame_forms::field;
use super::framework::Form;
use super::graphic_import::keep;
use super::relink_forms::same_document;
use super::{Dialog, content_options};
use crate::DesignApp;
use crate::i18n::tr;
use craft_behavior::IconId;
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Scroll, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::text::TextField;
use designcraft_doc::{Document, StyleKind};
use designcraft_engine::DocState;
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const ID: &str = "styleMapping";
pub(crate) const FORM: Form = Form::new(form).width(560.0).initial_focus(Initial::First).alt_reset(RESET);

/// The field Link Options sets for its OK to open this dialog.
pub(crate) const OPEN: &str = "_styleMapping";

const SOURCE: &str = "source";
const KIND: &str = "kind";
/// The documents to choose from, as `style.mapping.list` gives them.
const SOURCES: &str = "_sources";
/// The rules of every source and kind, by [`slot`], and as they were when the dialog opened.
const RULES: &str = "_rules";
const SHOWN: &str = "_shown";
/// Link Options' draft, to go back to.
const BACK: &str = "_back";
const RESET: &str = "_reset";
/// The most rows, as the engine takes them.
const MOST: usize = 200;

/// Where the rules of `source` for `kind` are kept in the draft. A link id has no space.
fn slot(source: &str, kind: &str) -> String {
    format!("{kind} {source}")
}

fn current(d: &Dialog) -> String {
    slot(&d.s(SOURCE), &d.s(KIND))
}

/// `app.customStyleMapping {source?}`: opens the dialog, at the document with the link id `source`.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let d = dialog(app, p["source"].as_str())?;
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

/// Opens the dialog in place of Link Options, whose draft is `options`, at the document its first link comes from.
pub(super) fn open_over(app: &mut DesignApp, options: Dialog) -> Result<Value, String> {
    let ids: Vec<u64> = options.fields.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
    let rows = app.session.content_link_rows();
    let first = rows.iter().find(|row| crate::content_links::id_of(row).is_some_and(|id| ids.contains(&id)));
    let source = first.and_then(|row| row["parent"]["documentId"].as_str().map(str::to_owned));
    match dialog(app, source.as_deref()) {
        Ok(mut d) => {
            d.fields.insert(BACK.into(), Value::Object(options.fields));
            app.ui.dialog = Some(d);
            Ok(Value::Null)
        }
        Err(e) => keep(app, options, e),
    }
}

/// Brings back the Link Options dialog this one, `d`, was opened from.
pub(super) fn return_to_options(app: &mut DesignApp, d: &Dialog) {
    let Some(fields) = d.fields.get(BACK) else { return };
    let mut options = Dialog::new(content_options::ID, fields.clone());
    options.document = d.document;
    app.ui.dialog = Some(options);
}

fn dialog(app: &mut DesignApp, source: Option<&str>) -> Result<Dialog, String> {
    let listed = app.session.execute("style.mapping.list", &json!({})).map_err(|e| e.to_string())?;
    let mut rules = Map::new();
    for mapping in listed["mappings"].as_array().into_iter().flatten() {
        let key = slot(mapping["source"].as_str().unwrap_or_default(), mapping["kind"].as_str().unwrap_or_default());
        rules.insert(key, mapping["rules"].clone());
    }
    let known = |source: &&str| listed["sources"].as_array().into_iter().flatten().any(|s| s["source"] == **source);
    // Another open document is likelier than this one, whose styles are the ones already used.
    let other = listed["sources"].as_array().and_then(|sources| sources.get(1)).and_then(|s| s["source"].as_str());
    let source = source.filter(known).or(other).unwrap_or_default();
    let fields = json!({
        SOURCE: source,
        KIND: StyleKind::Paragraph.id(),
        SOURCES: listed["sources"],
        SHOWN: rules,
        RULES: rules,
    });
    let mut d = Dialog::new(ID, fields);
    d.document = app.session.active().map(|st| (st.uid, st.identity_epoch));
    Ok(d)
}

fn rules_at<'d>(d: &'d Dialog, slot: &str) -> &'d [Value] {
    d.fields.get(RULES).and_then(|rules| rules[slot].as_array()).map(Vec::as_slice).unwrap_or_default()
}

fn set_rules(d: &mut Dialog, slot: String, rules: Vec<Value>) {
    if let Some(all) = d.fields.get_mut(RULES).and_then(Value::as_object_mut) {
        all.insert(slot, Value::Array(rules));
    }
}

/// The slots whose rules aren't what the dialog opened with.
fn changed(d: &Dialog) -> Vec<String> {
    let before = |slot: &str| d.fields.get(SHOWN).and_then(|rules| rules[slot].as_array()).map(Vec::as_slice).unwrap_or_default();
    let slots = d.fields.get(RULES).and_then(Value::as_object).into_iter().flat_map(Map::keys);
    slots.filter(|slot| before(slot) != rules_at(d, slot)).cloned().collect()
}

/// Why OK can't take the rules: one with a side missing, a style mapped to itself or twice, too many of them.
pub(super) fn problem(d: &Dialog, lang: &str) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    for slot in changed(d) {
        let rules = rules_at(d, &slot);
        if rules.len() > MOST {
            return Some(tr(lang, "At most {n} mappings for one style type").replace("{n}", &MOST.to_string()));
        }
        for rule in rules {
            let (from, to) = (rule["from"].as_str().unwrap_or_default(), rule["to"].as_str().unwrap_or_default());
            if from.trim().is_empty() || to.is_empty() {
                return Some(tr(lang, "Choose a style on both sides of each row").to_owned());
            }
            if from == to {
                return Some(tr(lang, "{name} is mapped to itself").replace("{name}", from));
            }
            if !seen.insert((slot.clone(), rule["group"] == true, from)) {
                return Some(tr(lang, "{name} is mapped twice").replace("{name}", from));
            }
        }
    }
    None
}

/// OK: every changed list of rules as one undo step.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    same_document(app, &d)?;
    let names: Vec<(String, Value)> = sources(&d).iter().map(|s| (s["source"].as_str().unwrap_or_default().to_owned(), s["name"].clone())).collect();
    let mappings: Vec<Value> = changed(&d)
        .into_iter()
        .filter_map(|slot| {
            let (kind, source) = slot.split_once(' ')?;
            let name = names.iter().find(|(id, _)| id == source).map(|(_, name)| name.clone());
            Some(json!({"source": source, "sourceName": name, "kind": kind, "rules": rules_at(&d, &slot)}))
        })
        .collect();
    let done = if mappings.is_empty() { Ok(Value::Null) } else { app.run("style.mapping.set", json!({"mappings": mappings})) };
    match done {
        Ok(done) => {
            return_to_options(app, &d);
            Ok(done)
        }
        Err(e) => keep(app, d, e),
    }
}

fn sources(d: &Dialog) -> &[Value] {
    d.fields.get(SOURCES).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------------------------
// The form

/// The value and caption of each style and group of `kind` in `doc`; with `group`, only the groups or only the styles.
fn choices(doc: &Document, kind: StyleKind, group: Option<bool>, lang: &str) -> Vec<Entry<String>> {
    let styles = doc.styles.names(kind).into_iter().map(|name| Entry::new(coded(false, name), name.to_owned()));
    let groups = doc.styles.groups_of(kind);
    let groups = groups.iter().map(|name| Entry::new(coded(true, name), tr(lang, "{name} (group)").replace("{name}", name)));
    match group {
        None => styles.chain(groups).collect(),
        Some(true) => groups.collect(),
        Some(false) => styles.collect(),
    }
}

/// A style or group as the value of a picker: one name can be both.
fn coded(group: bool, name: &str) -> String {
    format!("{}{name}", if group { 'g' } else { 's' })
}

fn picker(ui: &mut Ui, salt: (&'static str, usize), label: String, value: &str, entries: &[Entry<String>], none: String) -> Option<(bool, String)> {
    let known = entries.iter().any(|entry| entry.value().is_some_and(|held| held == value));
    let picker = Select::new(label, Bind::given(value.to_owned()), entries).keeps_name(true).searchable().id_salt(salt);
    let picker = if known { picker } else { picker.placeholder(none) };
    let next = picker.show(ui).events.committed().filter(|next| *next != value).cloned()?;
    let name = next.get(1..)?.to_owned();
    Some((next.starts_with('g'), name))
}

/// One row: the source's style or group, this document's, and Delete. → the row as it is now, `None` once deleted.
fn row(ui: &mut Ui, at: usize, rule: &Value, source: Option<&Document>, own: &Document, kind: StyleKind, lang: &str) -> Option<Value> {
    let (mut next, mut deleted) = (rule.clone(), false);
    let n = (at + 1).to_string();
    let named = |text: &str| tr(lang, text).replace("{n}", &n);
    let (from, to, group) = (rule["from"].as_str().unwrap_or_default(), rule["to"].as_str().unwrap_or_default(), rule["group"] == true);
    let choose = || tr(lang, "Choose…").to_owned();
    // A name that is gone from its document stays readable.
    let or_name = |name: &str| if name.is_empty() { choose() } else { name.to_owned() };
    Row::new().id_salt(("style_mapping_row", at)).fill_width().show(ui, |ui, _| {
        let label = named("Source style or group {n}");
        match source {
            Some(source) => {
                let entries = choices(source, kind, None, lang);
                if let Some((is_group, name)) = picker(ui, ("style_mapping_from", at), label, &coded(group, from), &entries, or_name(from)) {
                    if is_group != group {
                        next["to"] = json!("");
                    }
                    (next["from"], next["group"]) = (json!(name), json!(is_group));
                }
            }
            None => {
                let mut text = from.to_owned();
                let out = TextField::new(label, Bind::given(text.clone())).id_salt(("style_mapping_name", at)).show(ui);
                for event in out.events {
                    event.apply(&mut text);
                }
                if text != from {
                    next["from"] = json!(text);
                }
            }
        }
        Text::new("→").id_salt(("style_mapping_arrow", at)).shade(Shade::Muted).show(ui);
        // The type of the source decides; of a name typed in, the type of what it is mapped to.
        let entries = choices(own, kind, source.is_some().then_some(group), lang);
        let label = named("Mapped style or group {n}");
        if let Some((is_group, name)) = picker(ui, ("style_mapping_to", at), label, &coded(group, to), &entries, or_name(to)) {
            (next["to"], next["group"]) = (json!(name), json!(is_group));
        }
        let label = named("Delete mapping {n}");
        let delete = IconButton::new(IconSpec::svg(IconId::new("trash")))
            .id_salt(("style_mapping_delete", at))
            .size(craft_theme::ControlSize::Sm)
            .label(label.clone())
            .tooltip(TooltipSpec::new(label));
        deleted |= delete.show(ui).clicked();
    });
    (!deleted).then_some(next)
}

/// A picker over the draft string `key` under its label.
fn pick(ui: &mut Ui, d: &mut Dialog, key: &'static str, label: String, entries: &[Entry<String>]) {
    let value = d.s(key);
    field(ui, &label, key, |ui| {
        let picker = Select::new(label.clone(), Bind::given(value.clone()), entries).keeps_name(true).id_salt(("style_mapping_pick", key));
        if let Some(next) = picker.show(ui).events.committed().filter(|next| **next != value).cloned() {
            d.fields.insert(key.into(), json!(next));
        }
    });
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    if d.fields.remove(RESET).is_some_and(|pressed| pressed == true) {
        set_rules(d, current(d), Vec::new());
    }
    let Some(own) = app.session.active().map(|st| std::sync::Arc::clone(&st.doc)) else { return Some(false) };
    let names: Vec<Entry<String>> = sources(d)
        .iter()
        .map(|s| {
            let (id, name) = (s["source"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default());
            Entry::new(id.to_owned(), if id.is_empty() { tr(&lang, "This Document").to_owned() } else { name.to_owned() })
        })
        .collect();
    let kinds: Vec<Entry<String>> = [StyleKind::Paragraph, StyleKind::Character, StyleKind::Object, StyleKind::Table, StyleKind::Cell]
        .into_iter()
        .map(|kind| Entry::new(kind.id().to_owned(), tr(&lang, style_type(kind)).to_owned()))
        .collect();
    Stack::new().id_salt("style_mapping").fill_width().show(ui, |ui, _| {
        pick(ui, d, SOURCE, tr(&lang, "Source Document").to_owned(), &names);
        pick(ui, d, KIND, tr(&lang, "Style Type").to_owned(), &kinds);
        let (source, kind) = (d.s(SOURCE), StyleKind::parse(&d.s(KIND)).unwrap_or(StyleKind::Paragraph));
        let slot = current(d);
        let open = |st: &&DocState| st.doc.link_id == source;
        let from = if source.is_empty() { Some(&*own) } else { app.session.documents().iter().find(open).map(|st| &*st.doc) };
        let before = rules_at(d, &slot).to_vec();
        let mut after: Vec<Value> = Vec::with_capacity(before.len());
        Stack::new().id_salt(("style_mapping_rows", slot.clone())).fill_width().scroll(Scroll::vertical()).room_height(260.0).show(ui, |ui, _| {
            // The body can run more than once in a pass: each run makes the rows anew.
            after.clear();
            after.extend(before.iter().enumerate().filter_map(|(at, rule)| row(ui, at, rule, from, &own, kind, &lang)));
        });
        if before.is_empty() {
            Text::new(tr(&lang, "Styles are matched by name.").to_owned()).id_salt("style_mapping_none").shade(Shade::Muted).show(ui);
        }
        let new = Button::new(tr(&lang, "New Style Mapping").to_owned()).id_salt("style_mapping_new").enabled(before.len() < MOST);
        if new.show(ui).clicked() {
            after.push(json!({"from": "", "to": ""}));
        }
        if after != before {
            set_rules(d, slot, after);
        }
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(status).id_salt("style_mapping_status").shade(Shade::Muted).show(ui);
        }
    });
    None
}

/// The name of a kind of style (an i18n key).
fn style_type(kind: StyleKind) -> &'static str {
    match kind {
        StyleKind::Paragraph => "Paragraph",
        StyleKind::Character => "Character",
        StyleKind::Object => "Object",
        StyleKind::Cell => "Cell",
        StyleKind::Table => "Table",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(rules: Value) -> Dialog {
        Dialog::new(ID, json!({SOURCE: "ab", KIND: "paragraph", SOURCES: [], SHOWN: {"paragraph old": [{"from": "A", "to": "A"}]}, RULES: rules}))
    }

    /// Only the lists that were changed are looked at: what a document holds already never keeps OK off.
    #[test]
    fn an_unfinished_row_keeps_ok_off_and_untouched_rules_do_not() {
        let old = json!([{"from": "A", "to": "A"}]);
        let with = |rules: Value| draft(json!({"paragraph old": old, "paragraph ab": rules}));
        assert_eq!(problem(&with(json!([])), ""), None);
        assert_eq!(
            problem(&with(json!([{"from": "Body", "to": "Text"}, {"from": "Body", "to": "Text", "group": true}])), ""),
            None,
            "a style and a group"
        );
        for rules in [
            json!([{"from": "Body", "to": ""}]),
            json!([{"from": "Body", "to": "Body"}]),
            json!([{"from": "Body", "to": "X"}, {"from": "Body", "to": "Y"}]),
        ] {
            assert!(problem(&with(rules.clone()), "").is_some(), "{rules}");
        }
        assert_eq!(changed(&with(json!([{"from": "Body", "to": "Text"}]))), ["paragraph ab"]);
    }
}
