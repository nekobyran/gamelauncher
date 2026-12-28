//! Reuse immutable raster widget uploads across frames. A weak source key
//! distinguishes allocations even when an address would otherwise be reused.
use super::{CpuRenderer, Image, RenderError};
use std::sync::{Arc, Weak};

pub(super) const RETAIN_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

struct Entry {
    source: Weak<[u8]>,
    width: u16,
    height: u16,
    image: Image,
}

#[derive(Default)]
pub(super) struct ImageCache(Vec<Entry>);

impl CpuRenderer {
    /// Prepare a straight-alpha RGBA widget once per shared pixel allocation.
    pub fn shared_image(
        &mut self,
        width: u16,
        height: u16,
        pixels: &Arc<[u8]>,
    ) -> Result<Image, RenderError> {
        let entries = &mut self.images.0;
        let source = Arc::downgrade(pixels);
        if let Some(index) = entries.iter().position(|entry| {
            entry.width == width && entry.height == height && entry.source.ptr_eq(&source)
        }) {
            let entry = entries.remove(index);
            let image = entry.image.clone();
            entries.push(entry);
            return Ok(image);
        }
        let image = Image::from_rgba_slice(width.into(), height.into(), pixels)?;
        if pixels.len() <= RETAIN_BYTES {
            entries.retain(|entry| entry.source.strong_count() != 0);
            let mut bytes = pixels.len();
            let mut keep = 0;
            for entry in entries.iter().rev().take(MAX_ENTRIES - 1) {
                bytes += usize::from(entry.width) * usize::from(entry.height) * 4;
                if bytes > RETAIN_BYTES {
                    break;
                }
                keep += 1;
            }
            entries.drain(..entries.len() - keep);
            entries.push(Entry {
                source,
                width,
                height,
                image: image.clone(),
            });
        }
        Ok(image)
    }
}
