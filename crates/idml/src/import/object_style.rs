use designcraft_geom::corners::Corner;

use super::values::{finite, tint};
use designcraft_doc::{Bevel, BevelDirection, BevelStyle, BevelTechnique, GlowTechnique, InnerGlow, InnerShadow, OuterGlow, Satin};

use super::{DirectionalFeather, DropShadow, Effects, El, GradientFeather, Importer, Stroke, names};
use designcraft_doc::{DirectionalShape, FEATHER_STOPS, FeatherStop};

/// The four corners of a paragraph border or shading (`prefix` `ParagraphBorder` /
/// `ParagraphShading`), or an object style (no prefix): top left, top right, bottom right,
/// bottom left. Unset when none is given.
pub(super) fn corners(e: &El, prefix: &str) -> Option<[Corner; 4]> {
    corners_in(&[e], prefix)
}

/// [`corners`] over `levels` (an object style, then the styles it is based on): each corner's
/// shape and size from the first level that gives it.
pub(super) fn corners_in(levels: &[&El], prefix: &str) -> Option<[Corner; 4]> {
    let keys = ["TopLeft", "TopRight", "BottomRight", "BottomLeft"];
    // An object style (no prefix) may give all four with the legacy `CornerOption` /
    // `CornerRadius`; at each level a per-corner attribute wins over it, as for page items.
    let legacy = |e: &El, what: &str| if prefix.is_empty() { e.prop(&format!("Corner{what}")) } else { None };
    let shapes = keys.map(|n| levels.iter().find_map(|e| e.prop(&format!("{prefix}{n}CornerOption")).or_else(|| legacy(e, "Option"))));
    let sizes = keys.map(|n| {
        levels
            .iter()
            .find_map(|e| e.num(&format!("{prefix}{n}CornerRadius")).or_else(|| legacy(e, "Radius").and_then(|v| v.trim().parse::<f64>().ok())))
    });
    if shapes.iter().all(Option::is_none) && sizes.iter().all(Option::is_none) {
        return None;
    }
    let mut out = [Corner::default(); 4];
    for (c, (shape, size)) in out.iter_mut().zip(shapes.iter().zip(sizes)) {
        c.shape = shape.as_deref().map_or(designcraft_geom::corners::CornerShape::None, |s| names::corner_in(s.trim()));
        c.size = size.filter(|v| v.is_finite()).map_or(12.0, |v| v.max(0.0));
    }
    Some(out)
}

impl<'r> Importer<'r> {
    /// An item's object style chain: its applied style, the styles that one is based on, then
    /// `[None]` (cycle-safe).
    pub(super) fn object_style_chain(&self, e: &El) -> Vec<El> {
        let model = crate::xml::to_craft(e);
        let styles: Vec<_> = self.object_els.values().map(crate::xml::to_craft).collect();
        let values = craft_idml::model::Values::of(&model);
        let reference = values.get("AppliedObjectStyle");
        craft_idml::model::ObjectStyleStack::from_styles(&styles, reference, true).styles().iter().cloned().map(crate::xml::from_craft).collect()
    }

    /// Object style `id` and the styles it is based on, nearest first (cycle-safe, at most 16).
    /// The item's child element `name` laid over the same element of each style in its object style
    /// chain: attributes and nested elements merge one by one, nearer levels winning. IDML writes on an
    /// item only the values that differ from its style. Effects whose category the applied style turns
    /// off (`ObjectStyle*EffectsCategorySettings`) come from the item alone. The stops of a gradient feather are one
    /// value: the nearest level that has any gives them all.
    pub(super) fn with_style(&self, e: &El, name: &str) -> Option<El> {
        let model = crate::xml::to_craft(e);
        let styles: Vec<_> = self.object_els.values().map(crate::xml::to_craft).collect();
        let values = craft_idml::model::Values::of(&model);
        let reference = values.get("AppliedObjectStyle");
        let stack = craft_idml::model::ObjectStyleStack::from_styles(&styles, reference, true);
        let mut merged = stack.merged_child(&model, name)?;
        take_nearest_stops(&mut merged, std::iter::once(&model).chain(stack.styles()).filter_map(|level| level.child(craft_xml::Local(name))));
        Some(crate::xml::from_craft(merged))
    }

