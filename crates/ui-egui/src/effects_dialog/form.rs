//! The Effects dialog on the framework's components, and the controls its pages share with Object Style Options,
//! which shows the same effect pages. Every control edits the dialog's draft only; OK and Cancel stay the host's.

use super::{
    CLOSED_SHAPE_NOTE, EDGE_PAGES, GLOBAL_ALTITUDE, GLOBAL_LIGHT, OPENED, PAGES, all_open_paths, is_on, level_label, mark_switched, num, preview,
    set, show_level, summary, switch, turn_on,
};
use crate::DesignApp;
use crate::dialogs::Dialog;
use craft_behavior::{Codec, ColumnKey, ColumnWidth, DisplayOrder, EditEvents, ItemSource, NotAValue, Selection, SelectionChange, Value as Bindable};
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    ActivateOn, Bind, CollectionEvent, ColumnSpec, Entry, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup, SliderField, SliderFieldLayout};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::{Select, SelectLook};
use craft_ui_widgets::primitives::ContentPainterCx;
use craft_ui_widgets::runtime::env::{Label, UnitKind};
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::text::{NumberField, StepArrows, TextField};
use craft_ui_widgets::value_drag::AngleDial;
use designcraft_doc::{EFFECT_DISTANCES, SHADOW_OFFSETS};
use designcraft_geom::{Unit, format_measure, units::parse_measure};
use egui::{AsIdSalt, Rect, Stroke, StrokeKind, Ui};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use light_dial::LightDial;

mod bevel;
mod controls;
mod feathers;
mod light_dial;
mod shadows;
pub(crate) mod stops;
mod transparency;

/// The value after a control's `events`, when they changed `before`.
pub(crate) fn edited<T: Bindable>(events: EditEvents<T>, before: T) -> Option<T> {
    let mut next = before.clone();
    for event in events {
        event.apply(&mut next);
    }
    (next != before).then_some(next)
}

/// A length in points in the document's own spelling ("1p6", "0.0972 in"). The framework's length fields have no
/// pica or cicero spelling, so these fields read and write the measure format every other DesignCraft field uses.
/// A typed length is kept in `range`; text left as it was is the value it stood for, which can lie outside.
#[derive(Clone)]
struct Measure {
    unit: Unit,
    range: RangeInclusive<f64>,
}

impl Codec for Measure {
    type Value = f64;

    fn format(&self, v: &f64) -> String {
        format_measure(*v, self.unit)
    }

    fn parse(&self, text: &str, start: &f64) -> Result<f64, NotAValue> {
        if text.trim() == self.format(start) {
            return Ok(*start);
        }
        let v = parse_measure(text, self.unit).map_err(|_| NotAValue)?;
        if !v.is_finite() {
            return Err(NotAValue);
        }
        Ok(v.clamp(*self.range.start(), *self.range.end()))
    }
}

/// The width a measure field asks for, in characters: a compact field that holds "0.0972 in" or "0p6.062", beside
/// the number fields (percentages, the angle) rather than the full field length. The field's shortest length still
/// applies, so it stays a little wider than a number cell, as the native dialog's measures were.
const MEASURE_CHARS: u16 = 9;

/// A measure field named `label` over `points`, in the document's `unit`; the new value, kept in `range`, once it is
/// edited. `points` can lie outside the range and stays so until then.
fn measure(ui: &mut Ui, salt: impl AsIdSalt, label: &str, points: f64, unit: Unit, range: &RangeInclusive<f64>) -> Option<f64> {
    // The step halves before the field, as the dialog's number fields have.
    let (mut stepped, mut out) = (None, None);
    Row::new().id_salt(salt).show(ui, |ui, _| {
        let id = ui.make_persistent_id("effects_measure_steps");
        stepped = crate::framework_transform::measure_steps(ui, id, label, unit, true);
        let shown = TextField::with_codec(label.to_owned(), Bind::given(points), Measure { unit, range: range.clone() })
            .id_salt("effects_measure_field")
            .width_chars(MEASURE_CHARS)
            .show(ui);
        out = Some(shown.events);
    });
    if let Some(by) = stepped {
        let next = (points + by).clamp(*range.start(), *range.end());
        return ((next - points).abs() > 1e-9).then_some(next);
    }
    edited(out?, points)
}

