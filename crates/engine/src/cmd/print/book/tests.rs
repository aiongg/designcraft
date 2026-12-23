//! `book.print`: which pages it sends, from which documents, and what it refuses.

use std::path::Path;
use std::sync::Arc;

use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, Fill, Item, ItemId, Margins, Shape, SpreadRef};
use designcraft_geom::{Rect, shapes};
use serde_json::{Value, json};

use super::plan::{Grouping, MemberPages, check_parents, make_plan};
use super::print_with;
use crate::Session;
use crate::cmd::export;
use crate::cmd::print::PageOrder;
use crate::tests::pdf_text;

/// A repeatable source of choices.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % sides
    }

    fn one_in(&mut self, sides: usize) -> bool {
        self.roll(sides) == 0
    }
}

/// A black square on the page at `x` of `spread`.
fn ink(d: &mut Document, spread: SpreadRef, x: f64) {
    let mut item = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(x + 10.0, 10.0, x + 40.0, 40.0)));
    item.fill = Fill::swatch("[Black]");
    d.insert_item(spread, item, None).unwrap();
}

/// A document of up to 7 pages with hidden spreads, blank pages and three sizes, and now and then a second parent, `B-Side`.
fn random_document(dice: &mut Dice) -> Arc<Document> {
    let facing_pages = dice.one_in(2);
    let mut d = Document::new(&NewDocument { pages: 1 + dice.roll(7), facing_pages, width: 200.0, height: 300.0, ..Default::default() });
    if dice.one_in(2) {
        d.add_parent("B", "Side", 1, 12.0, Margins::uniform(36.0));
        ink(&mut d, SpreadRef::Parent(1), 0.0);
    }
    for si in 0..d.spreads.len() {
        let spread = Arc::make_mut(&mut d.spreads[si]);
        spread.hidden = dice.one_in(5);
        for page in &mut spread.pages {
            page.height += [0.0, 0.0, 50.0][dice.roll(3)];
        }
        let inked: Vec<f64> = spread.pages.iter().map(|page| page.x).filter(|_| !dice.one_in(3)).collect();
        for x in inked {
            ink(&mut d, SpreadRef::Doc(si), x);
        }
    }
    Arc::new(d)
}

/// What the model knows of a page of the book.
#[derive(Clone, Debug)]
struct ModelPage {
    /// Its spread, counted through the book.
    spread: usize,
    hidden: bool,
    inked: bool,
    size: (i64, i64),
}

/// The pages of `documents` one after the other, or of their parents `named` (none named: all of them).
fn model_pages(documents: &[Arc<Document>], parents: Option<&[&str]>) -> Vec<ModelPage> {
    let (mut out, mut spreads) = (Vec::new(), 0);
    for d in documents {
        let chosen: Vec<_> = match parents {
            None => d.spreads.iter().collect(),
            Some(names) => d.parents.iter().filter(|sp| names.is_empty() || names.contains(&sp.parent.as_ref().unwrap().label().as_str())).collect(),
        };
        for spread in chosen {
            for page in &spread.pages {
                let inked = spread.items.iter().any(|it| it.bounds().x0 >= page.x && it.bounds().x1 <= page.x + page.width);
                let size = (page.width.round() as i64, page.height.round() as i64);
                out.push(ModelPage { spread: spreads, hidden: spread.hidden, inked, size });
            }
            spreads += 1;
        }
    }
    out
}

/// The choices of a print, as the model reads them.
#[derive(Debug)]
struct Case {
    spreads: bool,
    keep_blank: bool,
    /// 0: all, 1: odd, 2: even.
    sequence: usize,
    reverse: bool,
    by_size: bool,
    per_job: Option<usize>,
}

