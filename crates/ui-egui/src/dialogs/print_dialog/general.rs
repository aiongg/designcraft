//! Print › General: copies, the pages and their order.

use craft_ui::patterns::form_dialogs::{DialogFields, FieldValue, Param, ParamKind};
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Row;
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, print_choice, seed_field};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &["copies", "collate", "pages", "layouts", "separateJobs", "sequence", "reverseOrder", "spreads"],
    seed,
    params,
    check,
    ..SectionSpec::new("general", "General", rows)
};

/// The names of the active document's alternate layouts, none when it has only one.
fn layouts(app: &DesignApp) -> Vec<String> {
    let names: Vec<String> = app.session.active().map(|st| st.doc.layouts().into_iter().map(|l| l.name).collect()).unwrap_or_default();
    if names.len() > 1 { names } else { Vec::new() }
}

fn rows(app: &mut DesignApp, _: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let layouts = layouts(app);
    let mut ranges = vec![("all", "All"), ("range", "Range:")];
    if !layouts.is_empty() {
        ranges.push(("layouts", "Layouts:"));
    }
    let mut rows = vec![
        Param::new("copies", tr("Copies:"), ParamKind::int(Some(1), Some(999), 1)),
        Param::new("collate", tr("Collate"), ParamKind::bool(true)),
        Param::new("range", tr("Pages:"), choice(lang, &ranges, ParamKind::radio)),
        Param::new("pages", tr("Pages:"), ParamKind::text("1")).under_option("range").beside_previous().hide_caption().enabled_when("range", "range"),
    ];
    if !layouts.is_empty() {
        rows.push(layouts_row(tr("Layouts:"), layouts).enabled_when("range", "layouts"));
        rows.push(Param::new("separateJobs", tr("Print each layout separately"), ParamKind::bool(false)).enabled_when("range", "layouts"));
    }
    let sequences = [("all", "All"), ("odd", "Odd Pages"), ("even", "Even Pages")];
    rows.extend([
        Param::section(tr("Page Order")),
        // Odd and even are positions of single pages, which a job of spreads has none of.
        Param::new("sequence", tr("Sequence:"), choice(lang, &sequences, ParamKind::choice)).enabled_when("spreads", false),
        Param::new("reverseOrder", tr("Reverse Order"), ParamKind::bool(false)),
        Param::new("spreads", tr("Spreads"), ParamKind::bool(false)).on_change(|fields| {
            if fields.bool("spreads") == Some(true) {
                fields.set("sequence", "all");
            }
        }),
    ]);
    rows
}

/// The layouts to print, a check box each; the field holds the ticked names in document order.
fn layouts_row(label: String, names: Vec<String>) -> Param {
    let all = FieldValue::Json(json!(names));
    Param::custom("layouts", label, move |ui, fields, _| {
        let chosen = ticked(fields);
        let mut next = chosen.clone();
        let shown = Row::new().id_salt("print_layouts").wrap(true).show(ui, |ui, _| {
            for name in &names {
                let checked = chosen.contains(name);
                let out = Checkbox::new(Bind::given(checked)).label(name.clone()).id_salt(("print_layout", name.clone())).show(ui);
                match out.events.committed().copied() {
                    Some(true) if !checked => next.push(name.clone()),
                    Some(false) if checked => next.retain(|kept| kept != name),
                    _ => {}
                }
            }
        });
        if next != chosen {
            let next: Vec<&String> = names.iter().filter(|name| next.contains(name)).collect();
            fields.set("layouts", FieldValue::Json(json!(next)));
        }
        shown.output
    })
    .opens_with(all)
}

fn ticked(fields: &DialogFields) -> Vec<String> {
    match fields.get("layouts") {
        Some(FieldValue::Json(v)) => serde_json::from_value(v.clone()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn seed(d: &mut Dialog, p: &Value) {
    for key in ["copies", "collate", "sequence", "reverseOrder", "spreads"] {
        seed_field(d, p, key);
    }
}

fn params(d: &Dialog, p: &mut Value) {
    let spreads = d.b("spreads");
    p["copies"] = json!(d.n("copies").unwrap_or(1.0).max(1.0) as u64);
    p["collate"] = d.fields.get("collate").filter(|v| !v.is_null()).cloned().unwrap_or(json!(true));
    p["pages"] = if d.s("range") == "range" { json!(d.s("pages")) } else { Value::Null };
    if d.s("range") == "layouts" {
        p["layouts"] = d.fields.get("layouts").cloned().unwrap_or_else(|| json!([]));
        p["separateJobs"] = json!(d.b("separateJobs"));
    }
    p["sequence"] = if spreads { json!("all") } else { print_choice(d, "sequence", json!("all")) };
    p["reverseOrder"] = json!(d.b("reverseOrder"));
    p["spreads"] = json!(spreads);
}

fn check(d: &Dialog) -> Option<String> {
    copies_error(d).or_else(|| {
        let none = d.fields.get("layouts").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty));
        (d.s("range") == "layouts" && none).then(|| "Choose at least one layout.".to_string())
    })
}

/// Why the Copies field can't print as typed: a value that isn't a whole number from 1 to 999. Left empty, the job
/// prints one copy.
fn copies_error(d: &Dialog) -> Option<String> {
    let typed = match d.fields.get("copies") {
        None | Some(Value::Null) => return None,
        Some(Value::String(s)) if s.trim().is_empty() => return None,
        Some(_) => d.n("copies"),
    };
    match typed {
        Some(n) if n.fract() == 0.0 && (1.0..=999.0).contains(&n) => None,
        _ => Some("Copies must be a whole number from 1 to 999.".to_string()),
    }
}
