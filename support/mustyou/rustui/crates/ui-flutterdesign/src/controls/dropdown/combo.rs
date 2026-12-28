//! Editable Material Plus combobox. The field keeps text focus;
//! the anchored dropdown owns placement, animation, clipping and scrolling.
use super::{AppAnchoredDropdown, AppDropdownItem, DropdownUiContent, DropdownUiOptions};
use crate::controls::StyledTextMeasure;
use ui_core::{AbsolutePosition, ColorRole, Command, KeyInput, Layout, MaterialIcon, View, Widget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppComboEvent {
    Opened,
    Changed(String),
    Highlighted(String),
    Selected(String),
    SelectionChanged(Vec<String>),
    Focus(String),
    Cancelled,
}

pub struct AppComboBox {
    options: Vec<AppDropdownItem<String>>,
    menu: AppAnchoredDropdown<String>,
    query: String,
    label: String,
    ids: Vec<String>,
    chosen: Option<Vec<String>>,
    chip_offset: f64,
}

impl AppComboBox {
    pub fn new(
        label: impl Into<String>,
        options: Vec<AppDropdownItem<String>>,
    ) -> Result<Self, String> {
        let mut ids = std::collections::HashSet::new();
        for item in &options {
            if item.value.is_empty() || !ids.insert(&item.value) {
                return Err(item.value.clone());
            }
        }
        Ok(Self {
            label: label.into(),
            options,
            menu: AppAnchoredDropdown::new(Vec::new()),
            ids: Vec::new(),
            chosen: None,
            chip_offset: 0.0,
            query: String::new(),
        })
    }

    pub fn multiple(
        label: impl Into<String>,
        options: Vec<AppDropdownItem<String>>,
    ) -> Result<Self, String> {
        let mut combo = Self::new(label, options)?;
        combo.chosen = Some(Vec::new());
        Ok(combo)
    }

    pub fn values(&self) -> &[String] {
        self.chosen.as_deref().unwrap_or(self.menu.value.as_slice())
    }

    pub fn text(&self) -> &str {
        &self.query
    }
    pub fn value(&self) -> Option<&str> {
        self.menu.value.as_deref()
    }
    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }
    pub fn is_animating(&self) -> bool {
        self.menu.is_animating()
    }
    pub fn advance(&mut self, seconds: f64, reduced: bool) {
        self.menu.advance(seconds, reduced);
    }
    pub fn highlighted(&self) -> Option<&str> {
        if !self.is_open() {
            return None;
        }
        self.ids.get(self.menu.focus_index?).map(String::as_str)
    }

    fn restore(&mut self) {
        self.query = self
            .options
            .iter()
            .find(|item| Some(&item.value) == self.menu.value.as_ref())
            .map(|item| item.label.clone())
            .unwrap_or_default();
    }

    fn populate(&mut self, typed: bool) {
        let query = if typed {
            self.query.trim().to_lowercase()
        } else {
            String::new()
        };
        self.menu.items = self
            .options
            .iter()
            .filter(|option| query.is_empty() || option.label.to_lowercase().contains(&query))
            .cloned()
            .collect();
        self.ids = self
            .menu
            .items
            .iter()
            .map(|item| item.value.clone())
            .collect();
        if self.menu.items.is_empty() {
            let mut empty = AppDropdownItem::new(String::new(), "没有匹配项");
            empty.enabled = false;
            self.menu.items.push(empty);
        }
        self.menu.scroll_offset = None;
        self.menu.anchor_index = None;
    }

    /// Use on field focus, including a pointer tap that only moves the caret.
    pub fn open(&mut self, reduced: bool) -> Option<AppComboEvent> {
        if self.is_open() {
            return None;
        }
        self.populate(false);
        self.menu.open(reduced)?;
        self.menu.focus_index = self
            .menu
            .items
            .iter()
            .position(|item| item.enabled && self.values().contains(&item.value));
        Some(AppComboEvent::Opened)
    }

    pub fn cancel(&mut self, reduced: bool) -> Option<AppComboEvent> {
        self.menu.close(reduced)?;
        self.restore();
        Some(AppComboEvent::Cancelled)
    }

    fn select(&mut self, index: usize, reduced: bool) -> Option<AppComboEvent> {
        if let Some(chosen) = &mut self.chosen {
            let item = self.menu.items.get(index)?;
            if !item.enabled || !self.menu.is_open() {
                return None;
            }
            let value = item.value.clone();
            if let Some(at) = chosen.iter().position(|id| id == &value) {
                chosen.remove(at);
            } else {
                chosen.push(value.clone());
            }
            let event = AppComboEvent::SelectionChanged(chosen.clone());
            self.query.clear();
            self.populate(false);
            self.menu.focus_index = self.ids.iter().position(|id| id == &value);
            self.menu.anchor_index = self.menu.focus_index;
            return Some(event);
        }
        let super::DropdownOutput::Selected(value) = self.menu.select(index, reduced)? else {
            return None;
        };
        self.menu.value = Some(value.clone());
        self.restore();
        Some(AppComboEvent::Selected(value))
    }

    fn remove_chip(&mut self, id: &str) -> Option<AppComboEvent> {
        if self.highlighted() == Some(id) {
            self.menu.focus_index = None;
        }
        let chosen = self.chosen.as_mut()?;
        let at = chosen.iter().position(|item| item == id)?;
        chosen.remove(at);
        Some(AppComboEvent::SelectionChanged(chosen.clone()))
    }

    /// Route horizontal keys with the actual caret. At the field start,
    /// moving back in the writing direction enters the last chip.
    pub fn chip_key(
        &mut self,
        base: &str,
        focused: &str,
        key: KeyInput,
        at_start: bool,
        rtl: bool,
        composing: bool,
    ) -> Option<AppComboEvent> {
        if composing {
            return None;
        }
        let previous = if rtl { KeyInput::Right } else { KeyInput::Left };
        let next = if rtl { KeyInput::Left } else { KeyInput::Right };
        let chosen = self.chosen.as_ref()?;
        let suffix = focused.strip_prefix(base)?;
        let focus = |id: &str| AppComboEvent::Focus(format!("{base}/chip/{id}"));
        if suffix == "/field" {
            return (key == previous && at_start)
                .then(|| chosen.last().map(|id| focus(id)))
                .flatten();
        }
        let id = suffix.strip_prefix("/chip/")?;
        let i = chosen.iter().position(|v| v == id)?;
        if key == previous {
            return Some(focus(&chosen[i.saturating_sub(1)]));
        }
        if key == next {
            return Some(chosen.get(i + 1).map_or_else(
                || AppComboEvent::Focus(format!("{base}/field")),
                |v| focus(v),
            ));
        }
        if matches!(key, KeyInput::Backspace | KeyInput::Delete) {
            return self.remove_chip(id);
        }
        None
    }

    /// Resolve the post-reconcile focus for a removed chip by its old index.
    pub fn focus_after_removal(&self, base: &str, index: usize) -> String {
        let selected = self.values();
        if selected.is_empty() {
            format!("{base}/field")
        } else {
            format!("{base}/chip/{}", selected[index.min(selected.len() - 1)])
        }
    }

    /// Handle committed edits only. Closing without a selection restores
    /// the last committed label. Use cancel on blur outside the popup.
    pub fn event(&mut self, base: &str, command: &Command, reduced: bool) -> Option<AppComboEvent> {
        match command {
            Command::ChangeText { key, value } if key.strip_prefix(base) == Some("/field") => {
                self.query.clone_from(value);
                self.populate(true);
                self.menu.open(reduced);
                self.menu.focus_index = self.menu.items.iter().position(|item| item.enabled);
                self.menu.anchor_index = self.menu.focus_index;
                Some(AppComboEvent::Changed(value.clone()))
            }
            Command::Back => self.cancel(reduced),
            Command::Click { key } => {
                let suffix = key.strip_prefix(base)?;
                if let Some(id) = suffix.strip_prefix("/chip/") {
                    return self.remove_chip(id);
                }
                if suffix == "/barrier" {
                    return self.cancel(reduced);
                }
                let id = suffix.strip_prefix("/item/id/")?;
                let index = self.ids.iter().position(|s| s == id)?;
                self.select(index, reduced)
            }
            _ => None,
        }
    }

    /// Pass composition state from the focused editor. Never consume text
    /// navigation or the commit key while the input method owns them.
    pub fn key(&mut self, key: KeyInput, composing: bool, reduced: bool) -> Option<AppComboEvent> {
        if composing {
            return None;
        }
        match key {
            KeyInput::Backspace if self.query.is_empty() && self.chosen.is_some() => {
                let id = self.values().last()?.clone();
                self.remove_chip(&id)
            }
            KeyInput::Escape => self.cancel(reduced),
            KeyInput::Enter => self.select(self.menu.focus_index?, reduced),
            KeyInput::Up | KeyInput::Down => {
                let opened = self.open(reduced);
                if opened.is_some() && self.highlighted().is_some() {
                    return opened;
                }
                let count = self.menu.items.len();
                let down = key == KeyInput::Down;
                let start =
                    self.menu
                        .focus_index
                        .unwrap_or(if down { count.saturating_sub(1) } else { 0 });
                for offset in 1..=count {
                    let i = if down {
                        (start + offset) % count
                    } else {
                        (start + count - offset) % count
                    };
                    if self.menu.items[i].enabled {
                        self.menu.focus_index = Some(i);
                        self.menu.anchor_index = Some(i);
                        self.menu.scroll_offset = None;
                        return Some(AppComboEvent::Highlighted(self.ids[i].clone()));
                    }
                }
                opened
            }
            _ => None,
        }
    }

    pub fn scroll(&mut self, options: DropdownUiOptions<'_>, delta: f64) {
        let layout = self.menu.geometry(
            options.trigger + ui_render::Point::new(0.0, self.chip_offset).to_vec2(),
            options.viewport,
            options.insets,
            options.rtl,
        );
        self.menu.scroll(delta, &layout);
    }

    /// The editor sits above the outside-tap barrier, so typing, caret movement
    /// and selection continue to reach the same field while the popup is open.
    pub fn view(
        &mut self,
        options: DropdownUiOptions<'_>,
        measure: &mut StyledTextMeasure<'_>,
    ) -> View {
        let base = options.base;
        let mut chips = Vec::new();
        self.chip_offset = 0.0;
        if let Some(chosen) = &self.chosen {
            let slot = options.trigger;
            let mut x = 0.0;
            let mut y = slot.y0;
            for id in chosen {
                let item = self
                    .options
                    .iter()
                    .find(|s| s.value == *id)
                    .expect("selected option");
                let label = format!("{} ×", item.label);
                let w = (measure(&label, ui_render::TextStyle::new(14.0)).width + 32.0)
                    .min(slot.width());
                if x > 0.0 && x + w > slot.width() {
                    x = 0.0;
                    y += 36.0;
                }
                let left = if options.rtl {
                    slot.x1 - x - w
                } else {
                    slot.x0 + x
                };
                chips.push(
                    View::button(
                        format!("{base}/chip/{id}"),
                        label,
                        ui_core::ButtonStyle::Tonal,
                    )
                    .with_semantic_value(format!("移除 {}", item.label))
                    .with_text_format(ui_core::TextFormat {
                        overflow: ui_core::TextOverflow::Ellipsis,
                        ..Default::default()
                    })
                    .with_layout(Layout {
                        width: Some(w as f32),
                        height: Some(32.0),
                        absolute: Some(AbsolutePosition {
                            left: left as f32,
                            top: y as f32,
                        }),
                        ..Default::default()
                    }),
                );
                x += w + 4.0;
            }
            if !chosen.is_empty() {
                self.chip_offset = y - slot.y0 + 36.0;
            }
        }
        let options = DropdownUiOptions {
            trigger: options.trigger + ui_render::Point::new(0.0, self.chip_offset).to_vec2(),
            item_ids: &self.ids,
            ..options
        };
        let trigger = options.trigger;
        let mut content = DropdownUiContent::default();
        if let Some(i) = self.menu.focus_index.filter(|i| *i < self.ids.len()) {
            content.item_leading.resize(i + 1, None);
            content.item_leading[i] = Some(View::new(
                format!("{base}/current"),
                Widget::Icon {
                    icon: if options.rtl {
                        MaterialIcon::ChevronLeftRounded
                    } else {
                        MaterialIcon::ChevronRightRounded
                    },
                    size: 18.0,
                    color: ColorRole::Primary,
                },
            ));
        }
        let popup = self.menu.selection_overlay(
            options,
            &content,
            measure,
            self.chosen.as_deref(),
            &mut chips,
        );
        let field = View::new(
            format!("{base}/field"),
            Widget::Input {
                label: self.label.clone(),
                value: self.query.clone(),
                hint: String::new(),
                multiline: false,
            },
        )
        .with_semantic_expanded(self.is_open())
        .with_layout(Layout {
            width: Some(trigger.width() as f32),
            height: Some(trigger.height() as f32),
            rtl: options.rtl,
            absolute: Some(AbsolutePosition {
                left: trigger.x0 as f32,
                top: trigger.y0 as f32,
            }),
            ..Default::default()
        });
        View::group(base, popup.into_iter().chain(chips).chain([field]))
    }
}
