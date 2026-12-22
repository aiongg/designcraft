//! Separations, the proof, Simulate Overprint and film through `file.print`, and which plates a
//! page prints against a separate model.

use craft_prepress::{Alternate, Ink, InkSet, Spot};
use designcraft_color::swatch::{ColorType, Swatch, SwatchValue};
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, OutputKind};
use serde_json::{Value, json};

use super::super::run::{print_with, print_within};
use super::plates::PagePlates;
use super::{Film, Separation};
use crate::Session;
use crate::cmd::export::effective_params;

/// Page size in points.
const PAGE: (f64, f64) = (180.0, 120.0);

/// A session with `pages` single pages and a spot ink Gold.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": PAGE.0, "height": PAGE.1, "pages": pages, "facingPages": false})).unwrap();
    swatch(&mut s, "Gold", [0, 20, 80, 10], true);
    s
}

fn swatch(s: &mut Session, name: &str, [c, m, y, k]: [u8; 4], spot: bool) {
    s.execute("swatch.create", &json!({"name": name, "spot": spot, "color": {"c": c, "m": m, "y": y, "k": k}})).unwrap();
}

/// A rectangle on page 1 filled with `swatch`.
fn fill(s: &mut Session, rect: [f64; 4], swatch: &str) -> Value {
    let id = s.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
    id
}

const CYAN: (f64, f64) = (30.0, 30.0);
const BLACK: (f64, f64) = (90.0, 30.0);
const GOLD: (f64, f64) = (30.0, 90.0);
const MAGENTA: (f64, f64) = (90.0, 90.0);
const PAPER: (f64, f64) = (150.0, 60.0);

/// Cyan, black, Gold and a magenta tint, each on a square of its own around its point; no yellow.
fn four_inks() -> Session {
    let mut s = session(1);
    swatch(&mut s, "C", [100, 0, 0, 0], false);
    swatch(&mut s, "K", [0, 0, 0, 100], false);
    swatch(&mut s, "M40", [0, 40, 0, 0], false);
    for ((x, y), name) in [(CYAN, "C"), (BLACK, "K"), (GOLD, "Gold"), (MAGENTA, "M40")] {
        fill(&mut s, [x - 20.0, y - 20.0, x + 20.0, y + 20.0], name);
    }
    s
}

