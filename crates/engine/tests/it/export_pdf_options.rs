//! `file.exportPdf`: which combinations are refused, which files are written, and protection.

use std::path::Path;
use std::sync::Arc;

use craft_pdf::cos::Document as Pdf;
use designcraft_engine::Session;
use serde_json::{Value, json};

fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false})).unwrap();
    s.execute("frame.create", &json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Options"})).unwrap();
    s
}

fn refusal(s: &mut Session, params: Value) -> String {
    match s.execute("file.exportPdf", &params) {
        Ok(_) => panic!("{params} is refused"),
        Err(e) => e.to_string(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn page_count(path: &Path) -> usize {
    designcraft_render::pdf_page_sizes(&std::fs::read(path).unwrap()).unwrap().len()
}

/// Every option `file.pdfOptions` says is refused for a combination is refused by the export, and
/// writes nothing; the same option is taken where the catalogue doesn't list it.
#[test]
fn the_catalogue_and_the_export_refuse_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.pdf");
    let mut s = session(1);
    let ask = |key: &str, value: &Value| match key {
        "createLayers" => json!({"createLayers": true}),
        "view" => json!({"view": "fitPage"}),
        "security" => json!({"security": {"openPassword": "open"}}),
        "security.screenReader" => json!({"security": {"screenReader": false}}),
        "output.profiles" => json!({"output": {"profiles": value}}),
        "simulateOverprint" => json!({"simulateOverprint": true}),
        key => panic!("no example for the refused option {key}"),
    };
    let mut refused = 0;
    for (standard, version) in
        [("none", "1.3"), ("none", "1.4"), ("none", "1.5"), ("none", "1.7"), ("x1a", "1.4"), ("x3", "1.4"), ("x4", "1.6"), ("a2b", "1.7")]
    {
        for tagged in [false, true] {
            let state = json!({"standard": standard, "compatibility": version, "tagged": tagged});
            let options = s.execute("file.pdfOptions", &state).unwrap();
            for rule in options["unavailable"].as_array().unwrap().iter().filter(|r| r["refused"] == true) {
                let mut params = ask(rule["key"].as_str().unwrap(), &rule["value"]);
                for (k, v) in state.as_object().unwrap() {
                    params[k] = v.clone();
                }
                params["path"] = json!(path);
                refusal(&mut s, params);
                refused += 1;
            }
        }
    }
    assert!(refused > 0);
    assert!(names(dir.path()).is_empty(), "a refused export writes nothing");
    let srgb = json!({"conversion": "destination", "destination": designcraft_color::cms::SRGB});
    let simulated = json!({"simulateOverprint": true, "output": srgb});
    for allowed in [simulated, json!({"createLayers": true}), json!({"view": "fitPage"}), json!({"security": {"openPassword": "open"}})] {
        assert!(s.execute("file.exportPdf", &allowed).is_ok(), "{allowed}");
    }
}

/// A reason that asks for a later PDF version can be followed: the standard takes one that lifts the
/// rule. Where it takes none, the reason names the standard.
#[test]
fn a_reason_asks_only_for_a_version_the_standard_takes() {
    let mut s = session(1);
    let mut options = |params: Value| s.execute("file.pdfOptions", &params).unwrap();
    let mut asked = 0;
    for standard in options(json!({}))["standards"].as_array().unwrap() {
        let versions = standard["compatibility"].as_array().unwrap();
        let mut rules = |version: &Value| {
            let listed = options(json!({"standard": standard["id"], "compatibility": version}));
            listed["unavailable"].as_array().unwrap().clone()
        };
        let latest: Vec<Value> = rules(versions.last().unwrap()).iter().map(|rule| rule["key"].clone()).collect();
        for rule in versions.iter().flat_map(rules) {
            let reason = rule["reason"].as_str().unwrap();
            if rule["value"].is_null() && reason.contains("or later") {
                asked += 1;
                // Without a standard the name is "PDF", which every reason has.
                let named = reason.contains(&format!("{} files", standard["name"].as_str().unwrap()));
                assert_eq!(latest.contains(&rule["key"]), named, "{}: {reason}", standard["id"]);
            }
        }
    }
    assert!(asked > 0);
}

/// Profile Inclusion Policy is listed as ruled out for exactly the standards whose export leaves it out with a warning,
/// and asking for no profiles, which those give, warns nowhere.
#[test]
fn the_profile_policy_is_ruled_out_where_the_export_leaves_it_out() {
    let mut s = session(1);
    let mut left_out = 0;
    for standard in ["none", "x1a", "x3", "x4", "a2b"] {
        let options = s.execute("file.pdfOptions", &json!({"standard": standard})).unwrap();
        let ruled_out = options["unavailable"].as_array().unwrap().iter().any(|r| r["key"] == "output.profiles" && r["value"].is_null());
        for (policy, warned) in [("all", ruled_out), ("none", false)] {
            let p = json!({"standard": standard, "output": {"profiles": policy}});
            let r = s.execute("file.exportPdf", &p).unwrap();
            assert_eq!(r["warnings"].to_string().contains("output.profiles"), warned, "{standard} {policy}: {}", r["warnings"]);
            let r = s.execute("file.pdfSummary", &p).unwrap();
            let lines = r["categories"].as_array().unwrap().iter().flat_map(|c| c["lines"].as_array().unwrap());
            let line = lines.into_iter().find(|l| l["label"] == "Profile Inclusion Policy").unwrap();
            assert_eq!(line["warning"].is_string(), warned, "{standard} {policy}: {line}");
        }
        left_out += usize::from(ruled_out);
    }
    assert!(left_out > 0);
}

#[test]
fn separate_files_hold_one_page_each_and_replace_nothing_unasked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Report.pdf");
    let mut s = session(12);
    // Two pages with one name.
    s.execute("layout.section", &json!({"page": 12, "startNumber": 1})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"path": path, "separateFiles": true})).unwrap();
    let files: Vec<&str> = r["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    assert_eq!(files.len(), 12);
    assert_eq!(names(dir.path()).len(), 12, "every page has a file of its own, also where names repeat");
    assert!(files.iter().all(|f| page_count(Path::new(f)) == 1));

    let before = std::fs::read(files[0]).unwrap();
    let again = json!({"path": path, "separateFiles": true, "pages": "1", "created": 0});
    // One page alone takes the name given, which is free.
    s.execute("file.exportPdf", &again).unwrap();
    assert!(path.exists());
    let many = json!({"path": path, "separateFiles": true, "created": 0});
    assert!(refusal(&mut s, many.clone()).contains("overwrite"));
    assert_eq!(std::fs::read(files[0]).unwrap(), before, "a refused export leaves the files");
    let mut asked = many;
    asked["overwrite"] = json!(true);
    s.execute("file.exportPdf", &asked).unwrap();
    assert_ne!(std::fs::read(files[0]).unwrap(), before);

    // A suffix is text, its carets too, and never a folder.
    let r = s.execute("file.exportPdf", &json!({"path": path, "separateFiles": true, "fileSuffix": "^S-", "pages": "1-2"})).unwrap();
    assert!(r["files"][0].as_str().unwrap().contains("^S-"));
    for suffix in [json!("../x"), json!("a\u{7}"), json!("x".repeat(41)), json!(3)] {
        refusal(&mut s, json!({"path": path, "separateFiles": true, "fileSuffix": suffix}));
    }
}

