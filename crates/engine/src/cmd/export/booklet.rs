use super::{EngineError, Result, Session, Value, bad, json, str_param};

pub(super) fn print_booklet(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        if booklet_print_requested(p)? {
            let title = s.doc()?.doc.title.clone();
            crate::cmd::print::build_job("file.printBooklet", &booklet_job_params(p, false), title, craft_print::backend())?;
            return Err(bad("file.printBooklet", "printing isn't available on the web: export a PDF and print it"));
        }
        print_booklet_with(s, p)
    }
    #[cfg(not(target_arch = "wasm32"))]
    print_booklet_with(s, p, craft_print::submit)
}

/// Whether `p` asks for the booklet to be printed; `print` with a `path` is refused.
fn booklet_print_requested(p: &Value) -> Result<bool> {
    const ID: &str = "file.printBooklet";
    let print = match p.get("print") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad(ID, "`print` must be a boolean")),
    };
    let path = match p.get("path") {
        None | Some(Value::Null) => false,
        Some(Value::String(_)) => true,
        Some(_) => return Err(bad(ID, "`path` must be a string")),
    };
    if print && path {
        return Err(bad(ID, "`path` and `print` can't be combined"));
    }
    if !print
        && let Some(k) = ["printer", "copies", "collate", "duplex", "scaling", "grayscale", "driverOptions", "dryRun"]
            .into_iter()
            .find(|k| !matches!(p.get(*k), None | Some(Value::Null)))
    {
        return Err(bad(ID, format!("`{k}` is for printing: add `print: true`")));
    }
    Ok(print)
}

/// `p` with `duplex` set to a concrete value: "auto" (or none) is two-sided, flipping on the short
/// edge of a landscape sheet and the long edge of a portrait one.
fn booklet_job_params(p: &Value, landscape_sheet: bool) -> Value {
    match p.get("duplex") {
        None | Some(Value::Null) => {}
        Some(Value::String(d)) if d == "auto" => {}
        Some(_) => return p.clone(),
    }
    crate::cmd::with_param(p, "duplex", json!(if landscape_sheet { "shortEdge" } else { "longEdge" }))
}

#[cfg(not(target_arch = "wasm32"))]
fn print_booklet_with(
    s: &mut Session,
    p: &Value,
    mut submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    print_booklet_impl(s, p, Some(&mut submit))
}

#[cfg(target_arch = "wasm32")]
fn print_booklet_with(s: &mut Session, p: &Value) -> Result<Value> {
    print_booklet_impl(s, p)
}

#[cfg(not(target_arch = "wasm32"))]
type Submit<'a> = Option<&'a mut dyn FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>>;

