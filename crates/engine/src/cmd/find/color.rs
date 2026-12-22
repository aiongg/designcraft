//! Find/Change › Object by color (`color`): the uses of a swatch in objects, text, style definitions and the defaults
//! of what comes later, one after the other, and another swatch in their place.
//!
//! One search covers all of them, so that Change All is one undo step, and so that style definitions change before the
//! text is searched: text colored by a style then follows it and gets no color of its own.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use designcraft_doc::color::SwatchClass;
use designcraft_doc::color::swatch::NONE;
use designcraft_doc::{
    AnchoredSel, CellAddr, CharAttrs, CharProps, Document, Item, ItemId, Selection, Story, StoryId, StyleKind, SwatchPart, SwatchSite, SwatchSlot,
    TextSel,
};
use serde_json::{Value, json};

use super::objects::{Change, Criteria, bool_param, text_param};
use super::{Target, all_documents, document_targets, target_text};
use crate::cmd::bad;
use crate::cmd::object::known_swatch;
use crate::{DocState, Result, Session};

/// What `color.roots` names of an object.
const ROOTS: [(&str, SwatchSite); 6] = [
    ("fill", SwatchSite::Fill),
    ("stroke", SwatchSite::Stroke),
    ("effects", SwatchSite::Effect),
    ("frame", SwatchSite::Frame),
    ("graphic", SwatchSite::Graphic),
    ("table", SwatchSite::Table),
];

/// Params that only a color search reads.
const COLOR_ONLY: [&str; 4] = ["objects", "text", "styles", "defaults"];

const FIND: &str = "find.objects";
const NEXT: &str = "find.nextObject";
const CHANGE: &str = "find.changeObjects";

/// The undo step of a change of color.
const LABEL: &str = "Change Color";

fn given<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

/// Whether `p` searches for a color. Without one, what only a color search does is refused rather than left undone.
pub(super) fn requested(p: &Value, cmd: &str) -> Result<bool> {
    if given(p, "color").is_some() {
        return Ok(true);
    }
    let only = COLOR_ONLY.iter().copied().find(|k| given(p, k).is_some());
    let only = only.or_else(|| given(p, "scope").filter(|v| *v != "document").map(|_| "scope"));
    let only = only.or_else(|| p.get("change").and_then(|c| given(c, "color")).map(|_| "change.color"));
    match only {
        Some(key) => Err(bad(cmd, format!("`{key}` goes with `color`, the swatch to find"))),
        None => Ok(false),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Document,
    Selection,
    AllDocuments,
}

/// A search for the uses of a swatch.
struct Request {
    from: String,
    roots: Vec<SwatchSite>,
    objects: bool,
    text: bool,
    styles: bool,
    defaults: bool,
    /// What else an object must meet. Only objects can: with any, nothing else is searched.
    criteria: Criteria,
    scope: Scope,
}

/// Where a use stands in the order of Find Next: objects on spreads, anchored objects, text, styles, the defaults;
/// then the place in the document.
type Place = (u8, usize, usize);

/// A color of characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextColor {
    Fill,
    Stroke,
    Underline,
    Strikethrough,
    KentenFill,
    KentenStroke,
    RubyFill,
    RubyStroke,
}

impl TextColor {
    const ALL: [TextColor; 8] = [
        TextColor::Fill,
        TextColor::Stroke,
        TextColor::Underline,
        TextColor::Strikethrough,
        TextColor::KentenFill,
        TextColor::KentenStroke,
        TextColor::RubyFill,
        TextColor::RubyStroke,
    ];

    /// The swatch, and whether anything is painted with it.
    fn read(self, c: &CharProps) -> (&str, bool) {
        match self {
            TextColor::Fill => (&c.fill, true),
            TextColor::Stroke => (&c.stroke, c.stroke_weight > 0.0),
            TextColor::Underline => (&c.underline_color, c.underline),
            TextColor::Strikethrough => (&c.strikethrough_color, c.strikethrough),
            TextColor::KentenFill => (&c.kenten_fill, c.kenten),
            TextColor::KentenStroke => (&c.kenten_stroke, c.kenten),
            TextColor::RubyFill => (&c.ruby_fill, !c.ruby.is_empty()),
            TextColor::RubyStroke => (&c.ruby_stroke, !c.ruby.is_empty()),
        }
    }

    fn set(self, over: &mut CharAttrs, swatch: &str) {
        let at = match self {
            TextColor::Fill => &mut over.fill,
            TextColor::Stroke => &mut over.stroke,
            TextColor::Underline => &mut over.underline_color,
            TextColor::Strikethrough => &mut over.strikethrough_color,
            TextColor::KentenFill => &mut over.kenten_fill,
            TextColor::KentenStroke => &mut over.kenten_stroke,
            TextColor::RubyFill => &mut over.ruby_fill,
            TextColor::RubyStroke => &mut over.ruby_stroke,
        };
        *at = Some(swatch.to_string());
    }

    fn takes_gradient(self) -> bool {
        matches!(self, TextColor::Fill | TextColor::Stroke)
    }
}

/// A stretch of text in which every character uses the color.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TextUse {
    story: StoryId,
    cell: Option<CellAddr>,
    range: Range<usize>,
    /// Which of its colors, run by run.
    runs: Vec<(Range<usize>, Vec<TextColor>)>,
}

