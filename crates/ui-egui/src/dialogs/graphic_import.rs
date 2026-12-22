//! Import options of a placed graphic: which pages of a PDF, an .ai file or a layout document, the box a page is cropped
//! to and its paper, with a preview beside them. The same dialog shows another page of placed PDFs (Object › Placed PDF
//! Page), and has the options of the file a graphic is relinked to.

mod general;
mod image;
mod layers;
#[cfg(test)]
pub(crate) mod option_tests;
mod preview;
mod relink;

use super::Dialog;
use super::framework::{Form, body_room, main_window_rect};
use super::placements;
use crate::DesignApp;
use crate::app::import_queue::{JOB, Source};
use crate::i18n::tr;
use craft_behavior::{SelectionChange, keyed};
use craft_ui_widgets::contract::{
    CollectionEvent, Politeness, Props as _, Scroll, Show as _, ShowCollection as _, ShowContainer as _, Sizing, announce,
};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::tabs::{Tab, TabKind, TabStrip};
use designcraft_engine::cmd::{PageListError, parse_page_list};
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) use general::crop_label;
use preview::LeftOut;
pub(crate) use preview::Preview;
pub(crate) use relink::ask_relink;

pub(crate) const ID: &str = "graphicImport";
/// The name scripts opened the dialog by when it served PDFs alone.
pub(crate) const PDF_ALIAS: &str = "pdfImport";

pub(crate) const FORM: Form = Form::new(show).focus_by_draft(first_focus);

/// The least width a dialog needs to set the preview beside the options.
const TWO_PANES: f32 = 560.0;
/// The share of the window's width a dialog may take.
const DIALOG_WIDTH_SHARE: f32 = 0.8;
/// How long after it opened a dialog reads nothing out, in seconds. A window of its own hands its first accessibility tree
/// to the platform without an event for the texts in it, so a screen reader says only what a later tree changes; trees are
/// handed over at most every 0.1 s.
const SILENT: f64 = 0.3;

const SINGLE_PAGE: &str = "Enter a single page number; one page is placed at a time";
const FILE_CHANGED: &str = "The file has changed. Check its options, then choose OK again.";
const SINGLE_ARTBOARD: &str = "Enter a single artboard number; one artboard is placed at a time";

/// What OK does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Places the file.
    Place,
    /// Shows another page of the placed PDFs `ids`.
    ReplacePage,
    /// Relinks a placed graphic to the file.
    Relink,
}

impl Job {
    fn of(d: &Dialog) -> Self {
        if d.b("replace") {
            Self::ReplacePage
        } else if d.fields.get(relink::GRAPHIC).is_some_and(Value::is_object) {
            Self::Relink
        } else {
            Self::Place
        }
    }
}

/// What the dialog knows about its file: the `info` of `import.inspect`, or the fields a script named.
struct Facts {
    format: String,
    pages: usize,
    artboards: bool,
}

impl Facts {
    fn of(d: &Dialog) -> Self {
        let info = d.fields.get("info").filter(|info| info.is_object());
        let format = match info.and_then(|info| info["format"].as_str()) {
            Some(format) => format.to_string(),
            None if d.b("artboards") => "ai".into(),
            None => "pdf".into(),
        };
        let pages = info.and_then(|info| info["pages"].as_u64()).or_else(|| d.n("pages").filter(|n| *n >= 1.0).map(|n| n as u64));
        let artboards = format == "ai" || info.map_or_else(|| d.b("artboards"), |info| info["artboards"] == true);
        Self { format, pages: pages.and_then(|n| usize::try_from(n).ok()).unwrap_or(1).max(1), artboards }
    }

    /// A PDF or an .ai file: its pages have boxes and a paper.
    fn pdf(&self) -> bool {
        matches!(self.format.as_str(), "pdf" | "ai")
    }

    /// A layout document, whose pages keep their own sizes.
    fn document(&self) -> bool {
        matches!(self.format.as_str(), "designcraft" | "idml" | "indd")
    }

    /// A file that can have layers to choose.
    fn layered(&self) -> bool {
        self.pdf() || self.format == "psd"
    }

    fn paged(&self) -> bool {
        self.pdf() || self.document()
    }
}

/// The page number takes the first focus, and OK where there is none: Enter places the file from either. A picture opens
/// on OK though it has a field (Gamma Value), so that typing doesn't change how it is read.
fn first_focus(d: &Dialog) -> Initial {
    if Facts::of(d).paged() { Initial::Field } else { Initial::Default }
}