fn open(bytes: &[u8], password: Option<&str>) -> Option<Pdf> {
    Pdf::open_with_password(Arc::new(bytes.to_vec()), password).ok()
}

#[test]
fn passwords_open_the_file_and_stay_out_of_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret.pdf");
    let mut s = session(1);
    for version in ["1.6", "1.7"] {
        let security = json!({"openPassword": "open-1", "permissionsPassword": "owner-1", "printing": "low", "changes": "none", "copy": false});
        let r = s.execute("file.exportPdf", &json!({"path": path, "compatibility": version, "security": security})).unwrap();
        assert_eq!(r["encrypted"], json!(true));
        assert!(!r.to_string().contains("open-1") && !r.to_string().contains("owner-1"), "{r}");
        let bytes = std::fs::read(&path).unwrap();
        assert!(open(&bytes, None).is_none() && open(&bytes, Some("wrong")).is_none(), "{version}");
        assert!(open(&bytes, Some("owner-1")).is_some(), "{version}");
        let allowed = open(&bytes, Some("open-1")).unwrap().permissions().unwrap();
        assert!(allowed.print() && !allowed.print_high_quality() && !allowed.modify() && !allowed.copy(), "{version}: {allowed:?}");
        assert!(allowed.extract_for_accessibility(), "{version}: a screen reader still reads");
    }
    let journal = format!("{:?}", s.journal);
    assert!(!journal.contains("open-1") && !journal.contains("owner-1"), "the journal holds no password");

    let cases = [
        json!({"security": {"openPassword": "same", "permissionsPassword": "same"}}),
        json!({"security": {"openPassword": "p"}, "standard": "a2b"}),
        json!({"security": {"openPassword": "p"}, "compatibility": "1.5"}),
        json!({"security": {"openPassword": "p".repeat(40)}, "compatibility": "1.6"}),
        json!({"security": {"openPassword": "p".repeat(100_000)}}),
        json!({"security": {"openPassword": 31_337}}),
        json!({"security": {"password": "p"}}),
        json!({"security": "p"}),
        json!({"security": {"copy": false}, "permissions": {"copyContent": true}}),
    ];
    for params in cases {
        assert!(!refusal(&mut s, params).contains("31337"), "a refusal doesn't repeat a password");
    }
    let r = s.execute("file.exportPdf", &json!({"security": {"copy": false}})).unwrap();
    assert!(r["warnings"].to_string().contains("Permissions need a password"), "{r}");
    assert_eq!(r["encrypted"], json!(false));
}

