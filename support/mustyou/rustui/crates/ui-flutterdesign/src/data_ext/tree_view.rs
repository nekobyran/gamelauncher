//! Virtualized hierarchy. Material Plus supplies the interaction rules.
//! Rows keep their application IDs across expansion, filtering and scrolling.
use super::AppDataList;
mod select;
pub use select::{AppTreeSelect, AppTreeSelectEvent};
use std::collections::{HashMap, HashSet};
use ui_core::{ButtonStyle, Command, Direction, KeyInput, Layout, View};

#[derive(Clone, Debug)]
pub struct AppTreeItem {
    pub id: String,
    pub label: String,
    pub children: Vec<AppTreeItem>,
    pub disabled: bool,
}

impl AppTreeItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            children: Vec::new(),
            disabled: false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct AppTreeEvent {
    pub focus: String,
    pub expanded: Option<bool>,
    pub pressed: bool,
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    label: String,
    disabled: bool,
    parent: Option<usize>,
    depth: usize,
    end: usize,
}

#[derive(Clone, Debug)]
pub struct AppTreeView {
    rows: Vec<Row>,
    indices: HashMap<String, usize>,
    visible: Vec<usize>,
    open: HashSet<usize>,
    included: Option<Vec<bool>>,
    selectable_branches: bool,
    selected: Vec<String>,
    multiple: bool,
    pub disabled: bool,
    pub rtl: bool,
}

impl AppTreeView {
    pub const ROW_HEIGHT: f64 = 40.0;

    /// Returns the duplicate key rather than mounting ambiguous focus targets.
    pub fn new(items: Vec<AppTreeItem>, multiple: bool) -> Result<Self, String> {
        let mut tree = Self {
            rows: Vec::new(),
            indices: HashMap::new(),
            visible: Vec::new(),
            open: HashSet::new(),
            included: None,
            selectable_branches: true,
            selected: Vec::new(),
            multiple,
            disabled: false,
            rtl: false,
        };
        tree.append(items, None, 0)?;
        tree.rebuild();
        Ok(tree)
    }

    fn append(
        &mut self,
        items: Vec<AppTreeItem>,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<(), String> {
        for item in items {
            let index = self.rows.len();
            if self.indices.insert(item.id.clone(), index).is_some() {
                return Err(item.id);
            }
            self.rows.push(Row {
                parent,
                depth,
                end: index + 1,
                id: item.id,
                label: item.label,
                disabled: item.disabled,
            });
            self.append(item.children, Some(index), depth + 1)?;
            self.rows[index].end = self.rows.len();
        }
        Ok(())
    }

    fn rebuild(&mut self) {
        self.visible.clear();
        let mut i = 0;
        while i < self.rows.len() {
            if self.included.as_ref().is_some_and(|mask| !mask[i]) {
                i = self.rows[i].end;
                continue;
            }
            self.visible.push(i);
            i = if self.open.contains(&i) {
                i + 1
            } else {
                self.rows[i].end
            };
        }
    }

    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.visible.binary_search(self.indices.get(id)?).ok()
    }

    /// Apply to the host's scroll offset before restoring focus to the row.
    pub fn reveal(&self, id: &str, scroll: f64, viewport: f64) -> Option<f64> {
        let y = self.position(id)? as f64 * Self::ROW_HEIGHT;
        let max = (self.visible.len() as f64 * Self::ROW_HEIGHT - viewport).max(0.0);
        Some(
            scroll
                .max(y + Self::ROW_HEIGHT - viewport)
                .min(y)
                .clamp(0.0, max),
        )
    }

    pub fn focus_key(base: &str, id: &str) -> String {
        format!("{base}.item.{id}")
    }

    fn act(&mut self, i: usize, press: bool) -> Option<AppTreeEvent> {
        let row = &self.rows[i];
        if self.disabled || row.disabled {
            return None;
        }
        let branch = row.end > i + 1;
        let press = press && (!branch || self.selectable_branches);
        if !press && !branch {
            return None;
        }
        let focus = row.id.clone();
        let expanded = branch.then(|| {
            let opening = !self.open.remove(&i);
            if opening {
                self.open.insert(i);
            }
            self.rebuild();
            opening
        });
        if press {
            if !self.multiple {
                self.selected.clear();
            }
            if let Some(at) = self.selected.iter().position(|id| *id == focus) {
                self.selected.remove(at);
            } else {
                self.selected.push(focus.clone());
            }
        }
        Some(AppTreeEvent {
            focus,
            expanded,
            pressed: press,
        })
    }

