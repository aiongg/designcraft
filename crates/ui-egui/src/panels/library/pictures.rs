//! The thumbnails of library items as textures. A frame decodes a few of those it shows and draws at most one that the
//! library doesn't have yet; the others follow in the next frames, with an icon in their place until then.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_engine::Session;
use serde_json::json;

/// How many stored thumbnails one frame decodes.
const DECODED_AT_ONCE: usize = 8;
/// How many textures are kept once more than these were shown.
const KEPT: usize = 400;

/// The picture of an item, or that it has none.
#[derive(Clone)]
struct Picture {
    /// The PNG it was made from.
    of: Option<Arc<str>>,
    texture: Option<egui::TextureHandle>,
    /// The pass that showed it last.
    shown: u64,
}

/// The pictures made so far, by library and item.
#[derive(Clone, Default)]
pub(crate) struct Pictures(HashMap<(u32, String), Picture>);

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} pictures", self.0.len())
    }
}

impl Pictures {
    /// The texture of `item` of `library`, whose stored thumbnail is `thumb` now.
    pub fn get(&self, library: u32, item: &str, thumb: Option<&Arc<str>>) -> Option<&egui::TextureHandle> {
        let picture = self.0.get(&(library, item.to_owned()))?;
        same(picture.of.as_ref(), thumb).then_some(picture.texture.as_ref())?
    }

    pub fn retain(&mut self, live: &[u32]) {
        self.0.retain(|(library, _), _| live.contains(library));
    }

    /// Makes the pictures of the `wanted` items of `library`, those the pass shows, as far as one frame may. Asks for
    /// another frame when some are left.
    pub fn make(&mut self, session: &mut Session, ctx: &egui::Context, library: u32, wanted: &[String]) {
        let pass = ctx.cumulative_pass_nr();
        let (mut decoded, mut drawn, mut left) = (0, false, false);
        for item in wanted {
            let key = (library, item.clone());
            let Some(mut thumb) = stored(session, library, item) else { continue };
            if let Some(picture) = self.0.get_mut(&key)
                && same(picture.of.as_ref(), thumb.as_ref())
            {
                picture.shown = pass;
                continue;
            }
            if thumb.is_none() {
                if drawn {
                    left = true;
                    continue;
                }
                drawn = true;
                // It stays with the item, so it is drawn once. Without an answer the icon stays.
                let _ = session.execute("library.thumbnail", &json!({"library": library, "item": item}));
                thumb = stored(session, library, item).flatten();
            }
            if decoded == DECODED_AT_ONCE {
                left = true;
                continue;
            }
            decoded += 1;
            let texture = thumb.as_deref().and_then(|png| texture(ctx, &key.1, png));
            self.0.insert(key, Picture { of: thumb, texture, shown: pass });
        }
        if self.0.len() > KEPT {
            // Another window's pass can lie between two of this one.
            self.0.retain(|_, picture| picture.shown + 3 > pass);
        }
        if left {
            ctx.request_repaint();
        }
    }
}

/// Whether two thumbnails are the same one: copies of an item share it.
fn same(a: Option<&Arc<str>>, b: Option<&Arc<str>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// The thumbnail the item has now; `None` when the item is gone.
fn stored(session: &Session, library: u32, item: &str) -> Option<Option<Arc<str>>> {
    let items = &session.libraries.get(library)?.items;
    items.iter().find(|found| found.id == item).map(|found| found.thumb.clone())
}

fn texture(ctx: &egui::Context, item: &str, png: &str) -> Option<egui::TextureHandle> {
    let picture = designcraft_render::decode_pixmap(&designcraft_engine::cmd::base64_decode(png))?;
    let size = [picture.width() as usize, picture.height() as usize];
    let image = egui::ColorImage::from_rgba_premultiplied(size, picture.data_as_u8_slice());
    Some(ctx.load_texture(format!("library-item-{item}"), image, egui::TextureOptions::LINEAR))
}
