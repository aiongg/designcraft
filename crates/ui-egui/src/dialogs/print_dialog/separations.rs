//! The Print dialog's rows for separations and film, in Output under the Color row: plates or a proof of
//! them, their resolution and screens, the inks, Flip and Negative, and Simulate Overprint.
//!
//! The dialog's fields have the names of the `file.print` keys. `inks` holds the job's own settings, its
//! `frequency` and `angle` as typed; the document's come from `file.printInks`, kept in `_inkList`. The
//! Screening menu (`screening`) stands for the frequencies and the resolution together and is no key of
//! its own. A setting stays in its field while the color mode has no use for it. The job's parameters
//! carry `inks`, `flip`, `negative` and `simulateOverprint` only where they apply, `plateResolution` and
//! `separationsOutput` always, and `dotShape` unless it is round; Save keeps the inks also where the job leaves them out ([`stored`]).

use std::collections::BTreeSet;

use craft_ui::patterns::form_dialogs::{DialogFields, FieldValue, Param, ParamKind};
use craft_ui::runtime::env::Label;
use designcraft_engine::cmd::{
    DEFAULT_PRINT_PLATE_RESOLUTION, PRINT_PLATE_RESOLUTIONS, PRINT_SCREEN_FREQUENCIES, PRINT_SCREEN_PRESETS, check_print_separations, simulate_note,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::host::choice;
use super::{color, preset_editor, print_choice, scope, seed_field};
use crate::DesignApp;
use crate::dialogs::{Dialog, ink_notes};
use crate::i18n::tr;

mod preparation;
pub(super) use preparation::placed_notes;

/// The `file.print` keys these rows write.
pub(super) const KEYS: [&str; 8] =
    ["inks", "allSpotsToProcess", "flip", "negative", "plateResolution", "separationsOutput", "simulateOverprint", "dotShape"];

/// The action of the Ink Manager… button.
const INK_MANAGER: &str = "inkManager";

/// `file.printInks`'s list for the job.
const LIST: &str = "_inkList";
/// The document's All Spots to Process, as last seen.
const DOCUMENT_ALL: &str = "_documentAllSpots";
/// What Simulate Overprint does to the document's spot inks, translated; null when there is nothing to say.
const OVERPRINT_NOTE: &str = "_overprintNote";
/// Whether All Spots to Process was stored with the document, so it stays the job's own.
const OWN_ALL: &str = "_ownAllSpots";
/// The Screening menu's choice the inks were last read as.
const SCREENING_SHOWN: &str = "_screening";
/// The draft's notes about its ink settings, which other settings make stale.
pub(super) const NOTES: [&str; 4] = [LIST, DOCUMENT_ALL, OWN_ALL, SCREENING_SHOWN];

const OUTPUTS: [(&str, &str); 2] = [("plates", "Plates"), ("proof", "Proof of the plates")];
const FLIPS: [(&str, &str); 4] = [("none", "None"), ("horizontal", "Horizontal"), ("vertical", "Vertical"), ("both", "Horizontal & Vertical")];

/// Why a proof takes no Simulate Overprint.
const NO_OVERPRINT: &str = "A proof prints only with Simulate Overprint off.";

/// How many inks the list shows before it scrolls.
const ROWS_SHOWN: u16 = 8;
/// How wide, in characters, the number fields of the list are.
const NUMBER_CHARS: u16 = 7;

/// An ink with a plate, as `file.printInks` lists it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Ink {
    name: String,
    /// `process`, `spot` or `other`.
    kind: String,
    print: bool,
    plate: Option<String>,
    frequency: Option<f64>,
    angle: f64,
}

/// What the job sets for one ink; the numbers as typed, empty for the document's.
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    ink: String,
    print: Option<bool>,
    frequency: String,
    angle: String,
    /// Its `dotShape`, empty for the job's.
    shape: String,
}

impl Entry {
    fn read(value: &Value) -> Self {
        let text = |key: &str| match value.get(key) {
            Some(Value::String(typed)) => typed.clone(),
            Some(Value::Number(n)) => n.to_string().trim_end_matches(".0").to_owned(),
            _ => String::new(),
        };
        Self {
            ink: value["ink"].as_str().unwrap_or_default().to_owned(),
            print: value["print"].as_bool(),
            frequency: text("frequency"),
            angle: text("angle"),
            shape: text("dotShape"),
        }
    }

