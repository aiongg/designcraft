//! What stands around the ink list to get a job ready for plates: Job Check, the dot shapes and the
//! typical screen rulings.
//!
//! The notes are `prepress.separationCheck`'s, asked again when the document or what the job names for
//! it changed. They never keep the dialog from printing.

use craft_theme::variant::Tone;
use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use craft_ui_widgets::contract::{Bind, Entry as Choice, Props as _, Show as _, Sizing, TooltipSpec};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::pickers::Select;
use designcraft_engine::cmd::PlacedFiles;
use designcraft_engine::screens::{LOW_RESOLUTION, LOW_RESOLUTION_RULINGS, RULINGS, is_fine};
use serde_json::{Value, json};

use super::super::host::choice;
use super::super::{print_choice, same_document, say as notify};
use super::{Entry, Ink, entries, entry_for, list, mode, number, proof, resolution, to_json};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The notes to show.
const NOTES: &str = "_jobNotes";
/// Those of the last check, which read no file.
const OWN_NOTES: &str = "_jobOwnNotes";
/// Those about the placed files, once they are read.
const PLACED_NOTES: &str = "_jobPlacedNotes";
/// Which placed files the others are about, and whether they are still being read.
const PLACED: &str = "_jobPlaced";
const READING: &str = "_jobReading";
/// The state of the document they were asked for.
const ASKED: &str = "_jobAsked";
/// What the check was about: the document's state and the job's settings the check takes.
const CHECKED: &str = "_jobChecked";
/// What an action has to say: a text or, as `true`, the check's result for the polite live region, or an
/// object with the `status` to show and say.
const SAY: &str = "_jobSay";

/// The heading over the notes about placed files, which Job Check's line names.
const PLACED_GROUP: &str = "Placed Graphics";

const CHECK: &str = "checkJob";
const CONVERT: &str = "convertRgb";
/// Before the ruling, in lines per inch, that the action gives every ink.
const RULING: &str = "ruling:";

const ROUND: &str = "round";
/// The words of `dotShape`.
const SHAPES: [(&str, &str); 5] = [(ROUND, "Round"), ("ellipse", "Ellipse"), ("line", "Line"), ("square", "Square"), ("diamond", "Diamond")];

/// Has the placed files read again if the document changed: for their notes, and for the inks they bring
/// to a job of plates.
pub(super) fn read_placed(app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog) {
    let Some(st) = app.session.active() else { return };
    let document = json!([st.uid, st.identity_epoch]);
    let now = json!([document, st.revision]);
    if d.fields.get(ASKED) == Some(&now) {
        return;
    }
    if let Ok(files) = PlacedFiles::of(&app.session) {
        let key = json!([document, files.key()]);
        // Asked anew when the dialog opens and by Check Job.
        app.placed_files.ask(ctx, key.clone(), files, !d.fields.contains_key(ASKED));
        d.fields.insert(PLACED.into(), key);
    }
    d.fields.insert(ASKED.into(), now);
}

/// Checks the job again if it changed since the last time. The notes that need no file are there at
/// once, those about placed graphics when their files have been read. Returns what an action has to say.
pub(super) fn settle(app: &mut DesignApp, d: &mut Dialog) -> Option<String> {
    let st = app.session.active()?;
    let document = json!([st.uid, st.identity_epoch]);
    let params = json!({
        "flatten": print_choice(d, "flatten", json!(false)),
        "standard": print_choice(d, "standard", json!("none")),
        "allSpotsToProcess": d.b("allSpotsToProcess"),
        "placed": false,
    });
    let now = json!([document, st.revision, params]);
    if d.fields.get(CHECKED) != Some(&now) {
        let notes = match app.session.execute("prepress.separationCheck", &params) {
            Ok(checked) => checked["notes"].clone(),
            Err(why) => json!([{"severity": "warning", "message": why.to_string()}]),
        };
        d.fields.insert(OWN_NOTES.into(), notes);
        d.fields.insert(CHECKED.into(), now);
    }
    join_notes(app, d);
    match d.fields.remove(SAY)? {
        Value::String(said) => Some(said),
        // Seen in the dialog's status line and said through the live region, once.
        Value::Object(told) => {
            d.fields.insert("status".into(), told.get("status").cloned().unwrap_or_default());
            d.announce_status = true;
            None
        }
        _ => Some(tr(&app.ui.language, "Job check updated: {warnings}").replace("{warnings}", &warnings(&app.ui.language, d))),
    }
}

