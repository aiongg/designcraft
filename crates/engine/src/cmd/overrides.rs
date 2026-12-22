//! Parent item overrides (Layout › Pages): copy parent-page items onto a document page so they
//! can be edited there (the parent's version is hidden on that page), remove those local
//! overrides, or detach them from the parent.

use std::sync::Arc;

use designcraft_doc::{Document, ItemId, OverrideCopy, SpreadRef};
use designcraft_geom::Vec2;
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, has_selection};
use crate::{Result, Session};

mod allow;
mod copies;
mod sync;

pub(crate) use sync::{needed as sync_needed, sync};

/// The parent item override commands: allow, override, remove local overrides, detach.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.parents.allowItemOverrides",
            "Allow Parent Item Overrides on Selection",
            ["Layout", "Pages"],
            None,
            "{ids?: items on parent spreads (default: the selection), allow: bool} → {changed} — whether pages may override the items; an id that is no parent item changes nothing, and overrides made before stay",
            has_selection,
            allow::set
        ),
        cmd!(
            "layout.overrideParentItems",
            "Override All Parent Page Items",
            ["Layout", "Pages"],
            Some("Cmd+Alt+Shift+L"),
            "{page (0-based) | pages: [0-based] (every page of their spreads), ids?: parent items (default: all visible ones that show there)} → {ids: the editable copies, skipped?: how many parent items don't allow overrides} — the other visible frames of a text frame's thread on the spread come along and stay threaded",
            has_doc,
            override_items
        ),
        cmd!(
            "layout.removeOverrides",
            "Remove All Local Overrides",
            ["Layout", "Pages"],
            None,
            "{page (0-based) | pages: [0-based] (every page of their spreads) | ids: local overrides} → {removed} — deletes the overridden copies; the parent items show again",
            has_doc,
            remove_overrides
        ),
        cmd!(
            "layout.detachAll",
            "Detach All Objects from Parent",
            ["Layout", "Pages"],
            None,
            "{page (0-based) | pages: [0-based] (every page of their spreads) | ids: local overrides} → {detached} — the overridden copies become ordinary items, and the parent items show again beneath them",
            has_doc,
            detach_all
        ),
    ]
}

const OVERRIDE: &str = "layout.overrideParentItems";

/// The pages a command names, 0-based: `page` alone, or every page of the spreads that hold one of `pages`. Without
/// either, the page of the selected object, else the first.
fn pages_param(s: &Session, p: &Value, cmd: &str) -> Result<Vec<usize>> {
    let st = s.doc()?;
    let d = &st.doc;
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let exists = |page: usize| if page < d.page_count() { Ok(page) } else { Err(bad(cmd, format!("no page {page}"))) };
    let page = p.get("page").filter(|v| !v.is_null());
    let Some(pages) = p.get("pages").filter(|v| !v.is_null()) else {
        let page = match page {
            Some(v) => index(v).ok_or_else(|| bad(cmd, format!("`page` is a page index, not {v}")))?,
            None => st.selection.items.first().and_then(|i| d.page_of_item(*i)).unwrap_or(0),
        };
        return Ok(vec![exists(page)?]);
    };
    if page.is_some() {
        return Err(bad(cmd, "give `page` or `pages`, not both"));
    }
    let listed = pages.as_array().filter(|a| !a.is_empty()).ok_or_else(|| bad(cmd, "`pages` is a list of page indexes"))?;
    let mut spreads = std::collections::BTreeSet::new();
    for v in listed {
        let page = exists(index(v).ok_or_else(|| bad(cmd, format!("`pages` lists page indexes, not {v}")))?)?;
        spreads.extend(d.page_loc(page).map(|(si, _)| si));
    }
    let of = |si: &usize| {
        let first = d.first_page_of_spread(*si);
        first..first.saturating_add(d.spreads.get(*si).map_or(0, |sp| sp.pages.len()))
    };
    Ok(spreads.iter().flat_map(of).collect())
}

