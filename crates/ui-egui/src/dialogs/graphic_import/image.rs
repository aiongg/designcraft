//! The Image tab of a bitmap: what cuts it out, a clipping path saved in it or one of its alpha channels, and how the
//! transparency and gamma of a PNG are read.

use super::super::Dialog;
use super::super::frame_forms::{field, unless};
use super::preview::Clip;
use super::{Job, OPENED, Problem, line};
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_panels::sections::{HeaderStrength, Section};
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::text::NumberField;
use designcraft_doc::{ClippingKind, ClippingPath, ImportOptions, PngBackground};
use designcraft_engine::cmd::clip_source::ClipChoice;
use egui::Ui;
use serde_json::{Map, Value, json};

const NO_PATH: &str = "This file has no saved clipping path.";
const NO_CHANNELS: &str = "This file has no alpha channels.";
const NO_TRANSPARENCY: &str = "This file has no transparency.";
const TRANSPARENCY_OFF: &str = "Use Transparency Information is off.";
const NO_BACKGROUND: &str = "This file names no background color.";
const GAMMA_OFF: &str = "Apply Gamma Correction is off.";
const GAMMA_RANGE: &str = "Gamma must be from 0.01 to 3.0.";
const PATH_WINS: &str = "The clipping path is used; the channel applies to transparency only.";

fn is_bitmap(info: &Value) -> bool {
    matches!(info["format"].as_str(), Some("psd" | "tiff" | "jpeg" | "png"))
}

/// The facts of a bitmap ([`Dialog`]'s `info`); `None` for another file.
fn bitmap(d: &Dialog) -> Option<&Value> {
    d.fields.get("info").filter(|info| is_bitmap(info))
}

/// The PNG settings of the file, when it is a PNG.
fn png(d: &Dialog) -> Option<&Value> {
    bitmap(d)?.get("png").filter(|png| png.is_object())
}

/// The position of the path the file marks as its clipping path.
fn marked_path(info: &Value) -> Option<u64> {
    info["savedPaths"].as_array()?.iter().find(|path| path["clipping"] == true)?["index"].as_u64()
}

/// The gamma the file names, when a picture can be corrected by it.
fn file_gamma(png: &Value) -> Option<f64> {
    png["gamma"].as_f64().filter(|gamma| ImportOptions::GAMMA.contains(gamma))
}

/// The choices the tab opens with for the file `info` describes.
pub(super) fn add_defaults(info: &Value, fields: &mut Map<String, Value>) {
    if !is_bitmap(info) {
        return;
    }
    let png = &info["png"];
    let gamma = file_gamma(png);
    fields.insert("clip".into(), json!(marked_path(info).is_some()));
    fields.insert("alpha".into(), json!("none"));
    fields.insert("pngTransparency".into(), json!(true));
    fields.insert("pngBackground".into(), json!(PngBackground::None.name()));
    // A colour-managed file is drawn by its profile, whatever gamma it names.
    fields.insert("pngGammaOn".into(), json!(gamma.is_some() && png["colourManaged"] != true));
    fields.insert("pngGamma".into(), json!(gamma.unwrap_or(ImportOptions::NEUTRAL_GAMMA)));
}

/// The draft fields of a file that takes the place of one of its type, which was read with `options` and clipped to
/// `clip`. A clip made from the path or channel of the same name is made anew; the dialog can't show any other.
pub(super) fn add_choices(info: &Value, clip: Option<&ClippingPath>, options: &ImportOptions, fields: &mut Map<String, Value>) {
    let from = |kind: ClippingKind| clip.filter(|clip| clip.kind == kind);
    let path = marked_path(info).and_then(|marked| info["savedPaths"].as_array()?.iter().find(|path| path["index"] == marked)?["name"].as_str());
    fields.insert("clip".into(), json!(from(ClippingKind::PhotoshopPath).is_some_and(|clip| path == Some(clip.source_name.as_str()))));
    let channel = from(ClippingKind::AlphaChannel).and_then(|clip| {
        // The picture's own transparency has no index, and a name that a channel can have too.
        let own = clip.source_index < 0 && clip.source_name == "Transparency";
        let same = |name: Option<&str>| if own { name.is_none() } else { name == Some(clip.source_name.as_str()) };
        channels(info).into_iter().find(|(_, name)| same(*name)).map(|(channel, _)| channel)
    });
    fields.insert("alpha".into(), channel.unwrap_or_else(|| json!("none")));
    let png = &info["png"];
    if png.is_object() {
        fields.insert("pngTransparency".into(), json!(options.png_transparency));
        fields.insert("pngBackground".into(), json!(options.png_background.name()));
        fields.insert("pngGammaOn".into(), json!(options.png_gamma.is_some()));
        fields.insert("pngGamma".into(), json!(options.png_gamma.or_else(|| file_gamma(png)).unwrap_or(ImportOptions::NEUTRAL_GAMMA)));
    }
}

/// Whether the file has anything to choose here.
pub(super) fn shown(d: &Dialog) -> bool {
    bitmap(d).is_some()
}

