//! Tests of the colour theme commands and of the Color Theme tool with them.

use designcraft_color::cms;
use designcraft_doc::{Document, Item, ItemId, SpreadRef};
use designcraft_geom::Point;
use designcraft_tools::{Mods, PointerEvent, PointerKind, ToolKey};
use serde_json::{Value, json};

use crate::{Session, ViewInfo};

/// A document whose theme colours stay RGB.
fn session() -> Session {
    let mut s = Session::new();
    exec(&mut s, "file.new", json!({"facingPages": false}));
    set_intent(&mut s, designcraft_doc::Intent::Web);
    s
}

fn set_intent(s: &mut Session, intent: designcraft_doc::Intent) {
    s.edit(|d, _| {
        d.settings.intent = intent;
        Ok(())
    })
    .unwrap();
}

fn exec(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn shape(s: &mut Session, shape: &str, rect: [f64; 4], color: &str) -> ItemId {
    let id = exec(s, "frame.create", json!({"rect": rect, "shape": shape, "content": "unassigned"}))["id"].as_u64().unwrap();
    exec(s, "object.color", json!({"ids": [id], "color": color}));
    exec(s, "object.stroke", json!({"ids": [id], "swatch": "[None]"}));
    ItemId(id)
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn item(s: &Session, id: ItemId) -> &Item {
    doc(s).item(id).unwrap()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn theme(s: &mut Session) -> Value {
    exec(s, "colorTheme.state", json!({}))["colors"].clone()
}

fn event(s: &mut Session, kind: PointerKind, at: (f64, f64), mods: Mods, zoom: f64) -> crate::Result<()> {
    let p = s.layout().to_canvas(SpreadRef::Doc(0), Point::new(at.0, at.1));
    s.pointer(&PointerEvent::new(kind, p.x, p.y).with_mods(mods), ViewInfo::at_zoom(zoom))
}

fn click(s: &mut Session, at: (f64, f64), mods: Mods) -> crate::Result<()> {
    let down = event(s, PointerKind::Down, at, mods, 1.0);
    down.and(event(s, PointerKind::Up, at, mods, 1.0))
}

fn drag(s: &mut Session, from: (f64, f64), to: (f64, f64), zoom: f64) {
    event(s, PointerKind::Down, from, Mods::default(), zoom).unwrap();
    event(s, PointerKind::Drag, to, Mods::default(), zoom).unwrap();
    event(s, PointerKind::Up, to, Mods::default(), zoom).unwrap();
}

const ALT: Mods = Mods { shift: false, alt: true, cmd: false, ctrl: false, space: false };
const SHIFT: Mods = Mods { shift: true, alt: false, cmd: false, ctrl: false, space: false };

#[test]
fn extracts_source_pixels_without_mutating_and_ignores_transparent_padding() {
    let png = designcraft_render::Rendered { width: 3, height: 1, pixels: vec![255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 0] }.to_png();
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let placed =
        s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(&png), "name":"palette.png", "x":36, "y":36, "width":144})).unwrap();
    let before = s.doc().unwrap().doc.clone();
    let result = s.execute("color.extractTheme", &json!({"id":placed["id"]})).unwrap();
    assert_eq!(result["colors"], json!(["#0000ff", "#ff0000"]));
    assert_eq!(s.doc().unwrap().doc, before);
    assert!(s.execute("color.extractTheme", &json!({"id":-1})).is_err());
    assert!(s.execute("color.extractTheme", &json!({"id":999999})).is_err());
}

#[test]
fn adding_theme_is_atomic_undoable_and_names_do_not_collide() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let before = s.doc().unwrap().doc.clone();
    let p = json!({"colors":["#123456", "#abcdef"], "name":"Fashion"});
    let first = s.execute("swatch.addColorTheme", &p).unwrap();
    assert_eq!(first["swatches"].as_array().unwrap().len(), 2);
    let added = s.doc().unwrap().doc.clone();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().doc, before);
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().doc, added);
    let second = s.execute("swatch.addColorTheme", &p).unwrap();
    assert_ne!(first["name"], second["name"]);
    let before = s.doc().unwrap().doc.clone();
    for p in [json!({"colors":[]}), json!({"colors":["#123456", "bad"]}), json!({"colors":["#123456"],"name":" "})] {
        assert!(s.execute("swatch.addColorTheme", &p).is_err());
        assert_eq!(s.doc().unwrap().doc, before);
    }
    assert!(s.execute("color.extractTheme", &json!({})).is_err());
}

