use super::controller::AppTabbedWorkspaceController;
use super::model::*;
use crate::motion::{AppMotionCurve, AppMotionEffectController, AppMotionValues};
use std::collections::HashMap;
use std::time::Duration;
use ui_render::{Affine, Color, Point, Rect, Scene, Size};

pub type WorkspaceTextMeasure<'a> = dyn FnMut(&str, f32) -> Size + 'a;

#[derive(Clone, Copy, Debug)]
pub struct WorkspaceTabBarColors {
    pub bar_background: Color,
    pub selected_surface: Color,
    pub selected_foreground: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceTabIcon {
    Tab,
    TearOff,
    Close,
    Add,
}

#[derive(Clone, Debug)]
pub struct WorkspaceTabGeometry {
    pub identity: AppWorkspaceTabIdentity,
    pub rect: Rect,
    pub content: Rect,
    pub close: Rect,
    pub tear_off: Option<Rect>,
}

#[derive(Clone, Debug)]
pub struct WorkspaceTabBarLayout {
    pub bar: Rect,
    pub viewport: Rect,
    pub new_tab: Rect,
    pub tabs: Vec<WorkspaceTabGeometry>,
    pub max_scroll: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceTabSemantics {
    pub identity: AppWorkspaceTabIdentity,
    pub label: String,
    pub selected: bool,
    pub has_unsaved_changes: bool,
    pub can_tear_off: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceTabBarHit {
    Select(AppWorkspaceTabIdentity),
    Close(AppWorkspaceTabIdentity),
    TearOff(AppWorkspaceTabIdentity),
    NewTab,
}

#[derive(Clone, Debug)]
pub enum WorkspaceTabBarOutput<T> {
    Selected(AppWorkspaceTabIdentity),
    Close(WorkspaceUpdate<T>),
    TearOff(AppWorkspaceTabIdentity),
    NewTab,
    Reordered(AppWorkspaceReorderReceipt),
}

#[derive(Clone, Debug)]
struct Drag {
    pointer: u64,
    identity: AppWorkspaceTabIdentity,
    start: Point,
    current: Point,
    original_count: usize,
    start_scroll: f64,
    started: bool,
}

#[derive(Clone, Debug)]
struct DropMotion {
    identity: AppWorkspaceTabIdentity,
    controller: AppMotionEffectController,
    proxy: Option<ReorderProxy>,
}

#[derive(Clone, Debug)]
struct ReorderProxy {
    remaining: Duration,
    offset: Point,
    reference: bool,
}

/// The host retains its controller and session-backed child trees; the bar
/// emits intents and never owns a parallel copy of the tab model.
#[derive(Clone, Debug)]
pub struct AppWorkspaceTabBar {
    pub allow_tear_off: bool,
    pub text_scale: f64,
    pub scroll_offset: f64,
    title_overrides: HashMap<AppWorkspaceTabIdentity, String>,
    drag: Option<Drag>,
    drop_motion: Option<DropMotion>,
}

impl Default for AppWorkspaceTabBar {
    fn default() -> Self {
        Self {
            allow_tear_off: false,
            text_scale: 1.0,
            scroll_offset: 0.0,
            title_overrides: HashMap::new(),
            drag: None,
            drop_motion: None,
        }
    }
}

impl AppWorkspaceTabBar {
    pub(crate) const TAB_SPACING: f64 = 4.0;
    pub(crate) const NEW_TAB_WIDTH: f64 = 38.0;
    pub(crate) const MIN_TAB_WIDTH: f64 = 100.0;
    pub(crate) const MAX_TAB_WIDTH: f64 = 240.0;
    pub(crate) const TITLE_SIZE: f64 = 14.0;

    /// 松手后从代理位置回到重排后的标签位置。
    pub fn start_drop_animation(&mut self, identity: AppWorkspaceTabIdentity, offset: Point) {
        // Direct manipulation starts a fresh trajectory at the release position.
        let mut controller = AppMotionEffectController::new(
            AppMotionValues {
                offset: (offset.x, offset.y),
                ..Default::default()
            },
            false,
        );
        controller.animate_to(AppMotionValues::default(), None, None, None);
        self.drop_motion = controller.is_animating().then_some(DropMotion {
            identity,
            controller,
            proxy: None,
        });
    }

    pub(crate) const PROXY_DURATION: Duration = Duration::from_millis(250);

    /// ReorderableList reverses its current lift progress. The Expressive
    /// vertical spring belongs to the item and outlives the floating proxy.
    pub fn release_reorder(
        &mut self,
        identity: AppWorkspaceTabIdentity,
        offset: Point,
        held: Duration,
        reference: bool,
    ) {
        let remaining = held.min(Self::PROXY_DURATION);
        let mut controller = AppMotionEffectController::new(
            AppMotionValues {
                offset: (0., if reference { 0. } else { offset.y }),
                ..Default::default()
            },
            false,
        );
        controller.animate_to(AppMotionValues::default(), None, None, None);
        self.drop_motion =
            (controller.is_animating() || !remaining.is_zero()).then_some(DropMotion {
                identity,
                controller,
                proxy: (!remaining.is_zero()).then_some(ReorderProxy {
                    remaining,
                    offset,
                    reference,
                }),
            });
    }

    pub(crate) fn proxy_tracks_vertical(&self) -> Option<bool> {
        self.drop_motion
            .as_ref()?
            .proxy
            .as_ref()
            .map(|proxy| proxy.reference)
    }

    pub fn cancel_drop_animation(&mut self) {
        self.drop_motion = None;
    }

    pub fn drop_animation_offset(&self) -> Option<(&AppWorkspaceTabIdentity, Point)> {
        let motion = self.drop_motion.as_ref()?;
        let (mut x, mut y) = motion.controller.value().offset;
        if let Some(proxy) = &motion.proxy {
            let t = proxy.remaining.as_secs_f64() / Self::PROXY_DURATION.as_secs_f64();
            x = proxy.offset.x * AppMotionCurve::Cubic(0., 0., 0.58, 1.).transform(t);
            if proxy.reference {
                y = proxy.offset.y * t;
            }
        }
        Some((&motion.identity, Point::new(x, y)))
    }

    /// Keep the tab mounted through overshoot until both position and velocity settle.
    pub fn advance_drop_animation(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let Some(motion) = self.drop_motion.as_mut() else {
            return false;
        };
        let previous = motion.controller.value().offset;
        let had_proxy = motion.proxy.is_some();
        if let Some(proxy) = &mut motion.proxy {
            proxy.remaining = proxy.remaining.saturating_sub(elapsed);
            if reduce_motion || proxy.remaining.is_zero() {
                motion.proxy = None;
            }
        }
        motion.controller.set_reduce_motion(reduce_motion);
        let changed = motion.controller.advance(elapsed).offset != previous
            || (had_proxy && (reduce_motion || !elapsed.is_zero()));
        if motion.proxy.is_none() && !motion.controller.is_animating() {
            self.drop_motion = None;
        }
        changed
    }

    /// Presentation-only equivalent of Flutter's `titleBuilder`.
    pub fn set_title_override(&mut self, identity: AppWorkspaceTabIdentity, title: Option<String>) {
        if let Some(title) = title {
            self.title_overrides.insert(identity, title);
        } else {
            self.title_overrides.remove(&identity);
        }
    }

    fn title<'a, T>(&'a self, tab: &'a AppWorkspaceTab<T>) -> &'a str {
        self.title_overrides
            .get(&tab.identity)
            .map_or(tab.title.as_str(), String::as_str)
    }
    pub fn semantics<T: Clone>(
        &self,
        controller: &AppTabbedWorkspaceController<T>,
    ) -> Vec<WorkspaceTabSemantics> {
        controller
            .tabs()
            .into_iter()
            .map(|tab| WorkspaceTabSemantics {
                identity: tab.identity.clone(),
                label: self.title(tab).to_owned(),
                selected: controller.selected_identity() == Some(&tab.identity),
                has_unsaved_changes: tab.has_unsaved_changes,
                can_tear_off: self.allow_tear_off,
            })
            .collect()
    }

    pub(crate) fn height_at_scale(scale: f64) -> f64 {
        (16.0 * scale + 24.0).max(40.0)
    }

    pub fn height(&self) -> f64 {
        Self::height_at_scale(self.text_scale)
    }

    pub fn layout<T: Clone>(
        &self,
        controller: &AppTabbedWorkspaceController<T>,
        bounds: Rect,
        _measure: &mut WorkspaceTextMeasure<'_>,
    ) -> WorkspaceTabBarLayout {
        self.layout_at_scale(controller, bounds, self.text_scale)
    }

    pub(crate) fn layout_at_scale<T: Clone>(
        &self,
        controller: &AppTabbedWorkspaceController<T>,
        bounds: Rect,
        text_scale: f64,
    ) -> WorkspaceTabBarLayout {
        let height = Self::height_at_scale(text_scale).min(bounds.height());
        let bar = Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y0 + height);
        let viewport_right = (bar.x1 - Self::NEW_TAB_WIDTH).max(bar.x0);
        let viewport = Rect::new(bar.x0, bar.y0, viewport_right, bar.y1);
        let new_left = (bar.x1 - 34.0).max(bar.x0);
        let new_tab = Rect::new(
            new_left,
            bar.y0 + (height - 18.0) / 2.0,
            (bar.x1 - 4.0).max(new_left),
            bar.y0 + (height + 18.0) / 2.0,
        );
        let semantics = self.semantics(controller);
        // Expanded title inside the bounded horizontal list takes its maximum
        // inner width. The list item also owns both outer margins.
        let width = Self::MAX_TAB_WIDTH + Self::TAB_SPACING;
        let max_scroll = (width * semantics.len() as f64 - viewport.width()).max(0.0);
        let mut x = viewport.x0 - self.scroll_offset.clamp(0.0, max_scroll);
        let mut tabs = Vec::with_capacity(semantics.len());
        for tab in &semantics {
            let rect = Rect::new(x + 2.0, bar.y0 + 4.0, x + width - 2.0, bar.y1 - 4.0);
            let cy = (rect.y0 + rect.y1) / 2.0;
            let close = Rect::new(rect.x1 - 24.0, cy - 7.0, rect.x1 - 2.0, cy + 7.0);
            let tear_off = tab
                .can_tear_off
                .then(|| Rect::new(close.x0 - 22.0, cy - 7.0, close.x0, cy + 7.0));
            let content = Rect::new(
                rect.x0,
                rect.y0,
                tear_off.map_or(close.x0, |r| r.x0),
                rect.y1,
            );
            tabs.push(WorkspaceTabGeometry {
                identity: tab.identity.clone(),
                rect,
                content,
                close,
                tear_off,
            });
            x += width;
        }
        WorkspaceTabBarLayout {
            bar,
            viewport,
            new_tab,
            tabs,
            max_scroll,
        }
    }

    pub fn scroll(&mut self, delta: f64, layout: &WorkspaceTabBarLayout) {
        self.scroll_offset = (self.scroll_offset.clamp(0.0, layout.max_scroll) + delta)
            .clamp(0.0, layout.max_scroll);
    }

    pub fn hit_test(
        &self,
        point: Point,
        layout: &WorkspaceTabBarLayout,
    ) -> Option<WorkspaceTabBarHit> {
        if contains(layout.new_tab, point) {
            return Some(WorkspaceTabBarHit::NewTab);
        }
        if !contains(layout.viewport, point) {
            return None;
        }
        for tab in &layout.tabs {
            if contains(tab.close, point) {
                return Some(WorkspaceTabBarHit::Close(tab.identity.clone()));
            }
            if tab.tear_off.is_some_and(|rect| contains(rect, point)) {
                return Some(WorkspaceTabBarHit::TearOff(tab.identity.clone()));
            }
            if contains(tab.content, point) {
                return Some(WorkspaceTabBarHit::Select(tab.identity.clone()));
            }
        }
        None
    }

    pub fn activate<T: Clone>(
        &self,
        controller: &mut AppTabbedWorkspaceController<T>,
        hit: WorkspaceTabBarHit,
    ) -> AppWorkspaceOperationResult<WorkspaceTabBarOutput<T>> {
        match hit {
            WorkspaceTabBarHit::NewTab => Ok(WorkspaceTabBarOutput::NewTab),
            WorkspaceTabBarHit::TearOff(identity) => Ok(WorkspaceTabBarOutput::TearOff(identity)),
            WorkspaceTabBarHit::Select(identity) => {
                if controller.select_tab(&identity) {
                    Ok(WorkspaceTabBarOutput::Selected(identity))
                } else {
                    Err(AppWorkspaceFailure::new(
                        AppWorkspaceFailureCode::TabNotFound,
                    ))
                }
            }
            WorkspaceTabBarHit::Close(identity) => controller
                .request_close_tab(&identity, AppWorkspaceCloseReason::Tab)
                .map(WorkspaceTabBarOutput::Close),
        }
    }

    pub fn pointer_down(
        &mut self,
        pointer: u64,
        identity: AppWorkspaceTabIdentity,
        point: Point,
        tab_count: usize,
    ) {
        self.drag = Some(Drag {
            pointer,
            identity,
            start: point,
            current: point,
            original_count: tab_count,
            start_scroll: self.scroll_offset,
            started: false,
        });
    }
    pub fn drag_started(&mut self, pointer: u64) {
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.pointer == pointer) {
            drag.started = true;
        }
    }
    pub fn pointer_move(&mut self, pointer: u64, point: Point) {
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.pointer == pointer) {
            drag.current = point;
        }
    }
    pub fn drag_vertical_offset(&self) -> f64 {
        self.drag
            .as_ref()
            .map_or(0.0, |drag| drag.current.y - drag.start.y)
    }
    pub fn pointer_cancel(&mut self, pointer: u64) {
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.pointer == pointer)
        {
            self.drag = None;
        }
    }

    pub fn pointer_up<T: Clone>(
        &mut self,
        controller: &mut AppTabbedWorkspaceController<T>,
        pointer: u64,
        point: Point,
        layout: &WorkspaceTabBarLayout,
    ) -> AppWorkspaceOperationResult<Option<WorkspaceTabBarOutput<T>>> {
        let Some(drag) = &self.drag else {
            return Ok(None);
        };
        let delta_x = point.x - drag.start.x + self.scroll_offset.clamp(0.0, layout.max_scroll)
            - drag.start_scroll.clamp(0.0, layout.max_scroll);
        self.finish_drag(controller, pointer, point, layout, delta_x, None)
    }

    pub(crate) fn finish_drag<T: Clone>(
        &mut self,
        controller: &mut AppTabbedWorkspaceController<T>,
        pointer: u64,
        point: Point,
        layout: &WorkspaceTabBarLayout,
        delta_x: f64,
        expected: Option<(&AppWorkspaceTabIdentity, usize)>,
    ) -> AppWorkspaceOperationResult<Option<WorkspaceTabBarOutput<T>>> {
        if self.drag.as_ref().is_none_or(|drag| {
            drag.pointer != pointer
                || expected
                    .is_some_and(|(id, count)| id != &drag.identity || count != drag.original_count)
        }) {
            return Ok(None);
        }
        let drag = self.drag.take().expect("pointer was checked");
        if !drag.started
            || controller.tabs().len() != drag.original_count
            || !controller
                .tabs()
                .iter()
                .any(|tab| tab.identity == drag.identity)
        {
            return Ok(None);
        }
        if !contains(layout.bar, point) {
            return Ok(self
                .allow_tear_off
                .then_some(WorkspaceTabBarOutput::TearOff(drag.identity)));
        }
        let Some(dragged) = layout.tabs.iter().find(|tab| tab.identity == drag.identity) else {
            return Ok(None);
        };
        let center = dragged.rect.center().x + delta_x;
        let target = layout
            .tabs
            .iter()
            .filter(|tab| tab.identity != drag.identity && tab.rect.center().x < center)
            .count();
        controller
            .reorder_tab(&drag.identity, target)
            .map(|receipt| Some(WorkspaceTabBarOutput::Reordered(receipt)))
    }

    pub fn paint<T: Clone>(
        &self,
        scene: &mut Scene,
        controller: &AppTabbedWorkspaceController<T>,
        layout: &WorkspaceTabBarLayout,
        colors: WorkspaceTabBarColors,
        measure: &mut WorkspaceTextMeasure<'_>,
        mut icon: impl FnMut(
            &mut Scene,
            WorkspaceTabIcon,
            Option<&AppWorkspaceTabIdentity>,
            Rect,
            Color,
        ),
    ) {
        scene.fill_rect(layout.bar, 0.0, colors.bar_background);
        scene.push_clip(layout.viewport);
        for geometry in &layout.tabs {
            let Some(tab) = controller.tab(&geometry.identity) else {
                continue;
            };
            let offset = self
                .drop_animation_offset()
                .filter(|(identity, _)| *identity == &geometry.identity)
                .map(|(_, offset)| offset);
            if let Some(offset) = offset {
                scene.push_transform(Affine::translate((offset.x, offset.y)));
            }
            let selected = controller.selected_identity() == Some(&tab.identity);
            if selected {
                scene.fill_rect(geometry.rect, 8.0, colors.selected_surface);
            }
            let foreground = if selected {
                colors.selected_foreground
            } else {
                colors.on_surface_variant
            };
            let icon_rect = Rect::new(
                geometry.content.x0 + 8.0,
                (geometry.content.y0 + geometry.content.y1) / 2.0 - 8.0,
                geometry.content.x0 + 24.0,
                (geometry.content.y0 + geometry.content.y1) / 2.0 + 8.0,
            );
            icon(
                scene,
                WorkspaceTabIcon::Tab,
                Some(&tab.identity),
                icon_rect,
                foreground,
            );
            let dirty_width = if tab.has_unsaved_changes { 10.0 } else { 0.0 };
            let left = geometry.content.x0 + 30.0;
            let width = (geometry.content.x1 - left - dirty_width - 8.0).max(0.0);
            let size = (Self::TITLE_SIZE * self.text_scale) as f32;
            let title = ellipsize(self.title(tab), width, size, measure);
            let text = measure(&title, size);
            scene.text(
                Point::new(
                    left,
                    (geometry.content.y0 + geometry.content.y1 - text.height) / 2.0,
                ),
                &title,
                size,
                foreground,
            );
            if tab.has_unsaved_changes {
                let x = geometry.content.x1 - 11.0;
                let y = (geometry.content.y0 + geometry.content.y1) / 2.0 - 3.0;
                scene.fill_rect(Rect::new(x, y, x + 6.0, y + 6.0), 3.0, colors.primary);
            }
            if let Some(rect) = geometry.tear_off {
                icon(
                    scene,
                    WorkspaceTabIcon::TearOff,
                    Some(&tab.identity),
                    rect,
                    colors.on_surface_variant,
                );
            }
            icon(
                scene,
                WorkspaceTabIcon::Close,
                Some(&tab.identity),
                geometry.close,
                colors.on_surface_variant,
            );
            if offset.is_some() {
                scene.pop_transform();
            }
        }
        scene.pop_clip();
        icon(
            scene,
            WorkspaceTabIcon::Add,
            None,
            layout.new_tab,
            colors.on_surface_variant,
        );
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x0 && point.x < rect.x1 && point.y >= rect.y0 && point.y < rect.y1
}

