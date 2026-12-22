//! The actions of a panel as its menus and buttons show them: each with its name, what it runs or why it can't, and what
//! else there is to say about it. The panel menu, the row menu and the footer of a panel show the same entries.

use craft_ui_widgets::contract::{Props as _, Show as _};
use craft_ui_widgets::display::Divider;
use craft_ui_widgets::menu::{Menu, MenuItem};

/// The mark of a row that shows a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Check(bool),
    /// One of several rows of which one is chosen.
    Radio(bool),
}

/// An action as a button or a menu row shows it; `R` is what the panel runs for it.
#[derive(Clone, Debug)]
pub(crate) struct Entry<R> {
    pub id: &'static str,
    pub label: String,
    /// What it does beyond its label: what it applies to and which rows it skips.
    notes: Vec<String>,
    mark: Option<Mark>,
    /// Tells rows with the same `id` apart.
    of: u64,
    /// What it runs, or why it can't.
    pub run: Result<R, String>,
}

impl<R> Entry<R> {
    pub fn new(id: &'static str, label: String, run: Result<R, String>) -> Self {
        Entry { id, label, notes: Vec::new(), mark: None, of: 0, run }
    }

    pub fn notes(mut self, notes: impl IntoIterator<Item = String>) -> Self {
        self.notes.extend(notes);
        self
    }

    pub fn check(mut self, on: bool) -> Self {
        self.mark = Some(Mark::Check(on));
        self
    }

    pub fn radio(mut self, on: bool) -> Self {
        self.mark = Some(Mark::Radio(on));
        self
    }

    pub fn of(mut self, of: u64) -> Self {
        self.of = of;
        self
    }

    /// The text of its tooltip and description: why it can't run, else its notes.
    pub fn explanation(&self) -> Option<String> {
        match &self.run {
            Err(reason) => Some(reason.clone()),
            Ok(_) => (!self.notes.is_empty()).then(|| self.notes.join("\n")),
        }
    }

    /// The entry as a menu row; whether it was chosen.
    fn show(&self, ui: &mut egui::Ui) -> bool {
        let mut item = MenuItem::new(self.label.clone()).id_salt((self.id, self.of));
        item = match self.mark {
            Some(Mark::Check(on)) => item.check(on),
            Some(Mark::Radio(on)) => item.radio_mark(on),
            None => item,
        };
        if let Some(text) = self.explanation() {
            item = if self.run.is_ok() { item.tooltip(text.clone()).description(text) } else { item.disabled_reason(text) };
        }
        item.show(ui).ran
    }
}

/// A part of a menu.
#[derive(Clone, Debug)]
pub(crate) enum Part<R> {
    Row(Entry<R>),
    Rule,
    Submenu(String, Vec<Entry<R>>),
}

/// Shows `parts` as the rows of the open menu. Returns what the chosen row runs.
pub(crate) fn show<R: Clone>(ui: &mut egui::Ui, parts: &[Part<R>]) -> Option<R> {
    let mut chosen = None;
    let mut row = |ui: &mut egui::Ui, entry: &Entry<R>| {
        if entry.show(ui) {
            chosen = entry.run.clone().ok();
        }
    };
    for part in parts {
        match part {
            Part::Row(entry) => row(ui, entry),
            Part::Rule => {
                Divider::horizontal().show(ui);
            }
            Part::Submenu(label, entries) => {
                let _ = Menu::submenu_row(ui, label.clone(), |ui, _| {
                    for entry in entries {
                        row(ui, entry);
                    }
                });
            }
        }
    }
    chosen
}