/// The jobs of `case`, the book read as one long document: the pages of each, or with spreads its spreads. `None` when nothing
/// is left to print.
fn model(pages: &[ModelPage], case: &Case) -> Option<Vec<Vec<usize>>> {
    let on_spread = |spread: usize| pages.iter().filter(move |page| page.spread == spread);
    // The number a reader would count to, turning the pages that show.
    let number = |at: usize| pages[..=at].iter().filter(|page| !page.hidden).count();
    let mut sheets: Vec<(usize, usize, (i64, i64))> = Vec::new();
    for (at, page) in pages.iter().enumerate() {
        let inked = if case.spreads { on_spread(page.spread).any(|page| page.inked) } else { page.inked };
        if page.hidden || !(case.keep_blank || inked) || case.sequence != 0 && number(at) % 2 != case.sequence % 2 {
            continue;
        }
        if !case.spreads {
            sheets.push((at, 1, page.size));
        } else if sheets.last().is_none_or(|(spread, ..)| *spread != page.spread) {
            let sizes: Vec<(i64, i64)> = on_spread(page.spread).map(|page| page.size).collect();
            let outline = (sizes.iter().map(|size| size.0).sum(), sizes.iter().map(|size| size.1).max().unwrap());
            let size = if sizes.iter().all(|size| *size == sizes[0]) { sizes[0] } else { outline };
            sheets.push((page.spread, sizes.len(), size));
        }
    }
    if case.reverse {
        sheets.reverse();
    }
    let mut sizes: Vec<(i64, i64)> = Vec::new();
    for (.., size) in &sheets {
        if !sizes.contains(size) {
            sizes.push(*size);
        }
    }
    let groups: Vec<Vec<_>> = if case.by_size {
        sizes.iter().map(|size| sheets.iter().copied().filter(|sheet| sheet.2 == *size).collect()).collect()
    } else {
        vec![sheets]
    };
    let mut jobs: Vec<Vec<usize>> = Vec::new();
    for group in groups {
        let mut room = 0;
        for (n, (sheet, weight, _)) in group.into_iter().enumerate() {
            if n == 0 || case.per_job.is_some() && weight > room {
                jobs.push(Vec::new());
                room = case.per_job.unwrap_or(0);
            }
            room = room.saturating_sub(weight);
            jobs.last_mut().unwrap().push(sheet);
        }
    }
    (!jobs.is_empty()).then_some(jobs)
}

/// Books of several documents, some in them twice, whole or in part: hidden and blank pages, parents that only some have,
/// spreads, odd and even, reverse order, sizes and page groups give the jobs that a page-by-page reading of the book gives.
#[test]
fn jobs_hold_the_pages_a_model_picks() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut jobs, mut refused, mut across) = (0, 0, 0);
    for _ in 0..80 {
        let shelf: Vec<Arc<Document>> = (0..1 + dice.roll(3)).map(|_| random_document(&mut dice)).collect();
        for _ in 0..40 {
            // Any of the documents in any order, one of them twice now and then.
            let documents: Vec<Arc<Document>> = (0..1 + dice.roll(4)).map(|_| shelf[dice.roll(shelf.len())].clone()).collect();
            let spreads = dice.one_in(3);
            let case = Case {
                spreads,
                keep_blank: dice.one_in(3),
                sequence: if spreads { 0 } else { dice.roll(3) },
                reverse: dice.one_in(2),
                by_size: dice.one_in(2),
                per_job: dice.one_in(3).then(|| 1 + dice.roll(5)),
            };
            let parents: Option<&[&str]> = [None, None, None, Some(&[][..]), Some(&["B-Side"][..])][dice.roll(5)];
            let sequence = ["all", "odd", "even"][case.sequence];
            let mut p = json!({
                "spreads": spreads, "printBlankPages": case.keep_blank, "sequence": sequence, "reverseOrder": case.reverse,
            });
            if let Some(names) = parents {
                p["parentPages"] = if names.is_empty() { json!(true) } else { json!([" b-side "]) };
            }
            let opts = export::options(&p, 1).unwrap();
            let order = PageOrder::parse("book.print", &p, spreads).unwrap();
            let members: Vec<Arc<MemberPages>> = documents.iter().map(|d| Arc::new(MemberPages::read(d, &p, &opts).unwrap())).collect();
            let pages = model_pages(&documents, parents);
            assert_eq!(check_parents(&p, &members).is_err(), pages.is_empty(), "{p}");
            let how = Grouping { order: &order, spreads, by_size: case.by_size, per_job: case.per_job };
            let plan = make_plan(&members, &how).ok();
            let got = plan.as_ref().map(|plan| {
                // Where each document's pages start in the book.
                let starts: Vec<usize> = (0..members.len()).map(|at| members[..at].iter().map(|member| member.pages.len()).sum()).collect();
                let sheets = |job: &super::plan::BookJob| {
                    let mut out = Vec::new();
                    for run in &job.runs {
                        let first = members[run.member].pages[0].page;
                        for page in run.pages.iter().map(|page| starts[run.member] + page - first) {
                            let sheet = if spreads { pages[page].spread } else { page };
                            if !spreads || !out.contains(&sheet) {
                                out.push(sheet);
                            }
                        }
                    }
                    out
                };
                plan.jobs.iter().map(sheets).collect::<Vec<_>>()
            });
            let want = if pages.is_empty() { None } else { model(&pages, &case) };
            assert_eq!(got, want, "{p}\n{case:?}\n{pages:?}");
            let Some(plan) = plan else {
                refused += 1;
                continue;
            };
            let hidden = pages.iter().filter(|page| page.hidden).count();
            assert_eq!(plan.left_out.iter().map(|left| left.hidden).sum::<usize>(), hidden, "{p}");
            assert_eq!(plan.sheets, want.unwrap().iter().map(Vec::len).sum::<usize>(), "{p}");
            let titles: std::collections::HashSet<&str> = plan.jobs.iter().map(|job| job.suffix.as_str()).collect();
            assert_eq!(titles.len(), plan.jobs.len(), "each job can be told apart");
            jobs += plan.jobs.len();
            across += plan.jobs.iter().filter(|job| job.runs.len() > 1).count();
        }
    }
    assert!(jobs > 1000 && refused > 50 && across > 200, "{jobs} jobs, {refused} refusals, {across} of several documents");
}

