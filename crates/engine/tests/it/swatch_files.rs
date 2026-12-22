//! Loading swatches from swatch exchange files, other documents and PDFs, and saving them, checked on generated
//! palettes against a list of what each file was made with. How arriving swatches settle among the ones here is
//! tested in `designcraft-doc`, and the bytes of a swatch exchange file in `designcraft-color`.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use designcraft_color::ase::{self, AseFile, AseGroup};
use designcraft_color::{Color, ColorType, Gradient, GradientKind, GradientStop, Swatch, SwatchValue};
use designcraft_doc::{ColorGroup, Document};
use designcraft_engine::Session;
use designcraft_engine::cmd::{base64_decode, base64_encode, to_bytes};
use proptest::prelude::*;
use serde_json::{Value, json};

/// The special swatches, which lead every document's list.
const SPECIALS: usize = 4;
const GROUP_NAMES: [&str; 3] = ["G", "H", "G 2"];

/// A generated swatch. Its name comes from a few that clash, some of them with a number as clashes make them.
#[derive(Clone, Debug)]
struct Made {
    name: String,
    /// 0–3 a colour (CMYK, RGB, grey, Lab), 4 a tint, 5 a gradient. A tint or a stop of what is no earlier
    /// colour makes a plain colour or stop.
    kind: u8,
    /// Tenths, which not every model stores exactly.
    parts: [u8; 4],
    spot: bool,
    of: usize,
    hidden: bool,
    group: Option<usize>,
}

fn made(kinds: std::ops::Range<u8>, unnamed: f64) -> impl Strategy<Value = Made> {
    let name = prop::sample::select(vec!["Red", "Red 2", "Red 3", "Sea", "Sea 2", "sea", "Ash"]).prop_map(str::to_string);
    // Two values for each part, so that equal colours of one name are common.
    let parts = prop::array::uniform4(prop::sample::select(vec![3u8, 7]));
    (name, kinds, parts, any::<bool>(), 0usize..6, prop::bool::weighted(unnamed), prop::option::of(0..GROUP_NAMES.len()))
        .prop_map(|(name, kind, parts, spot, of, hidden, group)| Made { name, kind, parts, spot, of, hidden, group })
}

/// A document's swatches, each with a name of its own.
fn palette() -> impl Strategy<Value = Vec<Made>> {
    prop::collection::vec(made(0..6, 0.2), 0..7).prop_map(|mut all| {
        let mut seen = HashSet::new();
        all.retain(|m| seen.insert(m.name.clone()));
        all
    })
}

fn is_color(m: &Made) -> bool {
    m.kind < 4
}

/// The colour that tint or gradient `i` is made from.
fn made_from(all: &[Made], i: usize) -> Option<usize> {
    let of = all[i].of;
    (!is_color(&all[i]) && of < i && is_color(&all[of])).then_some(of)
}

fn swatch(all: &[Made], i: usize) -> Swatch {
    let m = &all[i];
    let [a, b, c, d] = m.parts.map(|v| f32::from(v) / 10.0);
    let color = match m.kind {
        1 => Color::rgb(a, b, c),
        2 => Color::gray(a),
        3 => Color::Lab { l: a * 100.0, a: b * 100.0, b: c * -100.0 },
        _ => Color::cmyk(a, b, c, d),
    };
    let of = made_from(all, i).map(|of| all[of].name.clone());
    let value = match (m.kind, of) {
        (4, Some(base)) => SwatchValue::Tint { base, tint: a },
        (5, of) => SwatchValue::Gradient {
            gradient: Gradient {
                kind: GradientKind::Linear,
                stops: vec![GradientStop { swatch: of, ..GradientStop::new(0.0, color) }, GradientStop::new(1.0, Color::WHITE)],
            },
        },
        _ => SwatchValue::Color { color, color_type: if m.spot { ColorType::Spot } else { ColorType::Process } },
    };
    Swatch { name: m.name.clone(), value, locked: false, named: !m.hidden, hidden: m.hidden, overprint: false, imported: false, mixed: None }
}

