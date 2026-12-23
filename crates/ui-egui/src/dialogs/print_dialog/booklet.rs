//! The sections of the Print dialog as a booklet has them: what Print Booklet's "Print Settings…" shows.
//!
//! The draft is a [`Dialog`] with the id [`ID`] and the Print dialog's fields. It lists only the rows a booklet has a use for;
//! the pages, the paper, the printer, Copies and Two-sided are Print Booklet's own. It stores nothing: [`settings`] is what OK
//! gives back. craft-print's `PrintMode::Settings` (craft-libs#10683) can show the same rows once it is pinned.

use craft_ui::patterns::form_dialogs::{Param, ParamKind, ParamRows, open_fields};
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Scroll, ShowContainer as _, announce};
use craft_ui_widgets::layout_components::{Row, Stack};
use designcraft_engine::cmd::booklet_settings;
use egui::Ui;
use serde_json::{Map, Value, json};

use super::{DOCUMENT, PRINT_SECTIONS, SectionSpec, advanced, color, edited, general, host, marks_bleed, print_seed, refusal, settings_params};
use crate::DesignApp;
use crate::dialogs::framework::{body_room, section_list};
use crate::dialogs::{Dialog, doc_unit, marks_bleed as shared};
use crate::i18n::tr;

/// The draft's id.
pub(in crate::dialogs) const ID: &str = "printBookletSettings";

/// The printer's own options in a job's parameters. They are for one printer.
pub(in crate::dialogs) const DRIVER_OPTIONS: &str = "driverOptions";

/// The rows a booklet has a use for, besides those of Marks and Bleed and the printer's own options.
const ROWS: [&str; 9] = ["collate", "sequence", "reverseOrder", "printBlankPages", "layers", "nonPrinting", "guidesOn", "guidesNote", "colorMode"];

/// The settings Print Booklet has controls of its own for.
const OWN: [&str; 3] = ["printer", "copies", "duplex"];

const COLORS: &str = "A booklet prints in its own colors or in gray.";

/// A draft on `settings` ([`settings`]) for the active document and `printer`.
pub(in crate::dialogs) fn open(app: &DesignApp, settings: &Map<String, Value>, printer: &str) -> Dialog {
    let mut d = Dialog::new(super::ID, json!({"printer": printer}));
    d.id = ID.to_owned();
    d.unit = doc_unit(app);
    shared::open(&mut d, app.session.active().map(|st| &*st.doc));
    d.fields.insert(DOCUMENT.into(), crate::object_style_dialog::document_key(app));
    print_seed(&mut d, &Value::Object(settings.clone()));
    if let Some(options) = settings.get(DRIVER_OPTIONS).filter(|options| options.is_object()) {
        d.fields.insert(DRIVER_OPTIONS.into(), options.clone());
    }
    d
}

/// The `file.print` settings the draft stands for that a booklet uses.
pub(in crate::dialogs) fn settings(d: &Dialog) -> Map<String, Value> {
    let params = settings_params(d);
    let mut used = params.as_object().map(booklet_settings).unwrap_or_default();
    used.retain(|key, value| !value.is_null() && !OWN.contains(&key.as_str()));
    used
}

/// The guides a booklet with `settings` prints: those the canvas shows, when the settings ask for any.
pub(in crate::dialogs) fn guides(app: &DesignApp, settings: &Map<String, Value>) -> Option<Value> {
    settings.get("guides").is_some_and(general::asks_for_guides).then(|| general::shown_guides(app))
}

/// Why the draft's settings can't be used; the section at fault is shown.
pub(in crate::dialogs) fn check(d: &mut Dialog) -> Option<String> {
    let (section, why) = if matches!(color::mode(d).as_str(), "unchanged" | "gray") {
        let (spec, why) = refusal(d)?;
        (spec.id, why)
    } else {
        ("output", COLORS.to_owned())
    };
    d.fields.insert("section".into(), json!(section));
    Some(why)
}

/// A document's or a preset's print settings, as a booklet can use them.
#[derive(Clone, Debug, Default)]
pub(in crate::dialogs) struct Stored {
    /// Those a booklet uses.
    pub(in crate::dialogs) settings: Map<String, Value>,
    /// The names of those it has no use for.
    pub(in crate::dialogs) unused: Vec<String>,
    /// Those this build can't use, each named with the reason.
    pub(in crate::dialogs) refused: Vec<String>,
}

/// The active document's stored print settings.
pub(in crate::dialogs) fn stored(app: &mut DesignApp) -> Stored {
    let stored = super::settings::stored(app);
    sorted(app, &stored)
}

/// The settings `preset` of a print preset.
pub(in crate::dialogs) fn of_preset(app: &DesignApp, preset: &Map<String, Value>) -> Stored {
    sorted(app, preset)
}

