//! Tint swatches beside tint attributes (#3244), corrected in the finished styles, stories and spreads.
//!
//! The writers give each level (style, range, item, table, cell) the colour and the tint it sets. Beside a reference
//! to a `Tint` that isn't enough: another reader lets a percentage from any level take the place of the swatch's
//! own `TintValue` (measured on sample files), and -1 passes on the level above by the public specification while
//! our import reads it as full. So this pass checks every level: what a reader gets from the file must print as
//! what the document has, under both readings of -1. A level that doesn't is written with its colour and tint in full.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use designcraft_doc::TEXT_COLOR;

use super::common::tint_value;
use super::{El, Ex, Node};

const NO_COLOR: &str = "Swatch/None";
const NO_CELL_STYLE_ID: &str = "CellStyle/$ID/[None]";
const REGION_CELL_STYLES: [&str; 5] =
    ["HeaderRegionCellStyle", "BodyRegionCellStyle", "FooterRegionCellStyle", "LeftColumnRegionCellStyle", "RightColumnRegionCellStyle"];

/// How a slot's colour and tint print.
#[derive(Clone, Copy)]
enum Kind {
    Own,
    /// Text Color takes the text's swatch and tint: underline, strikethrough, a paragraph rule.
    Line,
    /// Text Color takes the text's swatch; -1 is the text's tint, whatever the colour. The text's slot.
    Kenten(usize),
    /// As kenten, but -1 beside a swatch of its own is full.
    Ruby(usize),
    /// Text Color takes the swatch of the paragraph's first character, or its last one.
    RuleGap {
        last: bool,
    },
}

/// A colour and the tint beside it, by their IDML names.
struct Slot {
    color: String,
    tint: String,
    kind: Kind,
    /// Whether a swatch is written as a property instead of an attribute; Text Color always is.
    property: bool,
}

impl Slot {
    fn new(name: &str, kind: Kind, property: bool) -> Self {
        Slot { color: format!("{name}Color"), tint: format!("{name}Tint"), kind, property }
    }

    fn own(name: &str) -> Self {
        Slot::new(name, Kind::Own, false)
    }

    /// Whether -1 is automatic here, not full.
    fn automatic(&self) -> bool {
        matches!(self.kind, Kind::Kenten(_) | Kind::Ruby(_))
    }

    fn read(&self, el: &El) -> Paint {
        let percent = el.num(&self.tint);
        Paint { color: el.prop(&self.color).map(Into::into), tint: percent.map(|p| (p >= 0.0).then_some((p / 100.0) as f32)) }
    }

    fn write(&self, el: &mut El, from: &Paint, to: &Paint) {
        if let Some(color) = to.color.as_ref().filter(|_| to.color != from.color) {
            let text = &**color == TEXT_COLOR;
            el.attrs.retain(|(k, _)| *k != self.color);
            if let Some(props) = el.find_mut("Properties") {
                props.children.retain(|n| !matches!(n, Node::El(e) if e.name == self.color));
            }
            if self.property || text {
                let value = El::new(&self.color).attr("type", if text { "string" } else { "object" }).text(&**color);
                match el.find_mut("Properties") {
                    Some(props) => props.push(value),
                    None => el.children.insert(0, Node::El(El::new("Properties").child(value))),
                }
            } else {
                el.set(&self.color, color);
            }
        }
        if let Some(tint) = to.tint.filter(|_| to.tint != from.tint) {
            el.set(&self.tint, tint.map_or_else(|| "-1".to_string(), tint_value));
        }
    }
}

/// The slots of each kind of element. The text's fill and stroke come first: marks look them up by place.
struct Slots {
    text: Vec<Slot>,
    /// The text's, then the paragraph's own.
    para: Vec<Slot>,
    object: Vec<Slot>,
    cell: Vec<Slot>,
    table: Vec<Slot>,
}

