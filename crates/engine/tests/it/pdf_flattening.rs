//! Compatibility and transparency flattening of `file.exportPdf`, read back from the file.

use std::sync::atomic::AtomicBool;

use craft_pdf::cos::{Dict, Document, ObjRef, Object};
use designcraft_doc::{AnchoredObject, FlattenerSettings, ItemId, StoryId};
use designcraft_engine::flattener::{RasterReason, RegionKind, SpreadFlattening, report_spread};
use designcraft_engine::separations::{Print, separate};
use designcraft_engine::{Session, cmd::base64_decode};
use serde_json::{Value, json};

fn page() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 240, "height": 240})).unwrap();
    s
}

fn frame(s: &mut Session, rect: [f64; 4]) -> u64 {
    s.execute("frame.create", &json!({"rect": rect, "content": "unassigned"})).unwrap()["id"].as_u64().unwrap()
}

/// The exported file and its warnings.
fn export(s: &mut Session, params: Value) -> Result<(Vec<u8>, String), String> {
    let r = s.execute("file.exportPdf", &params).map_err(|e| e.to_string())?;
    Ok((base64_decode(r["base64"].as_str().unwrap()), r["warnings"].to_string()))
}

/// The version the header gives and the one the XMP metadata gives.
fn versions(pdf: &[u8]) -> (String, String) {
    let text = String::from_utf8_lossy(pdf);
    let xmp = text.split("<pdf:PDFVersion>").nth(1).unwrap_or_default();
    (text.chars().skip(5).take(3).collect(), xmp.chars().take(3).collect())
}

/// COL-205: each standard writes the versions it can be and refuses the others by name; without
/// `compatibility` it writes its own.
#[test]
fn a_file_is_the_pdf_version_asked_for_or_the_export_is_refused() {
    let mut s = page();
    let id = frame(&mut s, [40.0, 40.0, 120.0, 120.0]);
    s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
    let standards: [(&str, &str, &[&str]); 4] = [
        ("none", "1.7", &["1.4", "1.5", "1.6", "1.7"]),
        ("x4", "1.6", &["1.4", "1.5", "1.6"]),
        ("x1a", "1.4", &["1.3", "1.4"]),
        ("a2b", "1.7", &["1.4", "1.5", "1.6", "1.7"]),
    ];
    for (standard, default, allowed) in standards {
        let (pdf, _) = export(&mut s, json!({"standard": standard})).unwrap();
        assert_eq!(versions(&pdf), (default.to_owned(), default.to_owned()), "{standard}");
        for version in ["1.3", "1.4", "1.5", "1.6", "1.7"] {
            let r = export(&mut s, json!({"standard": standard, "compatibility": version}));
            if allowed.contains(&version) {
                assert_eq!(versions(&r.unwrap().0), (version.to_owned(), version.to_owned()), "{standard}");
            } else if standard != "none" {
                let e = r.unwrap_err();
                assert!(e.contains(allowed[0]) && e.contains(allowed[allowed.len() - 1]), "{standard} {version}: {e}");
            }
        }
    }
    let x1a = export(&mut s, json!({"standard": "x1a", "compatibility": "1.3"})).unwrap().0;
    assert_eq!(designcraft_pdf::check_pdfx1a(&x1a), Vec::<String>::new());
    for bad in [json!("1.2"), json!("2.0"), json!(1.4), json!(true), json!({})] {
        assert!(export(&mut s, json!({"compatibility": bad})).unwrap_err().contains("`compatibility`"), "{bad}");
    }
}

/// Showing and hiding objects needs PDF 1.5: below it an interactive export leaves the actions
/// out and says so, rather than failing.
#[test]
fn an_interactive_pdf_below_1_5_leaves_button_actions_out_with_a_warning() {
    let mut s = page();
    let (shower, target) = (frame(&mut s, [20.0, 20.0, 80.0, 60.0]), frame(&mut s, [100.0, 20.0, 160.0, 60.0]));
    s.execute("button.set", &json!({"ids": [target], "action": "firstPage"})).unwrap();
    s.execute("button.set", &json!({"ids": [shower], "action": "showHide", "targets": [{"id": target, "show": true}]})).unwrap();
    let (_, warned) = export(&mut s, json!({"media": true, "compatibility": "1.4"})).unwrap();
    assert!(warned.contains("button actions were left out"), "{warned}");
    let (_, warned) = export(&mut s, json!({"media": true, "compatibility": "1.5"})).unwrap();
    assert!(!warned.contains("button actions were left out"), "{warned}");
}

/// A frame without a stroke: the default one is black, which overprints, and would add regions.
fn filled(s: &mut Session, rect: [f64; 4], swatch: &str) -> u64 {
    let id = frame(s, rect);
    s.execute("object.stroke", &json!({"swatch": "[None]", "ids": [id]})).unwrap();
    s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
    id
}

fn report(s: &Session, settings: &FlattenerSettings) -> SpreadFlattening {
    report_spread(&s.doc().unwrap().doc, &s.cache, 0, settings, &AtomicBool::new(false)).unwrap().expect("not cancelled")
}

