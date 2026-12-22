//! Transparency per level through the commands: level targets, mixed values, Clear Effects, effects
//! copied and moved, the group options and the caution for blend modes on spot colors.

use designcraft_color::{BlendMode, swatch};
use designcraft_doc::{
    Bevel, BevelDirection, BevelStyle, BevelTechnique, DirectionalFeather, DirectionalShape, DropShadow, Effects, FeatherCorners, FeatherOptions,
    FeatherStop, GlowTechnique, GradientFeather, InnerGlow, InnerShadow, Item, ItemId, Level, OuterGlow, Satin, StoryId, Transparency,
};
use serde_json::json;

use crate::Session;

fn new_doc() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

fn frame(s: &mut Session, x: f64) -> ItemId {
    ItemId(s.execute("frame.create", &json!({"rect": [x, 0, x + 50.0, 50]})).unwrap()["id"].as_u64().unwrap())
}

fn level(s: &Session, id: ItemId, level: Level) -> Transparency {
    s.doc().unwrap().doc.item(id).and_then(|it| it.transparency(level)).unwrap()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

#[test]
fn a_fill_level_opacity_leaves_the_object_and_stroke_levels_alone() {
    let mut s = new_doc();
    let id = frame(&mut s, 0.0);
    let (object, stroke, fill) = (level(&s, id, Level::Object), level(&s, id, Level::Stroke), level(&s, id, Level::Fill));
    let steps = undo_steps(&s);
    s.execute("object.opacity", &json!({"ids": [id.0], "opacity": 0.4, "level": "fill"})).unwrap();
    assert!(level(&s, id, Level::Fill).opacity < fill.opacity, "the fill level is lighter");
    assert_eq!((level(&s, id, Level::Object), level(&s, id, Level::Stroke)), (object, stroke), "the other levels stay");
    assert_eq!(undo_steps(&s), steps + 1, "one undo step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(level(&s, id, Level::Fill), fill, "undo restores the fill level");
}

#[test]
fn levels_report_a_fill_opacity_that_differs_as_mixed() {
    let mut s = new_doc();
    let (a, b) = (frame(&mut s, 0.0), frame(&mut s, 60.0));
    s.execute("object.opacity", &json!({"ids": [a.0], "opacity": 0.4, "level": "fill"})).unwrap();
    s.execute("object.opacity", &json!({"ids": [b.0], "opacity": 0.8, "level": "fill"})).unwrap();
    let r = s.execute("object.levels", &json!({"ids": [a.0, b.0]})).unwrap();
    let entry = |name: &str| r["levels"].as_array().unwrap().iter().find(|l| l["level"] == name).cloned().unwrap();
    let (fill, stroke) = (entry("fill"), entry("stroke"));
    assert_eq!((fill["mixed"]["opacity"].as_bool(), fill["opacity"].is_null()), (Some(true), true), "{fill}");
    assert_eq!((stroke["mixed"]["opacity"].as_bool(), stroke["opacity"].is_number()), (Some(false), true), "{stroke}");
}

/// The Eyedropper carries the fill level, which holds a pasted SVG path's paint opacity.
#[test]
fn match_attributes_carries_the_fill_level() {
    let mut s = new_doc();
    let (a, b) = (frame(&mut s, 0.0), frame(&mut s, 60.0));
    s.execute("object.opacity", &json!({"ids": [a.0], "opacity": 0.4, "level": "fill"})).unwrap();
    s.execute("object.matchAttributes", &json!({"from": a.0, "ids": [b.0]})).unwrap();
    assert_eq!(level(&s, b, Level::Fill), level(&s, a, Level::Fill));
}

/// One story threaded through two frames, with text in both: (first frame, second frame, story).
fn two_frame_thread(s: &mut Session) -> (ItemId, ItemId, StoryId) {
    let text = (0..40).map(|i| format!("Line {i} of the threaded story.")).collect::<Vec<_>>().join(" ");
    let a = s.execute("frame.create", &json!({"rect": [36, 36, 300, 120], "content": "text", "text": text})).unwrap();
    let b = s.execute("frame.create", &json!({"rect": [36, 200, 300, 700], "content": "text", "text": ""})).unwrap();
    let (a, b) = (ItemId(a["id"].as_u64().unwrap()), ItemId(b["id"].as_u64().unwrap()));
    s.execute("text.thread", &json!({"from": a.0, "to": b.0})).unwrap();
    let sid = s.doc().unwrap().doc.item(a).and_then(Item::text_frame).unwrap().story;
    (a, b, sid)
}

#[test]
fn a_type_tool_selection_changes_the_text_level_of_the_frame_showing_it() {
    let mut s = new_doc();
    let (a, b, sid) = two_frame_thread(&mut s);
    let cs = designcraft_compose::compose_story(&s.doc().unwrap().doc, sid, &Default::default());
    let rb = cs.frame(b).unwrap().range.clone();
    assert!(!rb.is_empty(), "the second frame holds text");
    s.execute("text.select", &json!({"story": sid.0, "anchor": rb.start + 1, "focus": rb.start + 4})).unwrap();
    let (text_a, object_b, text_b) = (level(&s, a, Level::Text), level(&s, b, Level::Object), level(&s, b, Level::Text));
    s.execute("object.opacity", &json!({"opacity": 0.5})).unwrap();
    assert!(level(&s, b, Level::Text).opacity < text_b.opacity, "the second frame's Text level changes");
    assert_eq!(level(&s, b, Level::Object), object_b, "its object level stays");
    assert_eq!(level(&s, a, Level::Text), text_a, "the first frame stays");
}

#[test]
fn clear_all_leaves_every_level_opaque_and_clear_effects_keeps_the_levels_opacity() {
    let mut s = new_doc();
    let id = frame(&mut s, 0.0);
    s.execute(
        "object.effects",
        &json!({"ids": [id.0], "levels": {
            "object": {"opacity": 0.5, "effects": {"outerGlow": {"on": true}}},
            "fill": {"opacity": 0.4, "blend": "multiply", "effects": {"dropShadow": {"on": true}}},
            "stroke": {"opacity": 0.7, "effects": {"innerGlow": {"on": true}}},
        }}),
    )
    .unwrap();
    let fill = level(&s, id, Level::Fill);
    s.execute("object.clearEffects", &json!({"ids": [id.0], "level": "fill"})).unwrap();
    let cleared = level(&s, id, Level::Fill);
    assert!(!cleared.effects.any(), "the fill level's effects go");
    assert_eq!((cleared.opacity, cleared.blend), (fill.opacity, fill.blend), "its opacity and blend stay");
    assert!(level(&s, id, Level::Object).effects.any(), "other levels keep their effects");
    // Several levels at once, as Remove Effects with several rows selected: one undo step.
    let stroke = level(&s, id, Level::Stroke);
    let undo = undo_steps(&s);
    s.execute("object.clearEffects", &json!({"ids": [id.0], "levels": ["fill", "stroke"]})).unwrap();
    let cleared = level(&s, id, Level::Stroke);
    assert!(stroke.effects.any() && !cleared.effects.any(), "the stroke level's effects go with the fill's");
    assert_eq!(cleared.opacity, stroke.opacity, "its opacity stays");
    assert!(level(&s, id, Level::Object).effects.any(), "a level not listed keeps its effects");
    assert_eq!(undo_steps(&s), undo + 1, "one undo step");
    s.execute("object.clearEffects", &json!({"ids": [id.0], "opaque": true})).unwrap();
    let it = s.doc().unwrap().doc.item(id).cloned().unwrap();
    for l in Level::ALL {
        assert!(it.transparency(l).is_none_or(|t| !t.any()), "{l:?} keeps {:?}", it.transparency(l));
    }
}

// The two tests below come from storytold/designcraft#748 (moppeeer).

#[test]
fn clearing_effects_respects_locked_ancestors_without_an_undo_step() {
    let mut s = new_doc();
    let a = s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap()["id"].as_u64().unwrap();
    let b = s.execute("frame.create", &json!({"rect": [60, 0, 110, 50]})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.effects", &json!({"ids": [a], "opacity": 0.5, "effects": {"feather": 4}})).unwrap();
    s.execute("object.opacity", &json!({"ids": [a], "opacity": 0.4, "level": "fill"})).unwrap();
    let group = s.execute("object.group", &json!({"ids": [a, b]})).unwrap()["id"].clone();
    s.execute("object.lock", &json!({"ids": [group]})).unwrap();
    let before = s.doc().unwrap().doc.clone();
    let undo = undo_steps(&s);
    let result = s.execute("object.clearEffects", &json!({"ids": [a], "opaque": true})).unwrap();
    assert_eq!(result["changed"], 0);
    assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc));
    assert_eq!(undo_steps(&s), undo);
}

#[test]
fn clear_effects_removes_them_and_opaque_resets_transparency() {
    // An object with nothing to clear: no change, no undo step.
    {
        let mut s = new_doc();
        let id = frame(&mut s, 0.0);
        let undo = undo_steps(&s);
        assert_eq!(s.execute("object.clearEffects", &json!({"ids": [id.0], "opaque": true})).unwrap()["changed"], 0);
        assert_eq!(undo_steps(&s), undo);
    }
    let mut s = new_doc();
    let id = frame(&mut s, 0.0);
    let item = |s: &Session| s.doc().unwrap().doc.item(id).unwrap().clone();
    s.execute("object.effects", &json!({"ids": [id.0], "opacity": 0.5, "blend": "multiply", "effects": {"innerGlow": {"on": true}, "feather": 4}}))
        .unwrap();
    s.execute("object.clearEffects", &json!({"ids": [id.0]})).unwrap();
    let it = item(&s);
    assert!(!it.effects.any());
    assert_eq!(it.opacity, 0.5, "the trash button keeps the transparency");
    s.execute("object.clearEffects", &json!({"ids": [id.0], "opaque": true})).unwrap();
    let it = item(&s);
    assert_eq!((it.opacity, it.blend), (1.0, designcraft_color::BlendMode::Normal));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(item(&s).opacity, 0.5);
    // A locked object named by `ids` keeps its effects and transparency.
    s.execute("object.effects", &json!({"ids": [id.0], "effects": {"feather": 4}})).unwrap();
    s.execute("object.lock", &json!({"ids": [id.0]})).unwrap();
    let undo = undo_steps(&s);
    let r = s.execute("object.clearEffects", &json!({"ids": [id.0], "opaque": true})).unwrap();
    assert_eq!(r["changed"], 0);
    assert_eq!(undo_steps(&s), undo, "nothing changed: no undo step");
    let it = item(&s);
    assert!(it.effects.any());
    assert_eq!((it.opacity, it.blend), (0.5, designcraft_color::BlendMode::Multiply));
}

#[test]
fn effects_go_to_another_level_without_its_opacity_and_blend() {
    let mut s = new_doc();
    let id = frame(&mut s, 0.0);
    s.execute(
        "object.effects",
        &json!({"ids": [id.0], "levels": {
            "stroke": {"opacity": 0.8, "effects": {"dropShadow": {"on": true, "distance": 13}}},
            "fill": {"opacity": 0.4, "blend": "multiply", "effects": {"innerGlow": {"on": true}}},
        }}),
    )
    .unwrap();
    s.execute("edit.deselectAll", &json!({})).unwrap();
    let (stroke, fill) = (level(&s, id, Level::Stroke), level(&s, id, Level::Fill));
    let steps = undo_steps(&s);
    let params = |moves: bool| json!({"from": id.0, "level": "stroke", "toLevel": "fill", "move": moves});

    assert_eq!(s.execute("object.transferEffects", &params(false)).unwrap(), json!({"changed": 1}));
    assert_eq!(level(&s, id, Level::Fill), Transparency { effects: stroke.effects.clone(), ..fill.clone() }, "all the fill's effects are replaced");
    assert_eq!(level(&s, id, Level::Stroke), stroke, "a copy leaves the source");
    assert_eq!(undo_steps(&s), steps + 1);
    s.execute("object.transferEffects", &params(false)).unwrap();
    assert_eq!(undo_steps(&s), steps + 1, "the same effects again change nothing");
    s.execute("edit.undo", &json!({})).unwrap();

    assert_eq!(s.execute("object.transferEffects", &params(true)).unwrap(), json!({"changed": 1}));
    assert_eq!(level(&s, id, Level::Fill), Transparency { effects: stroke.effects.clone(), ..fill.clone() });
    assert_eq!(level(&s, id, Level::Stroke), Transparency { effects: Default::default(), ..stroke.clone() }, "a move clears the source");
    assert_eq!(undo_steps(&s), steps + 1, "one undo step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!((level(&s, id, Level::Stroke), level(&s, id, Level::Fill)), (stroke.clone(), fill), "undo restores both");

    let onto_itself = json!({"from": id.0, "level": "stroke", "move": true});
    assert_eq!(s.execute("object.transferEffects", &onto_itself).unwrap(), json!({"changed": 0}));
    assert_eq!((level(&s, id, Level::Stroke), undo_steps(&s)), (stroke, steps), "moved onto its own level it stays");
}

#[test]
fn effects_go_to_the_objects_that_have_the_level_and_are_not_locked() {
    let mut s = new_doc();
    let text = |s: &mut Session, x: f64| {
        let r = s.execute("frame.create", &json!({"rect": [x, 100, x + 50.0, 150], "content": "text", "text": "Words"})).unwrap();
        ItemId(r["id"].as_u64().unwrap())
    };
    let (from, other) = (text(&mut s, 0.0), text(&mut s, 60.0));
    let (shape, locked) = (frame(&mut s, 0.0), frame(&mut s, 60.0));
    let shadow = json!({"dropShadow": {"on": true}});
    s.execute("object.effects", &json!({"ids": [from.0], "levels": {"fill": {"effects": shadow}, "text": {"effects": shadow}}})).unwrap();
    s.execute("object.opacity", &json!({"ids": [other.0], "level": "fill", "opacity": 0.3})).unwrap();
    s.execute("object.lock", &json!({"ids": [locked.0]})).unwrap();
    let steps = undo_steps(&s);

    let r = s.execute("object.transferEffects", &json!({"from": from.0, "level": "fill", "to": [shape.0, other.0, locked.0, other.0]})).unwrap();
    assert_eq!(r, json!({"changed": 2}));
    let source = level(&s, from, Level::Fill);
    assert!(source.effects.any() && level(&s, shape, Level::Fill).effects == source.effects);
    assert_eq!(level(&s, other, Level::Fill), Transparency { opacity: 0.3, ..source }, "it keeps its own opacity");
    assert!(!level(&s, locked, Level::Fill).effects.any());
    // A shape has no text level: skipped beside a frame that has one.
    let r = s.execute("object.transferEffects", &json!({"from": from.0, "level": "text", "to": [shape.0, other.0]})).unwrap();
    assert_eq!(r, json!({"changed": 1}));
    assert_eq!(undo_steps(&s), steps + 2, "one undo step for each call");

    let before = s.doc().unwrap().doc.clone();
    for (params, why) in [
        (json!({"from": from.0, "level": "text", "to": [shape.0]}), "no target has the Text level"),
        (json!({"from": from.0, "level": "fill", "to": [locked.0]}), "locked"),
        (json!({"from": from.0, "level": "fill", "to": [shape.0], "move": true}), "move works within one object"),
        (json!({"from": shape.0, "level": "text", "to": [from.0]}), "has no Text level"),
        (json!({"from": 999_999, "level": "fill", "to": [shape.0]}), "item 999999 has no Fill level"),
        (json!({"from": from.0, "level": "fill", "to": [shape.0, 999_999]}), "999999"),
        (json!({"from": from.0, "level": "fill", "to": [shape.0, "x"]}), "to must be a list of object ids"),
        (json!({"from": from.0, "level": "fill", "to": [shape.0], "toLevel": "gap"}), "unknown level"),
        (json!({"from": from.0}), "level is required"),
        (json!({"level": "fill"}), "from must be an object id"),
    ] {
        let e = s.execute("object.transferEffects", &params).unwrap_err().to_string();
        assert!(e.contains(why), "{params}: {e}");
    }
    assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc), "a refused call changes nothing");
}