/// A number field named `label` over `value`, in `kind`, kept in `range` and written with at most `decimals`.
pub(crate) fn number(
    ui: &mut Ui,
    salt: impl AsIdSalt,
    label: &str,
    value: f64,
    kind: UnitKind,
    range: RangeInclusive<f64>,
    decimals: usize,
) -> Option<f64> {
    let field = NumberField::new(label.to_owned(), Bind::given(Some(value)))
        .id_salt(salt)
        .unit_kind(kind)
        .range(range)
        .step(1.0)
        .step_arrows(StepArrows::Leading);
    let field = if decimals == 0 { field.snap_typed(true).fixed_decimals(0) } else { field };
    let out = field.commit_decimals(decimals).show(ui);
    edited(out.edit.events, Some(value)).flatten().filter(|v| v.is_finite())
}

/// A check box labelled `label` over `value`; the new value once it is toggled.
pub(crate) fn check(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: bool) -> Option<bool> {
    check_if(ui, salt, label, value, true)
}

/// [`check`], greyed unless `enabled`.
fn check_if(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: bool, enabled: bool) -> Option<bool> {
    let out = Checkbox::new(Bind::given(value)).label(label.to_owned()).id_salt(salt).enabled(enabled).show(ui);
    edited(out.events, value)
}

/// A select named `label` over `value` among `entries`; the new value once one is picked.
pub(crate) fn choose<T: Bindable>(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: T, entries: &[Entry<T>]) -> Option<T> {
    let out = Select::new(label.to_owned(), Bind::given(value.clone()), entries).id_salt(salt).show(ui);
    edited(out.events, value)
}

/// The level a style or the Effects dialog sets effects for, among `levels` (id and label), showing `current`: the
/// level picked. Disabled, it shows the level and takes no pick (Object Style Options, which sets the object level
/// only).
pub(crate) fn level(ui: &mut Ui, salt: impl AsIdSalt, label: &str, levels: &[(String, String)], current: &str, enabled: bool) -> Option<String> {
    let entries: Vec<Entry<String>> = levels.iter().map(|(id, name)| Entry::new(id.clone(), name.clone())).collect();
    let out = Select::new(label.to_owned(), Bind::given(current.to_owned()), &entries).id_salt(salt).enabled(enabled).show(ui);
    edited(out.events, current.to_owned()).filter(|_| enabled)
}

/// The column of the effect list's on boxes, and the column of its effect names.
const ON: ColumnKey = ColumnKey::new("on");
const NAME: ColumnKey = ColumnKey::new("name");

/// The rows of the effect list: each page's key, its name, and whether its effect is on (`None` for Transparency,
/// the object's own, which has no box).
struct Rows(Vec<(String, String, Option<bool>)>);

impl DisplayOrder<String> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> String {
        self.0.get(at).map(|row| row.0.clone()).unwrap_or_default()
    }

    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.get(at).map(|row| std::borrow::Cow::Borrowed(row.1.as_str()))
    }
}

impl ItemSource<String> for Rows {}

/// What the effect list asked for in one pass: the page to show, and the boxes flipped, in order.
#[derive(Default)]
struct Picked {
    page: Option<String>,
    switched: Vec<(String, bool)>,
}

