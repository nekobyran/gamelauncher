//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_seamless_card.dart`.
use super::geometry::ViewportInsets;
use crate::motion::{AppMotionController, AppMotionSpeed, AppMotionTokens};
use std::time::Duration;
use ui_render::{BezPath, Color, Path, Point, Rect, Scene, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppSeamlessCardPresentation {
    #[default]
    Modal,
    Card,
}

/// Per-corner elliptical radii in top-left, top-right, bottom-right, bottom-left order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeamlessBorderRadii {
    pub top_left: Size,
    pub top_right: Size,
    pub bottom_right: Size,
    pub bottom_left: Size,
}

impl SeamlessBorderRadii {
    pub fn circular(radius: f64) -> Self {
        let r = Size::new(radius, radius);
        Self {
            top_left: r,
            top_right: r,
            bottom_right: r,
            bottom_left: r,
        }
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        let mix = |a: Size, b: Size| {
            Size::new(
                (a.width + (b.width - a.width) * t).max(0.0),
                (a.height + (b.height - a.height) * t).max(0.0),
            )
        };
        Self {
            top_left: mix(self.top_left, other.top_left),
            top_right: mix(self.top_right, other.top_right),
            bottom_right: mix(self.bottom_right, other.bottom_right),
            bottom_left: mix(self.bottom_left, other.bottom_left),
        }
    }

    pub fn path(self, rect: Rect) -> BezPath {
        let mut tl = self.top_left;
        let mut tr = self.top_right;
        let mut br = self.bottom_right;
        let mut bl = self.bottom_left;
        for corner in [&mut tl, &mut tr, &mut br, &mut bl] {
            corner.width = corner.width.max(0.0);
            corner.height = corner.height.max(0.0);
        }
        let ratios = [
            (rect.width(), tl.width + tr.width),
            (rect.width(), bl.width + br.width),
            (rect.height(), tl.height + bl.height),
            (rect.height(), tr.height + br.height),
        ];
        let factor = ratios.iter().fold(1.0_f64, |v, &(available, needed)| {
            if needed > 0.0 {
                v.min((available / needed).max(0.0))
            } else {
                v
            }
        });
        for corner in [&mut tl, &mut tr, &mut br, &mut bl] {
            corner.width *= factor;
            corner.height *= factor;
        }
        const K: f64 = 0.552_284_749_830_793_6;
        let mut p = BezPath::new();
        p.move_to((rect.x0 + tl.width, rect.y0));
        p.line_to((rect.x1 - tr.width, rect.y0));
        p.curve_to(
            (rect.x1 - tr.width + K * tr.width, rect.y0),
            (rect.x1, rect.y0 + tr.height - K * tr.height),
            (rect.x1, rect.y0 + tr.height),
        );
        p.line_to((rect.x1, rect.y1 - br.height));
        p.curve_to(
            (rect.x1, rect.y1 - br.height + K * br.height),
            (rect.x1 - br.width + K * br.width, rect.y1),
            (rect.x1 - br.width, rect.y1),
        );
        p.line_to((rect.x0 + bl.width, rect.y1));
        p.curve_to(
            (rect.x0 + bl.width - K * bl.width, rect.y1),
            (rect.x0, rect.y1 - bl.height + K * bl.height),
            (rect.x0, rect.y1 - bl.height),
        );
        p.line_to((rect.x0, rect.y0 + tl.height));
        p.curve_to(
            (rect.x0, rect.y0 + tl.height - K * tl.height),
            (rect.x0 + tl.width - K * tl.width, rect.y0),
            (rect.x0 + tl.width, rect.y0),
        );
        p.close_path();
        p
    }

