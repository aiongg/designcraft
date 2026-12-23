//! Print › General: copies, the pages and their order, and what of the document prints on them.
//!
//! Draft fields besides the `file.print` keys: `range` (all, current, range or layouts; `pages` holds the text for range),
//! `guidesOn` for the guides check box, [`GUIDES`] for the kinds of guides it stands for and [`CURRENT_PAGE`], the page
//! Current Page prints.

use craft_ui::patterns::form_dialogs::{DialogFields, Enable, FieldValue, Param, ParamKind};
use craft_ui::runtime::env::Label;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Show as _, ShowContainer as _, announce};
use craft_ui_widgets::layout_components::Row;
use designcraft_doc::Document;
use designcraft_doc::page_range::{PageNumbering, format_page_range};
use designcraft_engine::cmd::{is_print_sequence_refusal, page_sizes, print_range};
use designcraft_geom::format_measure;
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, names::Names, print_choice, scope, seed_field};
use crate::DesignApp;
use crate::dialogs::{Dialog, typed_page_numbering};
use crate::i18n::tr;

const ID: &str = "general";
/// The 0-based page that was current when the dialog opened; missing when none was.
const CURRENT_PAGE: &str = "_currentPage";
/// The kinds of guides the check box stands for where the settings are kept, as `file.print` takes them; both without it. A
/// job prints those the canvas shows ([`shown_guides`]).
pub(super) const GUIDES: &str = "_guides";
/// Why the chosen Sequence leaves no page, as the preview was told; missing while it leaves some.
const NO_PAGE: &str = "_sequenceRefusal";
/// The button that fills the range with every page of one size.
const SAME_SIZE: &str = "sameSize";

const LAYERS: [(&str, &str); 3] = [("visiblePrintable", "Visible & Printable Layers"), ("visible", "Visible Layers"), ("all", "All Layers")];

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &[
        "copies",
        "collate",
        "pages",
        "layouts",
        "separateJobs",
        "separateSizes",
        "parentPages",
        "sequence",
        "reverseOrder",
        "spreads",
        "printBlankPages",
        "layers",
        "nonPrinting",
        "guides",
    ],
    seed,
    params,
    check,
    verify,
    action,
    ..SectionSpec::new(ID, "General", rows)
};

/// The choices of the Pages group: all, the current page, a typed range, the layouts ticked.
const RANGES: [&str; 4] = ["all", "current", "range", "layouts"];

/// A choice of pages the group doesn't have prints every page, so it shows as that.
pub(super) fn settle(d: &mut Dialog) {
    if !RANGES.contains(&d.s("range").as_str()) {
        d.fields.insert("range".into(), json!("all"));
    }
}

/// Notes the page Current Page prints: the one shown now, whatever is shown later.
pub(super) fn note_current_page(app: &DesignApp, d: &mut Dialog) {
    if let Some(page) = crate::canvas::current_page(app) {
        d.fields.insert(CURRENT_PAGE.into(), json!(page));
    }
}

/// Keeps `refusal`, why the job would be refused, for the line under Sequence when it is about that, and reads a new line out.
pub(super) fn note_refusal(lang: &str, ctx: &egui::Context, d: &mut Dialog, refusal: Option<&str>) {
    let refusal = refusal.filter(|why| is_print_sequence_refusal(why));
    if d.fields.get(NO_PAGE).and_then(Value::as_str) == refusal {
        return;
    }
    match refusal {
        Some(why) => d.fields.insert(NO_PAGE.into(), json!(why)),
        None => d.fields.remove(NO_PAGE),
    };
    if let Some(line) = no_page(lang, d) {
        announce(ctx, line, Politeness::Polite);
    }
    // The rows of this pass were made without it.
    ctx.request_repaint();
}

/// The line under Sequence that says why it leaves no page.
fn no_page(lang: &str, d: &Dialog) -> Option<String> {
    let why = d.fields.get(NO_PAGE)?.as_str()?;
    Some(format!("{} {}", tr(lang, "Error:"), tr(lang, why)))
}

