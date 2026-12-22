//! Print Booklet's preview: one printer spread of the plan as a [`PrintSheet`], the pictures of its pages, and the row that
//! steps through the spreads.
//!
//! Every place comes from `file.bookletPlan`. Where a spread doesn't fit the paper, the drawing is as large as both, the paper
//! is the sheet's outline in it, the pages are cut at the paper's edge and what is beyond it is hatched.

use std::sync::Arc;

use craft_behavior::{Granularity, IconId, Metrics, MoveMods, NavMove, Sense};
use craft_print::ui::{PrintSheet, SheetContent, SheetPage};
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{
    Access, Bind, Common, Component, Cx, Focus as _, Input, MeasureCx, NoValue, Outcome, PaintUi, Politeness, Props as _, Role, Show as _,
    ShowContainer as _, Sizing, announce,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::runtime::focus::{ActivateKeys, KeepKeys, KeyUse};
use craft_ui_widgets::style::{ComponentStyle, FocusLook, StyleCx};
use craft_ui_widgets::value_drag::Slider;
use designcraft_doc::Document;
use designcraft_engine::cmd::print_drawn_document;
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};

use super::plan::{Area, Level, Plan, Planned, Spread, State, revision};
use super::{SPREAD, document, prints};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::print_dialog::preview::picture_side;
use crate::dialogs::print_dialog::textures::{PagePicture, PageTextures, Pages};
use crate::i18n::tr;
use crate::theme::Tokens;

/// The height of the drawing, in screen points.
const HEIGHT: f32 = 280.0;
/// The room around the drawing.
const INSET: f32 = 12.0;
/// How far a crop mark stands from the trim edge at least and how long it is, in screen points.
const MARK_GAP: f32 = 3.0;
const MARK_LENGTH: f32 = 8.0;
/// Between two lines of the hatch.
const HATCH: f32 = 6.0;

const NO_FIT: &str = "Part of this spread doesn't fit the paper";

fn rect([x, y, width, height]: Area) -> Rect {
    Rect::from_min_size(pos2(x as f32, y as f32), vec2(width as f32, height as f32))
}

/// A cell of the printer spread with a page, and what is drawn of it, on the sheet.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cell {
    /// The page's position in the document, from 0.
    pub(super) page: usize,
    pub(super) name: String,
    /// The whole page.
    pub(super) at: Rect,
    /// Its part that prints: cut at the fold and at the paper's edge.
    pub(super) drawn: Rect,
}

/// One printer spread as the preview shows it, in points from the sheet's top left corner.
#[derive(Clone, Debug)]
pub(super) struct View {
    pub(super) sheet: Rect,
    /// The sheet with what is beyond it.
    pub(super) canvas: Rect,
    pub(super) cells: Vec<Cell>,
    pub(super) blank: Vec<Rect>,
    trim: Rect,
    /// The bleed, as far as the margins leave it, when there is any.
    pub(super) bleed: Option<Rect>,
    margins: Rect,
    pub(super) overflow: Vec<Rect>,
    crop: bool,
    center: bool,
    registration: bool,
    information: bool,
    /// Which spread this is, in words.
    pub(super) caption: String,
    /// The name of the drawing for assistive technology.
    name: String,
}

impl View {
    /// The printer spread at `index` (from 0) of `plan`, with the pages named by `name`; `None` past the last one.
    pub(super) fn new(lang: &str, plan: &Plan, settings: &Map<String, Value>, index: usize, name: impl Fn(usize) -> String) -> Option<Self> {
        let spread = plan.spreads.get(index)?;
        let part = plan.part_of(spread)?;
        let sheet = Rect::from_min_size(Pos2::ZERO, vec2(part.sheet_size[0] as f32, part.sheet_size[1] as f32));
        let overflow: Vec<Rect> = spread.overflow.iter().copied().map(rect).filter(Rect::is_positive).collect();
        let canvas = overflow.iter().fold(sheet, |all, area| all.union(*area));
        let mut cells = Vec::new();
        let mut blank = Vec::new();
        for ((page, at), visible) in spread.cells.iter().zip(&spread.rects).zip(&spread.visible) {
            let at = rect(*at);
            match page {
                Some(page) => {
                    let drawn = visible.map_or(at, rect).intersect(sheet);
                    if drawn.is_positive() && at.is_positive() {
                        cells.push(Cell { page: page.saturating_sub(1), name: name(*page), at, drawn });
                    }
                }
                None => blank.push(at.intersect(sheet)),
            }
        }
        blank.retain(Rect::is_positive);
        let marks = settings.get("marks").unwrap_or(&Value::Null);
        let on = |mark: &str| marks == true || marks[mark] == true;
        Some(View {
            sheet,
            canvas,
            cells,
            blank,
            trim: rect(part.trim_box),
            bleed: (part.bleed_box != part.trim_box).then(|| rect(part.bleed_box).intersect(rect(part.margin_box))),
            margins: rect(part.margin_box),
            overflow,
            crop: on("crop"),
            center: on("crop") && marks["type"] == "japanese",
            registration: marks["registration"] == true,
            information: on("pageInfo"),
            caption: caption(lang, plan, spread, index, &name),
            name: spoken(lang, plan, spread, index, &name),
        })
    }

