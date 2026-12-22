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

/// A reader that knows only this: a level gives a colour, a tint, both or neither, -1 is the tint above it,
/// and a percentage has no place beside a `Tint`.
struct Reader(Vec<El>);

impl Reader {
    fn named(&self, element: &str, name: &str) -> &El {
        self.0.iter().find(|e| e.name == element && e.get("Name") == Some(name)).unwrap_or_else(|| panic!("no {element} {name}"))
    }

    fn by_self(&self, id: &str) -> &El {
        self.0.iter().find(|e| e.get("Self") == Some(id)).unwrap_or_else(|| panic!("no element {id}"))
    }

    /// Style `id` and the styles it is based on, nearest first.
    fn style_chain(&self, id: &str) -> Vec<&El> {
        let style = self.by_self(id);
        let mut chain = vec![style];
        if let Some(base) = style.prop("BasedOn") {
            // A built-in base is named without its element.
            let built_in = format!("{}/{base}", style.name);
            chain.extend(self.style_chain(if base.starts_with("$ID/") { &built_in } else { &base }));
        }
        chain
    }

    /// The name of the colour printed and how much of it, with `levels` nearest first.
    fn paint(&self, levels: &[&El], what: &str) -> (String, f64) {
        let color = levels.iter().find_map(|e| e.get(&format!("{what}Color"))).unwrap();
        // -1 takes the tint of the level above.
        let tint = levels.iter().filter_map(|e| e.num(&format!("{what}Tint"))).find(|t| *t != -1.0);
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

/// A colour and a tint that a level sets, each or neither.
type Pair = (Option<&'static str>, Option<f32>);

const SHARE: f64 = 0.2;

/// A document with the plain colour Red and the tint swatch "Black 20%".
fn red_and_tint() -> Document {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.push(tint("Black 20%", "[Black]", SHARE as f32));
    d.swatches.push(Swatch::color("Red", Color::cmyk(0.0, 1.0, 1.0, 0.0)));
    d
}

/// Every way a level can set a colour and a tint, with `partial` as its tint below 100 %.
fn pairs(partial: f32) -> Vec<Pair> {
    let tints = [None, Some(partial), Some(1.0)];
    [None, Some("Red"), Some("Black 20%")].into_iter().flat_map(|c| tints.map(|t| (c, t))).collect()
}

/// What `levels`, nearest first, print over black text: colour and tint inherit apart.
fn printed(levels: &[Pair]) -> (&'static str, f64) {
    let strength = f64::from(levels.iter().find_map(|l| l.1).unwrap_or(1.0));
    match levels.iter().find_map(|l| l.0) {
        Some("Red") => ("Red", strength),
        Some(_) => ("[Black]", SHARE * strength),
        None => ("[Black]", strength),
    }
}

fn fill(pair: Pair) -> CharAttrs {
    CharAttrs { fill: pair.0.map(Into::into), fill_tint: pair.1, ..Default::default() }
}

fn add_para_style(d: &mut Document, name: String, based_on: String, para: designcraft_doc::ParaAttrs, chars: CharAttrs) {
    let style = ParagraphStyle { name, based_on: Some(based_on), next_style: None, para, chars, shortcut: String::new() };
    d.styles_mut().paragraph.push(style);
}

fn add_char_style(d: &mut Document, name: String, chars: CharAttrs) {
    d.styles_mut().character.push(CharacterStyle { name, based_on: None, chars, shortcut: String::new() });
}

/// A story with one paragraph per `(paragraph style, character style, overrides)`; paragraph `n` reads "n".
fn add_paragraphs(d: &mut Document, paragraphs: &[(String, String, CharAttrs)]) -> designcraft_doc::StoryId {
    let text = (0..paragraphs.len()).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
    let layer = d.default_layer();
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, WIDTH, WIDTH), layer, &text, ParaFormat::default()).unwrap();
    let story = d.story_mut(sid).unwrap();
    let mut at = 0;
    for (n, (para, chars, over)) in paragraphs.iter().enumerate() {
        story.paras[n].style.clone_from(para);
        let end = at + n.to_string().len();
        story.format_chars(at..end, |f| *f = CharFormat { style: chars.clone(), over: over.clone() });
        at = end + 1;
    }
    sid
}

/// Three levels of paragraph styles, and a run over a character style over a paragraph style: whatever each level
/// sets, both readers print what the document has.
#[test]
fn three_levels_of_text_colour_print_the_resolved_strength() {
    let mut d = red_and_tint();
    let levels = [pairs(0.5), pairs(0.4), pairs(0.8)];
    let (mut paragraphs, mut expected) = (Vec::new(), Vec::new());
    for (j, char_pair) in levels[1].iter().enumerate() {
        add_char_style(&mut d, format!("chars {j}"), fill(*char_pair));
    }
    for (i, first) in levels[0].iter().enumerate() {
        add_para_style(&mut d, format!("a{i}"), NO_PARA_STYLE.into(), Default::default(), fill(*first));
        for (j, second) in levels[1].iter().enumerate() {
            add_para_style(&mut d, format!("a{i} b{j}"), format!("a{i}"), Default::default(), fill(*second));
            for (k, third) in levels[2].iter().enumerate() {
                let name = format!("a{i} b{j} c{k}");
                add_para_style(&mut d, name.clone(), format!("a{i} b{j}"), Default::default(), fill(*third));
                paragraphs.push((name, String::new(), CharAttrs::default()));
                paragraphs.push((format!("a{i}"), format!("chars {j}"), fill(*third)));
                expected.extend([[*third, *second, *first]; 2]);
            }
        }
    }
    let sid = add_paragraphs(&mut d, &paragraphs);
    let bytes = export_idml(&d);
    let reader = Reader(elements(&bytes));
    let back = import_idml(&bytes).unwrap();
    let (before, after) = (d.story(sid).unwrap(), back.stories.values().next().unwrap());
    let ranges: Vec<&El> = reader.0.iter().filter(|e| e.name == "ParagraphStyleRange").collect();
    assert_eq!(ranges.len(), paragraphs.len());
    let mut at = 0;
    for (n, (range, levels)) in ranges.iter().zip(&expected).enumerate() {
        let case = format!("{:?}: {levels:?}", paragraphs[n]);
        let run = range.find("CharacterStyleRange").unwrap();
        let mut chain = vec![run];
        chain.extend(reader.style_chain(run.get("AppliedCharacterStyle").unwrap()));
        chain.push(range);
        chain.extend(reader.style_chain(range.get("AppliedParagraphStyle").unwrap()));
        let (base, strength) = printed(levels);
        assert_paint(&reader.paint(&chain, "Fill"), base, strength, &case);
        assert_same_color(text_color(&d, before, n, at), text_color(&back, after, n, at), &case);
        at += n.to_string().len() + 1;
    }
}

/// An item over two levels of object styles, for its fill, stroke and gap. [None] at 100 % is what the built-in
/// frame styles set.
#[test]
fn an_item_over_two_object_styles_prints_its_own_strength() {
    let mut d = red_and_tint();
    let paints = |partial: f32| ["Red", "Black 20%"].into_iter().flat_map(move |c| [(c, partial), (c, 1.0)]);
    let in_styles =
        |partial: f32| -> Vec<Option<(&'static str, f32)>> { [None, Some(("[None]", 1.0))].into_iter().chain(paints(partial).map(Some)).collect() };
    let style = |name: String, based_on: Option<String>, paint: Option<(&str, f32)>| designcraft_doc::ObjectStyle {
        name,
        based_on,
        fill: paint.map(|(c, tint)| Fill { tint, ..Fill::swatch(c) }),
        stroke: paint.map(|(c, tint)| Stroke { swatch: c.into(), tint, gap_swatch: c.into(), gap_tint: tint, ..Stroke::default() }),
        ..Default::default()
    };
    let layer = d.default_layer();
    let mut cases = Vec::new();
    for (i, first) in in_styles(0.5).into_iter().enumerate() {
        d.styles_mut().object.push(style(format!("o{i}"), None, first));
        for (j, second) in in_styles(0.4).into_iter().enumerate() {
            d.styles_mut().object.push(style(format!("o{i} p{j}"), Some(format!("o{i}")), second));
            for (color, tint) in paints(0.8) {
                let id = ItemId(d.alloc());
                let mut rect = Item::new(id, layer, Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, WIDTH, WIDTH)));
                rect.name = format!("rect {}", cases.len());
                rect.object_style = format!("o{i} p{j}");
                rect.fill = Fill { tint, ..Fill::swatch(color) };
                rect.stroke = Stroke { swatch: color.into(), tint, gap_swatch: color.into(), gap_tint: tint, ..Stroke::default() };
                d.insert_item(SpreadRef::Doc(0), rect, None).unwrap();
                cases.push((id, (color, tint), format!("{color} at {tint} over {second:?} over {first:?}")));
            }
        }
    }
    let bytes = export_idml(&d);
    let reader = Reader(elements(&bytes));
    let back = import_idml(&bytes).unwrap();
    let items: HashMap<&str, &Item> = back.spreads[0].items.iter().map(|i| (i.name.as_str(), &**i)).collect();
    for (n, (id, (color, tint), case)) in cases.iter().enumerate() {
        let name = format!("rect {n}");
        let rect = reader.named("Rectangle", &name);
        let mut chain = vec![rect];
        chain.extend(reader.style_chain(rect.get("AppliedObjectStyle").unwrap()));
        let (base, strength) = if *color == "Red" { ("Red", f64::from(*tint)) } else { ("[Black]", SHARE * f64::from(*tint)) };
        for what in ["Fill", "Stroke", "Gap"] {
            assert_paint(&reader.paint(&chain, what), base, strength, &format!("{what}: {case}"));
        }
        let paints = |d: &Document, i: &Item| {
            [(&i.fill.swatch, i.fill.tint), (&i.stroke.swatch, i.stroke.tint), (&i.stroke.gap_swatch, i.stroke.gap_tint)]
                .map(|(swatch, tint)| d.resolve_color(swatch, tint))
        };
        for (before, after) in paints(&d, d.item(*id).unwrap()).into_iter().zip(paints(&back, items[name.as_str()])) {
            assert_same_color(before, after, case);
        }
    }
}

