//! Category navigation and paginated project list models.

use super::{GridPadding, resolve_adaptive_column_count, resolve_adaptive_item_width};
use crate::motion::{AppMotionController, AppMotionTokens};
use std::collections::BTreeMap;
use std::time::Duration;
use ui_core::model::{ButtonStyle, HitTargetStyle};
use ui_core::{
    AbsolutePosition, Bounds, ColorRole, Command, CornerRadii, Direction, KeyInput, Layout, Role,
    TextFormat, View, Widget,
};
use ui_render::{CpuRenderer, TextDirection, TextMetrics, TextStyle};

pub(super) fn place(mut view: View, x: f64, y: f64, width: f64, height: f64) -> View {
    view.layout.width = Some(width.max(0.0) as f32);
    view.layout.height = Some(height.max(0.0) as f32);
    view.layout.grow = 0.0;
    view.layout.absolute = Some(AbsolutePosition {
        left: x as f32,
        top: y as f32,
    });
    view
}

/// A slot can be reused for multiple controls without duplicating UiTree keys.
pub(super) fn slot(view: &View, key: &str, x: f64, y: f64, size: f64) -> View {
    fn namespace(node: &mut View, prefix: &str) {
        node.key = format!("{prefix}:{}", node.key);
        for child in &mut node.children {
            namespace(child, prefix);
        }
    }
    let mut icon = view.clone();
    namespace(&mut icon, key);
    if let Widget::Icon {
        size: icon_size, ..
    } = &mut icon.widget
    {
        *icon_size = size as f32;
    }
    place(icon, x, y, size, size).with_semantics_excluded()
}

pub(super) fn text(key: String, label: &str, color: ColorRole) -> View {
    View::new(
        key,
        Widget::Text {
            text: label.to_owned(),
            size: 14.0,
            color,
            heading: false,
        },
    )
}

pub(super) fn target(key: String, label: &str, enabled: bool) -> View {
    View::new(
        key,
        Widget::HitTarget {
            label: label.to_owned(),
        },
    )
    .disabled(!enabled)
}