// ---------------------------------------------------------------------------------------------------------------------
// The choices

/// The path OK clips to, by its position.
fn path(d: &Dialog) -> Option<u64> {
    marked_path(bitmap(d)?).filter(|_| d.b("clip"))
}

/// The channels to choose from: what stands for each in the draft, and its name when it has one.
fn channels(info: &Value) -> Vec<(Value, Option<&str>)> {
    // A JPEG has none.
    if info["format"] == "jpeg" {
        return Vec::new();
    }
    let own = (info["transparency"] == true).then(|| (json!("transparency"), None));
    let named = info["alphaChannels"].as_array().into_iter().flatten();
    own.into_iter().chain(named.map(|channel| (channel["index"].clone(), channel["name"].as_str()))).collect()
}

/// The channel chosen, as the `alphaChannel` of a `clip` parameter.
fn channel(d: &Dialog) -> Option<Value> {
    let chosen = d.s("alpha");
    channels(bitmap(d)?).into_iter().map(|(channel, _)| channel).find(|channel| key(channel) == chosen)
}

/// `channel` as the picker and [`Dialog::s`] write it.
fn key(channel: &Value) -> String {
    channel.as_str().map_or_else(|| channel.to_string(), str::to_string)
}

/// Whether the PNG's transparency is read; `false` too for one without any.
fn transparent(d: &Dialog, png: &Value) -> bool {
    png["transparency"] == true && d.b("pngTransparency")
}

/// What the transparent pixels are put on. A file that names no colour has none to put them on.
fn background(d: &Dialog, png: &Value) -> PngBackground {
    let chosen = PngBackground::from_name(&d.s("pngBackground")).unwrap_or_default();
    if !transparent(d, png) || (chosen == PngBackground::File && !png["background"].is_array()) { PngBackground::None } else { chosen }
}

/// The gamma to correct by, to two decimals; the error is why there is none to take.
fn gamma(d: &Dialog) -> Result<Option<f64>, Problem> {
    if !d.b("pngGammaOn") {
        return Ok(None);
    }
    let typed = d.n("pngGamma").map(|gamma| (gamma * 100.0).round() / 100.0);
    typed.filter(|gamma| ImportOptions::GAMMA.contains(gamma)).map(Some).ok_or(Problem::Field(GAMMA_RANGE))
}

/// Why OK can't take the tab as it stands.
pub(super) fn problem(d: &Dialog) -> Option<Problem> {
    png(d)?;
    gamma(d).err()
}

/// What the choices together mean, an i18n key; `None` when they speak for themselves.
pub(super) fn note(d: &Dialog) -> Option<&'static str> {
    path(d)?;
    channel(d).map(|_| PATH_WINS)
}

/// What the choices clip the picture to, a `clip` parameter; `None` for a PNG, which has no such choice.
fn clip_param(d: &Dialog) -> Option<Value> {
    if bitmap(d)?["format"] == "png" {
        return None;
    }
    Some(match (path(d), channel(d)) {
        (Some(index), _) => json!({"savedPath": index}),
        (None, Some(channel)) => json!({"alphaChannel": channel}),
        (None, None) => json!("none"),
    })
}

/// The clipping path that OK asks for; `None` when it asks for none.
pub(super) fn clip(d: &Dialog) -> Option<Clip> {
    let choice = ClipChoice::parse(&clip_param(d)?, "file.place").ok().filter(|choice| *choice != ClipChoice::None)?;
    let size = &bitmap(d)?["pageSizes"][0];
    Some(Clip { choice, size: (size[0].as_f64()?, size[1].as_f64()?) })
}

/// Adds the tab's keys to the `import` parameter.
pub(super) fn add_params(d: &Dialog, import: &mut Map<String, Value>) {
    if let Some(clip) = clip_param(d) {
        // A clip the graphic has and the dialog doesn't show stays, unless one is chosen or turned off.
        let opened = d.fields.get(OPENED);
        let had = opened.is_some_and(|opened| opened["clip"] == true || (!opened["alpha"].is_null() && opened["alpha"] != "none"));
        if Job::of(d) != Job::Relink || clip != "none" || had {
            import.insert("clip".into(), clip);
        }
    }
    let Some(png) = png(d) else { return };
    // Every setting: one left out would stay as the relinked graphic has it.
    let mut options = ImportOptions::STORED;
    read_png(d, png, &mut options);
    let settings = json!({"transparency": options.png_transparency, "background": options.png_background.name(), "gamma": options.png_gamma});
    import.insert("png".into(), settings);
}

/// Writes the choices the preview shows into `options`.
pub(super) fn read_into(d: &Dialog, options: &mut ImportOptions) {
    if let Some(png) = png(d) {
        read_png(d, png, options);
    }
}

fn read_png(d: &Dialog, png: &Value, options: &mut ImportOptions) {
    options.png_transparency = png["transparency"] != true || transparent(d, png);
    options.png_background = background(d, png);
    options.png_gamma = gamma(d).ok().flatten();
}

// ---------------------------------------------------------------------------------------------------------------------
// The form

