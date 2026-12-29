//! Independent pages use the same FlutterDesign route stack on desktop and Android.
use super::*;
use rustui::flutterdesign::motion::AppIndependentPageRouteStack;

pub(super) struct PageRoutes {
    stack: AppIndependentPageRouteStack,
    history: Vec<&'static str>,
    current: Option<View>,
    previous: Option<View>,
}

impl Default for PageRoutes {
    fn default() -> Self {
        let mut stack = AppIndependentPageRouteStack::new("main", false);
        stack.set_reference_motion(true);
        Self {
            stack,
            history: vec!["main"],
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
    ) -> View {
        let old = *self.history.last().expect("navigation root");
        self.stack
            .set_reduce_motion(reduced || self.current.is_none());
        if old != key {
            // A pop can reverse an unfinished push. Finish any unrelated
            // transition before opening another level of the same route tree.
            let back = self.history.iter().rposition(|&name| name == key);
            if self.stack.is_animating() && (back.is_none() || self.stack.top() != old) {
                self.stack.set_reduce_motion(true);
                self.stack.set_reduce_motion(reduced);
            }
            if let Some(index) = back {
                while self.stack.depth() > index + 2 {
                    self.stack.set_reduce_motion(true);
                    self.stack.pop();
                }
                self.stack.set_reduce_motion(reduced);
                self.stack.pop();
                self.history.truncate(index + 1);
            } else {
                self.stack.push(key);
                self.history.push(key);
            }
            self.previous = self.current.take();
        }
        self.current = Some(page.clone());
        if !self.stack.is_animating() {
            self.previous = None;
            return page;
        }
        let mut active = Some(page);
        let leaving = self
            .previous
            .as_ref()
            .expect("a transition has a previous page");
        let frames = self.stack.frames(f64::from(size.width), scale);
        self.stack
            .view("launcher.routes", size, scale, surface, |name, instance| {
                if name == key {
                    return active.take().expect("one current page");
                }
                if !frames.iter().any(|frame| frame.key == name) {
                    return View::group(format!("launcher.covered.{instance}"), []);
                }
                // Reused headers and safe-area wrappers must not share control
                // identities across two simultaneously mounted pages.
                fn retiring(node: &mut View) {
                    node.key.insert_str(0, "launcher.leaving.");
                    for child in &mut node.children {
                        retiring(child);
                    }
                }
                let mut view = leaving.clone();
                retiring(&mut view);
                view.with_input_excluded().with_semantics_excluded()
            })
    }
}

impl LauncherApp {
    pub(super) fn route_key(&self) -> &'static str {
        if self.browser.is_some() {
            return "browser";
        }
        if self.pc_files.is_some() {
            return "files";
        }
        if self.state.section == Section::Settings {
            match self.settings_route {
                SettingsRoute::Full => return "settings",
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
