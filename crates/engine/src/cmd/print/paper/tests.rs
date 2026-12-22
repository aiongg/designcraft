//! The paper keys of `file.print`: what the job sends, asks the queue for, refuses and keeps.

use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, RulerOrigin};
use designcraft_geom::Rect;
use designcraft_pdf::PdfOptions;
use hayro_syntax::object::Rect as PdfRect;
use serde_json::{Value, json};

use super::super::run::print_with;
use super::super::separation::Film;
use super::stock::{Answer, Stock};
use super::*;
use crate::Session;

fn session(width: f64, height: f64, pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": width, "height": height, "pages": pages, "facingPages": false})).unwrap();
    s
}

/// The PDFs a job with `params` sends and its result.
fn printed(s: &mut Session, params: &Value) -> (Vec<Vec<u8>>, Value) {
    let mut sent = Vec::new();
    let result = print_with(s, params, |pdf, _| {
        sent.push(pdf.to_vec());
        Ok(String::new())
    });
    (sent, result.unwrap_or_else(|why| panic!("{why}: {params}")))
}

fn refusal(s: &mut Session, params: &Value) -> String {
    print_with(s, params, |_, _| panic!("sent: {params}")).expect_err(&params.to_string()).to_string()
}

/// Width and height of each page of `pdf`.
fn sizes(pdf: &[u8]) -> Vec<[f64; 2]> {
    let parsed = hayro_syntax::Pdf::new(pdf.to_vec()).unwrap();
    let size = |page: &hayro_syntax::page::Page<'_>| {
        let media = page.raw().get::<PdfRect>(b"MediaBox".as_slice()).unwrap();
        [media.x1 - media.x0, media.y1 - media.y0]
    };
    parsed.pages().iter().map(size).collect()
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

fn warned(result: &Value, text: &str) -> bool {
    result["warnings"].as_array().unwrap().iter().any(|warning| warning.as_str().unwrap().contains(text))
}

/// A queue with three papers, legal among them.
#[cfg(unix)]
const OFFICE: &str = "*DefaultPageSize: Letter
*PageSize Letter/US Letter: \"\"
*PageSize Legal/US Legal: \"\"
*PageSize A4/A4: \"\"
*PaperDimension Letter/US Letter: \"612 792\"
*PaperDimension LegalSmall/Legal, small margins: \"612 1008\"
*PaperDimension Legal/US Legal: \"612 1008\"
*PaperDimension A4/A4: \"595 842\"
";

/// The queue's key for a paper: its own name for it before another form of the size, a custom size where it takes one.
#[cfg(unix)]
#[test]
fn the_queue_is_asked_for_its_own_paper() {
    use super::stock::offered;
    let catalog = craft_print::cups::parse_ppd_media(OFFICE);
    let ask = |name: &str, size: [f64; 2], media: Option<&str>| offered("file.print", &catalog, name, size, media).map_err(|e| e.to_string());
    let (legal, a4) = ([612.0, 1008.0], [595.28, 841.89]);
    assert_eq!(ask("Legal", legal, None), Ok(Some("Legal".into())));
    assert_eq!(ask("Custom", [1008.0, 612.0], None), Ok(Some("LegalSmall".into())), "another name finds the size, either way round");
    assert_eq!(ask("A4", a4, None), Ok(Some("A4".into())), "a PPD rounds to whole points");
    assert_eq!(ask("A4", a4, Some("A4")), Ok(Some("A4".into())));
    assert!(ask("A4", a4, Some("Legal")).unwrap_err().contains("`media` and `paper` name different sizes"));
    assert!(ask("A4", a4, Some("Nope")).unwrap_err().contains("does not advertise"));
    assert!(ask("Tabloid", [792.0, 1224.0], None).unwrap_err().contains("the printer does not offer Tabloid"));
    let silent = craft_print::cups::MediaCatalog::default();
    assert_eq!(offered("file.print", &silent, "Tabloid", [792.0, 1224.0], None).unwrap(), None);
    let roll = format!(
        "{OFFICE}*VariablePaperSize: True\n*ParamCustomPageSize Width: 1 points 100 700\n*ParamCustomPageSize Height: 2 points 100 5000\n"
    );
    let roll = craft_print::cups::parse_ppd_media(&roll);
    assert_eq!(offered("file.print", &roll, "a custom paper", [3000.0, 300.0], None).unwrap().unwrap(), "Custom.300x3000");
}

