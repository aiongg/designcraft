//! What the Links panel does with its selected rows. One model of the actions says for each whether it can run, on what,
//! under which name and why not; the footer, the panel menu and the row menu all show it.

use craft_ui_widgets::contract::{Props as _, Show as _};
use craft_ui_widgets::display::Divider;
use craft_ui_widgets::menu::{Menu, MenuItem};
use designcraft_doc::AssetId;
use serde_json::{Value, json};

use super::rows::{Model, Row};
use super::{LinkKey, navigate};
use crate::DesignApp;
use crate::content_links::update::Content;
use crate::dialogs::relink_forms;
use crate::i18n::tr;

const CHOOSE: &str = "Choose a link.";
const PART_OF_DOCUMENT: &str = "This graphic is part of the document: it has no file to update";
const MISSING: &str = "The file is missing: relink the graphic first";
const CHECKING: &str = "The file is still being checked";
const ANCHORED: &str = "This placement is anchored in text and can't be changed on its own: choose the graphic's own row";
const GRAPHICS_ONLY: &str = "This is for placed graphics, not for linked text files";
const FILES_ONLY: &str = "This is for links to files, not for linked objects and stories or placed pages";
const PARENT_MISSING: &str = "The parent is missing: relink it first";
const TEXT_NOT_EMBEDDED: &str = "A linked text file can't be embedded: Unlink keeps its text in the document";

/// What running an action does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Run {
    /// Relink… for a row, and the graphic it shows.
    Relink(LinkKey, Option<AssetId>),
    /// Relink to Folder…: the picker starts where a relink of `from` would; `assets` are the graphics looked for, `None`
    /// for the document's.
    RelinkFolder {
        from: Option<u64>,
        assets: Option<Vec<u64>>,
    },
    /// `links.update` with these parameters, asking first where edits would be lost.
    Update(Value),
    /// An update that takes in linked content, with the files' part of it as in `Update`, asking once first where edits would
    /// be lost.
    UpdateContent {
        files: Option<Value>,
        content: Content,
    },
    /// Relink Parent… for a linked object or story.
    RelinkParent(LinkKey),
    GoTo(LinkKey),
    Unembed(Vec<u64>),
    /// Unlink a row; `ask` names the file when its preview is all that would be kept.
    Unlink {
        key: LinkKey,
        ask: Option<String>,
    },
    /// The command `id`; `feature` names it when it fails.
    Command {
        feature: &'static str,
        id: &'static str,
        params: Value,
    },
}

/// An action as a button or a menu row shows it.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub id: &'static str,
    pub label: String,
    /// What it does beyond its label: what it applies to and which rows it skips.
    notes: Vec<String>,
    /// The state of a check row.
    check: Option<bool>,
    /// What it runs, or why it can't.
    pub run: Result<Run, String>,
}

impl Entry {
    fn new(id: &'static str, label: String, run: Result<Run, String>) -> Self {
        Entry { id, label, notes: Vec::new(), check: None, run }
    }

    fn notes(mut self, notes: impl IntoIterator<Item = String>) -> Self {
        self.notes.extend(notes);
        self
    }

    fn check(mut self, on: bool) -> Self {
        self.check = Some(on);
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
        let mut item = MenuItem::new(self.label.clone()).id_salt(self.id);
        if let Some(on) = self.check {
            item = item.check(on);
        }
        if let Some(text) = self.explanation() {
            item = if self.run.is_ok() { item.tooltip(text.clone()).description(text) } else { item.disabled_reason(text) };
        }
        item.show(ui).ran
    }
}

/// A part of a menu.
#[derive(Clone, Debug)]
pub(crate) enum Part {
    Row(Entry),
    Rule,
    Submenu(String, Vec<Entry>),
}