pub(super) fn material_state(color: ColorRole, radius: f32) -> HitTargetStyle {
    HitTargetStyle::new(color, radius, 0.08, 0.10, 0.10)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCategory {
    pub key: String,
    pub label: String,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryTabMetrics {
    pub center: f64,
    pub width: f64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryIndicator {
    pub left: f64,
    pub right: f64,
    pub thickness: f64,
    pub scale: f64,
}

/// Hidden content relative to the strip's directional start and end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CategoryBarOverflow {
    pub before: bool,
    pub after: bool,
}

/// Measurements are supplied by the host using `label_size` and
/// `label_format` at its current text scale.
#[derive(Debug, Clone, Copy)]
pub struct AppCategoryBarViewOptions<'a> {
    pub width: f64,
    pub label_widths: &'a [f64],
    pub max_label_height: f64,
    pub desktop: bool,
    pub rtl: bool,
    pub actions_width: f64,
    /// The native material is active behind this bar.
    pub transparent_window: bool,
}

/// Controlled category selection. `tab_metrics` are measured by the host after
/// text layout; stable category keys keep tab nodes mounted across rebuilds.
#[derive(Debug, Clone)]
pub struct AppCategoryBar {
    pub key: String,
    pub categories: Vec<AppCategory>,
    pub selected_index: usize,
    metrics: Vec<CategoryTabMetrics>,
    label_heights: Vec<f64>,
    ripple: Option<(usize, ui_render::Point, Duration)>,
    viewport_width: f64,
    left: f64,
    right: f64,
    move_velocity: (f64, f64),
    move_end: (f64, f64),
    moving: bool,
    moving_forward: bool,
    label_motion: BTreeMap<String, AppMotionController>,
    dragging: bool,
    drag_start_pointer: f64,
    drag_start_center: f64,
    drag_pointer_center: f64,
    drag_target_index: usize,
    wheel_accumulator: f64,
    last_wheel: Option<Duration>,
    scale: f64,
    scale_velocity: f64,
    scale_target: f64,
    scroll_offset: f64,
    max_scroll_extent: f64,
    scroll_rtl: bool,
    scroll_initialized: bool,
    reveal_pending: bool,
    reveal_reduce_motion: bool,
    scroll_velocity: f64,
    scroll_target: f64,
    scroll_moving: bool,
}
impl AppCategoryBar {
    pub const HEIGHT: f64 = 52.0;
    pub const WHEEL_STEP: f64 = 24.0;
    pub const INDICATOR_MOVE_DURATION: Duration =
        crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION;
    pub const INDICATOR_SCALE_DURATION: Duration =
        crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION;
    pub const SCROLL_DURATION: Duration = crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION;
    pub fn new(
        key: impl Into<String>,
        categories: Vec<AppCategory>,
        selected_index: usize,
    ) -> Self {
        Self {
            key: key.into(),
            categories,
            selected_index,
            metrics: Vec::new(),
            label_heights: Vec::new(),
            ripple: None,
            viewport_width: 0.0,
            left: 0.0,
            right: 0.0,
            move_velocity: (0.0, 0.0),
            move_end: (0.0, 0.0),
            moving: false,
            moving_forward: true,
            label_motion: BTreeMap::new(),
            dragging: false,
            drag_start_pointer: 0.0,
            drag_start_center: 0.0,
            drag_pointer_center: 0.0,
            drag_target_index: selected_index,
            wheel_accumulator: 0.0,
            last_wheel: None,
            scale: 1.0,
            scale_velocity: 0.0,
            scale_target: 1.0,
            scroll_offset: 0.0,
            max_scroll_extent: 0.0,
            scroll_rtl: false,
            scroll_initialized: false,
            reveal_pending: true,
            reveal_reduce_motion: false,
            scroll_velocity: 0.0,
            scroll_target: 0.0,
            scroll_moving: false,
        }
    }
    /// Measure each label with the same style used for painting. Mixed
    /// scripts can have different line heights even within the same tab bar.
    pub fn measure_labels(
        &mut self,
        mut measure: impl FnMut(&str) -> ui_core::Size,
    ) -> (Vec<f64>, f32) {
        self.label_heights.clear();
        let mut widths = Vec::with_capacity(self.categories.len());
        let mut max_height = 0.0_f32;
        for category in &self.categories {
            let size = measure(&category.label);
            max_height = max_height.max(size.height);
            self.label_heights.push(f64::from(size.height));
            widths.push(f64::from(size.width));
        }
        (widths, max_height)
    }

    pub fn bar_height(desktop: bool, max_label_height: f64) -> f64 {
        let (minimum, inset): (f64, f64) = if desktop { (40.0, 16.0) } else { (52.0, 24.0) };
        minimum.max(max_label_height + inset)
    }
    pub const fn label_size(desktop: bool) -> f32 {
        if desktop { 13.0 } else { 14.0 }
    }
    pub fn label_format(desktop: bool) -> TextFormat {
        TextFormat {
            weight: 500.0,
            letter_spacing: if desktop { 0.0 } else { 0.1 },
            line_height: Some(if desktop { 18.0 / 13.0 } else { 20.0 / 14.0 }),
            platform_even_leading: true,
            ..TextFormat::default()
        }
    }
    pub fn scroll_offset(&self) -> f64 {
        self.scroll_offset
    }
    pub fn overflow(&self) -> CategoryBarOverflow {
        CategoryBarOverflow {
            before: self.scroll_offset > 0.0,
            after: self.scroll_offset < self.max_scroll_extent,
        }
    }
    /// Forward the physical horizontal drag delta from the scrollable strip.
    /// A drag owned by the selected underline uses `begin_drag`/`drag_to`.
    pub fn scroll_by_drag(&mut self, delta_x: f64) -> bool {
        self.scroll_by(if self.scroll_rtl { delta_x } else { -delta_x })
    }
    /// Scroll by a logical distance from the directional start.
    pub fn scroll_by(&mut self, delta: f64) -> bool {
        let next = (self.scroll_offset + delta).clamp(0.0, self.max_scroll_extent);
        self.scroll_moving = false;
        self.scroll_velocity = 0.0;
        self.reveal_pending = false;
        let changed = next != self.scroll_offset;
        self.scroll_offset = next;
        changed
    }
    fn strip_geometry(
        width: f64,
        label_widths: &[f64],
        desktop: bool,
        actions_width: f64,
        has_actions: bool,
    ) -> (f64, f64, f64) {
        let reserved = if has_actions {
            actions_width.max(0.0) + 12.0
        } else {
            0.0
        };
        let viewport = (width.max(0.0) - reserved).max(0.0);
        let outer = if desktop { 12.0 } else { 20.0 };
        let inset = if desktop { 10.0 } else { 12.0 };
        let content = 2.0 * outer
            + label_widths
                .iter()
                .map(|width| width.max(0.0) + 2.0 * inset)
                .sum::<f64>();
        (reserved, viewport, content)
    }

    /// Build a clipped, horizontally scrollable strip while the host retains
    /// selection and forwards commands and pointer movement.
    pub fn view_scrolling(
        &mut self,
        options: &AppCategoryBarViewOptions<'_>,
        actions: Vec<View>,
    ) -> View {
        assert_eq!(options.label_widths.len(), self.categories.len());
        let (_, viewport, content) = Self::strip_geometry(
            options.width,
            options.label_widths,
            options.desktop,
            options.actions_width,
            !actions.is_empty(),
        );
        let geometry_changed = self.scroll_initialized
            && (self.viewport_width != viewport
                || self.metrics.len() != options.label_widths.len()
                || self
                    .metrics
                    .iter()
                    .zip(options.label_widths)
                    .any(|(metric, width)| metric.width != width.max(0.0)));
        if geometry_changed {
            self.reveal_pending = true;
            self.reveal_reduce_motion = true;
        }
        let max = (content - viewport).max(0.0);
        self.scroll_offset = self.scroll_offset.clamp(0.0, max);
        self.max_scroll_extent = max;
        self.scroll_rtl = options.rtl;
        if self.reveal_pending {
            if let Some(width) = options.label_widths.get(self.selected_index) {
                let outer = if options.desktop { 12.0 } else { 20.0 };
                let inset = if options.desktop { 10.0 } else { 12.0 };
                let before = options.label_widths[..self.selected_index]
                    .iter()
                    .map(|width| width.max(0.0) + inset * 2.0)
                    .sum::<f64>();
                let center = outer + before + inset + width.max(0.0) / 2.0;
                let target = (center - viewport / 2.0).clamp(0.0, max);
                self.scroll_target = target;
                self.scroll_moving = self.scroll_initialized
                    && !self.reveal_reduce_motion
                    && target != self.scroll_offset;
                if !self.scroll_moving {
                    self.scroll_velocity = 0.0;
                    self.scroll_offset = target;
                }
            }
            self.reveal_pending = false;
        }
        self.scroll_initialized = true;
        let mut view = self.view_measured(
            options.width,
            options.label_widths,
            options.max_label_height,
            options.desktop,
            options.rtl,
            self.scroll_offset,
            options.actions_width,
            actions,
        );
        if options.transparent_window {
            view = view.with_surface_alpha(0.0);
        }
        view
    }
    pub fn tab_key(&self, index: usize) -> String {
        format!("{}:category:{}", self.key, self.categories[index].key)
    }
    pub fn view(
        &self,
        desktop: bool,
        max_label_height: f64,
        rtl: bool,
        actions: Vec<View>,
    ) -> View {
        let tabs = self.categories.iter().enumerate().map(|(i, category)| {
            View::button(self.tab_key(i), &category.label, ButtonStyle::Text)
                .with_semantic_role(Role::Tab)
                .with_semantic_selected(i == self.selected_index)
        });
        let mut children = vec![
            View::group(format!("{}:tabs", self.key), tabs)
                .with_semantic_role(Role::TabList)
                .with_layout(Layout {
                    direction: Direction::Row,
                    rtl,
                    grow: 1.0,
                    gap: 0.0,
                    ..Layout::default()
                }),
        ];
        children.extend(actions);
        View::group(self.key.clone(), children).with_layout(Layout {
            direction: Direction::Row,
            rtl,
            height: Some(Self::bar_height(desktop, max_label_height) as f32),
            ..Layout::default()
        })
    }
    /// Mount the measured, horizontally clipped tab strip. `label_widths` are
    /// the laid-out label widths in category order; `scroll_offset` is measured
    /// from the directional start and is owned by the host. Pointer coordinates
    /// passed to drag methods are relative to this strip, excluding actions.
    pub fn view_measured(
        &mut self,
        width: f64,
        label_widths: &[f64],
        max_label_height: f64,
        desktop: bool,
        rtl: bool,
        scroll_offset: f64,
        actions_width: f64,
        actions: Vec<View>,
    ) -> View {
        assert_eq!(label_widths.len(), self.categories.len());
        let width = width.max(0.0);
        let height = Self::bar_height(desktop, max_label_height);
        let actions_width = if actions.is_empty() {
            0.0
        } else {
            actions_width.max(0.0)
        };
        let (actions_reserved, viewport, content_width) = Self::strip_geometry(
            width,
            label_widths,
            desktop,
            actions_width,
            !actions.is_empty(),
        );
        let outer = if desktop { 12.0 } else { 20.0 };
        let inset = if desktop { 10.0 } else { 12.0 };
        let scroll = scroll_offset.clamp(0.0, (content_width - viewport).max(0.0));
        self.scroll_offset = scroll;
        self.max_scroll_extent = (content_width - viewport).max(0.0);
        self.scroll_rtl = rtl;
        let mut cursor = if rtl {
            viewport - outer + scroll
        } else {
            outer - scroll
        };
        let mut metrics = Vec::with_capacity(label_widths.len());
        let mut tabs = Vec::with_capacity(label_widths.len() * 2 + 1);
        for (index, (category, measured)) in self.categories.iter().zip(label_widths).enumerate() {
            let label_width = measured.max(0.0);
            let tab_width = label_width + inset * 2.0;
            let left = if rtl { cursor - tab_width } else { cursor };
            cursor += if rtl { -tab_width } else { tab_width };
            let center = left + tab_width / 2.0;
            metrics.push(CategoryTabMetrics {
                center,
                width: label_width,
            });
            let mut format = Self::label_format(desktop);
            format.overflow = ui_core::TextOverflow::Ellipsis;
            if let Some(motion) = self.label_motion.get(&category.key) {
                let selected = motion.channels().effects.value as f32;
                format.color_blend = Some(if index == self.selected_index {
                    (ColorRole::OnSurfaceVariant, 1.0 - selected)
                } else {
                    (ColorRole::Primary, selected)
                });
            }
            let label_height = self
                .label_heights
                .get(index)
                .copied()
                .unwrap_or(max_label_height);
            let mut label = place(
                text(
                    format!("{}:label:{}", self.key, category.key),
                    &category.label,
                    if index == self.selected_index {
                        ColorRole::Primary
                    } else {
                        ColorRole::OnSurfaceVariant
                    },
                ),
                // Preserve the origin and indicator. Allow glyph rounding
                // to use the trailing inset before clipping the single-line label.
                center - label_width / 2.0,
                (height - 3.0 - label_height) / 2.0,
                label_width + inset,
                label_height,
            )
            .with_text_format(format)
            .with_semantics_excluded();
            if let Widget::Text { size, .. } = &mut label.widget {
                *size = Self::label_size(desktop);
            }
            label.layout.rtl = rtl;
            let mut hit = place(
                target(self.tab_key(index), &category.label, true),
                left,
                0.0,
                tab_width,
                height,
            )
            .with_semantic_role(Role::Tab)
            .with_semantic_selected(index == self.selected_index);
            let mut state = material_state(
                if index == self.selected_index {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurface
                },
                0.0,
            );
            state.pressed_color = ColorRole::Primary;
            if let Some((tab, origin, elapsed)) = self.ripple
                && tab == index
            {
                state.ink_overlay = Some((ColorRole::Primary, 26));
                state.ink_ripple = crate::motion::confirmed_ripple(
                    origin,
                    elapsed.as_secs_f64(),
                    tab_width,
                    height,
                );
            }
            // Keep the tab underline after a mouse click, not a second
            // focus fill. Hover, press and keyboard focus still paint.
            hit = hit
                .with_hit_target_style(state.with_keyboard_focus_only())
                .with_animated_button_hover();
            if left + tab_width <= 0.0 || left >= viewport {
                hit = hit.disabled(true).with_semantics_excluded();
            }
            tabs.extend([hit, label]);
        }
        self.set_tab_metrics(metrics, viewport);
        if self.right > self.left {
            let indicator_width = (self.right - self.left) * self.scale;
            let indicator_height =
                (3.0 + 3.0 * ((self.scale - 1.0) / 0.14).clamp(0.0, 1.0)) * self.scale;
            // Flutter's TabBar paints the underline on its padded scrollable
            // strip. Keep the local edges until the canvas is translated.
            let left = (self.left + self.right - indicator_width) / 2.0;
            let custom = self.dragging || self.scale != 1.0;
            let strip_width = content_width - outer * 2.0;
            let origin = if custom {
                left
            } else if rtl {
                viewport - outer + scroll - strip_width
            } else {
                outer - scroll
            };
            tabs.push(
                place(
                    View::new(
                        format!("{}:indicator", self.key),
                        Widget::Surface {
                            color: ColorRole::Primary,
                            radius: 0.0,
                        },
                    ),
                    origin,
                    0.0,
                    if custom { indicator_width } else { strip_width },
                    height,
                )
                .with_surface_fill_bounds(Bounds::new(
                    (left - origin) as f32,
                    (height - indicator_height) as f32,
                    indicator_width as f32,
                    indicator_height as f32,
                ))
                .with_surface_radii(CornerRadii {
                    top_left: (3.0 * self.scale) as f32,
                    top_right: (3.0 * self.scale) as f32,
                    ..CornerRadii::default()
                })
                .with_semantics_excluded(),
            );
        }
        let viewport_x = if rtl { actions_reserved } else { 0.0 };
        let strip = place(
            View::group(format!("{}:tabs", self.key), tabs).with_semantic_role(Role::TabList),
            viewport_x,
            0.0,
            viewport,
            height,
        )
        .with_clip_radii(CornerRadii::default());
        let mut children = vec![strip];
        if !actions.is_empty() {
            let group = View::group(format!("{}:actions", self.key), actions).with_layout(Layout {
                direction: Direction::Row,
                rtl,
                ..Layout::default()
            });
            children.push(place(
                group,
                if rtl { 0.0 } else { viewport },
                0.0,
                actions_width,
                height,
            ));
        }
        View::new(
            self.key.clone(),
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width as f32),
            height: Some(height as f32),
            ..Layout::default()
        })
        .with_children(children)
    }
    pub fn handle_command(&self, command: &Command) -> Option<usize> {
        let Command::Click { key } = command else {
            return None;
        };
        self.categories
            .iter()
            .enumerate()
            .find_map(|(i, _)| (self.tab_key(i) == *key && i != self.selected_index).then_some(i))
    }
    /// Forward horizontal arrow keys while the strip has focus. The host owns
    /// the controlled selection and scrolls the returned tab into view.
    pub fn key_navigation(&self, key: KeyInput, rtl: bool) -> Option<usize> {
        if self.categories.is_empty() {
            return None;
        }
        let delta = match key {
            KeyInput::Left => {
                if rtl {
                    1
                } else {
                    -1
                }
            }
            KeyInput::Right => {
                if rtl {
                    -1
                } else {
                    1
                }
            }
            _ => return None,
        };
        let index = (self.selected_index as isize + delta)
            .clamp(0, self.categories.len() as isize - 1) as usize;
        (index != self.selected_index).then_some(index)
    }
    /// Metrics are logical pixels relative to the category viewport.
    pub fn set_tab_metrics(&mut self, metrics: Vec<CategoryTabMetrics>, viewport_width: f64) {
        assert_eq!(metrics.len(), self.categories.len());
        if self.dragging || self.moving {
            if let (Some(old), Some(new)) = (
                self.metrics.get(self.selected_index),
                metrics.get(self.selected_index),
            ) {
                let delta = new.center - old.center;
                self.left += delta;
                self.right += delta;
                self.move_end.0 += delta;
                self.move_end.1 += delta;
                self.drag_start_center += delta;
                self.drag_pointer_center += delta;
            }
        }
        self.metrics = metrics;
        self.viewport_width = viewport_width;
        if self.moving
            && let Some(to) = self.geometry_for(self.selected_index)
        {
            self.move_end = to;
        }
        if !self.dragging && !self.moving {
            if let Some((left, right)) = self.geometry_for(self.selected_index) {
                self.left = left;
                self.right = right;
            }
        }
    }
    /// Start feedback only for a confirmed tap in the tab strip. A drag,
    /// programmatic selection or wheel event does not create an ink splash.
    pub fn confirm_tab_tap(&mut self, x: f64, y: f64, desktop: bool) {
        let inset = if desktop { 10.0 } else { 12.0 };
        self.ripple = self.metrics.iter().enumerate().find_map(|(index, metric)| {
            let half = metric.width / 2.0 + inset;
            let local = x - (metric.center - half);
            (0.0..2.0 * half).contains(&local).then_some((
                index,
                ui_render::Point::new(local, y),
                Duration::ZERO,
            ))
        });
    }

    pub fn needs_animation(&self) -> bool {
        self.ripple.is_some()
            || self.moving
            || !self.label_motion.is_empty()
            || self.scale != self.scale_target
            || self.scale_velocity != 0.0
            || self.scroll_moving
    }
    fn geometry_for(&self, index: usize) -> Option<(f64, f64)> {
        let metric = self.metrics.get(index)?;
        Some((
            metric.center - metric.width / 2.0,
            metric.center + metric.width / 2.0,
        ))
    }
    fn nearest(&self, x: f64) -> Option<usize> {
        self.metrics
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a.center - x).abs().total_cmp(&(b.center - x).abs()))
            .map(|(i, _)| i)
    }
    fn begin_move(&mut self, to: (f64, f64), reduce_motion: bool) {
        self.move_end = to;
        self.moving_forward = to.0 + to.1 >= self.left + self.right;
        self.moving =
            !reduce_motion && ((self.left, self.right) != to || self.move_velocity != (0.0, 0.0));
        if !self.moving {
            self.move_velocity = (0.0, 0.0);
            (self.left, self.right) = to;
        }
    }
    pub fn set_selected(&mut self, index: usize, reduce_motion: bool) {
        if index >= self.categories.len() || index == self.selected_index {
            return;
        }
        if reduce_motion || self.dragging {
            self.label_motion.clear();
        } else {
            let fade = AppMotionTokens::fade_for(crate::motion::AppMotionSpeed::Standard);
            for (slot, initial, target) in [(self.selected_index, 1.0, 0.0), (index, 0.0, 1.0)] {
                if let Some(category) = self.categories.get(slot) {
                    self.label_motion
                        .entry(category.key.clone())
                        .or_insert_with(|| AppMotionController::new(fade, initial, false))
                        .animate_to(target);
                }
            }
        }
        self.selected_index = index;
        self.reveal_pending = true;
        self.reveal_reduce_motion = reduce_motion;
        if !self.dragging {
            if let Some(to) = self.geometry_for(index) {
                self.begin_move(to, reduce_motion);
            }
        }
    }
    pub fn wheel(&mut self, delta_y: f64, timestamp: Duration) -> Option<usize> {
        if self.dragging || delta_y == 0.0 || self.categories.is_empty() {
            return None;
        }
        if self
            .last_wheel
            .is_none_or(|last| timestamp.saturating_sub(last) > Duration::from_millis(220))
        {
            self.wheel_accumulator = 0.0;
        }
        self.last_wheel = Some(timestamp);
        self.wheel_accumulator += delta_y;
        if self.wheel_accumulator.abs() < Self::WHEEL_STEP {
            return None;
        }
        let direction = if self.wheel_accumulator < 0.0 { -1 } else { 1 };
        self.wheel_accumulator = 0.0;
        let next = (self.selected_index as isize + direction)
            .clamp(0, self.categories.len() as isize - 1) as usize;
        (next != self.selected_index).then_some(next)
    }
    pub fn mouse_drag_contains(&self, pointer_x: f64) -> bool {
        self.metrics
            .get(self.selected_index)
            .is_some_and(|m| (pointer_x - m.center).abs() <= m.width / 2.0 + 12.0)
    }
    pub fn begin_drag(&mut self, pointer_x: f64, reduce_motion: bool) -> bool {
        if self.metrics.is_empty() || self.dragging {
            return false;
        }
        self.moving = false;
        self.move_velocity = (0.0, 0.0);
        self.dragging = true;
        self.drag_start_pointer = pointer_x;
        self.drag_start_center = (self.left + self.right) / 2.0;
        self.drag_pointer_center = self.drag_start_center;
        self.drag_target_index = self.selected_index;
        self.set_scale_target(1.14, reduce_motion);
        true
    }
    pub fn drag_to(&mut self, pointer_x: f64) -> Option<usize> {
        if !self.dragging {
            return None;
        }
        let proposed = self.drag_start_center + pointer_x - self.drag_start_pointer;
        let forward = proposed >= self.drag_pointer_center;
        let mut ordered: Vec<_> = self.metrics.iter().copied().enumerate().collect();
        ordered.sort_by(|a, b| a.1.center.total_cmp(&b.1.center));
        let first = ordered.first()?.1.center;
        let last = ordered.last()?.1.center;
        let center = proposed.clamp(first, last);
        self.drag_pointer_center = center;
        let pair = ordered.windows(2).find(|pair| center <= pair[1].1.center);
        let (mut left, mut right) = if let Some(pair) = pair {
            let a = pair[0].1;
            let b = pair[1].1;
            let t = if a.center == b.center {
                0.0
            } else {
                (center - a.center) / (b.center - a.center)
            };
            let (start, end, progress) = if forward { (a, b, t) } else { (b, a, 1.0 - t) };
            elastic(
                (
                    start.center - start.width / 2.0,
                    start.center + start.width / 2.0,
                ),
                (end.center - end.width / 2.0, end.center + end.width / 2.0),
                progress,
                forward,
            )
        } else {
            self.geometry_for(ordered.last()?.0)?
        };
        if self.viewport_width > 0.0 {
            let width = (right - left).min(self.viewport_width);
            let center = if self.viewport_width <= width {
                self.viewport_width / 2.0
            } else {
                ((left + right) / 2.0).clamp(width / 2.0, self.viewport_width - width / 2.0)
            };
            left = center - width / 2.0;
            right = center + width / 2.0;
        }
        self.left = left;
        self.right = right;
        let next = self.nearest(center)?;
        if next == self.drag_target_index {
            return None;
        }
        self.drag_target_index = next;
        (next != self.selected_index).then_some(next)
    }
    pub fn end_drag(&mut self, reduce_motion: bool) -> Option<usize> {
        if !self.dragging {
            return None;
        }
        self.dragging = false;
        self.set_scale_target(1.0, reduce_motion);
        let index = self.nearest(self.drag_pointer_center)?;
        if let Some(to) = self.geometry_for(index) {
            self.begin_move(to, reduce_motion);
        }
        (index != self.selected_index).then_some(index)
    }
    fn set_scale_target(&mut self, target: f64, reduce: bool) {
        self.scale_target = target;
        if reduce {
            self.scale_velocity = 0.0;
            self.scale = target;
        }
    }
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> CategoryIndicator {
        if let Some((_, _, time)) = &mut self.ripple {
            *time = time.saturating_add(elapsed);
            if reduce_motion || *time >= Duration::from_millis(375) {
                self.ripple = None;
            }
        }
        self.label_motion.retain(|_, motion| {
            motion.set_reduce_motion(reduce_motion);
            motion.advance(elapsed);
            motion.is_animating()
        });
        use crate::motion::{AppMotionSpeed, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON};
        let advance = |value: &mut f64, velocity: &mut f64, target: f64, speed: AppMotionSpeed| {
            (*value, *velocity) = crate::motion::sample_spring(
                *value,
                target,
                *velocity,
                speed.spatial_stiffness(),
                speed.spatial_damping_ratio(),
                elapsed.as_secs_f64(),
            );
            if reduce_motion
                || ((*value - target).abs() <= MOTION_DISTANCE_EPSILON
                    && velocity.abs() <= MOTION_VELOCITY_EPSILON)
            {
                *value = target;
                *velocity = 0.0;
                false
            } else {
                true
            }
        };
        if self.scroll_moving {
            self.scroll_moving = advance(
                &mut self.scroll_offset,
                &mut self.scroll_velocity,
                self.scroll_target,
                AppMotionSpeed::Standard,
            );
            self.scroll_offset = self.scroll_offset.clamp(0.0, self.max_scroll_extent);
        }
        if self.moving {
            let (leading, trailing) = (AppMotionSpeed::Fast, AppMotionSpeed::Standard);
            let left = advance(
                &mut self.left,
                &mut self.move_velocity.0,
                self.move_end.0,
                if self.moving_forward {
                    trailing
                } else {
                    leading
                },
            );
            let right = advance(
                &mut self.right,
                &mut self.move_velocity.1,
                self.move_end.1,
                if self.moving_forward {
                    leading
                } else {
                    trailing
                },
            );
            self.moving = left || right;
        }
        if self.scale != self.scale_target || self.scale_velocity != 0.0 {
            advance(
                &mut self.scale,
                &mut self.scale_velocity,
                self.scale_target,
                AppMotionSpeed::Standard,
            );
        }
        CategoryIndicator {
            left: self.left,
            right: self.right,
            thickness: 3.0 + 3.0 * ((self.scale - 1.0) / 0.14).clamp(0.0, 1.0),
            scale: self.scale,
        }
    }
}
fn elastic(start: (f64, f64), end: (f64, f64), progress: f64, forward: bool) -> (f64, f64) {
    if progress <= 0.0 {
        return start;
    }
    if progress >= 1.0 {
        return end;
    }
    let t = progress * std::f64::consts::FRAC_PI_2;
    let acceleration = 1.0 - t.cos();
    let deceleration = t.sin();
    let (left, right) = if forward {
        (acceleration, deceleration)
    } else {
        (deceleration, acceleration)
    };
    (
        start.0 + (end.0 - start.0) * left,
        start.1 + (end.1 - start.1) * right,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageNavigation {
    First,
    Previous,
    Next,
    Last,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageState {
    pub current: usize,
    pub total: usize,
    pub range: std::ops::Range<usize>,
    pub can_previous: bool,
    pub can_next: bool,
}

/// Actual host-provided Material icon views, in logical navigation order. For
/// RTL, provide icons mirrored according to the host's icon directionality.
/// For default Material colors, provide `OnSurfaceVariant` when enabled and
/// `OnSurface` when disabled; the disabled view applies the state opacity.
#[derive(Debug, Clone)]
pub struct AppPageIconSlots {
    pub first: View,
    pub previous: View,
    pub next: View,
    pub last: View,
}

#[derive(Debug, Clone)]
pub struct AppPagedProjectListViewOptions {
    pub width: f64,
    /// `None` means unbounded height; `shrink_wrap` also disables the scroll view.
    pub height: Option<f64>,
    pub rtl: bool,
    pub safe_bottom: f64,
    /// Measured width of the effective titleMedium page label, including text scaling.
    pub page_label_width: f64,
    /// Laid-out paragraph box width of the default `暂无项目` label.
    pub empty_label_width: f64,
    pub page_label: Option<String>,
    pub tooltips: [String; 4],
    pub empty_placeholder: Option<View>,
    pub icons: AppPageIconSlots,
}

/// Text measured at the current theme scale. The default empty label must be
/// measured with `empty_label_max_width` so its height includes wrapping.
/// Its width is the laid-out paragraph box width, not the longest line width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppPagedProjectListTextMetrics {
    pub page_label_width: f64,
    pub page_label_height: f64,
    pub empty_label_width: f64,
    pub empty_label_height: f64,
}

const PAGED_EMPTY_LABEL: &str = "暂无项目";
const PAGED_EMPTY_LABEL_SIZE: f32 = 14.0;
const PAGED_PAGE_LABEL_SIZE: f32 = 16.0;
// Two pairs of 48 dp buttons, 4 dp pair gaps and 16 dp on each side
// of both the page label and the complete row.
const PAGED_INLINE_CHROME: f64 = 2.0 * (48.0 * 2.0 + 4.0) + 4.0 * 16.0;

fn paged_text_style(size: f32, format: TextFormat) -> TextStyle {
    TextStyle {
        size,
        weight: format.weight,
        letter_spacing: format.letter_spacing,
        line_height: format.line_height,
    }
}

fn paged_page_label_format(rtl: bool) -> TextFormat {
    TextFormat {
        weight: 600.0,
        letter_spacing: 0.15,
        line_height: Some(1.5),
        platform_even_leading: true,
        rtl: Some(rtl),
        ..TextFormat::default()
    }
}

fn paged_page_label(state: &PageState, label: Option<&str>) -> String {
    label.map_or_else(
        || format!("第 {} 页 / 共 {} 页", state.current, state.total),
        str::to_owned,
    )
}

fn paged_empty_label_format(rtl: bool) -> TextFormat {
    TextFormat {
        weight: 400.0,
        letter_spacing: 0.25,
        line_height: Some(1.43),
        platform_even_leading: true,
        rtl: Some(rtl),
        ..TextFormat::default()
    }
}

/// The caller owns item data and stable item keys. A controlled page reports
/// changes without mutating the external page, matching Flutter's contract.
#[derive(Debug, Clone)]
pub struct AppPagedProjectList {
    pub key: String,
    pub touch_scroll: super::AppGridTouchScroll,
    pub page_size: usize,
    pub controlled_page: Option<usize>,
    pub min_item_width: f64,
    pub max_item_width: f64,
    pub spacing: f64,
    pub item_extent: Option<f64>,
    pub child_aspect_ratio: f64,
    pub padding: GridPadding,
    pub shrink_wrap: bool,
    internal_page: usize,
}
impl AppPagedProjectList {
    /// Width available to the default empty text inside its 32 dp padding.
    pub fn empty_label_max_width(width: f64) -> f64 {
        (width - 64.0).max(0.0)
    }

    /// Measure the default empty label at the effective 14 dp body text size
    /// after applying the current theme's text scaling.
    pub fn measure_default_empty_label(
        renderer: &mut CpuRenderer,
        width: f64,
        scaled_font_size: f32,
        rtl: bool,
    ) -> TextMetrics {
        renderer.measure_parent_width_paragraph(
            PAGED_EMPTY_LABEL,
            paged_text_style(scaled_font_size, paged_empty_label_format(rtl)),
            Self::empty_label_max_width(width) as f32,
            if rtl {
                TextDirection::RightToLeft
            } else {
                TextDirection::LeftToRight
            },
        )
    }

    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            touch_scroll: super::AppGridTouchScroll::default(),
            page_size: 6,
            controlled_page: None,
            min_item_width: 240.0,
            max_item_width: 360.0,
            spacing: 12.0,
            item_extent: None,
            child_aspect_ratio: 1.2,
            padding: GridPadding::new(16.0, 16.0, 16.0, 16.0),
            shrink_wrap: false,
            internal_page: 1,
        }
    }
    pub fn set_initial_page(&mut self, page: usize) {
        assert!(page >= 1);
        self.internal_page = page;
    }
    pub fn state(&self, item_count: usize) -> PageState {
        assert!(self.page_size > 0);
        let total = item_count / self.page_size
            + if item_count % self.page_size != 0 {
                1
            } else {
                0
            };
        let current = if total == 0 {
            0
        } else {
            self.controlled_page
                .unwrap_or(self.internal_page)
                .clamp(1, total)
        };
        let start = if total == 0 {
            0
        } else {
            (current - 1) * self.page_size
        };
        let end = (start + self.page_size).min(item_count);
        PageState {
            current,
            total,
            range: start..end,
            can_previous: current > 1,
            can_next: current > 0 && current < total,
        }
    }
    pub fn update_item_count(&mut self, item_count: usize) {
        if let Some(controlled) = self.controlled_page {
            self.internal_page = controlled;
            return;
        }
        let total = self.state(item_count).total;
        if total > 0 && self.internal_page > total {
            self.internal_page = total;
        }
    }
    pub fn navigate(&mut self, action: PageNavigation, item_count: usize) -> Option<usize> {
        let state = self.state(item_count);
        if state.total == 0 {
            return None;
        }
        let next = match action {
            PageNavigation::First => 1,
            PageNavigation::Previous => state.current.saturating_sub(1).max(1),
            PageNavigation::Next => (state.current + 1).min(state.total),
            PageNavigation::Last => state.total,
        };
        if next == state.current {
            return None;
        }
        if self.controlled_page.is_none() {
            self.internal_page = next;
        }
        Some(next)
    }
    pub fn button_key(&self, action: PageNavigation) -> String {
        format!(
            "{}:page:{}",
            self.key,
            match action {
                PageNavigation::First => "first",
                PageNavigation::Previous => "previous",
                PageNavigation::Next => "next",
                PageNavigation::Last => "last",
            }
        )
    }
    pub fn handle_command(&mut self, command: &Command, item_count: usize) -> Option<usize> {
        let Command::Click { key } = command else {
            return None;
        };
        let action = [
            PageNavigation::First,
            PageNavigation::Previous,
            PageNavigation::Next,
            PageNavigation::Last,
        ]
        .into_iter()
        .find(|action| self.button_key(*action) == *key)?;
        self.navigate(action, item_count)
    }
    pub fn view(
        &mut self,
        items: &[View],
        available_width: f64,
        bounded_height: bool,
        rtl: bool,
    ) -> View {
        self.update_item_count(items.len());
        let state = self.state(items.len());
        let width = (available_width - self.padding.horizontal()).max(0.0);
        let columns = resolve_adaptive_column_count(
            width,
            self.min_item_width,
            self.max_item_width,
            self.spacing,
            1,
            8,
        );
        let item_width = resolve_adaptive_item_width(width, columns, self.spacing);
        let extent = self
            .item_extent
            .unwrap_or(item_width / self.child_aspect_ratio);
        let entries = &items[state.range.clone()];
        let rows = entries.len().div_ceil(columns);
        let grid_height = self.padding.top
            + self.padding.bottom
            + rows as f64 * extent
            + rows.saturating_sub(1) as f64 * self.spacing;
        let entries = entries.iter().enumerate().map(|(index, child)| {
            let column = if rtl {
                columns - 1 - index % columns
            } else {
                index % columns
            };
            place(
                child.clone(),
                self.padding.left + column as f64 * (item_width + self.spacing),
                self.padding.top + (index / columns) as f64 * (extent + self.spacing),
                item_width,
                extent,
            )
        });
        let grid = View::group(format!("{}:grid", self.key), entries).with_layout(Layout {
            width: Some(available_width.max(0.0) as f32),
            height: Some(grid_height as f32),
            ..Layout::default()
        });
        let content = if items.is_empty() {
            View::text(format!("{}:empty", self.key), "暂无项目", 14.0)
        } else {
            grid
        };
        let content = if bounded_height && !self.shrink_wrap {
            View::new(format!("{}:scroll", self.key), Widget::Scroll)
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                })
                .with_children([content])
        } else {
            content
        };
        let button = |action, label: &str, icon, enabled: bool| {
            let icon = View::new(
                format!("{}:icon", self.button_key(action)),
                Widget::Icon {
                    icon,
                    size: 24.0,
                    color: if enabled {
                        ColorRole::OnSurfaceVariant
                    } else {
                        ColorRole::OnSurface
                    },
                },
            )
            .with_semantics_excluded()
            .disabled(!enabled);
            target(self.button_key(action), label, enabled)
                .with_hit_target_style(material_state(ColorRole::OnSurfaceVariant, 24.0))
                .with_layout(Layout {
                    width: Some(48.0),
                    height: Some(48.0),
                    ..Layout::default()
                })
                .with_children([place(icon, 12.0, 12.0, 24.0, 24.0)])
        };
        let bar = View::group(
            format!("{}:pagination", self.key),
            [
                button(
                    PageNavigation::First,
                    "第一页",
                    if rtl {
                        ui_core::MaterialIcon::LastPageRounded
                    } else {
                        ui_core::MaterialIcon::FirstPageRounded
                    },
                    state.can_previous,
                ),
                button(
                    PageNavigation::Previous,
                    "上一页",
                    if rtl {
                        ui_core::MaterialIcon::ChevronRightRounded
                    } else {
                        ui_core::MaterialIcon::ChevronLeftRounded
                    },
                    state.can_previous,
                ),
                View::text(
                    format!("{}:page-label", self.key),
                    format!("第 {} 页 / 共 {} 页", state.current, state.total),
                    PAGED_PAGE_LABEL_SIZE,
                )
                .with_text_format(paged_page_label_format(rtl)),
                button(
                    PageNavigation::Next,
                    "下一页",
                    if rtl {
                        ui_core::MaterialIcon::ChevronLeftRounded
                    } else {
                        ui_core::MaterialIcon::ChevronRightRounded
                    },
                    state.can_next,
                ),
                button(
                    PageNavigation::Last,
                    "最后一页",
                    if rtl {
                        ui_core::MaterialIcon::FirstPageRounded
                    } else {
                        ui_core::MaterialIcon::LastPageRounded
                    },
                    state.can_next,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            rtl,
            gap: 4.0,
            padding: 8.0,
            ..Layout::default()
        });
        View::group(self.key.clone(), [content, bar]).with_layout(Layout {
            direction: Direction::Column,
            rtl,
            ..Layout::default()
        })
    }

    /// Grid/pagination geometry with caller-owned item keys and icon slots.
    /// Uses unscaled default text heights. Use `view_measured` when the
    /// renderer and current theme text scale are available.
    /// Only the current page remains mounted, as in Flutter's grid.
    pub fn view_with_options(
        &mut self,
        items: &[View],
        options: &AppPagedProjectListViewOptions,
    ) -> View {
        self.view_with_options_and_label_height(items, options, 24.0)
    }

    /// Build with the page label's measured line height at the current theme text scale.
    /// The width in `options` must be measured with the same scaled text style.
    pub fn view_with_options_and_label_height(
        &mut self,
        items: &[View],
        options: &AppPagedProjectListViewOptions,
        measured_label_height: f64,
    ) -> View {
        self.view_with_options_and_text_metrics(
            items,
            options,
            AppPagedProjectListTextMetrics {
                page_label_width: options.page_label_width,
                page_label_height: measured_label_height,
                empty_label_width: options.empty_label_width,
                empty_label_height: 20.0,
            },
        )
    }

    /// Measure the page label and default empty text with the renderer's fonts.
    /// Widths supplied by callers in `options` are only used by the other view methods.
    pub fn view_measured(
        &mut self,
        items: &[View],
        options: &AppPagedProjectListViewOptions,
        renderer: &mut CpuRenderer,
        text_scale: f32,
    ) -> View {
        self.update_item_count(items.len());
        let range = self.state(items.len()).range;
        let (label, metrics) =
            self.measure_text_metrics(items.len(), options, renderer, text_scale);
        self.view_page_with_text_metrics(items.len(), &items[range], options, metrics, label)
    }

    /// Builds only the visible page. `index` is the index in the complete list.
    /// Forward a page returned by `handle_command` to a controlled owner.
    pub fn view_measured_with_builder(
        &mut self,
        item_count: usize,
        options: &AppPagedProjectListViewOptions,
        renderer: &mut CpuRenderer,
        text_scale: f32,
        mut item_builder: impl FnMut(usize) -> View,
    ) -> View {
        self.update_item_count(item_count);
        let items: Vec<_> = self
            .state(item_count)
            .range
            .map(&mut item_builder)
            .collect();
        let (label, metrics) = self.measure_text_metrics(item_count, options, renderer, text_scale);
        self.view_page_with_text_metrics(item_count, &items, options, metrics, label)
    }

    fn measure_text_metrics(
        &self,
        item_count: usize,
        options: &AppPagedProjectListViewOptions,
        renderer: &mut CpuRenderer,
        text_scale: f32,
    ) -> (String, AppPagedProjectListTextMetrics) {
        let state = self.state(item_count);
        let mut label = paged_page_label(&state, options.page_label.as_deref());
        let mut measure = |value: &str| {
            renderer.measure_styled_text_in_direction(
                value,
                paged_text_style(
                    PAGED_PAGE_LABEL_SIZE * text_scale,
                    paged_page_label_format(options.rtl),
                ),
                None,
                if options.rtl {
                    TextDirection::RightToLeft
                } else {
                    TextDirection::LeftToRight
                },
            )
        };
        let mut page = measure(&label);
        if options.page_label.is_none()
            && f64::from(page.width) + PAGED_INLINE_CHROME > options.width
        {
            label = format!("{} / {}", state.current, state.total);
            page = measure(&label);
        }
        let (empty_width, empty_height) = if item_count == 0 && options.empty_placeholder.is_none()
        {
            let empty = Self::measure_default_empty_label(
                renderer,
                options.width,
                PAGED_EMPTY_LABEL_SIZE * text_scale,
                options.rtl,
            );
            (f64::from(empty.width), f64::from(empty.height))
        } else {
            (0.0, 0.0)
        };
        (
            label,
            AppPagedProjectListTextMetrics {
                page_label_width: f64::from(page.width),
                page_label_height: f64::from(page.height),
                empty_label_width: empty_width,
                empty_label_height: empty_height,
            },
        )
    }

    /// Build with both labels measured at the current text scale and width.
    pub fn view_with_options_and_text_metrics(
        &mut self,
        items: &[View],
        options: &AppPagedProjectListViewOptions,
        text_metrics: AppPagedProjectListTextMetrics,
    ) -> View {
        self.update_item_count(items.len());
        let range = self.state(items.len()).range;
        let label = paged_page_label(&self.state(items.len()), options.page_label.as_deref());
        self.view_page_with_text_metrics(items.len(), &items[range], options, text_metrics, label)
    }

    fn view_page_with_text_metrics(
        &self,
        item_count: usize,
        page_items: &[View],
        options: &AppPagedProjectListViewOptions,
        text_metrics: AppPagedProjectListTextMetrics,
        label: String,
    ) -> View {
        let state = self.state(item_count);
        let width = options.width.max(0.0);
        let available = (width - self.padding.horizontal()).max(0.0);
        let columns = resolve_adaptive_column_count(
            available,
            self.min_item_width,
            self.max_item_width,
            self.spacing,
            1,
            8,
        );
        let item_width = resolve_adaptive_item_width(available, columns, self.spacing);
        let extent = self
            .item_extent
            .unwrap_or(item_width / self.child_aspect_ratio);
        let rows = page_items.len().div_ceil(columns);
        let grid_height = self.padding.top
            + self.padding.bottom
            + rows as f64 * extent
            + rows.saturating_sub(1) as f64 * self.spacing;
        let grid_children = page_items.iter().enumerate().map(|(index, child)| {
            let column = index % columns;
            let column = if options.rtl {
                columns - 1 - column
            } else {
                column
            };
            let x = self.padding.left + column as f64 * (item_width + self.spacing);
            let y = self.padding.top + (index / columns) as f64 * (extent + self.spacing);
            place(child.clone(), x, y, item_width, extent)
        });
        let bounded = options.height.is_some() && !self.shrink_wrap;
        let label_height = text_metrics.page_label_height.max(0.0).round();
        let empty_label_height = text_metrics.empty_label_height.max(0.0).round();
        let empty_label_width = text_metrics
            .empty_label_width
            .max(0.0)
            .min(Self::empty_label_max_width(width));
        let row_width = (width - 32.0).max(0.0);
        let label_width = text_metrics.page_label_width.max(0.0).min(row_width);
        let stacked = label_width + PAGED_INLINE_CHROME > width;
        let pairs_on_two_rows = row_width < 204.0;
        let button_top = if stacked {
            label_height
        } else {
            (label_height - 48.0).max(0.0) / 2.0
        };
        let row_height = if stacked {
            label_height + if pairs_on_two_rows { 96.0 } else { 48.0 }
        } else {
            label_height.max(48.0)
        };
        let bar_height = row_height + 16.0 + options.safe_bottom.max(0.0);
        let content_height = options.height.map(|h| (h - bar_height).max(0.0));
        let content = if page_items.is_empty() {
            let height = if bounded {
                content_height.unwrap_or(0.0)
            } else {
                match options.empty_placeholder.as_ref() {
                    Some(view) => view.layout.height.map_or(0.0, f64::from),
                    None => empty_label_height + 64.0,
                }
            };
            let placeholder = if let Some(custom) = options.empty_placeholder.clone() {
                let mut custom = custom;
                custom.layout.width = Some(width as f32);
                if bounded {
                    custom.layout.height = Some(height as f32);
                }
                custom
            } else {
                place(
                    View::text(
                        format!("{}:empty-label", self.key),
                        PAGED_EMPTY_LABEL,
                        PAGED_EMPTY_LABEL_SIZE,
                    )
                    .with_text_format(paged_empty_label_format(options.rtl)),
                    (width - empty_label_width) / 2.0,
                    (height - empty_label_height) / 2.0,
                    empty_label_width,
                    empty_label_height,
                )
            };
            let mut empty = View::group(format!("{}:empty", self.key), [placeholder]);
            empty.layout = Layout {
                width: Some(width as f32),
                height: if bounded || options.empty_placeholder.is_none() {
                    Some(height as f32)
                } else {
                    None
                },
                ..Layout::default()
            };
            empty
        } else {
            let grid =
                View::group(format!("{}:grid", self.key), grid_children).with_layout(Layout {
                    width: Some(width as f32),
                    height: Some(grid_height as f32),
                    ..Layout::default()
                });
            if bounded {
                View::new(format!("{}:scroll", self.key), Widget::Scroll)
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    })
                    .with_children([grid])
            } else {
                grid
            }
        };
        let next = if pairs_on_two_rows {
            0.0
        } else if stacked {
            104.0
        } else {
            132.0 + label_width
        };
        let total_width = next + 100.0;
        let start = ((row_width - total_width) / 2.0).max(0.0);
        let positions = [0.0, 52.0, next, next + 52.0];
        let buttons = [
            (
                PageNavigation::First,
                &options.icons.first,
                state.can_previous,
            ),
            (
                PageNavigation::Previous,
                &options.icons.previous,
                state.can_previous,
            ),
            (PageNavigation::Next, &options.icons.next, state.can_next),
            (PageNavigation::Last, &options.icons.last, state.can_next),
        ];
        let mut bar_children = Vec::with_capacity(9);
        for (i, (action, icon, enabled)) in buttons.into_iter().enumerate() {
            let button_top = button_top
                + if pairs_on_two_rows && i >= 2 {
                    48.0
                } else {
                    0.0
                };
            let x = start
                + if options.rtl {
                    total_width - positions[i] - 48.0
                } else {
                    positions[i]
                };
            bar_children.push(place(
                target(self.button_key(action), &options.tooltips[i], enabled)
                    .with_hit_target_style(material_state(ColorRole::OnSurfaceVariant, 24.0)),
                x,
                button_top,
                48.0,
                48.0,
            ));
            bar_children.push(
                slot(
                    icon,
                    &format!("{}:page-icon:{i}", self.key),
                    x + 12.0,
                    button_top + 12.0,
                    24.0,
                )
                .disabled(!enabled),
            );
        }
        let label_x = (row_width - label_width) / 2.0;
        let label_top = if stacked {
            0.0
        } else {
            (row_height - label_height) / 2.0
        };
        bar_children.push(place(
            View::new(
                format!("{}:page-label", self.key),
                Widget::Text {
                    text: label,
                    size: PAGED_PAGE_LABEL_SIZE,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                overflow: ui_core::TextOverflow::Ellipsis,
                ..paged_page_label_format(options.rtl)
            }),
            label_x,
            label_top,
            label_width,
            label_height,
        ));
        let row = place(
            View::group(format!("{}:pagination-row", self.key), bar_children).with_pointer_clip(),
            16.0,
            8.0,
            row_width,
            row_height,
        );
        let bar = View::group(format!("{}:pagination", self.key), [row]).with_layout(Layout {
            width: Some(width as f32),
            height: Some(bar_height as f32),
            ..Layout::default()
        });
        View::group(self.key.clone(), [content, bar]).with_layout(Layout {
            direction: Direction::Column,
            rtl: options.rtl,
            width: Some(width as f32),
            height: if bounded {
                options.height.map(|v| v.max(0.0) as f32)
            } else {
                None
            },
            ..Layout::default()
        })
    }
}