    /// The spread for craft-print: the drawing from its own corner, the sheet as its outline, a blank cell without a picture.
    fn sheet(&self, lang: &str, pictures: &[PagePicture]) -> PrintSheet {
        let shift = -self.canvas.min.to_vec2();
        let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|corner| corner + shift);
        let mut pages: Vec<SheetPage> = self
            .cells
            .iter()
            .zip(pictures)
            .map(|(cell, picture)| {
                let page = SheetPage::new(corners(cell.drawn), cell.name.clone());
                let part = |p: Pos2| pos2((p.x - cell.at.min.x) / cell.at.width(), (p.y - cell.at.min.y) / cell.at.height());
                match picture {
                    PagePicture::Ready(texture) => page.picture(*texture, Rect::from_min_max(part(cell.drawn.min), part(cell.drawn.max))),
                    PagePicture::Drawing | PagePicture::Failed => page,
                }
            })
            .collect();
        pages.extend(self.blank.iter().map(|blank| SheetPage::new(corners(*blank), tr(lang, "Blank"))));
        PrintSheet::pages(self.canvas.size(), pages, self.caption.clone().into())
            .outlines(vec![self.sheet.translate(shift)])
            .borders([self.margins, self.trim].into_iter().chain(self.bleed).map(|border| border.translate(shift)).collect())
    }
}

/// "Part 1 of 2 · Spread 3 of 14 · Sheet 2 front · Pages 6, 3".
fn caption(lang: &str, plan: &Plan, spread: &Spread, index: usize, name: impl Fn(usize) -> String) -> String {
    let text = |s: &str| tr(lang, s).to_owned();
    let of = |s: &str, n: usize, count: usize| text(s).replace("{n}", &n.to_string()).replace("{count}", &count.to_string());
    let mut said = Vec::new();
    let last = plan.parts.last().map_or(1, |part| part.part);
    if let Some(part) = spread.part.filter(|_| last > 1) {
        said.push(of("Part {n} of {count}", part, last));
    }
    said.push(of("Spread {n} of {count}", index + 1, plan.spreads.len()));
    if let (Some(sheet), Some(face)) = (spread.sheet, &spread.face) {
        let signatures = plan.part_of(spread).map_or(1, |part| part.signatures);
        if signatures > 1 {
            said.push(of("Signature {n} of {count}", spread.signature + 1, signatures));
        }
        said.push(of(if face == "back" { "Sheet {n} back" } else { "Sheet {n} front" }, sheet + 1, 0));
    }
    let blank = text("blank");
    let pages: Vec<String> = spread.cells.iter().map(|page| page.map_or_else(|| blank.clone(), &name)).collect();
    said.push(text("Pages {pages}").replace("{pages}", &pages.join(", ")));
    said.join(" · ")
}

/// "Preview, printer spread 3 of 14, pages 6 and 3".
fn spoken(lang: &str, plan: &Plan, spread: &Spread, index: usize, name: impl Fn(usize) -> String) -> String {
    let blank = tr(lang, "blank").to_owned();
    let pages: Vec<String> = spread.cells.iter().map(|page| page.map_or_else(|| blank.clone(), &name)).collect();
    let pages = match pages.split_last() {
        Some((last, rest)) if !rest.is_empty() => tr(lang, "{pages} and {last}").replace("{pages}", &rest.join(", ")).replace("{last}", last),
        _ => pages.join(""),
    };
    tr(lang, "Preview, printer spread {n} of {count}, pages {pages}")
        .replace("{n}", &(index + 1).to_string())
        .replace("{count}", &plan.spreads.len().to_string())
        .replace("{pages}", &pages)
}

