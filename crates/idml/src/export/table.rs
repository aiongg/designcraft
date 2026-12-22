use super::common::{bool_s, not_full, uid};
use super::{Affine, CharFormat, Content, El, Ex, Item, ParaFormat, Shape, names, num};

impl<'a> Ex<'a> {
    /// `above` gives the stroke that a style sets where `s` goes.
    fn cell_stroke_attrs(&self, el: &mut El, prefix: &str, s: &designcraft_doc::CellStroke, above: impl Fn() -> designcraft_doc::CellStrokeAttrs) {
        let (color, tint) = self.paint(&s.color, s.tint, || not_full(above().tint));
        el.set(&format!("{prefix}StrokeWeight"), num(s.weight));
        el.set(&format!("{prefix}StrokeColor"), color);
        el.set(&format!("{prefix}StrokeTint"), tint);
        el.set(&format!("{prefix}StrokeType"), names::stroke_type_out(&s.kind));
        if s.gap_color != designcraft_color::swatch::NONE || s.gap_tint != 1.0 {
            let (color, tint) = self.paint(&s.gap_color, s.gap_tint, || not_full(above().gap_tint));
            el.set(&format!("{prefix}StrokeGapColor"), color);
            el.set(&format!("{prefix}StrokeGapTint"), tint);
        }
        // Written off too, so a cell's or table's own stroke overrides a style that turns overprint on.
        el.set(&format!("{prefix}StrokeOverprint"), bool_s(s.overprint));
        el.set(&format!("{prefix}StrokeGapOverprint"), bool_s(s.gap_overprint));
    }

    /// A cell's diagonal lines, Diagonal In Front and their stroke, when they are not the defaults.
    fn cell_diagonal_attrs(&self, el: &mut El, d: &designcraft_doc::CellDiagonal) {
        use designcraft_doc::DiagonalLines::{Crossed, TopLeft, TopRight};
        if d.is_default() {
            return;
        }
        el.set("TopLeftDiagonalLine", bool_s(matches!(d.lines, TopLeft | Crossed)));
        el.set("TopRightDiagonalLine", bool_s(matches!(d.lines, TopRight | Crossed)));
        el.set("DiagonalLineInFront", bool_s(d.in_front));
        self.cell_stroke_attrs(el, "DiagonalLine", &d.stroke, Default::default);
    }

