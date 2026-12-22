//! Print Booklet's setup form: its rows, what is wrong with their fields, and what an edit does.

use craft_ui::patterns::form_dialogs::{DialogFields, FieldValue, Param, ParamKind, ParamRows, open_fields};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Bind, Entry, Outcome as _, Props as _, Show as _};
use craft_ui_widgets::pickers::ComboBox;
use craft_ui_widgets::runtime::env::Label;
use designcraft_geom::format_measure;
use egui::{Context, Id, Ui};
use serde_json::json;

use super::plan::State;
use super::{
    CUSTOM, DUPLEX, KINDS, MARGINS, MAX_CREEP, MAX_LENGTH, MAX_MARGIN, MEASURES, PAPERS, PRINTS, document, edited, has_printer, leave_printer,
    length, offered, offers, presets, signature_size,
};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::print_dialog::{PRINTER_CHOSEN, host};
use crate::i18n::tr;

/// How many characters wide a measure asks to be.
const MEASURE_CHARS: u16 = 8;

/// The sizes the Signature Size menu lists; any multiple of 4 up to 1024 can be typed.
const SIGNATURE_SIZES: [u64; 8] = [4, 8, 12, 16, 24, 32, 48, 64];

/// The Print Preset row, whose value isn't a field of the draft.
const PRESET: &str = "printPreset";
/// The prefix of a preset's name in that row, apart from the entries of the dialog's own.
const NAMED: &str = "preset:";
const DEFINE: &str = "define";

/// What a button of the rows asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Request {
    /// "Print Settings…".
    PrintSettings,
    /// "Define…".
    DefinePresets,
    /// Ask for the printers again.
    Refresh,
}

const PRINT_SETTINGS: &str = "bookletPrintSettings";
const REFRESH: &str = "bookletRefresh";

/// The fields that can't be read or are out of range whatever the document, each with the reason in the interface language.
/// Fields the booklet doesn't use are not asked.
pub(super) fn errors(lang: &str, d: &Dialog) -> Vec<(String, String)> {
    let mut errors = Vec::new();
    let mut wrong = |key: &str, why: String| errors.push((key.to_owned(), why));
    let shown = |points: f64| format_measure(points, d.unit);
    let kind = d.s("type");
    if !KINDS.iter().any(|(id, _)| *id == kind) {
        wrong("type", tr(lang, "Choose a booklet type from the list.").to_owned());
    }
    // `points`, or a limit it passes only by the rounding of another unit.
    let within = |points: f64, least: f64, most: f64| (least - 1e-6..=most + 1e-6).contains(&points);
    let mut measure = |key: &str, least: f64, most: f64| {
        if length(d, key).is_none_or(|points| !within(points, least, most)) {
            let why = tr(lang, "Enter a measure from {least} to {most}.").replace("{least}", &shown(least)).replace("{most}", &shown(most));
            wrong(key, why);
        }
    };
    let used = |key: &str| offered(&kind, key);
    if used("spaceBetween") {
        measure("spaceBetween", 0.0, MAX_LENGTH);
    }
    if used("bleedBetween") {
        // A gap that can't be read is wrong by itself.
        measure("bleedBetween", 0.0, length(d, "spaceBetween").filter(|gap| *gap >= 0.0).unwrap_or(MAX_LENGTH) / 2.0);
    }
    if used("creep") {
        measure("creep", -MAX_CREEP, MAX_CREEP);
    }
    if !d.b("autoMargins") {
        for side in MARGINS {
            measure(side, 0.0, MAX_MARGIN);
        }
    }
    let paper = d.s("paper");
    if paper == CUSTOM {
        for side in ["paperWidth", "paperHeight"] {
            measure(side, 1.0, MAX_LENGTH);
        }
    } else if !paper.is_empty() && !PAPERS.contains(&paper.as_str()) {
        wrong("paper", tr(lang, "Choose a paper size from the list.").to_owned());
    }
    if !paper.is_empty() && !matches!(d.s("orientation").as_str(), "" | "portrait" | "landscape") {
        wrong("orientation", tr(lang, "Choose Portrait or Landscape.").to_owned());
    }
    if used("signatureSize") && signature_size(d).is_none_or(|size| !(4..=1024).contains(&size) || size % 4 != 0) {
        wrong("signatureSize", tr(lang, "Enter a multiple of 4 from 4 to 1024.").to_owned());
    }
    errors
}

