//! Every place a document names a swatch: renaming a swatch makes them follow the new name, and
//! objects and text (with its tables and notes) pasted from another document bring the swatches
//! they name.

use std::cell::{Cell as Shared, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use designcraft_color::{Swatch, SwatchClass, SwatchValue};

use crate::attrs::{CharAttrs, ParaAttrs};
use crate::item::{Fill, Item, Stroke, TextFrameOptions};
use crate::notes::NoteRule;
use crate::story::Story;
use crate::styles::{AltFillsAttrs, AltStrokesAttrs, CellStrokeAttrs};
use crate::table::{AltFills, AltStrokes, Cell, CellStroke, DiagonalLines, Table, TableOptions};
use crate::{Document, ItemId, NewObjectColors, StyleKind, Styles};

/// The paragraph and character styles a paste or copy from another document brought in, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdoptedStyles {
    pub paragraph: BTreeSet<String>,
    pub character: BTreeSet<String>,
}

/// What a listed swatch that arrives does when this document defines its name differently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwatchClash {
    /// It takes a numbered name, and what names it follows: what comes from another document or a
    /// file looks as it did there. That is the lowest-numbered swatch here ("Red 2") defined as it
    /// is, else a new one under the first free number, so bringing it again adds nothing.
    #[default]
    Number,
    /// This document's definition is used: a copy pasted back into the document it was made in
    /// takes the swatch as it is now. An unnamed colour (a hidden swatch) is numbered all the same.
    Keep,
    /// This document's listed swatch takes the arriving definition, in its place in the list, and what
    /// uses it changes with it. Numbered all the same: an unnamed colour's name, a swatch that a tint
    /// or a gradient stop here could no longer be made from, and one that a placed graphic defines
    /// ([`Document::placed_spot_swatches`]).
    Replace,
}

/// The swatches one paste, copy or load brings in, shared by all its [`Document::adopt_swatches`]
/// calls, so a swatch that came in under a new name in one keeps it in the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwatchAdoption {
    pub clash: SwatchClash,
    /// The swatches that came in under a new name: the name in the source → the name here.
    pub renamed: BTreeMap<String, String>,
}

impl SwatchAdoption {
    pub fn new(clash: SwatchClash) -> Self {
        SwatchAdoption { clash, renamed: BTreeMap::new() }
    }

    /// Points `name` at the swatch's name here.
    fn follow(&self, name: &mut String) {
        if let Some(new) = self.renamed.get(name.as_str()) {
            name.clone_from(new);
        }
    }
}

/// What one [`Document::adopt_swatches`] call did, by the names the swatches have here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdoptedSwatches {
    /// Added, in the source's order.
    pub added: Vec<String>,
    /// This document's own swatch is used.
    pub reused: Vec<String>,
    /// This document's own swatch has the arriving definition ([`SwatchClash::Replace`]).
    pub replaced: Vec<String>,
}

/// Where a swatch is named, for [`Document::map_swatch_refs_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SwatchSite {
    /// The fill of a page or parent item, or of a member of a group there.
    Fill,
    /// Its stroke, or the gap of it.
    Stroke,
    /// One of its effects.
    Effect,
    /// The column rule of a text frame.
    Frame,
    /// The colour of its greyscale or bitmap image.
    Graphic,
    /// A table or one of its cells.
    Table,
    /// Characters.
    Text,
    /// A paragraph's rules, shading and border.
    Paragraph,
    /// Any of the places of an item anchored in text.
    Anchored,
    FootnoteRule,
    /// A paragraph, character, object, cell or table style.
    Style,
    /// The colours new objects are drawn with.
    NewObject,
    /// Another swatch: a tint's base, a gradient's stop or a mixed ink's spot ink.
    Swatch,
    ColorGroup,
    /// A mixed ink group's swatches and spot inks.
    MixedInkGroup,
    /// The Ink Manager's settings.
    Ink,
}

impl SwatchSite {
    /// Whether [`SwatchUsage::objects`] counts the place: an item, a text, table or note, or the footnote rule.
    fn in_objects(self) -> bool {
        use SwatchSite as S;
        matches!(self, S::Fill | S::Stroke | S::Effect | S::Frame | S::Graphic | S::Table | S::Text | S::Paragraph | S::Anchored | S::FootnoteRule)
    }
}

/// What a swatch colours where it is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwatchPart {
    /// The fill of an object, characters or a cell, which can be a gradient.
    Fill,
    /// The stroke of an object or characters, which can be a gradient.
    Stroke,
    /// Anything else, which takes a colour only: a stroke's gap, an effect, a cell's edge, a rule, an image.
    Detail,
}

/// One place that names a swatch, as [`Document::map_swatch_slots`] meets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SwatchSlot {
    pub site: SwatchSite,
    pub part: SwatchPart,
    /// False for the colour of something switched off: an effect or a rule that isn't on, a stroke of no weight.
    pub on: bool,
}

/// What uses a swatch ([`Document::swatch_usage`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwatchUsage {
    pub name: String,
    /// References from objects, their text and tables, and the footnote rule. An object that names
    /// the swatch for its fill and its stroke counts twice.
    pub objects: usize,
    /// References from styles.
    pub styles: usize,
    /// The tints made from it. A gradient doesn't count: it keeps a deleted stop swatch's colour.
    pub tint_bases: Vec<String>,
    /// The mixed inks that hold it as a spot ink, included or not.
    pub mixes: Vec<String>,
    /// A placed graphic uses it ([`Document::placed_spot_swatches`]).
    pub placed: bool,
}

impl SwatchUsage {
    pub fn in_use(&self) -> bool {
        self.is_named() || !self.mixes.is_empty()
    }

    /// Whether anything but mixed inks uses the swatch.
    pub fn is_named(&self) -> bool {
        self.objects + self.styles > 0 || !self.tint_bases.is_empty() || self.placed
    }
}

/// How deep into groups the walks here go: past it a hostile document's nesting is left alone
/// rather than exhausting the stack.
const MAX_ITEM_DEPTH: u32 = 64;

/// The stories of the text frames in `it` and its members, as deep as [`Names::item`] goes, so the
/// text that is visited belongs to the frames that are.
fn frame_stories(it: &Item, depth: u32, out: &mut BTreeSet<crate::StoryId>) {
    if depth > MAX_ITEM_DEPTH {
        return;
    }
    if let Some(tf) = it.text_frame() {
        out.insert(tf.story);
    }
    for k in it.children() {
        frame_stories(k, depth + 1, out);
    }
}

