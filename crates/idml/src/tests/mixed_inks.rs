//! Mixed inks and mixed ink groups in IDML.

use designcraft_color::{ColorType, Gradient, GradientKind, GradientStop, GroupInk, InkPart, InkRef, MixedInk, ProcessInk};
use designcraft_doc::{Item, ItemId, Stroke};

use super::*;

fn spot(name: &str, color: Color) -> Swatch {
    Swatch { value: SwatchValue::Color { color, color_type: ColorType::Spot }, ..Swatch::color(name, color) }
}

/// What the document has of a swatch's inks that print.
fn printing(d: &Document, name: &str) -> Vec<InkPart> {
    let mix = d.swatch(name).and_then(|w| w.mixed.as_ref()).unwrap_or_else(|| panic!("no mixed ink {name}"));
    mix.parts.iter().filter(|p| p.included).cloned().collect()
}

/// IDML has no place for an ink that is off, which counts as a loss, or for a group's series. The rest comes back, and what came back
/// is then kept whole.
#[test]
fn mixed_inks_and_groups_round_trip_with_what_uses_them() {
    let mut d = Document::new(&NewDocument::default());
    // Characters that ids and lists escape.
    let (gold, foil, group) = ("Gold: 50% %20", "Foil", "Tints: 1 & 2");
    d.swatches.push(spot(gold, Color::cmyk(0.0, 0.3, 0.9, 0.1)));
    d.swatches.push(spot(foil, Color::cmyk(0.6, 0.0, 0.2, 0.0)));
    d.swatches.push(Swatch {
        mixed: Some(MixedInk::new(vec![InkPart::new(InkRef::Spot(foil.into()), 75.0), InkPart::new(InkRef::Process(ProcessInk::Magenta), 5.5)])),
        ..Swatch::color("Alone", Color::WHITE)
    });
    let ink = |ink, included, initial, repeat, increment| GroupInk { ink, included, initial, repeat, increment };
    let inks = vec![
        ink(InkRef::Process(ProcessInk::Cyan), false, 40.0, 0, 0.0),
        ink(InkRef::Process(ProcessInk::Black), true, 20.0, 1, 30.0),
        ink(InkRef::Spot(gold.into()), true, 10.0, 1, 15.0),
    ];
    let (names, _) = d.add_mixed_ink_group(group, inks, false).unwrap();
    // One child edited, and the group in an order of its own.
    let edited = d.swatches.iter_mut().find(|w| w.name == names[1]).and_then(|w| w.mixed.as_mut()).unwrap();
    edited.parts[2].percent = 33.3;
    d.mixed_ink_groups[0].children.rotate_left(1);
    let stops = [names[1].as_str(), "Alone"].into_iter().zip([0.0, 1.0]);
    let stops = stops.map(|(n, at)| GradientStop { swatch: Some(n.to_string()), ..GradientStop::new(at, Color::BLACK) }).collect();
    d.swatches.push(Swatch {
        value: SwatchValue::Gradient { gradient: Gradient { kind: GradientKind::Linear, stops } },
        ..Swatch::color("Glow", Color::BLACK)
    });
    d.refresh_gradient_stops();
    let id = ItemId(d.alloc());
    let mut rect = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 50.0, 50.0)));
    rect.fill = Fill { tint: 0.4, ..Fill::swatch(&names[1]) };
    rect.stroke = Stroke { swatch: "Alone".into(), ..Stroke::default() };
    d.insert_item(SpreadRef::Doc(0), rect, None).unwrap();

    assert_eq!(unwritten(&d).mixed_inks, 1);
    let (bytes, warnings) = export_idml_report(&d, &ExportOptions::default());
    assert_eq!(warnings.iter().filter(|w| w.contains("mixed ink")).count(), 1, "{warnings:?}");
    let graphic = zip_text(&bytes, "Resources/Graphic.xml");
    assert_eq!((graphic.matches("<MixedInkGroup ").count(), graphic.matches("<MixedInk ").count()), (1, names.len() + 1));

    let read = import_idml_report(&bytes, &|_| None).unwrap();
    assert!(!read.warnings.iter().any(|w| w.contains("mixed ink")), "{:?}", read.warnings);
    let back = read.document;
    for name in names.iter().map(String::as_str).chain(["Alone"]) {
        assert_eq!(printing(&back, name), printing(&d, name), "{name}");
        assert_eq!(back.swatch(name).unwrap().value, d.swatch(name).unwrap().value, "{name}");
    }
    assert_eq!(back.mixed_ink_groups.len(), 1);
    assert_eq!(back.mixed_ink_groups[0].name, group);
    assert_eq!(back.mixed_ink_children(group), d.mixed_ink_children(group));
    let group_inks: Vec<&InkRef> = back.mixed_ink_groups[0].inks.iter().map(|i| &i.ink).collect();
    assert_eq!(group_inks, [&InkRef::Process(ProcessInk::Black), &InkRef::Spot(gold.into())]);
    assert_eq!(back.mixed_ink_group_of("Alone"), None);

    let item = &back.spreads[0].items[0];
    assert_eq!((&item.fill.swatch, item.fill.tint, item.stroke.swatch.as_str()), (&names[1], 0.4, "Alone"));
    let SwatchValue::Gradient { gradient } = &back.swatch("Glow").unwrap().value else { panic!("gradient") };
    assert_eq!(gradient.stops.iter().map(|s| s.swatch.as_deref()).collect::<Vec<_>>(), [Some(names[1].as_str()), Some("Alone")]);

    assert_eq!(unwritten(&back).mixed_inks, 0);
    let again = import_idml(&export_idml(&back)).unwrap();
    assert_eq!(again.mixed_ink_groups, back.mixed_ink_groups);
}

