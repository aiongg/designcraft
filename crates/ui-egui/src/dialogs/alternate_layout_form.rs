//! Layout › Create Alternate Layout…: a copy of a layout's pages at another size. The form edits a draft; OK runs
//! `layout.createAlternate` once, as one undo step, and goes to the new layout.

use craft_behavior::Mixed;
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Show as _, ShowContainer as _, Validity, announce};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::Message;
use craft_ui_widgets::runtime::focus::{self, FocusTarget};
use craft_ui_widgets::text::TextField;
use designcraft_doc::build::PRESETS;
use designcraft_doc::{Document, Intent, LayoutRange, LiquidRule, SpreadRef};
use designcraft_tools::liquid_rule_label;
use egui::Ui;
use serde_json::{Value, json};

use super::Dialog;
use super::document_forms::orientation_entries;
use super::frame_forms::{check, field, message, select};
use super::framework::Form;
use super::layout_forms::checked_measure_field;
use crate::DesignApp;
use crate::i18n::tr;
use crate::page_rules::LIQUID_RULES;

/// The dialog's id.
pub(crate) const ID: &str = "cmd:layout.createAlternate";
pub(crate) const FORM: Form = Form::new(form).width(440.0);

/// The shortest and the longest side of a page, in points.
const SIDES: (f64, f64) = (1.0, 15_552.0);
/// The value of the Liquid Page Rule that keeps each page's own.
const PRESERVE: &str = "preserve";
const NAME_LENGTH: usize = 100;

// Draft fields besides the command's parameters.
/// The source layout, as an index: two layouts can have one name.
const SOURCE: &str = "_source";
/// The name the dialog gave the layout, which follows the size until the name is edited.
const AUTO_NAME: &str = "_autoName";
/// The field OK was refused for, with the reason in `status`; empty when it is none of them.
const REFUSED: &str = "_refused";
/// The field that still has to take the keyboard after a refusal.
const FOCUS: &str = "_focus";
/// Whether the hint about pages without a rule shows.
const HINT_SHOWN: &str = "_hintShown";

const NO_RULE: &str = "The source pages have no liquid page rule, so objects keep their size and place.";
const TIP: &str = "Tip: set a Liquid Page Rule on the source pages before creating alternate layouts.";
const LIMITED: &str = "Limited to 15552 pt";
const NOT_A_NAME: &str = "A layout name has 1 to 100 characters.";
const NOT_A_MEASURE: &str = "Enter a measure, such as 1024 pt or 210 mm.";
const REFLOW: &str = "Remove forced line breaks, discretionary hyphens and manual kerning in the new layout's text.";

/// The options of the last layout made, which the next dialog of the session starts with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Options {
    rule: String,
    link_stories: bool,
    copy_text_styles: bool,
    smart_text_reflow: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { rule: PRESERVE.into(), link_stories: true, copy_text_styles: false, smart_text_reflow: false }
    }
}

/// Opens the dialog on layout `source` of the active document, or on the one of the page in view.
pub(crate) fn open(app: &mut DesignApp, source: Option<usize>) {
    super::end_open_dialog_preview(app);
    if app.session.active().is_none() {
        return;
    }
    let d = dialog(app, source.map_or(Value::Null, |k| json!({"from": k})));
    super::replace_dialog(app, d);
}

