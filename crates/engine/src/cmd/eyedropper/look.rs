//! The attributes the Eyedropper copies between objects.

use std::collections::BTreeSet;

use designcraft_color::Color;
use designcraft_doc::{Document, Effects, Fill, Item, ItemId, LayerId, Levels, NewObjectColors, Shape, Stroke, SwatchAdoption, SwatchClash};

use super::Slot;
use super::options::{Attr, Attrs};

/// An object's attributes, held on an item of their own that is never placed.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    /// Only the attributes in `on` are the object's; the rest are a plain item's.
    item: Item,
    pub(super) on: Attrs,
    of_text_frame: bool,
    of_group: bool,
    /// The fill and the stroke show a colour.
    shows: [bool; 2],
    /// A colour sampled from a placed graphic, in place of the fill's or the stroke's.
    sampled: Option<(Slot, Color)>,
}

fn plain_item() -> Item {
    Item::new(ItemId(0), LayerId(0), Shape::Rectangle, Default::default())
}

impl Look {
    pub(super) fn of(src: &Item, on: Attrs) -> Look {
        let mut look = Look {
            item: plain_item(),
            on,
            of_text_frame: src.is_text_frame(),
            of_group: src.is_group(),
            shows: [!src.fill.is_none(), !src.stroke.is_none()],
            sampled: None,
        };
        let mut item = plain_item();
        look.copy(src, &mut item, on);
        look.item = item;
        look
    }

    /// What `object.matchAttributes` copies from `src`.
    pub(crate) fn matching(src: &Item) -> Look {
        Look::of(src, Attrs::matched())
    }

    /// `color`, sampled from a placed graphic, stands in for the fill's or the stroke's.
    pub(super) fn with_sampled(mut self, slot: Slot, color: Color) -> Look {
        self.sampled = Some((slot, color));
        self.shows[slot as usize] = true;
        match slot {
            Slot::Fill => (self.item.fill.gradient_angle, self.item.fill.tint) = (None, 1.0),
            Slot::Stroke => (self.item.stroke.gradient_angle, self.item.stroke.tint) = (None, 1.0),
        }
        self
    }

    pub(super) fn shows(&self, slot: Slot) -> bool {
        self.shows[slot as usize]
    }

    /// Give `dst` the attributes in `on`.
    pub(crate) fn put(&self, dst: &mut Item) {
        self.copy(&self.item, dst, self.on);
    }

