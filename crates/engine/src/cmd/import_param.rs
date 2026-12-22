//! The `import` parameter: how a file is read when it is placed or relinked.

use std::collections::BTreeMap;

use designcraft_doc::{Asset, ImportOptions, PdfCrop, PngBackground, UpdateLayers};
use serde_json::{Map, Value};

use super::clip_source::ClipChoice;
use super::file_kind::FileKind;
use super::{bad, graphic_layers, page_list};
use crate::Result;

/// The keys of `import`.
const KEYS: [&str; 8] = ["pages", "crop", "transparentBackground", "layers", "updateLayers", "clip", "png", "layerComp"];
const PNG_KEYS: [&str; 3] = ["transparency", "background", "gamma"];

/// Import options as a command was given them, read but not yet checked against a file.
#[derive(Clone, Debug)]
pub(crate) struct ImportParam {
    command: String,
    /// The pages as typed ([`page_list::parse_page_list`]).
    pages: Option<String>,
    crop: Option<PdfCrop>,
    transparent: Option<bool>,
    layers: Option<BTreeMap<String, bool>>,
    update_layers: Option<UpdateLayers>,
    clip: Option<ClipChoice>,
    png: Option<PngParam>,
}

#[derive(Clone, Debug, Default)]
struct PngParam {
    transparency: Option<bool>,
    background: Option<PngBackground>,
    /// `Some(None)`: no correction, asked for as `null`.
    gamma: Option<Option<f64>>,
}

impl ImportParam {
    /// The `import` of the parameters `p` of `command`; `None` without one.
    pub(crate) fn parse(p: &Value, command: &str) -> Result<Option<Self>> {
        let import = match p.get("import") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Object(import)) => import,
            Some(_) => return Err(bad(command, "`import` must be an object of import options")),
        };
        refuse_unknown(import, &KEYS, "import", command)?;
        if given(import, "layerComp").is_some() {
            return Err(bad(command, "this file has no layer comps"));
        }
        // The older parameters say the same thing: two answers to one question are a mistake.
        for (old, key) in [("pdfPage", "pages"), ("layoutPage", "pages"), ("pdfCrop", "crop")] {
            if given(import, key).is_some() && p.get(old).is_some_and(|v| !v.is_null()) {
                return Err(bad(command, format!("give either `{old}` or `import.{key}`, not both")));
            }
        }
        let pages = match given(import, "pages") {
            None => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Number(n)) if n.is_u64() => Some(n.to_string()),
            Some(_) => return Err(bad(command, "`pages` must be a page number, or text such as \"1, 3-7\" or \"all\"")),
        };
        let crop = match name(import, "crop", command)? {
            Some(k) => {
                let crop = PdfCrop::from_name(k);
                Some(crop.ok_or_else(|| bad(command, format!("unknown crop `{k}` (crop, art, trim, bleed, media, contentVisible, contentAll)")))?)
            }
            None => None,
        };
        let update_layers = match name(import, "updateLayers", command)? {
            Some(k) => Some(UpdateLayers::from_name(k).ok_or_else(|| bad(command, format!("unknown updateLayers `{k}` (keep, file)")))?),
            None => None,
        };
        let png = match given(import, "png") {
            None => None,
            Some(Value::Object(png)) => Some(PngParam::parse(png, command)?),
            Some(_) => return Err(bad(command, "`png` must be an object {transparency?, background?, gamma?}")),
        };
        Ok(Some(Self {
            command: command.to_string(),
            pages,
            crop,
            transparent: switch(import, "transparentBackground", command)?,
            layers: given(import, "layers").map(|v| graphic_layers::changes_param(v, command)).transpose()?,
            update_layers,
            clip: given(import, "clip").map(|v| ClipChoice::parse(v, command)).transpose()?,
            png,
        }))
    }

    /// Refuses options that a file of this `kind` doesn't have.
    pub(crate) fn check(&self, kind: FileKind, command: &str) -> Result<()> {
        if !kind.has_import_options() {
            return Err(bad(command, format!("`import` doesn't apply to {}", kind.noun())));
        }
        let pdf = matches!(kind, FileKind::Pdf | FileKind::Ai);
        let bitmap = matches!(kind, FileKind::Psd | FileKind::Tiff | FileKind::Jpeg | FileKind::Png);
        let options = [
            ("pages", self.pages.is_some(), pdf || kind.is_document()),
            ("crop", self.crop.is_some(), pdf),
            ("transparentBackground", self.transparent.is_some(), pdf),
            ("layers", self.layers.is_some(), pdf),
            ("updateLayers", self.update_layers.is_some(), pdf),
            ("clip", self.clip.is_some(), bitmap),
            ("png", self.png.is_some(), kind == FileKind::Png),
        ];
        match options.into_iter().find(|(_, given, applies)| *given && !applies) {
            Some((key, ..)) => Err(bad(command, format!("`{key}` doesn't apply to {}", kind.noun()))),
            None => Ok(()),
        }
    }

    /// [`Self::check`], and what only the file itself can tell: whether a PNG names the background asked for.
    pub(crate) fn check_file(&self, kind: FileKind, bytes: &[u8]) -> Result<()> {
        self.check(kind, &self.command)?;
        // Without its transparency a picture has no background to show, whichever was chosen.
        let wanted = self.png.as_ref().is_some_and(|png| png.background == Some(PngBackground::File) && png.transparency != Some(false));
        if wanted && designcraft_images::png_facts(bytes).is_none_or(|facts| facts.background.is_none()) {
            return Err(bad(&self.command, "`background` can't be \"file\": this PNG names no background colour"));
        }
        Ok(())
    }

    /// Has `asset` read with these options; the ones not given stay as they are.
    pub(crate) fn apply(&self, asset: &mut Asset) {
        let mut options = asset.import_options().clone();
        options.pdf_transparent = self.transparent.unwrap_or(options.pdf_transparent);
        options.update_layers = self.update_layers.unwrap_or(options.update_layers);
        if let Some(png) = &self.png {
            options.png_transparency = png.transparency.unwrap_or(options.png_transparency);
            options.png_background = png.background.unwrap_or(options.png_background);
            options.png_gamma = png.gamma.unwrap_or(options.png_gamma);
            if !options.png_transparency {
                options.png_background = PngBackground::None;
            }
        }
        asset.set_import(options);
    }

    /// The pages asked for, from 0, of a file of `count` pages; `None` without a choice.
    pub(crate) fn page_list(&self, count: usize, artboards: bool) -> Result<Option<Vec<u32>>> {
        let Some(pages) = &self.pages else { return Ok(None) };
        page_list::parse_page_list(pages, count).map(Some).map_err(|e| bad(&self.command, e.message(artboards)))
    }

    /// The one page asked for, from 0, of a file of `count` pages that takes another's place; `None` without a choice.
    pub(crate) fn one_page(&self, count: usize, artboards: bool) -> Result<Option<u32>> {
        match self.page_list(count, artboards)?.as_deref() {
            None => Ok(None),
            Some([page]) => Ok(Some(*page)),
            Some(_) => Err(bad(&self.command, "A placement shows one page.")),
        }
    }

    /// The one page of a document asked for, from 1; `None` without a choice.
    pub(crate) fn document_page(&self) -> Result<Option<u64>> {
        let Some(pages) = &self.pages else { return Ok(None) };
        let page: Option<u64> = pages.trim().parse().ok();
        page.map(Some).ok_or_else(|| bad(&self.command, "one page of a document is placed at a time: `pages` must be its number"))
    }

    /// The box of a PDF page to show, when one was chosen.
    pub(crate) fn crop(&self) -> Option<PdfCrop> {
        self.crop
    }

    pub(crate) fn clip(&self) -> Option<ClipChoice> {
        self.clip
    }

    /// Whether the layers to show were chosen, be it the ones the file shows.
    pub(crate) fn chooses_layers(&self) -> bool {
        self.layers.is_some()
    }

    /// The layers of `bytes` a placement hides by this choice; `None` without one, and for one that shows what the file
    /// shows. Refused when the file lacks a layer named, or its layers can't be changed.
    pub(crate) fn hidden_layers(&self, bytes: &[u8]) -> Result<Option<Vec<String>>> {
        let Some(changes) = &self.layers else { return Ok(None) };
        let layers = graphic_layers::file_layers(bytes);
        let names: std::collections::HashSet<&str> = layers.iter().map(|layer| layer.name.as_str()).collect();
        if let Some(name) = changes.keys().find(|name| !names.contains(name.as_str())) {
            return Err(bad(&self.command, format!("the file has no layer named \"{name}\"")));
        }
        let hidden = graphic_layers::hidden_after(&layers, None, changes);
        if let Some(hidden) = &hidden {
            graphic_layers::check_choice(bytes, hidden, &self.command)?;
        }
        Ok(hidden)
    }
}

