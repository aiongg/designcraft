//! The keys a focused text field of the Story Editor leaves to the document: Cut, Copy, Paste, Undo and Redo act on the
//! document's own selection, which the editor keeps equal to the field's. Taken by the field they would copy and put
//! back the labels the editor draws instead of the markers they stand for. Select All stays the field's, which selects
//! the text of its block. The shortcut of Edit in Story Editor goes back to the layout.
//!
//! The craft UI runtime reads a pass's keys before the pass draws, so [`FieldKeys`] takes them out of the window's
//! input ahead of it, and the editor's body runs them in the pass. It works in each window's own input, since a
//! floating panel can be an OS window of its own.

use craft_keymap::{Chord, Key, Mods, Platform};
use egui::{Event, RawInput, ViewportId, ViewportIdMap};

/// A key press or clipboard event taken from the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    Copy,
    Cut,
    /// The pasted text, and whether it goes in without formatting.
    Paste(String, bool),
    Undo,
    Redo,
    /// The selection grows by a word, to the left or the right, as it does in the layout.
    ExtendByWord(bool),
    /// Enter with a footnote's reference selected opens or closes the footnote.
    ToggleNote(u64),
    /// The shortcut of Edit in Story Editor.
    BackToLayout,
}

/// What is taken from a window: the chords that go back to the layout, and while the focus is in a field whose selection
/// is the document's, the editing keys.
#[derive(Clone, Debug)]
pub(super) struct Armed {
    /// The number of the editor's window that has the focus.
    pub(super) window: u32,
    pub(super) platform: Platform,
    pub(super) back: Vec<Chord>,
    pub(super) edits: bool,
    /// The footnote whose reference is selected.
    pub(super) note: Option<u64>,
}

/// The windows with the focus in the editor, and what was taken from each for its next pass.
#[derive(Default)]
pub(super) struct FieldKeys {
    armed: ViewportIdMap<Armed>,
    /// What was taken, with the number of the editor's window it is meant for.
    taken: ViewportIdMap<(u32, Vec<Taken>)>,
}

impl egui::Plugin for FieldKeys {
    fn debug_name(&self) -> &'static str {
        "designcraft_story_editor_keys"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut RawInput) {
        // What no pass ran is dropped: a paste must not come later, out of nowhere.
        self.taken.remove(&input.viewport_id);
        // The body arms the window again in each pass it has the focus.
        let Some(armed) = self.armed.remove(&input.viewport_id) else { return };
        let held = ctx.input_for(input.viewport_id, |i| i.modifiers);
        let taken = take(&armed, held, input);
        self.taken.insert(input.viewport_id, (armed.window, taken));
    }
}

/// What `press` stands for in a field, if the document takes it.
fn command(armed: &Armed, key: egui::Key, modifiers: egui::Modifiers) -> Option<Taken> {
    let key = Key::from_egui(key)?;
    let chord = Chord::new(Mods::from_egui(&modifiers, armed.platform), key);
    if armed.back.iter().any(|back| back.effective(armed.platform) == chord) {
        return Some(Taken::BackToLayout);
    }
    if !armed.edits {
        return None;
    }
    let shifted = Mods { shift: true, ..Mods::CMD };
    let by_word = if armed.platform.is_mac() { Mods { alt: true, shift: true, ..Mods::NONE } } else { shifted };
    match (chord.mods, chord.key) {
        (mods, Key::Z) if mods == Mods::CMD => Some(Taken::Undo),
        (mods, Key::Z) if mods == shifted => Some(Taken::Redo),
        (mods, Key::Y) if mods == Mods::CMD && !armed.platform.is_mac() => Some(Taken::Redo),
        (mods, Key::Left | Key::Right) if mods == by_word => Some(Taken::ExtendByWord(chord.key == Key::Left)),
        (Mods::NONE, Key::Enter) => armed.note.map(Taken::ToggleNote),
        _ => None,
    }
}

/// Takes the document's keys out of `input`, in order. `held` is the modifiers held before it.
fn take(armed: &Armed, mut held: egui::Modifiers, input: &mut RawInput) -> Vec<Taken> {
    let mut taken = Vec::new();
    // An input method that is composing keeps its keys.
    if input.events.iter().any(|event| matches!(event, Event::Ime(_))) {
        return taken;
    }
    // egui sends a clipboard event for a chord with more keys too, which stands for another command (Fit Frame to Content,
    // Paste in Place): only the plain chords, and Shift with Paste, are the clipboard's.
    input.events.retain(|event| {
        let mods = Mods::from_egui(&held, armed.platform);
        let shifted = mods.cmd && mods.shift;
        let paste = armed.edits && !mods.alt;
        let copy = paste && !shifted;
        let took = match event {
            Event::Copy if copy => Some(Taken::Copy),
            Event::Cut if copy => Some(Taken::Cut),
            Event::Paste(text) if paste => Some(Taken::Paste(text.clone(), shifted)),
            Event::Key { key, pressed: true, modifiers, .. } => command(armed, *key, *modifiers),
            Event::ModifiersChanged(now) => {
                held = *now;
                None
            }
            _ => None,
        };
        let keep = took.is_none();
        taken.extend(took);
        keep
    });
    taken
}

/// Registers [`FieldKeys`] on `ctx`: before the craft UI runtime, whose own input step reads the keys it leaves.
pub(crate) fn install(ctx: &egui::Context) {
    ctx.add_plugin(FieldKeys::default());
}

/// The editor has the focus in the window `ctx` is in: its next input leaves the document's keys here.
pub(super) fn arm(ctx: &egui::Context, armed: Armed) {
    let window: ViewportId = ctx.viewport_id();
    ctx.with_plugin(|keys: &mut FieldKeys| keys.armed.insert(window, armed));
}

/// What was taken from the window `ctx` is in for this pass, when it is meant for the editor's window `n`.
pub(super) fn taken(ctx: &egui::Context, n: u32) -> Vec<Taken> {
    let window = ctx.viewport_id();
    let own = |keys: &mut FieldKeys| {
        let meant = keys.taken.get(&window).is_some_and(|(of, _)| *of == n);
        if meant { keys.taken.remove(&window) } else { None }
    };
    ctx.with_plugin(own).flatten().map(|(_, taken)| taken).unwrap_or_default()
}
