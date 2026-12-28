//! Searchable tree picker. Search expansion is temporary, selection is not.
use super::{AppTreeEvent, AppTreeItem, AppTreeView};
use crate::controls::{AppAnchoredDropdown, DropdownUiOptions};
use std::collections::HashSet;
use ui_core::{AbsolutePosition, ButtonStyle, ColorRole, Command, KeyInput, Layout, View, Widget};
use ui_render::Rect;

#[derive(Debug, PartialEq, Eq)]
pub enum AppTreeSelectEvent {
    Opened,
    Closed,
    Filtered,
    Tree(AppTreeEvent),
}

pub struct AppTreeSelect {
    label: String,
    tree: AppTreeView,
    popup: AppAnchoredDropdown<String>,
    query: String,
    saved: Option<HashSet<usize>>,
    pub close_on_select: bool,
}

impl AppTreeSelect {
    pub fn new(
        label: impl Into<String>,
        items: Vec<AppTreeItem>,
        multiple: bool,
    ) -> Result<Self, String> {
        let mut tree = AppTreeView::new(items, multiple)?;
        tree.selectable_branches = false;
        Ok(Self {
            label: label.into(),
            tree,
            popup: AppAnchoredDropdown::new(Vec::new()),
            query: String::new(),
            saved: None,
            close_on_select: !multiple,
        })
    }

    pub fn selectable_branches(mut self, selectable: bool) -> Self {
        self.tree.selectable_branches = selectable;
        self
    }

    pub fn tree(&self) -> &AppTreeView {
        &self.tree
    }
    pub fn is_open(&self) -> bool {
        self.popup.is_open()
    }
    pub fn is_animating(&self) -> bool {
        self.popup.is_animating()
    }
    pub fn advance(&mut self, seconds: f64, reduced: bool) {
        self.popup.advance(seconds, reduced);
    }