/// Saves a document of small pages that say `a1`, `a2` … for the name `a`, but for the `blank` ones (from 1), and closes it.
fn write(s: &mut Session, path: &Path, pages: usize, blank: &[usize]) {
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false, "width": 144, "height": 108, "margins": 9})).unwrap();
    for page in (1..=pages).filter(|page| !blank.contains(page)) {
        let frame = json!({"spread": page - 1, "rect": [10, 10, 120, 80], "content": "text", "text": format!("{name}{page}")});
        s.execute("frame.create", &frame).unwrap();
    }
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    s.execute("file.close", &json!({})).unwrap();
}

/// The book `Travels` of `a` (4 pages), `b` (3, its second blank) and `c` (2), numbered through, in a folder of its own.
fn book() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(format!("{name}.designcraft"));
    let mut s = Session::new();
    write(&mut s, &path("a"), 4, &[]);
    write(&mut s, &path("b"), 3, &[2]);
    write(&mut s, &path("c"), 2, &[]);
    s.execute("book.new", &json!({"path": dir.path().join("Travels.dcbook")})).unwrap();
    s.execute("book.add", &json!({"paths": [path("a"), path("b"), path("c")]})).unwrap();
    s.execute("book.paginate", &json!({})).unwrap();
    (dir, s)
}

/// What each page of each job says that `p` sends, the jobs' titles, and the command's result.
fn printed(s: &mut Session, p: &Value) -> (Vec<Vec<String>>, Vec<String>, Value) {
    let (mut sent, mut titles) = (Vec::new(), Vec::new());
    let result = print_with(s, p, craft_print::backend(), |pdf, job| {
        sent.push(pdf_text(pdf).into_iter().map(|text| text.trim().to_owned()).collect());
        titles.push(job.title.clone());
        Ok("ok".into())
    });
    (sent, titles, result.unwrap_or_else(|e| panic!("{p}: {e}")))
}

fn refusal(s: &mut Session, p: &Value) -> String {
    print_with(s, p, craft_print::backend(), |_, _| panic!("{p} was sent")).unwrap_err().to_string()
}

fn warned(result: &Value, text: &str) -> bool {
    result["warnings"].as_array().unwrap().iter().any(|warning| warning.as_str().unwrap().contains(text))
}

