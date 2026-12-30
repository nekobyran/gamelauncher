//! Behavior follows `verification/nav-motion-rebased/lib/src/shared/widgets/app_material_dialog.dart`.
//! Historical reference: FlutterDesign, Copyright (c) 2026 nekobyran,
//! Apache-2.0 revision `9f282bf034600a51b8f2a01bbfef5c231a0c6e96`; the
//! current local source contains later changes.
mod mount;
mod prompt;

pub use mount::*;
pub use prompt::*;

use super::attached::AppAttachedCardShape;
use crate::motion::{AppMotionController, AppMotionSpeed, AppMotionTokens, flutter_cubic};
use ui_render::{Affine, Color, Point, Rect, Scene, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogPresentation {
    Desktop,
    Mobile,
}

/// Selects the spatial default or Flutter Material's default route animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppMaterialDialogMotion {
    #[default]
    Spatial,
    MaterialReference,
    /// FlutterDesign AppMaterialDialogRoute, with platform-specific entry.
    FlutterDesign,
}

impl AppMaterialDialogMotion {
    pub fn duration(self) -> std::time::Duration {
        match self {
            Self::Spatial => AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            Self::MaterialReference => std::time::Duration::from_millis(150),
            Self::FlutterDesign => std::time::Duration::from_millis(400),
        }
    }

    pub(super) fn duration_for(self, desktop: bool, entering: bool) -> std::time::Duration {
        match (self, desktop, entering) {
            (Self::FlutterDesign, _, false) => std::time::Duration::from_millis(150),
            (Self::FlutterDesign, true, true) => std::time::Duration::from_millis(520),
            _ => self.duration(),
        }
    }

    // FlutterDesign app_material_dialog.dart normalizes a mass-one,
    // overdamped spring at 1.7 times the desktop enter duration.
    pub(super) fn design_frame(self, progress: f64, desktop: bool, entering: bool) -> (f64, f64) {
        let enter = || flutter_cubic(progress, 0.1, 0.7, 0.1, 1.0);
        if !entering {
            let opacity = 1.0 - flutter_cubic(1.0 - progress, 0.3, 0.0, 0.8, 0.2);
            // Mobile exit fades without shrinking the surface.
            return (opacity, if desktop { enter() } else { 1.0 });
        }
        let value = if desktop {
            let end = self.duration_for(true, true).as_secs_f64() * 1.7;
            let position = |t| ui_core::motion::sample_spring(0.0, 1.0, 0.0, 400.0, 2.0, t).0;
            position(progress * end) / position(end)
        } else {
            enter()
        };
        (value, value)
    }

    pub(super) fn opacity_at(self, progress: f64, desktop: bool) -> f64 {
        match self {
            Self::MaterialReference => flutter_cubic(progress, 0.0, 0.0, 0.58, 1.0),
            Self::FlutterDesign => self.design_frame(progress, desktop, true).0,
            Self::Spatial => {
                let speed = if desktop {
                    AppMotionSpeed::Slow
                } else {
                    AppMotionSpeed::Standard
                };
                AppMotionTokens::fade_for(speed).curve.transform(progress)
            }
        }
        .clamp(0.0, 1.0)
    }

