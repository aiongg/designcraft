//! Transparency flattening against an independent model: small generated documents are exported
//! as PDF 1.3 and each ink of the file is compared, point by point, with what the transparency
//! rules give for the same objects. The export's report and the Flattener Preview are checked on
//! the same documents.
//!
//! `FLATTEN_MODEL_SEED=17` runs one case.

mod cases;
mod ink;

use std::ops::RangeInclusive;
use std::sync::Arc;

use craft_pdf::cos::{Dict, Document, Object as Cos};
use craft_prepress::{Fallback, Options, plates};
use designcraft_color::BlendMode;
use designcraft_doc::FlattenerSettings;
use designcraft_engine::cmd::base64_decode;
use designcraft_engine::separations::{Print, Sheet, separate};
use serde_json::{Value, json};

use cases::{CELL, GRID, Object};
use ink::INKS;

const SEEDS: RangeInclusive<u64> = 1..=60;
/// Failing cases listed before the test stops.
const LISTED: usize = 4;
/// Points listed for one case.
const POINTS: usize = 6;
/// Of full ink.
const TOLERANCE: f64 = 0.02;
/// Five pixels a grid cell; half of 72, so the scale is exact. The middle pixel of a cell is 4 pt
/// from every edge an object can have.
const DPI: f32 = 36.0;
const PIXELS: u32 = 5;

#[test]
fn flattened_files_print_what_the_transparency_model_gives() {
    let one: Option<u64> = std::env::var("FLATTEN_MODEL_SEED").ok().map(|v| v.parse().unwrap());
    let mut failed = Vec::new();
    for seed in one.map_or(SEEDS, |s| s..=s) {
        let objects = cases::generate(seed);
        let problems = check(seed, &objects).unwrap_or_else(|e| vec![e]);
        if !problems.is_empty() {
            failed.push(format!("seed {seed}, objects bottom to top:\n{}{}\n", cases::listing(&objects), problems.join("\n")));
        }
        if failed.len() == LISTED {
            break;
        }
    }
    assert!(failed.is_empty(), "the first {} failing case(s):\n\n{}", failed.len(), failed.join("\n"));
}

/// One case by hand, seed 0 in messages. Its live page must show in Separations Preview as the
/// flattened one does.
fn prints_as_the_model(objects: &[Object]) {
    let mut problems = check(0, objects).unwrap_or_else(|e| vec![e]);
    problems.extend(live_problems(objects).unwrap_or_else(|e| vec![e]));
    assert!(problems.is_empty(), "objects bottom to top:\n{}{}", cases::listing(objects), problems.join("\n"));
}

/// Over bare paper there is nothing to blend with, so an object keeps its color in every mode: with
/// white paper as its backdrop, one in Screen or Lighten would vanish.
#[test]
fn an_object_over_bare_paper_keeps_its_color_in_every_blend_mode() {
    let rects = BlendMode::ALL.iter().enumerate().map(|(i, mode)| {
        let (x, y) = (i as i32 % 4 * 6, i as i32 / 4 * 6);
        Object::rect([x, y, x + 4, y + 4], if i % 2 == 0 { "Gold" } else { "Sand" }).blend(*mode)
    });
    prints_as_the_model(&rects.collect::<Vec<_>>());
}

/// Difference and Exclusion turn paper into ink, so on spot inks they act as Normal: an ink that no
/// object paints doesn't appear on its plate.
#[test]
fn difference_and_exclusion_put_no_ink_on_spot_plates() {
    let pair = |x: i32, mode| [Object::rect([x, 2, x + 8, 10], "Gold"), Object::rect([x + 2, 4, x + 6, 14], "Sky").opacity(50).blend(mode)];
    let objects: Vec<_> = pair(2, BlendMode::Difference).into_iter().chain(pair(12, BlendMode::Exclusion)).collect();
    prints_as_the_model(&objects);
}

