//! `file.printSummary`: every setting a print job would run with, as lines to read, grouped as the
//! Print dialog's sections are. Nothing is exported or sent.
//!
//! A section's lines come from one `lines_<section>` function, listed in [`GROUPS`]; a setting added
//! to `file.print` adds its line to the function of its section.

use std::sync::Arc;

use designcraft_doc::{Document, FlattenerSettings};
use designcraft_geom::{Unit, format_measure};
use designcraft_pdf::{MarkStyle, PageSheet, PdfOptions, Slug, mark_warnings, page_sheets};
use serde_json::{Value, json};

use super::color::{self, ColorMode, ColorPlan, Handling, PageColors, Pictures};
use super::graphics::{Fonts, SendData};
use super::paper::{Ask, SheetKeys, Sheets};
use super::pdf_file::{PRINTER_KEYS, PdfFile};
use super::presets::Named;
use super::selection::{self, Jobs};
use super::separation::{JobInk, Pages};
use super::{PageOrder, bitmap, bool_opt, build_job, driver, groups, image_quality, ink_notes, run};
use crate::cmd::{export, str_param};
use crate::trapping::effective;
use crate::{Result, Session};

/// One line: a stable key, its label and its value. Both texts are English, with lengths in the
/// document's ruler unit; the interface translates them, except a value that is a name.
pub(super) struct Line {
    key: &'static str,
    label: &'static str,
    value: String,
    /// The value is a name from outside the app's own texts (a printer, a layout, a profile), which
    /// may read like one of them.
    name: bool,
}

impl Line {
    pub(super) fn new(key: &'static str, label: &'static str, value: impl Into<String>) -> Self {
        Self { key, label, value: value.into(), name: false }
    }

    /// A line whose value is a name: see [`Line::name`].
    pub(super) fn named(key: &'static str, label: &'static str, value: impl Into<String>) -> Self {
        Self { name: true, ..Self::new(key, label, value) }
    }

    /// [`Line::named`] for a `name` that is there, else [`Line::new`] with our own words for none.
    pub(super) fn named_or(key: &'static str, label: &'static str, name: Option<&str>, none: &str) -> Self {
        name.filter(|name| !name.is_empty()).map_or_else(|| Self::new(key, label, none), |name| Self::named(key, label, name))
    }

    fn to_json(&self) -> Value {
        let mut line = json!({"key": self.key, "label": self.label, "value": self.value});
        if self.name {
            line["name"] = json!(true);
        }
        line
    }

    pub(super) fn on_off(key: &'static str, label: &'static str, on: bool) -> Self {
        Self::new(key, label, if on { "On" } else { "Off" })
    }
}

/// The job the lines describe, read as `file.print` reads it.
pub(super) struct SummaryCx<'a> {
    pub(super) doc: &'a Arc<Document>,
    /// The parameters as given, before stored settings and page names are resolved.
    pub(super) given: &'a Value,
    /// The parameters the job runs with.
    pub(super) params: &'a Value,
    pub(super) opts: &'a PdfOptions,
    pub(super) colors: &'a ColorPlan,
    pub(super) checked: &'a run::Checked,
    /// The inks of its separations, with what the job sets for them.
    pub(super) inks: &'a [JobInk],
    /// What `flatten` resolves to: the name to report and the settings.
    pub(super) flatten: Option<&'a (String, FlattenerSettings)>,
    pub(super) order: &'a PageOrder,
    pub(super) job: &'a craft_print::Job,
    /// The file the job is saved to instead of printed, if it is.
    pub(super) file: Option<&'a PdfFile>,
    /// The paper and how the pages go on it.
    pub(super) keys: &'a SheetKeys,
    pub(super) jobs: &'a Jobs,
    /// The documents of a book, of which `doc` is the first to print.
    pub(super) book: Option<BookFacts>,
    /// The PDF pages of the jobs together: a spread is one when spreads print. Of a book, those of `doc`.
    pub(super) sheets: &'a [PageSheet],
    /// How many sheets of paper they take, where that needs no answer of the printer, and what the user should know of them,
    /// when the engine makes them.
    pub(super) laid: Option<(Option<usize>, Vec<String>)>,
}

