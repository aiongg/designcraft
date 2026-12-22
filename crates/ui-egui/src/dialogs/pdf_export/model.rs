//! What the Export PDF dialog's fields mean, in one place: as the settings the shared Save PDF dialog's own rows edit
//! (`PdfSettings`), as the parameters of `file.exportPdf`, and as a preset's parameters give them.
//!
//! `Dialog.fields` holds every value once, under the names the saved settings (`UiState.pdf_export`) and automation
//! use, and as the command takes it (`x1a`, `1.4`, `high`). This app's own rows edit the fields themselves. The shared
//! dialog's rows edit the settings [`settings`] makes from them, and [`write`] puts back what they changed. The
//! settings also mirror the standard, version and codecs, which the shared rows go by; a change there is not read back.

use craft_pdf::settings::{
    Changes, Choice, ColorConversion, Compatibility, Downsample, ImageCodec, ImageCompression, JpegQuality, MonoCompression, PdfSettings, Printing,
    Standard,
};
use designcraft_doc::{FlattenerSettings, OutputParams};
use designcraft_engine::cmd::{PdfState, Unavailable, pdf_unavailable, srgb_output};
use designcraft_engine::separations::Standard as EngineStandard;
use serde_json::{Map, Value, json};

use super::ID;
use crate::dialogs::{Dialog, marks_bleed};
use crate::i18n::tr;

/// The fields the two passwords are typed in.
pub(super) const PASSWORDS: [&str; 2] = ["openPassword", "permissionsPassword"];

/// The check box that asks for each of [`PASSWORDS`].
pub(super) const PASSWORD_SWITCHES: [&str; 2] = ["openPasswordOn", "permissionsPasswordOn"];

/// The passwords as they were typed again to confirm them.
pub(super) const CONFIRMED: &str = "passwordsConfirmed";

/// The permissions a permissions password limits, and the metadata's encryption: as the passwords, no preset holds them.
const LIMITS: [&str; 5] = ["printing", "changes", "copy", "screenReader", "plaintextMetadata"];

/// Why the dialog has just lost the passwords it had, until it has said so. Named without the word, which marks a text to
/// be left out of what automation reads.
const UNPROTECTED: &str = "unprotected";

/// The reasons that aren't the engine's.
const PRESETS_HAVE_NONE: &str = "Presets have none.";
const MERGES_HAVE_NONE: &str = "Pages of several documents are merged.";

/// The `preset` of a dialog whose values come from no preset.
pub(super) const CUSTOM: &str = "Custom";

/// The image classes of Export PDF › Compression: field prefix and caption.
pub(in crate::dialogs) const PDF_IMAGE_CLASSES: [(&str, &str); 3] =
    [("color", "Color Images"), ("gray", "Grayscale Images"), ("mono", "Monochrome Images")];

/// The settings with a row of this app's own that a preset fills: the field, the section of its row and its label.
pub(super) const HOST_KEYS: [(&str, &str, &str); 43] = [
    ("standard", "general", "Standard"),
    ("compatibility", "general", "Compatibility"),
    ("spreads", "general", "Spreads"),
    ("view", "general", "View"),
    ("pageLayout", "general", "Layout"),
    ("fullScreen", "general", "Open in Full Screen Mode"),
    ("layers", "general", "Export Layers"),
    ("bookmarks", "general", "Bookmarks"),
    ("hyperlinks", "general", "Hyperlinks"),
    ("guides", "general", "Visible Guides and Grids"),
    ("includeHiddenSpreads", "general", "Include Hidden Spreads"),
    ("tagged", "general", "Tagged PDF"),
    ("colorDownsample", "compression", "Color Images: Downsampling"),
    ("colorPpi", "compression", "Color Images: Resolution (ppi)"),
    ("colorAbove", "compression", "Color Images: For images above (ppi)"),
    ("colorCompression", "compression", "Color Images: Compression"),
    ("colorQuality", "compression", "Color Images: Quality"),
    ("grayDownsample", "compression", "Grayscale Images: Downsampling"),
    ("grayPpi", "compression", "Grayscale Images: Resolution (ppi)"),
    ("grayAbove", "compression", "Grayscale Images: For images above (ppi)"),
    ("grayCompression", "compression", "Grayscale Images: Compression"),
    ("grayQuality", "compression", "Grayscale Images: Quality"),
    ("monoDownsample", "compression", "Monochrome Images: Downsampling"),
    ("monoPpi", "compression", "Monochrome Images: Resolution (ppi)"),
    ("monoAbove", "compression", "Monochrome Images: For images above (ppi)"),
    ("monoCompression", "compression", "Monochrome Images: Compression"),
    ("cropToFrames", "compression", "Crop Image Data to Frames"),
    ("bleed", "marks", "Bleed"),
    ("slug", "marks", "Slug Area"),
    ("marksCrop", "marks", "Crop Marks"),
    ("marksBleed", "marks", "Bleed Marks"),
    ("marksRegistration", "marks", "Registration Marks"),
    ("marksColorBars", "marks", "Color Bars"),
    ("marksPageInfo", "marks", "Page Information"),
    ("marksType", "marks", "Type:"),
    ("marksWeight", "marks", "Weight:"),
    ("marksOffset", "marks", "Offset:"),
    ("destination", "output", "Destination"),
    ("simulateOverprint", "output", "Simulate Overprint"),
    ("profiles", "output", "Profile Inclusion Policy"),
    ("flatten", "advanced", "Transparency Flattener"),
    ("ignoreSpreadOverrides", "advanced", "Ignore Spread Overrides"),
    ("spotOverlapsToProcess", "advanced", "Convert spot color overlaps to process"),
];

