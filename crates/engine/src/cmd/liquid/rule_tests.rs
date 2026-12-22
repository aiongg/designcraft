use std::sync::Arc;

use designcraft_doc::{AssetId, Content, Fill, Fitting, FlexSize, Graphic, Item, ItemId, LiquidRule, Stroke};
use designcraft_geom::{Affine, Point, Rect, Vec2, shapes};
use serde_json::{Value, json};

use crate::Session;

/// One 600 × 800 pt page with this page rule.
fn page(rule: &str) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 600, "height": 800, "margins": 36})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": rule})).unwrap();
    s
}

fn frame(s: &mut Session, rect: [f64; 4]) -> ItemId {
    ItemId(s.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].as_u64().unwrap())
}

fn change(s: &mut Session, id: ItemId, f: impl FnOnce(&mut Item)) {
    s.edit(|d, _| {
        f(d.item_mut(id).unwrap());
        Ok(())
    })
    .unwrap();
}

fn liquid_guide(s: &mut Session, orientation: &str, position: f64) {
    s.execute("guide.add", &json!({"spread": 0, "page": 0, "orientation": orientation, "position": position, "liquid": true})).unwrap();
}

fn resize(s: &mut Session, size: Value) -> Value {
    let mut params = json!({"pages": [1]});
    for (key, value) in size.as_object().unwrap() {
        params[key] = value.clone();
    }
    s.execute("layout.pageSize", &params).unwrap()
}

fn item(s: &Session, id: ItemId) -> Item {
    s.doc().unwrap().doc.item(id).unwrap().clone()
}

fn bounds(s: &Session, id: ItemId) -> Rect {
    item(s, id).bounds()
}

fn guides(s: &Session) -> Vec<f64> {
    s.doc().unwrap().doc.spreads[0].pages[0].guides.iter().map(|g| g.position).collect()
}

