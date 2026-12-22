//! IDML: the options of an export (one document or a book), the question about what IDML can't
//! keep, and what a repair through IDML found.

use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    Bind, Entry, Gap, Politeness, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing, announce,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::Select;
use designcraft_idml::version::ExportVersion;
use egui::Ui;
use serde_json::{Value, json};

use super::frame_forms::field;
use super::framework::{Form, idml_loss_lines};
use super::link_forms::Names;
use crate::DesignApp;
use crate::app::file_dialogs::Bound;
use crate::dialogs::Dialog;
use crate::menus::{LossyAnswer, ask_idml_loss};

/// Export options: of the document, or with `book` of the open book's `documents`.
pub(crate) const OPTIONS: &str = "idmlExport";
/// The question about losses before an export or a repair (`purpose`); a save asks with `idmlLoss`.
pub(crate) const LOSS: &str = "idmlExportLoss";
pub(crate) const REPAIRED: &str = "idmlRepaired";

pub(crate) const OPTIONS_FORM: Form = Form::new(options).width(420.0).fixed_size();
pub(crate) const REPAIRED_FORM: Form = Form::new(repaired).width(560.0);

/// Differences listed; Copy takes them all.
const SHOWN: usize = 100;

pub(crate) fn title(d: &Dialog) -> &'static str {
    match d.id.as_str() {
        OPTIONS => "IDML Export Options",
        REPAIRED => "Document Repaired Through IDML",
        _ if d.s("purpose") == "repair" => "Repair via IDML",
        _ => "Export as IDML",
    }
}

/// File › Export › IDML: the options, then the file.
pub fn open_idml_export(app: &mut DesignApp) {
    app.ui.dialog = Some(Dialog::new(OPTIONS, json!({"compatibility": app.ui.idml_compatibility, "embedImages": app.ui.idml_embed_images})));
}

/// Book panel › Export Book to IDML: the options, then the folder. `documents`: the indices of the
/// documents, the whole book without them.
pub(crate) fn open_book_idml_export(app: &mut DesignApp, documents: Option<Vec<usize>>) {
    let of = open_book(app);
    app.ui.dialog = Some(Dialog::new(
        OPTIONS,
        json!({"compatibility": app.ui.idml_compatibility, "embedImages": app.ui.idml_embed_images, "book": true, "of": of, "documents": documents}),
    ));
}

/// The open book as an export was asked for: its file and its documents, which the export names by their place.
fn open_book(app: &DesignApp) -> Value {
    app.session.book.as_ref().map_or(Value::Null, |b| json!([b.path, b.documents]))
}

