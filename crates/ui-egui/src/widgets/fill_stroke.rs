//! The Fill and Stroke boxes, one component for the toolbox and the Swatches, Color and Gradient panels, and the Gradient
//! Fill box, the gradient form of the box in front. The boxes show the paint of what colour edits apply to and drag it as a [`ColorDrag`].

use std::sync::Arc;

use craft_behavior::{Buttons, Cursor, CursorIcon, CursorPriority, Metrics, Mixed, PointerButton, PressPhase, Sense};
use craft_color_ui::ui::{GradientPreview, Paint, PairWell, SwatchPair, SwatchPairOutput, Well, well_side};
use craft_theme::{Srgba, WellShape};
use craft_ui_widgets::contract::{
    Bind, Common, Component, Cx, DragPreview, MeasureCx, NoValue, Outcome, PaintUi, Pointer as _, Props as _, Role, Show as _,
};
use craft_ui_widgets::primitives::MixedMark;
use craft_ui_widgets::runtime::env::{Env, Label};
use craft_ui_widgets::runtime::{cursor, drag, pointer};
use craft_ui_widgets::style::{ComponentStyle, FocusLook, StyleCx};
use designcraft_color::swatch::{NONE, resolve_gradient};
use designcraft_color::{Gradient, GradientKind};
use designcraft_doc::{Document, Fill, Item, Story};
use egui::{Color32, Rect, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use super::color_drag::{ColorDrag, active_document, shown_angle};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;
use crate::panels;

/// Why the Stroke box is unavailable while a placed image is selected inside its frame.
pub const IMAGE_TAKES_NO_STROKE: &str = "A placed image takes no stroke. Select the frame to stroke it.";

/// What one box shows: a swatch at a tint, a gradient at an angle.
#[derive(Clone, Debug, PartialEq)]
pub struct WellPaint {
    pub swatch: String,
    pub tint: f32,
    /// The angle a gradient swatch is shown at.
    pub angle: Option<f64>,
}

impl WellPaint {
    fn of(fill: &Fill) -> Self {
        WellPaint { swatch: fill.swatch.clone(), tint: fill.tint, angle: shown_angle(fill) }
    }

    fn plain(swatch: &str, tint: f32) -> Self {
        WellPaint { swatch: swatch.to_owned(), tint, angle: None }
    }

    fn drag(&self, key: DocKey, doc: &Document) -> ColorDrag {
        ColorDrag::of(key, doc, &self.swatch, self.tint, self.angle)
    }

    /// The box's face; a colour is shown at its tint.
    fn face(&self, doc: &Document) -> Paint {
        if self.swatch == NONE {
            return Paint::None;
        }
        let srgba = |c: designcraft_color::Color, alpha: f32| {
            let [r, g, b] = c.to_rgb();
            Srgba::new(r, g, b, alpha)
        };
        if let Some(g) = resolve_gradient(&doc.swatches, &self.swatch) {
            let g = doc.blended_gradient(g);
            // Sampled, so a midpoint off the middle shows.
            const STEPS: u8 = 16;
            let at = |i: u8| f32::from(i) / f32::from(STEPS);
            return Paint::Gradient(GradientPreview::new(
                (0..=STEPS)
                    .map(|i| {
                        let (c, alpha) = g.sample(at(i));
                        (at(i), srgba(c, alpha))
                    })
                    .collect(),
            ));
        }
        Paint::Solid(doc.resolve_color(&self.swatch, self.tint).map_or(Srgba::new(0.0, 0.0, 0.0, 0.0), |c| srgba(c, 1.0)))
    }
}

/// What the Fill and Stroke boxes show for the selection: `Mixed` where the selected objects, cells or characters
/// differ in swatch or tint.
#[derive(Clone, Debug, PartialEq)]
pub struct Wells {
    pub fill: Mixed<WellPaint>,
    pub stroke: Mixed<WellPaint>,
    /// The selection is placed images inside their frames, which take no stroke.
    pub image: bool,
}

/// The one paint of `paints`, or `Mixed`; `None` with no paints. Angles that differ are not a mixed paint.
fn one(mut paints: impl Iterator<Item = WellPaint>) -> Option<Mixed<WellPaint>> {
    let first = paints.next()?;
    let same = paints.all(|p| p.swatch == first.swatch && p.tint == first.tint);
    Some(if same { Mixed::Same(first) } else { Mixed::Mixed })
}

impl Wells {
    /// The paint of what colour edits apply to; with nothing selected, that of new shapes.
    pub fn of(app: &mut DesignApp) -> Self {
        let mut wells = match Self::of_objects(app).or_else(|| Self::of_text(app)) {
            Some(wells) => wells,
            None => {
                let (fill, fill_tint, stroke, stroke_tint) =
                    panels::color_target_or_defaults(app).unwrap_or_else(|| (NONE.into(), 1.0, NONE.into(), 1.0));
                // Cells whose values differ read as a tint that is not a number.
                let paint = |swatch: &str, tint: f32| if tint.is_nan() { Mixed::Mixed } else { Mixed::Same(WellPaint::plain(swatch, tint)) };
                Wells { fill: paint(&fill, fill_tint), stroke: paint(&stroke, stroke_tint), image: false }
            }
        };
        if panels::colors_affect_cells(app)
            && let Mixed::Same(fill) = &mut wells.fill
        {
            fill.angle = first_cell_angle(app);
        }
        wells
    }

    /// The selected objects' paints; `None` while colour edits go to text or cells, or no object is selected.
    fn of_objects(app: &DesignApp) -> Option<Self> {
        if panels::colors_affect_cells(app) || panels::colors_affect_text(app) {
            return None;
        }
        let st = app.session.active()?;
        let sel = &st.selection;
        if sel.items.is_empty() && sel.anchored.is_none() {
            return None;
        }
        kept(app, "objects", (sel.items.clone(), sel.content, sel.anchored), || {
            let anchored = sel.anchored.and_then(|a| a.object(&st.doc)).map(|o| &o.item);
            let items: Vec<&Item> = sel.items.iter().filter_map(|id| st.doc.item(*id)).chain(anchored).collect();
            let graphic = |it: &Item| it.graphic().filter(|_| sel.content).map(|g| WellPaint::of(&g.fill));
            let fill = one(items.iter().map(|it| graphic(it).unwrap_or_else(|| WellPaint::of(&it.fill))))?;
            let stroke = |it: &Item| graphic(it).map_or_else(|| WellPaint::of(&it.stroke.as_fill()), |_| WellPaint::plain(NONE, 1.0));
            Some(Wells { fill, stroke: one(items.iter().map(|it| stroke(it)))?, image: panels::image_inside_frame(app) })
        })
    }

    /// The paints of the text that colour edits go to, each run at its resolved format: the selected characters or
    /// cells, or the whole stories of the selected text frames. `None` at a caret and with no text there.
    fn of_text(app: &DesignApp) -> Option<Self> {
        if !panels::colors_affect_text(app) {
            return None;
        }
        let st = app.session.active()?;
        let ranges = designcraft_engine::cmd::text::format_ranges(&app.session);
        if ranges.iter().all(|(_, _, range)| range.is_empty()) {
            return None;
        }
        kept(app, "text", ranges.clone(), || {
            let (mut fill, mut stroke) = (None, None);
            for (story, cell, range) in &ranges {
                if let Some(story) = st.doc.text_story(*story, *cell) {
                    text_paints(&st.doc, story, range, &mut fill, &mut stroke);
                }
            }
            Some(Wells { fill: fill?, stroke: stroke?, image: false })
        })
    }

    /// The paint of the stroke, or of the fill.
    pub fn slot(&self, stroke: bool) -> Option<&WellPaint> {
        if stroke { self.stroke.same() } else { self.fill.same() }
    }
}

/// The boxes of what `of` names (`kind` keeps objects and text apart), from `read` or from the last time it was asked.
/// Every host asks in every frame, and a selection or a story can be long: the answer is kept until the document or `of`
/// changes.
fn kept<K: PartialEq + Send + Sync + 'static>(app: &DesignApp, kind: &'static str, of: K, read: impl FnOnce() -> Option<Wells>) -> Option<Wells> {
    type Revision = (u64, u64, u64);
    let st = app.session.active()?;
    let revision: Revision = (st.uid, st.identity_epoch, st.revision);
    let key = egui::Id::unique(("fill stroke paints", kind));
    let last = app.egui_ctx.as_ref().and_then(|ctx| ctx.data(|d| d.get_temp::<Arc<(Revision, K, Wells)>>(key)));
    if let Some(last) = last.filter(|last| last.0 == revision && last.1 == of) {
        return Some(last.2.clone());
    }
    let wells = read()?;
    if let Some(ctx) = &app.egui_ctx {
        ctx.data_mut(|d| d.insert_temp(key, Arc::new((revision, of, wells.clone()))));
    }
    Some(wells)
}

