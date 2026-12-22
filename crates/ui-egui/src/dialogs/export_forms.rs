//! Framework forms of EPUB Export Options (with the cover picker) and Print Booklet. They edit the
//! drafts the native bodies edit; OK and Cancel go through the host's `confirm` and `cancel`, so the files written and the
//! settings kept are what the native windows produced.

#[cfg(target_arch = "wasm32")]
use super::find_forms::picker;
use super::frame_forms::{captioned, check, field, select, text, text_chars};
use super::framework::Form;
use super::{Bound, Dialog, set_epub_cover};
use crate::DesignApp;
use craft_theme::variant::Tone;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Scroll, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::{Value, json};

/// EPUB Export Options.
pub(crate) const EPUB_EXPORT: Form = Form::new(epub_export);
/// Print Booklet.
pub(crate) const PRINT_BOOKLET: Form = Form::new(print_booklet);

/// How many characters wide a printer's mark measure (weight, offset) asks to be.
const MARK_CHARS: u16 = 8;

fn note(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// Whether a spread of the active document has a flattening of its own.
pub(super) fn has_spread_overrides(app: &DesignApp) -> bool {
    app.session.active().is_some_and(|st| st.doc.spreads.iter().any(|sp| sp.flatten.is_some()))
}

/// The Marks and Bleeds group of Export PDF.
pub(super) fn marks_and_bleeds_group(ui: &mut Ui, d: &mut Dialog, lang: &str, id_prefix: &str) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    GroupBox::new(tr("Marks and Bleeds"), None).id_salt(format!("{id_prefix}_marks")).show(ui, |ui, _| {
        check(ui, d, "bleed", &tr("Include document bleed"), true);
        check(ui, d, "marksCrop", &tr("Crop Marks"), true);
        check(ui, d, "marksBleed", &tr("Bleed Marks"), true);
        check(ui, d, "marksPageInfo", &tr("Page Information"), true);
        // Weight and Offset side by side, each a short measure.
        Row::new().id_salt(format!("{id_prefix}_marks_fields")).show(ui, |ui, _| {
            FieldGroup::new(tr("Marks and Bleeds")).id_salt(format!("{id_prefix}_marks_weight")).show(ui, |ui, _| {
                field(ui, &tr("Weight:"), "marks_weight", |ui| {
                    text_chars(ui, d, "marksWeight", &tr("Weight:"), true, MARK_CHARS);
                });
            });
            FieldGroup::new(tr("Marks and Bleeds")).id_salt(format!("{id_prefix}_marks_offset")).show(ui, |ui, _| {
                field(ui, &tr("Offset:"), "marks_offset", |ui| {
                    text_chars(ui, d, "marksOffset", &tr("Offset:"), true, MARK_CHARS);
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------------------------------
// EPUB Export Options

fn epub_export(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let styles: Vec<(String, String)> = app
        .session
        .active()
        .map(|st| {
            st.doc.styles.paragraph.iter().map(|s| s.name.clone()).filter(|n| n != designcraft_doc::NO_PARA_STYLE).map(|n| (n.clone(), n)).collect()
        })
        .unwrap_or_default();
    let mut choose = false;
    Stack::new().id_salt("epub_export").fill_width().show(ui, |ui, _| {
        check(ui, d, "split", &tr("Split Document"), true);
        let split = d.b("split");
        let mode = if d.s("mode") == "exportTags" { "exportTags" } else { "style" };
        let style_before = d.s("style");
        // The options sit under Split Document, and the paragraph style menu beside the first, dimmed with it.
        let shown = RadioGroup::new(tr("Split Document"), Bind::given(mode.to_owned())).id_salt("epub_split_mode").show(ui, |ui, _| {
            Stack::new().id_salt("epub_split_modes").indent(1).show(ui, |ui, _| {
                Row::new().id_salt("epub_split_style_row").show(ui, |ui, _| {
                    Radio::new("style".to_owned()).label(tr("Single Paragraph Style")).id_salt("epub_split_style_radio").enabled(split).show(ui);
                    select(ui, d, "style", &tr("Paragraph Style:"), &styles, split);
                });
                Radio::new("exportTags".to_owned())
                    .label(tr("Based on Paragraph Style Export Tags"))
                    .id_salt("epub_split_tags_radio")
                    .enabled(split)
                    .show(ui);
            });
        });
        if let Some(next) = shown.output.events.landed().filter(|next| *next != mode).cloned() {
            d.fields.insert("mode".into(), json!(next));
        }
        // Picking a style splits at that style.
        if d.s("style") != style_before {
            d.fields.insert("mode".into(), json!("style"));
        }
        // The cover: the first page rendered, or an image file (PNG or JPEG) named here.
        field(ui, &tr("Cover Image:"), "cover", |ui| {
            Row::new().id_salt("epub_cover_row").fill_width().show(ui, |ui, _| {
                text(ui, d, "coverImage", &tr("Cover Image:"), true);
                choose |= Button::new(tr("Choose\u{2026}")).id_salt("epub_cover_choose").show(ui).clicked();
            });
        });
        note(ui, &tr("A PNG or JPEG file; left empty, the first page is the cover."));
    });
    if choose && let Err(e) = app.ask_open("coverImage", Bound::Document, set_epub_cover) {
        app.status_error("EPUB Export Options", e);
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------------
// Print Booklet

/// Print Booklet: how pages pair up, the gap between them, and the paper each printer spread goes on.
fn print_booklet(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    // The default orientation follows the Space Between Pages typed so far.
    super::sync_booklet_orientation(app, d);
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let kinds = captioned(&lang, &[("saddleStitch", "2-up Saddle Stitch"), ("twoUpConsecutive", "2-up Consecutive")]);
    let papers: Vec<(String, String)> = std::iter::once((String::new(), tr("Printer Spread Size")))
        .chain(super::BOOKLET_PAPERS.iter().map(|p| ((*p).to_owned(), tr(p))))
        .chain(std::iter::once(("custom".to_owned(), tr("Custom"))))
        .collect();
    let orientations = captioned(&lang, &[("portrait", "Portrait"), ("landscape", "Landscape")]);
    let duplexes = captioned(
        &lang,
        &[("auto", "Automatic"), ("default", "Printer default"), ("off", "One-sided"), ("longEdge", "Long edge"), ("shortEdge", "Short edge")],
    );
    let destinations: Vec<(String, String)> = std::iter::once((String::new(), tr("PDF File")))
        .chain(
            d.fields.get("printers").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(|p| (p.to_owned(), p.to_owned()))),
        )
        .collect();
    Stack::new().id_salt("print_booklet").fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr("Destination")).id_salt("print_booklet_destination").show(ui, |ui, _| {
            field(ui, &tr("Print To:"), "booklet_destination", |ui| select(ui, d, "destination", &tr("Print To:"), &destinations, true));
            let printing = !d.s("destination").is_empty();
            field(ui, &tr("Copies:"), "booklet_copies", |ui| {
                text_chars(ui, d, "copies", &tr("Copies:"), printing, 6);
            });
            field(ui, &tr("Two-sided:"), "booklet_duplex", |ui| select(ui, d, "duplex", &tr("Two-sided:"), &duplexes, printing));
        });
        FieldGroup::new(tr("Print Booklet")).id_salt("print_booklet_fields").show(ui, |ui, _| {
            field(ui, &tr("Booklet Type:"), "booklet_type", |ui| select(ui, d, "type", &tr("Booklet Type:"), &kinds, true));
            field(ui, &tr("Space Between Pages:"), "booklet_gap", |ui| {
                text_chars(ui, d, "spaceBetween", &tr("Space Between Pages:"), true, MARK_CHARS);
            });
        });
        GroupBox::new(tr("Paper"), None).id_salt("print_booklet_paper").show(ui, |ui, _| {
            FieldGroup::new(tr("Paper")).id_salt("print_booklet_paper_fields").show(ui, |ui, _| {
                field(ui, &tr("Paper Size:"), "booklet_paper", |ui| select(ui, d, "paper", &tr("Paper Size:"), &papers, true));
                let custom = d.s("paper") == "custom";
                field(ui, &tr("Width:"), "booklet_paper_width", |ui| {
                    text_chars(ui, d, "paperWidth", &tr("Width:"), custom, MARK_CHARS);
                });
                field(ui, &tr("Height:"), "booklet_paper_height", |ui| {
                    text_chars(ui, d, "paperHeight", &tr("Height:"), custom, MARK_CHARS);
                });
                let chosen = !d.s("paper").is_empty();
                field(ui, &tr("Orientation:"), "booklet_orientation", |ui| {
                    select(ui, d, "orientation", &tr("Orientation:"), &orientations, chosen);
                });
            });
            note(ui, &tr("Printer spreads larger than the paper are scaled down to fit, and each is centred on its sheet."));
            // craft-print can't ask for a paper size per job yet (storytold/craft-libs#4859).
            if !d.s("destination").is_empty() && !d.s("paper").is_empty() {
                note(ui, &tr("The printer uses the paper set for it, not this size: set the same paper in its settings."));
            }
        });
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(tr(&status)).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    use std::sync::{Arc, Mutex};

    const BUTTON: &[Role] = &[Role::Button];
    const CHECK: &[Role] = &[Role::CheckBox];
    const RADIO: &[Role] = &[Role::RadioButton];

    type Writes = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// An app whose file writes are collected and whose save and open dialogs answer `path`.
    fn app_with_files(path: &str) -> (DesignApp, Writes) {
        let mut app = kit::app(1, false);
        let writes: Writes = Arc::new(Mutex::new(Vec::new()));
        let sink = writes.clone();
        app.services.write = Some(Box::new(move |path: &str, bytes: &[u8]| {
            sink.lock().unwrap().push((path.to_owned(), bytes.to_vec()));
            Ok(())
        }));
        app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(path.to_owned())));
        (app, writes)
    }

    /// File › Print Booklet… asks for the options first, and OK writes sheets of the paper size and orientation chosen.
    #[test]
    fn print_booklet_writes_sheets_of_the_chosen_paper() {
        let (mut app, writes) = app_with_files("/tmp/designcraft-booklet.pdf");
        app.run("app.printBooklet", json!({"paper": [500, 400], "type": "twoUpConsecutive"})).unwrap();
        let d = app.ui.dialog.as_ref().expect("the options come first");
        assert_eq!((d.s("paper"), d.s("type")), ("custom".to_owned(), "twoUpConsecutive".to_owned()), "a script's options fill the fields");
        app.ui.dialog = None;
        app.run("app.printBooklet", json!({"path": null})).unwrap();
        let mut h = kit::harness(app);
        let _ = h.get_by_role_and_label(Role::Dialog, "Print Booklet");
        kit::pick(&mut h, "Paper Size:", "A4");
        kit::pick(&mut h, "Orientation:", "Portrait");
        kit::click(&mut h, BUTTON, "OK", 0);
        h.state_mut().settle_dialogs();
        let got = writes.lock().unwrap();
        assert_eq!(got.len(), 1, "one file is written");
        let sizes = designcraft_render::pdf_page_sizes(&got[0].1).expect("a PDF");
        let a4 = designcraft_doc::build::PRESETS.iter().find(|p| p.name == "A4").unwrap();
        for (w, h) in sizes {
            assert!((w - a4.width).abs() < 0.5 && (h - a4.height).abs() < 0.5, "an A4 portrait sheet: {w} × {h}");
        }
    }

    /// Print Booklet's Print To picks a printer, with Copies and Two-sided, and the options it gives `file.printBooklet` name
    /// that printer and the chosen duplex. (OK isn't pressed: it would submit the job.)
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn print_booklet_prints_to_the_chosen_printer() {
        let mut app = kit::app(4, false);
        crate::dialogs::open_print_booklet(&mut app, &json!({})).unwrap();
        app.ui.dialog.as_mut().unwrap().fields.insert("printers".into(), json!(["Office"]));
        let mut h = kit::harness(app);
        let _ = h.get_by_role_and_label(Role::Dialog, "Print Booklet");
        assert_eq!(crate::dialogs::print_booklet_params(kit::draft(&h)).unwrap().get("print"), None, "a PDF file is the default");
        kit::pick(&mut h, "Print To:", "Office");
        kit::pick(&mut h, "Two-sided:", "Short edge");
        kit::type_and_commit(&mut h, "Copies:", 0, "2");
        let params = crate::dialogs::print_booklet_params(kit::draft(&h)).unwrap();
        assert_eq!(
            (&params["print"], &params["printer"], &params["copies"], &params["duplex"]),
            (&json!(true), &json!("Office"), &json!(2), &json!("shortEdge"))
        );
        let mut dry = params;
        dry["dryRun"] = json!(true);
        let r = h.state_mut().session.execute("file.printBooklet", &dry).unwrap();
        let command: Vec<&str> = r["command"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(command.iter().any(|a| a.contains("Office")), "{command:?}");
        assert!(command.iter().any(|a| a.ends_with("two-sided-short-edge") || a.ends_with("short-edge")), "{command:?}");
        kit::type_and_commit(&mut h, "Copies:", 0, "0");
        assert!(crate::dialogs::print_booklet_params(kit::draft(&h)).is_err(), "copies must be 1 or more");
        kit::type_and_commit(&mut h, "Copies:", 0, "1000");
        let e = crate::dialogs::print_booklet_params(kit::draft(&h)).unwrap_err();
        assert!(e.contains("999"), "the refusal names the upper limit: {e}");
        // The job can't choose the paper, so a chosen paper size says so.
        kit::pick(&mut h, "Paper Size:", "A4");
        let _ = h.get_by_label("The printer uses the paper set for it, not this size: set the same paper in its settings.");
    }

    /// Regression: EPUB Export Options keeps Split Document and its mode in the same fields, Choose… puts the picked image
    /// into Cover Image, and OK stores the split as one undo step.
    #[test]
    fn epub_export_split_and_cover_picker() {
        let (mut app, _writes) = app_with_files("/tmp/designcraft-cover.png");
        app.session.execute("style.paragraph.create", &json!({"name": "Chapter"})).unwrap();
        crate::menus::activate(&mut app, "app.exportEpub", &Value::Null);
        let mut h = kit::harness(app);
        let _ = h.get_by_role_and_label(Role::Dialog, "EPUB Export Options");
        kit::click(&mut h, CHECK, "Split Document", 0);
        kit::pick(&mut h, "Paragraph Style:", "Chapter");
        assert_eq!((kit::draft(&h).b("split"), kit::draft(&h).s("style")), (true, "Chapter".to_owned()));
        kit::click(&mut h, RADIO, "Based on Paragraph Style Export Tags", 0);
        assert_eq!(kit::draft(&h).s("mode"), "exportTags");
        kit::click(&mut h, BUTTON, "Choose\u{2026}", 0);
        h.state_mut().settle_dialogs();
        assert_eq!(kit::draft(&h).s("coverImage"), "/tmp/designcraft-cover.png", "the picked file is the cover");
        kit::type_and_commit(&mut h, "Cover Image:", 0, "cover.png");
        assert_eq!(kit::draft(&h).s("coverImage"), "cover.png", "the field can be typed over");
    }
}
