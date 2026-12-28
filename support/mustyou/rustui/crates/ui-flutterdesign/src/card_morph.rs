//! Native counterpart of FlutterDesign's `AppCardMorphRevealTransition` in
//! `verification/nav-motion-rebased/lib/src/shared/widgets/app_fade_expand_transition.dart`.
//! The active local checkout is the behavioral reference and its own LICENSE
//! applies. An earlier public revision is at <https://github.com/nekobyran/flutter-design>.

use std::time::Duration;

use crate::controls::AppAttachedCardShape;
use crate::motion::{
    AppMotionController, AppMotionCurve, AppMotionSpeed, AppMotionTokens, flutter_cubic,
};
use ui_core::{
    AbsolutePosition, AttachedSurface, ColorRole, CornerRadii, Layout, PhysicalShadow,
    ShapeClipBehavior, SurfaceBorder, SurfaceTint, View, Widget,
};
use ui_render::Rect;

/// A motion curve or its Flutter `Curve.flipped` counterpart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardMorphCurve {
    Direct(AppMotionCurve),
    Flipped(AppMotionCurve),
    /// Pre-Expressive 300 ms normalized navigation response for archived frames.
    ReferenceNavigation {
        reverse: bool,
    },
}

impl CardMorphCurve {
    pub fn transform(self, t: f64) -> f64 {
        match self {
            Self::Direct(curve) => curve.transform(t),
            Self::Flipped(curve) => 1.0 - curve.transform(1.0 - t),
            Self::ReferenceNavigation { reverse } => {
                let sample =
                    |t: f64| crate::motion::sample_spring(0., 1., 0., 500., 1.5, 0.3 * 1.7 * t).0;
                let t = t.clamp(0., 1.);
                if reverse {
                    1. - sample(1. - t) / sample(1.)
                } else {
                    sample(t) / sample(1.)
                }
            }
        }
    }
}

impl From<AppMotionCurve> for CardMorphCurve {
    fn from(curve: AppMotionCurve) -> Self {
        Self::Direct(curve)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardMorphEvent {
    Completed,
    Dismissed,
}

/// Values of the shared surface and its fixed-size content on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardMorphFrame {
    pub progress: f64,
    pub rect: Rect,
    pub content_rect: Rect,
    pub border_radius: f64,
    pub target_elevation: f64,
    pub elevation: f64,
    pub hidden: bool,
    pub retains_child: bool,
}

/// Linearly interpolate the edges of the source and destination rectangles.
pub fn card_morph_rect(begin: Rect, end: Rect, progress: f64) -> Rect {
    let mix = |a: f64, b: f64| a + (b - a) * progress;
    Rect::new(
        mix(begin.x0, end.x0),
        mix(begin.y0, end.y0),
        mix(begin.x1, end.x1),
        mix(begin.y1, end.y1),
    )
}

/// Staggered fade for content built inside a card morph.
#[derive(Clone, Copy, Debug)]
pub struct AppStaggeredFadeReveal {
    pub progress: f64,
    pub item_count: usize,
    pub anchor_index: usize,
}

impl AppStaggeredFadeReveal {
    pub const STAGGER_FRACTION: f64 = 0.45;
    pub const REVEAL_WINDOW: f64 = 0.4;
    pub const MAX_DELAY: f64 = 1.0 - Self::REVEAL_WINDOW;

    pub fn opacity(&self, index: usize) -> f64 {
        let progress = self.progress.clamp(0.0, 1.0);
        if index == self.anchor_index || progress >= 1.0 {
            return 1.0;
        }
        if progress <= 0.0 {
            return 0.0;
        }
        let distance = index.abs_diff(self.anchor_index);
        let maximum = self.item_count.saturating_sub(1).max(1) as f64;
        let start = ((distance - 1) as f64 * (Self::STAGGER_FRACTION / maximum))
            .clamp(0.0, Self::MAX_DELAY);
        let end = (start + Self::REVEAL_WINDOW).min(1.0);
        let t = ((progress - start) / (end - start)).clamp(0.0, 1.0);
        AppMotionTokens::fade_for(crate::motion::AppMotionSpeed::Fast)
            .curve
            .transform(t)
    }