/// Adds a run's paint to what the runs before it show: `Mixed` once two differ.
fn join(shown: &mut Option<Mixed<WellPaint>>, swatch: &str, tint: f32) {
    match shown {
        None => *shown = Some(Mixed::Same(WellPaint::plain(swatch, tint))),
        Some(Mixed::Same(p)) if p.swatch != swatch || p.tint != tint => *shown = Some(Mixed::Mixed),
        Some(_) => {}
    }
}

/// Adds the paints of the characters `range` of `story` to `fill` and `stroke`.
fn text_paints(
    doc: &Document,
    story: &Story,
    range: &std::ops::Range<usize>,
    fill: &mut Option<Mixed<WellPaint>>,
    stroke: &mut Option<Mixed<WellPaint>>,
) {
    let mut runs = story.runs().filter(|(r, _)| !r.is_empty()).peekable();
    for (i, para) in story.paras_touching(range.clone()) {
        let (from, to) = (para.start.max(range.start), para.end.min(range.end));
        let Some(format) = story.paras.get(i).filter(|_| from < to) else { continue };
        let (_, base) = doc.styles.resolve_para(format);
        while let Some((run, chars)) = runs.peek() {
            if run.start >= to {
                break;
            }
            let end = run.end;
            if end > from {
                let c = doc.styles.resolve_char(&base, chars);
                join(fill, &c.fill, c.fill_tint);
                join(stroke, &c.stroke, c.stroke_tint);
            }
            // A run reaching into the next paragraph is resolved against that one too.
            if end > to {
                break;
            }
            runs.next();
        }
        if matches!((&fill, &stroke), (Some(Mixed::Mixed), Some(Mixed::Mixed))) {
            return;
        }
    }
}

