//! Behavioral reference: the active FlutterDesign `app_toast.dart`.
//! The public Apache-2.0 revision 9f282bf034600a51b8f2a01bbfef5c231a0c6e96
//! is the earlier baseline. The active checkout also contains later fixes.
use super::geometry::{
    StyledTextMeasure, TextMeasure, ViewportInsets, ellipsize, ellipsize_styled,
};
use crate::motion::{AppMotionSpeed, AppMotionTokens};
use crate::theme::AppDesktopDensity;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::OnceLock,
};
use ui_render::{Affine, Color, Font, Path, Point, Rect, Scene, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AppToastPlacement {
    #[default]
    Bottom,
    TopRight,
    Top,
}

impl AppToastPlacement {
    pub(crate) const TOP_LIMIT: usize = 3;

    pub(crate) fn horizontal_inset(self) -> f64 {
        match self {
            Self::Bottom => 12.0,
            Self::TopRight | Self::Top => 16.0,
        }
    }

    pub(crate) fn max_width(self) -> f64 {
        match self {
            Self::Bottom => 560.0,
            Self::TopRight => 360.0,
            Self::Top => 620.0,
        }
    }

    fn width(self, viewport_width: f64) -> f64 {
        (viewport_width - 2.0 * self.horizontal_inset())
            .max(0.0)
            .min(self.max_width())
    }

    fn visible_count(self, count: usize) -> usize {
        match self {
            Self::Bottom => count,
            Self::TopRight | Self::Top => count.min(Self::TOP_LIMIT),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppToastData {
    pub id: u64,
    pub title: String,
    pub message: String,
    pub placement: AppToastPlacement,
    pub duration: f64,
    pub has_custom_action: bool,
}

#[derive(Clone, Debug)]
pub struct ToastOptions {
    pub title: String,
    pub placement: AppToastPlacement,
    pub duration: f64,
    pub has_custom_action: bool,
}

impl Default for ToastOptions {
    fn default() -> Self {
        Self {
            title: "通知".into(),
            placement: AppToastPlacement::Bottom,
            duration: 5.0,
            has_custom_action: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AppToastController {
    items: Vec<AppToastData>,
    next_id: u64,
}

impl AppToastController {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }
    pub fn items(&self) -> &[AppToastData] {
        &self.items
    }
    pub fn show(&mut self, message: impl Into<String>) -> u64 {
        self.show_with(message, ToastOptions::default())
    }
    pub fn show_with(&mut self, message: impl Into<String>, options: ToastOptions) -> u64 {
        if self.next_id == 0 {
            self.next_id = 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(AppToastData {
            id,
            message: message.into(),
            title: options.title,
            placement: options.placement,
            duration: options.duration,
            has_custom_action: options.has_custom_action,
        });
        id
    }
    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|item| item.id != id);
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// One controller shared by routes within the same app or window root.
#[derive(Clone, Debug, Default)]
pub struct AppToastScope {
    controller: Rc<RefCell<AppToastController>>,
}

impl AppToastScope {
    pub fn new(controller: Rc<RefCell<AppToastController>>) -> Self {
        Self { controller }
    }

    pub fn controller(&self) -> &Rc<RefCell<AppToastController>> {
        &self.controller
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastAction {
    OpenDetail(u64),
    Custom(u64),
    Dismissed(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct ToastColors {
    pub inverse_surface: Color,
    pub on_inverse_surface: Color,
    pub inverse_primary: Color,
    pub shadow: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastDetailIcon {
    Close,
    CopyAll,
}

/// Draw the placement icon using the bundled Flutter Material Icons subset.
pub fn paint_toast_icon(scene: &mut Scene, placement: AppToastPlacement, rect: Rect, color: Color) {
    let character = match placement {
        AppToastPlacement::Bottom => '\u{f234}',
        AppToastPlacement::TopRight => '\u{f0019}',
        AppToastPlacement::Top => '\u{f0272}',
    };
    paint_toast_material_glyph(scene, character, rect, color);
}

/// Draw an icon used by the Toast detail view.
pub fn paint_toast_detail_icon(scene: &mut Scene, icon: ToastDetailIcon, rect: Rect, color: Color) {
    let character = match icon {
        ToastDetailIcon::Close => '\u{f647}',
        ToastDetailIcon::CopyAll => '\u{f673}',
    };
    paint_toast_material_glyph(scene, character, rect, color);
}

fn paint_toast_material_glyph(scene: &mut Scene, character: char, rect: Rect, color: Color) {
    static FONT: OnceLock<Font> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        Font::from_bytes(
            include_bytes!("../../assets/toast/MaterialIcons-Toast.otf").to_vec(),
            0,
        )
        .expect("bundled Toast Material Icons font")
    });
    let glyph = font.glyph_id(character).expect("bundled Toast icon glyph");
    let size = rect.width().min(rect.height()) as f32;
    let origin = rect.center() - (f64::from(size) * 0.5, f64::from(size) * 0.5);
    scene.glyph(
        font,
        glyph,
        Point::new(origin.x, origin.y + f64::from(font.ascent(size))),
        size,
        color,
    );
}

#[derive(Clone, Copy, Debug)]
pub struct ToastLayout {
    pub id: u64,
    pub placement: AppToastPlacement,
    pub rect: Rect,
    pub clip: Rect,
}

#[derive(Clone, Debug)]
struct ToastTile {
    entry: f64,
    spatial: crate::motion::AppMotionEffectController,
    reflow_velocity: f64,
    elapsed: f64,
    exit: f64,
    fade_exit: crate::motion::AppMotionController,
    removing: bool,
    paused: bool,
    detail_open: bool,
    slot: usize,
    extent: f64,
    reflow_from: f64,
    reflow: f64,
    reflow_pending: bool,
    drag: f64,
    drag_settle: Option<DragSettle>,
}

#[derive(Clone, Copy, Debug)]
enum DragSettle {
    Spring {
        target: f64,
        velocity: f64,
    },
    Linear {
        target: f64,
        width: f64,
    },
    Fling {
        width: f64,
        sign: f64,
        start: f64,
        velocity: f64,
        elapsed: f64,
        forward: bool,
    },
}

impl ToastTile {
    fn values(progress: f64) -> crate::motion::AppMotionValues {
        crate::motion::AppMotionValues {
            offset: (progress, 0.0),
            opacity: progress,
            ..Default::default()
        }
    }
    fn new(slot: usize, reduced_motion: bool) -> Self {
        Self {
            spatial: crate::motion::AppMotionEffectController::new(
                Self::values(if reduced_motion { 1.0 } else { 0.0 }),
                reduced_motion,
            ),
            reflow_velocity: 0.0,
            entry: if reduced_motion { 1.0 } else { 0.0 },
            elapsed: 0.0,
            exit: 1.0,
            fade_exit: crate::motion::AppMotionController::new(
                crate::motion::AppMotionTokens::fade_for(crate::motion::AppMotionSpeed::Fast),
                1.0,
                false,
            ),
            removing: false,
            paused: false,
            detail_open: false,
            slot,
            extent: 68.0,
            reflow_from: 0.0,
            reflow: 1.0,
            reflow_pending: false,
            drag: 0.0,
            drag_settle: None,
        }
    }
    fn reflow_offset(&self, reference: bool) -> f64 {
        if reference {
            return self.reflow_from
                * (1. - AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(self.reflow));
        }
        self.reflow_from
    }
}

/// Retained root overlay: each mounted tile owns entry, lifetime and exit state.
#[derive(Clone, Debug, Default)]
pub struct AppToastHost {
    pub(crate) reference_gestures: bool,
    pub(crate) reference_motion: bool,
    tiles: HashMap<u64, ToastTile>,
    pub(crate) desktop_layout: bool,
}

impl AppToastHost {
    pub(crate) const RADIUS: f64 = 24.0;

    pub fn new() -> Self {
        Self::default()
    }

    /// Keep the original Flutter Dismissible fling and linear release for comparisons.
    pub fn with_reference_gestures(mut self) -> Self {
        self.reference_gestures = true;
        self
    }

    /// Match Flutter AppToastHost.referenceMotion using normalized token windows.
    pub fn with_reference_motion(mut self) -> Self {
        self.reference_motion = true;
        self
    }

    /// Select the same desktop type ramp as FlutterDesign's compact AppTheme.
    pub fn with_desktop_layout(mut self, desktop_layout: bool) -> Self {
        self.desktop_layout = desktop_layout;
        self
    }

    pub fn synchronize(&mut self, controller: &AppToastController, reduced_motion: bool) {
        let mut mounted = HashSet::new();
        for placement in [
            AppToastPlacement::Bottom,
            AppToastPlacement::TopRight,
            AppToastPlacement::Top,
        ] {
            let matches: Vec<_> = controller
                .items
                .iter()
                .filter(|item| item.placement == placement)
                .rev()
                .collect();
            let limit = placement.visible_count(matches.len());
            for (slot, item) in matches.into_iter().take(limit).enumerate() {
                mounted.insert(item.id);
                let tile = self
                    .tiles
                    .entry(item.id)
                    .or_insert_with(|| ToastTile::new(slot, reduced_motion));
                if placement == AppToastPlacement::Bottom && tile.slot != slot {
                    if reduced_motion {
                        tile.reflow_from = 0.0;
                        tile.reflow_velocity = 0.0;
                        tile.reflow = 1.0;
                        tile.reflow_pending = false;
                    } else {
                        tile.reflow_from = tile.reflow_offset(self.reference_motion)
                            + (slot as f64 - tile.slot as f64) * (tile.extent + 8.0);
                        tile.reflow = 0.0;
                        tile.reflow_pending = true;
                    }
                }
                tile.slot = slot;
            }
        }
        self.tiles.retain(|id, _| mounted.contains(id));
    }

    pub fn advance(
        &mut self,
        controller: &mut AppToastController,
        seconds: f64,
        reduced_motion: bool,
    ) -> Vec<ToastAction> {
        self.synchronize(controller, reduced_motion);
        let dt = seconds.max(0.0);
        let entry_window = AppMotionTokens::DEFAULT_SPATIAL_DURATION.as_secs_f64();
        let mut removed = Vec::new();
        for item in controller.items.iter() {
            let Some(tile) = self.tiles.get_mut(&item.id) else {
                continue;
            };
            if let Some(mut settle) = tile.drag_settle.take() {
                let (complete, dismiss) = match &mut settle {
                    DragSettle::Spring { target, velocity } => {
                        let speed = crate::motion::AppMotionSpeed::Standard;
                        (tile.drag, *velocity) = crate::motion::sample_spring(
                            tile.drag,
                            *target,
                            *velocity,
                            speed.spatial_stiffness(),
                            speed.spatial_damping_ratio(),
                            dt,
                        );
                        let settled = reduced_motion
                            || ((tile.drag - *target).abs()
                                <= crate::motion::MOTION_DISTANCE_EPSILON
                                && velocity.abs() <= crate::motion::MOTION_VELOCITY_EPSILON);
                        if settled {
                            tile.drag = *target;
                        }
                        (settled, *target != 0.0)
                    }
                    DragSettle::Linear { target, width } => {
                        let step = *width * dt / 0.18;
                        let difference = *target - tile.drag;
                        if difference.abs() <= step {
                            tile.drag = *target;
                            (true, *target != 0.0)
                        } else {
                            tile.drag += step * difference.signum();
                            (false, false)
                        }
                    }
                    DragSettle::Fling {
                        width,
                        sign,
                        start,
                        velocity,
                        elapsed,
                        forward,
                    } => {
                        *elapsed += dt;
                        let target = if *forward { 1.01 } else { -0.01 };
                        let rate = -500.0_f64.sqrt();
                        let displacement = *start - target;
                        let position = target
                            + (displacement + (*velocity - rate * displacement) * *elapsed)
                                * (rate * *elapsed).exp();
                        tile.drag = *sign * *width * position.clamp(0.0, 1.0);
                        ((position - target).abs() < 0.01, *forward)
                    }
                };
                if complete && dismiss {
                    removed.push(item.id);
                    continue;
                }
                if !complete {
                    tile.drag_settle = Some(settle);
                }
            }
            let remaining = (item.duration - tile.elapsed).max(0.0);
            let entry_dt = if !tile.paused && !tile.removing {
                dt.min(remaining)
            } else {
                dt
            };
            tile.spatial.set_reduce_motion(reduced_motion);
            if !tile.removing && !self.reference_motion {
                if tile.spatial.target().offset.0 != 1.0 {
                    tile.spatial
                        .animate_to(ToastTile::values(1.0), None, None, None);
                }
                tile.spatial
                    .advance(std::time::Duration::from_secs_f64(entry_dt));
            }
            if reduced_motion {
                tile.entry = 1.0;
                tile.reflow_from = 0.0;
                tile.reflow_velocity = 0.0;
                tile.reflow = 1.0;
                tile.reflow_pending = false;
            } else {
                if !tile.removing {
                    tile.entry = if self.reference_motion {
                        (tile.entry + entry_dt / entry_window).min(1.0)
                    } else {
                        tile.spatial.value().paint_opacity()
                    };
                }
                if tile.reflow_pending {
                    tile.reflow_pending = false;
                } else if self.reference_motion {
                    tile.reflow = (tile.reflow + dt / entry_window).min(1.);
                } else {
                    let speed = crate::motion::AppMotionSpeed::Standard;
                    (tile.reflow_from, tile.reflow_velocity) = crate::motion::sample_spring(
                        tile.reflow_from,
                        0.0,
                        tile.reflow_velocity,
                        speed.spatial_stiffness(),
                        speed.spatial_damping_ratio(),
                        dt,
                    );
                    if tile.reflow_from.abs() <= crate::motion::MOTION_DISTANCE_EPSILON
                        && tile.reflow_velocity.abs() <= crate::motion::MOTION_VELOCITY_EPSILON
                    {
                        tile.reflow_from = 0.0;
                        tile.reflow_velocity = 0.0;
                        tile.reflow = 1.0;
                    }
                }
            }
            let mut exit_dt = if tile.removing { dt } else { 0.0 };
            if !tile.paused && !tile.removing {
                tile.elapsed += dt;
                if tile.elapsed >= item.duration {
                    tile.removing = true;
                    exit_dt = (dt - remaining).max(0.0);
                }
            }
            if tile.removing {
                if reduced_motion {
                    removed.push(item.id);
                } else if item.placement == AppToastPlacement::TopRight {
                    let finished = if self.reference_motion {
                        // The corner entry continues while its separate fade reverses.
                        tile.entry = (tile.entry + exit_dt / entry_window).min(1.);
                        let window = AppMotionSpeed::Fast.fade_duration().as_secs_f64();
                        tile.exit = (tile.exit - exit_dt / window).max(0.0);
                        tile.exit == 0.0
                    } else {
                        let delta = std::time::Duration::from_secs_f64(exit_dt);
                        tile.spatial.advance(delta);
                        tile.entry = tile.spatial.value().paint_opacity();
                        if !tile.fade_exit.is_animating() {
                            tile.fade_exit.animate_to(0.0);
                        }
                        tile.exit = tile.fade_exit.advance(delta).value.clamp(0.0, 1.0);
                        !tile.fade_exit.is_animating()
                    };
                    if finished {
                        removed.push(item.id);
                    }
                } else {
                    let finished = if self.reference_motion {
                        tile.entry = (tile.entry - exit_dt / entry_window).max(0.0);
                        tile.entry == 0.0
                    } else {
                        if tile.spatial.target().offset.0 != 0.0 {
                            tile.spatial
                                .animate_to(ToastTile::values(0.0), None, None, None);
                        }
                        tile.spatial
                            .advance(std::time::Duration::from_secs_f64(exit_dt));
                        tile.entry = tile.spatial.value().paint_opacity();
                        !tile.spatial.is_animating()
                    };
                    if finished {
                        removed.push(item.id);
                    }
                }
            }
        }
        for id in &removed {
            controller.dismiss(*id);
        }
        self.synchronize(controller, reduced_motion);
        removed.into_iter().map(ToastAction::Dismissed).collect()
    }

    /// An exiting tile can still be painted but must not accept actions or focus.
    pub fn is_interactive(&self, id: u64) -> bool {
        self.tiles
            .get(&id)
            .is_some_and(|tile| !tile.removing && !tile.detail_open)
    }

    pub fn activate(&mut self, controller: &AppToastController, id: u64) -> Option<ToastAction> {
        let item = controller.items.iter().find(|item| item.id == id)?;
        let tile = self.tiles.get_mut(&id)?;
        if tile.removing || tile.detail_open {
            return None;
        }
        tile.paused = true;
        if item.has_custom_action {
            Some(ToastAction::Custom(id))
        } else {
            tile.detail_open = true;
            Some(ToastAction::OpenDetail(id))
        }
    }

    pub fn resume(&mut self, id: u64) {
        if let Some(tile) = self.tiles.get_mut(&id) {
            tile.paused = false;
            tile.detail_open = false;
        }
    }

    /// Start-to-end displacement; `rtl` flips the allowed physical direction.
    pub fn drag(&mut self, id: u64, distance: f64, rtl: bool) {
        if let Some(tile) = self.tiles.get_mut(&id) {
            if tile.removing || tile.detail_open {
                return;
            }
            tile.drag_settle = None;
            tile.drag = if rtl {
                distance.min(0.0)
            } else {
                distance.max(0.0)
            };
        }
    }

    pub fn end_drag(
        &mut self,
        controller: &mut AppToastController,
        id: u64,
        width: f64,
    ) -> Option<ToastAction> {
        self.end_drag_with_velocity(controller, id, width, 0.0, 0.0)
    }

    /// Release a gesture with its physical horizontal and vertical velocity in dp/s.
    pub fn end_drag_with_velocity(
        &mut self,
        controller: &mut AppToastController,
        id: u64,
        width: f64,
        velocity_x: f64,
        velocity_y: f64,
    ) -> Option<ToastAction> {
        let tile = self.tiles.get_mut(&id)?;
        if tile.removing || tile.detail_open {
            return None;
        }
        if width <= 0.0 {
            tile.drag = 0.0;
            tile.drag_settle = None;
            return None;
        }
        tile.drag = tile.drag.clamp(-width, width);
        if tile.drag.abs() >= width {
            controller.dismiss(id);
            self.tiles.remove(&id);
            Some(ToastAction::Dismissed(id))
        } else {
            let fling = tile.drag != 0.0
                && velocity_x.abs() >= 700.0
                && velocity_x.abs() - velocity_y.abs() >= 400.0;
            if !self.reference_gestures {
                let dismiss = if fling {
                    velocity_x.signum() == tile.drag.signum()
                } else {
                    tile.drag.abs() > width * 0.4
                };
                tile.drag_settle = Some(DragSettle::Spring {
                    target: if dismiss {
                        width * tile.drag.signum()
                    } else {
                        0.0
                    },
                    velocity: velocity_x,
                });
                return None;
            }
            if fling {
                let forward = velocity_x.signum() == tile.drag.signum();
                tile.drag_settle = Some(DragSettle::Fling {
                    width,
                    sign: tile.drag.signum(),
                    start: tile.drag.abs() / width,
                    velocity: velocity_x.abs() / 300.0 * if forward { 1.0 } else { -1.0 },
                    elapsed: 0.0,
                    forward,
                });
                return None;
            }
            let target = if tile.drag.abs() > width * 0.4 {
                width * tile.drag.signum()
            } else {
                0.0
            };
            tile.drag_settle = Some(DragSettle::Linear { target, width });
            None
        }
    }

    /// Return a cancelled pointer gesture to its original position.
    pub fn cancel_drag(&mut self, id: u64, width: f64) {
        if let Some(tile) = self.tiles.get_mut(&id) {
            if width > 0.0 && tile.drag != 0.0 {
                tile.drag_settle = Some(if self.reference_gestures {
                    DragSettle::Linear { target: 0.0, width }
                } else {
                    DragSettle::Spring {
                        target: 0.0,
                        velocity: 0.0,
                    }
                });
            } else {
                tile.drag = 0.0;
                tile.drag_settle = None;
            }
        }
    }

    pub fn set_extent(&mut self, id: u64, height: f64) {
        if let Some(tile) = self.tiles.get_mut(&id) {
            tile.extent = height.max(68.0);
        }
    }

    /// Measure each mounted surface using the same text metrics as its paint pass.
    pub fn measure_extents(
        &mut self,
        controller: &AppToastController,
        viewport: Rect,
        measure: &mut TextMeasure<'_>,
    ) {
        self.measure_extents_styled(controller, viewport, 1.0, &mut |text, style| {
            measure(text, style.size)
        });
    }

    pub fn measure_extents_styled(
        &mut self,
        controller: &AppToastController,
        viewport: Rect,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let (title_style, body_style) = toast_text_styles(self.desktop_layout, text_scale);
        for item in &controller.items {
            let Some(tile) = self.tiles.get_mut(&item.id) else {
                continue;
            };
            let width = (item.placement.width(viewport.width()) - 72.0).max(0.0);
            let title = ellipsize_styled(&item.title, width, title_style, measure);
            let lines = two_lines_styled(&item.message, width, body_style, measure);
            let title_height = measure(&title, title_style).height;
            let line_height = measure("Ag", body_style).height;
            // The 1 dp decoration border contributes padding to Flutter's Container.
            let content_height = title_height + 2.0 + line_height * lines.len() as f64;
            tile.extent = (14.0 + content_height.max(22.0) + 17.0).max(68.0);
        }
    }

    pub fn layout(
        &self,
        controller: &AppToastController,
        viewport: Rect,
        insets: ViewportInsets,
    ) -> Vec<ToastLayout> {
        let mut layouts = Vec::new();
        for placement in [
            AppToastPlacement::Bottom,
            AppToastPlacement::TopRight,
            AppToastPlacement::Top,
        ] {
            let matches: Vec<_> = controller
                .items
                .iter()
                .filter(|item| item.placement == placement)
                .rev()
                .collect();
            let limit = placement.visible_count(matches.len());
            let width = placement.width(viewport.width());
            let left = if placement == AppToastPlacement::TopRight {
                viewport.x1 - placement.horizontal_inset() - width
            } else {
                (viewport.x0 + viewport.x1 - width) / 2.0
            };
            let anchor = if placement == AppToastPlacement::Bottom {
                viewport.y1 - insets.bottom - 20.0
            } else {
                viewport.y0 + insets.top + 16.0
            };
            let clip = if placement == AppToastPlacement::Bottom {
                let total_height = matches
                    .iter()
                    .filter_map(|item| self.tiles.get(&item.id))
                    .map(|tile| tile.extent + 8.0)
                    .sum::<f64>();
                let list_height = (total_height - 8.0).clamp(0.0, 246.0);
                Rect::new(left, anchor - list_height, left + width, anchor)
            } else {
                viewport
            };
            let mut offset = 0.0;
            for item in matches.into_iter().take(limit) {
                let Some(tile) = self.tiles.get(&item.id) else {
                    continue;
                };
                let y = if placement == AppToastPlacement::Bottom {
                    anchor - offset - tile.extent
                } else {
                    anchor + offset
                };
                let rect = Rect::new(left, y, left + width, y + tile.extent);
                if rect.y1 >= clip.y0 && rect.y0 <= clip.y1 {
                    layouts.push(ToastLayout {
                        id: item.id,
                        placement,
                        rect,
                        clip,
                    });
                }
                offset += tile.extent + 8.0;
            }
        }
        layouts
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        controller: &AppToastController,
        layout: ToastLayout,
        colors: ToastColors,
        rtl: bool,
        measure: &mut TextMeasure<'_>,
        icon: &mut dyn FnMut(&mut Scene, AppToastPlacement, Rect, Color),
    ) {
        self.paint_styled(
            scene,
            controller,
            layout,
            colors,
            rtl,
            1.0,
            &mut |text, style| measure(text, style.size),
            icon,
        );
    }

    pub fn paint_styled(
        &self,
        scene: &mut Scene,
        controller: &AppToastController,
        layout: ToastLayout,
        colors: ToastColors,
        rtl: bool,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
        icon: &mut dyn FnMut(&mut Scene, AppToastPlacement, Rect, Color),
    ) {
        let Some(item) = controller.items.iter().find(|item| item.id == layout.id) else {
            return;
        };
        let Some(tile) = self.tiles.get(&layout.id) else {
            return;
        };
        if tile.detail_open {
            return;
        }
        let entry = if self.reference_motion {
            AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(tile.entry)
        } else {
            tile.spatial.value().offset.0
        };
        let opacity = if self.reference_motion {
            let fade = AppMotionTokens::fade_for(AppMotionSpeed::Standard)
                .curve
                .transform(tile.entry);
            let exit = AppMotionTokens::fade_for(AppMotionSpeed::Fast)
                .curve
                .transform(tile.exit);
            (fade * exit).clamp(0., 1.)
        } else {
            tile.spatial.value().paint_opacity() * tile.exit
        };
        // RenderOpacity records an 8-bit layer alpha before rasterization.
        let opacity = (opacity * 255.).round() / 255.;
        if opacity <= 0.0 {
            return;
        }
        // Flutter records each scroll child at its own paint origin. Build
        // the transform before rounding device coordinates to f32.
        let rect = Rect::from_origin_size(Point::ZERO, layout.rect.size());
        let spatial = entry;
        let scale = match item.placement {
            AppToastPlacement::Bottom => 0.70 + 0.30 * spatial,
            AppToastPlacement::TopRight => 1.0 + 0.12 * (1.0 - spatial),
            AppToastPlacement::Top => 1.0,
        };
        let (anchor_x, anchor_y) = match item.placement {
            AppToastPlacement::Bottom => ((rect.x0 + rect.x1) / 2.0, rect.y1),
            AppToastPlacement::TopRight => (rect.x1, rect.y0),
            AppToastPlacement::Top => ((rect.x0 + rect.x1) / 2.0, rect.y0),
        };
        if item.placement == AppToastPlacement::Bottom {
            scene.push_clip_path(Path::rounded_rect(layout.clip, Self::RADIUS));
        } else {
            scene.push_clip(layout.clip);
        }
        let shadow_sigma = 18.0_f64 * 0.57735 + 0.5;
        let fading = opacity < 1.0;
        let dy = if item.placement == AppToastPlacement::Bottom {
            tile.reflow_offset(self.reference_motion)
        } else {
            0.0
        };
        let transform = Affine::new([
            scale,
            0.0,
            0.0,
            scale,
            layout.rect.x0 + anchor_x * (1.0 - scale) + tile.drag,
            layout.rect.y0 + anchor_y * (1.0 - scale) + dy,
        ]);
        let shadow = Rect::new(rect.x0, rect.y0 + 6., rect.x1, rect.y1 + 6.);
        if fading {
            // Clip the composited tile once, including its three-sigma blur.
            let blurred = shadow.inflate(3. * shadow_sigma, 3. * shadow_sigma);
            let bounds = transform
                .transform_rect_bbox(rect.union(blurred))
                .intersect(layout.clip);
            scene.push_opacity_with_bounds(opacity as f32, bounds);
        }
        scene.push_transform(transform);
        if item.placement == AppToastPlacement::Top {
            let reveal = entry.max(0.001) * rect.width();
            scene.push_clip(Rect::new(
                (rect.x0 + rect.x1 - reveal) / 2.0,
                rect.y0,
                (rect.x0 + rect.x1 + reveal) / 2.0,
                rect.y1,
            ));
        }
        // Flutter Paint stores the complement in f32 before the engine restores alpha.
        // https://github.com/flutter/flutter/blob/cf636b1dfb818dd6a3ff16e390e93b1a036969c8/engine/src/flutter/lib/ui/painting/paint.cc#L57-L70
        let shadow_alpha = 1.0_f32 - (1.0_f64 - 0.14) as f32;
        scene.shadow(
            shadow,
            Self::RADIUS as f32,
            shadow_sigma as f32,
            colors.shadow.with_alpha(shadow_alpha),
        );
        scene.fill_rounded_rect(rect, Self::RADIUS, colors.inverse_surface);
        scene.fill_rounded_rect_border(
            rect,
            Self::RADIUS,
            1.0,
            colors.on_inverse_surface.with_alpha(0.10),
        );
        scene.push_clip_path(Path::rounded_rect(rect, Self::RADIUS));
        icon(
            scene,
            item.placement,
            Rect::new(
                rect.x0 + 19.0,
                rect.y0 + 14.0,
                rect.x0 + 41.0,
                rect.y0 + 36.0,
            ),
            colors.inverse_primary,
        );
        let x = rect.x0 + 53.0;
        let width = (rect.x1 - 19.0 - x).max(0.0);
        let (title_style, body_style) = toast_text_styles(self.desktop_layout, text_scale);
        let title = ellipsize_styled(&item.title, width, title_style, measure);
        let title_size = measure(&title, title_style);
        let lines = two_lines_styled(&item.message, width, body_style, measure);
        let line_height = measure("Ag", body_style).height;
        let fade = ((tile.entry - 0.12) / 0.88).clamp(0.0, 1.0);
        let text_entry = if self.reference_motion {
            AppMotionTokens::fade_for(AppMotionSpeed::Standard)
                .curve
                .transform(fade)
        } else {
            fade
        };
        let rotating_text = item.placement == AppToastPlacement::TopRight
            && (text_entry < 1.0 || (!self.reference_motion && spatial != 1.0));
        if rotating_text {
            let turn = if self.reference_motion {
                text_entry
            } else {
                spatial
            };
            let angle = 10.0_f64.to_radians() * (1.0 - turn);
            let ox = x;
            let oy =
                rect.y0 + 14.0 + (title_size.height + 2.0 + line_height * lines.len() as f64) / 2.0;
            let (sin, cos) = angle.sin_cos();
            scene.push_opacity(((text_entry * 255.).round() / 255.) as f32);
            scene.push_transform(Affine::new([
                cos,
                sin,
                -sin,
                cos,
                ox - cos * ox + sin * oy,
                oy - sin * ox - cos * oy,
            ]));
        }
        scene.styled_text_with_platform_proportional_leading(
            Point::new(x, rect.y0 + 14.0),
            &title,
            title_style,
            colors.on_inverse_surface,
        );
        // Flutter encodes TextStyle.color as an ARGB32 value in the paragraph builder.
        let [r, g, b, a] = colors.on_inverse_surface.with_alpha(0.92).to_rgba8();
        let body_color = Color::rgba(r, g, b, a);
        for (index, line) in lines.iter().enumerate() {
            scene.styled_text_with_platform_proportional_leading(
                Point::new(
                    x,
                    rect.y0 + 16.0 + title_size.height + index as f64 * line_height,
                ),
                line,
                body_style,
                body_color,
            );
        }
        if rotating_text {
            scene.pop_transform();
            scene.pop_opacity();
        }
        let progress = if item.duration <= 0.0 {
            0.0
        } else {
            (1.0 - tile.elapsed / item.duration).clamp(0.0, 1.0)
        };
        let progress_width = (rect.width() - 2.0).max(0.0) * progress;
        let start = if rtl {
            rect.x1 - 1.0 - progress_width
        } else {
            rect.x0 + 1.0
        };
        // Preserve Flutter's rectangle coverage at fractional positions during the morph.
        scene.fill_rounded_rect(
            Rect::new(start, rect.y1 - 3.0, start + progress_width, rect.y1 - 1.0),
            0.0,
            colors.inverse_primary,
        );
        scene.pop_clip();
        if item.placement == AppToastPlacement::Top {
            scene.pop_clip();
        }
        scene.pop_transform();
        if fading {
            scene.pop_opacity();
        }
        scene.pop_clip();
    }
}

fn toast_text_styles(desktop_layout: bool, scale: f32) -> (TextStyle, TextStyle) {
    let (size, line_height) = if desktop_layout {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    (
        TextStyle {
            size: size * scale,
            weight: 700.0,
            letter_spacing: if desktop_layout { 0.0 } else { 0.1 },
            line_height: Some(line_height / size),
        },
        TextStyle {
            size: size * scale,
            weight: 400.0,
            letter_spacing: if desktop_layout { 0.0 } else { 0.25 },
            line_height: Some(line_height / size),
        },
    )
}

fn two_lines_styled(
    text: &str,
    width: f64,
    style: TextStyle,
    measure: &mut StyledTextMeasure<'_>,
) -> Vec<String> {
    two_lines(text, width, style.size, &mut |text, _| measure(text, style))
}

pub(super) fn two_lines(
    text: &str,
    width: f64,
    font_size: f32,
    measure: &mut TextMeasure<'_>,
) -> Vec<String> {
    let mut first = String::new();
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            return vec![
                first,
                ellipsize(&text[index + ch.len_utf8()..], width, font_size, measure),
            ];
        }
        first.push(ch);
        if measure(&first, font_size).width > width {
            first.pop();
            if first.is_empty() {
                return vec![ellipsize(text, width, font_size, measure)];
            }
            return vec![first, ellipsize(&text[index..], width, font_size, measure)];
        }
    }
    vec![first]
}

#[cfg(test)]
mod acceptance {
    use super::*;

    #[test]
    fn toast_release_preserves_velocity_and_honors_reduced_motion() {
        let mut controller = AppToastController::new();
        let id = controller.show("通知");
        let mut host = AppToastHost::new();
        host.synchronize(&controller, false);
        host.drag(id, 25.0, false);
        host.end_drag_with_velocity(&mut controller, id, 100.0, 400.0, 0.0);
        host.advance(&mut controller, 0.008, false);
        assert!(host.tiles[&id].drag > 25.0);
        host.advance(&mut controller, 1.5, false);
        assert_eq!(host.tiles[&id].drag, 0.0);
        host.drag(id, -60.0, true);
        host.end_drag(&mut controller, id, 100.0);
        assert_eq!(
            host.advance(&mut controller, 0.0, true),
            vec![ToastAction::Dismissed(id)]
        );
    }

    #[test]
    fn toast_expiry_retargets_entry_and_waits_for_settlement() {
        let mut controller = AppToastController::new();
        let id = controller.show_with(
            "short",
            ToastOptions {
                duration: 0.07,
                ..Default::default()
            },
        );
        let mut host = AppToastHost::new();
        host.synchronize(&controller, false);
        host.advance(&mut controller, 0.07, false);
        let before = host.tiles[&id].spatial.value().offset.0;
        assert!(host.tiles[&id].removing);
        assert!(!host.is_interactive(id));
        assert_eq!(host.end_drag(&mut controller, id, 360.0), None);
        host.advance(&mut controller, 0.004, false);
        assert!(host.tiles[&id].spatial.value().offset.0 > before);
        host.advance(&mut controller, 0.316, false);
        assert!(host.tiles[&id].spatial.is_animating());
        assert_eq!(
            host.advance(&mut controller, 1.0, false),
            vec![ToastAction::Dismissed(id)]
        );

        let corner = controller.show_with(
            "corner",
            ToastOptions {
                duration: 0.5,
                placement: AppToastPlacement::TopRight,
                ..Default::default()
            },
        );
        host.synchronize(&controller, false);
        host.advance(&mut controller, 0.55, false);
        let opacity = host.tiles[&corner].exit;
        assert!(opacity > 0.0 && opacity < 0.5);
        assert_eq!(
            host.advance(&mut controller, 0.0, true),
            vec![ToastAction::Dismissed(corner)]
        );
    }

    #[test]
    fn toast_lifecycle_and_gestures_match_source_contract() {
        let mut stack = AppToastController::new();
        let first = stack.show("first");
        let mut stack_host = AppToastHost::new();
        stack_host.synchronize(&stack, false);
        stack_host.set_extent(first, 73.0);
        stack_host.advance(&mut stack, 0.32, false);
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let visual_y = |host: &AppToastHost, controller: &AppToastController| {
            let item = host
                .layout(controller, viewport, ViewportInsets::default())
                .into_iter()
                .find(|item| item.id == first)
                .unwrap();
            item.rect.y0 + host.tiles[&first].reflow_offset(host.reference_motion)
        };
        let before = visual_y(&stack_host, &stack);
        let second = stack.show("second");
        stack_host.synchronize(&stack, false);
        stack_host.set_extent(second, 73.0);
        stack_host.advance(&mut stack, 0.016, false);
        assert!(
            (visual_y(&stack_host, &stack) - before).abs() < 1e-9,
            "new stack must keep the old toast at its previous first-frame position"
        );
        stack_host.advance(&mut stack, 0.11, false);
        let halfway = visual_y(&stack_host, &stack);
        stack_host.advance(&mut stack, 1.5, false);
        let settled = visual_y(&stack_host, &stack);
        assert!(settled < halfway && halfway < before);
        assert_eq!(stack_host.tiles[&first].reflow, 1.0);

        for placement in [
            AppToastPlacement::Bottom,
            AppToastPlacement::TopRight,
            AppToastPlacement::Top,
        ] {
            let mut controller = AppToastController::new();
            let id = controller.show_with(
                "message",
                ToastOptions {
                    placement,
                    duration: 1.0,
                    ..ToastOptions::default()
                },
            );
            let mut host = AppToastHost::new()
                .with_reference_gestures()
                .with_reference_motion();
            host.synchronize(&controller, false);
            host.advance(&mut controller, 0.325, false);
            assert!((host.tiles[&id].entry - 0.5).abs() < 1e-9);
            host.advance(&mut controller, 0.675, false);
            assert!(host.tiles[&id].removing);
            let exit = if placement == AppToastPlacement::TopRight {
                0.20
            } else {
                0.65
            };
            host.advance(&mut controller, exit / 2.0, false);
            assert_eq!(controller.items().len(), 1);
            assert_eq!(
                host.advance(&mut controller, exit / 2.0 + 1e-6, false),
                vec![ToastAction::Dismissed(id)]
            );

            let id = controller.show_with(
                "message",
                ToastOptions {
                    placement,
                    ..ToastOptions::default()
                },
            );
            host.synchronize(&controller, false);
            host.drag(id, 39.0, false);
            assert_eq!(host.end_drag(&mut controller, id, 100.0), None);
            host.advance(&mut controller, 0.0351, false);
            assert!((host.tiles[&id].drag - 19.5).abs() < 1e-9);
            host.advance(&mut controller, 0.036, false);
            assert_eq!(host.tiles[&id].drag, 0.0);
            host.drag(id, -80.0, false);
            assert_eq!(host.tiles[&id].drag, 0.0);
            host.drag(id, 60.0, false);
            assert_eq!(host.end_drag(&mut controller, id, 100.0), None);
            host.advance(&mut controller, 0.036, false);
            assert!((host.tiles[&id].drag - 80.0).abs() < 1e-9);
            assert_eq!(
                host.advance(&mut controller, 0.0361, false),
                vec![ToastAction::Dismissed(id)]
            );

            let id = controller.show_with(
                "message",
                ToastOptions {
                    placement,
                    ..ToastOptions::default()
                },
            );
            host.synchronize(&controller, true);
            host.drag(id, -60.0, true);
            host.end_drag(&mut controller, id, 100.0);
            assert!(host.advance(&mut controller, 0.036, true).is_empty());
            assert!((host.tiles[&id].drag + 80.0).abs() < 1e-9);
            assert_eq!(
                host.advance(&mut controller, 0.0361, true),
                vec![ToastAction::Dismissed(id)]
            );
        }

        let mut controller = AppToastController::new();
        let id = controller.show("fling");
        let mut host = AppToastHost::new()
            .with_reference_gestures()
            .with_reference_motion();
        host.synchronize(&controller, false);
        host.drag(id, 20.0, false);
        host.end_drag_with_velocity(&mut controller, id, 100.0, 900.0, 0.0);
        assert_eq!(
            host.advance(&mut controller, 0.4, false),
            vec![ToastAction::Dismissed(id)]
        );
        let id = controller.show("reverse fling");
        host.synchronize(&controller, false);
        host.drag(id, 60.0, false);
        host.end_drag_with_velocity(&mut controller, id, 100.0, -900.0, 0.0);
        assert!(host.advance(&mut controller, 0.4, false).is_empty());
        assert_eq!(host.tiles[&id].drag, 0.0);
        controller.clear();

        let short = controller.show("short");
        let long =
            controller.show("A message which wraps across two lines in this narrow viewport");
        host.synchronize(&controller, false);
        host.measure_extents(
            &controller,
            Rect::new(0.0, 0.0, 200.0, 600.0),
            &mut |text, _| ui_render::Size::new(text.chars().count() as f64 * 7.0, 20.0),
        );
        // The Flutter container includes its 1 dp border at both vertical edges.
        assert_eq!(host.tiles[&short].extent, 73.0);
        assert_eq!(host.tiles[&long].extent, 93.0);
        controller.clear();

        let id = controller.show_with(
            "short",
            ToastOptions {
                duration: 0.1,
                ..ToastOptions::default()
            },
        );
        host.synchronize(&controller, false);
        host.advance(&mut controller, 0.15, false);
        assert!((host.tiles[&id].entry - 0.05 / 0.65).abs() < 1e-9);
        assert_eq!(host.activate(&controller, id), None);

        let id = controller.show("paused");
        host.synchronize(&controller, false);
        host.advance(&mut controller, 1.0, false);
        assert_eq!(
            host.activate(&controller, id),
            Some(ToastAction::OpenDetail(id))
        );
        host.advance(&mut controller, 10.0, false);
        assert!((host.tiles[&id].elapsed - 1.0).abs() < 1e-9);
        host.resume(id);
        assert_eq!(
            host.advance(&mut controller, 4.66, false),
            vec![ToastAction::Dismissed(id)]
        );
    }
}
