//! The Transparency page: the level's own blend mode and opacity, and a group's own options.

use super::controls::{Control, Section};

pub(super) const TRANSPARENCY: &[Section] = &[Section {
    title: "Basic Blending",
    rows: &[
        &[Control::LevelMode, Control::LevelOpacity],
        &[Control::GroupOption("Isolate Blending", "isolate"), Control::GroupOption("Knockout Group", "knockout")],
    ],
}];