/// The options of `file.exportPdf` with a row of this app's own that can be refused, and the field of the row. In the order
/// in which one is held responsible for a refusal that several share: the standard last, since the others follow it. The
/// resolutions have a check of their own ([`pdf_images_error`]).
pub(super) const OPTION_FIELDS: [(&str, &str); 19] = [
    ("pages", "pages"),
    ("fileSuffix", "fileSuffix"),
    ("compression.color.downsample", "colorDownsample"),
    ("compression.color.compression", "colorCompression"),
    ("compression.color.quality", "colorQuality"),
    ("compression.gray.downsample", "grayDownsample"),
    ("compression.gray.compression", "grayCompression"),
    ("compression.gray.quality", "grayQuality"),
    ("compression.mono.downsample", "monoDownsample"),
    ("compression.mono.compression", "monoCompression"),
    ("output.destination", "destination"),
    ("output.profiles", "profiles"),
    ("simulateOverprint", "simulateOverprint"),
    ("layers", "layers"),
    ("flatten", "flatten"),
    ("view", "view"),
    ("pageLayout", "pageLayout"),
    ("compatibility", "compatibility"),
    ("standard", "standard"),
];

/// The section with the row of `field`; `None` for the two above the sections, which show in each.
pub(super) fn section_of_field(field: &str) -> Option<&'static str> {
    if matches!(field, "standard" | "compatibility") {
        return None;
    }
    // The rows of one export, which no preset sets, are in General.
    Some(HOST_KEYS.iter().find(|(key, ..)| *key == field).map_or("general", |(_, section, _)| *section))
}

/// What belongs to one export: no preset sets it.
const JOB_KEYS: [&str; 6] = ["preset", "separateFiles", "fileSuffix", "viewAfter", "askStandard", "useDocName"];

/// The options a preset can have and the dialog has no row for.
const NO_ROW: [&str; 3] = ["bookmarksPanel", "compressImages", "media"];

/// The field that carries the [`NO_ROW`] options of the preset the dialog was filled from.
pub(super) const EXTRAS: &str = "presetExtras";

/// The options a merge of several documents doesn't take beside tagging and passwords; the shared dialog's paths and the
/// fields have one name.
pub(super) const MERGE_OFF: [&str; 5] = ["standard", "compatibility", "createLayers", "thumbnails", "fastWebView"];

/// The fields a new Export PDF dialog starts with: the Desktop Printing preset, and each option the preset doesn't name
/// at the command's default.
pub(in crate::dialogs) fn defaults() -> Value {
    let fields = [
        ("preset", json!("Desktop Printing")),
        ("standard", json!("none")),
        ("compatibility", json!("")),
        ("colorDownsample", json!("bicubic")),
        ("colorPpi", json!("300")),
        ("colorAbove", json!("450")),
        ("colorCompression", json!("auto")),
        ("colorQuality", json!("maximum")),
        ("grayDownsample", json!("bicubic")),
        ("grayPpi", json!("300")),
        ("grayAbove", json!("450")),
        ("grayCompression", json!("auto")),
        ("grayQuality", json!("maximum")),
        ("monoDownsample", json!("bicubic")),
        ("monoPpi", json!("1200")),
        ("monoAbove", json!("1800")),
        ("monoCompression", json!("zip")),
        ("compressText", json!(true)),
        ("cropToFrames", json!(false)),
        ("colorConversion", json!("none")),
        ("destination", json!("")),
        ("simulateOverprint", json!(false)),
        ("profiles", json!("")),
        ("outputIntent", json!("")),
        ("outputCondition", json!("")),
        ("outputConditionId", json!("")),
        ("registry", json!("")),
        ("fontSubsetPercent", json!("100")),
        ("flatten", json!("")),
        ("ignoreSpreadOverrides", json!(false)),
        ("spotOverlapsToProcess", json!(false)),
        ("spreads", json!(false)),
        ("separateFiles", json!(false)),
        ("fileSuffix", json!("pageNumber")),
        ("view", json!("")),
        ("pageLayout", json!("")),
        ("fullScreen", json!(false)),
        ("viewAfter", json!(false)),
        ("thumbnails", json!(false)),
        ("fastWebView", json!(false)),
        ("createLayers", json!(false)),
        ("layers", json!("visibleAndPrintable")),
        ("bookmarks", json!(true)),
        ("hyperlinks", json!(true)),
        ("guides", json!(false)),
        ("includeNonPrinting", json!(false)),
        ("includeHiddenSpreads", json!(false)),
        ("bleed", json!(true)),
        ("slug", json!(false)),
        ("marksCrop", json!(false)),
        ("marksBleed", json!(false)),
        ("marksRegistration", json!(false)),
        ("marksColorBars", json!(false)),
        ("marksPageInfo", json!(false)),
        ("marksType", json!("default")),
        ("marksWeight", json!("0.25 pt")),
        ("marksOffset", json!("6 pt")),
        ("tagged", json!(true)),
        ("askStandard", json!(true)),
        ("useDocName", json!(true)),
        ("printing", json!("high")),
        ("changes", json!("any")),
        ("copy", json!(true)),
        ("screenReader", json!(true)),
        ("plaintextMetadata", json!(true)),
    ];
    fields.into_iter().collect()
}

/// The shared dialog's standard for the id `id` of `file.exportPdf`.
fn shared_standard(id: &str) -> Standard {
    Standard::ALL.iter().copied().find(|standard| standard_id(*standard) == id).unwrap_or_default()
}

/// The id `file.exportPdf` takes for `standard`: the shared one without its `pdf` (`x1a` for `pdfX1a`).
fn standard_id(standard: Standard) -> String {
    let id = standard.id();
    id.strip_prefix("pdf").unwrap_or(id).to_ascii_lowercase()
}

/// The version a file of the standard `id` has when none is chosen.
fn default_version(id: &str) -> Compatibility {
    EngineStandard::parse(id).map_or_else(|| shared_standard(id).version(), EngineStandard::default_version)
}

