//! Custom Style Mapping (`styleMapping`): which styles of the document take the place of another document's in content that
//! is placed or linked from there. It opens from the Content Conveyor and from Link Options, which it brings back.

use super::frame_forms::{field, message, unless};
use super::framework::Form;
use super::graphic_import::keep;
use super::relink_forms::same_document;
use super::{Dialog, content_options};
use crate::DesignApp;
use crate::i18n::tr;
use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection, SelectionChange};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, ColumnSpec, EditResponse, Entry, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
    clicked, pressed,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::ListRow;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::runtime::measure;
use craft_ui_widgets::table::Table;
use craft_ui_widgets::text::TextField;
use designcraft_doc::{Document, StyleKind};
use designcraft_engine::DocState;
use egui::Ui;
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};

pub(crate) const ID: &str = "styleMapping";
pub(crate) const FORM: Form = Form::new(form).width(600.0).opens_at_width().footer(counts).initial_focus(Initial::First).alt_reset(RESET);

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
/// The selected row of the table, which Delete takes out; not there while none is.
const ROW: &str = "_row";
/// The table is to scroll to the selected row.
const REVEAL: &str = "_reveal";
/// The most rows, as the engine takes them.
const MOST: usize = 200;
/// The rows the table has room for: at the least, and before it scrolls.
const ROWS_SHOWN: (u16, u16) = (5, 9);
/// The narrowest column that still tells style names apart.
const COLUMN_MIN: f32 = 140.0;
/// The kinds of style that take rules, in the order of the menu. Object styles are matched by name only.
const KINDS: [StyleKind; 4] = [StyleKind::Paragraph, StyleKind::Character, StyleKind::Table, StyleKind::Cell];

const FROM: ColumnKey = ColumnKey::new("from");
const TO: ColumnKey = ColumnKey::new("to");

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

/// Whether `rule` has a style on both sides.
fn complete(rule: &Value) -> bool {
    let has = |side: &str| rule[side].as_str().is_some_and(|name| !name.trim().is_empty());
    has("from") && has("to")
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
            if !complete(rule) {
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

/// What the pickers of the table choose from.
struct Lists {
    /// The styles and groups of the document the content comes from; `None` while it isn't open, when a name is typed.
    source: Option<Vec<Entry<String>>>,
    /// This document's.
    all: Vec<Entry<String>>,
    styles: Vec<Entry<String>>,
    groups: Vec<Entry<String>>,
}

impl Lists {
    fn of(source: Option<&Document>, own: &Document, kind: StyleKind, lang: &str) -> Self {
        Lists {
            source: source.map(|source| choices(source, kind, None, lang)),
            all: choices(own, kind, None, lang),
            styles: choices(own, kind, Some(false), lang),
            groups: choices(own, kind, Some(true), lang),
        }
    }

    /// What a rule can map to. The type of the source decides; of a name typed in, the type of what it is mapped to.
    fn mapped(&self, group: bool) -> &[Entry<String>] {
        match (&self.source, group) {
            (None, _) => &self.all,
            (Some(_), true) => &self.groups,
            (Some(_), false) => &self.styles,
        }
    }
}

fn picker<'a>(salt: (&'static str, usize), label: String, value: &str, entries: &'a [Entry<String>], none: String) -> Select<'a, String> {
    let known = entries.iter().any(|entry| entry.value().is_some_and(|held| held == value));
    // The wheel over a row scrolls the table.
    let picker = Select::new(label, Bind::given(value.to_owned()), entries).keeps_name(true).searchable().no_wheel_picking().id_salt(salt);
    if known { picker } else { picker.placeholder(none) }
}

/// The style or group a picker over `value` was set to in this pass, and whether it is a group.
fn picked(out: &EditResponse<String>, value: &str) -> Option<(bool, String)> {
    let next = out.events.committed().filter(|next| *next != value)?;
    Some((next.starts_with('g'), next.get(1..)?.to_owned()))
}

/// The rows of the table, by their names for a screen reader.
struct Rows(Vec<String>);

impl DisplayOrder<usize> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|name| Cow::Borrowed(name.as_str()))
    }
}

