//! Gradients on text: which paint the text has, and where its gradients start and end.

use std::collections::HashMap;
use std::ops::Range;

use designcraft_color::GradientKind;
use designcraft_color::swatch::resolve_gradient;
use designcraft_compose::FrameText;
use designcraft_doc::{CharAttrs, CharProps, Document, Fill};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::format::{Target, apply_char_attrs, each_run, effective_char_format, format_targets, resolved_runs};
use crate::cmd::gradient_drag::Drag;
use crate::cmd::{bad, typed_param};
use crate::{EngineError, Result, Session};

const ID: &str = "type.gradient";
const SELECT_TEXT: &str = "select the text first";

/// Where a gradient is put on text.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    Drag(Drag),
    /// Across the frame's box, at this angle in degrees.
    Angle(f64),
    /// Across the characters themselves, at the angle it has.
    Fit,
}

/// A refusal in words for the user, without the name of the command.
fn refusal(why: &str) -> EngineError {
    EngineError::Other(why.into())
}

/// `type.gradient`: where the gradient of the selected text's fill or stroke starts and ends.
pub(super) fn text_gradient(s: &mut Session, p: &Value) -> Result<Value> {
    let drag = Drag::param(p, ID)?;
    let stroke = match typed_param(p, "target", ID, "a string", Value::as_str)? {
        None | Some("fill") => false,
        Some("stroke") => true,
        Some(t) => return Err(bad(ID, format!("unknown target {t}"))),
    };
    let reset = typed_param(p, "reset", ID, "true or false", Value::as_bool)?.unwrap_or(false);
    let place = match (drag, typed_param(p, "fit", ID, "a string", Value::as_str)?) {
        (Some(drag), None) if !reset => Some(Place::Drag(drag)),
        (None, Some("selection")) if !reset => Some(Place::Fit),
        (None, Some("frame")) => None,
        (None, None) if reset => None,
        (None, Some(fit)) => return Err(bad(ID, format!("unknown fit {fit}"))),
        _ => return Err(bad(ID, "give `from` and `to`, or `fit`")),
    };
    let texts: Vec<Target> = format_targets(s).into_iter().filter(|t| !t.range.is_empty()).collect();
    if texts.is_empty() {
        return Err(bad(ID, SELECT_TEXT));
    }
    if drag.is_some_and(|drag| drag.is_point()) {
        return Err(bad(ID, "from and to are the same point"));
    }
    let mut next = (*s.doc()?.doc).clone();
    let mut weightless = false;
    match place {
        Some(place) => weightless = place_gradients(s, &mut next, &texts, place, stroke)?,
        // An explicit "no vector", so one that a character style sets doesn't come back.
        None => apply_char_attrs(&mut next, &texts, &vector_attrs(stroke, None), &[]),
    }
    let changed = store(s, next, &texts)?;
    let mut out = json!({ "changed": changed });
    if weightless {
        out["weightless"] = json!(1);
    }
    Ok(out)
}

fn vector_attrs(stroke: bool, vector: Option<[f64; 4]>) -> CharAttrs {
    if stroke {
        CharAttrs { stroke_gradient: Some(vector), ..Default::default() }
    } else {
        CharAttrs { fill_gradient: Some(vector), ..Default::default() }
    }
}

/// The attributes that paint text in swatch `name`, at full tint.
pub(crate) fn swatch_attrs(stroke: bool, name: &str) -> CharAttrs {
    let (name, tint) = (Some(name.to_owned()), Some(1.0));
    if stroke {
        CharAttrs { stroke: name, stroke_tint: tint, ..Default::default() }
    } else {
        CharAttrs { fill: name, fill_tint: tint, ..Default::default() }
    }
}

/// The fill or stroke of `look`, as a paint in the text space of its frame.
fn paint_of(look: &CharProps, stroke: bool) -> Fill {
    let (swatch, tint, vector) =
        if stroke { (&look.stroke, look.stroke_tint, look.stroke_gradient) } else { (&look.fill, look.fill_tint, look.fill_gradient) };
    Fill { swatch: swatch.clone(), tint, gradient_vector: vector, ..Fill::none() }
}

