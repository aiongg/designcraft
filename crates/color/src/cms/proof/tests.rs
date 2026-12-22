use craft_cms::{Builtin, Profile, Transform, TransformOptions};

use super::*;
use crate::cms::{ADOBE_RGB, ColorSettings, register_icc};

const ABSOLUTE: Intent = Intent::AbsoluteColorimetric;
const RELATIVE: Intent = Intent::RelativeColorimetric;

/// Registers a copy of `base` whose paper (media white) is `white`.
fn with_paper(base: Builtin, name: &str, white: [f64; 3]) -> Profile {
    let mut p = base.profile().clone();
    p.white_point = white;
    p.description = name.into();
    let p = p.with_encoded_bytes();
    register_icc(&p.to_bytes(), Some(name.into())).unwrap();
    p
}

/// `v` from `src` to `dst`, straight through craft-cms.
fn through(src: &Profile, dst: &Profile, intent: Intent, bpc: bool, v: &[f32]) -> Vec<f32> {
    let x = Transform::exact_with_options(src, dst, TransformOptions { intent: intent.into(), bpc, precise_float: true }).unwrap();
    let mut out = vec![0.0; x.outputs()];
    x.eval(v, &mut out).unwrap();
    out.into_iter().map(|v| v.clamp(0.0, 1.0)).collect()
}

/// A device to proof on: its target, its profile and whether its paper can be measured.
struct Case<'a> {
    target: ProofTarget,
    profile: &'a Profile,
    measured: bool,
}

/// What `proof` shows of `srgb` in a document with the profiles `rgb` and `cmyk`, in two steps: the
/// numbers the device gets, and how the device shows them.
fn model(case: &Case<'_>, proof: &ProofSetup, rgb: &Profile, cmyk: &Profile, srgb: [f32; 3]) -> Vec<f32> {
    let screen = Builtin::Srgb.profile();
    let press = case.profile.channels() == 4;
    let paper = proof.simulate_paper && case.measured;
    let numbers = match (press, proof.preserve_cmyk || proof.preserve_rgb) {
        (true, true) => through(screen, cmyk, RELATIVE, true, &srgb),
        (false, true) => through(screen, rgb, RELATIVE, false, &srgb),
        (_, false) => {
            let asked = if proof.simulate_paper { ABSOLUTE } else { proof.intent };
            let intent = if asked == ABSOLUTE && !case.measured { RELATIVE } else { asked };
            through(screen, case.profile, intent, press, &srgb)
        }
    };
    through(case.profile, screen, if paper { ABSOLUTE } else { RELATIVE }, press && !paper && !proof.simulate_black, &numbers)
}