/// Kenten and ruby in the text's colour or their own, with a tint of their own or the automatic one, over text
/// whose tint swatch may be written as its base colour.
#[test]
fn kenten_and_ruby_keep_their_strength_over_tinted_text() {
    let mut d = red_and_tint();
    let marks = |partial: f32| -> Vec<(Option<&'static str>, Option<Option<f32>>)> {
        let tints = [None, Some(None), Some(Some(partial))];
        [None, Some(""), Some("Red"), Some("Black 20%")].into_iter().flat_map(|c| tints.map(|t| (c, t))).collect()
    };
    let attrs = |text: Pair, (color, tint): (Option<&'static str>, Option<Option<f32>>)| CharAttrs {
        kenten: Some(true),
        kenten_fill: color.map(Into::into),
        kenten_fill_tint: tint,
        ruby_fill: color.map(Into::into),
        ruby_fill_tint: tint,
        ..fill(text)
    };
    let mut paragraphs = Vec::new();
    for (t, text) in [(Some("Black 20%"), Some(0.5)), (Some("Red"), Some(0.5))].into_iter().enumerate() {
        for (m, mark) in marks(0.6).into_iter().enumerate() {
            let name = format!("text {t} mark {m}");
            add_para_style(&mut d, name.clone(), NO_PARA_STYLE.into(), Default::default(), attrs(text, mark));
            for over in [(None, None), (Some("Red"), Some(1.0)), (Some("Black 20%"), Some(0.7))] {
                paragraphs.extend(marks(1.0).into_iter().map(|mark| (name.clone(), String::new(), attrs(over, mark))));
            }
        }
    }
    let sid = add_paragraphs(&mut d, &paragraphs);
    let back = import_idml(&export_idml(&d)).unwrap();
    // As crates/compose draws them (kenten.rs `mark_props`, ruby.rs `ruby_style`).
    let drawn = |d: &Document, s: &designcraft_doc::Story, para: usize, at: usize| {
        let c = d.styles.resolve_char(&d.styles.resolve_para(&s.paras[para]).1, s.char_format_at(at));
        let kenten = if c.kenten_fill.is_empty() { &c.fill } else { &c.kenten_fill };
        let ruby = if c.ruby_fill.is_empty() { (&c.fill, c.fill_tint) } else { (&c.ruby_fill, 1.0) };
        [d.resolve_color(kenten, c.kenten_fill_tint.unwrap_or(c.fill_tint)), d.resolve_color(ruby.0, c.ruby_fill_tint.unwrap_or(ruby.1))]
    };
    let (before, after) = (d.story(sid).unwrap(), back.stories.values().next().unwrap());
    let mut at = 0;
    for (n, (style, _, over)) in paragraphs.iter().enumerate() {
        for ((what, before), after) in ["kenten", "ruby"].into_iter().zip(drawn(&d, before, n, at)).zip(drawn(&back, after, n, at)) {
            let case = format!("{what}: {:?} {:?} {:?} over {style}", over.fill, over.kenten_fill, over.kenten_fill_tint);
            assert_same_color(before, after, &case);
        }
        at += n.to_string().len() + 1;
    }
}

