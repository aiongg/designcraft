use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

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

/// Once the canvas has drawn `d`, it shows `want`, and so does a render that waits for its images.
fn shows(d: &Document, proxies: bool, want: [u8; 3], what: &str) {
    let canvas = RenderOptions { defer_images: true, proxies, ..Default::default() };
    assert_eq!(settled_colour(d, 1.0, &canvas, want), want, "{what}");
    assert_eq!(drawn(d, &RenderOptions { defer_images: false, ..canvas }), want, "{what}, waiting for images");
}

/// A choice shows its layers and never the preview or the merged picture on the way. The merged
/// picture shows for the choice the file was saved with, and for a file that can't be drawn from its
/// layers, which is noted once. So does the preview of a missing file, until that is back.
#[test]
fn a_render_shows_the_chosen_layers_or_says_what_stands_in() {
    let bytes = two_layers(BLUE);
    let odd = lab(bytes.clone());
    let placed = |what: &str, bytes: Option<&Vec<u8>>, hidden: Option<Vec<String>>| {
        let path = format!("mem:/{what}.psd");
        page(&path, linked::file(&path, bytes.cloned(), bytes.map_or(100, |b| b.len() as u64)), hidden)
    };
    let chosen = placed("chosen", Some(&bytes), Some(top()));
    for defer_images in [false, true] {
        // Proxies: a preview large enough doesn't stand in for a choice.
        let first = drawn(&chosen, &RenderOptions { defer_images, proxies: true, ..Default::default() });
        assert!(first != MERGED && first != PROXY, "defer {defer_images}: {first:?}");
    }
    shows(&chosen, true, BLUE, "chosen");
    shows(&placed("as-saved", Some(&bytes), Some(Vec::new())), false, MERGED, "as saved");

    let plain = drawn(&placed("odd-plain", Some(&odd), None), &RenderOptions::default());
    let odd = placed("odd", Some(&odd), Some(top()));
    shows(&odd, false, plain, "not drawn from layers");
    assert_eq!(take_layer_notes(), [("mem:/odd.psd".to_string(), LayerProblem::Unsupported)]);
    assert_eq!(drawn(&odd, &RenderOptions::default()), plain);
    assert!(take_layer_notes().is_empty(), "told once");

    let missing = placed("no-such", None, Some(top()));
    assert_eq!(drawn(&missing, &RenderOptions::default()), PROXY, "the preview of a missing file, at once");
    shows(&missing, false, PROXY, "the preview of a missing file");
    assert_eq!(take_layer_notes(), [("mem:/no-such.psd".to_string(), LayerProblem::Missing)]);
    linked::put("mem:/no-such.psd", bytes);
    designcraft_doc::asset_data::links_changed();
    shows(&missing, false, BLUE, "the file is back");
    assert!(take_layer_notes().is_empty());
}

/// A render that waits for its images neither waits for the turn nor draws layers: it says that they
/// don't show, and shows them once someone else has drawn them.
#[test]
fn a_waiting_render_leaves_the_layers_to_others() {
    let data = AssetData::embedded(two_layers(BLUE));
    let d = page("waiting.psd", data.clone(), Some(top()));
    // On a thread of its own, so that a render that does wait fails the test and doesn't hang it.
    let rendered = || {
        let ((done, result), d) = (std::sync::mpsc::channel(), d.clone());
        std::thread::spawn(move || {
            let mut r = crate::Renderer::new();
            r.threads = 0;
            let [red, green, blue, _] =
                r.render_page(&d, &crate::Cache::new(), 0, 1.0, false, &RenderOptions::default()).unwrap().pixel(150, 150);
            let _ = done.send(([red, green, blue], r.layers_not_shown().to_vec()));
        });
        result.recv_timeout(Duration::from_secs(60)).expect("the render waits for the turn")
    };
    {
        let _another = Turn::take(&|| false).unwrap();
        let (colour, not_shown) = rendered();
        assert!(![BLUE, MERGED, PROXY].contains(&colour), "{colour:?}");
        assert_eq!(not_shown, [LayersNotShown { name: "waiting.psd".into(), problem: None }]);
    }
    assert_ne!(rendered().0, BLUE);
    assert!(matches!(find(&(data.key(), top())), Found::Unknown), "nothing was drawn");
    let made = picture_layers(&data, &top(), &|| false);
    assert!(matches!(made, PictureLayers::Drawn { .. }));
    assert_eq!(rendered(), (BLUE, Vec::new()));
}