/// Makes `next`, the document with the formats of `texts` changed, the document, unless nothing has. Whether it has.
pub(crate) fn store(s: &mut Session, next: Document, texts: &[Target]) -> Result<bool> {
    let d = &s.doc()?.doc;
    let changed = texts.iter().any(|t| {
        let (was, is) = (d.text_story(t.story, t.cell), next.text_story(t.story, t.cell));
        was.map(|story| &story.chars) != is.map(|story| &story.chars)
    });
    if changed {
        s.edit(|d, _| {
            *d = next;
            Ok(())
        })?;
    }
    Ok(changed)
}

/// Puts the gradients of `texts` in `next` at `place`, each frame's characters in the text space of the frame that shows
/// them. With a drag, characters without a gradient take the default one, as objects do; the other places leave them.
/// Whether some of the strokes changed have no weight.
pub(crate) fn place_gradients(s: &Session, next: &mut Document, texts: &[Target], place: Place, stroke: bool) -> Result<bool> {
    if let Some(cell) = texts.iter().find_map(|t| t.cell) {
        let note = cell.footnote_id().is_some();
        return Err(refusal(if note { "A gradient can't be positioned on text in footnotes." } else { "A gradient can't be positioned on text in table cells." }));
    }
    let (mut edits, mut shown, mut weightless): (Vec<(Target, CharAttrs)>, bool, bool) = (Vec::new(), false, false);
    let mut default = None;
    let mut gradients = false;
    for t in texts {
        let cs = s.cache.get(&s.doc()?.doc, t.story, None);
        for (part, frame) in by_frame(&cs.frames, t) {
            let looks = resolved_runs(next, &part)?;
            let paints: Vec<(Range<usize>, Fill, Option<GradientKind>)> = looks
                .into_iter()
                .map(|(range, look)| {
                    weightless |= stroke && look.stroke_weight <= 0.0;
                    let paint = paint_of(&look, stroke);
                    let kind = resolve_gradient(&next.swatches, &paint.swatch).map(|g| g.kind);
                    (range, paint, kind)
                })
                .collect();
            gradients |= paints.iter().any(|(_, _, kind)| kind.is_some());
            let spot = Spot::of(&s.doc()?.doc, frame, &part.range, place)?;
            let Some(spot) = spot else { continue };
            shown = true;
            let angle = paints.iter().filter(|(_, _, kind)| kind.is_some()).find_map(|(_, paint, _)| angle_of(paint));
            for (range, _, kind) in paints {
                let mut attrs = CharAttrs::default();
                let kind = match (kind, place) {
                    (Some(kind), _) => kind,
                    (None, Place::Drag(_)) => {
                        let (name, kind) = default.get_or_insert_with(|| {
                            let g = next.default_gradient();
                            (crate::cmd::style::gradient_swatch_of(next, &g), g.kind)
                        });
                        attrs = swatch_attrs(stroke, name);
                        *kind
                    }
                    (None, _) => continue,
                };
                let Some(vector) = spot.vector(kind != GradientKind::Radial, angle.unwrap_or(0.0)) else { continue };
                attrs.merge(&vector_attrs(stroke, Some(vector)));
                match edits.last_mut() {
                    Some((last, same)) if last.story == part.story && last.range.end == range.start && *same == attrs => last.range.end = range.end,
                    _ => edits.push((Target { range, ..part.clone() }, attrs)),
                }
            }
        }
    }
    if !gradients && !matches!(place, Place::Drag(_)) {
        return Err(bad(ID, format!("the range has no gradient {}", if stroke { "stroke" } else { "fill" })));
    }
    if !shown {
        return Err(refusal("None of the selected characters shows in a frame."));
    }
    for (t, attrs) in &edits {
        apply_char_attrs(next, std::slice::from_ref(t), attrs, &[]);
    }
    Ok(weightless)
}

/// The angle of the vector `paint` has, in degrees.
fn angle_of(paint: &Fill) -> Option<f64> {
    paint.gradient_vector.map(|[x0, y0, x1, y1]| (y0 - y1).atan2(x1 - x0).to_degrees())
}

