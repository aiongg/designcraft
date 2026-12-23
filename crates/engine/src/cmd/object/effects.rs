//! Transparency and the Effects panel and dialog: a level's opacity, blend mode and effects, and the light the
//! effects share.

use designcraft_color::BlendMode;
use designcraft_doc::{
    BevelDirection, BevelStyle, BevelTechnique, DirectionalShape, Document, Effects, FEATHER_STOPS, FeatherCorners, FeatherStop, GlowTechnique, Item,
    ItemId, Level, Transparency, wrap_angle,
};
use serde_json::{Value, json};

use super::{has_editable_selection_or_text, has_selection_or_text, path_editable, text_frame_options_frames};
use crate::cmd::{CommandSpec, bad, bool_or, cmd, f64_or, has_doc, str_param, targets};
use crate::{Result, Session};

pub(crate) mod caution;
pub(crate) mod transfer;

use caution::with_warnings;
use transfer::GroupOptions;

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "object.opacity",
            "Opacity",
            [],
            None,
            "{opacity?: 0..1 (with neither value, 1), blend?: normal|multiply|… (alone, keeps each level's opacity), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?} → {changed, warnings: [caution…] (blend modes that can spoil a spot color, as object.blendCaution lists them; the values are set all the same)}",
            has_selection_or_text,
            |s, p| {
                const ID: &str = "object.opacity";
                // `BlendMode::parse` takes the documented lowercase forms (`multiply`), the panel
                // labels (`Color Burn`) and the serialized names (`Multiply`). An unknown value is
                // an error rather than a silent no-op that still reports `changed` (#260).
                let blend = match p.get("blend") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let raw = v.as_str().ok_or_else(|| bad(ID, "blend must be a string"))?;
                        Some(BlendMode::parse(raw).ok_or_else(|| bad(ID, format!("unknown blend mode `{raw}`")))?)
                    }
                };
                let opacity = match p.get("opacity") {
                    Some(v) if !v.is_null() => Some(f64_or(p, "opacity", 1.0).clamp(0.0, 1.0) as f32),
                    _ if blend.is_some() => None,
                    _ => Some(1.0),
                };
                let (level, ids) = level_targets(s, p, ID)?;
                // Locked objects too: the Properties opacity row edits a locked object's opacity.
                let d = &s.doc()?.doc;
                let changes = level_changes(d, &ids, level, |t| {
                    if let Some(o) = opacity {
                        t.opacity = o;
                    }
                    if let Some(b) = blend {
                        t.blend = b;
                    }
                    Ok(())
                })?;
                let written: Vec<_> = ids.iter().map(|id| (*id, level)).collect();
                with_warnings(write_levels(s, changes, ids.len())?, s, &written)
            }
        ),
        cmd!(
            "object.dropShadow",
            "Drop Shadow",
            ["Object", "Effects"],
            Some("Cmd+Alt+M"),
            "{on?: bool (left out: on with any setting given, else switched), distance? (points, 0 to 1000), angle?, globalLight?: bool, opacity?, size? (points, 0 to 144), spread? (%), noise? (%), color? (swatch), mode?: blend mode (multiply…), knockout?: bool (no shadow under the object), honorsEffects?: bool (the shadow follows the object's feathers, outer glow and outer bevel too), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                let mode = blend_param(p, "object.dropShadow", "mode")?;
                let noise = number_param(p, "object.dropShadow", "noise")?;
                numbers(p, "object.dropShadow", &["distance", "angle", "opacity", "size", "spread"])?;
                let knockout = flag_param(p, "object.dropShadow", "knockout")?;
                let honors_effects = flag_param(p, "object.dropShadow", "honorsEffects")?;
                let p2 = p.clone();
                set_effects(s, p, "object.dropShadow", move |fx| {
                    let ds = &mut fx.drop_shadow;
                    ds.on = turned(&p2, ds.on);
                    ds.distance = f64_or(&p2, "distance", ds.distance);
                    ds.angle = f64_or(&p2, "angle", ds.angle);
                    ds.global_light = p2.get("globalLight").and_then(Value::as_bool).unwrap_or(ds.global_light);
                    ds.opacity = f64_or(&p2, "opacity", ds.opacity as f64) as f32;
                    ds.size = f64_or(&p2, "size", ds.size);
                    ds.spread = f64_or(&p2, "spread", ds.spread);
                    ds.noise = noise.unwrap_or(ds.noise);
                    if let Some(c) = str_param(&p2, "color") {
                        ds.color = c.into();
                    }
                    if let Some(m) = mode {
                        ds.mode = m;
                    }
                    ds.knockout = knockout.unwrap_or(ds.knockout);
                    ds.honors_effects = honors_effects.unwrap_or(ds.honors_effects);
                })
            }
        ),
        cmd!(
            "object.innerShadow",
            "Inner Shadow",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), distance? (points, 0 to 1000), angle?, globalLight?: bool, opacity?, size? (points, 0 to 144), choke? (%), noise? (%), color?, mode?: blend mode, level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                let mode = blend_param(p, "object.innerShadow", "mode")?;
                let noise = number_param(p, "object.innerShadow", "noise")?;
                numbers(p, "object.innerShadow", &["distance", "angle", "opacity", "size", "choke"])?;
                let p2 = p.clone();
                set_effects(s, p, "object.innerShadow", move |fx| {
                    let e = &mut fx.inner_shadow;
                    e.on = turned(&p2, e.on);
                    e.distance = f64_or(&p2, "distance", e.distance);
                    e.angle = f64_or(&p2, "angle", e.angle);
                    e.global_light = p2.get("globalLight").and_then(Value::as_bool).unwrap_or(e.global_light);
                    e.opacity = f64_or(&p2, "opacity", e.opacity as f64) as f32;
                    e.size = f64_or(&p2, "size", e.size);
                    e.choke = f64_or(&p2, "choke", e.choke);
                    e.noise = noise.unwrap_or(e.noise);
                    if let Some(c) = str_param(&p2, "color") {
                        e.color = c.into();
                    }
                    if let Some(m) = mode {
                        e.mode = m;
                    }
                })
            }
        ),
        cmd!(
            "object.outerGlow",
            "Outer Glow",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), opacity?, size? (points, 0 to 144), spread? (%), noise? (%), color?, mode?: blend mode (screen…), technique?: softer|precise, level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                let mode = blend_param(p, "object.outerGlow", "mode")?;
                let noise = number_param(p, "object.outerGlow", "noise")?;
                numbers(p, "object.outerGlow", &["opacity", "size", "spread"])?;
                let technique: Option<GlowTechnique> = choice_param(p, "object.outerGlow", "technique", "glow technique")?;
                let p2 = p.clone();
                set_effects(s, p, "object.outerGlow", move |fx| {
                    let e = &mut fx.outer_glow;
                    e.technique = technique.unwrap_or(e.technique);
                    e.on = turned(&p2, e.on);
                    e.opacity = f64_or(&p2, "opacity", e.opacity as f64) as f32;
                    e.size = f64_or(&p2, "size", e.size);
                    e.spread = f64_or(&p2, "spread", e.spread);
                    e.noise = noise.unwrap_or(e.noise);
                    if let Some(c) = str_param(&p2, "color") {
                        e.color = c.into();
                    }
                    if let Some(m) = mode {
                        e.mode = m;
                    }
                })
            }
        ),
        cmd!(
            "object.innerGlow",
            "Inner Glow",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), opacity?, size? (points, 0 to 144), choke? (%), noise? (%), center?: bool (glow from the centre), color?, level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                let noise = number_param(p, "object.innerGlow", "noise")?;
                numbers(p, "object.innerGlow", &["opacity", "size", "choke"])?;
                let p2 = p.clone();
                set_effects(s, p, "object.innerGlow", move |fx| {
                    let e = &mut fx.inner_glow;
                    e.on = turned(&p2, e.on);
                    e.opacity = f64_or(&p2, "opacity", e.opacity as f64) as f32;
                    e.size = f64_or(&p2, "size", e.size);
                    e.choke = f64_or(&p2, "choke", e.choke);
                    e.noise = noise.unwrap_or(e.noise);
                    e.center = p2.get("center").and_then(Value::as_bool).unwrap_or(e.center);
                    if let Some(c) = str_param(&p2, "color") {
                        e.color = c.into();
                    }
                })
            }
        ),
        cmd!(
            "object.bevel",
            "Bevel and Emboss",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), style?: innerBevel|outerBevel|emboss|pillowEmboss, technique?: smooth|chiselSoft|chiselHard, size? (points, 0 to 144), soften? (points, 0 to 144), direction?: up|down, depth? (%, 0 to 1000), angle?, altitude? (degrees, 0 to 90), globalLight?: bool (the angle and altitude are the document's), highlight?, highlightOpacity?, highlightMode?: blend mode (screen…), shadow?, shadowOpacity?, shadowMode?: blend mode (multiply…), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                const ID: &str = "object.bevel";
                let altitude = number_param(p, ID, "altitude")?;
                let technique = technique_param(p, ID)?;
                let (highlight_mode, shadow_mode) = (blend_param(p, ID, "highlightMode")?, blend_param(p, ID, "shadowMode")?);
                numbers(p, ID, &["size", "soften", "depth", "angle", "highlightOpacity", "shadowOpacity"])?;
                let style: Option<BevelStyle> = choice_param(p, ID, "style", "bevel style")?;
                let direction: Option<BevelDirection> = choice_param(p, ID, "direction", "bevel direction")?;
                let p2 = p.clone();
                set_effects(s, p, "object.bevel", move |fx| {
                    let e = &mut fx.bevel;
                    e.style = style.unwrap_or(e.style);
                    e.direction = direction.unwrap_or(e.direction);
                    e.soften = f64_or(&p2, "soften", e.soften);
                    e.on = turned(&p2, e.on);
                    e.size = f64_or(&p2, "size", e.size);
                    e.depth = f64_or(&p2, "depth", e.depth);
                    e.angle = f64_or(&p2, "angle", e.angle);
                    e.global_light = p2.get("globalLight").and_then(Value::as_bool).unwrap_or(e.global_light);
                    e.highlight_opacity = f64_or(&p2, "highlightOpacity", e.highlight_opacity as f64) as f32;
                    e.shadow_opacity = f64_or(&p2, "shadowOpacity", e.shadow_opacity as f64) as f32;
                    e.altitude = altitude.unwrap_or(e.altitude);
                    e.technique = technique.unwrap_or(e.technique);
                    e.highlight_mode = highlight_mode.unwrap_or(e.highlight_mode);
                    e.shadow_mode = shadow_mode.unwrap_or(e.shadow_mode);
                    if let Some(c) = str_param(&p2, "highlight") {
                        e.highlight = c.into();
                    }
                    if let Some(c) = str_param(&p2, "shadow") {
                        e.shadow = c.into();
                    }
                })
            }
        ),
        cmd!(
            "object.satin",
            "Satin",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), opacity?, angle?, distance? (points, 0 to 1000), size? (points, 0 to 144), invert?: bool, color?, mode?: blend mode (multiply…), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                let mode = blend_param(p, "object.satin", "mode")?;
                numbers(p, "object.satin", &["opacity", "angle", "distance", "size"])?;
                let p2 = p.clone();
                set_effects(s, p, "object.satin", move |fx| {
                    let e = &mut fx.satin;
                    e.mode = mode.unwrap_or(e.mode);
                    e.on = turned(&p2, e.on);
                    e.opacity = f64_or(&p2, "opacity", e.opacity as f64) as f32;
                    e.angle = f64_or(&p2, "angle", e.angle);
                    e.distance = f64_or(&p2, "distance", e.distance);
                    e.size = f64_or(&p2, "size", e.size);
                    e.invert = p2.get("invert").and_then(Value::as_bool).unwrap_or(e.invert);
                    if let Some(c) = str_param(&p2, "color") {
                        e.color = c.into();
                    }
                })
            }
        ),
        cmd!(
            "object.directionalFeather",
            "Directional Feather",
            ["Object", "Effects"],
            None,
            "{on?: bool (left out: on with any setting given, else switched), widths?: [top, left, bottom, right] | number (all four; points), choke? (%: how much of the widths stays opaque), noise? (%), shape?: firstEdgeOnly|leadingEdges|allEdges (where a fade starts: at the side of the object's box, at the first edge met going in from the side, or at every edge behind a gap too), angle? (degrees counterclockwise the four directions are turned by), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                const ID: &str = "object.directionalFeather";
                let (noise, choke, angle) = (number_param(p, ID, "noise")?, number_param(p, ID, "choke")?, number_param(p, ID, "angle")?);
                let widths = widths_param(p, ID)?;
                let shape = match p.get("shape") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let name = v.as_str().map_or_else(|| v.to_string(), str::to_string);
                        Some(DirectionalShape::parse(&name).ok_or_else(|| bad(ID, format!("unknown feather shape `{name}`")))?)
                    }
                };
                let p2 = p.clone();
                set_effects(s, p, ID, move |fx| {
                    let e = &mut fx.directional_feather;
                    e.on = turned(&p2, e.on);
                    e.widths = widths.unwrap_or(e.widths);
                    e.noise = noise.unwrap_or(e.noise);
                    e.choke = choke.unwrap_or(e.choke);
                    e.shape = shape.unwrap_or(e.shape);
                    e.angle = angle.unwrap_or(e.angle);
                    if e.on && e.widths.iter().all(|w| *w <= 0.0) {
                        e.widths = [9.0; 4];
                    }
                })
            }
        ),
        cmd!(
            "object.effects",
            "Effects",
            [],
            None,
            "{effects?: {dropShadow?: {on?, color?, opacity?, angle?, globalLight?, distance? (points, 0 to 1000 in every effect), size? (points, 0 to 144 in every effect), spread?, noise?, knockout?: bool, honorsEffects?: bool}, innerShadow?, outerGlow? (its technique?: softer|precise), innerGlow? {on?, color?, opacity?, size?, choke?, noise?, center?, mode? (blend mode: Screen, Multiply, …; Screen by default), technique?: softer|precise}, bevel? {on?, style?: innerBevel|outerBevel|emboss|pillowEmboss, technique?, size?, soften? (points, 0 to 144), direction?: up|down, depth? (%, 0 to 1000), angle?, altitude?, globalLight?, highlight?, highlightOpacity?, highlightMode?, shadow?, shadowOpacity?, shadowMode?}, satin? (its mode? (blend mode)), feather? (width), featherOptions? {choke? (%), corners?: sharp|rounded|diffused, noise?}, directionalFeather? {on?, widths?, choke?, noise?, shape?, angle?}, gradientFeather? {on?, radial?, angle? (without vector: takes the place of a drawn line), start?, end?, midpoint?, stops?: [{location, opacity, midpoint}…] (all 0–1; start and end are the first and last stop's opacity, and with stops can't differ from them), vector? (the line drawn with the tool: [x0, y0, x1, y1])}} (the fields given replace the object's, as the Effects dialog sets them), opacity?: 0..1, blend?, level?: object|fill|stroke|text|graphic (the level effects, opacity and blend go to; with the Type tool and no ids: text), levels?: {object?|fill?|stroke?|text?|graphic?: {effects?, opacity?, blend?}} (several levels at once, each merged as effects, opacity and blend are; not with level or the top-level effects, opacity and blend), isolate?: bool, knockout?: bool (a group's Isolate Blending and Knockout Group, as object.transparencyGroup sets them; objects that aren't groups ignore them), globalLight? (the document's global light angle, as an Angle field with Use Global Light sets it), globalAltitude? (its altitude), ids?} → {changed, warnings: [caution…] (for the levels set, as object.opacity gives them)} — every effect at once, one undo step",
            has_selection_or_text,
            effects_all
        ),
        cmd!(
            "object.clearEffects",
            "Clear Effects",
            ["Object", "Effects"],
            None,
            "{level?: object|fill|stroke|text|graphic|all (all: every level loses its effects and becomes Normal 100 %, the Effects panel's Clear All; without level or levels: all with opaque, else the object level, or text with the Type tool and no ids), levels?: [object|fill|stroke|text|graphic…] (several levels at once, one undo step; not with level; a level no target has is skipped), opaque?: bool (the level also becomes Normal 100 %), ids?} — removes a level's effects (the Effects panel's trash button, for every selected level)",
            has_editable_selection_or_text,
            clear_effects
        ),
        cmd!(
            query "object.levels",
            "Effects Levels",
            [],
            None,
            "{content?: bool (the placed graphic, as a Direct Selection of it; default: the selection's), values?: bool (false leaves out each level's values; default true), ids?} → {count, available: [level…] (the levels every target has, in Effects panel order), levels: [{level, opacity, blend, effects: [name…] (the effects turned on), values: {opacity, blend, effects: {dropShadow: {on, color, …}, …}} (every setting, of effects turned off too, as object.effects takes it for the level in its levels; a setting the targets differ in is left out), isolate, knockout (on the object level when a target is a group: the groups' options, as object.effects takes them), mixed: {opacity, blend, effects, isolate, knockout}}…] (each level a target has; null where the targets differ)}",
            has_selection_or_text,
            levels_info
        ),
        cmd!(
            "object.feather",
            "Basic Feather",
            ["Object", "Effects"],
            None,
            "{width? (points; 0 = off; left out: 9, or with another setting the width the object has), choke? (%: how much of the width stays opaque), corners?: sharp|rounded|diffused, noise? (%), level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), ids?}",
            has_selection_or_text,
            |s, p| {
                const ID: &str = "object.feather";
                let (noise, choke) = (number_param(p, ID, "noise")?, number_param(p, ID, "choke")?);
                let corners: Option<FeatherCorners> = match p.get("corners") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        Some(serde_json::from_value(v.clone()).map_err(|_| bad(ID, format!("unknown corners {v}: sharp, rounded or diffused")))?)
                    }
                };
                let another = noise.is_some() || choke.is_some() || corners.is_some();
                let width = p.get("width").and_then(Value::as_f64);
                set_effects(s, p, ID, move |fx| {
                    fx.feather = match width {
                        Some(w) => w,
                        None if another && fx.feather > 0.0 => fx.feather,
                        None => 9.0,
                    };
                    let options = &mut fx.feather_options;
                    options.noise = noise.unwrap_or(options.noise);
                    options.choke = choke.unwrap_or(options.choke);
                    options.corners = corners.unwrap_or(options.corners);
                })
            }
        ),
        cmd!(
            "object.globalLight",
            "Global Light…",
            ["Object", "Effects"],
            None,
            "{angle? (degrees), altitude? (degrees above the page, 0 to 90)} (at least one) → {angle, altitude} — the light shared by the shadows and bevels that use Global Light",
            has_doc,
            set_global_light
        ),
        cmd!(
            query "document.globalLight",
            "Global Light",
            [],
            None,
            "{} → {angle, altitude}: the light shared by the shadows and bevels that use Global Light, in degrees",
            has_doc,
            |s, _| Ok(light_info(&s.doc()?.doc))
        ),
    ]
}