fn options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let label = tr("Embed Images");
    let current = ExportVersion::default();
    let versions: Vec<Entry<String>> = std::iter::once(Entry::new("current".to_owned(), tr("Current ({n})").replace("{n}", current.as_str())))
        .chain(ExportVersion::ALL.iter().rev().filter(|v| **v != current).map(|v| Entry::new(v.to_string(), v.to_string())))
        .collect();
    let picked = d.s("compatibility");
    let version = ExportVersion::parse(&picked).unwrap_or_default();
    let mut reads = tr("For applications that read IDML version {n} and later.").replace("{n}", version.as_str());
    if version != current {
        reads = format!("{reads} {}", tr("What that version lacks is left out and listed after the export."));
    }
    let note = tr("Without it, the file links to the images where they are now.");
    let status = d.s("status");
    Stack::new().id_salt("idml_export").fill_width().show(ui, |ui, _| {
        let caption = tr("Compatibility:");
        field(ui, &caption, "idml_compatibility", |ui| {
            let out = Select::new(caption.clone(), Bind::given(picked.clone()), &versions)
                .keeps_name(true)
                .id_salt("idml_compatibility")
                .description(reads.clone())
                .show(ui);
            if let Some(next) = out.events.committed().cloned() {
                d.fields.insert("compatibility".into(), json!(next));
            }
        });
        Text::new(reads.clone()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        let mut on = d.b("embedImages");
        for event in Checkbox::new(Bind::given(on)).label(label.clone()).id_salt("idml_embed_images").show(ui).events {
            event.apply(&mut on);
        }
        d.fields.insert("embedImages".into(), json!(on));
        Text::new(note.clone()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        if !status.is_empty() {
            Text::new(status.clone()).tone(craft_theme::variant::Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}

pub(crate) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    if d.id == REPAIRED {
        return app.run("app.saveDialog", json!({}));
    }
    app.ui.idml_embed_images = d.b("embedImages");
    app.ui.idml_compatibility = d.s("compatibility");
    if d.b("book") {
        let mut params = json!({"compatibility": d.s("compatibility"), "embedImages": d.b("embedImages")});
        if let Some(documents) = d.fields.get("documents").filter(|v| v.is_array()) {
            params["documents"] = documents.clone();
        }
        return export_book(app, params, d.fields.get("of").cloned().unwrap_or_default());
    }
    // Asked before the export is handed over: one in the background can't ask.
    ask_idml_loss(app, LOSS, "export", move |app, answer| {
        if matches!(answer, LossyAnswer::Cancel) {
            return Ok(Value::Null);
        }
        app.hand_over_export(crate::export_jobs::ExportRequest {
            command: "file.exportIdml",
            params: json!({"compatibility": d.s("compatibility"), "embedImages": d.b("embedImages"), "allowLoss": true}),
            extension: "idml",
            dialog: Some(d),
            files: None,
            done: None,
        })
    })
}

/// Asks for the folder, then about the files that are there already. `of`: [`open_book`] when the export was asked for.
#[cfg(not(target_arch = "wasm32"))]
fn export_book(app: &mut DesignApp, params: Value, of: Value) -> Result<Value, String> {
    app.ask_folder("Export Book to IDML", Bound::App, move |app, dir| {
        if open_book(app) != of {
            return failed(app, OTHER_BOOK.into());
        }
        let mut params = params;
        params["dir"] = json!(dir);
        let files = designcraft_engine::cmd::book::book_idml_files(&app.session, &params).map_err(|e| e.to_string());
        let files: Vec<String> = match files {
            Ok(files) => files.iter().map(|f| f.to_string_lossy().into_owned()).collect(),
            Err(e) => return failed(app, e),
        };
        // The files the question is about: one that comes there later is refused.
        let there: Vec<&String> = files.iter().filter(|f| std::path::Path::new(f).exists() || app.exports.will_write(f)).collect();
        params["overwrite"] = json!(there);
        app.ask_replace_files(Bound::App, &files, move |app, _| write_book(app, params, of))
    })
}

const OTHER_BOOK: &str = "The book was closed or changed before the export started. Nothing was exported.";

#[cfg(target_arch = "wasm32")]
fn export_book(app: &mut DesignApp, _: Value, _: Value) -> Result<Value, String> {
    failed(app, "books need a file system".into())
}

/// Runs the export of the book `of`. The documents are read only then, so what IDML can't keep of
/// them is known from the refusal: it is shown, and the answer runs the export again.
#[cfg(not(target_arch = "wasm32"))]
fn write_book(app: &mut DesignApp, mut params: Value, of: Value) -> Result<Value, String> {
    if open_book(app) != of {
        return failed(app, OTHER_BOOK.into());
    }
    match app.run("book.exportIdml", params.clone()) {
        Ok(result) => {
            let files = result["files"].as_array().cloned().unwrap_or_default();
            let said = crate::i18n::tr(&app.ui.language, "Exported {count} document(s)").replace("{count}", &files.len().to_string());
            app.status(said);
            let of_files = files.iter().flat_map(|f| {
                let name = f["document"].as_str().unwrap_or_default().to_owned();
                f["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(move |w| format!("{name}: {w}")).collect::<Vec<_>>()
            });
            let own = result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
            let warnings: Vec<String> = own.chain(of_files).collect();
            app.show_warnings("Export Warnings", result["dir"].as_str().unwrap_or_default(), &json!({"warnings": warnings}));
            Ok(result)
        }
        Err(e) => {
            let Some(lost) = designcraft_engine::cmd::book::book_idml_losses(&e) else {
                // The advice is for scripts.
                return failed(app, e.split("; pass overwrite").next().unwrap_or(&e).to_owned());
            };
            params["allowLoss"] = json!(true);
            app.ui.dialog = Some(Dialog::new(LOSS, json!({"purpose": "book", "message": lost.join("\n")})));
            app.lossy_save = Some(Box::new(move |app, answer| match answer {
                LossyAnswer::Cancel => Ok(Value::Null),
                _ => write_book(app, params, of),
            }));
            Ok(Value::Null)
        }
    }
}

fn failed(app: &mut DesignApp, e: String) -> Result<Value, String> {
    let e = crate::i18n::tr(&app.ui.language, &e).to_owned();
    app.ui.dialog = Some(Dialog::new("alert", json!({"title": "Export Book to IDML…", "file": "", "message": e})));
    Err(e)
}

/// File › Export › Repair via IDML: the document through IDML and back as a new one, and what
/// that changed.
pub(crate) fn repair(app: &mut DesignApp) -> Result<Value, String> {
    app.session.active().ok_or("no document")?;
    ask_idml_loss(app, LOSS, "repair", |app, answer| {
        if matches!(answer, LossyAnswer::Cancel) {
            return Ok(Value::Null);
        }
        let result = app.run("file.idmlRoundTrip", json!({"allowLoss": true}))?;
        let differences: Vec<String> = result["differences"].as_array().into_iter().flatten().map(|d| line(app, d)).collect();
        let faults: Vec<String> = result["problems"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                format!(
                    "{} {} {}",
                    p["part"].as_str().unwrap_or_default(),
                    p["id"].as_str().unwrap_or_default(),
                    p["message"].as_str().unwrap_or_default()
                )
            })
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        let mut fields = json!({
            "differences": differences, "warnings": result["warnings"], "compared": result["compared"],
            "faults": faults, "moreFaults": result["more"],
        });
        if let (Some(fields), Some(losses)) = (fields.as_object_mut(), result["losses"].as_object()) {
            fields.extend(losses.clone());
        }
        app.ui.dialog = Some(Dialog::new(REPAIRED, fields));
        Ok(result)
    })
}

/// One difference in words: what it is, where, and the two values.
fn line(app: &DesignApp, d: &Value) -> String {
    let text = |key: &str| d[key].as_str().unwrap_or_default();
    let words = match (text("before").is_empty(), text("after").is_empty()) {
        (false, true) => "{property} of {item}: {before} is missing",
        (true, false) => "{property} of {item}: {after} was added",
        _ => "{property} of {item}: {before} to {after}",
    };
    let mut out = String::new();
    // One pass, so a value that holds a placeholder stays as it is.
    let mut rest = crate::i18n::tr(&app.ui.language, words);
    while let Some(at) = rest.find('{') {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        let Some(end) = tail.find('}') else { break };
        out.push_str(match tail.get(1..end).unwrap_or_default() {
            "property" => text("property"),
            "item" => text("path"),
            "before" => text("before"),
            "after" => text("after"),
            _ => "",
        });
        rest = tail.get(end + 1..).unwrap_or_default();
    }
    out + rest
}

fn repaired(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let list = |key: &str| -> Vec<String> {
        d.fields.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let (differences, warnings, losses) = (list("differences"), list("warnings"), idml_loss_lines(app, d));
    let mut faults = list("faults");
    let more_faults = d.fields.get("moreFaults").and_then(Value::as_u64).unwrap_or(0) + faults.len().saturating_sub(SHOWN) as u64;
    faults.truncate(SHOWN);
    if more_faults > 0 {
        faults.push(tr("and {k} more").replace("{k}", &more_faults.to_string()));
    }
    let compared: Vec<String> = list("compared").iter().map(|what| tr(what)).collect();
    // An empty list is not "identical".
    let compared = format!(
        "{} {}",
        tr("Compared: {list}.").replace("{list}", &compared.join("; ")),
        tr("Anything else can differ without being listed, for example effects, text wrap and tabs.")
    );
    let count = match differences.len() {
        0 => tr("No differences found in what is compared."),
        n => tr("{n} difference(s) between the document and the copy:").replace("{n}", &n.to_string()),
    };
    if !d.b("announced") {
        announce(ui.ctx(), count.clone(), Politeness::Polite);
        d.fields.insert("announced".into(), json!(true));
    }
    Stack::new().id_salt("idml_repaired").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        Text::new(count.clone()).sizing(Sizing::FillWidth).show(ui);
        if !differences.is_empty() {
            let shown = Names(differences.iter().take(SHOWN).cloned().collect());
            let _ = List::<usize>::new(count.clone())
                .id_salt("idml_differences")
                .select(SelectMode::None)
                .header(false)
                .natural_height(true)
                .sizing(Sizing::FillWidth)
                .show_items(ui, &shown, &mut |key, _| ListRow::new(shown.0.get(*key).cloned().unwrap_or_default()));
            if differences.len() > SHOWN {
                Text::new(tr("and {k} more").replace("{k}", &(differences.len() - SHOWN).to_string())).show(ui);
            }
        }
        Text::new(compared.clone()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        if !faults.is_empty() {
            Text::new(tr("The IDML has faults, so other applications may refuse it or read it differently:")).sizing(Sizing::FillWidth).show(ui);
            for fault in &faults {
                Text::new(format!("•  {fault}")).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
            }
        }
        if !losses.is_empty() {
            Text::new(tr("IDML can't keep these, so the copy lacks them:")).sizing(Sizing::FillWidth).show(ui);
            for loss in &losses {
                Text::new(format!("•  {loss}")).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
            }
        }
        for warning in &warnings {
            Text::new(format!("•  {warning}")).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        }
        Text::new(tr("The copy is unsaved. Save it to keep the repaired document.")).sizing(Sizing::FillWidth).show(ui);
        if Button::new(tr("Copy")).id_salt("idml_repaired_copy").show(ui).clicked() {
            let lines = differences.iter().chain([&compared]).chain(&faults).chain(&losses).chain(&warnings);
            let text: Vec<String> = std::iter::once(count.clone()).chain(lines.cloned()).collect();
            ui.ctx().copy_text(text.join("\n"));
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui_kittest::kittest::Queryable as _;

    fn with_loss() -> DesignApp {
        let mut app = kit::app(2, false);
        app.session.execute("hyphenation.addException", &json!({"word": "ex~ample"})).unwrap();
        app
    }

    /// The options, the question about losses and Cancel at either: nothing is exported until both are answered.
    #[test]
    fn an_export_asks_for_its_options_and_then_about_losses() {
        let mut app = with_loss();
        let exports = |app: &DesignApp| app.session.journal.iter().filter(|c| c.0 == "file.exportIdml").count();
        app.run("app.exportIdml", json!({})).unwrap();
        let options = app.ui.dialog.take().unwrap();
        assert!(options.id == OPTIONS && options.b("embedImages") && options.s("compatibility") == "current");
        confirm(&mut app, options).unwrap();
        let asked = app.ui.dialog.clone().unwrap();
        assert_eq!((asked.id.as_str(), &asked.fields["hyphenationExceptions"]), (LOSS, &json!(1)));
        crate::dialogs::cancel(&mut app);
        assert!(app.ui.dialog.is_none() && exports(&app) == 0);
    }

    /// The repair opens the copy, and its dialog says how much differs, what wasn't compared and what IDML dropped.
    #[test]
    fn a_repair_opens_the_copy_and_says_what_it_did() {
        let mut app = with_loss();
        let open = app.session.documents().len();
        app.run("app.exportIdmlRepair", json!({})).unwrap();
        assert_eq!(app.session.documents().len(), open, "nothing opens before the answer");
        app.ui.dialog = None;
        crate::menus::answer_idml_loss(&mut app, LossyAnswer::SaveAnyway).unwrap();
        assert_eq!(app.session.documents().len(), open + 1);
        if let Some(d) = &mut app.ui.dialog {
            assert_eq!(d.fields["faults"], json!([]));
            d.fields.insert("faults".into(), json!(["Stories/a.xml: a fault"]));
            d.fields.insert("moreFaults".into(), json!(2));
        }
        let h = kit::harness_sized(app, egui::vec2(900.0, 900.0));
        for text in ["a fault", "and 2 more"] {
            assert!(h.query_by_label_contains(text).is_some(), "{text}");
        }
        for text in ["No differences found", "Anything else can differ", "hyphenation exception", "unsaved"] {
            assert!(h.query_by_label_contains(text).is_some(), "{text}");
        }
    }

    /// One question names what every document loses, and the answer counts only for the book it was asked about.
    #[test]
    fn a_book_export_asks_once_about_all_its_documents() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = kit::app(1, false);
        let mut paths = Vec::new();
        for (name, command, params) in
            [("a", "hyphenation.addException", json!({"word": "ex~ample"})), ("b", "bookmark.add", json!({"name": "One", "page": 0}))]
        {
            let path = dir.path().join(format!("{name}.designcraft"));
            app.session.execute("file.new", &json!({"pages": 1})).unwrap();
            app.session.execute(command, &params).unwrap();
            app.session.execute("file.save", &json!({"path": path})).unwrap();
            paths.push(path);
        }
        let out = dir.path().join("out");
        app.session.execute("book.new", &json!({"path": dir.path().join("book.dcbook")})).unwrap();
        app.session.execute("book.add", &json!({"paths": paths})).unwrap();
        let asked = |app: &mut DesignApp| {
            let of = open_book(app);
            write_book(app, json!({"dir": out}), of).unwrap();
            let said = app.ui.dialog.take().unwrap();
            assert_eq!(said.id, LOSS);
            said.s("message")
        };
        let said = asked(&mut app);
        let lines: Vec<&str> = said.lines().collect();
        assert!(lines.len() == 2 && lines[0].contains("a.designcraft") && lines[1].contains("b.designcraft"), "{said}");
        crate::menus::answer_idml_loss(&mut app, LossyAnswer::SaveAnyway).unwrap();
        assert!(out.join("a.idml").is_file() && out.join("b.idml").is_file());

        std::fs::remove_dir_all(&out).unwrap();
        asked(&mut app);
        app.session.execute("book.new", &json!({"path": dir.path().join("other.dcbook")})).unwrap();
        app.session.execute("book.add", &json!({"paths": paths[..1]})).unwrap();
        crate::menus::answer_idml_loss(&mut app, LossyAnswer::SaveAnyway).unwrap_err();
        assert!(!out.exists(), "another book was exported");
    }

    #[test]
    fn a_difference_reads_as_a_sentence() {
        let app = kit::app(1, false);
        let line = |before: &str, after: &str| line(&app, &json!({"path": "page 1", "property": "font", "before": before, "after": after}));
        assert_eq!(line("{after}", "B"), "font of page 1: {after} to B", "a value is not a placeholder");
        assert!(line("A", "").contains("A is missing") && line("", "B").contains("B was added"));
    }
}