/// The blends an edge is drawn in are no colours of the theme, wherever the edge falls between pixels.
#[test]
fn flat_art_gives_exactly_its_colours_with_the_largest_first() {
    let mut s = session();
    let red = shape(&mut s, "rectangle", [36.3, 50.7, 86.45, 150.2], "#ff0000");
    shape(&mut s, "rectangle", [86.45, 50.7, 236.1, 150.2], "#0000ff");
    let ball = shape(&mut s, "ellipse", [100.2, 300.1, 200.9, 400.8], "#00aa44");
    let before = (doc(&s).clone(), steps(&s));

    let both = exec(&mut s, "colorTheme.sample", json!({"rect": [230.0, 140.0, 40.0, 55.0]}));
    assert_eq!(both["colors"], json!(["#0000ff", "#ff0000"]));
    assert_eq!(exec(&mut s, "colorTheme.sample", json!({"ids": [red.0]}))["colors"], json!(["#ff0000"]));
    // The corners of a circle's bounds show the paper.
    assert_eq!(exec(&mut s, "colorTheme.sample", json!({"ids": [ball.0]}))["colors"], json!(["#00aa44", "#ffffff"]));

    // The same drag at another zoom reads the same page.
    s.set_tool("colorTheme");
    exec(&mut s, "colorTheme.clear", json!({}));
    drag(&mut s, (40.0, 55.0), (230.0, 140.0), 0.4);
    let far = theme(&mut s);
    exec(&mut s, "colorTheme.clear", json!({}));
    drag(&mut s, (40.0, 55.0), (230.0, 140.0), 7.0);
    assert_eq!((&theme(&mut s), &far), (&far, &both["colors"]));
    assert_eq!((doc(&s).clone(), steps(&s)), before, "picking changes nothing in the document");
}

#[test]
fn text_and_more_than_five_colours_are_sampled() {
    let mut s = session();
    exec(
        &mut s,
        "frame.create",
        json!({"rect": [50, 50, 300, 120], "content": "text", "text": "Set in black on white paper, line after line of it"}),
    );
    let r = exec(&mut s, "colorTheme.sample", json!({"rect": [50, 50, 300, 90]}));
    let colors: Vec<[u8; 4]> =
        r["colors"].as_array().unwrap().iter().map(|c| designcraft_color::Color::from_hex(c.as_str().unwrap()).unwrap().to_rgba8(1.0)).collect();
    assert_eq!(colors[0], [255; 4]);
    assert!(colors.iter().any(|c| c[..3].iter().all(|v| *v < 90)), "{colors:?}");

    for (i, color) in ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#00ffff", "#ff00ff"].into_iter().enumerate() {
        let x = 50.0 + 30.0 * i as f64;
        shape(&mut s, "rectangle", [x, 300.0, x + 30.0, 400.0], color);
    }
    assert_eq!(exec(&mut s, "colorTheme.sample", json!({"rect": [50, 300, 230, 400]}))["colors"].as_array().unwrap().len(), 5);
}