/// The dialog on the active document with the fields `given` (an object) over its defaults.
pub(crate) fn dialog(app: &DesignApp, given: Value) -> Dialog {
    let options = app.ui.alternate_layout.clone().unwrap_or_default();
    let mut d = Dialog::new(ID, json!({"rule": options.rule, "linkStories": options.link_stories}));
    d.fields.insert("copyTextStyles".into(), json!(options.copy_text_styles));
    d.fields.insert("smartTextReflow".into(), json!(options.smart_text_reflow));
    d.unit = super::doc_unit(app);
    let mut given = given.as_object().cloned().unwrap_or_default();
    if let Some(st) = app.session.active() {
        d.document = Some((st.uid, st.identity_epoch));
        let layouts = st.doc.layouts();
        let named = match given.remove("from") {
            Some(Value::String(name)) => layouts.iter().position(|l| l.name == name),
            Some(Value::Number(n)) => n.as_u64().and_then(|k| usize::try_from(k).ok()).filter(|k| *k < layouts.len()),
            _ => None,
        };
        let in_view = || crate::canvas::current_page(app).map_or(0, |abs| crate::panels::pages::layout_index(&layouts, abs));
        seed(&mut d, &st.doc, &layouts, named.unwrap_or_else(in_view));
    }
    let preset = given.remove("preset");
    let orientation = given.remove("orientation");
    let sized = given.contains_key("width") || given.contains_key("height");
    for (key, value) in given {
        if let Some(points) = value.as_f64().filter(|_| matches!(key.as_str(), "width" | "height")) {
            d.set_measure(&key, points);
        } else {
            d.fields.insert(key, value);
        }
    }
    if sized {
        d.fields.insert("preset".into(), json!(size(&d).map_or("", preset_of)));
        rename(&mut d);
    }
    if let Some(p) = preset.as_ref().and_then(Value::as_str).and_then(|name| PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name))) {
        set_size(&mut d, (p.width, p.height), p.name);
    }
    let turned = match (orientation.as_ref().and_then(Value::as_str), size(&d)) {
        (Some("portrait"), Some((width, height))) if width > height => Some((height, width)),
        (Some("landscape"), Some((width, height))) if width < height => Some((height, width)),
        _ => None,
    };
    if let Some(turned) = turned {
        let preset = d.s("preset");
        set_size(&mut d, turned, &preset);
    }
    d
}

/// Makes layout `k` the source: the size of its first page turned to the other orientation, and a name after it.
fn seed(d: &mut Dialog, doc: &Document, layouts: &[LayoutRange], k: usize) {
    let Some(source) = layouts.get(k) else { return };
    let (width, height) = doc.page(source.start).map_or((doc.settings.page_width, doc.settings.page_height), |page| (page.width, page.height));
    d.fields.insert("from".into(), json!(source.name));
    d.fields.insert(SOURCE.into(), json!(k));
    set_size(d, (height, width), preset_of((height, width)));
}

/// The preset of exactly this size and orientation; empty when there is none.
fn preset_of((width, height): (f64, f64)) -> &'static str {
    PRESETS.iter().find(|p| (p.width - width).abs() < 0.01 && (p.height - height).abs() < 0.01).map_or("", |p| p.name)
}

fn size(d: &Dialog) -> Option<(f64, f64)> {
    let side = |key: &str| d.m(key).filter(|points| points.is_finite());
    side("width").zip(side("height"))
}

/// Shows a size that was seeded, picked or turned.
fn set_size(d: &mut Dialog, (width, height): (f64, f64), preset: &str) {
    for (key, points) in [("width", width), ("height", height)] {
        d.set_measure(key, points);
        d.fields.remove(&limited(key));
    }
    d.fields.insert("preset".into(), json!(preset));
    accept(d, "width");
    accept(d, "height");
    rename(d);
}

/// Names the layout after its source and orientation, unless the name was edited.
fn rename(d: &mut Dialog) {
    let Some((width, height)) = size(d) else { return };
    if d.s("name") != d.s(AUTO_NAME) {
        return;
    }
    let source: String = d.s("from").chars().take(NAME_LENGTH - 2).collect();
    let name = json!(format!("{source} {}", if width > height { "H" } else { "V" }));
    d.fields.insert(AUTO_NAME.into(), name.clone());
    d.fields.insert("name".into(), name);
}

/// The draft flag that says the side `key` was longer than a page can be.
fn limited(key: &str) -> String {
    format!("_{key}Limited")
}

/// Withdraws the refusal of field `key`, which has another value now.
fn accept(d: &mut Dialog, key: &str) {
    if d.s(REFUSED) == key {
        d.fields.remove(REFUSED);
        d.fields.remove("status");
    }
}

/// Whether no page of `layout` has a page rule in effect.
fn has_no_rule(doc: &Document, layout: &LayoutRange) -> bool {
    let rule = |abs: usize| doc.page_loc(abs).map(|(si, pi)| doc.effective_page_rule(SpreadRef::Doc(si), pi));
    (layout.start..layout.end).filter_map(rule).all(|rule| rule == LiquidRule::Off)
}

