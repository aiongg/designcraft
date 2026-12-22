//! Framework forms of the colour dialogs: the Color Picker, Swatch Options, Color Group Options, Layer Options and
//! Color Theme.
//!
//! Each form edits the same `Dialog` draft its native body edits, and OK and Cancel go through the host's `confirm` and
//! `cancel`, so the commands, the document and its undo steps are the native windows'. The Color Picker is the
//! framework's own `ColorPicker` in its Full layout (InDesign's and Photoshop's picker), with CMYK through the
//! document's working space. The native bodies stay in `dialogs.rs` and `options.rs` for the browser build.

use super::framework::Form;
use super::options::{LAB_KEYS, dialog_color, set_color};
use super::{PickComp, Picked, nums, picked_of, store_picked};
use crate::DesignApp;
use crate::color_entry::{EntryMode, document_rgb, srgba};
use crate::dialogs::Dialog;
use crate::effects_dialog::form::{check, choose, edited};
use craft_behavior::{ColumnWidth, Mixed};
use craft_color_ui::AreaMode;
use craft_color_ui::ui::{ColorPicker, ColorPickerLayout, ColorPopover, ColorWarning, PickedColor, ScreenPickGesture};
use craft_theme::{Channel, ColorModel, DefaultOn, HsbModel, LabModel, MAX_CHANNELS, ModelValues, RgbModel, Srgba};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Checkbox, Swatch};
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup, SliderField, SliderFieldLayout};
use craft_ui_widgets::layout_components::{Grid, Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::text::{NumberField, TextField};
use designcraft_color::Color;
use egui::Ui;
use serde_json::{Value, json};

/// The Color Picker: the colour space view's caption over the area and strip, the new colour over the one it replaces,
/// every model's channels, the hex field and the eyedropper; Add CMYK, RGB and Lab Swatch under them. It opens with the focus where
/// the picker puts it, on its hex digits, selected, so a pasted or typed code replaces them at once.
pub(crate) const COLOR_PICKER: Form = Form::new(color_picker).width(580.0).initial_focus(Initial::Keep);
/// Swatch Options: the swatch's name and what its kind lets the user change.
pub(crate) const SWATCH_OPTIONS: Form = Form::new(swatch_options);
/// Color Group Options: the group's name.
pub(crate) const COLOR_GROUP_OPTIONS: Form = Form::new(color_group_options);
/// Layer Options: the layer's name, colour and flags.
pub(crate) const LAYER_SETTINGS: Form = Form::new(layer_settings);
/// Color Theme: the theme's name and its colours, added to the swatches on OK.
pub(crate) const COLOR_THEME: Form = Form::new(color_theme);

/// `s` in the interface language.
fn tr(app: &DesignApp, s: &str) -> String {
    crate::i18n::tr(&app.ui.language, s).to_owned()
}

/// A text field over the string draft field `key`, named `label`.
fn text_field(ui: &mut Ui, d: &mut Dialog, key: &str, label: String, enabled: bool) {
    let text = d.s(key);
    let out = TextField::new(label, Bind::given(text.clone())).id_salt(("color_text", key.to_owned())).limit(None::<usize>).enabled(enabled).show(ui);
    if let Some(next) = edited(out.events, text) {
        d.fields.insert(key.into(), Value::String(next));
    }
}

/// A check box over the bool draft field `key`.
fn flag(ui: &mut Ui, d: &mut Dialog, key: &str, label: String) {
    if let Some(on) = check(ui, ("color_check", key.to_owned()), &label, d.b(key)) {
        d.fields.insert(key.into(), json!(on));
    }
}

/// Why OK was refused, until the next try.
fn status(app: &DesignApp, ui: &mut Ui, d: &Dialog) {
    let s = d.s("status");
    if !s.is_empty() {
        Text::new(tr(app, &s)).show(ui);
    }
}

/// An encoded sRGB colour from 0..1 channels.
fn srgb(rgb: [f32; 3]) -> Srgba {
    Srgba::rgb(rgb[0], rgb[1], rgb[2])
}

/// The document's CMYK as the Color Picker shows it: inks through the working CMYK space with the working intent,
/// as the native picker's fields and its OK convert them, so the inks typed are the inks applied.
struct WorkingCmyk;

const CMYK_CHANNELS: [Channel; 4] = [
    Channel { name: "Cyan", qualified: "CMYK cyan", label: "C", min: 0.0, max: 100.0, unit: "%", decimals: 0, step: 1.0, track_stops: 9 },
    Channel { name: "Magenta", qualified: "CMYK magenta", label: "M", min: 0.0, max: 100.0, unit: "%", decimals: 0, step: 1.0, track_stops: 9 },
    Channel { name: "Yellow", qualified: "CMYK yellow", label: "Y", min: 0.0, max: 100.0, unit: "%", decimals: 0, step: 1.0, track_stops: 9 },
    Channel { name: "Black", qualified: "CMYK black", label: "K", min: 0.0, max: 100.0, unit: "%", decimals: 0, step: 1.0, track_stops: 9 },
];

impl ColorModel for WorkingCmyk {
    fn id(&self) -> &'static str {
        "cmyk"
    }

    fn name(&self) -> &'static str {
        "CMYK"
    }

    fn channels(&self) -> &[Channel] {
        &CMYK_CHANNELS
    }

    fn from_srgb(&self, color: Srgba) -> ModelValues {
        ModelValues::new(self.id(), &working_cmyk([color.r, color.g, color.b]))
    }

    fn to_srgb(&self, values: &[f32; MAX_CHANNELS]) -> Srgba {
        let [c, m, y, k] = [values[0], values[1], values[2], values[3]].map(|v| v / 100.0);
        srgb(Color::Cmyk { c, m, y, k }.to_rgb().map(|v| v.clamp(0.0, 1.0)))
    }

    fn default_on(&self) -> DefaultOn {
        DefaultOn { full: false, compact: false }
    }
}

/// The inks, in percent, of the colour of the screen `rgb` in the working CMYK space.
fn working_cmyk(rgb: [f32; 3]) -> [f32; 4] {
    let [r, g, b] = document_rgb(srgb(rgb));
    inks(&Color::rgb(r, g, b))
}

/// The inks, in percent, `c` prints in.
fn inks(c: &Color) -> [f32; 4] {
    EntryMode::Cmyk.values(c).map(|v| v as f32)
}

