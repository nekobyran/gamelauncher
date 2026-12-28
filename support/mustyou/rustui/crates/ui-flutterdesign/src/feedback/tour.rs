//! Guided tour. Hosts resolve target keys in their own tree after layout.
//! No native overlay, second window or duplicate target widgets.
use crate::action_menu::menu_panel_surface;
use crate::motion::AppMotionTokens;
use std::time::Duration;
use ui_core::{
    AbsolutePosition, ButtonStyle, ColorRole, Command, Direction, Layout, UiError, UiTree, View,
    Widget,
};
use ui_render::{Rect, Size};

pub struct AppTourStep {
    pub target: Option<String>,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTourEvent {
    Step(usize),
    Skipped,
    Dismissed,
    Finished,
}

pub struct AppTour {
    steps: Vec<AppTourStep>,
    index: Option<usize>,
    restore: Option<String>,
    start: Option<Rect>,
    end: Option<Rect>,
    elapsed: Duration,
    pub skippable: bool,
    pub dismissible: bool,
}

fn at(rect: Rect) -> Layout {
    Layout {
        width: Some(rect.width() as f32),
        height: Some(rect.height() as f32),
        absolute: Some(AbsolutePosition {
            left: rect.x0 as f32,
            top: rect.y0 as f32,
        }),
        ..Default::default()
    }
}

impl AppTour {
    pub fn new(steps: Vec<AppTourStep>) -> Self {
        Self {
            steps,
            index: None,
            restore: None,
            start: None,
            end: None,
            elapsed: Duration::ZERO,
            skippable: true,
            dismissible: true,
        }
    }

    pub fn open(&mut self, tree: &UiTree, index: usize) -> Option<AppTourEvent> {
        if self.index.is_some() || index >= self.steps.len() {
            return None;
        }
        self.restore = tree.focused_key().map(str::to_owned);
        self.index = Some(index);
        self.start = None;
        self.end = None;
        self.resolve(tree, true);
        Some(AppTourEvent::Step(index))
    }

    pub fn target(&self) -> Option<&str> {
        self.steps[self.index?].target.as_deref()
    }

    /// Resolve again after a host scroll or resize. A missing or entirely
    /// clipped target gets a centered card without a hole in the scrim.
    pub fn resolve(&mut self, tree: &UiTree, reduced: bool) {
        let next = self.target().and_then(|key| {
            let snapshot = tree.snapshot(0);
            let node = snapshot.nodes.iter().find(|n| n.key == key)?;
            let r = node.bounds.intersection(node.clip);
            if r.width <= 0.0 || r.height <= 0.0 {
                return None;
            }
            Some(
                Rect::new(
                    r.x as f64,
                    r.y as f64,
                    (r.x + r.width) as f64,
                    (r.y + r.height) as f64,
                )
                .inflate(6.0, 6.0),
            )
        });
        if self.end != next {
            self.start = self.spotlight();
            self.end = next;
            self.elapsed = if reduced || self.start.is_none() || next.is_none() {
                AppMotionTokens::DEFAULT_SPATIAL_DURATION
            } else {
                Duration::ZERO
            };
        }
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let duration = AppMotionTokens::DEFAULT_SPATIAL_DURATION;
        self.elapsed = if reduced {
            duration
        } else {
            self.elapsed.saturating_add(elapsed).min(duration)
        };
        self.index.is_some()
            && self.start.is_some()
            && self.end.is_some()
            && self.elapsed < duration
    }

    pub fn spotlight(&self) -> Option<Rect> {
        self.index?;
        let end = self.end?;
        let duration = AppMotionTokens::DEFAULT_SPATIAL_DURATION;
        let Some(start) = self.start.filter(|_| self.elapsed < duration) else {
            return Some(end);
        };
        let t = AppMotionTokens::DEFAULT_SPATIAL_CURVE
            .transform(self.elapsed.as_secs_f64() / duration.as_secs_f64());
        Some(Rect::new(
            start.x0 + (end.x0 - start.x0) * t,
            start.y0 + (end.y0 - start.y0) * t,
            start.x1 + (end.x1 - start.x1) * t,
            start.y1 + (end.y1 - start.y1) * t,
        ))
    }

