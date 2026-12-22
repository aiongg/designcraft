//! Print Booklet's Summary: what the plan and the print settings come to, as rows of a name and a value, the conflicts, and
//! the notes apart from them.

use craft_theme::variant::Tone;
use craft_ui::patterns::form_dialogs::{DialogFields, Param, ParamRows, open_fields};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::notices::{Notice, NoticeLayout};
use designcraft_geom::format_measure;
use egui::Ui;
use serde_json::{Map, Value};

use super::plan::{Conflict, Level, Planned, State};
use super::preview::is_gray;
use super::setup::kind_name;
use super::{CUSTOM, DUPLEX, document, length, offers, prints, signature_size};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// A heading and its rows.
type Group = (String, Vec<(String, String)>);

/// The groups, top to bottom. A row about an option the booklet type doesn't have is left out.
pub(super) fn groups(app: &DesignApp, d: &Dialog, planned: &Planned) -> Vec<Group> {
    let lang = app.ui.language.as_str();
    let text = |s: &str| tr(lang, s).to_owned();
    let on = |on: bool| text(if on { "On" } else { "Off" });
    let measure = |points: f64| format_measure(points, d.unit);
    let size = |[width, height]: [f64; 2]| format!("{} × {}", measure(width), measure(height));
    let (plan, settings) = (&planned.plan, &planned.settings.settings);
    let kind = d.s("type");
    let offers = offers(&kind);
    let sum = |count: fn(&super::plan::Part) -> usize| plan.parts.iter().map(count).sum::<usize>().to_string();
    let row = |rows: &mut Vec<(String, String)>, label: &str, value: String| rows.push((text(label), value));

    let mut about = Vec::new();
    row(&mut about, "Booklet Type:", kind_name(lang, &kind));
    if let Some(st) = document(app, d) {
        row(&mut about, "Binding:", text(if st.doc.settings.right_to_left_binding { "Right to Left" } else { "Left to Right" }));
    }
    let range = d.s("pages");
    row(&mut about, "Range:", if range.trim().is_empty() { text("All pages") } else { range.trim().to_owned() });
    let pages = sum(|part| part.pages.len());
    let imposed = if plan.parts.len() > 1 {
        text("{pages} in {parts} parts").replace("{pages}", &pages).replace("{parts}", &plan.parts.len().to_string())
    } else {
        pages
    };
    row(&mut about, "Pages imposed:", imposed);
    // The parts may differ; their pages don't within one.
    let mut sizes: Vec<String> = plan.parts.iter().map(|part| size(part.page_size)).collect();
    sizes.dedup();
    row(&mut about, "Page size:", sizes.join(", "));
    if offers.signatures {
        row(&mut about, "Signature Size:", signature_size(d).map_or_else(|| d.s("signatureSize"), |size| size.to_string()));
    }
    if offers.folds {
        row(&mut about, "Signatures:", sum(|part| part.signatures));
        row(&mut about, "Sheets:", sum(|part| part.sheets.unwrap_or(0)));
    }
    row(&mut about, "Printer spreads:", plan.spreads.len().to_string());
    let blank = plan.spreads.iter().flat_map(|spread| &spread.cells).filter(|page| page.is_none()).count();
    row(&mut about, "Blank pages added:", blank.to_string());
    for (label, count) in [
        ("Blank pages left out:", plan.parts.iter().map(|part| part.blank_pages_left_out).sum::<usize>()),
        ("Blank sheets left out:", plan.parts.iter().map(|part| part.blank_sheets_left_out).sum()),
        ("Pages on hidden spreads left out:", plan.skipped_hidden),
    ] {
        if count > 0 {
            row(&mut about, label, count.to_string());
        }
    }

    let mut layout = Vec::new();
    let field = |key: &str| length(d, key).map_or_else(|| d.s(key), measure);
    if offers.space_between {
        row(&mut layout, "Space Between Pages:", field("spaceBetween"));
    }
    if offers.signatures {
        row(&mut layout, "Bleed Between Pages:", field("bleedBetween"));
    }
    if offers.folds {
        row(&mut layout, "Creep:", field("creep"));
    }
    let sides = ["Top", "Bottom", "Left", "Right"].iter().zip(plan.margins());
    let margins = sides.map(|(side, points)| format!("{} {}", tr(lang, side), measure(points))).collect::<Vec<_>>().join(", ");
    row(&mut layout, "Margins:", format!("{margins} ({})", tr(lang, if d.b("autoMargins") { "automatic" } else { "manual" })));
    if let Some(part) = plan.parts.first().filter(|part| part.scale > 0.0) {
        row(&mut layout, "Printer spread size:", size(part.trim.map(|side| side / part.scale)));
    }
    let paper = d.s("paper");
    let paper = match (paper.as_str(), plan.parts.first()) {
        ("", _) | (_, None) => text("Printer Spread Size"),
        (_, Some(part)) => {
            let name = if paper == CUSTOM { text("Custom") } else { paper.clone() };
            let percent = (part.scale * 1000.0).floor() / 10.0;
            format!("{name}, {}, {}", size(part.sheet_size), tr(lang, "scaled to {percent}%").replace("{percent}", &percent.to_string()))
        }
    };
    row(&mut layout, "Paper:", paper);

    let mut print = Vec::new();
    let preset = match d.s("settingsFrom").as_str() {
        CUSTOM => text("Custom"),
        "preset" => d.s("preset"),
        _ => text("Current Document Settings"),
    };
    row(&mut print, "Print Preset:", preset);
    row(&mut print, "Marks:", marks(lang, settings));
    let bleed = match settings.get("bleed") {
        None | Some(Value::Null | Value::Bool(false)) => text("None"),
        Some(Value::Bool(true)) => text("Document bleed"),
        Some(Value::Number(points)) => measure(points.as_f64().unwrap_or_default()),
        Some(sides) => sides.as_array().into_iter().flatten().filter_map(Value::as_f64).map(measure).collect::<Vec<_>>().join(", "),
    };
    row(&mut print, "Bleed:", bleed);
    let gray = prints(d) && is_gray(settings);
    let converts = settings.get("output").is_some_and(|output| output.get("conversion").is_some_and(|c| !c.is_null() && c != "none"));
    let color = if gray {
        "Composite Gray"
    } else if converts {
        "Converted for the output"
    } else {
        "Unchanged"
    };
    row(&mut print, "Color:", text(color));
    let sequence = match settings.get("sequence").and_then(Value::as_str) {
        Some("odd") => "Odd Pages",
        Some("even") => "Even Pages",
        _ => "All",
    };
    row(&mut print, "Sequence:", text(sequence));
    row(&mut print, "Reverse Order:", on(settings.get("reverseOrder") == Some(&Value::Bool(true))));
    if offers.folds {
        row(&mut print, "Print Blank Printer Spreads:", on(d.b("printBlankSpreads")));
    }
    row(&mut print, "Print Blank Pages:", on(settings.get("printBlankPages") != Some(&Value::Bool(false))));

    let mut printer = Vec::new();
    if prints(d) {
        row(&mut printer, "Printer:", d.s("printer"));
        row(&mut printer, "Copies:", d.s("copies"));
        let duplex = d.s("duplex");
        let name = DUPLEX.iter().find(|(id, _)| *id == duplex).map_or(duplex.as_str(), |(_, name)| tr(lang, name));
        row(&mut printer, "Two-sided:", name.to_owned());
    } else {
        row(&mut printer, "Destination:", text("PDF file"));
    }
    vec![(text("Document"), about), (text("Layout"), layout), (text("Print Settings"), print), (text("Printer"), printer)]
}