/// The groups of a palette, the empty ones too.
fn groups(all: &[Made]) -> Vec<(String, Vec<usize>)> {
    let members = |g| (0..all.len()).filter(|&i| all[i].group == Some(g) && !all[i].hidden).collect();
    GROUP_NAMES.iter().enumerate().map(|(g, name)| (name.to_string(), members(g))).collect()
}

/// A document with a palette, and with its empty groups when `empty`.
fn session(all: &[Made], empty: bool) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.edit(|d, _| {
        d.swatches.truncate(SPECIALS);
        d.swatches.extend((0..all.len()).map(|i| swatch(all, i)));
        d.color_groups = groups(all)
            .into_iter()
            .filter(|(_, members)| empty || !members.is_empty())
            .map(|(name, members)| ColorGroup { name, swatches: members.into_iter().map(|i| all[i].name.clone()).collect() })
            .collect();
        d.refresh_gradient_stops();
        Ok(())
    })
    .unwrap();
    s
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// What differs from the document `was` with `count` undo steps.
fn changes(s: &Session, was: &Document, count: usize) -> Vec<String> {
    let mut out = Vec::new();
    if steps(s) != count {
        out.push(format!("{} undo steps, not {count}", steps(s)));
    }
    if doc(s).swatches != was.swatches {
        out.push(format!("swatches {:?}, not {:?}", doc(s).swatches, was.swatches));
    }
    if doc(s).color_groups != was.color_groups {
        out.push(format!("groups {:?}, not {:?}", doc(s).color_groups, was.color_groups));
    }
    if out.is_empty() && doc(s) != was {
        out.push("another part of the document".to_string());
    }
    out
}

const NOTHING: [String; 0] = [];

/// Numbers to three places: a file rounds the last digits of some.
fn text(c: Color) -> String {
    let near = |v: f32| (v * 1000.0).round() + 0.0;
    match c {
        Color::Cmyk { c, m, y, k } => format!("cmyk {:?}", [c, m, y, k].map(near)),
        Color::Rgb { r, g, b } => format!("rgb {:?}", [r, g, b].map(near)),
        Color::Gray { k } => format!("gray {}", near(k)),
        Color::Lab { l, a, b } => format!("lab {:?}", [l / 100.0, a / 100.0, b / 100.0].map(near)),
    }
}

/// How a swatch looks and prints, whatever it and the ones it is made from are called.
fn look(d: &Document, name: &str) -> String {
    let w = d.swatch(name).unwrap_or_else(|| panic!("no {name} in {:?}", d.swatches));
    match &w.value {
        SwatchValue::Color { color, color_type } => format!("{} {color_type:?}", text(*color)),
        SwatchValue::Tint { base, tint } => format!("{} of {}", (tint * 1000.0).round(), look(d, base)),
        SwatchValue::Gradient { gradient } => {
            let stop = |s: &GradientStop| format!("{} {} {:?}", s.offset, text(s.color), s.swatch.as_ref().map(|n| look(d, n)));
            format!("{:?} {:?}", gradient.kind, gradient.stops.iter().map(stop).collect::<Vec<_>>())
        }
        other => format!("{other:?}"),
    }
}

/// The swatches the panel lists.
fn listed(d: &Document) -> BTreeSet<String> {
    d.swatches[SPECIALS..].iter().filter(|w| !w.hidden).map(|w| w.name.clone()).collect()
}

/// `name`, or its first number that is free, which `taken` then has.
fn numbered(taken: &mut BTreeSet<String>, name: &str) -> String {
    let free = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{name} {n}"))).find(|n| !taken.contains(n)).unwrap();
    taken.insert(free.clone());
    free
}

/// A file and what a reader should find in it.
#[derive(Debug)]
struct Source {
    params: Value,
    /// Each swatch to choose from: its name and look, and the listed one it is made from.
    offered: Vec<(String, String, Option<String>)>,
    groups: Vec<(String, Vec<String>)>,
    is_ase: bool,
}

