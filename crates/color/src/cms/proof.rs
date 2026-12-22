//! Soft proofs: how the document's colours look on another device.

use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::{Cms, Intent, cmyk_space, lab};

impl Cms {
    /// Soft-proof one display sRGB colour.
    pub fn proof_srgb(&self, srgb: [f32; 3], proof: &ProofSetup) -> [f32; 3] {
        let srgb = srgb.map(|v| v.clamp(0.0, 1.0));
        match &proof.target {
            ProofTarget::Srgb | ProofTarget::MonitorRgb => srgb,
            ProofTarget::LegacyMacRgb => srgb.map(|v| lab::linear_to_srgb(v.powf(1.8))),
            ProofTarget::Protanopia => simulate_cvd(srgb, &PROTANOPIA),
            ProofTarget::Deuteranopia => simulate_cvd(srgb, &DEUTERANOPIA),
            ProofTarget::WorkingCmyk => {
                let cmyk = self.srgb_to_cmyk(srgb, proof.intent);
                self.cmyk_to_srgb(cmyk, proof.simulate_paper)
            }
            ProofTarget::Cmyk(name) => match cmyk_space(name) {
                Ok(sp) => {
                    let cmyk = Self::srgb_to_cmyk_in(&sp, srgb, proof.intent, self.settings.bpc);
                    Self::cmyk_to_srgb_in(&sp, cmyk, proof.simulate_paper, self.settings.bpc)
                }
                Err(_) => srgb,
            },
        }
    }

    /// Display sRGB of CMYK inks in the proof's CMYK space (the working space for RGB targets).
    pub fn proof_cmyk_to_srgb(&self, cmyk: [f32; 4], proof: &ProofSetup) -> [f32; 3] {
        match &proof.target {
            ProofTarget::Cmyk(name) => match cmyk_space(name) {
                Ok(sp) => Self::cmyk_to_srgb_in(&sp, cmyk, proof.simulate_paper, self.settings.bpc),
                Err(_) => self.cmyk_to_srgb(cmyk, proof.simulate_paper),
            },
            _ => self.cmyk_to_srgb(cmyk, proof.simulate_paper),
        }
    }

    /// A cached 3-D lookup table implementing [`Cms::proof_srgb`] for 8-bit pixels.
    pub fn proof_lut(&self, proof: &ProofSetup) -> Arc<ProofLut> {
        let key = format!("{:?}|{:?}|{:?}|{}", self.settings, proof.target, proof.intent, proof.simulate_paper);
        let mut cache = PROOF_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, l)) = cache.iter().find(|(k, _)| *k == key) {
            return l.clone();
        }
        let lut = Arc::new(ProofLut::build(|rgb| self.proof_srgb(rgb, proof)));
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push((key, lut.clone()));
        lut
    }
}

static PROOF_CACHE: Mutex<Vec<(String, Arc<ProofLut>)>> = Mutex::new(Vec::new());

pub(super) fn clear_proof_cache() {
    PROOF_CACHE.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

// Machado, Oliveira & Fernandes (2009) dichromacy simulation matrices (severity 1.0, linear RGB).
const PROTANOPIA: [[f32; 3]; 3] = [[0.152_286, 1.052_583, -0.204_868], [0.114_503, 0.786_281, 0.099_216], [-0.003_882, -0.048_116, 1.051_998]];
const DEUTERANOPIA: [[f32; 3]; 3] = [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_820, 0.042_940, 0.968_881]];

fn simulate_cvd(srgb: [f32; 3], m: &[[f32; 3]; 3]) -> [f32; 3] {
    lab::mat_mul(m, lab::srgb_linear(srgb)).map(|v| lab::linear_to_srgb(v.clamp(0.0, 1.0)))
}

