//! The preview under the Print dialog's section list: `file.printLayout`'s sheet as craft-print's [`PrintSheet`]. craft-print
//! draws it and the pager; the pictures of the pages come from [`PageTextures`].

use std::sync::Arc;

use craft_print::ui::{HostedPrint, PrintSheet, SheetPage};
use craft_ui::dialog::StackDialog as _;
use craft_ui::runtime::env::Label;
use craft_ui_widgets::contract::{Politeness, announce};
use craft_ui_widgets::runtime::env::UnitKind;
use designcraft_compose::Cache;
use designcraft_doc::Document;
use designcraft_engine::EngineError;
use designcraft_engine::cmd::{PRINT_MARGINS_UNKNOWN, PRINT_OVERFLOW_WARNINGS, PRINT_PAPER_SIDES, print_drawn_document};
use designcraft_geom::{Unit, format_measure};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::separations::PlacedInks;
use super::setup::{PaperChoice, paper_choice};
use super::textures::{PagePicture, PageTextures, Pages};
use super::{add_paper, color, destination, refusal, scope, setup};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::print_controls::{PaperDraft, paper};
use crate::i18n::tr;

/// The draft's field for the sheet shown, from 1. The pager writes it, and the control channel may.
pub(super) const SHEET: &str = "previewSheet";

/// The parameters that choose the job's pages: a change of one shows the first sheet again.
const PAGE_KEYS: [&str; 9] =
    ["pages", "pageNumbering", "layouts", "parentPages", "separateSizes", "printBlankPages", "sequence", "reverseOrder", "spreads"];

/// The parameters that choose what of the document is drawn: a change of one needs new pictures.
const DRAWN_KEYS: [&str; 3] = ["parentPages", "layers", "includeNonPrinting"];

/// The most pixels a page's picture has along its longer side, and the steps smaller ones come in, so a small change of
/// scale draws no new picture.
const PICTURE_SIDE: u32 = 256;
const PICTURE_STEP: u32 = 64;

/// The least time between two announcements, in seconds.
const PAUSE: f64 = 0.5;

/// How far a rectangle may reach past the paper before it counts as off it, in points: the rounding `file.printLayout` allows.
const ROUNDING: f64 = 0.01;

/// The paper whose size a message takes when no sheet was shown before: US Letter, in points.
const NO_PAPER: Vec2 = vec2(612.0, 792.0);

/// The preview of the open dialog.
#[derive(Default)]
pub(super) struct Preview {
    /// The sheet shown and what it was made from.
    shown: Option<(Source, PreviewModel)>,
    /// The job's parameters and its paper as they were when every field could last be read.
    readable: Option<(Value, PaperChoice)>,
    /// The values of [`PAGE_KEYS`] it was made from.
    choice: Option<[Value; PAGE_KEYS.len()]>,
    /// The document as the job draws it, for the pictures.
    drawn: Option<Drawn>,
    pictures: PageTextures,
    /// The size in pixels at which craft-print drew the paper.
    paper_px: Option<[u32; 2]>,
    said: Said,
}

/// Everything a [`PreviewModel`] depends on.
#[derive(PartialEq)]
struct Source {
    /// The document and its revision.
    doc: (u64, u64),
    params: Value,
    paper: PaperDraft,
    language: String,
}

struct Drawn {
    /// The [`scope::source`], the values of [`DRAWN_KEYS`], and which document of a book it is.
    from: ((u64, u64), [Value; DRAWN_KEYS.len()], Value),
    doc: Arc<Document>,
    /// The compositions of a book's document; the open document's are the session's.
    cache: Option<Arc<Cache>>,
    version: u64,
}

impl Drawn {
    /// The page (from 0) of `doc` that `file.printLayout` reports at `position`: parent pages are counted among themselves.
    fn page(&self, position: usize) -> usize {
        let parents = self.doc.laid_parent_pages();
        if parents.is_empty() { position } else { parents.start + position }
    }
}

