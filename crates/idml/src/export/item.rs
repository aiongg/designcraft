use craft_idml::model::EffectAttributes;
use designcraft_doc::{BevelStyle, DirectionalShape, Effects, Level, Transparency};

use super::common::{affine_s, bool_s, color_percent, p, tint_value, uid, with_props};
use super::{Affine, ColumnsKind, Content, El, Ex, Item, Node, OBJECT_BUILTINS, PathData, Shape, TextFrameOptions, base64_encode, names, num, pt};

impl<'a> Ex<'a> {
    pub(super) fn item_el(&mut self, it: &Item, xf: Affine) -> El {
        let d = self.d;
        let path_text = matches!(&it.content, Content::Text(t) if t.options.path.is_some());
        let tag = match (&it.content, it.shape) {
            (Content::Text(_), _) if path_text => match it.shape {
                Shape::GraphicLine => "GraphicLine",
                Shape::Oval => "Oval",
                Shape::Rectangle => "Rectangle",
                _ => "Polygon",
            },
            (Content::Text(_), _) => "TextFrame",
            (Content::Group { .. }, Shape::Group) => "Group",
            (_, Shape::Oval) => "Oval",
            (_, Shape::Polygon) | (_, Shape::Path) => "Polygon",
            (_, Shape::GraphicLine) => "GraphicLine",
            _ => "Rectangle",
        };
        let mut el = El::new(tag).attr("Self", uid(it.id.0));
        if let Some(o) = it.overrides {
            el.set("OverriddenPageItem", uid(o.0));
        }
        if let Content::Text(t) = &it.content
            && let Some(pt) = &t.options.path
        {
            // Type on a path: a TextPath child holds the story.
            let len = designcraft_geom::warp::PathWarp::new(&it.path.to_bezpath(), false).length();
            el.push(crate::xml::from_craft(craft_idml::model::TextPath::to_el(
                &uid(it.id.0),
                &uid(t.story.0),
                names::path_align_out(pt.align),
                pt.flip,
                pt.start,
                pt.end.map_or(len, |end| end.min(len)),
            )));
        } else if let Content::Text(t) = &it.content {
            let (prev, next) = self.threads.get(&it.id.0).copied().unwrap_or((None, None));
            el.set("ParentStory", uid(t.story.0));
            el.set("PreviousTextFrame", prev.map(uid).unwrap_or_else(|| "n".into()));
            el.set("NextTextFrame", next.map(uid).unwrap_or_else(|| "n".into()));
        }
        if tag != "Group" {
            el.set(
                "ContentType",
                match it.content {
                    Content::Text(_) => "TextType",
                    Content::Graphic(_) => "GraphicType",
                    _ => "Unassigned",
                },
            );
        }
        el.set("Name", if it.name.is_empty() { "$ID/".to_string() } else { it.name.clone() });
        el.set("ItemLayer", uid(it.layer.0));
        el.set("Visible", bool_s(!it.hidden));
        el.set("Locked", bool_s(it.locked));
        el.set("Nonprinting", bool_s(it.nonprinting));
        let os = if it.object_style.is_empty() { designcraft_doc::NO_OBJECT_STYLE } else { &it.object_style };
        el.set("AppliedObjectStyle", names::style_self("ObjectStyle", OBJECT_BUILTINS, os));
        el.set("ItemTransform", affine_s(xf));
        el.set("FillColor", self.sw(&it.fill.swatch));
        el.set("FillTint", tint_value(it.fill.tint));
        el.set("OverprintFill", bool_s(it.fill.overprint));
        if let Some([x0, y0, x1, y1]) = it.fill.gradient_vector {
            // Gradient Swatch tool vector: start, length and angle in the item's space.
            el.set("GradientFillStart", format!("{} {}", num(x0), num(y0)));
            el.set("GradientFillLength", num((x1 - x0).hypot(y1 - y0)));
            el.set("GradientFillAngle", num((-(y1 - y0)).atan2(x1 - x0).to_degrees()));
        } else if let Some(a) = it.fill.gradient_angle {
            el.set("GradientFillAngle", num(a));
        }
        // The same on the stroke.
        if let Some([x0, y0, x1, y1]) = it.stroke.gradient_vector {
            el.set("GradientStrokeStart", format!("{} {}", num(x0), num(y0)));
            el.set("GradientStrokeLength", num((x1 - x0).hypot(y1 - y0)));
            el.set("GradientStrokeAngle", num((-(y1 - y0)).atan2(x1 - x0).to_degrees()));
        } else if let Some(a) = it.stroke.gradient_angle {
            el.set("GradientStrokeAngle", num(a));
        }
        self.stroke_attrs(&mut el, &it.stroke);
        // Corner options: map path-order corners to the named corners by geometry. An item without
        // corners whose object style chain sets some writes None, so an import does not give it
        // the style's corners.
        if !it.corners.is_none() || self.style_sets_corners(os) {
            let names_by_index = corner_names(&it.path);
            for (i, c) in it.corners.corners.iter().enumerate() {
                let n = names_by_index[i];
                el.set(&format!("{n}CornerOption"), names::corner_out(c.shape));
                el.set(&format!("{n}CornerRadius"), num(c.size));
            }
        }
        let mut props = Vec::new();
        if tag != "Group" && !it.path.is_empty() {
            props.push(path_geometry(&it.path));
        }
        props.extend(super::common::drop_shadow_local_angle_label(&it.effects.drop_shadow));
        let mut el = with_props(el, props);
        self.append_transparency(&mut el, it, os);
        if let Content::Text(t) = &it.content {
            el.push(text_frame_pref(&t.options, &self.sw(&t.options.column_rule_color)));
            if let Some(g) = t.options.baseline_grid {
                el.push(
                    El::new("BaselineFrameGridOption")
                        .attr("UseCustomBaselineFrameGrid", "true")
                        .attr("StartingOffsetForBaselineFrameGrid", num(g.start))
                        .attr(
                            "BaselineFrameGridRelativeOption",
                            match g.relative_to {
                                designcraft_doc::FrameGridRelative::TopOfPage => "TopOfPageOfBaselineFrameGridRelativeOption",
                                designcraft_doc::FrameGridRelative::TopMargin => "TopOfMarginOfBaselineFrameGridRelativeOption",
                                designcraft_doc::FrameGridRelative::TopOfFrame => "TopOfFrameOfBaselineFrameGridRelativeOption",
                                designcraft_doc::FrameGridRelative::TopInset => "TopOfInsetOfBaselineFrameGridRelativeOption",
                            },
                        )
                        .attr("BaselineFrameGridIncrement", num(g.increment)),
                );
            }
        }
        el.push(text_wrap_pref(&it.wrap));
        let export_option = object_export_option(it);
        if !matches!(it.content, Content::Graphic(_))
            && let Some(x) = export_option.clone()
        {
            el.push(x);
        }
        match &it.content {
            Content::Group { items } => {
                for c in items {
                    let e = self.item_el(c, c.xf);
                    el.push(e);
                }
            }
            Content::Graphic(g) => {
                if g.auto_fit != designcraft_doc::Fitting::None || g.fit_align != 4 || g.crop != [0.0; 4] {
                    el.push(
                        El::new("FrameFittingOption")
                            .attr("AutoFit", bool_s(g.auto_fit != designcraft_doc::Fitting::None))
                            .attr("TopCrop", num(g.crop[0]))
                            .attr("LeftCrop", num(g.crop[1]))
                            .attr("BottomCrop", num(g.crop[2]))
                            .attr("RightCrop", num(g.crop[3]))
                            .attr("FittingOnEmptyFrame", names::fitting_out(g.auto_fit))
                            .attr("FittingAlignment", names::anchor_out(g.fit_align)),
                    );
                }
                // InDesign writes a graphic frame's export options after its fitting, before the image.
                if let Some(x) = export_option {
                    el.push(x);
                }
                if let Some(asset) = d.assets.get(&g.asset) {
                    let e = self.image_el(asset, g);
                    el.push(e);
                }
            }
            _ => {}
        }
        el
    }

