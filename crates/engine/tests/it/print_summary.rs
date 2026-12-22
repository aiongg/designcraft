//! `file.printSummary` describes the job `file.print` sends.

use designcraft_engine::Session;
use serde_json::{Value, json};

fn value(summary: &Value, group: &str, key: &str) -> String {
    let groups = summary["groups"].as_array().unwrap();
    let group = groups.iter().find(|g| g["id"] == group).unwrap_or_else(|| panic!("no group {group}: {summary}"));
    let line = group["lines"].as_array().unwrap().iter().find(|l| l["key"] == key).unwrap_or_else(|| panic!("no line {key}: {summary}"));
    line["value"].as_str().unwrap().to_owned()
}

/// The summary's printer, copies and page count are the dry run's for every range, sequence and layout choice, and what
/// one refuses the other refuses with the same words.
#[test]
fn the_summary_and_the_dry_run_agree() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 6, "facingPages": true})).unwrap();
    s.execute("layout.createAlternate", &json!({"name": "Wide", "width": 900, "height": 600})).unwrap();
    let pages =
        [json!({}), json!({"pages": "2-4"}), json!({"pages": [5, 1]}), json!({"layouts": ["Wide"]}), json!({"layouts": [], "separateJobs": true})];
    let mut refused = 0;
    for base in pages.into_iter().chain([json!({"pages": "99"}), json!({"layouts": ["Nope"]}), json!({"duplex": "sideways"})]) {
        for (spreads, sequence) in [(false, "all"), (false, "odd"), (false, "even"), (true, "all"), (true, "odd")] {
            let mut p = base.clone();
            for (key, v) in [("printer", json!("Office")), ("copies", json!(3)), ("spreads", json!(spreads)), ("sequence", json!(sequence))] {
                p[key] = v;
            }
            let summary = s.execute("file.printSummary", &p);
            p["dryRun"] = json!(true);
            match (summary, s.execute("file.print", &p)) {
                (Ok(summary), Ok(job)) => {
                    let count = value(&summary, "general", "pages");
                    assert_eq!(count.split(' ').next().unwrap(), job["pages"].to_string(), "{p}");
                    assert_eq!(value(&summary, "printer", "printer"), job["printer"].as_str().unwrap());
                    assert_eq!(value(&summary, "printer", "copies"), job["copies"].to_string());
                }
                (Err(summary), Err(job)) => {
                    refused += 1;
                    assert_eq!(summary.to_string(), job.to_string(), "{p}");
                }
                (summary, job) => panic!("{p}: the summary says {summary:?}, the job {job:?}"),
            }
        }
    }
    assert!(refused > 0);
}

/// The colour lines are the job's: the same mode, profile and refusals as the dry run, and its warnings.
#[test]
fn the_summary_names_the_colors_the_job_prints_in() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let press = designcraft_color::cms::GENERIC_CMYK;
    for (p, mode) in [
        (json!({"grayscale": true}), "Composite Gray"),
        (json!({"colorMode": "rgb"}), "Composite RGB"),
        (json!({"colorMode": "cmyk", "textAsBlack": true}), "Composite CMYK"),
        (json!({"colorMode": "cmyk", "colorManagement": {"profile": press}}), "Composite CMYK"),
    ] {
        let summary = s.execute("file.printSummary", &p).unwrap();
        let mut dry = p.clone();
        dry["dryRun"] = json!(true);
        let job = s.execute("file.print", &dry).unwrap();
        assert_eq!(value(&summary, "output", "colorMode"), mode);
        if let Some(profile) = job["colour"]["destination"].as_str() {
            assert_eq!(value(&summary, "colorManagement", "printerProfile"), profile, "{p}");
        }
        for warning in summary["warnings"].as_array().unwrap() {
            assert!(job["warnings"].as_array().unwrap().contains(warning), "{warning} of {p}");
        }
        assert!(!summary["warnings"].as_array().unwrap().is_empty(), "converting twice is warned of: {p}");
    }
    for refused in [json!({"colorMode": "cmyk", "standard": "a2b"}), json!({"colorManagement": {"profile": press}})] {
        let mut dry = refused.clone();
        dry["dryRun"] = json!(true);
        let (summary, job) = (s.execute("file.printSummary", &refused).unwrap_err(), s.execute("file.print", &dry).unwrap_err());
        assert_eq!(summary.to_string(), job.to_string());
    }
}