/// Shows `parts` as the rows of the open menu. Returns what the chosen row runs.
pub(crate) fn show(ui: &mut egui::Ui, parts: &[Part]) -> Option<Run> {
    let mut chosen = None;
    let mut row = |ui: &mut egui::Ui, entry: &Entry| {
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

/// The rows of the Links Panel Menu. The dock draws the menu apart from the panel, so they stand for the links the
/// panel last listed; no file is asked again for them.
pub(crate) fn panel_parts(app: &mut DesignApp) -> Vec<Part> {
    let Some(doc) = app.session.active().map(|st| (st.uid, st.identity_epoch)) else {
        return Actions::of(app, &[], None, &Model::default()).panel_menu();
    };
    let model = app.ui.links_views.get(doc).and_then(|view| view.model.clone()).unwrap_or_default();
    let picked = app.ui.lists.links.of(doc);
    let (keys, lead) = (picked.keys().to_vec(), picked.lead().copied());
    Actions::of(app, &keys, lead, &model).panel_menu()
}

/// A selected row and what `links.list` says of its link.
struct Pick<'a> {
    row: &'a Row,
    status: &'a str,
    /// Its file is missing, and the document has no more of it than a preview.
    preview_only: bool,
    /// One placement of several, anchored in text.
    anchored: bool,
    /// A linked text file changed in the layout.
    edited: bool,
}

impl<'a> Pick<'a> {
    fn of(row: &'a Row, model: &'a Model) -> Self {
        static UNLISTED: Value = Value::Null;
        let value = model.value(row.key).unwrap_or(&UNLISTED);
        let status = value["status"].as_str().unwrap_or_default();
        let anchored =
            |item: u64| value["uses"].as_array().into_iter().flatten().any(|used| used["id"].as_u64() == Some(item) && used["anchored"] == true);
        Pick {
            row,
            status,
            // An auto-embedded graphic keeps its full bytes even when its file is missing.
            preview_only: row.asset.is_some() && status == "missing" && value["autoEmbedded"] != true,
            anchored: matches!(row.key, LinkKey::Item(item) if anchored(item.0)),
            edited: value["edited"] == true,
        }
    }
}

/// The selected rows an action takes and those it skips.
#[derive(Default)]
struct Sifted {
    /// The graphics, each once.
    assets: Vec<u64>,
    /// The linked text files.
    stories: Vec<u64>,
    /// The linked objects and stories, for an action that takes them.
    content: Vec<u64>,
    /// Why the other rows are skipped, one reason a row.
    skipped: Vec<&'static str>,
    /// The files of the graphics chosen by one of several placements.
    placed: Vec<String>,
}

/// `{asset}` for one graphic, `{assets}` for several.
fn graphics_target(assets: &[u64]) -> Value {
    match assets {
        [asset] => json!({"asset": asset}),
        _ => json!({"assets": assets}),
    }
}

/// Every action of the panel for the rows selected in it.
pub(crate) struct Actions<'a> {
    /// The selected rows in pick order.
    picks: Vec<Pick<'a>>,
    /// Where the lead is in `picks`.
    lead: usize,
    /// The document's links, as `links.list` gives them.
    values: &'a [Value],
    /// A browser hands over files, not paths: nothing is looked up by name there.
    browser: bool,
    search_folder: bool,
    info_shown: bool,
    document: bool,
    lang: String,
}

impl<'a> Actions<'a> {
    /// The actions for the selected rows `keys` of `model`, in pick order, whose lead is `lead`.
    pub fn of(app: &DesignApp, keys: &[LinkKey], lead: Option<LinkKey>, model: &'a Model) -> Self {
        let picks: Vec<Pick<'a>> = keys.iter().filter_map(|key| model.find(*key)).map(|row| Pick::of(row, model)).collect();
        let lead = picks.iter().position(|pick| Some(pick.row.key) == lead).unwrap_or(picks.len().saturating_sub(1));
        Actions {
            picks,
            lead,
            values: model.values(),
            browser: in_browser(app),
            search_folder: app.ui.relink_search_folder,
            info_shown: app.ui.links_info_shown,
            document: app.session.active().is_some(),
            lang: app.ui.language.clone(),
        }
    }

    fn tr(&self, text: &str) -> String {
        tr(&self.lang, text).to_owned()
    }

    /// "2 selected"; `None` when nothing is.
    pub fn count(&self) -> Option<String> {
        (!self.picks.is_empty()).then(|| self.tr("{n} selected").replace("{n}", &self.picks.len().to_string()))
    }

