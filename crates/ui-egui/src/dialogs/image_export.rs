//! Export Images: the form, what it hands to the export, and what the export reports back. The draft's parameters are
//! `image_export_params`' in the parent module, with the Draw Area round trip.

use super::frame_forms::{captioned, field};
use super::framework::Form;
use super::{Dialog, checked_image_export_params, image_export_params};
use crate::DesignApp;
use craft_theme::variant::Tone;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Scroll, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::text::TextField;
use designcraft_geom::units::format_measure_prec;
use egui::Ui;
use serde_json::{Value, json};

/// Export Images.
pub(crate) const FORM: Form = Form::new(form);

/// How many characters wide a number or measure asks to be.
const NUMBER_CHARS: u16 = 8;

/// The draft key of the field a refusal is about, focused when the form is drawn next.
const INVALID: &str = "invalid";
/// [`INVALID`] for the list of resolutions, whose draft key the field beside it has.
const RESOLUTION_LIST: &str = "ppiList";

/// Whether Range was picked.
const RANGE: &str = "range";

const RESOLUTIONS: [&str; 6] = ["72", "96", "144", "150", "300", "600"];
/// The resolution of the sharpest placed image, as `ppi` takes it.
const FROM_IMAGES: &str = "images";
const QUALITIES: [(&str, &str); 4] = [("100", "Maximum (100)"), ("85", "High (85)"), ("70", "Medium (70)"), ("50", "Low (50)")];

fn note(ui: &mut Ui, text: String) {
    Text::new(text).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// Whether this pass only measures the form.
fn measuring(ui: &Ui) -> bool {
    ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx())
}

/// A text field over the draft text of `key`, `off` with the reason it can't be used.
fn entry(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, off: Option<String>, chars: u16) {
    let mut field = TextField::new(label.to_owned(), Bind::given(d.s(key)))
        .width_chars(chars)
        .id_salt(("image_export_text", key))
        .limit(None::<usize>)
        .enabled(off.is_none());
    if let Some(why) = off {
        field = field.description(why.clone()).tooltip(why);
    }
    let out = field.show(ui);
    if d.s(INVALID) == key && !measuring(ui) {
        out.response.request_focus();
    }
    if let Some(next) = out.events.landed().filter(|next| **next != d.s(key)).cloned() {
        d.fields.insert(key.into(), json!(next));
    }
}

/// A check box over the draft flag `key`, `off` with the reason it can't be used; it then shows as `false`.
fn check(ui: &mut Ui, d: &mut Dialog, key: &str, label: String, off: Option<String>) {
    let on = d.b(key) && off.is_none();
    let mut check = Checkbox::new(Bind::given(on)).label(label).id_salt(("image_export_check", key)).enabled(off.is_none());
    if let Some(why) = off {
        check = check.description(why.clone()).tooltip(why);
    }
    if let Some(next) = check.show(ui).events.committed().copied().filter(|next| *next != on) {
        d.fields.insert(key.into(), json!(next));
    }
}

/// A picker over the draft string of `key`, from `options` as (value, caption), `off` with the reason it can't be used.
fn select(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, options: &[(String, String)], off: Option<String>) {
    let now = d.s(key);
    let entries: Vec<Entry<String>> = options.iter().map(|(value, caption)| Entry::new(value.clone(), caption.clone())).collect();
    let mut picker = Select::new(label.to_owned(), Bind::given(now.clone()), &entries)
        .keeps_name(true)
        .id_salt(("image_export_select", key))
        .enabled(off.is_none());
    if let Some(why) = off {
        picker = picker.description(why.clone()).tooltip(why);
    }
    let out = picker.show(ui);
    if d.s(INVALID) == RESOLUTION_LIST && key == "ppi" && !measuring(ui) {
        out.response.request_focus();
    }
    if let Some(next) = out.events.committed().cloned().filter(|next| *next != now) {
        d.fields.insert(key.into(), json!(next));
    }
}

/// `presets`, with the draft's own value of `key` when it is none of them.
fn with_custom(d: &Dialog, key: &str, mut presets: Vec<(String, String)>, custom: &str) -> Vec<(String, String)> {
    let now = d.s(key);
    if !presets.iter().any(|(value, _)| *value == now) {
        presets.push((now.clone(), custom.replace("{value}", now.trim())));
    }
    presets
}

pub(super) fn is_all(pages: &str) -> bool {
    let pages = pages.trim();
    pages.is_empty() || pages.eq_ignore_ascii_case("all")
}

/// Which part of the document the draft exports, as the radio buttons name it.
fn part(d: &Dialog) -> &'static str {
    match d.s("scope").as_str() {
        "selection" => "selection",
        "area" => "area",
        // Range stays the choice while its text is being emptied and typed anew.
        _ if is_all(&d.s("pages")) && !d.b(RANGE) => "all",
        _ => "range",
    }
}