#[test]
fn the_documents_print_as_one_job_in_book_order() {
    let (_dir, mut s) = book();
    let (jobs, titles, r) = printed(&mut s, &json!({}));
    assert_eq!(jobs, [["a1", "a2", "a3", "a4", "b1", "", "b3", "c1", "c2"]]);
    assert_eq!((titles, &r["pages"], &r["warnings"]), (vec!["Travels".to_owned()], &json!(9), &json!([])));
    let members: Vec<_> = r["members"].as_array().unwrap().iter().map(|member| (member["index"].clone(), member["pages"].clone())).collect();
    assert_eq!(members, [(json!(0), json!(4)), (json!(1), json!(3)), (json!(2), json!(2))]);

    // Some of them, in whatever order they are named, and the whole job turned over.
    let some = printed(&mut s, &json!({"documents": [2, 0, 2], "reverseOrder": true, "copies": 2}));
    assert_eq!(some.0, [["c2", "c1", "a4", "a3", "a2", "a1"]]);
    assert_eq!(some.2["copies"], 2);
    // Odd pages of the job, not of each document: the fifth is the first of b.
    let odd = printed(&mut s, &json!({"sequence": "odd", "printBlankPages": false}));
    assert_eq!(odd.0, [["a1", "a3", "b1", "b3", "c2"]]);
    let even = printed(&mut s, &json!({"sequence": "even", "printBlankPages": false}));
    assert_eq!(even.0, [["a2", "a4", "c1"]], "the blank page keeps its number");
    assert_eq!(even.2["members"][1]["skippedBlank"], json!([2]));
    let parts = printed(&mut s, &json!({"pagesPerJob": 5}));
    assert_eq!(parts.0.iter().map(Vec::len).collect::<Vec<_>>(), [5, 4]);
    assert_eq!(parts.0.concat(), jobs.concat());

    // A dry run makes the same PDF and sends none.
    let dry = print_with(&mut s, &json!({"dryRun": true}), craft_print::backend(), |_, _| panic!("sent")).unwrap();
    assert_eq!((&dry["pages"], &dry["bytes"], &dry["submissions"]), (&r["pages"], &r["bytes"], &json!([])));
}

/// The saved file prints, also after it was saved again with other pages, and what isn't saved is said.
#[test]
fn the_saved_files_print_and_unsaved_changes_are_said() {
    let (dir, mut s) = book();
    let c = dir.path().join("c.designcraft");
    assert_eq!(printed(&mut s, &json!({"documents": [2]})).0, [["c1", "c2"]]);
    s.execute("file.open", &json!({"path": c})).unwrap();
    s.execute("layout.pages.insert", &json!({"count": 1, "after": 2})).unwrap();
    let (jobs, _, r) = printed(&mut s, &json!({"documents": [2]}));
    assert_eq!(jobs, [["c1", "c2"]]);
    assert!(warned(&r, "c.designcraft has unsaved changes; the saved file is printed"), "{r}");
    s.execute("file.save", &json!({})).unwrap();
    let (jobs, _, r) = printed(&mut s, &json!({"documents": [2]}));
    assert_eq!(jobs, [["c1", "c2", ""]]);
    assert!(!warned(&r, "unsaved"), "{r}");

    // A hidden spread is left out and counted.
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[0]).hidden = true;
        Ok(())
    })
    .unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let (jobs, _, r) = printed(&mut s, &json!({}));
    assert_eq!(jobs, [["a1", "a2", "a3", "a4", "b1", "", "b3", "c2", ""]]);
    assert_eq!((&r["skippedHidden"], &r["members"][2]["skippedHidden"]), (&json!(1), &json!(1)));

    // Another order numbers the pages anew.
    s.execute("file.close", &json!({})).unwrap();
    assert!(!warned(&r, "page numbering is out of date"), "{r}");
    s.execute("book.move", &json!({"from": 2, "to": 0})).unwrap();
    assert!(warned(&printed(&mut s, &json!({})).2, "page numbering is out of date"));
    s.execute("book.paginate", &json!({})).unwrap();
    assert!(!warned(&printed(&mut s, &json!({})).2, "page numbering is out of date"));
}

