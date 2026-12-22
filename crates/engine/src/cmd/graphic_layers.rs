//! The layers of a placed file, a PDF's or a PSD's, and which of them a placement shows. The choice is kept by key
//! ([`designcraft_doc::Item::pdf_hidden_layers`]): a PDF's layers have their names as keys, so those of one name change
//! together, and every layer of a PSD has its own ([`PictureLayer::key`]).

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use designcraft_doc::{AssetData, Item, OwnLayers, SourceKey};
use designcraft_images::{LayerProblem, LayeredPicture, PictureComp, PictureLayer};
use serde_json::{Value, json};

use super::bad;
use crate::Result;

/// The refusal for a graphic, or a selection, without layers to choose from.
pub(crate) const NO_LAYERS: &str = "this graphic has no layers";

/// What is said of a PSD whose list of layer comps is damaged, or too large to read or to list.
pub(crate) const NO_COMPS_READ: &str = "The layer comps can't be read.";

/// The most bytes of layer keys in a list of comps. Each comp repeats the keys of the layers it hides, and a key holds the
/// names of the groups around its layer, so a small file can ask for any amount.
const MAX_LISTED_KEYS: usize = 16 << 20;

const PDF_REFUSED: &str = "the selected PDF layers could not be changed (no readable optional-content layers, or an unsupported file); use the file defaults or replace the PDF";

/// Whether files of the type `mime` can have layers that a placement chooses among.
pub(crate) fn has_layers(mime: &str) -> bool {
    matches!(mime, "application/pdf" | "image/vnd.adobe.photoshop")
}

/// A layer of a file, in the order the file lists them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileLayer {
    /// What a placement's choice calls it.
    pub key: String,
    pub name: String,
    /// How many groups it is in.
    pub depth: usize,
    /// Whether the file shows it.
    pub visible: bool,
}

impl FileLayer {
    /// Its row in a list, with `visible` as given. The key is left out when it is the name.
    pub(crate) fn row(&self, visible: bool) -> Value {
        let mut row = json!({"name": self.name, "depth": self.depth, "visible": visible});
        if self.key != self.name {
            row["key"] = json!(self.key);
        }
        row
    }
}

impl From<&PictureLayer> for FileLayer {
    fn from(layer: &PictureLayer) -> Self {
        Self { key: layer.key.clone(), name: layer.name.clone(), depth: layer.depth, visible: layer.visible }
    }
}

enum Source {
    /// A file of a kind that has no layers.
    Other,
    Pdf(Arc<Vec<u8>>),
    /// A PSD without layers, or one whose layers can't be read.
    Flat,
    Picture(Box<LayeredPicture>),
}

/// The layers of one file, and what is needed to choose among them.
pub(crate) struct FileLayers {
    layers: Vec<FileLayer>,
    problem: Option<LayerProblem>,
    source: Source,
    comps: OnceCell<std::result::Result<Vec<PictureComp>, LayerProblem>>,
}

impl FileLayers {
    /// The layers of the file `bytes`. None for a file without layers.
    pub(crate) fn read(bytes: &Arc<Vec<u8>>) -> Self {
        let (layers, problem, source) = if designcraft_render::is_pdf(bytes) {
            let named = |(name, visible): (String, bool)| FileLayer { key: name.clone(), name, depth: 0, visible };
            (designcraft_render::pdf_layers(bytes).into_iter().map(named).collect(), None, Source::Pdf(Arc::clone(bytes)))
        } else if designcraft_images::is_psd(bytes) {
            match LayeredPicture::read_shared(Arc::clone(bytes)) {
                Ok(Some(picture)) => {
                    (picture.layers().iter().map(FileLayer::from).collect(), picture.problem(), Source::Picture(Box::new(picture)))
                }
                Ok(None) => (Vec::new(), None, Source::Flat),
                Err(problem) => (Vec::new(), Some(problem), Source::Flat),
            }
        } else {
            (Vec::new(), None, Source::Other)
        };
        Self { layers, problem, source, comps: OnceCell::new() }
    }

    pub(crate) fn layers(&self) -> &[FileLayer] {
        &self.layers
    }

    /// Whether the file is of a kind that can have layers, be it that this one has none.
    pub(crate) fn can_have_layers(&self) -> bool {
        !matches!(self.source, Source::Other)
    }

    pub(crate) fn is_pdf(&self) -> bool {
        matches!(self.source, Source::Pdf(_))
    }

    /// Why the layers can't be chosen, or can't be read at all.
    pub(crate) fn problem(&self) -> Option<LayerProblem> {
        self.problem
    }

