use super::*;

/// A document with a text frame and an image whose file has gone, in a temporary folder.
fn app_with_missing_link(dir: &std::path::Path) -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"title": "Packed"})).unwrap();
    app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "Hello"})).unwrap();
    let png = designcraft_render::Rendered { width: 4, height: 3, pixels: [30, 90, 180, 255].repeat(12) }.to_png();
    let img = dir.join("gone.png");
    std::fs::write(&img, &png).unwrap();
    app.run("file.place", json!({"path": img.to_string_lossy(), "x": 40, "y": 260, "width": 40})).unwrap();
    std::fs::remove_file(&img).unwrap();
    app
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("dc-package-dialog-{tag}-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Packaging that fails (here, into a folder under a file) keeps the dialog open with its
/// options, and the status line says why. Without a document there's nothing to open.
#[test]
fn a_failed_package_keeps_the_dialog_open() {
    let dir = temp_dir("fails");
    let mut app = app_with_missing_link(&dir);
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    let picked = blocker.join("Packed Folder").to_string_lossy().to_string();
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(picked.clone())));
    open(&mut app).unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("pdf".into(), json!(true));
    crate::dialogs::confirm(&mut app).unwrap();
    // The folder is chosen on a later frame; packaging into it fails then.
    app.settle_dialogs();
    let d = app.ui.dialog.as_ref().expect("the dialog opens again");
    assert_eq!((d.id.as_str(), d.b("pdf")), (ID, true), "with its options");
    assert!(!app.ui.status.is_empty());
    app.run("file.close", json!({})).unwrap();
    app.ui.dialog = None;
    assert!(app.run("app.packageDialog", json!({})).is_err());
    assert!(app.ui.dialog.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A style the font's family lacks counts as missing, as `file.package` counts it.
#[test]
fn a_missing_font_style_is_a_missing_font() {
    assert_eq!(font_status(&json!({"missing": true})), "missing");
    assert_eq!(font_status(&json!({"missing": false, "styleMissing": true})), "missing");
    assert_eq!(font_status(&json!({"missing": false, "matchStatus": "styleSubstitute"})), "substituted");
    assert_eq!(font_status(&json!({"missing": false})), "ok");
}

/// The package is of the document the dialog summarised: when another document became active
/// meanwhile, Package… and Continue refuse, and nothing is written.
#[test]
fn package_refuses_when_the_active_document_changed() {
    let dir = temp_dir("switched");
    let mut app = app_with_missing_link(&dir);
    let out = dir.join("Packed Folder");
    let picked = out.to_string_lossy().to_string();
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(picked.clone())));
    open(&mut app).unwrap();
    let d = app.ui.dialog.take().unwrap();
    app.run("file.new", json!({"title": "Other"})).unwrap();
    assert!(confirm(&mut app, &d).is_err());
    let ins = Dialog::new(INSTRUCTIONS, json!({"idml": true, "pdf": false, "doc": d.fields["doc"]}));
    assert!(confirm_instructions(&mut app, &ins).is_err());
    assert!(!out.exists(), "nothing packaged");
    std::fs::remove_dir_all(dir).unwrap();
}
