//! Passwords in command params. They are kept nowhere: what records or shows params goes through [`without_passwords`],
//! which leaves a mark in a password's place. A command refuses params that hold the mark, so a recorded export never
//! runs again without the protection it had.

use serde_json::{Value, json};

use crate::{EngineError, Result};

/// The key of the object that stands where a password was.
const REMOVED: &str = "passwordRemoved";

/// Params whose keys are the names of styles, which may contain any word; `map` is `styleMap` in the import dialog.
const KEYED_BY_NAME: [&str; 3] = ["styleMap", "conflictsFor", "map"];

/// Whether what stands under `key` is a password: params and dialog fields are named in one word (`openPassword`), so a
/// key with a space or another sign in it is a name the user gave something.
pub(crate) fn names_password(key: &str) -> bool {
    key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && key.to_ascii_lowercase().contains("password")
}

/// `value` with a mark in place of its passwords: whatever stands under a key that names a password, at any depth. True
/// and false stay (whether one is asked for), and so do null and empty text, which are no password.
pub fn without_passwords(value: &Value) -> Value {
    let kept = |v: &Value| v.is_boolean() || v.is_null() || v.as_str() == Some("");
    match value {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| {
                let v = if KEYED_BY_NAME.contains(&k.as_str()) {
                    v.clone()
                } else if names_password(k) && !kept(v) {
                    json!({REMOVED: true})
                } else {
                    without_passwords(v)
                };
                (k.clone(), v)
            })
            .collect(),
        Value::Array(a) => a.iter().map(without_passwords).collect(),
        v => v.clone(),
    }
}

/// Whether `value` holds the mark. Every command's params are asked, so it allocates nothing.
fn holds_mark(value: &Value) -> bool {
    match value {
        Value::Object(o) => o.get(REMOVED).is_some_and(|v| *v == true) || o.values().any(holds_mark),
        Value::Array(a) => a.iter().any(holds_mark),
        _ => false,
    }
}

/// Where `value` holds the mark of [`without_passwords`]: the keys down to it (`security.openPassword`).
pub fn removed_password(value: &Value) -> Option<String> {
    if !holds_mark(value) {
        return None;
    }
    let mut path = Vec::new();
    let mut at = value;
    loop {
        let (key, inner) = match at {
            Value::Object(o) if o.get(REMOVED).is_none_or(|v| *v != true) => o.iter().find(|(_, v)| holds_mark(v)).map(|(k, v)| (k.clone(), v))?,
            Value::Array(a) => a.iter().enumerate().find(|(_, v)| holds_mark(v)).map(|(i, v)| (i.to_string(), v))?,
            _ => return Some(path.join(".")),
        };
        path.push(key);
        at = inner;
    }
}

/// Where `params` have a key that names a password outside the object `security`: the keys down to it.
fn misplaced(params: &Value) -> Option<String> {
    fn at(value: &Value, top: bool) -> Option<String> {
        match value {
            Value::Object(o) => o
                .iter()
                .filter(|(k, _)| !(top && k.as_str() == "security"))
                .find_map(|(k, v)| if names_password(k) { Some(k.clone()) } else { at(v, false).map(|rest| format!("{k}.{rest}")) }),
            Value::Array(a) => a.iter().enumerate().find_map(|(i, v)| at(v, false).map(|rest| format!("{i}.{rest}"))),
            _ => None,
        }
    }
    at(params, true)
}

/// Refuses params of command `id`, which takes passwords in `security`, that have one anywhere else: passed over, it
/// would leave the file open. The refusal quotes no value.
pub(crate) fn refuse_misplaced(id: &str, params: &Value) -> Result<()> {
    let Some(key) = misplaced(params) else { return Ok(()) };
    let msg = format!("`{key}`: passwords go in `security` (openPassword, permissionsPassword)");
    Err(EngineError::BadParams { cmd: id.into(), msg })
}

/// Refuses params of command `id` that were recorded without a password they had.
pub(crate) fn refuse_removed(id: &str, params: &Value) -> Result<()> {
    removed_password(params).map_or(Ok(()), |key| Err(EngineError::BadParams { cmd: id.into(), msg: give_again(&key) }))
}

/// What to tell someone who uses params with the mark at `key`.
pub fn give_again(key: &str) -> String {
    format!("`{key}`: the password was not recorded, give it again")
}