    pub(super) fn spatial_at(self, progress: f64) -> f64 {
        match self {
            Self::Spatial => AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(progress),
            Self::MaterialReference => 1.0,
            Self::FlutterDesign => self.design_frame(progress, false, true).1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    Opened,
    Dismissed,
}

#[derive(Clone, Copy, Debug)]
pub struct DialogSnapshot {
    pub body: Rect,
    pub opacity: f64,
    pub scale: f64,
    pub translate_y: f64,
    pub shoulder_radius: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct DialogColors {
    pub surface: Color,
    pub barrier: Color,
    pub shadow: Color,
}

/// Default dialog and file picker share the same interruption and settle rules.
#[derive(Clone, Debug)]
pub(super) struct DialogResponse {
    position: AppMotionController,
    fade: AppMotionController,
}

impl DialogResponse {
    pub(super) fn new(desktop: bool) -> Self {
        let speed = if desktop {
            AppMotionSpeed::Slow
        } else {
            AppMotionSpeed::Standard
        };
        Self {
            position: AppMotionController::new(
                AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
                0.0,
                false,
            ),
            fade: AppMotionController::new(AppMotionTokens::fade_for(speed), 0.0, false),
        }
    }

    pub(super) fn redirect(&mut self, visible: bool, reduced: bool) {
        let target = if visible { 1.0 } else { 0.0 };
        for channel in [&mut self.position, &mut self.fade] {
            if reduced {
                channel.jump_to(target);
            } else {
                channel.retarget(target);
            }
        }
    }

    pub(super) fn advance(&mut self, elapsed: std::time::Duration) {
        self.position.advance(elapsed);
        self.fade.advance(elapsed);
    }

    pub(super) fn moving(&self) -> bool {
        self.position.is_animating() || self.fade.is_animating()
    }

    pub(super) fn spatial(&self) -> f64 {
        self.position.progress().value
    }

    pub(super) fn opacity(&self) -> f64 {
        self.fade.channels().effects.value
    }
}

/// 模态路由保留焦点至关闭，默认进出使用共享欠阻尼曲线。
#[derive(Clone, Debug)]
pub struct AppMaterialDialogRoute {
    pub presentation: DialogPresentation,
    pub motion: AppMaterialDialogMotion,
    pub barrier_dismissible: bool,
    pub desktop_max_width: f64,
    pub mobile_radius: f64,
    controller: f64,
    response: DialogResponse,
    opening: bool,
    mounted: bool,
}

impl AppMaterialDialogRoute {
    pub const DESKTOP_MIN_WIDTH: f64 = 560.0;
    pub const DESKTOP_MAX_WIDTH: f64 = 720.0;
    pub const MOBILE_MIN_WIDTH: f64 = 280.0;
    // FlutterDesign AppTheme.dialogTheme uses the 20dp overlay shape.
    pub const MOBILE_RADIUS: f64 = 20.0;
    pub const MOBILE_BEGIN_SCALE: f64 = 0.8;
    pub const CONTENT_INSET: f64 = DIALOG_INSET;

    pub fn new(presentation: DialogPresentation, reduced_motion: bool) -> Self {
        Self::new_with_motion(
            presentation,
            reduced_motion,
            AppMaterialDialogMotion::Spatial,
        )
    }

    pub fn new_with_motion(
        presentation: DialogPresentation,
        reduced_motion: bool,
        motion: AppMaterialDialogMotion,
    ) -> Self {
        let mut response = DialogResponse::new(presentation == DialogPresentation::Desktop);
        response.redirect(true, reduced_motion);
        Self {
            response,
            presentation,
            motion,
            barrier_dismissible: true,
            desktop_max_width: Self::DESKTOP_MAX_WIDTH,
            mobile_radius: Self::MOBILE_RADIUS,
            controller: if reduced_motion { 1.0 } else { 0.0 },
            opening: true,
            mounted: true,
        }
    }

    pub fn is_mounted(&self) -> bool {
        self.mounted
    }

    /// The SDK modal barrier interpolates its color through Curves.ease.
    pub fn barrier_progress(&self) -> f64 {
        flutter_barrier_curve(if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.opacity()
        } else {
            self.controller
        })
    }

    pub fn dismiss(&mut self, reduced_motion: bool) -> Option<DialogEvent> {
        if !self.mounted || !self.opening {
            return None;
        }
        self.opening = false;
        if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.redirect(false, reduced_motion);
        }
        if reduced_motion {
            self.controller = 0.0;
            self.mounted = false;
            Some(DialogEvent::Dismissed)
        } else {
            None
        }
    }

    pub fn barrier_tap(&mut self, reduced_motion: bool) -> Option<DialogEvent> {
        if self.barrier_dismissible {
            self.dismiss(reduced_motion)
        } else {
            None
        }
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) -> Option<DialogEvent> {
        if !self.mounted {
            return None;
        }
        if self.motion == AppMaterialDialogMotion::Spatial {
            let moving = self.response.moving();
            if reduced_motion {
                self.response.redirect(self.opening, true);
            } else {
                self.response
                    .advance(std::time::Duration::from_secs_f64(seconds.max(0.0)));
            }
            if self.response.moving() {
                return None;
            }
            if !self.opening {
                self.mounted = false;
                return Some(DialogEvent::Dismissed);
            }
            return moving.then_some(DialogEvent::Opened);
        }
        let previous = self.controller;
        if reduced_motion {
            self.controller = if self.opening { 1.0 } else { 0.0 };
        } else {
            let desktop = self.presentation == DialogPresentation::Desktop;
            let duration = self
                .motion
                .duration_for(desktop, self.opening)
                .as_secs_f64();
            let delta = seconds.max(0.0) / duration;
            self.controller = if self.opening {
                (self.controller + delta).min(1.0)
            } else {
                (self.controller - delta).max(0.0)
            };
        }
        if !self.opening && self.controller == 0.0 {
            self.mounted = false;
            return Some(DialogEvent::Dismissed);
        }
        if self.opening && previous < 1.0 && self.controller == 1.0 {
            return Some(DialogEvent::Opened);
        }
        None
    }

    /// `content` is the measured intrinsic dialog size; `safe_horizontal`
    /// gives the viewport's left and right safe insets.
    pub fn snapshot(
        &self,
        viewport: Rect,
        content: Size,
        safe_horizontal: (f64, f64),
        safe_bottom: f64,
    ) -> Option<DialogSnapshot> {
        if !self.mounted {
            return None;
        }
        let desktop = self.presentation == DialogPresentation::Desktop;
        let safe = desktop_safe_bounds(viewport, safe_horizontal, safe_bottom);
        let available = if desktop {
            safe.width()
        } else {
            (viewport.width() - safe_horizontal.0 - safe_horizontal.1).max(0.0)
        };
        let shoulder = if desktop {
            28.0_f64.min(available / 4.0)
        } else {
            0.0
        };
        let body = if desktop {
            let max_width = self
                .desktop_max_width
                .max(0.0)
                .min((available - 2.0 * shoulder).max(0.0));
            let width = content
                .width
                .clamp(Self::DESKTOP_MIN_WIDTH.min(max_width), max_width);
            let center = safe.x0 + available / 2.0;
            Rect::new(
                center - width / 2.0,
                viewport.y0,
                center + width / 2.0,
                viewport.y0 + content.height.max(0.0).min(safe.height()),
            )
        } else {
            let max_width = (available - 80.0).max(0.0);
            let width = content
                .width
                .clamp(Self::MOBILE_MIN_WIDTH.min(max_width), max_width);
            let height = content
                .height
                .max(0.0)
                .min((viewport.height() - safe_bottom - 48.0).max(0.0));
            let cx = viewport.x0 + safe_horizontal.0 + available / 2.0;
            let cy = (viewport.y0 + viewport.y1 - safe_bottom) / 2.0;
            Rect::new(
                cx - width / 2.0,
                cy - height / 2.0,
                cx + width / 2.0,
                cy + height / 2.0,
            )
        };
        let reference = self.motion == AppMaterialDialogMotion::MaterialReference;
        let (opacity, spatial) = if self.motion == AppMaterialDialogMotion::FlutterDesign {
            self.motion
                .design_frame(self.controller, desktop, self.opening)
        } else if reference {
            (self.motion.opacity_at(self.controller, desktop), 1.0)
        } else {
            (self.response.opacity(), self.response.spatial())
        };
        Some(DialogSnapshot {
            body,
            opacity,
            scale: if desktop || reference {
                1.0
            } else {
                Self::MOBILE_BEGIN_SCALE + (1.0 - Self::MOBILE_BEGIN_SCALE) * spatial
            },
            translate_y: if desktop && !reference {
                -(1.0 - spatial) * viewport.height()
            } else {
                0.0
            },
            shoulder_radius: shoulder,
        })
    }

    /// Content is painted inside the source dialog's Material clip.
    pub fn paint(
        &self,
        scene: &mut Scene,
        viewport: Rect,
        content: Size,
        safe_horizontal: (f64, f64),
        safe_bottom: f64,
        colors: DialogColors,
        child: impl FnOnce(&mut Scene, Rect),
    ) {
        let Some(snapshot) = self.snapshot(viewport, content, safe_horizontal, safe_bottom) else {
            return;
        };
        let barrier_alpha = (f64::from(colors.barrier.alpha()) * self.barrier_progress()) as f32;
        scene.fill_rect(viewport, 0.0, colors.barrier.with_alpha(barrier_alpha));
        if self.presentation == DialogPresentation::Desktop {
            scene.push_clip(desktop_safe_bounds(viewport, safe_horizontal, safe_bottom));
        }
        let body = snapshot.body;
        let center = Point::new((body.x0 + body.x1) / 2.0, (body.y0 + body.y1) / 2.0);
        let scale = snapshot.scale;
        let opacity = flutter_fade_opacity(snapshot.opacity);
        if opacity < 1.0 {
            scene.push_opacity(opacity);
        }
        scene.push_transform(Affine::new([
            scale,
            0.0,
            0.0,
            scale,
            center.x * (1.0 - scale),
            center.y * (1.0 - scale) + snapshot.translate_y,
        ]));
        let path = if self.presentation == DialogPresentation::Desktop {
            AppAttachedCardShape {
                connection_radius: snapshot.shoulder_radius,
                bottom_radius: 28.0,
                connect_left: true,
                connect_right: true,
            }
            .conic_path(body)
        } else {
            ui_render::Path::rounded_rect(body, self.mobile_radius.max(0.0))
        };
        if self.presentation == DialogPresentation::Desktop {
            scene.physical_shadow(
                path.clone(),
                6.0,
                colors.shadow,
                colors.surface.alpha() < 1.0,
            );
        }
        scene.fill_path(path.clone(), colors.surface);
        if self.presentation == DialogPresentation::Desktop {
            scene.push_clip_path(path);
        }
        child(scene, body);
        if self.presentation == DialogPresentation::Desktop {
            scene.pop_clip();
        }
        scene.pop_transform();
        if opacity < 1.0 {
            scene.pop_opacity();
        }
        if self.presentation == DialogPresentation::Desktop {
            scene.pop_clip();
        }
    }
}

fn desktop_safe_bounds(viewport: Rect, horizontal: (f64, f64), bottom: f64) -> Rect {
    let left = (viewport.x0 + horizontal.0.max(0.0)).clamp(viewport.x0, viewport.x1);
    let right = (viewport.x1 - horizontal.1.max(0.0)).clamp(left, viewport.x1);
    let bottom = (viewport.y1 - bottom.max(0.0)).clamp(viewport.y0, viewport.y1);
    Rect::new(left, viewport.y0, right, bottom)
}

pub(super) fn flutter_fade_opacity(opacity: f64) -> f32 {
    ((opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0) as f32
}

pub(super) fn flutter_barrier_curve(value: f64) -> f64 {
    if value <= 0.0 || value >= 1.0 {
        return value.clamp(0.0, 1.0);
    }
    let evaluate = |a: f64, b: f64, t: f64| {
        3.0 * a * (1.0 - t) * (1.0 - t) * t + 3.0 * b * (1.0 - t) * t * t + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    loop {
        let midpoint = (low + high) / 2.0;
        let estimate = evaluate(0.25, 0.25, midpoint);
        if (value - estimate).abs() < 0.001 {
            return evaluate(0.1, 1.0, midpoint);
        }
        if estimate < value {
            low = midpoint;
        } else {
            high = midpoint;
        }
    }
}

/// Measured intrinsic heights supplied by the host's retained content tree.
#[derive(Clone, Copy, Debug, Default)]
pub struct DialogChildMetrics {
    pub icon_height: Option<f64>,
    pub title_height: f64,
    pub content_height: f64,
    /// Action area height for `layout` and `paint`. The retained `view` uses
    /// this as the default height of an action without an explicit height.
    pub actions_height: f64,
}

const DIALOG_INSET: f64 = 24.0;

fn dialog_scroll_height(metrics: DialogChildMetrics) -> f64 {
    DIALOG_INSET
        + metrics
            .icon_height
            .map_or(0.0, |height| height.max(0.0) + 16.0)
        + metrics.title_height.max(0.0)
        + 16.0
        + metrics.content_height.max(0.0)
        + DIALOG_INSET
}

#[derive(Clone, Copy, Debug)]
pub struct DialogContentLayout {
    pub scroll_viewport: Rect,
    pub icon: Option<Rect>,
    pub title: Rect,
    pub content: Rect,
    pub actions: Rect,
    pub max_scroll: f64,
}

/// Scrollable icon/title/content with a fixed action area, matching the source
/// `AlertDialog(scrollable: true)` while preserving host-owned content nodes.
#[derive(Clone, Debug, Default)]
pub struct AppMaterialDialog {
    pub semantic_title: String,
    pub scroll_offset: f64,
}

impl AppMaterialDialog {
    pub fn layout(&self, bounds: Rect, metrics: DialogChildMetrics) -> DialogContentLayout {
        let x0 = bounds.x0 + DIALOG_INSET;
        let x1 = (bounds.x1 - DIALOG_INSET).max(x0);
        let actions_height = metrics.actions_height.max(0.0);
        let actions = Rect::new(
            x0,
            (bounds.y1 - actions_height - DIALOG_INSET).max(bounds.y0),
            x1,
            (bounds.y1 - DIALOG_INSET).max(bounds.y0),
        );
        let viewport = Rect::new(bounds.x0, bounds.y0, bounds.x1, actions.y0.max(bounds.y0));
        let icon_height = metrics.icon_height.unwrap_or(0.0).max(0.0);
        let icon_space = if metrics.icon_height.is_some() {
            icon_height + 16.0
        } else {
            0.0
        };
        let total = dialog_scroll_height(metrics);
        let max_scroll = (total - viewport.height()).max(0.0);
        let offset = self.scroll_offset.clamp(0.0, max_scroll);
        let top = bounds.y0 + DIALOG_INSET - offset;
        let icon = metrics
            .icon_height
            .map(|_| Rect::new(x0, top, x1, top + icon_height));
        let title_top = top + icon_space;
        let title = Rect::new(x0, title_top, x1, title_top + metrics.title_height.max(0.0));
        let content_top = title.y1 + 16.0;
        let content = Rect::new(
            x0,
            content_top,
            x1,
            content_top + metrics.content_height.max(0.0),
        );
        DialogContentLayout {
            scroll_viewport: viewport,
            icon,
            title,
            content,
            actions,
            max_scroll,
        }
    }

    pub fn scroll(&mut self, delta: f64, bounds: Rect, metrics: DialogChildMetrics) {
        let max = self.layout(bounds, metrics).max_scroll;
        let visible = self.scroll_offset.clamp(0.0, max);
        self.scroll_offset = (visible + delta).clamp(0.0, max);
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        metrics: DialogChildMetrics,
        content: impl FnOnce(&mut Scene, DialogContentLayout),
        actions: impl FnOnce(&mut Scene, Rect),
    ) {
        let layout = self.layout(bounds, metrics);
        scene.push_clip(layout.scroll_viewport);
        content(scene, layout);
        scene.pop_clip();
        actions(scene, layout.actions);
    }
}

#[derive(Clone)]
pub struct AppMaterialTextInputDialog {
    pub title: String,
    pub label: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub multiline: bool,
    pub max_length: Option<usize>,
    pub obscure_text: bool,
    pub trim_value: bool,
    pub text: String,
    pub error: Option<String>,
}

impl std::fmt::Debug for AppMaterialTextInputDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppMaterialTextInputDialog")
            .field("title", &self.title)
            .field("label", &self.label)
            .field("multiline", &self.multiline)
            .field("max_length", &self.max_length)
            .field("obscure_text", &self.obscure_text)
            .field("trim_value", &self.trim_value)
            .field("has_error", &self.error.is_some())
            .finish_non_exhaustive()
    }
}

// Dart String.trim also strips the byte order mark at either end.
fn trim_dialog_input(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

#[test]
fn dialog_scroll_reverses_from_visible_edge_after_resize() {
    let mut dialog = AppMaterialDialog::default();
    let metrics = DialogChildMetrics {
        content_height: 800.0,
        ..Default::default()
    };
    let small = Rect::new(0.0, 0.0, 480.0, 240.0);
    let tall = Rect::new(0.0, 0.0, 480.0, 620.0);
    dialog.scroll(900.0, small, metrics);
    let edge = dialog.layout(tall, metrics).max_scroll;
    dialog.scroll(-32.0, tall, metrics);
    assert_eq!(dialog.scroll_offset, edge - 32.0);
}

#[test]
fn dialog_trim_matches_dart_and_preserves_untrimmed_input() {
    let mut name = AppMaterialNameDialog::new("新建", "名称", "取消", "确认");
    name.set_text(" \u{feff}\n");
    assert_eq!(name.submit(), None);
    assert_eq!(name.error.as_deref(), Some("名称不能为空"));
    let mut text = AppMaterialTextInputDialog::new("输入", "值");
    let raw = "\u{feff} 甲\u{feff}乙 \u{feff}";
    text.set_text(raw);
    assert_eq!(text.submit().as_deref(), Some("甲\u{feff}乙"));
    text.trim_value = false;
    assert_eq!(text.submit().as_deref(), Some(raw));
}

impl AppMaterialTextInputDialog {
    pub fn new(title: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            label: label.into(),
            confirm_label: "确认".into(),
            cancel_label: "取消".into(),
            multiline: false,
            max_length: None,
            obscure_text: false,
            trim_value: true,
            text: String::new(),
            error: None,
        }
    }

    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = value.into();
        self.error = None;
    }

