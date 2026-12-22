//! Print Booklet's plan: which page goes where on which printer spread, the sheets' geometry, and
//! what is in the way, all worked out before anything is drawn. The writer draws this plan.

use craft_pages::imposition::Binding;

use super::super::impose::{self, Face, Params, Style, creep_shift, drop_blank_sheets, impose};
use super::super::pipeline::{bleed_lr, page_is_blank, used_bleed};
use super::super::sheets::{Placement, TOLERANCE, cut, place_on_paper};
use super::*;

/// The most impositions one booklet holds.
pub const MAX_BOOKLET_PARTS: usize = 100;
/// The widest Space Between Pages (points).
const MAX_SPACE: f64 = 14_400.0;
/// The largest creep, either way, and the largest margin (points).
const MAX_CREEP: f64 = 1440.0;
const MAX_MARGIN: f64 = 1440.0;
const DEFAULT_SIGNATURE: usize = 16;

/// How pages are arranged on printer spreads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BookletKind {
    /// Folded and stapled: pages padded to a multiple of 4, outer pages together.
    #[default]
    SaddleStitch,
    /// Folded in signatures that are bound one after another.
    PerfectBound,
    /// Two pages side by side in reading order.
    TwoUpConsecutive,
    /// Three pages side by side in reading order.
    ThreeUpConsecutive,
    /// Four pages side by side in reading order.
    FourUpConsecutive,
}

impl BookletKind {
    pub const ALL: [Self; 5] = [Self::SaddleStitch, Self::PerfectBound, Self::TwoUpConsecutive, Self::ThreeUpConsecutive, Self::FourUpConsecutive];

    /// The `type` of `file.printBooklet`.
    pub fn id(self) -> &'static str {
        match self {
            Self::SaddleStitch => "saddleStitch",
            Self::PerfectBound => "perfectBound",
            Self::TwoUpConsecutive => "twoUpConsecutive",
            Self::ThreeUpConsecutive => "threeUpConsecutive",
            Self::FourUpConsecutive => "fourUpConsecutive",
        }
    }

    /// The kind with this [`Self::id`]; `twoUp` is `twoUpConsecutive`.
    pub fn parse(id: &str) -> Option<Self> {
        if id == "twoUp" { Some(Self::TwoUpConsecutive) } else { Self::ALL.into_iter().find(|k| k.id() == id) }
    }

    /// Whether the sheets are folded, so they have two faces and creep.
    fn folds(self) -> bool {
        matches!(self, Self::SaddleStitch | Self::PerfectBound)
    }

    fn style(self) -> Style {
        match self {
            Self::SaddleStitch => Style::SaddleStitch,
            Self::PerfectBound => Style::PerfectBound,
            Self::TwoUpConsecutive => Style::TwoUpConsecutive,
            Self::ThreeUpConsecutive => Style::ThreeUpConsecutive,
            Self::FourUpConsecutive => Style::FourUpConsecutive,
        }
    }
}

/// Print Booklet's options. Lengths are in points.
#[derive(Clone, Debug)]
pub struct BookletOptions {
    pub kind: BookletKind,
    /// The 0-based pages of each imposition, in order; the impositions follow each other in the
    /// output. Pages on hidden spreads are left out, and an imposition without pages is skipped. `None`: one imposition of the whole document.
    pub parts: Option<Vec<Vec<usize>>>,
    /// The edge the booklet opens at. `None`: the document's binding.
    pub binding: Option<Binding>,
    /// Pages per signature, for [`BookletKind::PerfectBound`] only. `None`: 16.
    pub signature_size: Option<usize>,
    /// Gap between the pages of a printer spread; not used in [`BookletKind::SaddleStitch`].
    pub space_between: f64,
    /// How far each page's objects reach past its edge into the gap, for
    /// [`BookletKind::PerfectBound`] only: up to half the gap.
    pub bleed_between: f64,
    /// What the folds of nested sheets add up to, for the folded kinds: negative moves the inner
    /// pages toward the spine, positive the outer pages away from it.
    pub creep: f64,
    /// Whether sheets with no page on either face are kept.
    pub print_blank_spreads: bool,
    /// Whether pages that print nothing ([`page_is_blank`]) are imposed.
    pub print_blank_pages: bool,
    /// Margins around the trimmed spread (top, bottom, left, right). `None`: what the marks, the
    /// bleed and creep need.
    pub margins: Option<[f64; 4]>,
    /// Paper size, turned as `landscape` says. `None`: each sheet is the spread with its margins.
    pub paper: Option<(f64, f64)>,
    /// Whether the paper lies on its long side. `None`: as each imposition's spreads do.
    pub landscape: Option<bool>,
    /// Whether spreads larger than the paper are scaled down to fit it, rather than cut off.
    pub scale_to_fit: bool,
    /// The bleed, marks, output conversion, compression and title of the PDF; the rest is not read.
    pub pdf: PdfOptions,
}

