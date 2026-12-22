//! `doc.setCompositionRevision`: which composition rules lay out a document's text
//! ([`designcraft_doc::Document::composition_revision`]). Document Setup's OK takes the same
//! change as part of `layout.documentSetup`, through [`requested_revision`].

use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc};
use crate::{Result, Session};

const SET: &str = "doc.setCompositionRevision";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        on_document_change(unchanged) "doc.setCompositionRevision",
        "Set Composition Revision",
        [],
        None,
        "{revision: 1|2 (which composition rules lay out the document's text; 1: what the current release draws, 2: a new document's), allowDowngrade?: bool (lets 1 replace a higher revision, for testing)} — the same revision changes nothing; a document stored above 2, by a later version, refuses 2 → {revision, previous}",
        has_doc,
        set_revision
    )]
}

/// The revision command `cmd` leaves a document of revision `current` at when `revision` is asked
/// for, or why it is refused. The revision it has is never refused, one of a later version included.
pub(crate) fn requested_revision(cmd: &str, current: u32, revision: Option<&Value>, allow_downgrade: bool) -> Result<u32> {
    match revision.and_then(Value::as_u64) {
        Some(n) if n == u64::from(current) => Ok(current),
        Some(1) if current > 1 && !allow_downgrade => Err(bad(cmd, "revision 1 needs allowDowngrade")),
        Some(1) => Ok(1),
        Some(2) if current > 2 => Err(bad(cmd, "document is already at a newer revision")),
        Some(2) => Ok(2),
        _ => Err(bad(cmd, "revision must be 1 or 2")),
    }
}

/// The document's revision and the one `p` asks for.
fn plan(s: &Session, p: &Value) -> Result<(u32, u32)> {
    let previous = s.doc()?.doc.composition_revision();
    let allow_downgrade = p.get("allowDowngrade").and_then(Value::as_bool).unwrap_or(false);
    Ok((previous, requested_revision(SET, previous, p.get("revision"), allow_downgrade)?))
}

fn outcome(previous: u32, revision: u32) -> Value {
    json!({"revision": revision, "previous": previous})
}

fn unchanged(s: &Session, p: &Value) -> Option<Value> {
    let (previous, revision) = plan(s, p).ok()?;
    (previous == revision).then(|| outcome(previous, revision))
}

fn set_revision(s: &mut Session, p: &Value) -> Result<Value> {
    let (previous, revision) = plan(s, p)?;
    if previous != revision {
        s.edit(|d, _| {
            d.settings.composition_revision = revision;
            Ok(())
        })?;
    }
    Ok(outcome(previous, revision))
}

#[cfg(test)]
mod tests {
    use designcraft_doc::CURRENT_COMPOSITION_REVISION;
    use serde_json::{Value, json};

    use crate::Session;

    /// A session with a document of `revision`, as opened from a file.
    fn at(revision: u32) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.edit(|d, _| {
            d.settings.composition_revision = revision;
            Ok(())
        })
        .unwrap();
        s
    }

    /// The document's revision, as Document Setup's query reports it, and its undo steps.
    fn state(s: &mut Session) -> (Value, usize) {
        let setup = s.execute("layout.documentSetup", &json!({})).unwrap();
        (setup["compositionRevision"].clone(), s.doc().unwrap().history.undo.len())
    }

    #[test]
    fn opting_in_is_one_undo_step_and_the_same_revision_is_none() {
        let mut s = at(1);
        let (_, steps) = state(&mut s);
        s.execute("doc.setCompositionRevision", &json!({"revision": 1})).unwrap();
        assert_eq!(state(&mut s), (json!(1), steps), "already there");
        let r = s.execute("doc.setCompositionRevision", &json!({"revision": 2})).unwrap();
        assert_eq!(r, json!({"revision": 2, "previous": 1}));
        assert_eq!(state(&mut s), (json!(2), steps + 1));
        s.execute("doc.setCompositionRevision", &json!({"revision": 2})).unwrap();
        assert_eq!(state(&mut s), (json!(2), steps + 1), "already there");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(state(&mut s), (json!(1), steps));
        // Document Setup's OK: the revision and the rest of the setup are one step.
        s.execute("layout.documentSetup", &json!({"compositionRevision": 2, "bleed": 9})).unwrap();
        assert_eq!(state(&mut s), (json!(2), steps + 1));
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(state(&mut s), (json!(1), steps));
        assert_eq!(s.doc().unwrap().doc.settings.bleed, [0.0; 4]);
    }

    #[test]
    fn refused_revisions_name_the_reason_and_change_nothing() {
        for (stored, params, reason) in [
            (1, json!({}), "revision must be 1 or 2"),
            (1, json!({"revision": 0}), "revision must be 1 or 2"),
            (1, json!({"revision": "2"}), "revision must be 1 or 2"),
            (9, json!({"revision": 3}), "revision must be 1 or 2"),
            (2, json!({"revision": 1}), "revision 1 needs allowDowngrade"),
            (2, json!({"revision": 1, "allowDowngrade": false}), "revision 1 needs allowDowngrade"),
            (9, json!({"revision": 2}), "document is already at a newer revision"),
            (9, json!({"revision": 2, "allowDowngrade": true}), "document is already at a newer revision"),
        ] {
            let mut s = at(stored);
            let before = state(&mut s);
            let e = s.execute("doc.setCompositionRevision", &params).unwrap_err().to_string();
            assert!(e.contains(reason), "{stored} {params}: {e}");
            assert_eq!(state(&mut s), before, "{stored} {params}");
        }
        let mut s = at(9);
        let before = state(&mut s);
        assert!(s.execute("layout.documentSetup", &json!({"compositionRevision": 2, "bleed": 9})).is_err());
        assert_eq!(state(&mut s), before);
        assert_eq!(s.doc().unwrap().doc.settings.bleed, [0.0; 4], "the rest of the setup neither");
        // The setup as Document Setup answers it can be sent back.
        s.execute("layout.documentSetup", &json!({"compositionRevision": before.0, "bleed": 9})).unwrap();
        assert_eq!((state(&mut s).0, s.doc().unwrap().doc.settings.bleed), (json!(9), [9.0; 4]));
        s.execute("doc.setCompositionRevision", &json!({"revision": 1, "allowDowngrade": true})).unwrap();
        assert_eq!(state(&mut s).0, 1);
    }

    /// IDML has no place for the revision: a package opens as a new document does, whatever the
    /// document it was exported from had.
    #[test]
    fn new_documents_and_opened_idml_start_at_the_current_revision() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        assert_eq!(state(&mut s).0, CURRENT_COMPOSITION_REVISION);
        let old = at(1);
        let back = designcraft_idml::import_idml(&designcraft_idml::export_idml(&old.doc().unwrap().doc)).unwrap();
        assert_eq!(back.composition_revision(), CURRENT_COMPOSITION_REVISION);
    }
}