/// The document as the booklet draws it: with the layers and the non-printing objects of the print settings.
struct Drawn {
    from: ((u64, u64, u64), [Value; 2]),
    doc: Arc<Document>,
    version: u64,
}

/// The preview of the open dialog.
#[derive(Default)]
pub(super) struct Preview {
    view: Option<View>,
    pictures: Vec<PagePicture>,
    textures: PageTextures,
    drawn: Option<Drawn>,
    /// The size in pixels the drawing had last.
    paper_px: Option<[u32; 2]>,
    /// The caption to read out: the user stepped away from it.
    said: Option<usize>,
}

impl Preview {
    /// Makes the view of the draft's spread and asks for the pictures of its pages, then for those of the spreads beside it.
    /// Called once a pass, before the dialog is drawn.
    pub(super) fn update(&mut self, app: &DesignApp, ctx: &egui::Context, d: &mut Dialog, state: &State) {
        self.view = None;
        self.pictures.clear();
        let (Some(planned), Some(st)) = (state.planned(), document(app, d)) else { return };
        let count = planned.plan.spreads.len();
        if count == 0 {
            return;
        }
        // A spread past the last one is the last one.
        let index = shown_spread(d).min(count - 1);
        d.fields.insert(SPREAD.into(), json!(index + 1));
        let name = |page: usize| st.doc.page_name(page.saturating_sub(1));
        let view = |index: usize| View::new(&app.ui.language, &planned.plan, &planned.settings.settings, index, name);
        let [shown, before, after] = [Some(index), index.checked_sub(1), Some(index + 1)].map(|at| at.and_then(view));
        self.view = shown;
        self.draw_from(app, planned);
        self.textures.begin(ctx);
        if let (Some(shown), Some(drawn)) = (&self.view, &self.drawn) {
            let of = Pages { doc: &drawn.doc, cache: &app.session.cache, version: drawn.version };
            let gray = prints(d) && is_gray(&planned.settings.settings);
            let (textures, px) = (&mut self.textures, self.paper_px);
            let mut ask = |view: &View| -> Vec<PagePicture> {
                let side = |cell: &Cell| picture_side(cell.at, view.canvas.size(), px);
                view.cells.iter().map(|cell| textures.get(of, cell.page, side(cell), gray)).collect()
            };
            self.pictures = ask(shown);
            for beside in [before, after].into_iter().flatten() {
                ask(&beside);
            }
        }
        self.textures.finish(ctx);
    }

    fn draw_from(&mut self, app: &DesignApp, planned: &Planned) {
        let (Some(st), Some(revision)) = (app.session.active(), revision(app)) else { return };
        let keys = ["layers", "includeNonPrinting"];
        let from = (revision, keys.map(|key| planned.settings.settings.get(key).cloned().unwrap_or_default()));
        if self.drawn.as_ref().is_some_and(|drawn| drawn.from == from) {
            return;
        }
        let version = self.drawn.as_ref().map_or(0, |drawn| drawn.version + 1);
        let params: Map<String, Value> = keys.iter().zip(&from.1).map(|(key, value)| ((*key).to_owned(), value.clone())).collect();
        // The plan took the settings, so they are not refused here.
        if let Ok(doc) = print_drawn_document(&st.doc, &Value::Object(params)) {
            self.drawn = Some(Drawn { from, doc, version });
        }
    }

