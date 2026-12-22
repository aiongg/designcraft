//! The General tab: which pages, the box each is cropped to and the paper.

use super::super::Dialog;
use super::super::find_forms::picker;
use super::super::frame_forms::{check, field, text_chars};
use super::{Facts, Job, line};
use crate::i18n::tr;
use craft_ui_panels::sections::{HeaderStrength, Section};
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::json;

pub(super) fn show(ui: &mut Ui, d: &mut Dialog, facts: &Facts, lang: &str) {
    let job = Job::of(d);
    Stack::new().id_salt("graphic_import_general").show(ui, |ui, _| {
        if job == Job::Place && facts.pages > 1 {
            pages(ui, d, facts, lang);
        }
        if facts.pdf() {
            let label = tr(lang, "Crop to:");
            field(ui, label, "crop", |ui| {
                if let Some(next) = picker(ui, "crop", label, &d.s("crop"), &crops(lang), false) {
                    d.fields.insert("crop".into(), json!(next));
                }
            });
            if job != Job::ReplacePage {
                check(ui, d, "transparent", tr(lang, "Transparent Background"), true);
            }
        } else {
            line(ui, tr(lang, "Pages keep their own sizes"));
        }
    });
}

fn crops(lang: &str) -> Vec<(String, String)> {
    designcraft_doc::PdfCrop::ALL.into_iter().map(|crop| (crop.name().to_owned(), tr(lang, crop_label(crop.name())).to_owned())).collect()
}

/// The caption (an i18n key) of the PDF crop box named `name` (`PdfCrop::name`).
pub(crate) fn crop_label(name: &str) -> &'static str {
    match name {
        "contentVisible" => "Bounding Box (Visible Layers Only)",
        "contentAll" => "Bounding Box (All Layers)",
        "trim" => "Trim",
        "bleed" => "Bleed",
        "art" => "Art",
        "media" => "Media",
        _ => "Crop",
    }
}

/// The page shown in the preview, all of them, or those of a range typed beside its button.
fn pages(ui: &mut Ui, d: &mut Dialog, facts: &Facts, lang: &str) {
    let name = tr(lang, if facts.artboards { "Artboard" } else { "Pages" }).to_string();
    let previewed = if facts.artboards { "Previewed Artboard" } else { "Previewed Page" };
    let before = d.s("pageChoice");
    Section::fixed(name.clone()).strength(HeaderStrength::Caption).id_salt("graphic_import_pages_section").show(ui, |ui, _| {
        let shown = RadioGroup::new(name.clone(), Bind::given(before.clone())).id_salt("graphic_import_pages").show(ui, |ui, _| {
            Stack::new().id_salt("graphic_import_page_choices").show(ui, |ui, _| {
                for (value, caption) in [("previewed", previewed), ("all", "All")] {
                    Radio::new(value.to_owned()).label(tr(lang, caption).to_string()).id_salt(("graphic_import_pages_radio", value)).show(ui);
                }
                Row::new().id_salt("graphic_import_range_row").show(ui, |ui, _| {
                    let range = tr(lang, "Range");
                    Radio::new("range".to_owned()).label(range.to_string()).id_salt(("graphic_import_pages_radio", "range")).show(ui);
                    let typed = d.s("range");
                    text_chars(ui, d, "range", range, true, 12);
                    if d.s("range") != typed {
                        d.fields.insert("pageChoice".into(), json!("range"));
                    }
                });
            });
        });
        if let Some(next) = shown.output.events.landed().filter(|next| **next != before).cloned() {
            d.fields.insert("pageChoice".into(), json!(next));
        }
    });
}
