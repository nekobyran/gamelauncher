//! Retained adaptive navigation view and its host-driven interaction state.
//!
//! FlutterDesign's Apache-2.0 baseline:
//! <https://github.com/nekobyran/flutter-design/blob/9f282bf034600a51b8f2a01bbfef5c231a0c6e96/lib/src/shared/widgets/adaptive_navigation_bar.dart>.
//! The explicit reference mode follows `verification/nav-motion-rebased`.
//! The default local-page transition follows the shared pure-fade contract.
//!
//! The host owns destination selection and the supplied icon/page subtrees.
//! Call `update` after controlled inputs change, advance with the clamped frame
//! delta, then mount `view`. Query `is_animating` after `update` (and after
//! `advance`) and schedule the next frame whenever it is true. An animation
//! started by `update` has not advanced yet on that frame, so a host must not
//! let its previous frame's animation state suppress that deadline.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use crate::theme::AppDesktopDensity;
use ui_core::model::{HitTargetStyle, TextFormat, TextOverflow};
use ui_core::{AbsolutePosition, Bounds, ColorRole, Command, CornerRadii, Layout, View, Widget};

use super::{
    APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH, AppAdaptiveNavigationBar, AppNavigationPresentation,
    AppSplitRatioHandleStyle, AppVerticalSplitRatioHandle, SplitHandleKey,
};
use crate::motion::{
    AppMotionController, AppMotionCurve, AppMotionSpec, AppMotionSpeed, AppMotionTokens,
};

/// Keys are stable identities, not labels. Icon views are supplied by the host.
#[derive(Clone, Debug)]
pub struct AppNavigationDestination {
    pub key: String,
    pub label: String,
    pub icon: View,
    pub selected_icon: View,
    /// Measured single-line label width in logical pixels at the current text scale.
    pub label_width: f64,
}

#[derive(Clone, Debug)]
pub struct AppNavigationQuickAction {
    pub key: String,
    pub label: String,
    pub icon: View,
    pub label_width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppNavigationLabelLayout {
    #[default]
    Beside,
    Below,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppNavigationContentAlignment {
    #[default]
    Start,
    Center,
}

/// Page motion for the adaptive navigation's retained page stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppNavigationPageTransition {
    /// Shared same-shell transition, with no page translation.
    #[default]
    Fade,
    /// Fade retained pages while scaling around the content area, never the navigation rail.
    Scale,
    /// Reproduce the active FlutterDesign source's directional 12 dp travel.
    /// This mode is intended for measuring that source in a reference profile.
    FlutterDesignReference,
}

/// 自有导航默认使用标准空间动效，参考模式保留原有导航时序。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppNavigationSpatialMotion {
    #[default]
    Standard,
    FlutterDesignReference,
}

pub(crate) const REFERENCE_INDICATOR_SPRING: (f64, f64, f64) = (420.0, 1.0, 0.001);
const REFERENCE_NAVIGATION_CURVE: AppMotionCurve = AppMotionCurve::Spring {
    duration: Duration::from_millis(300),
    stiffness: 500.0,
    damping_ratio: 1.5,
};
pub(crate) const REFERENCE_NAVIGATION_CONTENT: AppMotionSpec =
    AppMotionSpec::new(Duration::from_millis(180), REFERENCE_NAVIGATION_CURVE);
pub(crate) const REFERENCE_NAVIGATION_SIDEBAR: AppMotionSpec =
    AppMotionSpec::new(Duration::from_millis(192), REFERENCE_NAVIGATION_CURVE)
        .with_reverse(Duration::from_millis(160), Some(REFERENCE_NAVIGATION_CURVE));

/// Logical pixel bounds and already-resolved platform/text preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppNavigationViewport {
    pub width: f64,
    pub height: f64,
    pub window_width: f64,
    pub desktop: bool,
    pub landscape: bool,
    pub rtl: bool,
    pub reduce_motion: bool,
    pub dark: bool,
    pub text_scale: f64,
    pub measured_label_height: f64,
    pub safe_top: f64,
    pub safe_bottom: f64,
    pub safe_left: f64,
    pub safe_right: f64,
}
impl Default for AppNavigationViewport {
    fn default() -> Self {
        Self {
            width: 960.0,
            height: 640.0,
            window_width: 960.0,
            desktop: true,
            landscape: true,
            rtl: false,
            reduce_motion: false,
            dark: false,
            text_scale: 1.0,
            measured_label_height: 18.0,
            safe_top: 0.0,
            safe_bottom: 0.0,
            safe_left: 0.0,
            safe_right: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub enum AppNavigationContent<'a> {
    Child(&'a View),
    Pages(&'a [View]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppNavigationError {
    EmptyDestinations,
    InvalidSelection,
    PageCountMismatch,
    DuplicateKey,
    NotUpdated,
}
impl fmt::Display for AppNavigationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EmptyDestinations => "navigation requires at least one destination",
            Self::InvalidSelection => "selected destination is out of range",
            Self::PageCountMismatch => "page count must match the destination count",
            Self::DuplicateKey => "destination and page keys must be unique and nonempty",
            Self::NotUpdated => "navigation inputs must be updated before building the view",
        })
    }
}
impl std::error::Error for AppNavigationError {}

#[derive(Clone, Debug, PartialEq)]
pub enum AppNavigationEvent {
    DestinationSelected(usize),
    QuickAction(String),
    SidebarWidthChanged(f64),
    SidebarResizeEnd,
}

/// A shared controlled index, corresponding to FlutterDesign's
/// AppAdaptiveNavigationController. The host reads value() during update.
#[derive(Clone)]
pub struct AppAdaptiveNavigationController {
    selected: ui_core::Signal<usize>,
    listeners: Rc<RefCell<Vec<Weak<dyn Fn(usize)>>>>,
}

/// Dropping the subscription stops future notifications without requiring a
/// borrow of the controller during a callback.
#[must_use = "retain the subscription for as long as the view is mounted"]
pub struct AppNavigationSubscription {
    _listener: Rc<dyn Fn(usize)>,
}

impl Default for AppAdaptiveNavigationController {
    fn default() -> Self {
        Self::new(0)
    }
}

impl AppAdaptiveNavigationController {
    pub fn new(initial_index: usize) -> Self {
        Self {
            selected: ui_core::Signal::new(initial_index),
            listeners: Rc::default(),
        }
    }

    pub fn value(&self) -> usize {
        *self.selected.read()
    }

    pub fn listen(&self, listener: impl Fn(usize) + 'static) -> AppNavigationSubscription {
        let listener: Rc<dyn Fn(usize)> = Rc::new(listener);
        let mut listeners = self.listeners.borrow_mut();
        listeners.retain(|entry| entry.strong_count() != 0);
        listeners.push(Rc::downgrade(&listener));
        AppNavigationSubscription {
            _listener: listener,
        }
    }