    /// The builder receives both the row index and its unquantized opacity.
    pub fn view(
        &self,
        key: impl Into<String>,
        mut item_builder: impl FnMut(usize, f64) -> View,
    ) -> View {
        let key = key.into();
        let mut rows = Vec::with_capacity(self.item_count);
        for index in 0..self.item_count {
            let opacity = self.opacity(index);
            let painted = ((opacity * 255.0).round() / 255.0) as f32;
            let mut row = View::group(
                format!("{key}:item:{index}"),
                [item_builder(index, opacity)],
            );
            if painted < 1.0 {
                row = row.with_opacity(painted);
            }
            if opacity == 0.0 {
                row = row.with_input_excluded();
            }
            if painted == 0.0 {
                row = row.with_semantics_excluded();
            }
            rows.push(row);
        }
        View::group(key, rows)
    }
}

// Flutter Material independently retargets its physical elevation over 200 ms.
#[derive(Clone, Debug)]
struct MaterialElevation {
    start: f64,
    target: f64,
    elapsed: f64,
}

#[derive(Clone, Debug)]
struct ControllerSegment {
    begin: f64,
    target: f64,
    duration_micros: u64,
    elapsed: Duration,
}

impl ControllerSegment {
    fn new(begin: f64, target: f64, duration: Duration) -> Self {
        Self {
            begin,
            target,
            duration_micros: (duration.as_micros() as f64 * (target - begin).abs()).round() as u64,
            elapsed: Duration::ZERO,
        }
    }

    fn advance(&mut self, elapsed: Duration) -> f64 {
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let seconds = self.elapsed.as_micros() as f64 / 1_000_000.0;
        let duration = self.duration_micros as f64 / 1_000_000.0;
        let t = (seconds / duration).clamp(0.0, 1.0);
        if t == 0.0 {
            self.begin
        } else if t == 1.0 {
            self.target
        } else {
            self.begin + (self.target - self.begin) * t
        }
    }
}

impl MaterialElevation {
    fn at(value: f64) -> Self {
        Self {
            start: value,
            target: value,
            elapsed: 0.0,
        }
    }

    fn value(&self) -> f64 {
        let t = flutter_cubic((self.elapsed / 0.2).min(1.0), 0.4, 0.0, 0.2, 1.0);
        self.start + (self.target - self.start) * t
    }

    fn advance(&mut self, seconds: f64, target: f64) {
        self.elapsed += seconds;
        if target != self.target {
            self.start = self.value();
            self.target = target;
            self.elapsed = 0.0;
        }
    }