fn first_cell_angle(app: &DesignApp) -> Option<f64> {
    let st = app.session.active()?;
    let cells = st.selection.cells?;
    let table = st.doc.story(cells.story)?.find_table(cells.table)?;
    let &(row, col) = table.selected_owners(cells.range).first()?;
    table.cell(row, col)?.gradient_angle
}

/// What the user did on the boxes, for [`ProxyAction::run`] once the row that shows them is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct ProxyAction {
    /// The box brought to the front: whether it is the stroke's.
    pub front: Option<bool>,
    /// The box double-clicked: whether it is the stroke's.
    pub pick: Option<bool>,
    pub swap: bool,
    pub defaults: bool,
}

impl ProxyAction {
    /// Carries the action out. The box in front is the app's one `stroke_front`, so every host shows the change.
    pub fn run(self, app: &mut DesignApp) {
        if self.defaults {
            let _ = app.run("color.defaultFillStroke", json!({}));
        }
        if self.swap {
            let _ = app.run("color.swapFillStroke", json!({}));
        }
        if let Some(stroke) = self.front {
            app.ui.stroke_front = stroke;
        }
        if let Some(stroke) = self.pick {
            open_picker(app, stroke);
        }
    }
}

/// The Fill and Stroke boxes. `FillStrokeProxy::new(app, id).show(ui)`, then [`ProxyAction::run`].
#[derive(Clone)]
pub struct FillStrokeProxy {
    id: egui::Id,
    doc: Option<Arc<Document>>,
    key: Option<DocKey>,
    wells: Wells,
    stroke_front: bool,
    lang: String,
    toolbox: bool,
    /// The colour the box in front shows in place of its own.
    preview: Option<designcraft_color::Color>,
}

