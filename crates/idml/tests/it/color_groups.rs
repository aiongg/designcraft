use designcraft_color::{Color, Swatch};
use designcraft_doc::build::NewDocument;
use designcraft_doc::{ColorGroup, Document};
use designcraft_idml::{export_idml, import_idml};

fn group(name: &str, swatches: &[&str]) -> ColorGroup {
    ColorGroup { name: name.into(), swatches: swatches.iter().map(|n| n.to_string()).collect() }
}

/// Groups come back with their names, order and empty ones. A file that gives two groups one name
/// or lists a swatch in both is read as groups of their own, the swatch in the first.
#[test]
fn color_groups_round_trip_and_clashing_ones_are_told_apart() {
    let mut d = Document::new(&NewDocument::default());
    for (i, name) in ["Red", "Gold", "Navy", "X"].into_iter().enumerate() {
        d.swatches.push(Swatch::color(name, Color::cmyk(0.1 * i as f32, 0.5, 0.0, 0.0)));
    }
    d.color_groups = vec![group("Brand", &["Navy", "Gold"]), group("Spare", &[])];
    let back = import_idml(&export_idml(&d)).unwrap();
    assert_eq!(back.color_groups, d.color_groups);
    assert!(back.swatch("Red").is_some());

    d.color_groups = vec![group("Mood", &["X", "Red"]), group("Mood", &["Gold", "X"]), group("Mood", &["Navy", "[Black]"])];
    let back = import_idml(&export_idml(&d)).unwrap();
    assert_eq!(back.color_groups, [group("Mood", &["X", "Red"]), group("Mood 2", &["Gold"]), group("Mood 3", &["Navy"])]);
}