    fn is_animating(&self) -> bool {
        self.start != self.target && self.elapsed < 0.2
    }
}

/// A controlled, retained card surface. The host advances it once per frame
/// and reconciles `view` or `view_with` using the same keys on each frame.
#[derive(Clone, Debug)]
pub struct AppCardMorphRevealTransition {
    pub begin_rect: Rect,
    pub end_rect: Rect,
    pub duration: Duration,
    pub reverse_duration: Duration,
    pub curve: CardMorphCurve,
    /// `None` uses `curve`, as in Flutter's nullable reverse curve.
    pub reverse_curve: Option<CardMorphCurve>,
    pub maintain_state: bool,
    pub border_radius: f64,
    pub attached_shape: Option<AppAttachedCardShape>,
    pub color: ColorRole,
    pub surface_color: Option<[u8; 4]>,
    pub surface_tint_color: Option<[u8; 4]>,
    pub border: Option<SurfaceBorder>,
    pub elevation: f64,
    pub elevation_tween: Option<(f64, f64)>,
    /// Clip content to the surface shape. The default is the Flutter anti-aliased clip.
    pub clip: bool,
    /// Select the shape clip when `clip` is enabled.
    pub clip_behavior: ShapeClipBehavior,
    visible: bool,
    controller: f64,
    spatial: AppMotionController,
    curve_forward: bool,
    segment: Option<ControllerSegment>,
    material_elevation: Option<MaterialElevation>,
}

impl AppCardMorphRevealTransition {
    pub fn new(begin_rect: Rect, end_rect: Rect, visible: bool, animate_on_mount: bool) -> Self {
        let curve = CardMorphCurve::Direct(AppMotionTokens::DEFAULT_SPATIAL_CURVE);
        let mut spatial = AppMotionController::new(
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
            if visible && !animate_on_mount {
                1.0
            } else {
                0.0
            },
            false,
        );
        if visible && animate_on_mount {
            spatial.animate_to(1.0);
        }
        Self {
            spatial,
            begin_rect,
            end_rect,
            duration: AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            reverse_duration: AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            curve,
            reverse_curve: Some(curve),
            maintain_state: true,
            border_radius: 3.0,
            attached_shape: None,
            color: ColorRole::Surface,
            surface_color: None,
            surface_tint_color: None,
            border: None,
            elevation: 3.0,
            elevation_tween: None,
            clip: true,
            clip_behavior: ShapeClipBehavior::AntiAlias,
            visible,
            controller: if visible && !animate_on_mount {
                1.0
            } else {
                0.0
            },
            curve_forward: true,
            segment: None,
            material_elevation: None,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn uses_spatial(&self) -> bool {
        self.curve == CardMorphCurve::Direct(AppMotionTokens::DEFAULT_SPATIAL_CURVE)
            && self.reverse_curve.is_none_or(|curve| curve == self.curve)
            && self.duration == AppMotionTokens::DEFAULT_SPATIAL_DURATION
            && self.reverse_duration == AppMotionTokens::DEFAULT_SPATIAL_DURATION
    }

    fn moving(&self) -> bool {
        if self.uses_spatial() {
            self.spatial.is_animating()
        } else {
            self.controller != if self.visible { 1.0 } else { 0.0 }
        }
    }

    pub fn is_animating(&self) -> bool {
        self.moving()
            || self
                .material_elevation
                .as_ref()
                .is_some_and(MaterialElevation::is_animating)
    }

    /// The default spring keeps position and velocity. Explicit timing overrides
    /// use Flutter's CurvedAnimation direction latch.
    pub fn set_visible(&mut self, visible: bool, reduced_motion: bool) -> Option<CardMorphEvent> {
        if self.visible == visible && !reduced_motion {
            return None;
        }
        let changed = self.visible != visible;
        let target = if visible { 1.0 } else { 0.0 };
        if changed && (self.controller == 0.0 || self.controller == 1.0) {
            self.curve_forward = visible;
        }
        self.visible = visible;
        if self.uses_spatial() {
            let moving = self.spatial.is_animating();
            self.spatial.set_reduce_motion(reduced_motion);
            self.spatial.retarget(target);
            self.controller = self.spatial.progress().value;
            self.segment = None;
            if self.spatial.is_animating() {
                return None;
            }
            self.material_elevation = (visible || self.maintain_state)
                .then(|| MaterialElevation::at(self.target_elevation()));
            return (changed || moving).then_some(Self::event(visible));
        }
        let duration = if visible {
            self.duration
        } else {
            self.reverse_duration
        };
        let segment = ControllerSegment::new(self.controller, target, duration);
        if reduced_motion || segment.duration_micros == 0 {
            let moved = self.controller != target;
            self.controller = target;
            self.segment = None;
            let elevation = self.target_elevation();
            if reduced_motion {
                self.material_elevation = Some(MaterialElevation::at(elevation));
            } else if let Some(material) = &mut self.material_elevation {
                material.advance(0.0, elevation);
            }
            if !visible && !self.maintain_state {
                self.material_elevation = None;
            }
            return (changed || moved).then_some(Self::event(visible));
        }
        if changed {
            self.segment = Some(segment);
        }
        None
    }

    /// Advance both the surface morph and Flutter Material's elevation tween.
    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) -> Option<CardMorphEvent> {
        let target = if self.visible { 1.0 } else { 0.0 };
        let before = self.controller;
        let moving = self.moving();
        let old_elevation = self.target_elevation();
        if self.material_elevation.is_none()
            && (self.visible || before > 0.0 || self.maintain_state)
        {
            self.material_elevation = Some(MaterialElevation::at(old_elevation));
        }
        if self.uses_spatial() {
            self.spatial.set_reduce_motion(reduced_motion);
            self.spatial.advance(elapsed);
            self.controller = self.spatial.progress().value;
        }
        if reduced_motion {
            self.controller = target;
            self.segment = None;
            self.material_elevation = Some(MaterialElevation::at(self.target_elevation()));
        } else {
            let duration = if self.visible {
                self.duration
            } else {
                self.reverse_duration
            };
            if !self.uses_spatial() && before != target {
                let segment = self
                    .segment
                    .get_or_insert_with(|| ControllerSegment::new(before, target, duration));
                self.controller = if segment.duration_micros == 0 {
                    target
                } else {
                    segment.advance(elapsed)
                };
                if self.controller == target {
                    self.segment = None;
                }
            }
            let elevation = self.target_elevation();
            if let Some(material) = &mut self.material_elevation {
                material.advance(elapsed.as_secs_f64(), elevation);
            }
        }
        if !self.visible && !self.moving() && !self.maintain_state {
            self.material_elevation = None;
        }
        (moving && !self.moving()).then_some(Self::event(self.visible))
    }

    fn event(visible: bool) -> CardMorphEvent {
        if visible {
            CardMorphEvent::Completed
        } else {
            CardMorphEvent::Dismissed
        }
    }

    pub fn current_progress(&self) -> f64 {
        if self.uses_spatial() {
            return self.spatial.progress().value;
        }
        if self.curve_forward {
            self.curve.transform(self.controller)
        } else {
            self.reverse_curve
                .unwrap_or(self.curve)
                .transform(self.controller)
        }
    }

    pub fn current_rect(&self) -> Rect {
        let rect = card_morph_rect(self.begin_rect, self.end_rect, self.current_progress());
        Rect::new(rect.x0, rect.y0, rect.x1.max(rect.x0), rect.y1.max(rect.y0))
    }

    fn target_elevation(&self) -> f64 {
        self.elevation_tween.map_or(self.elevation, |(begin, end)| {
            (begin + (end - begin) * self.current_progress()).max(0.0)
        })
    }

    pub fn frame(&self) -> CardMorphFrame {
        let hidden = !self.visible && !self.moving();
        let target_elevation = self.target_elevation();
        CardMorphFrame {
            progress: self.current_progress(),
            rect: self.current_rect(),
            content_rect: self.end_rect,
            border_radius: self.border_radius.max(0.0),
            target_elevation,
            elevation: self
                .material_elevation
                .as_ref()
                .map_or(target_elevation, MaterialElevation::value),
            hidden,
            retains_child: !hidden || self.maintain_state,
        }
    }

    /// Mount a fixed-size child. Its contents stay at the destination rectangle
    /// while the material's current rectangle clips the reveal.
    pub fn view(&self, key: impl Into<String>, child: View) -> View {
        self.view_with(key, |_| child)
    }

    /// Build progress-dependent content such as staggered menu rows.
    pub fn view_with(&self, key: impl Into<String>, builder: impl FnOnce(f64) -> View) -> View {
        let key = key.into();
        let frame = self.frame();
        if !frame.retains_child {
            return View::group(key, []).with_layout(size_layout(0.0, 0.0));
        }

        let shape = self.attached_shape;
        let connection = shape.map_or(0.0, |s| s.connection_radius.max(0.0));
        let left_room = shape.filter(|s| s.connect_left).map_or(0.0, |_| connection);
        let right_room = shape
            .filter(|s| s.connect_right)
            .map_or(0.0, |_| connection);
        let rect = frame.rect;
        let mut child = builder(frame.progress);
        child.layout.width = Some(self.end_rect.width().max(0.0) as f32);
        child.layout.height = Some(self.end_rect.height().max(0.0) as f32);
        child.layout.grow = 0.0;
        child.layout.absolute = Some(AbsolutePosition {
            left: (self.end_rect.x0 - rect.x0) as f32,
            top: (self.end_rect.y0 - rect.y0) as f32,
        });

        let radius = frame.border_radius as f32;
        let width = rect.width().max(0.0) as f32;
        let height = rect.height().max(0.0) as f32;
        let mut surface = View::new(
            format!("{key}:surface"),
            Widget::Surface {
                color: self.color,
                radius,
            },
        )
        .with_layout(positioned_layout(0.0, 0.0, width, height))
        .with_pointer_clip()
        .with_physical_shadow(PhysicalShadow {
            elevation: frame.elevation.max(0.0) as f32,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        });
        if let Some(color) = self.surface_color {
            surface = surface.with_surface_color(color);
        }
        if let Some(color) = self.surface_tint_color {
            surface = surface.with_surface_tint(SurfaceTint {
                color: Some(color),
                opacity: surface_tint_opacity(frame.elevation),
            });
        }
        if let Some(shape) = shape {
            surface = surface.with_attached_surface(AttachedSurface {
                connection_radius: shape.connection_radius.max(0.0),
                bottom_radius: shape.bottom_radius.max(0.0),
                connect_left: shape.connect_left,
                connect_right: shape.connect_right,
            });
            if self.clip {
                surface = surface.with_shape_clip_behavior(self.clip_behavior);
            }
        } else if self.clip {
            surface = surface
                .with_clip_radii(CornerRadii {
                    top_left: radius,
                    top_right: radius,
                    bottom_right: radius,
                    bottom_left: radius,
                })
                .with_shape_clip_behavior(self.clip_behavior);
        }

        let mut contents = vec![child];
        if shape.is_none() {
            if let Some(border) = self.border.filter(|border| border.width > 0.0) {
                contents.push(
                    View::new(
                        format!("{key}:border"),
                        Widget::Surface {
                            color: self.color,
                            radius,
                        },
                    )
                    .with_layout(positioned_layout(0.0, 0.0, width, height))
                    .with_surface_color([0, 0, 0, 0])
                    .with_surface_border(border.color, border.width, border.alpha)
                    .with_input_excluded()
                    .with_semantics_excluded(),
                );
            }
        }
        let x = (left_room + rect.x0) as f32;
        let y = rect.y0 as f32;
        let surface = if shape.is_some() && !self.clip {
            let mut children = vec![surface];
            children.extend(contents);
            View::group(format!("{key}:material"), children)
                .with_layout(positioned_layout(x, y, width, height))
                .with_pointer_clip()
        } else {
            surface.layout.absolute = Some(AbsolutePosition { left: x, top: y });
            surface.with_children(contents)
        };
        let canvas_width = rect.x1.max(self.end_rect.x1).max(0.0) + left_room + right_room;
        let canvas_height = rect.y1.max(self.end_rect.y1).max(0.0);
        let mut root = View::group(key, [surface]).with_layout(if frame.hidden {
            size_layout(0.0, 0.0)
        } else {
            size_layout(canvas_width as f32, canvas_height as f32)
        });
        if !self.visible {
            root = root.with_input_excluded().with_semantics_excluded();
        }
        if frame.hidden {
            root = root.with_opacity(0.0);
        }
        root
    }
}

fn size_layout(width: f32, height: f32) -> Layout {
    Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    }
}

fn positioned_layout(left: f32, top: f32, width: f32, height: f32) -> Layout {
    Layout {
        absolute: Some(AbsolutePosition { left, top }),
        ..size_layout(width, height)
    }
}

fn surface_tint_opacity(elevation: f64) -> u8 {
    let levels = [
        (0.0, 0.0),
        (1.0, 0.05),
        (3.0, 0.08),
        (6.0, 0.11),
        (8.0, 0.12),
        (12.0, 0.14),
    ];
    let mut opacity = levels[levels.len() - 1].1;
    for pair in levels.windows(2) {
        if elevation <= pair[1].0 {
            let t = ((elevation - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0);
            opacity = pair[0].1 + (pair[1].1 - pair[0].1) * t;
            break;
        }
    }
    (opacity * 255.0_f64).round() as u8
}