/// The fields of the print job that can't be read. They don't stop an export.
pub(super) fn job_errors(lang: &str, d: &Dialog) -> Vec<(String, String)> {
    let mut errors = Vec::new();
    if !has_printer(d) {
        errors.push(("printer".to_owned(), tr(lang, "No printer available").to_owned()));
        return errors;
    }
    if d.n("copies").is_none_or(|copies| copies.fract() != 0.0 || !(1.0..=999.0).contains(&copies)) {
        errors.push(("copies".to_owned(), tr(lang, "Copies must be a whole number from 1 to 999.").to_owned()));
    }
    if !DUPLEX.iter().any(|(id, _)| *id == d.s("duplex")) {
        errors.push(("duplex".to_owned(), tr(lang, "Choose a two-sided setting from the list.").to_owned()));
    }
    errors
}

/// The name of the booklet type `kind`.
pub(super) fn kind_name(lang: &str, kind: &str) -> String {
    KINDS.iter().find(|(id, _)| *id == kind).map_or_else(|| kind.to_owned(), |(_, name)| tr(lang, name).to_owned())
}

/// Gives the margin fields their first values once the margins are the user's own: those last used.
pub(super) fn start_margins(d: &mut Dialog, state: &State) {
    if d.b("autoMargins") || MARGINS.iter().any(|side| d.fields.get(*side).is_some_and(|value| !value.is_null())) {
        return;
    }
    let used = state.planned().map(|planned| planned.plan.margins()).unwrap_or_default();
    for (side, points) in MARGINS.into_iter().zip(used) {
        d.set_measure(side, points);
    }
}

fn choice(lang: &str, options: &[(&str, &str)]) -> ParamKind {
    ParamKind::choice(options.iter().map(|(id, name)| ((*id).to_owned(), Label::from(tr(lang, name).to_owned()))).collect(), None)
}

/// A button in the rows that asks for `action`.
fn button(action: &'static str, label: String) -> Param {
    let name = label.clone();
    Param::custom(action, label, move |ui, _, cx| {
        let out = Button::new(name.clone()).id_salt(action).show(ui);
        if out.clicked() {
            cx.request_action(action);
        }
        out.response().clone()
    })
    .hide_caption()
    .beside_previous()
}

/// The field of Signature Size: the sizes in use most, or a typed one.
fn signature_row(label: String) -> Param {
    let name = label.clone();
    Param::custom("signatureSize", label, move |ui, fields, _| {
        let options: Vec<Entry<String>> = SIGNATURE_SIZES.iter().map(|size| Entry::new(size.to_string(), size.to_string())).collect();
        let shown = fields.text("signatureSize").unwrap_or_default().to_owned();
        let out = ComboBox::new(name.clone(), Bind::given(shown.clone()), &options).id_salt("booklet_signature_size").show(ui);
        let mut next = shown.clone();
        for event in out.edit.events {
            event.apply(&mut next);
        }
        if next != shown {
            fields.set("signatureSize", FieldValue::Text(next));
        }
        out.edit.response.clone()
    })
}