    pub fn submit(&mut self) -> Option<String> {
        let value = if self.trim_value {
            trim_dialog_input(&self.text)
        } else {
            &self.text
        };
        if value.is_empty() {
            self.error = Some(format!("请填写{}", self.label));
            None
        } else {
            Some(value.to_owned())
        }
    }
}

#[derive(Clone)]
pub struct AppMaterialNameDialog {
    pub title: String,
    pub label: String,
    pub cancel_label: String,
    pub confirm_label: String,
    pub text: String,
    pub error: Option<String>,
}

impl std::fmt::Debug for AppMaterialNameDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppMaterialNameDialog")
            .field("title", &self.title)
            .field("label", &self.label)
            .field("has_error", &self.error.is_some())
            .finish_non_exhaustive()
    }
}

impl AppMaterialNameDialog {
    pub fn new(
        title: impl Into<String>,
        label: impl Into<String>,
        cancel_label: impl Into<String>,
        confirm_label: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            label: label.into(),
            cancel_label: cancel_label.into(),
            confirm_label: confirm_label.into(),
            text: String::new(),
            error: None,
        }
    }

    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = value.into();
        self.error = None;
    }

    pub fn submit(&mut self) -> Option<String> {
        let value = trim_dialog_input(&self.text);
        if value.is_empty() {
            self.error = Some("名称不能为空".into());
            None
        } else {
            Some(value.to_owned())
        }
    }
}