    /// The entry of `file.print`'s `inks`; `None` when it sets nothing. A text that is no number goes along
    /// as it is, for the command to refuse.
    fn json(&self) -> Option<Value> {
        let mut out = Map::new();
        if let Some(print) = self.print {
            out.insert("print".into(), json!(print));
        }
        for (key, typed) in [("frequency", &self.frequency), ("angle", &self.angle)] {
            if !typed.trim().is_empty() {
                let whole = |n: f64| n.fract() == 0.0 && n.abs() < 1.0e9;
                let value = number(typed).map_or_else(|| json!(typed), |n| if whole(n) { json!(n as i64) } else { json!(n) });
                out.insert(key.into(), value);
            }
        }
        if !self.shape.is_empty() {
            out.insert("dotShape".into(), json!(self.shape));
        }
        if out.is_empty() {
            return None;
        }
        out.insert("ink".into(), json!(self.ink));
        Some(Value::Object(out))
    }

    /// Without the numbers and the shape `file.print` refuses.
    fn usable(mut self) -> Self {
        if !frequency_fits(&self.frequency) {
            self.frequency.clear();
        }
        if !angle_fits(&self.angle) {
            self.angle.clear();
        }
        if !preparation::is_shape(&self.shape) {
            self.shape.clear();
        }
        self
    }

    /// Whether it is about `ink` of `list`: by name, or a process ink in any case unless a spot has that name.
    fn is_for(&self, ink: &Ink, list: &[Ink]) -> bool {
        self.ink == ink.name
            || (ink.kind == "process" && self.ink.eq_ignore_ascii_case(&ink.name) && !list.iter().any(|other| other.name == self.ink))
    }
}

/// `typed` as a finite number, with a decimal point or comma.
fn number(typed: &str) -> Option<f64> {
    typed.trim().replace(',', ".").parse().ok().filter(|n: &f64| n.is_finite())
}

fn entries(inks: Option<&Value>) -> Vec<Entry> {
    inks.and_then(Value::as_array).into_iter().flatten().map(Entry::read).collect()
}

fn to_json(entries: &[Entry]) -> Value {
    entries.iter().filter_map(Entry::json).collect()
}

/// What the job sets for `ink` of `list`, added when it sets nothing yet.
fn entry_for<'a>(entries: &'a mut Vec<Entry>, ink: &Ink, list: &[Ink]) -> &'a mut Entry {
    let at = entries.iter().position(|entry| entry.is_for(ink, list)).unwrap_or_else(|| {
        entries.push(Entry { ink: ink.name.clone(), ..Entry::default() });
        entries.len() - 1
    });
    &mut entries[at]
}

/// The inks with a plate of their own.
fn list(d: &Dialog) -> Vec<Ink> {
    let inks: Vec<Ink> = d.fields.get(LIST).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    inks.into_iter().filter(|ink| ink.plate.as_deref() == Some(ink.name.as_str())).collect()
}

fn mode(d: &Dialog) -> String {
    d.fields.get("colorMode").and_then(Value::as_str).filter(|mode| !mode.is_empty()).unwrap_or("unchanged").to_owned()
}

fn proof(d: &Dialog) -> bool {
    d.s("separationsOutput") == "proof"
}

/// Whether Flip and Negative apply: to grey pages and plates.
fn takes_film(d: &Dialog) -> bool {
    match mode(d).as_str() {
        "gray" => true,
        "separations" => !proof(d),
        _ => false,
    }
}

fn takes_overprint(d: &Dialog) -> bool {
    matches!(mode(d).as_str(), "gray" | "rgb" | "cmyk")
}

/// Whether the job simulates overprint.
fn overprints(d: &Dialog) -> bool {
    takes_overprint(d) && d.b("simulateOverprint")
}

fn resolution(d: &Dialog) -> f64 {
    d.n("plateResolution").unwrap_or(DEFAULT_PRINT_PLATE_RESOLUTION)
}

/// Whether the pages are made from plates.
pub(super) fn from_plates(d: &Dialog) -> bool {
    mode(d) == "separations" || overprints(d)
}

/// The id of a preset in the Screening menu.
fn preset_id((lpi, dpi): (f64, f64)) -> String {
    format!("{lpi}/{dpi}")
}

/// The Screening menu's choice that the job's `entries` for `list` and its resolution amount to.
fn screening(entries: &[Entry], list: &[Ink], dpi: f64) -> String {
    let of = |ink: &Ink| entries.iter().find(|entry| entry.is_for(ink, list));
    let blank = |typed: &str| typed.trim().is_empty();
    if !list.iter().all(|ink| of(ink).is_none_or(|entry| blank(&entry.angle))) {
        return "custom".into();
    }
    if list.iter().all(|ink| of(ink).is_none_or(|entry| blank(&entry.frequency))) {
        return "default".into();
    }
    let every = |lpi: f64| list.iter().all(|ink| of(ink).and_then(|entry| number(&entry.frequency)) == Some(lpi));
    PRINT_SCREEN_PRESETS.into_iter().find(|&(lpi, preset_dpi)| preset_dpi == dpi && every(lpi)).map_or_else(|| "custom".into(), preset_id)
}

