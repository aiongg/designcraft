use super::swatch_list::flag;
use super::swatches::{read_color, value_name};
use super::{CharAttrs, Result, Session, Styles, Swatch, SwatchValue, Value, bad, json, str_param, typed_param};
use crate::cmd::gradient_drag::{Drag, Skipped, stroke_param};

fn gradient_json(name: &str, g: &designcraft_color::Gradient) -> Value {
    let stops: Vec<Value> = g
        .stops
        .iter()
        .map(|s| {
            let mut v = json!({"location": (s.offset as f64 * 1000.0).round() / 10.0, "color": s.color.to_hex(), "value": s.color, "opacity": (s.opacity * 100.0).round(), "midpoint": (s.midpoint * 100.0).round()});
            if let (Some(o), Some(w)) = (v.as_object_mut(), &s.swatch) {
                o.insert("swatch".into(), json!(w));
            }
            v
        })
        .collect();
    json!({"swatch": name, "kind": if g.kind == designcraft_color::GradientKind::Radial { "radial" } else { "linear" }, "stops": stops})
}

/// `swatch.gradient`: a gradient swatch's type and stops.
pub(super) fn gradient_of(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.gradient";
    let name = str_param(p, "name").ok_or_else(|| bad(ID, "missing name"))?;
    let d = &s.doc()?.doc;
    match d.swatch(name).map(|w| &w.value) {
        Some(SwatchValue::Gradient { gradient }) => Ok(gradient_json(name, gradient)),
        Some(_) => Err(bad(ID, format!("`{name}` isn't a gradient"))),
        None => Err(bad(ID, format!("no swatch named `{name}`"))),
    }
}

/// A gradient `{kind?, stops?, angle?}` of a command's params.
pub(crate) struct GradientParam<'a> {
    kind: Option<designcraft_color::GradientKind>,
    stops: Option<Vec<StopParam<'a>>>,
    /// In degrees.
    pub(crate) angle: Option<f64>,
}

/// A stop of a [`GradientParam`]; the numbers are percentages.
struct StopParam<'a> {
    given: &'a Value,
    location: Option<f64>,
    opacity: Option<f64>,
    midpoint: Option<f64>,
    color: Option<designcraft_color::Color>,
    swatch: Option<String>,
}

/// The `gradient` of `cmd`'s params.
pub(crate) fn gradient_param<'a>(p: &'a Value, cmd: &str) -> Result<Option<GradientParam<'a>>> {
    let gradient = typed_param(p, "gradient", cmd, "an object", |g| g.is_object().then_some(g))?;
    gradient.map(|g| GradientParam::read(g, cmd)).transpose()
}

impl<'a> GradientParam<'a> {
    /// Reads `p`, of `cmd`'s params. Each field is given, absent or null; one of another type is refused.
    fn read(p: &'a Value, cmd: &str) -> Result<Self> {
        let kind = match typed_param(p, "kind", cmd, "a string", Value::as_str)? {
            Some("radial") => Some(designcraft_color::GradientKind::Radial),
            Some("linear") => Some(designcraft_color::GradientKind::Linear),
            Some(k) => return Err(bad(cmd, format!("unknown kind {k}"))),
            None => None,
        };
        let stops = typed_param(p, "stops", cmd, "a list", Value::as_array)?;
        let stops = stops.map(|stops| stops.iter().map(|st| StopParam::read(st, cmd)).collect::<Result<Vec<_>>>()).transpose()?;
        Ok(Self { kind, stops, angle: typed_param(p, "angle", cmd, "a number of degrees", Value::as_f64)? })
    }

    /// Whether a stop's swatch is `from` a document it names.
    pub(super) fn names_a_document(&self) -> bool {
        self.stops.iter().flatten().any(|st| st.given.get("from").is_some_and(|from| !from.is_null()))
    }

    /// Brings the swatches that stops name `from` another document into `d`; the stops then have their
    /// names there. A stop whose swatch that document no longer has keeps the colour given with it.
    /// `brought` is the command's, shared by all its calls.
    pub(crate) fn bring(&mut self, s: &Session, d: &mut designcraft_doc::Document, cmd: &str, brought: &mut super::Brought) -> Result<()> {
        for st in self.stops.iter_mut().flatten() {
            match super::bring_swatch(s, d, st.given, cmd, brought)? {
                super::SwatchHere::Own => {}
                super::SwatchHere::Brought(name) => st.swatch = Some(name),
                super::SwatchHere::Gone if st.color.is_none() => {
                    return Err(crate::EngineError::Other(crate::cmd::paint::SWATCH_GONE.into()));
                }
                super::SwatchHere::Gone => st.swatch = None,
            }
        }
        Ok(())
    }

    /// The gradient given, on swatches of `doc`.
    pub(crate) fn made(&self, doc: &designcraft_doc::Document, cmd: &str) -> Result<designcraft_color::Gradient> {
        if self.stops.is_none() {
            return Err(bad(cmd, "a gradient needs stops"));
        }
        Ok(self.edit(doc, cmd, &[], false)?.apply(doc, None))
    }

    /// `cur` with the kind and the stops given.
    pub(super) fn edited(
        &self,
        doc: &designcraft_doc::Document,
        cmd: &str,
        cur: &designcraft_color::Gradient,
    ) -> Result<designcraft_color::Gradient> {
        Ok(self.edit(doc, cmd, &[cur], false)?.apply(doc, Some(cur)))
    }

