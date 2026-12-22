//! `idml::check` on our own packages, on damaged ones and on hostile ones.

use super::*;
use crate::check::check_within;

/// `bytes` with the XML of each part changed by `edit` (part name, text).
fn edited(bytes: &[u8], edit: impl Fn(&str, String) -> String) -> Vec<u8> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut parts = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        if name == "mimetype" {
            continue;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        parts.push((name.clone(), edit(&name, text)));
    }
    craft_idml::write_package(&parts).unwrap()
}

fn kinds(bytes: &[u8]) -> Vec<ProblemKind> {
    check(bytes).problems.iter().map(|p| p.kind).collect()
}

/// The fixture with `inner` among its graphic resources.
fn with_graphic(inner: &str) -> Vec<u8> {
    edited(
        &fixture(),
        |name, text| if name.ends_with("Graphic.xml") { text.replace("</idPkg:Graphic>", &format!("{inner}</idPkg:Graphic>")) } else { text },
    )
}

/// Names that need escapes in an id: in a style group, with a colon, with a percent sign.
#[test]
fn what_the_writer_exports_has_no_problems() {
    let mut d = small_doc();
    let styles = std::sync::Arc::make_mut(&mut d.styles);
    for name in ["Chapter/Lead 50%", "Ratio 1:2", "100%"] {
        let mut style = styles.paragraph[0].clone();
        style.name = name.into();
        style.based_on = None;
        styles.paragraph.push(style);
    }
    let dashes = designcraft_doc::StrokeType::Dashed { pattern: vec![3.0, 2.0] };
    d.stroke_styles.push(designcraft_doc::StrokeStyleDef { name: "Half 50%: fine".into(), kind: dashes });
    let story = *d.stories.keys().next().unwrap();
    d.story_mut(story).unwrap().paras[0].style = "Chapter/Lead 50%".into();
    let item = d.spreads[1].items.iter().find(|i| i.shape == Shape::Oval).unwrap().id;
    let stroke = designcraft_doc::StrokeType::Style { name: "Half 50%: fine".into() };
    d.item_mut(item).unwrap().stroke = designcraft_doc::Stroke { swatch: "Brand".into(), weight: 2.0, kind: stroke.clone(), ..Default::default() };

    let bytes = export_idml(&d);
    let checked = check(&bytes);
    assert!(checked.problems.is_empty(), "{:?}", checked.problems);
    assert!(checked.parts > d.spreads.len());
    // The escaped stroke style still names the same style when it is read back.
    let back = import_idml(&bytes).unwrap();
    assert!(back.spreads[1].items.iter().any(|i| i.stroke.kind == stroke));
}