/// #2451: a landscape page on legal paper is sent as a landscape legal sheet with the queue's key for legal, and isn't
/// shrunk to letter.
#[test]
fn a_landscape_page_on_legal_paper_is_sent_as_legal() {
    let mut s = session(792.0, 612.0, 1);
    let p = json!({"printer": "Office", "paper": {"size": "legal"}, "orientation": "landscape", "scaling": "exact"});
    let keys = SheetKeys::parse("file.print", &p).unwrap();
    let doc = s.doc().unwrap().doc.clone();
    let legal = [612.0, 1008.0];
    let stock = Stock {
        paper: designcraft_pdf::sheets::Paper::Size(legal),
        name: Some("Legal".into()),
        margins: None,
        media: None,
        told: false,
    };
    let answer = Answer { told: true, key: Some("Legal".into()), margins: Some([18.0, 12.0, 18.0, 12.0]) };
    let sheets = Sheets::on("file.print", &keys, stock, answer);
    let opts = PdfOptions::default();
    let mut pdf = designcraft_pdf::export_pdf_with_report(&doc, &designcraft_compose::Cache::new(), &opts).unwrap();
    let mut job = craft_print::Job { printer: Some("Office".into()), scaling: craft_print::Scaling::ShrinkToFit, ..Default::default() };
    let made = sheets.make((&*doc, &opts, Film::default()), None, &p, &mut pdf, &mut job, None).unwrap();
    assert!(near(sizes(&pdf.bytes)[0], [1008.0, 612.0]));
    assert_eq!((made.sheets, &made.paper["name"], &made.paper["orientation"]), (1, &json!("Legal"), &json!("landscape")));
    let command = craft_print::lp_args(&job);
    assert!(command.contains(&"media=Legal".to_owned()) && command.contains(&"print-scaling=none".to_owned()), "{command:?}");
    // The same job, for a queue nobody can name a paper to: the sheet is legal, and the result says so.
    let (sent, result) = printed(&mut s, &json!({"paper": {"size": "legal"}, "orientation": "landscape"}));
    assert!(near(sizes(&sent[0])[0], [1008.0, 612.0]));
    assert_eq!(result["paper"], json!({"name": "Legal", "width": 1008.0, "height": 612.0, "orientation": "landscape"}));
    assert_eq!(warned(&result, "can't be told the paper"), cfg!(unix), "{result}");
}

/// Without a key that needs sheets the job is the one it was: the same bytes, scaling and no paper.
#[test]
fn a_job_without_paper_keys_stays_as_it_is() {
    let mut s = session(300.0, 200.0, 2);
    let plain = json!({"created": 0});
    let (before, result) = printed(&mut s, &plain);
    assert_eq!((&result["paper"], &result["sheets"]), (&Value::Null, &json!(2)));
    for idle in [
        json!({"paper": {"size": "default"}, "orientation": "auto", "tile": {"mode": "off"}}),
        json!({"position": "topLeft"}),
        json!({"scaling": "shrinkToFit", "tileZeroPoint": [5, 5]}),
    ] {
        let mut p = plain.clone();
        p.as_object_mut().unwrap().extend(idle.as_object().unwrap().clone());
        let (sent, result) = printed(&mut s, &p);
        assert!(sent == before, "{p}");
        assert_eq!(warned(&result, "`position` has no effect with scale to fit"), idle.get("position").is_some(), "{result}");
    }
}

