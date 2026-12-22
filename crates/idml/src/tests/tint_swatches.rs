//! Tint swatches beside tint attributes (#3244): the strength another reader draws is the one drawn here.

use std::collections::HashMap;

use designcraft_color::ColorType;
use designcraft_doc::{CellStroke, CharFormat, CharacterStyle, Item, ItemId, NO_PARA_STYLE, ParagraphStyle, Stroke, Table};

use super::*;
use crate::xml::El;

const WIDTH: f64 = 100.0;

/// Every element of the package, in part order.
fn elements(bytes: &[u8]) -> Vec<El> {
    use std::io::Read;
    fn walk(el: &El, out: &mut Vec<El>) {
        out.push(el.clone());
        el.elements().for_each(|e| walk(e, out));
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        if !file.name().unwrap().ends_with(".xml") {
            continue;
        }
        let mut text = Vec::new();
        file.read_to_end(&mut text).unwrap();
        walk(&crate::xml::parse(&text).unwrap(), &mut out);
    }
    out
}

/// A reader that knows only this: a level gives a colour, a tint, both or neither, -1 is no tint,
/// and a percentage has no place beside a `Tint`.
struct Reader(Vec<El>);

impl Reader {
    fn named(&self, element: &str, name: &str) -> &El {
        self.0.iter().find(|e| e.name == element && e.get("Name") == Some(name)).unwrap_or_else(|| panic!("no {element} {name}"))
    }

    fn by_self(&self, id: &str) -> &El {
        self.0.iter().find(|e| e.get("Self") == Some(id)).unwrap_or_else(|| panic!("no element {id}"))
    }

    /// The name of the colour printed and how much of it, with `levels` nearest first.
    fn paint(&self, levels: &[&El], what: &str) -> (String, f64) {
        let color = levels.iter().find_map(|e| e.get(&format!("{what}Color"))).unwrap();
        let tint = levels.iter().find_map(|e| e.num(&format!("{what}Tint"))).filter(|t| *t != -1.0);
        let swatch = self.by_self(color);
        if swatch.name != "Tint" {
            return (swatch.get("Name").unwrap().to_string(), tint.unwrap_or(100.0) / 100.0);
        }
        assert_eq!(tint, None, "{what}: a percentage beside {color}");
        let base = self.by_self(swatch.get("BaseColor").unwrap());
        assert_eq!(base.name, "Color");
        (base.get("Name").unwrap().to_string(), swatch.num("TintValue").unwrap() / 100.0)
    }
}

fn tint(name: &str, base: &str, tint: f32) -> Swatch {
    Swatch { value: SwatchValue::Tint { base: base.into(), tint }, ..Swatch::color(name, Color::BLACK) }
}

fn assert_paint(got: &(String, f64), base: &str, strength: f64, at: &str) {
    // [Black] is named Black in IDML.
    let base = if base == "[Black]" { "Black" } else { base };
    assert_eq!(got.0, base, "{at}");
    assert!((got.1 - strength).abs() < 1e-6, "{at}: {} instead of {strength}", got.1);
}

fn assert_same_color(before: Option<Color>, after: Option<Color>, at: &str) {
    let parts = |c: Option<Color>| match c.unwrap_or_else(|| panic!("{at}: no colour")) {
        Color::Cmyk { c, m, y, k } => [c, m, y, k],
        Color::Rgb { r, g, b } => [r, g, b, -1.0],
        Color::Gray { k } => [k, -1.0, -1.0, -1.0],
        Color::Lab { l, a, b } => [l, a, b, -1.0],
    };
    let (before, after) = (parts(before), parts(after));
    assert!(before.iter().zip(after).all(|(a, b)| (a - b).abs() < 1e-5), "{at}: {before:?} came back as {after:?}");
}

struct Case {
    swatch: String,
    base: &'static str,
    strength: f64,
    own: f32,
    rect: ItemId,
    text: designcraft_doc::StoryId,
}

/// A frame, a run, a paragraph style and a cell in each combination of a tint swatch and a tint of the object's own.
fn tinted_objects() -> (Document, Vec<Case>) {
    let mut d = Document::new(&NewDocument::default());
    let (process, spot) = ("Sea 10% [web]", "Gold 100% [C] ü");
    d.swatches.push(Swatch::color(process, Color::cmyk(0.9, 0.3, 0.1, 0.0)));
    let gold = Color::cmyk(0.0, 0.3, 0.9, 0.1);
    d.swatches.push(Swatch { value: SwatchValue::Color { color: gold, color_type: ColorType::Spot }, ..Swatch::color(spot, gold) });
    let mut cases = Vec::new();
    for base in [process, spot, "[Black]"] {
        for (share, percent) in [(0.2_f32, 20), (0.55, 55)] {
            let swatch = format!("{base} {percent}%");
            d.swatches.push(tint(&swatch, base, share));
            for own in [1.0_f32, 0.5, 0.0] {
                let (rect, text) = add_objects(&mut d, &swatch, own, cases.len());
                cases.push(Case { swatch: swatch.clone(), base, strength: f64::from(share) * f64::from(own), own, rect, text });
            }
        }
    }
    (d, cases)
}