/// Every condition a device allows, on presses and RGB devices, for documents with different
/// profiles, shows what the two conversions it stands for give.
#[test]
fn every_condition_shows_the_colour_the_device_gives() {
    let press = with_paper(Builtin::CoatedCmyk, "Proof Test Press", [0.80, 0.83, 0.62]);
    let no_white = with_paper(Builtin::CoatedCmyk, "Proof Test Press Without White", [0.0, 0.0, 0.0]);
    let screen = with_paper(Builtin::AdobeRgbCompat, "Proof Test Screen", [0.88, 0.92, 0.70]);
    let (fogra, adobe, srgb) = (Builtin::CoatedFogra39.profile(), Builtin::AdobeRgbCompat.profile(), Builtin::Srgb.profile());
    let cases = [
        Case { target: ProofTarget::WorkingCmyk, profile: fogra, measured: true },
        Case { target: ProofTarget::Cmyk("Proof Test Press".into()), profile: &press, measured: true },
        Case { target: ProofTarget::Cmyk("Proof Test Press Without White".into()), profile: &no_white, measured: false },
        Case { target: ProofTarget::Cmyk("Not Loaded".into()), profile: fogra, measured: true },
        Case { target: ProofTarget::Rgb("Proof Test Screen".into()), profile: &screen, measured: true },
        Case { target: ProofTarget::Srgb, profile: srgb, measured: true },
    ];
    let colours = [[0.0; 3], [1.0; 3], [0.5; 3], [1.0, 0.0, 0.0], [0.1, 0.4, 0.9], [0.1, 0.7, 0.2], [0.95, 0.85, 0.1]];
    let documents = [(srgb, Cms::default()), (adobe, Cms::new(&ColorSettings { rgb: ADOBE_RGB.into(), ..Default::default() }).unwrap())];
    let flags = [false, true];
    // Conditions whose option changed a colour of the same condition without it: paper, black, numbers.
    let mut changed = [0; 3];
    for case in &cases {
        for (rgb, doc) in &documents {
            for bits in 0..16 {
                let [simulate_paper, simulate_black, preserve_cmyk, preserve_rgb] = [0, 1, 2, 3].map(|b| flags[bits >> b & 1]);
                for intent in Intent::ALL {
                    let target = case.target.clone();
                    let proof = ProofSetup { target, intent, simulate_paper, simulate_black, preserve_cmyk, preserve_rgb, separations: None };
                    if proof.check().is_err() {
                        continue;
                    }
                    for c in colours {
                        let shown = doc.proof_srgb(c, &proof);
                        let expected = model(case, &proof, rgb, fogra, c);
                        assert!(
                            shown.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 0.003),
                            "{proof:?}: {c:?} shows {shown:?}, not {expected:?}"
                        );
                        let without = [
                            ProofSetup { simulate_paper: false, ..proof.clone() },
                            ProofSetup { simulate_black: false, ..proof.clone() },
                            ProofSetup { preserve_cmyk: false, preserve_rgb: false, ..proof.clone() },
                        ];
                        for (n, other) in changed.iter_mut().zip(&without) {
                            *n += usize::from(doc.proof_srgb(c, other) != shown);
                        }
                    }
                }
            }
        }
    }
    assert!(changed.iter().all(|n| *n > 0), "every option matters somewhere: {changed:?}");
}

/// The table the pixels go through belongs to its condition: one made for a condition that differs
/// in one option isn't used.
#[test]
fn a_proof_table_follows_every_option() {
    let c = Cms::default();
    let base = ProofSetup::default();
    for proof in [
        base.clone(),
        ProofSetup { simulate_paper: true, ..base.clone() },
        ProofSetup { simulate_black: true, ..base.clone() },
        ProofSetup { target: ProofTarget::Cmyk(crate::cms::GENERIC_CMYK.into()), ..base.clone() },
        ProofSetup { target: ProofTarget::Cmyk(crate::cms::GENERIC_CMYK.into()), preserve_cmyk: true, ..base.clone() },
        ProofSetup { target: ProofTarget::Tritanopia, ..base },
    ] {
        // Colours at the table's own points, which it holds exactly.
        for rgb in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.25, 0.5, 1.0]] {
            assert_eq!(c.proof_lut(&proof).apply(rgb), c.proof_srgb(rgb, &proof), "{proof:?} {rgb:?}");
        }
    }
}

/// Simulate Paper Color shows white darker than the plain proof, and Simulate Black Ink shows the
/// press black lighter.
#[test]
fn paper_darkens_white_and_black_ink_lightens_black() {
    let c = Cms::default();
    let plain = ProofSetup::default();
    let sum = |rgb: [f32; 3]| rgb.iter().sum::<f32>();
    let white = |p: &ProofSetup| sum(c.proof_srgb([1.0; 3], p));
    let black = |p: &ProofSetup| sum(c.proof_cmyk_to_srgb([0.0, 0.0, 0.0, 1.0], p));
    assert!(white(&ProofSetup { simulate_paper: true, ..plain.clone() }) < white(&plain));
    assert!(black(&ProofSetup { simulate_black: true, ..plain.clone() }) > black(&plain));
}
