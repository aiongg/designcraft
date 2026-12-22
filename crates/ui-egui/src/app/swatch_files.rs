//! Swatch files in the window: Load Swatches, Import Swatches and Save Swatches.

use std::sync::Arc;

use serde_json::{Value, json};

/// Where swatches are read from: a file, or the bytes of one the browser handed over.
#[derive(Clone, Debug)]
pub(crate) enum FileSource {
    Path(String),
    Bytes { name: String, base64: Arc<str> },
}

impl FileSource {
    /// The parameters that name this source in `swatch.read` and `swatch.load`.
    pub(crate) fn params(&self) -> Value {
        match self {
            FileSource::Path(path) => json!({"path": path}),
            FileSource::Bytes { name, base64 } => json!({"base64": &**base64, "name": name}),
        }
    }
}
