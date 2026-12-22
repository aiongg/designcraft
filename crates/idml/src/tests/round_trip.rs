//! `round_trip_diff` against generated documents. What it finds is checked by [`dump`], a second
//! and simpler account of the same properties: a flat list of lines, no matching, no tolerance, and
//! its own way through the styles ([`own`]).

use designcraft_doc::{AutoSize, CharFormat, ColumnsKind, Content, Item, ItemId, Leading, Story, StoryId, Table};
use designcraft_geom::corners::{CornerOptions, CornerShape};
use designcraft_geom::{Affine, Point};

use super::check::edited;
use super::*;

/// Numbers that look random and are the same on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Names that need escaping in ids, in style names or in XML.
const SWATCHES: &[&str] = &["Sea", "Moss 40%", "Dusk: late", "A/B & <C>", "[Black]", "[None]", "[Paper]"];
const PARA_STYLES: &[&str] = &["Body", "Heads/First", "Heads/50% off", "Note: small"];
const CHAR_STYLES: &[&str] = &["Loud", "Marks/Quiet 10%", "[None]"];
const WORDS: &[&str] = &["plain", "two  spaces", "tab\there", "é漢字", "a & b < c", "\"quoted\"", "x"];

fn generated(seed: u64) -> Document {
    let r = &mut Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut d = Document::new(&NewDocument {
        pages: 1 + r.below(4),
        width: 300.0 + r.below(5) as f64 * 50.5,
        height: 400.0 + r.below(5) as f64 * 50.0,
        facing_pages: r.one_in(2),
        columns: 1 + r.below(3) as u32,
        bleed: [r.below(3) as f64 * 3.0; 4],
        start_page: 1 + r.below(3) as u32,
        ..Default::default()
    });
    d.swatches.push(Swatch::color("Sea", Color::cmyk(0.8, 0.4, 0.0, 0.1)));
    d.swatches.push(Swatch { value: SwatchValue::Tint { base: "Sea".into(), tint: 0.4 }, ..Swatch::color("Moss 40%", Color::BLACK) });
    d.swatches.push(Swatch::color("Dusk: late", Color::rgb(0.2, 0.0, 0.6)));
    d.swatches.push(Swatch::color("A/B & <C>", Color::cmyk(0.0, 1.0, 0.5, 0.0)));
    let styles = std::sync::Arc::make_mut(&mut d.styles);
    for name in PARA_STYLES {
        let chars = CharAttrs {
            size: Some(8.0 + r.below(20) as f64 / 2.0),
            leading: (!r.one_in(3)).then(|| Leading::Points(12.0 + r.below(9) as f64)),
            fill: r.one_in(2).then(|| r.pick(&SWATCHES[..4]).to_string()),
            ..Default::default()
        };
        styles.paragraph.push(designcraft_doc::ParagraphStyle {
            name: (*name).into(),
            based_on: None,
            next_style: None,
            para: designcraft_doc::ParaAttrs { shading_on: r.one_in(3).then_some(true), ..Default::default() },
            chars,
            shortcut: String::new(),
        });
    }
    for name in &CHAR_STYLES[..2] {
        let chars = CharAttrs { font_style: Some("Bold".into()), size: r.one_in(2).then_some(17.5), ..Default::default() };
        styles.character.push(designcraft_doc::CharacterStyle { name: (*name).into(), based_on: None, chars, shortcut: String::new() });
    }
    for name in ["Print only", "EU"] {
        d.conditions.push(designcraft_doc::Condition { name: name.into(), color: [0; 3], visible: r.one_in(2) });
    }
    let over = designcraft_doc::Layer { id: designcraft_doc::LayerId(d.alloc()), name: "Over: 1".into(), ..d.layers[0].clone() };
    d.layers.push(over);
    for spread in 0..d.spreads.len() {
        for _ in 0..1 + r.below(4) {
            add_item(&mut d, SpreadRef::Doc(spread), r);
        }
    }
    if r.one_in(2) {
        add_item(&mut d, SpreadRef::Parent(0), r);
    }
    if r.one_in(2) {
        d.color_groups.push(designcraft_doc::ColorGroup { name: "Coast: 1".into(), swatches: vec!["Sea".into(), "Moss 40%".into()] });
    }
    // Links from an item to a page and to an address.
    let from = d.spreads[0].items.iter().next().unwrap().id;
    for dest in [designcraft_doc::HyperlinkDest::Page(0), designcraft_doc::HyperlinkDest::Url("https://example.com/a?b=50%25".into())] {
        if r.one_in(2) {
            let source = designcraft_doc::HyperlinkSource::Item { id: from };
            let id = d.alloc();
            d.hyperlinks.push(designcraft_doc::Hyperlink { id, name: format!("Link {id}"), source, dest, visible: true });
        }
    }
    d
}