impl ItemSource<usize> for Rows {}

/// The table: a row for each rule, with a picker for the source's style or group and one for this document's. `slot`
/// names the list the rules are from. Changes `rules` and the `selected` row; a row whose picker is used becomes that.
fn table(ui: &mut Ui, slot: &str, rules: &mut [Value], selected: &mut Option<usize>, reveal: bool, lists: &Lists, lang: &str) {
    let text = |text: &str| tr(lang, text).to_owned();
    let side = |rule: &Value, side: &str| rule[side].as_str().unwrap_or_default().to_owned();
    // A name that is gone from its document stays readable.
    let or_choose = |name: String| if name.is_empty() { text("Choose…") } else { name };
    let row_name = text("{from} to {to}");
    let named = |rule: &Value| row_name.replace("{from}", &or_choose(side(rule, "from"))).replace("{to}", &or_choose(side(rule, "to")));
    let rows = Rows(rules.iter().map(named).collect());
    let columns = vec![
        ColumnSpec::new(FROM, text("Source Style or Style Group"), ColumnWidth::fill_at_least(1.0, COLUMN_MIN)),
        ColumnSpec::new(TO, text("Mapped Style or Style Group"), ColumnWidth::fill_at_least(1.0, COLUMN_MIN)),
    ];
    let edits: RefCell<Vec<(usize, Value)>> = RefCell::default();
    let used: Cell<Option<usize>> = Cell::default();
    let mut table = Table::<usize>::new(text("Style Mappings"), columns)
        .id_salt(("style_mapping_table", slot.to_owned()))
        .select(SelectMode::Single)
        .min_rows(ROWS_SHOWN.0)
        .max_rows(ROWS_SHOWN.1)
        .sizing(Sizing::FillWidth)
        .empty(text("No mappings"))
        .selection(Bind::given(selected.map_or_else(Selection::default, Selection::single)));
    if let Some(at) = selected.filter(|_| reveal) {
        table = table.reveal(at);
    }
    let shown: &[Value] = rules;
    let out = table.show_items(ui, &rows, &mut |key, icx| {
        let at = *key;
        let (Some(rule), Some(name)) = (shown.get(at), rows.0.get(at)) else { return ListRow::spacer() };
        let (from, to, group) = (side(rule, "from"), side(rule, "to"), rule["group"] == true);
        let (edits, used) = (&edits, &used);
        let n = (at + 1).to_string();
        let row = ListRow::new(name.clone()).cells(icx.cells());
        let label = text("Source style or group {n}").replace("{n}", &n);
        let row = match &lists.source {
            Some(entries) => {
                let value = coded(group, &from);
                row.cell_field(FROM, picker(("style_mapping_from", at), label, &value, entries, or_choose(from)), move |out| {
                    if let Some((is_group, name)) = picked(&out, &value) {
                        let mut next = rule.clone();
                        if is_group != group {
                            next["to"] = json!("");
                        }
                        (next["from"], next["group"]) = (json!(name), json!(is_group));
                        edits.borrow_mut().push((at, next));
                    }
                    if pressed(&out.response) || clicked(&out.response) {
                        used.set(Some(at));
                    }
                })
            }
            None => row.cell_field(FROM, TextField::new(label, Bind::given(from.clone())).id_salt(("style_mapping_name", at)), move |out| {
                let mut typed = from.clone();
                for event in &out.events {
                    event.apply(&mut typed);
                }
                if typed != from {
                    let mut next = rule.clone();
                    next["from"] = json!(typed);
                    edits.borrow_mut().push((at, next));
                }
                if pressed(&out.response) || clicked(&out.response) {
                    used.set(Some(at));
                }
            }),
        };
        let label = text("Mapped style or group {n}").replace("{n}", &n);
        let value = coded(group, &to);
        row.cell_field(TO, picker(("style_mapping_to", at), label, &value, lists.mapped(group), or_choose(to)), move |out| {
            if let Some((is_group, name)) = picked(&out, &value) {
                let mut next = rule.clone();
                (next["to"], next["group"]) = (json!(name), json!(is_group));
                edits.borrow_mut().push((at, next));
            }
            if pressed(&out.response) || clicked(&out.response) {
                used.set(Some(at));
            }
        })
    });
    for event in out.events {
        if let CollectionEvent::Selection { change, .. } = event {
            *selected = match change {
                SelectionChange::Set(keys) => keys.last().copied(),
                SelectionChange::Clear => None,
                _ => *selected,
            };
        }
    }
    let edits = edits.into_inner();
    // The controls of a row take their own presses, so the table doesn't select the row for them.
    *selected = edits.last().map(|(at, _)| *at).or(used.get()).or(*selected).filter(|at| *at < rules.len());
    for (at, next) in edits {
        if let Some(rule) = rules.get_mut(at) {
            *rule = next;
        }
    }
}

