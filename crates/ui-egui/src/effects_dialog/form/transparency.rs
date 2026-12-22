//! The Transparency page: the level's own blend mode and opacity, and a group's own options.

use super::controls::{Control, Section};

const BLENDING: Section = Section { title: "Basic Blending", rows: &[&[Control::LevelMode, Control::LevelOpacity]] };

pub(super) const TRANSPARENCY: &[Section] = &[BLENDING];

/// The page while a group's object level is shown.
pub(super) const GROUP_TRANSPARENCY: &[Section] = &[
    BLENDING,
    Section { title: "Group", rows: &[&[Control::GroupOption("Isolate Blending", "isolate"), Control::GroupOption("Knockout Group", "knockout")]] },
];