    // The attribute structs are taken apart field by field, so one that gains a field stops here until it has an option.
    fn copy(&self, src: &Item, dst: &mut Item, on: Attrs) {
        let set = |a: Attr| on.has(a);
        // The Gradient Swatch tool's vector is in the source object's own space, so it stays behind.
        let Fill { swatch, tint, gradient_angle, gradient_vector: _, overprint } = &src.fill;
        if set(Attr::FillColor) {
            dst.fill.swatch.clone_from(swatch);
            (dst.fill.gradient_angle, dst.fill.gradient_vector) = (*gradient_angle, None);
        }
        if set(Attr::FillTint) {
            dst.fill.tint = *tint;
        }
        if set(Attr::FillOverprint) {
            dst.fill.overprint = *overprint;
        }
        let Stroke {
            swatch,
            tint,
            weight,
            kind,
            align,
            cap,
            join,
            miter_limit,
            start,
            end,
            gap_swatch,
            gap_tint,
            overprint,
            gap_overprint,
            gradient_angle,
            gradient_vector: _,
        } = &src.stroke;
        let to = &mut dst.stroke;
        if set(Attr::StrokeColor) {
            to.swatch.clone_from(swatch);
            (to.gradient_angle, to.gradient_vector) = (*gradient_angle, None);
        }
        if set(Attr::StrokeTint) {
            to.tint = *tint;
        }
        if set(Attr::StrokeWeight) {
            to.weight = *weight;
        }
        if set(Attr::StrokeType) {
            to.kind.clone_from(kind);
        }
        if set(Attr::StrokeAlign) {
            to.align = *align;
        }
        if set(Attr::StrokeCap) {
            to.cap = *cap;
        }
        if set(Attr::StrokeJoin) {
            to.join = *join;
        }
        if set(Attr::StrokeMiter) {
            to.miter_limit = *miter_limit;
        }
        if set(Attr::StrokeStart) {
            to.start = *start;
        }
        if set(Attr::StrokeEnd) {
            to.end = *end;
        }
        if set(Attr::GapColor) {
            to.gap_swatch.clone_from(gap_swatch);
        }
        if set(Attr::GapTint) {
            to.gap_tint = *gap_tint;
        }
        if set(Attr::StrokeOverprint) {
            to.overprint = *overprint;
        }
        if set(Attr::GapOverprint) {
            to.gap_overprint = *gap_overprint;
        }
        if set(Attr::Transparency) {
            (dst.opacity, dst.blend) = (src.opacity, src.blend);
        }
        copy_effects(&src.effects, &mut dst.effects, on);
        let text_level = self.of_text_frame && (dst.is_text_frame() || dst.id == ItemId(0));
        let Levels { fill, stroke, text } = &*src.levels;
        for (from, to, takes) in
            [(fill, &mut dst.levels.fill, true), (stroke, &mut dst.levels.stroke, true), (text, &mut dst.levels.text, text_level)]
        {
            if !takes {
                continue;
            }
            if set(Attr::Transparency) {
                (to.opacity, to.blend) = (from.opacity, from.blend);
            }
            copy_effects(&from.effects, &mut to.effects, on);
        }
        // Only a group has these.
        if set(Attr::Isolation) && self.of_group && (dst.is_group() || dst.id == ItemId(0)) {
            (dst.isolate, dst.knockout) = (src.isolate, src.knockout);
        }
        if set(Attr::Corners) {
            dst.corners = src.corners;
        }
        if set(Attr::TextWrap) {
            dst.wrap = src.wrap.clone();
            // A custom boundary is in the source object's own space.
            dst.wrap.clear_path();
        }
    }

    /// This look with its swatches brought into `d` from `library`, the source's swatches.
    fn adopted(&self, d: &mut Document, library: &Document, clash: SwatchClash) -> Look {
        let mut look = self.clone();
        // The sampled colour stands in below; the swatch under it isn't wanted.
        match look.sampled {
            Some((Slot::Fill, _)) => look.item.fill.swatch = designcraft_color::swatch::NONE.into(),
            Some((Slot::Stroke, _)) => look.item.stroke.swatch = designcraft_color::swatch::NONE.into(),
            None => {}
        }
        d.adopt_item_styles_and_swatches(library, std::slice::from_mut(&mut look.item), &mut SwatchAdoption::new(clash));
        match look.sampled {
            Some((Slot::Fill, c)) if look.on.has(Attr::FillColor) => look.item.fill.swatch = crate::cmd::style::color_swatch(d, c),
            Some((Slot::Stroke, c)) if look.on.has(Attr::StrokeColor) => look.item.stroke.swatch = crate::cmd::style::color_swatch(d, c),
            _ => {}
        }
        look
    }

    /// This look with only the attributes in `on`.
    pub(super) fn only(&self, on: Attrs) -> Look {
        let on = self.on.and(on);
        let mut item = plain_item();
        self.copy(&self.item, &mut item, on);
        Look { item, on, ..self.clone() }
    }

    /// Give objects `ids` of `d` these attributes. Whether any of them changed.
    pub(super) fn apply(&self, d: &mut Document, library: &Document, clash: SwatchClash, ids: &[ItemId]) -> bool {
        let look = self.adopted(d, library, clash);
        let mut changed = false;
        for id in ids {
            let Some(mut it) = d.item(*id).cloned() else { continue };
            look.put(&mut it);
            if let Some(old) = d.item_mut(*id).filter(|old| **old != it) {
                *old = it;
                changed = true;
            }
        }
        changed
    }