/// The effect list, as InDesign's (and as New Object Style's page lists): the row of the effect `shown` is selected, and
/// each effect but Transparency has its on box before its name. A click on a row, the arrow keys and Enter show its
/// page. The box is a real check box in the row's on cell, with the check box's own press (a click on it flips it, a
/// press dragged away does not) and its own key stop (Forward from the row).
fn effect_list(ui: &mut Ui, label: String, rows: &Rows, shown: &str) -> Picked {
    let selection = if rows.0.iter().any(|row| row.0 == shown) { Selection::single(shown.to_owned()) } else { Selection::default() };
    let columns = vec![ColumnSpec::new(ON, Label::Empty, ColumnWidth::Toggle), ColumnSpec::new(NAME, Label::Empty, ColumnWidth::Content)];
    let flipped: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let out = List::<String>::new(label)
        .id_salt("effects_pages")
        .select(SelectMode::Single)
        .activate(ActivateOn::Click)
        .allow_empty(false)
        .header(false)
        .sizing(Sizing::Content)
        .natural_height(true)
        .columns(columns)
        .selection(Bind::given(selection))
        .show_items(ui, rows, &mut |key, icx| {
            let Some((_, name, on)) = rows.0.iter().find(|row| row.0 == *key) else { return ListRow::spacer() };
            // The on column holds a cell on every row (empty on Transparency's), so each name stands in the name column.
            let row = ListRow::new(name.clone()).cells(icx.cells()).cell(ON, "");
            let Some(before) = *on else { return row };
            let (page, flipped) = (key.clone(), flipped.clone());
            // The box is named by its effect ("Drop Shadow"); its label shows no text in a cell.
            let on = Checkbox::new(Bind::given(before)).label(name.clone()).id_salt(("effects", "include", key.clone()));
            row.cell_field(ON, on, move |out| {
                if let Some(next) = edited(out.events, before) {
                    flipped.borrow_mut().push((page, next));
                }
            })
        });
    let mut picked = Picked { page: None, switched: flipped.take() };
    for event in out.events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                if let Some(key) = keys.last() {
                    picked.page = Some(key.clone());
                }
            }
            CollectionEvent::Activate(key) => picked.page = Some(key),
            _ => {}
        }
    }
    picked
}

/// A heading over a group of fields and the group, named by it.
fn section(ui: &mut Ui, title: String, mut fields: impl FnMut(&mut Ui)) {
    Text::new(title.clone()).role(TypeRole::BodyStrong).show(ui);
    FieldGroup::new(title).show(ui, |ui, _| fields(ui));
}

/// A labelled field holding one control.
pub(crate) fn field(ui: &mut Ui, label: &str, mut control: impl FnMut(&mut Ui)) {
    Field::new(label.to_owned()).show(ui, |ui, _| control(ui));
}

/// The value of `fx` at `path`.
fn fx<'a>(d: &'a Dialog, path: &[&str]) -> &'a Value {
    let mut v = d.fields.get("fx").unwrap_or(&Value::Null);
    for k in path {
        v = &v[*k];
    }
    v
}

/// A length of `fx` at `path`, in the document's unit (stored in points), of which `range` can be entered.
fn length(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, unit: Unit, range: &RangeInclusive<f64>) {
    if let Some(v) = measure(ui, ("fx", path.join(".")), label, num(d, path), unit, range) {
        set(d, path, json!(v));
    }
}

/// An opacity of `fx` at `path` (0–1, shown as %).
fn percent_of_one(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str) {
    if let Some(v) = number(ui, ("fx", path.join(".")), label, (num(d, path) * 100.0).round(), UnitKind::Percent, 0.0..=100.0, 0) {
        set(d, path, json!(v / 100.0));
    }
}

/// A percentage of `fx` at `path`, kept in `range`.
fn percent(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, range: RangeInclusive<f64>) {
    if let Some(v) = number(ui, ("fx", path.join(".")), label, num(d, path), UnitKind::Percent, range, 0) {
        set(d, path, json!(v));
    }
}

/// A flag of `fx` at `path`.
fn flag(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str) {
    if let Some(v) = check(ui, ("fx", path.join(".")), label, fx(d, path).as_bool().unwrap_or(false)) {
        set(d, path, json!(v));
    }
}

/// The effect's own angle at `path`, or with Use Global Light (`own` false) the document's global light angle:
/// editing it then changes that one, for every effect that uses it. The dial and the field both edit it.
fn angle(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, own: bool) {
    let value = if own { num(d, path) } else { cx.light.0 };
    let edit = ui.add_enabled_ui(own || cx.light_editable, |ui| dial(ui, &path.join("."), label, value));
    if let Some(v) = edit.inner.map(super::wrap_angle) {
        set_light(d, path, GLOBAL_LIGHT, own, v);
        // A line drawn with the Gradient Feather tool would be used instead of the angle.
        let line = ["gradientFeather", "vector"];
        if path[0] == line[0] && !fx(d, &line).is_null() {
            set(d, &line, Value::Null);
        }
    }
}

