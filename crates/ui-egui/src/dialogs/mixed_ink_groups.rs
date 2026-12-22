//! New Mixed Ink Group and Mixed Ink Group Options. A group's swatches are every combination of its inks' percentages:
//! an ink starts at Initial and takes Increment more, Repeat times. New Mixed Ink Group lists them on Preview Swatches
//! and changes nothing before OK. Percentages over 100 are limited only once the user agrees ([`LIMIT`]).
//!
//! The drafts' `inks` are [`GroupInk`]s; what the dialogs share with those of one mixed ink is in `mixed_inks`.

use std::borrow::Cow;
use std::sync::Arc;

use craft_behavior::{ColumnWidth, DisplayOrder, ItemSource};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing, TooltipSpec};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout::empty_cell;
use craft_ui_widgets::layout_components::{Grid, Row, Stack};
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::ContentPainterCx;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::runtime::focus::{FocusRequest, Initial};
use craft_ui_widgets::text::{NumberField, TextField};
use designcraft_color::mixed::{MAX_GROUP_SWATCHES, MAX_REPEAT, MixFault, SeriesFault, plan_group};
use designcraft_color::{Color, GroupInk, InkPart, InkRef, ProcessInk};
use designcraft_doc::{Document, Styles};
use egui::{Color32, Rect, Ui, Vec2};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::Dialog;
use super::color_forms::tr;
use super::framework::Form;
use super::mixed_inks::{
    self, CONVERSION_NOTE, INKS, InkChip, NO_SPOT_COLOR, available, fault, include_box, ink_color, ink_json, ink_list, ink_name, listed, mix_color,
    no_group, off, parts_text, percent, salt, state_line, with_ink,
};
use super::options::Refusal;
use super::swatch_forms::{action_due, bound, check_document, measuring, refuse, return_focus, run, say, settle_fields, takes_focus, text_param};
use super::text_forms::message;
use crate::DesignApp;
use crate::color_entry::srgba;
use crate::effects_dialog::form::edited;
use crate::i18n;
use crate::panels::swatches::{RowKey, counted, shown};
use crate::rtl::isolate;

pub(crate) const NEW_ID: &str = "newMixedInkGroup";
pub(crate) const OPTIONS_ID: &str = "mixedInkGroupOptions";
/// The question about percentages over 100. New Mixed Ink Group comes back from under it on Cancel.
pub(crate) const LIMIT_ID: &str = "mixedInkLimit";

const WIDTH: f32 = 460.0;

/// The draft field the Preview Swatches button sets.
const PREVIEW: &str = "previewSwatches";
/// The draft field the Convert Mixed Ink Swatches to Process button sets.
const CONVERT: &str = "convert";

pub(crate) const NEW_GROUP: Form = Form::new(new_group)
    .width(WIDTH)
    .actions(&[("Preview Swatches", PREVIEW)])
    .letters(&['p'])
    .blocked(|app, d| super::framework::blocked_by(app, new_refusal(d)))
    .actions_need_acceptance()
    .initial_focus(Initial::Field);
pub(crate) const GROUP_OPTIONS: Form =
    Form::new(group_options).width(WIDTH).blocked(|app, d| super::framework::blocked_by(app, options_refusal(d))).initial_focus(Initial::Field);
pub(crate) const LIMIT: Form = Form::new(limit).width(380.0).fixed_size().description(|app, _| tr(app, OVER));

const OVER: &str = "Some values are over 100%. Continue and limit them to 100%?";
const SERIES_FIXED: &str = "Set when the group was made";
const GROUP_RULE: &str = "A mixed ink group needs two inks, one of them a spot ink";

/// What the dialogs hold beside the draft's fields ([`Dialog::mixed_group`]).
#[derive(Debug)]
pub(crate) enum Held {
    Preview(Preview),
    /// The dialog under the question about percentages over 100.
    Under(Box<Dialog>),
}

/// What the group `of` (`swatch.createMixedInkGroup`'s parameters) would hold.
#[derive(Debug)]
pub(crate) struct Preview {
    of: Value,
    swatches: Vec<(String, Vec<InkPart>)>,
}