    /// Reads the drop shadow, feather, gradient feather and directional feather of a
    /// `TransparencySetting` into `fx`.
    pub(super) fn effects_in(&mut self, t: &El, fx: &mut Effects) {
        let settings = craft_idml::model::TransparencySetting::from_el(&crate::xml::to_craft(t));
        self.effects_from_model(&settings, t, fx);
    }

    pub(super) fn effects_from_model(&mut self, settings: &craft_idml::model::TransparencySetting, raw: &El, fx: &mut Effects) {
        // For the attributes the model of these settings leaves out.
        let raw_num = |setting: &str, attr: &str| raw.find(setting).and_then(|e| e.num(attr)).unwrap_or(0.0);
        let raw_percent = |setting: &str, attr: &str| raw_num(setting, attr).clamp(0.0, 100.0);
        if let Some(ds) = settings.drop_shadow.as_ref() {
            fx.drop_shadow = self.drop_shadow_from_model(ds, raw.find("DropShadowSetting"));
        }
        // The model leaves out the effects' noise.
        let noise = |setting: &str| raw.find(setting).and_then(|e| e.num("Noise")).map_or(0.0, |n| n.clamp(0.0, 100.0));
        if let Some(f) = settings.feather.as_ref().filter(|f| f.mode.as_deref().is_some_and(|m| m != "None")) {
            fx.feather = f.width.unwrap_or(9.0);
            fx.feather_options.noise = noise("FeatherSetting");
            fx.feather_options.choke = finite(f.choke_amount).unwrap_or(0.0).clamp(0.0, 100.0);
            fx.feather_options.corners = f.corner_type.as_deref().map(names::feather_corners_in).unwrap_or_default();
        }
        if let Some(g) = settings.gradient_feather.as_ref().filter(|g| g.applied) {
            let stops = gradient_feather_stops(raw);
            if stops.len() > *FEATHER_STOPS.end() {
                self.warn_once(format!("a gradient feather with {} stops is read with {}", stops.len(), FEATHER_STOPS.end()));
            }
            fx.gradient_feather = gradient_feather_in(g, stops);
        }
        if let Some(df) = settings.directional_feather.as_ref().filter(|df| df.applied) {
            let w = |value| finite(value).unwrap_or(0.0).max(0.0);
            const SETTING: &str = "DirectionalFeatherSetting";
            let given = raw.find(SETTING).and_then(|e| e.get("FollowShapeMode"));
            let shape = given.map_or(Some(DirectionalShape::FirstEdgeOnly), names::directional_shape_in).unwrap_or_else(|| {
                self.warn_once(format!("Directional Feather shape `{}` is not known; read as First Edge Only", given.unwrap_or_default()));
                DirectionalShape::FirstEdgeOnly
            });
            fx.directional_feather = DirectionalFeather {
                on: true,
                widths: df.widths.map(w),
                noise: raw_percent(SETTING, "Noise"),
                choke: raw_percent(SETTING, "ChokeAmount"),
                shape,
                angle: designcraft_doc::wrap_angle(raw_num(SETTING, "Angle")),
            };
        }
        // Missing attributes take InDesign's defaults, which the model's defaults follow.
        let opacity = |o: Option<f64>, def: f32| finite(o).map_or(def, |o| (o / 100.0).clamp(0.0, 1.0) as f32);
        let len = |v: Option<f64>, def: f64| finite(v).map_or(def, |v| v.max(0.0));
        let percent = |v: Option<f64>, def: f64| finite(v).map_or(def, |v| v.clamp(0.0, 100.0));
        let mode = |m: Option<&str>, def| m.map_or(def, names::blend_in);
        let technique = |t: Option<&str>| match t {
            Some("Precise") => GlowTechnique::Precise,
            _ => GlowTechnique::Softer,
        };
        if let Some(s) = settings.inner_shadow.as_ref().filter(|s| s.applied) {
            let def = InnerShadow::default();
            fx.inner_shadow = InnerShadow {
                on: true,
                color: s.color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.color, |c| self.swatch_ref(c)),
                opacity: opacity(s.opacity, def.opacity),
                angle: finite(s.angle).unwrap_or(def.angle),
                global_light: s.use_global_light.unwrap_or(def.global_light),
                distance: len(s.distance, def.distance),
                size: len(s.size, def.size),
                choke: percent(s.choke_amount, def.choke),
                mode: mode(s.blend_mode.as_deref(), def.mode),
                noise: noise("InnerShadowSetting"),
            };
        }
        if let Some(g) = settings.outer_glow.as_ref().filter(|g| g.applied) {
            let def = OuterGlow::default();
            if let Some(t) = g.technique.as_deref().filter(|t| !matches!(*t, "Softer" | "Precise")) {
                self.warn_once(format!("Outer Glow technique `{t}` is unknown; read as Softer"));
            }
            fx.outer_glow = OuterGlow {
                on: true,
                color: g.color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.color, |c| self.swatch_ref(c)),
                opacity: opacity(g.opacity, def.opacity),
                size: len(g.size, def.size),
                spread: percent(g.spread, def.spread),
                mode: mode(g.blend_mode.as_deref(), def.mode),
                technique: technique(g.technique.as_deref()),
                noise: noise("OuterGlowSetting"),
            };
        }
        if let Some(g) = settings.inner_glow.as_ref().filter(|g| g.applied) {
            let def = InnerGlow::default();
            fx.inner_glow = InnerGlow {
                on: true,
                color: g.color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.color, |c| self.swatch_ref(c)),
                opacity: opacity(g.opacity, def.opacity),
                size: len(g.size, def.size),
                choke: percent(g.spread, def.choke),
                center: g.source.as_deref() == Some("CenterSourced"),
                mode: mode(g.blend_mode.as_deref(), def.mode),
                technique: technique(g.technique.as_deref()),
                noise: noise("InnerGlowSetting"),
            };
        }
        if let Some(b) = settings.bevel_and_emboss.as_ref().filter(|b| b.applied) {
            let def = Bevel::default();
            let style = match b.style.as_deref() {
                None | Some("InnerBevel") => BevelStyle::InnerBevel,
                Some("OuterBevel") => BevelStyle::OuterBevel,
                Some("Emboss") => BevelStyle::Emboss,
                Some("PillowEmboss") => BevelStyle::PillowEmboss,
                Some(style) => {
                    self.warn_once(format!("Bevel and Emboss style `{style}` is unknown; read as Inner Bevel"));
                    BevelStyle::InnerBevel
                }
            };
            // The model of these values leaves out the other settings.
            let el = raw.find("BevelAndEmbossSetting");
            let given = |name: &str| el.and_then(|e| e.prop(name)).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            fx.bevel = Bevel {
                on: true,
                size: len(b.size, def.size),
                depth: len(b.depth, def.depth),
                angle: finite(b.angle).unwrap_or(def.angle),
                global_light: b.use_global_light.unwrap_or(def.global_light),
                highlight: b.highlight_color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.highlight, |c| self.swatch_ref(c)),
                highlight_opacity: opacity(b.highlight_opacity, def.highlight_opacity),
                shadow: b.shadow_color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.shadow, |c| self.swatch_ref(c)),
                shadow_opacity: opacity(b.shadow_opacity, def.shadow_opacity),
                altitude: el.and_then(|e| e.num("Altitude")).map_or(def.altitude, |a| a.clamp(0.0, 90.0)),
                technique: match given("Technique").as_deref() {
                    Some("ChiselHard") => BevelTechnique::ChiselHard,
                    Some("ChiselSoft") => BevelTechnique::ChiselSoft,
                    None | Some("SmoothContour") => BevelTechnique::Smooth,
                    Some(other) => {
                        self.warn_once(format!("Bevel and Emboss technique `{other}` is unknown; read as Smooth"));
                        BevelTechnique::Smooth
                    }
                },
                style,
                direction: match given("Direction").as_deref() {
                    None | Some("Up") => BevelDirection::Up,
                    Some("Down") => BevelDirection::Down,
                    Some(other) => {
                        self.warn_once(format!("Bevel and Emboss direction `{other}` is unknown; read as Up"));
                        BevelDirection::Up
                    }
                },
                soften: el.and_then(|e| e.num("Soften")).map_or(def.soften, |v| v.clamp(0.0, designcraft_doc::MAX_SOFTEN)),
                highlight_mode: mode(given("HighlightBlendMode").as_deref(), def.highlight_mode),
                shadow_mode: mode(given("ShadowBlendMode").as_deref(), def.shadow_mode),
            };
        }
        if let Some(s) = settings.satin.as_ref().filter(|s| s.applied) {
            let def = Satin::default();
            fx.satin = Satin {
                on: true,
                color: s.color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.color, |c| self.swatch_ref(c)),
                opacity: opacity(s.opacity, def.opacity),
                angle: finite(s.angle).unwrap_or(def.angle),
                distance: len(s.distance, def.distance),
                size: len(s.size, def.size),
                invert: s.invert_effect.unwrap_or(def.invert),
                mode: mode(s.blend_mode.as_deref(), def.mode),
            };
        }
        for angle in [&mut fx.drop_shadow.angle, &mut fx.inner_shadow.angle, &mut fx.bevel.angle, &mut fx.satin.angle, &mut fx.gradient_feather.angle]
        {
            *angle = designcraft_doc::wrap_angle(*angle);
        }
    }

    /// Adds `w` to the import warnings unless it is there already.
    fn warn_once(&mut self, w: String) {
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    /// An object style's drop shadow and feather. Each is read when the effects category turns it
    /// on (without category settings: when its setting is on), from the nearest style in the
    /// BasedOn chain that has the setting. `None` when the style sets neither.
    pub(super) fn style_effects(&mut self, e: &El) -> Option<Effects> {
        let model = crate::xml::to_craft(e);
        let mut styles: Vec<_> = self.object_els.values().map(crate::xml::to_craft).collect();
        let reference = craft_idml::model::Values::of(&model).self_id().map(str::to_owned);
        if !styles.iter().any(|style| craft_idml::model::Values::of(style).self_id() == reference.as_deref()) {
            styles.push(model.clone());
        }
        let stack = craft_idml::model::ObjectStyleStack::from_styles(&styles, reference.as_deref(), false);
        // Frames take these effects from the style's settings; the style itself keeps only its
        // drop shadow and feather.
        let merged = stack.merged_child(&craft_idml::El::new("ObjectStyle"), "TransparencySetting");
        if let Some(t) = &merged {
            let s = craft_idml::model::TransparencySetting::from_el(t);
            let applied = [
                ("Inner Shadow", s.inner_shadow.is_some_and(|v| v.applied)),
                ("Outer Glow", s.outer_glow.is_some_and(|v| v.applied)),
                ("Inner Glow", s.inner_glow.is_some_and(|v| v.applied)),
                ("Bevel and Emboss", s.bevel_and_emboss.is_some_and(|v| v.applied)),
                ("Satin", s.satin.is_some_and(|v| v.applied)),
                ("Directional Feather", s.directional_feather.as_ref().is_some_and(|v| v.applied)),
                ("Gradient Feather", s.gradient_feather.as_ref().is_some_and(|v| v.applied)),
            ];
            let lost: Vec<&str> = applied.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
            if !lost.is_empty() {
                let name = craft_idml::model::Values::of(&model).get("Name").or(reference.as_deref()).unwrap_or("(unnamed)").to_owned();
                self.warnings.push(format!("object style {name}: {} are kept on its frames but not in the style", lost.join(", ")));
            }
        }
        let cat = stack.merged_child(&craft_idml::El::new("ObjectStyle"), "ObjectStyleObjectEffectsCategorySettings").map(crate::xml::from_craft);
        let cat_enabled = |attr: &str| cat.as_ref().and_then(|c| c.boolean(attr)).unwrap_or(true);
        let merged_el = merged.map(crate::xml::from_craft);
        let enabled_sf = stack.enabled_shadow_feather().map(crate::xml::from_craft);
        let had_enabled_sf = enabled_sf.is_some();
        let mut t = enabled_sf.unwrap_or_else(|| El::new("TransparencySetting"));
        let has_non_none_ds = stack.styles().iter().any(|s| {
            craft_idml::model::Values::of(s).self_id() != Some("ObjectStyle/$ID/[None]")
                && s.find("TransparencySetting").and_then(|ts| ts.find("DropShadowSetting")).is_some()
        });
        if let Some(merged) = merged_el.as_ref() {
            for (name, enabled) in [("DropShadowSetting", cat_enabled("EnableDropShadow")), ("FeatherSetting", cat_enabled("EnableFeather"))] {
                if let Some(src) = merged.find(name) {
                    if let Some(dst) = t.find_mut(name) {
                        *dst = src.clone();
                    } else if enabled {
                        let is_on = if name == "DropShadowSetting" {
                            src.prop("Mode").is_some_and(|m| m.trim() == "Drop") || (has_non_none_ds && self.has_non_default_dormant_drop_shadow(src))
                        } else {
                            src.prop("Mode").is_some_and(|m| !matches!(m.trim(), "" | "None"))
                        };
                        if is_on {
                            t.push(src.clone());
                        }
                    }
                }
            }
        }
        if !had_enabled_sf && t.children.is_empty() {
            return None;
        }
        let mut fx = Effects::default();
        self.effects_in(&t, &mut fx);
        let levels: Vec<El> = stack.styles().iter().cloned().map(crate::xml::from_craft).collect();
        let levels: Vec<&El> = std::iter::once(e).chain(levels.iter()).collect();
        self.settle_shadow_angle(&mut fx.drop_shadow, drop_shadow_local_angle_in(&levels), &t);
        Some(fx)
    }

    /// The own angle of a drop shadow read from `setting` whose offsets don't give it: on the global light, or
    /// without a distance, it is `own` where the file has that. Where the file doesn't say how its global light
    /// stands, a shadow on it that falls another way than ours keeps its offsets and has a light of its own.
    pub(super) fn settle_shadow_angle(&self, ds: &mut DropShadow, own: Option<f64>, setting: &El) {
        if !ds.global_light && ds.distance.abs() > 1e-6 {
            return;
        }
        if let Some(angle) = own {
            ds.angle = designcraft_doc::wrap_angle(angle);
        } else if ds.global_light
            && !self.has_global_light_angle
            && setting.find("DropShadowSetting").is_some_and(|d| d.get("XOffset").is_some() || d.get("YOffset").is_some())
            && (ds.angle - self.settings.global_light).abs() > 1e-3
        {
            ds.global_light = false;
        }
    }

    pub(super) fn stroke_from(&mut self, e: &El, item: Option<&El>) -> Stroke {
        if item.is_some() {
            let chain = self.object_style_chain(e);
            let levels: Vec<&El> = std::iter::once(e).chain(chain.iter()).collect();
            self.stroke_in(&levels)
        } else {
            self.stroke_in(&[e])
        }
    }

    /// The stroke that `levels` give, nearest first: each setting from the first level that has it.
    pub(super) fn stroke_in(&mut self, levels: &[&El]) -> Stroke {
        let model_elements: Vec<_> = levels.iter().map(|l| crate::xml::to_craft(l)).collect();
        let model_refs: Vec<_> = model_elements.iter().collect();
        let model = craft_idml::model::StrokeValues::from_elements(&model_refs);
        let mut s = Stroke::none();
        if let Some(c) = model.color.as_deref() {
            s.swatch = self.swatch_ref(c);
        }
        if let Some(w) = model.weight {
            s.weight = w;
        }
        if let Some(t) = model.tint {
            s.tint = tint(Some(t)).unwrap_or(1.0);
        }
        if let Some(t) = model.kind.as_deref() {
            s.kind = names::stroke_type_in(t);
        }
        if let Some(v) = model.alignment.as_deref() {
            s.align = names::stroke_align_in(v);
        }
        if let Some(v) = model.cap.as_deref() {
            s.cap = names::cap_in(v);
        }
        if let Some(v) = model.join.as_deref() {
            s.join = names::join_in(v);
        }
        if let Some(v) = model.miter_limit {
            s.miter_limit = v;
        }
        if let Some(v) = model.start.as_deref() {
            s.start = names::arrow_in(v);
        }
        if let Some(v) = model.end.as_deref() {
            s.end = names::arrow_in(v);
        }
        if let Some(v) = model.gap_color.as_deref() {
            s.gap_swatch = self.swatch_ref(v);
        }
        if let Some(t) = model.gap_tint {
            s.gap_tint = tint(Some(t)).unwrap_or(1.0);
        }
        s.overprint = model.overprint == Some(true);
        s.gap_overprint = model.gap_overprint == Some(true);
        s
    }

    fn drop_shadow_from_model(&mut self, ds: &craft_idml::model::DropShadowValues, ds_el: Option<&El>) -> DropShadow {
        let on = ds.mode.as_deref() == Some("Drop");
        // Earlier DesignCraft exports leave out settings that InDesign's defaults would not draw as they did.
        let ours = on && !self.indesign_creator;
        let default_mode = if ours { designcraft_color::BlendMode::Normal } else { DropShadow::default().mode };
        let def = DropShadow::default();
        let color = ds.color.as_deref().filter(|c| !c.is_empty() && *c != "n").map_or(def.color.clone(), |c| self.swatch_ref(c));
        drop_shadow_from_parts(ds, ds_el, color, default_mode, !ours)
    }

    fn has_non_default_dormant_drop_shadow(&self, ds_el: &El) -> bool {
        let wrapper = crate::xml::to_craft(&El::new("TransparencySetting").child(ds_el.clone()));
        let settings = craft_idml::model::TransparencySetting::from_el(&wrapper);
        let Some(ds_val) = settings.drop_shadow.as_ref() else {
            return false;
        };
        let def = DropShadow::default();
        let color = ds_val
            .color
            .as_deref()
            .filter(|c| !c.is_empty() && *c != "n")
            .map_or_else(|| def.color.clone(), |c| self.swatch_names.get(c).cloned().unwrap_or_default());
        let ds = drop_shadow_from_parts(ds_val, Some(ds_el), color, def.mode, true);
        ds != def
    }
}

