//! Mixed inks: the parts `swatch.create` and `swatch.options` take, and the commands for mixed ink
//! groups, conversion to process and reading what a swatch prints with. The rules are the document's
//! (`designcraft_doc`, mixed_inks.rs).

use std::collections::{BTreeSet, HashMap};

use designcraft_color::mixed::{MixFault, whole_tenths};
use designcraft_color::{Color, GroupInk, InkPart, InkRef, MixedInk, MixedInkGroup, ProcessInk};
use designcraft_doc::{Document, GroupInkEdit};

use super::swatch_list::flag;
use super::swatches::{Renames, free_name, text_param};
use super::{CommandSpec, Result, Session, Styles, Swatch, SwatchValue, Value, bad, cmd, has_doc, json};

const NEW_NAME: &str = "New Mixed Ink Swatch";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "swatch.createMixedInkGroup",
            "New Mixed Ink Group…",
            [],
            None,
            "{name, inks: [{ink: spot swatch | process: cyan|magenta|yellow|black, initial?: 0–100, repeat?: 0–99, increment?: 0–100, include?: bool (default true; false keeps the ink in the group, off)}], cap?: bool, plan?: bool} → {group, names, capped} — a swatch for every combination of the inks' percentages (`initial`, then `repeat` times `increment` more), the last ink changing fastest, named \"<name> Swatch 1\" and on; at least two included inks, one of them a spot ink, and at most 1000 swatches; a percentage over 100 is refused, or with `cap` limited to 100; `plan` changes nothing → {count, capped, swatches: [{name, parts}]}",
            has_doc,
            create_group
        ),
        cmd!(
            "swatch.mixedInkGroup",
            "Mixed Ink Group Options…",
            [],
            None,
            "{name: mixed ink group, to?: new name, inks?: [{ink: spot swatch | process: cyan|magenta|yellow|black, replaceWith?: {ink | process}, include?: bool}]} → {group} — changes an ink in every swatch of the group, which keep their percentages, also those of an ink that is off; the swatches keep their names",
            has_doc,
            edit_group
        ),
        cmd!(
            "swatch.convertMixedInk",
            "Convert Mixed Ink Swatches to Process",
            [],
            None,
            "{names?: [string], group?: mixed ink group (every swatch of it)} → {converted: [names], spotPlatesLost: [spot inks nothing uses any more]} — each becomes the process colour nearest to it under the same name, with the Ink Manager's aliases and conversions applied, and leaves its group; a group left without swatches goes; swatches that aren't mixed inks are skipped",
            has_doc,
            convert
        ),
        cmd!(
            query "swatch.inkMix",
            "Swatch Inks",
            [],
            None,
            "{name, tint?: 0–1} → {process: {c, m, y, k}, spots: [{ink, percent}], display: \"#rrggbb\"} — the ink percentages a colour, tint or mixed ink swatch prints with, with the Ink Manager's aliases and conversions applied, and the colour on screen",
            has_doc,
            ink_mix
        ),
        cmd!(
            query "swatch.mixedInkGroups",
            "Mixed Ink Groups",
            [],
            None,
            "{} → {groups: [{name, inks: [{ink | process, include, initial, repeat, increment}], children: [swatches]}]} — the mixed ink groups with the series their swatches were made from",
            has_doc,
            groups
        ),
    ]
}

/// The ink `{ink: spot swatch}` or `{process: …}` names.
fn ink_ref(id: &str, v: &Value) -> Result<InkRef> {
    match (text_param(id, v, "ink")?, text_param(id, v, "process")?) {
        (Some(name), None) => Ok(InkRef::Spot(name.to_string())),
        (None, Some(name)) => {
            ProcessInk::named(name).map(InkRef::Process).ok_or_else(|| bad(id, format!("process: cyan, magenta, yellow or black, not `{name}`")))
        }
        _ => Err(bad(id, "give `ink` (a spot swatch) or `process`")),
    }
}

/// The percentage at `key`, 0 to 100, to one decimal.
fn percent(id: &str, v: &Value, key: &str) -> Result<Option<f32>> {
    match v.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|p| (0.0..=100.0).contains(p))
            .map(|p| Some(whole_tenths(p)))
            .ok_or_else(|| bad(id, if key == "percent" { MixFault::Percent.to_string() } else { format!("{key}: 0 to 100") })),
    }
}

