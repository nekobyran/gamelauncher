//! Sidebar layouts adapted from nekobyran's FlutterDesign, Apache-2.0 baseline
//! <https://github.com/nekobyran/flutter-design> revision
//! `9f282bf034600a51b8f2a01bbfef5c231a0c6e96`. Current behavior follows
//! `verification/nav-motion-rebased/lib/src/shared/widgets/app_sidebar_layout.dart`
//! and `app_sidebar_master_detail_layout.dart`.
//!
//! `view` composes these layers into the retained tree. Window-fill colors and
//! pointer-drag routing remain host inputs.

use std::time::Duration;

use ui_core::{
    AbsolutePosition, ColorRole, Command, CornerRadii, Layout, PhysicalShadow, View, Widget,
};
use ui_render::{Color, Rect, Scene};

use crate::layouts::{
    APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH, AppAdaptiveMasterDetailLayout as PaneLayout,
    AppVerticalSplitRatioHandle, GridRect, SplitHandleKey,
};
use crate::motion::{AppMotionController, AppMotionTokens, flutter_cubic};

pub const APP_SIDEBAR_PARALLAX_FACTOR: f64 = 0.5;
pub const APP_SIDEBAR_VIEWPORT_FRACTION: f64 = 0.26;
pub const APP_SIDEBAR_MIN_WIDTH: f64 = 220.0;
pub const APP_SIDEBAR_MAX_WIDTH: f64 = 384.0;

/// Flutter's Cubic transform stops when its x error is below 0.001.
/// TweenAnimationBuilder and AnimatedPositioned restart from their currently
/// painted value when a target changes.
#[derive(Clone, Debug)]
struct SidebarTween {
    shared: Option<AppMotionController>,
    value: f64,
    start: f64,
    target: f64,
    elapsed: Duration,
    forward_duration: Duration,
    reverse_duration: Duration,
    forward_curve: [f64; 4],
    reverse_curve: [f64; 4],
    reduce_motion: bool,
    animating: bool,
}

impl SidebarTween {
    fn new(
        initial: f64,
        forward_duration: Duration,
        reverse_duration: Duration,
        forward_curve: [f64; 4],
        reverse_curve: [f64; 4],
        reduce_motion: bool,
    ) -> Self {
        Self {
            shared: None,
            value: initial,
            start: initial,
            target: initial,
            elapsed: Duration::ZERO,
            forward_duration,
            reverse_duration,
            forward_curve,
            reverse_curve,
            reduce_motion,
            animating: false,
        }
    }

    fn progress(&self) -> f64 {
        self.value
    }
    fn is_animating(&self) -> bool {
        self.animating
    }

    fn set_reduce_motion(&mut self, reduced: bool) {
        if let Some(motion) = &mut self.shared {
            motion.set_reduce_motion(reduced);
        }
        self.reduce_motion = reduced;
        if reduced && self.animating {
            self.value = self.target;
            self.animating = false;
        }
    }

    fn animate_to(&mut self, target: f64) {
        if let Some(motion) = &mut self.shared {
            self.target = target;
            motion.animate_to(target);
            self.value = motion.progress().value;
            self.animating = motion.is_animating();
            return;
        }
        self.start = self.value;
        self.target = target;
        self.elapsed = Duration::ZERO;
        let duration = if target < self.start {
            self.reverse_duration
        } else {
            self.forward_duration
        };
        self.animating = !self.reduce_motion && self.start != target && !duration.is_zero();
        if !self.animating {
            self.value = target;
        }
    }

