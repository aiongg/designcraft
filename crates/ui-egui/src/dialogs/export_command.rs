//! File › Export: the format list with the file's name and folder, and Export Text's options. A format with an options
//! dialog opens it with the chosen file in its `EXPORT_PATH` field; any other is exported at once.

use craft_behavior::Selection;
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, Entry, Gap, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::text::TextField;
use designcraft_engine::cmd::{ExportFormat, export_formats, valid_file_name};
use egui::Ui;
use serde_json::{Value, json};

use super::framework::Form;
use crate::DesignApp;
use crate::app::file_dialogs::Bound;
use crate::dialogs::Dialog;
use crate::export_jobs::{EXPORT_PATH, ExportRequest};

pub(crate) const EXPORT: &str = "export";
pub(crate) const TEXT: &str = "exportText";

pub(crate) const EXPORT_FORM: Form = Form::new(export).width(520.0);
pub(crate) const TEXT_FORM: Form = Form::new(text).width(440.0);

/// Text formats: id, label, extension, and whether the encoding can be chosen.
const TEXT_FORMATS: &[(&str, &str, &str, bool)] = &[
    ("txt", "Text Only", "txt", true),
    ("rtf", "Rich Text Format", "rtf", false),
    ("tagged", "Tagged Text", "txt", true),
    ("docx", "Word Processor (DOCX)", "docx", false),
];
const ENCODINGS: &[(&str, &str)] = &[("utf8", "UTF-8"), ("utf16", "UTF-16"), ("windows1252", "Windows 1252")];

fn chosen(d: &Dialog) -> Option<&'static ExportFormat> {
    export_formats().find(|f| f.id == d.s("format"))
}

/// The export formats as the list's source: one that can't be exported now is disabled.
struct Formats {
    rows: Vec<(&'static ExportFormat, Option<&'static str>)>,
}

impl craft_behavior::DisplayOrder<&'static str> for Formats {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn key(&self, at: usize) -> &'static str {
        self.rows.get(at).map_or("", |(f, _)| f.id)
    }
    fn index_of(&self, key: &&'static str) -> Option<usize> {
        self.rows.iter().position(|(f, _)| f.id == *key)
    }
    fn enabled(&self, at: usize) -> bool {
        self.rows.get(at).is_some_and(|(_, reason)| reason.is_none())
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.rows.get(at).map(|(f, _)| std::borrow::Cow::Borrowed(f.label))
    }
}

impl craft_behavior::ItemSource<&'static str> for Formats {}

/// Opens File › Export on the format exported last, or the first that can be exported.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    let title = app.session.active().ok_or("no document open")?.doc.title.clone();
    let usable = |f: &&ExportFormat| f.unavailable(&app.session).is_none();
    let last = export_formats().find(|f| f.id == app.ui.export_format).filter(usable);
    let format = last.or_else(|| export_formats().find(usable)).ok_or("no format can be exported")?;
    let typed = app.export_file_name("").map_or(title, |name| name.trim_end_matches('.').to_owned());
    let folder = app.export_folder();
    app.ui.dialog = Some(Dialog::new(EXPORT, json!({"format": format.id, "name": typed, "folder": folder})));
    Ok(Value::Null)
}

/// Why `name` can't be a file's name, in English.
fn name_problem(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        Some("Type a name")
    } else if name.contains(['/', '\\']) {
        Some("The name can't contain / or \\")
    } else if name.chars().any(|c| c.is_control() || r#":*?"<>|"#.contains(c)) {
        Some(r#"The name can't contain : * ? " < > or |"#)
    } else if valid_file_name(name) != name.trim_end_matches(['.', ' ']) {
        Some("Windows keeps this name for a device")
    } else {
        None
    }
}

/// `name` as a file of `format`: an extension of another export format is replaced, a missing one added. A dot that
/// starts no known extension belongs to the name.
fn with_extension(name: &str, format: &ExportFormat) -> String {
    let name = name.trim();
    let known = |e: &str| export_formats().any(|f| f.extensions.contains(&e.to_lowercase().as_str()));
    let (stem, own) = match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() && format.extensions.contains(&e.to_lowercase().as_str()) => return format!("{stem}.{e}"),
        Some((stem, e)) if !stem.is_empty() && known(e) => (stem, true),
        _ => (name, false),
    };
    let stem = if own { stem } else { name };
    match format.extensions.first() {
        Some(e) => format!("{stem}.{e}"),
        None => stem.to_owned(),
    }
}

