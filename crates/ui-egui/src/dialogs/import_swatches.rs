//! Import Swatches: a file's swatches in a list, to choose the ones to add.

use serde_json::Value;

use crate::DesignApp;
use crate::app::swatch_files::FileSource;

pub(crate) const ID: &str = "importSwatches";

/// Opens the dialog on `source`. An open New Color Swatch dialog comes back when it closes.
pub(crate) fn open(app: &mut DesignApp, source: FileSource) -> Result<Value, String> {
    let _ = (app, source);
    Err("not written yet".into())
}
