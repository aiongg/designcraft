//! A placed EPS goes into the PDF as its artwork, and as its preview when there is none.
use std::sync::Arc;

use craft_pdf::syntax::Pdf;
use craft_pdf::syntax::object::Name;
use designcraft_compose::Cache;
use designcraft_doc::{Asset, AssetData, AssetId, Content, Document, Graphic, Item, ItemId, Shape, SpreadRef};
use designcraft_geom::{Affine, Rect, shapes};
use designcraft_pdf::{PdfOptions, Standard, export_pdf_with_report};

const SPOT: &str = "[/Separation (Test Orange) /DeviceCMYK { 0 exch dup 0.5 mul exch 0 }] setcolorspace 1 setcolor \
                    10 10 moveto 90 10 lineto 50 90 lineto closepath fill";

/// A document with an EPS that runs `body` placed twice.
fn document(body: &str) -> Document {
    let eps = format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 100\n%%EndComments\n{body}\n%%EOF\n");
    let mut d = Document::new(&designcraft_doc::build::NewDocument::default());
    let asset = AssetId(d.alloc());
    d.assets.insert(
        asset,
        Arc::new(Asset {
            id: asset,
            name: "art.eps".into(),
            mime: "application/postscript".into(),
            data: AssetData::embedded(eps.into_bytes()),
            ..Default::default()
        }),
    );
    for x in [36.0, 236.0] {
        let id = ItemId(d.alloc());
        let mut item = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(x, 36.0, x + 100.0, 136.0)));
        item.content = Content::Graphic(Graphic {
            layer_options: None,
            asset,
            size: (100.0, 100.0),
            xf: Affine::translate((x, 36.0)),
            clip: None,
            auto_fit: Default::default(),
            fit_align: 4,
            content_aware: false,
            center_in_frame: false,
            display: Default::default(),
            crop: [0.0; 4],
            wrap: Default::default(),
            fill: Default::default(),
            transparency: Default::default(),
            color: None,
        });
        d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    }
    d
}

/// The images in `bytes`, and whether it names the spot colour of [`SPOT`].
fn contents(bytes: &[u8]) -> (usize, bool) {
    let images = Pdf::new(bytes.to_vec())
        .unwrap()
        .objects()
        .into_iter()
        .filter_map(|o| o.into_stream())
        .filter(|s| s.dict().get::<Name>("Subtype").is_some_and(|n| n.as_str() == "Image"))
        .count();
    (images, String::from_utf8_lossy(bytes).contains("/Test#20Orange"))
}

#[test]
fn an_eps_is_written_as_vectors_with_its_spot_colour_else_as_its_preview() {
    for standard in [Standard::None, Standard::PdfX4] {
        let options = PdfOptions { standard, compress: false, ..Default::default() };
        let report = export_pdf_with_report(&document(SPOT), &Cache::new(), &options).unwrap();
        assert_eq!(contents(&report.bytes), (0, true), "{standard:?}");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        // Without artwork, what stands in for it, with one warning for the file.
        let report = export_pdf_with_report(&document("1 0 idiv"), &Cache::new(), &options).unwrap();
        assert_eq!(contents(&report.bytes), (1, false), "{standard:?}");
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert!(report.warnings[0].starts_with("art.eps: EPS drawn"), "{:?}", report.warnings);
    }
    // PDF/A takes no placed PDF.
    let archival = PdfOptions { standard: Standard::PdfA2b, ..Default::default() };
    let report = export_pdf_with_report(&document(SPOT), &Cache::new(), &archival).unwrap();
    assert_eq!(contents(&report.bytes).0, 1);
}
