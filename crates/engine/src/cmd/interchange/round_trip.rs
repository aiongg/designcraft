//! `file.idmlRoundTrip`: the active document through IDML and back, as a new document. Writing
//! only what IDML describes and reading it again leaves out what was damaged in the original.

use designcraft_doc::Document;
use serde_json::{Value, json};

use super::super::file::{idml_losses_json, idml_losses_text};
use super::{EngineError, Result, Session, check_json, import_within, write_idml};
use crate::DocState;

pub(super) fn idml_round_trip(s: &mut Session, p: &Value) -> Result<Value> {
    let flag = |key: &str, default: bool| p.get(key).and_then(Value::as_bool).unwrap_or(default);
    let st = s.doc()?;
    // As Export IDML: the unfilled template, not the record a data-merge preview shows.
    let original = st.preview_stash.as_ref().unwrap_or(&st.doc).clone();
    let fonts = st.fonts.clone();
    let lost = designcraft_idml::unwritten(&original);
    if !flag("allowLoss", false) && !lost.is_empty() {
        return Err(super::super::bad("file.idmlRoundTrip", format!("{}; pass allowLoss to go on anyway", idml_losses_text(&lost))));
    }

    let written = write_idml(&original, &designcraft_idml::ExportOptions::default(), true)?;
    let mut warnings = written.warnings_beside_losses();
    let bytes = written.bytes;
    let checked = designcraft_idml::check(&bytes);
    let read =
        import_within(&bytes, None, &std::collections::HashMap::new(), designcraft_doc::asset_data::MAX_LINKED_BYTES, true, original.font_scope)
            .map_err(|e| EngineError::Other(format!("the document was written, but its IDML can't be read again: {e}")))?;
    warnings.extend(read.warnings);
    let mut copy = read.document;
    copy.title = format!("{} (repaired)", original.title);
    // Both show the same fonts, which stay loaded while either is open.
    copy.font_scope = original.font_scope;

    let differences = if flag("compare", true) { designcraft_idml::round_trip_diff(&original, &copy) } else { Vec::new() };
    let mut out = check_json(&checked);
    out["differences"] = differences.iter().map(|d| json!({"path": d.path, "property": d.property, "before": d.before, "after": d.after})).collect();
    out["compared"] = json!(if flag("compare", true) { designcraft_idml::COMPARED } else { &[] });
    out["losses"] = idml_losses_json(&lost);
    out["warnings"] = json!(warnings);
    if flag("openCopy", true) {
        let mut st = DocState::new(copy, None);
        st.fonts = fonts;
        // Never saved: closing it asks.
        st.saved_doc = std::sync::Arc::new(Document::clone(&st.doc));
        super::super::native_links::prepare(&mut st, read.pending);
        out["index"] = json!(s.add_document(st));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"title": "Report", "pages": 2})).unwrap();
        s.execute("frame.create", &json!({"rect": [40, 40, 300, 200], "content": "text", "text": "One\nTwo"})).unwrap();
        s
    }

    /// The copy opens unsaved beside an untouched original, and equals it.
    #[test]
    fn a_round_trip_opens_an_equal_unsaved_copy() {
        let mut s = document();
        let before = s.doc().unwrap().doc.clone();
        let open = s.documents().len();
        let r = s.execute("file.idmlRoundTrip", &json!({})).unwrap();
        assert_eq!((&r["differences"], &r["problems"]), (&json!([]), &json!([])));
        assert_eq!(s.documents().len(), open + 1);
        let copy = s.doc().unwrap();
        assert!(copy.doc.title.starts_with("Report") && copy.doc.title != "Report");
        assert!(copy.is_dirty() && copy.path.is_none());
        assert!(s.documents().iter().any(|d| std::sync::Arc::ptr_eq(&d.doc, &before)), "the original is as it was");
    }

    /// An export says which version it wrote, and a version there is none of is refused by naming those there are.
    #[test]
    fn an_export_for_an_older_version_says_which_it_wrote() {
        let mut s = document();
        let r = s.execute("file.exportIdml", &json!({"compatibility": "8.0", "validate": true})).unwrap();
        assert_eq!((&r["targetVersion"], &r["problems"]), (&json!("8.0"), &json!([])));
        let current = s.execute("file.exportIdml", &json!({"compatibility": "current"})).unwrap();
        assert_eq!(current["base64"], s.execute("file.exportIdml", &json!({})).unwrap()["base64"]);
        for wrong in [json!("7"), json!(8.0)] {
            let e = s.execute("file.exportIdml", &json!({"compatibility": wrong})).unwrap_err().to_string();
            assert!(e.contains("6.0") && e.contains("current"), "{e}");
        }
    }

    /// Packaging doesn't ask, as the package has the document too: its report names what the IDML copy lacks.
    #[test]
    fn a_package_names_what_its_idml_copy_lacks() {
        let mut s = document();
        let dir = tempfile::tempdir().unwrap();
        let report = |s: &mut Session, to: &str| {
            let r = s.execute("file.package", &json!({"dir": dir.path().join(to)})).unwrap();
            r["report"].as_str().unwrap().to_string()
        };
        assert!(!report(&mut s, "whole").contains("IDML copy lacks"));
        s.execute("bookmark.add", &json!({"name": "One", "page": 0})).unwrap();
        s.execute("hyphenation.addException", &json!({"word": "Re~port"})).unwrap();
        let less = report(&mut s, "less");
        assert!(less.contains("1 bookmark") && less.matches("1 hyphenation exception").count() == 1, "each loss once: {less}");
    }

    /// A document IDML can't hold is refused and nothing opens; allowed, the loss is listed. A
    /// comparison without a copy opens nothing either.
    #[test]
    fn a_round_trip_that_loses_content_is_refused_unless_allowed() {
        let mut s = document();
        s.execute("hyphenation.addException", &json!({"word": "Re~port"})).unwrap();
        let open = s.documents().len();
        let e = s.execute("file.idmlRoundTrip", &json!({})).unwrap_err().to_string();
        assert!(e.contains("1 hyphenation exception") && e.contains("allowLoss"), "{e}");
        let r = s.execute("file.idmlRoundTrip", &json!({"allowLoss": true, "openCopy": false})).unwrap();
        assert_eq!(r["losses"]["hyphenationExceptions"], 1);
        assert_eq!(r["differences"], json!([]), "a loss is no difference");
        assert!(!r["warnings"].to_string().contains("hyphenation exception"), "said once: {r}");
        assert_eq!(s.documents().len(), open);
    }
}
