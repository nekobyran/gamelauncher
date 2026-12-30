//! Shared content transitions for launcher pages and picker steps.
//! The application keeps the rendered children. RustUI owns timing, layering,
//! hit testing and the choice between a stationary fade and a sliding page.
use rustui::{
    core::{Size, View},
    flutterdesign::motion::AppLocalPageSwitcher,
};
use std::time::Duration;

pub(crate) struct ContentSwitcher {
    motion: Box<AppLocalPageSwitcher>,
    mounted: Option<Box<View>>,
    outgoing: Option<Box<View>>,
}

impl ContentSwitcher {
    pub fn section() -> Self {
        Self::new(AppLocalPageSwitcher::content_fade())
    }

    pub fn icon() -> Self {
        Self::new(AppLocalPageSwitcher::linear_fade(Duration::from_millis(
            180,
        )))
    }

    pub fn picker() -> Self {
        Self::new(AppLocalPageSwitcher::flutter_design(None, false))
    }

    fn new(motion: AppLocalPageSwitcher) -> Self {
        Self {
            motion: Box::new(motion),
            mounted: None,
            outgoing: None,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.motion.is_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let changed = self.is_animating();
        self.motion.set_reduce_motion(reduced);
        if !self.motion.advance(elapsed) {
            self.outgoing = None;
        }
        changed
    }

    fn mount(&mut self, id: &str, child: &View, reduced: bool) {
        if self.motion.select(id, reduced || self.mounted.is_none()) {
            self.outgoing = self
                .mounted
                .take()
                .filter(|_| self.motion.outgoing().is_some());
            if let Some(leaving) = &mut self.outgoing {
                // Repeated rows and text fields can share local control keys.
                // Only the active page may keep their interaction state.
                fn retire(view: &mut View) {
                    view.key.insert_str(0, "content.outgoing.");
                    for child in &mut view.children {
                        retire(child);
                    }
                }
                retire(leaving);
            }
        }
        if reduced {
            self.outgoing = None;
            self.mounted = None;
        } else {
            self.mounted = Some(Box::new(child.clone()));
        }
    }

    fn child(&self, id: &str, current: &mut Option<View>) -> View {
        if self.motion.current() == Some(id) {
            current.take().expect("one active child per content switch")
        } else {
            self.outgoing
                .as_deref()
                .expect("mounted retiring child")
                .clone()
        }
    }

    pub fn view(&mut self, key: &str, id: &str, child: View, size: Size, reduced: bool) -> View {
        self.mount(id, &child, reduced);
        if reduced {
            return child;
        }
        let mut active = Some(child);
        self.motion
            .view(key, size, |name| self.child(name, &mut active))
    }

    pub fn intrinsic(
        &mut self,
        key: &str,
        id: &str,
        child: View,
        width: f32,
        reduced: bool,
    ) -> View {
        self.mount(id, &child, reduced);
        if !self.is_animating() {
            return child;
        }
        let mut active = Some(child);
        self.motion
            .intrinsic_view(key, width, |name| self.child(name, &mut active))
    }
}