/// The source layout the draft names, while the document still has it.
fn source_of(d: &Dialog, doc: &Document) -> Option<(usize, LayoutRange)> {
    let k = usize::try_from(d.fields.get(SOURCE)?.as_u64()?).ok()?;
    doc.layouts().into_iter().nth(k).map(|layout| (k, layout))
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let lang = lang.as_str();
    let doc = app.session.active().map(|st| st.doc.clone())?;
    let caption = |s: &str| tr(lang, s).to_string();
    Stack::new().id_salt("alternate_layout").fill_width().show(ui, |ui, _| {
        FieldGroup::new(caption("Create Alternate Layout…").trim_end_matches('…').to_owned()).id_salt("alternate_layout_fields").show(ui, |ui, _| {
            name_field(ui, d, lang);
            source_field(ui, d, lang, &doc);
            preset_field(ui, d, lang);
            side_field(ui, d, lang, "width", "Width:");
            side_field(ui, d, lang, "height", "Height:");
            orientation_field(ui, d, lang);
            let mut rules = vec![(PRESERVE.to_owned(), caption("Preserve Existing"))];
            rules.extend(LIQUID_RULES.iter().map(|rule| (rule_key(*rule), caption(liquid_rule_label(*rule)))));
            field(ui, &caption("Liquid Page Rule:"), "rule", |ui| select(ui, d, "rule", &caption("Liquid Page Rule:"), &rules, true));
        });
        let no_rule = d.s("rule") == PRESERVE && source_of(d, &doc).is_some_and(|(_, source)| has_no_rule(&doc, &source));
        notice(ui, d, HINT_SHOWN, no_rule, tr(lang, NO_RULE));
        check(ui, d, "linkStories", &caption("Link Stories"), true);
        check(ui, d, "copyTextStyles", &caption("Copy Text Styles to New Style Group"), true);
        check(ui, d, "smartTextReflow", &caption("Smart Text Reflow"), true);
        message(ui, tr(lang, REFLOW));
        let status = d.s("status");
        if !status.is_empty() && d.s(REFUSED).is_empty() {
            message(ui, tr(lang, &status));
        }
    });
    None
}

/// The name of `rule` in the command.
fn rule_key(rule: LiquidRule) -> String {
    json!(rule).as_str().unwrap_or_default().to_owned()
}

/// Why OK was refused for field `key`; empty when it wasn't.
fn refusal(d: &Dialog, lang: &str, key: &str) -> String {
    if d.s(REFUSED) == key { tr(lang, &d.s("status")).to_string() } else { String::new() }
}

/// Gives the field `key`, drawn as `id`, the keyboard after a refusal. A measuring run moves no focus, so the request
/// stays until a run takes it.
fn take_focus(ui: &Ui, d: &mut Dialog, key: &str, id: egui::Id) {
    if d.s(FOCUS) == key && focus::request(ui.ctx(), FocusTarget::Id(id)) {
        d.fields.remove(FOCUS);
    }
}

fn name_field(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    let label = tr(lang, "Name:").to_string();
    field(ui, &label, "name", |ui| {
        let current = d.s("name");
        let value = Bind::given(current.clone()).check_with(refusal(d, lang, "name"), |refused: &String, _: &String| {
            if refused.is_empty() { Validity::Ok } else { Validity::Error(Message::new(refused.clone())) }
        });
        let out = TextField::new(label.clone(), value).id_salt("alternate_layout_name").limit(None::<usize>).show(ui);
        take_focus(ui, d, "name", out.response.id);
        if let Some(next) = out.events.landed().filter(|next| **next != current).cloned() {
            d.fields.insert("name".into(), json!(next));
            accept(d, "name");
        }
    });
}

/// From Source Pages: another layout brings its size, turned, and the name after it.
fn source_field(ui: &mut Ui, d: &mut Dialog, lang: &str, doc: &Document) {
    let layouts = doc.layouts();
    let entries: Vec<Entry<usize>> = layouts.iter().enumerate().map(|(k, l)| Entry::new(k, l.name.clone())).collect();
    let current = source_of(d, doc).map_or(0, |(k, _)| k);
    let label = tr(lang, "From Source Pages:").to_string();
    field(ui, &label, "from", |ui| {
        let out = Select::new(label.clone(), Bind::given(current), &entries).id_salt("alternate_layout_from").show(ui);
        if let Some(next) = out.events.committed().copied().filter(|next| *next != current) {
            seed(d, doc, &layouts, next);
        }
    });
}

