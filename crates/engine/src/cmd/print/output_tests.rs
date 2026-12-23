//! Where a job's PDF goes: `path`, `passThrough`, and what each of `file.print`'s keys does with them.

use serde_json::{Value, json};

use super::pdf_file::{ONE_FILE, PRINTER_KEYS, PRINTER_ONLY, PdfFile};
use super::run::print_with_backend;
use super::{pass_through, printers};
use crate::Session;
use crate::cmd::export::{PER_JOB_KEYS, PRINT_KEYS};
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
        row("compressImages", json!(true), Applied, Applied),
        row("compression", json!({"color": {"downsample": "bicubic", "ppi": 150}}), Applied, Applied),
        row("output", json!({"conversion": "destination", "destination": designcraft_color::cms::SRGB}), Refused, Applied),
        row("flatten", json!("high"), Applied, Applied),
        row("tagged", json!(true), Applied, Applied),
        row("copies", json!(3), Applied, Noted),
        row("collate", json!(false), Applied, Noted),
        row("duplex", json!("longEdge"), Applied, Noted),
        row("scaling", json!("exact"), Applied, Noted),
        row("colorMode", json!("cmyk"), Refused, Applied),
        row("textAsBlack", json!(true), Applied, Applied),
        row("colorManagement", json!({"handling": "app"}), Refused, Applied),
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
        row("nonPrinting", json!(true), Applied, Applied),
        row("printBlankPages", json!(false), Applied, Applied),
        row("guides", json!({"rulers": true, "baselineGrid": true}), Applied, Applied),
        row("inks", json!([{"ink": "Cyan", "print": false}]), Refused, Applied),
        row("allSpotsToProcess", json!(true), Refused, Applied),
        beside("flip", json!("horizontal"), Refused, Applied, json!({"colorMode": "gray"})),
        beside("negative", json!(true), Refused, Applied, json!({"colorMode": "gray"})),
        row("plateResolution", json!(300), Applied, Applied),
        row("separationsOutput", json!("proof"), Applied, Applied),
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
    ]
}

/// The job every row is added to. A fixed date: two exports would otherwise take the clock's second.
fn job() -> Value {
    json!({"created": 1_700_000_000})
}