/// What a gradient on characters in one frame is laid along, in the frame's text space.
enum Spot {
    /// A drag, as a linear and as a radial gradient takes it.
    Vectors { linear: [f64; 4], radial: [f64; 4] },
    /// A box, at an angle.
    Across { area: Rect, angle: f64 },
    /// The box of the characters.
    Fit(Rect),
}

impl Spot {
    /// `place` for the characters `range` that `frame` shows; none when a fit finds none of them there.
    fn of(d: &Document, frame: &FrameText, range: &Range<usize>, place: Place) -> Result<Option<Spot>> {
        let it = d.item(frame.frame).or_else(|| d.anchored_item(frame.frame)).ok_or_else(|| bad(ID, "the text has no frame"))?;
        Ok(match place {
            Place::Drag(drag) => {
                let loc = d.find(it.id).ok_or_else(|| refusal("A gradient can't be positioned on text in an anchored frame."))?;
                let xf = d.parent_xf(&loc) * d.text_xf(it);
                let vectors = drag.within(xf, true).zip(drag.within(xf, false));
                let (linear, radial) = vectors.ok_or_else(|| bad(ID, "the frame is flattened"))?;
                Some(Spot::Vectors { linear, radial })
            }
            Place::Angle(angle) => {
                let area = d.text_gradient_box(it).ok_or_else(|| bad(ID, "the frame is flattened"))?;
                Some(Spot::Across { area, angle })
            }
            Place::Fit if it.text_frame().is_some_and(|tf| tf.options.path.is_some()) => {
                return Err(refusal("A gradient can't be fitted to selected text on a path."));
            }
            Place::Fit => shown_box(frame, range).map(Spot::Fit),
        })
    }

    /// Where a gradient, `linear` or radial, starts and ends. `angle`: the one it has now. None when the place says nothing
    /// for its kind: a radial gradient has no angle.
    fn vector(&self, linear: bool, angle: f64) -> Option<[f64; 4]> {
        match self {
            Spot::Vectors { linear: along, radial } => Some(if linear { *along } else { *radial }),
            Spot::Across { area, angle } => linear.then(|| across(*area, *angle)),
            Spot::Fit(area) if linear => Some(across(*area, angle)),
            Spot::Fit(area) => {
                let c = area.center();
                Some([c.x, c.y, c.x + area.width().max(area.height()) / 2.0, c.y])
            }
        }
    }
}

/// The line at `angle` whose ends are where a linear gradient reaches the first and the last corner of `area`.
fn across(area: Rect, angle: f64) -> [f64; 4] {
    let (a, b) = Fill { gradient_angle: Some(angle), ..Fill::none() }.linear_axis(area);
    [a.x, a.y, b.x, b.y]
}

/// The box of the characters `range` that show in `ft`, in its text space: from the first to the last of them on each line,
/// as high as the line. Space at their ends doesn't count.
fn shown_box(ft: &FrameText, range: &Range<usize>) -> Option<Rect> {
    let mut all: Option<Rect> = None;
    for l in &ft.lines {
        let glyphs = l.glyphs.iter().filter(|g| {
            let end = g.byte + g.len.max(1);
            g.visible && !g.list_label && !g.rendered_char.is_whitespace() && g.byte < range.end && end > range.start
        });
        for g in glyphs {
            let (top, bottom) = match l.drop_cap.filter(|cap| g.byte < cap.end) {
                Some(cap) => (cap.rect.y0, cap.rect.y1),
                None => (l.baseline - l.ascent, l.baseline + l.descent.max(0.0)),
            };
            let glyph = Rect::new(g.x, top, g.x + g.adv.max(0.0), bottom);
            all = Some(all.map_or(glyph, |all| all.union(glyph)));
        }
    }
    all
}

/// `t` split by the frames that show it, each part with its frame. Characters past the last frame go with it: they are
/// where they belong when they flow into it.
fn by_frame<'a>(frames: &'a [FrameText], t: &Target) -> Vec<(Target, &'a FrameText)> {
    let part = |range: Range<usize>| Target { range, ..t.clone() };
    let mut parts: Vec<(Target, &FrameText)> = frames
        .iter()
        .map(|ft| (part(t.range.start.max(ft.range.start)..t.range.end.min(ft.range.end)), ft))
        .filter(|(t, _)| !t.range.is_empty())
        .collect();
    if let Some((last, _)) = parts.last_mut() {
        last.range.end = t.range.end;
    } else if let Some(last) = frames.last().filter(|ft| !t.range.is_empty() && t.range.start >= ft.range.end) {
        parts.push((t.clone(), last));
    }
    parts
}