/// View → Proof Setup target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "profile", rename_all = "camelCase")]
pub enum ProofTarget {
    /// Working CMYK.
    #[default]
    WorkingCmyk,
    /// A specific CMYK profile (Customize…).
    Cmyk(String),
    /// Legacy Macintosh RGB (Gamma 1.8).
    LegacyMacRgb,
    /// Internet Standard RGB (sRGB).
    Srgb,
    /// Monitor RGB (no simulation).
    MonitorRgb,
    /// Colour blindness — protanopia type.
    Protanopia,
    /// Colour blindness — deuteranopia type.
    Deuteranopia,
}

impl ProofTarget {
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(p) = s.strip_prefix("cmyk:") {
            return Some(ProofTarget::Cmyk(p.to_string()));
        }
        Some(match s {
            "workingCmyk" | "cmyk" => ProofTarget::WorkingCmyk,
            "legacyMacRgb" | "macRgb" => ProofTarget::LegacyMacRgb,
            "srgb" | "sRGB" => ProofTarget::Srgb,
            "monitorRgb" | "monitor" => ProofTarget::MonitorRgb,
            "protanopia" => ProofTarget::Protanopia,
            "deuteranopia" => ProofTarget::Deuteranopia,
            _ => return None,
        })
    }
    pub fn id(&self) -> String {
        match self {
            ProofTarget::WorkingCmyk => "workingCmyk".into(),
            ProofTarget::Cmyk(p) => format!("cmyk:{p}"),
            ProofTarget::LegacyMacRgb => "legacyMacRgb".into(),
            ProofTarget::Srgb => "srgb".into(),
            ProofTarget::MonitorRgb => "monitorRgb".into(),
            ProofTarget::Protanopia => "protanopia".into(),
            ProofTarget::Deuteranopia => "deuteranopia".into(),
        }
    }
    /// Whether the target simulates a CMYK press (separations make sense).
    pub fn is_cmyk(&self) -> bool {
        matches!(self, ProofTarget::WorkingCmyk | ProofTarget::Cmyk(_))
    }
}

/// View → Proof Setup / Proof Colors / Separations Preview state for rendering.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProofSetup {
    pub target: ProofTarget,
    pub intent: Intent,
    /// Simulate Paper Color (absolute colorimetric display of the press).
    #[serde(default)]
    pub simulate_paper: bool,
    /// Separations Preview: names of the visible plates ("Cyan", "Magenta", "Yellow", "Black",
    /// spot swatch names). `None` = normal composite proof.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separations: Option<Vec<String>>,
}

/// Process plate names in order.
pub const PROCESS_PLATES: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

const LUT_N: usize = 17;
/// Fixed-point scale of [`ProofLut`]'s integer nodes: 1.0 is `NODE_ONE`.
const NODE_ONE: i64 = 1 << 16;
/// Fixed-point scale of an interpolation weight along one axis.
const FRAC_ONE: i64 = 1 << 12;

/// A 17³ RGB → RGB lookup table with trilinear interpolation.
pub struct ProofLut {
    data: Vec<[f32; 3]>,
    /// `data` in fixed point, not clamped: the integer path clamps after interpolating, as
    /// [`ProofLut::apply8`] does. Bounded so the weighted sums fit an `i64`.
    fixed: Vec<[i32; 3]>,
    /// For each 8-bit channel value: the lower node of its cell and its weight towards the upper
    /// node, out of `FRAC_ONE`.
    cell: [(u8, u16); 256],
}