/// A check box over the draft flag `key`, off with a `reason`.
fn check(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, reason: Option<&str>, lang: &str) {
    let check = Checkbox::new(Bind::given(d.b(key))).label(tr(lang, label).to_string()).id_salt(("graphic_import_check", key.to_owned()));
    if let Some(on) = unless(check, reason, lang).show(ui).events.committed().copied() {
        d.fields.insert(key.into(), json!(on));
    }
}

pub(super) fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let Some(info) = bitmap(d).cloned() else { return };
    let lang = app.ui.language.clone();
    Stack::new().id_salt("graphic_import_image").show(ui, |ui, _| {
        if info["format"] == "png" {
            line(ui, tr(&lang, "No saved paths in PNG files."));
        } else {
            check(ui, d, "clip", "Apply Saved Clipping Path", marked_path(&info).is_none().then_some(NO_PATH), &lang);
            if info["format"] != "jpeg" {
                alpha(ui, d, &info, &lang);
            }
        }
        if let Some(problem) = info["clipProblem"].as_str() {
            line(ui, tr(&lang, problem));
        }
        if info["png"].is_object() {
            png_settings(ui, d, &info["png"], &lang);
        }
    });
}

/// The channel to clip to.
fn alpha(ui: &mut Ui, d: &mut Dialog, info: &Value, lang: &str) {
    let channels = channels(info);
    let reason = channels.is_empty().then_some(NO_CHANNELS);
    let mut entries = vec![Entry::new("none".to_owned(), tr(lang, "None").to_string())];
    entries.extend(channels.iter().map(|(channel, name)| {
        let caption = name.map_or_else(|| tr(lang, "Transparency").to_string(), str::to_string);
        Entry::new(key(channel), caption)
    }));
    let current = channel(d).map_or_else(|| "none".to_owned(), |channel| key(&channel));
    let label = tr(lang, "Alpha Channel");
    field(ui, label, "alpha", |ui| {
        let picker = Select::new(label.to_string(), Bind::given(current.clone()), &entries).keeps_name(true).id_salt("graphic_import_alpha");
        let shown = unless(picker, reason, lang).show(ui);
        if let Some(next) = shown.events.committed().filter(|next| **next != current) {
            let next = channels.iter().map(|(channel, _)| channel).find(|channel| key(channel) == *next);
            d.fields.insert("alpha".into(), next.cloned().unwrap_or_else(|| json!("none")));
        }
    });
}

fn png_settings(ui: &mut Ui, d: &mut Dialog, png: &Value, lang: &str) {
    let name = tr(lang, "PNG Settings").to_string();
    let no_transparency = (png["transparency"] != true).then_some(NO_TRANSPARENCY);
    Section::fixed(name).strength(HeaderStrength::Caption).id_salt("graphic_import_png").show(ui, |ui, _| {
        check(ui, d, "pngTransparency", "Use Transparency Information", no_transparency, lang);
        backgrounds(ui, d, png, no_transparency, lang);
        check(ui, d, "pngGammaOn", "Apply Gamma Correction", None, lang);
        let label = tr(lang, "Gamma Value");
        let off = (!d.b("pngGammaOn")).then_some(GAMMA_OFF);
        field(ui, label, "pngGamma", |ui| {
            // Without a range: a number the correction can't take stays in the field, and the dialog says why OK is off.
            let number = NumberField::new(label.to_string(), Bind::given(d.n("pngGamma").filter(|gamma| gamma.is_finite())))
                .id_salt("graphic_import_gamma")
                .step(0.1)
                .fixed_decimals(2)
                .commit_decimals(2);
            if let Some(typed) = unless(number, off, lang).show(ui).edit.events.landed().copied() {
                d.fields.insert("pngGamma".into(), json!(typed));
            }
        });
    });
}

/// What the transparent pixels are put on.
fn backgrounds(ui: &mut Ui, d: &mut Dialog, png: &Value, no_transparency: Option<&'static str>, lang: &str) {
    let off = no_transparency.or_else(|| (!d.b("pngTransparency")).then_some(TRANSPARENCY_OFF));
    let no_colour = off.or_else(|| (!png["background"].is_array()).then_some(NO_BACKGROUND));
    let before = background(d, png).name().to_owned();
    let group = RadioGroup::new(tr(lang, "Background").to_string(), Bind::given(before.clone())).id_salt("graphic_import_background");
    let shown = group.show(ui, |ui, _| {
        Stack::new().id_salt("graphic_import_backgrounds").show(ui, |ui, _| {
            for (value, caption, reason) in [
                (PngBackground::None, "None", off),
                (PngBackground::White, "White Background", off),
                (PngBackground::File, "File-Defined Background Color", no_colour),
            ] {
                let radio = Radio::new(value.name().to_owned())
                    .label(tr(lang, caption).to_string())
                    .id_salt(("graphic_import_background_radio", value.name()));
                unless(radio, reason, lang).show(ui);
            }
        });
    });
    if let Some(next) = shown.output.events.landed().filter(|next| **next != before).cloned() {
        d.fields.insert("pngBackground".into(), json!(next));
    }
}
