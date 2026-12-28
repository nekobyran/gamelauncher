//! Material Plus 1.14.0 MPAvatar (MIT). The host supplies decoded images
//! and elapsed time. Request tokens prevent stale results replacing a new face.
pub use super::{AppLogoColor as AppAvatarColor, AppLogoVariant as AppAvatarVariant};
use super::{FeedbackSize, logo};
use crate::{
    controls::{AppRgbaImage, ImageEditError},
    motion::AppMotionCurve,
};
use std::time::Duration;
use ui_core::{ColorRole, Layout, Role, TextFormat, View, Widget, model::VectorIcon};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppAvatarShape {
    #[default]
    Circle,
    Square,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppAvatarLoadingStatus {
    #[default]
    Idle,
    Loading,
    Loaded,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppAvatarRequest(u64);

pub struct AppAvatar {
    pub name: Option<String>,
    pub initials: Option<String>,
    pub semantic_label: Option<String>,
    pub child: Option<View>,
    pub shape: AppAvatarShape,
    pub size: FeedbackSize,
    pub color: AppAvatarColor,
    pub variant: AppAvatarVariant,
    pub delay: Duration,
    pub reduce_motion: bool,
    pub rtl: bool,
    request: AppAvatarRequest,
    status: AppAvatarLoadingStatus,
    reported: AppAvatarLoadingStatus,
    elapsed: Duration,
    image: Option<Widget>,
}

impl Default for AppAvatar {
    fn default() -> Self {
        Self {
            name: None,
            initials: None,
            semantic_label: None,
            child: None,
            shape: AppAvatarShape::Circle,
            size: FeedbackSize::Md,
            color: AppAvatarColor::Primary,
            variant: AppAvatarVariant::Tonal,
            delay: Duration::ZERO,
            reduce_motion: false,
            rtl: false,
            request: AppAvatarRequest(0),
            status: AppAvatarLoadingStatus::Idle,
            reported: AppAvatarLoadingStatus::Idle,
            elapsed: Duration::ZERO,
            image: None,
        }
    }
}

impl AppAvatar {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Default::default()
        }
    }
    pub fn status(&self) -> AppAvatarLoadingStatus {
        self.status
    }

    /// Deliver the settled state once after layout, as for a synchronous cache hit.
    pub fn take_status_change(&mut self) -> Option<AppAvatarLoadingStatus> {
        if self.status == self.reported {
            return None;
        }
        self.reported = self.status;
        Some(self.status)
    }

    pub fn clear_image(&mut self) {
        self.request.0 += 1;
        self.status = AppAvatarLoadingStatus::Idle;
        self.elapsed = Duration::ZERO;
        self.image = None;
    }

    pub fn begin_image(&mut self) -> AppAvatarRequest {
        self.clear_image();
        self.status = AppAvatarLoadingStatus::Loading;
        self.request
    }

    pub fn image_failed(&mut self, request: AppAvatarRequest) -> bool {
        if self.request != request || self.status != AppAvatarLoadingStatus::Loading {
            return false;
        }
        self.status = AppAvatarLoadingStatus::Error;
        true
    }

    pub fn image_loaded(
        &mut self,
        request: AppAvatarRequest,
        image: AppRgbaImage,
        cached: bool,
    ) -> Result<bool, ImageEditError> {
        if self.request != request || self.status != AppAvatarLoadingStatus::Loading {
            return Ok(false);
        }
        let AppRgbaImage {
            width,
            height,
            rgba,
        } = image;
        if width == 0 || height == 0 || width > u16::MAX.into() || height > u16::MAX.into() {
            self.image_failed(request);
            return Err(ImageEditError::InvalidDimensions);
        }
        if u64::from(width) * u64::from(height) * 4 != rgba.len() as u64 {
            self.image_failed(request);
            return Err(ImageEditError::InvalidBuffer);
        }
        self.image = Some(Widget::RasterImage {
            width: width as u16,
            height: height as u16,
            rgba: rgba.into(),
        });
        self.elapsed = if cached || self.reduce_motion {
            Self::FADE
        } else {
            Duration::ZERO
        };
        self.status = AppAvatarLoadingStatus::Loaded;
        Ok(true)
    }

    pub fn with_image(mut self, image: AppRgbaImage) -> Result<Self, ImageEditError> {
        let request = self.begin_image();
        self.image_loaded(request, image, true)?;
        Ok(self)
    }

    const FADE: Duration = Duration::from_millis(200);

    pub fn advance(&mut self, delta: Duration) {
        self.elapsed = self.elapsed.saturating_add(delta);
    }

    pub fn image_opacity(&self) -> f32 {
        if self.image.is_none() {
            return 0.;
        }
        if self.reduce_motion {
            return 1.;
        }
        AppMotionCurve::Cubic(0.2, 0., 0., 1.)
            .transform(self.elapsed.as_secs_f64() / Self::FADE.as_secs_f64()) as f32
    }

    pub fn initials(&self) -> Option<String> {
        self.initials.clone().or_else(|| {
            self.name
                .as_deref()
                .map(logo::name_initials)
                .filter(|s| !s.is_empty())
        })
    }

    pub fn side(&self) -> f32 {
        [32., 40., 56., 64., 72.][self.size as usize]
    }

    fn fallback(&self, key: &str, ink: ColorRole, room: f32) -> View {
        if self.status == AppAvatarLoadingStatus::Loading && self.elapsed < self.delay {
            return View::group(format!("{key}.waiting"), []).with_semantics_excluded();
        }
        if let Some(mut child) = self.child.clone() {
            match &mut child.widget {
                Widget::Text { color, .. }
                | Widget::Icon { color, .. }
                | Widget::VectorIcon { color, .. } => *color = ink,
                _ => {}
            }
            child.layout.max_width = Some(child.layout.max_width.unwrap_or(room).min(room));
            return child;
        }
        if let Some(text) = self.initials() {
            let (size, tracking) =
                [(12., 0.5), (14., 0.1), (22., 0.), (24., 0.), (28., 0.)][self.size as usize];
            return View::new(
                format!("{key}.letters"),
                Widget::Text {
                    text,
                    size,
                    color: ink,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 500.,
                line_height: Some(1.),
                letter_spacing: tracking,
                rtl: Some(self.rtl),
                platform_even_leading: true,
                ..Default::default()
            })
            .with_layout(Layout {
                height: Some(size),
                max_width: Some(room),
                rtl: self.rtl,
                ..Default::default()
            });
        }
        let size = self.side() * 0.6;
        View::new(
            format!("{key}.silhouette"),
            Widget::VectorIcon {
                icon: VectorIcon::AvatarSilhouette,
                size,
                alpha: 255,
                color: ink,
            },
        )
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Default::default()
        })
        .with_semantics_excluded()
    }

    pub fn view(&self, key: &str) -> View {
        let side = self.side();
        let radius = match self.shape {
            AppAvatarShape::Circle => side / 2.,
            AppAvatarShape::Square => [4., 8., 12., 12., 12.][self.size as usize],
        };
        let (fill, ink) = logo::palette(self.color, self.variant);
        let room = if self.variant == AppAvatarVariant::Outlined {
            side - 2.
        } else {
            side
        };
        let label = self.semantic_label.as_ref().or(self.name.as_ref());
        let mut content = if let Some(image @ Widget::RasterImage { width, height, .. }) =
            &self.image
        {
            let (w, h) = (f32::from(*width), f32::from(*height));
            let scale = (room / w).max(room / h);
            let picture = View::new(format!("{key}.image"), image.clone()).with_layout(Layout {
                width: Some(w * scale),
                height: Some(h * scale),
                absolute: Some(ui_core::AbsolutePosition {
                    left: (room - w * scale) / 2.,
                    top: (room - h * scale) / 2.,
                }),
                ..Default::default()
            });
            View::group(format!("{key}.crop"), [picture])
                .with_layout(Layout {
                    width: Some(room),
                    height: Some(room),
                    ..Default::default()
                })
                .with_hard_clip_rect()
                .with_opacity(self.image_opacity())
                .with_semantics_excluded()
        } else {
            self.fallback(key, ink, room)
        };
        if label.is_some() {
            content = content.with_semantics_excluded();
        }
        let panel = logo::tile_view(key, side, radius, self.variant, fill, content);
        let mut view = View::group(key, [panel]).with_layout(Layout {
            width: Some(side),
            height: Some(side),
            ..Default::default()
        });
        if let Some(label) = label {
            view = view.with_semantic_value(label.clone());
        }
        if matches!(
            self.status,
            AppAvatarLoadingStatus::Loading | AppAvatarLoadingStatus::Loaded
        ) {
            view = view.with_semantic_role(Role::Image);
        }
        view
    }
}