impl Preview {
    /// Gives `hosted` the sheet the draft `d` stands for.
    pub(super) fn show_in(&mut self, app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog, hosted: &mut HostedPrint) {
        let notes = setup::layout_notes(d);
        self.update(app, d);
        if notes != setup::layout_notes(d) {
            // The rows that show them were made before the layout.
            ctx.request_repaint();
            if let Some(news) = setup::layout_news(&app.ui.language, &notes, d) {
                announce(ctx, news, Politeness::Polite);
            }
        }
        let Some((_, model)) = &self.shown else {
            hosted.set_sheet(None::<PrintSheet>);
            return;
        };
        self.pictures.begin(ctx);
        let mut pictures = Vec::new();
        if let Some(drawn) = &self.drawn {
            let cache = drawn.cache.as_ref().unwrap_or(&app.session.cache);
            let of = Pages { doc: &drawn.doc, cache, version: drawn.version };
            for page in &model.pages {
                let side = picture_side(page.at, model.paper, self.paper_px);
                pictures.push(self.pictures.get(of, drawn.page(page.position), side, model.gray));
            }
        }
        // A page without a picture shows its name.
        pictures.resize(model.pages.len(), PagePicture::Drawing);
        self.pictures.finish(ctx);
        hosted.set_sheet(model.sheet(&app.ui.language, &pictures));
        let _ = hosted.set_json_field(ctx, "sheet", json!(model.number - 1));
        if let Some(text) = self.said.next(ctx, &app.ui.language, model) {
            announce(ctx, text, Politeness::Polite);
        }
    }

    /// Why the job would be refused, as far as its pages' layout says.
    pub(super) fn refusal(&self) -> Option<&str> {
        self.shown.as_ref().and_then(|(_, model)| model.refused.as_deref())
    }

    /// Takes what `hosted` reports of the pass that showed the sheet: the pager's step and the size of the drawing.
    pub(super) fn take_from(&mut self, ctx: &egui::Context, d: &mut Dialog, hosted: &mut HostedPrint) {
        self.paper_px = hosted.take_paper_px().or(self.paper_px);
        let Some((_, model)) = &self.shown else { return };
        let stepped = hosted.sheet_index() + 1;
        if model.message.is_none() && stepped != model.number {
            d.fields.insert(SHEET.into(), json!(stepped));
            ctx.request_repaint();
        }
    }

