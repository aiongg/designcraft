//! Paragraph decorations under Overprint Preview.

use super::*;
use designcraft_doc::ParaAttrs;

/// Shading set to overprint mixes with the ink beneath it while Overprint Preview is on, and covers
/// it otherwise. Rules and borders are drawn by the same code.
#[test]
fn paragraph_shading_overprints_in_overprint_preview() {
    let pixel = |overprint: bool, preview: bool| {
        let mut d = Document::new(&NewDocument::default());
        let lid = d.default_layer();
        let area = Rect::new(100.0, 100.0, 300.0, 200.0);
        let id = designcraft_doc::ItemId(d.alloc());
        let mut under = Item::new(id, lid, designcraft_doc::Shape::Rectangle, designcraft_geom::shapes::rectangle(area));
        under.fill = Fill::swatch("C=100 M=0 Y=0 K=0");
        d.insert_item(SpreadRef::Doc(0), under, None).unwrap();
        let para = ParaAttrs {
            shading_on: Some(true),
            shading_color: Some("C=0 M=100 Y=0 K=0".into()),
            shading_tint: Some(1.0),
            shading_overprint: Some(overprint),
            ..Default::default()
        };
        d.add_text_frame(SpreadRef::Doc(0), area, lid, "i", ParaFormat { para, ..Default::default() }).unwrap();
        let mut r = Renderer::new();
        r.threads = 0;
        let options = RenderOptions { overprint_preview: preview, ..Default::default() };
        r.render_page(&d, &Cache::new(), 0, 1.0, false, &options).unwrap().pixel(280, 106)
    };
    let covers = pixel(true, false);
    assert_eq!(pixel(false, true), covers, "without the flag it covers what is beneath");
    let mixed = pixel(true, true);
    assert!(mixed[0] < covers[0], "the cyan beneath takes red away: {mixed:?}, alone {covers:?}");
}