/// Sets the screens of every ink of `list` to the Screening menu's `picked`: a preset's frequency at the
/// inks' own angles, or, cleared, what the document has for them. Returns the preset's resolution.
fn pick_screening(entries: &mut Vec<Entry>, list: &[Ink], picked: &str) -> Option<f64> {
    let preset = PRINT_SCREEN_PRESETS.into_iter().find(|preset| preset_id(*preset) == picked);
    if preset.is_none() && picked != "default" {
        return None;
    }
    for ink in list {
        let entry = entry_for(entries, ink, list);
        entry.angle.clear();
        entry.shape.clear();
        entry.frequency = preset.map(|(lpi, _)| lpi.to_string()).unwrap_or_default();
    }
    preset.map(|(_, dpi)| dpi)
}

/// Gives the preset `picked`, which stands for every ink, to the inks of placed graphics that joined
/// `before` in `now` and have no screen of their own: those without a swatch, and those whose swatch, one of
/// `placed`, a graphic defines. Returns whether there were any.
fn give_preset(entries: &mut Vec<Entry>, before: &[Ink], now: &[Ink], placed: &BTreeSet<String>, picked: &str) -> bool {
    let Some((lpi, _)) = PRINT_SCREEN_PRESETS.into_iter().find(|preset| preset_id(*preset) == picked) else { return false };
    let mut given = false;
    let of_graphic = |ink: &&Ink| ink.kind == "other" || placed.contains(&ink.name);
    for ink in now.iter().filter(of_graphic).filter(|ink| !before.iter().any(|known| known.name == ink.name)) {
        let entry = entry_for(entries, ink, now);
        if entry.frequency.trim().is_empty() && entry.angle.trim().is_empty() {
            entry.frequency = lpi.to_string();
            given = true;
        }
    }
    given
}

/// Whether `picked` is a choice of the Screening menu; empty for none.
fn is_screening(picked: &str) -> bool {
    matches!(picked, "" | "default" | "custom") || PRINT_SCREEN_PRESETS.into_iter().any(|preset| preset_id(preset) == picked)
}

/// The Screening menu's choice for the job's `own` settings on `list`. The presets have round dots.
fn screening_shown(d: &Dialog, own: &[Entry], list: &[Ink]) -> String {
    let shown = screening(own, list, resolution(d));
    if (shown != "default" || document_screens(list)) && preparation::shaped(d, own) { "custom".into() } else { shown }
}

/// Has the placed files of a job of plates read in the background, and checks the job for the notes above
/// the ink list, where they show. Returns what to say through the polite live region.
pub(super) fn check_job(app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog) -> Option<String> {
    super::document(app, d)?;
    if mode(d) != "separations" {
        return None;
    }
    preparation::read_placed(app, ctx, d);
    if d.s("section") != super::output::SECTION.id {
        return None;
    }
    preparation::settle(app, d)
}

/// How far to go for the spot inks of placed graphics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlacedInks {
    /// Those found so far, without reading a file: for every pass.
    Known,
    /// Those of every file, for a job that reads the files next.
    Read,
}

impl PlacedInks {
    /// The value of `placedInks`.
    pub(super) const fn id(self) -> &'static str {
        match self {
            PlacedInks::Known => "known",
            PlacedInks::Read => "read",
        }
    }
}

