//! The Bevel and Emboss page and the Satin page.

use super::controls::{Control, Pick, Section};

const TECHNIQUE: Control = Control::Choice(
    "Technique:",
    "technique",
    &[(Pick::Name("smooth"), "Smooth"), (Pick::Name("chiselSoft"), "Chisel Soft"), (Pick::Name("chiselHard"), "Chisel Hard")],
    Pick::Name("smooth"),
);

const STYLE: Control = Control::Choice(
    "Style:",
    "style",
    &[
        (Pick::Name("outerBevel"), "Outer Bevel"),
        (Pick::Name("innerBevel"), "Inner Bevel"),
        (Pick::Name("emboss"), "Emboss"),
        (Pick::Name("pillowEmboss"), "Pillow Emboss"),
    ],
    Pick::Name("innerBevel"),
);

const DIRECTION: Control = Control::Choice("Direction:", "direction", &[(Pick::Name("up"), "Up"), (Pick::Name("down"), "Down")], Pick::Name("up"));

pub(super) const BEVEL: &[Section] = &[
    Section {
        title: "Structure",
        rows: &[
            &[STYLE],
            &[TECHNIQUE],
            &[Control::Length("Size:", "size")],
            &[Control::Soften],
            &[DIRECTION, Control::Percent("Depth:", "depth", 1.0, 1000.0)],
        ],
    },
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
    Section {
        title: "Blending",
        rows: &[&[Control::Mode("Mode:", "mode")], &[Control::Color("Color:", "color"), Control::Opacity("Opacity:", "opacity")]],
    },
    Section {
        title: "Options",
        rows: &[&[Control::Angle, Control::Length("Distance:", "distance")], &[Control::Length("Size:", "size"), Control::Flag("Invert", "invert")]],
    },
];
