//! Window › Output › Separations Preview and Flattener Preview, for automation: the plates a
//! spread's print PDF prints, with ink coverage and the areas over an ink limit, and the areas
//! and objects the transparency flattener rasterises.

use serde_json::{Value, json};

use super::{CommandSpec, always, bad, cmd, has_doc};
use crate::{Result, Session};

const ID: &str = "ink.separations";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "ink.separations", "Separations Preview", [], None,
        "{page?: 1-based page position (default 1; its spread is separated), dpi?: 9–300 (default 72; lowered to fit 4 megapixels and 8192 pixels a side per plate, as for an A5 page or larger at 300; `dpi` then gives the value used, and a warning says so when it is more than 0.1 dpi lower), inkLimit?: percent, standard?: none|x4|a2b, compressImages?: bool, flatten?: a preset name | ppi | settings object (as file.exportPdf), show?: [ink names] (only these count as shown; statistics and the ink limit still cover every ink)} — the spread exported as Export PDF prints it and separated → {spread, dpi, width, height, conversion, inks: [{name, spot, print (the Ink Manager's print setting, which separated output will honour; this preview still shows and measures the plate), max, mean, area} (percent)], shown?: [names of the plates `show` shows], unseparated: [spot names past 32], maxTotal, maxTotalAt?: [x, y] (pt, spread), overLimit?: {limit, pixels, regions: [{x, y, width, height}] (pt, spread)}, warnings}",
        has_doc, separations),
        cmd!(query "file.flattenerPreview", "Flattener Preview", [], None,
        "{flatten?: a preset name | ppi | settings object (as file.exportPdf; default medium), page?: 1-based page position (its spread), spread?: 0-based document spread (default: every spread), ignoreSpreadOverrides?: bool (as file.exportPdf; default false)} — what Export PDF's transparency flattener does to pages exported without bleed or marks → {reason: preview, exact: false, ppi (gradientPpi), spreads: [{spread, pages: [1-based positions], override: default|none|custom (the spread's own flattening, where followed), ignored (it has one that isn't followed), flattened, settings, picturesOnly (the export blends in RGB: pictures only, balance, outlining and clipping have no effect), regions: [{x, y, width, height, kind: vector|raster, reason?: gradient|image|softMask|effect|balance|degenerate|rgb, ppi?, tooLarge? (ppi lowered to fit), unclipped?, toProcess? (its spot inks)}] (pt, spread), vectorPieces, transparent: [ids] (with override none, the objects that lose their transparency), affected: [ids] (transparent, or drawn into the regions), items: [{id, rect, and those that apply of transparent, underneath, outlinedText, outlinedStrokes, rasterFill, graphic, eps, overprint, spot, trapRisk}]}], totals}; the conversion of spot colors to process, and so the convertedOverprints of file.exportPdf, is known only from the export; parent items are listed by their ids on the parent; objects that don't print are left out",
        has_doc, flattener_preview),
        cmd!(query "flattener.resolve", "Flattener Settings", [], None,
        "{flatten?: a preset name | high|medium|low | a ppi from 36 to 1200 | true (300 ppi) | false | settings object (as file.exportPdf takes it)} → {preset: name|null, source: builtIn|user|ppi|inline|null, settings: {rasterVectorBalance, lineArtPpi, gradientPpi, outlineText, outlineStrokes, clipComplexRegions}|null}: what the value flattens with, without an export; null when transparency stays live",
        always, resolve_flatten),
    ]
}

fn resolve_flatten(s: &mut Session, p: &Value) -> Result<Value> {
    Ok(match crate::flattener::resolve_preset(s, "flattener.resolve", p.get("flatten"))? {
        Some(r) => json!({"preset": r.name, "source": r.source, "settings": r.settings}),
        None => json!({"preset": null, "source": null, "settings": null}),
    })
}

const PREVIEW: &str = "file.flattenerPreview";