/// A click picks while there is no theme or Alt is held, and colours while there is one. A drag shows its theme before it is
/// kept, Esc takes the drag back, then clears the theme. Another tool leaves the theme alone.
#[test]
fn the_tool_picks_applies_previews_and_clears() {
    let mut s = session();
    let red = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#ff0000");
    let blue = shape(&mut s, "rectangle", [250.0, 50.0, 350.0, 150.0], "#0000ff");
    let view = ViewInfo::at_zoom(1.0);
    s.set_tool("colorTheme");

    event(&mut s, PointerKind::Down, (40.0, 40.0), Mods::default(), 1.0).unwrap();
    event(&mut s, PointerKind::Drag, (360.0, 160.0), Mods::default(), 1.0).unwrap();
    assert_eq!(s.color_theme_preview(view).unwrap().len(), 3);
    assert_eq!(theme(&mut s), json!([]));
    assert!(s.tool_key(ToolKey::Escape, Mods::default(), view).unwrap());
    event(&mut s, PointerKind::Up, (360.0, 160.0), Mods::default(), 1.0).unwrap();
    assert_eq!((theme(&mut s), s.color_theme_preview(view)), (json!([]), None));

    click(&mut s, (100.0, 100.0), Mods::default()).unwrap();
    assert_eq!(theme(&mut s), json!(["#ff0000"]));
    s.set_tool("selection");
    s.set_tool("colorTheme");
    // The theme colours the blue object now; with Alt that object gives the theme.
    let was = item(&s, blue).fill.clone();
    click(&mut s, (300.0, 100.0), ALT).unwrap();
    assert_eq!((theme(&mut s), &item(&s, blue).fill), (json!(["#0000ff"]), &was));
    click(&mut s, (100.0, 100.0), Mods::default()).unwrap();
    assert_eq!(item(&s, red).fill, was);
    assert_eq!(theme(&mut s), json!(["#0000ff"]));

    click(&mut s, (-5000.0, 100.0), ALT).unwrap_err();
    assert_eq!(theme(&mut s), json!(["#0000ff"]), "a refused pick leaves the theme");

    // The exact colour, and the rule it was asked for.
    exec(&mut s, "colorTheme.options", json!({"rule": "triad"}));
    click(&mut s, (300.0, 100.0), Mods { alt: true, ..SHIFT }).unwrap();
    let state = exec(&mut s, "colorTheme.state", json!({}));
    assert_eq!((&state["source"], &state["rule"], &state["colors"][0]), (&json!("rule"), &json!("triad"), &json!("#0000ff")));
    assert_eq!(state["colors"].as_array().unwrap().len(), 5);

    assert!(s.tool_key(ToolKey::Escape, Mods::default(), view).unwrap());
    assert_eq!(theme(&mut s), json!([]));
    assert!(!s.tool_key(ToolKey::Escape, Mods::default(), view).unwrap(), "nothing left for the tool to take back");
}

#[test]
fn a_locked_object_is_sampled_but_not_coloured() {
    let mut s = session();
    let locked = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#ff0000");
    let open = shape(&mut s, "rectangle", [250.0, 50.0, 350.0, 150.0], "#0000ff");
    exec(&mut s, "object.lock", json!({"ids": [locked.0]}));
    exec(&mut s, "colorTheme.sample", json!({"at": [100, 100]}));
    assert_eq!(theme(&mut s), json!(["#ff0000"]));

    exec(&mut s, "colorTheme.fromRule", json!({"base": "#00ff00", "rule": "shades"}));
    let before = (doc(&s).clone(), steps(&s));
    s.execute("colorTheme.apply", &json!({"ids": [locked.0]})).unwrap_err();
    assert_eq!((doc(&s).clone(), steps(&s)), before);
    let kept = item(&s, locked).clone();
    assert_eq!(exec(&mut s, "colorTheme.apply", json!({"ids": [locked.0, open.0]}))["applied"], 1);
    assert_eq!(item(&s, locked), &kept);
    assert_ne!(item(&s, open).fill, kept.fill);
}

