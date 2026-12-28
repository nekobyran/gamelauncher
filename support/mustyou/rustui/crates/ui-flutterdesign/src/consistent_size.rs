use ui_core::{ButtonStyle, ButtonVisual, ColorRole, Key, Size, View, Widget};

/// Sizes selected content in rendered pixels using the current window scale.
/// Recreate the metrics with the new window ratio when its DPI changes.
/// The theme applies text scaling independently of the pixel conversion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppConsistentSize {
    device_pixel_ratio: f64,
}

impl Default for AppConsistentSize {
    fn default() -> Self {
        Self {
            device_pixel_ratio: 1.0,
        }
    }
}

impl AppConsistentSize {
    pub fn new(device_pixel_ratio: f64) -> Option<Self> {
        (device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0)
            .then_some(Self { device_pixel_ratio })
    }

    pub(crate) fn device_pixel_ratio(self) -> f64 {
        self.device_pixel_ratio
    }

    pub fn logical(self, pixels: f32) -> f32 {
        (f64::from(pixels) / self.device_pixel_ratio) as f32
    }

    pub fn logical_size(self, pixels: Size) -> Size {
        Size::new(self.logical(pixels.width), self.logical(pixels.height))
    }

    /// Convert a compact navigation group authored in reference pixels.
    /// The enclosing viewport, scrolling and available width stay in logical
    /// units. Text scaling is applied by the theme after layout conversion.
    pub fn navigation_group(self, mut group: View) -> View {
        if self.device_pixel_ratio != 1.0 {
            self.convert_navigation_node(&mut group);
        }
        group
    }

    fn convert_navigation_node(self, node: &mut View) {
        let logical = |value| self.logical(value);
        let layout = &mut node.layout;
        layout.width = layout.width.map(logical);
        layout.height = layout.height.map(logical);
        layout.min_height = logical(layout.min_height);
        layout.padding = logical(layout.padding);
        layout.gap = logical(layout.gap);
        match &mut node.widget {
            Widget::Text { size, .. }
            | Widget::Icon { size, .. }
            | Widget::VectorIcon { size, .. } => *size = logical(*size),
            Widget::Surface { radius, .. } => *radius = logical(*radius),
            _ => {}
        }
        if let Some(style) = &mut node.hit_target_style {
            style.radius = logical(style.radius);
        }
        if let Some(border) = &mut node.surface_border {
            border.width = logical(border.width);
        }
        if let Some(format) = &mut node.text_format {
            format.font_size = format.font_size.map(logical);
            format.letter_spacing = logical(format.letter_spacing);
            // Keep fractional baselines until rasterization. Rounding a logical
            // baseline before applying a monitor scale shifts identical labels.
            format.platform_even_leading = false;
        }
        for child in &mut node.children {
            self.convert_navigation_node(child);
        }
    }

    /// Requests pixel dimensions within the parent layout's constraints.
    /// Aligns the positioned origin to the pixel grid. An omitted dimension
    /// keeps the child's existing sizing behavior.
    pub fn view(self, mut child: View, width_px: Option<f32>, height_px: Option<f32>) -> View {
        if width_px.is_some() || height_px.is_some() {
            child.layout.pixel_aligned_dpr = Some(self.device_pixel_ratio);
        }
        if let Some(width) = width_px {
            child.layout.width = Some(self.logical(width));
        }
        if let Some(height) = height_px {
            child.layout.height = Some(self.logical(height));
        }
        child
    }

    pub fn title(self, key: impl Into<Key>, text: impl Into<String>, text_px: f32) -> View {
        View::new(
            key,
            Widget::Text {
                text: text.into(),
                size: self.logical(text_px),
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
    }

    /// The painted button stays at the requested size. Its layout and hit area
    /// keep the Material padded touch target of at least 48 logical units.
    pub fn button(
        self,
        key: impl Into<Key>,
        label: impl Into<String>,
        style: ButtonStyle,
        size_px: Size,
        text_px: f32,
    ) -> View {
        let visual = self.logical_size(size_px);
        let mut view = View::button(key, label, style).with_button_visual(ButtonVisual {
            leading_bias: 0.0,
            size: visual,
            label_size: self.logical(text_px),
            outline_width: self.logical(1.0),
            device_pixel_ratio: self.device_pixel_ratio,
        });
        view.layout.width = Some(visual.width.max(48.0));
        view.layout.height = Some(visual.height.max(48.0));
        view
    }
}