    /// Whether object style `name`, a style it is based on, or `[None]` (which an import reads
    /// after every item's style chain) sets corners other than None. A built-in style the
    /// document lacks counts as its default.
    fn style_sets_corners(&mut self, name: &str) -> bool {
        if let Some(&known) = self.style_corners.get(name) {
            return known;
        }
        let defaults = designcraft_doc::Styles::default();
        let style = |n: &str| self.d.styles.object_style(n).or_else(|| defaults.object_style(n));
        let rounds = |os: &designcraft_doc::ObjectStyle| os.corners.is_some_and(|c| !c.is_none());
        let mut seen: Vec<&str> = Vec::new();
        let mut cur = Some(name);
        let mut found = false;
        while let Some(n) = cur.take() {
            if seen.contains(&n) {
                break;
            }
            let Some(os) = style(n) else { break };
            if rounds(os) {
                found = true;
                break;
            }
            seen.push(n);
            cur = os.based_on.as_deref();
        }
        let found = found || style(designcraft_doc::NO_OBJECT_STYLE).is_some_and(rounds);
        self.style_corners.insert(name.to_string(), found);
        found
    }

    /// The item's `TransparencySetting` (object level) and its `StrokeTransparencySetting`,
    /// `FillTransparencySetting` and, on a text frame, `ContentTransparencySetting`.
    fn append_transparency(&self, el: &mut El, it: &Item, os: &str) {
        // An item whose style sets effects writes the effects it has turned off too, so that on
        // import it doesn't take the style's. Object styles have only the object level.
        let styled = self.d.styles.object_effects(os).is_some();
        let id = uid(it.id.0);
        let group_flags = it.is_group() && (it.isolate || it.knockout);
        let object = it.transparency(Level::Object).unwrap_or_default();
        if object.any() || styled || group_flags || has_dormant_drop_shadow(&object.effects.drop_shadow) {
            let mut t = self.transparency_el("TransparencySetting", &object, styled, &id);
            if group_flags {
                let mut c = crate::xml::to_craft(&t);
                craft_idml::model::BlendingGroup { isolate_blending: it.isolate.then_some(true), knockout_group: it.knockout.then_some(true) }
                    .write(&mut c);
                t = crate::xml::from_craft(c);
            }
            el.push(t);
        }
        for &level in it.levels_available(false) {
            let name = match level {
                Level::Stroke => "StrokeTransparencySetting",
                Level::Fill => "FillTransparencySetting",
                Level::Text => "ContentTransparencySetting",
                Level::Object | Level::Graphic => continue,
            };
            if let Some(t) = it.transparency(level).filter(|t| !t.is_default()) {
                self.note_lost_shadow_angle(&t.effects.drop_shadow);
                el.push(self.transparency_el(name, &t, false, &id));
            }
        }
    }

