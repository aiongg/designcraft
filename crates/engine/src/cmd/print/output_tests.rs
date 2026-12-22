//! Where a job's PDF goes: `path`, `passThrough`, and what each of `file.print`'s keys does with them.

use serde_json::{Value, json};

use super::pdf_file::{ONE_FILE, PRINTER_KEYS, PRINTER_ONLY, PdfFile};
use super::run::print_with_backend;
use super::{pass_through, printers};
use crate::Session;
use crate::cmd::export::{PER_JOB_KEYS, PRINT_KEYS, refuse_for_print};
use crate::file_access::{AutomationRoots, confine};

/// A fresh folder for one test's files.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dc-print-file-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `params` with the members of `more`.
fn with(params: &Value, more: &Value) -> Value {
    let mut out = params.clone();
    out.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    out
}

/// Two small pages with text and a coloured frame.
fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 144, "height": 108, "margins": 9})).unwrap();
    s.execute("frame.create", &json!({"rect": [10, 10, 100, 60], "content": "text", "text": "Two pages of text"})).unwrap();
    s.execute("frame.create", &json!({"rect": [20, 40, 60, 40]})).unwrap();
    s
}

/// The PDFs a CUPS queue gets for `params`, and the command's result.
fn sent(s: &mut Session, params: &Value) -> crate::Result<(Vec<Vec<u8>>, Value)> {
    let mut pdfs = Vec::new();
    let result = print_with_backend(s, params, Some(craft_print::Backend::Cups), |pdf, _| {
        pdfs.push(pdf.to_vec());
        Ok("ok".into())
    })?;
    Ok((pdfs, result))
}

/// The file `params` write to `path`, and the command's result. No spooler is asked.
fn saved(s: &mut Session, params: &Value, path: &std::path::Path) -> (Option<Vec<u8>>, Value) {
    let _ = std::fs::remove_file(path);
    let params = with(params, &json!({"path": text(path)}));
    let result = print_with_backend(s, &params, None, |_, _| panic!("{params}: a file is not submitted"));
    (std::fs::read(path).ok(), result.unwrap_or_else(|e| panic!("{params}: {e}")))
}

fn warned(result: &Value, note: &str) -> bool {
    result["warnings"].as_array().unwrap().iter().any(|warning| warning == note)
}

/// What a key does to a job that already has `passThrough` or `path`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    /// The job is refused.
    Refused,
    /// The job is made without it, and a warning says so.
    Noted,
    /// The job's PDF is the one a printer gets with it.
    Applied,
}
use Fate::{Applied, Noted, Refused};

/// One key of `file.print` at a value other than its default.
struct Key {
    key: &'static str,
    value: Value,
    /// With `passThrough`.
    pass: Fate,
    /// With `path`.
    file: Fate,
    /// The settings without which the command takes the key in no job, or a quicker resolution.
    beside: Value,
}

