//! Controlled workflow, following the reachability rules of Material Plus 1.14.
use ui_core::{ButtonStyle, Command, Direction, Layout, View};

#[derive(Clone, Debug)]
pub struct AppStep {
    pub id: String,
    pub title: String,
    pub disabled: bool,
    pub error: Option<String>,
}

impl AppStep {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            disabled: false,
            error: None,
        }
    }
}

/// Construct once per workflow. The host validates the active panel before
/// committing a new index. Revisiting a previous step preserves reached steps.
#[derive(Debug, Clone)]
pub struct AppStepper {
    steps: Vec<AppStep>,
    active: usize,
    furthest: usize,
    pub linear: bool,
    pub vertical: bool,
}

impl AppStepper {
    pub fn new(steps: Vec<AppStep>, active: usize) -> Option<Self> {
        let mut keys = std::collections::HashSet::new();
        if steps.get(active)?.disabled || steps.iter().any(|s| !keys.insert(&s.id)) {
            return None;
        }
        Some(Self {
            steps,
            active,
            furthest: active,
            linear: true,
            vertical: false,
        })
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn set_error(&mut self, index: usize, error: Option<String>) -> bool {
        let Some(step) = self.steps.get_mut(index) else {
            return false;
        };
        step.error = error;
        true
    }

    /// Host-side commit, also used for Next after validation.
    pub fn set_active(&mut self, index: usize) -> bool {
        if self.steps.get(index).is_none_or(|s| s.disabled) {
            return false;
        }
        self.active = index;
        self.furthest = self.furthest.max(index);
        true
    }

    fn reachable(&self, index: usize) -> bool {
        !self.steps[index].disabled && (!self.linear || index <= self.furthest)
    }

    pub fn request(&self, base: &str, command: &Command) -> Option<usize> {
        let Command::Click { key } = command else {
            return None;
        };
        let id = key.strip_prefix(base)?.strip_prefix(".step.")?;
        let index = self.steps.iter().position(|step| step.id == id)?;
        self.reachable(index).then_some(index)
    }

    /// The panel builder runs exactly once, including when the active step
    /// has an error. Vertical layouts place it immediately below its heading.
    pub fn view(&self, base: &str, panel: impl FnOnce(&AppStep) -> View) -> View {
        let mut body = Some(panel(&self.steps[self.active]));
        let mut headings = Vec::new();
        for (index, step) in self.steps.iter().enumerate() {
            let selected = index == self.active;
            let marker = if step.error.is_some() {
                "!".to_owned()
            } else if index < self.active {
                "✓".to_owned()
            } else {
                (index + 1).to_string()
            };
            let label = format!("{marker}  {}", step.title);
            let style = if selected {
                ButtonStyle::Tonal
            } else {
                ButtonStyle::Text
            };
            let mut heading = View::button(format!("{base}.step.{}", step.id), label, style)
                .with_semantic_selected(selected)
                .disabled(!self.reachable(index));
            if let Some(message) = &step.error {
                heading = heading.with_semantic_value(message);
            }
            headings.push(heading);
            if selected && self.vertical {
                headings.extend(body.take());
            }
        }
        let rail = View::group(format!("{base}.headings"), headings).with_layout(Layout {
            direction: if self.vertical {
                Direction::Column
            } else {
                Direction::Row
            },
            gap: 4.0,
            ..Default::default()
        });
        let error = self.steps[self.active]
            .error
            .as_ref()
            .map(|text| View::text(format!("{base}.error"), text, 14.0));
        View::group(base, std::iter::once(rail).chain(error).chain(body)).with_layout(Layout {
            gap: 12.0,
            ..Default::default()
        })
    }
}