    /// One level's transparency as the IDML element `element` (`TransparencySetting`,
    /// `FillTransparencySetting`, ...): a `BlendingSetting` and the effects that are on; `styled`
    /// also writes the drop shadow and feather that are off.
    pub(super) fn transparency_el(&self, element: &str, t: &Transparency, styled: bool, id_prefix: &str) -> El {
        let settings = craft_idml::model::TransparencySetting {
            blend_mode: Some(names::blend_out(t.blend).into()),
            opacity: Some(f64::from(t.opacity) * 100.0),
            ..self.effect_settings(&t.effects, styled)
        };
        self.settings_el(element, &settings, &t.effects, id_prefix)
    }

    /// The `TransparencySetting` of an object style with the effects `e`: its drop shadow and feather, on or off.
    pub(super) fn style_transparency_el(&self, e: &Effects) -> El {
        let written = Effects {
            drop_shadow: e.drop_shadow.clone(),
            feather: e.feather,
            feather_options: e.feather_options.clone(),
            ..Default::default()
        };
        self.settings_el("TransparencySetting", &self.effect_settings(&written, true), &written, "")
    }

    /// `settings`, made from `e`, as the element `element` with every attribute of its effects.
    fn settings_el(&self, element: &str, settings: &craft_idml::model::TransparencySetting, e: &Effects, id_prefix: &str) -> El {
        self.note_lost_settings(e);
        let mut el = settings.to_el_named(element, id_prefix);
        self.effect_attributes(e).write(&mut el);
        crate::xml::from_craft(el)
    }

