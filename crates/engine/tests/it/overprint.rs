//! Overprint: every way to set it against a truth table of its own, and what its commands refuse.

use designcraft_color::{Color, ColorType, Gradient, GradientKind, GradientStop, Swatch, SwatchValue, swatch};
use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{
    CellStroke, CharAttrs, Document, Fill, Item, ItemId, ObjectStyle, ParaAttrs, ParaFormat, PathType, Rule, Shape, SpreadRef, StoryId, Stroke,
    StrokeStyleDef, StrokeType, Table,
};
use designcraft_engine::Session;
use designcraft_engine::separations::{Print, separate};
use designcraft_geom::{Rect, shapes};
use designcraft_pdf::{PdfOptions, Standard, export_pdf_with_report};
use designcraft_render::{RenderOptions, Renderer};
use serde_json::{Value, json};

const CYAN: &str = "C=100 M=0 Y=0 K=0";
const MAGENTA: &str = "C=0 M=100 Y=0 K=0";

/// What an object is painted with: none of these print cyan.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    Process,
    /// A process swatch whose file says it overprints, which only a spot colour can.
    StaleProcess,
    Paper,
    Black,
    HalfBlack,
    Spot,
    /// A spot swatch set to overprint, a tint swatch of it, and gradients of it alone and with another ink.
    Varnish,
    VarnishTint,
    VarnishFade,
    MixedFade,
    /// Spots that print as process colour: on the Black plate through an ink alias, or converted.
    SpotOnBlack,
    VarnishOnBlack,
    VarnishConverted,
}

impl Paint {
    const ALL: [Paint; 13] = [
        Paint::Process,
        Paint::StaleProcess,
        Paint::Paper,
        Paint::Black,
        Paint::HalfBlack,
        Paint::Spot,
        Paint::Varnish,
        Paint::VarnishTint,
        Paint::VarnishFade,
        Paint::MixedFade,
        Paint::SpotOnBlack,
        Paint::VarnishOnBlack,
        Paint::VarnishConverted,
    ];

    fn swatch(self) -> (String, f32) {
        let (name, tint) = match self {
            Paint::Process => (MAGENTA, 1.0),
            Paint::StaleProcess => ("Stale", 1.0),
            Paint::Paper => (swatch::PAPER, 1.0),
            Paint::Black => (swatch::BLACK, 1.0),
            Paint::HalfBlack => (swatch::BLACK, 0.5),
            Paint::Spot => ("Spot", 1.0),
            Paint::Varnish => ("Varnish", 1.0),
            Paint::VarnishTint => ("Varnish 60", 1.0),
            Paint::VarnishFade => ("Varnish fade", 1.0),
            Paint::MixedFade => ("Mixed fade", 1.0),
            Paint::SpotOnBlack => ("Spot on Black", 1.0),
            Paint::VarnishOnBlack => ("Varnish on Black", 1.0),
            Paint::VarnishConverted => ("Varnish converted", 1.0),
        };
        (name.into(), tint)
    }

    fn is_gradient(self) -> bool {
        matches!(self, Paint::VarnishFade | Paint::MixedFade)
    }

    /// The truth table. A swatch's setting belongs to the swatch, as an object's own does to the object, so
    /// it holds on whichever plate the Ink Manager prints the swatch; and only [Black] itself is black
    /// for Overprint Black.
    fn overprints(self, own: bool, overprint_black: bool) -> bool {
        own || match self {
            Paint::Varnish | Paint::VarnishTint | Paint::VarnishFade | Paint::VarnishOnBlack | Paint::VarnishConverted => true,
            Paint::Black => overprint_black,
            Paint::Process | Paint::StaleProcess | Paint::Paper | Paint::HalfBlack | Paint::Spot | Paint::MixedFade | Paint::SpotOnBlack => false,
        }
    }
}

/// What is painted. The last three have no overprint attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Fill,
    Stroke,
    Gap,
    ObjectStyle,
    CellFill,
    TableBorder,
    TableGap,
    Rule,
    RuleGap,
    Shading,
    Border,
    BorderGap,
    FootnoteRule,
    Text,
    Underline,
    PathText,
}

