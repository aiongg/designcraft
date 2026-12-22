use designcraft_doc::StyleKind;

use super::common::{bool_s, not_full, p, pkg_root, with_props};
use super::story::with_list_tab;
use super::{CHAR_BUILTINS, El, Ex, NO_PARA_ID, Node, OBJECT_BUILTINS, PARA_BUILTINS, Rule, TOC_STYLE_ID, TOC_STYLE_NAME, document, names, num, st};

impl<'a> Ex<'a> {
    // ---------- Styles.xml ----------

    pub(super) fn styles_part(&mut self) -> Vec<u8> {
        let d = self.d;
        let styles = d.styles.clone();
        let mut root = pkg_root("Styles");

        // Character styles.
        let mut cg = craft_idml::model::StyleGroupWriter::new(craft_idml::model::StyleKind::Character, self.fresh());
        for cs in &styles.character {
            let id = names::style_self("CharacterStyle", CHAR_BUILTINS, &cs.name);
            let mut el =
                El::new("CharacterStyle").attr("Self", &id).attr("Imported", "false").attr("Name", names::style_name_out(CHAR_BUILTINS, &cs.name));
            let mut props = Vec::new();
            if cs.name != st::NO_CHAR_STYLE {
                let based = cs.based_on.as_deref().filter(|b| *b != st::NO_CHAR_STYLE);
                match based {
                    Some(b) => props.push(p("BasedOn", "object", names::style_self("CharacterStyle", CHAR_BUILTINS, b))),
                    None => props.push(p("BasedOn", "string", "$ID/[No character style]")),
                }
                let above = self.above(|| {
                    let mut above = designcraft_doc::CharProps::default();
                    above.apply(&styles.char_style_attrs(based.unwrap_or(st::NO_CHAR_STYLE)));
                    above
                });
                self.char_attrs(&mut el, &mut props, &cs.chars, &above);
            }
            let mut el = with_props(el, props);
            if let Some(t) = styles.export_tag(&cs.name, true) {
                el.push(self.export_tag_map(t));
            }
            cg.insert(&cs.name, crate::xml::to_craft(&el));
        }
        push_style_groups(&mut root, cg, &styles, StyleKind::Character);

        // Paragraph styles.
        let mut pg = craft_idml::model::StyleGroupWriter::new(craft_idml::model::StyleKind::Paragraph, self.fresh());
        for ps in &styles.paragraph {
            let id = names::style_self("ParagraphStyle", PARA_BUILTINS, &ps.name);
            let mut el =
                El::new("ParagraphStyle").attr("Self", &id).attr("Name", names::style_name_out(PARA_BUILTINS, &ps.name)).attr("Imported", "false");
            let mut props = Vec::new();
            let (pa, ca) = if ps.name == designcraft_doc::NO_PARA_STYLE {
                // The root style carries the complete attribute set.
                let mut pa = designcraft_doc::ParaProps::common([&designcraft_doc::ParaProps::default()]);
                pa.merge(&ps.para);
                let mut ca = designcraft_doc::CharProps::common([&designcraft_doc::CharProps::default()]);
                ca.merge(&ps.chars);
                (pa, ca)
            } else {
                let next = ps.next_style.as_deref().unwrap_or(&ps.name);
                el.set("NextStyle", names::style_self("ParagraphStyle", PARA_BUILTINS, next));
                match ps.based_on.as_deref().filter(|b| *b != designcraft_doc::NO_PARA_STYLE) {
                    Some(b) => props.push(p("BasedOn", "object", names::style_self("ParagraphStyle", PARA_BUILTINS, b))),
                    None => props.push(p("BasedOn", "string", "$ID/[No paragraph style]")),
                }
                (ps.para.clone(), ps.chars.clone())
            };
            let parent = (ps.name != designcraft_doc::NO_PARA_STYLE).then(|| ps.based_on.as_deref().unwrap_or(designcraft_doc::NO_PARA_STYLE));
            let (parent_props, parent_chars) = match ps.based_on.as_deref() {
                Some(b) if ps.name != designcraft_doc::NO_PARA_STYLE => styles.resolve_para_style(b),
                _ => Default::default(),
            };
            let pa = with_list_tab(pa, || (styles.resolve_para_style(&ps.name).0, parent_props));
            self.para_attrs(&mut el, &mut props, &pa, parent);
            self.char_attrs(&mut el, &mut props, &ca, &parent_chars);
            let tag = styles.export_tag(&ps.name, false);
            if tag.is_some_and(|t| t.split) {
                el.set("SplitDocument", "true");
            }
            let mut el = with_props(el, props);
            if let Some(t) = tag {
                el.push(self.export_tag_map(t));
            }
            pg.insert(&ps.name, crate::xml::to_craft(&el));
        }
        push_style_groups(&mut root, pg, &styles, StyleKind::Paragraph);

        self.append_cell_styles(&mut root, &styles);
        self.append_table_styles(&mut root, &styles);
        // Named numbered lists.
        for l in &self.d.settings.lists {
            root.push(crate::xml::from_craft(
                craft_idml::model::NumberingListValues { name: l.name.clone(), continue_across_stories: l.continue_across_stories }.to_el(),
            ));
        }

        // Object styles.
        let mut og = craft_idml::model::StyleGroupWriter::new(craft_idml::model::StyleKind::Object, self.fresh());
        let mut have: Vec<&str> = styles.object.iter().map(|o| o.name.as_str()).collect();
        let defaults = designcraft_doc::Styles::default();
        let mut all: Vec<designcraft_doc::ObjectStyle> = styles.object.clone();
        for b in &defaults.object {
            if !have.contains(&b.name.as_str()) {
                all.push(b.clone());
                have.push(&b.name);
            }
        }
        for os in &all {
            let id = names::style_self("ObjectStyle", OBJECT_BUILTINS, &os.name);
            let mut el = El::new("ObjectStyle").attr("Self", &id).attr("Name", names::style_name_out(OBJECT_BUILTINS, &os.name));
            let mut props = Vec::new();
            if os.name != designcraft_doc::NO_OBJECT_STYLE {
                match os.based_on.as_deref().filter(|b| *b != designcraft_doc::NO_OBJECT_STYLE) {
                    Some(b) => props.push(p("BasedOn", "object", names::style_self("ObjectStyle", OBJECT_BUILTINS, b))),
                    None => props.push(p("BasedOn", "string", "$ID/[None]")),
                }
            }
            el.set("EnableFill", bool_s(os.fill.is_some()));
            el.set("EnableStroke", bool_s(os.stroke.is_some()));
            el.set("EnableParagraphStyle", bool_s(os.paragraph_style.is_some()));
            el.set("EnableTextFrameGeneralOptions", bool_s(os.text_frame.is_some()));
            el.set("EnableStrokeAndCornerOptions", bool_s(os.corners.is_some()));
            if let Some(anchored) = &os.anchored_options
                && let Some(enabled) = anchored.enabled
            {
                el.set("EnableAnchoredObjectOptions", bool_s(enabled));
            }
            if let Some(c) = &os.corners {
                for (n, c) in ["TopLeft", "TopRight", "BottomRight", "BottomLeft"].iter().zip(c.corners) {
                    el.set(&format!("{n}CornerOption"), names::corner_out(c.shape));
                    el.set(&format!("{n}CornerRadius"), num(c.size));
                }
            }
            let base = os.based_on.as_deref().unwrap_or(designcraft_doc::NO_OBJECT_STYLE);
            if let Some(f) = &os.fill {
                let (fill, tint) = self.paint(&f.swatch, f.tint, || self.style_gives_tint(base, |s| s.fill.as_ref().map(|f| f.tint)));
                el.set("FillColor", fill);
                el.set("FillTint", tint);
            }
            if let Some(s) = &os.stroke {
                self.stroke_attrs(&mut el, s, base);
            }
            // A full tint as none, as `paint_own` writes it for the other styles.
            let (fill_tint, stroke_tint) = (os.fill.as_ref().map(|f| f.tint), os.stroke.as_ref().map(|s| s.tint));
            if fill_tint.is_some_and(|t| self.full_as_none(t, 1.0)) && !self.style_gives_tint(base, |s| s.fill.as_ref().map(|f| f.tint)) {
                el.set("FillTint", -1);
            }
            if stroke_tint.is_some_and(|t| self.full_as_none(t, 1.0)) && !self.style_gives_tint(base, |s| s.stroke.as_ref().map(|s| s.tint)) {
                el.set("StrokeTint", -1);
            }
            if let Some(ps) = &os.paragraph_style {
                el.set("AppliedParagraphStyle", names::style_self("ParagraphStyle", PARA_BUILTINS, ps));
                el.set("ApplyNextParagraphStyle", bool_s(os.apply_next_style));
            }
            let mut el = with_props(el, props);
            if let Some(anchored) = &os.anchored_options
                && let Some(settings_attrs) = &anchored.settings
            {
                let mut settings = El::new("AnchoredObjectSetting");
                for (key, value) in settings_attrs {
                    settings.set(key, value);
                }
                el.push(settings);
            }
            if let Some(e) = &os.effects {
                el.push(self.object_style_transparency(&os.name, e));
            }
            if let Some(tf) = &os.text_frame {
                el.push(self.text_frame_pref(tf));
            }
            // Effects: a style with effects sets the drop shadow and feather, never blending.
            let has_fx = os.effects.is_some();
            el.push(crate::xml::from_craft(craft_idml::model::object_style_effects_category_settings(has_fx, has_fx)));
            og.insert(&os.name, crate::xml::to_craft(&el));
        }
        push_style_groups(&mut root, og, &styles, StyleKind::Object);
        for i in 0..self.toc_styles.len() {
            let el = self.toc_style_el(i);
            root.push(el);
        }
        document(&root)
    }