    pub fn select(&self, index: usize) -> bool {
        if self.value() == index {
            return false;
        }
        self.selected.set(index);
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            if let Some(notify) = listener.upgrade() {
                notify(index);
            }
        }
        true
    }

    /// Notify a changed index first. Reselecting still calls the destination
    /// handler, just as AppAdaptiveNavigationBar._select does.
    pub fn handle_event(&self, event: &AppNavigationEvent, selected: impl FnOnce(usize)) -> bool {
        let AppNavigationEvent::DestinationSelected(index) = *event else {
            return false;
        };
        self.select(index);
        selected(index);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppNavigationFrame {
    pub presentation: AppNavigationPresentation,
    pub sidebar_width: f64,
    pub bottom_height: f64,
    pub handover_progress: f64,
    /// Rotation of the outgoing bottom surface around its physical bottom-left.
    pub bottom_rotation_radians: f64,
    pub icon_only: bool,
    pub indicator_offset: f64,
    pub item_height: f64,
    pub show_resize_handle: bool,
}

#[path = "navigation_page_stack.rs"]
mod page_stack;
#[path = "navigation_child.rs"]
mod child_transition;
pub use page_stack::AppNavigationPageStack;

/// Node fields changed by a desktop pure page fade while the mounted tree keeps
/// its exact topology. The host applies these to the existing tree instead of
/// cloning both page subtrees and reconciling every node again.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum AppNavigationFadeUpdate {
    Opacity {
        key: String,
        opacity: f32,
    },
    Format {
        key: String,
        color: ColorRole,
        format: Option<TextFormat>,
    },
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct AppNavigationFadeFrame {
    pub updates: Vec<AppNavigationFadeUpdate>,
    pub indicator_offset: f64,
    pub indicator_local_y: f64,
}

#[derive(Clone, Debug)]
struct DestinationMotion {
    value: AppMotionController,
    opacity: AppMotionController,
    target: f64,
}

/// Retains transitions and mounted-page identities while callers control the
/// selected destination and remember any reported sidebar width.
#[derive(Clone, Debug)]
pub struct AppAdaptiveNavigationView {
    pub key: String,
    pub bar: AppAdaptiveNavigationBar,
    pub title: String,
    pub app_icon: Option<View>,
    pub show_title: bool,
    pub floating: bool,
    pub quick_actions: Vec<AppNavigationQuickAction>,
    pub label_layout: AppNavigationLabelLayout,
    pub content_alignment: AppNavigationContentAlignment,
    pub icon_padding: f64,
    pub corner_radius: f64,
    pub highlight_height: Option<f64>,
    /// Disable only when the supplied child already animates its own page slot.
    pub animate_child: bool,
    pub page_transition: AppNavigationPageTransition,
    pub spatial_motion: AppNavigationSpatialMotion,
    viewport: AppNavigationViewport,
    selected: usize,
    destination_keys: Vec<String>,
    destination_motion: HashMap<String, DestinationMotion>,
    child_motion: child_transition::ChildTransition,
    page_motion: AppNavigationPageStack,
    lazy_scroll: HashMap<String, Vec<String>>,
    handover: AppMotionController,
    bar_presence: AppMotionController,
    sidebar_motion: AppMotionController,
    sidebar_start: f64,
    sidebar_target: f64,
    indicator_position: f64,
    indicator_velocity: f64,
    indicator_target: f64,
    indicator_animating: bool,
    indicator_scale: AppMotionController,
    item_height: f64,
    indicator_dragging: bool,
    drag_start_position: f64,
    drag_delta: f64,
    drag_target: usize,
    wheel_accumulator: f64,
    resize_handle: Option<AppVerticalSplitRatioHandle>,
    resizing: bool,
    initialized: bool,
}

impl AppAdaptiveNavigationView {
    /// Use the same metrics for measuring the label and building its text node.
    pub fn desktop_label_format(stacked: bool, selected: bool) -> TextFormat {
        let (role, weight) = if stacked {
            (
                AppDesktopDensity::SUPPORTING,
                if selected { 700.0 } else { 500.0 },
            )
        } else {
            (
                AppDesktopDensity::BODY,
                if selected { 600.0 } else { 400.0 },
            )
        };
        desktop_text_format(role, weight)
    }

    pub fn new(key: impl Into<String>, bar: AppAdaptiveNavigationBar, selected: usize) -> Self {
        let spec = AppMotionTokens::spatial_for(AppMotionSpeed::Standard);
        Self {
            key: key.into(),
            bar,
            title: "Luma UI Lab".into(),
            app_icon: Some(View::new(
                "app-icon",
                Widget::Icon {
                    icon: ui_core::MaterialIcon::AutoAwesomeRounded,
                    size: 22.0,
                    color: ColorRole::Primary,
                },
            )),
            show_title: true,
            floating: false,
            quick_actions: Vec::new(),
            label_layout: AppNavigationLabelLayout::Beside,
            content_alignment: AppNavigationContentAlignment::Start,
            icon_padding: 0.0,
            corner_radius: 10.0,
            highlight_height: None,
            page_transition: AppNavigationPageTransition::default(),
            spatial_motion: AppNavigationSpatialMotion::default(),
            viewport: AppNavigationViewport::default(),
            selected,
            destination_keys: Vec::new(),
            destination_motion: HashMap::new(),
            animate_child: true,
            child_motion: Default::default(),
            page_motion: AppNavigationPageStack::default(),
            lazy_scroll: HashMap::new(),
            handover: AppMotionController::new(spec, 0.0, false),
            bar_presence: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                1.0,
                false,
            ),
            sidebar_motion: AppMotionController::new(spec, 1.0, false),
            sidebar_start: 0.0,
            sidebar_target: 0.0,
            indicator_position: 0.0,
            indicator_velocity: 0.0,
            indicator_target: 0.0,
            indicator_animating: false,
            indicator_scale: AppMotionController::new(spec, 0.0, false),
            item_height: 28.0,
            indicator_dragging: false,
            drag_start_position: 0.0,
            drag_delta: 0.0,
            drag_target: selected,
            wheel_accumulator: 0.0,
            resize_handle: None,
            resizing: false,
            initialized: false,
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// After update, a lazy host can omit a page's contents only once its
    /// fade and both translation axes have settled. This does not unmount it.
    pub fn page_needs_content(&self, key: &str) -> bool {
        self.page_motion.page_needs_content(key)
    }

    /// Build only the selected and transitioning pages. After a fade, unmount
    /// the outgoing body and retain just its scroll offsets for a later visit.
    pub fn lazy_pages(
        &mut self,
        destinations: &[AppNavigationDestination],
        keys: &[View],
        mut build: impl FnMut(usize) -> View,
    ) -> Result<View, AppNavigationError> {
        fn collect_scroll(view: &View, keys: &mut Vec<String>) {
            if matches!(view.widget, Widget::Scroll) {
                keys.push(view.key.clone());
            }
            if let Some(stored) = &view.retained_scroll_keys {
                keys.extend(stored.iter().cloned());
            }
            for child in &view.children {
                collect_scroll(child, keys);
            }
        }

        self.lazy_scroll.retain(|key, _| self.page_motion.rows.contains_key(key));
        let mut pages = Vec::with_capacity(keys.len());
        let mut retained = Vec::new();
        for (index, slot) in keys.iter().enumerate() {
            if self.page_needs_content(&slot.key) {
                let page = build(index);
                if page.key != slot.key {
                    return Err(AppNavigationError::NotUpdated);
                }
                let scroll = self.lazy_scroll.entry(slot.key.clone()).or_default();
                scroll.clear();
                collect_scroll(&page, scroll);
                pages.push(page);
            } else {
                if let Some(keys) = self.lazy_scroll.get(&slot.key) {
                    retained.extend(keys.iter().cloned());
                }
                pages.push(View::group(slot.key.clone(), []));
            }
        }
        let root = self.view_impl(destinations, AppNavigationContent::Pages(&pages), true)?;
        Ok(root.with_retained_scroll_keys(retained))
    }

    /// Reconcile the host's controlled selection, viewport and page identities.
    /// Page keys must be unique; the selected page is mounted on first visit.
    pub fn update(
        &mut self,
        viewport: AppNavigationViewport,
        selected: usize,
        destinations: &[AppNavigationDestination],
        content: AppNavigationContent<'_>,
    ) -> Result<(), AppNavigationError> {
        check_inputs(selected, destinations, content)?;
        let mut viewport = viewport;
        if self.floating {
            viewport.landscape = false;
        }
        let previous_selected = self.selected;
        let previous_height = self.item_height;
        let previous_handover_target = self.handover_target();
        if self.viewport.desktop != viewport.desktop {
            self.wheel_accumulator = 0.0;
            self.release_indicator();
        }
        self.viewport = viewport;
        self.selected = selected;
        self.destination_keys = destinations.iter().map(|item| item.key.clone()).collect();
        let current_keys: HashSet<_> = destinations.iter().map(|item| item.key.clone()).collect();
        self.destination_motion
            .retain(|key, _| current_keys.contains(key));
        let spatial = self.navigation_spatial_spec();
        let destination_fade = if viewport.desktop && self.reference_navigation_motion() {
            REFERENCE_NAVIGATION_CONTENT
        } else {
            AppMotionTokens::fade_for(AppMotionSpeed::Standard)
        };
        for (index, destination) in destinations.iter().enumerate() {
            let target = if index == selected { 1.0 } else { 0.0 };
            let motion = self
                .destination_motion
                .entry(destination.key.clone())
                .or_insert_with(|| DestinationMotion {
                    value: AppMotionController::new(spatial, target, viewport.reduce_motion),
                    opacity: AppMotionController::new(
                        destination_fade,
                        target,
                        viewport.reduce_motion,
                    ),
                    target,
                });
            motion.value.spec = spatial;
            motion.opacity.spec = destination_fade;
            motion.value.set_reduce_motion(viewport.reduce_motion);
            motion.opacity.set_reduce_motion(viewport.reduce_motion);
            if motion.target != target {
                motion.target = target;
                motion.value.animate_to(target);
                motion.opacity.animate_to(target);
            }
            if viewport.desktop {
                // Desktop keeps the mobile indicator hidden while the shared
                // fade controller still drives destination color and weight.
                motion.value.jump_to(target);
            }
        }
        self.handover.spec = spatial;
        self.indicator_scale.spec = if self.reference_navigation_motion() {
            AppMotionSpec::new(
                Duration::from_millis(80),
                AppMotionCurve::Cubic(0.25, 1.0, 0.5, 1.0),
            )
        } else {
            spatial
        };
        self.handover.set_reduce_motion(viewport.reduce_motion);
        self.bar_presence.set_reduce_motion(viewport.reduce_motion);
        self.sidebar_motion
            .set_reduce_motion(viewport.reduce_motion);
        self.indicator_scale
            .set_reduce_motion(viewport.reduce_motion);
        let handover_target = if viewport.desktop || viewport.landscape {
            1.0
        } else {
            0.0
        };
        let geometry = self.effective_bar().resolve(
            viewport.desktop,
            viewport.landscape,
            viewport.window_width,
            viewport.width,
            1.0,
        );
        let target_width = geometry.sidebar_width;
        let initial = !self.initialized;
        if initial {
            self.handover.jump_to(handover_target);
            self.bar_presence.jump_to(1. - handover_target);
            self.sidebar_start = target_width;
            self.sidebar_target = target_width;
            self.sidebar_motion.jump_position(self.sidebar_target);
        } else {
            if previous_handover_target != handover_target {
                self.handover.animate_to(handover_target);
                if self.reference_navigation_motion() || viewport.desktop {
                    self.bar_presence.jump_to(1. - handover_target);
                } else {
                    self.bar_presence.animate_to(1. - handover_target);
                }
            }
            if viewport.desktop
                && !self.resizing
                && (target_width - self.sidebar_target).abs() > f64::EPSILON
            {
                let current = self.animated_sidebar_width();
                let mut spec = spatial;
                if target_width < current {
                    spec.duration = spec.reverse_duration.unwrap_or(spec.duration);
                    spec.curve = spec.reverse_curve.unwrap_or(spec.curve);
                }
                self.sidebar_motion.spec = spec;
                self.sidebar_start = current;
                self.sidebar_target = target_width;
                if self.reference_navigation_motion() {
                    self.sidebar_motion.jump_position(current);
                }
                self.sidebar_motion.animate_position(target_width);
            }
        }
        self.item_height = self.resolve_item_height();
        if self.item_height != previous_height {
            self.release_indicator();
        }
        let target_indicator = selected as f64 * self.item_height;
        if initial || previous_height != self.item_height || viewport.reduce_motion {
            self.indicator_position = target_indicator;
            self.indicator_velocity = 0.0;
            self.indicator_target = target_indicator;
            self.indicator_animating = false;
        } else if previous_selected != selected && !self.indicator_dragging {
            self.retarget_indicator(target_indicator, 0.0);
        }
        match content {
            AppNavigationContent::Pages(pages) => {
                self.child_motion = Default::default();
                self.page_motion.page_transition = self.page_transition;
                self.page_motion.update_pages(
                    pages,
                    selected,
                    viewport.desktop || viewport.landscape,
                    viewport.reduce_motion,
                );
            }
            AppNavigationContent::Child(_) => {
                self.page_motion.rows.clear();
                if self.animate_child && !viewport.reduce_motion {
                    self.child_motion.select(&destinations[selected].key);
                } else {
                    self.child_motion = Default::default();
                }
            }
        }
        self.initialized = true;
        Ok(())
    }

    /// 当前导航空间曲线，供宿主在联动滚动时复用。
    pub fn navigation_spatial_spec(&self) -> AppMotionSpec {
        if self.reference_navigation_motion() {
            REFERENCE_NAVIGATION_SIDEBAR
        } else {
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard)
        }
    }

    fn reference_navigation_motion(&self) -> bool {
        self.spatial_motion == AppNavigationSpatialMotion::FlutterDesignReference
            || self.page_transition == AppNavigationPageTransition::FlutterDesignReference
    }

    fn handover_target(&self) -> f64 {
        if self.viewport.desktop || self.viewport.landscape {
            1.0
        } else {
            0.0
        }
    }
    fn resolve_item_height(&self) -> f64 {
        let desktop = self.viewport.desktop;
        let icon_only = self.animated_sidebar_width() < 128.0;
        let mut height = if desktop { 28.0_f64 } else { 36.0 };
        if let Some(requested) = self.highlight_height {
            height = height.max(requested + 4.0);
        }
        height = height.max(18.0 + self.icon_padding * 2.0 + 8.0);
        if !icon_only {
            let inset = if self.label_layout == AppNavigationLabelLayout::Below {
                18.0 + self.icon_padding * 2.0 + 11.0
            } else if desktop {
                10.0
            } else {
                12.0
            };
            height = height.max(self.viewport.measured_label_height + inset);
        }
        height
    }
    fn animated_sidebar_width(&self) -> f64 {
        self.sidebar_motion
            .progress()
            .value
            .clamp(0.0, self.viewport.width)
    }
    fn retarget_indicator(&mut self, target: f64, velocity: f64) {
        self.indicator_target = target;
        let release_velocity =
            if self.reference_navigation_motion() || velocity.abs() > f64::EPSILON {
                velocity
            } else {
                self.indicator_velocity
            };
        if self.viewport.reduce_motion
            || ((target - self.indicator_position).abs() < f64::EPSILON
                && release_velocity.abs() < f64::EPSILON)
        {
            self.indicator_position = target;
            self.indicator_velocity = 0.0;
            self.indicator_animating = false;
        } else {
            self.indicator_velocity = if self.reference_navigation_motion() {
                release_velocity.clamp(-2400.0, 2400.0) * 0.35
            } else {
                release_velocity.clamp(-4000.0, 4000.0)
            };
            self.indicator_animating = true;
        }
    }

    pub fn advance(&mut self, elapsed: Duration) {
        if self.reference_navigation_motion() {
            self.handover.advance_reference_tween(elapsed);
        } else {
            self.handover.advance(elapsed);
        }
        self.bar_presence.advance(elapsed);
        let reference = self.viewport.desktop && self.reference_navigation_motion();
        if reference {
            self.sidebar_motion.advance_reference_tween(elapsed);
        } else {
            self.sidebar_motion.advance(elapsed);
        }
        self.indicator_scale.advance(elapsed);
        let height = self.resolve_item_height();
        if self.viewport.desktop && height != self.item_height {
            self.release_indicator();
            self.item_height = height;
            self.indicator_position = self.selected as f64 * height;
            self.indicator_target = self.indicator_position;
            self.indicator_velocity = 0.0;
            self.indicator_animating = false;
        }
        for motion in self.destination_motion.values_mut() {
            motion.value.advance(elapsed);
            if reference {
                motion.opacity.advance_reference_tween(elapsed);
            } else {
                motion.opacity.advance(elapsed);
            }
        }
        self.child_motion.advance(elapsed);
        self.page_motion.advance(elapsed);
        if self.indicator_animating && !self.indicator_dragging {
            let (stiffness, damping_ratio, tolerance) = if self.reference_navigation_motion() {
                REFERENCE_INDICATOR_SPRING
            } else {
                (
                    AppMotionSpeed::Standard.spatial_stiffness(),
                    AppMotionSpeed::Standard.spatial_damping_ratio(),
                    crate::motion::MOTION_DISTANCE_EPSILON,
                )
            };
            let (position, velocity) = crate::motion::sample_spring(
                self.indicator_position,
                self.indicator_target,
                self.indicator_velocity,
                stiffness,
                damping_ratio,
                elapsed.as_secs_f64(),
            );
            self.indicator_position = if self.reference_navigation_motion() {
                let max = self.destination_keys.len().saturating_sub(1) as f64 * self.item_height;
                position.clamp(0.0, max)
            } else {
                position
            };
            self.indicator_velocity = velocity;
            if (position - self.indicator_target).abs() <= tolerance && velocity.abs() <= tolerance
            {
                self.indicator_position = self.indicator_target;
                self.indicator_velocity = 0.0;
                self.indicator_animating = false;
            }
        }
        if let Some(handle) = &mut self.resize_handle {
            handle.advance(elapsed);
        }
    }

    pub fn is_animating(&self) -> bool {
        self.handover.is_animating()
            || self.bar_presence.is_animating()
            || self.sidebar_motion.is_animating()
            || self.indicator_scale.is_animating()
            || self.indicator_animating
            || self
                .destination_motion
                .values()
                .any(|motion| motion.value.is_animating() || motion.opacity.is_animating())
            || self.page_motion.is_animating()
            || self.child_motion.moving()
            || self
                .resize_handle
                .as_ref()
                .is_some_and(|handle| handle.overscroll().abs() >= 0.001)
    }

    /// Diagnostic bitmask and sidebar values for frame-stat investigations.
    #[doc(hidden)]
    pub fn animation_probe(&self) -> (u16, f64, f64, f64, f64, f64) {
        let mut mask = 0_u16;
        if self.handover.is_animating() || self.bar_presence.is_animating() {
            mask |= 1;
        }
        if self.sidebar_motion.is_animating() {
            mask |= 2;
        }
        if self.indicator_scale.is_animating() {
            mask |= 4;
        }
        if self.indicator_animating {
            mask |= 8;
        }
        if self
            .destination_motion
            .values()
            .any(|motion| motion.value.is_animating())
        {
            mask |= 16;
        }
        if self
            .destination_motion
            .values()
            .any(|motion| motion.opacity.is_animating())
        {
            mask |= 32;
        }
        if self.child_motion.moving()
            || self.page_motion.rows.values().any(|page| page.opacity.is_animating())
        {
            mask |= 64;
        }
        if self
            .page_motion
            .rows
            .values()
            .any(|page| page.offset_x.is_animating())
        {
            mask |= 128;
        }
        if self
            .page_motion
            .rows
            .values()
            .any(|page| page.offset_y.is_animating())
        {
            mask |= 256;
        }
        if self
            .resize_handle
            .as_ref()
            .is_some_and(|handle| handle.overscroll().abs() >= 0.001)
        {
            mask |= 512;
        }
        (
            mask,
            self.sidebar_start,
            self.sidebar_target,
            if self.sidebar_start == self.sidebar_target {
                1.0
            } else {
                (self.sidebar_motion.progress().value - self.sidebar_start)
                    / (self.sidebar_target - self.sidebar_start)
            },
            self.handover.progress().value,
            self.indicator_scale.progress().value,
        )
    }

    pub fn frame(&self) -> AppNavigationFrame {
        let viewport = self.viewport;
        let progress = if viewport.desktop {
            1.0
        } else {
            let value = self.handover.progress().value;
            if self.reference_navigation_motion() {
                value.clamp(0.0, 1.0)
            } else {
                value.max(0.0)
            }
        };
        let geometry = self.effective_bar().resolve(
            viewport.desktop,
            viewport.landscape,
            viewport.window_width,
            viewport.width,
            progress,
        );
        let width = if viewport.desktop {
            self.animated_sidebar_width()
        } else if self.reference_navigation_motion() && !viewport.landscape {
            // The historical rail switched to desktop width on portrait exit.
            super::AppAdaptiveMasterDetailLayout::default_master_width(viewport.window_width, true)
                * progress
        } else {
            geometry.sidebar_width
        };
        AppNavigationFrame {
            presentation: geometry.presentation,
            sidebar_width: width,
            bottom_height: if viewport.desktop {
                0.0
            } else {
                (72.0 + viewport.safe_bottom) * (1.0 - progress).max(0.0)
            },
            handover_progress: progress,
            bottom_rotation_radians: -std::f64::consts::FRAC_PI_2 * progress,
            icon_only: viewport.desktop && width < 128.0,
            indicator_offset: self.indicator_position,
            item_height: self.item_height,
            show_resize_handle: geometry.show_resize_handle && width > 0.5,
        }
    }

    fn desktop_destination_selection(
        &self,
        destination: &AppNavigationDestination,
        index: usize,
    ) -> (f32, ColorRole, Option<(ColorRole, f32)>) {
        let selected = index == self.selected;
        let selection = self
            .destination_motion
            .get(&destination.key)
            .map_or(if selected { 1.0 } else { 0.0 }, |motion| {
                motion.opacity.progress().value.clamp(0.0, 1.0)
            });
        let (color, color_blend) = if selection <= 0.0 {
            (ColorRole::OnSurfaceVariant, None)
        } else if selection >= 1.0 {
            (ColorRole::Primary, None)
        } else if selected {
            (
                ColorRole::Primary,
                Some((ColorRole::OnSurfaceVariant, (1.0 - selection) as f32)),
            )
        } else {
            (
                ColorRole::OnSurfaceVariant,
                Some((ColorRole::Primary, selection as f32)),
            )
        };
        (selection as f32, color, color_blend)
    }

    fn desktop_indicator_scale(&self, frame: AppNavigationFrame) -> (f64, f64) {
        let indicator_height = self
            .highlight_height
            .unwrap_or(frame.item_height - 4.0)
            .min(frame.item_height - 4.0)
            .max(0.0);
        let indicator_scale = 1.0 + 0.08 * self.indicator_scale.progress().value;
        (indicator_scale, indicator_height * indicator_scale)
    }

    /// Desktop indicator and destination springs can move while both cached
    /// catalog pages fade. Only page alpha, destination text format and the
    /// indicator's vertical offset change in that state; topology and all
    /// other geometry stay identical.
    #[doc(hidden)]
    pub fn desktop_fade_updates<'a>(
        &self,
        destinations: &[AppNavigationDestination],
        pages: impl Iterator<Item = &'a str>,
    ) -> Option<AppNavigationFadeFrame> {
        let mask = self.animation_probe().0;
        let changing = 8 | 32 | 64;
        if !self.viewport.desktop
            || self.page_transition != AppNavigationPageTransition::Fade
            || mask & 64 == 0
            || mask & !changing != 0
        {
            return None;
        }
        let frame = self.frame();
        if frame.icon_only {
            return None;
        }
        let stacked = self.label_layout == AppNavigationLabelLayout::Below;
        let mut updates = Vec::with_capacity(destinations.len() * 2 + 2);
        for page in pages {
            let Some(motion) = self.page_motion.rows.get(page) else {
                continue;
            };
            if motion.visited {
                updates.push(AppNavigationFadeUpdate::Opacity {
                    key: format!("{}:page:{page}", self.key),
                    opacity: self.page_motion.page_opacity(motion),
                });
            }
        }
        for (index, destination) in destinations.iter().enumerate() {
            let selected = index == self.selected;
            let (selection, color, color_blend) =
                self.desktop_destination_selection(destination, index);
            let icon = if selected {
                &destination.selected_icon
            } else {
                &destination.icon
            };
            if matches!(icon.widget, Widget::Icon { .. }) {
                let mut icon_format = icon.text_format;
                if let Some((role, blend)) = color_blend {
                    let mut format = icon_format.unwrap_or_default();
                    format.color_blend = Some((role, blend));
                    icon_format = Some(format);
                }
                updates.push(AppNavigationFadeUpdate::Format {
                    // icon_slot namespaces the host icon subtree beneath its slot key.
                    key: format!("{}:rail-icon:{}:{}", self.key, destination.key, icon.key),
                    color,
                    format: icon_format,
                });
            }
            let unselected_weight = if stacked { 500.0 } else { 400.0 };
            let selected_weight = if stacked { 700.0 } else { 600.0 };
            let mut label_format = Self::desktop_label_format(stacked, selected);
            label_format.weight =
                unselected_weight + (selected_weight - unselected_weight) * selection;
            label_format.color_blend = color_blend;
            updates.push(AppNavigationFadeUpdate::Format {
                key: format!("{}:rail-label:{}", self.key, destination.key),
                color,
                format: Some(label_format),
            });
        }
        Some(AppNavigationFadeFrame {
            updates,
            indicator_offset: frame.indicator_offset,
            indicator_local_y: {
                let (_, scaled_height) = self.desktop_indicator_scale(frame);
                frame.indicator_offset + (frame.item_height - scaled_height) / 2.0
            },
        })
    }
}