/// Gives the gradient feather of `merged` the stops of the first of `levels` that has any. Merging pairs repeated
/// elements by position, so it leaves a short list with the rest of a longer one it lies over. A gradient feather that
/// merged to no stops, as when the style's category turns it off, keeps none.
fn take_nearest_stops<'a>(merged: &mut craft_xml::El, mut levels: impl Iterator<Item = &'a craft_xml::El>) {
    const SETTING: craft_xml::Local = craft_xml::Local("GradientFeatherSetting");
    let is_stop = |n: &craft_xml::Node| matches!(n, craft_xml::Node::El(e) if e.local() == "OpacityGradientStop");
    let Some(feather) = merged.child_mut(SETTING) else { return };
    if !feather.children.iter().any(is_stop) {
        return;
    }
    let nearest = levels.find_map(|level| {
        let stops: Vec<_> = level.child(SETTING)?.children.iter().filter(|n| is_stop(n)).cloned().collect();
        (!stops.is_empty()).then_some(stops)
    });
    if let Some(stops) = nearest {
        feather.children.retain(|n| !is_stop(n));
        feather.children.extend(stops);
    }
}

/// The stops of a `GradientFeatherSetting` in the order along the gradient, each with a `Location` and an `Opacity`. A
/// stop's `Midpoint` is on the way to it from the stop before, so that one takes it.
fn gradient_feather_stops(raw: &El) -> Vec<FeatherStop> {
    let Some(gf) = raw.find("GradientFeatherSetting") else { return Vec::new() };
    let share = |v: f64| (v / 100.0).clamp(0.0, 1.0) as f32;
    let mut stops: Vec<(FeatherStop, Option<f64>)> = gf
        .find_all("OpacityGradientStop")
        .filter_map(|e| {
            let stop = FeatherStop { location: share(e.num("Location")?), opacity: share(e.num("Opacity")?), ..Default::default() };
            Some((stop, e.num("Midpoint")))
        })
        .collect();
    stops.sort_by(|(a, _), (b, _)| a.location.total_cmp(&b.location));
    let midpoints: Vec<Option<f64>> = stops.iter().skip(1).map(|(_, m)| *m).chain([None]).collect();
    stops.into_iter().zip(midpoints).map(|((s, _), m)| FeatherStop { midpoint: m.map_or(s.midpoint, share), ..s }).collect()
}

