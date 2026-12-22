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
