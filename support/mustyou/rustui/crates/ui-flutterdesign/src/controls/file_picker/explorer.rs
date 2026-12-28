//! Read-only embedded explorer. Reuses file picker requests, native metadata,
//! filters and stale-reply checks. Opening a file is always a host decision.
use super::{
    AppFileEntry, AppFileFilter, AppFilePickerDialog, FileBrowserRequest, FileBrowserResponse,
};
use crate::data_ext::AppDataList;
use ui_core::{ButtonStyle, Command, Direction, Layout, View, Widget};

#[derive(Debug, PartialEq, Eq)]
pub enum AppExplorerEvent {
    Request(FileBrowserRequest),
    Open(AppFileEntry),
    Selected(String),
    Filtered,
}

pub struct AppFileExplorer {
    browser: AppFilePickerDialog,
    history: Vec<String>,
    cursor: usize,
    query: String,
    visible: Vec<usize>,
}

impl AppFileExplorer {
    pub fn new(filters: Vec<AppFileFilter>) -> Self {
        Self {
            browser: AppFilePickerDialog::new(filters, "文件".into()),
            history: Vec::new(),
            cursor: 0,
            query: String::new(),
            visible: Vec::new(),
        }
    }

    pub fn current_path(&self) -> Option<&str> {
        self.browser.current_path.as_deref()
    }
    pub fn selected(&self) -> Option<&AppFileEntry> {
        self.browser.selected.as_ref()
    }
    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    fn load(&mut self, path: String) -> FileBrowserRequest {
        self.visible.clear();
        self.query.clear();
        self.browser.open_directory(path)
    }

    fn remember(&mut self, path: &str) {
        if self
            .history
            .get(self.cursor)
            .is_none_or(|current| current != path)
        {
            self.history.truncate(self.cursor + 1);
            self.history.push(path.to_owned());
            self.cursor = self.history.len() - 1;
        }
    }

    pub fn navigate(&mut self, path: String) -> FileBrowserRequest {
        self.remember(&path);
        self.load(path)
    }