impl Default for BookletOptions {
    fn default() -> Self {
        Self {
            kind: BookletKind::default(),
            parts: None,
            binding: None,
            signature_size: None,
            space_between: 0.0,
            bleed_between: 0.0,
            creep: 0.0,
            print_blank_spreads: true,
            print_blank_pages: true,
            margins: None,
            paper: None,
            landscape: None,
            scale_to_fit: true,
            pdf: PdfOptions::default(),
        }
    }
}

impl BookletOptions {
    /// Refuses values out of range and options the kind doesn't take, whatever the document.
    fn check(&self) -> std::result::Result<(), String> {
        let not_for_kind = |key: &str| Err(format!("`{key}` doesn't apply to {}", self.kind.id()));
        let bound = self.kind == BookletKind::PerfectBound;
        if self.space_between.is_nan() || self.space_between < 0.0 {
            return Err("`spaceBetween` must be 0 or more".into());
        }
        if self.space_between > MAX_SPACE {
            return Err(format!("`spaceBetween` is at most {MAX_SPACE} pt"));
        }
        if self.creep != 0.0 && !self.kind.folds() {
            return not_for_kind("creep");
        }
        if !(-MAX_CREEP..=MAX_CREEP).contains(&self.creep) {
            return Err(format!("`creep` is between -{MAX_CREEP} and {MAX_CREEP} pt"));
        }
        if let Some(size) = self.signature_size {
            if !bound {
                return not_for_kind("signatureSize");
            }
            if !(4..=impose::MAX_SIGNATURE_SIZE).contains(&size) || !size.is_multiple_of(4) {
                return Err(format!("`signatureSize` must be a multiple of 4 from 4 to {}", impose::MAX_SIGNATURE_SIZE));
            }
        }
        if self.bleed_between != 0.0 && !bound {
            return not_for_kind("bleedBetween");
        }
        if self.bleed_between.is_nan() || self.bleed_between < 0.0 {
            return Err("`bleedBetween` must be 0 or more".into());
        }
        if self.bleed_between > self.space_between / 2.0 {
            return Err(format!("`bleedBetween` is at most half of `spaceBetween` ({} pt)", points(self.space_between / 2.0)));
        }
        if self.margins.is_some_and(|m| m.iter().any(|v| !(0.0..=MAX_MARGIN).contains(v))) {
            return Err(format!("`margins` are from 0 to {MAX_MARGIN} pt"));
        }
        if self.paper.is_some_and(|(w, h)| [w, h].iter().any(|v| !v.is_finite() || *v <= 0.0)) {
            return Err("`paper` must have a width and a height above 0".into());
        }
        if self.parts.as_ref().is_some_and(|p| p.len() > MAX_BOOKLET_PARTS) {
            return Err(format!("too many impositions (at most {MAX_BOOKLET_PARTS})"));
        }
        crate::check_output(&self.pdf.output).map_err(|e| e.to_string())
    }
}

/// How much a [`BookletConflict`] matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictLevel {
    /// The booklet can't be written.
    Error,
    /// The output loses something that was asked for.
    Warning,
    /// Something worth knowing.
    Info,
}

impl ConflictLevel {
    pub fn id(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// What a [`BookletConflict`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictCode {
    MixedPageSizes,
    NoPages,
    SpaceBelowCreep,
    BlankPagesAdded,
    BlankPagesDropped,
    CreepNeedsSheets,
    CreepClipped,
    MarksClipped,
    SpreadScaled,
    SpreadOverflow,
    OptionIgnored,
    PrinterPaper,
    PrintingUnavailable,
    MixedSheets,
}

impl ConflictCode {
    pub fn id(self) -> &'static str {
        match self {
            Self::MixedPageSizes => "mixedPageSizes",
            Self::NoPages => "noPages",
            Self::SpaceBelowCreep => "spaceBelowCreep",
            Self::BlankPagesAdded => "blankPagesAdded",
            Self::BlankPagesDropped => "blankPagesDropped",
            Self::CreepNeedsSheets => "creepNeedsSheets",
            Self::CreepClipped => "creepClipped",
            Self::MarksClipped => "marksClipped",
            Self::SpreadScaled => "spreadScaled",
            Self::SpreadOverflow => "spreadOverflow",
            Self::OptionIgnored => "optionIgnored",
            Self::PrinterPaper => "printerPaper",
            Self::PrintingUnavailable => "printingUnavailable",
            Self::MixedSheets => "mixedSheets",
        }
    }
}