fn current_page(d: &Dialog) -> Option<usize> {
    d.fields.get(CURRENT_PAGE).and_then(Value::as_u64).and_then(|page| usize::try_from(page).ok())
}

/// Whether `guides`, as `file.print` takes them, asks for any.
pub(super) fn asks_for_guides(guides: &Value) -> bool {
    *guides == json!(true) || ["rulers", "baselineGrid"].iter().any(|kind| guides.get(kind) == Some(&json!(true)))
}

/// The guides a job with the check box prints: those the canvas shows, which the engine doesn't know.
pub(super) fn shown_guides(app: &DesignApp) -> Value {
    let shown = app.ui.shown_guides();
    json!({"rulers": shown.rulers, "baselineGrid": shown.baseline_grid})
}

/// Settles what the job's `params` can't say from the draft alone: which guides the canvas shows ([`shown_guides`]), and that a
/// job per page size is asked for only while its check box is there.
pub(super) fn settle_params(app: &DesignApp, d: &Dialog, params: &mut Value) {
    if d.b("guidesOn") {
        params["guides"] = shown_guides(app);
    }
    if d.b("separateSizes")
        && !sizes_differ(app, d)
        && let Some(params) = params.as_object_mut()
    {
        params.remove("separateSizes");
    }
}

/// Whether the document pages chosen have several sizes, so that Print each page size as its own job is offered. For a book it
/// always is: its documents are not read for this.
fn sizes_differ(app: &DesignApp, d: &Dialog) -> bool {
    if scope::is_book(d) {
        return true;
    }
    if prints_parents(d) {
        return false;
    }
    let sizes = || {
        let pages = chosen(app, d)?.ok()?;
        Some(page_sizes(&super::document(app, d)?.doc, Some(&pages), d.b("spreads")).len())
    };
    sizes().is_some_and(|sizes| sizes > 1)
}

/// Whether the job prints parent pages: the check box, or a list of names from a script.
fn prints_parents(d: &Dialog) -> bool {
    d.b("parentPages") || d.fields.get("parentPages").is_some_and(Value::is_array)
}

/// Whether the job prints plates, which take every page and no guides.
fn separates(d: &Dialog) -> bool {
    d.s("colorMode") == "separations"
}

/// The names of the layouts of the draft's document.
fn document_layouts(app: &DesignApp, d: &Dialog) -> Vec<String> {
    super::document(app, d).map(|st| st.doc.layouts().into_iter().map(|l| l.name).collect()).unwrap_or_default()
}