/// The edit of an angle or altitude: of the effect's own at `path`, or with Use Global Light (`own` false) of the
/// document's, which the dialog keeps as `global`.
fn set_light(d: &mut Dialog, path: &[&str], global: &str, own: bool, value: f64) {
    if own {
        set(d, path, json!(value));
    } else {
        d.fields.insert(global.into(), json!(value));
    }
}

/// [`angle`] for the effect of `page`, which has an altitude too: a drag in the dial sets both, each only when it
/// changes.
fn light_field(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str, label: &str, own: bool) {
    let paths = [[page, "angle"], [page, "altitude"]];
    let light = if own { [num(d, &paths[0]), num(d, &paths[1])] } else { [cx.light.0, cx.light.1] };
    let edit = ui.add_enabled_ui(own || cx.light_editable, |ui| light_dial(ui, page, label, cx.tr("Altitude:"), light));
    for ((path, global), v) in paths.iter().zip([GLOBAL_LIGHT, GLOBAL_ALTITUDE]).zip(edit.inner) {
        if let Some(v) = v {
            set_light(d, path, global, own, v);
        }
    }
}

/// An angle in degrees edited by a dial and by typing, both named `label`; the new value once either changes it.
fn dial(ui: &mut Ui, salt: &str, label: &str, value: f64) -> Option<f64> {
    let mut next = None;
    Row::new().id_salt(("fx_angle", salt.to_owned())).show(ui, |ui, _| {
        let dial = AngleDial::new(Bind::given(value)).label(label.to_owned()).id_salt(("fx_dial", salt.to_owned())).show(ui);
        if let Some(v) = edited(dial.events, value) {
            next = Some(v);
        }
        if let Some(v) = degrees(ui, salt.to_owned(), label, value, -180.0..=180.0) {
            next = Some(v);
        }
    });
    next
}

/// The angle and altitude `light` in degrees, edited together by a dial whose radius is the altitude (which `altitude`
/// names), and the angle by typing too: the new value of each that changed.
pub(crate) fn light_dial(ui: &mut Ui, salt: &str, label: &str, altitude: String, light: [f64; 2]) -> [Option<f64>; 2] {
    let mut next = light;
    Row::new().id_salt(("fx_light", salt.to_owned())).show(ui, |ui, _| {
        let dial = LightDial::new(label.to_owned(), altitude.clone(), Bind::given(light)).id_salt(("fx_light_dial", salt.to_owned())).show(ui);
        if let Some(v) = edited(dial.events, light) {
            next = v;
        }
        if let Some(v) = degrees(ui, (salt.to_owned(), "angle"), label, light[0], -180.0..=180.0) {
            next[0] = super::wrap_angle(v);
        }
    });
    [0, 1].map(|at| (next[at] != light[at]).then_some(next[at]))
}

/// The altitude `value` of a light in degrees, by typing, named `label`; the new value once it is edited.
pub(crate) fn altitude_degrees(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: f64) -> Option<f64> {
    degrees(ui, salt, label, value, 0.0..=90.0)
}

/// An angle in degrees to a tenth, by typing.
fn degrees(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: f64, range: RangeInclusive<f64>) -> Option<f64> {
    number(ui, ("fx_degrees", salt), label, value, UnitKind::Degrees, range, 1)
}

/// A number edited by a slider and by typing, both named `label`; the new value once either changes it.
fn slid(ui: &mut Ui, salt: impl AsIdSalt, label: &str, value: f64, kind: UnitKind, range: RangeInclusive<f64>) -> Option<f64> {
    let out = SliderField::new(label.to_owned(), Bind::given(value), range)
        .id_salt(salt)
        .layout(SliderFieldLayout::Inline)
        .unit_kind(kind)
        .step(1.0)
        .show(ui);
    edited(out.edit.events, value).filter(|v| v.is_finite())
}

/// Noise: how much grain the effect's opacity has (percent of `fx` at `path`).
fn noise_field(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str) {
    if let Some(v) = slid(ui, ("fx", path.join(".")), label, num(d, path), UnitKind::Percent, 0.0..=100.0) {
        set(d, path, json!(v));
    }
}