/// Whether an effect that `was` on or off is on after the command call `p`: as its `on` says; without one, a call that
/// gives a setting turns the effect on and one that gives none switches it.
pub(crate) fn turned(p: &Value, was: bool) -> bool {
    let setting = |(key, v): (&String, &Value)| !v.is_null() && !["on", "level", "ids", "id"].contains(&key.as_str());
    p.get("on").and_then(Value::as_bool).unwrap_or_else(|| !was || p.as_object().is_some_and(|given| given.iter().any(setting)))
}

/// A directional feather's `widths`: one for all four sides, or one each.
fn widths_param(p: &Value, cmd: &str) -> Result<Option<[f64; 4]>> {
    let widths = match p.get("widths") {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v.as_f64().map(|w| [w; 4]).or_else(|| serde_json::from_value(v.clone()).ok()),
    };
    widths.map(Some).ok_or_else(|| bad(cmd, "widths must be a number or [top, left, bottom, right]"))
}

/// The errors for a list of gradient feather stops that is no gradient.
pub(crate) const STOP_COUNT: &str = "a gradient feather needs 2 to 32 stops";
pub(crate) const STOP_NUMBERS: &str = "stops must be finite numbers";
/// The error for a patch whose ends are not those of the stops it gives.
const STOP_ENDS: &str = "gradientFeather.start and end are the opacity of the first and the last of the stops: give those, or leave them out";

