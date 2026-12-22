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

/// The keys a job runs with when it gives `given` over `stored`: what it gives wins, the stored
/// `colorMode` and `grayscale` are one choice, and a profile goes with the mode it was stored for.
fn over(stored: Keys, given: Keys) -> Keys {
    let stored_mode = model(stored).expect("only accepted settings are stored").0;
    let (mode, grayscale) = match (given.mode, given.grayscale) {
        (Some(_), _) | (None, Some(true)) => (given.mode, given.grayscale),
        (None, Some(false)) if stored_mode == "gray" => (Some("unchanged"), None),
        (None, _) => (Some(stored_mode), None),
    };
    let same_mode =
        model(Keys { mode, grayscale, standard: None, handling: None, profile: None, preserve_cmyk: None }).map(|m| m.0) == Some(stored_mode);
    let app = given.handling != Some("printer");
    Keys {
        mode,
        grayscale,
        standard: given.standard.or(stored.standard),
        handling: given.handling.or(stored.handling),
        profile: given.profile.or(stored.profile.filter(|_| app && same_mode)),
        preserve_cmyk: given.preserve_cmyk.or(stored.preserve_cmyk.filter(|_| app)),
    }
}

#[test]
fn a_jobs_own_keys_win_over_the_stored_ones() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let all = combinations(&[None], &[None, Some(SRGB), Some(GENERIC_CMYK)]);
    for &stored in &all {
        let set = s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored.json()}));
        assert_eq!(set.is_ok(), model(stored).is_some(), "stored exactly when it prints: {stored:?}");
        if set.is_err() {
            continue;
        }
        for &given in &all {
            let mut p = given.json();
            p["useDocumentSettings"] = json!(true);
            let p = effective_params(&s, "file.print", OutputKind::Print, &p).unwrap();
            assert_eq!(printed(&p), model(over(stored, given)), "{given:?} over {stored:?}");
        }
    }
}