impl Slots {
    fn new() -> Self {
        let text = || {
            let mark = |color: &str, tint: &str, kind, property| Slot { color: color.into(), tint: tint.into(), kind, property };
            vec![
                Slot::own("Fill"),
                Slot::own("Stroke"),
                Slot::new("Underline", Kind::Line, false),
                Slot::new("StrikeThru", Kind::Line, false),
                mark("KentenFillColor", "KentenTint", Kind::Kenten(0), false),
                mark("KentenStrokeColor", "KentenStrokeTint", Kind::Kenten(1), false),
                mark("RubyFill", "RubyTint", Kind::Ruby(0), true),
                mark("RubyStroke", "RubyStrokeTint", Kind::Ruby(1), true),
            ]
        };
        let mut para = text();
        para.extend(["ParagraphShading", "ParagraphBorder", "ParagraphBorderGap"].map(|n| Slot::new(n, Kind::Own, true)));
        for (rule, last) in [("RuleAbove", false), ("RuleBelow", true)] {
            para.push(Slot::new(rule, Kind::Line, true));
            para.push(Slot::new(&format!("{rule}Gap"), Kind::RuleGap { last }, false));
        }
        let strokes = |prefixes: &[&str]| -> Vec<Slot> {
            prefixes.iter().flat_map(|p| [Slot::own(&format!("{p}Stroke")), Slot::own(&format!("{p}StrokeGap"))]).collect()
        };
        let mut cell = vec![Slot::own("Fill")];
        cell.extend(strokes(&["TopEdge", "LeftEdge", "BottomEdge", "RightEdge", "DiagonalLine"]));
        let pattern = ["StartRow", "EndRow", "StartColumn", "EndColumn"];
        let mut table = strokes(&["TopBorder", "LeftBorder", "BottomBorder", "RightBorder"]);
        table.extend(strokes(&pattern));
        table.extend(pattern.map(|p| Slot::own(&format!("{p}Fill"))));
        Slots { text: text(), para, object: ["Fill", "Stroke", "Gap"].map(Slot::own).into(), cell, table }
    }

    /// The slots of style element `name`.
    fn of_style(&self, name: &str) -> Option<&[Slot]> {
        match name {
            "CharacterStyle" => Some(&self.text),
            "ParagraphStyle" => Some(&self.para),
            "ObjectStyle" => Some(&self.object),
            "CellStyle" => Some(&self.cell),
            "TableStyle" => Some(&self.table),
            _ => None,
        }
    }
}

/// A colour reference and a tint, each absent when nothing gives it. A tint of `Some(None)` is -1.
#[derive(Clone, Debug, Default, PartialEq)]
struct Paint {
    color: Option<Rc<str>>,
    tint: Option<Option<f32>>,
}

impl Paint {
    fn over(&self, above: &Paint) -> Paint {
        Paint { color: self.color.clone().or_else(|| above.color.clone()), tint: self.tint.or(above.tint) }
    }
}

/// What the levels down to one give for a slot.
#[derive(Clone, Default)]
struct Seen {
    /// In the document.
    model: Paint,
    /// In the file, as our import reads it: -1 is full.
    ours: Paint,
    /// In the file, by the public specification: -1 takes the tint from the level above.
    spec: Paint,
}

impl Seen {
    fn over(&self, above: &Seen) -> Seen {
        Seen { model: self.model.over(&above.model), ours: self.ours.over(&above.ours), spec: self.spec.over(&above.spec) }
    }

    /// With a level that sets `set` and is written as `written`.
    fn with(&self, set: &Paint, written: &Paint, automatic: bool) -> Seen {
        let spec = Paint { color: written.color.clone(), tint: written.tint.filter(|t| automatic || t.is_some()) };
        Seen { model: set.clone(), ours: written.clone(), spec }.over(self)
    }
}

/// A level being checked: what each of its slots gives, and how it is written.
#[derive(Default)]
struct Level {
    seen: Vec<Seen>,
    written: Vec<Paint>,
}

/// The text at both ends of a paragraph, for its rules.
#[derive(Default)]
struct Ends {
    first: Option<Seen>,
    last: Option<Seen>,
}

struct Style {
    slots: Vec<Paint>,
    base: Option<String>,
    /// A character style can apply without a range that names it (nested and GREP styles), so its full tints
    /// stay 100 %.
    character: bool,
    regions: [Option<String>; 5],
}

#[derive(Default)]
struct StyleLevel {
    level: Level,
    regions: [Option<String>; 5],
}

/// The pass, with the state of every style.
pub(super) struct TintCheck {
    /// `Tint` reference → the reference of the colour it ends in and how much of it prints, if it ends in one.
    bases: HashMap<Rc<str>, Option<(Rc<str>, f32)>>,
    slots: Slots,
    styles: HashMap<String, StyleLevel>,
}

