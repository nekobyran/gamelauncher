//! Pixel data used by avatars, logos and backdrops even without the optional editor.
use ui_render::RenderError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageEditError {
    InvalidDimensions,
    InvalidBuffer,
    InvalidState,
    ActionUnavailable,
    Render(String),
    Encode(String),
}

impl std::fmt::Display for ImageEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDimensions => write!(f, "图像尺寸无效"),
            Self::InvalidBuffer => write!(f, "RGBA 像素长度不匹配"),
            Self::InvalidState => write!(f, "图像编辑参数无效"),
            Self::ActionUnavailable => write!(f, "此图像操作不可用"),
            Self::Render(error) => write!(f, "图像预览失败: {error}"),
            Self::Encode(error) => write!(f, "PNG 编码失败: {error}"),
        }
    }
}
impl std::error::Error for ImageEditError {}
impl From<RenderError> for ImageEditError {
    fn from(error: RenderError) -> Self {
        Self::Render(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl AppRgbaImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ImageEditError> {
        if width == 0 || height == 0 {
            return Err(ImageEditError::InvalidDimensions);
        }
        let size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or(ImageEditError::InvalidDimensions)?;
        if rgba.len() != size {
            return Err(ImageEditError::InvalidBuffer);
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }
}
