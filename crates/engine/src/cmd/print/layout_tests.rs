//! `file.printLayout` against the PDFs `file.print` sends.

use designcraft_geom::Rect;
use hayro_syntax::object::Rect as PdfRect;
use serde_json::{Value, json};

use super::run::print_with;
use crate::Session;

/// A session with `pages` pages of `size`, each a little taller than the one before, so a sheet out of order shows.
fn session(size: (f64, f64), pages: usize, facing: bool) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": size.0, "height": size.1, "pages": pages, "facingPages": facing})).unwrap();
    s.edit(|d, _| {
        d.settings.bleed = [9.0, 6.0, 0.0, 12.0];
        d.settings.slug = [4.0, 40.0, 14.0, 3.0];
        let mut taller = 0.0;
        for spread in &mut d.spreads {
            for page in &mut std::sync::Arc::make_mut(spread).pages {
                page.height += taller;
                taller += 7.0;
            }
        }
        Ok(Value::Null)
    })
    .unwrap();
    s
}

/// The (media, bleed, trim) boxes of every page the job `p` sends, y down from the top left corner of the media box.
fn sent_boxes(s: &mut Session, p: &Value) -> Vec<[Rect; 3]> {
    let mut out = Vec::new();
    print_with(s, p, |pdf, _| {
        let parsed = hayro_syntax::Pdf::new(pdf.to_vec()).unwrap();
        for page in parsed.pages().iter() {
            let media = page.raw().get::<PdfRect>(b"MediaBox".as_slice()).unwrap();
            let down = |key: &[u8]| {
                let r = page.raw().get::<PdfRect>(key).unwrap();
                Rect::new(r.x0 - media.x0, media.y1 - r.y1, r.x1 - media.x0, media.y1 - r.y0)
            };
            out.push([down(b"MediaBox"), down(b"BleedBox"), down(b"TrimBox")]);
        }
        Ok(String::new())
    })
    .unwrap();
    out
}

fn rect(v: &Value) -> Rect {
    let n: Vec<f64> = v.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    Rect::new(n[0], n[1], n[0] + n[2], n[1] + n[3])
}

fn rects(v: &Value) -> Vec<Rect> {
    v.as_array().unwrap().iter().map(rect).collect()
}

fn near(a: Rect, b: Rect) -> bool {
    [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 0.01)
}

fn within(inner: Rect, outer: Rect) -> bool {
    near(inner.union(outer), outer)
}

/// Where a printer that fits (`shrink`) or keeps the size puts `media`: the scale and the top left corner. Written apart
/// from the code under test: the fitted sheet's middle is the printable area's, the unscaled one's is the paper's.
fn printer_puts(media: Rect, paper: Rect, printable: Rect, shrink: bool) -> (f64, f64, f64) {
    let (room, scale) = if shrink {
        let mut scale = 1.0_f64;
        for (have, need) in [(printable.x1 - printable.x0, media.x1), (printable.y1 - printable.y0, media.y1)] {
            if need * scale > have {
                scale = have / need;
            }
        }
        (printable, scale)
    } else {
        (paper, 1.0)
    };
    (scale, room.x0 + (room.x1 - room.x0 - media.x1 * scale) / 2.0, room.y0 + (room.y1 - room.y0 - media.y1 * scale) / 2.0)
}

/// The paper of a case and how the sheet goes on it.
#[derive(Clone, Copy)]
struct OnPaper {
    size: [f64; 2],
    /// Left, top, right, bottom.
    edges: Option<[f64; 4]>,
    shrink: bool,
}

impl OnPaper {
    fn paper(self) -> Rect {
        Rect::new(0.0, 0.0, self.size[0], self.size[1])
    }

    fn printable(self) -> Rect {
        let [left, top, right, bottom] = self.edges.unwrap_or_default();
        Rect::new(left, top, self.size[0] - right, self.size[1] - bottom)
    }

