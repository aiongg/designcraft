use designcraft_doc::inks::{InkType, checked_angle, checked_frequency};

use super::frame::{Prefs, text_frame_options};
use super::{
    Color, ColorType, El, Gradient, GradientKind, GradientStop, HashMap, HashSet, Importer, Styles, Swatch, SwatchValue, TextFrameOptions,
    TopLevelNode, names, swatch,
};

/// The highest trap order read: an ink set holds no more inks.
const MAX_TRAP_ORDER: u32 = 65_536;

/// Names given out once each: a repeated one is numbered from 2.
#[derive(Default)]
pub(super) struct UniqueNames {
    taken: HashSet<String>,
    /// The number to try next for a repeated name.
    next: HashMap<String, usize>,
}

impl UniqueNames {
    pub(super) fn take(&mut self, name: String) -> String {
        if self.taken.insert(name.clone()) {
            return name;
        }
        // Resume after the last number given to this name, so N duplicates cost O(N), not O(N^2).
        let from = self.next.get(&name).copied().unwrap_or(2);
        let free = (from..).map(|i| (i, format!("{name} {i}"))).find(|(_, n)| !self.taken.contains(n));
        let (i, free) = free.unwrap_or_else(|| (from, name.clone()));
        self.next.insert(name, i.saturating_add(1));
        self.taken.insert(free.clone());
        free
    }
}

/// `Cyan` for the name of a process ink's `Ink`, which InDesign writes `$ID/Process Cyan`. Without `$ID/`, a
/// spot swatch of that name is a spot ink.
pub(super) fn process_ink_name<'a>(name: &'a str, is_spot: &dyn Fn(&str) -> bool) -> Option<&'a str> {
    let reserved = name.strip_prefix("$ID/");
    let raw = reserved.unwrap_or(name);
    raw.strip_prefix("Process ").filter(|p| designcraft_doc::is_process_ink(p) && (reserved.is_some() || !is_spot(raw)))
}

impl<'r> Importer<'r> {
    // ---------- swatches ----------

    pub(super) fn color_of(e: &craft_idml::model::Swatch) -> Option<(Color, ColorType)> {
        let v = e.color_value();
        let c = match e.space() {
            craft_idml::model::ColorSpace::Rgb if v.len() >= 3 => Color::rgb((v[0] / 255.0) as f32, (v[1] / 255.0) as f32, (v[2] / 255.0) as f32),
            craft_idml::model::ColorSpace::Lab if v.len() >= 3 => {
                Color::lab((v[0] as f32).clamp(0.0, 100.0), (v[1] as f32).clamp(-128.0, 127.0), (v[2] as f32).clamp(-128.0, 127.0))
            }
            _ if v.len() >= 4 => Color::cmyk((v[0] / 100.0) as f32, (v[1] / 100.0) as f32, (v[2] / 100.0) as f32, (v[3] / 100.0) as f32),
            _ => return None,
        };
        // Huge values (1e300) overflow `f32` to infinity.
        let parts = match c {
            Color::Rgb { r, g, b } => [r, g, b, 0.0],
            Color::Cmyk { c, m, y, k } => [c, m, y, k],
            Color::Gray { k } => [k, 0.0, 0.0, 0.0],
            Color::Lab { l, a, b } => [l, a, b, 0.0],
        };
        if !parts.iter().all(|v| v.is_finite()) {
            return None;
        }
        let ty = if e.spot() { ColorType::Spot } else { ColorType::Process };
        Some((c, ty))
    }