impl FillStrokeProxy {
    pub fn new(app: &mut DesignApp, id: egui::Id) -> Self {
        FillStrokeProxy {
            id,
            wells: Wells::of(app),
            doc: app.session.active().map(|st| st.doc.clone()),
            key: active_document(app),
            stroke_front: app.ui.stroke_front,
            lang: app.ui.language.clone(),
            toolbox: false,
            preview: None,
        }
    }

    /// The box in front shows `color`, an edit still in progress. A drag of the box carries what the document holds.
    #[must_use]
    pub fn preview(mut self, color: Option<designcraft_color::Color>) -> Self {
        self.preview = color;
        self
    }

    /// The toolbox's form: the Default and Swap buttons over the boxes, and the boxes' tooltips name the X key.
    #[must_use]
    pub fn toolbox(mut self) -> Self {
        self.toolbox = true;
        self
    }

    pub fn wells(&self) -> &Wells {
        &self.wells
    }

    /// "Fill, Brand Red, 100 percent, in front. Stroke, None, 100 percent."
    fn description(&self) -> String {
        let well = |stroke: bool, name: &str| {
            let mut text = tr(&self.lang, name).to_owned();
            match self.wells.slot(stroke) {
                Some(p) => {
                    let paint = tr(&self.lang, "{swatch}, {tint} percent");
                    let tint = format!("{:.0}", p.tint * 100.0);
                    text = format!("{text}, {}", paint.replace("{tint}", &tint).replace("{swatch}", &crate::rtl::isolate(&p.swatch)));
                }
                None => text = format!("{text}, {}", tr(&self.lang, "Mixed")),
            }
            if stroke == self.stroke_front {
                text = format!("{text}, {}", tr(&self.lang, "in front"));
            }
            text
        };
        format!("{}. {}.", well(false, "Fill"), well(true, "Stroke"))
    }

    pub fn show(&self, ui: &mut Ui) -> ProxyAction {
        let out = self.pair(ui);
        if self.wells.image {
            dim_stroke(ui, out.response.rect, self.stroke_front);
        }
        ProxyAction {
            front: out.activated.then_some(out.active == Well::Secondary),
            pick: out.double_clicked.map(|well| well == Well::Secondary),
            swap: out.swap,
            defaults: out.defaults,
        }
    }

