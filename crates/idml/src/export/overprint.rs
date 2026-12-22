//! A spot swatch that overprints by default, written for IDML, where a colour has no such setting:
//! everything painted in one gets the overprint attribute of its own instead.

use std::sync::Arc;

use designcraft_color::swatch::overprints_by_default;
use designcraft_doc::cjk_settings::AdornmentOverprint;
use designcraft_doc::{
    CellStroke, CellStrokeAttrs, CharAttrs, Content, Document, Fill, Item, ParaAttrs, Rule, Story, Stroke, Styles, TEXT_COLOR, Table,
};

/// How many swatches overprint by default.
pub(super) fn default_count(d: &Document) -> usize {
    d.swatches.iter().filter(|w| w.is_spot_color() && w.overprint).count()
}

/// `d` with the swatches' defaults set on what uses them, or `None` when no swatch has one. What
/// DesignCraft has no attribute for (text, cell style and alternating fills) is left to the
/// writers ([`super::Ex::swatch_overprint`]).
///
/// An attribute a style or a run inherits is set wherever the paint or the attribute itself is set,
/// off as well as on, so that no level inherits the flag another level's swatch needed.
pub(super) fn with_defaults_on_objects(d: &Document) -> Option<Document> {
    if default_count(d) == 0 {
        return None;
    }
    let mut out = d.clone();
    let bake = Bake { d };
    bake.styles(out.styles_mut());
    for sp in out.spreads.iter_mut().chain(out.parents.iter_mut()) {
        for it in &mut Arc::make_mut(sp).items {
            bake.item(Arc::make_mut(it));
        }
    }
    for sid in out.stories.keys().copied().collect::<Vec<_>>() {
        if let Some(story) = out.story_mut(sid) {
            story.for_each_text_mut(&mut |st| bake.story(st));
            for note in &mut story.endnotes {
                Arc::make_mut(note).text.for_each_text_mut(&mut |st| bake.story(st));
            }
        }
    }
    Some(out)
}

/// Sets the flags, reading swatches and inherited values from the document as it is.
struct Bake<'a> {
    d: &'a Document,
}