    /// Makes the model again when something it depends on changed. While a field holds what can't be read, the settings are the
    /// last ones that could be.
    fn update(&mut self, app: &mut DesignApp, d: &mut Dialog) {
        let Some(doc) = scope::source(app, d) else {
            self.shown = None;
            return;
        };
        let readable = refusal(d).is_none();
        let (mut params, on) = match &self.readable {
            Some(last) if !readable => last.clone(),
            _ => (destination::query_params(app, d), paper_choice(d)),
        };
        if readable {
            self.readable = Some((params.clone(), on.clone()));
        }
        // No printer has a say in a file.
        let to_file = params.get("path").is_some();
        let paper = if to_file { PaperDraft::default() } else { paper(d, &on) };
        let choice = PAGE_KEYS.map(|key| params.get(key).cloned().unwrap_or_default());
        if self.choice.as_ref().is_some_and(|before| *before != choice) {
            d.fields.insert(SHEET.into(), json!(1));
            self.said.sheet = None;
        }
        self.choice = Some(choice);
        params["previewSheet"] = json!(d.n(SHEET).unwrap_or(1.0).round());
        // The dialog has asked the printer already; with its name, the query would ask again and wait.
        params["printer"] = Value::Null;
        params["media"] = Value::Null;
        // The placed files are read in the background.
        params["placedInks"] = PlacedInks::Known.id().into();
        add_paper(&paper, &mut params);
        let source = Source { doc, params, paper, language: app.ui.language.clone() };
        if self.shown.as_ref().is_some_and(|(made_from, _)| *made_from == source) {
            return;
        }
        d.fields.remove(setup::FIT);
        d.fields.remove(setup::SHEETS);
        let mut layout = app.session.execute("file.printLayout", &source.params);
        // Refused without a paper that the job may find: only what is refused on the largest one too is wrong with the job.
        let mut lacks_paper = false;
        if layout.is_err() && source.paper.open() {
            let mut largest = source.params.clone();
            largest["paperSize"] = json!([PRINT_PAPER_SIDES.end(), PRINT_PAPER_SIDES.end()]);
            layout = app.session.execute("file.printLayout", &largest);
            lacks_paper = layout.is_ok();
        }
        let lang = source.language.as_str();
        let room = self.shown.as_ref().map_or(NO_PAPER, |(_, model)| model.paper);
        let mut document = Value::Null;
        let model = match layout {
            Ok(_) if lacks_paper => {
                let why = if source.paper.waiting {
                    "Asking the printer for its paper size…"
                } else {
                    "The paper size is not known, so there is no preview."
                };
                PreviewModel::message(room, tr(lang, why).to_owned())
            }
            Ok(layout) => {
                document = layout["document"].clone();
                // Over how many sheets a page is tiled depends on the margins.
                let tiled = matches!(source.params["tile"]["mode"].as_str(), Some("auto" | "autoJustified"));
                // The numbers of a book are of its first document only.
                if document.is_null() {
                    d.fields.insert(setup::FIT.into(), layout["fitPercent"].clone());
                }
                if document.is_null() && (to_file || !tiled || !layout["imageable"].is_null()) {
                    d.fields.insert(setup::SHEETS.into(), layout["sheetCount"].clone());
                }
                PreviewModel::new(&layout, &source, d.unit)
            }
            Err(why) => {
                let why = match why {
                    EngineError::BadParams { msg, .. } => msg,
                    other => other.to_string(),
                };
                let message = tr(lang, "No preview: {message}").replace("{message}", &why);
                PreviewModel { refused: Some(why), ..PreviewModel::message(room, message) }
            }
        };
        if model.message.is_none() {
            self.draw_from(app, &source, document);
            // A number past the last sheet is the last one.
            d.fields.insert(SHEET.into(), json!(model.number));
        }
        self.shown = Some((source, model));
    }

    /// Keeps the document whose pages the job `source` draws. The layout has taken the parameters, so they are not refused here.
    /// `document` is the document of the book it shows, null for the open one.
    fn draw_from(&mut self, app: &mut DesignApp, source: &Source, document: Value) {
        let of_book = !document.is_null();
        let from = (source.doc, DRAWN_KEYS.map(|key| source.params.get(key).cloned().unwrap_or_default()), document);
        if self.drawn.as_ref().is_some_and(|drawn| drawn.from == from) {
            return;
        }
        let version = self.drawn.as_ref().map_or(0, |drawn| drawn.version + 1);
        let doc = if of_book {
            drawn_member(app, &source.params)
        } else {
            app.session.active().and_then(|st| print_drawn_document(&st.doc, &source.params).ok())
        };
        if let Some(doc) = doc {
            self.drawn = Some(Drawn { from, doc, cache: of_book.then(|| Arc::new(Cache::new())), version });
        }
    }
}

/// The document of the book whose sheets the preview shows.
#[cfg(not(target_arch = "wasm32"))]
fn drawn_member(app: &mut DesignApp, params: &Value) -> Option<Arc<Document>> {
    designcraft_engine::cmd::book_print_drawn_document(&mut app.session, params).ok()
}

/// The web has no files to print a book from.
#[cfg(target_arch = "wasm32")]
fn drawn_member(_: &mut DesignApp, _: &Value) -> Option<Arc<Document>> {
    None
}