#[test]
fn dialog_and_picker_reverse_with_velocity_and_unmount_only_when_settled() {
    use super::AppFilePickerMotion;
    use std::time::Duration;
    for presentation in [DialogPresentation::Desktop, DialogPresentation::Mobile] {
        let desktop = presentation == DialogPresentation::Desktop;
        let mut modal = show_app_material_dialog(presentation, false, None);
        let mut picker = AppFilePickerMotion::new_for_presentation(desktop, false);
        picker.set_visible(true, false);
        let sample = |modal: &AppMaterialDialogModal, picker: &AppFilePickerMotion| {
            let frame = modal
                .route
                .snapshot(
                    Rect::new(0.0, 0.0, 960.0, 600.0),
                    Size::new(300.0, 180.0),
                    (0.0, 0.0),
                    0.0,
                )
                .unwrap();
            let x = if desktop {
                1.0 + frame.translate_y / 600.0
            } else {
                (frame.scale - 0.8) / 0.2
            };
            assert!((x - picker.spatial()).abs() < 1e-12);
            assert_eq!(flutter_fade_opacity(frame.opacity), picker.opacity());
            assert_eq!(
                modal.route.barrier_progress() as f32,
                picker.barrier_opacity()
            );
            (x, frame.opacity)
        };
        modal.advance(0.07);
        picker.advance(Duration::from_millis(70));
        let before = sample(&modal, &picker);
        assert!(before.1 > before.0);
        modal.dismiss();
        picker.set_visible(false, false);
        assert_eq!(sample(&modal, &picker), before);
        modal.advance(0.001);
        picker.advance(Duration::from_millis(1));
        let next = sample(&modal, &picker);
        assert!(next.0 > before.0 && next.1 > before.1);
        modal.advance(0.32);
        picker.advance(Duration::from_millis(320));
        assert!(sample(&modal, &picker).0 < 0.0);
        assert!(picker.route_mounted() && modal.is_animating());
        assert!(matches!(
            modal.advance(1.0).as_slice(),
            [AppMaterialModalEvent::Closed]
        ));
        picker.advance(Duration::from_secs(1));
        assert!(!picker.route_mounted() && !modal.route.is_mounted());
        assert!(modal.advance(0.01).is_empty());
        picker.set_visible(true, false);
        picker.advance(Duration::from_millis(270));
        assert!(picker.spatial() > 1.0 && picker.is_animating());
        picker.set_visible(false, true);
        assert!(!picker.route_mounted());
    }
}