impl Bake<'_> {
    fn on(&self, swatch: &str) -> bool {
        overprints_by_default(&self.d.swatches, swatch)
    }

    fn fill(&self, f: &mut Fill) {
        f.overprint |= self.on(&f.swatch);
    }

    fn stroke(&self, s: &mut Stroke) {
        s.overprint |= self.on(&s.swatch);
        s.gap_overprint |= self.on(&s.gap_swatch);
    }

    fn cell_stroke(&self, s: &mut CellStroke) {
        s.overprint |= self.on(&s.color);
        s.gap_overprint |= self.on(&s.gap_color);
    }

    /// `eff`: the same stroke with what it inherits.
    fn stroke_attrs(&self, a: &mut CellStrokeAttrs, eff: &CellStrokeAttrs) {
        let flag = |own: Option<bool>, color: &Option<String>| Some(own == Some(true) || color.as_deref().is_some_and(|c| self.on(c)));
        if a.color.is_some() || a.overprint.is_some() {
            a.overprint = flag(eff.overprint, &eff.color);
        }
        if a.gap_color.is_some() || a.gap_overprint.is_some() {
            a.gap_overprint = flag(eff.gap_overprint, &eff.gap_color);
        }
    }

    /// `text`: the colour of the paragraph's text, for a rule in Text Color.
    fn rule(&self, r: &mut Rule, text: &str) {
        let on = |color: &str| self.on(if color == TEXT_COLOR { text } else { color });
        r.overprint |= on(&r.color);
        r.gap_overprint |= on(&r.gap_color);
    }

    /// `eff`: the paragraph's or style's attributes with what it inherits; `text`: its text colour.
    fn para(&self, a: &mut ParaAttrs, eff: &designcraft_doc::ParaProps, text: &str) {
        for r in [&mut a.rule_above, &mut a.rule_below].into_iter().flatten() {
            self.rule(r, text);
        }
        for (color, flag, eff_color, eff_flag) in [
            (&a.shading_color, &mut a.shading_overprint, &eff.shading_color, eff.shading_overprint),
            (&a.border_color, &mut a.border_overprint, &eff.border_color, eff.border_overprint),
            (&a.border_gap_color, &mut a.border_gap_overprint, &eff.border_gap_color, eff.border_gap_overprint),
        ] {
            if color.is_some() || flag.is_some() {
                *flag = Some(eff_flag || self.on(eff_color));
            }
        }
    }

    /// Kenten and ruby in a colour of their own; in the text's they follow the text's overprint.
    /// `eff`: the attributes with what they inherit.
    fn chars(&self, a: &mut CharAttrs, eff: &CharAttrs) {
        for (color, flag, eff_color, eff_flag) in [
            (&a.kenten_fill, &mut a.kenten_overprint_fill, &eff.kenten_fill, eff.kenten_overprint_fill),
            (&a.kenten_stroke, &mut a.kenten_overprint_stroke, &eff.kenten_stroke, eff.kenten_overprint_stroke),
            (&a.ruby_fill, &mut a.ruby_overprint_fill, &eff.ruby_fill, eff.ruby_overprint_fill),
            (&a.ruby_stroke, &mut a.ruby_overprint_stroke, &eff.ruby_stroke, eff.ruby_overprint_stroke),
        ] {
            if color.is_some() || flag.is_some() {
                let default = eff_color.as_deref().is_some_and(|c| self.on(c));
                *flag = Some(if default { AdornmentOverprint::On } else { eff_flag.unwrap_or_default() });
            }
        }
    }

    fn styles(&self, out: &mut Styles) {
        let styles = &self.d.styles;
        for s in &mut out.paragraph {
            let (para, text) = styles.resolve_para_style(&s.name);
            self.para(&mut s.para, &para, &text.fill);
            let mut chars = CharAttrs::default();
            for s in styles.para_chain(&s.name) {
                chars.merge(&s.chars);
            }
            self.chars(&mut s.chars, &chars);
        }
        for s in &mut out.character {
            self.chars(&mut s.chars, &styles.char_style_attrs(&s.name));
        }
        for s in &mut out.object {
            if let Some(f) = &mut s.fill {
                self.fill(f);
            }
            if let Some(st) = &mut s.stroke {
                self.stroke(st);
            }
        }
        for s in &mut out.cell {
            if let Some(st) = &mut s.stroke {
                self.cell_stroke(st);
            }
            let eff = designcraft_doc::resolve_cell_style(&styles.cell, &s.name);
            for (a, eff) in s.strokes.iter_mut().zip(&eff.strokes) {
                self.stroke_attrs(a, eff);
            }
        }
        for s in &mut out.table {
            if let Some(st) = &mut s.border {
                self.cell_stroke(st);
            }
            let eff = styles.resolve_table_style(&s.name);
            for (a, eff) in s.borders.iter_mut().zip(&eff.borders) {
                self.stroke_attrs(a, eff);
            }
            for (a, eff) in [(&mut s.row_strokes, &eff.row_strokes), (&mut s.column_strokes, &eff.column_strokes)] {
                self.stroke_attrs(&mut a.first_stroke, &eff.first_stroke);
                self.stroke_attrs(&mut a.next_stroke, &eff.next_stroke);
            }
        }
    }

    fn item(&self, it: &mut Item) {
        self.fill(&mut it.fill);
        self.stroke(&mut it.stroke);
        if let Content::Group { items } = &mut it.content {
            for k in items {
                self.item(Arc::make_mut(k));
            }
        }
    }

    fn table(&self, t: &mut Table) {
        let o = &mut t.options;
        self.cell_stroke(&mut o.border);
        for b in o.borders.iter_mut().flatten() {
            self.cell_stroke(b);
        }
        for s in [&mut o.row_strokes, &mut o.column_strokes].into_iter().flatten() {
            self.cell_stroke(&mut s.first_stroke);
            self.cell_stroke(&mut s.next_stroke);
        }
        for c in &mut t.cells {
            c.fill_overprint |= self.on(&c.fill);
            for s in &mut c.strokes {
                self.cell_stroke(s);
            }
            self.cell_stroke(&mut c.diagonal.stroke);
        }
    }

    /// One story's own text, anchored objects and tables (the text of cells and notes is a story
    /// of its own to the caller).
    fn story(&self, st: &mut Story) {
        let styles = &self.d.styles;
        let ranges = st.para_ranges();
        let props: Vec<_> = st.paras.iter().map(|p| styles.resolve_para(p)).collect();
        for (p, (para, text)) in st.paras.iter_mut().zip(&props) {
            self.para(&mut p.para, para, &text.fill);
        }
        let mut at = 0;
        for run in &mut st.chars {
            // A run with ruby or kenten settings of its own in more than one paragraph takes what
            // it inherits from the first.
            let pi = ranges.partition_point(|r| r.end <= at).min(st.paras.len().saturating_sub(1));
            at += run.len;
            let mut eff = CharAttrs::default();
            for s in st.paras.get(pi).map(|p| styles.para_chain(&p.style)).unwrap_or_default() {
                eff.merge(&s.chars);
            }
            eff.merge(&styles.char_style_attrs(&run.format.style));
            eff.merge(&run.format.over);
            self.chars(&mut run.format.over, &eff);
        }
        for o in &mut st.objects {
            self.item(&mut Arc::make_mut(o).item);
        }
        for t in st.tables.values_mut() {
            self.table(Arc::make_mut(t));
        }
    }
}
