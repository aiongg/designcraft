use super::common::{color_value, pct, tint_value};
use super::{Color, ColorType, Ex, GradientKind, SwatchValue, escape_id, num, swatch};
use craft_idml::model::{
    ColorDefinition, ColorGroupDefinition, ColorGroupMember, GradientDefinition, GradientStopDefinition, GraphicPart, InkDefinition,
    StrokeDefinition, TintDefinition,
};

impl<'a> Ex<'a> {
    /// A `Gradient` element. `by_value` holds the unnamed colours written for stops so far.
    fn gradient_el(
        &mut self,
        s: &designcraft_color::Swatch,
        gradient: &designcraft_color::Gradient,
        colors: &mut Vec<ColorDefinition>,
        by_value: &mut Vec<(Color, String)>,
    ) -> GradientDefinition {
        let id = self.sw(&s.name);
        let mut stops = Vec::new();
        let d = self.d;
        for (i, stop) in gradient.stops.iter().enumerate() {
            // A stop on a swatch names it. A plain color is an unnamed color: naming an equal
            // swatch would give the stop that swatch's ink and later edits.
            let named =
                stop.swatch.as_deref().filter(|n| d.swatch(n).is_some_and(|w| !matches!(w.value, SwatchValue::Gradient { .. } | SwatchValue::None)));
            let cid = match (named, by_value.iter().find(|(c, _)| *c == stop.color)) {
                (Some(n), _) => self.sw(n),
                (None, Some((_, id))) => id.clone(),
                (None, None) => {
                    let cid = format!("Color/{}", self.fresh());
                    colors.push(color_el(&cid, "$ID/", "Process", &stop.color, "Normal", (true, true, false)));
                    by_value.push((stop.color, cid.clone()));
                    cid
                }
            };
            stops.push(GradientStopDefinition {
                self_id: format!("{}GradientStop{i}", id.replace(['/', ' '], "_")),
                color_id: cid,
                location: pct(stop.offset as f64),
                midpoint: (i > 0).then(|| pct(gradient.stops[i - 1].midpoint as f64)),
            });
        }
        if gradient.stops.iter().any(|s| s.opacity < 1.0) {
            self.warnings.push(format!("gradient {}: the opacity of its stops is not written to IDML", s.name));
        }
        GradientDefinition { self_id: id, name: s.name.clone(), radial: gradient.kind == GradientKind::Radial, stops }
    }

    // ---------- Graphic.xml ----------

    /// An ink's neutral density: the export option's resolved value, else the typed one, else
    /// `default`.
    fn ink_density(&self, name: &str, default: f32) -> String {
        let d = self.opts.ink_densities.get(name).copied().or_else(|| self.d.inks.settings(name).and_then(|s| s.neutral_density)).unwrap_or(default);
        num((f64::from(d) * 1000.0).round() / 1000.0)
    }