/// The layouts the draft names.
fn drafted_layouts(d: &Dialog) -> Vec<String> {
    d.fields.get("layouts").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// The layouts to choose from: the document's, when it has more than one or the draft prints layouts, and those only the
/// draft names, so each one that would print or be refused has a tick to take away.
fn layouts(app: &DesignApp, d: &Dialog) -> Vec<String> {
    let mut names = document_layouts(app, d);
    if names.len() < 2 && d.s("range") != "layouts" {
        return Vec::new();
    }
    for name in drafted_layouts(d) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Why the layouts can't print, when the document has one of them no longer.
fn missing_layout(app: &DesignApp, d: &Dialog) -> Option<String> {
    let names = document_layouts(app, d);
    let gone = drafted_layouts(d).into_iter().find(|name| !names.contains(name))?;
    Some(tr(&app.ui.language, "The document has no layout named {name}.").replace("{name}", &gone))
}

/// Why the document can't print the pages chosen. The choice doesn't apply to parent pages.
fn verify(app: &DesignApp, d: &Dialog) -> Option<String> {
    match d.s("range").as_str() {
        _ if prints_parents(d) => None,
        "range" => chosen(app, d).and_then(Result::err),
        "layouts" => missing_layout(app, d),
        _ => None,
    }
}

/// The 0-based pages the Pages group chooses, or why its range is refused; `None` without a document or a current page.
fn chosen(app: &DesignApp, d: &Dialog) -> Option<Result<Vec<usize>, String>> {
    let doc = &super::document(app, d)?.doc;
    Some(match d.s("range").as_str() {
        "range" => print_range(doc, &d.s("pages"), typed_page_numbering(app)),
        "current" => Ok(vec![current_page(d)?]),
        "layouts" => {
            let names = drafted_layouts(d);
            Ok(doc.layouts().iter().filter(|layout| names.contains(&layout.name)).flat_map(|layout| layout.start..layout.end).collect())
        }
        _ => Ok((0..doc.page_count()).collect()),
    })
}

/// The line under the range: how many pages (or spreads) it names and how it names them, or what is wrong with it.
fn range_note(app: &DesignApp, d: &Dialog) -> Option<String> {
    let text = |s: &str| tr(&app.ui.language, s).to_owned();
    if scope::is_book(d) {
        return None;
    }
    if prints_parents(d) {
        return Some(text("Range is not used for parent pages"));
    }
    if d.s("range") != "range" {
        return None;
    }
    let pages = match chosen(app, d)? {
        Ok(pages) => pages,
        Err(why) => return Some(format!("{} {}", text("Error:"), Names::without_rows(&app.ui.language).in_words(&why))),
    };
    let doc = &super::document(app, d)?.doc;
    let (count, one, many) = if d.b("spreads") {
        let spreads: std::collections::BTreeSet<usize> = pages.iter().filter_map(|&page| doc.page_loc(page)).map(|(si, _)| si).collect();
        (spreads.len(), "1 spread", "{count} spreads")
    } else {
        (pages.len(), "1 page", "{count} pages")
    };
    let count = if count == 1 { text(one) } else { text(many).replace("{count}", &count.to_string()) };
    let numbering = match typed_page_numbering(app) {
        PageNumbering::Section => "Section page numbers (Preferences › General › Page Numbering)",
        PageNumbering::Absolute => "Absolute page numbers (Preferences › General › Page Numbering)",
    };
    Some(format!("{count} · {}", text(numbering)))
}

/// What to say through the polite live region when an edit turned `before` into `after`: the new line under the range.
pub(super) fn range_announcement(app: &DesignApp, before: &Dialog, after: &Dialog) -> Option<String> {
    let watched = ["range", "pages", "spreads", "parentPages"];
    if watched.iter().all(|key| before.fields.get(*key) == after.fields.get(*key)) {
        return None;
    }
    range_note(app, after).filter(|note| range_note(app, before).as_ref() != Some(note))
}

/// The size of the first page the range names (of the current page when it names none), and the pages of `doc` of that size:
/// with Spreads the first page of each spread. `None` when every page has it, or the range is refused.
fn same_size(app: &DesignApp, d: &Dialog, doc: &Document) -> Option<(f64, f64, Vec<usize>)> {
    let first = if d.s("pages").trim().is_empty() { current_page(d)? } else { *chosen(app, d)?.ok()?.first()? };
    let spreads = d.b("spreads");
    let sizes = page_sizes(doc, None, spreads);
    if sizes.len() < 2 {
        return None;
    }
    let size = sizes.into_iter().find(|size| size.pages.contains(&first))?;
    let mut pages = size.pages;
    if spreads {
        for page in &mut pages {
            *page = doc.first_page_of_spread(doc.page_loc(*page)?.0);
        }
        pages.dedup();
    }
    Some((size.width, size.height, pages))
}

fn action(app: &mut DesignApp, d: &mut Dialog, id: &str) {
    if id != SAME_SIZE {
        return;
    }
    let Some(st) = super::document(app, d) else { return };
    if let Some((.., pages)) = same_size(app, d, &st.doc) {
        d.fields.insert("pages".into(), json!(format_page_range(&st.doc, &pages, typed_page_numbering(app))));
    }
}

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let mut rows = vec![
        Param::new("copies", tr(&app.ui.language, "Copies:").to_owned(), ParamKind::int(Some(1), Some(999), 1)),
        Param::new("collate", tr(&app.ui.language, "Collate").to_owned(), ParamKind::bool(true)),
    ];
    rows.extend(page_rows(app, d));
    let [heading, sequence, reverse, spreads] = order_rows(&app.ui.language);
    rows.extend([heading, sequence]);
    rows.extend(no_page(&app.ui.language, d).map(|why| Param::content_line("sequenceError", why)));
    rows.extend([reverse, spreads]);
    rows.extend(option_rows(app, d));
    rows
}

/// The Pages group: which pages, and jobs by layout and size.
fn page_rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let text = |s: &str| tr(lang, s).to_owned();
    let separate_sizes = || Param::new("separateSizes", text("Print each page size as its own job"), ParamKind::bool(false));
    let parents = || Param::new("parentPages", text("Print Parent Pages"), ParamKind::bool(false));
    // Every page of a book's documents prints; the header says of which.
    if scope::is_book(d) {
        return vec![separate_sizes(), parents()];
    }
    // The notes are worked out from the document, so only while they show.
    let shown = d.s("section") == ID;
    let doc = super::document(app, d).map(|st| &st.doc);
    let layouts = layouts(app, d);
    let current = current_page(d).zip(doc).filter(|(page, doc)| *page < doc.page_count()).map(|(page, doc)| {
        let name = doc.page_name(page);
        let named = if doc.layouts().len() < 2 { name } else { format!("{}:{name}", doc.layouts()[doc.layout_of(page)].name) };
        text("Current Page: {page}").replace("{page}", &named)
    });
    let mut ranges: Vec<(String, Label)> = vec![
        ("all".into(), text("All").into()),
        ("current".into(), current.clone().unwrap_or_else(|| text("Current Page")).into()),
        ("range".into(), text("Range:").into()),
    ];
    if !layouts.is_empty() {
        ranges.push(("layouts".into(), text("Layouts:").into()));
    }
    let of_pages = |row: Param| row.enabled_when("parentPages", false);
    let mut range = of_pages(Param::new("range", text("Pages:"), ParamKind::radio(ranges, None)));
    if current.is_none() {
        range = range.disabled_option("current", text("No page is current while a parent page is open"));
    }
    if prints_parents(d) {
        range = range.tooltip(text("Range is not used for parent pages"));
    }
    let forms = text("Pages to print, such as 3, 1-8, 1, 3-8, 11-, -11, +11, Sec2:7 or PartB:7-");
    let mut rows = vec![
        range,
        // Under the option, not beside it: craft-libs can lose the radio of an option with a row beside it, and the click on
        // it. `beside_previous` comes back once the pinned craft-libs builds that radio in every run of its body.
        of_pages(Param::new("pages", text("Pages:"), ParamKind::text("1")))
            .under_option("range")
            .hide_caption()
            .tooltip(forms)
            .enabled_when("range", "range"),
    ];
    if let Some(note) = shown.then(|| range_note(app, d)).flatten() {
        rows.push(Param::content_line("rangeNote", note));
    }
    if d.s("range") == "range" && !prints_parents(d) && shown {
        let size = doc.and_then(|doc| same_size(app, d, doc));
        let one_size = doc.is_none_or(|doc| page_sizes(doc, None, d.b("spreads")).len() < 2);
        let note = match &size {
            Some((width, height, _)) => {
                let size = format!("{} x {}", format_measure(*width, d.unit), format_measure(*height, d.unit));
                text("Page size: {size}").replace("{size}", &size)
            }
            None if one_size => text("All pages are the same size"),
            None => text("Name a page in Range to select the pages of its size"),
        };
        let mut row = Param::content_line("sameSizeNote", note)
            .action(SAME_SIZE, text("Select pages of this size"))
            .tooltip(text("Fill Range with every page the same size as the first page in Range"));
        if size.is_none() {
            row.enable = Enable::Off;
        }
        rows.push(row);
    }
    if !layouts.is_empty() {
        rows.push(of_pages(layouts_row(text("Layouts:"), layouts)).enabled_when("range", "layouts"));
        rows.push(
            of_pages(Param::new("separateJobs", text("Print each layout separately"), ParamKind::bool(false))).enabled_when("range", "layouts"),
        );
    }
    let mixed = shown && sizes_differ(app, d);
    rows.push(separate_sizes().shown(mixed));
    let mut parents = parents();
    if doc.is_none_or(|doc| doc.parents.is_empty()) {
        parents = parents.tooltip(text("The document has no parent pages"));
        parents.enable = Enable::Off;
    }
    rows.push(parents);
    rows
}