fn add_objects(d: &mut Document, swatch: &str, own: f32, n: usize) -> (ItemId, designcraft_doc::StoryId) {
    let layer = d.default_layer();
    let id = ItemId(d.alloc());
    let mut rect = Item::new(id, layer, Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, WIDTH, WIDTH)));
    rect.name = format!("rect {n}");
    rect.fill = Fill { tint: own, ..Fill::swatch(swatch) };
    rect.stroke = Stroke { swatch: swatch.into(), tint: own, ..Stroke::default() };
    d.insert_item(SpreadRef::Doc(0), rect, None).unwrap();

    let chars = CharAttrs { fill: Some(swatch.into()), fill_tint: Some(own), ..Default::default() };
    d.styles_mut().paragraph.push(ParagraphStyle {
        name: format!("style {n}"),
        based_on: Some(NO_PARA_STYLE.into()),
        next_style: None,
        para: Default::default(),
        chars: chars.clone(),
        shortcut: String::new(),
    });
    let text = format!("Range {n}\nStyle");
    let frame = Rect::new(0.0, 0.0, WIDTH, WIDTH);
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, layer, &text, ParaFormat::default()).unwrap();
    let mut table = Table::new(d.alloc(), 1, 1, 0, 0, WIDTH);
    let cell = table.cell_mut(0, 0).unwrap();
    (cell.fill, cell.fill_tint) = (swatch.into(), own);
    cell.strokes[0] = CellStroke { color: swatch.into(), tint: own, ..Default::default() };
    cell.stroke_defined[0] = true;
    let story = d.story_mut(sid).unwrap();
    story.format_chars(0..5, |f| f.over = chars.clone());
    story.paras[1].style = format!("style {n}");
    story.insert_table(text.len(), table);
    (id, sid)
}

/// The colour of the text at `at` in paragraph `para`.
fn text_color(d: &Document, s: &designcraft_doc::Story, para: usize, at: usize) -> Option<Color> {
    let base = d.styles.resolve_para(&s.paras[para]).1;
    let chars = d.styles.resolve_char(&base, s.char_format_at(at));
    d.resolve_color(&chars.fill, chars.fill_tint)
}

#[test]
fn a_tint_swatch_prints_at_its_own_strength_wherever_it_is_used() {
    let (d, cases) = tinted_objects();
    let bytes = export_idml(&d);
    let reader = Reader(elements(&bytes));
    for (n, case) in cases.iter().enumerate() {
        let at = format!("{} at {}", case.swatch, case.own);
        let rect = reader.named("Rectangle", &format!("rect {n}"));
        let story = reader.by_self(&crate::export::uid(case.text.0));
        let range = story.find("ParagraphStyleRange").and_then(|p| p.find("CharacterStyleRange")).unwrap();
        let style = reader.named("ParagraphStyle", &format!("style {n}"));
        let table = story.find_all("ParagraphStyleRange").flat_map(|p| p.find_all("CharacterStyleRange")).find_map(|r| r.find("Table"));
        let cell = table.and_then(|t| t.find("Cell")).unwrap();
        for (site, el, what) in [
            ("frame fill", rect, "Fill"),
            ("frame stroke", rect, "Stroke"),
            ("range", range, "Fill"),
            ("paragraph style", style, "Fill"),
            ("cell fill", cell, "Fill"),
            ("cell stroke", cell, "TopEdgeStroke"),
        ] {
            assert_paint(&reader.paint(&[el], what), case.base, case.strength, &format!("{site}: {at}"));
        }
    }

    let back = import_idml(&bytes).unwrap();
    let swatches = |d: &Document| d.swatches.iter().map(|s| (s.name.clone(), s.value.clone())).collect::<HashMap<_, _>>();
    assert_eq!(swatches(&back), swatches(&d));
    let items: HashMap<&str, &Item> = back.spreads[0].items.iter().map(|i| (i.name.as_str(), &**i)).collect();
    for (n, case) in cases.iter().enumerate() {
        let at = format!("{} at {}", case.swatch, case.own);
        let (before, after) = (d.item(case.rect).unwrap(), items[format!("rect {n}").as_str()]);
        assert_same_color(d.resolve_color(&before.fill.swatch, before.fill.tint), back.resolve_color(&after.fill.swatch, after.fill.tint), &at);
        let (stroke_before, stroke_after) = (&before.stroke, &after.stroke);
        let after_color = back.resolve_color(&stroke_after.swatch, stroke_after.tint);
        assert_same_color(d.resolve_color(&stroke_before.swatch, stroke_before.tint), after_color, &at);
        if case.own == 1.0 {
            assert_eq!(after.fill.swatch, case.swatch, "a swatch used at its own strength stays applied");
        }
        let before = d.story(case.text).unwrap();
        let after = back.stories.values().find(|s| s.text.starts_with(&format!("Range {n}\n"))).unwrap();
        let second = before.text.find("Style").unwrap();
        assert_same_color(text_color(&d, before, 0, 0), text_color(&back, after, 0, 0), &at);
        assert_same_color(text_color(&d, before, 1, second), text_color(&back, after, 1, second), &at);
        let cell = |s: &designcraft_doc::Story| s.tables.values().next().unwrap().cell(0, 0).unwrap().clone();
        let (before, after) = (cell(before), cell(after));
        assert_same_color(d.resolve_color(&before.fill, before.fill_tint), back.resolve_color(&after.fill, after.fill_tint), &at);
        let (before, after) = (&before.strokes[0], &after.strokes[0]);
        assert_same_color(d.resolve_color(&before.color, before.tint), back.resolve_color(&after.color, after.tint), &at);
    }
}

