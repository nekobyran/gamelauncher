//! Aspect-preserving layout and optional fitted content, after
//! material_plus_ui 1.14.0 MPAspectRatio (MIT).
use crate::feedback::FeedbackSize;
use ui_core::{AbsolutePosition, CornerRadii, Layout, Size, View};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAspectFit {
    Cover,
    Contain,
    Fill,
    None,
    ScaleDown,
}

#[derive(Clone)]
enum Content {
    Layout(View),
    Fitted {
        view: View,
        natural: Size,
        fit: AppAspectFit,
    },
}

/// An empty preview reserves exactly as much room as a populated one.
#[derive(Clone)]
pub struct AppAspectRatio {
    ratio: f32,
    pub rounded: bool,
    pub size: FeedbackSize,
    content: Option<Content>,
}

impl Default for AppAspectRatio {
    fn default() -> Self {
        Self::new(1.)
    }
}

impl AppAspectRatio {
    pub fn new(ratio: f32) -> Self {
        assert!(
            ratio.is_finite() && ratio > 0.,
            "aspect ratio must be finite and positive"
        );
        Self {
            ratio,
            rounded: false,
            size: FeedbackSize::Md,
            content: None,
        }
    }

    /// The host child lays out under tight constraints, without a paint transform.
    pub fn with_child(mut self, child: View) -> Self {
        self.content = Some(Content::Layout(child));
        self
    }

    /// Use the child's unscaled layout size, not its size after fitting.
    pub fn fitted(mut self, fit: AppAspectFit, natural: Size, view: View) -> Self {
        assert!(
            natural.width.is_finite()
                && natural.height.is_finite()
                && natural.width >= 0.
                && natural.height >= 0.,
            "invalid natural size"
        );
        self.content = Some(Content::Fitted { view, natural, fit });
        self
    }

    pub fn dimensions(&self, available: Size) -> Size {
        self.constrained(Size::default(), available)
    }

    /// Match RenderAspectRatio when minimum constraints override the ratio.
    pub fn constrained(&self, min: Size, max: Size) -> Size {
        assert!(
            max.width.is_finite() || max.height.is_finite(),
            "one axis must be bounded"
        );
        let mut width = max.width.min(max.height * self.ratio);
        let mut height = width / self.ratio;
        if width < min.width {
            width = min.width;
            height = width / self.ratio;
        }
        if height < min.height {
            height = min.height;
            width = height * self.ratio;
        }
        Size::new(width.min(max.width), height.min(max.height))
    }

    pub fn view(&self, key: &str, available: Size) -> View {
        self.view_constrained(key, Size::default(), available)
    }

    pub fn view_constrained(&self, key: &str, min: Size, max: Size) -> View {
        let bounds = self.constrained(min, max);
        let container = |child: Option<View>| {
            View::group(key.to_owned(), child).with_layout(Layout {
                width: Some(bounds.width),
                height: Some(bounds.height),
                ..Default::default()
            })
        };
        let Some(content) = &self.content else {
            return container(None);
        };
        let size_child = |mut v: View, size: Size| {
            v.layout.width = Some(size.width);
            v.layout.height = Some(size.height);
            v.layout.absolute = Some(AbsolutePosition { left: 0., top: 0. });
            v
        };
        let held = match content {
            Content::Layout(view) => size_child(view.clone(), bounds),
            Content::Fitted { view, natural, fit } => {
                if bounds.width == 0.
                    || bounds.height == 0.
                    || natural.width == 0.
                    || natural.height == 0.
                {
                    return container(None);
                }
                let sx = bounds.width / natural.width;
                let sy = bounds.height / natural.height;
                let uniform = match fit {
                    AppAspectFit::Cover => sx.max(sy),
                    AppAspectFit::Contain => sx.min(sy),
                    AppAspectFit::None | AppAspectFit::Fill => 1.,
                    AppAspectFit::ScaleDown => sx.min(sy).min(1.),
                };
                let (x, y) = if *fit == AppAspectFit::Fill {
                    (sx, sy)
                } else {
                    (uniform, uniform)
                };
                // Scale a separate group so transforms on the child survive.
                View::group(format!("{key}.fit"), [size_child(view.clone(), *natural)])
                    .with_layout(Layout {
                        width: Some(natural.width),
                        height: Some(natural.height),
                        absolute: Some(AbsolutePosition {
                            left: (bounds.width - natural.width * x) * 0.5,
                            top: (bounds.height - natural.height * y) * 0.5,
                        }),
                        ..Default::default()
                    })
                    .with_scale(x, y, 0., 0.)
            }
        };
        let frame = container(Some(held));
        if !self.rounded {
            return frame.with_hard_clip_rect();
        }
        let r = match self.size {
            FeedbackSize::Xs => 4.,
            FeedbackSize::Sm => 8.,
            FeedbackSize::Md | FeedbackSize::Lg => 12.,
            FeedbackSize::Xl => 28.,
        };
        frame.with_clip_radii(CornerRadii {
            top_left: r,
            top_right: r,
            bottom_left: r,
            bottom_right: r,
        })
    }
}
