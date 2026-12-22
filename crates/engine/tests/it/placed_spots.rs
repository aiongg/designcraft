//! The spot swatches that placed graphics bring, through the commands that place, relink and remove them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use designcraft_color::{Color, ColorType, SwatchValue};
use designcraft_doc::{Document, SpotColor};
use designcraft_engine::Session;
use serde_json::{Value, json};

const GOLD: [f32; 4] = [0.0, 0.3, 1.0, 0.0];
const NAVY: [f32; 4] = [1.0, 0.8, 0.0, 0.3];

/// The PDF colour space of ink `name`, whose full strength is `full` in the `alternate` space.
fn ink(name: &str, alternate: &str, full: &[f32]) -> String {
    let full: Vec<String> = full.iter().map(f32::to_string).collect();
    let none = vec!["0"; full.len()].join(" ");
    let (name, full) = (name.replace(' ', "#20"), full.join(" "));
    format!("[/Separation/{name}/{alternate}<</FunctionType 2/Domain[0 1]/N 1/C0[{none}]/C1[{full}]>>]")
}

/// Writes a one-page PDF that paints a process colour and each of `inks`, in that order.
fn pdf(dir: &Path, name: &str, inks: &[String]) -> PathBuf {
    let spaces: String = inks.iter().enumerate().map(|(i, space)| format!("/S{i} {space}")).collect();
    let paints: String = (0..inks.len()).map(|i| format!("/S{i} cs 1 scn {i} 20 10 10 re f ")).collect();
    let content = format!("0 1 1 0 k 0 0 10 10 re f {paints}");
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Resources<</ColorSpace<<{spaces}>>>>/Contents 4 0 R>>"),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = "%PDF-1.7\n".to_string();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n\r\n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let at = out.len();
    out.push_str(&format!("{xref}trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1));
    let path = dir.join(name);
    std::fs::write(&path, out).unwrap();
    path
}

fn two_spots(dir: &Path) -> PathBuf {
    pdf(dir, "two-spots.pdf", &[ink("Brand Gold", "DeviceCMYK", &GOLD), ink("Brand Navy", "DeviceCMYK", &NAVY)])
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn new_document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    s
}

fn place(s: &mut Session, path: &Path, x: u32) -> Value {
    run(s, "file.place", json!({"path": path, "x": x, "y": 50}))
}

fn document(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn names(s: &Session) -> Vec<String> {
    document(s).swatches.iter().map(|w| w.name.clone()).collect()
}

/// The swatches a placed graphic defines, by name.
fn locked(s: &Session) -> Vec<String> {
    document(s).placed_spot_swatches().into_iter().collect()
}

/// Whether swatch `name` is a `kind` colour of `cmyk`.
fn is(s: &Session, name: &str, kind: ColorType, cmyk: [f32; 4]) -> bool {
    match document(s).swatch(name).map(|w| w.value.clone()) {
        Some(SwatchValue::Color { color: Color::Cmyk { c, m, y, k }, color_type }) => {
            color_type == kind && [c, m, y, k].iter().zip(cmyk).all(|(a, b)| (a - b).abs() < 1e-4)
        }
        _ => false,
    }
}

#[test]
fn placing_a_pdf_adds_its_spots_as_locked_swatches_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    let (before, steps) = (names(&s), undo_len(&s));
    let placed = place(&mut s, &two_spots(dir.path()), 50);
    assert_eq!(placed["spots"], json!({"added": ["Brand Gold", "Brand Navy"], "replaced": []}));
    assert_eq!(placed["warnings"], json!([]));
    assert_eq!(names(&s), [before.clone(), vec!["Brand Gold".into(), "Brand Navy".into()]].concat());
    assert!(is(&s, "Brand Gold", ColorType::Spot, GOLD) && is(&s, "Brand Navy", ColorType::Spot, NAVY));
    assert_eq!(locked(&s), ["Brand Gold", "Brand Navy"]);
    assert_eq!(undo_len(&s), steps + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), before);
    assert!(document(&s).used_assets().is_empty(), "the graphic is gone too");
}

#[test]
fn a_placed_swatch_only_takes_another_colour_type() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    place(&mut s, &two_spots(dir.path()), 50);
    let (before, steps) = (document(&s), undo_len(&s));
    for (id, params) in [
        ("swatch.options", json!({"name": "Brand Gold", "to": "Gold 1"})),
        ("swatch.options", json!({"name": "Brand Gold", "color": {"c": 50, "m": 0, "y": 0, "k": 0}})),
        ("swatch.delete", json!({"name": "Brand Gold"})),
    ] {
        let e = s.execute(id, &params).unwrap_err().to_string();
        assert!(e.contains("Brand Gold") && e.contains("placed graphic"), "{id} {params}: {e}");
        assert!(before == document(&s) && undo_len(&s) == steps, "{id} {params} changes nothing");
    }
    run(&mut s, "swatch.options", json!({"name": "Brand Gold", "spot": false}));
    // A later edit does not bring the graphic's definition back.
    run(&mut s, "frame.create", json!({"rect": [0, 0, 20, 20]}));
    assert!(is(&s, "Brand Gold", ColorType::Process, GOLD));
    assert_eq!(locked(&s), ["Brand Navy"]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(is(&s, "Brand Gold", ColorType::Spot, GOLD));
    assert_eq!(locked(&s), ["Brand Gold", "Brand Navy"]);
}

/// Overprinting is the document's setting, not the graphic's: the swatch takes it and the graphic still defines it.
#[test]
fn a_placed_swatch_that_overprints_is_still_the_graphics() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    place(&mut s, &two_spots(dir.path()), 50);
    run(&mut s, "swatch.options", json!({"name": "Brand Gold", "overprint": true}));
    assert!(document(&s).swatch("Brand Gold").unwrap().overprint);
    assert_eq!(locked(&s), ["Brand Gold", "Brand Navy"]);
}