/// Collect, as `n` sees them, the swatch names in story `st` and the texts inside it (its table
/// cells, footnotes and endnotes, and theirs), and into `frames` the stories of the text frames
/// anchored in any of them. `st` is borrowed from the document and nothing of it is changed. What
/// is visited is a copy: the story's own text and runs (its tables and notes are shared, not
/// deep-copied, and left out of the copy), and each table's options and each cell, whose text is
/// copied again when it is walked in turn. So a 250 000-cell table is never copied as a whole,
/// but the text of every cell is copied twice.
fn collect_names(n: &Names, st: &Story, depth: u32, frames: &mut BTreeSet<crate::StoryId>) {
    if depth > MAX_ITEM_DEPTH {
        return;
    }
    let mut own = st.clone();
    own.tables.clear();
    own.notes.clear();
    own.endnotes.clear();
    n.story(&mut own);
    for o in &st.objects {
        frame_stories(&o.item, 0, frames);
    }
    for t in st.tables.values() {
        n.table_options(&mut t.options.clone());
        for c in &t.cells {
            n.cell(&mut c.clone());
            collect_names(n, &c.text, depth + 1, frames);
        }
    }
    for note in st.notes.iter().chain(&st.endnotes) {
        collect_names(n, &note.text, depth + 1, frames);
    }
}

/// Visits every swatch name in what it walks, as `visit` (which may change it) says.
struct Names<'a> {
    visit: &'a dyn Fn(SwatchSlot, &mut String),
    /// Where the walk is.
    site: Shared<SwatchSite>,
    /// The walk is in an item anchored in text.
    anchored: Shared<bool>,
}

impl<'a> Names<'a> {
    fn new(visit: &'a dyn Fn(SwatchSlot, &mut String)) -> Self {
        Names { visit, site: Shared::new(SwatchSite::Swatch), anchored: Shared::new(false) }
    }

    fn at(&self, site: SwatchSite) {
        self.site.set(if self.anchored.get() { SwatchSite::Anchored } else { site });
    }

    /// Rename the swatch references in every paragraph, character, object, cell and table style.
    fn styles(&self, styles: &mut Styles) {
        self.named_styles(styles, &|_, _| {});
    }

    /// [`Self::styles`], telling `begin` the kind and name of each style before what it names.
    fn named_styles(&self, styles: &mut Styles, begin: &dyn Fn(StyleKind, &str)) {
        let n = self;
        n.at(SwatchSite::Style);
        for p in &mut styles.paragraph {
            begin(StyleKind::Paragraph, &p.name);
            n.para(&mut p.para);
            n.chars(&mut p.chars);
        }
        for c in &mut styles.character {
            begin(StyleKind::Character, &c.name);
            n.chars(&mut c.chars);
        }
        for o in &mut styles.object {
            begin(StyleKind::Object, &o.name);
            n.object_style(o);
        }
        for c in &mut styles.cell {
            begin(StyleKind::Cell, &c.name);
            n.cell_style(c);
        }
        for t in &mut styles.table {
            begin(StyleKind::Table, &t.name);
            n.table_style(t);
        }
    }

    fn object_style(&self, o: &mut crate::styles::ObjectStyle) {
        if let Some(f) = &mut o.fill {
            self.fill(f);
        }
        if let Some(s) = &mut o.stroke {
            self.stroke(s);
        }
        if let Some(tf) = &mut o.text_frame {
            self.frame(tf);
        }
        if let Some(e) = &mut o.effects {
            self.effects(e);
        }
    }

    fn cell_style(&self, c: &mut crate::styles::CellStyle) {
        if let Some(fill) = &mut c.fill {
            self.paint(SwatchPart::Fill, true, fill);
        }
        if let Some(s) = &mut c.stroke {
            self.cell_stroke(s);
        }
        for s in &mut c.strokes {
            self.stroke_attrs(s);
        }
    }

    fn table_style(&self, t: &mut crate::styles::TableStyle) {
        if let Some(b) = &mut t.border {
            self.cell_stroke(b);
        }
        for b in &mut t.borders {
            self.stroke_attrs(b);
        }
        if let Some(f) = &mut t.alt_rows {
            self.alt_fills(f);
        }
        self.alt_fill_attrs(&mut t.row_fills);
        self.alt_fill_attrs(&mut t.column_fills);
        self.alt_stroke_attrs(&mut t.row_strokes);
        self.alt_stroke_attrs(&mut t.column_strokes);
    }

    fn paint(&self, part: SwatchPart, on: bool, v: &mut String) {
        (self.visit)(SwatchSlot { site: self.site.get(), part, on }, v);
    }
    /// A colour that can't be a gradient.
    fn detail(&self, on: bool, v: &mut String) {
        self.paint(SwatchPart::Detail, on, v);
    }
    fn s(&self, v: &mut String) {
        self.detail(true, v);
    }
    fn o(&self, v: &mut Option<String>) {
        if let Some(v) = v {
            self.s(v);
        }
    }
    fn fill(&self, f: &mut Fill) {
        self.paint(SwatchPart::Fill, true, &mut f.swatch);
    }
    fn stroke(&self, s: &mut Stroke) {
        let on = s.weight > 0.0;
        self.paint(SwatchPart::Stroke, on, &mut s.swatch);
        self.detail(on, &mut s.gap_swatch);
    }
    fn frame(&self, o: &mut TextFrameOptions) {
        self.detail(o.column_rule, &mut o.column_rule_color);
    }
    fn chars(&self, c: &mut CharAttrs) {
        for (part, v) in [(SwatchPart::Fill, &mut c.fill), (SwatchPart::Stroke, &mut c.stroke)] {
            if let Some(v) = v {
                self.paint(part, true, v);
            }
        }
        for v in [&mut c.underline_color, &mut c.strikethrough_color, &mut c.kenten_fill, &mut c.kenten_stroke, &mut c.ruby_fill, &mut c.ruby_stroke]
        {
            self.o(v);
        }
    }
    fn para(&self, p: &mut ParaAttrs) {
        for r in [&mut p.rule_above, &mut p.rule_below].into_iter().flatten() {
            self.detail(r.on, &mut r.color);
            self.detail(r.on, &mut r.gap_color);
        }
        self.o(&mut p.shading_color);
        self.o(&mut p.border_color);
        self.o(&mut p.border_gap_color);
    }
    fn cell_stroke(&self, s: &mut CellStroke) {
        self.cell_stroke_if(true, s);
    }
    fn cell_stroke_if(&self, on: bool, s: &mut CellStroke) {
        let on = on && s.weight > 0.0;
        self.detail(on, &mut s.color);
        self.detail(on, &mut s.gap_color);
    }
    fn alt_fills(&self, f: &mut AltFills) {
        self.s(&mut f.first_color);
        self.s(&mut f.next_color);
    }
    fn alt_strokes(&self, s: &mut AltStrokes) {
        self.cell_stroke(&mut s.first_stroke);
        self.cell_stroke(&mut s.next_stroke);
    }
    fn stroke_attrs(&self, s: &mut CellStrokeAttrs) {
        self.o(&mut s.color);
        self.o(&mut s.gap_color);
    }
    fn alt_fill_attrs(&self, f: &mut AltFillsAttrs) {
        self.o(&mut f.first_color);
        self.o(&mut f.next_color);
    }
    fn alt_stroke_attrs(&self, s: &mut AltStrokesAttrs) {
        self.stroke_attrs(&mut s.first_stroke);
        self.stroke_attrs(&mut s.next_stroke);
    }
    /// An item and everything inside it (group members). Depth-bounded for hostile documents.
    fn item(&self, it: &mut Item, depth: u32) {
        if depth > MAX_ITEM_DEPTH {
            return;
        }
        self.own(it);
        if let Some(kids) = it.children_mut() {
            for k in kids {
                self.item(Arc::make_mut(k), depth + 1);
            }
        }
    }

