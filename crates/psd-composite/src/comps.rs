//! Layer comps: the sets of visible layers a file was saved with.
//!
//! Image resource 1065 lists the comps (`CompList`). Which layers each one shows is in the
//! layers' `shmd` blocks, under `cmls`: `layerSettings` holds one object per change, with the ids
//! of the comps it is for (`compList`) and the visibility (`enab`). The reading rules are
//! PhotoCraft's (`photocraft-io`'s `comps_map.rs`).

use craft_psd::descriptor::{Descriptor, Value, VersionedDescriptor};
use craft_psd::metadata::parse_shmd;
use craft_psd::{LayerRecord, PsdFile, Result};

use crate::Visibility;

/// Image resource id of the list of layer comps.
const LAYER_COMPS: u16 = 1065;

/// The layer comps of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayerComps {
    /// The comps in the order the file lists them.
    pub comps: Vec<LayerComp>,
    /// The id of the comp that was applied last, when it is in the list.
    pub last_applied: Option<u32>,
}

/// One layer comp.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayerComp {
    /// Its id in the file.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// Its comment, empty when there is none.
    pub comment: String,
    /// Whether it records which layers are visible. Positions and appearance, the other things
    /// a comp can record, are not read.
    pub captures_visibility: bool,
}

/// The layers a comp shows ([`LayerComp::visibility`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompVisibility {
    /// The visibility of every layer.
    pub visibility: Visibility,
    /// The layers whose comp data can't be read, by index: they keep their saved visibility.
    pub damaged: Vec<usize>,
}

/// The whole number at `key`. Ids are stored signed.
fn number(d: &Descriptor, key: &str) -> Option<u32> {
    d.get_number(key).map(|v| v as i64 as u32)
}

impl LayerComps {
    /// Reads the comps of `file`: none when it has no list of them, an error when the list is
    /// damaged.
    pub fn read(file: &PsdFile) -> Result<Self> {
        let Some(resource) = file.resource(LAYER_COMPS) else { return Ok(LayerComps::default()) };
        let (list, _) = VersionedDescriptor::parse_prefix(&resource.data)?;
        let list = list.descriptor;
        let items: &[Value] = match list.get("list") {
            Some(Value::List(items)) => items,
            _ => &[],
        };
        let comps: Vec<LayerComp> = items
            .iter()
            .filter_map(|item| {
                let Value::Descriptor(comp) = item else { return None };
                Some(LayerComp {
                    id: number(comp, "compID")?,
                    name: comp.get_text("Nm  ").unwrap_or_default(),
                    comment: comp.get_text("comment").unwrap_or_default(),
                    captures_visibility: number(comp, "capturedInfo").unwrap_or(0) & 1 != 0,
                })
            })
            .collect();
        let last_applied = number(&list, "lastAppliedComp").filter(|last| comps.iter().any(|c| c.id == *last));
        Ok(LayerComps { comps, last_applied })
    }
}

impl LayerComp {
    /// The layers this comp shows. A layer it says nothing about, and every layer when it does
    /// not record visibility, keeps its saved visibility. So does a layer whose comp data is
    /// damaged, which is listed.
    pub fn visibility(&self, file: &PsdFile) -> CompVisibility {
        let mut comp = CompVisibility { visibility: Visibility::saved(file), damaged: Vec::new() };
        if self.captures_visibility {
            for (index, rec) in file.layers().iter().enumerate() {
                match self.shows(rec) {
                    Ok(Some(visible)) => {
                        comp.visibility.set(index, visible);
                    }
                    Ok(None) => {}
                    Err(_) => comp.damaged.push(index),
                }
            }
        }
        comp
    }

    /// Whether the comp shows the layer; `None` when the layer has no setting for it.
    fn shows(&self, rec: &LayerRecord) -> Result<Option<bool>> {
        let Some(block) = rec.block(b"shmd") else { return Ok(None) };
        let Some(item) = parse_shmd(&block.encoded()?)?.into_iter().find(|i| &i.key == b"cmls") else { return Ok(None) };
        let (layer, _) = VersionedDescriptor::parse_prefix(&item.data)?;
        let Some(Value::List(settings)) = layer.descriptor.get("layerSettings") else { return Ok(None) };
        // A setting without `enab` keeps the visibility of the comp before it. Comp 0 is the
        // state the document was in, which the others don't build on.
        let mut before = true;
        for setting in settings {
            let Value::Descriptor(setting) = setting else { continue };
            let visible = setting.get_bool("enab").unwrap_or(before);
            let comps: Vec<u32> = setting.get_numbers("compList").iter().map(|v| *v as i64 as u32).collect();
            if comps.contains(&self.id) {
                return Ok(Some(visible));
            }
            if comps.iter().any(|c| *c != 0) {
                before = visible;
            }
        }
        Ok(None)
    }
}