/// Reads the gradient feather of `fx`, which is `was` with `patch` merged in, as the patch means it: an angle given
/// without a line takes the place of the line drawn with the tool, and an end given without stops sets the stop there.
/// A list of stops that is no gradient is refused, where one in a file is cut or dropped, and so are ends that differ
/// from the list's; an empty list leaves the two ends.
fn patched_stops(fx: &mut Effects, was: &Effects, patch: &Value) -> std::result::Result<(), String> {
    if let Some(stops) = patch["gradientFeather"]["stops"].as_array().filter(|s| !s.is_empty()) {
        if !FEATHER_STOPS.contains(&stops.len()) {
            return Err(STOP_COUNT.into());
        }
        let mut numbers = stops.iter().filter_map(Value::as_object).flat_map(|s| s.values()).filter_map(Value::as_f64);
        if numbers.any(|n| !(n as f32).is_finite()) {
            return Err(STOP_NUMBERS.into());
        }
        let ends = fx.gradient_feather.opacity_stops();
        let differs = |key: &str, stop: Option<&FeatherStop>| {
            let given = patch["gradientFeather"][key].as_f64().map(|n| n.clamp(0.0, 1.0));
            given.zip(stop).is_some_and(|(n, s)| (n - f64::from(s.opacity)).abs() > 1e-6)
        };
        if differs("start", ends.first()) || differs("end", ends.last()) {
            return Err(STOP_ENDS.into());
        }
    }
    let given = |key: &str| !patch["gradientFeather"][key].is_null();
    if given("angle") && !given("vector") {
        fx.gradient_feather.vector = None;
    }
    fx.gradient_feather.follow_ends(&was.gradient_feather);
    Ok(())
}

/// `patch` merged into `base`: objects field by field (recursively), anything else replaced.
fn merge_json(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                merge_json(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (b, p) => *b = p.clone(),
    }
}

/// `effects` with the settings `patch` gives replaced, each new value kept in its range, or an error naming the first
/// setting whose value can't be read. A value past what can be entered is new unless `effects` or `source`, the
/// effects the patch was made from, has it ([`Effects::sanitized_over`]).
pub(crate) fn patched_effects(effects: &Effects, patch: &Value, source: Option<&Effects>) -> std::result::Result<Effects, String> {
    let mut base = serde_json::to_value(effects).map_err(|e| e.to_string())?;
    // An effect at its defaults is left out of the serialized form. Put back whole, a patch that names some of its
    // settings leaves it the others: read alone, a missing key can stand for what an earlier build meant by leaving it
    // out (a shadow's mode, a bevel's Use Global Light), not for the default.
    let whole = [
        ("innerShadow", serde_json::to_value(&effects.inner_shadow)),
        ("outerGlow", serde_json::to_value(&effects.outer_glow)),
        ("innerGlow", serde_json::to_value(&effects.inner_glow)),
        ("bevel", serde_json::to_value(&effects.bevel)),
        ("satin", serde_json::to_value(&effects.satin)),
        ("featherOptions", serde_json::to_value(&effects.feather_options)),
        ("directionalFeather", serde_json::to_value(&effects.directional_feather)),
        ("gradientFeather", serde_json::to_value(&effects.gradient_feather)),
    ];
    if let Some(all) = base.as_object_mut() {
        for (key, now) in whole {
            all.entry(key).or_insert(now.map_err(|e| e.to_string())?);
        }
    }
    let mut merged = base.clone();
    merge_json(&mut merged, patch);
    let mut fx: Effects = serde_json::from_value(merged).map_err(|e| unread_setting(&base, patch).unwrap_or_else(|| format!("effects: {e}")))?;
    patched_stops(&mut fx, effects, patch)?;
    let stored: Vec<&Effects> = std::iter::once(effects).chain(source).collect();
    fx.sanitized_over(&stored)
}

/// Which setting of `patch` can't be read over the effects `base`, and why: "bevel.altitude must be a finite number".
fn unread_setting(base: &Value, patch: &Value) -> Option<String> {
    // An object in the patch is a group of settings only where `base` has one; anywhere else it is a setting's value.
    fn settings<'a>(base: Option<&Value>, v: &'a Value, path: &mut Vec<&'a str>, out: &mut Vec<(Vec<&'a str>, &'a Value)>) {
        let (Some(group), Some(fields)) = (base.and_then(Value::as_object), v.as_object()) else { return out.push((path.clone(), v)) };
        for (key, v) in fields {
            path.push(key);
            settings(group.get(key), v, path, out);
            path.pop();
        }
    }
    let error = |path: &[&str], v: Value| {
        let one = path.iter().rev().fold(v, |v, key| Value::Object([((*key).to_owned(), v)].into_iter().collect()));
        let mut merged = base.clone();
        merge_json(&mut merged, &one);
        serde_json::from_value::<Effects>(merged).err()
    };
    let mut all = Vec::new();
    settings(Some(base), patch, &mut Vec::new(), &mut all);
    all.into_iter().find_map(|(path, v)| {
        let why = error(&path, v.clone())?;
        let name = path.join(".");
        Some(if error(&path, json!(1.0)).is_none() { format!("{name} must be a finite number") } else { format!("{name}: {why}") })
    })
}

/// One level's edit in `object.effects`: an effects patch, merged into the level's effects as the
/// Effects dialog sets them, and the opacity and blend to give the level.
struct LevelPatch {
    effects: Option<Value>,
    opacity: Option<f32>,
    blend: Option<BlendMode>,
}

impl LevelPatch {
    fn read(p: &Value) -> Result<LevelPatch> {
        const ID: &str = "object.effects";
        let effects = match p.get("effects") {
            None | Some(Value::Null) => None,
            Some(v @ Value::Object(_)) => Some(v.clone()),
            Some(_) => return Err(bad(ID, "effects must be an object")),
        };
        let opacity = match p.get("opacity") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_f64().filter(|o| o.is_finite()).ok_or_else(|| bad(ID, "opacity must be a number"))?.clamp(0.0, 1.0) as f32),
        };
        let blend = match p.get("blend") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_str().ok_or_else(|| bad(ID, "blend must be a string"))?;
                Some(BlendMode::parse(raw).ok_or_else(|| bad(ID, format!("unknown blend mode `{raw}`")))?)
            }
        };
        Ok(LevelPatch { effects, opacity, blend })
    }

    fn is_empty(&self) -> bool {
        self.effects.is_none() && self.opacity.is_none() && self.blend.is_none()
    }

    fn apply(&self, t: &mut Transparency) -> Result<()> {
        if let Some(patch) = &self.effects {
            t.effects = patched_effects(&t.effects, patch, None).map_err(|m| bad("object.effects", m))?;
        }
        if let Some(o) = self.opacity {
            t.opacity = o;
        }
        if let Some(b) = self.blend {
            t.blend = b;
        }
        Ok(())
    }
}

fn effects_all(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.effects";
    let top = LevelPatch::read(p)?;
    // The document's global light, changed from an Angle or Altitude field with Use Global Light on.
    let (angle, altitude) = light_params(p, ID, "globalLight", "globalAltitude")?;
    let group_options = GroupOptions::checked(p, ID)?;
    let (ids, patches) = match p.get("levels") {
        None | Some(Value::Null) => {
            let (level, ids) = level_targets(s, p, ID)?;
            (ids, vec![(level, top)])
        }
        Some(Value::Object(given)) => {
            if !matches!(p.get("level"), None | Some(Value::Null)) {
                return Err(bad(ID, "give level or levels, not both"));
            }
            if !top.is_empty() {
                return Err(bad(ID, "with levels, give effects, opacity and blend inside each level"));
            }
            let mut patches = Vec::new();
            for (name, v) in given {
                let level = Level::parse(name).ok_or_else(|| bad(ID, format!("unknown level `{name}`")))?;
                // `Fill` and `fill` name one level: two patches would each start from its old value.
                if patches.iter().any(|(l, _)| *l == level) {
                    return Err(bad(ID, format!("level `{}` given twice", level.id())));
                }
                if !v.is_object() {
                    return Err(bad(ID, format!("levels.{name} must be an object")));
                }
                patches.push((level, LevelPatch::read(v)?));
            }
            let ids = level_objects(s, p, ID)?;
            let d = &s.doc()?.doc;
            for (level, _) in &patches {
                with_level(d, &ids, *level, ID)?;
            }
            (ids, patches)
        }
        Some(_) => return Err(bad(ID, "levels must be an object")),
    };
    let d = &s.doc()?.doc;
    let angle = angle.filter(|a| *a != d.settings.global_light);
    let altitude = altitude.filter(|a| *a != d.settings.global_altitude);
    // Objects the call only names for the group options, which they don't take, aren't counted.
    let options_only = group_options.any() && angle.is_none() && altitude.is_none() && patches.iter().all(|(_, patch)| patch.is_empty());
    let mut changes = Vec::new();
    let mut groups = Vec::new();
    let mut written = Vec::new();
    let mut changed = 0;
    for id in &ids {
        let Some(it) = d.item(*id) else { continue };
        if it.locked {
            continue;
        }
        let takes_options = group_options.any() && it.is_group();
        if takes_options && group_options.changes(it) {
            groups.push(*id);
        }
        let mut has_level = false;
        for (level, patch) in &patches {
            let Some(was) = it.transparency(*level) else { continue };
            has_level = true;
            written.push((*id, *level));
            let mut t = was.clone();
            patch.apply(&mut t)?;
            if t != was {
                changes.push((*id, *level, t));
            }
        }
        changed += usize::from(takes_options || (has_level && !options_only));
    }
    let result = json!({"changed": changed});
    if changes.is_empty() && groups.is_empty() && angle.is_none() && altitude.is_none() {
        return with_warnings(result, s, &written);
    }
    s.edit(|d, _| {
        if let Some(a) = angle {
            d.settings.global_light = a;
        }
        if let Some(a) = altitude {
            d.settings.global_altitude = a;
        }
        for (id, level, t) in changes {
            if let Some(it) = d.item_mut(id) {
                it.set_transparency(level, t);
            }
        }
        for id in groups {
            if let Some(it) = d.item_mut(id) {
                group_options.apply(it);
            }
        }
        Ok(())
    })?;
    with_warnings(result, s, &written)
}