fn order_rows(lang: &str) -> [Param; 4] {
    let sequences = [("all", "All"), ("odd", "Odd Pages"), ("even", "Even Pages")];
    [
        Param::section(tr(lang, "Page Order").to_owned()),
        // Odd and even are positions of single pages, which a job of spreads has none of.
        Param::new("sequence", tr(lang, "Sequence:").to_owned(), choice(lang, &sequences, ParamKind::choice)).enabled_when("spreads", false),
        Param::new("reverseOrder", tr(lang, "Reverse Order").to_owned(), ParamKind::bool(false)),
        Param::new("spreads", tr(lang, "Spreads").to_owned(), ParamKind::bool(false)).on_change(|fields| {
            if fields.bool("spreads") == Some(true) {
                fields.set("sequence", "all");
            }
        }),
    ]
}

/// The Options group: what prints of the pages.
fn option_rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let text = |s: &str| tr(lang, s).to_owned();
    let mut blank = Param::new("printBlankPages", text("Print Blank Pages"), ParamKind::bool(true));
    let mut guides = Param::new("guidesOn", text("Print Visible Guides and Baseline Grids"), ParamKind::bool(false));
    let plates = separates(d);
    if plates {
        let why = text("Separations print every page, without guides");
        blank = blank.tooltip(why.clone());
        blank.enable = Enable::Off;
        guides = guides.tooltip(why);
        guides.enable = Enable::Off;
    }
    let mut rows = vec![
        Param::section(text("Options")),
        blank,
        Param::new("layers", text("Print Layers:"), choice(lang, &LAYERS, ParamKind::choice)),
        Param::new("nonPrinting", text("Print Non-printing Objects"), ParamKind::bool(false)),
        guides,
    ];
    if plates {
        rows.push(Param::content_line("platesNote", text("Separations print every page, without guides")));
    } else if d.b("guidesOn") && !app.ui.shown_guides().rulers {
        let why = if app.ui.guides {
            text("Guides don't show in this screen mode, so none print")
        } else {
            text("Show guides in the View menu to print them and the baseline grid")
        };
        rows.push(Param::content_line("guidesNote", why));
    }
    rows
}