fn add_item(d: &mut Document, on: SpreadRef, r: &mut Rng) {
    let pages = match on {
        SpreadRef::Doc(i) => &d.spreads[i].pages,
        SpreadRef::Parent(i) => &d.parents[i].pages,
    };
    let page = &pages[r.below(pages.len())];
    let (left, width) = (page.x, page.width);
    let x = left + 10.0 + r.below(8) as f64 * 5.5;
    let rect = Rect::new(x, 20.0 + r.below(20) as f64 * 10.0, x + 60.0 + r.below(10) as f64 * (width - 160.0) / 10.0, 330.0);
    let layer = d.default_layer();
    let id = match r.below(5) {
        0 | 1 => {
            let (id, story) = d.add_text_frame(on, rect, layer, "", ParaFormat::default()).unwrap();
            let table = d.alloc();
            write_text(d.story_mut(story).unwrap(), r, table);
            if r.one_in(4) {
                let below = Rect::new(rect.x0, 340.0, rect.x1, 380.0);
                let (next, _) = d.add_text_frame(on, below, layer, "", ParaFormat::default()).unwrap();
                d.thread(id, next).unwrap();
            }
            if let Content::Text(t) = &mut d.item_mut(id).unwrap().content {
                t.options.columns = 1 + r.below(3) as u32;
                t.options.gutter = 9.0 + r.below(4) as f64;
                t.options.columns_kind = if r.one_in(3) { ColumnsKind::FixedWidth } else { ColumnsKind::FixedNumber };
                t.options.column_width = 40.0;
                t.options.inset = [1.0, 2.5, 0.0, r.below(4) as f64];
                t.options.auto_size = if r.one_in(4) { AutoSize::HeightOnly } else { AutoSize::Off };
            }
            id
        }
        2 => {
            // Two items in a group that is itself turned.
            let members = (0..2).map(|i| {
                let id = ItemId(d.alloc());
                let mut it =
                    Item::new(id, layer, Shape::Oval, shapes::ellipse(Rect::new(rect.x0 + f64::from(i) * 20.0, rect.y0, rect.x0 + 50.0, rect.y1)));
                it.fill = Fill::swatch("Sea");
                std::sync::Arc::new(it)
            });
            let mut group = Item::new(ItemId(0), layer, Shape::Group, Default::default());
            group.content = Content::Group { items: members.collect() };
            group.id = ItemId(d.alloc());
            d.insert_item(on, group, None).unwrap()
        }
        shape => {
            let id = ItemId(d.alloc());
            let it = if shape == 3 {
                Item::new(id, layer, Shape::Rectangle, shapes::rectangle(rect))
            } else {
                Item::new(id, layer, Shape::Polygon, shapes::polygon(rect.center(), 40.0, 5, 0.0))
            };
            d.insert_item(on, it, None).unwrap()
        }
    };
    let over = d.layers[1].id;
    let it = d.item_mut(id).unwrap();
    if r.one_in(2) {
        it.name = r.pick(&["Logo", "Box: 1", "50%"]).into();
    }
    if r.one_in(3) {
        it.xf = Affine::rotate_about(f64::from(r.below(8) as u32) * 0.3, rect.center()) * it.xf;
    }
    if !r.one_in(3) {
        it.opacity = 0.25 * (1 + r.below(4)) as f32;
    }
    (it.hidden, it.locked, it.nonprinting) = (r.one_in(5), r.one_in(5), r.one_in(5));
    if it.shape != Shape::Group {
        if r.one_in(3) {
            it.layer = over;
        }
        it.fill = Fill { tint: 0.1 * (1 + r.below(10)) as f32, ..Fill::swatch(r.pick(SWATCHES)) };
        it.stroke = designcraft_doc::Stroke { swatch: r.pick(SWATCHES).into(), weight: 0.5 * (1 + r.below(6)) as f64, ..Default::default() };
        it.levels.fill.opacity = 0.2 * (1 + r.below(5)) as f32;
        it.levels.stroke.opacity = 0.5 * (1 + r.below(2)) as f32;
    }
    if it.shape == Shape::Rectangle && r.one_in(2) {
        it.corners = CornerOptions::uniform(CornerShape::Rounded, 4.0);
        if r.one_in(2) {
            it.corners.corners[2].shape = CornerShape::Bevel;
        }
    }
    if r.one_in(3) {
        it.alt_text = "A \"described\" item".into();
    }
}

/// Paragraphs of a few words, some formatted, with now and then a footnote or a table.
fn write_text(s: &mut Story, r: &mut Rng, table: u64) {
    for i in 0..1 + r.below(4) {
        if i > 0 {
            let end = s.len();
            s.insert(end, "\n");
        }
        for _ in 0..r.below(4) {
            let start = s.len();
            s.insert(start, r.pick(WORDS));
            let (style, size, fill) =
                (r.pick(CHAR_STYLES), r.one_in(3).then(|| 20.0 + r.below(5) as f64), r.one_in(3).then(|| r.pick(&SWATCHES[..4]).to_string()));
            let conditions = r.one_in(4).then(|| if r.one_in(2) { vec!["Print only".to_string(), "EU".into()] } else { vec!["Print only".into()] });
            let end = s.len();
            s.format_chars(start..end, |f| {
                let over = CharAttrs { size, fill: fill.clone(), conditions: conditions.clone(), ..Default::default() };
                *f = CharFormat { style: style.into(), over }
            });
        }
        let end = s.len();
        let style = r.pick(PARA_STYLES);
        let (align, indent) = (r.one_in(3).then_some(designcraft_doc::Align::Center), r.one_in(3).then(|| 6.0 * r.below(4) as f64));
        s.format_paras(end..end, |p| {
            p.style = style.into();
            (p.para.align, p.para.left_indent) = (align, indent);
        });
    }
    if r.one_in(3) {
        s.insert_note(0, "a note", ParaFormat::default());
    }
    if r.one_in(3) {
        let mut t = Table::new(table, 2, 2, 0, 0, 100.0);
        t.cell_mut(0, 0).unwrap().text.insert(0, r.pick(WORDS));
        t.cell_mut(1, 1).unwrap().fill = "Moss 40%".into();
        t.cell_mut(1, 1).unwrap().fill_tint = 0.5;
        if r.one_in(2) {
            t.merge(designcraft_doc::CellRange { r0: 0, c0: 0, r1: 0, c1: 1 }).unwrap();
        }
        let end = s.len();
        s.insert_table(end, t);
    }
}

/// A length to a tenth of a point. The generator's lengths are multiples of 0.025: the offset keeps
/// them off the places where rounding turns, so noise in the last digits doesn't show.
fn tenth(v: f64) -> String {
    format!("{:.1}", v + 0.013)
}

/// What the text of format `f` in paragraph `p` has for the attribute `get` reads, or `default`: set
/// on the text, in its character style and those that is based on, on the paragraph, or in its
/// style and those that is based on.
fn own<T: Clone>(d: &Document, p: &ParaFormat, f: &CharFormat, get: fn(&CharAttrs) -> &Option<T>, default: T) -> T {
    let mut sets = vec![f.over.clone()];
    let mut style = Some(f.style.clone());
    while let Some(s) = style.and_then(|name| d.styles.character.iter().find(|s| s.name == name)) {
        sets.push(s.chars.clone());
        style = s.based_on.clone();
    }
    sets.push(p.chars.clone());
    let mut style = Some(p.style.clone());
    while let Some(s) = style.and_then(|name| d.styles.paragraph.iter().find(|s| s.name == name)) {
        sets.push(s.chars.clone());
        style = s.based_on.clone();
    }
    sets.iter().find_map(|set| get(set).clone()).unwrap_or(default)
}

