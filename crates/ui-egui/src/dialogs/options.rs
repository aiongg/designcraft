//! Swatch Options, Color Group Options and Layer Options.

use designcraft_color::{ColorType, Swatch, SwatchValue};
use serde_json::{Map, Value, json};

use super::Dialog;
use super::gradient_form;
use super::mixed_inks;
use super::swatch_forms::{self, check_name, draft_color, draft_tint, is_spot, name_follows_color, set_color};
use crate::DesignApp;
use crate::color_entry::EntryMode;

/// Why a dialog's OK or Add was refused, and the field to correct.
#[derive(Debug)]
pub(super) struct Refusal {
    pub(super) text: String,
    pub(super) field: Option<&'static str>,
}

impl Refusal {
    pub(super) fn new(text: impl Into<String>) -> Self {
        Refusal { text: text.into(), field: None }
    }

    pub(super) fn at(field: &'static str, text: impl Into<String>) -> Self {
        Refusal { text: text.into(), field: Some(field) }
    }
}

/// The kind of swatch Swatch Options shows `w` as, which picks its fields and what OK sends.
fn swatch_kind_of(w: &Swatch) -> &'static str {
    match &w.value {
        _ if w.mixed.is_some() => mixed_inks::KIND,
        SwatchValue::Color { .. } if !w.locked => "color",
        SwatchValue::Paper { .. } => "paper",
        SwatchValue::Tint { .. } => "tint",
        SwatchValue::Gradient { .. } => "gradient",
        SwatchValue::Color { .. } | SwatchValue::None | SwatchValue::Registration => "fixed",
    }
}

/// Swatch Options for `name`, of the document or with none open of the default swatches: its name, and what its kind
/// lets the user change. A swatch a placed graphic defines is `placed`: only its type, varnish and overprint settings can
/// change, which the status line says. `was` keeps the fields it opens with, so OK sends only what changed.
pub fn open_swatch_options(app: &mut DesignApp, name: &str) -> Result<(), String> {
    let (doc, _) = crate::panels::swatches::shown(app);
    let w = doc.swatch(name).ok_or_else(|| format!("no swatch `{name}`"))?;
    let placed = w.imported && doc.placed_spot_swatches().contains(name);
    let mut f = Map::new();
    f.insert("name".into(), json!(name));
    f.insert("swatchName".into(), json!(name));
    f.insert("placed".into(), json!(placed));
    f.insert("locked".into(), json!(w.locked));
    f.insert("kind".into(), json!(swatch_kind_of(w)));
    if let Some(mix) = &w.mixed {
        mixed_inks::set_mix(&doc, &mut f, mix);
    }
    match &w.value {
        _ if w.mixed.is_some() => {}
        SwatchValue::Color { color, color_type } if !w.locked => {
            f.insert("nameWithValue".into(), json!(!w.named));
            f.insert("colorType".into(), json!(if *color_type == ColorType::Spot { "spot" } else { "process" }));
            f.insert("varnish".into(), json!(doc.is_varnish(name)));
            f.insert("overprint".into(), json!(w.overprint && w.is_spot_color()));
            set_color(&mut f, *color, EntryMode::of(color));
        }
        SwatchValue::Paper { color } => set_color(&mut f, *color, EntryMode::of(color)),
        SwatchValue::Tint { base, tint } => {
            f.insert("base".into(), json!(base));
            f.insert("tint".into(), json!((f64::from(*tint) * 100.0).round()));
        }
        SwatchValue::Gradient { gradient } => gradient_form::set_gradient(app, &mut f, gradient),
        _ => {}
    }
    let mut d = swatch_forms::bound(app, swatch_forms::OPTIONS_ID, f);
    d.fields.insert("was".into(), Value::Object(d.fields.clone()));
    if placed {
        swatch_forms::say(&mut d, "This color comes from a placed graphic. Only its type, varnish and overprint settings can be changed.".to_owned());
    }
    app.ui.dialog = Some(d);
    Ok(())
}