/// What a print of a book has besides its first document.
#[cfg_attr(target_arch = "wasm32", expect(dead_code, reason = "the web build has no files to print a book from"))]
pub(super) struct BookFacts {
    /// How many documents print.
    pub(super) documents: usize,
    /// How many PDF pages their jobs have together.
    pub(super) sheets: usize,
    /// Every one of them has a bleed set.
    pub(super) bleed: bool,
}

impl SummaryCx<'_> {
    /// `points` in the document's ruler unit.
    pub(super) fn measure(&self, points: f64) -> String {
        format_measure(points, self.doc.settings.horizontal_units)
    }
}

type Lines = fn(&SummaryCx<'_>) -> Result<Vec<Line>>;

/// The groups in order: the dialog's section id, the heading and its lines. A group without lines is
/// left out.
const GROUPS: &[(&str, &str, Lines)] = &[
    ("printer", "Printer", lines_printer),
    ("general", "General", lines_general),
    ("setup", "Setup", lines_setup),
    ("marksAndBleed", "Marks and Bleed", lines_marks_and_bleed),
    ("output", "Output", lines_output),
    ("graphics", "Graphics", lines_graphics),
    ("colorManagement", "Color Management", lines_color_management),
    ("advanced", "Advanced", lines_advanced),
];

/// Said instead of a number of sheets that only the printer's answer would settle.
const COUNT_UNKNOWN: &str = "The number of sheets of paper isn't given: it depends on the printer's paper and margins, which are not known";

/// `file.printSummary`. The parameters are read by the functions `file.print` reads them with, in the
/// same order, so what that command refuses is refused here with its message.
pub(super) fn print_summary(s: &mut Session, given: &Value) -> Result<Value> {
    #[cfg(not(target_arch = "wasm32"))]
    if given.get("documents").is_some() {
        return super::book::print_summary(s, given);
    }
    let (file, p) = PdfFile::split("file.print", &selection::params(s, given)?)?;
    let p = &p;
    let doc = &selection::printed_document(&s.doc()?.doc, p)?;
    let colors = ColorPlan::parse("file.print", p)?;
    let keys = &SheetKeys::parse("file.print", p)?;
    let p = &keys.page_params(p);
    let applied = colors.apply(p);
    let opts = export::options_for("file.print", &applied, doc.page_count())?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let job = build_job("file.print", p, doc.title.clone(), craft_print::backend())?;
    let checked = &run::check(p, &job)?;
    let ask = if file.is_some() { Ask::File } else { Ask::Nobody };
    let on_paper = Sheets::find("file.print", p, keys, ask, craft_print::backend())?;
    let jobs = &selection::visible_jobs(doc, &s.cache, p, &opts, &order)?;
    if file.is_some() {
        PdfFile::check_jobs("file.print", p, jobs.list.len())?;
    }
    // The checks each job's PDF makes, under the id it makes them.
    export::check_pdf_options(s, "file.print", &applied, doc.page_count()).map_err(super::failure::preparing)?;
    let flatten = crate::flattener::resolve(s, "file.exportPdf", applied.get("flatten")).map_err(super::failure::preparing)?;
    let ink_doc = color::with_all_spots(doc, colors.all_spots(doc));
    let inks = &checked.separation.inks("file.print", &ink_doc)?;
    let mut laid = None;
    if let Some(on_paper) = on_paper {
        let (mut count, mut warnings) = (0, Vec::new());
        for (_, pages) in jobs.list.iter().cloned().flat_map(|(title, pages)| groups::split(doc, title, pages, checked.per_job, opts.spreads)) {
            let opts = PdfOptions { pages, ..opts.clone() };
            let exported = page_sheets(doc, &opts).map_or(0, |pages| pages.len());
            let printed = checked.separation.most_plates(inks, exported);
            // No plate prints: no sheet either, as `file.print` finds.
            if printed.as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            let plan = on_paper.lay_out(doc, &opts, checked.separation.film, printed.as_deref())?.plan;
            count += plan.sheets.len();
            warnings.extend(plan.warnings);
        }
        laid = Some((on_paper.count_known().then_some(count), warnings));
    } else if keys.tiled() {
        laid = Some((None, Vec::new()));
    }
    if let Some((None, warnings)) = &mut laid {
        warnings.push(COUNT_UNKNOWN.to_owned());
    }
    let mut sheets = Vec::new();
    for (_, pages) in &jobs.list {
        let sheet_opts = PdfOptions { pages: pages.clone(), ..opts.clone() };
        sheets.extend(page_sheets(doc, &sheet_opts).unwrap_or_default());
    }
    let cx = SummaryCx {
        doc,
        given,
        params: p,
        opts: &opts,
        colors: &colors,
        checked,
        inks,
        flatten: flatten.as_ref(),
        order: &order,
        job: &job,
        file: file.as_ref(),
        keys,
        jobs,
        book: None,
        sheets: &sheets,
        laid,
    };
    let mut out = describe(&cx)?;
    let inks = ink_notes::warnings(&ink_notes::of_job(&s.cache, doc, &applied, &colors, &opts, &jobs.list)?);
    if let Some(warnings) = out["warnings"].as_array_mut() {
        warnings.extend(inks.into_iter().map(Value::from));
    }
    if let Some(preset) = Named::of(s, given) {
        preset.tell(&mut out);
    }
    Ok(out)
}

/// The groups and warnings of the print `cx`.
pub(super) fn describe(cx: &SummaryCx<'_>) -> Result<Value> {
    let mut groups = Vec::new();
    for (id, label, lines) in GROUPS {
        let mut lines = lines(cx)?;
        if cx.file.is_some() {
            // `printer` says where the job goes; a file has no use for the printer's other settings.
            lines.retain(|line| line.key == "printer" || !PRINTER_KEYS.contains(&line.key));
        }
        if !lines.is_empty() {
            let lines: Vec<Value> = lines.iter().map(Line::to_json).collect();
            groups.push(json!({"id": id, "label": label, "lines": lines}));
        }
    }
    let mut warnings = warnings(cx);
    warnings.extend(driver::layout_warnings(&cx.job.options, cx.colors.mode == ColorMode::Separations));
    Ok(json!({"groups": groups, "warnings": warnings}))
}

fn lines_printer(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let job = cx.job;
    let sides = match job.duplex {
        None => "Printer default",
        Some(craft_print::Duplex::Off) => "One-sided",
        Some(craft_print::Duplex::LongEdge) => "Long edge",
        Some(craft_print::Duplex::ShortEdge) => "Short edge",
    };
    let printer = match cx.file {
        Some(_) => Line::new("printer", "Printer", "Save as PDF"),
        None => Line::named_or("printer", "Printer", job.printer.as_deref(), "System default"),
    };
    Ok(vec![
        printer,
        Line::new("copies", "Copies", job.copies.to_string()),
        Line::on_off("collate", "Collate", job.collate),
        Line::new("duplex", "Two-sided", sides),
    ])
}

fn lines_general(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let layouts: Option<Vec<String>> = cx.params.get("layouts").and_then(|v| serde_json::from_value(v.clone()).ok());
    // The range as typed: page names are positions by the time the job reads them.
    let typed = str_param(cx.given, "pages").map(str::trim).filter(|text| !text.is_empty() && layouts.is_none());
    let sheets = cx.book.as_ref().map_or(cx.sheets.len(), |book| book.sheets);
    let count = match (sheets, cx.opts.spreads) {
        (1, false) => "1 page".to_owned(),
        (1, true) => "1 spread".to_owned(),
        (_, false) => format!("{sheets} pages"),
        (_, true) => format!("{sheets} spreads"),
    };
    // The label says pages, so a plain number is one of pages.
    let number = if cx.opts.spreads { count.clone() } else { sheets.to_string() };
    let blank = match cx.jobs.skipped_blank.len() {
        0 => None,
        1 => Some("1 blank page skipped".to_owned()),
        n => Some(format!("{n} blank pages skipped")),
    };
    let count = match &cx.book {
        None => count,
        Some(BookFacts { documents: 1, .. }) => format!("{count} in 1 document"),
        Some(book) => format!("{count} in {} documents", book.documents),
    };
    let pages = match (typed, blank) {
        (None, None) if cx.book.is_some() => Line::new("pages", "Pages", count),
        (None, None) => Line::new("pages", "Pages", number),
        (Some(text), None) => Line::named("pages", "Pages", format!("{number} ({text})")),
        (None, Some(blank)) => Line::new("pages", "Pages", format!("{count} ({blank})")),
        (Some(text), Some(blank)) => Line::named("pages", "Pages", format!("{count} ({text}; {blank})")),
    };
    let mut lines = vec![
        pages,
        Line::new("sequence", "Sequence", cx.order.sequence_label()),
        Line::on_off("reverseOrder", "Reverse order", cx.order.reversed()),
        Line::on_off("spreads", "Spreads", cx.opts.spreads),
    ];
    if let Some(names) = layouts {
        lines.push(Line::named_or("layouts", "Layouts", Some(&names.join(", ")), "All"));
        if cx.params.get("separateJobs").and_then(Value::as_bool).unwrap_or(false) {
            lines.push(Line::on_off("separateJobs", "Print each layout separately", true));
        }
    }
    let p = cx.params;
    if bool_opt("file.print", p, "separateSizes", false)? {
        lines.push(Line::on_off("separateSizes", "Print each page size as its own job", true));
    }
    match p.get("parentPages") {
        Some(Value::Bool(true)) => lines.push(Line::new("parentPages", "Parent pages", "All")),
        Some(Value::Array(names)) => {
            lines.push(Line::named("parentPages", "Parent pages", names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));
        }
        _ => {}
    }
    let guides = match (cx.opts.guides.rulers, cx.opts.guides.baseline_grid) {
        (false, false) => "Off",
        (true, false) => "Guides",
        (false, true) => "Baseline grid",
        (true, true) => "Guides and baseline grid",
    };
    lines.extend([
        Line::on_off("blankPages", "Print Blank Pages", bool_opt("file.print", p, "printBlankPages", true)?),
        Line::new("layers", "Print Layers", crate::cmd::output_scope::layers_label(cx.opts.scope.layers)),
        Line::on_off("includeNonPrinting", "Print Non-printing Objects", cx.opts.scope.non_printing),
        Line::new("guides", "Print Visible Guides and Baseline Grids", guides),
    ]);
    Ok(lines)
}

fn lines_setup(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let (keys, measure) = (cx.keys, |points: f64| cx.measure(points));
    // The file is the pages themselves then, on no paper.
    if cx.file.is_some() && !keys.active() {
        return Ok(Vec::new());
    }
    let mut lines = vec![
        match keys.paper_label(measure) {
            Some(paper) => Line::new("paper", "Paper Size", paper),
            None => Line::named_or("media", "Paper Size", str_param(cx.params, "media"), "Printer default"),
        },
        Line::new("orientation", "Orientation", keys.orientation_label()),
        Line::new("scale", "Scale", keys.scale_label()),
    ];
    lines.extend(keys.position_label().map(|position| Line::new("position", "Page Position", position)));
    lines.extend(keys.tile_label(measure).map(|tile| Line::new("tile", "Tile", tile)));
    lines.extend(keys.thumbnails_label().map(|thumbnails| Line::new("thumbnails", "Thumbnails", thumbnails)));
    if let Some((Some(count), _)) = &cx.laid {
        // A plate without ink on a page doesn't print, which only making it shows.
        let label = if cx.checked.separation.pages == Pages::Plates { "Sheets of paper, at most" } else { "Sheets of paper" };
        lines.push(Line::new("sheets", label, count.to_string()));
    }
    Ok(lines)
}

/// The names of the marks that print.
pub(super) fn mark_names(opts: &PdfOptions) -> Vec<&'static str> {
    let marks = &opts.marks;
    let named = [
        (marks.crop, "Crop"),
        (marks.bleed, "Bleed"),
        (marks.registration, "Registration"),
        (marks.color_bars, "Color Bars"),
        (marks.page_info, "Page Information"),
    ];
    named.into_iter().filter_map(|(on, name)| on.then_some(name)).collect()
}