/// Page Size: Custom and the presets, each under its intent. A preset is turned to the orientation the dialog has.
fn preset_field(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    let mut entries = vec![Entry::new(String::new(), tr(lang, "Custom").to_owned())];
    let mut last = None;
    for preset in PRESETS {
        if last.replace(preset.intent) != Some(preset.intent) {
            let intent = match preset.intent {
                Intent::Print => "Print",
                Intent::Web => "Web",
                Intent::Mobile => "Mobile",
            };
            entries.push(Entry::heading(tr(lang, intent).to_owned()));
        }
        entries.push(Entry::new(preset.name.to_owned(), tr(lang, preset.name).to_owned()));
    }
    let label = tr(lang, "Page Size:").to_string();
    field(ui, &label, "preset", |ui| {
        let current = d.s("preset");
        let out = Select::new(label.clone(), Bind::given(current.clone()), &entries).id_salt("alternate_layout_preset").show(ui);
        let Some(next) = out.events.committed().cloned().filter(|next| *next != current) else { return };
        match PRESETS.iter().find(|p| p.name == next) {
            Some(p) => {
                let turned = size(d).is_some_and(|(w, h)| (w > h && p.width < p.height) || (w < h && p.width > p.height));
                set_size(d, if turned { (p.height, p.width) } else { (p.width, p.height) }, p.name);
            }
            None => {
                d.fields.insert("preset".into(), json!(""));
            }
        }
    });
}

/// Width or Height. Another measure makes the size a custom one; one longer than a page can be is cut when the field is
/// left, which a note under it says.
fn side_field(ui: &mut Ui, d: &mut Dialog, lang: &str, key: &str, label: &str) {
    let label = tr(lang, label).to_string();
    let refused = refusal(d, lang, key);
    let before = d.m(key);
    let mut editing = false;
    field(ui, &label, key, |ui| {
        if let Some(id) = checked_measure_field(ui, d, key, &label, &refused) {
            editing = ui.memory(|m| m.has_focus(id));
            take_focus(ui, d, key, id);
        }
    });
    let now = d.m(key);
    let same = before.zip(now).is_some_and(|(a, b)| (a - b).abs() < 1e-6) || (before.is_none() && now.is_none());
    if !same {
        d.fields.insert("preset".into(), json!(""));
        d.fields.remove(&limited(key));
        accept(d, key);
        rename(d);
    }
    let shown = !ui.is_sizing_pass() && !craft_ui_widgets::runtime::measure::active(ui.ctx());
    if shown && !editing {
        keep_in_range(ui, d, lang, key);
    }
    if d.b(&limited(key)) {
        message(ui, tr(lang, LIMITED));
    }
}

fn keep_in_range(ui: &Ui, d: &mut Dialog, lang: &str, key: &str) {
    let Some(points) = d.m(key).filter(|points| points.is_finite()) else { return };
    if points > SIDES.1 {
        d.set_measure(key, SIDES.1);
        d.fields.insert(limited(key), json!(true));
        announce(ui.ctx(), tr(lang, LIMITED).to_owned(), Politeness::Polite);
    } else if points < SIDES.0 {
        d.set_measure(key, SIDES.0);
    }
}

/// Portrait and Landscape. Neither is on for a square or while a side is no measure; the other one swaps the sides.
fn orientation_field(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    let sides = size(d);
    let current = match sides {
        Some((width, height)) if width > height => Mixed::Same("landscape".to_owned()),
        Some((width, height)) if width < height => Mixed::Same("portrait".to_owned()),
        _ => Mixed::Mixed,
    };
    let label = tr(lang, "Orientation:").to_string();
    field(ui, &label, "orientation", |ui| {
        let entries = orientation_entries(lang);
        let out = Segmented::new(label.clone(), Bind::given(current.clone()), &entries)
            .id_salt("alternate_layout_orientation")
            .enabled(sides.is_some())
            .show(ui);
        if out.events.committed().is_some_and(|next| Mixed::Same(next.clone()) != current)
            && let Some((width, height)) = sides
        {
            let preset = d.s("preset");
            set_size(d, (height, width), &preset);
        }
    });
}

/// `line` while `on`, said aloud when it appears; the draft field `shown` remembers that it did.
fn notice(ui: &mut Ui, d: &mut Dialog, shown: &str, on: bool, line: &str) {
    if on {
        message(ui, line);
    }
    if on == d.b(shown) || ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        return;
    }
    d.fields.insert(shown.into(), json!(on));
    if on {
        announce(ui.ctx(), line.to_owned(), Politeness::Polite);
    }
}

/// A field that can't be used, and why. The field is empty for a reason that is about none of them.
type Refusal = (&'static str, &'static str);