/// The report lists the transparent object and what lies under it, not what is above it or away
/// from it, and says which text is outlined and why a region is a picture.
#[test]
fn the_report_names_the_objects_flattening_changes_and_why() {
    let mut s = page();
    let settings = FlattenerSettings::default();
    let below = filled(&mut s, [20.0, 20.0, 100.0, 100.0], "[Black]");
    let away = filled(&mut s, [180.0, 180.0, 220.0, 220.0], "[Black]");
    assert!(!report(&s, &settings).flattened, "nothing is transparent yet");
    let glass = filled(&mut s, [60.0, 60.0, 140.0, 140.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    let above = filled(&mut s, [80.0, 80.0, 90.0, 90.0], "[Black]");

    let r = report(&s, &settings);
    let listed = |r: &SpreadFlattening| r.affected.iter().map(|a| (a.id.0, a.transparent)).collect::<Vec<_>>();
    assert_eq!(listed(&r), [(below, false), (glass, true)], "bottom to top, without {away} and {above}");
    assert!(r.flattened && r.rasterized().count() == 0 && r.vector_pieces() >= 2, "{r:?}");
    let all = FlattenerSettings { raster_vector_balance: 0, ..settings };
    assert_eq!(report(&s, &all).regions.iter().map(|r| r.reason).collect::<Vec<_>>(), [Some(RasterReason::Balance)]);

    // A soft effect is a picture, and text under it is outlined.
    let text = s.execute("frame.create", &json!({"rect": [20, 150, 100, 200], "content": "text", "text": "Hello"})).unwrap()["id"].as_u64().unwrap();
    let soft = filled(&mut s, [40.0, 160.0, 120.0, 190.0], "[Black]");
    s.execute("object.feather", &json!({"ids": [soft], "width": 6})).unwrap();
    let r = report(&s, &settings);
    assert!(r.regions.iter().any(|r| r.kind == RegionKind::Raster && r.reason == Some(RasterReason::Effect)), "{r:?}");
    let outlined: Vec<u64> = r.affected.iter().filter(|a| a.outlined_text).map(|a| a.id.0).collect();
    assert_eq!(outlined, [text]);

    let cancelled = report_spread(&s.doc().unwrap().doc, &s.cache, 0, &settings, &AtomicBool::new(true)).unwrap();
    assert!(cancelled.is_none());
}

/// A yellow rectangle, a cyan one over it at 50 % and a text frame above both.
fn glass(s: &mut Session) -> [u64; 3] {
    let yellow = filled(s, [20.0, 20.0, 120.0, 120.0], "C=0 M=0 Y=100 K=0");
    let cyan = filled(s, [70.0, 70.0, 170.0, 170.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [cyan], "opacity": 0.5})).unwrap();
    let text = s.execute("frame.create", &json!({"rect": [30, 30, 110, 60], "content": "text", "text": "Above", "caret": false})).unwrap();
    [yellow, cyan, text["id"].as_u64().unwrap()]
}

fn flattening(s: &mut Session, params: Value) -> (Vec<u8>, Value) {
    let r = s.execute("file.exportPdf", &params).unwrap();
    (base64_decode(r["base64"].as_str().unwrap()), r["flattening"].clone())
}

/// COL-T07-S01, S02, S03, S06: PDF 1.3 flattens by itself, into vector pieces, and leaves what is
/// above the transparency alone; 1.4 and later keep it live unless a preset is chosen.
#[test]
fn pdf_1_3_flattens_by_itself_and_later_versions_when_asked() {
    let mut s = page();
    glass(&mut s);
    let saved = serde_json::to_value(&s.doc().unwrap().doc).unwrap();
    let (pdf, r) = flattening(&mut s, json!({"compatibility": "1.3"}));
    assert_eq!(versions(&pdf), ("1.3".to_owned(), "1.3".to_owned()));
    let text = String::from_utf8_lossy(&pdf);
    assert!(!designcraft_pdf::has_transparency(&pdf) && !text.contains("/Transparency"));
    assert!(text.contains("/FontFile"), "the text above stays text");
    assert_eq!((&r["reason"], &r["exact"]), (&json!("compatibility"), &json!(true)));
    assert_eq!(
        (&r["totals"]["regionsRaster"], &r["totals"]["regionsVector"], &r["totals"]["outlinedText"]),
        (&json!(0), &json!(3), &json!(0)),
        "{r}"
    );
    assert_eq!(serde_json::to_value(&s.doc().unwrap().doc).unwrap(), saved);

    for version in ["1.4", "1.7"] {
        let (pdf, r) = flattening(&mut s, json!({"compatibility": version}));
        assert!(designcraft_pdf::has_transparency(&pdf), "{version}");
        assert_eq!((&r["reason"], &r["spreads"][0]["flattened"]), (&json!("none"), &json!(false)));
    }
    for flatten in [json!("low"), json!(72)] {
        let (pdf, r) = flattening(&mut s, json!({"flatten": flatten}));
        assert!(!designcraft_pdf::has_transparency(&pdf), "{flatten}");
        assert_eq!((&r["reason"], &r["preset"]["name"].is_string()), (&json!("preset"), &true), "{r}");
    }
}

/// Text on a panel stays text where a transparent object covers another part of the panel, and is
/// not reported as outlined. A panel under a cut one is cut too, though nothing transparent is over it.
#[test]
fn an_object_on_a_cut_one_stays_whole() {
    let mut s = page();
    let lower = filled(&mut s, [10.0, 80.0, 50.0, 200.0], "C=0 M=100 Y=0 K=0");
    let panel = filled(&mut s, [20.0, 20.0, 160.0, 160.0], "C=0 M=0 Y=100 K=0");
    let text = s.execute("frame.create", &json!({"rect": [30, 30, 90, 60], "content": "text", "text": "Whole", "caret": false})).unwrap();
    let glass = filled(&mut s, [120.0, 120.0, 200.0, 200.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"compatibility": "1.3"})).unwrap();
    assert_eq!(r["flattening"]["spreads"][0]["affected"], json!([lower, panel, glass]), "without the text, {}: {}", text["id"], r["flattening"]);
    assert!(!r["warnings"].to_string().contains("converted to outlines"), "{}", r["warnings"]);
    let pdf = base64_decode(r["base64"].as_str().unwrap());
    assert!(String::from_utf8_lossy(&pdf).contains("/FontFile"), "the text is still text");
}

/// COL-T07-S16: the preview reports what the export does, in both blend spaces.
#[test]
fn the_preview_reports_what_the_export_does() {
    for blend in ["cmyk", "rgb"] {
        let mut s = page();
        let [yellow, cyan, text] = glass(&mut s);
        s.execute("edit.transparencyBlendSpace", &json!({"space": blend})).unwrap();
        let preview = s.execute("file.flattenerPreview", &json!({"flatten": "medium"})).unwrap();
        let (pdf, export) = flattening(&mut s, json!({"flatten": "medium"}));
        for key in ["regions", "transparent", "affected", "picturesOnly"] {
            assert_eq!(preview["spreads"][0][key], export["spreads"][0][key], "{blend} {key}");
        }
        assert_eq!((&preview["exact"], &export["exact"]), (&json!(false), &json!(true)));
        let affected = export["spreads"][0]["affected"].as_array().unwrap();
        assert!(affected.contains(&json!(yellow)) && affected.contains(&json!(cyan)) && !affected.contains(&json!(text)), "{blend}: {affected:?}");
        assert_eq!(export["spreads"][0]["regions"][0]["kind"], json!(if blend == "rgb" { "raster" } else { "vector" }));
        assert!(!designcraft_pdf::has_transparency(&pdf), "{blend}");
    }
}

/// COL-T07-S18: at PDF 1.3 nothing is left transparent in an RGB document either, a picture's own
/// alpha channel and a threaded frame's included, and flattening adds no CMYK.
#[test]
fn an_rgb_document_flattens_to_rgb_pictures() {
    let mut s = page();
    s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
    s.execute("swatch.create", &json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
    filled(&mut s, [20.0, 20.0, 100.0, 100.0], "Gold");
    let frame = s.execute("frame.create", &json!({"rect": [30, 30, 90, 60], "content": "text", "text": "Under", "caret": false})).unwrap();
    let shade = filled(&mut s, [50.0, 40.0, 140.0, 140.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [shade], "opacity": 0.5})).unwrap();
    let mut png = Vec::new();
    let half = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 128]));
    half.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let png = designcraft_engine::cmd::base64_encode(&png);
    s.execute("file.place", &json!({"base64": png, "name": "half.png", "x": 170, "y": 170, "width": 40})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"compatibility": "1.3"})).unwrap();
    let pdf = base64_decode(r["base64"].as_str().unwrap());
    assert!(pdf.starts_with(b"%PDF-1.3") && !designcraft_pdf::has_transparency(&pdf));
    assert_eq!(r["flattening"]["totals"]["regionsVector"], json!(0));
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("Gold") && warnings.contains(&format!("ids {}", frame["id"])), "{warnings}");
}