fn pick_part(app: &DesignApp, d: &mut Dialog, part: &str) {
    let scope = if matches!(part, "selection" | "area") { part } else { "pages" };
    d.fields.insert("scope".into(), json!(scope));
    d.fields.insert(RANGE.into(), json!(part == "range"));
    if part == "all" {
        d.fields.insert("pages".into(), json!("all"));
    } else if part == "range"
        && let Some(st) = app.session.active()
    {
        // Every page, written out, to be cut down.
        let pages: Vec<usize> = (0..st.doc.page_count()).collect();
        d.fields.insert("pages".into(), json!(super::format_page_range(&st.doc, &pages, super::typed_page_numbering(app))));
    }
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let before = d.fields.clone();
    let mut draw_area = false;
    Stack::new().id_salt("image_export").fill_width().scroll(Scroll::vertical()).room_height(super::framework::body_room(ui)).show(ui, |ui, _| {
        GroupBox::new(tr("Export"), None).id_salt("image_export_general").show(ui, |ui, _| {
            draw_area = export_group(app, ui, d, &tr);
        });
        GroupBox::new(tr("Image"), None).id_salt("image_export_image").show(ui, |ui, _| image_group(app, ui, d, &tr));
        GroupBox::new(tr("Options"), None).id_salt("image_export_options").show(ui, |ui, _| options_group(app, ui, d, &tr));
        if let Some(status) = d.fields.get("status").and_then(Value::as_str) {
            Text::new(tr(status)).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    if !measuring(ui) {
        d.fields.remove(INVALID);
    }
    if draw_area {
        super::begin_export_area_from_dialog(app, d);
        return Some(false);
    }
    // A refusal stays until a field is changed.
    let edited = d.fields.iter().any(|(k, v)| k != "status" && before.get(k) != Some(v));
    if edited && d.fields.contains_key("status") {
        d.fields.remove("status");
        d.announce_status = false;
    }
    None
}

/// What is exported and what the files are called. Returns whether Draw Area was pressed.
fn export_group(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, tr: &impl Fn(&str) -> String) -> bool {
    let lang = app.ui.language.as_str();
    FieldGroup::new(tr("Export")).id_salt("image_export_general_fields").show(ui, |ui, _| {
        let formats = captioned(lang, &[("jpeg", "JPEG"), ("png", "PNG"), ("tiff", "TIFF")]);
        field(ui, &tr("Format:"), "format", |ui| select(ui, d, "format", &tr("Format:"), &formats, None));
    });
    let now = part(d);
    let has_selection = super::has_image_export_selection(app);
    let mut draw_area = false;
    let shown = RadioGroup::new(tr("Export"), Bind::given(now.to_owned())).id_salt("image_export_scope").show(ui, |ui, _| {
        Stack::new().id_salt("image_export_scopes").show(ui, |ui, _| {
            Radio::new("all".to_owned()).label(tr("All Pages")).id_salt("image_export_scope_all").show(ui);
            Row::new().id_salt("image_export_scope_range_row").show(ui, |ui, _| {
                Radio::new("range".to_owned()).label(tr("Range")).id_salt("image_export_scope_range").show(ui);
                let off = (now != "range").then(|| tr("Choose Range first."));
                entry(ui, d, "pages", &tr("Page Range:"), off, 12);
            });
            let mut selection = Radio::new("selection".to_owned()).label(tr("Selection")).id_salt("image_export_scope_selection");
            // Stays usable while it is the choice, so a selection cleared meanwhile doesn't change what is exported.
            if !has_selection && now != "selection" {
                let why = tr("Select objects first.");
                selection = selection.enabled(false).description(why.clone()).tooltip(why);
            }
            selection.show(ui);
            Radio::new("area".to_owned()).label(tr("Custom Area")).id_salt("image_export_scope_area").show(ui);
        });
    });
    // Below the group: a button in it would be part of the group's one Tab stop, which only the arrow keys leave.
    Stack::new().id_salt("image_export_draw_area_row").indent(1).show(ui, |ui, _| {
        draw_area |= Button::new(tr("Draw Area\u{2026}")).id_salt("image_export_draw_area").show(ui).clicked();
    });
    if let Some(next) = shown.output.events.landed().filter(|next| **next != now) {
        pick_part(app, d, next);
    }
    let now = part(d);
    if now == "area" {
        area_fields(app, ui, d, tr);
    }
    let off = match now {
        "selection" => Some(tr("A selection is one image per spread.")),
        "area" => Some(tr("An area is one image.")),
        _ => None,
    };
    check(ui, d, "spreads", tr("Spreads"), off);
    FieldGroup::new(tr("Suffix")).id_salt("image_export_suffix_fields").show(ui, |ui, _| {
        let choices = captioned(lang, &[("page", "Page Number"), ("number", "Incremental Numbers"), ("size", "Page Size"), ("custom", "Custom")]);
        field(ui, &tr("Suffix:"), "suffix_choice", |ui| select(ui, d, "suffixChoice", &tr("Suffix:"), &choices, None));
        if d.s("suffixChoice") == "custom" {
            field(ui, &tr("Custom Suffix:"), "suffix", |ui| entry(ui, d, "suffix", &tr("Custom Suffix:"), None, 16));
        }
    });
    if d.s("suffixChoice") == "custom" {
        note(ui, tr("^P is the page, ^# the number of the file and ^S its size."));
    }
    note(ui, tr("Several images are saved beside the name you choose, each with the suffix."));
    draw_area
}

fn area_fields(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, tr: &impl Fn(&str) -> String) {
    if let Some(caption) = super::image_export_spread_caption(app, d) {
        note(ui, caption);
    }
    for row in [[("areaX", "Left:"), ("areaY", "Top:")], [("areaW", "Width:"), ("areaH", "Height:")]] {
        Row::new().id_salt(("image_export_area_row", row[0].0)).show(ui, |ui, _| {
            for (key, label) in row {
                FieldGroup::new(tr("Custom Area")).id_salt(("image_export_area_group", key)).show(ui, |ui, _| {
                    field(ui, &tr(label), key, |ui| entry(ui, d, key, &tr(label), None, NUMBER_CHARS));
                });
            }
        });
    }
}

fn image_group(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, tr: &impl Fn(&str) -> String) {
    let lang = app.ui.language.as_str();
    let format = d.s("format");
    // A PNG has no CMYK: a pick made for another format gives way to RGB.
    if format == "png" && d.s("colorSpace") == "cmyk" {
        d.fields.insert("colorSpace".into(), json!("rgb"));
    }
    let custom_size = !d.s("width").trim().is_empty() || !d.s("height").trim().is_empty();
    let only = |wanted: &str, why: &str| (format != wanted).then(|| tr(why));
    FieldGroup::new(tr("Image")).id_salt("image_export_image_fields").show(ui, |ui, _| {
        let mut presets: Vec<(String, String)> = RESOLUTIONS.iter().map(|ppi| ((*ppi).to_owned(), format!("{ppi} ppi"))).collect();
        presets.push((FROM_IMAGES.into(), tr("Highest Placed Image")));
        let presets = with_custom(d, "ppi", presets, &tr("Custom: {value}"));
        let sized = custom_size.then(|| tr("The width and height set the size."));
        field(ui, &tr("Resolution:"), "resolution", |ui| select(ui, d, "ppi", &tr("Resolution:"), &presets, sized.clone()));
        let off = sized.clone().or_else(|| (d.s("ppi") == FROM_IMAGES).then(|| tr("The placed images set the resolution.")));
        field(ui, &tr("Resolution (ppi):"), "ppi", |ui| entry(ui, d, "ppi", &tr("Resolution (ppi):"), off.clone(), NUMBER_CHARS));
    });
    Row::new().id_salt("image_export_custom_dims").show(ui, |ui, _| {
        for (key, label) in [("width", "Width (px):"), ("height", "Height (px):")] {
            FieldGroup::new(tr("Dimensions")).id_salt(("image_export_size_group", key)).show(ui, |ui, _| {
                field(ui, &tr(label), key, |ui| entry(ui, d, key, &tr(label), None, NUMBER_CHARS));
            });
        }
    });
    note(ui, tr("Leave Width and Height empty to size from resolution, or set one side to scale proportionally."));
    if let Some(size) = size_line(app, ui, d) {
        Text::new(size).sizing(Sizing::FillWidth).show(ui);
    }
    FieldGroup::new(tr("Image")).id_salt("image_export_encoding_fields").show(ui, |ui, _| {
        let spaces: &[(&str, &str)] =
            if format == "png" { &[("rgb", "RGB"), ("gray", "Gray")] } else { &[("rgb", "RGB"), ("cmyk", "CMYK"), ("gray", "Gray")] };
        let spaces = captioned(lang, spaces);
        field(ui, &tr("Color Space:"), "colorSpace", |ui| select(ui, d, "colorSpace", &tr("Color Space:"), &spaces, None));
        let jpeg = only("jpeg", "Only a JPEG has a quality.");
        let qualities = with_custom(d, "quality", captioned(lang, &QUALITIES), &tr("Custom: {value}"));
        field(ui, &tr("Quality:"), "quality_preset", |ui| select(ui, d, "quality", &tr("Quality:"), &qualities, jpeg.clone()));
        field(ui, &tr("Quality (1-100):"), "quality", |ui| entry(ui, d, "quality", &tr("Quality (1-100):"), jpeg.clone(), NUMBER_CHARS));
        let method = only("jpeg", "Only a JPEG has a format method.");
        let methods = captioned(lang, &[("baseline", "Baseline"), ("progressive", "Progressive")]);
        field(ui, &tr("Format Method:"), "jpegFormat", |ui| select(ui, d, "jpegFormat", &tr("Format Method:"), &methods, method.clone()));
        let packing = only("tiff", "Only a TIFF has this compression.");
        let packings = captioned(lang, &[("none", "None"), ("lzw", "LZW"), ("zip", "ZIP"), ("packbits", "PackBits")]);
        field(ui, &tr("TIFF Compression:"), "compression", |ui| {
            select(ui, d, "compression", &tr("TIFF Compression:"), &packings, packing.clone());
        });
    });
}

fn options_group(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, tr: &impl Fn(&str) -> String) {
    let (format, space) = (d.s("format"), d.s("colorSpace"));
    let settings = app.session.active().map(|st| designcraft_color::cms::for_document(&st.doc.color_profiles));
    let no_profile = match (format.as_str(), space.as_str()) {
        (_, "gray") => Some(tr("Gray images carry no profile.")),
        ("png", _) => Some(tr("A PNG is always marked as sRGB.")),
        (_, "cmyk") if settings.as_ref().is_none_or(|cms| cms.cmyk_icc_profile().is_none()) => Some(tr("The working CMYK space has no profile.")),
        _ => None,
    };
    let profile = match space.as_str() {
        "cmyk" => settings.map(|cms| cms.settings().cmyk.clone()).unwrap_or_default(),
        _ => designcraft_color::cms::SRGB.to_owned(),
    };
    check(ui, d, "embedProfile", tr("Embed Color Profile"), no_profile.clone());
    if no_profile.is_none() {
        note(ui, tr("Profile: {name}").replace("{name}", &profile));
    }
    note(ui, tr("Pixels are exported in the document's color settings."));
    let opaque = match (format.as_str(), space.as_str()) {
        ("jpeg", _) => Some(tr("A JPEG has no transparency.")),
        (_, "cmyk") => Some(tr("A CMYK image has no transparency.")),
        _ => None,
    };
    check(ui, d, transparent_key(d), tr("Transparent background"), opaque);
    check(ui, d, "antiAlias", tr("Anti-Alias"), None);
    let no_bleed = match part(d) {
        "selection" => Some(tr("A selection has no bleed.")),
        "area" => Some(tr("An area has no bleed.")),
        _ => None,
    };
    check(ui, d, "bleed", tr("Include document bleed"), no_bleed);
    check(ui, d, "includeHiddenSpreads", tr("Include Hidden Spreads"), no_hidden_spreads(app).map(tr));
    check(ui, d, "simulateOverprint", tr("Simulate Overprint"), overprint_off(app, d).map(tr));
}

/// Why Include Hidden Spreads can't be used for the document in front, in English, if it can't.
pub(in crate::dialogs) fn no_hidden_spreads(app: &DesignApp) -> Option<&'static str> {
    let hidden = app.session.active().is_some_and(|st| st.doc.spreads.iter().any(|sp| sp.hidden));
    (!hidden).then_some("No spreads are hidden.")
}

/// Why Simulate Overprint can't be used with the rest of the draft, if it can't.
fn overprint_off(app: &DesignApp, d: &Dialog) -> Option<&'static str> {
    use designcraft_doc::SpreadRef;
    let st = app.session.active();
    let on_parent = |sr: SpreadRef| matches!(sr, SpreadRef::Parent(_));
    let parent_page = match part(d) {
        "selection" => st.is_some_and(|st| st.selection.items.iter().filter_map(|i| st.doc.find(*i)).any(|at| on_parent(at.spread))),
        "area" => d.fields.get("spread").and_then(super::parse_spread_ref).or_else(|| super::default_image_export_spread(app)).is_some_and(on_parent),
        _ => false,
    };
    let anchored = part(d) == "selection" && st.is_some_and(|st| st.selection.items.is_empty() && st.selection.anchored.is_some());
    if parent_page {
        Some("Not available on a parent page.")
    } else if anchored {
        Some("Not available for an object anchored in text: select the text frame.")
    } else if d.s("format") != "jpeg" && d.s("colorSpace") != "cmyk" && d.b(transparent_key(d)) {
        Some("Turn off Transparent background first: inks are shown on white paper.")
    } else if !d.b("antiAlias") {
        Some("Turn on Anti-Alias first.")
    } else {
        None
    }
}

/// Whether the draft exports with Simulate Overprint.
pub(super) fn simulates_overprint(app: &DesignApp, d: &Dialog) -> bool {
    d.b("simulateOverprint") && overprint_off(app, d).is_none()
}

/// How large the first image will be, in pixels and on paper; nothing while the export would refuse the draft. A change
/// is announced. Worked out again only when the options, the document or the selection change.
fn size_line(app: &DesignApp, ui: &Ui, d: &Dialog) -> Option<String> {
    let st = app.session.active()?;
    let params = image_export_params(app, d).ok();
    let key = format!("{} {} {} {params:?}", app.ui.language, st.uid, st.revision);
    let (cache, said) = (egui::Id::unique("image_export_size"), egui::Id::unique("image_export_size_said"));
    let line = match ui.data(|m| m.get_temp::<(String, Option<String>)>(cache)) {
        Some((at, line)) if at == key => line,
        _ => {
            let line = params.and_then(|p| size_text(app, &p));
            ui.data_mut(|m| m.insert_temp(cache, (key, line.clone())));
            line
        }
    };
    if !measuring(ui) {
        let last = ui.data(|m| m.get_temp::<Option<String>>(said));
        if last.as_ref() != Some(&line) {
            if let (Some(_), Some(line)) = (last, &line) {
                announce(ui.ctx(), line.clone(), Politeness::Polite);
            }
            ui.data_mut(|m| m.insert_temp(said, line.clone()));
        }
    }
    line
}

fn size_text(app: &DesignApp, params: &Value) -> Option<String> {
    let size = designcraft_engine::cmd::image_export_size(&app.session, params).ok()?;
    let unit = app.session.active()?.doc.settings.horizontal_units;
    let measure = |key: &str| Some(format_measure_prec(size[key].as_f64()?, unit, 2));
    let (width, height) = (measure("widthPt")?, measure("heightPt")?);
    let rounded = |key: &str| Some((size[key].as_f64()? * 100.0).round() / 100.0);
    let (across, down) = (rounded("ppi")?, rounded("ppiVertical")?);
    let ppi = if across == down { across.to_string() } else { format!("{across} x {down}") };
    let text = crate::i18n::tr(&app.ui.language, "{w} x {h} pixels, {size} at {ppi} ppi")
        .replace("{w}", &size["width"].to_string())
        .replace("{h}", &size["height"].to_string())
        .replace("{size}", &format!("{} x {height}", width.strip_suffix(unit.suffix()).unwrap_or(&width)))
        .replace("{ppi}", &ppi);
    Some(text)
}

/// The draft field an engine refusal is about: the one whose change can lift it.
pub(super) fn field_of(d: &Dialog, refusal: &str) -> Option<&'static str> {
    let refusal = refusal.to_lowercase();
    // The size that was asked for, in the words the engine names it by.
    if refusal.contains("too large to render") {
        return Some(match d.s("ppi").as_str() {
            _ if refusal.ends_with("pixels tall") => "height",
            _ if refusal.contains(" pixels") => "width",
            FROM_IMAGES => RESOLUTION_LIST,
            _ => "ppi",
        });
    }
    let named = [("ppi ", "ppi"), ("quality ", "quality"), ("suffix ", "suffix"), ("width ", "width"), ("height ", "height")];
    if let Some((_, key)) = named.iter().find(|(start, _)| refusal.starts_with(start)) {
        return Some(*key);
    }
    if refusal.starts_with("the file name") {
        return (d.s("suffixChoice") == "custom").then_some("suffix");
    }
    // What else the engine refuses is what is exported; only a range is typed.
    (part(d) == "range").then_some("pages")
}