/// The command's parameters.
fn params(app: &DesignApp, d: &Dialog) -> Result<Value, Refusal> {
    let active = app.session.active().map(|st| (st.uid, st.identity_epoch));
    if d.document.is_some() && active != d.document {
        return Err(("", "The document the dialog opened on is no longer the active one"));
    }
    let name = d.s("name").trim().to_owned();
    if name.is_empty() || name.chars().count() > NAME_LENGTH {
        return Err(("name", NOT_A_NAME));
    }
    let side = |key: &'static str| -> Result<f64, Refusal> {
        let points = d.m(key).filter(|points| points.is_finite()).ok_or((key, NOT_A_MEASURE))?;
        Ok(points.clamp(SIDES.0, SIDES.1))
    };
    let mut p = json!({"name": name, "width": side("width")?, "height": side("height")?, "rule": d.s("rule")});
    for key in ["linkStories", "copyTextStyles", "smartTextReflow"] {
        p[key] = json!(d.b(key));
    }
    // By name, as a script reads it, unless another layout has the name too.
    let layouts = app.session.active().map(|st| st.doc.layouts()).unwrap_or_default();
    let from = d.s("from");
    p["from"] = match d.fields.get(SOURCE) {
        Some(k) if layouts.iter().filter(|l| l.name == from).count() > 1 => k.clone(),
        _ => json!(from),
    };
    Ok(p)
}

/// OK. A refusal keeps the dialog open with its reason shown and announced; the field it is about takes the focus.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let doc = app.session.active().map(|st| st.doc.clone());
    let no_rule = d.s("rule") == PRESERVE && doc.is_some_and(|doc| source_of(&d, &doc).is_some_and(|(_, source)| has_no_rule(&doc, &source)));
    let result = params(app, &d).map_err(|(field, why)| (field, why.to_owned()));
    match result.and_then(|p| app.run("layout.createAlternate", p).map_err(|e| ("", e))) {
        Ok(made) => {
            app.ui.alternate_layout = Some(Options {
                rule: d.s("rule"),
                link_stories: d.b("linkStories"),
                copy_text_styles: d.b("copyTextStyles"),
                smart_text_reflow: d.b("smartTextReflow"),
            });
            show_layout(app, &made);
            let lang = &app.ui.language;
            let mut said = crate::layout_report::created_sentences(lang, &d.s("from"), &made);
            if no_rule {
                said = format!("{said} {}", tr(lang, TIP));
            }
            app.status_announced(said);
            Ok(made)
        }
        Err((field, why)) => {
            d.fields.insert(REFUSED.into(), json!(field));
            d.fields.insert(FOCUS.into(), json!(field));
            d.fields.insert("status".into(), json!(why));
            d.announce_status = true;
            app.ui.dialog = Some(d);
            Err(why)
        }
    }
}