impl Ex<'_> {
    /// The pass for a document with tint swatches, after correcting `styles`, the root of the styles part.
    pub(super) fn tint_check(&self, styles: &mut El) -> Option<TintCheck> {
        if self.tints.is_empty() {
            return None;
        }
        let bases = self.tints.iter().map(|(name, base)| (self.sw(name).into(), base.as_ref().map(|(b, share)| (self.sw(b).into(), *share))));
        let mut check = TintCheck { bases: bases.collect(), slots: Slots::new(), styles: HashMap::new() };
        check.read_styles(styles);
        check.write_styles(styles, &mut HashSet::new());
        Some(check)
    }
}

impl TintCheck {
    /// Corrects a story, a spread or a parent spread.
    pub(super) fn part(&self, el: &mut El) {
        self.walk(el, &[], &mut Ends::default());
    }

    // ---------- one level ----------

    /// The swatch and percentage that `paint` prints with beside `text`; `None` when no level gives the colour.
    fn shown(kind: Kind, paint: &Paint, text: &Paint) -> Option<(Rc<str>, Option<f32>)> {
        let own = paint.tint.flatten();
        let color = paint.color.clone()?;
        let in_text_color = &*color == TEXT_COLOR;
        let color_or_text = if in_text_color { text.color.clone() } else { Some(color.clone()) };
        match kind {
            Kind::Own => Some((color, own)),
            Kind::Line => Some((color, own.filter(|_| !in_text_color))),
            Kind::Kenten(_) => Some((color_or_text?, own.or(text.tint.flatten()))),
            Kind::Ruby(_) => Some((color_or_text?, own.or(text.tint.flatten().filter(|_| in_text_color)))),
            Kind::RuleGap { .. } => Some((color_or_text?, own)),
        }
    }

    /// The colour at the end of a swatch's bases and how much of it prints.
    fn ink(&self, (color, tint): (Rc<str>, Option<f32>)) -> (Rc<str>, f32) {
        let tint = tint.unwrap_or(1.0);
        match self.bases.get(&color) {
            Some(Some((base, share))) => (base.clone(), (share * tint).clamp(0.0, 1.0)),
            _ => (color, tint),
        }
    }

    /// Whether the file prints as `ink` under both readings.
    fn prints(&self, ink: &(Rc<str>, f32), kind: Kind, seen: &Seen, text: &Seen) -> bool {
        let same = |shown: (Rc<str>, Option<f32>)| {
            let got = self.ink(shown);
            got.0 == ink.0 && (&*got.0 == NO_COLOR || (got.1 - ink.1).abs() < 1e-6)
        };
        let ours = Self::shown(kind, &seen.ours, &text.ours);
        let spec = Self::shown(kind, &seen.spec, &text.spec);
        // A percentage beside a tint swatch multiplies its tint in one reading and replaces it in the other.
        let replaced = spec.as_ref().is_some_and(|(color, tint)| tint.is_some() && matches!(self.bases.get(color), Some(Some(_))));
        !replaced && ours.is_some_and(same) && spec.is_some_and(same)
    }

    /// How a level that sets `set` below `above` is written: the first form that prints right. `quiet` levels
    /// write a full tint as -1, so that it can't replace the tint of a tint swatch below them.
    fn choose(&self, slot: &Slot, set: &Paint, above: &Seen, text: &Seen, quiet: bool) -> Paint {
        let model = set.over(&above.model);
        // A colour that only a range or a style below gives is checked there.
        let (Some(color), Some(shown)) = (&model.color, Self::shown(slot.kind, &model, &text.model)) else { return set.clone() };
        let ink = self.ink(shown);
        let automatic = slot.automatic();
        let full = set.tint.flatten().is_some_and(|t| (t - 1.0).abs() < f32::EPSILON);
        let as_none = full && !automatic && (quiet || self.bases.contains_key(color));
        let resolved = |tint| Paint { color: Some(color.clone()), tint: Some(tint) };
        let forms = [
            Paint { color: set.color.clone(), tint: if as_none { Some(None) } else { set.tint } },
            set.clone(),
            resolved(None),
            resolved(model.tint.flatten().or((!automatic).then_some(1.0))),
        ];
        let right = forms.into_iter().find(|form| self.prints(&ink, slot.kind, &above.with(set, form, automatic), text));
        right.unwrap_or(Paint { color: Some(ink.0), tint: Some(Some(ink.1)) })
    }

