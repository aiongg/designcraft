//! The `Document` element of a snippet file: the elements an IDML package keeps in its parts, in one tree.

use craft_idml::model::ItemKind;
use craft_xml::{El, Node};

use super::common::uid;
use super::spread::spread_origin;
use super::{Document, Ex, ExportOptions};
use crate::DOM_VERSION;
use crate::names::SNIPPET_ORIGIN_LABEL;
use crate::xml::to_craft;

/// The first spread's items of `doc` with its stories, styles, swatches and layers, written as a package writes them, and
/// the export's warnings. The spread has no pages, as snippets have none: a label on the document says where the top left of
/// the spread is from the origin its items are measured from.
pub(crate) fn snippet_root(doc: &Document, opts: &ExportOptions) -> (El, Vec<String>) {
    let mut ex = Ex::new(doc, opts);
    let root = ex.snippet();
    (root, ex.warnings)
}

impl Ex<'_> {
    fn snippet(&mut self) -> El {
        let d = self.d;
        let mut root = El::new("Document").with_attr("DOMVersion", DOM_VERSION).with_attr("Self", "d");
        // Stories first (they register fonts).
        let stories: Vec<Node> = d.stories.values().map(|story| Node::El(to_craft(&self.story_el(story)))).collect();
        let styles = to_craft(&self.styles_part());
        let mut spread = None;
        if let Some(sp) = d.spreads.first() {
            let (x, y) = spread_origin(sp, d.settings.facing_pages);
            let pair = El::new("KeyValuePair").with_attr("Key", SNIPPET_ORIGIN_LABEL).with_attr("Value", format!("{x} {y}"));
            root.children.push(Node::El(El::new("Properties").with_child(El::new("Label").with_child(pair))));
            let mut el = El::new("Spread").with_attr("Self", uid(sp.id.0));
            let written = to_craft(&self.spread_el_doc(sp, 0));
            el.children = written.children.into_iter().filter(|n| matches!(n, Node::El(e) if ItemKind::of(e.local()).is_some())).collect();
            spread = Some(Node::El(el));
        }
        let graphic = self.graphic_part();
        let fonts = self.fonts_part();
        let mut parts = [("idPkg:Graphic", graphic), ("idPkg:Fonts", fonts), ("idPkg:Styles", styles)];
        for node in to_craft(&self.designmap(&[], &[], &[])).children {
            let Node::El(el) = node else { continue };
            if let Some((_, part)) = parts.iter_mut().find(|(name, _)| *name == el.name) {
                root.children.append(&mut part.children);
                continue;
            }
            // The document's preferences, sections and own labels aren't the objects'.
            if !el.name.starts_with("idPkg:") && !matches!(el.name.as_str(), "Section" | "Properties") {
                root.children.push(Node::El(el));
            }
        }
        root.children.extend(spread);
        root.children.extend(stories);
        root
    }
}