/// Fill, stroke, a group's members, a frame's text and a selected part of it, one undo step each, with no swatch listed.
#[test]
fn applying_colours_what_it_names_and_undoes_in_steps() {
    let mut s = session();
    let a = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#111111");
    let b = shape(&mut s, "rectangle", [250.0, 50.0, 350.0, 150.0], "#111111");
    let r = exec(&mut s, "frame.create", json!({"rect": [50, 200, 450, 300], "content": "text", "text": "one two"}));
    let (frame, story) = (r["id"].as_u64().unwrap(), designcraft_doc::StoryId(r["story"].as_u64().unwrap()));
    exec(&mut s, "swatch.addColorTheme", json!({"colors": ["#0000ff"]}));
    exec(&mut s, "colorTheme.fromRule", json!({"base": "#ff0000", "rule": "complementary"}));
    let fill_of = |s: &Session, id: ItemId| doc(s).resolve_color(&item(s, id).fill.swatch, 1.0).unwrap().to_hex();
    let text_colors = |s: &Session| -> Vec<String> {
        let st = doc(s).story(story).unwrap();
        st.runs().map(|(_, f)| f.over.fill.as_ref().map_or("-".into(), |n| doc(s).resolve_color(n, 1.0).unwrap().to_hex())).collect()
    };
    let start = (doc(&s).clone(), steps(&s));

    exec(&mut s, "colorTheme.apply", json!({"ids": [a.0]}));
    assert_eq!((fill_of(&s, a), steps(&s)), ("#ff0000".into(), start.1 + 1));
    exec(&mut s, "colorTheme.apply", json!({"ids": [a.0]}));
    assert_eq!(steps(&s), start.1 + 1, "a colour the object has already is no step");
    exec(&mut s, "colorTheme.apply", json!({"ids": [b.0], "target": "stroke"}));
    assert_eq!(fill_of(&s, b), "#111111");
    assert!(item(&s, b).stroke.weight > 0.0 && !item(&s, b).stroke.is_none(), "a stroke that shows");
    exec(&mut s, "colorTheme.apply", json!({"ids": [frame], "target": "text"}));
    assert_eq!(text_colors(&s), ["#ff0000"]);
    assert!(item(&s, ItemId(frame)).fill.is_none());
    assert!(doc(&s).swatches.iter().filter(|w| start.0.swatch(&w.name).is_none()).all(|w| w.hidden));
    for _ in 0..3 {
        exec(&mut s, "edit.undo", json!({}));
    }
    assert_eq!((doc(&s), steps(&s)), (&start.0, start.1));

    // Selected characters stand for the text they are in.
    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 0, "focus": 3}));
    exec(&mut s, "colorTheme.apply", json!({"ids": [frame], "target": "text"}));
    assert_eq!(text_colors(&s), ["#ff0000", "-"]);

    let group = exec(&mut s, "object.group", json!({"ids": [a.0, b.0]}))["id"].as_u64().unwrap();
    assert_eq!(exec(&mut s, "colorTheme.apply", json!({"ids": [group], "index": 0}))["applied"], 2);
    assert_eq!([fill_of(&s, a), fill_of(&s, b)], ["#ff0000", "#ff0000"]);
}

#[test]
fn variations_start_from_the_themes_own_colours() {
    let mut s = session();
    exec(&mut s, "colorTheme.fromRule", json!({"base": "#3366cc", "rule": "monochromatic"}));
    let own = theme(&mut s);
    exec(&mut s, "colorTheme.select", json!({"index": 2}));
    let dark = exec(&mut s, "colorTheme.variation", json!({"name": "dark"}))["colors"].clone();
    exec(&mut s, "colorTheme.variation", json!({"name": "muted"}));
    assert_eq!(exec(&mut s, "colorTheme.variation", json!({"name": "dark"}))["colors"], dark);
    let rows = exec(&mut s, "colorTheme.state", json!({"all": true}))["themes"].clone();
    assert_eq!(rows.as_array().unwrap().iter().find(|r| r["id"] == "dark").unwrap()["colors"], dark);
    assert_eq!(rows.as_array().unwrap().iter().find(|r| r["id"] == "triad").unwrap()["colors"][0], dark[2]);
    let back = exec(&mut s, "colorTheme.variation", json!({"name": "none"}));
    assert_eq!((&back["colors"], &back["active"]), (&own, &json!(2)));
}

/// One colour of the theme is a swatch named by its values, brought in once.
#[test]
fn one_colour_is_added_once() {
    let mut s = session();
    exec(&mut s, "colorTheme.fromRule", json!({"base": "#336699", "rule": "shades"}));
    // Used as an unnamed colour before it is added.
    let a = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#336699");
    let groups = doc(&s).color_groups.len();
    let start = (doc(&s).clone(), steps(&s));
    let made = exec(&mut s, "colorTheme.addToSwatches", json!({"index": 0}));
    let name = made["name"].as_str().unwrap().to_string();
    assert!(!doc(&s).swatch(&name).unwrap().hidden);
    assert_eq!((item(&s, a).fill.swatch.as_str(), doc(&s).color_groups.len()), (name.as_str(), groups));
    let again = exec(&mut s, "colorTheme.addToSwatches", json!({"index": 0}));
    assert_eq!((&again["reused"], steps(&s)), (&json!([name]), start.1 + 1));
    s.execute("colorTheme.addToSwatches", &json!({"index": 7})).unwrap_err();
    exec(&mut s, "edit.undo", json!({}));
    assert_eq!(doc(&s), &start.0);
}