impl PngParam {
    fn parse(png: &Map<String, Value>, command: &str) -> Result<Self> {
        refuse_unknown(png, &PNG_KEYS, "png", command)?;
        let background = match name(png, "background", command)? {
            Some(k) => Some(PngBackground::from_name(k).ok_or_else(|| bad(command, format!("unknown background `{k}` (none, white, file)")))?),
            None => None,
        };
        let gamma = match png.get("gamma") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(v) => {
                let gamma = v.as_f64().filter(|gamma| ImportOptions::GAMMA.contains(gamma));
                Some(Some(gamma.ok_or_else(|| bad(command, "Gamma must be from 0.01 to 3.0."))?))
            }
        };
        Ok(Self { transparency: switch(png, "transparency", command)?, background, gamma })
    }
}

/// The value of `key`; `null` counts as omitted.
fn given<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|v| !v.is_null())
}

fn refuse_unknown(object: &Map<String, Value>, keys: &[&str], what: &str, command: &str) -> Result<()> {
    match object.keys().find(|key| !keys.contains(&key.as_str())) {
        Some(key) => Err(bad(command, format!("`{what}` has no option `{key}`; it takes {}", keys.join(", ")))),
        None => Ok(()),
    }
}

fn name<'a>(object: &'a Map<String, Value>, key: &str, command: &str) -> Result<Option<&'a str>> {
    given(object, key).map(|v| v.as_str().ok_or_else(|| bad(command, format!("`{key}` must be text")))).transpose()
}

fn switch(object: &Map<String, Value>, key: &str, command: &str) -> Result<Option<bool>> {
    given(object, key).map(|v| v.as_bool().ok_or_else(|| bad(command, format!("`{key}` must be true or false")))).transpose()
}