/// Makes the draft consistent before its rows or its parameters are made: lists the inks where the list
/// shows, a Screening choice waits for them or `placed` graphics are read, and gives them that choice.
/// Returns what to say through the polite live region.
pub(super) fn settle(app: &mut DesignApp, d: &mut Dialog, placed: PlacedInks) -> Option<String> {
    // A book has an ink list for each document, which its plates go by.
    if scope::is_book(d) {
        return None;
    }
    let separations = mode(d) == "separations";
    let Some(document_all) = super::document(app, d).map(|state| state.doc.inks.all_to_process) else {
        // A preset edited while no document is open: the box starts off, which is no choice of the preset's.
        if !d.fields.contains_key(super::DOCUMENT) {
            d.fields.insert(DOCUMENT_ALL.into(), json!(false));
        }
        return None;
    };
    // The document's setting shows until the job has one of its own.
    let own = d.fields.get("allSpotsToProcess").and_then(Value::as_bool).filter(|_| own_all(d));
    d.fields.insert(DOCUMENT_ALL.into(), json!(document_all));
    d.fields.insert("allSpotsToProcess".into(), json!(own.unwrap_or(document_all)));
    let in_output = d.s("section") == super::output::SECTION.id;
    if in_output && takes_overprint(d) {
        let doc = &super::document(app, d)?.doc;
        let note = simulate_note(doc, |text| tr(&app.ui.language, text).to_owned());
        d.fields.insert(OVERPRINT_NOTE.into(), json!(note));
    }
    let picked = d.s("screening");
    if !separations || !is_screening(&picked) {
        return None;
    }
    // The first time, any choice but the default was made for the draft.
    let waits = d.fields.get(SCREENING_SHOWN).map_or(!matches!(picked.as_str(), "" | "default"), |shown| *shown != json!(picked));
    if !waits && !in_output && placed == PlacedInks::Known {
        return None;
    }
    let asked = json!({"allSpotsToProcess": d.b("allSpotsToProcess"), "placedInks": placed.id()});
    let listed = app.session.execute("file.printInks", &asked).ok()?;
    let before = d.fields.contains_key(LIST).then(|| list(d));
    d.fields.insert(LIST.into(), listed["inks"].clone());
    let (now, mut own) = (list(d), entries(d.fields.get("inks")));
    let defined = super::document(app, d)?.doc.placed_spot_swatches();
    if waits && picked != screening_shown(d, &own, &now) {
        if let Some(dpi) = pick_screening(&mut own, &now, &picked) {
            d.fields.insert("plateResolution".into(), json!(dpi));
        }
        if !matches!(picked.as_str(), "" | "custom") {
            d.fields.insert("dotShape".into(), json!("round"));
        }
        d.fields.insert("inks".into(), to_json(&own));
    } else if let Some(before) = &before
        && give_preset(&mut own, before, &now, &defined, &picked)
    {
        d.fields.insert("inks".into(), to_json(&own));
    }
    let shown = screening_shown(d, &own, &now);
    d.fields.insert("screening".into(), json!(shown));
    d.fields.insert(SCREENING_SHOWN.into(), json!(shown));
    let names = |list: &[Ink]| list.iter().map(|ink| ink.name.clone()).collect::<Vec<_>>();
    if before.is_none_or(|before| names(&before) == names(&now)) {
        return None;
    }
    let print = now.iter().filter(|ink| own.iter().find(|entry| entry.is_for(ink, &now)).and_then(|entry| entry.print).unwrap_or(ink.print)).count();
    Some(tr(&app.ui.language, "Ink list updated: {count} inks print").replace("{count}", &print.to_string()))
}

pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let text = |s: &str| tr(lang, s).to_owned();
    let (least, most) = (*PRINT_PLATE_RESOLUTIONS.start(), *PRINT_PLATE_RESOLUTIONS.end());
    let resolution =
        Param::new("plateResolution", text("Resolution (dpi):"), ParamKind::number(Some(least), Some(most), DEFAULT_PRINT_PLATE_RESOLUTION, 1.0, 0));
    let mut rows = Vec::new();
    if mode(d) == "separations" && scope::is_book(d) {
        rows.extend([
            Param::content_line("platesNote", text("DesignCraft makes the plates itself and prints or saves them as PDF pages.")),
            Param::new("separationsOutput", text("Output:"), choice(lang, &OUTPUTS, ParamKind::radio)),
            resolution,
            Param::content_line("bookInks", text("Each document prints with the settings of its own Ink Manager.")),
        ]);
    } else if mode(d) == "separations" {
        // A preset is no job to check.
        if d.id != preset_editor::ID {
            rows.extend(preparation::job_check(lang, d));
            rows.push(Param::section_end("jobCheckEnd"));
        }
        rows.extend([
            Param::content_line("platesNote", text("DesignCraft makes the plates itself and prints or saves them as PDF pages.")),
            Param::new("separationsOutput", text("Output:"), choice(lang, &OUTPUTS, ParamKind::radio)),
            resolution,
            screening_row(lang, d),
            preparation::shape_row(lang, d),
            inks_row(lang, d),
        ]);
        rows.extend(preparation::rulings(lang, d));
        rows.extend([
            Param::new("allSpotsToProcess", text("Convert All Spots to Process"), ParamKind::bool(false)),
            Param::content_line("inkManager", text("The Ink Manager changes the document's inks.")).action(INK_MANAGER, text("Ink Manager…")),
        ]);
    } else {
        let (enabled, note) = if color::proof(d) {
            // One that is on stays within reach, to turn it off.
            (overprints(d), Some(("overprintNote", text(NO_OVERPRINT))))
        } else if takes_overprint(d) {
            (true, d.fields.get(OVERPRINT_NOTE).and_then(Value::as_str).map(|note| ("overprintSpots", note.to_owned())))
        } else {
            (false, Some(("overprintNote", text("Choose a composite color first to simulate overprint."))))
        };
        let overprint = overprint_row(lang, note.as_ref().map(|(_, says)| says.clone()).unwrap_or_default());
        rows.push(if enabled { overprint } else { overprint.disabled() });
        rows.extend(note.map(|(key, says)| Param::content_line(key, says)));
        if takes_overprint(d) && !color::proof(d) {
            rows.push(resolution.enabled_when("simulateOverprint", true));
        }
    }
    if matches!(mode(d).as_str(), "gray" | "separations") {
        let film = [
            Param::new("flip", text("Flip:"), choice(lang, &FLIPS, ParamKind::choice)),
            Param::new("negative", text("Negative"), ParamKind::bool(false)),
        ];
        if takes_film(d) {
            rows.extend(film);
            rows.push(Param::content_line("film", film_line(lang, d)));
        } else {
            rows.extend(film.map(Param::disabled));
            rows.push(Param::content_line("filmNote", text("Flip and Negative apply to plates, not to a proof.")));
        }
    }
    rows
}

