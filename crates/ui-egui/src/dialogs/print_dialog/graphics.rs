//! Print › Graphics: how much of the images and fonts goes to the printer.
//!
//! The dialog's fields have the names of the `file.print` keys. The output resolution stays in its
//! field, and in the job's parameters, while another Send Data choice has no use for it.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use designcraft_engine::cmd::{DEFAULT_PRINT_OUTPUT_RESOLUTION, PRINT_OUTPUT_RESOLUTIONS, check_print_graphics};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, print_choice, seed_field};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &["sendData", "outputResolution", "compressImages", "fonts"],
    seed,
    params,
    check,
    announcement,
    ..SectionSpec::new("graphics", "Graphics", rows)
};

const SEND_DATA: [(&str, &str); 4] = [("all", "All"), ("optimized", "Optimized Subsampling"), ("proxy", "Proxy (72 ppi)"), ("none", "None")];
const FONTS: [(&str, &str); 2] = [("subset", "Subset"), ("complete", "Complete")];

/// What helps a printer that runs out of memory, in the order to try it.
const MEMORY_HELP: [&str; 4] = [
    "Print fewer pages at a time: Advanced › Split into jobs.",
    "Pick Optimized Subsampling with a lower Output Resolution, or Proxy.",
    "Use Subset fonts.",
    "Use fewer effects and large images on a page.",
];

/// Whether the job uses the output resolution.
fn takes_resolution(d: &Dialog) -> bool {
    d.s("sendData") == "optimized"
}

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let text = |s: &str| tr(lang, s).to_owned();
    let (least, most) = (*PRINT_OUTPUT_RESOLUTIONS.start(), *PRINT_OUTPUT_RESOLUTIONS.end());
    let resolution = ParamKind::number(Some(least), Some(most), DEFAULT_PRINT_OUTPUT_RESOLUTION, 1.0, 0);
    let mut rows = vec![
        Param::section(text("Images")),
        Param::new("sendData", text("Send Data:"), choice(lang, &SEND_DATA, ParamKind::choice)),
        Param::new("outputResolution", text("Output Resolution (dpi):"), resolution).enabled_when("sendData", "optimized"),
    ];
    if !takes_resolution(d) {
        rows.push(Param::content_line("outputResolutionNote", text("Output Resolution applies to Optimized Subsampling.")));
    }
    rows.extend([
        Param::new("compressImages", text("Compress images"), ParamKind::bool(false)),
        Param::section(text("Fonts")),
        Param::new("fonts", text("Download:"), choice(lang, &FONTS, ParamKind::choice)),
        Param::content_line("fontsNote", text("Fonts are embedded in the PDF sent to the printer.")),
        Param::group(text("If the printer runs out of memory")).initially_open(false),
    ]);
    rows.extend(MEMORY_HELP.iter().enumerate().map(|(i, line)| Param::content_line(format!("memoryHelp{i}"), text(line))));
    rows
}

fn seed(d: &mut Dialog, p: &Value) {
    for key in SECTION.keys {
        seed_field(d, p, key);
    }
}

fn params(d: &Dialog, p: &mut Value) {
    p["sendData"] = print_choice(d, "sendData", json!("all"));
    p["outputResolution"] = print_choice(d, "outputResolution", json!(DEFAULT_PRINT_OUTPUT_RESOLUTION));
    p["compressImages"] = json!(d.b("compressImages"));
    p["fonts"] = print_choice(d, "fonts", json!("subset"));
}

fn check(d: &Dialog) -> Option<String> {
    let mut job = json!({});
    params(d, &mut job);
    check_print_graphics(&job).err().map(|e| e.to_string())
}

/// What to say through the polite live region when an edit turned `before` into `after`: that the
/// output resolution, away from the menu that changed, became available or stopped being so.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    let said = match (takes_resolution(before), takes_resolution(after)) {
        (false, true) => "Output Resolution available",
        (true, false) => "Output Resolution unavailable: Send Data is not Optimized Subsampling",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}
