//! Place PDF, the import options of a placed PDF or .ai file: the page and the crop, and OK's placing.

use super::Dialog;
use super::find_forms::picker;
use super::frame_forms::{field, text};
use super::framework::Form;
use crate::DesignApp;
use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::Stack;
use egui::Ui;
use serde_json::{Value, json};

/// Place PDF: the page and the crop of a PDF.
pub(crate) const FORM: Form = Form::new(show);

fn line(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).sizing(Sizing::FillWidth).show(ui);
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let crops: Vec<(String, String)> = designcraft_doc::PdfCrop::ALL
        .map(designcraft_doc::PdfCrop::name)
        .into_iter()
        .map(|name| {
            let caption = match name {
                "contentVisible" => "Bounding Box (Visible Layers Only)",
                "contentAll" => "Bounding Box (All Layers)",
                "trim" => "Trim",
                "bleed" => "Bleed",
                "art" => "Art",
                "media" => "Media",
                _ => "Crop",
            };
            (name.to_owned(), tr(caption))
        })
        .collect();
    let artboards = d.b("artboards");
    let replace = d.b("replace");
    let page_label = tr(if artboards { "Artboard (1\u{2013}{count}):" } else { "Page (1\u{2013}{count}):" })
        .replace("{count}", &d.n("pages").unwrap_or(1.0).to_string());
    Stack::new().id_salt("pdf_import").fill_width().show(ui, |ui, _| {
        if !replace {
            line(ui, &if d.b("async") { d.s("name") } else { d.s("path") });
        }
        // The reason OK refused a page, which the native window kept to itself.
        let status = d.s("status");
        if !status.is_empty() {
            line(ui, &tr(&status));
        }
        FieldGroup::new(tr(match (replace, artboards) {
            (true, true) => "Placed Artboard",
            (true, false) => "Placed PDF Page",
            (false, true) => "Place Artboard",
            (false, false) => "Place PDF",
        }))
        .id_salt("pdf_import_fields")
        .show(ui, |ui, _| {
            field(ui, &page_label, "page", |ui| {
                text(ui, d, "page", &page_label, true);
            });
            field(ui, &tr("Crop to:"), "crop", |ui| {
                let current = if d.s("crop").is_empty() { "crop".to_owned() } else { d.s("crop") };
                if let Some(next) = picker(ui, "crop", &tr("Crop to:"), &current, &crops, false) {
                    d.fields.insert("crop".into(), json!(next));
                }
            });
        });
    });
    None
}

/// The PDF Import Options dialog's OK: place the chosen page, or replace the page of the placements it was opened for.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let crop = d.s("crop");
    // One page number, 1 or more; a blank field is page 1. A range or list ("4-5", "2,5"), a
    // fraction or a negative is refused rather than placing some other page.
    let raw = if d.fields.get("page").is_none_or(Value::is_null) { String::new() } else { d.s("page") };
    let page = match raw.trim() {
        "" => 1,
        t => match t.parse::<u64>() {
            Ok(n) if n >= 1 => n,
            _ => {
                let e = if d.b("artboards") {
                    "Enter a single artboard number; one artboard is placed at a time"
                } else {
                    "Enter a single page number; one page is placed at a time"
                }
                .to_string();
                let mut d = d;
                d.fields.insert("status".into(), json!(e));
                app.ui.dialog = Some(d);
                return Err(e);
            }
        },
    };
    if d.b("replace") {
        // The placements and document the dialog was opened for, not whatever is selected or active now.
        let mut params = json!({"page": page, "crop": if crop.is_empty() { Value::Null } else { json!(crop) }});
        if let Some(ids) = d.fields.get("ids").filter(|v| v.is_array()) {
            params["ids"] = ids.clone();
        }
        let target = d.fields.get("target").and_then(Value::as_u64);
        let index = target.map(|uid| app.session.documents().iter().position(|doc| doc.uid == uid));
        let r = match index {
            Some(None) => Err("The document this dialog was opened for has closed".to_string()),
            Some(Some(index)) => {
                // Undo puts back the document's id counter, so a frame made after it can take a stored id.
                // Checked before activating, which would empty another document's place cursor.
                let revision = d.fields.get("revision").and_then(Value::as_u64);
                if revision.is_some() && revision != app.session.documents().get(index).map(|doc| doc.revision) {
                    Err("The document changed while the dialog was open".to_string())
                } else {
                    app.run("file.activate", json!({"index": index})).and_then(|_| app.run("object.pdfPage", params))
                }
            }
            None => app.run("object.pdfPage", params),
        };
        return match r {
            Ok(v) => Ok(v),
            Err(e) => {
                let mut d = d;
                d.fields.insert("status".into(), json!(e));
                app.ui.dialog = Some(d);
                Err(e)
            }
        };
    }
    if d.b("async") {
        return app.confirm_pdf_import(page, if crop.is_empty() { "crop".into() } else { crop }, d.b("append"));
    }
    if let Some(target) = d.fields.get("target").and_then(Value::as_u64) {
        app.activate_import_target(&crate::ImportRequest { purpose: "place".into(), target: Some(target), ..Default::default() })?;
    }
    let placed = app.place_file(json!({
        "path": d.s("path"),
        "pdfPage": page,
        "pdfCrop": if crop.is_empty() { "crop".to_string() } else { crop },
        "append": d.b("append"),
        "frame": d.fields.get("frame"),
    }))?;
    // The files chosen after this PDF, which waited for its options.
    let rest: Vec<String> = d
        .fields
        .get(super::PDF_IMPORT_REST)
        .and_then(Value::as_array)
        .map(|paths| paths.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    app.place_rest(rest)?;
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::{Key, Modifiers, accesskit::Role};
    use egui_kittest::kittest::Queryable;

    const BUTTON: &[Role] = &[Role::Button];

    /// Regression: Place PDF takes the crop by name, and a page that is not a single number is refused with the reason
    /// while the dialog stays open.
    #[test]
    fn pdf_import_picks_the_crop_and_refuses_a_page_range() {
        let mut app = kit::app(1, false);
        app.ui.dialog = Some(Dialog::new("pdfImport", json!({"path": "/tmp/a.pdf", "pages": 3, "page": "1", "crop": "crop"})));
        let mut h = kit::harness(app);
        let _ = h.get_by_role_and_label(Role::Dialog, "Place PDF");
        kit::pick(&mut h, "Crop to:", "Trim");
        assert_eq!(kit::draft(&h).s("crop"), "trim");
        kit::type_and_commit(&mut h, "Page (1\u{2013}3):", 0, "2-3");
        kit::click(&mut h, BUTTON, "OK", 0);
        assert_eq!(kit::draft(&h).id, "pdfImport", "the dialog stays");
        let _ = h.get_by_label("Enter a single page number; one page is placed at a time");
        kit::key(&mut h, Key::Escape, Modifiers::NONE);
        assert!(h.state().ui.dialog.is_none(), "Escape cancels");
    }
}
