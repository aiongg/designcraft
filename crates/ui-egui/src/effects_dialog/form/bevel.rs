//! The Bevel and Emboss page and the Satin page.

use designcraft_doc::BEVEL_DEPTHS;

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

const DEPTH: Control = Control::Percent("Depth:", "depth", *BEVEL_DEPTHS.start(), *BEVEL_DEPTHS.end());

pub(super) const BEVEL: &[Section] = &[
    Section {
        title: "Structure",
        rows: &[
            &[STYLE],
            &[TECHNIQUE],
            &[Control::Size],
            &[Control::Soften],
            &[DIRECTION, DEPTH],
        ],
    },
    Section {
        title: "Shading",
        rows: &[
            &[Control::Light, Control::Altitude],
            &[Control::GlobalLight],
            &[Control::Mode("Highlight Mode:", "highlightMode"), Control::Color("Highlight Color", "highlight")],
            &[Control::Opacity("Opacity:", "highlightOpacity")],
            &[Control::Mode("Shadow Mode:", "shadowMode"), Control::Color("Shadow Color", "shadow")],
            &[Control::Opacity("Opacity:", "shadowOpacity")],
        ],
    },
];

pub(super) const SATIN: &[Section] = &[
    Section {
        title: "Blending",
        rows: &[&[Control::Mode("Mode:", "mode"), Control::Color("Satin Color", "color")], &[Control::Opacity("Opacity:", "opacity")]],
    },
    Section {
        title: "Options",
        rows: &[&[Control::Angle, Control::Distance], &[Control::Size, Control::Flag("Invert", "invert")]],
    },
];