    /// Checks the slots `level` doesn't have yet. `ends` is the text a paragraph's rules take their colour from,
    /// when it isn't the level's own.
    fn check(&self, slots: &[Slot], set: &[Paint], above: &[Seen], quiet: bool, ends: Option<&Ends>, level: &mut Level) {
        let nothing = Seen::default();
        for (i, slot) in slots.iter().enumerate().skip(level.seen.len()) {
            let above = above.get(i).unwrap_or(&nothing);
            let own_text = |i: usize| level.seen.get(i).unwrap_or(&nothing);
            let text = match slot.kind {
                Kind::Own | Kind::Line => &nothing,
                Kind::Kenten(i) | Kind::Ruby(i) => own_text(i),
                Kind::RuleGap { last } => ends.and_then(|e| if last { e.last.as_ref() } else { e.first.as_ref() }).unwrap_or_else(|| own_text(0)),
            };
            let written = self.choose(slot, &set[i], above, text, quiet);
            let seen = above.with(&set[i], &written, slot.automatic());
            level.seen.push(seen);
            level.written.push(written);
        }
    }

    /// Checks and writes an element whose slots don't depend on what is inside it.
    fn element(&self, el: &mut El, slots: &[Slot], above: &[Seen]) -> Vec<Seen> {
        let set: Vec<Paint> = slots.iter().map(|s| s.read(el)).collect();
        let mut level = Level::default();
        self.check(slots, &set, above, false, None, &mut level);
        write(el, slots, &set, &level.written);
        level.seen
    }

    // ---------- styles ----------

    fn read_styles(&mut self, root: &El) {
        let mut read = HashMap::new();
        self.collect_styles(root, &mut read);
        for id in read.keys() {
            // The styles this one is based on that aren't checked yet, nearest first. A circle ends where it closes.
            let mut chain: Vec<&str> = Vec::new();
            let mut on_chain = HashSet::new();
            let mut next = Some(id.as_str());
            while let Some(id) = next.filter(|id| !self.styles.contains_key(*id) && on_chain.insert(*id)) {
                let Some(style) = read.get(id) else { break };
                chain.push(id);
                next = style.base.as_deref();
            }
            for id in chain.into_iter().rev() {
                let style = &read[id];
                let base = style.base.as_ref().and_then(|b| self.styles.get(b));
                let mut done = StyleLevel { regions: style.regions.clone(), ..Default::default() };
                if let Some(base) = base {
                    for (own, inherited) in done.regions.iter_mut().zip(&base.regions) {
                        *own = own.take().or_else(|| inherited.clone());
                    }
                }
                let slots = id.split('/').next().and_then(|name| self.slots.of_style(name)).unwrap_or_default();
                let above = base.map_or(&[] as &[Seen], |b| b.level.seen.as_slice());
                self.check(slots, &style.slots, above, !style.character, None, &mut done.level);
                self.styles.insert(id.to_string(), done);
            }
        }
    }

    fn collect_styles(&self, el: &El, out: &mut HashMap<String, Style>) {
        for e in el.elements() {
            let name = e.local();
            if let (Some(slots), Some(id)) = (self.slots.of_style(name), e.get("Self")) {
                // A built-in base is named without its element: `$ID/[None]`.
                let base = e.prop("BasedOn").map(|b| if b.starts_with(&format!("{name}/")) { b } else { format!("{name}/{b}") });
                out.entry(id.to_string()).or_insert_with(|| Style {
                    slots: slots.iter().map(|s| s.read(e)).collect(),
                    base,
                    character: name == "CharacterStyle",
                    regions: REGION_CELL_STYLES.map(|k| e.get(k).map(str::to_string)),
                });
            } else {
                self.collect_styles(e, out);
            }
        }
    }

    fn write_styles(&self, el: &mut El, written: &mut HashSet<String>) {
        for node in &mut el.children {
            let Node::El(e) = node else { continue };
            let (slots, id) = (self.slots.of_style(e.local()), e.get("Self").map(str::to_string));
            if let (Some(slots), Some(id)) = (slots, id) {
                // A repeated id is read as the first style that has it.
                if let Some(style) = self.styles.get(&id).filter(|_| written.insert(id.clone())) {
                    let set: Vec<Paint> = slots.iter().map(|s| s.read(e)).collect();
                    write(e, slots, &set, &style.level.written);
                }
            } else {
                self.write_styles(e, written);
            }
        }
    }