    /// `<Table>` with rows, columns and cells (cell names are `column:row`).
    pub(super) fn table_el(&mut self, t: &designcraft_doc::Table) -> El {
        let id = uid(t.id);
        let (h, f) = (t.header_rows(), t.footer_rows());
        let mut el = El::new("Table")
            .attr("Self", &id)
            .attr("HeaderRowCount", h)
            .attr("FooterRowCount", f)
            .attr("BodyRowCount", t.nrows() - h - f)
            .attr("ColumnCount", t.ncols())
            .attr(
                "AppliedTableStyle",
                names::style_self("TableStyle", names::TABLE_BUILTINS, if t.style.is_empty() { designcraft_doc::BASIC_TABLE } else { &t.style }),
            )
            .attr(
                "TableDirection",
                if t.options.direction == designcraft_doc::TextDirection::RightToLeft { "RightToLeftDirection" } else { "LeftToRightDirection" },
            )
            .attr("SpaceBefore", num(t.options.space_before))
            .attr("SpaceAfter", num(t.options.space_after))
            .attr("HeaderBehavior", if t.options.repeat_header { "RepeatOnEachTextColumn" } else { "RepeatOnce" })
            .attr("FooterBehavior", if t.options.repeat_footer { "RepeatOnEachTextColumn" } else { "RepeatOnce" })
            .attr("BreakHeaders", break_out(t.options.header_break))
            .attr("BreakFooters", break_out(t.options.footer_break))
            .attr("SkipFirstHeader", bool_s(t.options.skip_first_header))
            .attr("SkipLastFooter", bool_s(t.options.skip_last_footer))
            .attr(
                "StrokeOrder",
                match t.options.stroke_order {
                    designcraft_doc::StrokeOrder::BestJoins => "BestJoins",
                    designcraft_doc::StrokeOrder::RowsInFront => "RowOnTop",
                    designcraft_doc::StrokeOrder::ColumnsInFront => "ColumnOnTop",
                    designcraft_doc::StrokeOrder::Legacy => "InDesign2Compatibility",
                },
            );
        let right = t.options.header_cols_side == designcraft_doc::HeaderSide::Right;
        if t.options.header_cols > 0 {
            el.set("NumHeaderColumns", t.options.header_cols);
        }
        // The right side is kept without header columns too, for the ones added later.
        if t.options.header_cols > 0 || right {
            el.set("HeaderColumnsPosition", if right { "Right" } else { "Left" });
        }
        let d = self.d;
        let style = || d.styles.resolve_table_style(if t.style.is_empty() { designcraft_doc::BASIC_TABLE } else { &t.style });
        for (i, side) in ["Top", "Left", "Bottom", "Right"].iter().enumerate() {
            self.cell_stroke_attrs(&mut el, &format!("{side}Border"), t.options.border_for(i), || style().borders[i].clone());
        }
        for (kind, alt) in [("Row", &t.options.alt_rows), ("Column", &t.options.alt_cols)] {
            if let Some(a) = alt {
                let above = || if kind == "Row" { style().row_fills } else { style().column_fills };
                let (first, first_tint) = self.paint(&a.first_color, a.first_tint, || not_full(above().first_tint));
                let (next, next_tint) = self.paint(&a.next_color, a.next_tint, || not_full(above().next_tint));
                el.set(&format!("Start{kind}FillColor"), first);
                el.set(&format!("Start{kind}FillCount"), a.first);
                el.set(&format!("Start{kind}FillTint"), first_tint);
                el.set(&format!("End{kind}FillColor"), next);
                el.set(&format!("End{kind}FillCount"), a.next);
                el.set(&format!("End{kind}FillTint"), next_tint);
                el.set(&format!("SkipFirstAlternatingFill{kind}s"), a.skip_first);
                el.set(&format!("SkipLastAlternatingFill{kind}s"), a.skip_last);
            } else {
                // A local off value must override any enabled pattern in the named style.
                el.set(&format!("Start{kind}FillCount"), 0);
                el.set(&format!("End{kind}FillCount"), 0);
            }
        }
        for (kind, strokes) in [("Row", &t.options.row_strokes), ("Column", &t.options.column_strokes)] {
            if let Some(strokes) = strokes {
                el.set(&format!("Start{kind}StrokeCount"), strokes.first);
                el.set(&format!("End{kind}StrokeCount"), strokes.next);
                let above = || if kind == "Row" { style().row_strokes } else { style().column_strokes };
                self.cell_stroke_attrs(&mut el, &format!("Start{kind}"), &strokes.first_stroke, || above().first_stroke);
                self.cell_stroke_attrs(&mut el, &format!("End{kind}"), &strokes.next_stroke, || above().next_stroke);
                if kind == "Column" {
                    el.attrs.retain(|(key, _)| key != "EndColumnStrokeType");
                    el.set("EndColumnLineStyle", names::stroke_type_out(&strokes.next_stroke.kind));
                }
                el.set(&format!("SkipFirstAlternatingStroke{kind}s"), strokes.skip_first);
                el.set(&format!("SkipLastAlternatingStroke{kind}s"), strokes.skip_last);
            } else {
                el.set(&format!("Start{kind}StrokeCount"), 0);
                el.set(&format!("End{kind}StrokeCount"), 0);
            }
        }
        for (r, row) in t.rows.iter().enumerate() {
            el.push(row_el(&id, r, row));
        }
        for (c, col) in t.columns.iter().enumerate() {
            el.push(El::new("Column").attr("Self", format!("{id}Column{c}")).attr("Name", c).attr("SingleColumnWidth", num(col.width)));
        }
        let owners = t.owners();
        for r in 0..t.nrows() {
            for c in 0..t.ncols() {
                if owners[r * t.ncols() + c] != (r, c) {
                    continue;
                }
                let Some(cell) = t.cell(r, c) else { continue };
                let vj = match cell.vj {
                    designcraft_doc::VerticalJustification::Top => "TopAlign",
                    designcraft_doc::VerticalJustification::Center => "CenterAlign",
                    designcraft_doc::VerticalJustification::Bottom => "BottomAlign",
                    designcraft_doc::VerticalJustification::Justify => "JustifyAlign",
                };
                let style = || designcraft_doc::resolve_cell_style(&d.styles.cell, &cell.style);
                let (fill, fill_tint) = self.paint(&cell.fill, cell.fill_tint, || not_full(style().fill_tint));
                let mut ce = El::new("Cell")
                    .attr("Self", format!("{id}i{}", r * t.ncols() + c))
                    .attr("Name", format!("{c}:{r}"))
                    .attr("RowSpan", cell.row_span)
                    .attr("ColumnSpan", cell.col_span)
                    .attr(
                        "AppliedCellStyle",
                        names::style_self(
                            "CellStyle",
                            names::CELL_BUILTINS,
                            // A style the cell's regions give it comes from the table style.
                            cell.direct_style().unwrap_or(designcraft_doc::NO_CELL_STYLE),
                        ),
                    )
                    .attr("FillColor", fill)
                    .attr("FillTint", fill_tint)
                    .attr("TopInset", num(cell.insets[0]))
                    .attr("LeftInset", num(cell.insets[1]))
                    .attr("BottomInset", num(cell.insets[2]))
                    .attr("RightInset", num(cell.insets[3]))
                    .attr("TextTopInset", num(cell.insets[0]))
                    .attr("TextLeftInset", num(cell.insets[1]))
                    .attr("TextBottomInset", num(cell.insets[2]))
                    .attr("TextRightInset", num(cell.insets[3]))
                    .attr("VerticalJustification", vj)
                    .attr("FirstBaselineOffset", names::first_baseline_out(cell.first_baseline))
                    .attr("MinimumFirstBaselineOffset", num(cell.first_baseline_min))
                    .attr("RotationAngle", num(cell.rotation));
                if let Some(a) = cell.gradient_angle {
                    ce.set("GradientFillAngle", num(a));
                }
                cell_option_attrs(&mut ce, cell);
                self.cell_diagonal_attrs(&mut ce, &cell.diagonal);
                for (i, side) in ["TopEdge", "LeftEdge", "BottomEdge", "RightEdge"].iter().enumerate() {
                    // Do not turn absent native defaults into explicit shared-edge candidates.
                    if cell.stroke_defined[i]
                        || cell.border_overrides[i]
                        || cell.stroke_priorities[i] != 0
                        || cell.strokes[i] != designcraft_doc::CellStroke::default()
                    {
                        self.cell_stroke_attrs(&mut ce, side, &cell.strokes[i], || style().strokes[i].clone());
                    }
                    let priority = if cell.border_overrides[i] && !cell.stroke_defined[i] {
                        cell.stroke_priorities[i].max(1)
                    } else {
                        cell.stroke_priorities[i]
                    };
                    if priority != 0 {
                        ce.set(&format!("{side}StrokePriority"), priority);
                    }
                }
                let mut paras = self.story_paras(&cell.text);
                // A graphic cell holds its image as an inline object in the cell's first paragraph.
                if let Some(g) = &cell.graphic
                    && let Some(object) = self.cell_graphic_el(g)
                {
                    let mut range = self.csr_el(&CharFormat::default(), &ParaFormat::default());
                    range.push(object);
                    match paras.first_mut() {
                        Some(first) => first.push(range),
                        None => {
                            let mut psr = self.psr_el(&ParaFormat::default());
                            psr.push(range);
                            paras.push(psr);
                        }
                    }
                }
                for psr in paras {
                    ce.push(psr);
                }
                el.push(ce);
            }
        }
        el
    }