    /// The edit of the gradients `had` to this one, on swatches of `doc`.
    fn edit(&self, doc: &designcraft_doc::Document, cmd: &str, had: &[&designcraft_color::Gradient], reverse: bool) -> Result<GradientEdit> {
        let stops = self.stops.as_ref().map(|stops| gradient_stops(doc, stops, cmd, had)).transpose()?;
        Ok(GradientEdit { kind: self.kind, stops, reverse })
    }
}

impl<'a> StopParam<'a> {
    fn read(given: &'a Value, cmd: &str) -> Result<Self> {
        let percent = |key: &str| typed_param(given, key, cmd, "a number", Value::as_f64);
        let color = given.get("color").filter(|c| !c.is_null());
        Ok(Self {
            given,
            location: percent("location")?,
            opacity: percent("opacity")?,
            midpoint: percent("midpoint")?,
            color: color.map(|c| read_color(c).map_err(|e| bad(cmd, format!("a stop has a {e}")))).transpose()?,
            swatch: typed_param(given, "swatch", cmd, "a string", Value::as_str)?.map(str::to_string),
        })
    }
}

/// The `stops` of a gradient in `cmd`'s params. A stop takes the colour of a swatch
/// ([`designcraft_color::swatch::stop_color`]) and prints in its inks, or a colour of its own. One
/// that names a swatch that's gone takes the colour given with it. `had`: the gradients being
/// edited, whose stops may stay on a swatch that a new stop can't take (`[Registration]` in an
/// older document).
fn gradient_stops(
    doc: &designcraft_doc::Document,
    stops: &[StopParam<'_>],
    cmd: &str,
    had: &[&designcraft_color::Gradient],
) -> Result<Vec<designcraft_color::GradientStop>> {
    use designcraft_color::swatch::{StopRefusal, stop_color};
    let mut v = Vec::new();
    for st in stops {
        let (color, swatch) = match (st.swatch.as_deref(), st.color) {
            (Some(name), color) => match (stop_color(&doc.swatches, name), color) {
                (Ok(c), _) => (c, Some(name.to_string())),
                (Err(StopRefusal::Missing), Some(c)) => (c, None),
                (Err(StopRefusal::Missing), None) => return Err(bad(cmd, format!("no swatch named `{name}`"))),
                (Err(why), _) => match had.iter().flat_map(|g| &g.stops).find(|s| s.swatch.as_deref() == Some(name)) {
                    Some(s) => (s.color, s.swatch.clone()),
                    None => {
                        return Err(bad(
                            cmd,
                            match why {
                                StopRefusal::Gradient => format!("`{name}` is a gradient; a stop takes a colour"),
                                StopRefusal::Special => format!("`{name}` can't be a gradient stop"),
                                _ => format!("`{name}` has no color"),
                            },
                        ));
                    }
                },
            },
            (None, Some(c)) => (c, None),
            (None, None) => return Err(bad(cmd, "a stop needs a swatch or a color")),
        };
        // Divided before it is narrowed, so a stop written out as percentages comes back unchanged.
        let share = |percent: Option<f64>, d: f64| (percent.unwrap_or(d).clamp(0.0, 100.0) / 100.0) as f32;
        let (least, most) = designcraft_color::gradient::MIDPOINT_RANGE.into_inner();
        v.push(designcraft_color::GradientStop {
            offset: share(st.location, 0.0),
            color,
            opacity: share(st.opacity, 100.0),
            midpoint: share(st.midpoint, 50.0).clamp(least, most),
            swatch,
        });
    }
    if v.len() < 2 {
        return Err(bad(cmd, "a gradient needs at least two stops"));
    }
    Ok(v)
}

/// The gradient swatch equal to `g`, else a new unnamed one.
pub(crate) fn gradient_swatch_of(d: &mut designcraft_doc::Document, g: &designcraft_color::Gradient) -> String {
    gradient_swatch(d, String::new(), None, g)
}

pub(super) fn apply_gradient(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.gradient";
    let mut given = GradientParam::read(p, ID)?;
    let (reverse, angle) = (flag(ID, p, "reverse")?, given.angle);
    let stroke = stroke_param(p, ID)?;
    let drag = Drag::param(p, ID)?;
    let cells = flag(ID, p, "cells")?;
    if cells && drag.is_some() {
        return Err(bad(ID, "a gradient vector applies to frames; use angle for cells"));
    }
    if cells && stroke {
        return Err(bad(ID, "cells have no gradient strokes; use target fill"));
    }
    let st = s.doc()?;
    let d = &st.doc;
    // Selected text, or with `text` the text of the selected frames: its characters' gradient.
    let text = flag(ID, p, "text")? || st.selection.text.is_some() || st.selection.cells.is_some();
    let text = text && !cells && !crate::cmd::paint::names_objects(p);
    // Applied to a copy first: an edit that changes nothing leaves no undo step.
    let mut next = (**d).clone();
    given.bring(s, &mut next, ID, &mut super::Brought::new())?;
    if text {
        return gradient_text(s, next, &given, reverse, stroke, drag);
    }
    if cells {
        let had = cells_gradient(&next, s.doc()?.selection.cells);
        let edit = given.edit(&next, ID, had.as_slice(), reverse)?;
        return gradient_cells(s, next, &edit, angle);
    }
    let mut targets = crate::cmd::paint::paint_targets(s, p, ID)?.gradient_objects(d)?;
    let mut skipped = Skipped::default();
    if let Some(drag) = &drag {
        (targets.objects, skipped) = drag.objects(d, &s.cache, &targets.objects, true)?;
    }
    let had: Vec<&designcraft_color::Gradient> = targets
        .objects
        .iter()
        .filter_map(|o| o.item(d))
        .filter_map(|it| designcraft_color::swatch::resolve_gradient(&d.swatches, if stroke { &it.stroke.swatch } else { &it.fill.swatch }))
        .collect();
    let edit = given.edit(&next, ID, &had, reverse)?;
    let (mut out, mut weightless) = (Value::Null, 0);
    for target in &targets.objects {
        let Some(it) = target.item(&next) else { continue };
        weightless += usize::from(stroke && it.stroke.weight <= 0.0);
        let (xf, cur_name) = (it.xf, if stroke { it.stroke.swatch.clone() } else { it.fill.swatch.clone() });
        let cur = designcraft_color::swatch::resolve_gradient(&next.swatches, &cur_name).cloned();
        let g = edit.apply(&next, cur.as_ref());
        let name = gradient_swatch(&mut next, cur_name, cur.as_ref(), &g);
        let to_spread = next.find(target.id()).map(|l| next.parent_xf(&l) * xf);
        let vector = drag.zip(to_spread).and_then(|(drag, xf)| drag.within(xf, g.kind != designcraft_color::GradientKind::Radial));
        let Some(it) = target.item_mut(&mut next) else { continue };
        // The fill's or the stroke's paint: swatch, tint, angle, vector.
        let (swatch, tint, g_angle, g_vector) = if stroke {
            (&mut it.stroke.swatch, &mut it.stroke.tint, &mut it.stroke.gradient_angle, &mut it.stroke.gradient_vector)
        } else {
            (&mut it.fill.swatch, &mut it.fill.tint, &mut it.fill.gradient_angle, &mut it.fill.gradient_vector)
        };
        *swatch = name.clone();
        *tint = 1.0;
        if let Some(a) = angle {
            *g_angle = Some(a);
            *g_vector = None;
        }
        if vector.is_some() {
            *g_vector = vector;
        }
        if out.is_null() {
            out = gradient_json(&name, &g);
        }
    }
    if targets.objects.iter().any(|o| o.item(d) != o.item(&next)) {
        s.edit(|d, _| {
            *d = next;
            Ok(())
        })?;
    }
    if weightless > 0 {
        out["weightless"] = json!(weightless);
    }
    Ok(skipped.told(targets.told(out)))
}

/// The Gradient panel's edits, applied to a fill's current gradient (or the document's default one).
struct GradientEdit {
    kind: Option<designcraft_color::GradientKind>,
    stops: Option<Vec<designcraft_color::GradientStop>>,
    reverse: bool,
}

impl GradientEdit {
    fn apply(&self, doc: &designcraft_doc::Document, cur: Option<&designcraft_color::Gradient>) -> designcraft_color::Gradient {
        let mut g = cur.cloned().unwrap_or_else(|| doc.default_gradient());
        if let Some(k) = self.kind {
            g.kind = k;
        }
        if let Some(st) = &self.stops {
            g.stops = st.clone();
            g.sort();
        }
        if self.reverse {
            g.reverse();
        }
        g
    }
}

/// The swatch for gradient `g` edited from `cur`, the gradient of swatch `cur_name`: that swatch
/// while the gradient is unchanged, else an equal gradient swatch, else a new unnamed one.
fn gradient_swatch(
    d: &mut designcraft_doc::Document,
    cur_name: String,
    cur: Option<&designcraft_color::Gradient>,
    g: &designcraft_color::Gradient,
) -> String {
    if cur == Some(g) {
        return cur_name;
    }
    if let Some(w) = d.swatches.iter().find(|w| matches!(&w.value, SwatchValue::Gradient { gradient } if gradient == g)) {
        return w.name.clone();
    }
    let name = Styles::unique_name(|n| d.swatch(n).is_some(), "Gradient");
    d.swatches.push(Swatch {
        name: name.clone(),
        value: SwatchValue::Gradient { gradient: g.clone() },
        locked: false,
        named: false,
        hidden: true,
        overprint: false,
        imported: false,
        mixed: None,
    });
    name
}

/// The gradient of the first selected cell, the one an edit of the cells starts from.
fn cells_gradient(d: &designcraft_doc::Document, cells: Option<designcraft_doc::TableSel>) -> Option<&designcraft_color::Gradient> {
    let sel = cells?;
    let t = d.story(sel.story)?.find_table(sel.table)?;
    let &(r, c) = t.selected_owners(sel.range).first()?;
    designcraft_color::swatch::resolve_gradient(&d.swatches, &t.cell(r, c)?.fill)
}

/// `object.gradient` on text: the gradient of the first character, edited, on every character, where it has its place. At a
/// caret it is for the next typing. `next`: the document with the swatches the edit names.
fn gradient_text(
    s: &mut Session,
    mut next: designcraft_doc::Document,
    given: &GradientParam<'_>,
    reverse: bool,
    stroke: bool,
    drag: Option<Drag>,
) -> Result<Value> {
    use crate::cmd::text::gradient::{Place, caret_vector, first_look, place_gradients, store, swatch_attrs};
    const ID: &str = "object.gradient";
    let look = first_look(s)?.ok_or_else(|| bad(ID, "select the text to colour"))?;
    let cur_name = if stroke { look.stroke } else { look.fill };
    let cur = designcraft_color::swatch::resolve_gradient(&next.swatches, &cur_name).cloned();
    let edit = given.edit(&next, ID, cur.iter().collect::<Vec<_>>().as_slice(), reverse)?;
    let g = edit.apply(&next, cur.as_ref());
    let name = gradient_swatch(&mut next, cur_name, cur.as_ref(), &g);
    let mut attrs = swatch_attrs(stroke, &name);
    // A radial gradient has no angle.
    let angle = given.angle.filter(|_| g.kind != designcraft_color::GradientKind::Radial);
    let selection = &s.doc()?.selection;
    let mut weightless = false;
    if selection.cells.is_none() && selection.text.is_some_and(|t| t.is_caret()) {
        if drag.is_some() {
            return Err(bad(ID, "select the text first"));
        }
        if let Some(angle) = angle {
            let vector = Some(Some(caret_vector(s, angle)?));
            if stroke { attrs.stroke_gradient = vector } else { attrs.fill_gradient = vector }
        }
        // The typing needs its swatch in the document.
        if next.swatches.len() != s.doc()?.doc.swatches.len() {
            s.edit(|d, _| {
                *d = next;
                Ok(())
            })?;
        }
        crate::cmd::text::format_chars(s, &json!(attrs))?;
    } else {
        if drag.is_some_and(|drag| drag.is_point()) {
            return Err(bad(ID, "from and to are the same point"));
        }
        let texts = crate::cmd::text::format_targets_pub(s);
        crate::cmd::text::apply_char_attrs(&mut next, &texts, &attrs, &[]);
        let characters: Vec<_> = texts.iter().filter(|t| !t.range.is_empty()).cloned().collect();
        if let Some(place) = drag.map(Place::Drag).or(angle.map(Place::Angle)).filter(|_| !characters.is_empty()) {
            weightless = place_gradients(s, &mut next, &characters, place, stroke)?;
        }
        store(s, next, &texts)?;
    }
    let mut out = gradient_json(&name, &g);
    out["text"] = json!(true);
    if weightless {
        out["weightless"] = json!(1);
    }
    Ok(out)
}

/// `object.gradient` with `cells: true`: the selected cells' fill. The first cell's gradient is the
/// one edited; every selected cell gets its swatch at full tint, and the angle when one is given.
/// `next`: the document with the swatches the edit names.
fn gradient_cells(s: &mut Session, mut next: designcraft_doc::Document, edit: &GradientEdit, angle: Option<f64>) -> Result<Value> {
    const ID: &str = "object.gradient";
    let sel = s.doc()?.selection.cells.ok_or_else(|| bad(ID, "select table cells"))?;
    let t = next.story(sel.story).and_then(|x| x.find_table(sel.table)).ok_or_else(|| bad(ID, "no table"))?;
    let owners = t.selected_owners(sel.range);
    let cur_name = owners.first().and_then(|&(r, c)| t.cell(r, c)).map(|c| c.fill.clone()).ok_or_else(|| bad(ID, "select table cells"))?;
    let cur = designcraft_color::swatch::resolve_gradient(&next.swatches, &cur_name).cloned();
    let g = edit.apply(&next, cur.as_ref());
    let unchanged = cur.as_ref() == Some(&g)
        && owners.iter().all(|&(r, c)| {
            t.cell(r, c).is_some_and(|cell| cell.fill == cur_name && cell.fill_tint == 1.0 && angle.is_none_or(|a| cell.gradient_angle == Some(a)))
        });
    let name = gradient_swatch(&mut next, cur_name, cur.as_ref(), &g);
    // Every selected cell has this gradient already: no edit, so no undo step.
    if !unchanged {
        let t = next.story_mut(sel.story).and_then(|x| x.find_table_mut(sel.table)).ok_or_else(|| bad(ID, "no table"))?;
        for (r, c) in owners {
            let Some(cell) = t.cell_mut(r, c) else { continue };
            cell.fill = name.clone();
            cell.fill_tint = 1.0;
            if angle.is_some() {
                cell.gradient_angle = angle;
            }
        }
        s.edit(|d, _| {
            *d = next;
            Ok(())
        })?;
    }
    let mut out = gradient_json(&name, &g);
    out["cells"] = json!(true);
    Ok(out)
}

pub(crate) fn apply_color(s: &mut Session, p: &Value) -> Result<Value> {
    let color = p.get("color").ok_or_else(|| bad("object.color", "missing or bad color"))?;
    let color = read_color(color).map_err(|e| bad("object.color", e))?;
    let stroke = str_param(p, "target") == Some("stroke");
    let named = crate::cmd::paint::names_objects(p);
    // Formatting Affects Container with cells selected: the cells' fill or the chosen edges' stroke.
    if !named && p.get("cells").and_then(Value::as_bool).unwrap_or(false) && s.doc()?.selection.cells.is_some() {
        return color_cells(s, p, color, stroke);
    }
    let text = !named
        && (p.get("text").and_then(Value::as_bool).unwrap_or(false) || s.doc()?.selection.text.is_some() || s.doc()?.selection.cells.is_some());
    // Nothing selected: the colour of new shapes (InDesign's document defaults).
    if !text && crate::cmd::object::nothing_targeted(s, p)? {
        return s.edit(|d, _| {
            let name = color_swatch(d, color);
            let c = &mut d.settings.new_object;
            if stroke {
                (c.stroke, c.stroke_tint) = (name.clone(), 1.0);
            } else {
                (c.fill, c.fill_tint) = (name.clone(), 1.0);
            }
            Ok(json!({"swatch": name, "newObject": true}))
        });
    }
    let texts = if text { crate::cmd::text::format_targets_pub(s) } else { vec![] };
    if text && texts.is_empty() {
        return Err(bad("object.color", "select the text to colour"));
    }
    if !text {
        // Checked before the edit: a refused colour leaves no new swatch behind.
        use crate::cmd::paint::FillPaint;
        let targets = crate::cmd::paint::paint_targets(s, p, "object.color")?;
        let d = &s.doc()?.doc;
        if stroke {
            let targets = targets.stroked(d)?;
            return s.edit(|d, _| {
                let name = color_swatch(d, color);
                for it in &targets.objects {
                    if let Some(it) = it.item_mut(d) {
                        (it.stroke.swatch, it.stroke.tint) = (name.clone(), 1.0);
                    }
                }
                Ok(targets.told(json!({"swatch": name})))
            });
        }
        let filled = targets.filled(d, FillPaint::Colour)?;
        return s.edit(|d, _| {
            let name = color_swatch(d, color);
            let mut out = filled.apply(d, |fill| (fill.swatch, fill.tint) = (name.clone(), 1.0));
            out["swatch"] = json!(name);
            Ok(out)
        });
    }
    // A caret: the colour is for the next typing (once the swatch exists).
    let caret = matches!(texts.as_slice(), [t] if t.range.is_empty());
    let r = s.edit(|d, _| {
        let name = color_swatch(d, color);
        if !caret {
            let a = if stroke {
                CharAttrs { stroke: Some(name.clone()), stroke_tint: Some(1.0), ..Default::default() }
            } else {
                CharAttrs { fill: Some(name.clone()), fill_tint: Some(1.0), ..Default::default() }
            };
            crate::cmd::text::apply_char_attrs(d, &texts, &a, &[]);
        }
        Ok(json!({"swatch": name}))
    })?;
    if caret && let Some(name) = r.get("swatch").cloned() {
        let attrs = if stroke { json!({"stroke": name, "strokeTint": 1.0}) } else { json!({"fill": name, "fillTint": 1.0}) };
        crate::cmd::text::format_chars(s, &attrs)?;
    }
    Ok(r)
}

/// `object.color` on the selected cells: the colour's swatch, then `table.setCell` with it (the fill,
/// or the stroke of the `edges` given), in the one undo step of `object.color`.
fn color_cells(s: &mut Session, p: &Value, color: designcraft_color::Color, stroke: bool) -> Result<Value> {
    // Checked first: a refused edit leaves no new swatch behind.
    if stroke {
        crate::cmd::table::check_stroke_edges(p.get("edges"), "object.color")?;
    }
    // A swatch that exists already needs no edit, so a colour the cells have makes no undo step.
    let existing = existing_color_swatch(&s.doc()?.doc, color);
    let name = match existing {
        Some(name) => name,
        None => s.edit(|d, _| Ok(color_swatch(d, color)))?,
    };
    let cell = if stroke {
        let mut st = json!({"color": name, "tint": 1.0});
        if let Some(e) = p.get("edges").filter(|e| !e.is_null()) {
            st["edges"] = e.clone();
        }
        json!({ "stroke": st })
    } else {
        json!({"fill": name, "tint": 1.0})
    };
    let set_cell = crate::cmd::find_command("table.setCell").ok_or_else(|| bad("object.color", "no table.setCell"))?;
    (set_cell.run)(s, &cell)?;
    Ok(json!({"swatch": name, "cells": true}))
}

/// A process swatch holding this colour ([`designcraft_color::swatch::same_unnamed`]), else a new unnamed
/// one (hidden from the Swatches panel until Add to Swatches): CMYK values a fraction of a percent apart would otherwise add hidden
/// "C=0 M=50 Y=100 K=0 2" twins. Lab colours that share a name get a number after it.
pub(crate) fn color_swatch(d: &mut designcraft_doc::Document, color: designcraft_color::Color) -> String {
    if let Some(n) = existing_color_swatch(d, color) {
        return n;
    }
    let shown = value_name(color);
    let name = Styles::unique_name(|n| d.swatch(n).is_some(), &shown);
    d.swatches.push(Swatch {
        name: name.clone(),
        value: SwatchValue::Color { color, color_type: designcraft_color::ColorType::Process },
        locked: false,
        named: false,
        hidden: true,
        overprint: false,
        imported: false,
        mixed: None,
    });
    name
}

/// The process swatch [`color_swatch`] reuses for this colour, if there is one.
fn existing_color_swatch(d: &designcraft_doc::Document, color: designcraft_color::Color) -> Option<String> {
    let process = |w: &&Swatch| match &w.value {
        _ if w.mixed.is_some() => None,
        SwatchValue::Color { color: c, color_type: designcraft_color::ColorType::Process } => Some(*c),
        _ => None,
    };
    d.swatches
        .iter()
        .find(|w| process(w) == Some(color))
        .or_else(|| d.swatches.iter().find(|w| process(w).is_some_and(|c| designcraft_color::swatch::same_unnamed(c, color))))
        .map(|w| w.name.clone())
}

/// The Eyedropper on a placed image: the colour the page shows under the pointer, as an unnamed
/// colour, fills the selected text (characters), or the selected objects.
pub(super) fn sample_color(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "color.sample";
    let at = crate::cmd::point_param(p, "at").ok_or_else(|| bad(ID, "missing at"))?;
    let sr = crate::cmd::spread_param(p, ID)?;
    let st = s.doc()?;
    // The objects being coloured are left out, so a selected object over the point doesn't block
    // discovery of a graphic beneath it or tint its own sample.
    let hidden = if p.get("ids").is_some() || p.get("id").is_some() || st.selection.text.is_none() {
        crate::cmd::targets(s, p).unwrap_or_default()
    } else {
        vec![]
    };
    let Some((from, color)) = sampled_color(&st.doc, &s.cache, sr, at, hidden) else {
        // No opaque image pixel there (an empty part of an image frame, a transparent pixel): the
        // Eyedropper applies the clicked object's attributes instead.
        return match p.get("matchFrom") {
            Some(from) => {
                let mut params = p.clone();
                params["from"] = from.clone();
                crate::cmd::object::match_attributes(s, &params)
            }
            None => Err(bad(ID, "no placed image under the point")),
        };
    };
    let mut params = p.clone();
    params["color"] = color.param();
    let mut result = apply_color(s, &params)?;
    result["color"] = json!(color.hex());
    result["from"] = json!(from.0);
    Ok(result)
}

/// A colour as the screen shows it (sRGB), such as one sampled off the page. Not a document's colour until it is given to
/// one, whose RGB numbers can mean other colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ScreenColor(pub(crate) [u8; 3]);

impl ScreenColor {
    pub(crate) fn hex(self) -> String {
        let [r, g, b] = self.0;
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// The active document's colour that shows as this one.
    pub(crate) fn in_document(self) -> designcraft_color::Color {
        designcraft_color::cms::active().color_shown_as(self.0.map(|v| f32::from(v) / 255.0))
    }

    /// [`ScreenColor::in_document`] as a colour parameter, in its own numbers: a hex string would do, but
    /// [`designcraft_color::Color::to_hex`] gives the numbers of the screen.
    fn param(self) -> Value {
        match self.in_document() {
            designcraft_color::Color::Rgb { r, g, b } => json!({"model": "rgb", "r": r, "g": g, "b": b}),
            other => json!(other.to_hex()),
        }
    }
}

/// The colour the page shows at `at` on spread `sr` where a placed graphic shows an opaque pixel, and the graphic's frame,
/// with objects `hidden` left out.
pub(crate) fn sampled_color(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    sr: designcraft_doc::SpreadRef,
    at: designcraft_geom::Point,
    mut hidden: Vec<designcraft_doc::ItemId>,
) -> Option<(designcraft_doc::ItemId, ScreenColor)> {
    let (from, file_color) = image_color_at(d, sr, at, &hidden)?;
    // The sampled image, and every group or frame holding it, stays: leaving it out would sample
    // the bare paper instead of the image.
    if let Some(loc) = d.find(from) {
        let mut keep = vec![from];
        keep.extend(
            (1..=loc.path.len())
                .filter_map(|n| d.item_at(&designcraft_doc::ItemLoc { spread: loc.spread, path: loc.path[..n].to_vec() }).map(|it| it.id)),
        );
        hidden.retain(|id| !keep.contains(id));
    }
    Some((from, shown_color_at(d, cache, sr, at, hidden).unwrap_or(file_color)))
}

/// One pixel an eighth of a point wide: inside a single image pixel up to 576 ppi, so the colour is
/// not averaged with its neighbours.
const SAMPLE_SCALE: f64 = 8.0;

/// The colour the page shows at `at` on spread `sr`, as the canvas draws it over the paper: the
/// file's pixel changed by what the page does to it (a swatch applied to a greyscale image, its
/// opacity and effects, text and strokes over it), without the `hidden` objects. Blacks show as
/// rich black and transparency blends in the document's blend space, as the canvas shows them by
/// default; Proof Colors and Preview mode are not followed (non-printing objects are drawn too).
/// None where nothing was drawn.
pub(crate) fn shown_color_at(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    sr: designcraft_doc::SpreadRef,
    at: designcraft_geom::Point,
    hidden: Vec<designcraft_doc::ItemId>,
) -> Option<ScreenColor> {
    let view = designcraft_geom::Affine::scale(SAMPLE_SCALE) * designcraft_geom::Affine::translate((-at.x, -at.y));
    shown_pixels(d, cache, sr, view, (1, 1), hidden).into_iter().next().flatten()
}

/// The colours the page shows in `rect` on spread `sr`, as [`shown_color_at`] sees each: a grid of `size` pixels that covers
/// `rect` exactly, with one more pixel around it on every side, by rows.
pub(crate) fn shown_region(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    sr: designcraft_doc::SpreadRef,
    rect: designcraft_geom::Rect,
    size: (u32, u32),
) -> Vec<Option<ScreenColor>> {
    use designcraft_geom::Affine;
    let scale = Affine::scale_non_uniform(f64::from(size.0) / rect.width(), f64::from(size.1) / rect.height());
    let view = Affine::translate((1.0, 1.0)) * scale * Affine::translate((-rect.x0, -rect.y0));
    shown_pixels(d, cache, sr, view, (size.0 + 2, size.1 + 2), Vec::new())
}

/// The paper of `d` as the screen shows it.
pub(crate) fn shown_paper(d: &designcraft_doc::Document) -> ScreenColor {
    let [r, g, b, _] = d.resolve_color(designcraft_color::swatch::PAPER, 1.0).unwrap_or(designcraft_color::Color::WHITE).to_rgba8(1.0);
    ScreenColor([r, g, b])
}

/// The pixels of spread `sr` drawn through `view` (spread to pixels), by rows: the picture [`shown_color_at`] describes.
fn shown_pixels(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    sr: designcraft_doc::SpreadRef,
    view: designcraft_geom::Affine,
    size: (u32, u32),
    hidden: Vec<designcraft_doc::ItemId>,
) -> Vec<Option<ScreenColor>> {
    let placed = [designcraft_render::Placed { spread: sr, xf: designcraft_geom::Affine::IDENTITY }];
    let opts = designcraft_render::RenderOptions { paper: true, hidden, rich_black: true, blend_space_view: true, ..Default::default() };
    let img = designcraft_render::Renderer::new().render(d, cache, &placed, size, view, &opts);
    // Premultiplied, over the paper (an image on the pasteboard has no page under it).
    let ScreenColor(paper) = shown_paper(d);
    let shown = |px: &[u8; 4]| match *px {
        [_, _, _, 0] => None,
        [r, g, b, a] => {
            let over = |c: u8, p: u8| (u32::from(c) + u32::from(p) * (255 - u32::from(a)) / 255).min(255) as u8;
            Some(ScreenColor([over(r, paper[0]), over(g, paper[1]), over(b, paper[2])]))
        }
    };
    img.pixels.as_chunks::<4>().0.iter().map(shown).collect()
}

enum SampleHit {
    Pixel(designcraft_doc::ItemId, ScreenColor),
    Blocked,
    Pass,
}

/// Whether `fill` paints any visible opacity at `inner` inside `bp` (matching `draw_body_fill`).
fn fill_covers(d: &designcraft_doc::Document, fill: &designcraft_doc::Fill, bp: &designcraft_geom::BezPath, inner: designcraft_geom::Point) -> bool {
    use designcraft_geom::Shape as _;
    if fill.is_none() {
        return false;
    }
    if let Some(g) = designcraft_color::swatch::resolve_gradient(&d.swatches, &fill.swatch) {
        if g.stops.is_empty() {
            return false;
        }
        let bounds = bp.bounding_box();
        let t = match g.kind {
            designcraft_color::GradientKind::Radial => {
                let (c, rx, ry) = fill.radial_ellipse(bounds);
                if !(rx.is_finite() && ry.is_finite() && ry != 0.0) {
                    return false;
                }
                let rx = rx.max(1e-3);
                ((inner.x - c.x) / rx).hypot((inner.y - c.y) / ry)
            }
            _ => {
                let (a, b) = fill.linear_axis(bounds);
                let ab = b - a;
                let len2 = ab.hypot2();
                if len2 > 1e-12 { (inner - a).dot(ab) / len2 } else { 0.0 }
            }
        };
        if !t.is_finite() {
            return false;
        }
        // Match `set_fill_paint`: interpolate linearly between `display_stops` whose stop alphas
        // have been quantized to u8 via `color_of` / `to_rgba8`.
        let stops = g.display_stops();
        let Some(&(first_o, _, first_a)) = stops.first() else {
            return false;
        };
        let q = |a: f32| if a.is_finite() { (a.clamp(0.0, 1.0) * 255.0).round() } else { 0.0 };
        let t = t.clamp(0.0, 1.0) as f32;
        let alpha = if t <= first_o {
            q(first_a)
        } else if let Some(w) = stops.windows(2).find(|w| t <= w[1].0) {
            let span = (w[1].0 - w[0].0).max(1e-6);
            let u = ((t - w[0].0) / span).clamp(0.0, 1.0);
            q(w[0].2) + (q(w[1].2) - q(w[0].2)) * u
        } else {
            stops.last().map_or(0.0, |s| q(s.2))
        };
        return alpha.round() >= 1.0;
    }
    d.resolve_color(&fill.swatch, fill.tint).is_some()
}

/// The pixel of the placed graphic (raster image, SVG or PDF) at `at` on spread `sr`, as its
/// preview draws it: the frontmost visible graphic whose frame shows that point (locked ones too,
/// as sampling changes nothing). `(frame, colour)`; `None` when a covering fill or non-graphic
/// asset blocks the point, or no opaque graphic pixel lies under it. Items in `excluded` do not
/// block graphics behind them, though a graphic in `excluded` (or inside an excluded group) can
/// still be sampled itself.
fn image_color_at(
    d: &designcraft_doc::Document,
    sr: designcraft_doc::SpreadRef,
    at: designcraft_geom::Point,
    excluded: &[designcraft_doc::ItemId],
) -> Option<(designcraft_doc::ItemId, ScreenColor)> {
    let sp = d.spread(sr)?;
    let mut items: Vec<&designcraft_doc::Item> = sp.items.iter().map(|i| &**i).collect();
    items.sort_by_key(|i| d.layer_rank(i.layer));
    for it in items.into_iter().rev().filter(|it| d.layer(it.layer).is_none_or(|l| l.visible)) {
        match sample_item(d, it, designcraft_geom::Affine::IDENTITY, at, excluded, 0) {
            SampleHit::Pixel(id, color) => return Some((id, color)),
            SampleHit::Blocked => return None,
            SampleHit::Pass => {}
        }
    }
    None
}

fn sample_item(
    d: &designcraft_doc::Document,
    it: &designcraft_doc::Item,
    outer: designcraft_geom::Affine,
    at: designcraft_geom::Point,
    excluded: &[designcraft_doc::ItemId],
    depth: usize,
) -> SampleHit {
    use designcraft_doc::Content;
    if it.hidden || it.opacity.is_nan() || it.opacity <= 0.0 || depth > 64 {
        return SampleHit::Pass;
    }
    let xf = outer * it.xf;
    let excluded_self = excluded.contains(&it.id);
    match &it.content {
        // Only the active state of a multi-state object shows.
        Content::Group { .. } => {
            let nested = it.has_nested_items();
            let inner = xf.inverse() * at;
            let bp = if nested {
                let bp = designcraft_render::stroked_path(it);
                if !designcraft_geom::hit::fill_contains(&bp, designcraft_geom::FillRule::NonZero, inner) {
                    return SampleHit::Pass;
                }
                Some(bp)
            } else {
                None
            };
            let shown: Vec<_> = it.shown_children().collect();
            for c in shown.into_iter().rev() {
                match sample_item(d, c, xf, at, excluded, depth + 1) {
                    SampleHit::Pass => {}
                    SampleHit::Pixel(id, color) => return SampleHit::Pixel(id, color),
                    // A child blocker hides earlier siblings inside this group, but an excluded
                    // group will be hidden when sampling anything behind it.
                    SampleHit::Blocked => return if excluded_self { SampleHit::Pass } else { SampleHit::Blocked },
                }
            }
            if !excluded_self
                && let Some(bp) = &bp
                && fill_covers(d, &it.fill, bp, inner)
            {
                SampleHit::Blocked
            } else {
                SampleHit::Pass
            }
        }
        Content::Graphic(g) => {
            let inner = xf.inverse() * at;
            let bp = designcraft_render::stroked_path(it);
            if !designcraft_geom::hit::fill_contains(&bp, designcraft_geom::FillRule::NonZero, inner) {
                return SampleHit::Pass;
            }
            if !d.assets.get(&g.asset).is_some_and(|a| a.is_graphic()) {
                return if excluded_self { SampleHit::Pass } else { SampleHit::Blocked };
            }
            // A clipping path hides the image outside it.
            let clipped = g.clip_region().is_some_and(|(region, even_odd)| {
                let rule = if even_odd { designcraft_geom::FillRule::EvenOdd } else { designcraft_geom::FillRule::NonZero };
                !designcraft_geom::hit::fill_contains(&region, rule, inner)
            });
            if !clipped {
                let gp = g.xf.inverse() * inner;
                if let Some([r, gr, b, _]) = designcraft_render::sample_graphic_pixel(d, it, g, xf, gp, SAMPLE_SCALE) {
                    return SampleHit::Pixel(it.id, ScreenColor([r, gr, b]));
                }
            }
            if !excluded_self && fill_covers(d, &it.fill, &bp, inner) { SampleHit::Blocked } else { SampleHit::Pass }
        }
        _ => {
            if excluded_self || it.fill.is_none() {
                return SampleHit::Pass;
            }
            let inner = xf.inverse() * at;
            let bp = designcraft_render::stroked_path(it);
            if designcraft_geom::hit::fill_contains(&bp, designcraft_geom::FillRule::NonZero, inner) && fill_covers(d, &it.fill, &bp, inner) {
                SampleHit::Blocked
            } else {
                SampleHit::Pass
            }
        }
    }
}

/// Renaming a swatch walks every text inside a story (table cells, notes): refuse the whole edit
/// for nesting deeper than 32 levels rather than leave deeper references at a removed name.
pub(crate) fn check_text_nesting(d: &designcraft_doc::Document, id: &str) -> Result<()> {
    fn within(st: &designcraft_doc::Story, depth: usize) -> bool {
        depth <= 32
            && st.tables.values().all(|t| t.cells.iter().all(|c| within(&c.text, depth + 1)))
            && st.notes.iter().chain(&st.endnotes).all(|n| within(&n.text, depth + 1))
    }
    if d.stories.values().all(|st| within(st, 0)) { Ok(()) } else { Err(bad(id, "story nesting exceeds 32 levels")) }
}