fn print_booklet_impl(s: &mut Session, p: &Value, #[cfg(not(target_arch = "wasm32"))] submit: Submit<'_>) -> Result<Value> {
    const ID: &str = "file.printBooklet";
    // On the web `print_booklet` has already refused a print.
    #[cfg(not(target_arch = "wasm32"))]
    let print = booklet_print_requested(p)?;
    let kind = match str_param(p, "type").unwrap_or("saddleStitch") {
        "saddleStitch" => designcraft_pdf::BookletKind::SaddleStitch,
        "twoUpConsecutive" | "twoUp" => designcraft_pdf::BookletKind::TwoUpConsecutive,
        t => {
            return Err(bad(ID, format!("unknown type `{t}` (saddleStitch, twoUpConsecutive)")));
        }
    };
    let st = s.doc()?;
    let space_between = p.get("spaceBetween").and_then(Value::as_f64).unwrap_or(0.0);
    // Past the largest sheet a gap can only collapse the pages to nothing when fitted to a paper.
    if space_between > 14_400.0 {
        return Err(bad(ID, "`spaceBetween` is at most 14400 pt"));
    }
    let paper = booklet_paper(p, &st.doc)?;
    let mut notes = Vec::new();
    let has = |key: &str| !matches!(p.get(key), None | Some(Value::Null));
    if paper.is_none() && has("orientation") {
        notes.push("`orientation` has no effect without `paper`: the sheet is the printer spread's own size".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let (job, dry_run) = if print {
        let dry_run = crate::cmd::print::bool_opt(ID, p, "dryRun", false)?;
        let landscape = paper.map_or_else(|| booklet_spread_is_landscape(&st.doc, space_between), |(w, h)| w > h);
        let job = crate::cmd::print::build_job(ID, &booklet_job_params(p, landscape), st.doc.title.clone(), craft_print::backend())?;
        // The job has no paper field: the printer feeds its own paper, whatever size the sheets are.
        if paper.is_some() {
            notes.push(
                "the print job can't choose the paper: the printer uses its own paper setting, so set the same paper size on the printer".to_string(),
            );
        }
        (Some(job), dry_run)
    } else {
        (None, false)
    };
    let opts = designcraft_pdf::BookletOptions { kind, space_between, title: None, paper };
    let r = designcraft_pdf::export_booklet(&crate::cmd::interchange::with_pdf_boxes(&st.doc), &s.cache, &opts)
        .map_err(|e| EngineError::Other(e.to_string()))?;
    let mut warnings = r.warnings.clone();
    warnings.extend(notes);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(job) = job {
        let command = craft_print::command_preview(&job).map_err(|e| bad(ID, e.to_string()))?;
        if !dry_run && let Some(submit) = submit {
            submit(&r.bytes, &job).map_err(|e| bad(ID, e.to_string()))?;
        }
        return Ok(
            json!({"printer": job.printer, "copies": job.copies, "sheets": r.pages, "bytes": r.bytes.len(), "command": command, "warnings": warnings}),
        );
    }
    match str_param(p, "path") {
        Some(path) => {
            #[cfg(not(target_arch = "wasm32"))]
            crate::io::write_file(path, &r.bytes).map_err(EngineError::Other)?;
            Ok(json!({"path": path, "bytes": r.bytes.len(), "sheets": r.pages, "warnings": warnings}))
        }
        None => Ok(json!({"base64": crate::cmd::file::base64_encode(&r.bytes), "bytes": r.bytes.len(), "sheets": r.pages, "warnings": warnings})),
    }
}

/// Print Booklet's sheet: `paper` (a page-size preset name, or `[width, height]` in points) turned
/// to `orientation`; without one, the orientation of the printer spread (two pages and the
/// `spaceBetween` gap, as the writer lays it out; wider than tall: landscape). No `paper`: `None`,
/// the sheet is the spread's own size.
fn booklet_paper(p: &Value, doc: &designcraft_doc::Document) -> Result<Option<(f64, f64)>> {
    const ID: &str = "file.printBooklet";
    let orientation = match p.get("orientation") {
        None | Some(Value::Null) => None,
        Some(Value::String(o)) if matches!(o.as_str(), "landscape" | "portrait") => Some(o.as_str()),
        Some(Value::String(o)) => return Err(bad(ID, format!("unknown orientation `{o}` (portrait, landscape)"))),
        Some(o) => return Err(bad(ID, format!("`orientation`: \"portrait\" or \"landscape\", not {o}"))),
    };
    let (w, h) = match p.get("paper") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(name)) => {
            let pr = designcraft_doc::build::PRESETS
                .iter()
                .find(|x| x.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| bad(ID, format!("no paper size `{name}`")))?;
            (pr.width, pr.height)
        }
        Some(v) => match v.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()) {
            Some(Some(wh)) if wh.len() == 2 && wh.iter().all(|x| x.is_finite() && *x >= 1.0 && *x <= 14_400.0) => (wh[0], wh[1]),
            _ => return Err(bad(ID, "`paper`: a page-size preset name or [width, height] in points (1–14400)")),
        },
    };
    let landscape = match orientation {
        Some(o) => o == "landscape",
        None => booklet_spread_is_landscape(doc, p.get("spaceBetween").and_then(Value::as_f64).unwrap_or(0.0)),
    };
    let (short, long) = (w.min(h), w.max(h));
    Ok(Some(if landscape { (long, short) } else { (short, long) }))
}

