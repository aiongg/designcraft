//! Print › Marks and Bleed: the rows of [`crate::dialogs::marks_bleed`], which Export PDF shows too.

use super::SectionSpec;
use crate::dialogs::marks_bleed as shared;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &["bleed", "marks", "slug"],
    seed: shared::seed,
    params: shared::params,
    check: shared::check,
    announcement: shared::announcement,
    ..SectionSpec::new("marksAndBleed", "Marks and Bleed", |app, d| shared::rows(&app.ui.language, d))
};