fn undo(s: &mut Session) {
    s.execute("edit.undo", &json!({})).unwrap();
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

#[track_caller]
fn near_rect(a: Rect, b: Rect) {
    assert!([a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 1e-6), "{a:?} is not {b:?}");
}

/// How large text in a frame or a member of a group shows, along x and y.
fn shown_scale(outer: Affine, it: &Item) -> (f64, f64) {
    let [a, b, c, d, ..] = (outer * it.xf).as_coeffs();
    (a.hypot(b), c.hypot(d))
}

#[test]
fn scale_makes_the_page_a_scaled_copy_with_gaps() {
    for strokes in [true, false] {
        let mut s = page("scale");
        s.prefs.scale_strokes = strokes;
        let id = frame(&mut s, [100.0, 100.0, 300.0, 200.0]);
        change(&mut s, id, |it| it.stroke = Stroke { weight: 4.0, ..Default::default() });
        let members = [[50.0, 300.0, 150.0, 400.0], [250.0, 300.0, 350.0, 400.0]].map(|r| frame(&mut s, r).0);
        let group = ItemId(s.execute("object.group", &json!({"ids": members})).unwrap()["id"].as_u64().unwrap());
        let made = s.execute("frame.create", &json!({"rect": [100, 500, 300, 600], "content": "text", "text": "Text"})).unwrap();
        let text = ItemId(made["id"].as_u64().unwrap());
        let before = [id, group, text].map(|id| bounds(&s, id));
        resize(&mut s, json!({"width": 300}));
        // Half the size about the centres (300, 400) and (150, 400).
        for (id, was) in [id, group, text].into_iter().zip(before) {
            let place = |p: Point| Point::new(150.0, 400.0) + (p - Point::new(300.0, 400.0)) * 0.5;
            near_rect(bounds(&s, id), Rect::from_points(place(was.origin()), place(Point::new(was.x1, was.y1))));
        }
        near(item(&s, id).stroke.weight, if strokes { 2.0 } else { 4.0 });
        near(shown_scale(Affine::IDENTITY, &item(&s, text)).0, 0.5);
        undo(&mut s);
        assert_eq!([id, group, text].map(|id| bounds(&s, id)), before);
    }
}

#[test]
fn guide_based_stretches_what_a_liquid_guide_crosses_and_can_be_reversed() {
    let mut s = page("guideBased");
    let (a, b) = (frame(&mut s, [100.0, 100.0, 300.0, 200.0]), frame(&mut s, [400.0, 100.0, 500.0, 200.0]));
    liquid_guide(&mut s, "vertical", 200.0);
    s.execute("guide.add", &json!({"spread": 0, "page": 0, "orientation": "vertical", "position": 150})).unwrap();
    resize(&mut s, json!({"width": 1200}));
    near_rect(bounds(&s, a), Rect::new(200.0, 100.0, 600.0, 200.0));
    near_rect(bounds(&s, b), Rect::new(850.0, 100.0, 950.0, 200.0));
    assert_eq!(guides(&s), [400.0, 150.0], "an ordinary guide stays");
    resize(&mut s, json!({"width": 600}));
    near_rect(bounds(&s, a), Rect::new(100.0, 100.0, 300.0, 200.0));
    near_rect(bounds(&s, b), Rect::new(400.0, 100.0, 500.0, 200.0));
    assert_eq!(guides(&s), [200.0, 150.0]);
    undo(&mut s);
    near(bounds(&s, a).width(), 400.0);
    undo(&mut s);
    near(bounds(&s, a).width(), 200.0);
}

#[test]
fn object_based_pins_keep_the_distance_from_the_page_edges() {
    let mut s = page("objectBased");
    let ids = [[40.0, 100.0, 200.0, 200.0], [100.0, 300.0, 160.0, 400.0], [300.0, 500.0, 360.0, 600.0]].map(|r| frame(&mut s, r));
    s.execute("liquid.object", &json!({"ids": [ids[0].0], "pinLeft": true, "pinRight": true})).unwrap();
    s.execute("liquid.object", &json!({"ids": [ids[1].0], "pinLeft": true, "resizeWidth": false})).unwrap();
    let before = ids.map(|id| bounds(&s, id));
    let r = resize(&mut s, json!({"width": 900}));
    near_rect(bounds(&s, ids[0]), Rect::new(40.0, 100.0, 500.0, 200.0));
    near_rect(bounds(&s, ids[1]), before[1]);
    near_rect(bounds(&s, ids[2]), Rect::new(450.0, 500.0, 540.0, 600.0));
    assert_eq!(r["adapted"], json!({"pages": 1, "moved": 0, "resized": 2, "guidesMoved": 0}));
    undo(&mut s);
    // The pins count on object-based pages only.
    s.execute("liquid.pageRule", &json!({"rule": "off"})).unwrap();
    let r = resize(&mut s, json!({"width": 900}));
    assert_eq!((r.get("adapted"), ids.map(|id| bounds(&s, id))), (None, before));
}

#[test]
fn turned_and_round_shapes_groups_and_containers_stay_whole() {
    let mut s = page("guideBased");
    liquid_guide(&mut s, "vertical", 300.0);
    let turned = frame(&mut s, [250.0, 50.0, 350.0, 90.0]);
    change(&mut s, turned, |it| it.xf = Affine::rotate_about(std::f64::consts::FRAC_PI_4, (300.0, 70.0)));
    let round = frame(&mut s, [240.0, 150.0, 360.0, 210.0]);
    change(&mut s, round, |it| it.path = shapes::ellipse(it.path.bounds().unwrap()));
    let made = s.execute("frame.create", &json!({"rect": [220, 300, 280, 350], "content": "text", "text": "Text"})).unwrap();
    let members = [ItemId(made["id"].as_u64().unwrap()), frame(&mut s, [320.0, 300.0, 380.0, 350.0])];
    let group = ItemId(s.execute("object.group", &json!({"ids": members.map(|id| id.0)})).unwrap()["id"].as_u64().unwrap());
    let kids = [[200.0, 500.0, 240.0, 540.0], [270.0, 500.0, 310.0, 540.0], [340.0, 500.0, 380.0, 540.0]].map(|r| frame(&mut s, r));
    s.execute("selection.set", &json!({"ids": kids.map(|id| id.0)})).unwrap();
    let container = ItemId(s.execute("flex.add", &json!({})).unwrap()["id"].as_u64().unwrap());
    let sides = [turned, round].map(|id| item(&s, id).inner_bounds());
    let gap = |s: &Session| {
        let [a, b] = members.map(|id| bounds(s, id));
        (b.x0 - a.x1) / a.width()
    };
    let (was_gap, was) = (gap(&s), bounds(&s, container));
    resize(&mut s, json!({"width": 900}));

    for (id, side) in [turned, round].into_iter().zip(sides) {
        let (it, now) = (item(&s, id), item(&s, id).inner_bounds());
        assert!((now.width() / now.height() - side.width() / side.height()).abs() < 1e-6, "{now:?} from {side:?}");
        let [a, b, c, d, ..] = it.xf.as_coeffs();
        near(a * c + b * d, 0.0);
        near(bounds(&s, id).center().x, 450.0);
    }
    near_rect(bounds(&s, group), Rect::new(330.0, 300.0, 570.0, 350.0));
    near(gap(&s), was_gap);
    let it = item(&s, group);
    near(shown_scale(it.xf, &it.children()[0]).0, 1.0);

    let it = item(&s, container);
    near(it.bounds().width(), was.width() * 1.5);
    assert_eq!(it.flex.as_ref().map(|f| (f.width, f.height)), Some((FlexSize::Fixed, FlexSize::Auto)));
    let placed: Vec<Rect> = it.children().iter().map(|c| it.xf.transform_rect_bbox(c.bounds())).collect();
    assert_eq!(placed.len(), 3);
    assert!(placed.iter().all(|r| (r.width() - 40.0).abs() < 1e-6 && (r.height() - 40.0).abs() < 1e-6), "{placed:?}");
    // Space Between: laid out over the new width.
    near(placed[0].x0, it.bounds().x0);
    near(placed[2].x1, it.bounds().x1);
}

fn place_image(s: &mut Session, id: ItemId, auto_fit: Fitting) {
    let (corner, back) = (bounds(s, id).origin().to_vec2(), item(s, id).xf.inverse());
    let graphic = Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset: AssetId(1),
        size: (400.0, 100.0),
        xf: back * Affine::translate(corner + Vec2::new(-30.0, 0.0)),
        clip: None,
        auto_fit,
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Fill::none(),
        color: None,
    };
    change(s, id, |it| it.content = Content::Graphic(graphic));
}