/// The gap of a paragraph rule in Text Color takes the swatch of the paragraph's first character above, and of its
/// last one below, with its own tint.
#[test]
fn a_rules_gap_in_the_texts_colour_keeps_its_strength() {
    let mut d = red_and_tint();
    let rule = |gap_tint: f32| designcraft_doc::Rule { on: true, gap_color: designcraft_doc::TEXT_COLOR.into(), gap_tint, ..Default::default() };
    let para = designcraft_doc::ParaAttrs { rule_above: Some(rule(0.5)), rule_below: Some(rule(1.0)), ..Default::default() };
    add_para_style(&mut d, "ruled".into(), NO_PARA_STYLE.into(), para, CharAttrs::default());
    let ends: Vec<(Pair, Pair)> = pairs(0.4).into_iter().flat_map(|a| pairs(0.8).into_iter().map(move |b| (a, b))).collect();
    let text = vec!["ab"; ends.len()].join("\n");
    let layer = d.default_layer();
    let frame = Rect::new(0.0, 0.0, WIDTH, WIDTH);
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, layer, &text, ParaFormat { style: "ruled".into(), ..Default::default() }).unwrap();
    let story = d.story_mut(sid).unwrap();
    for (n, (first, last)) in ends.iter().enumerate() {
        story.format_chars(n * 3..n * 3 + 1, |f| f.over = fill(*first));
        story.format_chars(n * 3 + 1..n * 3 + 2, |f| f.over = fill(*last));
    }
    let back = import_idml(&export_idml(&d)).unwrap();
    let gaps = |d: &Document, s: &designcraft_doc::Story, n: usize| {
        let (para, base) = d.styles.resolve_para(&s.paras[n]);
        [(&para.rule_above, n * 3), (&para.rule_below, n * 3 + 1)].map(|(rule, at)| {
            let text = d.styles.resolve_char(&base, s.char_format_at(at)).fill;
            d.resolve_color(if rule.gap_color == designcraft_doc::TEXT_COLOR { &text } else { &rule.gap_color }, rule.gap_tint)
        })
    };
    let (before, after) = (d.story(sid).unwrap(), back.stories.values().next().unwrap());
    for (n, case) in ends.iter().enumerate() {
        for (before, after) in gaps(&d, before, n).into_iter().zip(gaps(&back, after, n)) {
            assert_same_color(before, after, &format!("{case:?}"));
        }
    }
}