#[test]
fn deleting_the_graphic_makes_its_swatches_ordinary_until_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    let id = place(&mut s, &two_spots(dir.path()), 50)["id"].clone();
    run(&mut s, "edit.clear", json!({"ids": [id]}));
    assert!(locked(&s).is_empty());
    run(&mut s, "swatch.options", json!({"name": "Brand Gold", "to": "Gold 1"}));
    run(&mut s, "swatch.delete", json!({"name": "Brand Navy"}));
    let left = names(&s);
    assert!(left.contains(&"Gold 1".into()) && !left.iter().any(|n| n.starts_with("Brand")), "{left:?}");
    for _ in 0..3 {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(locked(&s), ["Brand Gold", "Brand Navy"]);
}

#[test]
fn a_swatch_of_the_same_name_changes_only_with_the_preference() {
    const OWN: [f32; 4] = [0.1, 0.2, 0.3, 0.4];
    let dir = tempfile::tempdir().unwrap();
    let path = two_spots(dir.path());
    for replace in [false, true] {
        let mut s = new_document();
        run(&mut s, "prefs.set", json!({"placedSpotsReplace": replace}));
        run(&mut s, "swatch.create", json!({"name": "Brand Gold", "color": {"c": 10, "m": 20, "y": 30, "k": 40}, "spot": true}));
        let steps = undo_len(&s);
        let check = |s: &Session, when: &str| {
            let (color, placed) = if replace { (GOLD, vec!["Brand Gold", "Brand Navy"]) } else { (OWN, vec!["Brand Navy"]) };
            assert!(is(s, "Brand Gold", ColorType::Spot, color), "replace {replace}, {when}");
            assert_eq!(locked(s), placed, "replace {replace}, {when}");
        };
        let first = place(&mut s, &path, 50);
        check(&s, "placed once");
        let replaced = if replace { json!(["Brand Gold"]) } else { json!([]) };
        assert_eq!(first["spots"], json!({"added": ["Brand Navy"], "replaced": replaced}));
        let told = first["warnings"].as_array().unwrap().iter().any(|w| {
            let w = w.as_str().unwrap();
            w.contains("Brand Gold") && w.contains("two-spots.pdf")
        });
        assert_eq!(told, replace, "{first}");
        let second = place(&mut s, &path, 300);
        assert!(second.get("spots").is_none() && second.get("warnings").is_none(), "replace {replace}: {second}");
        check(&s, "placed twice");
        assert_eq!(undo_len(&s), steps + 2);
        run(&mut s, "edit.undo", json!({}));
        check(&s, "after one undo");
        run(&mut s, "edit.undo", json!({}));
        assert!(is(&s, "Brand Gold", ColorType::Spot, OWN), "replace {replace}");
        assert!(locked(&s).is_empty() && !names(&s).contains(&"Brand Navy".into()), "replace {replace}");
    }
}