#[test]
fn frames_crop_their_image_unless_they_fit_it_and_auto_size_text_keeps_its_height() {
    let mut s = page("objectBased");
    let plain = frame(&mut s, [100.0, 50.0, 300.0, 150.0]);
    place_image(&mut s, plain, Fitting::None);
    let fitted = frame(&mut s, [100.0, 200.0, 300.0, 300.0]);
    place_image(&mut s, fitted, Fitting::FillProportionally);
    let made = s.execute("frame.create", &json!({"rect": [100, 400, 300, 500], "content": "text", "text": "Text"})).unwrap();
    let text = ItemId(made["id"].as_u64().unwrap());
    s.execute("object.textFrameOptions", &json!({"ids": [text.0], "autoSize": "heightOnly", "autoSizeReference": "topLeft"})).unwrap();
    let (text_was, steps) = (bounds(&s, text), s.doc().unwrap().history.undo.len());
    resize(&mut s, json!({"width": 900}));
    let image = |s: &Session, id| item(s, id).xf * item(s, id).graphic().unwrap().xf;
    near_rect(bounds(&s, plain), Rect::new(150.0, 50.0, 450.0, 150.0));
    let [a, _, _, d, x, y] = image(&s, plain).as_coeffs();
    assert!([a - 1.0, d - 1.0, x - 120.0, y - 50.0].iter().all(|v| v.abs() < 1e-6), "the image keeps its size and place in the frame");
    let [a, _, _, d, ..] = image(&s, fitted).as_coeffs();
    near(a, d);
    assert!(400.0 * a >= 300.0 - 1e-6 && 100.0 * d >= 100.0 - 1e-6, "the image fills the wider frame");
    let text_is = bounds(&s, text);
    near(text_is.width(), 300.0);
    near(text_is.height(), text_was.height());
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
}

