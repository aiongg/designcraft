//! The pictures of the conveyor's items, each drawn once on a thread from the snippet it holds.

use std::collections::HashMap;

use designcraft_engine::cmd::conveyor::Entry;
use egui::TextureHandle;

/// The longest side of a picture, in pixels: the tile's 64 points at twice the density.
#[cfg(not(target_arch = "wasm32"))]
const SIDE: f64 = 128.0;

#[derive(Default)]
pub(super) struct Thumbs {
    /// By entry id; `None` when the item can't be drawn.
    made: HashMap<u64, Option<TextureHandle>>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<(u64, std::sync::mpsc::Receiver<Option<egui::ColorImage>>)>,
}

impl Thumbs {
    /// The picture of the entry `id`, once it is drawn.
    pub(super) fn get(&self, id: u64) -> Option<TextureHandle> {
        self.made.get(&id).cloned().flatten()
    }

    /// Takes a finished picture, forgets those of entries that have gone and starts the next one missing.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn update(&mut self, ctx: &egui::Context, entries: &[Entry]) {
        use std::sync::mpsc::TryRecvError;
        self.made.retain(|id, _| entries.iter().any(|entry| entry.id == *id));
        if let Some((id, pending)) = &self.pending {
            let image = match pending.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(image) => image,
                // It failed on something in the item: it stays without a picture.
                Err(TryRecvError::Disconnected) => None,
            };
            let texture = image.map(|image| ctx.load_texture(format!("conveyor-thumb-{id}"), image, egui::TextureOptions::LINEAR));
            self.made.insert(*id, texture);
            self.pending = None;
        }
        let Some(entry) = entries.iter().find(|entry| !self.made.contains_key(&entry.id)) else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let (bytes, ids) = entry.snippet();
        let ctx = ctx.clone();
        let thread = std::thread::Builder::new().name("designcraft-conveyor".into()).spawn(move || {
            if tx.send(draw(&bytes, &ids)).is_ok() {
                ctx.request_repaint();
            }
        });
        match thread {
            Ok(_) => self.pending = Some((entry.id, rx)),
            Err(_) => drop(self.made.insert(entry.id, None)),
        }
    }

    /// A browser build has no threads: its tiles show an icon.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn update(&mut self, _: &egui::Context, entries: &[Entry]) {
        self.made.retain(|id, _| entries.iter().any(|entry| entry.id == *id));
    }
}

/// The objects `ids` of the snippet `bytes`, on nothing.
#[cfg(not(target_arch = "wasm32"))]
fn draw(bytes: &[u8], ids: &[designcraft_doc::ItemId]) -> Option<egui::ColorImage> {
    use designcraft_geom::Affine;
    let doc = designcraft_engine::cmd::conveyor::read_snippet(bytes)?;
    let bounds = ids.iter().filter_map(|id| doc.item(*id)).map(|it| it.bounds()).reduce(|a, b| a.union(b))?;
    // Room for the strokes round the objects.
    let margin = bounds.width().max(bounds.height()) * 0.03 + 1.0;
    let area = bounds.inflate(margin, margin);
    let scale = SIDE / area.width().max(area.height());
    if !scale.is_finite() {
        return None;
    }
    let pixels = |length: f64| (length * scale).round().clamp(1.0, SIDE) as u32;
    let size = (pixels(area.width()), pixels(area.height()));
    let view = Affine::scale(scale) * Affine::translate(-area.origin().to_vec2());
    let placed = designcraft_render::Placed { spread: designcraft_doc::SpreadRef::Doc(0), xf: Affine::IDENTITY };
    let options = designcraft_render::RenderOptions { background: None, paper: false, ..Default::default() };
    let drawn = designcraft_render::Renderer::new().render(&doc, &designcraft_compose::Cache::new(), &[placed], size, view, &options);
    let (w, h) = (drawn.width as usize, drawn.height as usize);
    (drawn.pixels.len() == w * h * 4).then(|| egui::ColorImage::from_rgba_premultiplied([w, h], &drawn.pixels))
}
