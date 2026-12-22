//! The preview of the import options: the page or picture with what the choices make of it, drawn off the UI thread where
//! there are threads. It holds the file's bytes for as long as the dialog is open, and the last picture only.

use super::super::Dialog;
use super::super::frame_forms::field;
use super::{Facts, crop, image, layers, line, previewed_page};
use crate::DesignApp;
use crate::app::import_queue::Source;
use crate::i18n::tr;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, LeastWidth, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Picture, PictureSize, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::ThumbAspect;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::text::NumberField;
use designcraft_doc::{ImportOptions, PdfCrop};
use designcraft_engine::cmd::clip_source::{self, ClipChoice};
use egui::{Color32, ColorImage, Rect, Ui, pos2};
use serde_json::json;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

/// The longest side of the picture, in points and in pixels.
const SIDE: u16 = 256;

/// What the preview shows.
#[derive(Clone, Debug, PartialEq)]
struct Request {
    /// The page, 0-based.
    page: u32,
    /// The box of the page to outline.
    crop: Option<PdfCrop>,
    options: ImportOptions,
    hidden: Option<Vec<String>>,
}

impl Request {
    /// Whether the picture of `other` is this one's too: the crop is drawn over it.
    fn same_picture(&self, other: &Self) -> bool {
        self.page == other.page && self.options == other.options && self.hidden == other.hidden
    }
}

/// A clipping path to make of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clip {
    pub(super) choice: ClipChoice,
    /// The picture's natural size.
    pub(super) size: (f64, f64),
}

/// What the dialog wants to know of its file.
#[derive(Clone, Debug, PartialEq)]
struct Question {
    /// What the preview shows; `None` while it is off.
    view: Option<Request>,
    /// The clipping path chosen.
    clip: Option<Clip>,
}

/// Draws with `draw`, which asks its argument whether to stop: once `newest` is another request than `own`. `None`: it was
/// told of the other request, and what it drew is no answer to anything.
#[cfg(not(target_arch = "wasm32"))]
fn unless_overtaken<T>(own: u64, newest: &AtomicU64, draw: impl FnOnce(&dyn Fn() -> bool) -> T) -> Option<T> {
    let overtaken = std::cell::Cell::new(false);
    let drawn = draw(&|| {
        if newest.load(Ordering::Acquire) != own {
            overtaken.set(true);
        }
        overtaken.get()
    });
    (!overtaken.get()).then_some(drawn)
}

/// What a picture lacks of the layers chosen.
#[derive(Clone, Copy, Default)]
pub(super) struct LeftOut {
    /// Layers that are drawn without what they do: effects and adjustments.
    pub(super) approximated: usize,
    /// Damaged layers.
    pub(super) unreadable: usize,
    /// Why the picture saved in the file shows instead, an i18n key.
    pub(super) problem: Option<&'static str>,
}

/// What the pictures are drawn from, read once for each dialog.
enum Drawable {
    /// A PDF, an .ai file or a picture.
    Graphic(std::sync::Arc<Vec<u8>>),
    /// A DesignCraft, IDML or INDD document.
    Document(Box<designcraft_engine::cmd::LayoutSource>),
}

impl Drawable {
    /// Reads the file, a layout document when `document`.
    fn open(source: &Source, document: bool) -> Result<Self, String> {
        let (bytes, path) = match source {
            Source::Path(path) => (std::sync::Arc::new(designcraft_engine::io::read_file(path)?), Some(path.as_str())),
            Source::Bytes { bytes, .. } => (bytes.clone(), None),
        };
        if !document {
            return Ok(Self::Graphic(bytes));
        }
        designcraft_engine::cmd::LayoutSource::read(&source.name(), &bytes, path).map(|d| Self::Document(Box::new(d))).map_err(|e| e.to_string())
    }

    /// The page or picture of `request`, whole, at most [`SIDE`] pixels a side. Once `stop` says so, the layers of a picture
    /// are drawn no further.
    fn picture(&self, request: &Request, stop: &dyn Fn() -> bool) -> Result<(ColorImage, LeftOut), String> {
        let (drawn, left) = match self {
            Self::Graphic(bytes) => {
                let hidden = request.hidden.as_deref();
                let shown = designcraft_render::import_preview(bytes, request.page, u32::from(SIDE), &request.options, hidden, stop)?;
                let problem = shown.problem.map(|problem| problem.text());
                (shown.picture, LeftOut { approximated: shown.approximated, unreadable: shown.unreadable, problem })
            }
            Self::Document(document) => (document.preview(request.page, u32::from(SIDE), stop)?, LeftOut::default()),
        };
        let [width, height] = [drawn.width as usize, drawn.height as usize];
        if drawn.pixels.is_empty() || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(drawn.pixels.len()) {
            return Err("the page is empty".into());
        }
        Ok((ColorImage::from_rgba_premultiplied([width, height], &drawn.pixels), left))
    }

