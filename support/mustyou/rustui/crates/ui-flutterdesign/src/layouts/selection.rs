//! Adaptive multi-select layout and action models.

use super::collections::{material_state, place, slot, target, text};
use crate::action_menu::{
    AppActionMenuEntry, AppActionMenuEvent, AppActionMenuGeometry, AppActionMenuItem,
    AppAdaptiveActionMenu, AppMenuPlatform, menu_panel_border, menu_panel_surface,
};
use crate::controls::{DropdownInkSparkle, SparkleInk, TextMeasure, ViewportInsets};
use std::time::Duration;
use ui_core::model::{ButtonStyle, HitTargetStyle};
use ui_core::{
    Bounds, ColorRole, Command, CornerRadii, Direction, Input, Layout, Phase, TextFormat,
    TextOverflow, UiTree, View, Widget,
};
use ui_render::{Point, Rect};

fn bar_text(key: String, label: &str, color: ColorRole) -> View {
    text(key, label, color).with_text_format(AppAdaptiveMultiSelectActionBar::label_text_format())
}

fn menu_text(key: String, label: &str, color: ColorRole) -> View {
    text(key, label, color).with_text_format(TextFormat {
        weight: 400.0,
        letter_spacing: 0.25,
        line_height: Some(1.43),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMultiSelectAction {
    pub key: String,
    pub label: String,
    /// Host icon identity, e.g. a Material icon name.
    pub icon: String,
    pub enabled: bool,
    pub destructive: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiSelectEvent {
    OpenMenu,
    CloseMenu,
    ToggleSelectAll,
    Action(String),
}

/// Slot order matches `actions`; icons are real host-provided views.
#[derive(Debug, Clone)]
pub struct AppMultiSelectIconSlots {
    pub checklist: View,
    pub select_all: View,
    pub clear_selection: View,
    pub more: View,
    pub actions: Vec<View>,
}

#[derive(Debug, Clone)]
pub struct AppMultiSelectViewOptions {
    pub width: f64,
    pub desktop: bool,
    pub rtl: bool,
    pub safe_bottom: f64,
    pub select_all_label_width: f64,
    pub count_label_width: f64,
    pub icons: AppMultiSelectIconSlots,
}

#[derive(Debug, Clone, Copy)]
pub struct AppMultiSelectScrollAnimation {
    position: f64,
    target: f64,
    velocity: f64,
}

/// Selection belongs to the caller; this object only owns presentation state.
#[derive(Debug, Clone)]
pub struct AppAdaptiveMultiSelectActionBar {
    pub key: String,
    pub selected_count: usize,
    pub total_count: usize,
    pub select_all_enabled: bool,
    pub actions: Vec<AppMultiSelectAction>,
    pub select_all_label: String,
    pub clear_selection_label: String,
    pub selected_count_label: Option<String>,
    pub menu_open: bool,
    pub scroll_offset: f64,
    scroll_velocity: f64,
    pub scroll_viewport: f64,
    pub max_scroll_extent: f64,
    overflow_layout_pending: bool,
    android_ink: SparkleInk,
    android_pressed: Option<String>,
}
impl AppAdaptiveMultiSelectActionBar {
    pub const LABEL_TEXT_SIZE: f32 = 14.0;
    pub const SCROLL_FRACTION: f64 = 0.72;

    /// The style used to measure and paint the mobile and desktop labels.
    pub fn label_text_format() -> TextFormat {
        TextFormat {
            weight: 500.0,
            letter_spacing: 0.1,
            line_height: Some(1.43),
            platform_even_leading: true,
            ..TextFormat::default()
        }
    }

    pub fn new(
        key: impl Into<String>,
        selected_count: usize,
        total_count: usize,
        actions: Vec<AppMultiSelectAction>,
    ) -> Self {
        Self {
            key: key.into(),
            selected_count,
            total_count,
            select_all_enabled: true,
            actions,
            select_all_label: "全选".into(),
            clear_selection_label: "取消全选".into(),
            selected_count_label: None,
            menu_open: false,
            scroll_offset: 0.0,
            scroll_velocity: 0.0,
            scroll_viewport: 0.0,
            max_scroll_extent: 0.0,
            overflow_layout_pending: false,
            android_ink: SparkleInk::default(),
            android_pressed: None,
        }
    }
    /// Observe each Android pointer input after passing it to `UiTree::input`.
    /// A missing seed uses production randomness; a fixed seed is for reference captures.
    pub fn observe_android_input(
        &mut self,
        tree: &UiTree,
        input: &Input,
        reduced_motion: bool,
        fixed_seed: Option<f64>,
    ) {
        if reduced_motion {
            self.android_ink.advance(0.0, true);
            self.android_pressed = None;
            return;
        }
        if matches!(
            input,
            Input::PointerButton {
                phase: Phase::Up,
                ..
            } | Input::PointerCancel
                | Input::LoseFocus
        ) {
            self.android_ink.release();
            self.android_pressed = None;
        }
        let Input::PointerButton {
            x,
            y,
            phase: Phase::Down,
        } = input
        else {
            return;
        };
        let Some((key, bounds)) = tree.pressed_target() else {
            return;
        };
        let is_toggle = key == self.toggle_key();
        let is_icon = key == self.more_key()
            || self
                .actions
                .iter()
                .any(|action| key == self.action_key(action));
        if !is_toggle && !is_icon {
            return;
        }
        let offset_x = if is_toggle { 0.0 } else { 4.0 };
        self.android_ink.begin(
            key,
            Point::new(
                f64::from(*x - bounds.x) - offset_x,
                f64::from(*y - bounds.y) - 4.0,
            ),
            fixed_seed.map_or(DropdownInkSparkle::Random, DropdownInkSparkle::FixedSeed),
        );
        self.android_pressed = Some(key.to_owned());
    }

    /// Advance Android feedback once for each animation frame.
    pub fn advance_android_ink(&mut self, elapsed: Duration, reduced_motion: bool) -> bool {
        self.android_ink
            .advance(elapsed.as_secs_f64(), reduced_motion);
        if reduced_motion {
            self.android_pressed = None;
        }
        self.android_ink.is_animating()
    }

    pub fn android_ink_is_animating(&self) -> bool {
        self.android_ink.is_animating()
    }

    fn android_ink_layers(
        &self,
        key: &str,
        rect: Rect,
        radius: f32,
        color: ColorRole,
    ) -> Vec<View> {
        let blank = HitTargetStyle::new(color, radius, 0.0, 0.0, 0.0).with_ink_overlay(color, 26);
        let layer = |suffix: &str, style: HitTargetStyle| {
            place(
                View::new(
                    format!("{key}:ink:{suffix}"),
                    Widget::HitTarget {
                        label: String::new(),
                    },
                )
                .with_hit_target_style(style)
                .with_input_excluded()
                .with_semantics_excluded(),
                rect.x0,
                rect.y0,
                rect.width(),
                rect.height(),
            )
        };
        let mut result: Vec<View> = self
            .android_ink
            .frames(key, rect.width(), rect.height())
            .map(|(id, frame)| {
                layer(
                    &id.to_string(),
                    HitTargetStyle {
                        ink_sparkle: Some(frame),
                        ..blank
                    },
                )
            })
            .collect();
        if let Some(progress) = self.android_ink.highlight(key) {
            result.push(layer(
                "highlight",
                HitTargetStyle {
                    ink_press_progress: Some(progress),
                    ..blank
                },
            ));
        }
        result
    }

    fn mobile_state(&self, key: &str, color: ColorRole, radius: f32) -> HitTargetStyle {
        let mut state = material_state(color, radius);
        if self.android_pressed.as_deref() == Some(key) {
            state.pressed_opacity = 0.0;
        }
        state
    }
    pub fn all_selected(&self) -> bool {
        self.total_count > 0 && self.selected_count >= self.total_count
    }
    pub fn count_label(&self) -> String {
        self.selected_count_label
            .clone()
            .unwrap_or_else(|| format!("已选 {}", self.selected_count))
    }
    pub fn select_all_text(&self) -> &str {
        if self.all_selected() {
            &self.clear_selection_label
        } else {
            &self.select_all_label
        }
    }
    pub fn menu_key(&self) -> String {
        format!("{}:menu", self.key)
    }
    pub fn toggle_key(&self) -> String {
        format!("{}:toggle-all", self.key)
    }
    pub fn more_key(&self) -> String {
        format!("{}:more", self.key)
    }
    pub fn action_key(&self, action: &AppMultiSelectAction) -> String {
        format!("{}:action:{}", self.key, action.key)
    }
    pub fn set_scroll_metrics(&mut self, position: f64, viewport: f64, max_extent: f64) {
        self.scroll_viewport = viewport;
        self.max_scroll_extent = max_extent.max(0.0);
        let position = position.clamp(0.0, self.max_scroll_extent);
        if position != self.scroll_offset {
            self.scroll_velocity = 0.0;
        }
        self.scroll_offset = position;
    }
    pub fn has_hidden_actions(&self) -> bool {
        self.max_scroll_extent > 0.0 && self.scroll_offset < self.max_scroll_extent - 1.0
    }
    pub fn show_next_actions(&mut self) -> f64 {
        self.scroll_velocity = 0.0;
        self.scroll_offset = (self.scroll_offset + self.scroll_viewport * Self::SCROLL_FRACTION)
            .clamp(0.0, self.max_scroll_extent);
        self.scroll_offset
    }
    pub const fn overflow_scroll_duration() -> Duration {
        crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION
    }
    /// Intercept the `more_key()` click before `handle_command` to animate it.
    pub fn begin_show_next_actions(&self) -> AppMultiSelectScrollAnimation {
        AppMultiSelectScrollAnimation {
            position: self.scroll_offset,
            velocity: self.scroll_velocity,
            target: (self.scroll_offset + self.scroll_viewport * Self::SCROLL_FRACTION)
                .min(self.max_scroll_extent),
        }
    }
    /// Advance once per frame; returns whether another animation tick is needed.
    pub fn advance_scroll(
        &mut self,
        animation: &mut AppMultiSelectScrollAnimation,
        elapsed: Duration,
        reduce_motion: bool,
    ) -> bool {
        let speed = crate::motion::AppMotionSpeed::Standard;
        // A drag or a viewport resize can replace the scroll position between
        // frames. The old activity must not move it back on the following tick.
        if animation.position != self.scroll_offset {
            return false;
        }
        let target = animation.target.min(self.max_scroll_extent);
        let (position, velocity) = crate::motion::sample_spring(
            self.scroll_offset,
            target,
            animation.velocity,
            speed.spatial_stiffness(),
            speed.spatial_damping_ratio(),
            elapsed.as_secs_f64(),
        );
        let settled = (position - target).abs() <= crate::motion::MOTION_DISTANCE_EPSILON
            && velocity.abs() <= crate::motion::MOTION_VELOCITY_EPSILON;
        if reduce_motion || settled {
            self.scroll_offset = target;
            self.scroll_velocity = 0.0;
            animation.velocity = 0.0;
            return false;
        }
        self.scroll_offset = position.clamp(0.0, self.max_scroll_extent);
        let hit_edge = self.scroll_offset != position;
        self.scroll_velocity = if hit_edge { 0.0 } else { velocity };
        animation.position = self.scroll_offset;
        animation.velocity = self.scroll_velocity;
        !hit_edge
    }

    /// Build a persistent menu model once; refresh entries when selection or
    /// enabled actions change, then forward pointer/keyboard events to it.
    pub fn desktop_menu(&self, platform: AppMenuPlatform, rtl: bool) -> AppAdaptiveActionMenu {
        let mut menu = AppAdaptiveActionMenu::new(self.desktop_menu_entries(), platform);
        menu.semantic_label = Some(self.count_label());
        menu.rtl = rtl;
        menu
    }

    /// Resolve the desktop selection menu using Flutter's default compact
    /// visual density. Feed the result to both painting and pointer dispatch.
    pub fn desktop_menu_geometry(
        &self,
        menu: &AppAdaptiveActionMenu,
        trigger: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        text_scale: f64,
        measure: &mut TextMeasure<'_>,
    ) -> AppActionMenuGeometry {
        menu.geometry(trigger, viewport, insets, true, text_scale, measure)
    }
    pub fn desktop_menu_entries(&self) -> Vec<AppActionMenuEntry> {
        let mut toggle = AppActionMenuItem::new(self.toggle_key(), self.select_all_text());
        toggle.enabled = self.select_all_enabled;
        let mut entries = vec![AppActionMenuEntry::Item(toggle)];
        if !self.actions.is_empty() {
            entries.push(AppActionMenuEntry::Divider);
        }
        entries.extend(self.actions.iter().map(|action| {
            let mut item = AppActionMenuItem::new(self.action_key(action), &action.label);
            item.enabled = action.enabled;
            item.destructive = action.destructive;
            AppActionMenuEntry::Item(item)
        }));
        entries
    }
    pub fn handle_menu_event(&mut self, event: AppActionMenuEvent) -> Option<MultiSelectEvent> {
        match event {
            AppActionMenuEvent::Opened => {
                self.menu_open = true;
                Some(MultiSelectEvent::OpenMenu)
            }
            AppActionMenuEvent::Closed => {
                self.menu_open = false;
                Some(MultiSelectEvent::CloseMenu)
            }
            AppActionMenuEvent::Selected(key) => {
                self.menu_open = false;
                self.handle_command(&Command::Click { key }, false)
            }
            _ => None,
        }
    }

    /// Mount one desktop menu panel at the bounds returned by `menu.geometry`.
    /// The menu model supplies row keys, clipping, focus and selection events.
    pub fn menu_panel_view(
        &self,
        base: &str,
        geometry: &AppActionMenuGeometry,
        icons: &AppMultiSelectIconSlots,
        focused_key: Option<&str>,
    ) -> Option<View> {
        self.menu_panel_view_with_tint(base, geometry, icons, focused_key, None)
    }

    /// Supply the host's resolved ColorScheme.surfaceTint. With no explicit
    /// tint, the renderer resolves the current theme's surface tint.
    pub fn menu_panel_view_with_tint(
        &self,
        base: &str,
        geometry: &AppActionMenuGeometry,
        icons: &AppMultiSelectIconSlots,
        focused_key: Option<&str>,
        surface_tint: Option<[u8; 4]>,
    ) -> Option<View> {
        assert_eq!(icons.actions.len(), self.actions.len());
        let panel = geometry.panels.first()?;
        let metrics = geometry.metrics;
        let width = panel.bounds.width();
        let mut children = Vec::new();
        for row in &panel.rows {
            let y = row.bounds.y0 - panel.bounds.y0;
            let row_height = row.bounds.height();
            let row_key = format!("{base}.menu.0.row.{}", row.index);
            if row.index == 1 && !self.actions.is_empty() {
                children.push(place(
                    View::new(
                        format!("{row_key}:divider"),
                        Widget::Surface {
                            color: ColorRole::OutlineVariant,
                            radius: 0.0,
                        },
                    )
                    .with_surface_alpha(0.45),
                    0.0,
                    y + (row_height - 1.0) / 2.0,
                    width,
                    1.0,
                ));
                continue;
            }
            let (label, icon, enabled, destructive) = if row.index == 0 {
                (
                    self.select_all_text(),
                    if self.all_selected() {
                        &icons.clear_selection
                    } else {
                        &icons.select_all
                    },
                    self.select_all_enabled,
                    false,
                )
            } else {
                let index = row.index.checked_sub(2)?;
                let action = self.actions.get(index)?;
                (
                    action.label.as_str(),
                    icons.actions.get(index)?,
                    action.enabled,
                    action.destructive,
                )
            };
            if focused_key == Some(row_key.as_str()) {
                children.push(place(
                    View::new(
                        format!("{row_key}:focus"),
                        Widget::Surface {
                            color: ColorRole::OnSurface,
                            radius: metrics.item_radius as f32,
                        },
                    )
                    .with_surface_alpha(0.08),
                    0.0,
                    y,
                    width,
                    row_height,
                ));
            }
            let model_focus = focused_key == Some(row_key.as_str());
            let mut state = material_state(ColorRole::OnSurface, metrics.item_radius as f32);
            if model_focus {
                state.hover_opacity = 0.0;
                state.focus_opacity = 0.0;
            }
            children.push(place(
                target(row_key.clone(), label, enabled && self.menu_open)
                    .with_hit_target_style(state),
                0.0,
                y,
                width,
                row_height,
            ));
            let icon_x = if geometry.rtl {
                width - metrics.horizontal_padding - metrics.icon_size
            } else {
                metrics.horizontal_padding
            };
            let color = if destructive {
                ColorRole::Error
            } else {
                ColorRole::OnSurface
            };
            children.push(colored_icon(
                icon,
                &format!("{row_key}:icon"),
                icon_x,
                y + (row_height - metrics.icon_size) / 2.0,
                metrics.icon_size,
                color,
                enabled,
            ));
            let text_x = if geometry.rtl {
                metrics.horizontal_padding
            } else {
                icon_x + metrics.icon_size + metrics.icon_gap
            };
            let text_width =
                (width - 2.0 * metrics.horizontal_padding - metrics.icon_size - metrics.icon_gap)
                    .max(0.0);
            children.push(
                place(
                    menu_text(format!("{row_key}:label"), label, color),
                    text_x,
                    y + (row_height - 20.0 * geometry.text_scale) / 2.0,
                    text_width,
                    20.0 * geometry.text_scale,
                )
                .disabled(!enabled)
                .with_semantics_excluded()
                .with_clip_radii(CornerRadii::default()),
            );
        }
        let radius = metrics.menu_radius as f32;
        let height = panel.bounds.height() * panel.height_factor;
        children.push(menu_panel_border(
            format!("{base}.menu.0.border"),
            radius,
            width,
            height,
        ));
        Some(
            menu_panel_surface(
                format!("{base}.menu.0"),
                radius,
                panel.opacity,
                surface_tint,
            )
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(height as f32),
                ..Layout::default()
            })
            .with_children(children),
        )
    }

    /// Use measured label widths and icon slots to mount the actual adaptive
    /// bar. The host forwards horizontal drags to `set_scroll_metrics`.
    pub fn bar_view_measured(&mut self, options: &AppMultiSelectViewOptions) -> View {
        assert_eq!(options.icons.actions.len(), self.actions.len());
        let width = options.width.max(0.0);
        let rtl = options.rtl;
        let count = self.count_label();
        let mut children = Vec::new();
        self.overflow_layout_pending = false;
        if options.desktop {
            let button_width = 12.0 + 18.0 + 8.0 + options.count_label_width.max(0.0) + 12.0;
            let x = if rtl { width - button_width } else { 0.0 };
            let icon_x = x + if rtl { button_width - 30.0 } else { 12.0 };
            let label_x = x + if rtl { 12.0 } else { 38.0 };
            children.push(place(
                target(self.menu_key(), &count, true)
                    .with_hit_target_style(material_state(ColorRole::Primary, 999.0)),
                x,
                16.0,
                button_width,
                32.0,
            ));
            children.push(colored_icon(
                &options.icons.checklist,
                &format!("{}:checklist", self.key),
                icon_x,
                23.0,
                18.0,
                ColorRole::Primary,
                true,
            ));
            children.push(
                place(
                    bar_text(format!("{}:count", self.key), &count, ColorRole::Primary),
                    label_x,
                    22.0,
                    options.count_label_width,
                    20.0,
                )
                .with_semantics_excluded(),
            );
            return View::group(self.key.clone(), children).with_layout(Layout {
                width: Some(width as f32),
                height: Some(AppPinnedMultiSelectLayout::ACTION_BAR_HEIGHT as f32),
                ..Layout::default()
            });
        }
        let toggle_width = (options.select_all_label_width.max(0.0) + 24.0).max(64.0);
        let count_width = options.count_label_width.max(0.0);
        let prefix = 8.0 + toggle_width + count_width + 4.0;
        let available = (width - prefix - 4.0).max(0.0);
        let track_width =
            self.actions.len() as f64 * 48.0 + self.actions.len().saturating_sub(1) as f64 * 4.0;
        // Flutter updates overflow from the scroll position after layout. The
        // current viewport already includes the space taken by the more button.
        let more = self.has_hidden_actions();
        let viewport = (available - if more { 48.0 } else { 0.0 }).max(0.0);
        self.set_scroll_metrics(
            self.scroll_offset,
            viewport,
            (track_width - viewport).max(0.0),
        );
        // Flutter updates the overflow control after layout. Request the
        // next frame even when there is no selection animation to drive it.
        self.overflow_layout_pending = more != self.has_hidden_actions();
        let position = |start: f64, extent: f64| if rtl { width - start - extent } else { start };
        let toggle_x = position(8.0, toggle_width);
        let toggle_key = self.toggle_key();
        children.push(place(
            target(
                toggle_key.clone(),
                self.select_all_text(),
                self.select_all_enabled,
            )
            .with_hit_target_style(
                self.mobile_state(&toggle_key, ColorRole::Primary, 999.0)
                    .with_bounds(Bounds::new(0.0, 4.0, toggle_width as f32, 40.0)),
            ),
            toggle_x,
            8.0,
            toggle_width,
            48.0,
        ));
        if self.select_all_enabled {
            children.extend(self.android_ink_layers(
                &toggle_key,
                Rect::new(toggle_x, 12.0, toggle_x + toggle_width, 52.0),
                999.0,
                ColorRole::Primary,
            ));
        }
        children.push(
            place(
                bar_text(
                    format!("{}:toggle-label", self.key),
                    self.select_all_text(),
                    ColorRole::Primary,
                ),
                toggle_x + (toggle_width - options.select_all_label_width.max(0.0)) / 2.0,
                22.0,
                options.select_all_label_width,
                20.0,
            )
            .disabled(!self.select_all_enabled)
            .with_semantics_excluded(),
        );
        children.push(place(
            bar_text(
                format!("{}:count", self.key),
                &count,
                ColorRole::OnSurfaceVariant,
            ),
            position(8.0 + toggle_width, count_width),
            22.0,
            count_width,
            20.0,
        ));
        let mut action_children = Vec::new();
        let alignment = (viewport - track_width).max(0.0);
        for (index, action) in self.actions.iter().enumerate() {
            let logical = alignment + index as f64 * 52.0 - self.scroll_offset;
            let x = if rtl {
                viewport - logical - 48.0
            } else {
                logical
            };
            let color = if action.destructive {
                ColorRole::Error
            } else {
                ColorRole::OnSurface
            };
            let action_key = self.action_key(action);
            let mut hit = place(
                target(action_key.clone(), &action.label, action.enabled).with_hit_target_style(
                    self.mobile_state(&action_key, color, 20.0)
                        .with_bounds(Bounds::new(4.0, 4.0, 40.0, 40.0)),
                ),
                x,
                8.0,
                48.0,
                48.0,
            );
            if x + 48.0 <= 0.0 || x >= viewport {
                hit = hit.disabled(true).with_semantics_excluded();
            }
            action_children.push(hit);
            if action.enabled {
                action_children.extend(self.android_ink_layers(
                    &action_key,
                    Rect::new(x + 4.0, 12.0, x + 44.0, 52.0),
                    20.0,
                    color,
                ));
            }
            action_children.push(colored_icon(
                &options.icons.actions[index],
                &format!("{}:action-icon:{}", self.key, action.key),
                x + 12.0,
                20.0,
                24.0,
                color,
                action.enabled,
            ));
        }
        children.push(
            place(
                View::group(format!("{}:action-viewport", self.key), action_children),
                position(prefix, viewport),
                0.0,
                viewport,
                64.0,
            )
            .with_hard_clip_rect(),
        );
        if more {
            let x = position(prefix + viewport, 48.0);
            let more_key = self.more_key();
            children.push(place(
                target(more_key.clone(), "更多操作", true).with_hit_target_style(
                    self.mobile_state(&more_key, ColorRole::OnSurfaceVariant, 20.0)
                        .with_bounds(Bounds::new(4.0, 4.0, 40.0, 40.0)),
                ),
                x,
                8.0,
                48.0,
                48.0,
            ));
            children.extend(self.android_ink_layers(
                &more_key,
                Rect::new(x + 4.0, 12.0, x + 44.0, 52.0),
                20.0,
                ColorRole::OnSurfaceVariant,
            ));
            children.push(colored_icon(
                &options.icons.more,
                &format!("{}:more-icon", self.key),
                x + 12.0,
                20.0,
                24.0,
                ColorRole::OnSurfaceVariant,
                true,
            ));
        }
        View::new(
            self.key.clone(),
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width as f32),
            height: Some(
                (AppPinnedMultiSelectLayout::ACTION_BAR_HEIGHT + options.safe_bottom.max(0.0))
                    as f32,
            ),
            ..Layout::default()
        })
        .with_children(children)
    }
    /// On desktop, mount `menu_view` in an overlay when `menu_open` is true.
    pub fn bar_view(&self, desktop: bool, rtl: bool) -> View {
        let children = if desktop {
            vec![View::button(
                self.menu_key(),
                self.count_label(),
                ButtonStyle::Text,
            )]
        } else {
            let mut children = vec![
                View::button(self.toggle_key(), self.select_all_text(), ButtonStyle::Text)
                    .disabled(!self.select_all_enabled),
                View::text(format!("{}:count", self.key), self.count_label(), 14.0),
            ];
            children.extend(self.actions.iter().map(|action| {
                View::button(self.action_key(action), &action.label, ButtonStyle::Text)
                    .disabled(!action.enabled)
            }));
            if self.has_hidden_actions() {
                children.push(View::button(self.more_key(), "更多操作", ButtonStyle::Text));
            }
            children
        };
        View::new(
            self.key.clone(),
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            direction: Direction::Row,
            rtl,
            height: Some(AppPinnedMultiSelectLayout::ACTION_BAR_HEIGHT as f32),
            gap: 4.0,
            padding: if desktop { 24.0 } else { 8.0 },
            ..Layout::default()
        })
        .with_children(children)
    }
    pub fn menu_view(&self, rtl: bool) -> View {
        let mut children = vec![
            View::button(self.toggle_key(), self.select_all_text(), ButtonStyle::Text)
                .disabled(!self.select_all_enabled),
        ];
        if !self.actions.is_empty() {
            children.push(View::new(format!("{}:divider", self.key), Widget::Divider));
        }
        children.extend(self.actions.iter().map(|action| {
            View::button(self.action_key(action), &action.label, ButtonStyle::Text)
                .disabled(!action.enabled)
        }));
        View::new(
            format!("{}:menu-surface", self.key),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius: 12.0,
            },
        )
        .with_layout(Layout {
            direction: Direction::Column,
            rtl,
            padding: 8.0,
            ..Layout::default()
        })
        .with_children(children)
    }
    pub fn handle_command(&mut self, command: &Command, desktop: bool) -> Option<MultiSelectEvent> {
        let Command::Click { key } = command else {
            return None;
        };
        if desktop && *key == self.menu_key() {
            self.menu_open = !self.menu_open;
            return Some(if self.menu_open {
                MultiSelectEvent::OpenMenu
            } else {
                MultiSelectEvent::CloseMenu
            });
        }
        if *key == self.more_key() && !desktop {
            self.show_next_actions();
            return None;
        }
        if *key == self.toggle_key() && self.select_all_enabled {
            self.menu_open = false;
            return Some(MultiSelectEvent::ToggleSelectAll);
        }
        let action = self
            .actions
            .iter()
            .find(|action| action.enabled && self.action_key(action) == *key)?;
        let action_key = action.key.clone();
        self.menu_open = false;
        Some(MultiSelectEvent::Action(action_key))
    }
}