    /// Shows the spread, its caption and the row that steps through the spreads.
    pub(super) fn show(&mut self, lang: &str, ui: &mut Ui, d: &mut Dialog, state: &State) {
        let text = |s: &str| tr(lang, s).to_owned();
        Stack::new().id_salt("booklet_preview").fill_width().show(ui, |ui, _| {
            if !state.is_current() {
                Text::new(text("Waiting for a valid value")).shade(Shade::Muted).show(ui);
            }
            let count = state.planned().map_or(0, |planned| planned.plan.spreads.len());
            let Some(view) = &self.view else {
                let why = state.conflicts().into_iter().find(|conflict| conflict.level == Level::Error).map(|conflict| conflict.message);
                let why = why.or_else(|| state.faults().1.map(str::to_owned));
                let nothing = text("Nothing to preview");
                let said = why.map_or_else(|| nothing.clone(), |why| format!("{nothing}: {why}"));
                Text::new(said).sizing(Sizing::FillWidth).show(ui);
                return;
            };
            let index = shown_spread(d);
            let fits = view.overflow.is_empty();
            let sheet = view.sheet(lang, &self.pictures);
            let description = if fits { String::new() } else { text(NO_FIT) };
            let out = PrintPreview::new(view.name.clone(), &sheet, view, description).id_salt("booklet_preview_sheet").show(ui);
            self.paper_px = out.paper_px.or(self.paper_px);
            let mut next = out.step.map(|step| step.lead(index, count));
            if !fits {
                Text::new(text(NO_FIT)).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
            }
            if self.pictures.contains(&PagePicture::Failed) {
                Text::new(text("The page preview could not be drawn")).shade(Shade::Muted).show(ui);
            }
            Text::new(view.caption.clone()).sizing(Sizing::FillWidth).show(ui);
            let place = text("{n} of {count}").replace("{n}", &(index + 1).to_string()).replace("{count}", &count.to_string());
            Row::new().id_salt("booklet_preview_steps").show(ui, |ui, _| {
                let mut arrow = |icon: &'static str, label: &str, step: Step, on: bool| {
                    let label = text(label);
                    let button = IconButton::new(IconId::new(icon)).id_salt(icon).label(label.clone()).tooltip(label).enabled(on);
                    if button.show(ui).clicked() {
                        next = Some(step.lead(index, count));
                    }
                };
                arrow("chevron_left", "Previous Spread", Step::Back, index > 0);
                arrow("chevron_right", "Next Spread", Step::Forward, index + 1 < count);
                let slid = Slider::new(Bind::given((index + 1) as f64), 1.0..=count.max(2) as f64)
                    .label(text("Spread"))
                    .step(1.0)
                    .value_text(place.clone())
                    .id_salt("booklet_preview_slider")
                    .enabled(count > 1)
                    .show(ui);
                if let Some(to) = slid.events.landed().copied().filter(|to| to.is_finite()) {
                    // The slider reads its own value out.
                    d.fields.insert(SPREAD.into(), json!((to.round().max(1.0) as usize).min(count)));
                    ui.ctx().request_repaint();
                }
                Text::new(place.clone()).show(ui);
            });
            if let Some(next) = next.filter(|next| *next != index) {
                d.fields.insert(SPREAD.into(), json!(next + 1));
                self.said = Some(next);
                ui.ctx().request_repaint();
            }
        });
    }

    /// Reads out the spread the user stepped to, once its view is made.
    pub(super) fn say(&mut self, ctx: &egui::Context) {
        if self.said.take().is_some()
            && let Some(view) = &self.view
        {
            announce(ctx, view.caption.clone(), Politeness::Polite);
        }
    }
}

/// The spread the draft shows, from 0.
fn shown_spread(d: &Dialog) -> usize {
    d.n(SPREAD).filter(|n| n.is_finite()).map_or(0, |n| (n.round().max(1.0) as usize) - 1)
}

/// Whether a job with these print settings prints in grays.
pub(super) fn is_gray(settings: &Map<String, Value>) -> bool {
    settings.get("colorMode").map_or_else(|| settings.get("grayscale") == Some(&json!(true)), |mode| mode == "gray")
}

/// A step the user asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Back,
    Forward,
    First,
    Last,
}

impl Step {
    /// The spread the step leads to from `index` (from 0), of `count`.
    fn lead(self, index: usize, count: usize) -> usize {
        let last = count.saturating_sub(1);
        match self {
            Step::Back => index.saturating_sub(1),
            Step::Forward => (index + 1).min(last),
            Step::First => 0,
            Step::Last => last,
        }
    }
}

/// The drawing of a sheet. craft-print's own `PrintPreview` (craft-libs#10683) takes its place once it is exported at the
/// pinned revision, draws `PrintSheet::overflow` outside the paper, and takes a description and the keys that step.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
struct PrintPreview<'a> {
    #[common]
    common: Common,
    sheet: &'a PrintSheet,
    view: &'a View,
    description: String,
    step: Option<Step>,
}

/// The look of the drawing: the painting is its own, the focus ring the framework's.
#[derive(Clone, Debug, PartialEq)]
struct PreviewStyle {
    focus: FocusLook,
}