/// Puts the notes about the placed files, once they are read, with the others: warnings first.
fn join_notes(app: &mut DesignApp, d: &mut Dialog) {
    let placed = d.fields.get(PLACED).map(|key| app.placed_files.notes(key).map(<[Value]>::to_vec));
    let was_reading = d.b(READING);
    let reading = matches!(placed, Some(None));
    d.fields.insert(READING.into(), json!(reading));
    let mut all = d.fields.get(OWN_NOTES).and_then(Value::as_array).cloned().unwrap_or_default();
    let placed = placed.flatten().unwrap_or_default();
    if was_reading && !reading && !placed.is_empty() && !d.fields.contains_key(SAY) {
        d.fields.insert(SAY.into(), json!(true));
    }
    d.fields.insert(PLACED_NOTES.into(), json!(placed));
    all.extend(placed);
    all.sort_by_key(|note| note["severity"] != "warning");
    d.fields.insert(NOTES.into(), Value::Array(all));
}

fn notes(d: &Dialog) -> &[Value] {
    listed(d, NOTES)
}

fn listed<'d>(d: &'d Dialog, field: &str) -> &'d [Value] {
    d.fields.get(field).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Whether the job has placed files, whose inks join the list when they have been read.
pub(super) fn has_placed(d: &Dialog) -> bool {
    d.fields.get(PLACED).is_some_and(|key| {
        // The document, then the files that print and those that can bring inks.
        key[1].as_array().into_iter().flatten().any(|files| files.as_array().is_some_and(|files| !files.is_empty()))
    })
}

/// "3 warnings, 1 of them under Placed Graphics": how many there are, and which part of them stands in
/// [`placed_notes`]' group, out of sight from Job Check.
fn warnings(lang: &str, d: &Dialog) -> String {
    let count = |notes: &[Value]| notes.iter().filter(|note| note["severity"] == "warning").count();
    let (all, placed) = (count(notes(d)), count(listed(d, PLACED_NOTES)));
    let text = match (all, placed) {
        (0, _) => tr(lang, "no warnings"),
        (1, 0) => tr(lang, "1 warning"),
        (1, _) => tr(lang, "1 warning, under {group}"),
        (_, 0) => tr(lang, "{n} warnings"),
        _ if placed == all => tr(lang, "{n} warnings, all under {group}"),
        _ => tr(lang, "{n} warnings, {placed} of them under {group}"),
    };
    text.replace("{n}", &all.to_string()).replace("{placed}", &placed.to_string()).replace("{group}", tr(lang, PLACED_GROUP))
}

/// The colors a press of Convert RGB to CMYK changes, with its `scope`: the swatches, then the colors
/// without one.
fn convertible(notes: &[Value]) -> Option<(u64, &'static str)> {
    let note = notes.iter().find(|note| note["kind"] == "rgbColor")?;
    let count = |key: &str| note[key].as_u64().filter(|n| *n > 0);
    count("swatches").map(|n| (n, "swatches")).or_else(|| count("unnamed").map(|n| (n, "all")))
}

/// The Job Check group: what the check found of the whole job, and its notes that need no file. The first
/// line grows when the placed files have been read, so it has to fit on one line beside its button.
pub(super) fn job_check(lang: &str, d: &Dialog) -> Vec<Param> {
    let found = tr(lang, "Before you separate: {warnings}").replace("{warnings}", &warnings(lang, d));
    let mut rows = vec![
        Param::group(tr(lang, "Job Check").to_owned()),
        Param::content_line("jobWarnings", found).action(CHECK, tr(lang, "Check Job").to_owned()),
    ];
    for (at, note) in listed(d, OWN_NOTES).iter().enumerate() {
        let line = Param::content_line(format!("jobNote{at}"), note_line(lang, note));
        rows.push(match convertible(std::slice::from_ref(note)) {
            Some((n, _)) => line.action(CONVERT, tr(lang, "Convert RGB to CMYK ({n})").replace("{n}", &n.to_string())),
            None => line,
        });
    }
    rows
}