fn list<'a>(id: &str, v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).ok_or_else(|| bad(id, format!("give `{key}`, a list of inks")))
}

fn parts(id: &str, mix: &Value) -> Result<Vec<InkPart>> {
    let part = |v: &Value| -> Result<InkPart> {
        let ink = ink_ref(id, v)?;
        let percent = percent(id, v, "percent")?.ok_or_else(|| bad(id, MixFault::Percent.to_string()))?;
        Ok(InkPart::new(ink, percent))
    };
    list(id, mix, "parts")?.iter().map(part).collect()
}

/// An ink as the commands take it.
fn ink_json(ink: &InkRef) -> Value {
    match ink {
        InkRef::Spot(name) => json!({"ink": name}),
        InkRef::Process(p) => json!({"process": p}),
    }
}

/// An `f32` percentage without the noise of widening it.
fn tenths(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

fn parts_json(parts: &[InkPart]) -> Vec<Value> {
    parts
        .iter()
        .map(|p| {
            let mut v = ink_json(&p.ink);
            v["percent"] = json!(tenths(p.percent));
            if !p.included {
                v["include"] = json!(false);
            }
            v
        })
        .collect()
}

/// `swatch.create {mixedInk}`.
pub(super) fn create(d: &mut Document, p: &Value, mix: &Value) -> Result<(Value, Renames)> {
    const ID: &str = "swatch.create";
    if flag(ID, p, "spot")? || ["color", "gradient", "base", "tint"].iter().any(|k| p.get(k).is_some_and(|v| !v.is_null())) {
        return Err(bad(ID, "give color, gradient, base or mixedInk"));
    }
    let given = parts(ID, mix)?;
    let group = text_param(ID, mix, "group")?.map(str::to_string);
    let (mixed, default) = match &group {
        Some(name) => {
            let g = d.mixed_ink_group(name).ok_or_else(|| bad(ID, format!("no mixed ink group `{name}`")))?;
            let parts = d.parts_in_group(g, &given, None).map_err(|e| bad(ID, e))?;
            (MixedInk { parts, group: group.clone() }, d.next_child_name(name))
        }
        None => {
            let mixed = MixedInk::new(given);
            mixed.check(&|n| d.is_spot_swatch(n)).map_err(|e| bad(ID, e.to_string()))?;
            (mixed, NEW_NAME.to_string())
        }
    };
    let wanted = text_param(ID, p, "name")?.filter(|n| !n.trim().is_empty()).map_or(default, str::to_string);
    let renames = free_name(d, ID, &wanted)?;
    let name = Styles::unique_name(|n| d.swatch(n).is_some(), &wanted);
    d.swatches.push(Swatch { mixed: Some(mixed), ..Swatch::color(&name, Color::WHITE) });
    d.refresh_gradient_stops();
    Ok((json!({"name": name}), renames))
}

/// The parts `swatch.options {mixedInk}` gives mixed ink `mix`. With `to_process` it is only read for its
/// colour, so it needs neither two inks nor a spot ink.
pub(super) fn edited(d: &Document, mix: &MixedInk, given: &Value, to_process: bool) -> Result<MixedInk> {
    const ID: &str = "swatch.options";
    let given = parts(ID, given)?;
    if let Some(group) = mix.group.as_deref().and_then(|g| d.mixed_ink_group(g)) {
        let parts = d.parts_in_group(group, &given, Some(mix)).map_err(|e| bad(ID, e))?;
        return Ok(MixedInk { parts, group: mix.group.clone() });
    }
    let mixed = MixedInk::new(given);
    match mixed.check(&|n| d.is_spot_swatch(n)) {
        Err(MixFault::TooFew | MixFault::NoSpot) if to_process => Ok(mixed),
        checked => checked.map(|()| mixed).map_err(|e| bad(ID, e.to_string())),
    }
}

/// One warning when mixed inks of `d` hold a spot ink it has no swatch for, which draws and prints
/// nothing.
pub(crate) fn missing_ink_warning(d: &Document) -> Option<String> {
    let spots: std::collections::HashSet<&str> = d.swatches.iter().filter(|w| w.is_spot_color()).map(|w| w.name.as_str()).collect();
    let mut broken = d.swatches.iter().filter(|w| w.mixed.as_ref().is_some_and(|m| m.spots().any(|n| !spots.contains(n))));
    let first = &broken.next()?.name;
    Some(match broken.count() {
        0 => format!("`{first}` uses a spot ink that isn't in the document"),
        n => format!("`{first}` and {n} more mixed inks use a spot ink that isn't in the document"),
    })
}

/// The colour each spot swatch of `d` prints as: its alias's, which can be a process ink.
pub(super) fn printed_colors(d: &Document) -> HashMap<String, Color> {
    let set = designcraft_pdf::inks::ink_set(d);
    let spots = d.swatches.iter().filter(|w| w.is_spot_color());
    spots
        .filter_map(|w| {
            if let Some(ink) = designcraft_pdf::inks::process_alias(&set, &w.name) {
                return Some((w.name.clone(), designcraft_pdf::inks::process_tint(ink, 1.0)));
            }
            let end = d.swatch(designcraft_pdf::inks::spot_output(d, &set, &w.name).0).filter(|w| w.is_spot_color()).unwrap_or(w);
            if let SwatchValue::Color { color, .. } = end.value { Some((w.name.clone(), color)) } else { None }
        })
        .collect()
}

/// The spot inks of the mixed inks `names`.
pub(super) fn spots_of(d: &Document, names: &[String]) -> BTreeSet<String> {
    let mixes = names.iter().filter_map(|n| d.swatch(n)?.mixed.as_ref());
    mixes.flat_map(|m| m.amounts(1.0)).filter(|(ink, _)| ink.is_spot()).map(|(ink, _)| ink.name().to_string()).collect()
}

/// Those of the spot inks `spots` that nothing in `d` uses.
pub(super) fn unused_spots(d: &Document, spots: BTreeSet<String>) -> Vec<String> {
    let spots: Vec<String> = spots.into_iter().collect();
    if spots.is_empty() {
        return spots;
    }
    d.swatch_usages(&spots).into_iter().filter(|u| !u.in_use()).map(|u| u.name).collect()
}

fn convert(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.convertMixedInk";
    let d = &s.doc()?.doc;
    let mut names = super::swatch_list::names_param(ID, p, "names")?;
    match text_param(ID, p, "group")? {
        Some(group) if d.mixed_ink_group(group).is_none() => return Err(bad(ID, format!("no mixed ink group `{group}`"))),
        Some(group) => names.extend(d.mixed_ink_children(group)),
        None if names.is_empty() => return Err(bad(ID, "give names or group")),
        None => {}
    }
    let mixes: Vec<String> = names.iter().filter(|n| d.swatch(n).is_some_and(|w| w.mixed.is_some())).cloned().collect();
    if mixes.is_empty() {
        let name = names.first().map_or("", String::as_str);
        return Err(bad(ID, if name.is_empty() { "the group has no swatches".into() } else { format!("`{name}` isn't a mixed ink") }));
    }
    let (spots, colors) = (spots_of(d, &mixes), printed_colors(d));
    let converted = s.edit(|d, _| Ok(d.convert_mixed_inks(&mixes, &|n| colors.get(n).copied())))?;
    let lost = unused_spots(&s.doc()?.doc, spots);
    Ok(json!({"converted": converted, "spotPlatesLost": lost}))
}

fn create_group(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.createMixedInkGroup";
    let name = text_param(ID, p, "name")?.map(str::trim).unwrap_or_default().to_string();
    let (cap, plan) = (flag(ID, p, "cap")?, flag(ID, p, "plan")?);
    let ink = |v: &Value| -> Result<GroupInk> {
        let repeat = match v.get("repeat").filter(|v| !v.is_null()) {
            None => 0,
            Some(n) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad(ID, format!("repeat: 0 to {}", designcraft_color::mixed::MAX_REPEAT)))?,
        };
        Ok(GroupInk {
            ink: ink_ref(ID, v)?,
            included: v.get("include").is_none_or(Value::is_null) || flag(ID, v, "include")?,
            initial: percent(ID, v, "initial")?.unwrap_or(0.0),
            repeat,
            increment: percent(ID, v, "increment")?.unwrap_or(0.0),
        })
    };
    let inks: Vec<GroupInk> = list(ID, p, "inks")?.iter().map(ink).collect::<Result<_>>()?;
    if plan {
        let (plan, names) = s.doc()?.doc.plan_mixed_ink_group(&name, &inks, cap).map_err(|e| bad(ID, e))?;
        let swatches: Vec<Value> = names.iter().zip(&plan.mixes).map(|(n, mix)| json!({"name": n, "parts": parts_json(mix)})).collect();
        return Ok(json!({"count": swatches.len(), "capped": plan.capped, "swatches": swatches}));
    }
    let (names, capped) = s.edit(|d, _| d.add_mixed_ink_group(&name, inks, cap).map_err(|e| bad(ID, e)))?;
    Ok(json!({"group": name, "names": names, "capped": capped}))
}

