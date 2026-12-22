//! Object › Fitting: the fitting commands, Frame Fitting Options and Clear Frame Fitting Options,
//! for selected frames and for a selected anchored object alike.

use std::sync::Arc;

use designcraft_doc::{AnchoredSel, AutoSize, Content, DocError, Document, Fitting, FittingOptions, Graphic, Item, ItemId, ObjectStyle};
use designcraft_geom::{Affine, PathData, Rect, shapes};
use serde_json::{Value, json};

use super::anchored::{check_unlocked, is_locked, valid_graphic_transform};
use super::content_fit::{self, Fallback, Pictures};
use super::object::fitted_text_frame;
use super::{bad, has_selection, str_param, targets};
use crate::{EngineError, Result, Session};

const FIT: &str = "object.fit";
const OPTIONS: &str = "object.fittingOptions";
const CLEAR: &str = "object.clearFittingOptions";

/// Crop amounts reach at most this far (points).
const MAX_CROP: f64 = 10_000.0;

/// The error when a frame's crop amounts leave nothing to fit its content into.
pub const NO_ROOM: &str = "Crop amounts leave no room for the content";

/// How a graphic is fitted into its frame: one of the stored fittings, or Content-Aware Fit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Plain(Fitting),
    ContentAware,
}

impl Choice {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Self::Plain(Fitting::None),
            "fillProportionally" => Self::Plain(Fitting::FillProportionally),
            "fitProportionally" => Self::Plain(Fitting::FitProportionally),
            "fitContentToFrame" => Self::Plain(Fitting::FitContentToFrame),
            "centerContent" => Self::Plain(Fitting::CenterContent),
            "contentAwareFit" => Self::ContentAware,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Plain(Fitting::None) => "none",
            Self::Plain(Fitting::FillProportionally) => "fillProportionally",
            Self::Plain(Fitting::FitProportionally) => "fitProportionally",
            Self::Plain(Fitting::FitContentToFrame) => "fitContentToFrame",
            Self::Plain(Fitting::CenterContent) => "centerContent",
            Self::ContentAware => "contentAwareFit",
        }
    }

    /// The fitting Auto-Fit applies with the options `o`.
    fn of(o: &FittingOptions) -> Self {
        if o.is_content_aware() { Self::ContentAware } else { Self::Plain(o.fitting) }
    }

    /// Makes this the fitting Auto-Fit applies with the options `o`.
    fn store(self, o: &mut FittingOptions) {
        (o.fitting, o.content_aware) = match self {
            Self::Plain(fitting) => (fitting, false),
            Self::ContentAware => (Fitting::FillProportionally, true),
        };
    }

    /// Where this fitting puts `g` in `frame`, and why Content-Aware Fit couldn't look at the
    /// picture when it couldn't.
    fn place(self, d: &Document, g: &Graphic, frame: Rect) -> (Option<Affine>, Option<Fallback>) {
        let (xf, why) = match self {
            Self::Plain(fitting) => (g.fitted(frame, fitting), None),
            Self::ContentAware => content_fit::fill(g, frame, d.assets.get(&g.asset).map(Arc::as_ref)),
        };
        (xf.filter(|xf| valid_graphic_transform(*xf)), why)
    }
}

/// The name of the fitting Auto-Fit applies with the options `o`, as `object.fittingOptions` takes it.
pub fn fitting_name(o: &FittingOptions) -> &'static str {
    Choice::of(o).name()
}

/// Why a command leaves a frame as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Skip {
    Locked,
    LayerLocked,
    NoGraphic,
    NoText,
    /// Text that Fit Frame to Content can't measure: vertical, on a path, or running on to
    /// another frame.
    OtherText,
    NoRoom,
    NoSize,
}

impl Skip {
    fn reason(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::LayerLocked => "layer locked",
            Self::NoGraphic => "no graphic",
            Self::NoText => "no text",
            Self::OtherText => "text can't be fitted",
            Self::NoRoom => "no room",
            Self::NoSize => "no size",
        }
    }

    /// The error of a call that could change nothing for this reason.
    fn failure(self) -> String {
        match self {
            Self::NoRoom => NO_ROOM.into(),
            _ => format!("Nothing to fit: {}", self.reason()),
        }
    }
}

/// A frame a command acts on.
#[derive(Clone, Copy)]
pub(super) enum Place {
    Frame(ItemId),
    Anchored(AnchoredSel),
}

