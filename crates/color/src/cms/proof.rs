//! Soft proofs: how the document's colours look on another device.

use std::sync::{Arc, Mutex, PoisonError};

use craft_cms::proof::{CmykLut, Dichromacy, legacy_mac_rgb};
use serde::{Deserialize, Serialize};

use super::{Cms, CmykSpace, IccProfile, Intent, ProfileKind, RgbSpace, cmyk_space, rgb_space};

/// The press or RGB device a condition simulates.
enum Device {
    Cmyk(CmykSpace),
    Rgb(RgbSpace),
}

/// Whether absolute colorimetric conversions work with `p`: not with a profile whose media white is
/// unusable.
fn has_absolute(p: &IccProfile) -> bool {
    p.to_srgb(&[], Intent::AbsoluteColorimetric, false).is_some()
}

impl Cms {
    /// The device of `proof`; `None` for the targets that aren't one. A profile that isn't loaded is
    /// replaced by the document's CMYK.
    fn proof_device(&self, proof: &ProofSetup) -> Option<Device> {
        Some(match &proof.target {
            ProofTarget::WorkingCmyk => Device::Cmyk(self.cmyk.clone()),
            ProofTarget::Cmyk(name) => Device::Cmyk(cmyk_space(name).unwrap_or_else(|_| self.cmyk.clone())),
            ProofTarget::Rgb(name) => rgb_space(name).map_or_else(|_| Device::Cmyk(self.cmyk.clone()), Device::Rgb),
            ProofTarget::Srgb => Device::Rgb(RgbSpace::Srgb),
            ProofTarget::LegacyMacRgb
            | ProofTarget::MonitorRgb
            | ProofTarget::Protanopia
            | ProofTarget::Deuteranopia
            | ProofTarget::Tritanopia => return None,
        })
    }

    /// The intent colours convert into the device of `proof` with: [`ProofSetup::effective_intent`],
    /// or relative colorimetric for a profile whose paper can't be measured.
    pub fn proof_intent(&self, proof: &ProofSetup) -> Intent {
        let measured = match self.proof_device(proof) {
            Some(Device::Cmyk(CmykSpace::Icc(p)) | Device::Rgb(RgbSpace::Icc(p))) => has_absolute(&p),
            _ => true,
        };
        match proof.effective_intent() {
            Intent::AbsoluteColorimetric if !measured => Intent::RelativeColorimetric,
            intent => intent,
        }
    }

    /// Soft-proof one display sRGB colour. This context is the document's: its CMYK is
    /// [`ProofTarget::WorkingCmyk`], and with preserved numbers the colour's numbers are read back
    /// through its profiles, which finds the original CMYK numbers up to the profile's black
    /// generation.
    pub fn proof_srgb(&self, srgb: [f32; 3], proof: &ProofSetup) -> [f32; 3] {
        let srgb = srgb.map(|v| v.clamp(0.0, 1.0));
        let intent = self.proof_intent(proof);
        let bpc = self.settings.bpc;
        match self.proof_device(proof) {
            Some(Device::Cmyk(space)) => {
                let cmyk = if proof.preserve_cmyk {
                    self.srgb_to_cmyk(srgb, Intent::RelativeColorimetric)
                } else {
                    Self::srgb_to_cmyk_in(&space, srgb, intent, bpc)
                };
                self.press_srgb(&space, cmyk, proof)
            }
            Some(Device::Rgb(space)) => {
                let RgbSpace::Icc(p) = &space else {
                    return if proof.preserve_rgb { self.srgb_to_rgb(srgb) } else { srgb };
                };
                let numbers = if proof.preserve_rgb {
                    self.srgb_to_rgb(srgb)
                } else {
                    match p.from_srgb(srgb, intent, false).as_deref() {
                        Some(&[r, g, b]) => [r, g, b],
                        _ => return srgb,
                    }
                };
                // With the paper simulated the intent is absolute colorimetric where the profile allows it.
                let shown = if proof.simulate_paper { intent } else { Intent::RelativeColorimetric };
                p.to_srgb(&numbers, shown, false).unwrap_or(srgb)
            }
            None => match proof.target {
                ProofTarget::LegacyMacRgb => legacy_mac_rgb(srgb),
                ProofTarget::Protanopia => Dichromacy::Protanopia.simulate(srgb),
                ProofTarget::Deuteranopia => Dichromacy::Deuteranopia.simulate(srgb),
                ProofTarget::Tritanopia => Dichromacy::Tritanopia.simulate(srgb),
                _ => srgb,
            },
        }
    }

