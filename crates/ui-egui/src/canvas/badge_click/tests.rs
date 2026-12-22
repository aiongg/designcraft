//! What a click on a link badge says.

use super::*;

/// A PDF without layers, `width` points wide.
fn pdf(width: u32) -> Vec<u8> {
    let mut s = designcraft_engine::Session::new();
    s.execute("file.new", &json!({"width": width, "height": 100, "facingPages": false})).unwrap();
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap())
}

/// The new version of the file can't keep the layers the frame hides: Update Link says so in the panel, and a click on the
/// badge runs the same update.
#[test]
fn a_badge_click_shows_the_warnings_of_its_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.pdf");
    let changed = || {
        std::fs::write(&path, pdf(200)).unwrap();
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("file.place", json!({"path": path.to_string_lossy()})).unwrap();
        let (item, asset) = (ItemId(r["id"].as_u64().unwrap()), AssetId(r["asset"].as_u64().unwrap()));
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        doc.item_mut(item).unwrap().pdf_hidden_layers = vec!["Red".into()];
        std::fs::write(&path, pdf(1000)).unwrap();
        (app, item, asset)
    };
    let (mut app, _, asset) = changed();
    let r = app.run("links.update", json!({"assets": [asset.0]})).unwrap();
    assert!(r["updated"] == 1 && r["warnings"][0].as_str().is_some_and(|w| w.contains("layers")), "the update warns: {r}");

    let (mut app, item, asset) = changed();
    let doc = app.session.active().unwrap().uid;
    let of = Marked { asset, item, slot: SpreadRef::Doc(0), clickable: true };
    act(&mut app, Hit { doc, kind: LinkBadge::Modified, of });
    assert!(app.ui.status.contains("layers"), "{}", app.ui.status);
    assert_eq!(app.ui.status_announce.as_ref(), Some(&app.ui.status), "a screen reader says it");
}