/// The `level` a transparency command names, or None when it names none.
fn level_param(p: &Value, cmd: &str) -> Result<Option<Level>> {
    match p.get("level") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let raw = v.as_str().ok_or_else(|| bad(cmd, "level must be a string"))?;
            Level::parse(raw).map(Some).ok_or_else(|| bad(cmd, format!("unknown level `{raw}`")))
        }
    }
}

/// A call that names no objects while the Type tool has a caret or selected text and no object is
/// selected: transparency commands then act on the frames showing that text, on their Text level
/// unless the call names another.
fn from_type_tool(s: &Session, p: &Value) -> bool {
    crate::cmd::ids_param(p, "ids").is_none()
        && crate::cmd::id_param(p, "id").is_none()
        && s.doc().is_ok_and(|st| st.selection.items.is_empty() && st.selection.text.is_some())
}

/// An error when `ids` is present but not a list of object ids, or `id` is present but not an
/// object id: a malformed selector must not read as absent and fall back to the Type-tool target.
/// An empty `ids` list is valid and names nothing.
fn check_selector(p: &Value, cmd: &str) -> Result<()> {
    if let Some(v) = p.get("ids") {
        if !v.as_array().is_some_and(|a| a.iter().all(|x| x.as_u64().is_some())) {
            return Err(bad(cmd, format!("ids must be a list of object ids, not {v}")));
        }
    } else if let Some(v) = p.get("id")
        && v.as_u64().is_none()
    {
        return Err(bad(cmd, format!("id must be an object id, not {v}")));
    }
    Ok(())
}

/// The objects a transparency command acts on: the named or selected objects, or with the Type
/// tool every frame that shows part of the selected text (a caret: the frame it is drawn in).
fn level_objects(s: &Session, p: &Value, cmd: &str) -> Result<Vec<ItemId>> {
    check_selector(p, cmd)?;
    if from_type_tool(s, p) { Ok(text_frame_options_frames(s)) } else { targets(s, p) }
}

/// The targets among `ids` that have `level`, or the error naming the level when none has it.
fn with_level(d: &Document, ids: &[ItemId], level: Level, cmd: &str) -> Result<Vec<ItemId>> {
    let kept: Vec<ItemId> = ids.iter().copied().filter(|id| d.item(*id).is_some_and(|it| it.transparency(level).is_some())).collect();
    if kept.is_empty() && !ids.is_empty() {
        return Err(bad(cmd, format!("the selection has no {} level", level.label())));
    }
    Ok(kept)
}

/// The level a transparency command acts on (its `level`, else Text from the Type tool, else
/// Object) and the targets that have it.
fn level_targets(s: &Session, p: &Value, cmd: &str) -> Result<(Level, Vec<ItemId>)> {
    check_selector(p, cmd)?;
    let level = level_param(p, cmd)?.unwrap_or(if from_type_tool(s, p) { Level::Text } else { Level::Object });
    let ids = level_objects(s, p, cmd)?;
    let ids = with_level(&s.doc()?.doc, &ids, level, cmd)?;
    Ok((level, ids))
}

/// The new transparency of `level` on each of `ids` that `f` changes.
fn level_changes(
    d: &Document,
    ids: &[ItemId],
    level: Level,
    f: impl Fn(&mut Transparency) -> Result<()>,
) -> Result<Vec<(ItemId, Level, Transparency)>> {
    let mut changes = Vec::new();
    for id in ids {
        let Some(was) = d.item(*id).and_then(|it| it.transparency(level)) else { continue };
        let mut t = was.clone();
        f(&mut t)?;
        if t != was {
            changes.push((*id, level, t));
        }
    }
    Ok(changes)
}

/// Writes `changes` in one edit (one undo step) and reports `changed`. With no changes nothing is
/// written, so no undo step is made.
fn write_levels(s: &mut Session, changes: Vec<(ItemId, Level, Transparency)>, changed: usize) -> Result<Value> {
    if changes.is_empty() {
        return Ok(json!({"changed": changed}));
    }
    s.edit(|d, _| {
        for (id, level, t) in changes {
            if let Some(it) = d.item_mut(id) {
                it.set_transparency(level, t);
            }
        }
        Ok(json!({"changed": changed}))
    })
}

/// `object.clearEffects`: a level's effects go, or each listed level's with `levels`, or with
/// `level: "all"` (or `opaque` and no level) every level's effects go and every level becomes
/// Normal 100 %.
fn clear_effects(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.clearEffects";
    let opaque = bool_or(p, "opaque", false);
    let listed = p.get("levels").filter(|v| !v.is_null());
    let all = listed.is_none()
        && match p.get("level") {
            None | Some(Value::Null) => opaque,
            Some(Value::String(l)) => l.eq_ignore_ascii_case("all"),
            Some(_) => false,
        };
    let (levels, ids) = if all {
        (Level::ALL.to_vec(), level_objects(s, p, ID)?)
    } else if let Some(listed) = listed {
        if p.get("level").is_some_and(|v| !v.is_null()) {
            return Err(bad(ID, "give level or levels, not both"));
        }
        let raw = listed.as_array().ok_or_else(|| bad(ID, "levels must be an array of level names"))?;
        let mut levels = Vec::new();
        for v in raw {
            let level = level_param(&json!({"level": v}), ID)?.ok_or_else(|| bad(ID, "levels must be an array of level names"))?;
            if !levels.contains(&level) {
                levels.push(level);
            }
        }
        let first = *levels.first().ok_or_else(|| bad(ID, "levels must name at least one level"))?;
        let ids = level_objects(s, p, ID)?;
        let d = &s.doc()?.doc;
        // A listed level no target has is skipped; with none of them anywhere, the first one's error.
        if !levels.iter().any(|l| ids.iter().any(|id| d.item(*id).is_some_and(|it| it.transparency(*l).is_some()))) {
            with_level(d, &ids, first, ID)?;
        }
        (levels, ids)
    } else {
        let (level, ids) = level_targets(s, p, ID)?;
        (vec![level], ids)
    };
    let d = &s.doc()?.doc;
    let mut changes = Vec::new();
    let mut changed = 0;
    for id in &ids {
        // Locked objects, in a locked group or on a locked layer too, keep their effects, as with
        // `object.effects`.
        if path_editable(d, *id, ID).is_err() {
            continue;
        }
        let Some(it) = d.item(*id) else { continue };
        let before = changes.len();
        for level in &levels {
            let Some(was) = it.transparency(*level) else { continue };
            let mut t = Transparency { effects: Effects::default(), ..was.clone() };
            if all || opaque {
                t.opacity = 1.0;
                t.blend = BlendMode::Normal;
            }
            if t != was {
                changes.push((*id, *level, t));
            }
        }
        changed += usize::from(changes.len() > before);
    }
    write_levels(s, changes, changed)
}

/// The names of the effects turned on, as the `Effects` fields are called.
fn effect_names(fx: &Effects) -> Vec<&'static str> {
    [
        ("dropShadow", fx.drop_shadow.on),
        ("innerShadow", fx.inner_shadow.on),
        ("outerGlow", fx.outer_glow.on),
        ("innerGlow", fx.inner_glow.on),
        ("bevel", fx.bevel.on),
        ("satin", fx.satin.on),
        ("feather", fx.feather > 0.0),
        ("directionalFeather", fx.directional_feather.on),
        ("gradientFeather", fx.gradient_feather.on),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect()
}

/// Leaves in `a` the settings that `b` has with the same value, groups of settings compared setting by setting.
fn keep_equal(a: &mut Value, b: &Value) {
    let (Value::Object(a), Value::Object(b)) = (a, b) else { return };
    a.retain(|key, v| match b.get(key) {
        Some(other) if v.is_object() && other.is_object() => {
            keep_equal(v, other);
            true
        }
        other => other == Some(&*v),
    });
}

/// The settings `ts` share, as `object.effects` takes them for one of its `levels`. Set again on the objects they come
/// from, they change none of them.
fn shared_values(ts: &[Transparency]) -> Value {
    let values = |t: &Transparency| json!({"opacity": t.opacity, "blend": t.blend, "effects": t.effects.settings()});
    let Some((first, rest)) = ts.split_first() else { return Value::Null };
    let mut shared = values(first);
    for t in rest.iter().filter(|t| *t != first) {
        keep_equal(&mut shared, &values(t));
    }
    // An angle set without a line removes the line an object has, so it goes when their lines differ.
    if let Some(feather) = shared["effects"]["gradientFeather"].as_object_mut()
        && !feather.contains_key("vector")
    {
        feather.remove("angle");
    }
    shared
}

