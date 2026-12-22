//! The Print as Bitmap and Split into jobs rows of the Print dialog's Advanced section.
//!
//! The dialog's fields: `asBitmap`, `bitmapResolution`, `splitJobs` and `pagesPerJob`. The number
//! of pages stays in its field while the split is off; the job's parameters carry it only when on.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use designcraft_engine::cmd::{DEFAULT_PRINT_BITMAP_RESOLUTION, PRINT_BITMAP_RESOLUTIONS, PRINT_PAGES_PER_JOB, check_print_parts};
use serde_json::{Value, json};

use super::{color, print_choice, seed_field};
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The `file.print` keys these rows write.
pub(super) const KEYS: [&str; 3] = ["asBitmap", "bitmapResolution", "pagesPerJob"];

/// How many pages a job holds when the split is first switched on.
pub(super) const PAGES: i64 = 10;

/// Why a proof takes no Print as Bitmap.
const NO_BITMAP: &str = "A proof prints only with Print as Bitmap off: its pages are already pictures.";

/// Whether the copies must come out as whole sets, which page groups would mix.
fn collated_copies(d: &Dialog) -> bool {
    d.n("copies").unwrap_or(1.0) > 1.0 && d.fields.get("collate").and_then(Value::as_bool).unwrap_or(true)
}

pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let text = |s: &str| tr(lang, s).to_owned();
    let (least, most) = (*PRINT_BITMAP_RESOLUTIONS.start(), *PRINT_BITMAP_RESOLUTIONS.end());
    let resolution = ParamKind::number(Some(least), Some(most), DEFAULT_PRINT_BITMAP_RESOLUTION, 1.0, 0);
    let pages = |n: usize| i64::try_from(n).ok();
    let proof = color::proof(d);
    let bitmap = Param::new("asBitmap", text("Print as Bitmap"), ParamKind::bool(false));
    let mut rows = vec![
        Param::section(text("Bitmap")),
        // One that is on stays within reach, to turn it off.
        if proof && !d.b("asBitmap") { bitmap.disabled() } else { bitmap },
        Param::new("bitmapResolution", text("Resolution (dpi):"), resolution).enabled_when("asBitmap", true),
    ];
    if proof || d.b("asBitmap") {
        let note = if proof { NO_BITMAP } else { "Pages are sent as pictures. The printer's own resolution should be at least this." };
        rows.push(Param::content_line("bitmapNote", text(note)));
    }
    rows.extend([
        Param::section(text("Jobs")),
        Param::new("splitJobs", text("Split into jobs of"), ParamKind::bool(false)),
        Param::new(
            "pagesPerJob",
            text("Pages in each job:"),
            ParamKind::int(pages(*PRINT_PAGES_PER_JOB.start()), pages(*PRINT_PAGES_PER_JOB.end()), PAGES),
        )
        .unit_label(text("pages"))
        .beside_previous()
        .hide_caption()
        .enabled_when("splitJobs", true),
    ]);
    if d.b("splitJobs") && collated_copies(d) {
        rows.push(Param::content_line("splitJobsError", text("Turn Collate off to split several copies into jobs.")));
    }
    rows
}

pub(super) fn seed(d: &mut Dialog, p: &Value) {
    for key in KEYS {
        seed_field(d, p, key);
    }
    if p.get("pagesPerJob").is_some_and(|v| !v.is_null()) {
        d.fields.insert("splitJobs".into(), json!(true));
    }
}

pub(super) fn params(d: &Dialog, p: &mut Value) {
    p["asBitmap"] = json!(d.b("asBitmap"));
    p["bitmapResolution"] = print_choice(d, "bitmapResolution", json!(DEFAULT_PRINT_BITMAP_RESOLUTION));
    if d.b("splitJobs") {
        p["pagesPerJob"] = print_choice(d, "pagesPerJob", json!(PAGES));
    }
}

/// Why these settings can't print, with the copies, the colour mode and the proof of the other sections.
pub(super) fn check(d: &Dialog) -> Option<String> {
    if color::proof(d) && d.b("asBitmap") {
        return Some(NO_BITMAP.to_owned());
    }
    if d.b("splitJobs") && collated_copies(d) {
        return Some("Turn Collate off to split several copies into jobs.".to_owned());
    }
    let mut job = json!({"colorMode": print_choice(d, "colorMode", json!("unchanged"))});
    params(d, &mut job);
    check_print_parts(&job).err().map(|e| e.to_string())
}

/// What to say through the polite live region when an edit turned `before` into `after`: that a
/// number field became available or stopped being so.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    let changed = |key: &str| (before.b(key) != after.b(key)).then(|| after.b(key));
    let said = match (changed("asBitmap"), changed("splitJobs")) {
        (Some(true), _) => "Resolution available",
        (Some(false), _) => "Resolution unavailable: Print as Bitmap is off",
        (_, Some(true)) => "Pages in each job available",
        (_, Some(false)) => "Pages in each job unavailable: Split into jobs is off",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}