    fn clip_path(self, rect: Rect) -> Path {
        let corner = self.top_left;
        if corner.width == corner.height
            && self.top_right == corner
            && self.bottom_right == corner
            && self.bottom_left == corner
        {
            Path::rounded_rect(rect, corner.width)
        } else {
            self.path(rect).into()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SeamlessColors {
    pub surface_container_high: Color,
    pub scrim: Color,
    pub shadow: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeamlessEvent {
    Opened,
    Closed,
}

#[derive(Clone, Copy, Debug)]
pub struct SeamlessSnapshot {
    pub rect: Rect,
    pub radius: SeamlessBorderRadii,
    pub source_opacity: f64,
    pub detail_opacity: f64,
    pub detail_offset_y: f64,
    pub source_interactive: bool,
    pub detail_interactive: bool,
    pub scrim_opacity: f64,
    pub backdrop_blur_sigma: f64,
    pub elevation: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropStatus {
    NotNeeded,
    Applied,
    Unsupported,
}

const OPEN_SECONDS: f64 =
    crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION.as_millis() as f64 / 1000.0;
const CLOSE_SECONDS: f64 = OPEN_SECONDS;
const ELEVATION_SECONDS: f64 = 0.2;
const MAX_ELEVATION: f64 = 8.0;

#[derive(Clone, Debug, Default)]
struct MaterialElevation {
    from: f64,
    target: f64,
    elapsed: f64,
}

impl MaterialElevation {
    fn new(from: f64, target: f64) -> Self {
        Self {
            from,
            target,
            elapsed: 0.0,
        }
    }

    fn current(&self) -> f64 {
        let t = fast_out_slow_in(self.elapsed / ELEVATION_SECONDS);
        self.from + (self.target - self.from) * t
    }

    fn advance(&mut self, seconds: f64, target: f64) {
        self.elapsed = (self.elapsed + seconds).min(ELEVATION_SECONDS);
        if self.target != target {
            *self = Self::new(self.current(), target);
        }
    }

    fn is_animating(&self) -> bool {
        self.from != self.target && self.elapsed < ELEVATION_SECONDS
    }
}

// Material retargets AnimatedPhysicalModel from the value on the current
// frame. Flutter's Cubic stops at its own 0.001 error bound on the time axis.
// https://github.com/flutter/flutter/blob/737ba8f885dc774b53b442759999a312c9461e4e/packages/flutter/lib/src/animation/curves.dart#L396-L423
fn fast_out_slow_in(t: f64) -> f64 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let (mut start, mut end) = (0.0, 1.0);
    loop {
        let m = (start + end) / 2.0;
        let one_minus_m = 1.0 - m;
        let x =
            3.0 * 0.4 * one_minus_m * one_minus_m * m + 3.0 * 0.2 * one_minus_m * m * m + m * m * m;
        if (t - x).abs() < 0.001 {
            return 3.0 * one_minus_m * m * m + m * m * m;
        }
        if x < t {
            start = m;
        } else {
            end = m;
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppSeamlessCard {
    pub presentation: AppSeamlessCardPresentation,
    pub source_radius: SeamlessBorderRadii,
    pub target_radius: SeamlessBorderRadii,
    pub max_width: f64,
    pub max_height: f64,
    pub target_override: Option<Rect>,
    pub semantic_label: Option<String>,
    source: Rect,
    viewport: Rect,
    insets: ViewportInsets,
    /// Retain the former fixed timeline only for reference captures.
    pub reference_motion: bool,
    spatial: AppMotionController,
    fade: AppMotionController,
    controller: f64,
    transition_elapsed: f64,
    closing_from: f64,
    elevation: MaterialElevation,
    reduced_motion: bool,
    close_pending: bool,
    surface_open: bool,
    dismissing: bool,
}

impl Default for AppSeamlessCard {
    fn default() -> Self {
        Self {
            presentation: AppSeamlessCardPresentation::Modal,
            source_radius: SeamlessBorderRadii::circular(24.0),
            target_radius: SeamlessBorderRadii::circular(30.0),
            max_width: 680.0,
            max_height: 640.0,
            target_override: None,
            semantic_label: None,
            source: Rect::ZERO,
            viewport: Rect::ZERO,
            insets: ViewportInsets::default(),
            reference_motion: false,
            spatial: AppMotionController::new(
                AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
                0.0,
                false,
            ),
            fade: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Fast),
                0.0,
                false,
            ),
            controller: 0.0,
            transition_elapsed: 0.0,
            closing_from: 0.0,
            elevation: MaterialElevation::default(),
            reduced_motion: false,
            close_pending: false,
            surface_open: false,
            dismissing: false,
        }
    }
}

impl AppSeamlessCard {
    /// Capture the real source rectangle and insert the surface in the host overlay.
    pub fn open(
        &mut self,
        source: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        reduced_motion: bool,
    ) -> bool {
        if self.surface_open || source.width() <= 0.0 || source.height() <= 0.0 {
            return false;
        }
        self.source = source;
        self.viewport = viewport;
        self.insets = insets;
        self.surface_open = true;
        self.dismissing = false;
        self.close_pending = false;
        self.reduced_motion = reduced_motion;
        self.transition_elapsed = 0.0;
        self.controller = if reduced_motion { 1.0 } else { 0.0 };
        if !self.reference_motion {
            for channel in [&mut self.spatial, &mut self.fade] {
                channel.set_reduce_motion(reduced_motion);
                channel.jump_to(0.0);
                channel.animate_to(1.0);
            }
            return true;
        }
        // The modal page is first built fully raised before its controller starts.
        // The non-modal overlay is mounted at the start of its local controller.
        let from = if reduced_motion || self.presentation == AppSeamlessCardPresentation::Modal {
            MAX_ELEVATION
        } else {
            0.0
        };
        self.elevation = MaterialElevation::new(from, self.target_elevation());
        true
    }

    pub fn dismiss(&mut self, reduced_motion: bool) -> Option<SeamlessEvent> {
        if !self.surface_open || self.dismissing {
            return None;
        }
        self.dismissing = true;
        if !self.reference_motion {
            for channel in [&mut self.spatial, &mut self.fade] {
                channel.set_reduce_motion(reduced_motion);
                channel.animate_to(0.0);
            }
        }
        self.closing_from = self.controller;
        self.transition_elapsed = 0.0;
        if reduced_motion || (!self.reference_motion && !self.is_animating()) {
            self.controller = 0.0;
            self.surface_open = false;
            Some(SeamlessEvent::Closed)
        } else {
            None
        }
    }

    pub fn barrier_tap(&mut self, reduced_motion: bool) -> Option<SeamlessEvent> {
        if self.presentation == AppSeamlessCardPresentation::Modal {
            self.dismiss(reduced_motion)
        } else {
            None
        }
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) -> Option<SeamlessEvent> {
        if !self.surface_open {
            return None;
        }
        if self.close_pending {
            self.close_pending = false;
            self.surface_open = false;
            return Some(SeamlessEvent::Closed);
        }
        if !self.reference_motion {
            let moving = self.is_animating();
            self.reduced_motion = reduced_motion;
            let elapsed = Duration::from_secs_f64(seconds.max(0.0));
            for channel in [&mut self.spatial, &mut self.fade] {
                channel.set_reduce_motion(reduced_motion);
                channel.advance(elapsed);
            }
            self.controller = self.fade.progress().value.clamp(0.0, 1.0);
            if self.is_animating() {
                return None;
            }
            if self.dismissing {
                self.surface_open = false;
                return Some(SeamlessEvent::Closed);
            }
            return moving.then_some(SeamlessEvent::Opened);
        }
        let previous = self.controller;
        self.reduced_motion = reduced_motion;
        let seconds = seconds.max(0.0);
        if reduced_motion {
            self.controller = if self.dismissing { 0.0 } else { 1.0 };
            let target = self.target_elevation();
            self.elevation = MaterialElevation::new(target, target);
        } else if self.dismissing {
            self.transition_elapsed += seconds;
            self.controller =
                (self.closing_from - self.transition_elapsed / CLOSE_SECONDS).max(0.0);
            self.elevation.advance(seconds, self.target_elevation());
        } else {
            self.transition_elapsed = (self.transition_elapsed + seconds).min(OPEN_SECONDS);
            self.controller = self.transition_elapsed / OPEN_SECONDS;
            self.elevation.advance(seconds, self.target_elevation());
        }
        if self.dismissing && self.controller == 0.0 {
            if reduced_motion {
                self.surface_open = false;
                return Some(SeamlessEvent::Closed);
            }
            // Flutter paints the terminal reverse frame before removing the entry.
            self.close_pending = true;
        }
        if !self.dismissing && previous < 1.0 && self.controller == 1.0 {
            return Some(SeamlessEvent::Opened);
        }
        None
    }

    pub fn surface_open(&self) -> bool {
        self.surface_open
    }

    pub fn is_animating(&self) -> bool {
        if !self.reference_motion {
            return self.surface_open && (self.spatial.is_animating() || self.fade.is_animating());
        }
        self.surface_open
            && (self.close_pending
                || self.elevation.is_animating()
                || if self.dismissing {
                    self.controller > 0.0
                } else {
                    self.controller < 1.0
                })
    }

    pub fn source_visible(&self) -> bool {
        !self.surface_open
    }

    pub fn update_viewport(&mut self, viewport: Rect, insets: ViewportInsets) {
        self.viewport = viewport;
        self.insets = insets;
    }

    pub fn target_rect(&self) -> Rect {
        if let Some(rect) = self.target_override {
            return rect;
        }
        let usable = Rect::new(
            self.viewport.x0 + 16.0,
            self.viewport.y0 + self.insets.top + 16.0,
            self.viewport.x1 - 16.0,
            self.viewport.y1 - self.insets.bottom - 16.0,
        );
        let width = usable.width().clamp(0.0, self.max_width);
        let height = usable.height().clamp(0.0, self.max_height);
        let center = Point::new((usable.x0 + usable.x1) / 2.0, (usable.y0 + usable.y1) / 2.0);
        Rect::new(
            center.x - width / 2.0,
            center.y - height / 2.0,
            center.x + width / 2.0,
            center.y + height / 2.0,
        )
    }

    fn spatial_progress(&self) -> f64 {
        if self.reference_motion {
            AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(self.controller)
        } else {
            self.spatial.progress().value
        }
    }

    fn target_elevation(&self) -> f64 {
        MAX_ELEVATION * self.spatial_progress()
    }

    pub fn snapshot(&self) -> Option<SeamlessSnapshot> {
        if !self.surface_open {
            return None;
        }
        let target = self.target_rect();
        let t = self.spatial_progress();
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let left = mix(self.source.x0, target.x0);
        let top = mix(self.source.y0, target.y0);
        let rect = Rect::new(
            left,
            top,
            mix(self.source.x1, target.x1).max(left),
            mix(self.source.y1, target.y1).max(top),
        );
        let effect = if self.reference_motion {
            t
        } else {
            self.controller
        };
        let interval = |a: f64, b: f64| ((self.controller - a) / (b - a)).clamp(0.0, 1.0);
        let source_fade = 1.0 - interval(0.08, 0.55);
        let detail_fade = interval(0.42, 0.92);
        let showing_details = self.controller >= 0.5;
        let modal = self.presentation == AppSeamlessCardPresentation::Modal;
        Some(SeamlessSnapshot {
            rect,
            radius: self.source_radius.lerp(self.target_radius, t),
            source_opacity: if self.reduced_motion {
                if showing_details { 0.0 } else { 1.0 }
            } else if !self.reference_motion {
                source_fade
            } else {
                AppMotionTokens::fade_for(AppMotionSpeed::Fast)
                    .curve
                    .transform(source_fade)
            },
            detail_opacity: if self.reduced_motion {
                if showing_details { 1.0 } else { 0.0 }
            } else if !self.reference_motion {
                detail_fade
            } else {
                AppMotionTokens::fade_for(AppMotionSpeed::Fast)
                    .curve
                    .transform(detail_fade)
            },
            detail_offset_y: 8.0 * (1.0 - t),
            source_interactive: (self.reference_motion || !self.dismissing)
                && self.controller <= 0.48,
            detail_interactive: (self.reference_motion || !self.dismissing)
                && self.controller >= 0.78,
            scrim_opacity: if modal { 0.3 * effect } else { 0.0 },
            backdrop_blur_sigma: if modal { 8.0 * effect } else { 0.0 },
            elevation: if self.reference_motion {
                self.elevation.current()
            } else {
                MAX_ELEVATION * effect
            },
        })
    }

    /// Paint a single shared surface over the filtered backdrop. The host
    /// supplies the source and detail contents and may override the filter.
    pub fn paint(
        &self,
        scene: &mut Scene,
        colors: SeamlessColors,
        backdrop: Option<&mut dyn FnMut(&mut Scene, Rect, f32)>,
        source: impl FnOnce(&mut Scene, Rect),
        detail: impl FnOnce(&mut Scene, Rect),
    ) -> BackdropStatus {
        let Some(snapshot) = self.snapshot() else {
            return BackdropStatus::NotNeeded;
        };
        let tint = colors.scrim.with_alpha(snapshot.scrim_opacity as f32);
        let mut backdrop_status = BackdropStatus::NotNeeded;
        if snapshot.backdrop_blur_sigma > 0.0 {
            let sigma = snapshot.backdrop_blur_sigma as f32;
            if let Some(filter) = backdrop {
                filter(scene, self.viewport, sigma);
                scene.fill_rect(self.viewport, 0.0, tint);
            } else {
                scene.backdrop_blur(self.viewport, sigma, tint);
            }
            backdrop_status = BackdropStatus::Applied;
        }
        // The reference places Material inside ClipRRect. Its elevation does
        // not paint a shadow onto the surrounding filtered backdrop.
        // Match the RepaintBoundary's local coordinates for the clip and shadow.
        let origin = snapshot.rect.origin().to_vec2();
        let local = snapshot.rect - origin;
        scene.push_transform(ui_render::Affine::translate(origin));
        scene.push_clip_path(snapshot.radius.clip_path(local));
        if snapshot.elevation > 0.0 {
            scene.physical_shadow(
                Path::rounded_rect(local, 0.0),
                snapshot.elevation as f32,
                colors.shadow,
                false,
            );
        }
        scene.fill_rounded_rect(local, 0.0, colors.surface_container_high);
        // The host's existing content callbacks take viewport coordinates.
        scene.push_transform(ui_render::Affine::translate(-origin));
        paint_fade(scene, snapshot.source_opacity, |scene| {
            source(
                scene,
                Rect::new(
                    snapshot.rect.x0,
                    snapshot.rect.y0,
                    snapshot.rect.x0 + self.source.width(),
                    snapshot.rect.y0 + self.source.height(),
                ),
            );
        });
        let target = self.target_rect();
        paint_fade(scene, snapshot.detail_opacity, |scene| {
            detail(
                scene,
                Rect::new(
                    snapshot.rect.x0,
                    snapshot.rect.y0 + snapshot.detail_offset_y,
                    snapshot.rect.x0 + target.width(),
                    snapshot.rect.y0 + snapshot.detail_offset_y + target.height(),
                ),
            );
        });
        scene.pop_transform();
        scene.pop_clip();
        scene.pop_transform();
        backdrop_status
    }
}

fn paint_fade(scene: &mut Scene, opacity: f64, paint: impl FnOnce(&mut Scene)) {
    // RenderAnimatedOpacity converts the curve value to an 8-bit layer alpha.
    let opacity = ((opacity * 255.0).round() / 255.0) as f32;
    // Flutter's opacity layer draws opaque content directly. Isolating it would
    // blend antialiased edges into a transparent surface before the real one.
    if opacity >= 1.0 {
        paint(scene);
    } else if opacity > 0.0 {
        scene.push_opacity(opacity);
        paint(scene);
        scene.pop_opacity();
    }
}
