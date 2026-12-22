//! Styles the document names and doesn't have: a file edited by hand or damaged can hold such names.
//! Text and items that use one look as they do without a style, and are written so.

use std::collections::{BTreeSet, HashMap, HashSet};

use designcraft_doc::Document;

use super::{CHAR_BUILTINS, El, NO_CHAR_ID, NO_PARA_ID, Node, OBJECT_BUILTINS, PARA_BUILTINS, names};

/// Names a warning lists.
const SHOWN: usize = 10;

const STROKE: &str = "CustomStrokeStyle/";

/// The kinds of style, each with the id of having none.
const NONE: [(&str, &str); 6] = [
    ("ParagraphStyle/", NO_PARA_ID),
    ("CharacterStyle/", NO_CHAR_ID),
    ("ObjectStyle/", "ObjectStyle/$ID/[None]"),
    ("CellStyle/", "CellStyle/$ID/[None]"),
    ("TableStyle/", "TableStyle/$ID/[Basic Table]"),
    // `names::custom_stroke_self`; a stroke without its style is drawn solid.
    (STROKE, "StrokeStyle/$ID/Solid"),
];

/// The styles generating a table of contents makes when they aren't there. A TOC style that names
/// none of its own means these.
const GENERATED_TOC: [&str; 2] = ["ParagraphStyle/TOC Title", "ParagraphStyle/TOC Level "];

/// The ids of the document's styles, and the names found that have none.
pub(super) struct StyleIds {
    known: HashSet<String>,
    /// The stroke styles that IDML has no element for, with the built-in one that looks like each.
    plain_strokes: HashMap<String, String>,
    missing: BTreeSet<String>,
}

impl StyleIds {
    pub(super) fn of(d: &Document) -> StyleIds {
        let s = &d.styles;
        let known = s
            .paragraph
            .iter()
            .map(|p| names::style_self("ParagraphStyle", PARA_BUILTINS, &p.name))
            .chain(s.character.iter().map(|c| names::style_self("CharacterStyle", CHAR_BUILTINS, &c.name)))
            .chain(s.object.iter().map(|o| names::style_self("ObjectStyle", OBJECT_BUILTINS, &o.name)))
            .chain(s.cell.iter().map(|c| names::style_self("CellStyle", names::CELL_BUILTINS, &c.name)))
            .chain(s.table.iter().map(|t| names::style_self("TableStyle", names::TABLE_BUILTINS, &t.name)))
            .chain(d.stroke_styles.iter().filter(|st| super::graphics::has_element(&st.kind)).map(|st| names::custom_stroke_self(&st.name)))
            .collect();
        let plain_strokes = d
            .stroke_styles
            .iter()
            .filter(|st| !super::graphics::has_element(&st.kind) && !matches!(st.kind, designcraft_doc::StrokeType::Style { .. }))
            .map(|st| (names::custom_stroke_self(&st.name), names::stroke_type_out(&st.kind, || ())))
            .collect();
        StyleIds { known, plain_strokes, missing: BTreeSet::new() }
    }

    /// `root` with every reference to a style the document lacks turned into one to no style. A
    /// Next Style that is missing goes: the style then follows itself. So does a style a TOC style
    /// formats with, which then is the one generating the table makes.
    pub(super) fn settle(&mut self, mut root: El) -> El {
        let mut open = vec![&mut root];
        while let Some(el) = open.pop() {
            let element = el.local().to_string();
            let toc = matches!(element.as_str(), "TOCStyle" | "TOCStyleEntry");
            el.attrs.retain_mut(|(key, value)| {
                if !crate::check::is_reference(&element, key) {
                    return true;
                }
                if toc && !self.known.contains(value.as_str()) && GENERATED_TOC.iter().any(|made| value.starts_with(made)) {
                    return false;
                }
                match self.stand_in(value) {
                    Some(_) if key == "NextStyle" || toc => return false,
                    Some(none) => *value = none,
                    None => {}
                }
                true
            });
            // `<BasedOn type="object">…</BasedOn>`
            if el.get("type") == Some("object")
                && let Some(none) = self.stand_in(&el.text_content())
            {
                el.children = vec![Node::Text(none)];
            }
            open.extend(el.children.iter_mut().filter_map(|n| match n {
                Node::El(e) => Some(e),
                _ => None,
            }));
        }
        root
    }

    /// The id to write in place of `id`, when that is a style's and there is no such style.
    pub(super) fn stand_in(&mut self, id: &str) -> Option<String> {
        let &(kind, none) = NONE.iter().find(|(kind, _)| id.starts_with(*kind))?;
        if id.contains("/$ID/") || self.known.contains(id) {
            return None;
        }
        if let Some(plain) = self.plain_strokes.get(id) {
            return Some(plain.clone());
        }
        let name = names::unescape_id(id.strip_prefix(kind).unwrap_or(id));
        // The id of a stroke style has its name; the others have the IDML name, with groups in it.
        self.missing.insert(if kind == STROKE { name } else { names::style_name_in(&[], &name) });
        Some(none.to_string())
    }

    pub(super) fn warning(&self) -> Option<String> {
        let shown: Vec<&str> = self.missing.iter().take(SHOWN).map(String::as_str).collect();
        let more = if self.missing.len() > SHOWN { ", \u{2026}" } else { "" };
        (!shown.is_empty()).then(|| {
            format!(
                "{} style(s) are missing from the document, and what uses them is written without a style: {}{more}",
                self.missing.len(),
                shown.join(", ")
            )
        })
    }
}