#[cfg(test)]
mod category_bar_tests {
    use super::*;
    use ui_core::{Input, Phase, Size, UiTree};

    #[test]
    fn category_edges_reverse_yield_to_rtl_drag_and_snap() {
        let categories = ["a", "b", "c"]
            .map(|key| AppCategory {
                key: key.into(),
                label: key.into(),
            })
            .into();
        let mut bar = AppCategoryBar::new("category", categories, 0);
        let metrics = |xs: [f64; 3]| {
            xs.map(|center| CategoryTabMetrics {
                center,
                width: 36.0,
            })
            .into()
        };
        bar.set_tab_metrics(metrics([40., 100., 160.]), 200.);
        let initial = bar.advance(Duration::ZERO, false);
        bar.set_selected(2, false);
        let forward = bar.advance(Duration::from_millis(70), false);
        assert!(forward.left > initial.left && forward.right - forward.left > 36.);
        let fade = bar.label_motion["c"].progress();
        assert!((0.0..1.0).contains(&fade.value));
        let velocity = bar.move_velocity;
        bar.set_selected(0, false);
        assert_eq!(bar.move_velocity, velocity);
        assert_eq!(bar.label_motion["c"].progress().velocity, fade.velocity);
        assert_eq!(bar.label_motion["c"].progress().value, fade.value);
        let reverse = bar.advance(Duration::from_millis(4), false);
        assert!(reverse.left > forward.left && reverse.right > forward.right);
        assert_eq!(bar.advance(Duration::ZERO, true), initial);
        bar.set_tab_metrics(metrics([160., 100., 40.]), 200.);
        assert!(bar.begin_drag(160., false));
        assert_eq!(bar.move_velocity, (0., 0.));
        assert_eq!(bar.drag_to(40.), Some(2));
        assert_eq!((bar.left, bar.right), (22., 58.));
        bar.set_selected(2, false);
        assert_eq!(bar.end_drag(true), None);
        assert_eq!(bar.advance(Duration::ZERO, true), initial);
    }