/// Each kind of damage is reported once, as its own kind, in the part it is in.
#[test]
fn damage_is_reported_by_kind_and_place() {
    let swap = |part: &'static str, from: &'static str, to: &'static str| {
        edited(&fixture(), move |name, text| {
            if name != part {
                return text;
            }
            assert!(text.contains(from), "{part} has no {from}");
            text.replacen(from, to, 1)
        })
    };
    assert!(kinds(&fixture()).is_empty(), "{:?}", check(&fixture()).problems);
    let (spread, story, styles, graphic, map) =
        ("Spreads/Spread_sp1.xml", "Stories/Story_s1.xml", "Resources/Styles.xml", "Resources/Graphic.xml", "designmap.xml");
    use ProblemKind as K;
    let cases = [
        (K::DanglingReference, spread, r#"FillColor="Tint/Brand 50%25""#, r#"FillColor="Tint/Gone""#),
        (K::EscapedId, spread, r#"FillColor="Tint/Brand 50%25""#, r#"FillColor="Tint/Brand 50%""#),
        (K::DanglingReference, spread, r#"NextTextFrame="t2""#, r#"NextTextFrame="t9""#),
        (K::OverrideWithoutCopy, spread, r#"<Page Self="p1""#, r#"<Page Self="p1" OverrideList="mr n mr u99""#),
        (K::DanglingReference, spread, r#"<Page Self="p1""#, r#"<Page Self="p1" OverrideList="u99 n""#),
        (K::DanglingReference, styles, "ParagraphStyle/$ID/NormalParagraphStyle</BasedOn>", "ParagraphStyle/Gone</BasedOn>"),
        (
            K::DanglingReference,
            story,
            "<Content>bold",
            r#"<Content>bold</Content><Br AppliedConditions="Condition/One two Condition/One two"/><Content>"#,
        ),
        (K::DuplicateId, spread, r#"Self="t2""#, r#"Self="p2""#),
        (K::Cycle, spread, r#"PreviousTextFrame="t1" NextTextFrame="n""#, r#"PreviousTextFrame="t1" NextTextFrame="t1""#),
        (K::IllegalCharacter, story, "bold", "bo\u{1}ld"),
        (K::BadValue, graphic, r#"ColorValue="255 0 0""#, r#"ColorValue="256 0 0""#),
        (K::BadValue, graphic, r#"TintValue="50""#, r#"TintValue="NaN""#),
        (K::UnreadablePart, story, "</Story>", "</Stories>"),
        (K::UnreadablePart, story, "bold", "bold&#1;"),
        (K::MixedVersions, story, r#"DOMVersion="16.0""#, r#"DOMVersion="8.0""#),
        (K::MissingPart, map, "MasterSpreads/MasterSpread_m1.xml", "MasterSpreads/MasterSpread_m2.xml"),
    ];
    for (i, (kind, part, from, to)) in cases.into_iter().enumerate() {
        let problems = check(&swap(part, from, to)).problems;
        assert!(
            problems.iter().any(|p| p.kind == kind && (p.part == part || kind == K::Cycle || kind == K::MissingPart)),
            "case {i} {kind:?}: {problems:?}"
        );
        // Renaming a frame's id also breaks what refers to it, and a part left out isn't listed.
        let expected = match (kind, i) {
            (K::DuplicateId | K::MissingPart, _) => 2,
            _ => 1,
        };
        assert_eq!(problems.len(), expected, "case {i} {kind:?}: {problems:?}");
    }
}

/// A `%` is right where two hexadecimal digits follow it, in either case, and nowhere else.
#[test]
fn escapes_in_ids() {
    let color = |id: &str| format!(r#"<Color Self="{id}" Space="CMYK" ColorValue="0 0 0 0"/>"#);
    for (id, wrong) in [
        ("Color/Group%3aName", false),
        ("Color/Group%3AName", false),
        ("Color/50%25", false),
        ("Color/50%2525", false),
        ("Color/50%", true),
        ("Color/50%2", true),
        ("Color/%zz", true),
        ("Color/%25%", true),
        ("Color/%é9", true),
    ] {
        assert_eq!(kinds(&with_graphic(&color(id))), if wrong { vec![ProblemKind::EscapedId] } else { vec![] }, "{id}");
    }
    // The same name in other escapes is not the same id.
    let gradient =
        |stop: &str| format!(r#"{}<Gradient Self="Gradient/x"><GradientStop Self="gx" StopColor="{stop}"/></Gradient>"#, color("Color/a%3ab"));
    for (stop, expected) in [
        ("Color/a%3ab", vec![]),
        ("Color/a%3Ab", vec![ProblemKind::EscapedId]),
        ("Color/a:b", vec![ProblemKind::EscapedId]),
        ("Color/a%253ab", vec![ProblemKind::DanglingReference]),
    ] {
        assert_eq!(kinds(&with_graphic(&gradient(stop))), expected, "{stop}");
    }
}

/// What other applications write as a matter of course is no problem: a tagged element in the
/// structure and around its text, and a condition's id escaped once more in a list.
#[test]
fn usual_forms_of_other_applications_pass() {
    let bytes = edited(&fixture(), |name, text| match name {
        "designmap.xml" => text.replace("<Layer ", r#"<XMLElement Self="di1" /><Condition Self="Condition/A%3ab" /><Layer "#),
        "Stories/Story_s1.xml" => text.replace(
            "<Content>bold</Content>",
            r#"<XMLElement Self="di1"><Content>bold</Content></XMLElement><Br AppliedConditions="Condition/A%253ab Condition/A%3ab" />"#,
        ),
        _ => text,
    });
    assert!(kinds(&bytes).is_empty(), "{:?}", check(&bytes).problems);
}

/// Files built to take the checker down get an answer: on a thread's default stack, with a bounded
/// list of problems.
#[test]
fn hostile_packages_get_an_answer() {
    let story = |inner: &str| {
        edited(&fixture(), |name, text| if name.starts_with("Stories/") { text.replace("</Story>", &format!("{inner}</Story>")) } else { text })
    };
    let ring: String = (0..5_000).map(|i| format!(r#"<TextFrame Self="r{i}" NextTextFrame="r{}"/>"#, (i + 1) % 5_000)).collect();
    let dangling: String = (0..5_000).map(|i| format!(r#"<Group Self="q{i}" ItemLayer="gone{i}"/>"#)).collect();
    let whole = fixture();
    let cases: Vec<(&str, Vec<u8>, ProblemKind)> = vec![
        ("empty", Vec::new(), ProblemKind::Package),
        ("no archive", b"PK\x03\x04 not really".to_vec(), ProblemKind::Package),
        ("cut off", whole[..whole.len() / 2].to_vec(), ProblemKind::Package),
        ("another archive", zip_files_plain(), ProblemKind::MissingPart),
        ("deep", story(&format!("{}{}", "<A>".repeat(10_000), "</A>".repeat(10_000))), ProblemKind::UnreadablePart),
        ("huge text", story(&format!("<Content>{}</Content>\u{1}", "x".repeat(4 << 20))), ProblemKind::IllegalCharacter),
        ("ring of frames", story(&ring), ProblemKind::Cycle),
        ("many problems", story(&dangling), ProblemKind::DanglingReference),
        ("entity", story("&unknown;"), ProblemKind::UnreadablePart),
    ];
    for (what, bytes, expected) in cases {
        let run = std::thread::Builder::new().stack_size(2 << 20).spawn(move || check(&bytes)).unwrap();
        let checked = run.join().unwrap_or_else(|_| panic!("{what}: panicked"));
        assert!(checked.problems.iter().any(|p| p.kind == expected), "{what}: {:?}", checked.problems.first());
        assert!(checked.problems.len() <= 200, "{what}");
        assert!(checked.problems.iter().all(|p| p.id.chars().count() < 100 && p.message.len() < 1_000), "{what}");
        assert_eq!(checked.more > 0, what == "many problems", "{what}: {} more", checked.more);
    }
    // Out of room for ids, the check says so and doesn't call the references it can't judge wrong.
    let checked = check_within(&whole, craft_idml::Limits::DEFAULT, 1_000);
    let found: Vec<_> = checked.problems.iter().map(|p| p.kind).collect();
    assert_eq!(found, [ProblemKind::UnreadablePart]);
}
