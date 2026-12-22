//! What a PDF includes: layers as optional content groups, bookmarks, hyperlinks, and the layout's
//! guides.
use std::sync::Arc;

use craft_pdf::cos;
use craft_pdf::syntax::{
    Pdf,
    object::{Array, Dict, Object, String as PdfString},
};
use designcraft_compose::Cache;
use designcraft_doc::{
    ActionEntry, Bookmark, Button, ButtonAction, ButtonEvent, Document, EventActions, Hyperlink, HyperlinkDest, HyperlinkSource, Item, ItemId, Layer,
    LayerId, ParaFormat, Shape, SpreadRef, StoryId, build::NewDocument,
};
use designcraft_geom::{Point, Rect, shapes};
use designcraft_pdf::{ExportReport, LayerGroup, LayoutGuideLine, PdfOptions, Standard, export_pdf_with_report};

fn export(d: &Document, opts: PdfOptions) -> (ExportReport, String) {
    let opts = PdfOptions { compress: false, created: Some(1_700_000_000), ..opts };
    let report = export_pdf_with_report(d, &Cache::new(), &opts).expect("export");
    let text = String::from_utf8_lossy(&report.bytes).into_owned();
    (report, text)
}

/// The optional content groups in the order a viewer lists them, each with whether it starts on.
fn groups(bytes: &[u8]) -> Vec<(String, bool)> {
    let pdf = Pdf::new(bytes.to_vec()).expect("reads");
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).expect("catalog");
    let Some(properties) = catalog.get::<Dict<'_>>(b"OCProperties") else { return Vec::new() };
    let config = properties.get::<Dict<'_>>(b"D").expect("default configuration");
    let refs = |dict: &Dict<'_>, key: &[u8]| -> Vec<_> {
        dict.get::<Array<'_>>(key).map(|a| a.raw_iter().map(|v| v.as_obj_ref().expect("reference")).collect()).unwrap_or_default()
    };
    let (order, off) = (refs(&config, b"Order"), refs(&config, b"OFF"));
    assert_eq!(refs(&properties, b"OCGs").len(), order.len(), "every group is listed");
    let name = |id| {
        let group = pdf.xref().get::<Dict<'_>>(id).expect("group");
        String::from_utf8_lossy(group.get::<PdfString<'_>>(b"Name").expect("name").as_bytes()).into_owned()
    };
    order.into_iter().map(|id| (name(id.into()), !off.contains(&id))).collect()
}

/// A document with two layers, the upper one first, and a line of text and a box on each.
fn layered() -> (Document, LayerId, LayerId) {
    let mut d = Document::new(&NewDocument { facing_pages: false, ..NewDocument::default() });
    let base = d.layers[0].clone();
    let (upper, lower) = (base.id, LayerId(d.alloc()));
    d.layers.push(Layer { id: lower, name: "Lower".into(), ..base });
    for (layer, y) in [(upper, 100.0), (lower, 200.0)] {
        d.add_text_frame(SpreadRef::Doc(0), Rect::new(72.0, y, 300.0, y + 40.0), layer, "Words", ParaFormat::default()).unwrap();
        let it = Item::new(ItemId(d.alloc()), layer, Shape::Rectangle, shapes::rectangle(Rect::new(320.0, y, 360.0, y + 40.0)));
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    }
    (d, upper, lower)
}

fn group(layer: LayerId, name: &str, visible: bool) -> LayerGroup {
    LayerGroup { layer, name: name.into(), visible }
}

