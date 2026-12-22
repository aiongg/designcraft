//! Shows the dialog: craft-libs' Save PDF pattern over the draft's fields, and this app's own rows in it (`Host`).
//!
//! A pass reads the pattern's settings from the fields, shows them, and writes what changed back. The app's rows edit
//! the fields themselves. What the rows need from the engine is read once per pass ([`Facts`]), and what depends on the
//! whole draft once per change of it ([`Report`]).

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use craft_i18n::{WordRows, WordSet as _};
use craft_pdf::settings::{ColorMode, DOCUMENT_CMYK, PdfPreset, PdfSettings, ProfileCatalog, ProfileKind, Standard};
use craft_theme::variant::Tone;
use craft_ui_panels::sections::{HeaderStrength, Section};
use craft_ui_patterns::patterns::form_dialogs::{
    PasswordSwitches, PdfExportDialog, PdfExportHost, PdfExportPart, PdfExportWords, PdfHostChoice, PdfHostDifference, PdfSection,
};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{
    Bind, Entry, Politeness, Props, Show as _, ShowContainer as _, Sizing, TooltipSpec, announce, clicked,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::{Direction, Label, WordsOverride, with_env};
use craft_ui_widgets::text::TextField;
use designcraft_color::cms;
use designcraft_doc::page_range::PageNumbering;
use designcraft_engine::cmd::{PdfState, Unavailable, pdf_unavailable};
use egui::Ui;
use serde_json::{Value, json};

use super::model::{self, MERGE_OFF, PASSWORD_SWITCHES};
use super::{FLATTEN_NOTE, ID, MERGE_LIFTED, MERGE_NOTE};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::export_forms::marks_and_bleeds_group;
use crate::dialogs::find_forms::picker;
use crate::flattener_choice;
use crate::i18n::tr;

/// The ids the `section` field takes, in the order of [`PdfSection::ALL`].
const SECTIONS: [&str; PdfSection::ALL.len()] = ["general", "compression", "marks", "output", "advanced", "security", "summary"];

/// The rows of the shared dialog this app doesn't offer: the writer has none of them.
const NOT_OFFERED: [&str; 5] = ["preserveEditing", "advanced.outlineText", "advanced.overprint", "output.trapped", "longPagesInPoints"];

/// The words of the shared dialog that name something else here, by their id.
const WORDS: [(&str, &str); 7] = [
    ("pdfExportDialog.title", "Export PDF"),
    ("pdfExportDialog.save", "Export"),
    ("pdfExportDialog.viewAfterSaving", "View PDF after Exporting"),
    ("pdfExportDialog.createLayers", "Create PDF Layers"),
    ("pdfExportDialog.includeNonPrinting", "Non-Printing Objects"),
    ("pdfExportDialog.documentProfile", "Working CMYK"),
    ("pdfExportDialog.cmykInEffect", "Destination or working CMYK"),
];

const VIEWS: [(&str, &str); 4] = [("", "Default"), ("fitPage", "Fit Page"), ("fitWidth", "Fit Width"), ("actual", "Actual Size")];
const LAYOUTS: [(&str, &str); 6] = [
    ("", "Default"),
    ("single", "Single Page"),
    ("continuous", "Continuous"),
    ("twoUp", "Two-Up (Facing)"),
    ("twoUpCover", "Two-Up (Cover Page)"),
    ("twoUpContinuous", "Two-Up Continuous"),
];
const LAYERS: [(&str, &str); 3] =
    [("all", "All Layers"), ("visible", "Visible Layers"), ("visibleAndPrintable", "Visible and Printable Layers")];

/// The longest suffix of separate files, in characters.
const SUFFIX_CHARS: usize = 40;

/// The values the engine takes, from `file.pdfOptions`, and what it lists for the rest of the draft.
#[derive(Clone, Default)]
struct Report {
    /// The draft, document and language it was made for.
    key: u64,
    standards: Vec<String>,
    versions: Vec<String>,
    profiles: Vec<String>,
    mono_codecs: Vec<String>,
    /// The writer can crop placed images to their frames.
    crops: bool,
    /// Why the command would refuse the export, in its words.
    refused: Option<String>,
    /// The page that is larger than a PDF page can be.
    oversized: Option<String>,
    /// The warnings of `file.pdfSummary`, once the Summary is shown.
    warnings: Vec<String>,
}

impl Report {
    /// The report for `d`, made again only when something it depends on changed.
    fn of(app: &mut DesignApp, ctx: &egui::Context, d: &Dialog) -> Report {
        let params = super::job_params(app, d);
        let summary = d.s("section") == "summary";
        let mut hasher = DefaultHasher::new();
        // Only the hash is kept: the parameters can hold passwords.
        (params.to_string(), summary, cms::generation(), &app.ui.language).hash(&mut hasher);
        app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision)).hash(&mut hasher);
        let key = hasher.finish();
        let id = egui::Id::unique("pdf_export_report");
        if let Some(kept) = ctx.data(|data| data.get_temp::<Report>(id)).filter(|kept| kept.key == key) {
            return kept;
        }
        let options = app.session.execute("file.pdfOptions", &json!({})).unwrap_or_default();
        let texts = |list: &Value| list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
        let standards = options["standards"].as_array().cloned().unwrap_or_default();
        let named = |standard: &Value| standard["id"].as_str().unwrap_or_default().to_owned();
        let mut report = Report {
            key,
            versions: standards.iter().find(|standard| named(standard) == "none").map(|standard| texts(&standard["compatibility"])).unwrap_or_default(),
            standards: standards.iter().map(named).collect(),
            profiles: texts(&options["options"]["output.profiles"]),
            mono_codecs: texts(&options["options"]["compression.mono.compression"]),
            crops: options["options"].get("compression.cropToFrames").is_some(),
            ..Report::default()
        };
        if d.b("book") {
            report.refused = super::book_export_range(d).and_then(Result::err);
        } else {
            report.refused = designcraft_engine::cmd::check_export_pdf(&app.session, &params).err().map(|e| e.to_string());
            report.oversized = super::oversized(app, &params);
        }
        if summary && let Ok(said) = app.session.execute("file.pdfSummary", &params) {
            let lines = said["categories"].as_array().into_iter().flatten().filter_map(|category| category["lines"].as_array()).flatten();
            for warning in lines.filter_map(|line| line["warning"].as_str()) {
                if !report.warnings.iter().any(|kept| kept == warning) {
                    report.warnings.push(tr(&app.ui.language, warning).to_owned());
                }
            }
        }
        ctx.data_mut(|data| data.insert_temp(id, report.clone()));
        report
    }
}