/// The colour an export gets.
fn exported(data: &AssetData, hidden: &[String]) -> Option<[u8; 3]> {
    let PictureLayers::Drawn { data, approximated: 0, unreadable: 0 } = picture_layers(data, hidden, &|| false) else { return None };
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
    let path = "mem:/updated.psd";
    let mut d = page(path, linked::file(path, Some(old.clone()), len), Some(top()));
    shows(&d, false, BLUE, "as placed");
    // As a link is updated: the same asset with a new version of its bytes.
    for asset in d.assets.values_mut() {
        Arc::make_mut(asset).data = linked::file(path, Some(new.clone()), len);
    }
    let first = drawn(&d, &RenderOptions::default());
    assert!(![BLUE, MERGED].contains(&first), "before the new file is drawn: {first:?}");
    shows(&d, false, MAGENTA, "after the update");

    let data = linked::file("mem:/rewritten.psd", Some(old), len);
    assert_eq!(exported(&data, &top()), Some(BLUE));
    linked::put("mem:/rewritten.psd", new);
    data.evict();
    assert_eq!(exported(&data, &top()), Some(MAGENTA));
}

/// An export uses what the canvas has, and tries again where the canvas ran out of time, but not where
/// an export did.
#[test]
fn an_export_shares_the_copies_of_the_canvas() {
    let export = |data: &AssetData, hidden: &[String]| picture_layers(data, hidden, &|| false);
    let bytes = Arc::new(two_layers(BLUE));
    let data = AssetData::embedded(Arc::clone(&bytes));
    let key = || (data.key(), top());
    let gave_up = |after| remember(key(), job_key(bytes.as_slice()), Err(NoVariant::TooLong(after)));
    gave_up(EXPORT_LIMIT);
    assert!(matches!(export(&data, &top()), PictureLayers::Stored(LayerProblem::TooLong)));
    gave_up(SCREEN_LIMIT);
    assert_eq!(exported(&data, &top()), Some(BLUE));
    let Found::Ready(copy, _) = find(&key()) else { panic!("the copy is remembered") };
    let PictureLayers::Drawn { data: again, .. } = export(&data, &top()) else { panic!("drawn") };
    assert_eq!(again.key(), copy.key());

    let odd = AssetData::embedded(lab(two_layers(BLUE)));
    assert!(matches!(export(&odd, &top()), PictureLayers::Stored(LayerProblem::Unsupported)));
    for (data, hidden) in [(&data, Vec::new()), (&AssetData::embedded(png_bytes(4, 4, [0; 4])), top())] {
        assert!(matches!(export(data, &hidden), PictureLayers::AsSaved));
    }
    let missing = linked::file("mem:/not-exported.psd", None, 100);
    assert!(matches!(export(&missing, &top()), PictureLayers::Stored(LayerProblem::Missing)));
}

/// An export that waits for its turn can be stopped, which says nothing of the picture, and takes what
/// the drawing before it found for the same choice.
#[test]
fn an_export_looks_again_once_it_has_the_turn() {
    let bytes = Arc::new(two_layers(BLUE));
    let data = AssetData::embedded(Arc::clone(&bytes));
    let key = || (data.key(), top());
    let turn = Turn::take(&|| false).unwrap();
    assert!(matches!(picture_layers(&data, &top(), &|| true), PictureLayers::Cancelled));
    assert!(matches!(find(&key()), Found::Unknown));
    let waits = AtomicBool::new(false);
    let ask = || {
        waits.store(true, Ordering::Release);
        false
    };
    std::thread::scope(|s| {
        let second = s.spawn(|| picture_layers(&data, &top(), &ask));
        while !waits.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        remember(key(), job_key(bytes.as_slice()), Err(NoVariant::Stored(LayerProblem::Damaged)));
        drop(turn);
        assert!(matches!(second.join().unwrap(), PictureLayers::Stored(LayerProblem::Damaged)), "not drawn again");
    });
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

    let limited = |limit: Duration, stop: &dyn Fn() -> bool| draw(|| LayeredPicture::read(&bytes), &top(), limit, stop, || true).0.err();
    let stored = |problem| Some(Undrawn::No(NoVariant::Stored(problem)));
    assert_eq!(limited(Duration::ZERO, &|| false), Some(Undrawn::No(NoVariant::TooLong(Duration::ZERO))));
    asked.set(0);
    let fault = || {
        assert!(ask() < 3, "a fault while drawing");
        false
    };
    assert_eq!(limited(SCREEN_LIMIT, &fault), stored(LayerProblem::Damaged));
    assert_eq!(limited(SCREEN_LIMIT, &|| false), None);
}
