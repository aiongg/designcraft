use super::common::{tf, to_path};
use super::images::ImageContentCache;
use super::metadata::{date_time, export_time, file_info_metadata};
use super::*;

/// Export `doc` as PDF bytes.
pub fn export_pdf(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<Vec<u8>> {
    export_pdf_with_report(doc, cache, opts).map(|r| r.bytes)
}

/// One output page: a document page or a spread, in spread coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// The spread it shows (0-based).
    pub spread: usize,
    /// The document pages it shows (0-based), in the order the spread lists them.
    pub pages: Vec<usize>,
    /// The page, or the pages of the spread together: the TrimBox.
    pub trim: Rect,
    /// `trim` with the bleed the export draws: the BleedBox.
    pub bleed: Rect,
    /// `trim` with the slug area and the bleed, when the export includes the slug: what lies in it prints.
    pub slug: Option<Rect>,
    /// What the marks reach, when any is on.
    pub marks: Option<Rect>,
    /// The whole output page: the MediaBox.
    pub media: Rect,
    /// Page name(s) for the page-information mark.
    pub label: String,
}

impl Sheet {
    /// The part that page content is drawn in: the slug area when it is included, else the bleed.
    pub(crate) fn shown(&self) -> Rect {
        self.slug.unwrap_or(self.bleed)
    }

    /// Distance from the page to its marks: their offset, but never inside the bleed.
    pub fn mark_start(&self, marks: &crate::Marks) -> f64 {
        let (trim, bleed) = (self.trim, self.bleed);
        mark_start(marks, [trim.y0 - bleed.y0, bleed.y1 - trim.y1, trim.x0 - bleed.x0, bleed.x1 - trim.x1])
    }
}

/// How long a crop mark is, and how deep the band around the page that holds the marks.
pub(crate) const MARK_LEN: f64 = 18.0;

/// The longest side of a PDF page, in points (200 in).
const MAX_PAGE_SIDE: f64 = 14_400.0;

/// `r` grown on each side (top, bottom, left, right).
pub(super) fn outset(r: Rect, [top, bottom, left, right]: [f64; 4]) -> Rect {
    Rect::new(r.x0 - left, r.y0 - top, r.x1 + right, r.y1 + bottom)
}

/// Whether a layer's items go into the PDF.
pub fn layer_exported(layer: &designcraft_doc::Layer) -> bool {
    layer.visible && layer.printable
}

/// Whether an item and everything inside it go into the PDF, its layer aside.
pub fn item_exported(it: &Item) -> bool {
    !it.hidden && !it.nonprinting
}

/// The items PDF export draws inside `it`: every item pasted into a frame (a frame keeps the
/// states of a multi-state group converted to it, and draws them all), or a group's shown
/// children (only the active state of a multi-state object).
pub fn drawn_children(it: &Item) -> impl Iterator<Item = &Arc<Item>> {
    let nested = it.has_nested_items();
    it.children().iter().filter(move |_| nested).chain(it.shown_children().filter(move |_| !nested))
}

/// The parent pages' items that page `pi` of spread `si` shows, on exported layers, each with the
/// offset that moves it onto the page: the parent's bases first, then the parent. None when the
/// page hides parent items; the items the page overrides are left out (their overrides are the
/// spread's own items).
pub fn shown_parent_items(doc: &Document, si: usize, pi: usize) -> Vec<(Affine, &Arc<Item>)> {
    let Some(page) = doc.spreads.get(si).and_then(|sp| sp.pages.get(pi)).filter(|page| page.show_parent_items) else { return Vec::new() };
    // What the canvas hides: this page's overrides and those of the parent pages behind it.
    let overridden = doc.overridden_parent_items(SpreadRef::Doc(si), pi);
    let mut out = Vec::new();
    for (ppi, ppage) in doc.shown_parent_pages(SpreadRef::Doc(si), pi) {
        let Some(parent) = doc.parents.get(ppi) else { continue };
        let Some(ppg) = parent.pages.get(ppage) else { continue };
        let dx = page.x - ppg.x;
        for it in &parent.items {
            if overridden.contains(&it.id) || !doc.layer(it.layer).is_some_and(layer_exported) {
                continue;
            }
            // Parent items belong to the parent page they sit on.
            if parent.page_at_x(it.bounds().center().x) != Some(ppage) && parent.pages.len() > 1 {
                continue;
            }
            out.push((Affine::translate((dx, 0.0)), it));
        }
    }
    out
}

/// Every item of spread `si` that goes into the PDF, with its parent's transform: the items on
/// exported layers, leaving out hidden and non-printing items with everything inside them.
pub(crate) fn exported_items(doc: &Document, si: usize) -> Vec<(Affine, &Item)> {
    let Some(sp) = doc.spreads.get(si) else { return Vec::new() };
    let mut stack: Vec<(Affine, &Item)> =
        sp.items.iter().filter(|it| doc.layer(it.layer).is_some_and(layer_exported)).map(|it| (Affine::IDENTITY, &**it)).collect();
    let mut out = Vec::new();
    while let Some((xf, it)) = stack.pop() {
        if !item_exported(it) {
            continue;
        }
        stack.extend(it.shown_children().map(|c| (xf * it.xf, &**c)));
        out.push((xf, it));
    }
    out
}