/// Every key of `file.print`. A new one needs a row here: say what it does to a PDF file, and whether it makes DesignCraft
/// convert or draw the pages (then it also belongs in `NEEDS_APP_PAGES`).
fn table() -> Vec<Key> {
    let row = |key, value, pass, file| Key { key, value, pass, file, beside: json!({}) };
    let beside = |key, value, pass, file, beside| Key { key, value, pass, file, beside };
    vec![
        // Stored with the document.
        row("spreads", json!(true), Applied, Applied),
        row("bleed", json!(true), Applied, Applied),
        row("slug", json!(true), Applied, Applied),
        row("marks", json!(true), Applied, Applied),
        row("standard", json!("x4"), Applied, Applied),
        row("compatibility", json!("1.6"), Applied, Applied),
        row("compressImages", json!(true), Applied, Applied),
        row("compression", json!({"color": {"downsample": "bicubic", "ppi": 150}}), Applied, Applied),
        row("output", json!({"conversion": "destination", "destination": designcraft_color::cms::SRGB}), Refused, Applied),
        row("flatten", json!("high"), Applied, Applied),
        row("ignoreSpreadOverrides", json!(true), Applied, Applied),
        row("spotOverlapsToProcess", json!(true), Applied, Applied),
        row("tagged", json!(true), Applied, Applied),
        row("copies", json!(3), Applied, Noted),
        row("collate", json!(false), Applied, Noted),
        row("duplex", json!("longEdge"), Applied, Noted),
        row("scaling", json!("exact"), Applied, Noted),
        row("colorMode", json!("cmyk"), Refused, Applied),
        row("textAsBlack", json!(true), Applied, Applied),
        row("colorManagement", json!({"handling": "app"}), Refused, Applied),
        row("proofResolution", json!(150), Applied, Applied),
        row("grayscale", json!(true), Refused, Applied),
        row("sequence", json!("odd"), Applied, Applied),
        row("reverseOrder", json!(true), Applied, Applied),
        row("sendData", json!("proxy"), Applied, Applied),
        row("outputResolution", json!(300), Applied, Applied),
        row("fonts", json!("complete"), Applied, Applied),
        beside("asBitmap", json!(true), Refused, Applied, json!({"bitmapResolution": 72})),
        row("bitmapResolution", json!(150), Applied, Applied),
        row("pagesPerJob", json!(1), Applied, Noted),
        row("layers", json!("all"), Applied, Applied),
        row("includeNonPrinting", json!(true), Applied, Applied),
        row("printBlankPages", json!(false), Applied, Applied),
        row("guides", json!({"rulers": true, "baselineGrid": true}), Applied, Applied),
        row("inks", json!([{"ink": "Cyan", "print": false}]), Refused, Applied),
        row("allSpotsToProcess", json!(true), Refused, Applied),
        beside("flip", json!("horizontal"), Refused, Applied, json!({"colorMode": "gray"})),
        beside("negative", json!(true), Refused, Applied, json!({"colorMode": "gray"})),
        row("plateResolution", json!(300), Applied, Applied),
        row("dotShape", json!("line"), Applied, Applied),
        row("separationsOutput", json!("proof"), Applied, Applied),
        beside("trapping", json!("builtIn"), Refused, Applied, json!({"colorMode": "separations", "plateResolution": 300})),
        beside("simulateOverprint", json!(true), Refused, Applied, json!({"colorMode": "rgb", "plateResolution": 150})),
        row("paper", json!({"size": "a5"}), Applied, Applied),
        row("orientation", json!("landscape"), Applied, Applied),
        beside("position", json!("topLeft"), Applied, Applied, json!({"paper": {"size": "a5"}, "scaling": "exact"})),
        row("scale", json!({"width": 50, "height": 80}), Applied, Applied),
        beside(
            "tile",
            json!({"mode": "auto"}),
            Applied,
            Applied,
            json!({"paper": {"size": "custom", "width": 100, "height": 90}, "scaling": "exact"}),
        ),
        row("thumbnails", json!({"perSheet": 4}), Applied, Applied),
        // Chosen for one job.
        row("path", json!("out.pdf"), Noted, Applied),
        row("parentPages", json!(true), Applied, Applied),
        row("separateSizes", json!(true), Applied, Applied),
        row("passThrough", json!(true), Applied, Noted),
        row("tileZeroPoint", json!([0, 0]), Applied, Applied),
        beside("paperSize", json!([300, 200]), Applied, Applied, json!({"scale": {"width": 50}})),
        beside("imageable", json!([9, 9, 9, 9]), Applied, Applied, json!({"paper": {"size": "a5"}})),
        row("placedInks", json!("known"), Applied, Applied),
        row("pages", json!("2"), Applied, Applied),
        beside("pageNumbering", json!("section"), Applied, Applied, json!({"pages": "2"})),
        row("layouts", json!([]), Applied, Applied),
        row("separateJobs", json!(true), Applied, Applied),
        row("dryRun", json!(true), Applied, Applied),
        row("title", json!("A title"), Applied, Applied),
        row("author", json!("An author"), Applied, Applied),
        row("created", json!(1_600_000_000), Applied, Applied),
        row("advanceSeconds", json!(5), Applied, Applied),
        row("printer", json!("Press"), Applied, Noted),
        row("media", json!("A4"), Applied, Noted),
        row("driverOptions", json!({"InputSlot": "Tray2"}), Applied, Noted),
        row("preset", json!("PDF/X-1a:2003"), Applied, Applied),
        row("useDocumentSettings", json!(true), Applied, Applied),
        // Shared with Export PDF.
        row("oversized", json!("crop"), Applied, Applied),
        row("preflight", json!("warn"), Applied, Applied),
    ]
}

/// The job every row is added to. A fixed date: two exports would otherwise take the clock's second.
fn job() -> Value {
    json!({"created": 1_700_000_000})
}

