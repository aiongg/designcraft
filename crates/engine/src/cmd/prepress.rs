//! Window › Output › Separations Preview and Flattener Preview, for automation: the plates a
//! spread's print PDF prints, with ink coverage and the areas over an ink limit, and the areas
//! and objects the transparency flattener rasterises. Around separated output: the check that
//! prepares a job, the conversion of RGB colours and the common screen rulings.

use std::ops::RangeInclusive;

use serde_json::{Value, json};

use super::{CommandSpec, always, bad, cmd, has_doc};
use crate::separations::{MAX_INK_LIMIT, Overlay, RICH_BLACK_START};
use crate::{Result, Session};

mod job_check;
pub use job_check::PlacedFiles;
mod printed;
mod rgb_to_cmyk;
mod rulings;

const ID: &str = "ink.separations";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "ink.separations", "Separations Preview", [], None,
        "{page?: 1-based page position (default 1; its spread is separated), traps?: bool (the plates with the traps each page's preset makes, as separations printed with traps have them; of `area` alone), area?: [x, y, width, height] (pt, in the spread; with traps, at most about 200 x 200 pt; the result covers a little more), dpi?: 9–300 (with traps 600–2400; default 72, with traps 600; lowered to fit 4 megapixels and 8192 pixels a side per plate, as for an A5 page or larger at 300; `dpi` then gives the value used, and a warning says so when it is more than 0.1 dpi lower), inkLimit?: percent (0–3600; inks entered at percentages that add up to it are not over it, though a plate, which holds 255 steps per ink, can read a little more), richBlack?: percent (50–100; marks areas with Black from this percentage and any Cyan, Magenta or Yellow under it; not with inkLimit), standard?: none|x4|a2b, compressImages?: bool, flatten?: a preset name | ppi | settings object (as file.exportPdf), show?: [ink names] (only these count as shown; statistics, the ink limit and rich black still cover every ink)} — the spread exported as Export PDF prints it and separated → {spread, dpi, width, height, conversion, inks: [{name, spot, print (the Ink Manager's print setting, which file.print with colorMode separations follows; this preview still shows and measures the plate), max, mean, area} (percent)], shown?: [names of the plates `show` shows], unseparated: [spot names past 32], maxTotal, maxTotalAt?: [x, y] (pt, spread), overLimit?: {limit, pixels, severe (pixels 50 points or more over), worst (the highest total percent over the limit; null when none is), regions: [{x, y, width, height}] (pt, spread; the largest 256)}, richBlack?: {start, pixels, regions (as overLimit)}, warnings}",
        has_doc, separations),
        cmd!(query "file.flattenerPreview", "Flattener Preview", [], None,
        "{flatten?: a preset name | ppi | settings object (as file.exportPdf; default medium), page?: 1-based page position (its spread), spread?: 0-based document spread (default: every spread), ignoreSpreadOverrides?: bool (as file.exportPdf; default false)} — what Export PDF's transparency flattener does to pages exported without bleed or marks → {reason: preview, exact: false, ppi (gradientPpi), spreads: [{spread, pages: [1-based positions], override: default|none|custom (the spread's own flattening, where followed), ignored (it has one that isn't followed), flattened, settings, picturesOnly (the export blends in RGB: pictures only, balance, outlining and clipping have no effect), regions: [{x, y, width, height, kind: vector|raster, reason?: gradient|image|softMask|effect|balance|degenerate|rgb, ppi?, tooLarge? (ppi lowered to fit), unclipped?, toProcess? (its spot inks)}] (pt, spread), vectorPieces, transparent: [ids] (with override none, the objects that lose their transparency), affected: [ids] (transparent, or drawn into the regions), items: [{id, rect, and those that apply of transparent, underneath, outlinedText, outlinedStrokes, rasterFill, graphic, eps, overprint, spot, trapRisk}]}], totals}; the conversion of spot colors to process, and so the convertedOverprints of file.exportPdf, is known only from the export; parent items are listed by their ids on the parent; objects that don't print are left out",
        has_doc, flattener_preview),
        cmd!(query "flattener.resolve", "Flattener Settings", [], None,
        "{flatten?: a preset name | high|medium|low | a ppi from 36 to 1200 | true (300 ppi) | false | settings object (as file.exportPdf takes it)} → {preset: name|null, source: builtIn|user|ppi|inline|null, settings: {rasterVectorBalance, lineArtPpi, gradientPpi, outlineText, outlineStrokes, clipComplexRegions}|null}: what the value flattens with, without an export; null when transparency stays live",
        always, resolve_flatten),
        job_check::spec(),
        rgb_to_cmyk::spec(),
        rulings::spec(),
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