/// `object.levels`: each level's opacity, blend and effects across the targets, null where they
/// differ, and the values they share.
fn levels_info(s: &mut Session, p: &Value) -> Result<Value> {
    let ids = level_objects(s, p, "object.levels")?;
    let st = s.doc()?;
    let content = p.get("content").and_then(Value::as_bool).unwrap_or(st.selection.content);
    let with_values = bool_or(p, "values", true);
    let items: Vec<&Item> = ids.iter().filter_map(|id| st.doc.item(*id)).collect();
    let groups: Vec<&Item> = items.iter().copied().filter(|it| it.is_group()).collect();
    let mut available: Vec<Level> = items.first().map(|it| it.levels_available(content).to_vec()).unwrap_or_default();
    for it in &items {
        let has = it.levels_available(content);
        available.retain(|l| has.contains(l));
    }
    let levels: Vec<Value> = Level::ALL
        .into_iter()
        .filter_map(|level| {
            let ts: Vec<Transparency> = items.iter().filter_map(|it| it.transparency(level)).collect();
            let first = ts.first()?;
            let (lo, hi) = ts.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), t| (lo.min(t.opacity), hi.max(t.opacity)));
            // Values closer than 0.0005 count as one.
            let opacity_mixed = hi - lo > 0.0005;
            let blend_mixed = ts.iter().any(|t| t.blend != first.blend);
            let names = effect_names(&first.effects);
            let effects_mixed = ts.iter().any(|t| effect_names(&t.effects) != names);
            let opacity = (f64::from(first.opacity) * 10_000.0).round() / 10_000.0;
            let mut row = json!({
                "level": level.id(),
                "opacity": if opacity_mixed { Value::Null } else { json!(opacity) },
                "blend": if blend_mixed { Value::Null } else { serde_json::to_value(first.blend).unwrap_or(Value::Null) },
                "effects": if effects_mixed { Value::Null } else { json!(names) },
                "mixed": {"opacity": opacity_mixed, "blend": blend_mixed, "effects": effects_mixed},
            });
            if with_values {
                row["values"] = shared_values(&ts);
            }
            if level == Level::Object
                && let Some(group) = groups.first()
            {
                let options: [(&str, fn(&Item) -> bool); 2] = [("isolate", |it| it.isolate), ("knockout", |it| it.knockout)];
                for (key, option) in options {
                    let on = option(group);
                    let mixed = groups.iter().any(|it| option(it) != on);
                    row[key] = if mixed { Value::Null } else { json!(on) };
                    row["mixed"][key] = json!(mixed);
                }
            }
            Some(row)
        })
        .collect();
    Ok(json!({"count": items.len(), "available": available.iter().map(|l| l.id()).collect::<Vec<_>>(), "levels": levels}))
}

/// Edits the effects of the call's level on its targets. A value that isn't a finite number is
/// refused; the others `f` sets are clamped to their ranges.
fn set_effects(s: &mut Session, p: &Value, cmd: &'static str, f: impl Fn(&mut Effects)) -> Result<Value> {
    let (level, ids) = level_targets(s, p, cmd)?;
    let d = &s.doc()?.doc;
    let changes = level_changes(d, &ids, level, |t| {
        let was = t.effects.clone();
        f(&mut t.effects);
        t.effects = std::mem::take(&mut t.effects).sanitized_over(&[&was]).map_err(|m| bad(cmd, m))?;
        Ok(())
    })?;
    write_levels(s, changes, ids.len())
}

/// The blend mode `key` names ("multiply", "screen", or as saved): `None` when it is omitted or null, an error when
/// it names no blend mode.
fn blend_param(p: &Value, cmd: &str, key: &str) -> Result<Option<BlendMode>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .and_then(BlendMode::parse)
            .or_else(|| serde_json::from_value(v.clone()).ok())
            .map(Some)
            .ok_or_else(|| bad(cmd, format!("unknown blend mode {v}"))),
    }
}

/// The number `key` gives: `None` when it is omitted or null, an error when it is not a finite number.
fn number_param(p: &Value, cmd: &str, key: &str) -> Result<Option<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| bad(cmd, format!("{key} must be a finite number"))),
    }
}

/// A bevel's `technique`, read as [`blend_param`] reads a blend mode.
fn technique_param(p: &Value, cmd: &str) -> Result<Option<BevelTechnique>> {
    match p.get("technique") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(cmd, format!("unknown technique {v}: smooth, chiselSoft or chiselHard")))
        }
    }
}

/// The global light the call gives under the keys `angle` and `altitude`, each within its range.
fn light_params(p: &Value, cmd: &str, angle: &str, altitude: &str) -> Result<(Option<f64>, Option<f64>)> {
    Ok((number_param(p, cmd, angle)?.map(wrap_angle), number_param(p, cmd, altitude)?.map(|a| a.clamp(0.0, 90.0))))
}

/// `document.globalLight`, and what `object.globalLight` answers.
fn light_info(d: &Document) -> Value {
    json!({"angle": d.settings.global_light, "altitude": d.settings.global_altitude})
}

/// `object.globalLight`: the angle, the altitude or both, in one undo step.
fn set_global_light(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.globalLight";
    let (angle, altitude) = light_params(p, ID, "angle", "altitude")?;
    if angle.is_none() && altitude.is_none() {
        return Err(bad(ID, "give angle or altitude"));
    }
    s.edit(|d, _| {
        let light = &mut d.settings;
        light.global_light = angle.unwrap_or(light.global_light);
        light.global_altitude = altitude.unwrap_or(light.global_altitude);
        Ok(light_info(d))
    })
}

/// Refuses a call whose setting under one of `keys` is given (not null) and is no number.
fn numbers(p: &Value, cmd: &str, keys: &[&str]) -> Result<()> {
    let effect = cmd.strip_prefix("object.").unwrap_or(cmd);
    match keys.iter().find(|k| p.get(**k).is_some_and(|v| !v.is_null() && v.as_f64().is_none_or(|n| !n.is_finite()))) {
        Some(key) => Err(bad(cmd, format!("{effect}.{key} must be a finite number"))),
        None => Ok(()),
    }
}

/// The flag `key` gives, None when it is left out. Null is refused: a flag has no third state to go back to.
fn flag_param(p: &Value, cmd: &str, key: &str) -> Result<Option<bool>> {
    p.get(key).map(|v| v.as_bool().ok_or_else(|| bad(cmd, format!("{key} must be true or false")))).transpose()
}

