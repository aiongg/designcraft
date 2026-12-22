use designcraft_mcp::{Backend, Headless};
use serde_json::json;

/// The client goes as soon as it has the job's number: the headless session ends with the export, not before it.
#[test]
fn a_headless_session_ends_after_its_exports() {
    let dir = std::env::temp_dir().join(format!("dc-mcp-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.pdf");
    let mut session = Headless::with_document();
    let export = json!({"command": "file.export", "params": {"format": "pdf", "path": path, "background": true}});
    assert!(session.call("engine.execute", export).unwrap()["job"].is_u64());
    drop(session);
    let written = path.exists();
    std::fs::remove_dir_all(&dir).ok();
    assert!(written);
}