/// Every property the generator varies, as lines in document order.
fn dump(d: &Document) -> Vec<String> {
    fn items(out: &mut Vec<String>, d: &Document, list: &[&Item], outer: Affine) {
        for it in list {
            let xf = outer * it.xf;
            let points: Vec<String> =
                it.path.subpaths.iter().flat_map(|s| &s.anchors).map(|a| xf * a.p).map(|p: Point| format!("{},{}", tenth(p.x), tenth(p.y))).collect();
            let corner = it.corners.corners[0];
            let corner = if corner.is_none() { "square".into() } else { format!("{:?}{}", corner.shape, corner.size) };
            out.push(format!("item {:?} {:.2} {corner} {}", it.name, it.opacity, points.join(" ")));
            let layer = d.layers.iter().find(|l| l.id == it.layer).map(|l| &l.name);
            out.push(format!("  on {layer:?}, hidden {}, locked {}, nonprinting {}", it.hidden, it.locked, it.nonprinting));
            if it.shape != Shape::Group {
                let tint = |swatch: &str, tint: f32| if swatch == "[None]" { 1.0 } else { tint };
                let weight = if it.stroke.swatch == "[None]" { 0.0 } else { it.stroke.weight };
                out.push(format!("  fill {} {:.2} {:.2}", it.fill.swatch, tint(&it.fill.swatch, it.fill.tint), it.levels.fill.opacity));
                out.push(format!("  stroke {} {weight:.2} {:.2}", it.stroke.swatch, it.levels.stroke.opacity));
            }
            if let Content::Text(t) = &it.content {
                let o = &t.options;
                let width = if o.columns_kind == ColumnsKind::FixedNumber { 0.0 } else { o.column_width };
                out.push(format!("  columns {} {} {:?} {width} {:?} {:?}", o.columns, o.gutter, o.columns_kind, o.inset, o.auto_size));
                text(out, d, d.story(t.story).unwrap());
            }
            let children: Vec<&Item> = it.children().iter().map(|c| &**c).collect();
            items(out, d, &children, xf);
        }
    }
    fn text(out: &mut Vec<String>, d: &Document, s: &Story) {
        let ranges = s.para_ranges();
        for (i, range) in ranges.into_iter().enumerate() {
            let p = &s.paras[i];
            out.push(format!("  paragraph {} {:?} {}", p.style, p.para.align.unwrap_or_default(), p.para.left_indent.unwrap_or(0.0)));
            for (at, c) in s.text[range.clone()].char_indices() {
                let at = range.start + at;
                let f = s.runs().find(|(r, _)| r.contains(&at)).map(|(_, f)| f.clone()).unwrap_or_default();
                out.push(format!(
                    "    {c:?} {} {} {} {} {:?} {} {:?}",
                    f.style,
                    own(d, p, &f, |a| &a.font_family, "Source Serif 4".into()),
                    own(d, p, &f, |a| &a.font_style, "Regular".into()),
                    own(d, p, &f, |a| &a.size, 12.0),
                    own(d, p, &f, |a| &a.leading, Leading::Auto),
                    own(d, p, &f, |a| &a.fill, "[Black]".into()),
                    own(d, p, &f, |a| &a.conditions, Vec::new()),
                ));
            }
        }
        for t in s.tables.values() {
            // The generator merges only the first row: its second cell is covered then.
            let covered = |i: usize| i == 1 && t.cells[0].col_span > 1;
            for (_, c) in t.cells.iter().enumerate().filter(|(i, _)| !covered(*i)) {
                out.push(format!(
                    "  cell {} {:.2} {}x{}",
                    c.fill,
                    if c.fill == "[None]" { 1.0 } else { c.fill_tint },
                    c.row_span.max(1),
                    c.col_span.max(1)
                ));
                text(out, d, &c.text);
            }
        }
        for n in &s.notes {
            out.push("  footnote".into());
            text(out, d, &n.text);
        }
    }
    let mut out =
        vec![format!("{} pages, bleed {:?}, first number {:?}", d.page_count(), d.settings.bleed, d.sections.first().and_then(|s| s.start_number))];
    for s in &d.spreads {
        for p in &s.pages {
            out.push(format!("page {} {} {} {:?} {}", tenth(p.x), tenth(p.width), tenth(p.height), p.margins, p.columns.count));
        }
        items(&mut out, d, &s.items.iter().map(|i| &**i).collect::<Vec<_>>(), Affine::IDENTITY);
    }
    for s in &d.parents {
        out.push("parent".into());
        items(&mut out, d, &s.items.iter().map(|i| &**i).collect::<Vec<_>>(), Affine::IDENTITY);
    }
    for c in &d.conditions {
        out.push(format!("condition {} {}", c.name, c.visible));
    }
    out
}

/// `d` with its fills as IDML has room for them. A percentage beside a tint swatch would take the place of the swatch's own
/// tint in another reader, so a fill that weakens a tint swatch is written as the swatch's base colour at the strength both
/// tints make together: it prints the same and no longer follows the tint swatch.
fn with_weakened_tints_as_base_colours(d: &Document) -> Document {
    let mut out = d.clone();
    let flat = |swatch: &mut String, tint: &mut f32| {
        if let Some(SwatchValue::Tint { base, tint: own }) = d.swatch(swatch).map(|s| &s.value)
            && *tint < 1.0
        {
            (*swatch, *tint) = (base.clone(), own * *tint);
        }
    };
    out.update_items(|_| true, |it| flat(&mut it.fill.swatch, &mut it.fill.tint));
    for id in d.stories.keys() {
        for table in out.story_mut(*id).unwrap().tables.values_mut() {
            for cell in &mut std::sync::Arc::make_mut(table).cells {
                flat(&mut cell.fill, &mut cell.fill_tint);
            }
        }
    }
    out
}

