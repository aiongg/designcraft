use designcraft_color::swatch::{Swatch, default_swatches};
use designcraft_color::{Color, ColorType, SwatchValue};

use super::marks::{RowMarks, RowMode, row_label, row_marks};

/// A row's accessible name says what its marks show.
#[test]
fn swatch_rows_say_their_marks() {
    let all = default_swatches();
    let label = |name: &str| row_label("", name, row_marks(&all, all.iter().find(|s| s.name == name).unwrap()));
    assert_eq!(label("[Black]"), "[Black], Process, CMYK, Cannot be edited");
    assert_eq!(label("[None]"), "[None], Cannot be edited");
    assert_eq!(label("[Paper]"), "[Paper]");
    let cyan = all.iter().find(|s| matches!(&s.value, SwatchValue::Color { .. }) && !s.locked).unwrap();
    let spot = Swatch {
        name: "Pantone".into(),
        value: SwatchValue::Color { color: Color::Rgb { r: 1.0, g: 0.0, b: 0.0 }, color_type: ColorType::Spot },
        locked: false,
        ..cyan.clone()
    };
    assert_eq!(row_label("it", &spot.name, row_marks(&all, &spot)), "Pantone, Tinta piatta, RGB");
}

/// The Swatches panel's right-hand columns, as InDesign's: [None], [Registration] and [Black]
/// can't be edited, [Paper] can; colours show their type and mode.
#[test]
fn swatch_rows_mark_type_mode_and_whether_they_can_be_edited() {
    let all = default_swatches();
    let marks = |name: &str| row_marks(&all, all.iter().find(|s| s.name == name).unwrap());
    assert_eq!(marks("[None]"), RowMarks { not_editable: true, kind: None, mode: Some(RowMode::None), overprints: false });
    assert_eq!(marks("[Registration]"), RowMarks { not_editable: true, kind: None, mode: Some(RowMode::Registration), overprints: false });
    assert_eq!(marks("[Paper]"), RowMarks { not_editable: false, kind: None, mode: None, overprints: false });
    assert_eq!(marks("[Black]"), RowMarks { not_editable: true, kind: Some(ColorType::Process), mode: Some(RowMode::Cmyk), overprints: false });
    let cyan = all.iter().find(|s| matches!(&s.value, SwatchValue::Color { .. }) && !s.locked).unwrap();
    assert_eq!(row_marks(&all, cyan), RowMarks { not_editable: false, kind: Some(ColorType::Process), mode: Some(RowMode::Cmyk), overprints: false });
    let spot = Swatch {
        name: "PANTONE".into(),
        value: SwatchValue::Color { color: Color::Rgb { r: 1.0, g: 0.0, b: 0.0 }, color_type: ColorType::Spot },
        locked: false,
        ..cyan.clone()
    };
    assert_eq!(row_marks(&all, &spot), RowMarks { not_editable: false, kind: Some(ColorType::Spot), mode: Some(RowMode::Rgb), overprints: false });
    // A locked Paper swatch under another name (a document from elsewhere) is still editable.
    let paper = all.iter().find(|s| s.name == designcraft_color::swatch::PAPER).unwrap();
    let renamed = designcraft_color::swatch::Swatch { name: "Papier".into(), ..paper.clone() };
    assert!(!row_marks(&all, &renamed).not_editable);
}