    /// What `it` names itself, without its members and its text.
    fn own(&self, it: &mut Item) {
        self.at(SwatchSite::Fill);
        self.fill(&mut it.fill);
        self.at(SwatchSite::Stroke);
        self.stroke(&mut it.stroke);
        self.at(SwatchSite::Effect);
        self.effects(&mut it.effects);
        if let Some(tf) = it.text_frame_mut() {
            self.at(SwatchSite::Frame);
            self.frame(&mut tf.options);
        }
        // The swatch a greyscale or bitmap image is coloured with (#2306).
        if let crate::item::Content::Graphic(g) = &mut it.content {
            self.at(SwatchSite::Graphic);
            self.s(&mut g.fill.swatch);
        }
    }

    fn effects(&self, e: &mut crate::item::Effects) {
        for (on, c) in [
            (e.drop_shadow.on, &mut e.drop_shadow.color),
            (e.inner_shadow.on, &mut e.inner_shadow.color),
            (e.outer_glow.on, &mut e.outer_glow.color),
            (e.inner_glow.on, &mut e.inner_glow.color),
            (e.satin.on, &mut e.satin.color),
            (e.bevel.on, &mut e.bevel.highlight),
            (e.bevel.on, &mut e.bevel.shadow),
        ] {
            self.detail(on, c);
        }
    }
    fn new_object(&self, o: &mut NewObjectColors) {
        self.at(SwatchSite::NewObject);
        let on = o.stroke_weight > 0.0;
        self.paint(SwatchPart::Fill, true, &mut o.fill);
        self.paint(SwatchPart::Stroke, on, &mut o.stroke);
        self.detail(on, &mut o.gap_swatch);
    }
    fn footnote_rule(&self, r: &mut NoteRule) {
        self.at(SwatchSite::FootnoteRule);
        self.detail(r.on, &mut r.color);
    }
    fn table(&self, t: &mut Table) {
        self.at(SwatchSite::Table);
        self.table_options(&mut t.options);
        for c in &mut t.cells {
            self.cell(c);
        }
    }
    /// A table's own borders, alternating fills and strokes.
    fn table_options(&self, o: &mut TableOptions) {
        self.cell_stroke(&mut o.border);
        for b in o.borders.iter_mut().flatten() {
            self.cell_stroke(b);
        }
        for f in [&mut o.alt_rows, &mut o.alt_cols].into_iter().flatten() {
            self.alt_fills(f);
        }
        for s in [&mut o.row_strokes, &mut o.column_strokes].into_iter().flatten() {
            self.alt_strokes(s);
        }
    }
    /// One cell's fill, strokes and image (its text is visited separately).
    fn cell(&self, c: &mut Cell) {
        self.paint(SwatchPart::Fill, true, &mut c.fill);
        for s in &mut c.strokes {
            self.cell_stroke(s);
        }
        self.cell_stroke_if(c.diagonal.lines != DiagonalLines::None, &mut c.diagonal.stroke);
        if let Some(g) = &mut c.graphic {
            self.s(&mut g.fill.swatch);
        }
    }
    /// The tables of `st`, and those in their cells and in its notes, as deep as the walks here go.
    fn tables(&self, st: &mut Story, depth: u32) {
        if depth > MAX_ITEM_DEPTH {
            return;
        }
        for t in st.tables.values_mut() {
            let t = Arc::make_mut(t);
            self.table(t);
            for c in &mut t.cells {
                self.tables(&mut c.text, depth + 1);
            }
        }
        for note in &mut st.notes {
            self.tables(&mut Arc::make_mut(note).text, depth + 1);
        }
        st.rev = st.rev.wrapping_add(1);
    }
    /// One story's own text, objects and tables (cell and note text are visited separately).
    fn story(&self, st: &mut Story) {
        for f in &mut st.paras {
            self.at(SwatchSite::Paragraph);
            self.para(&mut f.para);
            self.at(SwatchSite::Text);
            self.chars(&mut f.chars);
        }
        self.at(SwatchSite::Text);
        for r in &mut st.chars {
            self.chars(&mut r.format.over);
        }
        for o in &mut st.objects {
            self.anchored.set(true);
            self.item(&mut Arc::make_mut(o).item, 0);
            self.anchored.set(false);
        }
        for t in st.tables.values_mut() {
            self.table(Arc::make_mut(t));
        }
        st.rev = st.rev.wrapping_add(1);
    }
}

impl Item {
    /// Visits, and lets `visit` change, every swatch this item names itself: not its members' and not its text's.
    pub fn map_swatches(&mut self, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        Names::new(&|slot: SwatchSlot, v: &mut String| (*visit.borrow_mut())(slot, v)).own(self);
    }
}

impl ParaAttrs {
    /// Visits, and lets `visit` change, the swatches of the rules, shading and border.
    pub fn map_swatches(&mut self, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        let at_slot = |slot: SwatchSlot, v: &mut String| (*visit.borrow_mut())(slot, v);
        let n = Names::new(&at_slot);
        n.at(SwatchSite::Paragraph);
        n.para(self);
    }
}

impl Story {
    /// Visits, and lets `visit` change, every swatch that the tables in this text name, with the tables in their cells
    /// and in its notes.
    pub fn map_table_swatches(&mut self, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        Names::new(&|slot: SwatchSlot, v: &mut String| (*visit.borrow_mut())(slot, v)).tables(self, 0);
    }
}

impl Styles {
    /// Visits, and lets `visit` change, every swatch the styles name, with the kind and name of the style.
    pub fn map_swatches(&mut self, visit: &mut dyn FnMut(StyleKind, &str, SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        let style = RefCell::new((StyleKind::Paragraph, String::new()));
        let at_style = |slot: SwatchSlot, v: &mut String| {
            let style = style.borrow();
            (*visit.borrow_mut())(style.0, &style.1, slot, v);
        };
        Names::new(&at_style).named_styles(self, &|kind, name| *style.borrow_mut() = (kind, name.to_string()));
    }
}

impl Document {
    /// Give gradient stops that name a color swatch that swatch's current color, after a
    /// swatch edit. Stops whose swatch is gone or isn't a color keep the color they have. Mixed inks
    /// get the process color nearest to them, and mixed ink groups the swatches that name them.
    pub fn refresh_gradient_stops(&mut self) {
        crate::mixed_inks::settle_groups(&mut self.swatches, &mut self.mixed_ink_groups);
        crate::swatch_list::refresh_gradient_stops(&mut self.swatches);
    }