    fn all() -> Vec<Self> {
        let mut out = Vec::new();
        for size in [[612.0, 792.0], [1191.0, 842.0], [200.0, 300.0]] {
            for edges in [None, Some([12.0, 18.0, 15.0, 40.0])] {
                out.extend([true, false].map(|shrink| Self { size, edges, shrink }));
            }
        }
        out
    }
}

/// The boxes of `sheet` are the (media, bleed, trim) boxes `sent`, scaled and moved as the printer does.
fn check_boxes(sheet: &Value, [media, bleed, trim]: [Rect; 3], on: OnPaper, context: &str) {
    let (scale, x, y) = printer_puts(media, on.paper(), on.printable(), on.shrink);
    let placed = |r: Rect| Rect::new(x + r.x0 * scale, y + r.y0 * scale, x + r.x1 * scale, y + r.y1 * scale);
    assert!((sheet["scale"].as_f64().unwrap() - scale).abs() < 1e-4, "{context}: {sheet}");
    for (key, sent) in [("content", media), ("bleed", bleed), ("trim", trim)] {
        assert!(near(rect(&sheet[key]), placed(sent)), "{key} of {context}: {sheet}, sent {:?}", placed(sent));
    }
    // The pages stand side by side in the trim and fill its width.
    let (pages, trim) = (rects(&sheet["pageBoxes"]), rect(&sheet["trim"]));
    assert!(near(pages.iter().copied().reduce(|a, b| a.union(b)).unwrap(), trim), "{context}: {sheet}");
    assert!((pages.iter().map(|page| page.width()).sum::<f64>() - trim.width()).abs() < 0.01, "{context}: {sheet}");
}

/// The overflow of `sheet` is what of its bleed, slug and marks misses the printable area; the three together are the
/// page that is sent.
fn check_overflow(sheet: &Value, on: OnPaper, context: &str) {
    let bleed = rect(&sheet["bleed"]);
    let extents: Vec<Rect> = ["marks", "slug"].iter().filter(|key| !sheet[**key].is_null()).map(|key| rect(&sheet[*key])).collect();
    assert!(extents.iter().all(|extent| within(bleed, *extent)), "{context}: {sheet}");
    let printed = extents.into_iter().fold(bleed, |all, extent| all.union(extent));
    assert!(near(printed, rect(&sheet["content"])), "{context}: {sheet}");
    let overflow = rects(&sheet["overflow"]);
    let shown = printed.intersect(on.printable());
    let shown = if shown.width() > 0.0 && shown.height() > 0.0 { shown.area() } else { 0.0 };
    // The overflow and what prints make up the whole, without overlap.
    let missed: f64 = overflow.iter().map(Rect::area).sum();
    assert!((missed + shown - printed.area()).abs() < 0.05 * (printed.width() + printed.height()), "{context}: {sheet}");
    assert!(overflow.iter().all(|part| within(*part, printed)), "{context}: {sheet}");
    assert!(!on.shrink || overflow.is_empty(), "a sheet shrunk to fit fits: {context}: {sheet}");
}

