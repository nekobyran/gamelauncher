//! Independent pages use the same FlutterDesign route stack on desktop and Android.
use super::*;
use rustui::flutterdesign::motion::{
    AppIndependentPageRoute, AppIndependentPageRouteStack, AppMotionCurve, AppMotionSpec,
    RouteFrame,
};
use std::time::Duration;

// GameLaucherPageRoute in the original launcher builds only the top page.
// MaterialPageRoute uses the theme's independent-page transition instead.
const TOP_DURATION: Duration = Duration::from_millis(280);
const TOP_MOTION: AppMotionSpec =
    AppMotionSpec::new(TOP_DURATION, AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0)).with_reverse(
        TOP_DURATION,
        Some(AppMotionCurve::Cubic(0.55, 0.055, 0.675, 0.19)),
    );

fn top_transition(style: &str, frame: &RouteFrame, view: View) -> View {
    let width = view.layout.width.unwrap_or_default();
    let height = view.layout.height.unwrap_or_default();
    let remaining = (1.0 - frame.opacity) as f32;
    match style {
        "slide" => view.with_visual_offset(width * 0.06 * remaining, 0.0),
        "scale" => {
            let scale = 1.0 - 0.04 * remaining;
            view.with_scale(scale, scale, width * 0.5, height * 0.5)
        }
        _ => view,
    }
}

// A covered route retains scroll offsets, not an entire inactive render tree.
struct RouteSlot {
    key: &'static str,
    scroll_keys: Vec<String>,
}

impl RouteSlot {
    fn new(key: &'static str) -> Self {
        Self {
            key,
            scroll_keys: Vec::new(),
        }
    }

    fn remember(&mut self, view: &View) {
        if matches!(view.widget, Widget::Scroll) {
            self.scroll_keys.push(view.key.clone());
        }
        if let Some(retained) = &view.retained_scroll_keys {
            self.scroll_keys.extend(retained.iter().cloned());
        }
        for child in &view.children {
            self.remember(child);
        }
    }
}

pub(super) struct PageRoutes {
    stack: AppIndependentPageRouteStack,
    history: Vec<RouteSlot>,
    current: Option<Box<View>>,
    previous: Option<Box<View>>,
}

impl Default for PageRoutes {
    fn default() -> Self {
        let mut stack = AppIndependentPageRouteStack::new("main", false);
        stack.set_reference_motion(true);
        Self {
            stack,
            history: vec![RouteSlot::new("main")],
            current: None,
            previous: None,
        }
    }
}

impl PageRoutes {
    pub(super) fn advance(&mut self, timing: &FrameTiming) -> bool {
        let moving = self.stack.is_animating();
        self.stack.set_reduce_motion(timing.reduce_motion);
        self.stack.advance(timing.motion_elapsed());
        moving
    }

    pub(super) fn moving(&self) -> bool {
        self.stack.is_animating()
    }

    pub(super) fn show(
        &mut self,
        key: &'static str,
        page: View,
        size: Size,
        scale: f64,
        surface: Option<[u8; 4]>,
        reduced: bool,
        style: &str,
    ) -> View {
        let old = self.history.last().expect("navigation root").key;
        let instant = reduced || self.current.is_none();
        self.stack.set_reduce_motion(instant);
        if old != key {
            // A pop can reverse an unfinished push. Finish any unrelated
            // transition before opening another level of the same route tree.
            let back = self.history.iter().rposition(|slot| slot.key == key);
            if self.stack.is_animating() && (back.is_none() || self.stack.top() != old) {
                self.stack.set_reduce_motion(true);
                self.stack.set_reduce_motion(instant);
            }
            if let Some(index) = back {
                while self.stack.depth() > index + 2 {
                    self.stack.set_reduce_motion(true);
                    self.stack.pop();
                }
                self.stack.set_reduce_motion(instant);
                self.stack.pop();
                self.history.truncate(index + 1);
            } else {
                let page = AppIndependentPageRoute::new(key);
                if matches!(key, "pc-engine" | "controls" | "files" | "detail" | "local-ocr-preview" | "runtime-components") {
                    self.stack.push_route(page);
                } else {
                    self.stack.push_overlay(page, TOP_MOTION);
                }
                self.history.push(RouteSlot::new(key));
            }
            self.previous = self.current.take();
        }
        let current = self.history.last_mut().expect("navigation root");
        current.scroll_keys.clear();
        current.remember(&page);
        let scroll_keys = self
            .history
            .iter()
            .flat_map(|slot| slot.scroll_keys.iter().cloned());
        let current_scroll = &self.history.last().expect("navigation root").scroll_keys;
        self.current = (!reduced).then(|| Box::new(page.clone()));
        if !self.stack.is_animating() {
            self.previous = None;
            return page.with_retained_scroll_keys(scroll_keys);
        }
        let mut active = Some(page);
        let leaving = self
            .previous
            .as_deref()
            .expect("a transition has a previous page");
        let frames = self.stack.frames(f64::from(size.width), scale);
        let overlay = self.stack.top_is_overlay();
        let surface = surface.filter(|_| !overlay);
        self.stack
            .view("launcher.routes", size, scale, surface, |name, instance| {
                let Some(frame) = frames.iter().find(|frame| frame.key == name) else {
                    return View::group(format!("launcher.covered.{instance}"), []);
                };
                let transform = |mut view: View| {
                    if frame.top && overlay {
                        view.layout.width = Some(size.width);
                        view.layout.height = Some(size.height);
                        top_transition(style, frame, view)
                    } else {
                        view
                    }
                };
                if name == key {
                    return transform(active.take().expect("one current page"));
                }
                // Reused headers and safe-area wrappers must not share control
                // identities across two simultaneously mounted pages.
                fn retiring(node: &mut View, active_scroll: &[String]) {
                    if !matches!(node.widget, Widget::Scroll) || active_scroll.contains(&node.key) {
                        node.key.insert_str(0, "launcher.leaving.");
                    }
                    for child in &mut node.children {
                        retiring(child, active_scroll);
                    }
                }
                let mut view = leaving.clone();
                retiring(&mut view, current_scroll);
                transform(view.with_input_excluded().with_semantics_excluded())
            })
            .with_retained_scroll_keys(scroll_keys)
    }
}

impl LauncherApp {
    pub(super) fn route_key(&self) -> &'static str {
        if self.runtime_ui.setting_up() {
            return "runtime-components";
        }
        if let Some(route) = self
            .package_editor
            .as_deref()
            .and_then(PackageEditorUi::page_route)
        {
            return route;
        }
        if self.browser.is_some() && self.scrape_select.is_none() {
            return "browser";
        }
        if self.pc_files.is_some() {
            return "files";
        }
        if self.state.section == Section::Settings {
            match self.settings_route {
                SettingsRoute::Root if self.settings_ui.preview_visible() => return "local-ocr-preview",
                SettingsRoute::Runtime => return "runtime-components",
                SettingsRoute::PcEngine => return "pc-engine",
                SettingsRoute::ResourceSearch => return "resource-settings",
                SettingsRoute::VirtualControls => return "controls",
                SettingsRoute::Root => {}
            }
        }
        if self.compatibility_lab.is_some() {
            return "compatibility";
        }
        if self.downloads.is_some() && self.scrape_select.is_none() {
            return "downloads";
        }
        if self.ai_workbench.is_some() {
            return "workbench";
        }
        if self.scrape_select.is_some() {
            return "scrape";
        }
        if self.package_history.is_some() {
            return "history";
        }
        if self.official_games.is_some() {
            return "official";
        }
        if self.resource_detail.is_some() {
            return "detail";
        }
        "main"
    }
}
