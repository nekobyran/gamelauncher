use super::*;
use ui_core::motion::{
    EFFECTS_DAMPING, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON, STANDARD_EFFECTS_STIFFNESS,
    STANDARD_SPATIAL_DAMPING, STANDARD_SPATIAL_STIFFNESS, sample_spring,
};

/// 设置开关按稳定 key 保存动画状态。新 key 首次显示为当前值的稳态。
/// 位移和颜色使用独立的空间与效果弹簧。旧定时曲线仅用于参考采集。
/// https://github.com/flutter/flutter/blob/abaf9c523780a608bd46686fd5e53740a07077f8/packages/flutter/lib/src/material/switch.dart
#[derive(Debug, Default)]
pub struct SettingsSwitchMotion {
    switches: std::collections::HashMap<String, SettingsSwitchState>,
    reference_motion: bool,
    flutter_design_reference: bool,
}

/// Stable-key animation state for any application switch.
pub type AppSwitchMotion = SettingsSwitchMotion;

#[derive(Debug, Clone, Copy)]
struct SettingsSwitchState {
    progress: f64,
    target: bool,
    curve_forward: bool,
    from: f64,
    dragging: bool,
    physical: bool,
    velocity: f64,
    color: f64,
    color_velocity: f64,
}

impl SettingsSwitchState {
    fn settled(checked: bool) -> Self {
        let endpoint = if checked { 1.0 } else { 0.0 };
        Self {
            progress: endpoint,
            target: checked,
            curve_forward: checked,
            from: endpoint,
            dragging: false,
            physical: false,
            velocity: 0.0,
            color: endpoint,
            color_velocity: 0.0,
        }
    }

    fn dragged(checked: bool, fraction: f64) -> Self {
        Self {
            from: fraction,
            dragging: true,
            ..Self::settled(checked)
        }
    }

    fn position(self) -> f64 {
        if self.dragging {
            return self.from;
        }
        if self.physical {
            return self.progress;
        }
        let t = if self.target {
            self.progress
        } else {
            1.0 - self.progress
        };
        let end = if self.target { 1.0 } else { 0.0 };
        self.from + (end - self.from) * flutter_cubic(t, 0.2, 0.85, 0.24, 1.08)
    }

    fn visual_progress(self, reference_motion: bool) -> (f64, f64) {
        let raw = self.progress;
        let position = if self.dragging || !reference_motion {
            self.position()
        } else if self.curve_forward {
            flutter_cubic(raw, 0.175, 0.885, 0.32, 1.275)
        } else {
            1.0 - flutter_cubic(1.0 - raw, 0.175, 0.885, 0.32, 1.275)
        };
        let color_progress = if self.physical {
            self.color.clamp(0.0, 1.0)
        } else if self.dragging || !reference_motion {
            position.clamp(0.0, 1.0)
        } else if self.curve_forward {
            flutter_cubic(raw, 0.0, 0.0, 0.58, 1.0)
        } else {
            flutter_cubic(raw, 0.42, 0.0, 1.0, 1.0)
        };

        (position, color_progress)
    }

    fn moving(self) -> bool {
        let target = if self.target { 1.0 } else { 0.0 };
        self.progress != target
            || (self.physical
                && (self.velocity != 0.0 || self.color != target || self.color_velocity != 0.0))
    }

    fn step(&mut self, seconds: f64) {
        let target = if self.target { 1.0 } else { 0.0 };
        for (position, velocity, stiffness, damping) in [
            (
                &mut self.progress,
                &mut self.velocity,
                STANDARD_SPATIAL_STIFFNESS,
                STANDARD_SPATIAL_DAMPING,
            ),
            (
                &mut self.color,
                &mut self.color_velocity,
                STANDARD_EFFECTS_STIFFNESS,
                EFFECTS_DAMPING,
            ),
        ] {
            let (value, rate) =
                sample_spring(*position, target, *velocity, stiffness, damping, seconds);
            if (value - target).abs() <= MOTION_DISTANCE_EPSILON
                && rate.abs() <= MOTION_VELOCITY_EPSILON
            {
                *position = target;
                *velocity = 0.0;
            } else {
                *position = value;
                *velocity = rate;
            }
        }
    }
}

