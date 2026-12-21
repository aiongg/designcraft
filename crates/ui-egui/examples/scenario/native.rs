//! The app's native dialogs (file dialogs and message boxes) as scenarios see and answer them.
//! The in-process host shows none: what the app asks waits until a `native_answer` step answers it.

use craft_dialogs::{Answer, Kind, Message, MessageButtons, MessageLevel, MessageResult, Request};
use serde_json::{Value, json};

/// A waiting dialog as JSON: `{kind: "message", level, title, description, buttons}` or `{kind:
/// "open" | "openMany" | "folder" | "save", title, directory, fileName, filters}`.
pub fn describe(request: &Request) -> Value {
    match request {
        Request::Message(m) => json!({
            "kind": "message",
            "level": match m.level {
                MessageLevel::Info => "info",
                MessageLevel::Warning => "warning",
                MessageLevel::Error => "error",
            },
            "title": m.title,
            "description": m.description,
            "buttons": buttons(m),
        }),
        Request::File(d) => json!({
            "kind": match d.kind {
                Kind::Open { multiple: false } => "open",
                Kind::Open { multiple: true } => "openMany",
                Kind::Folder => "folder",
                Kind::Save => "save",
            },
            "title": d.title,
            "directory": d.directory.as_ref().map(|p| p.to_string_lossy()),
            "fileName": d.file_name,
            "filters": d.filters.iter().map(|f| json!({"name": f.name, "extensions": f.extensions})).collect::<Vec<_>>(),
        }),
    }
}

/// The button labels in the order the box shows them.
fn buttons(m: &Message) -> Vec<String> {
    let s = |v: &[&str]| v.iter().map(|b| b.to_string()).collect();
    match &m.buttons {
        MessageButtons::Ok => s(&["OK"]),
        MessageButtons::OkCancel => s(&["OK", "Cancel"]),
        MessageButtons::YesNo => s(&["Yes", "No"]),
        MessageButtons::YesNoCancel => s(&["Yes", "No", "Cancel"]),
        MessageButtons::OkCustom(a) => vec![a.clone()],
        MessageButtons::OkCancelCustom(a, b) => vec![a.clone(), b.clone()],
        MessageButtons::YesNoCancelCustom(a, b, c) => vec![a.clone(), b.clone(), c.clone()],
    }
}

/// What `arg` answers to `request`: a message box takes a button label (any letter case); a file
/// dialog takes `{ path }` (`{ paths = [...] }` for one that takes several) or `"Cancel"`.
pub fn answer(request: &Request, arg: &Value) -> Result<Answer, String> {
    match request {
        Request::Message(m) => {
            let label = arg.as_str().ok_or_else(|| format!("a button label for the message box \"{}\"", m.title))?;
            let offered = buttons(m);
            let Some(button) = offered.iter().find(|b| b.eq_ignore_ascii_case(label)) else {
                return Err(format!("no button \"{label}\" in the message box \"{}\" (it has {offered:?})", m.title));
            };
            // A custom button answers with its label; the plain ones with their own result.
            let custom =
                matches!(m.buttons, MessageButtons::OkCustom(_) | MessageButtons::OkCancelCustom(..) | MessageButtons::YesNoCancelCustom(..));
            Ok(Answer::Message(match button.as_str() {
                _ if custom => MessageResult::Custom(button.clone()),
                "OK" => MessageResult::Ok,
                "Yes" => MessageResult::Yes,
                "No" => MessageResult::No,
                _ => MessageResult::Cancel,
            }))
        }
        Request::File(d) => {
            if arg.as_str().is_some_and(|s| s.eq_ignore_ascii_case("cancel")) {
                return Ok(Answer::Cancelled);
            }
            let paths: Vec<std::path::PathBuf> = match (arg.get("path").and_then(Value::as_str), arg.get("paths").and_then(Value::as_array)) {
                (Some(p), None) => vec![p.into()],
                (None, Some(list)) => list.iter().map(|p| p.as_str().map(Into::into).ok_or("paths = [\"…\", …]")).collect::<Result<_, _>>()?,
                _ => return Err("a file dialog takes { path = \"…\" }, { paths = [\"…\", …] } or \"Cancel\"".into()),
            };
            match d.kind {
                Kind::Save => match <[_; 1]>::try_from(paths) {
                    Ok([path]) => Ok(Answer::Saved { path, filter: None }),
                    Err(_) => Err("a Save dialog takes one path".into()),
                },
                Kind::Open { multiple: false } | Kind::Folder if paths.len() != 1 => Err("this dialog takes one path".into()),
                _ if paths.is_empty() => Err("at least one path".into()),
                _ => Ok(Answer::Paths(paths)),
            }
        }
    }
}
