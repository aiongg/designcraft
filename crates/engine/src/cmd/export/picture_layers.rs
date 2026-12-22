//! The layers chosen for the placements of a PSD, as the exports show them.
//!
//! [`with_picture_layers`] puts a picture of the chosen layers in for the file, for everything that
//! writes or renders pages. IDML keeps the file itself and names the layers beside it:
//! [`with_layer_options`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use designcraft_doc::{Asset, AssetData, AssetId, Content, Document, GraphicLayerOptions, Item, Storage, Unavailable, UpdateLayers};
use designcraft_images::{LayerProblem, LayeredPicture};
use designcraft_render::PictureLayers;

use super::drawn_choices::{Choice, Choices, choice_of, choices_on, every_choice};

const PSD_MIME: &str = "image/vnd.adobe.photoshop";

/// Bytes of pictures one export holds at once.
const MAX_HELD: u64 = if cfg!(target_pointer_width = "64") { 4 << 30 } else { 512 << 20 };

/// Said of a file that left no preview.
const MISSING: &str = "The linked file is missing, so its layers can't be drawn as chosen.";
const TOO_LARGE: &str = "The linked file is too large to load, so its layers can't be drawn as chosen.";
const NO_LAYERS: &str = "The file has no layers, so none of them is hidden as chosen.";
const NO_ROOM: &str = "The layers chosen in this export take up too much memory. The picture saved in the file is used.";

/// The PSD an export of `asset` reads, and the warning when it is no longer the file that was placed; or
/// why there is none, although `asset` is a placed PSD. `None` for another kind of file.
fn psd_output(asset: &Asset) -> Option<Result<(Arc<Vec<u8>>, Option<String>), &'static str>> {
    let placed_psd = asset.mime == PSD_MIME;
    match asset.output_bytes() {
        Ok(out) if !out.proxied && designcraft_images::is_psd(&out.bytes) => Some(Ok((out.bytes, out.warning))),
        Ok(out) if !out.proxied => placed_psd.then_some(Err(NO_LAYERS)),
        Ok(_) => placed_psd.then(|| {
            let too_large = matches!(asset.data.load_for_output(), Err(Unavailable::TooLarge));
            Err(if too_large { LayerProblem::TooLarge } else { LayerProblem::Missing }.text())
        }),
        Err(why) => placed_psd.then_some(Err(if matches!(why, Unavailable::TooLarge) { TOO_LARGE } else { MISSING })),
    }
}

/// What a picture lacks of the layers chosen, and what else is to be said of it.
#[derive(Default)]
struct Lacks {
    approximated: usize,
    unreadable: usize,
    /// Why the choice isn't shown at all.
    unshown: Option<&'static str>,
    /// The linked file changed since it was placed: said here when the picture stands in for the
    /// file, and by the writer when it reads the file itself.
    changed: Option<String>,
}

impl Lacks {
    fn unshown(why: &'static str) -> Self {
        Self { unshown: Some(why), ..Self::default() }
    }

    /// Takes in what another choice for the same graphic lacks: the most of either.
    fn add(&mut self, other: &Self) {
        self.approximated = self.approximated.max(other.approximated);
        self.unreadable = self.unreadable.max(other.unreadable);
        self.unshown = self.unshown.or(other.unshown);
    }

