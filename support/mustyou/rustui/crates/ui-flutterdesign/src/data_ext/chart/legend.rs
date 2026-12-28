use super::*;
use ui_render::{CpuRenderer, TextStyle};

fn label(size: f32) -> TextStyle {
    TextStyle {
        size,
        weight: 500.,
        line_height: Some(16. / size),
        letter_spacing: 0.5,
    }
}

impl AppChart {
    fn legend_slots(&self, width: f64, font: &mut CpuRenderer) -> Vec<Rect> {
        let mut slots = Vec::new();
        let mut first = 0;
        let mut x = 0.;
        let mut y = 12.;
        for row in &self.data {
            let w =
                (16. + f64::from(font.measure_styled_text(&row.name, label(12.)).width)).min(width);
            if x > 0. && x + w > width {
                center(&mut slots[first..], width);
                y += 20.;
                x = 0.;
                first = slots.len();
            }
            slots.push(Rect::new(x, y, x + w, y + 16.));
            x += w + 16.;
        }
        center(&mut slots[first..], width);
        slots
    }

    /// Use with paint_legend when hosting a chart in a custom painter.
    pub fn measured_view(
        &self,
        base: &str,
        width: f32,
        height: f32,
        font: &mut CpuRenderer,
    ) -> View {
        let mut view = self.view(base, width, height);
        if self.data.len() == 1 && !matches!(self.kind, AppPlotKind::Heatmap | AppPlotKind::Pie) {
            view.children
                .retain(|child| child.key != format!("{base}.legend"));
            return view;
        }
        let Some(legend) = view
            .children
            .iter_mut()
            .find(|v| v.key == format!("{base}.legend"))
        else {
            return view;
        };
        let mut targets = Vec::new();
        let mut h = 28.;
        if self.kind != AppPlotKind::Heatmap {
            for (i, r) in self
                .legend_slots(width.into(), font)
                .into_iter()
                .enumerate()
            {
                h = r.y1 as f32;
                targets.push(
                    View::new(
                        format!("{base}.legend.{i}"),
                        Widget::HitTarget {
                            label: self.data[i].name.clone(),
                        },
                    )
                    .with_hit_target_style(
                        ui_core::model::HitTargetStyle::new(
                            ui_core::ColorRole::Primary,
                            4.,
                            0.,
                            0.,
                            0.1,
                        )
                        .with_keyboard_focus_only(),
                    )
                    .with_semantic_selected(self.visible[i])
                    .with_layout(Layout {
                        absolute: Some(ui_core::AbsolutePosition {
                            left: r.x0 as f32,
                            top: r.y0 as f32,
                        }),
                        width: Some(r.width() as f32),
                        height: Some(16.),
                        ..Default::default()
                    }),
                );
            }
        }
        legend.children = targets;
        legend.layout = Layout {
            width: Some(width),
            height: Some(h),
            ..Default::default()
        };
        view
    }

    pub fn paint_legend(
        &self,
        scene: &mut Scene,
        origin: Point,
        width: f64,
        font: &mut CpuRenderer,
    ) {
        if self.kind == AppPlotKind::Heatmap {
            let Some((_, first)) = self.marks().next() else {
                return;
            };
            let (low, high) = self
                .marks()
                .fold((first, first), |(a, b), (_, v)| (a.min(v), b.max(v)));
            let style = label(11.);
            let left = low.to_string();
            let right = high.to_string();
            let a = f64::from(font.measure_styled_text(&left, style).width);
            let b = f64::from(font.measure_styled_text(&right, style).width);
            let x = origin.x + (width - a - b - 136.) / 2.;
            let y = origin.y + 12.;
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(x, y),
                &left,
                style,
                None,
                ui_render::TextDirection::Auto,
                self.on_surface_variant,
            );
            for (i, &ink) in self.ramp.iter().enumerate() {
                let start = x + a + 8. + i as f64 * 24.;
                let r = Rect::new(start, y + 2., start + 24., y + 14.);
                let radii = match i {
                    0 => [4., 0., 0., 4.],
                    4 => [0., 4., 4., 0.],
                    _ => [0.; 4],
                };
                scene.fill_path(ui_render::Path::rounded_rect_corners(r, radii), ink);
            }
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(x + a + 136., y),
                &right,
                style,
                None,
                ui_render::TextDirection::Auto,
                self.on_surface_variant,
            );
        } else if self.kind == AppPlotKind::Pie
            || (self.data.len() > 1
                && !matches!(
                    self.kind,
                    AppPlotKind::Gauge { .. } | AppPlotKind::Sparkline
                ))
        {
            for (i, r) in self.legend_slots(width, font).into_iter().enumerate() {
                let pos = origin + r.origin().to_vec2();
                if !self.visible[i] {
                    scene.push_opacity(0.38);
                }
                scene.fill_circle(Point::new(pos.x + 5., pos.y + 8.), 5., self.data[i].color);
                scene.styled_text_in_direction_with_platform_even_leading(
                    Point::new(pos.x + 16., pos.y),
                    &self.data[i].name,
                    label(12.),
                    None,
                    ui_render::TextDirection::Auto,
                    self.on_surface_variant,
                );
                if !self.visible[i] {
                    scene.pop_opacity();
                }
            }
        }
    }
}

fn center(items: &mut [Rect], width: f64) {
    if let Some(last) = items.last() {
        let shift = (width - last.x1) * 0.5;
        for item in items {
            item.x0 += shift;
            item.x1 += shift;
        }
    }
}