/// Objects pasted into a frame keep their size, too, and move with the frame's corner.
#[test]
fn content_pasted_into_a_frame_keeps_its_size() {
    let mut s = page("objectBased");
    let (id, inside) = (frame(&mut s, [100.0, 100.0, 300.0, 200.0]), frame(&mut s, [120.0, 110.0, 180.0, 160.0]));
    s.edit(|d, _| {
        let items = vec![Arc::new(d.item(inside).unwrap().clone())];
        Arc::make_mut(&mut d.spreads[0]).items.retain(|it| it.id == id);
        d.item_mut(id).unwrap().content = Content::Group { items };
        Ok(())
    })
    .unwrap();
    resize(&mut s, json!({"width": 900}));
    let it = item(&s, id);
    near_rect(it.bounds(), Rect::new(150.0, 100.0, 450.0, 200.0));
    near_rect(it.xf.transform_rect_bbox(it.children()[0].bounds()), Rect::new(170.0, 110.0, 230.0, 160.0));
}

#[test]
fn locked_and_hidden_objects_follow_the_rule_and_the_pasteboard_stays_beside_the_page() {
    let mut s = page("objectBased");
    let ids = [(); 4].map(|()| frame(&mut s, [100.0, 100.0, 300.0, 200.0]));
    let notes = [[-80.0, 100.0, -20.0, 160.0], [-560.0, 100.0, -500.0, 160.0]].map(|r| frame(&mut s, r));
    s.execute("object.lock", &json!({"ids": [ids[1].0]})).unwrap();
    s.edit(|d, _| {
        d.item_mut(ids[2]).unwrap().hidden = true;
        let layer = designcraft_doc::LayerId(d.alloc());
        d.layers.push(designcraft_doc::Layer { id: layer, visible: false, ..d.layers[0].clone() });
        d.item_mut(ids[3]).unwrap().layer = layer;
        Ok(())
    })
    .unwrap();
    let was = notes.map(|id| bounds(&s, id));
    resize(&mut s, json!({"width": 900}));
    for id in ids {
        near_rect(bounds(&s, id), Rect::new(150.0, 100.0, 450.0, 200.0));
    }
    assert_eq!(notes.map(|id| bounds(&s, id)), was);
    undo(&mut s);
    // The page grows to the left: everything keeps its distance from the page edges just the same.
    resize(&mut s, json!({"width": 900, "anchor": 2}));
    let left = s.doc().unwrap().doc.spreads[0].pages[0].x;
    for id in ids {
        near_rect(bounds(&s, id) - Vec2::new(left, 0.0), Rect::new(150.0, 100.0, 450.0, 200.0));
    }
    for (id, was) in notes.into_iter().zip(was) {
        near_rect(bounds(&s, id) - Vec2::new(left, 0.0), was);
    }
}

#[test]
fn a_locked_liquid_guide_neither_moves_nor_stretches_anything() {
    for on_layer in [false, true] {
        let mut s = page("guideBased");
        let id = frame(&mut s, [100.0, 100.0, 300.0, 200.0]);
        liquid_guide(&mut s, "vertical", 200.0);
        s.edit(|d, _| {
            let layer = d.layers[0].id;
            d.layers[0].lock_guides = on_layer;
            let g = &mut Arc::make_mut(&mut d.spreads[0]).pages[0].guides[0];
            (g.locked, g.layer) = (!on_layer, Some(layer));
            Ok(())
        })
        .unwrap();
        resize(&mut s, json!({"width": 1200}));
        near_rect(bounds(&s, id), Rect::new(300.0, 100.0, 500.0, 200.0));
        assert_eq!(guides(&s), [200.0]);
    }
}