/// How many operators of the first page `counts` picks, by name and first operand.
fn operators(report: &ExportReport, counts: impl Fn(&[u8], Option<&Object<'_>>) -> bool) -> usize {
    let pdf = Pdf::new(report.bytes.clone()).expect("reads");
    let mut operations = pdf.pages()[0].operations();
    let mut n = 0;
    while let Some(op) = operations.next() {
        n += usize::from(counts(op.operator, op.operands().next()));
    }
    n
}

/// The marks that put content in an optional content group.
fn marks(report: &ExportReport) -> usize {
    operators(report, |op, first| op == b"BDC" && matches!(first, Some(Object::Name(tag)) if &**tag == b"OC"))
}

/// The structure elements for links.
fn link_elements(report: &ExportReport) -> usize {
    let doc = cos::Document::open(Arc::new(report.bytes.clone())).expect("reads");
    doc.scan_objects().filter(|(_, o)| o.as_dict().is_some_and(|d| d.name(b"S") == Some(b"Link") && d.contains(b"P"))).count()
}

#[test]
fn each_layer_is_a_group_around_what_is_drawn_on_it() {
    let (mut d, upper, lower) = layered();
    let (plain, _) = export(&d, PdfOptions::default());
    assert!(groups(&plain.bytes).is_empty() && marks(&plain) == 0, "no groups unless they are asked for");

    // Two layers of one name, the lower one hidden at first, and a layer with nothing on it.
    let layers = Some(Arc::new(vec![group(upper, "Art", true), group(LayerId(9999), "Empty", true), group(lower, "Art", false)]));
    let named = |names: &[(&str, bool)]| names.iter().map(|&(n, v)| (n.to_string(), v)).collect::<Vec<_>>();
    let expected = named(&[("Art", true), ("Empty", true), ("Art", false)]);
    for (tagged, standard) in [(false, Standard::None), (true, Standard::None), (false, Standard::PdfX4), (true, Standard::PdfA2b)] {
        let (report, _) = export(&d, PdfOptions { layers: layers.clone(), tagged, standard, ..PdfOptions::default() });
        assert_eq!(groups(&report.bytes), expected, "tagged {tagged}, {standard:?}");
        assert_eq!(marks(&report), 2, "one mark for each layer with something on it: tagged {tagged}, {standard:?}");
        assert!(!report.warnings.iter().any(|w| w.contains("start hidden")), "{:?}", report.warnings);
    }

    // A button that starts hidden has a group of its own inside its layer's, listed after the layers.
    let r = Rect::new(400.0, 200.0, 440.0, 240.0);
    let mut it = Item::new(ItemId(d.alloc()), lower, Shape::Rectangle, shapes::rectangle(r));
    it.button = Some(Button { events: Vec::new() });
    it.hidden_until_triggered = true;
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    let (report, _) = export(&d, PdfOptions { layers, media: true, tagged: true, ..PdfOptions::default() });
    let listed = groups(&report.bytes);
    assert_eq!(listed[..3], expected[..]);
    assert_eq!((listed.len(), listed.last().map(|g| g.1)), (4, Some(false)));
    assert_eq!(marks(&report), 3);
    assert!(report.warnings.iter().any(|w| w.contains("start hidden")), "a widget can't be in its layer's group: {:?}", report.warnings);
}

/// A document with a bookmark, a link on a run of text, a link on a frame, and a button with a URL.
fn linked() -> Document {
    let (mut d, upper, _) = layered();
    d.bookmarks.push(Bookmark { name: "Start".into(), page: 0, children: Vec::new(), generated_by_toc: false });
    let story: StoryId = *d.stories.keys().next().unwrap();
    let frame = d.spreads[0].items.last().unwrap().id;
    for source in [HyperlinkSource::Text { story, start: 0, end: 5 }, HyperlinkSource::Item { id: frame }] {
        let id = d.alloc();
        d.hyperlinks.push(Hyperlink { id, name: "Site".into(), source, dest: HyperlinkDest::Url("https://example.com/site".into()), visible: false });
    }
    let mut it = Item::new(ItemId(d.alloc()), upper, Shape::Rectangle, shapes::rectangle(Rect::new(400.0, 100.0, 440.0, 140.0)));
    let go = ActionEntry { action: ButtonAction::GoToUrl { url: "https://example.com/button".into() }, enabled: true };
    it.button = Some(Button { events: vec![EventActions { event: ButtonEvent::ReleaseOrTap, actions: vec![go] }] });
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    d
}

#[test]
fn bookmarks_and_hyperlinks_are_left_out_on_their_own() {
    let d = linked();
    let shown = |report: &ExportReport| operators(report, |op, _| op == b"Tj" || op == b"TJ");
    for tagged in [false, true] {
        let opts = |bookmarks, hyperlinks| PdfOptions { bookmarks, hyperlinks, tagged, ..PdfOptions::default() };
        let (whole, all) = export(&d, opts(true, true));
        let (_, no_bookmarks) = export(&d, opts(false, true));
        let (unlinked, no_links) = export(&d, opts(true, false));
        assert!(all.contains("/Outlines") && !no_bookmarks.contains("/Outlines") && no_links.contains("/Outlines"));
        let sites = |text: &str| text.matches("example.com/site").count();
        assert!(sites(&all) >= 2 && sites(&all) == sites(&no_bookmarks));
        assert_eq!(sites(&no_links), 0);
        assert!(no_links.contains("example.com/button"), "a button's action isn't a hyperlink");
        assert!(shown(&whole) > 0 && shown(&unlinked) == shown(&whole), "the text stays");
        assert_eq!((link_elements(&whole) > 0, link_elements(&unlinked) > 0), (tagged, false), "a tagged link goes with its annotation");
    }
}

#[test]
fn guides_are_artifacts_over_the_pages_they_cross() {
    let mut d = Document::new(&NewDocument { pages: 2, facing_pages: false, ..NewDocument::default() });
    let layer = d.default_layer();
    d.add_text_frame(SpreadRef::Doc(0), Rect::new(72.0, 100.0, 300.0, 140.0), layer, "Words", ParaFormat::default()).unwrap();
    let line = |spread, y| LayoutGuideLine { spread, from: Point::new(0.0, y), to: Point::new(200.0, y), rgb: [255, 0, 0] };
    // The second line is far below the page.
    let guides = Arc::new(vec![line(0, 50.0), line(0, 50_123.0)]);
    let hairlines = |text: &str| text.matches("0.25 w").count();
    for tagged in [false, true] {
        let opts = |guides: &Arc<Vec<LayoutGuideLine>>, page| PdfOptions {
            tagged,
            layout_guides: guides.clone(),
            pages: Some(vec![page]),
            ..PdfOptions::default()
        };
        let artifacts = |text: &str| text.matches("/Artifact").count();
        let (without, plain) = export(&d, opts(&Default::default(), 0));
        let (with, text) = export(&d, opts(&guides, 0));
        assert_eq!((hairlines(&plain), hairlines(&text)), (0, 1));
        assert!(text.contains("0 50 m") && !text.contains("50123 m"), "only the line that crosses the page");
        assert_eq!(artifacts(&text) - artifacts(&plain), usize::from(tagged));
        assert_eq!(with.pages, without.pages);
        assert_eq!(hairlines(&export(&d, opts(&guides, 1)).1), 0, "not on another spread's page");
    }
    // In a CMYK file they are CMYK like every other colour.
    let output = designcraft_pdf::OutputSettings { conversion: designcraft_pdf::ColorConversion::Destination, ..Default::default() };
    let (_, rgb) = export(&d, PdfOptions { layout_guides: guides.clone(), ..PdfOptions::default() });
    let (_, cmyk) = export(&d, PdfOptions { layout_guides: guides, output, ..PdfOptions::default() });
    assert!(rgb.contains("1 0 0 RG") && !cmyk.contains("1 0 0 RG") && hairlines(&cmyk) == 1);
}
