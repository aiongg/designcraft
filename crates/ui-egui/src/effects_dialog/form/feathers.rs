//! The Basic, Directional and Gradient Feather pages.

use super::controls::{Control, Pick, Section};

const CORNERS: Control = Control::Choice(
    "Corners:",
    "corners",
    &[(Pick::Name("sharp"), "Sharp"), (Pick::Name("rounded"), "Rounded"), (Pick::Name("diffused"), "Diffused")],
    Pick::Name("diffused"),
);

pub(super) const BASIC: &[Section] = &[Section {
    title: "Options",
    rows: &[&[Control::FeatherWidth], &[Control::Percent("Choke:", "choke", 0.0, 100.0)], &[CORNERS], &[Control::Noise]],
}];

pub(super) const DIRECTIONAL: &[Section] = &[
    Section {
        title: "Feather Widths",
        rows: &[
            &[Control::SideWidth(0, "Top:"), Control::SideWidth(1, "Left:")],
            &[Control::SideWidth(2, "Bottom:"), Control::SideWidth(3, "Right:")],
        ],
    },
    Section { title: "Options", rows: &[&[Control::Noise]] },
];

const TYPE: Control = Control::Choice("Type:", "radial", &[(Pick::Flag(false), "Linear"), (Pick::Flag(true), "Radial")], Pick::Flag(false));

pub(super) const GRADIENT: &[Section] = &[
    Section { title: "Gradient Stops", rows: &[&[Control::Opacity("Start Opacity:", "start"), Control::Opacity("End Opacity:", "end")]] },
    Section { title: "Options", rows: &[&[TYPE, Control::Angle]] },
];