    fn pair(&self, ui: &mut Ui) -> SwatchPairOutput<ColorDrag> {
        let t = |s: &str| tr(&self.lang, s).to_owned();
        let (fill_name, stroke_name) = if self.toolbox { ("Fill (X)", "Stroke (X)") } else { ("Fill", "Stroke") };
        // The stroke of an image is none: its box shows the slash, dimmed, and its name and tooltip say why.
        let stroke_name = if self.wells.image { format!("{}. {}", t(stroke_name), t(IMAGE_TAKES_NO_STROKE)) } else { t(stroke_name) };
        let face = |well: &Mixed<WellPaint>| match (well.same(), self.doc.as_deref()) {
            (Some(paint), Some(doc)) => Mixed::Same(paint.face(doc)),
            (Some(_), None) => Mixed::Same(Paint::None),
            (None, _) => Mixed::Mixed,
        };
        let shown = |stroke: bool, well: &Mixed<WellPaint>| match self.preview.filter(|_| stroke == self.stroke_front) {
            Some(color) => {
                let [r, g, b] = color.to_rgb();
                Mixed::Same(Paint::Solid(Srgba::rgb(r, g, b)))
            }
            None => face(well),
        };
        let drag = |well: &Mixed<WellPaint>| Some(well.same()?.drag(self.key?, self.doc.as_deref()?));
        let drags = [drag(&self.wells.fill), drag(&self.wells.stroke).filter(|_| !self.wells.image)];
        let fixed = drags.each_ref().map(Option::is_none);
        let boxes = [
            PairWell::paint(t(fill_name), shown(false, &self.wells.fill)).mixed_mark(MixedMark::Question),
            PairWell::paint(stroke_name, shown(true, &self.wells.stroke)).mixed_mark(MixedMark::Question).ring(true),
        ];
        let active = if self.stroke_front { Well::Secondary } else { Well::Primary };
        let mut pair = SwatchPair::new(t("Fill and Stroke"), boxes, Bind::given(active))
            .drags(drags)
            .id(self.id)
            .description(self.description())
            .popover(false);
        if self.toolbox {
            pair = pair.default_button(t("Default Fill and Stroke (D)")).swap_button(t("Swap Fill and Stroke (Shift+X)"));
        }
        let out = pair.show(ui);
        // Only the boxes are numbered parts of the pair: the Default and Swap buttons have no index.
        if let Some(held) = pointer::held_press_in(ui.ctx(), out.response.id)
            && held.part.and_then(|part| part.index).is_some_and(|i| fixed.get(i as usize) == Some(&true))
            && drag::active::<ColorDrag>(ui.ctx()).is_none()
        {
            refuse_drag(ui.ctx(), held.origin);
        }
        out
    }
}

/// Shows the not-allowed cursor while the primary button, pressed at `from` on a box that has nothing to drag, is held
/// past the distance that starts a drag: the cursor a colour drag shows where nothing takes it. Under that distance the
/// press is still a click, so the cursor stays as it is.
fn refuse_drag(ctx: &egui::Context, from: egui::Pos2) {
    let now = pointer::frame(ctx);
    if now.buttons.contains(Buttons::PRIMARY) && now.pos.is_some_and(|at| at.distance(from) > now.slop) {
        cursor::request(ctx, Cursor::System(CursorIcon::NotAllowed), CursorPriority::Drag);
    }
}

/// Where the Stroke box of the pair shown in `pair` is, and where the Fill box is. A [`SwatchPair`] doesn't report it, so
/// they are placed from the sizes the pair is laid out with: two squares a step apart, each with an outline, shrunk to a
/// narrower room, at the pair's bottom.
fn boxes(ui: &Ui, pair: Rect) -> Option<(Rect, Rect)> {
    let env = Env::of(ui);
    let (well, step, edge) = (well_side(&env.tokens), env.tokens.size.icon.sm, env.tokens.stroke.thin);
    let width = pair.width().min(well + step + 2.0 * edge);
    let scale = (width - 2.0 * edge) / (well + step);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let (side, step) = (Vec2::splat(well * scale), step * scale);
    let rtl = env.direction.is_rtl();
    let left = if rtl { pair.right() - width + edge } else { pair.left() + edge + step };
    let stroke = Rect::from_min_size(egui::pos2(left, pair.bottom() - edge - side.y), side);
    Some((stroke, stroke.translate(egui::vec2(if rtl { step } else { -step }, -step))))
}