impl ComponentStyle for PreviewStyle {
    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// What the drawing reports.
struct PreviewOutput {
    response: egui::Response,
    step: Option<Step>,
    /// The size of the paper as drawn, in pixels.
    paper_px: Option<[u32; 2]>,
}

impl Outcome for PreviewOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// Where the drawing's corner stands and how many screen points a point of paper takes.
#[derive(Clone, Copy)]
struct Place {
    origin: Pos2,
    scale: f32,
}

impl Place {
    fn point(self, at: Pos2) -> Pos2 {
        self.origin + at.to_vec2() * self.scale
    }

    fn rect(self, area: Rect) -> Rect {
        Rect::from_min_max(self.point(area.min), self.point(area.max))
    }
}

impl<'a> PrintPreview<'a> {
    fn new(label: impl Into<Label>, sheet: &'a PrintSheet, view: &'a View, description: String) -> Self {
        PrintPreview { common: Common::new(), sheet, view, description, step: None }.label(label)
    }

    /// The drawing as large as `rect` allows, in its middle.
    fn place(&self, rect: Rect) -> Option<Place> {
        let room = rect.shrink(INSET);
        let paper = self.sheet.paper;
        let scale = (room.width() / paper.x).min(room.height() / paper.y);
        (scale.is_finite() && scale > 0.0).then(|| Place { origin: room.center() - paper * scale / 2.0, scale })
    }
}

/// Whether `to` is a key without modifiers. Home and End then reach to the end of a line, not by a unit.
fn plain_move(to: NavMove, mods: MoveMods) -> bool {
    let by = if matches!(to, NavMove::Start | NavMove::End) { Granularity::Line } else { Granularity::Unit };
    mods == MoveMods::new(false, false, by)
}

impl Component for PrintPreview<'_> {
    const ROLE: Role = Role::IMAGE;
    const PARTS: bool = false;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::of(Input::Pointer).with_keep(KeepKeys::BlockArrows).with_moves().with_activate(ActivateKeys::Neither);
    type Style = PreviewStyle;
    type Output = PreviewOutput;

    fn style(cx: &StyleCx<'_>, _: PrintPreviewStyleKey) -> PreviewStyle {
        PreviewStyle { focus: cx.focus_look() }
    }

    fn sense(&self) -> Sense {
        Sense::CLICK | Sense::FOCUS | Sense::TAKE_FOCUS
    }

    fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
        vec2(cx.room.unwrap_or(320.0).max(200.0), HEIGHT)
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        while let Some((to, _)) = cx.intents().take_move_where(plain_move) {
            self.step = match to {
                NavMove::Back | NavMove::PageUp | NavMove::Up => Some(Step::Back),
                NavMove::Forward | NavMove::PageDown | NavMove::Down => Some(Step::Forward),
                NavMove::Start => Some(Step::First),
                NavMove::End => Some(Step::Last),
                _ => self.step,
            };
        }
    }

    fn access(&self, access: &mut Access, _: &Cx<'_, Self>) {
        if !self.description.is_empty() {
            access.description(self.description.clone());
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        let painter = &content.painter;
        let t = Tokens::get(painter.ctx());
        painter.rect_filled(cx.rect, 0.0, t.panel_darker);
        let Some(place) = self.place(cx.rect) else { return };
        let papers: Vec<Rect> = self.sheet.outlines.iter().map(|paper| place.rect(*paper)).collect();
        for paper in &papers {
            // Paper is white in every theme.
            painter.rect_filled(*paper, 0.0, Color32::WHITE);
        }
        if let SheetContent::Pages(pages) = &self.sheet.content {
            for page in pages {
                let [from, _, to, _] = page.corners;
                let at = Rect::from_min_max(place.point(from), place.point(to));
                if let Some(texture) = page.picture {
                    painter.image(texture, at, page.uv, Color32::WHITE);
                    continue;
                }
                // The marks and names on the paper keep one ink, as the paper keeps its white.
                let around = [at.left_top(), at.right_top(), at.right_bottom(), at.left_bottom(), at.left_top()];
                painter.extend(egui::Shape::dotted_line(&around, INK, 4.0, 0.75));
                painter.text(at.center(), Align2::CENTER_CENTER, &page.number, FontId::proportional(11.0), INK);
            }
        }
        for border in &self.sheet.borders {
            painter.rect_stroke(place.rect(*border), 0.0, Stroke::new(1.0, INK.gamma_multiply(0.45)), egui::StrokeKind::Middle);
        }
        for paper in &papers {
            // What is printed ends at the paper's edge.
            paint_marks(&painter.with_clip_rect(paper.intersect(painter.clip_rect())), self.view, place);
            painter.rect_stroke(*paper, 0.0, Stroke::new(1.0, t.text_dim), egui::StrokeKind::Outside);
        }
        for area in &self.view.overflow {
            paint_overflow(painter, place.rect(area.translate(-self.view.canvas.min.to_vec2())), t.bad);
        }
    }

    fn finish(self, cx: Cx<'_, Self>) -> PreviewOutput {
        let pixels = cx.ctx.pixels_per_point();
        let paper_px = self.place(cx.rect).map(|place| {
            let size = self.sheet.paper * place.scale * pixels;
            [size.x.round() as u32, size.y.round() as u32]
        });
        PreviewOutput { response: cx.response.clone(), step: self.step, paper_px }
    }
}