    /// Why the picture can't have `clip`, in English; `None` when it can. It takes the channel's pixels to tell.
    fn clip_problem(&self, clip: Clip) -> Option<String> {
        let Self::Graphic(bytes) = self else { return None };
        clip_source::build(bytes, clip.size, clip.choice).err()
    }

    /// What the crop of `request` keeps of its page.
    fn kept(&self, request: &Request) -> Option<[f64; 4]> {
        let Self::Graphic(bytes) = self else { return None };
        designcraft_render::pdf_crop_box(bytes, usize::try_from(request.page).ok()?, request.crop?).map(|(kept, _)| kept)
    }

    /// Draws `request`, keeping the picture of the request drawn before when it still holds.
    fn draw(&self, request: Request, before: Option<&Request>, stop: &dyn Fn() -> bool) -> Drawn {
        let picture = if before.is_some_and(|before| before.same_picture(&request)) { None } else { Some(self.picture(&request, stop)) };
        let kept = self.kept(&request);
        Drawn { request, picture, kept }
    }
}

/// An answer to a [`Question`].
#[cfg(not(target_arch = "wasm32"))]
enum Answer {
    View(Drawn),
    /// A clipping path, and why there is none ([`Drawable::clip_problem`]).
    Clip(Clip, Option<String>),
}

/// What came of a request.
struct Drawn {
    request: Request,
    /// `None`: the picture drawn last is still the one.
    picture: Option<Result<(ColorImage, LeftOut), String>>,
    /// What the crop keeps, as fractions of the page: left, top, right, bottom.
    kept: Option<[f64; 4]>,
}

/// The thread that draws. It ends when this goes, and so does what it is drawing.
#[cfg(not(target_arch = "wasm32"))]
struct Worker {
    /// Each question with its number.
    questions: std::sync::mpsc::Sender<(u64, Question)>,
    answers: std::sync::mpsc::Receiver<Answer>,
    /// The number of the question that counts; 0 for none.
    newest: std::sync::Arc<AtomicU64>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Worker {
    /// Has `question` answered next, in place of what is being drawn. Whether the thread is there to do it.
    fn ask(&self, question: Question) -> bool {
        let number = self.newest.load(Ordering::Acquire).saturating_add(1);
        self.newest.store(number, Ordering::Release);
        self.questions.send((number, question)).is_ok()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Worker {
    fn drop(&mut self) {
        self.newest.store(0, Ordering::Release);
    }
}

/// The state of the preview of one open dialog.
pub(crate) struct Preview {
    /// The dialog it belongs to ([`crate::app::import_queue::JOB`]).
    pub(super) job: u64,
    source: Option<Source>,
    /// The file is a layout document.
    document: bool,
    /// The thread that draws, once something was asked of it.
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
    #[cfg(target_arch = "wasm32")]
    drawable: Option<Result<Drawable, String>>,
    asked: Option<Question>,
    /// The request on show, with what its crop keeps.
    shown: Option<(Request, Option<[f64; 4]>)>,
    texture: Option<egui::TextureHandle>,
    /// What the picture on show leaves out.
    left: LeftOut,
    unavailable: Option<String>,
    /// The clipping path tried last, and why the picture can't have it.
    pub(super) clip: Option<(Clip, Option<String>)>,
    /// When its dialog was first drawn, in egui's time.
    pub(super) opened_at: Option<f64>,
    /// The file was read out, which its dialog does once.
    pub(super) said_file: bool,
    /// What was read out last: the page turned to, why OK is off, the note on the choices and what the Layers tab says.
    pub(super) said_page: Option<u32>,
    pub(super) said_reason: String,
    pub(super) said_note: String,
    pub(super) said_layers: String,
}

/// Reads the file and answers the newest question each time, until the preview is gone. `newest` is the number of the
/// question that counts: a drawing that is told of a newer one ends without a result. A clipping path is told of before the
/// picture is drawn, and once while it stays chosen.
#[cfg(not(target_arch = "wasm32"))]
fn serve(
    source: &Source,
    document: bool,
    questions: &std::sync::mpsc::Receiver<(u64, Question)>,
    answers: &std::sync::mpsc::Sender<Answer>,
    newest: &AtomicU64,
    repaint: impl Fn(),
) {
    let drawable = Drawable::open(source, document);
    let mut before: Option<Request> = None;
    let mut tried: Option<Clip> = None;
    while let Ok((mut own, mut question)) = questions.recv() {
        while let Ok(newer) = questions.try_recv() {
            (own, question) = newer;
        }
        if let (Some(clip), Ok(drawable)) = (question.clip.filter(|clip| tried != Some(*clip)), &drawable) {
            tried = Some(clip);
            let problem = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drawable.clip_problem(clip)))
                .unwrap_or_else(|_| Some("The clipping path can't be made.".into()));
            if answers.send(Answer::Clip(clip, problem)).is_err() {
                return;
            }
            repaint();
        }
        let Some(request) = question.view else { continue };
        let failed = |reason: String| Drawn { request: request.clone(), picture: Some(Err(reason)), kept: None };
        let drawn = match &drawable {
            // A page that makes a decoder panic costs its preview, not the thread.
            Ok(drawable) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                unless_overtaken(own, newest, |stop| drawable.draw(request.clone(), before.as_ref(), stop))
            }))
            .unwrap_or_else(|_| Some(failed("the page can't be drawn".into()))),
            Err(e) => Some(failed(e.clone())),
        };
        // The picture before stays on show until the newer request is drawn.
        let Some(drawn) = drawn else { continue };
        before = Some(request);
        if answers.send(Answer::View(drawn)).is_err() {
            return;
        }
        repaint();
    }
}