/// The dialog's title, a translation key.
pub(super) fn title(id: &str) -> &'static str {
    if id == OPTIONS_ID { "Mixed Ink Group Options" } else { "New Mixed Ink Group" }
}

// ---------- opening ----------

/// `app.mixedInkGroupDialog {}`.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let d = new_dialog(app, p.clone())?;
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

/// New Mixed Ink Group: every ink the document has, none included, with the fields `given` over that.
pub(crate) fn new_dialog(app: &DesignApp, given: Value) -> Result<Dialog, String> {
    let doc = &app.session.active().ok_or("no document open")?.doc;
    let inks = available(doc);
    if !inks.iter().any(InkRef::is_spot) {
        return Err(tr(app, NO_SPOT_COLOR));
    }
    let inks: Vec<GroupInk> = inks.into_iter().map(|ink| GroupInk { ink, included: false, initial: 0.0, repeat: 0, increment: 0.0 }).collect();
    let mut f = Map::new();
    f.insert("name".into(), json!(Styles::unique_name(|n| doc.mixed_ink_group(n).is_some(), "New Mixed Ink Group")));
    f.insert(INKS.into(), json!(inks));
    if let Value::Object(given) = given {
        f.extend(given);
    }
    Ok(bound(app, NEW_ID, f))
}

/// `app.mixedInkGroupOptions {name}`.
pub(crate) fn open_options(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let d = options_dialog(app, p)?;
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

/// Mixed Ink Group Options for the group `name`. `was` keeps its inks, so OK sends only what changed.
pub(crate) fn options_dialog(app: &DesignApp, p: &Value) -> Result<Dialog, String> {
    let doc = &app.session.active().ok_or("no document open")?.doc;
    let name = text_param(app, p, "name")?.unwrap_or_default();
    let group = doc.mixed_ink_group(name).ok_or_else(|| no_group(app, name))?;
    let mut f = Map::new();
    f.insert("group".into(), json!(group.name));
    f.insert("name".into(), json!(group.name));
    f.insert(INKS.into(), json!(group.inks));
    f.insert("was".into(), json!(group.inks));
    Ok(bound(app, OPTIONS_ID, f))
}

/// The dialog to show once `d` was cancelled.
pub(super) fn under(d: &Dialog) -> Option<Dialog> {
    match d.mixed_group.as_deref()? {
        Held::Under(under) => Some((**under).clone()),
        Held::Preview(_) => None,
    }
}

// ---------- shared fields ----------

/// The group's name, which the focus goes to after a refusal.
fn name_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let name = d.s("name");
    let focus = takes_focus(ui, d, "name");
    Field::new(tr(app, "Name:")).id_salt("mixed_group_name_field").show(ui, |ui, _| {
        let field = TextField::new(tr(app, "Name"), Bind::given(name.clone())).id_salt("mixed_group_name").limit(None::<usize>);
        let field = if focus { field.request_focus(FocusRequest::Take) } else { field };
        if let Some(next) = edited(field.show(ui).events, name.clone()) {
            d.fields.insert("name".into(), json!(next));
        }
    });
}

/// The name of the group, when it can have it. `own` is the name it has now.
fn check_name(app: &DesignApp, doc: &Document, d: &Dialog, own: Option<&str>) -> Result<String, Refusal> {
    let name = d.s("name").trim().to_owned();
    if name.is_empty() {
        return Err(Refusal::at("name", tr(app, "A mixed ink group needs a name")));
    }
    if own != Some(name.as_str()) && doc.mixed_ink_group(&name).is_some() {
        let text = tr(app, "A mixed ink group named {name} exists").replace("{name}", &format!("`{}`", isolate(&name)));
        return Err(Refusal::at("name", text));
    }
    Ok(name)
}

/// One of Initial, Repeat and Increment.
#[derive(Clone, Copy)]
enum Term {
    Initial,
    Repeat,
    Increment,
}

impl Term {
    const ALL: [Term; 3] = [Term::Initial, Term::Repeat, Term::Increment];

