//! The Basic, Directional and Gradient Feather pages.

use super::controls::{Control, Pick, Section};

const CHOKE: Control = Control::Percent("Choke:", "choke", 0.0, 100.0);

const CORNERS: Control = Control::Choice(
    "Corners:",
    "corners",
    &[(Pick::Name("sharp"), "Sharp"), (Pick::Name("rounded"), "Rounded"), (Pick::Name("diffused"), "Diffused")],
    Pick::Name("diffused"),
);

pub(super) const BASIC: &[Section] = &[Section { title: "Options", rows: &[&[Control::FeatherWidth], &[CHOKE], &[CORNERS], &[Control::Noise]] }];

const SHAPE: Control = Control::Choice(
    "Shape:",
    "shape",
    &[(Pick::Name("firstEdgeOnly"), "First Edge Only"), (Pick::Name("leadingEdges"), "Leading Edges"), (Pick::Name("allEdges"), "All Edges")],
    Pick::Name("firstEdgeOnly"),
);

pub(super) const DIRECTIONAL: &[Section] = &[
    Section {
        title: "Feather Widths",
        rows: &[
            &[Control::SideWidth(0, "Top:"), Control::SideWidth(1, "Left:")],
            &[Control::SideWidth(2, "Bottom:"), Control::SideWidth(3, "Right:")],
            &[Control::LockWidths],
        ],
    },
    Section { title: "Options", rows: &[&[Control::Noise, CHOKE], &[SHAPE], &[Control::Angle]] },
];

const TYPE: Control = Control::Choice("Type:", "radial", &[(Pick::Flag(false), "Linear"), (Pick::Flag(true), "Radial")], Pick::Flag(false));

pub(super) const GRADIENT: &[Section] = &[
    Section { title: "Gradient Stops", rows: &[&[Control::Opacity("Start Opacity:", "start"), Control::Opacity("End Opacity:", "end")]] },
    Section { title: "Options", rows: &[&[TYPE, Control::Angle]] },
];
