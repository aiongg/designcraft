//! The Transparency page: the level's own blend mode and opacity.

use craft_ui_widgets::contract::{Entry, ShowContainer as _};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::runtime::env::UnitKind;
use egui::Ui;
use serde_json::{Value, json};

use super::super::mark_edited;
use super::{PageCx, choose, field, number, section};
use crate::dialogs::Dialog;

/// Basic Blending.
pub(super) fn page(cx: &PageCx, ui: &mut Ui, d: &mut Dialog) {
    let tr = |s: &str| cx.tr(s);
    section(ui, tr("Basic Blending"), |ui| {
        Row::new().show(ui, |ui, _| {
            field(ui, &tr("Mode:"), |ui| {
                let cur = d.fields.get("blend").and_then(Value::as_str).unwrap_or("Normal").to_owned();
                let entries: Vec<Entry<String>> =
                    designcraft_color::BlendMode::ALL.iter().map(|m| Entry::new(m.label().to_owned(), tr(m.label()))).collect();
                if let Some(m) = choose(ui, "fx_blend", &tr("Mode:"), cur, &entries) {
                    d.fields.insert("blend".into(), json!(m));
                    mark_edited(d, &["blend"]);
                }
            });
            field(ui, &tr("Opacity:"), |ui| {
                let o = d.fields.get("opacity").and_then(Value::as_f64).unwrap_or(1.0);
                if let Some(v) = number(ui, "fx_opacity", &tr("Opacity:"), (o * 100.0).round(), UnitKind::Percent, 0.0..=100.0, 0) {
                    d.fields.insert("opacity".into(), json!(v / 100.0));
                    mark_edited(d, &["opacity"]);
                }
            });
        });
    });
}
