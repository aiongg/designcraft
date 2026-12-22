use super::common::{color_value, pct, tint_value};
use super::{Color, ColorType, Ex, GradientKind, SwatchValue, escape_id, num, swatch};
use craft_idml::model::{
    ColorDefinition, ColorGroupDefinition, ColorGroupMember, GradientDefinition, GradientStopDefinition, GraphicPart, InkDefinition,
    StrokeDefinition, TintDefinition,
};
use designcraft_doc::inks::{TrapSlot, trap_sequence};

/// A stored setting to its three decimals, without the noise of widening the `f32`.
fn thousandths(v: f32) -> String {
    num((f64::from(v) * 1000.0).round() / 1000.0)
}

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
        thousandths(d)
    }

    /// The definition of ink `name`, a process ink's name or a spot swatch's, without its id, name
    /// and trap order. `density` is the default neutral density.
    fn ink_definition(&self, name: &str, process: bool, density: f32) -> InkDefinition {
        let inks = &self.d.inks;
        let settings = self.d.ink_settings(name);
        let frequency = settings.resolved_frequency();
        // Beside a frequency of its own, an ink's default angle is one it prints with, so it is written too.
        let screened = settings.angle.is_some() || frequency.is_some();
        let angle = if screened { settings.resolved_angle() } else { crate::unset_angle(process.then_some(name)) };
        let ink_type = settings.resolved_ink_type();
        // Neither a process ink nor a varnish, which prints on its own plate whatever its other settings say.
        let converts = !process && !settings.varnish;
        let alias = inks
            .aliases
            .iter()
            // Of two aliases of one ink, output follows the last.
            .rfind(|(a, _)| converts && inks.uses_aliases() && a == name)
            .map(|(_, to)| if designcraft_doc::is_process_ink(to) { format!("$ID/Process {to}") } else { to.clone() });
        InkDefinition {
            self_id: String::new(),
            name: String::new(),
            alias,
            angle: thousandths(angle),
            convert_to_process: converts && (inks.all_to_process || inks.to_process.iter().any(|n| n == name)),
            frequency: thousandths(frequency.unwrap_or(crate::UNSET_FREQUENCY)),
            neutral_density: self.ink_density(name, density),
            trap_order: 0,
            ink_type: crate::INK_TYPES.iter().find(|(_, t)| *t == ink_type).map_or("Normal", |(n, _)| *n).to_string(),
        }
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
        // Each definition's ink, for the trap orders.
        let mut listed: Vec<&str> = Vec::new();
        for process in craft_prepress::Process::ALL {
            let name = process.name();
            let id = format!("$ID/Process {name}");
            let self_id = format!("Ink/{id}");
            if !d.inks.prints(name) {
                graphic.non_printing_inks.insert(self_id.clone());
            }
            graphic.inks.push(InkDefinition { self_id, name: id, ..self.ink_definition(name, true, process.neutral_density()) });
            listed.push(name);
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
                        let density = craft_prepress::neutral_density_from_l(color.to_lab().l);
                        let self_id = format!("Ink/{}", escape_id(&s.name));
                        if !d.inks.prints(&s.name) {
                            graphic.non_printing_inks.insert(self_id.clone());
                        }
                        graphic.inks.push(InkDefinition { self_id, name: s.name.clone(), ..self.ink_definition(&s.name, false, density) });
                        listed.push(&s.name);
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
        // Every definition has a number, inks that print on no plate of their own too.
        let slots: Vec<TrapSlot> =
            listed.iter().map(|n| TrapSlot { own_plate: true, stored: d.inks.settings(n).and_then(|s| s.trap_sequence) }).collect();
        for (ink, order) in graphic.inks.iter_mut().zip(trap_sequence(&slots)) {
            ink.trap_order = order.unwrap_or(1) as usize;
        }
        let unused = crate::unwritten_aliases(d);
        if unused > 0 {
            let why = if d.inks.all_to_process { "All Spots to Process is on" } else { "Use Ink Aliases is off" };
            self.warnings.push(format!("{unused} ink alias(es) not used while {why} are not written to IDML"));
        }
        if d.inks.use_lab_for_spots {
            self.warnings.push("Use Standard Lab Values For Spots is not written to IDML".into());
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