/// The ink on the drawn paper.
const INK: Color32 = Color32::from_rgb(0x40, 0x40, 0x40);

/// Where the marks of the print settings stand around the trimmed spread; what they look like in print is not shown.
fn paint_marks(painter: &egui::Painter, view: &View, place: Place) {
    let trim = place.rect(view.trim.translate(-view.canvas.min.to_vec2()));
    let ink = Stroke::new(1.0, INK);
    // In print too, the marks start outside the bleed, equally far on every side.
    let bleed = view.bleed.map_or(trim, |bleed| place.rect(bleed.translate(-view.canvas.min.to_vec2())));
    let reach = [trim.top() - bleed.top(), bleed.bottom() - trim.bottom(), trim.left() - bleed.left(), bleed.right() - trim.right()];
    let gap = reach.into_iter().fold(MARK_GAP, f32::max);
    let line = |from: Pos2, along: Vec2| {
        painter.line_segment([from + along * gap, from + along * (gap + MARK_LENGTH)], ink);
    };
    if view.crop {
        for (corner, out) in [
            (trim.left_top(), vec2(-1.0, -1.0)),
            (trim.right_top(), vec2(1.0, -1.0)),
            (trim.right_bottom(), vec2(1.0, 1.0)),
            (trim.left_bottom(), vec2(-1.0, 1.0)),
        ] {
            line(corner, vec2(out.x, 0.0));
            line(corner, vec2(0.0, out.y));
        }
    }
    let sides = [
        (trim.center_top(), vec2(0.0, -1.0)),
        (trim.center_bottom(), vec2(0.0, 1.0)),
        (trim.left_center(), vec2(-1.0, 0.0)),
        (trim.right_center(), vec2(1.0, 0.0)),
    ];
    for (middle, out) in sides {
        if view.center {
            line(middle, out);
        }
        if view.registration {
            let at = middle + out * (gap + MARK_LENGTH / 2.0);
            painter.circle_stroke(at, MARK_LENGTH / 4.0, ink);
            painter.line_segment([at - vec2(MARK_LENGTH / 2.0, 0.0), at + vec2(MARK_LENGTH / 2.0, 0.0)], ink);
            painter.line_segment([at - vec2(0.0, MARK_LENGTH / 2.0), at + vec2(0.0, MARK_LENGTH / 2.0)], ink);
        }
    }
    if view.information {
        let from = trim.left_bottom() + vec2(MARK_LENGTH, gap + 2.0);
        painter.line_segment([from, from + vec2(MARK_LENGTH * 4.0, 0.0)], ink);
    }
}

/// Fills `area` lightly and hatches it, so the colour is not the only sign.
fn paint_overflow(painter: &egui::Painter, area: Rect, color: Color32) {
    let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
    painter.rect_filled(area, 0.0, color.gamma_multiply(0.25));
    let height = area.height();
    let lines = ((area.width() + height) / HATCH).ceil().clamp(0.0, 1000.0) as usize;
    for at in 0..=lines {
        let x = area.left() - height + at as f32 * HATCH;
        painter.line_segment([pos2(x, area.bottom()), pos2(x + height, area.top())], Stroke::new(1.0, color));
    }
}