/// A one-page PDF with an image that asks for interpolation, which PDF/X-4 doesn't allow.
fn interpolating_pdf() -> Vec<u8> {
    let content = "100 0 0 100 0 0 cm /I Do";
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for body in [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<</XObject<</I 5 0 R>>>>>>".to_owned(),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        "<</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/Interpolate true/Length 1>>\nstream\nA\nendstream"
            .to_owned(),
    ] {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f\r\n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    pdf
}

#[test]
fn a_file_that_misses_its_standard_is_written_only_when_that_is_wanted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.pdf");
    let mut s = session(1);
    let run = |s: &mut Session, choice: &str| {
        s.execute("file.exportPdf", &json!({"path": path, "standard": "x4", "separateFiles": true, "overwrite": true, "onStandardFailure": choice}))
    };
    // A file that meets the standard is written whatever is chosen.
    for choice in ["warn", "cancel", "ask"] {
        let r = run(&mut s, choice).unwrap();
        assert!(r.get("standardIssues").is_none() && r.get("needsDecision").is_none(), "{choice}: {r}");
        std::fs::remove_file(&path).unwrap();
    }

    let logo = designcraft_engine::cmd::base64_encode(&interpolating_pdf());
    s.execute("file.place", &json!({"base64": logo, "name": "logo.pdf", "x": 72, "y": 300})).unwrap();
    let names_it = |v: &Value| v.to_string().contains("interpolation");
    let asked = run(&mut s, "ask").unwrap();
    assert!(asked["needsDecision"] == json!(true) && names_it(&asked["standardIssues"]), "{asked}");
    let refused = run(&mut s, "cancel").unwrap_err().to_string();
    assert!(refused.contains("doesn't meet PDF/X-4") && refused.contains("interpolation"), "{refused}");
    assert!(!path.exists(), "neither writes the file");
    let warned = run(&mut s, "warn").unwrap();
    assert!(names_it(&warned["standardIssues"]) && names_it(&warned["warnings"]), "{warned}");
    assert!(path.exists());
}

/// A job runs the same command: every file, and its refusals.
#[test]
fn a_background_export_writes_separate_files_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("job.pdf");
    let mut s = session(3);
    let mut job = |mut params: Value| {
        params["path"] = json!(path);
        params["background"] = json!(true);
        let id = s.execute("file.exportPdf", &params).unwrap()["job"].clone();
        s.wait_for_exports();
        s.execute("file.export.job", &json!({"id": id})).unwrap()
    };
    let done = job(json!({"separateFiles": true}));
    assert_eq!(done["state"], json!("done"), "{done}");
    assert_eq!(names(dir.path()), ["job_1.pdf", "job_2.pdf", "job_3.pdf"]);
    let refused = job(json!({"separateFiles": true}));
    assert!(refused["state"] == json!("failed") && refused["error"].to_string().contains("overwrite"), "{refused}");
    // The window names the files it asked about: one that is missing from its list is not replaced.
    let file = |n: usize| dir.path().join(format!("job_{n}.pdf"));
    let some = job(json!({"separateFiles": true, "overwrite": [file(1), file(2)]}));
    assert!(some["state"] == json!("failed") && some["error"].to_string().contains("job_3.pdf"), "{some}");
    let all = job(json!({"separateFiles": true, "overwrite": [file(1), file(2), file(3)]}));
    assert_eq!(all["state"], json!("done"), "{all}");
}

/// The journal keeps a mark in the place of a password: running a protected export again asks for it, rather than
/// writing the file open.
#[test]
fn a_recorded_protected_export_does_not_run_without_its_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.pdf");
    let mut s = session(1);
    s.execute("file.exportPdf", &json!({"path": path, "security": {"openPassword": "open-1"}})).unwrap();
    std::fs::remove_file(&path).unwrap();
    let (command, params) = s.journal.iter().rev().find(|(id, _)| id == "file.exportPdf").cloned().unwrap();
    let e = s.execute(&command, &params).unwrap_err().to_string();
    assert!(e.contains("security.openPassword") && e.contains("give it again"), "{e}");
    assert!(!path.exists());
}

#[test]
fn a_page_over_the_pdf_limit_is_refused_or_cut() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.pdf");
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 15_000, "height": 800, "pages": 1, "facingPages": false, "margins": 0})).unwrap();
    let e = refusal(&mut s, json!({"path": path}));
    assert!(e.contains("200 x 200 in"), "{e}");
    assert!(!path.exists());
    let r = s.execute("file.exportPdf", &json!({"path": path, "oversized": "crop", "marks": true})).unwrap();
    assert!(r["warnings"].to_string().contains("cropped"), "{r}");
    let (width, height) = designcraft_render::pdf_page_sizes(&std::fs::read(&path).unwrap()).unwrap()[0];
    assert!((width - designcraft_pdf::MAX_PAGE_SIDE).abs() < 0.01 && height < width, "{width} x {height}");
}

#[test]
fn a_dry_run_reports_what_an_export_would_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dry.pdf");
    let mut s = session(3);
    let r = s.execute("file.exportPdf", &json!({"path": path, "separateFiles": true, "dryRun": true})).unwrap();
    assert_eq!(r["pages"], json!(3));
    assert!(names(dir.path()).is_empty());
}