/// The height of the light above the page: the effect's own at `path`, or with Use Global Light (`own` false) the
/// document's, as [`angle`] is its direction.
fn altitude_field(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, own: bool) {
    let value = if own { num(d, path) } else { cx.light.1 };
    let edit = ui.add_enabled_ui(own || cx.light_editable, |ui| altitude_degrees(ui, path.join("."), label, value));
    if let Some(v) = edit.inner {
        set_light(d, path, GLOBAL_ALTITUDE, own, v);
    }
}

/// Distance and angle as an X (`y_axis` false) or Y offset: InDesign's, the shadow falls away from the light.
/// Editing an offset sets the distance and (without Global Light) the angle. The distance has a limit of its own, so
/// two offsets near theirs come back shorter.
fn offset(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, unit: Unit, global: f64, y_axis: bool) {
    let gl = fx(d, &[key, "globalLight"]).as_bool().unwrap_or(false);
    let a = if gl { global } else { num(d, &[key, "angle"]) }.to_radians();
    let dist = num(d, &[key, "distance"]);
    let (x, y) = (-dist * a.cos(), dist * a.sin());
    let shown = if y_axis { y } else { x };
    let Some(v) = measure(ui, ("fx_offset", key.to_owned(), y_axis), label, shown, unit, &SHADOW_OFFSETS) else { return };
    let (x, y) = if y_axis { (x, v) } else { (v, y) };
    set(d, &[key, "distance"], json!(x.hypot(y).min(*EFFECT_DISTANCES.end())));
    if !gl {
        set(d, &[key, "angle"], json!(y.atan2(-x).to_degrees()));
    }
}

/// The document the dialog's values belong to: the one the Effects dialog opened on (None once
/// it is closed), or the active one for a dialog that records none (Object Style Options).
pub(crate) fn dialog_doc<'a>(app: &'a DesignApp, d: &Dialog) -> Option<&'a designcraft_engine::DocState> {
    match d.fields.get(super::DOC).and_then(Value::as_u64) {
        Some(uid) => app.session.documents().iter().find(|st| st.uid == uid),
        None => app.session.active(),
    }
}

/// A button in the color of the swatch at `path` of `fx`, which opens the document's swatches to pick another. Its name
/// and tooltip say what it colors (`label`) and the swatch, also one the document no longer has.
fn color_button(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str) {
    let cur = fx(d, path).as_str().unwrap_or("[Black]").to_owned();
    let doc = dialog_doc(app, d).map(|st| &st.doc);
    let entries: Vec<Entry<String>> = doc.map_or_else(Vec::new, |doc| {
        doc.swatches.iter().filter(|w| !w.hidden || w.name == cur).map(|w| Entry::new(w.name.clone(), w.name.clone())).collect()
    });
    let named = |name: &str| format!("{label}: {name}");
    let out = Select::new(label.to_owned(), Bind::given(cur.clone()), &entries)
        .id_salt(("fx", path.join(".")))
        .look(SelectLook::Fitted)
        .unlisted_label(cur.clone())
        .picture(|name: &String, cx: &ContentPainterCx<'_>, rect: Rect| {
            let (color, gradient) = doc.map_or((None, None), |doc| crate::widgets::swatch_colors(doc, name, 1.0));
            crate::widgets::paint_chip(&cx.painter, rect, color, gradient);
            let edge = crate::theme::Tokens::get(cx.painter.ctx()).input_border;
            cx.painter.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
        })
        .picture_only()
        .named_by(|name: &String| Label::from(named(name)))
        .tooltip(named(&cur))
        .show(ui);
    if let Some(name) = edited(out.events, cur) {
        set(d, path, json!(name));
    }
}

/// The document name of the blend mode of `fx` at `path`. Unset, it is the one the effect starts with: Screen for a
/// glow and a bevel's highlight, Multiply for the rest.
fn mode_name<'a>(d: &'a Dialog, path: &[&str]) -> &'a str {
    let screened = path.iter().any(|k| k.ends_with("Glow") || *k == "highlightMode");
    fx(d, path).as_str().unwrap_or(if screened { "Screen" } else { "Multiply" })
}