/// The name the dialog exports under: the document's while Use Document Name is on.
fn shown_name(app: &DesignApp, d: &Dialog) -> String {
    let stem = if app.ui.export_use_doc_name { app.session.active().map_or_else(String::new, |st| st.doc.title.clone()) } else { d.s("name") };
    match chosen(d).filter(|_| app.ui.export_use_doc_name) {
        // A title may be no file's name.
        Some(format) => with_extension(&valid_file_name(&stem), format),
        None => stem,
    }
}

fn export(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let formats = Formats { rows: export_formats().map(|f| (f, f.unavailable(&app.session))).collect() };
    let mut accepted = false;
    Stack::new().id_salt("export_form").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        let now = chosen(d).map_or("", |f| f.id);
        let mut selection = Selection::single(now);
        let out = List::<&'static str>::new(tr("Format"))
            .id_salt("export_formats")
            .select(SelectMode::Single)
            .arrows_select(true)
            .type_ahead(true)
            .natural_height(true)
            .sizing(Sizing::FillWidth)
            .header(false)
            .selection(Bind::bound(&mut selection))
            .show_items(ui, &formats, &mut |key, icx| {
                let Some((format, reason)) = formats.rows.iter().find(|(f, _)| f.id == *key) else { return ListRow::spacer() };
                let extension = format.extensions.first().map_or_else(|| tr("folder"), |e| format!(".{e}"));
                let row = ListRow::new(tr(format.label)).trailing(extension).state(icx.row.clone());
                match reason {
                    // The source keeps the row from being picked; the row itself has to say so to a screen reader.
                    Some(reason) => {
                        let reason = tr(reason);
                        row.enabled(false).description(reason.clone()).below(Text::new(reason).shade(Shade::Muted), |_| {})
                    }
                    None => row,
                }
            });
        if let Some(id) = selection.items.first().filter(|id| **id != now) {
            d.fields.insert("format".into(), json!(id));
        }
        accepted = out.events.iter().any(|event| matches!(event, CollectionEvent::Activate(_)));

        let fixed = app.ui.export_use_doc_name;
        let mut name = shown_name(app, d);
        let before = name.clone();
        let field = TextField::new(tr("Name"), Bind::given(name.clone())).id_salt("export_name").limit(None::<usize>).enabled(!fixed).show(ui);
        for event in field.events {
            event.apply(&mut name);
        }
        if !fixed && name != before {
            d.fields.insert("name".into(), json!(name));
        }
        // The announcement comes with OK; here the reason stands beside the field while it is typed.
        if let Some(problem) = name_problem(&name) {
            Text::new(tr(problem)).tone(Tone::Bad).show(ui);
        }
        let mut on = fixed;
        let check = Checkbox::new(Bind::given(on)).label(tr("Use Document Name as Output Filename")).id_salt("export_use_doc_name").show(ui);
        for event in check.events {
            event.apply(&mut on);
        }
        app.ui.export_use_doc_name = on;

        // A browser download has no folder.
        if app.services.download.is_none() {
            Row::new().id_salt("export_folder_row").show(ui, |ui, _| {
                let mut folder = d.s("folder");
                let field = TextField::new(tr("Folder"), Bind::given(folder.clone())).id_salt("export_folder").limit(None::<usize>).show(ui);
                for event in field.events {
                    event.apply(&mut folder);
                }
                d.fields.insert("folder".into(), json!(folder));
                if Button::new(tr("Choose…")).id_salt("export_choose_folder").show(ui).clicked() {
                    choose_folder(app, &folder);
                }
            });
        }
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(tr(&status)).tone(Tone::Bad).show(ui);
        }
    });
    accepted.then_some(true)
}

fn choose_folder(app: &mut DesignApp, from: &str) {
    let start = Some(std::path::PathBuf::from(from)).filter(|f| designcraft_engine::io::is_write_dir(f).unwrap_or(false));
    let asked = app.ask_folder_at("Export", Bound::Document, start, |app, folder| {
        if let Some(d) = app.ui.dialog.as_mut().filter(|d| d.id == EXPORT) {
            d.fields.insert("folder".into(), json!(folder));
        }
        Ok(Value::Null)
    });
    if let Err(e) = asked {
        app.status(e);
    }
}

/// The accept button: with a dialog to follow it says so.
pub(crate) fn accept_label(d: &Dialog) -> &'static str {
    if chosen(d).is_some_and(|f| options_of(f.id).is_some()) { "Next…" } else { "Export" }
}

/// What opens the options dialog of a format, for the formats that have one.
fn options_of(format: &str) -> Option<fn(&mut DesignApp)> {
    Some(match format {
        "pdf" => super::open_pdf_export,
        "epub" => super::open_epub_export,
        "idml" => super::open_idml_export,
        "jpeg" => |app| open_images(app, "jpeg"),
        "png" => |app| open_images(app, "png"),
        "tiff" => |app| open_images(app, "tiff"),
        "text" => |app| {
            let _ = open_text(app);
        },
        _ => return None,
    })
}