fn lines_marks_and_bleed(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let marks = &cx.opts.marks;
    let on = mark_names(cx.opts);
    let style = match marks.style {
        MarkStyle::Default => "Default",
        MarkStyle::Japanese => "Japanese",
    };
    let bleed = cx.opts.bleed_amounts(cx.doc);
    let start = cx.sheets.iter().map(|sheet| sheet.mark_start(marks)).fold(marks.offset, f64::max);
    let mut offset = cx.measure(marks.offset);
    // More than the rounding of the boxes.
    if marks.any() && start > marks.offset + 0.001 {
        offset = format!("{offset} (raised to {} to clear the bleed)", cx.measure(start));
    }
    let sides = |whose: &str, sides: [f64; 4]| format!("{whose}: {}", sides.map(|side| cx.measure(side)).join(" "));
    let bleed = match (cx.opts.bleed, cx.opts.bleed_override) {
        (false, _) => "Off".to_owned(),
        (true, None) => sides("Document", bleed),
        (true, Some(own)) => sides("Own", own),
    };
    let slug = match cx.opts.slug {
        Slug::Off => "Not printed".to_owned(),
        Slug::Document => sides("Document", cx.doc.settings.slug),
        Slug::Own(own) => sides("Own", own),
    };
    Ok(vec![
        Line::new("marks", "Marks", if on.is_empty() { "None".to_owned() } else { on.join(", ") }),
        Line::new("marksType", "Mark type", style),
        Line::new("marksWeight", "Mark weight", format_measure(marks.weight, Unit::Points)),
        Line::new("marksOffset", "Mark offset", offset),
        Line::new("bleed", "Bleed", bleed),
        Line::new("slug", "Slug", slug),
    ])
}

