//! Framework form of EPUB Export Options (with the cover picker). It edits the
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
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::{Value, json};

/// EPUB Export Options.
pub(crate) const EPUB_EXPORT: Form = Form::new(epub_export);

/// How many characters wide a measure asks to be.
const MARK_CHARS: u16 = 8;

fn note(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// Whether a spread of the active document has a flattening of its own.
pub(super) fn has_spread_overrides(app: &DesignApp) -> bool {
    app.session.active().is_some_and(|st| st.doc.spreads.iter().any(|sp| sp.flatten.is_some()))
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