/// A name that only the page number makes too long is refused with the others still unwritten; the same path is taken
/// for one file.
#[test]
fn separate_files_with_names_too_long_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{}.pdf", "n".repeat(250)));
    let mut s = session(2);
    let mut p = json!({"path": path, "separateFiles": true, "fileSuffix": "-page"});
    assert!(refusal(&mut s, p.clone()).contains("too long"));
    assert!(names(dir.path()).is_empty());
    p["separateFiles"] = json!(false);
    s.execute("file.exportPdf", &p).unwrap();
    assert_eq!(names(dir.path()).len(), 1);
}

/// A password in the wrong place never gives an open file, also through the commands that take the options of
/// file.exportPdf in an object of their own. A refusal quotes no value.
#[test]
fn a_misplaced_password_never_gives_an_open_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("open.pdf");
    let mut s = session(1);
    let secret = json!("hunter2");
    let misplaced = [
        json!({"openPassword": secret}),
        json!({"password": secret}),
        json!({"Security": {"openPassword": secret}}),
        json!({"marks": {"crop": true, "openPassword": secret}}),
        json!({"compression": {"color": {"password": secret}}}),
        json!({"bleed": {"openPassword": secret}}),
        json!({"pages": [{"openPassword": secret}]}),
        json!({"security": {"password": secret}}),
        json!({"security": "hunter2"}),
    ];
    for options in misplaced {
        let folder = dir.path().join("package");
        let mut export = options.clone();
        export["path"] = json!(path);
        let commands = [
            ("file.exportPdf", export),
            ("file.export", json!({"format": "pdf", "path": path, "options": options})),
            ("file.package", json!({"dir": folder, "pdf": options})),
            ("file.pdfSummary", options.clone()),
            ("document.outputSettings", json!({"kind": "pdfExport", "settings": options})),
        ];
        for (id, params) in commands {
            let e = match s.execute(id, &params) {
                Ok(r) => panic!("{id} takes {params}: {r}"),
                Err(e) => e.to_string(),
            };
            assert!(!e.contains("hunter2"), "{id}: {e}");
        }
        assert!(!path.exists() && !folder.exists(), "{options}");
    }
    let empty = s.execute("file.exportPdf", &json!({"security": {"openPassword": ""}})).unwrap();
    assert!(empty["encrypted"] == false && empty["warnings"].to_string().contains("isn't protected"), "{empty}");
}

/// A value of the wrong type is refused by its key, not passed over or quoted.
#[test]
fn a_value_of_the_wrong_type_is_refused_by_its_key() {
    let mut s = session(1);
    let texts = ["path", "title", "author", "standard", "compatibility", "view", "pageLayout", "fileSuffix", "layers"];
    let flags = [
        "spreads",
        "bleed",
        "tagged",
        "media",
        "compressImages",
        "fullScreen",
        "bookmarksPanel",
        "thumbnails",
        "createLayers",
        "ignoreSpreadOverrides",
        "spotOverlapsToProcess",
        "simulateOverprint",
    ];
    let wrong = texts.map(|k| (k, json!(4711))).into_iter().chain(flags.map(|k| (k, json!("s3cret"))));
    let inside = [("marks", json!("s3cret")), ("marks", json!({"weight": "s3cret"})), ("marks", json!({"corner": true}))];
    let numbers = [("advanceSeconds", json!("s3cret")), ("fontSubsetPercent", json!("s3cret")), ("created", json!("s3cret"))];
    let objects = [("compression", json!({"color": {"ppi": "s3cret"}})), ("output", json!({"conversion": "s3cret"})), ("output", json!("s3cret"))];
    for (key, value) in wrong.chain(inside).chain(numbers).chain(objects) {
        let e = refusal(&mut s, json!({key: value}));
        assert!(e.contains(key) && !e.contains("s3cret") && !e.contains("4711"), "{key}: {e}");
    }
}

/// A link on the page is an action and an annotation inside the bleed box, which no PDF/X file may have: it is left out
/// with a warning, and the checker finds one in a file from elsewhere.
#[test]
fn a_pdfx_file_has_no_links_and_says_so() {
    // PDF/X-1a takes the working CMYK space's profile only as ICC v2, which other tests' spaces aren't.
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut s = session(1);
    let id = s.execute("frame.create", &json!({"rect": [72, 300, 200, 400]})).unwrap()["id"].clone();
    s.execute("hyperlink.create", &json!({"url": "https://example.com/", "ids": [id]})).unwrap();
    let mut export = |standard: &str| {
        let r = s.execute("file.exportPdf", &json!({"standard": standard, "compatibility": "1.4"})).unwrap();
        let pdf = designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap());
        (pdf.windows(7).any(|w| w == b"/Annots"), r["warnings"].to_string().contains("link(s) were left out"), pdf)
    };
    for standard in ["x4", "x1a", "x3"] {
        let (linked, said, _) = export(standard);
        assert_eq!((linked, said), (false, true), "{standard}");
    }
    let (linked, said, pdf) = export("none");
    assert_eq!((linked, said), (true, false));
    for check in [designcraft_pdf::check_pdfx4, designcraft_pdf::check_pdfx1a, designcraft_pdf::check_pdfx3] {
        let issues = check(&pdf);
        assert!(issues.iter().any(|i| i.contains("annotation")) && issues.iter().any(|i| i.contains("actions")), "{issues:?}");
    }
}