/// An overprinting object leaves the other plates as they are, also over a transparent object in an
/// isolated group: cyan at 60 % stays at 60 %.
#[test]
fn overprint_over_a_transparent_object_leaves_its_plates_alone() {
    let inside = vec![Object::rect([2, 2, 12, 12], "Sky").opacity(60), Object::rect([6, 6, 16, 16], "Soot").overprinting()];
    prints_as_the_model(&[Object::group(true, false, inside)]);
}

/// Everything wrong with case `seed`; an error when it can't be exported or read.
fn check(seed: u64, objects: &[Object]) -> Result<Vec<String>, String> {
    let (mut s, ids) = cases::build(objects)?;
    // Half the cases leave the preset to PDF 1.3, which is High Resolution; a plain resolution
    // has the default balance.
    let (chosen, used) = if seed.is_multiple_of(2) { (json!(300), json!(300)) } else { (Value::Null, json!("high")) };
    let out = s.execute("file.exportPdf", &json!({"compatibility": "1.3", "flatten": chosen})).map_err(|e| format!("the export failed: {e}"))?;
    let preview = s.execute("file.flattenerPreview", &json!({"flatten": used})).map_err(|e| format!("the preview failed: {e}"))?;
    let pdf = base64_decode(out["base64"].as_str().ok_or("no file in the export's result")?);

    let mut problems = report_problems(objects, &ids, &out["flattening"]["spreads"][0]);
    problems.extend(preview_problems(&out["flattening"]["spreads"][0], &preview["spreads"][0]));
    problems.extend(transparency_left(pdf.clone())?);
    problems.extend(ink_problems(objects, &pdf)?);
    Ok(problems)
}

/// The grid cells of the page.
fn page_cells() -> impl Iterator<Item = [i32; 2]> {
    (0..GRID).flat_map(|y| (0..GRID).map(move |x| [x, y]))
}

/// The middle of a grid cell, in points.
fn middle(cell: [i32; 2]) -> [f64; 2] {
    cell.map(|c| (f64::from(c) + 0.5) * CELL)
}

/// Where the inks of the file differ from the model's. The file is opaque, so its plates say
/// nothing about how the reader composites transparency.
fn ink_problems(objects: &[Object], pdf: &[u8]) -> Result<Vec<String>, String> {
    // CMYK is read as it is written: no profile takes part.
    let options = Options { overprint: true, fallback: Fallback::DeviceFormulas };
    let film = plates(pdf, 0, DPI, &options).map_err(|e| format!("the file can't be separated: {e}"))?;
    let side = GRID.unsigned_abs() * PIXELS;
    if (film.width, film.height) != (side, side) {
        return Err(format!("the plates are {} by {} pixels, not {side} by {side}", film.width, film.height));
    }
    let mut problems: Vec<String> =
        film.inks.iter().filter(|(_, i)| !INKS.contains(&i.name())).map(|(_, i)| format!("unexpected ink {}", i.name())).collect();
    let found = INKS.map(|name| film.inks.lookup(name));
    let page = ink::page(objects);
    let mut wrong = Vec::new();
    for cell in page_cells() {
        let expected = ink::tints(&page, cell);
        let [x, y] = cell.map(|c| c.unsigned_abs() * PIXELS + PIXELS / 2);
        for (i, name) in INKS.into_iter().enumerate() {
            // An ink the file doesn't have prints nothing.
            let actual = found[i].and_then(|id| film.tint(id, x, y)).map_or(0.0, |t| f64::from(t) / 255.0);
            if (actual - expected[i]).abs() > TOLERANCE {
                wrong.push(format!("at {:?} pt, {name}: expected {:.1} %, actual {:.1} %", middle(cell), expected[i] * 100.0, actual * 100.0));
            }
        }
    }
    let more = wrong.len().saturating_sub(POINTS);
    wrong.truncate(POINTS);
    problems.append(&mut wrong);
    if more > 0 {
        problems.push(format!("and {more} more wrong values"));
    }
    Ok(problems)
}