    /// Point every reference to swatch `from` at `to`: tints based on it, colour groups, inks,
    /// mixed inks and their groups, styles, new-object defaults, page items (fills, strokes, gaps, effects, column rules, the
    /// swatch an image is coloured with), text, kenten and ruby colours, rules, shading, borders
    /// and border gaps, tables (with stroke gaps, diagonal lines and cell images), footnotes,
    /// gradient stops, endnotes and the footnote rule. The swatch itself is renamed by the caller.
    pub fn rename_swatch_refs(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        // The renamed ink's settings replace any kept under the new name (a placed graphic's ink).
        if self.inks.inks.iter().any(|s| s.name == from) && !crate::is_process_ink(from) && !crate::is_process_ink(to) {
            self.inks.inks.retain(|s| s.name != to);
        }
        // A spot renamed to a process name prints on that process plate: its own settings go.
        if crate::is_process_ink(to) && !crate::is_process_ink(from) {
            self.inks.inks.retain(|s| s.name != from);
        }
        self.map_swatch_refs(&mut |v| {
            if v == from {
                *v = to.to_string();
            }
        });
    }

    /// Visits, and lets `visit` change, every swatch name the document holds outside the names of
    /// the swatches themselves. Rename, replace, merge and the usage count all go through here, so
    /// a new place that names a swatch is added once. Text nested deeper than 32 levels is not
    /// reached.
    pub fn map_swatch_refs(&mut self, visit: &mut dyn FnMut(&mut String)) {
        self.map_swatch_refs_at(&mut |_, v| visit(v));
    }

    /// [`Document::map_swatch_refs`], telling `visit` where each name is.
    pub fn map_swatch_refs_at(&mut self, visit: &mut dyn FnMut(SwatchSite, &mut String)) {
        self.map_swatch_slots(&mut |slot, v| visit(slot.site, v));
    }

    /// [`Document::map_swatch_refs`], telling `visit` where each name is and what it colours.
    pub fn map_swatch_slots(&mut self, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        let at_slot = |slot: SwatchSlot, v: &mut String| (*visit.borrow_mut())(slot, v);
        let n = Names::new(&at_slot);
        for w in &mut self.swatches {
            w.map_references(&mut |v| n.s(v));
        }
        n.at(SwatchSite::ColorGroup);
        for g in &mut self.color_groups {
            for w in &mut g.swatches {
                n.s(w);
            }
        }
        n.at(SwatchSite::MixedInkGroup);
        for g in &mut self.mixed_ink_groups {
            g.children.iter_mut().for_each(|w| n.s(w));
            g.map_spots(&mut |v| n.s(v));
        }
        n.at(SwatchSite::Ink);
        for w in &mut self.inks.to_process {
            n.s(w);
        }
        for (a, b) in &mut self.inks.aliases {
            n.s(a);
            // An alias to a process ink names the ink, whatever swatch has that name.
            if !crate::is_process_ink(b) {
                n.s(b);
            }
        }
        for ink in &mut self.inks.inks {
            if !crate::is_process_ink(&ink.name) {
                n.s(&mut ink.name);
            }
        }
        n.new_object(&mut self.settings.new_object);
        n.styles(self.styles_mut());
        n.footnote_rule(&mut self.footnote_options.rule);
        for sp in self.spreads.iter_mut().chain(self.parents.iter_mut()) {
            for it in &mut Arc::make_mut(sp).items {
                n.item(Arc::make_mut(it), 0);
            }
        }
        for sid in self.stories.keys().copied().collect::<Vec<_>>() {
            if let Some(story) = self.story_mut(sid) {
                story.for_each_text_mut(&mut |st| n.story(st));
                for e in &mut story.endnotes {
                    Arc::make_mut(e).text.for_each_text_mut(&mut |st| n.story(st));
                }
            }
        }
    }

    /// The swatches `items` name: in their paint and effects, in what they hold, and in the text of
    /// their frames with its tables, notes and anchored objects. Colours that come from a style are
    /// the style's, not listed here.
    pub fn swatches_named_by<'a>(&self, items: impl IntoIterator<Item = &'a Item>) -> BTreeSet<String> {
        let used = RefCell::new(BTreeSet::new());
        let collect = |_: SwatchSlot, v: &mut String| {
            if !used.borrow().contains(v.as_str()) {
                used.borrow_mut().insert(v.clone());
            }
        };
        let n = Names::new(&collect);
        let mut seen = BTreeSet::new();
        for item in items {
            // A copy: collecting changes nothing, but the walk takes what it visits mutably.
            n.item(&mut item.clone(), 0);
            frame_stories(item, 0, &mut seen);
        }
        let mut todo: Vec<crate::StoryId> = seen.iter().copied().collect();
        while let Some(id) = todo.pop() {
            let Some(st) = self.story(id) else { continue };
            let mut inner = BTreeSet::new();
            collect_names(&n, st, 0, &mut inner);
            todo.extend(inner.into_iter().filter(|s| seen.insert(*s)));
        }
        used.into_inner()
    }

    /// Visits, and lets `visit` change, the swatches that what comes later takes: the colours new objects are drawn with
    /// and the footnote rule's.
    pub fn map_default_swatches(&mut self, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        let visit = RefCell::new(visit);
        let at_slot = |slot: SwatchSlot, v: &mut String| (*visit.borrow_mut())(slot, v);
        let n = Names::new(&at_slot);
        n.new_object(&mut self.settings.new_object);
        n.footnote_rule(&mut self.footnote_options.rule);
    }

    /// How often objects and styles name each swatch. The walk works on a copy of every item, text
    /// and style, so this is for a command, not for every frame.
    fn swatch_ref_counts(&self) -> HashMap<String, (usize, usize)> {
        let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
        self.clone().map_swatch_refs_at(&mut |site, v| {
            if !site.in_objects() && site != SwatchSite::Style {
                return;
            }
            if !counts.contains_key(v.as_str()) {
                counts.insert(v.clone(), (0, 0));
            }
            if let Some((objects, styles)) = counts.get_mut(v.as_str()) {
                *(if site.in_objects() { objects } else { styles }) += 1;
            }
        });
        counts
    }