/// The fixture with `swatches`, the inks they can name and a gradient on the mixed ink `MixedInk/Mix`.
fn with_swatches(swatches: &str) -> Imported {
    let spots: String = (1..=4)
        .map(|n| format!(r#"<Color Self="Color/Spot {n}" Model="Spot" Space="CMYK" ColorValue="0 {n}0 0 0" Name="Spot {n}"/>"#))
        .collect();
    let inks: String = ["Cyan", "Magenta", "Yellow", "Black"]
        .map(|p| format!(r#"<Ink Self="Ink/$ID/Process {p}" Name="$ID/Process {p}"/>"#))
        .into_iter()
        .chain(["Brand", "Spot 1", "Spot 2", "Spot 3", "Spot 4"].map(|s| format!(r#"<Ink Self="Ink/{s}" Name="{s}"/>"#)))
        .collect();
    let gradient = r#"<Gradient Self="Gradient/On" Type="Linear" Name="On">
        <GradientStop Self="on0" StopColor="MixedInk/Mix" Location="0"/><GradientStop Self="on1" StopColor="Color/Paper" Location="100"/></Gradient>"#;
    let graphic = GRAPHIC.replace("</idPkg:Graphic>", &format!("{spots}{inks}{swatches}{gradient}</idPkg:Graphic>"));
    let package = zip_files(&[
        ("designmap.xml", DESIGNMAP),
        ("Resources/Graphic.xml", &graphic),
        ("Resources/Styles.xml", STYLES),
        ("Resources/Preferences.xml", PREFS),
        ("MasterSpreads/MasterSpread_m1.xml", MASTER),
        ("Spreads/Spread_sp1.xml", SPREAD),
        ("Stories/Story_s1.xml", STORY),
    ]);
    import_idml_report(&package, &|_| None).unwrap()
}

fn mix(name: &str, inks: &str, percents: &str, base: &str) -> String {
    format!(
        r#"<MixedInk Self="MixedInk/{name}" Model="Mixedinkmodel" Space="MixedInk" InkList="{inks}" InkPercentages="{percents}" BaseColor="{base}" Name="{name}" Visible="true"/>"#
    )
}

fn group(name: &str, inks: &str) -> String {
    format!(r#"<MixedInkGroup Self="MixedInkGroup/{name}" Model="Mixedinkmodel" InkList="{inks}" Name="{name}" Visible="true"/>"#)
}

fn mixed_ink_warnings(read: &Imported) -> usize {
    read.warnings.iter().filter(|w| w.contains("mixed ink")).count()
}

/// A mixed ink that doesn't hold up comes in as a process colour that keeps its name and its uses.
#[test]
fn malformed_mixed_inks_come_in_as_process_colours_with_one_warning() {
    const TWO: &str = "Ink/$ID/Process%20Black Ink/Spot%201";
    let nine = "Ink/$ID/Process%20Cyan Ink/$ID/Process%20Magenta Ink/$ID/Process%20Yellow Ink/$ID/Process%20Black Ink/Brand Ink/Spot%201 Ink/Spot%202 Ink/Spot%203 Ink/Spot%204";
    let cases = [
        ("sound", TWO, "30.000000000000004 100", true),
        ("an unknown ink", "Ink/$ID/Process%20Black Ink/Nobody", "30 100", false),
        ("a huge percentage", TWO, "30 1e9", false),
        ("an infinite percentage", TWO, "30 1e999", false),
        ("a negative percentage", TWO, "-30 100", false),
        ("not a number", TWO, "NaN 100", false),
        ("no number", TWO, "thirty 100", false),
        ("nothing", "", "", false),
        ("fewer percentages", TWO, "30", false),
        ("more percentages", TWO, "30 100 20", false),
        ("one ink", "Ink/Brand", "30", false),
        ("an ink twice", "Ink/Brand Ink/Brand", "30 100", false),
        ("no spot ink", "Ink/$ID/Process%20Black Ink/$ID/Process%20Cyan", "30 100", false),
        ("too many inks", nine, "1 2 3 4 5 6 7 8 9", false),
    ];
    for (label, inks, percents, sound) in cases {
        let read = with_swatches(&mix("Mix", inks, percents, "n"));
        let swatch = read.document.swatch("Mix").unwrap_or_else(|| panic!("{label}: no swatch"));
        assert_eq!(swatch.mixed.is_some(), sound, "{label}");
        assert!(matches!(swatch.value, SwatchValue::Color { color_type: ColorType::Process, .. }), "{label}");
        assert_eq!(mixed_ink_warnings(&read), usize::from(!sound), "{label}: {:?}", read.warnings);
        let SwatchValue::Gradient { gradient } = &read.document.swatch("On").unwrap().value else { panic!("gradient") };
        assert_eq!(gradient.stops[0].swatch.as_deref(), Some("Mix"), "{label}");
    }

    // Many at once, a group nobody is in, and a group of no use with a swatch that is fine by itself.
    let mut swatches: String = (0..2000).map(|_| mix("Broken", TWO, "1e9 1", "n")).collect();
    swatches += &group("Empty", TWO);
    swatches += &group("Useless", "Ink/$ID/Process%20Black");
    swatches += &mix("Mix", TWO, "30 100", "MixedInkGroup/Useless");
    let read = with_swatches(&swatches);
    assert_eq!(mixed_ink_warnings(&read), 2, "one for the swatches, one for the groups: {:?}", read.warnings);
    assert!(read.document.mixed_ink_groups.is_empty());
    let left: Vec<&Swatch> = read.document.swatches.iter().filter(|w| w.mixed.is_some()).collect();
    assert_eq!(left.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Mix"]);
    assert_eq!(left[0].mixed.as_ref().unwrap().group, None);
}