/// The choice `key` names, as it is saved; None when it is left out or null. `what` names the choice in the error
/// for any other value.
fn choice_param<T: serde::de::DeserializeOwned>(p: &Value, cmd: &str, key: &str, what: &str) -> Result<Option<T>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| {
            let given = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
            bad(cmd, format!("unknown {what} `{given}`"))
        }),
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;

    /// The shadow and glow commands take a blend mode by name.
    #[test]
    fn shadow_and_glow_commands_take_a_blend_mode() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [72, 72, 172, 172]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "mode": "screen", "ids": [id]})).unwrap();
        s.execute("object.innerShadow", &json!({"on": true, "mode": "overlay", "ids": [id]})).unwrap();
        s.execute("object.outerGlow", &json!({"on": true, "mode": "normal", "ids": [id]})).unwrap();
        let fx = s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.clone();
        assert_eq!(fx.drop_shadow.mode, BlendMode::Screen);
        assert_eq!(fx.inner_shadow.mode, BlendMode::Overlay);
        assert_eq!(fx.outer_glow.mode, BlendMode::Normal);
        let before = s.doc().unwrap().doc.clone();
        for cmd in ["object.dropShadow", "object.innerShadow", "object.outerGlow"] {
            for mode in [json!("multply"), json!(3)] {
                let e = s.execute(cmd, &json!({"on": true, "mode": mode, "ids": [id]})).unwrap_err();
                assert!(e.to_string().contains("unknown blend mode"), "{cmd}: {e}");
            }
        }
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc), "nothing changed");
        s.execute("object.dropShadow", &json!({"mode": null, "ids": [id]})).unwrap();
        assert_eq!(s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.drop_shadow.mode, BlendMode::Screen, "null keeps the mode");
    }

    #[test]
    fn global_light_moves_shadows_that_use_it() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let a = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "angle": 45, "ids": [a]})).unwrap();
        let angle = |s: &Session| {
            let d = &s.doc().unwrap().doc;
            let ds = &d.item(ItemId(a)).unwrap().effects.drop_shadow;
            d.light_angle(ds.angle, ds.global_light)
        };
        s.execute("object.globalLight", &json!({"angle": 200})).unwrap();
        assert_eq!(angle(&s), 45.0, "own angle");
        s.execute("object.dropShadow", &json!({"globalLight": true, "on": true, "ids": [a]})).unwrap();
        assert_eq!(angle(&s), -160.0, "normalised to -180..180");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(angle(&s), 45.0);
    }

    /// The Effects dialog's Angle with Use Global Light on changes the global light, with the
    /// effects, in one undo step.
    #[test]
    fn effects_sets_the_global_light_with_the_effects() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let a = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let b = s.execute("frame.create", &json!({"rect": [60, 10, 90, 50]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "globalLight": true, "ids": [b]})).unwrap();
        let before = s.doc().unwrap().doc.settings.global_light;
        s.execute("object.effects", &json!({"ids": [a], "effects": {"dropShadow": {"on": true, "globalLight": true}}, "globalLight": 30})).unwrap();
        let d = &s.doc().unwrap().doc;
        assert_eq!(d.settings.global_light, 30.0);
        let other = &d.item(ItemId(b)).unwrap().effects.drop_shadow;
        assert_eq!(d.light_angle(other.angle, other.global_light), 30.0, "every shadow on Global Light follows");
        assert!(s.execute("object.effects", &json!({"ids": [a], "globalLight": "up"})).is_err());
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.settings.global_light, before, "one undo step");
    }

    /// The global light has an angle and an altitude, set together or alone in one undo step; a call that gives
    /// neither, or no number, changes nothing.
    #[test]
    fn the_global_light_has_an_angle_and_an_altitude() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let light = |s: &mut Session| s.execute("document.globalLight", &json!({})).unwrap();
        let undo = |s: &Session| s.doc().unwrap().history.undo.len();
        let (start, steps) = (light(&mut s), undo(&s));
        for (p, why) in [
            (json!({}), "give angle or altitude"),
            (json!({"altitude": "x"}), "altitude must be a finite number"),
            (json!({"angle": 10, "altitude": "x"}), "altitude must be a finite number"),
        ] {
            let e = s.execute("object.globalLight", &p).unwrap_err().to_string();
            assert!(e.contains(why), "{p}: {e}");
        }
        assert_eq!((light(&mut s), undo(&s)), (start.clone(), steps));
        s.execute("object.globalLight", &json!({"angle": 30, "altitude": 45})).unwrap();
        assert_eq!((light(&mut s), undo(&s)), (json!({"angle": 30.0, "altitude": 45.0}), steps + 1));
        // One of them leaves the other; past straight above it stops there.
        s.execute("object.globalLight", &json!({"altitude": 95})).unwrap();
        assert_eq!(light(&mut s), json!({"angle": 30.0, "altitude": 90.0}));
        // The Effects dialog sets it with a bevel's effects, in the same step.
        let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let steps = undo(&s);
        s.execute("object.effects", &json!({"ids": [id], "effects": {"bevel": {"on": true}}, "globalAltitude": 20})).unwrap();
        assert_eq!((light(&mut s)["altitude"].clone(), undo(&s)), (json!(20.0), steps + 1));
        for _ in 0..4 {
            s.execute("edit.undo", &json!({})).unwrap();
        }
        assert_eq!(light(&mut s), start);
    }

    /// A patch changes the settings it names and no other: a bevel keeps the light of its own through an unrelated edit.
    #[test]
    fn a_patch_leaves_every_other_setting_alone() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let effects = |s: &Session| s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.clone();
        s.execute("object.bevel", &json!({"on": true, "altitude": 10, "globalLight": false, "ids": [id]})).unwrap();
        let mut want = effects(&s);
        s.execute("object.effects", &json!({"ids": [id], "effects": {"bevel": {"technique": "chiselHard"}}})).unwrap();
        want.bevel.technique = BevelTechnique::ChiselHard;
        assert_eq!(effects(&s), want);
        assert!(!want.bevel.global_light);
    }

    /// Each effect that a patch turns on has the settings that effect starts with, on an object and in a style.
    #[test]
    fn a_patch_turns_an_effect_on_at_its_defaults() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let effects: [(&str, fn(&mut Effects)); 8] = [
            ("dropShadow", |e| e.drop_shadow.on = true),
            ("innerShadow", |e| e.inner_shadow.on = true),
            ("outerGlow", |e| e.outer_glow.on = true),
            ("innerGlow", |e| e.inner_glow.on = true),
            ("bevel", |e| e.bevel.on = true),
            ("satin", |e| e.satin.on = true),
            ("directionalFeather", |e| e.directional_feather.on = true),
            ("gradientFeather", |e| e.gradient_feather.on = true),
        ];
        for (name, turn_on) in effects {
            let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
            let mut want = Effects::default();
            turn_on(&mut want);
            let patch = json!({name: {"on": true}});
            s.execute("object.effects", &json!({"ids": [id], "effects": patch})).unwrap();
            s.execute("style.object.create", &json!({"name": name, "fromSelection": false, "effects": patch})).unwrap();
            let d = &s.doc().unwrap().doc;
            assert_eq!(d.item(ItemId(id)).unwrap().effects, want, "{name}");
            assert_eq!(d.styles.object_effects(name).unwrap(), &want, "a style's {name}");
        }
    }

    /// A frame with its object style's effects still follows the style after an edit and back, whatever angle the file
    /// had: reading the file and running a command spell an angle alike.
    #[test]
    fn a_frame_follows_its_style_after_an_edit_and_back() {
        for angle in [120.0, 33.3, -180.0, 225.0] {
            let mut s = Session::new();
            s.execute("file.new", &json!({})).unwrap();
            let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
            let shadow = json!({"dropShadow": {"on": true, "distance": 5}});
            s.execute("style.object.create", &json!({"name": "Lit", "fromSelection": false, "effects": shadow})).unwrap();
            s.execute("style.object.apply", &json!({"name": "Lit", "ids": [id]})).unwrap();
            s.edit(|d, _| {
                let mut e = d.styles.object_effects("Lit").unwrap().clone();
                e.drop_shadow.angle = angle;
                d.styles_mut().object.iter_mut().find(|o| o.name == "Lit").unwrap().effects = Some(e.clone());
                d.item_mut(ItemId(id)).unwrap().effects = e;
                // As from a file with that angle in it.
                *d = serde_json::from_value(serde_json::to_value(&*d).unwrap()).unwrap();
                Ok(())
            })
            .unwrap();
            for distance in [9, 5] {
                s.execute("object.dropShadow", &json!({"on": true, "distance": distance, "ids": [id]})).unwrap();
            }
            s.execute("style.object.edit", &json!({"name": "Lit", "effects": {"dropShadow": {"size": 1}}})).unwrap();
            assert_eq!(s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.drop_shadow.size, 1.0, "angle {angle}");
        }
    }

    /// A value that can't be read is refused by the name of its setting, and the document is left as it was.
    #[test]
    fn a_bad_effect_value_is_refused_by_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let before = s.doc().unwrap().doc.clone();
        for (patch, name) in [
            (json!({"bevel": {"on": true, "altitude": "high"}}), "bevel.altitude must be a finite number"),
            (json!({"feather": "wide"}), "feather must be a finite number"),
            (json!({"satin": {"opacity": 1e300}}), "satin.opacity must be a finite number"),
            (json!({"innerGlow": {"on": "yes"}}), "innerGlow.on:"),
            (json!({"dropShadow": {"size": 3, "mode": "loud"}}), "dropShadow.mode:"),
            (json!({"directionalFeather": {"widths": [1, 2]}}), "directionalFeather.widths:"),
            (json!({"outerGlow": 5}), "outerGlow:"),
            (json!({"bevel": null}), "bevel:"),
            (json!({"feather": {}}), "feather must be a finite number"),
            (json!({"bevel": {"altitude": {}}}), "bevel.altitude must be a finite number"),
            (json!({"bevel": {"altitude": {"x": 1}}}), "bevel.altitude must be a finite number"),
            (json!({"satin": {"nonsense": {"a": 1}, "size": null}}), "satin.size must be a finite number"),
        ] {
            for call in [json!({"ids": [id], "effects": patch}), json!({"ids": [id], "levels": {"fill": {"effects": patch}}})] {
                let e = s.execute("object.effects", &call).unwrap_err().to_string();
                assert!(e.contains(name), "{patch}: {e}");
            }
        }
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc));
    }

    /// Straight left is one direction with one spelling, however it is given and whichever command sets it.
    #[test]
    fn half_a_turn_is_stored_one_way() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let mut stored = Vec::new();
        for angle in [180, -180, 540] {
            s.execute("object.globalLight", &json!({"angle": angle})).unwrap();
            s.execute("object.bevel", &json!({"on": true, "angle": angle, "ids": [id]})).unwrap();
            s.execute("object.effects", &json!({"ids": [id], "effects": {"dropShadow": {"angle": angle}}})).unwrap();
            let d = &s.doc().unwrap().doc;
            let e = &d.item(ItemId(id)).unwrap().effects;
            stored.extend([d.settings.global_light, e.bevel.angle, e.drop_shadow.angle]);
        }
        assert!(stored.iter().all(|a| *a == 180.0), "{stored:?}");
    }

    /// Noise, and a bevel's altitude, technique and blend modes, through the single-effect commands: kept in range,
    /// refused by name when they can't be read, and left alone when not given.
    #[test]
    fn the_effect_commands_take_noise_and_the_bevels_shading() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        // Basic Feather is on by its width; the others would switch off in the call whose only setting is null.
        let call = |cmd: &str, noise: Value| {
            let mut p = json!({"noise": noise, "ids": [id]});
            if cmd != "object.feather" {
                p["on"] = json!(true);
            }
            p
        };
        let noises: [(&str, fn(&Effects) -> f64); 6] = [
            ("object.dropShadow", |e| e.drop_shadow.noise),
            ("object.innerShadow", |e| e.inner_shadow.noise),
            ("object.outerGlow", |e| e.outer_glow.noise),
            ("object.innerGlow", |e| e.inner_glow.noise),
            ("object.feather", |e| e.feather_options.noise),
            ("object.directionalFeather", |e| e.directional_feather.noise),
        ];
        for (cmd, noise) in noises {
            let now = |s: &Session| noise(&s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects);
            for (given, want) in [(json!(40), 40.0), (json!(150), 100.0), (json!(-5), 0.0), (json!(25), 25.0), (json!(null), 25.0)] {
                s.execute(cmd, &call(cmd, given.clone())).unwrap();
                assert_eq!(now(&s), want, "{cmd} {given}");
            }
            let e = s.execute(cmd, &call(cmd, json!("x"))).unwrap_err().to_string();
            assert!(e.contains("noise must be a finite number") && now(&s) == 25.0, "{cmd}: {e}");
        }
        s.execute("object.feather", &json!({"width": 20, "ids": [id]})).unwrap();
        s.execute("object.feather", &json!({"noise": 10, "ids": [id]})).unwrap();
        assert_eq!(s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.feather, 20.0, "noise alone keeps the width");

        let shading =
            json!({"on": true, "altitude": 120, "technique": "chiselHard", "highlightMode": "overlay", "shadowMode": "normal", "ids": [id]});
        s.execute("object.bevel", &shading).unwrap();
        s.execute("object.bevel", &json!({"on": true, "size": 3, "ids": [id]})).unwrap();
        for bad in [json!({"technique": "carved"}), json!({"altitude": "high"}), json!({"shadowMode": "loud"})] {
            let mut p = bad.clone();
            p["ids"] = json!([id]);
            assert!(s.execute("object.bevel", &p).is_err(), "{bad}");
        }
        let b = s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.bevel.clone();
        assert!(b.on && b.size == 3.0);
        assert_eq!((b.altitude, b.technique), (90.0, BevelTechnique::ChiselHard));
        assert_eq!((b.highlight_mode, b.shadow_mode), (BlendMode::Overlay, BlendMode::Normal));
    }
}