fn ase_source(all: &[Made]) -> Source {
    let loose: Vec<usize> = (0..all.len()).filter(|&i| all[i].group.is_none()).collect();
    let groups = groups(all);
    let order: Vec<usize> = loose.iter().chain(groups.iter().flat_map(|(_, members)| members)).copied().collect();
    let swatches = |list: &[usize]| list.iter().map(|&i| swatch(all, i)).collect::<Vec<_>>();
    let file = AseFile {
        loose: swatches(&loose),
        groups: groups.iter().map(|(name, members)| AseGroup { name: name.clone(), swatches: swatches(members) }).collect(),
        ..Default::default()
    };
    // A name the file repeats is read with a number.
    let mut taken = BTreeSet::new();
    let names: BTreeMap<usize, String> = order.iter().map(|&i| (i, numbered(&mut taken, &all[i].name))).collect();
    let mut plain = session(&[], false);
    plain
        .edit(|d, _| {
            d.swatches.extend(order.iter().map(|i| Swatch { name: names[i].clone(), ..swatch(all, *i) }));
            Ok(())
        })
        .unwrap();
    Source {
        params: json!({"base64": base64_encode(&ase::write(&file).unwrap()), "name": "Palette.ase"}),
        offered: order.iter().map(|i| (names[i].clone(), look(doc(&plain), &names[i]), None)).collect(),
        groups: groups.into_iter().map(|(name, members)| (name, members.iter().map(|i| names[i].clone()).collect())).collect(),
        is_ase: true,
    }
}

fn document_source(all: &[Made]) -> Source {
    let s = session(all, true);
    let offered = (0..all.len()).filter(|&i| !all[i].hidden).map(|i| {
        let from = made_from(all, i).filter(|&of| !all[of].hidden).map(|of| all[of].name.clone());
        (all[i].name.clone(), look(doc(&s), &all[i].name), from)
    });
    let named = |members: Vec<usize>| members.into_iter().map(|i| all[i].name.clone()).collect();
    Source {
        params: json!({"base64": base64_encode(&to_bytes(doc(&s)).unwrap()), "name": "Palette.designcraft"}),
        offered: offered.collect(),
        groups: groups(all).into_iter().map(|(name, members)| (name, named(members))).collect(),
        is_ase: false,
    }
}