/// A PDF/A file is written only when it meets the standard, whatever is chosen for a miss: the error says what is wrong and
/// which file is at fault.
#[test]
fn a_pdfa_file_that_misses_the_standard_is_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    let mut s = session(1);
    let logo = designcraft_engine::cmd::base64_encode(&interpolating_pdf());
    s.execute("file.place", &json!({"base64": logo, "name": "logo.pdf", "x": 72, "y": 300})).unwrap();
    for choice in ["warn", "cancel", "ask"] {
        let e = refusal(&mut s, json!({"path": path, "standard": "a2b", "onStandardFailure": choice}));
        assert!(e.contains("doesn't meet PDF/A-2b") && e.contains("logo.pdf"), "{choice}: {e}");
    }
    assert!(!path.exists());
}

/// Files 1 and 2 are on disk when page 3 can't be exported: the message names them.
#[test]
fn a_failure_after_some_separate_files_says_what_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(3);
    let mut newer = interpolating_pdf();
    newer[5..8].copy_from_slice(b"2.0");
    let newer = designcraft_engine::cmd::base64_encode(&newer);
    s.execute("file.place", &json!({"base64": newer, "name": "logo.pdf", "spread": 2, "x": 72, "y": 300})).unwrap();
    let e = refusal(&mut s, json!({"path": dir.path().join("a.pdf"), "separateFiles": true, "compatibility": "1.6"}));
    assert!(e.contains("logo.pdf"), "{e}");
    let there = names(dir.path());
    assert_eq!(there.len(), 2, "{there:?}");
    assert!(e.contains("2 file(s)") && there.iter().all(|name| e.contains(name)), "{e}");
}

/// A layout whose spreads are all hidden is left out of a batch, with a word; the others are exported.
#[test]
fn a_hidden_layout_does_not_stop_a_batch() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(1);
    s.execute("layout.createAlternate", &json!({"name": "Tablet H", "width": 400, "height": 300})).unwrap();
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    let last = doc.spreads.len() - 1;
    Arc::make_mut(&mut doc.spreads[last]).hidden = true;
    let version = json!({"name": "PDF Screen", "format": "pdf"});
    let r = s.execute("file.exportBatch", &json!({"job": {"versions": [version]}, "dir": dir.path()}));
    let r = r.unwrap_or_else(|e| panic!("{e}; written so far: {:?}", names(dir.path())));
    assert_eq!(r["files"].as_array().unwrap().len(), 1, "{r}");
    assert!(r["warnings"].to_string().contains("hidden"), "{r}");
}

/// A thumbnail shows the page as it opens: a layer that starts hidden isn't in it.
#[test]
fn a_thumbnail_does_not_show_a_layer_that_starts_hidden() {
    let mut s = session(1);
    s.execute("layer.new", &json!({"name": "Notes"})).unwrap();
    let id = s.execute("frame.create", &json!({"rect": [100, 300, 500, 700]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    doc.layers.iter_mut().find(|l| l.name == "Notes").unwrap().visible = false;
    let mut thumbnail = |layers: &str| {
        let r = s.execute("file.exportPdf", &json!({"thumbnails": true, "createLayers": true, "layers": layers})).unwrap();
        let pdf = open(&designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap()), None).unwrap();
        let found = pdf.scan_objects().find_map(|(_, o)| o.as_dict().and_then(|d| d.reference(b"Thumb")));
        let image = pdf.get(found.expect("a thumbnail"));
        let craft_pdf::cos::Object::Stream(image) = &*image else { panic!("no picture") };
        image.decoded().unwrap()
    };
    assert_eq!(thumbnail("all"), thumbnail("visible"));
}

/// What flattening takes off its layer no longer switches with it: the result says so once, in both blend spaces, and only
/// of a file with the document's layers. In RGB, a picture that shows a single layer is still on it.
#[test]
fn flattened_layers_are_named_in_both_blend_spaces() {
    let warnings = |blend: &str, layered: bool, across: bool| {
        let mut s = session(1);
        s.execute("edit.transparencyBlendSpace", &json!({"space": blend})).unwrap();
        let mut frame = |rect: [i32; 4], new_layer: bool| {
            if new_layer {
                s.execute("layer.new", &json!({"name": "Glass"})).unwrap();
            }
            let id = s.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].clone();
            s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
            id
        };
        frame([100, 300, 300, 500], false);
        let glass = frame([200, 400, 400, 600], across);
        if !across {
            // The file has a second layer all the same, away from what is flattened.
            frame([450, 650, 500, 700], true);
        }
        s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
        let r = s.execute("file.exportPdf", &json!({"createLayers": layered, "layers": "visible", "flatten": "high"})).unwrap();
        assert_eq!(r["flattening"]["spreads"][0]["flattened"], true, "{r}");
        r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("no longer switch")).count()
    };
    for blend in ["cmyk", "rgb"] {
        assert_eq!(warnings(blend, true, true), 1, "{blend}: across two layers");
        assert_eq!(warnings(blend, false, true), 0, "{blend}: a file without layers");
    }
    assert_eq!(warnings("rgb", true, false), 0, "a picture of one layer");
}