    /// Display sRGB of `cmyk` printed on `space` with the paper and black ink of `proof`.
    fn press_srgb(&self, space: &CmykSpace, cmyk: [f32; 4], proof: &ProofSetup) -> [f32; 3] {
        let paper = proof.simulate_paper && !matches!(space, CmykSpace::Icc(p) if !has_absolute(p));
        Self::cmyk_to_srgb_in(space, cmyk, paper, self.settings.bpc && !proof.simulate_black)
    }

    /// Display sRGB of CMYK inks in the proof's CMYK space (the document's for other targets).
    pub fn proof_cmyk_to_srgb(&self, cmyk: [f32; 4], proof: &ProofSetup) -> [f32; 3] {
        match self.proof_device(proof) {
            Some(Device::Cmyk(space)) => self.press_srgb(&space, cmyk, proof),
            _ => self.press_srgb(&self.cmyk, cmyk, proof),
        }
    }

    /// A table of [`Cms::proof_cmyk_to_srgb`] for 8-bit inks.
    pub fn press_table(&self, proof: &ProofSetup) -> PressTable {
        PressTable(CmykLut::build(|inks| {
            let [r, g, b] = self.proof_cmyk_to_srgb(inks, proof);
            [r, g, b, 0.0]
        }))
    }

    /// A cached 3-D lookup table implementing [`Cms::proof_srgb`] for 8-bit pixels.
    pub fn proof_lut(&self, proof: &ProofSetup) -> Arc<ProofLut> {
        // Every field that changes a colour: the separations are drawn elsewhere.
        let key = format!("{:?}|{:?}", self.settings, ProofSetup { intent: proof.effective_intent(), separations: None, ..proof.clone() });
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

/// View → Proof Setup target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "profile", rename_all = "camelCase")]
pub enum ProofTarget {
    /// Document CMYK: the profile the document is tagged with, else the working space.
    #[default]
    WorkingCmyk,
    /// A CMYK profile by name.
    Cmyk(String),
    /// An RGB profile by name.
    Rgb(String),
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
    /// Colour blindness — tritanopia type.
    Tritanopia,
}

impl ProofTarget {
    /// The targets that don't name a profile.
    pub const FIXED: [ProofTarget; 7] = [
        ProofTarget::WorkingCmyk,
        ProofTarget::Srgb,
        ProofTarget::MonitorRgb,
        ProofTarget::LegacyMacRgb,
        ProofTarget::Protanopia,
        ProofTarget::Deuteranopia,
        ProofTarget::Tritanopia,
    ];

    /// The target with identifier `s` ([`Self::id`]). A profile's name isn't looked up
    /// ([`Self::available`]).
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(p) = s.strip_prefix("cmyk:") {
            return Some(ProofTarget::Cmyk(p.to_string()));
        }
        if let Some(p) = s.strip_prefix("rgb:") {
            return Some(ProofTarget::Rgb(p.to_string()));
        }
        Some(match s {
            "cmyk" => ProofTarget::WorkingCmyk,
            "macRgb" => ProofTarget::LegacyMacRgb,
            "sRGB" => ProofTarget::Srgb,
            "monitor" => ProofTarget::MonitorRgb,
            _ => return Self::FIXED.into_iter().find(|t| t.id() == s),
        })
    }

    pub fn id(&self) -> String {
        match self {
            ProofTarget::WorkingCmyk => "workingCmyk".into(),
            ProofTarget::Cmyk(p) => format!("cmyk:{p}"),
            ProofTarget::Rgb(p) => format!("rgb:{p}"),
            ProofTarget::LegacyMacRgb => "legacyMacRgb".into(),
            ProofTarget::Srgb => "srgb".into(),
            ProofTarget::MonitorRgb => "monitorRgb".into(),
            ProofTarget::Protanopia => "protanopia".into(),
            ProofTarget::Deuteranopia => "deuteranopia".into(),
            ProofTarget::Tritanopia => "tritanopia".into(),
        }
    }

    /// The English name to show; a profile target's is the profile's own name.
    pub fn label(&self) -> &str {
        match self {
            ProofTarget::WorkingCmyk => "Document CMYK",
            ProofTarget::Cmyk(p) | ProofTarget::Rgb(p) => p,
            ProofTarget::LegacyMacRgb => "Legacy Macintosh RGB",
            ProofTarget::Srgb => "Internet Standard RGB (sRGB)",
            ProofTarget::MonitorRgb => "Monitor RGB",
            ProofTarget::Protanopia => "Color Blindness – Protanopia",
            ProofTarget::Deuteranopia => "Color Blindness – Deuteranopia",
            ProofTarget::Tritanopia => "Color Blindness – Tritanopia",
        }
    }

    /// The profile the target names.
    pub fn profile(&self) -> Option<&str> {
        match self {
            ProofTarget::Cmyk(p) | ProofTarget::Rgb(p) => Some(p),
            _ => None,
        }
    }

    /// Whether the profile the target names can be used; true for a target that names none.
    pub fn available(&self) -> bool {
        match self {
            ProofTarget::Cmyk(p) => cmyk_space(p).is_ok(),
            ProofTarget::Rgb(p) => rgb_space(p).is_ok(),
            _ => true,
        }
    }

    /// Whether the target simulates a CMYK press (separations make sense).
    pub fn is_cmyk(&self) -> bool {
        matches!(self, ProofTarget::WorkingCmyk | ProofTarget::Cmyk(_))
    }

    /// Whether the target is an RGB device that can show a colour's RGB numbers as they are.
    pub fn is_rgb_device(&self) -> bool {
        matches!(self, ProofTarget::Srgb | ProofTarget::Rgb(_))
    }

    /// Whether the target has a paper colour to simulate.
    pub fn has_paper(&self) -> bool {
        self.is_cmyk() || matches!(self, ProofTarget::Rgb(_))
    }
}

/// The profiles a proof can simulate, sorted by name: `(CMYK, RGB)`. sRGB is
/// [`ProofTarget::Srgb`] and isn't listed.
pub fn proof_profiles() -> (Vec<String>, Vec<String>) {
    let of = |kind: ProfileKind| {
        let mut names: Vec<String> = super::profiles().into_iter().filter(|p| p.kind == kind && p.name != super::SRGB).map(|p| p.name).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    };
    (of(ProfileKind::Cmyk), of(ProfileKind::Rgb))
}

/// The proof condition: View → Proof Setup / Proof Colors, a printed proof, and Separations
/// Preview's state for rendering.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProofSetup {
    pub target: ProofTarget,
    /// How colours convert into the device; see [`Self::effective_intent`].
    pub intent: Intent,
    /// Simulate Paper Color: the device's paper and black as they measure (absolute colorimetric).
    pub simulate_paper: bool,
    /// Simulate Black Ink: a press's darkest ink shows as the grey it prints, not as black.
    /// [`super::GENERIC_CMYK`] always shows it so, and [`super::DEVICE_CMYK`] has no measured ink.
    pub simulate_black: bool,
    /// Preserve CMYK Numbers: the document's inks go to the press as they are.
    pub preserve_cmyk: bool,
    /// Preserve RGB Numbers: the document's RGB numbers go to the RGB device as they are.
    pub preserve_rgb: bool,
    /// Separations Preview: names of the visible plates ("Cyan", "Magenta", "Yellow", "Black",
    /// spot swatch names). `None` = normal composite proof.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separations: Option<Vec<String>>,
}