/// `params` as the journal keeps them for command `id`. A script's own params are inside its text.
pub(crate) fn recorded(id: &str, params: &Value) -> Value {
    let mut kept = without_passwords(params);
    if id == "script.run"
        && let Some(text) = params.get("text").and_then(Value::as_str)
        && let Some(clean) = script_without_passwords(text)
    {
        kept["text"] = json!(clean);
    }
    kept
}

/// The script `text` with marks for its passwords, as a JSON array of steps; `None` when it has none.
fn script_without_passwords(text: &str) -> Option<String> {
    let steps = crate::script::parse(text).ok()?;
    let clean: Vec<Value> = steps.iter().map(|s| recorded(&s.command, &s.params)).collect();
    if steps.iter().zip(&clean).all(|(step, clean)| step.params == *clean) {
        return None;
    }
    let steps: Vec<Value> = steps.iter().zip(clean).map(|(step, params)| json!({"command": step.command, "params": params})).collect();
    Some(Value::Array(steps).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    /// No type of value under a password's key is kept, and what is no password stays as it was.
    #[test]
    fn whatever_stands_under_a_password_key_is_replaced() {
        for secret in [json!("sesame"), json!(["sesame"]), json!({"text": "sesame"}), json!(5353)] {
            let kept = without_passwords(&json!({"security": {"openPassword": secret, "printing": "low"}, "list": [{"PASSWORDS": secret}]}));
            assert!(!kept.to_string().contains("sesame") && !kept.to_string().contains("5353"), "{kept}");
            assert_eq!(kept["security"]["printing"], "low");
            assert_eq!(removed_password(&kept).as_deref(), Some("list.0.PASSWORDS"));
            assert_eq!(without_passwords(&kept), kept, "a second pass changes nothing");
        }
        let none = json!({"openPassword": "", "openPasswordOn": true, "permissionsPassword": null});
        assert_eq!(without_passwords(&none), none);
        assert_eq!(removed_password(&none), None);
        let names = json!({"styleMap": {"Password": "Body", "Password Hint": "Body"}, "rows": [{"Password reminder": "none"}]});
        assert_eq!(without_passwords(&names), names, "a name with the word in it is no password");
    }

    /// The error of a script whose password looks like a reference to an earlier step quotes none of it.
    #[test]
    fn a_script_error_quotes_no_password() {
        for secret in [json!("sesame${x"), json!("a${sesame}"), json!("$7.sesame"), json!({"user": ["${sesame"]})] {
            let text = |key: &str| format!("test.protect {}", json!({key: secret}));
            let error = |key: &str| Session::new().execute("script.run", &json!({"text": text(key)})).unwrap_err().to_string();
            let e = error("openPassword");
            assert!(!e.contains("sesame") && e.contains("openPassword"), "{e}");
            assert!(error("printing").contains("sesame"), "other values are quoted");
        }
    }

    /// Every journaled command runs again from the journal, except one that had a password: it says so instead of
    /// running without. A script's text is recorded the same way, also a script in a script.
    #[test]
    fn a_recorded_password_has_to_be_given_again() {
        let step = r#"test.protect {"printing": "low", "openPassword": "sesame"}"#;
        let script = |text: &str| json!({"text": text});
        let runs = [
            ("test.protect", json!({"openPassword": "sesame"})),
            ("script.run", script(step)),
            ("script.run", script(&format!("script.run {}", script(step)))),
        ];
        for (id, params) in runs {
            let mut s = Session::new();
            s.execute(id, &params).unwrap();
            assert!(!s.journal.is_empty());
            for (id, kept) in std::mem::take(&mut s.journal) {
                assert!(!kept.to_string().contains("sesame"), "{id}: {kept}");
                let e = s.execute(&id, &kept).unwrap_err().to_string();
                assert!(e.contains("openPassword") && e.contains("give it again"), "{id}: {e}");
            }
            assert!(s.journal.is_empty(), "nothing ran");
        }
        // Without a password the journal is the call as it was made, and it runs again.
        let mut s = Session::new();
        let plain = script("# a comment\ntest.protect {\"printing\": \"low\"}");
        s.execute("script.run", &plain).unwrap();
        let (id, kept) = s.journal.last().cloned().unwrap();
        assert_eq!((id.as_str(), &kept), ("script.run", &plain));
        s.execute(&id, &kept).unwrap();
    }
}