/// Transparency only a footnote's object or a gradient's stop has is found too: an RGB document with
/// nothing else transparent exports as PDF 1.3, with a picture for it.
#[test]
fn an_rgb_document_flattens_what_footnotes_and_gradients_hold() {
    let in_footnote = |s: &mut Session| {
        let text = s.execute("frame.create", &json!({"rect": [20, 20, 220, 220], "content": "text", "text": "Words"})).unwrap();
        let story = text["story"].as_u64().unwrap();
        s.execute("text.select", &json!({"story": story, "anchor": 5, "focus": 5})).unwrap();
        s.execute("footnote.insert", &json!({"text": "Note"})).unwrap();
        let id = filled(s, [100.0, 20.0, 130.0, 40.0], "[Black]");
        s.edit(|d, _| {
            let mut it = d.item(ItemId(id)).unwrap().clone();
            it.id = ItemId(d.alloc());
            it.opacity = 0.5;
            let st = d.story_mut(StoryId(story)).unwrap();
            st.rev += 1;
            std::sync::Arc::make_mut(&mut st.notes[0]).text.insert_object(0, AnchoredObject::new(it, Default::default()));
            Ok(())
        })
        .unwrap();
    };
    let in_gradient = |s: &mut Session| {
        let stops = json!([{"location": 0, "color": "#ff0000"}, {"location": 100, "color": "#ff0000", "opacity": 0}]);
        s.execute("swatch.create", &json!({"name": "Fade", "gradient": {"stops": stops}})).unwrap();
        filled(s, [20.0, 20.0, 100.0, 100.0], "Fade");
    };
    for (what, draw) in [("a footnote", &in_footnote as &dyn Fn(&mut Session)), ("a gradient", &in_gradient as &dyn Fn(&mut Session))] {
        let mut s = page();
        s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
        draw(&mut s);
        let r = s.execute("file.exportPdf", &json!({"compatibility": "1.3"})).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(!designcraft_pdf::has_transparency(&base64_decode(r["base64"].as_str().unwrap())), "{what}");
        assert_eq!(r["flattening"]["spreads"][0]["flattened"], true, "{what}");
    }
}

/// What a file says apart from its bytes: enough of its objects to see what flattening kept.
struct Read {
    doc: Document,
    pages: Vec<ObjRef>,
}

impl Read {
    fn new(pdf: Vec<u8>) -> Self {
        let doc = Document::open(std::sync::Arc::new(pdf)).unwrap();
        let catalog = doc.dict(&Object::Ref(doc.root().unwrap())).unwrap();
        let tree = doc.dict(catalog.get(b"Pages").unwrap()).unwrap();
        let pages = tree.get(b"Kids").unwrap().as_array().unwrap().iter().filter_map(Object::as_ref).collect();
        Self { doc, pages }
    }

    fn page(&self, i: usize) -> Dict {
        self.doc.dict(&Object::Ref(self.pages[i])).unwrap()
    }

    fn contents(&self, i: usize) -> Vec<u8> {
        match &*self.doc.resolve(self.page(i).get(b"Contents").unwrap()) {
            Object::Stream(s) => s.decoded().unwrap(),
            other => panic!("the contents of page {i} are {other:?}"),
        }
    }

    fn annotations(&self, i: usize) -> usize {
        self.page(i).get(b"Annots").map_or(0, |a| self.doc.resolve(a).as_array().unwrap().len())
    }

    fn catalog_has(&self, key: &[u8]) -> bool {
        self.doc.dict(&Object::Ref(self.doc.root().unwrap())).unwrap().contains(key)
    }

    /// Every dictionary that is an object of its own.
    fn dicts(&self) -> Vec<Dict> {
        self.doc.scan_objects().filter_map(|(_, o)| o.as_dict().cloned()).collect()
    }

    /// References of the structure tree to content of page `i`.
    fn tagged_content(&self, i: usize) -> usize {
        let on_page = |d: &Dict| d.reference(b"Pg") == Some(self.pages[i]);
        let mut n = 0;
        for element in self.dicts().iter().filter(|d| d.contains(b"S") && d.contains(b"P")) {
            let Some(kids) = element.get(b"K").map(|k| self.doc.resolve(k)) else { continue };
            let one = std::slice::from_ref(&*kids);
            for kid in kids.as_array().map_or(one, Vec::as_slice) {
                n += match kid {
                    Object::Int(_) => usize::from(on_page(element)),
                    Object::Dict(d) if d.name(b"Type") == Some(b"MCR") => usize::from(on_page(if d.contains(b"Pg") { d } else { element })),
                    _ => 0,
                };
            }
        }
        n
    }

    /// Parent tree entries that no page or annotation asks for.
    fn stray_parents(&self) -> usize {
        let dicts = self.dicts();
        let asked: Vec<i64> = dicts.iter().flat_map(|d| [d.int(b"StructParents"), d.int(b"StructParent")]).flatten().collect();
        let root = dicts.iter().find_map(|d| d.get(b"ParentTree")).expect("a tagged file");
        let tree = self.doc.dict(root).unwrap();
        let nums = self.doc.resolve(tree.get(b"Nums").unwrap());
        nums.as_array().unwrap().chunks(2).filter(|pair| !asked.contains(&pair[0].as_int().unwrap())).count()
    }
}

/// Flattening replaces the contents of the pages with transparency and nothing else: links,
/// bookmarks and the other page stay as the unflattened export has them, the replaced contents
/// are gone, and the structure tree doesn't point to them.
#[test]
fn flattening_replaces_page_contents_and_keeps_the_rest_of_the_file() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 240, "height": 240})).unwrap();
    let [_, _, above] = glass(&mut s);
    s.execute("hyperlink.create", &json!({"url": "https://example.com/", "ids": [above]})).unwrap();
    s.execute("bookmark.add", &json!({"name": "Start", "page": 1})).unwrap();
    let other = json!({"spread": {"kind": "doc", "index": 1}, "rect": [20, 20, 200, 60], "content": "text", "text": "Page two", "caret": false});
    s.execute("frame.create", &other).unwrap();

    let params = |flatten: Value| json!({"tagged": true, "created": 0, "flatten": flatten});
    let live = Read::new(export(&mut s, params(json!(false))).unwrap().0);
    let (pdf, warned) = export(&mut s, params(json!("low"))).unwrap();
    let xref = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
    let table = std::str::from_utf8(&pdf[xref + 9..]).unwrap().split_whitespace().next().unwrap().parse::<usize>().unwrap();
    assert!(pdf[table..].starts_with(b"xref"), "a classic cross-reference table");
    let flat = Read::new(pdf);

    assert_eq!(flat.contents(1), live.contents(1), "the page without transparency");
    assert_ne!(flat.contents(0), live.contents(0));
    assert!(live.annotations(0) > 0 && flat.annotations(0) == live.annotations(0), "the link");
    assert!(flat.catalog_has(b"Outlines") && live.catalog_has(b"Outlines"), "the bookmark");
    let old = live.contents(0);
    let kept = flat.doc.scan_objects().filter(|(_, o)| matches!(&**o, Object::Stream(s) if s.decoded().is_ok_and(|d| d == old))).count();
    assert_eq!(kept, 0, "the replaced contents are not in the file");

    assert!(live.tagged_content(0) > 0 && live.tagged_content(1) > 0 && live.stray_parents() == 0, "the live file is tagged");
    assert_eq!((flat.tagged_content(0), flat.stray_parents()), (0, 0), "nothing points to the replaced contents");
    assert_eq!(flat.tagged_content(1), live.tagged_content(1));
    assert!(warned.contains("page(s) 1 are no longer tagged"), "{warned}");
}