/// The version the dialog's file has.
fn version(d: &Dialog) -> Compatibility {
    Compatibility::from_id(&d.s("compatibility")).unwrap_or_else(|| default_version(&d.s("standard")))
}

/// What the engine's rules depend on.
fn state(d: &Dialog) -> PdfState {
    let conversion = ColorConversion::from_id(&d.s("colorConversion")).unwrap_or_default();
    PdfState {
        standard: EngineStandard::parse(&d.s("standard")).unwrap_or_default(),
        version: version(d),
        conversion,
        tagged: d.b("tagged"),
        srgb: srgb_output(conversion, &d.s("destination")),
    }
}

/// Why no password is taken, from the engine's rules.
fn passwords_ruled_out(rules: &[Unavailable]) -> Option<&str> {
    rules.iter().find(|rule| rule.key == "security" && rule.value.is_none()).map(|rule| rule.reason.as_str())
}

/// Whether a password is typed or asked for.
pub(super) fn protected(d: &Dialog) -> bool {
    PASSWORDS.iter().any(|key| !d.s(key).is_empty()) || PASSWORD_SWITCHES.iter().any(|key| d.b(key))
}

/// A standard, version or conversion was just chosen, in its row or by automation: the version is left to the standard
/// where the chosen one doesn't fit it or is its default, and what can't go with the choice is turned off, as the command would
/// refuse it, the passwords too.
pub(super) fn settle(d: &mut Dialog) {
    let standard = EngineStandard::parse(&d.s("standard")).unwrap_or_default();
    let fits = |version| standard.versions().contains(&version) && version != standard.default_version();
    if Compatibility::from_id(&d.s("compatibility")).is_some_and(|version| !fits(version)) {
        d.fields.insert("compatibility".into(), json!(""));
    }
    let rules = pdf_unavailable(&state(d));
    if standard != EngineStandard::None && rules.iter().any(|rule| rule.key == "createLayers") {
        d.fields.insert("createLayers".into(), json!(false));
    }
    if rules.iter().any(|rule| rule.key == "tagged" && rule.value.is_none()) {
        d.fields.insert("tagged".into(), json!(false));
    }
    let profiles = d.s("profiles");
    if rules.iter().any(|rule| rule.key == "output.profiles" && rule.value == Some(profiles.as_str())) {
        d.fields.insert("profiles".into(), json!(""));
    }
    if let Some(reason) = passwords_ruled_out(&rules) {
        remove_passwords(d, reason);
    }
}

/// Automation set `key`: what the shared dialog's rows do beside setting a value. A preset fills every setting, and a
/// standard, version or conversion drops what it rules out.
pub(in crate::dialogs) fn field_set(d: &mut Dialog, key: &str) {
    match key {
        "preset" => {
            let name = d.s(key);
            apply_pdf_preset(d, &name);
        }
        "standard" | "compatibility" | "colorConversion" => settle(d),
        _ => {}
    }
}

/// Removes the passwords and unticks their check boxes. Where one was typed or asked for, the dialog has to say so, with
/// the reason `why`: until it has, it exports nothing ([`unprotected`]).
fn remove_passwords(d: &mut Dialog, why: &str) {
    if protected(d) {
        d.fields.insert(UNPROTECTED.into(), json!(why));
    }
    for key in PASSWORDS.iter().chain(&PASSWORD_SWITCHES).chain([&CONFIRMED]) {
        d.fields.remove(*key);
    }
}

/// `d` takes the place of a dialog that had passwords.
pub(super) fn in_place_of_protected(d: &mut Dialog) {
    d.fields.insert(UNPROTECTED.into(), json!(PRESETS_HAVE_NONE));
}

/// What to say of the passwords `d` has just lost, once; `None` when it lost none.
pub(super) fn unprotected(d: &mut Dialog, lang: &str) -> Option<String> {
    let reason = d.fields.remove(UNPROTECTED)?;
    let reason = tr(lang, reason.as_str().unwrap_or_default());
    Some(tr(lang, "Passwords were removed: {reason}").replace("{reason}", reason))
}

/// The fields that protect the file, as `d` holds them, with what it still has to say of them.
pub(super) fn protection(d: &Dialog) -> Map<String, Value> {
    let keys = PASSWORDS.into_iter().chain(PASSWORD_SWITCHES).chain([CONFIRMED, UNPROTECTED]).chain(LIMITS);
    keys.filter_map(|key| Some((key.to_owned(), d.fields.get(key)?.clone()))).collect()
}

/// Puts `kept`, the [`protection`] `d` had, back: nothing was lost.
pub(super) fn protect(d: &mut Dialog, kept: Map<String, Value>) {
    d.fields.remove(UNPROTECTED);
    d.fields.extend(kept);
}

/// `d` without the passwords. Their check boxes stay on, so the export isn't made without them unnoticed.
pub(super) fn without_passwords(mut d: Dialog) -> Dialog {
    for (key, switch) in PASSWORDS.iter().zip(PASSWORD_SWITCHES) {
        if d.fields.remove(*key).and_then(|v| v.as_str().map(|s| !s.is_empty())).unwrap_or(false) {
            d.fields.insert(switch.into(), json!(true));
        }
    }
    d.fields.remove(CONFIRMED);
    d
}

/// Whether a password was asked for and not typed.
pub(super) fn password_missing(d: &Dialog) -> bool {
    PASSWORDS.iter().zip(PASSWORD_SWITCHES).any(|(key, switch)| d.b(switch) && d.s(key).is_empty())
}