#[test]
fn every_page_size_command_runs_the_rule_in_its_own_step_and_other_commands_do_not() {
    let mut s = page("reCenter");
    let id = frame(&mut s, [100.0, 100.0, 300.0, 200.0]);
    let parent = s.doc().unwrap().doc.parents[0].id.0;
    s.execute("liquid.pageRule", &json!({"rule": "scale", "parent": parent, "page": 0})).unwrap();
    let rect = json!([100, 100, 300, 200]);
    let made = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": rect})).unwrap();
    let on_parent = ItemId(made["id"].as_u64().unwrap());
    let was = [id, on_parent].map(|id| bounds(&s, id));
    let centred = Rect::new(150.0, 150.0, 350.0, 250.0);
    for (command, params, pages, [page_moves, parent_moves]) in [
        ("layout.pageSize", json!({"pages": [1], "width": 700, "height": 900}), 1, [true, false]),
        ("layout.documentSetup", json!({"width": 700, "height": 900}), 2, [true, true]),
        ("layout.parentPageSize", json!({"parent": parent, "page": 0, "width": 700, "height": 900}), 1, [false, true]),
        ("layout.parents.options", json!({"parent": parent, "width": 700, "height": 900}), 1, [false, true]),
        ("layout.alternate.options", json!({"layout": 0, "width": 700, "height": 900}), 1, [true, false]),
    ] {
        let steps = s.doc().unwrap().history.undo.len();
        let r = s.execute(command, &params).unwrap();
        assert_eq!(r["adapted"]["pages"], pages, "{command}: {r}");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{command}");
        near_rect(bounds(&s, id), if page_moves { centred } else { was[0] });
        assert_eq!(bounds(&s, on_parent) != was[1], parent_moves, "{command}");
        if parent_moves {
            near(bounds(&s, on_parent).width(), 200.0 * 900.0 / 800.0);
        }
        undo(&mut s);
        assert_eq!([id, on_parent].map(|id| bounds(&s, id)), was, "{command}");
    }
    for (command, params) in [
        ("layout.marginsAndColumns", json!({"margins": 72, "columns": 2})),
        ("liquid.object", json!({"ids": [id.0], "pinRight": true})),
        ("liquid.pageRule", json!({"rule": "objectBased"})),
        ("layout.pages.insert", json!({"after": 0, "count": 1})),
        ("layout.documentSetup", json!({"bleed": 9, "slug": 18})),
        ("layout.pageSize", json!({"pages": [1], "width": 600})),
    ] {
        let r = s.execute(command, &params).unwrap();
        assert!(r.get("adapted").is_none(), "{command}: {r}");
        assert_eq!([id, on_parent].map(|id| bounds(&s, id)), was, "{command}");
    }
}

#[test]
fn an_adjustment_leaves_ruled_pages_to_their_rule_unless_it_is_asked_for() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 600, "height": 800, "margins": 36})).unwrap();
    let ids = [0, 1].map(|sp| {
        let made = s.execute("frame.create", &json!({"spread": sp, "rect": [36, 36, 564, 136]})).unwrap();
        ItemId(made["id"].as_u64().unwrap())
    });
    s.execute("layout.adjustment", &json!({"enabled": true})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "scale", "pages": [2]})).unwrap();
    let r = s.execute("layout.documentSetup", &json!({"width": 660})).unwrap();
    near_rect(bounds(&s, ids[0]), Rect::new(36.0, 36.0, 624.0, 136.0));
    near_rect(bounds(&s, ids[1]), Rect::new(66.0, 36.0, 594.0, 136.0));
    assert_eq!((&r["adjusted"]["resized"], &r["adapted"]["moved"]), (&json!(1), &json!(1)), "{r}");
    let r = s.execute("layout.pageSize", &json!({"pages": [2], "width": 900, "adjustLayout": true})).unwrap();
    assert!(r.get("adapted").is_none() && r["adjusted"].is_object(), "{r}");
    near(bounds(&s, ids[1]).height(), 100.0);
}