/// The Simulate Overprint box, described by `says`, the line under it. A plain check box row takes no description.
fn overprint_row(lang: &str, says: String) -> Param {
    use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _};
    use craft_ui_widgets::layout_components::Row;

    const KEY: &str = "simulateOverprint";
    let (lang, name) = (lang.to_owned(), tr(lang, "Simulate Overprint").to_owned());
    Param::custom(KEY, name, move |ui, fields, context| {
        let on = fields.bool(KEY) == Some(true);
        // In a row the box shows its own text; straight in the field, the hidden caption would stand for it.
        let shown = Row::new().id_salt("print_simulate_overprint").show(ui, |ui, _| {
            let mut check = ink_notes::simulate_overprint_box(&lang, on, &says);
            if let Some(key) = context.part_key(KEY) {
                check = check.automation_key(key);
            }
            check.show(ui).events.committed().copied()
        });
        if let Some(next) = shown.inner.flatten().filter(|next| *next != on) {
            fields.set(KEY, next);
        }
        shown.output
    })
    .opens_with(false)
    .hide_caption()
}

/// How the film reads, in one line.
fn film_line(lang: &str, d: &Dialog) -> String {
    let reading = match d.s("flip").as_str() {
        "horizontal" => "wrong reading (mirrored)",
        "vertical" => "upside down",
        "both" => "right reading with the emulsion facing away",
        _ => "right reading with the emulsion facing you",
    };
    let polarity = if d.b("negative") { "negative" } else { "positive" };
    tr(lang, "Film: {reading}, {polarity}").replace("{reading}", tr(lang, reading)).replace("{polarity}", tr(lang, polarity))
}

/// Whether the document screens an ink itself.
fn document_screens(list: &[Ink]) -> bool {
    list.iter().any(|ink| ink.frequency.is_some())
}

fn screening_row(lang: &str, d: &Dialog) -> Param {
    // The choice that sets nothing: the document's screens, or the output device's when it has none.
    let nothing_set = if document_screens(&list(d)) { "As in Ink Manager" } else { "Default" };
    let mut options = vec![("default".to_owned(), Label::from(tr(lang, nothing_set).to_owned()))];
    for preset in PRINT_SCREEN_PRESETS {
        let label = tr(lang, "{lpi} lpi / {dpi} dpi").replace("{lpi}", &preset.0.to_string()).replace("{dpi}", &preset.1.to_string());
        options.push((preset_id(preset), label.into()));
    }
    // Listed only while it says what the inks have: picking it would change nothing.
    if d.s("screening") == "custom" {
        options.push(("custom".to_owned(), tr(lang, "Custom").to_owned().into()));
    }
    let row = Param::new("screening", tr(lang, "Screening:").to_owned(), ParamKind::choice(options, Some("default".to_owned())));
    if proof(d) { row.disabled() } else { row }
}

/// The list's columns.
mod columns {
    use craft_behavior::ColumnKey;

