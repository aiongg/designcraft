//! `prepress.convertRgbToCmyk`: the document's RGB colours become CMYK before it is separated.

use std::collections::BTreeSet;

use designcraft_color::cms::{self, Intent};
use designcraft_images::colour::PlacedSpace;
use serde_json::{Value, json};

use crate::cmd::{CommandSpec, bad, cmd, has_doc};
use crate::colormgmt::{RgbToCmyk, convert_rgb_to_cmyk};
use crate::{Result, Session};

const ID: &str = "prepress.convertRgbToCmyk";

pub(super) fn spec() -> CommandSpec {
    cmd!(
        "prepress.convertRgbToCmyk",
        "Convert RGB to CMYK",
        [],
        None,
        "{scope?: swatches|all (default swatches; all: the unnamed colours of objects, text and gradient stops too), intent?: perceptual|relativeColorimetric|saturation|absoluteColorimetric (default the document's solid colour intent), images?: true (false leaves `images` empty and reads no placed file)} → {swatches: listed swatches converted, unnamed: unnamed colours converted, skippedLocked: [names], images: [names of the placed RGB files that print], warnings?, message?: when nothing needed converting} — RGB process colours take the CMYK values they print with in the document's CMYK space, in place: tints and gradients made of them follow, a swatch keeps the name it was given and one named by its values takes the new ones; spot, Lab and grey colours and placed graphics don't change",
        has_doc,
        convert
    )
}

fn convert(s: &mut Session, p: &Value) -> Result<Value> {
    let unnamed = match p.get("scope") {
        None | Some(Value::Null) => false,
        Some(v) => match v.as_str() {
            Some("swatches") => false,
            Some("all") => true,
            _ => return Err(bad(ID, format!("`scope`: swatches or all, not {v}"))),
        },
    };
    let intent = match p.get("intent") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .and_then(Intent::parse)
                .ok_or_else(|| bad(ID, format!("`intent`: perceptual, relativeColorimetric, saturation or absoluteColorimetric, not {v}")))?,
        ),
    };
    let placed = match p.get("images") {
        None | Some(Value::Null | Value::Bool(true)) => super::job_check::placed_graphics(s)?,
        Some(Value::Bool(false)) => Vec::new(),
        Some(_) => return Err(bad(ID, "`images` must be true or false")),
    };
    let images: BTreeSet<&str> = placed.iter().filter(|g| g.space == Some(PlacedSpace::Rgb)).map(|g| g.name.as_str()).collect();
    let doc = &s.doc()?.doc;
    let cms = cms::for_document(&doc.color_profiles);
    let intent = intent.unwrap_or(cms.settings().intent);
    let mut converted = (**doc).clone();
    let done = convert_rgb_to_cmyk(&mut converted, &cms, intent, unnamed);
    let RgbToCmyk { swatches, unnamed, skipped_locked, renamed } = done;
    let mut out = json!({"swatches": swatches, "unnamed": unnamed, "skippedLocked": skipped_locked, "images": images});
    if swatches + unnamed == 0 {
        out["message"] = json!("no RGB colors to convert");
        return Ok(out);
    }
    if !renamed.is_empty() {
        crate::cmd::style::check_text_nesting(doc, ID)?;
    }
    s.edit(|d, _| {
        *d = converted;
        Ok(())
    })?;
    for (from, to) in &renamed {
        crate::cmd::text::rename_typing_swatch(s, from, to);
    }
    if !cms.settings().enabled {
        out["warnings"] = json!(["color management is off: the colors were converted by formula, without a profile"]);
    }
    Ok(out)
}