    /// The effects of `fx` that are on, without blending; `styled` adds the drop shadow and feather that are off.
    fn effect_settings(&self, fx: &Effects, styled: bool) -> craft_idml::model::TransparencySetting {
        let ds = &fx.drop_shadow;
        let (gf, df) = (&fx.gradient_feather, &fx.directional_feather);
        let feather_stops = gf.opacity_stops();
        let gradient_feather = if gf.on {
            let (angle, length, start) = gf.vector.map_or((Some(gf.angle), None, None), |[x0, y0, x1, y1]| {
                (Some((-(y1 - y0)).atan2(x1 - x0).to_degrees()), Some((x1 - x0).hypot(y1 - y0)), Some([x0, y0]))
            });
            Some(craft_idml::model::GradientFeatherValues {
                applied: true,
                radial: gf.radial,
                angle,
                length,
                start,
                stops: feather_stops
                    .iter()
                    .map(|s| craft_idml::model::OpacityStopValues { location: Some(percent(s.location)), opacity: Some(percent(s.opacity)) })
                    .collect(),
            })
        } else {
            None
        };
        let directional_feather = df.on.then(|| craft_idml::model::DirectionalFeatherValues { applied: true, widths: df.widths.map(Some) });
        craft_idml::model::TransparencySetting {
            blend_mode: None,
            opacity: None,
            drop_shadow: (ds.on || has_dormant_drop_shadow(ds) || styled).then(|| {
                let a = self.d.light_angle(ds.angle, ds.global_light).to_radians();
                craft_idml::model::DropShadowValues {
                    mode: Some(if ds.on { "Drop" } else { "None" }.into()),
                    x_offset: Some(-ds.distance * a.cos()),
                    y_offset: Some(ds.distance * a.sin()),
                    color: Some(self.sw(&ds.color)),
                    opacity: Some(f64::from(ds.opacity) * 100.0),
                    size: Some(ds.size),
                    spread: Some(ds.spread),
                    blend_mode: Some(names::blend_out(ds.mode).into()),
                }
            }),
            feather: (fx.feather > 0.0 || styled).then(|| craft_idml::model::FeatherValues {
                mode: Some(if fx.feather > 0.0 { "Standard" } else { "None" }.into()),
                width: Some(fx.feather),
                choke_amount: Some(fx.feather_options.choke),
                corner_type: Some(names::feather_corners_out(fx.feather_options.corners).into()),
            }),
            gradient_feather,
            directional_feather,
            inner_shadow: fx.inner_shadow.on.then(|| {
                let s = &fx.inner_shadow;
                craft_idml::model::InnerShadowValues {
                    applied: true,
                    blend_mode: Some(names::blend_out(s.mode).into()),
                    color: Some(self.sw(&s.color)),
                    opacity: Some(f64::from(s.opacity) * 100.0),
                    angle: Some(self.d.light_angle(s.angle, s.global_light)),
                    distance: Some(s.distance),
                    use_global_light: Some(s.global_light),
                    choke_amount: Some(s.choke),
                    size: Some(s.size),
                }
            }),
            outer_glow: fx.outer_glow.on.then(|| {
                let g = &fx.outer_glow;
                craft_idml::model::OuterGlowValues {
                    applied: true,
                    blend_mode: Some(names::blend_out(g.mode).into()),
                    color: Some(self.sw(&g.color)),
                    opacity: Some(f64::from(g.opacity) * 100.0),
                    technique: Some(glow_technique_out(g.technique).into()),
                    spread: Some(g.spread),
                    size: Some(g.size),
                }
            }),
            inner_glow: fx.inner_glow.on.then(|| {
                let g = &fx.inner_glow;
                craft_idml::model::InnerGlowValues {
                    applied: true,
                    blend_mode: Some(names::blend_out(g.mode).into()),
                    color: Some(self.sw(&g.color)),
                    opacity: Some(f64::from(g.opacity) * 100.0),
                    technique: Some(glow_technique_out(g.technique).into()),
                    spread: Some(g.choke),
                    size: Some(g.size),
                    source: Some(if g.center { "CenterSourced" } else { "EdgeSourced" }.into()),
                }
            }),
            bevel_and_emboss: fx.bevel.on.then(|| {
                let b = &fx.bevel;
                craft_idml::model::BevelAndEmbossValues {
                    applied: true,
                    style: Some(bevel_style_out(b.style).into()),
                    size: Some(b.size),
                    depth: Some(b.depth),
                    angle: Some(self.d.light_angle(b.angle, b.global_light)),
                    use_global_light: Some(b.global_light),
                    highlight_color: Some(self.sw(&b.highlight)),
                    highlight_opacity: Some(f64::from(b.highlight_opacity) * 100.0),
                    shadow_color: Some(self.sw(&b.shadow)),
                    shadow_opacity: Some(f64::from(b.shadow_opacity) * 100.0),
                }
            }),
            satin: fx.satin.on.then(|| {
                let s = &fx.satin;
                craft_idml::model::SatinValues {
                    applied: true,
                    blend_mode: Some(names::blend_out(s.mode).into()),
                    color: Some(self.sw(&s.color)),
                    opacity: Some(f64::from(s.opacity) * 100.0),
                    angle: Some(s.angle),
                    distance: Some(s.distance),
                    size: Some(s.size),
                    invert_effect: Some(s.invert),
                }
            }),
        }
    }

    /// The attributes of `e`'s effects that [`Self::effect_settings`] leaves out. Like its angle, the
    /// altitude of a bevel on Use Global Light is the document's.
    fn effect_attributes(&self, e: &Effects) -> EffectAttributes {
        let mut out = EffectAttributes::default();
        let ds = out.drop_shadow.get_or_insert_default();
        ds.noise = Some(e.drop_shadow.noise);
        ds.knocked_out = Some(e.drop_shadow.knockout);
        ds.honor_other_effects = Some(e.drop_shadow.honors_effects);
        ds.use_global_light = Some(e.drop_shadow.global_light);
        out.feather.get_or_insert_default().noise = Some(e.feather_options.noise);
        out.inner_shadow.get_or_insert_default().noise = Some(e.inner_shadow.noise);
        out.outer_glow.get_or_insert_default().noise = Some(e.outer_glow.noise);
        out.inner_glow.get_or_insert_default().noise = Some(e.inner_glow.noise);
        let (from, bevel) = (&e.bevel, out.bevel_and_emboss.get_or_insert_default());
        bevel.technique = Some(names::bevel_technique_out(from.technique).into());
        bevel.direction = Some(names::bevel_direction_out(from.direction).into());
        bevel.soften = Some(from.soften);
        bevel.altitude = Some(self.d.light_altitude(from.altitude, from.global_light));
        bevel.highlight_blend_mode = Some(names::blend_out(from.highlight_mode).into());
        bevel.shadow_blend_mode = Some(names::blend_out(from.shadow_mode).into());
        let (from, df) = (&e.directional_feather, out.directional_feather.get_or_insert_default());
        df.noise = Some(from.noise);
        df.choke_amount = Some(from.choke);
        df.angle = Some(from.angle);
        df.follow_shape_mode = Some(names::directional_shape_out(from.shape).into());
        // A stop's `Midpoint` is on the way to it from the stop before; the first has none.
        let midpoints = e.gradient_feather.opacity_stops().into_iter().map(|s| Some(percent(s.midpoint)));
        out.gradient_feather.get_or_insert_default().midpoints = std::iter::once(None).chain(midpoints).collect();
        out
    }

