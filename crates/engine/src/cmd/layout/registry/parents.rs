//! Parent spreads.

use super::super::parent_make::{duplicate, from_spread};
use super::super::parent_use::{delete, show_items, unused};
use super::super::parents::{new_parent, parent_options, parent_ref};
use super::super::{CommandSpec, Value, bad, cmd, has_doc, json};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.parents.new",
            "New Parent…",
            ["Layout", "Pages"],
            None,
            "{prefix?: 1–4 characters without `-` (default: the next free letter), name?: \"Parent\", basedOn?: id|\"A-Parent\"|\"A\"|null, pages?: 1–10, preset?: page size name, width?: points, height?: points, orientation?: portrait|landscape (applied after width/height: it puts the shorter side as width for portrait, as height for landscape, so it can swap them)} → {id, prefix}",
            has_doc,
            new_parent
        ),
        cmd!(
            "layout.parents.duplicate",
            "Duplicate Parent Spread",
            ["Layout", "Pages"],
            None,
            "{parent?: id|\"A-Parent\"|\"A\" | parents?: [id|\"A-Parent\"|\"A\"] (one of the two)} — a copy of each with the next free prefix, its pages, items and base → {id, prefix, parents: [{id, prefix}]}, in the order given; id and prefix are the last copy's",
            has_doc,
            duplicate
        ),
        cmd!(
            "layout.parents.fromSpread",
            "Save As Parent",
            ["Layout", "Pages"],
            None,
            "{pages: [0-based page indices] | 1-based range string (\"1-5, 8\", \"8-\", \"all\")} — a new parent from each spread that holds one of the pages: its pages with their margins, columns and guides, and a copy of its objects, based on the parent of the spread's first page. The document's pages stay as they are → {parents: [{id, prefix, label}], mixed: whether the pages of a spread have different parents}",
            has_doc,
            from_spread
        ),
        cmd!(
            query "layout.parents.selectUnused",
            "Select Unused Parents",
            ["Layout", "Pages"],
            None,
            "{} → {ids} — the parents that no document page has and that no parent in use is based on, directly or through others",
            has_doc,
            unused
        ),
        cmd!(
            "layout.parents.delete",
            "Delete Parent Spread",
            ["Layout", "Pages"],
            None,
            "{id?: parent spread id | ids?: [parent spread ids] (one of the two)} — unapply the parents and keep local overrides as ordinary items; an unknown id deletes nothing → {deleted, unapplied: how many document pages had one of them}",
            has_doc,
            delete
        ),
        cmd!(
            "layout.pages.parentItems",
            "Hide or Show Parent Items",
            ["Layout", "Pages"],
            None,
            "{pages?: [0-based page indices] | 1-based range string (\"1-5, 8\", \"8-\", \"all\"), parent?: id|\"A-Parent\"|\"A\", parents?: [id|\"A-Parent\"|\"A\"] (one of the three), show: bool} — hide or show the parent's items on every page of the pages' spreads, or on the own pages of a parent, or of several, those of the parent it is based on; the pages keep their parent, margins and overrides; spreads whose pages have no parent, and parents without a base, are left alone, and with nothing else given it is refused → {changed: how many spreads changed}",
            has_doc,
            show_items
        ),
        cmd!(
            noundo "layout.parents.edit",
            "Edit Parents",
            [],
            None,
            "{on?: bool, parent?: id|\"A-Parent\"|\"A\"} — show parent spreads on the canvas; `parent` shows that parent (and implies on). Turning on without `parent` shows the first parent",
            has_doc,
            |s, p| {
                const ID: &str = "layout.parents.edit";
                let doc = s.doc()?.doc.clone();
                let parent = match p.get("parent") {
                    None | Some(Value::Null) => None,
                    v => match parent_ref(ID, &doc, v)? {
                        Some(Some(id)) => Some(id),
                        _ => return Err(bad(ID, "`parent` names a parent to show")),
                    },
                };
                let st = s.doc_mut()?;
                let was = st.editing_parents;
                let on = p.get("on").and_then(Value::as_bool).unwrap_or(parent.is_some() || !was);
                st.editing_parents = on;
                st.selection = Default::default();
                st.refresh_pasteboards();
                st.bump_revision();
                // The parent to show: the one asked for, or the first when editing starts.
                let index = match parent {
                    Some(id) => doc.parent_index(id),
                    None if !was && !doc.parents.is_empty() => Some(0),
                    None => None,
                };
                let shown = index.filter(|_| on);
                if let Some(i) = shown {
                    s.ui_requests.push(crate::UiRequest::View { params: json!({"showSpread": designcraft_doc::SpreadRef::Parent(i)}) });
                }
                Ok(json!({"on": on, "parent": shown.and_then(|i| doc.parents.get(i)).map(|x| x.id.0)}))
            }
        ),
        cmd!(
            "layout.parents.options",
            "Parent Options…",
            [],
            None,
            "{parent: id|\"B-Parent\"|\"B\", prefix?: 1–4 characters without `-`, name?, basedOn?: id|\"A-Parent\"|\"A\"|null (= [None]), pages?: 1–10, preset?: page size name, width?: points, height?: points, orientation?: portrait|landscape (applied after width/height: it puts the shorter side as width for portrait, as height for landscape, so it can swap them), adjustLayout?: bool (a new size adjusts as in layout.pageSize)} — edit a parent spread's name, base, page count, size and orientation → {parent, prefix, name, basedOn, adjusted? (as for layout.adjust), adapted? (as for layout.pageSize)}",
            has_doc,
            parent_options
        ),
    ]
}
