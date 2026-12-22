//! What a document keeps of its preflight: whether it is checked while it is edited, and the name
//! of the profile chosen for it. The profiles themselves are presets
//! (`designcraft_engine::preflight_profile`); one kept in the document is in [`crate::presets`].

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PreflightState {
    /// The document's own switch; `None` follows the application's when the document opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// The chosen profile's name; `None` is the working profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

impl PreflightState {
    pub fn is_empty(&self) -> bool {
        *self == PreflightState::default()
    }
}

/// The state as it is, or none when it can't be read: how a document is checked never keeps it from opening.
pub(crate) fn readable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<PreflightState, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}