#[test]
fn the_report_counts_what_the_rules_changed() {
    let mut s = page("objectBased");
    // The first is where it belongs: pinned at the left at a fixed size.
    let ids = [100.0, 200.0, 300.0, 400.0, 500.0].map(|y| frame(&mut s, [100.0, y, 200.0, y + 50.0]));
    s.execute("liquid.object", &json!({"ids": [ids[0].0], "pinLeft": true, "resizeWidth": false})).unwrap();
    s.execute("liquid.object", &json!({"ids": [ids[1].0, ids[2].0], "resizeWidth": false})).unwrap();
    liquid_guide(&mut s, "vertical", 300.0);
    let r = resize(&mut s, json!({"width": 900}));
    assert_eq!(r["adapted"], json!({"pages": 1, "moved": 2, "resized": 2, "guidesMoved": 1}));
    // A rule that ran and changed nothing still says that it ran.
    let mut s = page("scale");
    assert_eq!(resize(&mut s, json!({"width": 900}))["adapted"], json!({"pages": 1, "moved": 0, "resized": 0, "guidesMoved": 0}));
}

/// The pages arrive at their size: their rule is for later changes.
#[test]
fn a_page_copied_to_another_document_keeps_its_objects_as_they_are() {
    for rule in ["scale", "reCenter", "objectBased"] {
        let mut s = page(rule);
        let id = frame(&mut s, [100.0, 100.0, 300.0, 200.0]);
        liquid_guide(&mut s, "vertical", 200.0);
        let was = bounds(&s, id);
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 300, "height": 300})).unwrap();
        s.execute("layout.pages.copyFromDocument", &json!({"document": 0, "pages": [0]})).unwrap();
        let d = &s.doc().unwrap().doc;
        let sp = &d.spreads[1];
        near_rect(sp.items[0].bounds() - Vec2::new(sp.pages[0].x, 0.0), was);
        near(sp.pages[0].guides[0].position - sp.pages[0].x, 200.0);
        assert_ne!(sp.pages[0].liquid, LiquidRule::Off);
        assert_eq!((sp.pages[0].width, sp.pages[0].height), (600.0, 800.0));
    }
}

#[test]
fn page_rules_of_parent_pages_survive_a_save() {
    let mut s = page("guideBased");
    let parent = s.doc().unwrap().doc.parents[0].id.0;
    s.execute("liquid.pageRule", &json!({"rule": "objectBased", "parent": parent, "page": 0})).unwrap();
    let back = crate::cmd::from_bytes(&crate::cmd::to_bytes(&s.doc().unwrap().doc).unwrap()).unwrap();
    assert_eq!((back.spreads[0].pages[0].liquid, back.parents[0].pages[0].liquid), (LiquidRule::GuideBased, LiquidRule::ObjectBased));
}

/// Several pages of a spread in one command: each object goes by its own page, from its size to its new one.
#[test]
fn pages_of_one_spread_are_adapted_each_from_their_own_size() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 3, "facingPages": true, "width": 600, "height": 800})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "reCenter", "pages": [2]})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "scale", "pages": [3]})).unwrap();
    let ids = [[500.0, 100.0, 590.0, 200.0], [610.0, 100.0, 700.0, 200.0]].map(|rect| {
        let made = s.execute("frame.create", &json!({"spread": 1, "rect": rect})).unwrap();
        ItemId(made["id"].as_u64().unwrap())
    });
    let r = s.execute("layout.pageSize", &json!({"pages": [2, 3], "width": 300, "height": 400})).unwrap();
    let pages = s.doc().unwrap().doc.spreads[1].pages.clone();
    let on = |s: &Session, k: usize| bounds(s, ids[k]) - Vec2::new(pages[k].x, 0.0);
    near_rect(on(&s, 0), Rect::new(350.0, -100.0, 440.0, 0.0));
    near_rect(on(&s, 1), Rect::new(5.0, 50.0, 50.0, 100.0));
    assert_eq!(r["adapted"], json!({"pages": 2, "moved": 1, "resized": 1, "guidesMoved": 0}));
}
