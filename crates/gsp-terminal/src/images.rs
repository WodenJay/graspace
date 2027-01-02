use super::{Result, Terminal};
use libghostty_vt::{
    kitty::graphics::ImageFormat,
    render::{ImageIterator, Snapshot},
    sys,
};
use std::sync::{Arc, Mutex, Once};

pub fn init() {
    // libghostty freezes global handlers on first use, even a version query.
    static PNG: sys::RustPngDecoder = sys::RustPngDecoder::new();
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        sys::PNG_DECODER
            .install(&PNG)
            .expect("install VT PNG decoder")
    });
}

#[derive(Clone)]
pub struct Image {
    pub key: (u32, u64),
    bgra: Arc<Mutex<Option<Vec<u8>>>>,
    pub size: (u32, u32),
    pub col: i32,
    pub row: i32,
    pub offset: (u32, u32),
    pub width: u32,
    pub height: u32,
    pub source: (u32, u32, u32, u32),
    pub z: i32,
}

impl Image {
    /// All placements and frames share one upload for the renderer's texture cache.
    pub fn take_bgra(&self) -> Option<Vec<u8>> {
        self.bgra.lock().unwrap().take()
    }
}

pub struct Images {
    iter: ImageIterator<'static>,
    generation: Option<u64>,
}
impl Images {
    pub fn new() -> Result<Self> {
        Ok(Self {
            iter: ImageIterator::new()?,
            generation: None,
        })
    }
    pub fn update(
        &mut self,
        terminal: &Terminal<'_>,
        snap: &Snapshot<'static, '_>,
        images: &mut Vec<Image>,
    ) -> Result<()> {
        let generation = snap.image_placements_generation()?;
        if self.generation == Some(generation) {
            return Ok(());
        }
        let mut placements = self.iter.update(snap)?;
        let graphics = terminal.kitty_graphics()?;
        let mut next: Vec<Image> = Vec::new();
        while let Some(p) = placements.next() {
            let id = p.image_id()?;
            let Some(image) = graphics.image(id) else {
                continue;
            };
            let key = (id, image.generation()?);
            let bgra = if let Some(prev) = next.iter().chain(images.iter()).find(|i| i.key == key) {
                prev.bgra.clone()
            } else {
                let Some(data) = image.data()? else { continue };
                let pixels = match image.format()? {
                    ImageFormat::Rgba => data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|&[r, g, b, a]| [b, g, r, a])
                        .collect(),
                    ImageFormat::Rgb => data
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|&[r, g, b]| [b, g, r, 255])
                        .collect(),
                    _ => continue,
                };
                Arc::new(Mutex::new(Some(pixels)))
            };
            next.push(Image {
                key,
                bgra,
                size: (image.width()?, image.height()?),
                col: p.viewport_col()?,
                row: p.viewport_row()?,
                offset: (p.cell_offset_x()?, p.cell_offset_y()?),
                width: p.pixel_width()?,
                height: p.pixel_height()?,
                source: (
                    p.source_x()?,
                    p.source_y()?,
                    p.source_width()?,
                    p.source_height()?,
                ),
                z: p.z()?,
            });
        }
        next.sort_by_key(|i| i.z);
        *images = next;
        self.generation = Some(generation);
        Ok(())
    }
}