/// Every refusal names its reason, and one about a document names the document, before any page is made.
#[test]
fn a_print_that_cannot_work_sends_nothing() {
    let (dir, mut s) = book();
    std::fs::remove_file(dir.path().join("b.designcraft")).unwrap();
    for (p, why) in [
        (json!({}), "b.designcraft is missing or can't be read; replace or remove it before printing"),
        (json!({"pages": "1-3"}), "`pages` doesn't apply to a book"),
        (json!({"layouts": []}), "`layouts` doesn't apply to a book"),
        (json!({"separateJobs": true}), "`separateJobs`"),
        (json!({"useDocumentSettings": true}), "useDocumentSettings needs one document; a book has several"),
        (json!({"documents": []}), "`documents` is empty"),
        (json!({"documents": [9]}), "no document 9"),
        (json!({"documents": "all"}), "`documents` is an array"),
        (json!({"tagged": true}), "`tagged` isn't supported"),
        (json!({"documents": [0, 2], "parentPages": ["Z-None"]}), "none of the documents has a parent page `Z-None`"),
        (json!({"spreads": true, "sequence": "odd"}), "cannot be combined"),
        (json!({"pagesPerJob": 2, "copies": 2}), "`pagesPerJob` can't be combined"),
    ] {
        let said = refusal(&mut s, &p);
        assert!(said.contains(why) && !said.contains("file.print"), "{p}: {said}");
    }
    // A document that can't be read stops only the prints that take it, and leaves open what the numbers after it should be.
    let (jobs, _, r) = printed(&mut s, &json!({"documents": [2]}));
    assert_eq!((jobs, &r["warnings"]), (vec![vec!["c1".to_owned(), "c2".to_owned()]], &json!([])));
    s.execute("book.close", &json!({"discard": true})).unwrap();
    assert!(s.execute("book.print", &json!({"dryRun": true})).unwrap_err().to_string().contains("no book open"));
    // An index named ten thousand times is one document.
    let (_dir, mut s) = book();
    assert_eq!(printed(&mut s, &json!({"documents": vec![2; 10_000]})).2["pages"], 2);
}

/// Pages made into pictures and plates come from each document's own pages, and the settings a merge can keep apply to every
/// document.
#[test]
fn settings_apply_to_every_document() {
    let (_dir, mut s) = book();
    let plain = printed(&mut s, &json!({})).2;
    let (_, _, marked) = printed(&mut s, &json!({"marks": true, "standard": "x4"}));
    assert_eq!(marked["pages"], plain["pages"]);
    assert!(warned(&marked, "doesn't keep the PDF standard") && !warned(&plain, "PDF standard"), "{marked}");
    for (colors, lost) in [(json!({}), "merged"), (json!({"colorMode": "gray"}), "Composite Gray")] {
        let mut p = json!({"standard": "x4"});
        p.as_object_mut().unwrap().extend(colors.as_object().unwrap().clone());
        let job = printed(&mut s, &p).2;
        p["documents"] = json!([0, 1, 2]);
        let summary = s.execute("file.printSummary", &p).unwrap();
        for told in [&job, &summary] {
            let texts = told["warnings"].as_array().unwrap().iter().filter_map(Value::as_str);
            let about: Vec<&str> = texts.filter(|text| text.contains("PDF standard")).collect();
            assert!(about.len() == 1 && about[0].contains(lost), "{told}");
        }
    }
    let bitmap = printed(&mut s, &json!({"documents": [0, 2], "asBitmap": true, "bitmapResolution": 72})).2;
    let pages: Vec<_> = bitmap["bitmap"]["pages"].as_array().unwrap().iter().map(|page| page["document"].clone()).collect();
    assert_eq!(pages, [json!(0), json!(0), json!(0), json!(0), json!(2), json!(2)], "{bitmap}");
    let plates = printed(&mut s, &json!({"colorMode": "separations", "plateResolution": 150})).2;
    assert_eq!(plates["pages"], 8, "a black plate for each page but the blank one: {plates}");
    assert_eq!(plates["members"].as_array().unwrap().iter().map(|member| member["pages"].as_u64().unwrap()).sum::<u64>(), 8);
}

/// With `path` the merged pages go to one file and nothing to the spooler.
#[test]
fn a_book_is_saved_as_one_pdf() {
    let (dir, mut s) = book();
    let path = dir.path().join("Travels.pdf");
    let save = |s: &mut Session, more: Value| {
        let mut p = json!({"path": path, "copies": 2});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        print_with(s, &p, None, |_, _| panic!("{p}: a file is not submitted"))
    };
    let dry = save(&mut s, json!({"dryRun": true})).unwrap();
    assert!(!path.exists() && warned(&dry, "do not apply to a PDF file"), "{dry}");
    let r = save(&mut s, json!({})).unwrap();
    assert_eq!((&r["destination"], &r["path"], &r["command"]), (&json!("file"), &json!(path), &Value::Null));
    assert_eq!(pdf_text(&std::fs::read(&path).unwrap()).len(), 9);
    // One file holds one job.
    s.execute("file.open", &json!({"path": dir.path().join("c.designcraft")})).unwrap();
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[0]).pages[0].height += 50.0;
        Ok(())
    })
    .unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let why = save(&mut s, json!({"separateSizes": true})).unwrap_err().to_string();
    assert!(why.contains("`path` writes one file; use `separateSizes: false`"), "{why}");
}

