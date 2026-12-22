use super::*;

/// A structure entry registered while drawing, keyed so `tag_tree` can emit it at its place in
/// the document structure.
pub(super) enum TagEntry {
    Story(designcraft_doc::StoryId),
    /// A top-level item's Figure group.
    Figure(designcraft_doc::ItemId, TagGroup),
}

pub(crate) fn tf(a: Affine) -> Transform {
    let c = a.as_coeffs();
    Transform::from_row(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32, c[4] as f32, c[5] as f32)
}

pub(crate) fn to_path(bp: &BezPath) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for el in bp.elements() {
        match *el {
            PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(a, p) => pb.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(a, b, p) => pb.cubic_to(a.x as f32, a.y as f32, b.x as f32, b.y as f32, p.x as f32, p.y as f32),
            PathEl::ClosePath => pb.close(),
        }
    }
    pb.finish()
}

pub(crate) fn norm(v: f32) -> NormalizedF32 {
    NormalizedF32::new(if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }).unwrap_or(NormalizedF32::ONE)
}

pub(crate) fn q(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A process colour as this export writes it: into the Output destination when it converts,
/// CMYK as RGB for PDF/A.
pub(crate) fn regular(c: &Color, out: ColorOut<'_>) -> krilla::color::RegularColor {
    use krilla::color::RegularColor as R;
    let c = &out.resolve(c);
    if out.rgb_only && matches!(c, Color::Cmyk { .. }) {
        let [r, g, b] = out.cms.display_rgb(c);
        return R::Rgb(rgb::Color::new(q(r), q(g), q(b)));
    }
    match *c {
        Color::Rgb { r, g, b } => R::Rgb(rgb::Color::new(q(r), q(g), q(b))),
        Color::Cmyk { c, m, y, k } => R::Cmyk(cmyk::Color::new(q(c), q(m), q(y), q(k))),
        // DesignCraft grey is ink coverage (0 = white); PDF DeviceGray is lightness.
        Color::Gray { k } => R::Luma(luma::Color::new(q(1.0 - k))),
        // `resolve` leaves none; the display colour if it ever does.
        Color::Lab { .. } => {
            let [r, g, b] = out.cms.display_rgb(c);
            R::Rgb(rgb::Color::new(q(r), q(g), q(b)))
        }
    }
}

/// A process colour in its own device space (CMYK → DeviceCMYK, RGB → DeviceRGB, Gray → DeviceGray).
/// `out` converts RGB to the Output destination's CMYK, or CMYK to RGB (PDF/A without a CMYK
/// output profile).
pub(crate) fn device(c: &Color, out: ColorOut<'_>) -> krilla::color::Color {
    match regular(c, out) {
        krilla::color::RegularColor::Rgb(v) => v.into(),
        krilla::color::RegularColor::Cmyk(v) => v.into(),
        krilla::color::RegularColor::Luma(v) => v.into(),
    }
}

/// `[Registration]` prints on every plate: `/Separation /All`; into sRGB, which has no plates,
/// all four inks as RGB.
pub(crate) fn registration(tint: f32, out: ColorOut<'_>) -> krilla::color::Color {
    use krilla::color::separation::{Color as SepColor, SeparationColorant, SeparationSpace};
    if out.srgb {
        let t = if tint.is_finite() { tint.clamp(0.0, 1.0) } else { 1.0 };
        return device(&Color::cmyk(t, t, t, t), out);
    }
    // All four inks at 100 % whatever the destination: no conversion.
    let alt = regular(&Color::cmyk(1.0, 1.0, 1.0, 1.0), ColorOut { to_cmyk: None, ..out });
    SepColor::new(q(tint), SeparationSpace::new(SeparationColorant::AllColorants, alt)).into()
}

pub(super) fn blend(b: DcBlend) -> krilla::blend::BlendMode {
    use krilla::blend::BlendMode as K;
    match b {
        DcBlend::Normal => K::Normal,
        DcBlend::Darken => K::Darken,
        DcBlend::Multiply => K::Multiply,
        DcBlend::ColorBurn => K::ColorBurn,
        DcBlend::Lighten => K::Lighten,
        DcBlend::Screen => K::Screen,
        DcBlend::ColorDodge => K::ColorDodge,
        DcBlend::Overlay => K::Overlay,
        DcBlend::SoftLight => K::SoftLight,
        DcBlend::HardLight => K::HardLight,
        DcBlend::Difference => K::Difference,
        DcBlend::Exclusion => K::Exclusion,
        DcBlend::Hue => K::Hue,
        DcBlend::Saturation => K::Saturation,
        DcBlend::Color => K::Color,
        DcBlend::Luminosity => K::Luminosity,
    }
}

pub(super) fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

pub(crate) fn solid_fill(c: krilla::color::Color, opacity: f32) -> Fill {
    Fill { paint: c.into(), opacity: norm(opacity), rule: FillRule::NonZero }
}

impl Exporter<'_> {
    /// How this export writes colours (Output conversion, PDF/A's RGB).
    pub(crate) fn color_out(&self) -> ColorOut<'_> {
        ColorOut {
            rgb_only: self.rgb_only,
            srgb: self.srgb,
            to_srgb: self.srgb && self.opts.output.conversion == crate::ColorConversion::Destination && !self.cms.rgb_is_srgb(),
            to_cmyk: self.to_cmyk.as_deref(),
            print: self.for_print(),
            cms: &self.cms,
        }
    }

    /// A print document, or a PDF/X file (whose output intent is CMYK).
    pub(crate) fn for_print(&self) -> bool {
        self.doc.settings.intent == designcraft_doc::Intent::Print || self.opts.standard.is_pdfx()
    }

    /// Whether a paint overprints ([`Document::overprints`]). RGB output (PDF/A, sRGB) has no
    /// overprint: only a paint set to overprint counts there, for [`Self::push_overprint`] to warn
    /// about, and not 100% [Black], which nobody asked for.
    pub(crate) fn overprints(&self, swatch: &str, tint: f32, flag: bool) -> bool {
        if self.rgb_only { self.doc.set_to_overprint(swatch, flag) } else { self.doc.overprints(swatch, tint, flag) }
    }

    /// Overprint for what is painted until the matching pop: `/op` for fills, `/OP` for strokes,
    /// and `/OPM 1`, so a CMYK paint's zero components leave the inks beneath it alone. Returns
    /// whether it pushed. PDF/A exports are RGB and leave overprint out.
    pub(crate) fn push_overprint(&mut self, s: &mut Surface, fill: bool, stroke: bool) -> bool {
        if !fill && !stroke {
            return false;
        }
        if self.rgb_only {
            self.warn(if self.srgb { "Output: overprint was left out (sRGB output has no inks)" } else { "PDF/A: overprint was left out" });
            return false;
        }
        s.push_overprint(krilla::blend::Overprint { fill, stroke, nonzero: true });
        true
    }

    pub(crate) fn warn(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    /// A swatch + tint as a PDF colour: spot swatches (and tints of them) become `/Separation`
    /// with the swatch's values as the alternate space; process colours stay in their device space.
    pub(crate) fn swatch_color(&self, name: &str, tint: f32) -> Option<krilla::color::Color> {
        use krilla::color::separation::{Color as SepColor, SeparationColorant, SeparationSpace};
        // Text As Black is black in the output's own terms, whatever the Output destination.
        if name == crate::text_black::SWATCH {
            let out = ColorOut { to_cmyk: None, to_srgb: false, ..self.color_out() };
            return self.doc.resolve_color(name, tint).map(|c| device(&c, out));
        }
        let mut n = name;
        let mut t = tint;
        for _ in 0..8 {
            let sw = self.doc.swatch(n)?;
            if sw.mixed.is_some() {
                return self.mixed_color(n, t);
            }
            match &sw.value {
                SwatchValue::None => return None,
                // [Paper] prints no ink (it knocks out what lies below); its colour is only what
                // the screen shows. Written as RGB white (`1 1 1 rg`) it would put DeviceRGB in a
                // CMYK print file.
                SwatchValue::Paper { .. } if self.for_print() => {
                    return Some(device(&Color::cmyk(0.0, 0.0, 0.0, 0.0), ColorOut { to_cmyk: None, ..self.color_out() }));
                }
                SwatchValue::Tint { base, tint: bt } => {
                    t *= bt;
                    n = base;
                }
                SwatchValue::Registration => return Some(registration(t, self.color_out())),
                SwatchValue::Color { color: _, color_type: ColorType::Spot } => {
                    // Ink Manager: an alias prints on another ink; converted inks go to process.
                    if let Some(p) = crate::inks::process_alias(&self.inks, &sw.name) {
                        // Its plate's tint, whatever the Output destination.
                        return Some(device(&crate::inks::process_tint(p, t), ColorOut { to_cmyk: None, ..self.color_out() }));
                    }
                    let (ink, process) = crate::inks::spot_output(self.doc, &self.inks, &sw.name);
                    let target =
                        self.doc.swatch(ink).filter(|w| matches!(w.value, SwatchValue::Color { color_type: ColorType::Spot, .. })).unwrap_or(sw);
                    let SwatchValue::Color { color, .. } = &target.value else { break };
                    // Into sRGB every spot prints as process: the file has no inks.
                    if process || self.srgb {
                        return Some(self.process(&designcraft_color::swatch::apply_tint(*color, t)));
                    }
                    self.sheet_spots.paint(&target.name, *color);
                    let space = SeparationSpace::new(SeparationColorant::Custom(target.name.clone()), regular(color, self.color_out()));
                    return Some(SepColor::new(q(t), space).into());
                }
                _ => break,
            }
        }
        self.doc.resolve_color(name, tint).map(|c| self.process(&c))
    }

    /// `c` as the process inks this export writes: converted as its colours are, and one that would
    /// stay RGB as the CMYK nearest to it.
    pub(crate) fn process_inks_of(&self, c: &Color) -> [f32; 4] {
        let inks = match self.color_out().resolve(c) {
            c @ (Color::Rgb { .. } | Color::Lab { .. }) => {
                let [c, m, y, k] = self.cms.to_cmyk(&c, self.cms.settings().intent);
                Color::cmyk(c, m, y, k)
            }
            inks => inks,
        };
        designcraft_color::mixed::process_equivalent(&inks)
    }

    /// Mixed ink `name` at `tint` in the inks it prints with: DeviceN, `/Separation` when that is one
    /// spot ink, DeviceCMYK when there is none. An RGB file, which has no inks, gets the colour shown.
    fn mixed_color(&self, name: &str, tint: f32) -> Option<krilla::color::Color> {
        use krilla::color::separation::{Color as SepColor, SeparationColorant, SeparationSpace};
        if self.rgb_only || self.srgb {
            return self.doc.resolve_color(name, tint).map(|c| self.process(&c));
        }
        let mut mix = crate::inks::ink_mix_with(self.doc, &self.inks, name, tint, &|c| self.process_inks_of(c))?;
        mix.spots.retain(|(_, v)| *v > 1e-6);
        let spots: Vec<(String, Color)> = mix.spots.iter().filter_map(|(n, _)| Some((n.clone(), self.spot_color(n)?))).collect();
        let process: Vec<usize> = (0..4).filter(|j| mix.process.get(*j).is_some_and(|v| *v > 1e-6)).collect();
        if let ([(n, color)], [(_, v)], true) = (spots.as_slice(), mix.spots.as_slice(), process.is_empty()) {
            self.sheet_spots.paint(n, *color);
            let space = SeparationSpace::new(SeparationColorant::Custom(n.clone()), regular(color, self.color_out()));
            return Some(SepColor::new(q(*v), space).into());
        }
        let tints = process.iter().filter_map(|j| mix.process.get(*j)).chain(mix.spots.iter().map(|(_, v)| v)).map(|v| q(*v)).collect();
        if !spots.is_empty()
            && let Some(space) = self.ink_space(&process, &spots)
            && let Some(color) = krilla::color::device_n::Color::new(tints, space)
        {
            for (n, color) in &spots {
                self.sheet_spots.paint(n, *color);
            }
            return Some(color.into());
        }
        // No spot ink prints, or more inks than one space holds.
        let [c, m, y, k] = spots
            .iter()
            .zip(&mix.spots)
            .fold(mix.process, |under, ((_, color), (_, v))| designcraft_color::mixed::fold_inks(under, self.process_inks_of(color).map(|x| x * v)));
        Some(cmyk::Color::new(q(c), q(m), q(y), q(k)).into())
    }

    /// The colour of spot swatch `name`.
    pub(crate) fn spot_color(&self, name: &str) -> Option<Color> {
        match self.doc.swatch(name).filter(|w| w.is_spot_color())?.value {
            SwatchValue::Color { color, .. } => Some(color),
            _ => None,
        }
    }

    /// A process colour in its own device space, except RGB in PDF/X-1a with a rendering intent
    /// other than relative colorimetric, or with black point compensation: converted here into
    /// CMYK with them, as the flattener would convert it relative colorimetric without.
    fn process(&self, c: &Color) -> krilla::color::Color {
        if let (Some(conversion), Color::Rgb { r, g, b }) = (&self.x1a_process, *c)
            && let Some([c, m, y, k]) = conversion.cmyk([q(r), q(g), q(b)])
        {
            return device(&Color::cmyk(c, m, y, k), self.color_out());
        }
        device(c, self.color_out())
    }
}