impl Source {
    const ALL: [Source; 16] = [
        Source::Fill,
        Source::Stroke,
        Source::Gap,
        Source::ObjectStyle,
        Source::CellFill,
        Source::TableBorder,
        Source::TableGap,
        Source::Rule,
        Source::RuleGap,
        Source::Shading,
        Source::Border,
        Source::BorderGap,
        Source::FootnoteRule,
        Source::Text,
        Source::Underline,
        Source::PathText,
    ];

    /// Every painter of a gap colour. The dashes over it always overprint, so its own flag decides alone.
    const GAPS: [Source; 4] = [Source::Gap, Source::TableGap, Source::RuleGap, Source::BorderGap];

    fn has_attribute(self) -> bool {
        !matches!(self, Source::Text | Source::Underline | Source::PathText)
    }

    fn takes(self, paint: Paint) -> bool {
        let gradients = [Source::Fill, Source::Stroke, Source::ObjectStyle, Source::CellFill, Source::Text, Source::PathText];
        !paint.is_gradient() || gradients.contains(&self)
    }

    /// Its square of the page, 100 pt a side.
    fn square(self) -> Rect {
        let i = Source::ALL.iter().position(|s| *s == self).unwrap();
        let (x, y) = ((i % 4) as f64 * 100.0, (i / 4) as f64 * 100.0);
        Rect::new(x, y, x + 100.0, y + 100.0)
    }
}

fn swatches() -> Vec<Swatch> {
    let made = |name: &str, value: SwatchValue| Swatch { value, ..Swatch::color(name, Color::BLACK) };
    let spot = |name: &str, color: Color| made(name, SwatchValue::Color { color, color_type: ColorType::Spot });
    let (yellow, red) = (Color::cmyk(0.0, 0.0, 0.8, 0.0), Color::cmyk(0.0, 0.9, 0.9, 0.0));
    let fade = |name: &str, to: &str, color: Color| {
        let stop = |at: f32, color: Color, name: &str| GradientStop { swatch: Some(name.into()), ..GradientStop::new(at, color) };
        made(
            name,
            SwatchValue::Gradient {
                gradient: Gradient { kind: GradientKind::Linear, stops: vec![stop(0.0, yellow, "Varnish"), stop(1.0, color, to)] },
            },
        )
    };
    vec![
        spot("Spot", red),
        Swatch { overprint: true, ..spot("Varnish", yellow) },
        made("Varnish 60", SwatchValue::Tint { base: "Varnish".into(), tint: 0.6 }),
        fade("Varnish fade", swatch::PAPER, Color::WHITE),
        fade("Mixed fade", "Spot", red),
        spot("Spot on Black", red),
        Swatch { overprint: true, ..spot("Varnish on Black", yellow) },
        Swatch { overprint: true, ..spot("Varnish converted", yellow) },
        Swatch { overprint: true, ..Swatch::color("Stale", Color::cmyk(0.0, 0.5, 0.0, 0.0)) },
    ]
}

/// The stroke style of what has a gap colour: more gap than dash.
const GAPPED: &str = "Gapped";