/// A generated document is written without a problem and comes back equal, by both accounts, but for the fills that weaken a
/// tint swatch, which the comparison names.
#[test]
fn generated_documents_come_back_equal() {
    for seed in 0..80 {
        let d = generated(seed);
        let bytes = export_idml(&d);
        assert!(check(&bytes).problems.is_empty(), "seed {seed}: {:?}", check(&bytes).problems);
        let back = import_idml(&bytes).unwrap();
        let written = with_weakened_tints_as_base_colours(&d);
        let (before, after) = (dump(&written), dump(&back));
        if let Some((a, b)) = before.iter().zip(&after).find(|(a, b)| a != b) {
            panic!("seed {seed}: {a} came back as {b}");
        }
        assert_eq!(before.len(), after.len(), "seed {seed}");
        let found = round_trip_diff(&written, &back);
        assert!(found.is_empty(), "seed {seed}: {found:?}");
        assert_eq!(round_trip_diff(&d, &back), round_trip_diff(&d, &written), "seed {seed}: the weakened tint swatches are named");
    }
}

/// Written for any older version, a generated document is a package of that version (or of the later
/// one its text needs) that `idml::check` finds nothing wrong with, and opens with all its text.
#[test]
fn generated_documents_can_be_written_for_every_version() {
    use crate::version::ExportVersion;
    let texts = |d: &Document| d.stories.values().map(|s| s.text.clone()).collect::<Vec<_>>();
    let mut left_out = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let d = generated(seed);
        let write = |version| crate::export_idml_steps(&d, &ExportOptions { version, ..Default::default() }, &mut |_, _| true).unwrap();
        let current = write(ExportVersion::default());
        assert_eq!(current.bytes, export_idml(&d), "seed {seed}: the current version is written as ever");
        for &version in ExportVersion::ALL {
            let written = write(version);
            assert_eq!(written.version, version, "seed {seed}: nothing in these documents raises the version");
            let checked = check(&written.bytes);
            assert!(checked.problems.is_empty(), "seed {seed}, {version}: {:?}", checked.problems);
            let map = zip_text(&written.bytes, "designmap.xml");
            assert!(map.contains(&format!("DOMVersion=\"{version}\"")) && map.contains(&format!("product=\"{version}(1)\"")), "{version}: {map}");
            let back = import_idml(&written.bytes).unwrap();
            assert_eq!(texts(&back), texts(&d), "seed {seed}, {version}");
            assert_eq!(back.page_count(), d.page_count());
            assert!(written.warnings.starts_with(&current.warnings), "seed {seed}, {version}: {:?}", written.warnings);
            if version < ExportVersion::V8_0 {
                left_out.extend(written.warnings[current.warnings.len()..].iter().filter_map(|w| w.split(": left out").next()).map(str::to_owned));
            }
        }
    }
    for feature in ["options for each corner", "paragraph shading", "colour groups", "object export options, and the alternative text in them"] {
        assert!(left_out.iter().any(|w| w.ends_with(feature)), "{feature} is named: {left_out:?}");
    }
}

/// Styles the document names but lacks: the package has no reference to them, says so, and what
/// used them looks as before.
#[test]
fn missing_styles_are_written_as_no_style() {
    let mut d = small_doc();
    let story = *d.stories.keys().next().unwrap();
    let s = d.story_mut(story).unwrap();
    s.paras[0].style = "Lost: 1".into();
    s.format_chars(4..6, |f| f.style = "Lost 2".into());
    first_item(&mut d).object_style = "Lost 3".into();
    let mut based = d.styles.paragraph[0].clone();
    (based.name, based.based_on, based.next_style) = ("Orphan".into(), Some("Lost: 1".into()), Some("Lost/4: 50%".into()));
    std::sync::Arc::make_mut(&mut d.styles).paragraph.push(based);

    let (bytes, warnings) = crate::export_idml_report(&d, &ExportOptions::default());
    assert!(check(&bytes).problems.is_empty(), "{:?}", check(&bytes).problems);
    assert!(warnings.iter().any(|w| ["Lost: 1", "Lost 2", "Lost 3", "Lost/4: 50%"].iter().all(|name| w.contains(name))), "{warnings:?}");
    let back = import_idml(&bytes).unwrap();
    let found = round_trip_diff(&d, &back);
    assert!(!found.is_empty() && found.iter().all(|f| f.property.ends_with(" style") && f.before.starts_with("Lost")), "{found:?}");
    assert!(crate::export_idml_report(&back, &ExportOptions::default()).1.is_empty(), "the copy has none of them");
}

/// Text in something an older version lacks is kept by writing a later version, and the warning
/// says why.
#[test]
fn text_an_older_version_cannot_hold_raises_it() {
    use crate::version::ExportVersion;
    let mut d = small_doc();
    let story = *d.stories.keys().next().unwrap();
    d.story_mut(story).unwrap().format_chars(0..3, |f| f.over.change = Some(designcraft_doc::ChangeMark::Inserted));
    let opts = ExportOptions { version: ExportVersion::V6_0, ..Default::default() };
    let written = crate::export_idml_steps(&d, &opts, &mut |_, _| true).unwrap();
    assert!(written.version > ExportVersion::V6_0);
    assert!(written.warnings.iter().any(|w| w.contains("raised") && w.contains(written.version.as_str())), "{:?}", written.warnings);
    assert!(check(&written.bytes).problems.is_empty());
    let text = |d: &Document| d.stories.values().next().unwrap().text.clone();
    assert_eq!(text(&import_idml(&written.bytes).unwrap()), text(&d));
}

fn first_item(d: &mut Document) -> &mut Item {
    let id = d.spreads[0].items.iter().next().unwrap().id;
    d.item_mut(id).unwrap()
}

/// The first story that has text, for a change to it.
fn first_text(d: &Document) -> Option<StoryId> {
    d.stories.values().find(|s| s.text.starts_with(|c: char| c.is_ascii_alphabetic()) && !s.frames.is_empty()).map(|s| s.id)
}