/// Whether page `pi` of spread `si` prints nothing: no item of the spread and no parent item the
/// page shows, on an exported layer, neither hidden nor non-printing, paints anything on the page.
/// Painting is a fill or a stroke, a placed graphic, rules between text columns, or text that
/// shows ([`story_paints`]); an object that only partly lies on the page counts. The text isn't
/// composed here, so every frame of a story that paints counts. Guides and marks don't count. True
/// for a page that doesn't exist. For an export with another [`ExportScope`](crate::ExportScope),
/// ask about the document that scope makes.
pub fn page_is_blank(doc: &Document, si: usize, pi: usize) -> bool {
    let Some(sp) = doc.spreads.get(si) else { return true };
    let Some(page) = sp.pages.get(pi) else { return true };
    let own = sp.items.iter().filter(|it| doc.layer(it.layer).is_some_and(layer_exported)).map(|it| (Affine::IDENTITY, it));
    !shown_parent_items(doc, si, pi).into_iter().chain(own).any(|(xf, it)| paints_on(doc, it, xf, page.bounds(), 0))
}

/// Whether `it` under `parent`, or an item in it, paints anything inside `area` (spread space).
fn paints_on(doc: &Document, it: &Item, parent: Affine, area: Rect, depth: usize) -> bool {
    // The writer draws nothing nested deeper either.
    if depth >= 64 || !item_exported(it) {
        return false;
    }
    let xf = parent * it.xf;
    if it.is_group() {
        return drawn_children(it).any(|child| paints_on(doc, child, xf, area, depth + 1));
    }
    // Areas that only touch don't count, but a line, which has no area, does.
    let meets = |a: Rect, b: Rect| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    let frame = parent.transform_rect_bbox(it.bounds());
    let paints = !it.fill.is_none()
        || !it.stroke.is_none()
        || match &it.content {
            Content::Graphic(_) => true,
            Content::Text(t) => t.options.column_rule || doc.stories.get(&t.story).is_some_and(|st| story_paints(doc, st)),
            Content::Unassigned | Content::Group { .. } => false,
        };
    if paints {
        let stroke = if it.stroke.is_none() {
            0.0
        } else if it.stroke.start != designcraft_doc::Arrowhead::None || it.stroke.end != designcraft_doc::Arrowhead::None {
            it.stroke.extent()
        } else {
            match it.stroke.align {
                StrokeAlign::Inside => 0.0,
                StrokeAlign::Center => it.stroke.weight / 2.0,
                StrokeAlign::Outside => it.stroke.weight,
            }
        };
        let shadow = &it.effects.drop_shadow;
        let grow = stroke + if shadow.on { shadow.distance.abs() + shadow.size.abs() } else { 0.0 };
        if meets(frame.inflate(grow, grow), area) {
            return true;
        }
    }
    // Items pasted into a frame show only inside it.
    it.has_nested_items() && meets(frame, area) && drawn_children(it).any(|child| paints_on(doc, child, xf, area.intersect(frame), depth + 1))
}

/// Whether story `st` paints anything: a visible character; a paragraph with a rule, shading, a
/// border, a list, or a tab before a leader; or a run of spaces that is underlined, struck through or
/// annotated. What only composing the text could settle counts as painting: any table, and spaces in a
/// paragraph whose nested, line or GREP styles may format them.
fn story_paints(doc: &Document, st: &designcraft_doc::Story) -> bool {
    if st.text.chars().any(shows) {
        return true;
    }
    let plain = designcraft_doc::ParaFormat::default();
    let mut paragraphs = Vec::with_capacity(st.paras.len());
    for (i, range) in st.para_ranges().into_iter().enumerate() {
        let (para, chars) = doc.styles.resolve_para(st.paras.get(i).unwrap_or(&plain));
        if paragraph_paints(&para, st.text.get(range.clone()).unwrap_or_default()) {
            return true;
        }
        paragraphs.push((range, chars));
    }
    // The runs and the paragraphs both cover the text in order.
    let (mut start, mut at) = (0usize, 0usize);
    for run in &st.chars {
        let end = start.saturating_add(run.len);
        while let Some((range, base)) = paragraphs.get(at).filter(|(range, _)| range.start < end) {
            if range.end > start {
                let chars = doc.styles.resolve_char(base, &run.format);
                if chars.underline || chars.strikethrough || chars.kenten || !chars.ruby.is_empty() {
                    return true;
                }
            }
            if range.end >= end {
                break;
            }
            at += 1;
        }
        start = end;
    }
    false
}

