//! The `library.*` commands. Only placing is an edit of the document: a change of a library is in its file at once and
//! can't be undone.

use super::super::{CommandSpec, always, cmd, has_doc, has_selection};
use super::store::has_library;
use super::{edit, files, place, query};

pub(in crate::cmd) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "library.new",
            "New Library",
            ["File", "New"],
            None,
            "{path?} — an empty Object Library, opened in front of the others. With `path` its file is written at once, in place of one that is there, and again at every change; without it the library is in memory (see library.save) → {library, id, path, items, readOnly}. `library` is the number by which the other commands name it; without one they act on the library in front",
            always,
            files::new
        ),
        cmd!(
            noundo "library.open",
            "Open Library",
            [],
            None,
            "{path} or {json, name?} — a library file (.dclib), or the text of one and what its file is called, in front of the others. The file of an open library brings that one to the front, with what the file holds now → {library, id, path, items, readOnly, alreadyOpen?, reloaded?, converted?: the file is of the first version and is written anew at the first change, warnings?}",
            always,
            files::open
        ),
        cmd!(
            noundo "library.activate",
            "Show Library",
            [],
            None,
            "{library} — brings an open library to the front",
            has_library,
            files::activate
        ),
        cmd!(
            noundo "library.save",
            "Save Library",
            [],
            None,
            "{library?, path?} — for a library in memory: gives it the file `path`, or, without one, answers its text and counts it as saved. A library with a file is saved already → {path | json}",
            has_library,
            files::save
        ),
        cmd!(
            noundo "library.close",
            "Close Library",
            [],
            None,
            "{library?} — its file stays. A library in memory is gone with what is in it; nothing asks first",
            has_library,
            files::close
        ),
        cmd!(
            query "library.libraries",
            "Open Libraries",
            [],
            None,
            "{} → [{library, name, path, id, items, readOnly, unsaved, active, revision: goes up with every change}]",
            always,
            query::libraries
        ),
        cmd!(
            query "library.list",
            "Library Items",
            [],
            None,
            "{library?, sort?: custom|name|newest|oldest|type, filter?: {mode?: all|any, rows: [{category: name|description|type|created, include?: false for the items that don't match, value: text, a type, YYYY-MM-DD or YYYY-MM-DD to YYYY-MM-DD}], utcOffset?: minutes the dates are ahead of UTC} | [several of them: each searches what the one before it left], thumbs?: bool} → [{index, id, name, description, type, created, modified: ms since 1970 or null, objects, xml, bytes, problem?: why its objects can't be read, thumb?: PNG in base64}]. `index` is the place in the library whatever the order",
            has_library,
            query::list
        ),
        cmd!(
            query "library.thumbnail",
            "Library Item Thumbnail",
            [],
            None,
            "{library?, item | index} → {png: base64, at most 256 pixels wide and high, or null}: drawn now when the item has none",
            has_library,
            query::thumbnail
        ),
        cmd!(
            query "library.bounds",
            "Library Item Bounds",
            [],
            None,
            "{library?, item | index | items: [item id]} → {x, y, width, height}: what the items cover together, in points on the spread they were added from",
            has_library,
            query::bounds
        ),
        cmd!(
            query "library.json",
            "Library Contents",
            [],
            None,
            "{library?} → {json}: the text of the library's file",
            has_library,
            files::text
        ),
        cmd!(
            noundo "library.add",
            "Add Item",
            [],
            None,
            "{library?, name?, description?, type?: geometry|image|text|grouped|page|mixed (default: what the objects are)} — the selected objects as one item at the end → {library, index, id, warnings?: content that lost its link}",
            has_selection,
            edit::add
        ),
        cmd!(
            query "library.defaults",
            "Library Item Defaults",
            [],
            None,
            "{} → {name, type, objects}: the name and type library.add gives the selected objects unless the call has others",
            has_selection,
            edit::defaults
        ),
        cmd!(
            noundo "library.addPage",
            "Add Items on Page",
            [],
            None,
            "{library?, page?: its name or its number from 0 (default: the selected page, else that of the selected object, else the first), separate?: bool} — the objects whose centre is on the page, without hidden ones and those of its parent page, as one item, or with `separate` as one item each → {library, ids, count, note?, warnings?: content that lost its link}",
            has_doc,
            edit::add_page
        ),
        cmd!(
            noundo "library.addFile",
            "Add Snippet File",
            [],
            None,
            "{library?, path} or {library?, base64, name} — the objects of a snippet file (.idms or .designcraft) as one item named as the file → {library, index, id, warnings?}",
            has_library,
            edit::add_file
        ),
        cmd!(
            noundo "library.setInfo",
            "Library Item Information",
            [],
            None,
            "{library?, item | index, name?, description?, type?: geometry|image|text|grouped|page|mixed} — changes only what is given. An update keeps a type chosen here → {changed}",
            has_library,
            edit::change_info
        ),
        cmd!(
            noundo "library.update",
            "Update Library Item",
            [],
            None,
            "{library?, item | index} — the selected objects take the place of the item's. Its name, description, date of creation and chosen type stay → {library, index, id, warnings?: content that lost its link}",
            has_library,
            edit::update
        ),
        cmd!(
            noundo "library.copy",
            "Copy to Library",
            [],
            None,
            "{from?: library, to: library, item | index | items: [item id], move?: bool} — adds copies of the items at the end of `to`; with `move` they leave `from` once `to` is saved → {library, copied: [item id], moved}",
            has_library,
            edit::copy
        ),
        cmd!(
            noundo "library.remove",
            "Delete Item",
            [],
            None,
            "{library?, item | index | items: [item id]} — all of them or, when one isn't there, none. It can't be undone, and nothing asks first → {removed}",
            has_library,
            edit::remove
        ),
        cmd!(
            noundo "library.exportItem",
            "Export Item as Snippet",
            [],
            None,
            "{library?, item | index, path?, format?: idms|designcraft (default: by the extension of `path`, else idms)} — an item as a snippet file, or without `path` as `base64` → {bytes, items, warnings, path | base64}",
            has_library,
            place::export
        ),
        cmd!(
            "library.place",
            "Place Item",
            [],
            None,
            "{library?, item | index | items: [item id], spread?, x?, y?, parent?: structure element id (0: the root), childIndex?: position among its children (default: the end)} — at their original positions unless x and y (the top left of them all) are given, in one step. With `parent` the objects with an XML tag become its children, and an item without one is refused → {ids, items: how many objects, pasteboard?: how many of them are on no page, conflicts?, missingFonts?, droppedActions?, warnings?}",
            has_doc,
            place::place
        ),
    ]
}