    pub(super) const PRINT: ColumnKey = ColumnKey::new("print");
    pub(super) const NAME: ColumnKey = ColumnKey::new("name");
    pub(super) const TYPE: ColumnKey = ColumnKey::new("type");
    pub(super) const FREQUENCY: ColumnKey = ColumnKey::new("frequency");
    pub(super) const ANGLE: ColumnKey = ColumnKey::new("angle");
    pub(super) const SHAPE: ColumnKey = ColumnKey::new("shape");
}

/// The list as the table's source: rows named by their inks, with the job's print toggles.
struct Rows(Vec<(String, bool)>);

impl craft_behavior::DisplayOrder<usize> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, at: usize) -> usize {
        at
    }
    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.get(at).map(|(name, _)| std::borrow::Cow::Borrowed(name.as_str()))
    }
}

impl craft_behavior::ItemSource<usize> for Rows {
    fn toggled(&self, at: usize, column: &craft_behavior::ColumnKey) -> bool {
        *column == columns::PRINT && self.0.get(at).is_some_and(|(_, print)| *print)
    }
}

/// The draft field with the selected row of the list.
const SELECTED: &str = "inkSelected";

fn inks_row(lang: &str, d: &Dialog) -> Param {
    let (lang, list, proof) = (lang.to_owned(), list(d), proof(d));
    // The inks of placed files join the list when they have been read, which must not move the rows below it.
    let least = if preparation::has_placed(d) { ROWS_SHOWN } else { 1 };
    Param::custom("inks", tr(&lang, "Inks").to_owned(), move |ui, fields, context| {
        let mut own = match fields.get("inks") {
            Some(FieldValue::Json(inks)) => entries(Some(inks)),
            _ => Vec::new(),
        };
        let before = own.clone();
        let response = ink_table(&lang, ui, fields, (list.as_slice(), least), &mut own, proof);
        context.unparsed(!proof && own.iter().any(|entry| !frequency_fits(&entry.frequency) || !angle_fits(&entry.angle)));
        if own != before {
            fields.set("inks", FieldValue::Json(to_json(&own)));
        }
        response
    })
    .companions([SELECTED])
    .full_width()
}

fn frequency_fits(typed: &str) -> bool {
    typed.trim().is_empty() || number(typed).is_some_and(|lpi| PRINT_SCREEN_FREQUENCIES.contains(&lpi))
}

fn angle_fits(typed: &str) -> bool {
    typed.trim().is_empty() || number(typed).is_some()
}

