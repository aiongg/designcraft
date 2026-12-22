//! Preferences › Story Editor Display: the editor's theme and text cursor, by the names they are saved under. A name a
//! newer version wrote reads as the default.

use crate::theme::{Brightness, Tokens};

/// The colours the editor shows its text in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Theme {
    /// The interface's.
    #[default]
    Interface,
    Light,
    Dark,
}

impl Theme {
    pub(crate) const ALL: [Theme; 3] = [Theme::Interface, Theme::Light, Theme::Dark];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Theme::Interface => "interface",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Theme::Interface => "Same as Interface",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|theme| theme.id() == name)
    }

    pub(crate) fn named(name: &str) -> Theme {
        Theme::parse(name).unwrap_or_default()
    }

    /// Its colours; `None` takes the interface's.
    pub(super) fn tokens(self) -> Option<Tokens> {
        match self {
            Theme::Interface => None,
            Theme::Light => Some(Tokens::for_brightness(Brightness::Light)),
            Theme::Dark => Some(Tokens::for_brightness(Brightness::Dark)),
        }
    }

    /// The mode the editor's framework controls show in.
    pub(super) fn mode(self) -> Option<craft_theme::Mode> {
        match self {
            Theme::Interface => None,
            Theme::Light => Some(craft_theme::Mode::Light),
            Theme::Dark => Some(craft_theme::Mode::Dark),
        }
    }
}

/// The shape of the editor's text cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Caret {
    #[default]
    Bar,
    Thick,
    Block,
    Underscore,
}

impl Caret {
    pub(crate) const ALL: [Caret; 4] = [Caret::Bar, Caret::Thick, Caret::Block, Caret::Underscore];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Caret::Bar => "bar",
            Caret::Thick => "thick",
            Caret::Block => "block",
            Caret::Underscore => "underscore",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Caret::Bar => "Standard",
            Caret::Thick => "Thick",
            Caret::Block => "Block",
            Caret::Underscore => "Underscore",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Caret> {
        Caret::ALL.into_iter().find(|caret| caret.id() == name)
    }

    pub(crate) fn named(name: &str) -> Caret {
        Caret::parse(name).unwrap_or_default()
    }
}