/// The parent items that show on a document page (its parent's and that parent's bases', back to
/// front, less those already overridden), each with the offset from its parent spread to the
/// document spread. `None` when the page has no parent.
pub(crate) fn parent_items(d: &Document, page: usize) -> Option<Vec<(ItemId, Vec2)>> {
    let (si, pi) = d.page_loc(page)?;
    let sr = SpreadRef::Doc(si);
    if d.shown_parent_pages(sr, pi).is_empty() {
        return None;
    }
    Some(d.shown_parent_items(sr, pi).into_iter().map(|s| (s.item.id, Vec2::new(s.dx, 0.0))).collect())
}

/// Put local copies of `picked` (from [`parent_items`]) on document page `page`, each hiding the
/// parent item it overrides there. Returns the copies, in the order of `picked`. Take the items of
/// one page together: copied form fields keep the names they share, and threads stay together.
pub(crate) fn override_on_page(d: &mut Document, page: usize, picked: &[(ItemId, Vec2)]) -> Result<Vec<ItemId>> {
    let (si, pi) = d.page_loc(page).ok_or_else(|| bad(OVERRIDE, "no such page"))?;
    let picked: Vec<_> = picked.iter().map(|(id, off)| (pi, *id, *off)).collect();
    copies::copy_set(d, si, &picked)
}

/// `layout.overrideParentItems`: local copies of the parent items the pages show (all visible ones, or
/// those in `ids`), each hiding the item it overrides.
fn override_items(s: &mut Session, p: &Value) -> Result<Value> {
    let pages = pages_param(s, p, OVERRIDE)?;
    let wanted = allow::ids_of(OVERRIDE, p)?;
    let d = &s.doc()?.doc;
    let refused = allow::parent_items_that(d, false);
    if let Some(id) = wanted.iter().flatten().find(|id| refused.contains(id)) {
        return Err(bad(OVERRIDE, format!("item {} doesn't allow overrides", id.0)));
    }
    if pages.iter().all(|page| parent_items(d, *page).is_none()) {
        return Err(bad(OVERRIDE, if p.get("pages").is_some() { "the pages have no parent" } else { "the page has no parent" }));
    }
    let plan = copies::Plan::new(d, &pages, wanted.as_deref());
    let mut out = json!({"ids": []});
    if plan.skipped > 0 {
        out["skipped"] = json!(plan.skipped);
    }
    if plan.is_empty() {
        return Ok(out);
    }
    s.edit(|d, sel| {
        let (all, asked) = plan.copy(d)?;
        *sel = designcraft_doc::Selection::items(asked);
        out["ids"] = json!(all.iter().map(|i| i.0).collect::<Vec<_>>());
        Ok(out)
    })
}

/// The overrides a command acts on.
struct Overrides {
    copies: Vec<OverrideCopy>,
    /// Without `ids`: the pages, (spread, page on it), that show every parent item again.
    pages: Vec<(usize, usize)>,
}

impl Overrides {
    /// The overrides `ids` lists, whatever their page, else all on the pages the call names ([`pages_param`]).
    fn named(s: &Session, p: &Value, cmd: &str) -> Result<Overrides> {
        let d = &s.doc()?.doc;
        if let Some(ids) = allow::ids_of(cmd, p)? {
            let find = |id: &ItemId| d.override_copy(*id).filter(|c| matches!(c.loc.spread, SpreadRef::Doc(_)));
            let copy = |id: &ItemId| find(id).ok_or_else(|| bad(cmd, format!("item {} doesn't override a parent item on a page", id.0)));
            let ids: std::collections::BTreeSet<ItemId> = ids.into_iter().collect();
            return Ok(Overrides { copies: ids.iter().map(copy).collect::<Result<_>>()?, pages: Vec::new() });
        }
        let pages: Vec<(usize, usize)> = pages_param(s, p, cmd)?.into_iter().filter_map(|abs| d.page_loc(abs)).collect();
        let spreads: std::collections::BTreeSet<usize> = pages.iter().map(|(si, _)| *si).collect();
        let on = |c: &OverrideCopy, si: usize| c.page.or(c.on).is_some_and(|pi| pages.contains(&(si, pi)));
        let copies = spreads.into_iter().flat_map(|si| d.override_copies(SpreadRef::Doc(si)).into_iter().filter(move |c| on(c, si))).collect();
        Ok(Overrides { copies, pages })
    }