fn ellipsize(text: &str, width: f64, size: f32, measure: &mut WorkspaceTextMeasure<'_>) -> String {
    if measure(text, size).width <= width {
        return text.to_owned();
    }
    let mut result = text.to_owned();
    while !result.is_empty() {
        result.pop();
        let candidate = format!("{result}…");
        if measure(&candidate, size).width <= width {
            return candidate;
        }
    }
    "…".into()
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn workspace_drop_preserves_overshoot_and_settles_by_velocity() {
        let mut bar = AppWorkspaceTabBar::default();
        let id = AppWorkspaceTabIdentity::from("documents");
        bar.start_drop_animation(id.clone(), Point::new(-80.0, 12.0));
        let mut split = bar.clone();
        bar.advance_drop_animation(Duration::from_millis(260), false);
        split.advance_drop_animation(Duration::from_millis(70), false);
        split.advance_drop_animation(Duration::from_millis(190), false);
        let (_, offset) = bar.drop_animation_offset().unwrap();
        assert!(offset.x > 0.0 && offset.y < 0.0);
        assert!((offset.y - split.drop_animation_offset().unwrap().1.y).abs() < 1e-9);
        bar.advance_drop_animation(Duration::from_secs(2), false);
        assert!(bar.drop_animation_offset().is_none());
        assert!(split.advance_drop_animation(Duration::ZERO, true));
        assert!(split.drop_animation_offset().is_none());
        bar.start_drop_animation(id, Point::new(0.0, 0.0));
        assert!(bar.drop_animation_offset().is_none());
    }
}
