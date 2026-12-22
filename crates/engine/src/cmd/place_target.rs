//! Which frame a placed file goes into. One rule for every kind of file File › Place takes: pictures, video and sound,
//! text and spreadsheets.

use designcraft_doc::{Content, Document, Item, ItemId};
use serde_json::{Value, json};

use super::bad;
use crate::{Result, Session};

/// Why the selection didn't take a picture that was to go into it.
const SELECT_ONE_FRAME: &str = "select one frame to replace its picture";

/// What a frame has to be able to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    /// A picture, video or sound.
    Picture,
    Text,
}

impl Holds {
    fn fits(self, it: &Item) -> bool {
        match self {
            Holds::Picture => it.path.encloses_area() && it.takes_graphic(),
            Holds::Text => matches!(it.content, Content::Unassigned | Content::Text(_)),
        }
    }
}

/// The frame a file goes into (`None`: a new frame, or the place cursor) and why the selection didn't take it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub frame: Option<ItemId>,
    pub note: Option<&'static str>,
}

impl Target {
    /// `r`, the result of the place, with what became of the selection.
    pub(crate) fn outcome(&self, mut r: Value) -> Value {
        r["replaced"] = json!(self.frame.is_some());
        if let Some(note) = self.note {
            r["note"] = json!(note);
        }
        r
    }
}

/// Refuses to place into `frame` while it, a group around it or its layer is locked.
pub(crate) fn refuse_locked(d: &Document, frame: Option<ItemId>, command: &str) -> Result<()> {
    if frame.is_some_and(|id| d.is_locked(id)) {
        return Err(bad(command, "the frame is locked"));
    }
    Ok(())
}

/// Where the file of `file.place {p}` goes: the `frame` named; else, with `replace` and no place given for it, the one
/// object selected when that can hold it and isn't locked.
pub(crate) fn target(s: &Session, p: &Value, replace: bool, holds: Holds) -> Result<Target> {
    const ID: &str = "file.place";
    let st = s.doc()?;
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if let Some(id) = super::id_param(p, "frame") {
        refuse_locked(&st.doc, Some(id), ID)?;
        return Ok(Target { frame: Some(id), note: None });
    }
    // A file joining the place cursor's queue goes after the ones already there, whatever is selected.
    let queued = ["loadCursor", "append"].iter().all(|key| super::bool_or(p, key, false));
    if !replace || queued || ["x", "y", "spread", "width"].into_iter().any(given) {
        return Ok(Target { frame: None, note: None });
    }
    let frame = match st.selection.items.as_slice() {
        [id] if st.doc.item(*id).is_some_and(|it| holds.fits(it)) && !super::anchored::frames_locked(&st.doc, &s.cache, &[*id]) => Some(*id),
        _ => None,
    };
    let passed_over = frame.is_none() && holds == Holds::Picture && !st.selection.items.is_empty();
    Ok(Target { frame, note: passed_over.then_some(SELECT_ONE_FRAME) })
}