/// The rows, top to bottom, with the keyboard moving through them in this order.
fn rows(app: &DesignApp, d: &Dialog, state: &State) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let text = |s: &str| tr(lang, s).to_owned();
    let mut rows = Vec::new();

    let mut presets: Vec<(String, Label)> = vec![("document".to_owned(), text("Current Document Settings").into())];
    presets.extend(presets::names(app).into_iter().map(|name| (format!("{NAMED}{name}"), name.into())));
    let current = preset_id(d);
    if !presets.iter().any(|(id, _)| *id == current) {
        // The user's own settings, or a preset that is gone.
        let name = current.strip_prefix(NAMED).map_or_else(|| text("[Custom]"), str::to_owned);
        presets.push((current, name.into()));
    }
    presets.push((DEFINE.to_owned(), text("Define…").into()));
    rows.push(Param::new(PRESET, text("Print Preset:"), ParamKind::choice(presets, None)));
    rows.push(button(PRINT_SETTINGS, text("Print Settings…")));

    rows.push(Param::new("pages", text("Range:"), ParamKind::text("")).hint(text("All")));
    rows.push(Param::read_only_text("rangeNote", "", text("Separate parts with ; to impose each part on its own.")));
    rows.push(Param::new("type", text("Booklet Type:"), choice(lang, &KINDS)));
    let kind = d.s("type");
    let not_available = tr(lang, "Not available for {type}").replace("{type}", &kind_name(lang, &kind));
    let for_kind = |row: Param| if offered(&kind, &row.key) { row } else { row.disabled().tooltip(not_available.clone()) };
    let measure = |key: &str, label: &str| Param::new(key, text(label), ParamKind::text(format_measure(0.0, d.unit))).field_chars(MEASURE_CHARS);
    rows.push(for_kind(measure("spaceBetween", "Space Between Pages:")));
    let bleed = measure("bleedBetween", "Bleed Between Pages:");
    let most = length(d, "spaceBetween").unwrap_or(0.0).max(0.0) / 2.0;
    let most = text("At most half of Space Between Pages: {most}").replace("{most}", &format_measure(most, d.unit));
    rows.push(if offers(&kind).signatures { bleed.tooltip(most) } else { for_kind(bleed) });
    rows.push(for_kind(measure("creep", "Creep:")));
    rows.push(for_kind(signature_row(text("Signature Size:"))));
    let binding = document(app, d).map(|st| {
        let side = if st.doc.settings.right_to_left_binding { "Right to Left" } else { "Left to Right" };
        tr(lang, "{binding} (set in Document Setup)").replace("{binding}", tr(lang, side))
    });
    rows.extend(binding.map(|binding| Param::read_only_text("binding", text("Binding:"), binding)));
    rows.push(for_kind(Param::new("printBlankSpreads", text("Print Blank Printer Spreads"), ParamKind::bool(true))));

    rows.push(Param::section(text("Margins")));
    rows.push(Param::new("autoMargins", text("Automatically Adjust To Fit Marks And Bleeds"), ParamKind::bool(true)));
    let auto = d.b("autoMargins");
    let used = state.planned().map(|planned| planned.plan.margins()).unwrap_or_default();
    for (at, label) in ["Top:", "Bottom:", "Left:", "Right:"].into_iter().enumerate() {
        let row = if auto {
            let row = Param::new(format!("used.{}", MARGINS[at]), text(label), ParamKind::text(format_measure(used[at], d.unit)));
            row.field_chars(MEASURE_CHARS).disabled().tooltip(text("The margins follow the marks and the bleed of Print Settings"))
        } else {
            measure(MARGINS[at], label)
        };
        rows.push(if at % 2 == 1 { row.beside_previous() } else { row });
    }

    rows.push(Param::section(text("Paper")));
    let mut papers = vec![("", "Printer Spread Size")];
    papers.extend(PAPERS.map(|name| (name, name)));
    papers.push((CUSTOM, "Custom"));
    rows.push(Param::new("paper", text("Paper Size:"), choice(lang, &papers)));
    let paper = d.s("paper");
    let of = |row: Param, on: bool| if on { row } else { row.disabled() };
    rows.push(of(measure("paperWidth", "Width:"), paper == CUSTOM));
    rows.push(of(measure("paperHeight", "Height:"), paper == CUSTOM).beside_previous());
    let turns = [("portrait", "Portrait"), ("landscape", "Landscape")];
    rows.push(of(Param::new("orientation", text("Orientation:"), choice(lang, &turns)), !paper.is_empty()));
    rows.push(of(Param::new("scaleToFit", text("Scale To Fit Paper"), ParamKind::bool(true)), !paper.is_empty()));

    rows.push(Param::section(text(if PRINTS { "Printer" } else { "Printing" })));
    rows.extend(printer_rows(lang, d));
    rows
}

/// The label of each row, by its key.
pub(super) fn row_names(app: &DesignApp, d: &Dialog) -> Vec<(String, String)> {
    rows(app, d, &State::default()).into_iter().map(|row| (row.key, row.label.as_str().to_owned())).filter(|(_, label)| !label.is_empty()).collect()
}

/// The printer, Copies and Two-sided; on the web, that there are none.
fn printer_rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let text = |s: &str| tr(lang, s).to_owned();
    if !PRINTS {
        return vec![Param::content_line("noPrinting", text("Printing isn't available on the web: export a PDF and print it."))];
    }
    let listed = d.fields.get("printers").and_then(serde_json::Value::as_array);
    let mut printers: Vec<(String, Label)> =
        listed.into_iter().flatten().filter_map(|name| name.as_str()).map(|name| (name.to_owned(), name.to_owned().into())).collect();
    let chosen = d.s("printer");
    if !printers.iter().any(|(name, _)| *name == chosen) {
        let shown = match (chosen.is_empty(), d.print_printers.list.loading()) {
            (false, _) => chosen.clone(),
            (true, true) => text("Finding printers…"),
            (true, false) => text("No printer available"),
        };
        printers.push((chosen.clone(), shown.into()));
    }
    let on = has_printer(d);
    let of = |row: Param| if on { row } else { row.disabled() };
    let mut rows = vec![of(Param::new("printer", text("Printer:"), ParamKind::choice(printers, None))), button(REFRESH, text("Refresh"))];
    if d.print_printers.list.failed() {
        rows.push(Param::content_line("printersFailed", text(host::PRINTERS_FAILED)));
    }
    rows.push(of(Param::new("copies", text("Copies:"), ParamKind::int(Some(1), Some(999), 1))));
    rows.push(of(Param::new("duplex", text("Two-sided:"), choice(lang, &DUPLEX))));
    rows
}

/// The id of the Print Preset row's entry the draft stands for.
fn preset_id(d: &Dialog) -> String {
    match d.s("settingsFrom").as_str() {
        CUSTOM => CUSTOM.to_owned(),
        "preset" => format!("{NAMED}{}", d.s("preset")),
        _ => "document".to_owned(),
    }
}