/// Dims the Stroke box of the pair shown in `pair`, which has no such look of its own: a veil in the panel's colour over
/// the part of the box that shows.
fn dim_stroke(ui: &Ui, pair: Rect, stroke_front: bool) {
    /// How much of the box the veil hides, of 255.
    const VEIL: u8 = 150;
    let Some((stroke, fill)) = boxes(ui, pair) else { return };
    let env = Env::of(ui);
    let edge = env.tokens.stroke.thin;
    let panel = crate::theme::Tokens::get(ui.ctx()).panel;
    let veil = Color32::from_rgba_unmultiplied(panel.r(), panel.g(), panel.b(), VEIL);
    let radius = if env.tokens.shape.wells == WellShape::Round { stroke.width() / 2.0 } else { 0.0 };
    let paint = |clip: Rect| ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).rect_filled(stroke.expand(edge), radius, veil);
    if stroke_front {
        paint(Rect::EVERYTHING);
        return;
    }
    // The Fill box in front, with the gap round it: the veil keeps to what is past its sides.
    let fill = fill.expand(env.tokens.space.gap.tight);
    let below = Rect::everything_below(fill.bottom());
    let beside = if fill.center().x > stroke.center().x { Rect::everything_left_of(fill.left()) } else { Rect::everything_right_of(fill.right()) };
    paint(below);
    paint(beside.intersect(Rect::everything_above(fill.bottom())));
}

/// The Color Picker for the fill or the stroke of what colour edits apply to. An image inside its frame has no stroke to
/// pick, and a stroke with no edge chosen in the Stroke panel has nothing to edit; the status line says so.
pub fn open_picker(app: &mut DesignApp, stroke: bool) {
    let wells = Wells::of(app);
    if stroke && wells.image {
        let text = tr(&app.ui.language, IMAGE_TAKES_NO_STROKE).to_owned();
        app.status_announced(text);
        return;
    }
    let color = app.session.active().and_then(|st| st.doc.resolve_color(&wells.slot(stroke)?.swatch, 1.0));
    let mut fields = panels::swatches::picker_fields(color, stroke);
    fields["text"] = json!(panels::colors_affect_text(app));
    if panels::colors_affect_cells(app) {
        fields["cells"] = json!(true);
        fields["edges"] = panels::cell_stroke_edges(app);
        if stroke && panels::chosen_cell_stroke_edges(app).is_err() {
            return;
        }
    }
    app.ui.dialog = Some(crate::dialogs::Dialog::new("colorPicker", fields));
}

/// The Gradient Fill box: the gradient of the box in front, white to black while that is not a gradient. A click, Enter
/// or Space reports [`GradientFillOutput::apply`], for the host to give the target the gradient shown; a drag carries
/// the front box's gradient. `GradientFillBox::of(app).id_salt(..).show(ui)`.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub struct GradientFillBox {
    #[common]
    common: Common,
    gradient: Gradient,
    drag: Option<ColorDrag>,
    apply: bool,
}

impl GradientFillBox {
    /// A box named `label` that shows `gradient` and drags `drag`.
    pub fn new(label: impl Into<Label>, gradient: Gradient, drag: Option<ColorDrag>) -> Self {
        GradientFillBox { common: Common::new(), gradient, drag, apply: false }.label(label)
    }

    /// The box for the fill or stroke in front.
    pub fn of(app: &mut DesignApp) -> Self {
        let wells = Wells::of(app);
        let (key, doc) = (active_document(app), app.session.active().map(|st| st.doc.clone()));
        let shown = wells.slot(app.ui.stroke_front).zip(doc.as_deref()).and_then(|(paint, doc)| {
            let gradient = doc.blended_gradient(resolve_gradient(&doc.swatches, &paint.swatch)?).into_owned();
            Some((gradient, paint.drag(key?, doc), doc.swatch(&paint.swatch).is_some_and(|w| !w.hidden).then(|| paint.swatch.clone())))
        });
        let label = tr(&app.ui.language, "Gradient Fill").to_owned();
        match shown {
            Some((gradient, drag, name)) => {
                let shown = GradientFillBox::new(label.clone(), gradient, Some(drag)).tooltip(label);
                match name {
                    Some(name) => shown.description(name),
                    None => shown,
                }
            }
            None => {
                let gradient = doc.map(|doc| doc.default_gradient()).unwrap_or_default();
                GradientFillBox::new(label.clone(), gradient, None).tooltip(label)
            }
        }
    }
}