/// The PDF a job with `params` sends, and its result.
fn printed(s: &mut Session, params: Value) -> (Vec<u8>, Value) {
    let mut sent = Vec::new();
    let result = print_with(s, &params, |pdf, _| {
        sent.push(pdf.to_vec());
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(sent.len(), 1, "{result}");
    (sent.remove(0), result)
}

fn refusal(s: &mut Session, params: Value) -> String {
    print_with(s, &params, |_, _| panic!("sent")).expect_err(&params.to_string()).to_string()
}

/// Page `page` of `pdf` at two pixels a point.
struct Seen(Vec<u8>);

impl Seen {
    fn new(pdf: &[u8], page: usize) -> Self {
        let pages = designcraft_render::PrintPages::open(pdf).unwrap();
        assert_eq!(pages.sizes()[page], PAGE, "a printed page keeps the size of its source");
        Self(pages.render_rgb(page, (PAGE.0 as u32 * 2, PAGE.1 as u32 * 2)).unwrap())
    }

    fn at(&self, (x, y): (f64, f64)) -> [u8; 3] {
        let at = ((y * 2.0) as usize * (PAGE.0 as usize * 2) + (x * 2.0) as usize) * 3;
        [self.0[at], self.0[at + 1], self.0[at + 2]]
    }

    fn dark(&self, at: (f64, f64)) -> bool {
        self.at(at).iter().all(|v| *v < 60)
    }

    fn paper(&self, at: (f64, f64)) -> bool {
        self.at(at).iter().all(|v| *v > 250)
    }
}

/// The inks of page `page` of `result`'s plates.
fn plates(result: &Value, page: usize) -> Vec<&str> {
    result["separations"]["pages"][page]["plates"].as_array().unwrap().iter().map(|plate| plate["ink"].as_str().unwrap()).collect()
}

fn mentions(result: &Value, text: &str) -> bool {
    result["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(text))
}

/// The Ink Manager's screen applies until the job has its own.
#[test]
fn a_plate_takes_the_documents_screen_unless_the_job_sets_one() {
    let mut s = four_inks();
    s.execute("ink.options", &json!({"ink": "Gold", "frequency": 60, "angle": 30})).unwrap();
    let gold = |s: &mut Session, inks: Value| {
        let result = printed(s, json!({"colorMode": "separations", "inks": inks})).1;
        let plates = result["separations"]["pages"][0]["plates"].as_array().unwrap().clone();
        assert_eq!(plates.iter().filter(|plate| plate["screened"] == true).count(), 1, "only Gold has a screen: {result}");
        plates.into_iter().find(|plate| plate["ink"] == "Gold").unwrap()
    };
    let own = gold(&mut s, json!([]));
    assert_eq!((own["frequency"].as_f64(), own["angle"].as_f64()), (Some(60.0), Some(30.0)));
    let set = gold(&mut s, json!([{"ink": "Gold", "frequency": 75}]));
    assert_eq!((set["frequency"].as_f64(), set["angle"].as_f64()), (Some(75.0), Some(30.0)));
}

/// Color bars print on the plates of their own inks and make a plate of an otherwise empty page; registration marks print on
/// every process plate.
#[test]
fn marks_print_on_their_plates() {
    let job = |marks: Value| json!({"colorMode": "separations", "plateResolution": 150, "marks": marks});
    let mut s = session(1);
    assert!(refusal(&mut s, job(json!(false))).contains("no page has ink"));
    let (_, bars) = printed(&mut s, job(json!({"colorBars": true})));
    assert_eq!(plates(&bars, 0), ["Cyan", "Magenta", "Yellow", "Black"]);
    let (_, targets) = printed(&mut s, job(json!({"registration": true})));
    for ink in ["Cyan", "Magenta", "Yellow", "Black"] {
        assert!(plates(&targets, 0).contains(&ink), "{ink}: {targets}");
    }
}

/// S01 to S04.
#[test]
fn each_ink_prints_on_a_grey_page_of_its_own_unless_the_job_or_the_document_leaves_it_out() {
    let mut s = four_inks();
    let before = s.doc().unwrap().doc.clone();
    let job = json!({"colorMode": "separations", "plateResolution": 150});
    let with = |key: &str, value: Value| {
        let mut p = job.clone();
        p[key] = value;
        p
    };
    let (pdf, result) = printed(&mut s, job.clone());
    assert_eq!(plates(&result, 0), ["Cyan", "Magenta", "Black", "Gold"]);
    assert_eq!((&result["pages"], &result["separations"]["pages"][0]["skippedBlank"]), (&json!(4), &json!(1)), "{result}");
    for (page, ink) in [CYAN, MAGENTA, BLACK, GOLD].into_iter().enumerate() {
        let seen = Seen::new(&pdf, page);
        for at in [CYAN, MAGENTA, BLACK, GOLD, PAPER] {
            assert_eq!(seen.paper(at), at != ink, "page {page} at {at:?}: {:?}", seen.at(at));
        }
        assert_eq!(seen.dark(ink), ink != MAGENTA, "a tint is lighter than a solid");
    }

    // A dry run says the same and sends nothing.
    let dry = s.execute("file.print", &with("dryRun", json!(true))).unwrap();
    assert_eq!((&dry["separations"], &dry["submissions"]), (&result["separations"], &json!([])));

    let without_black = printed(&mut s, with("inks", json!([{"ink": "black", "print": false}]))).1;
    assert_eq!(plates(&without_black, 0), ["Cyan", "Magenta", "Gold"]);
    let (pdf, process) = printed(&mut s, with("allSpotsToProcess", json!(true)));
    assert_eq!(plates(&process, 0), ["Cyan", "Magenta", "Yellow", "Black"]);
    assert!(!Seen::new(&pdf, 2).paper(GOLD), "Gold's yellow is on the yellow plate");
    assert_eq!(*s.doc().unwrap().doc, *before, "a job changes nothing in the document");

    s.execute("ink.options", &json!({"ink": "Gold", "print": false})).unwrap();
    assert_eq!(plates(&printed(&mut s, job.clone()).1, 0), ["Cyan", "Magenta", "Black"]);
    assert_eq!(plates(&printed(&mut s, with("inks", json!([{"ink": "Gold", "print": true}]))).1, 0), ["Cyan", "Magenta", "Black", "Gold"]);
    let none: Vec<Value> = ["Cyan", "Magenta", "Yellow", "Black"].map(|ink| json!({"ink": ink, "print": false})).into();
    assert!(refusal(&mut s, with("inks", json!(none))).contains("no page has ink"));
}

/// A spot under an opacity or a soft shadow keeps its plate, also when the job flattens in the document's inks. A document
/// that blends in RGB is flattened into process-colour pictures, and the job says so.
#[test]
fn a_spot_with_an_effect_stays_on_its_plate_unless_the_job_flattens_in_rgb() {
    let mut s = session(1);
    let sheer = fill(&mut s, [10.0, 10.0, 50.0, 50.0], "Gold");
    s.execute("object.opacity", &json!({"ids": [sheer], "opacity": 0.5})).unwrap();
    let shaded = fill(&mut s, [10.0, 70.0, 50.0, 110.0], "Gold");
    s.execute("object.dropShadow", &json!({"ids": [shaded], "on": true})).unwrap();
    let mut job = json!({"colorMode": "separations", "plateResolution": 150});
    let lost = "spot inks in them print as process";
    for flatten in [Value::Null, json!("high")] {
        job["flatten"] = flatten.clone();
        let (pdf, result) = printed(&mut s, job.clone());
        assert_eq!(plates(&result, 0), ["Black", "Gold"], "{flatten}: the shadow is black: {result}");
        assert!(!mentions(&result, lost), "{flatten}: {result}");
        let gold = Seen::new(&pdf, 1);
        let [sheer, shaded] = [CYAN, GOLD].map(|at| gold.at(at)[0]);
        assert!(shaded < 10 && (100..160).contains(&sheer), "{flatten}: the solid and half of it: {shaded} {sheer}");
    }

    s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
    let (_, result) = printed(&mut s, job);
    assert!(!plates(&result, 0).contains(&"Gold") && mentions(&result, lost), "{result}");
}

/// S05, S06, S16.
#[test]
fn flip_and_negative_turn_plates_and_grey_pages_and_a_blank_page_prints_nothing() {
    let mut s = session(2);
    swatch(&mut s, "K", [0, 0, 0, 100], false);
    fill(&mut s, [0.0, 0.0, 60.0, 40.0], "K");
    let corners = [(30.0, 20.0), (150.0, 20.0), (30.0, 100.0), (150.0, 100.0)];
    for mode in ["separations", "gray"] {
        for (at, flip) in ["none", "horizontal", "vertical", "both"].into_iter().enumerate() {
            let [positive, negative] = [false, true].map(|negative| {
                let (pdf, result) = printed(&mut s, json!({"colorMode": mode, "plateResolution": 150, "flip": flip, "negative": negative}));
                if mode == "separations" {
                    assert_eq!(result["pages"], 1, "only page 1's black plate has ink");
                    assert!(mentions(&result, "page 2 has no ink on any printing plate"), "{result}");
                }
                Seen::new(&pdf, 0)
            });
            for (corner, point) in corners.into_iter().enumerate() {
                let (shown, turned) = (positive.at(point), negative.at(point));
                assert!(if corner == at { positive.dark(point) } else { positive.paper(point) }, "{mode} {flip}: {point:?} {shown:?}");
                // K alone is a dark grey on a grey page, so its negative isn't white.
                assert!(
                    shown.iter().zip(turned).all(|(v, n)| (255 - v).abs_diff(n) <= 1),
                    "{mode} {flip}: {point:?} {shown:?} turns into {turned:?}"
                );
            }
        }
    }
}

/// The share of a square around `at` that is dark on page `page` of `pdf`, at 600 dpi.
fn inked(pdf: &[u8], page: usize, (x, y): (f64, f64)) -> (f64, Vec<u8>) {
    let scale = 600.0 / 72.0;
    let (width, height) = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
    let pixels = designcraft_render::PrintPages::open(pdf).unwrap().render_rgb(page, (width, height)).unwrap();
    let mut cut = Vec::new();
    for row in ((y - 15.0) * scale) as usize..((y + 15.0) * scale) as usize {
        for column in ((x - 15.0) * scale) as usize..((x + 15.0) * scale) as usize {
            cut.push(pixels[(row * width as usize + column) * 3]);
        }
    }
    (cut.iter().map(|v| 1.0 - f64::from(*v) / 255.0).sum::<f64>() / cut.len() as f64, cut)
}

/// Every page whose sides are whole pixels gets them all, so that its rows aren't stretched: the picture of a page
/// is as large as the page at the resolution of its plates.
#[test]
fn a_plate_has_every_row_of_its_page() {
    for ((width, height), dpi) in [((264.0, 216.0), 150), ((36.0, 792.0), 300), ((183.0, 27.0), 600)] {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": width, "height": height, "pages": 1, "facingPages": false})).unwrap();
        swatch(&mut s, "K", [0, 0, 0, 100], false);
        fill(&mut s, [0.0, 0.0, width, height], "K");
        let (pdf, _) = printed(&mut s, json!({"colorMode": "separations", "plateResolution": dpi}));
        let pixels = |side: f64| (side * f64::from(dpi) / 72.0).round() as u32;
        let size = format!("/Width {}/Height {}/", pixels(width), pixels(height));
        assert!(pdf.windows(size.len()).any(|part| part == size.as_bytes()), "{width} by {height} pt at {dpi} dpi: no {size}");
    }
}

/// The lines of the Summary for `params`, by key.
fn summary(s: &mut Session, params: &Value) -> std::collections::HashMap<String, String> {
    let summary = s.execute("file.printSummary", params).unwrap();
    let lines = summary["groups"].as_array().unwrap().iter().flat_map(|group| group["lines"].as_array().unwrap());
    lines.map(|line| (line["key"].as_str().unwrap().to_owned(), line["value"].as_str().unwrap().to_owned())).collect()
}

/// Plates come from a PDF with the document's inks: a setting that makes it RGB is refused beside them, and gives way when it was
/// stored and the job asks for plates.
#[test]
fn nothing_makes_the_pdf_rgb_before_its_plates_are_made() {
    let mut s = four_inks();
    let srgb = json!({"conversion": "destination", "destination": designcraft_color::cms::SRGB});
    for (params, keys) in [
        (json!({"colorMode": "separations", "output": srgb}), ["`colorMode`", "`output.destination`"]),
        (json!({"colorMode": "separations", "separationsOutput": "proof", "output": srgb}), ["`colorMode`", "`output.destination`"]),
        (json!({"colorMode": "separations", "standard": "a2b"}), ["`colorMode`", "`standard`"]),
        (json!({"colorMode": "gray", "simulateOverprint": true, "output": srgb}), ["`simulateOverprint`", "`output.destination`"]),
        (json!({"colorMode": "rgb", "simulateOverprint": true, "standard": "a2b"}), ["`simulateOverprint`", "`standard`"]),
    ] {
        let why = refusal(&mut s, params.clone());
        assert!(keys.iter().all(|key| why.contains(key)), "{params}: {why}");
    }
    let inks = ["Cyan", "Magenta", "Black", "Gold"];
    // PDF/X leaves the conversion out by itself.
    let x4 = json!({"colorMode": "separations", "plateResolution": 150, "output": srgb, "standard": "x4"});
    assert_eq!(plates(&printed(&mut s, x4).1, 0), inks);

    for stored in [json!({"output": srgb}), json!({"standard": "a2b"}), json!({"colorMode": "gray", "output": srgb})] {
        s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored})).unwrap();
        let result = printed(&mut s, json!({"useDocumentSettings": true, "colorMode": "separations", "plateResolution": 150})).1;
        assert_eq!(plates(&result, 0), inks, "{stored}");
        assert!(mentions(&result, "saved conversion to RGB or PDF/A is left out"), "{result}");
        let composite = printed(&mut s, json!({"useDocumentSettings": true})).1;
        assert!(!mentions(&composite, "is left out"), "{stored} prints as stored: {composite}");
    }
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": {"colorMode": "separations"}})).unwrap();
    assert!(refusal(&mut s, json!({"useDocumentSettings": true, "output": srgb})).contains("`output.destination`"));
}