impl ProofSetup {
    /// The intent colours convert with: absolute colorimetric while the paper is simulated.
    pub fn effective_intent(&self) -> Intent {
        if self.simulate_paper { Intent::AbsoluteColorimetric } else { self.intent }
    }

    /// Chooses `target` and turns the options off that it doesn't have.
    pub fn set_target(&mut self, target: ProofTarget) {
        self.simulate_paper &= target.has_paper();
        self.simulate_black &= target.is_cmyk();
        self.preserve_cmyk &= target.is_cmyk();
        self.preserve_rgb &= target.is_rgb_device();
        self.target = target;
    }

    /// Turns Simulate Paper Color on or off. The paper shows the press black too, so Simulate Black
    /// Ink goes off with it on.
    pub fn set_simulate_paper(&mut self, on: bool) {
        self.simulate_paper = on;
        self.simulate_black &= !on;
    }

    /// The condition in English, a name or setting per item: the device, then the intent it converts
    /// with where one applies, then the options that are on.
    pub fn parts(&self) -> Vec<&str> {
        let t = &self.target;
        let kept = self.preserve_cmyk || self.preserve_rgb;
        let converts = t.is_cmyk() || matches!(t, ProofTarget::Rgb(_));
        let options = [
            (converts && !kept, self.effective_intent().label()),
            (self.preserve_cmyk, "Preserve CMYK Numbers"),
            (self.preserve_rgb, "Preserve RGB Numbers"),
            (self.simulate_paper, "Simulate Paper Color"),
            (self.simulate_black, "Simulate Black Ink"),
        ];
        std::iter::once(t.label()).chain(options.into_iter().filter(|(on, _)| *on).map(|(_, text)| text)).collect()
    }

