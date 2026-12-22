//! Mixed inks in the swatch dialogs: the inks with their percentages, for New Mixed Ink Swatch and for Swatch Options of
//! a mixed ink, and what these share with the dialogs of mixed ink groups (`mixed_ink_groups`).
//!
//! The draft's `inks` are [`InkPart`]s, one for each ink the dialog lists, included or not. `group` names the mixed ink
//! group of a swatch that is in one: it has the group's inks, and only their percentages are its own.

use std::collections::HashSet;

use craft_behavior::{Metrics, Sense};
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    Bind, Common, Component, Cx, Entry, FieldLayout, LabelKind, MeasureCx, PaintUi, Politeness, Props as _, Role, Scroll, Show as _,
    ShowContainer as _, SideLabel, Sizing, TooltipSpec, announce,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldDecimals, FieldGroup, SliderField, SliderFieldLayout};
use craft_ui_widgets::layout_components::{Grid, Row, Stack};
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::style::{ComponentStyle, StyleCx};
use designcraft_color::mixed::{MixFault, check_inks, percent_text};
use designcraft_color::{Color, InkPart, InkRef, MixedInk, ProcessInk, SwatchValue};
use designcraft_doc::{Document, Styles};
use egui::{Color32, Rect, Stroke, StrokeKind, Ui, Vec2};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::Dialog;
use super::color_forms::{status, tr};
use super::framework::body_room;
use super::swatch_forms::{Mode, measuring, text_param};
use crate::DesignApp;
use crate::effects_dialog::form::{choose, edited};
use crate::i18n;
use crate::panels::swatches::{counted, shown};
use crate::rtl::isolate;

/// The draft's `kind` of a mixed ink.
pub(super) const KIND: &str = "mixed";
/// The draft field with the inks listed.
pub(super) const INKS: &str = "inks";
/// The draft field with the group's name.
const GROUP: &str = "group";
/// The draft field with the reason OK is off for, as last announced.
const WHY: &str = "why";
/// The draft's Color Type once the mixed ink is to become a process colour.
const PROCESS: &str = "process";

pub(super) const NO_SPOT_COLOR: &str = "Add a spot color first";
pub(super) const CONVERSION_NOTE: &str = "Colors may shift and the number of plates may change.";

/// What [`report_conversion`] says of swatches the user converted: of one, and of several.
pub(crate) const CONVERTED: (&str, &str) = ("Converted 1 swatch.", "Converted {n} swatches.");
/// What it says of mixed inks whose last spot ink became a process colour.
pub(super) const LEFT_WITHOUT_SPOT: (&str, &str) =
    ("1 mixed ink without a spot ink became a process color.", "{n} mixed inks without a spot ink became process colors.");

// ---------- inks ----------

/// The inks a mixed ink can hold: the process inks, then the listed spot swatches in the panel's order.
pub(super) fn available(doc: &Document) -> Vec<InkRef> {
    let spots: HashSet<&str> = doc.swatches.iter().filter(|w| w.is_spot_color()).map(|w| w.name.as_str()).collect();
    let listed = doc.swatch_display_order().into_iter().filter(|name| spots.contains(name.as_str())).map(InkRef::Spot);
    ProcessInk::ALL.into_iter().map(InkRef::Process).chain(listed).collect()
}

/// The ink's name in a list.
pub(super) fn ink_name(lang: &str, ink: &InkRef) -> String {
    match ink {
        InkRef::Process(process) => i18n::tr(lang, process.name()).to_owned(),
        InkRef::Spot(name) => name.clone(),
    }
}

/// `text`, translated, with the ink's name in place of its "{ink}".
pub(super) fn with_ink(lang: &str, text: &str, ink: &InkRef) -> String {
    i18n::tr(lang, text).replace("{ink}", &isolate(&ink_name(lang, ink)))
}

fn spot_color(doc: &Document, name: &str) -> Option<Color> {
    match doc.swatch(name).filter(|w| w.is_spot_color())?.value {
        SwatchValue::Color { color, .. } => Some(color),
        _ => None,
    }
}