/// What a command does to one frame.
pub(super) enum Change {
    Graphic(Box<Graphic>),
    Frame(PathData),
}

/// What a command does to one frame (`None`: it is as the command would leave it), or why nothing.
pub(super) type Planned = std::result::Result<Option<Change>, Skip>;

/// The `ids` or `id` of the call, else the selected anchored object, else the selected frames.
pub(super) fn places(s: &Session, p: &Value, cmd: &str) -> Result<Vec<Place>> {
    let named = ["ids", "id"].iter().any(|key| p.get(key).is_some_and(|v| !v.is_null()));
    if !named && let Some(anchor) = s.doc()?.selection.anchored {
        check_unlocked(s, anchor, cmd)?;
        return Ok(vec![Place::Anchored(anchor)]);
    }
    Ok(targets(s, p)?.into_iter().map(Place::Frame).collect())
}

/// The object at `place`, or why a fitting command can't change it.
fn object_at(d: &Document, place: Place) -> Result<(&Item, Option<Skip>)> {
    match place {
        Place::Frame(id) => {
            let it = d.item(id).ok_or(DocError::NoItem(id))?;
            let why = if it.locked {
                Some(Skip::Locked)
            } else if d.layer(it.layer).is_some_and(|l| l.locked) {
                Some(Skip::LayerLocked)
            } else {
                None
            };
            Ok((it, why))
        }
        // `places` refused a locked one.
        Place::Anchored(anchor) => Ok((&anchor.object(d).ok_or_else(no_anchored)?.item, None)),
    }
}

fn no_anchored() -> EngineError {
    EngineError::Other("the anchored object is no longer in the text".into())
}

/// What a command did.
#[derive(Default)]
pub(super) struct Outcome {
    changed: usize,
    skipped: Vec<(ItemId, Skip)>,
}

impl Outcome {
    pub(super) fn json(&self) -> Value {
        let skipped: Vec<Value> = self.skipped.iter().map(|(id, why)| json!({"id": id.0, "reason": why.reason()})).collect();
        json!({"changed": self.changed, "skipped": skipped})
    }

    /// [`Self::json`], with whether Content-Aware Fit looked at the pictures.
    fn json_with(&self, content_aware: Option<bool>, fallback: Option<Fallback>) -> Value {
        let mut out = self.json();
        if let Some(looked) = content_aware {
            out["contentAware"] = json!(looked);
        }
        if let Some(why) = fallback {
            out["reason"] = json!(why.name());
        }
        out
    }
}

/// Plans `plan` for each of `places`, then applies the plans in one edit; nothing changes (and no
/// undo step is recorded) when no frame would change. With `must_act`, a call whose frames are all
/// skipped fails with the first one's reason.
pub(super) fn change_each(
    s: &mut Session,
    places: &[Place],
    must_act: bool,
    mut plan: impl FnMut(&Document, &Item) -> Result<Planned>,
) -> Result<Outcome> {
    let mut out = Outcome::default();
    let mut unchanged = 0;
    let mut changes = Vec::new();
    let d = &s.doc()?.doc;
    for &place in places {
        let (it, locked) = object_at(d, place)?;
        let planned = match locked {
            Some(why) => Err(why),
            None => plan(d, it)?,
        };
        match planned {
            Ok(Some(change)) => changes.push((place, change)),
            Ok(None) => unchanged += 1,
            Err(why) => out.skipped.push((it.id, why)),
        }
    }
    out.changed = changes.len();
    if changes.is_empty() {
        return match out.skipped.first() {
            Some((_, why)) if must_act && unchanged == 0 => Err(EngineError::Other(why.failure())),
            _ => Ok(out),
        };
    }
    s.edit(|d, _| {
        for (place, change) in changes {
            match place {
                Place::Frame(id) => apply(d.item_mut(id).ok_or(DocError::NoItem(id))?, change),
                Place::Anchored(anchor) => apply_anchored(d, anchor, change)?,
            }
        }
        Ok(())
    })?;
    Ok(out)
}

fn apply(it: &mut Item, change: Change) {
    match (change, &mut it.content) {
        (Change::Graphic(fitted), Content::Graphic(g)) => *g = *fitted,
        (Change::Frame(path), _) => it.path = path,
        (Change::Graphic(_), _) => {}
    }
}