    /// Notes the settings of the effects of `e` that are on that the package has no value for.
    fn note_lost_settings(&self, e: &Effects) {
        let (s, b) = (&e.inner_shadow, &e.bevel);
        let (shadow, bevel) = (designcraft_doc::InnerShadow::default(), designcraft_doc::Bevel::default());
        let lost = [
            (
                "the own angle and altitude of inner shadows and bevels on Use Global Light",
                (s.on && own_light_lost(s.angle, self.d.light_angle(s.angle, s.global_light), shadow.angle))
                    || (b.on
                        && (own_light_lost(b.angle, self.d.light_angle(b.angle, b.global_light), bevel.angle)
                            || own_light_lost(b.altitude, self.d.light_altitude(b.altitude, b.global_light), bevel.altitude))),
            ),
            (
                "the directional feather shape Leading Edges (written as First Edge Only)",
                e.directional_feather.on && e.directional_feather.shape == DirectionalShape::LeadingEdges,
            ),
        ];
        self.lost_effect_settings.borrow_mut().extend(lost.iter().filter(|(_, lost)| *lost).map(|(name, _)| *name));
    }

    /// Notes the own angle of the drop shadow `ds` of a stroke, fill, text or graphic level when its offsets don't
    /// give it: only an object and an object style have a label for it.
    fn note_lost_shadow_angle(&self, ds: &designcraft_doc::DropShadow) {
        // Offsets of zero are read as this angle.
        let given = if ds.distance.abs() > 1e-6 { self.d.light_angle(ds.angle, ds.global_light) } else { 135.0 };
        if (ds.on || has_dormant_drop_shadow(ds)) && own_light_lost(ds.angle, given, designcraft_doc::DropShadow::default().angle) {
            self.lost_effect_settings
                .borrow_mut()
                .insert("the own angle of a stroke, fill, text or graphic drop shadow on Use Global Light or without a distance");
        }
    }