#[test]
fn every_key_of_a_print_job_has_a_row() {
    let rows: Vec<&str> = table().iter().map(|row| row.key).collect();
    // The keys of Export PDF alone are refused for a print.
    let prints = |key: &&str| refuse_for_print("file.print", &json!({*key: true})).is_ok();
    let keys: Vec<&str> = PRINT_KEYS.iter().chain(PER_JOB_KEYS).copied().filter(prints).collect();
    let missing: Vec<_> = keys.iter().filter(|key| !rows.contains(key)).collect();
    let gone: Vec<_> = rows.iter().filter(|key| !keys.contains(key)).collect();
    assert!(missing.is_empty() && gone.is_empty(), "keys without a row: {missing:?}; rows without a key: {gone:?}");
    // The keys a dialog leaves out are the ones the table says are refused or have no use.
    let listed = |fate: fn(&Key) -> bool| -> Vec<&'static str> { table().iter().filter(|row| fate(row)).map(|row| row.key).collect() };
    let mut refused: Vec<&str> = pass_through::print_app_page_keys().collect();
    refused.sort_unstable();
    refused.dedup();
    let mut expected = listed(|row| row.pass == Refused);
    expected.sort_unstable();
    assert_eq!(refused, expected);
    let mut unused = PRINTER_KEYS.to_vec();
    unused.sort_unstable();
    let mut expected = listed(|row| row.file == Noted);
    expected.sort_unstable();
    assert_eq!(unused, expected);
}