fn apply_anchored(d: &mut Document, anchor: AnchoredSel, change: Change) -> Result<()> {
    let story = d.text_story_mut(anchor.story, anchor.cell).ok_or_else(no_anchored)?;
    let it = &mut Arc::make_mut(story.objects.get_mut(anchor.index).ok_or_else(no_anchored)?).item;
    let resized = matches!(change, Change::Frame(_));
    apply(it, change);
    if resized {
        // Composition places the object by its top-left: keep that at the origin.
        let b = it.bounds();
        it.xf = Affine::translate((-b.x0, -b.y0)) * it.xf;
        story.rev = story.rev.wrapping_add(1);
    }
    Ok(())
}

/// The fitting commands work on a selected anchored object that can be changed, or on selected
/// frames.
pub(super) fn enabled(s: &Session) -> std::result::Result<(), String> {
    let anchored = s.active().and_then(|st| st.selection.anchored);
    if anchored.is_some_and(|anchor| matches!(is_locked(s, anchor), Ok(false))) {
        return Ok(());
    }
    has_selection(s)
}

fn ref_param(p: &Value) -> Result<Option<usize>> {
    let Some(v) = p.get("ref").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(r) = v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|&n| n <= 8) else {
        return Err(bad(FIT, "ref must be an integer from 0 to 8"));
    };
    Ok(Some(r))
}

/// The sides of the frame Fit Frame to Content moves, and the point it keeps.
#[derive(Clone, Copy)]
struct Sides {
    height: bool,
    width: bool,
    ref_pt: Option<usize>,
}

pub(super) fn fit(s: &mut Session, p: &Value) -> Result<Value> {
    let (height, width) = match str_param(p, "axis").unwrap_or("both") {
        "height" => (true, false),
        "width" => (false, true),
        "both" => (true, true),
        other => return Err(bad(FIT, format!("unknown axis `{other}`"))),
    };
    let sides = Sides { height, width, ref_pt: ref_param(p)? };
    let name = str_param(p, "mode").unwrap_or("fitProportionally");
    let places = places(s, p, FIT)?;
    if name == "fitFrameToContent" {
        let anchored = matches!(places.as_slice(), [Place::Anchored(_)]);
        return Ok(change_each(s, &places, true, |d, it| frame_to_content(d, it, sides, anchored))?.json());
    }
    let choice =
        Choice::parse(name).filter(|c| *c != Choice::Plain(Fitting::None)).ok_or_else(|| bad(FIT, format!("unknown mode `{name}`")))?;
    let mut fallback = None;
    let out = change_each(s, &places, true, |d, it| {
        let Some(g) = it.graphic() else { return Ok(Err(Skip::NoGraphic)) };
        let frame = it.inner_bounds();
        if g.fitting_area(frame).is_none() {
            return Ok(Err(Skip::NoRoom));
        }
        let (xf, why) = choice.place(d, g, frame);
        let Some(xf) = xf else { return Ok(Err(Skip::NoSize)) };
        fallback = fallback.or(why);
        Ok(Ok((xf != g.xf).then(|| Change::Graphic(Box::new(Graphic { xf, ..g.clone() })))))
    })?;
    Ok(out.json_with((choice == Choice::ContentAware).then_some(fallback.is_none()), fallback))
}

/// Fit Frame to Content: a graphic's bounds, or the text of an unthreaded horizontal text frame.
fn frame_to_content(d: &Document, it: &Item, sides: Sides, anchored: bool) -> Result<Planned> {
    let to = if let Some(g) = it.graphic() {
        let content = g.xf.transform_rect_bbox(Rect::new(0.0, 0.0, g.size.0, g.size.1));
        if !(content.is_finite() && content.width() > 0.0 && content.height() > 0.0) {
            return Ok(Err(Skip::NoSize));
        }
        let frame = it.inner_bounds();
        let (across, down) = (if sides.width { content } else { frame }, if sides.height { content } else { frame });
        Rect::new(across.x0, down.y0, across.x1, down.y1)
    } else if let Some(text) = it.text_frame() {
        if d.story(text.story).is_none_or(|story| story.text.is_empty()) {
            return Ok(Err(Skip::NoText));
        }
        // An auto-size frame already fits its text around its reference point.
        if text.options.auto_size != AutoSize::Off {
            return Ok(Ok(None));
        }
        // An anchored frame isn't on a spread, where the text is measured.
        let fitted = if anchored { None } else { fitted_text_frame(d, it.id, sides.height, sides.width, sides.ref_pt)? };
        let Some(fitted) = fitted else { return Ok(Err(Skip::OtherText)) };
        fitted
    } else {
        return Ok(Err(Skip::NoText));
    };
    let path = shapes::rectangle(to);
    Ok(Ok((path != it.path).then_some(Change::Frame(path))))
}