/// A model of the picker over the document's own numbers. The picker holds a colour of the screen and asks a model for its
/// values: the draft's own while that is the colour shown, so a colour the screen can't show keeps its numbers.
struct DocumentModel {
    mode: EntryMode,
    /// The model as the framework knows it: its key, name and channels.
    base: &'static dyn ColorModel,
    shown: Srgba,
    held: Color,
}

impl DocumentModel {
    /// The picker's models, in its field order, over the draft's colour `held`, which it shows as `shown`.
    fn all(shown: Srgba, held: Color) -> [DocumentModel; 4] {
        const BASES: [(EntryMode, &dyn ColorModel); 4] =
            [(EntryMode::Hsb, &HsbModel), (EntryMode::Rgb, &RgbModel), (EntryMode::Lab, &LabModel), (EntryMode::Cmyk, &WorkingCmyk)];
        BASES.map(|(mode, base)| DocumentModel { mode, base, shown, held })
    }
}

impl ColorModel for DocumentModel {
    fn id(&self) -> &'static str {
        self.base.id()
    }

    fn name(&self) -> &'static str {
        self.base.name()
    }

    fn channels(&self) -> &[Channel] {
        self.base.channels()
    }

    fn from_srgb(&self, color: Srgba) -> ModelValues {
        let c = if color.same_rgb8(self.shown) {
            self.held
        } else {
            let [r, g, b] = document_rgb(color);
            Color::rgb(r, g, b)
        };
        ModelValues::new(self.id(), &self.mode.values(&c).map(|v| v as f32))
    }

    fn to_srgb(&self, values: &[f32; MAX_CHANNELS]) -> Srgba {
        srgba(&self.mode.color(values.map(f64::from)))
    }

    fn default_on(&self) -> DefaultOn {
        self.base.default_on()
    }
}

/// What the area shows for the picker's component key, and back.
const AREA_MODES: [(&str, AreaMode); 9] = [
    ("h", AreaMode::Hue),
    ("s", AreaMode::Saturation),
    ("b", AreaMode::Brightness),
    ("r", AreaMode::Red),
    ("g", AreaMode::Green),
    ("bl", AreaMode::Blue),
    ("l", AreaMode::LabL),
    ("la", AreaMode::LabA),
    ("lb", AreaMode::LabB),
];

/// The model a kept value names, as the picker's models spell it.
fn model_id(id: &str) -> Option<&'static str> {
    ["hsb", "rgb", "lab", "cmyk"].into_iter().find(|m| *m == id)
}

/// The values the picker keeps with the draft's colour: those of the model the user last edited it in (`_kept`), else
/// the CMYK inks of a colour opened or typed as CMYK.
fn kept(d: &Dialog) -> Option<ModelValues> {
    if let Some(k) = d.fields.get("_kept")
        && let Some(model) = k.get("model").and_then(Value::as_str).and_then(model_id)
    {
        let values: Vec<f32> = k.get("values").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect();
        return Some(ModelValues::new(model, &values));
    }
    (d.s("model") == "cmyk").then(|| nums::<4>(d, "cmyk")).flatten().map(|c| ModelValues::new("cmyk", &c.map(|v| v as f32)))
}

/// The draft's colour in the model OK applies it in, or `None` when a field of it is missing.
pub(super) fn draft_color(d: &Dialog) -> Option<Color> {
    let f = |v: f64| v as f32;
    match d.s("model").as_str() {
        "cmyk" => nums::<4>(d, "cmyk").map(|v| v.map(|v| f(v / 100.0))).map(|[c, m, y, k]| Color::cmyk(c, m, y, k)),
        "lab" => nums::<3>(d, "_lab").map(|v| v.map(f)).map(|[l, a, b]| Color::lab(l, a, b)),
        _ => nums::<3>(d, "rgb").map(|v| v.map(|v| f(v / 255.0))).map(|[r, g, b]| Color::rgb(r, g, b)),
    }
}

/// The document colour the picker shows: the inks or the Lab values OK applies, else the draft's RGB numbers. A CMYK draft
/// edited in another model (`_apart`) shows the colour entered; its inks are the closest to it.
fn held_color(d: &Dialog) -> Color {
    let own = match d.s("model").as_str() {
        "cmyk" if !d.b("_apart") => draft_color(d),
        "lab" => draft_color(d),
        _ => None,
    };
    own.unwrap_or_else(|| {
        let [r, g, b] = picked_of(d).rgb;
        Color::rgb(r, g, b)
    })
}

/// Whether two colours of the screen are the same but for the rounding of a way through the document's RGB and back.
fn near(a: Srgba, b: Srgba) -> bool {
    [a.r - b.r, a.g - b.g, a.b - b.b].iter().all(|step| step.abs() <= 1.5 / 255.0)
}

/// `c` as the picker takes a colour, with its values in its own model.
fn picked_color(c: &Color) -> PickedColor {
    let mode = match c {
        Color::Cmyk { .. } => EntryMode::Cmyk,
        Color::Lab { .. } => EntryMode::Lab,
        Color::Rgb { .. } | Color::Gray { .. } => EntryMode::Rgb,
    };
    let values: Vec<f32> = mode.values(c).iter().map(|v| *v as f32).collect();
    match model_id(mode.id()) {
        Some(model) => PickedColor::in_model(srgba(c), ModelValues::new(model, &values)),
        None => PickedColor::rgb(srgba(c)),
    }
}

