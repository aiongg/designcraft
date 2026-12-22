//! The spot swatches that placed graphics bring ([`Asset::spots`]). A graphic that arrives on a page, or whose file
//! changed, adds a swatch for each of its spot inks; while it is placed it defines them, so they can't be edited or
//! deleted. That is derived from the graphics in use ([`Document::placed_spot_swatches`]), never stored: taking the
//! last graphic with an ink away makes its swatch an ordinary one.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use designcraft_color::{Color, ColorType, Swatch, SwatchValue, cms};

use crate::{Asset, AssetId, Document, SpotColor, Styles};

/// What [`Document::sync_placed_spots`] did, by swatch name in the files' order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncedSpots {
    pub added: Vec<String>,
    /// Swatches of the document's own that took a file's definition: the name, and the file's.
    pub replaced: Vec<(String, String)>,
}

impl SyncedSpots {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.replaced.is_empty()
    }
}

/// The largest difference of a CMYK component between two definitions that count as one.
const SAME_COMPONENT: f32 = 0.001;

impl SpotColor {
    /// The CMYK a swatch keeps, through the active colour settings.
    fn cmyk(self) -> [f32; 4] {
        match self {
            SpotColor::Cmyk(c) => c,
            SpotColor::Lab([l, a, b]) => {
                let cms = cms::active();
                cms.to_cmyk(&Color::Lab { l, a, b }, cms.settings().intent)
            }
        }
    }

    /// The spot swatch definition of an ink that looks like this.
    pub fn swatch_value(self) -> SwatchValue {
        spot_value(self.cmyk())
    }
}

fn spot_value([c, m, y, k]: [f32; 4]) -> SwatchValue {
    SwatchValue::Color { color: Color::Cmyk { c, m, y, k }, color_type: ColorType::Spot }
}

/// Whether `w` is the spot ink `ink`.
fn defined_as(w: &Swatch, ink: [f32; 4]) -> bool {
    let SwatchValue::Color { color: Color::Cmyk { c, m, y, k }, color_type: ColorType::Spot } = w.value else { return false };
    [c, m, y, k].iter().zip(ink).all(|(a, b)| (a - b).abs() <= SAME_COMPONENT)
}

impl Document {
    /// The swatches that placed graphics define: made from a spot ink of a graphic
    /// ([`Swatch::imported`]) that a graphic in use still has.
    pub fn placed_spot_swatches(&self) -> BTreeSet<String> {
        if !self.swatches.iter().any(|w| w.imported) || !self.assets.values().any(|a| !a.spots.is_empty()) {
            return BTreeSet::new();
        }
        let used = self.used_assets();
        let inks: BTreeSet<&str> = used.iter().filter_map(|id| self.assets.get(id)).flat_map(|a| &a.spots).map(|s| s.name.as_str()).collect();
        self.swatches.iter().filter(|w| w.imported && inks.contains(w.name.as_str())).map(|w| w.name.clone()).collect()
    }

    /// The graphics in use here whose spot inks `before`, this document before an edit, didn't have: they came onto a
    /// page, or their file changed.
    pub fn arrived_spot_graphics(&self, before: &Document) -> Vec<AssetId> {
        let has_news = |a: &Asset| !a.spots.is_empty() || !a.spot_notes.is_empty();
        if !self.assets.values().any(|a| has_news(a)) {
            return Vec::new();
        }
        let (used, had) = (self.used_assets(), before.used_assets());
        let known = |a: &Asset| had.contains(&a.id) && before.assets.get(&a.id).is_some_and(|b| b.spots == a.spots);
        used.iter().filter_map(|id| self.assets.get(id)).filter(|a| has_news(a) && !known(a)).map(|a| a.id).collect()
    }

    /// Gives this document a spot swatch for each spot ink of the graphics `arrived`. `before` is the document before
    /// they arrived.
    ///
    /// - A name the document lacks: a new swatch after the others.
    /// - A swatch a placed graphic defined already: it follows a graphic whose file now has another colour for the ink,
    ///   and keeps its definition when another graphic with the ink arrives.
    /// - A swatch of the document's own, defined otherwise: it stays, or with `replace` takes the file's definition.
    ///
    /// Of several arriving together the first defines a swatch. Special swatches and process inks are left alone.
    pub fn sync_placed_spots(&mut self, arrived: &[AssetId], before: &Document, replace: bool) -> SyncedSpots {
        let mut out = SyncedSpots::default();
        let assets: Vec<Arc<Asset>> = arrived.iter().filter_map(|id| self.assets.get(id).cloned()).filter(|a| !a.spots.is_empty()).collect();
        if assets.is_empty() {
            return out;
        }
        let (had, was_placed) = (before.used_assets(), before.placed_spot_swatches());
        let mut at: HashMap<String, usize> = self.swatches.iter().enumerate().rev().map(|(i, w)| (w.name.clone(), i)).collect();
        // The swatches a graphic of this call defines.
        let mut settled: BTreeSet<&str> = BTreeSet::new();
        let mut changed = false;
        for asset in &assets {
            let old = before.assets.get(&asset.id).filter(|_| had.contains(&asset.id));
            for spot in &asset.spots {
                let name = spot.name.as_str();
                let ink = spot.color.cmyk();
                if name.is_empty() || crate::is_process_ink(name) || settled.contains(name) || !ink.iter().all(|v| v.is_finite()) {
                    continue;
                }
                if at.get(name).and_then(|i| self.swatches.get(*i)).is_some_and(|w| w.hidden && !w.locked) {
                    self.free_swatch_name(name, &mut at);
                }
                let Some(i) = at.get(name).copied() else {
                    at.insert(name.to_string(), self.swatches.len());
                    let (value, name) = (spot_value(ink), name.to_string());
                    self.swatches.push(Swatch {
                        name: name.clone(),
                        value,
                        locked: false,
                        named: true,
                        hidden: false,
                        overprint: false,
                        imported: true,
                        mixed: None,
                    });
                    out.added.push(name);
                    settled.insert(&spot.name);
                    changed = true;
                    continue;
                };
                let Some(w) = self.swatches.get_mut(i).filter(|w| !w.locked) else { continue };
                let same = defined_as(w, ink);
                if w.imported && was_placed.contains(name) {
                    let recoloured = old.and_then(|a| a.spots.iter().find(|s| s.name == name)).is_some_and(|s| s.color != spot.color);
                    if !recoloured {
                        continue;
                    }
                    w.value = spot_value(ink);
                    changed = true;
                } else if !same && replace {
                    w.value = spot_value(ink);
                    w.mixed = None;
                    w.named = true;
                    w.imported = true;
                    out.replaced.push((name.to_string(), asset.name.clone()));
                    changed = true;
                } else if !same {
                    // The document's own from here on, though it may once have come from a graphic.
                    w.imported = false;
                }
                settled.insert(&spot.name);
            }
        }
        if changed {
            self.refresh_gradient_stops();
        }
        out
    }

    /// The unnamed colour `name` gives its name up to a listed swatch. `at` is where each swatch is.
    fn free_swatch_name(&mut self, name: &str, at: &mut HashMap<String, usize>) {
        let Some(i) = at.remove(name) else { return };
        let other = Styles::unique_name(|n| n == name || at.contains_key(n), name);
        if let Some(w) = self.swatches.get_mut(i) {
            w.name.clone_from(&other);
        }
        self.rename_swatch_refs(name, &other);
        at.insert(other, i);
    }
}