/// Job Check's notes about the placed files. They come when the files have been read, at any moment, so they
/// stand at the end of the pane: above other rows they would move those from under the pointer.
pub(in crate::dialogs::print_dialog) fn placed_notes(lang: &str, d: &Dialog) -> Vec<Param> {
    let (reading, notes) = (d.b(READING), listed(d, PLACED_NOTES));
    if mode(d) != "separations" || !(reading || !notes.is_empty()) {
        return Vec::new();
    }
    let mut rows = vec![Param::group(tr(lang, PLACED_GROUP).to_owned())];
    rows.extend(notes.iter().enumerate().map(|(at, note)| Param::content_line(format!("placedNote{at}"), note_line(lang, note))));
    if reading {
        rows.push(Param::content_line("jobReading", tr(lang, "Reading the placed graphics…").to_owned()));
    }
    rows.push(Param::section_end("placedNotesEnd"));
    rows
}

/// A note as a line: its severity in words, what it says and what it is about.
fn note_line(lang: &str, note: &Value) -> String {
    let severity = tr(lang, if note["severity"] == "warning" { "Warning:" } else { "Info:" });
    let items = note["items"].as_array().map_or(&[][..], Vec::as_slice);
    let text = |item: &Value, key: &str| crate::rtl::isolate(item[key].as_str().unwrap_or_default());
    let names: Vec<String> = match note["kind"].as_str().unwrap_or_default() {
        "rgbColor" => items.iter().map(|item| text(item, "swatch")).collect(),
        "rgbImage" | "unreadableGraphic" | "labImage" | "grayImage" | "unknownImageMode" => {
            let place = tr(lang, "{name}, page {page}");
            items.iter().map(|item| place.replace("{page}", &item["page"].to_string()).replace("{name}", &text(item, "name"))).collect()
        }
        // One pair or one ink is named by the message.
        "spotDuplicate" if items.len() > 1 => {
            items.iter().map(|item| item["inks"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" / ")).collect()
        }
        "spotConverted" if items.len() > 1 => items.iter().map(|item| text(item, "ink")).collect(),
        _ => Vec::new(),
    };
    let message = note["message"].as_str().unwrap_or_default();
    if names.is_empty() {
        return format!("{severity} {message}");
    }
    // A note lists its first ten: of pairs, where it counts them apart from the inks.
    let count = note["pairs"].as_u64().or_else(|| note["count"].as_u64());
    let more = if names.len() >= 10 && count.is_some_and(|n| n > names.len() as u64) { "; …" } else { "" };
    format!("{severity} {message} ({}{more})", names.join("; "))
}

/// The Dot shape row: the shape of every ink without one of its own.
pub(super) fn shape_row(lang: &str, d: &Dialog) -> Param {
    let row = Param::new("dotShape", tr(lang, "Dot shape:").to_owned(), choice(lang, &SHAPES, ParamKind::choice));
    if proof(d) { row.disabled() } else { row }
}

pub(super) fn shapes(lang: &str) -> Vec<Choice<String>> {
    SHAPES.into_iter().map(|(word, label)| Choice::new(word.to_owned(), tr(lang, label).to_owned())).collect()
}

/// Whether `shape` is one `file.print` knows; empty for none.
pub(super) fn is_shape(shape: &str) -> bool {
    shape.is_empty() || SHAPES.iter().any(|(word, _)| *word == shape)
}

/// The frequency `ink` prints at, typed or the document's.
fn frequency(ink: &Ink, entry: &Entry) -> Option<f64> {
    if entry.frequency.trim().is_empty() { ink.frequency } else { number(&entry.frequency) }
}

/// The Shape cell of `ink`, which shows the job's shape until the ink has one. Without a frequency the
/// plate has no dots to shape.
pub(super) fn shape_cell<'a>(
    lang: &str,
    shapes: &'a [Choice<String>],
    (ink, entry): (&Ink, &Entry),
    job_shape: &str,
    enabled: bool,
) -> Select<'a, String> {
    let shown = [entry.shape.as_str(), job_shape].into_iter().find(|shape| !shape.is_empty()).unwrap_or(ROUND);
    let screened = frequency(ink, entry).is_some();
    let name = tr(lang, "Shape: {ink}").replace("{ink}", &ink.name);
    let cell = Select::new(name, Bind::given(shown.to_owned()), shapes).enabled(enabled && screened);
    if screened {
        return cell;
    }
    let why = tr(lang, "Needs a frequency").to_owned();
    cell.tooltip(TooltipSpec::new(why.clone()).disabled_text(why.clone())).description(why)
}