    fn image_el(&mut self, asset: &designcraft_doc::Asset, g: &designcraft_doc::Graphic) -> El {
        let is_pdf = asset.mime == "application/pdf";
        // Bytes are read only when they are embedded (an image with no link of its own always
        // is); a link without embedding stays a link. Bytes that can't be had are written like
        // a link without data.
        let embedding = self.opts.embed_images || asset.link.is_none();
        let data = if embedding {
            match asset.output_bytes() {
                Ok(out) => {
                    if let Some(w) = out.warning
                        && !self.warnings.contains(&w)
                    {
                        self.warnings.push(w);
                    }
                    out.bytes
                }
                Err(_) => Default::default(),
            }
        } else {
            Default::default()
        };
        let is_eps = asset.mime == "application/postscript" || (!data.is_empty() && designcraft_images::is_eps(&data));
        let mut el = El::new(if is_eps {
            "EPS"
        } else if is_pdf {
            "PDF"
        } else {
            "Image"
        })
        .attr("Self", self.fresh());
        // A PDF is vector: its page size in `pixels` isn't a resolution, and a cropped graphic
        // spans less than the page. An EPS's `pixels` is its preview raster, so it still counts.
        if let Some((pw, ph)) = asset.pixels.filter(|_| !is_pdf)
            && g.size.0 > 0.0
            && g.size.1 > 0.0
        {
            el.set("ActualPpi", pt(pw as f64 * 72.0 / g.size.0, ph as f64 * 72.0 / g.size.1));
        }
        // A Bounding Box crop is written as InDesign records it: `GraphicBounds` are its box in
        // the PDF page's user space (`Asset::pdf_recorded_box`), and the transform, clip and wrap
        // map the graphic's rectangle onto that box, so reading the package back crops and places
        // it the same. Other graphics are written from 0,0.
        let content_crop = is_pdf && matches!(asset.pdf_crop, designcraft_doc::PdfCrop::ContentVisible | designcraft_doc::PdfCrop::ContentAll);
        let recorded = asset.pdf_recorded_box.filter(|b| content_crop && b[2] > b[0] && b[3] > b[1] && g.size.0 > 0.0 && g.size.1 > 0.0);
        let (bounds, inner) = match recorded {
            Some(b) => (b, Affine::translate((b[0], b[1])) * Affine::scale_non_uniform((b[2] - b[0]) / g.size.0, (b[3] - b[1]) / g.size.1)),
            None => ([0.0, 0.0, g.size.0, g.size.1], Affine::IDENTITY),
        };
        el.set("ItemTransform", affine_s(g.xf * inner.inverse()));
        // Object › Image Color Settings, on raster images only: the intent when the image has its
        // own, and the profile when it names one. Document Default and Embedded write nothing, as
        // the IDML spelling of those choices is not confirmed.
        let color = g.color.as_ref().filter(|_| !is_eps && !is_pdf);
        if let Some(intent) = color.and_then(|c| c.intent) {
            el.set("ImageRenderingIntent", rendering_intent_out(intent));
        }
        // The swatch that colours a greyscale or bitmap image; written only when it exists.
        if !g.fill.is_none()
            && let Some(id) = self.swatch_ids.get(&g.fill.swatch)
        {
            el.set("FillColor", id.clone());
            el.set("FillTint", tint_value(g.fill.tint));
        }
        let wanted = !data.is_empty() && embedding;
        // An image with no link of its own has nowhere else to live, so it is always embedded
        // (dropping its data would lose it); only an image with a real link can fall back to it.
        let embed = wanted && (asset.link.is_none() || self.embedded.saturating_add(data.len()) <= self.embed_limit);
        if wanted && !embed {
            self.warnings.push(format!(
                "image {} is written as a link, not embedded: the package already holds {} bytes of images (limit {})",
                asset.name, self.embedded, self.embed_limit
            ));
        }
        let mut props = Vec::new();
        if embed {
            self.embedded = self.embedded.saturating_add(data.len());
            let mut c = El::new("Contents");
            c.children.push(Node::CData(base64_encode(&data)));
            props.push(c);
        }
        match color.map(|c| &c.profile) {
            Some(designcraft_doc::ImageProfile::Named(name)) => props.push(p("Profile", "string", name.clone())),
            Some(designcraft_doc::ImageProfile::DocumentDefault) => self.warnings.push(format!(
                "image {}: Image Color Settings' Use Document Default is not written to IDML; the image reads its embedded profile when opened again",
                asset.name
            )),
            _ => {}
        }
        let [left, top, right, bottom] = bounds;
        props.push(El::new("GraphicBounds").attr("Left", num(left)).attr("Top", num(top)).attr("Right", num(right)).attr("Bottom", num(bottom)));
        let mut el = with_props(el, props);
        // The graphic level: a TransparencySetting on the graphic itself, never the frame's
        // ContentTransparencySetting.
        if !g.transparency.is_default() {
            let id = el.get("Self").unwrap_or_default().to_string();
            self.note_lost_shadow_angle(&g.transparency.effects.drop_shadow);
            el.push(self.transparency_el("TransparencySetting", &g.transparency, false, &id));
        }
        if !g.wrap.is_default() {
            let mut wrap = g.wrap.clone();
            if let Some(path) = &mut wrap.path {
                path.transform(inner);
            }
            el.push(text_wrap_pref(&wrap));
        }
        if let Some(c) = &g.clip {
            let mut c = (**c).clone();
            c.path.transform(inner);
            el.push(clipping_settings(&c));
        }
        if let Some(options) = &g.layer_options {
            el.push(self.layer_option_el(options));
        }
        let uri = match &asset.link {
            Some(l) => path_to_uri(l),
            None => format!("file:{}", asset.name),
        };
        el.push(
            El::new("Link")
                .attr("Self", self.fresh())
                .attr("AssetURL", "$ID/")
                .attr("AssetID", "$ID/")
                .attr("LinkResourceURI", uri)
                .attr("LinkResourceFormat", format!("$ID/{}", format_name(if is_eps { "application/postscript" } else { &asset.mime })))
                .attr("StoredState", if embed { "Embedded" } else { "Normal" })
                .attr("LinkClassID", "35906")
                .attr("LinkClientID", "257")
                .attr("LinkResourceModified", "false")
                .attr("LinkObjectModified", "false")
                .attr("ShowInUI", "true")
                .attr("CanEmbed", "true")
                .attr("CanUnembed", "true")
                .attr("CanPackage", "true")
                .attr("ImportPolicy", "NoAutoImport")
                .attr("ExportPolicy", "NoAutoExport"),
        );
        if is_pdf {
            // `GraphicBounds` span the chosen box, as graphic space does. Without `PDFAttribute`
            // the page would be cropped to its visible content, which changes the graphic's size
            // and so its scale and position.
            el.push(
                El::new("PDFAttribute")
                    .attr("PageNumber", asset.page.saturating_add(1))
                    .attr("PDFCrop", names::pdf_crop_out(asset.pdf_crop))
                    .attr("TransparentBackground", "true"),
            );
        }
        el
    }
}

