//! Shows the dialog: craft-libs' Save PDF pattern over the draft's fields, and this app's own rows in it (`Host`).
//!
//! A pass reads the pattern's settings from the fields, shows them, and writes what its rows changed back. The app's rows
//! edit the fields themselves; some stand in the place of the pattern's ([`OWN_ROWS`]), where the values offered are the
//! engine's. What the rows need from the engine is read once per pass ([`Facts`]), and what depends on the
//! whole draft once per change of it ([`Report`]).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use craft_i18n::{WordRows, WordSet as _};
use craft_pdf::settings::{ColorMode, CompressionSettings, PdfPreset, PdfSettings, ProfileCatalog, ProfileKind, Standard};
use craft_theme::variant::Tone;
use craft_ui_panels::sections::{HeaderStrength, Section};
use craft_ui_patterns::patterns::form_dialogs::{
    PasswordSwitches, PdfExportDialog, PdfExportHost, PdfExportMode, PdfExportWords, PdfHostDifference, PdfHostSetting, PdfSection, PresetDraft,
};
use craft_ui_patterns::patterns::presets::PresetWords;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props, Show as _, ShowContainer as _, Sizing, TooltipSpec, announce, clicked};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::{Direction, Label, WordsOverride, with_env};
use craft_ui_widgets::runtime::focus;
use craft_ui_widgets::text::TextField;
use designcraft_color::cms;
use designcraft_doc::PdfExportOutput;
use designcraft_doc::page_range::PageNumbering;
use designcraft_engine::cmd::{DEFAULT_PDF_PRESET, PdfState, Unavailable, pdf_unavailable, srgb_output};
use designcraft_engine::presets::{PresetKind, Source};
use egui::Ui;
use serde_json::{Value, json};

use super::check::{self, Shown};
use super::editor;
use super::model::{self, MERGE_OFF, PASSWORD_SWITCHES, PDF_IMAGE_CLASSES};
use super::presets as dialog_presets;
use super::{FLATTEN_NOTE, ID, KEEP, MERGE_LIFTED, MERGE_NOTE};
use crate::DesignApp;
use crate::dialogs::export_forms::has_spread_overrides;
use crate::dialogs::find_forms::picker;
use crate::dialogs::image_export::no_hidden_spreads;
use crate::dialogs::{Dialog, ink_notes, marks_bleed};
use crate::flattener_choice;
use crate::i18n::tr;

/// The ids the `section` field takes, in the order of [`PdfSection::ALL`].
const SECTIONS: [&str; PdfSection::ALL.len()] = ["general", "compression", "marks", "output", "advanced", "security", "summary"];

/// The rows of the shared dialog this app doesn't offer: the writer has none of them.
const NOT_OFFERED: [&str; 5] = ["preserveEditing", "advanced.outlineText", "advanced.overprint", "output.trapped", "longPagesInPoints"];

/// The settings with a row of the app's own in the place of the shared one, by the shared dialog's path. The app keeps
/// their values, so the shared dialog leaves them out of its Summary and of what marks a preset as modified.
const OWN_ROWS: [&str; 19] = [
    "standard",
    "compatibility",
    "compression.color.downsample",
    "compression.color.ppi",
    "compression.color.abovePpi",
    "compression.color.compression",
    "compression.color.quality",
    "compression.gray.downsample",
    "compression.gray.ppi",
    "compression.gray.abovePpi",
    "compression.gray.compression",
    "compression.gray.quality",
    "compression.mono.downsample",
    "compression.mono.ppi",
    "compression.mono.abovePpi",
    "compression.mono.compression",
    "output.destination",
    "output.profiles",
    "flattenerPreset",
];

/// The groups the app draws in the place of the shared ones.
const OWN_GROUPS: [&str; 2] = ["marks", "artboards"];

/// The name of a flattener preset that is settings of this export's own.
const CUSTOM_FLATTENER: &str = "[Custom]";

/// The word of the dialog's title, and what it says in the preset editor.
const TITLE: &str = "pdfExportDialog.title";
const EDITOR_TITLE: &str = "PDF Export Preset";

/// The name of the Summary in the list of sections.
const SUMMARY: &str = "pdfExportDialog.sectionSummary";

/// What the preset row says of a name that is taken.
const NAME_TAKEN: &str = "namedPresetRow.nameTaken";

/// The most characters of a preset's description shown.
const DESCRIPTION_CHARS: usize = 300;