    pub(super) fn graphic_part(&mut self) -> Vec<u8> {
        let d = self.d;
        let mut graphic = GraphicPart::default();
        // Specials (always present).
        graphic.colors.push(color_el("Color/Black", "Black", "Process", &Color::cmyk(0.0, 0.0, 0.0, 1.0), "Specialblack", (false, false, true)));
        let paper = match d.swatch(swatch::PAPER).map(|s| &s.value) {
            Some(SwatchValue::Paper { color }) => *color,
            _ => Color::cmyk(0.0, 0.0, 0.0, 0.0),
        };
        let paper = if paper == Color::WHITE { Color::cmyk(0.0, 0.0, 0.0, 0.0) } else { paper };
        graphic.colors.push(color_el("Color/Paper", "Paper", "Process", &paper, "Specialpaper", (true, false, true)));
        graphic.colors.push(color_el(
            "Color/Registration",
            "Registration",
            "Registration",
            &Color::cmyk(1.0, 1.0, 1.0, 1.0),
            "Specialregistration",
            (false, false, true),
        ));
        for (i, ink) in [("Cyan", 75), ("Magenta", 15), ("Yellow", 0), ("Black", 45)].iter().enumerate() {
            let process = craft_prepress::Process::ALL[i];
            let density = self.ink_density(ink.0, process.neutral_density());
            let self_id = format!("Ink/$ID/Process {}", ink.0);
            if !d.inks.prints(ink.0) {
                graphic.non_printing_inks.insert(self_id.clone());
            }
            graphic.inks.push(InkDefinition {
                self_id,
                name: format!("$ID/Process {}", ink.0),
                alias: None,
                angle: ink.1.to_string(),
                convert_to_process: false,
                frequency: "70".to_string(),
                neutral_density: density,
                trap_order: i + 1,
                ink_type: "Normal".to_string(),
            });
        }
        for s in &d.swatches {
            if s.is_special() || (s.mixed.is_some() && self.mixes.writes(&s.name)) {
                continue;
            }
            let id = self.sw(&s.name);
            match &s.value {
                SwatchValue::Color { color, color_type } => {
                    let model = if *color_type == ColorType::Spot { "Spot" } else { "Process" };
                    graphic.colors.push(color_el(&id, &s.name, model, color, "Normal", (true, true, true)));
                    if *color_type == ColorType::Spot {
                        // A varnish prints on its own plate, whatever its other settings say.
                        let own_plate = d.is_varnish(&s.name);
                        let alias = d.inks.aliases.iter().find(|(a, _)| *a == s.name && !own_plate).map(|(_, to)| to.clone());
                        let convert = !own_plate && (d.inks.all_to_process || d.inks.to_process.contains(&s.name));
                        let density = self.ink_density(&s.name, craft_prepress::neutral_density_from_l(color.to_lab().l));
                        let self_id = format!("Ink/{}", escape_id(&s.name));
                        if !d.inks.prints(&s.name) {
                            graphic.non_printing_inks.insert(self_id.clone());
                        }
                        graphic.inks.push(InkDefinition {
                            self_id,
                            name: s.name.clone(),
                            alias,
                            angle: "45".to_string(),
                            convert_to_process: convert,
                            frequency: "70".to_string(),
                            neutral_density: density,
                            trap_order: graphic.inks.len() + 1,
                            ink_type: "Normal".to_string(),
                        });
                    }
                }
                SwatchValue::Tint { base, tint } => {
                    // `BaseColor` names a colour, so a tint of a tint is a tint of the last one's.
                    let (base, tint) = match self.tints.get(&s.name) {
                        Some(Some((color, share))) => (color, *share),
                        _ => (base, *tint),
                    };
                    graphic.tints.push(TintDefinition { self_id: id, value: tint_value(tint), base_color: self.sw(base), name: s.name.clone() });
                }
                _ => {}
            }
        }
        let unwritten = crate::unwritten_ink_settings(d);
        if unwritten > 0 {
            self.counted.push(format!("{unwritten} ink setting(s) for inks without a swatch are not written to IDML"));
        }
        if self.mixes.reduced > 0 {
            self.warnings
                .push(format!("{} mixed ink(s) and mixed ink group(s) are written to IDML without inks that are off or missing", self.mixes.reduced));
        }
        if self.mixes.as_process > 0 {
            self.warnings.push(format!("{} mixed ink(s) without usable inks are written to IDML as process colours", self.mixes.as_process));
        }
        let varnishes = crate::varnishes(d);
        if varnishes > 0 {
            self.warnings.push(format!("{varnishes} varnish flag(s) are not written to IDML"));
        }
        let mut by_value: Vec<(Color, String)> = Vec::new();
        for s in &d.swatches {
            let SwatchValue::Gradient { gradient } = &s.value else { continue };
            graphic.gradients.push(self.gradient_el(s, gradient, &mut graphic.colors, &mut by_value));
        }
        for (gi, g) in d.color_groups.iter().enumerate() {
            let mut members = Vec::new();
            for (k, n) in g.swatches.iter().enumerate() {
                if let Some(id) = self.swatch_ids.get(n) {
                    members.push(ColorGroupMember { self_id: format!("u{gi}ColorGroupSwatch{k}"), swatch_id: id.clone() });
                }
            }
            graphic.color_groups.push(ColorGroupDefinition { self_id: format!("ColorGroup/{}", escape_id(&g.name)), name: g.name.clone(), members });
        }
        for st in &d.stroke_styles {
            let id = crate::names::custom_stroke_self(&st.name);
            let pcts = |v: &[f64]| v.iter().map(|x| num(x * 100.0)).collect::<Vec<_>>().join(" ");
            let el = match &st.kind {
                designcraft_doc::StrokeType::Stripes { bands } => {
                    let flat: Vec<f64> = bands.iter().flat_map(|(a, w)| [*a, a + w]).collect();
                    Some(StrokeDefinition::Striped { self_id: id.clone(), name: st.name.clone(), array: pcts(&flat) })
                }
                designcraft_doc::StrokeType::Dashed { pattern } => Some(StrokeDefinition::Dashed {
                    self_id: id.clone(),
                    name: st.name.clone(),
                    array: pattern.iter().map(|x| num(*x)).collect::<Vec<_>>().join(" "),
                }),
                designcraft_doc::StrokeType::Dotted => {
                    Some(StrokeDefinition::Dotted { self_id: id.clone(), name: st.name.clone(), array: "0 200".to_string() })
                }
                _ => None,
            };
            if let Some(style) = el {
                graphic.stroke_styles.push(style);
            }
        }
        for s in STROKE_STYLES {
            graphic.stroke_styles.push(StrokeDefinition::Named { self_id: format!("StrokeStyle/$ID/{s}"), name: format!("$ID/{s}") });
        }
        let mut root = graphic.to_el();
        // After the inks they name.
        let after_inks = root.children.iter().rposition(|n| matches!(n, craft_xml::Node::El(e) if e.local() == "Ink")).map_or(0, |i| i + 1);
        let rest = root.children.split_off(after_inks);
        root.children.extend(self.mixed_ink_els().into_iter().map(craft_xml::Node::El));
        root.children.extend(rest);
        let unlisted = self.unlisted_ids();
        for node in &mut root.children {
            if let craft_xml::Node::El(e) = node
                && e.attr("Self").is_some_and(|id| unlisted.contains(id))
            {
                e.set_attr("Name", "$ID/");
                e.set_attr("Visible", "false");
            }
        }
        craft_idml::part_xml(&root)
    }
}