impl TextUse {
    /// The part of it in `r`.
    fn within(mut self, r: &Range<usize>) -> Option<TextUse> {
        let clip = |x: &Range<usize>| x.start.max(r.start)..x.end.min(r.end);
        self.range = clip(&self.range);
        self.runs = self.runs.iter().map(|(run, colors)| (clip(run), colors.clone())).filter(|(run, _)| !run.is_empty()).collect();
        (!self.range.is_empty()).then_some(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Use {
    /// An object on a spread or parent, with the tables in the text it is the first frame of.
    Item(ItemId),
    /// An object anchored in text, with the objects in it.
    Anchored(AnchoredSel, ItemId),
    Text(TextUse),
    Style(StyleKind, String),
    Defaults,
}

/// What a search in the selection covers.
#[derive(Default)]
struct Within {
    items: HashSet<ItemId>,
    /// Texts of those items' frames, and of the frames anchored in them.
    stories: HashSet<StoryId>,
    text: Option<Target>,
}

impl Within {
    fn of(d: &Document, sel: &Selection, cmd: &str) -> Result<Within> {
        if sel.cells.is_some() {
            return Err(bad(cmd, "a search in selected table cells isn't supported; select their text or the frame"));
        }
        let mut out = Within::default();
        if let Some(t) = sel.text.filter(|t| !t.is_caret()) {
            target_text(d, t.story, t.cell, &t.range())?;
            out.text = Some((t.story, t.cell, t.range()));
        }
        let mut todo = Vec::new();
        let anchored = sel.anchored.and_then(|a| a.object(d)).map(|o| &o.item);
        for it in sel.items.iter().filter_map(|id| d.item(*id)).chain(anchored) {
            it.walk(&mut |it| {
                out.items.insert(it.id);
                todo.extend(it.text_frame().map(|tf| tf.story));
            });
        }
        if out.text.is_none() && out.items.is_empty() {
            return Err(bad(cmd, "nothing is selected"));
        }
        let targets = document_targets(d);
        while let Some(sid) = todo.pop() {
            if !out.stories.insert(sid) {
                continue;
            }
            for (_, cell, _) in targets.iter().filter(|(story, _, _)| *story == sid) {
                for o in d.text_story(sid, *cell).into_iter().flat_map(|st| &st.objects) {
                    o.item.walk(&mut |it| todo.extend(it.text_frame().map(|tf| tf.story)));
                }
            }
        }
        Ok(out)
    }

    /// The part of target `t` it covers.
    fn clip(&self, t: &Target) -> Option<Range<usize>> {
        if self.stories.contains(&t.0) {
            return Some(t.2.clone());
        }
        self.text.as_ref().filter(|(sid, cell, _)| *sid == t.0 && *cell == t.1).map(|(_, _, r)| r.clone())
    }
}

/// Every object on spreads, then parents, in the order of [`Item::walk`], and whether it, a group around it or its
/// layer is locked.
fn page_items(d: &Document) -> Vec<(&Item, bool)> {
    fn add<'a>(d: &Document, it: &'a Item, locked: bool, out: &mut Vec<(&'a Item, bool)>) {
        let locked = locked || is_locked(d, it);
        out.push((it, locked));
        for child in it.children() {
            add(d, child, locked, out);
        }
    }
    let mut out = Vec::new();
    for sp in d.spreads.iter().chain(d.parents.iter()) {
        for it in &sp.items {
            add(d, it, false, &mut out);
        }
    }
    out
}

fn is_locked(d: &Document, it: &Item) -> bool {
    it.locked || d.layer(it.layer).is_some_and(|l| l.locked)
}

/// The objects a change leaves alone: the locked ones ([`page_items`]), and what is anchored in the text of a locked
/// frame.
fn locked_items(d: &Document) -> HashSet<ItemId> {
    fn add(d: &Document, it: &Item, locked: bool, out: &mut HashSet<ItemId>) {
        let locked = locked || is_locked(d, it);
        if locked {
            out.insert(it.id);
        }
        for child in it.children() {
            add(d, child, locked, out);
        }
    }
    let mut out: HashSet<ItemId> = page_items(d).into_iter().filter(|(_, locked)| *locked).map(|(it, _)| it.id).collect();
    let anchored: Vec<_> = document_targets(d)
        .into_iter()
        .filter_map(|(sid, cell, _)| Some((d.story(sid)?, d.text_story(sid, cell)?)))
        .filter(|(_, st)| !st.objects.is_empty())
        .collect();
    // A frame anchored in a locked frame's text locks what is anchored in its own.
    loop {
        let before = out.len();
        for (root, st) in &anchored {
            let locked = root.frames.iter().any(|f| out.contains(f));
            for o in &st.objects {
                add(d, &o.item, locked, &mut out);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Whether a style of `kind` says with `[None]` that something has no color, where text and tables only leave out a
/// stroke or a line they never had.
fn style_names_none(kind: StyleKind, part: SwatchPart) -> bool {
    match kind {
        StyleKind::Paragraph | StyleKind::Character => part == SwatchPart::Fill,
        StyleKind::Object => part != SwatchPart::Detail,
        StyleKind::Cell | StyleKind::Table => false,
    }
}

fn style_place(d: &Document, kind: StyleKind, name: &str) -> Place {
    let s = &d.styles;
    let at = match kind {
        StyleKind::Paragraph => s.paragraph.iter().position(|x| x.name == name),
        StyleKind::Character => s.character.iter().position(|x| x.name == name),
        StyleKind::Object => s.object.iter().position(|x| x.name == name),
        StyleKind::Cell => s.cell.iter().position(|x| x.name == name),
        StyleKind::Table => s.table.iter().position(|x| x.name == name),
    };
    (3, StyleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0), at.unwrap_or(0))
}

const DEFAULTS_PLACE: Place = (4, 0, 0);

/// The swatch that takes the place of the color.
struct Paint {
    to: String,
    gradient: bool,
}

/// A change: `paint` in place of the color, if any, and `other` on the objects.
struct Edit<'a> {
    paint: Option<&'a Paint>,
    other: &'a Change,
}

/// What a change did at one use.
#[derive(Default)]
struct Tally {
    changed: bool,
    /// Left as it was: a place that takes no gradient was to get one.
    no_gradient: bool,
    locked: bool,
}

impl Paint {
    fn put(&self, slot: SwatchSlot, name: &mut String, tally: &mut Tally) {
        if self.gradient && slot.part == SwatchPart::Detail {
            tally.no_gradient = true;
        } else {
            name.clone_from(&self.to);
            tally.changed = true;
        }
    }
}

/// How many uses a change changed and left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Done {
    objects: u64,
    text: u64,
    styles: u64,
    defaults: u64,
    locked: u64,
    no_gradient: u64,
    left_styles: u64,
    left_paragraphs: u64,
}

impl Done {
    fn changed(&self) -> u64 {
        self.objects + self.text + self.styles + self.defaults
    }

    /// Counts one use, as `tally` has it, in `at` when it changed.
    fn count(&mut self, tally: &Tally, at: impl FnOnce(&mut Self) -> &mut u64) {
        self.locked += u64::from(tally.locked);
        self.no_gradient += u64::from(tally.no_gradient);
        *at(self) += u64::from(tally.changed);
    }

    fn to_json(&self) -> Value {
        let skipped: Vec<Value> = [("locked", self.locked), ("gradient", self.no_gradient)]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(reason, count)| json!({"reason": reason, "count": count}))
            .collect();
        json!({
            "changed": {"objects": self.objects, "text": self.text, "styles": self.styles, "defaults": self.defaults},
            "skipped": skipped,
            "left": {"styles": self.left_styles, "paragraphs": self.left_paragraphs},
        })
    }

    /// Adds what [`Self::to_json`] of another document's change says.
    fn add(&mut self, v: &Value) {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        self.objects += n(&v["changed"]["objects"]);
        self.text += n(&v["changed"]["text"]);
        self.styles += n(&v["changed"]["styles"]);
        self.defaults += n(&v["changed"]["defaults"]);
        for skipped in v["skipped"].as_array().into_iter().flatten() {
            match skipped["reason"].as_str() {
                Some("locked") => self.locked += n(&skipped["count"]),
                _ => self.no_gradient += n(&skipped["count"]),
            }
        }
        self.left_styles += n(&v["left"]["styles"]);
        self.left_paragraphs += n(&v["left"]["paragraphs"]);
    }
}

impl Request {
    fn parse(d: &Document, p: &Value, cmd: &str) -> Result<Request> {
        let color = p.get("color").filter(|c| c.is_object()).ok_or_else(|| bad(cmd, "`color` is an object: {swatch, roots?}"))?;
        let from = text_param(color, "swatch", cmd)?.ok_or_else(|| bad(cmd, "`color` needs a `swatch`"))?;
        let names = || ROOTS.map(|(n, _)| n).join(", ");
        let roots = match given(color, "roots") {
            None => ROOTS.map(|(_, site)| site).to_vec(),
            Some(Value::Array(list)) if !list.is_empty() => list
                .iter()
                .map(|v| {
                    let root = ROOTS.iter().find(|(n, _)| v == n).map(|(_, site)| *site);
                    root.ok_or_else(|| bad(cmd, format!("color.roots: {v} isn't one of {}", names())))
                })
                .collect::<Result<_>>()?,
            Some(v) => return Err(bad(cmd, format!("color.roots lists one or more of {}, not {v}", names()))),
        };
        let scope = match text_param(p, "scope", cmd)? {
            None | Some("document") => Scope::Document,
            Some("selection") => Scope::Selection,
            Some("allDocuments") => Scope::AllDocuments,
            Some(v) => return Err(bad(cmd, format!("`scope` is document, selection or allDocuments, not `{v}`"))),
        };
        let look = |key: &str, unsaid: bool| bool_param(p, key, cmd).map(|v| v.unwrap_or(unsaid));
        let criteria = Criteria::parse(d, p, cmd)?;
        let (text, styles, defaults) = (look("text", false)?, look("styles", true)?, look("defaults", false)?);
        let (any_object, whole) = (criteria.is_empty(), scope != Scope::Selection);
        Ok(Request {
            from: from.to_string(),
            roots,
            objects: look("objects", true)?,
            text: text && any_object,
            styles: styles && any_object && whole,
            defaults: defaults && any_object && whole,
            criteria,
            scope,
        })
    }

    /// Refuses a color that the document, or with All Documents no open one, has.
    fn check_color(&self, s: &Session, cmd: &str) -> Result<()> {
        if self.scope == Scope::AllDocuments && s.documents().iter().any(|st| st.doc.swatch(&self.from).is_some()) {
            return Ok(());
        }
        known_swatch(&s.doc()?.doc, &self.from, cmd, "color.swatch")
    }

    /// Whether `name` at `slot` is a use. What is switched off isn't, or every object would use the black of the shadow
    /// it doesn't have. `[None]` is one only where `none` says so.
    fn is_use(&self, slot: SwatchSlot, name: &str, none: bool) -> bool {
        slot.on && name == self.from && (none || name != NONE)
    }

    /// The uses in what `it` names itself.
    fn visit_item(&self, it: &mut Item, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        it.map_swatches(&mut |slot, name| {
            if self.roots.contains(&slot.site) && self.is_use(slot, name, slot.part != SwatchPart::Detail) {
                visit(slot, name);
            }
        });
    }

    fn visit_tables(&self, st: &mut Story, visit: &mut dyn FnMut(SwatchSlot, &mut String)) {
        st.map_table_swatches(&mut |slot, name| {
            if self.is_use(slot, name, false) {
                visit(slot, name);
            }
        });
    }

    /// The text whose tables are searched with `it`: the one it is the first frame of.
    fn tables_of(&self, d: &Document, it: &Item) -> Option<StoryId> {
        let sid = it.text_frame().filter(|_| self.roots.contains(&SwatchSite::Table))?.story;
        let st = d.story(sid)?;
        (st.frames.first() == Some(&it.id) && !(st.tables.is_empty() && st.notes.is_empty())).then_some(sid)
    }

    /// Whether `it` meets the criteria and uses the color. Works on copies: the walks take what they visit mutably.
    fn item_uses(&self, d: &Document, it: &Item) -> bool {
        if !self.criteria.matches(it) {
            return false;
        }
        let mut used = false;
        self.visit_item(&mut it.clone(), &mut |_, _| used = true);
        if !used && let Some(st) = self.tables_of(d, it).and_then(|sid| d.story(sid)) {
            self.visit_tables(&mut st.clone(), &mut |_, _| used = true);
        }
        used
    }

    /// The uses in `d`, in the order Find Next goes through them.
    fn uses(&self, d: &Document, within: Option<&Within>) -> Vec<(Place, Use)> {
        let mut out = Vec::new();
        if self.objects {
            for (i, (it, _)) in page_items(d).into_iter().enumerate() {
                if within.is_none_or(|w| w.items.contains(&it.id)) && self.item_uses(d, it) {
                    out.push(((0, i, 0), Use::Item(it.id)));
                }
            }
            for (t, (story, cell, _)) in document_targets(d).into_iter().enumerate() {
                for (index, o) in d.text_story(story, cell).into_iter().flat_map(|st| &st.objects).enumerate() {
                    if within.is_some_and(|w| !w.stories.contains(&story) && !w.items.contains(&o.item.id)) {
                        continue;
                    }
                    let mut used = false;
                    o.item.walk(&mut |it| used = used || self.item_uses(d, it));
                    if used {
                        out.push(((1, t, index), Use::Anchored(AnchoredSel { story, index, cell }, o.item.id)));
                    }
                }
            }
        }
        out.extend(self.text_uses(d, within));
        if self.styles {
            out.extend(self.style_uses(d));
        }
        if self.defaults {
            let mut used = false;
            d.clone().map_default_swatches(&mut |slot, name| used = used || self.is_use(slot, name, slot.part != SwatchPart::Detail));
            if used {
                out.push((DEFAULTS_PLACE, Use::Defaults));
            }
        }
        out
    }

    fn text_uses(&self, d: &Document, within: Option<&Within>) -> Vec<(Place, Use)> {
        let mut out = Vec::new();
        for (i, t) in document_targets(d).into_iter().enumerate().filter(|_| self.text) {
            let Some(r) = within.map_or(Some(t.2.clone()), |w| w.clip(&t)) else { continue };
            out.extend(self.uses_in_text(d, t.0, t.1, &r).into_iter().map(|u| ((2, i, u.range.start), Use::Text(u))));
        }
        out
    }

    /// The longest stretches of `r` that use the color, each paragraph's apart, whether the text or a style gives it.
    fn uses_in_text(&self, d: &Document, sid: StoryId, cell: Option<CellAddr>, r: &Range<usize>) -> Vec<TextUse> {
        let Some(st) = d.text_story(sid, cell) else { return Vec::new() };
        let mut out: Vec<TextUse> = Vec::new();
        let runs: Vec<_> = st.runs().collect();
        let mut first = 0;
        for (para, format) in st.para_ranges().into_iter().zip(&st.paras) {
            let (a, b) = (para.start.max(r.start), para.end.min(r.end));
            if a >= b {
                continue;
            }
            while runs.get(first).is_some_and(|(run, _)| run.end <= a) {
                first += 1;
            }
            let (_, base) = d.styles.resolve_para(format);
            for (run, format) in runs.iter().skip(first).take_while(|(run, _)| run.start < b) {
                let part = run.start.max(a)..run.end.min(b);
                let colors = self.text_colors(&d.styles.resolve_char(&base, format));
                if part.is_empty() || colors.is_empty() {
                    continue;
                }
                match out.last_mut() {
                    Some(last) if last.range.end == part.start => {
                        last.range.end = part.end;
                        last.runs.push((part, colors));
                    }
                    _ => out.push(TextUse { story: sid, cell, range: part.clone(), runs: vec![(part, colors)] }),
                }
            }
        }
        out
    }

    /// The colors of `c` that are the one searched for. `[None]` counts for the fill alone: text without a stroke has it
    /// there.
    fn text_colors(&self, c: &CharProps) -> Vec<TextColor> {
        let found = |color: &TextColor| {
            let (name, on) = color.read(c);
            on && name == self.from && (name != NONE || *color == TextColor::Fill)
        };
        TextColor::ALL.into_iter().filter(found).collect()
    }

    fn style_uses(&self, d: &Document) -> Vec<(Place, Use)> {
        let mut found: Vec<(StyleKind, String)> = Vec::new();
        (*d.styles).clone().map_swatches(&mut |kind, style, slot, name| {
            if self.is_use(slot, name, style_names_none(kind, slot.part)) && found.last().is_none_or(|(k, n)| *k != kind || n != style) {
                found.push((kind, style.to_string()));
            }
        });
        found.into_iter().map(|(kind, name)| (style_place(d, kind, &name), Use::Style(kind, name))).collect()
    }

    /// How many paragraphs have the color in rules, shading or a border of their own, which no search reaches.
    fn paragraphs(&self, d: &Document) -> u64 {
        if !self.criteria.is_empty() || self.scope == Scope::Selection {
            return 0;
        }
        let mut n = 0;
        for (sid, cell, _) in document_targets(d) {
            for p in d.text_story(sid, cell).into_iter().flat_map(|st| &st.paras) {
                let mut used = false;
                p.para.clone().map_swatches(&mut |slot, name| used = used || self.is_use(slot, name, false));
                n += u64::from(used);
            }
        }
        n
    }

    /// What `find.objects` answers for one document.
    fn describe(&self, d: &Document, uses: &[(Place, Use)]) -> Value {
        let (mut ids, mut anchored, mut text, mut styles) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut defaults = false;
        for (_, u) in uses {
            match u {
                Use::Item(id) => ids.push(json!(id.0)),
                Use::Anchored(..) => anchored.push(use_json(u)),
                Use::Text(_) => text.push(use_json(u)),
                Use::Style(kind, name) => styles.push(json!({"kind": kind.id(), "name": name})),
                Use::Defaults => defaults = true,
            }
        }
        let not_searched = json!({"paragraphs": self.paragraphs(d)});
        json!({"ids": ids, "anchored": anchored, "text": text, "styles": styles, "defaults": defaults, "notSearched": not_searched})
    }

    /// Makes `edit` at `uses` in `d`. `selected`: they are not all the uses `within` covers, only those Change is for.
    fn apply(&self, d: &mut Document, uses: &[(Place, Use)], within: Option<&Within>, edit: &Edit<'_>, selected: bool) -> Result<Done> {
        let mut done = Done::default();
        let mut styles_changed = false;
        if let Some(paint) = edit.paint {
            styles_changed = self.change_styles(d, uses, paint, &mut done);
            if uses.iter().any(|(_, u)| *u == Use::Defaults) {
                let mut tally = Tally::default();
                d.map_default_swatches(&mut |slot, name| {
                    if self.is_use(slot, name, slot.part != SwatchPart::Detail) {
                        paint.put(slot, name, &mut tally);
                    }
                });
                done.count(&tally, |n| &mut n.defaults);
            }
        }
        self.change_objects(d, uses, edit, &mut done)?;
        let Some(paint) = edit.paint else { return Ok(done) };
        // Text that follows a changed style has the new color already.
        let again = (styles_changed && !selected).then(|| self.text_uses(d, within));
        for (_, u) in again.as_deref().unwrap_or(uses) {
            if let Use::Text(u) = u {
                let tally = change_text(d, u, paint);
                done.count(&tally, |n| &mut n.text);
            }
        }
        if !selected {
            self.change_paragraph_ends(d, within, paint);
            done.left_paragraphs = self.paragraphs(d);
            if !self.styles && self.criteria.is_empty() && self.scope != Scope::Selection {
                done.left_styles = self.style_uses(d).len() as u64;
            }
        }
        Ok(done)
    }

    /// Gives the paragraph ends that have the color themselves the new one: they show nothing, so they are no use, but
    /// text typed there would have it, and the swatch would stay in use.
    fn change_paragraph_ends(&self, d: &mut Document, within: Option<&Within>, paint: &Paint) {
        for t in document_targets(d).into_iter().filter(|_| self.text) {
            let Some(r) = within.map_or(Some(t.2.clone()), |w| w.clip(&t)) else { continue };
            let Some(st) = d.text_story(t.0, t.1) else { continue };
            let mut ends = Vec::new();
            for (run, format) in st.runs().filter(|(run, _)| run.start < r.end && r.start < run.end) {
                if format.over.fill.as_ref() == Some(&self.from) {
                    let text = st.text.get(run.clone()).unwrap_or_default();
                    ends.extend(text.match_indices('\n').map(|(at, _)| run.start + at).filter(|at| r.contains(at)));
                }
            }
            if let Some(st) = d.text_story_mut(t.0, t.1).filter(|_| !ends.is_empty()) {
                ends.into_iter().for_each(|at| st.format_chars(at..at + 1, |f| TextColor::Fill.set(&mut f.over, &paint.to)));
            }
        }
    }

    /// Changes the objects among `uses`, but for the locked ones.
    fn change_objects(&self, d: &mut Document, uses: &[(Place, Use)], edit: &Edit<'_>, done: &mut Done) -> Result<()> {
        if !uses.iter().any(|(_, u)| matches!(u, Use::Item(_) | Use::Anchored(..))) {
            return Ok(());
        }
        let locked = locked_items(d);
        for (_, u) in uses {
            let mut tally = Tally::default();
            let mut stories = Vec::new();
            match u {
                Use::Item(id) if locked.contains(id) => tally.locked = true,
                Use::Item(id) => {
                    let Some(it) = d.item(*id) else { continue };
                    stories.extend(self.tables_of(d, it));
                    let new = self.change_item(d, it, edit, &mut tally)?;
                    if let Some(it) = d.item_mut(*id) {
                        *it = new;
                    }
                }
                Use::Anchored(a, _) => {
                    let Some(o) = a.object(d) else { continue };
                    let mut new = o.item.clone();
                    self.change_nested(d, &mut new, &locked, edit, &mut tally, &mut stories)?;
                    if let Some(o) = a.object_mut(d) {
                        o.item = new;
                    }
                }
                Use::Text(_) | Use::Style(..) | Use::Defaults => continue,
            }
            if let Some(paint) = edit.paint {
                for sid in stories {
                    if let Some(st) = d.story_mut(sid) {
                        self.visit_tables(st, &mut |slot, name| paint.put(slot, name, &mut tally));
                    }
                }
            }
            done.count(&tally, |n| &mut n.objects);
        }
        Ok(())
    }

    /// Changes the style definitions among `uses`; true when one changed.
    fn change_styles(&self, d: &mut Document, uses: &[(Place, Use)], paint: &Paint, done: &mut Done) -> bool {
        let mut styles: Vec<(StyleKind, &str, Tally)> = uses
            .iter()
            .filter_map(|(_, u)| if let Use::Style(kind, name) = u { Some((*kind, name.as_str(), Tally::default())) } else { None })
            .collect();
        if styles.is_empty() {
            return false;
        }
        let before = Arc::clone(&d.styles);
        d.styles_mut().map_swatches(&mut |kind, style, slot, name| {
            if self.is_use(slot, name, style_names_none(kind, slot.part))
                && let Some((_, _, tally)) = styles.iter_mut().find(|(k, n, _)| *k == kind && *n == style)
            {
                paint.put(slot, name, tally);
            }
        });
        for (_, _, tally) in &styles {
            done.count(tally, |n| &mut n.styles);
        }
        let changed = styles.iter().any(|(_, _, tally)| tally.changed);
        // Objects and tables keep the values of their styles. A search of all their colors finds those by themselves;
        // otherwise they follow the definition, as after an edit of the style.
        if changed && !(self.objects && ROOTS.iter().all(|(_, site)| self.roots.contains(site))) {
            let after = Arc::clone(&d.styles);
            for new in &after.object {
                if let Some(old) = before.object.iter().find(|old| old.name == new.name && *old != new) {
                    crate::cmd::style::follow_object_style(d, &before, old, new);
                }
            }
            crate::cmd::table::follow_styles(d, &before, crate::cmd::table::Follow::default());
        }
        changed
    }

    /// `it` with its own values changed.
    fn change_item(&self, d: &Document, it: &Item, edit: &Edit<'_>, tally: &mut Tally) -> Result<Item> {
        let mut new = it.clone();
        if let Some(paint) = edit.paint {
            self.visit_item(&mut new, &mut |slot, name| paint.put(slot, name, tally));
        } else {
            tally.changed = true;
        }
        edit.other.apply(d, &new, CHANGE)
    }

    /// [`Self::change_item`] on `it` and the objects in it that use the color; `stories` gets the texts whose tables
    /// they show.
    fn change_nested(
        &self,
        d: &Document,
        it: &mut Item,
        locked: &HashSet<ItemId>,
        edit: &Edit<'_>,
        tally: &mut Tally,
        stories: &mut Vec<StoryId>,
    ) -> Result<()> {
        if self.item_uses(d, it) {
            if locked.contains(&it.id) {
                tally.locked = true;
            } else {
                stories.extend(self.tables_of(d, it));
                *it = self.change_item(d, it, edit, tally)?;
            }
        }
        for child in it.children_mut().into_iter().flatten() {
            self.change_nested(d, Arc::make_mut(child), locked, edit, tally, stories)?;
        }
        Ok(())
    }
}

fn change_text(d: &mut Document, u: &TextUse, paint: &Paint) -> Tally {
    let mut tally = Tally::default();
    let Some(st) = d.text_story_mut(u.story, u.cell) else { return tally };
    for (run, colors) in &u.runs {
        let takes: Vec<TextColor> = colors.iter().copied().filter(|c| !paint.gradient || c.takes_gradient()).collect();
        tally.no_gradient |= takes.len() < colors.len();
        if !takes.is_empty() {
            tally.changed = true;
            st.format_chars(run.clone(), |f| takes.iter().for_each(|c| c.set(&mut f.over, &paint.to)));
        }
    }
    tally
}

fn cell_json(cell: CellAddr) -> Value {
    json!({"table": cell.table, "row": cell.row, "col": cell.col})
}

/// One use as Find Next reports it.
fn use_json(u: &Use) -> Value {
    let (mut out, cell) = match u {
        Use::Item(id) => (json!({"id": id.0}), None),
        Use::Anchored(a, id) => (json!({"id": id.0, "story": a.story.0, "index": a.index}), a.cell),
        Use::Text(t) => (json!({"story": t.story.0, "start": t.range.start, "end": t.range.end}), t.cell),
        Use::Style(kind, name) => (json!({"style": {"kind": kind.id(), "name": name}}), None),
        Use::Defaults => (json!({"defaults": true}), None),
    };
    if let Some(cell) = cell {
        out["cell"] = cell_json(cell);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// Find Next

/// Where the last color search left the session: what it selected, and what a selection can't say.
#[derive(Clone)]
pub(crate) struct ColorFind {
    uid: u64,
    selection: Selection,
    /// The search without what only a change reads.
    key: Value,
    /// Selection scope: the selection the search began with.
    within: Option<Selection>,
    at: At,
    /// All Documents: the uids of the documents still to search after this one.
    docs_left: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    /// The selection is the use found.
    Selection,
    Style(StyleKind, String),
    Defaults,
    /// Past the last use.
    End,
}

/// `p` without what differs between the commands that go through the same uses.
fn search_key(p: &Value) -> Value {
    let mut key = p.clone();
    if let Some(o) = key.as_object_mut() {
        for k in ["change", "selected", "select"] {
            o.remove(k);
        }
    }
    key
}

/// Where the last color search left `st`, while its selection is as the search left it.
fn current<'a>(s: &'a Session, st: &DocState) -> Option<&'a ColorFind> {
    s.color_find.as_ref().filter(|f| f.uid == st.uid && f.selection == st.selection)
}

/// The selection a search with Selection scope covers: the one it began with while Find Next steps through it.
fn scope_selection(s: &Session, req: &Request) -> Result<Option<Selection>> {
    if req.scope != Scope::Selection {
        return Ok(None);
    }
    let st = s.doc()?;
    Ok(Some(current(s, st).and_then(|f| f.within.clone()).unwrap_or_else(|| st.selection.clone())))
}

/// The place of the selection of `st` among the uses; `None`: before all of them.
fn selection_place(d: &Document, sel: &Selection) -> Option<Place> {
    let target = |sid: StoryId, cell: Option<CellAddr>| document_targets(d).iter().position(|(story, c, _)| *story == sid && *c == cell);
    if let Some(t) = sel.text {
        return Some((2, target(t.story, t.cell)?, t.range().end));
    }
    if let Some(a) = sel.anchored {
        return Some((1, target(a.story, a.cell)?, a.index));
    }
    match sel.items.as_slice() {
        [one] => Some((0, page_items(d).iter().position(|(it, _)| it.id == *one)?, 0)),
        _ => None,
    }
}

/// The first of `uses` after `at`. From inside a stretch of text, the rest of it.
fn after(uses: Vec<(Place, Use)>, at: Option<Place>) -> Option<Use> {
    let Some(at) = at else { return uses.into_iter().next().map(|(_, u)| u) };
    uses.into_iter().find_map(|(place, u)| match u {
        Use::Text(t) if (place.0, place.1) == (at.0, at.1) => {
            let rest = at.2.max(t.range.start)..t.range.end.max(at.2);
            t.within(&rest).map(Use::Text)
        }
        u => (place > at).then_some(u),
    })
}

/// Select `u`; a style and the defaults have nothing on the page to select.
fn select(st: &mut DocState, u: &Use) -> At {
    let (selection, at) = match u {
        Use::Item(id) => (Selection::items(vec![*id]), At::Selection),
        Use::Anchored(a, _) => (Selection { anchored: Some(*a), ..Selection::default() }, At::Selection),
        Use::Text(t) => {
            let frame = st.doc.story(t.story).and_then(|x| x.frames.first().copied());
            (Selection::text(TextSel { story: t.story, anchor: t.range.start, focus: t.range.end, frame, cell: t.cell }), At::Selection)
        }
        Use::Style(kind, name) => (Selection::default(), At::Style(*kind, name.clone())),
        Use::Defaults => (Selection::default(), At::Defaults),
    };
    st.selection = selection;
    st.bump_revision();
    at
}

/// `find.nextObject` with `color`.
pub(super) fn next(s: &mut Session, p: &Value) -> Result<Value> {
    let req = Request::parse(&s.doc()?.doc, p, NEXT)?;
    req.check_color(s, NEXT)?;
    let st = s.doc()?;
    let key = search_key(p);
    let within = scope_selection(s, &req)?;
    let last = current(s, st).filter(|f| f.key == key);
    let d = &st.doc;
    // Past the end the search starts again only once nothing marks a place in the document.
    let ended = last.is_some_and(|f| f.at == At::End);
    if ended && !st.selection.is_empty() {
        return Ok(Value::Null);
    }
    let last = last.filter(|_| !ended);
    let at = match last.map(|f| &f.at) {
        Some(At::Style(kind, name)) => Some(style_place(d, *kind, name)),
        Some(At::Defaults) => Some(DEFAULTS_PLACE),
        // A selection to search in is no place in the search.
        None if req.scope == Scope::Selection => None,
        _ => selection_place(d, &st.selection),
    };
    let docs_left = match last {
        _ if req.scope != Scope::AllDocuments => Vec::new(),
        Some(f) => f.docs_left.clone(),
        None => all_documents::others(s),
    };
    let area = within.as_ref().map(|sel| Within::of(d, sel, NEXT)).transpose()?;
    let (hit, docs_left) = match after(req.uses(d, area.as_ref()), at) {
        Some(hit) => (Some(hit), docs_left),
        None => in_next_document(s, p, docs_left)?,
    };
    let document = s.active_index().unwrap_or(0);
    let st = s.doc_mut()?;
    let at = hit.as_ref().map_or(At::End, |u| select(st, u));
    let (uid, selection) = (st.uid, st.selection.clone());
    s.color_find = Some(ColorFind { uid, selection, key, within, at, docs_left });
    let Some(hit) = hit else { return Ok(Value::Null) };
    let mut out = use_json(&hit);
    if req.scope == Scope::AllDocuments {
        out["document"] = json!(document);
    }
    Ok(out)
}

/// The first use in the documents `left` (uids), whose document becomes active, and the documents after that one.
fn in_next_document(s: &mut Session, p: &Value, left: Vec<u64>) -> Result<(Option<Use>, Vec<u64>)> {
    for (k, uid) in left.iter().enumerate() {
        let Some((i, st)) = s.documents().iter().enumerate().find(|(_, st)| st.uid == *uid) else { continue };
        let first = Request::parse(&st.doc, p, NEXT)?.uses(&st.doc, None).into_iter().next();
        if let Some((_, first)) = first {
            s.set_active(i);
            return Ok((Some(first), left.iter().skip(k + 1).copied().collect()));
        }
    }
    Ok((None, Vec::new()))
}

/// The uses among `uses` that Change changes: the style or defaults Find Next stopped at, else what is selected.
fn selected_uses(s: &Session, p: &Value, uses: Vec<(Place, Use)>) -> Result<Vec<(Place, Use)>> {
    let st = s.doc()?;
    let key = search_key(p);
    let at = current(s, st).filter(|f| f.key == key).map(|f| &f.at);
    let sel = &st.selection;
    let text = sel.text.filter(|t| !t.is_caret());
    let pick = |(place, u): (Place, Use)| {
        let u = match (u, at) {
            (Use::Style(kind, name), Some(At::Style(k, n))) if kind == *k && name == *n => Some(Use::Style(kind, name)),
            (Use::Defaults, Some(At::Defaults)) => Some(Use::Defaults),
            (Use::Item(id), _) if sel.items.contains(&id) => Some(Use::Item(id)),
            (Use::Anchored(a, id), _) if sel.anchored == Some(a) => Some(Use::Anchored(a, id)),
            (Use::Text(t), _) => text.filter(|x| x.story == t.story && x.cell == t.cell).and_then(|x| t.within(&x.range())).map(Use::Text),
            _ => None,
        };
        u.map(|u| (place, u))
    };
    Ok(uses.into_iter().filter_map(pick).collect())
}

/// The uses of `p`'s color without a change to the session, for a dialog that shows them. As `find.objects` with
/// `color`; `selected` gives only what Change would change.
pub fn color_uses(s: &Session, p: &Value) -> Result<Value> {
    let st = s.doc()?;
    let req = Request::parse(&st.doc, p, FIND)?;
    req.check_color(s, FIND)?;
    let selected = bool_param(p, "selected", FIND)?.unwrap_or(false);
    if req.scope != Scope::AllDocuments || selected {
        let area = scope_selection(s, &req)?.map(|sel| Within::of(&st.doc, &sel, FIND)).transpose()?;
        let uses = req.uses(&st.doc, area.as_ref());
        let uses = if selected { selected_uses(s, p, uses)? } else { uses };
        return Ok(req.describe(&st.doc, &uses));
    }
    let (mut ids, mut documents) = (json!([]), Vec::new());
    for (i, st) in s.documents().iter().enumerate() {
        let req = Request::parse(&st.doc, p, FIND)?;
        let uses = req.uses(&st.doc, None);
        let mut found = req.describe(&st.doc, &uses);
        if s.active_index() == Some(i) {
            ids = found["ids"].clone();
        }
        if !uses.is_empty() || found["notSearched"]["paragraphs"] != 0 {
            found["document"] = json!(i);
            documents.push(found);
        }
    }
    Ok(json!({"ids": ids, "documents": documents}))
}

/// `find.objects` with `color`.
pub(super) fn find(s: &mut Session, p: &Value) -> Result<Value> {
    let show = bool_param(p, "select", FIND)?.unwrap_or(true);
    let found = color_uses(s, p)?;
    let ids: Vec<ItemId> = found["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(ItemId).collect();
    if show && !ids.is_empty() {
        let within = scope_selection(s, &Request::parse(&s.doc()?.doc, p, FIND)?)?;
        let st = s.doc_mut()?;
        st.selection = Selection::items(ids);
        st.bump_revision();
        let (uid, selection) = (st.uid, st.selection.clone());
        s.color_find = within.map(|sel| ColorFind { uid, selection, key: Value::Null, within: Some(sel), at: At::Selection, docs_left: Vec::new() });
    }
    Ok(found)
}

// ---------------------------------------------------------------------------------------------------------------------
// Change

/// What a `change` in `d` puts in place of the color, if it names a swatch.
fn paint(d: &Document, change: &Value, from: &str) -> Result<Option<Paint>> {
    let Some(color) = given(change, "color") else { return Ok(None) };
    let to = if color.is_object() { text_param(color, "swatch", CHANGE)? } else { None };
    let to = to.ok_or_else(|| bad(CHANGE, "`change.color` is an object: {swatch}"))?;
    if to == from {
        return Err(bad(CHANGE, "choose a different Change Color"));
    }
    known_swatch(d, to, CHANGE, "change.color.swatch")?;
    let gradient = d.swatch(to).is_some_and(|w| w.kind().class() == SwatchClass::Gradient);
    Ok(Some(Paint { to: to.to_string(), gradient }))
}

/// `find.changeObjects` with `color`: Change All, or with `selected` Change.
pub(super) fn change(s: &mut Session, p: &Value) -> Result<Value> {
    let d = Arc::clone(&s.doc()?.doc);
    let req = Request::parse(&d, p, CHANGE)?;
    req.check_color(s, CHANGE)?;
    let selected = bool_param(p, "selected", CHANGE)?.unwrap_or(false);
    if req.scope == Scope::AllDocuments && !selected {
        return change_documents(s, p);
    }
    let change = p.get("change").unwrap_or(&Value::Null);
    let other = Change::parse(&d, change, CHANGE)?;
    let paint = paint(&d, change, &req.from)?;
    let area = scope_selection(s, &req)?.map(|sel| Within::of(&d, &sel, CHANGE)).transpose()?;
    let uses = req.uses(&d, area.as_ref());
    let uses = if selected { selected_uses(s, p, uses)? } else { uses };
    let mut doc = (*d).clone();
    let done = req.apply(&mut doc, &uses, area.as_ref(), &Edit { paint: paint.as_ref(), other: &other }, selected)?;
    if done.changed() > 0 {
        if paint.is_some() {
            s.step_label = Some(LABEL);
        }
        s.edit(move |d, _| {
            *d = doc;
            Ok(())
        })?;
    }
    Ok(done.to_json())
}

/// Change All in every open document that uses the color, with an undo step for each. A document that can't take the
/// change is refused before the first one changes.
fn change_documents(s: &mut Session, p: &Value) -> Result<Value> {
    let start = s.doc()?.uid;
    let change = p.get("change").unwrap_or(&Value::Null);
    let mut todo = Vec::new();
    for (i, st) in s.documents().iter().enumerate() {
        let req = Request::parse(&st.doc, p, CHANGE)?;
        let uses = req.uses(&st.doc, None);
        if uses.is_empty() && st.uid != start {
            continue;
        }
        let named = |e: crate::EngineError| if st.uid == start { e } else { bad(CHANGE, format!("`{}`: {e}", st.title())) };
        let (other, paint) = (Change::parse(&st.doc, change, CHANGE).map_err(named)?, paint(&st.doc, change, &req.from).map_err(named)?);
        if uses.is_empty() {
            continue;
        }
        if st.interaction.is_some() {
            return Err(bad(CHANGE, format!("`{}` has an unfinished edit; finish or cancel it first", st.title())));
        }
        req.apply(&mut (*st.doc).clone(), &uses, None, &Edit { paint: paint.as_ref(), other: &other }, false).map_err(named)?;
        todo.push((st.uid, i));
    }
    let journal = s.journal.len();
    let (mut total, mut documents) = (Done::default(), Vec::new());
    let uids = todo.iter().map(|(uid, _)| *uid).collect();
    let mut order = todo.into_iter().map(|(_, i)| i);
    let ran = all_documents::in_each(s, CHANGE, &all_documents::one_document(p), uids, start, self::change, |r| {
        total.add(r);
        let mut one = r.clone();
        one["document"] = json!(order.next());
        documents.push(one);
        true
    });
    // As a Change All of text: the journal holds this command, also when it stopped partway.
    s.journal.truncate(journal);
    if ran.is_err() {
        s.journal.push((CHANGE.to_string(), p.clone()));
    }
    ran?;
    // The commands run in the other documents dropped the label of this one's step.
    if given(change, "color").is_some() {
        s.step_label = Some(LABEL);
    }
    let mut out = total.to_json();
    out["documents"] = json!(documents);
    Ok(out)
}
