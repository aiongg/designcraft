//! The Print dialog's rows for traps, in Output under the separations: whether the plates are trapped, the memory it
//! takes, and what to do instead. The checklist can be opened in every color mode.
//!
//! The dialog's fields: `trapping`, the `file.print` key, and `trapChecklist`, whether the checklist shows. The choice
//! stays in its field while the color mode has no use for it; the job's parameters carry it only with separations.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{job_params, print_choice, same_document, seed_field};
use crate::DesignApp;
use crate::dialogs::{Dialog, trap_forms};
use crate::i18n::tr;

/// The `file.print` key these rows write.
pub(super) const KEY: &str = "trapping";
/// The field that shows the checklist.
const CHECKLIST: &str = "trapChecklist";

const CHOICES: [(&str, &str); 2] = [("off", "Off"), ("builtIn", "Application Built-In")];

const SEPARATIONS_ONLY: &str = "Trapping applies to separations only.";
const HELP: &str = "Other ways to avoid gaps: build touching colors from shared process inks, overprint black, set overprint in Attributes, or trap in the drawing program. Jobs with a single ink and digital presses need no traps. Look closely at large solids and fine detail.";

fn separations(d: &Dialog) -> bool {
    d.s("colorMode") == "separations"
}

fn on(d: &Dialog) -> bool {
    separations(d) && d.s(KEY) == "builtIn"
}

pub(super) fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.clone();
    let text = |s: &str| tr(&lang, s).to_owned();
    // A book has no document to ask, nor has a preset without an open one.
    let has_document = d.fields.contains_key(super::DOCUMENT);
    // The section's rows are made in every pass; the document is asked only while they show.
    let shown = has_document && d.s("section") == super::output::SECTION.id;
    let mut rows = if separations(d) {
        vec![Param::new(KEY, text("Trapping:"), choice(&lang, &CHOICES, ParamKind::choice))]
    } else {
        vec![Param::read_only_text("trappingOff", text("Trapping:"), text("Off")), Param::content_line("trappingNote", text(SEPARATIONS_ONLY))]
    };
    if shown && on(d) {
        rows.push(Param::content_line("trappingMemory", memory(app, d, &lang)));
    }
    // What to look at is read before traps are chosen, so it shows whatever the job prints.
    if has_document {
        rows.push(Param::new(CHECKLIST, text("Show Trapping Checklist"), ParamKind::bool(false)));
    }
    if shown && d.b(CHECKLIST) {
        let lines = checklist(app, d, &lang).into_iter().enumerate();
        rows.extend(lines.map(|(at, line)| Param::content_line(format!("trappingCheck{at}"), line)));
    }
    if separations(d) {
        rows.push(Param::content_line("trappingHelp", text(HELP)));
    }
    rows
}

/// What the query `id` says of the job in the draft's own document, asked again only when the document or the job changes.
fn ask(app: &mut DesignApp, d: &Dialog, id: &'static str) -> Result<Value, String> {
    same_document(app, d)?;
    let job = job_params(app, d);
    let given = json!({"colorMode": job["colorMode"], "plateResolution": job["plateResolution"], "spreads": job["spreads"]});
    let state = app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision));
    let ctx = app.egui_ctx.clone();
    let mut answer = || app.session.execute(id, &given).map_err(|e| e.to_string());
    match (state, ctx) {
        (Some((uid, epoch, revision)), Some(ctx)) => (*trap_forms::kept(&ctx, id, (uid, epoch, revision, &given.to_string()), answer)).clone(),
        // Before the window's first frame there is nowhere to keep it.
        _ => answer(),
    }
}

/// The memory the traps take, or why a page can't be trapped.
fn memory(app: &mut DesignApp, d: &Dialog, lang: &str) -> String {
    match ask(app, d, "trap.estimate") {
        Ok(estimate) if estimate["page"].is_null() => tr(lang, "No page has a trap preset that makes traps at this resolution.").to_owned(),
        Ok(estimate) => {
            let megabytes = estimate["memoryBytes"].as_u64().unwrap_or(0).div_ceil(1 << 20);
            tr(lang, "Needs about {count} MB of memory").replace("{count}", &megabytes.to_string())
        }
        Err(why) => format!("{} {why}", tr(lang, "Warning:")),
    }
}

fn checklist(app: &mut DesignApp, d: &Dialog, lang: &str) -> Vec<String> {
    let list = match ask(app, d, "trap.check") {
        Ok(list) => list,
        Err(why) => return vec![format!("{} {why}", tr(lang, "Warning:"))],
    };
    let line = |item: &Value| {
        let of = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
        let state = match of("state").as_str() {
            "ready" => "Ready",
            "check" => "Check",
            "notReady" => "Not ready",
            _ => "Info",
        };
        format!("{}: {} — {}", tr(lang, &of("label")), tr(lang, state), tr(lang, &of("text")))
    };
    list["items"].as_array().into_iter().flatten().map(line).collect()
}

pub(super) fn seed(d: &mut Dialog, p: &Value) {
    seed_field(d, p, KEY);
}

pub(super) fn params(d: &Dialog, p: &mut Value) {
    if separations(d) {
        p[KEY] = print_choice(d, KEY, json!("off"));
    }
}

/// What to say through the polite live region when an edit turned `before` into `after`: that a line came with the traps.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    (separations(before) && !on(before) && on(after)).then(|| tr(lang, "Trapping is on: memory estimate available").to_owned())
}