/// What the job sets counts only for inks that print a plate: not for one that is off, converted or missing.
#[test]
fn values_of_inks_without_a_plate_have_no_effect() {
    let mut s = four_inks();
    for params in [
        json!({"allSpotsToProcess": true, "inks": [{"ink": "Gold", "frequency": 400}]}),
        json!({"inks": [{"ink": "Black", "print": false, "frequency": 400}]}),
        json!({"inks": [{"ink": "Missing", "frequency": 400, "angle": 10}]}),
        json!({"separationsOutput": "proof", "inks": [{"ink": "Black", "frequency": 400}]}),
    ] {
        let mut job = params.clone();
        job["colorMode"] = json!("separations");
        job["dryRun"] = json!(true);
        s.execute("file.print", &job).unwrap_or_else(|e| panic!("{params}: {e}"));
    }
    let missing = json!({"colorMode": "separations", "dryRun": true, "inks": [{"ink": "Missing", "frequency": 85, "angle": 10}]});
    let lines = summary(&mut s, &missing);
    assert!(lines["separations"].starts_with("5 plates"), "{lines:?}");
    assert_eq!(lines["screening"], "Default");
    let page = s.execute("file.print", &missing).unwrap()["separations"]["pages"][0].clone();
    assert_eq!((&page["skippedBlank"], &page["blank"]), (&json!(1), &json!(["Yellow"])));
}

/// With ink on every plate, the Summary's sheets are the ones that print.
#[test]
fn the_summary_counts_a_sheet_for_each_plate() {
    let mut s = four_inks();
    for (job, sheets) in [
        (json!({"allSpotsToProcess": true}), 4),
        (json!({"allSpotsToProcess": true, "inks": [{"ink": "Cyan", "print": false}]}), 3),
        (json!({"separationsOutput": "proof"}), 1),
    ] {
        let mut job = job.clone();
        job["colorMode"] = json!("separations");
        job["paper"] = json!({"size": "a4"});
        job["dryRun"] = json!(true);
        let result = s.execute("file.print", &job).unwrap();
        assert_eq!(result["sheets"], sheets, "{job}: {result}");
        assert_eq!(summary(&mut s, &job)["sheets"], sheets.to_string(), "{job}");
    }
}

/// A placed PDF's spot ink is one of the job's inks: listed, screened with the others and switched off alone. Placing it
/// makes a swatch of the ink; a document saved before graphics kept a record of their inks has neither.
#[test]
fn a_placed_graphics_spot_ink_is_listed_and_set_like_the_others() {
    let mut other = session(1);
    fill(&mut other, [0.0, 0.0, PAGE.0, PAGE.1], "Gold");
    let pdf = crate::cmd::export::pdf_export(&other, &json!({})).unwrap().bytes;
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": PAGE.0, "height": PAGE.1, "pages": 1, "facingPages": false})).unwrap();
    let frame = s.execute("frame.create", &json!({"rect": [0, 0, PAGE.0, PAGE.1], "content": "graphic"})).unwrap()["id"].clone();
    s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(&pdf), "name": "gold.pdf", "frame": frame})).unwrap();

    let mut last = |given: Value| s.execute("file.printInks", &given).unwrap()["inks"].as_array().unwrap().last().unwrap().clone();
    let swatch = last(json!({"placedInks": "known"}));
    assert_eq!((&swatch["name"], &swatch["kind"], &swatch["plate"]), (&json!("Gold"), &json!("spot"), &json!("Gold")), "placing made its swatch");
    assert_eq!(last(json!({})), swatch);
    let job = |ink: Value| json!({"colorMode": "separations", "dryRun": true, "inks": [ink]});
    let result = s.execute("file.print", &job(json!({"ink": "Gold", "frequency": 60}))).unwrap();
    let plate = &result["separations"]["pages"][0]["plates"][0];
    assert_eq!((&plate["ink"], &plate["screened"]), (&json!("Gold"), &json!(true)), "{result}");
    assert!(refusal(&mut s, job(json!({"ink": "Gold", "print": false}))).contains("no page has ink"));

    // A document saved before the inks of placed graphics were recorded has neither the swatch nor the ink's name. The
    // placed page goes in as it is, so no setting takes the ink off its plate.
    s.edit(|doc, _| {
        doc.swatches.retain(|w| !w.imported);
        for asset in doc.assets.values_mut() {
            std::sync::Arc::make_mut(asset).spots.clear();
        }
        Ok(())
    })
    .unwrap();
    let mut last = |given: Value| s.execute("file.printInks", &given).unwrap()["inks"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last(json!({"placedInks": "known"}))["name"], "Black", "no file is read for it");
    let listed = last(json!({"allSpotsToProcess": true}));
    assert_eq!(last(json!({"placedInks": "known", "allSpotsToProcess": true})), listed);
    assert_eq!((&listed["name"], &listed["kind"], &listed["plate"]), (&json!("Gold"), &json!("other"), &json!("Gold")));
}