/// A page with every source painted in `paint`, with its overprint attribute `own`, over a cyan
/// page or a bare one. Whatever else those sources draw is [None] or overprints.
fn page(paint: Paint, own: bool, overprint_black: bool, cyan: bool) -> Document {
    let mut d = Document::new(&NewDocument { width: 400.0, height: 400.0, facing_pages: false, ..Default::default() });
    d.swatches.extend(swatches());
    d.settings.overprint_black = overprint_black;
    d.stroke_styles.push(StrokeStyleDef { name: GAPPED.into(), kind: StrokeType::Dashed { pattern: vec![10.0, 30.0] } });
    d.inks.aliases = ["Spot on Black", "Varnish on Black"].map(|spot| (spot.into(), "Black".into())).into();
    d.inks.to_process = vec!["Varnish converted".into()];
    for s in &mut d.styles_mut().paragraph {
        s.chars.fill = Some(swatch::NONE.into());
    }
    let (color, tint) = paint.swatch();
    d.footnote_options.rule =
        designcraft_doc::notes::NoteRule { weight: 10.0, width: 70.0, color: color.clone(), tint, overprint: own, ..Default::default() };
    let layer = d.default_layer();
    let rectangle = |d: &mut Document, r: Rect, edit: &dyn Fn(&mut Item)| {
        let mut it = Item::new(ItemId(d.alloc()), layer, Shape::Rectangle, shapes::rectangle(r));
        (it.fill, it.stroke) = (Fill::none(), Stroke::none());
        edit(&mut it);
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    };
    if cyan {
        rectangle(&mut d, Rect::new(0.0, 0.0, 400.0, 400.0), &|it| it.fill = Fill::swatch(CYAN));
    }
    let gapped = StrokeType::Style { name: GAPPED.into() };
    let fill = Fill { tint, overprint: own, ..Fill::swatch(&color) };
    let stroke = Stroke { swatch: color.clone(), tint, overprint: own, weight: 20.0, ..Default::default() };
    for source in Source::ALL.into_iter().filter(|s| s.takes(paint)) {
        let small = source.square().inflate(-20.0, -20.0);
        let mut text = |para: ParaAttrs, chars: CharAttrs| -> (ItemId, StoryId) {
            let (id, story) = d
                .add_text_frame(SpreadRef::Doc(0), source.square().inflate(-10.0, -10.0), layer, "HHH", ParaFormat { para, ..Default::default() })
                .unwrap();
            d.story_mut(story).unwrap().format_chars(0..3, |f| f.over = chars.clone());
            (id, story)
        };
        let painted = |size: f64| CharAttrs { fill: Some(color.clone()), fill_tint: Some(tint), size: Some(size), ..Default::default() };
        match source {
            Source::Fill => rectangle(&mut d, small, &|it| it.fill = fill.clone()),
            Source::Stroke => rectangle(&mut d, small, &|it| it.stroke = stroke.clone()),
            Source::Gap => rectangle(&mut d, small, &|it| {
                it.stroke = Stroke {
                    swatch: MAGENTA.into(),
                    overprint: true,
                    weight: 20.0,
                    kind: gapped.clone(),
                    gap_swatch: color.clone(),
                    gap_tint: tint,
                    gap_overprint: own,
                    ..Default::default()
                };
            }),
            Source::ObjectStyle => {
                let style = ObjectStyle { name: "Painted".into(), fill: Some(fill.clone()), stroke: Some(stroke.clone()), ..Default::default() };
                rectangle(&mut d, small, &|it| style.apply_to(it));
            }
            Source::CellFill | Source::TableBorder | Source::TableGap => {
                let (_, story) = text(ParaAttrs::default(), CharAttrs::default());
                let mut t = Table::new(77, 2, 1, 0, 0, 70.0);
                let edge = CellStroke { weight: 0.0, ..Default::default() };
                t.options.border = edge.clone();
                for c in &mut t.cells {
                    c.strokes = std::array::from_fn(|_| edge.clone());
                    if source == Source::CellFill {
                        (c.fill, c.fill_tint, c.fill_overprint) = (color.clone(), tint, own);
                    }
                }
                if source == Source::TableBorder {
                    t.options.border = CellStroke { weight: 8.0, color: color.clone(), tint, overprint: own, ..Default::default() };
                }
                if source == Source::TableGap {
                    t.options.border = CellStroke {
                        weight: 8.0,
                        color: MAGENTA.into(),
                        overprint: true,
                        kind: gapped.clone(),
                        gap_color: color.clone(),
                        gap_tint: tint,
                        gap_overprint: own,
                        ..Default::default()
                    };
                }
                d.story_mut(story).unwrap().insert_table(0, t);
            }
            Source::Rule => {
                let rule = Rule { on: true, weight: 20.0, offset: 10.0, color: color.clone(), tint, overprint: own, ..Default::default() };
                text(ParaAttrs { rule_below: Some(rule), ..Default::default() }, CharAttrs::default());
            }
            Source::RuleGap => {
                let rule = Rule {
                    on: true,
                    weight: 20.0,
                    offset: 10.0,
                    color: MAGENTA.into(),
                    tint: 1.0,
                    overprint: true,
                    kind: gapped.clone(),
                    gap_color: color.clone(),
                    gap_tint: tint,
                    gap_overprint: own,
                    ..Default::default()
                };
                text(ParaAttrs { rule_below: Some(rule), ..Default::default() }, CharAttrs::default());
            }
            Source::Shading => {
                let para = ParaAttrs {
                    shading_on: Some(true),
                    shading_color: Some(color.clone()),
                    shading_tint: Some(tint),
                    shading_overprint: Some(own),
                    ..Default::default()
                };
                text(para, CharAttrs::default());
            }
            Source::Border => {
                let para = ParaAttrs {
                    border_on: Some(true),
                    border_color: Some(color.clone()),
                    border_tint: Some(tint),
                    border_weights: Some([6.0; 4]),
                    border_overprint: Some(own),
                    ..Default::default()
                };
                text(para, CharAttrs::default());
            }
            Source::BorderGap => {
                let para = ParaAttrs {
                    border_on: Some(true),
                    border_type: Some(gapped.clone()),
                    border_color: Some(MAGENTA.into()),
                    border_weights: Some([6.0; 4]),
                    border_overprint: Some(true),
                    border_gap_color: Some(color.clone()),
                    border_gap_tint: Some(tint),
                    border_gap_overprint: Some(own),
                    ..Default::default()
                };
                text(para, CharAttrs::default());
            }
            Source::FootnoteRule => {
                let (_, story) = text(ParaAttrs::default(), CharAttrs::default());
                d.story_mut(story).unwrap().insert_note(1, "H", ParaFormat::default()).unwrap();
            }
            Source::Text => {
                text(ParaAttrs::default(), painted(30.0));
            }
            Source::Underline => {
                let chars = CharAttrs {
                    underline: Some(true),
                    underline_weight: Some(Some(15.0)),
                    underline_color: Some(color.clone()),
                    underline_tint: Some(tint),
                    ..Default::default()
                };
                text(ParaAttrs::default(), chars);
            }
            Source::PathText => {
                let (id, _) = text(ParaAttrs::default(), painted(30.0));
                let it = d.item_mut(id).unwrap();
                it.path = shapes::rectangle(source.square().inflate(-38.0, -38.0));
                it.text_frame_mut().unwrap().options.path = Some(PathType::default());
            }
        }
    }
    d
}