impl SettingsSwitchMotion {
    /// Original FlutterDesign 420 ms overshooting cubic, distinct from the
    /// Flutter Material switch reference selected by set_reference_motion.
    pub fn flutter_design_reference() -> Self {
        Self {
            flutter_design_reference: true,
            ..Self::default()
        }
    }

    /// The DOM consumes the same frame as the native painter. Position
    /// may overshoot, while the color fraction is always in range.
    #[cfg(target_arch = "wasm32")]
    pub fn dom_progress(&self, key: &str) -> Option<(f64, f64)> {
        self.switches
            .get(key)
            .map(|state| state.visual_progress(self.reference_motion))
    }

    /// Advance every mounted control, including the one that finishes this frame.
    pub fn update_nodes<N: Borrow<NodeSnapshot>>(
        &mut self,
        nodes: &[N],
        elapsed: std::time::Duration,
        reduced: bool,
    ) -> bool {
        let nodes: Vec<&NodeSnapshot> = nodes.iter().map(Borrow::borrow).collect();
        self.switches.retain(|key, _| {
            nodes
                .iter()
                .any(|node| node.key == *key && matches!(node.widget, Widget::AppSwitch { .. }))
        });
        let mut running = false;
        for node in nodes {
            if let Widget::AppSwitch { checked, .. } = &node.widget {
                if let Some(fraction) = node.switch_drag_fraction {
                    self.switches.insert(
                        node.key.clone(),
                        SettingsSwitchState::dragged(*checked, fraction),
                    );
                } else {
                    running |= self.update(&node.key, *checked, elapsed, reduced);
                }
            }
        }
        running
    }

    /// Call before routing pointer motion so a new drag can take over an
    /// in-flight toggle without jumping to the requested endpoint.
    pub fn sync_drag_origin(&self, tree: &mut ui_core::UiTree) {
        tree.sync_pending_switch(|key| self.switches.get(key).map(|state| state.position()));
    }

    /// Select the Flutter Material reference timing between animations.
    pub fn set_reference_motion(&mut self, reference: bool) -> bool {
        if self
            .switches
            .values()
            .any(|state| state.dragging || state.moving())
        {
            return false;
        }
        for state in self.switches.values_mut() {
            *state = SettingsSwitchState::settled(state.target);
        }
        self.flutter_design_reference = false;
        self.reference_motion = reference;
        true
    }

    /// 每帧对可见开关调用一次。返回 true 表示该开关还需要下一帧。
    /// 目标变化当帧不消耗 elapsed，完成帧仍须由宿主绘制。
    pub fn update(
        &mut self,
        key: &str,
        checked: bool,
        elapsed: std::time::Duration,
        reduced: bool,
    ) -> bool {
        let Some(state) = self.switches.get_mut(key) else {
            self.switches
                .insert(key.to_owned(), SettingsSwitchState::settled(checked));
            return false;
        };
        let target = if checked { 1.0 } else { 0.0 };
        if reduced {
            *state = SettingsSwitchState::settled(checked);
            return false;
        }
        if !self.reference_motion && !self.flutter_design_reference {
            let changed = state.dragging || state.target != checked;
            if state.dragging {
                state.progress = state.from;
                state.color = state.from;
                state.dragging = false;
            }
            state.physical = true;
            state.target = checked;
            if !changed && state.moving() {
                state.step(elapsed.as_secs_f64());
            }
            return state.moving();
        }
        state.physical = false;
        if state.dragging || state.target != checked {
            if !self.reference_motion || state.dragging {
                // AppSwitch starts each reversal at its current visual position.
                state.from = state.position();
                state.dragging = false;
                state.progress = if state.from == target {
                    target
                } else {
                    1.0 - target
                };
                state.curve_forward = checked;
            } else if state.progress == 0.0 || state.progress == 1.0 {
                state.curve_forward = checked;
            }
            state.target = checked;
            // elapsed 属于上一帧，不能计入刚刚改变的目标。
            return state.progress != target;
        }
        // Flutter's reference controller evaluates the elapsed time once per
        // sample. Accumulating tenths in binary can miss the exact endpoint
        // and leave the pressed thumb tint on the last frame.
        if self.reference_motion {
            let total = 300_000_000.;
            let nanos = (state.progress * total).round();
            let step = elapsed.as_nanos() as f64;
            state.progress = if checked {
                (nanos + step).min(total)
            } else {
                (nanos - step).max(0.)
            } / total;
            return state.progress != target;
        }
        let step = elapsed.as_secs_f64() / 0.42;
        state.progress = if checked {
            (state.progress + step).min(1.0)
        } else {
            (state.progress - step).max(0.0)
        };
        state.progress != target
    }