/// Whether Print Booklet's printer spread, as the writer lays it out (two pages side by side, each
/// as wide as the widest page, with `space_between` (a negative gap is none) between them, and as
/// tall as the tallest page), is wider than tall: the paper orientation it takes by default. With
/// pages of different shapes, that size is no single page's.
pub fn booklet_spread_is_landscape(doc: &designcraft_doc::Document, space_between: f64) -> bool {
    let (mut pw, mut ph) = (0.0f64, 0.0f64);
    for page in doc.spreads.iter().flat_map(|s| &s.pages) {
        pw = pw.max(page.width);
        ph = ph.max(page.height);
    }
    2.0 * pw + space_between.max(0.0) > ph
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn booklet_imposes_pages_in_pairs() {
        use designcraft_pdf::{BookletKind, booklet_pairs};
        assert_eq!(booklet_pairs(8, BookletKind::SaddleStitch), [(Some(7), Some(0)), (Some(1), Some(6)), (Some(5), Some(2)), (Some(3), Some(4))]);
        assert_eq!(booklet_pairs(6, BookletKind::SaddleStitch)[0], (None, Some(0)), "padded with blanks");
        assert_eq!(booklet_pairs(3, BookletKind::TwoUpConsecutive), [(Some(0), Some(1)), (Some(2), None)]);
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 4})).unwrap();
        let r = s.execute("file.printBooklet", &json!({"spaceBetween": 18})).unwrap();
        assert_eq!(r["sheets"], 2);
        let pdf = String::from_utf8_lossy(&crate::cmd::file::base64_decode(r["base64"].as_str().unwrap())).into_owned();
        let mb = pdf.find("/MediaBox").map(|i| pdf[i..i + 40].to_string()).unwrap_or_default();
        assert!(mb.contains("1242"), "two 612 pt pages and an 18 pt gap: {mb}");
        assert!(s.execute("file.printBooklet", &json!({"type": "perfectBound"})).is_err());
        // Page 1's black box lands on the right half of the first sheet (page 4 is on the left).
        let id = s.execute("frame.create", &json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
        let r = s.execute("file.printBooklet", &json!({})).unwrap();
        let bytes = crate::cmd::file::base64_decode(r["base64"].as_str().unwrap());
        let px = designcraft_render::decode_pixmap_page(&bytes, 0).expect("rasterised");
        let (w, h) = (px.width() as f64, px.height() as f64);
        let at = |x: f64, y: f64| px.sample((x / 1224.0 * w) as u16, (y / 792.0 * h) as u16);
        let (ink, blank) = (at(612.0 + 200.0, 200.0), at(200.0, 200.0));
        assert!(ink.a > 200 && ink.r < 60, "right half has page 1: {ink:?}");
        assert!(blank.a < 30 || blank.r > 200, "left half (page 4) is empty: {blank:?}");
    }

    /// A chosen paper size and orientation set each sheet's size; a printer spread larger than the paper
    /// is scaled down to fit inside it.
    #[test]
    fn booklet_on_a_paper_size_fits_the_spread_on_the_sheet() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"preset": "Letter", "pages": 4})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
        let sheets = |s: &mut Session, p: serde_json::Value| {
            let r = s.execute("file.printBooklet", &p).unwrap();
            let bytes = crate::cmd::file::base64_decode(r["base64"].as_str().unwrap());
            (designcraft_render::pdf_page_sizes(&bytes).unwrap(), bytes)
        };
        let (wide, bytes) = sheets(&mut s, json!({"paper": "A4"}));
        let (tall, _) = sheets(&mut s, json!({"paper": "A4", "orientation": "portrait"}));
        let (custom, _) = sheets(&mut s, json!({"paper": [500, 400], "orientation": "landscape"}));
        let (spread, _) = sheets(&mut s, json!({}));
        assert!(wide[0].0 > wide[0].1, "a spread of two pages takes landscape paper: {wide:?}");
        assert_eq!((wide[0].0.round(), wide[0].1.round()), (tall[0].1.round(), tall[0].0.round()), "portrait turns the same paper");
        assert_eq!((custom[0].0.round(), custom[0].1.round()), (500.0, 400.0));
        assert!(wide[0].0 < spread[0].0 && wide[0].1 < spread[0].1, "A4 is smaller than two Letter pages: {wide:?} {spread:?}");
        // Page 1's box sits in the right half of the scaled-down spread, not where it lies on the unscaled one.
        let (sw, sh) = wide[0];
        let k = (sw / 1224.0).min(sh / 792.0);
        let (ox, oy) = ((sw - 1224.0 * k) / 2.0, (sh - 792.0 * k) / 2.0);
        let px = designcraft_render::decode_pixmap_page(&bytes, 0).expect("rasterised");
        let at = |x: f64, y: f64| px.sample((x / sw * px.width() as f64) as u16, (y / sh * px.height() as f64) as u16);
        let (ink, unscaled) = (at(ox + (612.0 + 200.0) * k, oy + 200.0 * k), at(612.0 + 108.0, 290.0));
        assert!(ink.a > 200 && ink.r < 60, "page 1's box is scaled with its spread: {ink:?}");
        assert!(unscaled.a < 30 || unscaled.r > 200, "nothing at the unscaled position: {unscaled:?}");
        for bad in [
            json!({"paper": "No Such Paper"}),
            json!({"paper": [0, 100]}),
            json!({"paper": "A4", "orientation": "sideways"}),
            json!({"orientation": "sideways"}),
            json!({"paper": "A4", "orientation": false}),
        ] {
            assert!(s.execute("file.printBooklet", &bad).is_err(), "{bad}");
        }
    }

    /// The default orientation follows the printer spread the writer builds, gap included.
    #[test]
    fn booklet_paper_orientation_counts_the_gap() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 620, "pages": 4})).unwrap();
        let sheet = |s: &mut Session, p: serde_json::Value| {
            let r = s.execute("file.printBooklet", &p).unwrap();
            designcraft_render::pdf_page_sizes(&crate::cmd::file::base64_decode(r["base64"].as_str().unwrap())).unwrap()[0]
        };
        let gapped = sheet(&mut s, json!({"paper": "A4", "spaceBetween": 30}));
        let tight = sheet(&mut s, json!({"paper": "A4", "spaceBetween": 0}));
        assert!(gapped.0 > gapped.1, "a 630 pt wide spread takes landscape paper: {gapped:?}");
        assert!(tight.0 < tight.1, "a 600 pt wide spread under 620 pt pages takes portrait paper: {tight:?}");
    }

    /// Printing sends the booklet's PDF to one job; Automatic two-sided flips on the short edge of a
    /// landscape sheet and the long edge of a portrait one, and an explicit choice wins.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn booklet_prints_as_one_two_sided_job() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 4})).unwrap();
        let print = |s: &mut Session, p: serde_json::Value| {
            let mut jobs = Vec::new();
            let r = super::print_booklet_with(s, &p, |pdf, job| {
                jobs.push((pdf.to_vec(), job.clone()));
                Ok("ok".into())
            });
            (r, jobs)
        };
        let (r, jobs) = print(&mut s, json!({"print": true, "printer": "Office", "copies": 2}));
        let r = r.unwrap();
        assert_eq!(jobs.len(), 1);
        let (pdf, job) = &jobs[0];
        assert_eq!(designcraft_render::pdf_page_sizes(pdf).unwrap().len() as u64, r["sheets"].as_u64().unwrap());
        assert_eq!((job.printer.as_deref(), job.copies), (Some("Office"), 2));
        assert_eq!(job.duplex, Some(craft_print::Duplex::ShortEdge), "two portrait pages side by side make a landscape sheet");
        assert!(r["command"].is_array() && r["bytes"].as_u64() == Some(pdf.len() as u64));
        let (_, jobs) = print(&mut s, json!({"print": true, "paper": "A4", "orientation": "portrait", "duplex": "auto"}));
        assert_eq!(jobs[0].1.duplex, Some(craft_print::Duplex::LongEdge));
        let (_, jobs) = print(&mut s, json!({"print": true, "duplex": "off"}));
        assert_eq!(jobs[0].1.duplex, Some(craft_print::Duplex::Off));
        let (r, jobs) = print(&mut s, json!({"print": true, "dryRun": true}));
        assert!(jobs.is_empty() && r.unwrap()["command"].is_array(), "a dry run submits nothing");
        for dry in [json!("true"), json!(1)] {
            let (r, jobs) = print(&mut s, json!({"print": true, "dryRun": dry}));
            assert!(r.is_err() && jobs.is_empty(), "a dryRun that isn't a boolean is refused, not read as false");
        }
        let (r, _) = print(&mut s, json!({"print": true, "dryRun": true, "duplex": "sideways"}));
        let e = r.unwrap_err().to_string();
        assert!(e.contains("file.printBooklet") && e.contains("auto"), "{e}");
        let (r, _) = print(&mut s, json!({"print": true, "dryRun": true, "paper": "A4"}));
        let warned =
            |r: &serde_json::Value, what: &str| r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().is_some_and(|w| w.contains(what)));
        assert!(warned(&r.unwrap(), "paper"), "a paper size can't be sent to the printer");
        let (r, _) = print(&mut s, json!({"orientation": "portrait"}));
        assert!(warned(&r.unwrap(), "orientation"), "an orientation without a paper is said to do nothing");
        let (r, jobs) = print(&mut s, json!({"printer": "Office", "copies": 2}));
        assert!(r.is_err() && jobs.is_empty(), "job options without `print` are refused, not dropped");
        let (r, jobs) = print(&mut s, json!({"print": true, "path": "/tmp/x.pdf"}));
        assert!(r.is_err() && jobs.is_empty(), "print and path don't combine");
        let (r, jobs) = print(&mut s, json!({"print": true, "path": 42}));
        assert!(r.is_err() && jobs.is_empty(), "a path that isn't a string is refused, not ignored");
        let (r, _) = print(&mut s, json!({"paper": "A4", "spaceBetween": 1e308}));
        assert!(r.is_err(), "a gap wider than any sheet is refused, not written as empty sheets");
        let (r, jobs) = print(&mut s, json!({}));
        assert!(r.unwrap()["base64"].is_string() && jobs.is_empty(), "without print the booklet is returned");
    }
}
