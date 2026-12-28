//! Mobile navigation shares selection, rotation and opacity with the shell.
use super::*;
use crate::layouts::AppAdaptiveMasterDetailLayout;

impl AppAdaptiveNavigationView {
    pub(super) fn mobile_rail(
        &self,
        destinations: &[AppNavigationDestination],
        frame: AppNavigationFrame,
        x: f64,
        height: f64,
    ) -> View {
        // The clipped rail retains its full layout width during the handover.
        let full_width = if self.viewport.landscape || !self.reference_navigation_motion() {
            AppAdaptiveNavigationBar::MOBILE_RAIL_WIDTH.max(frame.sidebar_width)
        } else {
            AppAdaptiveMasterDetailLayout::default_master_width(self.viewport.window_width, true)
        };
        let safe_left = self.viewport.safe_left;
        let usable_width = (full_width - safe_left - self.viewport.safe_right).max(0.0);
        let available_height =
            (height - self.viewport.safe_top - self.viewport.safe_bottom).max(0.0);
        let row_height = 32.0 + 4.0 + self.viewport.measured_label_height + 12.0;
        let group_height = row_height * destinations.len() as f64;
        let top = 4.0 + (available_height - group_height).max(0.0) / 2.0;
        let mut rows = Vec::new();
        for (index, destination) in destinations.iter().enumerate() {
            rows.push(self.mobile_destination(destination, index, false, usable_width, row_height));
        }
        let group = place(
            View::group(format!("{}:rail:items", self.key), rows).with_navigation_group(),
            safe_left,
            top,
            usable_width,
            group_height,
        );
        let mut rail = place(
            View::new(format!("{}:rail:scroll", self.key), Widget::Scroll).with_children([group]),
            0.0,
            self.viewport.safe_top,
            full_width,
            available_height,
        );
        if self.viewport.rtl {
            rail = rail.with_translation((frame.sidebar_width - full_width) as f32, 0.0);
        }
        let surface = View::new(
            format!("{}:rail", self.key),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 0.0,
            },
        )
        .with_children([rail]);
        let surface = place(surface, 0., 0., full_width, height);
        place(
            View::group(format!("{}:rail:reveal", self.key), [surface]),
            x,
            0.,
            frame.sidebar_width,
            height,
        )
        .with_hard_clip_rect()
    }

    pub(super) fn mobile_bottom(
        &self,
        destinations: &[AppNavigationDestination],
        frame: AppNavigationFrame,
    ) -> View {
        let viewport = self.viewport;
        let full_height = AppAdaptiveNavigationBar::MOBILE_BAR_HEIGHT + viewport.safe_bottom;
        let presence = if self.reference_navigation_motion() {
            (1.0 - frame.handover_progress).clamp(0.0, 1.0)
        } else {
            self.bar_presence.channels().effects.value
        };
        let start_x = if self.floating { 4.0 } else { viewport.safe_left };
        let available = (viewport.width - viewport.safe_left - viewport.safe_right).max(0.0);
        let mut items = Vec::new();
        let (left, width, height) = if self.floating {
            let mut end = viewport.width - viewport.safe_right - 12.0;
            for action in self.quick_actions.iter().rev() {
                end -= 48.0;
                items.push(place(
                    View::new(format!("{}:floating:{}", self.key, action.key), Widget::Surface {
                        color: ColorRole::SurfaceContainerLow, radius: 24.0,
                    }).with_children([
                        hit_target(self.quick_action_key(&action.key), &action.label,
                            0.0, 0.0, 48.0, 48.0, None),
                        icon_slot(&action.icon, &format!("{}:action-icon:{}", self.key, action.key),
                            12.0, 12.0, 24.0, Some(ColorRole::Primary)),
                    ]),
                    end, 8.0, 48.0, 48.0,
                ));
                end -= 8.0;
            }
            let left = viewport.safe_left + 12.0;
            (left, (end - left).clamp(8.0, 8.0 + 48.0 * destinations.len() as f64), 56.0)
        } else {
            (0.0, viewport.width, full_height)
        };
        let cell_width = if self.floating { width - 8.0 } else { available } / destinations.len() as f64;
        let mut children = Vec::new();
        for (index, destination) in destinations.iter().enumerate() {
            let visual_index = if viewport.rtl {
                destinations.len() - 1 - index
            } else {
                index
            };
            let row = self.mobile_destination(
                destination,
                index,
                true,
                cell_width,
                if self.floating { height } else { AppAdaptiveNavigationBar::MOBILE_BAR_HEIGHT },
            );
            children.push(place(
                row,
                start_x + visual_index as f64 * cell_width,
                0.0,
                cell_width,
                if self.floating { height } else { AppAdaptiveNavigationBar::MOBILE_BAR_HEIGHT },
            ));
        }
        let mut surface = place(
            View::new(
                format!("{}:bottom:surface", self.key),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerLow,
                    radius: if self.floating { 28.0 } else { 0.0 },
                },
            )
            .with_children(children),
            left,
            frame.bottom_height - full_height + if self.floating { 4.0 } else { 0.0 },
            width,
            height,
        )
        .with_opacity((presence * 255.).round() as f32 / 255.);
        if frame.handover_progress > 0.0 {
            // Record the outgoing bar in its own opacity layer. Rotating
            // absolute coordinates would round the translation twice.
            surface.layout.absolute = Some(AbsolutePosition {
                left: 0.,
                top: (frame.bottom_height - viewport.height) as f32,
            });
            surface = surface
                .with_visual_offset(0., (viewport.height - full_height) as f32)
                .with_rotation(frame.bottom_rotation_radians, 0.0, full_height as f32);
        }
        items.push(surface);
        let mut container = place(
            View::group(format!("{}:bottom", self.key), items).with_navigation_group(),
            0.0,
            viewport.height - frame.bottom_height,
            viewport.width,
            frame.bottom_height,
        );
        if frame.handover_progress > 0.0 {
            container = container.with_input_excluded().with_semantics_excluded();
        }
        container
    }

    pub fn mobile_label_format(color_blend: Option<(ColorRole, f32)>) -> TextFormat {
        TextFormat {
            weight: 500.,
            line_height: Some(16. / 12.),
            letter_spacing: 0.5,
            platform_even_leading: true,
            color_blend,
            ..Default::default()
        }
    }

    fn mobile_destination(
        &self,
        destination: &AppNavigationDestination,
        index: usize,
        bottom: bool,
        width: f64,
        height: f64,
    ) -> View {
        let selected = index == self.selected;
        let motion = self.destination_motion.get(&destination.key);
        let progress = motion.map_or(if selected { 1.0 } else { 0.0 }, |motion| {
            motion.value.progress().value
        });
        let opacity = motion.map_or(if selected { 1.0 } else { 0.0 }, |motion| {
            motion.opacity.progress().value.clamp(0.0, 1.0)
        });
        let indicator_scale = if progress <= 0.0 {
            0.0
        } else {
            0.4 + 0.6 * material_emphasized(progress)
        };
        let indicator_width = (if bottom { 64.0_f64 } else { 56.0 }).min(width) * indicator_scale;
        let label_height = self.viewport.measured_label_height;
        let top = if bottom && self.floating { 12.0 } else if bottom {
            ((height - (32.0 + 4.0 + label_height)) / 2.0).max(0.0)
        } else {
            0.0
        };
        // The Material ink painter casts the two edges separately. Keeping
        // a rounded origin plus the original extent can change convexity
        // when an exactly tangent capsule is rotated.
        let left = ((width - indicator_width) * 0.5) as f32;
        let right = ((width + indicator_width) * 0.5) as f32;
        let indicator = place(
            View::new(
                format!(
                    "{}:{}:indicator:{}",
                    self.key,
                    if bottom { "bottom" } else { "mobile" },
                    destination.key
                ),
                Widget::Surface {
                    color: ColorRole::MobileNavigationSelection,
                    radius: 16.0,
                },
            ),
            f64::from(left),
            top,
            f64::from(right - left),
            32.0,
        )
        .with_opacity(opacity as f32)
        .with_semantics_excluded();
        let icon = if selected {
            &destination.selected_icon
        } else {
            &destination.icon
        };
        let icon_role = if opacity <= 0.0 {
            ColorRole::OnSurfaceVariant
        } else if opacity >= 1.0 {
            ColorRole::OnSecondaryContainer
        } else if selected {
            ColorRole::OnSecondaryContainer
        } else {
            ColorRole::OnSurfaceVariant
        };
        let icon_blend = if opacity > 0.0 && opacity < 1.0 {
            Some(if selected {
                (ColorRole::OnSurfaceVariant, (1.0 - opacity) as f32)
            } else {
                (ColorRole::OnSecondaryContainer, opacity as f32)
            })
        } else {
            None
        };
        let mut icon = icon_slot(
            icon,
            &format!(
                "{}:{}:icon:{}",
                self.key,
                if bottom { "bottom" } else { "mobile" },
                destination.key
            ),
            (width - 24.0) / 2.0,
            top + 4.0,
            24.0,
            Some(icon_role),
        );
        if let Some((role, weight)) = icon_blend {
            let mut format = icon.text_format.unwrap_or_default();
            format.color_blend = Some((role, weight));
            icon.text_format = Some(format);
        }
        let label_role = if !bottom {
            ColorRole::OnSurface
        } else if opacity <= 0.0 {
            ColorRole::OnSurfaceVariant
        } else if opacity >= 1.0 {
            ColorRole::OnSurface
        } else if selected {
            ColorRole::OnSurface
        } else {
            ColorRole::OnSurfaceVariant
        };
        let label_blend = if bottom && opacity > 0.0 && opacity < 1.0 {
            Some(if selected {
                (ColorRole::OnSurfaceVariant, (1.0 - opacity) as f32)
            } else {
                (ColorRole::OnSurface, opacity as f32)
            })
        } else {
            None
        };
        let label_width = destination.label_width.min(width);
        let label = text_node(
            format!(
                "{}:{}:label:{}",
                self.key,
                if bottom { "bottom" } else { "mobile" },
                destination.key
            ),
            &destination.label,
            12.0,
            label_role,
            // The centered rail paragraph removes the initial half tracking.
            (width - label_width) / 2.0
                - if bottom {
                    0.
                } else {
                    0.25 * self.viewport.text_scale
                },
            top + 36.0,
            label_width,
            label_height,
        )
        .with_text_format(Self::mobile_label_format(label_blend));
        let state_width = width.min(if bottom { 64.0 } else { 56.0 });
        let mut state = HitTargetStyle::new(
            if bottom {
                ColorRole::OnSurface
            } else {
                ColorRole::Primary
            },
            16.0,
            0.04,
            0.12,
            0.12,
        )
        .with_bounds(Bounds::new(
            ((width - state_width) / 2.0) as f32,
            top as f32,
            state_width as f32,
            32.0,
        ));
        if !bottom {
            state.focus_color = ColorRole::OnSurface;
        }
        let hit = hit_target(
            self.destination_key(&destination.key, bottom),
            &destination.label,
            0.0,
            0.0,
            width,
            height,
            Some(selected),
        )
        .with_hit_target_style(state);
        let row = View::group(
            format!(
                "{}:{}:row:{}",
                self.key,
                if bottom { "bottom" } else { "mobile" },
                destination.key
            ),
            if bottom && self.floating { vec![indicator, hit, icon] } else { vec![indicator, hit, icon, label] },
        );
        let row = row.with_clip_radii(CornerRadii::default());
        if bottom {
            row
        } else {
            place(row, 0.0, index as f64 * height, width, height)
        }
    }
}

fn material_emphasized(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let (mx, my) = (0.166666, 0.4);
    if t < mx {
        AppMotionCurve::Cubic(0.05 / mx, 0.0, 0.133333 / mx, 0.06 / my).transform(t / mx) * my
    } else {
        AppMotionCurve::Cubic(
            (0.208333 - mx) / (1.0 - mx),
            (0.82 - my) / (1.0 - my),
            (0.25 - mx) / (1.0 - mx),
            1.0,
        )
        .transform((t - mx) / (1.0 - mx))
            * (1.0 - my)
            + my
    }
}