fn open_images(app: &mut DesignApp, format: &str) {
    super::open_image_export(app);
    if let Some(d) = app.ui.dialog.as_mut() {
        d.fields.insert("format".into(), json!(format));
    }
}

/// Keeps the dialog open and says why.
fn refuse(app: &mut DesignApp, d: &Dialog, why: &str) -> Result<Value, String> {
    let mut d = d.clone();
    d.fields.insert("status".into(), json!(why));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    Err(crate::i18n::tr(&app.ui.language, why).to_string())
}

pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    if d.id == TEXT {
        return confirm_text(app, d);
    }
    let Some(format) = chosen(d) else { return refuse(app, d, "Choose a format") };
    if let Some(reason) = format.unavailable(&app.session) {
        return refuse(app, d, reason);
    }
    let name = shown_name(app, d);
    if let Some(problem) = name_problem(&name) {
        return refuse(app, d, problem);
    }
    let name = with_extension(&name, format);
    let path = if app.services.download.is_some() {
        name
    } else {
        let folder = std::path::PathBuf::from(d.s("folder"));
        // The app's own folder, which a short path would start from, is nothing the user sees.
        if !folder.is_absolute() {
            return refuse(app, d, "Type the whole path of the folder");
        }
        match designcraft_engine::io::is_write_dir(&folder) {
            Ok(true) => {}
            Ok(false) => return refuse(app, d, "The folder doesn't exist"),
            Err(e) => return refuse(app, d, &e),
        }
        folder.join(name).to_string_lossy().into_owned()
    };
    app.ui.export_format = format.id.to_owned();
    match options_of(format.id) {
        Some(open) => {
            open(app);
            if let Some(options) = app.ui.dialog.as_mut() {
                options.fields.insert(EXPORT_PATH.into(), json!(path));
            }
            Ok(Value::Null)
        }
        None => {
            let request = ExportRequest {
                command: format.command,
                params: Value::Object(format.params(Default::default())),
                extension: format.extensions.first().copied().unwrap_or(""),
                dialog: None,
                files: None,
                done: None,
            };
            app.export_to(request, path)
        }
    }
}

/// Opens Export Text's options for the story being edited or of the selected frame.
pub(crate) fn open_text(app: &mut DesignApp) -> Result<Value, String> {
    let selected = app.session.has_selected_text();
    app.ui.dialog = Some(Dialog::new(TEXT, json!({"format": "txt", "encoding": "utf8", "range": if selected { "selection" } else { "all" }})));
    Ok(Value::Null)
}

fn text(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let selected = app.session.has_selected_text();
    let pick = |ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, values: &[(&'static str, &'static str)], enabled: bool| {
        let current = d.s(key);
        let entries: Vec<Entry<String>> = values.iter().map(|(id, label)| Entry::new((*id).to_owned(), tr(label))).collect();
        let out = Select::new(tr(label), Bind::given(current.clone()), &entries).id_salt(("export_text", key.to_owned())).enabled(enabled).show(ui);
        if let Some(next) = out.events.committed().filter(|next| **next != current) {
            d.fields.insert(key.into(), json!(next));
        }
    };
    Stack::new().id_salt("export_text_form").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        let formats: Vec<(&'static str, &'static str)> = TEXT_FORMATS.iter().map(|(id, label, ..)| (*id, *label)).collect();
        pick(ui, d, "format", "Format", &formats, true);
        let encoded = TEXT_FORMATS.iter().any(|(id, _, _, encoded)| *id == d.s("format") && *encoded);
        pick(ui, d, "encoding", "Encoding", ENCODINGS, encoded);
        // The text deselected since the dialog opened.
        if !selected && d.s("range") == "selection" {
            d.fields.insert("range".into(), json!("all"));
        }
        let range = d.s("range");
        let shown = RadioGroup::new(tr("Range"), Bind::given(range.clone())).id_salt("export_text_range").show(ui, |ui, _| {
            Radio::new("all".to_owned()).label(tr("All of Story")).show(ui);
            Radio::new("selection".to_owned()).label(tr("Selected Text")).enabled(selected).show(ui);
        });
        if let Some(next) = shown.output.events.committed().filter(|next| **next != range) {
            d.fields.insert("range".into(), json!(next));
        }
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(tr(&status)).tone(Tone::Bad).show(ui);
        }
    });
    None
}

