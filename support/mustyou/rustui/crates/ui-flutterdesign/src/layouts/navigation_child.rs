use super::{Duration, RefCell, View, namespace, place};
use crate::motion::AppLocalPageSwitcher;

/// The child passed to update can be a sizing placeholder. Only view sees
/// the actual mounted subtree, so retain it there rather than in update.
#[derive(Clone, Debug)]
pub(super) struct ChildTransition {
    fade: AppLocalPageSwitcher,
    mounted: RefCell<Option<View>>,
    leaving: Option<View>,
}

impl Default for ChildTransition {
    fn default() -> Self {
        Self {
            fade: AppLocalPageSwitcher::new(None, false),
            mounted: RefCell::new(None),
            leaving: None,
        }
    }
}

impl ChildTransition {
    pub(super) fn select(&mut self, destination: &str) {
        if self.fade.current() != Some(destination) {
            self.leaving = self.mounted.get_mut().take();
            self.fade.select(destination, self.leaving.is_none());
        }
        if !self.fade.is_animating() {
            self.leaving = None;
        }
    }

    pub(super) fn advance(&mut self, elapsed: Duration) {
        if !self.fade.advance(elapsed) {
            self.leaving = None;
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.fade.is_animating()
    }

    pub(super) fn layers(&self, key: &str, child: &View, width: f64, height: f64) -> Vec<View> {
        let mut current = child.clone();
        current.layout.width = None;
        current.layout.height = None;
        current.layout.grow = 1.0;
        self.mounted.replace(Some(current.clone()));
        if !self.moving() {
            return vec![current];
        }
        let mut incoming = Some(current);
        self.fade
            .layers()
            .into_iter()
            .map(|layer| {
                let content = if layer.current {
                    incoming.take().expect("one incoming navigation child")
                } else {
                    namespace(
                        self.leaving.as_ref().expect("outgoing navigation child"),
                        &format!("{key}:leaving"),
                    )
                };
                let mut wrapper = place(
                    View::group(format!("{key}:child:{}", layer.key), [content]),
                    0.0,
                    0.0,
                    width,
                    height,
                )
                .with_opacity(layer.opacity.clamp(0.0, 1.0) as f32)
                .with_opacity_layer_bounds(ui_core::Bounds::new(
                    0.0,
                    0.0,
                    width as f32,
                    height as f32,
                ));
                if !layer.interactive {
                    wrapper = wrapper.with_input_excluded().with_semantics_excluded();
                }
                wrapper
            })
            .collect()
    }
}