/// With `path`, a key that applies gives the PDF a printer would get, and a printer's key gives the PDF of the job without it
/// and a note.
#[test]
fn a_file_holds_what_the_printer_would_get() {
    let mut s = session();
    let dir = folder("keys");
    let path = dir.join("out.pdf");
    let plain = saved(&mut s, &job(), &path).0.unwrap();
    for row in table().into_iter().filter(|row| row.key != "path") {
        let params = with(&with(&job(), &row.beside), &json!({row.key: row.value}));
        let (file, result) = saved(&mut s, &params, &path);
        assert_eq!((&result["destination"], &result["command"]), (&json!("file"), &Value::Null), "{params}");
        assert_eq!((&result["submissions"], &result["passThrough"]), (&json!([]), &json!(false)), "{params}");
        let noted = warned(&result, PRINTER_ONLY) || warned(&result, ONE_FILE);
        assert_eq!(noted, row.file == Noted, "{params}: {}", result["warnings"]);
        if row.key == "dryRun" {
            assert!(file.is_none() && result["bytes"].as_u64().unwrap() > 500, "{params}: {result}");
            continue;
        }
        let file = file.unwrap_or_else(|| panic!("{params}: no file"));
        assert_eq!(result["bytes"], file.len(), "{params}");
        if row.file == Noted {
            assert!(file == plain, "{params}: a printer setting changed the file");
        } else {
            let (pdfs, _) = sent(&mut s, &params).unwrap();
            assert!(pdfs.len() == 1 && pdfs[0] == file, "{params}: the printer gets another PDF");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// With `passThrough`, a key that needs the pages changed is refused by name before anything is sent, and any other sends the
/// PDFs it sends without.
#[test]
fn pass_through_refuses_what_changes_the_pages() {
    let mut s = session();
    let on = json!({"passThrough": true});
    for row in table() {
        // `path` leaves `passThrough` out, and the paper of a queue nobody has can't be sent.
        if row.key == "path" {
            continue;
        }
        let params = with(&job(), &json!({row.key: row.value}));
        if row.pass == Refused {
            let why = print_with_backend(&mut s, &with(&params, &on), Some(craft_print::Backend::Cups), |_, _| panic!("{params} was sent"));
            let why = why.unwrap_err().to_string();
            assert!(why.contains(&format!("`{}", row.key)) && why.contains("turn `passThrough` off"), "{params}: {why}");
            continue;
        }
        assert!(pass_through::parse("file.print", &with(&params, &on)).unwrap(), "{params}");
        if row.key == "media" {
            continue;
        }
        let params = with(&params, &row.beside);
        let (without, result) = sent(&mut s, &with(&params, &json!({"passThrough": false}))).unwrap();
        assert_eq!(result["passThrough"], false);
        let (pdfs, result) = sent(&mut s, &with(&params, &on)).unwrap();
        assert!(pdfs == without, "{params}: the PDF changed");
        assert_eq!((&result["passThrough"], &result["destination"]), (&json!(true), &json!("printer")));
    }
    // What a preset brings is checked too: Screen and Email converts to sRGB.
    let why = sent(&mut s, &json!({"preset": "Screen and Email", "passThrough": true})).unwrap_err().to_string();
    assert!(why.contains("`output.conversion`"), "{why}");
}

/// Any two keys together: refused with `passThrough` exactly when one of them is, and noted with `path` when one of them is.
/// Only `scaling` depends on the other: a file whose pages go on sheets has a use for it.
#[test]
fn two_keys_together_do_what_each_does_alone() {
    const ON_SHEETS: [&str; 6] = ["paper", "orientation", "position", "scale", "tile", "thumbnails"];
    let rows = table();
    let with_file = |row: &Key, other: &Key| if row.key == "scaling" && ON_SHEETS.contains(&other.key) { Applied } else { row.file };
    for (at, a) in rows.iter().enumerate() {
        for b in rows.iter().skip(at + 1) {
            let both = json!({a.key: a.value, b.key: b.value});
            let mut with_pass = both.clone();
            with_pass["passThrough"] = json!(true);
            let refused = pass_through::parse("file.print", &with_pass).is_err();
            assert_eq!(refused, a.pass == Refused || b.pass == Refused, "{both}");
            assert!(pass_through::parse("file.print", &json!({a.key: a.value, b.key: b.value, "passThrough": false})).is_ok(), "{both}");
            let mut with_path = both.clone();
            with_path["path"] = json!("out.pdf");
            let (file, left) = PdfFile::split("file.print", &with_path).unwrap();
            let noted = file.unwrap().notes().next().is_some();
            assert_eq!(noted, with_file(a, b) == Noted || with_file(b, a) == Noted, "{both}");
            for (row, other) in [(a, b), (b, a)].into_iter().filter(|(row, _)| row.key != "path") {
                assert_eq!(left.get(row.key).is_some(), with_file(row, other) != Noted, "{both}: {left}");
            }
        }
    }
}

/// The defaults of the printer's keys are no choice, however they are written, and values a printer would refuse don't matter.
#[test]
fn a_file_notes_only_settings_that_were_made() {
    let notes = |params: Value| PdfFile::split("file.print", &with(&params, &json!({"path": "a.pdf"}))).unwrap().0.unwrap().notes().count();
    let defaults = json!({"printer": "", "copies": 1.0, "collate": true, "duplex": "default", "scaling": "shrinkToFit", "media": null,
        "driverOptions": {}, "passThrough": false, "pagesPerJob": null});
    assert_eq!(notes(defaults), 0);
    assert_eq!(notes(json!({"copies": 2, "duplex": "sideways", "media": 5})), 1, "one line for all of them");
    assert_eq!(notes(json!({"copies": 2, "pagesPerJob": 4})), 2);
}

/// The one settings model: with the keys of Export PDF, a job saved as a file is the file Export PDF writes.
#[test]
fn a_saved_job_is_the_file_export_pdf_writes() {
    let mut s = Session::new();
    s.execute("file.newSample", &json!({})).unwrap();
    let dir = folder("export");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    let keys = json!({"pages": "1-3", "marks": true, "bleed": true, "standard": "x4", "created": 1_700_000_000,
        "compression": {"color": {"downsample": "bicubic", "ppi": 150}}});
    let (saved_job, result) = saved(&mut s, &keys, &a);
    s.execute("file.exportPdf", &with(&keys, &json!({"path": text(&b)}))).unwrap();
    assert!(saved_job.unwrap() == std::fs::read(&b).unwrap(), "one settings model, one file");
    assert_eq!((&result["path"], &result["pages"]), (&json!(text(&a)), &json!(3)));
    // Grey pages are the print's own.
    let gray = with(&with(&keys, &json!({"standard": "none"})), &json!({"grayscale": true}));
    assert!(saved(&mut s, &gray, &a).0.unwrap() != std::fs::read(&b).unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_name_that_cannot_be_written_is_refused() {
    let mut s = session();
    let dir = folder("refused");
    let print = |s: &mut Session, params: &Value| {
        let result = print_with_backend(s, params, None, |_, _| panic!("{params}: a file is not submitted"));
        result.map_err(|e| e.to_string())
    };
    for path in [json!(""), json!("  "), json!(7), json!(true), json!(["a.pdf"])] {
        let why = print(&mut s, &json!({"path": path})).unwrap_err();
        assert!(why.contains("`path` must be a file name"), "{path}: {why}");
    }
    // Names no system takes, and a folder that isn't there.
    for name in ["a\0b.pdf".to_owned(), "x".repeat(100_000), "no such folder/a.pdf".to_owned()] {
        assert!(print(&mut s, &json!({"path": text(&dir.join(&name))})).is_err());
    }
    for passed in [json!("yes"), json!(1)] {
        assert!(sent(&mut s, &json!({"passThrough": passed})).unwrap_err().to_string().contains("`passThrough` must be a boolean"));
    }

    // One file holds one job.
    s.execute("layout.createAlternate", &json!({"name": "Wide", "width": 300, "height": 200})).unwrap();
    let layouts: Vec<String> = s.doc().unwrap().doc.layouts().into_iter().map(|layout| layout.name).collect();
    let jobs = json!({"path": text(&dir.join("a.pdf")), "layouts": layouts, "separateJobs": true});
    let why = print(&mut s, &jobs).unwrap_err();
    assert!(why.contains("`path` writes one file; use `separateJobs: false`"), "{why}");
    let summary = s.execute("file.printSummary", &jobs).unwrap_err().to_string();
    assert!(summary.contains("`path` writes one file"), "{summary}");
    let one = print(&mut s, &with(&jobs, &json!({"separateJobs": false}))).unwrap();
    assert_eq!(one["jobs"].as_array().unwrap().len(), 1);

    // The automation write root holds for it, as for every file.
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let roots = AutomationRoots::new(&[], &[&dir.join("out")]).unwrap().unwrap();
    confine(Some(&roots), || {
        let why = print(&mut s, &json!({"path": text(&dir.join("b.pdf"))})).unwrap_err();
        assert!(why.contains("outside the write root"), "{why}");
        print(&mut s, &json!({"path": text(&dir.join("out/b.pdf"))})).unwrap();
    });
    assert!(!dir.join("b.pdf").exists() && dir.join("out/b.pdf").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_printers_capability_is_known_or_has_a_reason() {
    assert_eq!(printers::capabilities(Some(true)), json!({"pdf": true}));
    assert_eq!(printers::capabilities(Some(false)), json!({"pdf": false}));
    let unknown = printers::capabilities(None);
    assert!(unknown["pdf"].is_null() && unknown["reason"].as_str().is_some_and(|reason| !reason.is_empty()));
    let mut s = Session::new();
    for params in [json!({}), json!({"printer": " "}), json!({"printer": 3}), json!({"printer": "NoSuchPrinter_Test"})] {
        assert!(s.execute("file.printerCapabilities", &params).is_err(), "{params}");
    }
}

/// The value of the summary line `key`, none without the line.
fn line(summary: &Value, key: &str) -> Option<String> {
    let groups = summary["groups"].as_array().unwrap().iter();
    let mut lines = groups.flat_map(|group| group["lines"].as_array().unwrap().clone());
    lines.find(|line| line["key"] == key).map(|line| line["value"].as_str().unwrap().to_owned())
}

#[test]
fn the_summary_says_where_the_pdf_goes() {
    let mut s = session();
    let compression = json!({"color": {"compression": "jpeg", "quality": "low", "downsample": "average", "ppi": 200},
        "gray": {"compression": "jpeg", "quality": "low", "downsample": "average", "ppi": 200}});
    let params = json!({"path": "a.pdf", "copies": 4, "scaling": "exact", "compression": compression});
    let file = s.execute("file.printSummary", &params).unwrap();
    assert_eq!(line(&file, "printer").as_deref(), Some("Save as PDF"));
    for key in ["copies", "collate", "duplex", "scaling", "media", "passThrough"] {
        assert_eq!(line(&file, key), None, "{key}");
    }
    assert_eq!(line(&file, "imageQuality").as_deref(), Some("Low"));
    assert_eq!(line(&file, "downsample").as_deref(), Some("Average to 200 ppi, above 300 ppi"));
    assert!(warned(&file, PRINTER_ONLY));

    let printed = s.execute("file.printSummary", &json!({"copies": 4, "passThrough": true, "compression": {"color": {"quality": "low"}}})).unwrap();
    assert_eq!(line(&printed, "copies").as_deref(), Some("4"));
    assert_eq!(line(&printed, "passThrough").as_deref(), Some("On (the printer decides colors)"));
    assert_eq!(line(&printed, "colorMode").as_deref(), Some("Printer decides"));
    assert_eq!(line(&printed, "imageQuality").as_deref(), Some("Custom"), "colour and grey differ");
    assert_eq!(line(&s.execute("file.printSummary", &json!({})).unwrap(), "imageQuality"), None);
}
