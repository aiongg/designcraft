use std::cell::Cell;

use craft_psd::{LayerSpec, PixelData, PsdBuilder, PsdFile};
use designcraft_doc::{Document, ImportOptions, Proxy};

use super::*;
use crate::images::tests::{linked, page_with_linked_image, png_bytes, settled_colour};
use crate::{RenderOptions, import_preview};

const BLUE: [u8; 3] = [0, 0, 255];
const MAGENTA: [u8; 3] = [255, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
/// The merged picture of every file here, so that it is told apart from the layers.
const MERGED: [u8; 3] = [255, 255, 0];
const PROXY: [u8; 3] = [255, 0, 0];

/// A file whose layer Top covers its layer Bottom, of colour `bottom`.
fn two_layers(bottom: [u8; 3]) -> Vec<u8> {
    let solid = |[r, g, b]: [u8; 3]| PixelData::Rgba8([r, g, b, 255].repeat(16));
    let mut file = PsdBuilder::new(4, 4);
    file.push_layer(LayerSpec::new("Bottom", 0, 0, 4, 4, solid(bottom)));
    file.push_layer(LayerSpec::new("Top", 0, 0, 4, 4, solid(GREEN)));
    file.composite(solid(MERGED));
    file.to_bytes().unwrap()
}

/// `bytes` as a file in the Lab mode, which isn't drawn from layers.
fn lab(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes[25] = 9;
    bytes
}

fn top() -> Vec<String> {
    vec!["Top".to_string()]
}

/// A page with the linked PSD `data` drawn over its middle, with a choice of layers.
fn page(path: &str, data: AssetData, hidden: Option<Vec<String>>) -> Document {
    let [r, g, b] = PROXY;
    let proxy = Proxy { mime: "image/png".into(), pixels: (128, 128), data: AssetData::embedded(png_bytes(128, 128, [r, g, b, 255])) };
    let mut d = page_with_linked_image(path, data, proxy);
    let asset = *d.assets.keys().next().unwrap();
    let asset = Arc::make_mut(d.assets.get_mut(&asset).unwrap());
    (asset.name, asset.mime) = (path.to_string(), "image/vnd.adobe.photoshop".to_string());
    let item = d.spreads.iter().flat_map(|s| &s.items).next().unwrap().id;
    let item = d.item_mut(item).unwrap();
    item.pdf_layer_override = hidden.is_some();
    item.pdf_hidden_layers = hidden.unwrap_or_default();
    d
}

/// The colour in the middle of the image after one render.
fn drawn(d: &Document, opts: &RenderOptions) -> [u8; 3] {
    let mut r = crate::Renderer::new();
    r.threads = 0;
    let [r, g, b, _] = r.render_page(d, &crate::Cache::new(), 0, 1.0, false, opts).unwrap().pixel(150, 150);
    [r, g, b]
}

/// A choice shows its layers and never the preview or the merged picture on the way. The merged
/// picture shows for the choice the file was saved with, and for a file that can't be drawn from its
/// layers, which is noted once.
#[test]
fn the_canvas_draws_the_chosen_layers_or_the_saved_picture() {
    let bytes = two_layers(BLUE);
    let odd = lab(bytes.clone());
    let at_once = RenderOptions::default();
    for defer in [false, true] {
        // Proxies: a preview large enough doesn't stand in for a choice.
        let opts = RenderOptions { defer_images: defer, proxies: true, ..Default::default() };
        let placed = |what: &str, bytes: &[u8], hidden: Option<Vec<String>>| {
            let path = format!("mem:/{what}-{defer}.psd");
            let data = linked::file(&path, Some(bytes.to_vec()), bytes.len() as u64);
            page(&path, data, hidden)
        };
        let chosen = placed("chosen", &bytes, Some(top()));
        let first = drawn(&chosen, &opts);
        assert!(first != MERGED && first != PROXY, "defer {defer}: {first:?}");
        assert_eq!(settled_colour(&chosen, 1.0, &opts, BLUE), BLUE, "defer {defer}");

        let opts = RenderOptions { proxies: false, ..opts };
        assert_eq!(settled_colour(&placed("as-saved", &bytes, Some(Vec::new())), 1.0, &opts, MERGED), MERGED, "defer {defer}: as saved");

        let plain = drawn(&placed("odd-plain", &odd, None), &at_once);
        let odd = placed("odd", &odd, Some(top()));
        assert_eq!(settled_colour(&odd, 1.0, &opts, plain), plain, "defer {defer}: not drawn from layers");
        let notes = take_layer_notes();
        assert_eq!(notes, [(format!("mem:/odd-{defer}.psd"), LayerProblem::Unsupported)]);
        assert_eq!(drawn(&odd, &opts), plain);
        assert!(take_layer_notes().is_empty(), "told once");

        let missing = page("mem:/no-such.psd", linked::file("mem:/no-such.psd", None, 100), Some(top()));
        assert_eq!(settled_colour(&missing, 1.0, &opts, PROXY), PROXY, "defer {defer}: the preview of a missing file");
    }
}

/// The colour an export gets.
fn exported(data: &AssetData, hidden: &[String]) -> Option<[u8; 3]> {
    let PictureLayers::Drawn { data, approximated: 0, unreadable: 0 } = picture_layers(data, hidden) else { return None };
    let picture = PsdFile::from_bytes(&data.load().unwrap()).unwrap().composite_rgba8().unwrap();
    picture.data.first_chunk::<3>().copied()
}

/// A copy belongs to the bytes it was drawn from: after the file changed, the new file's layers show,
/// also when it was rewritten so that nothing but its bytes tells.
#[test]
fn an_updated_file_is_drawn_from_its_own_layers() {
    let (old, new) = (two_layers(BLUE), two_layers(MAGENTA));
    let len = old.len() as u64;
    assert_eq!(new.len() as u64, len);
    for defer in [false, true] {
        let opts = RenderOptions { defer_images: defer, ..Default::default() };
        let path = format!("mem:/updated-{defer}.psd");
        let mut d = page(&path, linked::file(&path, Some(old.clone()), len), Some(top()));
        assert_eq!(settled_colour(&d, 1.0, &opts, BLUE), BLUE, "defer {defer}");
        // As a link is updated: the same asset with a new version of its bytes.
        for asset in d.assets.values_mut() {
            Arc::make_mut(asset).data = linked::file(&path, Some(new.clone()), len);
        }
        assert_eq!(settled_colour(&d, 1.0, &opts, MAGENTA), MAGENTA, "defer {defer}: after the update");
    }

    let data = linked::file("mem:/rewritten.psd", Some(old), len);
    assert_eq!(exported(&data, &top()), Some(BLUE));
    linked::put("mem:/rewritten.psd", new);
    data.evict();
    assert_eq!(exported(&data, &top()), Some(MAGENTA));
}

/// An export uses what the canvas has, and tries again where the canvas ran out of time.
#[test]
fn an_export_shares_the_copies_of_the_canvas() {
    let bytes = Arc::new(two_layers(BLUE));
    let data = AssetData::embedded(Arc::clone(&bytes));
    let key = || (data.key(), top());
    remember(key(), job_key(bytes.as_slice()), Err(NoVariant::Stored(LayerProblem::TooLong)));
    assert_eq!(exported(&data, &top()), Some(BLUE));
    let Found::Ready(copy, _) = find(&key()) else { panic!("the copy is remembered") };
    let PictureLayers::Drawn { data: again, .. } = picture_layers(&data, &top()) else { panic!("drawn") };
    assert_eq!(again.key(), copy.key());

    let odd = AssetData::embedded(lab(two_layers(BLUE)));
    assert!(matches!(picture_layers(&odd, &top()), PictureLayers::Stored(LayerProblem::Unsupported)));
    for (data, hidden) in [(&data, Vec::new()), (&AssetData::embedded(png_bytes(4, 4, [0; 4])), top())] {
        assert!(matches!(picture_layers(data, &hidden), PictureLayers::AsSaved));
    }
}

/// A preview that isn't wanted any more ends, also while it waits for its turn, and is told from one
/// that takes too long. Whatever ends a drawing, the next one gets the turn.
#[test]
fn a_drawing_that_ends_early_shows_the_saved_picture_and_gives_its_turn_back() {
    let bytes = two_layers(BLUE);
    let preview = |bytes: &[u8], stop: &dyn Fn() -> bool| {
        let shown = import_preview(bytes, 0, 64, &ImportOptions::STORED, Some(&top()), stop).unwrap();
        let [r, g, b, _] = shown.picture.pixel(1, 1);
        ([r, g, b], shown.problem, shown.cancelled)
    };
    assert_eq!(preview(&bytes, &|| false), (BLUE, None, false));
    let asked = Cell::new(0);
    let ask = || {
        asked.set(asked.get() + 1);
        asked.get()
    };
    {
        let _another = Turn::take(&|| false).unwrap();
        assert_eq!(preview(&bytes, &|| ask() > 2), (MERGED, None, true), "while another draws");
    }
    let (_, problem, cancelled) = preview(&lab(bytes.clone()), &|| false);
    assert_eq!((problem, cancelled), (Some(LayerProblem::Unsupported), false));

    let limited = |limit: Duration, stop: &dyn Fn() -> bool| draw(|| LayeredPicture::read(&bytes), &top(), limit, stop).map(|_| ()).err();
    let stored = |problem| Some(Undrawn::No(NoVariant::Stored(problem)));
    assert_eq!(limited(Duration::ZERO, &|| false), stored(LayerProblem::TooLong));
    asked.set(0);
    let fault = || {
        assert!(ask() < 3, "a fault while drawing");
        false
    };
    assert_eq!(limited(SCREEN_LIMIT, &fault), stored(LayerProblem::Damaged));
    assert_eq!(limited(SCREEN_LIMIT, &|| false), None);
}