/// Whether a paragraph with these attributes paints around `text`, which has no visible character.
fn paragraph_paints(para: &designcraft_doc::ParaProps, text: &str) -> bool {
    let tab = |c: char| c == '\t' || c == designcraft_doc::story::RIGHT_INDENT_TAB;
    let styled = !para.nested_styles.is_empty() || !para.nested_line_styles.is_empty() || !para.grep_styles.is_empty();
    para.rule_above.on
        || para.rule_below.on
        || (para.shading_on && !para.shading_nonprinting)
        || para.border_on
        || para.list_type != designcraft_doc::ListType::None
        || (styled && !text.is_empty())
        || (text.chars().any(tab) && para.tabs.iter().any(|stop| stop.leader.chars().any(shows)))
}

/// Whether a character of story text prints: not a space, a tab, a break or a marker that only
/// shows on screen.
fn shows(c: char) -> bool {
    use designcraft_doc::story as st;
    !c.is_whitespace()
        && !matches!(
            c,
            st::COLUMN_BREAK
                | st::FRAME_BREAK
                | st::PAGE_BREAK
                | st::ODD_PAGE_BREAK
                | st::EVEN_PAGE_BREAK
                | st::INDENT_HERE
                | st::RIGHT_INDENT_TAB
                | designcraft_doc::index::INDEX_MARK
                | designcraft_doc::xref::ANCHOR_MARK
                | designcraft_doc::endnotes::NOTE_MARK
        )
}

pub(super) fn bleed_lr(side: PageSide, b: [f64; 4]) -> (f64, f64) {
    // Bleed is top, bottom, inside, outside; single-sided pages read inside as left.
    if side == PageSide::Left { (b[3], b[2]) } else { (b[2], b[3]) }
}

/// The spread each exported PDF page shows (in page order).
pub fn sheet_spreads(doc: &Document, opts: &PdfOptions) -> Vec<usize> {
    page_sheets(doc, opts).map(|v| v.iter().map(|s| s.spread).collect()).unwrap_or_default()
}

/// The output pages an export of `doc` with `opts` writes, in order, with their boxes. The export itself takes them from
/// here, so what is worked out from them agrees with the PDF.
pub fn page_sheets(doc: &Document, opts: &PdfOptions) -> Result<Vec<Sheet>> {
    let count = doc.page_count();
    let pages: Vec<usize> = match &opts.pages {
        Some(v) => v.clone(),
        None => (0..count).collect(),
    };
    if pages.is_empty() {
        return Err(PdfError::NoPages);
    }
    if let Some(bad) = pages.iter().find(|p| **p >= count) {
        return Err(PdfError::BadPage(bad.saturating_add(1)));
    }
    let b = used_bleed(doc, opts);
    let slug = opts.slug_amounts(doc);
    let mut out: Vec<Sheet> = Vec::new();
    let mut seen_spreads: Vec<usize> = Vec::new();
    for abs in pages {
        let (si, pi) = doc.page_loc(abs).ok_or(PdfError::BadPage(abs.saturating_add(1)))?;
        let sp: &Spread = &doc.spreads[si];
        // The sides of the pages at the left and right edges: inside and outside amounts follow them.
        let (pages, trim, left_side, right_side, label) = if opts.spreads {
            if seen_spreads.contains(&si) {
                continue;
            }
            seen_spreads.push(si);
            let first = doc.first_page_of_spread(si);
            // The outer edges by position: a right-to-left spread lists its right page first.
            let outer = sp.outer_page_indices();
            let left = outer.and_then(|(l, _)| sp.pages.get(l)).map_or(PageSide::Single, |p| p.side);
            let right = outer.and_then(|(_, r)| sp.pages.get(r)).map_or(PageSide::Single, |p| p.side);
            let pages: Vec<usize> = (first..first + sp.pages.len()).collect();
            let names: Vec<String> = pages.iter().map(|&page| doc.page_name(page)).collect();
            (pages, sp.bounds(), left, right, names.join("–"))
        } else {
            let p = &sp.pages[pi];
            (vec![abs], p.bounds(), p.side, p.side, doc.page_name(abs))
        };
        let by_side = |amounts: [f64; 4]| [amounts[0], amounts[1], bleed_lr(left_side, amounts).0, bleed_lr(right_side, amounts).1];
        let (bleed, slug) = (by_side(b), slug.map(by_side));
        let media = outset(trim, crate::marks::print_margins(&opts.marks, bleed, slug));
        if media != trim && media.width().max(media.height()) > MAX_PAGE_SIDE {
            return Err(PdfError::PageTooLarge);
        }
        out.push(Sheet {
            spread: si,
            pages,
            trim,
            bleed: outset(trim, bleed),
            slug: slug.map(|slug| outset(trim, slug).union(outset(trim, bleed))),
            marks: marks_extent(&opts.marks, trim, bleed),
            media,
            label,
        });
    }
    Ok(out)
}

/// The bleed this export draws around a page (top, bottom, inside, outside): the document's, its
/// own, or none.
pub(crate) fn used_bleed(doc: &Document, opts: &PdfOptions) -> [f64; 4] {
    opts.bleed_amounts(doc)
}