/// The colour profiles the app knows, for the pattern's checks.
struct Profiles {
    kinds: BTreeMap<String, ProfileKind>,
    working: cms::ColorSettings,
}

impl Profiles {
    fn read() -> Self {
        let kinds = cms::profiles().into_iter().map(|profile| {
            let kind = match profile.kind {
                cms::ProfileKind::Rgb => ProfileKind::Rgb,
                cms::ProfileKind::Cmyk => ProfileKind::Cmyk,
                cms::ProfileKind::Gray => ProfileKind::Gray,
            };
            (profile.name, kind)
        });
        Profiles { kinds: kinds.collect(), working: cms::active_settings() }
    }

    /// The destinations beside the working CMYK: the other CMYK profiles, and sRGB for files read on screen.
    fn destinations(&self) -> Vec<String> {
        let cmyk = self.kinds.iter().filter(|(name, kind)| **kind == ProfileKind::Cmyk && **name != self.working.cmyk);
        cmyk.map(|(name, _)| name.clone()).chain([cms::SRGB.to_owned()]).collect()
    }
}

impl ProfileCatalog for Profiles {
    fn kind(&self, name: &str) -> Option<ProfileKind> {
        self.kinds.get(name).copied()
    }
    fn rgb(&self) -> &str {
        &self.working.rgb
    }
    fn cmyk(&self) -> &str {
        &self.working.cmyk
    }
}

/// What the app's rows show, read before the pass.
struct Facts {
    report: Report,
    /// The document's alternate layouts, each with its pages as range text; none for a book.
    layouts: Vec<(String, String)>,
    book: bool,
    /// The book's pages are merged, which rules options out.
    merges: bool,
    /// Why a book's standard, tagging, layers, version and passwords can't be chosen.
    locked: Option<String>,
    /// The pages show anything transparent.
    transparency: bool,
    /// The system can open a file.
    viewer: bool,
}

impl Facts {
    fn of(app: &mut DesignApp, ctx: &egui::Context, d: &Dialog) -> Facts {
        let book = d.b("book");
        let numbering = crate::dialogs::typed_page_numbering(app);
        let range = super::book_export_range(d);
        let merges = matches!(range, Some(Ok(true)));
        let lang = app.ui.language.clone();
        Facts {
            report: Report::of(app, ctx, d),
            layouts: if book { Vec::new() } else { layouts(app, numbering) },
            book,
            merges,
            // A range the engine rejects isn't known to be one document's pages, so nothing is offered for it either.
            locked: if merges { Some(tr(&lang, MERGE_NOTE).to_owned()) } else { range.and_then(Result::err) },
            transparency: book || flattener_choice::pages_have_transparency(app, ctx, &d.s("pages"), numbering),
            viewer: app.services.open_path.is_some(),
        }
    }
}

