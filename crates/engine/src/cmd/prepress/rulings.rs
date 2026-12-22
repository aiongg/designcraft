//! `screen.rulings`: the common screen rulings and how a plate resolution draws them.

use serde_json::{Value, json};

use crate::cmd::{CommandSpec, always, bad, cmd};
use crate::screens::{LOW_RESOLUTION, LOW_RESOLUTION_RULINGS, RESOLUTIONS, RULINGS, grey_levels, is_fine};
use crate::{Result, Session};

const ID: &str = "screen.rulings";

pub(super) fn spec() -> CommandSpec {
    cmd!(query "screen.rulings", "Typical Screen Rulings", [], None,
        "{plateResolution?: dpi (150–2400)} → {rulings: [{lpi, use, grayLevels?, fit?: fine|low}], lowResolution: {minLpi, maxLpi, applies?: bool}} — the common screen frequencies and the work each is used for; with a resolution, how many tints a halftone cell can show there (`low`: fewer than 65), and whether the resolution is one that does best with the rulings of `lowResolution`",
        always, rulings)
}

fn rulings(_: &mut Session, p: &Value) -> Result<Value> {
    let dpi = match p.get("plateResolution") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().filter(|dpi| RESOLUTIONS.contains(dpi)).ok_or_else(|| bad(ID, "`plateResolution`: 150–2400 dpi"))?),
    };
    let rulings: Vec<Value> = RULINGS
        .iter()
        .map(|r| {
            let mut row = json!({"lpi": r.lpi, "use": r.used_for});
            if let Some(dpi) = dpi {
                row["grayLevels"] = json!(grey_levels(dpi, r.lpi));
                row["fit"] = json!(if is_fine(dpi, r.lpi) { "fine" } else { "low" });
            }
            row
        })
        .collect();
    let mut low = json!({"minLpi": LOW_RESOLUTION_RULINGS.start(), "maxLpi": LOW_RESOLUTION_RULINGS.end()});
    if let Some(dpi) = dpi {
        low["applies"] = json!(dpi <= LOW_RESOLUTION);
    }
    Ok(json!({"rulings": rulings, "lowResolution": low}))
}
