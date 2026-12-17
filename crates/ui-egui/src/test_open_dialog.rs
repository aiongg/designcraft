//! Test only (branch dialog-viewport-mac-test, never merges): opens the dialog named in `DC_TEST_OPEN_DIALOG` a short
//! while after start-up, so a dialog's own window can be checked without the control channel, which keeps dialogs in
//! the main window.

use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

use crate::DesignApp;

const AT_FRAME: u32 = 40;
static FRAMES: AtomicU32 = AtomicU32::new(0);

pub(crate) fn tick(app: &mut DesignApp, ctx: &egui::Context) {
    let Some(name) = std::env::var_os("DC_TEST_OPEN_DIALOG") else { return };
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    if n > AT_FRAME {
        return;
    }
    ctx.request_repaint();
    if n != AT_FRAME {
        return;
    }
    let activate = |app: &mut DesignApp, id: &str| crate::menus::activate(app, id, &Value::Null);
    match name.to_str().unwrap_or("") {
        "about" => {
            let _ = app.run("help.about", json!({}));
        }
        "goto" => activate(app, "view.goToPage"),
        "prefs" => activate(app, "app.preferences"),
        "find" => activate(app, "app.findChange"),
        "findformat" => {
            activate(app, "app.findChange");
            if let Some(d) = app.ui.dialog.as_mut() {
                d.fields.insert("formatEdit".into(), json!({"for": "find", "section": "style"}));
            }
        }
        "section" => activate(app, "layout.section"),
        "close" => {
            let _ = app.run("frame.create", json!({"rect": [0, 0, 100, 100]}));
            activate(app, "file.close");
        }
        other => eprintln!("DC_TEST_OPEN_DIALOG: unknown dialog {other:?}"),
    }
}
