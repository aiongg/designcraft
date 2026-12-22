//! PDF export presets in the interface: the names dialogs and File › PDF Presets list, and the
//! export a menu row makes at once (`app.exportWithPreset`).

use designcraft_doc::PdfExportOutput;
use designcraft_engine::cmd::find_pdf_preset;
use designcraft_engine::presets::{self, Listed, Source};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::menus::Item;

/// The command of a File › PDF Presets row.
pub const EXPORT_WITH_PRESET: &str = "app.exportWithPreset";

/// The longest name a menu row shows, in characters.
const MAX_ROW: usize = 48;

/// The presets an export can use, in list order: the built-ins, then the user's sorted ignoring
/// case. A built-in the user has saved a version of is there once, as the user's.
pub(crate) fn listed(app: &DesignApp) -> Vec<Listed> {
    presets::names::<PdfExportOutput>(&app.session).into_iter().filter(|l| !l.overridden).collect()
}

/// A preset's name as lists show it: a built-in's in the interface language, the user's as typed.
pub(crate) fn label(app: &DesignApp, preset: &Listed) -> String {
    if preset.source == Source::BuiltIn { crate::i18n::tr(&app.ui.language, &preset.name).to_owned() } else { preset.name.clone() }
}

/// The rows of File › PDF Presets before Define…: a row per preset, then a separator.
pub fn menu_items(app: &DesignApp) -> Vec<Item> {
    let row = |preset: Listed| {
        let mut label = label(app, &preset);
        if label.chars().count() > MAX_ROW {
            label = label.chars().take(MAX_ROW - 1).chain(['…']).collect();
        }
        Item::Cmd { label, id: EXPORT_WITH_PRESET.into(), params: json!({"name": preset.name}), shortcut: None }
    };
    listed(app).into_iter().map(row).chain([Item::Sep]).collect()
}