    /// How many parent items stay away from the pages because their override was deleted.
    fn deleted(&self, d: &Document) -> usize {
        let hidden = |(si, pi): &(usize, usize)| d.spreads.get(*si).and_then(|sp| sp.pages.get(*pi)).map_or(0, |pg| pg.overridden.len());
        self.pages.iter().map(hidden).sum::<usize>().saturating_sub(self.copies.iter().filter(|c| c.page.is_some()).count())
    }

    /// Lets the parent items of the copies show again on their pages. Not one that another override on the page still hides.
    fn show_parent_items(&self, d: &mut Document) {
        for copy in &self.copies {
            let (Some(page), SpreadRef::Doc(si)) = (copy.page, copy.loc.spread) else { continue };
            if d.override_copies(copy.loc.spread).iter().any(|other| other.of == copy.of && other.page == Some(page)) {
                continue;
            }
            if let Some(pg) = d.spreads.get_mut(si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(page)) {
                pg.overridden.retain(|id| *id != copy.of);
            }
        }
    }
}

/// `layout.removeOverrides`: deletes the overrides, and the parent items show again.
fn remove_overrides(s: &mut Session, p: &Value) -> Result<Value> {
    let overrides = Overrides::named(s, p, "layout.removeOverrides")?;
    let removed = overrides.copies.len().saturating_add(overrides.deleted(&s.doc()?.doc));
    if removed == 0 {
        return Ok(json!({"removed": 0}));
    }
    s.edit(|d, sel| {
        for copy in &overrides.copies {
            // One inside another is gone with it.
            if d.item(copy.id).is_some() {
                d.remove_item(copy.id)?;
            }
        }
        overrides.show_parent_items(d);
        for (si, pi) in &overrides.pages {
            if let Some(pg) = d.spreads.get_mut(*si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(*pi)) {
                pg.overridden.clear();
            }
        }
        sel.items.retain(|id| d.item(*id).is_some());
        Ok(json!({"removed": removed}))
    })
}

/// `layout.detachAll`: the overrides become ordinary items, and the parent items show again beneath them.
fn detach_all(s: &mut Session, p: &Value) -> Result<Value> {
    let overrides = Overrides::named(s, p, "layout.detachAll")?;
    if overrides.copies.is_empty() {
        return Ok(json!({"detached": 0}));
    }
    s.edit(|d, _| {
        for copy in &overrides.copies {
            if let Some(it) = d.item_mut_at(&copy.loc) {
                it.detach();
            }
        }
        overrides.show_parent_items(d);
        Ok(json!({"detached": overrides.copies.len()}))
    })
}