/// `rule_color` is the IDML reference of the column rule's swatch.
/// An item's Object Export Options as InDesign writes them: typed-in alt text (`SourceCustom`,
/// tagged from structure), or decorative (`SourceDecorativeImage`, an artifact). None for an item
/// with neither, so its IDML is as before; InDesign takes its defaults for the other options.
fn object_export_option(it: &Item) -> Option<El> {
    let decorative = it.export_options.artifact;
    if it.alt_text.is_empty() && !decorative {
        return None;
    }
    let tag = if decorative { "TagArtifact" } else { "TagFromStructure" };
    let (source, text) = if it.alt_text.is_empty() { ("SourceDecorativeImage", "$ID/") } else { ("SourceCustom", it.alt_text.as_str()) };
    Some(El::new("ObjectExportOption").attr("AltTextSourceType", source).attr("CustomAltText", text).attr("ApplyTagType", tag))
}

/// `TextWrapPreference` of a page item or a placed graphic.
fn text_wrap_pref(w: &designcraft_doc::TextWrap) -> El {
    let paths: Vec<_> = w.path.as_deref().filter(|p| !p.is_empty()).map(path_geometry_value).into_iter().collect();
    let mut el = crate::xml::from_craft(craft_idml::model::TextWrapPreference::to_el(
        names::wrap_mode_out(w.mode),
        w.invert,
        names::wrap_side_out(w.side),
        if w.user_modified && !paths.is_empty() { "UserModifiedPath" } else { names::contour_type_out(w.contour) },
        w.offsets,
        &paths,
    ));
    if let Some(c) = el.find_mut("ContourOption") {
        c.set("IncludeInsideEdges", bool_s(w.inside_edges));
        if w.contour == designcraft_doc::ContourType::PhotoshopPath && !w.contour_path.is_empty() {
            c.set("ContourPathName", &w.contour_path);
        }
    }
    el
}

pub(super) fn text_frame_pref(o: &TextFrameOptions, rule_color: &str) -> El {
    crate::xml::from_craft(
        craft_idml::model::TextFramePreferences {
            column_count: Some(f64::from(o.columns.max(1))),
            column_gutter: Some(o.gutter),
            fixed_column_width: (o.column_width > 0.0).then_some(o.column_width),
            fixed_width: o.columns_kind == ColumnsKind::FixedWidth,
            flexible_width: o.columns_kind == ColumnsKind::FlexibleWidth,
            balance_columns: o.balance_columns,
            inset: Some(o.inset),
            vertical_justification: Some(names::vj_out(o.vertical_justification).into()),
            vertical_threshold: Some(o.vj_paragraph_spacing_limit),
            first_baseline: Some(names::first_baseline_out(o.first_baseline).into()),
            minimum_first_baseline: Some(o.first_baseline_min),
            ignore_wrap: o.ignore_wrap,
            auto_sizing_type: Some(names::auto_size_out(o.auto_size).into()),
            auto_sizing_reference: Some(names::REF_POINTS[(o.auto_size_ref as usize).min(8)].into()),
            use_minimum_height: o.auto_size_use_min_height,
            minimum_height: Some(o.auto_size_min_height),
            use_minimum_width: o.auto_size_use_min_width,
            minimum_width: Some(o.auto_size_min_width),
            no_line_breaks: o.auto_size_no_line_breaks,
            column_rule_override: o.column_rule,
            column_rule_width: Some(o.column_rule_weight),
            column_rule_tint: Some(color_percent(o.column_rule_tint)),
            column_rule_offset: Some(o.column_rule_offset),
            column_rule_top_inset: Some(o.column_rule_top_inset),
            column_rule_bottom_inset: Some(o.column_rule_bottom_inset),
        }
        .to_el(rule_color),
    )
}

/// `<ClippingPathSettings>` with the outline, in the image's inner space, where its
/// `GraphicBounds` are: from 0,0, or a Bounding Box crop's box in the PDF page's user space, onto
/// which the caller has mapped the outline.
fn clipping_settings(c: &designcraft_doc::ClippingPath) -> El {
    let mut geometry = path_geometry(&c.path);
    geometry.name = "ClippingPathGeometry".into();
    let el = El::new("ClippingPathSettings")
        .attr("ClippingType", names::clipping_kind_out(c.kind))
        .attr("InvertPath", bool_s(c.invert))
        .attr("IncludeInsideEdges", bool_s(c.include_inside_edges))
        .attr("RestrictToFrame", bool_s(c.restrict_to_frame))
        .attr("UseHighResolutionImage", bool_s(c.use_high_resolution))
        .attr("Threshold", num(c.threshold))
        .attr("Tolerance", num(c.tolerance))
        .attr("InsetFrame", num(c.inset))
        .attr("AppliedPathName", if c.source_name.is_empty() { "$ID/" } else { c.source_name.as_str() })
        .attr("Index", c.source_index.to_string());
    with_props(el, vec![geometry])
}