/// The passwords typed, as [`CONFIRMED`] keeps them; `None` without one. One text, not a list: only text under a key
/// named for a password is left out of what automation reads of an open dialog.
pub(super) fn typed_passwords(d: &Dialog) -> Option<Value> {
    let typed = PASSWORDS.map(|key| d.s(key));
    typed.iter().any(|password| !password.is_empty()).then(|| json!(json!(typed).to_string()))
}

/// The number typed in `key`, or `default` where it doesn't read.
fn number(d: &Dialog, key: &str, default: f64) -> f64 {
    d.n(key).filter(|v| v.is_finite()).unwrap_or(default)
}

/// Image compression as the fields of `class` have it. An empty threshold is 1.5 times the resolution, as the command
/// has it.
fn image_settings(d: &Dialog, class: &str) -> ImageCompression {
    let ppi = number(d, &format!("{class}Ppi"), 300.0);
    ImageCompression {
        downsample: Downsample::from_id(&d.s(&format!("{class}Downsample"))).unwrap_or_default(),
        ppi,
        above_ppi: number(d, &format!("{class}Above"), ppi * 1.5),
        compression: ImageCodec::from_id(&d.s(&format!("{class}Compression"))).unwrap_or_default(),
        quality: JpegQuality::from_id(&d.s(&format!("{class}Quality"))).unwrap_or_default(),
    }
}

/// The settings of the shared dialog the fields stand for. A field that doesn't read shows its default and keeps what
/// it holds until its row is edited, so the command, not this, decides what it means.
pub(super) fn settings(d: &Dialog) -> PdfSettings {
    let rules = pdf_unavailable(&state(d));
    let mut s = PdfSettings {
        standard: shared_standard(&d.s("standard")),
        compatibility: version(d),
        thumbnails: d.b("thumbnails"),
        fast_web_view: d.b("fastWebView"),
        view_after_saving: d.b("viewAfter"),
        create_layers: d.b("createLayers") && !rules.iter().any(|rule| rule.key == "createLayers"),
        include_non_printing: d.b("includeNonPrinting"),
        ..Default::default()
    };
    s.compression.color = image_settings(d, "color");
    s.compression.gray = image_settings(d, "gray");
    let ppi = number(d, "monoPpi", 1200.0);
    s.compression.mono = MonoCompression {
        downsample: Downsample::from_id(&d.s("monoDownsample")).unwrap_or_default(),
        ppi,
        above_ppi: number(d, "monoAbove", ppi * 1.5),
        ..Default::default()
    };
    s.compression.compress_text = d.b("compressText");
    s.output.conversion = ColorConversion::from_id(&d.s("colorConversion")).unwrap_or_default();
    // Without a conversion there is no destination to check; the field keeps it for when there is one again.
    if s.output.conversion != ColorConversion::None {
        s.output.destination = d.s("destination");
    }
    s.output.output_intent = d.s("outputIntent");
    s.output.output_condition = d.s("outputCondition");
    s.output.output_condition_id = d.s("outputConditionId");
    s.output.registry = d.s("registry");
    s.advanced.font_subset_percent = number(d, "fontSubsetPercent", 100.0);
    if passwords_ruled_out(&rules).is_none() {
        s.security.open_password = d.s("openPassword");
        s.security.permissions_password = d.s("permissionsPassword");
    }
    s.security.printing = Printing::from_id(&d.s("printing")).unwrap_or_default();
    s.security.changes = Changes::from_id(&d.s("changes")).unwrap_or_default();
    s.security.copy = d.b("copy");
    // A tagged file can always be read out.
    s.security.screen_reader = d.b("screenReader") || d.b("tagged");
    s.security.plaintext_metadata = d.b("plaintextMetadata");
    s
}