/// Colour and tint inherit apart: a range that sets either over a style's pair prints what it prints here.
#[test]
fn a_range_over_a_style_prints_the_resolved_strength() {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.push(tint("Black 20%", "[Black]", 0.2));
    let share = |swatch: &str| if swatch == "Black 20%" { 0.2 } else { 1.0 };
    let pairs: Vec<(Option<&str>, Option<f32>)> =
        [None, Some("[Black]"), Some("Black 20%")].into_iter().flat_map(|c| [None, Some(0.5), Some(1.0)].map(|t| (c, t))).collect();
    let attrs = |(color, tint): (Option<&str>, Option<f32>)| CharAttrs { fill: color.map(Into::into), fill_tint: tint, ..Default::default() };
    for (i, pair) in pairs.iter().enumerate() {
        d.styles_mut().character.push(CharacterStyle { name: format!("chars {i}"), based_on: None, chars: attrs(*pair), shortcut: String::new() });
    }
    let own = |pair: &(Option<&str>, Option<f32>)| pair.0.is_some() || pair.1.is_some();
    // One paragraph per combination, each its style's number, then the range's.
    let combinations: Vec<(usize, usize)> =
        (0..pairs.len()).flat_map(|s| (0..pairs.len()).map(move |r| (s, r))).filter(|(_, r)| own(&pairs[*r])).collect();
    let text = combinations.iter().map(|(s, r)| format!("{s}{r}")).collect::<Vec<_>>().join("\n");
    let layer = d.default_layer();
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, WIDTH, WIDTH), layer, &text, ParaFormat::default()).unwrap();
    for (i, (s, r)) in combinations.iter().enumerate() {
        let format = CharFormat { style: format!("chars {s}"), over: attrs(pairs[*r]) };
        d.story_mut(sid).unwrap().format_chars(i * 3..i * 3 + 2, |f| *f = format.clone());
    }
    let bytes = export_idml(&d);
    let reader = Reader(elements(&bytes));
    let root = reader.named("ParagraphStyle", "$ID/[No paragraph style]");
    let back = import_idml(&bytes).unwrap();
    let after = back.stories.values().next().unwrap();
    for (i, (s, r)) in combinations.iter().enumerate() {
        let (style, range) = (pairs[*s], pairs[*r]);
        let at = format!("{range:?} over {style:?}");
        let content = format!("{s}{r}");
        let has_text = |e: &El| e.find("Content").is_some_and(|c| c.text_content() == content);
        let el = reader.0.iter().find(|e| e.name == "CharacterStyleRange" && has_text(e)).unwrap();
        let levels = [el, reader.named("CharacterStyle", &format!("chars {s}")), root];
        let swatch = range.0.or(style.0).unwrap_or("[Black]");
        let strength = share(swatch) * f64::from(range.1.or(style.1).unwrap_or(1.0));
        // A range that sets a `Tint` and no tint leaves the root style's 100 in force, which the
        // reader refuses: its colour is checked on import only.
        if range.1.is_some() || strength < share(swatch) {
            assert_paint(&reader.paint(&levels, "Fill"), "[Black]", strength, &at);
        }
        assert_same_color(text_color(&d, d.story(sid).unwrap(), i, i * 3), text_color(&back, after, i, i * 3), &at);
    }
}
