//! The transparency flattener: its presets, what it does to a document and how that is reported.
//!
//! The transparency blend space of an export decides how it is flattened. CMYK print output
//! ([`designcraft_pdf::print_color`]) is flattened in its inks by the PDF writer
//! ([`designcraft_pdf::PdfOptions::flatten`]). Exports that blend in RGB get pictures of their
//! transparent areas from the renderer (`cmd::export::flatten`), which follows [`plan_spread`]: the preview and the export share the plan.

mod job;
mod opaque;
mod pictures;
mod presets;
mod preview;
mod report;

use designcraft_doc::{Document, Item};
use designcraft_geom::Rect;

pub use designcraft_pdf::{RasterReason, RegionKind};
pub use job::{FlattenJob, SpreadJob, job, override_id};
pub use pictures::TransparentPages;
pub(crate) use pictures::{SpreadPlan, fitting_ppi, plan_spread};
pub(crate) use presets::settings_object;
pub use presets::{FlattenSource, Resolved, STROKES_NOTE, STROKES_OPTION, builtin, choice, choices, default_choice, resolve, resolve_preset};
pub use preview::{PreviewedSpread, preview, transparent_objects};
pub use report::{AffectedItem, FlatRegion, FlattenReason, FlattenerReport, SpreadFlattening, report_for_export, report_spread};
pub(crate) use report::{ink_flattening, plan_regions, rgb_regions};

/// What `it` paints on the spread, moved by `dx` (a parent item shown on a page).
fn painted(it: &Item, dx: f64) -> Rect {
    let out = designcraft_render::effect_outset(it) + it.stroke.extent();
    it.bounds().inflate(out, out) + designcraft_geom::Vec2::new(dx, 0.0)
}

/// Whether the spread's export draws `it`.
fn prints(d: &Document, it: &Item) -> bool {
    designcraft_pdf::item_exported(it) && d.layer(it.layer).is_some_and(designcraft_pdf::layer_exported)
}
