//! Printed proofs through `file.print`.

use craft_cms::Builtin;
use designcraft_color::cms::{self, ProofSetup, ProofTarget};
use serde_json::{Value, json};

use super::super::super::run::print_with;
use super::super::ColorPlan;
use crate::Session;
use crate::cmd::export::effective_params;
use crate::colormgmt::lock_settings;

const PRESS: &str = "Printed Proof Test Press";
/// Page size in points.
const PAGE: (u32, u32) = (180, 60);
/// The middle of the squares filled with 100% cyan, 100% black and an RGB red, and bare paper.
const CYAN: usize = 20;
const BLACK: usize = 60;
const RED: usize = 100;
const PAPER: usize = 150;

/// A page with a square around each point, and a press that isn't the document's.
fn session() -> Session {
    cms::register_icc(&Builtin::CoatedCmyk.profile().to_bytes(), Some(PRESS.into())).unwrap();
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": PAGE.0, "height": PAGE.1, "pages": 1, "facingPages": false})).unwrap();
    s.execute("swatch.create", &json!({"name": "C", "color": {"c": 100, "m": 0, "y": 0, "k": 0}})).unwrap();
    s.execute("swatch.create", &json!({"name": "K", "color": {"c": 0, "m": 0, "y": 0, "k": 100}})).unwrap();
    s.execute("swatch.create", &json!({"name": "R", "color": [200, 40, 30]})).unwrap();
    for (x, name) in [(CYAN, "C"), (BLACK, "K"), (RED, "R")] {
        let id = s.execute("frame.create", &json!({"rect": [x - 15, 15, x + 15, 45]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"swatch": name, "ids": [id]})).unwrap();
    }
    s
}

/// The PDF the job `p` sends, and its result.
fn printed(s: &mut Session, p: Value) -> (Vec<u8>, Value) {
    let mut sent = Vec::new();
    let result = print_with(s, &p, |pdf, _| {
        sent.push(pdf.to_vec());
        Ok(String::new())
    })
    .unwrap();
    (sent.remove(0), result)
}

fn refusal(s: &mut Session, p: &Value) -> String {
    print_with(s, p, |_, _| panic!("sent {p}")).expect_err(&p.to_string()).to_string()
}

/// The colours of a printed page at the middle of its squares and on its paper.
fn colours(pdf: &[u8]) -> [[f32; 3]; 4] {
    let pixels = designcraft_render::PrintPages::open(pdf).unwrap().render_rgb(0, PAGE).unwrap();
    [CYAN, BLACK, RED, PAPER].map(|x| {
        let at = (30 * PAGE.0 as usize + x) * 3;
        [0, 1, 2].map(|c| f32::from(pixels[at + c]) / 255.0)
    })
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03)
}

/// COL-P14-S08: the pages show what Proof Colors shows of the document's colours; with its CMYK
/// numbers preserved, what the press prints with exactly those inks, on its paper.
#[test]
fn a_printed_proof_shows_the_pages_as_the_device_does() {
    let _settings = lock_settings();
    let mut s = session();
    let own = cms::for_document(&s.doc().unwrap().doc.color_profiles);
    let inks = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let shown = [own.cmyk_to_srgb(inks[0], false), own.cmyk_to_srgb(inks[1], false), [200.0 / 255.0, 40.0 / 255.0, 30.0 / 255.0], [1.0; 3]];
    for simulate_paper in [false, true] {
        let setup = ProofSetup { target: ProofTarget::Cmyk(PRESS.into()), simulate_paper, ..Default::default() };
        let job = |preserve: bool| {
            let proof = json!({"target": format!("cmyk:{PRESS}"), "simulatePaper": simulate_paper, "preserveCmyk": preserve});
            json!({"colorManagement": {"source": "proof", "proof": proof}, "proofResolution": 150})
        };
        let (pdf, result) = printed(&mut s, job(false));
        assert_eq!((&result["colour"]["source"], &result["colour"]["resolution"]), (&json!("proof"), &json!(150.0)), "{result}");
        assert_eq!(result["colour"]["effectiveIntent"] == "absolute", simulate_paper, "{result}");
        assert_eq!((&result["colour"]["writtenAs"], &result["colour"]["destination"]), (&json!("rgbPictures"), &json!(cms::SRGB)), "{result}");
        let converted = colours(&pdf);
        let screen = shown.map(|c| own.proof_srgb(c, &setup));
        assert!(converted.iter().zip(screen).all(|(a, b)| close(*a, b)), "{setup:?}: {converted:?}, on screen {screen:?}");
        let exact = colours(&printed(&mut s, job(true)).0);
        let press = [own.proof_cmyk_to_srgb(inks[0], &setup), own.proof_cmyk_to_srgb(inks[1], &setup), screen[2], screen[3]];
        assert!(exact.iter().zip(press).all(|(a, b)| close(*a, b)), "{setup:?}: {exact:?}, on the press {press:?}");
        assert!(!close(exact[0], converted[0]), "the press prints 100% cyan in another colour: {exact:?} {converted:?}");
        assert_eq!(close(exact[3], [1.0; 3]), !simulate_paper, "{exact:?}");
    }
}

