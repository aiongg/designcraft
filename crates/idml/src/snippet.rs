//! Object snippets (`.idms`): page items, with what they use, as a single XML document.
//!
//! [`snippet_from_items`] and [`items_from_snippet`] map a document's objects to and from the file as IDML export and
//! import map them, so an object loses in a snippet what it loses in a package. [`read_snippet`] and [`snippet_xml`]
//! know only the file and its elements.

use std::sync::Arc;

use craft_idml::model::ItemKind;
use craft_xml::{El, Node};
use designcraft_doc::{Asset, Document};
use designcraft_geom::Affine;

use crate::export::snippet_root;
use crate::import::import_snippet;
use crate::names::SNIPPET_ORIGIN_LABEL;
use crate::{ExportOptions, GlyphChar, IdmlError, Imported};

mod container;

pub use container::{MAX_SNIPPET_BYTES, MAX_SNIPPET_DEPTH, Snippet, is_snippet, read_snippet, snippet_xml};

/// Most objects a snippet may hold, groups and anchored objects counted too.
pub const MAX_SNIPPET_ITEMS: usize = 100_000;

/// Most bytes one picture inside a snippet may have.
pub const MAX_SNIPPET_IMAGE_BYTES: usize = 128 << 20;

/// Farthest from the origin a file may say its spread begins, in points. Larger than any page.
const MAX_ORIGIN: f64 = 1e6;

/// What a snippet file holds.
#[derive(Debug)]
pub struct SnippetItems {
    /// The document has the objects on its only spread, which has no pages, with the stories, styles, swatches and layers
    /// of the file.
    pub imported: Imported,
    /// The file doesn't say where the spread its objects come from begins. They are placed from the origin IDML measures
    /// from: the spread they go to has it at [`crate::spread_origin`].
    pub from_origin: bool,
    /// The file has layers. Without any, the one layer of the document means nothing.
    pub layered: bool,
}

/// The snippet file of the objects on the first spread of `doc`, with everything else `doc` has: its stories, styles,
/// swatches and layers. Pictures are written into the file, those of linked files too. Also a warning for each thing the
/// file doesn't keep. The error says in English why there is no file.
pub fn snippet_from_items(doc: &Document, opts: &ExportOptions) -> Result<(Vec<u8>, Vec<String>), String> {
    let opts = ExportOptions { embed_images: true, ..opts.clone() };
    let (root, mut warnings) = snippet_root(doc, &opts);
    check_contents(root.elements(), MAX_SNIPPET_ITEMS, MAX_SNIPPET_IMAGE_BYTES)?;
    warnings.extend(pictures_without_data(&root));
    let bytes = snippet_xml(&root).map_err(reason)?;
    Ok((bytes, warnings))
}

/// The objects of the snippet file `bytes`. `read_link` and `link_asset` are asked for the pictures the file only links to
/// ([`crate::import_idml_linked`]), and `glyph_char` is [`crate::import_idml_report_with_fonts`]'s. The error says in
/// English what is wrong with the file.
pub fn items_from_snippet(
    bytes: &[u8],
    read_link: &dyn Fn(&str) -> Option<Vec<u8>>,
    glyph_char: GlyphChar<'_>,
    link_asset: &dyn Fn(&str, &mut Asset),
) -> Result<SnippetItems, String> {
    let mut snippet = read_snippet(bytes).map_err(reason)?;
    check_contents(snippet.top(), MAX_SNIPPET_ITEMS, MAX_SNIPPET_IMAGE_BYTES)?;
    let origin = origin_label(&snippet.root);
    let layered = snippet.top().any(|e| e.local() == "Layer");
    let with_pages = snippet.top().any(|e| e.local() == "Spread" && e.elements().any(|c| c.local() == "Page"));
    let mut root = El::new("Document");
    root.attrs.clone_from(&snippet.root.attrs);
    let warnings = std::mem::take(&mut snippet.warnings);
    let mut top = snippet.into_top();
    if !top.iter().any(|e| e.local() == "Spread") {
        top.push(El::new("Spread"));
    }
    let read = craft_idml::Document { root, top, warnings, metadata: None };
    let mut imported = import_snippet(read, read_link, glyph_char, link_asset).map_err(|e| match e {
        IdmlError::NotIdml(msg) | IdmlError::Invalid(msg) | IdmlError::Part { msg, .. } => msg,
    })?;
    let document = &mut imported.document;
    // Spreads with pages come in measured from their top left, as in a package.
    let shift = origin.filter(|_| !with_pages).map(|(x, y)| Affine::translate((x, y)));
    let others = document.spreads.split_off(document.spreads.len().min(1));
    if let Some(spread) = document.spreads.first_mut().map(Arc::make_mut) {
        for item in others.iter().flat_map(|other| other.items.iter()) {
            spread.items.push(Arc::clone(item));
        }
        if let Some(shift) = shift {
            for item in &mut spread.items {
                let item = Arc::make_mut(item);
                item.xf = shift * item.xf;
            }
        }
    }
    Ok(SnippetItems { imported, from_origin: origin.is_none() && !with_pages, layered })
}