/// The draft as the rows show it.
fn fields_of(d: &Dialog, state: &State) -> DialogFields {
    let mut fields = DialogFields::default();
    for (key, value) in d.fields.iter().filter(|(key, value)| !value.is_null() && !key.starts_with('_')) {
        fields.set(key.as_str(), host::field_value(value));
    }
    fields.set(PRESET, FieldValue::Text(preset_id(d)));
    if d.s("orientation").is_empty() {
        // The printer spread's, as the plan has it.
        let sheet = state.planned().and_then(|planned| planned.plan.parts.first()).map(|part| part.trim);
        let shown = if sheet.is_none_or(|[width, height]| width > height) { "landscape" } else { "portrait" };
        fields.set("orientation", FieldValue::Text(shown.to_owned()));
    }
    fields
}

/// Shows the rows over the draft and puts what the user did into it. Returns what a button asked for.
pub(super) fn show(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, state: &State) -> Option<Request> {
    let lang = app.ui.language.as_str();
    let mut rows = rows(app, d, state);
    let mut fields = fields_of(d, state);
    for row in &mut rows {
        host::show_value(row, d, &mut fields);
    }
    open_fields(&rows, &mut fields);
    let mut faults = errors(lang, d);
    if PRINTS && has_printer(d) {
        faults.extend(job_errors(lang, d));
    }
    faults.extend(state.faults().0.iter().filter(|(key, _)| offered(&d.s("type"), key)).cloned());
    let faults: Vec<(String, Label)> = faults.into_iter().map(|(key, why)| (key, why.into())).collect();
    let out = ParamRows::new(tr(lang, "Print Booklet").to_owned(), &rows, Bind::given(fields.clone())).field_refusals(&faults).show(ui);
    if let Some(now) = &out.values {
        let typed: Vec<&str> = MEASURES.into_iter().filter(|key| fields.text(key) != now.text(key)).collect();
        if write_back(d, &fields, now) {
            edited(d);
            ui.ctx().request_repaint();
        }
        note_typed(ui.ctx(), typed);
    }
    convert_typed(ui.ctx(), d);
    out.actions
        .iter()
        .find_map(|action| match action.as_str() {
            PRINT_SETTINGS => Some(Request::PrintSettings),
            REFRESH => Some(Request::Refresh),
            _ => None,
        })
        .or_else(|| (d.fields.remove(DEFINE).is_some()).then_some(Request::DefinePresets))
}

/// The measures typed into since the focus came to its place, with that place.
type Typed = (Option<Id>, Vec<&'static str>);

fn typed_id() -> Id {
    Id::unique("print_booklet_typed_measures")
}

fn focused(ctx: &Context) -> Option<Id> {
    ctx.memory(|memory| memory.focused())
}

fn note_typed(ctx: &Context, typed: Vec<&'static str>) {
    if !typed.is_empty() {
        let at = focused(ctx);
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Typed>(typed_id()).clone_from(&(at, typed)));
    }
}

/// Shows a typed measure in the document's unit once the focus has left its field: a row reports each keystroke as an
/// edit of its own, and a text that changes under the caret can't be typed.
fn convert_typed(ctx: &Context, d: &mut Dialog) {
    let Some((_, typed)) = ctx.data(|data| data.get_temp::<Typed>(typed_id())).filter(|(at, _)| *at != focused(ctx)) else { return };
    ctx.data_mut(|data| data.remove::<Typed>(typed_id()));
    for key in typed {
        if !d.s(key).trim().is_empty()
            && let Some(points) = length(d, key)
        {
            d.set_measure(key, points);
        }
    }
}

/// Puts the edits of this pass, from `before` to `now`, into the draft. Returns whether there were any.
fn write_back(d: &mut Dialog, before: &DialogFields, now: &DialogFields) -> bool {
    let mut any = false;
    for (key, value) in now.iter().filter(|(key, value)| before.get(key) != Some(*value)) {
        any = true;
        if key == PRESET {
            choose_settings(d, now.text(PRESET).unwrap_or_default());
            continue;
        }
        if key == "printer" {
            d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
            leave_printer(d);
        }
        d.fields.insert(key.to_owned(), serde_json::to_value(value).unwrap_or_default());
    }
    any
}

/// Takes the pick `id` of the Print Preset row.
fn choose_settings(d: &mut Dialog, id: &str) {
    if id == DEFINE {
        // Asks for the manager; the choice stays as it is.
        d.fields.insert(DEFINE.into(), json!(true));
    } else if let Some(name) = id.strip_prefix(NAMED) {
        d.fields.insert("settingsFrom".into(), json!("preset"));
        d.fields.insert("preset".into(), json!(name));
    } else {
        d.fields.insert("settingsFrom".into(), json!(id));
    }
}