/// The fields the shared dialog's own rows edit, as `s` has them.
fn fields(s: &PdfSettings) -> Vec<(String, Value)> {
    let (output, security) = (&s.output, &s.security);
    let all = [
        ("thumbnails", json!(s.thumbnails)),
        ("fastWebView", json!(s.fast_web_view)),
        ("viewAfter", json!(s.view_after_saving)),
        ("createLayers", json!(s.create_layers)),
        ("includeNonPrinting", json!(s.include_non_printing)),
        ("compressText", json!(s.compression.compress_text)),
        ("colorConversion", json!(output.conversion.id())),
        ("outputIntent", json!(output.output_intent)),
        ("outputCondition", json!(output.output_condition)),
        ("outputConditionId", json!(output.output_condition_id)),
        ("registry", json!(output.registry)),
        ("fontSubsetPercent", json!(s.advanced.font_subset_percent.to_string())),
        ("openPassword", json!(security.open_password)),
        ("permissionsPassword", json!(security.permissions_password)),
        ("printing", json!(security.printing.id())),
        ("changes", json!(security.changes.id())),
        ("copy", json!(security.copy)),
        ("screenReader", json!(security.screen_reader)),
        ("plaintextMetadata", json!(security.plaintext_metadata)),
    ];
    all.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// Puts what the shared dialog's rows changed from `before` to `after` in the fields.
pub(super) fn write(d: &mut Dialog, before: &PdfSettings, after: &PdfSettings) {
    for ((key, was), (_, now)) in fields(before).into_iter().zip(fields(after)) {
        if was != now {
            d.fields.insert(key, now);
        }
    }
}

/// The `compression` option. Downsampling `none` sends no resolutions; any other sends `ppi` and, when given, `abovePpi`
/// (an empty threshold is left to the command's 1.5 × the resolution). Colour and grey send their quality unless they
/// are ZIP. A value the command can't read goes as it is, so the command refuses it instead of exporting something else.
pub(in crate::dialogs) fn pdf_images_param(d: &Dialog) -> Value {
    let mut compression = Map::new();
    for (class, _) in PDF_IMAGE_CLASSES {
        let mut c = Map::new();
        let downsample = d.s(&format!("{class}Downsample"));
        if downsample != "none" {
            c.insert("ppi".into(), number_param(d, &format!("{class}Ppi")));
            let above = format!("{class}Above");
            if !d.s(&above).trim().is_empty() {
                c.insert("abovePpi".into(), number_param(d, &above));
            }
        }
        c.insert("downsample".into(), json!(downsample));
        let codec = d.s(&format!("{class}Compression"));
        if class != "mono" && codec != "zip" {
            c.insert("quality".into(), json!(d.s(&format!("{class}Quality"))));
        }
        c.insert("compression".into(), json!(codec));
        compression.insert(class.into(), Value::Object(c));
    }
    if !d.b("compressText") {
        compression.insert("compressText".into(), json!(false));
    }
    if d.b("cropToFrames") {
        compression.insert("cropToFrames".into(), json!(true));
    }
    Value::Object(compression)
}

/// The number typed in `key`, or the text as it is when it isn't one.
fn number_param(d: &Dialog, key: &str) -> Value {
    d.n(key).filter(|v| v.is_finite()).map_or_else(|| json!(d.s(key)), |v| json!(v))
}

/// Why the Compression fields can't be exported as they are: a class downsampling with a
/// resolution or threshold that isn't a number in the PDF writer's range (an empty threshold is
/// 1.5 × the resolution). Classes that don't downsample aren't checked. The field to correct, and the reason.
pub(in crate::dialogs) fn pdf_images_error(d: &Dialog, lang: &str) -> Option<(&'static str, String)> {
    // Unreadable is NaN, which no range takes.
    let value = |k: &str| d.n(k).filter(|v| v.is_finite()).unwrap_or(f64::NAN);
    PDF_IMAGE_CLASSES.iter().find_map(|(class, caption)| {
        if d.s(&format!("{class}Downsample")) == "none" {
            return None;
        }
        let refused = |ppi: f64, above: f64| {
            let mut compression = craft_pdf::settings::CompressionSettings::default();
            match *class {
                "color" => (compression.color.ppi, compression.color.above_ppi) = (ppi, above),
                "gray" => (compression.gray.ppi, compression.gray.above_ppi) = (ppi, above),
                _ => (compression.mono.ppi, compression.mono.above_ppi) = (ppi, above),
            }
            craft_pdf::settings::PdfSettings { compression, ..Default::default() }.check_values().err()
        };
        let (resolution, threshold) = match *class {
            "color" => ("colorPpi", "colorAbove"),
            "gray" => ("grayPpi", "grayAbove"),
            _ => ("monoPpi", "monoAbove"),
        };
        let ppi = value(resolution);
        // The command doesn't check the threshold it derives, so a blank one isn't either.
        let typed = || (!d.s(threshold).trim().is_empty()).then(|| refused(ppi, value(threshold))).flatten();
        let (field, e) = match refused(ppi, ppi) {
            Some(e) => (resolution, e),
            None => (threshold, typed()?),
        };
        let range = e.value("range").unwrap_or_default();
        let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
        Some((field, format!("{}: {}", tr(caption), tr("Downsampling needs resolutions of {range}").replace("{range}", range))))
    })
}

/// The `output` option, `None` when every setting in it is at its default. The destination belongs to a conversion and is
/// left out for the working CMYK.
fn pdf_output_param(d: &Dialog) -> Option<Value> {
    let mut output = Map::new();
    let conversion = d.s("colorConversion");
    if ColorConversion::from_id(&conversion).is_some_and(|c| c != ColorConversion::None) {
        output.insert("conversion".into(), json!(conversion));
        let destination = d.s("destination");
        if !destination.trim().is_empty() {
            output.insert("destination".into(), json!(destination));
        }
    }
    for key in ["profiles", "outputIntent", "outputCondition", "outputConditionId", "registry"] {
        let value = d.s(key);
        if !value.trim().is_empty() {
            output.insert(key.into(), json!(value));
        }
    }
    (!output.is_empty()).then_some(Value::Object(output))
}

/// The `security` option, `None` without a password. The limits need the permissions password, and one at its default
/// isn't sent.
fn security_param(d: &Dialog) -> Option<Value> {
    let mut security = Map::new();
    for key in PASSWORDS {
        let password = d.s(key);
        if !password.is_empty() {
            security.insert(key.into(), json!(password));
        }
    }
    if security.is_empty() {
        return None;
    }
    if security.contains_key("permissionsPassword") {
        for (key, default) in [("printing", "high"), ("changes", "any")] {
            if d.s(key) != default {
                security.insert(key.into(), json!(d.s(key)));
            }
        }
        if !d.b("copy") {
            security.insert("copy".into(), json!(false));
        }
        if !d.b("screenReader") && !d.b("tagged") {
            security.insert("screenReader".into(), json!(false));
        }
    }
    if !d.b("plaintextMetadata") {
        security.insert("plaintextMetadata".into(), json!(false));
    }
    Some(Value::Object(security))
}

/// The `file.exportPdf` options the Export PDF dialog's fields stand for, without what only a job has (pages, title, the
/// answer to a missed standard). Options that the presets name are always sent; any other at its default isn't, so a
/// script and the dialog ask for the same file. An option whose row is greyed because of the standard or version isn't
/// sent either. A password always is, so that it is refused rather than left out.
pub(in crate::dialogs) fn pdf_export_params(d: &Dialog) -> Value {
    let mut params = asked_params(d);
    for rule in pdf_unavailable(&state(d)).iter().filter(|rule| rule.value.is_none() && !matches!(rule.key, "security" | "tagged")) {
        remove(&mut params, rule.key);
    }
    params
}

/// [`pdf_export_params`] with the options whose rows are greyed too: the Summary warns of those.
pub(super) fn asked_params(d: &Dialog) -> Value {
    let mut params = json!({
        "standard": d.s("standard"),
        "compression": pdf_images_param(d),
        "spreads": d.b("spreads"),
        "tagged": d.b("tagged"),
    });
    marks_bleed::params(d, &mut params);
    params["flatten"] = match d.fields.get("flatten") {
        Some(settings @ Value::Object(_)) => settings.clone(),
        _ if d.s("flatten").is_empty() => json!(false),
        _ => json!(d.s("flatten")),
    };
    let chosen = d.s("compatibility");
    if !chosen.is_empty() && chosen != default_version(&d.s("standard")).id() {
        params["compatibility"] = json!(chosen);
    }
    for (key, default) in FLAGS {
        if d.b(key) != default {
            params[key] = json!(!default);
        }
    }
    for (key, default) in [("view", ""), ("pageLayout", ""), ("layers", "visibleAndPrintable")] {
        let value = d.s(key);
        if !value.is_empty() && value != default {
            params[key] = json!(value);
        }
    }
    if d.n("fontSubsetPercent") != Some(100.0) {
        params["fontSubsetPercent"] = number_param(d, "fontSubsetPercent");
    }
    if let Some(output) = pdf_output_param(d) {
        params["output"] = output;
    }
    if let Some(security) = security_param(d) {
        params["security"] = security;
    }
    for (key, value) in d.fields.get(EXTRAS).and_then(Value::as_object).into_iter().flatten() {
        params[key] = value.clone();
    }
    if d.b("cropOversized") {
        params["oversized"] = json!("crop");
    }
    if d.b("separateFiles") {
        params["separateFiles"] = json!(true);
        // The dialog asks before it replaces a file.
        params["overwrite"] = json!(true);
        let suffix = d.s("fileSuffix");
        if !matches!(suffix.as_str(), "" | "pageNumber") {
            params["fileSuffix"] = json!(suffix);
        }
    }
    params
}

/// The on/off options of `file.exportPdf` whose key and field have one name, each with its default.
const FLAGS: [(&str, bool); 12] = [
    ("fullScreen", false),
    ("thumbnails", false),
    ("fastWebView", false),
    ("createLayers", false),
    ("bookmarks", true),
    ("hyperlinks", true),
    ("guides", false),
    ("includeNonPrinting", false),
    ("includeHiddenSpreads", false),
    ("ignoreSpreadOverrides", false),
    ("simulateOverprint", false),
    ("spotOverlapsToProcess", false),
];

/// Takes the option at the dotted `key` out of `params`, and each object it was in that it leaves empty.
pub(super) fn remove(params: &mut Value, key: &str) {
    let Some(params) = params.as_object_mut() else { return };
    let Some((object, inner)) = key.split_once('.') else {
        params.remove(key);
        return;
    };
    let Some(held) = params.get_mut(object) else { return };
    remove(held, inner);
    if held.as_object().is_some_and(Map::is_empty) {
        params.remove(object);
    }
}

/// The pages the Export PDF dialog asks for, as `file.exportPdf` and `book.exportPdf` take them (none: all).
pub(in crate::dialogs) fn pdf_export_pages(d: &Dialog) -> Option<String> {
    let pages = d.s("pages");
    (!pages.trim().is_empty() && pages != "all").then_some(pages)
}

/// The names of the main built-in presets.
pub(crate) fn pdf_presets() -> impl Iterator<Item = &'static str> {
    designcraft_engine::cmd::pdf_presets().into_iter().map(|(name, _)| name)
}