/// The points of `source`'s square, clear of its neighbours', at one per pt.
fn points(source: Source) -> impl Iterator<Item = (u32, u32)> {
    let r = source.square().inflate(-3.0, -3.0);
    (r.y0 as u32..r.y1 as u32).flat_map(move |y| (r.x0 as u32..r.x1 as u32).map(move |x| (x, y)))
}

/// A source that knocks out leaves a hole in the cyan plate, and in Overprint Preview some of it
/// looks the same with and without the cyan page beneath it. One that overprints does neither.
#[test]
fn every_overprint_source_overprints_alike_on_screen_and_in_the_pdf() {
    let mut wrong = Vec::new();
    for paint in Paint::ALL {
        for (own, overprint_black) in [(false, false), (false, true), (true, false)] {
            let over_cyan = page(paint, own, overprint_black, true);
            let sheet = separate(&over_cyan, &Cache::new(), 0, 72.0, &Print::default()).unwrap();
            let plate = sheet.ink("Cyan").unwrap();
            let screen = |d: &Document| {
                let mut r = Renderer::new();
                r.threads = 0;
                let options = RenderOptions { overprint_preview: true, ..Default::default() };
                r.render_page(d, &Cache::new(), 0, 1.0, false, &options).unwrap()
            };
            let (with, without) = (screen(&over_cyan), screen(&page(paint, own, overprint_black, false)));
            for source in Source::ALL.into_iter().filter(|s| s.takes(paint)) {
                let expected = paint.overprints(own && source.has_attribute(), overprint_black);
                let in_pdf = points(source).all(|(x, y)| sheet.plates.tint(plate, x, y).unwrap() > 8);
                let same = |(x, y)| with.pixel(x, y).iter().zip(without.pixel(x, y)).all(|(a, b)| a.abs_diff(b) <= 2);
                let on_screen = !points(source).any(same);
                if (in_pdf, on_screen) != (expected, expected) {
                    wrong.push(format!(
                        "{source:?} in {paint:?}, own {own}, Overprint Black {overprint_black}: expected {expected}, PDF {in_pdf}, screen {on_screen}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A pattern too fine to lay out draws a solid line, which has no gaps: the gap colour isn't under
/// it, where an overprinting line would show it.
#[test]
fn a_line_drawn_solid_for_its_fine_pattern_paints_no_gap_colour() {
    let gap_in = |paint: Paint| {
        let mut d = page(paint, false, false, false);
        d.stroke_styles.iter_mut().find(|s| s.name == GAPPED).unwrap().kind = StrokeType::Dashed { pattern: vec![1e-6, 1e-6] };
        d
    };
    let screen = |d: &Document| {
        let mut r = Renderer::new();
        r.threads = 0;
        r.render_page(d, &Cache::new(), 0, 1.0, false, &RenderOptions { overprint_preview: true, ..Default::default() }).unwrap()
    };
    let spot = gap_in(Paint::Spot);
    let (red, white) = (screen(&spot), screen(&gap_in(Paint::Paper)));
    let sheet = separate(&spot, &Cache::new(), 0, 72.0, &Print::default()).unwrap();
    let (gap, line) = (sheet.ink("Spot").unwrap(), sheet.ink("Magenta").unwrap());
    for source in Source::GAPS {
        assert!(points(source).any(|(x, y)| sheet.plates.tint(line, x, y).unwrap() > 200), "{source:?}: the line is drawn");
        assert!(points(source).all(|(x, y)| red.pixel(x, y) == white.pixel(x, y)), "{source:?} on screen");
        assert!(points(source).all(|(x, y)| sheet.plates.tint(gap, x, y).unwrap() == 0), "{source:?} in the PDF");
    }
}

/// The sources are drawn at all: without this, one that paints nothing would pass as overprinting.
#[test]
fn every_overprint_source_paints_its_square() {
    let mut r = Renderer::new();
    r.threads = 0;
    let shown = r.render_page(&page(Paint::Spot, false, false, false), &Cache::new(), 0, 1.0, false, &RenderOptions::default()).unwrap();
    let red = |&(x, y): &(u32, u32)| {
        let [r, g, _, _] = shown.pixel(x, y);
        r > g.saturating_add(100)
    };
    let blank: Vec<Source> = Source::ALL.into_iter().filter(|s| points(*s).filter(red).count() < 50).collect();
    assert!(blank.is_empty(), "nothing painted: {blank:?}");
}

/// PDF/A has no overprint: a swatch's default is left out with the warning an object's own gets.
#[test]
fn pdfa_warns_about_a_swatch_that_overprints_by_default() {
    let warned = |paint: Paint| {
        let mut d = Document::new(&NewDocument::default());
        d.swatches.extend(swatches());
        let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(72.0, 72.0, 200.0, 200.0)));
        it.fill = Fill::swatch(&paint.swatch().0);
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        let options = PdfOptions { standard: Standard::PdfA2b, ..Default::default() };
        let report = export_pdf_with_report(&d, &Cache::new(), &options).unwrap();
        report.warnings.iter().filter(|w| w.contains("overprint was left out")).count()
    };
    assert_eq!((warned(Paint::Varnish), warned(Paint::Black)), (1, 0));
}

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.edit(|d, _| {
        d.swatches.extend(swatches());
        Ok(())
    })
    .unwrap();
    s.execute("style.object.create", &json!({"name": "Varnished", "fromSelection": false, "fill": "Varnish"})).unwrap();
    s
}

#[test]
fn overprint_settings_that_are_not_possible_are_refused() {
    let mut s = session();
    let before = s.doc().unwrap().doc.clone();
    let spots_only = "Overprint default is for spot colors";
    let cases: [(&str, Value, &str); 13] = [
        ("style.object.edit", json!({"name": "Varnished", "fill": {"overprint": "yes"}}), "`fill.overprint` must be true or false"),
        ("style.object.edit", json!({"name": "Varnished", "stroke": {"overprint": 1}}), "`stroke.overprint` must be true or false"),
        ("style.object.edit", json!({"name": "Varnished", "stroke": {"gapOverprint": null}}), "`stroke.gapOverprint` must be true or false"),
        ("style.object.create", json!({"name": "New", "fill": {"overprint": []}}), "`fill.overprint` must be true or false"),
        ("footnote.options", json!({"rule": {"overprint": "yes"}}), "`rule.overprint` must be true or false"),
        ("swatch.options", json!({"name": "Varnish", "overprint": "yes"}), "`overprint` must be true or false"),
        ("swatch.options", json!({"name": MAGENTA, "overprint": true}), spots_only),
        ("swatch.options", json!({"name": "Varnish", "spot": false, "overprint": true}), spots_only),
        ("swatch.options", json!({"name": "Varnish 60", "overprint": true}), spots_only),
        ("swatch.options", json!({"name": "Mixed fade", "overprint": true}), spots_only),
        ("swatch.options", json!({"name": swatch::PAPER, "overprint": true}), spots_only),
        ("swatch.options", json!({"name": swatch::BLACK, "overprint": true}), spots_only),
        ("swatch.options", json!({"name": swatch::REGISTRATION, "overprint": true}), spots_only),
    ];
    for (command, params, message) in cases {
        let error = s.execute(command, &params).expect_err(command).to_string();
        assert!(error.contains(message), "{command} {params}: {error}");
        assert!(s.doc().unwrap().doc == before, "{command} {params} changed the document");
    }
}

/// A style's flags reach the object that uses it, and one undo takes both back.
#[test]
fn an_object_styles_overprint_reaches_its_objects() {
    let mut s = session();
    let id = s.execute("frame.create", &json!({"rect": [72, 72, 200, 200]})).unwrap()["id"].clone();
    s.execute("style.object.apply", &json!({"name": "Varnished", "ids": [id]})).unwrap();
    let flags = |s: &Session| {
        let it = s.doc().unwrap().doc.item(ItemId(id.as_u64().unwrap())).unwrap();
        (it.fill.overprint, it.stroke.overprint, it.stroke.gap_overprint, it.fill.swatch.clone())
    };
    s.execute("style.object.edit", &json!({"name": "Varnished", "fill": {"overprint": true}, "stroke": {"overprint": true, "gapOverprint": true}}))
        .unwrap();
    assert_eq!(flags(&s), (true, true, true, "Varnish".into()), "and the style's fill stays");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(flags(&s), (false, false, false, "Varnish".into()));
}

/// A swatch turned into a process colour forgets the setting, so it isn't back with the next spot.
#[test]
fn a_swatch_made_process_loses_its_overprint_default() {
    let mut s = session();
    let set = |s: &mut Session, p: Value| s.execute("swatch.options", &p).unwrap()["overprint"].clone();
    assert_eq!(set(&mut s, json!({"name": "Varnish", "to": "Gloss"})), true, "a rename keeps it");
    assert_eq!(set(&mut s, json!({"name": "Gloss", "spot": false})), false);
    assert_eq!(set(&mut s, json!({"name": "Gloss", "spot": true})), false);
    assert_eq!(set(&mut s, json!({"name": "Gloss", "overprint": true})), true);
}