/// One change to a document is found and named, whatever else the document holds, and nothing
/// unrelated is reported with it.
#[test]
fn one_change_is_found_and_named() {
    type Change = fn(&mut Document) -> bool;
    // What to change (false: not possible in this document) and what may be reported for it.
    let changes: &[(&str, Change, &[&str])] = &[
        (
            "moved",
            |d| {
                let it = first_item(d);
                it.xf = Affine::translate((0.0, 0.5)) * it.xf;
                true
            },
            &["y"],
        ),
        (
            "turned",
            |d| {
                let it = first_item(d);
                it.xf = Affine::rotate_about(0.01, it.bounds().center()) * it.xf;
                true
            },
            &["rotation", "x", "y", "width", "height"],
        ),
        (
            "faded",
            |d| {
                first_item(d).opacity = 0.03;
                true
            },
            &["opacity"],
        ),
        (
            "fill faded",
            |d| {
                let it = first_item(d);
                it.levels.fill.opacity = 0.03;
                it.shape != Shape::Group
            },
            &["fill opacity"],
        ),
        (
            "refilled",
            |d| {
                let it = first_item(d);
                it.fill = Fill::swatch("New");
                it.shape != Shape::Group
            },
            &["fill"],
        ),
        (
            "page",
            |d| {
                std::sync::Arc::make_mut(&mut d.spreads[0]).pages[0].height += 1.0;
                true
            },
            &["height"],
        ),
        (
            "swatch",
            |d| {
                d.swatches.push(Swatch::color("New", Color::BLACK));
                true
            },
            &["swatch"],
        ),
        (
            "word",
            |d| {
                let Some(s) = first_text(d) else { return false };
                d.story_mut(s).unwrap().insert(1, "z");
                true
            },
            &["text"],
        ),
        (
            "size",
            |d| {
                let Some(s) = first_text(d) else { return false };
                d.story_mut(s).unwrap().format_chars(0..1, |f| f.over.size = Some(99.0));
                true
            },
            &["size"],
        ),
        (
            "style",
            |d| {
                let Some(s) = first_text(d) else { return false };
                d.story_mut(s).unwrap().paras[0].style = "[Basic Paragraph]".into();
                true
            },
            &["paragraph style", "size", "leading", "text colour"],
        ),
        (
            "columns",
            |d| match &mut first_item(d).content {
                Content::Text(t) => {
                    t.options.columns += 1;
                    true
                }
                _ => false,
            },
            &["text frame columns"],
        ),
    ];
    let mut tried = vec![0; changes.len()];
    for seed in 0..40 {
        let d = generated(seed);
        for (i, (what, change, allowed)) in changes.iter().enumerate() {
            let mut changed = d.clone();
            if !change(&mut changed) {
                continue;
            }
            tried[i] += 1;
            let found: Vec<String> = round_trip_diff(&d, &changed).into_iter().map(|f| f.property).collect();
            assert!(found.iter().any(|p| p == allowed[0]), "seed {seed}, {what}: {found:?}");
            assert!(found.iter().all(|p| allowed.contains(&p.as_str())), "seed {seed}, {what}: {found:?}");
        }
    }
    assert!(tried.iter().all(|n| *n > 3), "every change was tried: {tried:?}");
}

/// An item that is gone is the one reported, whether it had a name or not, and one that only lost
/// its name is no other item.
#[test]
fn an_item_that_is_gone_is_the_one_reported() {
    let add = |d: &mut Document, name: &str, x: f64| {
        let id = ItemId(d.alloc());
        let mut it = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(x, 50.0, x + 40.0, 90.0)));
        it.name = name.into();
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    };
    let page = |items: &[(&str, f64)]| {
        let mut d = Document::new(&NewDocument::default());
        items.iter().for_each(|(name, x)| add(&mut d, name, *x));
        d
    };
    let whole = page(&[("Logo", 50.0), ("", 150.0), ("", 250.0)]);
    // What is there after, and which item is reported (none: only a name is gone).
    let cases: [(&[(&str, f64)], Option<&str>); 4] = [
        (&[("", 150.0), ("", 250.0)], Some("item 1 (Logo)")),
        (&[("Logo", 50.0), ("", 250.0)], Some("item 2")),
        // The one left has moved a little as well.
        (&[("Logo", 50.0), ("", 251.0)], Some("item 2")),
        (&[("", 50.0), ("", 150.0), ("", 250.0)], None),
    ];
    for (left, gone) in cases {
        let found = round_trip_diff(&whole, &page(left));
        let missing: Vec<&str> = found.iter().filter(|f| f.property == "item").map(|f| f.path.as_str()).collect();
        assert!(missing.len() == usize::from(gone.is_some()) && gone.is_none_or(|gone| missing[0].ends_with(gone)), "{left:?}: {found:?}");
    }
}

/// What changes how a document looks or behaves is found where it was changed, and nothing else.
#[test]
fn each_kind_of_change_is_found() {
    let mut d = small_doc();
    let link = |id, name: &str, page| designcraft_doc::Hyperlink {
        id,
        name: name.into(),
        source: designcraft_doc::HyperlinkSource::Item { id: ItemId(1) },
        dest: designcraft_doc::HyperlinkDest::Page(page),
        visible: true,
    };
    d.hyperlinks = vec![link(901, "Home", 0), link(902, "Home", 1), link(903, "Next", 2)];
    let format = |d: &mut Document, change: fn(&mut designcraft_doc::ParaAttrs)| {
        let story = *d.stories.keys().next().unwrap();
        change(&mut d.story_mut(story).unwrap().paras[0].para);
    };
    let pick = |n: usize| -> Box<dyn Fn(&mut Document)> {
        match n {
            0 => Box::new(move |d| format(d, |p| p.align = Some(designcraft_doc::Align::Center))),
            1 => Box::new(move |d| format(d, |p| p.left_indent = Some(12.0))),
            2 => Box::new(move |d| format(d, |p| p.space_after = Some(6.0))),
            3 => Box::new(move |d| format(d, |p| p.list_type = Some(designcraft_doc::ListType::Numbers))),
            4 => Box::new(|d| first_item(d).hidden = true),
            5 => Box::new(|d| first_item(d).locked = true),
            6 => Box::new(|d| first_item(d).nonprinting = true),
            // The other order of two links of one name is no change.
            7 => Box::new(|d| {
                d.hyperlinks.swap(0, 1);
                d.hyperlinks[2].dest = designcraft_doc::HyperlinkDest::Url("https://example.com".into());
            }),
            _ => Box::new(|d| {
                let story = *d.stories.keys().next().unwrap();
                d.story_mut(story).unwrap().format_chars(0..2, |f| f.over.ruby = Some("reading".into()));
            }),
        }
    };
    for (n, property) in ["alignment", "left indent", "space after", "list", "hidden", "locked", "nonprinting", "target", "ruby"].iter().enumerate() {
        let mut changed = d.clone();
        pick(n)(&mut changed);
        let found: Vec<String> = round_trip_diff(&d, &changed).into_iter().map(|f| f.property).collect();
        assert_eq!(found, [*property]);
    }
}