/// What `inkLimit` or `richBlack` marks.
fn overlay(p: &Value) -> Result<Overlay> {
    let percent = |key: &str, range: RangeInclusive<f64>, refusal: &str| match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|v| range.contains(v)).map(|v| Some(v as f32)).ok_or_else(|| bad(ID, refusal)),
    };
    match (percent("inkLimit", 0.0..=MAX_INK_LIMIT, "`inkLimit`: a percentage")?, percent("richBlack", RICH_BLACK_START, "`richBlack`: 50-100")?) {
        (Some(_), Some(_)) => Err(bad(ID, "give `inkLimit` or `richBlack`, not both")),
        (Some(limit), None) => Ok(Overlay::InkLimit(limit)),
        (None, Some(start)) => Ok(Overlay::RichBlack(start)),
        (None, None) => Ok(Overlay::None),
    }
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
    let traps = super::bool_or(p, "traps", false);
    let range = if traps { crate::separations::TRAP_DPI } else { crate::separations::MIN_DPI..=crate::separations::MAX_DPI };
    let dpi = match p.get("dpi") {
        None | Some(Value::Null) if traps => *range.start(),
        None | Some(Value::Null) => 72.0,
        Some(v) => {
            v.as_f64().map(|v| v as f32).filter(|v| range.contains(v)).ok_or_else(|| bad(ID, format!("`dpi`: {}–{}", range.start(), range.end())))?
        }
    };
    let seen = match p.get("area") {
        None | Some(Value::Null) => None,
        Some(_) if !traps => return Err(bad(ID, "`area` is for `traps`: without them the whole spread is separated")),
        Some(_) => {
            // The third and fourth numbers are the width and height.
            let given = super::rect_param(p, "area").ok_or_else(|| bad(ID, "`area`: [x, y, width, height] in points"))?;
            Some(designcraft_geom::Rect::new(given.x0, given.y0, given.x0 + given.x1, given.y0 + given.y1))
        }
    };
    let overlay = overlay(p)?;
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
    let sheet = if traps {
        use crate::separations::{TRAP_VIEW_SIDE, TrapView, separate_trapped, sheet_area, trap_view};
        let seen = seen.or_else(|| sheet_area(d, si)).ok_or_else(|| bad(ID, "the spread has no pages"))?;
        match trap_view(d, si, seen) {
            TrapView::Area(area) => separate_trapped(d, &s.cache, si, area, dpi, &print)?,
            TrapView::TooLarge => {
                return Err(bad(ID, format!("`area` is too large to show traps: at most about {TRAP_VIEW_SIDE} x {TRAP_VIEW_SIDE} pt")));
            }
            TrapView::OffSheet => return Err(bad(ID, "`area` shows nothing of the spread")),
        }
    } else {
        crate::separations::separate(d, &s.cache, si, dpi, &print)?
    };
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
    if let Some(marked) = overlay.marked(pl) {
        let k = 72.0 / f64::from(pl.dpi.max(f32::MIN_POSITIVE));
        let regions: Vec<Value> = marked
            .regions()
            .iter()
            .map(|r| {
                let [x, y] = pt(r.x, r.y);
                json!({"x": x, "y": y, "width": f64::from(r.width) * k, "height": f64::from(r.height) * k})
            })
            .collect();
        match overlay {
            Overlay::InkLimit(limit) => {
                let worst = pl.tac(&[]).into_iter().zip(&marked.mask).filter(|(_, over)| **over).map(|(total, _)| total).reduce(f32::max);
                let severe = crate::separations::severe_pixels(pl, limit);
                out["overLimit"] = json!({"limit": limit, "pixels": marked.count, "severe": severe, "worst": worst, "regions": regions});
            }
            Overlay::RichBlack(start) => out["richBlack"] = json!({"start": start, "pixels": marked.count, "regions": regions}),
            Overlay::None => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    /// PRE-015: rich black is Black with colour under it, listed where it lies; Black alone isn't.
    /// The two marks are asked for one at a time, each within its range.
    #[test]
    fn rich_black_lists_the_rich_square_and_not_black_alone() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        for (name, [c, m, y, k], x) in [("Rich", [60, 40, 40, 100], 72), ("Plain", [0, 0, 0, 100], 300)] {
            s.execute("swatch.create", &json!({"name": name, "color": {"c": c, "m": m, "y": y, "k": k}})).unwrap();
            let id = s.execute("frame.create", &json!({"rect": [x, 400, x + 100, 500]})).unwrap()["id"].clone();
            s.execute("object.fill", &json!({"swatch": name, "ids": [id]})).unwrap();
        }
        let r = s.execute("ink.separations", &json!({"dpi": 36, "richBlack": 95})).unwrap();
        let regions = r["richBlack"]["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1, "{r}");
        assert!((regions[0]["x"].as_f64().unwrap() - 72.0).abs() < 3.0 && (regions[0]["y"].as_f64().unwrap() - 400.0).abs() < 3.0, "{r}");
        for (params, why) in [
            (json!({"richBlack": 95, "inkLimit": 300}), "not both"),
            (json!({"richBlack": 49}), "50-100"),
            (json!({"richBlack": 1e9}), "50-100"),
            (json!({"richBlack": "NaN"}), "50-100"),
            (json!({"inkLimit": -5}), "a percentage"),
            (json!({"inkLimit": 1e9}), "a percentage"),
            (json!({"inkLimit": "NaN"}), "a percentage"),
        ] {
            let e = s.execute("ink.separations", &params).unwrap_err().to_string();
            assert!(e.contains(why), "{params}: {e}");
        }
    }
}