/// Something about the plan the user should know, or that stops it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookletConflict {
    pub level: ConflictLevel,
    pub code: ConflictCode,
    pub message: String,
}

impl BookletConflict {
    pub fn error(code: ConflictCode, message: impl Into<String>) -> Self {
        Self { level: ConflictLevel::Error, code, message: message.into() }
    }
    pub fn warning(code: ConflictCode, message: impl Into<String>) -> Self {
        Self { level: ConflictLevel::Warning, code, message: message.into() }
    }
    pub fn info(code: ConflictCode, message: impl Into<String>) -> Self {
        Self { level: ConflictLevel::Info, code, message: message.into() }
    }
}

/// One imposition. Its pages have one size, and so do its sheets.
#[derive(Clone, Debug)]
pub struct BookletPart {
    /// The 0-based pages imposed, in order.
    pub pages: Vec<usize>,
    /// Folded signatures; 0 for the consecutive kinds.
    pub signatures: usize,
    /// Folded sheets, without the blank ones left out; `None` for the consecutive kinds.
    pub sheets: Option<usize>,
    pub page_size: (f64, f64),
    /// The trimmed spread, before scaling to the paper.
    pub trim: (f64, f64),
    /// Margins around the trimmed spread (top, bottom, left, right), before scaling.
    pub margins: [f64; 4],
    pub sheet_size: (f64, f64),
    /// What the spread and its margins are scaled by to fit the paper.
    pub scale: f64,
    /// The parts of the spread and its margins beyond the paper, in sheet points: outside the sheet.
    pub overflow: Vec<Rect>,
    /// From the top left corner of the trimmed spread to the sheet.
    pub(super) placement: Placement,
    /// The document bleed at the spread's outer edges (top, bottom, left, right).
    pub(super) bleed: [f64; 4],
    /// Whether the margins are too small for what is drawn in them, so it is clipped to them.
    pub(super) clipped: bool,
    /// The gap between pages, as the kind uses it.
    gap: f64,
}

impl BookletPart {
    /// The left edge of cell `cell` moved by `shift`, from the trimmed spread's left edge.
    pub(super) fn cell_x(&self, cell: usize, shift: f64) -> f64 {
        cell as f64 * (self.page_size.0 + self.gap) + shift
    }
}

/// One printed side.
#[derive(Clone, Debug)]
pub struct BookletSpread {
    /// The index of its [`BookletPart`].
    pub part: usize,
    /// The signature within the part, and the sheet within the signature, from 0 at the outermost.
    pub signature: usize,
    pub sheet: usize,
    /// `None` for the consecutive kinds, which have no folded sheets.
    pub face: Option<Face>,
    /// The 0-based document pages from left to right; `None` is a blank cell.
    pub cells: Vec<Option<usize>>,
    /// How far creep moves each cell to the right, before scaling.
    pub shifts: Vec<f64>,
    /// Each cell's page area on the sheet, in points.
    pub rects: Vec<Rect>,
}

/// The printer spreads of a booklet in printing order.
#[derive(Clone, Debug, Default)]
pub struct BookletPlan {
    pub parts: Vec<BookletPart>,
    pub spreads: Vec<BookletSpread>,
    pub conflicts: Vec<BookletConflict>,
    /// How many pages asked for are on hidden spreads and so left out, over all parts.
    pub skipped_hidden: usize,
}

impl BookletPlan {
    /// Why the booklet can't be written, if it can't.
    pub fn refusal(&self) -> Option<&BookletConflict> {
        self.conflicts.iter().find(|c| c.level == ConflictLevel::Error)
    }
}