/// What the writer leaves out is named, wherever in the document it is, and only then.
#[test]
fn what_is_left_out_is_named() {
    let named = |change: &dyn Fn(&mut Document)| {
        let mut d = small_doc();
        change(&mut d);
        unwritten_kinds(&d)
    };
    let in_cell = |d: &mut Document, change: fn(&mut Story)| {
        let mut table = Table::new(900, 1, 1, 0, 0, 100.0);
        change(&mut table.cell_mut(0, 0).unwrap().text);
        let story = *d.stories.keys().next().unwrap();
        d.story_mut(story).unwrap().insert_table(0, table);
    };
    assert!(named(&|_| ()).is_empty());
    assert!(named(&|d| in_cell(d, |_| ())).is_empty());
    let cases: [(&dyn Fn(&mut Document), &str); 13] = [
        (&|d| in_cell(d, |s| s.paras[0].para.korean_char_breaks = Some(true)), "Korean"),
        (&|d| std::sync::Arc::make_mut(&mut d.styles).paragraph[0].chars.ruby_adjust_leading = Some(true), "Ruby Adjusts Leading"),
        (&|d| std::sync::Arc::make_mut(&mut d.styles).paragraph[0].shortcut = "Ctrl+1".into(), "shortcuts"),
        (&|d| d.settings.track_changes = true, "Track Changes"),
        (&|d| d.settings.margin_color = [1, 2, 3], "colours of guides"),
        (&|d| std::sync::Arc::make_mut(&mut d.styles).paragraph[0].chars.otf_features = Some(vec!["swsh".into(), "smcp".into()]), "OpenType"),
        (&|d| in_cell(d, |s| s.paras[0].para.grid_reference = Some(Default::default())), "grid reference"),
        (
            &|d| {
                in_cell(d, |s| {
                    let p = &mut s.paras[0].para;
                    (p.grid_reference, p.grid_align) = (Some(Default::default()), Some(designcraft_doc::GridAlign::None));
                });
            },
            "grid reference",
        ),
        // Of facing parent pages with margins of their own, the one behind the page counts.
        (&|d| margins_like_parent(d, true), "margins of a page's own"),
        (&|d| d.swatches.push(Swatch { hidden: true, ..Swatch::color("C=1 M=2 Y=3 K=4", Color::BLACK) }), "colours without a name"),
        (&|d| first_item(d).export_options.align = "left".into(), "Object Export Options"),
        (&|d| first_item(d).hidden_until_triggered = true, "Hidden Until Triggered"),
        (&|d| d.endnote_options.prefix = "(".into(), "Endnote Options"),
    ];
    for (change, what) in cases {
        let names = named(change);
        assert!(names.len() == 1 && names[0].contains(what), "{what}: {names:?}");
    }
    assert!(named(&|d| margins_like_parent(d, false)).is_empty(), "margins like the other parent page's");
    // What IDML has attributes for is no loss.
    let known = |d: &mut Document| {
        let list = ["dlig", "swsh", "-calt", "tnum", "lnum", "ss01", "ss03"].map(str::to_owned).to_vec();
        std::sync::Arc::make_mut(&mut d.styles).paragraph[0].chars.otf_features = Some(list);
    };
    assert!(named(&known).is_empty(), "{:?}", named(&known));
}