/// The Frame Fitting Options a call gives; the others stay as each frame has them.
#[derive(Clone, Copy, Default)]
struct Options {
    auto: Option<bool>,
    fitting: Option<Choice>,
    align: Option<u8>,
    centre: Option<bool>,
    /// Top, left, bottom, right; `None` keeps that side.
    crop: [Option<f64>; 4],
}

impl Options {
    fn parse(cmd: &str, p: &Value) -> Result<Self> {
        let flag = |key: &str| {
            let given = p.get(key).filter(|v| !v.is_null());
            given.map(|v| v.as_bool().ok_or_else(|| bad(cmd, format!("{key} must be true or false")))).transpose()
        };
        Ok(Self {
            auto: flag("autoFit")?,
            fitting: str_param(p, "fitting").map(|f| Choice::parse(f).ok_or_else(|| bad(cmd, format!("unknown fitting `{f}`")))).transpose()?,
            align: p.get("align").and_then(Value::as_u64).map(|v| v.min(8) as u8),
            centre: flag("centerInFrame")?,
            crop: crop_param(cmd, p)?,
        })
    }

    /// Whether the call only turns Auto-Fit off, which leaves the picture where the user put it.
    fn only_turns_off(&self) -> bool {
        self.auto == Some(false) && self.fitting.is_none() && self.align.is_none() && self.centre.is_none() && self.crop == [None; 4]
    }

    /// The fitting to apply now to a frame with the options `base`: the one given, else its own.
    fn fitting_for(&self, base: &FittingOptions) -> Choice {
        match (self.fitting.unwrap_or_else(|| Choice::of(base)), self.auto) {
            // Auto-Fit on without a fitting fills the frame.
            (Choice::Plain(Fitting::None), Some(true)) => Choice::Plain(Fitting::FillProportionally),
            (fitting, _) => fitting,
        }
    }

    /// `base` with these options.
    fn over(&self, cmd: &str, base: FittingOptions) -> Result<FittingOptions> {
        let mut next = base;
        next.align = self.align.unwrap_or(base.align);
        next.center_in_frame = self.centre.unwrap_or(base.center_in_frame);
        for (side, given) in next.crop.iter_mut().zip(self.crop) {
            *side = given.unwrap_or(*side);
        }
        match self.auto {
            Some(true) => self.fitting_for(&base).store(&mut next),
            Some(false) => Choice::Plain(Fitting::None).store(&mut next),
            None if self.fitting.is_some() && base.fitting != Fitting::None => self.fitting_for(&base).store(&mut next),
            None => {}
        }
        if self.centre == Some(true) && (next.is_content_aware() || self.fitting == Some(Choice::ContentAware)) {
            return Err(bad(cmd, "Center In Frame doesn't apply to Content-Aware Fit"));
        }
        next.center_in_frame &= !next.is_content_aware();
        Ok(next)
    }

    /// `g` in `frame` with these options, fitted again unless its fitting is None, and why
    /// Content-Aware Fit couldn't look at its picture.
    fn applied(&self, d: &Document, g: &Graphic, frame: Rect) -> Result<(Graphic, Option<Fallback>)> {
        let own = g.fitting_options();
        let mut next = g.clone();
        next.set_fitting_options(self.over(OPTIONS, own)?);
        if self.crop != [None; 4] && next.crop != [0.0; 4] && next.fitting_area(frame).is_none() {
            return Err(EngineError::Other(NO_ROOM.into()));
        }
        if self.only_turns_off() {
            return Ok((next, None));
        }
        let (xf, why) = self.fitting_for(&own).place(d, &next, frame);
        next.xf = xf.unwrap_or(next.xf);
        Ok((next, why))
    }
}