/// The dialog's foot: how many mappings content of the chosen document has, in all and of each type.
fn counts(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.as_str();
    let source = d.s(SOURCE);
    let of = |kind: StyleKind| rules_at(d, &slot(&source, kind.id())).iter().filter(|rule| complete(rule)).count();
    let types: Vec<(StyleKind, usize)> = KINDS.into_iter().map(|kind| (kind, of(kind))).filter(|(_, n)| *n > 0).collect();
    let all: usize = types.iter().map(|(_, n)| n).sum();
    let mut text = tr(lang, "Mappings: {n}").replace("{n}", &all.to_string());
    if !types.is_empty() {
        let types: Vec<String> = types.iter().map(|(kind, n)| format!("{}: {n}", tr(lang, style_type(*kind)))).collect();
        text = format!("{text} ({})", types.join(", "));
    }
    message(ui, &text);
}

/// A picker over the draft string `key` under its label.
fn pick(ui: &mut Ui, d: &mut Dialog, key: &'static str, label: String, entries: &[Entry<String>]) {
    let value = d.s(key);
    field(ui, &label, key, |ui| {
        let picker = Select::new(label.clone(), Bind::given(value.clone()), entries).keeps_name(true).id_salt(("style_mapping_pick", key));
        if let Some(next) = picker.show(ui).events.committed().filter(|next| **next != value).cloned() {
            d.fields.insert(key.into(), json!(next));
            // The other list has rows of its own.
            d.fields.remove(ROW);
        }
    });
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    if d.fields.remove(RESET).is_some_and(|pressed| pressed == true) {
        set_rules(d, current(d), Vec::new());
        d.fields.remove(ROW);
    }
    let Some(own) = app.session.active().map(|st| std::sync::Arc::clone(&st.doc)) else { return Some(false) };
    let names: Vec<Entry<String>> = sources(d)
        .iter()
        .map(|s| {
            let (id, name) = (s["source"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default());
            Entry::new(id.to_owned(), if id.is_empty() { tr(&lang, "This Document").to_owned() } else { name.to_owned() })
        })
        .collect();
    let kinds = KINDS.map(|kind| Entry::new(kind.id().to_owned(), tr(&lang, style_type(kind)).to_owned()));
    Stack::new().id_salt("style_mapping").fill_width().show(ui, |ui, _| {
        pick(ui, d, SOURCE, tr(&lang, "Source Document").to_owned(), &names);
        pick(ui, d, KIND, tr(&lang, "Style Type").to_owned(), &kinds);
        let (source, kind) = (d.s(SOURCE), StyleKind::parse(&d.s(KIND)).unwrap_or(StyleKind::Paragraph));
        let slot = current(d);
        let open = |st: &&DocState| st.doc.link_id == source;
        let from = if source.is_empty() { Some(&*own) } else { app.session.documents().iter().find(open).map(|st| &*st.doc) };
        let before = rules_at(d, &slot).to_vec();
        let mut after = before.clone();
        let mut at = d.n(ROW).map(|at| at as usize).filter(|at| *at < before.len());
        let reveal = d.fields.contains_key(REVEAL);
        table(ui, &slot, &mut after, &mut at, reveal, &Lists::of(from, &own, kind, &lang), &lang);
        // A run that only measures scrolls nothing.
        if reveal && !ui.is_sizing_pass() && !measure::active(ui.ctx()) {
            d.fields.remove(REVEAL);
        }
        Row::new().id_salt("style_mapping_buttons").fill_width().wrap(true).show(ui, |ui, _| {
            let new = Button::new(tr(&lang, "New Style Mapping").to_owned()).id_salt("style_mapping_new").enabled(before.len() < MOST);
            if new.show(ui).clicked() {
                at = Some(after.len());
                after.push(json!({"from": "", "to": ""}));
                d.fields.insert(REVEAL.into(), json!(true));
            }
            let none = at.is_none().then_some("Select a mapping first");
            let delete = unless(Button::new(tr(&lang, "Delete").to_owned()).id_salt("style_mapping_delete"), none, &lang);
            if delete.show(ui).clicked()
                && let Some(gone) = at.filter(|at| *at < after.len())
            {
                after.remove(gone);
                // The next row takes its place, so that Delete goes on from there.
                at = after.len().checked_sub(1).map(|last| gone.min(last));
            }
            let note = tr(&lang, "Styles without a mapping are matched by name.").to_owned();
            Text::new(note).id_salt("style_mapping_note").shade(Shade::Muted).show(ui);
        });
        match at {
            Some(at) => drop(d.fields.insert(ROW.into(), json!(at))),
            None => drop(d.fields.remove(ROW)),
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
    use crate::dialogs::table_layout_kit as kit;
    use egui::accesskit::Role;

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

    /// Delete acts on the selected row, which is the one whose picker was used last, and is off while there is none.
    /// The foot counts what is left.
    #[test]
    fn delete_takes_out_the_selected_row_and_the_foot_counts_the_rest() {
        let mut app = kit::app(1, false);
        for name in ["Body", "Quote", "Text"] {
            app.run("style.paragraph.create", json!({"name": name})).unwrap();
        }
        let rules = json!([{"from": "Body", "to": "Text"}, {"from": "Quote", "to": "Text"}]);
        app.run("style.mapping.set", json!({"kind": "paragraph", "rules": rules})).unwrap();
        app.run("app.customStyleMapping", json!({})).unwrap();
        let mut h = kit::harness(app);
        let left = |h: &egui_kittest::Harness<'_, DesignApp>| -> Vec<String> {
            let d = kit::draft(h);
            rules_at(d, &current(d)).iter().map(|rule| rule["from"].as_str().unwrap().to_owned()).collect()
        };
        assert!(kit::disabled(&h, &[Role::Button], "Delete", 0));
        assert!(kit::shows(&h, "Mappings: 2 (Paragraph: 2)"));
        kit::pick(&mut h, "Mapped style or group 1", "Quote");
        kit::click(&mut h, &[Role::Button], "Delete", 0);
        assert_eq!(left(&h), ["Quote"]);
        assert!(kit::shows(&h, "Mappings: 1 (Paragraph: 1)"));
        kit::click(&mut h, &[Role::Button], "New Style Mapping", 0);
        assert!(kit::shows(&h, "Mappings: 1 (Paragraph: 1)"), "a row without styles is no mapping yet");
        kit::click(&mut h, &[Role::Button], "Delete", 0);
        assert_eq!(left(&h), ["Quote"], "the new row was the selected one");
        kit::click(&mut h, &[Role::Button], "Delete", 0);
        assert!(left(&h).is_empty() && kit::disabled(&h, &[Role::Button], "Delete", 0));
    }
}