    /// The refusal for a file without layers to choose from.
    pub(crate) fn no_layers(&self) -> &'static str {
        self.problem.map_or(NO_LAYERS, LayerProblem::text)
    }

    /// The layer comps of a PSD; none for another file.
    pub(crate) fn comps(&self) -> std::result::Result<&[PictureComp], LayerProblem> {
        let Source::Picture(picture) = &self.source else { return Ok(&[]) };
        match self.comps.get_or_init(|| picture.comps()) {
            Ok(comps) => Ok(comps),
            Err(problem) => Err(*problem),
        }
    }

    /// For each layer, whether the first comp called `name` shows it. `None` without one.
    pub(crate) fn comp(&self, name: &str) -> std::result::Result<Option<&[bool]>, LayerProblem> {
        Ok(self.comps()?.iter().find(|comp| comp.name == name).map(|comp| comp.shows.as_slice()))
    }

    /// The layers as `import.inspect` lists them.
    pub(crate) fn listed(&self) -> Value {
        self.layers.iter().map(|layer| layer.row(layer.visible)).collect()
    }

    /// The comps as commands list them, each with the keys of the layers it hides, and what to say when they can't be
    /// read or are too much to list.
    pub(crate) fn listed_comps(&self) -> (Value, Option<&'static str>) {
        let Ok(comps) = self.comps() else { return (json!([]), Some(NO_COMPS_READ)) };
        let bytes = comps.iter().flat_map(|comp| self.hidden_keys(comp)).fold(0usize, |bytes, key| bytes.saturating_add(key.len()));
        if bytes > MAX_LISTED_KEYS {
            return (json!([]), Some(NO_COMPS_READ));
        }
        let row = |comp: &PictureComp| json!({"name": comp.name, "hidden": self.hidden_keys(comp).collect::<Vec<_>>()});
        (comps.iter().map(row).collect(), None)
    }

    /// The keys of the layers that `comp`, one of the file's, hides.
    fn hidden_keys<'a>(&'a self, comp: &'a PictureComp) -> impl Iterator<Item = &'a str> {
        self.layers.iter().zip(&comp.shows).filter(|(_, shown)| !**shown).map(|(layer, _)| layer.key.as_str())
    }

    /// For each layer, whether a placement that hides `hidden` shows it; `None`: one that shows them as the file does.
    pub(crate) fn shown(&self, hidden: Option<&[String]>) -> Vec<bool> {
        let hidden: Option<HashSet<&str>> = hidden.map(|hidden| hidden.iter().map(String::as_str).collect());
        self.layers.iter().map(|layer| hidden.as_ref().map_or(layer.visible, |hidden| !hidden.contains(layer.key.as_str()))).collect()
    }

    /// The keys of the layers hidden once `changes` are made to `shown`, which says for each layer whether it is shown.
    /// `None` when that is how the file shows them, which takes no choice of its own.
    pub(crate) fn hidden_after(&self, shown: &[bool], changes: &LayerChanges) -> Option<Vec<String>> {
        let (mut keys, mut hidden, mut as_file) = (Vec::new(), HashSet::new(), true);
        for (layer, shown) in self.layers.iter().zip(shown) {
            let shown = changes.of(layer).unwrap_or(*shown);
            if !shown && hidden.insert(layer.key.as_str()) {
                keys.push(layer.key.clone());
            }
            // Layer by layer and not by key: a PDF can show one of two layers with the same name.
            as_file &= shown == layer.visible;
        }
        (!as_file).then_some(keys)
    }

    /// The choice to hide `entries` and show the other layers, as a placement keeps it; `None` when the file shows its
    /// layers so. An entry is the key of a layer or, when no layer has that key, the name of some; one that is neither
    /// has no effect. A PDF's names are kept as given, even when they say what the file shows. Refused as by
    /// [`Self::check`].
    pub(crate) fn hiding_only(&self, entries: &[String], command: &str) -> Result<Option<Vec<String>>> {
        if self.is_pdf() || self.layers.is_empty() {
            self.check(entries, command)?;
            return Ok(Some(entries.to_vec()));
        }
        let keys: HashSet<&str> = self.layers.iter().map(|layer| layer.key.as_str()).collect();
        let (by_key, by_name): (Vec<&String>, Vec<&String>) = entries.iter().partition(|entry| keys.contains(entry.as_str()));
        let hide = |entries: Vec<&String>| entries.into_iter().map(|entry| (entry.clone(), false)).collect();
        let changes = LayerChanges { by_key: hide(by_key), by_name: hide(by_name) };
        let hidden = self.hidden_after(&vec![true; self.layers.len()], &changes);
        if let Some(hidden) = &hidden {
            self.check(hidden, command)?;
        }
        Ok(hidden)
    }

    /// Whether to hide `entries`, and show the other layers, says something about this file. To a PDF it always does: it
    /// keeps the names as given. A PSD among other files is meant when an entry is one of its layers, or when there are
    /// none, which shows all of its layers.
    pub(crate) fn is_meant(&self, entries: &[String]) -> bool {
        let entries: HashSet<&str> = entries.iter().map(String::as_str).collect();
        let named = |layer: &FileLayer| entries.is_empty() || entries.contains(layer.key.as_str()) || entries.contains(layer.name.as_str());
        self.is_pdf() || self.layers.iter().any(named)
    }

    /// Refuses to hide the layers `hidden`, and show the others, when the file can't be drawn that way: its layers can be
    /// listed and still not be changed.
    pub(crate) fn check(&self, hidden: &[String], command: &str) -> Result<()> {
        let refusal = match &self.source {
            Source::Pdf(bytes) if designcraft_render::pdf_hide_layers(bytes, hidden).is_some() => return Ok(()),
            Source::Pdf(_) => PDF_REFUSED,
            Source::Picture(_) if self.problem.is_none() && !self.layers.is_empty() => return Ok(()),
            _ => self.no_layers(),
        };
        Err(bad(command, refusal))
    }

    /// Whether the choice to hide `hidden`, made for another file, means something for this one: it has one of these
    /// layers (or layers at all, when the choice was to show every one) and can be drawn that way.
    pub(crate) fn still_applies(&self, hidden: &[String]) -> bool {
        let keys: HashSet<&str> = hidden.iter().map(String::as_str).collect();
        let named = if keys.is_empty() { !self.layers.is_empty() } else { self.layers.iter().any(|layer| keys.contains(layer.key.as_str())) };
        named && self.check(hidden, "layers").is_ok()
    }

    /// The choice to hide `hidden` and show the other layers, as a placement of this file keeps it.
    pub(crate) fn own(&self, hidden: Option<Vec<String>>) -> Option<OwnLayers> {
        let hidden = hidden?;
        let shown = matches!(self.source, Source::Picture(_)).then(|| {
            let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
            self.layers.iter().filter(|layer| !layer.visible && !hidden.contains(layer.key.as_str())).map(|layer| layer.key.clone()).collect()
        });
        Some(OwnLayers { hidden, shown })
    }

    /// `own`, chosen for another file or an earlier version of this one, as it goes on here: the layers this file hides that
    /// it says nothing of are hidden too. Also → their names. A choice that doesn't know which layers it was made to show
    /// stays as it is.
    pub(crate) fn carry(&self, mut own: OwnLayers) -> (OwnLayers, Vec<String>) {
        let Some(shown) = own.shown.as_ref().filter(|_| matches!(self.source, Source::Picture(_))) else { return (own, Vec::new()) };
        let chosen: HashSet<&str> = own.hidden.iter().chain(shown).map(String::as_str).collect();
        let more: Vec<&FileLayer> = self.layers.iter().filter(|layer| !layer.visible && !chosen.contains(layer.key.as_str())).collect();
        let names = more.iter().map(|layer| layer.name.clone()).collect();
        let keys: Vec<String> = more.iter().map(|layer| layer.key.clone()).collect();
        own.hidden.extend(keys);
        (own, names)
    }

    /// How many visible layers the picture of a placement that hides `hidden` can't show exactly. `None`: `stop` said so
    /// first, or it can't be told.
    pub(crate) fn approximated(&self, hidden: Option<&[String]>, stop: &dyn Fn() -> bool) -> Option<usize> {
        match (&self.source, hidden) {
            (Source::Picture(picture), Some(hidden)) => picture.approximated(hidden, stop),
            _ => Some(0),
        }
    }
}