/// Each layout's name and its pages as range text, written in the numbering the dialog sends as `pageNumbering`.
fn layouts(app: &DesignApp, numbering: PageNumbering) -> Vec<(String, String)> {
    let Some(st) = app.session.active() else { return Vec::new() };
    let layouts = st.doc.layouts().into_iter().map(|layout| {
        let pages: Vec<usize> = (layout.start..layout.end).collect();
        (layout.name, designcraft_doc::page_range::format_page_range(&st.doc, &pages, numbering))
    });
    layouts.collect()
}

/// What a row's button asks for, run after the pass.
#[derive(Clone, Copy)]
enum Action {
    LoadProfile,
    InkManager,
}

/// The app's rows and its say over the pattern's.
struct Host<'a> {
    lang: &'a str,
    d: &'a mut Dialog,
    facts: &'a Facts,
    actions: Vec<Action>,
    /// The preset the pattern filled its settings from in this pass.
    applied: Option<String>,
}

/// `control` greyed with `reason`, which it says as its description and tooltip; as it is without one.
fn stated<C: Props>(control: C, reason: Option<&str>) -> C {
    match reason {
        Some(reason) => {
            let label = Label::from(reason.to_owned());
            control.enabled(false).description(reason).tooltip(TooltipSpec::new(label.clone()).disabled_text(label))
        }
        None => control,
    }
}

/// A titled group of rows, as the pattern's own groups look, in the section's label column.
fn group(ui: &mut Ui, id: &'static str, title: &str, mut rows: impl FnMut(&mut Ui)) {
    Section::fixed(title.to_owned()).strength(HeaderStrength::Caption).id_salt(("pdf_export", id)).show(ui, |ui, _| {
        FieldGroup::new(title.to_owned()).joined(true).show(ui, |ui, _| rows(ui));
    });
}