    fn object_style_transparency(&mut self, name: &str, e: &designcraft_doc::Effects) -> El {
        let kept = [
            ("Inner Shadow", e.inner_shadow.on),
            ("Outer Glow", e.outer_glow.on),
            ("Inner Glow", e.inner_glow.on),
            ("Bevel and Emboss", e.bevel.on),
            ("Satin", e.satin.on),
        ];
        let lost: Vec<&str> = kept.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
        if !lost.is_empty() {
            self.warnings.push(format!("object style {name}: {} are not written to the style", lost.join(", ")));
        }
        let mut t = El::new("TransparencySetting");
        for c in self.effect_els(e, true) {
            t.push(c);
        }
        t
    }

    /// A style's Export Tagging as its EPUB export tag map.
    fn export_tag_map(&mut self, t: &designcraft_doc::ExportTag) -> El {
        let model = craft_idml::model::EpubExportTagMap { tag: t.tag.clone(), class: t.class.clone(), split_document: t.split };
        crate::xml::from_craft(model.to_el(&self.fresh()))
    }

    /// The stroke a cell or table style writes for one edge: the settings of `side` over the stroke
    /// `whole` it sets on every edge. `above` is the edge as the styles it is based on give it.
    fn style_stroke_values(
        &self,
        whole: Option<&designcraft_doc::CellStroke>,
        side: &designcraft_doc::CellStrokeAttrs,
        above: &designcraft_doc::CellStrokeAttrs,
    ) -> craft_idml::model::StrokeValues {
        let mut out = craft_idml::model::StrokeValues::default();
        let whole = whole.map(|s| {
            let mut attrs = designcraft_doc::CellStrokeAttrs::from_stroke(s);
            if s.gap_color == designcraft_color::swatch::NONE && s.gap_tint == 1.0 {
                (attrs.gap_color, attrs.gap_tint) = (None, None);
            }
            attrs
        });
        if let Some(whole) = &whole {
            self.apply_partial_cell_stroke(&mut out, whole, above);
        }
        self.apply_partial_cell_stroke(&mut out, side, whole.as_ref().unwrap_or(above));
        out
    }