    #[test]
    fn controlled_category_bar_scrolls_selects_and_exposes_semantics() {
        let categories = ["a", "b", "c", "d"]
            .map(|key| AppCategory {
                key: key.into(),
                label: key.into(),
            })
            .into();
        let mut bar = AppCategoryBar::new("category", categories, 0);
        let widths = [30.0; 4];
        let mut options = AppCategoryBarViewOptions {
            width: 100.0,
            label_widths: &widths,
            max_label_height: 18.0,
            desktop: true,
            rtl: false,
            actions_width: 0.0,
            transparent_window: true,
        };
        let first = bar.view_scrolling(&options, Vec::new());
        assert_eq!(first.surface_alpha, Some(0.0));
        assert_eq!(bar.scroll_offset(), 0.0);
        assert!(!bar.overflow().before && bar.overflow().after);
        assert!(bar.scroll_by_drag(-64.0));
        let mut tree = UiTree::default();
        tree.reconcile(bar.view_scrolling(&options, Vec::new()))
            .unwrap();
        tree.layout(Size::new(100.0, 40.0), |_, _, _| Size::new(30.0, 18.0))
            .unwrap();
        let snapshot = tree.snapshot(0);
        assert!(
            !snapshot
                .semantic_nodes()
                .any(|node| node.key == bar.tab_key(0))
        );
        let label = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "category:label:c")
            .unwrap();
        assert!(matches!(&label.widget, Widget::Text { size, .. } if *size == 13.0));
        assert_eq!(label.text_format.unwrap().weight, 500.0);
        assert!(bar.overflow().before && bar.overflow().after);
        assert!(
            tree.input(Input::PointerButton {
                x: 60.0,
                y: 20.0,
                phase: Phase::Down
            })
            .is_none()
        );
        let click = tree
            .input(Input::PointerButton {
                x: 60.0,
                y: 20.0,
                phase: Phase::Up,
            })
            .unwrap();
        assert_eq!(bar.handle_command(&click), Some(2));
        assert_eq!(bar.selected_index, 0);
        bar.set_selected(2, true);
        tree.reconcile(bar.view_scrolling(&options, Vec::new()))
            .unwrap();
        tree.layout(Size::new(100.0, 40.0), |_, _, _| Size::new(30.0, 18.0))
            .unwrap();
        assert_eq!(bar.scroll_offset(), 87.0);
        assert!(
            tree.snapshot(1)
                .semantic_nodes()
                .any(|node| node.key == bar.tab_key(2) && node.semantic_selected == Some(true))
        );
        assert!(!bar.needs_animation());
        options.rtl = true;
        bar.set_selected(0, true);
        bar.view_scrolling(&options, Vec::new());
        assert_eq!(bar.scroll_offset(), 0.0);
        assert!(bar.scroll_by_drag(35.0));
        assert_eq!(bar.scroll_offset(), 35.0);
        assert!(bar.overflow().before && bar.overflow().after);
        tree.reconcile(bar.view_scrolling(&options, Vec::new()))
            .unwrap();
        tree.layout(Size::new(100.0, 40.0), |_, _, _| Size::new(30.0, 18.0))
            .unwrap();
        assert!(
            tree.snapshot(2)
                .nodes
                .iter()
                .any(|node| node.key == "category:label:b" && node.rtl)
        );
        assert_eq!(bar.key_navigation(KeyInput::Left, true), Some(1));
        assert_eq!(bar.wheel(24.0, Duration::from_millis(10)), Some(1));
        bar.set_selected(3, false);
        bar.view_scrolling(&options, Vec::new());
        assert!(bar.needs_animation());
        bar.advance(Duration::from_millis(150), false);
        assert!(bar.scroll_offset() > 35.0 && bar.scroll_offset() < 124.0);
        bar.view_scrolling(&options, Vec::new());
        bar.advance(Duration::from_millis(150), false);
        assert_eq!(bar.scroll_offset(), 124.0);
        assert!(!bar.needs_animation());
    }
}