/// How many pixels the longer side of the picture of a page at `at` takes when the paper is drawn at `paper_px`; the most
/// when that isn't known.
pub(in crate::dialogs) fn picture_side(at: Rect, paper: Vec2, paper_px: Option<[u32; 2]>) -> u32 {
    let Some([width, _]) = paper_px.filter(|_| paper.x > 0.0) else { return PICTURE_SIDE };
    let side = at.width().max(at.height()) * width as f32 / paper.x;
    // The cast stops at the ends of the integer's range.
    (side.ceil() as u32).div_ceil(PICTURE_STEP).saturating_mul(PICTURE_STEP).clamp(PICTURE_STEP, PICTURE_SIDE)
}

/// Whether a sheet fits its paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Fits,
    /// Part of it misses the paper.
    OffPaper,
    /// It is on the paper, and part of it where the printer can't print.
    OffPrintable,
}

impl Fit {
    /// The announcement, an i18n key: for a sheet that doesn't fit, the layout's own warning.
    fn news(self) -> &'static str {
        let [off_paper, off_printable] = PRINT_OVERFLOW_WARNINGS;
        match self {
            Fit::Fits => "The page fits",
            Fit::OffPaper => off_paper,
            Fit::OffPrintable => off_printable,
        }
    }

    /// The sign in the readout, an i18n key.
    fn sign(self) -> Option<&'static str> {
        match self {
            Fit::Fits => None,
            Fit::OffPaper => Some("Does not fit the paper"),
            Fit::OffPrintable => Some("Partly outside the printable area"),
        }
    }
}

/// A page on the sheet.
#[derive(Debug, PartialEq)]
struct PlacedPage {
    /// Its position in the document, or among the parent pages when they print, from 0.
    position: usize,
    name: String,
    at: Rect,
}

/// One result of `file.printLayout` as the preview shows it: rectangles in points from the paper's top left corner, texts
/// in the interface language.
#[derive(Debug)]
struct PreviewModel {
    paper: Vec2,
    printable: Option<Rect>,
    pages: Vec<PlacedPage>,
    /// The pages are turned over: left and right, top and bottom.
    flipped: (bool, bool),
    /// How many quarters the pages are turned clockwise.
    quarters: usize,
    gray: bool,
    /// The bleed, when the sheet has any.
    bleed: Option<Rect>,
    crop_marks: bool,
    registration_marks: bool,
    /// The strokes in the middle of each side, which Japanese crop marks have.
    center_marks: bool,
    page_information: bool,
    slug: Option<Rect>,
    /// A rectangle for each sheet of paper of a tiled page.
    tiles: Vec<Rect>,
    /// What misses the paper or its printable area.
    overflow: Vec<Rect>,
    /// `None`: can't be said, as the paper isn't known, the printer has yet to answer, or the sheet is a tile, which shows only a
    /// part of the page.
    fit: Option<Fit>,
    /// The sheet's number, from 1.
    number: usize,
    count: usize,
    /// Which sheet and pages these are, in words.
    place: String,
    readout: String,
    notes: Vec<String>,
    rows: Vec<(String, String)>,
    unit: Unit,
    /// Why there is no sheet to show.
    message: Option<String>,
    /// The words of the command, when it refuses the job.
    refused: Option<String>,
}

impl PreviewModel {
    /// No sheet, but `text` in a preview the size of `paper`.
    fn message(paper: Vec2, text: String) -> Self {
        PreviewModel {
            paper,
            printable: None,
            pages: Vec::new(),
            flipped: (false, false),
            quarters: 0,
            gray: false,
            bleed: None,
            crop_marks: false,
            registration_marks: false,
            center_marks: false,
            page_information: false,
            slug: None,
            tiles: Vec::new(),
            overflow: Vec::new(),
            fit: None,
            number: 1,
            count: 1,
            place: String::new(),
            readout: String::new(),
            notes: Vec::new(),
            rows: Vec::new(),
            unit: Unit::Points,
            message: Some(text),
            refused: None,
        }
    }