    /// A disclosure changes expansion alone. Pressing the label also selects.
    pub fn event(&mut self, base: &str, command: &Command) -> Option<AppTreeEvent> {
        let Command::Click { key } = command else {
            return None;
        };
        let suffix = key.strip_prefix(base)?;
        let (id, press) = match suffix.strip_prefix(".item.") {
            Some(id) => (id, true),
            None => (suffix.strip_prefix(".toggle.")?, false),
        };
        let index = self.visible[self.position(id)?];
        self.act(index, press)
    }

    /// Route arrows before default focus traversal. Return the visible target
    /// so the host can reveal it even when it was not mounted in this frame.
    pub fn key(&mut self, id: &str, key: KeyInput) -> Option<AppTreeEvent> {
        if self.disabled {
            return None;
        }
        let pos = self.position(id)?;
        let i = self.visible[pos];
        let row = &self.rows[i];
        let enabled = |j: &usize| !self.rows[*j].disabled;
        let forward = if self.rtl {
            KeyInput::Left
        } else {
            KeyInput::Right
        };
        let dest = match key {
            KeyInput::Enter | KeyInput::Space => return self.act(i, true),
            KeyInput::Home => self.visible.iter().copied().find(enabled)?,
            KeyInput::End => self.visible.iter().rev().copied().find(enabled)?,
            KeyInput::Up => self.visible[..pos].iter().rev().copied().find(enabled)?,
            KeyInput::Down => self.visible[pos + 1..].iter().copied().find(enabled)?,
            k if k == forward => {
                if !self.open.contains(&i) {
                    return self.act(i, false);
                }
                self.visible[pos + 1..]
                    .iter()
                    .copied()
                    .take_while(|j| *j < row.end)
                    .find(|j| self.rows[*j].parent == Some(i) && enabled(j))?
            }
            KeyInput::Left | KeyInput::Right => {
                if self.open.contains(&i) {
                    return self.act(i, false);
                }
                row.parent.filter(enabled)?
            }
            _ => return None,
        };
        Some(AppTreeEvent {
            focus: self.rows[dest].id.clone(),
            expanded: None,
            pressed: false,
        })
    }

    pub fn view(&self, base: &str, width: f64, viewport: f64, scroll: f64) -> View {
        AppDataList::new(Self::ROW_HEIGHT, 2).view_sized(
            base,
            self.visible.len(),
            scroll,
            viewport,
            width,
            |pos| {
                let i = self.visible[pos];
                let row = &self.rows[i];
                let id = &row.id;
                let branch = row.end > i + 1;
                let open = self.open.contains(&i);
                let selected = self.selected.contains(id);
                let disabled = self.disabled || row.disabled;
                let indent = (row.depth as f32 * 16.0).min((width as f32 - 112.0).max(0.0));
                let spacer = View::group(format!("{base}.indent.{id}"), []).with_layout(Layout {
                    width: Some(indent + if branch { 0.0 } else { 40.0 }),
                    ..Default::default()
                });
                let style = if selected {
                    ButtonStyle::Tonal
                } else {
                    ButtonStyle::Text
                };
                let mut label = View::button(Self::focus_key(base, id), &row.label, style)
                    .disabled(disabled)
                    .with_layout(Layout {
                        grow: 1.0,
                        height: Some(40.0),
                        ..Default::default()
                    });
                if !branch || self.selectable_branches {
                    label = label.with_semantic_selected(selected);
                }
                let mut children = vec![spacer];
                if branch {
                    let arrow = if open {
                        "▾"
                    } else if self.rtl {
                        "◂"
                    } else {
                        "▸"
                    };
                    children.push(
                        View::button(format!("{base}.toggle.{id}"), arrow, ButtonStyle::Text)
                            .with_semantic_expanded(open)
                            .with_semantic_value(&row.label)
                            .disabled(disabled)
                            .with_layout(Layout {
                                width: Some(40.0),
                                height: Some(40.0),
                                ..Default::default()
                            }),
                    );
                    label = label.with_semantic_expanded(open);
                }
                children.push(label);
                View::group(format!("{base}.row.{id}"), children).with_layout(Layout {
                    direction: Direction::Row,
                    rtl: self.rtl,
                    ..Default::default()
                })
            },
        )
    }
}