    /// The row the one-row actions take, or why there is none.
    fn lead(&self) -> Result<&Pick<'a>, String> {
        self.picks.get(self.lead).ok_or_else(|| self.tr(CHOOSE))
    }

    /// The note of an action on the lead alone while several rows are selected.
    fn lead_note(&self) -> Option<String> {
        let lead = self.picks.get(self.lead).filter(|_| self.picks.len() > 1)?;
        Some(self.tr("Applies to {name} only").replace("{name}", &lead.row.name))
    }

    fn graphics(&self) -> impl Iterator<Item = &Pick<'a>> {
        self.picks.iter().filter(|pick| pick.row.asset.is_some())
    }

    /// Splits the selected rows into those `skips` has no reason against and the others. What is no link to a file is
    /// skipped.
    fn sift(&self, skips: impl Fn(&Pick<'a>) -> Option<&'static str>) -> Sifted {
        self.sift_all(|pick| if pick.row.key.is_file() { skips(pick) } else { Some(FILES_ONLY) })
    }

    /// [`Self::sift`] for an action that linked content has too: `skips` answers for its rows as well.
    fn sift_all(&self, skips: impl Fn(&Pick<'a>) -> Option<&'static str>) -> Sifted {
        let mut out = Sifted::default();
        for pick in &self.picks {
            if let Some(reason) = skips(pick) {
                out.skipped.push(reason);
                continue;
            }
            let (ids, id) = match (pick.row.key, pick.row.asset) {
                (LinkKey::Story(story) | LinkKey::PageStory(_, story), _) => (&mut out.stories, story.0),
                (LinkKey::LinkedItem(item), _) => (&mut out.content, item.0),
                (LinkKey::LinkedStory(story), _) => (&mut out.content, story.0),
                (_, Some(asset)) => (&mut out.assets, asset.0),
                (_, None) => continue,
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
            if matches!(pick.row.key, LinkKey::Item(_)) && !out.placed.contains(&pick.row.file) {
                out.placed.push(pick.row.file.clone());
            }
        }
        out
    }

    /// `run`, or why no selected row is taken: the reason they share, else `mixed`.
    fn taken(&self, sifted: &Sifted, mixed: &str, run: Run) -> Result<Run, String> {
        if !(sifted.assets.is_empty() && sifted.stories.is_empty() && sifted.content.is_empty()) {
            return Ok(run);
        }
        match sifted.skipped.as_slice() {
            [] => Err(self.tr(CHOOSE)),
            [first, more @ ..] if more.iter().all(|reason| reason == first) => Err(self.tr(first)),
            _ => Err(self.tr(mixed)),
        }
    }

    /// What an action on `sifted` reaches beyond the rows chosen, and what it skips.
    fn reach(&self, sifted: &Sifted) -> Vec<String> {
        let mut notes: Vec<String> = self.every_placement(&sifted.placed).into_iter().collect();
        if !sifted.skipped.is_empty() {
            let skips = self.tr("Skips {n} of the {m} selected links:");
            notes.push(skips.replace("{n}", &sifted.skipped.len().to_string()).replace("{m}", &self.picks.len().to_string()));
            for (at, reason) in sifted.skipped.iter().enumerate() {
                if sifted.skipped.iter().position(|other| other == reason) == Some(at) {
                    notes.push(self.tr(reason));
                }
            }
        }
        notes
    }

    /// The note of an action on whole graphics chosen by single placements, whose files are `files`.
    fn every_placement(&self, files: &[String]) -> Option<String> {
        match files {
            [] => None,
            [file] => Some(self.tr("Applies to every placement of {file}").replace("{file}", file)),
            _ => Some(self.tr("Applies to every placement of the selected graphics")),
        }
    }

    fn relink(&self) -> Entry {
        if self.picks.get(self.lead).is_some_and(|pick| pick.row.key.linked_content().is_some()) {
            return self.relink_parent();
        }
        let run = self.lead().and_then(|pick| match pick.row.key {
            LinkKey::Page(_) => Err(self.tr(FILES_ONLY)),
            LinkKey::Story(_) | LinkKey::PageStory(..) if self.browser => Err(self.tr("A linked text file can't be relinked in the browser")),
            LinkKey::Item(_) if pick.anchored => Err(self.tr(ANCHORED)),
            LinkKey::Item(_) if self.browser => {
                Err(self.tr("Needs the desktop app: in the browser, choose the graphic's own row to relink every placement"))
            }
            key => Ok(Run::Relink(key, pick.row.asset)),
        });
        Entry::new("relink", self.tr("Relink…"), run).notes(self.lead_note())
    }

    /// Relink Parent…: the parent's document is another file now.
    fn relink_parent(&self) -> Entry {
        let run = self.lead().and_then(|pick| {
            if self.browser {
                return Err(self.tr(relink_forms::NEEDS_DESKTOP));
            }
            let other = self.values.iter().find(|value| super::rows::is_row(value, pick.row.key)).is_some_and(|value| value["parent"]["documentId"].is_string());
            if other { Ok(Run::RelinkParent(pick.row.key)) } else { Err(self.tr("Its parent is in this document")) }
        });
        Entry::new("relink_parent", self.tr("Relink Parent…"), run).notes(self.lead_note())
    }

    /// Relink to Folder… looks for the selected graphics when there are several, else for the document's.
    fn relink_folder(&self) -> Entry {
        let label = self.tr("Relink to Folder…");
        if !self.values.iter().any(|value| value["asset"].is_u64()) {
            return Entry::new("relink_folder", label, Err(self.tr("No placed graphics.")));
        }
        let from = self.picks.get(self.lead).and_then(|pick| pick.row.asset).map(|asset| asset.0);
        if self.browser || self.graphics().count() < 2 {
            let looks = if self.browser || self.search_folder {
                "Looks for every missing graphic in the folder you choose"
            } else {
                "Looks for every placed graphic in the folder you choose"
            };
            return Entry::new("relink_folder", label, Ok(Run::RelinkFolder { from, assets: None })).notes([self.tr(looks)]);
        }
        let sifted = self.sift(|pick| pick.row.asset.is_none().then_some(GRAPHICS_ONLY));
        let looks = self.tr("Looks for the selected graphics in the folder you choose");
        let run = Run::RelinkFolder { from, assets: Some(sifted.assets.clone()) };
        Entry::new("relink_folder", label, Ok(run)).notes([looks]).notes(self.reach(&sifted))
    }

    /// Relink… as the footer has it: for several graphics it is Relink to Folder…, and a graphic without a file has none
    /// to replace. The panel menu still links such a graphic to a file.
    fn footer_relink(&self) -> (Entry, &'static str) {
        let content = self.picks.get(self.lead).is_some_and(|pick| pick.row.key.linked_content().is_some());
        let several = self.graphics().count() > 1 && !content;
        let (mut entry, icon) = if several { (self.relink_folder(), "folder") } else { (self.relink(), "link") };
        let embedded = |pick: &Pick<'a>| pick.status == "embedded";
        let no_file = if several { self.graphics().all(embedded) } else { self.picks.get(self.lead).is_some_and(embedded) };
        if no_file {
            entry.run = Err(self.tr(PART_OF_DOCUMENT));
        }
        (entry, icon)
    }

    fn relink_extension(&self) -> Entry {
        let lead = self.lead().and_then(|pick| match pick.row.asset {
            _ if self.browser => Err(self.tr(relink_forms::NEEDS_DESKTOP)),
            Some(asset) => Ok((asset, pick)),
            None => Err(self.tr(GRAPHICS_ONLY)),
        });
        let placement = lead.as_ref().ok().filter(|(_, pick)| matches!(pick.row.key, LinkKey::Item(_)));
        let placement = placement.and_then(|(_, pick)| self.every_placement(std::slice::from_ref(&pick.row.file)));
        let run = lead.map(|(asset, _)| Run::Command {
            feature: "Relink File Extension",
            id: "links.relinkExtensionDialog",
            params: json!({"asset": asset.0}),
        });
        Entry::new("relink_extension", self.tr("Relink File Extension…"), run).notes(self.lead_note()).notes(placement)
    }

    fn find_missing(&self) -> Entry {
        // A missing file of an auto-embedded graphic loses nothing: the document has its bytes.
        let missing = |value: &Value| value["asset"].is_u64() && value["status"] == "missing" && value["autoEmbedded"] != true;
        let run = if self.browser {
            Err(self.tr(relink_forms::NEEDS_DESKTOP))
        } else if self.values.iter().any(missing) {
            Ok(Run::Command { feature: "Find Missing Links", id: "links.findMissingDialog", params: json!({}) })
        } else {
            Err(self.tr("No linked graphic is missing."))
        };
        Entry::new("find_missing", self.tr("Find Missing Links…"), run)
    }

    /// A graphic is updated only when its file changed; a linked text file can always be imported again, and linked content
    /// taken from its parent again.
    fn update(&self) -> Entry {
        let sifted = self.sift_all(|pick| match (pick.row.key, pick.status) {
            (LinkKey::Page(_), _) => Some(FILES_ONLY),
            (LinkKey::LinkedItem(_) | LinkKey::LinkedStory(_), "missing") => Some(PARENT_MISSING),
            _ if pick.row.asset.is_none() => None,
            (_, "modified") => None,
            (_, "embedded") => Some(PART_OF_DOCUMENT),
            (_, "missing") => Some(MISSING),
            (_, "checking") => Some(CHECKING),
            _ => Some("The link is up to date"),
        });
        let target = match (sifted.assets.as_slice(), sifted.stories.as_slice()) {
            ([], [story]) => json!({"story": story}),
            ([], stories) => json!({"stories": stories}),
            (assets, []) => graphics_target(assets),
            (assets, stories) => json!({"assets": assets, "stories": stories}),
        };
        let mut notes = self.reach(&sifted);
        if self.picks.iter().any(|pick| pick.edited) {
            notes.push(self.tr("This story was edited in the layout: you'll be asked before those edits are replaced"));
        }
        let files = !(sifted.assets.is_empty() && sifted.stories.is_empty());
        let update = if sifted.content.is_empty() {
            Run::Update(target)
        } else {
            Run::UpdateContent { files: files.then_some(target), content: Content::These(sifted.content.clone()) }
        };
        let run = self.taken(&sifted, "None of the selected files has changed", update);
        Entry::new("update", self.tr("Update Link"), run).notes(notes)
    }

    /// Offered only when something changed, so it never replaces content the user hasn't seen flagged.
    fn update_all(&self) -> Entry {
        let modified = |content: bool| self.values.iter().any(|value| value["status"] == "modified" && (value["contentLink"] == true) == content);
        let run = match (modified(false), modified(true)) {
            (false, false) => Err(self.tr("No linked file has changed")),
            (true, false) => Ok(Run::Update(json!({}))),
            (files, true) => Ok(Run::UpdateContent { files: files.then(|| json!({})), content: Content::Changed }),
        };
        Entry::new("update_all", self.tr("Update All Links"), run).notes([self.tr("Reload every link whose file has changed")])
    }

    fn go_to(&self) -> Entry {
        let run = self.lead().map(|pick| Run::GoTo(pick.row.key));
        Entry::new("go_to", self.tr("Go To Link"), run).notes(self.lead_note())
    }

    /// Embed Link or Unembed Link: which of them the lead graphic says, on every selected graphic stored that way.
    fn storage(&self) -> Entry {
        let lead = self.picks.get(self.lead).filter(|pick| pick.row.asset.is_some()).or_else(|| self.graphics().last());
        if lead.is_some_and(|pick| pick.status == "embedded") {
            let sifted = self.sift(|pick| match pick.status {
                _ if pick.row.asset.is_none() => Some(GRAPHICS_ONLY),
                "embedded" => None,
                _ => Some("The graphic is already linked to its file"),
            });
            let run = if self.browser {
                Err(self.tr("Needs the desktop app: the browser can't link to files"))
            } else {
                self.taken(&sifted, GRAPHICS_ONLY, Run::Unembed(sifted.assets.clone()))
            };
            let keeps = self.tr("Keep the graphic in a file and link to it");
            return Entry::new("unembed", self.tr("Unembed Link"), run).notes([keeps]).notes(self.reach(&sifted));
        }
        let sifted = self.sift(|pick| match pick.status {
            _ if pick.row.asset.is_none() => Some(TEXT_NOT_EMBEDDED),
            "embedded" => Some("The graphic is already embedded"),
            "missing" => Some(MISSING),
            "modified" => Some("The file has changed: update the link first"),
            _ => None,
        });
        let embed = Run::Command { feature: "Embed", id: "links.embed", params: graphics_target(&sifted.assets) };
        let run = self.taken(&sifted, "None of the selected links can be embedded", embed);
        let copies = self.tr("Copy the file into the document");
        Entry::new("embed", self.tr("Embed Link"), run).notes([copies]).notes(self.reach(&sifted))
    }

    fn unlink(&self) -> Entry {
        let run = self.lead().and_then(|pick| match pick.status {
            _ if pick.anchored => Err(self.tr(ANCHORED)),
            _ if matches!(pick.row.key, LinkKey::Page(_)) => Err(self.tr(FILES_ONLY)),
            _ if pick.row.key.linked_content().is_some() => {
                Ok(Run::Command { feature: "Unlink", id: "content.unlink", params: pick.row.key.selector() })
            }
            "embedded" => Err(self.tr("The graphic is embedded: it has no link to drop")),
            // Whether to ask first isn't known yet.
            "checking" if pick.row.asset.is_some() => Err(self.tr(CHECKING)),
            _ => Ok(Run::Unlink { key: pick.row.key, ask: pick.preview_only.then(|| pick.row.file.clone()) }),
        });
        Entry::new("unlink", self.tr("Unlink"), run).notes(self.lead_note())
    }

    fn copy_info(&self, id: &'static str, label: &str, form: &str) -> Entry {
        let sifted = self.sift(|pick| (pick.status == "embedded").then_some("This graphic is embedded: it has no file path"));
        let copy = Run::Command { feature: "Copy Info", id: "links.copyInfo", params: json!({"form": form}) };
        let run = self.taken(&sifted, CHOOSE, copy);
        // A path is the file's, whichever placement is chosen: only what is skipped needs saying.
        let notes = self.reach(&Sifted { placed: Vec::new(), ..sifted });
        Entry::new(id, self.tr(label), run).notes(notes)
    }

    fn file_info(&self) -> Entry {
        let run = self.lead().and_then(|pick| match pick.row.asset {
            Some(_) => Ok(Run::Command { feature: "File Information", id: "links.fileInfo", params: json!({}) }),
            None => Err(self.tr(GRAPHICS_ONLY)),
        });
        Entry::new("file_info", self.tr("File Information…"), run).notes(self.lead_note())
    }

    /// Link Options… for the linked objects and stories selected; without a document, for the links to come.
    fn link_options(&self) -> Entry {
        let sifted = self.sift_all(|pick| pick.row.key.linked_content().is_none().then_some(crate::dialogs::content_options::SELECT_LINKED));
        let ids = &sifted.content;
        let open = Run::Command { feature: "Link Options", id: "app.linkOptions", params: json!({"ids": ids}) };
        let run = if ids.is_empty() && self.document { Err(self.tr(crate::dialogs::content_options::SELECT_LINKED)) } else { Ok(open) };
        let notes = if ids.is_empty() { Vec::new() } else { self.reach(&sifted) };
        Entry::new("link_options", self.tr("Link Options…"), run).notes(notes)
    }

    fn search_folder(&self) -> Entry {
        const LABEL: &str = "Search for Missing Links in the Chosen Folder";
        let set = Run::Command { feature: LABEL, id: "links.searchChosenFolder", params: json!({"on": !self.search_folder}) };
        // The browser relinks only the missing graphics, from files it is handed: the setting would change nothing there.
        let run = if self.browser { Err(self.tr(relink_forms::NEEDS_DESKTOP)) } else { Ok(set) };
        Entry::new("search_folder", self.tr(LABEL), run).check(self.search_folder)
    }

    fn link_information(&self) -> Entry {
        const LABEL: &str = "Link Information";
        let set = Run::Command { feature: LABEL, id: "links.showInfo", params: json!({"on": !self.info_shown}) };
        Entry::new("link_information", self.tr(LABEL), Ok(set)).check(self.info_shown)
    }

    fn panel_options(&self) -> Entry {
        let open = Run::Command { feature: "Links Panel Options", id: "links.panelOptions", params: json!({}) };
        Entry::new("panel_options", self.tr("Panel Options…"), Ok(open))
    }

    /// The buttons under the list, each with its icon.
    pub fn footer(&self) -> [(Entry, &'static str); 3] {
        [self.footer_relink(), (self.go_to(), "target"), (self.update(), "refresh")]
    }

    /// The rows for the selected links, which the panel menu and the row menu share. Edit Original, Edit With and Reveal in
    /// File Manager (#2223) go in a group after Go To Link, and Edit Original at the end of the footer.
    pub fn row_menu(&self) -> Vec<Part> {
        let copies = vec![
            self.copy_info("copy_full", "Copy Full Path", "full"),
            self.copy_info("copy_platform", "Copy Platform-Style Path", "platform"),
            self.copy_info("copy_folder", "Copy Folder Path", "folder"),
        ];
        vec![
            Part::Row(self.relink()),
            Part::Row(self.relink_folder()),
            Part::Row(self.relink_extension()),
            Part::Row(self.find_missing()),
            Part::Rule,
            Part::Row(self.update()),
            Part::Row(self.update_all()),
            Part::Row(self.go_to()),
            Part::Rule,
            Part::Row(self.storage()),
            Part::Row(self.unlink()),
            Part::Row(self.link_options()),
            Part::Rule,
            Part::Submenu(self.tr("Copy Info"), copies),
            Part::Submenu(self.tr("Utilities"), vec![self.file_info()]),
        ]
    }

    /// The Links Panel Menu: the rows for the selected links, then the panel's own.
    fn panel_menu(&self) -> Vec<Part> {
        let mut parts = self.row_menu();
        parts.extend([Part::Rule, Part::Row(self.search_folder()), Part::Row(self.link_information()), Part::Row(self.panel_options())]);
        parts
    }
}

fn in_browser(app: &DesignApp) -> bool {
    app.services.open_async.is_some() || cfg!(target_arch = "wasm32")
}

/// Runs what a button or a menu row chose. An error goes to the status line.
pub(crate) fn run(app: &mut DesignApp, run: Run) {
    match run {
        // A browser hands over the chosen file's bytes, not its path: they arrive through the inbox.
        Run::Relink(_, Some(asset)) if in_browser(app) => app.request_files(&format!("relink:{}", asset.0)),
        Run::Relink(LinkKey::Item(item), Some(asset)) => super::relink_placement(app, item.0, asset.0),
        Run::Relink(LinkKey::Story(story) | LinkKey::PageStory(_, story), _) => super::relink_link(app, story.0, true),
        Run::Relink(_, Some(asset)) => super::relink_link(app, asset.0, false),
        Run::Relink(_, None) => {}
        Run::RelinkFolder { .. } if in_browser(app) => app.request_files("relinkFiles"),
        Run::RelinkFolder { from, assets } => {
            if let Err(e) = super::relink_from_folder(app, from, assets) {
                app.status_error("Relink", e);
            }
        }
        Run::Update(target) => {
            super::update_links(app, target);
        }
        Run::UpdateContent { files, content } => {
            crate::content_links::update::update(app, files, &content);
        }
        Run::RelinkParent(key) => super::relink_parent(app, key),
        Run::GoTo(key) => navigate::go_to_link(app, key),
        Run::Unembed(assets) => {
            #[cfg(not(target_arch = "wasm32"))]
            app.unembed_links(graphics_target(&assets));
            #[cfg(target_arch = "wasm32")]
            let _ = assets;
        }
        Run::Unlink { key, ask: Some(name) } => {
            let question = relink_forms::unlink_question(app, key, &name);
            crate::dialogs::replace_dialog(app, question);
        }
        Run::Unlink { key, ask: None } => {
            // Its error is already in the status line.
            let _ = relink_forms::run_unlink(app, key.selector());
        }
        Run::Command { feature, id, params } => {
            if let Err(e) = app.run(id, params) {
                app.status_error(feature, e);
            }
        }
    }
}