/// The ink at 100%; `None` for a spot ink the document no longer has.
pub(super) fn ink_color(doc: &Document, ink: &InkRef) -> Option<Color> {
    let full = |channel: ProcessInk, of: ProcessInk| if channel == of { 1.0 } else { 0.0 };
    match ink {
        InkRef::Process(of) => {
            let [c, m, y, k] = ProcessInk::ALL.map(|channel| full(channel, *of));
            Some(Color::cmyk(c, m, y, k))
        }
        InkRef::Spot(name) => spot_color(doc, name),
    }
}

/// The colour `parts` show on screen.
pub(super) fn mix_color(doc: &Document, parts: Vec<InkPart>) -> Color {
    MixedInk::new(parts).shown(1.0, &|name| spot_color(doc, name))
}

/// The included inks with their percentages: "Cyan 20% + Gold 50%".
pub(super) fn parts_text(lang: &str, parts: &[InkPart]) -> String {
    let on = parts.iter().filter(|p| p.included);
    on.map(|p| format!("{} {}", isolate(&ink_name(lang, &p.ink)), percent_text(p.percent))).collect::<Vec<_>>().join(" + ")
}

/// An ink as the commands take it.
pub(super) fn ink_json(ink: &InkRef) -> Value {
    match ink {
        InkRef::Spot(name) => json!({"ink": name}),
        InkRef::Process(process) => json!({"process": process}),
    }
}

/// A percentage as the commands take it: within 0 to 100, to one decimal.
pub(super) fn percent(v: f32) -> f64 {
    let v = if v.is_nan() { 0.0 } else { f64::from(v).clamp(0.0, 100.0) };
    (v * 10.0).round() / 10.0
}

// ---------- the draft ----------

/// The draft's inks; none when a field set from outside can't be read.
pub(super) fn listed<T: DeserializeOwned>(d: &Dialog) -> Vec<T> {
    d.fields.get(INKS).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// What keeps the included ones of `inks` from making a mixed ink.
pub(super) fn fault<'a>(inks: impl IntoIterator<Item = (&'a InkRef, bool)>) -> Option<MixFault> {
    check_inks(inks.into_iter().filter(|(_, on)| *on), &|_| true).err()
}

/// Why OK is off for `fault`, a translation key.
pub(super) fn reason(fault: MixFault) -> &'static str {
    match fault {
        MixFault::NoSpot => "Include at least one spot ink",
        MixFault::TooMany => "Include at most 8 inks",
        MixFault::Twice(_) => "Include each ink once",
        MixFault::TooFew | MixFault::NotSpot(_) | MixFault::Percent => "Include at least two inks",
    }
}

fn in_group(d: &Dialog) -> bool {
    !d.s(GROUP).is_empty()
}

/// Why the draft's inks make no mixed ink. A group's rules hold for its swatches already.
pub(super) fn refusal(d: &Dialog) -> Option<&'static str> {
    if in_group(d) {
        return None;
    }
    let inks: Vec<InkPart> = listed(d);
    fault(inks.iter().map(|p| (&p.ink, p.included))).map(reason)
}

/// Whether OK makes the mixed ink a process colour.
pub(super) fn becomes_process(d: &Dialog) -> bool {
    d.s("colorType") == PROCESS
}

/// The fields New Mixed Ink Swatch opens with: every ink, none included, or with `group` that group's inks.
pub(super) fn draft(app: &DesignApp, doc: &Document, p: &Value) -> Result<Map<String, Value>, String> {
    let name = text_param(app, p, "name")?;
    let mut f = Map::new();
    let (free, inks) = match text_param(app, p, GROUP)? {
        Some(group) => {
            let held = doc.mixed_ink_group(group).ok_or_else(|| no_group(app, group))?;
            f.insert(GROUP.into(), json!(group));
            let inks: Vec<InkPart> = held.inks.iter().filter(|i| i.included).map(|i| InkPart::new(i.ink.clone(), 0.0)).collect();
            (doc.next_child_name(group), inks)
        }
        None => {
            let inks = available(doc);
            if !inks.iter().any(InkRef::is_spot) {
                return Err(tr(app, NO_SPOT_COLOR));
            }
            let free = Styles::unique_name(|n| doc.swatch(n).is_some_and(|w| !w.hidden), "New Mixed Ink Swatch");
            (free, inks.into_iter().map(|ink| InkPart { ink, percent: 0.0, included: false }).collect())
        }
    };
    f.insert("swatchName".into(), json!(name.map_or(free, str::to_owned)));
    f.insert(INKS.into(), json!(inks));
    Ok(f)
}