/// The look of the box: the gradient is its painting; it has a focus ring.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientFillStyle {
    focus: FocusLook,
}

impl ComponentStyle for GradientFillStyle {
    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

#[derive(Debug)]
pub struct GradientFillOutput {
    response: egui::Response,
    /// The gradient shown is to be applied to the fill or stroke in front.
    pub apply: bool,
}

impl Outcome for GradientFillOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// The box's side in points, that of the Gradient panel's rows.
const GRADIENT_BOX: f32 = 24.0;

impl Component for GradientFillBox {
    const ROLE: Role = Role::BUTTON;
    const OVERLAYS: bool = false;
    type Style = GradientFillStyle;
    type Output = GradientFillOutput;

    fn style(cx: &StyleCx<'_>, _: GradientFillBoxStyleKey) -> GradientFillStyle {
        GradientFillStyle { focus: cx.focus_look() }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::splat(GRADIENT_BOX)
    }

    fn sense(&self) -> Sense {
        if self.drag.is_some() { Sense::CLICK | Sense::FOCUS | Sense::DRAG } else { Sense::CLICK | Sense::FOCUS }
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        if let (PressPhase::DragStart { start, .. }, Some(drag)) = (cx.press().phase, &self.drag)
            && start.button == PointerButton::Primary
        {
            cx.start_drag(drag.clone(), DragPreview::None);
        }
        if let (PressPhase::Held { start, .. }, None) = (cx.press().phase, &self.drag) {
            refuse_drag(&cx.ctx, start.origin);
        }
        if cx.activation().is_some() {
            self.apply = true;
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        let edge = crate::theme::Tokens::get(content.painter.ctx()).field_border;
        paint_gradient(&content.painter, cx.rect.shrink(1.0), &self.gradient, edge);
    }

    fn finish(self, cx: Cx<'_, Self>) -> GradientFillOutput {
        GradientFillOutput { response: cx.response.clone(), apply: self.apply }
    }
}

/// A gradient in a square: linear across, or radial from the centre.
pub fn paint_gradient(p: &egui::Painter, r: Rect, g: &Gradient, border: Color32) {
    let color32 = |(c, alpha): (designcraft_color::Color, f32)| {
        let [r, g, b] = c.to_rgb();
        Color32::from_rgba_unmultiplied((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, (alpha * 255.0) as u8)
    };
    let n = 32;
    if g.kind == GradientKind::Radial {
        // Rings from the outside in.
        for i in (0..n).rev() {
            let radius = r.width() / 2.0 * std::f32::consts::SQRT_2 * (i + 1) as f32 / n as f32;
            p.with_clip_rect(r).circle_filled(r.center(), radius, color32(g.sample((i as f32 + 0.5) / n as f32)));
        }
    } else {
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let band = Rect::from_x_y_ranges(r.left() + r.width() * a..=r.left() + r.width() * b + 0.5, r.y_range());
            p.rect_filled(band, 0.0, color32(g.sample((a + b) / 2.0)));
        }
    }
    p.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With Formatting Affects Text on, whole text frames show the paint all their text has, and `Mixed` where it
    /// differs: between frames, or inside one after a uniform start.
    #[test]
    fn the_text_of_selected_frames_is_mixed_where_it_differs() {
        const CYAN: &str = "C=100 M=0 Y=0 K=0";
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let frames = [72, 300].map(|y| {
            let rect = [72, y, 400, y + 150];
            app.run("frame.create", json!({"rect": rect, "content": "text", "text": "First line\nSecond line"})).unwrap()
        });
        let ids = [&frames[0]["id"], &frames[1]["id"]];
        let shown = |app: &mut DesignApp, ids: &[&serde_json::Value]| {
            app.run("selection.set", json!({"ids": ids})).unwrap();
            app.run("app.formattingAffectsText", json!({"on": true})).unwrap();
            Wells::of(app)
        };
        let uniform = shown(&mut app, &ids);
        assert!(uniform.fill.same().is_some() && uniform.stroke.same().is_some(), "{uniform:?}");

        // The second paragraph of the second frame.
        app.run("text.select", json!({"story": frames[1]["story"], "anchor": 11, "focus": 17})).unwrap();
        app.run("type.char", json!({"attrs": {"fill": CYAN}})).unwrap();
        let first = shown(&mut app, &ids[..1]);
        assert_eq!(first.fill, uniform.fill, "a frame with one paint");
        for picked in [&ids[1..], &ids[..]] {
            let wells = shown(&mut app, picked);
            assert_eq!(wells.fill, Mixed::Mixed, "{} frames", picked.len());
            assert_eq!(wells.stroke, uniform.stroke, "the stroke is the same everywhere");
        }
    }

    /// The Stroke box is dimmed where the pair draws it, the boxes side by side either way: in the toolbox's form and
    /// alone, at full size and shrunk to a narrow rail. It fails when the pair's layout and this one's part.
    #[test]
    fn the_dimmed_stroke_box_is_where_the_pair_draws_it() {
        use craft_ui::runtime::env::Direction;
        use egui_kittest::kittest::Queryable as _;
        for (lang, toolbox, width) in [("", true, 200.0), ("", false, 200.0), ("he", true, 200.0), ("", true, 24.0), ("he", false, 24.0)] {
            let what = format!("language {lang:?}, toolbox {toolbox}, {width} wide");
            let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
            app.run("file.new", json!({})).unwrap();
            app.ui.language = lang.into();
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx, "");
            app.install_framework(&ctx);
            app.raw_input_hook(&ctx, &mut egui::RawInput::default());
            let placed = std::rc::Rc::new(std::cell::Cell::new(None));
            let seen = placed.clone();
            let mut h = egui_kittest::Harness::builder().with_context(ctx).with_size(egui::vec2(300.0, 200.0)).build_ui_state(
                move |ui, app: &mut DesignApp| {
                    let room = Rect::from_min_size(ui.max_rect().min, egui::vec2(width, 150.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                        let rtl = crate::i18n::is_rtl(&app.ui.language);
                        craft_ui::runtime::env::with_env(
                            ui,
                            |env| env.direction = Some(if rtl { Direction::Rtl } else { Direction::Ltr }),
                            |ui| {
                                let mut proxy = FillStrokeProxy::new(app, egui::Id::unique("boxes"));
                                proxy.toolbox = toolbox;
                                let pair = proxy.pair(ui).response.rect;
                                seen.set(boxes(ui, pair));
                            },
                        );
                    });
                },
                app,
            );
            for _ in 0..3 {
                let mut raw = std::mem::take(h.input_mut());
                let ctx = h.ctx.clone();
                h.state_mut().raw_input_hook(&ctx, &mut raw);
                *h.input_mut() = raw;
                h.step();
            }
            let (stroke, fill) = placed.get().expect("the pair has room");
            let drawn: Vec<Rect> = h.query_all_by(|n| n.role() == egui::accesskit::Role::RadioButton).map(|n| n.rect()).collect();
            let [drawn_fill, drawn_stroke] = drawn[..] else { panic!("{what}: two boxes, not {drawn:?}") };
            for (ours, theirs) in [(fill, drawn_fill), (stroke, drawn_stroke)] {
                let off = (ours.min - theirs.min).length().max((ours.max - theirs.max).length());
                assert!(off < 1.0, "{what}: {ours:?} for {theirs:?}");
            }
        }
    }
}