    fn caption(self) -> &'static str {
        match self {
            Term::Initial => "Initial",
            Term::Repeat => "Repeat",
            Term::Increment => "Increment",
        }
    }

    /// The accessible name of an ink's field, a translation key.
    fn label(self) -> &'static str {
        match self {
            Term::Initial => "Initial {ink}",
            Term::Repeat => "Repeat {ink}",
            Term::Increment => "Increment {ink}",
        }
    }

    fn get(self, ink: &GroupInk) -> f64 {
        match self {
            Term::Initial => percent(ink.initial),
            Term::Repeat => f64::from(ink.repeat.min(MAX_REPEAT)),
            Term::Increment => percent(ink.increment),
        }
    }

    fn set(self, ink: &mut GroupInk, v: f64) {
        match self {
            Term::Initial => ink.initial = percent(v as f32) as f32,
            Term::Repeat => ink.repeat = v.round().clamp(0.0, f64::from(MAX_REPEAT)) as u32,
            Term::Increment => ink.increment = percent(v as f32) as f32,
        }
    }

    /// The field of `ink`; `fixed` says why it can't be changed. The value typed.
    fn field(self, ui: &mut Ui, lang: &str, ink: &GroupInk, fixed: Option<&str>) -> Option<f64> {
        let (label, held) = (with_ink(lang, self.label(), &ink.ink), Some(self.get(ink)));
        let field = NumberField::new(label.clone(), Bind::given(held)).id_salt(salt(self.caption(), &ink.ink)).step(1.0).commit_typed(true);
        let field = match self {
            Term::Repeat => field.range(0.0..=f64::from(MAX_REPEAT)).snap_typed(true).fixed_decimals(0).commit_decimals(0),
            Term::Initial | Term::Increment => field.unit_kind(UnitKind::Percent).range(0.0..=100.0).commit_decimals(1),
        };
        let field = match fixed {
            Some(why) => field.enabled(false).tooltip(TooltipSpec::new(label).disabled_text(why.to_owned())).description(why.to_owned()),
            None => field,
        };
        edited(field.show(ui).edit.events, held).flatten().filter(|v| v.is_finite())
    }
}

/// The captions over the three fields, after `before` empty cells.
fn captions(ui: &mut Ui, lang: &str, before: usize) {
    for _ in 0..before {
        empty_cell(ui);
    }
    for term in Term::ALL {
        Text::new(i18n::tr(lang, term.caption()).to_owned()).shade(Shade::Muted).show(ui);
    }
}

// ---------- New Mixed Ink Group ----------

fn new_refusal(d: &Dialog) -> Option<&'static str> {
    let inks: Vec<GroupInk> = listed(d);
    fault(inks.iter().map(|i| (&i.ink, i.included))).map(mixed_inks::reason)
}

/// `swatch.createMixedInkGroup`'s parameters: the name, and the inks included.
fn create_params(d: &Dialog) -> Value {
    let inks: Vec<GroupInk> = listed(d);
    let ink = |i: &GroupInk| {
        let mut v = ink_json(&i.ink);
        v["initial"] = json!(percent(i.initial));
        v["repeat"] = json!(i.repeat);
        v["increment"] = json!(percent(i.increment));
        v
    };
    json!({"name": d.s("name").trim(), "inks": inks.iter().filter(|i| i.included).map(ink).collect::<Vec<_>>()})
}

const NEW_COLUMNS: &[ColumnWidth] = &[ColumnWidth::Content, ColumnWidth::Content, ColumnWidth::Content, ColumnWidth::Content, ColumnWidth::Content];