    /// 宿主在对应节点的自定义绘制回调中调用，其他节点仍走原绘制流程。
    pub fn paint(
        &self,
        scene: &mut Scene,
        node: &NodeSnapshot,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) {
        self.paint_control(scene, node, theme, font);
    }

    /// Standard and labeled switches share one controller and track renderer.
    pub fn paint_control(
        &self,
        scene: &mut Scene,
        node: &NodeSnapshot,
        theme: &Theme,
        _font: &mut CpuRenderer,
    ) {
        self.paint_impl(scene, node, theme, node.switch_track_scale);
    }

    #[cfg(feature = "official-reference")]
    pub(crate) fn paint_standard(&self, scene: &mut Scene, node: &NodeSnapshot, theme: &Theme) {
        let Widget::AppSwitch { checked, .. } = node.widget else {
            return;
        };
        let state = self
            .switches
            .get(&node.key)
            .copied()
            .unwrap_or_else(|| SettingsSwitchState::settled(checked));
        let (left, top, _) =
            node.switch_layout
                .track(node.bounds, node.rtl, node.switch_track_scale);
        let origin = Point::new(
            f64::from(node.bounds.x) + left,
            f64::from(node.bounds.y) + top,
        );
        paint_settings_switch_transition(
            scene,
            node,
            theme,
            state,
            SwitchPaint::ReferencePlain,
            origin,
            None,
        );
    }

    /// Draw a fitted settings row using the host's explicit logical unit.
    pub fn paint_with_visual_scale(
        &self,
        scene: &mut Scene,
        node: &NodeSnapshot,
        theme: &Theme,
        _font: &mut CpuRenderer,
        visual_scale: f64,
    ) {
        self.paint_impl(scene, node, theme, Some(visual_scale as f32 * 42.0 / 52.0));
    }

    fn paint_impl(&self, scene: &mut Scene, node: &NodeSnapshot, theme: &Theme, fit: Option<f32>) {
        let Widget::AppSwitch { checked, .. } = &node.widget else {
            return;
        };
        let bounds = rect(node.bounds);
        if !node.disabled
            && let Some(progress) = node.button_hover_progress
        {
            // The settings row is an InkWell independent of the thumb's own overlay.
            let hover = if theme.config.reduce_motion {
                u8::from(node.hovered) as f32
            } else {
                progress
            };
            let ink = theme.color(ColorRole::Ink);
            // The tile owns keyboard focus. The fitted switch is excluded
            // from focus traversal and must not also draw a thumb halo.
            if node.keyboard_focused {
                let focus = ink.with_alpha(31.0 / 255.0);
                scene.fill_rounded_rect(bounds, 0.0, switch_layer(node, focus));
            }
            if hover > 0.0 {
                // Material clips its ink features to the surface before drawing
                // the rectangular highlight, including fractional outer edges.
                let highlight = ink.with_alpha((10.0 * hover).round() / 255.0);
                // Precompose only when the actual scene confirms a uniform
                // opaque destination. An existing focus layer, image, shadow
                // or unrecognized backdrop must still be composited in order.
                let highlight = scene
                    .solid_background(bounds)
                    .map_or(highlight, |surface| highlight.layer_on_opaque(surface));
                scene.push_clip(bounds);
                scene.fill_rounded_rect(bounds, 0.0, highlight);
                scene.pop_clip();
            }
        }
        let (start, top, scale) = node.switch_layout.track(node.bounds, node.rtl, fit);
        let fitted = fit.is_some() && !node.switch_layout.touch;
        let origin = Point::new(bounds.x0 + start, bounds.y0 + top);
        let background = if node.disabled && !self.reference_motion {
            match (node.surface_srgba, node.surface_color) {
                (Some(rgba), _) => Some(Color::from_srgba(rgba)),
                (_, Some([r, g, b, a])) => Some(Color::rgba(r, g, b, a)),
                _ => scene
                    .solid_background(bounds.inflate(1.0, 1.0))
                    .or_else(|| {
                        // Desktop AppSettingsSwitchListTile places the fitted switch on
                        // the opaque settings card. Resolve its disabled track against
                        // that known surface so byte renderers match Skia's compositing.
                        (fitted && node.switch_track_scale.is_some_and(|scale| scale < 1.0))
                            .then(|| theme.color(ColorRole::SurfaceContainerHigh))
                    }),
            }
        } else {
            None
        };
        // RenderFittedBox scales around the offset of its 42 × 26 slot.
        // The child still paints at that offset, not at the canvas origin.
        let slot = if fitted {
            let boundary = Point::new(
                f64::from(node.paint_origin.0),
                f64::from(node.paint_origin.1),
            );
            let local = Point::new(
                origin.x - boundary.x + f64::from(node.local_x_residual),
                origin.y - boundary.y + f64::from(node.local_y_residual),
            );
            let offset = Point::new(local.x, local.y + 16.0 * scale - 13.0 * scale * 52.0 / 42.0);
            scene.push_transform(Affine::translate(boundary.to_vec2()));
            scene.push_transform(
                Affine::translate(local.to_vec2())
                    * Affine::scale(scale)
                    * Affine::translate(-offset.to_vec2()),
            );
            offset
        } else {
            origin
        };
        let state = self.switches.get(&node.key).copied().unwrap_or_else(|| {
            node.switch_drag_fraction.map_or_else(
                || SettingsSwitchState::settled(*checked),
                |fraction| SettingsSwitchState::dragged(*checked, fraction),
            )
        });
        paint_settings_switch_transition(
            scene,
            node,
            theme,
            state,
            if self.reference_motion {
                SwitchPaint::ReferenceIcons
            } else {
                SwitchPaint::App
            },
            slot,
            background,
        );
        if fitted {
            scene.pop_transform();
            scene.pop_transform();
        }
    }
}