fn edit_group(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.mixedInkGroup";
    let name = text_param(ID, p, "name")?.ok_or_else(|| bad(ID, "missing name"))?.to_string();
    let to = text_param(ID, p, "to")?.map(|n| n.trim().to_string());
    let given: &[Value] = if p.get("inks").is_none_or(Value::is_null) { &[] } else { list(ID, p, "inks")? };
    let series = ["initial", "repeat", "increment"];
    if given.iter().chain([p]).any(|v| series.iter().any(|k| v.get(k).is_some())) {
        return Err(bad(ID, "initial, repeat and increment can't be changed; make a new group"));
    }
    let edit = |v: &Value| -> Result<GroupInkEdit> {
        let replace_with = v.get("replaceWith").filter(|v| !v.is_null()).map(|v| ink_ref(ID, v)).transpose()?;
        let include = if v.get("include").is_none_or(Value::is_null) { None } else { Some(flag(ID, v, "include")?) };
        Ok(GroupInkEdit { ink: ink_ref(ID, v)?, replace_with, include })
    };
    let edits: Vec<GroupInkEdit> = given.iter().map(edit).collect::<Result<_>>()?;
    s.edit(|d, _| d.edit_mixed_ink_group(&name, to.as_deref(), &edits).map_err(|e| bad(ID, e)))?;
    Ok(json!({"group": to.unwrap_or(name)}))
}