    fn filter(&mut self, query: &str) {
        self.query = query.to_owned();
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            if let Some(saved) = self.saved.take() {
                self.tree.open = saved;
                self.tree.included = None;
                self.tree.rebuild();
            }
            return;
        }
        if self.saved.is_none() {
            self.saved = Some(std::mem::take(&mut self.tree.open));
        }
        let rows = &self.tree.rows;
        let mut keep = vec![false; rows.len()];
        // Preorder ranges keep an entire subtree when the branch itself matches.
        let mut until = 0;
        for (i, row) in rows.iter().enumerate() {
            if i >= until && row.label.to_lowercase().contains(&needle) {
                until = row.end;
            }
            keep[i] = i < until;
        }
        self.tree.open.clear();
        for (i, row) in rows.iter().enumerate().rev() {
            if keep[i] {
                if let Some(parent) = row.parent {
                    keep[parent] = true;
                    self.tree.open.insert(parent);
                }
            }
        }
        self.tree.included = Some(keep);
        self.tree.rebuild();
    }

    fn close(&mut self, reduced: bool) -> Option<AppTreeSelectEvent> {
        self.popup.close(reduced)?;
        Some(AppTreeSelectEvent::Closed)
    }

    fn apply(&mut self, event: AppTreeEvent, reduced: bool) -> AppTreeSelectEvent {
        if event.pressed && self.close_on_select {
            self.close(reduced);
        }
        AppTreeSelectEvent::Tree(event)
    }

    pub fn event(
        &mut self,
        base: &str,
        command: &Command,
        reduced: bool,
    ) -> Option<AppTreeSelectEvent> {
        match command {
            Command::Click { key } if key.strip_prefix(base) == Some(".trigger") => {
                if self.is_open() {
                    return self.close(reduced);
                }
                self.filter("");
                self.popup.open(reduced)?;
                Some(AppTreeSelectEvent::Opened)
            }
            _ if !self.is_open() => None,
            Command::Back => self.close(reduced),
            Command::Click { key } if key.strip_prefix(base) == Some(".barrier") => {
                self.close(reduced)
            }
            Command::ChangeText { key, value } if key.strip_prefix(base) == Some(".search") => {
                self.filter(value);
                Some(AppTreeSelectEvent::Filtered)
            }
            _ => {
                let event = self.tree.event(base, command)?;
                Some(self.apply(event, reduced))
            }
        }
    }

    /// With no row focus, Down enters the filtered results from the editor.
    pub fn key(
        &mut self,
        id: Option<&str>,
        key: KeyInput,
        composing: bool,
        reduced: bool,
    ) -> Option<AppTreeSelectEvent> {
        if !self.is_open() || composing {
            return None;
        }
        if key == KeyInput::Escape {
            return self.close(reduced);
        }
        let event = match id {
            Some(id) => self.tree.key(id, key)?,
            None if key == KeyInput::Down => {
                let i = *self.tree.visible.first()?;
                let id = self.tree.rows[i].id.clone();
                self.tree.key(&id, KeyInput::Home)?
            }
            None => return None,
        };
        Some(self.apply(event, reduced))
    }

    pub fn view(&mut self, options: DropdownUiOptions<'_>, scroll: f64) -> View {
        let base = options.base;
        let at = |rect: Rect| Layout {
            absolute: Some(AbsolutePosition {
                left: rect.x0 as f32,
                top: rect.y0 as f32,
            }),
            width: Some(rect.width() as f32),
            height: Some(rect.height() as f32),
            ..Default::default()
        };
        self.tree.rtl = options.rtl;
        let labels = self
            .tree
            .selected
            .iter()
            .map(|id| self.tree.rows[self.tree.indices[id]].label.as_str())
            .collect::<Vec<_>>();
        let text = if labels.is_empty() {
            self.label.clone()
        } else {
            labels.join("，")
        };
        let trigger = View::button(format!("{base}.trigger"), text, ButtonStyle::Outlined)
            .with_semantic_expanded(self.is_open())
            .with_layout(at(options.trigger));
        let mut nodes = vec![trigger];
        if self.popup.overlay_visible() {
            let count = self.tree.visible_count();
            let preferred = (count.max(1) + 1) as f64 * AppTreeView::ROW_HEIGHT;
            let geometry = self.popup.content_geometry(
                options.trigger,
                options.viewport,
                options.insets,
                options.rtl,
                Some(preferred),
            );
            let bounds = self.popup.current_rect(&geometry);
            let width = geometry.menu.width();
            let viewport = (geometry.menu.height() - AppTreeView::ROW_HEIGHT).max(0.0);
            let search = View::new(
                format!("{base}.search"),
                Widget::Input {
                    label: format!("搜索{}", self.label),
                    value: self.query.clone(),
                    hint: String::new(),
                    multiline: false,
                },
            )
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(40.0),
                rtl: options.rtl,
                ..Default::default()
            });
            let body = if count == 0 {
                View::text(format!("{base}.empty"), "没有匹配项", 14.0)
            } else {
                self.tree.view(base, width, viewport, scroll)
            };
            let content =
                View::group(format!("{base}.content"), [search, body]).with_layout(at(geometry
                    .menu
                    - ui_render::Point::new(bounds.x0, bounds.y0).to_vec2()));
            let mut menu = View::new(
                format!("{base}.popup"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainer,
                    radius: 12.0,
                },
            )
            .with_layout(at(bounds))
            .with_children([content])
            .with_pointer_barrier()
            .with_hard_clip_rect();
            if self.is_open() {
                nodes.push(
                    View::new(
                        format!("{base}.barrier"),
                        Widget::HitTarget {
                            label: "关闭选择".into(),
                        },
                    )
                    .with_layout(at(options.viewport))
                    .with_semantics_excluded(),
                );
            } else {
                menu = menu.with_input_excluded();
            }
            nodes.push(menu);
        }
        View::group(format!("{base}.picker"), nodes)
    }
}
