//! The Swatches, Color and Gradient panels on the craft UI framework. The swatch list and its folders are one framework
//! `List` (a tree, several picks, rename in place, rows reordered by dragging and dragged to the Gradient panel's ramp,
//! drops of the Gradient panel's Gradient Fill box, the row menus) or, without names, a `TileGrid`; the header, footer and
//! panel menu are framework buttons, fields and menus, and the colour mode and gradient type are `Select`s. The Gradient
//! panel's ramp is the suite's gradient editor; its Gradient Fill box and the channel track faces are app-defined
//! components.

mod color_panel;
mod defaults;
mod files;
mod footer;
mod gradient_panel;
mod groups;
mod list;
mod marks;
mod menu;
mod rows;
mod shared;
mod spots;
mod view;

pub use color_panel::color_panel;
pub(crate) use color_panel::{panel_mode, set_mode};
pub(crate) use defaults::{run_on_shown, shown};
pub(crate) use files::{present_loaded, selected_names};
pub use gradient_panel::gradient_panel;
pub(crate) use groups::{counted, create as create_group, deleted as groups_deleted, rename as rename_group};
pub(crate) use list::picked;
pub use list::show;
#[cfg(test)]
pub(crate) use marks::names_swatch;
pub(crate) use marks::{group_row, mode_icon, swatch_row, with_notes};
pub(crate) use menu::converted_words;
pub use rows::RowKey;
pub(crate) use shared::picker_fields;
pub use view::{SwatchFilter, SwatchSize, SwatchesView};
pub(crate) use view::{inspect_rows, set as set_view};

/// Clicks on swatches that colour the gradient stop selected in the Gradient panel.
#[cfg(test)]
mod armed_stop_tests;
/// The Color panel's colour entry, colour bar, gamut alert and Container and Text buttons.
#[cfg(test)]
mod color_entry_tests;
#[cfg(test)]
mod color_panel_defaults_tests;
#[cfg(test)]
mod color_panel_tests;
#[cfg(test)]
mod footer_action_tests;
/// The framework panels' own interactions: the colour mode and gradient type `Select`s, the channel fields, the row
/// menus, the folders, the ramp and the drags between the Swatches and Gradient panels, driven by real pointer and
/// key events through the installed framework.
#[cfg(test)]
mod framework_panel_tests;
#[cfg(test)]
mod gradient_panel_tests;
#[cfg(test)]
mod group_tests;
#[cfg(test)]
mod mixed_ink_tests;
#[cfg(test)]
mod row_mark_tests;
#[cfg(test)]
pub(crate) mod spot_tests;
/// The Gradient panel's Stop Color controls.
#[cfg(test)]
mod stop_color_tests;
#[cfg(test)]
mod stop_edit_tests;
#[cfg(test)]
mod swatches_header_tests;
#[cfg(test)]
mod ui223_swatches_rename_apply_tests;
