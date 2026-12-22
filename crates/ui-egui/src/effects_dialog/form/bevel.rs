//! The Bevel and Emboss page and the Satin page.

use super::controls::{Control, Pick, Section};

const TECHNIQUE: Control = Control::Choice(
    "Technique:",
    "technique",
    &[(Pick::Name("smooth"), "Smooth"), (Pick::Name("chiselSoft"), "Chisel Soft"), (Pick::Name("chiselHard"), "Chisel Hard")],
    Pick::Name("smooth"),
);

pub(super) const BEVEL: &[Section] = &[
    Section { title: "Structure", rows: &[&[TECHNIQUE], &[Control::Length("Size:", "size"), Control::Percent("Depth:", "depth", 1.0, 1000.0)]] },
    Section {
        title: "Shading",
        rows: &[
            &[Control::Angle],
            &[Control::Altitude],
            &[Control::GlobalLight],
            &[Control::Mode("Highlight Mode:", "highlightMode")],
            &[Control::Color("Highlight:", "highlight"), Control::Opacity("Opacity:", "highlightOpacity")],
            &[Control::Mode("Shadow Mode:", "shadowMode")],
            &[Control::Color("Shadow:", "shadow"), Control::Opacity("Opacity:", "shadowOpacity")],
        ],
    },
];

pub(super) const SATIN: &[Section] = &[
    Section { title: "Blending", rows: &[&[Control::Color("Color:", "color"), Control::Opacity("Opacity:", "opacity")]] },
    Section {
        title: "Options",
        rows: &[&[Control::Angle, Control::Length("Distance:", "distance")], &[Control::Length("Size:", "size"), Control::Flag("Invert", "invert")]],
    },
];
