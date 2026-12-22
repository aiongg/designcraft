//! The Transparency page: the level's own blend mode and opacity.

use super::controls::{Control, Section};

pub(super) const TRANSPARENCY: &[Section] = &[Section { title: "Basic Blending", rows: &[&[Control::LevelMode, Control::LevelOpacity]] }];