pub(super) fn no_group(app: &DesignApp, name: &str) -> String {
    tr(app, "No mixed ink group named {name}").replace("{name}", &isolate(name))
}

/// The fields Swatch Options opens with for the mixed ink `mix`: every ink, those of the mix included, or for a swatch of
/// a group that group's inks. A spot ink the document lacks is listed too, to be taken out.
pub(super) fn set_mix(doc: &Document, f: &mut Map<String, Value>, mix: &MixedInk) {
    let own = |ink: &InkRef| mix.parts.iter().find(|p| p.ink == *ink);
    let percent = |ink: &InkRef| own(ink).map_or(0.0, |p| p.percent);
    let inks: Vec<InkPart> = match mix.group.as_deref().and_then(|name| doc.mixed_ink_group(name)) {
        Some(group) => {
            f.insert(GROUP.into(), json!(group.name));
            group.inks.iter().map(|i| InkPart { ink: i.ink.clone(), percent: percent(&i.ink), included: i.included }).collect()
        }
        None => {
            let mut inks = available(doc);
            let missing: Vec<InkRef> = mix.parts.iter().map(|p| &p.ink).filter(|ink| !inks.contains(ink)).cloned().collect();
            inks.extend(missing);
            let part = |ink: InkRef| InkPart { percent: percent(&ink), included: own(&ink).is_some_and(|p| p.included), ink };
            inks.into_iter().map(part).collect()
        }
    };
    f.insert("colorType".into(), json!(KIND));
    f.insert(INKS.into(), json!(inks));
}

/// The included inks as `mixedInk` takes them.
pub(super) fn parts(d: &Dialog) -> Value {
    let part = |p: &InkPart| {
        let mut v = ink_json(&p.ink);
        v["percent"] = json!(percent(p.percent));
        v
    };
    let inks: Vec<InkPart> = listed(d);
    json!({"parts": inks.iter().filter(|p| p.included).map(part).collect::<Vec<_>>()})
}

/// `swatch.create`'s parameters, without the name.
pub(super) fn create_params(d: &Dialog) -> Value {
    let mut mix = parts(d);
    if in_group(d) {
        mix[GROUP] = json!(d.s(GROUP));
    }
    json!({"mixedInk": mix})
}

/// The name for the next swatch of the draft's group, when it adds to one.
pub(super) fn next_child(doc: &Document, d: &Dialog) -> Option<String> {
    doc.mixed_ink_group(&d.s(GROUP)).map(|group| doc.next_child_name(&group.name))
}

// ---------- the body ----------

/// How the rows show which inks are included.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Boxes {
    Open,
    /// The group sets them.
    Fixed,
    /// The inks are the group's, all included.
    None,
}

/// An ink with its box; its colour; its percentage.
const COLUMNS: &[craft_behavior::ColumnWidth] =
    &[craft_behavior::ColumnWidth::Content, craft_behavior::ColumnWidth::Content, craft_behavior::ColumnWidth::Fixed(230.0)];

/// The fields of a mixed ink: in Swatch Options its Color Type, then the inks and the colour they make.
pub(super) fn fields(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, mode: Mode) {
    let (doc, _) = shown(app);
    let lang = app.ui.language.as_str();
    if mode == Mode::Edit {
        color_type(app, ui, d);
    }
    let boxes = match mode {
        _ if !in_group(d) => Boxes::Open,
        Mode::Edit => Boxes::Fixed,
        Mode::New => Boxes::None,
    };
    let before: Vec<InkPart> = listed(d);
    let mut inks = before.clone();
    ink_list(ui, lang, before.len(), |ui| {
        Grid::new(COLUMNS).id_salt("mixed_ink_rows").show(ui, |ui, _| {
            for part in &mut inks {
                ink_row(ui, lang, &doc, part, boxes);
            }
        });
    });
    Field::new(tr(app, "Color:")).id_salt("mixed_ink_color_field").show(ui, |ui, _| {
        Row::new().id_salt("mixed_ink_color_row").show(ui, |ui, _| {
            InkChip::new(tr(app, "Color"), Some(&mix_color(&doc, inks.clone()))).show(ui);
            Text::new(parts_text(lang, &inks)).show(ui);
        });
    });
    if inks != before {
        d.fields.insert(INKS.into(), json!(inks));
    }
}