/// `app.exportWithPreset {name, path?, review?}`: exports every page with the preset, asking only
/// where to. With `review`, and when the export would be refused, Export PDF opens with the preset
/// applied instead; the refusal is in its status line.
pub(crate) fn export(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(Value::as_str).ok_or("app.exportWithPreset: `name` is missing")?;
    let (name, ..) = find_pdf_preset(&app.session, name).ok_or_else(|| format!("app.exportWithPreset: there is no PDF preset `{name}`"))?;
    if app.session.active().is_none() {
        return Err("no document".into());
    }
    let review = p.get("review").and_then(Value::as_bool) == Some(true);
    let path = p.get("path").and_then(Value::as_str).map(str::to_owned);
    crate::dialogs::pdf_export::export_at_once(app, &name, path, review)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> DesignApp {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 2})).unwrap();
        app
    }

    fn save(app: &mut DesignApp, name: &str, settings: Value) {
        app.run("preset.save", json!({"kind": "pdfExport", "name": name, "settings": settings})).unwrap();
    }

    fn rows(app: &DesignApp) -> Vec<String> {
        menu_items(app)
            .iter()
            .filter_map(|i| if let Item::Cmd { params, .. } = i { params["name"].as_str().map(str::to_owned) } else { None })
            .collect()
    }

    /// The menu follows the saved presets, and the user's `[Default]` stands in for the built-in.
    #[test]
    fn the_menu_lists_every_preset_once() {
        let mut app = app();
        let before = rows(&app);
        save(&mut app, "zinc", json!({}));
        save(&mut app, "Atlas", json!({}));
        save(&mut app, "[Default]", json!({"bleed": true}));
        let after = rows(&app);
        let mine: Vec<&str> = after.iter().map(String::as_str).filter(|n| !before.iter().any(|b| b == n)).collect();
        assert_eq!(mine, ["Atlas", "zinc"]);
        assert_eq!(after.iter().filter(|n| *n == "[Default]").count(), 1);
    }

    /// A row writes the file the preset gives, with no dialog; one that would be refused opens
    /// Export PDF with the reason and writes nothing.
    #[test]
    fn a_row_exports_at_once_or_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app();
        save(&mut app, "Shop", json!({"standard": "x4", "description": "For the print shop"}));
        let file = json!({"format": "pdfExport", "version": 1, "output": {"conversion": "destination", "destination": "Press Hall 7"}});
        let base64 = designcraft_engine::cmd::base64_encode(file.to_string().as_bytes());
        app.run("preset.import", json!({"kind": "pdfExport", "name": "Hall.json", "base64": base64})).unwrap();

        let refused = dir.path().join("refused.pdf");
        let e = app.run(EXPORT_WITH_PRESET, json!({"name": "Hall", "path": refused})).unwrap_err();
        assert!(e.contains("Press Hall 7"), "{e}");
        let d = app.ui.dialog.take().expect("Export PDF is open");
        assert!(d.id == "pdfExport" && d.s("status").contains("Press Hall 7"), "{}", d.s("status"));
        assert_eq!(d.s("section"), "output", "where the profile is chosen");
        assert!(!refused.exists());

        let written = dir.path().join("shop.pdf");
        app.run(EXPORT_WITH_PRESET, json!({"name": "shop", "path": written})).unwrap();
        assert!(app.ui.dialog.as_ref().is_none_or(|d| d.id != "pdfExport"));
        // The export keeps to the preset as it was.
        app.run("preset.delete", json!({"kind": "pdfExport", "names": ["Shop"]})).unwrap();
        app.session.wait_for_exports();
        let bytes = std::fs::read(written).unwrap();
        assert!(bytes.windows(b"PDF/X-4".len()).any(|w| w == b"PDF/X-4"), "the preset's standard");

        app.run(EXPORT_WITH_PRESET, json!({"name": "PDF/X-4", "review": true})).unwrap();
        assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some("pdfExport"));
    }

    /// Export PDF opened from the menu holds the settings of the preset it names, a saved one included.
    #[test]
    fn the_dialog_a_row_opens_has_the_presets_settings() {
        let mut app = app();
        save(&mut app, "Shop", json!({"standard": "x4", "marks": {"crop": true}}));
        app.run(EXPORT_WITH_PRESET, json!({"name": "Shop", "review": true})).unwrap();
        let d = app.ui.dialog.take().expect("Export PDF is open");
        assert_eq!((d.s("preset"), d.s("standard"), d.b("marksCrop")), ("Shop".to_owned(), "x4".to_owned(), true));
    }

    /// A page larger than a PDF page can be is refused before a file name is asked for, in Export PDF.
    #[test]
    fn a_row_refuses_a_page_too_large_before_it_asks_where_to() {
        let mut app = app();
        app.run("file.new", json!({"pages": 1, "width": 15000, "height": 800})).unwrap();
        let e = app.run(EXPORT_WITH_PRESET, json!({"name": "Desktop Printing"})).unwrap_err();
        let d = app.ui.dialog.take().expect("Export PDF is open");
        assert!(d.id == "pdfExport" && d.s("status") == e && e.contains("200"), "{e}");
    }

    /// Export PDF opened by a row ends the dialog that was up as its Cancel does: Preferences puts
    /// back the interface language it was previewing. An export at once leaves that dialog open.
    #[test]
    fn a_row_ends_the_dialog_it_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app();
        let preferences = |app: &mut DesignApp| {
            app.ui.language = "de".into();
            app.ui.dialog = Some(crate::dialogs::Dialog::new("preferences", json!({"openedLanguage": "sv"})));
        };
        let state = |app: &DesignApp| (app.ui.dialog.as_ref().map(|d| d.id.clone()).unwrap_or_default(), app.ui.language.clone());

        preferences(&mut app);
        app.run(EXPORT_WITH_PRESET, json!({"name": "PDF/X-4", "path": dir.path().join("a.pdf")})).unwrap();
        app.session.wait_for_exports();
        assert_eq!(state(&app), ("preferences".into(), "de".into()));

        app.run(EXPORT_WITH_PRESET, json!({"name": "PDF/X-4", "review": true})).unwrap();
        assert_eq!(state(&app), ("pdfExport".into(), "sv".into()));

        preferences(&mut app);
        let file = json!({"format": "pdfExport", "version": 1, "output": {"conversion": "destination", "destination": "Press Hall 7"}});
        let base64 = designcraft_engine::cmd::base64_encode(file.to_string().as_bytes());
        app.run("preset.import", json!({"kind": "pdfExport", "name": "Hall.json", "base64": base64})).unwrap();
        app.run(EXPORT_WITH_PRESET, json!({"name": "Hall"})).unwrap_err();
        assert_eq!(state(&app), ("pdfExport".into(), "sv".into()));
    }
}
