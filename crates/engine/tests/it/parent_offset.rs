//! `layout.parentOffset`: a page shows its parent's items away from their place, in everything that draws, places or
//! exports them.
use designcraft_doc::{ItemId, SpreadRef};
use designcraft_engine::tools::{Mods, PointerEvent, PointerKind, ToolKey, parent_overlay};
use designcraft_engine::{Session, ViewInfo};
use designcraft_geom::{Point, Rect, Vec2};
use designcraft_render::Renderer;
use serde_json::{Value, json};

/// Two single pages, 400 x 600 pt, on one parent that has a black 100 pt square at (100, 100). The first page is 20 pt
/// narrower than the parent.
fn session() -> (Session, ItemId) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 2, "facingPages": false, "width": 400, "height": 600}));
    let square = run(&mut s, "frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [100, 100, 200, 200]}));
    run(&mut s, "object.fill", json!({"ids": [square["id"]], "swatch": "[Black]"}));
    run(&mut s, "layout.pageSize", json!({"pages": [1], "width": 380}));
    run(&mut s, "edit.deselectAll", json!({}));
    (s, ItemId(square["id"].as_u64().unwrap()))
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn offset(s: &Session, page: usize) -> [f64; 2] {
    s.doc().unwrap().doc.page(page).unwrap().parent_offset
}

/// [`offset`] without the last digits a drag through canvas coordinates leaves.
fn dragged(s: &Session) -> [f64; 2] {
    offset(s, 0).map(|v| (v * 1e6).round() / 1e6)
}

/// Whether page `page` is dark at `p`.
fn dark(s: &Session, page: usize, p: (usize, usize)) -> bool {
    let image = Renderer::new().render_page(&s.doc().unwrap().doc, &s.cache, page, 1.0, false, &Default::default()).unwrap();
    let at = (p.1 * image.width as usize + p.0) * 4;
    image.pixels[at..at + 3].iter().all(|v| *v < 100)
}

#[test]
fn every_consumer_shows_the_parents_items_moved_on_that_page_alone() {
    let (mut s, square) = session();
    let before = s.doc().unwrap().doc.clone();
    let undo = steps(&s);
    assert!(dark(&s, 0, (105, 105)) && !dark(&s, 0, (225, 205)));
    let r = run(&mut s, "layout.parentOffset", json!({"pages": [1], "x": 30, "y": 10}));
    assert_eq!(r, json!({"pages": 1, "offsets": [[30.0, 10.0]]}));

    assert!(!dark(&s, 0, (105, 105)) && dark(&s, 0, (225, 205)), "drawn moved");
    assert!(dark(&s, 1, (105, 105)) && !dark(&s, 1, (225, 205)), "the other page is as it was");
    let d = &s.doc().unwrap().doc;
    assert_eq!((&d.parents, &d.spreads[1]), (&before.parents, &before.spreads[1]));
    let moved = Rect::new(130.0, 110.0, 230.0, 210.0);
    let in_pdf: Vec<Rect> = designcraft_pdf::shown_parent_items(d, 0, 0).iter().map(|(xf, it)| xf.transform_rect_bbox(it.bounds())).collect();
    assert_eq!(in_pdf, [moved]);
    // An override is made where the page shows the item.
    let ids = run(&mut s, "layout.overrideParentItems", json!({"page": 0}))["ids"].clone();
    let copy = s.doc().unwrap().doc.item(ItemId(ids[0].as_u64().unwrap())).unwrap();
    assert_eq!((copy.bounds(), copy.overrides), (moved, Some(square)));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((offset(&s, 0), steps(&s)), ([0.0; 2], undo));
}

#[test]
fn offsets_add_up_reset_and_are_refused_before_any_page_changes() {
    let (mut s, _) = session();
    run(&mut s, "layout.parentOffset", json!({"pages": [1, 2], "dx": 5}));
    let r = run(&mut s, "layout.parentOffset", json!({"pages": [2, 1, 2], "dx": 5, "y": -3}));
    assert_eq!(r["offsets"], json!([[10.0, -3.0], [10.0, -3.0]]));
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": null}));
    let (before, undo) = (s.doc().unwrap().doc.clone(), steps(&s));
    for params in [
        json!({"pages": [1, 2], "x": 1}),
        json!({"pages": [1], "x": 1, "dx": 1}),
        json!({"pages": [1]}),
        json!({"pages": [1], "reset": true, "x": 1}),
        json!({"pages": [1], "x": 100_001}),
        json!({"pages": [1], "dy": 1e308}),
        json!({"pages": [1], "x": "far"}),
        json!({"pages": [0], "x": 1}),
        json!({"pages": [3], "x": 1}),
        json!({"pages": [], "x": 1}),
        json!({"x": 1}),
    ] {
        assert!(s.execute("layout.parentOffset", &params).is_err(), "{params}");
        assert_eq!((&s.doc().unwrap().doc, steps(&s)), (&before, undo), "{params}");
    }
    // Page 2 has no parent now, and keeps its offset for the next one.
    assert_eq!(offset(&s, 1), [10.0, -3.0]);
    run(&mut s, "layout.parentOffset", json!({"pages": [1, 2], "reset": true}));
    assert_eq!((offset(&s, 0), offset(&s, 1)), ([0.0; 2], [0.0; 2]));
}

/// A parent based on another keeps where it shows that one, for the pages based on it.
#[test]
fn a_page_saved_as_a_parent_keeps_what_it_shows_in_place() {
    let (mut s, square) = session();
    run(&mut s, "layout.parentOffset", json!({"pages": [1], "x": 30, "y": 10}));
    let shift = |s: &Session, sr, page| s.doc().unwrap().doc.shown_parent_items(sr, page).iter().find(|i| i.item.id == square).unwrap().shift;
    run(&mut s, "layout.parents.fromSpread", json!({"pages": [0]}));
    let made = s.doc().unwrap().doc.parents.len() - 1;
    assert_eq!(shift(&s, SpreadRef::Parent(made), 0), Vec2::new(30.0, 10.0));
    let id = s.doc().unwrap().doc.parents[made].id.0;
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": id}));
    assert_eq!(shift(&s, SpreadRef::Doc(1), 0), Vec2::new(30.0, 10.0));
    run(&mut s, "layout.parentOffset", json!({"pages": [2], "x": 1, "y": 2}));
    assert_eq!(shift(&s, SpreadRef::Doc(1), 0), Vec2::new(31.0, 12.0), "and the page's own offset comes on top");
}

#[test]
fn dragging_the_overlays_edge_moves_the_parents_items_in_one_step() {
    let (mut s, _) = session();
    s.set_tool("page");
    run(&mut s, "layout.pageOptions", json!({"pages": [1], "showParentOverlay": true}));
    let v = ViewInfo::at_zoom(1.0);
    let overlay = |s: &Session| {
        let d = &s.doc().unwrap().doc;
        s.layout().slot(SpreadRef::Doc(0)).unwrap().xf.transform_rect_bbox(parent_overlay::overlay_rect(d, SpreadRef::Doc(0), 0).unwrap())
    };
    let send = |s: &mut Session, kind, p: Point, shift| {
        s.pointer(&PointerEvent::new(kind, p.x, p.y).with_mods(Mods { shift, ..Default::default() }), v).unwrap();
    };
    // A quarter along the top edge, clear of the page's handles.
    let grip = |s: &Session| Point::new(overlay(s).x0 + 90.0, overlay(s).y0);
    let undo = steps(&s);
    let at = grip(&s);
    send(&mut s, PointerKind::Down, at, false);
    send(&mut s, PointerKind::Drag, at + Vec2::new(30.0, 10.0), false);
    send(&mut s, PointerKind::Up, at + Vec2::new(30.0, 10.0), false);
    assert_eq!((offset(&s, 0), steps(&s)), ([0.0; 2], undo), "nothing moves before the page is selected");

    run(&mut s, "layout.selectPage", json!({"page": 1}));
    let was = overlay(&s);
    send(&mut s, PointerKind::Down, at, false);
    send(&mut s, PointerKind::Drag, at + Vec2::new(30.0, 10.0), false);
    assert_eq!(dragged(&s), [30.0, 10.0], "the page follows the drag");
    assert!((overlay(&s).origin() - was.origin() - Vec2::new(30.0, 10.0)).hypot() < 1e-6, "and so does the overlay");
    send(&mut s, PointerKind::Up, at + Vec2::new(30.0, 10.0), false);
    assert_eq!((dragged(&s), steps(&s)), ([30.0, 10.0], undo + 1));

    let at = grip(&s);
    send(&mut s, PointerKind::Down, at, false);
    send(&mut s, PointerKind::Drag, at + Vec2::new(-40.0, 8.0), true);
    assert_eq!(dragged(&s), [-10.0, 10.0], "Shift keeps to the longer axis");
    s.tool_key(ToolKey::Escape, Mods::default(), v).unwrap();
    send(&mut s, PointerKind::Up, at + Vec2::new(-40.0, 8.0), true);
    assert_eq!((dragged(&s), steps(&s)), ([30.0, 10.0], undo + 1), "Escape puts it back");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(offset(&s, 0), [0.0; 2]);
}

fn override_on(s: &mut Session, page: usize) -> ItemId {
    let r = run(s, "layout.overrideParentItems", json!({"page": page}));
    ItemId(r["ids"][0].as_u64().unwrap())
}

fn at(s: &Session, id: ItemId) -> Point {
    s.doc().unwrap().doc.item(id).unwrap().bounds().origin()
}

fn follows_place(s: &Session, id: ItemId) -> bool {
    let it = s.doc().unwrap().doc.item(id).unwrap();
    it.follows.as_ref().is_some_and(|f| f.groups().contains(&designcraft_doc::FollowGroup::Transform))
}

/// PAG-P05-S15: a local override moves with what its page shows of the parent, in the same step, and goes on following.
/// One that was moved by hand stays.
#[test]
fn overrides_that_follow_their_place_move_with_the_parents_items() {
    let (mut s, square) = session();
    let [first, second] = [0, 1].map(|page| override_on(&mut s, page));
    run(&mut s, "transform.move", json!({"ids": [second.0], "dx": 10, "dy": 0}));
    let undo = steps(&s);
    run(&mut s, "layout.parentOffset", json!({"pages": [1], "dx": 20, "dy": -5}));
    assert_eq!((at(&s, first), at(&s, second)), (Point::new(120.0, 95.0), Point::new(110.0, 100.0)));
    assert!(follows_place(&s, first) && steps(&s) == undo + 1);

    run(&mut s, "object.fill", json!({"ids": [square.0], "swatch": "[Paper]"}));
    let fill = |s: &Session, id: ItemId| s.doc().unwrap().doc.item(id).unwrap().fill.swatch.clone();
    assert_eq!((fill(&s, first), fill(&s, second)), ("[Paper]".to_owned(), "[Paper]".to_owned()));
    assert_eq!(at(&s, first), Point::new(120.0, 95.0), "a change of the parent item keeps the page's offset");
    assert!(follows_place(&s, first) && !follows_place(&s, second));
    run(&mut s, "transform.move", json!({"ids": [square.0], "dx": 1, "dy": 1}));
    assert_eq!((at(&s, first), at(&s, second)), (Point::new(121.0, 96.0), Point::new(110.0, 100.0)));

    // A drag previews from where it began, and Escape leaves nothing behind.
    s.begin_interaction("Parent Position").unwrap();
    for x in [30, 50] {
        s.preview("layout.parentOffset", json!({"pages": [1], "x": x})).unwrap();
        assert_eq!(at(&s, first), Point::new(101.0 + f64::from(x), 96.0));
    }
    s.cancel_interaction();
    assert_eq!(at(&s, first), Point::new(121.0, 96.0));

    run(&mut s, "layout.parentOffset", json!({"pages": [1, 2], "reset": true}));
    assert_eq!((at(&s, first), at(&s, second)), (Point::new(101.0, 101.0), Point::new(110.0, 100.0)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(at(&s, first), Point::new(121.0, 96.0));
}

/// An override moved by hand before its own page's offset changes stays, and is the page's own from then on.
#[test]
fn an_override_moved_by_hand_stays_when_its_pages_offset_changes() {
    let (mut s, square) = session();
    let copy = override_on(&mut s, 0);
    run(&mut s, "object.fill", json!({"ids": [copy.0], "swatch": "[Paper]"}));
    run(&mut s, "transform.move", json!({"ids": [copy.0], "dx": 10, "dy": 0}));
    run(&mut s, "layout.parentOffset", json!({"pages": [1], "dx": 20}));
    assert_eq!(at(&s, copy), Point::new(110.0, 100.0));
    assert!(!follows_place(&s, copy));
    run(&mut s, "transform.move", json!({"ids": [square.0], "dx": 40, "dy": 0}));
    assert_eq!(at(&s, copy), Point::new(110.0, 100.0));
}

/// An override of an item of the parent's base stands where the page showed the item, with the offsets of the page and of
/// the parent page in between, and moves with the page's.
#[test]
fn an_override_of_a_base_item_moves_with_the_offsets_along_the_chain() {
    let (mut s, square) = session();
    run(&mut s, "layout.parentOffset", json!({"pages": [1], "x": 30, "y": 10}));
    run(&mut s, "layout.parents.fromSpread", json!({"pages": [0]}));
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": "B"}));
    run(&mut s, "layout.parentOffset", json!({"pages": [2], "x": 5}));
    let shown = |s: &Session| {
        let d = &s.doc().unwrap().doc;
        d.shown_parent_items(SpreadRef::Doc(1), 0).iter().find(|i| i.item.id == square).map(|i| i.item.bounds().origin() + i.shift)
    };
    let place = shown(&s).unwrap();
    assert_eq!(place, Point::new(135.0, 110.0));
    let copy = override_on(&mut s, 1);
    assert_eq!(at(&s, copy), place);
    assert!(follows_place(&s, copy));
    run(&mut s, "layout.parentOffset", json!({"pages": [2], "x": 0}));
    assert_eq!(at(&s, copy), Point::new(130.0, 110.0));
}