    fn apply_partial_cell_stroke(
        &self,
        out: &mut craft_idml::model::StrokeValues,
        attrs: &designcraft_doc::CellStrokeAttrs,
        above: &designcraft_doc::CellStrokeAttrs,
    ) {
        let (color, tint) = self.paint_own(attrs.color.as_deref(), attrs.tint, given(&above.color, above.tint));
        let (gap_color, gap_tint) = self.paint_own(attrs.gap_color.as_deref(), attrs.gap_tint, given(&above.gap_color, above.gap_tint));
        if let Some(value) = attrs.weight {
            out.weight = Some(value);
        }
        out.color = color.or(out.color.take());
        out.tint = tint.or(out.tint);
        if let Some(value) = &attrs.kind {
            out.kind = Some(names::stroke_type_out(value));
        }
        out.gap_color = gap_color.or(out.gap_color.take());
        out.gap_tint = gap_tint.or(out.gap_tint);
    }

    fn map_alt_fill_attrs(
        &self,
        attrs: &designcraft_doc::AltFillsAttrs,
        above: &designcraft_doc::AltFillsAttrs,
    ) -> craft_idml::model::AlternatingFillValues {
        let (first_color, first_tint) = self.paint_own(attrs.first_color.as_deref(), attrs.first_tint, given(&above.first_color, above.first_tint));
        let (next_color, next_tint) = self.paint_own(attrs.next_color.as_deref(), attrs.next_tint, given(&above.next_color, above.next_tint));
        craft_idml::model::AlternatingFillValues {
            first_count: attrs.first.map(f64::from),
            first_color,
            first_tint,
            next_count: attrs.next.map(f64::from),
            next_color,
            next_tint,
            skip_first: attrs.skip_first.map(f64::from),
            skip_last: attrs.skip_last.map(f64::from),
        }
    }