#[test]
fn relinking_to_a_file_without_an_ink_unlocks_its_swatch() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    let asset = place(&mut s, &two_spots(dir.path()), 50)["asset"].clone();
    let navy_only = pdf(dir.path(), "navy.pdf", &[ink("Brand Navy", "DeviceCMYK", &NAVY)]);
    run(&mut s, "links.relink", json!({"asset": asset, "path": navy_only}));
    assert_eq!(locked(&s), ["Brand Navy"]);
    run(&mut s, "swatch.options", json!({"name": "Brand Gold", "to": "Gold 1"}));
    assert!(is(&s, "Gold 1", ColorType::Spot, GOLD));
}

/// A document saved before graphics brought their spot inks: its assets list none.
#[test]
fn add_placed_spots_reads_an_older_documents_graphics_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_document();
    let before = names(&s);
    place(&mut s, &two_spots(dir.path()), 50);
    s.edit(|d, _| {
        d.assets.values_mut().for_each(|a| Arc::make_mut(a).spots.clear());
        d.swatches.retain(|w| !w.imported);
        Ok(())
    })
    .unwrap();
    assert_eq!(names(&s), before, "nothing is read until the command runs");
    let steps = undo_len(&s);
    let first = run(&mut s, "swatch.addPlacedSpots", json!({}));
    assert_eq!((&first["added"], &first["replaced"]), (&json!(2), &json!(0)), "{first}");
    assert_eq!(locked(&s), ["Brand Gold", "Brand Navy"]);
    assert_eq!(undo_len(&s), steps + 1);
    let added = document(&s);
    let second = run(&mut s, "swatch.addPlacedSpots", json!({}));
    assert_eq!((&second["added"], &second["replaced"]), (&json!(0), &json!(0)), "{second}");
    assert!(added == document(&s) && undo_len(&s) == steps + 1, "the second run changes nothing");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), before);
}

/// A stored Lab colour raises the document's version, which a graphic's ink must not do.
#[test]
fn spots_survive_saving_without_a_lab_colour_in_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let art = pdf(dir.path(), "art.pdf", &[ink("Brand Gold", "DeviceCMYK", &GOLD), ink("Signal Red", "DeviceRGB", &[1.0, 0.0, 0.0])]);
    let path = dir.path().join("spots.designcraft");
    let mut s = new_document();
    place(&mut s, &art, 50);
    let spots = |s: &Session| document(s).assets.values().flat_map(|a| a.spots.clone()).collect::<Vec<_>>();
    let stored = spots(&s);
    assert!(matches!(stored[..], [_, ref red] if matches!(red.color, SpotColor::Lab(_))), "{stored:?}");
    run(&mut s, "file.saveAs", json!({"path": path}));

    let mut file = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let saved = std::io::read_to_string(file.by_name("document.json").unwrap()).unwrap().replace(char::is_whitespace, "");
    assert!(saved.contains(r#""lab":["#) && !saved.contains(r#""model":"lab""#));

    let mut back = Session::new();
    run(&mut back, "file.open", json!({"path": path}));
    assert_eq!(spots(&back), stored);
    assert_eq!(locked(&back), ["Brand Gold", "Signal Red"]);
    assert!(back.execute("swatch.delete", &json!({"name": "Signal Red"})).is_err());
}

#[test]
fn a_file_with_too_many_inks_is_placed_with_the_first_ones_and_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let inks: Vec<String> = (0..100u8).map(|i| ink(&format!("Ink {i}"), "DeviceCMYK", &[f32::from(i) / 100.0, 0.5, 0.0, 0.0])).collect();
    let mut s = new_document();
    let placed = place(&mut s, &pdf(dir.path(), "many.pdf", &inks), 50);
    assert!(placed["id"].is_u64(), "{placed}");
    let added: Vec<String> = (0..64).map(|i| format!("Ink {i}")).collect();
    assert_eq!(placed["spots"]["added"], json!(added));
    assert!(placed["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("36 spot inks were not added")), "{placed}");
    assert_eq!(locked(&s).len(), added.len());
}