fn color_type(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    Field::new(tr(app, "Color Type:")).id_salt("mixed_ink_type_field").show(ui, |ui, _| {
        let entries = [Entry::new(KIND.to_owned(), tr(app, "Mixed Ink")), Entry::new(PROCESS.to_owned(), tr(app, "Process"))];
        let held = if becomes_process(d) { PROCESS } else { KIND }.to_owned();
        if let Some(chosen) = choose(ui, "mixed_ink_type", &tr(app, "Color Type"), held, &entries) {
            d.fields.insert("colorType".into(), json!(chosen));
        }
    });
    if becomes_process(d) {
        Text::new(tr(app, CONVERSION_NOTE)).shade(Shade::Muted).show(ui);
    }
}

fn ink_row(ui: &mut Ui, lang: &str, doc: &Document, part: &mut InkPart, boxes: Boxes) {
    if boxes == Boxes::None {
        Text::new(ink_name(lang, &part.ink)).show(ui);
    } else {
        let why = (boxes == Boxes::Fixed).then(|| i18n::tr(lang, "Set in the group"));
        if let Some(on) = include_box(ui, lang, &part.ink, ink_name(lang, &part.ink), part.included, why) {
            part.included = on;
            if on && part.percent <= 0.0 {
                part.percent = 100.0;
            }
        }
    }
    InkChip::of(lang, doc, &part.ink).show(ui);
    if !part.included {
        off(ui, lang);
        return;
    }
    let held = percent(part.percent);
    let out = SliderField::new(with_ink(lang, "{ink} percent", &part.ink), Bind::given(held), 0.0..=100.0)
        .id_salt(salt("mixed_ink_percent", &part.ink))
        .layout(SliderFieldLayout::Inline)
        .unit_kind(UnitKind::Percent)
        .step(1.0)
        .typed_decimals(1)
        .field_decimals(FieldDecimals::AtMost(1))
        .commit_typed(true)
        .sizing(Sizing::FillWidth)
        .show(ui);
    if let Some(v) = edited(out.edit.events, held).filter(|v| v.is_finite()) {
        part.percent = percent(v as f32) as f32;
    }
}

/// The id of `ink`'s control `what`. A spot swatch can have a process ink's name.
pub(super) fn salt(what: &'static str, ink: &InkRef) -> (&'static str, String, bool) {
    (what, ink.name().to_owned(), ink.is_spot())
}

/// The word that stands for the values of an ink that isn't included.
pub(super) fn off(ui: &mut Ui, lang: &str) {
    Text::new(i18n::tr_context(lang, "off", "ink").to_owned()).shade(Shade::Muted).show(ui);
}

/// The list of inks, a group named "Inks" that scrolls when it has many `rows`.
pub(super) fn ink_list(ui: &mut Ui, lang: &str, rows: usize, mut body: impl FnMut(&mut Ui)) {
    /// How many rows stand without scrolling.
    const ROWS: usize = 9;
    let room = body_room(ui) * 0.6;
    FieldGroup::new(i18n::tr(lang, "Inks").to_owned()).id_salt("mixed_ink_list").show(ui, |ui, _| {
        if rows > ROWS {
            Stack::new().id_salt("mixed_ink_scroll").fill_width().scroll(Scroll::vertical()).room_height(room).show(ui, |ui, _| body(ui));
        } else {
            body(ui);
        }
    });
}

/// The box that includes `ink`, showing `caption` and named "Include <ink>"; `fixed` says why it can't be changed. The
/// state clicked to.
pub(super) fn include_box(ui: &mut Ui, lang: &str, ink: &InkRef, caption: String, on: bool, fixed: Option<&str>) -> Option<bool> {
    let label = with_ink(lang, "Include {ink}", ink);
    let shown = Row::new().id_salt(salt("mixed_ink_include", ink)).show(ui, |ui, cx| {
        let check = Checkbox::new(Bind::given(on));
        let check = match fixed {
            Some(why) => {
                check.enabled(false).tooltip(TooltipSpec::new(label.clone()).disabled_text(why.to_owned())).description(why.to_owned())
            }
            None => check,
        };
        let side = SideLabel::new().kind(LabelKind::Hidden).layout(FieldLayout::After);
        let out = cx.labelled_with(ui, "include", label.clone().into(), side, check, Text::new(caption.clone()));
        edited(out.events, on)
    });
    shown.inner.flatten()
}