fn note(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// The value of host field `key` as its row shows it.
fn value_text(lang: &str, d: &Dialog, key: &str) -> String {
    let choices: &[(&str, &str)] = match key {
        "view" => &VIEWS,
        "pageLayout" => &LAYOUTS,
        "exportLayers" => &LAYERS,
        _ => &[],
    };
    let value = d.s(key);
    match d.fields.get(key) {
        Some(Value::Bool(on)) => tr(lang, if *on { "On" } else { "Off" }).to_owned(),
        _ => choices.iter().find(|(id, _)| *id == value).map_or(value, |(_, caption)| tr(lang, caption).to_owned()),
    }
}

impl Host<'_> {
    fn tr(&self, text: &str) -> String {
        tr(self.lang, text).to_owned()
    }

    /// The engine's rules for `settings`.
    fn rules(&self, settings: &PdfSettings) -> Vec<Unavailable> {
        pdf_unavailable(&PdfState {
            standard: designcraft_engine::separations::Standard::parse(&model::standard_id(settings.standard)).unwrap_or_default(),
            version: settings.compatibility,
            conversion: settings.output.conversion,
            tagged: self.d.b("tagged"),
        })
    }

    /// Why the whole option `key` can't be used under `settings`.
    fn ruled_out(&self, key: &str, settings: &PdfSettings) -> Option<String> {
        let rules = self.rules(settings);
        rules.iter().find(|rule| rule.key == key && rule.value.is_none()).map(|rule| self.tr(&rule.reason))
    }

    /// The check box of field `key`. Greyed for `reason`, it shows unticked, whatever the field holds.
    fn flag(&mut self, ui: &mut Ui, key: &str, label: &str, reason: Option<&str>) {
        let on = self.d.b(key) && reason.is_none();
        let control = Checkbox::new(Bind::given(on)).label(self.tr(label)).id_salt(("pdf_export_flag", key));
        if let Some(next) = stated(control, reason).show(ui).events.committed().copied().filter(|next| *next != on) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    /// The menu of field `key` over `choices`.
    fn choose(&mut self, ui: &mut Ui, key: &str, label: &str, choices: &[(&str, &str)], reason: Option<&str>) {
        let label = self.tr(label);
        let current = self.d.s(key);
        let entries: Vec<Entry<String>> = choices.iter().map(|(id, caption)| Entry::new((*id).to_owned(), self.tr(caption))).collect();
        let mut picked = None;
        stated(Field::new(label.clone()).id_salt(("pdf_export_field", key)), reason).show(ui, |ui, _| {
            let select = Select::new(label.clone(), Bind::given(current.clone()), &entries).id_salt(("pdf_export_select", key));
            picked = select.show(ui).events.committed().cloned();
        });
        if let Some(next) = picked.filter(|next| *next != current) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    /// The text field of `key`.
    fn text(&mut self, ui: &mut Ui, key: &str, label: &str, described: &str, limit: Option<usize>, reason: Option<&str>) {
        let label = self.tr(label);
        let now = self.d.s(key);
        let mut typed = None;
        stated(Field::new(label.clone()).id_salt(("pdf_export_field", key)), reason).show(ui, |ui, _| {
            let mut field = TextField::new(label.clone(), Bind::given(now.clone())).id_salt(("pdf_export_text", key)).limit(limit);
            if reason.is_none() {
                field = field.description(described);
            }
            typed = field.show(ui).events.landed().cloned();
        });
        if let Some(next) = typed.filter(|next| *next != now) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    /// Two radio buttons over the flag `on`: the first is off. The flag picked, when it is another one.
    fn either(&self, ui: &mut Ui, id: &'static str, label: &str, captions: [&str; 2], on: bool) -> Option<bool> {
        let mut picked = None;
        Field::new(self.tr(label)).id_salt(("pdf_export_field", id)).show(ui, |ui, _| {
            let group = RadioGroup::new(self.tr(label), Bind::given(on)).id_salt(("pdf_export_radio", id)).show(ui, |ui, _| {
                Row::new().id_salt(("pdf_export_radios", id)).show(ui, |ui, _| {
                    for (value, caption) in [false, true].into_iter().zip(captions) {
                        Radio::new(value).label(self.tr(caption)).id_salt(("pdf_export_radio", id, value)).show(ui);
                    }
                });
            });
            picked = group.output.events.landed().copied();
        });
        picked.filter(|picked| *picked != on)
    }

    /// Pages, Export As, separate files and the file's name.
    fn pages(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let one_file = self.facts.book.then(|| self.tr("A book is exported to one file."));
        let title = self.tr("Pages");
        if self.facts.merges {
            note(ui, &self.tr(MERGE_NOTE));
        }
        group(ui, "pages", &title, |ui| {
            // Every page is the field's word `all`; anything else is the range typed.
            let all = self.d.s("pages") == "all" || !self.d.fields.contains_key("pages");
            if let Some(range) = self.either(ui, "range", "Pages", ["All", "Range"], !all) {
                self.d.fields.insert("pages".into(), json!(if range { "" } else { "all" }));
            }
            let all = self.d.s("pages") == "all" || !self.d.fields.contains_key("pages");
            let help = self.tr("Page names as the page box shows them, such as 1-3, 5 or A:1-A:4.");
            let every = all.then(|| self.tr("Choose Range to name pages."));
            self.text(ui, "pages", "Page Range:", &help, None, every.as_deref());
            // Alternate layouts: one pick puts a layout's pages in the range.
            if self.facts.layouts.len() > 1 {
                let whole = std::iter::once(("all".to_owned(), self.tr("All")));
                let options: Vec<(String, String)> = whole.chain(self.facts.layouts.iter().map(|(name, _)| (name.clone(), name.clone()))).collect();
                let label = self.tr("Layout\u{2026}");
                if let Some(next) = picker(ui, "layout", &label, &label, &options, false) {
                    let pages = self.facts.layouts.iter().find(|(name, _)| *name == next).map_or("all", |(_, pages)| pages.as_str());
                    self.d.fields.insert("pages".into(), json!(pages));
                }
            }
            if let Some(spreads) = self.either(ui, "spreads", "Export As", ["Pages", "Spreads"], self.d.b("spreads")) {
                self.d.fields.insert("spreads".into(), json!(spreads));
            }
            if self.d.b("spreads") && settings.standard != Standard::None {
                note(ui, &self.tr("Spreads are not for commercial print."));
            }
            if let Some(large) = &self.facts.report.oversized {
                Text::new(large.clone()).tone(Tone::Warn).sizing(Sizing::FillWidth).show(ui);
                self.flag(ui, "cropOversized", "Crop to 200 in", None);
            }
            self.flag(ui, "separateFiles", "Create Separate PDF Files", one_file.as_deref());
            if self.d.b("separateFiles") && one_file.is_none() {
                self.suffix(ui);
            }
            if !self.facts.book {
                self.flag(ui, "useDocName", "Use Document Name as Output Filename", None);
            }
        });
    }

    /// The suffix of separate files: the page number alone, or text before it.
    fn suffix(&mut self, ui: &mut Ui) {
        const PAGE_NUMBER: &str = "pageNumber";
        let custom = self.d.s("fileSuffix") != PAGE_NUMBER;
        if let Some(custom) = self.either(ui, "suffix", "Suffix", ["Page Number", "Custom"], custom) {
            self.d.fields.insert("fileSuffix".into(), json!(if custom { "" } else { PAGE_NUMBER }));
        }
        if self.d.s("fileSuffix") != PAGE_NUMBER {
            let help = self.tr("The text goes before the page number.");
            self.text(ui, "fileSuffix", "Custom Suffix:", &help, Some(SUFFIX_CHARS), None);
        }
    }

    /// The View, Layers, Include and Accessibility groups.
    fn general(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let view = self.ruled_out("view", settings);
        let layout = self.ruled_out("pageLayout", settings);
        let layers = self.ruled_out("createLayers", settings);
        let untagged = self.ruled_out("tagged", settings);
        // What locks a book's options is said once, above them.
        let tagged = self.facts.locked.clone().or_else(|| untagged.clone());
        let title = self.tr("View");
        group(ui, "view", &title, |ui| {
            self.choose(ui, "view", "View:", &VIEWS, view.as_deref());
            self.choose(ui, "pageLayout", "Layout:", &LAYOUTS, layout.as_deref());
            self.flag(ui, "fullScreen", "Open in Full Screen Mode", None);
            for reason in [&view, &layout].into_iter().flatten() {
                note(ui, reason);
            }
        });
        let title = self.tr("Layers");
        group(ui, "layers", &title, |ui| {
            self.choose(ui, "exportLayers", "Export Layers:", &LAYERS, None);
            if let Some(reason) = &layers {
                note(ui, reason);
            }
        });
        let title = self.tr("Include");
        group(ui, "include", &title, |ui| {
            self.flag(ui, "bookmarks", "Bookmarks", None);
            self.flag(ui, "hyperlinks", "Hyperlinks", None);
            self.flag(ui, "guides", "Visible Guides and Grids", None);
            self.flag(ui, "includeHiddenSpreads", "Include Hidden Spreads", None);
        });
        let title = self.tr("Accessibility");
        group(ui, "accessibility", &title, |ui| {
            self.flag(ui, "tagged", "Tagged PDF", tagged.as_deref());
            if let Some(reason) = &untagged {
                note(ui, reason);
            }
        });
        if !self.facts.book {
            let title = self.tr("Standard");
            let none = (settings.standard == Standard::None).then(|| self.tr("Choose a standard first."));
            group(ui, "standard", &title, |ui| {
                self.flag(ui, "askStandard", "Ask when a file doesn't meet the standard", none.as_deref());
            });
        }
    }

    fn output(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        // A remembered destination that isn't loaded.
        if let Some(gone) = self.d.fields.get("destinationNote").and_then(Value::as_str) {
            Text::new(gone.to_owned()).sizing(Sizing::FillWidth).show(ui);
        }
        if let Some(reason) = self.ruled_out("output.outputIntent", settings) {
            note(ui, &reason);
        }
        let title = self.tr("Profiles and Inks");
        group(ui, "inks", &title, |ui| {
            Row::new().id_salt("pdf_export_inks").show(ui, |ui, _| {
                for (id, label, action) in
                    [("profile", "Load Profile\u{2026}", Action::LoadProfile), ("inks", "Ink Manager\u{2026}", Action::InkManager)]
                {
                    if clicked(&Button::new(self.tr(label)).id_salt(("pdf_export_button", id)).show(ui)) {
                        self.actions.push(action);
                    }
                }
            });
            note(ui, &self.tr("Ink Manager settings are not saved in presets."));
        });
    }

    fn advanced(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let said = self.d.fields.get(FLATTEN_NOTE).and_then(Value::as_str).map(str::to_owned).or_else(|| {
            let (standard, version) = (model::standard_id(settings.standard), settings.compatibility.id());
            // Settings of this export's own are no less chosen than a preset.
            let chosen = if self.d.fields.get("flatten").is_some_and(Value::is_object) { model::CUSTOM_FLATTENER.to_owned() } else { self.d.s("flatten") };
            flattener_choice::note(self.lang, &standard, Some(version), &chosen, self.facts.transparency)
        });
        flattener_choice::show_note(ui, "pdf_export", said);
        // No spread has settings of its own to ignore.
        let reason = self.tr("No spread has its own flattener settings.");
        self.flag(ui, "ignoreSpreadOverrides", "Ignore Spread Overrides", Some(&reason));
        note(ui, &reason);
    }
}

impl PdfExportHost for Host<'_> {
    fn before(&mut self, ui: &mut Ui, section: PdfSection, settings: &mut PdfSettings) {
        match section {
            PdfSection::General => self.pages(ui, settings),
            // The pattern says why a standard takes no password.
            PdfSection::Security if settings.standard == Standard::None => {
                if let Some(reason) = self.ruled_out("security", settings) {
                    note(ui, &reason);
                }
            }
            _ => {}
        }
    }

    fn after(&mut self, ui: &mut Ui, section: PdfSection, settings: &mut PdfSettings) {
        match section {
            PdfSection::Compression if self.facts.report.crops => {
                let title = self.tr("Placed Images");
                group(ui, "placed", &title, |ui| self.flag(ui, "cropToFrames", "Crop Image Data to Frames", None));
            }
            PdfSection::Output => self.output(ui, settings),
            PdfSection::Advanced => self.advanced(ui, settings),
            _ => {}
        }
    }

    /// Print's marks and bleed rows, and the app's page rows, which name pages of a document in sections.
    fn replaces(&self, _: PdfExportPart) -> bool {
        true
    }

    fn replacement(&mut self, ui: &mut Ui, part: PdfExportPart, settings: &mut PdfSettings) {
        match part {
            PdfExportPart::Marks => marks_and_bleeds_group(ui, self.d, self.lang, "pdf_export"),
            PdfExportPart::Artboards => self.general(ui, settings),
            _ => {}
        }
    }

    fn disabled(&self, path: &str, settings: &PdfSettings) -> Option<Label> {
        let security = path.starts_with("security.");
        if let Some(reason) = self.facts.locked.as_ref().filter(|_| security || MERGE_OFF.contains(&path)) {
            return Some(Label::from(reason.clone()));
        }
        if path == "security.screenReader" {
            let rules = self.rules(settings);
            if let Some(rule) = rules.iter().find(|rule| rule.key == path) {
                return Some(Label::from(self.tr(&rule.reason)));
            }
        }
        self.ruled_out(if security { "security" } else { path }, settings).map(Label::from)
    }

    fn shows(&self, path: &str) -> bool {
        !NOT_OFFERED.contains(&path) && (path != "viewAfterSaving" || self.facts.viewer)
    }

    fn choice(&self, path: &str, id: &str, settings: &PdfSettings) -> PdfHostChoice {
        let report = &self.facts.report;
        let listed = |values: &[String], id: &str| if values.iter().any(|value| value == id) { PdfHostChoice::Offered } else { PdfHostChoice::Hidden };
        match path {
            "standard" => listed(&report.standards, &Standard::from_id(id).map(model::standard_id).unwrap_or_default()),
            "compatibility" => listed(&report.versions, id),
            "compression.mono.compression" => listed(&report.mono_codecs, id),
            // The writer has no uncompressed images and no JPEG 2000.
            "compression.color.compression" | "compression.gray.compression" if matches!(id, "none" | "jpeg2000") => PdfHostChoice::Hidden,
            "output.profiles" if id != craft_pdf::settings::UNSET_CHOICE => {
                let rules = self.rules(settings);
                match rules.iter().find(|rule| rule.key == path && rule.value == Some(id)) {
                    Some(rule) => PdfHostChoice::Disabled(Label::from(self.tr(&rule.reason))),
                    None => listed(&report.profiles, id),
                }
            }
            // The first entry is the working CMYK already.
            "output.destination" if id == DOCUMENT_CMYK => PdfHostChoice::Hidden,
            // A PDF/X file prints in CMYK.
            "output.outputIntent" if id == cms::SRGB => PdfHostChoice::Hidden,
            _ => PdfHostChoice::Offered,
        }
    }

    fn standard_label(&self, standard: Standard) -> Option<Label> {
        let name = match standard {
            Standard::PdfX1a => "PDF/X-1a:2003",
            Standard::PdfX3 => "PDF/X-3:2003",
            Standard::PdfX4 => "PDF/X-4",
            _ => return None,
        };
        Some(Label::from(name))
    }

    fn shows_warning(&self, id: &str) -> bool {
        // The writer embeds a font whole above the threshold.
        id != "fontSubsetThreshold"
    }

    fn check(&self, _: &PdfSettings) -> Option<Label> {
        self.facts.report.refused.clone().map(Label::from)
    }

    fn preset_applied(&mut self, name: &str, _: &PdfSettings) {
        self.applied = Some(name.to_owned());
    }

    fn differences(&self, preset: Option<&str>) -> Vec<PdfHostDifference> {
        let differing = preset.map(|name| model::host_differences(self.d, name)).unwrap_or_default();
        let section = |id: &str| PdfSection::ALL.into_iter().zip(SECTIONS).find(|(_, known)| *known == id).map(|(section, _)| section);
        differing
            .into_iter()
            .map(|(key, at, label)| {
                let label = self.tr(label).trim_end_matches(':').to_owned();
                PdfHostDifference::new(section(at).unwrap_or_default(), label, value_text(self.lang, self.d, key))
            })
            .collect()
    }

    fn setting_lines(&self, _: &PdfSettings) -> Vec<(Label, String)> {
        let pages = super::pdf_export_pages(self.d).unwrap_or_else(|| self.tr("All"));
        vec![
            (Label::from(self.tr("Pages")), pages),
            (Label::from(self.tr("Export As")), self.tr(if self.d.b("spreads") { "Spreads" } else { "Pages" })),
        ]
    }
}

/// The rows the shared dialog's words are replaced by.
fn word_rows(lang: &str) -> WordRows {
    let words = WORDS.iter().filter_map(|(id, text)| PdfExportWords::word(id).map(|word| (word, *text)));
    words.fold(WordRows::new(), |rows, (word, text)| rows.row(word, tr(lang, text)))
}

/// The built-in presets as the shared dialog's settings. A merge of documents takes only those that set no standard.
fn presets(facts: &Facts) -> Vec<PdfPreset> {
    let drafts = model::pdf_presets().filter_map(|name| model::preset_draft(name).map(|draft| (name, draft)));
    let taken = drafts.filter(|(_, draft)| facts.locked.is_none() || draft.s("standard") == "none");
    taken.map(|(name, draft)| PdfPreset { name: name.to_owned(), description: String::new(), settings: model::settings(&draft) }).collect()
}

/// Whether this is the first pass of opening number `opening`.
fn first_pass(ctx: &egui::Context, opening: u64) -> bool {
    let id = egui::Id::unique("pdf_export_opening");
    let shown = ctx.data(|data| data.get_temp::<u64>(id));
    ctx.data_mut(|data| data.insert_temp(id, opening));
    shown != Some(opening)
}

/// Draws the open dialog and carries out what the user did.
pub(in crate::dialogs) fn show(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let Some(mut d) = app.ui.dialog.clone().filter(|d| d.id == ID) else { return };
    let lang = app.ui.language.clone();
    let opening = crate::dialogs::framework::opening(ctx, ID);
    let first = first_pass(ctx, opening);
    let facts = Facts::of(app, ctx, &d);
    let before = d.clone();

    let profiles = Profiles::read();
    let destinations = profiles.destinations();
    let choices = designcraft_engine::flattener::choices(&app.session).into_iter();
    let flatteners: Vec<String> =
        choices.filter(|(value, _)| designcraft_engine::flattener::builtin(value).is_none()).map(|(value, _)| value).collect();
    let presets = presets(&facts);
    let status = d.s("status");
    // What is said elsewhere already: the note beside the destination, and what keeps Export off.
    let elsewhere = [d.s("destinationNote"), facts.report.refused.clone().unwrap_or_default()].contains(&status);
    let merge_note = facts.merges && status == tr(&lang, MERGE_NOTE);

    let opened_with = model::settings(&d);
    let mut settings = opened_with.clone();
    let mut section = PdfSection::ALL.into_iter().zip(SECTIONS).find(|(_, id)| *id == d.s("section")).map(|(section, _)| section).unwrap_or_default();
    let mut chosen = Some(d.s("preset"));
    let [open, permissions] = PASSWORD_SWITCHES.map(|key| d.b(key));
    let mut switches = PasswordSwitches::default();
    (switches.open, switches.permissions) = (open, permissions);

    let direction = if crate::i18n::is_rtl(&lang) { Direction::Rtl } else { Direction::Ltr };
    let mut host = Host { lang: &lang, d: &mut d, facts: &facts, actions: Vec::new(), applied: None };
    // The area only supplies a parent: the dialog mounts its own modal layer, new for each opening.
    let area = egui::Area::new(egui::Id::unique(("pdf_export_host", opening))).order(egui::Order::Foreground);
    let shown = area.show(ctx, |ui| {
        with_env(
            ui,
            |env| {
                env.direction = Some(direction);
                env.words = Some(WordsOverride::Replace(crate::framework_host::words(&lang)));
            },
            |ui| {
                with_env(
                    ui,
                    |env| env.words = Some(WordsOverride::Overlay(word_rows(&lang))),
                    |ui| {
                        if !enabled {
                            ui.disable();
                        }
                        let mut dialog = PdfExportDialog::new("DesignCraft", Bind::bound(&mut settings))
                            .builtin_presets(&presets)
                            .manage_presets(false)
                            .preset(before.s("preset"))
                            .chosen_preset(Bind::bound(&mut chosen))
                            .section(Bind::bound(&mut section))
                            .password_switches(Bind::bound(&mut switches))
                            .profiles(&destinations)
                            .catalog(&profiles)
                            // A blank destination is the working CMYK, in a document of either mode.
                            .color_mode(ColorMode::Cmyk)
                            .flattener_presets(&flatteners)
                            .flattener_none(true)
                            .flattener_always(true)
                            .custom_flattener(before.fields.get("flatten").is_some_and(Value::is_object))
                            .rgb_and_tagged_cmyk(facts.report.profiles.iter().any(|id| id == "rgbAndTaggedCmyk"))
                            .host_warnings(&facts.report.warnings)
                            .ok_enabled(enabled)
                            // Export is answered by `confirm`, which keeps the dialog open when it refuses.
                            .hold_ok(true)
                            .host(&mut host);
                        if !status.is_empty() && !elsewhere && !merge_note {
                            dialog = dialog.refusal((Label::from(tr(&lang, &status).to_owned()), opened_with.clone()));
                        }
                        dialog.show(ui)
                    },
                )
            },
        )
    });
    let shown = shown.inner;
    let Host { actions, applied, .. } = host;

    if !enabled {
        return;
    }
    let edited = settings != opened_with || d.fields != before.fields || applied.is_some();
    let shown_section = PdfSection::ALL.into_iter().zip(SECTIONS).find(|(known, _)| *known == section).map_or("general", |(_, id)| id);
    d.fields.insert("section".into(), json!(shown_section));
    let protected = model::protected(&d);
    model::write(&mut d, &opened_with, &settings);
    // The pattern starts each opening with the switches off; those of the draft show from its second pass.
    if first {
        ctx.request_repaint();
    } else {
        for (key, on) in PASSWORD_SWITCHES.into_iter().zip([switches.open, switches.permissions]) {
            if on != before.b(key) {
                d.fields.insert(key.into(), json!(on));
            }
        }
    }
    if let Some(name) = &applied {
        model::apply_pdf_preset(&mut d, name);
    }
    let changed = |key: &str| d.fields.get(key) != before.fields.get(key);
    if ["standard", "compatibility", "colorConversion"].into_iter().any(changed)
        && let Some(reason) = model::settle(&mut d)
        && protected
    {
        let text = tr(&lang, "Passwords were removed: {reason}").replace("{reason}", tr(&lang, &reason));
        announce(ctx, text, Politeness::Polite);
    }
    if edited {
        after_edit(ctx, &lang, &mut d, &before);
    }
    if std::mem::take(&mut d.announce_status) {
        let said = d.s("status");
        if !said.is_empty() {
            announce(ctx, tr(&lang, &said).to_owned(), Politeness::Polite);
        }
    }

    let custom = d.fields.get("flatten").filter(|flatten| flatten.is_object() || flatten.as_str().is_some_and(|name| !name.is_empty())).cloned();
    app.ui.dialog = Some(d);
    if shown.held.is_some() {
        // Refused, it is open again with the reason, or another dialog asks something first.
        let _ = crate::dialogs::confirm(app);
    } else if shown.closed.is_some() {
        crate::dialogs::cancel(app);
    } else if shown.custom_flattener {
        report(app, "app.flattenerPresetOptions", json!({"custom": custom.unwrap_or_else(|| json!({}))}));
    } else if shown.save_summary.is_some() {
        report(app, "app.saveExportSummary", json!({}));
    } else if let Some(action) = actions.first() {
        let id = match action {
            Action::LoadProfile => "app.loadExportProfile",
            Action::InkManager => "app.inkManager",
        };
        report(app, id, json!({}));
    }
    if app.ui.dialog.is_none() {
        crate::dialogs::framework::closed(ctx);
    }
}

/// Runs what a button of the dialog asks for. A failure is said in the status line.
fn report(app: &mut DesignApp, id: &str, params: Value) {
    if let Err(e) = app.run(id, params) {
        app.status_error("Export PDF", e);
    }
}

/// What an edit ends: the notes about what the dialog opened with, a refusal, and, when the page range of a book changed
/// what its export can keep, those options.
fn after_edit(ctx: &egui::Context, lang: &str, d: &mut Dialog, before: &Dialog) {
    let changed = |d: &Dialog, key: &str| d.fields.get(key) != before.fields.get(key);
    if changed(d, "flatten") {
        d.fields.remove(FLATTEN_NOTE);
    }
    let unused = d.s("colorConversion") == "none" && changed(d, "colorConversion");
    let gone = d.fields.get("destinationNote").cloned();
    if gone.is_some() && (unused || changed(d, "destination")) {
        d.fields.remove("destinationNote");
    }
    // The note about the destination stays the status until it goes; any other refusal ends with the edit.
    if d.fields.get("status") != gone.as_ref() || !d.fields.contains_key("destinationNote") {
        d.fields.remove("status");
        d.announce_status = false;
    }
    // The controls are drawn again to match. A range the engine rejects changes nothing: the answer for the last range it
    // accepted stands.
    if let Some(Ok(merges)) = super::book_export_range(d)
        && merges != d.b("merging")
    {
        d.fields.insert("merging".into(), json!(merges));
        if merges {
            super::keep_merge_options_off(d);
        }
        announce(ctx, tr(lang, if merges { MERGE_NOTE } else { MERGE_LIFTED }).to_owned(), Politeness::Polite);
    }
    ctx.request_repaint();
}