/// The layers of the files a command has read: each file is read once, however many graphics show it.
#[derive(Default)]
pub(crate) struct LayerFiles(HashMap<SourceKey, Rc<FileLayers>>);

impl LayerFiles {
    /// The layers of the file `data`; `None` when it can't be read.
    pub(crate) fn read(&mut self, data: &AssetData) -> Option<Rc<FileLayers>> {
        if let Some(file) = self.0.get(&data.key()) {
            return Some(Rc::clone(file));
        }
        let file = Rc::new(FileLayers::read(&data.load().ok()?));
        self.0.insert(data.key(), Rc::clone(&file));
        Some(file)
    }
}

/// Which layers to show and hide: the `layers` of a command.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerChanges {
    by_key: BTreeMap<String, bool>,
    by_name: BTreeMap<String, bool>,
}

impl LayerChanges {
    /// `[{name | key, visible}]`. Of two rows of one name, or of one key, the one that hides counts.
    pub(crate) fn parse(v: &Value, command: &str) -> Result<Self> {
        const SHAPE: &str = "`layers` must be a list of {name, visible} or {key, visible}";
        let mut changes = Self::default();
        for row in v.as_array().ok_or_else(|| bad(command, SHAPE))? {
            let row = row.as_object().ok_or_else(|| bad(command, SHAPE))?;
            if let Some(key) = row.keys().find(|key| !matches!(key.as_str(), "name" | "key" | "visible")) {
                return Err(bad(command, format!("a row of `layers` has no `{key}`; it takes name or key, and visible")));
            }
            let given = |key: &str| row.get(key).filter(|v| !v.is_null());
            // A listed layer handed back has both, and its key is the more exact.
            let (rows, layer) = match given("key") {
                Some(key) => (&mut changes.by_key, key),
                None => (&mut changes.by_name, given("name").unwrap_or(&Value::Null)),
            };
            let (Some(layer), Some(visible)) = (layer.as_str(), given("visible").and_then(Value::as_bool)) else {
                return Err(bad(command, "each row of `layers` needs a name or a key as text, and visible as true or false"));
            };
            rows.entry(layer.to_string()).and_modify(|shown| *shown &= visible).or_insert(visible);
        }
        Ok(changes)
    }