/// Under the fields: why OK is off, else the status line. A new reason is announced.
pub(super) fn state_line(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, why: Option<&'static str>) {
    if !measuring(ui) && d.fields.get(WHY).and_then(Value::as_str) != why {
        match why {
            Some(why) => {
                announce(ui.ctx(), tr(app, why), Politeness::Polite);
                d.fields.insert(WHY.into(), json!(why));
                // It was about the inks as they were.
                d.fields.remove("status");
            }
            None => {
                d.fields.remove(WHY);
            }
        }
    }
    match why {
        Some(why) => {
            Text::new(tr(app, why)).show(ui);
        }
        None => status(app, ui, d),
    }
}

// ---------- conversion to process ----------

/// Reports what a command's `converted` and `spotPlatesLost` name in the status line and the live region: `texts` for the
/// swatches converted, then the plates nothing uses any more. Says nothing when it converted none.
pub(crate) fn report_conversion(app: &mut DesignApp, done: &Value, texts: (&str, &str)) {
    let converted = names(done, "converted").len();
    if converted > 0 {
        let text = conversion_text(&app.ui.language, converted, &names(done, "spotPlatesLost"), texts);
        app.status_announced(text);
    }
}

fn names<'a>(done: &'a Value, key: &str) -> Vec<&'a str> {
    done.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
}

fn conversion_text(lang: &str, converted: usize, lost: &[&str], (one, many): (&str, &str)) -> String {
    let text = counted(lang, one, many, converted);
    let plates = lost.iter().map(|name| isolate(name)).collect::<Vec<_>>().join(", ");
    match lost.len() {
        0 => text,
        1 => format!("{text} {}", i18n::tr(lang, "The {name} plate is no longer used.").replace("{name}", &plates)),
        _ => format!("{text} {}", i18n::tr(lang, "These plates are no longer used: {names}.").replace("{names}", &plates)),
    }
}

// ---------- the chip ----------

/// The side of a chip, in points.
const CHIP: f32 = 16.0;

/// A colour beside its name; a missing colour shows as the swatch chips' "none". It takes no focus.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub(super) struct InkChip {
    #[common]
    common: Common,
    color: Option<Color32>,
}

impl InkChip {
    pub(super) fn new(label: String, color: Option<&Color>) -> Self {
        let color = color.map(|c| {
            let [r, g, b, _] = c.to_rgba8(1.0);
            Color32::from_rgb(r, g, b)
        });
        InkChip { common: Common::new(), color }.label(label)
    }

    /// The chip of `ink` at 100%.
    pub(super) fn of(lang: &str, doc: &Document, ink: &InkRef) -> Self {
        InkChip::new(with_ink(lang, "Color of {ink}", ink), ink_color(doc, ink).as_ref())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct InkChipStyle;

impl ComponentStyle for InkChipStyle {
    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

impl Component for InkChip {
    const ROLE: Role = Role::IMAGE;
    const PARTS: bool = false;
    const STOPS: bool = false;
    const OVERLAYS: bool = false;
    const INPUT: craft_behavior::Input = craft_behavior::Input::Display;
    type Style = InkChipStyle;
    type Output = egui::Response;

    fn style(_: &StyleCx<'_>, _: InkChipStyleKey) -> InkChipStyle {
        InkChipStyle
    }

    fn sense(&self) -> Sense {
        Sense::empty()
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::splat(CHIP)
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        let well = Rect::from_center_size(cx.rect.center(), Vec2::splat(CHIP)).shrink(1.0);
        crate::widgets::paint_chip(&content.painter, well, self.color, None);
        let edge = crate::theme::Tokens::get(content.painter.ctx()).field_border;
        content.painter.rect_stroke(well, 0.0, Stroke::new(1.0, edge), StrokeKind::Outside);
    }

    fn finish(self, cx: Cx<'_, Self>) -> egui::Response {
        cx.response.clone()
    }
}

#[cfg(test)]
#[path = "mixed_inks_tests.rs"]
mod tests;