#[cfg(test)]
mod paged_project_list_tests {
    use super::*;
    use ui_core::{Input, Size, UiTree};

    fn options() -> AppPagedProjectListViewOptions {
        let icon = |key: &str| {
            View::new(
                key,
                Widget::Icon {
                    icon: ui_core::MaterialIcon::FirstPageRounded,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
        };
        AppPagedProjectListViewOptions {
            width: 300.0,
            height: Some(180.0),
            rtl: false,
            safe_bottom: 0.0,
            page_label_width: 0.0,
            empty_label_width: 0.0,
            page_label: None,
            tooltips: ["first", "previous", "next", "last"].map(str::to_owned),
            empty_placeholder: None,
            icons: AppPageIconSlots {
                first: icon("first"),
                previous: icon("previous"),
                next: icon("next"),
                last: icon("last"),
            },
        }
    }

    fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find(child, key))
    }

    fn collect_keys(view: &View, keys: &mut Vec<String>) {
        keys.push(view.key.clone());
        for child in &view.children {
            collect_keys(child, keys);
        }
    }

    #[test]
    fn page_state_matches_controlled_and_uncontrolled_contract() {
        let mut list = AppPagedProjectList::new("pages");
        assert_eq!(list.page_size, 6);
        assert_eq!(list.controlled_page, None);
        assert_eq!(list.min_item_width, 240.0);
        assert_eq!(list.max_item_width, 360.0);
        assert_eq!(list.spacing, 12.0);
        assert_eq!(list.item_extent, None);
        assert_eq!(list.child_aspect_ratio, 1.2);
        assert_eq!(list.padding, GridPadding::new(16.0, 16.0, 16.0, 16.0));
        assert!(!list.shrink_wrap);
        assert_eq!(list.button_key(PageNavigation::Next), "pages:page:next");

        list.set_initial_page(3);
        let state = list.state(13);
        assert_eq!(
            (
                state.current,
                state.total,
                state.range,
                state.can_previous,
                state.can_next,
            ),
            (3, 3, 12..13, true, false)
        );
        assert_eq!(list.navigate(PageNavigation::Next, 13), None);
        assert_eq!(list.navigate(PageNavigation::Previous, 13), Some(2));
        list.update_item_count(7);
        let state = list.state(7);
        assert_eq!((state.current, state.total, state.range), (2, 2, 6..7));
        list.update_item_count(0);
        let empty = list.state(0);
        assert_eq!(
            (
                empty.current,
                empty.total,
                empty.range,
                empty.can_previous,
                empty.can_next,
            ),
            (0, 0, 0..0, false, false)
        );
        assert_eq!(list.navigate(PageNavigation::First, 0), None);
        list.update_item_count(13);
        assert_eq!(list.state(13).current, 2);

        list.controlled_page = Some(2);
        let next = Command::Click {
            key: list.button_key(PageNavigation::Next),
        };
        assert_eq!(list.handle_command(&next, 13), Some(3));
        assert_eq!(list.state(13).current, 2);
        assert_eq!(list.handle_command(&next, 13), Some(3));
        list.controlled_page = Some(3);
        assert_eq!(list.handle_command(&next, 13), None);
        list.controlled_page = Some(99);
        let state = list.state(13);
        assert_eq!((state.current, state.total, state.range), (3, 3, 12..13));
        let previous = Command::Click {
            key: list.button_key(PageNavigation::Previous),
        };
        assert_eq!(list.handle_command(&previous, 13), Some(2));
        assert_eq!(list.state(13).current, 3);
    }