/// Every kind of picture page counts towards one limit over all jobs. The page that would pass it is named, nothing is
/// sent, and a dry run stops there too where it makes the pages.
#[test]
fn a_print_stops_at_the_page_whose_pictures_pass_the_limit() {
    let mut s = session(1);
    // A picture that doesn't compress, on both pages.
    let mut state = 1_u32;
    let noise = image::RgbImage::from_fn(180, 120, |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgb([(state >> 24) as u8, (state >> 16) as u8, (state >> 8) as u8])
    });
    let mut png = Vec::new();
    noise.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let frame = s.execute("frame.create", &json!({"rect": [0, 0, PAGE.0, PAGE.1], "content": "graphic"})).unwrap()["id"].clone();
    s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(&png), "name": "noise.png", "frame": frame})).unwrap();
    s.execute("object.fit", &json!({"ids": [frame], "mode": "fitContentToFrame"})).unwrap();
    s.execute("layout.pages.duplicateSpread", &json!({"spread": 0})).unwrap();
    for (what, help, dry_makes_pages) in [
        (json!({"colorMode": "separations", "plateResolution": 150}), "fewer inks", true),
        (json!({"colorMode": "separations", "plateResolution": 150, "separationsOutput": "proof"}), "`plateResolution`", true),
        (json!({"colorMode": "rgb", "plateResolution": 150, "simulateOverprint": true}), "`plateResolution`", true),
        (json!({"asBitmap": true, "bitmapResolution": 72}), "`bitmapResolution`", true),
        (json!({"colorMode": "gray"}), "fewer pages", false),
    ] {
        let mut sent = 0;
        let mut within = |limit: usize, more: Value| {
            let mut p = what.clone();
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            print_within(&mut s, &p, craft_print::backend(), limit, |_, _| {
                sent += 1;
                Ok(String::new())
            })
        };
        let bytes = within(usize::MAX, json!({})).unwrap()["bytes"].as_u64().unwrap() as usize;
        assert!(within(bytes * 2, json!({})).is_ok(), "{what}");
        for jobs in [json!({}), json!({"pagesPerJob": 1})] {
            let refused = within(bytes * 3 / 4, jobs).unwrap_err().to_string();
            assert!(refused.contains("page 2:") && refused.contains(help) && !refused.contains("jobs"), "{what}: {refused}");
        }
        assert_eq!(within(bytes * 3 / 4, json!({"dryRun": true})).is_err(), dry_makes_pages, "{what}");
        assert_eq!(sent, 2, "only the two whole prints are sent: {what}");
    }
}

/// Only an ink that prints on a plate of its own has a screen to refuse the job for.
#[test]
fn an_ink_without_a_plate_does_not_stop_the_print() {
    let stored = json!({"colorMode": "separations", "plateResolution": 300, "dryRun": true});
    let mut set = stored.clone();
    set["inks"] = json!([{"ink": "Gold", "frequency": 175}]);
    let mut s = four_inks();
    s.execute("ink.options", &json!({"ink": "Gold", "frequency": 175})).unwrap();
    for job in [&stored, &set] {
        let refused = refusal(&mut s, job.clone());
        assert!(refused.contains("too high for 300 dpi") && refused.contains("Gold"), "{refused}");
    }
    for without in [
        json!({"ink": "Gold", "print": false}),
        json!({"ink": "Gold", "alias": "Black"}),
        json!({"ink": "Gold", "toProcess": true}),
        json!({"allToProcess": true}),
    ] {
        s.execute("ink.options", &without).unwrap();
        for job in [&stored, &set] {
            let result = s.execute("file.print", job).unwrap_or_else(|e| panic!("{without}: {e}"));
            assert!(!plates(&result, 0).contains(&"Gold"), "{without}: {result}");
        }
    }
}

/// The job's dot shape, an ink's own, and what has none.
#[test]
fn dot_shapes_change_the_dots_and_not_the_ink() {
    let mut s = session(1);
    swatch(&mut s, "Tints", [40, 40, 0, 40], false);
    fill(&mut s, [10.0, 10.0, 110.0, 110.0], "Tints");
    let screen = |ink: &str, shape: Value| json!({"ink": ink, "frequency": 60, "angle": 45, "dotShape": shape});
    let job =
        |all: &str, cyan: Value| json!({"colorMode": "separations", "dotShape": all, "inks": [screen("Cyan", cyan), screen("Magenta", json!(null))]});
    let (pdf, result) = printed(&mut s, job("line", json!("diamond")));
    let plates = &result["separations"]["pages"][0]["plates"];
    assert_eq!((&plates[0]["dotShape"], &plates[1]["dotShape"]), (&json!("diamond"), &json!("line")), "{result}");
    assert!(plates[2].get("dotShape").is_none() && !mentions(&result, "dotShape"), "Black has no screen and nothing of its own: {result}");
    // One angle, so only the shape tells the plates apart.
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for (word, _) in super::DOT_SHAPES {
        let (share, cut) = inked(&printed(&mut s, job(word, json!(null))).0, 1, (60.0, 60.0));
        assert!((share - 0.4).abs() < 0.06, "{word}: {share}");
        assert!(!seen.contains(&cut), "{word} is a shape of its own");
        seen.push(cut);
    }
    let same = printed(&mut s, job("round", json!("diamond"))).0;
    assert!(inked(&pdf, 0, (60.0, 60.0)).1 == inked(&same, 0, (60.0, 60.0)).1, "an ink's own shape wins over the job's");

    let mut vain = job("round", json!(null));
    vain["inks"].as_array_mut().unwrap().push(json!({"ink": "Black", "dotShape": "square"}));
    assert!(mentions(&printed(&mut s, vain).1, "dotShape has no effect on Black: no frequency"));
    let unscreened = json!({"colorMode": "separations", "dotShape": "line"});
    assert!(mentions(&printed(&mut s, unscreened).1, "no ink has a frequency"));
    for bad in [json!("star"), json!(3), json!(["line"])] {
        assert!(refusal(&mut s, json!({"colorMode": "separations", "dotShape": bad})).contains("round, ellipse, line, square or diamond"));
        assert!(refusal(&mut s, json!({"colorMode": "separations", "inks": [{"ink": "Cyan", "dotShape": bad}]})).contains("diamond"));
    }
}