fn confirm_text(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let Some((id, _, extension, encoded)) = TEXT_FORMATS.iter().find(|(id, ..)| *id == d.s("format")) else {
        return refuse(app, d, "Choose a format");
    };
    let mut params = json!({"format": id, "range": d.s("range")});
    if *encoded {
        params["encoding"] = json!(d.s("encoding"));
    }
    let mut d = d.clone();
    d.fields.remove("status");
    // The Export dialog named a .txt; the format chosen here has the last word.
    if let Some(path) = d.fields.get(EXPORT_PATH).and_then(Value::as_str) {
        let fits = path.to_lowercase().ends_with(".tag") && *id == "tagged";
        if !fits {
            let path = std::path::Path::new(path).with_extension(extension).to_string_lossy().into_owned();
            d.fields.insert(EXPORT_PATH.into(), json!(path));
        }
    }
    app.hand_over_export(ExportRequest { command: "file.exportText", params, extension, dialog: Some(d), files: None, done: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(id: &str) -> &'static ExportFormat {
        export_formats().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn a_name_gets_the_formats_extension() {
        let pdf = format("pdf");
        assert_eq!(with_extension("Report", pdf), "Report.pdf");
        assert_eq!(with_extension("Report.PDF", pdf), "Report.PDF", "it fits as typed");
        assert_eq!(with_extension("Report.idml", pdf), "Report.pdf", "another format's is replaced");
        assert_eq!(with_extension("Report 1.2", pdf), "Report 1.2.pdf", "a dot in the name is no extension");
        assert_eq!(with_extension("photo.jpeg", format("jpeg")), "photo.jpeg");
        for bad in ["", " ", "..", "a/b", "a\\b", "a:b", "a\nb", "con", "NUL.pdf"] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        for good in ["Résumé 1.2 (final)", "Draft no.", "Console"] {
            assert!(name_problem(good).is_none(), "{good:?}");
        }
    }

    /// Export with a format that has no options writes the file named; a name that can't be one keeps the dialog.
    #[test]
    fn the_export_dialog_writes_the_file_it_names() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"title": "Report"})).unwrap();
        let dir = tempfile::tempdir().unwrap();
        app.run("app.export", json!({})).unwrap();
        app.ui.export_use_doc_name = false;
        let set = |app: &mut DesignApp, key: &str, value: Value| {
            app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), value);
        };
        set(&mut app, "folder", json!(dir.path()));
        set(&mut app, "format", json!("xml"));
        set(&mut app, "name", json!("a/b"));
        crate::dialogs::confirm(&mut app).unwrap_err();
        assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(EXPORT), "it stays open");
        set(&mut app, "name", json!("Draft"));
        // There, but only from where the app was started.
        set(&mut app, "folder", json!("."));
        crate::dialogs::confirm(&mut app).unwrap_err();
        set(&mut app, "folder", json!(dir.path()));
        crate::dialogs::confirm(&mut app).unwrap();
        assert!(dir.path().join("Draft.xml").exists() && app.ui.dialog.is_none());

        // The next one starts from that name, folder and format, and opens the options of a format that has them.
        app.run("app.export", json!({})).unwrap();
        let d = app.ui.dialog.clone().unwrap();
        assert_eq!((d.s("name"), d.s("format"), d.s("folder")), ("Draft".into(), "xml".into(), dir.path().to_string_lossy().into_owned()));
        set(&mut app, "format", json!("pdf"));
        crate::dialogs::confirm(&mut app).unwrap();
        let options = app.ui.dialog.as_ref().unwrap();
        assert_eq!(options.s(EXPORT_PATH), dir.path().join("Draft.pdf").to_string_lossy());
        assert!(!dir.path().join("Draft.pdf").exists(), "nothing is written yet");
    }

    /// A format that can't be exported now is disabled in the accessibility tree and gives its reason there; the others
    /// are neither.
    #[test]
    fn a_format_that_cant_be_used_says_so() {
        use crate::dialogs::table_layout_kit as kit;
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT as _, Queryable as _};

        const ROW: &[Role] = &[Role::ListBoxOption, Role::ListItem, Role::Row];
        let mut app = kit::app(1, false);
        open(&mut app).unwrap();
        let h = kit::harness(app);
        let usable = |f: &ExportFormat| f.unavailable(&h.state().session);
        assert!(usable(format("text")).is_some() && usable(format("pdf")).is_none(), "there is one of each kind");
        for format in export_formats() {
            let node = h
                .query_all_by_label(format.label)
                .find(|node| ROW.contains(&node.accesskit_node().role()))
                .unwrap_or_else(|| panic!("no row for {}", format.label));
            let node = node.accesskit_node();
            let reason = usable(format);
            assert_eq!(node.is_disabled(), reason.is_some(), "{}", format.label);
            if let Some(reason) = reason {
                assert!(node.description().is_some_and(|said| said.contains(reason)), "{}: {:?}", format.label, node.description());
            }
        }
    }
}
