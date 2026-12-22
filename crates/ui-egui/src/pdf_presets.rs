//! PDF export presets in the interface: the names dialogs and File › PDF Presets list, and the
//! export a menu row makes at once (`app.exportWithPreset`).

use designcraft_doc::PdfExportOutput;
use designcraft_engine::cmd::{check_export_pdf, find_pdf_preset};
use designcraft_engine::presets::{self, Listed, Source};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::export_jobs::ExportRequest;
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
    if p.get("review").and_then(Value::as_bool) == Some(true) {
        review(app, &name, None);
        return Ok(Value::Null);
    }
    let params = json!({"preset": name});
    if let Err(e) = check_export_pdf(&app.session, &params) {
        let message = e.to_string();
        review(app, &name, Some(&message));
        return Err(message);
    }
    let request = ExportRequest { command: "file.exportPdf", params, extension: "pdf", dialog: None, files: None, done: None };
    match p.get("path").and_then(Value::as_str) {
        Some(path) => app.export_to(request, path.to_owned()),
        None => app.hand_over_export(request),
    }
}

/// Opens Export PDF with preset `name` applied, and `why` in its status line.
fn review(app: &mut DesignApp, name: &str, why: Option<&str>) {
    crate::dialogs::open_pdf_export(app);
    let Some(d) = app.ui.dialog.as_mut() else { return };
    d.fields.insert("preset".into(), json!(name));
    crate::dialogs::apply_pdf_preset(d, name);
    if let Some(why) = why {
        d.fields.insert("status".into(), json!(why));
        d.announce_status = true;
    }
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
        save(&mut app, "Shop", json!({"standard": "x4"}));
        let file = json!({"format": "pdfExport", "version": 1, "output": {"conversion": "destination", "destination": "Press Hall 7"}});
        let base64 = designcraft_engine::cmd::base64_encode(file.to_string().as_bytes());
        app.run("preset.import", json!({"kind": "pdfExport", "name": "Hall.json", "base64": base64})).unwrap();

        let refused = dir.path().join("refused.pdf");
        let e = app.run(EXPORT_WITH_PRESET, json!({"name": "Hall", "path": refused})).unwrap_err();
        assert!(e.contains("Press Hall 7"), "{e}");
        let d = app.ui.dialog.take().expect("Export PDF is open");
        assert!(d.id == "pdfExport" && d.s("status").contains("Press Hall 7"), "{}", d.s("status"));
        assert!(!refused.exists());

        let written = dir.path().join("shop.pdf");
        app.run(EXPORT_WITH_PRESET, json!({"name": "shop", "path": written})).unwrap();
        assert!(app.ui.dialog.as_ref().is_none_or(|d| d.id != "pdfExport"));
        app.session.wait_for_exports();
        let bytes = std::fs::read(written).unwrap();
        assert!(bytes.windows(b"PDF/X-4".len()).any(|w| w == b"PDF/X-4"), "the preset's standard");

        app.run(EXPORT_WITH_PRESET, json!({"name": "Shop", "review": true})).unwrap();
        assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some("pdfExport"));
    }
}
