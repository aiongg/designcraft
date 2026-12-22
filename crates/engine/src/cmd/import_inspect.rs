//! `import.inspect`: what a file offers Import Options, without placing it.

use designcraft_images::{alpha_channels, png_facts, saved_paths};
use serde_json::{Map, Value, json};

use super::file_kind::FileKind;
use super::graphic_layers::FileLayers;
use super::interchange::LinkedFiles;
use super::layout_source::LayoutSource;
use super::{bad, str_param};
use crate::{Result, Session};

const ID: &str = "import.inspect";

/// The formats, pages, layers, channels, saved paths and PNG settings of the file `p` names. No pixels are decoded; an
/// EPS is converted to say how it is drawn.
pub(super) fn inspect(s: &mut Session, p: &Value) -> Result<Value> {
    let source = super::file::read_source(p)?;
    let (name, bytes) = (source.name.as_str(), source.bytes.as_slice());
    let kind = FileKind::of(name, bytes);
    if kind.is_document() {
        return document_facts(kind, name, bytes, str_param(p, "path"));
    }
    let mut facts = Map::new();
    let mut set = |key: &str, value: Value| {
        facts.insert(key.to_string(), value);
    };
    set("format", json!(kind.name()));
    set("options", json!(kind.has_import_options()));
    set("artboards", json!(kind == FileKind::Ai));
    let (mut layers, mut comps, mut channels, mut paths) = (json!([]), json!([]), json!([]), json!([]));
    let mut warnings: Vec<&str> = Vec::new();
    match kind {
        FileKind::Pdf | FileKind::Ai => {
            designcraft_render::check_pdf_input_size(bytes.len()).map_err(|e| bad(ID, e.to_string()))?;
            let sizes = designcraft_render::pdf_page_sizes(bytes)
                .filter(|sizes| !sizes.is_empty())
                .ok_or_else(|| bad(ID, format!("{name}: {}", designcraft_render::unreadable_reason(bytes))))?;
            set("pages", json!(sizes.len()));
            set("pageSizes", json!(sizes));
            layers = FileLayers::read(&source.bytes).listed();
        }
        FileKind::Psd | FileKind::Tiff | FileKind::Jpeg | FileKind::Png | FileKind::Picture => {
            let (w, h) = designcraft_render::placeable_size(name, bytes).map_err(|e| bad(ID, e))?;
            set("pages", json!(1));
            set("pageSizes", json!([super::file::natural_size(bytes, None, 0, (w, h))]));
            if kind == FileKind::Psd {
                let file = FileLayers::read(&source.bytes);
                layers = file.listed();
                let (listed, unread) = file.listed_comps();
                comps = listed;
                warnings.extend(unread);
                if let Some(problem) = file.problem() {
                    set("layerProblem", json!(problem.text()));
                }
            }
        }
        _ => {}
    }
    if matches!(kind, FileKind::Psd | FileKind::Tiff | FileKind::Jpeg | FileKind::Png) {
        let png = png_facts(bytes).filter(|_| kind == FileKind::Png);
        let mut transparent = png.as_ref().is_some_and(|png| png.transparency);
        let mut problems = Vec::new();
        match alpha_channels(bytes) {
            Ok(alpha) => {
                transparent |= alpha.transparency;
                channels = alpha.channels.iter().enumerate().map(|(index, name)| json!({"index": index, "name": name})).collect();
            }
            Err(e) => problems.push(e),
        }
        match saved_paths(bytes) {
            Ok((saved, clipping)) => {
                paths = saved
                    .iter()
                    .enumerate()
                    .map(|(index, path)| json!({"index": index, "name": path.name, "clipping": clipping == Some(index)}))
                    .collect();
            }
            Err(e) => problems.push(e),
        }
        if !problems.is_empty() {
            // One damaged directory can fail both readers in the same words.
            problems.dedup();
            set("clipProblem", json!(problems.join("; ")));
        }
        set("transparency", json!(transparent));
        if let Some(png) = png {
            let mut settings = json!({"transparency": png.transparency, "colourManaged": png.colour_managed});
            if let Some(background) = png.background {
                settings["background"] = json!(background);
            }
            if let Some(gamma) = png.gamma.map(|gamma| (100.0 / gamma).round() / 100.0).filter(|gamma| gamma.is_finite()) {
                settings["gamma"] = json!(gamma);
            }
            set("png", settings);
        }
    }
    for (key, value) in super::eps::inspect(s, bytes).into_iter().flatten() {
        set(key, value);
    }
    set("layers", layers);
    set("comps", comps);
    set("alphaChannels", channels);
    set("savedPaths", paths);
    set("warnings", json!(warnings));
    Ok(Value::Object(facts))
}

/// [`inspect`] for a DesignCraft, IDML or INDD document called `name`, read from the file `path` when it has one. The
/// files it links to aren't read.
fn document_facts(kind: FileKind, name: &str, bytes: &[u8], path: Option<&str>) -> Result<Value> {
    let layout = LayoutSource::read_with(name, bytes, path, LinkedFiles::Unread).map_err(|e| bad(ID, format!("{name}: {e}")))?;
    Ok(json!({
        "format": kind.name(),
        "options": true,
        "artboards": false,
        "pages": layout.page_count(),
        "pageSizes": layout.page_sizes(),
        "layers": [],
        "comps": [],
        "alphaChannels": [],
        "savedPaths": [],
        "warnings": layout.warnings(),
    }))
}