/// The draft after the picker set `picked`: its colour in every space and the values of the model it was edited in, all in
/// the document's own numbers. Values typed in a field are those numbers. The area and the strip count red, green, blue
/// and HSB on the screen, and hex digits and a sample are colours of the screen: those become the document colour that
/// shows the same.
///
/// Red, green or blue makes the colour RGB, typed inks make it CMYK and Lab values Lab. An edit in no model of its own
/// (hex digits, a sample) and an HSB one make a Lab colour RGB: the Lab values no longer are what was entered.
fn take(d: &mut Dialog, picked: PickedColor) {
    let hue = picked_of(d).hsb[0];
    let mode = picked.model.and_then(|v| EntryMode::parse(v.model));
    // Only the document's numbers give the colour the picker reports for them.
    let entered = picked.model.zip(mode).map(|(v, m)| m.color(v.values.map(f64::from))).filter(|c| {
        let counted_on_screen = matches!(mode, Some(EntryMode::Hsb | EntryMode::Rgb));
        !counted_on_screen || srgba(c).same_rgb8(picked.color)
    });
    let color = entered.unwrap_or_else(|| {
        let [r, g, b] = document_rgb(picked.color);
        Color::rgb(r, g, b)
    });
    let [r, g, b, _] = EntryMode::Rgb.values(&color).map(|v| (v / 255.0) as f32);
    store_picked(d, &Picked::from_rgb([r, g, b], hue));
    d.fields.insert("cmyk".into(), json!(inks(&color)));
    d.fields.insert("_shown".into(), json!([picked.color.r, picked.color.g, picked.color.b]));
    if d.s("model") == "lab" {
        d.fields.insert("model".into(), json!("rgb"));
    }
    d.fields.insert("_apart".into(), json!(d.s("model") == "cmyk" && mode != Some(EntryMode::Cmyk)));
    let Some(values) = picked.model else {
        d.fields.remove("_kept");
        return;
    };
    let v = values.values;
    match values.model {
        "cmyk" => {
            d.fields.insert("cmyk".into(), json!(v));
            d.fields.insert("model".into(), json!("cmyk"));
        }
        "rgb" => {
            if entered.is_some() {
                d.fields.insert("rgb".into(), json!([v[0], v[1], v[2]]));
            }
            d.fields.insert("model".into(), json!("rgb"));
        }
        "hsb" if entered.is_some() => {
            d.fields.insert("_hsb".into(), json!([v[0], v[1] / 100.0, v[2] / 100.0]));
        }
        "lab" => {
            d.fields.insert("_lab".into(), json!([v[0], v[1], v[2]]));
            d.fields.insert("model".into(), json!("lab"));
        }
        _ => {}
    }
    // As the picker reported them: it tells its area's values from the document's by the colour they give.
    d.fields.insert("_kept".into(), json!({"model": values.model, "values": v}));
}

/// What owns the Color Picker's screen picks.
const SCREEN_PICK_OWNER: &str = "color-picker";

/// The Color Picker. Its colour is the draft's (`hex`, the kept HSB and Lab values, the inks); the area shows the
/// component last chosen in any picker. The eyedropper, dragged onto the page and let go there, takes the colour the
/// page shows under it; let go outside the app's windows, the colour on the screen there. A click on it captures the
/// screen, where the next click takes a colour.
fn color_picker(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let old = d.s("hex");
    d.fields.entry("old").or_insert_with(|| json!(old));
    // The component the picker was last left on, unless the opener chose one.
    d.fields.entry("component").or_insert_with(|| json!(app.ui.color_picker_component));
    let p = picked_of(d);
    d.fields.entry("rgb").or_insert_with(|| json!(p.rgb.map(|x| x * 255.0)));
    let held = held_color(d);
    if !d.fields.contains_key("cmyk") {
        d.fields.insert("cmyk".into(), json!(inks(&held)));
    }
    let opened = d.fields.entry("_opened").or_insert_with(|| json!(held)).clone();
    // The colour of the screen the picker itself reported last, while the draft still shows it.
    let last = nums::<3>(d, "_shown").map(|v| srgb(v.map(|v| v as f32)));
    let color = last.filter(|c| near(*c, srgba(&held))).unwrap_or_else(|| srgba(&held));
    let shown = match kept(d) {
        Some(values) => PickedColor::in_model(color, values),
        None => PickedColor::rgb(color),
    };
    let component = PickComp::from_key(&d.s("component")).key();
    let before = AREA_MODES.iter().find(|(key, _)| *key == component).map_or(AreaMode::Red, |(_, mode)| *mode);
    let mut mode = before;
    let replaced = Color::from_hex(&d.s("old")).map_or([0.0; 3], |c| c.to_rgb_uncalibrated());
    // A click on the replaced colour brings back that very colour, not what the screen shows of it.
    let replaced = PickedColor::rgb(srgb(replaced));
    let replaced = serde_json::from_value(opened).ok().map(|c| picked_color(&c)).filter(|c| c.color.same_rgb8(replaced.color)).unwrap_or(replaced);
    let models = DocumentModel::all(color, held);
    // The colour space the area shows, named over it as in InDesign: Lab while a Lab component is chosen, else RGB.
    let space = if matches!(component, "l" | "la" | "lb") { "Lab Color Space View" } else { "RGB Color Space View" };
    Text::new(tr(app, space)).show(ui);
    let alert = draft_color(d).and_then(|c| crate::color_entry::gamut_alert(&c));
    let warning = alert.map(|a| ColorWarning::new(tr(app, "Out of gamut for printing"), srgba(&a.nearest)));
    // The picker shows each channel's own decimals (whole percents too), in the app's number look.
    let out = ColorPicker::new(tr(app, "Color Picker"), Bind::given(shown))
        .layout(ColorPickerLayout::Full)
        .models(models.iter().map(|m| m as &dyn ColorModel))
        .mode(Bind::bound(&mut mode))
        .compare(Mixed::Same(replaced))
        .warnings(warning.clone())
        .eyedropper(true)
        .eyedropper_busy(crate::screen_picker::busy(app))
        .show(ui);
    if let Some(color) = edited(out.events, shown) {
        match (alert, &warning) {
            // A click on the warning sets its colour, in no model: the printable inks themselves, not their conversion
            // to the screen and back.
            (Some(a), Some(w)) if color.model.is_none() && color.color == w.nearest() => take(d, picked_color(&a.nearest)),
            _ => take(d, color),
        }
    }
    if let Some(gesture) = out.screen_pick {
        // A click, or a release outside the app's windows, starts a screen capture; its colour arrives later.
        crate::screen_picker::hold(app, ui.ctx(), d, SCREEN_PICK_OWNER, gesture);
        // The eyedropper takes nothing let go over the picker itself, though a page may lie under it.
        if let ScreenPickGesture::Released { at, .. } = gesture
            && !out.response.rect.contains(at)
            && let Some(rgb) = crate::canvas::color_at(app, ui.ctx(), at)
        {
            take(d, PickedColor::rgb(srgb(rgb.map(|v| f32::from(v) / 255.0))));
        }
    }
    if let Some(color) = crate::screen_picker::take(app, SCREEN_PICK_OWNER) {
        take(d, PickedColor::rgb(color));
    }
    if mode != before
        && let Some((key, _)) = AREA_MODES.iter().find(|(_, m)| *m == mode)
    {
        d.fields.insert("component".into(), json!(key));
        app.ui.color_picker_component = (*key).to_owned();
    }
    // Each button keeps what the fields of its model show: the inks, the document's red, green and blue, the Lab values.
    let added = tr(app, "Added swatch");
    let shown = Row::new().id_salt("color_picker_add_swatches").show(ui, |ui, _| {
        let cmyk = Button::new(tr(app, "Add CMYK Swatch")).id_salt("color_picker_add_swatch").show(ui).clicked();
        let rgb = Button::new(tr(app, "Add RGB Swatch")).id_salt("color_picker_add_rgb_swatch").show(ui).clicked();
        let lab = Button::new(tr(app, "Add Lab Swatch")).id_salt("color_picker_add_lab_swatch").show(ui).clicked();
        (cmyk, rgb, lab)
    });
    let (cmyk, rgb, lab) = shown.inner.unwrap_or_default();
    let color = if lab {
        let [l, a, b, _] = EntryMode::Lab.values(&held_color(d)).map(|v| v as f32);
        Some(json!(Color::lab(l, a, b)))
    } else if rgb {
        let [r, g, b, _] = EntryMode::Rgb.values(&held_color(d)).map(|v| (v / 255.0) as f32);
        Some(json!(Color::rgb(r, g, b)))
    } else if cmyk {
        // The inks the fields show: as typed or given, else the colour converted.
        let shown = nums::<4>(d, "cmyk").unwrap_or_else(|| EntryMode::Cmyk.values(&held_color(d)));
        let [c, m, y, k] = shown.map(f64::round);
        Some(json!({"c": c, "m": m, "y": y, "k": k}))
    } else {
        None
    };
    if let Some(color) = color {
        match app.run("swatch.create", json!({"color": color})) {
            Ok(r) => app.status(format!("{added} {}", r["name"].as_str().unwrap_or(""))),
            Err(e) => app.status(e),
        }
    }
    None
}

