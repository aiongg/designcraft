//! The window's commands for linked content and the conveyor: those that open a dialog or a panel.

use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::{content_options, load_conveyor, style_mapping};
use crate::i18n::tr;

/// Whether the command `id` can do something now; `None` when it isn't one of these.
pub(crate) fn available(app: &DesignApp, id: &str) -> Option<bool> {
    let document = app.session.active();
    Some(match id {
        "app.contentConveyor" => true,
        "app.collectSelection" => designcraft_engine::find_command("content.placeAndLink").is_some_and(|c| (c.enabled)(&app.session).is_ok()),
        "app.loadConveyor" | "app.customStyleMapping" => document.is_some(),
        "app.linkOptions" => document.is_none() || !content_options::targets(app).is_empty(),
        _ => return None,
    })
}

pub(crate) fn run(app: &mut DesignApp, id: &str, p: &Value) -> Result<Value, String> {
    match id {
        "app.contentConveyor" => {
            crate::panels::conveyor::bring_up(app);
            Ok(Value::Null)
        }
        "app.collectSelection" if available(app, id) != Some(true) => {
            let why = if app.session.active().is_none() { "Open a document first" } else { designcraft_engine::cmd::NOTHING_TO_LINK };
            Err(tr(&app.ui.language, why).to_owned())
        }
        "app.collectSelection" => app.run("conveyor.collect", json!({})),
        "app.loadConveyor" => load_conveyor::open(app),
        "app.linkOptions" => content_options::open(app, p),
        _ => style_mapping::open(app, p),
    }
}
