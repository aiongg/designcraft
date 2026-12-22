//! One pass of the Links panel, in three steps, since the framework runs a body to measure it before the run that shows
//! it, and measures some panels whole.
//!
//! [`Pass::of`] works out what the pass shows. It takes what can be taken only once (the worker's answer, a press that
//! arms select-by-name) and leaves that alone in a measuring run. The body reads the app and changes a copy of the
//! panel's state ([`Draft`]), so every run of it lays out the same rows and none has an effect. [`Pass::finish`] then
//! keeps the copy of the run that showed the panel, says what is to be announced and runs what was chosen; a measuring
//! run never gets there.

use std::sync::Arc;

use craft_ui_widgets::contract::{ColumnLayout, Politeness, announce};
use craft_ui_widgets::runtime::{focus, measure};
use designcraft_doc::{Document, StoryId};
use egui::{Id, Rect, Ui};
use serde_json::json;

use super::menu::{self, Run};
use super::navigate::{self, Followed};
use super::rows::Model;
use super::state::LinksView;
use super::{LinkKey, columns, eps, link_rows};
use crate::DesignApp;
use crate::list_select::{DocKey, ListSelection, NameSelect};

/// Whether what `ui` shows is only measured.
pub(super) fn measuring(ui: &Ui) -> bool {
    ui.is_sizing_pass() || measure::active(ui.ctx())
}

/// The list of links of document `doc`.
pub(super) fn list_id(doc: DocKey) -> Id {
    Id::unique(("links_list", doc))
}

/// Where the list's area on the screen is kept.
pub(super) fn area_memory(doc: DocKey) -> Id {
    list_id(doc).with("area")
}

/// Where it is kept whether the row menu is open.
pub(super) fn menu_memory(doc: DocKey) -> Id {
    list_id(doc).with("row-menu")
}

/// A story placed with Place and Link.
pub(super) struct LinkedStory {
    pub story: StoryId,
    pub parent: StoryId,
    /// The parent has changed since the story copied it, or is gone.
    pub out_of_date: bool,
}

/// The linked stories of `doc`, as `story.links` lists them.
fn linked_stories(doc: &Document) -> Vec<LinkedStory> {
    let linked = doc.stories.values().filter_map(|story| story.link.map(|(parent, rev)| (story.id, parent, rev)));
    let out_of_date = |parent: StoryId, rev: u64| doc.story(parent).is_none_or(|parent| parent.rev != rev);
    linked.map(|(story, parent, rev)| LinkedStory { story, parent, out_of_date: out_of_date(parent, rev) }).collect()
}

/// What a run of the body works on and may change.
#[derive(Clone)]
pub(super) struct Draft {
    pub view: LinksView,
    /// The selected rows; [`ListSelection::of`] the pass's document gives them.
    pub picked: ListSelection<LinkKey>,
    pub columns: Option<ColumnLayout>,
    /// The list's area on the screen.
    pub area: Rect,
    /// Whether the row menu is open.
    pub menu_open: bool,
    /// Whether select-by-name was chosen.
    pub name_a_row: bool,
    /// What the user chose to do.
    pub run: Option<Run>,
}

/// The links of the active document.
pub(super) struct Listed {
    pub doc: DocKey,
    pub document: Arc<Document>,
    pub model: Arc<Model>,
    /// The files can't be checked: the statuses may be old.
    pub unavailable: bool,
    /// The row the list scrolls to.
    pub reveal: Option<LinkKey>,
    /// The panel scrolls to the list, which it cut off in the last pass.
    pub show_list: bool,
    /// Select-by-name, and whether it holds this pass's press.
    pub names: NameSelect,
    pub held: bool,
    pub draft: Draft,
    say: Option<String>,
}

impl Listed {
    fn of(app: &mut DesignApp, ui: &Ui, room: f32, measuring: bool, lang: &str) -> Option<Self> {
        let (values, unavailable) = link_rows(app, ui, measuring)?;
        let st = app.session.active()?;
        let doc = (st.uid, st.identity_epoch);
        let mut view = app.ui.links_views.get(doc).cloned().unwrap_or_default();
        let mut picked = app.ui.lists.links.clone();
        let model = view.model(&values, lang);
        keep_selection(picked.of(doc), &model);
        let ctx = ui.ctx();
        let area = ctx.data(|d| d.get_temp::<Rect>(area_memory(doc))).unwrap_or(Rect::NOTHING);
        let menu_open = ctx.data(|d| d.get_temp::<bool>(menu_memory(doc))).unwrap_or_default();
        let mut names = NameSelect::load(ctx, list_id(doc), lang);
        let mut held = false;
        let mut followed = Followed::default();
        if !model.rows.is_empty() {
            followed = navigate::follow(st, &mut view, picked.of(doc), &model, lang);
            if !measuring {
                // The area is the last pass's: an Alt+Cmd press there arms select-by-name before the list sees it.
                held = names.before(ui, area, list_id(doc));
                names.clone().keep(ctx);
            }
        }
        let top = ui.cursor().top();
        let in_view = area.is_positive() && area.top() >= top && area.bottom() <= top + room;
        let columns = app.ui.links_columns.clone();
        Some(Listed {
            doc,
            document: Arc::clone(&st.doc),
            model,
            unavailable,
            reveal: followed.reveal,
            show_list: followed.reveal.is_some() && !in_view,
            names,
            held,
            draft: Draft { view, picked, columns, area, menu_open, name_a_row: false, run: None },
            say: followed.say,
        })
    }
}