/// A `GradientFeatherSetting` with `stops` along its line, which goes from location 0 to 100 %. One stop is an even
/// opacity.
fn gradient_feather_in(g: &craft_idml::model::GradientFeatherValues, stops: Vec<FeatherStop>) -> GradientFeather {
    let angle = finite(g.angle).unwrap_or(0.0);
    let vector = match (g.start, finite(g.length)) {
        (Some([x, y]), Some(len)) if len > 0.0 => {
            let a = angle.to_radians();
            Some([x, y, x + len * a.cos(), y - len * a.sin()])
        }
        _ => None,
    };
    let mut gf = GradientFeather { on: true, radial: g.radial, angle, vector, ..Default::default() };
    if let [only] = stops.as_slice() {
        (gf.start, gf.end) = (only.opacity, only.opacity);
    }
    gf.set_stops(stops);
    gf
}

fn drop_shadow_from_parts(
    ds: &craft_idml::model::DropShadowValues,
    ds_el: Option<&El>,
    color: String,
    default_mode: designcraft_color::BlendMode,
    default_knockout: bool,
) -> DropShadow {
    let def = DropShadow::default();
    let on = ds.mode.as_deref() == Some("Drop");
    let (angle, distance) = match (ds.x_offset, ds.y_offset) {
        (None, None) if !on => (def.angle, def.distance),
        _ => {
            let x = ds.x_offset.unwrap_or(4.95);
            let y = ds.y_offset.unwrap_or(4.95);
            let mut angle = names_angle(x, y);
            let mut distance = x.hypot(y);
            if !on {
                if (angle - def.angle).abs() < 1e-6 {
                    angle = def.angle;
                }
                if (distance - def.distance).abs() < 1e-6 {
                    distance = def.distance;
                }
            }
            (angle, distance)
        }
    };
    let mut out = DropShadow {
        on,
        color,
        opacity: ds.opacity.map(|o| (o / 100.0) as f32).unwrap_or(def.opacity),
        angle,
        distance,
        size: ds.size.unwrap_or(def.size),
        spread: ds.spread.unwrap_or(def.spread),
        // InDesign leaves out its default, Multiply; earlier DesignCraft exports omit the
        // attribute (and write no xmp:CreatorTool) for shadows that rendered as Normal.
        mode: ds.blend_mode.as_deref().map_or(default_mode, names::blend_in),
        ..def
    };
    read_drop_shadow_extra(ds_el, &mut out, default_knockout);
    // The formats differ in their default: a shadow that is off, with nothing else set, is ours.
    if !on && (DropShadow { knockout: false, ..out.clone() }) == DropShadow::default() {
        out.knockout = false;
    }
    out
}