/// Where Separations Preview shows the page with live transparency otherwise than flattened.
fn live_problems(objects: &[Object]) -> Result<Vec<String>, String> {
    let (s, _) = cases::build(objects)?;
    let doc = &s.doc().map_err(|e| e.to_string())?.doc;
    let sheet = |flatten| separate(doc, &s.cache, 0, DPI, &Print { flatten, ..Print::default() }).map_err(|e| format!("Separations Preview: {e}"));
    let (live, flat) = (sheet(None)?, sheet(Some(FlattenerSettings::default()))?);
    let mut problems = Vec::new();
    for cell in page_cells() {
        let [x, y] = cell.map(|c| c.unsigned_abs() * PIXELS + PIXELS / 2);
        for name in INKS {
            // An ink the page doesn't have prints nothing.
            let tint = |s: &Sheet| s.plates.inks.lookup(name).and_then(|id| s.plates.tint(id, x, y)).map_or(0.0, |t| f64::from(t) / 255.0);
            let (a, b) = (tint(&live), tint(&flat));
            if (a - b).abs() > TOLERANCE {
                problems.push(format!("at {:?} pt, {name}: live {:.1} %, flattened {:.1} %", middle(cell), a * 100.0, b * 100.0));
            }
        }
    }
    problems.truncate(POINTS);
    Ok(problems)
}

fn id_list(v: &Value) -> Vec<u64> {
    v.as_array().into_iter().flatten().filter_map(Value::as_u64).collect()
}

/// A region's left, top, width and height.
fn sides(region: &Value) -> [f64; 4] {
    ["x", "y", "width", "height"].map(|k| region[k].as_f64().unwrap_or(f64::NAN))
}

/// Which of `items`, bottom to top, flattening cuts: those that are transparent, and those with a cut
/// one `over` them. So a cut reaches an opaque object also through another opaque one, while an
/// object on top of the cut ones stays whole.
fn cut<T>(items: &[T], transparent: impl Fn(&T) -> bool, over: impl Fn(&T, &T) -> bool) -> Vec<bool> {
    let mut cut = vec![false; items.len()];
    for i in (0..items.len()).rev() {
        cut[i] = transparent(&items[i]) || (i + 1..items.len()).any(|j| cut[j] && over(&items[j], &items[i]));
    }
    cut
}

/// What is wrong in the export's report of the page's spread.
fn report_problems(objects: &[Object], ids: &[u64], spread: &Value) -> Vec<String> {
    let (Some(regions), Some(_), Some(_)) = (spread["regions"].as_array(), spread["transparent"].as_array(), spread["affected"].as_array()) else {
        return vec![format!("the export's result has no `flattening` with regions and ids for the spread: {spread}")];
    };
    let mut problems = Vec::new();
    let with_ids = || objects.iter().zip(ids.iter().copied());

    for r in regions.iter().filter(|r| r["kind"] != "vector") {
        problems.push(format!("flat fills need no picture, but there is the region {r}"));
    }

    let transparent: Vec<u64> = with_ids().filter(|(o, _)| o.is_transparent() && o.on_page()).map(|(_, id)| id).collect();
    if id_list(&spread["transparent"]) != transparent {
        problems.push(format!("`transparent` is {}, not {transparent:?} (top-level ids {ids:?})", spread["transparent"]));
    }

    // What must be listed is reckoned from what each object paints; what may be listed from the
    // boxes of whole objects, by which the report goes. Isolate Blending counts there, as the
    // flattener cuts such a group when something in it overprints.
    let parts: Vec<(usize, &Object)> = objects.iter().enumerate().flat_map(|(i, o)| o.parts().into_iter().map(move |p| (i, p))).collect();
    let part_cut = cut(&parts, |(_, p)| p.is_transparent(), |(_, a), (_, b)| page_cells().any(|c| a.paints(c) && b.paints(c)));
    let may_be_cut = cut(objects, |o| o.is_transparent() || o.isolates(), |a, b| cases::overlap(a.bounds(), b.bounds()));
    let affected = id_list(&spread["affected"]);
    for (i, (object, id)) in with_ids().enumerate() {
        let is_cut = object.on_page() && parts.iter().zip(&part_cut).any(|((of, _), cut)| *of == i && *cut);
        let listed = affected.contains(&id);
        if is_cut && !listed {
            problems.push(format!("`affected` lacks object {} (id {id}): {affected:?}, top-level ids {ids:?}", i + 1));
        }
        if listed && !may_be_cut[i] {
            problems.push(format!("`affected` has object {} (id {id}), which flattening leaves whole", i + 1));
        }
    }
    if let Some(id) = affected.iter().find(|id| !ids.contains(id)) {
        problems.push(format!("`affected` has {id}, not a top-level object ({ids:?})"));
    }

    let covered =
        |[px, py]: [f64; 2]| regions.iter().map(sides).any(|[x, y, width, height]| (x..=x + width).contains(&px) && (y..=y + height).contains(&py));
    let missed = page_cells().find(|c| parts.iter().any(|(_, p)| p.is_transparent() && p.paints(*c)) && !covered(middle(*c)));
    if let Some(cell) = missed {
        problems.push(format!("no region covers {:?} pt, which a transparent object paints", middle(cell)));
    }
    problems
}