/// The color mode as the Color menu names it.
pub(super) fn color_name(mode: ColorMode) -> &'static str {
    match mode {
        ColorMode::Unchanged => "Composite Leave Unchanged",
        ColorMode::Gray => "Composite Gray",
        ColorMode::Rgb => "Composite RGB",
        ColorMode::Cmyk => "Composite CMYK",
        ColorMode::Separations => "Separations",
    }
}

fn lines_output(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let standard = match str_param(cx.params, "standard") {
        Some("x1a") => "PDF/X-1a:2003",
        Some("x4") => "PDF/X-4",
        Some("a2b") => "PDF/A-2b",
        _ => "None",
    };
    let flatten = |value: &str| Line::new("flatten", "Transparency flattener", value);
    let flatten = match cx.flatten {
        None => flatten("None"),
        // The built-in presets are named in brackets; the dialog names them without.
        Some((name, _)) if name.starts_with('[') => flatten(name.trim_matches(['[', ']'])),
        Some((name, _)) if name == "inline" && cx.params["flatten"].is_object() => flatten("Custom"),
        Some((name, _)) => Line::named("flatten", "Transparency flattener", name.as_str()),
    };
    let color = match cx.colors.mode {
        _ if cx.checked.pass_through => "Printer decides",
        ColorMode::Unchanged => match (cx.colors.sent.pictures, &cx.colors.sent.pages) {
            (Some(_), _) => "Written as RGB pictures",
            (None, PageColors::Document) => color_name(ColorMode::Unchanged),
            (None, PageColors::Srgb) => "Written as sRGB",
            (None, PageColors::Cmyk(_)) => "Written as CMYK",
        },
        mode => color_name(mode),
    };
    let mut lines = vec![Line::new("colorMode", "Color", color)];
    if cx.checked.pass_through {
        lines.push(Line::new("passThrough", "Send PDF as is", "On (the printer decides colors)"));
    }
    if cx.colors.text_as_black {
        lines.push(Line::on_off("textAsBlack", "Text As Black", true));
    }
    lines.extend(lines_separation(cx)?);
    lines.extend(image_quality::lines(cx));
    lines.extend([Line::new("standard", "Standard", standard), flatten]);
    // Settings stored with the document that have no control in the dialog still print.
    let others: Vec<&str> = ["output", "tagged"].into_iter().filter(|key| cx.params.get(key).is_some_and(|v| !v.is_null())).collect();
    if !others.is_empty() {
        lines.push(Line::named("otherSettings", "Other PDF settings", others.join(", ")));
    }
    Ok(lines)
}

