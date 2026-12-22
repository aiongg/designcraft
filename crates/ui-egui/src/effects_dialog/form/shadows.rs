//! The Drop Shadow, Inner Shadow, Outer Glow and Inner Glow pages.

use super::controls::{Control, Pick, Section};

const BLENDING: Section = Section {
    title: "Blending",
    rows: &[&[Control::Mode("Mode:", "mode")], &[Control::Color("Color:", "color"), Control::Opacity("Opacity:", "opacity")]],
};

const POSITION: Section = Section {
    title: "Position",
    rows: &[&[Control::Length("Distance:", "distance"), Control::XOffset], &[Control::Angle, Control::YOffset], &[Control::GlobalLight]],
};

const SIZE: Control = Control::Length("Size:", "size");
const SPREAD: Control = Control::Percent("Spread:", "spread", 0.0, 100.0);
const CHOKE: Control = Control::Percent("Choke:", "choke", 0.0, 100.0);
const SOURCE: Control = Control::Choice("Source:", "center", &[(Pick::Flag(false), "Edge"), (Pick::Flag(true), "Center")], Pick::Flag(false));

pub(super) const DROP_SHADOW: &[Section] = &[
    BLENDING,
    POSITION,
    Section {
        title: "Options",
        rows: &[
            &[SIZE, SPREAD],
            &[Control::Noise],
            &[Control::Flag("Object Knocks Out Shadow", "knockout")],
            &[Control::Flag("Shadow Honors Other Effects", "honorsEffects")],
        ],
    },
];

pub(super) const INNER_SHADOW: &[Section] = &[BLENDING, POSITION, Section { title: "Options", rows: &[&[SIZE, CHOKE], &[Control::Noise]] }];

pub(super) const OUTER_GLOW: &[Section] =
    &[BLENDING, Section { title: "Options", rows: &[&[Control::GlowTechnique], &[SIZE, SPREAD], &[Control::Noise]] }];

pub(super) const INNER_GLOW: &[Section] =
    &[BLENDING, Section { title: "Options", rows: &[&[Control::GlowTechnique, SOURCE], &[SIZE, CHOKE], &[Control::Noise]] }];