    fn text(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.approximated > 0 {
            parts.push(format!("{} layer(s) are only approximated in the export", self.approximated));
        }
        if self.unreadable > 0 {
            parts.push(format!("{} layer(s) could not be read and are left out of the export", self.unreadable));
        }
        parts.extend(self.unshown.map(str::to_string));
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

/// What a warning calls `asset`: its name and, when another graphic of `d` has that too, its link or
/// its number.
fn label(d: &Document, asset: &Asset) -> String {
    let shared = d.assets.values().any(|other| other.id != asset.id && other.name == asset.name);
    match &asset.link {
        _ if !shared => asset.name.clone(),
        Some(link) => format!("{} ({link})", asset.name),
        None => format!("{} (asset {})", asset.name, asset.id.0),
    }
}

/// `d` for an export that draws or writes the graphics of `pages`: 0-based positions in the document,
/// with every page of a spread for an export of whole spreads; `None`: every page. Each placement there
/// with its own choice of a PSD's layers gets an embedded picture of them, drawn here, in place of the
/// file. The placements of one file with one choice share it. A choice that is what the file shows, or
/// that can't be drawn, leaves the picture saved in the file. No placement of a PSD on these pages keeps
/// a choice, so exporting them from the copy again draws nothing. Rendering never draws layers itself, so
/// whatever makes a picture of a page calls this first. The copy is for the export only: it is never
/// saved.
///
/// Also → the warnings: the graphics whose layers are drawn only in part, or not as chosen, and
/// the linked files that changed since they were placed, which are drawn as they are on disk.
///
/// Once `stop` says so, `d` as it is and no warnings: a caller that can be stopped asks `stop` itself.
pub fn with_picture_layers<'a>(d: &'a Document, pages: Option<&[usize]>, stop: &dyn Fn() -> bool) -> (Cow<'a, Document>, Vec<String>) {
    with_pictures_of(d, &choices_on(d, pages), stop)
}

/// [`with_picture_layers`] for an output that doesn't go by pages: of `choices`.
pub(crate) fn with_pictures_of<'a>(d: &'a Document, choices: &Choices, stop: &dyn Fn() -> bool) -> (Cow<'a, Document>, Vec<String>) {
    let Some(pictures) = Pictures::draw(d, choices, stop) else { return (Cow::Borrowed(d), Vec::new()) };
    let warnings = pictures.warnings(d, choices);
    (pictures.doc, warnings)
}

/// `d` with the picture saved in the file for every PSD whose layers were chosen: for a trial run, which
/// draws nothing.
pub(crate) fn with_saved_pictures(d: &Document) -> Cow<'_, Document> {
    let psd = |choice: &Choice| d.assets.get(&choice.0).is_some_and(|asset| asset.mime == PSD_MIME);
    let pictures: BTreeMap<Choice, Option<AssetData>> = every_choice(d).into_iter().filter(psd).map(|choice| (choice, None)).collect();
    if pictures.is_empty() { Cow::Borrowed(d) } else { Cow::Owned(put(d, pictures)) }
}

/// A document with its PSDs' chosen layers drawn, and what each picture lacks: for several files
/// written from one document, each of which says only what concerns its own pages.
pub(crate) struct Pictures<'a> {
    pub(crate) doc: Cow<'a, Document>,
    lacks: BTreeMap<Choice, Lacks>,
}

impl<'a> Pictures<'a> {
    /// `d` with the pictures of `choices`; `None` once `stop` says so.
    pub(crate) fn draw(d: &'a Document, choices: &Choices, stop: &dyn Fn() -> bool) -> Option<Self> {
        Self::draw_within(d, choices, MAX_HELD, stop)
    }

    /// [`Self::draw`], holding at most `room` bytes of pictures.
    pub(super) fn draw_within(d: &'a Document, choices: &Choices, mut room: u64, stop: &dyn Fn() -> bool) -> Option<Self> {
        let (mut lacks, mut pictures) = (BTreeMap::new(), BTreeMap::new());
        for choice in choices {
            let Some(asset) = d.assets.get(&choice.0) else { continue };
            let (picture, lacking) = match psd_output(asset) {
                None => continue,
                Some(Ok(file)) => draw_one(asset, file, &choice.1, &mut room, stop)?,
                Some(Err(why)) => (None, Lacks::unshown(why)),
            };
            pictures.insert(choice.clone(), picture);
            lacks.insert(choice.clone(), lacking);
        }
        let doc = if pictures.is_empty() { Cow::Borrowed(d) } else { Cow::Owned(put(d, pictures)) };
        Some(Self { doc, lacks })
    }

    /// The warnings for an output that shows `choices` of `d`, the document this was drawn from: those of
    /// each graphic together, by its name.
    pub(crate) fn warnings(&self, d: &Document, choices: &Choices) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut graphics: BTreeMap<AssetId, Lacks> = BTreeMap::new();
        for (choice, lacks) in choices.iter().filter_map(|choice| Some((choice, self.lacks.get(choice)?))) {
            add_warnings(&mut warnings, lacks.changed.clone());
            graphics.entry(choice.0).or_default().add(lacks);
        }
        let texts = graphics.iter().filter_map(|(id, lacks)| Some(format!("{}: {}", label(d, d.assets.get(id)?), lacks.text()?)));
        add_warnings(&mut warnings, texts);
        warnings
    }
}

