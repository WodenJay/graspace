use crate::reading::Metrics;
use gpui_kit::*;
use gsp_terminal::{Frame, Image as Placement};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub struct Textures(HashMap<(u32, u64), Arc<RenderImage>>);

impl Textures {
    pub fn update(&mut self, frame: &Frame, window: &mut Window) -> Vec<Arc<RenderImage>> {
        self.0.retain(|key, texture| {
            if frame.images.iter().any(|i| i.key == *key) {
                return true;
            }
            let _ = window.drop_image(texture.clone());
            false
        });
        frame
            .images
            .iter()
            .map(|i| {
                self.0
                    .entry(i.key)
                    .or_insert_with(|| {
                        let mut bgra = i.rgba.to_vec();
                        for pixel in bgra.as_chunks_mut::<4>().0 {
                            pixel.swap(0, 2);
                        }
                        let data = image::RgbaImage::from_raw(i.size.0, i.size.1, bgra)
                            .expect("decoded RGBA");
                        Arc::new(RenderImage::new([image::Frame::new(data)]))
                    })
                    .clone()
            })
            .collect()
    }
}

pub fn paint(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    metrics: Metrics,
    image: &Placement,
    texture: Arc<RenderImage>,
) {
    let pos = bounds.origin
        + point(
            px(image.col as f32 * metrics.width + image.offset.0 as f32),
            px(image.row as f32 * metrics.height + image.offset.1 as f32),
        );
    let crop = Bounds::new(pos, size(px(image.width as f32), px(image.height as f32)));
    let (x, y, w, h) = image.source;
    let sx = image.width as f32 / w.max(1) as f32;
    let sy = image.height as f32 / h.max(1) as f32;
    let full = Bounds::new(
        pos - point(px(x as f32 * sx), px(y as f32 * sy)),
        size(px(image.size.0 as f32 * sx), px(image.size.1 as f32 * sy)),
    );
    let _ = window.paint_image(
        bounds.intersect(&crop),
        full,
        Default::default(),
        texture,
        0,
        false,
    );
}