/// Dashes of a stroke's own are named by the export and found by the comparison wherever a stroke
/// can be; a built-in type and a stroke that isn't there are not.
#[test]
fn own_dashes_are_named_wherever_a_stroke_can_be() {
    use designcraft_doc::StrokeType;
    fn with_table(d: &mut Document, change: impl FnOnce(&mut Table)) {
        let mut table = Table::new(900, 1, 1, 0, 0, 100.0);
        change(&mut table);
        let story = *d.stories.keys().next().unwrap();
        d.story_mut(story).unwrap().insert_table(0, table);
    }
    fn styles(d: &mut Document) -> &mut designcraft_doc::Styles {
        std::sync::Arc::make_mut(&mut d.styles)
    }
    let line = |kind: StrokeType| designcraft_doc::CellStroke { kind, ..Default::default() };
    let rule = |on, kind| designcraft_doc::Rule { on, kind, ..Default::default() };
    let places: [(&str, &dyn Fn(&mut Document, StrokeType)); 9] = [
        ("item", &|d, kind| first_item(d).stroke = designcraft_doc::Stroke { kind, ..black() }),
        ("rule", &|d, kind| {
            let story = *d.stories.keys().next().unwrap();
            d.story_mut(story).unwrap().paras[0].para.rule_above = Some(rule(true, kind));
        }),
        ("table border", &|d, kind| with_table(d, |t| t.options.border = line(kind))),
        ("alternating strokes", &|d, kind| {
            with_table(d, |t| {
                let strokes = designcraft_doc::AltStrokes { first: 1, next: 1, next_stroke: line(kind), ..Default::default() };
                t.options.column_strokes = Some(strokes);
            });
        }),
        ("cell", &|d, kind| {
            with_table(d, |t| {
                let cell = t.cell_mut(0, 0).unwrap();
                (cell.strokes[1], cell.stroke_defined[1]) = (line(kind), true);
            });
        }),
        ("cell diagonal", &|d, kind| {
            with_table(d, |t| {
                let diagonal = &mut t.cell_mut(0, 0).unwrap().diagonal;
                (diagonal.lines, diagonal.stroke) = (designcraft_doc::DiagonalLines::Crossed, line(kind));
            });
        }),
        ("object style", &|d, kind| styles(d).object[0].stroke = Some(designcraft_doc::Stroke { kind, ..black() })),
        ("cell style", &|d, kind| {
            styles(d).cell.push(designcraft_doc::CellStyle { name: "Lined".into(), stroke: Some(line(kind)), ..Default::default() });
        }),
        ("table style", &|d, kind| {
            styles(d).table.push(designcraft_doc::TableStyle { name: "Lined".into(), border: Some(line(kind)), ..Default::default() });
        }),
    ];
    let exported = |change: &dyn Fn(&mut Document)| {
        let mut d = small_doc();
        change(&mut d);
        let (bytes, warnings) = crate::export_idml_report(&d, &ExportOptions::default());
        let named = warnings.iter().any(|w| w.contains("dashes and stripes"));
        let found = round_trip_diff(&d, &import_idml(&bytes).unwrap()).iter().any(|f| f.property.ends_with("stroke type"));
        (named, found)
    };
    for (what, set) in places {
        assert_eq!(exported(&|d| set(d, StrokeType::Dashed { pattern: vec![7.0, 1.0] })), (true, true), "{what}");
        assert_eq!(exported(&|d| set(d, StrokeType::ThickThin)), (false, false), "{what}, built-in");
    }
    let off = |d: &mut Document| {
        let story = *d.stories.keys().next().unwrap();
        d.story_mut(story).unwrap().paras[0].para.rule_above = Some(rule(false, StrokeType::Dashed { pattern: vec![7.0, 1.0] }));
    };
    assert_eq!(exported(&off), (false, false), "a rule that is off");
    // Strokes nothing shows of: no weight, no lines, none of a kind of row.
    let dashed = || StrokeType::Dashed { pattern: vec![7.0, 1.0] };
    let unseen: [&dyn Fn(&mut Table); 3] = [
        &|t| t.options.border = designcraft_doc::CellStroke { weight: 0.0, ..line(dashed()) },
        &|t| {
            let diagonal = &mut t.cell_mut(0, 0).unwrap().diagonal;
            (diagonal.lines, diagonal.stroke) = (designcraft_doc::DiagonalLines::None, line(dashed()));
        },
        &|t| t.options.row_strokes = Some(designcraft_doc::AltStrokes { first: 1, next: 0, next_stroke: line(dashed()), ..Default::default() }),
    ];
    for (i, change) in unseen.into_iter().enumerate() {
        assert_eq!(exported(&|d| with_table(d, |t| change(t))), (false, false), "unseen stroke {i}");
    }
}

/// Emphasis marks that are off stay off when the text keeps a mark of its own.
#[test]
fn emphasis_marks_that_are_off_stay_off() {
    for on in [true, false] {
        let mut d = small_doc();
        let story = *d.stories.keys().next().unwrap();
        d.story_mut(story).unwrap().format_chars(0..3, |f| (f.over.kenten, f.over.kenten_character) = (Some(on), Some("*".into())));
        let back = import_idml(&export_idml(&d)).unwrap();
        let text = back.stories.values().find(|s| s.text == d.story(story).unwrap().text).unwrap();
        assert_eq!(text.char_format_at(0).over.kenten, Some(on));
    }
}

/// Gives the two pages of the first parent different margins, and the first page margins of its own
/// that equal those of the parent page behind it, or (`behind`: false) of the other one.
fn margins_like_parent(d: &mut Document, behind: bool) {
    *d = Document::new(&NewDocument { pages: 3, facing_pages: true, ..Default::default() });
    let parent = std::sync::Arc::make_mut(&mut d.parents[0]);
    assert_eq!(parent.pages.len(), 2);
    parent.pages[0].margins.top += 5.0;
    let page = d.spreads[0].pages[0].clone();
    let (at, shown) = d.parent_page_of(&page).unwrap();
    let like = if behind { shown } else { 1 - shown };
    let margins = d.parents[at].pages[like].margins;
    let page = &mut std::sync::Arc::make_mut(&mut d.spreads[0]).pages[0];
    (page.margins, page.local_margins) = (margins, true);
}

fn black() -> designcraft_doc::Stroke {
    designcraft_doc::Stroke { swatch: "[Black]".into(), ..Default::default() }
}