/// Keys that rule each other out, unknown names and numbers out of range send nothing and say why.
#[test]
fn wrong_paper_keys_are_refused() {
    let mut s = session(841.89, 1190.55, 1);
    let exact = |tile: Value| json!({"paper": {"size": "letter"}, "scaling": "exact", "tile": tile});
    for (p, says) in [
        (json!({"paper": {"size": "foolscap"}}), "unknown paper `foolscap` (letter, legal"),
        (json!({"paper": "letter"}), "`paper` is an object"),
        (json!({"paper": {"size": "a4", "colour": 1}}), "unknown `paper.colour`"),
        (json!({"paper": {"size": "a4", "offset": 5}}), "`paper.offset` applies to a custom size only"),
        (json!({"paper": {"size": "custom", "width": 5}}), "`paper.width` must be between 7.2 and 14400 pt"),
        (json!({"paper": {"size": "custom", "height": 99999}}), "`paper.height` must be between 7.2 and 14400 pt"),
        (json!({"paper": {"size": "custom", "height": "tall"}}), "`paper.height` must be between"),
        (json!({"paper": {"size": "custom", "width": 300, "offset": 301}}), "`paper.offset` must be between 0 and 300 pt"),
        (json!({"paper": {"size": "custom", "gap": -1}}), "`paper.gap` must be between 0"),
        (json!({"orientation": "sideways"}), "`orientation` is one of auto, portrait"),
        (json!({"position": 3}), "`position` is one of center"),
        (json!({"scale": {"width": 0}}), "`scale.width` must be between 1 and 1000 percent"),
        (json!({"scale": {"height": 1001}}), "`scale.height` must be between 1 and 1000 percent"),
        (json!({"scale": {"width": 50}, "scaling": "shrinkToFit"}), "exclude each other"),
        (json!({"paper": {"size": "letter"}, "tile": {"mode": "auto"}}), "`tile` needs `scaling` \"exact\" or `scale`"),
        (json!({"scaling": "exact", "tile": {"mode": "auto"}}), "`tile` needs a paper size"),
        (exact(json!({"mode": "auto", "overlap": 400})), "less than half the shorter side of the tile"),
        (exact(json!({"mode": "auto", "overlap": -1})), "`tile.overlap` must be between 0"),
        (exact(json!({"mode": "spiral"})), "`tile.mode` is one of off, auto, autoJustified, manual"),
        (json!({"paper": {"size": "us-business-card"}, "scale": {"width": 1000, "height": 1000}, "tile": {"mode": "auto"}}), "the limit is 1024"),
        (json!({"tileZeroPoint": [1]}), "`tileZeroPoint` must be [x, y]"),
        (json!({"tileZeroPoint": [1, 1e300]}), "`tileZeroPoint` must be [x, y]"),
        (json!({"thumbnails": {"perSheet": 3}}), "must be one of 2, 4, 6, 9, 12, 16, 20, 25"),
        (json!({"thumbnails": {}}), "must be one of 2, 4"),
        (json!({"thumbnails": {"perSheet": 4}, "scale": {"width": 50}}), "can't be combined with `scale` or `tile`"),
        (json!({"thumbnails": {"perSheet": 4}, "scaling": "exact", "tile": {"mode": "manual"}}), "can't be combined with `scale` or `tile`"),
        (json!({"thumbnails": {"perSheet": 4}, "colorMode": "separations"}), "each plate needs a sheet of its own"),
    ] {
        let refused = refusal(&mut s, &p);
        assert!(refused.contains(says), "{p}: {refused}");
        let mut dry = p.clone();
        dry["dryRun"] = json!(true);
        assert_eq!(s.execute("file.print", &dry).unwrap_err().to_string(), refused, "{p}");
    }
}

/// Thumbnails leave marks and bleed out and say so; each job of a split one starts a sheet of its own; and a book read from
/// the right fills its sheets from there.
#[test]
fn thumbnails_of_a_long_document() {
    let mut s = session(612.0, 792.0, 10);
    s.edit(|d, _| {
        d.settings.bleed = [9.0; 4];
        d.settings.right_to_left_binding = true;
        Ok(Value::Null)
    })
    .unwrap();
    let mut p = json!({"thumbnails": {"perSheet": 4}, "paper": {"size": "letter"}, "marks": true, "bleed": true});
    let (sent, result) = printed(&mut s, &p);
    assert_eq!((sent.len(), &result["pages"], &result["sheets"]), (1, &json!(10), &json!(3)));
    assert!(warned(&result, "marks and bleed aren't printed with thumbnails"), "{result}");
    p["previewSheet"] = json!(3);
    let layout = s.execute("file.printLayout", &p).unwrap();
    let sheet = &layout["sheets"][0];
    assert_eq!((&sheet["pages"], &sheet["positions"]), (&json!(["9", "10"]), &json!([9, 10])));
    let [first, second] = [0, 1].map(|at| sheet["thumbnails"][at][0].as_f64().unwrap());
    assert!(first > second, "{sheet}");
    p["pagesPerJob"] = json!(5);
    let (sent, result) = printed(&mut s, &p);
    assert_eq!((sent.len(), &result["sheets"]), (2, &json!(4)));
    assert_eq!(s.execute("file.printLayout", &p).unwrap()["sheetCount"], 4);
}