fn colored_icon(
    icon: &View,
    key: &str,
    x: f64,
    y: f64,
    size: f64,
    color: ColorRole,
    enabled: bool,
) -> View {
    let mut result = slot(icon, key, x, y, size).disabled(!enabled);
    if let Widget::Icon {
        color: icon_color, ..
    } = &mut result.widget
    {
        *icon_color = color;
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinnedMultiSelectFrame {
    pub content_bottom_padding: f64,
    pub bar_opacity: f64,
    pub bar_translation_y: f64,
    pub show_bar: bool,
}

/// Host keeps the child and the bar keyed while selection visibility changes.
#[derive(Debug, Clone)]
pub struct AppPinnedMultiSelectLayout {
    pub key: String,
    pub action_bar: AppAdaptiveMultiSelectActionBar,
    progress: f64,
    motion: crate::motion::AppMotionEffectController,
    visible: bool,
    animating: bool,
    bar_progress: f64,
    exiting_bar: Option<AppAdaptiveMultiSelectActionBar>,
}
impl AppPinnedMultiSelectLayout {
    pub const ACTION_BAR_HEIGHT: f64 = 64.0;
    pub const TRANSITION_DURATION: Duration =
        crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION;
    pub fn new(key: impl Into<String>, action_bar: AppAdaptiveMultiSelectActionBar) -> Self {
        let visible = action_bar.selected_count > 0;
        let progress = if visible { 1.0 } else { 0.0 };
        Self {
            key: key.into(),
            action_bar,
            progress,
            motion: crate::motion::AppMotionEffectController::new(Self::values(progress), false),
            visible,
            animating: false,
            bar_progress: progress,
            exiting_bar: None,
        }
    }
    fn values(progress: f64) -> crate::motion::AppMotionValues {
        crate::motion::AppMotionValues {
            offset: (0.0, progress),
            opacity: progress,
            ..Default::default()
        }
    }
    pub fn set_selected_count(&mut self, count: usize, reduce_motion: bool) {
        if self.visible && count == 0 {
            self.action_bar.menu_open = false;
            self.exiting_bar = Some(self.action_bar.clone());
        }
        self.action_bar.selected_count = count;
        let visible = count > 0;
        if visible == self.visible && !reduce_motion {
            return;
        }
        self.visible = visible;
        let target = if visible { 1.0 } else { 0.0 };
        self.motion.set_reduce_motion(reduce_motion);
        self.motion
            .animate_to(Self::values(target), None, None, None);
        if visible {
            self.exiting_bar = None;
        }
        self.animating = self.motion.is_animating();
        if !self.animating {
            self.progress = target;
            self.bar_progress = target;
            self.exiting_bar = None;
        }
    }
    pub fn needs_animation(&self) -> bool {
        self.animating
            || (self.visible && self.action_bar.overflow_layout_pending)
            || self.action_bar.android_ink_is_animating()
            || self
                .exiting_bar
                .as_ref()
                .is_some_and(|bar| bar.android_ink_is_animating())
    }

    /// Departing controls retain their paint state but accept no new input.
    pub fn observe_android_input(
        &mut self,
        tree: &UiTree,
        input: &Input,
        reduced_motion: bool,
        fixed_seed: Option<f64>,
    ) {
        if self.visible {
            self.action_bar
                .observe_android_input(tree, input, reduced_motion, fixed_seed);
        }
    }

    /// Advance the currently mounted action strip, including its exit transition.
    pub fn advance_action_scroll(
        &mut self,
        animation: &mut AppMultiSelectScrollAnimation,
        elapsed: Duration,
        reduce_motion: bool,
    ) -> bool {
        self.exiting_bar
            .as_mut()
            .unwrap_or(&mut self.action_bar)
            .advance_scroll(animation, elapsed, reduce_motion)
    }
    pub fn advance(
        &mut self,
        elapsed: Duration,
        desktop: bool,
        bottom_safe_area: f64,
        reduce_motion: bool,
    ) -> PinnedMultiSelectFrame {
        self.action_bar.advance_android_ink(elapsed, reduce_motion);
        if let Some(bar) = &mut self.exiting_bar {
            bar.advance_android_ink(elapsed, reduce_motion);
        }
        if self.animating {
            self.motion.set_reduce_motion(reduce_motion);
            let values = self.motion.advance(elapsed);
            self.progress = values.offset.1;
            self.bar_progress = values.paint_opacity();
            self.animating = self.motion.is_animating();
            if !self.animating {
                self.exiting_bar = None;
            }
        }
        self.frame(desktop, bottom_safe_area)
    }
    pub fn frame(&self, desktop: bool, bottom_safe_area: f64) -> PinnedMultiSelectFrame {
        let reserved = Self::ACTION_BAR_HEIGHT + if desktop { 0.0 } else { bottom_safe_area };
        PinnedMultiSelectFrame {
            content_bottom_padding: reserved * self.progress.max(0.0),
            bar_opacity: self.bar_progress,
            bar_translation_y: reserved * 0.25 * (1.0 - self.progress),
            show_bar: self.visible || self.bar_progress > 0.0 || self.exiting_bar.is_some(),
        }
    }
    pub fn view(&self, child: View, desktop: bool, rtl: bool) -> View {
        let mut children = vec![
            View::group(format!("{}:content", self.key), [child]).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ];
        let frame = self.frame(desktop, 0.0);
        if frame.show_bar {
            let mut bar = self
                .exiting_bar
                .as_ref()
                .unwrap_or(&self.action_bar)
                .bar_view(desktop, rtl)
                .with_opacity(frame.bar_opacity as f32)
                .with_translation(
                    0.0,
                    (frame.content_bottom_padding - Self::ACTION_BAR_HEIGHT
                        + frame.bar_translation_y) as f32,
                );
            if !self.visible {
                bar = bar.with_input_excluded().with_semantics_excluded();
            }
            children.push(
                View::group(format!("{}:pinned-bar", self.key), [bar]).with_layout(Layout {
                    height: Some(frame.content_bottom_padding as f32),
                    ..Layout::default()
                }),
            );
        }
        View::group(self.key.clone(), children).with_layout(Layout {
            direction: Direction::Column,
            rtl,
            ..Layout::default()
        })
    }

    /// The host calls `advance` on animation frames and mounts this view in a
    /// known-sized region; the child keeps its key as the bottom inset changes.
    pub fn view_measured(
        &mut self,
        child: View,
        width: f64,
        height: f64,
        options: &AppMultiSelectViewOptions,
    ) -> View {
        let width = width.max(0.0);
        let height = height.max(0.0);
        let frame = self.frame(options.desktop, options.safe_bottom.max(0.0));
        let content_height = (height - frame.content_bottom_padding).max(0.0);
        let mut children = vec![place(
            View::group(
                format!("{}:content", self.key),
                [place(child, 0.0, 0.0, width, content_height)],
            ),
            0.0,
            0.0,
            width,
            content_height,
        )];
        if frame.show_bar {
            let bar_height = Self::ACTION_BAR_HEIGHT
                + if options.desktop {
                    0.0
                } else {
                    options.safe_bottom.max(0.0)
                };
            let active_bar = self.exiting_bar.as_mut().unwrap_or(&mut self.action_bar);
            let mut bar_options = options.clone();
            bar_options.width = if options.desktop {
                (width - 48.0).max(0.0)
            } else {
                width
            };
            let bar = active_bar.bar_view_measured(&bar_options);
            let bar_x = if options.desktop { 24.0 } else { 0.0 };
            let mut contents = vec![place(bar, bar_x, 0.0, bar_options.width, bar_height)];
            if options.desktop {
                contents.push(place(
                    View::new(
                        format!("{}:top-border", self.key),
                        Widget::Surface {
                            color: ColorRole::OutlineVariant,
                            radius: 0.0,
                        },
                    )
                    .with_semantics_excluded(),
                    0.0,
                    0.0,
                    width,
                    1.0,
                ));
            }
            let outer = if options.desktop {
                Widget::Surface {
                    color: ColorRole::SurfaceContainer,
                    radius: 0.0,
                }
            } else {
                // The mobile action bar already paints its full safe-area
                // surface; a second fill changes fractional-edge coverage.
                Widget::Group
            };
            let mut surface = View::new(format!("{}:pinned-bar", self.key), outer)
                .with_children(contents)
                .with_opacity(frame.bar_opacity as f32);
            if !self.visible {
                surface = surface.with_input_excluded().with_semantics_excluded();
            }
            children.push(place(
                surface,
                0.0,
                height - bar_height + frame.bar_translation_y,
                width,
                bar_height,
            ));
        }
        View::group(self.key.clone(), children)
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(height as f32),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }
}

#[test]
fn expressive_layout_pinned_bar_reversal_hides_departing_actions() {
    let bar = AppAdaptiveMultiSelectActionBar::new("bar", 0, 4, vec![]);
    let mut layout = AppPinnedMultiSelectLayout::new("files", bar);
    let content = || View::text("file", "项目", 14.0);
    let options = AppMultiSelectViewOptions {
        width: 400.0,
        desktop: true,
        rtl: false,
        safe_bottom: 0.0,
        select_all_label_width: 32.0,
        count_label_width: 60.0,
        icons: AppMultiSelectIconSlots {
            checklist: View::text("check", "✓", 14.0),
            select_all: View::text("all", "全选", 14.0),
            clear_selection: View::text("clear", "清空", 14.0),
            more: View::text("more", "更多", 14.0),
            actions: vec![],
        },
    };
    layout.set_selected_count(1, false);
    let entering = layout.advance(Duration::from_millis(80), true, 0.0, false);
    assert!((0.0..64.0).contains(&entering.content_bottom_padding));
    let velocity = layout.motion.velocity();
    layout.action_bar.menu_open = true;
    layout.set_selected_count(0, false);
    assert!(!layout.action_bar.menu_open);
    assert_eq!(layout.motion.velocity(), velocity);
    assert_eq!(layout.frame(true, 0.0).bar_opacity, entering.bar_opacity);
    let mut tree = UiTree::default();
    for view in [
        layout.view(content(), true, false),
        layout.view_measured(content(), 400.0, 600.0, &options),
    ] {
        tree.reconcile(view).unwrap();
        tree.layout(ui_core::Size::new(400.0, 600.0), |_, _, _| {
            ui_core::Size::new(30.0, 16.0)
        })
        .unwrap();
        assert!(tree.focus(&layout.action_bar.menu_key()).is_err());
        let snapshot = tree.snapshot(0);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.key == layout.action_bar.menu_key())
        );
        assert!(
            !snapshot
                .semantic_nodes()
                .any(|n| n.key == layout.action_bar.menu_key())
        );
    }
    let exit = layout.advance(Duration::from_millis(35), false, 20.0, false);
    assert!(exit.show_bar && exit.bar_opacity < entering.bar_opacity);
    layout.set_selected_count(2, false);
    assert_eq!(
        layout.frame(false, 20.0).bar_translation_y,
        exit.bar_translation_y
    );
    let shown = layout.advance(Duration::from_secs(1), false, 20.0, false);
    assert_eq!(shown.content_bottom_padding, 84.0);
    layout.set_selected_count(0, false);
    let hidden = layout.advance(Duration::from_secs(1), false, 20.0, false);
    assert!(!hidden.show_bar && !layout.needs_animation());
    layout.set_selected_count(1, false);
    layout.set_selected_count(0, false);
    assert!(!layout.frame(true, 0.0).show_bar);
    layout.set_selected_count(1, false);
    layout.set_selected_count(1, true);
    assert_eq!(layout.frame(true, 0.0).bar_opacity, 1.0);
    assert!(!layout.needs_animation());

    // A snapped selection still needs the first post-layout overflow update.
    let mut narrow = options;
    narrow.desktop = false;
    narrow.width = 180.;
    for key in ["copy", "move"] {
        layout.action_bar.actions.push(AppMultiSelectAction {
            key: key.into(),
            label: key.into(),
            icon: key.into(),
            enabled: true,
            destructive: false,
        });
        narrow.icons.actions.push(View::text(key, key, 14.));
    }
    layout.view_measured(content(), 180., 160., &narrow);
    assert!(layout.needs_animation());
    layout.view_measured(content(), 180., 160., &narrow);
    assert!(layout.action_bar.has_hidden_actions());
    assert!(!layout.needs_animation());
}