/// Page sizes, spreads, order, marks, bleed, slug, scaling, papers and margins: every rectangle is the box of the page the
/// job sends, placed as a printer places it.
#[test]
fn the_layout_is_the_sent_pdf_on_its_paper() {
    let marks = [
        json!(false),
        json!({"crop": true, "offset": 20}),
        json!({"pageInfo": true, "offset": 2}),
        json!({"crop": true, "bleed": true, "pageInfo": true}),
    ];
    let mut jobs = Vec::new();
    let areas = [
        (json!(false), json!(false)),
        (json!(true), json!(false)),
        (json!(false), json!(true)),
        (json!([1, 2, 30, 4]), json!(true)),
        (json!(true), json!([0, 50, 5, 0])),
    ];
    for marks in &marks {
        for (at, (bleed, slug)) in areas.iter().enumerate() {
            for spreads in [false, true] {
                jobs.push(json!({"marks": marks, "spreads": spreads, "bleed": bleed, "slug": slug, "reverseOrder": at % 2 == 1}));
            }
        }
    }
    let (mut fitted, mut cut_off) = (0, 0);
    for (size, facing) in [((612.0, 792.0), true), ((400.0, 300.0), false), ((900.0, 250.0), true)] {
        let mut s = session(size, 4, facing);
        for job in &jobs {
            let sent = sent_boxes(&mut s, job);
            for (case, on) in OnPaper::all().into_iter().enumerate() {
                // Another sheet for each paper, so every sheet has its turn.
                let shown = case % sent.len();
                let mut p = job.clone();
                p["paperSize"] = json!(on.size);
                p["imageable"] = json!(on.edges);
                p["scaling"] = json!(if on.shrink { "shrinkToFit" } else { "exact" });
                p["previewSheet"] = json!(shown + 1);
                let context = format!("{size:?} {p}");
                let layout = s.execute("file.printLayout", &p).unwrap();
                assert_eq!(layout["sheetCount"], sent.len(), "{context}");
                let sheet = &layout["sheets"][0];
                for key in ["marks", "slug"] {
                    assert_eq!(sheet[key].is_null(), job[key] == json!(false), "{key} of {context}");
                }
                check_boxes(sheet, sent[shown], on, &context);
                check_overflow(sheet, on, &context);
                let overflows = !rects(&sheet["overflow"]).is_empty();
                assert_eq!(overflows, !layout["warnings"].as_array().unwrap().is_empty(), "{context}: {layout}");
                fitted += usize::from(sheet["scale"].as_f64().unwrap() < 1.0);
                cut_off += usize::from(overflows);
            }
        }
    }
    assert!(fitted > 0 && cut_off > 0, "{fitted} {cut_off}");
}

/// Flip turns the whole output page over: every rectangle changes sides within the page's box, which stays.
#[test]
fn a_flipped_sheet_changes_sides() {
    let mut s = session((400.0, 300.0), 3, true);
    let mut boxes = |flip: &str| {
        let p = json!({"colorMode": "gray", "flip": flip, "spreads": true, "bleed": true, "previewSheet": 2, "paperSize": [612, 792]});
        let sheet = s.execute("file.printLayout", &p).unwrap()["sheets"][0].clone();
        let pages = rects(&sheet["pageBoxes"]);
        (rect(&sheet["content"]), [rect(&sheet["trim"]), rect(&sheet["bleed"]), pages[0], pages[1]])
    };
    let (content, straight) = boxes("none");
    for (flip, x, y) in [("horizontal", true, false), ("vertical", false, true), ("both", true, true)] {
        let (same, flipped) = boxes(flip);
        assert!(near(same, content), "{flip}");
        for (r, was) in flipped.into_iter().zip(straight) {
            let (x0, x1) = if x { (content.x0 + content.x1 - was.x1, content.x0 + content.x1 - was.x0) } else { (was.x0, was.x1) };
            let (y0, y1) = if y { (content.y0 + content.y1 - was.y1, content.y0 + content.y1 - was.y0) } else { (was.y0, was.y1) };
            assert!(near(r, Rect::new(x0, y0, x1, y1)), "{flip}: {r:?} was {was:?}");
        }
    }
}