/// The fields a dialog opens with where nothing else fills them.
pub(super) fn defaults(fields: &Map<String, Value>) -> Value {
    let info = fields.get("info").unwrap_or(&Value::Null);
    let artboards = fields.get("artboards").and_then(Value::as_bool) == Some(true) || info["format"] == "ai";
    let mut defaults = json!({
        "tab": "general",
        "page": "1",
        "pageChoice": "previewed",
        "range": "",
        "crop": default_crop(artboards).name(),
        "transparent": true,
    });
    if let Value::Object(defaults) = &mut defaults {
        image::add_defaults(info, defaults);
        layers::add_defaults(info, defaults);
    }
    defaults
}

/// The crop a file opens with until one was chosen for its format.
fn default_crop(artboards: bool) -> designcraft_doc::PdfCrop {
    if artboards { designcraft_doc::PdfCrop::ContentVisible } else { designcraft_doc::PdfCrop::Crop }
}

/// The import options of `source`, which `import.inspect` described as `info`, to be placed in the document `target`.
pub(crate) fn place_dialog(options: &crate::place_options::PlaceOptions, source: &Source, info: Value, target: Option<u64>) -> Dialog {
    let artboards = info["format"] == "ai";
    let crop = options.last_crop(artboards).unwrap_or_else(|| default_crop(artboards));
    let mut fields = json!({"pages": info["pages"], "artboards": artboards, "crop": crop.name(), "target": target, "info": info});
    match source {
        Source::Path(path) => fields["path"] = json!(path),
        Source::Bytes { name, .. } => fields["name"] = json!(name),
    }
    let mut d = Dialog::new(ID, fields);
    note_opened(&mut d);
    d
}

/// The draft fields that hold choices, but for the layers, which are compared one by one.
const CHOICES: [&str; 12] = [
    "page",
    "pageChoice",
    "range",
    "crop",
    "transparent",
    "updateLayers",
    "clip",
    "alpha",
    "pngTransparency",
    "pngBackground",
    "pngGammaOn",
    "pngGamma",
];
/// The draft field with the choices the dialog opened on.
const OPENED: &str = "opened";

/// Notes in `d` the choices it opens on.
fn note_opened(d: &mut Dialog) {
    let held = CHOICES.into_iter().chain(["layers"]).filter_map(|key| Some((key.to_string(), d.fields.get(key)?.clone())));
    let opened: Map<String, Value> = held.collect();
    d.fields.insert(OPENED.into(), Value::Object(opened));
}

/// Has `d` show its file as `info` describes it now: opened anew, with what was changed in it since it opened. A file of
/// another format takes none of that.
fn reopen(app: &mut DesignApp, d: &mut Dialog, source: &Source, info: Value) {
    let same_format = d.fields.get("info").is_some_and(|shown| shown["format"] == info["format"]);
    let same_channels = d.fields.get("info").is_some_and(|shown| ["alphaChannels", "transparency"].iter().all(|key| shown[*key] == info[*key]));
    let opened = d.fields.get(OPENED).cloned().unwrap_or_default();
    let changed_layers = layers::changed(d);
    let fresh = match Job::of(d) {
        Job::Relink => {
            let graphic = d.fields.get(relink::GRAPHIC).cloned().unwrap_or_default();
            let target = d.fields.get("target").and_then(Value::as_u64);
            target.and_then(|target| relink::fresh(app, target, &graphic, source, info.clone()))
        }
        _ => Some(place_dialog(&app.ui.place_options, source, info.clone(), None)),
    };
    d.fields.insert("info".into(), info);
    d.layer_comps = None;
    // There is no such graphic any more, or nothing to choose: OK says so.
    let Some(mut fresh) = fresh else { return };
    if let Some(opened) = fresh.fields.remove(OPENED) {
        d.fields.insert(OPENED.into(), opened);
    }
    if same_format {
        layers::put_back(&changed_layers, &mut fresh.fields);
    }
    for key in CHOICES.into_iter().chain(["layers"]) {
        // A channel is known by its place among the file's.
        let kept = same_format && key != "layers" && (key != "alpha" || same_channels) && d.fields.get(key) != opened.get(key);
        if kept {
            continue;
        }
        match fresh.fields.remove(key) {
            Some(value) => d.fields.insert(key.into(), value),
            None => d.fields.remove(key),
        };
    }
}