/// Plans the booklet `opts` asks for. An option out of range or a page that doesn't exist is an
/// error; what the document itself stands in the way of is a [`ConflictLevel::Error`] conflict of
/// the plan, which then lacks that part.
pub fn plan_booklet(doc: &Document, opts: &BookletOptions) -> Result<BookletPlan> {
    opts.check().map_err(PdfError::Unsupported)?;
    let mut plan = BookletPlan::default();
    if opts.kind == BookletKind::SaddleStitch && opts.space_between > 0.0 {
        plan.conflicts.push(BookletConflict::warning(ConflictCode::OptionIgnored, "`spaceBetween` has no effect on saddleStitch"));
    }
    let locations: Vec<(usize, usize)> = doc.spreads.iter().enumerate().flat_map(|(si, sp)| (0..sp.pages.len()).map(move |pi| (si, pi))).collect();
    let visible: Vec<(Vec<usize>, usize)> = match &opts.parts {
        Some(parts) => parts.iter().map(|pages| doc.visible_pages(Some(pages))).collect(),
        None => vec![doc.visible_pages(None)],
    };
    plan.skipped_hidden = visible.iter().map(|(_, hidden)| hidden).sum();
    let parts: Vec<Vec<usize>> = visible.into_iter().map(|(pages, _)| pages).collect();
    if parts.iter().all(Vec::is_empty) {
        let why = if plan.skipped_hidden > 0 { "every page of the range is on a hidden spread" } else { "no pages to impose" };
        plan.conflicts.push(BookletConflict::error(ConflictCode::NoPages, why));
    }
    for (i, pages) in parts.iter().enumerate().filter(|(_, pages)| !pages.is_empty()) {
        let mut found = Vec::new();
        if let Some((part, spreads)) = plan_part(doc, &locations, opts, pages, plan.parts.len(), &mut found)? {
            plan.parts.push(part);
            plan.spreads.extend(spreads);
        }
        for mut conflict in found {
            if parts.len() > 1 {
                conflict.message = format!("part {}: {}", i + 1, conflict.message);
            }
            plan.conflicts.push(conflict);
        }
    }
    Ok(plan)
}