/// The marks that are on, in words.
fn marks(lang: &str, settings: &Map<String, Value>) -> String {
    let marks = settings.get("marks").unwrap_or(&Value::Null);
    let plain = ["crop", "bleed", "pageInfo"];
    let names = [
        ("crop", "Crop Marks"),
        ("bleed", "Bleed Marks"),
        ("registration", "Registration Marks"),
        ("colorBars", "Color Bars"),
        ("pageInfo", "Page Information"),
    ];
    let on = |mark: &str| marks[mark] == true || (marks == true && plain.contains(&mark));
    let on: Vec<&str> = names.iter().filter(|(mark, _)| on(mark)).map(|(_, name)| tr(lang, name)).collect();
    if on.is_empty() { tr(lang, "None").to_owned() } else { on.join(", ") }
}

/// The heading over the conflicts.
pub(super) fn heading(lang: &str, count: usize) -> String {
    if count == 0 { tr(lang, "No conflicts").to_owned() } else { tr(lang, "Conflicts and warnings ({n})").replace("{n}", &count.to_string()) }
}

/// The conflict's level and text: "Error: Pages must be one size…".
fn line(lang: &str, conflict: &Conflict) -> String {
    let level = match conflict.level {
        Level::Error => "Error:",
        Level::Warning => "Warning:",
        Level::Info => "Note:",
    };
    format!("{} {}", tr(lang, level), sentence(tr(lang, &conflict.message)))
}

/// `text` with a capital first letter.
pub(super) fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Shows the Summary.
pub(super) fn show(app: &DesignApp, ui: &mut Ui, d: &Dialog, state: &State) {
    let lang = app.ui.language.as_str();
    Stack::new().id_salt("booklet_summary").fill_width().show(ui, |ui, _| {
        if !state.is_current() {
            Text::new(tr(lang, "Waiting for a valid value").to_owned()).show(ui);
        }
        if let Some(planned) = state.planned() {
            let mut rows = Vec::new();
            for (heading, lines) in groups(app, d, planned) {
                rows.push(Param::section(heading.clone()));
                rows.extend(
                    lines.into_iter().enumerate().map(|(at, (label, value))| Param::read_only_text(format!("summary.{heading}.{at}"), label, value)),
                );
            }
            let mut fields = DialogFields::default();
            open_fields(&rows, &mut fields);
            let _ = ParamRows::new(tr(lang, "Summary").to_owned(), &rows, Bind::given(fields)).show(ui);
        }
        let conflicts = state.conflicts();
        Text::new(heading(lang, conflicts.len())).sizing(Sizing::FillWidth).show(ui);
        let notes = state.notes();
        for (at, conflict) in conflicts.iter().chain(&notes).enumerate() {
            if at == conflicts.len() {
                Text::new(tr(lang, "Notes").to_owned()).sizing(Sizing::FillWidth).show(ui);
            }
            let tone = match conflict.level {
                Level::Error => Tone::Bad,
                Level::Warning => Tone::Warn,
                Level::Info => Tone::Info,
            };
            let _ = Notice::new(tone, line(lang, conflict)).layout(NoticeLayout::Inline).id_salt(("booklet_conflict", at)).show(ui);
        }
    });
}