    /// `CaptionParagraphCount` and `CaptionPosition` of the table anchored in paragraph `anchor` of
    /// `s`: the run of paragraphs flagged as its caption on the side its options name. A position
    /// before the table is kept without a caption too, for the caption paragraphs added later.
    pub(super) fn caption_attrs(el: &mut El, s: &designcraft_doc::Story, t: &designcraft_doc::Table) {
        let before = t.options.caption_position == designcraft_doc::CaptionPosition::Before;
        let count = s.caption_paras(t.id).len();
        if count > 0 {
            el.set("CaptionParagraphCount", count);
        }
        if count > 0 || before {
            el.set("CaptionPosition", if before { "BeforeTable" } else { "AfterTable" });
        }
    }

    /// The frame of a table cell's graphic: an inline `Rectangle` around the shown image, or `None`
    /// when the graphic's asset is missing.
    fn cell_graphic_el(&mut self, g: &designcraft_doc::Graphic) -> Option<El> {
        self.d.assets.get(&g.asset)?;
        let shown = g.xf.transform_rect_bbox(designcraft_geom::Rect::new(0.0, 0.0, g.size.0, g.size.1));
        let layer = self.d.layers.first().map(|l| l.id).unwrap_or(designcraft_doc::ids::LayerId(0));
        let mut item = Item::new(designcraft_doc::ids::ItemId(0), layer, Shape::Rectangle, designcraft_geom::shapes::rectangle(shown));
        item.content = Content::Graphic(g.clone());
        let mut el = self.item_el(&item, Affine::IDENTITY);
        el.set("Self", self.fresh());
        el.push(El::new("AnchoredObjectSetting").attr("AnchoredPosition", "InlinePosition").attr("AnchorYoffset", "0"));
        Some(el)
    }
}

