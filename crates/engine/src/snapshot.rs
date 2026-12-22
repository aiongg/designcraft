//! A document apart from its session: what a background export takes to another thread, and the
//! session it makes of it there, so an export command runs on it unchanged.

use std::sync::Arc;

use designcraft_compose::Cache;

use crate::{DocState, Prefs, Result, Session, presets};

/// The active document as it is now, with everything of its session an export reads. Later edits,
/// undo, switching or closing the document don't reach it; its fonts stay loaded while it lives.
pub(crate) struct Snapshot {
    state: DocState,
    cache: Arc<Cache>,
    prefs: Prefs,
    preset_place: presets::Place,
    preset_cache: presets::Cache,
    presets_revision: u64,
    preset_defaults: presets::Defaults,
    user_dictionaries: Arc<designcraft_doc::UserDictionaries>,
}

impl Snapshot {
    /// A data-merge preview's fill is session state: the snapshot holds
    /// the template.
    pub(crate) fn of(s: &Session) -> Result<Snapshot> {
        let mut state = s.doc()?.clone_without_history();
        if let Some(template) = state.preview_stash.take() {
            state.doc = template;
            state.preview_record = None;
        }
        Ok(Snapshot {
            state,
            cache: s.cache.clone(),
            prefs: s.prefs.clone(),
            preset_place: s.preset_place.share(),
            preset_cache: presets::Cache::full(s),
            presets_revision: s.presets_revision,
            preset_defaults: s.preset_defaults.clone(),
            user_dictionaries: s.user_dictionaries.clone(),
        })
    }

    pub(crate) fn uid(&self) -> u64 {
        self.state.uid
    }

    pub(crate) fn document(&self) -> &designcraft_doc::Document {
        &self.state.doc
    }

    /// A session with this document alone. It reads the compositions of the session it came from
    /// and keeps its own apart, so neither evicts the other's.
    pub(crate) fn into_session(self) -> Session {
        let mut s = Session::new();
        s.docs = vec![self.state];
        s.active = Some(0);
        s.cache = Arc::new(Cache::over(self.cache));
        s.prefs = self.prefs;
        // Read already: a preset changed or deleted since doesn't change the export.
        s.preset_place = self.preset_place;
        s.preset_cache = self.preset_cache;
        s.presets_revision = self.presets_revision;
        s.preset_defaults = self.preset_defaults;
        s.user_dictionaries = self.user_dictionaries;
        s
    }
}