/// The limit of a PDF page holds for every command that writes one.
#[test]
fn a_batch_refuses_a_page_over_the_limit_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 15_000, "height": 800, "pages": 1, "facingPages": false, "margins": 0})).unwrap();
    let version = json!({"name": "PDF Screen", "format": "pdf"});
    let r = s.execute("file.exportBatch", &json!({"job": {"versions": [version]}, "dir": dir.path()}));
    assert!(r.is_err_and(|e| e.to_string().contains("200 x 200 in")));
}

/// A job of separate files says which of them failed. A PDF/X-1a file is refused by its flattener or the placed PDF check.
#[test]
fn a_job_of_separate_files_names_the_page_that_failed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(3);
    let mut newer = interpolating_pdf();
    newer[5..8].copy_from_slice(b"2.0");
    let newer = designcraft_engine::cmd::base64_encode(&newer);
    s.execute("file.place", &json!({"base64": newer, "name": "logo.pdf", "spread": 2, "x": 72, "y": 300})).unwrap();
    let params = json!({"path": dir.path().join("a.pdf"), "separateFiles": true, "compatibility": "1.6", "background": true});
    let id = s.execute("file.exportPdf", &params).unwrap()["job"].clone();
    s.wait_for_exports();
    let job = s.execute("file.export.job", &json!({"id": id})).unwrap();
    assert!(names(dir.path()).is_empty(), "a job leaves no part of itself");
    assert_eq!(job["failedPage"], json!(3), "{job}");
}

/// Only an open password: nothing opens the file without it, and two exports share no key material.
#[test]
fn an_open_password_alone_leaves_no_way_in() {
    let mut s = session(1);
    for version in ["1.6", "1.7"] {
        let mut export = || {
            let r = s.execute("file.exportPdf", &json!({"compatibility": version, "created": 0, "security": {"openPassword": "open-1"}})).unwrap();
            designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap())
        };
        let (a, b) = (export(), export());
        for password in [None, Some(""), Some(" "), Some("open-2")] {
            assert!(open(&a, password).is_none(), "{version}: {password:?}");
        }
        assert!(open(&a, Some("open-1")).is_some());
        // PDF 1.6 encryption has no salts: its key comes from the password and the file's identifier.
        if version == "1.7" {
            assert_ne!(a, b, "fresh salts and keys");
        }
    }
}

/// What the last pass adds keeps to the standard as well: no RGB thumbnails in a CMYK file, and a page cut to the limit
/// has a thumbnail of what is left.
#[test]
fn thumbnails_follow_the_standard_and_the_cut() {
    // PDF/X-1a takes the working CMYK space's profile only as ICC v2, which other tests' spaces aren't.
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut s = session(1);
    for standard in ["x1a", "x3"] {
        let r = s.execute("file.exportPdf", &json!({"standard": standard, "thumbnails": true})).unwrap();
        let pdf = designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap());
        assert!(!pdf.windows(6).any(|w| w == b"/Thumb") && r["warnings"].to_string().contains("thumbnails were left out"), "{standard}: {r}");
    }
    // A spread four times as wide as high, of which the first 14 400 of 20 000 points are left.
    s.execute("file.new", &json!({"width": 10_000, "height": 5_000, "pages": 3, "facingPages": true, "margins": 0})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"thumbnails": true, "oversized": "crop", "spreads": true, "pages": "2-3"})).unwrap();
    let pdf = open(&designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap()), None).unwrap();
    let found = pdf.scan_objects().find_map(|(_, o)| o.as_dict().and_then(|d| d.reference(b"Thumb"))).expect("a thumbnail");
    let image = pdf.dict(&craft_pdf::cos::Object::Ref(found)).unwrap();
    let (width, height) = (image.int(b"Width").unwrap(), image.int(b"Height").unwrap());
    assert!(width < height * 7 / 2 && width > height * 2, "{width} x {height}");
}

/// Layers and non-printing objects reach the file only as asked; a flattened picture can't hide a layer.
#[test]
fn layer_choices_reach_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layers.pdf");
    let mut s = session(1);
    s.execute("layer.new", &json!({"name": "Notes"})).unwrap();
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    doc.layers.iter_mut().find(|l| l.name == "Notes").unwrap().visible = false;
    let has_notes = |s: &mut Session, layers: &str| {
        s.execute("file.exportPdf", &json!({"path": path, "createLayers": true, "layers": layers})).unwrap();
        std::fs::read(&path).unwrap().windows(5).any(|w| w == b"Notes")
    };
    assert!(has_notes(&mut s, "all"));
    assert!(!has_notes(&mut s, "visible"));
    let all = json!({"createLayers": true, "layers": "all"});
    let with = |key: &str, value: Value| {
        let mut p = all.clone();
        p[key] = value;
        p
    };
    refusal(&mut s, with("flatten", json!("high")));
    // A spread with flattener settings of its own is flattened without a preset.
    s.execute("layout.pages.insert", &json!({"count": 1})).unwrap();
    s.execute("layout.spreadFlattening", &json!({"spreads": [1], "mode": "custom", "settings": {"gradientPpi": 100}})).unwrap();
    assert!(refusal(&mut s, all.clone()).contains("ignoreSpreadOverrides"));
    for p in [with("ignoreSpreadOverrides", json!(true)), with("pages", json!("1"))] {
        assert!(s.execute("file.exportPdf", &p).is_ok(), "{p}");
    }
}

