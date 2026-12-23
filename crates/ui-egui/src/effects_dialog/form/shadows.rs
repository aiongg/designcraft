//! The Drop Shadow, Inner Shadow, Outer Glow and Inner Glow pages.

use super::controls::{Control, Pick, Section};

const MODE: Control = Control::Mode("Mode:", "mode");
const OPACITY: Control = Control::Opacity("Opacity:", "opacity");
const SHADOW_BLENDING: Section = Section { title: "Blending", rows: &[&[MODE, Control::Color("Shadow Color", "color")], &[OPACITY]] };
const GLOW_BLENDING: Section = Section { title: "Blending", rows: &[&[MODE, Control::Color("Glow Color", "color")], &[OPACITY]] };

const POSITION: Section = Section {
    title: "Position",
    rows: &[&[Control::Distance, Control::XOffset], &[Control::Angle, Control::YOffset], &[Control::GlobalLight]],
};

const SPREAD: Control = Control::Percent("Spread:", "spread", 0.0, 100.0);
const CHOKE: Control = Control::Percent("Choke:", "choke", 0.0, 100.0);
const SOURCE: Control = Control::Choice("Source:", "center", &[(Pick::Flag(false), "Edge"), (Pick::Flag(true), "Center")], Pick::Flag(false));

pub(super) const DROP_SHADOW: &[Section] = &[
    SHADOW_BLENDING,
    POSITION,
    Section {
        title: "Options",
        rows: &[
            &[Control::Size, SPREAD],
            &[Control::Noise],
            &[Control::Flag("Object Knocks Out Shadow", "knockout")],
            &[Control::Flag("Shadow Honors Other Effects", "honorsEffects")],
        ],
    },
];

pub(super) const INNER_SHADOW: &[Section] =
    &[SHADOW_BLENDING, POSITION, Section { title: "Options", rows: &[&[Control::Size, CHOKE], &[Control::Noise]] }];

pub(super) const OUTER_GLOW: &[Section] =
    &[GLOW_BLENDING, Section { title: "Options", rows: &[&[Control::GlowTechnique], &[Control::Size, SPREAD], &[Control::Noise]] }];

pub(super) const INNER_GLOW: &[Section] =
    &[GLOW_BLENDING, Section { title: "Options", rows: &[&[Control::GlowTechnique, SOURCE], &[Control::Size, CHOKE], &[Control::Noise]] }];
