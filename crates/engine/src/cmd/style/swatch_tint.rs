//! Tint swatches made by `swatch.create {base, tint}`, and by New Swatch and Add to Swatches from
//! the tint of the paint in front.

use std::ops::Range;

use designcraft_color::SwatchKind;
use designcraft_color::swatch::{MAX_TINT_DEPTH, tint_name};
use designcraft_doc::{CharProps, Document, Story, TableSel};

use super::swatch_list::flag;
use super::swatches::{Renames, follow_typing, free_name, is_listed, text_param};
use super::{CharAttrs, Result, Session, Styles, Swatch, SwatchValue, Value, bad, json, str_param};
use crate::cmd::paint::{FillPaint, Filled, Painted, paint_targets};
use crate::cmd::table::{check_stroke_edges, chosen_sides, recolor_sides};
use crate::cmd::text::{Target, apply_char_attrs, effective_char_format, format_chars, format_targets_pub};

/// An object tint from here on is full strength.
const FULL: f32 = 0.9995;

/// How far apart two tints may be to count as the same paint.
const SAME_TINT: f32 = 1e-4;

/// `t` as painted: within 0 to 1. A tint that is no number (from an imported file) counts as full.
fn painted(t: f32) -> f32 {
    if t.is_nan() { 1.0 } else { t.clamp(0.0, 1.0) }
}

/// The colour swatch at the end of the tints from `name` on, and the ink `name` at `tint` has of
/// it. `None` when that isn't a colour a tint can be made of, a base is missing, or the bases go
/// round in a circle. The colour may be an unnamed one.
fn tint_of<'a>(d: &'a Document, name: &str, tint: f32) -> Option<(&'a Swatch, f32)> {
    let mut w = d.swatch(name)?;
    let mut t = tint;
    for _ in 0..=MAX_TINT_DEPTH {
        match &w.value {
            SwatchValue::Tint { base, tint: own } => {
                t *= if own.is_nan() { 1.0 } else { *own };
                w = d.swatch(base)?;
            }
            SwatchValue::Color { .. } if w.mixed.is_none() && (!w.locked || w.kind() == SwatchKind::Black) => return Some((w, painted(t))),
            _ => return None,
        }
    }
    None
}

/// The param `tint`, when given.
fn tint_param(p: &Value, id: &str) -> Result<Option<f32>> {
    match p.get("tint").filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => {
            let t = v.as_f64().filter(|t| (0.0..=1.0).contains(t)).ok_or_else(|| bad(id, "tint is 0–1"))?;
            Ok(Some(t as f32))
        }
    }
}

/// Adds the tint swatch, under a numbered name when a listed swatch has `name` (default "<base> <n>%").
fn push_tint(d: &mut Document, id: &str, base: &str, tint: f32, name: Option<&str>) -> Result<(String, Renames)> {
    let name = name.map_or_else(|| tint_name(base, tint), str::to_string);
    let renames = free_name(d, id, &name)?;
    let name = Styles::unique_name(|n| d.swatch(n).is_some(), &name);
    let value = SwatchValue::Tint { base: base.to_string(), tint };
    d.swatches.push(Swatch { name: name.clone(), value, locked: false, named: true, hidden: false, overprint: false, imported: false, mixed: None });
    Ok((name, renames))
}

/// `swatch.create {base, tint}`.
pub(super) fn create(d: &mut Document, p: &Value) -> Result<(Value, Renames)> {
    const ID: &str = "swatch.create";
    if ["color", "gradient"].iter().any(|k| p.get(k).is_some_and(|v| !v.is_null())) {
        return Err(bad(ID, "give color or base"));
    }
    let base = text_param(ID, p, "base")?.ok_or_else(|| bad(ID, "a tint needs a base swatch"))?;
    let tint = tint_param(p, ID)?.ok_or_else(|| bad(ID, "tint is 0–1"))?;
    if d.swatch(base).is_some_and(|w| w.mixed.is_some()) {
        return Err(bad(ID, "a tint's base must be a colour or spot swatch"));
    }
    let (base, tint) = d
        .swatch(base)
        .filter(|w| !w.hidden)
        .and_then(|_| tint_of(d, base, tint))
        .filter(|(w, _)| !w.hidden)
        .map(|(w, t)| (w.name.clone(), t))
        .ok_or_else(|| bad(ID, format!("`{base}` isn't a color swatch")))?;
    let name = text_param(ID, p, "name")?.filter(|n| !n.is_empty());
    let (name, renames) = push_tint(d, ID, &base, tint, name)?;
    Ok((json!({"name": name, "base": base, "tint": tint}), renames))
}