    pub fn event(
        &mut self,
        base: &str,
        command: &Command,
        tree: &UiTree,
        reduced: bool,
    ) -> Option<AppTourEvent> {
        let i = self.index?;
        let action = match command {
            Command::Back => ".outside",
            Command::Click { key } => key.strip_prefix(base)?,
            _ => return None,
        };
        let event = match action {
            ".outside" if self.dismissible => AppTourEvent::Dismissed,
            ".skip" if self.skippable => AppTourEvent::Skipped,
            ".back" if i > 0 => AppTourEvent::Step(i - 1),
            ".next" if i + 1 < self.steps.len() => AppTourEvent::Step(i + 1),
            ".finish" if i + 1 == self.steps.len() => AppTourEvent::Finished,
            _ => return None,
        };
        if let AppTourEvent::Step(index) = event {
            self.index = Some(index);
            self.resolve(tree, reduced);
        } else {
            self.index = None;
        }
        Some(event)
    }

    /// Apply after reconciling each step, including when Back disappears.
    pub fn focus(&mut self, base: &str, tree: &mut UiTree) -> Result<(), UiError> {
        if let Some(i) = self.index {
            let button = if i + 1 == self.steps.len() {
                "finish"
            } else {
                "next"
            };
            tree.focus(&format!("{base}.{button}"))?;
        } else if let Some(key) = &self.restore {
            tree.focus(key)?;
            self.restore = None;
        }
        Ok(())
    }

    pub fn mount(&self, base: &str, host: View, viewport: Rect, preferred: Size) -> View {
        let Some(index) = self.index else { return host };
        let step = &self.steps[index];
        let mut nodes = vec![host.with_input_excluded().with_semantics_excluded()];
        let target = self
            .spotlight()
            .map(|rect| rect.intersect(viewport))
            .filter(|rect| rect.width() > 0.0 && rect.height() > 0.0);
        let v = viewport;
        let regions = if let Some(t) = target {
            vec![
                Rect::new(v.x0, v.y0, v.x1, t.y0),
                Rect::new(v.x0, t.y1, v.x1, v.y1),
                Rect::new(v.x0, t.y0, t.x0, t.y1),
                Rect::new(t.x1, t.y0, v.x1, t.y1),
            ]
        } else {
            vec![v]
        };
        for (i, region) in regions.into_iter().enumerate() {
            nodes.push(
                View::new(
                    format!("{base}.scrim.{i}"),
                    Widget::Surface {
                        color: ColorRole::Scrim,
                        radius: 0.0,
                    },
                )
                .with_surface_alpha(0.48)
                .with_layout(at(region))
                .with_semantics_excluded(),
            );
        }
        nodes.push(
            View::new(
                format!("{base}.outside"),
                Widget::HitTarget {
                    label: "退出导览".into(),
                },
            )
            .with_layout(at(v))
            .with_semantics_excluded(),
        );
        let w = preferred.width.min((v.width() - 16.0).max(0.0));
        let h = preferred.height.min((v.height() - 16.0).max(0.0));
        let center = target.unwrap_or(v).center();
        let left = (center.x - w / 2.0).clamp(v.x0 + 8.0, (v.x1 - w - 8.0).max(v.x0 + 8.0));
        let top = match target {
            Some(t) if t.y1 + 8.0 + h <= v.y1 - 8.0 => t.y1 + 8.0,
            Some(t) if t.y0 - 8.0 - h >= v.y0 + 8.0 => t.y0 - 8.0 - h,
            _ => v.center().y - h / 2.0,
        };
        let mut actions = Vec::new();
        if self.skippable {
            actions.push(View::button(
                format!("{base}.skip"),
                "跳过",
                ButtonStyle::Text,
            ));
        }
        if index > 0 {
            actions.push(View::button(
                format!("{base}.back"),
                "上一步",
                ButtonStyle::Text,
            ));
        }
        let (suffix, caption) = if index + 1 == self.steps.len() {
            ("finish", "完成")
        } else {
            ("next", "下一步")
        };
        actions.push(View::button(
            format!("{base}.{suffix}"),
            caption,
            ButtonStyle::Filled,
        ));
        let title = View::new(
            format!("{base}.title"),
            Widget::Text {
                text: format!("{} / {}  {}", index + 1, self.steps.len(), step.title),
                size: 16.0,
                color: ColorRole::OnSurface,
                heading: true,
            },
        );
        let body = View::new(format!("{base}.scroll"), Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                ..Default::default()
            })
            .with_children([View::text(format!("{base}.body"), &step.body, 14.0)]);
        let actions = View::group(format!("{base}.actions"), actions).with_layout(Layout {
            direction: Direction::Row,
            gap: 4.0,
            ..Default::default()
        });
        nodes.push(
            menu_panel_surface(format!("{base}.card"), 12.0, 1.0, None)
                .with_pointer_barrier()
                .with_layout(Layout {
                    padding: 12.0,
                    gap: 8.0,
                    ..at(Rect::new(left, top, left + w, top + h))
                })
                .with_children([title, body, actions]),
        );
        View::group(format!("{base}.tour"), nodes)
    }
}