/// The attributes of the first character colour edits on text go to, or at a caret those of the next one typed. None without text.
pub(crate) fn first_look(s: &Session) -> Result<Option<CharProps>> {
    let Some(first) = format_targets(s).into_iter().next() else { return Ok(None) };
    let d = &s.doc()?.doc;
    let missing = || designcraft_doc::DocError::NoStory(first.story);
    let story = d.text_story(first.story, first.cell).ok_or_else(missing)?;
    let (_, base) = d.styles.resolve_para(story.paras.get(story.para_at(first.range.start)).ok_or_else(missing)?);
    Ok(Some(d.styles.resolve_char(&base, &effective_char_format(s, &first)?)))
}

/// Where a linear gradient at `angle` across the box of the frame the caret is in starts and ends.
pub(crate) fn caret_vector(s: &Session, angle: f64) -> Result<[f64; 4]> {
    let st = s.doc()?;
    let t = st.selection.text.ok_or_else(|| bad(ID, SELECT_TEXT))?;
    if t.cell.is_some() {
        return Err(refusal("A gradient can't be positioned on text in table cells."));
    }
    let frame = t.frame.or_else(|| {
        let cs = s.cache.get(&st.doc, t.story, None);
        cs.frames.iter().find(|f| f.range.contains(&t.focus) || f.range.end == t.focus).or(cs.frames.last()).map(|f| f.frame)
    });
    let frame = frame.and_then(|id| st.doc.item(id).or_else(|| st.doc.anchored_item(id)));
    let area = frame.and_then(|it| st.doc.text_gradient_box(it)).ok_or_else(|| bad(ID, "the text has no frame"))?;
    Ok(across(area, angle))
}

/// The fill or stroke of the text colour edits go to, for the Gradient panel.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPaints {
    /// Of the first character, or at a caret of the next one typed.
    pub first: Fill,
    /// The swatches of all the characters, each once.
    pub swatches: Vec<String>,
    /// The text is in table cells or a footnote, where a gradient has no place of its own.
    pub in_cell: bool,
    /// Characters are selected, not only a place to type.
    pub characters: bool,
}

impl TextPaints {
    /// None when colour edits don't go to text.
    pub fn of(s: &Session, stroke: bool) -> Option<TextPaints> {
        let targets = format_targets(s);
        let first = paint_of(&first_look(s).ok()??, stroke);
        let d = &s.active()?.doc;
        let swatch = |a: &CharAttrs| if stroke { a.stroke.clone() } else { a.fill.clone() };
        let mut swatches = vec![first.swatch.clone()];
        // What a style sets is looked up once: a whole story can have thousands of runs.
        let mut styles: HashMap<&str, Option<String>> = HashMap::new();
        let mut bases: HashMap<&str, String> = HashMap::new();
        for t in &targets {
            let Some(story) = d.text_story(t.story, t.cell) else { continue };
            each_run(story, &t.range, |pi, _, run| {
                let own = swatch(&run.over).or_else(|| {
                    let of_style = || swatch(&d.styles.char_style_attrs(&run.style));
                    styles.entry(run.style.as_str()).or_insert_with(of_style).clone()
                });
                let Some(name) = own.or_else(|| {
                    let pf = story.paras.get(pi)?;
                    swatch(&pf.chars).or_else(|| {
                        let base = || paint_of(&d.styles.resolve_para_style(&pf.style).1, stroke).swatch;
                        Some(bases.entry(pf.style.as_str()).or_insert_with(base).clone())
                    })
                }) else {
                    return;
                };
                if !swatches.contains(&name) {
                    swatches.push(name);
                }
            });
        }
        Some(TextPaints {
            first,
            swatches,
            in_cell: targets.iter().any(|t| t.cell.is_some()),
            characters: targets.iter().any(|t| !t.range.is_empty()),
        })
    }
}