/// Compatibility entry point. The legacy iconless renderer is no longer selectable.
pub fn paint_switch(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    _thumb_icons: bool,
) {
    AppSwitchMotion::default().paint_control(scene, node, theme, font);
}

/// 提取 Flutter 3.47.8 Material Icons 的 check_rounded 轮廓并缩放至 16dp。
/// 来源和 CC BY 4.0 许可见 assets/MaterialIcons-NOTICE.txt。
fn paint_settings_check(scene: &mut Scene, center: Point, color: Color) {
    let point = |x: f64, y: f64| (center.x - 8.0 + x / 32.0, center.y + 8.0 - y / 32.0);
    let mut path = RenderPath::new();
    path.move_to(point(192.0, 167.0));
    path.line_to(point(118.0, 241.0));
    path.curve_to(point(110.0, 249.0), point(96.0, 249.0), point(88.0, 241.0));
    path.curve_to(point(80.0, 233.0), point(80.0, 219.0), point(88.0, 211.0));
    path.line_to(point(177.0, 122.0));
    path.curve_to(
        point(185.0, 113.0),
        point(199.0, 113.0),
        point(207.0, 122.0),
    );
    path.line_to(point(433.0, 348.0));
    path.curve_to(
        point(441.0, 356.0),
        point(441.0, 369.0),
        point(433.0, 378.0),
    );
    path.curve_to(
        point(425.0, 386.0),
        point(411.0, 386.0),
        point(403.0, 378.0),
    );
    path.line_to(point(192.0, 167.0));
    path.close_path();
    scene.fill_path(path, color);
}

// Resolve a state layer only when the host specifies the actual opaque
// material under this switch. Otherwise retain alpha for images and acrylic.
fn switch_layer(node: &NodeSnapshot, color: Color) -> Color {
    let background = match (node.surface_srgba, node.surface_color) {
        (Some(rgba), _) if rgba[3] == 1.0 => Color::from_srgba(rgba),
        (_, Some([r, g, b, 255])) => Color::rgb(r, g, b),
        _ => return color,
    };
    color.layer_on_opaque(background)
}

#[derive(Clone, Copy, PartialEq)]
enum SwitchPaint {
    App,
    ReferenceIcons,
    #[cfg(feature = "official-reference")]
    ReferencePlain,
}

