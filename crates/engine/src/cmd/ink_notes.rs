//! What to know about inks before a document is printed or exported: objects whose transparency lies over spot colours,
//! around which a white box can print, and objects in `[Paper]`. All of it is worked out from the document each time;
//! nothing is stored.

use designcraft_compose::Cache;
use designcraft_doc::{Document, ItemId, OutputKind};
use designcraft_pdf::{OutputGuidance, PdfOptions, inks::ink_list};
use serde_json::{Value, json};

use super::{CommandSpec, cmd, export, has_doc};
use crate::{EngineError, Result, Session};

/// The most objects `ink.spotTransparency` lists.
const LISTED: usize = 200;
/// How many objects the warning of a command names.
const NAMED: usize = 5;

/// Said of a job that prints objects in `[Paper]`.
pub const PAPER_NOTE: &str = "The Paper swatch prints as unprinted paper, not as white ink.";

/// How [`simulate_note`] names the spot inks.
pub const SIMULATE_NOTE: &str = "Spot colors ({spots}) print as process colors. Do not use this for separations or final production.";
/// The inks of [`SIMULATE_NOTE`] when there are more than it names.
pub const SIMULATE_NOTE_MORE: &str = "{names} and {count} more";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "ink.spotTransparency",
        "Transparency Over Spot Colors",
        [],
        None,
        "{} → {objects: [{item, page (1-based position), spots: [names], effects: [opacity|blend|dropShadow|innerShadow|outerGlow|innerGlow|bevel|satin|feather|directionalFeather|gradientFeather]}], count} — the objects on the pages whose opacity, blend mode or effects apply to a spot color, where a white box can show around them in print: at most 200 are listed and `count` is all of them. Left out: spot colors that print as process colors, varnishes, a fill, stroke or gap that overprints, and objects that don't print",
        has_doc,
        spot_transparency
    )]
}

fn spot_transparency(s: &mut Session, _: &Value) -> Result<Value> {
    let found = guidance(&s.doc()?.doc, &s.cache, &PdfOptions::default())?.spot_objects;
    let objects: Vec<Value> = found
        .iter()
        .take(LISTED)
        .map(|o| json!({"item": o.item, "page": o.page.saturating_add(1), "spots": o.spots, "effects": o.effects}))
        .collect();
    Ok(json!({"objects": objects, "count": found.len()}))
}

/// What there is to say of the pages of `doc` that `opts` exports. `doc` has the job's ink settings.
pub(crate) fn guidance(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<OutputGuidance> {
    designcraft_pdf::output_guidance(doc, cache, opts).map_err(|e| EngineError::Other(e.to_string()))
}

/// The warning a command gives of the objects `found`, with the first of them.
pub(crate) fn spot_warning(found: &OutputGuidance) -> Option<String> {
    let ids: Vec<ItemId> = found.spot_objects.iter().map(|o| o.item).collect();
    let (count, named) = (ids.len(), ids.iter().take(NAMED).map(|id| id.0.to_string()).collect::<Vec<_>>().join(", "));
    match count {
        0 => None,
        1 => Some(format!("1 object combines transparency with spot colors (white box risk): item {named}")),
        2..=NAMED => Some(format!("{count} objects combine transparency with spot colors (white box risk): items {named}")),
        _ => Some(format!("{count} objects combine transparency with spot colors (white box risk): items {named}, …")),
    }
}

/// What a dialog says of a job before it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InkNotes {
    /// How many objects combine transparency with spot colours.
    pub spot_objects: usize,
    /// Whether an object is in `[Paper]`.
    pub paper: bool,
}

impl From<&OutputGuidance> for InkNotes {
    fn from(found: &OutputGuidance) -> Self {
        Self { spot_objects: found.spot_objects.len(), paper: found.paper }
    }
}

/// [`InkNotes`] of `file.exportPdf` with `p`, refused where the command refuses.
pub fn export_ink_notes(s: &Session, p: &Value) -> Result<InkNotes> {
    let p = export::effective_params(s, "file.exportPdf", OutputKind::PdfExport, p)?;
    Ok(InkNotes::from(&export::export_guidance(&s.doc()?.doc, &s.cache, &p)?))
}

/// What Simulate Overprint does to the spot inks of `doc`, which stop being spots; `None` when it has none with a plate
/// of its own. `tr` translates [`SIMULATE_NOTE`] and [`SIMULATE_NOTE_MORE`].
pub fn simulate_note(doc: &Document, tr: impl Fn(&str) -> String) -> Option<String> {
    let spots: Vec<String> = ink_list(doc)
        .into_iter()
        .filter(|ink| !matches!(ink.kind, designcraft_pdf::inks::InkKind::Process(_)) && ink.plate.as_ref() == Some(&ink.name))
        .map(|ink| ink.name)
        .collect();
    let (named, more) = spots.split_at(spots.len().min(NAMED));
    let names = match (named, more.len()) {
        ([], _) => return None,
        (_, 0) => named.join(", "),
        (_, count) => tr(SIMULATE_NOTE_MORE).replace("{count}", &count.to_string()).replace("{names}", &named.join(", ")),
    };
    Some(tr(SIMULATE_NOTE).replace("{spots}", &names))
}