    /// The first sheet `layout` lists. `source` is what it was asked for with; `unit` is the document's ruler unit.
    fn new(layout: &Value, source: &Source, unit: Unit) -> Self {
        let lang = source.language.as_str();
        let sheet = &layout["sheets"][0];
        let paper = &layout["paper"];
        let known = paper["source"] != "document";
        let size = vec2(number(&paper["width"]) as f32, number(&paper["height"]) as f32);
        let edges = &layout["imageable"];
        let edge = |key: &str| number(&edges[key]) as f32;
        let far_corner = (size - vec2(edge("right"), edge("bottom"))).to_pos2();
        let printable = edges.is_object().then(|| Rect::from_min_max(pos2(edge("left"), edge("top")), far_corner));
        let names: Vec<&str> = list(&sheet["pages"]).iter().filter_map(Value::as_str).collect();
        let pages = names
            .iter()
            .zip(list(&sheet["positions"]))
            .zip(rects(&sheet["pageBoxes"]))
            .map(|((name, position), at)| PlacedPage { position: whole(position).saturating_sub(1), name: (*name).to_owned(), at })
            .collect();
        let (shown, count) = (whole(&sheet["number"]).max(1), whole(&layout["sheetCount"]).max(1));
        // Both pages of a parent spread have the parent's name.
        let mut named = names.clone();
        named.dedup();
        let place = tr(lang, if named.len() > 1 { "sheet {n} of {count}: pages {names}" } else { "sheet {n} of {count}: page {names}" })
            .replace("{n}", &shown.to_string())
            .replace("{count}", &count.to_string())
            .replace("{names}", &named.join("–"));
        let mode_id = layout["outputMode"].as_str().unwrap_or_default();
        let proofed = color::proofed_device(lang, &source.params);
        // The mode by itself, and as the summary line under the sheet names it.
        let (mode, summary) = match &proofed {
            Some(device) => {
                let named = |text: &str| tr(lang, text).replace("{device}", device);
                (named("Proof, {device}"), named("Color: Proof, {device}"))
            }
            None => {
                let mode = tr(lang, mode_name(mode_id)).to_owned();
                (mode.clone(), mode)
            }
        };
        let to_file = source.params.get("path").is_some();
        let label = source.paper.paper.as_ref().and_then(|paper| paper.label.clone());
        let label = label.or_else(|| paper["label"].as_str().map(|name| tr(lang, name).to_owned()));
        let nameless = match (known, to_file) {
            (true, _) => "Paper",
            (false, true) => "PDF file",
            (false, false) => "Paper unknown",
        };
        let paper_name = label.unwrap_or_else(|| tr(lang, nameless).to_owned());
        // Thumbnails print without marks.
        let marked = sheet["thumbnails"].is_null();
        let on = |mark: &str| marked && (source.params["marks"] == true || source.params["marks"][mark] == true);
        let texts: Vec<&str> = list(&layout["warnings"]).iter().filter_map(Value::as_str).collect();
        // While the printer is asked, that its paper or its margins aren't known is no news. That a sheet doesn't fit stands in
        // the readout.
        let warned = |text: &&str| !source.paper.waiting || PRINT_OVERFLOW_WARNINGS.contains(text) || (known && *text != PRINT_MARGINS_UNKNOWN);
        let mut notes: Vec<String> =
            texts.iter().copied().filter(warned).filter(|text| !PRINT_OVERFLOW_WARNINGS.contains(text)).map(|text| warning(lang, text)).collect();
        if let Some(name) = layout["document"]["name"].as_str() {
            notes.push(tr(lang, "Preview shows the first document: {name}").replace("{name}", name));
        }
        if mode_id != "composite" || proofed.is_some() {
            notes.push(tr(lang, "Preview thumbnails are not color proofs").to_owned());
        }
        let mut rows = rows(lang, layout, &paper_name, &mode, unit);
        if known && !to_file && !source.paper.waiting && printable.is_none() && !texts.contains(&PRINT_MARGINS_UNKNOWN) {
            rows.push((tr(lang, "Warning:").to_owned(), tr(lang, "The printable area could not be read").to_owned()));
        }
        let on_paper = |[x, y, w, h]: [f64; 4]| {
            let inside = |from: f64, length: f64, side: &str| from >= -ROUNDING && from + length <= number(&paper[side]) + ROUNDING;
            inside(x, w, "width") && inside(y, h, "height")
        };
        let missed: Vec<[f64; 4]> = list(&sheet["overflow"]).iter().filter_map(xywh).collect();
        let fit = (known && !source.paper.waiting && sheet["tile"].is_null()).then(|| {
            if missed.is_empty() {
                Fit::Fits
            } else if missed.into_iter().all(on_paper) {
                Fit::OffPrintable
            } else {
                Fit::OffPaper
            }
        });
        let sign = fit.and_then(Fit::sign).map(|sign| format!("{} · ", tr(lang, sign))).unwrap_or_default();
        rows.extend(texts.iter().copied().filter(warned).map(|text| (tr(lang, "Warning:").to_owned(), tr(lang, text).to_owned())));
        PreviewModel {
            paper: size,
            printable,
            pages,
            flipped: (layout["flip"]["horizontal"] == true, layout["flip"]["vertical"] == true),
            quarters: whole(&sheet["turned"]) / 90 % 4,
            gray: mode_id == "gray",
            bleed: rect(&sheet["bleed"]).filter(|_| sheet["bleed"] != sheet["trim"]),
            crop_marks: on("crop"),
            registration_marks: source.params["marks"]["registration"] == true,
            center_marks: on("crop") && source.params["marks"]["type"] == "japanese",
            page_information: on("pageInfo"),
            slug: rect(&sheet["slug"]),
            tiles: rects(&sheet["tiles"]).collect(),
            overflow: rects(&sheet["overflow"]).collect(),
            fit,
            number: shown,
            count,
            readout: format!("{sign}{paper_name} · {summary} · {place}"),
            place,
            notes,
            rows,
            unit,
            message: None,
            refused: None,
        }
    }