/// A table's `<Row>`: height and kind, Maximum, Start Row and Keep with Next Row.
fn row_el(id: &str, r: usize, row: &designcraft_doc::Row) -> El {
    let exact = row.mode == designcraft_doc::RowHeightMode::Exactly;
    let mut re = El::new("Row")
        .attr("Self", format!("{id}Row{r}"))
        .attr("Name", r)
        .attr("SingleRowHeight", num(row.height.max(3.0)))
        .attr("MinimumHeight", num(row.height.max(0.0)))
        .attr("AutoGrow", bool_s(!exact));
    if row.start != designcraft_doc::StartParagraph::Anywhere {
        re.set("StartRow", names::start_para_out(row.start));
    }
    if row.keep_with_next {
        re.set("KeepWithNextRow", "true");
    }
    if row.max_height != designcraft_doc::DEFAULT_MAX_ROW_HEIGHT {
        re.set("MaximumHeight", num(row.max_height));
    }
    re
}

/// A `<Cell>`'s fill overprint, graphic insets and Clip Contents to Cell switches.
fn cell_option_attrs(ce: &mut El, cell: &designcraft_doc::Cell) {
    if cell.fill_overprint {
        ce.set("OverprintFill", "true");
    }
    // Paragraph Spacing Limit is read but not written: its IDML attribute name is not yet
    // confirmed from a file the reference application wrote.
    // A text cell keeps its graphic options for when it becomes a graphic cell.
    let graphic = cell.graphic.is_some();
    if graphic || cell.graphic_insets.is_some() {
        let insets = cell.graphic_box_insets();
        for (i, side) in ["Top", "Left", "Bottom", "Right"].iter().enumerate() {
            ce.set(&format!("Graphic{side}Inset"), num(insets[i]));
        }
    }
    if graphic || !cell.clip_graphic {
        ce.set("ClipContentToGraphicCell", bool_s(cell.clip_graphic));
    }
    if graphic {
        // Older readers know only `ClipContentToCell`. It is also read as the text switch when
        // `ClipContentToTextCell` is absent, so a graphic cell states both.
        ce.set("ClipContentToCell", bool_s(cell.clip_graphic));
    }
    if graphic || cell.clip_text {
        ce.set("ClipContentToTextCell", bool_s(cell.clip_text));
    }
}

fn break_out(b: designcraft_doc::Break) -> &'static str {
    match b {
        designcraft_doc::Break::EveryColumn => "InAllTextColumns",
        designcraft_doc::Break::OncePerFrame => "OncePerTextFrame",
        designcraft_doc::Break::OncePerPage => "OncePerPage",
    }
}