/// Drops the selected rows the list no longer has. A placement whose group is down to one row is selected as that row.
fn keep_selection(picked: &mut ListSelection<LinkKey>, model: &Model) {
    for key in picked.keys().to_vec() {
        if let Some(now) = model.current(key).filter(|now| *now != key)
            && !picked.contains(&now)
        {
            picked.rename(&key, now);
        }
    }
    picked.settle(|key| model.knows(*key));
}

/// What a run of the body leaves for [`Pass::finish`].
#[derive(Default)]
pub(super) struct Outcome {
    pub draft: Option<Draft>,
    /// The linked story whose Update was pressed.
    pub update_story: Option<StoryId>,
}

/// What one pass of the panel shows.
pub(super) struct Pass {
    pub lang: String,
    pub stories: Vec<LinkedStory>,
    /// The line under the list.
    pub summary: String,
    /// `None` without a document.
    pub listed: Option<Listed>,
}

impl Pass {
    /// What the panel, `room` points high, shows in `ui`. Changes nothing when `measuring`.
    pub fn of(app: &mut DesignApp, ui: &Ui, room: f32, measuring: bool) -> Self {
        let lang = app.ui.language.clone();
        let listed = Listed::of(app, ui, room, measuring, &lang);
        let summary = listed.as_ref().map_or_else(|| Model::default().summary(&lang), |listed| listed.model.summary(&lang));
        let stories = app.session.active().map(|st| linked_stories(&st.doc)).unwrap_or_default();
        Pass { lang, stories, summary, listed }
    }

    /// Keeps what the run that showed the panel left, and does what the user asked for in it.
    pub fn finish(self, app: &mut DesignApp, ctx: &egui::Context, outcome: Outcome) {
        if let Some((listed, draft)) = self.listed.zip(outcome.draft) {
            let doc = listed.doc;
            let Draft { view, picked, columns, area, menu_open, name_a_row, run } = draft;
            *app.ui.links_views.of(doc) = view;
            app.ui.lists.links = picked;
            if columns != app.ui.links_columns {
                app.ui.links_columns = columns;
                app.ui.links_views.drop_hidden_sorts(&columns::layout(app.ui.links_columns.as_ref()));
            }
            ctx.data_mut(|d| {
                d.insert_temp(area_memory(doc), area);
                d.insert_temp(menu_memory(doc), menu_open);
            });
            if name_a_row {
                let mut names = listed.names;
                names.arm(ctx, list_id(doc));
                names.keep(ctx);
            }
            if let Some(text) = listed.say {
                announce(ctx, text, Politeness::Polite);
            }
            eps::say_converted(ctx, doc, listed.model.values(), &self.lang);
            say_counts(ctx, doc, &listed.model, self.summary);
            if let Some(run) = run {
                menu::run(app, run);
            }
        }
        if let Some(story) = outcome.update_story {
            // A refusal is already in the status line.
            let _ = app.run("story.updateLink", json!({"story": story.0}));
        }
    }
}

/// The summary line last shown, and the document it was of.
type Counted = (DocKey, String);

/// Announces the summary line `text` of document `doc` when its counts changed while the list isn't focused; the first
/// line of a document isn't announced, nor are counts still being found out.
fn say_counts(ctx: &egui::Context, doc: DocKey, model: &Model, text: String) {
    if model.checking() {
        return;
    }
    let memory = Id::unique("links_summary");
    let last = ctx.data(|d| d.get_temp::<Counted>(memory));
    let changed = last.as_ref().is_some_and(|(of, line)| *of == doc && *line != text);
    if changed && !focus::has(ctx, list_id(doc)) {
        announce(ctx, text.clone(), Politeness::Polite);
    }
    if last.is_none_or(|(of, line)| of != doc || line != text) {
        ctx.data_mut(|d| d.insert_temp::<Counted>(memory, (doc, text)));
    }
}