/// The layout counts the sheets the job has, for each choice of pages, and what one refuses the other refuses.
#[test]
fn the_layout_counts_the_sheets_of_the_job() {
    let mut s = session((300.0, 200.0), 7, true);
    s.execute("layout.createAlternate", &json!({"name": "Wide", "width": 400, "height": 200})).unwrap();
    s.edit(|d, _| {
        std::sync::Arc::make_mut(&mut d.spreads[1]).hidden = true;
        Ok(Value::Null)
    })
    .unwrap();
    let choices = [
        json!({}),
        json!({"pages": "2-6"}),
        json!({"pages": [5, 1, 5]}),
        json!({"layouts": ["Wide"]}),
        json!({"layouts": [], "separateJobs": true}),
        json!({"pages": "99"}),
        json!({"pages": "2-3"}),
        json!({"scaling": "huge"}),
        json!({"colorMode": "cmyk", "asBitmap": true}),
    ];
    let mut refused = 0;
    for choice in &choices {
        for order in [
            json!({}),
            json!({"sequence": "odd"}),
            json!({"sequence": "even", "reverseOrder": true}),
            json!({"spreads": true, "reverseOrder": true}),
            json!({"spreads": true, "sequence": "odd"}),
            json!({"pagesPerJob": 2}),
        ] {
            let mut p = choice.clone();
            p.as_object_mut().unwrap().extend(order.as_object().unwrap().clone());
            let layout = s.execute("file.printLayout", &p);
            p["dryRun"] = json!(true);
            match (layout, s.execute("file.print", &p)) {
                (Ok(layout), Ok(job)) => {
                    assert_eq!(layout["sheetCount"], job["pages"], "{p}");
                    assert_eq!(layout["skippedHidden"], job["skippedHidden"], "{p}");
                }
                (Err(layout), Err(job)) => {
                    refused += 1;
                    let reason = |e: crate::EngineError| match e {
                        crate::EngineError::BadParams { msg, .. } => msg,
                        e => e.to_string(),
                    };
                    assert_eq!(reason(layout), reason(job), "{p}");
                }
                (layout, job) => panic!("{p}: the layout says {layout:?}, the job {job:?}"),
            }
        }
    }
    assert!(refused > 0);
}

/// Papers, margins and sheet numbers out of range: refused with the reason, or taken to the nearest sheet; never a panic
/// or a rectangle that isn't a number.
#[test]
fn the_layout_survives_hostile_numbers() {
    let mut s = session((300.0, 200.0), 3, false);
    for bad in [
        json!({"paperSize": [0, 100]}),
        json!({"paperSize": [-5, 100]}),
        json!({"paperSize": [100]}),
        json!({"paperSize": [100, null]}),
        json!({"paperSize": "A4"}),
        json!({"paperSize": [100, 100], "imageable": [-1, 0, 0, 0]}),
        json!({"paperSize": [100, 100], "imageable": [50, 0, 50, 0]}),
        json!({"imageable": [1, 2, 3]}),
        json!({"previewSheet": 1.5}),
        json!({"previewSheet": "2"}),
    ] {
        let refused = s.execute("file.printLayout", &bad).unwrap_err();
        let key = if bad.get("imageable").is_some() { "imageable" } else { bad.as_object().unwrap().keys().next().unwrap() };
        assert!(refused.to_string().contains(&format!("`{key}`")), "{bad}: {refused}");
    }
    for (asked, shown) in [(json!(0), 1), (json!(-3), 1), (json!(2), 2), (json!(4), 3), (json!(1e300), 3)] {
        let layout = s.execute("file.printLayout", &json!({"previewSheet": asked, "paperSize": [612, 792]})).unwrap();
        assert_eq!(layout["sheets"][0]["number"], shown, "{asked}");
    }
    for size in [[1e-9, 1e-9], [1e300, 1e300], [1e-9, 1e300]] {
        for scaling in ["exact", "shrinkToFit"] {
            let layout = s.execute("file.printLayout", &json!({"paperSize": size, "scaling": scaling, "marks": true})).unwrap();
            assert!(rect(&layout["sheets"][0]["content"]).is_finite(), "{layout}");
        }
    }
    // A long range that names each page many times prints it once.
    let every = (0..10_000).map(|n| (n % 3 + 1).to_string()).collect::<Vec<_>>().join(",");
    assert_eq!(s.execute("file.printLayout", &json!({"pages": every})).unwrap()["sheetCount"], 3);
}