/// Separations, Simulate Overprint, and Flip and Negative, where the job uses them.
fn lines_separation(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let separation = &cx.checked.separation;
    let inks = cx.inks;
    let mut lines = Vec::new();
    let dpi = separation.dpi;
    match separation.pages {
        Pages::Composite => {}
        Pages::Overprint => lines.push(Line::new("simulateOverprint", "Simulate Overprint", format!("{dpi} dpi"))),
        Pages::Plates | Pages::Proof => {
            let plates = inks.iter().filter(|ink| ink.print && ink.own_plate()).count();
            let plates = if plates == 1 { "1 plate, ".to_owned() } else { format!("{plates} plates, ") };
            // The other documents of a book may have other inks.
            let plates = if cx.book.is_some() { String::new() } else { plates };
            let proof = if separation.pages == Pages::Proof { ", proof" } else { "" };
            lines.push(Line::new("separations", "Separations", format!("{plates}{dpi} dpi{proof}")));
            if separation.pages == Pages::Plates {
                lines.push(Line::new("screening", "Screening", separation.screening(inks)));
            }
            lines.push(Line::new("trapping", "Trapping", trapping(cx)));
        }
    }
    if separation.pages == Pages::Plates || separation.mode == ColorMode::Gray {
        lines.push(Line::new("flip", "Flip", separation.film.flip_label()));
        lines.push(Line::on_off("negative", "Negative", separation.film.negative));
        lines.push(Line::new("film", "Film", separation.film.reading()));
    }
    Ok(lines)
}