fn ink_mix(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.inkMix";
    let d = &s.doc()?.doc;
    let name = text_param(ID, p, "name")?.ok_or_else(|| bad(ID, "missing name"))?;
    let tint = match p.get("tint").filter(|v| !v.is_null()) {
        None => 1.0,
        Some(t) => t.as_f64().filter(|t| (0.0..=1.0).contains(t)).ok_or_else(|| bad(ID, "tint is 0–1"))? as f32,
    };
    if d.swatch(name).is_none() {
        return Err(bad(ID, format!("no swatch `{name}`")));
    }
    let mix = designcraft_pdf::inks::ink_mix(d, &designcraft_pdf::inks::ink_set(d), name, tint);
    let (Some(mix), Some(shown)) = (mix, d.resolve_color(name, tint)) else {
        return Err(bad(ID, format!("`{name}` has no ink percentages of its own")));
    };
    let percent = |v: f32| (f64::from(v) * 10_000.0).round() / 100.0;
    let [c, m, y, k] = mix.process.map(percent);
    let spots: Vec<Value> = mix.spots.iter().map(|(ink, v)| json!({"ink": ink, "percent": percent(*v)})).collect();
    let [r, g, b, _] = shown.to_rgba8(1.0);
    Ok(json!({"process": {"c": c, "m": m, "y": y, "k": k}, "spots": spots, "display": format!("#{r:02x}{g:02x}{b:02x}")}))
}

fn group_json(d: &Document, g: &MixedInkGroup) -> Value {
    let ink = |i: &GroupInk| {
        let mut v = ink_json(&i.ink);
        v["include"] = json!(i.included);
        v["initial"] = json!(tenths(i.initial));
        v["repeat"] = json!(i.repeat);
        v["increment"] = json!(tenths(i.increment));
        v
    };
    json!({"name": g.name, "inks": g.inks.iter().map(ink).collect::<Vec<_>>(), "children": d.mixed_ink_children(&g.name)})
}

fn groups(s: &mut Session, _: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    Ok(json!({"groups": d.mixed_ink_groups.iter().map(|g| group_json(d, g)).collect::<Vec<_>>()}))
}

/// The mixed ink groups a delete command names in `groups`, and their swatches with `names`.
pub(super) fn with_groups(d: &Document, id: &str, mut names: Vec<String>, groups: &[String]) -> Result<Vec<String>> {
    for group in groups {
        if d.mixed_ink_group(group).is_none() {
            return Err(bad(id, format!("no mixed ink group `{group}`")));
        }
        names.extend(d.mixed_ink_children(group));
    }
    Ok(names)
}