    #[test]
    fn measured_builder_mounts_only_current_page_and_keeps_rtl_label_direction() {
        let mut list = AppPagedProjectList::new("pages");
        list.page_size = 2;
        list.set_initial_page(2);
        list.item_extent = Some(60.0);
        let mut options = options();
        options.rtl = true;
        let mut renderer = CpuRenderer::new();
        let mut built = Vec::new();
        let view = list.view_measured_with_builder(5, &options, &mut renderer, 1.0, |index| {
            built.push(index);
            View::group(format!("item:{index}"), [])
        });
        assert_eq!(built, vec![2, 3]);
        let mut mounted = Vec::new();
        collect_keys(&view, &mut mounted);
        assert!(mounted.iter().any(|key| key == "item:2"));
        assert!(mounted.iter().any(|key| key == "item:3"));
        assert!(!mounted.iter().any(|key| key == "item:0"));
        assert!(!mounted.iter().any(|key| key == "item:1"));
        assert!(!mounted.iter().any(|key| key == "item:4"));
        let label = find(&view, "pages:page-label").unwrap();
        assert_eq!(label.text_format.unwrap().rtl, Some(true));
        assert!(
            find(&view, "pages:scroll")
                .is_some_and(|scroll| { matches!(&scroll.widget, Widget::Scroll) })
        );

        let root = View::group("root", [view]).with_layout(Layout {
            width: Some(300.0),
            height: Some(180.0),
            ..Layout::default()
        });
        let mut tree = UiTree::default();
        tree.reconcile(root).unwrap();
        tree.layout(Size::new(300.0, 180.0), |_, _, _| Size::new(0.0, 24.0))
            .unwrap();
        assert!(
            tree.scroll_metrics("pages:scroll")
                .is_some_and(|(offset, extent)| offset == 0.0 && extent > 0.0)
        );
        assert!(
            tree.input(Input::Scroll {
                x: 30.0,
                y: 30.0,
                delta: 20.0,
            })
            .is_none()
        );
        assert!(
            tree.scroll_metrics("pages:scroll")
                .is_some_and(|(offset, _)| offset > 0.0)
        );

        list.shrink_wrap = true;
        let unscrolled =
            list.view_measured_with_builder(5, &options, &mut renderer, 1.0, |index| {
                View::group(format!("item:{index}"), [])
            });
        assert!(find(&unscrolled, "pages:scroll").is_none());
        assert!(find(&unscrolled, "pages:grid").is_some());
    }
}
