//! Print › Output › Image Quality: the job's `compression` as two menus for colour and grey images together.
//!
//! `compression` holds more than the rows show: each class of images on its own, and monochrome images. The draft keeps the
//! object as it was given and the rows' own fields beside it; the job gets the object with the changes made in the rows, so
//! what no row shows, or shows as Custom, stays as it was.

use craft_pdf::settings::{Choice, Downsample, ImageCodec, ImageCompression, JpegQuality};
use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use craft_ui::runtime::env::Label;
use designcraft_engine::cmd::check_print_compression;
use serde_json::{Map, Value, json};

use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The parameter, and the draft field that keeps the object given.
pub(super) const KEY: &str = "compression";
const QUALITY: &str = "imageQuality";
const METHOD: &str = "downsample";
const PPI: &str = "downsamplePpi";
const ABOVE: &str = "downsampleAbove";

/// A menu's value when colour and grey images differ, or are set in a way the menu doesn't offer.
const CUSTOM: &str = "custom";
/// The methods that take resolutions.
const METHODS: [&str; 3] = ["average", "subsample", "bicubic"];
/// The resolutions `compression` takes, in ppi.
const LEAST: f64 = 9.0;
const MOST: f64 = 2400.0;
/// How far above the resolution an image must be to be reduced, unless the threshold is changed.
const THRESHOLD: f64 = 1.5;

/// What the rows say.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    /// A quality's id, empty without one, or [`CUSTOM`].
    quality: String,
    /// A method's id or [`CUSTOM`].
    method: String,
    ppi: f64,
    above: f64,
}

impl Shown {
    /// What the rows say of the object `kept`.
    fn of(kept: &Value) -> Self {
        let (color, gray) = (class(kept, "color"), class(kept, "gray"));
        let quality = |class: &ImageCompression| match (class.compression, class.quality) {
            (ImageCodec::Jpeg, quality) => quality.id(),
            (ImageCodec::Auto, JpegQuality::Maximum) => "",
            _ => CUSTOM,
        };
        let resampling = |class: &ImageCompression| match class.downsample {
            Downsample::None => (Downsample::None, 0.0, 0.0),
            method => (method, class.ppi, class.above_ppi),
        };
        let same = resampling(&color) == resampling(&gray);
        Shown {
            quality: if quality(&color) == quality(&gray) { quality(&color) } else { CUSTOM }.to_owned(),
            method: if same { color.downsample.id() } else { CUSTOM }.to_owned(),
            ppi: color.ppi,
            above: color.above_ppi,
        }
    }

    /// What the draft's fields say; one that is missing is as the object given has it.
    fn in_draft(d: &Dialog, given: &Shown) -> Self {
        let text = |key: &str, given: &str| d.fields.get(key).and_then(Value::as_str).unwrap_or(given).to_owned();
        // Text that is no number is refused as a resolution.
        let number = |key: &str, given: f64| if d.fields.get(key).is_none_or(Value::is_null) { given } else { d.n(key).unwrap_or(0.0) };
        Shown {
            quality: text(QUALITY, &given.quality),
            method: text(METHOD, &given.method),
            ppi: number(PPI, given.ppi),
            above: number(ABOVE, given.above),
        }
    }
}

/// The settings of the class `name` of the object `kept`, as the command reads them.
fn class(kept: &Value, name: &str) -> ImageCompression {
    let Some(given) = kept.get(name) else { return ImageCompression::default() };
    let mut class: ImageCompression = serde_json::from_value(given.clone()).unwrap_or_default();
    if given.get("ppi").is_some() && given.get("abovePpi").is_none() {
        class.above_ppi = class.ppi * THRESHOLD;
    }
    class
}

/// The object the draft was given, empty without one.
fn kept(d: &Dialog) -> Value {
    d.fields.get(KEY).filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}))
}

fn takes_resolution(method: &str) -> bool {
    METHODS.contains(&method)
}

/// The fields, of the two resolutions, that hold one `compression` doesn't take. A method that takes none has no use for them.
fn out_of_range(d: &Dialog) -> Vec<&'static str> {
    let now = Shown::in_draft(d, &Shown::of(&kept(d)));
    let fields = [(PPI, now.ppi), (ABOVE, now.above)].into_iter().filter(|_| takes_resolution(&now.method));
    fields.filter(|(_, ppi)| !(LEAST..=MOST).contains(ppi)).map(|(field, _)| field).collect()
}

/// Whether the job can have the resolutions as they stand in the fields.
pub(super) fn resolutions_fit(d: &Dialog) -> bool {
    out_of_range(d).is_empty()
}

/// What a resolution out of range is told.
fn range_refusal(lang: &str) -> String {
    let said = tr(lang, "Enter a resolution from {least} to {most} ppi.").replace("{least}", &LEAST.to_string()).replace("{most}", &MOST.to_string());
    format!("{} {said}", tr(lang, "Error:"))
}

pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let text = |s: &str| tr(lang, s).to_owned();
    let given = Shown::of(&kept(d));
    let now = Shown::in_draft(d, &given);
    let mut qualities = vec![(String::new(), Label::from(text("Unset")))];
    // Best first.
    qualities.extend(JpegQuality::IDS.iter().zip(JpegQuality::LABELS).rev().map(|(id, label)| ((*id).to_owned(), text(label).into())));
    let mut methods = vec![("none".to_owned(), Label::from(text("Don't Downsample")))];
    for id in METHODS {
        let label = Downsample::IDS.iter().zip(Downsample::LABELS).find(|(known, _)| **known == id).map_or(id, |(_, label)| *label);
        methods.push((id.to_owned(), text(label).into()));
    }
    for (options, given) in [(&mut qualities, &given.quality), (&mut methods, &given.method)] {
        if given == CUSTOM {
            options.push((CUSTOM.to_owned(), text("Custom").into()));
        }
    }
    // Without a range the field keeps what is typed; with one it would put the nearest value in its place without a word.
    let resolution = |default: f64| ParamKind::number(None, None, default, 1.0, 0);
    let mut rows = vec![
        Param::section(text("Image Quality")),
        Param::new(QUALITY, text("Image Quality:"), ParamKind::choice(qualities, Some(String::new()))),
        Param::new(METHOD, text("Downsample Images:"), ParamKind::choice(methods, Some("none".to_owned()))),
        Param::new(PPI, text("to (ppi):"), resolution(300.0)).enabled_when_in(METHOD, METHODS).on_change(|fields| {
            if let Some(ppi) = fields.number(PPI) {
                fields.set(ABOVE, (ppi * THRESHOLD).round().clamp(LEAST, MOST));
            }
        }),
        Param::new(ABOVE, text("if above (ppi):"), resolution(450.0)).enabled_when_in(METHOD, METHODS),
    ];
    for field in out_of_range(d) {
        if let Some(at) = rows.iter().position(|row| row.key == field) {
            rows.insert(at + 1, Param::content_line(format!("{field}Error"), range_refusal(lang)));
        }
    }
    if now.quality == CUSTOM || now.method == CUSTOM {
        rows.push(Param::content_line("imageQualityNote", text("Custom: color and grayscale images keep the settings they were given.")));
    }
    rows.push(Param::section_end("imageQualityEnd"));
    rows
}

pub(super) fn seed(d: &mut Dialog, p: &Value) {
    let Some(given) = p.get(KEY).filter(|v| v.is_object()) else { return };
    let shown = Shown::of(given);
    d.fields.insert(KEY.into(), given.clone());
    d.fields.insert(QUALITY.into(), json!(shown.quality));
    d.fields.insert(METHOD.into(), json!(shown.method));
    d.fields.insert(PPI.into(), json!(shown.ppi));
    d.fields.insert(ABOVE.into(), json!(shown.above));
}

/// The object given, with what the rows changed.
pub(super) fn params(d: &Dialog, p: &mut Value) {
    let mut out = kept(d);
    let given = Shown::of(&out);
    let now = Shown::in_draft(d, &given);
    let mut changes = Map::new();
    if now.quality != given.quality && now.quality != CUSTOM {
        if now.quality.is_empty() {
            changes.insert("compression".into(), json!(ImageCodec::Auto.id()));
            changes.insert("quality".into(), json!(JpegQuality::Maximum.id()));
        } else {
            changes.insert("compression".into(), json!(ImageCodec::Jpeg.id()));
            changes.insert("quality".into(), json!(now.quality));
        }
    }
    if takes_resolution(&now.method) && (&now.method, now.ppi, now.above) != (&given.method, given.ppi, given.above) {
        changes.insert("downsample".into(), json!(now.method));
        changes.insert("ppi".into(), json!(now.ppi));
        changes.insert("abovePpi".into(), json!(now.above));
    } else if now.method != given.method && now.method != CUSTOM {
        changes.insert("downsample".into(), json!(now.method));
    }
    if !changes.is_empty() {
        for name in ["color", "gray"] {
            let mut class = out.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
            class.extend(changes.clone());
            out[name] = Value::Object(class);
        }
    }
    if out.as_object().is_some_and(|classes| !classes.is_empty()) {
        p[KEY] = out;
    }
}

/// The command's refusal of these settings.
pub(super) fn check(d: &Dialog) -> Option<String> {
    let mut job = json!({});
    params(d, &mut job);
    check_print_compression(&job).err().map(|e| e.to_string())
}

/// What to say through the polite live region when an edit turned `before` into `after`: that a resolution is out of range now, or
/// that the resolutions, away from the menu that changed, became available or stopped being so.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    if resolutions_fit(before) && !resolutions_fit(after) {
        return Some(range_refusal(lang));
    }
    let said = match (takes_resolution(&before.s(METHOD)), takes_resolution(&after.s(METHOD))) {
        (false, true) => "Downsampling resolutions available",
        (true, false) => "Downsampling resolutions unavailable: Downsample Images is off",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}