#[cfg(test)]
mod effects_command_tests {
    use designcraft_doc::ItemId;
    use serde_json::json;

    #[test]
    fn effects_set_together_in_one_undo_step_and_keep_what_is_not_given() {
        let mut s = crate::Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "distance": 10, "ids": [id]})).unwrap();
        let undo = s.doc().unwrap().history.undo.len();
        let r = s
            .execute(
                "object.effects",
                &json!({"ids": [id], "opacity": 0.5, "blend": "multiply",
                    "effects": {"innerShadow": {"on": true, "angle": 120, "distance": 7, "size": 7}, "dropShadow": {"size": 9}, "feather": 4}}),
            )
            .unwrap();
        assert_eq!(r["changed"], 1);
        let st = s.doc().unwrap();
        assert_eq!(st.history.undo.len(), undo + 1, "one undo step");
        let it = st.doc.item(ItemId(id)).unwrap();
        let e = &it.effects;
        assert!(e.inner_shadow.on && e.inner_shadow.angle == 120.0 && e.inner_shadow.size == 7.0);
        assert_eq!(e.inner_shadow.mode, designcraft_color::BlendMode::Multiply, "a patch without a mode keeps the default");
        assert!(e.drop_shadow.on && e.drop_shadow.distance == 10.0 && e.drop_shadow.size == 9.0, "untouched fields stay");
        assert_eq!((e.feather, it.opacity, it.blend), (4.0, 0.5, designcraft_color::BlendMode::Multiply));
        // Out of range values are kept in range; garbage changes nothing.
        s.execute("object.effects", &json!({"ids": [id], "effects": {"outerGlow": {"on": true, "opacity": 3, "spread": 400, "size": -5}}})).unwrap();
        let og = s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.outer_glow.clone();
        assert_eq!((og.opacity, og.spread, og.size), (1.0, 100.0, 0.0));
        assert_eq!(og.mode, designcraft_color::BlendMode::Screen);
        s.execute("object.effects", &json!({"ids": [id], "effects": {"gradientFeather": {"on": true, "midpoint": 0.87}}})).unwrap();
        assert!((s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.gradient_feather.midpoint - 0.87).abs() < 1e-6);
        s.execute("object.effects", &json!({"ids": [id], "effects": {"gradientFeather": {"midpoint": 2.5}}})).unwrap();
        assert_eq!(s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.gradient_feather.midpoint, 0.87);
        s.execute("object.effects", &json!({"ids": [id], "effects": {"gradientFeather": {"midpoint": -0.5}}})).unwrap();
        assert_eq!(s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.gradient_feather.midpoint, 0.13);
        let before = s.doc().unwrap().doc.clone();
        for bad in [
            json!({"effects": {"dropShadow": {"distance": "far"}}}),
            json!({"effects": {"gradientFeather": {"midpoint": 1e100}}}),
            json!({"effects": 5}),
            json!({"blend": "loud"}),
            json!({"opacity": "x"}),
        ] {
            let mut p = bad.clone();
            p["ids"] = json!([id]);
            assert!(s.execute("object.effects", &p).is_err(), "{bad}");
        }
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc));
    }
}

#[cfg(test)]
mod shadow_and_bevel_option_tests {
    use designcraft_doc::{BevelDirection, BevelStyle, Effects, ItemId};
    use serde_json::json;

    fn effects(s: &crate::Session, id: u64) -> Effects {
        s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.clone()
    }

    /// Values out of range go to their limits; a value of the wrong kind is refused, changes nothing and leaves no
    /// undo step. A setting the call leaves out keeps its value.
    #[test]
    fn effect_commands_clamp_numbers_and_refuse_values_of_the_wrong_kind() {
        let mut s = crate::Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [72, 72, 172, 172]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "size": -3, "spread": 150, "distance": 20000, "knockout": true, "ids": [id]})).unwrap();
        let ds = effects(&s, id).drop_shadow;
        assert_eq!((ds.size, ds.spread, ds.distance, ds.knockout, ds.honors_effects), (0.0, 100.0, 1000.0, true, false));
        s.execute("object.bevel", &json!({"on": true, "style": "emboss", "direction": "down", "soften": 400, "ids": [id]})).unwrap();
        let undo = s.doc().unwrap().history.undo.len();
        s.execute("object.satin", &json!({"on": true, "mode": "screen", "ids": [id]})).unwrap();
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");
        s.execute("object.bevel", &json!({"on": true, "size": 3, "ids": [id]})).unwrap();
        s.execute("object.dropShadow", &json!({"on": true, "honorsEffects": true, "ids": [id]})).unwrap();
        s.execute("object.effects", &json!({"effects": {"satin": {"size": 4}, "bevel": {"depth": 200}}, "ids": [id]})).unwrap();
        let fx = effects(&s, id);
        assert_eq!((fx.bevel.style, fx.bevel.direction, fx.bevel.soften), (BevelStyle::Emboss, BevelDirection::Down, 144.0));
        assert_eq!(fx.satin.mode, designcraft_color::BlendMode::Screen);
        assert!(fx.drop_shadow.knockout && fx.drop_shadow.honors_effects);

        let (before, undo) = (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len());
        for (cmd, params, message) in [
            ("object.dropShadow", json!({"size": "x"}), "dropShadow.size must be a finite number"),
            ("object.dropShadow", json!({"knockout": null}), "knockout must be true or false"),
            ("object.dropShadow", json!({"honorsEffects": 1}), "honorsEffects must be true or false"),
            ("object.outerGlow", json!({"technique": "x"}), "unknown glow technique `x`"),
            ("object.bevel", json!({"style": "x"}), "unknown bevel style `x`"),
            ("object.bevel", json!({"direction": "x"}), "unknown bevel direction `x`"),
            ("object.satin", json!({"mode": "x"}), "unknown blend mode"),
            ("object.effects", json!({"effects": {"dropShadow": {"knockout": null}}}), "effects"),
            ("object.effects", json!({"effects": {"bevel": {"style": "x"}}}), "effects"),
        ] {
            let mut p = params.clone();
            p["ids"] = json!([id]);
            let e = s.execute(cmd, &p).unwrap_err().to_string();
            assert!(e.contains(message), "{cmd} {params}: {e}");
        }
        let st = s.doc().unwrap();
        assert!(std::sync::Arc::ptr_eq(&before, &st.doc) && st.history.undo.len() == undo, "nothing changed");
    }

    /// Values past the limits that a document has stay through commands that don't set them, and in the style that New
    /// Object Style makes of the selected object. Given to another object, they go to their limits.
    #[test]
    fn stored_values_past_the_limits_stay_through_other_edits() {
        let mut s = crate::Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let mut frame = || s.execute("frame.create", &json!({"rect": [72, 72, 172, 172]})).unwrap()["id"].as_u64().unwrap();
        let (id, other) = (frame(), frame());
        s.execute("selection.set", &json!({"ids": [id]})).unwrap();
        s.edit(|d, _| {
            let e = &mut d.item_mut(ItemId(id)).unwrap().effects;
            (e.drop_shadow.on, e.drop_shadow.size, e.drop_shadow.distance, e.bevel.soften) = (true, 500.0, 3000.0, 400.0);
            Ok(())
        })
        .unwrap();
        let far = |e: &Effects| (e.drop_shadow.size, e.drop_shadow.distance, e.bevel.soften);
        for (cmd, mut p) in [
            ("object.dropShadow", json!({"opacity": 0.5})),
            ("object.effects", json!({"effects": {"satin": {"on": true}, "bevel": {"on": true}}})),
            ("object.gradientFeather", json!({"start": 50})),
            ("object.effects", json!({"effects": effects(&s, id).settings()})),
        ] {
            p["ids"] = json!([id]);
            s.execute(cmd, &p).unwrap();
            assert_eq!(far(&effects(&s, id)), (500.0, 3000.0, 400.0), "{cmd} {p}");
        }
        let given = effects(&s, id).settings();
        s.execute("style.object.create", &json!({"name": "Far", "fromSelection": false, "effects": given})).unwrap();
        assert_eq!(far(s.doc().unwrap().doc.styles.object_effects("Far").unwrap()), (500.0, 3000.0, 400.0));
        s.execute("object.effects", &json!({"ids": [other], "effects": given})).unwrap();
        assert_eq!(far(&effects(&s, other)), (144.0, 1000.0, 144.0));
    }
}

#[cfg(test)]
mod glow_feather_options_tests {
    use serde_json::json;

    #[test]
    fn glow_mode_technique_and_feather_options_are_kept() {
        let mut s = crate::Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        s.execute(
            "object.effects",
            &json!({"ids": [id], "effects": {"innerGlow": {"on": true, "mode": "Multiply", "technique": "precise"}, "feather": 4.5, "featherOptions": {"choke": 140, "corners": "sharp"}}}),
        )
        .unwrap();
        let e = s.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().effects.clone();
        assert_eq!((e.inner_glow.mode, e.inner_glow.technique), (designcraft_color::BlendMode::Multiply, designcraft_doc::GlowTechnique::Precise));
        assert_eq!((e.feather_options.choke, e.feather_options.corners), (100.0, designcraft_doc::FeatherCorners::Sharp), "choke is a percentage");
        // InDesign's defaults: Screen and Softer; Diffused corners, no choke.
        let d = designcraft_doc::Effects::default();
        assert_eq!((d.inner_glow.mode, d.inner_glow.technique), (designcraft_color::BlendMode::Screen, designcraft_doc::GlowTechnique::Softer));
        assert_eq!((d.feather_options.choke, d.feather_options.corners), (0.0, designcraft_doc::FeatherCorners::Diffused));
    }
}