    /// Give the colours and stroke new objects are drawn with these attributes. Whether they changed.
    pub(super) fn apply_to_new_objects(&self, d: &mut Document, library: &Document, clash: SwatchClash) -> bool {
        let look = self.adopted(d, library, clash);
        let old = d.settings.new_object.clone();
        let mut it = plain_item();
        let NewObjectColors {
            fill,
            fill_tint,
            stroke,
            stroke_tint,
            stroke_weight,
            stroke_type,
            stroke_align,
            stroke_cap,
            stroke_join,
            stroke_miter_limit,
            stroke_start,
            stroke_end,
            gap_swatch,
            gap_tint,
            gap_overprint,
        } = old.clone();
        it.fill = Fill { swatch: fill, tint: fill_tint, ..Fill::none() };
        it.stroke = Stroke {
            swatch: stroke,
            tint: stroke_tint,
            weight: stroke_weight,
            kind: stroke_type,
            align: stroke_align,
            cap: stroke_cap,
            join: stroke_join,
            miter_limit: stroke_miter_limit,
            start: stroke_start,
            end: stroke_end,
            gap_swatch,
            gap_tint,
            gap_overprint,
            ..Stroke::default()
        };
        look.put(&mut it);
        d.settings.new_object = NewObjectColors {
            fill: it.fill.swatch,
            fill_tint: it.fill.tint,
            stroke: it.stroke.swatch,
            stroke_tint: it.stroke.tint,
            stroke_weight: it.stroke.weight,
            stroke_type: it.stroke.kind,
            stroke_align: it.stroke.align,
            stroke_cap: it.stroke.cap,
            stroke_join: it.stroke.join,
            stroke_miter_limit: it.stroke.miter_limit,
            stroke_start: it.stroke.start,
            stroke_end: it.stroke.end,
            gap_swatch: it.stroke.gap_swatch,
            gap_tint: it.stroke.gap_tint,
            gap_overprint: it.stroke.gap_overprint,
        };
        d.settings.new_object != old
    }

    /// The fill's or the stroke's swatch and, when it is copied, its tint, for text: the swatch as `d` has it, brought in
    /// from `library`. None when this look has no colour there.
    pub(super) fn text_color(&self, d: &mut Document, library: &Document, clash: SwatchClash, slot: Slot) -> Option<(String, Option<f32>)> {
        let (color, tint) = slot.attrs();
        if !self.on.has(color) {
            return None;
        }
        let (swatch, amount) = match slot {
            Slot::Fill => (&self.item.fill.swatch, self.item.fill.tint),
            Slot::Stroke => (&self.item.stroke.swatch, self.item.stroke.tint),
        };
        let name = match self.sampled {
            Some((s, c)) if s == slot => crate::cmd::style::color_swatch(d, c),
            _ => {
                let mut op = SwatchAdoption::new(clash);
                d.adopt_swatches(&library.swatches, BTreeSet::from([swatch.clone()]), &mut op);
                op.renamed.get(swatch).unwrap_or(swatch).clone()
            }
        };
        Some((name, self.on.has(tint).then_some(amount)))
    }
}

fn copy_effects(src: &Effects, dst: &mut Effects, on: Attrs) {
    let Effects {
        drop_shadow,
        feather,
        feather_options,
        inner_shadow,
        outer_glow,
        gradient_feather,
        inner_glow,
        bevel,
        satin,
        directional_feather,
    } = src;
    if on.has(Attr::DropShadow) {
        dst.drop_shadow = drop_shadow.clone();
    }
    if on.has(Attr::BasicFeather) {
        (dst.feather, dst.feather_options) = (*feather, feather_options.clone());
    }
    if on.has(Attr::InnerShadow) {
        dst.inner_shadow = inner_shadow.clone();
    }
    if on.has(Attr::OuterGlow) {
        dst.outer_glow = outer_glow.clone();
    }
    if on.has(Attr::GradientFeather) {
        dst.gradient_feather = gradient_feather.clone();
    }
    if on.has(Attr::InnerGlow) {
        dst.inner_glow = inner_glow.clone();
    }
    if on.has(Attr::Bevel) {
        dst.bevel = bevel.clone();
    }
    if on.has(Attr::Satin) {
        dst.satin = satin.clone();
    }
    if on.has(Attr::DirectionalFeather) {
        dst.directional_feather = directional_feather.clone();
    }
}
