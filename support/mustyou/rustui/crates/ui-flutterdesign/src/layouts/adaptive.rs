use super::{GridPadding, GridRect};
use std::time::Duration;
use ui_core::{AbsolutePosition, ColorRole, Command, CornerRadii, Layout, View, Widget};

pub const APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH: f64 = 24.0;
pub const APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH: f64 = 32.0;
pub const APP_VERTICAL_SPLIT_RATIO_HANDLE_STATE_DURATION: Duration = Duration::from_millis(120);

pub use ui_core::model::SplitHandleStyle as AppSplitRatioHandleStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitHandleKey {
    Left,
    Right,
    Home,
    End,
}

/// Theme colors used by the handle's retained visual nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppSplitRatioHandleColors {
    pub outline_variant: [u8; 4],
    pub primary: [u8; 4],
    pub on_surface_variant: [u8; 4],
    pub on_primary: [u8; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SplitHandleVisual {
    width: f64,
    height: f64,
    active_color: f64,
}

impl SplitHandleVisual {
    fn values(self) -> crate::motion::AppMotionValues {
        crate::motion::AppMotionValues {
            offset: (self.width, self.height),
            opacity: self.active_color,
            ..Default::default()
        }
    }
}

/// Ratio is controlled by the caller. Drag feedback outside the range is only
/// visual; keyboard steps and the commit value are always clamped.
#[derive(Debug, Clone)]
pub struct AppVerticalSplitRatioHandle {
    pub ratio: f64,
    pub available_extent: f64,
    pub min_ratio: f64,
    pub max_ratio: f64,
    pub reset_ratio: f64,
    pub style: AppSplitRatioHandleStyle,
    drag_start: f64,
    drag_delta: f64,
    dragging: bool,
    overscroll: f64,
    overscroll_velocity: f64,
    returning: bool,
    hovered: bool,
    keyboard_focused: bool,
    hover_suppressed: bool,
    route_hover_suppressed: bool,
    route_current: bool,
    visual: SplitHandleVisual,
    visual_motion: crate::motion::AppMotionEffectController,
    visual_target: SplitHandleVisual,
    visual_initialized: bool,
    visual_moving: bool,
}
impl AppVerticalSplitRatioHandle {
    pub const STEP: f64 = 8.0;
    pub const LARGE_STEP: f64 = 32.0;
    pub const MIN_HEIGHT: f64 = 96.0;
    pub const OVERSCROLL_FACTOR: f64 = 0.2;
    pub const OVERSCROLL_LIMIT: f64 = 24.0;

    /// Flutter semantics presents the clamped ratio as an integer percentage.
    pub fn format_percentage(ratio: f64) -> String {
        format!("{}%", (ratio * 100.0).round() as i64)
    }

    pub fn new(ratio: f64, available_extent: f64) -> Self {
        let visual = SplitHandleVisual {
            width: 4.0,
            height: 60.0,
            active_color: 0.0,
        };
        Self {
            ratio,
            available_extent,
            min_ratio: 1.0 / 7.0,
            max_ratio: 6.0 / 7.0,
            reset_ratio: 0.3,
            style: AppSplitRatioHandleStyle::Standard,
            drag_start: 0.0,
            drag_delta: 0.0,
            dragging: false,
            overscroll: 0.0,
            overscroll_velocity: 0.0,
            returning: false,
            hovered: false,
            keyboard_focused: false,
            hover_suppressed: false,
            route_hover_suppressed: false,
            route_current: true,
            visual,
            visual_motion: crate::motion::AppMotionEffectController::new(visual.values(), false),
            visual_target: visual,
            visual_initialized: false,
            visual_moving: false,
        }
    }
    fn extent(&self) -> f64 {
        self.available_extent.max(1.0)
    }
    pub fn clamped_ratio(&self) -> f64 {
        self.ratio.clamp(self.min_ratio, self.max_ratio)
    }
    pub fn overscroll(&self) -> f64 {
        self.overscroll
    }
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }
    pub fn is_animating(&self) -> bool {
        self.returning || self.visual_moving
    }
    pub fn hit_width(&self) -> f64 {
        match self.style {
            AppSplitRatioHandleStyle::Standard => APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH,
            AppSplitRatioHandleStyle::Navigation => APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH,
        }
    }
    pub fn semantics_value(&self) -> String {
        Self::format_percentage(self.clamped_ratio())
    }
    pub fn semantics_increased_value(&self) -> String {
        Self::format_percentage(
            (self.clamped_ratio() + Self::STEP / self.extent()).min(self.max_ratio),
        )
    }
    pub fn semantics_decreased_value(&self) -> String {
        Self::format_percentage(
            (self.clamped_ratio() - Self::STEP / self.extent()).max(self.min_ratio),
        )
    }
    /// Commit the value emitted by a mounted slider or accessibility action.
    pub fn set_ratio(&mut self, value: f64) -> f64 {
        self.ratio = value.clamp(self.min_ratio, self.max_ratio);
        self.ratio
    }
    pub fn semantic_increase(&mut self) -> f64 {
        self.set_ratio(self.clamped_ratio() + Self::STEP / self.extent())
    }
    pub fn semantic_decrease(&mut self) -> f64 {
        self.set_ratio(self.clamped_ratio() - Self::STEP / self.extent())
    }
    pub fn control_key(key: &str) -> String {
        format!("{key}:control")
    }
    /// Apply a keyboard or accessibility value emitted by the mounted control.
    pub fn handle_command(&mut self, key: &str, command: &Command) -> Option<f64> {
        match command {
            Command::ChangeNumber { key: source, value } if *source == Self::control_key(key) => {
                Some(self.set_ratio(f64::from(*value)))
            }
            _ => None,
        }
    }

    fn visual_target(&self) -> SplitHandleVisual {
        let hovered = self.hovered && !self.hover_suppressed;
        let (width, height) = self.bar_size(hovered, self.keyboard_focused);
        SplitHandleVisual {
            width,
            height,
            active_color: if self.dragging || self.keyboard_focused || hovered {
                1.0
            } else {
                0.0
            },
        }
    }
    fn update_visual_target(&mut self, reduce_motion: bool) {
        let target = self.visual_target();
        if !self.visual_initialized || reduce_motion {
            self.visual = target;
            self.visual_motion.jump_to(target.values());
            self.visual_target = target;
            self.visual_moving = false;
            self.visual_initialized = true;
        } else if target != self.visual_target {
            self.visual_motion
                .animate_to(target.values(), None, None, None);
            self.visual_target = target;
            self.visual_moving = true;
        }
    }

    /// Feed real mouse enter/exit and keyboard-focus state from the host tree.
    pub fn set_hovered(&mut self, hovered: bool, reduce_motion: bool) {
        if self.hovered != hovered {
            self.hovered = hovered;
            if !self.route_hover_suppressed {
                self.hover_suppressed = false;
            }
        }
        self.update_visual_target(reduce_motion);
    }
    pub fn pointer_moved(&mut self, delta_x: f64, delta_y: f64, reduce_motion: bool) {
        if self.route_current && self.route_hover_suppressed && (delta_x != 0.0 || delta_y != 0.0) {
            self.route_hover_suppressed = false;
            self.hover_suppressed = false;
            self.hovered = true;
            self.update_visual_target(reduce_motion);
        }
    }
    pub fn set_keyboard_focused(&mut self, focused: bool, reduce_motion: bool) {
        self.keyboard_focused = focused;
        if focused {
            self.hover_suppressed = false;
        }
        self.update_visual_target(reduce_motion);
    }
    pub fn pointer_down(&mut self, reduce_motion: bool) {
        self.keyboard_focused = false;
        self.update_visual_target(reduce_motion);
    }
    pub fn start_drag(&mut self) {
        self.drag_start = self.clamped_ratio();
        self.drag_delta = 0.0;
        self.dragging = true;
        self.overscroll = 0.0;
        self.overscroll_velocity = 0.0;
        self.returning = false;
        self.keyboard_focused = false;
        self.hover_suppressed = false;
        self.update_visual_target(false);
    }
    pub fn drag_by(&mut self, dx: f64) -> f64 {
        if !self.dragging {
            return self.clamped_ratio();
        }
        self.drag_delta += dx;
        let raw = self.drag_start + self.drag_delta / self.extent();
        let ratio = raw.clamp(self.min_ratio, self.max_ratio);
        self.overscroll = ((raw - ratio) * self.extent() * Self::OVERSCROLL_FACTOR)
            .clamp(-Self::OVERSCROLL_LIMIT, Self::OVERSCROLL_LIMIT);
        self.ratio = ratio;
        ratio
    }
    /// Returns whether a drag ended and the caller should send onChangeEnd.
    pub fn end_drag(&mut self, reduce_motion: bool) -> bool {
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        self.keyboard_focused = false;
        self.hover_suppressed = true;
        self.update_visual_target(reduce_motion);
        if reduce_motion {
            self.overscroll = 0.0;
            self.returning = false;
        } else {
            self.overscroll_velocity = 0.0;
            self.returning = true;
        }
        true
    }
    pub fn advance(&mut self, elapsed: Duration) -> f64 {
        if self.visual_moving {
            let values = self.visual_motion.advance(elapsed);
            self.visual = SplitHandleVisual {
                width: values.offset.0,
                height: values.offset.1,
                active_color: values.paint_opacity(),
            };
            self.visual_moving = self.visual_motion.is_animating();
        }
        if self.returning {
            let (position, velocity) = crate::motion::sample_spring(
                self.overscroll,
                0.0,
                self.overscroll_velocity,
                crate::motion::AppMotionSpeed::Standard.spatial_stiffness(),
                crate::motion::AppMotionSpeed::Standard.spatial_damping_ratio(),
                elapsed.as_secs_f64(),
            );
            self.overscroll = position;
            self.overscroll_velocity = velocity;
            if position.abs() <= crate::motion::MOTION_DISTANCE_EPSILON
                && velocity.abs() <= crate::motion::MOTION_VELOCITY_EPSILON
            {
                self.overscroll = 0.0;
                self.overscroll_velocity = 0.0;
                self.returning = false;
            }
        }
        self.overscroll
    }
    pub fn key(&mut self, key: SplitHandleKey, shift: bool) -> f64 {
        self.keyboard_focused = true;
        self.hover_suppressed = false;
        self.update_visual_target(false);
        let step = if shift { Self::LARGE_STEP } else { Self::STEP } / self.extent();
        let value = match key {
            SplitHandleKey::Left => self.clamped_ratio() - step,
            SplitHandleKey::Right => self.clamped_ratio() + step,
            SplitHandleKey::Home => self.min_ratio,
            SplitHandleKey::End => self.max_ratio,
        };
        self.ratio = value.clamp(self.min_ratio, self.max_ratio);
        self.ratio
    }
    pub fn reset(&mut self) -> f64 {
        self.ratio = self.reset_ratio.clamp(self.min_ratio, self.max_ratio);
        self.ratio
    }
    pub fn route_changed(&mut self) {
        self.dragging = false;
        self.returning = false;
        self.overscroll = 0.0;
        self.overscroll_velocity = 0.0;
        self.hovered = false;
        self.keyboard_focused = false;
        self.hover_suppressed = true;
        self.route_hover_suppressed = true;
        self.update_visual_target(false);
    }
    pub fn set_route_current(&mut self, current: bool, reduce_motion: bool) {
        if current != self.route_current {
            self.route_current = current;
            self.route_changed();
            self.update_visual_target(reduce_motion);
        }
    }
    pub fn bar_size(&self, hovered: bool, keyboard_focused: bool) -> (f64, f64) {
        let grabbed = self.dragging || keyboard_focused;
        self.style.bar_size(hovered, grabbed)
    }

    /// Mount the interactive slider and visual handle in the retained tree.
    /// Feed pointer deltas through `start_drag`, `drag_by`, and `end_drag`.
    pub fn view(
        &mut self,
        key: &str,
        height: f64,
        semantic_label: &str,
        colors: AppSplitRatioHandleColors,
        reduce_motion: bool,
    ) -> View {
        self.update_visual_target(reduce_motion);
        let hit_width = self.hit_width();
        let height = height.max(Self::MIN_HEIGHT);
        let hit = View::new(
            Self::control_key(key),
            Widget::Slider {
                label: semantic_label.into(),
                value: self.clamped_ratio() as f32,
                min: self.min_ratio as f32,
                max: self.max_ratio as f32,
                step: (Self::STEP / self.extent()) as f32,
            },
        )
        .with_split_handle(0.0)
        .with_semantic_value(self.semantics_value())
        .with_opacity(0.0)
        .with_layout(Layout {
            width: Some(hit_width as f32),
            height: Some(height as f32),
            absolute: Some(AbsolutePosition {
                left: 0.0,
                top: 0.0,
            }),
            ..Layout::default()
        });
        let bar_left = (hit_width - self.visual.width) / 2.0 + self.overscroll;
        let bar_top = (height - self.visual.height) / 2.0;
        let lerp = |from: [u8; 4], to: [u8; 4], progress: f64| {
            std::array::from_fn(|index| {
                let start = f64::from(from[index]) / 255.0;
                let end = f64::from(to[index]) / 255.0;
                (start + (end - start) * progress) as f32
            })
        };
        let mut children = vec![hit];
        children.push(
            View::new(
                format!("{key}:bar"),
                Widget::Surface {
                    color: ColorRole::OutlineVariant,
                    radius: (self.visual.width / 2.0) as f32,
                },
            )
            .with_surface_radii(CornerRadii {
                top_left: (self.visual.width / 2.0) as f32,
                top_right: (self.visual.width / 2.0) as f32,
                bottom_right: (self.visual.width / 2.0) as f32,
                bottom_left: (self.visual.width / 2.0) as f32,
            })
            .with_surface_srgba(lerp(
                colors.outline_variant,
                colors.primary,
                self.visual.active_color,
            ))
            .with_input_excluded()
            .with_semantics_excluded()
            .with_layout(Layout {
                width: Some(self.visual.width as f32),
                height: Some(self.visual.height as f32),
                absolute: Some(AbsolutePosition {
                    left: bar_left as f32,
                    top: bar_top as f32,
                }),
                ..Layout::default()
            }),
        );
        if self.style == AppSplitRatioHandleStyle::Navigation {
            let color = lerp(
                colors.on_surface_variant,
                colors.on_primary,
                self.visual.active_color,
            );
            for dot in 0..3 {
                children.push(
                    View::new(
                        format!("{key}:grip:{dot}"),
                        Widget::Surface {
                            color: ColorRole::OnPrimary,
                            radius: 1.0,
                        },
                    )
                    .with_surface_radii(CornerRadii {
                        top_left: 1.0,
                        top_right: 1.0,
                        bottom_right: 1.0,
                        bottom_left: 1.0,
                    })
                    .with_surface_srgba(color)
                    .with_input_excluded()
                    .with_semantics_excluded()
                    .with_layout(Layout {
                        width: Some(2.0),
                        height: Some(2.0),
                        absolute: Some(AbsolutePosition {
                            left: (hit_width / 2.0 + self.overscroll - 1.0) as f32,
                            top: (height / 2.0 - 7.0 + f64::from(dot) * 6.0) as f32,
                        }),
                        ..Layout::default()
                    }),
                );
            }
        }
        View::group(key, children).with_layout(Layout {
            width: Some(hit_width as f32),
            height: Some(height as f32),
            ..Layout::default()
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppAdaptiveMasterDetailLayout {
    pub master_width: Option<f64>,
    /// Page-specific initial width and double-click reset target.
    pub default_master_width: Option<f64>,
    pub master_min_width: Option<f64>,
    pub master_max_width: Option<f64>,
    /// Optional horizontal content minimum for the master pane. Leave `None`
    /// when the caller already owns horizontal viewport behavior.
    pub master_content_min_width: Option<f64>,
    /// Optional horizontal content minimum for the detail pane.
    pub detail_content_min_width: Option<f64>,
    pub gap: f64,
    pub detail_radius: Option<f64>,
    pub rounded_detail: bool,
    pub outer_padding: GridPadding,
    pub resizable: bool,
}
impl Default for AppAdaptiveMasterDetailLayout {
    fn default() -> Self {
        Self {
            master_width: None,
            default_master_width: None,
            master_min_width: None,
            master_max_width: None,
            master_content_min_width: None,
            detail_content_min_width: None,
            gap: 0.0,
            detail_radius: None,
            rounded_detail: true,
            outer_padding: GridPadding::default(),
            resizable: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMasterDetailGeometry {
    pub master: GridRect,
    pub detail: GridRect,
    pub handle: Option<GridRect>,
    pub detail_radius: f64,
    pub ratio: f64,
    pub min_ratio: f64,
    pub max_ratio: f64,
    pub reset_ratio: f64,
}
impl AppAdaptiveMasterDetailLayout {
    pub const LARGE_BREAKPOINT: f64 = 1200.0;
    pub const DETAIL_MIN_WIDTH: f64 = 360.0;
    pub const MASTER_MAX_WIDTH: f64 = 520.0;
    pub const DESKTOP_RADIUS: f64 = 10.0;
    pub const MOBILE_RADIUS: f64 = 24.0;

    pub const fn breakpoint(desktop: bool) -> f64 {
        if desktop { 720.0 } else { 840.0 }
    }
    pub fn default_master_width(window_width: f64, desktop: bool) -> f64 {
        if desktop {
            if window_width >= Self::LARGE_BREAKPOINT {
                224.0
            } else {
                196.0
            }
        } else if window_width >= Self::LARGE_BREAKPOINT {
            412.0
        } else {
            360.0
        }
    }
    pub fn resolve(
        &self,
        window_width: f64,
        available_width: f64,
        available_height: f64,
        desktop: bool,
        rtl: bool,
    ) -> AppMasterDetailGeometry {
        self.resolve_frame(
            window_width,
            available_width,
            available_height,
            desktop,
            rtl,
            None,
        )
    }

    /// Limits supplied by the host apply to the destination. A moving pane may
    /// cross that destination, but neither pane can occupy negative space.
    pub(super) fn resolve_frame(
        &self,
        window_width: f64,
        available_width: f64,
        available_height: f64,
        desktop: bool,
        rtl: bool,
        moving_width: Option<f64>,
    ) -> AppMasterDetailGeometry {
        let pad = self.outer_padding;
        let content_width = (available_width - pad.horizontal()).max(0.0);
        let content_height = (available_height - pad.top - pad.bottom).max(0.0);
        let handle_width = if self.resizable {
            APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH
        } else {
            self.gap
        };
        let extent = (content_width - handle_width).max(1.0);
        let requested_min = self.master_min_width.unwrap_or(if self.resizable {
            extent / 7.0
        } else if desktop {
            196.0
        } else {
            300.0
        });
        let max = self
            .master_max_width
            .unwrap_or(if self.resizable {
                extent * 6.0 / 7.0
            } else {
                Self::MASTER_MAX_WIDTH.min(requested_min.max(extent - Self::DETAIL_MIN_WIDTH))
            })
            .clamp(0.0, extent);
        // During minimize or a breakpoint change the pane may be narrower
        // than its normal minimum, even if the OS constrains the window.
        let min = requested_min.clamp(0.0, max);
        let default_width = self
            .default_master_width
            .unwrap_or_else(|| Self::default_master_width(window_width, desktop));
        let master_width = match moving_width {
            Some(width) => width.clamp(0.0, (content_width - handle_width).max(0.0)),
            None => self.master_width.unwrap_or(default_width).clamp(min, max),
        };
        let detail_width = (content_width - master_width - handle_width).max(0.0);
        let master_left = if rtl {
            pad.left + content_width - master_width
        } else {
            pad.left
        };
        let detail_left = if rtl {
            pad.left
        } else {
            pad.left + master_width + handle_width
        };
        let handle_left = if rtl {
            master_left - handle_width
        } else {
            master_left + master_width
        };
        let ratio = (master_width / extent).clamp(0.0, 1.0);
        let min_ratio = (min / extent).clamp(0.0, 1.0);
        let max_ratio = (max / extent).clamp(0.0, 1.0);
        let radius = self.detail_radius.unwrap_or(if desktop {
            Self::DESKTOP_RADIUS
        } else if self.rounded_detail {
            Self::MOBILE_RADIUS
        } else {
            0.0
        });
        AppMasterDetailGeometry {
            master: GridRect::new(master_left, pad.top, master_width, content_height),
            detail: GridRect::new(detail_left, pad.top, detail_width, content_height),
            handle: self.resizable.then_some(GridRect::new(
                handle_left,
                pad.top,
                handle_width,
                content_height,
            )),
            detail_radius: radius,
            ratio,
            min_ratio,
            max_ratio,
            reset_ratio: (default_width / extent).clamp(min_ratio, max_ratio),
        }
    }
}

/// Retained horizontal viewport for a narrow master or detail pane.
///
/// The child keeps its vertical scroll ownership. This viewport only clips
/// horizontally and translates the same subtree, so focus, text input,
/// selection and vertical scroll state survive split resizing.
#[derive(Debug, Clone, PartialEq)]
pub struct AppMasterDetailContentViewport {
    min_content_width: f64,
    viewport_width: f64,
    viewport_height: f64,
    offset: f64,
}
impl Default for AppMasterDetailContentViewport {
    fn default() -> Self {
        Self {
            min_content_width: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            offset: 0.0,
        }
    }
}
impl AppMasterDetailContentViewport {
    pub fn new(min_content_width: f64) -> Self {
        Self {
            min_content_width,
            ..Self::default()
        }
    }

    pub fn content_size(pane_width: f64, pane_height: f64, min_content_width: f64) -> (f64, f64) {
        (min_content_width.max(pane_width), pane_height)
    }

    pub fn min_content_width(&self) -> f64 {
        self.min_content_width
    }
    pub fn set_min_content_width(&mut self, width: f64) {
        self.min_content_width = width;
        self.clamp_offset();
    }
    pub fn viewport_width(&self) -> f64 {
        self.viewport_width
    }
    pub fn viewport_height(&self) -> f64 {
        self.viewport_height
    }
    pub fn content_width(&self) -> f64 {
        Self::content_size(
            self.viewport_width,
            self.viewport_height,
            self.min_content_width,
        )
        .0
    }
    pub fn max_scroll_offset(&self) -> f64 {
        (self.content_width() - self.viewport_width).max(0.0)
    }
    pub fn scroll_offset(&self) -> f64 {
        self.offset.clamp(0.0, self.max_scroll_offset())
    }
    pub fn update_viewport(&mut self, width: f64, height: f64) {
        self.viewport_width = width.max(0.0);
        self.viewport_height = height.max(0.0);
        self.clamp_offset();
    }
    pub fn scroll_to(&mut self, offset: f64) {
        self.offset = offset.clamp(0.0, self.max_scroll_offset());
    }
    /// Positive deltas move toward the logical end of the content.
    pub fn scroll_by(&mut self, delta: f64) {
        self.scroll_to(self.scroll_offset() + delta);
    }
    /// Pointer movement follows the hand in either writing direction.
    pub fn pan_by(&mut self, delta_x: f64, rtl: bool) {
        self.scroll_by(if rtl { delta_x } else { -delta_x });
    }
    fn clamp_offset(&mut self) {
        self.offset = self.scroll_offset();
    }

    /// Build with explicit pane constraints when the host has not stored them
    /// through `update_viewport`.
    pub fn view_at(
        &self,
        key: &str,
        child: View,
        viewport_width: f64,
        viewport_height: f64,
        rtl: bool,
    ) -> View {
        let mut viewport = self.clone();
        viewport.update_viewport(viewport_width, viewport_height);
        viewport.view(key, child, rtl)
    }

    // Align retained content at its leading edge before scrolling. Rounding
    // the layout after a fractional scroll would snap each aligned descendant
    // independently of the rest of its layer.
    fn place_content(&self, mut content: View, rtl: bool) -> View {
        let leading = if rtl { -self.max_scroll_offset() } else { 0. };
        let offset = self.scroll_offset();
        let dx = if rtl { offset } else { -offset };
        content.layout.pixel_grid_offset_x = (dx != 0.).then_some(dx as f32);
        content.with_translation((leading + dx) as f32, 0.)
    }

    /// Allocate the space below a possibly wrapping header through flex.
    pub fn fill_remaining(&self, key: &str, mut child: View, rtl: bool) -> View {
        let width = self.content_width();
        child.layout.width = Some(width as f32);
        child.layout.height = Some(0.0);
        child.layout.grow = 1.0;
        View::group(key, [self.place_content(child, rtl)])
            .with_layout(Layout {
                width: Some(self.viewport_width as f32),
                height: Some(0.0),
                grow: 1.0,
                ..Layout::default()
            })
            .with_hard_clip_rect()
    }

    /// Mount the retained child at `max(viewport width, minimum content width)`.
    pub fn view(&self, key: &str, child: View, rtl: bool) -> View {
        let width = self.viewport_width;
        let height = self.viewport_height;
        let content_width = self.content_width();
        let mut child = child;
        child.layout.width = Some(content_width as f32);
        child.layout.height = Some(height as f32);
        child.layout.grow = 0.0;
        child.layout.absolute = Some(AbsolutePosition::default());
        let content = View::group(format!("{key}.content"), [child]).with_layout(Layout {
            width: Some(content_width as f32),
            height: Some(height as f32),
            ..Layout::default()
        });
        View::group(key, [self.place_content(content, rtl)])
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(height as f32),
                ..Layout::default()
            })
            .with_hard_clip_rect()
    }
}

#[path = "master_detail.rs"]
mod master_detail;
pub use master_detail::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppNavigationPresentation {
    DesktopSidebar,
    MobileRail,
    MobileBottomBar,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppNavigationGeometry {
    pub presentation: AppNavigationPresentation,
    pub sidebar_width: f64,
    pub bottom_bar_height: f64,
    pub icon_only: bool,
    pub show_resize_handle: bool,
}

/// Platform classification is supplied by the host: native Windows/Linux/macOS
/// are desktop; on web the user-agent classification is authoritative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppAdaptiveNavigationBar {
    pub desktop_auto_collapse: bool,
    pub desktop_collapse_window_width: f64,
    pub sidebar_resizable: bool,
    pub saved_sidebar_width: Option<f64>,
}
impl Default for AppAdaptiveNavigationBar {
    fn default() -> Self {
        Self {
            desktop_auto_collapse: true,
            desktop_collapse_window_width: AppAdaptiveMasterDetailLayout::LARGE_BREAKPOINT,
            sidebar_resizable: false,
            saved_sidebar_width: None,
        }
    }
}
impl AppAdaptiveNavigationBar {
    pub const MOBILE_RAIL_WIDTH: f64 = 80.0;
    pub const MOBILE_BAR_HEIGHT: f64 = 72.0;
    pub const ICON_ONLY_WIDTH: f64 = 60.0;
    pub const MAX_SIDEBAR_WIDTH: f64 = 480.0;

    pub fn web_uses_desktop(user_agent: &str) -> bool {
        let lower = user_agent.to_lowercase();
        ![
            "android",
            "iphone",
            "ipad",
            "ipod",
            "windows phone",
            "iemobile",
            "mobile",
            "opera mini",
            "opera mobi",
            "blackberry",
            "bb10",
            "webos",
            "silk/",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
    }
    pub fn resolve(
        &self,
        desktop: bool,
        landscape: bool,
        window_width: f64,
        available_width: f64,
        handover_progress: f64,
    ) -> AppNavigationGeometry {
        let presentation = if desktop {
            AppNavigationPresentation::DesktopSidebar
        } else if landscape {
            AppNavigationPresentation::MobileRail
        } else {
            AppNavigationPresentation::MobileBottomBar
        };
        let icon_only = desktop
            && self.desktop_auto_collapse
            && window_width < self.desktop_collapse_window_width;
        let auto_width = match presentation {
            AppNavigationPresentation::MobileRail | AppNavigationPresentation::MobileBottomBar => {
                Self::MOBILE_RAIL_WIDTH
            }
            AppNavigationPresentation::DesktopSidebar if icon_only => Self::ICON_ONLY_WIDTH,
            _ => AppAdaptiveMasterDetailLayout::default_master_width(window_width, true),
        };
        let max_allowed = Self::MAX_SIDEBAR_WIDTH.min(
            (available_width - AppAdaptiveMasterDetailLayout::DETAIL_MIN_WIDTH)
                .max(Self::ICON_ONLY_WIDTH),
        );
        let resize = desktop && self.sidebar_resizable && !icon_only;
        let width = if resize {
            self.saved_sidebar_width
                .unwrap_or(auto_width)
                .clamp(Self::ICON_ONLY_WIDTH, max_allowed)
        } else {
            auto_width
        };
        let progress = if desktop {
            handover_progress.clamp(0.0, 1.0)
        } else {
            handover_progress.max(0.)
        };
        AppNavigationGeometry {
            presentation,
            sidebar_width: width * progress,
            bottom_bar_height: if desktop {
                0.0
            } else {
                Self::MOBILE_BAR_HEIGHT * (1.0 - progress).max(0.)
            },
            icon_only,
            show_resize_handle: resize
                && progress >= 1.0
                && max_allowed - Self::ICON_ONLY_WIDTH > 1.0,
        }
    }
}