/// A colour channel's number field over the draft field `key`, named `label`, within `range`.
fn channel(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, range: std::ops::RangeInclusive<f64>, percent: bool) {
    let value = d.n(key).unwrap_or(0.0);
    Field::new(label.to_owned()).id_salt(("swatch_channel_field", key.to_owned())).show(ui, |ui, _| {
        let field =
            NumberField::new(label.to_owned(), Bind::given(Some(value))).id_salt(("swatch_channel", key.to_owned())).range(range.clone()).step(1.0);
        let field = if percent { field.unit_kind(UnitKind::Percent) } else { field };
        let out = field.commit_decimals(1).show(ui);
        if let Some(Some(v)) = edited(out.edit.events, Some(value)).filter(|v| v.is_some_and(f64::is_finite)) {
            d.fields.insert(key.into(), json!(v));
        }
    });
}

/// Swatch Options: the name (named with its value, or fixed for a system swatch), and the colour type, mode and
/// channels of a colour, the tint of a tint.
fn swatch_options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let kind = d.s("kind");
    let auto = kind == "color" && d.b("nameWithValue");
    if auto && let Some(c) = dialog_color(&d.fields) {
        d.fields.insert("swatchName".into(), json!(designcraft_color::swatch::value_name(c)));
    }
    Stack::new().id_salt("swatch_options").fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, "Swatch Options")).id_salt("swatch_options_fields").show(ui, |ui, _| {
            let editable = !d.b("locked") && !auto;
            Field::new(tr(app, "Swatch Name:")).id_salt("swatch_name_field").show(ui, |ui, _| {
                text_field(ui, d, "swatchName", tr(app, "Swatch Name"), editable);
            });
            if kind == "color" {
                flag(ui, d, "nameWithValue", tr(app, "Name with Color Value"));
            }
            match kind.as_str() {
                "color" | "paper" => {
                    if kind == "color" {
                        Field::new(tr(app, "Color Type:")).id_salt("swatch_color_type_field").show(ui, |ui, _| {
                            let entries = [Entry::new("process".to_owned(), tr(app, "Process")), Entry::new("spot".to_owned(), tr(app, "Spot"))];
                            let cur = if d.s("colorType") == "spot" { "spot" } else { "process" }.to_owned();
                            if let Some(t) = choose(ui, "swatch_color_type", &tr(app, "Color Type"), cur, &entries) {
                                d.fields.insert("colorType".into(), json!(t));
                            }
                        });
                        if d.s("colorType") == "spot" {
                            let overprint = d.b("overprint");
                            let out = Checkbox::new(Bind::given(overprint))
                                .label(tr(app, "Overprint"))
                                .id_salt(("color_check", "overprint"))
                                .tooltip(tr(app, "Objects using this color overprint what is underneath."))
                                .show(ui);
                            if let Some(on) = edited(out.events, overprint) {
                                d.fields.insert("overprint".into(), json!(on));
                            }
                        }
                    }
                    Field::new(tr(app, "Color Mode:")).id_salt("swatch_color_mode_field").show(ui, |ui, _| {
                        let entries =
                            [("cmyk", "CMYK"), ("rgb", "RGB"), ("lab", "Lab"), ("gray", "Gray")].map(|(m, l)| Entry::new(m.to_owned(), tr(app, l)));
                        let cur = match d.s("mode").as_str() {
                            m @ ("rgb" | "gray" | "lab") => m.to_owned(),
                            _ => "cmyk".to_owned(),
                        };
                        if let Some(m) = choose(ui, "swatch_color_mode", &tr(app, "Color Mode"), cur, &entries)
                            && let Some(c) = dialog_color(&d.fields)
                        {
                            set_color(&mut d.fields, c, Some(&m));
                        }
                    });
                    match d.s("mode").as_str() {
                        "rgb" => ["r", "g", "b"].into_iter().for_each(|k| channel(ui, d, k, &k.to_uppercase(), 0.0..=255.0, false)),
                        "gray" => channel(ui, d, "gray", "K", 0.0..=100.0, true),
                        "lab" => {
                            for ((key, label), range) in LAB_KEYS.into_iter().zip(["L", "a", "b"]).zip([0.0..=100.0, -128.0..=127.0, -128.0..=127.0])
                            {
                                channel(ui, d, key, label, range, false);
                            }
                        }
                        _ => ["c", "m", "y", "k"].into_iter().for_each(|k| channel(ui, d, k, &k.to_uppercase(), 0.0..=100.0, true)),
                    }
                    if let Some(c) = dialog_color(&d.fields) {
                        Swatch::new(tr(app, "Color"), srgb(c.to_rgb())).id_salt("swatch_options_color").show(ui);
                    }
                }
                "tint" => {
                    Field::new(tr(app, "Base Color:")).id_salt("swatch_base_field").value(d.s("base")).show(ui, |ui, _| {
                        Text::new(d.s("base")).show(ui);
                    });
                    Field::new(tr(app, "Tint:")).id_salt("swatch_tint_field").show(ui, |ui, _| {
                        let tint = d.n("tint").unwrap_or(100.0);
                        let out = SliderField::new(tr(app, "Tint"), Bind::given(tint), 0.0..=100.0)
                            .id_salt("swatch_tint")
                            .layout(SliderFieldLayout::Inline)
                            .unit_kind(UnitKind::Percent)
                            .step(1.0)
                            .show(ui);
                        if let Some(v) = edited(out.edit.events, tint) {
                            d.fields.insert("tint".into(), json!(v.round()));
                        }
                    });
                }
                "gradient" => {
                    Text::new(tr(app, "Edit the gradient's stops in the Gradient panel.")).show(ui);
                }
                _ => {
                    Text::new(tr(app, "This swatch can't be edited.")).show(ui);
                }
            }
        });
        status(app, ui, d);
    });
    None
}