/// Settings that make nothing visible transparent, on an object that paints nothing, are no reason
/// to refuse PDF 1.3.
#[test]
fn an_empty_transparent_frame_does_not_stop_a_pdf_1_3_export() {
    let mut s = page();
    let empty = frame(&mut s, [20.0, 20.0, 80.0, 80.0]);
    s.execute("object.fill", &json!({"swatch": "[None]", "ids": [empty]})).unwrap();
    s.execute("object.stroke", &json!({"swatch": "[None]", "ids": [empty]})).unwrap();
    s.execute("object.opacity", &json!({"ids": [empty], "opacity": 0.5})).unwrap();
    filled(&mut s, [100.0, 100.0, 180.0, 180.0], "[Black]");
    let (pdf, _) = export(&mut s, json!({"compatibility": "1.3"})).unwrap();
    assert!(!designcraft_pdf::has_transparency(&pdf));
}

/// The page as printed: opaque pixels on white, 240 a side.
fn printed(pdf: &[u8], page: usize) -> Vec<[u8; 3]> {
    let image = designcraft_render::render_pdf_page(pdf, page, 240).unwrap();
    let white = |v: u8, a: u8| v.saturating_add(255 - a);
    image.data().iter().map(|p| [p.r, p.g, p.b].map(|v| white(v, p.a))).collect()
}

/// How many pixels of two printed pages differ clearly.
fn apart(a: &[[u8; 3]], b: &[[u8; 3]]) -> usize {
    a.iter().zip(b).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 40)).count()
}

/// Flattened to pictures, an RGB document prints as it does live: objects on a lower layer that
/// come later in the spread show through, a story runs on from a frame that became a picture, and
/// the object's link stays.
#[test]
fn rgb_pictures_keep_layers_threads_and_links() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 240, "height": 240})).unwrap();
    s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
    let bottom = s.doc().unwrap().doc.layers[0].id.0;
    s.execute("layer.new", &json!({"name": "Glass"})).unwrap();
    let glass = filled(&mut s, [20.0, 20.0, 120.0, 120.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    s.execute("hyperlink.create", &json!({"url": "https://example.com/", "ids": [glass]})).unwrap();
    s.execute("layer.activate", &json!({"id": bottom})).unwrap();
    let below = filled(&mut s, [40.0, 40.0, 160.0, 100.0], "C=100 M=0 Y=0 K=0");
    let doc = &s.doc().unwrap().doc;
    assert_eq!(doc.item(designcraft_doc::ItemId(below)).unwrap().layer.0, bottom, "drawn later, on the lower layer");

    let words = "one two three four five six seven eight nine ten ".repeat(8);
    let text = json!({"rect": [20, 140, 120, 220], "content": "text", "text": words, "caret": false});
    let first = s.execute("frame.create", &text).unwrap()["id"].as_u64().unwrap();
    let next = json!({"spread": {"kind": "doc", "index": 1}, "rect": [20, 20, 220, 220], "content": "text", "caret": false});
    let second = s.execute("frame.create", &next).unwrap()["id"].as_u64().unwrap();
    s.execute("text.thread", &json!({"from": first, "to": second})).unwrap();
    let partner = filled(&mut s, [130.0, 150.0, 200.0, 210.0], "[Black]");
    let group = s.execute("object.group", &json!({"ids": [first, partner]})).unwrap()["id"].clone();
    s.execute("object.opacity", &json!({"ids": [group], "opacity": 0.5})).unwrap();

    let live = export(&mut s, json!({})).unwrap().0;
    let flat = export(&mut s, json!({"flatten": 300})).unwrap().0;
    assert!(!designcraft_pdf::has_transparency(&flat));
    let limit = 240 * 240 / 50;
    for page in 0..2 {
        let n = apart(&printed(&live, page), &printed(&flat, page));
        assert!(n < limit, "page {page}: {n} pixels differ");
    }
    assert!(printed(&live, 1).iter().any(|p| p[0] < 100), "the story reaches the second page");
    assert_eq!(Read::new(flat).annotations(0), Read::new(live).annotations(0), "the link");
}

/// #4839: with something transparent on the parent page, what an object paints in the bleed is still
/// in the flattened file, in inks and as pictures.
#[test]
fn transparency_on_a_parent_page_keeps_the_bleed() {
    for space in ["cmyk", "rgb"] {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 240, "height": 240, "bleed": 20})).unwrap();
        s.execute("edit.transparencyBlendSpace", &json!({"space": space})).unwrap();
        let rect = json!({"spread": {"kind": "parent", "index": 0}, "rect": [100, 100, 160, 160], "content": "unassigned"});
        let glass = s.execute("frame.create", &rect).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [glass]})).unwrap();
        s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
        filled(&mut s, [-20.0, 60.0, 40.0, 180.0], "[Black]");
        let live = export(&mut s, json!({"bleed": true})).unwrap().0;
        let flat = export(&mut s, json!({"bleed": true, "flatten": 300})).unwrap().0;
        assert!(designcraft_pdf::has_transparency(&live) && !designcraft_pdf::has_transparency(&flat), "{space}");
        // The page is 280 pt wide with its bleed; the leftmost pixels are in the bleed.
        let (live, flat) = (printed(&live, 0), printed(&flat, 0));
        let in_bleed = |page: &[[u8; 3]]| (0..240).filter(|y| page[y * 240 + 5].iter().all(|v| *v < 100)).count();
        assert!(in_bleed(&live) > 80, "{space}: the frame reaches the bleed");
        assert!(in_bleed(&live).abs_diff(in_bleed(&flat)) < 4, "{space}: {} and {}", in_bleed(&live), in_bleed(&flat));
        assert!(apart(&live, &flat) < 240 * 240 / 50, "{space}");
    }
}