/// Each add makes a group with swatches of its own, also when the first group's swatches are in a renamed group.
#[test]
fn a_theme_added_again_gets_its_own_group_and_swatches() {
    let mut s = session();
    exec(&mut s, "colorTheme.fromRule", json!({"base": "#3366cc", "rule": "triad"}));
    let shown = theme(&mut s);
    let first = exec(&mut s, "colorTheme.addToSwatches", json!({}));
    exec(&mut s, "swatch.renameColorGroup", json!({"name": first["name"], "to": "Kept"}));
    let second = exec(&mut s, "colorTheme.addToSwatches", json!({}));
    let by_rule = exec(&mut s, "swatch.addColorTheme", json!({"base": "#3366cc", "rule": "triad"}));
    let mut all = std::collections::HashSet::new();
    for (made, group) in [(&first, "Kept"), (&second, second["name"].as_str().unwrap()), (&by_rule, by_rule["name"].as_str().unwrap())] {
        let g = doc(&s).color_groups.iter().find(|g| g.name == group).unwrap();
        assert_eq!(json!(g.swatches), made["swatches"]);
        let colors: Vec<String> = g.swatches.iter().map(|n| doc(&s).resolve_color(n, 1.0).unwrap().to_hex()).collect();
        assert_eq!(json!(colors), shown);
        assert!(g.swatches.iter().all(|n| all.insert(n.clone())));
    }
}

/// CMYK for a print document by intent and by choice; what the press can't show is converted all the same and reported.
#[test]
fn a_wide_gamut_green_is_adjusted_to_cmyk_by_intent_or_choice() {
    let _settings = crate::colormgmt::lock_settings();
    let mut s = session();
    let colors = json!(["#00ff00", "#808080"]);
    let models = |s: &Session, made: &Value| -> Vec<&'static str> {
        made["swatches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| match doc(s).swatch(n.as_str().unwrap()).unwrap().value {
                designcraft_color::SwatchValue::Color { color, .. } => color.model_name(),
                _ => "",
            })
            .collect()
    };
    let cmyk = designcraft_color::Color::cmyk(0.0, 0.0, 0.0, 0.0).model_name();
    let rgb = designcraft_color::Color::BLACK.model_name();
    for (intent, convert, model) in [
        (designcraft_doc::Intent::Print, "intent", cmyk),
        (designcraft_doc::Intent::Print, "rgb", rgb),
        (designcraft_doc::Intent::Web, "intent", rgb),
        (designcraft_doc::Intent::Web, "cmyk", cmyk),
    ] {
        set_intent(&mut s, intent);
        exec(&mut s, "colorTheme.options", json!({"convert": convert}));
        let made = exec(&mut s, "swatch.addColorTheme", json!({"colors": colors}));
        assert_eq!(models(&s, &made), [model; 2], "{intent:?} {convert}");
        assert_eq!(made["outOfGamut"], if model == cmyk { json!([0]) } else { json!([]) }, "{intent:?} {convert}");
        let green = doc(&s).resolve_color(made["swatches"][0].as_str().unwrap(), 1.0).unwrap().to_hex();
        assert_eq!(green == "#00ff00", model == rgb, "{green}");
    }
}

/// A theme's colours are what the screen showed, whatever RGB the document's numbers mean.
#[test]
fn a_theme_looks_as_picked_in_a_wide_gamut_document() {
    let _settings = crate::colormgmt::lock_settings();
    let mut s = session();
    exec(&mut s, "color.assignProfiles", json!({"rgb": cms::PROPHOTO_RGB}));
    let art = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#a07850");
    let other = shape(&mut s, "rectangle", [250.0, 50.0, 350.0, 150.0], "#111111");
    let shows = |s: &Session, name: &str| doc(s).resolve_color(name, 1.0).unwrap().to_rgba8(1.0);
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
    let art_shows = shows(&s, &item(&s, art).fill.swatch);
    exec(&mut s, "colorTheme.sample", json!({"ids": [art.0]}));
    exec(&mut s, "colorTheme.apply", json!({"ids": [other.0]}));
    assert!(near(shows(&s, &item(&s, other).fill.swatch), art_shows));
    let colors = theme(&mut s);
    let made = exec(&mut s, "swatch.addColorTheme", json!({"colors": colors}));
    assert!(near(shows(&s, made["swatches"][0].as_str().unwrap()), art_shows));
}