/// The marks and bleed lines say what the job draws: whose bleed and slug it is, and how far the bleed pushes the marks; the
/// warning about a missing bleed goes with a bleed of the job's own.
#[test]
fn the_summary_says_which_marks_bleed_and_slug_print() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"units": "points"})).unwrap();
    let read = |s: &mut Session, p: Value| s.execute("file.printSummary", &p).unwrap();
    let no_bleed = |summary: &Value| summary["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("no bleed"));
    let line = |summary: &Value, key: &str| value(summary, "marksAndBleed", key);

    let bare = read(&mut s, json!({"marks": {"crop": true}}));
    assert_eq!((line(&bare, "marks"), line(&bare, "bleed"), line(&bare, "slug")), ("Crop".into(), "Off".into(), "Not printed".into()));
    assert!(no_bleed(&bare));

    let own = read(&mut s, json!({"marks": {"crop": true, "registration": true, "offset": 6}, "bleed": [9, 3, 3, 3], "slug": true}));
    assert_eq!((line(&own, "marks"), line(&own, "bleed")), ("Crop, Registration".into(), "Own: 9 pt 3 pt 3 pt 3 pt".into()));
    assert!(line(&own, "slug").starts_with("Document:"));
    assert!(line(&own, "marksOffset").contains("raised to 9 pt"), "{}", line(&own, "marksOffset"));
    assert!(!no_bleed(&own));

    // A page that no PDF page can hold is refused, as the job is.
    s.execute("file.new", &json!({"width": 13_500, "height": 500})).unwrap();
    let wide = json!({"marks": {"crop": true, "offset": 720}});
    let refused = s.execute("file.printSummary", &wide).unwrap_err().to_string();
    assert!(refused.contains("larger than 200 in"), "{refused}");
    assert_eq!(refused, s.execute("file.print", &json!({"marks": wide["marks"], "dryRun": true})).unwrap_err().to_string());
}

/// The summary makes every check the job's PDF makes, in the same words, and names the flattener the job resolves to.
#[test]
fn the_summary_checks_what_the_pdf_checks() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    for (key, value, flattener) in [
        ("flatten", json!("nope"), None),
        ("flatten", json!(5), None),
        ("flatten", json!([]), None),
        ("flatten", json!({"lineArtPpi": "x"}), None),
        ("view", json!("nope"), None),
        ("pageLayout", json!("nope"), None),
        ("flatten", json!(false), Some("None")),
        ("flatten", json!("HIGH"), Some("High Resolution")),
        ("flatten", json!(150), Some("150 ppi")),
        ("flatten", json!(true), Some("300 ppi")),
    ] {
        let mut p = json!({});
        p[key] = value;
        let summary = s.execute("file.printSummary", &p);
        p["dryRun"] = json!(true);
        match (summary, s.execute("file.print", &p), flattener) {
            (Ok(summary), Ok(_), Some(name)) => assert_eq!(self::value(&summary, "output", "flatten"), name, "{p}"),
            (Err(summary), Err(job), None) => assert_eq!(summary.to_string(), job.to_string(), "{p}"),
            (summary, job, _) => panic!("{p}: the summary says {summary:?}, the job {job:?}"),
        }
    }
}

/// A value that is a name says so, so an interface leaves a printer called "None" alone.
#[test]
fn names_are_told_from_our_words() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let named = |s: &mut Session, p: Value| {
        let summary = s.execute("file.printSummary", &p).unwrap();
        let line = summary["groups"][0]["lines"][0].clone();
        (line["value"].as_str().unwrap().to_owned(), line["name"] == json!(true))
    };
    assert_eq!(named(&mut s, json!({"printer": "None"})), ("None".to_owned(), true));
    assert!(!named(&mut s, json!({})).1, "our words for no printer");
}