    /// What uses swatch `name`. The colours new objects take, colour groups, ink settings and
    /// gradient stops don't count as uses.
    pub fn swatch_usage(&self, name: &str) -> SwatchUsage {
        self.swatch_usages(&[name.to_string()]).pop().unwrap_or_default()
    }

    /// [`Document::swatch_usage`] of each of `names`, in one walk of the document.
    pub fn swatch_usages(&self, names: &[String]) -> Vec<SwatchUsage> {
        let counts = self.swatch_ref_counts();
        let placed = self.placed_spot_swatches();
        let mut made_from: HashMap<String, Vec<String>> = HashMap::new();
        let mut mixed_from: HashMap<String, Vec<String>> = HashMap::new();
        for w in self.swatches.iter().filter(|w| w.kind().class() != SwatchClass::Gradient) {
            let from = if w.mixed.is_some() { &mut mixed_from } else { &mut made_from };
            for base in w.references() {
                from.entry(base).or_default().push(w.name.clone());
            }
        }
        names
            .iter()
            .map(|name| {
                let (objects, styles) = counts.get(name).copied().unwrap_or_default();
                SwatchUsage {
                    name: name.clone(),
                    objects,
                    styles,
                    tint_bases: made_from.get(name).cloned().unwrap_or_default(),
                    mixes: mixed_from.get(name).cloned().unwrap_or_default(),
                    placed: placed.contains(name),
                }
            })
            .collect()
    }

    /// The listed swatches nothing uses, in the Swatches panel's order: neither named by an object
    /// or a style nor part of what a swatch in use is made from. Special swatches are left out. A
    /// hidden tint keeps its base and a hidden mixed ink its spot inks, so deleting these leaves neither
    /// without them.
    pub fn unused_swatches(&self) -> Vec<String> {
        let counts = self.swatch_ref_counts();
        let placed = self.placed_spot_swatches();
        let by_name: HashMap<&str, &Swatch> = self.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        let keeps_base = |w: &Swatch| w.hidden && (w.mixed.is_some() || matches!(w.value, SwatchValue::Tint { .. }));
        let mut todo: Vec<&Swatch> =
            self.swatches.iter().filter(|w| counts.contains_key(&w.name) || placed.contains(&w.name) || keeps_base(w)).collect();
        let mut used: HashSet<&str> = HashSet::new();
        while let Some(w) = todo.pop() {
            if used.insert(w.name.as_str()) {
                todo.extend(w.references().iter().filter_map(|n| by_name.get(n.as_str()).copied()));
            }
        }
        let unused = |n: &String| by_name.get(n.as_str()).is_some_and(|w| !w.locked) && !used.contains(n.as_str());
        self.swatch_display_order().into_iter().filter(unused).collect()
    }

    /// The swatches that make up the look of `items` of this document: the ones they, the items in
    /// them, and the text, tables and anchored objects of their frames name; the fill and stroke
    /// their text takes from its styles; and what all of those are made from (a tint's base, a
    /// gradient's stop swatches). A threaded frame counts with its whole story. Special swatches
    /// are left out.
    pub fn swatches_of_items(&self, items: &[&Item]) -> HashSet<String> {
        let used = RefCell::new(HashSet::new());
        let collect = |_: SwatchSlot, v: &mut String| {
            if !used.borrow().contains(v.as_str()) {
                used.borrow_mut().insert(v.clone());
            }
        };
        let n = Names::new(&collect);
        let mut stories = BTreeSet::new();
        for it in items {
            frame_stories(it, 0, &mut stories);
            // A copy: collecting changes nothing, but the walk takes what it visits mutably.
            n.item(&mut (*it).clone(), 0);
        }
        let mut todo: Vec<crate::StoryId> = stories.iter().copied().collect();
        while let Some(sid) = todo.pop() {
            let Some(st) = self.story(sid) else { continue };
            let mut inner = BTreeSet::new();
            collect_names(&n, st, 0, &mut inner);
            self.text_paint(st, 0, &mut |v| n.s(v));
            todo.extend(inner.into_iter().filter(|s| stories.insert(*s)));
        }
        let by_name: HashMap<&str, &Swatch> = self.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        let mut todo: Vec<String> = used.into_inner().into_iter().collect();
        let mut out = HashSet::new();
        while let Some(name) = todo.pop() {
            let Some(w) = by_name.get(name.as_str()).filter(|w| !w.locked) else { continue };
            if out.insert(name) {
                todo.extend(w.references());
            }
        }
        out
    }

    /// Tells `visit` the fill and stroke the characters of `st` and of the texts inside it (table
    /// cells, footnotes, endnotes) are painted with, styles included.
    fn text_paint(&self, st: &Story, depth: u32, visit: &mut dyn FnMut(&mut String)) {
        if depth > MAX_ITEM_DEPTH {
            return;
        }
        let runs: Vec<_> = st.runs().collect();
        let mut first = 0;
        for (range, para) in st.para_ranges().into_iter().zip(&st.paras).filter(|(range, _)| !range.is_empty()) {
            let (_, base) = self.styles.resolve_para(para);
            while runs.get(first).is_some_and(|(run, _)| run.end <= range.start) {
                first += 1;
            }
            for (_, format) in runs.iter().skip(first).take_while(|(run, _)| run.start < range.end) {
                let mut chars = self.styles.resolve_char(&base, format);
                visit(&mut chars.fill);
                visit(&mut chars.stroke);
            }
        }
        let cells = st.tables.values().flat_map(|t| &t.cells).map(|c| &c.text);
        for text in cells.chain(st.notes.iter().chain(&st.endnotes).map(|note| &note.text)) {
            self.text_paint(text, depth + 1, visit);
        }
    }

    /// The names of the listed swatches as the Swatches panel shows them: the ones in no colour
    /// group, then each group's, each once. A mixed ink group's swatches stand together, in the group's
    /// order, where the first of them is.
    pub fn swatch_display_order(&self) -> Vec<String> {
        let listed: HashSet<&str> = self.swatches.iter().filter(|w| !w.hidden).map(|w| w.name.as_str()).collect();
        let grouped: HashSet<&str> = self.color_groups.iter().flat_map(|g| &g.swatches).map(String::as_str).collect();
        let children: HashMap<&str, Vec<String>> =
            self.mixed_ink_groups.iter().rev().map(|g| (g.name.as_str(), self.mixed_ink_children(&g.name))).collect();
        let loose = self.swatches.iter().filter(|w| !grouped.contains(w.name.as_str())).flat_map(|w| {
            let group = w.mixed.as_ref().and_then(|m| children.get(m.group.as_deref()?));
            group.map_or(std::slice::from_ref(&w.name), Vec::as_slice)
        });
        let members = self.color_groups.iter().flat_map(|g| &g.swatches);
        let mut seen = HashSet::new();
        loose.chain(members).filter(|n| listed.contains(n.as_str()) && seen.insert(n.as_str())).cloned().collect()
    }