/// Has the field `refusal` is about, if there is one, focused when the form is drawn next.
pub(crate) fn mark_refused(d: &mut Dialog, refusal: &str) {
    if let Some(key) = field_of(d, refusal) {
        d.fields.insert(INVALID.into(), json!(key));
    }
}

/// The draft key of Transparent background. Objects on their own start on none, which says nothing about pages: a
/// selection has a choice of its own, and it is not remembered.
pub(super) fn transparent_key(d: &Dialog) -> &'static str {
    if part(d) == "selection" { "selectionTransparent" } else { "transparent" }
}

/// OK: settings the export would refuse keep the dialog open to be fixed, before a file is asked for. Otherwise they are
/// remembered and the export starts.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let params = match checked_image_export_params(app, &d) {
        Ok(params) => params,
        Err(refusal) => {
            if let Some(key) = refusal.field {
                d.fields.insert(INVALID.into(), json!(key));
            }
            d.fields.insert("status".into(), json!(refusal.message));
            d.announce_status = true;
            app.ui.dialog = Some(d);
            return Err(refusal.message);
        }
    };
    if let Ok(settings) = serde_json::from_value(Value::Object(d.fields.clone())) {
        app.ui.image_export = settings;
    }
    export(app, d, params)
}

fn export(app: &mut DesignApp, mut d: Dialog, mut params: Value) -> Result<Value, String> {
    use crate::export_jobs::{EXPORT_PATH, ExportRequest, FilesOf};
    // The files a `path` of several images gives, for the question about replacing them.
    fn files(app: &DesignApp, command: &'static str, params: &Value) -> Vec<String> {
        designcraft_engine::cmd::image_files(&app.session, command, params).unwrap_or_default()
    }
    let format = d.s("format");
    let (extensions, of): (&[&'static str], FilesOf) = match format.as_str() {
        "png" => (&["png"], |app, p| files(app, "file.exportPng", p)),
        "tiff" => (&["tif", "tiff"], |app, p| files(app, "file.exportTiff", p)),
        _ => (&["jpg", "jpeg"], |app, p| files(app, "file.exportJpeg", p)),
    };
    // A file chosen in the Export dialog, before the format was changed here.
    if let Some(chosen) = d.fields.get(EXPORT_PATH).and_then(Value::as_str).filter(|p| !p.is_empty()) {
        let path = std::path::Path::new(chosen);
        if !path.extension().is_some_and(|e| extensions.iter().any(|known| e.eq_ignore_ascii_case(known))) {
            let path = path.with_extension(extensions[0]).to_string_lossy().into_owned();
            d.fields.insert(EXPORT_PATH.into(), json!(path));
        }
    }
    if let Some(p) = params.as_object_mut() {
        p.remove("format");
    }
    app.hand_over_export(ExportRequest {
        command: crate::menus::image_command(&format),
        params,
        extension: extensions[0],
        dialog: Some(d),
        files: Some(of),
        done: Some(report),
    })
}

/// Says in the status line how many files were written and what was left out. Warnings are shown already.
fn report(app: &mut DesignApp, ended: crate::export_jobs::ExportDone) {
    let crate::export_jobs::ExportEnd::Written(result) = ended.end else { return };
    // Warnings in the status line stay, unless pages were left out as well.
    let warned = result["warnings"].as_array().is_some_and(|w| !w.is_empty());
    if !warned || result["skippedHidden"].as_u64().is_some_and(|n| n > 0) {
        let said = crate::menus::image_export_summary(app, &result);
        app.status(said);
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    use serde_json::json;

    const RADIO: &[Role] = &[Role::RadioButton];
    const BUTTON: &[Role] = &[Role::Button];
    const CHECK: &[Role] = &[Role::CheckBox];

    /// The format decides which options can be set, objects selected are what is exported unless something else is
    /// picked, and the size line is what the export gives.
    #[test]
    fn the_form_follows_the_format_and_the_selection() {
        let mut app = kit::app(3, false);
        let id = app.session.execute("frame.create", &json!({"rect": [10, 10, 82, 46]})).unwrap()["id"].clone();
        app.session.execute("object.fill", &json!({"ids": [id], "swatch": "[Black]"})).unwrap();
        app.session.execute("selection.set", &json!({"ids": [id]})).unwrap();
        crate::dialogs::open_image_export(&mut app);
        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1800.0));
        assert_eq!(kit::draft(&h).s("scope"), "selection");
        assert!(kit::disabled(&h, CHECK, "Include document bleed", 0), "a selection has no bleed");
        let size = designcraft_engine::cmd::image_export_size(&h.state().session, &json!({"format": "jpeg", "items": [id]})).unwrap();
        let line = format!("{} x {} pixels", size["width"], size["height"]);
        assert!(h.query_by_label_contains(&line).is_some(), "{line}");

        let combo = &[Role::ComboBox];
        assert!(kit::disabled(&h, CHECK, "Transparent background", 0) && kit::disabled(&h, combo, "TIFF Compression:", 0));
        assert!(!kit::disabled(&h, combo, "Quality:", 0));
        kit::pick(&mut h, "Format:", "TIFF");
        assert!(!kit::disabled(&h, CHECK, "Transparent background", 0) && !kit::disabled(&h, combo, "TIFF Compression:", 0));
        // Objects start on a transparent background, which the simulation can't have.
        let simulated = |h: &egui_kittest::Harness<'_, crate::DesignApp>| {
            crate::dialogs::image_export_params(h.state(), kit::draft(h)).ok().and_then(|p| p["simulateOverprint"].as_bool()).unwrap_or_default()
        };
        assert!(kit::disabled(&h, CHECK, "Simulate Overprint", 0));
        kit::click(&mut h, CHECK, "Transparent background", 0);
        kit::click(&mut h, CHECK, "Simulate Overprint", 0);
        assert!(!kit::disabled(&h, CHECK, "Simulate Overprint", 0) && simulated(&h));
        kit::click(&mut h, CHECK, "Anti-Alias", 0);
        assert!(kit::disabled(&h, CHECK, "Simulate Overprint", 0) && !simulated(&h), "what rules it out turns it off");
        kit::click(&mut h, CHECK, "Anti-Alias", 0);
        kit::click(&mut h, CHECK, "Transparent background", 0);
        assert!(!simulated(&h));
        for (roles, label) in [(combo, "Quality:"), (combo, "Format Method:"), (combo, "Resolution:")] {
            if label == "Resolution:" {
                kit::type_and_commit(&mut h, "Width (px):", 0, "400");
            }
            assert!(kit::disabled(&h, roles, label, 0), "{label}");
            let node = h.query_all_by_label(label).find(|n| roles.contains(&n.accesskit_node().role())).unwrap();
            assert!(node.accesskit_node().description().is_some_and(|why| !why.is_empty()), "{label} says why it is off");
        }

        // Range starts as every page, written out.
        kit::click(&mut h, RADIO, "Range", 0);
        assert_eq!((kit::draft(&h).s("scope"), kit::draft(&h).s("pages")), ("pages".to_owned(), "1-3".to_owned()));
        kit::type_into(&mut h, "Page Range:", 0, " ");
        assert!(!kit::disabled(&h, kit::FIELD, "Page Range:", 0), "emptied to be typed anew");
        kit::click(&mut h, RADIO, "All Pages", 0);
        assert_eq!(kit::draft(&h).s("pages"), "all");
    }

    /// The size line reads the page range as the export does: by the names the page box shows.
    #[test]
    fn the_size_line_reads_pages_by_name() {
        let mut app = kit::app(3, false);
        app.session.execute("layout.section", &json!({"page": 1, "startNumber": 10})).unwrap();
        crate::dialogs::open_image_export(&mut app);
        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1800.0));
        assert!(h.query_by_label_contains(" pixels, ").is_some(), "all pages have a size line");
        kit::click(&mut h, RADIO, "Range", 0);
        assert_eq!(kit::draft(&h).s("pages"), "10-12");
        assert!(h.query_by_label_contains(" pixels, ").is_some(), "and so has the range Range fills in");
    }

    /// Selected objects start on a transparent background where the format has one. That is not the choice for pages,
    /// here or in the next export.
    #[test]
    fn selected_objects_start_transparent_and_pages_do_not() {
        let mut app = kit::app(1, false);
        let id = app.session.execute("frame.create", &json!({"rect": [10, 10, 60, 60]})).unwrap()["id"].clone();
        app.session.execute("selection.set", &json!({"ids": [id]})).unwrap();
        let transparent = |app: &crate::DesignApp, scope: &str| {
            let mut d = app.ui.dialog.clone().unwrap();
            d.fields.insert("scope".into(), json!(scope));
            super::image_export_params(app, &d).unwrap()["transparent"].clone()
        };
        app.services.download = Some(Box::new(|_: &str, _: &[u8]| Ok(())));
        for _ in 0..2 {
            crate::dialogs::open_image_export_with(&mut app, json!({"format": "png"}));
            assert_eq!(app.ui.dialog.as_ref().unwrap().s("scope"), "selection");
            assert_eq!((transparent(&app, "selection"), transparent(&app, "pages")), (json!(true), json!(false)));
            app.ui.dialog.as_mut().unwrap().fields.insert("exportPath".into(), json!("a.png"));
            crate::dialogs::confirm(&mut app).unwrap();
        }
    }

    /// Where files are downloads each image is an export of its own, and a failure on the way brings the dialog back
    /// with the reason.
    #[test]
    fn downloaded_images_are_made_one_at_a_time() {
        use std::{cell::RefCell, rc::Rc};
        let mut app = kit::app(3, false);
        let got = Rc::new(RefCell::new(Vec::new()));
        let (sink, last) = (got.clone(), Rc::new(RefCell::new(3)));
        let left = last.clone();
        app.services.download = Some(Box::new(move |name: &str, bytes: &[u8]| {
            if *left.borrow() == 0 {
                return Err("blocked".into());
            }
            *left.borrow_mut() -= 1;
            sink.borrow_mut().push((name.to_owned(), designcraft_render::image_size(bytes)));
            Ok(())
        }));
        let export = |app: &mut crate::DesignApp| {
            crate::dialogs::open_image_export_with(app, json!({"format": "tiff"}));
            let fields = json!({"exportPath": "p.tif", "ppi": "72", "suffixChoice": "number"});
            app.ui.dialog.as_mut().unwrap().fields.extend(fields.as_object().unwrap().clone());
            crate::dialogs::confirm(app)
        };
        let result = export(&mut app).unwrap();
        assert_eq!((result["files"].as_array().unwrap().len(), result["pages"].as_u64()), (3, Some(3)));
        let names: Vec<_> = got.borrow().iter().map(|(name, _)| name.clone()).collect();
        assert_eq!(names, ["p-1.tif", "p-2.tif", "p-3.tif"]);
        assert!(got.borrow().iter().all(|(_, size)| size.is_some()), "each is an image");
        let runs = app.session.journal.iter().filter(|(command, _)| command == "file.exportTiff").count();
        assert_eq!(runs, 3, "one export a file");

        *last.borrow_mut() = 1;
        let e = export(&mut app).unwrap_err();
        assert!(e.contains("blocked") && e.contains("1 file(s) before it"), "{e}");
        assert_eq!(app.ui.dialog.as_ref().expect("the dialog is back").s("status"), e);
    }

    /// A refusal points at the field that lifts it, and at none when no field does.
    #[test]
    fn a_refusal_names_the_field_to_correct() {
        let mut app = kit::app(2, false);
        let area = json!({"scope": "area", "areaX": "0 pt", "areaY": "0 pt", "areaW": "50 pt", "areaH": "50 pt"});
        let with = |more: serde_json::Value| {
            let mut fields = area.clone();
            fields.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            fields
        };
        for (fields, wrong) in [
            (json!({"ppi": "lots"}), "ppi"),
            (json!({"ppi": "50"}), "ppi"),
            (json!({"quality": "x"}), "quality"),
            (json!({"quality": "101"}), "quality"),
            (json!({"width": "0"}), "width"),
            (json!({"height": "-1"}), "height"),
            (json!({"suffixChoice": "custom", "suffix": "x".repeat(81)}), "suffix"),
            (json!({"pages": "9-12"}), "pages"),
            (with(json!({"areaX": "x"})), "areaX"),
            (with(json!({"areaY": ""})), "areaY"),
            (with(json!({"areaW": "0"})), "areaW"),
            (with(json!({"areaH": "-5 pt"})), "areaH"),
            // Too large: what the size was asked for by, not what is exported.
            (json!({"ppi": "1200", "pages": "1"}), "ppi"),
            (json!({"width": "60000", "pages": "1"}), "width"),
            (json!({"height": "60000", "pages": "1"}), "height"),
            (json!({"scope": "selection"}), ""),
        ] {
            crate::dialogs::open_image_export(&mut app);
            if fields["ppi"] == "1200" {
                // A page large enough to pass the limit at the highest resolution.
                app.session.execute("layout.documentSetup", &json!({"width": 14400, "height": 14400})).unwrap();
            }
            app.ui.dialog.as_mut().unwrap().fields.extend(fields.as_object().unwrap().clone());
            let e = crate::dialogs::confirm(&mut app).unwrap_err();
            assert_eq!(app.ui.dialog.as_ref().unwrap().s(super::INVALID), wrong, "{fields}: {e}");
        }
        let mut large = app.ui.dialog.clone().unwrap();
        large.fields.insert("ppi".into(), json!("images"));
        assert_eq!(super::field_of(&large, "page 1 is too large to render at 1200 ppi"), Some(super::RESOLUTION_LIST));
    }

    /// A custom suffix that makes the names too long, known once the file is named, brings the dialog back at the suffix.
    /// Nothing is run. A name that is too long by itself points at no field.
    #[test]
    fn a_name_too_long_comes_back_to_the_suffix() {
        let mut app = kit::app(2, false);
        let dir = tempfile::tempdir().unwrap();
        // 254 of the 255 a name can have.
        let path = dir.path().join(format!("{}.jpg", "n".repeat(250))).to_string_lossy().into_owned();
        app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(path)));
        for (fields, wrong) in [(json!({"suffixChoice": "custom", "suffix": "-page-^P"}), "suffix"), (json!({"suffixChoice": "size"}), "")] {
            crate::dialogs::open_image_export(&mut app);
            app.ui.dialog.as_mut().unwrap().fields.extend(fields.as_object().unwrap().clone());
            let _ = crate::dialogs::confirm(&mut app);
            app.settle_dialogs();
            let d = app.ui.dialog.as_ref().expect("the dialog is back");
            assert_eq!((d.id.as_str(), d.s(super::INVALID).as_str()), ("exportImages", wrong), "{fields}");
            assert!(d.s("status").starts_with("the file name") && d.announce_status, "{}", d.s("status"));
        }
        assert!(app.session.export_jobs().is_empty());
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none(), "nothing written");
    }

    /// The options come back in the next export, what was exported and its pixel size don't, and the document stays as
    /// it was. Cancel remembers nothing.
    #[test]
    fn options_are_remembered_after_an_export_only() {
        let mut app = kit::app(2, false);
        let dir = tempfile::tempdir().unwrap();
        app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(dir.path().join("p.tif").to_string_lossy().into_owned())));
        let undo = app.session.doc().unwrap().history.undo.len();
        let set = |app: &mut crate::DesignApp, fields: serde_json::Value| {
            app.ui.dialog.as_mut().unwrap().fields.extend(fields.as_object().unwrap().clone());
        };
        crate::dialogs::open_image_export(&mut app);
        set(&mut app, json!({"compression": "packbits"}));
        crate::dialogs::cancel(&mut app);
        crate::dialogs::open_image_export(&mut app);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("compression"), "none");

        set(&mut app, json!({"format": "tiff", "compression": "lzw", "suffixChoice": "number", "pages": "2", "width": "40"}));
        crate::dialogs::confirm(&mut app).unwrap();
        app.settle_dialogs();
        crate::dialogs::open_image_export(&mut app);
        let d = app.ui.dialog.as_ref().unwrap();
        assert_eq!((d.s("format"), d.s("compression"), d.s("suffixChoice")), ("tiff".to_owned(), "lzw".to_owned(), "number".to_owned()));
        assert_eq!((d.s("pages"), d.s("width")), ("all".to_owned(), String::new()));
        assert_eq!(app.session.doc().unwrap().history.undo.len(), undo, "no undo step");
    }

    /// Export Images exposes Pages, Selection (disabled until something is selected) and Custom
    /// Area radios, custom pixel dimensions dim Resolution, and Draw Area… closes the dialog and
    /// switches to the exportArea tool while preserving the chosen format.
    #[test]
    fn image_export_scope_and_draw_area_controls() {
        let mut app = kit::app(1, false);
        crate::dialogs::open_image_export(&mut app);
        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1200.0));
        let _ = h.get_by_role_and_label(Role::Dialog, "Export Images");
        assert!(kit::disabled(&h, RADIO, "Selection", 0), "Selection is disabled with nothing selected");
        assert!(!kit::disabled(&h, kit::FIELD, "Resolution (ppi):", 0));

        // Typing a custom width dims Resolution.
        kit::type_and_commit(&mut h, "Width (px):", 0, "400");
        assert!(kit::disabled(&h, kit::FIELD, "Resolution (ppi):", 0), "custom width dims resolution");

        // Picking Custom Area shows the four area fields.
        kit::click(&mut h, RADIO, "Custom Area", 0);
        assert_eq!(kit::draft(&h).s("scope"), "area");
        for label in ["Left:", "Top:", "Width:", "Height:"] {
            assert_eq!(h.query_all_by_label(label).count(), 1, "{label}");
        }

        // Switching to PNG and clicking Draw Area… closes the dialog, stashes PNG, and activates exportArea.
        kit::pick(&mut h, "Format:", "PNG");
        kit::click(&mut h, BUTTON, "Draw Area\u{2026}", 0);
        assert!(h.state().ui.dialog.is_none(), "dialog closes to let the user drag on the page");
        assert_eq!(h.state().session.tool_id(), "exportArea");
        assert_eq!(h.state().ui.image_export_draft.as_ref().and_then(|d| d.fields.get("format")), Some(&json!("png")));
    }

    /// Tab reaches Draw Area… from the choice of what is exported, before the fields of the area, and Space presses it.
    #[test]
    fn draw_area_is_reached_and_pressed_by_keyboard() {
        use egui::{Key, Modifiers};
        let mut app = kit::app(1, false);
        crate::dialogs::open_image_export(&mut app);
        app.ui.dialog.as_mut().unwrap().fields.insert("scope".into(), json!("area"));
        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1800.0));
        h.get_by_role_and_label(Role::RadioButton, "Custom Area").focus();
        kit::steps(&mut h, 2);
        kit::key(&mut h, Key::Tab, Modifiers::NONE);
        kit::steps(&mut h, 2);
        assert!(h.get_by_role_and_label(Role::Button, "Draw Area\u{2026}").is_focused(), "Tab goes from Custom Area to Draw Area");
        kit::key(&mut h, Key::Space, Modifiers::NONE);
        kit::steps(&mut h, 2);
        assert_eq!(h.state().session.tool_id(), "exportArea");
    }

    /// Clearing the selection while Export Images is open with Selection scope does not silently
    /// rewrite the scope to Pages; confirming hits the empty-selection refusal instead.
    #[test]
    fn image_export_keeps_selection_scope_when_selection_clears() {
        let mut app = kit::app(1, false);
        let id = app.session.execute("frame.create", &json!({"rect": [10, 10, 60, 60]})).unwrap()["id"].clone();
        app.session.execute("selection.set", &json!({"ids": [id]})).unwrap();
        crate::dialogs::open_image_export(&mut app);
        app.ui.dialog.as_mut().unwrap().fields.insert("scope".into(), json!("selection"));
        app.session.execute("selection.set", &json!({"ids": []})).unwrap();

        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1200.0));
        let _ = h.get_by_role_and_label(Role::Dialog, "Export Images");
        assert_eq!(kit::draft(&h).s("scope"), "selection", "scope must remain selection when selection clears");
        let err = crate::dialogs::confirm(h.state_mut()).unwrap_err();
        assert!(err.contains("nothing is selected"), "expected empty-selection refusal, got: {err}");
    }
}
