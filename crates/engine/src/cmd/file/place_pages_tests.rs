//! Every page of the loaded PDF placed at one point.

use designcraft_doc::{Content, ItemId};
use designcraft_geom::Rect;
use serde_json::json;

use super::base64_encode;
use super::place_replace_tests::{png, session};
use crate::STEP_PLACE;

/// A PDF with an empty page of each of `sizes`.
pub(super) fn pdf(sizes: &[(u32, u32)]) -> Vec<u8> {
    pdf_of(&sizes.iter().map(|(w, h)| (format!("/MediaBox [0 0 {w} {h}]"), "")).collect::<Vec<_>>())
}

/// A PDF with a page for each of `pages`: its boxes, and what it draws.
pub(super) fn pdf_of(pages: &[(String, &str)]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects =
        vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len())];
    for (i, (boxes, content)) in pages.iter().enumerate() {
        objects.push(format!("<< /Type /Page /Parent 2 0 R {boxes} /Resources << >> /Contents {} 0 R >>", 4 + 2 * i));
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = "%PDF-1.4\n".to_string();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

/// One frame per page at one point, each as large as its page and in the pages' order from the back, in one step; the
/// next file is then loaded. A file of one page is refused and stays loaded.
#[test]
fn all_pages_place_overlapped_in_one_step() {
    let mut s = session();
    let sizes = [(612, 792), (400, 400), (300, 500)];
    let files = json!([{"base64": base64_encode(&pdf(&sizes)), "name": "three.pdf"}, {"base64": png(20, 10), "name": "a.png"}]);
    s.execute("place.load", &json!({"files": files})).unwrap();
    let r = s.execute("place.drop", &json!({"allPages": true, "x": 100, "y": 90})).unwrap();
    let ids: Vec<ItemId> = r["ids"].as_array().unwrap().iter().map(|id| ItemId(id.as_u64().unwrap())).collect();
    let st = s.doc().unwrap();
    assert_eq!(st.selection.items, ids);
    assert_eq!(st.doc.spreads[0].items.iter().map(|it| it.id).collect::<Vec<_>>(), ids, "the first page is at the back");
    for (page, (id, (w, h))) in ids.iter().zip(sizes).enumerate() {
        let it = st.doc.item(*id).unwrap();
        assert_eq!(it.bounds(), Rect::new(100.0, 90.0, 100.0 + f64::from(w), 90.0 + f64::from(h)), "page {page}");
        let Content::Graphic(g) = &it.content else { panic!("a graphic") };
        assert_eq!(st.doc.assets[&g.asset].page as usize, page);
    }

    let before = s.doc().unwrap().doc.clone();
    assert!(s.execute("place.drop", &json!({"allPages": true, "x": 0, "y": 0})).unwrap_err().to_string().contains("one page"));
    assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc) && s.loaded.is_some());
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_PLACE);
    assert!(s.doc().unwrap().doc.spreads[0].items.iter().next().is_none());
}

/// A page chosen for the cursor is the only one on offer; without a choice the file loads once, with all its pages.
#[test]
fn a_chosen_page_loads_alone() {
    let mut s = session();
    let b64 = base64_encode(&pdf(&[(200, 200), (300, 100)]));
    let load = |s: &mut crate::Session, page: serde_json::Value| {
        s.execute("file.place", &json!({"base64": b64, "name": "two.pdf", "loadCursor": true, "pdfPage": page})).unwrap();
        s.loaded.as_ref().unwrap().as_graphic().unwrap()
    };
    let chosen = load(&mut s, json!(2));
    assert_eq!((chosen.page, chosen.pages, chosen.size), (1, 1, (300.0, 100.0)));
    assert!(s.execute("place.drop", &json!({"allPages": true, "x": 0, "y": 0})).is_err());
    let whole = load(&mut s, serde_json::Value::Null);
    assert_eq!((whole.page, whole.pages), (0, 2));
}