    /// Custom stroke styles.
    fn read_stroke_styles(&mut self, top: &[TopLevelNode]) {
        let top: Vec<_> = top.iter().map(TopLevelNode::to_el).collect();
        for e in craft_idml::model::stroke_styles(&top) {
            let (Some(id), Some(name)) = (e.values.self_id(), e.values.name()) else { continue };
            let kind = match e.kind {
                craft_idml::model::StrokeStyleKind::Striped => designcraft_doc::StrokeType::Stripes {
                    bands: e.stripe_array().as_chunks::<2>().0.iter().map(|c| (c[0] / 100.0, (c[1] - c[0]) / 100.0)).collect(),
                },
                craft_idml::model::StrokeStyleKind::Dashed => designcraft_doc::StrokeType::Dashed { pattern: e.dash_array() },
                craft_idml::model::StrokeStyleKind::Dotted => designcraft_doc::StrokeType::Dotted,
            };
            let _ = id;
            self.stroke_styles.push(designcraft_doc::StrokeStyleDef { name: name.to_string(), kind });
        }
    }

    /// Ink Manager settings: inks converted to process, ink aliases, neutral densities, the print
    /// flag, trapping types and order, and screens. `swatches` are the imported colour swatches: a spot swatch named `Process Cyan`
    /// keeps its own ink. Every in-range spot density is kept; the engine drops those equal to the
    /// default it computes through the working CMYK space, and trap orders equal to an ink's place.
    fn read_inks(&mut self, top: &[TopLevelNode], swatches: &[(String, Swatch)]) {
        let model_top: Vec<_> = top.iter().map(TopLevelNode::to_el).collect();
        let is_spot = |name: &str| swatches.iter().any(|(_, s)| s.name == name && s.is_spot_color());
        let inks = craft_idml::model::inks(&model_top);
        let trap_order = |e: &craft_idml::model::Ink| {
            e.values.get("TrapOrder").and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| (1..=MAX_TRAP_ORDER).contains(n))
        };
        // Inks numbered as they are listed: nobody changed the order.
        let reordered = inks.iter().enumerate().any(|(i, e)| trap_order(e).is_some_and(|n| n as usize != i + 1));
        for e in inks {
            let Some(full) = e.name() else { continue };
            let process = process_ink_name(full, &is_spot);
            // Any other `$ID/` name is the application's own, unless a spot swatch has it.
            let name = process.unwrap_or(full);
            if name.is_empty() || (process.is_none() && full.starts_with("$ID/") && !is_spot(full)) {
                continue;
            }
            if process.is_none() {
                if e.convert_to_process() {
                    self.inks.to_process.push(name.to_string());
                }
                if let Some(a) = e.alias().filter(|a| !a.is_empty() && *a != name) {
                    let bare = a.strip_prefix("$ID/").unwrap_or(a);
                    let ink = bare.strip_prefix("Process ").filter(|p| designcraft_doc::is_process_ink(p) && (bare != a || !is_spot(a)));
                    if let Some(to) = ink.or((bare == a || is_spot(a)).then_some(a)) {
                        self.inks.aliases.push((name.to_string(), to.to_string()));
                    }
                }
            }
            let default = process.and_then(|p| craft_prepress::Process::ALL.into_iter().find(|q| q.name() == p)).map(|p| p.neutral_density());
            let density = e
                .values
                .get("NeutralDensity")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .and_then(craft_prepress::checked_neutral_density)
                .filter(|d| default.is_none_or(|def| (d - def).abs() > 0.0005));
            let print = e.values.get("PrintInk") != Some("false");
            let number = |key: &str| e.values.get(key).and_then(|v| v.trim().parse::<f64>().ok());
            // Transparent doesn't make an ink a varnish: die lines have that type too.
            let ink_type = e.values.get("InkType").and_then(|v| crate::INK_TYPES.iter().find(|(n, _)| *n == v)).map(|(_, t)| *t);
            let frequency = number("Frequency").and_then(checked_frequency).filter(|f| *f != crate::UNSET_FREQUENCY);
            // The angle every package holds for an unset ink was set all the same when the frequency beside it was.
            let angle = number("Angle").and_then(checked_angle).filter(|a| frequency.is_some() || *a != crate::unset_angle(process));
            // An order alone doesn't list an ink that has no swatch.
            let set = density.is_some() || !print || angle.is_some() || frequency.is_some() || ink_type.is_some_and(|t| t != InkType::default());
            let order = trap_order(&e).filter(|_| reordered && (set || process.is_some() || is_spot(name)));
            self.inks.set(name, |s| {
                s.neutral_density = density;
                s.print = print;
                s.ink_type = ink_type;
                s.angle = angle;
                s.frequency = frequency;
                s.trap_sequence = order;
            });
        }
    }

    pub(super) fn graphics(&mut self, top: &[TopLevelNode]) {
        let model_top: Vec<_> = top.iter().map(TopLevelNode::to_el).collect();
        let swatches = craft_idml::model::swatches(&model_top);
        let mut order: Vec<(String, Swatch)> = Vec::new();
        // Colours.
        for e in swatches.iter().filter(|e| e.kind == craft_idml::model::SwatchKind::Color) {
            let Some(id) = e.values.self_id() else { continue };
            let Some((c, ty)) = Self::color_of(e) else { continue };
            match id {
                "Color/Paper" => {
                    if let Some(s) = self.swatches.iter_mut().find(|s| s.name == swatch::PAPER) {
                        s.value = SwatchValue::Paper { color: if c == Color::cmyk(0.0, 0.0, 0.0, 0.0) { Color::WHITE } else { c } };
                    }
                    continue;
                }
                "Color/Black" | "Color/Registration" => continue,
                _ => {}
            }
            let name = e.values.name().unwrap_or("");
            if !e.values.visible() || name.is_empty() || name == "$ID/" || e.values.get("Model") == Some("Registration") {
                self.hidden_colors.insert(id.to_string(), c);
                continue;
            }
            let named = !name.starts_with("C=") && !name.starts_with("R=") && !name.starts_with("L=");
            self.swatch_names.insert(id.to_string(), name.to_string());
            order.push((
                id.to_string(),
                Swatch {
                    name: name.to_string(),
                    value: SwatchValue::Color { color: c, color_type: ty },
                    locked: false,
                    named,
                    hidden: false,
                    overprint: false,
                    imported: false,
                    mixed: None,
                },
            ));
        }
        // Mixed inks (after colours, whose spot inks they hold).
        let mixed = self.read_mixed_inks(&model_top, &swatches, &order);
        order.extend(mixed.listed);
        // Tints (after colours: they reference them).
        for e in swatches.iter().filter(|e| e.kind == craft_idml::model::SwatchKind::Tint) {
            let Some(id) = e.values.self_id() else { continue };
            let base = e.base_color().map(|b| self.swatch_ref(b)).unwrap_or_else(|| swatch::BLACK.to_string());
            let t = e.tint_value().unwrap_or(100.0);
            let given = e.values.name().filter(|n| e.values.visible() && !n.is_empty() && *n != "$ID/");
            let sw = Swatch {
                name: given.map_or_else(|| format!("{base} {}%", names::num(t)), str::to_string),
                value: SwatchValue::Tint { base, tint: (t / 100.0) as f32 },
                locked: false,
                named: true,
                hidden: false,
                overprint: false,
                imported: false,
                mixed: None,
            };
            if given.is_none() {
                self.hidden_swatches.insert(id.to_string(), sw);
            } else {
                self.swatch_names.insert(id.to_string(), sw.name.clone());
                order.push((id.to_string(), sw));
            }
        }
        self.read_stroke_styles(top);
        self.read_inks(top, &order);
        for e in swatches.iter().filter(|e| e.kind == craft_idml::model::SwatchKind::Gradient) {
            let Some(id) = e.values.self_id() else { continue };
            let mut stops: Vec<GradientStop> = Vec::new();
            for s in e.stops_in_order() {
                let r = s.color.as_deref();
                let c = r.map_or(Color::BLACK, |r| mixed.colors.get(r).copied().unwrap_or_else(|| self.color_for_ref(r, &order)));
                // A stop on a named swatch (a spot, a tint, [Paper]), an unnamed tint or an unnamed
                // mixed ink keeps it for its inks; unnamed colors stay plain. The id becomes the
                // swatch's name in `name_stops`, once repeated names are numbered.
                let inked = |r: &str| self.hidden_swatches.get(r).is_some_and(|w| !matches!(w.value, SwatchValue::Gradient { .. }));
                let swatch = r.filter(|r| self.swatch_names.get(*r).is_some_and(|n| n != swatch::NONE) || inked(r)).map(str::to_string);
                let loc = s.location.unwrap_or(0.0) / 100.0;
                if let (Some(prev), Some(m)) = (stops.last_mut(), s.midpoint) {
                    prev.midpoint = (m / 100.0) as f32;
                }
                stops.push(GradientStop { swatch, ..GradientStop::new(loc as f32, c) });
            }
            let kind = if e.radial() { GradientKind::Radial } else { GradientKind::Linear };
            let unnamed = !e.values.visible() || e.values.name().is_none_or(|n| n.is_empty() || n == "$ID/");
            let name = if unnamed { "Gradient".to_string() } else { e.values.name().unwrap_or_default().to_string() };
            let sw = Swatch {
                name,
                value: SwatchValue::Gradient { gradient: Gradient { kind, stops } },
                locked: false,
                named: !unnamed,
                hidden: false,
                overprint: false,
                imported: false,
                mixed: None,
            };
            if unnamed {
                // Unnamed gradients become swatches only when something uses them.
                self.hidden_swatches.insert(id.to_string(), sw);
            } else {
                self.swatch_names.insert(id.to_string(), sw.name.clone());
                order.push((id.to_string(), sw));
            }
        }
        // Panel order from the root colour group.
        let groups = craft_idml::model::color_groups(&model_top);
        let mut group_order: HashMap<&str, usize> = HashMap::new();
        for id in groups.iter().filter(|g| g.is_root()).flat_map(|g| g.members()) {
            let next = group_order.len();
            group_order.entry(id).or_insert(next);
        }
        if !group_order.is_empty() {
            order.sort_by_key(|(id, _)| group_order.get(id.as_str()).copied().unwrap_or(usize::MAX));
        }
        let mut names = UniqueNames::default();
        for s in &self.swatches {
            names.take(s.name.clone());
        }
        let first_new = self.swatches.len();
        for (id, mut s) in order {
            let name = names.take(s.name.clone());
            if name != s.name {
                self.swatch_names.insert(id, name.clone());
                s.name = name;
            }
            self.swatches.push(s);
        }
        self.name_mixed_inks();
        for i in first_new..self.swatches.len() {
            let gradient = self.swatches.get(i).filter(|w| matches!(w.value, SwatchValue::Gradient { .. }));
            let Some(mut value) = gradient.map(|w| w.value.clone()) else { continue };
            self.name_stops(&mut value);
            if let Some(w) = self.swatches.get_mut(i) {
                w.value = value;
            }
        }
        // Colour groups other than the root one become Swatches panel folders. A file may give two
        // groups one name or list a swatch in both.
        let incoming = groups.iter().filter(|g| !g.is_root()).map(|g| {
            let members = g.members().into_iter().filter_map(|r| self.swatch_names.get(r).cloned()).collect();
            (g.values.name().unwrap_or_default().to_string(), members)
        });
        designcraft_doc::SwatchList { swatches: &mut self.swatches, groups: &mut self.color_groups, mixed_groups: &mut Vec::new() }
            .adopt_groups(incoming);
    }

    /// Puts the names of the swatches that a gradient's stops are on in place of their ids. One that isn't
    /// listed becomes a swatch here.
    fn name_stops(&mut self, value: &mut SwatchValue) {
        let SwatchValue::Gradient { gradient } = value else { return };
        for stop in &mut gradient.stops {
            stop.swatch = stop.swatch.take().map(|id| self.swatch_ref(&id));
        }
    }

    fn color_for_ref(&self, r: &str, pending: &[(String, Swatch)]) -> Color {
        if let Some(c) = self.hidden_colors.get(r) {
            return *c;
        }
        match r {
            "Color/Black" => return Color::cmyk(0.0, 0.0, 0.0, 1.0),
            "Color/Paper" => return Color::WHITE,
            "Color/Registration" => return Color::cmyk(1.0, 1.0, 1.0, 1.0),
            _ => {}
        }
        if let Some(s) = pending.iter().find(|(id, _)| id == r).map(|(_, s)| s).or_else(|| self.hidden_swatches.get(r)) {
            match &s.value {
                SwatchValue::Color { color, .. } => return *color,
                SwatchValue::Tint { base, tint } => {
                    let mut all: Vec<Swatch> = self.swatches.clone();
                    all.extend(pending.iter().map(|(_, s)| s.clone()));
                    return designcraft_color::swatch::resolve(&all, base, *tint).unwrap_or(Color::BLACK);
                }
                _ => {}
            }
        }
        Color::BLACK
    }

    /// A `TextFramePreference`, with its column rule colour resolved to a swatch.
    pub(super) fn frame_options(&mut self, prefs: &[&El]) -> TextFrameOptions {
        let mut o = text_frame_options(prefs);
        if let Some(r) = Prefs(prefs).prop("ColumnRuleStrokeColor") {
            o.column_rule_color = self.swatch_ref(&r);
        }
        o
    }

    /// A swatch reference (Self id) → our swatch name; unnamed colours become value-named swatches.
    pub(super) fn swatch_ref(&mut self, r: &str) -> String {
        if let Some(n) = self.swatch_names.get(r) {
            return n.clone();
        }
        if r == "n" || r.is_empty() {
            return swatch::NONE.into();
        }
        if let Some(mut sw) = self.hidden_swatches.remove(r) {
            // Unnamed mixed inks of the same parts are one swatch, as unnamed colours are.
            let held = self.swatches.iter().find(|s| sw.mixed.is_some() && !s.named && s.mixed == sw.mixed);
            if let Some(name) = held.map(|s| s.name.clone()) {
                self.swatch_names.insert(r.to_string(), name.clone());
                return name;
            }
            self.name_stops(&mut sw.value);
            sw.name = Styles::unique_name(|n| self.swatches.iter().any(|s| s.name == n), &sw.name);
            self.swatch_names.insert(r.to_string(), sw.name.clone());
            let name = sw.name.clone();
            self.unlisted_swatches.push(name.clone());
            self.swatches.push(sw);
            return name;
        }
        if let Some(c) = self.hidden_colors.get(r).copied() {
            let name = match c {
                Color::Cmyk { c, m, y, k } => designcraft_color::swatch::cmyk_name(c, m, y, k),
                Color::Rgb { r, g, b } => format!("R={} G={} B={}", (r * 255.0).round(), (g * 255.0).round(), (b * 255.0).round()),
                Color::Gray { k } => format!("K={}", (k * 100.0).round()),
                Color::Lab { .. } => designcraft_color::swatch::value_name(c),
            };
            // A swatch named by its value that holds this colour, whatever its number; one that only has the name is
            // another colour.
            let holds = |s: &&Swatch| match s.value {
                SwatchValue::Color { color, color_type: ColorType::Process } => !s.named && !s.locked && swatch::same_unnamed(color, c),
                _ => false,
            };
            let held = self.swatches.iter().find(holds).map(|s| s.name.clone());
            let name = match held {
                Some(name) => name,
                None => {
                    let name = Styles::unique_name(|n| self.swatches.iter().any(|s| s.name == n), &name);
                    self.unlisted_swatches.push(name.clone());
                    self.swatches.push(Swatch {
                        name: name.clone(),
                        value: SwatchValue::Color { color: c, color_type: ColorType::Process },
                        locked: false,
                        named: false,
                        hidden: false,
                        overprint: false,
                        imported: false,
                        mixed: None,
                    });
                    name
                }
            };
            self.swatch_names.insert(r.to_string(), name.clone());
            return name;
        }
        swatch::NONE.into()
    }
}