impl Preview {
    pub(crate) fn new(job: u64, source: Option<Source>) -> Self {
        Self {
            job,
            source,
            document: false,
            #[cfg(not(target_arch = "wasm32"))]
            worker: None,
            #[cfg(target_arch = "wasm32")]
            drawable: None,
            asked: None,
            shown: None,
            texture: None,
            left: LeftOut::default(),
            unavailable: None,
            clip: None,
            opened_at: None,
            said_file: false,
            said_page: None,
            said_reason: String::new(),
            said_note: String::new(),
            said_layers: String::new(),
        }
    }

    /// The file it shows.
    pub(super) fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// What the picture on show leaves out; nothing while there is none.
    pub(super) fn left_out(&self, app: &DesignApp) -> LeftOut {
        if app.ui.place_options.show_preview { self.left } else { LeftOut::default() }
    }

    /// Why the picture can't have the clipping path `clip`, in English; `None` too while that isn't known.
    pub(super) fn clip_problem(&self, clip: Clip) -> Option<&str> {
        self.clip.as_ref().filter(|(tried, _)| *tried == clip)?.1.as_deref()
    }

    /// Asks `question` unless it was asked last or asks nothing.
    fn ask(&mut self, ctx: &egui::Context, question: Question) {
        if self.asked.as_ref() == Some(&question) || (question.view.is_none() && question.clip.is_none()) {
            return;
        }
        let Some(source) = &self.source else { return };
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.worker.is_none() {
                let (question_tx, question_rx) = std::sync::mpsc::channel();
                let (answer_tx, answer_rx) = std::sync::mpsc::channel();
                let newest = std::sync::Arc::new(AtomicU64::new(0));
                let (source, document, repaint, counts) = (source.clone(), self.document, ctx.clone(), newest.clone());
                let spawned = std::thread::Builder::new()
                    .name("import-preview".into())
                    .spawn(move || serve(&source, document, &question_rx, &answer_tx, &counts, || repaint.request_repaint()));
                match spawned {
                    Ok(_) => self.worker = Some(Worker { questions: question_tx, answers: answer_rx, newest }),
                    Err(e) => self.unavailable = Some(e.to_string()),
                }
            }
            if self.worker.as_ref().is_some_and(|worker| !worker.ask(question.clone())) {
                self.unavailable = Some("the page can't be drawn".into());
            }
            self.asked = Some(question);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let drawable = self.drawable.get_or_insert_with(|| Drawable::open(source, self.document));
            let untried = question.clip.filter(|clip| self.clip.as_ref().is_none_or(|(tried, _)| tried != clip));
            if let (Some(clip), Ok(drawable)) = (untried, &*drawable) {
                self.clip = Some((clip, drawable.clip_problem(clip)));
            }
            let drawn = question.view.clone().map(|request| match &*drawable {
                Ok(drawable) => drawable.draw(request, self.shown.as_ref().map(|(shown, _)| shown), &|| false),
                Err(e) => Drawn { request, picture: Some(Err(e.clone())), kept: None },
            });
            self.asked = Some(question);
            if let Some(drawn) = drawn {
                self.take(ctx, drawn);
            }
        }
    }

    fn take(&mut self, ctx: &egui::Context, drawn: Drawn) {
        match drawn.picture {
            Some(Ok((image, left))) => {
                self.left = left;
                self.texture = Some(ctx.load_texture("import_preview", image, egui::TextureOptions::LINEAR));
                self.unavailable = None;
            }
            Some(Err(e)) => {
                self.texture = None;
                self.left = LeftOut::default();
                self.unavailable = Some(e);
            }
            None => {}
        }
        self.shown = Some((drawn.request, drawn.kept));
    }

    /// Takes the thread's answers. The order matters: a result may stand on the picture before it.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll(&mut self, ctx: &egui::Context) {
        while let Some(answer) = self.worker.as_ref().and_then(|worker| worker.answers.try_recv().ok()) {
            match answer {
                Answer::View(drawn) => self.take(ctx, drawn),
                Answer::Clip(clip, problem) => self.clip = Some((clip, problem)),
            }
        }
    }

    /// Show Preview over the picture, and the page number between its arrows.
    pub(super) fn show(&mut self, app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, facts: &Facts) {
        let lang = app.ui.language.clone();
        let on = app.ui.place_options.show_preview;
        let check = Checkbox::new(Bind::given(on)).label(tr(&lang, "Show Preview").to_string()).id_salt("graphic_import_show_preview").show(ui);
        if let Some(on) = check.events.committed().copied() {
            app.ui.place_options.show_preview = on;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.poll(ui.ctx());
        self.document = facts.document();
        let view = if on { self.view(d, facts) } else { None };
        // A clipping path that can't be made is told of with the preview off too.
        self.ask(ui.ctx(), Question { view, clip: image::clip(d) });
        if on {
            self.picture(ui, facts, &lang);
        }
        if facts.paged() && facts.pages > 1 {
            page_number(ui, d, facts, &lang);
        }
    }

    /// What the choices show.
    fn view(&self, d: &Dialog, facts: &Facts) -> Option<Request> {
        let Ok(page) = previewed_page(d, facts) else {
            // A page number the file doesn't have leaves the last page on show.
            return self.asked.as_ref().and_then(|asked| asked.view.clone());
        };
        let mut options = ImportOptions { pdf_transparent: !facts.pdf() || d.b("transparent"), ..ImportOptions::STORED };
        image::read_into(d, &mut options);
        Some(Request { page, crop: crop(d).filter(|_| facts.pdf()), options, hidden: layers::hidden(d) })
    }

    fn picture(&self, ui: &mut Ui, facts: &Facts, lang: &str) {
        if let Some(reason) = &self.unavailable {
            line(ui, &tr(lang, "Preview unavailable: {reason}").replace("{reason}", reason));
            return;
        }
        let page = self.shown.as_ref().map_or(0, |(request, _)| request.page).saturating_add(1);
        let name = tr(lang, "Preview of page {n} of {count}").replace("{n}", &page.to_string()).replace("{count}", &facts.pages.to_string());
        let kept = self.shown.as_ref().and_then(|(_, kept)| *kept);
        let texture = self.texture.clone();
        let tokens = crate::theme::Tokens::get(ui.ctx());
        Stack::new().id_salt("graphic_import_picture_box").width(LeastWidth::Points(SIDE)).show(ui, |ui, _| {
            let texture = texture.clone();
            Picture::painter(name.clone(), ThumbAspect::SQUARE, move |cx, rect| {
                cx.painter.rect_filled(rect, 0.0, tokens.pasteboard);
                let Some(texture) = &texture else { return };
                let page = page_rect(rect, texture.size_vec2());
                // What the page or picture leaves transparent shows the grid.
                cx.checker(page);
                cx.picture(texture.id(), page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 0.0);
                if let Some(kept) = kept {
                    outline(&cx.painter, page, kept, tokens.pasteboard.gamma_multiply(0.6), tokens.accent);
                }
            })
            .extent(PictureSize::Fill)
            .id_salt("graphic_import_picture")
            .show(ui);
        });
    }
}