/// The book, its documents, open or not, and the files they link stay as they are when a print is saved as a PDF.
#[test]
fn a_book_is_not_saved_over_its_own_files() {
    let (dir, mut s) = book();
    let photo = dir.path().join("photo.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 20, 20, 255])).save(&photo).unwrap();
    s.execute("file.open", &json!({"path": dir.path().join("b.designcraft")})).unwrap();
    s.execute("file.place", &json!({"path": photo, "x": 20, "y": 20})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    s.execute("file.close", &json!({})).unwrap();
    for (documents, name, why) in [
        (json!([0, 1, 2]), "Travels.dcbook", Some("the open book")),
        (json!([0]), "c.designcraft", Some("a document of the open book")),
        (json!([1]), "photo.png", Some("linked in the document")),
        // Not a file of the documents that print.
        (json!([0]), "photo.png", None),
    ] {
        let path = dir.path().join(name);
        let before = std::fs::read(&path).unwrap();
        let result = print_with(&mut s, &json!({"documents": documents, "path": path}), None, |_, _| panic!("a file is not submitted"));
        match why {
            Some(why) => assert!(result.unwrap_err().to_string().contains(why), "{name}"),
            None => assert!(result.is_ok()),
        }
        assert_eq!(std::fs::read(&path).unwrap() == before, why.is_some(), "{name}");
    }
}

/// The pages of a job go on sheets together, whatever document they are of, for a file as for a printer.
#[test]
fn a_book_goes_on_sheets_as_one_document_does() {
    let (dir, mut s) = book();
    let sizes = |pdf: &[u8]| designcraft_render::pdf_page_sizes(pdf).unwrap();
    let sheets = |s: &mut Session, p: &Value| {
        let mut sent = Vec::new();
        let result = print_with(s, p, craft_print::backend(), |pdf, _| {
            sent.push(pdf.to_vec());
            Ok("ok".into())
        });
        let result = result.unwrap_or_else(|e| panic!("{p}: {e}"));
        assert_eq!(result["sheets"], sent.iter().map(|pdf| sizes(pdf).len()).sum::<usize>(), "{p}");
        (sent, result)
    };
    let (plain, r) = sheets(&mut s, &json!({}));
    assert_eq!((&r["sheets"], &r["paper"], sizes(&plain[0]).len()), (&json!(9), &Value::Null, 9));

    // The pages are wider than tall, so the paper lies across.
    let (letter, r) = sheets(&mut s, &json!({"paper": {"size": "letter"}}));
    assert!(sizes(&letter[0]).iter().all(|size| (size.0 - 792.0).abs() < 0.1 && (size.1 - 612.0).abs() < 0.1));
    assert_eq!((&r["pages"], &r["paper"]["name"]), (&json!(9), &json!("Letter")));

    // Thumbnails run on from one document into the next, and start a sheet with each job.
    for per_sheet in [2, 4, 9, 16] {
        for (per_job, jobs) in [(None, vec![9]), (Some(5), vec![5, 4])] {
            let p = json!({"paper": {"size": "letter"}, "thumbnails": {"perSheet": per_sheet}, "pagesPerJob": per_job});
            let (_, r) = sheets(&mut s, &p);
            assert_eq!(r["sheets"], jobs.iter().map(|pages: &usize| pages.div_ceil(per_sheet)).sum::<usize>(), "{p}");
            assert_eq!(r["pages"], 9);
        }
    }

    // Every page has one size, so a document of 4 pages takes 4 of the 9 parts of the book's sheets.
    let tiled = json!({"paper": {"size": "letter"}, "scale": {"width": 800, "height": 800}, "tile": {"mode": "auto", "overlap": 18}});
    let count = |r: &Value| r["sheets"].as_u64().unwrap();
    let whole = count(&sheets(&mut s, &tiled).1);
    let mut first = tiled.clone();
    first["documents"] = json!([0]);
    let first = count(&sheets(&mut s, &first).1);
    assert!(first > 4 && whole * 4 == first * 9, "{first} of {whole}");
    let layout =
        s.execute("file.printLayout", &json!({"documents": [0, 1, 2], "paper": tiled["paper"], "scale": tiled["scale"], "tile": tiled["tile"]}));
    let layout = layout.unwrap();
    assert_eq!((&layout["sheetCount"], &layout["document"]["index"], &layout["paper"]["source"]), (&json!(first), &json!(0), &json!("paper")));

    // Plates each have a sheet of their own; pages without ink have none.
    let plates = json!({"paper": {"size": "a5"}, "colorMode": "separations", "plateResolution": 150});
    assert_eq!(sheets(&mut s, &plates).1["sheets"], 8);

    let path = dir.path().join("sheets.pdf");
    let r = print_with(&mut s, &json!({"path": path, "paper": {"size": "letter"}}), None, |_, _| panic!("a file is not submitted")).unwrap();
    assert!(!warned(&r, "paper"), "nobody is asked for the paper of a file: {r}");
    assert_eq!(sizes(&std::fs::read(&path).unwrap()), sizes(&letter[0]));
    let why = refusal(&mut s, &json!({"thumbnails": {"perSheet": 4}, "colorMode": "separations"}));
    assert!(why.contains("`thumbnails`") && !why.contains("file.print"), "{why}");
}

/// Parent pages print from the documents that have them.
#[test]
fn parent_pages_print_from_the_documents_that_have_them() {
    let (dir, mut s) = book();
    s.execute("file.open", &json!({"path": dir.path().join("b.designcraft")})).unwrap();
    s.edit(|d, _| {
        d.add_parent("B", "Side", 1, 12.0, Margins::uniform(9.0));
        Ok(())
    })
    .unwrap();
    let side = json!({"spread": {"kind": "parent", "index": 1}, "rect": [10, 10, 120, 80], "content": "text", "text": "side"});
    s.execute("frame.create", &side).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let (jobs, _, r) = printed(&mut s, &json!({"parentPages": ["B-Side"]}));
    assert_eq!(jobs, [["side"]]);
    assert_eq!(r["members"][0]["pages"], 0);
    assert_eq!(printed(&mut s, &json!({"parentPages": true})).2["pages"], 4, "one of a, two of b, one of c");
}

/// The dialog's queries describe the job `book.print` sends, and refuse what it refuses.
#[test]
fn the_summary_and_the_layout_describe_the_print() {
    let (dir, mut s) = book();
    let pages = |summary: &Value| {
        let general = summary["groups"].as_array().unwrap().iter().find(|group| group["id"] == "general").unwrap().clone();
        general["lines"].as_array().unwrap().iter().find(|line| line["key"] == "pages").unwrap()["value"].as_str().unwrap().to_owned()
    };
    let whole = json!({"documents": [0, 1, 2]});
    assert_eq!(pages(&s.execute("file.printSummary", &whole).unwrap()), "9 pages in 3 documents");
    let layout = s.execute("file.printLayout", &whole).unwrap();
    assert_eq!((&layout["document"]["index"], &layout["sheetCount"]), (&json!(0), &json!(4)));
    // The sheets are those the job has of the document, not all its pages.
    let even = s.execute("file.printLayout", &json!({"documents": [1, 2], "sequence": "even", "reverseOrder": true})).unwrap();
    assert_eq!((&even["document"]["index"], &even["sheetCount"], &even["sheets"][0]["positions"]), (&json!(1), &json!(1), &json!([2])));
    let refused = json!({"documents": [0, 1, 2], "pages": "2"});
    for query in ["file.printSummary", "file.printLayout"] {
        let said = s.execute(query, &refused).unwrap_err().to_string();
        assert!(said.contains(query) && said.contains("`pages` doesn't apply to a book"), "{said}");
    }
    std::fs::remove_file(dir.path().join("b.designcraft")).unwrap();
    assert!(s.execute("file.printSummary", &whole).unwrap_err().to_string().contains("b.designcraft is missing"));
}