/// S08, S10.
#[test]
fn an_ink_with_a_frequency_prints_as_dots_of_its_tint() {
    let mut s = session(1);
    swatch(&mut s, "Tints", [40, 0, 40, 40], false);
    fill(&mut s, [10.0, 10.0, 50.0, 50.0], "Tints");
    let screens = json!([{"ink": "Cyan", "frequency": 60, "angle": 465}, {"ink": "Black", "frequency": 60}]);
    let job = json!({"colorMode": "separations", "inks": screens});
    let (pdf, result) = printed(&mut s, job.clone());
    let reported = &result["separations"]["pages"][0]["plates"];
    assert_eq!(reported[0], json!({"ink": "Cyan", "screened": true, "frequency": 60.0, "angle": 105.0}));
    assert_eq!(reported[1], json!({"ink": "Yellow", "screened": false}));
    let [cyan, yellow, black] = [0, 1, 2].map(|page| inked(&pdf, page, (30.0, 30.0)));
    for (ink, (share, _)) in [("cyan", &cyan), ("yellow", &yellow), ("black", &black)] {
        assert!((share - 0.4).abs() < 0.06, "{ink}: {share}");
    }
    let extreme = |cut: &[u8]| cut.iter().filter(|v| **v < 10 || **v > 245).count() * 2 > cut.len();
    assert!(extreme(&cyan.1) && extreme(&black.1) && !extreme(&yellow.1), "dots of full ink, and a flat tint");
    assert!(cyan.1 != black.1, "the angles differ");
    assert!(printed(&mut s, job).0 == pdf, "the same screens give the same plates");

    let screened = |lpi: f64| json!({"colorMode": "separations", "dryRun": true, "inks": [{"ink": "Cyan", "frequency": lpi}]});
    assert!(refusal(&mut s, screened(400.0)).contains("`inks.frequency` of Cyan: 400 lpi is too high for 600 dpi"));
    assert!(refusal(&mut s, screened(5.0)).contains("from 10 to 400"));
    assert!(mentions(&s.execute("file.print", &screened(200.0)).unwrap(), "fewer than 17 grey levels"));
    // Twelve inches across is more than the renderer draws at 2400 dpi.
    s.execute("file.new", &json!({"width": 864, "height": 36, "pages": 1, "facingPages": false})).unwrap();
    swatch(&mut s, "K", [0, 0, 0, 100], false);
    fill(&mut s, [0.0, 0.0, 36.0, 36.0], "K");
    let wide = json!({"colorMode": "separations", "plateResolution": 2400, "dryRun": true, "inks": [{"ink": "Black", "frequency": 200}]});
    let result = s.execute("file.print", &wide).unwrap();
    assert!(result["separations"]["pages"][0]["dpi"].as_f64().unwrap() < 700.0, "{result}");
    assert!(mentions(&result, "not the 2400 dpi asked for") && mentions(&result, "fewer than 17 grey levels"), "{result}");
}

/// S11: a cyan square under a black one that overprints it.
#[test]
fn simulate_overprint_mixes_the_inks_that_overprint() {
    let mut s = session(1);
    swatch(&mut s, "C", [100, 0, 0, 0], false);
    swatch(&mut s, "K50", [0, 0, 0, 50], false);
    fill(&mut s, [10.0, 10.0, 110.0, 110.0], "C");
    let over = fill(&mut s, [60.0, 10.0, 170.0, 110.0], "K50");
    s.execute("object.attributes", &json!({"overprintFill": true, "ids": [over]})).unwrap();
    let (both, alone) = ((85.0, 60.0), (150.0, 60.0));
    for mode in ["rgb", "cmyk", "gray"] {
        let seen = |s: &mut Session, on: bool| {
            let (pdf, result) = printed(s, json!({"colorMode": mode, "simulateOverprint": on, "plateResolution": 150}));
            assert_eq!(mentions(&result, "Simulate Overprint: pages are printed as pictures"), on);
            let seen = Seen::new(&pdf, 0);
            [seen.at(both), seen.at(alone)].map(|rgb| rgb.iter().map(|v| i32::from(*v)).sum::<i32>())
        };
        let [mixed, black] = seen(&mut s, true);
        assert!(mixed < black - 60, "{mode}: {mixed} over cyan, {black} alone");
        // RGB pages have no overprint: the upper colour covers the lower one.
        if mode == "rgb" {
            let [mixed, black] = seen(&mut s, false);
            assert!(mixed.abs_diff(black) < 15, "{mixed} over cyan, {black} alone");
        }
    }
    for (params, why) in [
        (json!({"simulateOverprint": true}), "other than Leave Unchanged"),
        (json!({"simulateOverprint": true, "colorMode": "separations"}), "separations keep overprint on the plates"),
        (json!({"simulateOverprint": true, "colorMode": "rgb", "asBitmap": true}), "already bitmaps"),
    ] {
        assert!(refusal(&mut s, params).contains(why), "{why}");
    }
}

/// Every picture mixed from plates shows a Lab spot by its Lab values when the Ink Manager says so, in each colour mode
/// and into another device's CMYK; the plates and a CMYK spot stay as they are.
#[test]
fn pictures_of_the_plates_follow_the_lab_switch() {
    let mut s = session(1);
    // Brighter than any CMYK print.
    s.execute("swatch.create", &json!({"name": "Vivid", "spot": true, "color": {"model": "lab", "l": 60, "a": 90, "b": 70}})).unwrap();
    let half = fill(&mut s, [10.0, 10.0, 50.0, 50.0], "Vivid");
    // CMYK of a solid that no press can print is much the same from either; a tint isn't.
    s.execute("object.fill", &json!({"swatch": "Vivid", "tint": 0.5, "ids": [half]})).unwrap();
    fill(&mut s, [10.0, 70.0, 50.0, 110.0], "Gold");
    let (vivid, gold) = ((30.0, 30.0), GOLD);
    let mut both = |job: &Value| {
        [false, true].map(|on| {
            s.execute("ink.options", &json!({"useLabForSpots": on})).unwrap();
            printed(&mut s, job.clone()).0
        })
    };
    let overprint = |mode: &str| json!({"colorMode": mode, "simulateOverprint": true, "plateResolution": 150});
    let mut other_device = overprint("cmyk");
    other_device["colorManagement"] = json!({"profile": designcraft_color::cms::GENERIC_CMYK});
    for job in [
        json!({"colorMode": "separations", "separationsOutput": "proof", "plateResolution": 150}),
        overprint("rgb"),
        overprint("gray"),
        overprint("cmyk"),
        other_device,
    ] {
        let [off, on] = both(&job).map(|pdf| Seen::new(&pdf, 0));
        assert_ne!(off.at(vivid), on.at(vivid), "{job}");
        assert_eq!(off.at(gold), on.at(gold), "{job}");
    }
    let [off, on] = both(&json!({"colorMode": "separations", "plateResolution": 150}));
    for page in 0..2 {
        assert!(Seen::new(&off, page).0 == Seen::new(&on, page).0, "plate {page}");
    }
}

/// No picture mixed from plates shows a varnish, in any colour mode or into another device's CMYK, unless it is of that
/// plate alone. The plate itself prints.
#[test]
fn pictures_of_the_plates_draw_a_varnish_clear() {
    let mut s = four_inks();
    s.execute("ink.options", &json!({"ink": "Gold", "varnish": true})).unwrap();
    let proof = json!({"colorMode": "separations", "separationsOutput": "proof", "plateResolution": 150});
    let overprint = |mode: &str| json!({"colorMode": mode, "simulateOverprint": true, "plateResolution": 150});
    let mut other_device = overprint("cmyk");
    other_device["colorManagement"] = json!({"profile": designcraft_color::cms::GENERIC_CMYK});
    for job in [proof.clone(), overprint("rgb"), overprint("gray"), overprint("cmyk"), other_device] {
        let seen = Seen::new(&printed(&mut s, job.clone()).0, 0);
        assert_eq!(seen.at(GOLD), seen.at(PAPER), "{job}");
        assert_ne!(seen.at(MAGENTA), seen.at(PAPER), "{job}");
    }

    let mut alone = proof;
    alone["inks"] = json!(["Cyan", "Magenta", "Yellow", "Black"].map(|ink| json!({"ink": ink, "print": false})));
    assert!(!Seen::new(&printed(&mut s, alone).0, 0).paper(GOLD));
    let (pdf, result) = printed(&mut s, json!({"colorMode": "separations", "plateResolution": 150}));
    let plate = plates(&result, 0).iter().position(|ink| *ink == "Gold").expect("the varnish's plate");
    assert!(Seen::new(&pdf, plate).dark(GOLD));
}

