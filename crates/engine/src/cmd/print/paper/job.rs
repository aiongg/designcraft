//! A job's pages on its sheets: the same plan for `file.print`, which draws it, and `file.printLayout`, which lists it.

use designcraft_doc::{Document, RulerOrigin, SpreadRef};
use designcraft_geom::Rect;
use designcraft_pdf::sheets::{PageBox, Paper, SheetPlan, plan_sheets};
#[cfg(not(target_arch = "wasm32"))]
use designcraft_pdf::Standard;
use designcraft_pdf::{PageSheet, PdfOptions, page_sheets};
use serde_json::{Value, json};

use super::super::layout::extent;
use super::super::separation::Film;
use super::stock::Stock;
#[cfg(not(target_arch = "wasm32"))]
use super::stock::answer;
use super::{Ask, PaperKey, SheetKeys};
use crate::Result;
use crate::cmd::bad;

/// The sheets a job's pages go on, before its pages are known.
pub(in crate::cmd::print) struct Sheets<'a> {
    id: &'a str,
    keys: &'a SheetKeys,
    stock: Stock,
    #[cfg_attr(target_arch = "wasm32", expect(dead_code, reason = "the web build sends no job"))]
    ask: Ask,
}

/// The pages of a job's PDF, in its order, and what of each goes into the plan.
#[derive(Default)]
pub(in crate::cmd::print) struct SheetPages {
    pages: Vec<PageSheet>,
    boxes: Vec<PageBox>,
    right_to_left: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl SheetPages {
    /// Adds the pages of another document. The job goes from right to left when its first document does.
    pub(in crate::cmd::print) fn append(&mut self, next: Self) {
        if self.pages.is_empty() {
            self.right_to_left = next.right_to_left;
        }
        self.pages.extend(next.pages);
        self.boxes.extend(next.boxes);
    }
}

/// One job laid out: its pages, what of each goes into the plan, and the plan.
pub(in crate::cmd::print) struct Laid {
    pub(in crate::cmd::print) pages: Vec<PageSheet>,
    pub(in crate::cmd::print) boxes: Vec<PageBox>,
    pub(in crate::cmd::print) plan: SheetPlan,
}

impl<'a> Sheets<'a> {
    /// The sheets command `id` puts the job `p` on. `None`: the job is the PDF of its pages, or its sheets depend on a printer
    /// nobody may ask.
    pub(in crate::cmd::print) fn find(
        id: &'a str,
        p: &Value,
        keys: &'a SheetKeys,
        ask: Ask,
        backend: Option<craft_print::Backend>,
    ) -> Result<Option<Self>> {
        if !keys.active() {
            return Ok(None);
        }
        Ok(Stock::find(id, p, keys, ask, backend)?.map(|stock| Self { id, keys, stock, ask }))
    }

    /// Sheets of `stock`, about which the printer has given `answer`.
    #[cfg(test)]
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn on(id: &'a str, keys: &'a SheetKeys, mut stock: Stock, answer: super::stock::Answer) -> Self {
        stock.tell(answer);
        Self { id, keys, stock, ask: Ask::Printer }
    }

    /// The pages `opts` exports of `doc`, turned over as `film` says, on their sheets. `printed` are the pages the PDF has, by
    /// their place among the exported ones, when it isn't one each: a page has as many plates as inks.
    pub(in crate::cmd::print) fn lay_out(&self, doc: &Document, opts: &PdfOptions, film: Film, printed: Option<&[usize]>) -> Result<Laid> {
        self.plan(self.pages(doc, opts, film, printed)?)
    }

    /// The pages of [`lay_out`](Self::lay_out) before they go on sheets.
    pub(in crate::cmd::print) fn pages(&self, doc: &Document, opts: &PdfOptions, film: Film, printed: Option<&[usize]>) -> Result<SheetPages> {
        let mut pages = page_sheets(doc, opts).map_err(|e| bad(self.id, e.to_string()))?;
        if let Some(printed) = printed {
            pages = printed.iter().filter_map(|&page| pages.get(page).cloned()).collect();
        }
        let boxes = pages.iter().map(|page| self.page_box(doc, page, film)).collect();
        Ok(SheetPages { pages, boxes, right_to_left: doc.settings.right_to_left_binding })
    }

    fn plan(&self, SheetPages { pages, boxes, right_to_left }: SheetPages) -> Result<Laid> {
        let mut setup = self.keys.setup(right_to_left);
        setup.paper = self.stock.paper.clone();
        setup.margins = self.stock.margins.unwrap_or_default();
        let plan = plan_sheets(&boxes, &setup).map_err(|e| bad(self.id, e.to_string()))?;
        Ok(Laid { pages, boxes, plan })
    }

    fn page_box(&self, doc: &Document, page: &PageSheet, film: Film) -> PageBox {
        let corner = page.media.origin().to_vec2();
        PageBox {
            size: [page.media.width(), page.media.height()],
            trim: page.trim - corner,
            printed: extent(page) - corner,
            flip: [film.horizontal, film.vertical],
            zero: self.keys.zero.unwrap_or_else(|| tile_zero_point(doc, page.spread, page.trim)),
        }
    }

    /// What to call the paper.
    pub(in crate::cmd::print) fn paper_name(&self) -> Option<&str> {
        self.stock.name.as_deref()
    }