/// [`SNIPPET_ORIGIN_LABEL`]'s point, when the document `root` has one that can be used.
fn origin_label(root: &El) -> Option<(f64, f64)> {
    let label = root.child("Properties")?.child("Label")?;
    let value = label.elements().find(|e| e.attr("Key") == Some(SNIPPET_ORIGIN_LABEL))?.attr("Value")?;
    let (x, y) = value.split_once(' ')?;
    let read = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.abs() <= MAX_ORIGIN);
    Some((read(x)?, read(y)?))
}

/// Refuses more than `items` objects, or a picture of more than `image` bytes, among the elements `top` of a snippet.
fn check_contents<'a>(top: impl Iterator<Item = &'a El>, items: usize, image: usize) -> Result<(), String> {
    let mut stack: Vec<&El> = top.filter(|e| matches!(e.local(), "Spread" | "Story")).collect();
    let mut found = 0usize;
    while let Some(el) = stack.pop() {
        found += usize::from(ItemKind::of(el.local()).is_some());
        if found > items {
            return Err(format!("it has more than {items} objects"));
        }
        if el.local() == "Contents" && decoded_size(el) > image {
            return Err(format!("a picture in it is larger than {} MiB", image >> 20));
        }
        stack.extend(el.elements());
    }
    Ok(())
}

/// A warning for each picture of the snippet `root` that has no data: its file couldn't be read.
fn pictures_without_data(root: &El) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut stack: Vec<&El> = root.elements().filter(|e| matches!(e.local(), "Spread" | "Story")).collect();
    while let Some(el) = stack.pop() {
        let picture = matches!(el.local(), "Image" | "PDF" | "EPS");
        if picture && el.child("Properties").and_then(|p| p.child("Contents")).is_none() {
            let link = el.child("Link").and_then(|link| link.attr("LinkResourceURI")).unwrap_or_default();
            let warning = format!("a picture could not be read, so the snippet has only the link to it: {link}");
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        stack.extend(el.elements());
    }
    warnings
}

/// How many bytes the Base64 text of `contents` holds, give or take its padding.
fn decoded_size(contents: &El) -> usize {
    let digits = |text: &String| text.bytes().filter(|b| !b.is_ascii_whitespace()).count();
    let texts = contents.children.iter().map(|n| match n {
        Node::Text(text) | Node::CData(text) => digits(text),
        _ => 0,
    });
    texts.sum::<usize>() / 4 * 3
}

/// What is wrong with the file, without calling it an IDML package.
fn reason(e: craft_idml::Error) -> String {
    match e {
        craft_idml::Error::NotIdml(msg) | craft_idml::Error::Part { msg, .. } => msg,
        craft_idml::Error::TooLarge { limit, .. } => format!("it is larger than {} MiB", limit >> 20),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_and_pictures_past_the_limits_are_refused() {
        let picture = |text: &str| El::new("Rectangle").with_child(El::new("Image").with_child(El::new("Contents").with_text(text)));
        let group = El::new("Group").with_child(picture("AAAA\nAAAA")).with_child(El::new("Oval"));
        // Anchored objects count, resources that look like objects don't.
        let story = El::new("Story").with_child(El::new("TextFrame"));
        let top = [El::new("Spread").with_child(group), story, El::new("Color").with_child(El::new("Oval"))];
        assert!(check_contents(top.iter(), 4, 6).is_ok());
        assert!(check_contents(top.iter(), 3, 6).is_err());
        assert!(check_contents(top.iter(), 4, 5).is_err());
    }
}