/// Makes the overrides among `new`, copies the user made of objects, ordinary items where they override nothing: no page
/// of their spread hides the parent item, or it hides it for another override, such as the one they were copied from.
pub(crate) fn plain_copies(d: &mut Document, new: &[ItemId]) {
    let overrides: Vec<OverrideCopy> = new.iter().filter_map(|id| d.override_copy(*id)).collect();
    for copy in overrides {
        let mut others = d.override_copies(copy.loc.spread).into_iter().filter(|other| other.id != copy.id);
        if copy.page.is_some() && !others.any(|other| other.of == copy.of && other.page == copy.page) {
            continue;
        }
        if let Some(it) = d.item_mut(copy.id) {
            it.detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_remove_and_detach_parent_items() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": false})).unwrap();
        // A folio frame on the parent.
        let r = s
            .execute(
                "frame.create",
                &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72, 720, 300, 750], "content": "text", "text": "Folio"}),
            )
            .unwrap();
        let parent_id = ItemId(r["id"].as_u64().unwrap());
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let ids = r["ids"].as_array().unwrap();
        assert_eq!(ids.len(), 1);
        let copy = ItemId(ids[0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let it = d.item(copy).unwrap();
        assert_eq!(it.overrides, Some(parent_id));
        assert_eq!(d.page_of_item(copy), Some(1));
        let (si, pi) = d.page_loc(1).unwrap();
        assert_eq!(d.spreads[si].pages[pi].overridden, vec![parent_id]);
        // Its own story: editing it doesn't touch the parent's text.
        let sid = it.text_frame().unwrap().story;
        assert_ne!(Some(sid), d.item(parent_id).and_then(|p| p.text_frame()).map(|t| t.story));
        // Overriding again is a no-op.
        assert_eq!(s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap()["ids"].as_array().unwrap().len(), 0);
        // Detach keeps the copy as an ordinary item; remove deletes overrides only.
        s.execute("layout.detachAll", &json!({"page": 1})).unwrap();
        assert_eq!(s.doc().unwrap().doc.item(copy).unwrap().overrides, None);
        s.execute("layout.overrideParentItems", &json!({"page": 2})).unwrap();
        let r = s.execute("layout.removeOverrides", &json!({"page": 2})).unwrap();
        assert_eq!(r["removed"], 1);
        let d = s.doc().unwrap().doc.clone();
        let (si, pi) = d.page_loc(2).unwrap();
        assert!(d.spreads[si].pages[pi].overridden.is_empty());
        d.check().unwrap();
    }

    /// An item that parent B overrode and deleted doesn't show on the pages using B, so overriding
    /// all of them doesn't bring back a copy of it (#1469).
    #[test]
    fn an_item_a_parent_removed_is_not_overridden_again() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72.0, 72.0, 200.0, 200.0], "content": "unassigned"}))
            .unwrap();
        let a_item = ItemId(r["id"].as_u64().unwrap());
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [1], "parent": "B"})).unwrap();
        // B overrides A's item and the override is deleted: B's page keeps it in its list.
        let st = s.doc_mut().unwrap();
        std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut st.doc).parents[1]).pages[0].overridden.push(a_item);
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        assert_eq!(r["ids"], json!([]), "nothing on the page to override");
    }

    /// The parent item is hidden on a page that overrides it and the override is exported as the
    /// page's own item, so its form field keeps its name.
    #[test]
    fn overriding_a_parent_form_field_keeps_its_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72.0, 72.0, 200.0, 120.0], "content": "unassigned"}))
            .unwrap();
        let parent = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [parent.0], "kind": "textField", "name": "Email"})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let name = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.as_str());
        assert_eq!(name(parent), Some("Email"));
        assert_eq!(name(copy), Some("Email"), "the override keeps the field name");
        d.check().unwrap();
    }

    /// Export of a parent form field used on two pages with one page overridden: PDF export writes
    /// no widget for the parent item, so only the override is a field. It keeps the name the user
    /// set, and editing it changes only that page's copy, not the parent item. When both pages
    /// override the field, each page is its own field: the first copy keeps the name and the
    /// second copy gets a fresh name (#4228).
    #[test]
    fn overriding_a_parent_form_field_exports_one_widget_with_its_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72.0, 72.0, 200.0, 120.0], "content": "unassigned"}))
            .unwrap();
        let parent = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [parent.0], "kind": "textField", "name": "Email", "value": "parent@example.com"})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let export = |s: &mut Session| {
            let r = s.execute("file.exportPdf", &json!({})).unwrap();
            String::from_utf8_lossy(&super::super::file::base64_decode(r["base64"].as_str().unwrap())).into_owned()
        };
        let pdf = export(&mut s);
        assert_eq!(pdf.matches("/Subtype/Widget").count(), 1, "only the override is a widget");
        assert!(pdf.contains("/T(Email)"), "the override keeps the field name");
        assert!(!pdf.contains("Email 2"), "the override is not renamed");

        // Editing the override changes only the override's field; the parent keeps its value.
        s.execute("form.set", &json!({"ids": [copy.0], "value": "override@example.com"})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let value = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.value.clone());
        assert_eq!(value(parent).as_deref(), Some("parent@example.com"));
        assert_eq!(value(copy).as_deref(), Some("override@example.com"));
        let pdf = export(&mut s);
        assert_eq!(pdf.matches("/Subtype/Widget").count(), 1, "the parent's field is still not a widget");
        assert!(pdf.contains("/V(override@example.com)"), "the exported field has the override's value");

        // Both pages overriding the field: the second copy gets a fresh name, so the two pages
        // are separate fields with their own values.
        let r = s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap();
        let other = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let field_name = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        assert_eq!(field_name(copy).as_deref(), Some("Email"));
        assert_eq!(field_name(other).as_deref(), Some("Email 2"), "the second override gets its own name");
        let pdf = export(&mut s);
        assert_eq!(pdf.matches("/Subtype/Widget").count(), 2, "each override is a widget");
        assert_eq!(pdf.matches("/T(Email)").count(), 1, "the first override keeps the field name");
        assert_eq!(pdf.matches("/T(Email 2)").count(), 1, "the second override has its own name");
        assert!(pdf.contains("/V(override@example.com)"), "the first override keeps its value");
        assert!(pdf.contains("/V(parent@example.com)"), "the second override keeps the parent value");
    }

    /// An override keeps the parent's name only when no unrelated field in the document holds it.
    #[test]
    fn overriding_a_parent_form_field_keeps_an_unrelated_field_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72.0, 72.0, 200.0, 120.0], "content": "unassigned"}))
            .unwrap();
        let parent = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [parent.0], "kind": "textField", "name": "Email", "value": "parent@example.com"})).unwrap();
        // An ordinary page field already uses the name `Email`.
        let r = s.execute("frame.create", &json!({"rect": [72.0, 300.0, 200.0, 420.0], "content": "unassigned"})).unwrap();
        let page_field = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [page_field.0], "kind": "textField", "name": "Email", "value": "page@example.com"})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let name = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        assert_eq!(name(page_field).as_deref(), Some("Email"), "the page field keeps its name");
        assert_eq!(name(copy).as_deref(), Some("Email 2"), "the override does not share the page field's name");
        let r = s.execute("file.exportPdf", &json!({})).unwrap();
        let pdf = String::from_utf8_lossy(&super::super::file::base64_decode(r["base64"].as_str().unwrap())).into_owned();
        assert_eq!(pdf.matches("/T(Email)").count(), 1);
        assert_eq!(pdf.matches("/T(Email 2)").count(), 1);
        assert!(pdf.contains("/V(page@example.com)"));
        assert!(pdf.contains("/V(parent@example.com)"));
    }

    /// Two parent items whose fields share a name on purpose stay linked when one override command
    /// overrides both; a separate override command still gets its own name (#4228).
    #[test]
    fn overriding_linked_parent_fields_keeps_their_shared_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        for rect in [[72.0, 72.0, 200.0, 120.0], [72.0, 160.0, 200.0, 208.0]] {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": rect, "content": "unassigned"})).unwrap();
            let parent = ItemId(r["id"].as_u64().unwrap());
            s.execute("form.set", &json!({"ids": [parent.0], "kind": "textField", "name": "Email"})).unwrap();
        }
        let field_name = |s: &Session, id: ItemId| s.doc().unwrap().doc.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let copies: Vec<ItemId> = r["ids"].as_array().unwrap().iter().map(|v| ItemId(v.as_u64().unwrap())).collect();
        assert_eq!(copies.len(), 2);
        assert_eq!(field_name(&s, copies[0]).as_deref(), Some("Email"));
        assert_eq!(field_name(&s, copies[1]).as_deref(), Some("Email"), "the linked pair keeps one name");

        // A separate override command on another page sees the first copies' name, so it renames.
        let r = s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap();
        let others: Vec<ItemId> = r["ids"].as_array().unwrap().iter().map(|v| ItemId(v.as_u64().unwrap())).collect();
        assert_eq!(others.len(), 2);
        assert_eq!(field_name(&s, others[0]).as_deref(), Some("Email 2"));
        assert_eq!(field_name(&s, others[1]).as_deref(), Some("Email 2"), "the second override keeps the pair linked");
    }

    /// A parent template that no document page shows is not exported, so its field name does not
    /// rename an override (#4228).
    #[test]
    fn overriding_does_not_use_an_unused_parent_template_name() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [72.0, 72.0, 200.0, 120.0], "content": "unassigned"}))
            .unwrap();
        let parent = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [parent.0], "kind": "textField", "name": "Email"})).unwrap();
        // B is based on no page and only holds a field named `Email`.
        let r = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 1}, "rect": [72.0, 72.0, 200.0, 120.0], "content": "unassigned"}))
            .unwrap();
        let unused = ItemId(r["id"].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [unused.0], "kind": "textField", "name": "Email"})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let name = s.doc().unwrap().doc.item(copy).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        assert_eq!(name.as_deref(), Some("Email"), "the unused parent's name does not force a rename");
    }

    /// A facing parent spread's unshown page does not reserve a field name on an override (#4228).
    #[test]
    fn overriding_ignores_fields_on_an_unshown_parent_page() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": true})).unwrap();
        let on_parent = |s: &mut Session, rect: [f64; 4]| {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": rect, "content": "unassigned"})).unwrap();
            let id = ItemId(r["id"].as_u64().unwrap());
            s.execute("form.set", &json!({"ids": [id.0], "kind": "textField", "name": "Email"})).unwrap();
            id
        };
        let shown = on_parent(&mut s, [72.0, 72.0, 200.0, 120.0]);
        let hidden = on_parent(&mut s, [684.0, 72.0, 812.0, 120.0]);
        // Page 2 (index 1) is a left page and the only page using parent A: it shows the parent's
        // left page only, so the parent's right-page field never shows.
        s.execute("layout.pages.applyParent", &json!({"pages": [0, 2], "parent": null})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1, "ids": [shown.0]})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let name = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        assert_eq!(name(hidden).as_deref(), Some("Email"));
        assert_eq!(name(copy).as_deref(), Some("Email"), "the unshown right-page field does not force a rename");
    }

    /// A parent item that a page override hides does not reserve a field name (#4228).
    #[test]
    fn overriding_ignores_fields_on_a_hidden_parent_item() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false})).unwrap();
        let on_parent = |s: &mut Session, rect: [f64; 4]| {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": rect, "content": "unassigned"})).unwrap();
            let id = ItemId(r["id"].as_u64().unwrap());
            s.execute("form.set", &json!({"ids": [id.0], "kind": "textField", "name": "Email"})).unwrap();
            id
        };
        let a = on_parent(&mut s, [72.0, 72.0, 200.0, 120.0]);
        let b = on_parent(&mut s, [72.0, 160.0, 200.0, 208.0]);
        // Page 1 overrides A; the user renames its copy, so no visible field uses `Email`.
        let r = s.execute("layout.overrideParentItems", &json!({"page": 0, "ids": [a.0]})).unwrap();
        let copy_a = ItemId(r["ids"][0].as_u64().unwrap());
        s.execute("form.set", &json!({"ids": [copy_a.0], "kind": "textField", "name": "Work"})).unwrap();
        // Overriding B now: the hidden parent A does not reserve `Email`.
        let r = s.execute("layout.overrideParentItems", &json!({"page": 0, "ids": [b.0]})).unwrap();
        let copy_b = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        let name = |id| d.item(id).and_then(|it| it.form_field.as_ref()).map(|f| f.name.clone());
        assert_eq!(name(copy_a).as_deref(), Some("Work"));
        assert_eq!(name(copy_b).as_deref(), Some("Email"), "the hidden parent field does not force a rename");
    }

    /// On a page whose parent B is based on A, A's items can be overridden too.
    #[test]
    fn override_items_from_a_base_parent() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
        let on = |s: &mut Session, index: usize, rect: [f64; 4]| {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": index}, "rect": rect, "content": "unassigned"})).unwrap();
            ItemId(r["id"].as_u64().unwrap())
        };
        let a_item = on(&mut s, 0, [72.0, 72.0, 200.0, 200.0]);
        let b_item = on(&mut s, 1, [300.0, 72.0, 400.0, 200.0]);
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [1], "parent": "B"})).unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1, "ids": [a_item.0]})).unwrap();
        let copy = ItemId(r["ids"][0].as_u64().unwrap());
        let d = s.doc().unwrap().doc.clone();
        assert_eq!(d.item(copy).unwrap().overrides, Some(a_item));
        assert_eq!(d.page_of_item(copy), Some(1));
        let b = d.item(copy).unwrap().bounds();
        assert!((b.x0 - 72.0).abs() < 1e-9 && (b.y0 - 72.0).abs() < 1e-9, "{b:?}");
        // Overriding the rest picks up B's item only.
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let rest: Vec<ItemId> = r["ids"].as_array().unwrap().iter().map(|v| ItemId(v.as_u64().unwrap())).collect();
        let d = s.doc().unwrap().doc.clone();
        assert_eq!(rest.iter().map(|i| d.item(*i).unwrap().overrides).collect::<Vec<_>>(), vec![Some(b_item)]);
        d.check().unwrap();
    }

    /// B based on A, and B's page overrides one of A's items (as an IDML parent page's
    /// OverrideList does): that item doesn't show on pages using B, so it isn't copied there.
    #[test]
    fn override_skips_base_items_the_parent_page_overrides() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
        let on = |s: &mut Session, index: usize, rect: [f64; 4]| {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": index}, "rect": rect, "content": "unassigned"})).unwrap();
            ItemId(r["id"].as_u64().unwrap())
        };
        let hidden = on(&mut s, 0, [72.0, 72.0, 200.0, 200.0]);
        let shown = on(&mut s, 0, [72.0, 300.0, 200.0, 400.0]);
        let b_item = on(&mut s, 1, [300.0, 72.0, 400.0, 200.0]);
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [1], "parent": "B"})).unwrap();
        s.edit(|d, _| {
            std::sync::Arc::make_mut(&mut d.parents[1]).pages[0].overridden.push(hidden);
            Ok(())
        })
        .unwrap();
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1, "ids": [hidden.0]})).unwrap();
        assert_eq!(r["ids"], json!([]));
        let r = s.execute("layout.overrideParentItems", &json!({"page": 1})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let copies: Vec<Option<ItemId>> =
            r["ids"].as_array().unwrap().iter().map(|v| d.item(ItemId(v.as_u64().unwrap())).unwrap().overrides).collect();
        assert_eq!(copies, vec![Some(shown), Some(b_item)]);
        d.check().unwrap();
    }

    /// Facing pages: 2-page B based on 2-page A. Each document page offers only the items on its
    /// side of A, and the copy lands where the item showed: page 1 (a single right page at x 0)
    /// shows A's right-page items 612 pt to the left.
    #[test]
    fn override_base_items_on_facing_pages_keeps_their_place() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": true})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [0, 1, 2], "parent": "B"})).unwrap();
        let on_a = |s: &mut Session, rect: [f64; 4]| {
            let r = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": rect, "content": "unassigned"})).unwrap();
            ItemId(r["id"].as_u64().unwrap())
        };
        let left = on_a(&mut s, [72.0, 72.0, 200.0, 200.0]);
        let right = on_a(&mut s, [684.0, 72.0, 812.0, 200.0]);
        let copy_of = |s: &mut Session, page: usize, id: ItemId| -> Option<ItemId> {
            let r = s.execute("layout.overrideParentItems", &json!({"page": page, "ids": [id.0]})).unwrap();
            r["ids"].as_array().unwrap().first().map(|v| ItemId(v.as_u64().unwrap()))
        };
        assert_eq!(copy_of(&mut s, 0, left), None, "A's left-page item does not show on a right page");
        let c = copy_of(&mut s, 0, right).unwrap();
        let x0 = |s: &Session, id: ItemId| s.doc().unwrap().doc.item(id).unwrap().bounds().x0;
        assert!((x0(&s, c) - 72.0).abs() < 1e-9, "{}", x0(&s, c));
        // Page 2 is the left page of the second spread, page 3 its right page at x 612.
        let c = copy_of(&mut s, 1, left).unwrap();
        assert!((x0(&s, c) - 72.0).abs() < 1e-9, "{}", x0(&s, c));
        assert_eq!(s.doc().unwrap().doc.page_of_item(c), Some(1));
        let c = copy_of(&mut s, 2, right).unwrap();
        assert!((x0(&s, c) - 684.0).abs() < 1e-9, "{}", x0(&s, c));
        assert_eq!(s.doc().unwrap().doc.page_of_item(c), Some(2));
        s.doc().unwrap().doc.check().unwrap();
    }
}