    fn map_alt_stroke_attrs(
        &self,
        attrs: &designcraft_doc::AltStrokesAttrs,
        above: &designcraft_doc::AltStrokesAttrs,
    ) -> craft_idml::model::AlternatingStrokeValues {
        let first = self.style_stroke_values(None, &attrs.first_stroke, &above.first_stroke);
        let next = self.style_stroke_values(None, &attrs.next_stroke, &above.next_stroke);
        craft_idml::model::AlternatingStrokeValues {
            first_count: attrs.first.map(f64::from),
            next_count: attrs.next.map(f64::from),
            first,
            next,
            skip_first: attrs.skip_first.map(f64::from),
            skip_last: attrs.skip_last.map(f64::from),
        }
    }

    fn append_cell_styles(&mut self, root: &mut El, styles: &designcraft_doc::Styles) {
        let mut cells = craft_idml::model::StyleGroupWriter::new(craft_idml::model::StyleKind::Cell, self.fresh());
        let none = El::new("CellStyle").attr("Self", "CellStyle/$ID/[None]").attr("AppliedParagraphStyle", NO_PARA_ID).attr("Name", "$ID/[None]");
        cells.insert(designcraft_doc::NO_CELL_STYLE, crate::xml::to_craft(&none));
        for cs in styles.cell.iter().filter(|c| c.name != designcraft_doc::NO_CELL_STYLE) {
            let mut insets = cs.insets.map_or([None; 4], |i| i.map(Some));
            for (slot, value) in insets.iter_mut().zip(cs.inset_overrides) {
                if let Some(value) = value {
                    *slot = Some(value);
                }
            }
            let base = cs.based_on.as_deref().unwrap_or(designcraft_doc::NO_CELL_STYLE);
            let above = self.above(|| designcraft_doc::resolve_cell_style(&styles.cell, base));
            let edge_strokes = std::array::from_fn(|i| self.style_stroke_values(cs.stroke.as_ref(), &cs.strokes[i], &above.strokes[i]));
            let (fill, fill_tint) = self.paint_own(cs.fill.as_deref(), cs.fill_tint, given(&above.fill, above.fill_tint));
            let model = craft_idml::model::CellStyleValues {
                self_id: Some(names::style_self("CellStyle", names::CELL_BUILTINS, &cs.name)),
                name: Some(names::style_name_out(names::CELL_BUILTINS, &cs.name)),
                based_on: (base != designcraft_doc::NO_CELL_STYLE).then(|| names::style_self("CellStyle", names::CELL_BUILTINS, base)),
                fill,
                fill_tint,
                insets,
                vertical_justification: cs.vj.map(|vj| names::vj_out(vj).into()),
                first_baseline: cs.first_baseline.map(|fb| names::first_baseline_out(fb).into()),
                first_baseline_min: cs.first_baseline_min,
                paragraph_style: cs.paragraph_style.as_deref().map(|ps| names::style_self("ParagraphStyle", PARA_BUILTINS, ps)),
                edge_strokes,
            };
            let mut el = crate::xml::from_craft(model.to_el());
            for (attrs, side) in cs.strokes.iter().zip(["TopEdge", "LeftEdge", "BottomEdge", "RightEdge"]) {
                set_stroke_overprints(&mut el, side, cs.stroke.as_ref(), attrs);
            }
            cells.insert(&cs.name, crate::xml::to_craft(&el));
        }
        push_style_groups(root, cells, styles, StyleKind::Cell);
    }

