use designcraft_color::cms::{ADOBE_RGB, GENERIC_CMYK, SRGB};
use designcraft_doc::OutputKind;
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK};
use serde_json::{Value, json};

use super::ColorPlan;
use crate::Session;
use crate::cmd::export::effective_params;

/// One choice of every colour key; `None` leaves the key out.
#[derive(Clone, Copy, Debug)]
struct Keys {
    mode: Option<&'static str>,
    grayscale: Option<bool>,
    standard: Option<&'static str>,
    handling: Option<&'static str>,
    profile: Option<&'static str>,
    preserve_cmyk: Option<bool>,
}

impl Keys {
    fn json(self) -> Value {
        let mut p = json!({
            "colorMode": self.mode, "grayscale": self.grayscale, "standard": self.standard,
            "colorManagement": {"handling": self.handling, "profile": self.profile, "preserveCmyk": self.preserve_cmyk},
        });
        let given = |v: &mut Value| v.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        given(&mut p["colorManagement"]);
        if p["colorManagement"] == json!({}) {
            p["colorManagement"] = Value::Null;
        }
        given(&mut p);
        p
    }
}

fn combinations(standards: &[Option<&'static str>], profiles: &[Option<&'static str>]) -> Vec<Keys> {
    let mut out = Vec::new();
    for mode in [None, Some("unchanged"), Some("gray"), Some("rgb"), Some("cmyk")] {
        for grayscale in [None, Some(false), Some(true)] {
            for &standard in standards {
                for handling in [None, Some("app"), Some("printer")] {
                    for &profile in profiles {
                        for preserve_cmyk in [None, Some(true)] {
                            out.push(Keys { mode, grayscale, standard, handling, profile, preserve_cmyk });
                        }
                    }
                }
            }
        }
    }
    out
}

type Printed = (&'static str, Option<(ColorConversion, &'static str)>);

/// What a job with exactly these keys prints, from a table of what is allowed; `None`: refused.
fn model(k: Keys) -> Option<Printed> {
    use ColorConversion::{Destination, PreserveNumbers};
    // (`colorMode`, `grayscale`) → the mode.
    let mode = match (k.mode, k.grayscale == Some(true)) {
        (None | Some("gray"), true) | (Some("gray"), false) => "gray",
        (None | Some("unchanged"), false) => "unchanged",
        (Some("rgb"), false) => "rgb",
        (Some("cmyk"), false) => "cmyk",
        _ => return None,
    };
    let refused_standard = [("cmyk", "a2b"), ("rgb", "x4"), ("rgb", "x1a")];
    if refused_standard.iter().any(|&(m, s)| m == mode && Some(s) == k.standard) {
        return None;
    }
    // mode, profile, preserve CMYK → what the PDF is converted into.
    let preserve = k.preserve_cmyk == Some(true);
    let printed = match (mode, k.profile, preserve) {
        ("unchanged" | "gray", None, _) => None,
        ("rgb", None | Some(SRGB), _) => Some((Destination, SRGB)),
        ("cmyk", None, false) => Some((Destination, DOCUMENT_CMYK)),
        ("cmyk", None, true) => Some((PreserveNumbers, DOCUMENT_CMYK)),
        ("cmyk", Some(GENERIC_CMYK), false) => Some((Destination, GENERIC_CMYK)),
        ("cmyk", Some(GENERIC_CMYK), true) => Some((PreserveNumbers, GENERIC_CMYK)),
        _ => return None,
    };
    // The printer's own conversion takes neither a profile nor a preserve choice.
    (k.handling != Some("printer") || (k.profile.is_none() && !preserve)).then_some((mode, printed))
}

fn printed(p: &Value) -> Option<Printed> {
    let plan = ColorPlan::parse("file.print", p).ok()?;
    let destination = |d: &str| [SRGB, DOCUMENT_CMYK, GENERIC_CMYK].into_iter().find(|k| *k == d).expect("a destination of the table");
    Some((plan.mode.id(), plan.output().map(|(conversion, d)| (conversion, destination(d)))))
}

#[test]
fn every_combination_prints_or_is_refused_as_the_table_says() {
    let standards = [None, Some("none"), Some("x4"), Some("x1a"), Some("a2b")];
    let profiles = [None, Some(SRGB), Some(ADOBE_RGB), Some(GENERIC_CMYK), Some("No Such Profile")];
    for k in combinations(&standards, &profiles) {
        assert_eq!(printed(&k.json()), model(k), "{k:?}");
    }
}