fn flattener_preview(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let settings = match p.get("flatten") {
        None | Some(Value::Null) => crate::flattener::builtin("medium").map(|(_, settings)| settings).unwrap_or_default(),
        _ => super::export::flatten_settings(s, PREVIEW, p)?
            .ok_or_else(|| bad(PREVIEW, "`flatten`: preset name, ppi 36 to 1200 or settings object"))?,
    };
    let ignore = super::export::ignore_spread_overrides(PREVIEW, p)?;
    let index = |key: &str| p.get(key).filter(|v| !v.is_null()).map(|v| (v, v.as_u64().and_then(|n| usize::try_from(n).ok())));
    let spreads: Vec<usize> = match (index("page"), index("spread")) {
        (None, None) => (0..d.spreads.len()).collect(),
        (Some((v, page)), None) => {
            let loc = page.and_then(|n| n.checked_sub(1)).and_then(|abs| d.page_loc(abs));
            vec![loc.ok_or_else(|| bad(PREVIEW, format!("bad page {v}")))?.0]
        }
        (None, Some((v, si))) => vec![si.filter(|si| *si < d.spreads.len()).ok_or_else(|| bad(PREVIEW, format!("no such spread: {v}")))?],
        (Some(_), Some(_)) => return Err(bad(PREVIEW, "give `page` or `spread`, not both")),
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut previews = Vec::with_capacity(spreads.len());
    for si in spreads {
        previews.extend(crate::flattener::preview(d, &s.cache, si, Some(&settings), ignore, &cancel)?);
    }
    let report = crate::flattener::FlattenerReport {
        reason: crate::flattener::FlattenReason::Preview,
        spreads: previews.iter().map(|p| p.flattening.clone()).collect(),
        exact: false,
        rgb_spots: Vec::new(),
    };
    let mut out = report.to_json();
    out["spreads"] = previews.iter().map(crate::flattener::PreviewedSpread::to_json).collect();
    out["ppi"] = json!(f64::from(settings.gradient_ppi));
    Ok(out)
}

fn separations(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.doc()?;
    let d = &st.doc;
    let page = match p.get("page") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=d.page_count()).contains(n))
            .map(|n| n - 1)
            .ok_or_else(|| bad(ID, format!("bad page {v}")))?,
    };
    let (si, _) = d.page_loc(page).ok_or_else(|| bad(ID, "the document has no pages"))?;
    let dpi = match p.get("dpi") {
        None | Some(Value::Null) => 72.0,
        Some(v) => v
            .as_f64()
            .filter(|v| (f64::from(crate::separations::MIN_DPI)..=f64::from(crate::separations::MAX_DPI)).contains(v))
            .ok_or_else(|| bad(ID, "`dpi`: 9–300"))? as f32,
    };
    let limit = match p.get("inkLimit") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| bad(ID, "`inkLimit`: a percentage"))? as f32),
    };
    let standard = match super::str_param(p, "standard") {
        Some(v) => designcraft_pdf::Standard::parse(v).ok_or_else(|| bad(ID, format!("unknown standard `{v}` (none, x4, a2b)")))?,
        None => designcraft_pdf::Standard::None,
    };
    let print = crate::separations::Print {
        standard,
        compress_images: p.get("compressImages").and_then(Value::as_bool).unwrap_or(false),
        flatten: super::export::flatten_settings(s, ID, p)?,
    };
    let show: Option<Vec<&str>> = match p.get("show") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_array()
                .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or_else(|| bad(ID, format!("`show`: a list of ink names, not {v}")))?,
        ),
    };
    let sheet = crate::separations::separate(d, &s.cache, si, dpi, &print)?;
    let pl = &sheet.plates;
    let stats = pl.stats(&[]);
    let inks: Vec<Value> = pl
        .inks
        .iter()
        .zip(&stats.inks)
        .map(|((_, ink), st)| {
            json!({"name": ink.name(), "spot": ink.is_spot(), "print": designcraft_pdf::inks::prints(d, ink.name()), "max": st.max, "mean": st.mean, "area": st.area})
        })
        .collect();
    let mut warnings = sheet.warnings.clone();
    let shown = show.map(|names| {
        for name in names.iter().filter(|n| sheet.ink(n).is_none()) {
            warnings.push(format!("this spread prints no `{name}` plate"));
        }
        let ids: Vec<_> = names.iter().filter_map(|n| sheet.ink(n)).collect();
        pl.inks.iter().filter(|(id, _)| ids.contains(id)).map(|(_, ink)| ink.name().to_string()).collect::<Vec<_>>()
    });
    let conversion = match &pl.conversion {
        craft_prepress::Conversion::OutputIntent { profile, .. } => format!("output intent: {profile}"),
        craft_prepress::Conversion::Fallback { profile } => profile.clone(),
        craft_prepress::Conversion::DeviceFormulas => "device formulas".into(),
        // `Conversion` is non-exhaustive; a later craft-prepress conversion reports its debug form.
        other => format!("{other:?}"),
    };
    let pt = |x: u32, y: u32| {
        let p = sheet.to_spread(x, y);
        [p.x, p.y]
    };
    let mut out = json!({
        "spread": si,
        "dpi": pl.dpi,
        "width": pl.width,
        "height": pl.height,
        "conversion": conversion,
        "inks": inks,
        "unseparated": pl.unseparated,
        "maxTotal": stats.max_total,
        "maxTotalAt": stats.max_total_at.map(|(x, y)| pt(x, y)),
        "warnings": warnings,
    });
    if let Some(shown) = shown {
        out["shown"] = json!(shown);
    }
    if let Some(limit) = limit {
        let above = pl.above(limit, &[]);
        let k = 72.0 / f64::from(pl.dpi.max(f32::MIN_POSITIVE));
        let regions: Vec<Value> = above
            .regions()
            .iter()
            .map(|r| {
                let [x, y] = pt(r.x, r.y);
                json!({"x": x, "y": y, "width": f64::from(r.width) * k, "height": f64::from(r.height) * k})
            })
            .collect();
        out["overLimit"] = json!({"limit": limit, "pixels": above.count, "regions": regions});
    }
    Ok(out)
}