fn new_group(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    if let Err(gone) = check_document(app, d) {
        message(ui, &gone.text, true);
        return None;
    }
    settle_fields(ui, d, PREVIEW);
    let (doc, _) = shown(app);
    let lang = app.ui.language.clone();
    let before: Vec<GroupInk> = listed(d);
    let mut inks = before.clone();
    Stack::new().id_salt("new_mixed_group").fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, "New Mixed Ink Group")).id_salt("new_mixed_group_fields").show(ui, |ui, _| name_field(app, ui, d));
        ink_list(ui, &lang, before.len(), |ui| {
            Grid::new(NEW_COLUMNS).id_salt("mixed_group_rows").show(ui, |ui, _| {
                captions(ui, &lang, 2);
                for ink in &mut inks {
                    series_row(ui, &lang, &doc, ink);
                }
            });
        });
        if inks != before {
            d.fields.insert(INKS.into(), json!(inks));
        }
        drop_stale_preview(ui, d);
        let why = new_refusal(d);
        state_line(app, ui, d, why);
        if let Some(Held::Preview(preview)) = d.mixed_group.as_deref() {
            preview_list(ui, &lang, &doc, preview);
        }
    });
    if action_due(ui, d, PREVIEW) {
        preview(app, d);
        return_focus(ui, d);
    }
    None
}

fn series_row(ui: &mut Ui, lang: &str, doc: &Document, ink: &mut GroupInk) {
    if let Some(on) = include_box(ui, lang, &ink.ink, ink_name(lang, &ink.ink), ink.included, None) {
        ink.included = on;
    }
    InkChip::of(lang, doc, &ink.ink).show(ui);
    if !ink.included {
        off(ui, lang);
        empty_cell(ui);
        empty_cell(ui);
        return;
    }
    for term in Term::ALL {
        if let Some(v) = term.field(ui, lang, ink, None) {
            term.set(ink, v);
        }
    }
}

/// The preview goes once the draft would make another group.
fn drop_stale_preview(ui: &Ui, d: &mut Dialog) {
    if measuring(ui) {
        return;
    }
    if let Some(Held::Preview(preview)) = d.mixed_group.as_deref()
        && preview.of != create_params(d)
    {
        d.mixed_group = None;
        d.fields.remove("status");
    }
}

/// `swatch.createMixedInkGroup`'s answer to `plan`.
#[derive(Deserialize)]
struct Planned {
    capped: bool,
    swatches: Vec<PlannedSwatch>,
}

#[derive(Deserialize)]
struct PlannedSwatch {
    name: String,
    parts: Vec<PlannedPart>,
}

#[derive(Deserialize)]
struct PlannedPart {
    ink: Option<String>,
    process: Option<ProcessInk>,
    percent: f32,
}

impl PlannedPart {
    fn part(self) -> Option<InkPart> {
        let ink = self.process.map(InkRef::Process).or(self.ink.map(InkRef::Spot))?;
        Some(InkPart::new(ink, self.percent))
    }
}

/// Preview Swatches: lists what OK would make, and says how many.
fn preview(app: &mut DesignApp, d: &mut Dialog) {
    d.mixed_group = None;
    match planned(app, d) {
        Ok((preview, capped)) => {
            let lang = &app.ui.language;
            let mut text = counted(lang, "Preview: 1 swatch.", "Preview: {n} swatches.", preview.swatches.len());
            if capped {
                text = format!("{text} {}", i18n::tr(lang, "Values over 100% are limited to 100%."));
            }
            d.mixed_group = Some(Arc::new(Held::Preview(preview)));
            say(d, text);
        }
        Err(refusal) => refuse(d, refusal),
    }
}

fn planned(app: &mut DesignApp, d: &Dialog) -> Result<(Preview, bool), Refusal> {
    check_new(app, d)?;
    let of = create_params(d);
    let mut p = of.clone();
    p["plan"] = json!(true);
    p["cap"] = json!(true);
    let answer = run(app, "swatch.createMixedInkGroup", p)?;
    let Planned { capped, swatches } = serde_json::from_value(answer).map_err(|e| Refusal::new(e.to_string()))?;
    let swatches = swatches.into_iter().map(|w| (w.name, w.parts.into_iter().filter_map(PlannedPart::part).collect())).collect();
    Ok((Preview { of, swatches }, capped))
}

