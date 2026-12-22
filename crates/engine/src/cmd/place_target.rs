//! Which frame a placed file goes into. One rule for every kind of file File › Place takes: pictures, video and sound,
//! text and spreadsheets.

use designcraft_doc::{Content, Document, Item, ItemId};
use serde_json::{Value, json};

use super::bad;
use crate::{Result, Session};

/// Why the selection didn't take a picture that was to go into it.
const SELECT_ONE_FRAME: &str = "select one frame to replace its picture";
/// The same for text.
const SELECT_ONE_TEXT_FRAME: &str = "select one text frame or empty frame to place the text into it";

/// The parameters of `file.place` that name a place for a new object.
const PLACE: [&str; 7] = ["x", "y", "spread", "page", "rect", "width", "height"];

/// The first parameter of `file.place {p}` that names a place, if any does: then neither the selection nor the insertion
/// point says where the file goes.
pub(crate) fn named_place(p: &Value) -> Option<&'static str> {
    PLACE.into_iter().find(|key| p.get(*key).is_some_and(|v| !v.is_null()))
}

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

    /// What a frame named outright would lose to this kind of file: contents of the other kind.
    fn other_contents(self, d: &Document, it: &Item) -> Option<&'static str> {
        match (self, &it.content) {
            (Holds::Picture, Content::Text(t)) if d.story(t.story).is_some_and(|story| !story.text.is_empty()) => {
                Some("the frame holds text; place the picture into a graphic frame or an empty one")
            }
            (Holds::Text, content) if !matches!(content, Content::Unassigned | Content::Text(_)) => {
                Some("the frame holds a picture or other objects; place the text into a text frame or an empty one")
            }
            _ => None,
        }
    }

    fn passed_over(self) -> &'static str {
        match self {
            Holds::Picture => SELECT_ONE_FRAME,
            Holds::Text => SELECT_ONE_TEXT_FRAME,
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

/// Refuses a `frame` named for a file that it can't take: a locked one, or one that would lose text to a picture or a
/// picture to text.
pub(crate) fn check_named(d: &Document, frame: Option<ItemId>, holds: Holds, command: &str) -> Result<()> {
    refuse_locked(d, frame, command)?;
    match frame.and_then(|id| holds.other_contents(d, d.item(id)?)) {
        Some(why) => Err(bad(command, why)),
        None => Ok(()),
    }
}

/// Where the file of `file.place {p}` goes: the `frame` named; else, with `replace` and no place named ([`named_place`]), the
/// one object selected when that can hold it and isn't locked.
pub(crate) fn target(s: &Session, p: &Value, replace: bool, holds: Holds) -> Result<Target> {
    const ID: &str = "file.place";
    let st = s.doc()?;
    if let Some(id) = super::id_param(p, "frame") {
        check_named(&st.doc, Some(id), holds, ID)?;
        return Ok(Target { frame: Some(id), note: None });
    }
    // A file joining the place cursor's queue goes after the ones already there, whatever is selected.
    let queued = ["loadCursor", "append"].iter().all(|key| super::bool_or(p, key, false));
    if !replace || queued || named_place(p).is_some() {
        return Ok(Target { frame: None, note: None });
    }
    let frame = match st.selection.items.as_slice() {
        [id] if st.doc.item(*id).is_some_and(|it| holds.fits(it)) && !super::anchored::frames_locked(&st.doc, &s.cache, &[*id]) => Some(*id),
        _ => None,
    };
    let passed_over = frame.is_none() && !st.selection.items.is_empty();
    Ok(Target { frame, note: passed_over.then(|| holds.passed_over()) })
}