/// Color Group Options: the group's new name.
fn color_group_options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    Stack::new().id_salt("color_group_options").fill_width().show(ui, |ui, _| {
        Field::new(tr(app, "Name:")).id_salt("color_group_name_field").show(ui, |ui, _| text_field(ui, d, "groupName", tr(app, "Name"), true));
        status(app, ui, d);
    });
    None
}

/// The layer's flags as InDesign lays them out: the layer's own on the left, its guides' on the right.
const FLAG_COLUMNS: [ColumnWidth; 2] = [ColumnWidth::Fixed(150.0), ColumnWidth::Content];

/// Layer Options: name, colour (InDesign's named layer colours, or any colour from the well's picker) and the flags.
fn layer_settings(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let rgb: [u8; 3] = d.fields.get("rgb").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or([0, 0, 0]);
    let named = designcraft_doc::LAYER_COLORS.iter().find(|(_, c)| *c == rgb).map(|(n, _)| (*n).to_owned());
    let well = srgb(rgb.map(|v| f32::from(v) / 255.0));
    Stack::new().id_salt("layer_options").fill_width().show(ui, |ui, _| {
        Field::new(tr(app, "Name:")).id_salt("layer_name_field").show(ui, |ui, _| text_field(ui, d, "name", tr(app, "Name"), true));
        Field::new(tr(app, "Color:")).id_salt("layer_color_field").show(ui, |ui, _| {
            Row::new().id_salt("layer_color_row").show(ui, |ui, _| {
                let entries: Vec<Entry<String>> = designcraft_doc::LAYER_COLORS
                    .iter()
                    .map(|(n, c)| Entry::new((*n).to_owned(), tr(app, n)).swatch(srgb(c.map(|v| f32::from(v) / 255.0))))
                    .collect();
                let out = Select::new(tr(app, "Color"), Bind::given(named.clone().unwrap_or_default()), &entries)
                    .id_salt("layer_color")
                    .placeholder(tr(app, "Custom"))
                    .show(ui);
                if let Some(name) = edited(out.events, named.clone().unwrap_or_default())
                    && let Some((_, c)) = designcraft_doc::LAYER_COLORS.iter().find(|(n, _)| *n == name)
                {
                    d.fields.insert("rgb".into(), json!(c));
                }
                let picked = PickedColor::rgb(well);
                let out = ColorPopover::new(tr(app, "Custom Color"), Bind::given(picked)).show(ui);
                if let Some(c) = edited(out.events, picked) {
                    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    d.fields.insert("rgb".into(), json!([q(c.color.r), q(c.color.g), q(c.color.b)]));
                }
            });
        });
        Grid::new(&FLAG_COLUMNS).id_salt("layer_flags").show(ui, |ui, _| {
            flag(ui, d, "visible", tr(app, "Show Layer"));
            flag(ui, d, "showGuides", tr(app, "Show Guides"));
            flag(ui, d, "locked", tr(app, "Lock Layer"));
            flag(ui, d, "lockGuides", tr(app, "Lock Guides"));
            flag(ui, d, "printable", tr(app, "Print Layer"));
        });
        flag(ui, d, "suppressWrapWhenHidden", tr(app, "Suppress Text Wrap When Layer is Hidden"));
        status(app, ui, d);
    });
    None
}

/// Color Theme: the theme's name and the colours it adds, each a well over its hex code.
fn color_theme(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let colors: Vec<String> =
        d.fields.get("colors").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(5).map(str::to_owned).collect();
    Stack::new().id_salt("color_theme").fill_width().show(ui, |ui, _| {
        Field::new(tr(app, "Name:")).id_salt("color_theme_name_field").show(ui, |ui, _| text_field(ui, d, "name", tr(app, "Name"), true));
        Row::new().id_salt("color_theme_colors").show(ui, |ui, _| {
            for (at, hex) in colors.iter().enumerate() {
                Stack::new().id_salt(("color_theme_color", at)).show(ui, |ui, _| {
                    if let Some(c) = Color::from_hex(hex) {
                        Swatch::new(hex.clone(), srgb(c.to_rgb_uncalibrated())).id_salt(("color_theme_well", at)).show(ui);
                    }
                    Text::new(hex.clone()).shade(Shade::Muted).show(ui);
                });
            }
        });
        status(app, ui, d);
    });
    None
}

#[cfg(test)]
mod tests {
    //! The colour dialogs in the framework's dialog host, driven with real pointer and key events: each form edits its
    //! draft only, and OK runs the command the native dialog ran, as one undo step.

    use super::*;
    use egui::accesskit::{Node, Role, TreeUpdate};
    use egui::{Event, Key, Modifiers, PointerButton};

    struct Window {
        app: DesignApp,
        ctx: egui::Context,
        ax: Option<TreeUpdate>,
        time: f64,
    }