fn check_inputs(
    selected: usize,
    destinations: &[AppNavigationDestination],
    content: AppNavigationContent<'_>,
) -> Result<(), AppNavigationError> {
    if destinations.is_empty() {
        return Err(AppNavigationError::EmptyDestinations);
    }
    if selected >= destinations.len() {
        return Err(AppNavigationError::InvalidSelection);
    }
    let mut seen = HashSet::new();
    if destinations
        .iter()
        .any(|item| item.key.is_empty() || !seen.insert(&item.key))
    {
        return Err(AppNavigationError::DuplicateKey);
    }
    if let AppNavigationContent::Pages(pages) = content {
        if pages.len() != destinations.len() {
            return Err(AppNavigationError::PageCountMismatch);
        }
        let mut page_keys = HashSet::new();
        if pages
            .iter()
            .any(|page| page.key.is_empty() || !page_keys.insert(&page.key))
        {
            return Err(AppNavigationError::DuplicateKey);
        }
    }
    Ok(())
}

impl AppAdaptiveNavigationView {
    pub fn destination_key(&self, item: &str, bottom: bool) -> String {
        format!(
            "{}:{}:destination:{}",
            self.key,
            if bottom { "bottom" } else { "rail" },
            item
        )
    }
    pub fn quick_action_key(&self, item: &str) -> String {
        format!("{}:quick:{}", self.key, item)
    }
    pub fn resize_key(&self) -> String {
        format!("{}:resize", self.key)
    }
    pub fn destination_scroll_key(&self) -> String {
        format!("{}:rail:scroll", self.key)
    }