/// Checks the draft of a new group. Whether a percentage goes over 100, which the user is asked about.
fn check_new(app: &DesignApp, d: &Dialog) -> Result<bool, Refusal> {
    check_document(app, d)?;
    if let Some(why) = new_refusal(d) {
        return Err(Refusal::new(tr(app, why)));
    }
    let (doc, _) = shown(app);
    check_name(app, &doc, d, None)?;
    let mut inks: Vec<GroupInk> = listed(d);
    inks.retain(|i| i.included);
    match plan_group(&inks, false, &|name| doc.is_spot_swatch(name)) {
        Ok(_) => Ok(false),
        Err(SeriesFault::Over { .. }) => Ok(true),
        Err(SeriesFault::TooMany(n)) => {
            let text = tr(app, "This would make {n} swatches; the most is {most}");
            Err(Refusal::new(text.replace("{n}", &n.to_string()).replace("{most}", &MAX_GROUP_SWATCHES.to_string())))
        }
        Err(SeriesFault::Inks(MixFault::NotSpot(name))) => {
            Err(Refusal::new(tr(app, "{name} isn't a spot swatch any more").replace("{name}", &isolate(&name))))
        }
        Err(fault) => Err(Refusal::new(fault.to_string())),
    }
}

/// The rows of the preview, by position.
struct Rows<'a>(&'a Preview);

impl DisplayOrder<usize> for Rows<'_> {
    fn len(&self) -> usize {
        self.0.swatches.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.swatches.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.swatches.get(at).map(|(name, _)| Cow::Borrowed(name.as_str()))
    }
}

impl ItemSource<usize> for Rows<'_> {}

/// The swatches a new group would have: each with its colour, name and percentages.
fn preview_list(ui: &mut Ui, lang: &str, doc: &Document, preview: &Preview) {
    let rows = Rows(preview);
    let _shown = List::<usize>::new(i18n::tr(lang, "Preview Swatches").to_owned())
        .id_salt("mixed_group_preview")
        .select(SelectMode::None)
        .header(false)
        .max_rows(8)
        .sizing(Sizing::FillWidth)
        .show_items(ui, &rows, &mut |at, _| {
            let Some((name, parts)) = preview.swatches.get(*at) else { return ListRow::spacer() };
            let color = color32(&mix_color(doc, parts.clone()));
            ListRow::new(name.clone()).detail(parts_text(lang, parts)).detail_after().lead_painter(move |cx: &ContentPainterCx<'_>, slot: Rect| {
                let most = f32::from(crate::theme::Tokens::get(cx.painter.ctx()).swatch_chip_small);
                let well = Rect::from_center_size(slot.center(), Vec2::splat(slot.width().min(slot.height()).min(most)));
                crate::widgets::paint_chip(&cx.painter, well, Some(color), None);
            })
        });
}

fn color32(c: &Color) -> Color32 {
    let [r, g, b, _] = c.to_rgba8(1.0);
    Color32::from_rgb(r, g, b)
}

/// OK of New Mixed Ink Group: one `swatch.createMixedInkGroup`, or first the question about percentages over 100.
fn confirm_new(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    match check_new(app, &d) {
        Ok(false) => create(app, d, false),
        Ok(true) => {
            let mut question = Dialog::new(LIMIT_ID, json!({}));
            question.document = d.document;
            question.mixed_group = Some(Arc::new(Held::Under(Box::new(d))));
            say(&mut question, OVER.to_owned());
            app.ui.dialog = Some(question);
            Ok(json!({"asks": OVER}))
        }
        Err(refusal) => keep(app, d, refusal),
    }
}

/// Continue: the group with its percentages limited to 100.
fn confirm_limit(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let asked = under(d).ok_or_else(|| tr(app, "There is no mixed ink group to make"))?;
    match check_new(app, &asked) {
        Ok(_) => create(app, asked, true),
        Err(refusal) => keep(app, asked, refusal),
    }
}

