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
mod include;
pub(crate) mod missing_links;
pub use jobs::{ExportErrorKind, JobInfo, JobProgress, JobState, JobWatch, hints as export_hints};
mod names;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use names::files_in;
pub use names::{NameParts, file_name as valid_file_name, file_names};
mod pdf;
mod pdf_check;
pub use pdf_check::{ExportCheck, ExportCheckEnd};
mod pdf_job;
mod pdf_options;
mod pdf_rules;
mod pdf_summary;
mod presets;
mod registry;
mod settings;

pub(crate) use flatten::{drawn_as_effects_image, effects_reach, printed_reach};
#[cfg(test)]
use flatten::{rasterize_effects, shadow_coverage};
pub use formats::booklet_spread_is_landscape;
pub use pdf::check_export_pdf;
pub(crate) use pdf::content_warnings;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::pdf_export;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::{all_hidden, document_options};
pub(crate) use pdf::{check_pdf_options, page_counts, pages_param, pdf_report, with_their_spreads};
pub(crate) use pdf::{flatten_settings, options, pdf_to_analyze, print_pdf};
pub(crate) use pdf_job::page_limit;
pub use pdf_job::{export_pdf_files, oversized_pages};
pub(crate) use pdf_options::{refuse_file_export_only, refuse_for_print};
pub use pdf_rules::{PdfState, Unavailable, unavailable as pdf_unavailable};
pub use presets::{
    DEFAULT_PRESET, check_preset as check_pdf_preset, find as find_pdf_preset, pdf_preset, pdf_preset_description, pdf_presets,
    unusable_settings as unusable_pdf_settings,
};
pub use registry::specs;
pub(crate) use settings::{PresetUse, Stored, book_page_numbering, book_params, effective_params, effective_params_with, ignore_spread_overrides};
pub use settings::{Unknown, from_params};

#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod linked_tests;