    /// Refuses an option the target doesn't have, and options that exclude each other.
    pub fn check(&self) -> Result<(), &'static str> {
        let t = &self.target;
        let refusals = [
            (self.preserve_cmyk && !t.is_cmyk(), "`preserveCmyk` needs a CMYK device"),
            (self.preserve_rgb && !t.is_rgb_device(), "`preserveRgb` needs an RGB device"),
            (self.simulate_paper && !t.has_paper(), "`simulatePaper` needs a CMYK or RGB profile device"),
            (self.simulate_black && !t.is_cmyk(), "`simulateBlack` needs a CMYK device"),
            (self.simulate_black && self.simulate_paper, "`simulateBlack` can't be combined with simulatePaper"),
        ];
        refusals.into_iter().find(|(refused, _)| *refused).map_or(Ok(()), |(_, why)| Err(why))
    }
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

    /// Proof opaque RGB8 pixels in place, as [`Self::apply_premul`] does.
    pub fn apply_rgb(&self, pixels: &mut [u8]) {
        let mut last: Option<([u8; 3], [u8; 3])> = None;
        for px in pixels.as_chunks_mut::<3>().0 {
            let input = *px;
            let out = match last {
                Some((seen, out)) if seen == input => out,
                _ => self.lookup8(input),
            };
            last = Some((input, out));
            *px = out;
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

/// Display sRGB of a press's inks: [`Cms::press_table`].
pub struct PressTable(CmykLut);

impl PressTable {
    /// The RGB8 pixels of `inks`, four bytes a pixel.
    pub fn rgb(&self, inks: &[u8]) -> Vec<u8> {
        let mut last: Option<([u8; 4], [u8; 3])> = None;
        let mut out = Vec::with_capacity(inks.len() / 4 * 3);
        for px in inks.as_chunks::<4>().0 {
            let rgb = match last {
                Some((seen, rgb)) if seen == *px => rgb,
                _ => {
                    let [r, g, b, _] = self.0.apply8(*px);
                    [r, g, b]
                }
            };
            last = Some((*px, rgb));
            out.extend_from_slice(&rgb);
        }
        out
    }
}

#[cfg(test)]
mod tests;