/// What the job `p` writes: its mode, and the conversion and destination in its `output`.
fn job(p: &Value) -> Option<(String, String, String)> {
    let plan = ColorPlan::parse("file.print", p).ok()?;
    let applied = plan.apply(p);
    let member = |key: &str| applied["output"][key].as_str().unwrap_or_default().to_owned();
    Some((plan.mode.id().to_owned(), member("conversion"), member("destination")))
}

/// What a job gives wins over what is stored for the same choice, however either says it: `colorMode`, `grayscale` or a
/// conversion in `output`. A booklet reads the same stored settings.
#[test]
fn a_jobs_own_keys_win_over_the_stored_ones() {
    let press = json!({"colorMode": "cmyk", "colorManagement": {"profile": GENERIC_CMYK, "preserveCmyk": true}});
    let old_gray = json!({"grayscale": true});
    let converted = json!({"output": {"conversion": "destination", "destination": GENERIC_CMYK}});
    let rgb = json!({"colorMode": "rgb"});
    let table = [
        (&press, json!({}), Some(("cmyk", "preserveNumbers", GENERIC_CMYK))),
        (&press, json!({"output": null}), Some(("cmyk", "preserveNumbers", GENERIC_CMYK))),
        (&press, json!({"grayscale": false}), Some(("cmyk", "preserveNumbers", GENERIC_CMYK))),
        (&press, json!({"colorMode": "rgb"}), Some(("rgb", "destination", SRGB))),
        (&press, json!({"colorMode": null}), Some(("unchanged", "", ""))),
        (&press, json!({"grayscale": true}), Some(("gray", "", ""))),
        (&press, json!({"colorManagement": {"handling": "printer"}}), Some(("cmyk", "destination", DOCUMENT_CMYK))),
        (&press, json!({"output": {"conversion": "destination", "destination": SRGB}}), Some(("unchanged", "destination", SRGB))),
        (&press, json!({"output": {"conversion": "none"}}), Some(("unchanged", "none", ""))),
        (&press, json!({"colorMode": "cmyk", "output": {"destination": SRGB}}), None),
        (&press, json!({"colorMode": "rgb", "grayscale": true}), None),
        (&press, json!({"colorManagement": {"profile": SRGB}}), None),
        (&old_gray, json!({}), Some(("gray", "", ""))),
        (&old_gray, json!({"grayscale": false}), Some(("unchanged", "", ""))),
        (&old_gray, json!({"colorMode": "cmyk"}), Some(("cmyk", "destination", DOCUMENT_CMYK))),
        (&converted, json!({}), Some(("unchanged", "destination", GENERIC_CMYK))),
        (&converted, json!({"colorMode": "rgb"}), Some(("rgb", "destination", SRGB))),
        (&converted, json!({"grayscale": true}), Some(("gray", "destination", GENERIC_CMYK))),
        (&rgb, json!({"output": {"conversion": "destination"}}), Some(("unchanged", "destination", ""))),
    ];
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4})).unwrap();
    for (stored, mut given, expected) in table {
        s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored})).unwrap();
        given["useDocumentSettings"] = json!(true);
        let p = effective_params(&s, "file.print", OutputKind::Print, &given).unwrap();
        let expected = expected.map(|(mode, conversion, destination)| (mode.to_owned(), conversion.to_owned(), destination.to_owned()));
        assert_eq!(job(&p), expected, "{given} over {stored}");
        let booklet = s.execute("file.bookletPlan", &json!({"useDocumentSettings": true, "print": true, "printer": "Office"}));
        assert!(booklet.is_ok(), "a booklet of {stored}: {booklet:?}");
    }
    let refusal = s.execute("file.bookletPlan", &json!({"print": true, "colorMode": "rgb"})).unwrap_err().to_string();
    assert!(refusal.contains("booklets"), "a mode given to the booklet itself: {refusal}");
}

/// `output` is checked as given, not as the mode rewrites it: what can't print can't be stored either.
#[test]
fn a_converting_mode_hides_no_bad_output() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    for (output, says) in [
        (json!("sRGB"), "bad `output`"),
        (json!({"destination": "No Such Profile"}), "No Such Profile"),
        (json!({"conversion": "sideways"}), "output.conversion"),
        (json!({"trapped": true}), "trapped"),
        (json!({"conversion": "destination"}), "`colorMode` `rgb`"),
    ] {
        let settings = json!({"colorMode": "rgb", "output": output});
        let stored = s.execute("document.outputSettings", &json!({"kind": "print", "settings": settings})).unwrap_err().to_string();
        let mut dry = settings.clone();
        dry["dryRun"] = json!(true);
        let printed = s.execute("file.print", &dry).unwrap_err().to_string();
        assert!(stored.contains(says) && printed.contains(says), "{settings}: {stored} / {printed}");
    }
}
