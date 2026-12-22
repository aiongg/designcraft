//! Placing a HEIC/HEIF photo (feature `heif`). The files are `craft_heif::testdata`'s synthetic ones.

use craft_heif::testdata::{Prop, Spec, build};
use designcraft_engine::{
    Session,
    cmd::{base64_decode, base64_encode},
};
use serde_json::json;

/// A photo stored on its side places upright, stays the HEIC in the document, and goes into IDML,
/// whose readers rarely open HEIC, as an upright PNG.
#[test]
fn a_heic_places_upright_and_exports_to_idml_as_png() {
    let photo = build(&Spec { props: vec![Prop::Irot(1)], ..Spec::new(64, 32, &|x, _| [if x < 32 { 40 } else { 200 }, 128, 128]) });
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(&photo), "name": "photo.heic", "x": 0, "y": 0})).unwrap();
    let placed = s.doc().unwrap().doc.assets.values().find(|a| a.name == "photo.heic").unwrap().clone();
    assert_eq!((placed.mime.as_str(), placed.pixels), ("image/heic", Some((32, 64))));
    assert_eq!(*placed.data.load().unwrap(), photo);

    let out = s.execute("file.exportIdml", &json!({})).unwrap();
    assert!(out["warnings"].to_string().contains("PNG"), "{out}");
    let back = designcraft_idml::import_idml(&base64_decode(out["base64"].as_str().unwrap())).unwrap();
    let png = back.assets.values().find(|a| a.mime == "image/png").unwrap().data.load().unwrap();
    let shown = designcraft_images::decode_rgba(&png).unwrap();
    assert_eq!(shown.dimensions(), (32, 64));
    // A quarter turn counter-clockwise takes the light right half to the top.
    assert!(shown.get_pixel(16, 8)[0] > shown.get_pixel(16, 56)[0]);
}