/// `given` as "Print Settings…" shows it, so the booklet prints what the dialog says.
fn sorted(app: &DesignApp, given: &Map<String, Value>) -> Stored {
    // Print Booklet has a printer of its own.
    let given = &super::presets::without_printer(given);
    let (usable, refused) = super::settings::shown_by(&app.session, &open(app, &Map::new(), ""), given);
    let mut sorted = Stored { settings: booklet_settings(&usable), ..Stored::default() };
    for key in usable.keys().filter(|key| !sorted.settings.contains_key(*key)) {
        sorted.unused.push(key.clone());
    }
    for (key, why) in refused {
        // A setting the booklet leaves out anyway can't stop it.
        let used = given.get(&key).is_some_and(|value| !booklet_settings(&Map::from_iter([(key.clone(), value.clone())])).is_empty());
        if used { sorted.refused.push(why) } else { sorted.unused.push(key) }
    }
    sorted
}

/// Makes the draft consistent before it is shown and takes the printer's answers. Called once a pass.
pub(in crate::dialogs) fn settle(app: &DesignApp, ctx: &egui::Context, d: &mut Dialog) {
    shared::settle(d);
    color::adopt_grayscale(d);
    #[cfg(unix)]
    {
        let (printer, spooler) = (d.s("printer"), app.print_dialog.spooler);
        for failed in d.print_queue.poll(ctx, &printer, &spooler) {
            announce(ctx, tr(&app.ui.language, failed).to_owned(), Politeness::Polite);
        }
    }
    #[cfg(not(unix))]
    let _ = (app, ctx);
}

fn is_heading(row: &Param) -> bool {
    matches!(row.kind, ParamKind::Section)
}

/// The rows of `spec` a booklet has a use for, with the headings that stand over one; none for a section without such rows.
fn rows(app: &mut DesignApp, d: &Dialog, spec: &SectionSpec) -> Vec<Param> {
    if spec.id == marks_bleed::SECTION.id {
        return shared::rows_of(&app.ui.language, d, false);
    }
    let used = |key: &str| ROWS.contains(&key) || advanced::keyword_of(key).is_some() || key.starts_with("printerOptions.");
    let mut rows: Vec<Param> = Vec::new();
    for row in (spec.rows)(app, d) {
        if is_heading(&row) {
            // A heading without rows gives way to the next one.
            if rows.last().is_some_and(is_heading) {
                rows.pop();
            }
            rows.push(row);
        } else if used(&row.key) {
            rows.push(row);
        }
    }
    if rows.last().is_some_and(is_heading) {
        rows.pop();
    }
    let why = tr(&app.ui.language, COLORS);
    rows.into_iter()
        .map(|row| {
            if row.key == "colorMode" {
                ["rgb", "cmyk", "separations"].into_iter().fold(row, |row, id| row.disabled_option(id, why.to_owned()))
            } else {
                row
            }
        })
        .collect()
}

/// Shows the list of sections and the rows of the chosen one over the draft.
pub(in crate::dialogs) fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.clone();
    let sections: Vec<(&'static SectionSpec, Vec<Param>)> =
        PRINT_SECTIONS.iter().map(|spec| (spec, rows(app, d, spec))).filter(|(_, rows)| !rows.is_empty()).collect();
    let listed: Vec<(&str, String)> = sections.iter().map(|(spec, _)| (spec.id, tr(&lang, spec.label).to_owned())).collect();
    let current = d.s("section");
    let Some(at) = sections.iter().position(|(spec, _)| spec.id == current).or((!sections.is_empty()).then_some(0)) else { return };
    let Some((spec, rows)) = sections.into_iter().nth(at) else { return };
    Row::new().id_salt("booklet_print_settings").fill_width().show(ui, |ui, _| {
        Stack::new().id_salt("booklet_print_sections").show(ui, |ui, _| {
            if let Some(picked) = section_list(ui, "booklet_print_sections", tr(&lang, "Sections").to_owned(), &listed, spec.id) {
                d.fields.insert("section".into(), json!(picked));
                ui.ctx().request_repaint();
            }
        });
        let room = body_room(ui);
        Stack::new().id_salt(("booklet_print_section", spec.id)).fill_width().scroll(Scroll::vertical()).room_height(room).show(ui, |ui, _| {
            section(app, ui, d, spec, rows.clone());
        });
    });
}

/// Shows `rows`, of the section `spec`, and puts what the user did into the draft.
fn section(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, spec: &SectionSpec, mut rows: Vec<Param>) {
    let lang = app.ui.language.clone();
    let mut fields = host::fields_of(d);
    for row in &mut rows {
        host::show_value(row, d, &mut fields);
    }
    open_fields(&rows, &mut fields);
    let out = ParamRows::new(tr(&lang, spec.label).to_owned(), &rows, Bind::given(fields.clone())).show(ui);
    let before = d.clone();
    if let Some(now) = out.values
        && host::write_back(d, &fields, &now)
    {
        edited(d);
        if let Some(said) = (spec.announcement)(&lang, &before, d) {
            announce(ui.ctx(), said, Politeness::Polite);
        }
        ui.ctx().request_repaint();
    }
    for id in out.actions {
        edited(d);
        (spec.action)(app, d, &id);
        ui.ctx().request_repaint();
    }
}