/// COL-P14-S09 and S10.
#[test]
fn a_proof_is_refused_where_it_cant_print_and_ignored_for_the_document() {
    let _settings = lock_settings();
    let mut s = session();
    let plain = printed(&mut s, json!({"created": 0})).0;
    let ignored = json!({"created": 0, "colorManagement": {"source": "document", "proof": {"target": "cmyk:Nope"}}});
    assert!(printed(&mut s, ignored).0 == plain, "a condition changes nothing without source proof");

    let proof = json!({"source": "proof", "proof": {}});
    let with = |key: &str, v: Value| {
        let mut p = json!({"colorManagement": proof.clone()});
        p[key] = v;
        p
    };
    let condition = |v: Value| json!({"colorManagement": {"source": "proof", "proof": v}});
    let huge = "x".repeat(1 << 16);
    for (p, why) in [
        (json!({"colorManagement": {"source": "proof"}}), "`colorManagement.proof` is required"),
        (json!({"colorManagement": {"source": "printer"}}), "one of document, proof"),
        (with("colorMode", json!("cmyk")), "RGB pictures"),
        (with("colorMode", json!("gray")), "RGB pictures"),
        (with("grayscale", json!(true)), "RGB pictures"),
        (with("colorMode", json!("separations")), "separationsOutput"),
        (json!({"colorMode": "rgb", "simulateOverprint": true, "colorManagement": proof.clone()}), "simulateOverprint"),
        (with("asBitmap", json!(true)), "already pictures"),
        (with("standard", json!("a2b")), "`standard`"),
        (with("output", json!({"conversion": "destination"})), "`output.conversion`"),
        (with("proofResolution", json!(20)), "`proofResolution`"),
        (json!({"proofResolution": 5000}), "`proofResolution`"),
        (condition(json!(5)), "bad `colorManagement.proof`"),
        (condition(json!({"paper": true})), "unknown `colorManagement.proof.paper`"),
        (condition(json!({"target": "cmyk:Nope"})), "no profile named `Nope`"),
        (condition(json!({"target": huge})), "unknown proof target"),
        (condition(json!({"target": ["srgb"]})), "must be text"),
        (condition(json!({"target": "srgb", "preserveCmyk": true})), "CMYK device"),
    ] {
        let e = refusal(&mut s, &p);
        assert!(e.contains(why), "{why}: {}", &e[..e.len().min(300)]);
    }
    s.execute("color.settings", &json!({"enabled": false})).unwrap();
    assert!(refusal(&mut s, &with("copies", json!(1))).contains("Color management is off"));
}

/// Of a stored proof and a stored setting it can't be printed with, the one the job doesn't ask for
/// gives way, and a condition the job gives replaces the stored one whole.
#[test]
fn a_stored_proof_gives_way_to_what_the_job_asks_for() {
    let _settings = lock_settings();
    let mut s = session();
    let black = json!({"target": "workingCmyk", "simulateBlack": true});
    let stored_proof = json!({"colorManagement": {"source": "proof", "proof": black}});
    let with_profile = json!({"colorManagement": {"source": "proof", "proof": {}, "profile": cms::SRGB}});
    let stored_press = json!({"colorMode": "cmyk", "simulateOverprint": true, "colorManagement": {"profile": cms::GENERIC_CMYK}});
    let ask = |proof: Value| json!({"colorManagement": {"source": "proof", "proof": proof}});
    for (stored, given, expected) in [
        (&stored_proof, json!({}), Some("workingCmyk")),
        (&stored_proof, json!({"colorManagement": {"proof": {"target": "srgb"}}}), Some("srgb")),
        (&stored_proof, json!({"colorManagement": {"source": "document"}}), None),
        (&with_profile, json!({}), Some("workingCmyk")),
        (&with_profile, json!({"colorManagement": {"source": "document"}}), None),
        (&with_profile, json!({"asBitmap": true}), None),
        (&stored_proof, json!({"colorMode": "cmyk"}), None),
        (&stored_proof, json!({"colorMode": "rgb"}), Some("workingCmyk")),
        (&stored_proof, json!({"grayscale": true}), None),
        (&stored_proof, json!({"asBitmap": true}), None),
        (&stored_proof, json!({"standard": "x4"}), None),
        (&stored_proof, json!({"output": {"conversion": "none"}}), None),
        (&stored_proof, json!({"output": {"destination": " "}}), Some("workingCmyk")),
        (&stored_press, ask(json!({"target": "srgb"})), Some("srgb")),
        (&stored_press, json!({}), None),
    ] {
        s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored})).unwrap();
        let mut p = given.clone();
        p["useDocumentSettings"] = json!(true);
        let p = effective_params(&s, "file.print", designcraft_doc::OutputKind::Print, &p).unwrap();
        let plan = ColorPlan::parse("file.print", &p).unwrap_or_else(|e| panic!("{given} over {stored}: {e}"));
        assert_eq!(plan.proof.map(|proof| proof.setup.target.id()).as_deref(), expected, "{given} over {stored}");
    }
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": stored_proof})).unwrap();
    let destination = json!({"useDocumentSettings": true, "output": {"destination": cms::GENERIC_CMYK}});
    assert!(refusal(&mut s, &destination).contains("`output.destination`"), "a destination alone chooses no conversion");
}