    pub fn apply(&mut self, response: FileBrowserResponse) -> Option<FileBrowserRequest> {
        let previous = self.browser.request_id;
        let next = self.browser.apply(response);
        if self.browser.request_id != previous {
            self.visible.clear();
            self.query.clear();
            if let Some(path) = self.browser.current_path.clone() {
                self.remember(&path);
            }
        }
        if !self.browser.loading {
            self.filter();
        }
        next
    }

    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        let filter = self.browser.filters.get(self.browser.filter_index);
        self.visible = self
            .browser
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let accepted = entry.is_directory || filter.is_none_or(|f| f.accepts(&entry.name));
                (accepted && (query.is_empty() || entry.name.to_lowercase().contains(&query)))
                    .then_some(index)
            })
            .collect();
        if let Some(selected) = &self.browser.selected
            && !self
                .visible
                .iter()
                .any(|i| self.browser.entries[*i].path == selected.path)
        {
            self.browser.selected = None;
        }
    }

    pub fn event(&mut self, base: &str, command: &Command) -> Option<AppExplorerEvent> {
        let action = match command {
            Command::ChangeText { key, value } if key.strip_prefix(base) == Some(".search") => {
                self.query.clone_from(value);
                if !self.browser.loading {
                    self.filter();
                }
                return Some(AppExplorerEvent::Filtered);
            }
            Command::Click { key } => key.strip_prefix(base)?,
            Command::Back => ".back",
            _ => return None,
        };
        let request = match action {
            ".back" if self.cursor > 0 => {
                self.cursor -= 1;
                self.load(self.history[self.cursor].clone())
            }
            ".forward" if self.cursor + 1 < self.history.len() => {
                self.cursor += 1;
                self.load(self.history[self.cursor].clone())
            }
            ".refresh" => {
                self.visible.clear();
                self.browser.refresh()?
            }
            ".up" if !self.browser.loading => {
                let next = self.browser.go_up()?;
                if let FileBrowserRequest::List { path, .. } = &next {
                    self.visible.clear();
                    self.query.clear();
                    self.remember(path);
                }
                next
            }
            _ if self.browser.loading => return None,
            ".open" => return self.selected().cloned().map(AppExplorerEvent::Open),
            _ => {
                if let Some(index) = action.strip_prefix(".filter.") {
                    let index = index.parse().ok()?;
                    self.browser.filters.get(index)?;
                    self.browser.set_filter(index);
                    self.filter();
                    return Some(AppExplorerEvent::Filtered);
                }
                let path = action.strip_prefix(".path.")?;
                let entry = self
                    .visible
                    .iter()
                    .map(|i| &self.browser.entries[*i])
                    .find(|e| e.path == path)?;
                if !entry.is_directory {
                    self.browser.selected = Some(entry.clone());
                    return Some(AppExplorerEvent::Selected(path.to_owned()));
                }
                self.navigate(path.to_owned())
            }
        };
        Some(AppExplorerEvent::Request(request))
    }

    pub fn view(&self, base: &str, width: f64, viewport: f64, scroll: f64) -> View {
        let button = |key: &str, label: &str, disabled: bool| {
            View::button(format!("{base}.{key}"), label, ButtonStyle::Text).disabled(disabled)
        };
        let mut actions = vec![
            button("back", "后退", self.cursor == 0),
            button("forward", "前进", self.cursor + 1 >= self.history.len()),
            button(
                "up",
                "上级",
                self.browser.loading || self.browser.parent_path == Some(None),
            ),
            button("refresh", "刷新", self.current_path().is_none()),
            button(
                "open",
                "打开",
                self.selected().is_none() || self.browser.loading,
            ),
        ];
        for (i, filter) in self.browser.filters.iter().enumerate() {
            actions.push(
                button(&format!("filter.{i}"), &filter.label, self.browser.loading)
                    .with_semantic_selected(i == self.browser.filter_index),
            );
        }
        let toolbar = View::group(format!("{base}.bar"), actions).with_layout(Layout {
            direction: Direction::Row,
            gap: 4.0,
            ..Default::default()
        });
        let search = View::new(
            format!("{base}.search"),
            Widget::Input {
                label: "查找".into(),
                value: self.query.clone(),
                hint: "当前目录".into(),
                multiline: false,
            },
        );
        let mut nodes = vec![
            toolbar,
            View::text(
                format!("{base}.location"),
                self.current_path().unwrap_or_default(),
                14.0,
            ),
            search,
        ];
        if let Some(error) = &self.browser.error {
            nodes.push(View::text(format!("{base}.error"), &error.message, 14.0));
        }
        if self.browser.loading {
            nodes.push(View::text(format!("{base}.loading"), "正在读取目录", 14.0));
        } else if self.visible.is_empty() && self.browser.error.is_none() {
            nodes.push(View::text(format!("{base}.empty"), "没有匹配项", 14.0));
        } else {
            let list = AppDataList::new(40.0, 2).view_sized(
                &format!("{base}.rows"),
                self.visible.len(),
                scroll,
                viewport,
                width,
                |row| {
                    let entry = &self.browser.entries[self.visible[row]];
                    let selected = self.selected().is_some_and(|s| s.path == entry.path);
                    let label = if entry.is_directory {
                        format!("{} /", entry.name)
                    } else if let Some(n) = entry.size {
                        format!("{}  {n} B", entry.name)
                    } else {
                        entry.name.clone()
                    };
                    View::button(
                        format!("{base}.path.{}", entry.path),
                        label,
                        if selected {
                            ButtonStyle::Tonal
                        } else {
                            ButtonStyle::Text
                        },
                    )
                    .with_semantic_selected(selected)
                },
            );
            nodes.push(list.with_layout(Layout {
                height: Some(viewport as f32),
                width: Some(width as f32),
                ..Default::default()
            }));
        }
        View::group(base, nodes).with_layout(Layout {
            gap: 4.0,
            ..Default::default()
        })
    }
}