    /// The sheet for craft-print, with a picture for each of [`pages`](Self::pages).
    fn sheet(&self, lang: &str, pictures: &[PagePicture]) -> PrintSheet {
        if let Some(text) = &self.message {
            return PrintSheet::message(self.paper, text.clone().into(), self.readout.clone().into());
        }
        let side = |over: bool| if over { (1.0, 0.0) } else { (0.0, 1.0) };
        let ((left, right), (top, bottom)) = (side(self.flipped.0), side(self.flipped.1));
        let uv = Rect { min: pos2(left, top), max: pos2(right, bottom) };
        let pages = self.pages.iter().zip(pictures).map(|(page, picture)| {
            let mut around = corners(page.at);
            around.rotate_left(self.quarters);
            let placed = SheetPage::new(around, page.name.clone());
            match picture {
                PagePicture::Ready(texture) => placed.picture(*texture, uv),
                PagePicture::Drawing | PagePicture::Failed => placed,
            }
        });
        let mut sheet = PrintSheet::pages(self.paper, pages.collect(), self.readout.clone().into())
            .count(self.count)
            .borders(self.bleed.into_iter().collect())
            .outlines(self.tiles.clone())
            .notes(self.notes.iter().map(|note| note.clone().into()).collect());
        sheet.printable = self.printable;
        sheet.marks.corner_crop = self.crop_marks;
        sheet.marks.center_crop = self.center_marks;
        sheet.marks.registration = self.registration_marks;
        sheet.marks.description = self.page_information;
        let mut rows = self.rows.clone();
        if pictures.contains(&PagePicture::Failed) {
            rows.push((tr(lang, "Warning:").to_owned(), tr(lang, "The page preview could not be drawn").to_owned()));
        }
        self.with_views(sheet, rows)
    }