/// The words of the shared dialog that name something else here, by their id.
const WORDS: [(&str, &str); 9] = [
    (TITLE, "Export PDF"),
    ("pdfExportDialog.save", "Export"),
    ("pdfExportDialog.viewAfterSaving", "View PDF after Exporting"),
    ("pdfExportDialog.createLayers", "Create PDF Layers"),
    ("pdfExportDialog.includeNonPrinting", "Non-Printing Objects"),
    ("pdfExportDialog.cmykInEffect", "Destination or working CMYK"),
    ("pdfExportDialog.subsetBelow", "Subset fonts when less than"),
    ("pdfExportDialog.ofCharacters", "of their characters are used"),
    // Overprint isn't offered.
    ("pdfExportDialog.overprintFlattener", "Transparency Flattener"),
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
const LAYERS: [(&str, &str); 3] = [("all", "All Layers"), ("visible", "Visible Layers"), ("visibleAndPrintable", "Visible and Printable Layers")];

const MARK_TYPES: [(&str, &str); 2] = [("default", "Default"), ("japanese", "Japanese")];
const DOWNSAMPLING: [(&str, &str); 4] = [("none", "No downsampling"), ("average", "Average"), ("subsample", "Subsample"), ("bicubic", "Bicubic")];
const QUALITIES: [(&str, &str); 5] = [("maximum", "Maximum"), ("high", "High"), ("medium", "Medium"), ("low", "Low"), ("minimum", "Minimum")];
const IMAGE_CODECS: [(&str, &str); 3] = [("auto", "Automatic"), ("jpeg", "JPEG"), ("zip", "ZIP")];
/// The names of the monochrome codecs and profile policies the engine lists.
const MONO_CODECS: [(&str, &str); 4] = [("zip", "ZIP"), ("ccittG3", "CCITT Group 3"), ("ccittG4", "CCITT Group 4"), ("runLength", "Run Length")];
const POLICIES: [(&str, &str); 6] = [
    ("", "Default"),
    ("none", "Don't Include Profiles"),
    ("all", "Include All Profiles"),
    ("rgbAndTaggedCmyk", "Include All RGB and Tagged Source CMYK Profiles"),
    ("taggedSource", "Include Tagged Source Profiles"),
    ("destination", "Include Destination Profile"),
];

/// The radio buttons All and Range.
const RANGE: &str = "range";

/// How many characters wide a resolution asks to be.
const PPI_CHARS: u16 = 5;

/// The longest suffix of separate files, in characters.
const SUFFIX_CHARS: usize = 40;

/// The values the engine takes, from `file.pdfOptions`, and what it lists for the rest of the draft.
#[derive(Clone, Default)]
struct Report {
    /// The draft, document and language it was made for.
    key: u64,
    /// The standards: id, name and the versions each takes.
    standards: Vec<(String, String, Vec<String>)>,
    profiles: Vec<String>,
    mono_codecs: Vec<String>,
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
        let standards = options["standards"].as_array().into_iter().flatten().map(|standard| {
            let text = |key: &str| standard[key].as_str().unwrap_or_default();
            // The editions this app writes; the engine names the standard alone.
            let name = match text("id") {
                "none" => tr(&app.ui.language, "None"),
                "x1a" => "PDF/X-1a:2003",
                "x3" => "PDF/X-3:2003",
                _ => text("name"),
            };
            (text("id").to_owned(), name.to_owned(), texts(&standard["compatibility"]))
        });
        let mut report = Report {
            key,
            standards: standards.collect(),
            profiles: texts(&options["options"]["output.profiles"]),
            mono_codecs: texts(&options["options"]["compression.mono.compression"]),
            ..Report::default()
        };
        if super::is_editor(d) {
            report.refused = designcraft_engine::cmd::check_pdf_preset(&app.session, &editor::settings(d)).err();
        } else if d.b("book") {
            report.refused = super::book_export_range(d).and_then(Result::err);
        } else {
            report.refused = designcraft_engine::cmd::check_export_pdf(&app.session, &params).err().map(|e| e.to_string());
            report.oversized = super::oversized(app, &params);
        }
        if summary && let Ok(said) = app.session.execute("file.pdfSummary", &super::summary_params(app, d)) {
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

    /// The CMYK profiles beside the working one.
    fn others(&self) -> Vec<String> {
        let cmyk = self.kinds.iter().filter(|(name, kind)| **kind == ProfileKind::Cmyk && **name != self.working.cmyk);
        cmyk.map(|(name, _)| name.clone()).collect()
    }

    /// The destinations as (value, caption): the working CMYK, the other CMYK profiles, and sRGB for files read on screen.
    fn destinations(&self, lang: &str) -> Vec<(String, String)> {
        let working = (String::new(), format!("{} ({})", tr(lang, "Working CMYK"), self.working.cmyk));
        let named = self.others().into_iter().chain([cms::SRGB.to_owned()]).map(|name| (name.clone(), name));
        std::iter::once(working).chain(named).collect()
    }
}

impl ProfileCatalog for Profiles {
    /// CMYK for every name: the engine says which profiles an export takes, and its refusal shows as the app's check.
    fn kind(&self, _: &str) -> Option<ProfileKind> {
        Some(ProfileKind::Cmyk)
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
    destinations: Vec<(String, String)>,
    /// The flattener presets: value and caption, None first.
    flatteners: Vec<(String, String)>,
    /// The document's alternate layouts, each with its pages as range text; none for a book.
    layouts: Vec<(String, String)>,
    book: bool,
    /// The book's pages are merged, which rules options out.
    merges: bool,
    /// Why a book's standard, tagging, layers, version and passwords can't be chosen.
    locked: Option<String>,
    /// The dialog edits a preset: nothing that belongs to one export shows.
    editor: bool,
    /// What the flattener chosen means for these pages.
    flattener_note: Option<String>,
    /// What Simulate Overprint does while it is on.
    simulated: [String; 2],
    /// The note about transparency over spot colors, while Output shows; none for a book and in the preset editor.
    spot_transparency: Option<String>,
    /// A spread has a flattening of its own. A book's documents aren't looked into, so it may.
    overrides: bool,
    /// Why hidden spreads can't be included. `None` for a book, whose documents aren't looked into, and in the preset
    /// editor.
    no_hidden: Option<String>,
    /// The system can open a file.
    viewer: bool,
    /// What Check Before Export shows; `None` for a book and in the preset editor.
    check: Option<Shown>,
}

impl Facts {
    fn of(app: &mut DesignApp, ctx: &egui::Context, d: &Dialog, profiles: &Profiles) -> Facts {
        let book = d.b("book");
        let numbering = crate::dialogs::typed_page_numbering(app);
        let range = super::book_export_range(d);
        let merges = matches!(range, Some(Ok(true)));
        let lang = app.ui.language.clone();
        let check = check::update(app, ctx, d);
        let mut report = Report::of(app, ctx, d);
        // Said once, by the check.
        if let Some(found) = check.as_ref().and_then(|check| check.found.as_ref()) {
            report.warnings.retain(|warning| !found.items.iter().any(|item| tr(&lang, &item.message) == warning));
        }
        Facts {
            report,
            destinations: profiles.destinations(&lang),
            flatteners: flattener_choice::rows(app),
            layouts: if book { Vec::new() } else { layouts(app, numbering) },
            book,
            merges,
            // A range the engine rejects isn't known to be one document's pages, so nothing is offered for it either.
            locked: if merges { Some(tr(&lang, MERGE_NOTE).to_owned()) } else { range.and_then(Result::err) },
            editor: super::is_editor(d),
            flattener_note: (d.s("section") == "advanced").then(|| flattener_note(app, ctx, d, numbering)).flatten(),
            simulated: ink_notes::simulate_notes(app, !book && !super::is_editor(d)),
            spot_transparency: (d.s("section") == "output" && !book && !super::is_editor(d))
                .then(|| ink_notes::spot_transparency_note(app, ctx, &super::job_params(app, d)))
                .flatten(),
            // A preset may be used on a document that has some.
            overrides: book || super::is_editor(d) || has_spread_overrides(app),
            no_hidden: if book || super::is_editor(d) { None } else { no_hidden_spreads(app).map(|why| tr(&lang, why).to_owned()) },
            viewer: app.services.open_path.is_some() && !super::is_editor(d),
            check,
        }
    }
}

/// What to say under the flattener list of `d`: that its preset is gone, or what the choice means for the pages.
fn flattener_note(app: &DesignApp, ctx: &egui::Context, d: &Dialog, numbering: PageNumbering) -> Option<String> {
    if let Some(gone) = d.fields.get(FLATTEN_NOTE).and_then(Value::as_str) {
        return Some(gone.to_owned());
    }
    // Settings of this export's own are no less chosen than a preset.
    let chosen = if d.fields.get("flatten").is_some_and(Value::is_object) { CUSTOM_FLATTENER.to_owned() } else { d.s("flatten") };
    let settings = model::settings(d);
    // A book's pages are in several documents, whose transparency isn't known here, and a preset is for any document.
    let transparency = || {
        if d.b("book") || super::is_editor(d) { Some(true) } else { flattener_choice::pages_have_transparency(app, ctx, &d.s("pages"), numbering) }
    };
    flattener_choice::note(&app.ui.language, &d.s("standard"), Some(settings.compatibility.id()), &chosen, transparency)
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
#[derive(Clone)]
enum Action {
    LoadProfile,
    InkManager,
    CustomFlattener,
    ManagePresets,
    LoadJobOptions,
    /// A button of Check Before Export: its item's id, or [`check::ESTIMATE`].
    Check(String),
}

/// The app's rows and its say over the pattern's.
struct Host<'a> {
    lang: &'a str,
    d: &'a mut Dialog,
    facts: &'a Facts,
    actions: Vec<Action>,
    /// The preset the pattern filled its settings from in this pass.
    applied: Option<String>,
    wanted: Wanted<'a>,
}

/// The row a refusal is about.
#[derive(Clone, Copy)]
struct Wanted<'a> {
    row: Option<&'a str>,
    /// It has taken the focus.
    taken: &'a Cell<bool>,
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

/// Shows the row of field `key` with `row`. The one that is `wanted` takes the focus, once.
fn focusable<R>(ui: &mut Ui, wanted: Wanted<'_>, key: &str, row: impl FnOnce(&mut Ui) -> R) -> R {
    if wanted.row != Some(key) || wanted.taken.get() {
        return row(ui);
    }
    let ctx = ui.ctx().clone();
    let (out, stops) = focus::stops_in(&ctx, || row(ui));
    // A measuring pass moves no focus.
    wanted.taken.set(stops.first.is_some_and(|first| focus::request(&ctx, first)));
    out
}

/// The row that corrects the field a refusal of `d` is about: while every page is exported, the page range is typed only
/// after Range is picked.
fn wanted_row(d: &Dialog) -> Option<&str> {
    let field = d.focus_field.as_deref()?;
    Some(if field == "pages" && every_page(d) { RANGE } else { field })
}

/// Whether All is picked: every page is the field's word `all`, and anything else is the range typed.
fn every_page(d: &Dialog) -> bool {
    d.s("pages") == "all" || !d.fields.contains_key("pages")
}

/// A titled group of rows, as the pattern's own groups look, in the section's label column.
fn group(ui: &mut Ui, id: &'static str, title: &str, mut rows: impl FnMut(&mut Ui)) {
    Section::fixed(title.to_owned()).strength(HeaderStrength::Caption).id_salt(("pdf_export", id)).show(ui, |ui, _| {
        FieldGroup::new(title.to_owned()).joined(true).show(ui, |ui, _| rows(ui));
    });
}

pub(super) fn note(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// The caption of `value` among `choices`, or the value.
fn caption_of(lang: &str, choices: &[(&str, &str)], value: String) -> String {
    choices.iter().find(|(id, _)| *id == value).map_or(value, |(_, caption)| tr(lang, caption).to_owned())
}

/// The engine's name for the standard of `settings`.
fn standard_of(settings: &PdfSettings) -> designcraft_engine::separations::Standard {
    designcraft_engine::separations::Standard::parse(settings.standard.id()).unwrap_or_default()
}

/// An entry of one of the app's menus.
struct Offer {
    value: String,
    caption: String,
    /// Why it can't be picked.
    reason: Option<String>,
}

impl Host<'_> {
    fn tr(&self, text: &str) -> String {
        tr(self.lang, text).to_owned()
    }

    /// The engine's rules for `settings`.
    fn rules(&self, settings: &PdfSettings) -> Vec<Unavailable> {
        pdf_unavailable(&PdfState {
            standard: standard_of(settings),
            version: settings.compatibility,
            conversion: settings.output.conversion,
            tagged: self.d.b("tagged"),
            srgb: srgb_output(settings.output.conversion, &self.d.s("destination")),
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
        let shown = focusable(ui, self.wanted, key, |ui| stated(control, reason).show(ui));
        if let Some(next) = shown.events.committed().copied().filter(|next| *next != on) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    /// The value of field `key` as its row shows it.
    fn value_text(&self, key: &str) -> String {
        let value = self.d.s(key);
        let report = &self.facts.report;
        match key {
            "bleed" | "slug" => marks_bleed::area_text(self.lang, self.d, key),
            _ if self.d.fields.get(key).is_some_and(Value::is_boolean) => self.tr(if self.d.b(key) { "On" } else { "Off" }),
            "standard" => report.standards.iter().find(|(id, ..)| *id == value).map_or(value, |(_, name, _)| name.clone()),
            "compatibility" => format!("PDF {}", model::settings(self.d).compatibility.id()),
            "flatten" if self.custom_flattener() => self.tr(CUSTOM_FLATTENER),
            "flatten" => self.facts.flatteners.iter().find(|(id, _)| *id == value).map_or(value, |(_, name)| name.clone()),
            "destination" => self.facts.destinations.iter().find(|(id, _)| *id == value).map_or(value, |(_, name)| name.clone()),
            "view" => caption_of(self.lang, &VIEWS, value),
            "pageLayout" => caption_of(self.lang, &LAYOUTS, value),
            "layers" => caption_of(self.lang, &LAYERS, value),
            "marksType" => caption_of(self.lang, &MARK_TYPES, value),
            "colorCompression" | "grayCompression" => caption_of(self.lang, &IMAGE_CODECS, value),
            "monoCompression" => caption_of(self.lang, &MONO_CODECS, value),
            _ if key.ends_with("Downsample") => caption_of(self.lang, &DOWNSAMPLING, value),
            _ if key.ends_with("Quality") => caption_of(self.lang, &QUALITIES, value),
            "profiles" => caption_of(self.lang, &POLICIES, value),
            _ => value,
        }
    }

    /// Whether the flattener is settings of this export's own.
    fn custom_flattener(&self) -> bool {
        self.d.fields.get("flatten").is_some_and(Value::is_object)
    }

    /// `choices`, all of them on offer.
    fn offers(&self, choices: &[(&str, &str)]) -> Vec<Offer> {
        choices.iter().map(|(value, caption)| Offer { value: (*value).to_owned(), caption: self.tr(caption), reason: None }).collect()
    }

    /// The menu of field `key` over `choices`. Its name is `name`, which starts with the visible `label`.
    fn choose(&mut self, ui: &mut Ui, key: &str, labels: [String; 2], choices: &[(&str, &str)], reason: Option<&str>) {
        let offers = self.offers(choices);
        let current = self.d.s(key);
        if let Some(next) = self.menu(ui, key, labels, (current, offers), reason) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    /// A menu of `offers` that shows `current`: the value picked, when it is another one. A value that isn't offered
    /// stays listed while it is held, so that what the export is asked for shows.
    fn menu(
        &self,
        ui: &mut Ui,
        key: &str,
        [label, name]: [String; 2],
        (current, mut offers): (String, Vec<Offer>),
        reason: Option<&str>,
    ) -> Option<String> {
        if !offers.iter().any(|offer| offer.value == current) {
            offers.push(Offer { value: current.clone(), caption: current.clone(), reason: None });
        }
        let entry = |offer: &Offer| {
            let entry = Entry::new(offer.value.clone(), offer.caption.clone());
            match &offer.reason {
                Some(reason) => entry.disabled_reason(reason.clone()),
                None => entry,
            }
        };
        let entries: Vec<Entry<String>> = offers.iter().map(entry).collect();
        let mut picked = None;
        let field = stated(Field::new(label).id_salt(("pdf_export_field", key)), reason);
        focusable(ui, self.wanted, key, |ui| {
            field.show(ui, |ui, _| {
                let select = Select::new(name.clone(), Bind::given(current.clone()), &entries).keeps_name(true).id_salt(("pdf_export_select", key));
                picked = select.show(ui).events.committed().cloned();
            });
        });
        picked.filter(|next| *next != current)
    }

    /// Mirrors into `settings` what the shared dialog's rows go by, after a row of the app's changed it. The rest of
    /// what a new standard brings follows once the pass is over (`model::settle`).
    fn mirror(&self, settings: &mut PdfSettings) {
        let ours = model::settings(self.d);
        (settings.standard, settings.compatibility) = (ours.standard, ours.compatibility);
        // Compress Text and Line Art is the shared dialog's own row.
        let compress_text = settings.compression.compress_text;
        settings.compression = CompressionSettings { compress_text, ..ours.compression };
        settings.output.destination = if settings.output.conversion == ours.output.conversion { ours.output.destination } else { String::new() };
    }

    fn standard(&mut self, ui: &mut Ui) {
        let offers = self.facts.report.standards.iter();
        let offers = offers.map(|(id, name, _)| Offer { value: id.clone(), caption: name.clone(), reason: None }).collect();
        let current = self.d.s("standard");
        let locked = self.facts.locked.as_deref();
        if let Some(next) = self.menu(ui, "standard", ["Standard", "Standard"].map(|s| self.tr(s)), (current.clone(), offers), locked) {
            self.d.fields.insert("standard".into(), json!(next));
        }
        if current == "x3" {
            note(ui, &self.tr("RGB colors are converted to the CMYK of the output intent."));
        }
    }

    fn compatibility(&mut self, ui: &mut Ui) {
        let standards = &self.facts.report.standards;
        let versions = |id: &str| standards.iter().find(|(known, ..)| known == id).map(|(_, name, versions)| (name.as_str(), versions.as_slice()));
        let (_, every) = versions("none").unwrap_or_default();
        let (name, taken) = versions(&self.d.s("standard")).unwrap_or_default();
        let refused = self.tr("{standard} files can't have this version.").replace("{standard}", name);
        let offer = |version: &String| {
            let reason = (!taken.contains(version)).then(|| refused.clone());
            Offer { value: version.clone(), caption: format!("PDF {version}"), reason }
        };
        let offers = every.iter().map(offer).collect();
        let current = model::settings(self.d).compatibility.id().to_owned();
        let labels = ["Compatibility", "Compatibility"].map(|s| self.tr(s));
        if let Some(next) = self.menu(ui, "compatibility", labels, (current, offers), self.facts.locked.as_deref()) {
            self.d.fields.insert("compatibility".into(), json!(next));
        }
    }

    /// The row `leaf` of the images of `class`. The three classes have the same rows, so each control's name says its
    /// class after the visible label.
    fn image_row(&mut self, ui: &mut Ui, class: &str, leaf: &str) {
        let Some((_, caption)) = PDF_IMAGE_CLASSES.into_iter().find(|(id, _)| *id == class) else { return };
        let caption = self.tr(caption);
        let labels = |label: String| [label.clone(), format!("{label}, {caption}")];
        let kept = (self.d.s(&format!("{class}Downsample")) == "none").then(|| self.tr("Images aren't downsampled."));
        match leaf {
            "downsample" => self.choose(ui, &format!("{class}Downsample"), labels(self.tr("Downsampling")), &DOWNSAMPLING, None),
            "ppi" => self.number(ui, &format!("{class}Ppi"), labels(self.tr("Resolution (ppi)")), kept.as_deref()),
            "abovePpi" => self.number(ui, &format!("{class}Above"), labels(self.tr("For images above (ppi)")), kept.as_deref()),
            "compression" => {
                let listed = &self.facts.report.mono_codecs;
                let mono: Vec<(&str, &str)> = MONO_CODECS.into_iter().filter(|(id, _)| listed.iter().any(|known| known == id)).collect();
                let codecs: &[(&str, &str)] = if class == "mono" { &mono } else { &IMAGE_CODECS };
                self.choose(ui, &format!("{class}Compression"), labels(self.tr("Compression")), codecs, None);
            }
            "quality" => {
                let lossless = (self.d.s(&format!("{class}Compression")) == "zip").then(|| self.tr("ZIP keeps every pixel as it is."));
                self.choose(ui, &format!("{class}Quality"), labels(self.tr("Quality")), &QUALITIES, lossless.as_deref());
            }
            _ => {}
        }
    }

    /// The text field of the number `key`, whose name is `name`. It keeps what is typed, so that a value that doesn't
    /// read is refused rather than replaced.
    fn number(&mut self, ui: &mut Ui, key: &str, [label, name]: [String; 2], reason: Option<&str>) {
        let now = self.d.s(key);
        let mut typed = None;
        let row = stated(Field::new(label).id_salt(("pdf_export_field", key)), reason);
        focusable(ui, self.wanted, key, |ui| {
            row.show(ui, |ui, _| {
                let field = TextField::new(name.clone(), Bind::given(now.clone())).keeps_name(true).width_chars(PPI_CHARS);
                typed = field.id_salt(("pdf_export_text", key)).show(ui).events.landed().cloned();
            });
        });
        if let Some(next) = typed.filter(|next| *next != now) {
            self.d.fields.insert(key.into(), json!(next));
        }
    }

    fn destination(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let offers = self.facts.destinations.iter();
        let offers = offers.map(|(value, caption)| Offer { value: value.clone(), caption: caption.clone(), reason: None }).collect();
        let reason = self.ruled_out("output.destination", settings);
        let labels = ["Destination", "Destination"].map(|s| self.tr(s));
        if let Some(next) = self.menu(ui, "destination", labels, (self.d.s("destination"), offers), reason.as_deref()) {
            self.d.fields.insert("destination".into(), json!(next));
        }
        if reason.is_none() && settings.standard.is_pdfx() && self.d.s("destination") == cms::SRGB {
            note(ui, &self.tr("PDF/X files are CMYK: the sRGB destination is left out."));
        }
        // A remembered destination that isn't loaded.
        if let Some(gone) = self.d.fields.get("destinationNote").and_then(Value::as_str) {
            Text::new(gone.to_owned()).sizing(Sizing::FillWidth).show(ui);
        }
    }

    fn simulate_overprint(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let reason = self.ruled_out("simulateOverprint", settings);
        self.flag(ui, "simulateOverprint", "Simulate Overprint", reason.as_deref());
        match reason {
            Some(reason) => note(ui, &reason),
            None if self.d.b("simulateOverprint") => self.facts.simulated.iter().for_each(|text| note(ui, text)),
            None => {}
        }
        if let Some(text) = &self.facts.spot_transparency {
            note(ui, text);
        }
    }

    /// Which profiles the file carries: a policy the conversion rules out is greyed with the reason. Where the standard
    /// decides, the whole row is, and shows what the file gets, whatever the field holds.
    fn profiles(&mut self, ui: &mut Ui, settings: &PdfSettings) {
        let rules = self.rules(settings);
        let mut offers = self.offers(&POLICIES);
        offers.retain(|offer| offer.value.is_empty() || self.facts.report.profiles.contains(&offer.value));
        for offer in &mut offers {
            let rule = rules.iter().find(|rule| rule.key == "output.profiles" && rule.value == Some(offer.value.as_str()));
            offer.reason = rule.map(|rule| self.tr(&rule.reason));
        }
        let whole = self.ruled_out("output.profiles", settings);
        let shown = match (&whole, standard_of(settings).flattens()) {
            (None, _) => self.d.s("profiles"),
            (Some(_), true) => "none".to_owned(),
            (Some(_), false) => String::new(),
        };
        let labels = ["Profile Inclusion Policy", "Profile Inclusion Policy"].map(|s| self.tr(s));
        if let Some(next) = self.menu(ui, "profiles", labels, (shown, offers), whole.as_deref()) {
            self.d.fields.insert("profiles".into(), json!(next));
        }
    }

    /// The flattener presets and Custom…, with what the choice means for these pages.
    fn flattener(&mut self, ui: &mut Ui) {
        let custom = self.custom_flattener();
        let offers = self.facts.flatteners.iter().map(|(id, name)| Offer { value: id.clone(), caption: name.clone(), reason: None });
        let own = custom.then(|| Offer { value: CUSTOM_FLATTENER.to_owned(), caption: self.tr(CUSTOM_FLATTENER), reason: None });
        let offers = offers.chain(own).collect();
        let current = if custom { CUSTOM_FLATTENER.to_owned() } else { self.d.s("flatten") };
        let labels = ["Transparency Flattener", "Transparency Flattener"].map(|s| self.tr(s));
        if let Some(next) = self.menu(ui, "flatten", labels, (current, offers), None) {
            self.d.fields.insert("flatten".into(), json!(next));
        }
        if clicked(&Button::new(self.tr("Custom\u{2026}")).id_salt("pdf_export_custom_flattener").show(ui)) {
            self.actions.push(Action::CustomFlattener);
        }
        flattener_choice::show_note(ui, "pdf_export", self.facts.flattener_note.clone());
    }

    /// The text field of `key`.
    fn text(&mut self, ui: &mut Ui, key: &str, label: &str, described: &str, limit: Option<usize>, reason: Option<&str>) {
        let label = self.tr(label);
        let now = self.d.s(key);
        let mut typed = None;
        let row = stated(Field::new(label.clone()).id_salt(("pdf_export_field", key)), reason);
        focusable(ui, self.wanted, key, |ui| {
            row.show(ui, |ui, _| {
                let mut field = TextField::new(label.clone(), Bind::given(now.clone())).id_salt(("pdf_export_text", key)).limit(limit);
                if reason.is_none() {
                    field = field.description(described);
                }
                typed = field.show(ui).events.landed().cloned();
            });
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
            let on = !every_page(self.d);
            if let Some(range) = focusable(ui, self.wanted, RANGE, |ui| self.either(ui, RANGE, "Pages", ["All", "Range"], on)) {
                self.d.fields.insert("pages".into(), json!(if range { "" } else { "all" }));
            }
            let all = every_page(self.d);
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
            self.choose(ui, "view", [self.tr("View:"), self.tr("View:")], &VIEWS, view.as_deref());
            self.choose(ui, "pageLayout", [self.tr("Layout:"), self.tr("Layout:")], &LAYOUTS, layout.as_deref());
            self.flag(ui, "fullScreen", "Open in Full Screen Mode", None);
            for reason in [&view, &layout].into_iter().flatten() {
                note(ui, reason);
            }
        });
        let title = self.tr("Layers");
        group(ui, "layers", &title, |ui| {
            self.choose(ui, "layers", [self.tr("Export Layers:"), self.tr("Export Layers:")], &LAYERS, None);
            if let Some(reason) = &layers {
                note(ui, reason);
            }
        });
        let title = self.tr("Include");
        let linkless = self.ruled_out("hyperlinks", settings);
        group(ui, "include", &title, |ui| {
            self.flag(ui, "bookmarks", "Bookmarks", None);
            self.flag(ui, "hyperlinks", "Hyperlinks", linkless.as_deref());
            if let Some(reason) = &linkless {
                note(ui, reason);
            }
            self.flag(ui, "guides", "Visible Guides and Grids", None);
            let no_hidden = self.facts.no_hidden.as_deref();
            self.flag(ui, "includeHiddenSpreads", "Include Hidden Spreads", no_hidden);
        });
        let title = self.tr("Accessibility");
        group(ui, "accessibility", &title, |ui| {
            self.flag(ui, "tagged", "Tagged PDF", tagged.as_deref());
            if let Some(reason) = &untagged {
                note(ui, reason);
            }
        });
        if !self.facts.book && !self.facts.editor {
            let title = self.tr("Standard");
            let none = (settings.standard == Standard::None).then(|| self.tr("Choose a standard first."));
            let none = none.or_else(|| self.ruled_out("onStandardFailure", settings));
            group(ui, "standard", &title, |ui| {
                self.flag(ui, "askStandard", "Ask when a file doesn't meet the standard", none.as_deref());
                if let Some(reason) = &none {
                    note(ui, reason);
                }
            });
        }
    }

    /// What the held preset is for, while the settings are the preset's.
    fn description(&self, ui: &mut Ui) {
        let Some(row) = self.d.pdf_presets.get(&self.d.s("preset")).filter(|_| !model::modified(self.d)) else { return };
        let Some(text) = row.description.as_deref() else { return };
        let text = if row.source == Source::BuiltIn { self.tr(text) } else { text.to_owned() };
        let mut shown: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(DESCRIPTION_CHARS + 1).collect();
        if shown.chars().count() > DESCRIPTION_CHARS {
            shown.pop();
            shown.push('\u{2026}');
        }
        note(ui, &shown);
    }

    /// The manager, a print provider's file, and the settings kept with the document.
    fn presets(&mut self, ui: &mut Ui) {
        let title = self.tr("Presets");
        group(ui, "presets", &title, |ui| {
            Row::new().id_salt("pdf_export_presets").show(ui, |ui, _| {
                for (id, label, action) in
                    [("manage", "Manage Presets\u{2026}", Action::ManagePresets), ("load", "Load Job Options\u{2026}", Action::LoadJobOptions)]
                {
                    if clicked(&Button::new(self.tr(label)).id_salt(("pdf_export_button", id)).show(ui)) {
                        self.actions.push(action);
                    }
                }
            });
            if !self.facts.book {
                self.flag(ui, KEEP, "Keep these settings with the document", None);
            }
        });
    }

    fn output(&mut self, ui: &mut Ui, settings: &PdfSettings) {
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

    /// Check Before Export: what the file is for, and what to fix before.
    fn check(&mut self, ui: &mut Ui) {
        let facts = self.facts;
        let Some(shown) = facts.check.as_ref() else { return };
        let title = self.tr("Check Before Export");
        let mut pressed = None;
        group(ui, "check", &title, |ui| {
            let inferred = shown.found.as_ref().map(|found| found.workflow.clone());
            let current = Some(self.d.s(check::WORKFLOW)).filter(|chosen| !chosen.is_empty()).or(inferred);
            if let Some(current) = current {
                let label = self.tr("Check For:");
                let offers = self.offers(&check::WORKFLOWS);
                if let Some(next) = self.menu(ui, check::WORKFLOW, [label.clone(), label], (current, offers), None) {
                    self.d.fields.insert(check::WORKFLOW.into(), json!(next));
                }
            }
            pressed = pressed.take().or(check::rows(ui, self.lang, shown, facts.report.refused.is_some()));
        });
        self.actions.extend(pressed.map(Action::Check));
    }

    fn advanced(&mut self, ui: &mut Ui) {
        let reason = (!self.facts.overrides).then(|| self.tr("No spread has a flattening override."));
        self.flag(ui, "ignoreSpreadOverrides", "Ignore Spread Overrides", reason.as_deref());
        if let Some(reason) = reason {
            note(ui, &reason);
        }
        self.flag(ui, "spotOverlapsToProcess", "Convert spot color overlaps to process", None);
    }
}

impl PdfExportHost for Host<'_> {
    fn before(&mut self, ui: &mut Ui, section: PdfSection, settings: &mut PdfSettings) {
        match section {
            PdfSection::General if self.facts.editor => {}
            PdfSection::General => {
                self.description(ui);
                self.pages(ui, settings);
            }
            PdfSection::Security if self.facts.editor => note(ui, &self.tr("Passwords and permissions are not saved in presets.")),
            PdfSection::Advanced => {
                note(ui, &self.tr("From that share on, every glyph of the font is embedded (not the complete font file)."));
                if settings.standard.flattens() && settings.advanced.font_subset_percent < 100.0 {
                    note(ui, &self.tr("PDF/X-1a and PDF/X-3 files hold only the characters used, whatever the share."));
                }
            }
            PdfSection::Summary => self.check(ui),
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
            // The editor has no artboards group for these rows to stand in the place of.
            PdfSection::General if self.facts.editor => self.general(ui, settings),
            PdfSection::General => self.presets(ui),
            PdfSection::Compression => {
                let title = self.tr("Placed Images");
                group(ui, "placed", &title, |ui| self.flag(ui, "cropToFrames", "Crop Image Data to Frames", None));
            }
            PdfSection::Output => self.output(ui, settings),
            PdfSection::Advanced => self.advanced(ui),
            _ => {}
        }
    }

    fn replaces(&self, path: &str) -> bool {
        OWN_ROWS.contains(&path) || OWN_GROUPS.contains(&path)
    }

    fn replacement(&mut self, ui: &mut Ui, path: &str, settings: &mut PdfSettings) {
        match path {
            "marks" => {
                let title = self.tr("Marks and Bleeds");
                group(ui, "marks", &title, |ui| marks_bleed::show(ui, self.d, self.lang));
            }
            // The app's page rows name pages of a document in sections.
            "artboards" => self.general(ui, settings),
            "standard" => self.standard(ui),
            "compatibility" => self.compatibility(ui),
            "output.destination" => {
                self.destination(ui, settings);
                self.simulate_overprint(ui, settings);
            }
            "output.profiles" => self.profiles(ui, settings),
            "flattenerPreset" => self.flattener(ui),
            _ => match path.strip_prefix("compression.").and_then(|row| row.split_once('.')) {
                Some((class, leaf)) => self.image_row(ui, class, leaf),
                None => return,
            },
        }
        self.mirror(settings);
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
        let own = OWN_ROWS.contains(&path) || OWN_GROUPS.contains(&path);
        let left_out = own || NOT_OFFERED.contains(&path) || (self.facts.editor && path.starts_with("security."));
        !left_out && (path != "viewAfterSaving" || self.facts.viewer)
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
                PdfHostDifference::new(section(at).unwrap_or_default(), label, self.value_text(key))
            })
            .collect()
    }

    fn setting_lines(&self, _: &PdfSettings) -> Vec<PdfHostSetting> {
        let mut lines = vec![
            PdfHostSetting::new(self.tr("Standard"), self.value_text("standard")),
            PdfHostSetting::new(self.tr("Compatibility"), self.value_text("compatibility")),
        ];
        // The preset's options that have no row are in the export all the same.
        if let Some(extras) = self.d.fields.get(model::EXTRAS).and_then(Value::as_object) {
            let said: Vec<String> = extras.iter().map(|(key, value)| format!("{key}: {value}")).collect();
            lines.push(PdfHostSetting::new(self.tr("Also set by the preset"), said.join(", ")));
        }
        if self.facts.editor {
            return lines;
        }
        let pages = super::pdf_export_pages(self.d).unwrap_or_else(|| self.tr("All"));
        let set = |key: &str| self.tr(if self.d.s(key).is_empty() { "none" } else { "set" });
        lines.extend([
            PdfHostSetting::new(self.tr("Pages"), pages),
            PdfHostSetting::new(self.tr("Export As"), self.tr(if self.d.b("spreads") { "Spreads" } else { "Pages" })),
            PdfHostSetting::new(self.tr("Open password"), set("openPassword")),
            PdfHostSetting::new(self.tr("Permissions password"), set("permissionsPassword")),
        ]);
        lines
    }
}

/// The rows the shared dialog's words are replaced by.
fn word_rows(lang: &str, editor: bool, check: Option<&Shown>) -> WordRows {
    let words = WORDS
        .iter()
        .filter(|(id, _)| !editor || *id != TITLE)
        .chain(editor.then_some(&(TITLE, EDITOR_TITLE)))
        .filter_map(|(id, text)| PdfExportWords::word(id).map(|word| (word, *text)));
    let rows = words.fold(WordRows::new(), |rows, (word, text)| rows.row(word, tr(lang, text)));
    let rows = match PdfExportWords::word(SUMMARY).zip(check::section_name(lang, check)) {
        Some((word, name)) => rows.row(word, name),
        None => rows,
    };
    // The row makes new presets only.
    match PresetWords::word(NAME_TAKEN).filter(|_| !editor) {
        Some(word) => rows.row(word, tr(lang, "A preset with this name already exists. To replace it, use Edit\u{2026} in the preset manager.")),
        None => rows,
    }
}

/// The presets as the shared dialog's settings: those it lists as built in, which its row neither renames nor deletes,
/// and the user's. A merge of documents takes only those that set no standard.
fn presets(d: &Dialog, facts: &Facts) -> [Vec<PdfPreset>; 2] {
    let mut lists = [Vec::new(), Vec::new()];
    for row in d.pdf_presets.rows() {
        // An editor compares with the first one, the command's defaults.
        if facts.editor && row.source == Source::Document {
            continue;
        }
        let draft = model::filled_with(&row.settings, d);
        if facts.locked.is_some() && draft.s("standard") != "none" {
            continue;
        }
        // The user's `[Default]` is changed and deleted in the manager.
        let own = row.source == Source::User && row.name != DEFAULT_PDF_PRESET;
        lists[usize::from(own)].push(PdfPreset { name: row.name.clone(), description: String::new(), settings: model::settings(&draft) });
    }
    lists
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
    dialog_presets::refresh(app, &mut d);
    let lang = app.ui.language.clone();
    let opening = crate::dialogs::framework::opening(ctx, ID);
    let first = first_pass(ctx, opening);
    let profiles = Profiles::read();
    let facts = Facts::of(app, ctx, &d, &profiles);
    let before = d.clone();
    let taken = Cell::new(false);
    let wanted = Wanted { row: wanted_row(&before), taken: &taken };

    let intents = profiles.others();
    let [built_in, saved] = presets(&d, &facts);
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

    // The name and description, in the preset editor.
    let mut draft = facts.editor.then(|| {
        let mut draft = PresetDraft::default();
        (draft.name, draft.description) = (d.s(editor::NAME), d.s(editor::DESCRIPTION));
        draft
    });

    let direction = if crate::i18n::is_rtl(&lang) { Direction::Rtl } else { Direction::Ltr };
    let mut host = Host { lang: &lang, d: &mut d, facts: &facts, actions: Vec::new(), applied: None, wanted };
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
                    |env| env.words = Some(WordsOverride::Overlay(word_rows(&lang, facts.editor, facts.check.as_ref()))),
                    |ui| {
                        if !enabled {
                            ui.disable();
                        }
                        let mut dialog = PdfExportDialog::new("DesignCraft", Bind::bound(&mut settings))
                            .builtin_presets(&built_in)
                            .saved_presets(&saved)
                            .preset(before.s("preset"))
                            .chosen_preset(Bind::bound(&mut chosen))
                            .section(Bind::bound(&mut section))
                            .password_switches(Bind::bound(&mut switches))
                            .profiles(&intents)
                            .catalog(&profiles)
                            // A blank destination is the working CMYK, in a document of either mode.
                            .color_mode(ColorMode::Cmyk)
                            .host_warnings(&facts.report.warnings)
                            .ok_enabled(enabled)
                            // Export is answered by `confirm`, which keeps the dialog open when it refuses.
                            .hold_ok(true)
                            .host(&mut host);
                        if !status.is_empty() && !elsewhere && !merge_note {
                            dialog = dialog.refusal((Label::from(tr(&lang, &status).to_owned()), opened_with.clone()));
                        }
                        if let Some(draft) = &mut draft {
                            dialog = dialog
                                .mode(PdfExportMode::PresetEditor)
                                .preset_draft(Bind::bound(draft))
                                .check_name(|typed| editor::name_error(&before, typed));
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
    if let Some(draft) = draft {
        d.fields.insert(editor::NAME.into(), json!(draft.name));
        d.fields.insert(editor::DESCRIPTION.into(), json!(draft.description));
    }
    let edited = settings != opened_with || d.fields != before.fields || applied.is_some();
    let shown_section = PdfSection::ALL.into_iter().zip(SECTIONS).find(|(known, _)| *known == section).map_or("general", |(_, id)| id);
    d.fields.insert("section".into(), json!(shown_section));
    // A row that wasn't drawn yet keeps its turn, until the user goes on elsewhere.
    if taken.get() || edited || shown_section != before.s("section") {
        d.focus_field = None;
    }
    let protection = model::protection(&d);
    model::write(&mut d, &opened_with, &settings);
    // The pattern starts each opening with the switches off; those of the draft show from its second pass. Its Reset turns
    // them off too, also where there is no preset to go back to and nothing else changes: only the box itself, which is in
    // Security, stops asking for a password.
    if first {
        ctx.request_repaint();
    } else {
        for (key, on) in PASSWORD_SWITCHES.into_iter().zip([switches.open, switches.permissions]) {
            if on != before.b(key) && (on || shown_section == "security") {
                d.fields.insert(key.into(), json!(on));
            }
        }
    }
    let chosen_again = ["standard", "compatibility", "colorConversion"].iter().any(|key| d.fields.get(*key) != before.fields.get(*key));
    if applied.is_some() || chosen_again {
        // The pattern has cleared the passwords already; what is removed here is said.
        model::protect(&mut d, protection);
    }
    if let Some(name) = &applied {
        // A preset fits together as it is.
        dialog_presets::apply(&mut d, name);
    } else if chosen_again {
        model::settle(&mut d);
    }
    if edited {
        after_edit(ctx, &lang, &mut d, &before);
    }
    if let Some(name) = &applied {
        match dialog_presets::applied(&lang, &d, name, &before.s("preset")) {
            Ok(said) => announce(ctx, said, Politeness::Polite),
            Err(said) => {
                d.fields.insert("status".into(), json!(said));
                d.announce_status = true;
            }
        }
    }
    if let Some(lost) = model::unprotected(&mut d, &lang) {
        add_status(&mut d, lost);
        ctx.request_repaint();
    }
    if std::mem::take(&mut d.announce_status) {
        let said = d.s("status");
        if !said.is_empty() {
            announce(ctx, tr(&lang, &said).to_owned(), Politeness::Polite);
        }
    }

    let custom = d.fields.get("flatten").filter(|flatten| flatten.is_object() || flatten.as_str().is_some_and(|name| !name.is_empty())).cloned();
    app.ui.dialog = Some(d);
    if !shown.presets.is_empty() {
        dialog_presets::carry_out(app, shown.presets, &before.s("preset"));
        ctx.request_repaint();
        return;
    }
    if shown.held.is_some() {
        // Refused, it is open again with the reason, or another dialog asks something first.
        let _ = crate::dialogs::confirm(app);
        ctx.request_repaint();
    } else if shown.closed.is_some() {
        crate::dialogs::cancel(app);
    } else if shown.save_summary.is_some() {
        report(app, "app.saveExportSummary", json!({}));
    } else if let Some(action) = actions.first() {
        let (id, params) = match action {
            Action::LoadProfile => ("app.loadExportProfile", json!({})),
            Action::InkManager => ("app.inkManager", json!({})),
            Action::ManagePresets => {
                ("app.managePresets", json!({"kind": PdfExportOutput::ID, "select": app.ui.dialog.as_ref().map(|d| d.s("preset"))}))
            }
            Action::LoadJobOptions => ("app.importPresets", json!({"kind": PdfExportOutput::ID})),
            Action::Check(id) if id == check::ESTIMATE => ("app.exportCheckEstimate", json!({})),
            Action::Check(id) => ("app.exportCheckAction", json!({"id": id})),
            Action::CustomFlattener => ("app.flattenerPresetOptions", json!({"custom": custom.unwrap_or_else(|| json!({}))})),
        };
        report(app, id, params);
    }
    if app.ui.dialog.is_none() {
        crate::dialogs::framework::closed(ctx);
    }
}

/// Shows `message` before what the status says, if anything, and has it announced.
pub(super) fn add_status(d: &mut Dialog, message: String) {
    let status = d.s("status");
    d.fields.insert("status".into(), json!(if status.is_empty() { message } else { format!("{message} {status}") }));
    d.announce_status = true;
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