/// The flattener's report on separate files is one report: every spread, the counts of all files together, and once what
/// they all note.
#[test]
fn separate_files_have_one_flattening_report() {
    // An export that blends in RGB makes pictures and notes that the other settings have no effect, for each of the two
    // files that are flattened.
    for (blend, regions, noted) in [("cmyk", "regionsVector", false), ("rgb", "regionsRaster", true)] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(3);
        s.execute("edit.transparencyBlendSpace", &json!({"space": blend})).unwrap();
        for si in [0, 2] {
            let rect = json!({"spread": {"kind": "doc", "index": si}, "rect": [20, 20, 60, 60], "content": "unassigned"});
            let id = s.execute("frame.create", &rect).unwrap()["id"].clone();
            s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
            s.execute("object.opacity", &json!({"ids": [id], "opacity": 0.5})).unwrap();
        }
        s.execute("layout.spreadFlattening", &json!({"spreads": [2], "mode": "custom", "settings": {"gradientPpi": 100}})).unwrap();
        // At 144 ppi a point is two pixels, so the whole pixels of the files add up to those of the one file.
        let flatten = json!({"outlineText": true, "gradientPpi": 144});
        let mut p = json!({"compatibility": "1.3", "flatten": flatten, "ignoreSpreadOverrides": true});
        let one = s.execute("file.exportPdf", &p).unwrap()["flattening"].clone();
        p["separateFiles"] = json!(true);
        p["path"] = json!(dir.path().join("a.pdf"));
        let r = s.execute("file.exportPdf", &p).unwrap();
        assert_eq!(r["files"].as_array().unwrap().len(), 3);
        assert!(one["totals"][regions].as_u64().unwrap() > 0 && one["ignoredOverrides"] == 1, "{blend}: {one}");
        assert_eq!(one["note"].is_string(), noted, "{blend}: {one}");
        assert_eq!(r["flattening"], one, "{blend}");
        for file in r["files"].as_array().unwrap() {
            let pdf = std::fs::read(file.as_str().unwrap()).unwrap();
            assert!(pdf.starts_with(b"%PDF-1.3") && !designcraft_pdf::has_transparency(&pdf), "{blend}: {file}");
        }
    }
}

/// The range counts every page; the pages on hidden spreads then go, and the others keep their names.
#[test]
fn hidden_spreads_stay_out_unless_asked_for() {
    let mut s = session(6);
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    Arc::make_mut(&mut doc.spreads[2]).hidden = true;
    for (pages, include, count) in [("all", false, 5), ("all", true, 6), ("2-4", false, 2), ("2-4", true, 3)] {
        let r = s.execute("file.exportPdf", &json!({"pages": pages, "includeHiddenSpreads": include})).unwrap();
        assert_eq!(r["pages"], json!(count), "{pages} {include}");
        assert_eq!(r.get("skippedHidden").is_some(), !include, "{r}");
    }
    assert!(refusal(&mut s, json!({"pages": "3"})).contains("hidden spread"));

    let dir = tempfile::tempdir().unwrap();
    s.execute("file.exportPdf", &json!({"path": dir.path().join("a.pdf"), "separateFiles": true})).unwrap();
    assert_eq!(names(dir.path()), ["a_1.pdf", "a_2.pdf", "a_4.pdf", "a_5.pdf", "a_6.pdf"]);
}

#[test]
fn the_summary_says_every_setting_and_warns_of_what_an_export_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("summary.txt");
    let mut s = session(1);
    let refused = json!({"compatibility": "1.4", "createLayers": true, "marks": true, "security": {"openPassword": "secret-1"}});
    refusal(&mut s, refused.clone());
    let mut params = refused;
    params["path"] = json!(path);
    let r = s.execute("file.pdfSummary", &params).unwrap();
    let lines: Vec<&Value> = r["categories"].as_array().unwrap().iter().flat_map(|c| c["lines"].as_array().unwrap()).collect();
    let line = |label: &str| *lines.iter().find(|l| l["label"] == label).unwrap_or_else(|| panic!("no line {label}"));
    assert!(!line("Create PDF Layers")["warning"].is_null() && !line("Open password")["warning"].is_null());
    assert_eq!(line("Crop Marks")["changed"], json!(true));
    assert_eq!(line("Bookmarks")["changed"], json!(false));
    assert!(!r.to_string().contains("secret-1"), "{r}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), r["text"].as_str().unwrap());
    assert_eq!(s.execute("file.pdfSummary", &json!({})).unwrap()["warnings"], json!(0));
    // PDF 1.3 has no transparency, whatever is chosen.
    for (version, preset) in [("1.3", "High Resolution"), ("1.7", "None")] {
        let r = s.execute("file.pdfSummary", &json!({"compatibility": version, "flatten": false})).unwrap();
        assert!(r["text"].as_str().unwrap().contains(&format!("Transparency Flattener: {preset}")), "{r}");
    }
}