/// The ink list: a print toggle, the name, the type, and the screen's frequency, angle and dot shape. The
/// fields show the document's values until something is typed, and the shape shows the job's. The table is
/// at least `least` rows tall, and one Tab stop: Up and Down move between inks, Space flips the selected one's toggle, and Right moves
/// into its fields.
fn ink_table(
    lang: &str,
    ui: &mut egui::Ui,
    fields: &mut DialogFields,
    (list, least): (&[Ink], u16),
    own: &mut Vec<Entry>,
    proof: bool,
) -> egui::Response {
    use columns::{ANGLE, FREQUENCY, NAME, PRINT, SHAPE, TYPE};
    use craft_behavior::{ColumnWidth, Selection, SelectionChange};
    use craft_ui_widgets::contract::{
        Bind, CollectionEvent, ColumnSpec, Props as _, SelectMode, ShowCollection as _, Sizing, SpaceAction, ToggleColumn, Validity,
    };
    use craft_ui_widgets::list::{ListRow, ToggleCell, ToggleState};
    use craft_ui_widgets::table::Table;
    use craft_ui_widgets::text::TextField;
    use std::cell::RefCell;

    /// What a field shows for text that `fits`, or `message`.
    fn verdict(fits: bool, message: &str) -> Validity<String> {
        if fits { Validity::Ok } else { Validity::Error(craft_ui_widgets::runtime::env::Message::new(message.to_owned())) }
    }

    let text = |s: &str| tr(lang, s).to_owned();
    let columns = vec![
        // The toggle cells are no focus stops, so Space on the row is their keyboard path.
        ColumnSpec::toggle(PRINT, text("Print"), ToggleColumn::sweepable()),
        ColumnSpec::new(NAME, text("Name"), ColumnWidth::fill(1.0)),
        ColumnSpec::new(TYPE, text("Type"), ColumnWidth::Content),
        ColumnSpec::new(FREQUENCY, text("Frequency (lpi)"), ColumnWidth::Content),
        ColumnSpec::new(ANGLE, text("Angle (°)"), ColumnWidth::Content),
        ColumnSpec::new(SHAPE, text("Shape"), ColumnWidth::Content),
    ];
    // Each ink with what the job sets for it.
    let shown: Vec<(&Ink, Entry)> =
        list.iter().map(|ink| (ink, own.iter().find(|entry| entry.is_for(ink, list)).cloned().unwrap_or_default())).collect();
    let rows = Rows(shown.iter().map(|(ink, entry)| (ink.name.clone(), entry.print.unwrap_or(ink.print))).collect());
    let selected = fields.int(SELECTED).and_then(|at| usize::try_from(at).ok()).unwrap_or(0).min(list.len().saturating_sub(1));
    let (print_name, frequency_name, angle_name) = (text("Print plate: {row}"), text("Frequency: {ink}"), text("Angle: {ink}"));
    let (range, no_number) = (text("10 to 400"), text("Enter a number of degrees"));
    // (ink, its angle rather than its frequency, the text)
    let typed: RefCell<Vec<(usize, bool, String)>> = RefCell::new(Vec::new());
    let picked: RefCell<Vec<(usize, String)>> = RefCell::new(Vec::new());
    let shapes = preparation::shapes(lang);
    let job_shape = fields.text("dotShape").unwrap_or_default().to_owned();
    let field = |at: usize, name: &str, value: &str, placeholder: String, message: &str, check: fn(&String, &String) -> Validity<String>| {
        TextField::new(name.replace("{ink}", &list[at].name), Bind::given(value.to_owned()).check_with(message.to_owned(), check))
            .placeholder(placeholder)
            .width_chars(NUMBER_CHARS)
            .enabled(!proof)
            // Enter commits the field; outside a field it means Print.
            .submits()
    };
    let out = Table::<usize>::new(text("Inks"), columns)
        .id_salt("print_inks")
        .select(SelectMode::Single)
        // As a key of the Print column, Space would also be taken from the row's shape picker.
        .space(SpaceAction::ToggleCell)
        .min_rows(least)
        .max_rows(ROWS_SHOWN)
        .sizing(Sizing::FillWidth)
        .selection(Bind::given(Selection::single(selected)))
        .show_items(ui, &rows, &mut |key, icx| {
            let at = *key;
            let (ink, entry) = &shown[at];
            let kind = match ink.kind.as_str() {
                "process" => text("Process"),
                "spot" => text("Spot"),
                _ => text("Placed"),
            };
            let default = ink.frequency.map_or_else(|| "—".to_owned(), |lpi| lpi.to_string());
            let frequency = field(at, &frequency_name, &entry.frequency, default, &range, |message, typed| verdict(frequency_fits(typed), message))
                .id_salt(("print_ink_frequency", at));
            let angle = field(at, &angle_name, &entry.angle, ink.angle.to_string(), &no_number, |message, typed| verdict(angle_fits(typed), message))
                .id_salt(("print_ink_angle", at));
            let note = |before: String, is_angle: bool| {
                let typed = &typed;
                move |events: &craft_behavior::EditEvents<String>| {
                    let mut text = before.clone();
                    for event in events {
                        event.apply(&mut text);
                    }
                    if text != before {
                        typed.borrow_mut().push((at, is_angle, text));
                    }
                }
            };
            let shape = preparation::shape_cell(lang, &shapes, (*ink, entry), &job_shape, !proof).id_salt(("print_ink_shape", at));
            let picked = &picked;
            let (typed_frequency, typed_angle) = (note(entry.frequency.clone(), false), note(entry.angle.clone(), true));
            ListRow::new(ink.name.clone())
                .cells(icx.cells())
                .toggle(ToggleCell::check(PRINT, ToggleState::of(entry.print.unwrap_or(ink.print)), print_name.clone()))
                .cell(TYPE, kind)
                .cell_field(FREQUENCY, frequency, move |out| typed_frequency(&out.events))
                .cell_field(ANGLE, angle, move |out| typed_angle(&out.events))
                .cell_field(SHAPE, shape, move |out| picked.borrow_mut().extend(out.events.committed().map(|word| (at, word.clone()))))
        });
    for (at, is_angle, text) in typed.into_inner() {
        let entry = entry_for(own, &list[at], list);
        *(if is_angle { &mut entry.angle } else { &mut entry.frequency }) = text;
    }
    for (at, word) in picked.into_inner() {
        // The job's own shape needs no entry.
        entry_for(own, &list[at], list).shape = if word == job_shape { String::new() } else { word };
    }
    for event in out.events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                if let Some(at) = keys.last().copied().filter(|at| *at < list.len()) {
                    fields.set(SELECTED, FieldValue::Int(at as i64));
                }
            }
            CollectionEvent::Toggle(edit) => {
                if let Some(cell) = edit.landed().filter(|cell| cell.column == PRINT)
                    && let Some(ink) = list.get(cell.key)
                {
                    // The document's own setting needs no entry.
                    entry_for(own, ink, list).print = (cell.on != ink.print).then_some(cell.on);
                }
            }
            _ => {}
        }
    }
    out.response
}