    /// Copy from `src` what `items` of this document (pasted from `src`) name and this document
    /// lacks: the paragraph and character styles of the text in their frames (with the styles
    /// those are based on), and the swatches named in their fills, strokes and effects, in the
    /// text, tables and anchored objects of their frames, in the adopted styles, and the swatches
    /// those are built from (a tint's base, a gradient's stop swatches). A style whose name this
    /// document has keeps this document's definition; a swatch follows `swatches`
    /// ([`Document::adopt_swatches`]), and so do the pasted references to one that comes in under a
    /// new name. Returns the names of the paragraph and character styles that came in, whose
    /// shortcuts are as `src` had them.
    pub fn adopt_styles_and_swatches(&mut self, src: &Document, items: &[ItemId], swatches: &mut SwatchAdoption) -> AdoptedStyles {
        let ids: Vec<ItemId> = items.iter().copied().filter(|id| self.item(*id).is_some()).collect();
        let mut copies: Vec<Item> = ids.iter().filter_map(|id| self.item(*id).cloned()).collect();
        let (changed, adopted) = self.adopt_names(src, &mut copies, None, swatches);
        if changed {
            for (id, copy) in ids.iter().zip(copies) {
                if let Some(it) = self.item_mut(*id) {
                    *it = copy;
                }
            }
        }
        adopted
    }

    /// [`Document::adopt_styles_and_swatches`] for `items` given as values: objects about to be
    /// anchored in text, which [`Document::item`] doesn't find. Their frames' stories are this
    /// document's.
    pub fn adopt_item_styles_and_swatches(&mut self, src: &Document, items: &mut [Item], swatches: &mut SwatchAdoption) -> AdoptedStyles {
        self.adopt_names(src, items, None, swatches).1
    }

    /// [`Document::adopt_styles_and_swatches`] for text `slice` copied from `src`, about to be
    /// pasted into a story of this document. The stories of its anchored frames are this
    /// document's.
    pub fn adopt_text_styles_and_swatches(&mut self, src: &Document, slice: &mut Story, swatches: &mut SwatchAdoption) -> AdoptedStyles {
        self.adopt_names(src, &mut [], Some(slice), swatches).1
    }

    /// The adoption for pasted `items` and text `slice`: true when a swatch came in under a new
    /// name and `items` may have changed, and the styles adopted.
    fn adopt_names(&mut self, src: &Document, items: &mut [Item], slice: Option<&mut Story>, swatches: &mut SwatchAdoption) -> (bool, AdoptedStyles) {
        let used = RefCell::new(BTreeSet::new());
        let collect = |_: SwatchSlot, v: &mut String| {
            used.borrow_mut().insert(v.clone());
        };
        let n = Names::new(&collect);
        let mut stories = BTreeSet::new();
        for it in items.iter() {
            frame_stories(it, 0, &mut stories);
            // A copy: collecting changes nothing, but the walk takes what it visits mutably.
            n.item(&mut it.clone(), 0);
        }
        let (mut paras, mut chars) = (BTreeSet::new(), BTreeSet::new());
        if let Some(st) = slice.as_deref() {
            collect_names(&n, st, 0, &mut stories);
            style_names(st, 0, &mut paras, &mut chars);
        }
        // Text frames anchored in those stories bring their own stories' text too.
        let mut todo: Vec<crate::StoryId> = stories.iter().copied().collect();
        let mut seen = stories;
        while let Some(sid) = todo.pop() {
            let Some(st) = self.story(sid) else { continue };
            let mut inner = BTreeSet::new();
            collect_names(&n, st, 0, &mut inner);
            style_names(st, 0, &mut paras, &mut chars);
            todo.extend(inner.into_iter().filter(|s| seen.insert(*s)));
        }
        let adopted = self.adopt_styles(src, paras, chars);
        {
            let styles = self.styles.clone();
            for p in styles.paragraph.iter().filter(|p| adopted.0.contains(&p.name)) {
                n.para(&mut p.para.clone());
                n.chars(&mut p.chars.clone());
            }
            for c in styles.character.iter().filter(|c| adopted.1.contains(&c.name)) {
                n.chars(&mut c.chars.clone());
            }
        }
        // The swatches those are built from, from `src`.
        self.adopt_swatches(&src.swatches, used.into_inner(), swatches);
        let changed = !swatches.renamed.is_empty();
        if changed {
            let rename = |_: SwatchSlot, v: &mut String| swatches.follow(v);
            let r = Names::new(&rename);
            for it in items.iter_mut() {
                r.item(it, 0);
            }
            if let Some(st) = slice {
                st.for_each_text_mut(&mut |t| r.story(t));
                for e in &mut st.endnotes {
                    Arc::make_mut(e).text.for_each_text_mut(&mut |t| r.story(t));
                }
            }
            for sid in &seen {
                if let Some(story) = self.story_mut(*sid) {
                    story.for_each_text_mut(&mut |t| r.story(t));
                    for e in &mut story.endnotes {
                        Arc::make_mut(e).text.for_each_text_mut(&mut |t| r.story(t));
                    }
                }
            }
            let styles = self.styles_mut();
            for p in styles.paragraph.iter_mut().filter(|p| adopted.0.contains(&p.name)) {
                r.para(&mut p.para);
                r.chars(&mut p.chars);
            }
            for c in styles.character.iter_mut().filter(|c| adopted.1.contains(&c.name)) {
                r.chars(&mut c.chars);
            }
        }
        (changed, AdoptedStyles { paragraph: adopted.0, character: adopted.1 })
    }

    /// Bring from `src` the swatches that the styles added since `before` name (styles brought
    /// from `src` after the paste's own swatches came), and give those styles the new names of
    /// the swatches that came under one: the paste's (`swatches`) and those only the styles name.
    /// So the styles name the copied swatches, never this document's of the same name.
    pub fn adopt_swatches_of_styles_since(&mut self, src: &Document, before: &crate::styles::Styles, swatches: &mut SwatchAdoption) {
        let mut since = (*self.styles).clone();
        since.paragraph.retain(|s| before.para(&s.name).is_none());
        since.character.retain(|s| before.char_style(&s.name).is_none());
        since.object.retain(|s| before.object_style(&s.name).is_none());
        since.cell.retain(|s| !before.cell.iter().any(|b| b.name == s.name));
        since.table.retain(|s| !before.table.iter().any(|b| b.name == s.name));
        let used = RefCell::new(BTreeSet::new());
        let collect = |_: SwatchSlot, v: &mut String| {
            used.borrow_mut().insert(v.clone());
        };
        // Collecting changes nothing, but the walk takes what it visits mutably.
        Names::new(&collect).styles(&mut since);
        self.adopt_swatches(&src.swatches, used.into_inner(), swatches);
        if swatches.renamed.is_empty() {
            return;
        }
        let rename = |_: SwatchSlot, v: &mut String| swatches.follow(v);
        let n = Names::new(&rename);
        let styles = self.styles_mut();
        for p in styles.paragraph.iter_mut().filter(|s| before.para(&s.name).is_none()) {
            n.para(&mut p.para);
            n.chars(&mut p.chars);
        }
        for c in styles.character.iter_mut().filter(|s| before.char_style(&s.name).is_none()) {
            n.chars(&mut c.chars);
        }
        for o in styles.object.iter_mut().filter(|s| before.object_style(&s.name).is_none()) {
            n.object_style(o);
        }
        for c in styles.cell.iter_mut().filter(|s| !before.cell.iter().any(|b| b.name == s.name)) {
            n.cell_style(c);
        }
        for t in styles.table.iter_mut().filter(|s| !before.table.iter().any(|b| b.name == s.name)) {
            n.table_style(t);
        }
    }