/// The picture of the PSD `asset`, read as `file` ([`psd_output`]), without the layers `hidden`, when it
/// is to stand in for the file. Its size is taken from `room`; past that nothing more is drawn. `None`
/// once `stop` says so.
fn draw_one(
    asset: &Asset,
    file: (Arc<Vec<u8>>, Option<String>),
    hidden: &[String],
    room: &mut u64,
    stop: &dyn Fn() -> bool,
) -> Option<(Option<AssetData>, Lacks)> {
    if stop() {
        return None;
    }
    if *room == 0 {
        return Some((None, Lacks::unshown(NO_ROOM)));
    }
    let (bytes, changed) = file;
    // Pictures are kept by the key of the file's bytes: those of a changed file take a key of
    // their own, or the picture of the older bytes would be found.
    let data = if changed.is_some() { AssetData::embedded(Arc::clone(&bytes)) } else { asset.data.clone() };
    let (picture, lacks) = match designcraft_render::picture_layers(&data, hidden, stop) {
        PictureLayers::Cancelled => return None,
        PictureLayers::AsSaved => {
            let flat = !hidden.is_empty() && matches!(LayeredPicture::read_shared(bytes), Ok(None));
            (None, if flat { Lacks::unshown(NO_LAYERS) } else { Lacks::default() })
        }
        PictureLayers::Drawn { data, approximated, unreadable } => {
            let size = data.embedded_bytes().map_or(0, |bytes| bytes.len() as u64);
            let left = room.checked_sub(size);
            *room = left.unwrap_or(0);
            match left {
                Some(_) => (Some(data), Lacks { approximated, unreadable, unshown: None, changed }),
                None => (None, Lacks::unshown(NO_ROOM)),
            }
        }
        PictureLayers::Stored(problem) => (None, Lacks::unshown(problem.text())),
    };
    Some((picture, lacks))
}

/// `d` with each picture in place of the file for the placements with its choice, or the file as it is
/// where there is none. Those placements have no choice of their own any more.
fn put(d: &Document, pictures: BTreeMap<Choice, Option<AssetData>>) -> Document {
    let mut out = d.clone();
    let mut shown: BTreeMap<Choice, AssetId> = BTreeMap::new();
    for (choice, picture) in pictures {
        let mut id = choice.0;
        if let (Some(data), Some(source)) = (picture, d.assets.get(&choice.0)) {
            id = AssetId(out.alloc());
            let mut asset = Asset {
                id,
                data,
                link_relative: None,
                link_hash: None,
                storage: Storage::Embedded,
                auto_embedded: false,
                proxy: None,
                ..Asset::clone(source)
            };
            asset.set_link(None, None);
            out.assets.insert(id, Arc::new(asset));
        }
        shown.insert(choice, id);
    }
    out.update_placed_items(
        |it| choice_of(it).is_some_and(|choice| shown.contains_key(&choice)),
        |it| {
            let Some(id) = choice_of(it).and_then(|choice| shown.get(&choice).copied()) else { return };
            it.forget_pdf_layers();
            if let Content::Graphic(g) = &mut it.content {
                g.asset = id;
                g.layer_options = None;
            }
        },
    );
    out
}