    fn append_table_styles(&mut self, root: &mut El, styles: &designcraft_doc::Styles) {
        let mut tables = craft_idml::model::StyleGroupWriter::new(craft_idml::model::StyleKind::Table, self.fresh());
        if !styles.table.iter().any(|s| s.name == designcraft_doc::NO_TABLE_STYLE) {
            let el = El::new("TableStyle").attr("Self", "TableStyle/$ID/[No table style]").attr("Name", "$ID/[No table style]");
            tables.insert(designcraft_doc::NO_TABLE_STYLE, crate::xml::to_craft(&el));
        }
        if !styles.table.iter().any(|s| s.name == designcraft_doc::BASIC_TABLE) {
            let el = with_props(
                El::new("TableStyle").attr("Self", "TableStyle/$ID/[Basic Table]").attr("Name", "$ID/[Basic Table]"),
                vec![p("BasedOn", "string", "$ID/[No table style]")],
            );
            tables.insert(designcraft_doc::BASIC_TABLE, crate::xml::to_craft(&el));
        }
        for ts in &styles.table {
            let cell_ref = |opt: &Option<String>| opt.as_deref().map(|n| names::style_self("CellStyle", names::CELL_BUILTINS, n));
            let above = self.above(|| styles.resolve_table_style(ts.based_on.as_deref().unwrap_or(designcraft_doc::NO_TABLE_STYLE)));
            let border_strokes = std::array::from_fn(|i| self.style_stroke_values(ts.border.as_ref(), &ts.borders[i], &above.borders[i]));
            let whole = ts.alt_rows.as_ref().map(|a| designcraft_doc::AltFillsAttrs {
                skip_first: None,
                skip_last: None,
                ..designcraft_doc::AltFillsAttrs::from_fills(a)
            });
            let mut row_fills = whole.as_ref().map(|a| self.map_alt_fill_attrs(a, &above.row_fills)).unwrap_or_default();
            let overlay = self.map_alt_fill_attrs(&ts.row_fills, whole.as_ref().unwrap_or(&above.row_fills));
            row_fills.first_count = overlay.first_count.or(row_fills.first_count);
            row_fills.first_color = overlay.first_color.or(row_fills.first_color);
            row_fills.first_tint = overlay.first_tint.or(row_fills.first_tint);
            row_fills.next_count = overlay.next_count.or(row_fills.next_count);
            row_fills.next_color = overlay.next_color.or(row_fills.next_color);
            row_fills.next_tint = overlay.next_tint.or(row_fills.next_tint);
            row_fills.skip_first = overlay.skip_first.or(row_fills.skip_first);
            row_fills.skip_last = overlay.skip_last.or(row_fills.skip_last);
            let based_on = (ts.name != designcraft_doc::NO_TABLE_STYLE).then(|| {
                let base = ts.based_on.as_deref().unwrap_or(designcraft_doc::NO_TABLE_STYLE);
                if base == designcraft_doc::NO_TABLE_STYLE {
                    "$ID/[No table style]".to_string()
                } else {
                    names::style_self("TableStyle", names::TABLE_BUILTINS, base)
                }
            });
            let model = craft_idml::model::TableStyleValues {
                name: Some(names::style_name_out(names::TABLE_BUILTINS, &ts.name)),
                based_on,
                header_cell_style: cell_ref(&ts.header),
                body_cell_style: cell_ref(&ts.body),
                footer_cell_style: cell_ref(&ts.footer),
                left_column_cell_style: cell_ref(&ts.left_column),
                right_column_cell_style: cell_ref(&ts.right_column),
                header_same_as_body: ts.header_same_as_body,
                footer_same_as_body: ts.footer_same_as_body,
                left_column_same_as_body: ts.left_column_same_as_body,
                right_column_same_as_body: ts.right_column_same_as_body,
                space_before: ts.space_before,
                space_after: ts.space_after,
                border_strokes,
                row_fills,
                column_fills: self.map_alt_fill_attrs(&ts.column_fills, &above.column_fills),
                row_strokes: self.map_alt_stroke_attrs(&ts.row_strokes, &above.row_strokes),
                column_strokes: self.map_alt_stroke_attrs(&ts.column_strokes, &above.column_strokes),
            };
            let self_id = names::style_self("TableStyle", names::TABLE_BUILTINS, &ts.name);
            let mut el = crate::xml::from_craft(model.to_el(&self_id));
            for (attrs, side) in ts.borders.iter().zip(["TopBorder", "LeftBorder", "BottomBorder", "RightBorder"]) {
                set_stroke_overprints(&mut el, side, ts.border.as_ref(), attrs);
            }
            for (strokes, kind) in [(&ts.row_strokes, "Row"), (&ts.column_strokes, "Column")] {
                set_stroke_overprints(&mut el, &format!("Start{kind}"), None, &strokes.first_stroke);
                set_stroke_overprints(&mut el, &format!("End{kind}"), None, &strokes.next_stroke);
            }
            tables.insert(&ts.name, crate::xml::to_craft(&el));
        }
        push_style_groups(root, tables, styles, StyleKind::Table);
    }