    /// Where the size of the sheets comes from: `paper`, the printer, or the pages.
    pub(in crate::cmd::print) fn source(&self) -> &'static str {
        match (&self.keys.paper, &self.stock.paper) {
            (PaperKey::Named(_) | PaperKey::Custom(_), _) => "paper",
            (PaperKey::Printer, Paper::Page) => "document",
            (PaperKey::Printer, _) => "printer",
        }
    }

    /// Whether the edges the printer can't print on are known.
    pub(in crate::cmd::print) fn margins_known(&self) -> bool {
        self.stock.margins.is_some()
    }

    /// The custom size's settings, `None` for another paper.
    pub(in crate::cmd::print) fn custom(&self) -> Value {
        match &self.stock.paper {
            Paper::Custom(custom) => json!({
                "maxWidth": designcraft_pdf::sheets::MAX_SHEET_SIDE,
                "maxHeight": designcraft_pdf::sheets::MAX_SHEET_SIDE,
                "offset": custom.offset,
                "gap": custom.gap,
                "transverse": custom.transverse,
            }),
            Paper::Page | Paper::Size(_) => Value::Null,
        }
    }
}

/// Where the tile of Tile › Manual starts when the job doesn't say: the zero point of the rulers over spread `spread`, from
/// the corner of `trim`, the page or the whole spread that prints. Beside a page printed by itself, a zero point on another
/// page of the spread counts from that page's corner, so every page shows the same part.
pub fn tile_zero_point(doc: &Document, spread: usize, trim: Rect) -> [f64; 2] {
    let at = SpreadRef::Doc(spread);
    // Just inside, as two pages share an edge.
    let Some(zero) = doc.ruler_origin(at, trim.x0 + 0.01) else { return [0.0; 2] };
    let holds = |r: &Rect| r.x0 <= zero.x && zero.x < r.x1;
    let mut left = trim.x0;
    if doc.settings.ruler_origin != RulerOrigin::Page && !holds(&trim) {
        let pages = doc.spreads.get(spread).into_iter().flat_map(|spread| &spread.pages);
        left = pages.map(|page| page.bounds()).find(holds).map_or(left, |page| page.x0);
    }
    [zero.x - left, zero.y - trim.y0]
}

/// What a job's sheets were made of, for `file.print`'s result.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::cmd::print) struct Made {
    pub(in crate::cmd::print) sheets: usize,
    /// `{name, width, height, orientation}` of the first sheet.
    pub(in crate::cmd::print) paper: Value,
}

#[cfg(not(target_arch = "wasm32"))]
impl Sheets<'_> {
    /// Puts the pages of `pdf`, exported with `opts`, on their sheets, and asks for the paper in `job`. `printed` as in
    /// [`lay_out`](Self::lay_out).
    pub(in crate::cmd::print) fn make(
        &self,
        (doc, opts, film): (&Document, &PdfOptions, Film),
        printed: Option<&[usize]>,
        p: &Value,
        pdf: &mut designcraft_pdf::ExportReport,
        job: &mut craft_print::Job,
        backend: Option<craft_print::Backend>,
    ) -> Result<Made> {
        self.put(self.pages(doc, opts, film, printed)?, opts.standard, p, pdf, job, backend)
    }

    /// Puts the pages of `pdf`, which are `pages` and were made for `standard`, on their sheets, and asks for the paper in
    /// `job`.
    pub(in crate::cmd::print) fn put(
        &self,
        pages: SheetPages,
        standard: Standard,
        p: &Value,
        pdf: &mut designcraft_pdf::ExportReport,
        job: &mut craft_print::Job,
        backend: Option<craft_print::Backend>,
    ) -> Result<Made> {
        let laid = self.plan(pages)?;
        let [width, height] = laid.plan.sheets.first().map(|sheet| sheet.size).unwrap_or_default();
        let mut stock = self.stock.clone();
        if self.ask == Ask::Printer && matches!(stock.paper, Paper::Custom(_)) {
            let name = format!("a custom paper of {width:.1} × {height:.1} pt");
            stock.tell(answer(self.id, p, &name, [width, height], backend)?);
        }
        let bytes = std::mem::take(&mut pdf.bytes);
        pdf.bytes = designcraft_pdf::sheets::export_sheets(bytes, &laid.boxes, &laid.plan, &job.title).map_err(|e| bad(self.id, e.to_string()))?;
        pdf.warnings.extend(laid.plan.warnings);
        if standard != Standard::None {
            pdf.warnings.push("Paper, scale and tiling: the printed pages don't keep the PDF standard".to_owned());
        }
        if stock.told {
            // The sheet is the paper. Shrinking it once more would leave a second margin.
            job.scaling = craft_print::Scaling::Exact;
        } else if let Some(name) = stock.name.as_deref().filter(|_| stock.paper != Paper::Page) {
            pdf.warnings.push(format!("this printer queue can't be told the paper per job; the sheet is {name} and the queue's own paper is used"));
        }
        if !stock.told && self.keys.scale != designcraft_pdf::sheets::ScaleMode::Fit {
            job.scaling = craft_print::Scaling::Exact;
        }
        if let Some(media) = stock.media
            && !job.options.iter().any(|(key, _)| key == "media")
        {
            job.options.push(("media".into(), media));
        }
        let paper = json!({
            "name": self.stock.name,
            "width": width,
            "height": height,
            "orientation": if width > height { "landscape" } else { "portrait" },
        });
        Ok(Made { sheets: laid.plan.sheets.len(), paper })
    }
}