/// A gradient feather dragged with the tool is a line in its object's coordinates: on another
/// object it lies where it lay on the first.
#[test]
fn a_dragged_gradient_feather_keeps_its_place_in_the_box_of_another_object() {
    let mut s = new_doc();
    let a = frame(&mut s, 0.0);
    let b = s.execute("frame.create", &json!({"rect": [200, 300, 300, 325]})).unwrap()["id"].as_u64().unwrap();
    let feather = json!({"gradientFeather": {"on": true, "vector": [10, 0, 40, 50]}});
    s.execute("object.effects", &json!({"ids": [a.0], "effects": feather})).unwrap();
    s.execute("object.transferEffects", &json!({"from": a.0, "level": "object", "to": [b]})).unwrap();
    let place = |id: ItemId| {
        let it = s.doc().unwrap().doc.item(id).unwrap();
        let (r, [x0, y0, x1, y1]) = (it.inner_bounds(), it.effects.gradient_feather.vector.unwrap());
        [(x0 - r.x0) / r.width(), (y0 - r.y0) / r.height(), (x1 - r.x0) / r.width(), (y1 - r.y0) / r.height()].map(|v| (v * 1000.0).round())
    };
    assert_eq!(place(ItemId(b)), place(a));
}

#[test]
fn object_effects_sets_the_group_options_of_groups_only() {
    let mut s = new_doc();
    let (a, b, alone) = (frame(&mut s, 0.0), frame(&mut s, 60.0), frame(&mut s, 120.0));
    let group = ItemId(s.execute("object.group", &json!({"ids": [a.0, b.0]})).unwrap()["id"].as_u64().unwrap());
    let options = |s: &Session, id: ItemId| s.doc().unwrap().doc.item(id).map(|it| (it.isolate, it.knockout)).unwrap();
    let steps = undo_steps(&s);
    let r = s.execute("object.effects", &json!({"ids": [group.0, alone.0], "isolate": true})).unwrap();
    assert_eq!(r["changed"], 1, "the rectangle doesn't count");
    assert_eq!((options(&s, group), options(&s, alone)), ((true, false), (false, false)));
    s.execute("object.effects", &json!({"ids": [group.0], "levels": {"object": {"opacity": 0.5}}, "isolate": false, "knockout": true})).unwrap();
    assert_eq!((options(&s, group), level(&s, group, Level::Object).opacity), ((false, true), 0.5));
    assert_eq!(undo_steps(&s), steps + 2, "the opacity and the options are one undo step");
    let r = s.execute("object.effects", &json!({"ids": [alone.0], "isolate": true})).unwrap();
    assert_eq!((r["changed"].as_u64(), undo_steps(&s)), (Some(0), steps + 2), "nothing to set on a rectangle");
    assert!(s.execute("object.effects", &json!({"ids": [group.0], "isolate": "yes"})).is_err());
    // `object.levels` reads a group's options, null where two groups differ. The rectangle has none.
    let (c, d) = (frame(&mut s, 180.0), frame(&mut s, 240.0));
    let isolated = s.execute("object.group", &json!({"ids": [c.0, d.0]})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.effects", &json!({"ids": [isolated], "isolate": true, "knockout": true})).unwrap();
    let mut object = |ids: &[u64]| {
        let r = s.execute("object.levels", &json!({"ids": ids})).unwrap();
        r["levels"].as_array().unwrap().iter().find(|l| l["level"] == "object").cloned().unwrap()
    };
    let one = object(&[group.0, alone.0]);
    assert_eq!((&one["isolateBlending"], &one["knockoutGroup"]), (&json!(false), &json!(true)), "{one}");
    let both = object(&[group.0, isolated]);
    assert_eq!((&both["isolateBlending"], &both["knockoutGroup"]), (&json!(null), &json!(true)), "{both}");
    assert_eq!((&both["mixed"]["isolateBlending"], &both["mixed"]["knockoutGroup"]), (&json!(true), &json!(false)), "{both}");
    assert!(object(&[alone.0]).get("isolateBlending").is_none());
}

/// A level with every setting of every effect at a value other than its default.
fn all_set() -> Transparency {
    let (paper, black) = (swatch::PAPER.to_owned(), swatch::BLACK.to_owned());
    // Written out in full, so that a new setting has to be added here.
    let effects = Effects {
        drop_shadow: DropShadow {
            on: true,
            color: paper.clone(),
            opacity: 0.31,
            angle: 33.3,
            global_light: true,
            distance: 11.0,
            size: 12.0,
            spread: 13.0,
            mode: BlendMode::Overlay,
            noise: 14.0,
            knockout: true,
            honors_effects: true,
        },
        feather: 15.0,
        feather_options: FeatherOptions { choke: 16.0, corners: FeatherCorners::Sharp, noise: 17.0 },
        inner_shadow: InnerShadow {
            on: true,
            color: paper.clone(),
            opacity: 0.32,
            angle: -45.5,
            global_light: true,
            distance: 18.0,
            size: 19.0,
            choke: 20.0,
            mode: BlendMode::ColorBurn,
            noise: 21.0,
        },
        outer_glow: OuterGlow {
            on: true,
            color: black.clone(),
            opacity: 0.33,
            size: 22.0,
            spread: 23.0,
            mode: BlendMode::Normal,
            technique: GlowTechnique::Precise,
            noise: 24.0,
        },
        gradient_feather: GradientFeather {
            on: true,
            radial: true,
            angle: 25.0,
            start: 0.9,
            end: 0.2,
            midpoint: 0.3,
            stops: vec![FeatherStop { location: 0.1, opacity: 0.9, midpoint: 0.3 }, FeatherStop { location: 0.8, opacity: 0.2, midpoint: 0.5 }],
            vector: Some([1.0, 2.0, 30.0, 40.0]),
        },
        inner_glow: InnerGlow {
            on: true,
            color: black.clone(),
            opacity: 0.34,
            size: 26.0,
            choke: 27.0,
            center: true,
            mode: BlendMode::Lighten,
            technique: GlowTechnique::Precise,
            noise: 28.0,
        },
        bevel: Bevel {
            on: true,
            size: 29.0,
            depth: 130.0,
            angle: 180.0,
            global_light: false,
            highlight: black,
            highlight_opacity: 0.35,
            shadow: paper.clone(),
            shadow_opacity: 0.36,
            altitude: 31.0,
            technique: BevelTechnique::ChiselHard,
            style: BevelStyle::Emboss,
            direction: BevelDirection::Down,
            soften: 3.0,
            highlight_mode: BlendMode::Hue,
            shadow_mode: BlendMode::Color,
        },
        satin: Satin { on: true, color: paper, opacity: 0.37, angle: 34.0, distance: 35.0, size: 36.0, invert: true, mode: BlendMode::Difference },
        directional_feather: DirectionalFeather {
            on: true,
            widths: [1.0, 2.0, 3.0, 4.0],
            noise: 37.0,
            choke: 38.0,
            shape: DirectionalShape::AllEdges,
            angle: 39.0,
        },
    };
    Transparency { opacity: 0.123_456, blend: BlendMode::SoftLight, effects }
}

/// The values `object.levels` reads are the ones `object.effects` takes: written to another object they make it equal,
/// whatever it had, and written back they change nothing, also when they are what several objects share.
#[test]
fn the_values_levels_reads_can_be_written_back() {
    let mut s = new_doc();
    let (set, plain, lined) = (frame(&mut s, 0.0), frame(&mut s, 60.0), frame(&mut s, 120.0));
    // Like the plain one, with a line drawn for its gradient feather in place of the angle.
    let mut line = Transparency::default();
    line.effects.gradient_feather.vector = Some([0.0, 0.0, 20.0, 20.0]);
    const LEVELS: [Level; 3] = [Level::Object, Level::Stroke, Level::Fill];
    s.edit(|d, _| {
        for (id, t) in [(set, all_set()), (plain, Transparency::default()), (lined, line.clone())] {
            for l in LEVELS {
                d.item_mut(id).unwrap().set_transparency(l, t.clone());
            }
        }
        Ok(())
    })
    .unwrap();
    let steps = undo_steps(&s);
    let read = |s: &mut Session, ids: &[ItemId]| {
        let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
        let r = s.execute("object.levels", &json!({ "ids": ids })).unwrap();
        let levels = r["levels"].as_array().unwrap().iter();
        levels.map(|l| (l["level"].as_str().unwrap().to_owned(), l["values"].clone())).collect::<serde_json::Map<_, _>>()
    };
    let write = |s: &mut Session, ids: &[ItemId], levels: &serde_json::Map<String, serde_json::Value>| {
        let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
        s.execute("object.effects", &json!({"ids": ids, "levels": levels})).unwrap();
    };
    for ids in [&[set][..], &[plain], &[plain, lined], &[lined, plain], &[set, plain]] {
        let values = read(&mut s, ids);
        assert_eq!(undo_steps(&s), steps, "a read is no undo step");
        write(&mut s, ids, &values);
        assert_eq!(undo_steps(&s), steps, "{ids:?} keep what they have: {values:?}");
    }
    let shared = read(&mut s, &[set, plain]);
    for (effect, settings) in shared["object"]["effects"].as_object().unwrap() {
        assert_eq!(settings, &json!({}), "every setting of {effect} differs");
    }
    let (of_set, of_plain) = (read(&mut s, &[set]), read(&mut s, &[plain]));
    write(&mut s, &[plain], &of_set);
    write(&mut s, &[set], &of_plain);
    for l in LEVELS {
        assert_eq!(level(&s, plain, l), all_set(), "{l:?}");
        assert_eq!(level(&s, set, l), Transparency::default(), "{l:?}");
    }
}

/// A session with the spot swatches "Brand Gold" and "Brand Blue" and the process swatch "Brick".
fn new_doc_with_spots() -> Session {
    let mut s = new_doc();
    for (name, spot, c) in [("Brand Gold", true, 0), ("Brand Blue", true, 100), ("Brick", false, 10)] {
        s.execute("swatch.create", &json!({"name": name, "spot": spot, "color": {"c": c, "m": 40, "y": 80, "k": 10}})).unwrap();
    }
    s
}

/// (level, effect, mode, spots) of each entry of a result's `warnings` or `cautions`.
fn cautions(list: &serde_json::Value) -> Vec<(String, Option<String>, String, Vec<String>)> {
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let entry = |c: &serde_json::Value| {
        let spots = c["spots"].as_array().unwrap().iter().map(text).collect();
        (text(&c["level"]), c.get("effect").map(text), text(&c["mode"]), spots)
    };
    list.as_array().unwrap().iter().map(entry).collect()
}

#[test]
fn a_blend_mode_that_can_spoil_a_spot_color_is_set_with_a_warning() {
    let mut s = new_doc_with_spots();
    let (gold, brick) = (frame(&mut s, 0.0), frame(&mut s, 60.0));
    s.execute("object.fill", &json!({"ids": [gold.0], "swatch": "Brand Gold"})).unwrap();
    s.execute("object.stroke", &json!({"ids": [gold.0], "swatch": "[Black]", "weight": 2})).unwrap();
    s.execute("object.fill", &json!({"ids": [brick.0], "swatch": "Brick"})).unwrap();
    let both = json!([gold.0, brick.0]);
    let warning = |level: &str, mode: &str| (level.to_string(), None::<String>, mode.to_string(), vec!["Brand Gold".to_string()]);

    for mode in BlendMode::ALL {
        let r = s.execute("object.opacity", &json!({"ids": both, "blend": mode.label(), "level": "fill"})).unwrap();
        assert_eq!(level(&s, gold, Level::Fill).blend, mode, "the mode is set all the same");
        let found = cautions(&r["warnings"]);
        if matches!(mode.label(), "Difference" | "Exclusion" | "Hue" | "Saturation" | "Color" | "Luminosity") {
            assert_eq!(found, [warning("fill", mode.label())], "the process fill has none");
            assert_eq!(r["warnings"][0]["item"], gold.0);
        } else {
            assert!(found.is_empty(), "{mode:?}: {found:?}");
        }
        let read = s.execute("object.blendCaution", &json!({"ids": both, "level": "fill"})).unwrap();
        assert_eq!(read["cautions"], r["warnings"], "the query reads the same");
        assert_eq!(read["advice"] == json!(["differenceBlendSpace"]), matches!(mode, BlendMode::Difference | BlendMode::Exclusion), "{mode:?}");
    }
    let r =
        s.execute("object.effects", &json!({"ids": [gold.0], "levels": {"stroke": {"blend": "luminosity"}, "object": {"blend": "hue"}}})).unwrap();
    assert_eq!(cautions(&r["warnings"]), [warning("object", "Hue")], "the stroke is black");

    // A mode asked about isn't set.
    let before = s.doc().unwrap().doc.clone();
    let r = s.execute("object.blendCaution", &json!({"ids": both, "level": "fill", "blend": "Difference"})).unwrap();
    assert_eq!(cautions(&r["cautions"]), [warning("fill", "Difference")]);
    let r = s.execute("object.blendCaution", &json!({"ids": [brick.0], "level": "fill", "blend": "exclusion"})).unwrap();
    assert_eq!(r, json!({"cautions": [], "advice": ["differenceBlendSpace"]}), "the advice doesn't need a spot color");
    assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc));

    s.execute("ink.options", &json!({"ink": "Brand Gold", "toProcess": true})).unwrap();
    let r = s.execute("object.blendCaution", &json!({"ids": both, "level": "fill", "blend": "Difference"})).unwrap();
    assert!(cautions(&r["cautions"]).is_empty(), "converted to process");
}

#[test]
fn an_effects_own_mode_is_cautioned_with_its_color() {
    let mut s = new_doc_with_spots();
    let id = frame(&mut s, 0.0);
    s.execute("object.fill", &json!({"ids": [id.0], "swatch": "Brick"})).unwrap();
    let mut shadow = |on: bool, mode: &str, color: &str| {
        let r = s.execute("object.effects", &json!({"ids": [id.0], "effects": {"dropShadow": {"on": on, "mode": mode, "color": color}}})).unwrap();
        cautions(&r["warnings"])
    };
    let expected = [("object".to_string(), Some("dropShadow".to_string()), "Color".to_string(), vec!["Brand Blue".to_string()])];
    assert_eq!(shadow(true, "Color", "Brand Blue"), expected);
    assert!(shadow(true, "Multiply", "Brand Blue").is_empty());
    assert!(shadow(true, "Color", "[Black]").is_empty());
    assert!(shadow(false, "Color", "Brand Blue").is_empty(), "an effect that is off");
}
