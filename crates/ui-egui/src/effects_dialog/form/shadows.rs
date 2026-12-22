//! The Drop Shadow, Inner Shadow, Outer Glow and Inner Glow pages.

use craft_ui_widgets::contract::ShowContainer as _;
use craft_ui_widgets::layout_components::Row;
use egui::Ui;
use serde_json::json;

use super::{PageCx, angle, distance, field, flag, fx, mode, offset, option, percent, percent_of_one, section, swatch};
use crate::dialogs::Dialog;

/// Drop Shadow and Inner Shadow (`page` is the effect's key).
pub(super) fn shadow(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str) {
    let PageCx { app, unit, global } = *cx;
    let tr = |s: &str| cx.tr(s);
    let key = page;
    section(ui, tr("Blending"), |ui| {
        field(ui, &tr("Mode:"), |ui| mode(ui, d, key, &tr("Mode:"), &tr));
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Color:"), |ui| swatch(app, ui, d, &[key, "color"], &tr("Color:")));
            field(ui, &tr("Opacity:"), |ui| percent_of_one(ui, d, &[key, "opacity"], &tr("Opacity:")));
        });
    });
    section(ui, tr("Position"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Distance:"), |ui| distance(ui, d, &[key, "distance"], &tr("Distance:"), unit));
            field(ui, &tr("X Offset:"), |ui| offset(ui, d, key, &tr("X Offset:"), unit, global, false));
        });
        Row::new().show(ui, |ui, _| {
            let gl = fx(d, &[key, "globalLight"]).as_bool().unwrap_or(false);
            field(ui, &tr("Angle:"), |ui| angle(ui, d, &[key, "angle"], &tr("Angle:"), !gl, global));
            field(ui, &tr("Y Offset:"), |ui| offset(ui, d, key, &tr("Y Offset:"), unit, global, true));
        });
        flag(ui, d, &[key, "globalLight"], &tr("Use Global Light"));
    });
    section(ui, tr("Options"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Size:"), |ui| distance(ui, d, &[key, "size"], &tr("Size:"), unit));
            if key == "dropShadow" {
                field(ui, &tr("Spread:"), |ui| percent(ui, d, &[key, "spread"], &tr("Spread:"), 0.0..=100.0));
            } else {
                field(ui, &tr("Choke:"), |ui| percent(ui, d, &[key, "choke"], &tr("Choke:"), 0.0..=100.0));
            }
        });
    });
}

/// Outer Glow and Inner Glow (`page` is the effect's key).
pub(super) fn glow(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, page: &str) {
    let PageCx { app, unit, .. } = *cx;
    let tr = |s: &str| cx.tr(s);
    let key = page;
    section(ui, tr("Blending"), |ui| {
        field(ui, &tr("Mode:"), |ui| mode(ui, d, key, &tr("Mode:"), &tr));
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Color:"), |ui| swatch(app, ui, d, &[key, "color"], &tr("Color:")));
            field(ui, &tr("Opacity:"), |ui| percent_of_one(ui, d, &[key, "opacity"], &tr("Opacity:")));
        });
    });
    section(ui, tr("Options"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Size:"), |ui| distance(ui, d, &[key, "size"], &tr("Size:"), unit));
            if key == "outerGlow" {
                field(ui, &tr("Spread:"), |ui| percent(ui, d, &[key, "spread"], &tr("Spread:"), 0.0..=100.0));
            } else {
                field(ui, &tr("Choke:"), |ui| percent(ui, d, &[key, "choke"], &tr("Choke:"), 0.0..=100.0));
            }
        });
        if key == "innerGlow" {
            Row::new().show(ui, |ui, _| {
                field(ui, &tr("Technique:"), |ui| {
                    let options = [(json!("softer"), "Softer"), (json!("precise"), "Precise")];
                    option(ui, d, &["innerGlow", "technique"], &tr("Technique:"), &options, json!("softer"), &tr);
                });
                field(ui, &tr("Source:"), |ui| {
                    let options = [(json!(false), "Edge"), (json!(true), "Center")];
                    option(ui, d, &["innerGlow", "center"], &tr("Source:"), &options, json!(false), &tr);
                });
            });
        }
    });
}