/// Distance from the trim edge where marks start: the offset, but never inside the bleed.
pub(crate) fn mark_start(marks: &crate::Marks, bleed: [f64; 4]) -> f64 {
    bleed.iter().copied().fold(marks.offset.max(0.0), f64::max)
}

/// What `marks` reach around `trim`, none without a mark. `bleed` is on each side of the trim, in any order.
pub(crate) fn marks_extent(marks: &crate::Marks, trim: Rect, bleed: [f64; 4]) -> Option<Rect> {
    let reach = mark_start(marks, bleed) + MARK_LEN;
    marks.any().then(|| trim.inflate(reach, reach))
}

/// Whether an export is CMYK print output: transparency blends in CMYK, in the document's CMYK
/// working space or the Output destination when converting (which PDF/X also carries as its
/// output intent). True when the document blends in CMYK, in PDF/X, and with an Output colour
/// conversion to CMYK; RGB exports ([`crate::rgb_output`]: PDF/A, sRGB Output) are not.
pub fn print_color(doc: &Document, opts: &PdfOptions) -> bool {
    !crate::rgb_output(opts)
        && (doc.settings.blend_space == designcraft_doc::BlendSpace::Cmyk
            || opts.standard.is_pdfx()
            || opts.output.conversion != crate::ColorConversion::None)
}

/// The warning for a CMYK profile that couldn't be written (`warning`), which for a converting
/// export says that the colours are still for the destination.
pub(super) fn destination_warning(warning: Option<String>, to_cmyk: Option<&crate::color_out::CmykConverter>) -> Option<String> {
    match (warning, to_cmyk) {
        (Some(_), Some(conv)) => Some(format!(
            "Output: the profile of the destination `{}` couldn't be written to the PDF, so the file names Coated FOGRA39 while its colours are for the destination",
            conv.destination().settings().cmyk
        )),
        (warning, _) => warning,
    }
}