fn read_drop_shadow_extra(ds_el: Option<&El>, ds: &mut DropShadow, default_knockout: bool) {
    let def = DropShadow::default();
    ds.global_light = ds_el.and_then(|e| e.boolean("UseGlobalLight")).unwrap_or(def.global_light);
    ds.noise = finite(ds_el.and_then(|e| e.num("Noise"))).map_or(def.noise, |n| n.clamp(0.0, 100.0));
    // IDML's default is a shadow that is knocked out, unlike ours and that of earlier DesignCraft exports.
    ds.knockout = ds_el.and_then(|e| e.boolean("KnockedOut")).unwrap_or(default_knockout);
    ds.honors_effects = ds_el.and_then(|e| e.boolean("HonorOtherEffects")).unwrap_or(def.honors_effects);
}

pub(super) fn drop_shadow_local_angle_in(levels: &[&El]) -> Option<f64> {
    levels.iter().find_map(|e| {
        e.find_all("Properties")
            .flat_map(|p| p.find_all("Label"))
            .flat_map(|l| l.find_all("KeyValuePair"))
            .find(|kv| kv.get("Key") == Some(names::DROP_SHADOW_LOCAL_ANGLE_LABEL))
            .and_then(|kv| kv.get("Value"))
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|a| a.is_finite())
    })
}

fn names_angle(x: f64, y: f64) -> f64 {
    if x == 0.0 && y == 0.0 {
        return 135.0;
    }
    let a = y.atan2(-x).to_degrees();
    if a < 0.0 { a + 360.0 } else { a }
}