/// A picture of `size` in the middle of `room`, as large as fits.
fn page_rect(room: Rect, size: egui::Vec2) -> Rect {
    let scale = (room.width() / size.x.max(1.0)).min(room.height() / size.y.max(1.0));
    Rect::from_center_size(room.center(), size * scale)
}

/// Outlines what the crop keeps of `page` and dims the rest.
fn outline(painter: &egui::Painter, page: Rect, [left, top, right, bottom]: [f64; 4], dim: Color32, line: Color32) {
    let at = |x: f64, y: f64| pos2(page.min.x + x.clamp(0.0, 1.0) as f32 * page.width(), page.min.y + y.clamp(0.0, 1.0) as f32 * page.height());
    let kept = Rect::from_min_max(at(left, top), at(right, bottom));
    for cut in [
        Rect::from_min_max(page.min, pos2(page.max.x, kept.min.y)),
        Rect::from_min_max(pos2(page.min.x, kept.max.y), page.max),
        Rect::from_min_max(pos2(page.min.x, kept.min.y), pos2(kept.min.x, kept.max.y)),
        Rect::from_min_max(pos2(kept.max.x, kept.min.y), pos2(page.max.x, kept.max.y)),
    ] {
        if cut.is_positive() {
            painter.rect_filled(cut, 0.0, dim);
        }
    }
    painter.rect_stroke(kept, 0.0, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
}

/// The page number with an arrow on either side. Up and Down in the field step it.
fn page_number(ui: &mut Ui, d: &mut Dialog, facts: &Facts, lang: &str) {
    let label = tr(lang, if facts.artboards { "Artboard" } else { "Page" });
    let current = d.n("page").filter(|n| n.is_finite());
    let count = facts.pages as f64;
    field(ui, label, "page", |ui| {
        Row::new().id_salt("graphic_import_page_row").show(ui, |ui, _| {
            let mut next = None;
            if arrow(ui, "chevron-left", tr(lang, "Previous Page"), current.is_some_and(|n| n > 1.0)) {
                next = current.map(|n| n - 1.0);
            }
            let out = NumberField::new(label.to_owned(), Bind::given(current))
                .id_salt("graphic_import_page")
                .range(1.0..=count)
                .step(1.0)
                .snap_typed(true)
                .fixed_decimals(0)
                .commit_decimals(0)
                .show(ui);
            if let Some(typed) = out.edit.events.landed().copied().flatten().filter(|n| n.is_finite()) {
                next = Some(typed);
            }
            if arrow(ui, "chevron-right", tr(lang, "Next Page"), current.is_some_and(|n| n < count)) {
                next = current.map(|n| n + 1.0);
            }
            Text::new(tr(lang, "of {count}").replace("{count}", &facts.pages.to_string())).show(ui);
            if let Some(next) = next.map(|n| n.round().clamp(1.0, count)).filter(|next| Some(*next) != current) {
                d.fields.insert("page".into(), json!((next as u64).to_string()));
            }
        });
    });
}

/// An arrow button named `label`; whether it was pressed.
fn arrow(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> bool {
    IconButton::new(IconSpec::svg(crate::icons::id(icon)))
        .id_salt(("graphic_import_page_arrow", icon.to_owned()))
        .label(label.to_owned())
        .tooltip(label.to_owned())
        .enabled(enabled)
        .show(ui)
        .clicked()
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::super::option_tests::layered_psd;
    use super::*;
    use std::sync::{Arc, mpsc};

    /// A drawing that is told of a newer request, or of the dialog's end, gives no result, so nothing says that it failed;
    /// the request that counts is drawn with its layers.
    #[test]
    fn a_newer_request_ends_a_drawing_without_a_failure() {
        let source = Source::Bytes { name: "a.psd".into(), bytes: Arc::new(layered_psd()) };
        let drawn = |own: u64, newest: u64| {
            let (questions, waiting) = mpsc::channel();
            let (done, answers) = mpsc::channel();
            let request = Request { page: 0, crop: None, options: ImportOptions::STORED, hidden: Some(vec!["Logo".into()]) };
            questions.send((own, Question { view: Some(request), clip: None })).unwrap();
            drop(questions);
            serve(&source, false, &waiting, &done, &AtomicU64::new(newest), || {});
            answers.try_recv().ok().map(|answer| match answer {
                Answer::View(drawn) => drawn.picture.unwrap(),
                Answer::Clip(..) => panic!("no clipping path was asked for"),
            })
        };
        assert!(drawn(1, 2).is_none());
        assert!(drawn(1, 0).is_none());
        let (picture, left) = drawn(2, 2).unwrap().unwrap();
        assert!(left.problem.is_none());
        assert!(picture.pixels.iter().all(|pixel| pixel.b() > pixel.r()), "the blue layer under the hidden red one shows");
    }
}
