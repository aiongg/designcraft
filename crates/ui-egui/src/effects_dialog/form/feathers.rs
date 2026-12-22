//! The Basic, Directional and Gradient Feather pages.

use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Row;
use egui::Ui;
use serde_json::json;

use super::super::set;
use super::{PageCx, angle, distance, field, fx, measure, option, percent, percent_of_one, section};
use crate::dialogs::Dialog;

/// Basic Feather.
pub(super) fn basic(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let PageCx { unit, .. } = *cx;
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Options"), |ui| {
        field(ui, &tr("Feather Width:"), |ui| distance(ui, d, &["feather"], &tr("Feather Width:"), unit));
        field(ui, &tr("Choke:"), |ui| percent(ui, d, &["featherOptions", "choke"], &tr("Choke:"), 0.0..=100.0));
        field(ui, &tr("Corners:"), |ui| {
            let options = [(json!("sharp"), "Sharp"), (json!("rounded"), "Rounded"), (json!("diffused"), "Diffused")];
            option(ui, d, &["featherOptions", "corners"], &tr("Corners:"), &options, json!("diffused"), &tr);
        });
    });
}

/// Directional Feather.
pub(super) fn directional(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let PageCx { unit, .. } = *cx;
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Feather Widths"), |ui| {
        for (row, sides) in [[(0, "Top:"), (1, "Left:")], [(2, "Bottom:"), (3, "Right:")]].into_iter().enumerate() {
            Row::new().id_salt(("fx_widths", row)).show(ui, |ui, _| {
                for (i, l) in sides {
                    field(ui, &tr(l), |ui| {
                        let mut widths: Vec<f64> = (0..4).map(|k| fx(d, &["directionalFeather", "widths"])[k].as_f64().unwrap_or(0.0)).collect();
                        if let Some(v) = measure(ui, ("fx_width", i), &tr(l), widths[i], unit, Some((0.0, 10_000.0))) {
                            widths[i] = v;
                            set(d, &["directionalFeather", "widths"], json!(widths));
                        }
                    });
                }
            });
        }
    });
}

/// Gradient Feather.
pub(super) fn gradient(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let PageCx { global, .. } = *cx;
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Gradient Stops"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Start Opacity:"), |ui| percent_of_one(ui, d, &["gradientFeather", "start"], &tr("Start Opacity:")));
            field(ui, &tr("End Opacity:"), |ui| percent_of_one(ui, d, &["gradientFeather", "end"], &tr("End Opacity:")));
        });
    });
    section(ui, tr("Options"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Type:"), |ui| {
                let options = [(json!(false), "Linear"), (json!(true), "Radial")];
                option(ui, d, &["gradientFeather", "radial"], &tr("Type:"), &options, json!(false), &tr);
            });
            field(ui, &tr("Angle:"), |ui| angle(ui, d, &["gradientFeather", "angle"], &tr("Angle:"), true, global));
        });
    });
}