/// PRE-P04 S10: the first warning names the spots that lose their plates, as the Ink Manager has them.
#[test]
fn simulate_overprint_warns_first_about_the_spots_it_prints_as_process() {
    let mut s = session(1);
    swatch(&mut s, "Navy", [100, 80, 0, 40], true);
    let first = |s: &mut Session, on: bool| {
        let result = s.execute("file.print", &json!({"colorMode": "rgb", "simulateOverprint": on, "dryRun": true})).unwrap();
        result["warnings"][0].as_str().unwrap_or_default().to_owned()
    };
    assert!(first(&mut s, true).starts_with("Spot colors (Gold, Navy) print as process colors"));
    assert!(!first(&mut s, false).contains("Spot colors"));
    s.execute("ink.options", &json!({"ink": "Gold", "toProcess": true})).unwrap();
    assert!(first(&mut s, true).starts_with("Spot colors (Navy) print as process colors"));
    s.execute("ink.options", &json!({"allToProcess": true})).unwrap();
    assert!(!first(&mut s, true).contains("Spot colors"));
}

/// PRE-P04 S11: a swatch's overprint default, an object style's overprint and the footnote rule's mix with the cyan
/// beneath them in the printed picture.
#[test]
fn simulate_overprint_shows_a_swatchs_a_styles_and_the_footnote_rules_overprint() {
    let mut s = session(1);
    swatch(&mut s, "C", [100, 0, 0, 0], false);
    swatch(&mut s, "Gloss", [0, 0, 60, 0], true);
    fill(&mut s, [0.0, 0.0, PAGE.0, PAGE.1], "C");
    fill(&mut s, [10.0, 10.0, 50.0, 50.0], "Gloss");
    s.execute("style.object.create", &json!({"name": "Varnished", "fromSelection": false, "fill": "Gold"})).unwrap();
    let styled = s.execute("frame.create", &json!({"rect": [70, 10, 110, 50]})).unwrap()["id"].clone();
    s.execute("style.object.apply", &json!({"name": "Varnished", "ids": [styled]})).unwrap();
    let noted = s.execute("frame.create", &json!({"rect": [10, 60, 170, 115], "content": "text", "text": "Text"})).unwrap();
    s.execute("text.select", &json!({"story": noted["story"], "anchor": 4, "focus": 4})).unwrap();
    s.execute("footnote.insert", &json!({"text": "Note"})).unwrap();
    s.execute("footnote.options", &json!({"rule": {"weight": 10, "width": 100, "color": "Gold"}})).unwrap();
    let rule = {
        let doc = &s.doc().unwrap().doc;
        let item = doc.item(designcraft_doc::ItemId(noted["id"].as_u64().unwrap())).unwrap();
        let story = item.text_frame().unwrap().story;
        let center = s.cache.get(doc, story, None).frames[0].decos[0].rect.center();
        let at = doc.text_xf(item) * center;
        (at.x, at.y)
    };
    let mut reds = |on: bool| {
        s.execute("swatch.options", &json!({"name": "Gloss", "overprint": on})).unwrap();
        s.execute("style.object.edit", &json!({"name": "Varnished", "fill": {"overprint": on}})).unwrap();
        s.execute("footnote.options", &json!({"rule": {"overprint": on}})).unwrap();
        let (pdf, _) = printed(&mut s, json!({"colorMode": "rgb", "simulateOverprint": true, "plateResolution": 150}));
        let seen = Seen::new(&pdf, 0);
        [(30.0, 30.0), (90.0, 30.0), rule].map(|at| seen.at(at)[0])
    };
    let (mixed, alone) = (reds(true), reds(false));
    for (what, (mixed, alone)) in ["swatch", "object style", "footnote rule"].into_iter().zip(mixed.into_iter().zip(alone)) {
        assert!(mixed.saturating_add(60) < alone, "{what}: the cyan takes the red away, {mixed} against {alone}");
    }
}

/// Black text and line art stay on the black ink in the document's own CMYK, and spots print as
/// the CMYK of their colour.
#[test]
fn simulate_overprint_in_the_documents_cmyk_keeps_its_numbers() {
    let mut s = four_inks();
    let (pdf, result) = printed(&mut s, json!({"colorMode": "cmyk", "simulateOverprint": true, "plateResolution": 150}));
    assert_eq!(result["colour"]["conversion"], "destination", "{result}");
    let plates = craft_prepress::plates(&pdf, 0, 72.0, &Default::default()).unwrap();
    let tints = |(x, y): (f64, f64)| [0, 1, 2, 3].map(|ink: usize| plates.planes[ink][y as usize * plates.width as usize + x as usize]);
    assert_eq!((tints(BLACK), tints(CYAN), tints(PAPER)), ([0, 0, 0, 255], [255, 0, 0, 0], [0; 4]));
    let [_, _, yellow, black] = tints(GOLD);
    assert!(yellow > 120 && black < 120, "Gold is mostly yellow: {:?}", tints(GOLD));
}

/// A proof that keeps the document's CMYK numbers is made from the plates, spot inks included.
#[test]
fn a_proof_from_the_plates_shows_spot_inks() {
    let mut s = four_inks();
    let proof = json!({"source": "proof", "proof": {"preserveCmyk": true}});
    let seen = Seen::new(&printed(&mut s, json!({"colorManagement": proof, "proofResolution": 72})).0, 0);
    assert!(!seen.paper(GOLD) && !seen.paper(CYAN) && seen.paper(PAPER), "{:?} {:?} {:?}", seen.at(GOLD), seen.at(CYAN), seen.at(PAPER));
}

/// A varnish is a clear coating: no picture of the inks together shows it, and it keeps its plate.
#[test]
fn pictures_of_the_plates_leave_a_varnish_clear() {
    let mut s = four_inks();
    s.execute("ink.options", &json!({"ink": "Gold", "varnish": true})).unwrap();
    for job in [
        json!({"colorMode": "separations", "separationsOutput": "proof", "plateResolution": 150}),
        json!({"colorMode": "rgb", "simulateOverprint": true, "plateResolution": 150}),
        json!({"colorMode": "gray", "simulateOverprint": true, "plateResolution": 150}),
        json!({"colorMode": "cmyk", "simulateOverprint": true, "plateResolution": 150}),
    ] {
        let seen = Seen::new(&printed(&mut s, job.clone()).0, 0);
        assert!(seen.paper(GOLD) && !seen.paper(MAGENTA), "{job}: {:?} {:?}", seen.at(GOLD), seen.at(MAGENTA));
    }
    let (_, result) = printed(&mut s, json!({"colorMode": "separations", "plateResolution": 150}));
    assert!(plates(&result, 0).contains(&"Gold"), "{result}");
}