/// The `file.exportPdf` options of PDF preset `preset`: the engine's, which the Export PDF dialog sets too.
#[cfg(test)]
pub(crate) fn pdf_preset_params(preset: &str) -> Value {
    match designcraft_engine::cmd::pdf_preset(preset) {
        Some(params) => Value::Object(params.0),
        None => pdf_export_params(&Dialog::new(ID, json!({}))),
    }
}

/// The Compression fields of a preset, from the engine's preset table. Custom, which has no values of its own, and an
/// unknown name take the print presets' values (Desktop Printing's).
pub(crate) fn pdf_preset_compression(preset: &str) -> Map<String, Value> {
    let params = designcraft_engine::cmd::pdf_preset(preset).or_else(|| designcraft_engine::cmd::pdf_preset("Desktop Printing")).unwrap_or_default();
    pdf_compression_fields(params.0.get("compression"))
}

/// The Compression fields standing for a `compression` option, those it names: each class's downsampling, resolution,
/// threshold and compression, and colour and grey's quality. A value the command can't read goes as it is.
fn pdf_compression_fields(compression: Option<&Value>) -> Map<String, Value> {
    let mut fields = Map::new();
    for (class, _) in PDF_IMAGE_CLASSES {
        let Some(c) = compression.and_then(|c| c.get(class)) else { continue };
        let leaves = [("downsample", "Downsample"), ("ppi", "Ppi"), ("abovePpi", "Above"), ("compression", "Compression"), ("quality", "Quality")];
        for (leaf, key) in leaves.into_iter().filter(|(leaf, _)| class != "mono" || *leaf != "quality") {
            if let Some(value) = c.get(leaf).filter(|v| !v.is_null()) {
                fields.insert(format!("{class}{key}"), number_as_text(value));
            }
        }
    }
    for key in ["compressText", "cropToFrames"] {
        if let Some(on) = compression.and_then(|c| c.get(key)).filter(|v| !v.is_null()) {
            fields.insert(key.into(), on.clone());
        }
    }
    fields
}

/// A number as the fields show it (300, not 300.0); any other value as it is.
fn number_as_text(v: &Value) -> Value {
    v.as_f64().map_or_else(|| v.clone(), |n| json!(n.to_string()))
}