/// The cell names no style of its own, but the one its table style gives its region applies in another reader.
#[test]
fn a_cell_prints_its_own_strength_under_its_regions_style() {
    let mut d = red_and_tint();
    d.styles_mut().cell.push(designcraft_doc::CellStyle {
        name: "Pale".into(),
        fill: Some("Red".into()),
        fill_tint: Some(0.5),
        ..Default::default()
    });
    d.styles_mut().table.push(designcraft_doc::TableStyle { name: "Pale table".into(), body: Some("Pale".into()), ..Default::default() });
    let layer = d.default_layer();
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, WIDTH, WIDTH), layer, "", ParaFormat::default()).unwrap();
    let mut table = Table::new(d.alloc(), 1, 1, 0, 0, WIDTH);
    table.style = "Pale table".into();
    table.cell_mut(0, 0).unwrap().fill = "Black 20%".into();
    d.story_mut(sid).unwrap().insert_table(0, table);
    let reader = Reader(elements(&export_idml(&d)));
    let cell = reader.0.iter().find(|e| e.name == "Cell").unwrap();
    assert_paint(&reader.paint(&[cell, reader.named("CellStyle", "Pale")], "Fill"), "[Black]", SHARE, "cell");
}

/// A run that sets only a tint swatch still follows its style's tint after a round trip.
#[test]
fn a_colour_set_without_a_tint_comes_back_without_one() {
    let mut d = red_and_tint();
    add_paragraphs(&mut d, &[(NO_PARA_STYLE.into(), String::new(), fill((Some("Black 20%"), None)))]);
    let back = import_idml(&export_idml(&d)).unwrap();
    let over = &back.stories.values().next().unwrap().char_format_at(0).over;
    assert_eq!((over.fill.as_deref(), over.fill_tint), (Some("Black 20%"), None));
}
