//! The Swatches panel's menus and what their items and the footer's buttons do. The panel menu and a swatch row's menu
//! are tables of [`MenuRow`]s: an item joins the panel as a [`PanelMenuEntry`] in one of them, and none is drawn by hand.

use std::collections::{BTreeSet, HashMap};

use craft_ui_widgets::contract::{Props as _, Show as _};
use craft_ui_widgets::display::Divider;
use craft_ui_widgets::menu::{Menu, MenuItem};
use designcraft_color::{Swatch, SwatchClass, SwatchKind, SwatchValue};
use designcraft_doc::{ColorGroup, Document};
use egui::Ui;
use serde_json::{Value, json};

use super::groups;
use super::rows::{Landing, RowKey, group_names, mixed_group_names, row_key, swatch_names};
use super::view::{SwatchSize, SwatchesView};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::{DocKey, SELECT_BY_NAME};
use crate::widgets::color_drag::{ColorDrag, copy_rows};

/// What a menu item, a footer button or a gesture on the list asks for. Run after the panel is drawn.
#[derive(Clone, Debug)]
pub(super) enum Act {
    Run(&'static str, Value),
    /// As a menu item of that id, so a command that needs values opens its dialog.
    Open(&'static str),
    ApplyStroke(String),
    /// Convert RGB to CMYK, for every swatch.
    RgbToCmyk,
    /// The fill or stroke in front ("fill" or "stroke") becomes a swatch; with no object selected, a new colour.
    New(&'static str),
    Duplicate {
        names: Vec<String>,
        spot: bool,
    },
    Delete(Vec<String>),
    /// Mixed ink groups with their swatches, and the swatches `names`.
    DeleteMixedGroups {
        names: Vec<String>,
        groups: Vec<String>,
    },
    /// `swatch.convertMixedInk` with these parameters.
    ConvertMixed(Value),
    /// Into the first of them.
    Merge(Vec<String>),
    SelectUnused,
    AddUnnamed,
    /// A swatch for each spot ink of the placed graphics that has none.
    AddPlacedSpots,
    /// By "name" or "value": the swatches `only`, else all.
    Sort {
        by: &'static str,
        only: Option<Vec<String>>,
    },
    Move {
        keys: Vec<RowKey>,
        to: Landing,
    },
    /// To the end of a colour group, or of the top level.
    MoveToGroup {
        names: Vec<String>,
        group: Option<String>,
    },
    /// `swatch.newColorGroup` with these parameters.
    NewGroup(Value),
    DuplicateGroup(String),
    Ungroup(String),
    /// With the swatches in them.
    DeleteGroups(Vec<String>),
    Copy {
        drag: ColorDrag,
        to: DocKey,
    },
    /// Arms the list, which it does itself before the acts run.
    SelectByName,
    /// Says why nothing happens: an English text for the status line and the live region.
    Say(&'static str),
}

/// What the items act on, and which of them can run: the selected swatches, colour groups and mixed ink groups, or for a
/// row's menu the ones it is for.
#[derive(Clone, Debug, Default)]
pub(super) struct PanelState {
    /// In pick order.
    pub(super) names: Vec<String>,
    /// Those of `names` that aren't special swatches.
    pub(super) ordinary: Vec<String>,
    /// Those of `names` that can be copied: all but [None] and [Registration].
    pub(super) duplicable: Vec<String>,
    /// The swatch Swatch Options opens.
    pub(super) options: Option<String>,
    /// The colour groups, in pick order.
    pub(super) groups: Vec<String>,
    /// The mixed ink groups, in pick order.
    pub(super) mixed_groups: Vec<String>,
    /// Those of `names` that are mixed inks.
    pub(super) mixes: Vec<String>,
    /// Some of `mixes` are in a mixed ink group, which they stay in.
    in_mixed_group: bool,
    /// The one mixed ink group that all of the selection is in, or is: it takes a new swatch.
    adds_to: Option<String>,
    /// There is a spot swatch, which a mixed ink needs.
    has_spot: bool,
    /// A placed graphic defines a swatch of `names`, which can't be deleted while it is placed.
    placed: bool,
    /// The document has placed graphics, whose spot inks Add Spot Colors From Placed Graphics adds.
    pub(super) graphics: bool,
    /// `names` holds gradients beside colours.
    gradients_and_colors: bool,
    /// No document is open: the items act on the default swatches.
    pub(super) defaults: bool,
    /// There is a swatch a tint can be made of.
    has_base: bool,
    /// There is a colour of the user's own, which a swatch exchange file can hold.
    can_save: bool,
    /// The one swatch selected is the one in front, which its object has at a tint below 100 %.
    pub(super) front_tinted: bool,
}

impl PanelState {
    /// The state for the rows `keys` of `doc`. `placed`: the swatches a placed graphic defines. `options`: the swatch Swatch
    /// Options opens unless `keys` are mixed ink groups alone.
    pub(super) fn new(doc: &Document, placed: &BTreeSet<String>, keys: &[RowKey], options: Option<String>, defaults: bool) -> Self {
        let swatches = &doc.swatches;
        let (names, groups, mixed_groups) = (swatch_names(keys), group_names(keys), mixed_group_names(keys));
        let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
        if !names.is_empty() {
            swatches.iter().for_each(|w| {
                by_name.entry(w.name.as_str()).or_insert(w);
            });
        }
        let found: Vec<&Swatch> = names.iter().filter_map(|name| by_name.get(name.as_str()).copied()).collect();
        let of = |test: &dyn Fn(&Swatch) -> bool| found.iter().filter(|w| test(w)).map(|w| w.name.clone()).collect::<Vec<_>>();
        let group_of = |w: &Swatch| {
            let group = w.mixed.as_ref()?.group.as_ref()?;
            doc.mixed_ink_group(group).map(|group| group.name.clone())
        };
        let mut held: Vec<Option<String>> = found.iter().map(|w| group_of(w)).chain(mixed_groups.iter().cloned().map(Some)).collect();
        held.dedup();
        let gradients = found.iter().filter(|w| w.kind().class() == SwatchClass::Gradient).count();
        PanelState {
            ordinary: of(&|w| !w.locked),
            duplicable: of(&duplicable),
            mixes: of(&|w| w.mixed.is_some()),
            in_mixed_group: found.iter().any(|w| group_of(w).is_some()),
            adds_to: if let [Some(group)] = held.as_slice() { Some(group.clone()).filter(|_| groups.is_empty()) } else { None },
            has_spot: swatches.iter().any(Swatch::is_spot_color),
            options: options.filter(|_| !names.is_empty() || mixed_groups.is_empty()),
            groups,
            mixed_groups,
            placed: names.iter().any(|name| placed.contains(name)),
            graphics: false,
            gradients_and_colors: gradients != 0 && gradients != found.len(),
            defaults,
            has_base: crate::dialogs::swatch_forms::has_base(swatches),
            can_save: swatches.iter().any(|w| !w.hidden && !w.locked && !w.is_special() && matches!(w.value, SwatchValue::Color { .. })),
            front_tinted: false,
            names,
        }
    }

    /// Colour groups are selected beside swatches or mixed ink groups.
    fn groups_and_others(&self) -> bool {
        !self.groups.is_empty() && !(self.names.is_empty() && self.mixed_groups.is_empty())
    }

    /// The one colour group selected, when nothing else is.
    fn group(&self) -> Option<&String> {
        self.groups.first().filter(|_| self.groups.len() == 1 && !self.groups_and_others())
    }

    /// The one mixed ink group selected, when nothing else is.
    fn mixed_group(&self) -> Option<&String> {
        self.mixed_groups.first().filter(|_| self.mixed_groups.len() == 1 && self.names.is_empty() && self.groups.is_empty())
    }
}

pub(super) fn duplicable(w: &Swatch) -> bool {
    !matches!(w.kind(), SwatchKind::None | SwatchKind::Registration)
}

/// Why an item can't run, in English; `None` when it can.
type Reason = &'static str;

fn always(_: &PanelState) -> Option<Reason> {
    None
}

/// Why an item is off with no document open.
pub(super) const NEEDS_DOCUMENT: Reason = "Open a document first";

/// The items that also act on the default swatches.
const FOR_DEFAULTS: &[&str] =
    &["new-color", "new-tint", "options", "duplicate", "delete", "merge", "all-name", "selected-name", "all-value", "selected-value"];

const SELECT_FIRST: Reason = "Select a swatch first";

/// Why a mixed ink group's swatches don't go elsewhere.
pub(super) const STAY_IN_GROUP: Reason = "A mixed ink group's swatches stay in the group";

pub(super) const GROUP_NOT_COPIED: Reason = "A mixed ink group can't be duplicated";

fn can_duplicate(s: &PanelState) -> Option<Reason> {
    if !s.mixed_groups.is_empty() {
        return Some(GROUP_NOT_COPIED);
    }
    match (s.names.is_empty(), s.duplicable.is_empty()) {
        (true, _) => Some(SELECT_FIRST),
        (false, true) => Some("[None] and [Registration] can't be duplicated"),
        (false, false) => None,
    }
}

const NOT_BOTH: Reason = "Select swatches or color groups, not both";

fn has_group(s: &PanelState) -> Option<Reason> {
    s.group().is_none().then_some("Select one color group first")
}

fn can_delete_groups(s: &PanelState) -> Option<Reason> {
    match (s.groups_and_others(), s.groups.is_empty()) {
        (true, _) => Some(NOT_BOTH),
        (false, true) => Some("Select a color group first"),
        (false, false) => None,
    }
}

/// Why the footer's Delete, for the swatches or the groups selected, is off.
pub(super) fn can_delete_selected(s: &PanelState) -> Option<Reason> {
    if s.groups.is_empty() { can_delete(s) } else { can_delete_groups(s) }
}

/// What the footer's Delete does.
pub(super) fn delete_selected(s: &PanelState) -> Act {
    if s.groups.is_empty() { delete(s) } else { Act::DeleteGroups(s.groups.clone()) }
}

/// Deletes the swatches and the mixed ink groups selected.
fn delete(s: &PanelState) -> Act {
    if s.mixed_groups.is_empty() {
        Act::Delete(s.names.clone())
    } else {
        Act::DeleteMixedGroups { names: s.names.clone(), groups: s.mixed_groups.clone() }
    }
}

fn can_delete(s: &PanelState) -> Option<Reason> {
    if s.groups_and_others() {
        Some(NOT_BOTH)
    } else if s.names.is_empty() && s.mixed_groups.is_empty() {
        Some(SELECT_FIRST)
    } else if s.ordinary.len() < s.names.len() {
        Some("Special swatches can't be deleted")
    } else if s.placed {
        Some("Remove the placed graphic to delete this color")
    } else {
        None
    }
}

fn can_merge(s: &PanelState) -> Option<Reason> {
    if !s.mixes.is_empty() || !s.mixed_groups.is_empty() {
        Some("Mixed inks can't be merged")
    } else if s.ordinary.len() < 2 {
        Some("Select two or more swatches to merge")
    } else if s.ordinary.len() < s.names.len() {
        Some("Special swatches can't be merged")
    } else if s.gradients_and_colors {
        Some("Select colors or gradients to merge, not both")
    } else {
        None
    }
}

fn has_selection(s: &PanelState) -> Option<Reason> {
    s.names.is_empty().then_some(SELECT_FIRST)
}

fn has_options(s: &PanelState) -> Option<Reason> {
    (s.options.is_none() && s.mixed_group().is_none()).then_some(SELECT_FIRST)
}

fn has_mixed_group(s: &PanelState) -> Option<Reason> {
    s.mixed_group().is_none().then_some("Select one mixed ink group first")
}

fn needs_spot(s: &PanelState) -> Option<Reason> {
    (!s.has_spot).then_some("Add a spot color first")
}

fn can_tint(s: &PanelState) -> Option<Reason> {
    let any_mix = !s.mixes.is_empty() || !s.mixed_groups.is_empty();
    if any_mix && s.names.len() == s.mixes.len() {
        Some("A tint can't be made of a mixed ink")
    } else {
        (!s.has_base).then_some("No color swatch to make a tint of")
    }
}

/// Opens the options of the mixed ink group `name`.
pub(super) fn mixed_group_options(name: &str) -> Act {
    Act::Run("app.mixedInkGroupOptions", json!({ "name": name }))
}

/// Opens the options of the swatch or the mixed ink group selected.
fn options(s: &PanelState) -> Act {
    match s.mixed_group() {
        Some(name) => mixed_group_options(name),
        None => Act::Run("app.swatchOptionsDialog", json!({ "name": s.options })),
    }
}

/// An item of the panel's menus.
pub(super) struct PanelMenuEntry {
    /// Tells the item from the others of its menu.
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) command: fn(&PanelState) -> Act,
    /// Why the item is off; `None` when it runs.
    pub(super) enabled: fn(&PanelState) -> Option<Reason>,
}

/// A part of a menu.
pub(super) enum MenuRow {
    Entries(&'static [PanelMenuEntry]),
    Submenu(&'static str, &'static [PanelMenuEntry]),
    Separator,
    /// The display sizes, one of them chosen.
    Sizes,
    /// Reset Default Swatches, with no document open.
    ResetDefaults,
    /// Move to Color Group, with the top level and each group.
    ColorGroups,
    /// Entries for mixed inks; nothing when none is selected.
    MixedInks(&'static [PanelMenuEntry]),
    /// Copy to Document, with each other open document; nothing when there is none.
    Documents,
    SelectByName,
}

/// Opens the New Color Swatch, New Tint Swatch and New Gradient Swatch dialogs.
pub(super) const NEW_DIALOG: &str = "app.newColorSwatchDialog";

/// Opens the New Mixed Ink Swatch dialog, with `group` for a swatch of that mixed ink group.
const MIXED_DIALOG: &str = "app.mixedInkDialog";

/// The items that make a new swatch, at the head of the panel menu.
pub(super) const NEW_SWATCH_ENTRIES: &[PanelMenuEntry] = &[
    PanelMenuEntry {
        id: "new-color",
        label: "New Color Swatch…",
        // Among a mixed ink group's swatches the new one is another of them.
        command: |s| match &s.adds_to {
            Some(group) => Act::Run(MIXED_DIALOG, json!({ "group": group })),
            None => Act::Run(NEW_DIALOG, json!({})),
        },
        enabled: always,
    },
    PanelMenuEntry { id: "new-mixed-ink", label: "New Mixed Ink Swatch…", command: |_| Act::Run(MIXED_DIALOG, json!({})), enabled: needs_spot },
    PanelMenuEntry {
        id: "new-mixed-ink-group",
        label: "New Mixed Ink Group…",
        command: |_| Act::Run("app.mixedInkGroupDialog", json!({})),
        enabled: needs_spot,
    },
    PanelMenuEntry { id: "new-tint", label: "New Tint Swatch…", command: |_| Act::Run(NEW_DIALOG, json!({ "kind": "tint" })), enabled: can_tint },
    PanelMenuEntry {
        id: "new-gradient",
        label: "New Gradient Swatch…",
        command: |_| Act::Run(NEW_DIALOG, json!({ "kind": "gradient" })),
        enabled: always,
    },
];

const DUPLICATE: PanelMenuEntry = PanelMenuEntry {
    id: "duplicate",
    label: "Duplicate Swatch",
    command: |s| Act::Duplicate { names: s.duplicable.clone(), spot: false },
    enabled: can_duplicate,
};

const DELETE: PanelMenuEntry = PanelMenuEntry { id: "delete", label: "Delete Swatch", command: delete, enabled: can_delete };

const MERGE: PanelMenuEntry = PanelMenuEntry { id: "merge", label: "Merge Swatches", command: |s| Act::Merge(s.names.clone()), enabled: can_merge };

const SELECT_UNUSED: PanelMenuEntry =
    PanelMenuEntry { id: "select-unused", label: "Select All Unused", command: |_| Act::SelectUnused, enabled: always };

const OPTIONS: PanelMenuEntry = PanelMenuEntry { id: "options", label: "Swatch Options…", command: options, enabled: has_options };

fn one_swatch(s: &PanelState) -> Option<Reason> {
    (s.names.len() != 1 || !s.groups.is_empty()).then_some("Select one swatch")
}

const FIND_COLOR: PanelMenuEntry = PanelMenuEntry {
    id: "find-color",
    label: "Find This Color…",
    command: |s| Act::Run("app.findColor", json!({ "swatch": s.names.first() })),
    enabled: one_swatch,
};

pub(super) const ADD_PLACED_SPOTS: &str = "swatch.addPlacedSpots";

const LIST_ENTRIES: &[PanelMenuEntry] = &[
    DUPLICATE,
    DELETE,
    MERGE,
    SELECT_UNUSED,
    PanelMenuEntry { id: "add-unnamed", label: "Add Unnamed Colors", command: |_| Act::AddUnnamed, enabled: always },
    PanelMenuEntry {
        id: "add-placed-spots",
        label: "Add Spot Colors From Placed Graphics",
        command: |_| Act::AddPlacedSpots,
        enabled: |s| (!s.graphics).then_some("The document has no placed graphics"),
    },
];

const SORT_ENTRIES: &[PanelMenuEntry] = &[
    PanelMenuEntry { id: "all-name", label: "All Swatches by Name", command: |_| Act::Sort { by: "name", only: None }, enabled: always },
    PanelMenuEntry {
        id: "selected-name",
        label: "Selected Swatches by Name",
        command: |s| Act::Sort { by: "name", only: Some(s.names.clone()) },
        enabled: has_selection,
    },
    PanelMenuEntry { id: "all-value", label: "All Swatches by Color Values", command: |_| Act::Sort { by: "value", only: None }, enabled: always },
    PanelMenuEntry {
        id: "selected-value",
        label: "Selected Swatches by Color Values",
        command: |s| Act::Sort { by: "value", only: Some(s.names.clone()) },
        enabled: has_selection,
    },
];

const DIALOG_ENTRIES: &[PanelMenuEntry] = &[
    OPTIONS,
    FIND_COLOR,
    PanelMenuEntry { id: "color-theme", label: "Color Theme…", command: |_| Act::Open("swatch.addColorTheme"), enabled: always },
    PanelMenuEntry { id: "ink-manager", label: "Ink Manager…", command: |_| Act::Run("app.inkManager", json!({})), enabled: always },
    PanelMenuEntry { id: "rgb-to-cmyk", label: "Convert RGB to CMYK", command: |_| Act::RgbToCmyk, enabled: always },
    PanelMenuEntry { id: "load", label: "Load Swatches…", command: |_| Act::Run("app.loadSwatches", json!({})), enabled: always },
    PanelMenuEntry { id: "import", label: "Import Swatches…", command: |_| Act::Run("app.importSwatchesDialog", json!({})), enabled: always },
    PanelMenuEntry {
        id: "save",
        label: "Save Swatches for Exchange…",
        command: |_| Act::Run("app.saveSwatches", json!({})),
        enabled: |s| (!s.can_save).then_some("No color swatch to save"),
    },
];

const NEW_GROUP: PanelMenuEntry =
    PanelMenuEntry { id: "new-group", label: "New Color Group…", command: |_| Act::Run("app.newColorGroupDialog", json!({})), enabled: always };

/// What a colour group's row and the panel menu do with the groups selected.
const GROUP_ENTRIES: &[PanelMenuEntry] = &[
    PanelMenuEntry {
        id: "group-options",
        label: "Color Group Options…",
        command: |s| Act::Run("app.colorGroupOptionsDialog", json!({ "name": s.group() })),
        enabled: has_group,
    },
    PanelMenuEntry {
        id: "duplicate-group",
        label: "Duplicate Color Group",
        command: |s| Act::DuplicateGroup(s.group().cloned().unwrap_or_default()),
        enabled: has_group,
    },
    PanelMenuEntry {
        id: "ungroup",
        label: "Ungroup Color Group",
        command: |s| Act::Ungroup(s.group().cloned().unwrap_or_default()),
        enabled: has_group,
    },
    PanelMenuEntry { id: "delete-group", label: "Delete Color Group", command: |s| Act::DeleteGroups(s.groups.clone()), enabled: can_delete_groups },
];

pub(super) const PANEL_MENU: &[MenuRow] = &[
    MenuRow::Entries(NEW_SWATCH_ENTRIES),
    MenuRow::Separator,
    MenuRow::Entries(LIST_ENTRIES),
    MenuRow::Submenu("Sort", SORT_ENTRIES),
    MenuRow::Separator,
    MenuRow::Entries(&[NEW_GROUP]),
    MenuRow::Entries(GROUP_ENTRIES),
    MenuRow::Separator,
    MenuRow::Sizes,
    MenuRow::Separator,
    MenuRow::Entries(DIALOG_ENTRIES),
    MenuRow::ResetDefaults,
];

pub(super) const GROUP_ROW_MENU: &[MenuRow] =
    &[MenuRow::Entries(GROUP_ENTRIES), MenuRow::Entries(&[NEW_GROUP]), MenuRow::Separator, MenuRow::SelectByName];

/// The menu of a mixed ink group's parent row.
pub(super) const MIXED_GROUP_ROW_MENU: &[MenuRow] = &[
    MenuRow::Entries(&[
        PanelMenuEntry { id: "mixed-group-options", label: "Mixed Ink Group Options…", command: options, enabled: has_mixed_group },
        PanelMenuEntry {
            id: "convert-mixed-group",
            label: "Convert Mixed Ink Swatches to Process",
            command: |s| Act::ConvertMixed(json!({ "group": s.mixed_group() })),
            enabled: has_mixed_group,
        },
        DELETE,
    ]),
    MenuRow::Separator,
    MenuRow::SelectByName,
];

pub(super) const SWATCH_ROW_MENU: &[MenuRow] = &[
    MenuRow::Entries(&[OPTIONS]),
    MenuRow::MixedInks(&[PanelMenuEntry {
        id: "convert-mixed",
        label: "Convert to Process",
        command: |s| Act::ConvertMixed(json!({ "names": s.mixes })),
        enabled: always,
    }]),
    MenuRow::Entries(&[DUPLICATE, DELETE, MERGE]),
    MenuRow::Submenu("Sort", SORT_ENTRIES),
    MenuRow::Entries(&[SELECT_UNUSED]),
    MenuRow::ColorGroups,
    MenuRow::Entries(&[
        PanelMenuEntry {
            id: "new-group-with",
            label: "New Color Group from Selection",
            command: |s| Act::NewGroup(json!({ "swatches": s.ordinary })),
            enabled: |s| match (s.ordinary.is_empty(), s.in_mixed_group) {
                (true, _) => Some("Special swatches stay at the top of the list"),
                (false, true) => Some(STAY_IN_GROUP),
                (false, false) => None,
            },
        },
        PanelMenuEntry {
            id: "apply-stroke",
            label: "Apply to Stroke",
            command: |s| Act::ApplyStroke(s.options.clone().unwrap_or_default()),
            enabled: has_options,
        },
    ]),
    MenuRow::Documents,
    MenuRow::Separator,
    MenuRow::SelectByName,
];

/// What a menu shows besides its items' own state.
pub(super) struct MenuCx<'a> {
    pub(super) lang: &'a str,
    pub(super) view: SwatchesView,
    pub(super) groups: &'a [ColorGroup],
    /// The active document.
    pub(super) identity: DocKey,
    /// The other open documents, by title.
    pub(super) documents: &'a [(DocKey, String)],
}

fn entries(ui: &mut Ui, lang: &str, state: &PanelState, entries: &[PanelMenuEntry]) -> Option<Act> {
    let mut chosen = None;
    for entry in entries {
        let item = MenuItem::new(tr(lang, entry.label).to_owned()).id_salt(entry.id);
        let off = if state.defaults && !FOR_DEFAULTS.contains(&entry.id) { Some(NEEDS_DOCUMENT) } else { (entry.enabled)(state) };
        let item = match off {
            Some(reason) => item.disabled_reason(tr(lang, reason).to_owned()),
            None => item,
        };
        if item.show(ui).ran {
            chosen = Some((entry.command)(state));
        }
    }
    chosen
}

fn named_item(ui: &mut Ui, label: String, salt: impl egui::AsIdSalt) -> bool {
    MenuItem::new(label).id_salt(salt).show(ui).ran
}

/// Draws the menu `rows` for `state`; what its chosen item asks for.
pub(super) fn draw(ui: &mut Ui, cx: &MenuCx<'_>, state: &PanelState, rows: &[MenuRow]) -> Option<Act> {
    let lang = cx.lang;
    let mut chosen = None;
    for row in rows {
        match row {
            MenuRow::Entries(list) => chosen = entries(ui, lang, state, list).or(chosen),
            MenuRow::MixedInks(list) => {
                if !state.mixes.is_empty() {
                    chosen = entries(ui, lang, state, list).or(chosen);
                }
            }
            MenuRow::Submenu(label, list) => {
                let _ = Menu::submenu_row(ui, tr(lang, label).to_owned(), |ui, _| chosen = entries(ui, lang, state, list).or(chosen.take()));
            }
            MenuRow::Separator => {
                Divider::horizontal().show(ui);
            }
            MenuRow::Sizes => {
                for size in SwatchSize::ALL {
                    if MenuItem::new(tr(lang, size.label()).to_owned()).id_salt(("size", size.id())).radio_mark(cx.view.size == size).show(ui).ran {
                        chosen = Some(Act::Run("swatches.view", json!({ "size": size.id() })));
                    }
                }
            }
            MenuRow::ResetDefaults => {
                if state.defaults && named_item(ui, tr(lang, "Reset Default Swatches").to_owned(), "reset-defaults") {
                    chosen = Some(super::defaults::reset());
                }
            }
            MenuRow::ColorGroups => {
                // Special swatches and those of a mixed ink group stay where they are.
                let to = |group: Option<&str>| Act::MoveToGroup { names: state.ordinary.clone(), group: group.map(str::to_owned) };
                let _ = Menu::submenu_row_enabled(
                    ui,
                    tr(lang, "Move to Color Group").to_owned(),
                    !state.ordinary.is_empty() && !state.in_mixed_group && !state.defaults,
                    |ui, _| {
                        if named_item(ui, tr(lang, "(Top Level)").to_owned(), "top-level") {
                            chosen = Some(to(None));
                        }
                        for g in cx.groups {
                            if named_item(ui, g.name.clone(), ("group", &g.name)) {
                                chosen = Some(to(Some(&g.name)));
                            }
                        }
                    },
                );
            }
            MenuRow::Documents if cx.documents.is_empty() => {}
            MenuRow::Documents => {
                let _ = Menu::submenu_row_enabled(ui, tr(lang, "Copy to Document").to_owned(), !state.names.is_empty(), |ui, _| {
                    for (doc, title) in cx.documents {
                        if named_item(ui, title.clone(), ("document", doc)) {
                            let held = state.options.as_deref().unwrap_or_default();
                            chosen = Some(Act::Copy { drag: ColorDrag::rows(cx.identity, held, state.names.clone()), to: *doc });
                        }
                    }
                });
            }
            MenuRow::SelectByName => chosen = select_by_name(ui, lang).or(chosen),
        }
    }
    chosen
}

/// Select by Name alone: the menu of the list's empty part, and the end of a colour group's.
pub(super) fn select_by_name(ui: &mut Ui, lang: &str) -> Option<Act> {
    named_item(ui, tr(lang, SELECT_BY_NAME).to_owned(), SELECT_BY_NAME).then_some(Act::SelectByName)
}

pub(super) fn run(app: &mut DesignApp, acts: Vec<Act>) {
    for act in acts {
        act.run(app);
    }
}

impl Act {
    fn run(self, app: &mut DesignApp) {
        if app.session.active().is_none() {
            return super::defaults::run(app, self);
        }
        match self {
            Act::Run(id, params) => {
                execute(app, id, params);
            }
            Act::Open(id) => crate::menus::activate(app, id, &Value::Null),
            Act::ApplyStroke(name) => {
                let _ = crate::panels::apply_swatch(app, true, &name, None);
            }
            Act::RgbToCmyk => rgb_to_cmyk(app),
            Act::New(target) => {
                let Ok(params) = crate::panels::paint_params(app, target == "stroke") else { return };
                if let Some(made) = execute(app, "swatch.new", params) {
                    select_new(app, &made);
                }
            }
            Act::Duplicate { names, spot } => {
                let mut params = json!({ "names": names });
                if spot {
                    params["spot"] = json!(true);
                }
                if let Some(made) = execute(app, "swatch.duplicate", params) {
                    select_new(app, &made);
                }
            }
            Act::Delete(names) => crate::dialogs::delete_swatch::request(app, names),
            Act::DeleteMixedGroups { names, groups } => crate::dialogs::delete_swatch::request_mixed_groups(app, names, groups),
            Act::ConvertMixed(params) => {
                let Some(done) = execute(app, "swatch.convertMixedInk", params) else { return };
                let converted = strings(&done["converted"]);
                select(app, converted.iter().map(String::as_str));
                let text = converted_words(&app.ui.language, converted.len(), &strings(&done["spotPlatesLost"]));
                app.status_announced(text);
            }
            Act::Say(text) => say(app, text),
            Act::Merge(names) => {
                let into = names.first().cloned();
                if let Some(done) = execute(app, "swatch.merge", json!({ "names": names, "into": into })) {
                    select(app, done["into"].as_str());
                }
            }
            Act::SelectUnused => {
                let filter = app.ui.swatches_view.filter.id();
                let Some(found) = execute(app, "swatch.selectUnused", json!({ "filter": filter })) else { return };
                if names_in(&found).next().is_none() {
                    return say(app, "No unused swatches.");
                }
                select(app, names_in(&found));
                // Ahead of the swatches, the last of which stays in front.
                let parents = strings(&found["mixedInkGroups"]).into_iter().map(RowKey::MixedGroup);
                let (_, identity) = super::defaults::shown(app);
                let list = app.ui.lists.swatches.of(identity);
                let keys = parents.chain(list.keys().iter().cloned()).collect();
                list.set(keys);
            }
            Act::AddUnnamed => {
                let Some(done) = execute(app, "swatch.addUnnamed", json!({})) else { return };
                match names_in(&done).count() {
                    0 => return say(app, "No unnamed colors in use."),
                    n => say_added(app, n),
                }
                select(app, names_in(&done));
            }
            Act::AddPlacedSpots => {
                let Some(done) = execute(app, ADD_PLACED_SPOTS, json!({})) else { return };
                let added: Vec<&str> = done["spots"]["added"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if !added.is_empty() {
                    say_added(app, added.len());
                    select(app, added);
                } else if done["warnings"].as_array().is_none_or(Vec::is_empty) {
                    say(app, "Every spot color of the placed graphics has a swatch.");
                }
                // The files whose spot inks couldn't be read.
                let title = app.session.active().map(|st| st.title()).unwrap_or_default();
                app.show_warnings("Import Warnings", &title, &done);
            }
            Act::Sort { by, only } => {
                let mut params = json!({ "by": by, "scope": if only.is_some() { "selected" } else { "all" } });
                if let Some(names) = only {
                    params["names"] = json!(names);
                }
                if execute(app, "swatch.sort", params).is_some_and(|done| done["moved"] == 0) {
                    say(app, "Swatches already in order.");
                }
            }
            Act::Move { keys, to } => {
                let names = super::rows::swatch_names(&keys);
                let params = json!({ "names": names, "before": to.before, "group": to.group });
                let moved = groups::move_swatches(app, "swatch.move", params, &names, to.group.as_deref());
                announce_refusal(app, moved);
            }
            Act::MoveToGroup { names, group } => {
                // As a drag of them: in the list's order, not the order they were picked in.
                let mut order = super::defaults::shown(app).0.swatch_display_order();
                order.retain(|name| names.contains(name));
                let names = order;
                let params = json!({ "swatches": names, "group": group });
                let moved = groups::move_swatches(app, "swatch.moveToGroup", params, &names, group.as_deref());
                announce_refusal(app, moved);
            }
            Act::NewGroup(params) => {
                let made = groups::create(app, params).map(|_| ());
                announce_refusal(app, made);
            }
            Act::DuplicateGroup(name) => {
                let made = groups::duplicate(app, &name);
                announce_refusal(app, made);
            }
            Act::Ungroup(name) => {
                let done = groups::ungroup(app, &name);
                announce_refusal(app, done);
            }
            Act::DeleteGroups(names) => crate::dialogs::delete_swatch::request_groups(app, names),
            Act::Copy { drag, to } => copy_rows(app, &drag, to),
            Act::SelectByName => {}
        }
    }
}

/// Runs a command; a refusal goes to the status line and the live region.
pub(super) fn execute(app: &mut DesignApp, id: &str, params: Value) -> Option<Value> {
    app.run(id, params).map_err(|e| app.status_announced(e)).ok()
}

/// Convert RGB to CMYK, with what it did in the status bar.
fn rgb_to_cmyk(app: &mut DesignApp) {
    let Some(done) = execute(app, "prepress.convertRgbToCmyk", json!({"scope": "swatches", "images": false})) else { return };
    let lang = app.ui.language.clone();
    let mut said = match done["swatches"].as_u64() {
        None | Some(0) => tr(&lang, "No RGB swatches to convert").to_owned(),
        Some(1) => tr(&lang, "1 RGB swatch converted to CMYK").to_owned(),
        Some(n) => tr(&lang, "{n} RGB swatches converted to CMYK").replace("{n}", &n.to_string()),
    };
    if done["skippedLocked"].as_array().is_some_and(|names| !names.is_empty()) {
        said = format!("{said}; {}", tr(&lang, "locked swatches stay RGB"));
    }
    if done["warnings"].is_array() {
        said = format!("{said}; {}", tr(&lang, "color management is off, so no profile was used"));
    }
    app.status_announced(said);
}

/// A refusal goes to the status line and the live region.
fn announce_refusal(app: &mut DesignApp, done: Result<(), String>) {
    if let Err(e) = done {
        app.status_announced(e);
    }
}

pub(super) fn say(app: &mut DesignApp, text: &str) {
    let text = tr(&app.ui.language, text).to_owned();
    app.status_announced(text);
}

fn say_added(app: &mut DesignApp, count: usize) {
    if count == 1 {
        return say(app, "Added 1 swatch.");
    }
    let text = tr(&app.ui.language, "Added {n} swatches.").replace("{n}", &count.to_string());
    app.status_announced(text);
}

/// The names in the list `value`.
fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// What `swatch.convertMixedInk` did: `converted` swatches, and the spot inks `lost` that nothing uses any more.
pub(crate) fn converted_words(lang: &str, converted: usize, lost: &[String]) -> String {
    let text = groups::counted(lang, "Converted 1 swatch.", "Converted {n} swatches.", converted);
    let plates = match lost {
        [] => return text,
        [ink] => tr(lang, "The {name} plate is no longer used by mixed inks.").replace("{name}", &crate::rtl::isolate(ink)),
        inks => {
            let names = inks.iter().map(|ink| crate::rtl::isolate(ink)).collect::<Vec<_>>().join(", ");
            tr(lang, "The {names} plates are no longer used by mixed inks.").replace("{names}", &names)
        }
    };
    format!("{text} {plates}")
}

/// The swatches a result lists in `names`, or the one in `name`.
fn names_in(result: &Value) -> impl Iterator<Item = &str> {
    let listed = result["names"].as_array();
    let one = if listed.is_none() { result["name"].as_str() } else { None };
    listed.into_iter().flatten().filter_map(Value::as_str).chain(one)
}

/// Selects the listed swatches `names`, the last of them in front.
pub(super) fn select<'n>(app: &mut DesignApp, names: impl IntoIterator<Item = &'n str>) {
    let (doc, identity) = super::defaults::shown(app);
    let keys = names.into_iter().filter_map(|name| row_key(&doc, name)).collect();
    app.ui.lists.swatches.of(identity).set(keys);
}

fn select_new(app: &mut DesignApp, made: &Value) {
    select_made(app, &names_in(made).map(str::to_owned).collect::<Vec<_>>());
}

/// Selects the swatches just made, and says so when a spot colour got a second plate.
pub(super) fn select_made(app: &mut DesignApp, made: &[String]) {
    select(app, made.iter().map(String::as_str));
    let (doc, _) = super::defaults::shown(app);
    if made.iter().any(|name| doc.swatch(name).is_some_and(|w| w.kind() == SwatchKind::Spot)) {
        say(app, "A copy of a spot color prints on its own plate.");
    }
}
