//! Spot swatches from placed graphics: what a command reports of them, `swatch.addPlacedSpots` for documents saved
//! before graphics brought their spot inks, and `swatch.formula`.

use std::collections::BTreeMap;

use designcraft_color::{Color, ColorType, SwatchValue, cms};
use designcraft_doc::{Asset, Document, SyncedSpots};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{Result, Session};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "swatch.addPlacedSpots",
            "Add Spot Colors From Placed Graphics",
            [],
            None,
            "{} → {added: number, replaced: number, warnings: [text]} — a spot swatch for each spot ink of the placed graphics that has none (placing a graphic does this by itself; documents saved by earlier versions need it once). A swatch of the same name keeps its definition unless Preferences says to replace it",
            has_graphics,
            add_placed_spots
        ),
        cmd!(
            query "swatch.formula",
            "Spot Color Formula",
            [],
            None,
            "{name} → {name, type: spot|process, cmyk: [c, m, y, k] (whole percent, a tint's applied), lab?: [L, a, b] (a color kept as Lab), base?: swatch and tint?: percent (a tint swatch), varnish: bool, placed: bool (a placed graphic defines it), printsAs: spot|process} — gradients, [None] and [Registration] have no formula",
            has_doc,
            formula_json
        ),
    ]
}

fn has_graphics(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    let placed = s.active().is_some_and(|st| st.doc.assets.values().any(|a| !a.is_icc_profile()));
    if placed { Ok(()) } else { Err("the document has no placed graphics".into()) }
}

/// What the graphics a command placed, relinked or pasted brought in spot inks.
#[derive(Default)]
pub(crate) struct SpotReport {
    synced: SyncedSpots,
    notes: Vec<String>,
}

impl SpotReport {
    pub(crate) fn add(&mut self, spots: SyncedSpots, notes: Vec<String>) {
        self.synced.added.extend(spots.added);
        self.synced.replaced.extend(spots.replaced);
        self.notes.extend(notes);
    }

    /// What there is to tell the user, a line each.
    fn warnings(&self) -> impl Iterator<Item = String> {
        let replaced = self.synced.replaced.iter().map(|(name, file)| format!("Spot colour `{name}` was replaced by the value in `{file}`"));
        self.notes.iter().cloned().chain(replaced)
    }

    /// The command's result `r` with `spots: {added, replaced}` and its `warnings`, when there is anything to report.
    pub(crate) fn into_result(self, mut r: Value) -> Value {
        if self.synced.is_empty() && self.notes.is_empty() {
            return r;
        }
        if r.is_null() {
            r = json!({});
        }
        let Some(o) = r.as_object_mut() else { return r };
        let warnings: Vec<Value> = self.warnings().map(Value::from).collect();
        match o.get_mut("warnings") {
            Some(Value::Array(own)) => own.extend(warnings),
            _ => _ = o.insert("warnings".into(), Value::Array(warnings)),
        }
        if !self.synced.is_empty() {
            let replaced: Vec<&str> = self.synced.replaced.iter().map(|(name, _)| name.as_str()).collect();
            o.insert("spots".into(), json!({"added": self.synced.added, "replaced": replaced}));
        }
        r
    }
}

/// Reads the spot inks of `a`, whose file holds `bytes`. Nothing in the file fails the placement: what can't be read
/// goes to [`Asset::spot_notes`].
pub(crate) fn read_spots(a: &mut Asset, bytes: &[u8]) {
    (a.spots, a.spot_notes) = super::file::spots_of(&a.name, bytes, a.page);
}

/// `d` with the spot inks of its graphics read where they weren't, and what couldn't be read.
fn with_spots_read(d: &Document) -> (Document, Vec<String>) {
    let (mut d, mut notes) = (d.clone(), Vec::new());
    for id in d.used_assets() {
        let Some(a) = d.assets.get(&id).filter(|a| a.spots.is_empty() && !a.is_icc_profile()) else { continue };
        let mut read = (**a).clone();
        match read.data.load() {
            Ok(bytes) => read_spots(&mut read, &bytes),
            // A missing file is the Links panel's to report, unless it could have spot inks.
            Err(_) if matches!(read.mime.as_str(), "application/pdf" | "image/vnd.adobe.photoshop" | "image/tiff") => {
                notes.push(format!("`{}`: the file can't be read, so its spot inks are unknown", read.name));
            }
            Err(_) => {}
        }
        // The notes are told here, once.
        notes.append(&mut read.spot_notes);
        if !read.spots.is_empty() {
            d.assets.insert(id, std::sync::Arc::new(read));
        }
    }
    (d, notes)
}