pub(super) fn seed(d: &mut Dialog, p: &Value) {
    for key in KEYS {
        seed_field(d, p, key);
    }
    if p.get("allSpotsToProcess").is_some_and(Value::is_boolean) {
        d.fields.insert(OWN_ALL.into(), json!(true));
    }
}

/// Whether All Spots to Process is the job's own choice, not the document's.
fn own_all(d: &Dialog) -> bool {
    d.b(OWN_ALL) || d.fields.get("allSpotsToProcess") != d.fields.get(DOCUMENT_ALL)
}

/// What the job sets for its inks: nothing where no plates are made, and no screens for a proof, which
/// has none. An unusable value for an ink that isn't in the list is left out: no field shows it.
fn job_inks(d: &Dialog) -> Value {
    if mode(d) != "separations" {
        return json!([]);
    }
    let (list, listed) = (list(d), d.fields.contains_key(LIST));
    let own = entries(d.fields.get("inks")).into_iter().map(|entry| {
        if proof(d) {
            Entry { ink: entry.ink, print: entry.print, ..Entry::default() }
        } else if listed && !list.iter().any(|ink| entry.is_for(ink, &list)) {
            entry.usable()
        } else {
            entry
        }
    });
    to_json(&own.collect::<Vec<_>>())
}

/// Adds to `settings`, which are to be stored with the document, what the job leaves out because it has
/// no use for it now: what is set for its inks.
pub(super) fn stored(d: &Dialog, settings: &mut Value) {
    let own: Vec<Entry> = entries(d.fields.get("inks")).into_iter().map(Entry::usable).collect();
    let own = to_json(&own);
    if own.as_array().is_some_and(|own| !own.is_empty()) {
        settings["inks"] = own;
    }
}

pub(super) fn params(d: &Dialog, p: &mut Value) {
    p["plateResolution"] = print_choice(d, "plateResolution", json!(DEFAULT_PRINT_PLATE_RESOLUTION));
    p["separationsOutput"] = print_choice(d, "separationsOutput", json!("plates"));
    let inks = job_inks(d);
    if inks.as_array().is_some_and(|inks| !inks.is_empty()) {
        p["inks"] = inks;
    }
    if let Some(all) = d.fields.get("allSpotsToProcess").filter(|all| all.is_boolean() && own_all(d)) {
        p["allSpotsToProcess"] = all.clone();
    }
    preparation::params(d, p);
    if takes_film(d) {
        p["flip"] = print_choice(d, "flip", json!("none"));
        p["negative"] = json!(d.b("negative"));
    }
    if takes_overprint(d) {
        p["simulateOverprint"] = json!(d.b("simulateOverprint"));
    }
}

/// Why these settings can't print, with the color mode, Print as Bitmap and a proof.
pub(super) fn check(d: &Dialog) -> Option<String> {
    if color::proof(d) && overprints(d) {
        return Some(NO_OVERPRINT.to_owned());
    }
    if mode(d) == "separations" && !is_screening(&d.s("screening")) {
        return Some("Choose one of the Screening menu's settings.".to_owned());
    }
    let mut job = json!({"colorMode": mode(d), "asBitmap": d.b("asBitmap")});
    params(d, &mut job);
    check_print_separations(&job).err().map(|e| e.to_string())
}

/// What to say through the polite live region when an edit turned `before` into `after`: which rows came
/// or stopped applying away from the control edited.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    let said = match (mode(before) == mode(after), proof(before), proof(after)) {
        (false, ..) if mode(after) == "separations" => "Separations settings available",
        (true, false, true) if mode(after) == "separations" => "Screening, Flip and Negative unavailable: a proof shows the plates together",
        (true, true, false) if mode(after) == "separations" => "Screening, Flip and Negative available",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}

/// The Ink Manager… button: the Ink Manager takes this dialog's place and gives it back when it closes.
pub(super) fn action(app: &mut DesignApp, d: &mut Dialog, id: &str) {
    if id != INK_MANAGER {
        return preparation::action(app, d, id);
    }
    match crate::ink_manager::open(app) {
        Ok(_) => {
            if let Some(manager) = app.ui.dialog.as_mut() {
                manager.held = Some(Box::new(d.clone()));
            }
        }
        Err(why) => super::say(d, why),
    }
}
