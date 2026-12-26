//! Flutter `VirtualControlMacroEditorSheet` with shared dropdowns, settings
//! tiles, inputs, cards and expressive buttons.

use std::{
    collections::{HashMap, HashSet},
    time::{SystemTime, UNIX_EPOCH},
};

use rustui::{
    core::{
        AbsolutePosition, ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size,
        Snapshot, TextFormat, View, Widget,
        model::TextOverflow,
    },
    flutterdesign::{
        controls::{
            AppAnchoredDropdown, AppDropdownItem, AppTextButtonIcon, DropdownOutput,
            DropdownUiContent, DropdownUiOptions,
        },
        settings::{
            AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition,
        },
        settings_tiles::AppSettingsTile,
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    render::{CpuRenderer, Rect as DrawRect, Size as DrawSize, TextStyle},
};

use crate::virtual_controls::{
    VirtualControlMacro, VirtualControlMacroPath, VirtualControlMacroPoint,
    VirtualControlMacroStep, VirtualControlMacroStepType,
};

const SHEET_KEY: &str = "virtual-controls.macro-editor.sheet";
const ADD_MENU_BASE: &str = "macro-add-action-menu";
const TOGGLE_PREFIX: &str = "macro-step-";
const TYPE_PREFIX: &str = "macro-type-";
const X_PREFIX: &str = "macro-x-";
const Y_PREFIX: &str = "macro-y-";
const DURATION_PREFIX: &str = "macro-duration-";
const INTERVAL_PREFIX: &str = "macro-interval-";
const KEYS_PREFIX: &str = "macro-keys-";
const LOOP_COUNT_KEY: &str = "macro-loop-count";
const LOOP_SWITCH_KEY: &str = "macro-infinite-loop";
const ADD_POINTER_PREFIX: &str = "macro-add-pointer-";
const REMOVE_POINTER_PREFIX: &str = "macro-remove-pointer-";
const SAVE_KEY: &str = "save-macro";
const CANCEL_KEY: &str = "macro-editor-cancel";

#[derive(Clone, Debug, PartialEq)]
pub enum MacroEditorOutcome {
    Unchanged,
    Changed,
    Cancelled,
    Saved(VirtualControlMacro),
}

struct MacroDropdown {
    base: String,
    menu: AppAnchoredDropdown<String>,
    item_ids: Vec<String>,
    trigger: DrawRect,
}

pub struct VirtualControlMacroEditorUi {
    target_element_id: String,
    macro_: VirtualControlMacro,
    next_id: u64,
    expanded: HashSet<String>,
    drafts: HashMap<String, String>,
    dropdowns: HashMap<String, MacroDropdown>,
    viewport: DrawRect,
}

impl VirtualControlMacroEditorUi {
    pub fn new(target_element_id: String, initial: VirtualControlMacro) -> Self {
        let macro_ = initial.normalized();
        let mut expanded = HashSet::new();
        if let Some(first) = macro_.steps.first() {
            expanded.insert(first.id.clone());
        }
        Self {
            target_element_id,
            macro_,
            next_id: 1,
            expanded,
            drafts: HashMap::new(),
            dropdowns: HashMap::new(),
            viewport: DrawRect::new(0.0, 0.0, 1280.0, 820.0),
        }
    }

    pub fn target_element_id(&self) -> &str {
        &self.target_element_id
    }

    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = DrawRect::new(0.0, 0.0, f64::from(width), f64::from(height));
    }

    pub fn advance(&mut self, elapsed: std::time::Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            std::time::Duration::ZERO
        } else {
            elapsed
        };
        let mut active = false;
        for state in self.dropdowns.values_mut() {
            let was_visible = state.menu.overlay_visible();
            state.menu.advance(elapsed.as_secs_f64(), reduce_motion);
            active |= was_visible || state.menu.overlay_visible();
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.dropdowns
            .values()
            .any(|state| state.menu.is_animating())
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        let mut changed = false;
        for state in self.dropdowns.values_mut() {
            let trigger_key = format!("{}/trigger", state.base);
            let Some(node) = snapshot.nodes.iter().find(|node| node.key == trigger_key) else {
                continue;
            };
            let bounds = node.bounds;
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                continue;
            }
            let next = DrawRect::new(
                f64::from(bounds.x),
                f64::from(bounds.y),
                f64::from(bounds.x + bounds.width),
                f64::from(bounds.y + bounds.height),
            );
            if (state.trigger.x0 - next.x0).abs() > 0.25
                || (state.trigger.y0 - next.y0).abs() > 0.25
                || (state.trigger.width() - next.width()).abs() > 0.25
                || (state.trigger.height() - next.height()).abs() > 0.25
            {
                state.trigger = next;
                changed = true;
            }
        }
        changed
    }

    pub fn update(
        &mut self,
        command: &Command,
        reduce_motion: bool,
    ) -> MacroEditorOutcome {
        if let Some((id, value)) = self.dispatch_dropdown(command, reduce_motion) {
            if !value.is_empty() {
                if id == ADD_MENU_BASE {
                    if let Some(step_type) = parse_step_type(&value) {
                        self.add_step(step_type);
                    }
                } else if let Some(step_id) = id.strip_prefix(TYPE_PREFIX)
                    && let Some(step_type) = parse_step_type(&value)
                {
                    self.change_step_type(step_id, step_type);
                }
            }
            return MacroEditorOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == CANCEL_KEY)
        {
            return MacroEditorOutcome::Cancelled;
        }
        if matches!(command, Command::Click { key } if key == SAVE_KEY) {
            if self.macro_.steps.is_empty() {
                return MacroEditorOutcome::Unchanged;
            }
            return MacroEditorOutcome::Saved(self.macro_.normalized());
        }
        match command {
            Command::Click { key } => self.handle_click(key),
            Command::ChangeBool { key, value } if key == LOOP_SWITCH_KEY => {
                self.macro_.infinite_loop = *value;
                MacroEditorOutcome::Changed
            }
            Command::ChangeText { key, value } => self.handle_text(key, value),
            _ => MacroEditorOutcome::Unchanged,
        }
    }

    fn dispatch_dropdown(
        &mut self,
        command: &Command,
        reduce_motion: bool,
    ) -> Option<(String, String)> {
        let ids: Vec<String> = self.dropdowns.keys().cloned().collect();
        for id in ids {
            let viewport = self.viewport;
            let dispatch = {
                let Some(dropdown) = self.dropdowns.get_mut(&id) else {
                    continue;
                };
                let mut options =
                    DropdownUiOptions::new(&dropdown.base, dropdown.trigger, viewport);
                options.reduced_motion = reduce_motion;
                options.item_ids = &dropdown.item_ids;
                options.text_format = Some(dropdown_text_format());
                dropdown.menu.handle_command(options, command)
            };
            if dispatch.handled {
                if let Some(DropdownOutput::Selected(value)) = dispatch.output {
                    return Some((id, value));
                }
                return Some((id, String::new()));
            }
        }
        None
    }

    fn handle_click(&mut self, key: &str) -> MacroEditorOutcome {
        if let Some(rest) = key.strip_prefix(TOGGLE_PREFIX)
            && let Some(step_id) = rest.strip_suffix(".toggle")
        {
            if self.expanded.contains(step_id) {
                self.expanded.remove(step_id);
            } else {
                self.expanded.insert(step_id.to_owned());
            }
            return MacroEditorOutcome::Changed;
        }
        if let Some(rest) = key.strip_prefix(TOGGLE_PREFIX) {
            if let Some(step_id) = rest.strip_suffix(".up") {
                if let Some(index) = self.step_index(step_id)
                    && index > 0
                {
                    self.macro_.steps.swap(index, index - 1);
                }
                return MacroEditorOutcome::Changed;
            }
            if let Some(step_id) = rest.strip_suffix(".down") {
                if let Some(index) = self.step_index(step_id)
                    && index + 1 < self.macro_.steps.len()
                {
                    self.macro_.steps.swap(index, index + 1);
                }
                return MacroEditorOutcome::Changed;
            }
            if let Some(step_id) = rest.strip_suffix(".delete") {
                self.macro_.steps.retain(|step| step.id != step_id);
                self.expanded.remove(step_id);
                self.drafts.retain(|key, _| !key.contains(step_id));
                return MacroEditorOutcome::Changed;
            }
        }
        if let Some(step_id) = key.strip_prefix(ADD_POINTER_PREFIX) {
            self.add_pointer(step_id);
            return MacroEditorOutcome::Changed;
        }
        if let Some(rest) = key.strip_prefix(REMOVE_POINTER_PREFIX) {
            if let Some((path_index, step_id)) = rest.split_once(':') {
                if let Ok(path_index) = path_index.parse::<usize>() {
                    self.remove_pointer(step_id, path_index);
                    return MacroEditorOutcome::Changed;
                }
            }
        }
        MacroEditorOutcome::Unchanged
    }

    fn handle_text(&mut self, key: &str, value: &str) -> MacroEditorOutcome {
        if key == LOOP_COUNT_KEY {
            self.drafts.insert(key.to_owned(), value.to_owned());
            if let Ok(count) = value.trim().parse::<i32>() {
                self.macro_.loop_count = count.clamp(1, 9999);
            }
            return MacroEditorOutcome::Changed;
        }
        if let Some(step_id) = key.strip_prefix(KEYS_PREFIX) {
            self.drafts.insert(key.to_owned(), value.to_owned());
            if let Some(step) = self.macro_.steps.iter_mut().find(|step| step.id == step_id) {
                step.keys = value
                    .split(|character: char| character == '+' || character == ',' || character.is_whitespace())
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            return MacroEditorOutcome::Changed;
        }
        if let Some(step_id) = key.strip_prefix(DURATION_PREFIX) {
            self.drafts.insert(key.to_owned(), value.to_owned());
            if let Ok(duration) = value.trim().parse::<i32>()
                && let Some(step) = self.step_mut(step_id)
            {
                step.duration_ms = duration.clamp(0, VirtualControlMacroStep::MAX_TIMING_MS);
            }
            return MacroEditorOutcome::Changed;
        }
        if let Some(step_id) = key.strip_prefix(INTERVAL_PREFIX) {
            self.drafts.insert(key.to_owned(), value.to_owned());
            if let Ok(interval) = value.trim().parse::<i32>()
                && let Some(step) = self.step_mut(step_id)
            {
                step.interval_ms = interval.clamp(0, VirtualControlMacroStep::MAX_TIMING_MS);
            }
            return MacroEditorOutcome::Changed;
        }
        for (prefix, axis_x) in [(X_PREFIX, true), (Y_PREFIX, false)] {
            if let Some(rest) = key.strip_prefix(prefix)
                && let Some((step_id, path_index, point_index)) = self.parse_point_key(rest)
            {
                self.drafts.insert(key.to_owned(), value.to_owned());
                if let Ok(number) = value.trim().parse::<f64>()
                    && let Some(step) = self.step_mut(&step_id)
                    && let Some(path) = step.paths.get_mut(path_index)
                    && let Some(point) = path.points.get_mut(point_index)
                {
                    if axis_x {
                        point.x = number;
                    } else {
                        point.y = number;
                    }
                    *point = point.normalized();
                }
                return MacroEditorOutcome::Changed;
            }
        }
        MacroEditorOutcome::Unchanged
    }

    fn parse_point_key(&self, rest: &str) -> Option<(String, usize, usize)> {
        for step in &self.macro_.steps {
            let prefix = format!("{}-", step.id);
            if let Some(indices) = rest.strip_prefix(&prefix) {
                let mut parts = indices.split('-');
                let path_index = parts.next()?.parse().ok()?;
                let point_index = parts.next()?.parse().ok()?;
                if parts.next().is_none() {
                    return Some((step.id.clone(), path_index, point_index));
                }
            }
        }
        None
    }

    fn step_index(&self, id: &str) -> Option<usize> {
        self.macro_.steps.iter().position(|step| step.id == id)
    }

    fn step_mut(&mut self, id: &str) -> Option<&mut VirtualControlMacroStep> {
        self.macro_.steps.iter_mut().find(|step| step.id == id)
    }

    fn add_step(&mut self, step_type: VirtualControlMacroStepType) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_micros());
        let id = format!("step_{nonce}_{}", self.next_id);
        self.next_id += 1;
        self.macro_
            .steps
            .push(VirtualControlMacroStep::defaults(step_type, &id));
        self.expanded.insert(id);
    }

    fn change_step_type(&mut self, step_id: &str, step_type: VirtualControlMacroStepType) {
        let interval = self
            .macro_
            .steps
            .iter()
            .find(|step| step.id == step_id)
            .map_or(0, |step| step.interval_ms);
        if let Some(step) = self.step_mut(step_id) {
            let mut replacement = VirtualControlMacroStep::defaults(step_type, step_id);
            replacement.interval_ms = interval;
            *step = replacement;
        }
        let prefix = step_id.to_owned();
        self.drafts.retain(|key, _| !key.contains(&prefix));
    }

    fn add_pointer(&mut self, step_id: &str) {
        let Some(step) = self.step_mut(step_id) else {
            return;
        };
        let swipe = step.r#type == VirtualControlMacroStepType::MultiPointSwipe;
        let points = if swipe {
            vec![
                VirtualControlMacroPoint::new(0.35, 0.35),
                VirtualControlMacroPoint::new(0.65, 0.65),
            ]
        } else {
            vec![VirtualControlMacroPoint::new(0.5, 0.5)]
        };
        step.paths.push(VirtualControlMacroPath::new(points));
    }

    fn remove_pointer(&mut self, step_id: &str, path_index: usize) {
        let Some(step) = self.step_mut(step_id) else {
            return;
        };
        if step.paths.len() > 1 {
            step.paths.remove(path_index);
            self.drafts
                .retain(|key, _| !key.starts_with(&format!("{X_PREFIX}{step_id}-")) && !key.starts_with(&format!("{Y_PREFIX}{step_id}-")));
        }
    }

    fn draft_or(&self, key: &str, fallback: String) -> String {
        self.drafts.get(key).cloned().unwrap_or(fallback)
    }

    pub fn mount(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let sheet = self.sheet_view(width, height, theme, font, reduce_motion);
        let sheet_width = (width - 32.0).clamp(360.0, 780.0);
        let sheet_height = (height * 0.9).clamp(360.0, (height - 24.0).max(320.0));
        let left = ((width - sheet_width) * 0.5).max(0.0);
        let top = ((height - sheet_height) * 0.5).max(0.0);
        let scrim = View::new(
            "virtual-controls.macro-editor.scrim",
            Widget::Surface {
                color: ColorRole::Scrim,
                radius: 0.0,
            },
        )
        .with_surface_alpha(0.32)
        .with_layout(Layout {
            absolute: Some(AbsolutePosition { left: 0.0, top: 0.0 }),
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        });
        let mut sheet = sheet;
        sheet.layout.absolute = Some(AbsolutePosition { left, top });
        sheet.layout.width = Some(sheet_width);
        sheet.layout.height = Some(sheet_height);
        let viewport = DrawRect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut overlays = Vec::new();
        for state in self.dropdowns.values_mut() {
            if !state.menu.overlay_visible() {
                continue;
            }
            let mut options =
                DropdownUiOptions::new(&state.base, state.trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &state.item_ids;
            options.text_format = Some(dropdown_text_format());
            let mut measure = |label: &str, mut style: TextStyle| {
                style.size = theme.text_dp(style.size);
                let metrics = font.measure_styled_text(label, style);
                DrawSize::new(
                    f64::from(metrics.width) * 1.35,
                    f64::from(metrics.height),
                )
            };
            if let Some(overlay) = state.menu.overlay_view_styled(
                options,
                &DropdownUiContent::default(),
                &mut measure,
            ) {
                overlays.push(overlay);
            }
        }
        let mut children = vec![host, scrim, sheet];
        children.extend(overlays);
        View::group("virtual-controls.macro-editor.mount", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }

    fn sheet_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let _ = height;
        let sheet_width = (width - 32.0).clamp(360.0, 780.0);
        let inner = (sheet_width - 32.0).max(280.0);
        let type_items: Vec<(String, String)> = VirtualControlMacroStepType::ALL
            .into_iter()
            .map(|step_type| (step_type.as_str().to_owned(), step_type.label().to_owned()))
            .collect();
        let add_menu = self.dropdown_view(
            ADD_MENU_BASE,
            type_items.clone(),
            None,
            "添加宏动作",
            "添加动作",
            true,
            inner.min(180.0),
            theme,
            font,
            reduce_motion,
        );
        let header = View::group(
            "virtual-controls.macro-editor.header",
            [
                View::new(
                    "virtual-controls.macro-editor.icon",
                    Widget::Icon {
                        icon: MaterialIcon::PlayArrowRounded,
                        size: 28.0,
                        color: ColorRole::Primary,
                    },
                ),
                View::group(
                    "virtual-controls.macro-editor.titles",
                    [
                        text(
                            "virtual-controls.macro-editor.title",
                            "一键宏编辑",
                            20.0,
                            ColorRole::OnSurface,
                            true,
                        ),
                        text(
                            "virtual-controls.macro-editor.subtitle",
                            &format!("{} 个动作", self.macro_.steps.len()),
                            13.0,
                            ColorRole::OnSurfaceVariant,
                            false,
                        ),
                    ],
                )
                .with_layout(Layout {
                    grow: 1.0,
                    gap: 0.0,
                    ..Layout::default()
                }),
                add_menu,
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(inner),
            height: Some(56.0),
            gap: 8.0,
            ..Layout::default()
        });
        let mut loop_switch = AppSettingsTile::new("无限循环")
            .subtitle("再次触发按键时停止")
            .switch_list_tile(LOOP_SWITCH_KEY, self.macro_.infinite_loop);
        loop_switch.layout.width = Some((inner - 160.0).max(160.0));
        let loop_width = 152.0;
        let loop_count = input(
            LOOP_COUNT_KEY,
            "循环次数",
            &self.draft_or(LOOP_COUNT_KEY, self.macro_.loop_count.to_string()),
            loop_width,
        )
        .disabled(self.macro_.infinite_loop);
        let loop_row = View::group(
            "virtual-controls.macro-editor.loop",
            [loop_switch, loop_count],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(inner),
            height: Some(64.0),
            gap: 8.0,
            ..Layout::default()
        });
        let steps: Vec<View> = self
            .macro_
            .steps
            .clone()
            .iter()
            .enumerate()
            .map(|(index, step)| self.step_view(step, index, inner, theme, font, reduce_motion))
            .collect();
        let step_list = if steps.is_empty() {
            View::group(
                "macro-step-list",
                [text(
                    "virtual-controls.macro-editor.empty",
                    "请通过右上角添加宏动作",
                    14.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                )],
            )
            .with_layout(Layout {
                width: Some(inner),
                grow: 1.0,
                padding: 24.0,
                ..Layout::default()
            })
        } else {
            View::new("macro-step-list", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(inner),
                    grow: 1.0,
                    gap: 8.0,
                    ..Layout::default()
                })
                .with_children(steps)
        };
        let footer = View::group(
            "virtual-controls.macro-editor.footer",
            [
                AppExpressiveButton::new("取消", ButtonStyle::Text)
                    .view(CANCEL_KEY),
                View::group("virtual-controls.macro-editor.footer-spacer", [])
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                AppExpressiveButton::new("保存宏", ButtonStyle::Filled)
                    .icon(MaterialIcon::CheckRounded)
                    .disabled(self.macro_.steps.is_empty())
                    .view(SAVE_KEY),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(inner),
            height: Some(56.0),
            gap: 8.0,
            ..Layout::default()
        });
        View::new(
            SHEET_KEY,
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 28.0,
            },
        )
        .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.9)
        .with_layout(Layout {
            direction: Direction::Column,
            width: Some(sheet_width),
            padding: 16.0,
            gap: 8.0,
            ..Layout::default()
        })
        .with_children([header, loop_row, step_list, footer])
    }

    fn step_view(
        &mut self,
        step: &VirtualControlMacroStep,
        index: usize,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let expanded = self.expanded.contains(&step.id);
        let leading = View::new(
            format!("macro-step-{}.drag-icon", step.id),
            Widget::Icon {
                icon: MaterialIcon::AppsRounded,
                size: 20.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_semantics_excluded();
        let trailing = View::new(
            format!("macro-step-{}.chevron", step.id),
            Widget::Icon {
                icon: if expanded {
                    MaterialIcon::ArrowUpwardRounded
                } else {
                    MaterialIcon::ArrowDropDown
                },
                size: 20.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_semantics_excluded();
        let motion = AppMasterDetailSelectionTransition::new(false, false);
        let mut toggle = AppMasterDetailSelectionTile::new(format!(
            "{}. {}",
            index + 1,
            step.r#type.label()
        ))
        .subtitle(step_summary(step))
        .leading(leading)
        .trailing(trailing)
        .min_tile_height(48.0)
        .view(&format!("{TOGGLE_PREFIX}{}.toggle", step.id), &motion, true);
        toggle.layout.grow = 1.0;
        let action_width = 72.0;
        let actions = View::group(
            format!("macro-step-{}.actions", step.id),
            [
                AppTextButtonIcon {
                    label: "上移".into(),
                    icon: MaterialIcon::ArrowUpwardRounded,
                    icon_size: 16.0,
                    font_size: 12.0,
                    line_height: 18.0 / 12.0,
                    weight: 500.0,
                    color: ColorRole::OnSurfaceVariant,
                    icon_gap: 4.0,
                    horizontal_padding: 8.0,
                    min_height: 36.0,
                    rtl: false,
                }
                .view(&format!("{TOGGLE_PREFIX}{}.up", step.id))
                .disabled(index == 0),
                AppTextButtonIcon {
                    label: "下移".into(),
                    icon: MaterialIcon::ArrowDropDown,
                    icon_size: 16.0,
                    font_size: 12.0,
                    line_height: 18.0 / 12.0,
                    weight: 500.0,
                    color: ColorRole::OnSurfaceVariant,
                    icon_gap: 4.0,
                    horizontal_padding: 8.0,
                    min_height: 36.0,
                    rtl: false,
                }
                .view(&format!("{TOGGLE_PREFIX}{}.down", step.id))
                .disabled(index + 1 == self.macro_.steps.len()),
                AppTextButtonIcon {
                    label: "删除".into(),
                    icon: MaterialIcon::DeleteForeverOutlined,
                    icon_size: 16.0,
                    font_size: 12.0,
                    line_height: 18.0 / 12.0,
                    weight: 500.0,
                    color: ColorRole::Error,
                    icon_gap: 4.0,
                    horizontal_padding: 8.0,
                    min_height: 36.0,
                    rtl: false,
                }
                .view(&format!("{TOGGLE_PREFIX}{}.delete", step.id)),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(action_width * 3.0),
            gap: 0.0,
            ..Layout::default()
        });
        let mut children = vec![View::group(
            format!("macro-step-{}.header", step.id),
            [toggle, actions],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(48.0),
            gap: 0.0,
            ..Layout::default()
        })];
        if expanded {
            let body_width = (width - 32.0).max(240.0);
            let type_items: Vec<(String, String)> = VirtualControlMacroStepType::ALL
                .into_iter()
                .map(|step_type| {
                    (
                        step_type.as_str().to_owned(),
                        step_type.label().to_owned(),
                    )
                })
                .collect();
            let type_base = format!("{TYPE_PREFIX}{}", step.id);
            let type_dropdown = self.dropdown_view(
                &type_base,
                type_items,
                Some(step.r#type.as_str()),
                "动作类型",
                "选择动作",
                true,
                body_width,
                theme,
                font,
                reduce_motion,
            );
            let mut fields = vec![type_dropdown];
            if step.r#type.uses_keys() {
                let key = format!("{KEYS_PREFIX}{}", step.id);
                fields.push(input(
                    &key,
                    "按键",
                    &self.draft_or(&key, step.keys.join(" + ")),
                    body_width,
                ));
                fields.push(text(
                    &format!("macro-keys-helper-{}", step.id),
                    "多个按键使用 +、逗号或空格分隔",
                    12.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                ));
            }
            let timing_width = ((body_width - 12.0) * 0.5).max(120.0);
            let duration_key = format!("{DURATION_PREFIX}{}", step.id);
            let interval_key = format!("{INTERVAL_PREFIX}{}", step.id);
            fields.push(
                View::group(
                    format!("macro-timing-{}", step.id),
                    [
                        input(
                            &duration_key,
                            "持续时间 (ms)",
                            &self.draft_or(&duration_key, step.duration_ms.to_string()),
                            timing_width,
                        ),
                        input(
                            &interval_key,
                            "动作后间隔 (ms)",
                            &self.draft_or(&interval_key, step.interval_ms.to_string()),
                            timing_width,
                        ),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(body_width),
                    gap: 12.0,
                    ..Layout::default()
                }),
            );
            if step.r#type.uses_paths() {
                fields.push(self.paths_view(step, body_width));
            }
            children.push(
                View::group(
                    format!("macro-step-{}.body", step.id),
                    fields,
                )
                .with_layout(Layout {
                    width: Some(width),
                    padding: 8.0,
                    gap: 8.0,
                    ..Layout::default()
                }),
            );
        }
        View::new(
            format!("macro-step-{}", step.id),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius: 14.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children(children)
    }

    fn paths_view(&self, step: &VirtualControlMacroStep, width: f32) -> View {
        let swipe = matches!(
            step.r#type,
            VirtualControlMacroStepType::Swipe | VirtualControlMacroStepType::MultiPointSwipe
        );
        let multi = matches!(
            step.r#type,
            VirtualControlMacroStepType::MultiPointTap
                | VirtualControlMacroStepType::MultiPointSwipe
        );
        let mut header = vec![text(
            &format!("macro-paths-title-{}", step.id),
            if swipe {
                "滑动坐标（0–1）"
            } else {
                "点击坐标（0–1）"
            },
            14.0,
            ColorRole::OnSurface,
            true,
        )];
        if multi {
            header.push(
                AppExpressiveButton::new("添加触点", ButtonStyle::Text)
                    .icon(MaterialIcon::AddRounded)
                    .view(&format!("{ADD_POINTER_PREFIX}{}", step.id)),
            );
        }
        let mut children = vec![View::group(
            format!("macro-paths-header-{}", step.id),
            header,
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(48.0),
            gap: 8.0,
            ..Layout::default()
        })];
        for (path_index, path) in step.paths.iter().enumerate() {
            let mut path_children = vec![View::group(
                format!("macro-path-{}-{path_index}.header", step.id),
                [
                    text(
                        &format!("macro-path-{}-{path_index}.title", step.id),
                        &format!("触点 {}", path_index + 1),
                        13.0,
                        ColorRole::OnSurface,
                        false,
                    ),
                    View::group(
                        format!("macro-path-{}-{path_index}.spacer", step.id),
                        [],
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(width),
                height: Some(32.0),
                ..Layout::default()
            })];
            if step.paths.len() > 1 {
                path_children[0].children.push(
                    AppTextButtonIcon {
                        label: "删除触点".into(),
                        icon: MaterialIcon::CancelOutlined,
                        icon_size: 16.0,
                        font_size: 12.0,
                        line_height: 18.0 / 12.0,
                        weight: 500.0,
                        color: ColorRole::Error,
                        icon_gap: 4.0,
                        horizontal_padding: 8.0,
                        min_height: 32.0,
                        rtl: false,
                    }
                    .view(&format!(
                        "{REMOVE_POINTER_PREFIX}{path_index}:{}",
                        step.id
                    )),
                );
            }
            for (point_index, point) in path.points.iter().enumerate() {
                let label = if swipe {
                    if point_index == 0 {
                        "起点"
                    } else {
                        "终点"
                    }
                } else {
                    "位置"
                };
                let x_key = format!("{X_PREFIX}{}-{path_index}-{point_index}", step.id);
                let y_key = format!("{Y_PREFIX}{}-{path_index}-{point_index}", step.id);
                let coord_width = ((width - 78.0) * 0.5).max(80.0);
                path_children.push(
                    View::group(
                        format!("macro-point-{}-{path_index}-{point_index}", step.id),
                        [
                            text(
                                &format!(
                                    "macro-point-{}-{path_index}-{point_index}.label",
                                    step.id
                                ),
                                label,
                                12.0,
                                ColorRole::OnSurfaceVariant,
                                false,
                            )
                            .with_layout(Layout {
                                width: Some(44.0),
                                ..Layout::default()
                            }),
                            input(
                                &x_key,
                                "X",
                                &self.draft_or(&x_key, format!("{:.2}", point.x)),
                                coord_width,
                            ),
                            input(
                                &y_key,
                                "Y",
                                &self.draft_or(&y_key, format!("{:.2}", point.y)),
                                coord_width,
                            ),
                        ],
                    )
                    .with_layout(Layout {
                        direction: Direction::Row,
                        width: Some(width),
                        height: Some(56.0),
                        gap: 8.0,
                        ..Layout::default()
                    }),
                );
            }
            children.push(
                View::group(
                    format!("macro-path-{}-{path_index}", step.id),
                    path_children,
                )
                .with_layout(Layout {
                    width: Some(width),
                    gap: 4.0,
                    ..Layout::default()
                }),
            );
        }
        View::group(format!("macro-paths-{}", step.id), children).with_layout(Layout {
            width: Some(width),
            gap: 4.0,
            ..Layout::default()
        })
    }

    fn dropdown_view(
        &mut self,
        base: &str,
        items: Vec<(String, String)>,
        current: Option<&str>,
        label: &str,
        placeholder: &str,
        enabled: bool,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let menu_items: Vec<AppDropdownItem<String>> = items
            .iter()
            .map(|(value, label)| AppDropdownItem::new(value.clone(), label.clone()))
            .collect();
        let item_ids: Vec<String> = items.into_iter().map(|(value, _)| value).collect();
        let viewport = self.viewport;
        let state = self
            .dropdowns
            .entry(base.to_owned())
            .or_insert_with(|| MacroDropdown {
                base: base.to_owned(),
                menu: AppAnchoredDropdown::new(menu_items.clone()),
                item_ids: item_ids.clone(),
                trigger: DrawRect::new(0.0, 0.0, f64::from(width), 52.0),
            });
        state.base = base.to_owned();
        state.item_ids = item_ids;
        state.menu.items = menu_items;
        state.menu.value = current.map(str::to_owned);
        state.menu.label = Some(label.to_owned());
        state.menu.placeholder = placeholder.to_owned();
        state.menu.enabled = enabled;
        let local = DrawRect::new(0.0, 0.0, f64::from(width), 52.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(
                f64::from(metrics.width) * 1.35,
                f64::from(metrics.height),
            )
        };
        let mut trigger = state.menu.trigger_view_styled(
            options,
            &DropdownUiContent::default(),
            &mut measure,
        );
        trigger.layout.width = Some(width);
        trigger
    }
}

fn parse_step_type(value: &str) -> Option<VirtualControlMacroStepType> {
    VirtualControlMacroStepType::ALL
        .into_iter()
        .find(|step_type| step_type.as_str() == value)
}

fn step_summary(step: &VirtualControlMacroStep) -> String {
    if step.r#type.uses_keys() {
        return format!(
            "{} · {}ms + {}ms 间隔",
            step.keys.join(" + "),
            step.duration_ms,
            step.interval_ms
        );
    }
    if step.r#type.uses_paths() {
        return format!(
            "{} 个触点 · {}ms + {}ms 间隔",
            step.paths.len(),
            step.duration_ms,
            step.interval_ms
        );
    }
    format!("{}ms + {}ms 间隔", step.duration_ms, step.interval_ms)
}