/// The Trapping menu's choice, and how many of the printed pages have a preset that traps them.
fn trapping(cx: &SummaryCx<'_>) -> String {
    if !cx.checked.separation.traps {
        return "Off".into();
    }
    if cx.book.is_some() {
        // The pages here are those of its first document only.
        return "Application Built-In".into();
    }
    let pages: Vec<usize> = cx.sheets.iter().flat_map(|sheet| sheet.pages.iter().copied()).collect();
    let trapped = pages.iter().filter(|&&page| cx.doc.page(page).is_some_and(|page| effective(cx.doc, page).trapped())).count();
    format!("Application Built-In, {trapped} of {} pages", pages.len())
}

fn lines_graphics(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let send = SendData::parse("file.print", cx.params)?;
    let mut lines = vec![Line::new("sendData", "Send Data", send.label())];
    if let SendData::Optimized(dpi) = send {
        lines.push(Line::new("outputResolution", "Output Resolution", format!("{dpi} dpi")));
    }
    lines.push(Line::on_off("compressImages", "Compress images", cx.opts.compress_images));
    lines.push(Line::new("fonts", "Fonts", Fonts::parse("file.print", cx.params)?.label()));
    Ok(lines)
}

/// Who converts the colours, and what the sent file holds. The document's own colours have no lines
/// unless the printer is chosen to convert them.
fn lines_color_management(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    if let Some(proof) = &cx.colors.proof {
        let handling = if cx.colors.handling == Handling::App { "DesignCraft" } else { "Printer" };
        let mut lines = vec![Line::new("source", "Print", "Proof")];
        lines.push(match proof.setup.target.profile() {
            Some(name) => Line::named("proofDevice", "Device to Simulate", name),
            None => Line::new("proofDevice", "Device to Simulate", proof.setup.target.label()),
        });
        let settings = proof.setup.parts().into_iter().skip(1).collect::<Vec<_>>();
        if !settings.is_empty() {
            lines.push(Line::new("proofCondition", "Proof condition", settings.join(", ")));
        }
        lines.push(Line::new("proofResolution", "Resolution", format!("{} dpi", proof.dpi)));
        lines.push(Line::new("colorHandling", "Color handling", handling));
        return Ok(lines);
    }
    let (handling, sent) = (cx.colors.handling, &cx.colors.sent);
    if handling == Handling::App && !sent.converted() && sent.pictures.is_none() {
        return Ok(Vec::new());
    }
    let mut lines = vec![Line::new("colorHandling", "Color handling", if handling == Handling::App { "DesignCraft" } else { "Printer" })];
    let profile = || sent.profile(cx.doc).map(|name| Line::named("printerProfile", "Printer profile", name));
    match sent.pictures {
        Some(pictures) => {
            let what = match pictures {
                Pictures::Gray => "Gray pictures",
                Pictures::Rgb | Pictures::Proof => "RGB pictures",
                Pictures::Cmyk => "CMYK pictures",
                Pictures::Plates => "Plates",
            };
            lines.push(Line::new("pictures", "Pages sent as", what));
            if pictures == Pictures::Cmyk {
                lines.extend(profile());
            }
        }
        None => lines.extend(profile()),
    }
    lines.extend(sent.preserved.map(|kept| Line::new("preserveNumbers", "Preserved numbers", kept)));
    Ok(lines)
}