/// A spread's own flattening comes back, with settings of its own; one that has none states none.
/// Settings out of range are brought into it.
#[test]
fn spread_flattening_comes_back() {
    use designcraft_doc::{FlattenerSettings, SpreadFlatten};
    let settings = FlattenerSettings {
        raster_vector_balance: 40,
        line_art_ppi: 1200,
        gradient_ppi: 200,
        outline_text: true,
        outline_strokes: false,
        clip_complex_regions: false,
    };
    let mut d = small_doc();
    let plain = d.clone();
    assert!(d.spreads.len() >= 2 && !zip_text(&export_idml(&d), "Spreads/").contains("Flattener"));
    std::sync::Arc::make_mut(&mut d.spreads[0]).flatten = Some(SpreadFlatten::Custom { settings });
    std::sync::Arc::make_mut(&mut d.spreads[1]).flatten = Some(SpreadFlatten::None);
    let bytes = export_idml(&d);
    let back = import_idml(&bytes).unwrap();
    assert_eq!(back.spreads.iter().map(|s| s.flatten).collect::<Vec<_>>(), d.spreads.iter().map(|s| s.flatten).collect::<Vec<_>>());
    assert!(round_trip_diff(&d, &back).is_empty() && unwritten_kinds(&d).is_empty());
    assert_eq!(round_trip_diff(&d, &plain).iter().filter(|f| f.property == "spread flattening").count(), 2);

    // What the file says → the settings of the first spread, and how many warnings there are.
    let read = |from: &str, to: &str| {
        let bytes = edited(&bytes, |_, text| text.replace(from, to));
        let read = import_idml_report(&bytes, &|_| None).unwrap();
        (read.document.spreads[0].flatten, read.warnings.iter().filter(|w| w.starts_with("spread ")).count())
    };
    assert_eq!(read("", "").1, 0);
    for stated in ["-5", "99999", "many"] {
        let (flatten, warnings) = read(r#"LineArtAndTextResolution="1200""#, &format!(r#"LineArtAndTextResolution="{stated}""#));
        let Some(SpreadFlatten::Custom { settings }) = flatten else { panic!("{stated}: {flatten:?}") };
        assert!(settings.check().is_ok() && settings.gradient_ppi == 200 && warnings == 1, "{stated}: {settings:?}");
    }
    // The settings alone don't make a spread custom.
    assert_eq!(read(r#"FlattenerOverride="Custom""#, r#"FlattenerOverride="Default""#), (None, 0));
    assert_eq!(read(r#"FlattenerOverride="Custom""#, r#"FlattenerOverride="Other""#), (None, 1));
}

/// The chapter number a document starts at, its style and where it comes from come back, and a
/// document that lost them differs.
#[test]
fn chapter_numbering_comes_back() {
    use designcraft_doc::{ChapterSource, NumberStyle};
    for (number, style, source) in [
        (4, NumberStyle::UpperRoman, ChapterSource::UserDefined),
        (12, NumberStyle::ArabicThreeDigits, ChapterSource::SameAsPrevious),
        (3, NumberStyle::LowerLetters, ChapterSource::Automatic),
    ] {
        let plain = small_doc();
        let mut d = plain.clone();
        (d.settings.chapter_number, d.settings.chapter_style, d.settings.chapter_source) = (number, style, source);
        let back = import_idml(&export_idml(&d)).unwrap();
        let s = &back.settings;
        assert_eq!((s.chapter_number, s.chapter_style, s.chapter_source), (number, style, source));
        assert!(round_trip_diff(&d, &back).is_empty());
        assert!(round_trip_diff(&d, &plain).iter().any(|f| f.property == "chapter number"));
    }
}

/// Conditions come back on the text that has them whatever is in their names, from our files and
/// from those that escape an id once more; text that loses one is a difference.
#[test]
fn conditions_come_back_whatever_their_names() {
    let names = ["Print only", "EU", "Two  spaces ", "A Condition/B", "50% off: A/B"];
    let mut d = small_doc();
    for name in names {
        d.conditions.push(designcraft_doc::Condition { name: name.into(), color: [0; 3], visible: false });
    }
    let story = *d.stories.keys().next().unwrap();
    let all = Some(names.map(str::to_owned).to_vec());
    d.story_mut(story).unwrap().format_chars(0..3, |f| f.over.conditions = all.clone());
    let bytes = export_idml(&d);
    assert!(check(&bytes).problems.is_empty(), "{:?}", check(&bytes).problems);
    let escaped = edited(&bytes, |name, text| if name.starts_with("Stories/") { text.replace("50%25 off%3a", "50%2525 off%253a") } else { text });
    assert_ne!(escaped, bytes);
    for bytes in [bytes, escaped] {
        let back = import_idml(&bytes).unwrap();
        let text = back.stories.values().find(|s| s.text == d.story(story).unwrap().text).unwrap();
        assert_eq!(text.char_format_at(0).over.conditions, all);
        assert!(round_trip_diff(&d, &back).is_empty(), "{:?}", round_trip_diff(&d, &back));
    }

    let mut lost = d.clone();
    lost.story_mut(story).unwrap().format_chars(0..3, |f| f.over.conditions = Some(vec!["EU".into()]));
    lost.conditions[1].visible = true;
    let found: Vec<_> = round_trip_diff(&d, &lost).into_iter().map(|f| f.property).collect();
    assert_eq!(found, ["visibility", "conditions"]);
}

/// A condition that a GREP style gives is written on the text it matches, which is no difference.
#[test]
fn a_condition_from_a_style_over_the_text_is_no_difference() {
    let mut d = small_doc();
    d.conditions.push(designcraft_doc::Condition { name: "EU".into(), color: [0; 3], visible: false });
    let chars = CharAttrs { conditions: Some(vec!["EU".into()]), ..Default::default() };
    std::sync::Arc::make_mut(&mut d.styles).character.push(designcraft_doc::CharacterStyle {
        name: "Marked".into(),
        based_on: None,
        chars,
        shortcut: String::new(),
    });
    let story = *d.stories.keys().next().unwrap();
    let first: String = d.story(story).unwrap().text.chars().take(2).collect();
    d.story_mut(story).unwrap().paras[0].para.grep_styles =
        Some(vec![designcraft_doc::GrepStyle { style: "Marked".into(), pattern: format!("^{first}") }]);
    let back = import_idml(&export_idml(&d)).unwrap();
    assert!(back.stories.values().any(|s| s.chars.iter().any(|r| r.format.over.conditions.is_some())), "it is written");
    assert!(round_trip_diff(&d, &back).is_empty(), "{:?}", round_trip_diff(&d, &back));
}

/// Endnotes become plain text, and bookmarks and Script Labels are dropped: `unwritten` reports
/// them and the comparison doesn't repeat it. A mark IDML export writes as another one is a
/// difference.
#[test]
fn known_losses_are_not_differences() {
    let mut d = small_doc();
    let story = *d.stories.keys().next().unwrap();
    d.story_mut(story).unwrap().insert_endnote(3, "An endnote.", ParaFormat::default());
    let bookmark = |generated_by_toc, children| designcraft_doc::Bookmark { name: "One".into(), page: 0, children, generated_by_toc };
    d.bookmarks.push(bookmark(true, vec![bookmark(false, vec![])]));
    first_item(&mut d).label = "for a script".into();
    let back = import_idml(&export_idml(&d)).unwrap();
    d.user_words.push("designcraft".into());
    assert!(unwritten_kinds(&small_doc()).is_empty() && unwritten_kinds(&d).len() == 1);
    assert_eq!(unwritten(&d), Unwritten { endnotes: 1, bookmarks: 1, script_labels: 1, ..Default::default() });
    assert!(unwritten(&back).is_empty());
    let found = round_trip_diff(&d, &back);
    assert!(found.is_empty(), "{found:?}");

    d.story_mut(story).unwrap().insert(0, &st::NEXT_PAGE_NUMBER.to_string());
    let back = import_idml(&export_idml(&d)).unwrap();
    let found = round_trip_diff(&d, &back);
    assert!(found.len() == 1 && found[0].property == "text", "{found:?}");
}
