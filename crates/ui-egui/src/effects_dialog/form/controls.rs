//! What a page of the dialog is made of. A page is a list of sections, a section a titled list of rows, and a row one
//! or two controls: adding a setting is adding its control to the page's list. A setting an effect does not have is
//! not in its list, so it is not shown at all. The settings several effects share (Noise, Altitude, Angle, Use Global
//! Light) are drawn here only.

use craft_ui_widgets::contract::{Entry, Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::runtime::env::UnitKind;
use designcraft_doc::{EFFECT_DISTANCES, EFFECT_SIZES, FEATHER_WIDTHS};
use egui::Ui;
use serde_json::{Value, json};

use super::super::{lock_widths, mark_edited, num, set, takes_group_options, widths_locked};
use super::{
    PageCx, altitude_field, angle, check, check_if, choose, color_button, field, flag, fx, length, light_field, measure, mode, noise_field, number,
    offset, option, percent, percent_of_one, section, slid, stops,
};
use crate::dialogs::Dialog;

/// A titled group of settings.
pub(super) struct Section {
    pub(super) title: &'static str,
    /// The rows, top to bottom, each with its controls from the start.
    pub(super) rows: &'static [&'static [Control]],
}

/// One setting of the page shown. The first name is its label; the second, where there is one, its key in the effect.
#[derive(Clone, Copy)]
pub(in crate::effects_dialog) enum Control {
    /// The shown level's own blend mode (Transparency).
    LevelMode,
    /// The shown level's own opacity (Transparency).
    LevelOpacity,
    /// A check box of a group's own options (Transparency), greyed for an object that is no group: its label and its key
    /// in the draft.
    GroupOption(&'static str, &'static str),
    /// A blend mode.
    Mode(&'static str, &'static str),
    /// A swatch of the document, chosen with a color button. It stands beside the mode its color blends with, and its
    /// name says what it colors.
    Color(&'static str, &'static str),
    /// An opacity, kept as 0–1 and shown as a percentage.
    Opacity(&'static str, &'static str),
    /// A percentage between the two limits.
    Percent(&'static str, &'static str, f64, f64),
    /// The size of a shadow, glow, bevel or satin.
    Size,
    /// The distance of a shadow or satin.
    Distance,
    /// A check box.
    Flag(&'static str, &'static str),
    /// One of some choices, each a value and its name; the last value is the one an effect without the key has.
    Choice(&'static str, &'static str, &'static [(Pick, &'static str)], Pick),
    /// The shadow's offset to the side, and down: Distance and Angle in another form.
    XOffset,
    YOffset,
    /// The effect's angle; for an effect on Use Global Light the document's, which every such effect follows.
    Angle,
    /// [`Control::Angle`] for an effect with an [`Control::Altitude`], which the dial's radius sets.
    Light,
    /// The height of the light, as [`Control::Angle`] is its direction.
    Altitude,
    GlobalLight,
    Noise,
    /// A glow's technique. Its Precise choice says that it is an approximation.
    GlowTechnique,
    /// How much a bevel is blurred beyond its technique, in points.
    Soften,
    /// Basic Feather's width, which is also whether that effect is on.
    FeatherWidth,
    /// The directional feather's width at one side: the side's place in `widths` and its label.
    SideWidth(usize, &'static str),
    /// The directional feather's Lock: its four widths change together. The effect does not store it.
    LockWidths,
    /// The gradient feather's stops, in their editor.
    OpacityStops,
    /// The button that mirrors those stops.
    ReverseGradient,
}

/// A value a [`Control::Choice`] sets.
#[derive(Clone, Copy)]
pub(in crate::effects_dialog) enum Pick {
    Flag(bool),
    Name(&'static str),
}

impl From<Pick> for Value {
    fn from(pick: Pick) -> Value {
        match pick {
            Pick::Flag(on) => json!(on),
            Pick::Name(name) => json!(name),
        }
    }
}

/// The description of the Precise choice of a glow's technique.
const PRECISE: &str = "Precise keeps the glow close to the shape's edge. It is an approximation.";

/// Where the effect of `page` keeps its `key`: Basic Feather keeps all but its width in `featherOptions`.
fn path<'a>(page: &'a str, key: &'a str) -> [&'a str; 2] {
    [if page == "feather" { "featherOptions" } else { page }, key]
}