/// The fields for the `file.exportPdf` options `p`, those they name.
fn fields_of(p: &Map<String, Value>) -> Map<String, Value> {
    let mut fields = pdf_compression_fields(p.get("compression"));
    let same = ["standard", "compatibility", "spreads", "tagged", "view", "pageLayout", "layers", "separateFiles", "fileSuffix"];
    for key in same.into_iter().chain(FLAGS.map(|f| f.0)) {
        if let Some(value) = p.get(key).filter(|v| !v.is_null()) {
            fields.insert(key.into(), value.clone());
        }
    }
    if let Some(flatten) = p.get("flatten") {
        fields.insert("flatten".into(), if flatten.is_boolean() || flatten.is_null() { json!("") } else { flatten.clone() });
    }
    if let Some(percent) = p.get("fontSubsetPercent").filter(|v| !v.is_null()) {
        fields.insert("fontSubsetPercent".into(), number_as_text(percent));
    }
    let inner = |object: &str, key: &str| p.get(object).and_then(|o| o.get(key)).filter(|v| !v.is_null());
    let output = ["profiles", "outputIntent", "outputCondition", "outputConditionId", "registry", "destination"].map(|key| (key, key));
    for (key, field) in output.into_iter().chain([("conversion", "colorConversion")]) {
        if let Some(value) = inner("output", key) {
            fields.insert(field.into(), value.clone());
        }
    }
    for key in PASSWORDS.into_iter().chain(LIMITS) {
        if let Some(value) = inner("security", key) {
            fields.insert(key.into(), value.clone());
        }
    }
    if p.get("oversized").is_some_and(|v| v == "crop") {
        fields.insert("cropOversized".into(), json!(true));
    }
    fields
}

/// Sets the fields of `d` that stand for the options `p`; the others keep their values.
pub(super) fn fill(d: &mut Dialog, p: &Map<String, Value>) {
    d.fields.extend(fields_of(p));
    marks_bleed::seed(d, &Value::Object(p.clone()));
}

/// Compression fields for Export PDF settings or a draft without any, from before the section existed: the named
/// preset's values (the print values for Custom or none), and with the legacy `compressImages` on, colour and grey as
/// JPEG at quality `high`, as that flag exported them; that differs from every preset's values, so the settings become
/// Custom and picking the preset again visibly changes them. False, changing nothing, when there are Compression
/// fields: those stay authoritative.
pub(crate) fn fill_legacy_pdf_compression(pdf: &mut Map<String, Value>) -> bool {
    let has_any = PDF_IMAGE_CLASSES
        .iter()
        .any(|(class, _)| ["Downsample", "Ppi", "Above", "Compression", "Quality"].iter().any(|k| pdf.contains_key(&format!("{class}{k}"))));
    if has_any {
        return false;
    }
    let preset = pdf.get("preset").and_then(Value::as_str).unwrap_or("Custom").to_owned();
    let values = pdf_preset_compression(&preset);
    pdf.extend(values.clone());
    if pdf.get("compressImages").and_then(Value::as_bool) == Some(true) {
        for class in ["color", "gray"] {
            pdf.insert(format!("{class}Compression"), json!("jpeg"));
            pdf.insert(format!("{class}Quality"), json!("high"));
        }
        // Without a preset the settings name the default one, whose values these aren't either.
        if (preset != "Custom" || !pdf.contains_key("preset")) && values.iter().any(|(k, v)| pdf.get(k) != Some(v)) {
            pdf.insert("preset".into(), json!("Custom"));
        }
    }
    true
}

/// The fields that stand for the options `file.exportPdf` takes when none is given.
fn command_defaults() -> Map<String, Value> {
    let mut fields = defaults().as_object().cloned().unwrap_or_default();
    for key in ["colorDownsample", "grayDownsample", "monoDownsample"] {
        fields.insert(key.into(), json!("none"));
    }
    for key in ["bleed", "tagged"] {
        fields.insert(key.into(), json!(false));
    }
    fields
}

/// The options `p` of a preset in the forms the fields take: the command reads several alike.
fn in_field_forms(p: &Map<String, Value>) -> Map<String, Value> {
    let mut p = p.clone();
    // A resolution without a threshold downsamples above one and a half times itself. Past the range a threshold can be
    // typed in, the field stays empty, which stands for the same.
    for class in p.get_mut("compression").and_then(Value::as_object_mut).into_iter().flat_map(|c| c.values_mut()).filter_map(Value::as_object_mut) {
        if let Some(ppi) = class.get("ppi").and_then(Value::as_f64).filter(|_| class.get("abovePpi").is_none_or(Value::is_null)) {
            let above = ppi * 1.5;
            class.insert("abovePpi".into(), if above <= 2400.0 { json!(above) } else { json!("") });
        }
    }
    // A resolution is flattener settings of its own.
    let ppi = p.get("flatten").and_then(|f| if f == &json!(true) { Some(300.0) } else { f.as_f64() });
    if let Some(ppi) = ppi {
        p.insert("flatten".into(), json!(FlattenerSettings::from_ppi(ppi)));
    }
    if let Some(shown) = p.get("guides").and_then(Value::as_object) {
        let any = shown.values().any(|on| *on == Value::Bool(true));
        p.insert("guides".into(), json!(any));
    }
    p
}