/// Goes to the first page of the new layout that isn't hidden.
fn show_layout(app: &mut DesignApp, made: &Value) {
    let number = |key: &str| made.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let (Some(first), Some(pages)) = (number("firstPage").and_then(|n| n.checked_sub(1)), number("pages")) else { return };
    let hidden = app.session.active().map(|st| st.doc.hidden_pages()).unwrap_or_default();
    if let Some(abs) = (first..first.saturating_add(pages)).find(|abs| !hidden.contains(abs)) {
        crate::canvas::show_page(app, abs);
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    const COMMAND: &str = "layout.createAlternate";
    const BUTTON: &[Role] = &[Role::Button];
    const CHECK: &[Role] = &[Role::CheckBox];
    const RADIO: &[Role] = &[Role::RadioButton];

    type Shown = Harness<'static, DesignApp>;

    /// A document of two pages of 600 × 800 pt whose ruler counts points; its layout is named "Print".
    fn print() -> DesignApp {
        let mut app = kit::app(1, false);
        app.run("file.new", json!({"pages": 2, "facingPages": false, "width": 600, "height": 800, "units": "points"})).unwrap();
        app.run("layout.alternate.options", json!({"layout": 0, "name": "Print"})).unwrap();
        app
    }

    fn opened(mut app: DesignApp) -> Shown {
        kit::open(&mut app, COMMAND);
        kit::harness(app)
    }

    /// The name, the source and the size the dialog shows, and its page size.
    fn shown(h: &Shown) -> (String, String, Option<(f64, f64)>, String) {
        let d = kit::draft(h);
        let size = size(d).map(|(w, h)| ((w * 100.0).round() / 100.0, (h * 100.0).round() / 100.0));
        (d.s("name"), d.s("from"), size, d.s("preset"))
    }

    fn on(h: &Shown, label: &str) -> bool {
        h.get_by_role_and_label(Role::RadioButton, label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    }

    fn document(h: &Shown) -> std::sync::Arc<Document> {
        h.state().session.doc().unwrap().doc.clone()
    }

    fn text(s: &str) -> String {
        s.to_owned()
    }

    /// Guards what the dialog opens on, from the menu and from the panel's menu of another layout, and that Cancel changes
    /// nothing.
    #[test]
    fn it_opens_on_the_source_turned_to_the_other_orientation() {
        let mut app = print();
        app.run(COMMAND, json!({"name": "Tablet H", "width": 1024, "height": 768})).unwrap();
        crate::canvas::go_to_page(&mut app, 0);
        let mut h = opened(app);
        let before = document(&h);
        let _ = h.get_by_role_and_label(Role::Dialog, "Create Alternate Layout");
        assert_eq!(shown(&h), (text("Print H"), text("Print"), Some((800.0, 600.0)), text("")));
        assert!(on(&h, "Landscape") && !on(&h, "Portrait"));
        assert!(kit::picker_shows(&h, "Page Size:", "Custom") && kit::picker_shows(&h, "Liquid Page Rule:", "Preserve Existing"));
        let d = kit::draft(&h);
        assert_eq!([d.b("linkStories"), d.b("copyTextStyles"), d.b("smartTextReflow")], [true, false, false]);
        kit::click(&mut h, BUTTON, "Cancel", 0);
        assert_eq!(document(&h), before);

        open(h.state_mut(), Some(1));
        kit::steps(&mut h, 3);
        assert_eq!(shown(&h), (text("Tablet H V"), text("Tablet H"), Some((768.0, 1024.0)), text("")));
        // Another source brings its own size, and the name after it.
        kit::pick(&mut h, "From Source Pages:", "Print");
        assert_eq!(shown(&h), (text("Print H"), text("Print"), Some((800.0, 600.0)), text("")));
    }

    #[test]
    fn page_size_orientation_and_typed_sides_follow_each_other() {
        let mut h = opened(print());
        let tablet = text("Tablet 1024 × 1366");
        kit::pick(&mut h, "Page Size:", &tablet);
        assert_eq!(shown(&h), (text("Print H"), text("Print"), Some((1366.0, 1024.0)), tablet.clone()), "turned to the orientation there is");
        kit::click(&mut h, RADIO, "Portrait", 0);
        assert_eq!(shown(&h), (text("Print V"), text("Print"), Some((1024.0, 1366.0)), tablet.clone()), "the name follows");
        kit::click(&mut h, RADIO, "Landscape", 0);
        assert_eq!(shown(&h).2, Some((1366.0, 1024.0)));
        kit::type_and_commit(&mut h, "Width:", 0, "900");
        assert_eq!(shown(&h), (text("Print V"), text("Print"), Some((900.0, 1024.0)), text("")), "a typed side makes a custom size");
        kit::type_and_commit(&mut h, "Name:", 0, "Mine");
        kit::type_and_commit(&mut h, "Width:", 0, "500");
        kit::type_and_commit(&mut h, "Height:", 0, "500");
        assert!(!on(&h, "Portrait") && !on(&h, "Landscape"), "a square has neither");
        kit::click(&mut h, RADIO, "Portrait", 0);
        assert_eq!(shown(&h), (text("Mine"), text("Print"), Some((500.0, 500.0)), text("")));

        assert!(!kit::shows(&h, LIMITED));
        kit::type_and_commit(&mut h, "Width:", 0, "20000");
        assert!(kit::shows(&h, LIMITED));
        assert_eq!(shown(&h).2, Some((15552.0, 500.0)));
        kit::click(&mut h, BUTTON, "OK", 0);
        let page = document(&h).page(2).map(|page| (page.width, page.height));
        assert_eq!(page, Some((15552.0, 500.0)));
    }

    #[test]
    fn what_cannot_be_used_keeps_the_dialog_open_and_takes_the_focus() {
        let mut h = opened(print());
        let before = document(&h);
        let undo = kit::undo_steps(&h);
        let long = "x".repeat(NAME_LENGTH + 1);
        for (field, typed, good, why) in [
            ("Height:", "abc", "300", NOT_A_MEASURE),
            ("Width:", "", "300", NOT_A_MEASURE),
            ("Name:", "  ", "Wide", NOT_A_NAME),
            ("Name:", long.as_str(), "Wide", NOT_A_NAME),
        ] {
            kit::type_into(&mut h, field, 0, typed);
            if typed.is_empty() {
                kit::key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
            }
            kit::click(&mut h, BUTTON, "OK", 0);
            assert!(h.state().ui.dialog.is_some(), "{field} {typed:?}: the dialog stays open");
            assert!(kit::shows(&h, why), "{field} {typed:?}: the reason shows");
            assert!(h.get_by_role_and_label(Role::TextInput, field).is_focused(), "{field} {typed:?}: the field takes the focus");
            assert_eq!(document(&h), before, "{field} {typed:?}");
            kit::type_and_commit(&mut h, field, 0, good);
            assert!(!kit::shows(&h, why), "{field}: another value withdraws the refusal");
        }
        assert_eq!(kit::undo_steps(&h), undo);
    }

    /// Guards the way from one size to the next: OK makes the layout in one undo step with the options shown, goes to it
    /// and says what was made, and the next dialog keeps the options but not the name or the size.
    #[test]
    fn ok_makes_the_layout_goes_to_it_and_the_next_dialog_keeps_the_options() {
        let mut app = print();
        let frame = json!({"rect": [36, 36, 300, 200], "content": "text", "text": "One\u{2028}two", "caret": false});
        app.run("frame.create", frame).unwrap();
        let mut h = opened(app);
        assert!(kit::shows(&h, NO_RULE), "no page has a rule");
        let undo = kit::undo_steps(&h);
        kit::click(&mut h, CHECK, "Smart Text Reflow", 0);
        kit::click(&mut h, CHECK, "Link Stories", 0);
        kit::pick(&mut h, "Page Size:", "Tablet 1024 × 1366");
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(kit::undo_steps(&h), undo + 1);
        assert_eq!(crate::canvas::current_page(h.state()), Some(2), "the view is on the new layout's first page");
        let made = "Alternate layout \"Print H\" created from \"Print\": 2 pages, 1366 × 1024 pt.";
        let want = format!("{made} Text reflow: 1 line break removed. {TIP}");
        assert_eq!(h.state().ui.status, want);
        let sent = kit::journal(&h, COMMAND).last().unwrap().1.clone();
        let options = [&sent["rule"], &sent["linkStories"], &sent["copyTextStyles"], &sent["smartTextReflow"]];
        assert_eq!(options, [&json!("preserve"), &json!(false), &json!(false), &json!(true)]);
        assert_eq!((&sent["name"], &sent["from"]), (&json!("Print H"), &json!("Print")));

        h.state_mut().run("liquid.pageRule", json!({"rule": "scale"})).unwrap();
        open(h.state_mut(), Some(0));
        kit::steps(&mut h, 3);
        assert_eq!(shown(&h), (text("Print H"), text("Print"), Some((800.0, 600.0)), text("")));
        let d = kit::draft(&h);
        assert_eq!([d.b("linkStories"), d.b("copyTextStyles"), d.b("smartTextReflow")], [false, false, true]);
        assert!(!kit::shows(&h, NO_RULE), "the pages have a rule now");
        kit::pick(&mut h, "Page Size:", "Mobile 390 × 844");
        kit::click(&mut h, BUTTON, "OK", 0);
        let names: Vec<String> = document(&h).layouts().into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["Print", "Print H", "Print H 2"]);
        assert!(!h.state().ui.status.contains(TIP), "{}", h.state().ui.status);
    }

    /// Guards `ui.dialog.open`: the dialog takes the parameters of the command, and every size by its name.
    #[test]
    fn automation_opens_it_with_the_commands_parameters() {
        let app = print();
        for preset in PRESETS {
            let d = dialog(&app, json!({"preset": preset.name, "name": "A", "rule": "scale", "from": "Print"}));
            assert_eq!((d.s("preset").as_str(), size(&d)), (preset.name, Some((preset.width, preset.height))));
            assert_eq!((d.s("name"), d.s("rule")), (text("A"), text("scale")));
        }
        let d = dialog(&app, json!({"width": 300, "height": 500, "orientation": "landscape"}));
        assert_eq!((size(&d), d.s("name")), (Some((500.0, 300.0)), text("Print H")));
    }
}