/// The imposition of `pages` as part `index` of the plan, or `None` when `found` says why not.
fn plan_part(
    doc: &Document,
    locations: &[(usize, usize)],
    opts: &BookletOptions,
    pages: &[usize],
    index: usize,
    found: &mut Vec<BookletConflict>,
) -> Result<Option<(BookletPart, Vec<BookletSpread>)>> {
    let page_of = |abs: usize| {
        let &(si, pi) = locations.get(abs)?;
        doc.spreads.get(si)?.pages.get(pi)
    };
    if let Some(&bad) = pages.iter().find(|&&abs| page_of(abs).is_none()) {
        return Err(PdfError::BadPage(bad.saturating_add(1)));
    }
    let mut pages = pages.to_vec();
    if !opts.print_blank_pages {
        let given = pages.len();
        pages.retain(|&abs| locations.get(abs).is_some_and(|&(si, pi)| !page_is_blank(doc, si, pi)));
        match given - pages.len() {
            0 => {}
            1 => found.push(BookletConflict::info(ConflictCode::BlankPagesDropped, "1 blank page was left out")),
            n => found.push(BookletConflict::info(ConflictCode::BlankPagesDropped, format!("{n} blank pages were left out"))),
        }
    }
    let Some((&first, size)) = pages.first().and_then(|abs| Some((abs, page_of(*abs).map(|p| (p.width, p.height))?))) else {
        found.push(BookletConflict::error(ConflictCode::NoPages, "no pages to impose"));
        return Ok(None);
    };
    let same = |a: f64, b: f64| (a - b).abs() <= TOLERANCE;
    let other =
        pages.iter().find_map(|&abs| page_of(abs).map(|p| (abs, (p.width, p.height))).filter(|(_, s)| !same(s.0, size.0) || !same(s.1, size.1)));
    if let Some((abs, other)) = other {
        let whole = |v: f64| format!("{v:.0}");
        // Sizes that differ by less than a point are told apart by their fractions.
        let alike = whole(size.0) == whole(other.0) && whole(size.1) == whole(other.1);
        let named = |abs: usize, (w, h): (f64, f64)| {
            let (w, h) = if alike { (points(w), points(h)) } else { (whole(w), whole(h)) };
            format!("page {} is {w} x {h} pt", doc.page_name(abs))
        };
        found.push(BookletConflict::error(
            ConflictCode::MixedPageSizes,
            format!("pages must be one size; {} and {}", named(first, size), named(abs, other)),
        ));
        return Ok(None);
    }

    let binding = opts.binding.unwrap_or(if doc.settings.right_to_left_binding { Binding::Right } else { Binding::Left });
    let signature_size = opts.signature_size.unwrap_or(DEFAULT_SIGNATURE);
    let params = Params::new(opts.kind.style()).binding(binding).signature_size(signature_size);
    let imposed = impose(pages.len(), &params).map_err(|e| PdfError::Unsupported(e.to_string()))?;
    let bound = opts.kind == BookletKind::PerfectBound;
    // Sheets per signature, blank ones included.
    let nested = match opts.kind {
        BookletKind::SaddleStitch => pages.len().div_ceil(4),
        BookletKind::PerfectBound => signature_size / 4,
        _ => 0,
    };
    let signatures = match opts.kind {
        BookletKind::SaddleStitch => 1,
        BookletKind::PerfectBound => pages.len().div_ceil(signature_size),
        _ => 0,
    };
    let gap = if opts.kind == BookletKind::SaddleStitch { 0.0 } else { opts.space_between };
    if opts.creep != 0.0 && nested < 2 {
        found.push(BookletConflict::info(ConflictCode::CreepNeedsSheets, "creep needs two or more sheets"));
    }
    let creep = if nested < 2 { 0.0 } else { opts.creep };
    if bound && gap < -creep {
        found.push(BookletConflict::error(
            ConflictCode::SpaceBelowCreep,
            format!("with negative `creep` on perfectBound, `spaceBetween` must be at least {} pt", points(-creep)),
        ));
        return Ok(None);
    }
    if bound {
        match signatures * signature_size - pages.len() {
            0 => {}
            1 => found.push(BookletConflict::info(ConflictCode::BlankPagesAdded, "1 blank page completes the last signature")),
            n => found.push(BookletConflict::info(ConflictCode::BlankPagesAdded, format!("{n} blank pages complete the last signature"))),
        }
    }
    let imposed = if opts.print_blank_spreads { imposed } else { drop_blank_sheets(imposed) };

    let across = opts.kind.style().pages_per_spread() as f64;
    let trim = (across * size.0 + (across - 1.0) * gap, size.1);
    // The outer edges of all the part's spreads, so its sheets have one size.
    let document_bleed = used_bleed(doc, &opts.pdf);
    let [top, bottom, ..] = document_bleed;
    let (mut left, mut right) = (0.0f64, 0.0f64);
    let sides = |cell: Option<&Option<usize>>| {
        let page = cell.copied().flatten().and_then(|p| pages.get(p)).and_then(|&abs| page_of(abs))?;
        Some(bleed_lr(page.side, document_bleed))
    };
    for spread in &imposed {
        left = left.max(sides(spread.cells.first()).map_or(0.0, |(l, _)| l));
        right = right.max(sides(spread.cells.last()).map_or(0.0, |(_, r)| r));
    }
    let bleed = [top, bottom, left, right];
    let extent = crate::marks::print_margins(&opts.pdf.marks, bleed);
    if extent.iter().any(|v| !(0.0..=MAX_MARGIN).contains(v)) {
        return Err(PdfError::Unsupported(format!("the marks and bleed need margins of more than {MAX_MARGIN} pt")));
    }
    // Positive creep moves the outermost sheet's pages this far out of the trimmed spread.
    let outward = creep.max(0.0) / 2.0;
    let needed = [extent[0], extent[1], extent[2] + outward, extent[3] + outward];
    let margins = opts.margins.unwrap_or(needed);
    let mut clipped = false;
    let edges = [("at the top", 0.0), ("at the bottom", 0.0), ("on the left", outward), ("on the right", outward)];
    for ((side, moved), (margin, extent)) in edges.into_iter().zip(margins.into_iter().zip(extent)) {
        if margin + TOLERANCE < extent {
            clipped = true;
            let by = points(extent - margin);
            found.push(BookletConflict::warning(ConflictCode::MarksClipped, format!("marks and bleed are clipped {side} by {by} pt")));
        }
        if moved > 0.0 && margin + TOLERANCE < extent + moved {
            clipped = true;
            let by = points(extent + moved - margin);
            found.push(BookletConflict::warning(ConflictCode::CreepClipped, format!("pages moved outward by creep are clipped {side} by {by} pt")));
        }
    }
    let content = (trim.0 + margins[2] + margins[3], trim.1 + margins[0] + margins[1]);
    let paper = opts.paper.map(|(w, h)| {
        let (short, long) = (w.min(h), w.max(h));
        if opts.landscape.unwrap_or(trim.0 > trim.1) { (long, short) } else { (short, long) }
    });
    let on_paper = place_on_paper(content, paper, opts.scale_to_fit);
    if on_paper.scale < 1.0 {
        let percent = (on_paper.scale * 1000.0).floor() / 10.0;
        found.push(BookletConflict::info(ConflictCode::SpreadScaled, format!("printer spreads are scaled to {percent}% to fit the paper")));
    }
    let k = on_paper.scale;
    let sheet = Rect::new(0.0, 0.0, on_paper.sheet.0, on_paper.sheet.1);
    let content = Rect::from_origin_size(on_paper.at.to_point(), (content.0 * k, content.1 * k));
    let overflow = if paper.is_some() { cut(&[content], sheet) } else { Vec::new() };
    if !overflow.is_empty() {
        found.push(BookletConflict::warning(ConflictCode::SpreadOverflow, "printer spreads are larger than the paper: what is beyond it is cut off"));
    }
    let placement = Placement { at: on_paper.at + Vec2::new(margins[2] * k, margins[0] * k), ..on_paper };

    let part = BookletPart {
        signatures,
        sheets: opts.kind.folds().then_some(imposed.len() / 2),
        page_size: size,
        trim,
        margins,
        sheet_size: on_paper.sheet,
        scale: k,
        overflow,
        placement,
        bleed,
        clipped,
        gap,
        pages,
    };
    let matrix = placement.matrix();
    let mut spreads = Vec::with_capacity(imposed.len());
    for spread in imposed {
        let shifts = if spread.face.is_some() {
            let toward = creep_shift(creep, nested, spread.sheet).map_err(|e| PdfError::Unsupported(e.to_string()))?;
            vec![toward, 0.0 - toward]
        } else {
            vec![0.0; spread.cells.len()]
        };
        let rects = shifts
            .iter()
            .enumerate()
            .map(|(cell, &shift)| {
                let x = part.cell_x(cell, shift);
                matrix.transform_rect_bbox(Rect::new(x, 0.0, x + size.0, size.1))
            })
            .collect();
        spreads.push(BookletSpread {
            part: index,
            signature: spread.signature,
            sheet: spread.sheet,
            face: spread.face,
            cells: spread.cells.iter().map(|cell| cell.and_then(|p| part.pages.get(p).copied())).collect(),
            shifts,
            rects,
        });
    }
    Ok(Some((part, spreads)))
}

