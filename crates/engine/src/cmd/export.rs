//! File › Export PDF (Print).

use designcraft_pdf::{PdfOptions, Standard};
use serde_json::{Value, json};
use std::{borrow::Cow, sync::Arc};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{EngineError, Result, Session};

mod booklet;
mod command;
pub use command::{ExportFormat, export_formats};
mod flatten;
mod formats;
mod image_overprint;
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
mod marks_bleed;
mod pdf;
mod pdf_check;
pub use pdf_check::{ExportCheck, ExportCheckEnd, preset_workflow as pdf_preset_workflow};
mod pdf_job;
mod pdf_options;
mod pdf_rules;
mod pdf_summary;
mod presets;
mod registry;
mod settings;
mod simulate_overprint;

pub use booklet::{booklet_range_refusal, booklet_settings, is_booklet_job_setting};
pub(crate) use flatten::{drawn_as_effects_image, effects_reach, printed_reach};
#[cfg(test)]
use flatten::{rasterize_effects, shadow_coverage};
pub(crate) use formats::write_file;
pub use marks_bleed::{DEFAULT_MARK_OFFSET, DEFAULT_MARK_WEIGHT, MAX_MARK_OFFSET, MAX_MARK_WEIGHT, MAX_OWN_EDGE};
pub use pdf::check_export_pdf;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use pdf::pdf_export;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::printed_content_warnings;
pub(crate) use pdf::without_nulls;
pub(crate) use pdf::{PrintPdf, exported_part, flatten_settings, options_for, output_param, pdf_to_analyze, print_pdf};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::{all_hidden, check_export_options, content_warnings, document_options, page_counts, pdf_report_with};
pub(crate) use pdf::{all_spots_param, check_pdf_options, export_guidance, pages_param, pdf_report, with_their_spreads};
pub(crate) use pdf_job::page_limit;
pub use pdf_job::{export_pdf_files, oversized_pages};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf_options::refuse_file_export_only;
pub(crate) use pdf_options::refuse_for_print;
pub use pdf_rules::{PdfState, Unavailable, srgb_output, unavailable as pdf_unavailable};
pub use presets::{
    DEFAULT_PRESET, check_preset as check_pdf_preset, find as find_pdf_preset, pdf_preset, pdf_preset_description, pdf_presets,
    unusable_settings as unusable_pdf_settings,
};
pub use registry::specs;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use settings::book_print_params;
pub(crate) use settings::{PER_JOB_KEYS, PRINT_KEYS};
pub(crate) use settings::{
    PresetUse, Stored, book_page_numbering, book_params, effective_params, effective_params_with, ignore_spread_overrides, numbering, page_numbering,
};
pub use settings::{Unknown, from_params, known_print_members, print_stored_keys};

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod blank_tests;
#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod linked_tests;
