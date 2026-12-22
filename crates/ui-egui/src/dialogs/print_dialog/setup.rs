//! Print › Setup: the paper, the scaling and two-sided printing.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, print_choice, seed_field};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec =
    SectionSpec { keys: &["media", "scaling", "duplex"], seed, params, ..SectionSpec::new("setup", "Setup", rows) };

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut rows = Vec::new();
    // The queue's papers, once it has said which it offers.
    let papers = papers(d);
    if !papers.is_empty() {
        let mut options = vec![(String::new(), tr("Printer default").into())];
        options.extend(papers.iter().map(|(key, label)| (key.clone(), label.clone().into())));
        rows.push(Param::new("media", tr("Paper Size"), ParamKind::choice(options, None)));
    }
    let scalings = [("shrinkToFit", "Shrink to Fit"), ("exact", "Actual Size")];
    let sides = [("default", "Printer default"), ("off", "One-sided"), ("longEdge", "Long edge"), ("shortEdge", "Short edge")];
    rows.extend([
        Param::new("scaling", tr("Scaling:"), choice(lang, &scalings, ParamKind::choice)),
        Param::new("duplex", tr("Two-sided:"), choice(lang, &sides, ParamKind::choice)),
    ]);
    rows
}

/// The paper sizes of the chosen queue as (key, label); none while it hasn't answered, and off CUPS.
#[cfg(unix)]
pub(super) fn papers(d: &Dialog) -> &[(String, String)] {
    d.print_queue.papers()
}

#[cfg(not(unix))]
pub(super) fn papers(_: &Dialog) -> &[(String, String)] {
    &[]
}

fn seed(d: &mut Dialog, p: &Value) {
    seed_field(d, p, "scaling");
    seed_field(d, p, "duplex");
}

fn params(d: &Dialog, p: &mut Value) {
    p["scaling"] = print_choice(d, "scaling", json!("shrinkToFit"));
    p["duplex"] = print_choice(d, "duplex", json!("default"));
    p["media"] = print_choice(d, "media", Value::Null);
}