/// What the selection paints with, as `object.color` finds it.
enum Place {
    Fills(Filled),
    Strokes(Vec<Painted>),
    Text(Vec<Target>),
    /// The formatting of the next typing at the caret.
    Caret,
    /// The cells' fill, or with edges (null for all) their stroke.
    Cells(TableSel, Option<Value>),
    /// The colours new shapes get.
    NewObject,
}

/// The paint in front and where it is.
struct Front {
    swatch: String,
    tint: f32,
    place: Place,
}

fn wants(p: &Value, key: &str) -> bool {
    p.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn front(s: &Session, p: &Value, id: &str, stroke: bool) -> Result<Front> {
    let st = s.doc()?;
    let d = &st.doc;
    if let Some(sel) = st.selection.cells.filter(|_| wants(p, "cells")) {
        let none = || bad(id, "select table cells");
        let t = d.story(sel.story).and_then(|x| x.find_table(sel.table)).ok_or_else(none)?;
        if stroke {
            let edges = p.get("edges").cloned().unwrap_or(Value::Null);
            let sides = chosen_sides(t, sel.range, Some(&edges), id)?;
            let e = sides.iter().find_map(|side| side.strokes.first()).ok_or_else(none)?;
            return Ok(Front { swatch: e.color.clone(), tint: e.tint, place: Place::Cells(sel, Some(edges)) });
        }
        let cell = t.selected_owners(sel.range).first().and_then(|&(r, c)| t.cell(r, c)).ok_or_else(none)?;
        return Ok(Front { swatch: cell.fill.clone(), tint: cell.fill_tint, place: Place::Cells(sel, None) });
    }
    // Only the selection counts, whatever other params the call has.
    let selection = Value::Null;
    if crate::cmd::object::nothing_targeted(s, &selection)? {
        let c = &d.settings.new_object;
        let (swatch, tint) = if stroke { (&c.stroke, c.stroke_tint) } else { (&c.fill, c.fill_tint) };
        return Ok(Front { swatch: swatch.clone(), tint, place: Place::NewObject });
    }
    if wants(p, "text") || st.selection.text.is_some() || st.selection.cells.is_some() {
        let targets = format_targets_pub(s);
        let first = targets.iter().find(|t| !t.range.is_empty()).or(targets.first()).ok_or_else(|| bad(id, "select the text to read"))?;
        let (swatch, tint) = text_paint(s, first, stroke)?;
        let caret = st.selection.cells.is_none() && st.selection.text.is_some_and(|t| t.range().is_empty());
        return Ok(Front { swatch, tint, place: if caret { Place::Caret } else { Place::Text(targets) } });
    }
    let targets = paint_targets(s, &selection, id)?;
    let gone = || bad(id, "no such item");
    if stroke {
        let objects = targets.stroked(d)?.objects;
        let it = objects.first().and_then(|o| o.item(d)).ok_or_else(gone)?;
        return Ok(Front { swatch: it.stroke.swatch.clone(), tint: it.stroke.tint, place: Place::Strokes(objects) });
    }
    let filled = targets.filled(d, FillPaint::Colour)?;
    let fill = filled.first(d).ok_or_else(gone)?;
    Ok(Front { swatch: fill.swatch.clone(), tint: fill.tint, place: Place::Fills(filled) })
}

/// The fill or stroke of resolved text.
fn char_paint(c: &CharProps, stroke: bool) -> (&str, f32) {
    if stroke { (&c.stroke, c.stroke_tint) } else { (&c.fill, c.fill_tint) }
}

/// The paint of the first character of `t`, or of the next typing at a caret.
fn text_paint(s: &Session, t: &Target, stroke: bool) -> Result<(String, f32)> {
    let d = &s.doc()?.doc;
    let story = d.text_story(t.story, t.cell).ok_or(designcraft_doc::DocError::NoStory(t.story))?;
    let para = story.paras.get(story.para_at(t.range.start)).ok_or(designcraft_doc::DocError::NoStory(t.story))?;
    let (_, base) = d.styles.resolve_para(para);
    let props = d.styles.resolve_char(&base, &effective_char_format(s, t)?);
    let (swatch, tint) = char_paint(&props, stroke);
    Ok((swatch.to_string(), tint))
}

/// The parts of `within` whose resolved formatting `hit` accepts, in order.
fn text_pieces(styles: &Styles, st: &Story, within: &Range<usize>, hit: impl Fn(&CharProps) -> bool) -> Vec<(Range<usize>, ())> {
    let runs: Vec<_> = st.runs().collect();
    let mut from = 0;
    let mut out = Vec::new();
    for (para, r) in st.paras.iter().zip(st.para_ranges()) {
        // A paragraph's return is formatted with it.
        let (start, end) = (r.start.max(within.start), (r.end + 1).min(st.text.len()).min(within.end));
        if start >= end {
            continue;
        }
        let (_, base) = styles.resolve_para(para);
        while runs.get(from).is_some_and(|(run, _)| run.end <= start) {
            from += 1;
        }
        for (run, format) in runs.iter().skip(from).take_while(|(run, _)| run.start < end) {
            let piece = run.start.max(start)..run.end.min(end);
            if !piece.is_empty() && hit(&styles.resolve_char(&base, format)) {
                out.push((piece, ()));
            }
        }
    }
    out
}

/// The swatch and tint New Swatch and Add to Swatches start from: `swatch` and `tint` as given,
/// else the paint in front.
pub(super) struct Source {
    pub(super) swatch: String,
    tint: f32,
    stroke: bool,
    front: Option<Front>,
}

impl Source {
    pub(super) fn read(s: &Session, p: &Value, id: &str) -> Result<Source> {
        let stroke = str_param(p, "target") == Some("stroke");
        let given = tint_param(p, id)?;
        flag(id, p, "text")?;
        if flag(id, p, "cells")? && stroke {
            check_stroke_edges(p.get("edges"), id)?;
        }
        let Some(name) = str_param(p, "swatch") else {
            let front = front(s, p, id, stroke)?;
            return Ok(Source { swatch: front.swatch.clone(), tint: given.unwrap_or(front.tint), stroke, front: Some(front) });
        };
        // A swatch named on its own is the swatch itself, not a paint of the selection. Named with
        // a target, it needs no target that can be read.
        let paints = ["target", "text", "cells", "tint"].iter().any(|k| p.get(k).is_some_and(|v| !v.is_null()));
        let front = if paints { front(s, p, id, stroke).ok() } else { None };
        let read = front.as_ref().filter(|f| f.swatch == name).map(|f| f.tint);
        Ok(Source { swatch: name.to_string(), tint: given.or(read).unwrap_or(1.0), stroke, front })
    }

    /// Whether nothing is selected, so the paint is that of new shapes.
    pub(super) fn is_new_object(&self) -> bool {
        matches!(&self.front, Some(Front { place: Place::NewObject, .. }))
    }

    /// Whether this paint is a colour swatch, or a tint of one, below its full strength.
    pub(super) fn makes_tint(&self, d: &Document) -> bool {
        painted(self.tint) < FULL && tint_of(d, &self.swatch, self.tint).is_some()
    }

    /// Makes the tint swatch that looks like this paint and gives it, at full tint, to every target
    /// that has the paint. `name` names an unnamed colour, which is listed first, else the tint swatch.
    pub(super) fn make_tint(mut self, s: &mut Session, id: &str, name: Option<&str>) -> Result<Value> {
        let d = &s.doc()?.doc;
        let not_color = |n: &str| bad(id, format!("`{n}` isn't a color swatch"));
        let w = d.swatch(&self.swatch).ok_or_else(|| not_color(&self.swatch))?;
        let unnamed = w.hidden && matches!(w.value, SwatchValue::Color { .. });
        if let Some(taken) = name.filter(|n| !unnamed && is_listed(d, n)) {
            return Err(bad(id, format!("a swatch named `{taken}` exists")));
        }
        let at_caret = self.front.as_ref().is_some_and(|f| matches!(f.place, Place::Caret) && self.is_paint(&f.swatch, f.tint));
        if unnamed {
            let listed = super::swatches::list_swatch(s, id, &self.swatch, name)?;
            self.swatch = str_param(&listed, "name").unwrap_or(&self.swatch).to_string();
        }
        let d = &s.doc()?.doc;
        let (base, tint) = tint_of(d, &self.swatch, self.tint).map(|(w, t)| (w.name.clone(), t)).ok_or_else(|| not_color(&self.swatch))?;
        let name = name.filter(|_| !unnamed);
        let stroke = self.stroke;
        let (name, renames) = s.edit(|d, _| {
            if let Some(b) = d.swatches.iter_mut().find(|w| w.name == base) {
                b.hidden = false;
            }
            let (name, renames) = push_tint(d, id, &base, tint, name)?;
            if let Some((_, to)) = renames.iter().find(|(from, _)| *from == self.swatch) {
                self.swatch.clone_from(to);
            }
            self.apply(d, id, &name)?;
            Ok((name, renames))
        })?;
        follow_typing(s, &renames);
        if at_caret {
            let attrs = if stroke { json!({"stroke": name, "strokeTint": 1.0}) } else { json!({"fill": name, "fillTint": 1.0}) };
            format_chars(s, &attrs)?;
        }
        Ok(json!({"name": name, "base": base, "tint": tint}))
    }

    fn is_paint(&self, swatch: &str, tint: f32) -> bool {
        swatch == self.swatch && (painted(tint) - painted(self.tint)).abs() <= SAME_TINT
    }

    /// Gives swatch `new` at full tint to each target painted with this paint; the others keep theirs.
    fn apply(mut self, d: &mut Document, id: &str, new: &str) -> Result<()> {
        let Some(front) = self.front.take() else { return Ok(()) };
        let stroke = self.stroke;
        match front.place {
            Place::Fills(filled) => {
                filled.apply(d, |fill| {
                    if self.is_paint(&fill.swatch, fill.tint) {
                        (fill.swatch, fill.tint) = (new.to_string(), 1.0);
                    }
                });
            }
            Place::Strokes(objects) => {
                for o in objects {
                    if let Some(it) = o.item_mut(d).filter(|it| self.is_paint(&it.stroke.swatch, it.stroke.tint)) {
                        (it.stroke.swatch, it.stroke.tint) = (new.to_string(), 1.0);
                    }
                }
            }
            Place::Text(targets) => self.apply_text(d, &targets, new),
            // Typing formats are the session's: `make_tint` sets them.
            Place::Caret => {}
            Place::Cells(sel, edges) => {
                let t = d.story_mut(sel.story).and_then(|x| x.find_table_mut(sel.table)).ok_or_else(|| bad(id, "no table"))?;
                if let Some(edges) = edges {
                    // A side along several neighbours can show several strokes; only one that is a single stroke is replaced.
                    let sides: Vec<_> = chosen_sides(t, sel.range, Some(&edges), id)?
                        .iter()
                        .filter(|side| side.strokes.first().is_some_and(|a| self.is_paint(&a.color, a.tint) && side.strokes.iter().all(|b| a == b)))
                        .map(|side| (side.at, side.side))
                        .collect();
                    recolor_sides(t, &sides, new);
                    return Ok(());
                }
                for (r, c) in t.selected_owners(sel.range) {
                    if let Some(cell) = t.cell_mut(r, c).filter(|cell| self.is_paint(&cell.fill, cell.fill_tint)) {
                        (cell.fill, cell.fill_tint) = (new.to_string(), 1.0);
                    }
                }
            }
            Place::NewObject => {
                let c = &mut d.settings.new_object;
                let (swatch, tint) = if stroke { (&mut c.stroke, &mut c.stroke_tint) } else { (&mut c.fill, &mut c.fill_tint) };
                if self.is_paint(swatch, *tint) {
                    (*swatch, *tint) = (new.to_string(), 1.0);
                }
            }
        }
        Ok(())
    }

    fn apply_text(&self, d: &mut Document, targets: &[Target], new: &str) {
        let attrs = if self.stroke {
            CharAttrs { stroke: Some(new.to_string()), stroke_tint: Some(1.0), ..Default::default() }
        } else {
            CharAttrs { fill: Some(new.to_string()), fill_tint: Some(1.0), ..Default::default() }
        };
        let styles = std::sync::Arc::clone(&d.styles);
        let hit = |c: &CharProps| {
            let (swatch, tint) = char_paint(c, self.stroke);
            self.is_paint(swatch, tint)
        };
        for t in targets {
            let Some(story) = d.text_story(t.story, t.cell) else { continue };
            if t.range.is_empty() {
                // An empty story: its one run is the format typing takes.
                let Some(para) = story.paras.first() else { continue };
                let (_, base) = styles.resolve_para(para);
                if hit(&styles.resolve_char(&base, story.insert_format_at(t.range.start))) {
                    apply_char_attrs(d, std::slice::from_ref(t), &attrs, &[]);
                }
                continue;
            }
            let pieces = text_pieces(&styles, story, &t.range, hit);
            if !pieces.is_empty()
                && let Some(story) = d.text_story_mut(t.story, t.cell)
            {
                story.format_pieces(&pieces, |f, ()| f.over.merge(&attrs));
            }
        }
    }
}
