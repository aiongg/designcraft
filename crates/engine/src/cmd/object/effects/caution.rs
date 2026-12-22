//! The caution for blend modes that change a spot color into something else: `object.blendCaution`
//! and the `warnings` of `object.opacity` and `object.effects`. It never refuses a mode.

use designcraft_color::BlendMode;
use designcraft_compose::Cache;
use designcraft_doc::{Document, Item, ItemId, Level, Transparency};
use designcraft_pdf::inks::spot_names_in;
use serde_json::{Value, json};

use super::{has_selection_or_text, level_targets};
use crate::cmd::{CommandSpec, bad, cmd};
use crate::{Result, Session};

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "object.blendCaution",
        "Blend Mode Caution",
        [],
        None,
        "{ids?, level?: object|fill|stroke|text|graphic (with the Type tool and no ids: text), blend?: normal|multiply|… (as if the level had this mode; default its own)} → {cautions: [{code: spotBlend, item, level, effect? (the effect whose Mode it is; without it the level's own blend), mode, spots: [name…], message}…] (Difference, Exclusion, Hue, Saturation, Color or Luminosity on something that uses a spot color not converted to process), advice: [differenceBlendSpace] (one of the modes is Difference or Exclusion, with or without a spot color; else empty)}",
        has_selection_or_text,
        blend_caution
    )]
}

/// A blend mode that can add unwanted colors to the spot colors it blends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlendCaution {
    pub item: ItemId,
    pub level: Level,
    /// The effect whose Mode it is, named as in `object.levels`; `None` for the level's own blend.
    pub effect: Option<&'static str>,
    pub mode: BlendMode,
    /// The spot swatches the level prints with, the colors of its effects included. Never empty.
    pub spots: Vec<String>,
}

impl BlendCaution {
    /// "Hue can add unwanted colors to the spot color Gold. …", naming up to three spots.
    pub fn message(&self) -> String {
        const NAMED: usize = 3;
        let mut names: Vec<String> = self.spots.iter().take(NAMED).cloned().collect();
        if self.spots.len() > NAMED {
            names.push(format!("{} more", self.spots.len() - NAMED));
        }
        let names = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => names.concat(),
        };
        let color = if self.spots.len() == 1 { "color" } else { "colors" };
        let mode = self.mode.label();
        format!("{mode} can add unwanted colors to the spot {color} {names}. Choose another mode or convert the spot {color} to process.")
    }

    fn json(&self) -> Value {
        let mut v = json!({
            "code": "spotBlend",
            "item": self.item.0,
            "level": self.level.id(),
            "mode": self.mode.label(),
            "spots": self.spots,
            "message": self.message(),
        });
        if let Some(effect) = self.effect {
            v["effect"] = json!(effect);
        }
        v
    }
}

/// The blend modes that apply on a level: its own, then the Mode of each effect turned on, with
/// the effect's name.
fn modes(t: &Transparency) -> Vec<(Option<&'static str>, BlendMode)> {
    let e = &t.effects;
    let effects = [
        ("dropShadow", e.drop_shadow.on, e.drop_shadow.mode),
        ("innerShadow", e.inner_shadow.on, e.inner_shadow.mode),
        ("outerGlow", e.outer_glow.on, e.outer_glow.mode),
        ("innerGlow", e.inner_glow.on, e.inner_glow.mode),
        ("bevel", e.bevel.on, e.bevel.highlight_mode),
        ("bevel", e.bevel.on, e.bevel.shadow_mode),
        ("satin", e.satin.on, e.satin.mode),
    ];
    let on = effects.into_iter().filter(|(_, on, _)| *on).map(|(name, _, mode)| (Some(name), mode));
    let mut modes: Vec<_> = std::iter::once((None, t.blend)).chain(on).collect();
    // A bevel whose highlight and shadow have the same mode is named once.
    modes.dedup();
    modes
}

/// The cautions for the modes that apply on `level` of `item`, the level's own first. To check
/// values that aren't in the document, such as a dialog's, pass a copy of the item that has them.
pub fn blend_cautions(doc: &Document, cache: &Cache, item: &Item, level: Level) -> Vec<BlendCaution> {
    use BlendMode::{Color, Difference, Exclusion, Hue, Luminosity, Saturation};
    let Some(t) = item.transparency(level) else { return Vec::new() };
    let mut modes = modes(&t);
    modes.retain(|(_, m)| matches!(m, Difference | Exclusion | Hue | Saturation | Color | Luminosity));
    if modes.is_empty() {
        return Vec::new();
    }
    let spots = spot_names_in(doc, cache, item, level);
    if spots.is_empty() {
        return Vec::new();
    }
    modes.into_iter().map(|(effect, mode)| BlendCaution { item: item.id, level, effect, mode, spots: spots.clone() }).collect()
}

/// Whether `mode` looks clearly different in another transparency blend space, with or without a
/// spot color: the advice `differenceBlendSpace` of `object.blendCaution`.
pub fn depends_on_blend_space(mode: BlendMode) -> bool {
    matches!(mode, BlendMode::Difference | BlendMode::Exclusion)
}

fn blend_caution(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.blendCaution";
    let blend = match p.get("blend") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(BlendMode::parse).ok_or_else(|| bad(ID, format!("unknown blend mode {v}")))?),
    };
    let (level, ids) = level_targets(s, p, ID)?;
    let d = &s.doc()?.doc;
    let (mut cautions, mut difference) = (Vec::new(), false);
    for id in ids {
        let Some(mut it) = d.item(id).cloned() else { continue };
        let Some(mut t) = it.transparency(level) else { continue };
        if let Some(b) = blend {
            t.blend = b;
        }
        difference |= modes(&t).iter().any(|(_, m)| depends_on_blend_space(*m));
        it.set_transparency(level, t);
        cautions.extend(blend_cautions(d, &s.cache, &it, level).iter().map(BlendCaution::json));
    }
    let advice: &[&str] = if difference { &["differenceBlendSpace"] } else { &[] };
    Ok(json!({"cautions": cautions, "advice": advice}))
}

/// `result` of a command that set the levels `written`, with `warnings`: the cautions that hold
/// for them now.
pub(super) fn with_warnings(mut result: Value, s: &Session, written: &[(ItemId, Level)]) -> Result<Value> {
    let d = &s.doc()?.doc;
    let warnings: Vec<Value> = written
        .iter()
        .filter_map(|(id, level)| Some((d.item(*id)?, *level)))
        .flat_map(|(it, level)| blend_cautions(d, &s.cache, it, level))
        .map(|c| c.json())
        .collect();
    result["warnings"] = json!(warnings);
    Ok(result)
}
