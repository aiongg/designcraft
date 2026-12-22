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
use egui::{Color32, ColorImage, Rect, Ui, pos2};
use serde_json::json;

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

    /// The page or picture of `request`, whole, at most [`SIDE`] pixels a side.
    fn picture(&self, request: &Request) -> Result<ColorImage, String> {
        let drawn = match self {
            Self::Graphic(bytes) => {
                designcraft_render::import_preview(bytes, request.page, u32::from(SIDE), &request.options, request.hidden.as_deref())?
            }
            Self::Document(document) => document.preview(request.page, u32::from(SIDE))?,
        };
        let [width, height] = [drawn.width as usize, drawn.height as usize];
        if drawn.pixels.is_empty() || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(drawn.pixels.len()) {
            return Err("the page is empty".into());
        }
        Ok(ColorImage::from_rgba_premultiplied([width, height], &drawn.pixels))
    }

    /// What the crop of `request` keeps of its page.
    fn kept(&self, request: &Request) -> Option<[f64; 4]> {
        let Self::Graphic(bytes) = self else { return None };
        designcraft_render::pdf_crop_box(bytes, usize::try_from(request.page).ok()?, request.crop?).map(|(kept, _)| kept)
    }

    /// Draws `request`, keeping the picture of the request drawn before when it still holds.
    fn draw(&self, request: Request, before: Option<&Request>) -> Drawn {
        let picture = if before.is_some_and(|before| before.same_picture(&request)) { None } else { Some(self.picture(&request)) };
        let kept = self.kept(&request);
        Drawn { request, picture, kept }
    }
}

/// What came of a request.
struct Drawn {
    request: Request,
    /// `None`: the picture drawn last is still the one.
    picture: Option<Result<ColorImage, String>>,
    /// What the crop keeps, as fractions of the page: left, top, right, bottom.
    kept: Option<[f64; 4]>,
}

/// The state of the preview of one open dialog.
pub(crate) struct Preview {
    /// The dialog it belongs to ([`crate::app::import_queue::JOB`]).
    pub(super) job: u64,
    source: Option<Source>,
    /// The file is a layout document.
    document: bool,
    /// The thread that draws, once something was asked of it. It ends when the sender goes.
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<(std::sync::mpsc::Sender<Request>, std::sync::mpsc::Receiver<Drawn>)>,
    #[cfg(target_arch = "wasm32")]
    drawable: Option<Result<Drawable, String>>,
    asked: Option<Request>,
    /// The request on show, with what its crop keeps.
    shown: Option<(Request, Option<[f64; 4]>)>,
    texture: Option<egui::TextureHandle>,
    unavailable: Option<String>,
    /// What was read out last: the page turned to, why OK is off and the note on the choices.
    pub(super) said_page: Option<u32>,
    pub(super) said_reason: String,
    pub(super) said_note: Option<&'static str>,
}

/// Reads the file and draws the newest request each time, until the preview is gone.
#[cfg(not(target_arch = "wasm32"))]
fn serve(source: &Source, document: bool, requests: &std::sync::mpsc::Receiver<Request>, results: &std::sync::mpsc::Sender<Drawn>, repaint: impl Fn()) {
    let drawable = Drawable::open(source, document);
    let mut before: Option<Request> = None;
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        let failed = |reason: String| Drawn { request: request.clone(), picture: Some(Err(reason)), kept: None };
        let drawn = match &drawable {
            // A page that makes a decoder panic costs its preview, not the thread.
            Ok(drawable) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drawable.draw(request.clone(), before.as_ref())))
                .unwrap_or_else(|_| failed("the page can't be drawn".into())),
            Err(e) => failed(e.clone()),
        };
        before = Some(request);
        if results.send(drawn).is_err() {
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
            unavailable: None,
            said_page: None,
            said_reason: String::new(),
            said_note: None,
        }
    }

    /// The file it shows.
    pub(super) fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// Asks for `request` unless it was asked for last.
    fn ask(&mut self, ctx: &egui::Context, request: Request) {
        if self.asked.as_ref() == Some(&request) {
            return;
        }
        let Some(source) = &self.source else { return };
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.worker.is_none() {
                let (request_tx, request_rx) = std::sync::mpsc::channel();
                let (result_tx, result_rx) = std::sync::mpsc::channel();
                let (source, document, repaint) = (source.clone(), self.document, ctx.clone());
                let spawned = std::thread::Builder::new()
                    .name("import-preview".into())
                    .spawn(move || serve(&source, document, &request_rx, &result_tx, || repaint.request_repaint()));
                match spawned {
                    Ok(_) => self.worker = Some((request_tx, result_rx)),
                    Err(e) => self.unavailable = Some(e.to_string()),
                }
            }
            if let Some((requests, _)) = &self.worker
                && requests.send(request.clone()).is_err()
            {
                self.unavailable = Some("the page can't be drawn".into());
            }
            self.asked = Some(request);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let drawn = match self.drawable.get_or_insert_with(|| Drawable::open(source, self.document)) {
                Ok(drawable) => drawable.draw(request.clone(), self.shown.as_ref().map(|(shown, _)| shown)),
                Err(e) => Drawn { request: request.clone(), picture: Some(Err(e.clone())), kept: None },
            };
            self.asked = Some(request);
            self.take(ctx, drawn);
        }
    }

    fn take(&mut self, ctx: &egui::Context, drawn: Drawn) {
        match drawn.picture {
            Some(Ok(image)) => {
                self.texture = Some(ctx.load_texture("import_preview", image, egui::TextureOptions::LINEAR));
                self.unavailable = None;
            }
            Some(Err(e)) => {
                self.texture = None;
                self.unavailable = Some(e);
            }
            None => {}
        }
        self.shown = Some((drawn.request, drawn.kept));
    }

    /// Takes what the thread has drawn. The order matters: a result may stand on the picture before it.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll(&mut self, ctx: &egui::Context) {
        while let Some(drawn) = self.worker.as_ref().and_then(|(_, results)| results.try_recv().ok()) {
            self.take(ctx, drawn);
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
        if on {
            self.picture(ui, d, facts, &lang);
        }
        if facts.paged() && facts.pages > 1 {
            page_number(ui, d, facts, &lang);
        }
    }

    fn picture(&mut self, ui: &mut Ui, d: &Dialog, facts: &Facts, lang: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        self.poll(ui.ctx());
        self.document = facts.document();
        // A page number the file doesn't have leaves the last page on show.
        if let Ok(page) = previewed_page(d, facts) {
            let mut options = ImportOptions { pdf_transparent: !facts.pdf() || d.b("transparent"), ..ImportOptions::STORED };
            image::read_into(d, &mut options);
            let crop = crop(d).filter(|_| facts.pdf());
            self.ask(ui.ctx(), Request { page, crop, options, hidden: layers::hidden(d) });
        }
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