/// A failed job names what stopped it: here a placed PDF too new for the file.
#[test]
fn a_failed_job_names_what_stopped_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(1);
    let mut newer = interpolating_pdf();
    newer[5..8].copy_from_slice(b"2.0");
    let newer = designcraft_engine::cmd::base64_encode(&newer);
    s.execute("file.place", &json!({"base64": newer, "name": "logo.pdf", "x": 72, "y": 300})).unwrap();
    let id = s.execute("file.exportPdf", &json!({"path": dir.path().join("a.pdf"), "standard": "x4", "background": true})).unwrap()["job"].clone();
    s.wait_for_exports();
    let job = s.execute("file.export.job", &json!({"id": id})).unwrap();
    assert_eq!((&job["state"], &job["failedItem"]), (&json!("failed"), &json!("logo.pdf")), "{job}");
    assert!(job["hints"].to_string().contains("images"), "{job}");
}

/// `file.package` refuses PDF options that leave no page before it writes a folder.
#[test]
fn a_package_whose_pdf_has_no_page_left_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(2);
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    Arc::make_mut(&mut doc.spreads[1]).hidden = true;
    let target = dir.path().join("package");
    let e = s.execute("file.package", &json!({"dir": target, "pdf": {"pages": "2"}})).unwrap_err().to_string();
    assert!(e.contains("hidden spread"), "{e}");
    assert!(names(dir.path()).is_empty());
}

/// Every command that writes a PDF refuses Simulate Overprint without an sRGB output and writes nothing, takes `false`, and
/// refuses a value of another type by its key. The Summary and Check Before Export say so too.
#[test]
fn simulate_overprint_is_refused_wherever_a_pdf_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(1);
    let chapter = dir.path().join("chapter.designcraft");
    s.execute("book.new", &json!({"path": dir.path().join("book.dcbook")})).unwrap();
    s.execute("file.saveAs", &json!({"path": chapter})).unwrap();
    s.execute("book.add", &json!({"path": chapter})).unwrap();
    let before = names(dir.path());
    let (pdf, package) = (dir.path().join("out.pdf"), dir.path().join("package"));
    let calls = |value: Value| {
        let options = json!({"simulateOverprint": value});
        [
            ("file.exportPdf", json!({"path": pdf, "simulateOverprint": value})),
            ("file.export", json!({"format": "pdf", "path": pdf, "options": options})),
            ("book.exportPdf", json!({"path": pdf, "simulateOverprint": value})),
            ("file.package", json!({"dir": package, "pdf": options})),
        ]
    };
    for (value, says) in [(json!(true), "sRGB"), (json!("yes"), "true or false")] {
        for (id, p) in calls(value) {
            let e = s.execute(id, &p).expect_err(id).to_string();
            assert!(e.contains("simulateOverprint") && e.contains(says), "{id} {p}: {e}");
            assert_eq!(names(dir.path()), before, "{id} {p}");
        }
    }
    let on = json!({"simulateOverprint": true});
    assert_eq!(s.execute("file.pdfSummary", &on).unwrap()["warnings"], 1);
    assert_eq!(s.execute("file.exportCheck", &on).unwrap()["ready"], false);
    for (id, p) in calls(json!(false)) {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    }
}

#[test]
fn an_estimate_says_that_the_file_misses_its_standard() {
    let mut s = session(1);
    let logo = designcraft_engine::cmd::base64_encode(&interpolating_pdf());
    s.execute("file.place", &json!({"base64": logo, "name": "logo.pdf", "x": 72, "y": 300})).unwrap();
    for (standard, choice) in [("x4", "cancel"), ("a2b", "warn")] {
        let p = json!({"standard": standard, "onStandardFailure": choice});
        assert!(s.execute("file.exportPdf", &p).is_err());
        let r = s.execute("file.exportCheck", &json!({"standard": standard, "onStandardFailure": choice, "estimate": true})).unwrap();
        assert_eq!(r["ready"], false, "{standard}: {r}");
    }
    // Asked to warn, it warns, and without an estimate the check says that it can't know.
    let r = s.execute("file.exportCheck", &json!({"standard": "x4", "estimate": true})).unwrap();
    let about = |r: &Value, severity: &str| r["items"].as_array().unwrap().iter().any(|i| i["id"] == "standard.issues" && i["severity"] == severity);
    assert!(r["ready"] == true && about(&r, "warning"), "{r}");
    let r = s.execute("file.exportCheck", &json!({"standard": "x4"})).unwrap();
    assert!(r["ready"] == true && about(&r, "info") && !about(&r, "warning"), "{r}");
}
