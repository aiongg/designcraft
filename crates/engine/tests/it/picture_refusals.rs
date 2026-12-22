//! Every command that takes a picture gives the same reason for one DesignCraft can't open.

use designcraft_engine::{Session, cmd::base64_encode};
use serde_json::json;

#[test]
fn every_way_in_says_a_heic_named_jpg_is_not_opened() {
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
    let file = json!({"base64": base64_encode(heic), "name": "x.jpg"});
    let refusal = format!("x.jpg: {}", designcraft_render::heif_refusal(heic).unwrap());
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    for (command, params) in [
        ("file.place", file.clone()),
        ("place.load", file.clone()),
        ("place.load", json!({"files": [file.clone()]})),
        ("edit.pasteImage", file.clone()),
    ] {
        let e = s.execute(command, &params).unwrap_err().to_string();
        assert!(e.contains(&refusal), "{command}: {e}");
    }
    assert!(s.doc().unwrap().doc.assets.is_empty() && s.loaded.is_none(), "nothing is placed");
}