    /// Bring swatch `w` from another document or a file into this one and return the name it has
    /// here: its own when this document has none of that name or defines it alike, else a numbered
    /// one ("Red 2", [`SwatchClash::Number`]). What `w` is made from is named as in this document.
    pub fn adopt_swatch(&mut self, w: &Swatch) -> String {
        let mut op = SwatchAdoption::default();
        self.adopt_swatches(std::slice::from_ref(w), BTreeSet::from([w.name.clone()]), &mut op);
        op.renamed.remove(&w.name).unwrap_or_else(|| w.name.clone())
    }

    /// Bring the swatches `names` of `src` into this document, with the swatches they are made
    /// from (a tint's base, a gradient's stop swatches), after its own and in `src`'s order.
    ///
    /// - One this document has none of that name for comes in as it is. A mixed ink comes without its
    ///   group, and as a process colour when `src` or this document lacks one of its spot inks.
    /// - One this document defines alike, once its base and stops have their names here, is not
    ///   added; a listed one shows this document's if that was hidden.
    /// - One this document defines differently follows `op.clash`; a numbered name, of a swatch
    ///   added or of one here already, goes into `op.renamed`, for the caller to give what names
    ///   the swatch. What the arriving swatches are made from follows it here.
    ///
    /// Every document has the special swatches, so its own are always used. Names already in
    /// `op.renamed` came in with an earlier call.
    pub fn adopt_swatches(&mut self, src: &[Swatch], names: BTreeSet<String>, op: &mut SwatchAdoption) -> AdoptedSwatches {
        let theirs: HashMap<&str, (usize, &Swatch)> = src.iter().enumerate().rev().map(|(i, w)| (w.name.as_str(), (i, w))).collect();
        let mut mine: HashMap<String, Swatch> = self.swatches.iter().rev().map(|w| (w.name.clone(), w.clone())).collect();
        let special = |w: &Swatch| mine.get(&w.name).is_some_and(|here| here.locked || w.is_special());
        let kept = |w: &Swatch| op_keeps(op.clash, w) && mine.contains_key(&w.name);

        // What a swatch is made from comes before it, so its references have their names here when
        // it is compared.
        let mut order: Vec<(usize, &Swatch)> = Vec::new();
        // How many steps of references each stands on.
        let mut level: HashMap<&str, usize> = HashMap::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut todo: Vec<((usize, &Swatch), bool)> = names.iter().rev().filter_map(|n| theirs.get(n.as_str())).map(|w| (*w, false)).collect();
        while let Some((at, made_from_done)) = todo.pop() {
            let w = at.1;
            if made_from_done {
                let below = w.references().iter().filter_map(|n| level.get(n.as_str()).copied()).max();
                level.insert(w.name.as_str(), below.map_or(0, |n| n + 1));
                order.push(at);
                continue;
            }
            if op.renamed.contains_key(&w.name) || !seen.insert(w.name.as_str()) {
                continue;
            }
            todo.push((at, true));
            if !special(w) && !kept(w) {
                todo.extend(w.references().iter().filter_map(|n| theirs.get(n.as_str())).map(|w| (*w, false)));
            }
        }

        // "Red 2" before "Red": a "Red" that clashes finds the "Red 2" that comes with it, as it
        // will when both are brought again.
        order.sort_by_key(|(i, w)| (level.get(w.name.as_str()).copied(), std::cmp::Reverse(w.name.len()), *i));

        let mut numbered: HashMap<String, BTreeMap<usize, String>> = HashMap::new();
        for name in mine.keys() {
            note_number(&mut numbered, name);
        }
        let replace = op.clash == SwatchClash::Replace;
        let made_from = if replace { self.made_from() } else { HashMap::new() };
        let placed = if replace { self.placed_spot_swatches() } else { BTreeSet::new() };
        let mut replaced: Vec<(usize, Swatch)> = Vec::new();
        let (mut added, mut reused): (Vec<(usize, Swatch)>, Vec<(usize, String)>) = (Vec::new(), Vec::new());
        let mut shown: HashSet<String> = HashSet::new();
        for (i, w) in order {
            let mut w = w.clone();
            w.map_references(&mut |v| op.follow(v));
            if let Some(mix) = &mut w.mixed {
                mix.group = None;
                // Without its spot inks it comes as the process colour it is nearest to.
                if mix.spots().any(|n| !mine.get(n).is_some_and(Swatch::is_spot_color)) {
                    w.mixed = None;
                }
            }
            let same = match mine.get(&w.name) {
                None => None,
                Some(here) if here.locked || w.is_special() || op_keeps(op.clash, &w) => {
                    reused.push((i, w.name));
                    continue;
                }
                Some(here) if here.same_definition(&w) => Some(w.name.clone()),
                Some(here) if replace && !here.hidden && !placed.contains(&w.name) && made_from.get(&w.name).is_none_or(|user| user.takes(&w)) => {
                    // The setting is this document's, as in `Swatch::same_definition`.
                    w.overprint = here.overprint && w.is_spot_color();
                    w.hidden = false;
                    mine.insert(w.name.clone(), w.clone());
                    replaced.push((i, w));
                    continue;
                }
                Some(_) => {
                    let alike = |n: &&String| mine.get(*n).is_some_and(|here| here.same_definition(&w));
                    let same = numbered.get(&w.name).and_then(|names| names.values().find(alike)).cloned();
                    let taken = |n: &str| mine.contains_key(n) || seen.contains(n);
                    let name = same.clone().unwrap_or_else(|| crate::styles::Styles::unique_name(taken, &w.name));
                    op.renamed.insert(std::mem::replace(&mut w.name, name.clone()), name);
                    // No graphic has an ink of the numbered name.
                    w.imported = false;
                    same
                }
            };
            if let Some(name) = same {
                if !w.hidden && op.clash != SwatchClash::Keep {
                    shown.insert(name.clone());
                }
                reused.push((i, name));
                continue;
            }
            note_number(&mut numbered, &w.name);
            mine.insert(w.name.clone(), w.clone());
            added.push((i, w));
        }
        added.sort_by_key(|(i, _)| *i);
        reused.sort_by_key(|(i, _)| *i);
        replaced.sort_by_key(|(i, _)| *i);
        let mut out = AdoptedSwatches {
            added: added.iter().map(|(_, w)| w.name.clone()).collect(),
            reused: Vec::new(),
            replaced: replaced.iter().map(|(_, w)| w.name.clone()).collect(),
        };
        let mut listed: HashSet<String> = out.added.iter().chain(&out.replaced).cloned().collect();
        let mut replaced: HashMap<String, Swatch> = replaced.into_iter().map(|(_, w)| (w.name.clone(), w)).collect();
        if !replaced.is_empty() {
            for here in self.swatches.iter_mut() {
                if let Some(w) = replaced.remove(&here.name) {
                    *here = w;
                }
            }
        }
        out.reused.extend(reused.into_iter().map(|(_, name)| name).filter(|name| listed.insert(name.clone())));
        self.swatches.extend(added.into_iter().map(|(_, w)| w));
        for w in self.swatches.iter_mut().filter(|w| shown.contains(&w.name)) {
            w.hidden = false;
        }
        // An adopted gradient's stops show this document's colour for a swatch it already had, and
        // the stops here the colour of a replaced one.
        if !out.added.is_empty() || !out.replaced.is_empty() {
            self.refresh_gradient_stops();
        }
        out
    }

