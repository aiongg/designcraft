//! File › Print: the dialog's draft, the `file.print` parameters it stands for, and its confirm.

use serde_json::{Value, json};

use super::{Dialog, link_forms, marks_params, page_numbering_param};
use crate::DesignApp;

mod form;
#[cfg(test)]
mod tests;

pub(crate) use form::PRINT;

/// File › Print, with the printers the system knows.
pub fn open_print(app: &mut DesignApp) {
    let p = app.session.execute("file.printers", &json!({})).unwrap_or_default();
    let printer = p["default"].as_str().map(str::to_string).or_else(|| p["printers"][0].as_str().map(str::to_string)).unwrap_or_default();
    app.ui.dialog = Some(Dialog::new(
        "print",
        json!({
            "printers": p["printers"],
            "defaultPrinter": p["default"],
            "printer": printer,
            "copies": 1,
            "collate": true,
            "grayscale": false,
            "range": "all",
            "pages": "1",
            "sequence": "all",
            "reverseOrder": false,
            "spreads": false,
            "scaling": "shrinkToFit",
            "duplex": "default",
            "bleed": false,
            "marksCrop": false,
            "marksBleed": false,
            "marksPageInfo": false,
            "marksWeight": "0.25 pt",
            "marksOffset": "6 pt",
            "standard": "none",
            "flatten": "",
            "compressImages": false,
        }),
    ));
}

/// Queue choices common to the print command and the Windows properties dialog.
pub(super) fn print_job_params(d: &Dialog) -> Value {
    let printer = d.s("printer");
    json!({
        "printer": if printer.is_empty() { Value::Null } else { json!(printer) },
        "copies": d.n("copies").unwrap_or(1.0).max(1.0) as u64,
        "collate": d.fields.get("collate").filter(|v| !v.is_null()).cloned().unwrap_or(json!(true)),
        "duplex": print_choice(d, "duplex", json!("default")),
        "grayscale": d.b("grayscale"),
        "media": d.fields.get("media").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null),
    })
}

/// Whether the Print dialog's draft asks for printer's marks: an individual mark, or the legacy boolean `marks: true`.
fn print_marks_on(d: &Dialog) -> bool {
    d.b("marksCrop") || d.b("marksBleed") || d.b("marksPageInfo") || d.b("marks")
}

/// Why the Print dialog's mark weight or offset cannot be used, when marks are on and the text is not a measure.
fn print_marks_error(d: &Dialog) -> Option<String> {
    if !print_marks_on(d) {
        return None;
    }
    [("marksWeight", "Enter the mark weight as a measure."), ("marksOffset", "Enter the mark offset as a measure.")]
        .into_iter()
        .find(|(k, _)| d.fields.contains_key(*k) && d.pt(k).is_none())
        .map(|(_, e)| e.to_string())
}

/// Why the Print dialog's Copies field can't print as typed: a value that isn't a whole number from
/// 1 to 999. Left empty, the job prints one copy.
fn print_copies_error(d: &Dialog) -> Option<String> {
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

/// A choice field as `file.print` takes it: a text as typed, a boolean or number as given, and `fallback` when it is
/// missing, null or empty.
fn print_choice(d: &Dialog, k: &str, fallback: Value) -> Value {
    match d.fields.get(k) {
        None | Some(Value::Null) => fallback,
        Some(Value::String(s)) if s.is_empty() => fallback,
        Some(v) => v.clone(),
    }
}

/// The `file.print` options the Print dialog's fields stand for (alternate-layout choices aside).
pub(crate) fn print_params(d: &Dialog) -> Value {
    let pages = if d.s("range") == "range" { json!(d.s("pages")) } else { Value::Null };
    // A draft that sets the legacy boolean `marks: true` directly, with no individual mark, has all three marks on.
    let mut marks = marks_params(d);
    if !(d.b("marksCrop") || d.b("marksBleed") || d.b("marksPageInfo")) && d.b("marks") {
        for key in ["crop", "bleed", "pageInfo"] {
            marks[key] = json!(true);
        }
    }
    let spreads = d.b("spreads");
    let mut params = print_job_params(d);
    params["pages"] = pages;
    params["sequence"] = if spreads { json!("all") } else { print_choice(d, "sequence", json!("all")) };
    params["reverseOrder"] = json!(d.b("reverseOrder"));
    params["spreads"] = json!(spreads);
    params["scaling"] = print_choice(d, "scaling", json!("shrinkToFit"));
    params["bleed"] = json!(d.b("bleed"));
    params["marks"] = marks;
    params["standard"] = print_choice(d, "standard", json!("none"));
    params["flatten"] = print_choice(d, "flatten", json!(false));
    params["compressImages"] = json!(d.b("compressImages"));
    params
}

/// Print: the checks, then `file.print` with the draft's settings. A refusal keeps the dialog open, saying why.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    if let Some(e) = print_marks_error(&d).or_else(|| print_copies_error(&d)) {
        // Keep the dialog open, saying why, rather than print with a default weight, offset or copy count.
        let mut d = d.clone();
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
        return Err(e);
    }
    let mut params = print_params(&d);
    params["pageNumbering"] = page_numbering_param(app);
    if d.s("range") == "layouts" {
        let chosen = d.fields.get("layouts").cloned().unwrap_or_else(|| json!([]));
        if chosen.as_array().is_some_and(Vec::is_empty) {
            // Keep the dialog open, saying why.
            let e = "Choose at least one layout.".to_string();
            let mut d = d.clone();
            d.fields.insert("status".into(), json!(e));
            d.announce_status = true;
            app.ui.dialog = Some(d);
            return Err(e);
        }
        params["layouts"] = chosen;
        params["separateJobs"] = json!(d.b("separateJobs"));
    }
    // Missing or modified links are said before printing, not after.
    let d = match link_forms::hold_output(app, d) {
        Ok(d) => d,
        Err(held) => return held,
    };
    #[cfg(windows)]
    if let Some(error) = d.print_driver.error.clone() {
        app.ui.dialog = Some(d);
        return Err(error);
    }
    #[cfg(windows)]
    app.session.stage_print_driver_settings(d.print_driver.settings.clone());
    let result = app.run("file.print", params);
    #[cfg(windows)]
    app.session.stage_print_driver_settings(None);
    let r = match result {
        Ok(r) => r,
        Err(e) => {
            // Keep the dialog (and the layouts chosen) open, saying why.
            let mut d = d;
            d.fields.insert("status".into(), json!(e));
            d.announce_status = true;
            app.ui.dialog = Some(d);
            return Err(e);
        }
    };
    let printer = r["printer"].as_str().unwrap_or_else(|| crate::i18n::tr(&app.ui.language, "the default printer"));
    app.status(
        crate::i18n::tr(&app.ui.language, "Submitted {count} page(s) to {printer}")
            .replace("{count}", &r["pages"].to_string())
            .replace("{printer}", printer),
    );
    Ok(r)
}