/// Whether the job asks for other dots than round ones, which no preset of the Screening menu has.
pub(super) fn shaped(d: &Dialog, own: &[Entry]) -> bool {
    let shaped = |shape: &str| !shape.is_empty() && shape != ROUND;
    shaped(&d.s("dotShape")) || own.iter().any(|entry| shaped(&entry.shape))
}

/// Round dots are left out of the job, as every job had them before there were others.
pub(super) fn params(d: &Dialog, p: &mut Value) {
    let shape = print_choice(d, "dotShape", json!(ROUND));
    if shape != ROUND {
        p["dotShape"] = shape;
    }
}

/// The Typical Rulings group: the common frequencies, what each is for and whether the plates can draw it.
pub(super) fn rulings(lang: &str, d: &Dialog) -> Vec<Param> {
    if proof(d) {
        return Vec::new();
    }
    let dpi = resolution(d);
    let mut rows = vec![Param::group(tr(lang, "Typical Rulings").to_owned())];
    for ruling in RULINGS {
        let lpi = ruling.lpi.to_string();
        let fit = if is_fine(dpi, ruling.lpi) { "fine at this resolution" } else { "few gray levels at this resolution" };
        let text = tr(lang, "{lpi} lpi: {use}, {fit}").replace("{use}", tr(lang, ruling.used_for)).replace("{fit}", tr(lang, fit));
        let line = Param::content_line(format!("typicalRuling{lpi}"), text.replace("{lpi}", &lpi));
        // A finer screen than half the resolution is refused.
        rows.push(if ruling.lpi <= dpi / 2.0 {
            line.action(format!("{RULING}{lpi}"), tr(lang, "Use {lpi} lpi for All Inks").replace("{lpi}", &lpi))
        } else {
            line
        });
    }
    if dpi <= LOW_RESOLUTION {
        rows.push(low_resolution(lang, d));
    }
    rows.push(Param::section_end("typicalRulingsEnd"));
    rows
}

/// What a printer of a low resolution does best with, as a warning once an ink is set to something else.
fn low_resolution(lang: &str, d: &Dialog) -> Param {
    let (inks, own) = (list(d), entries(d.fields.get("inks")));
    let set = |ink: &Ink| own.iter().find(|entry| entry.is_for(ink, &inks)).map_or(ink.frequency, |entry| frequency(ink, entry));
    let outside = inks.iter().filter_map(set).any(|lpi| !LOW_RESOLUTION_RULINGS.contains(&lpi));
    let mut text = tr(lang, "Printers at this resolution do best with {least} to {most} lpi.")
        .replace("{least}", &LOW_RESOLUTION_RULINGS.start().to_string())
        .replace("{most}", &LOW_RESOLUTION_RULINGS.end().to_string());
    if outside {
        text = format!("{text} {}", tr(lang, "An ink is set outside that range."));
    }
    let tone = if outside { Tone::Warn } else { Tone::Neutral };
    Param::custom("lowResolutionNote", "", move |ui, _, _| Text::new(text.clone()).tone(tone).sizing(Sizing::FillWidth).show(ui)).full_width()
}