fn lines_advanced(cx: &SummaryCx<'_>) -> Result<Vec<Line>> {
    let mut lines = Vec::new();
    let changed = cx.params.get("driverOptions").and_then(Value::as_object).map_or(0, |options| options.len());
    if changed > 0 {
        lines.push(Line::new("driverOptions", "Printer options changed", changed.to_string()));
    }
    if let Some(dpi) = cx.checked.bitmap {
        lines.push(Line::new("asBitmap", "Print as Bitmap", format!("{dpi} dpi")));
    }
    if let Some(pages) = cx.checked.per_job {
        lines.push(Line::new("pagesPerJob", "Pages in each job", pages.to_string()));
    }
    Ok(lines)
}

/// What to know before sending the job, one text each.
fn warnings(cx: &SummaryCx<'_>) -> Vec<String> {
    let mut out: Vec<String> = cx.keys.warnings();
    for warning in cx.laid.iter().flat_map(|(_, warnings)| warnings) {
        if !out.contains(warning) {
            out.push(warning.clone());
        }
    }
    out.extend(job_warnings(cx).into_iter().map(str::to_owned));
    out
}

/// The warnings that aren't about the paper.
fn job_warnings(cx: &SummaryCx<'_>) -> Vec<&'static str> {
    let mut out = cx.colors.warnings();
    if let Some(file) = cx.file {
        out.retain(|text| PdfFile::keeps(text));
        out.extend(file.notes());
    }
    out.extend(cx.colors.lost_inks(cx.doc, cx.opts));
    // Already read without a refusal when the jobs were made.
    out.extend(selection::plate_warnings(cx.params, cx.opts).unwrap_or_default());
    let without = |bleed: &[f64; 4]| bleed.iter().all(|side| *side <= 0.0);
    let given = cx.opts.bleed && cx.opts.bleed_override.is_some_and(|own| !without(&own));
    if cx.opts.marks.any() && !given {
        match &cx.book {
            None if without(&cx.doc.settings.bleed) => out.push("Marks are on but the document has no bleed set"),
            Some(book) if !book.bleed => out.push("Marks are on but some of the documents have no bleed set"),
            _ => {}
        }
    }
    out.extend(mark_warnings(cx.opts, cx.sheets));
    if cx.jobs.mixed && (cx.file.is_none() || cx.keys.active()) {
        out.push(cx.keys.sizes_differ());
    }
    out.extend(SendData::parse("file.print", cx.params).ok().and_then(SendData::warning));
    if let (Ok(Some(dpi)), Some(printer)) = (bitmap::resolution("file.print", cx.params), bitmap::printer_resolution(cx.job))
        && printer < dpi
    {
        out.push("Printer resolution is lower than the bitmap resolution");
    }
    out
}