/// A choice of the blend mode of `fx` at `path`.
fn mode(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, tr: &dyn Fn(&str) -> String) {
    let name = |m: &designcraft_color::BlendMode| serde_json::to_value(m).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    let cur = mode_name(d, path).to_owned();
    let entries: Vec<Entry<String>> = designcraft_color::BlendMode::ALL.iter().map(|m| Entry::new(name(m), tr(m.label()))).collect();
    if let Some(m) = choose(ui, ("fx_mode", path.join(".")), label, cur, &entries) {
        set(d, path, json!(m));
    }
}

/// A choice of `fx` at `path` among `options` (value, label), shown as `fallback` while unset.
fn option(ui: &mut Ui, d: &mut Dialog, path: &[&str], label: &str, options: &[(Value, &str)], fallback: Value, tr: &dyn Fn(&str) -> String) {
    let cur = match fx(d, path) {
        Value::Null => fallback,
        v => v.clone(),
    };
    let entries: Vec<Entry<Value>> = options.iter().map(|(v, l)| Entry::new(v.clone(), tr(l))).collect();
    if let Some(v) = choose(ui, ("fx", path.join(".")), label, cur, &entries) {
        set(d, path, v);
    }
}

/// What a page's controls read besides the draft.
#[derive(Clone, Copy)]
pub(super) struct PageCx<'a> {
    app: &'a DesignApp,
    /// The document's unit.
    unit: Unit,
    /// The document's global light, its angle and its altitude, as the dialog will set it (an edit in it shows at once).
    light: (f64, f64),
    /// Whether the dialog can change the global light: Object Style Options, which sets a style, can't.
    light_editable: bool,
}

impl PageCx<'_> {
    /// The app's language.
    pub(super) fn lang(&self) -> &str {
        self.app.ui.language.as_str()
    }

    /// `s` in the app's language.
    pub(super) fn tr(&self, s: &str) -> String {
        crate::i18n::tr(self.lang(), s).to_owned()
    }
}

/// The settings the page of an effect shows (its key in [`PAGES`]) for the draft `d`.
fn sections(page: &str, d: &Dialog) -> &'static [controls::Section] {
    match page {
        "transparency" => transparency::TRANSPARENCY,
        "dropShadow" => shadows::DROP_SHADOW,
        "innerShadow" => shadows::INNER_SHADOW,
        "outerGlow" => shadows::OUTER_GLOW,
        "innerGlow" => shadows::INNER_GLOW,
        "bevel" => bevel::BEVEL,
        "satin" => bevel::SATIN,
        "feather" => feathers::BASIC,
        "directionalFeather" => feathers::DIRECTIONAL,
        "gradientFeather" if fx(d, &["gradientFeather", "radial"]).as_bool().unwrap_or(false) => feathers::RADIAL,
        "gradientFeather" => feathers::GRADIENT,
        _ => &[],
    }
}

/// The controls of `page`, in order (tests).
#[cfg(test)]
pub(super) fn controls_of(page: &str) -> Vec<controls::Control> {
    sections(page, &Dialog::new(super::ID, json!({}))).iter().flat_map(|s| s.rows.iter().copied().flatten().copied()).collect()
}

/// The settings of `page`, as the native page shows them: the same fields, in the document's unit.
pub(crate) fn page(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, page: &str) {
    stops::shown_page(d, page);
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let unit = dialog_doc(app, d).map_or(Unit::Points, |st| st.doc.settings.horizontal_units);
    let settings = dialog_doc(app, d).map(|st| (st.doc.settings.global_light, st.doc.settings.global_altitude));
    let (angle, altitude) = settings.unwrap_or((120.0, designcraft_doc::DEFAULT_LIGHT_ALTITUDE));
    let edited = |key: &str, now: f64| d.fields.get(key).and_then(Value::as_f64).unwrap_or(now);
    let light = (edited(GLOBAL_LIGHT, angle), edited(GLOBAL_ALTITUDE, altitude));
    let title = PAGES.iter().find(|p| p.0 == page).map_or("Transparency", |p| p.1);
    let cx = PageCx { app, unit, light, light_editable: d.fields.contains_key(OPENED) };
    Stack::new().id_salt(("fx_page", page.to_owned())).fill_width().show(ui, |ui, _| {
        Text::new(tr(title)).role(TypeRole::Heading).show(ui);
        controls::show(&cx, ui, d, page, sections(page, d));
    });
}