fn paint_settings_switch_transition(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    state: SettingsSwitchState,
    style: SwitchPaint,
    origin: Point,
    background: Option<Color>,
) {
    let reference_motion = style != SwitchPaint::App;
    let plain = !matches!(style, SwitchPaint::App | SwitchPaint::ReferenceIcons);
    let x = origin.x;
    let y = origin.y + 16.0;
    let track = Rect::new(x, y - 16.0, x + 52.0, y + 16.0);
    let primary = theme.color(ColorRole::Primary);
    let on_surface = theme.color(ColorRole::OnSurface);
    let highest = theme.color(ColorRole::SurfaceContainerHighest);
    let thumb_focused = node.keyboard_focused && node.switch_track_scale.is_none();
    let pressed = if reference_motion {
        node.pressed
    } else {
        node.switch_track_pressed
    };
    let hovered = if reference_motion {
        node.hovered
    } else {
        node.switch_track_hovered
    };
    let active = !node.disabled && (hovered || pressed || thumb_focused);

    let (position, color_progress) = state.visual_progress(reference_motion);

    let disabled_alpha = if reference_motion { 31.0 / 255.0 } else { 0.12 };
    let inactive_track = if node.disabled {
        highest.with_alpha(disabled_alpha)
    } else {
        highest
    };
    let active_track = if node.disabled {
        on_surface.with_alpha(disabled_alpha)
    } else {
        primary
    };
    let track_color = settings_switch_color_lerp(inactive_track, active_track, color_progress);
    let inactive_outline = if node.disabled {
        on_surface.with_alpha(disabled_alpha)
    } else {
        theme.color(ColorRole::Outline)
    };
    let outline =
        settings_switch_color_lerp(inactive_outline, Color::rgba(0, 0, 0, 0), color_progress);
    // Flutter 3.47.8 BoxDecoration insets the background by half of an
    // opaque inside border. A transparent border leaves the full fill visible.
    let fill_bounds = if !cfg!(windows) && !reference_motion && outline.to_rgba8()[3] == 255 {
        track.inset(-1.0)
    } else {
        track
    };
    let track_color = if let Some(surface) = background {
        track_color.with_alpha_over(disabled_alpha, surface)
    } else {
        track_color
    };
    scene.fill_rounded_rect(fill_bounds, 16.0, track_color);
    if reference_motion || cfg!(windows) {
        scene.stroke_rounded_rect(track.inset(-1.0), 15.0, outline, 2.0);
    } else if outline.alpha() > 0.0 {
        scene.fill_rounded_rect_border(track, 16.0, 2.0, outline);
    }

    let visual_position = if node.rtl { 1.0 - position } else { position };
    let thumb = Point::new(x + 16.0 + 20.0 * visual_position, y);
    if active {
        let ink = if reference_motion {
            settings_switch_color_lerp(on_surface, primary, position)
        } else if state.target {
            primary
        } else {
            on_surface
        };
        let opacity = if pressed || thumb_focused { 0.10 } else { 0.08 };
        let opacity = if plain {
            if pressed || thumb_focused {
                26. / 255.
            } else {
                20. / 255.
            }
        } else {
            opacity
        };
        scene.fill_circle(thumb, 20.0, ink.with_alpha(opacity));
    }

    let inactive = if node.disabled {
        on_surface.with_alpha(if reference_motion { 97.0 / 255.0 } else { 0.38 })
    } else if active || (plain && state.moving() && state.target) {
        theme.color(ColorRole::OnSurfaceVariant)
    } else {
        theme.color(ColorRole::Outline)
    };
    let selected = if node.disabled {
        theme.color(ColorRole::Surface)
    } else if active || (plain && state.moving() && !state.target) {
        theme.color(ColorRole::PrimaryContainer)
    } else {
        theme.color(ColorRole::OnPrimary)
    };
    let thumb_color = settings_switch_color_lerp(inactive, selected, color_progress);
    if !reference_motion {
        // Flutter _SwitchPainter composites the thumb over the theme surface,
        // so the disabled thumb never picks up the track beneath it.
        let thumb_color = if cfg!(windows) && node.disabled {
            thumb_color.over(theme.color(ColorRole::Surface))
        } else if node.disabled && track_color.alpha() == 1.0 {
            let opacity = 0.38 + 0.62 * color_progress as f32;
            thumb_color.with_alpha_over(opacity, track_color)
        } else {
            thumb_color
        };
        // Flutter's Switch uses a StadiumBorder even for a square thumb.
        if cfg!(windows) {
            scene.fill_rounded_rect(Rect::from_center_size(thumb, (24., 24.)), 12., thumb_color);
        } else {
            scene.fill_circle(thumb, 12.0, thumb_color);
        }
        let (icon, tint) = if state.target {
            (
                ui_core::MaterialIcon::CheckRounded,
                if node.disabled {
                    on_surface.with_alpha(97.0 / 255.0)
                } else {
                    theme.color(ColorRole::OnPrimaryContainer)
                },
            )
        } else {
            (
                ui_core::MaterialIcon::CloseRounded,
                if node.disabled { highest.with_alpha(97.0 / 255.0) } else { highest },
            )
        };
        crate::icons::draw(
            scene,
            Rect::from_center_size(thumb, (16.0, 16.0)),
            icon,
            16.0,
            tint,
            false,
        );
        return;
    }
    let thumb_color = thumb_color.over(theme.color(ColorRole::Surface));
    let (width, height) = if node.pressed && !node.disabled {
        (28.0, 28.0)
    } else {
        settings_switch_thumb_size(
            state.progress,
            state.curve_forward,
            if plain { 16. } else { 24. },
        )
    };
    let thumb_bounds = Rect::from_center_size(thumb, (width, height));
    scene.fill_rounded_rect(thumb_bounds, height.min(width) / 2.0, thumb_color);

    if plain {
        return;
    }
    let inactive_icon = if node.disabled {
        highest.with_alpha(97.0 / 255.0)
    } else {
        highest
    };
    let selected_icon = if node.disabled {
        on_surface.with_alpha(97.0 / 255.0)
    } else {
        theme.color(ColorRole::OnPrimaryContainer)
    };
    let icon_color = settings_switch_color_lerp(inactive_icon, selected_icon, position);
    if position < 0.5 {
        crate::icons::draw(
            scene,
            Rect::new(thumb.x - 8.0, y - 8.0, thumb.x + 8.0, y + 8.0),
            ui_core::MaterialIcon::CloseRounded,
            16.0,
            icon_color,
            false,
        );
    } else {
        paint_settings_check(scene, thumb, icon_color);
    }
}