    /// The caller applies returned selection/width changes to its controlled
    /// state and invokes `update` again. A split-handle numeric command is the
    /// keyboard/accessibility path; pointer drags use the methods below.
    pub fn handle_command(&mut self, command: &Command) -> Vec<AppNavigationEvent> {
        match command {
            Command::Click { key } => {
                if let Some(index) = self.destination_keys.iter().position(|item| {
                    *key == self.destination_key(item, false)
                        || *key == self.destination_key(item, true)
                }) {
                    return vec![AppNavigationEvent::DestinationSelected(index)];
                }
                if let Some(action) = self
                    .quick_actions
                    .iter()
                    .find(|action| *key == self.quick_action_key(&action.key))
                {
                    return vec![AppNavigationEvent::QuickAction(action.key.clone())];
                }
                Vec::new()
            }
            Command::ChangeNumber { key, value }
                if *key == self.resize_key() && self.frame().show_resize_handle =>
            {
                let width =
                    (f64::from(*value) * self.viewport.width).clamp(60.0, self.max_sidebar_width());
                self.set_dragged_width(width);
                vec![
                    AppNavigationEvent::SidebarWidthChanged(width),
                    AppNavigationEvent::SidebarResizeEnd,
                ]
            }
            _ => Vec::new(),
        }
    }

    fn effective_bar(&self) -> AppAdaptiveNavigationBar {
        if self.floating {
            AppAdaptiveNavigationBar {
                desktop_auto_collapse: true,
                desktop_collapse_window_width: f64::INFINITY,
                sidebar_resizable: false,
                ..self.bar
            }
        } else {
            self.bar
        }
    }

    fn max_sidebar_width(&self) -> f64 {
        480.0_f64.clamp(60.0, (self.viewport.width - 360.0).max(60.0))
    }
    fn default_sidebar_width(&self) -> f64 {
        if self.viewport.window_width >= 1200.0 {
            224.0
        } else {
            196.0
        }
    }
    fn set_dragged_width(&mut self, width: f64) {
        self.bar.saved_sidebar_width = Some(width);
        self.sidebar_start = width;
        self.sidebar_target = width;
        self.sidebar_motion.jump_position(self.sidebar_target);
    }

    /// Call on pointer-down in the resize node, then send relative logical dx.
    pub fn begin_resize(&mut self) -> bool {
        let frame = self.frame();
        if !frame.show_resize_handle || self.viewport.width <= 0.0 {
            return false;
        }
        let mut handle = AppVerticalSplitRatioHandle::new(
            frame.sidebar_width / self.viewport.width,
            self.viewport.width,
        );
        handle.style = AppSplitRatioHandleStyle::Navigation;
        handle.min_ratio = 60.0 / self.viewport.width;
        handle.max_ratio = self.max_sidebar_width() / self.viewport.width;
        handle.reset_ratio = self
            .default_sidebar_width()
            .clamp(60.0, self.max_sidebar_width())
            / self.viewport.width;
        handle.start_drag();
        self.resize_handle = Some(handle);
        self.resizing = true;
        true
    }
    pub fn resize_by(&mut self, dx: f64) -> Option<AppNavigationEvent> {
        let handle = self.resize_handle.as_mut()?;
        let directed = if self.viewport.rtl { -dx } else { dx };
        let width = handle.drag_by(directed) * self.viewport.width;
        self.set_dragged_width(width);
        Some(AppNavigationEvent::SidebarWidthChanged(width))
    }
    pub fn end_resize(&mut self) -> Option<AppNavigationEvent> {
        self.resizing = false;
        self.resize_handle
            .as_mut()?
            .end_drag(self.viewport.reduce_motion)
            .then_some(AppNavigationEvent::SidebarResizeEnd)
    }
    pub fn resize_key_event(
        &mut self,
        key: SplitHandleKey,
        shift: bool,
    ) -> Vec<AppNavigationEvent> {
        if !self.frame().show_resize_handle || self.viewport.width <= 0.0 {
            return Vec::new();
        }
        let mut handle = AppVerticalSplitRatioHandle::new(
            self.frame().sidebar_width / self.viewport.width,
            self.viewport.width,
        );
        handle.min_ratio = 60.0 / self.viewport.width;
        handle.max_ratio = self.max_sidebar_width() / self.viewport.width;
        let width = handle.key(key, shift) * self.viewport.width;
        self.set_dragged_width(width);
        vec![
            AppNavigationEvent::SidebarWidthChanged(width),
            AppNavigationEvent::SidebarResizeEnd,
        ]
    }
    pub fn reset_sidebar_width(&mut self) -> Vec<AppNavigationEvent> {
        if !self.frame().show_resize_handle {
            return Vec::new();
        }
        let width = self
            .default_sidebar_width()
            .clamp(60.0, self.max_sidebar_width());
        self.set_dragged_width(width);
        vec![
            AppNavigationEvent::SidebarWidthChanged(width),
            AppNavigationEvent::SidebarResizeEnd,
        ]
    }

    /// Wheel input belongs to the desktop destination list, not its pages.
    pub fn destination_wheel(&mut self, delta_y: f64) -> Option<AppNavigationEvent> {
        if !self.initialized || !self.viewport.desktop || self.indicator_dragging || delta_y == 0.0
        {
            return None;
        }
        if self.wheel_accumulator != 0.0
            && self.wheel_accumulator.is_sign_negative() != delta_y.is_sign_negative()
        {
            self.wheel_accumulator = 0.0;
        }
        self.wheel_accumulator += delta_y;
        if self.wheel_accumulator.abs() < 24.0 {
            return None;
        }
        let step = if self.wheel_accumulator < 0.0 { -1 } else { 1 };
        self.wheel_accumulator = 0.0;
        let next = (self.selected as isize + step)
            .clamp(0, self.destination_keys.len() as isize - 1) as usize;
        (next != self.selected).then_some(AppNavigationEvent::DestinationSelected(next))
    }

    // A reflow invalidates the pointer's old row coordinates. Flutter's
    // _updateItemHeight drops the gesture without selecting another row.
    fn release_indicator(&mut self) {
        if self.indicator_dragging {
            self.indicator_dragging = false;
            self.indicator_velocity = 0.0;
            self.indicator_scale.animate_to(0.0);
            self.drag_delta = 0.0;
        }
    }

    /// `y` is relative to the scrolled desktop destination list.
    pub fn begin_indicator_drag(&mut self, y: f64) -> bool {
        if !self.initialized
            || !self.viewport.desktop
            || y < self.indicator_position - 6.0
            || y > self.indicator_position + self.item_height + 6.0
        {
            return false;
        }
        self.indicator_dragging = true;
        self.indicator_animating = false;
        self.indicator_velocity = 0.0;
        self.indicator_scale.animate_to(1.0);
        self.drag_start_position = self.indicator_position;
        self.drag_delta = 0.0;
        self.drag_target = self.selected;
        true
    }
    pub fn drag_indicator_by(&mut self, dy: f64) -> Option<AppNavigationEvent> {
        if !self.indicator_dragging {
            return None;
        }
        self.drag_delta += dy;
        let max = self.destination_keys.len().saturating_sub(1) as f64 * self.item_height;
        self.indicator_position = (self.drag_start_position + self.drag_delta).clamp(0.0, max);
        let index = ((self.indicator_position / self.item_height).round() as usize)
            .min(self.destination_keys.len().saturating_sub(1));
        if index == self.drag_target {
            return None;
        }
        self.drag_target = index;
        Some(AppNavigationEvent::DestinationSelected(index))
    }
    pub fn end_indicator_drag(&mut self, velocity_y: f64) -> Option<AppNavigationEvent> {
        if !self.indicator_dragging {
            return None;
        }
        self.release_indicator();
        let index = ((self.indicator_position / self.item_height).round() as usize)
            .min(self.destination_keys.len().saturating_sub(1));
        self.retarget_indicator(index as f64 * self.item_height, velocity_y);
        Some(AppNavigationEvent::DestinationSelected(index))
    }

    /// 宿主负责滚动控制器，滚动动效可通过 `reveal_scroll_spec` 获取。
    pub fn reveal_scroll_delta(&self, current_offset: f64, viewport_height: f64) -> f64 {
        let top = self.selected as f64 * self.item_height;
        let bottom = top + self.item_height;
        let target = if top < current_offset || self.item_height >= viewport_height {
            top
        } else if bottom > current_offset + viewport_height {
            bottom - viewport_height
        } else {
            current_offset
        };
        let max =
            (self.destination_keys.len() as f64 * self.item_height - viewport_height).max(0.0);
        target.clamp(0.0, max) - current_offset
    }
    pub fn reveal_scroll_duration(&self) -> Duration {
        self.reveal_scroll_spec()
            .duration_for(false, self.viewport.reduce_motion)
    }
    pub fn reveal_scroll_spec(&self) -> AppMotionSpec {
        if self.reference_navigation_motion() {
            REFERENCE_NAVIGATION_CONTENT
        } else {
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard)
        }
    }
}

impl AppAdaptiveNavigationView {
    /// Synchronize controlled pages and let the host render configuration errors.
    pub fn pages_or_else(
        &mut self,
        viewport: AppNavigationViewport,
        selected: usize,
        destinations: &[AppNavigationDestination],
        pages: &[View],
        on_error: impl FnOnce(AppNavigationError) -> View,
    ) -> View {
        let content = AppNavigationContent::Pages(pages);
        self.update(viewport, selected, destinations, content)
            .and_then(|()| self.view(destinations, content))
            .unwrap_or_else(on_error)
    }