    /// The `i`th TOC style to write; the stories generated from it name it in `AppliedTOCStyle`.
    fn toc_style_el(&mut self, i: usize) -> El {
        let TocOut { self_id, name, settings: toc, generated, .. } = self.toc_styles[i].clone();
        let para = |n: &str| names::style_self("ParagraphStyle", PARA_BUILTINS, n);
        let chars = |n: Option<&str>| names::style_self("CharacterStyle", CHAR_BUILTINS, n.unwrap_or(designcraft_doc::NO_CHAR_STYLE));
        let entries = toc
            .entries
            .iter()
            .map(|e| {
                let format = e.entry_style.clone().unwrap_or_else(|| format!("TOC Level {}", e.level));
                let position = match e.page_number {
                    _ if !toc.page_numbers => "NoPageNumber",
                    designcraft_doc::TocPageNumber::After => "AfterEntry",
                    designcraft_doc::TocPageNumber::Before => "BeforeEntry",
                    designcraft_doc::TocPageNumber::None => "NoPageNumber",
                };
                craft_idml::model::TocStyleEntryValues {
                    style: Some(names::style_name_out(PARA_BUILTINS, &e.style)),
                    level: Some(e.level),
                    page_number_position: Some(position.into()),
                    separator: Some(names::toc_separator_out(e.separator.as_deref().unwrap_or("\t"))),
                    entry_style: Some(para(&format)),
                    page_number_style: Some(chars(e.page_number_style.as_deref())),
                    separator_style: Some(chars(e.separator_style.as_deref())),
                    sort: Some(e.sort),
                }
            })
            .collect();
        let model = craft_idml::model::TocStyleValues {
            self_id: Some(self_id),
            title: Some(toc.title.clone()),
            title_style: Some(para(toc.title_style.as_deref().unwrap_or("TOC Title"))),
            create_bookmarks: Some(toc.create_bookmarks),
            entries,
        };
        let mut el = crate::xml::from_craft(model.to_el(&name, || self.fresh()));
        // Entire Book scope exports true; otherwise an imported preference is kept.
        let book = toc.scope == designcraft_doc::TocScope::EntireBook || toc.idml_include_book_documents == Some(true);
        el.set("IncludeBookDocuments", if book { "true" } else { "false" });
        if let Some(from) = generated {
            let mut label = El::new("Label");
            label.push(El::new("KeyValuePair").attr("Key", names::GENERATED_TOC_STYLE_LABEL).attr("Value", from));
            el.children.insert(0, crate::xml::Node::El(El::new("Properties").child(label)));
        }
        el
    }

    /// `above` is the rule the paragraph style above gives.
    pub(super) fn rule(&mut self, el: &mut El, props: &mut Vec<El>, k: &str, r: &Rule, above: &Rule) {
        let (color, tint) = self.paint(&r.color, r.tint, || not_full(above.tint));
        let (gap_color, gap_tint) = self.paint(&r.gap_color, r.gap_tint, || not_full(above.gap_tint));
        el.set(k, bool_s(r.on));
        el.set(&format!("{k}LineWeight"), num(r.weight));
        el.set(&format!("{k}Tint"), tint);
        el.set(&format!("{k}Width"), if r.column_width { "ColumnWidth" } else { "TextWidth" });
        el.set(&format!("{k}Offset"), num(r.offset));
        el.set(&format!("{k}LeftIndent"), num(r.left_indent));
        el.set(&format!("{k}RightIndent"), num(r.right_indent));
        el.set(&format!("{k}Type"), names::stroke_type_out(&r.kind));
        // A gap in Text Color is a string property, as the rule's own colour is.
        if r.gap_color == designcraft_doc::TEXT_COLOR {
            props.push(p(&format!("{k}GapColor"), "string", designcraft_doc::TEXT_COLOR));
        } else {
            el.set(&format!("{k}GapColor"), gap_color);
        }
        el.set(&format!("{k}GapTint"), gap_tint);
        if k == "RuleAbove" {
            el.set("KeepRuleAboveInFrame", bool_s(r.keep_in_frame));
        }
        props.push(if r.color == designcraft_doc::TEXT_COLOR {
            p(&format!("{k}Color"), "string", designcraft_doc::TEXT_COLOR)
        } else {
            p(&format!("{k}Color"), "object", color)
        });
    }