/// S12, S07, S13.
#[test]
fn a_proof_shows_the_plates_that_print_in_their_colours() {
    let mut s = four_inks();
    let job = |inks: Value| json!({"colorMode": "separations", "separationsOutput": "proof", "plateResolution": 150, "inks": inks});
    let (pdf, result) = printed(&mut s, job(json!([{"ink": "Black", "print": false}])));
    assert_eq!((&result["pages"], &result["proof"]), (&json!(1), &json!(true)), "{result}");
    let seen = Seen::new(&pdf, 0);
    let ([r, _, b], [gr, _, gb]) = (seen.at(CYAN), seen.at(GOLD));
    assert!(
        b > r.saturating_add(80) && gr > gb.saturating_add(60) && seen.paper(BLACK),
        "{:?} {:?} {:?}",
        seen.at(CYAN),
        seen.at(GOLD),
        seen.at(BLACK)
    );
    assert!(!Seen::new(&printed(&mut s, job(json!(null))).0, 0).paper(BLACK));

    for (params, why) in [
        (json!({"colorMode": "rgb", "flip": "horizontal"}), "apply to Composite Gray and separations"),
        (json!({"colorMode": "cmyk", "negative": true}), "apply to Composite Gray and separations"),
        (json!({"colorMode": "separations", "separationsOutput": "proof", "flip": "both"}), "not to a proof"),
        (json!({"colorMode": "inRipSeparations"}), "In-RIP separations aren't available"),
        (json!({"colorMode": "separations", "asBitmap": true}), "already bitmaps"),
        (json!({"inks": [{"ink": "cyan"}, {"ink": "Cyan"}]}), "twice"),
        (json!({"inks": [{"ink": "Gold", "tint": 5}]}), "unknown `inks` setting"),
    ] {
        assert!(refusal(&mut s, params).contains(why), "{why}");
    }
}

#[test]
fn a_job_in_another_mode_leaves_out_what_was_stored_for_plates() {
    let mut s = session(1);
    let stored = json!({"colorMode": "separations", "flip": "both", "negative": true, "inks": [{"ink": "Gold", "print": false}]});
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored})).unwrap();
    for (given, film) in [
        (json!({}), true),
        (json!({"colorMode": "gray"}), true),
        (json!({"colorMode": "rgb"}), false),
        (json!({"colorMode": "unchanged"}), false),
        (json!({"separationsOutput": "proof"}), false),
    ] {
        let mut p = given.clone();
        p["useDocumentSettings"] = json!(true);
        let p = effective_params(&s, "file.print", OutputKind::Print, &p).unwrap();
        let settings = Separation::parse("file.print", &p).unwrap_or_else(|e| panic!("{given}: {e}"));
        assert_eq!(settings.film, Film { horizontal: film, vertical: film, negative: film }, "{given}");
    }
}

/// What the document and the job say of one ink, and what the page paints with it.
#[derive(Clone, Copy, Debug)]
struct Case {
    document: bool,
    job: Option<bool>,
    painted: bool,
}

/// Every mix of the flags of the document and the job, spots of their own, converted and aliased, and
/// pages that paint a listed ink or not, against a list worked out ink by ink.
#[test]
fn a_page_prints_the_plates_the_model_says_in_its_order() {
    // Two spots of the document, a placed graphic's ink with settings and one without.
    const SPOTS: [&str; 4] = ["Gold", "Silver", "Logo", "Varnish"];
    const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];
    let cases: Vec<Case> = [true, false]
        .into_iter()
        .flat_map(|document| [None, Some(true), Some(false)].map(|job| (document, job)))
        .flat_map(|(document, job)| [true, false].map(|painted| Case { document, job, painted }))
        .collect();
    let mut state = 1_u32;
    let mut pick = |below: usize| {
        // The Lehmer generator of ISO C++'s minstd_rand.
        state = (u64::from(state) * 48_271 % 2_147_483_647) as u32;
        state as usize % below
    };
    for round in 0..3000 {
        let of = |pick: &mut dyn FnMut(usize) -> usize| cases[pick(cases.len())];
        let process = PROCESS.map(|ink| (ink, of(&mut pick)));
        let spots = SPOTS.map(|ink| (ink, of(&mut pick)));
        // Gold on its own plate, converted, or on Silver's; and all spots converted.
        let (gold, all) = (pick(3), pick(4) == 0);

        let mut doc = Document::new(&NewDocument::default());
        let color = |k| designcraft_color::Color::cmyk(0.0, 0.2, 0.8, k);
        for (at, ink) in SPOTS.into_iter().take(2).enumerate() {
            let value = SwatchValue::Color { color: color(at as f32 / 4.0), color_type: ColorType::Spot };
            doc.swatches.push(Swatch {
                name: ink.into(),
                value,
                locked: false,
                named: true,
                hidden: false,
                overprint: false,
                imported: false,
                mixed: None,
            });
        }
        doc.inks.all_to_process = all;
        match gold {
            1 => doc.inks.to_process.push("Gold".into()),
            2 => doc.inks.aliases.push(("Gold".into(), "Silver".into())),
            _ => {}
        }
        let mut entries = Vec::new();
        for (ink, case) in process.into_iter().chain(spots) {
            // Varnish has no settings in the document.
            if ink != "Varnish" {
                doc.inks.set(ink, |settings| settings.print = case.document);
            }
            if let Some(print) = case.job {
                entries.push(json!({"ink": ink, "print": print}));
            }
        }
        // The order of the job's entries doesn't matter.
        let turn = pick(entries.len().max(1));
        entries.rotate_left(turn);

        // The page as the PDF has it: a spot without a plate of its own isn't an ink there.
        let own = |ink: &str| ink != "Gold" || gold == 0;
        let mut found = InkSet::new();
        let mut painted: Vec<&str> = spots.iter().filter(|(ink, case)| case.painted && !all && own(ink)).map(|(ink, _)| *ink).collect();
        let turn = pick(painted.len().max(1));
        painted.rotate_left(turn);
        for &ink in &painted {
            found.add(Ink::Spot(Spot { name: ink.into(), alternate: Alternate::Lab([50.0, 0.0, 0.0]), solidity: None }));
        }

        let prints = |ink: &str, case: Case| case.job.unwrap_or(case.document || ink == "Varnish");
        let mut expected: Vec<&str> = process.iter().filter(|(ink, case)| prints(ink, *case)).map(|(ink, _)| *ink).collect();
        // Logo is listed when it has settings that differ from the defaults, else it comes after the listed inks, in the order the page paints them.
        let rank = |ink: &str, case: Case| match ink {
            "Gold" | "Silver" => 0,
            "Logo" if !case.document => 1,
            _ => 2 + painted.iter().position(|p| *p == ink).unwrap_or(0),
        };
        let mut on_plates: Vec<(usize, &str)> =
            spots.iter().filter(|(ink, case)| painted.contains(ink) && prints(ink, *case)).map(|(ink, case)| (rank(ink, *case), *ink)).collect();
        on_plates.sort_by_key(|(rank, _)| *rank);
        expected.extend(on_plates.iter().map(|(_, ink)| *ink));

        let settings = Separation::parse("file.print", &json!({"colorMode": "separations", "inks": entries})).unwrap();
        let page = PagePlates::new(&doc, &settings, &settings.inks("file.print", &doc).unwrap(), &found);
        let got: Vec<&str> = page.plates.iter().map(|(_, ink)| ink.name.as_str()).collect();
        assert_eq!(got, expected, "round {round}: {process:?} {spots:?} gold {gold} all {all}");
        for (id, ink) in &page.plates {
            assert_eq!(found.get(*id).unwrap().name(), ink.name, "the plate is that ink's");
        }
    }
}

