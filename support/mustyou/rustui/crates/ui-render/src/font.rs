use crate::RenderError;
use parley::FontData;
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
};
use vello_common::peniko::Blob;

/// An immutable font face shared by scene commands and rendering backends.
#[derive(Clone, Debug)]
pub struct Font {
    pub(crate) data: FontData,
}

impl Font {
    /// Select a face by its index in an OpenType collection, or zero for a single font.
    pub fn from_bytes(bytes: Vec<u8>, index: u32) -> Result<Self, RenderError> {
        FontRef::from_index(&bytes, index).map_err(|_| RenderError::InvalidFont)?;
        Ok(Self {
            data: FontData::new(Blob::from(bytes), index),
        })
    }

    /// Return the font-specific glyph for a Unicode scalar, if it is present.
    pub fn glyph_id(&self, character: char) -> Option<u32> {
        let font = FontRef::from_index(self.data.data.as_ref(), self.data.index).ok()?;
        font.charmap().map(character).map(u32::from)
    }

    /// Distance in logical pixels from the top of the font's line box to its baseline.
    pub fn ascent(&self, size: f32) -> f32 {
        let font = FontRef::from_index(self.data.data.as_ref(), self.data.index)
            .expect("font data was validated when constructed");
        font.metrics(Size::new(size), LocationRef::default()).ascent
    }

    pub(crate) fn ink_bounds(&self, size: f32) -> Option<kurbo::Rect> {
        let face = FontRef::from_index(self.data.data.as_ref(), self.data.index).ok()?;
        let b = face
            .metrics(Size::new(size), LocationRef::default())
            .bounds?;
        Some(kurbo::Rect::new(
            b.x_min.into(),
            -f64::from(b.y_max),
            b.x_max.into(),
            -f64::from(b.y_min),
        ))
    }
}