fn create(app: &mut DesignApp, d: Dialog, cap: bool) -> Result<Value, String> {
    let mut p = create_params(&d);
    if cap {
        p["cap"] = json!(true);
    }
    match run(app, "swatch.createMixedInkGroup", p) {
        Ok(made) => {
            let n = made.get("names").and_then(Value::as_array).map_or(0, Vec::len);
            let name = isolate(made.get("group").and_then(Value::as_str).unwrap_or_default());
            let text = counted(&app.ui.language, "Added {name} with 1 swatch.", "Added {name} with {n} swatches.", n).replace("{name}", &name);
            app.status_announced(text);
            Ok(made)
        }
        Err(refusal) => keep(app, d, refusal),
    }
}

/// Keeps the dialog open with why its OK was refused.
fn keep(app: &mut DesignApp, mut d: Dialog, refusal: Refusal) -> Result<Value, String> {
    let text = refusal.text.clone();
    refuse(&mut d, refusal);
    app.ui.dialog = Some(d);
    Err(text)
}

fn limit(app: &mut DesignApp, ui: &mut Ui, _: &mut Dialog) -> Option<bool> {
    Text::new(tr(app, OVER)).show(ui);
    None
}

// ---------- Mixed Ink Group Options ----------

fn options_refusal(d: &Dialog) -> Option<&'static str> {
    let inks: Vec<GroupInk> = listed(d);
    // A file can hold a group with more inks than a new one may have.
    fault(inks.iter().map(|i| (&i.ink, i.included))).filter(|fault| *fault != MixFault::TooMany).map(|_| GROUP_RULE)
}

const OPTIONS_COLUMNS: &[ColumnWidth] = &[
    ColumnWidth::Content,
    ColumnWidth::Content,
    ColumnWidth::Content,
    ColumnWidth::Content,
    ColumnWidth::Content,
    ColumnWidth::Content,
    ColumnWidth::Content,
];

fn group_options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    if let Err(gone) = check_document(app, d) {
        message(ui, &gone.text, true);
        return None;
    }
    let (doc, _) = shown(app);
    let lang = app.ui.language.clone();
    let before: Vec<GroupInk> = listed(d);
    let mut inks = before.clone();
    let all = available(&doc);
    let mut convert = false;
    Stack::new().id_salt("mixed_group_options").fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, "Mixed Ink Group Options")).id_salt("mixed_group_options_fields").show(ui, |ui, _| name_field(app, ui, d));
        ink_list(ui, &lang, before.len(), |ui| {
            Grid::new(OPTIONS_COLUMNS).id_salt("mixed_group_rows").show(ui, |ui, _| {
                captions(ui, &lang, 4);
                for (at, ink) in inks.iter_mut().enumerate() {
                    component_row(ui, &lang, &doc, &all, &before, at, ink);
                }
            });
        });
        if inks != before {
            d.fields.insert(INKS.into(), json!(inks));
        }
        Row::new().id_salt("mixed_group_convert_row").show(ui, |ui, _| {
            let button = Button::new(tr(app, "Convert Mixed Ink Swatches to Process")).id_salt("mixed_group_convert");
            convert |= button.description(tr(app, CONVERSION_NOTE)).show(ui).clicked();
        });
        Text::new(tr(app, CONVERSION_NOTE)).shade(Shade::Muted).show(ui);
        let why = options_refusal(d);
        state_line(app, ui, d, why);
    });
    if !convert {
        return None;
    }
    d.fields.insert(CONVERT.into(), json!(true));
    Some(true)
}

