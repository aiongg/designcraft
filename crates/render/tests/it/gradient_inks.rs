//! A gradient between process colours shows the inks' blend, as InDesign shows it.
use designcraft_color::swatch::Swatch;
use designcraft_color::{Color, Gradient, GradientKind, GradientStop, SwatchValue};
use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, Fill, Intent, Item, ItemId, Shape, SpreadRef, Stroke};
use designcraft_geom::{Affine, Rect, shapes};
use designcraft_render::{Placed, RenderOptions, Renderer};

/// What the middle of a box shows that is filled with a gradient from `a` to `b`.
fn halfway(intent: Intent, a: Color, b: Color) -> [u8; 4] {
    let mut d = Document::new(&NewDocument { width: 100.0, height: 20.0, facing_pages: false, ..Default::default() });
    d.settings.intent = intent;
    let gradient = Gradient { kind: GradientKind::Linear, stops: vec![GradientStop::new(0.0, a), GradientStop::new(1.0, b)] };
    d.swatches.push(Swatch {
        name: "Magenta to Cyan".into(),
        value: SwatchValue::Gradient { gradient },
        locked: false,
        named: true,
        hidden: false,
        overprint: false,
        imported: false,
        mixed: None,
    });
    let id = ItemId(d.alloc());
    let mut item = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 100.0, 20.0)));
    item.fill = Fill::swatch("Magenta to Cyan");
    item.stroke = Stroke::default();
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    let img = Renderer::new().render(
        &d,
        &Cache::new(),
        &[Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }],
        (100, 20),
        Affine::IDENTITY,
        &RenderOptions { paper: false, background: Some([255; 4]), ..Default::default() },
    );
    img.pixel(50, 10)
}

#[test]
fn a_cmyk_gradient_is_c50_m50_halfway() {
    let want = Color::cmyk(0.5, 0.5, 0.0, 0.0).to_rgba8(1.0);
    let got = halfway(Intent::Print, Color::cmyk(0.0, 1.0, 0.0, 0.0), Color::cmyk(1.0, 0.0, 0.0, 0.0));
    for ch in 0..3 {
        assert!(got[ch].abs_diff(want[ch]) <= 4, "halfway {got:?}, the inks' blend is {want:?}");
    }
}

/// A Lab stop blends as the document prints it: in the document's CMYK for print, else in RGB.
#[test]
fn a_lab_stop_blends_as_inks_in_a_print_document_only() {
    let (lab, yellow) = (Color::lab(45.0, 40.0, -60.0), Color::cmyk(0.0, 0.0, 1.0, 0.0));
    let cms = designcraft_color::cms::active();
    let [c, m, y, k] = cms.to_cmyk(&lab, cms.settings().intent);
    let far = |a: [u8; 4], b: [u8; 4]| (0..3).map(|ch| a[ch].abs_diff(b[ch])).max().unwrap();
    let as_inks = Color::cmyk(c, m, y, k).lerp(&yellow, 0.5).to_rgba8(1.0);
    let as_light = lab.lerp(&yellow, 0.5).to_rgba8(1.0);
    assert!(far(as_inks, as_light) > 12, "the two blends differ enough to tell apart: {as_inks:?} {as_light:?}");
    assert!(far(halfway(Intent::Print, lab, yellow), as_inks) <= 4);
    assert!(far(halfway(Intent::Web, lab, yellow), as_light) <= 4);
}