fn path_geometry(path: &PathData) -> El {
    crate::xml::from_craft(path_geometry_value(path).to_el())
}

fn path_geometry_value(path: &PathData) -> craft_idml::model::PathGeometry {
    craft_idml::model::PathGeometry {
        paths: path
            .subpaths
            .iter()
            .map(|sp| craft_idml::model::SubPath {
                open: !sp.closed,
                points: sp
                    .anchors
                    .iter()
                    .map(|a| craft_idml::model::PathPoint { anchor: [a.p.x, a.p.y], left: [a.h_in.x, a.h_in.y], right: [a.h_out.x, a.h_out.y] })
                    .collect(),
            })
            .collect(),
    }
}

/// IDML corner names for anchors 0..4 of a path (by position on its bounding box).
pub(crate) fn corner_names(path: &PathData) -> [&'static str; 4] {
    designcraft_geom::corners::named_slots(path).map(|k| ["TopLeft", "TopRight", "BottomRight", "BottomLeft"][k])
}

fn format_name(mime: &str) -> &'static str {
    match mime {
        "image/png" => "Portable Network Graphics (PNG)",
        "image/jpeg" => "JPEG",
        "image/gif" => "GIF",
        "image/tiff" => "TIFF",
        "application/pdf" => "Adobe Portable Document Format (PDF)",
        "application/postscript" => "Encapsulated PostScript (EPS)",
        _ => "Portable Network Graphics (PNG)",
    }
}

/// File path → IDML link URI (`file:/abs/path` with spaces percent-encoded).
pub(crate) fn path_to_uri(path: &str) -> String {
    if path.contains(':') && !path.starts_with('/') && path.chars().nth(1) != Some(':') {
        return path.to_string(); // already a URI
    }
    let mut out = String::from("file:");
    let p = path.replace('\\', "/");
    for c in p.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            c => out.push(c),
        }
    }
    out
}

fn glow_technique_out(t: designcraft_doc::GlowTechnique) -> &'static str {
    match t {
        designcraft_doc::GlowTechnique::Softer => "Softer",
        designcraft_doc::GlowTechnique::Precise => "Precise",
    }
}

fn bevel_style_out(style: BevelStyle) -> &'static str {
    match style {
        BevelStyle::InnerBevel => "InnerBevel",
        BevelStyle::OuterBevel => "OuterBevel",
        BevelStyle::Emboss => "Emboss",
        BevelStyle::PillowEmboss => "PillowEmboss",
    }
}

/// IDML's `ImageRenderingIntent` value for an image's own intent.
fn rendering_intent_out(intent: designcraft_color::cms::Intent) -> &'static str {
    use designcraft_color::cms::Intent;
    match intent {
        Intent::Perceptual => "Perceptual",
        Intent::Saturation => "Saturation",
        Intent::RelativeColorimetric => "RelativeColorimetric",
        Intent::AbsoluteColorimetric => "AbsoluteColorimetric",
    }
}

/// Whether an effect's own angle or altitude is lost where the package has `given` for it. One still at `start`, the
/// value effects start with, was never set.
fn own_light_lost(own: f64, given: f64, start: f64) -> bool {
    (own - given).abs() > 1e-6 && own != start
}

/// Whether a drop shadow that is off has settings to keep for when it is turned on.
fn has_dormant_drop_shadow(ds: &designcraft_doc::DropShadow) -> bool {
    !ds.on && *ds != designcraft_doc::DropShadow::default()
}

/// A fraction as a percentage, without the digits its 32 bits add.
fn percent(share: f32) -> f64 {
    (f64::from(share) * 1e6).round() / 1e4
}

#[cfg(test)]
mod group_depth_tests {
    use craft_idml::model::{StyleGroupWriter, StyleKind};

    #[test]
    fn a_style_name_with_many_separators_makes_bounded_folders() {
        let mut group = StyleGroupWriter::new(StyleKind::Character, "root");
        let style = craft_idml::El::new("CharacterStyle");
        group.insert(&"a/".repeat(10_000), style);
        let root = group.to_el();
        let mut depth = 0;
        let mut current = root.elements().next();
        while let Some(el) = current.filter(|el| el.local() == "CharacterStyleGroup") {
            depth += 1;
            current = el.elements().next();
        }
        assert_eq!(depth, 32);
    }
}