    /// Whether to show or hide `layer`; `None` to leave it. A row with its key wins over one with its name.
    pub(crate) fn of(&self, layer: &FileLayer) -> Option<bool> {
        self.by_key.get(&layer.key).or_else(|| self.by_name.get(&layer.name)).copied()
    }

    /// Whether a layer of `file` is among them.
    pub(crate) fn touch(&self, file: &FileLayers) -> bool {
        file.layers.iter().any(|layer| self.of(layer).is_some())
    }

    /// How a refusal says which row is for a layer that none of `files` has; `None` when every row has one.
    pub(crate) fn missing<'a>(&self, files: impl IntoIterator<Item = &'a FileLayers>) -> Option<String> {
        let (mut keys, mut names) = (HashSet::new(), HashSet::new());
        for layer in files.into_iter().flat_map(|file| &file.layers) {
            keys.insert(layer.key.as_str());
            names.insert(layer.name.as_str());
        }
        let name = self.by_name.keys().find(|name| !names.contains(name.as_str())).map(|name| format!("named \"{name}\""));
        name.or_else(|| self.by_key.keys().find(|key| !keys.contains(key.as_str())).map(|key| format!("with the key \"{key}\"")))
    }
}

/// The layers a command asks for: those of a layer comp, some shown or hidden, or a comp with changes to it.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerChoice {
    pub comp: Option<String>,
    pub changes: Option<LayerChanges>,
}

impl LayerChoice {
    pub(crate) fn is_given(&self) -> bool {
        self.comp.is_some() || self.changes.is_some()
    }

    /// The choice as it is for `file`. Refused when the file lacks the comp or a layer, or its layers can't be changed.
    pub(crate) fn for_file(&self, file: &Rc<FileLayers>, command: &str) -> Result<FileChoice> {
        let changes = self.changes.clone().unwrap_or_default();
        let unread = file.problem().filter(|_| file.layers.is_empty() && (self.comp.is_some() || changes.missing([&**file]).is_some()));
        if let Some(problem) = unread {
            return Err(bad(command, problem.text()));
        }
        let comp = match &self.comp {
            None => None,
            Some(name) => {
                let comp = file.comp(name).map_err(|_| bad(command, NO_COMPS_READ))?;
                Some(comp.ok_or_else(|| bad(command, format!("the file has no layer comp named \"{name}\"")))?.to_vec())
            }
        };
        if let Some(layer) = changes.missing([&**file]) {
            return Err(bad(command, format!("the file has no layer {layer}")));
        }
        let choice = FileChoice { file: Rc::clone(file), comp, changes };
        if let Some(hidden) = choice.hidden(None) {
            file.check(&hidden, command)?;
        }
        Ok(choice)
    }
}

/// A [`LayerChoice`] for one file.
pub(crate) struct FileChoice {
    file: Rc<FileLayers>,
    /// Which layers the comp shows, when one was chosen.
    comp: Option<Vec<bool>>,
    changes: LayerChanges,
}

impl FileChoice {
    /// The layers a placement hides by this choice, which hid `own` before (`None`: it showed them as the file does): a
    /// comp stands in for all of its own choice, and layers shown and hidden leave it the others. `None` when that is how
    /// the file shows them.
    pub(crate) fn hidden(&self, own: Option<&[String]>) -> Option<Vec<String>> {
        match &self.comp {
            Some(shows) => self.file.hidden_after(shows, &self.changes),
            None => self.file.hidden_after(&self.file.shown(own), &self.changes),
        }
    }

    /// Gives `it`, which shows the file, this choice.
    pub(crate) fn give(&self, it: &mut Item) {
        let hidden = self.hidden(it.has_pdf_layer_override().then_some(it.pdf_hidden_layers.as_slice()));
        it.set_own_layers(self.file.own(hidden));
    }
}

#[cfg(test)]
pub(crate) mod tests;
