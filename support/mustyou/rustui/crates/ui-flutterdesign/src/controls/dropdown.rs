//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_anchored_dropdown.dart`.
//! Its historical public counterpart is Apache-2.0 at
//! <https://github.com/nekobyran/flutter-design/blob/9f282bf034600a51b8f2a01bbfef5c231a0c6e96/lib/src/shared/widgets/app_anchored_dropdown.dart>;
//! the current local source is the behavioral authority.
use super::geometry::{TextMeasure, ViewportInsets, ellipsize, rounded_rect};
use crate::card_morph::{AppStaggeredFadeReveal, card_morph_rect};
use crate::motion::{
    AppMotionController, AppMotionCurve, AppMotionSpeed, AppMotionTokens, flutter_cubic,
};
use ui_render::{BezPath, Color, Point, Rect, Scene};

mod combo;
mod sparkle;
pub use combo::{AppComboBox, AppComboEvent};
mod view;
pub use sparkle::DropdownInkSparkle;
pub(crate) use sparkle::SparkleInk;
pub use view::{DropdownTouchPhase, DropdownUiContent, DropdownUiDispatch, DropdownUiOptions};

const MATERIAL_ELEVATION_DURATION: f64 = 0.2;
const INK_RIPPLE_DURATION: f64 = 0.375;

#[derive(Clone, Debug, Default)]
struct MaterialElevation {
    start: f64,
    target: f64,
    elapsed: f64,
}

#[derive(Clone, Debug)]
struct Closing {
    from: f64,
    elapsed: f64,
    duration: f64,
}

impl MaterialElevation {
    fn value(&self) -> f64 {
        let t = flutter_cubic(
            (self.elapsed / MATERIAL_ELEVATION_DURATION).min(1.0),
            0.4,
            0.0,
            0.2,
            1.0,
        );
        self.start + (self.target - self.start) * t
    }

    fn update(&mut self, seconds: f64, target: f64) {
        self.elapsed += seconds;
        if self.target != target {
            self.start = self.value();
            self.target = target;
            self.elapsed = 0.0;
        }
    }

    fn at(value: f64) -> Self {
        Self {
            start: value,
            target: value,
            elapsed: 0.0,
        }
    }

    fn is_animating(&self) -> bool {
        self.start != self.target && self.elapsed < MATERIAL_ELEVATION_DURATION
    }
}

#[derive(Clone, Debug)]
pub struct AppDropdownItem<T> {
    pub value: T,
    pub label: String,
    pub enabled: bool,
    /// The host may draw arbitrary leading content using the item painter.
    pub has_leading: bool,
}

