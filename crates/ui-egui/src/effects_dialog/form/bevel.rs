//! The Bevel and Emboss page and the Satin page.

use craft_ui_widgets::contract::ShowContainer as _;
use craft_ui_widgets::layout_components::Row;
use egui::Ui;

use super::{PageCx, angle, distance, field, flag, fx, percent, percent_of_one, section, swatch};
use crate::dialogs::Dialog;

/// Bevel and Emboss.
pub(super) fn bevel(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let PageCx { app, unit, global } = *cx;
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Structure"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Size:"), |ui| distance(ui, d, &["bevel", "size"], &tr("Size:"), unit));
            field(ui, &tr("Depth:"), |ui| percent(ui, d, &["bevel", "depth"], &tr("Depth:"), 1.0..=1000.0));
        });
    });
    section(ui, tr("Shading"), |ui| {
        Row::new().show(ui, |ui, _| {
            let gl = fx(d, &["bevel", "globalLight"]).as_bool().unwrap_or(false);
            field(ui, &tr("Angle:"), |ui| angle(ui, d, &["bevel", "angle"], &tr("Angle:"), !gl, global));
            flag(ui, d, &["bevel", "globalLight"], &tr("Use Global Light"));
        });
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Highlight:"), |ui| swatch(app, ui, d, &["bevel", "highlight"], &tr("Highlight:")));
            field(ui, &tr("Opacity:"), |ui| percent_of_one(ui, d, &["bevel", "highlightOpacity"], &tr("Opacity:")));
        });
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Shadow:"), |ui| swatch(app, ui, d, &["bevel", "shadow"], &tr("Shadow:")));
            field(ui, &tr("Opacity:"), |ui| percent_of_one(ui, d, &["bevel", "shadowOpacity"], &tr("Opacity:")));
        });
    });
}

/// Satin.
pub(super) fn satin(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let PageCx { app, unit, global } = *cx;
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Blending"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Color:"), |ui| swatch(app, ui, d, &["satin", "color"], &tr("Color:")));
            field(ui, &tr("Opacity:"), |ui| percent_of_one(ui, d, &["satin", "opacity"], &tr("Opacity:")));
        });
    });
    section(ui, tr("Options"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Angle:"), |ui| angle(ui, d, &["satin", "angle"], &tr("Angle:"), true, global));
            field(ui, &tr("Distance:"), |ui| distance(ui, d, &["satin", "distance"], &tr("Distance:"), unit));
        });
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Size:"), |ui| distance(ui, d, &["satin", "size"], &tr("Size:"), unit));
            flag(ui, d, &["satin", "invert"], &tr("Invert"));
        });
    });
}