/// The dialog a script opened over `fields`. A `path` that can be read is asked about as a chosen file is.
pub(crate) fn scripted_dialog(app: &mut DesignApp, fields: Value) -> Dialog {
    let Value::Object(mut fields) = fields else { return Dialog::new(ID, json!({})) };
    fields.remove(JOB);
    if fields.get(relink::GRAPHIC).is_some_and(Value::is_object) {
        return relink::scripted(app, &fields).unwrap_or_else(|| numbered(app, fields));
    }
    if fields.get("replace").and_then(Value::as_bool) != Some(true)
        && let Some(path) = fields.get("path").and_then(Value::as_str).map(str::to_string)
        && app.ask_scripted(&path, &fields)
        && let Some(d) = app.ui.dialog.take()
    {
        return d;
    }
    numbered(app, fields)
}

/// The dialog over `fields`, with a number of its own: no other dialog's preview, with the file that holds, is taken for
/// its own.
fn numbered(app: &mut DesignApp, mut fields: Map<String, Value>) -> Dialog {
    fields.insert(JOB.into(), json!(app.imports.next_job()));
    Dialog::new(ID, Value::Object(fields))
}

/// Object › Placed PDF Page: the page and crop of the placed PDFs selected. The pages on offer are those that every one
/// of them has.
pub(crate) fn placed_page_dialog(app: &mut DesignApp) -> Result<Dialog, String> {
    let info = app.session.execute("object.pdfPageInfo", &json!({})).map_err(|e| e.to_string())?;
    let mut fields = placements::fields(app);
    let ids: Vec<Value> = fields.get("ids").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut pages = info["pages"].as_u64().unwrap_or(1);
    for id in &ids {
        match app.session.execute("object.pdfPageInfo", &json!({"id": id})) {
            Ok(other) => pages = pages.min(other["pages"].as_u64().unwrap_or(1)),
            // The rest of the selection keeps what it shows.
            Err(e) if e.to_string().ends_with("not a placed PDF") => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let job = app.imports.next_job();
    let shown = info["id"].as_u64().and_then(|id| {
        let doc = &app.session.active()?.doc;
        let asset = doc.assets.get(&doc.item(designcraft_doc::ItemId(id))?.graphic()?.asset)?;
        Some(Source::Bytes { name: asset.name.clone(), bytes: asset.data.load().ok()? })
    });
    app.import_preview = Some(Preview::new(job, shown));
    let page = info["page"].as_u64().unwrap_or(1).to_string();
    let own = [
        ("replace", json!(true)),
        ("page", json!(page)),
        ("pages", json!(pages)),
        ("crop", info["crop"].clone()),
        ("artboards", info["artboards"].clone()),
        (JOB, json!(job)),
    ];
    fields.extend(own.map(|(key, value)| (key.to_string(), value)));
    Ok(Dialog::new(ID, Value::Object(fields)))
}

/// Frees the preview, with its copy of the file, once its dialog is gone.
pub(super) fn release_preview(app: &mut DesignApp) {
    let shown = app.ui.dialog.as_ref().filter(|d| d.id == ID).map(job);
    if app.import_preview.as_ref().is_some_and(|preview| Some(preview.job) != shown) {
        app.import_preview = None;
    }
}

fn job(d: &Dialog) -> u64 {
    d.fields.get(JOB).and_then(Value::as_u64).unwrap_or(0)
}

/// The dialog's title, an i18n key.
pub(super) fn title(d: &Dialog) -> &'static str {
    let facts = Facts::of(d);
    match (Job::of(d), facts.format.as_str()) {
        (Job::ReplacePage, _) if facts.artboards => "Placed Artboard",
        (Job::ReplacePage, _) => "Placed PDF Page",
        (_, "ai") => "Artwork Import Options",
        (_, "psd") => "PSD Import Options",
        (_, "tiff") => "TIFF Import Options",
        (_, "jpeg") => "JPEG Import Options",
        (_, "png") => "PNG Import Options",
        _ if facts.document() => "Document Import Options",
        _ => "PDF Import Options",
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The pages chosen

/// Why OK can't take the choices as they stand.
pub(super) enum Problem {
    /// The page number names several pages, or none.
    Single {
        artboards: bool,
    },
    List(PageListError, bool),
    /// A field of another tab holds what it can't take. An i18n key.
    Field(&'static str),
}

impl Problem {
    /// The reason in the language `lang`.
    pub(super) fn text(&self, lang: &str) -> String {
        match self {
            Self::Single { artboards } => tr(lang, if *artboards { SINGLE_ARTBOARD } else { SINGLE_PAGE }).to_string(),
            Self::List(e, artboards) => {
                let (key, values) = e.text(*artboards);
                values.iter().fold(tr(lang, key).to_string(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
            }
            Self::Field(reason) => tr(lang, reason).to_string(),
        }
    }
}

/// The page the number field names, 0-based; a blank field is page 1.
fn previewed_page(d: &Dialog, facts: &Facts) -> Result<u32, Problem> {
    let page = d.s("page");
    let page = page.trim();
    if page.is_empty() || d.fields.get("page").is_none_or(Value::is_null) {
        return Ok(0);
    }
    if page.eq_ignore_ascii_case("all") {
        return Err(Problem::Single { artboards: facts.artboards });
    }
    let list = parse_page_list(page, facts.pages).map_err(|e| Problem::List(e, facts.artboards))?;
    match list.as_slice() {
        [page] => Ok(*page),
        _ => Err(Problem::Single { artboards: facts.artboards }),
    }
}

/// Which pages OK takes, `pageChoice`. A graphic that is placed already shows one: the page in the preview.
fn page_choice(d: &Dialog) -> String {
    if Job::of(d) == Job::Place { d.s("pageChoice") } else { "previewed".into() }
}

/// How many pages OK places.
fn chosen(d: &Dialog, facts: &Facts) -> Result<usize, Problem> {
    if !facts.paged() {
        return Ok(1);
    }
    let list = match page_choice(d).as_str() {
        "all" => "all".to_string(),
        "range" => d.s("range"),
        _ => return previewed_page(d, facts).map(|_| 1),
    };
    parse_page_list(&list, facts.pages).map(|pages| pages.len()).map_err(|e| Problem::List(e, facts.artboards))
}

/// Why OK can't take the choices as they stand, whichever tab they are on.
pub(super) fn problem(d: &Dialog) -> Option<Problem> {
    chosen(d, &Facts::of(d)).err().or_else(|| image::problem(d))
}

/// The `import` parameter of the choices: only the keys the file's format takes, and null for a file without options.
fn import_param(d: &Dialog, facts: &Facts) -> Value {
    if d.fields.get("info").is_some_and(|info| info["options"] == false) {
        return Value::Null;
    }
    let mut import = Map::new();
    if facts.paged() {
        let pages = match page_choice(d).as_str() {
            "all" => json!("all"),
            "range" => json!(d.s("range").trim()),
            _ => json!(previewed_page(d, facts).unwrap_or(0).saturating_add(1)),
        };
        import.insert("pages".into(), pages);
    }
    if facts.pdf() {
        if let Some(crop) = crop(d) {
            import.insert("crop".into(), json!(crop.name()));
        }
        import.insert("transparentBackground".into(), json!(d.b("transparent")));
    }
    image::add_params(d, &mut import);
    layers::add_params(d, &mut import);
    Value::Object(import)
}

fn crop(d: &Dialog) -> Option<designcraft_doc::PdfCrop> {
    designcraft_doc::PdfCrop::from_name(&d.s("crop"))
}

// ---------------------------------------------------------------------------------------------------------------------
// OK

/// Keeps the dialog open with why it can't be accepted.
pub(super) fn keep(app: &mut DesignApp, mut d: Dialog, reason: String) -> Result<Value, String> {
    d.fields.insert("status".into(), json!(reason));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    Err(reason)
}

/// Looks at the file `d` is about once more before OK. The error is why OK can't go on: the file can't be read, or it isn't
/// the one the choices were made for, and `d` then shows the file as it is now.
fn read_again(app: &mut DesignApp, d: &mut Dialog, source: &Source) -> Result<(), String> {
    if !matches!(source, Source::Path(_)) {
        return Ok(());
    }
    let info = app.inspect_again(d, source)?;
    if d.fields.get("info").filter(|shown| shown.is_object()).is_none_or(|shown| *shown == info) {
        d.fields.insert("info".into(), info);
        d.layer_comps = None;
        return Ok(());
    }
    reopen(app, d, source, info);
    let mut preview = Preview::new(job(d), Some(source.clone()));
    if let Some(shown) = app.import_preview.as_ref().filter(|shown| shown.job == preview.job) {
        (preview.opened_at, preview.said_file, preview.said_page) = (shown.opened_at, shown.said_file, shown.said_page);
    }
    app.import_preview = Some(preview);
    Err(FILE_CHANGED.into())
}

/// The dialog's OK.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    match Job::of(&d) {
        Job::Place => confirm_place(app, d),
        Job::ReplacePage => confirm_page(app, d),
        Job::Relink => relink::confirm(app, d),
    }
}

/// Places the pages chosen. The pages are checked against the file as it is now, before its document is made active:
/// that would empty another document's place cursor.
fn confirm_place(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let source = app.import_source(&d).unwrap_or_else(|| Source::Path(d.s("path")));
    if let Err(e) = read_again(app, &mut d, &source) {
        return keep(app, d, e);
    }
    let facts = Facts::of(&d);
    let pages = match (chosen(&d, &facts), image::problem(&d)) {
        (Ok(pages), None) => pages,
        (Err(problem), _) | (_, Some(problem)) => return keep(app, d, problem.text("en")),
    };
    match app.place_asked(&d, json!({"import": import_param(&d, &facts)}), pages) {
        Ok(placed) => {
            if let Some(crop) = crop(&d).filter(|_| facts.pdf()) {
                app.ui.place_options.remember_crop(facts.format == "ai", crop);
            }
            app.go_on(placed)
        }
        Err(e) => app.go_on_without(e),
    }
}

/// Shows the page in the placements and document the dialog was opened for, not whatever is selected or active now.
fn confirm_page(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let page = match previewed_page(&d, &Facts::of(&d)) {
        Ok(page) => page.saturating_add(1),
        Err(problem) => return keep(app, d, problem.text("en")),
    };
    let mut params = json!({"page": page, "crop": crop(&d).map(designcraft_doc::PdfCrop::name)});
    if let Some(ids) = d.fields.get("ids").filter(|v| v.is_array()) {
        params["ids"] = ids.clone();
    }
    let shown = placements::activate(app, &d).and_then(|()| app.run("object.pdfPage", params));
    match shown {
        Ok(shown) => {
            // A page that lacks the box to crop to.
            let warnings: Vec<&str> = shown["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if !warnings.is_empty() {
                let said = warnings.iter().map(|warning| tr(&app.ui.language, warning)).collect::<Vec<_>>().join(" ");
                app.status_announced(said);
            }
            Ok(shown)
        }
        Err(e) => keep(app, d, e),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The form

pub(super) fn line(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).sizing(Sizing::FillWidth).show(ui);
}

/// The draft fields that hold the choices.
const ANSWERS: [&str; 11] =
    ["page", "pageChoice", "range", "crop", "clip", "alpha", "pngTransparency", "pngBackground", "pngGammaOn", "pngGamma", "layers"];

/// The tabs the file has something in: their ids and captions.
fn tabs(d: &Dialog, facts: &Facts) -> Vec<(&'static str, &'static str)> {
    let mut tabs = Vec::new();
    if facts.paged() {
        tabs.push(("general", "General"));
    }
    if image::shown(d) {
        tabs.push(("image", "Image"));
    }
    if layers::shown(d) {
        tabs.push(("layers", "Layers"));
    }
    tabs
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let facts = Facts::of(d);
    let lang = app.ui.language.clone();
    let own = job(d);
    let mut preview = app.import_preview.take().filter(|preview| preview.job == own).unwrap_or_else(|| Preview::new(own, None));
    let answers = |d: &Dialog| ANSWERS.map(|key| d.s(key));
    let before = answers(d);
    let narrow = main_window_rect(ui.ctx()).width() * DIALOG_WIDTH_SHARE < TWO_PANES;
    Stack::new().id_salt("graphic_import").fill_width().scroll(Scroll::vertical()).room_height(body_room(ui)).show(ui, |ui, _| {
        let name = if d.fields.contains_key("path") { d.s("path") } else { d.s("name") };
        if !name.is_empty() {
            line(ui, &name);
        }
        if narrow {
            preview.show(app, ui, d, &facts);
            let left = preview.left_out(app);
            options(app, ui, d, &facts, &left);
        } else {
            Row::new().id_salt("graphic_import_panes").show(ui, |ui, _| {
                Stack::new().id_salt("graphic_import_preview_pane").show(ui, |ui, _| preview.show(app, ui, d, &facts));
                let left = preview.left_out(app);
                Stack::new().id_salt("graphic_import_options_pane").show(ui, |ui, _| options(app, ui, d, &facts, &left));
            });
        }
        let problem = problem(d);
        if let Some(problem) = &problem {
            line(ui, &problem.text(&lang));
        }
        // A refused OK keeps its reason in English; the line above says it already while the pages are at fault.
        let status = d.s("status");
        if !status.is_empty() && problem.is_none_or(|problem| problem.text("en") != status) {
            line(ui, tr(&lang, &status));
        }
        let note = note(d, &preview, &lang);
        if !note.is_empty() {
            line(ui, &note);
        }
    });
    if answers(d) != before {
        // The refusal was about what is changed.
        d.fields.remove("status");
    }
    let left = preview.left_out(app);
    if is_heard(ui, d, &facts, &mut preview) {
        announce_file(app, ui, d, &mut preview);
        announce_status(ui, d, &lang);
        announce_changes(ui, d, &facts, &lang, &mut preview, &left);
    }
    app.import_preview = Some(preview);
    None
}

/// What to know of the choices before OK: why the clipping path chosen can't be made, else what they mean together. Empty
/// when they speak for themselves.
fn note(d: &Dialog, preview: &Preview, lang: &str) -> String {
    match image::clip(d).and_then(|clip| preview.clip_problem(clip)) {
        Some(reason) => tr(lang, "No clipping path: {reason}").replace("{reason}", tr(lang, reason)),
        None => image::note(d).map_or_else(String::new, |note| tr(lang, note).to_string()),
    }
}

/// Whether a screen reader hears what is announced now ([`SILENT`]). A measuring run of the body says nothing, so what
/// there is to say waits for the run that is shown. What changes in the silence is said after it, as it then stands: the
/// `said_` fields of `preview` change only with what is read out, but for the page the dialog opens on.
fn is_heard(ui: &Ui, d: &Dialog, facts: &Facts, preview: &mut Preview) -> bool {
    if preview.opened_at.is_none() && preview.said_page.is_none() {
        // The field the focus lands on says this page. A measuring run is the first to see it.
        preview.said_page = page_turned_to(d, facts);
    }
    if ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        return false;
    }
    let now = ui.input(|input| input.time);
    let silent = SILENT - (now - *preview.opened_at.get_or_insert(now));
    if silent > 0.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(silent));
    }
    silent <= 0.0
}

/// Reads out which file the dialog is about, once: the focus lands on a control that doesn't name it.
fn announce_file(app: &DesignApp, ui: &Ui, d: &Dialog, preview: &mut Preview) {
    if std::mem::replace(&mut preview.said_file, true) {
        return;
    }
    let name = if d.fields.contains_key("path") { Source::Path(d.s("path")).name() } else { d.s("name") };
    if name.is_empty() {
        return;
    }
    let text = match app.import_turn(d) {
        Some((turn, count)) => tr(&app.ui.language, "{name}, {n} of {count}")
            .replace("{n}", &turn.to_string())
            .replace("{count}", &count.to_string())
            .replace("{name}", &name),
        None => name,
    };
    announce(ui.ctx(), text, Politeness::Polite);
}

/// Reads out a new status line: why OK was refused.
fn announce_status(ui: &Ui, d: &mut Dialog, lang: &str) {
    let status = d.s("status");
    if std::mem::take(&mut d.announce_status) && !status.is_empty() {
        announce(ui.ctx(), tr(lang, &status).to_string(), Politeness::Polite);
    }
}

/// The page in the preview, 0-based; `None` for a file without pages to choose, and while the number names none.
fn page_turned_to(d: &Dialog, facts: &Facts) -> Option<u32> {
    previewed_page(d, facts).ok().filter(|_| facts.paged())
}

/// Reads out the page turned to, a new reason why OK is off, a new note on the choices and what the Layers tab, while it is
/// open, says of its list.
fn announce_changes(ui: &Ui, d: &Dialog, facts: &Facts, lang: &str, preview: &mut Preview, left: &LeftOut) {
    let reason = problem(d).map(|problem| problem.text(lang)).unwrap_or_default();
    if preview.said_reason != reason {
        if !reason.is_empty() {
            announce(ui.ctx(), reason.clone(), Politeness::Polite);
        }
        preview.said_reason = reason;
    }
    let note = note(d, preview, lang);
    if preview.said_note != note {
        if !note.is_empty() {
            announce(ui.ctx(), note.clone(), Politeness::Polite);
        }
        preview.said_note = note;
    }
    if current_tab(d, &tabs(d, facts)) == Some("layers") {
        let said = layers::said(d, left, lang);
        if preview.said_layers != said {
            if !said.is_empty() {
                announce(ui.ctx(), said.clone(), Politeness::Polite);
            }
            preview.said_layers = said;
        }
    }
    let Some(page) = page_turned_to(d, facts) else { return };
    if preview.said_page.replace(page).is_some_and(|said| said != page) {
        let text = tr(lang, if facts.artboards { "Artboard {n} of {count}" } else { "Page {n} of {count}" });
        let text = text.replace("{n}", &page.saturating_add(1).to_string()).replace("{count}", &facts.pages.to_string());
        announce(ui.ctx(), text, Politeness::Polite);
    }
}

/// The tab of `tabs` that shows: the one the draft names, else the first.
fn current_tab(d: &Dialog, tabs: &[(&'static str, &'static str)]) -> Option<&'static str> {
    let named = d.s("tab");
    tabs.iter().map(|(id, _)| *id).find(|id| *id == named).or_else(|| tabs.first().map(|(id, _)| *id))
}

/// The tab strip, when the file has more than one, over the options of the current tab. `left`: what the preview leaves out.
fn options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, facts: &Facts, left: &LeftOut) {
    let lang = app.ui.language.clone();
    let tabs = tabs(d, facts);
    let Some(shown) = current_tab(d, &tabs) else { return };
    if tabs.len() > 1 {
        let ids: Vec<&'static str> = tabs.iter().map(|(id, _)| *id).collect();
        let source = keyed(&ids, |id: &&'static str| *id);
        let strip = TabStrip::new(tr(&lang, title(d)).to_string()).kind(TabKind::Text).shown(shown).natural_height(true).show_items(
            ui,
            &source,
            &mut |id, _| Tab::new(tr(&lang, tabs.iter().find(|(held, _)| held == id).map_or("", |(_, label)| *label)).to_string()),
        );
        for event in strip.response.events {
            if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
                && let Some(key) = keys.last()
            {
                d.fields.insert("tab".into(), json!(key));
            }
        }
    }
    match shown {
        "image" => image::show(app, ui, d),
        "layers" => {
            let notes = layers::notes(d, left, &lang);
            layers::show(app, ui, d, &notes);
        }
        _ => general::show(ui, d, facts, &lang),
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::{Key, Modifiers, accesskit::Role};
    use egui_kittest::kittest::Queryable;

    const BUTTON: &[Role] = &[Role::Button];

    /// The page number has the first focus and the arrow keys step it; typing a range chooses it, one the file can't
    /// give turns OK off and says why, Enter leaves the dialog open then, and a corrected one turns OK on; Escape cancels.
    #[test]
    fn the_keyboard_steps_the_page_and_a_bad_range_turns_ok_off() {
        let mut app = kit::app(1, false);
        app.ui.dialog = Some(Dialog::new(PDF_ALIAS, json!({"path": "/tmp/a.pdf", "pages": 3, "page": "1", "crop": "crop"})));
        let mut h = kit::harness(app);
        let _ = h.get_by_role_and_label(Role::Dialog, "PDF Import Options");
        kit::key(&mut h, Key::ArrowUp, Modifiers::NONE);
        assert_eq!(kit::draft(&h).s("page"), "2");
        kit::key(&mut h, Key::ArrowDown, Modifiers::NONE);
        assert_eq!(kit::draft(&h).s("page"), "1");
        kit::pick(&mut h, "Crop to:", "Trim");
        assert_eq!(kit::draft(&h).s("crop"), "trim");

        kit::type_into(&mut h, "Range", 0, "2-4");
        assert_eq!(kit::draft(&h).s("pageChoice"), "range");
        assert!(kit::disabled(&h, BUTTON, "OK", 0));
        let reason = "Page 4 does not exist; the file has 3 pages.";
        assert!(h.query_all_by_label(reason).next().is_some());
        kit::key(&mut h, Key::Enter, Modifiers::NONE);
        assert_eq!(kit::draft(&h).id, ID, "the dialog stays");
        kit::type_into(&mut h, "Range", 0, "3, 1 \u{2013} 2");
        assert!(!kit::disabled(&h, BUTTON, "OK", 0));
        assert!(problem(kit::draft(&h)).is_none());

        kit::key(&mut h, Key::Escape, Modifiers::NONE);
        assert!(h.state().ui.dialog.is_none(), "Escape cancels");
    }
}
