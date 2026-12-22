//! The Print form.

use super::super::export_forms::marks_and_bleeds_group;
#[cfg(target_arch = "wasm32")]
use super::super::find_forms::picker;
use super::super::frame_forms::{captioned, check, field, select, text_chars};
use super::super::framework::{Form, body_room};
use super::super::{Dialog, print_controls};
use crate::DesignApp;
use craft_theme::variant::Tone;
use craft_ui_panels::sections::{GroupBox, HeaderStrength, Section};
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Scroll, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::{Value, json};

/// Print.
pub(crate) const PRINT: Form = Form::new(print);

fn print(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let sequences = captioned(&lang, &[("all", "All"), ("odd", "Odd Pages"), ("even", "Even Pages")]);
    let scalings = captioned(&lang, &[("shrinkToFit", "Shrink to Fit"), ("exact", "Actual Size")]);
    // The shared print panel's words (craft-print `PrintWords`), so moving onto it changes no caption.
    #[cfg(target_arch = "wasm32")]
    let sides = captioned(&lang, &[("default", "Printer default"), ("off", "One-sided"), ("longEdge", "Long edge"), ("shortEdge", "Short edge")]);
    let standards = captioned(&lang, &[("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4")]);
    let flatteners = captioned(&lang, &[("", "None"), ("high", "High Resolution"), ("medium", "Medium Resolution"), ("low", "Low Resolution")]);
    #[cfg(target_arch = "wasm32")]
    let printers: Vec<(String, String)> = d
        .fields
        .get("printers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|p| (p.to_owned(), p.to_owned()))).collect())
        .unwrap_or_default();
    let layouts: Vec<String> = app.session.active().map(|st| st.doc.layouts().into_iter().map(|l| l.name).collect()).unwrap_or_default();
    let ranges: Vec<(&str, &str)> =
        [("all", "All"), ("range", "Range:")].into_iter().chain((layouts.len() > 1).then_some(("layouts", "Layouts:"))).collect();
    // Alternate layouts: the ones to print, all unless chosen.
    let chosen: Vec<String> = d.fields.get("layouts").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_else(|| layouts.clone());
    let mut next_chosen = chosen.clone();
    Stack::new().id_salt("print").fill_width().scroll(Scroll::vertical()).room_height(body_room(ui)).show(ui, |ui, _| {
        // The shared print panel: destination, copies, collation, two-sided, grayscale and paper.
        #[cfg(not(target_arch = "wasm32"))]
        print_controls::show(app, ui, d);
        #[cfg(target_arch = "wasm32")]
        FieldGroup::new(tr("Print")).id_salt("print_fields").show(ui, |ui, _| {
            field(ui, &tr("Printer:"), "printer", |ui| {
                if printers.is_empty() {
                    Text::new(tr("System default")).show(ui);
                } else if let Some(next) = picker(ui, "printer", &tr("Printer:"), &d.s("printer"), &printers, false) {
                    d.fields.insert("printer".into(), json!(next));
                }
            });
            field(ui, &tr("Copies:"), "copies", |ui| {
                text_chars(ui, d, "copies", &tr("Copies:"), true, 6);
            });
        });
        let before = d.s("range");
        // The page range is a group of its own: its name over the options, with the range typed beside Range.
        Section::fixed(tr("Pages:")).strength(HeaderStrength::Caption).id_salt("print_pages_section").show(ui, |ui, _| {
            let shown = RadioGroup::new(tr("Pages:"), Bind::given(before.clone())).id_salt("print_range").show(ui, |ui, _| {
                Stack::new().id_salt("print_ranges").show(ui, |ui, _| {
                    for (value, caption) in &ranges {
                        if *value == "range" {
                            Row::new().id_salt("print_range_row").show(ui, |ui, _| {
                                Radio::new((*value).to_owned()).label(tr(caption)).id_salt(("print_range_radio", *value)).show(ui);
                                text_chars(ui, d, "pages", &tr("Pages:"), true, 12);
                            });
                        } else {
                            Radio::new((*value).to_owned()).label(tr(caption)).id_salt(("print_range_radio", *value)).show(ui);
                        }
                    }
                });
            });
            if let Some(next) = shown.output.events.landed().filter(|next| **next != before).cloned() {
                d.fields.insert("range".into(), json!(next));
            }
        });
        if layouts.len() > 1 {
            let on = d.s("range") == "layouts";
            Row::new().id_salt("print_layouts").wrap(true).show(ui, |ui, _| {
                for name in &layouts {
                    let checked = chosen.contains(name);
                    let out = Checkbox::new(Bind::given(checked)).label(name.clone()).id_salt(("print_layout", name.clone())).enabled(on).show(ui);
                    if let Some(now) = out.events.committed().copied().filter(|now| *now != checked) {
                        if now {
                            next_chosen.push(name.clone());
                        } else {
                            next_chosen.retain(|x| x != name);
                        }
                    }
                }
            });
            d.fields.insert("layouts".into(), json!(layouts.iter().filter(|n| next_chosen.contains(n)).collect::<Vec<_>>()));
            check(ui, d, "separateJobs", &tr("Print each layout separately"), on);
        }
        let spreads = d.b("spreads");
        if spreads && d.s("sequence") != "all" {
            d.fields.insert("sequence".into(), json!("all"));
        }
        FieldGroup::new(tr("Page Order")).id_salt("print_page_order").show(ui, |ui, _| {
            field(ui, &tr("Sequence:"), "sequence", |ui| select(ui, d, "sequence", &tr("Sequence:"), &sequences, !spreads));
        });
        check(ui, d, "reverseOrder", &tr("Reverse Order"), true);
        check(ui, d, "spreads", &tr("Spreads"), true);
        if d.b("spreads") != spreads {
            if d.b("spreads") {
                let prev_sequence = d.s("sequence");
                if prev_sequence != "all" {
                    d.fields.insert("sequence".into(), json!("all"));
                    if !prev_sequence.is_empty() {
                        announce(ui.ctx(), tr("Sequence reset to All for spreads"), Politeness::Polite);
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        GroupBox::new(tr("Setup"), None).id_salt("print_setup").show(ui, |ui, _| {
            FieldGroup::new(tr("Setup")).id_salt("print_setup_fields").show(ui, |ui, _| {
                field(ui, &tr("Scaling:"), "scaling", |ui| select(ui, d, "scaling", &tr("Scaling:"), &scalings, true));
                #[cfg(target_arch = "wasm32")]
                field(ui, &tr("Two-sided:"), "duplex", |ui| select(ui, d, "duplex", &tr("Two-sided:"), &sides, true));
            });
        });
        // Expand legacy `marks: true` into the individual checkboxes so the UI matches what
        // confirms and unchecking them cannot resurrect the hidden flag.
        if d.b("marks") {
            if !(d.b("marksCrop") || d.b("marksBleed") || d.b("marksPageInfo")) {
                for key in ["marksCrop", "marksBleed", "marksPageInfo"] {
                    d.fields.insert(key.into(), json!(true));
                }
            }
            d.fields.remove("marks");
        }
        marks_and_bleeds_group(ui, d, &lang, "print");
        GroupBox::new(tr("Output"), None).id_salt("print_output").show(ui, |ui, _| {
            FieldGroup::new(tr("Output")).id_salt("print_output_fields").show(ui, |ui, _| {
                field(ui, &tr("Standard:"), "standard", |ui| select(ui, d, "standard", &tr("Standard:"), &standards, true));
                field(ui, &tr("Transparency Flattener:"), "flatten", |ui| {
                    select(ui, d, "flatten", &tr("Transparency Flattener:"), &flatteners, true);
                });
            });
            check(ui, d, "compressImages", &tr("Compress images"), true);
        });
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(tr(&status)).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}
