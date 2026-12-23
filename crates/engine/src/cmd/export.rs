//! File › Export PDF (Print).

use designcraft_pdf::{PdfOptions, Standard};
use serde_json::{Value, json};
use std::{borrow::Cow, sync::Arc};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{EngineError, Result, Session};

mod booklet;
mod flatten;
mod formats;
mod images;
pub use images::file_name as image_file_name;
pub use images::image_labels;
mod marks_bleed;
mod pdf;
mod presets;
mod registry;
mod settings;

pub use booklet::{booklet_range_refusal, booklet_settings, is_booklet_job_setting};
#[cfg(test)]
use flatten::{rasterize_effects, shadow_coverage};
pub use marks_bleed::{DEFAULT_MARK_OFFSET, DEFAULT_MARK_WEIGHT, MAX_MARK_OFFSET, MAX_MARK_WEIGHT, MAX_OWN_EDGE};
pub use pdf::check_export_pdf;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use pdf::pdf_export;
pub(crate) use pdf::{check_pdf_options, pages_param, pdf_report, with_their_spreads};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::{content_warnings, pdf_report_with};
pub(crate) use pdf::{flatten_settings, options, options_for, output_param, print_pdf, without_nulls};
pub use presets::{pdf_preset, pdf_presets};
pub use registry::specs;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use settings::book_print_params;
pub(crate) use settings::{PER_JOB_KEYS, PRINT_KEYS, QUEUE_KEYS};
pub(crate) use settings::{
    Stored, book_page_numbering, book_params, check_printer, effective_params, effective_params_with, page_numbering, split_printer,
};
pub use settings::{Unknown, from_params, print_stored_keys};

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod blank_tests;
#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod linked_tests;