impl ProofLut {
    pub fn build(f: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        let n = LUT_N;
        let mut data = Vec::with_capacity(n * n * n);
        for r in 0..n {
            for g in 0..n {
                for b in 0..n {
                    let s = (n - 1) as f32;
                    data.push(f([r as f32 / s, g as f32 / s, b as f32 / s]));
                }
            }
        }
        let limit = (8 * NODE_ONE) as f64;
        let fixed = data.iter().map(|v| v.map(|c| (f64::from(c) * NODE_ONE as f64).round().clamp(-limit, limit) as i32)).collect();
        let cell = std::array::from_fn(|v| {
            // v / 255 on a grid of n - 1 cells: v × (n - 1) / 255, as index and remainder.
            let at = v * (n - 1);
            let i = (at / 255).min(n - 2);
            let rest = (at - i * 255) as i64;
            (i as u8, ((rest * FRAC_ONE + 127) / 255) as u16)
        });
        Self { data, fixed, cell }
    }
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = LUT_N;
        let s = (n - 1) as f32;
        let p = rgb.map(|v| v.clamp(0.0, 1.0) * s);
        let i = p.map(|v| (v.floor() as usize).min(n - 2));
        let t = [p[0] - i[0] as f32, p[1] - i[1] as f32, p[2] - i[2] as f32];
        let at = |r: usize, g: usize, b: usize| self.data[(r * n + g) * n + b];
        let mut out = [0.0f32; 3];
        for (dr, wr) in [(0, 1.0 - t[0]), (1, t[0])] {
            for (dg, wg) in [(0, 1.0 - t[1]), (1, t[1])] {
                for (db, wb) in [(0, 1.0 - t[2]), (1, t[2])] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let v = at(i[0] + dr, i[1] + dg, i[2] + db);
                    for c in 0..3 {
                        out[c] += w * v[c];
                    }
                }
            }
        }
        out
    }
    pub fn apply8(&self, rgb: [u8; 3]) -> [u8; 3] {
        self.apply(rgb.map(|v| v as f32 / 255.0)).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    /// Proof premultiplied RGBA8 pixels in place: each pixel's straight colour through the
    /// table, alpha kept, fully transparent pixels left as they are. Matches [`Self::apply8`]
    /// within 1 per channel, in integer arithmetic, and looks a run of equal pixels up once.
    pub fn apply_premul(&self, pixels: &mut [u8]) {
        let mut last: Option<([u8; 4], [u8; 4])> = None;
        for px in pixels.as_chunks_mut::<4>().0 {
            let input = *px;
            let a = input[3];
            if a == 0 {
                continue;
            }
            if let Some((seen, out)) = last
                && seen == input
            {
                *px = out;
                continue;
            }
            let rgb = if a == 255 {
                [input[0], input[1], input[2]]
            } else {
                // Premultiplied → straight, rounded as the f32 path rounds.
                let k = 255.0 / f32::from(a);
                [input[0], input[1], input[2]].map(|v| (f32::from(v) * k).round().min(255.0) as u8)
            };
            let out = self.lookup8(rgb);
            for c in 0..3 {
                px[c] = ((u32::from(out[c]) * u32::from(a) + 127) / 255) as u8;
            }
            last = Some((input, *px));
        }
    }

    /// [`Self::apply8`] on the fixed-point nodes.
    fn lookup8(&self, rgb: [u8; 3]) -> [u8; 3] {
        let n = LUT_N;
        let [(ir, tr), (ig, tg), (ib, tb)] = rgb.map(|v| self.cell[usize::from(v)]);
        let (ir, ig, ib) = (usize::from(ir), usize::from(ig), usize::from(ib));
        let weights = |t: u16| [FRAC_ONE - i64::from(t), i64::from(t)];
        let (wr, wg, wb) = (weights(tr), weights(tg), weights(tb));
        let mut acc = [0i64; 3];
        for (dr, wr) in wr.into_iter().enumerate() {
            for (dg, wg) in wg.into_iter().enumerate() {
                let wrg = wr * wg;
                if wrg == 0 {
                    continue;
                }
                for (db, wb) in wb.into_iter().enumerate() {
                    let w = wrg * wb;
                    if w == 0 {
                        continue;
                    }
                    let v = self.fixed[((ir + dr) * n + ig + dg) * n + ib + db];
                    for c in 0..3 {
                        acc[c] += w * i64::from(v[c]);
                    }
                }
            }
        }
        // acc is the value × NODE_ONE × FRAC_ONE³: clamped as `apply8` clamps, to 8 bits rounded.
        let one = NODE_ONE * FRAC_ONE * FRAC_ONE * FRAC_ONE;
        acc.map(|v| ((v.clamp(0, one) * 255 + one / 2) / one) as u8)
    }
}