    /// The swatches that others here are made from.
    fn made_from(&self) -> HashMap<String, MadeFrom> {
        let mut out: HashMap<String, MadeFrom> = HashMap::new();
        for w in &self.swatches {
            let user = match &w.value {
                _ if w.mixed.is_some() => MadeFrom::Mix,
                SwatchValue::Tint { .. } => MadeFrom::Tint,
                _ => MadeFrom::Stop,
            };
            for name in w.references() {
                let by = out.entry(name).or_insert(user);
                *by = (*by).max(user);
            }
        }
        out
    }

    /// Copy from `src` the paragraph styles `paras` and character styles `chars` this document
    /// lacks, with the styles they are based on and the character styles a paragraph style's drop
    /// cap, nested and GREP styles apply. Returns the names adopted (paragraph, character).
    fn adopt_styles(&mut self, src: &Document, paras: BTreeSet<String>, chars: BTreeSet<String>) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut adopted = (BTreeSet::new(), BTreeSet::new());
        let mut todo: Vec<String> = paras.into_iter().collect();
        let mut char_todo: Vec<String> = chars.into_iter().collect();
        while let Some(name) = todo.pop() {
            if self.styles.para(&name).is_some() || adopted.0.contains(&name) {
                continue;
            }
            let Some(s) = src.styles.para(&name) else { continue };
            todo.extend(s.based_on.clone());
            char_todo.extend(para_char_styles(&s.para));
            self.styles_mut().paragraph.push(s.clone());
            adopted.0.insert(name);
        }
        while let Some(name) = char_todo.pop() {
            if self.styles.char_style(&name).is_some() || adopted.1.contains(&name) {
                continue;
            }
            let Some(s) = src.styles.char_style(&name) else { continue };
            char_todo.extend(s.based_on.clone());
            self.styles_mut().character.push(s.clone());
            adopted.1.insert(name);
        }
        adopted
    }
}

/// What is made from a swatch, the more demanding last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MadeFrom {
    /// A gradient's stop, which shows a colour or a tint.
    Stop,
    /// A tint, whose base is a colour.
    Tint,
    /// A mixed ink, which holds spot colours.
    Mix,
}

impl MadeFrom {
    fn takes(self, w: &Swatch) -> bool {
        match self {
            MadeFrom::Stop => matches!(w.value, SwatchValue::Color { .. } | SwatchValue::Tint { .. }),
            MadeFrom::Tint => w.is_base_color(),
            MadeFrom::Mix => w.is_spot_color(),
        }
    }
}

/// Notes a name with a number, as [`crate::styles::Styles::unique_name`] makes them ("Red 2"), under the name
/// without it.
fn note_number(numbered: &mut HashMap<String, BTreeMap<usize, String>>, name: &str) {
    let Some((base, digits)) = name.rsplit_once(' ') else { return };
    if let Ok(n) = digits.parse::<usize>()
        && n >= 2
        && n.to_string() == digits
    {
        numbered.entry(base.to_string()).or_default().insert(n, name.to_string());
    }
}

/// Whether an arriving swatch `w` gives way to this document's of the same name without a look at
/// the definitions.
fn op_keeps(clash: SwatchClash, w: &Swatch) -> bool {
    clash == SwatchClash::Keep && !w.hidden
}

/// The character styles paragraph attributes `p` apply: drop cap, nested, line and GREP styles.
fn para_char_styles(p: &ParaAttrs) -> Vec<String> {
    let mut v: Vec<String> = p.drop_cap_style.iter().cloned().collect();
    v.extend(p.nested_styles.iter().flatten().map(|s| s.style.clone()));
    v.extend(p.nested_line_styles.iter().flatten().map(|s| s.style.clone()));
    v.extend(p.grep_styles.iter().flatten().map(|s| s.style.clone()));
    v.retain(|s| !s.is_empty());
    v
}

/// Collect the paragraph and character style names story `st` and the texts inside it (table
/// cells, footnotes, endnotes) use.
fn style_names(st: &Story, depth: u32, paras: &mut BTreeSet<String>, chars: &mut BTreeSet<String>) {
    if depth > MAX_ITEM_DEPTH {
        return;
    }
    for p in &st.paras {
        paras.insert(p.style.clone());
        chars.extend(para_char_styles(&p.para));
    }
    chars.extend(st.chars.iter().map(|r| r.format.style.clone()));
    for t in st.tables.values() {
        for c in &t.cells {
            style_names(&c.text, depth + 1, paras, chars);
        }
    }
    for note in st.notes.iter().chain(&st.endnotes) {
        style_names(&note.text, depth + 1, paras, chars);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_swatch_refs_updates_new_object_defaults() {
        let mut d = Document::new(&crate::build::NewDocument::default());
        d.settings.new_object.fill = "Gap".into();
        d.settings.new_object.stroke = "Keep".into();
        d.settings.new_object.gap_swatch = "Gap".into();

        d.rename_swatch_refs("Gap", "Renamed Gap");

        assert_eq!(d.settings.new_object.fill, "Renamed Gap");
        assert_eq!(d.settings.new_object.stroke, "Keep");
        assert_eq!(d.settings.new_object.gap_swatch, "Renamed Gap");
    }
}