    /// Build a real retained tree. Call `update` before this method and after
    /// each controlled input change; all page keys in the mounted tree must be
    /// globally unique as required by UiTree.
    pub fn view(
        &self,
        destinations: &[AppNavigationDestination],
        content: AppNavigationContent<'_>,
    ) -> Result<View, AppNavigationError> {
        self.view_impl(destinations, content, false)
    }

    fn view_impl(
        &self,
        destinations: &[AppNavigationDestination],
        content: AppNavigationContent<'_>,
        lazy: bool,
    ) -> Result<View, AppNavigationError> {
        check_inputs(self.selected, destinations, content)?;
        if !self.initialized
            || destinations.len() != self.destination_keys.len()
            || destinations
                .iter()
                .zip(&self.destination_keys)
                .any(|(item, key)| item.key != *key)
            || match content {
                AppNavigationContent::Pages(pages) => {
                    pages.len() != self.page_motion.rows.len()
                        || pages
                            .iter()
                            .any(|page| !self.page_motion.rows.contains_key(&page.key))
                }
                AppNavigationContent::Child(_) => !self.page_motion.rows.is_empty(),
            }
        {
            return Err(AppNavigationError::NotUpdated);
        }
        let viewport = self.viewport;
        let frame = self.frame();
        let sidebar_width = frame.sidebar_width.max(0.0);
        let body_height = (viewport.height - frame.bottom_height).max(0.0);
        let content_width = (viewport.width - sidebar_width).max(0.0);
        let content_x = if viewport.rtl { 0.0 } else { sidebar_width };
        let side_x = if viewport.rtl {
            viewport.width - sidebar_width
        } else {
            0.0
        };
        let mut children = vec![self.content_view(content, content_x, content_width, body_height, lazy)];

        if sidebar_width > 0.5 {
            children.push(if viewport.desktop {
                self.desktop_sidebar(destinations, frame, side_x, body_height)
            } else {
                self.mobile_rail(destinations, frame, side_x, body_height)
            });
            if !viewport.desktop {
                // The expanded content paints over the rail's hard reveal edge.
                children.swap(0, 1);
            }
        }
        if !viewport.desktop && frame.handover_progress < 1.0 {
            children.push(self.mobile_bottom(destinations, frame));
        }
        if frame.show_resize_handle && viewport.width > 0.0 {
            let max_width = self.max_sidebar_width();
            // The handle follows the spring, but its slider value and spoken
            // percentage use the same bounded ratio as drag and keyboard input.
            let min_width = AppAdaptiveNavigationBar::ICON_ONLY_WIDTH;
            let ratio = sidebar_width.clamp(min_width, max_width) / viewport.width;
            let x = if viewport.rtl {
                viewport.width - sidebar_width - APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH / 2.0
            } else {
                sidebar_width - APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH / 2.0
            };
            let mut handle = place(
                View::new(
                    self.resize_key(),
                    Widget::Slider {
                        label: "调整导航栏宽度".into(),
                        value: ratio as f32,
                        min: (min_width / viewport.width) as f32,
                        max: (max_width / viewport.width) as f32,
                        step: (8.0 / viewport.width) as f32,
                    },
                ),
                x,
                0.0,
                APP_NAVIGATION_RATIO_HANDLE_HIT_WIDTH,
                body_height,
            );
            handle =
                handle.with_semantic_value(AppVerticalSplitRatioHandle::format_percentage(ratio));
            handle = handle.with_split_handle_style(
                self.resize_handle
                    .as_ref()
                    .map_or(0.0, |handle| handle.overscroll()) as f32,
                AppSplitRatioHandleStyle::Navigation,
            );
            children.push(handle);
        }
        Ok(View::group(self.key.clone(), children)
            .with_layout(Layout {
                width: Some(viewport.width as f32),
                height: Some(viewport.height as f32),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default()))
    }

    fn content_view(
        &self,
        content: AppNavigationContent<'_>,
        x: f64,
        width: f64,
        height: f64,
        lazy: bool,
    ) -> View {
        let mut children = Vec::new();
        match content {
            AppNavigationContent::Child(child) if self.animate_child && !self.viewport.reduce_motion => {
                children = self.child_motion.layers(&self.key, child, width, height);
            }
            AppNavigationContent::Child(child) => {
                let mut child = child.clone();
                child.layout.width = None;
                child.layout.height = None;
                child.layout.grow = 1.0;
                children.push(child);
            }
            AppNavigationContent::Pages(pages) => {
                children = self
                    .page_motion
                    .layers(&self.key, pages, self.selected, width, height, lazy);
            }
        }
        let body = place(
            View::group(format!("{}:content", self.key), children),
            x,
            0.0,
            width,
            height,
        );
        // A standalone child is already laid out at the rail boundary.
        // Clipping it again doubles coverage loss on fractional offsets.
        match content {
            AppNavigationContent::Child(_) => body,
            AppNavigationContent::Pages(_) => body.with_clip_radii(CornerRadii::default()),
        }
    }

    fn desktop_sidebar(
        &self,
        destinations: &[AppNavigationDestination],
        frame: AppNavigationFrame,
        x: f64,
        height: f64,
    ) -> View {
        let width = frame.sidebar_width;
        let inner = (width - 20.0).max(0.0);
        let start = 10.0;
        let header_top = self.viewport.safe_top + 10.0;
        let header_height = if self.show_title && !frame.icon_only {
            (f64::from(AppDesktopDensity::BODY.1) * self.viewport.text_scale).max(32.0)
        } else {
            32.0
        };
        let mut children = Vec::new();
        if let Some(icon) = &self.app_icon {
            let icon_x = if self.viewport.rtl {
                width - start - 22.0
            } else {
                start
            };
            children.push(icon_slot(
                icon,
                &format!("{}:header-icon", self.key),
                icon_x,
                header_top + (header_height - 22.0) / 2.0,
                22.0,
                Some(ColorRole::Primary),
            ));
        }
        {
            let title_x = if self.viewport.rtl {
                start
            } else {
                start + if self.app_icon.is_some() { 30.0 } else { 0.0 }
            };
            let title_width = (inner - if self.app_icon.is_some() { 30.0 } else { 0.0 }).max(0.0);
            let (size, line) = AppDesktopDensity::BODY;
            let line = f64::from(line) * self.viewport.text_scale;
            let mut title = text_node(
                format!("{}:title", self.key),
                &self.title,
                f64::from(size),
                ColorRole::OnSurface,
                title_x,
                header_top + (header_height - line) / 2.0,
                title_width,
                line,
            )
            .with_text_format(desktop_text_format(AppDesktopDensity::BODY, 600.0));
            title.semantics_excluded = false;
            if let Widget::Text { heading, .. } = &mut title.widget {
                *heading = true;
            }
            if !self.show_title || frame.icon_only {
                title = title.with_opacity(0.0);
            }
            children.push(title);
        }
        let mut cursor = header_top + header_height;
        if !self.quick_actions.is_empty() {
            cursor += 8.0;
        }
        for action in &self.quick_actions {
            let action_y = cursor;
            let action_width = inner;
            let label_height = f64::from(AppDesktopDensity::BODY.1) * self.viewport.text_scale;
            let action_height = if frame.icon_only {
                34.0
            } else {
                label_height.max(18.0) + 14.0
            };
            let capsule = place(
                View::new(
                    format!("{}:quick-surface:{}", self.key, action.key),
                    Widget::Surface {
                        color: ColorRole::NavigationSelection,
                        radius: (action_height / 2.0) as f32,
                    },
                ),
                start,
                action_y,
                action_width,
                action_height,
            )
            .with_surface_fill_bounds(Bounds::new(
                0.0,
                0.0,
                action_width as f32,
                action_height as f32,
            ))
            .with_semantics_excluded();
            children.push(capsule);
            children.push(
                hit_target(
                    self.quick_action_key(&action.key),
                    &action.label,
                    start,
                    action_y,
                    action_width,
                    action_height,
                    None,
                )
                .with_hit_target_style(
                    HitTargetStyle::new(
                        ColorRole::OnSurface,
                        if frame.icon_only { 14.0 } else { 999.0 },
                        0.04,
                        0.12,
                        0.12,
                    )
                    .with_keyboard_focus_only(),
                ),
            );
            let group_width = if frame.icon_only {
                18.0
            } else {
                18.0 + 8.0 + action.label_width
            };
            let content_left = start + ((action_width - group_width).max(0.0) / 2.0);
            let icon_x = if self.viewport.rtl && !frame.icon_only {
                content_left + action.label_width + 8.0
            } else {
                content_left
            };
            children.push(icon_slot(
                &action.icon,
                &format!("{}:quick-icon:{}", self.key, action.key),
                icon_x,
                action_y + (action_height - 18.0) / 2.0,
                18.0,
                Some(ColorRole::Primary),
            ));
            if !frame.icon_only {
                let label_x = if self.viewport.rtl {
                    content_left
                } else {
                    content_left + 26.0
                };
                children.push(
                    text_node(
                        format!("{}:quick-label:{}", self.key, action.key),
                        &action.label,
                        13.0,
                        ColorRole::Primary,
                        label_x,
                        action_y + (action_height - label_height) / 2.0,
                        action.label_width.min((action_width - 50.0).max(0.0)),
                        label_height,
                    )
                    .with_text_format(Self::desktop_label_format(false, true)),
                );
            }
            cursor += action_height + 6.0;
        }
        cursor += 8.0;
        let list_height = (height - cursor - 12.0).max(0.0);
        let content_height = (destinations.len() as f64 * frame.item_height).max(list_height);
        let mut rows = Vec::new();
        let (indicator_scale, scaled_height) = self.desktop_indicator_scale(frame);
        let scaled_width = inner * indicator_scale;
        rows.push(
            place(
                View::new(
                    format!("{}:indicator", self.key),
                    Widget::Surface {
                        color: ColorRole::NavigationSelection,
                        radius: (self.corner_radius * indicator_scale) as f32,
                    },
                ),
                (inner - scaled_width) / 2.0,
                frame.indicator_offset + (frame.item_height - scaled_height) / 2.0,
                scaled_width,
                scaled_height,
            )
            .with_surface_fill_bounds(Bounds::new(
                0.0,
                0.0,
                scaled_width as f32,
                scaled_height as f32,
            ))
            .with_semantics_excluded(),
        );
        for (index, destination) in destinations.iter().enumerate() {
            rows.push(self.desktop_destination(destination, index, frame, inner));
        }
        let row_group = place(
            View::group(format!("{}:rail:items", self.key), rows).with_navigation_group(),
            0.0,
            0.0,
            inner,
            content_height,
        );
        // SingleChildScrollView only clips when its content overflows. When
        // the list fits, the pressed indicator may expand into the rail inset.
        let list = if content_height > list_height {
            View::new(self.destination_scroll_key(), Widget::Scroll).with_children([row_group])
        } else {
            View::group(self.destination_scroll_key(), [row_group])
        };
        let scroll = place(list, start, cursor, inner, list_height);
        children.push(scroll);
        if self.floating {
            children.push(place(
                View::new(format!("{}:separator", self.key), Widget::Surface {
                    color: ColorRole::OutlineVariant, radius: 0.0,
                }),
                if self.viewport.rtl { 0.0 } else { width - 1.0 },
                0.0, 1.0, height,
            ));
            return place(View::group(format!("{}:rail", self.key), children), x, 0.0, width, height);
        }
        let radii = if self.viewport.rtl {
            CornerRadii {
                top_left: self.corner_radius as f32,
                bottom_left: self.corner_radius as f32,
                ..CornerRadii::default()
            }
        } else {
            CornerRadii {
                top_right: self.corner_radius as f32,
                bottom_right: self.corner_radius as f32,
                ..CornerRadii::default()
            }
        };
        place(
            // Flutter's non-acrylic sidebar has its own surface inside the
            // rounded Material. The page behind it uses the root surface.
            View::new(
                format!("{}:rail", self.key),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerLow,
                    radius: 0.0,
                },
            )
            .with_surface_radii(radii)
            .with_children(children),
            x,
            0.0,
            width,
            height,
        )
        .with_clip_radii(radii)
    }