#[test]
fn expressive_layout_overflow_scroll_inherits_velocity() {
    let mut bar = AppAdaptiveMultiSelectActionBar::new("tools", 1, 4, vec![]);
    bar.set_scroll_metrics(0.0, 150.0, 640.0);
    let mut first = bar.begin_show_next_actions();
    assert!(bar.advance_scroll(&mut first, Duration::from_millis(70), false));
    let before = bar.scroll_offset;
    let mut second = bar.begin_show_next_actions();
    assert_eq!(second.velocity, first.velocity);
    assert!(bar.advance_scroll(&mut second, Duration::from_millis(4), false));
    assert!(bar.scroll_offset > before + 1.5);
    bar.advance_scroll(&mut second, Duration::from_millis(260), false);
    assert!(bar.scroll_offset > second.target);
    assert!(!bar.advance_scroll(&mut second, Duration::from_secs(1), false));
    assert_eq!(bar.scroll_offset, second.target);
    let mut interrupted = bar.begin_show_next_actions();
    bar.advance_scroll(&mut interrupted, Duration::from_millis(42), false);
    bar.set_scroll_metrics(90.0, 150.0, 640.0);
    assert!(!bar.advance_scroll(&mut interrupted, Duration::from_millis(16), false));
    assert_eq!(bar.scroll_offset, 90.0);
    assert_eq!(bar.begin_show_next_actions().velocity, 0.0);
    bar.set_scroll_metrics(590.0, 150.0, 640.0);
    let mut last = bar.begin_show_next_actions();
    assert!(!bar.advance_scroll(&mut last, Duration::ZERO, true));
    assert_eq!(bar.scroll_offset, 640.0);
    assert!(!bar.has_hidden_actions());
}
