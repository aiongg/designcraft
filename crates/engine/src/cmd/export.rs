//! File › Export PDF (Print).

use designcraft_pdf::{Marks, PdfOptions, Standard};
use serde_json::{Value, json};
use std::{borrow::Cow, sync::Arc};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{EngineError, Result, Session};

mod command;
pub use command::{ExportFormat, export_formats};
mod flatten;
mod formats;
mod images;
pub(crate) mod jobs;
pub use images::{image_export_parts, image_export_size, image_files};
pub use jobs::{ExportErrorKind, JobInfo, JobProgress, JobState, JobWatch, hints as export_hints};
mod names;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use names::files_in;
pub use names::{NameParts, file_name as valid_file_name, file_names};
mod pdf;
mod presets;
mod registry;
mod settings;

#[cfg(test)]
use flatten::{rasterize_effects, shadow_coverage};
pub use formats::booklet_spread_is_landscape;
pub use pdf::check_export_pdf;
pub(crate) use pdf::content_warnings;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::pdf_export;
pub(crate) use pdf::{all_hidden, document_options, page_counts};
pub(crate) use pdf::{check_pdf_options, pages_param, pdf_report, with_their_spreads};
pub(crate) use pdf::{flatten_ppi, options, print_pdf};
pub use presets::{pdf_preset, pdf_presets};
pub use registry::specs;
pub(crate) use settings::{Stored, book_page_numbering, book_params, effective_params, effective_params_with};
pub use settings::{Unknown, from_params};

#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod linked_tests;