/// Where the preview of the spread differs from the export's report of it.
fn preview_problems(export: &Value, preview: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    for key in ["transparent", "affected"] {
        if !preview[key].is_array() || preview[key] != export[key] {
            problems.push(format!("the preview's `{key}` is {}, the export's {}", preview[key], export[key]));
        }
    }
    let regions = |v: &Value| v["regions"].as_array().cloned().unwrap_or_default();
    let (shown, made) = (regions(preview), regions(export));
    let same = |a: &Value, b: &Value| a["kind"] == b["kind"] && sides(a).iter().zip(sides(b)).all(|(a, b)| (a - b).abs() < 0.01);
    if shown.len() != made.len() || !shown.iter().zip(&made).all(|(a, b)| same(a, b)) {
        problems.push(format!("the preview's regions are {}, the export's {}", json!(shown), json!(made)));
    }
    problems
}

/// Transparency in any object of the file, used by the page or not.
fn transparency_left(pdf: Vec<u8>) -> Result<Vec<String>, String> {
    let file = Document::open(Arc::new(pdf)).map_err(|e| format!("the file can't be read: {e}"))?;
    let mut problems = Vec::new();
    for (at, object) in file.scan_objects_checked() {
        let object = object.map_err(|e| format!("object {} can't be read: {e}", at.num))?;
        let mut found = Vec::new();
        transparent_entries(&file, &object, &mut found);
        problems.extend(found.into_iter().map(|f| format!("object {} still has {f}", at.num)));
    }
    Ok(problems)
}

/// The transparency entries of `object` and the values written inside it; what it refers to has
/// an object of its own.
fn transparent_entries(file: &Document, object: &Cos, found: &mut Vec<String>) {
    if let Cos::Array(items) = object {
        items.iter().for_each(|o| transparent_entries(file, o, found));
    }
    let Some(dict) = object.as_dict() else { return };
    if dict.name(b"S").is_some_and(|s| s == b"Transparency") {
        found.push("a transparency group".into());
    }
    for key in ["CA", "ca", "BM", "SMask", "SMaskInData"] {
        if is_transparent(file, dict, key) {
            found.push(format!("/{key} {:?}", dict.get(key.as_bytes())));
        }
    }
    dict.iter().for_each(|(_, value)| transparent_entries(file, value, found));
}

fn is_transparent(file: &Document, dict: &Dict, key: &str) -> bool {
    let Some(value) = dict.get(key.as_bytes()) else { return false };
    let value = file.resolve(value);
    let opaque = match key {
        // An opacity; `/CA` can also be a button's caption.
        "CA" | "ca" => value.as_f64().is_none_or(|v| v == 1.0),
        "BM" => matches!(value.as_name(), Some(b"Normal" | b"Compatible")),
        "SMask" => matches!(value.as_name(), Some(b"None")) || *value == Cos::Null,
        _ => value.as_int() == Some(0),
    };
    !opaque
}