/// Flips and the negative against each pixel's place worked out by itself.
#[test]
fn film_moves_each_pixel_to_its_mirrored_place() {
    for (width, height) in [(1, 1), (4, 3), (5, 2), (3, 5)] {
        let page: Vec<u8> = (0..width * height).map(|v| v as u8 * 7).collect();
        for bits in 0..8 {
            let film = Film { horizontal: bits & 1 != 0, vertical: bits & 2 != 0, negative: bits & 4 != 0 };
            let mut turned = page.clone();
            film.apply(&mut turned, width);
            for y in 0..height {
                for x in 0..width {
                    let from = (if film.horizontal { width - 1 - x } else { x }, if film.vertical { height - 1 - y } else { y });
                    let v = page[from.1 * width + from.0];
                    assert_eq!(turned[y * width + x], if film.negative { 255 - v } else { v }, "{film:?} {width}×{height} at {x}, {y}");
                }
            }
        }
    }
}

/// Yellow left of cyan on each page, meeting at x = 90 pt.
fn abutting(pages: usize) -> Session {
    let mut s = session(pages);
    swatch(&mut s, "Y", [0, 0, 100, 0], false);
    swatch(&mut s, "C", [100, 0, 0, 0], false);
    for page in 0..pages {
        for (rect, name) in [([20, 20, 90, 100], "Y"), ([90, 20, 160, 100], "C")] {
            let id = s.execute("frame.create", &json!({"rect": rect, "spread": page})).unwrap()["id"].clone();
            s.execute("object.fill", &json!({"swatch": name, "ids": [id]})).unwrap();
        }
    }
    s.execute("trap.presetSave", &json!({"name": "Wide", "settings": {"widthDefault": 4, "widthBlack": 4}})).unwrap();
    s
}

/// How far, in points, the ink of the grey page `page` of `pdf` runs along the middle of the page from its left end.
fn ink_reaches(pdf: &[u8], page: usize) -> f64 {
    let seen = Seen::new(pdf, page);
    let last = (0..PAGE.0 as usize * 2).rev().map(|x| x as f64 / 2.0).find(|x| seen.dark((*x, 60.0)));
    last.unwrap_or(0.0)
}

#[test]
fn separations_are_trapped_with_each_pages_preset_when_the_job_asks() {
    let mut s = abutting(3);
    s.execute("trap.assign", &json!({"preset": "Wide", "pages": "1"})).unwrap();
    s.execute("trap.assign", &json!({"preset": "[No Trap Preset]", "pages": "2"})).unwrap();
    let before = s.doc().unwrap().doc.clone();
    let job = |trapping: &str| json!({"colorMode": "separations", "plateResolution": 300, "trapping": trapping});
    let (off, result) = printed(&mut s, job("off"));
    assert_eq!(result["trapping"], json!({"mode": "off"}));
    let (on, result) = printed(&mut s, job("builtIn"));
    assert_eq!(s.doc().unwrap().doc, before, "traps are no part of the document");

    // A cyan and a yellow page for each document page. Page 3 has the [Default] quarter point.
    let yellow = |pdf: &[u8]| [1, 3, 5].map(|page| ink_reaches(pdf, page));
    let (without, with) = (yellow(&off), yellow(&on));
    assert!((without[0] - 90.0).abs() < 1.0 && without[0] == without[1] && without[1] == without[2], "{without:?}");
    assert!((with[0] - without[0] - 4.0).abs() < 1.0, "four points into the cyan: {with:?}");
    assert_eq!(with[1], without[1], "page 2 is left alone");
    for page in [0, 2, 4] {
        assert_eq!(Seen::new(&on, page).0, Seen::new(&off, page).0, "the darker colour keeps its outline");
    }

    let pages = result["trapping"]["pages"].as_array().unwrap();
    let trapped: Vec<_> = pages.iter().map(|page| (page["preset"].as_str().unwrap(), page["trapped"] == true)).collect();
    assert_eq!(trapped, [("Wide", true), ("[No Trap Preset]", false), ("[Default]", true)]);
    assert!(pages[0]["traps"].as_u64() > pages[2]["traps"].as_u64() && pages[2]["traps"].as_u64() > Some(0), "{result}");
    assert!(result["trapping"]["estimate"]["memoryBytes"].as_u64() > Some(0));
    let summary = s.execute("file.printSummary", &job("builtIn")).unwrap().to_string();
    assert!(summary.contains("Application Built-In, 2 of 3 pages"), "{summary}");
}

#[test]
fn only_separations_take_traps_and_a_stored_choice_stays_with_them() {
    let mut s = abutting(1);
    for (params, says) in [
        (json!({"trapping": "builtIn"}), "separations only"),
        (json!({"colorMode": "cmyk", "simulateOverprint": true, "trapping": "builtIn"}), "separations only"),
        (json!({"colorMode": "separations", "trapping": "inRip"}), "In-RIP trapping isn't available in this build"),
        (json!({"colorMode": "separations", "trapping": true}), "off, builtIn"),
    ] {
        let why = refusal(&mut s, params);
        assert!(why.contains(says), "{why}");
    }
    let (_, composite) = printed(&mut s, json!({"trapping": "off"}));
    assert_eq!(composite["trapping"], json!({"mode": "off", "reason": "composite output"}));

    let settings = json!({"colorMode": "separations", "plateResolution": 300, "trapping": "builtIn"});
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": settings})).unwrap();
    let (_, stored) = printed(&mut s, json!({"useDocumentSettings": true}));
    assert_eq!(stored["trapping"]["mode"], "builtIn");
    let (_, composite) = printed(&mut s, json!({"useDocumentSettings": true, "colorMode": "cmyk"}));
    assert_eq!(composite["trapping"]["mode"], "off");
}

#[test]
fn a_trapped_job_says_what_got_no_traps() {
    let mut s = abutting(1);
    // A quarter point is under a pixel at 150 dpi, and half a point for black isn't.
    let (_, result) = printed(&mut s, json!({"colorMode": "separations", "plateResolution": 150, "trapping": "builtIn"}));
    assert!(mentions(&result, "at least 288 dpi") && !mentions(&result, "no abutting colours"), "{result}");

    let mut alone = session(1);
    fill(&mut alone, [20.0, 20.0, 90.0, 100.0], "Gold");
    let (_, result) = printed(&mut alone, json!({"colorMode": "separations", "plateResolution": 300, "trapping": "builtIn"}));
    assert!(mentions(&result, "no abutting colours need a trap"), "{result}");

    // A page that needs too much memory stops the job before anything is made.
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 240, "height": 300, "facingPages": false})).unwrap();
    (0..28).for_each(|n| swatch(&mut s, &format!("Spot {n}"), [0, 20, 80, 10], true));
    s.execute("trap.presetSave", &json!({"name": "[Default]", "settings": {"widthDefault": 4, "widthBlack": 4}})).unwrap();
    let why = refusal(&mut s, json!({"colorMode": "separations", "plateResolution": 2400, "trapping": "builtIn"}));
    assert!(why.contains("too large to trap") && why.contains("lower the plate resolution"), "{why}");
}