/// Adds the `more` warnings that `warnings` doesn't have: a writer says some of them itself for
/// another placement of the same file.
pub(crate) fn add_warnings(warnings: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for warning in more {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
}

/// A layer of a PSD as IDML names it.
struct NamedLayer {
    key: String,
    name: String,
    visible: bool,
    parent: Option<usize>,
}

/// The layers of the PSD `asset`, top first and a group before what it holds, or why there are none to
/// name. `None` for another kind of file.
fn named_layers(asset: &Asset) -> Option<Result<Vec<NamedLayer>, &'static str>> {
    let picture = match psd_output(asset)? {
        Ok((bytes, _)) => LayeredPicture::read_shared(bytes),
        Err(NO_LAYERS) => return Some(Err("the file has no layers")),
        Err(_) => return Some(Err("the linked file can't be read")),
    };
    let picture = match picture {
        Ok(Some(picture)) => picture,
        Ok(None) => return Some(Err("the file has no layers")),
        Err(_) => return Some(Err("the layers of the file can't be read")),
    };
    let mut layers = Vec::new();
    // The groups the next layer can be in, outermost first.
    let mut open: Vec<usize> = Vec::new();
    for (i, layer) in picture.layers().iter().enumerate() {
        open.truncate(layer.depth);
        layers.push(NamedLayer { key: layer.key.clone(), name: layer.name.clone(), visible: layer.visible, parent: open.last().copied() });
        open.push(i);
    }
    Some(Ok(layers))
}

/// The layer options that hide `hidden` of `layers`. What `kept` says about the same layers beside
/// their visibility stays.
fn layer_options(layers: &[NamedLayer], hidden: &[String], update: UpdateLayers, kept: Option<&GraphicLayerOptions>) -> GraphicLayerOptions {
    let same = |kept: &&GraphicLayerOptions| {
        kept.layers.len() == layers.len()
            && kept.layers.iter().zip(layers).enumerate().all(|(i, (row, layer))| {
                let name = row.get("Name").map(|name| name.strip_prefix("$ID/").unwrap_or(name));
                name == Some(layer.name.as_str()) && kept.parents.get(i).copied().flatten() == layer.parent
            })
    };
    let mut options = kept.filter(same).cloned().unwrap_or_else(|| GraphicLayerOptions {
        attributes: BTreeMap::new(),
        layers: layers.iter().map(|layer| BTreeMap::from([("Name".to_string(), layer.name.clone())])).collect(),
        parents: layers.iter().map(|layer| layer.parent).collect(),
    });
    for (row, layer) in options.layers.iter_mut().zip(layers) {
        row.insert("OriginalVisibility".into(), layer.visible.to_string());
        row.insert("CurrentVisibility".into(), (!hidden.contains(&layer.key)).to_string());
    }
    match update {
        UpdateLayers::Keep => {
            options.attributes.entry("UpdateLinkOption".into()).or_insert_with(|| "KeepOverrides".into());
        }
        UpdateLayers::File => {
            options.attributes.remove("UpdateLinkOption");
        }
    }
    options
}

/// `d` for an IDML package: each placement with its own choice of a PSD's layers says so in its
/// graphic's layer options, by the layers of the file as it is on disk. The file is written as it
/// is, embedded or linked. Also → a warning for each PSD that is written without the choice, because
/// its file is missing, has no layers or can't be read.
pub(crate) fn with_layer_options(d: &Document) -> (Cow<'_, Document>, Vec<String>) {
    let mut files: BTreeMap<AssetId, Vec<NamedLayer>> = BTreeMap::new();
    let mut warnings = Vec::new();
    let chosen: BTreeSet<AssetId> = every_choice(d).into_iter().map(|(asset, _)| asset).collect();
    for (id, asset) in chosen.into_iter().filter_map(|id| Some((id, d.assets.get(&id)?))) {
        match named_layers(asset) {
            None => {}
            Some(Ok(layers)) => {
                files.insert(id, layers);
            }
            Some(Err(why)) => {
                add_warnings(&mut warnings, [format!("{}: the layers chosen for it are not written to IDML, because {why}", label(d, asset))]);
            }
        }
    }
    if files.is_empty() {
        return (Cow::Borrowed(d), warnings);
    }
    let mut out = d.clone();
    let layers_of = |it: &Item| files.get(&it.graphic()?.asset).filter(|_| it.has_pdf_layer_override());
    out.update_placed_items(
        |it| layers_of(it).is_some(),
        |it| {
            let Some(layers) = layers_of(it) else { return };
            if let Content::Graphic(g) = &mut it.content {
                let update = d.assets.get(&g.asset).map_or(UpdateLayers::Keep, |asset| asset.import_options().update_layers);
                g.layer_options = Some(Box::new(layer_options(layers, &it.pdf_hidden_layers, update, g.layer_options.as_deref())));
            }
        },
    );
    (Cow::Owned(out), warnings)
}