    fn advance(&mut self, elapsed: Duration) {
        if let Some(motion) = &mut self.shared {
            self.value = motion.advance(elapsed).value;
            self.animating = motion.is_animating();
            return;
        }
        if !self.animating {
            return;
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let reverse = self.target < self.start;
        let duration = if reverse {
            self.reverse_duration
        } else {
            self.forward_duration
        };
        if self.elapsed >= duration || duration.is_zero() {
            self.value = self.target;
            self.animating = false;
            return;
        }
        let t = self.elapsed.as_secs_f64() / duration.as_secs_f64();
        let [x1, y1, x2, y2] = if reverse {
            self.reverse_curve
        } else {
            self.forward_curve
        };
        let t = if [x1, y1, x2, y2] == [0.0, 0.0, 1.0, 1.0] {
            t
        } else {
            flutter_cubic(t, x1, y1, x2, y2)
        };
        self.value = self.start + (self.target - self.start) * t;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSidebarLayerKind {
    Header,
    Sidebar,
    Detail,
    Scrim,
    ResizeHandle,
}

/// Bounds are in parent coordinates. The host clips each layer to `clip` and
/// composites in the order returned by `layers()`.
#[derive(Clone, Debug)]
pub struct AppSidebarLayer {
    pub kind: AppSidebarLayerKind,
    pub view: View,
    pub bounds: GridRect,
    pub clip: GridRect,
    pub opacity: f64,
    pub interactive: bool,
    pub color_override: Option<Color>,
    /// Radius applies to the left corners only for wide detail and to the
    /// right corners only for the compact desktop overlay.
    pub outer_corner_radius: f64,
}

pub struct AppSidebarSurface;
impl AppSidebarSurface {
    pub fn paint(scene: &mut Scene, bounds: Rect, color: Color) {
        scene.fill_rect(bounds, 0.0, color);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppSidebarGeometry {
    pub header: GridRect,
    pub sidebar: GridRect,
    pub content: GridRect,
    pub body_clip: GridRect,
    pub progress: f64,
    pub sidebar_interactive: bool,
}

#[derive(Clone, Debug)]
pub struct AppSidebarLayout {
    expanded: bool,
    motion: AppMotionController,
    pub header_height: Option<f64>,
    pub sidebar_width: Option<f64>,
    pub content_color: Option<Color>,
    pub sidebar_color: Option<Color>,
}

impl AppSidebarLayout {
    pub const DESKTOP_HEADER_HEIGHT: f64 = 40.0;
    pub const MOBILE_HEADER_HEIGHT: f64 = 64.0;

    pub fn new(expanded: bool, reduce_motion: bool) -> Self {
        Self {
            expanded,
            motion: AppMotionController::new(
                AppMotionTokens::navigation_sidebar(),
                if expanded { 1.0 } else { 0.0 },
                reduce_motion,
            ),
            header_height: None,
            sidebar_width: None,
            content_color: None,
            sidebar_color: None,
        }
    }
    pub fn expanded(&self) -> bool {
        self.expanded
    }
    pub fn set_expanded(&mut self, expanded: bool) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.motion.animate_to(if expanded { 1.0 } else { 0.0 });
        }
    }
    pub fn set_reduce_motion(&mut self, value: bool) {
        self.motion.set_reduce_motion(value);
    }
    pub fn advance(&mut self, elapsed: Duration) {
        self.motion.advance(elapsed);
    }
    pub fn is_animating(&self) -> bool {
        self.motion.is_animating()
    }
    pub fn resolve_sidebar_width(width: f64, desktop: bool) -> f64 {
        if desktop {
            PaneLayout::default_master_width(width, true)
        } else {
            (width * APP_SIDEBAR_VIEWPORT_FRACTION)
                .clamp(APP_SIDEBAR_MIN_WIDTH, APP_SIDEBAR_MAX_WIDTH)
        }
    }
    /// `measured_header_height` can exceed the source's minimum header height.
    pub fn geometry(
        &self,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
        measured_header_height: Option<f64>,
    ) -> AppSidebarGeometry {
        let min_header = self.header_height.unwrap_or(if desktop {
            Self::DESKTOP_HEADER_HEIGHT
        } else {
            Self::MOBILE_HEADER_HEIGHT
        });
        let header_height = measured_header_height.unwrap_or(min_header).max(min_header);
        let sidebar_width = self.sidebar_width.unwrap_or_else(|| {
            Self::resolve_sidebar_width(if desktop { window_width } else { width }, desktop)
        });
        let progress = self.motion.progress().value;
        let body_height = (height - header_height).max(0.0);
        AppSidebarGeometry {
            header: GridRect::new(0.0, 0.0, width, header_height),
            sidebar: GridRect::new(
                -sidebar_width * APP_SIDEBAR_PARALLAX_FACTOR * (1.0 - progress),
                header_height,
                sidebar_width,
                body_height,
            ),
            content: GridRect::new(sidebar_width * progress, header_height, width, body_height),
            body_clip: GridRect::new(0.0, header_height, width, body_height),
            progress,
            sidebar_interactive: self.expanded && progress >= 0.98,
        }
    }
    pub fn layers(
        &self,
        header: View,
        sidebar: View,
        child: View,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
        measured_header_height: Option<f64>,
    ) -> Vec<AppSidebarLayer> {
        let geometry = self.geometry(window_width, width, height, desktop, measured_header_height);
        vec![
            layer(
                AppSidebarLayerKind::Header,
                surface("app-sidebar-stable-header", ColorRole::Surface, 0.0, header),
                geometry.header,
                geometry.header,
                true,
                self.content_color,
                0.0,
                1.0,
            ),
            layer(
                AppSidebarLayerKind::Sidebar,
                surface(
                    "app-left-sidebar-custom-paint",
                    ColorRole::SurfaceContainerLow,
                    0.0,
                    sidebar,
                ),
                geometry.sidebar,
                geometry.body_clip,
                geometry.sidebar_interactive,
                self.sidebar_color,
                0.0,
                1.0,
            ),
            layer(
                AppSidebarLayerKind::Detail,
                surface(
                    "app-sidebar-content-motion-layer",
                    ColorRole::Surface,
                    0.0,
                    child,
                ),
                geometry.content,
                geometry.body_clip,
                true,
                self.content_color,
                0.0,
                1.0,
            ),
        ]
    }

    /// Build the retained header, moving sidebar and full-width content.
    /// Supply the host window-fill color via `content_color` when applicable.
    pub fn view(
        &self,
        header: View,
        sidebar: View,
        child: View,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
        measured_header_height: Option<f64>,
    ) -> View {
        let mut layers = self.layers(
            header,
            sidebar,
            child,
            window_width,
            width,
            height,
            desktop,
            measured_header_height,
        );
        let geometry = self.geometry(window_width, width, height, desktop, measured_header_height);
        let header = place_layer(layers.remove(0), 0.0);
        let body = View::group(
            "app-sidebar-body-clip",
            layers
                .into_iter()
                .map(|layer| place_layer(layer, geometry.body_clip.top)),
        )
        .with_layout(positioned(geometry.body_clip))
        .with_clip_radii(CornerRadii::default());
        View::group("app-sidebar-layout", [header, body]).with_layout(Layout {
            width: Some(width as f32),
            height: Some(height as f32),
            ..Layout::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSidebarPresentation {
    Wide,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppSidebarMasterDetailGeometry {
    pub presentation: AppSidebarPresentation,
    pub sidebar: GridRect,
    pub detail: GridRect,
    pub clip: GridRect,
    pub sidebar_width: f64,
    pub min_width: f64,
    pub max_width: f64,
    pub default_width: f64,
    pub sidebar_progress: f64,
    pub sidebar_interactive: bool,
    pub scrim_opacity: f64,
    pub scrim_interactive: bool,
    pub resize_handle: Option<GridRect>,
    pub detail_left_radius: f64,
    pub overlay_right_radius: f64,
    pub overlay_elevation: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppSidebarMasterDetailEvent {
    CompactSidebarChanged(bool),
    SidebarWidthChanged(f64),
    SidebarResizeEnd,
}

#[derive(Clone, Debug)]
pub struct AppSidebarMasterDetailLayout {
    compact_sidebar_open: bool,
    wide_sidebar_expanded: bool,
    reduce_motion: bool,
    wide_motion: SidebarTween,
    compact_motion: SidebarTween,
    compact_opacity: SidebarTween,
    compact_elevation: SidebarTween,
    resize_handle: Option<AppVerticalSplitRatioHandle>,
    pub breakpoint: Option<f64>,
    pub sidebar_width: Option<f64>,
    pub sidebar_min_width: Option<f64>,
    pub sidebar_max_width: Option<f64>,
    pub resizable: bool,
    pub sidebar_color: Option<Color>,
    pub detail_color: Option<Color>,
    pub scrim_color: Option<Color>,
    pub animation_duration: Duration,
}

impl AppSidebarMasterDetailLayout {
    pub const MOBILE_WIDTH: f64 = 288.0;
    pub const COMPACT_FRACTION: f64 = 0.88;
    pub const SCRIM_OPACITY: f64 = 0.32;

    pub fn new(
        compact_sidebar_open: bool,
        wide_sidebar_expanded: bool,
        reduce_motion: bool,
    ) -> Self {
        let mut layout =
            Self::new_reference(compact_sidebar_open, wide_sidebar_expanded, reduce_motion);
        let spatial = AppMotionTokens::navigation_sidebar();
        layout.animation_duration = spatial.duration;
        let effects = AppMotionTokens::fade_for(crate::motion::AppMotionSpeed::Standard);
        for (tween, spec) in [
            (&mut layout.wide_motion, spatial),
            (&mut layout.compact_motion, spatial),
            (&mut layout.compact_opacity, effects),
            (&mut layout.compact_elevation, effects),
        ] {
            tween.shared = Some(AppMotionController::new(spec, tween.value, reduce_motion));
        }
        layout
    }

    /// Flutter reference timings for comparison with the original layout.
    pub fn new_reference(
        compact_sidebar_open: bool,
        wide_sidebar_expanded: bool,
        reduce_motion: bool,
    ) -> Self {
        let out = [0.215, 0.61, 0.355, 1.0];
        let input = [0.55, 0.055, 0.675, 0.19];
        let linear = [0.0, 0.0, 1.0, 1.0];
        let material = [0.4, 0.0, 0.2, 1.0];
        let compact = if compact_sidebar_open { 1.0 } else { 0.0 };
        Self {
            compact_sidebar_open,
            wide_sidebar_expanded,
            reduce_motion,
            wide_motion: SidebarTween::new(
                if wide_sidebar_expanded { 1.0 } else { 0.0 },
                Duration::from_millis(192),
                Duration::from_millis(160),
                out,
                input,
                reduce_motion,
            ),
            compact_motion: SidebarTween::new(
                compact,
                Duration::from_millis(180),
                Duration::from_millis(180),
                out,
                out,
                reduce_motion,
            ),
            compact_opacity: SidebarTween::new(
                compact,
                Duration::from_millis(180),
                Duration::from_millis(180),
                linear,
                linear,
                reduce_motion,
            ),
            compact_elevation: SidebarTween::new(
                compact,
                Duration::from_millis(200),
                Duration::from_millis(200),
                material,
                material,
                reduce_motion,
            ),
            resize_handle: None,
            breakpoint: None,
            sidebar_width: None,
            sidebar_min_width: None,
            sidebar_max_width: None,
            resizable: false,
            sidebar_color: None,
            detail_color: None,
            scrim_color: None,
            animation_duration: Duration::from_millis(180),
        }
    }
    pub fn compact_sidebar_open(&self) -> bool {
        self.compact_sidebar_open
    }
    pub fn wide_sidebar_expanded(&self) -> bool {
        self.wide_sidebar_expanded
    }
    pub fn set_compact_sidebar_open(&mut self, open: bool) {
        if self.compact_sidebar_open == open {
            return;
        }
        self.compact_sidebar_open = open;
        self.compact_motion.forward_duration = self.animation_duration;
        self.compact_motion.reverse_duration = self.animation_duration;
        self.compact_opacity.forward_duration = self.animation_duration;
        self.compact_opacity.reverse_duration = self.animation_duration;
        self.compact_motion.animate_to(if open { 1.0 } else { 0.0 });
        self.compact_opacity
            .animate_to(if open { 1.0 } else { 0.0 });
        self.compact_elevation
            .animate_to(if open { 1.0 } else { 0.0 });
    }
    pub fn set_wide_sidebar_expanded(&mut self, expanded: bool) {
        if self.wide_sidebar_expanded == expanded {
            return;
        }
        self.wide_sidebar_expanded = expanded;
        self.wide_motion
            .animate_to(if expanded { 1.0 } else { 0.0 });
    }
    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
        self.wide_motion.set_reduce_motion(reduce_motion);
        self.compact_motion.set_reduce_motion(reduce_motion);
        self.compact_opacity.set_reduce_motion(reduce_motion);
        self.compact_elevation.set_reduce_motion(reduce_motion);
    }
    pub fn is_animating(&self) -> bool {
        self.wide_motion.is_animating()
            || self.compact_motion.is_animating()
            || self.compact_opacity.is_animating()
            || self.compact_elevation.is_animating()
            || self
                .resize_handle
                .as_ref()
                .is_some_and(|handle| handle.overscroll() != 0.0)
    }
    pub fn advance(&mut self, elapsed: Duration) {
        self.wide_motion.advance(elapsed);
        self.compact_motion.advance(elapsed);
        self.compact_opacity.advance(elapsed);
        self.compact_elevation.advance(elapsed);
        if let Some(handle) = &mut self.resize_handle {
            handle.advance(elapsed);
        }
    }
    pub fn geometry(
        &self,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> AppSidebarMasterDetailGeometry {
        let default_width = if desktop {
            AppSidebarLayout::resolve_sidebar_width(window_width, true)
        } else {
            Self::MOBILE_WIDTH
        };
        let resolved_width = self.sidebar_width.unwrap_or(default_width);
        let presentation = if width
            >= self
                .breakpoint
                .unwrap_or_else(|| PaneLayout::breakpoint(desktop))
        {
            AppSidebarPresentation::Wide
        } else {
            AppSidebarPresentation::Compact
        };
        let clip = GridRect::new(0.0, 0.0, width, height);
        match presentation {
            AppSidebarPresentation::Wide => {
                let requested_min = self.sidebar_min_width.unwrap_or(if self.resizable {
                    width / 7.0
                } else if desktop {
                    196.0
                } else {
                    216.0
                });
                let max_width = self
                    .sidebar_max_width
                    .unwrap_or(if self.resizable {
                        width * 6.0 / 7.0
                    } else {
                        PaneLayout::MASTER_MAX_WIDTH
                            .min(requested_min.max(width - PaneLayout::DETAIL_MIN_WIDTH))
                    })
                    .clamp(0.0, width);
                let min_width = requested_min.clamp(0.0, max_width);
                let sidebar_width = resolved_width.clamp(min_width, max_width);
                let progress = self.wide_motion.progress();
                let detail_left = (sidebar_width * progress).min(width);
                let resize = self.resizable
                    && max_width > min_width
                    && self.wide_sidebar_expanded
                    && progress >= 0.98;
                AppSidebarMasterDetailGeometry {
                    presentation,
                    sidebar: GridRect::new(
                        -sidebar_width * APP_SIDEBAR_PARALLAX_FACTOR * (1.0 - progress),
                        0.0,
                        sidebar_width,
                        height,
                    ),
                    detail: GridRect::new(detail_left, 0.0, width - detail_left, height),
                    clip,
                    sidebar_width,
                    min_width,
                    max_width,
                    default_width,
                    sidebar_progress: progress,
                    sidebar_interactive: self.wide_sidebar_expanded && progress >= 0.98,
                    scrim_opacity: 0.0,
                    scrim_interactive: false,
                    resize_handle: resize.then(|| {
                        GridRect::new(
                            detail_left - APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH / 2.0,
                            0.0,
                            APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH,
                            height,
                        )
                    }),
                    detail_left_radius: if desktop {
                        PaneLayout::DESKTOP_RADIUS
                    } else {
                        PaneLayout::MOBILE_RADIUS
                    },
                    overlay_right_radius: 0.0,
                    overlay_elevation: 0.0,
                }
            }
            AppSidebarPresentation::Compact => {
                let max_width = width * Self::COMPACT_FRACTION;
                let min_width = max_width.min(if desktop { 196.0 } else { 216.0 });
                let sidebar_width = resolved_width.clamp(min_width, max_width);
                let progress = self.compact_motion.progress();
                AppSidebarMasterDetailGeometry {
                    presentation,
                    sidebar: GridRect::new(
                        -sidebar_width * (1.0 - progress),
                        0.0,
                        sidebar_width,
                        height,
                    ),
                    detail: clip,
                    clip,
                    sidebar_width,
                    min_width,
                    max_width,
                    default_width,
                    sidebar_progress: progress,
                    sidebar_interactive: self.compact_sidebar_open && progress > 0.0,
                    // Explicit colors already carry their own alpha; the
                    // default source color is ColorScheme.scrim at 0.32.
                    scrim_opacity: self.compact_opacity.progress()
                        * if self.scrim_color.is_some() {
                            1.0
                        } else {
                            Self::SCRIM_OPACITY
                        },
                    scrim_interactive: self.compact_sidebar_open,
                    resize_handle: None,
                    detail_left_radius: 0.0,
                    overlay_right_radius: if desktop {
                        PaneLayout::DESKTOP_RADIUS
                    } else {
                        0.0
                    },
                    overlay_elevation: 8.0 * self.compact_elevation.progress(),
                }
            }
        }
    }
    pub fn layers(
        &self,
        sidebar: View,
        detail: View,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> Vec<AppSidebarLayer> {
        let geometry = self.geometry(window_width, width, height, desktop);
        let mut layers = Vec::new();
        match geometry.presentation {
            AppSidebarPresentation::Wide => {
                layers.push(layer(
                    AppSidebarLayerKind::Sidebar,
                    surface(
                        "app-sidebar-master-detail-wide-sidebar",
                        ColorRole::SurfaceContainerLow,
                        0.0,
                        sidebar,
                    ),
                    geometry.sidebar,
                    geometry.clip,
                    geometry.sidebar_interactive,
                    self.sidebar_color,
                    0.0,
                    1.0,
                ));
                layers.push(layer(
                    AppSidebarLayerKind::Detail,
                    surface(
                        "app-sidebar-master-detail-wide-detail",
                        ColorRole::Surface,
                        0.0,
                        detail,
                    ),
                    geometry.detail,
                    geometry.clip,
                    true,
                    self.detail_color,
                    geometry.detail_left_radius,
                    1.0,
                ));
                if let Some(bounds) = geometry.resize_handle {
                    let value = (geometry.sidebar_width / width) as f32;
                    let view = View::new(
                        "app-sidebar-master-detail-resize",
                        Widget::Slider {
                            label: "调整主列表与详情比例".into(),
                            value,
                            min: (geometry.min_width / width) as f32,
                            max: (geometry.max_width / width) as f32,
                            step: (AppVerticalSplitRatioHandle::STEP / width) as f32,
                        },
                    )
                    .with_semantic_value(AppVerticalSplitRatioHandle::format_percentage(
                        geometry.sidebar_width / width,
                    ))
                    .with_split_handle(self.resize_overscroll() as f32);
                    layers.push(layer(
                        AppSidebarLayerKind::ResizeHandle,
                        view,
                        bounds,
                        geometry.clip,
                        true,
                        None,
                        0.0,
                        1.0,
                    ));
                }
            }
            AppSidebarPresentation::Compact => {
                layers.push(layer(
                    AppSidebarLayerKind::Detail,
                    surface(
                        "app-sidebar-master-detail-compact-detail",
                        ColorRole::Surface,
                        0.0,
                        detail,
                    ),
                    geometry.detail,
                    geometry.clip,
                    true,
                    self.detail_color,
                    0.0,
                    1.0,
                ));
                let scrim = View::new(
                    "app-sidebar-master-detail-scrim",
                    Widget::HitTarget {
                        label: "关闭侧栏".into(),
                    },
                );
                layers.push(layer(
                    AppSidebarLayerKind::Scrim,
                    scrim,
                    geometry.clip,
                    geometry.clip,
                    geometry.scrim_interactive,
                    self.scrim_color,
                    0.0,
                    geometry.scrim_opacity,
                ));
                layers.push(layer(
                    AppSidebarLayerKind::Sidebar,
                    surface(
                        "app-sidebar-master-detail-overlay",
                        ColorRole::SurfaceContainerLow,
                        0.0,
                        sidebar,
                    ),
                    geometry.sidebar,
                    geometry.clip,
                    geometry.sidebar_interactive,
                    self.sidebar_color,
                    geometry.overlay_right_radius,
                    1.0,
                ));
            }
        }
        layers
    }

    /// Return a real composited tree. Rebuild it after controlled state or
    /// animation changes, and forward its commands to `handle_command`.
    pub fn view(
        &self,
        sidebar: View,
        detail: View,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> View {
        let geometry = self.geometry(window_width, width, height, desktop);
        let children = self
            .layers(sidebar, detail, window_width, width, height, desktop)
            .into_iter()
            .map(|mut layer| {
                if layer.kind == AppSidebarLayerKind::Sidebar && !layer.interactive {
                    layer.view = layer.view.with_semantics_excluded();
                }
                if layer.kind == AppSidebarLayerKind::Scrim {
                    let mut target = layer.view.with_layout(Layout {
                        width: Some(width as f32),
                        height: Some(height as f32),
                        ..Layout::default()
                    });
                    if !geometry.scrim_interactive {
                        target = target.with_semantics_excluded();
                    }
                    let mut tint = View::new(
                        "app-sidebar-master-detail-scrim-surface",
                        Widget::Surface {
                            color: ColorRole::Scrim,
                            radius: 0.0,
                        },
                    )
                    .with_children([target])
                    .with_opacity(
                        ((self.compact_opacity.progress() * 255.0).round() / 255.0) as f32,
                    );
                    if let Some(color) = self.scrim_color {
                        tint = tint.with_surface_color(color.to_rgba8());
                    } else {
                        tint = tint.with_surface_alpha(0.32);
                    }
                    layer.view = tint;
                    layer.color_override = None;
                }
                let radius = layer.outer_corner_radius as f32;
                let radii = match (geometry.presentation, layer.kind) {
                    (AppSidebarPresentation::Wide, AppSidebarLayerKind::Detail) => {
                        Some(CornerRadii {
                            top_left: radius,
                            bottom_left: radius,
                            ..CornerRadii::default()
                        })
                    }
                    (AppSidebarPresentation::Compact, AppSidebarLayerKind::Sidebar)
                        if radius > 0.0 =>
                    {
                        Some(CornerRadii {
                            top_right: radius,
                            bottom_right: radius,
                            ..CornerRadii::default()
                        })
                    }
                    _ => None,
                };
                let mut view = place_layer(layer, 0.0);
                if let Some(radii) = radii {
                    view = view.with_clip_radii(radii);
                }
                if matches!(&view.widget, Widget::Surface { .. })
                    && ((geometry.presentation == AppSidebarPresentation::Compact
                        && view.key == "app-sidebar-master-detail-overlay")
                        || (geometry.presentation == AppSidebarPresentation::Wide
                            && view.key == "app-sidebar-master-detail-wide-detail"))
                {
                    view = view.with_physical_shadow(PhysicalShadow {
                        elevation: geometry.overlay_elevation as f32,
                        color: ColorRole::Shadow,
                        alpha: 1.0,
                        transparent_occluder: false,
                    });
                }
                view
            });
        View::group("app-sidebar-master-detail", children)
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(height as f32),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }
    /// Paint the compact backdrop using the supplied ColorScheme scrim. The
    /// optional explicit color retains its own alpha, just as in Flutter.
    pub fn paint_scrim(&self, scene: &mut Scene, bounds: Rect, scheme_scrim: Color) {
        let color = self
            .scrim_color
            .unwrap_or_else(|| scheme_scrim.with_alpha(0.32));
        scene.push_opacity(self.compact_opacity.progress() as f32);
        scene.fill_rect(bounds, 0.0, color);
        scene.pop_opacity();
    }
    pub fn handle_command(
        &self,
        command: &Command,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> Vec<AppSidebarMasterDetailEvent> {
        let geometry = self.geometry(window_width, width, height, desktop);
        match command {
            Command::Click { key }
                if key == "app-sidebar-master-detail-scrim" && geometry.scrim_interactive =>
            {
                vec![AppSidebarMasterDetailEvent::CompactSidebarChanged(false)]
            }
            Command::ChangeNumber { key, value }
                if key == "app-sidebar-master-detail-resize"
                    && geometry.resize_handle.is_some() =>
            {
                vec![
                    AppSidebarMasterDetailEvent::SidebarWidthChanged(
                        (f64::from(*value) * width).clamp(geometry.min_width, geometry.max_width),
                    ),
                    AppSidebarMasterDetailEvent::SidebarResizeEnd,
                ]
            }
            _ => Vec::new(),
        }
    }
    fn make_handle(
        &self,
        geometry: AppSidebarMasterDetailGeometry,
        width: f64,
    ) -> AppVerticalSplitRatioHandle {
        let mut handle = AppVerticalSplitRatioHandle::new(geometry.sidebar_width / width, width);
        handle.min_ratio = geometry.min_width / width;
        handle.max_ratio = geometry.max_width / width;
        handle.reset_ratio = geometry
            .default_width
            .clamp(geometry.min_width, geometry.max_width)
            / width;
        handle
    }
    pub fn begin_resize(
        &mut self,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> bool {
        let geometry = self.geometry(window_width, width, height, desktop);
        if geometry.resize_handle.is_none() {
            return false;
        }
        let mut handle = self.make_handle(geometry, width);
        handle.start_drag();
        self.resize_handle = Some(handle);
        true
    }
    pub fn resize_by(&mut self, delta_x: f64) -> Option<AppSidebarMasterDetailEvent> {
        let handle = self.resize_handle.as_mut()?;
        let width = handle.available_extent;
        Some(AppSidebarMasterDetailEvent::SidebarWidthChanged(
            handle.drag_by(delta_x) * width,
        ))
    }
    pub fn end_resize(&mut self) -> Option<AppSidebarMasterDetailEvent> {
        self.resize_handle.as_mut().and_then(|handle| {
            handle
                .end_drag(self.reduce_motion)
                .then_some(AppSidebarMasterDetailEvent::SidebarResizeEnd)
        })
    }
    pub fn resize_overscroll(&self) -> f64 {
        self.resize_handle
            .as_ref()
            .map_or(0.0, AppVerticalSplitRatioHandle::overscroll)
    }
    pub fn resize_key(
        &self,
        key: SplitHandleKey,
        shift: bool,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> Vec<AppSidebarMasterDetailEvent> {
        let geometry = self.geometry(window_width, width, height, desktop);
        if geometry.resize_handle.is_none() {
            return Vec::new();
        }
        let mut handle = self.make_handle(geometry, width);
        vec![
            AppSidebarMasterDetailEvent::SidebarWidthChanged(handle.key(key, shift) * width),
            AppSidebarMasterDetailEvent::SidebarResizeEnd,
        ]
    }
    pub fn reset_width(
        &self,
        window_width: f64,
        width: f64,
        height: f64,
        desktop: bool,
    ) -> Vec<AppSidebarMasterDetailEvent> {
        let geometry = self.geometry(window_width, width, height, desktop);
        if geometry.resize_handle.is_none() {
            return Vec::new();
        }
        let mut handle = self.make_handle(geometry, width);
        vec![
            AppSidebarMasterDetailEvent::SidebarWidthChanged(handle.reset() * width),
            AppSidebarMasterDetailEvent::SidebarResizeEnd,
        ]
    }
}

fn surface(key: &str, color: ColorRole, radius: f32, mut child: View) -> View {
    // The source Material/ColoredBox receives tight pane constraints.
    child.layout.width = None;
    child.layout.height = None;
    child.layout.grow = 1.0;
    View::new(key, Widget::Surface { color, radius })
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([child])
}

fn positioned(bounds: GridRect) -> Layout {
    Layout {
        width: Some(bounds.width as f32),
        height: Some(bounds.height as f32),
        absolute: Some(AbsolutePosition {
            left: bounds.left as f32,
            top: bounds.top as f32,
        }),
        ..Layout::default()
    }
}

fn place_layer(layer: AppSidebarLayer, origin_y: f64) -> View {
    let mut bounds = layer.bounds;
    let x = bounds.left as f32;
    bounds.left = 0.0;
    bounds.top -= origin_y;
    let interactive = layer.interactive;
    let mut view = layer
        .view
        .with_layout(positioned(bounds))
        .with_translation(x, 0.0);
    if !interactive {
        view = view.with_input_excluded().with_semantics_excluded();
    }
    if let Some(color) = layer.color_override {
        view = view.with_surface_color(color.to_rgba8());
    }
    view
}
fn layer(
    kind: AppSidebarLayerKind,
    view: View,
    bounds: GridRect,
    clip: GridRect,
    interactive: bool,
    color_override: Option<Color>,
    outer_corner_radius: f64,
    opacity: f64,
) -> AppSidebarLayer {
    AppSidebarLayer {
        kind,
        view,
        bounds,
        clip,
        opacity,
        interactive,
        color_override,
        outer_corner_radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrained_sidebar_keeps_a_valid_range_and_excludes_closing_content() {
        let mut layout = AppSidebarMasterDetailLayout::new(false, true, false);
        layout.breakpoint = Some(180.0);
        let tiny = layout.geometry(1200.0, 180.0, 400.0, true);
        assert_eq!((tiny.min_width, tiny.max_width), (180.0, 180.0));
        assert_eq!(tiny.detail.width, 0.0);
        layout.resizable = true;
        layout.sidebar_min_width = Some(300.0);
        layout.sidebar_max_width = Some(160.0);
        let fixed = layout.geometry(1200.0, 400.0, 400.0, true);
        assert_eq!(fixed.sidebar_width, 160.0);
        assert!(fixed.resize_handle.is_none());
        assert!(!layout.begin_resize(1200.0, 400.0, 400.0, true));
        layout.sidebar_min_width = Some(100.0);
        layout.sidebar_max_width = Some(400.0);
        layout.sidebar_width = Some(400.0);
        layout.set_wide_sidebar_expanded(false);
        layout.set_reduce_motion(true);
        layout.set_reduce_motion(false);
        layout.set_wide_sidebar_expanded(true);
        layout.advance(Duration::from_millis(270));
        let peak = layout.geometry(1200.0, 400.0, 400.0, true);
        assert!(peak.sidebar_progress > 1.0);
        assert_eq!(peak.detail.width, 0.0);
        assert_eq!(peak.resize_handle.unwrap().left + 12.0, peak.detail.left);

        let mut simple = AppSidebarLayout::new(true, false);
        simple.set_expanded(false);
        let view = simple.view(
            View::group("header", []),
            View::group("sidebar", []),
            View::group("body", []),
            1000.0,
            1000.0,
            600.0,
            true,
            None,
        );
        let pane = &view.children[1].children[0];
        assert!(pane.input_excluded && pane.semantics_excluded);
    }

    #[test]
    fn sidebar_reversal_keeps_velocity_and_bounds_effects() {
        let mut layout = AppSidebarMasterDetailLayout::new(false, false, false);
        layout.set_compact_sidebar_open(true);
        layout.set_wide_sidebar_expanded(true);
        layout.advance(Duration::from_millis(70));
        let compact = layout.geometry(180., 180., 600., false);
        assert_eq!(compact.sidebar_width, 180. * 0.88);
        let wide = layout.geometry(1200., 1200., 600., true);
        layout.set_compact_sidebar_open(false);
        layout.set_wide_sidebar_expanded(false);
        layout.advance(Duration::from_millis(4));
        let closing = layout.geometry(180., 180., 600., false);
        assert!(closing.sidebar_progress > compact.sidebar_progress);
        assert!(layout.geometry(1200., 1200., 600., true).sidebar_progress > wide.sidebar_progress);
        assert!(!closing.sidebar_interactive);
        let view = layout.view(
            View::group("pane", []),
            View::group("detail", []),
            180.,
            180.,
            600.,
            false,
        );
        let overlay = view
            .children
            .iter()
            .find(|child| child.key == "app-sidebar-master-detail-overlay")
            .unwrap();
        assert!(overlay.input_excluded && overlay.semantics_excluded);
        assert!((0.0..=8.0).contains(&closing.overlay_elevation));
        layout.set_reduce_motion(true);
        assert!(!layout.is_animating());
        assert_eq!(
            layout.geometry(180., 180., 600., false).sidebar_progress,
            0.
        );
    }

    #[test]
    fn controlled_overlay_and_resize_transactions() {
        let mut layout = AppSidebarMasterDetailLayout::new(false, true, true);
        let compact = layout.geometry(500.0, 500.0, 700.0, true);
        assert_eq!(compact.presentation, AppSidebarPresentation::Compact);
        assert_eq!(compact.sidebar_width, 196.0);
        layout.set_compact_sidebar_open(true);
        let event = layout.handle_command(
            &Command::Click {
                key: "app-sidebar-master-detail-scrim".into(),
            },
            500.0,
            500.0,
            700.0,
            true,
        );
        assert_eq!(
            event,
            vec![AppSidebarMasterDetailEvent::CompactSidebarChanged(false)]
        );
        assert!(layout.compact_sidebar_open());
        layout.set_compact_sidebar_open(false);
        layout.resizable = true;
        assert!(layout.begin_resize(1000.0, 1000.0, 700.0, true));
        assert_eq!(
            layout.resize_by(32.0),
            Some(AppSidebarMasterDetailEvent::SidebarWidthChanged(228.0))
        );
        assert_eq!(
            layout.end_resize(),
            Some(AppSidebarMasterDetailEvent::SidebarResizeEnd)
        );
        let parallax =
            AppSidebarLayout::new(true, true).geometry(1000.0, 1000.0, 700.0, true, None);
        assert_eq!(parallax.header.height, 40.0);
        assert_eq!(parallax.content.left, 196.0);
        let closed = AppSidebarLayout::new(false, true).geometry(1000.0, 1000.0, 700.0, true, None);
        assert_eq!(closed.sidebar.left, -98.0);
        assert!(!closed.sidebar_interactive);
        assert_eq!(AppSidebarLayout::resolve_sidebar_width(800.0, false), 220.0);
    }
}