/// Is a stroke style of this kind an element of the package? The other kinds can't be named.
pub(super) fn has_element(kind: &designcraft_doc::StrokeType) -> bool {
    use designcraft_doc::StrokeType;
    matches!(kind, StrokeType::Stripes { .. } | StrokeType::Dashed { .. } | StrokeType::Dotted)
}

/// The built-in stroke styles, which every package lists.
pub(crate) const STROKE_STYLES: &[&str] = &[
    "Triple_Stroke",
    "ThickThinThick",
    "ThinThickThin",
    "ThickThick",
    "ThickThin",
    "ThinThick",
    "ThinThin",
    "Japanese Dots",
    "White Diamond",
    "Left Slant Hash",
    "Right Slant Hash",
    "Straight Hash",
    "Wavy",
    "Canned Dotted",
    "Canned Dashed 3x2",
    "Canned Dashed 4x4",
    "Dashed",
    "Solid",
];

/// A `Color` element. `flags` is (editable, removable, visible).
fn color_el(self_id: &str, name: &str, model: &str, c: &Color, over: &str, (editable, removable, visible): (bool, bool, bool)) -> ColorDefinition {
    let (space, val) = color_value(c);
    ColorDefinition {
        self_id: self_id.to_string(),
        name: name.to_string(),
        model: model.to_string(),
        space: space.to_string(),
        value: val,
        override_kind: over.to_string(),
        editable,
        removable,
        visible,
    }
}
