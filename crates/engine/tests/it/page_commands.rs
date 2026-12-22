//! Adding, duplicating and moving pages through the commands.
use designcraft_doc::{Document, PageId, SpreadId};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn session(params: Value) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &params).unwrap();
    s
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn ids(s: &Session) -> Vec<PageId> {
    doc(s).pages().map(|(_, _, p)| p.id).collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The command fails with `why` and leaves the document and its undo steps alone.
fn refused(s: &mut Session, id: &str, params: Value, why: &str) {
    let (before, steps) = (s.doc().unwrap().doc.clone(), undo_steps(s));
    let e = s.execute(id, &params).unwrap_err().to_string();
    assert!(e.contains(why), "{id} {params}: {e}");
    assert!(*before == *s.doc().unwrap().doc, "{id} {params} changed the document");
    assert_eq!(undo_steps(s), steps, "{id} {params}: undo step");
}

#[test]
fn a_page_added_is_like_the_page_it_follows_in_one_undo_step() {
    let mut s = session(json!({"pages": 5, "facingPages": false}));
    s.execute("layout.pageSize", &json!({"pages": [2], "width": 300.0, "height": 400.0})).unwrap();
    s.execute("layout.pages.applyParent", &json!({"pages": [4], "parent": null})).unwrap();
    let (old, steps) = (ids(&s), undo_steps(&s));
    let r = s.execute("layout.pages.add", &json!({"page": 1})).unwrap();
    assert_eq!((&r["page"], &r["pages"], &r["total"]), (&json!(2), &json!(1), &json!(6)));
    let (d, now) = (doc(&s), ids(&s));
    assert_eq!((&now[..2], &now[3..]), (&old[..2], &old[2..]));
    let like = |page: usize| d.page(page).map(|p| (p.width, p.height, p.parent)).unwrap();
    assert_eq!(like(2), like(1));
    assert_eq!(undo_steps(&s), steps + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(ids(&s), old);

    let r = s.execute("layout.pages.addAtEnd", &json!({})).unwrap();
    assert_eq!(r["page"], 5);
    assert_eq!(ids(&s)[..5], old[..]);
    assert_eq!(doc(&s).page(5).unwrap().parent, None::<SpreadId>, "the last page's [None]");
    for page in [json!(6), json!(-1), json!(1.5), json!("2")] {
        refused(&mut s, "layout.pages.add", json!({"page": page}), "no page");
    }
}

/// A spread that doesn't shuffle keeps its pages: the new page goes after all of it.
#[test]
fn a_page_added_inside_a_spread_that_does_not_shuffle_goes_after_it() {
    let mut s = session(json!({"pages": 5}));
    s.execute("layout.spreadShuffle", &json!({"spread": 1, "allow": false})).unwrap();
    let old = ids(&s);
    let r = s.execute("layout.pages.add", &json!({"page": 1})).unwrap();
    assert_eq!(r["page"], 3);
    assert_eq!(doc(&s).spreads[1].pages.iter().map(|p| p.id).collect::<Vec<_>>(), old[1..3]);
}

/// The next of a fixed run of numbers under `n`.
fn pick(seed: &mut u64, n: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed % n
}

/// The left edge of page `abs` on its spread, and that spread.
fn place(d: &Document, abs: usize) -> (f64, usize) {
    (d.page(abs).unwrap().x, d.page_loc(abs).unwrap().0)
}

/// Seven pages of different widths, some in a spread that doesn't shuffle, some hidden, some with a label of their own or
/// without a parent. Each has a vertical guide, and four frames told apart by their heights: one on it, one over its right
/// edge with its centre on it, one below it and one that starts below its bottom edge and ends on the pasteboard.
fn mixed_pages(seed: &mut u64) -> Session {
    let (facing, binding) = (pick(seed, 3) > 0, if pick(seed, 2) == 0 { "leftToRight" } else { "rightToLeft" });
    let mut s = session(json!({"pages": 7, "width": 300, "height": 400, "facingPages": facing, "binding": binding}));
    if pick(seed, 2) == 0 {
        s.execute("layout.pages.toSpread", &json!({"page": 4, "spread": 1})).unwrap();
    }
    for page in 0..7 {
        let size = json!({"pages": [page + 1], "width": 280 + 10 * page, "height": 400});
        s.execute("layout.pageSize", &size).unwrap();
        if pick(seed, 3) == 0 {
            s.execute("layout.pages.colorLabel", &json!({"pages": [page], "color": "Red"})).unwrap();
        }
        if pick(seed, 4) == 0 {
            s.execute("layout.pages.applyParent", &json!({"pages": [page], "parent": null})).unwrap();
        }
    }
    let spreads = doc(&s).spreads.len() as u64;
    if pick(seed, 2) == 0 {
        s.execute("layout.spreadVisibility", &json!({"spreads": [pick(seed, spreads)], "hidden": true})).unwrap();
    }
    for page in 0..7 {
        let (x, si) = place(doc(&s), page);
        let pi = doc(&s).page_loc(page).unwrap().1;
        s.execute("guide.add", &json!({"spread": si, "page": pi, "orientation": "vertical", "position": x + 40.0})).unwrap();
        let right = x + doc(&s).page(page).unwrap().width;
        let mut frame = |x0: f64, x1: f64, y0: f64, height: usize| {
            s.execute("frame.create", &json!({"spread": si, "rect": [x0, y0, x1, y0 + height as f64]})).unwrap();
        };
        frame(x + 50.0, x + 90.0, 60.0, 20 + page);
        frame(right - 60.0, right + 20.0, 60.0, 40 + page);
        frame(x + 50.0, x + 90.0, 430.0, 60 + page);
        frame(x + 50.0, x + 90.0, 390.0, 80 + page);
    }
    s
}

/// The frames of `d` that `known` lacks, by height, with their distance from the left edge of page `abs`, which they are on.
fn new_frames(d: &Document, known: &Document, abs: usize) -> Vec<(u64, i64)> {
    let items = d.spreads.iter().flat_map(|sp| sp.items.iter()).filter(|it| known.item(it.id).is_none());
    let mut found: Vec<(u64, i64)> = items
        .map(|it| {
            assert_eq!(d.page_of_item(it.id), Some(abs), "a copied object is on the copied page");
            (it.bounds().height().round() as u64, (it.bounds().x0 - place(d, abs).0).round() as i64)
        })
        .collect();
    found.sort_unstable();
    found
}

/// One page is copied with its settings, its guide and the objects on it, right after it or its spread, or at the end; the
/// other pages keep their order, size and visibility.
#[test]
fn a_duplicated_page_is_like_its_page_and_leaves_the_others_alone() {
    let seed: &mut u64 = &mut 0x9e37_79b9_7f4a_7c15;
    for case in 0..60 {
        let mut s = mixed_pages(seed);
        let before = doc(&s).clone();
        let (page, at_end) = (pick(seed, 7) as usize, pick(seed, 3) == 0);
        let (si, pi) = before.page_loc(page).unwrap();
        let source = &before.spreads[si];
        let at = if at_end {
            7
        } else if source.allow_shuffle {
            page + 1
        } else {
            page - pi + source.pages.len()
        };
        let steps = undo_steps(&s);
        let r = s.execute("layout.pages.duplicatePage", &json!({"page": page, "atEnd": at_end})).unwrap();
        let what = format!("case {case}: page {page}, at end {at_end}");
        assert_eq!((r["page"].as_u64(), undo_steps(&s)), (Some(at as u64), steps + 1), "{what}");
        let d = doc(&s);
        d.check().unwrap();

        let (old, mut now) = (before.pages().map(|(_, _, p)| p.id).collect::<Vec<_>>(), ids(&s));
        let copy = now.remove(at);
        assert_eq!(now, old, "{what}");
        assert!(!old.contains(&copy), "{what}");
        let (from, to) = (before.page(page).unwrap(), d.page(at).unwrap());
        assert_eq!((to.width, to.height, to.parent, &to.margins), (from.width, from.height, from.parent, &from.margins), "{what}");
        assert_eq!(to.color_label, from.color_label, "{what}");
        assert_eq!(to.guides.iter().map(|g| (g.position - to.x).round()).collect::<Vec<_>>(), [40.0], "{what}");
        let right = from.width.round() as i64;
        let on_page = [(20 + page as u64, 50), (40 + page as u64, right - 60), (80 + page as u64, 50)];
        assert_eq!(new_frames(d, &before, at), on_page, "{what}: the frame below the page stays behind");

        let hidden = |d: &Document| d.hidden_pages().into_iter().map(|abs| d.page(abs).unwrap().id).collect::<Vec<_>>();
        let mut kept = hidden(d);
        kept.retain(|id| *id != copy);
        assert_eq!(kept, hidden(&before), "{what}");
        assert_eq!(hidden(d).contains(&copy), source.hidden, "{what}");
        assert!(old.iter().all(|id| {
            let size = |d: &Document| d.pages().find(|(_, _, p)| p.id == *id).map(|(_, _, p)| (p.width, p.height));
            size(d) == size(&before)
        }));
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(*doc(&s) == before, "{what}: undo");
    }
}

/// The copy is numbered in its page's section, and its text is a story of its own.
#[test]
fn a_duplicated_page_stays_in_its_section_and_out_of_its_thread() {
    let mut s = session(json!({"pages": 4, "facingPages": false}));
    s.execute("layout.section", &json!({"page": 3, "startNumber": 1})).unwrap();
    let mut frames = Vec::new();
    for spread in 0..3 {
        let frame = json!({"spread": spread, "rect": [50, 50, 250, 90], "content": "text"});
        frames.push(s.execute("frame.create", &frame).unwrap()["id"].as_u64().unwrap());
    }
    s.execute("text.thread", &json!({"from": frames[0], "to": frames[1]})).unwrap();
    s.execute("text.thread", &json!({"from": frames[1], "to": frames[2]})).unwrap();
    let story = |d: &Document, frame: designcraft_doc::ItemId| d.item(frame).unwrap().text_frame().unwrap().story;
    let first = designcraft_doc::ItemId(frames[0]);
    let thread = doc(&s).story(story(doc(&s), first)).unwrap().clone();

    s.execute("layout.pages.duplicatePage", &json!({"page": 2})).unwrap();
    let d = doc(&s);
    assert_eq!((d.sections.iter().map(|sec| sec.start).max(), d.page_name(3).as_str()), (Some(2), "2"));
    let copy = d.spreads[3].items.first().unwrap();
    let copied = d.story(story(d, copy.id)).unwrap();
    assert_ne!(copied.id, thread.id);
    assert_eq!(copied.frames, [copy.id]);
    assert_eq!(*d.story(thread.id).unwrap(), thread);
}

#[test]
fn duplicate_page_refuses_what_it_cannot_copy() {
    let mut s = session(json!({"pages": 2}));
    refused(&mut s, "layout.pages.duplicatePage", json!({"page": 2}), "no page 2");
    refused(&mut s, "layout.pages.duplicatePage", json!({}), "missing `page`");
    refused(&mut s, "layout.pages.duplicatePage", json!({"page": 0, "atEnd": "yes"}), "`atEnd` is true or false");
}

/// Overridden parent items are copied with the page, as overrides: the parent's own don't show under them.
#[test]
fn a_duplicated_page_keeps_its_overrides_and_transition() {
    let mut s = session(json!({"pages": 2, "facingPages": false}));
    let parent = doc(&s).parents[0].id.0;
    s.execute("layout.parents.edit", &json!({"parent": parent})).unwrap();
    let on = json!({"spread": {"kind": "parent", "index": 0}, "rect": [50, 50, 250, 90]});
    s.execute("frame.create", &on).unwrap();
    s.execute("layout.parents.edit", &json!({"on": false})).unwrap();
    s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap();
    assert_eq!(doc(&s).page(0).unwrap().overridden.len(), 1);
    s.edit(|d, _| {
        std::sync::Arc::make_mut(&mut d.spreads[0]).pages[0].view_rotation = 1;
        Ok(())
    })
    .unwrap();
    for command in [("layout.pages.duplicatePage", json!({"page": 0})), ("layout.pages.duplicateSpread", json!({"spread": 0}))] {
        s.execute(command.0, &command.1).unwrap();
        let d = doc(&s);
        let (page, copy) = (d.page(0).unwrap(), d.page(1).unwrap());
        assert_eq!((&copy.overridden, copy.view_rotation), (&page.overridden, 1), "{}", command.0);
        assert_eq!(d.spreads[1].items.first().unwrap().overrides, d.spreads[0].items.first().unwrap().overrides);
    }
}

#[test]
fn pages_move_by_range_and_by_name() {
    let mut s = session(json!({"pages": 10, "facingPages": false}));
    let old = ids(&s);
    let order = |s: &Session, old: &[PageId]| ids(s).iter().map(|id| old.iter().position(|o| o == id).unwrap() + 1).collect::<Vec<_>>();
    s.execute("layout.pages.move", &json!({"pages": "3-5", "after": 8})).unwrap();
    assert_eq!(order(&s, &old), [1, 2, 6, 7, 8, 9, 3, 4, 5, 10]);
    for params in [json!({"pages": "2", "before": 1}), json!({"pages": [6, 7, 8], "before": 7}), json!({"pages": "all", "before": 0})] {
        refused(&mut s, "layout.pages.move", params, "The pages are already there");
    }

    let mut s = session(json!({"pages": 6, "facingPages": false}));
    s.execute("layout.section", &json!({"page": 4, "style": "lowerLetters", "startNumber": 1})).unwrap();
    let old = ids(&s);
    s.execute("layout.pages.move", &json!({"pages": "b", "pageNumbering": "section", "before": 6})).unwrap();
    assert_eq!(order(&s, &old), [1, 2, 3, 4, 6, 5]);
    refused(&mut s, "layout.pages.move", json!({"pages": "b", "before": 0}), "page `b`");
    refused(&mut s, "layout.pages.move", json!({"pages": "z", "pageNumbering": "section", "before": 0}), "page `z` does not exist");
    refused(&mut s, "layout.pages.move", json!({"pages": "5-2", "before": 0}), "backwards");
    refused(&mut s, "layout.pages.move", json!({"pages": "1,".repeat(10_000), "before": 0}), "layout.pages.move");
}
