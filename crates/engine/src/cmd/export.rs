//! File › Export PDF (Print).

use designcraft_pdf::{Marks, PdfOptions, Standard};
use serde_json::{Value, json};
use std::{borrow::Cow, sync::Arc};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{EngineError, Result, Session};

mod drawn_choices;
mod flatten;
mod formats;
mod images;
pub use images::file_name as image_file_name;
pub use images::image_labels;
mod pdf;
mod picture_layers;
mod presets;
mod registry;
mod settings;

pub(crate) use drawn_choices::{Choices, choices_in_table, choices_on, choices_shown, every_choice};
#[cfg(test)]
use flatten::{rasterize_effects, shadow_coverage};
pub use formats::booklet_spread_is_landscape;
pub use pdf::check_export_pdf;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pdf::content_warnings;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use pdf::pdf_export;
pub(crate) use pdf::{check_pdf_options, pages_param, pdf_report, with_their_spreads};
pub(crate) use pdf::{flatten_ppi, options, print_pdf};
pub use picture_layers::with_picture_layers;
pub(crate) use picture_layers::{Pictures, add_warnings, with_layer_options, with_pictures_of, with_saved_pictures};
pub use presets::{pdf_preset, pdf_presets};
pub use registry::specs;
pub(crate) use settings::{Stored, book_page_numbering, book_params, effective_params, effective_params_with};
pub use settings::{Unknown, from_params};

#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod linked_tests;

#[cfg(test)]
mod picture_layers_tests;