/// The dialog as the options `p` of a preset fill it, over the command's defaults, with the unit and the document of `like`.
pub(super) fn filled_with(p: &OutputParams, like: &Dialog) -> Dialog {
    let mut d = Dialog::new(ID, Value::Object(command_defaults()));
    marks_bleed::share_document(&mut d, like);
    fill(&mut d, &in_field_forms(&p.0));
    let extras: Map<String, Value> = p.0.iter().filter(|(key, _)| NO_ROW.contains(&key.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    if !extras.is_empty() {
        d.fields.insert(EXTRAS.into(), Value::Object(extras));
    }
    d
}

/// The dialog as preset `name` of `d`'s presets fills it; `None` for a name none has.
pub(super) fn preset_draft(d: &Dialog, name: &str) -> Option<Dialog> {
    let row = d.pdf_presets.get(name)?;
    let mut filled = filled_with(&row.settings, d);
    filled.fields.insert("preset".into(), json!(row.name));
    Some(filled)
}

/// Fills every setting from preset `preset`: what it names, and any other option at its default. What belongs to the job
/// stays ([`JOB_KEYS`], pages, title). [`CUSTOM`] and any unknown name
/// change nothing.
pub(in crate::dialogs) fn apply_pdf_preset(d: &mut Dialog, preset: &str) {
    let Some(filled) = preset_draft(d, preset) else { return };
    let name = filled.fields.get("preset").cloned();
    d.fields.remove(EXTRAS);
    marks_bleed::forget_sides(d);
    d.fields.extend(filled.fields.into_iter().filter(|(key, _)| !JOB_KEYS.contains(&key.as_str())));
    remove_passwords(d, PRESETS_HAVE_NONE);
    d.fields.extend(name.map(|name| ("preset".to_owned(), name)));
}

/// The options of the dialog a preset or the document keeps: not what belongs to one job, and no password.
pub(super) fn kept_params(d: &Dialog) -> Value {
    let mut params = pdf_export_params(d);
    if let Some(params) = params.as_object_mut() {
        for key in ["security", "oversized", "separateFiles", "fileSuffix", "overwrite"] {
            params.remove(key);
        }
    }
    params
}

/// The settings a preset is compared by: without the passwords and without viewing the file, which no preset holds.
pub(super) fn settings_of_job(d: &Dialog) -> PdfSettings {
    let mut s = settings(d);
    s.clear_passwords();
    s.view_after_saving = false;
    s
}

/// The [`HOST_KEYS`] whose value isn't the one preset `name` gives; none for a name no preset has.
pub(super) fn host_differences(d: &Dialog, name: &str) -> Vec<(&'static str, &'static str, &'static str)> {
    let Some(filled) = preset_draft(d, name) else { return Vec::new() };
    HOST_KEYS.into_iter().filter(|(key, ..)| !same(d, &filled, key)).collect()
}

/// Whether both drafts hold the same value for `key`: numbers compare as numbers, so `6` typed as `6.0` is no change.
fn same(a: &Dialog, b: &Dialog, key: &str) -> bool {
    if matches!(key, "bleed" | "slug") {
        return marks_bleed::same_area(a, b, key);
    }
    let numbers = if key.starts_with("marks") {
        (a.pt(key), b.pt(key))
    } else if key.ends_with("Ppi") || key.ends_with("Above") {
        (a.n(key), b.n(key))
    } else {
        (None, None)
    };
    match numbers {
        (Some(x), Some(y)) => (x - y).abs() < 1e-9,
        _ => a.s(key) == b.s(key),
    }
}

/// Whether the values aren't those of the preset the dialog holds; false when it holds none.
pub(super) fn modified(d: &Dialog) -> bool {
    let name = d.s("preset");
    preset_draft(d, &name).is_some_and(|filled| settings_of_job(d) != settings_of_job(&filled) || !host_differences(d, &name).is_empty())
}

/// What the engine says of this book export's page range, for the documents' page counts the dialog was opened with:
/// `Ok(true)` when it merges pages of several documents, which `book.exportPdf` can't do with a preset's standard or with
/// tagging; `Ok(false)` when the pages are one document's own export; the engine's refusal when it rejects the range.
/// None for a dialog that is not a book export's.
pub(in crate::dialogs) fn book_export_range(d: &Dialog) -> Option<Result<bool, String>> {
    d.b("book").then(|| {
        designcraft_engine::cmd::book::export_merges(&book_chapter_counts(d), &json!({"pages": pdf_export_pages(d)})).map_err(|e| e.to_string())
    })
}

/// Whether this book export, with the page range typed so far, merges pages of several documents. A range the engine
/// rejects is not one document's pages and not a merge: see [`book_export_range`].
pub(in crate::dialogs) fn book_export_merges(d: &Dialog) -> bool {
    matches!(book_export_range(d), Some(Ok(true)))
}

/// The page counts of the documents the book export dialog was opened with.
pub(in crate::dialogs) fn book_chapter_counts(d: &Dialog) -> Vec<usize> {
    d.fields.get("chapterPages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(|n| n as usize).collect()
}

/// What a merge keeps off: the options of [`MERGE_OFF`], tagging, the passwords, and a preset that sets a standard (PDF/X-1a,
/// PDF/X-4, PDF/A-2b), which is then no longer held. The other presets set no standard, which a merge takes. Whether
/// anything changed.
pub(in crate::dialogs) fn keep_merge_options_off(d: &mut Dialog) -> bool {
    let before = d.fields.clone();
    if pdf_preset_sets_standard(d, &d.s("preset")) {
        d.fields.insert("preset".into(), json!(CUSTOM));
    }
    let off = defaults();
    // Without PDF layers to hide them in, hidden layers would show on the pages.
    if d.b("createLayers") && d.s("layers") == "all" {
        d.fields.insert("layers".into(), off["layers"].clone());
    }
    for key in MERGE_OFF {
        d.fields.insert(key.into(), off[key].clone());
    }
    d.fields.insert("tagged".into(), json!(false));
    d.fields.remove(EXTRAS);
    remove_passwords(d, MERGES_HAVE_NONE);
    d.fields != before
}

/// Whether picking `preset` sets a PDF standard.
pub(in crate::dialogs) fn pdf_preset_sets_standard(d: &Dialog, preset: &str) -> bool {
    preset_draft(d, preset).is_some_and(|d| d.s("standard") != "none")
}
