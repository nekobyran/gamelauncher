//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_attached_card.dart`.
use crate::motion::{AppMotionController, AppMotionSpeed, AppMotionTokens};
use ui_core::{AbsolutePosition, AttachedSurface, ColorRole, Layout, Size, View, Widget};
use ui_render::{BezPath, Color, Path, Rect, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppAttachedCardPreset {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl AppAttachedCardPreset {
    pub fn connection_radius(self) -> f64 {
        match self {
            Self::Compact => 16.0,
            Self::Standard => 23.0,
            Self::Spacious => 28.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AppAttachedCardShape {
    pub connection_radius: f64,
    pub bottom_radius: f64,
    pub connect_left: bool,
    pub connect_right: bool,
}

impl Default for AppAttachedCardShape {
    fn default() -> Self {
        Self {
            connection_radius: 23.0,
            bottom_radius: 24.0,
            connect_left: true,
            connect_right: true,
        }
    }
}

impl AppAttachedCardShape {
    /// `rect` is the card body; connected sides extend beyond it.
    pub fn path(&self, rect: Rect) -> BezPath {
        self.conic_path(rect).into_bez_path()
    }

    pub fn conic_path(&self, rect: Rect) -> Path {
        Path::attached_card(
            rect,
            self.connection_radius,
            self.bottom_radius,
            self.connect_left,
            self.connect_right,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AppAttachedCard {
    pub preset: AppAttachedCardPreset,
    pub connection_radius: Option<f64>,
    pub bottom_radius: f64,
    pub available_left: f64,
    pub available_right: f64,
}

impl Default for AppAttachedCard {
    fn default() -> Self {
        Self {
            preset: AppAttachedCardPreset::Standard,
            connection_radius: None,
            bottom_radius: 24.0,
            available_left: f64::INFINITY,
            available_right: f64::INFINITY,
        }
    }
}

impl AppAttachedCard {
    /// Returns the inset child body and its shape, accounting for side space.
    pub fn geometry(&self, bounds: Rect) -> (Rect, AppAttachedCardShape) {
        let radius = self
            .connection_radius
            .unwrap_or(self.preset.connection_radius())
            .max(0.0);
        let left = self.available_left >= radius;
        let right = self.available_right >= radius;
        let body = Rect::new(
            bounds.x0 + if left { radius } else { 0.0 },
            bounds.y0,
            bounds.x1 - if right { radius } else { 0.0 },
            bounds.y1,
        );
        (
            body,
            AppAttachedCardShape {
                connection_radius: radius,
                bottom_radius: self.bottom_radius,
                connect_left: left,
                connect_right: right,
            },
        )
    }

    pub fn paint(&self, scene: &mut Scene, bounds: Rect, surface_color: Color) {
        let (body, shape) = self.geometry(bounds);
        scene.fill_path(shape.conic_path(body), surface_color);
    }

    pub fn paint_with_child(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        surface_color: Color,
        child: impl FnOnce(&mut Scene, Rect),
    ) {
        let (body, shape) = self.geometry(bounds);
        let path = shape.conic_path(body);
        scene.fill_path(path.clone(), surface_color);
        scene.push_clip_path(path);
        child(scene, body);
        scene.pop_clip();
    }

    /// Mount a full-size child in the inset body of an attached surface.
    /// `child_size` describes the outer frame, including the connection room.
    pub fn view(&self, key: impl Into<String>, child: View, child_size: Size) -> View {
        self.view_with_color(key, child, child_size, ColorRole::SurfaceContainerHigh)
    }

    pub fn view_with_color(
        &self,
        key: impl Into<String>,
        mut child: View,
        child_size: Size,
        color: ColorRole,
    ) -> View {
        let key = key.into();
        let width = child_size.width.max(0.0);
        let height = child_size.height.max(0.0);
        let (body, shape) = self.geometry(Rect::new(0.0, 0.0, f64::from(width), f64::from(height)));
        let body_width = body.width().max(0.0) as f32;
        child.layout.width = Some(body_width);
        child.layout.height = Some(height);
        child.layout.grow = 0.0;
        child.layout.absolute = Some(AbsolutePosition {
            left: 0.0,
            top: 0.0,
        });
        let surface = View::new(
            format!("{key}:surface"),
            Widget::Surface { color, radius: 0.0 },
        )
        .with_layout(Layout {
            width: Some(body_width),
            height: Some(height),
            absolute: Some(AbsolutePosition {
                left: body.x0 as f32,
                top: 0.0,
            }),
            ..Layout::default()
        })
        .with_attached_surface(AttachedSurface {
            connection_radius: shape.connection_radius,
            bottom_radius: shape.bottom_radius.max(0.0),
            connect_left: shape.connect_left,
            connect_right: shape.connect_right,
        })
        .with_children([child]);
        View::group(key, [surface]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttachedMotionSpeed {
    Fast,
    #[default]
    Standard,
    Slow,
}

impl AttachedMotionSpeed {
    fn motion_speed(self) -> AppMotionSpeed {
        match self {
            Self::Fast => AppMotionSpeed::Fast,
            Self::Standard => AppMotionSpeed::Standard,
            Self::Slow => AppMotionSpeed::Slow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachedExpandEvent {
    Completed,
    Dismissed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttachedStatus {
    Dismissed,
    Forward,
    Reverse,
    Completed,
}

#[derive(Clone, Debug)]
pub struct AppAttachedCardExpand {
    pub card: AppAttachedCard,
    pub visible: bool,
    pub maintain_state: bool,
    pub speed: AttachedMotionSpeed,
    spatial: AppMotionController,
    fade: AppMotionController,
    status: AttachedStatus,
    reduced_motion: bool,
}

impl AppAttachedCardExpand {
    pub fn new(visible: bool, animate_on_mount: bool) -> Self {
        let initial = if visible && !animate_on_mount {
            1.0
        } else {
            0.0
        };
        let mut state = Self {
            card: AppAttachedCard::default(),
            visible,
            maintain_state: true,
            speed: AttachedMotionSpeed::Standard,
            spatial: AppMotionController::new(
                AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
                initial,
                false,
            ),
            fade: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                initial,
                false,
            ),
            status: if visible && animate_on_mount {
                AttachedStatus::Forward
            } else if visible {
                AttachedStatus::Completed
            } else {
                AttachedStatus::Dismissed
            },
            reduced_motion: false,
        };
        if visible && animate_on_mount {
            state.redirect();
        }
        state
    }

    fn redirect(&mut self) {
        let speed = self.speed.motion_speed();
        self.spatial.spec = AppMotionTokens::spatial_for(speed);
        self.fade.spec = AppMotionTokens::fade_for(speed);
        let target = if self.visible { 1.0 } else { 0.0 };
        self.spatial.animate_to(target);
        self.fade.animate_to(target);
    }

    pub fn set_visible(
        &mut self,
        visible: bool,
        reduced_motion: bool,
    ) -> Option<AttachedExpandEvent> {
        self.reduced_motion = reduced_motion;
        let changed = self.visible != visible;
        if !changed && !reduced_motion {
            return None;
        }
        self.visible = visible;
        let target = if visible { 1.0 } else { 0.0 };
        if reduced_motion {
            self.spatial.jump_to(target);
            self.fade.jump_to(target);
            return self.finish_status();
        }
        self.redirect();
        if !self.is_animating() {
            return self.finish_status();
        }
        self.status = if visible {
            AttachedStatus::Forward
        } else {
            AttachedStatus::Reverse
        };
        None
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) -> Option<AttachedExpandEvent> {
        if reduced_motion {
            return self.set_visible(self.visible, true);
        }
        self.reduced_motion = false;
        if self.spatial.spec != AppMotionTokens::spatial_for(self.speed.motion_speed()) {
            self.redirect();
        }
        let elapsed = std::time::Duration::from_secs_f64(seconds.max(0.0));
        self.spatial.advance(elapsed);
        self.fade.advance(elapsed);
        if self.is_animating() {
            None
        } else {
            self.finish_status()
        }
    }

    fn finish_status(&mut self) -> Option<AttachedExpandEvent> {
        let (status, event) = if self.visible {
            (AttachedStatus::Completed, AttachedExpandEvent::Completed)
        } else {
            (AttachedStatus::Dismissed, AttachedExpandEvent::Dismissed)
        };
        let changed = self.status != status;
        self.status = status;
        changed.then_some(event)
    }

    pub fn is_animating(&self) -> bool {
        self.spatial.is_animating() || self.fade.is_animating()
    }

    pub fn height_fraction(&self) -> f64 {
        self.spatial.progress().value.max(0.0)
    }

    pub fn opacity(&self) -> f64 {
        self.fade.channels().effects.value
    }

    pub fn accepts_input(&self) -> bool {
        self.visible
    }
    pub fn exposes_semantics(&self) -> bool {
        self.visible && (self.reduced_motion || flutter_opacity(self.opacity()) != 0.0)
    }
    pub fn keeps_child(&self) -> bool {
        self.maintain_state || self.visible || self.is_animating()
    }

    /// Child identity may remain mounted even when the surface is hidden.
    pub fn visible_bounds(&self, bounds: Rect) -> Rect {
        Rect::new(
            bounds.x0,
            bounds.y0,
            bounds.x1,
            bounds.y0 + bounds.height() * self.height_fraction(),
        )
    }

    pub fn paint_with_child(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        surface_color: Color,
        child: impl FnOnce(&mut Scene, Rect),
    ) {
        if self.height_fraction() <= 0.0 {
            return;
        }
        scene.push_clip_hard(self.visible_bounds(bounds));
        if !self.reduced_motion {
            scene.push_opacity(flutter_opacity(self.opacity()));
        }
        self.card
            .paint_with_child(scene, bounds, surface_color, child);
        if !self.reduced_motion {
            scene.pop_opacity();
        }
        scene.pop_clip();
    }

    pub fn view(&self, key: impl Into<String>, child: View, child_size: Size) -> View {
        self.view_with_color(key, child, child_size, ColorRole::SurfaceContainerHigh)
    }

    pub fn view_with_color(
        &self,
        key: impl Into<String>,
        child: View,
        child_size: Size,
        color: ColorRole,
    ) -> View {
        let key = key.into();
        let width = child_size.width.max(0.0);
        if !self.keeps_child() {
            return View::group(key, []).with_layout(Layout {
                width: Some(width),
                height: Some(0.0),
                ..Layout::default()
            });
        }
        let height = child_size.height.max(0.0);
        let opacity = if self.reduced_motion {
            1.0
        } else {
            flutter_opacity(self.opacity())
        };
        let mut content = self
            .card
            .view_with_color(
                format!("{key}:card"),
                child,
                Size::new(width, height),
                color,
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                absolute: Some(AbsolutePosition {
                    left: 0.0,
                    top: 0.0,
                }),
                ..Layout::default()
            });
        if !self.reduced_motion {
            content = content.with_opacity(opacity);
        }
        if !self.visible {
            content = content.with_input_excluded().with_semantics_excluded();
        } else if opacity == 0.0 {
            content = content.with_semantics_excluded();
        }
        View::group(key, [content])
            .with_layout(Layout {
                width: Some(width),
                height: Some(height * self.height_fraction().max(0.0) as f32),
                ..Layout::default()
            })
            .with_hard_clip_rect()
    }
}

fn flutter_opacity(opacity: f64) -> f32 {
    ((opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0) as f32
}

#[cfg(test)]
mod attached_view_tests {
    use super::*;
    use ui_core::{ButtonStyle, Command, Input, Phase, UiTree};

    #[test]
    fn attached_speed_changes_keep_position_and_velocity() {
        let mut state = AppAttachedCardExpand::new(true, true);
        state.maintain_state = false;
        state.advance(0.03, false);
        let before = (state.spatial.progress(), state.fade.progress());
        state.speed = AttachedMotionSpeed::Fast;
        state.advance(0.0, false);
        assert_eq!(before, (state.spatial.progress(), state.fade.progress()));
        state.set_visible(false, false);
        state.advance(0.001, false);
        assert!(state.height_fraction() > before.0.value && state.opacity() > before.1.value);
        state.speed = AttachedMotionSpeed::Slow;
        state.advance(0.36, false);
        assert!(state.keeps_child() && state.is_animating());
        assert_eq!(
            state.advance(1.4, false),
            Some(AttachedExpandEvent::Dismissed)
        );
        assert!(!state.keeps_child());
    }

    #[test]
    fn mounted_child_retargets_clips_and_preserves_lifecycle() {
        let mut card = AppAttachedCardExpand::new(false, false);
        let size = Size::new(160.0, 80.0);
        let child = View::button("attached-child", "Action", ButtonStyle::Filled);
        let mut tree = UiTree::default();
        let mount = |tree: &mut UiTree, card: &AppAttachedCardExpand| {
            tree.reconcile(View::group(
                "host",
                [card.view("attached", child.clone(), size)],
            ))
            .unwrap();
            tree.layout(Size::new(160.0, 100.0), |_, _, _| Size::new(30.0, 18.0))
                .unwrap();
            tree.snapshot(0)
        };
        let hidden = mount(&mut tree, &card);
        let child_id = hidden
            .nodes
            .iter()
            .find(|node| node.key == "attached-child")
            .unwrap()
            .id;
        assert!(
            !hidden
                .semantic_nodes()
                .any(|node| node.key == "attached-child")
        );
        assert_eq!(card.set_visible(true, false), None);
        assert!(card.is_animating());
        assert_eq!(card.advance(0.1, false), None);
        let spatial = AppMotionTokens::spatial_for(AppMotionSpeed::Standard);
        let expected_height = spatial
            .curve
            .transform(0.1 / spatial.duration.as_secs_f64());
        let fade = AppMotionTokens::fade_for(AppMotionSpeed::Standard);
        let expected_opacity = fade.curve.transform(0.1 / fade.duration.as_secs_f64());
        assert_eq!(card.height_fraction(), expected_height);
        assert_eq!(card.opacity(), expected_opacity);
        let opening = card.view("attached", child.clone(), size);
        assert_eq!(
            opening.children[0].opacity,
            Some(flutter_opacity(expected_opacity))
        );
        assert!(opening.hard_clip_rect);
        let shown = mount(&mut tree, &card);
        let child_node = shown
            .nodes
            .iter()
            .find(|node| node.key == "attached-child")
            .unwrap();
        assert_eq!(child_node.id, child_id);
        assert_eq!(child_node.bounds.x, 23.0);
        assert_eq!(child_node.bounds.width, 114.0);
        assert_eq!(child_node.bounds.height, 80.0);
        assert!(
            shown
                .semantic_nodes()
                .any(|node| node.key == "attached-child")
        );
        let pointer = |x, y, phase| Input::PointerButton { x, y, phase };
        assert!(tree.input(pointer(80.0, 10.0, Phase::Down)).is_none());
        assert_eq!(
            tree.input(pointer(80.0, 10.0, Phase::Up)),
            Some(Command::Click {
                key: "attached-child".into()
            })
        );
        let clipped_y = card.height_fraction() as f32 * size.height + 1.0;
        assert!(tree.input(pointer(80.0, clipped_y, Phase::Down)).is_none());
        assert!(tree.input(pointer(80.0, clipped_y, Phase::Up)).is_none());

        let height = card.height_fraction();
        let opacity = card.opacity();
        assert_eq!(card.set_visible(false, false), None);
        assert_eq!(card.height_fraction(), height);
        assert_eq!(card.opacity(), opacity);
        let exiting = mount(&mut tree, &card);
        assert!(
            !exiting
                .semantic_nodes()
                .any(|node| node.key == "attached-child")
        );
        assert!(tree.input(pointer(80.0, 10.0, Phase::Down)).is_none());
        assert!(tree.input(pointer(80.0, 10.0, Phase::Up)).is_none());
        assert_eq!(card.advance(0.001, false), None);
        assert!(card.height_fraction() > height && card.opacity() > opacity);
        assert_eq!(card.advance(0.099, false), None);
        assert_eq!(
            card.advance(0.9, false),
            Some(AttachedExpandEvent::Dismissed)
        );
        assert_eq!(card.advance(0.0, false), None);
        card.maintain_state = false;
        let unmounted = card.view("attached", child.clone(), size);
        assert!(unmounted.children.is_empty());
        assert_eq!(unmounted.layout.width, Some(size.width));
        assert_eq!(unmounted.layout.height, Some(0.0));
        assert_eq!(
            card.set_visible(true, true),
            Some(AttachedExpandEvent::Completed)
        );
        assert_eq!(card.height_fraction(), 1.0);
        assert_eq!(card.opacity(), 1.0);
        assert_eq!(card.advance(0.0, true), None);
        card.maintain_state = true;
        assert_eq!(
            card.set_visible(false, true),
            Some(AttachedExpandEvent::Dismissed)
        );
        let hidden_reduced = card.view("attached", child.clone(), size);
        assert_eq!(hidden_reduced.layout.height, Some(0.0));
        assert_eq!(hidden_reduced.children[0].opacity, None);
        assert!(hidden_reduced.children[0].input_excluded);
        assert!(hidden_reduced.children[0].semantics_excluded);

        let mut mount_retarget = AppAttachedCardExpand::new(true, true);
        assert_eq!(
            mount_retarget.set_visible(false, false),
            Some(AttachedExpandEvent::Dismissed)
        );
        let static_card = AppAttachedCard {
            available_left: 0.0,
            bottom_radius: -1.0,
            ..Default::default()
        }
        .view_with_color("static", child, size, ColorRole::PrimaryContainer);
        let surface = &static_card.children[0];
        assert_eq!(surface.layout.absolute.unwrap().left, 0.0);
        assert_eq!(surface.layout.width, Some(137.0));
        assert!(matches!(
            surface.widget,
            Widget::Surface {
                color: ColorRole::PrimaryContainer,
                ..
            }
        ));
        let shape = surface.attached_surface.unwrap();
        assert!(!shape.connect_left && shape.connect_right);
        assert_eq!(shape.bottom_radius, 0.0);
    }
}