/// COL-T07-S04, S14: PDF/X-1a flattens by itself, the CMYK numbers of artwork that nothing
/// transparent covers stay as they are, and a transparent object that overprints is named, since
/// it knocks out as it does in the live file.
#[test]
fn pdf_x1a_keeps_cmyk_numbers_and_names_overprinting_objects() {
    let mut s = page();
    s.execute("swatch.create", &json!({"name": "Mix", "color": {"c": 20, "m": 40, "y": 60, "k": 20}})).unwrap();
    filled(&mut s, [20.0, 20.0, 120.0, 120.0], "Mix");
    let shade = filled(&mut s, [90.0, 90.0, 160.0, 160.0], "C=0 M=100 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [shade], "opacity": 0.5})).unwrap();
    s.execute("object.attributes", &json!({"ids": [shade], "overprintFill": true})).unwrap();
    let soft = filled(&mut s, [30.0, 180.0, 90.0, 220.0], "[Black]");
    s.execute("object.feather", &json!({"ids": [soft], "width": 6})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"standard": "x1a"})).unwrap();
    let file = Read::new(base64_decode(r["base64"].as_str().unwrap()));
    let contents = String::from_utf8_lossy(&file.contents(0)).into_owned();
    assert!(contents.contains("0.2 0.4 0.6 0.2 k"), "{contents}");
    assert_eq!(r["flattening"]["reason"], json!("standard"));
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("soft effects") && warnings.contains(&format!("with overprint were flattened: ids {shade}.")), "{warnings}");
}

/// COL-T07-S09: an area too large for the resolution asked for is a picture at the highest one
/// that fits, and the report says so.
#[test]
fn a_huge_gradient_is_reported_at_the_resolution_that_fits() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 5760, "height": 4320})).unwrap();
    let stops = json!([{"location": 0, "swatch": "[Black]"}, {"location": 100, "swatch": "[Paper]"}]);
    s.execute("swatch.create", &json!({"name": "Fade", "gradient": {"stops": stops}})).unwrap();
    let id = filled(&mut s, [0.0, 0.0, 5760.0, 4320.0], "Fade");
    s.execute("object.opacity", &json!({"ids": [id], "opacity": 0.5})).unwrap();
    let r = s.execute("file.flattenerPreview", &json!({"flatten": {"gradientPpi": 2400}})).unwrap();
    let region = &r["spreads"][0]["regions"][0];
    assert_eq!((&region["reason"], &region["tooLarge"]), (&json!("gradient"), &json!(true)), "{r}");
    assert!(region["ppi"].as_f64().unwrap() < 2400.0 && r["totals"]["lowestPpi"] == region["ppi"], "{r}");
}

/// COL-T07-S15: an overprinting stroke away from transparency stays a stroke with its width; one
/// thinner than a pixel of the picture it is drawn in is named.
#[test]
fn traps_survive_and_thin_ones_in_pictures_are_named() {
    let trap = |s: &mut Session, rect: [f64; 4], weight: f64| {
        let id = filled(s, rect, "[None]");
        s.execute("object.stroke", &json!({"ids": [id], "swatch": "C=100 M=0 Y=0 K=0", "weight": weight})).unwrap();
        s.execute("object.attributes", &json!({"ids": [id], "overprintStroke": true})).unwrap();
        id
    };
    let mut s = page();
    trap(&mut s, [20.0, 20.0, 120.0, 120.0], 0.5);
    let pdf = export(&mut s, json!({"compatibility": "1.3"})).unwrap().0;
    let text = String::from_utf8_lossy(&pdf).into_owned();
    let contents = String::from_utf8_lossy(&Read::new(pdf).contents(0)).into_owned();
    assert!(text.contains("/OP true") && contents.contains("0.5 w"), "{contents}");

    let hairline = trap(&mut s, [40.0, 160.0, 200.0, 200.0], 0.1);
    let soft = filled(&mut s, [30.0, 150.0, 210.0, 210.0], "[Black]");
    s.execute("object.feather", &json!({"ids": [soft], "width": 6})).unwrap();
    let (_, r) = flattening(&mut s, json!({"compatibility": "1.3", "flatten": 72}));
    let risky: Vec<&Value> = r["spreads"][0]["items"].as_array().unwrap().iter().filter(|i| i["trapRisk"] == true).map(|i| &i["id"]).collect();
    assert_eq!(risky, [&json!(hairline)], "{r}");
}

/// A PDF with a page of 100 pt, its `resources`, its `content` and one more object, number 5.
fn one_page_pdf(resources: &str, content: &str, object: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    let page = format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<<{resources}>>>>");
    let content = format!("<</Length {}>>\nstream\n{content}\nendstream", content.len());
    for body in ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", &page, &content, object] {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", at.len()).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f\r\n");
    for offset in at {
        out.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    out
}

/// A one-page PDF whose only picture can't be decoded.
fn broken_picture() -> Vec<u8> {
    let image =
        "<</Type/XObject/Subtype/Image/Width 8/Height 8/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Length 4>>\nstream\nnope\nendstream";
    one_page_pdf("/XObject<</I 5 0 R>>", "q 100 0 0 100 0 0 cm /I Do Q", image)
}