    fn desktop_destination(
        &self,
        destination: &AppNavigationDestination,
        index: usize,
        frame: AppNavigationFrame,
        width: f64,
    ) -> View {
        let selected = index == self.selected;
        // Flutter tweens destination color and label weight with fadeFor(Standard)
        // while the selected icon glyph switches immediately.
        let (selection, color, color_blend) =
            self.desktop_destination_selection(destination, index);
        let y = index as f64 * frame.item_height;
        let icon = if selected {
            &destination.selected_icon
        } else {
            &destination.icon
        };
        let padding = if frame.icon_only {
            0.0
        } else {
            self.icon_padding
        };
        let stacked = self.label_layout == AppNavigationLabelLayout::Below && !frame.icon_only;
        let total = 18.0 + padding * 2.0 + 10.0 + destination.label_width;
        let centered = self.content_alignment == AppNavigationContentAlignment::Center;
        let start = if frame.icon_only || (stacked && centered) {
            (width - 18.0) / 2.0
        } else if stacked {
            if self.viewport.rtl {
                width - 22.0 - padding
            } else {
                4.0 + padding
            }
        } else if self.content_alignment == AppNavigationContentAlignment::Center {
            ((width - total).max(0.0) / 2.0) + padding
        } else if self.viewport.rtl {
            width - 10.0 - padding - 18.0
        } else {
            10.0 + padding
        };
        let icon_x = if self.viewport.rtl
            && !frame.icon_only
            && !stacked
            && self.content_alignment == AppNavigationContentAlignment::Center
        {
            ((width - total).max(0.0) / 2.0) + destination.label_width + 10.0 + padding
        } else {
            start
        };
        let icon_y = if stacked {
            (frame.item_height - (18.0 + 3.0 + self.viewport.measured_label_height)) / 2.0
        } else {
            (frame.item_height - 18.0) / 2.0
        };
        let mut icon_view = icon_slot(
            icon,
            &format!("{}:rail-icon:{}", self.key, destination.key),
            icon_x,
            icon_y,
            18.0,
            Some(color),
        );
        if matches!(icon_view.widget, Widget::Icon { .. })
            && let Some((role, weight)) = color_blend {
            let mut format = icon_view.text_format.unwrap_or_default();
            format.color_blend = Some((role, weight));
            icon_view.text_format = Some(format);
        }
        let mut visual = vec![icon_view];
        if !frame.icon_only {
            let max_label = (width - 18.0 - 30.0 - padding * 2.0).max(0.0);
            let label_width = destination.label_width.min(if stacked {
                (width - 8.0).max(0.0)
            } else {
                max_label
            });
            let label_x = if stacked && centered {
                (width - label_width) / 2.0
            } else if stacked {
                if self.viewport.rtl {
                    width - 4.0 - label_width
                } else {
                    4.0
                }
            } else if self.viewport.rtl {
                (icon_x - 10.0 - label_width).max(0.0)
            } else {
                icon_x + 18.0 + 10.0
            };
            let label_y = if stacked {
                icon_y + 21.0 + padding
            } else {
                (frame.item_height - self.viewport.measured_label_height) / 2.0
            };
            let mut format = Self::desktop_label_format(stacked, selected);
            let unselected_weight = if stacked { 500.0 } else { 400.0 };
            let selected_weight = if stacked { 700.0 } else { 600.0 };
            format.weight =
                unselected_weight + (selected_weight - unselected_weight) * selection as f32;
            format.color_blend = color_blend;
            visual.push(
                text_node(
                    format!("{}:rail-label:{}", self.key, destination.key),
                    &destination.label,
                    if stacked { 12.0 } else { 13.0 },
                    color,
                    label_x,
                    label_y,
                    label_width,
                    self.viewport.measured_label_height,
                )
                .with_text_format(format),
            );
        }
        visual.insert(
            0,
            hit_target(
                self.destination_key(&destination.key, false),
                &destination.label,
                0.0,
                0.0,
                width,
                frame.item_height,
                Some(selected),
            )
            .with_hit_target_style(
                HitTargetStyle::new(
                    ColorRole::Primary,
                    self.corner_radius as f32,
                    // Selection owns its background and pressed scale. Keep the
                    // larger hit target for pointer input and keyboard focus.
                    if selected { 0.0 } else { 0.14 },
                    0.14,
                    if selected { 0.0 } else { 0.18 },
                )
                .with_rounded_ink()
                .with_keyboard_focus_only(),
            ),
        );
        place(
            View::group(format!("{}:rail-row:{}", self.key, destination.key), visual),
            0.0,
            y,
            width,
            frame.item_height,
        )
    }
}
#[path = "mobile_navigation.rs"]
mod mobile_navigation;

fn place(mut view: View, x: f64, y: f64, width: f64, height: f64) -> View {
    view.layout.width = Some(width.max(0.0) as f32);
    view.layout.height = Some(height.max(0.0) as f32);
    view.layout.grow = 0.0;
    view.layout.absolute = Some(AbsolutePosition {
        left: x as f32,
        top: y as f32,
    });
    view
}

fn namespace(view: &View, prefix: &str) -> View {
    let mut result = view.clone();
    fn rename(node: &mut View, prefix: &str) {
        node.key = format!("{}:{}", prefix, node.key);
        for child in &mut node.children {
            rename(child, prefix);
        }
    }
    rename(&mut result, prefix);
    result
}

fn icon_slot(view: &View, key: &str, x: f64, y: f64, size: f64, tint: Option<ColorRole>) -> View {
    let mut icon = namespace(view, key);
    if let Widget::Icon {
        size: icon_size,
        color,
        ..
    } = &mut icon.widget
    {
        *icon_size = size as f32;
        if let Some(tint) = tint {
            *color = tint;
        }
    }
    place(icon, x, y, size, size)
        .with_input_excluded()
        .with_semantics_excluded()
}