    /// What the style that `el` names in `key` gives.
    fn applied(&self, el: &El, key: &str) -> &[Seen] {
        el.get(key).and_then(|id| self.styles.get(id)).map_or(&[], |s| s.level.seen.as_slice())
    }

    // ---------- stories and spreads ----------

    /// Corrects what is inside `el`; `para` is the text of the paragraph around it.
    fn walk(&self, el: &mut El, para: &[Seen], ends: &mut Ends) {
        for node in &mut el.children {
            let Node::El(e) = node else { continue };
            match e.local() {
                "ParagraphStyleRange" => self.paragraph(e),
                "CharacterStyleRange" => {
                    let style = self.applied(e, "AppliedCharacterStyle");
                    let nothing = Seen::default();
                    let above: Vec<Seen> =
                        (0..self.slots.text.len()).map(|i| style.get(i).unwrap_or(&nothing).over(para.get(i).unwrap_or(&nothing))).collect();
                    let seen = self.element(e, &self.slots.text, &above);
                    if has_text(e) {
                        ends.last = seen.into_iter().next();
                        if ends.first.is_none() {
                            ends.first.clone_from(&ends.last);
                        }
                    }
                    self.part(e);
                }
                "Table" => self.table(e),
                _ => {
                    if ["AppliedObjectStyle", "FillColor", "StrokeColor"].iter().any(|k| e.get(k).is_some()) {
                        let above = self.applied(e, "AppliedObjectStyle");
                        self.element(e, &self.slots.object, above);
                    }
                    self.walk(e, para, ends);
                }
            }
        }
    }

    fn paragraph(&self, el: &mut El) {
        let slots = &self.slots.para;
        let set: Vec<Paint> = slots.iter().map(|s| s.read(el)).collect();
        let above = self.applied(el, "AppliedParagraphStyle");
        let mut level = Level::default();
        // The rules take their gap's colour from the text, so the ranges come first.
        self.check(&slots[..self.slots.text.len()], &set, above, true, None, &mut level);
        let mut ends = Ends::default();
        self.walk(el, &level.seen, &mut ends);
        self.check(slots, &set, above, true, Some(&ends), &mut level);
        write(el, slots, &set, &level.written);
    }

    fn table(&self, el: &mut El) {
        let above = self.applied(el, "AppliedTableStyle");
        self.element(el, &self.slots.table, above);
        // A cell without a style of its own names [None], and the style of its region applies: a percentage
        // that any region's style gives may be above the cell.
        let regions = el.get("AppliedTableStyle").and_then(|id| self.styles.get(id)).map(|s| &s.regions);
        let regions: Vec<&StyleLevel> = regions.into_iter().flatten().flatten().filter_map(|id| self.styles.get(id)).collect();
        let region = |i: usize| {
            let percent = regions.iter().find_map(|s| s.level.seen.get(i)?.spec.tint);
            Seen { spec: Paint { color: None, tint: percent }, ..Default::default() }
        };
        let in_regions: Vec<Seen> = (0..self.slots.cell.len()).map(region).collect();
        for node in &mut el.children {
            let Node::El(e) = node else { continue };
            if e.local() == "Cell" {
                let own = e.get("AppliedCellStyle").is_some_and(|id| id != NO_CELL_STYLE_ID);
                let above = if own { self.applied(e, "AppliedCellStyle") } else { &in_regions };
                self.element(e, &self.slots.cell, above);
                self.part(e);
            }
        }
    }
}

fn write(el: &mut El, slots: &[Slot], set: &[Paint], written: &[Paint]) {
    for ((slot, from), to) in slots.iter().zip(set).zip(written) {
        slot.write(el, from, to);
    }
}

/// Whether a character range holds text or an object, not only its properties and a paragraph's end.
fn has_text(el: &El) -> bool {
    el.elements().any(|e| match e.local() {
        "Properties" | "Br" => false,
        "Content" => !e.children.is_empty(),
        "Change" => has_text(e),
        _ => true,
    })
}