/// Flutter Color.lerp 在曲线越界时外推各色彩通道，再将通道限制在有效范围。
fn settings_switch_color_lerp(start: Color, end: Color, t: f64) -> Color {
    if t == 0.0 {
        return start;
    }
    if t == 1.0 {
        return end;
    }
    let start = start.to_rgba8();
    let end = end.to_rgba8();
    Color::from_srgba(std::array::from_fn(|index| {
        let a = f64::from(start[index]) / 255.0;
        let b = f64::from(end[index]) / 255.0;
        (a + (b - a) * t).clamp(0.0, 1.0) as f32
    }))
}

fn settings_switch_thumb_size(progress: f64, forward: bool, inactive: f64) -> (f64, f64) {
    let (fraction, expanding) = if forward {
        if progress < 0.11 {
            (flutter_cubic(progress / 0.11, 0.31, 0.0, 0.56, 1.0), true)
        } else if progress < 0.83 {
            (
                flutter_cubic((progress - 0.11) / 0.72, 0.2, 0.0, 0.0, 1.0),
                false,
            )
        } else {
            return (24.0, 24.0);
        }
    } else if progress < 0.17 {
        return (inactive, inactive);
    } else if progress < 0.89 {
        let t = (progress - 0.17) / 0.72;
        (1.0 - flutter_cubic(1.0 - t, 0.2, 0.0, 0.0, 1.0), true)
    } else {
        let t = (progress - 0.89) / (1. - 0.89);
        (1.0 - flutter_cubic(1.0 - t, 0.31, 0.0, 0.56, 1.0), false)
    };
    if expanding {
        (
            inactive + (34.0 - inactive) * fraction,
            inactive + (22.0 - inactive) * fraction,
        )
    } else {
        (34.0 - 10.0 * fraction, 22.0 + 2.0 * fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use ui_core::{UiTree, View};

    #[test]
    fn app_switch_retarget_preserves_both_velocities_and_unbounded_position() {
        let mut motion = AppSwitchMotion::default();
        let ms = Duration::from_millis;
        motion.update("wifi", false, ms(0), false);
        motion.update("wifi", true, ms(0), false);
        motion.update("wifi", true, ms(70), false);
        let before = motion.switches["wifi"];
        assert!(before.color > before.progress && before.color < 1.0);
        assert!(motion.update("wifi", false, ms(16), false));
        let reversed = motion.switches["wifi"];
        assert_eq!(before.position(), reversed.position());
        assert_eq!(before.velocity, reversed.velocity);
        assert_eq!(before.color_velocity, reversed.color_velocity);
        motion.update("wifi", false, ms(4), false);
        assert!(motion.switches["wifi"].position() > before.position());
        motion.update("wifi", false, ms(256), false);
        let overshoot = motion.switches["wifi"];
        assert!(overshoot.position() < 0.0 && overshoot.color >= 0.0);
        assert!(!motion.update("wifi", false, ms(0), true));
        assert_eq!(motion.switches["wifi"].position(), 0.0);
    }

    #[test]
    fn app_switch_drag_takes_over_an_interrupted_toggle() {
        let mut motion = AppSwitchMotion::default();
        motion.update("switch", false, Duration::ZERO, false);
        motion.update("switch", true, Duration::ZERO, false);
        motion.update("switch", true, Duration::from_millis(40), false);
        let start = motion.switches["switch"].position();
        assert!(start > 0.0 && start < 1.0);
        let mut tree = UiTree::default();
        tree.reconcile(View::new(
            "switch",
            Widget::AppSwitch {
                label: "notifications".into(),
                checked: true,
            },
        ))
        .unwrap();
        tree.layout(Size::new(300.0, 52.0), |_, _, _| Size::default())
            .unwrap();
        tree.input(ui_core::Input::PointerButton {
            x: 40.0,
            y: 20.0,
            phase: ui_core::Phase::Down,
        });
        motion.sync_drag_origin(&mut tree);
        tree.input(ui_core::Input::Pointer { x: 43.0, y: 20.0 });
        assert_eq!(tree.snapshot(0).nodes[0].switch_drag_fraction, Some(start));
    }

    #[test]
    fn app_switch_drag_returns_to_controlled_value_after_cancel() {
        let mut motion = AppSwitchMotion::default();
        let mut tree = UiTree::default();
        tree.reconcile(View::new(
            "switch",
            Widget::AppSwitch {
                label: "notifications".into(),
                checked: false,
            },
        ))
        .unwrap();
        tree.layout(Size::new(300.0, 52.0), |_, _, _| Size::default())
            .unwrap();
        let mut nodes = tree.snapshot(0).nodes;
        nodes[0].switch_drag_fraction = Some(0.7);
        assert!(!motion.update_nodes(&nodes, Duration::ZERO, false));
        assert_eq!(motion.switches["switch"].position(), 0.7);
        nodes[0].switch_drag_fraction = None;
        assert!(motion.update_nodes(&nodes, Duration::from_millis(16), false));
        assert_eq!(motion.switches["switch"].position(), 0.7);
        assert!(!motion.update_nodes(&nodes, Duration::from_secs(2), false));
        assert_eq!(motion.switches["switch"].position(), 0.0);
    }

    #[test]
    fn app_switch_reverses_at_current_position_and_settles_in_420ms() {
        let mut motion = AppSwitchMotion::flutter_design_reference();
        let ms = Duration::from_millis;
        assert!(!motion.update("notifications", false, ms(0), false));
        assert!(motion.update("notifications", true, ms(0), false));
        assert!(motion.update("notifications", true, ms(315), false));
        let position = motion.switches["notifications"].position();
        assert!(position > 1.0);
        assert!(motion.update("notifications", false, ms(16), false));
        assert_eq!(motion.switches["notifications"].position(), position);
        assert!(motion.update("notifications", false, ms(419), false));
        assert!(!motion.update("notifications", false, ms(1), false));
        assert_eq!(motion.switches["notifications"].position(), 0.0);
        assert!(!motion.update("notifications", true, ms(0), true));
        assert_eq!(motion.switches["notifications"].position(), 1.0);
    }
}