    /// `sheet` with what craft-libs#10683 adds: the overflow and slug areas, the hatched unprintable band and the Text and
    /// Paper views. The pinned craft-print has none of it, so this gives `sheet` back.
    ///
    /// After the repin the body is
    /// `sheet.overflow(self.overflow.clone()).slugs(self.slug.into_iter().collect()).hatch_unprintable(true).rows(rows).dimension_unit(unit)`,
    /// craft-print then marks a sheet with an overflow "Does not fit the paper" itself, so [`Fit::sign`] leaves the readout, and
    /// the view needs three lines more:
    /// - `host::pass`, where it opens the dialog: `.preview_view(view)`, the view kept in a new `UiState::print_preview_view`;
    /// - [`Preview::take_from`]: keep `hosted.shown_preview_view()` there and in the draft's `previewView`;
    /// - [`sheet`](Self::sheet), in the Paper view without a known paper: `PrintSheet::message` with "The paper size is not known".
    fn with_views(&self, sheet: PrintSheet, rows: Vec<(String, String)>) -> PrintSheet {
        let rows: Vec<(Label, Label)> = rows.into_iter().map(|(label, value)| (label.into(), value.into())).collect();
        let unit = crate::framework_transform::unit_kind(self.unit).unwrap_or(UnitKind::Points);
        let _ = (&self.overflow, &self.slug, rows, unit);
        sheet
    }
}

/// What was announced last, so that a change away from the focus is said once, and not more often than each [`PAUSE`].
struct Said {
    fit: Fit,
    /// `None`: the sheet shown next is no news, as the user didn't step to it.
    sheet: Option<usize>,
    /// When, in egui's time.
    at: f64,
}

impl Default for Said {
    /// A sheet that fits is what is expected of the first one.
    fn default() -> Self {
        Said { fit: Fit::Fits, sheet: None, at: f64::NEG_INFINITY }
    }
}

/// What to say now.
#[derive(Debug, PartialEq)]
enum News {
    None,
    /// Something, in this many seconds.
    Later(f64),
    Now {
        sheet: bool,
        fit: bool,
    },
}

impl Said {
    /// The text to announce in this pass, if any.
    fn next(&mut self, ctx: &egui::Context, lang: &str, model: &PreviewModel) -> Option<String> {
        if model.message.is_some() {
            return None;
        }
        // Where the fit can't be said, what was said of it last stands.
        let current = model.fit.unwrap_or(self.fit);
        match self.news(ctx.input(|i| i.time), model.number, current) {
            News::None => None,
            News::Later(wait) => {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                None
            }
            News::Now { sheet, fit } => {
                let fit = fit.then(|| tr(lang, current.news()));
                Some(sheet.then_some(model.place.as_str()).into_iter().chain(fit).collect::<Vec<_>>().join(". "))
            }
        }
    }

    fn news(&mut self, now: f64, sheet: usize, fit: Fit) -> News {
        let news = News::Now { sheet: *self.sheet.get_or_insert(sheet) != sheet, fit: self.fit != fit };
        if news == (News::Now { sheet: false, fit: false }) {
            return News::None;
        }
        let wait = self.at + PAUSE - now;
        if wait > 0.0 {
            return News::Later(wait);
        }
        *self = Said { fit, sheet: Some(sheet), at: now };
        news
    }
}