/// The sections of `page`.
pub(super) fn show(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str, sections: &[Section]) {
    for s in sections {
        section(ui, cx.tr(s.title), |ui| {
            for (at, row) in s.rows.iter().enumerate() {
                match row {
                    [only] => only.show(cx, ui, d, page),
                    row => {
                        Row::new().id_salt(("fx_row", s.title, at)).show(ui, |ui, _| row.iter().for_each(|c| c.show(cx, ui, d, page)));
                    }
                }
            }
        });
    }
}

impl Control {
    /// The label shown beside the control, which is also its name for assistive technology.
    pub(super) fn label(self) -> &'static str {
        match self {
            Control::LevelMode => "Mode:",
            Control::LevelOpacity => "Opacity:",
            Control::GroupOption(label, _)
            | Control::Mode(label, _)
            | Control::Color(label, _)
            | Control::Opacity(label, _)
            | Control::Percent(label, ..)
            | Control::Flag(label, _)
            | Control::Choice(label, ..)
            | Control::SideWidth(_, label) => label,
            Control::Size => "Size:",
            Control::Distance => "Distance:",
            Control::XOffset => "X Offset:",
            Control::YOffset => "Y Offset:",
            Control::Angle | Control::Light => "Angle:",
            Control::Altitude => "Altitude:",
            Control::GlobalLight => "Use Global Light",
            Control::Noise => "Noise:",
            Control::GlowTechnique => "Technique:",
            Control::Soften => "Soften:",
            Control::LockWidths => "Lock",
            Control::FeatherWidth => "Feather Width:",
            Control::OpacityStops => "Gradient Stops",
            Control::ReverseGradient => "Reverse Gradient",
        }
    }

    /// Where the control writes in the draft's effects. None for one that writes elsewhere (the level's own settings) or
    /// under another's key (the offsets).
    #[cfg(test)]
    pub(in crate::effects_dialog) fn writes(self, page: &'static str) -> Option<Vec<&'static str>> {
        let key = match self {
            Control::LevelMode | Control::LevelOpacity | Control::GroupOption(..) | Control::LockWidths | Control::XOffset | Control::YOffset => {
                return None;
            }
            Control::FeatherWidth => return Some(vec!["feather"]),
            Control::Mode(_, key)
            | Control::Color(_, key)
            | Control::Opacity(_, key)
            | Control::Percent(_, key, ..)
            | Control::Flag(_, key)
            | Control::Choice(_, key, ..) => key,
            Control::Size => "size",
            Control::Distance => "distance",
            Control::Angle | Control::Light => "angle",
            Control::Altitude => "altitude",
            Control::GlobalLight => "globalLight",
            Control::Noise => "noise",
            Control::GlowTechnique => "technique",
            Control::Soften => "soften",
            Control::SideWidth(..) => "widths",
            Control::OpacityStops | Control::ReverseGradient => "stops",
        };
        Some(path(page, key).to_vec())
    }

    /// The control, labelled, for the effect of `page`.
    fn show(self, cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str) {
        let label = cx.tr(self.label());
        // A check box and a button carry their own name, and the stop editor stands under its section's title.
        match self {
            Control::Flag(_, key) => flag(ui, d, &path(page, key), &label),
            Control::GlobalLight => flag(ui, d, &path(page, "globalLight"), &label),
            Control::Color(_, key) => color_button(cx.app, ui, d, &path(page, key), &label),
            Control::LockWidths => {
                let locked = widths_locked(d);
                if let Some(on) = check(ui, "fx_lock_widths", &label, locked) {
                    lock_widths(d, on);
                }
            }
            Control::GroupOption(_, key) => {
                let on = d.fields.get(key).and_then(Value::as_bool).unwrap_or(false);
                if let Some(on) = check_if(ui, ("fx_group", key), &label, on, takes_group_options(d)) {
                    d.fields.insert(key.into(), json!(on));
                    mark_edited(d, &[key]);
                }
            }
            Control::OpacityStops => stops::editor(cx, ui, d, &label),
            Control::ReverseGradient => stops::reverse(ui, d, &label),
            _ => field(ui, &label, |ui| self.edit(cx, ui, d, page, &label)),
        }
    }

    /// The control inside its field.
    fn edit(self, cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str, label: &str) {
        let tr = |s: &str| cx.tr(s);
        match self {
            Control::LevelMode => {
                let cur = d.fields.get("blend").and_then(Value::as_str).unwrap_or("Normal").to_owned();
                let entries: Vec<Entry<String>> =
                    designcraft_color::BlendMode::ALL.iter().map(|m| Entry::new(m.label().to_owned(), tr(m.label()))).collect();
                if let Some(m) = choose(ui, "fx_blend", label, cur, &entries) {
                    d.fields.insert("blend".into(), json!(m));
                    mark_edited(d, &["blend"]);
                }
            }
            Control::LevelOpacity => {
                let o = d.fields.get("opacity").and_then(Value::as_f64).unwrap_or(1.0);
                if let Some(v) = number(ui, "fx_opacity", label, (o * 100.0).round(), UnitKind::Percent, 0.0..=100.0, 0) {
                    d.fields.insert("opacity".into(), json!(v / 100.0));
                    mark_edited(d, &["opacity"]);
                }
            }
            Control::Mode(_, key) => mode(ui, d, &path(page, key), label, &tr),
            Control::Opacity(_, key) => percent_of_one(ui, d, &path(page, key), label),
            Control::Percent(_, key, min, max) => percent(ui, d, &path(page, key), label, min..=max),
            Control::Size => length(ui, d, &path(page, "size"), label, cx.unit, &EFFECT_SIZES),
            Control::Distance => length(ui, d, &path(page, "distance"), label, cx.unit, &EFFECT_DISTANCES),
            Control::Choice(_, key, options, default) => {
                let options: Vec<(Value, &str)> = options.iter().map(|(pick, name)| ((*pick).into(), *name)).collect();
                option(ui, d, &path(page, key), label, &options, default.into(), &tr);
            }
            Control::XOffset => offset(ui, d, page, label, cx.unit, cx.light.0, false),
            Control::YOffset => offset(ui, d, page, label, cx.unit, cx.light.0, true),
            Control::Angle => angle(cx, ui, d, &path(page, "angle"), label, own_light(d, page)),
            Control::Light => light_field(cx, ui, d, page, label, own_light(d, page)),
            Control::Altitude => altitude_field(cx, ui, d, &path(page, "altitude"), label, own_light(d, page)),
            Control::Noise => noise_field(ui, d, &path(page, "noise"), label),
            Control::GlowTechnique => {
                let at = path(page, "technique");
                let cur = fx(d, &at).as_str().unwrap_or("softer").to_owned();
                let entries =
                    [Entry::new("softer".to_owned(), tr("Softer")), Entry::new("precise".to_owned(), tr("Precise")).description(tr(PRECISE))];
                if let Some(technique) = choose(ui, ("fx", at.join(".")), label, cur, &entries) {
                    set(d, &at, json!(technique));
                }
            }
            Control::Soften => {
                let at = path(page, "soften");
                if let Some(v) = slid(ui, ("fx", at.join(".")), label, num(d, &at), UnitKind::Points, EFFECT_SIZES) {
                    set(d, &at, json!(v));
                }
            }
            Control::FeatherWidth => length(ui, d, &["feather"], label, cx.unit, &FEATHER_WIDTHS),
            Control::SideWidth(side, _) => {
                let widths = [page, "widths"];
                let mut all: Vec<f64> = (0..4).map(|k| fx(d, &widths)[k].as_f64().unwrap_or(0.0)).collect();
                if let Some(v) = measure(ui, ("fx_width", side), label, all[side], cx.unit, &FEATHER_WIDTHS) {
                    if widths_locked(d) {
                        all.fill(v);
                    } else {
                        all[side] = v;
                    }
                    set(d, &widths, json!(all));
                }
            }
            // Drawn with their own names.
            Control::Flag(..)
            | Control::Color(..)
            | Control::GlobalLight
            | Control::GroupOption(..)
            | Control::LockWidths
            | Control::OpacityStops
            | Control::ReverseGradient => {}
        }
    }
}

/// Whether the effect of `page` has a light of its own: it has no Use Global Light, or that is off.
fn own_light(d: &Dialog, page: &str) -> bool {
    !fx(d, &[page, "globalLight"]).as_bool().unwrap_or(false)
}