    impl Window {
        fn new(mut app: DesignApp) -> Self {
            app.ui.language = "en".into();
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            app.install_framework(&ctx);
            app.raw_input_hook(&ctx, &mut egui::RawInput::default());
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1100.0))),
                    max_texture_side: Some(8192),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::install_fonts(ui.ctx(), "");
                },
            );
            out.drop_without_applying_deltas();
            let mut w = Window { app, ctx, ax: None, time: 1.0 };
            w.idle();
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1100.0))),
                max_texture_side: Some(8192),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            self.app.raw_input_hook(&self.ctx, &mut input);
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| crate::dialogs::show(&mut self.app, ui.ctx()));
            self.ax = out.platform_output.accesskit_update.take();
            out.drop_without_applying_deltas();
        }

        fn idle(&mut self) {
            for _ in 0..8 {
                self.frame(Vec::new());
            }
        }

        fn key_with(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
            self.frame(Vec::new());
        }

        /// The one accessibility node of `role` that `test` picks, and its bounds.
        fn node(&self, role: Role, what: &str, test: impl Fn(&Node) -> bool) -> (bool, egui::Rect) {
            let rect = |n: &Node| {
                let b = n.bounds().unwrap();
                egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
            };
            let matches: Vec<_> = self.ax.as_ref().unwrap().nodes.iter().filter(|(_, n)| n.role() == role && test(n)).map(|(_, n)| n).collect();
            // A framework text field is a node of its own around its text part's node, both text inputs with the
            // same value: one field when every match lies inside the others' bounds. Take its innermost node.
            let inner = matches.iter().copied().min_by(|a, b| (rect(a).area()).total_cmp(&rect(b).area()));
            let one_field = inner.is_some_and(|inner| matches.iter().all(|n| rect(n).expand(0.5).contains_rect(rect(inner))));
            assert!(one_field, "exactly one {role:?} {what}: {} nodes", matches.len());
            let n = inner.unwrap();
            (n.is_disabled(), rect(n))
        }

        fn named(&self, role: Role, name: &str) -> (bool, egui::Rect) {
            self.node(role, name, |n| n.label() == Some(name))
        }

        fn click_at(&mut self, at: egui::Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            self.idle();
        }

        fn click(&mut self, role: Role, name: &str) {
            let at = self.named(role, name).1.center();
            self.click_at(at);
        }

        /// Replaces the text of the field at `at` with `text` and leaves it with Tab, which commits it.
        fn retype_at(&mut self, at: egui::Pos2, text: &str) {
            self.click_at(at);
            self.key_with(Key::A, Modifiers::COMMAND);
            self.frame(vec![Event::Text(text.into())]);
            self.key_with(Key::Tab, Modifiers::NONE);
            self.idle();
        }

        /// Replaces the text of the text field showing `old`.
        fn retype(&mut self, old: &str, text: &str) {
            let at = self.node(Role::TextInput, old, |n| n.value() == Some(old)).1.center();
            self.retype_at(at, text);
        }

        fn draft(&self) -> &Dialog {
            self.app.ui.dialog.as_ref().expect("the dialog is open")
        }

        fn undo_steps(&self) -> usize {
            self.app.session.active().unwrap().history.undo.len()
        }
    }

    fn app() -> DesignApp {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        app
    }

    fn doc(w: &Window) -> &designcraft_doc::Document {
        &w.app.session.active().unwrap().doc
    }

    #[test]
    fn swatch_options_renames_a_swatch_and_its_objects_follow_in_one_step() {
        let mut app = app();
        app.run("swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": 80, "y": 100, "k": 0}})).unwrap();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200]})).unwrap()["id"].as_u64().unwrap();
        app.run("object.fill", json!({"swatch": "Brand", "ids": [id]})).unwrap();
        crate::dialogs::open_swatch_options(&mut app, "Brand").unwrap();
        let mut w = Window::new(app);
        let steps = w.undo_steps();
        w.retype("Brand", "Signal Orange");
        assert_eq!(w.draft().s("swatchName"), "Signal Orange");
        assert!(doc(&w).swatch("Brand").is_some(), "the field edits the draft only");
        assert_eq!(w.undo_steps(), steps);
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none());
        assert!(doc(&w).swatch("Signal Orange").is_some() && doc(&w).swatch("Brand").is_none());
        assert_eq!(doc(&w).item(designcraft_doc::ItemId(id)).unwrap().fill.swatch, "Signal Orange");
        assert_eq!(w.undo_steps(), steps + 1, "one undo step");
        w.app.run("edit.undo", json!({})).unwrap();
        assert!(doc(&w).swatch("Brand").is_some());
    }

    /// The command refuses Overprint for a swatch that isn't a spot colour, so the dialog neither offers nor sends it
    /// for one: OK after a change to Process goes through.
    #[test]
    fn swatch_options_offers_and_sends_overprint_for_a_spot_colour_only() {
        let mut app = app();
        app.run("swatch.create", json!({"name": "Gloss", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        crate::dialogs::open_swatch_options(&mut app, "Gloss").unwrap();
        let mut w = Window::new(app);
        let (steps, calls) = (w.undo_steps(), w.app.session.journal.len());
        w.click(Role::CheckBox, "Overprint");
        assert!(!doc(&w).swatch("Gloss").unwrap().overprint, "the box edits the draft only");
        w.click(Role::Button, "OK");
        let sent = &w.app.session.journal[calls..];
        assert_eq!(sent.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["swatch.options"]);
        assert_eq!(sent[0].1["overprint"], true);
        assert!(doc(&w).swatch("Gloss").unwrap().overprint);
        assert_eq!(w.undo_steps(), steps + 1);

        crate::dialogs::open_swatch_options(&mut w.app, "Gloss").unwrap();
        assert!(w.draft().b("overprint"));
        w.app.ui.dialog.as_mut().unwrap().fields.insert("colorType".into(), json!("process"));
        w.idle();
        let offered = w.ax.as_ref().unwrap().nodes.iter().any(|(_, n)| n.role() == Role::CheckBox && n.label() == Some("Overprint"));
        assert!(!offered);
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none(), "OK is not refused");
        assert!(w.app.session.journal.last().unwrap().1.get("overprint").is_none());
        let gloss = doc(&w).swatch("Gloss").unwrap();
        assert!(!gloss.is_spot() && !gloss.overprint);
    }

    #[test]
    fn a_system_swatchs_name_cant_be_edited_and_cancel_changes_nothing() {
        let mut app = app();
        crate::dialogs::open_swatch_options(&mut app, "[Black]").unwrap();
        let mut w = Window::new(app);
        let before = doc(&w).clone();
        let (disabled, _) = w.node(Role::TextInput, "[Black]", |n| n.value() == Some("[Black]"));
        assert!(disabled, "the name field is disabled");
        w.click(Role::Button, "Cancel");
        assert!(w.app.ui.dialog.is_none());
        assert_eq!(doc(&w), &before);
    }

    #[test]
    fn color_group_options_rename_the_group() {
        let mut app = app();
        app.run("swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": 80, "y": 100, "k": 0}})).unwrap();
        app.run("swatch.newColorGroup", json!({"name": "Brand Colors", "swatches": ["Brand"]})).unwrap();
        crate::dialogs::open_color_group_options(&mut app, "Brand Colors").unwrap();
        let mut w = Window::new(app);
        let steps = w.undo_steps();
        w.retype("Brand Colors", "Identity");
        assert!(doc(&w).color_groups.iter().any(|g| g.name == "Brand Colors"), "the field edits the draft only");
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none());
        let names: Vec<&str> = doc(&w).color_groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Identity"]);
        assert_eq!(w.undo_steps(), steps + 1);
    }

    #[test]
    fn layer_options_rename_the_layer_and_set_its_flags() {
        let mut app = app();
        app.run("layer.new", json!({"name": "Art"})).unwrap();
        let id = app.session.active().unwrap().doc.layers.iter().find(|l| l.name == "Art").unwrap().id.0;
        crate::dialogs::open_layer_options(&mut app, Some(id)).unwrap();
        let mut w = Window::new(app);
        let steps = w.undo_steps();
        let (lock, guides) = (w.named(Role::CheckBox, "Lock Layer").1, w.named(Role::CheckBox, "Lock Guides").1);
        assert!(guides.left() > lock.right() && (lock.center().y - guides.center().y).abs() < 2.0, "Lock Guides is beside Lock Layer");
        w.retype("Art", "Artwork");
        w.click(Role::CheckBox, "Print Layer");
        w.click(Role::CheckBox, "Lock Guides");
        assert!(!w.draft().b("printable") && w.draft().b("lockGuides"));
        assert!(doc(&w).layers.iter().any(|l| l.name == "Art" && l.printable), "the controls edit the draft only");
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none());
        let layer = doc(&w).layers.iter().find(|l| l.name == "Artwork").expect("renamed");
        assert!(!layer.printable && layer.lock_guides && !layer.locked);
        assert_eq!(w.undo_steps(), steps + 1);
    }

    #[test]
    fn color_theme_adds_its_colours_under_the_name_given() {
        let mut app = app();
        app.ui.dialog = Some(Dialog::new("colorTheme", json!({"name": "Color Theme", "colors": ["#102030", "#a0b0c0"]})));
        let mut w = Window::new(app);
        w.retype("Color Theme", "Sunset");
        assert!(doc(&w).color_groups.iter().all(|g| g.name != "Sunset"), "the field edits the draft only");
        w.click(Role::Button, "Add to Swatches");
        assert!(w.app.ui.dialog.is_none());
        let group = doc(&w).color_groups.iter().find(|g| g.name == "Sunset").expect("the theme's group");
        assert_eq!(group.swatches.len(), 2);
    }

    /// The fill's colour as the page shows it, in 8-bit RGB.
    fn fill_rgb(w: &Window, id: u64) -> [u8; 3] {
        let item = doc(w).item(designcraft_doc::ItemId(id)).unwrap().clone();
        let [r, g, b, _] = doc(w).resolve_color(&item.fill.swatch, item.fill.tint).unwrap().to_rgba8(1.0);
        [r, g, b]
    }

    #[test]
    fn the_color_picker_edits_the_draft_applies_once_and_adds_a_cmyk_swatch() {
        // Harness setup: the Cyan field shows inks converted through the process-wide colour settings, which Color
        // Settings' test changes from another thread; a change between the typed "50" and the Tab moves the value the
        // field shows, the framework ends the typing run uncommitted, and the draft keeps its old inks. Hold them still.
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = app();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "shape": "rectangle"})).unwrap()["id"].as_u64().unwrap();
        app.run("object.color", json!({"color": Color::from_hex("#7c1315").unwrap(), "target": "fill"})).unwrap();
        app.ui.dialog = Some(Dialog::new("colorPicker", json!({"target": "fill", "hex": "#7c1315", "text": false})));
        let mut w = Window::new(app);
        let before = fill_rgb(&w, id);
        for name in ["Hue", "Saturation", "Brightness", "Red", "Green", "Blue", "Lightness", "Cyan", "Magenta", "Yellow", "Black"] {
            w.named(Role::SpinButton, name);
        }
        // Add CMYK Swatch makes a swatch of the inks shown and keeps the picker open.
        let swatches = doc(&w).swatches.len();
        w.click(Role::Button, "Add CMYK Swatch");
        assert!(w.app.ui.dialog.is_some());
        assert_eq!(doc(&w).swatches.len(), swatches + 1);
        let steps = w.undo_steps();
        // Red typed: the colour becomes RGB, in the draft alone.
        let red = w.named(Role::SpinButton, "Red").1.center();
        w.retype_at(red, "0");
        let d = w.draft();
        assert!(d.b("edited"));
        assert_eq!(d.s("model"), "rgb");
        assert_eq!(d.s("hex"), "#001315");
        assert_eq!(fill_rgb(&w, id), before, "the picker edits the draft only");
        assert_eq!(w.undo_steps(), steps);
        // OK: the fill takes the colour, as one undo step.
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none());
        let [r, g, b] = fill_rgb(&w, id);
        assert!(r <= 1 && g.abs_diff(0x13) <= 1 && b.abs_diff(0x15) <= 1, "{:?}", [r, g, b]);
        assert_eq!(w.undo_steps(), steps + 1);
        // Typed inks stay as typed, and Cancel applies nothing.
        w.app.ui.dialog = Some(Dialog::new("colorPicker", json!({"target": "fill", "hex": "#001315", "text": false})));
        w.idle();
        let cyan = w.named(Role::SpinButton, "Cyan").1.center();
        w.retype_at(cyan, "50");
        let d = w.draft();
        assert_eq!((d.s("model"), d.fields["cmyk"][0].as_f64()), ("cmyk".to_owned(), Some(50.0)));
        let applied = fill_rgb(&w, id);
        w.click(Role::Button, "Cancel");
        assert!(w.app.ui.dialog.is_none());
        assert_eq!(fill_rgb(&w, id), applied);
        assert_eq!(w.undo_steps(), steps + 1);
    }

    /// A Lab colour opens in Lab with its own values, which Add Lab Swatch keeps; the warning that it can't be printed
    /// sets the closest inks exactly, and OK applies them.
    #[test]
    fn the_color_picker_keeps_lab_values_and_offers_the_closest_printable_inks() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = app();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "shape": "rectangle"})).unwrap()["id"].as_u64().unwrap();
        let vivid = Color::lab(70.0, 80.0, 60.0);
        app.run("object.color", json!({"color": vivid, "target": "fill"})).unwrap();
        let nearest = app.run("color.gamut", json!({"color": vivid})).unwrap()["nearest"].clone();
        app.ui.dialog = Some(Dialog::new("colorPicker", crate::panels::swatches::picker_fields(Some(vivid), false)));
        let mut w = Window::new(app);
        w.click(Role::Button, "Add Lab Swatch");
        let added = doc(&w).swatch("L=70 a=80 b=60 2").or_else(|| doc(&w).swatches.iter().rfind(|s| !s.hidden)).unwrap();
        assert!(!added.hidden && matches!(added.value, designcraft_color::SwatchValue::Color { color, .. } if color == vivid), "{added:?}");
        // The warning beside the colours: an icon and the closest colour, whose swatch is the innermost node.
        let bounds =
            |n: &Node| n.bounds().map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
        let warning = |w: &Window| {
            let nodes = &w.ax.as_ref().unwrap().nodes;
            let named = nodes.iter().filter(|(_, n)| n.label() == Some("Out of gamut for printing"));
            named.filter_map(|(_, n)| bounds(n)).min_by(|a, b| a.area().total_cmp(&b.area()))
        };
        let at = warning(&w).expect("the colour can't be printed").center();
        w.click_at(at);
        assert_eq!(w.draft().s("model"), "cmyk");
        assert!(warning(&w).is_none(), "the closest inks print");
        w.click(Role::Button, "OK");
        let item = doc(&w).item(designcraft_doc::ItemId(id)).unwrap();
        let applied = json!(doc(&w).resolve_color(&item.fill.swatch, 1.0));
        for ink in ["c", "m", "y", "k"] {
            assert!((applied[ink].as_f64().unwrap() - nearest[ink].as_f64().unwrap()).abs() < 1e-4, "{ink}: {applied} for {nearest}");
        }
    }

    /// In a document whose RGB isn't sRGB the fields hold the document's own numbers: a value typed is stored as typed and
    /// the others stay. A colour picked on the area, sampled or given as hex digits is a colour of the screen, and what is
    /// stored shows as that colour. Add RGB Swatch keeps the same numbers.
    #[test]
    fn the_color_picker_keeps_the_documents_rgb_numbers_in_a_wide_gamut_document() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = app();
        app.run("color.assignProfiles", json!({"rgb": designcraft_color::cms::ADOBE_RGB})).unwrap();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "shape": "rectangle"})).unwrap()["id"].as_u64().unwrap();
        let before = Color::rgb(0.8, 0.4, 0.2);
        app.run("object.color", json!({"color": before, "target": "fill"})).unwrap();
        let open = |color: Color| Dialog::new("colorPicker", crate::panels::swatches::picker_fields(Some(color), false));
        app.ui.dialog = Some(open(before));
        let mut w = Window::new(app);
        let red = w.named(Role::SpinButton, "Red").1.center();
        w.retype_at(red, "58");
        let near = |c: Color, want: [f32; 3]| matches!(c, Color::Rgb { r, g, b } if [r, g, b].iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-3));
        let typed = [58.0 / 255.0, 0.4, 0.2];
        w.click(Role::Button, "Add RGB Swatch");
        let added = match &doc(&w).swatches.iter().rfind(|s| !s.hidden).unwrap().value {
            designcraft_color::SwatchValue::Color { color, .. } => *color,
            other => panic!("{other:?}"),
        };
        assert!(near(added, typed), "the swatch: {added:?}");
        w.click(Role::Button, "OK");
        let item = doc(&w).item(designcraft_doc::ItemId(id)).unwrap();
        let applied = doc(&w).resolve_color(&item.fill.swatch, 1.0).unwrap();
        assert!(near(applied, typed), "the fill: {applied:?}");

        // The area under Red: green up and blue across, at its top left corner full green and no blue.
        w.app.ui.dialog = Some(open(applied));
        w.idle();
        let [r, ..] = applied.to_rgb();
        let area = {
            let nodes = &w.ax.as_ref().unwrap().nodes;
            let named = nodes.iter().filter(|(_, n)| n.label() == Some("Blue and green")).filter_map(|(_, n)| n.bounds());
            named.max_by(|a, b| a.area().total_cmp(&b.area())).expect("the colour area")
        };
        w.click_at(egui::pos2(area.x0 as f32 + 1.0, area.y0 as f32 + 1.0));
        let [r2, g2, b2] = draft_color(w.draft()).unwrap().to_rgb();
        assert!((r2 - r).abs() < 0.02 && g2 > 0.97 && b2 < 0.03, "picked at {:?}, stored as {:?}", [r, 1.0, 0.0], [r2, g2, b2]);

        let sample = Srgba::rgb(0.2, 0.4, 0.8);
        let mut d = open(before);
        take(&mut d, PickedColor::rgb(sample));
        let stored = draft_color(&d).unwrap();
        assert!(super::near(srgba(&stored), sample), "sampled {sample:?}, stored {stored:?}");
        assert!(!near(stored, [0.2, 0.4, 0.8]), "the document's numbers for it are others");
    }

    #[test]
    fn the_color_picker_opens_on_its_hex_field_so_a_pasted_code_sets_the_colour() {
        let mut app = app();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "shape": "rectangle"})).unwrap()["id"].as_u64().unwrap();
        app.run("object.color", json!({"color": Color::from_hex("#7c1315").unwrap(), "target": "fill"})).unwrap();
        app.ui.dialog = Some(Dialog::new("colorPicker", json!({"target": "fill", "hex": "#7c1315", "text": false})));
        let mut w = Window::new(app);
        let before = fill_rgb(&w, id);
        // Opened, the picker's hex digits hold the focus, selected: a paste replaces them with no click first.
        w.frame(vec![Event::Paste("#3366cc".into())]);
        w.idle();
        assert_eq!(w.draft().s("hex").to_lowercase(), "#3366cc");
        // Enter takes the pasted colour.
        w.key_with(Key::Enter, Modifiers::NONE);
        w.idle();
        assert!(w.app.ui.dialog.is_none());
        let after = fill_rgb(&w, id);
        assert_ne!(after, before);
        let [r, g, b] = after;
        assert!(r.abs_diff(0x33) <= 1 && g.abs_diff(0x66) <= 1 && b.abs_diff(0xcc) <= 1, "{after:?}");
    }
}