#[test]
fn hostile_parameters_are_refused_and_change_nothing() {
    let mut s = session();
    let a = shape(&mut s, "rectangle", [50.0, 50.0, 150.0, 150.0], "#ff0000");
    s.execute("colorTheme.apply", &json!({"ids": [a.0]})).unwrap_err();
    s.execute("colorTheme.sample", &json!({"ids": []})).unwrap_err();
    exec(&mut s, "colorTheme.sample", json!({"ids": [a.0]}));
    exec(&mut s, "selection.set", json!({"ids": []}));
    let before = (doc(&s).clone(), s.color_theme().cloned(), steps(&s));
    let huge = 1e300;
    for (id, p) in [
        ("colorTheme.sample", json!({})),
        ("colorTheme.sample", json!({"rect": [0, 0, 0, 0]})),
        ("colorTheme.sample", json!({"rect": [0, 0, 1e-9, 50]})),
        ("colorTheme.sample", json!({"rect": [0, 0, 50000, 50000]})),
        ("colorTheme.sample", json!({"rect": [-huge, -huge, huge, huge]})),
        ("colorTheme.sample", json!({"rect": [huge, huge, huge, huge]})),
        ("colorTheme.sample", json!({"rect": [0, 0, null, 50]})),
        ("colorTheme.sample", json!({"rect": [0, 0, 50, 50], "spread": 99})),
        ("colorTheme.sample", json!({"rect": [0, 0, 50, 50], "commit": "no"})),
        ("colorTheme.sample", json!({"at": [huge, 0]})),
        ("colorTheme.sample", json!({"at": [100, 100], "spread": 99})),
        ("colorTheme.sample", json!({"at": [100, 100], "ids": [a.0]})),
        ("colorTheme.sample", json!({"ids": [999_999]})),
        ("colorTheme.sample", json!({"ids": [-1]})),
        ("colorTheme.fromRule", json!({"at": [huge, huge]})),
        ("colorTheme.fromRule", json!({"at": [100, 100], "spread": 99})),
        ("colorTheme.fromRule", json!({"base": "#ff0000", "rule": "nonsense"})),
        ("colorTheme.fromRule", json!({"base": "nonsense", "rule": "triad"})),
        ("colorTheme.fromRule", json!({"rule": "triad"})),
        ("colorTheme.variation", json!({"name": "loud"})),
        ("colorTheme.select", json!({"index": 1})),
        ("colorTheme.options", json!({"convert": "lab"})),
        ("colorTheme.apply", json!({})),
        ("colorTheme.apply", json!({"ids": []})),
        ("colorTheme.apply", json!({"ids": [999_999]})),
        ("colorTheme.apply", json!({"ids": [a.0], "index": 9})),
        ("colorTheme.apply", json!({"ids": [a.0], "target": "gap"})),
        ("colorTheme.apply", json!({"ids": [a.0], "target": "text"})),
        ("colorTheme.apply", json!({"ids": [a.0], "convert": "lab"})),
        ("colorTheme.addToSwatches", json!({"name": " "})),
        ("colorTheme.addToSwatches", json!({"convert": 4})),
        ("swatch.addColorTheme", json!({"base": "#ff0000", "rule": "nonsense"})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p}");
        assert_eq!((doc(&s), s.color_theme().cloned(), steps(&s)), (&before.0, before.1.clone(), before.2), "{id} {p}");
    }
}

#[test]
fn an_unknown_conversion_in_the_preferences_reads_as_the_default() {
    let prefs: crate::Prefs = serde_json::from_value(json!({"colorThemeConvert": "spectral", "starInset": 0.25})).unwrap();
    assert_eq!((prefs.color_theme_convert, prefs.star_inset), (super::ThemeConversion::Intent, 0.25));
}