/// The layouts to print, a check box each; the field holds the ticked names in document order.
fn layouts_row(label: String, names: Vec<String>) -> Param {
    let all = FieldValue::Json(json!(names));
    Param::custom("layouts", label, move |ui, fields, _| {
        let chosen = ticked(fields);
        let mut next = chosen.clone();
        let shown = Row::new().id_salt("print_layouts").wrap(true).show(ui, |ui, _| {
            for name in &names {
                let checked = chosen.contains(name);
                let out = Checkbox::new(Bind::given(checked)).label(name.clone()).id_salt(("print_layout", name.clone())).show(ui);
                match out.events.committed().copied() {
                    Some(true) if !checked => next.push(name.clone()),
                    Some(false) if checked => next.retain(|kept| kept != name),
                    _ => {}
                }
            }
        });
        if next != chosen {
            let next: Vec<&String> = names.iter().filter(|name| next.contains(name)).collect();
            fields.set("layouts", FieldValue::Json(json!(next)));
        }
        shown.output
    })
    .opens_with(all)
}

fn ticked(fields: &DialogFields) -> Vec<String> {
    match fields.get("layouts") {
        Some(FieldValue::Json(v)) => serde_json::from_value(v.clone()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn seed(d: &mut Dialog, p: &Value) {
    for key in ["copies", "collate", "sequence", "reverseOrder", "spreads", "printBlankPages", "layers", "nonPrinting"] {
        seed_field(d, p, key);
    }
    if let Some(guides) = p.get("guides").filter(|v| !v.is_null()) {
        let any = asks_for_guides(guides);
        d.fields.insert("guidesOn".into(), json!(any));
        // Ticked where none were stored, the box stands for both kinds.
        d.fields.remove(GUIDES);
        if any {
            let on = |kind: &str| *guides == json!(true) || guides.get(kind) == Some(&json!(true));
            d.fields.insert(GUIDES.into(), json!({"rulers": on("rulers"), "baselineGrid": on("baselineGrid")}));
        }
    }
    // The command prints one copy for 0, which the field would refuse.
    if p["copies"].as_f64() == Some(0.0) {
        d.fields.insert("copies".into(), json!(1));
    }
}

/// Copies and order are always sent; a key of the Options group only when it isn't the default.
fn params(d: &Dialog, p: &mut Value) {
    let spreads = d.b("spreads");
    p["copies"] = json!(d.n("copies").unwrap_or(1.0).max(1.0) as u64);
    p["collate"] = d.fields.get("collate").filter(|v| !v.is_null()).cloned().unwrap_or(json!(true));
    p["pages"] = Value::Null;
    if prints_parents(d) {
        p["parentPages"] = scope::parents(d).or_else(|| d.fields.get("parentPages").cloned()).unwrap_or_default();
    } else {
        match d.s("range").as_str() {
            "range" => p["pages"] = json!(d.s("pages")),
            // By position: a page's name may be another page's too.
            "current" => p["pages"] = current_page(d).map_or(Value::Null, |page| json!(format!("+{}", page + 1))),
            "layouts" => {
                p["layouts"] = d.fields.get("layouts").cloned().unwrap_or_else(|| json!([]));
                p["separateJobs"] = json!(d.b("separateJobs"));
            }
            _ => {}
        }
    }
    if d.b("separateSizes") {
        p["separateSizes"] = json!(true);
    }
    p["sequence"] = if spreads { json!("all") } else { print_choice(d, "sequence", json!("all")) };
    p["reverseOrder"] = json!(d.b("reverseOrder"));
    p["spreads"] = json!(spreads);
    for (key, default) in [("printBlankPages", json!(true)), ("layers", json!("visiblePrintable")), ("nonPrinting", json!(false))] {
        let value = print_choice(d, key, default.clone());
        if value != default {
            p[key] = value;
        }
    }
    if d.b("guidesOn") {
        p["guides"] = d.fields.get(GUIDES).cloned().unwrap_or_else(|| json!({"rulers": true, "baselineGrid": true}));
    }
}

fn check(d: &Dialog) -> Option<String> {
    copies_error(d).or_else(|| {
        if prints_parents(d) {
            return None;
        }
        let none = d.fields.get("layouts").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty));
        match d.s("range").as_str() {
            "layouts" if none => Some("Choose at least one layout.".to_string()),
            "current" if current_page(d).is_none() => Some("No page is current while a parent page is open".to_string()),
            _ => None,
        }
    })
}

/// Why the Copies field can't print as typed: a value that isn't a whole number from 1 to 999. Left empty, the job
/// prints one copy.
fn copies_error(d: &Dialog) -> Option<String> {
    let typed = match d.fields.get("copies") {
        None | Some(Value::Null) => return None,
        Some(Value::String(s)) if s.trim().is_empty() => return None,
        Some(_) => d.n("copies"),
    };
    match typed {
        Some(n) if n.fract() == 0.0 && (1.0..=999.0).contains(&n) => None,
        _ => Some("Copies must be a whole number from 1 to 999.".to_string()),
    }
}