/// `n` for every side, or `[t, l, b, r]` with `null` for a side that stays.
fn crop_param(cmd: &str, p: &Value) -> Result<[Option<f64>; 4]> {
    let amount = |v: &Value| match v {
        Value::Null => Some(None),
        v => v.as_f64().filter(|n| n.abs() <= MAX_CROP).map(Some),
    };
    let given = match p.get("crop") {
        None => Some([None; 4]),
        Some(Value::Array(sides)) => match sides.as_slice() {
            [t, l, b, r] => amount(t).zip(amount(l)).zip(amount(b).zip(amount(r))).map(|((t, l), (b, r))| [t, l, b, r]),
            _ => None,
        },
        Some(all) => amount(all).map(|n| [n; 4]),
    };
    given.ok_or_else(|| bad(cmd, format!("crop must be n or [t, l, b, r], each from -{MAX_CROP} to {MAX_CROP}")))
}

/// Frame Fitting Options: auto-fit, fitting, align from, center in frame, crop amounts.
pub(super) fn options(s: &mut Session, p: &Value) -> Result<Value> {
    let options = Options::parse(OPTIONS, p)?;
    let places = places(s, p, OPTIONS)?;
    let (mut content_aware, mut fallback) = (None, None);
    let out = change_each(s, &places, true, |d, it| {
        let Some(g) = it.graphic() else { return Ok(Err(Skip::NoGraphic)) };
        let (next, why) = options.applied(d, g, it.inner_bounds())?;
        if next.fitting_options().is_content_aware() || options.fitting == Some(Choice::ContentAware) {
            fallback = fallback.or(why);
            content_aware = Some(fallback.is_none());
        }
        Ok(Ok((next != *g).then(|| Change::Graphic(Box::new(next)))))
    })?;
    Ok(out.json_with(content_aware, fallback))
}

/// Clear Frame Fitting Options: every option back to its default. The content stays where it is.
pub(super) fn clear(s: &mut Session, p: &Value) -> Result<Value> {
    let places = places(s, p, CLEAR)?;
    let out = change_each(s, &places, false, |_, it| {
        let Some(g) = it.graphic() else { return Ok(Err(Skip::NoGraphic)) };
        let mut cleared = g.clone();
        cleared.set_fitting_options(FittingOptions::default());
        Ok(Ok((cleared != *g).then(|| Change::Graphic(Box::new(cleared)))))
    })?;
    Ok(out.json())
}

/// The Frame Fitting Options `o` as `object.fittingOptions` takes them.
pub fn fitting_json(o: &FittingOptions) -> Value {
    json!({
        "autoFit": o.fitting != Fitting::None,
        "fitting": fitting_name(o),
        "align": o.align,
        "centerInFrame": o.center_in_frame,
        "crop": o.crop,
    })
}

/// The Frame Fitting Options and the display setting of `g`, as `document.inspect` reports them.
pub(super) fn report(g: &Graphic) -> Value {
    let options = g.fitting_options();
    let mut out = fitting_json(&options);
    out["contentAware"] = json!(options.is_content_aware());
    out["display"] = json!(g.display);
    out
}

/// `frameFitting` of an object style command: the options of `object.fittingOptions` over `base`, or null (the style
/// sets none). A fitting without `autoFit` turns Auto-Fit on, and `none` turns it off.
pub(crate) fn style_param(cmd: &str, p: &Value, base: Option<FittingOptions>) -> Result<Option<Option<FittingOptions>>> {
    const KEYS: [&str; 5] = ["autoFit", "fitting", "align", "centerInFrame", "crop"];
    let given = match p.get("frameFitting") {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(None)),
        Some(v) => v,
    };
    let keys = given.as_object().ok_or_else(|| bad(cmd, "`frameFitting` must be an object or null"))?;
    if let Some(key) = keys.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(bad(cmd, format!("frameFitting.{key} is not a Frame Fitting option ({})", KEYS.join(", "))));
    }
    let mut options = Options::parse(cmd, given)?;
    options.auto = options.auto.or(options.fitting.map(|f| f != Choice::Plain(Fitting::None)));
    options.over(cmd, base.unwrap_or_default()).map(|o| Some(Some(o)))
}

/// Gives `it` what object style `os` sets. A graphic whose Frame Fitting Options that changes is fitted again, when
/// they turn Auto-Fit on.
pub(crate) fn apply_style(os: &ObjectStyle, it: &mut Item, pictures: &Pictures) {
    let before = it.graphic().map(Graphic::fitting_options);
    os.apply_to(it);
    if it.graphic().map(Graphic::fitting_options) != before {
        pictures.refit(it);
    }
}