/// `v` with at most two decimals, for messages.
fn points(v: f64) -> String {
    let text = format!("{v:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// What cell `cell` of `spread` draws of its page at `(si, pi)`, in the coordinates of the page's
/// document spread: the page; the document bleed above, below and at the printer spread's outer
/// edges; and for perfect bound a strip past the edge at the spine, without the area of the other
/// pages of the document spread and never past the middle of the gap that creep leaves.
pub(super) fn cell_area(doc: &Document, opts: &BookletOptions, spread: &BookletSpread, cell: usize, (si, pi): (usize, usize)) -> Vec<Rect> {
    let Some(sp) = doc.spreads.get(si) else { return Vec::new() };
    let Some(page) = sp.pages.get(pi) else { return Vec::new() };
    let bleed = used_bleed(doc, &opts.pdf);
    let (l, r) = bleed_lr(page.side, bleed);
    let trim = page.bounds();
    let last = cell + 1 == spread.cells.len();
    let area = Rect::new(trim.x0 - if cell == 0 { l } else { 0.0 }, trim.y0 - bleed[0], trim.x1 + if last { r } else { 0.0 }, trim.y1 + bleed[1]);
    let toward = spread.shifts.first().copied().unwrap_or(0.0);
    let width = opts.bleed_between.min(opts.space_between / 2.0 - toward);
    if opts.kind != BookletKind::PerfectBound || width <= TOLERANCE {
        return vec![area];
    }
    let strip = if cell == 0 { Rect::new(trim.x1, area.y0, trim.x1 + width, area.y1) } else { Rect::new(trim.x0 - width, area.y0, trim.x0, area.y1) };
    let others = sp.pages.iter().enumerate().filter(|(i, _)| *i != pi);
    let free = others.fold(vec![strip], |free, (_, other)| cut(&free, other.bounds()));
    if free == [strip] {
        // One rectangle, so no seam shows at the page's edge.
        return vec![area.union(strip)];
    }
    std::iter::once(area).chain(free).collect()
}
