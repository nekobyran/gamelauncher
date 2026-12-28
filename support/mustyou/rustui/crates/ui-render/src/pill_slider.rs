//! Shared pill track, ticks and fitted thumb label for retained and immediate sliders.
use crate::{Affine, Color, Point, Rect, Scene, Size, TextStyle};

#[derive(Clone, Debug)]
pub struct SliderColors {
    pub active: Color,
    pub inactive: Color,
    pub outline: Color,
    pub thumb: Color,
    pub thumb_text: Color,
    /// Already resolved for enabled/disabled state.
    pub tick: Color,
    pub overlay: Color,
}

pub struct PillSlider {
    pub track_height: f64,
    pub outline_width: f64,
    pub unit: f32,
    pub label_size: f32,
    pub tracking: f32,
    pub fraction: f64,
    pub divisions: Option<u32>,
    pub rtl: bool,
    pub highlighted: bool,
}

impl PillSlider {
    pub fn geometry(track_height: f64, bounds: Rect) -> (f64, f64, f64, f64) {
        let height = track_height
            .min(bounds.height())
            .min(bounds.width())
            .max(0.0);
        let radius = height * 0.5;
        (
            height,
            radius,
            bounds.x0 + radius + 2.0,
            (bounds.width() - height - 4.0).max(1.0),
        )
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &SliderColors,
        text: &str,
        measure: &mut dyn FnMut(&str, TextStyle) -> Size,
    ) {
        // Flutter paints the thumb and its paragraph in the slider's local
        // canvas. Keep glyph offsets small until the final device transform.
        let local = Rect::from_origin_size(Point::ZERO, bounds.size());
        let (height, radius, start, span) = Self::geometry(self.track_height, local);
        if height <= 0.0 || local.width() <= 0.0 {
            return;
        }
        scene.push_transform(Affine::translate(bounds.origin().to_vec2()));
        let bounds = local;
        let y = bounds.height() / 2.0;
        let track = Rect::new(bounds.x0, y - radius, bounds.x1, y + radius);
        // AppSlider paints only the active portion. The unpainted tail
        // remains part of the full pointer target.
        let fraction = self.fraction;
        let position = if self.rtl { 1.0 - fraction } else { fraction };
        let thumb_x = start + span * position;
        let active = if self.rtl {
            Rect::new(thumb_x, track.y0, track.x1, track.y1)
        } else {
            Rect::new(track.x0, track.y0, thumb_x, track.y1)
        };
        scene.fill_rounded_rect(active, radius, colors.active.clone());
        if let Some(count) = self.divisions.filter(|&n| n > 1) {
            let tick_radius = f64::from(2.0 * self.unit);
            let tick = colors.tick;
            for index in 1..count {
                let x = start + span * index as f64 / count as f64;
                if (self.rtl && x > thumb_x) || (!self.rtl && x < thumb_x) {
                    scene.fill_circle(Point::new(x, y), tick_radius, tick);
                }
            }
        }
        if self.highlighted {
            scene.fill_circle(
                Point::new(thumb_x, y),
                (radius - f64::from(self.unit)).max(0.0),
                colors.overlay.clone(),
            );
        }
        scene.fill_circle(Point::new(thumb_x, y), radius, colors.outline.clone());
        let inner_radius = (radius - self.outline_width).max(0.0);
        scene.fill_circle(Point::new(thumb_x, y), inner_radius, colors.thumb.clone());
        let base_size = self.label_size;
        let mut style = TextStyle {
            size: base_size,
            weight: 700.0,
            letter_spacing: self.tracking,
            line_height: Some(1.0),
        };
        let size = measure(text, style);
        let diameter = height;
        let unit = f64::from(self.unit);
        // Flutter 的 TextPainter 段落行高按逻辑坐标取整，而不是按物理像素取整。
        let line_height = size.height.round();
        let scale = 1.0_f64
            .min(diameter * 0.75 / size.width.max(unit))
            .min(diameter * 0.45 / line_height.max(unit));
        // Match TextPainter's double precision fit. Casting the multiplier
        // before the product can cross a half-pixel font hinting boundary.
        style.size = (f64::from(base_size) * scale) as f32;
        let fitted = measure(text, style);
        scene.styled_text_with_platform_proportional_leading(
            Point::new(
                thumb_x - fitted.width / 2.0,
                y - fitted.height.round() / 2.0,
            ),
            text,
            style,
            colors.thumb_text.clone(),
        );
        scene.pop_transform();
    }
}