    /// `style` is the object style above the stroke.
    pub(super) fn stroke_attrs(&self, el: &mut El, s: &designcraft_doc::Stroke, style: &str) {
        let (color, tint) = self.paint(&s.swatch, s.tint, || self.style_gives_tint(style, |o| o.stroke.as_ref().map(|s| s.tint)));
        let (gap_color, gap_tint) = self.paint(&s.gap_swatch, s.gap_tint, || self.style_gives_tint(style, |o| o.stroke.as_ref().map(|s| s.gap_tint)));
        el.set("StrokeColor", color);
        el.set("StrokeWeight", num(if s.is_none() { 0.0 } else { s.weight }));
        el.set("StrokeTint", tint);
        el.set("StrokeType", names::stroke_type_out(&s.kind));
        el.set("StrokeAlignment", names::stroke_align_out(s.align));
        el.set("EndCap", names::cap_out(s.cap));
        el.set("EndJoin", names::join_out(s.join));
        el.set("MiterLimit", num(s.miter_limit));
        el.set("LeftLineEnd", names::arrow_out(s.start));
        el.set("RightLineEnd", names::arrow_out(s.end));
        el.set("GapColor", gap_color);
        el.set("GapTint", gap_tint);
        el.set("OverprintStroke", bool_s(s.overprint));
        el.set("OverprintGap", bool_s(s.gap_overprint));
    }
}

/// A colour and tint a style may leave unset, as [`Ex::paint_own`] takes the pair above a level.
fn given(color: &Option<String>, tint: Option<f32>) -> (&str, f32) {
    (color.as_deref().unwrap_or_default(), tint.unwrap_or(1.0))
}

/// craft-idml's kind for ours.
fn idml_kind(kind: StyleKind) -> craft_idml::model::StyleKind {
    match kind {
        StyleKind::Paragraph => craft_idml::model::StyleKind::Paragraph,
        StyleKind::Character => craft_idml::model::StyleKind::Character,
        StyleKind::Object => craft_idml::model::StyleKind::Object,
        StyleKind::Cell => craft_idml::model::StyleKind::Cell,
        StyleKind::Table => craft_idml::model::StyleKind::Table,
    }
}

/// Appends to `root` the root style group `writer` holds, with an empty group element for each stored group of
/// `kind` that no style is in: the writer only makes the groups its styles are in. Ids and names follow the
/// writer's (`ParagraphStyleGroup/A%3aB`, `Name="B"`), so a later group of the same path is the same element.
fn push_style_groups(root: &mut El, writer: craft_idml::model::StyleGroupWriter, styles: &designcraft_doc::Styles, kind: StyleKind) {
    fn self_ids(el: &El, out: &mut std::collections::HashSet<String>) {
        out.extend(el.get("Self").map(str::to_string));
        for c in &el.children {
            if let Node::El(e) = c {
                self_ids(e, out);
            }
        }
    }
    /// Gives each group element under `el` whose `Self` an earlier one took the first free suffixed id. Styles don't
    /// name their group's `Self`, so renaming it changes no reference.
    fn unique_group_ids(el: &mut El, group: &str, seen: &mut std::collections::HashSet<String>) {
        for c in &mut el.children {
            let Node::El(e) = c else { continue };
            if e.local() == group
                && let Some(base) = e.get("Self").map(str::to_string)
            {
                let (mut id, mut n) = (base.clone(), 1);
                while seen.contains(&id) {
                    n += 1;
                    id = format!("{base}_{n}");
                }
                if id != base {
                    e.set("Self", &id);
                }
                seen.insert(id);
            }
            unique_group_ids(e, group, seen);
        }
    }
    let group = idml_kind(kind).group();
    let mut out = crate::xml::from_craft(writer.to_el());
    // `:` joins the segments, so `A:B` and `A/B` would share an id: a taken one gets a suffix, for the groups the
    // writer made from style names and for the empty ones added below.
    unique_group_ids(&mut out, group, &mut std::collections::HashSet::new());
    let mut taken = std::collections::HashSet::new();
    self_ids(&out, &mut taken);
    for path in styles.groups.of(kind) {
        if designcraft_doc::check_group_path(path).is_err() {
            continue;
        }
        let mut el = &mut out;
        let mut full = String::new();
        for segment in path.split('/').take(designcraft_doc::MAX_GROUP_DEPTH) {
            if !full.is_empty() {
                full.push(':');
            }
            full.push_str(segment);
            let found = el.children.iter().position(|c| matches!(c, Node::El(e) if e.local() == group && e.get("Name") == Some(segment)));
            let at = match found {
                Some(at) => at,
                None => {
                    let base = format!("{group}/{}", names::escape_id(&full));
                    let (mut id, mut n) = (base.clone(), 1);
                    while taken.contains(&id) {
                        n += 1;
                        id = format!("{base}_{n}");
                    }
                    taken.insert(id.clone());
                    el.push(El::new(group).attr("Self", id).attr("Name", segment));
                    el.children.len() - 1
                }
            };
            let Some(Node::El(next)) = el.children.get_mut(at) else { break };
            el = next;
        }
    }
    root.push(out);
}