/// Runs the button `id` of these rows.
pub(super) fn action(app: &mut DesignApp, d: &mut Dialog, id: &str) {
    let say = match id {
        CHECK => {
            d.fields.remove(CHECKED);
            d.fields.remove(ASKED);
            Value::Bool(true)
        }
        CONVERT => {
            if let Err(why) = same_document(app, d) {
                return notify(d, why);
            }
            let Some((_, scope)) = convertible(notes(d)) else { return };
            match app.run("prepress.convertRgbToCmyk", json!({"scope": scope, "images": false})) {
                Ok(done) => match done["warnings"].as_array() {
                    Some(told) => {
                        let told: Vec<&str> = told.iter().filter_map(Value::as_str).collect();
                        json!({"status": told.join("; ")})
                    }
                    None => Value::Bool(true),
                },
                Err(refused) => json!({"status": refused}),
            }
        }
        _ => {
            let Some(lpi) = id.strip_prefix(RULING).filter(|lpi| number(lpi).is_some()) else { return };
            let (inks, mut own) = (list(d), entries(d.fields.get("inks")));
            for ink in &inks {
                entry_for(&mut own, ink, &inks).frequency = lpi.to_owned();
            }
            d.fields.insert("inks".into(), to_json(&own));
            json!(tr(&app.ui.language, "Every ink is set to {lpi} lpi").replace("{lpi}", lpi))
        }
    };
    d.fields.insert(SAY.into(), say);
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use serde_json::json;

    use super::super::super::print_params;
    use super::super::super::tests::click_announcements;
    use crate::dialogs::table_layout_kit as kit;

    /// Print › Output on Separations, over a document with an RGB swatch.
    fn output() -> egui_kittest::Harness<'static, crate::DesignApp> {
        let mut app = kit::app(1, false);
        app.run("swatch.create", json!({"name": "Brand", "color": [200, 40, 30]})).unwrap();
        crate::dialogs::open_print(&mut app);
        for (key, value) in [("section", "output"), ("colorMode", "separations")] {
            app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), json!(value));
        }
        let mut h = kit::harness(app);
        kit::steps(&mut h, 2);
        h
    }

    #[test]
    fn a_shape_needs_a_frequency_and_makes_the_screens_custom() {
        const PICKER: &[Role] = &[Role::ComboBox];
        let mut h = output();
        assert!(kit::disabled(&h, PICKER, "Shape: Black", 0), "no dots without a frequency");
        kit::click(&mut h, &[Role::Button], "Use 85 lpi for All Inks", 0);
        kit::steps(&mut h, 2);
        assert!(!kit::disabled(&h, PICKER, "Shape: Black", 0));
        let round = print_params(kit::draft(&h));
        assert!(round["inks"].as_array().unwrap().iter().all(|ink| ink["frequency"] == 85 && ink.get("dotShape").is_none()), "{round}");
        assert!(round.get("dotShape").is_none(), "{round}");

        kit::pick(&mut h, "Shape: Black", "Diamond");
        kit::pick_named_like(&mut h, "Dot shape", 0, "Line");
        kit::steps(&mut h, 2);
        let params = print_params(kit::draft(&h));
        let shaped: Vec<_> = params["inks"].as_array().unwrap().iter().filter(|ink| ink.get("dotShape").is_some()).collect();
        assert!(shaped.len() == 1 && shaped[0]["ink"] == "Black" && shaped[0]["dotShape"] == "diamond", "{params}");
        assert_eq!(params["dotShape"], "line");
        assert!(kit::picker_shows(&h, "Shape: Cyan", "Line"), "an ink without a shape shows the job's");

        kit::pick_named_like(&mut h, "Screening", 0, "85 lpi / 1200 dpi");
        kit::steps(&mut h, 2);
        let params = print_params(kit::draft(&h));
        assert!(kit::picker_shows(&h, "Screening", "85 lpi / 1200 dpi") && params.get("dotShape").is_none(), "a preset has round dots: {params}");
    }

    #[test]
    fn converting_from_the_job_check_says_what_is_left_and_leaves_print_open() {
        let mut h = output();
        let steps = kit::undo_steps(&h);
        let said = click_announcements(&mut h, Role::Button, "Convert RGB to CMYK (1)");
        kit::steps(&mut h, 2);
        assert!(said.iter().any(|said| said == "Job check updated: no warnings"), "{said:?}");
        assert!(!kit::shows(&h, "Convert RGB to CMYK (1)"), "nothing is left to convert");
        assert_eq!(kit::undo_steps(&h), steps + 1);
        assert_eq!(kit::draft(&h).id, "print");
    }

    /// The notes about placed files come from a read in the background, one for each state of them.
    #[test]
    fn placed_files_are_read_once_and_join_the_other_notes() {
        let mut h = output();
        let reading = |h: &egui_kittest::Harness<'_, crate::DesignApp>| kit::draft(h).b(super::READING);
        assert!(!reading(&h), "nothing is placed");
        let svg = designcraft_engine::cmd::base64_encode(br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#);
        h.state_mut().session.execute("file.place", &json!({"base64": svg, "name": "logo.svg", "x": 72, "y": 72, "width": 90})).unwrap();
        let noted = |h: &egui_kittest::Harness<'_, crate::DesignApp>| super::notes(kit::draft(h)).iter().any(|n| n["kind"] == "unknownImageMode");
        for _ in 0..500 {
            kit::steps(&mut h, 1);
            if noted(&h) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(noted(&h) && !reading(&h));
        // An edit that leaves the files alone keeps what was found.
        h.state_mut().session.execute("swatch.create", &json!({"name": "Spare", "color": {"c": 0, "m": 0, "y": 0, "k": 10}})).unwrap();
        kit::steps(&mut h, 1);
        assert!(noted(&h) && !reading(&h));
    }

    /// What is found in the placed files moves no other row, whenever it comes.
    #[test]
    fn notes_about_placed_files_leave_the_rows_where_they_are() {
        let mut h = output();
        let svg = designcraft_engine::cmd::base64_encode(br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#);
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        for (name, data) in [("logo.svg", svg.as_str()), ("dot.png", png)] {
            h.state_mut().session.execute("file.place", &json!({"base64": data, "name": name, "x": 72, "y": 72, "width": 90})).unwrap();
        }
        let found = |h: &egui_kittest::Harness<'_, crate::DesignApp>| super::listed(kit::draft(h), super::PLACED_NOTES).len();
        for _ in 0..500 {
            kit::steps(&mut h, 1);
            if found(&h) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(found(&h), 2, "a note for each kind of file");
        kit::steps(&mut h, 3);
        assert_eq!(super::warnings("en", kit::draft(&h)), "2 warnings, 1 of them under Placed Graphics");
        let after = kit::rect_of(&h, "Negative").unwrap();
        // As it was while they were being read.
        h.state_mut().placed_files = Default::default();
        kit::steps(&mut h, 3);
        assert!(kit::draft(&h).b(super::READING) && found(&h) == 0);
        assert_eq!(super::warnings("en", kit::draft(&h)), "1 warning");
        assert_eq!(kit::rect_of(&h, "Negative").unwrap(), after);
    }

    /// The spot ink of a placed PDF joins the list once the file has been read, with the preset that stands for every ink.
    #[test]
    fn a_placed_graphics_ink_joins_the_list_with_the_preset() {
        let mut other = kit::app(1, false);
        other.run("swatch.create", json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        let id = other.run("frame.create", json!({"rect": [72, 72, 200, 200]})).unwrap()["id"].clone();
        other.run("object.fill", json!({"swatch": "Gold", "ids": [id]})).unwrap();
        let pdf = other.run("file.exportPdf", json!({})).unwrap()["base64"].clone();

        let mut h = output();
        kit::pick_named_like(&mut h, "Screening", 0, "85 lpi / 1200 dpi");
        kit::steps(&mut h, 2);
        h.state_mut().session.execute("file.place", &json!({"base64": pdf, "name": "gold.pdf", "x": 72, "y": 72, "width": 90})).unwrap();
        let listed = |h: &egui_kittest::Harness<'_, crate::DesignApp>| super::list(kit::draft(h)).iter().any(|ink| ink.name == "Gold");
        for _ in 0..500 {
            kit::steps(&mut h, 1);
            if listed(&h) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(listed(&h) && kit::picker_shows(&h, "Screening", "85 lpi / 1200 dpi"));
        let params = print_params(kit::draft(&h));
        assert!(params["inks"].as_array().unwrap().iter().any(|ink| ink["ink"] == "Gold" && ink["frequency"] == 85), "{params}");
    }

    /// Screening's choice that sets nothing says whose screens apply.
    #[test]
    fn the_cleared_screens_are_the_documents() {
        let mut app = kit::app(1, false);
        app.run("ink.options", json!({"ink": "Black", "frequency": 60})).unwrap();
        crate::dialogs::open_print(&mut app);
        for (key, value) in [("section", "output"), ("colorMode", "separations")] {
            app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), json!(value));
        }
        let mut h = kit::harness(app);
        kit::steps(&mut h, 2);
        assert!(kit::picker_shows(&h, "Screening", "As in Ink Manager"));
        kit::pick_named_like(&mut h, "Screening", 0, "85 lpi / 1200 dpi");
        kit::steps(&mut h, 2);
        kit::pick_named_like(&mut h, "Screening", 0, "As in Ink Manager");
        kit::steps(&mut h, 2);
        assert!(kit::picker_shows(&h, "Screening", "As in Ink Manager"));
        assert!(print_params(kit::draft(&h)).get("inks").is_none());
    }
}