/// `swatch.options`' parameters for what changed in the draft; empty when nothing did.
fn options_params(app: &DesignApp, d: &Dialog) -> Result<Map<String, Value>, Refusal> {
    let changed = |key: &str| d.fields.get("was").is_none_or(|was| was.get(key) != d.fields.get(key));
    let mut p = Map::new();
    let kind = d.s("kind");
    // The command refuses any other field of a swatch a placed graphic defines.
    let placed = d.b("placed");
    // A name nobody edited stays as it is, also one that couldn't be typed here, such as with a space at its end.
    if !d.b("locked") && !placed && !name_follows_color(d) && changed("swatchName") {
        let (doc, _) = crate::panels::swatches::shown(app);
        let own = d.s("name");
        let to = check_name(app, &doc, d, Some(&own))?;
        if to != own {
            p.insert("to".into(), json!(to));
        }
    }
    match kind.as_str() {
        "color" | "paper" => {
            if !placed
                && changed("color")
                && let Some(c) = draft_color(d)
            {
                p.insert("color".into(), json!(c));
            }
            if kind == "color" {
                if changed("colorType") {
                    p.insert("spot".into(), json!(is_spot(d)));
                }
                if !placed && (changed("nameWithValue") || !p.is_empty()) {
                    p.insert("nameWithValue".into(), json!(name_follows_color(d)));
                }
                // The command clears the flag of a swatch that stops being a spot ink.
                if changed("varnish") && is_spot(d) {
                    p.insert("varnish".into(), json!(d.b("varnish")));
                }
                // Refused for a swatch that isn't a spot colour.
                if changed("overprint") && is_spot(d) {
                    p.insert("overprint".into(), json!(d.b("overprint")));
                }
            }
        }
        "tint" => {
            if changed("tint") {
                p.insert("tint".into(), json!(draft_tint(d)));
            }
            if changed("base") {
                p.insert("base".into(), d.fields.get("base").cloned().unwrap_or(Value::Null));
            }
        }
        "gradient" if changed("gradient") => {
            p.insert("gradient".into(), gradient_form::params(app, d)?);
        }
        mixed_inks::KIND => {
            if changed(mixed_inks::INKS) {
                p.insert("mixedInk".into(), mixed_inks::parts(d));
            }
            if mixed_inks::becomes_process(d) {
                p.insert("toProcess".into(), json!(true));
            }
        }
        _ => {}
    }
    Ok(p)
}

/// OK of Swatch Options: one `swatch.options` with what changed, or nothing. Mixed inks that became process colours are
/// reported.
pub(super) fn confirm_swatch_options(app: &mut DesignApp, d: &Dialog) -> Result<Value, Refusal> {
    if swatch_forms::read_only(d) {
        return Ok(Value::Null);
    }
    let mut p = options_params(app, d)?;
    if p.is_empty() {
        return Ok(Value::Null);
    }
    let from = d.s("name");
    p.insert("name".into(), json!(from));
    let r = swatch_forms::run(app, "swatch.options", Value::Object(p))?;
    // A selected swatch stays selected in the Swatches panel under its new name.
    if let Some(to) = r.get("name").and_then(Value::as_str).filter(|to| *to != from) {
        let (_, shown) = crate::panels::swatches::shown(app);
        let list = app.ui.lists.swatches.of(shown);
        let renamed: Vec<_> = list.keys().iter().filter(|key| key.swatch() == Some(from.as_str())).cloned().collect();
        for key in renamed {
            if let crate::panels::swatches::RowKey::Swatch { group, .. } = &key {
                let next = crate::panels::swatches::RowKey::Swatch { group: group.clone(), name: to.to_owned() };
                list.rename(&key, next);
            }
        }
    }
    mixed_inks::report_conversion(app, &r);
    Ok(r)
}

pub fn open_color_group_options(app: &mut DesignApp, name: &str) -> Result<(), String> {
    let doc = &app.session.active().ok_or("no document open")?.doc;
    if !doc.color_groups.iter().any(|g| g.name == name) {
        return Err(format!("no color group `{name}`"));
    }
    app.ui.dialog = Some(Dialog::new("colorGroupOptions", json!({"name": name, "groupName": name})));
    Ok(())
}

pub fn confirm_color_group_options(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let (name, to) = (d.s("name"), d.s("groupName").trim().to_string());
    if to == name {
        return Ok(Value::Null);
    }
    crate::panels::swatches::rename_group(app, &name, &to)
}

/// Layer Options for layer `id` (default: the active layer).
pub fn open_layer_options(app: &mut DesignApp, id: Option<u64>) -> Result<(), String> {
    let st = app.session.active().ok_or("no document open")?;
    let id = id.map_or(st.active_layer, designcraft_doc::LayerId);
    let l = st.doc.layer(id).ok_or("no such layer")?;
    let f = json!({"id": l.id.0, "name": l.name, "rgb": l.color, "visible": l.visible, "locked": l.locked, "printable": l.printable,
        "showGuides": l.show_guides, "lockGuides": l.lock_guides, "suppressWrapWhenHidden": l.suppress_wrap_when_hidden});
    app.ui.dialog = Some(Dialog::new("layerSettings", f));
    Ok(())
}

pub fn confirm_layer_options(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let mut p = json!({"id": d.fields.get("id").cloned().unwrap_or(Value::Null), "name": d.s("name"), "color": d.fields.get("rgb").cloned().unwrap_or(Value::Null)});
    for k in ["visible", "locked", "printable", "showGuides", "lockGuides", "suppressWrapWhenHidden"] {
        p[k] = json!(d.b(k));
    }
    app.run("layer.set", p)
}