/// Ink `at` of the group: its box, what replaces it, and the series its percentages were made from.
fn component_row(ui: &mut Ui, lang: &str, doc: &Document, all: &[InkRef], before: &[GroupInk], at: usize, ink: &mut GroupInk) {
    let held = ink.ink.clone();
    if let Some(on) = include_box(ui, lang, &held, i18n::tr(lang, "Include").to_owned(), ink.included, None) {
        ink.included = on;
    }
    InkChip::of(lang, doc, &held).show(ui);
    let taken = |other: &InkRef| before.iter().enumerate().any(|(i, b)| i != at && b.ink == *other);
    let mut choices: Vec<InkRef> = all.iter().filter(|other| !taken(other)).cloned().collect();
    // A damaged file's group can hold a spot ink the document lacks.
    if !choices.contains(&held) {
        choices.insert(0, held.clone());
    }
    let entry = |(i, choice): (usize, &InkRef)| {
        let entry = Entry::new(i, ink_name(lang, choice));
        match ink_color(doc, choice) {
            Some(color) => entry.swatch(srgba(&color)),
            None => entry,
        }
    };
    let entries: Vec<Entry<usize>> = choices.iter().enumerate().map(entry).collect();
    let now = choices.iter().position(|choice| *choice == held).unwrap_or(0);
    // The ink's place in the group keeps the picker's id while its ink changes.
    let picker = Select::new(with_ink(lang, "Replace {ink}", &held), Bind::given(now), &entries).id_salt(("mixed_group_ink", at));
    if let Some(next) = edited(picker.show(ui).events, now).and_then(|i| choices.get(i)) {
        ink.ink = next.clone();
    }
    if ink.included {
        empty_cell(ui);
    } else {
        off(ui, lang);
    }
    for term in Term::ALL {
        let _ = term.field(ui, lang, ink, Some(i18n::tr(lang, SERIES_FIXED)));
    }
}

/// `swatch.mixedInkGroup`'s parameters for what changed in the draft; `None` when nothing did.
fn options_params(app: &DesignApp, d: &Dialog) -> Result<Option<Value>, Refusal> {
    let (doc, _) = shown(app);
    let group = d.s("group");
    let to = check_name(app, &doc, d, Some(&group))?;
    let was: Vec<GroupInk> = d.fields.get("was").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let now: Vec<GroupInk> = listed(d);
    let edit = |(was, now): (&GroupInk, &GroupInk)| {
        let mut v = ink_json(&was.ink);
        if now.ink != was.ink {
            v["replaceWith"] = ink_json(&now.ink);
        }
        if now.included != was.included {
            v["include"] = json!(now.included);
        }
        v
    };
    let changed = |(was, now): &(&GroupInk, &GroupInk)| now.ink != was.ink || now.included != was.included;
    let inks: Vec<Value> = was.iter().zip(&now).filter(changed).map(edit).collect();
    let mut p = json!({"name": group});
    if to != group {
        p["to"] = json!(to);
    }
    if !inks.is_empty() {
        p[INKS] = json!(inks);
    }
    Ok((to != group || !inks.is_empty()).then_some(p))
}

/// OK of Mixed Ink Group Options: one `swatch.mixedInkGroup` with what changed, or nothing. Its Convert button turns the
/// group's swatches into process colours as the document has them, without the edits of the draft.
fn confirm_options(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let convert = d.fields.remove(CONVERT).is_some();
    match apply_options(app, &d, convert) {
        Ok(done) => {
            if convert {
                mixed_inks::report_conversion(app, &done);
            }
            Ok(done)
        }
        Err(refusal) => keep(app, d, refusal),
    }
}

fn apply_options(app: &mut DesignApp, d: &Dialog, convert: bool) -> Result<Value, Refusal> {
    check_document(app, d)?;
    if convert {
        return run(app, "swatch.convertMixedInk", json!({"group": d.s("group")}));
    }
    if let Some(why) = options_refusal(d) {
        return Err(Refusal::new(tr(app, why)));
    }
    let Some(p) = options_params(app, d)? else { return Ok(Value::Null) };
    let done = run(app, "swatch.mixedInkGroup", p)?;
    // A selected group stays selected in the Swatches panel under its new name.
    let from = d.s("group");
    if let Some(to) = done.get("group").and_then(Value::as_str).filter(|to| *to != from) {
        let (_, doc) = shown(app);
        app.ui.lists.swatches.of(doc).rename(&RowKey::MixedGroup(from), RowKey::MixedGroup(to.to_owned()));
    }
    Ok(done)
}

/// OK of the group dialogs, and Continue of the question. A refusal keeps the dialog open with its reason.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    match d.id.as_str() {
        OPTIONS_ID => confirm_options(app, d),
        LIMIT_ID => confirm_limit(app, &d),
        _ => confirm_new(app, d),
    }
}