/// Pages made as pictures go on sheets as the others do: every plate of a page takes as many sheets as the page would, and
/// a page without ink takes none.
#[test]
fn plates_and_pictures_are_tiled_too() {
    let mut s = session(400.0, 300.0, 3);
    let id = s.execute("frame.create", &json!({"rect": [20, 20, 380, 280]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
    let tiled = json!({"paper": {"size": "a6"}, "orientation": "landscape", "scaling": "exact", "tile": {"mode": "auto"}, "pages": "1"});
    let (_, plain) = printed(&mut s, &tiled);
    assert_eq!(plain["sheets"], 2, "{plain}");
    for look in [
        json!({"colorMode": "separations", "plateResolution": 150}),
        json!({"colorMode": "separations", "plateResolution": 150, "separationsOutput": "proof"}),
        json!({"colorMode": "rgb", "simulateOverprint": true, "plateResolution": 150}),
        json!({"asBitmap": true, "bitmapResolution": 72}),
    ] {
        let mut p = tiled.clone();
        p.as_object_mut().unwrap().extend(look.as_object().unwrap().clone());
        let (sent, result) = printed(&mut s, &p);
        assert_eq!(result["sheets"].as_u64().unwrap(), result["pages"].as_u64().unwrap() * 2, "{result}");
        assert!(sizes(&sent[0]).iter().all(|size| near(*size, [419.528, 297.638])), "{result}");
    }
    let blank = json!({"colorMode": "separations", "plateResolution": 150, "paper": {"size": "a6"}, "pages": "2-3"});
    assert!(refusal(&mut s, &blank).contains("no page has ink on a plate that prints"));
}

/// The settings a document keeps come back, the ones of one job are refused, and a job's own key takes the place of the
/// stored ones it rules out.
#[test]
fn stored_paper_settings_give_way_to_the_jobs() {
    let mut s = session(612.0, 792.0, 2);
    let settings = json!({
        "paper": {"size": "custom", "width": 700, "offset": 20}, "orientation": "landscape", "position": "topLeft",
        "scale": {"width": 80, "height": 90}, "tile": {"mode": "auto", "overlap": 10},
    });
    let store = |s: &mut Session, settings: &Value| s.execute("document.outputSettings", &json!({"kind": "print", "settings": settings}));
    store(&mut s, &settings).unwrap();
    assert_eq!(s.execute("document.outputSettings", &json!({"kind": "print"})).unwrap()["settings"], settings);
    for (key, value) in [("tileZeroPoint", json!([1, 2])), ("media", json!("A4")), ("paperSize", json!([10, 10])), ("imageable", json!([1, 1, 1, 1]))] {
        assert!(store(&mut s, &json!({key: value})).unwrap_err().to_string().contains("chosen per job"), "{key}");
    }
    assert!(store(&mut s, &json!({"scale": {"width": 5000}})).is_err());
    for given in [
        json!({}),
        json!({"scaling": "shrinkToFit"}),
        json!({"scaling": "exact"}),
        json!({"paper": {"size": "a4"}}),
        json!({"thumbnails": {"perSheet": 2}}),
        json!({"tile": {"mode": "manual"}}),
        json!({"tile": null, "position": null}),
    ] {
        let mut p = given.clone();
        p["useDocumentSettings"] = json!(true);
        printed(&mut s, &p);
    }
    store(&mut s, &json!({"scaling": "shrinkToFit", "thumbnails": {"perSheet": 4}})).unwrap();
    for given in [json!({"scale": {"width": 50, "height": 50}}), json!({"colorMode": "gray"}), json!({"paper": {"size": "a3"}})] {
        let mut p = given.clone();
        p["useDocumentSettings"] = json!(true);
        printed(&mut s, &p);
    }
    // A booklet has a paper and an orientation of its own.
    store(&mut s, &settings).unwrap();
    let booklet = s.execute("file.bookletPlan", &json!({"useDocumentSettings": true, "paper": "A4"}));
    assert!(booklet.is_ok(), "{booklet:?}");
}

/// The tile of Tile › Manual starts where the rulers have their zero, on each page the same when pages print one by one.
#[test]
fn the_manual_tile_starts_at_the_rulers_zero() {
    let mut d = Document::new(&NewDocument { width: 600.0, height: 800.0, pages: 3, facing_pages: true, ..Default::default() });
    let spread = d.spreads[1].bounds();
    let pages: Vec<Rect> = d.spreads[1].pages.iter().map(|page| page.bounds()).collect();
    let mut starts = |origin, zero: [f64; 2]| {
        d.settings.ruler_origin = origin;
        d.settings.zero_point = zero;
        [spread, pages[0], pages[1]].map(|trim| tile_zero_point(&d, 1, trim))
    };
    assert_eq!(starts(RulerOrigin::Spread, [200.0, 300.0]), [[200.0, 300.0]; 3]);
    assert_eq!(starts(RulerOrigin::Spread, [700.0, 0.0]), [[700.0, 0.0], [100.0, 0.0], [100.0, 0.0]]);
    assert_eq!(starts(RulerOrigin::Page, [50.0, 60.0])[1..], [[50.0, 60.0]; 2]);
    assert_eq!(starts(RulerOrigin::Spine, [0.0, 0.0]), [[600.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
}

/// The named papers have ids that `paper.size` takes.
#[test]
fn every_listed_paper_can_be_named() {
    let mut s = session(100.0, 100.0, 1);
    let listed = s.execute("file.paperSizes", &json!({})).unwrap();
    let mut ids = std::collections::HashSet::new();
    for size in listed["sizes"].as_array().unwrap() {
        let id = size["id"].as_str().unwrap();
        assert!(ids.insert(id.to_owned()), "{id} twice");
        let layout = s.execute("file.printLayout", &json!({"paper": {"size": id}, "orientation": "portrait"})).unwrap();
        assert_eq!((&layout["paper"]["width"], &layout["paper"]["label"]), (&size["width"], &size["name"]), "{id}");
    }
    assert!(ids.contains("letter") && ids.contains("legal-half") && ids.contains("a4"));
}