impl<T> AppDropdownItem<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            enabled: true,
            has_leading: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DropdownColors {
    pub surface: Color,
    pub outline_variant: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub primary_container: Color,
    pub disabled: Color,
    pub shadow: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct DropdownLayout {
    pub trigger: Rect,
    pub menu: Rect,
    pub edge: Rect,
    /// 动画表面允许占用的安全区域。
    pub safe_bounds: Rect,
    pub row_height: f64,
    pub content_height: f64,
    pub initial_scroll_offset: f64,
    pub opens_below: bool,
    pub rtl: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DropdownOutput<T> {
    Opened,
    Closed,
    Selected(T),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropdownKey {
    Escape,
    Up,
    Down,
    Enter,
    Space,
}

/// 受控选择由宿主回写。展开和收起默认使用共享空间弹簧标准档。
#[derive(Clone, Debug)]
pub struct AppAnchoredDropdown<T> {
    pub items: Vec<AppDropdownItem<T>>,
    pub value: Option<T>,
    pub placeholder: String,
    pub label: Option<String>,
    pub enabled: bool,
    pub trigger_has_leading: bool,
    pub menu_border_radius: f64,
    pub max_menu_height: f64,
    /// 宿主提供的左右安全边距，默认为零。
    pub safe_horizontal: (f64, f64),
    pub elevation: f64,
    /// 展开时长，单位为秒，默认使用共享标准空间档。
    pub duration: f64,
    /// 收起时长，单位为秒，默认使用共享标准空间档。
    pub reverse_duration: f64,
    /// A custom curve defaults to its flipped form on dismissal. FlutterDesign's
    /// shared spatial curve runs unchanged in both directions.
    pub curve: AppMotionCurve,
    pub reverse_curve: Option<AppMotionCurve>,
    pub font_size: f32,
    reversing_curve: bool,
    open: bool,
    controller: f64,
    spatial: AppMotionController,
    closing: Option<Closing>,
    arrow_start: f64,
    arrow_controller: f64,
    material_elevation: MaterialElevation,
    trigger_ripple: Option<(Point, f64)>,
    item_ripple: Option<(String, Point, f64)>,
    thumb_age: Option<f64>,
    /// Desktop overlay scroll thumb. Disable on touch-only platforms.
    pub desktop_scrollbar: bool,
    pub dark_scrollbar: bool,
    sparkle: SparkleInk,
    anchor_index: Option<usize>,
    focus_index: Option<usize>,
    mounted_restore_focus: Option<String>,
    pointer_previous_focus: Option<String>,
    scroll_offset: Option<f64>,
    scroll_anchor: Option<f64>,
    touch: Option<view::DropdownTouch>,
}

impl<T: Clone + PartialEq> AppAnchoredDropdown<T> {
    pub const OPEN_DURATION: f64 =
        AppMotionTokens::DEFAULT_SPATIAL_DURATION.as_millis() as f64 / 1000.0;
    pub const CLOSE_DURATION: f64 = Self::OPEN_DURATION;

    pub fn new(items: Vec<AppDropdownItem<T>>) -> Self {
        Self {
            items,
            value: None,
            placeholder: "请选择".into(),
            label: None,
            enabled: true,
            trigger_has_leading: false,
            menu_border_radius: 12.0,
            max_menu_height: 320.0,
            safe_horizontal: (0.0, 0.0),
            elevation: 3.0,
            duration: Self::OPEN_DURATION,
            reverse_duration: Self::CLOSE_DURATION,
            curve: AppMotionTokens::DEFAULT_SPATIAL_CURVE,
            reverse_curve: None,
            reversing_curve: false,
            font_size: 14.0,
            open: false,
            controller: 0.0,
            spatial: AppMotionController::new(
                AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
                0.0,
                false,
            ),
            closing: None,
            arrow_start: 0.0,
            arrow_controller: 1.0,
            material_elevation: MaterialElevation::default(),
            trigger_ripple: None,
            item_ripple: None,
            thumb_age: None,
            desktop_scrollbar: !cfg!(any(target_os = "android", target_os = "ios")),
            dark_scrollbar: false,
            sparkle: SparkleInk::default(),
            anchor_index: None,
            focus_index: None,
            mounted_restore_focus: None,
            pointer_previous_focus: None,
            scroll_offset: None,
            scroll_anchor: None,
            touch: None,
        }
    }

    fn selected_index(&self) -> usize {
        self.value
            .as_ref()
            .and_then(|value| self.items.iter().position(|item| &item.value == value))
            .unwrap_or(0)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
    fn uses_spatial(&self) -> bool {
        self.curve == AppMotionTokens::DEFAULT_SPATIAL_CURVE
            && self.reverse_curve.is_none_or(|curve| curve == self.curve)
            && self.duration == Self::OPEN_DURATION
            && self.reverse_duration == Self::CLOSE_DURATION
    }

    fn redirect(&mut self, target: f64, reduced: bool) {
        self.spatial.set_reduce_motion(reduced);
        self.spatial.retarget(target);
    }

    pub fn overlay_visible(&self) -> bool {
        self.open
            || if self.uses_spatial() {
                self.spatial.is_animating()
            } else {
                self.closing.is_some()
            }
    }
    /// Whether the host should keep scheduling frames for the menu, shadow or arrow.
    pub fn is_animating(&self) -> bool {
        let menu_animating = if self.uses_spatial() {
            self.spatial.is_animating()
        } else if self.open {
            self.controller < 1.0
        } else {
            self.closing.is_some()
        };
        menu_animating
            || (!self.uses_spatial() && self.arrow_controller < 1.0)
            || self.overlay_visible() && self.material_elevation.is_animating()
            || self.trigger_ripple.is_some()
            || self.item_ripple.is_some()
            || self.thumb_age.is_some()
            || self.sparkle.is_animating()
    }

    pub fn open(&mut self, reduced_motion: bool) -> Option<DropdownOutput<T>> {
        if !self.enabled || self.open {
            return None;
        }
        self.arrow_start = self.arrow_progress();
        self.arrow_controller = if reduced_motion { 1.0 } else { 0.0 };
        self.open = true;
        if self.uses_spatial() {
            self.redirect(1.0, reduced_motion);
        }
        // CurvedAnimation keeps the current curve across an interruption,
        // only changing direction after the controller reaches an endpoint.
        if self.controller == 0.0 || reduced_motion {
            self.reversing_curve = false;
        }
        self.closing = None;
        self.anchor_index = Some(self.selected_index());
        self.focus_index = self
            .items
            .iter()
            .position(|item| item.enabled && self.value.as_ref() == Some(&item.value))
            .or_else(|| self.items.iter().position(|item| item.enabled));
        if self.controller == 0.0 {
            self.scroll_anchor = None;
            self.thumb_age = None;
            self.item_ripple = None;
            self.scroll_offset = None;
            self.material_elevation = MaterialElevation::default();
        }
        if reduced_motion {
            self.controller = 1.0;
            self.material_elevation = MaterialElevation::at(self.elevation.max(0.0));
        }
        Some(DropdownOutput::Opened)
    }

    pub fn close(&mut self, reduced_motion: bool) -> Option<DropdownOutput<T>> {
        if !self.open {
            return None;
        }
        self.arrow_start = self.arrow_progress();
        self.arrow_controller = if reduced_motion { 1.0 } else { 0.0 };
        self.open = false;
        if self.uses_spatial() {
            self.redirect(0.0, reduced_motion);
        }
        if self.controller == 1.0 {
            self.reversing_curve = true;
        }
        self.touch = None;
        self.sparkle.release();
        if reduced_motion {
            self.controller = 0.0;
            self.thumb_age = None;
            self.item_ripple = None;
            self.anchor_index = None;
            self.closing = None;
        } else if !self.uses_spatial() && self.controller > 0.0 {
            self.closing = Some(Closing {
                from: self.controller,
                duration: self.reverse_duration.max(f64::EPSILON) * self.controller,
                elapsed: 0.0,
            });
        }
        Some(DropdownOutput::Closed)
    }

    pub fn toggle(&mut self, reduced_motion: bool) -> Option<DropdownOutput<T>> {
        if self.open {
            self.close(reduced_motion)
        } else {
            self.open(reduced_motion)
        }
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) {
        if let Some((_, _, elapsed)) = &mut self.item_ripple {
            *elapsed += seconds.max(0.0);
            if reduced_motion || *elapsed >= INK_RIPPLE_DURATION {
                self.item_ripple = None;
            }
        }
        if let Some(elapsed) = &mut self.thumb_age {
            *elapsed += seconds.max(0.0);
            if *elapsed >= 0.9 {
                self.thumb_age = None;
            }
        }
        self.sparkle.advance(seconds.max(0.0), reduced_motion);
        if let Some((_, elapsed)) = &mut self.trigger_ripple {
            *elapsed += seconds.max(0.0);
            if reduced_motion || *elapsed >= INK_RIPPLE_DURATION {
                self.trigger_ripple = None;
            }
        }
        let target = if self.open { 1.0 } else { 0.0 };
        if self.uses_spatial() {
            self.spatial.set_reduce_motion(reduced_motion);
            self.spatial
                .advance(std::time::Duration::from_secs_f64(seconds.max(0.0)));
            self.controller = self.spatial.progress().value;
        } else if reduced_motion {
            self.controller = target;
            self.arrow_controller = 1.0;
            self.closing = None;
        } else if self.open {
            self.controller =
                (self.controller + seconds.max(0.0) / self.duration.max(f64::EPSILON)).min(1.0);
        } else if let Some(closing) = &mut self.closing {
            closing.elapsed += seconds.max(0.0);
            self.controller = closing.from * (1.0 - (closing.elapsed / closing.duration).min(1.0));
            // Flutter's interpolation reaches its endpoint at the duration.
            // The following tick reports dismissed and removes the overlay.
            if closing.elapsed > closing.duration {
                self.closing = None;
            }
        }
        if !self.uses_spatial() && !reduced_motion {
            self.arrow_controller = (self.arrow_controller
                + seconds.max(0.0) / self.duration.max(f64::EPSILON))
            .min(1.0);
        }
        if !self.overlay_visible() {
            self.item_ripple = None;
            self.thumb_age = None;
            self.anchor_index = None;
            self.scroll_offset = None;
        }
        let elevation_target = (self.elevation * self.progress()).max(0.0);
        if reduced_motion || !self.overlay_visible() {
            self.material_elevation = MaterialElevation::at(elevation_target);
        } else {
            // Material retargets its own eased elevation tween when the
            // outer reveal supplies a new elevation on the current frame.
            self.material_elevation
                .update(seconds.max(0.0), elevation_target);
        }
    }

    /// 原始欠阻尼进度可能超过 1，菜单矩形另按安全区域约束。
    pub fn progress(&self) -> f64 {
        if self.uses_spatial() {
            return self.spatial.progress().value;
        }
        if self.reversing_curve {
            if let Some(curve) = self.reverse_curve {
                return curve.transform(self.controller);
            }
            if self.curve != AppMotionTokens::DEFAULT_SPATIAL_CURVE {
                return 1.0 - self.curve.transform(1.0 - self.controller);
            }
        }
        self.curve.transform(self.controller)
    }

    /// Current half-turn fraction for custom triggers, including retargeting.
    pub fn arrow_progress(&self) -> f64 {
        if self.uses_spatial() {
            return self.progress();
        }
        let target = if self.open { 1.0 } else { 0.0 };
        let t = self.curve.transform(self.arrow_controller);
        self.arrow_start + (target - self.arrow_start) * t
    }

    pub fn geometry(
        &self,
        trigger: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        rtl: bool,
    ) -> DropdownLayout {
        self.content_geometry(trigger, viewport, insets, rtl, None)
    }

    /// Custom popup bodies (e.g. a virtual tree) provide their own content
    /// extent while keeping the same safe insets, anchor and opening edge.
    pub(crate) fn content_geometry(
        &self,
        trigger: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        rtl: bool,
        height: Option<f64>,
    ) -> DropdownLayout {
        let width = if trigger.width() > 0.0 {
            trigger.width()
        } else {
            200.0
        };
        let row = if trigger.height() > 0.0 {
            trigger.height()
        } else {
            40.0
        };
        let content_height = height.unwrap_or(self.items.len() as f64 * row + 8.0);
        let safe_top = (viewport.y0 + insets.top + 8.0).min(viewport.y1);
        let safe_bottom = (viewport.y1 - insets.bottom.max(insets.view_bottom) - 8.0).max(safe_top);
        let horizontal_start = (viewport.x0 + self.safe_horizontal.0.max(0.0)).min(viewport.x1);
        let horizontal_end = (viewport.x1 - self.safe_horizontal.1.max(0.0)).max(horizontal_start);
        let safe_left = horizontal_start + 8.0_f64.min((horizontal_end - horizontal_start) / 2.0);
        let safe_right = (horizontal_end - 8.0).max(safe_left);
        let below = (safe_bottom - trigger.y1 - 4.0).max(0.0);
        let above = (trigger.y0 - 4.0 - safe_top).max(0.0);
        let preferred = content_height.min(self.max_menu_height).max(0.0);
        let opens_below = below >= preferred || below >= above;
        let height = preferred
            .min(if opens_below { below } else { above })
            .min(safe_bottom - safe_top);
        let preferred_top = if opens_below {
            trigger.y1 + 4.0
        } else {
            trigger.y0 - 4.0 - height
        };
        let top = preferred_top.clamp(safe_top, (safe_bottom - height).max(safe_top));
        let menu_width = width.min(safe_right - safe_left);
        let preferred_left = if rtl {
            trigger.x1 - menu_width
        } else {
            trigger.x0
        };
        let left = preferred_left.clamp(safe_left, (safe_right - menu_width).max(safe_left));
        let index = self
            .anchor_index
            .unwrap_or_else(|| self.selected_index())
            .min(self.items.len().saturating_sub(1));
        let selected_top = 4.0 + index as f64 * row;
        let initial_scroll_offset = (selected_top - ((height - row) / 2.0).max(0.0))
            .clamp(0.0, (content_height - height).max(0.0));
        let edge_y = if opens_below { trigger.y1 } else { trigger.y0 };
        DropdownLayout {
            trigger,
            menu: Rect::new(left, top, left + menu_width, top + height),
            edge: Rect::new(trigger.x0, edge_y, trigger.x0 + width, edge_y),
            safe_bounds: Rect::new(safe_left, safe_top, safe_right, safe_bottom),
            row_height: row,
            content_height,
            initial_scroll_offset,
            opens_below,
            rtl,
        }
    }

    pub fn current_rect(&self, layout: &DropdownLayout) -> Rect {
        let rect = card_morph_rect(layout.edge, layout.menu, self.progress());
        let safe = layout.safe_bounds;
        let left = rect.x0.clamp(safe.x0, safe.x1);
        let top = rect.y0.clamp(safe.y0, safe.y1);
        Rect::new(
            left,
            top,
            rect.x1.clamp(left, safe.x1),
            rect.y1.clamp(top, safe.y1),
        )
    }

    /// Preserve manual scrolling across paints, but re-center on a changed
    /// initial offset just like _AnchoredDropdownMenuScrollView.didUpdateWidget.
    pub fn current_scroll(&mut self, layout: &DropdownLayout) -> f64 {
        let initial = layout.initial_scroll_offset;
        if self.scroll_anchor != Some(initial) {
            if self.scroll_offset.is_some_and(|offset| offset != initial) && self.desktop_scrollbar
            {
                self.thumb_age = Some(0.0);
            }
            self.scroll_anchor = Some(initial);
            self.scroll_offset = Some(initial);
        }
        let offset = self.scroll_offset.get_or_insert(initial);
        *offset = offset.clamp(0.0, (layout.content_height - layout.menu.height()).max(0.0));
        *offset
    }

    pub fn scroll(&mut self, delta: f64, layout: &DropdownLayout) {
        if !self.open {
            return;
        }
        let max = (layout.content_height - layout.menu.height()).max(0.0);
        let old = self.current_scroll(layout);
        let next = (old + delta).clamp(0.0, max);
        if old != next && self.desktop_scrollbar {
            self.thumb_age = Some(0.0);
        }
        self.scroll_offset = Some(next);
    }

    pub fn select(&mut self, index: usize, reduced_motion: bool) -> Option<DropdownOutput<T>> {
        let item = self.items.get(index)?;
        if !self.open || !item.enabled {
            return None;
        }
        let value = item.value.clone();
        self.close(reduced_motion);
        Some(DropdownOutput::Selected(value))
    }

    pub fn pointer_up(
        &mut self,
        point: Point,
        layout: &DropdownLayout,
        reduced_motion: bool,
    ) -> Option<DropdownOutput<T>> {
        if contains(layout.trigger, point) {
            return self.toggle(reduced_motion);
        }
        if !self.open {
            return None;
        }
        if contains(self.current_rect(layout), point) && contains(layout.menu, point) {
            let offset = point.y - layout.menu.y0 + self.current_scroll(layout) - 4.0;
            if offset >= 0.0 {
                let index = (offset / layout.row_height).floor() as usize;
                if self.item_opacity(index) > 0.0 {
                    return self.select(index, reduced_motion);
                }
            }
            return None;
        }
        self.close(reduced_motion)
    }

    pub fn key(&mut self, key: DropdownKey, reduced_motion: bool) -> Option<DropdownOutput<T>> {
        match key {
            DropdownKey::Escape => self.close(reduced_motion),
            DropdownKey::Enter | DropdownKey::Space if !self.open => self.open(reduced_motion),
            DropdownKey::Enter | DropdownKey::Space => self
                .focus_index
                .and_then(|index| self.select(index, reduced_motion)),
            DropdownKey::Up | DropdownKey::Down if self.open => {
                if self.items.is_empty() {
                    return None;
                }
                let current = self.focus_index.unwrap_or(0);
                for step in 1..=self.items.len() {
                    let index = if key == DropdownKey::Down {
                        (current + step) % self.items.len()
                    } else {
                        (current + self.items.len() - step % self.items.len()) % self.items.len()
                    };
                    if self.items[index].enabled {
                        self.focus_index = Some(index);
                        break;
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// The selected anchor morphs even while its callback is waiting for
    /// the host to supply a new value. Other selected rows stay fully lit.
    fn row_selection(&self, index: usize, selected: bool) -> (f64, f32) {
        if !selected {
            return (0., 400.);
        }
        let t = if self.anchor_index == Some(index) {
            self.progress().clamp(0., 1.)
        } else {
            1.
        };
        (t, (400. + 200. * t).round() as f32)
    }

    pub fn item_opacity(&self, index: usize) -> f64 {
        AppStaggeredFadeReveal {
            progress: self.progress(),
            item_count: self.items.len(),
            anchor_index: 0,
        }
        .opacity(index)
    }

    /// `leading` receives `None` for the trigger and `Some(index)` for a row.
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        layout: &DropdownLayout,
        colors: &DropdownColors,
        measure: &mut TextMeasure<'_>,
        mut leading: Option<&mut dyn FnMut(&mut Scene, Option<usize>, Rect, Color)>,
    ) {
        let trigger = layout.trigger;
        let radius = self.menu_border_radius.max(0.0);
        scene.fill_rect(trigger, radius, colors.surface);
        scene.stroke_rect(trigger, radius, colors.outline_variant, 1.0);
        let selected = self
            .value
            .as_ref()
            .and_then(|value| self.items.iter().position(|item| &item.value == value));
        let display = selected
            .map(|i| self.items[i].label.as_str())
            .or(self.label.as_deref())
            .unwrap_or(&self.placeholder);
        let has_leading = selected.map_or(self.trigger_has_leading, |i| {
            self.items[i].has_leading || self.trigger_has_leading
        });
        let text_color = if !self.enabled {
            colors.disabled
        } else if selected.is_some() {
            colors.on_surface
        } else {
            colors.on_surface_variant
        };
        let leading_x = if layout.rtl {
            trigger.x1 - 30.0
        } else {
            trigger.x0 + 12.0
        };
        let leading_space = if has_leading { 26.0 } else { 0.0 };
        if has_leading {
            if let Some(draw) = leading.as_mut() {
                draw(
                    scene,
                    None,
                    Rect::new(
                        leading_x,
                        (trigger.y0 + trigger.y1) / 2.0 - 9.0,
                        leading_x + 18.0,
                        (trigger.y0 + trigger.y1) / 2.0 + 9.0,
                    ),
                    text_color,
                );
            }
        }
        let text_left = trigger.x0
            + if layout.rtl {
                40.0
            } else {
                12.0 + leading_space
            };
        let text_right = trigger.x1
            - if layout.rtl {
                12.0 + leading_space
            } else {
                40.0
            };
        let text = ellipsize(
            display,
            (text_right - text_left).max(0.0),
            self.font_size,
            measure,
        );
        let text_size = measure(&text, self.font_size);
        let text_x = if layout.rtl {
            text_right - text_size.width
        } else {
            text_left
        };
        scene.text(
            Point::new(text_x, (trigger.y0 + trigger.y1 - text_size.height) / 2.0),
            &text,
            self.font_size,
            text_color,
        );
        let text_width = text_size.width.min((text_right - text_left).max(0.0));
        let cx = if layout.rtl {
            text_x - 18.0
        } else {
            text_x + text_width + 18.0
        };
        let cy = (trigger.y0 + trigger.y1) / 2.0;
        let angle = self.arrow_progress() * std::f64::consts::PI;
        let mut arrow = BezPath::new();
        for (i, (x, y)) in [(-5.0_f64, -2.5_f64), (5.0, -2.5), (0.0, 2.5)]
            .iter()
            .enumerate()
        {
            let p = (
                cx + x * angle.cos() - y * angle.sin(),
                cy + x * angle.sin() + y * angle.cos(),
            );
            if i == 0 {
                arrow.move_to(p);
            } else {
                arrow.line_to(p);
            }
        }
        arrow.close_path();
        scene.fill_path(
            arrow,
            if self.enabled {
                colors.on_surface_variant
            } else {
                colors.disabled
            },
        );
        if !self.overlay_visible() {
            return;
        }
        let current = self.current_rect(layout);
        if current.height() <= 0.0 {
            return;
        }
        scene.shadow(
            current,
            radius as f32,
            self.material_elevation.value() as f32,
            colors.shadow,
        );
        scene.fill_rect(current, radius, colors.surface);
        scene.stroke_rect(current, radius, colors.outline_variant, 1.0);
        scene.push_clip_path(rounded_rect(current, radius));
        scene.push_clip(layout.menu);
        let scroll = self.current_scroll(layout);
        for (index, item) in self.items.iter().enumerate() {
            let top = layout.menu.y0 + 4.0 + index as f64 * layout.row_height - scroll;
            let row = Rect::new(layout.menu.x0, top, layout.menu.x1, top + layout.row_height);
            if row.y1 < layout.menu.y0 || row.y0 > layout.menu.y1 {
                continue;
            }
            let opacity = self.item_opacity(index);
            if opacity <= 0.0 {
                continue;
            }
            scene.push_opacity(opacity as f32);
            let is_selected = selected == Some(index);
            let (selection, weight) = self.row_selection(index, is_selected);
            if is_selected {
                scene.fill_rect(
                    row,
                    0.0,
                    colors
                        .primary_container
                        .with_alpha((0.35 * selection) as f32),
                );
            }
            let row_color = if !item.enabled {
                colors.disabled
            } else if is_selected {
                colors.on_surface.lerp(colors.primary, selection as f32)
            } else {
                colors.on_surface
            };
            let leading_x = if layout.rtl {
                row.x1 - 30.0
            } else {
                row.x0 + 12.0
            };
            if item.has_leading {
                let icon_color = if !item.enabled {
                    colors.disabled
                } else if is_selected {
                    colors
                        .on_surface_variant
                        .lerp(colors.primary, selection as f32)
                } else {
                    colors.on_surface_variant
                };
                if let Some(draw) = leading.as_mut() {
                    draw(
                        scene,
                        Some(index),
                        Rect::new(
                            leading_x,
                            (row.y0 + row.y1) / 2.0 - 9.0,
                            leading_x + 18.0,
                            (row.y0 + row.y1) / 2.0 + 9.0,
                        ),
                        icon_color,
                    );
                }
            }
            let trailing = if is_selected { 30.0 } else { 12.0 };
            let leading_space = if item.has_leading { 26.0 } else { 0.0 };
            let text_left = row.x0
                + if layout.rtl {
                    trailing
                } else {
                    12.0 + leading_space
                };
            let text_right = row.x1
                - if layout.rtl {
                    12.0 + leading_space
                } else {
                    trailing
                };
            let text = ellipsize(
                &item.label,
                (text_right - text_left).max(0.0),
                self.font_size,
                measure,
            );
            let size = measure(&text, self.font_size);
            let x = if layout.rtl {
                text_right - size.width
            } else {
                text_left
            };
            scene.styled_text(
                Point::new(x, (row.y0 + row.y1 - size.height) / 2.0),
                &text,
                ui_render::TextStyle {
                    weight,
                    ..ui_render::TextStyle::new(self.font_size)
                },
                row_color,
            );
            if is_selected {
                let cx = if layout.rtl {
                    row.x0 + 21.0
                } else {
                    row.x1 - 21.0
                };
                let cy = (row.y0 + row.y1) / 2.0;
                let mut check = BezPath::new();
                check.move_to((cx - 6.0, cy));
                check.line_to((cx - 2.0, cy + 4.0));
                check.line_to((cx + 6.0, cy - 4.0));
                scene.push_opacity(selection as f32);
                scene.stroke_path_round(check, colors.primary, 2.0);
                scene.pop_opacity();
            }
            scene.pop_opacity();
        }
        scene.pop_clip();
        scene.pop_clip();
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x0 && point.x <= rect.x1 && point.y >= rect.y0 && point.y <= rect.y1
}