fn add_placed_spots(s: &mut Session, _: &Value) -> Result<Value> {
    let before = s.doc()?.doc.clone();
    let (read, notes) = with_spots_read(&before);
    let all: Vec<_> = read.used_assets().into_iter().collect();
    let done = read.clone().sync_placed_spots(&all, &before, s.prefs.placed_spots_replace);
    let result = json!({"added": done.added.len(), "replaced": done.replaced.len(), "warnings": notes});
    let learnt: BTreeMap<_, _> = read.assets.into_iter().filter(|(id, a)| before.assets.get(id).is_none_or(|b| b.spots != a.spots)).collect();
    if done.is_empty() && learnt.is_empty() {
        return Ok(result);
    }
    s.sync_every_graphic = true;
    s.edit(|d, _| {
        d.assets.extend(learnt);
        Ok(result)
    })
}

/// How a colour or tint swatch is mixed and how it prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    pub spot: bool,
    /// The colour the formula is of: the swatch, or what a tint swatch is made from.
    pub base: String,
    /// The part of the base's strength: 1 for a colour swatch.
    pub tint: f32,
    /// The base at full strength.
    pub color: Color,
    pub varnish: bool,
    /// A placed graphic defines the base.
    pub placed: bool,
    pub prints_as_process: bool,
}

impl Formula {
    /// The base's CMYK at `tint`, in whole percent.
    pub fn cmyk_percent(&self, tint: f32) -> [u32; 4] {
        let cms = cms::active();
        cms.to_cmyk(&self.color, cms.settings().intent).map(|v| (v * tint * 100.0).round().clamp(0.0, 100.0) as u32)
    }
}

/// The formula of swatch `name` of `d`; `None` when it has none or isn't there.
pub fn formula(d: &Document, name: &str) -> Option<Formula> {
    let (mut w, mut tint) = (d.swatch(name)?, 1.0);
    // Imported tints can be made from tints; a malformed document from each other.
    for _ in 0..32 {
        let SwatchValue::Tint { base, tint: t } = &w.value else { break };
        tint *= t.clamp(0.0, 1.0);
        w = d.swatch(base)?;
    }
    let (color, spot) = match w.value {
        // `swatch.inkMix` tells its inks.
        _ if w.mixed.is_some() => return None,
        SwatchValue::Color { color, color_type } => (color, color_type == ColorType::Spot),
        SwatchValue::Paper { color } => (color, false),
        _ => return None,
    };
    let converted = spot && designcraft_pdf::inks::spot_output(d, &designcraft_pdf::inks::ink_set(d), &w.name).1;
    Some(Formula {
        spot,
        base: w.name.clone(),
        tint,
        color,
        varnish: d.is_varnish(&w.name),
        placed: w.imported && d.placed_spot_swatches().contains(&w.name),
        prints_as_process: !spot || converted,
    })
}

fn formula_json(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.formula";
    let d = &s.doc()?.doc;
    let name = str_param(p, "name").ok_or_else(|| bad(ID, "missing name"))?;
    if d.swatch(name).is_none() {
        return Err(bad(ID, format!("no swatch `{name}`")));
    }
    let f = formula(d, name).ok_or_else(|| bad(ID, format!("`{name}` has no formula")))?;
    let kind = |process: bool| if process { "process" } else { "spot" };
    let mut r = json!({
        "name": name,
        "type": kind(!f.spot),
        "cmyk": f.cmyk_percent(f.tint),
        "varnish": f.varnish,
        "placed": f.placed,
        "printsAs": kind(f.prints_as_process),
    });
    if let Color::Lab { l, a, b } = f.color {
        r["lab"] = json!([l, a, b]);
    }
    if f.base != name {
        r["base"] = json!(f.base);
        r["tint"] = json!((f.tint * 100.0).round());
    }
    Ok(r)
}