/// The Text view's list: the numbers of `layout` in `unit`, those of the page at its own size, before Scale.
fn rows(lang: &str, layout: &Value, paper_name: &str, mode: &str, unit: Unit) -> Vec<(String, String)> {
    let measure = |points: f64| format_measure(points, unit);
    let size = |width: f64, height: f64| format!("{} × {}", measure(width), measure(height));
    let sheet = &layout["sheets"][0];
    let (scale, tall) = (number(&sheet["scale"]), number(&sheet["scaleHeight"]));
    let [x, y, width, height] = xywh(&sheet["trim"]).unwrap_or_default();
    // On a sheet turned by an odd number of quarters the page's width runs down.
    let quarters = whole(&sheet["turned"]) / 90 % 4;
    let (across, down) = if quarters % 2 == 1 { (tall, scale) } else { (scale, tall) };
    // How far a rectangle reaches past the page on each side.
    let reach = |r: &Value| {
        let [left, top, w, h] = xywh(r)?;
        // Clockwise from the top of the sheet; the page's own sides are turned with it.
        let around = [(y - top) / down, (left + w - x - width) / across, (top + h - y - height) / down, (x - left) / across];
        let sides = [("Top", 0), ("Bottom", 2), ("Left", 3), ("Right", 1)];
        let sides = sides.map(|(side, at)| (tr(lang, side), measure(around[(at + quarters) % 4])));
        let first = &sides[0].1;
        if *first == measure(0.0) && sides.iter().all(|(_, reach)| reach == first) {
            return None;
        }
        Some(if sides.iter().all(|(_, reach)| reach == first) {
            first.clone()
        } else {
            sides.iter().map(|(side, reach)| format!("{side} {reach}")).collect::<Vec<_>>().join(", ")
        })
    };
    let (paper, edges) = (&layout["paper"], &layout["imageable"]);
    let paper_size = [number(&paper["width"]), number(&paper["height"])];
    let edge = |key: &str| number(&edges[key]);
    let none = || tr(lang, "None").to_owned();
    let mut rows = Vec::new();
    if paper["source"] != "document" {
        rows.push(("Paper", format!("{paper_name}, {}", size(paper_size[0], paper_size[1]))));
    }
    if edges.is_object() {
        rows.push(("Printable area", size(paper_size[0] - edge("left") - edge("right"), paper_size[1] - edge("top") - edge("bottom"))));
    }
    if let Some(cells) = sheet["thumbnails"].as_array() {
        rows.push(("Thumbnails", cells.len().to_string()));
    } else {
        let (width, height) = (width / across, height / down);
        rows.push(("Page", if quarters % 2 == 1 { size(height, width) } else { size(width, height) }));
        rows.push(("Bleed", reach(&sheet["bleed"]).unwrap_or_else(none)));
        rows.push(("Marks", reach(&sheet["marks"]).unwrap_or_else(none)));
    }
    rows.extend(reach(&sheet["slug"]).map(|slug| ("Slug", slug)));
    let percent = |scale: f64| format!("{}%", (scale * 1000.0).round() / 10.0);
    rows.push(("Scale", if percent(tall) == percent(scale) { percent(scale) } else { format!("{} × {}", percent(scale), percent(tall)) }));
    let position = match sheet["position"].as_str() {
        Some("topLeft") => "Upper Left",
        Some("centerHorizontally") => "Centered Horizontally",
        Some("centerVertically") => "Centered Vertically",
        _ => "Centered",
    };
    rows.push(("Position", tr(lang, position).to_owned()));
    rows.push(("Sheets", whole(&layout["sheetCount"]).to_string()));
    rows.push(("Output mode", mode.to_owned()));
    rows.into_iter().map(|(label, value)| (tr(lang, label).to_owned(), value)).collect()
}

/// `file.printLayout`'s `outputMode` in words, as the Color menu names the mode.
fn mode_name(id: &str) -> &'static str {
    match id {
        "gray" => "Composite Gray",
        "rgb" => "Composite RGB",
        "cmyk" => "Composite CMYK",
        "separations" => "Separations",
        _ => "Composite",
    }
}

fn warning(lang: &str, text: &str) -> String {
    format!("{} {}", tr(lang, "Warning:"), tr(lang, text))
}

/// The corners of `r` in the order of a picture's: from the top left, clockwise.
fn corners(r: Rect) -> [Pos2; 4] {
    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}

fn whole(v: &Value) -> usize {
    v.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn xywh(v: &Value) -> Option<[f64; 4]> {
    match list(v) {
        [x, y, width, height] => Some([number(x), number(y), number(width), number(height)]),
        _ => None,
    }
}

fn rect(v: &Value) -> Option<Rect> {
    xywh(v).map(|[x, y, width, height]| Rect::from_min_size(pos2(x as f32, y as f32), vec2(width as f32, height as f32)))
}

fn rects(v: &Value) -> impl Iterator<Item = Rect> + '_ {
    list(v).iter().filter_map(rect)
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "preview_tests.rs"]
mod tests;