/// Like [`export_pdf`], also returning warnings about approximated or dropped features. Colours
/// are written in `doc`'s own colour context (its profiles and intents over the working settings),
/// whichever document is shown.
pub fn export_pdf_with_report(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<ExportReport> {
    if let Some(black) = opts.text_black {
        let (doc, cache) = crate::text_as_black(doc, cache, black);
        return export_pdf_with_report(&doc, &cache, &PdfOptions { text_black: None, ..opts.clone() });
    }
    let scoped = opts.scope.document(doc);
    let mut cms = designcraft_color::cms::for_document(&doc.color_profiles);
    if let Some(intent) = opts.conversion_intent {
        let settings = designcraft_color::cms::ColorSettings { intent, image_intent: Some(intent), ..cms.settings().clone() };
        cms = std::sync::Arc::new(designcraft_color::cms::Cms::new(&settings).map_err(|e| PdfError::Write(e.to_string()))?);
    }
    write::guard(|| export_pdf_with_report_inner(&scoped, cache, opts, &cms))
}

/// [`export_pdf_with_report`] with the colour settings of `cms` for the print output, rather than
/// the process-wide ones other tests share.
#[cfg(test)]
pub(crate) fn export_pdf_with_cms(doc: &Document, cache: &Cache, opts: &PdfOptions, cms: &designcraft_color::cms::Cms) -> Result<ExportReport> {
    write::guard(|| export_pdf_with_report_inner(doc, cache, opts, cms))
}

/// Whether a PDF of this standard gets its form fields (`add_form_fields` leaves them out of
/// PDF/X and PDF/A).
pub(crate) fn form_fields_exported(standard: Standard) -> bool {
    !matches!(standard, Standard::PdfX4 | Standard::PdfX1a | Standard::PdfA2b)
}

/// Whether buttons carry their actions as push-button fields with event actions: an interactive
/// PDF of a standard that takes form fields. Otherwise a button keeps one link annotation.
pub(crate) fn buttons_interactive(opts: &PdfOptions) -> bool {
    opts.media && form_fields_exported(opts.standard)
}

/// Form fields (Buttons and Forms) and, for interactive PDF, video and sound; not in PDF/X
/// or PDF/A: this update comes after krilla's validator ran, and its NeedAppearances fields and
/// Screen annotations aren't allowed in PDF/A.
///
/// `interactive`: buttons become push-button fields (see [`buttons_interactive`]).
///
/// False when fields were left out because the written file's structure couldn't be read, so the
/// frames whose text stood in for their widgets must be drawn again, and buttons written as links.
fn add_form_fields(
    bytes: &mut Vec<u8>,
    warnings: &mut Vec<String>,
    doc: &Document,
    cache: &Cache,
    sheets: &[Sheet],
    opts: &PdfOptions,
    interactive: bool,
) -> bool {
    let fields = if opts.form_fields { crate::forms::collect(doc, sheets) } else { Vec::new() };
    let media = if opts.media { crate::forms::collect_media(doc, sheets) } else { Vec::new() };
    let buttons = interactive && crate::forms::actions::any(doc, sheets);
    // The button pass also hides the widgets of form fields that start hidden.
    let actions = buttons || (interactive && crate::forms::actions::any_hidden_field(doc, sheets));
    if fields.is_empty() && media.is_empty() && !buttons {
        return true;
    }
    if !form_fields_exported(opts.standard) {
        warnings.push(format!("{}: form fields and media were left out", opts.standard.label()));
        return true;
    }
    match crate::forms::add_fields(&*bytes, &fields, &media) {
        Some((b, widgets)) => {
            *bytes = b;
            if actions {
                let placed: Vec<_> = crate::forms::field_ids(doc, sheets)
                    .into_iter()
                    .zip(&fields)
                    .zip(widgets)
                    .filter_map(|((id, f), w)| Some((id, f.0, w?)))
                    .collect();
                match crate::forms::actions::add(bytes, doc, cache, sheets, &placed) {
                    Some(b) => *bytes = b,
                    // The pages drew buttons with no link and their targets behind optional content:
                    // the export is redone with links, and that pass warns.
                    None => return false,
                }
            }
            true
        }
        None => {
            let what = if buttons { "form fields, media and button actions" } else { "form fields and media" };
            warnings.push(format!("{what} couldn't be added to this PDF"));
            // Media alone leaves no frame text behind, so only fields need the export redone; so do
            // buttons, which got no link and whose hidden targets sit behind optional content.
            fields.is_empty() && !buttons
        }
    }
}

fn export_pdf_with_report_inner(doc: &Document, cache: &Cache, opts: &PdfOptions, cms: &designcraft_color::cms::Cms) -> Result<ExportReport> {
    let placeholders = opts.placeholder_graphics.then(|| doc.with_placeholder_graphics());
    export_with_form_fields(placeholders.as_ref().unwrap_or(doc), cache, opts, cms, true)
}

/// The optional content groups of the items buttons show or hide, made before the pages draw them,
/// and every text anchor as a named destination, so jumps from other files resolve; where names
/// repeat, the earliest page wins.
fn add_button_targets(
    pdf: &mut krilla::Document,
    doc: &Document,
    cache: &Cache,
    sheets: &[Sheet],
) -> HashMap<designcraft_doc::ItemId, krilla::optional_content::OcgId> {
    let mut groups = HashMap::new();
    for (id, visible) in crate::forms::actions::show_groups(doc, sheets) {
        groups.insert(id, pdf.add_optional_content_group(crate::forms::actions::show_group_name(id), visible));
    }
    let index = cache.xref_index(doc);
    let mut anchors: Vec<(usize, &str)> = doc
        .stories
        .values()
        .flat_map(|st| st.anchors.iter())
        .filter(|a| !a.name.is_empty())
        .filter_map(|a| Some((crate::links::sheet_of_page(doc, sheets, index.page_index(a.id)?)?, a.name.as_str())))
        .collect();
    anchors.sort_by_key(|(i, _)| *i);
    for (i, name) in anchors {
        let dest = krilla::destination::XyzDestination::new(i, krilla::geom::Point::from_xy(0.0, 0.0));
        // A repeated name keeps its first destination.
        let _ = pdf.register_named_destination(krilla::destination::NamedDestination::new(name.to_string(), dest));
    }
    groups
}

/// One warning per item of the exported pages that starts hidden until triggered with no action in
/// an interactive PDF able to show it.
fn never_shown_warnings(doc: &Document, sheets: &[Sheet]) -> Vec<String> {
    crate::forms::actions::never_shown(doc, sheets)
        .into_iter()
        .map(|it| {
            let name = if it.name.is_empty() { format!("Object {}", it.id.0) } else { it.name.clone() };
            format!("\"{name}\" is hidden until triggered, but no action in this PDF shows it")
        })
        .collect()
}

/// One warning per item that starts hidden until triggered but that an interactive PDF draws
/// visible: each item [`Exporter::visit_drawn`] visits on `sheets` that starts hidden and is drawn
/// neither in a show/hide group of its own nor inside an item whose group starts off. Groups are
/// made only for the spreads' own items, so this is an item on a parent page, anchored in text or
/// in a state a frame draws with the rest.
fn never_hidden_warnings(ex: &mut Exporter, doc: &Document, sheets: &[Sheet]) -> Vec<String> {
    let starts_off: std::collections::HashSet<designcraft_doc::ItemId> =
        crate::forms::actions::show_groups(doc, sheets).into_iter().filter(|&(_, visible)| !visible).map(|(id, _)| id).collect();
    let views: Vec<(usize, Rect)> = sheets.iter().map(|sh| (sh.spread, sh.shown())).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    ex.visit_drawn(&views, &mut |drawn| {
        let super::walk::Drawn::Item(it, _, outer) = drawn else { return };
        if crate::forms::actions::starts_hidden(it)
            && !starts_off.contains(&it.id)
            && !outer.iter().any(|id| starts_off.contains(id))
            && seen.insert(it.id)
        {
            let name = if it.name.is_empty() { format!("Object {}", it.id.0) } else { it.name.clone() };
            out.push(format!("\"{name}\" is hidden until triggered, but this PDF can't hide it where it is drawn, so it shows"));
        }
    });
    out
}

/// The warning for the button actions a PDF without push-button fields leaves out, if any.
/// `failed`: the PDF was to be interactive, but its fields couldn't be added.
fn left_out_warning(doc: &Document, sheets: &[Sheet], opts: &PdfOptions, failed: bool) -> Option<String> {
    let n = crate::forms::actions::left_out(doc, sheets);
    if failed {
        return crate::forms::actions::any(doc, sheets).then(|| {
            let lost = if n > 0 { format!(", and {n} button actions were left out") } else { String::new() };
            format!("button actions couldn't be added to this PDF: each button keeps at most one link{lost}")
        });
    }
    (n > 0).then(|| {
        if form_fields_exported(opts.standard) {
            format!("{n} button actions were left out: only an interactive PDF carries them")
        } else {
            format!("{}: {n} button actions were left out", opts.standard.label())
        }
    })
}

/// The converter to the Output's CMYK destination, or `None` when the export keeps its colours or
/// writes RGB (`srgb`: the destination is sRGB). A conversion the standard rules out is left out,
/// with a warning.
fn output_converter(
    opts: &PdfOptions,
    cms: &designcraft_color::cms::Cms,
    srgb: bool,
    warnings: &mut Vec<String>,
) -> Result<Option<std::sync::Arc<crate::color_out::CmykConverter>>> {
    match opts.standard {
        Standard::PdfA2b if opts.output.conversion != crate::ColorConversion::None && !srgb => {
            warnings.push("PDF/A: Output colour conversion was left out (PDF/A exports are RGB)".to_string());
            Ok(None)
        }
        Standard::PdfA2b => Ok(None),
        s if srgb => {
            if s.is_pdfx() {
                warnings.push(format!("{}: the sRGB destination was left out (PDF/X output is CMYK)", s.label()));
            }
            Ok(None)
        }
        _ => crate::color_out::CmykConverter::with_source(&opts.output, std::sync::Arc::new(cms.clone())),
    }
}

/// `hide_field_text`: leave a form-field frame's text out of the page for its widget, and draw it
/// instead when the fields can't be added (the export is redone once without this). The redo
/// also writes buttons as links, without push-button fields or show/hide groups.
fn export_with_form_fields(
    doc: &Document,
    cache: &Cache,
    opts: &PdfOptions,
    cms: &designcraft_color::cms::Cms,
    hide_field_text: bool,
) -> Result<ExportReport> {
    crate::check_compression(&opts.compression)?;
    crate::check_output(&opts.output)?;
    let sheets = page_sheets(doc, opts)?;
    let (version, archival) = match opts.standard {
        Standard::None => (PdfVersion::Pdf17, None),
        // PDF/X-1a starts as the PDF/X-4 print file, then is flattened.
        Standard::PdfX4 | Standard::PdfX1a => (PdfVersion::Pdf16, None),
        Standard::PdfA2b => (PdfVersion::Pdf17, Some(Archival::A2_B)),
    };
    let configuration = write::configuration(version, archival)?;
    let mut warnings = Vec::new();
    // Output: colour conversion to a CMYK destination; PDF/A stays RGB. Into sRGB the export
    // writes RGB only (`rgb_only`), which PDF/X can't be.
    let srgb = crate::srgb_destination(&opts.output);
    let to_cmyk = output_converter(opts, cms, srgb, &mut warnings)?;
    let mut x1a_process = None;
    let (base, cmyk_icc) = if print_color(doc, opts) {
        // An output intent only for PDF/X, as in InDesign; a converting export blends in, and
        // names as its output intent, the destination.
        let intent_cms = to_cmyk.as_ref().map_or(cms, |conv| conv.destination());
        let (settings, icc, warning) = crate::pdfx::print_settings_and_profile_with(intent_cms, opts.standard.is_pdfx())?;
        // The profile written then no longer names the space the colours were converted for.
        let warning = destination_warning(warning, to_cmyk.as_deref());
        // Without an Output conversion only: the converter turns every RGB colour into the
        // destination's CMYK itself, from the same display RGB, intent and black point compensation.
        if opts.standard == Standard::PdfX1a && to_cmyk.is_none() {
            let profile = crate::pdfx::output_profile(intent_cms, warning.is_some());
            let colors = intent_cms.settings();
            x1a_process = crate::pdfx1a::ProcessConversion::new(&profile, colors.intent, colors.bpc);
        }
        warnings.extend(warning);
        let pdfx_version = (opts.standard == Standard::PdfX4).then(|| "PDF/X-4".to_string());
        (krilla::SerializeSettings { pdfx_version, ..settings }, Some(icc))
    } else {
        (krilla::SerializeSettings::default(), None)
    };
    let settings = krilla::SerializeSettings { compress_content_streams: opts.compress, configuration, ..base };
    let title = opts.title.clone().unwrap_or_else(|| doc.title.clone());
    let created = opts.created.or_else(export_time);
    let metadata = Metadata { created: created.map(date_time), ..file_info_metadata(doc, opts.title.as_deref(), opts.author.as_deref()) };
    let display_doc_title = metadata.title.as_deref().is_some_and(|title| !title.trim().is_empty());
    let mut writer = Writer::new(settings, metadata);
    let pdf = writer.document_mut();

    let mut ex = Exporter {
        drawing_items: Vec::new(),
        inks: crate::inks::ink_set(doc),
        doc,
        cache,
        composed: HashMap::new(),
        opts,
        field_items: if hide_field_text && opts.form_fields && form_fields_exported(opts.standard) {
            crate::forms::field_items(doc, &sheets)
        } else {
            Default::default()
        },
        clip: Rect::ZERO,
        warnings,
        images: HashMap::new(),
        outputs: HashMap::new(),
        images_by_content: ImageContentCache::default(),
        placed_widths: HashMap::new(),
        #[cfg(test)]
        image_conversions: 0,
        pdfs: HashMap::new(),
        drawn_pdfs: Vec::new(),
        variants: HashMap::new(),
        kept_layers: HashMap::new(),
        has_optional_content: false,
        show_groups: HashMap::new(),
        #[cfg(test)]
        pdf_preparations: 0,
        layer_error: None,
        version,
        too_new: Vec::new(),
        svgs: HashMap::new(),
        fonts: HashMap::new(),
        reverse_cmaps: HashMap::new(),
        used_fonts: HashMap::new(),
        rgb_only: crate::rgb_output(opts),
        srgb: srgb && crate::rgb_output(opts),
        to_cmyk,
        x1a_process,
        cms: std::sync::Arc::new(cms.clone()),
        tags: Vec::new(),
        story_tags: HashMap::new(),
        tag_story: None,
        tag_through: false,
        tag_anchor: None,
        anchored_tags: std::collections::BTreeMap::new(),
        text_area: None,
        para_tags: HashMap::new(),
    };
    let views: Vec<(usize, Rect)> = sheets.iter().map(|sh| (sh.spread, sh.shown())).collect();
    ex.placed_widths = ex.placed_widths_on(&views);
    if archival.is_some() {
        ex.warn("PDF/A: CMYK colours were converted to RGB (no CMYK output intent profile is available yet)");
    }
    if let Some(o) = crate::links::outline(doc, &sheets) {
        pdf.set_outline(o);
    }
    // The redo after the fields couldn't be added writes buttons as links.
    let interactive = buttons_interactive(opts) && hide_field_text;
    if interactive {
        ex.show_groups = add_button_targets(pdf, doc, cache, &sheets);
    }
    // Link annotations on tagged text by (story, paragraph), for the structure tree.
    let mut link_tags: HashMap<(designcraft_doc::StoryId, usize), Vec<Identifier>> = HashMap::new();
    let mut subset_fallbacks = Vec::new();
    for (sheet_idx, sh) in sheets.iter().enumerate() {
        let size = Size::from_wh(sh.media.width().max(1.0) as f32, sh.media.height().max(1.0) as f32).ok_or(PdfError::NoPages)?;
        let local = |r: Rect| {
            krilla::geom::Rect::from_ltrb(
                (r.x0 - sh.media.x0) as f32,
                (r.y0 - sh.media.y0) as f32,
                (r.x1 - sh.media.x0) as f32,
                (r.y1 - sh.media.y0) as f32,
            )
        };
        let settings = PageSettings::new(size).with_trim_box(local(sh.trim)).with_bleed_box(local(sh.bleed));
        let mut page = pdf.start_page_with(settings);
        let mut s = page.surface();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        unwind_tests::inject(&mut s);
        s.push_transform(&tf(Affine::translate(-sh.media.origin().to_vec2())));
        ex.clip = sh.shown();
        if let Some(clip) = to_path(&sh.shown().to_path(0.1)) {
            s.push_clip_path(&clip, &FillRule::NonZero);
            ex.spread(&mut s, sh.spread);
            s.pop();
        }
        if opts.tagged {
            s.start_tagged(ContentTag::Artifact(Artifact::new(ArtifactType::Page, None)));
        }
        let first = doc.first_page_of_spread(sh.spread);
        for page in &sh.pages {
            ex.guides(&mut s, sh.spread, page.saturating_sub(first));
        }
        ex.marks(&mut s, sh, &title, created);
        // Every glyph the pages use is drawn by now.
        if sheet_idx + 1 == sheets.len() {
            subset_fallbacks = ex.complete_fonts(&mut s);
        }
        if opts.tagged {
            s.end_tagged();
        }
        s.pop();
        s.finish();
        let (plain, linked) = crate::links::annotations(doc, cache, &sheets, sheet_idx, interactive);
        for a in plain {
            page.add_annotation(a);
        }
        for (a, key) in linked {
            if opts.tagged && ex.story_tags.contains_key(&key.0) {
                link_tags.entry(key).or_default().push(page.add_tagged_annotation(a));
            } else {
                page.add_annotation(a);
            }
        }
        page.finish();
    }
    if opts.tagged {
        pdf.set_tag_tree(ex.tag_tree(link_tags));
    }
    let button_warnings: Vec<String> = if interactive {
        never_shown_warnings(doc, &sheets).into_iter().chain(never_hidden_warnings(&mut ex, doc, &sheets)).collect()
    } else {
        left_out_warning(doc, &sheets, opts, buttons_interactive(opts)).into_iter().collect()
    };
    ex.warn_kept_inks();
    ex.check_placed_versions()?;
    if let Some(error) = ex.layer_error {
        return Err(error);
    }
    let mut bytes = writer.finish().map_err(PdfError::from)?;
    let mut warnings = ex.warnings;
    if ex.has_optional_content {
        bytes = crate::optional_content::register(&bytes)?;
    }
    let added = add_form_fields(&mut bytes, &mut warnings, doc, cache, &sheets, opts, interactive);
    warnings.extend(button_warnings);
    if !added && hide_field_text {
        // The field frames' text was left out for widgets that never arrived: export again with it
        // drawn, so the page shows the text rather than nothing (#2810).
        return export_with_form_fields(doc, cache, opts, cms, false);
    }
    if opts.standard == Standard::PdfX4 {
        // The XMP dates krilla doesn't write, then check the result after DefaultCMYK is attached.
        match crate::pdfx::make_pdfx4(&bytes, created) {
            Some(b) => bytes = b,
            None => warnings.push("PDF/X-4: the XMP metadata date couldn't be added".into()),
        }
    }
    bytes = crate::default_cmyk::attach(bytes, cmyk_icc.as_deref(), cms, opts.standard, &mut warnings)?;
    if opts.standard == Standard::PdfX4 {
        for issue in crate::pdfx::check_pdfx4(&bytes) {
            warnings.push(format!("PDF/X-4: {issue}"));
        }
    }
    if opts.standard == Standard::PdfX1a {
        bytes = crate::pdfx1a::flatten_x1a(&bytes, opts.flatten_dpi, &page_graphics(doc, &sheets), &mut warnings)?;
    }
    if display_doc_title {
        // Apply after standard conversion too: PDF/X-1a writes a new catalog when flattening.
        match crate::transitions::display_document_title(&bytes) {
            Some(b) => bytes = b,
            None => warnings.push("the PDF document title viewer preference couldn't be set".into()),
        }
    }
    warnings.dedup();
    Ok(ExportReport { bytes, pages: sheets.len(), warnings, subset_fallbacks })
}

/// Each sheet's name and the names of the graphics placed on it, for PDF/X-1a's errors.
fn page_graphics(doc: &Document, sheets: &[Sheet]) -> Vec<crate::pdfx1a::PageGraphics> {
    sheets
        .iter()
        .map(|sh| {
            let mut graphics: Vec<String> = Vec::new();
            for (xf, it) in exported_items(doc, sh.spread) {
                let Some(asset) = it.graphic().and_then(|g| doc.assets.get(&g.asset)) else { continue };
                let shown = xf.transform_rect_bbox(it.bounds()).intersect(sh.media);
                if shown.width() > 0.0 && shown.height() > 0.0 && !graphics.contains(&asset.name) {
                    graphics.push(asset.name.clone());
                }
            }
            crate::pdfx1a::PageGraphics { label: sh.label.clone(), graphics }
        })
        .collect()
}

/// `data` with its `%PDF-x.y` header (within the first 1024 bytes, where readers look for it)
/// changed from `from` to `to`, both the same length. `None` when the header isn't `from`.
pub(super) fn relabel_pdf_header(data: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    if from.len() != to.len() {
        return None;
    }
    let head = data.get(..data.len().min(1024))?;
    let at = head.windows(from.len()).position(|w| w == from)?;
    let mut out = data.to_vec();
    out.get_mut(at..at + to.len())?.copy_from_slice(to);
    Some(out)
}

/// `data` with every `/Version /1.7` changed to `/Version /1.6` in place, so the xref offsets
/// hold. The catalog's `/Version` wins over the header (TCPDF writes both), so relabelling the
/// header alone leaves the file a PDF 1.7. A catalog inside a compressed object stream is left as
/// it is, and the version check still names the file.
pub(super) fn relabel_catalog_version(mut data: Vec<u8>) -> Vec<u8> {
    const KEY: &[u8] = b"/Version";
    let mut from = 0;
    while let Some(at) = data.get(from..).and_then(|rest| rest.windows(KEY.len()).position(|w| w == KEY)) {
        let mut i = from + at + KEY.len();
        while data.get(i).is_some_and(|b| b" \t\r\n\x0c\0".contains(b)) {
            i += 1;
        }
        let ends = data.get(i + 4).is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'.');
        if data.get(i..i + 4) == Some(b"/1.7".as_slice())
            && ends
            && let Some(b) = data.get_mut(i + 3)
        {
            *b = b'6';
        }
        from = i;
    }
    data
}
