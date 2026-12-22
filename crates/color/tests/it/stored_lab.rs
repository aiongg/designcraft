//! Stored Lab colours against an independent model: f64 CIE formulas, and an sRGB matrix worked
//! out here from the primaries' chromaticities instead of the crate's constants.

use designcraft_color::Color;
use designcraft_color::cms::{COATED_FOGRA39, Cms, ColorSettings, GENERIC_CMYK, Lab, Model, delta_e2000};

type M = [[f64; 3]; 3];

fn mul(m: &M, v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

fn mat(a: &M, b: &M) -> M {
    a.map(|r| [0, 1, 2].map(|j| (0..3).map(|k| r[k] * b[k][j]).sum()))
}

fn inverse(m: &M) -> M {
    let minor = |r: [usize; 2], c: [usize; 2]| m[r[0]][c[0]] * m[r[1]][c[1]] - m[r[0]][c[1]] * m[r[1]][c[0]];
    let others = [[1, 2], [0, 2], [0, 1]];
    let sign = |i: usize, j: usize| if (i + j).is_multiple_of(2) { 1.0 } else { -1.0 };
    let det: f64 = (0..3).map(|j| sign(0, j) * m[0][j] * minor(others[0], others[j])).sum();
    [0, 1, 2].map(|i| [0, 1, 2].map(|j| sign(i, j) * minor(others[j], others[i]) / det))
}

/// Linear sRGB → XYZ under D50: the primaries' matrix, scaled to the D65 white, Bradford adapted.
fn srgb_to_xyz_d50() -> M {
    let xyz = |x: f64, y: f64| [x / y, 1.0, (1.0 - x - y) / y];
    let columns = |c: [[f64; 3]; 3]| [0, 1, 2].map(|i| [c[0][i], c[1][i], c[2][i]]);
    let diagonal = |v: [f64; 3]| [[v[0], 0.0, 0.0], [0.0, v[1], 0.0], [0.0, 0.0, v[2]]];
    let d65 = xyz(0.3127, 0.3290);
    let d50 = [0.96422, 1.0, 0.82521];
    let primaries = columns([xyz(0.64, 0.33), xyz(0.30, 0.60), xyz(0.15, 0.06)]);
    let rgb = mat(&primaries, &diagonal(mul(&inverse(&primaries), d65)));
    let bradford: M = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let (from, to) = (mul(&bradford, d65), mul(&bradford, d50));
    let adapt = mat(&inverse(&bradford), &mat(&diagonal([to[0] / from[0], to[1] / from[1], to[2] / from[2]]), &bradford));
    mat(&adapt, &rgb)
}

fn model_srgb(to_rgb: &M, [l, a, b]: [f64; 3]) -> [f64; 3] {
    let fy = (l + 16.0) / 116.0;
    let f = |t: f64| if t > 6.0 / 29.0 { t.powi(3) } else { 3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0) };
    let xyz = [0.96422 * f(fy + a / 500.0), f(fy), 0.82521 * f(fy - b / 200.0)];
    mul(to_rgb, xyz).map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

#[test]
fn lab_shows_as_an_independent_model_computes_it() {
    let to_rgb = inverse(&srgb_to_xyz_d50());
    let axis = [-128.0, -90.0, -47.5, -13.0, 0.0, 21.0, 58.5, 96.0, 127.0];
    for l in [0.0, 3.0, 8.0, 21.0, 40.0, 55.5, 73.0, 91.0, 100.0] {
        for a in axis {
            for b in axis {
                let want = model_srgb(&to_rgb, [l, a, b]);
                let got = Color::lab(l as f32, a as f32, b as f32).to_rgb();
                // Under one 8-bit step.
                assert!(got.iter().zip(want).all(|(g, w)| (f64::from(*g) - w).abs() < 1.0 / 255.0), "L {l} a {a} b {b}: {got:?}, model {want:?}");
            }
        }
    }
}

/// A light or mid tone made of inks is printable, a chroma no press reaches is not, and neither
/// depends on whether the colour is held as Lab or shown in RGB.
#[test]
fn the_gamut_check_tells_ink_mixtures_from_unprintable_chroma() {
    for cmyk in [COATED_FOGRA39, GENERIC_CMYK] {
        let cms = Cms::new(&ColorSettings { cmyk: cmyk.into(), bpc: false, ..Default::default() }).unwrap();
        let steps = [0.0, 0.2, 0.4, 0.6];
        for (c, m) in steps.iter().flat_map(|c| steps.map(|m| (*c, m))) {
            for y in steps {
                let mixed = cms.convert(&Color::cmyk(c, m, y, 0.0), Model::Lab, Default::default());
                let check = cms.gamut(&mixed);
                assert!(check.nearest.is_none(), "{cmyk}: C {c} M {m} Y {y} is printable, {mixed:?}: ΔE {}", check.error);
            }
        }
        for hue in (0..360).step_by(15) {
            let Lab { l, a, b } = Lab::from_lch(60.0, 125.0, hue as f32);
            let vivid = Color::lab(l, a, b);
            let check = cms.gamut(&vivid);
            let Some(nearest) = check.nearest else { panic!("{cmyk}: hue {hue} at chroma 125 is not printable: ΔE {}", check.error) };
            assert!(cms.gamut(&nearest).nearest.is_none(), "{cmyk}: hue {hue}: the closest printable colour prints");
            // Closer than printing nothing or solid black.
            let off = |c: &Color| delta_e2000(cms.lab(c), cms.lab(&vivid));
            assert!(off(&nearest) < off(&Color::gray(0.0)).min(off(&Color::gray(1.0))), "{cmyk}: hue {hue}: {nearest:?}");
        }
    }
}