#[test]
fn every_key_of_a_print_job_has_a_row() {
    let rows: Vec<&str> = table().iter().map(|row| row.key).collect();
    let keys: Vec<&str> = PRINT_KEYS.iter().chain(PER_JOB_KEYS).copied().collect();
    let missing: Vec<_> = keys.iter().filter(|key| !rows.contains(key)).collect();
    let gone: Vec<_> = rows.iter().filter(|key| !keys.contains(key)).collect();
    assert!(missing.is_empty() && gone.is_empty(), "keys without a row: {missing:?}; rows without a key: {gone:?}");
    // The keys the command refuses, or has no use for, are the ones the table says.
    let listed = |fate: fn(&Key) -> bool| -> Vec<&'static str> { table().iter().filter(|row| fate(row)).map(|row| row.key).collect() };
    let mut refused: Vec<&str> = pass_through::NEEDS_APP_PAGES.iter().filter_map(|(key, _)| key.split('.').next()).collect();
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
    assert_eq!(line(&file, "printer").as_deref(), Some("PDF File"));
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

/// Pages made into pictures or put on sheets lose the PDF standard, and the job and its summary say so in the same words.
#[test]
fn a_job_that_loses_its_standard_says_so() {
    let mut s = session();
    let dir = folder("standard");
    let path = dir.join("out.pdf");
    let mut told = |params: Value| {
        let of = |result: &Value| -> Vec<String> {
            let warnings: Vec<String> = serde_json::from_value(result["warnings"].clone()).unwrap();
            warnings.into_iter().filter(|warning| warning.contains("don't keep the PDF standard")).collect()
        };
        let job = of(&saved(&mut s, &params, &path).1);
        let summary = s.execute("file.printSummary", &with(&params, &json!({"path": text(&path)}))).unwrap();
        assert_eq!(of(&summary), job, "{params}");
        assert_eq!(of(&sent(&mut s, &params).unwrap().1), job, "{params}: to a printer");
        job.len()
    };
    let changes = [json!({"colorMode": "gray"}), json!({"asBitmap": true, "bitmapResolution": 72}), json!({"paper": {"size": "a5"}})];
    for (standard, losses) in [("none", 0), ("x4", 1), ("a2b", 1)] {
        assert_eq!(told(json!({"standard": standard})), 0, "{standard}");
        for change in &changes {
            assert_eq!(told(with(change, &json!({"standard": standard}))), losses, "{standard}: {change}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A file that is open, or that the document takes something from, is not written over, whatever its path is written as. Any
/// other file is.
#[test]
fn a_job_is_not_written_over_its_own_files() {
    let dir = folder("own-files");
    let file = |name: &str| dir.join(name);
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 20, 20, 255])).save(file("photo.png")).unwrap();
    std::fs::write(file("words.txt"), "Linked words").unwrap();
    std::fs::write(file("people.csv"), "name\nAda\n").unwrap();
    std::fs::write(file("other.pdf"), "old").unwrap();
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("file.saveAs", &json!({"path": text(&file("other.designcraft"))})).unwrap();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("file.place", &json!({"path": text(&file("photo.png")), "x": 72, "y": 72})).unwrap();
    s.execute("file.place", &json!({"path": text(&file("words.txt")), "link": true, "rect": [72, 200, 300, 300]})).unwrap();
    s.execute("data.source.select", &json!({"path": text(&file("people.csv"))})).unwrap();
    s.execute("file.saveAs", &json!({"path": text(&file("own.designcraft"))})).unwrap();

    let print = |s: &mut Session, path: &std::path::Path, dry: bool| {
        print_with_backend(s, &json!({"path": text(path), "dryRun": dry}), None, |_, _| panic!("a file is not submitted"))
    };
    std::fs::create_dir_all(file("sub")).unwrap();
    for (name, why) in [
        ("own.designcraft", "an open document"),
        ("other.designcraft", "an open document"),
        ("photo.png", "linked in the document"),
        ("words.txt", "linked in the document"),
        ("people.csv", "linked in the document"),
    ] {
        let mut paths = vec![file(name), dir.join("sub").join("..").join(name)];
        #[cfg(unix)]
        {
            let link = file(&format!("link to {name}"));
            std::os::unix::fs::symlink(file(name), &link).unwrap();
            paths.push(link);
        }
        let before = std::fs::read(file(name)).unwrap();
        for path in paths {
            for dry in [false, true] {
                let said = print(&mut s, &path, dry).unwrap_err().to_string();
                assert!(said.contains(why), "{}: {said}", path.display());
            }
        }
        assert!(std::fs::read(file(name)).unwrap() == before, "{name} is as it was");
    }
    print(&mut s, &file("other.pdf"), false).unwrap();
    assert!(std::fs::read(file("other.pdf")).unwrap().starts_with(b"%PDF-"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A saved job warns of the text its pages have no room for, as Export PDF does, and only of that on its own pages.
#[test]
fn a_saved_job_reports_overset_text() {
    let mut s = session();
    let long = "Words that do not fit. ".repeat(40);
    s.execute("frame.create", &json!({"spread": 1, "rect": [10, 10, 60, 30], "content": "text", "text": long})).unwrap();
    let exported = s.execute("file.exportPdf", &json!({"pages": "2"})).unwrap()["warnings"].clone();
    assert!(!exported.as_array().unwrap().is_empty());
    let dir = folder("overset");
    let path = dir.join("out.pdf");
    assert_eq!(saved(&mut s, &json!({"pages": "2"}), &path).1["warnings"], exported);
    assert_eq!(sent(&mut s, &json!({})).unwrap().1["warnings"], exported);
    assert_eq!(saved(&mut s, &json!({"pages": "1"}), &path).1["warnings"], json!([]));
    let _ = std::fs::remove_dir_all(dir);
}