fn text(key: &str, value: &str, size: f32, color: ColorRole, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading,
        },
    )
}

fn input(key: &str, label: &str, value: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Input {
            label: label.into(),
            value: value.into(),
            hint: String::new(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(56.0),
        ..Layout::default()
    })
}

fn dropdown_text_format() -> TextFormat {
    TextFormat {
        font_size: Some(14.0),
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::core::UiTree;

    fn theme() -> Theme {
        Theme::new(Default::default())
    }

    fn has_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn macro_editor_adds_edits_reorders_and_normalizes_all_step_types() {
        let mut ui = VirtualControlMacroEditorUi::new(
            "control_1".into(),
            VirtualControlMacro::quick_tap("space"),
        );
        let initial = ui.macro_.steps[0].id.clone();
        assert!(matches!(
            ui.update(
                &Command::ChangeText {
                    key: format!("{KEYS_PREFIX}{initial}"),
                    value: "ctrl + enter".into(),
                },
                true,
            ),
            MacroEditorOutcome::Changed
        ));
        assert_eq!(ui.macro_.steps[0].keys, vec!["ctrl", "enter"]);
        let _ = ui.update(
            &Command::ChangeText {
                key: format!("{DURATION_PREFIX}{initial}"),
                value: "25".into(),
            },
            true,
        );
        assert_eq!(ui.macro_.steps[0].duration_ms, 25);

        let theme = theme();
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.mount(View::group("host", []), 1280.0, 820.0, &theme, &mut font, true);
        assert!(has_key(&view, "macros-nonexistent") == false);
        assert!(has_key(&view, SAVE_KEY));
        assert!(has_key(&view, &format!("{TYPE_PREFIX}{initial}/trigger")));
        assert!(has_key(&view, &format!("{TOGGLE_PREFIX}{initial}.up")));
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("macro overlay keys are unique");
        tree.layout_styled(Size::new(1280.0, 820.0), |text, size, width, format| {
            measure_styled(&mut font, &theme, text, size, width, format)
        })
        .expect("macro overlay lays out");

        for step_type in VirtualControlMacroStepType::ALL {
            let _ = ui.update(
                &Command::Click {
                    key: ADD_MENU_BASE.into(),
                },
                true,
            );
            let _ = ui.update(
                &Command::Click {
                    key: format!("{ADD_MENU_BASE}.menu.0.row.0"),
                },
                true,
            );
            ui.add_step(step_type);
        }
        assert_eq!(ui.macro_.steps.len(), 8);
        let swipe = ui
            .macro_
            .steps
            .iter()
            .find(|step| step.r#type == VirtualControlMacroStepType::Swipe)
            .unwrap()
            .id
            .clone();
        let path_count = ui
            .macro_
            .steps
            .iter()
            .find(|step| step.id == swipe)
            .unwrap()
            .paths
            .len();
        let _ = ui.update(
            &Command::Click {
                key: format!("{ADD_POINTER_PREFIX}{swipe}"),
            },
            true,
        );
        assert_eq!(
            ui.macro_
                .steps
                .iter()
                .find(|step| step.id == swipe)
                .unwrap()
                .paths
                .len(),
            path_count + 1
        );
        assert!(ui.macro_.steps.len() <= 256);
        assert!(matches!(
            ui.update(&Command::Click { key: SAVE_KEY.into() }, true),
            MacroEditorOutcome::Saved(_)
        ));
    }
}