#[cfg(test)]
mod feather_command_tests {
    use designcraft_doc::{DirectionalShape, Effects, FeatherCorners, FeatherStop, ItemId};
    use serde_json::{Value, json};

    fn session() -> (crate::Session, u64) {
        let mut s = crate::Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        (s, id)
    }

    fn effects(s: &crate::Session, id: u64) -> Effects {
        s.doc().unwrap().doc.item(ItemId(id)).unwrap().effects.clone()
    }

    fn run(s: &mut crate::Session, id: u64, cmd: &str, mut p: Value) -> Result<Value, String> {
        p["ids"] = json!([id]);
        s.execute(cmd, &p).map_err(|e| e.to_string())
    }

    /// Stops through every command that sets them: as a list, by an end alone, mirrored, and as a patch by the Effects
    /// dialog, an object style or Find/Change. What is no gradient is refused and leaves the document as it was.
    #[test]
    fn gradient_feather_stops_are_set_moved_and_mirrored() {
        let (mut s, id) = session();
        let stop = |location: f32, opacity: f32, midpoint: f32| FeatherStop { location, opacity, midpoint };
        let same = |s: &crate::Session, want: &[FeatherStop]| {
            let got = effects(s, id).gradient_feather;
            let near = |a: &FeatherStop, b: &FeatherStop| {
                (a.location - b.location).abs() + (a.opacity - b.opacity).abs() + (a.midpoint - b.midpoint).abs() < 1e-5
            };
            let stops = got.opacity_stops();
            assert!(stops.len() == want.len() && stops.iter().zip(want).all(|(a, b)| near(a, b)), "{got:?}, not {want:?}");
            assert_eq!((got.start, got.end), (stops[0].opacity, stops[stops.len() - 1].opacity));
        };
        const CMD: &str = "object.gradientFeather";
        let stops = json!([{"location": 100, "opacity": 0}, {"location": 0, "opacity": 100}, {"location": 70, "opacity": 30, "midpoint": 30}]);
        run(&mut s, id, CMD, json!({ "stops": stops })).unwrap();
        same(&s, &[stop(0.0, 1.0, 0.5), stop(0.7, 0.3, 0.3), stop(1.0, 0.0, 0.5)]);
        run(&mut s, id, CMD, json!({"reverse": true})).unwrap();
        same(&s, &[stop(0.0, 0.0, 0.7), stop(0.3, 0.3, 0.5), stop(1.0, 1.0, 0.5)]);
        s.execute("edit.undo", &json!({})).unwrap();
        run(&mut s, id, CMD, json!({"start": 80})).unwrap();
        run(&mut s, id, "object.effects", json!({"effects": {"gradientFeather": {"end": 0.1}}})).unwrap();
        s.execute("find.changeObjects", &json!({"change": {"attrs": {"effects.gradientFeather.stops.1.opacity": 0.6}}})).unwrap();
        same(&s, &[stop(0.0, 0.8, 0.5), stop(0.7, 0.6, 0.3), stop(1.0, 0.1, 0.5)]);

        let before = s.doc().unwrap().doc.clone();
        let many: Vec<Value> = (0..33).map(|i| json!({"location": i, "opacity": 50})).collect();
        let part = json!([{"location": 0.0, "opacity": 1.0}]);
        let mixed_up = json!([{"location": 1, "opacity": 0}, {"location": 0, "opacity": 1}]);
        for (cmd, p, why) in [
            (CMD, json!({"stops": [{"location": 0, "opacity": 100}]}), "2 to 32 stops"),
            (CMD, json!({ "stops": many }), "2 to 32 stops"),
            (CMD, json!({"stops": [{"location": "x", "opacity": 1}, {"location": 100, "opacity": 0}]}), "finite numbers"),
            ("object.effects", json!({"effects": {"gradientFeather": {"stops": part}}}), "2 to 32 stops"),
            ("object.effects", json!({"effects": {"gradientFeather": {"stops": mixed_up, "start": 0.5}}}), "start and end"),
            ("object.effects", json!({"effects": {"gradientFeather": {"stops": mixed_up, "end": 1}}}), "start and end"),
        ] {
            let e = run(&mut s, id, cmd, p).unwrap_err();
            assert!(e.contains(why), "{cmd}: {e}");
        }
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc), "no undo step");
        // Ends that agree with the stops are no conflict: a patch read from an object can be given back.
        let whole = json!({"stops": [{"location": 0.2, "opacity": 0.7}, {"location": 0.9, "opacity": 0.1}], "start": 0.7, "end": 0.1});
        run(&mut s, id, "object.effects", json!({"effects": {"gradientFeather": whole}})).unwrap();
        same(&s, &[stop(0.2, 0.7, 0.5), stop(0.9, 0.1, 0.5)]);
    }

    /// Every effect command with an `on`: one setting given leaves the effect on, or turns it on; without any the call
    /// switches it, and `on` says it outright.
    #[test]
    fn a_setting_never_switches_its_effect_off() {
        let cases: [(&str, &[&str], fn(&Effects) -> bool); 8] = [
            ("object.dropShadow", &["distance", "noise", "knockout"], |e| e.drop_shadow.on),
            ("object.innerShadow", &["size", "choke"], |e| e.inner_shadow.on),
            ("object.outerGlow", &["spread"], |e| e.outer_glow.on),
            ("object.innerGlow", &["choke", "center"], |e| e.inner_glow.on),
            ("object.bevel", &["altitude", "depth"], |e| e.bevel.on),
            ("object.satin", &["angle", "invert"], |e| e.satin.on),
            ("object.directionalFeather", &["widths", "choke", "shape", "angle"], |e| e.directional_feather.on),
            ("object.gradientFeather", &["angle", "reverse", "start"], |e| e.gradient_feather.on),
        ];
        for (cmd, settings, on) in cases {
            for key in settings {
                let value = match *key {
                    "knockout" | "center" | "invert" | "reverse" => json!(true),
                    "shape" => json!("allEdges"),
                    _ => json!(12),
                };
                let (mut s, id) = session();
                for (p, want) in [
                    (json!({ *key: value }), true),
                    (json!({ *key: value }), true),
                    (json!({}), false),
                    (json!({}), true),
                    (json!({"on": false, *key: value}), false),
                    (json!({"on": true}), true),
                ] {
                    run(&mut s, id, cmd, p.clone()).unwrap();
                    assert_eq!(on(&effects(&s, id)), want, "{cmd} {p}");
                }
            }
        }
    }

    /// An angle takes the place of a line drawn with the Gradient Feather tool, through each command that sets one; a
    /// patch without an angle, or with a line of its own, keeps a line.
    #[test]
    fn an_angle_clears_a_drawn_gradient_line() {
        let vector = |s: &crate::Session, id: u64| effects(s, id).gradient_feather.vector;
        for (cmd, p, line) in [
            ("object.gradientFeather", json!({"angle": 45}), false),
            ("object.effects", json!({"effects": {"gradientFeather": {"angle": 45}}}), false),
            ("object.effects", json!({"levels": {"object": {"effects": {"gradientFeather": {"angle": 45}}}}}), false),
            ("object.effects", json!({"effects": {"gradientFeather": {"start": 0.5}}}), true),
            ("object.effects", json!({"effects": {"gradientFeather": {"angle": 45, "vector": [0, 0, 5, 5]}}}), true),
        ] {
            let (mut s, id) = session();
            run(&mut s, id, "object.gradientFeather", json!({"from": [0, 0], "to": [50, 0]})).unwrap();
            assert!(vector(&s, id).is_some());
            run(&mut s, id, cmd, p.clone()).unwrap();
            assert_eq!(vector(&s, id).is_some(), line, "{cmd} {p}");
        }
        let (mut s, _) = session();
        let drawn = json!({"on": true, "vector": [0, 0, 50, 0]});
        s.execute("style.object.create", &json!({"name": "Faded", "fromSelection": false, "effects": {"gradientFeather": drawn}})).unwrap();
        let style = |s: &crate::Session| s.doc().unwrap().doc.styles.object_effects("Faded").unwrap().gradient_feather.clone();
        assert!(style(&s).vector.is_some());
        s.execute("style.object.edit", &json!({"name": "Faded", "effects": {"gradientFeather": {"angle": 45}}})).unwrap();
        assert!(style(&s).vector.is_none() && style(&s).angle == 45.0);
    }

    #[test]
    fn the_feather_commands_set_every_setting() {
        let (mut s, id) = session();
        run(&mut s, id, "object.feather", json!({"width": 20000, "choke": 140, "corners": "sharp"})).unwrap();
        run(&mut s, id, "object.feather", json!({"choke": 30})).unwrap();
        let e = effects(&s, id);
        assert_eq!((e.feather, e.feather_options.choke, e.feather_options.corners), (10_000.0, 30.0, FeatherCorners::Sharp));

        const CMD: &str = "object.directionalFeather";
        run(&mut s, id, CMD, json!({"on": true, "widths": [1, -2, 3, 4], "choke": -5, "shape": "allEdges", "angle": 270})).unwrap();
        let df = effects(&s, id).directional_feather;
        assert_eq!((df.widths, df.choke, df.shape, df.angle), ([1.0, 0.0, 3.0, 4.0], 0.0, DirectionalShape::AllEdges, -90.0));
        run(&mut s, id, CMD, json!({"on": true, "widths": 10})).unwrap();
        let df = effects(&s, id).directional_feather;
        assert_eq!((df.widths, df.shape), ([10.0; 4], DirectionalShape::AllEdges));
        let before = s.doc().unwrap().doc.clone();
        for (cmd, p, why) in [
            (CMD, json!({"shape": "x"}), "unknown feather shape `x`"),
            (CMD, json!({"widths": [1, 2]}), "widths must be"),
            ("object.feather", json!({"corners": "round"}), "unknown corners"),
        ] {
            let e = run(&mut s, id, cmd, p).unwrap_err();
            assert!(e.contains(why), "{cmd}: {e}");
        }
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc));
    }
}