/// A TOC style element to write and the stories generated from it.
#[derive(Clone)]
pub(super) struct TocOut {
    pub self_id: String,
    pub name: String,
    pub settings: designcraft_doc::TocStyle,
    pub stories: Vec<designcraft_doc::StoryId>,
    /// Made for one table's own settings: the saved style that table was made from, or "".
    pub generated: Option<String>,
}

/// Each saved TOC style, then one for each table of contents whose settings aren't those of the
/// saved style it was made from (or that has none): the default TOC style first, then
/// "Table of Contents", "Table of Contents 2", … under names and ids no other element has, each
/// labelled [`names::GENERATED_TOC_STYLE_LABEL`] so an import doesn't take it for a saved style.
pub(super) fn toc_styles_out(d: &designcraft_doc::Document) -> Vec<TocOut> {
    let self_of = |name: &str| names::style_self("TOCStyle", &[], name);
    // The id older exports gave the one generated style is read as the default style, so a saved
    // style of that id gets another one (its Name is kept); no id repeats a saved style's own.
    let saved_ids: Vec<String> = d.toc_styles.iter().map(|t| self_of(&t.name)).collect();
    let id_of = |name: &str| {
        let id = self_of(name);
        if id != names::OLD_GENERATED_TOC_STYLE_ID {
            return id;
        }
        (1..).map(|n| format!("{id} saved {n}")).find(|c| !saved_ids.contains(c)).unwrap_or(id)
    };
    let mut out: Vec<TocOut> = d
        .toc_styles
        .iter()
        .map(|t| TocOut { self_id: id_of(&t.name), name: t.name.clone(), settings: t.clone(), stories: Vec::new(), generated: None })
        .collect();
    let mut n = 0;
    for toc in d.tocs.iter().filter(|t| d.story(t.story).is_some()) {
        let settings = designcraft_doc::TocStyle {
            name: String::new(),
            title: toc.title.clone(),
            title_style: toc.title_style.clone(),
            entries: toc.entries.clone(),
            page_numbers: toc.page_numbers,
            create_bookmarks: toc.create_bookmarks,
            scope: toc.scope,
            idml_include_book_documents: toc.idml_include_book_documents,
        };
        // Only a `true` preference is written differently from none.
        let book = |t: &designcraft_doc::TocStyle| designcraft_doc::TocStyle {
            idml_include_book_documents: t.idml_include_book_documents.filter(|b| *b),
            ..t.clone()
        };
        let same = |o: &TocOut| {
            toc.style.as_deref() == Some(o.name.as_str())
                && book(&o.settings) == book(&designcraft_doc::TocStyle { name: o.name.clone(), ..settings.clone() })
        };
        if let Some(o) = out.iter_mut().find(|o| same(o)) {
            o.stories.push(toc.story);
            continue;
        }
        let taken = |out: &[TocOut], id: &str, name: &str| out.iter().any(|o| o.self_id == id || o.name == name);
        let (self_id, name) = if taken(&out, TOC_STYLE_ID, TOC_STYLE_NAME) {
            loop {
                n += 1;
                let name = if n == 1 { "Table of Contents".to_string() } else { format!("Table of Contents {n}") };
                if !taken(&out, &self_of(&name), &name) {
                    break (self_of(&name), name);
                }
            }
        } else {
            (TOC_STYLE_ID.to_string(), TOC_STYLE_NAME.to_string())
        };
        out.push(TocOut { self_id, name, settings, stories: vec![toc.story], generated: Some(toc.style.clone().unwrap_or_default()) });
    }
    out
}

/// A style's `{prefix}StrokeOverprint` and `{prefix}StrokeGapOverprint`: its own value, else the one of the stroke
/// `base` it sets on every side. A false is written too, so it overrides a parent style's true; a flag the style
/// leaves unset is left out.
fn set_stroke_overprints(el: &mut El, prefix: &str, base: Option<&designcraft_doc::CellStroke>, attrs: &designcraft_doc::CellStrokeAttrs) {
    let flags =
        [(attrs.overprint, base.map(|b| b.overprint), "StrokeOverprint"), (attrs.gap_overprint, base.map(|b| b.gap_overprint), "StrokeGapOverprint")];
    for (own, from_base, key) in flags {
        if let Some(on) = own.or(from_base) {
            el.set(&format!("{prefix}{key}"), if on { "true" } else { "false" });
        }
    }
}