fn source() -> impl Strategy<Value = Source> {
    prop_oneof![
        prop::collection::vec(made(0..4, 0.0), 1..7).prop_map(|all| ase_source(&all)),
        palette().prop_filter("a swatch to load", |all| all.iter().any(|m| !m.hidden)).prop_map(|all| document_source(&all)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Loaded swatches look as they do in their file, kinds included, beside swatches and groups that stay as they
    /// were. The groups come with the members that were free to join one, `swatch.read` tells what a load of
    /// everything does, and the same load again does nothing.
    #[test]
    fn loading_brings_what_the_file_holds_and_changes_nothing_else(
        mine in palette(),
        src in source(),
        only in prop::option::of(prop::collection::vec(any::<prop::sample::Index>(), 1..4)),
    ) {
        let mut s = session(&mine, false);
        let (was, count) = (doc(&s).clone(), steps(&s));
        let read = s.execute("swatch.read", &src.params).unwrap();
        prop_assert_eq!(changes(&s, &was, count), NOTHING, "reading changes nothing");

        let chosen: BTreeSet<String> = match &only {
            Some(only) => only.iter().map(|i| src.offered[i.index(src.offered.len())].0.clone()).collect(),
            None => src.offered.iter().map(|(name, ..)| name.clone()).collect(),
        };
        let mut params = src.params.clone();
        if only.is_some() {
            params["names"] = json!(chosen);
        }
        let done = s.execute("swatch.load", &params).unwrap();
        let d = doc(&s).clone();
        let renamed: BTreeMap<String, String> = serde_json::from_value(done["renamed"].clone()).unwrap();
        let here = |name: &String| renamed.get(name).unwrap_or(name).clone();

        let along: BTreeSet<&String> = src.offered.iter().filter(|(name, ..)| chosen.contains(name)).filter_map(|(_, _, from)| from.as_ref()).collect();
        let came: Vec<_> = src.offered.iter().filter(|(name, ..)| chosen.contains(name) || along.contains(name)).collect();
        for (name, looks, _) in &came {
            prop_assert_eq!(&look(&d, &here(name)), looks, "{} came in as {}", name, here(name));
        }
        prop_assert_eq!(d.swatches.iter().map(|w| &w.name).collect::<HashSet<_>>().len(), d.swatches.len(), "names stay unique");
        for (w, now) in was.swatches.iter().zip(&d.swatches) {
            prop_assert_eq!((&w.name, look(&was, &w.name)), (&now.name, look(&d, &now.name)));
        }
        let expected: BTreeSet<String> = listed(&was).into_iter().chain(came.iter().map(|(name, ..)| here(name))).collect();
        prop_assert_eq!(&listed(&d), &expected);
        let added: BTreeSet<String> = serde_json::from_value(done["names"].clone()).unwrap();
        prop_assert_eq!(&added, &expected.difference(&listed(&was)).cloned().collect::<BTreeSet<_>>());
        prop_assert_eq!(done["added"].as_u64(), Some(added.len() as u64));

        let mut taken: BTreeSet<String> = was.color_groups.iter().map(|g| g.name.clone()).collect();
        let mut grouped: BTreeSet<String> = was.color_groups.iter().flat_map(|g| g.swatches.clone()).collect();
        let mut groups = was.color_groups.clone();
        for (name, members) in &src.groups {
            // A group comes with a chosen member, and then with what came along for one too.
            let comes = members.iter().any(|n| chosen.contains(n));
            let joins = members.iter().filter(|n| comes && came.iter().any(|(c, ..)| c == *n)).map(here);
            let swatches: Vec<String> = joins.filter(|n| grouped.insert(n.clone())).collect();
            // An empty group of a swatch exchange file comes too, unless one of its name is here.
            let empty = src.is_ase && only.is_none() && members.is_empty() && !was.color_groups.iter().any(|g| g.name == *name);
            if !swatches.is_empty() || empty {
                groups.push(ColorGroup { name: numbered(&mut taken, name), swatches });
            }
        }
        prop_assert_eq!(&d.color_groups, &groups);

        if only.is_none() {
            let rows = read["swatches"].as_array().unwrap();
            let mut names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
            names.sort_unstable();
            prop_assert_eq!(names, chosen.iter().map(String::as_str).collect::<Vec<_>>());
            for row in rows {
                let name = row["name"].as_str().unwrap().to_string();
                let status = match (added.contains(&here(&name)), here(&name) == name) {
                    (false, _) => "same",
                    (true, true) => "new",
                    (true, false) => "renamed",
                };
                prop_assert_eq!(row["status"].as_str(), Some(status), "{}", row);
                prop_assert_eq!(row["as"].as_str().unwrap_or(&name), &here(&name));
            }
        }

        let count = if d == was { count } else { count + 1 };
        prop_assert_eq!(steps(&s), count);
        s.execute("swatch.load", &params).unwrap();
        prop_assert_eq!(changes(&s, &d, count), NOTHING, "the same file again changes nothing");
    }

    /// The colours saved, whichever are chosen, load into an empty document with their names, looks, order and
    /// groups, and into the document they came from without changing it.
    #[test]
    fn saved_swatches_load_as_they_were(
        all in palette(),
        names in prop::option::of(prop::collection::vec(any::<prop::sample::Index>(), 0..4)),
        whole in prop::option::of(prop::collection::btree_set(0..GROUP_NAMES.len(), 0..3)),
        flat in any::<bool>(),
    ) {
        prop_assume!(!all.is_empty());
        let mut s = session(&all, true);
        let (was, count) = (doc(&s).clone(), steps(&s));
        let everything = names.is_none() && whole.is_none();
        let picked: BTreeSet<usize> = names.iter().flatten().map(|i| i.index(all.len())).collect();
        let whole_group = |g: usize| everything || whole.as_ref().is_some_and(|w| w.contains(&g));
        let takes = |i: usize| !all[i].hidden && (everything || picked.contains(&i) || all[i].group.is_some_and(whole_group));

        let mut params = json!({"flat": flat});
        if names.is_some() {
            params["names"] = json!(picked.iter().map(|&i| &all[i].name).collect::<Vec<_>>());
        }
        if let Some(whole) = &whole {
            params["groups"] = json!(whole.iter().map(|&g| GROUP_NAMES[g]).collect::<Vec<_>>());
        }
        let saved = s.execute("swatch.save", &params);
        prop_assert_eq!(changes(&s, &was, count), NOTHING, "saving changes nothing");

        let stored = |i: usize| matches!(was.swatch(&all[i].name).unwrap().value, SwatchValue::Color { .. });
        let mut order: Vec<usize> = (0..all.len()).filter(|&i| all[i].group.is_none() && takes(i) && stored(i)).collect();
        let mut expected = Vec::new();
        for (g, (name, members)) in groups(&all).into_iter().enumerate() {
            let colors: Vec<usize> = members.into_iter().filter(|&i| takes(i) && stored(i)).collect();
            if !flat && (whole_group(g) || !colors.is_empty()) {
                expected.push(ColorGroup { name, swatches: colors.iter().map(|&i| all[i].name.clone()).collect() });
            }
            order.extend(colors);
        }
        if order.is_empty() {
            prop_assert!(saved.unwrap_err().to_string().contains("nothing to save"));
            return Ok(());
        }
        let saved = saved.unwrap();
        let skipped: BTreeSet<&str> = saved["skipped"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        let lost: BTreeSet<&str> = (0..all.len()).filter(|&i| takes(i) && !stored(i)).map(|i| all[i].name.as_str()).collect();
        prop_assert_eq!(skipped, lost);

        let file = json!({"base64": saved["base64"]});
        let mut other = session(&[], false);
        other.execute("swatch.load", &file).unwrap();
        let read = doc(&other);
        prop_assert_eq!(read.swatches[SPECIALS..].iter().map(|w| &w.name).collect::<Vec<_>>(), order.iter().map(|&i| &all[i].name).collect::<Vec<_>>());
        for w in &read.swatches {
            prop_assert_eq!(look(read, &w.name), look(&was, &w.name));
        }
        prop_assert_eq!(&read.color_groups, &expected);

        s.execute("swatch.load", &file).unwrap();
        prop_assert_eq!(changes(&s, &was, count), NOTHING, "its own colours are already there");
    }
}

/// Files that can't be read, names a file doesn't have and saves of nothing say why, and leave the document, its
/// history and the disk as they were.
#[test]
fn refused_swatch_files_change_nothing() {
    let dir = tempfile::Builder::new().prefix("dc-swatch-files-").tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let mut s = session(&[Made { name: "Sea".into(), kind: 5, parts: [3; 4], spot: false, of: 0, hidden: false, group: None }], false);
    let red = AseFile { loose: vec![Swatch::color("Red", Color::rgb(1.0, 0.0, 0.0))], ..Default::default() };
    let whole = ase::write(&red).unwrap();
    std::fs::write(path("Cut.ase"), &whole[..whole.len() - 3]).unwrap();
    std::fs::write(path("Whole.ase"), &whole).unwrap();
    std::fs::write(path("Picture.ase"), b"\x89PNG\r\n\x1a\n and more").unwrap();
    std::fs::write(path("Drawing.eps"), b"%!PS-Adobe-3.0 EPSF-3.0\n").unwrap();
    std::fs::write(path("Short.ase"), b"ASEF\0\x01").unwrap();
    let document = to_bytes(doc(&s)).unwrap();
    std::fs::write(path("Damaged.designcraft"), &document[..document.len() / 2]).unwrap();
    // Long, and without taking room on the disk.
    std::fs::write(path("Long.ase"), &whole).unwrap();
    std::fs::OpenOptions::new().write(true).open(path("Long.ase")).unwrap().set_len(33 << 20).unwrap();
    std::fs::create_dir(path("Folder.ase")).unwrap();

    let (was, count) = (doc(&s).clone(), steps(&s));
    let loads = [
        (json!({"path": path("Cut.ase")}), "cut short"),
        (json!({"path": path("Short.ase")}), "cut short"),
        (json!({"path": path("Picture.ase")}), "isn't a swatch file"),
        (json!({"path": path("Drawing.eps")}), "isn't a swatch file"),
        (json!({"path": path("Damaged.designcraft")}), ""),
        (json!({"path": path("Long.ase")}), "longer than"),
        (json!({"path": path("Folder.ase")}), "can't read"),
        (json!({"path": path("Missing.ase")}), "can't read"),
        (json!({"base64": base64_encode(b"nope"), "name": "Nope.ase"}), "`Nope.ase` isn't a swatch file"),
        (json!({}), "path"),
        (json!({"path": path("Whole.ase"), "names": ["Red", "Blue"]}), "no swatch `Blue` in the file"),
        (json!({"path": path("Whole.ase"), "names": []}), "at least one name"),
        (json!({"path": path("Whole.ase"), "names": "Red"}), "list of names"),
    ];
    let mut refused = |id: &str, params: &Value, why: &str| {
        let e = s.execute(id, params).unwrap_err().to_string();
        assert!(e.contains(why), "{id} {params}: {e}");
        assert_eq!(changes(&s, &was, count), NOTHING, "{id} {params}");
    };
    for (params, why) in &loads {
        refused("swatch.load", params, why);
        if params.get("names").is_none() {
            refused("swatch.read", params, why);
        }
    }
    for names in [json!(["Sea"]), json!(["[Black]"]), json!(["Nobody"]), json!([])] {
        refused("swatch.save", &json!({"path": path("Saved.ase"), "names": names}), "nothing to save");
    }
    assert!(!dir.path().join("Saved.ase").exists());
}

/// A document gives its swatches without being opened, and gives the same ones as an IDML package. An unnamed
/// colour of an object isn't one of them.
#[test]
fn a_document_and_its_idml_package_give_the_same_swatches() {
    let one = |name: &str, kind, of, group| Made { name: name.into(), kind, parts: [2, 4, 6, 8], spot: kind == 0, of, hidden: false, group };
    let mut s = session(&[one("Gold", 0, 0, Some(0)), one("Mint", 1, 0, None), one("Gold tint", 4, 0, Some(0)), one("Sky", 5, 1, None)], false);
    let id = s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap()["id"].clone();
    s.execute("object.color", &json!({"ids": [id], "color": {"c": 11, "m": 22, "y": 33, "k": 44}})).unwrap();
    let from = doc(&s).clone();
    assert!(from.swatches.iter().any(|w| w.hidden), "the frame's colour is an unnamed one");

    for (name, bytes) in [("Source.designcraft", to_bytes(&from).unwrap()), ("Source.idml", designcraft_idml::export_idml(&from))] {
        let mut t = session(&[], false);
        let done = t.execute("swatch.load", &json!({"base64": base64_encode(&bytes), "name": name})).unwrap();
        assert_eq!(t.documents().len(), 1, "{name}");
        assert_eq!(done["file"], name);
        assert_eq!(listed(doc(&t)), listed(&from), "{name}");
        for n in listed(&from) {
            assert_eq!(look(doc(&t), &n), look(&from, &n), "{name}: {n}");
        }
        assert_eq!(doc(&t).color_groups, [ColorGroup { name: "G".into(), swatches: vec!["Gold".into(), "Gold tint".into()] }], "{name}");
    }
}

/// A file named without an extension gets one, and holds what the reply without a path holds.
#[test]
fn a_saved_file_has_the_extension() {
    let dir = tempfile::Builder::new().prefix("dc-swatch-save-").tempdir().unwrap();
    let mut s = session(&[Made { name: "Sea".into(), kind: 1, parts: [3; 4], spot: false, of: 0, hidden: false, group: None }], false);
    let bytes = base64_decode(s.execute("swatch.save", &json!({})).unwrap()["base64"].as_str().unwrap());
    let saved = s.execute("swatch.save", &json!({"path": dir.path().join("Brand").to_string_lossy()})).unwrap();
    assert_eq!(std::fs::read(dir.path().join("Brand.ase")).unwrap(), bytes);
    assert_eq!(saved["path"], json!(dir.path().join("Brand.ase").to_string_lossy()));
}

/// A replaced spot swatch keeps the document's overprint default; one that becomes a process colour has none.
#[test]
fn a_replaced_swatch_keeps_the_documents_overprint_default() {
    let color = Color::rgb(1.0, 0.0, 0.0);
    for (color_type, overprints) in [(ColorType::Spot, true), (ColorType::Process, false)] {
        let mut s = session(&[Made { name: "Sea".into(), kind: 0, parts: [3; 4], spot: true, of: 0, hidden: false, group: None }], false);
        s.execute("swatch.options", &json!({"name": "Sea", "overprint": true})).unwrap();
        let sea = Swatch { value: SwatchValue::Color { color, color_type }, ..Swatch::color("Sea", color) };
        let file = ase::write(&AseFile { loose: vec![sea], ..Default::default() }).unwrap();
        let done = s.execute("swatch.load", &json!({"base64": base64_encode(&file), "replace": true})).unwrap();
        assert_eq!(done["replaced"], 1);
        assert_eq!(doc(&s).swatch("Sea").unwrap().overprint, overprints);
    }
}

/// A PDF with a page for each content stream; `/Gold` and `/Sea` are spot inks.
fn pdf(pages: &[&str]) -> Vec<u8> {
    let ink = |name: &str, cmyk: &str| {
        let look = format!("<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[{cmyk}]/N 1>>");
        format!("/{name}[/Separation/{name}/DeviceCMYK {look}]")
    };
    let spaces = ink("Gold", "0 0.25 1 0") + &ink("Sea", "1 0.5 0 0");
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 3 + i * 2)).collect();
    let mut objects = vec!["<</Type/Catalog/Pages 2 0 R>>".to_string(), format!("<</Type/Pages/Kids[{kids}]/Count {}>>", pages.len())];
    for (i, content) in pages.iter().enumerate() {
        let contents = 4 + i * 2;
        objects.push(format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 50 50]/Resources<</ColorSpace<<{spaces}>>>>/Contents {contents} 0 R>>"));
        objects.push(format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = "%PDF-1.4\n".to_string();
    let mut at = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1));
    at.iter().for_each(|at| out.push_str(&format!("{at:010} 00000 n \n")));
    out.push_str(&format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1));
    out.into_bytes()
}