fn desktop_text_format((size, height): (f32, f32), weight: f32) -> TextFormat {
    TextFormat {
        font_size: Some(size),
        weight,
        line_height: Some(height / size),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn text_node(
    key: String,
    text: &str,
    size: f64,
    color: ColorRole,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> View {
    place(
        View::new(
            key,
            Widget::Text {
                text: text.to_owned(),
                size: size as f32,
                color,
                heading: false,
            },
        ),
        x,
        y,
        width,
        height,
    )
    // Desktop text already ellipsizes inside the rail. An extra antialiased
    // clip at the advance width trims glyph edges at fractional pixel ratios.
    .with_semantics_excluded()
}

fn hit_target(
    key: String,
    label: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    selected: Option<bool>,
) -> View {
    let mut target = place(
        View::new(
            key,
            Widget::HitTarget {
                label: label.to_owned(),
            },
        ),
        x,
        y,
        width,
        height,
    );
    if let Some(selected) = selected {
        target = target.with_navigation_destination(selected);
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_view<'a>(view: &'a View, key: &str) -> &'a View {
        if view.key == key {
            return view;
        }
        view.children
            .iter()
            .find_map(|child| find_view_optional(child, key))
            .unwrap_or_else(|| panic!("missing view {key}"))
    }

    fn find_view_optional<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            Some(view)
        } else {
            view.children
                .iter()
                .find_map(|child| find_view_optional(child, key))
        }
    }

    fn find_view_prefix<'a>(view: &'a View, prefix: &str) -> Option<&'a View> {
        if view.key.starts_with(prefix) {
            return Some(view);
        }
        view.children
            .iter()
            .find_map(|child| find_view_prefix(child, prefix))
    }

    mod child_fade {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/longterm/navigation_child_fade.rs"));
    }

    #[test]
    fn navigation_pages_use_local_fade() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let pages = ["a", "b"].map(|key| View::group(format!("{key}:body"), []));
        let mut nav = AppAdaptiveNavigationView::new("nav", AppAdaptiveNavigationBar::default(), 0);
        let viewport = AppNavigationViewport::default();
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Pages(&pages),
        )
        .unwrap();
        let initial = nav
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        assert_eq!(find_view(&initial, "nav:page:a:body").opacity, Some(1.0));
        assert!(!nav.is_animating());
        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Pages(&pages),
        )
        .unwrap();
        nav.advance(Duration::from_millis(100));
        let view = nav
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        let outgoing = find_view(&view, "nav:page:a:body");
        let incoming = find_view(&view, "nav:page:b:body");
        assert_eq!(outgoing.translation, None);
        assert_eq!(incoming.translation, None);
        assert!(
            outgoing
                .opacity
                .is_some_and(|opacity| opacity > 0.0 && opacity < 1.0)
        );
        assert!(
            incoming
                .opacity
                .is_some_and(|opacity| opacity > 0.0 && opacity < 1.0)
        );
        assert!(outgoing.disabled && outgoing.semantics_excluded);
        assert!(!incoming.disabled && !incoming.semantics_excluded);

        let previous = (outgoing.opacity, incoming.opacity);
        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Pages(&pages),
        )
        .unwrap();
        let unchanged = nav
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        assert_eq!(find_view(&unchanged, "nav:page:a:body").opacity, previous.0);
        assert_eq!(find_view(&unchanged, "nav:page:b:body").opacity, previous.1);
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Pages(&pages),
        )
        .unwrap();
        let interrupted = nav
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        assert_eq!(
            find_view(&interrupted, "nav:page:a:body").opacity,
            previous.0
        );
        assert_eq!(
            find_view(&interrupted, "nav:page:b:body").opacity,
            previous.1
        );

        let reduced = AppNavigationViewport {
            reduce_motion: true,
            ..viewport
        };
        nav.update(
            reduced,
            1,
            &destinations,
            AppNavigationContent::Pages(&pages),
        )
        .unwrap();
        let reduced_view = nav
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        assert_eq!(
            find_view(&reduced_view, "nav:page:a:body").opacity,
            Some(0.0)
        );
        assert_eq!(
            find_view(&reduced_view, "nav:page:b:body").opacity,
            Some(1.0)
        );
        assert!(!nav.is_animating());

        // Default-mode fractional pages retain float opacity while mid-fade,
        // but a rounded 8-bit endpoint paints directly or hides completely
        // even before the physical spring reports convergence.
        let mut terminal =
            AppAdaptiveNavigationView::new("terminal", AppAdaptiveNavigationBar::default(), 0);
        terminal
            .update(
                viewport,
                0,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
        terminal
            .update(
                viewport,
                1,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
        terminal.advance(Duration::from_millis(230));
        assert!(terminal.is_animating());
        let terminal_view = terminal
            .view(&destinations, AppNavigationContent::Pages(&pages))
            .unwrap();
        assert_eq!(
            find_view(&terminal_view, "terminal:page:a:body").opacity,
            Some(0.0)
        );
        assert_eq!(
            find_view(&terminal_view, "terminal:page:b:body").opacity,
            Some(1.0)
        );

        let mut reference =
            AppAdaptiveNavigationView::new("ref", AppAdaptiveNavigationBar::default(), 0);
        reference.page_transition = AppNavigationPageTransition::FlutterDesignReference;
        reference
            .update(
                viewport,
                0,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
        reference
            .update(
                viewport,
                1,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
        let mut frames = Vec::new();
        for milliseconds in [0, 50, 100, 150, 200] {
            if milliseconds != 0 {
                reference.advance(Duration::from_millis(50));
            }
            let view = reference
                .view(&destinations, AppNavigationContent::Pages(&pages))
                .unwrap();
            let outgoing = find_view(&view, "ref:page:a:body");
            let incoming = find_view(&view, "ref:page:b:body");
            let outgoing_y = outgoing.translation.unwrap().y;
            let incoming_y = incoming.translation.unwrap().y;
            if milliseconds == 0 {
                assert_eq!((outgoing_y, incoming_y), (0.0, 12.0));
            }
            if milliseconds == 200 {
                assert_eq!((outgoing_y, incoming_y), (-12.0, 0.0));
            }
            frames.push(serde_json::json!({
                "milliseconds": milliseconds,
                "outgoing_opacity": outgoing.opacity.unwrap(),
                "incoming_opacity": incoming.opacity.unwrap(),
                "outgoing_x": outgoing.translation.unwrap().x,
                "outgoing_y": outgoing_y,
                "incoming_x": incoming.translation.unwrap().x,
                "incoming_y": incoming_y,
            }));
        }
        println!(
            "RUST_REFERENCE_FRAMES={}",
            serde_json::json!({"frames": frames})
        );
    }

    #[test]
    fn standard_navigation_indicator_moves_through_intermediate_frames() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new(
            "nav",
            AppAdaptiveNavigationBar {
                desktop_auto_collapse: false,
                ..AppAdaptiveNavigationBar::default()
            },
            0,
        );
        let viewport = AppNavigationViewport::default();
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&View::group("body", [])),
        )
        .unwrap();
        assert!(!nav.is_animating());
        assert_eq!(nav.frame().indicator_offset, 0.0);

        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&View::group("body", [])),
        )
        .unwrap();
        assert!(nav.is_animating());
        assert_eq!(nav.frame().indicator_offset, 0.0);

        nav.advance(Duration::from_millis(32));
        let early = nav.frame().indicator_offset;
        let target = nav.frame().item_height;
        assert!(
            early > 0.0 && early < target,
            "standard navigation indicator must pass through an intermediate position: {early}"
        );
        nav.advance(Duration::from_millis(32));
        let mid = nav.frame().indicator_offset;
        assert!(
            mid > early && mid < target,
            "the next frame must continue moving toward the selected row: {early} -> {mid}"
        );

        nav.advance(Duration::from_secs(2));
        assert!(!nav.is_animating());
        assert_eq!(nav.frame().indicator_offset, target);
    }

    #[test]
    fn desktop_destination_colors_and_weight_transition_without_hard_cut() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::new(
                format!("{key}:icon"),
                Widget::Icon {
                    icon: ui_core::MaterialIcon::RadioButtonChecked,
                    size: 18.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            ),
            selected_icon: View::new(
                format!("{key}:selected-icon"),
                Widget::Icon {
                    icon: ui_core::MaterialIcon::RadioButtonCheckedRounded,
                    size: 18.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            ),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new(
            "nav",
            AppAdaptiveNavigationBar {
                desktop_auto_collapse: false,
                ..AppAdaptiveNavigationBar::default()
            },
            0,
        );
        let viewport = AppNavigationViewport::default();
        let body = View::group("body", []);
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        let initial = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let initial_label = find_view(&initial, "nav:rail-label:a");
        assert_eq!(initial_label.text_format.unwrap().weight, 600.0);
        assert_eq!(initial_label.text_format.unwrap().color_blend, None);
        let initial_b = find_view(&initial, "nav:rail-label:b");
        assert_eq!(initial_b.text_format.unwrap().weight, 400.0);
        assert_eq!(initial_b.text_format.unwrap().color_blend, None);

        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        assert!(nav.is_animating());
        let starting = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let old = find_view(&starting, "nav:rail-label:a");
        assert_eq!(
            old.text_format.unwrap().weight,
            600.0,
            "old selection must not jump on the starting frame"
        );
        assert_eq!(old.text_format.unwrap().color_blend, None);
        let incoming = find_view(&starting, "nav:rail-label:b");
        assert_eq!(incoming.text_format.unwrap().weight, 400.0);
        assert_eq!(incoming.text_format.unwrap().color_blend, None);

        nav.advance(Duration::from_millis(32));
        let moving = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let old_icon =
            find_view_prefix(&moving, "nav:rail-icon:a:").expect("outgoing destination icon");
        let old_label = find_view(&moving, "nav:rail-label:a");
        let new_icon =
            find_view_prefix(&moving, "nav:rail-icon:b:").expect("incoming destination icon");
        let new_label = find_view(&moving, "nav:rail-label:b");
        let old_format = old_label.text_format.unwrap();
        let new_format = new_label.text_format.unwrap();
        assert!(
            old_format.weight > 400.0 && old_format.weight < 600.0,
            "outgoing label weight must keep its previous weight and decay: {}",
            old_format.weight
        );
        assert!(
            new_format.weight > 400.0 && new_format.weight < 600.0,
            "incoming label weight must advance before reaching 600: {}",
            new_format.weight
        );
        let old_blend = old_format.color_blend.expect("outgoing label color blend");
        let new_blend = new_format.color_blend.expect("incoming label color blend");
        assert_eq!(old_blend.0, ColorRole::Primary);
        assert!(old_blend.1 > 0.0 && old_blend.1 < 1.0);
        assert_eq!(new_blend.0, ColorRole::OnSurfaceVariant);
        assert!(new_blend.1 > 0.0 && new_blend.1 < 1.0);
        let old_icon_blend = old_icon
            .text_format
            .and_then(|format| format.color_blend)
            .expect("outgoing icon color blend");
        let new_icon_blend = new_icon
            .text_format
            .and_then(|format| format.color_blend)
            .expect("incoming icon color blend");
        assert!(old_icon_blend.1 > 0.0 && old_icon_blend.1 < 1.0);
        assert!(new_icon_blend.1 > 0.0 && new_icon_blend.1 < 1.0);
        assert!(
            old_icon.key.starts_with("nav:rail-icon:a:"),
            "masked selected glyph switches immediately"
        );

        nav.advance(Duration::from_secs(2));
        assert!(!nav.is_animating());
        let settled = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let old_format = find_view(&settled, "nav:rail-label:a").text_format.unwrap();
        let new_format = find_view(&settled, "nav:rail-label:b").text_format.unwrap();
        assert_eq!(old_format.weight, 400.0);
        assert_eq!(old_format.color_blend, None);
        assert_eq!(new_format.weight, 600.0);
        assert_eq!(new_format.color_blend, None);
        assert_eq!(
            find_view(&settled, "nav:rail-label:b").widget,
            Widget::Text {
                text: "b".into(),
                size: 13.0,
                color: ColorRole::Primary,
                heading: false,
            },
            "the selected label settles back to its original role"
        );
        assert_eq!(
            find_view(&settled, "nav:rail-label:a").widget,
            Widget::Text {
                text: "a".into(),
                size: 13.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            }
        );
    }

    #[test]
    fn mobile_reverse_selection_keeps_visible_opacity_and_uses_shared_motion() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new("nav", AppAdaptiveNavigationBar::default(), 0);
        let viewport = AppNavigationViewport {
            width: 360.0,
            height: 640.0,
            window_width: 360.0,
            desktop: false,
            landscape: false,
            ..AppNavigationViewport::default()
        };
        let body = View::group("body", []);
        let opacity = |view: &View, key: &str| {
            find_view(view, key)
                .opacity
                .expect("mobile destination opacity")
        };
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        let initial = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        assert_eq!(opacity(&initial, "nav:bottom:indicator:a"), 1.0);
        assert_eq!(opacity(&initial, "nav:bottom:indicator:b"), 0.0);

        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        assert!(nav.is_animating());
        let starting = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        assert_eq!(opacity(&starting, "nav:bottom:indicator:a"), 1.0);
        assert_eq!(opacity(&starting, "nav:bottom:indicator:b"), 0.0);
        nav.advance(Duration::from_millis(64));
        let moving = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let before_a = opacity(&moving, "nav:bottom:indicator:a");
        let before_b = opacity(&moving, "nav:bottom:indicator:b");
        assert!(before_a > 0.0 && before_a < 1.0);
        assert!(before_b > 0.0 && before_b < 1.0);

        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        let reversed = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        assert_eq!(opacity(&reversed, "nav:bottom:indicator:a"), before_a);
        assert_eq!(opacity(&reversed, "nav:bottom:indicator:b"), before_b);
        nav.advance(Duration::from_millis(100));
        let continuing = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let after_a = opacity(&continuing, "nav:bottom:indicator:a");
        let after_b = opacity(&continuing, "nav:bottom:indicator:b");
        assert!(after_a > 0.0 && after_a < 1.0);
        assert!(after_b > 0.0 && after_b < 1.0);
        assert_ne!((after_a, after_b), (before_a, before_b));
        nav.advance(Duration::from_secs(2));
        assert!(!nav.is_animating());
        let settled = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        assert_eq!(opacity(&settled, "nav:bottom:indicator:a"), 1.0);
        assert_eq!(opacity(&settled, "nav:bottom:indicator:b"), 0.0);
    }

    #[test]
    fn retargeted_desktop_indicator_keeps_its_current_velocity() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new(
            "nav",
            AppAdaptiveNavigationBar {
                desktop_auto_collapse: false,
                ..AppAdaptiveNavigationBar::default()
            },
            0,
        );
        let viewport = AppNavigationViewport::default();
        let body = View::group("body", []);
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.advance(Duration::from_millis(32));
        let moving_position = nav.indicator_position;
        let moving_velocity = nav.indicator_velocity;
        assert!(moving_position > 0.0);
        assert!(moving_velocity > 0.0);

        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        assert_eq!(
            nav.indicator_position, moving_position,
            "reversing the destination must not reset the visible position"
        );
        assert!(
            nav.indicator_velocity > 0.0,
            "the running spring must continue from its current velocity"
        );
        nav.advance(Duration::from_millis(16));
        assert!(
            nav.indicator_position > moving_position,
            "carried momentum must keep the indicator moving before the reversed spring turns it around"
        );
    }

    #[test]
    fn desktop_fade_updates_match_full_tree_through_transition() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::new(
                format!("{key}:icon"),
                Widget::Icon {
                    icon: ui_core::MaterialIcon::SearchRounded,
                    size: 18.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            ),
            selected_icon: View::new(
                format!("{key}:selected-icon"),
                Widget::Icon {
                    icon: ui_core::MaterialIcon::WidgetsOutlined,
                    size: 18.0,
                    color: ColorRole::Primary,
                },
            ),
            label_width: 20.0,
        });
        let pages = [
            View::group("page-a", [View::group("page-a.body", [])]),
            View::group("page-b", [View::group("page-b.body", [])]),
        ];
        fn layout(tree: &mut ui_core::UiTree) {
            tree.layout_styled_logical(960.0, 640.0, |_, _, _, _| ui_core::Size::new(20.0, 18.0))
                .unwrap();
        }
        fn visual_snapshot(tree: &mut ui_core::UiTree) -> serde_json::Value {
            let mut snapshot = serde_json::to_value(tree.snapshot(0)).expect("mounted snapshot");
            let root = snapshot.as_object_mut().unwrap();
            root.remove("frame_id");
            for node in root["nodes"].as_array_mut().unwrap() {
                let node = node.as_object_mut().unwrap();
                node.remove("id");
                node.remove("parent");
                node.remove("source");
            }
            snapshot
        }
        for label_layout in [
            AppNavigationLabelLayout::Beside,
            AppNavigationLabelLayout::Below,
        ] {
            let mut nav = AppAdaptiveNavigationView::new(
                "nav",
                AppAdaptiveNavigationBar {
                    desktop_auto_collapse: false,
                    desktop_collapse_window_width: 1200.0,
                    sidebar_resizable: false,
                    saved_sidebar_width: Some(220.0),
                },
                0,
            );
            nav.label_layout = label_layout;
            let viewport = AppNavigationViewport::default();
            nav.update(
                viewport,
                0,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
            let initial = nav
                .view(&destinations, AppNavigationContent::Pages(&pages))
                .unwrap();
            let mut mounted = ui_core::UiTree::default();
            mounted.reconcile(initial).unwrap();
            layout(&mut mounted);

            nav.update(
                viewport,
                1,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .unwrap();
            let switched = nav
                .view(&destinations, AppNavigationContent::Pages(&pages))
                .unwrap();
            let mut full = ui_core::UiTree::default();
            full.reconcile(switched.clone()).unwrap();
            layout(&mut full);
            mounted.reconcile(switched).unwrap();
            layout(&mut mounted);

            let indicator_key = format!("{}:indicator", nav.key);
            let mut checked = 0;
            for _ in 0..200 {
                nav.advance(Duration::from_millis(8));
                nav.update(
                    viewport,
                    1,
                    &destinations,
                    AppNavigationContent::Pages(&pages),
                )
                .unwrap();
                let desired = nav
                    .view(&destinations, AppNavigationContent::Pages(&pages))
                    .unwrap();
                full.reconcile(desired).unwrap();
                layout(&mut full);
                let Some(frame) = nav.desktop_fade_updates(
                    &destinations,
                    pages.iter().map(|page| page.key.as_str()),
                ) else {
                    break;
                };
                for update in &frame.updates {
                    match update {
                        AppNavigationFadeUpdate::Opacity { key, opacity } => {
                            assert!(mounted.contains_animated_node(key));
                            mounted.set_animated_opacity(key, *opacity);
                        }
                        AppNavigationFadeUpdate::Format { key, color, format } => {
                            assert!(mounted.contains_animated_node(key));
                            mounted.set_animated_text_style(key, *color, *format);
                        }
                    }
                }
                mounted.set_animated_local_y(&indicator_key, frame.indicator_local_y);
                layout(&mut mounted);
                assert_eq!(
                    visual_snapshot(&mut mounted),
                    visual_snapshot(&mut full),
                    "incremental fade diverged for {label_layout:?} at frame {checked}"
                );
                checked += 1;
            }
            assert!(checked > 10, "transition should exercise several frames");
        }
    }

    #[test]
    fn mobile_destination_colors_blend_between_selection_states() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new("nav", AppAdaptiveNavigationBar::default(), 0);
        let viewport = AppNavigationViewport {
            width: 360.0,
            height: 640.0,
            window_width: 360.0,
            desktop: false,
            landscape: false,
            ..AppNavigationViewport::default()
        };
        let body = View::group("body", []);
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.advance(Duration::from_millis(64));
        let moving = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        let outgoing_icon =
            find_view_prefix(&moving, "nav:bottom:icon:a:").expect("outgoing mobile icon");
        let incoming_icon =
            find_view_prefix(&moving, "nav:bottom:icon:b:").expect("incoming mobile icon");
        let outgoing_label = find_view(&moving, "nav:bottom:label:a");
        let incoming_label = find_view(&moving, "nav:bottom:label:b");
        let outgoing_icon_blend = outgoing_icon
            .text_format
            .and_then(|format| format.color_blend)
            .expect("outgoing mobile icon color blend");
        let incoming_icon_blend = incoming_icon
            .text_format
            .and_then(|format| format.color_blend)
            .expect("incoming mobile icon color blend");
        let outgoing_label_blend = outgoing_label
            .text_format
            .and_then(|format| format.color_blend)
            .expect("outgoing mobile label color blend");
        let incoming_label_blend = incoming_label
            .text_format
            .and_then(|format| format.color_blend)
            .expect("incoming mobile label color blend");
        assert!(outgoing_icon_blend.1 > 0.0 && outgoing_icon_blend.1 < 1.0);
        assert!(incoming_icon_blend.1 > 0.0 && incoming_icon_blend.1 < 1.0);
        assert!(outgoing_label_blend.1 > 0.0 && outgoing_label_blend.1 < 1.0);
        assert!(incoming_label_blend.1 > 0.0 && incoming_label_blend.1 < 1.0);
        nav.advance(Duration::from_secs(2));
        assert!(!nav.is_animating());
        let settled = nav
            .view(&destinations, AppNavigationContent::Child(&body))
            .unwrap();
        assert_eq!(
            find_view(&settled, "nav:bottom:label:b").widget,
            Widget::Text {
                text: "b".into(),
                size: 12.0,
                color: ColorRole::OnSurface,
                heading: false,
            }
        );
        assert_eq!(
            find_view(&settled, "nav:bottom:label:a").widget,
            Widget::Text {
                text: "a".into(),
                size: 12.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            }
        );
    }

    #[test]
    fn starting_an_indicator_drag_clears_in_flight_click_velocity() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new(
            "nav",
            AppAdaptiveNavigationBar {
                desktop_auto_collapse: false,
                ..AppAdaptiveNavigationBar::default()
            },
            0,
        );
        let viewport = AppNavigationViewport::default();
        let body = View::group("body", []);
        nav.update(
            viewport,
            0,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.update(
            viewport,
            1,
            &destinations,
            AppNavigationContent::Child(&body),
        )
        .unwrap();
        nav.advance(Duration::from_millis(32));
        assert!(nav.indicator_velocity > 0.0);
        let y = nav.indicator_position + 2.0;
        assert!(nav.begin_indicator_drag(y));
        assert_eq!(nav.indicator_velocity, 0.0);
        nav.drag_indicator_by(10.0);
        nav.advance(Duration::from_millis(70));
        let pressed = nav.indicator_scale.progress();
        assert!(pressed.value > 0.0 && pressed.value < 1.0);
        nav.end_indicator_drag(0.0);
        assert_eq!(nav.indicator_scale.progress(), pressed);
        assert_eq!(
            nav.indicator_velocity, 0.0,
            "a paused drag release must not reuse the pre-drag click velocity"
        );
        nav.advance(Duration::from_millis(4));
        assert!(nav.indicator_scale.progress().value > pressed.value);
        nav.advance(Duration::from_secs(2));
        assert_eq!(nav.indicator_scale.progress().value, 0.0);
    }

    #[test]
    fn auto_collapsed_sidebar_settles_after_width_round_trip() {
        let destinations = ["a", "b"].map(|key| AppNavigationDestination {
            key: key.into(),
            label: key.into(),
            icon: View::group(format!("{key}:icon"), []),
            selected_icon: View::group(format!("{key}:selected-icon"), []),
            label_width: 10.0,
        });
        let mut nav = AppAdaptiveNavigationView::new("nav", AppAdaptiveNavigationBar::default(), 0);
        let body = View::group("body", []);
        let mut viewport = AppNavigationViewport::default();
        let mut update = |nav: &mut AppAdaptiveNavigationView, width: f64| {
            viewport.width = width;
            viewport.window_width = width;
            nav.update(
                viewport,
                0,
                &destinations,
                AppNavigationContent::Child(&body),
            )
            .unwrap();
        };
        update(&mut nav, 1285.0);
        assert_eq!(nav.sidebar_target, 224.0);
        assert!(!nav.is_animating());
        update(&mut nav, 785.0);
        assert_eq!(nav.sidebar_target, 60.0);
        nav.advance(Duration::from_millis(70));
        let before = nav.animated_sidebar_width();
        let speed = nav.sidebar_motion.progress().velocity;
        assert!(before > 60.0 && before < 224.0 && speed < 0.0);
        update(&mut nav, 1285.0);
        assert_eq!(nav.animated_sidebar_width(), before);
        assert_eq!(nav.sidebar_motion.progress().velocity, speed);
        nav.advance(Duration::from_millis(4));
        assert!(nav.animated_sidebar_width() < before);
        update(&mut nav, 785.0);
        for _ in 0..130 {
            nav.advance(Duration::from_millis(8));
            update(&mut nav, 785.0);
        }
        assert!(
            !nav.is_animating(),
            "collapsed sidebar must settle: probe={:?} motion={:?}",
            nav.animation_probe(),
            nav.sidebar_motion.probe(),
        );
        update(&mut nav, 1285.0);
        assert_eq!(nav.sidebar_target, 224.0);
        for frame in 0..300 {
            nav.advance(Duration::from_millis(8));
            update(&mut nav, 1285.0);
            let _ = frame;
        }
        assert!(
            !nav.is_animating(),
            "expanded sidebar must settle: probe={:?} motion={:?}",
            nav.animation_probe(),
            nav.sidebar_motion.probe(),
        );
    }
}