/// The Effects dialog's form: Settings for, the effect list (a box turns an effect on, choosing its name shows its
/// settings and turns it on), the summary, the settings of the effect shown and Preview.
pub(crate) fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let shown = d.fields.get("page").and_then(Value::as_str).unwrap_or("transparency").to_owned();
    let view: &DesignApp = app;
    let group = d.fields.get("group").and_then(Value::as_bool).unwrap_or(false);
    let current = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
    let levels: Vec<(String, String)> = match d.fields.get("levels").and_then(Value::as_object) {
        Some(drafted) => designcraft_doc::Level::ALL
            .into_iter()
            .filter(|l| drafted.contains_key(l.id()) || l.id() == current)
            .map(|l| (l.id().to_owned(), tr(level_label(l, group))))
            .collect(),
        None => vec![(current.clone(), tr(level_label(designcraft_doc::Level::Object, group)))],
    };
    Stack::new().id_salt("effects_form").fill_width().show(ui, |ui, _| {
        field(ui, &tr("Settings for:"), |ui| {
            if let Some(to) = level(ui, "fx_level", &tr("Settings for:"), &levels, &current, levels.len() > 1) {
                show_level(d, &to);
                let name = levels.iter().find(|l| l.0 == to).map_or("", |l| l.1.as_str());
                craft_ui_widgets::contract::announce(
                    ui.ctx(),
                    format!("{} {name}", tr("Settings for:")),
                    craft_ui_widgets::contract::Politeness::Polite,
                );
            }
        });
        Row::new().id_salt("effects_columns").show(ui, |ui, _| {
            Stack::new().id_salt("effects_list").show(ui, |ui, _| {
                let fx = d.fields.get("fx").cloned().unwrap_or(Value::Null);
                let rows = Rows(
                    PAGES.iter().map(|(key, label)| ((*key).to_owned(), tr(label), (*key != "transparency").then(|| is_on(&fx, key)))).collect(),
                );
                let picked = effect_list(ui, tr("Effects"), &rows, &shown);
                if let Some(f) = d.fields.get_mut("fx") {
                    for (key, on) in &picked.switched {
                        switch(f, key, *on);
                    }
                }
                for (key, _) in &picked.switched {
                    mark_switched(d, key);
                }
                if let Some(page) = picked.page.filter(|page| *page != shown) {
                    d.fields.insert("page".into(), json!(page));
                    // Choosing an effect turns it on, unless its own box was just turned off in the same pass.
                    if !picked.switched.iter().any(|(key, _)| *key == page)
                        && let Some(f) = d.fields.get_mut("fx")
                    {
                        turn_on(f, &page);
                        mark_switched(d, &page);
                    }
                }
                Text::new(summary(&lang, d)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            });
            // The settings of each level are fields of their own: a value typed and not yet committed is dropped when
            // another level is shown, never committed into that level.
            let level = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
            Stack::new().id_salt(("effects_settings", level.clone())).fill_width().show(ui, |ui, _| {
                page(view, ui, d, &shown);
                // The Stroke and Text levels' effects follow what they paint, which an open path has too.
                if EDGE_PAGES.contains(&shown.as_str()) && !matches!(level.as_str(), "stroke" | "text") && all_open_paths(view, d) {
                    Text::new(tr(CLOSED_SHAPE_NOTE)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                }
            });
        });
        if let Some(on) = check(ui, "fx_preview", &tr("Preview"), d.fields.get("preview").and_then(Value::as_bool).unwrap_or(false)) {
            d.fields.insert("preview".into(), json!(on));
        }
        if let Some(status) = d.fields.get("status").and_then(Value::as_str) {
            Text::new(tr(status)).shade(Shade::Muted).show(ui);
        }
    });
    // The page shows the draft while Preview is on: once per shown pass, never from a measuring one.
    if !ui.is_sizing_pass() && !craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        preview(app, d);
    }
    None
}