/// A PDF gives the spot colours its pages paint with, each once. While it is placed it defines them, so a file
/// that has another of that name can't replace it.
#[test]
fn a_pdf_gives_its_spot_colors() {
    let bytes = pdf(&["/Gold cs 1 scn 0 0 9 9 re f", "/Sea cs 1 scn 0 0 9 9 re f /Gold cs 1 scn 9 9 9 9 re f"]);
    let params = json!({"base64": base64_encode(&bytes), "name": "Art.ai"});
    let mut s = session(&[], false);
    let done = s.execute("swatch.load", &params).unwrap();
    assert_eq!(done["names"], json!(["Gold", "Sea"]));
    assert_eq!(look(doc(&s), "Gold"), format!("{} Spot", text(Color::cmyk(0.0, 0.25, 1.0, 0.0))));
    assert_eq!(look(doc(&s), "Sea"), format!("{} Spot", text(Color::cmyk(1.0, 0.5, 0.0, 0.0))));

    let was = doc(&s).clone();
    let plain = json!({"base64": base64_encode(&pdf(&["1 0 0 rg 0 0 9 9 re f"])), "name": "Plain.pdf"});
    let e = s.execute("swatch.load", &plain).unwrap_err().to_string();
    assert!(e.contains("no spot colors") && *doc(&s) == was, "{e}");

    let mut placed = session(&[], false);
    placed.execute("file.place", &json!({"base64": base64_encode(&bytes), "name": "Art.pdf", "x": 0, "y": 0})).unwrap();
    let gold = look(doc(&placed), "Gold");
    let other = AseFile { loose: vec![Swatch::color("Gold", Color::rgb(1.0, 0.0, 0.0))], ..Default::default() };
    let other = json!({"base64": base64_encode(&ase::write(&other).unwrap()), "replace": true});
    let done = placed.execute("swatch.load", &other).unwrap();
    assert_eq!((look(doc(&placed), "Gold"), &done["renamed"]), (gold, &json!({"Gold": "Gold 2"})));
}