/// A placed PDF whose black text overprints has nothing transparent: a preset leaves the file as it
/// is without one, whatever the page blends in, and the black prints over what is under the placed
/// PDF. With an opacity in it the placed page is flattened.
#[test]
fn overprint_in_a_placed_pdf_is_no_transparency() {
    let black = |opacity: &str| {
        let resources = format!("/ExtGState<</O<</OP true/op true/OPM 1{opacity}>>>>/Font<</F 5 0 R>>");
        let content = "/O gs 0 0 0 1 k 0 0 50 50 re f BT /F 20 Tf 10 70 Td (Black) Tj ET";
        one_page_pdf(&resources, content, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>")
    };
    let over_yellow = |blend: &str, pdf: Vec<u8>| {
        let mut s = page();
        s.execute("edit.transparencyBlendSpace", &json!({"space": blend})).unwrap();
        filled(&mut s, [0.0, 0.0, 200.0, 200.0], "C=0 M=0 Y=100 K=0");
        let placed = json!({"base64": designcraft_engine::cmd::base64_encode(&pdf), "name": "black.pdf", "x": 0, "y": 0, "width": 100});
        s.execute("file.place", &placed).unwrap();
        s
    };
    for blend in ["cmyk", "rgb"] {
        let mut s = over_yellow(blend, black(""));
        let (live, _) = export(&mut s, json!({"created": 0})).unwrap();
        let (flat, r) = flattening(&mut s, json!({"created": 0, "flatten": "high"}));
        assert_eq!(r["spreads"][0]["flattened"], false, "{blend}: {r}");
        assert!(flat == live, "{blend}: the text stays text");
        let (_, r) = flattening(&mut over_yellow(blend, black("/ca 0.5")), json!({"flatten": "low"}));
        assert_eq!(r["spreads"][0]["flattened"], true, "{blend}: {r}");
    }

    let s = over_yellow("cmyk", black(""));
    let sheet = separate(&s.doc().unwrap().doc, &s.cache, 0, 72.0, &Print::default()).unwrap();
    // In the black square, which is at the bottom left of the placed page.
    let tint = |ink: &str| sheet.plates.tint(sheet.ink(ink).unwrap(), 25, 75).unwrap();
    assert!(tint("Black") > 250 && tint("Yellow") > 250, "black {}, yellow {}", tint("Black"), tint("Yellow"));
}

/// COL-T07-S17: a page the flattener can't read refuses PDF 1.3, which can't have transparency,
/// and keeps it with a warning in a version that can.
#[test]
fn a_page_that_cannot_be_read_is_refused_or_kept_live() {
    let mut s = page();
    let placed = json!({"base64": designcraft_engine::cmd::base64_encode(&broken_picture()), "name": "broken.pdf", "x": 20, "y": 20, "width": 100});
    s.execute("file.place", &placed).unwrap();
    let glass = filled(&mut s, [60.0, 60.0, 160.0, 160.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    let refused = export(&mut s, json!({"compatibility": "1.3"})).unwrap_err();
    assert!(refused.contains("page 1 could not be flattened"), "{refused}");
    let (pdf, warned) = export(&mut s, json!({"compatibility": "1.7", "flatten": "high"})).unwrap();
    assert!(designcraft_pdf::has_transparency(&pdf) && warned.contains("page 1 keeps its transparency"), "{warned}");
}

/// COL-T07-S11, S12: with the options off, a stroke and a text frame that nothing transparent
/// overlaps stay a stroke and text on a flattened page; with them on, both become outlines.
#[test]
fn strokes_and_text_become_outlines_where_cut_or_when_asked() {
    let mut s = page();
    let [_, cyan, text] = glass(&mut s);
    s.execute("object.stroke", &json!({"ids": [cyan], "swatch": "C=0 M=100 Y=0 K=0", "weight": 2})).unwrap();
    let away = filled(&mut s, [190.0, 190.0, 230.0, 230.0], "[None]");
    s.execute("object.stroke", &json!({"ids": [away], "swatch": "C=0 M=100 Y=0 K=0", "weight": 3})).unwrap();
    let outlined = |s: &mut Session, settings: Value, key: &str| {
        let (pdf, r) = flattening(s, json!({"compatibility": "1.3", "flatten": settings}));
        let contents = String::from_utf8_lossy(&Read::new(pdf).contents(0)).into_owned();
        let items = r["spreads"][0]["items"].as_array().unwrap().clone();
        let ids: Vec<u64> = items.iter().filter(|i| i[key] == true).map(|i| i["id"].as_u64().unwrap()).collect();
        (contents, ids)
    };
    let (contents, ids) = outlined(&mut s, json!({}), "outlinedStrokes");
    assert!(contents.contains("3 w") && !contents.contains("2 w"), "{contents}");
    assert_eq!(ids, [cyan]);
    let (contents, ids) = outlined(&mut s, json!({"outlineStrokes": true}), "outlinedStrokes");
    assert!(!contents.contains("3 w"), "{contents}");
    assert_eq!(ids, [cyan, away]);

    let (contents, ids) = outlined(&mut s, json!({}), "outlinedText");
    assert!(contents.contains("BT") && ids.is_empty(), "{ids:?}: {contents}");
    let (contents, ids) = outlined(&mut s, json!({"outlineText": true}), "outlinedText");
    assert!(!contents.contains("BT"), "{contents}");
    assert_eq!(ids, [text]);
}

/// COL-T07-S11: outlined text keeps its words as replacement text from PDF 1.5 on. Most readers find
/// no text without glyphs, so the warning says at every version that it can't be searched.
#[test]
fn outlined_text_keeps_its_words_from_pdf_1_5_on() {
    let mut s = page();
    s.execute("frame.create", &json!({"rect": [30, 30, 110, 60], "content": "text", "text": "Under", "caret": false})).unwrap();
    glass(&mut s);
    let cover = filled(&mut s, [20.0, 20.0, 120.0, 70.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [cover], "opacity": 0.5})).unwrap();
    for (mut params, kept) in [
        (json!({"compatibility": "1.3"}), false),
        (json!({"compatibility": "1.4"}), false),
        (json!({"standard": "x1a"}), false),
        (json!({"compatibility": "1.5"}), true),
        (json!({"compatibility": "1.7"}), true),
    ] {
        for all in [false, true] {
            params["flatten"] = json!({"outlineText": all});
            let (pdf, warned) = export(&mut s, params.clone()).unwrap();
            assert!(warned.contains("converted to outlines"), "{params}: {warned}");
            assert!(warned.contains("can't be searched"), "{params}: {warned}");
            let contents = String::from_utf8_lossy(&Read::new(pdf).contents(0)).into_owned();
            assert_eq!(contents.contains("/ActualText"), kept, "{params}: {contents}");
        }
    }
}

/// Text under an object with a soft effect is drawn into its picture, where no PDF version keeps the
/// words: a warning names the frame until it is brought to the front.
#[test]
fn text_drawn_into_a_picture_is_named() {
    let mut s = page();
    let text = s.execute("frame.create", &json!({"rect": [60, 60, 120, 90], "content": "text", "text": "Words", "caret": false})).unwrap();
    let soft = filled(&mut s, [20.0, 20.0, 160.0, 160.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.feather", &json!({"ids": [soft], "width": 8})).unwrap();
    for under in [true, false] {
        let (pdf, warned) = export(&mut s, json!({"compatibility": "1.7", "flatten": "low"})).unwrap();
        let contents = String::from_utf8_lossy(&Read::new(pdf).contents(0)).into_owned();
        assert_eq!(!contents.contains("BT") && !contents.contains("/ActualText"), under, "{contents}");
        assert_eq!(warned.contains(&format!("no longer text: ids {}", text["id"])), under, "{warned}");
        s.execute("object.arrange", &json!({"ids": [text["id"]], "to": "front"})).unwrap();
    }
}

/// COL-T07-S10: with Clip Complex Regions off, a picture fills its bounds and the report says so.
#[test]
fn unclipped_pictures_are_reported() {
    let mut s = page();
    filled(&mut s, [20.0, 20.0, 160.0, 160.0], "C=0 M=0 Y=100 K=0");
    let soft = filled(&mut s, [60.0, 60.0, 140.0, 140.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.feather", &json!({"ids": [soft], "width": 8})).unwrap();
    for clip in [true, false] {
        let (_, r) =
            flattening(&mut s, json!({"compatibility": "1.3", "flatten": {"lineArtPpi": 72, "gradientPpi": 72, "clipComplexRegions": clip}}));
        let pictures: Vec<&Value> = r["spreads"][0]["regions"].as_array().unwrap().iter().filter(|r| r["kind"] == "raster").collect();
        assert!(!pictures.is_empty() && pictures.iter().all(|p| (p["unclipped"] == true) != clip), "{r}");
    }
}

/// `n` spot colors.
fn spots(s: &mut Session, n: usize) -> Vec<String> {
    let names: Vec<String> = (1..=n).map(|i| format!("Spot {i}")).collect();
    for name in &names {
        s.execute("swatch.create", &json!({"name": name, "spot": true, "color": {"c": 20, "m": 40, "y": 0, "k": 0}})).unwrap();
    }
    names
}

/// COL-T07-S13: a spot color under a transparent object stays a spot color, or becomes process
/// color where they overlap when the export asks for it. PDF 1.4 takes 8 inks in one color, so
/// there more become process color by themselves, with a warning; later versions keep them.
#[test]
fn spot_overlaps_stay_spot_or_become_process() {
    let mut s = page();
    let gold = spots(&mut s, 1).remove(0);
    filled(&mut s, [20.0, 20.0, 120.0, 120.0], &gold);
    let cyan = filled(&mut s, [70.0, 70.0, 170.0, 170.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [cyan], "opacity": 0.5})).unwrap();
    for ask in [false, true] {
        let (_, r) = flattening(&mut s, json!({"compatibility": "1.3", "spotOverlapsToProcess": ask}));
        let expected = if ask { (json!(1), json!([gold])) } else { (json!(0), json!([])) };
        assert_eq!((&r["totals"]["spotOverlapsConverted"], &r["spots"]), (&expected.0, &expected.1), "{r}");
    }

    let mut s = page();
    for name in spots(&mut s, 9) {
        let id = filled(&mut s, [20.0, 20.0, 120.0, 120.0], &name);
        s.execute("object.opacity", &json!({"ids": [id], "opacity": 0.5})).unwrap();
    }
    let out = s.execute("file.exportPdf", &json!({"compatibility": "1.3"})).unwrap();
    assert_eq!(out["flattening"]["spots"].as_array().unwrap().len(), 9, "{}", out["flattening"]);
    assert!(out["warnings"].to_string().contains("were converted to process colors"), "{}", out["warnings"]);
    let (_, r) = flattening(&mut s, json!({"compatibility": "1.7", "flatten": "high"}));
    assert_eq!(r["spots"], json!([]), "{r}");
}

/// COL-T06-S13 at PDF/X-1a: a spread with flattener settings of its own is flattened with those, its
/// shadows included, and the other spread prints as it does without them, whichever comes first.
#[test]
fn pdf_x1a_flattens_each_spread_with_its_own_settings() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 240, "height": 240})).unwrap();
    for si in 0..2 {
        let mut square = |rect: [f64; 4], swatch: &str| {
            let on = json!({"spread": {"kind": "doc", "index": si}, "rect": rect, "content": "unassigned"});
            let id = s.execute("frame.create", &on).unwrap()["id"].as_u64().unwrap();
            s.execute("object.stroke", &json!({"swatch": "[None]", "ids": [id]})).unwrap();
            s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
            id
        };
        square([20.0, 20.0, 80.0, 80.0], "C=0 M=0 Y=100 K=0");
        let glass = square([50.0, 50.0, 110.0, 110.0], "C=100 M=0 Y=0 K=0");
        let shadowed = square([140.0, 140.0, 200.0, 200.0], "C=0 M=100 Y=0 K=0");
        s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
        s.execute("object.dropShadow", &json!({"ids": [shadowed], "on": true, "distance": 8, "size": 6})).unwrap();
    }
    let params = json!({"standard": "x1a", "flatten": "high", "created": 0});
    let (plain, plain_report) = flattening(&mut s, params.clone());
    for (own, other) in [(0, 1), (1, 0)] {
        let rough = json!({"rasterVectorBalance": 0, "lineArtPpi": 36, "gradientPpi": 36});
        s.execute("layout.spreadFlattening", &json!({"spreads": [own], "mode": "custom", "settings": rough})).unwrap();
        let (pdf, r) = flattening(&mut s, params.clone());
        s.execute("layout.spreadFlattening", &json!({"spreads": [own], "mode": "default"})).unwrap();

        let regions = |report: &Value, si: usize| report["spreads"][si]["regions"].as_array().unwrap().clone();
        assert!(regions(&plain_report, own).iter().any(|r| r["kind"] == "vector"), "{plain_report}");
        let made = regions(&r, own);
        assert!(!made.is_empty() && made.iter().all(|r| r["kind"] == "raster" && r["ppi"] == json!(36.0)), "spread {own}: {r}");
        assert_eq!(regions(&r, other), regions(&plain_report, other), "spread {other}");
        assert!(printed(&pdf, own) != printed(&plain, own), "spread {own} is rough");
        assert!(printed(&pdf, other) == printed(&plain, other), "spread {other} is as fine as without the override");
    }
}

/// The objects an export of `s` with `params` says may overprint wrongly, and its warnings about them.
fn wrong_overprints(s: &mut Session, params: Value) -> (Vec<Value>, Vec<String>) {
    let r = s.execute("file.exportPdf", &params).unwrap();
    let listed = r["flattening"]["spreads"].as_array().unwrap().iter().flat_map(|s| s["convertedOverprints"].as_array().cloned().unwrap_or_default());
    let warnings = r["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("wrong amounts of ink"));
    (listed.collect(), warnings.map(str::to_owned).collect())
}

/// A rectangle of half cyan that overprints, which replaces what a converted spot color put on the
/// cyan plate.
fn half_cyan(s: &mut Session, on: Value, rect: [f64; 4]) -> u64 {
    if s.doc().unwrap().doc.swatches.iter().all(|x| x.name != "Half Cyan") {
        s.execute("swatch.create", &json!({"name": "Half Cyan", "color": {"c": 50, "m": 0, "y": 0, "k": 0}})).unwrap();
    }
    let id = square(s, on, rect, "Half Cyan");
    s.execute("object.attributes", &json!({"ids": [id], "overprintFill": true})).unwrap();
    id
}

fn square(s: &mut Session, on: Value, rect: [f64; 4], swatch: &str) -> u64 {
    let id = s.execute("frame.create", &json!({"spread": on, "rect": rect, "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.stroke", &json!({"swatch": "[None]", "ids": [id]})).unwrap();
    s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
    id
}

/// An object that overprints a converted spot color is named by its own id, on a page, in a group, on a
/// parent page and as a placed PDF; one beside it, or over spot inks that stay, is not.
#[test]
fn objects_that_overprint_converted_spot_colors_are_named() {
    let (page_1, parent) = (json!({"kind": "doc", "index": 0}), json!({"kind": "parent", "index": 0}));
    for (on, how) in [(&page_1, "alone"), (&page_1, "grouped"), (&parent, "alone"), (&page_1, "placed")] {
        let mut s = page();
        let gold = spots(&mut s, 1).remove(0);
        square(&mut s, on.clone(), [20.0, 20.0, 120.0, 120.0], &gold);
        let glass = square(&mut s, on.clone(), [70.0, 70.0, 170.0, 170.0], "C=100 M=0 Y=0 K=0");
        s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
        let beside = [190.0, 190.0, 220.0, 220.0];
        let named = match how {
            "grouped" => {
                let over = half_cyan(&mut s, on.clone(), [80.0, 80.0, 110.0, 110.0]);
                let partner = half_cyan(&mut s, on.clone(), beside);
                s.execute("object.group", &json!({"ids": [over, partner]})).unwrap()["id"].as_u64().unwrap()
            }
            "placed" => {
                let pdf = one_page_pdf("/ExtGState<</O<</OP true/op true/OPM 1>>>>", "/O gs 0.5 0 0 0 k 0 0 100 100 re f", "null");
                let placed = json!({"base64": designcraft_engine::cmd::base64_encode(&pdf), "name": "cyan.pdf", "x": 80, "y": 80, "width": 30});
                s.execute("file.place", &placed).unwrap()["id"].as_u64().unwrap()
            }
            _ => {
                half_cyan(&mut s, on.clone(), beside);
                half_cyan(&mut s, on.clone(), [80.0, 80.0, 110.0, 110.0])
            }
        };
        let case = format!("{how} on {on}");
        let (listed, warnings) = wrong_overprints(&mut s, json!({"compatibility": "1.3", "spotOverlapsToProcess": true}));
        assert_eq!(listed.iter().map(|o| (&o["id"], &o["page"])).collect::<Vec<_>>(), [(&json!(named), &json!(1))], "{case}");
        assert!(warnings.len() == 1 && warnings[0].contains(&format!("(ids {named})")), "{case}: {warnings:?}");
        assert_eq!(wrong_overprints(&mut s, json!({"compatibility": "1.3"})), (vec![], vec![]), "{case}: the spot color stays");
    }
}

/// Where the box of the art can belong to several objects, each that overprints is named. Text in the
/// default black replaces all of its ink, so it is named only where an opacity, its own or its
/// group's, changes that.
#[test]
fn every_object_that_can_be_the_overprinting_art_is_named() {
    let mut s = page();
    let on = json!({"kind": "doc", "index": 0});
    let gold = spots(&mut s, 1).remove(0);
    filled(&mut s, [20.0, 20.0, 120.0, 120.0], &gold);
    let glass = filled(&mut s, [70.0, 70.0, 170.0, 170.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    // All of an ink prints right over converted ones, so only the box of the smaller one is listed.
    let around = filled(&mut s, [75.0, 75.0, 115.0, 115.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.attributes", &json!({"ids": [around], "overprintFill": true})).unwrap();
    let over = half_cyan(&mut s, on, [80.0, 80.0, 110.0, 110.0]);
    // Frames around the box, with their text above all the art.
    let mut text = |rect: [f64; 4]| {
        let frame = json!({"rect": rect, "content": "text", "text": "Ink", "caret": false});
        s.execute("frame.create", &frame).unwrap()["id"].as_u64().unwrap()
    };
    let _solid = text([78.0, 2.0, 180.0, 180.0]);
    let faded = text([50.0, 2.0, 180.0, 180.0]);
    let (inner, partner) = (text([20.0, 2.0, 180.0, 180.0]), text([190.0, 2.0, 230.0, 40.0]));
    let group = s.execute("object.group", &json!({"ids": [inner, partner]})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.opacity", &json!({"ids": [faded], "opacity": 0.5})).unwrap();
    s.execute("object.opacity", &json!({"ids": [group], "opacity": 0.5})).unwrap();
    let (listed, _) = wrong_overprints(&mut s, json!({"compatibility": "1.3", "spotOverlapsToProcess": true}));
    assert_eq!(listed.iter().map(|o| &o["id"]).collect::<Vec<_>>(), [&json!(around), &json!(over), &json!(faded), &json!(group)]);
}

/// A picture on a page of more spot colors than are separated can be painted in process color, where
/// black doesn't replace the right ink either: it is named beside the object around it, also when no
/// spot color of the picture is one of those that converted.
#[test]
fn black_in_a_picture_on_a_page_of_too_many_spots_is_named() {
    let mut s = page();
    let on = json!({"kind": "doc", "index": 0});
    let names = spots(&mut s, 33);
    for (i, name) in names.iter().enumerate() {
        let x = 10.0 + 6.0 * i as f64;
        filled(&mut s, [x, 200.0, x + 4.0, 204.0], name);
    }
    let black = filled(&mut s, [85.0, 85.0, 105.0, 105.0], "[Black]");
    let over = half_cyan(&mut s, on, [80.0, 80.0, 110.0, 110.0]);
    let glass = filled(&mut s, [70.0, 70.0, 170.0, 170.0], &names[0]);
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    let picture = json!({"rasterVectorBalance": 0, "lineArtPpi": 72, "gradientPpi": 72});
    let (listed, _) = wrong_overprints(&mut s, json!({"compatibility": "1.3", "flatten": picture}));
    let mut ids: Vec<u64> = listed.iter().filter_map(|o| o["id"].as_u64()).collect();
    ids.sort_unstable();
    assert_eq!(ids, [black, over], "{listed:?}");
}

/// PDF/X-1a converts the overlap of more than 8 spot colors on a page it flattens, and names what
/// overprints it.
#[test]
fn pdf_x1a_names_what_overprints_an_overlap_of_too_many_inks() {
    let mut s = page();
    let on = json!({"kind": "doc", "index": 0});
    for name in spots(&mut s, 9) {
        let id = filled(&mut s, [20.0, 20.0, 120.0, 120.0], &name);
        s.execute("object.opacity", &json!({"ids": [id], "opacity": 0.5})).unwrap();
    }
    let over = half_cyan(&mut s, on.clone(), [40.0, 40.0, 80.0, 80.0]);
    half_cyan(&mut s, on, [150.0, 150.0, 200.0, 200.0]);
    let (listed, warnings) = wrong_overprints(&mut s, json!({"standard": "x1a"}));
    assert_eq!(listed.iter().map(|o| &o["id"]).collect::<Vec<_>>(), [&json!(over)]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// PDF/X-1a converts a color of more than 8 inks also on a page without transparency: an object that
/// overprints it is named there, on the second page as on a flattened one.
#[test]
fn pdf_x1a_names_overprinting_objects_on_pages_it_does_not_flatten() {
    let names: String = (1..=9).map(|i| format!("/Ink{i}")).collect();
    let resources = format!("/ColorSpace<</N[/DeviceN[{names}]/DeviceCMYK 5 0 R]>>");
    let content = format!("/N cs {}scn 0 0 100 100 re f", "1 ".repeat(9));
    let program = "{pop pop pop pop pop}";
    let function = format!(
        "<</FunctionType 4/Domain[{}]/Range[{}]/Length {}>>\nstream\n{program}\nendstream",
        "0 1 ".repeat(9),
        "0 1 ".repeat(4),
        program.len()
    );
    let nine = designcraft_engine::cmd::base64_encode(&one_page_pdf(&resources, &content, &function));
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 240, "height": 240})).unwrap();
    let second = json!({"kind": "doc", "index": 1});
    s.execute("file.place", &json!({"base64": nine, "name": "nine.pdf", "spread": 1, "x": 20, "y": 20, "width": 100})).unwrap();
    let over = half_cyan(&mut s, second.clone(), [40.0, 40.0, 80.0, 80.0]);
    half_cyan(&mut s, second, [150.0, 150.0, 200.0, 200.0]);
    let r = s.execute("file.exportPdf", &json!({"standard": "x1a"})).unwrap();
    assert!(r["flattening"]["spreads"].as_array().unwrap().iter().all(|s| s["flattened"] == false), "{}", r["flattening"]);
    let (listed, warnings) = wrong_overprints(&mut s, json!({"standard": "x1a"}));
    assert_eq!(listed.iter().map(|o| (&o["id"], &o["page"])).collect::<Vec<_>>(), [(&json!(over), &json!(2))]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}
