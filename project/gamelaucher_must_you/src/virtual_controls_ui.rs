//! Flutter `VirtualControlsProfilesPage` and `VirtualControlEditorPage`
//! composed from the shared FlutterDesign controls.
//!
//! Profiles are decoded, validated and persisted by `virtual_controls`. The
//! editor mutates only a draft; save passes through the same strict store
//! update used by the profile list.

use std::time::{SystemTime, UNIX_EPOCH};

use rustui::{
    core::{
        AbsolutePosition, ButtonStyle, ColorRole, Command, CornerRadii, Direction, Layout,
        MaterialIcon, Size, Snapshot, TextFormat, View, Widget, model::HitTargetStyle,
    },
    flutterdesign::{
        consistent_size::AppConsistentSize,
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, AppTextButtonIcon, DialogChildMetrics,
            DialogPresentation, show_app_material_dialog_with_motion,
        },
        feedback::AppEmptyState,
        settings::{
            AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition, AppPageHeader,
            AppSettingsSectionCard, settings_info_row,
        },
        settings_tiles::SettingsLabel,
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    platform::{AppEvent, ButtonState, MouseButton, TouchPhase},
    render::{CpuRenderer, Rect, Size as DrawSize},
};

use crate::game_launcher_layout::{GameLauncherStateView, MaterialButton, MaterialIconButton};
use crate::virtual_control_macro_editor_ui::{MacroEditorOutcome, VirtualControlMacroEditorUi};
use crate::virtual_control_icons as icons;
use crate::virtual_controls::{
    VirtualControlElement, VirtualControlElementType, VirtualControlMacro, VirtualControlProfile,
    VirtualControlStore,
};

const PROFILE_PAGE_KEY: &str = "virtual-controls";
const PROFILE_HEADER_KEY: &str = "virtual-controls.header";
const EDITOR_HEADER_KEY: &str = "virtual-controls.editor.header";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualControlsOutcome {
    Unchanged,
    Changed,
    Back,
}

#[derive(Clone)]
enum DialogKind {
    Create { draft: String },
    Delete { id: String, name: String },
    Icon { selected: Option<String> },
}

struct EditorState {
    profile: VirtualControlProfile,
    selected: Option<String>,
    undo: Vec<VirtualControlProfile>,
    redo: Vec<VirtualControlProfile>,
    history_key: Option<String>,
}

impl EditorState {
    fn new(profile: VirtualControlProfile) -> Self {
        let selected = profile.elements.first().map(|element| element.id.clone());
        Self {
            profile,
            selected,
            undo: Vec::new(),
            redo: Vec::new(),
            history_key: None,
        }
    }

    fn record(&mut self, key: Option<&str>) {
        if let Some(key) = key {
            if self.history_key.as_deref() == Some(key) {
                return;
            }
            self.history_key = Some(key.to_owned());
        } else {
            self.history_key = None;
        }
        self.undo.push(self.profile.clone());
        self.redo.clear();
    }

    fn selected_element(&self) -> Option<&VirtualControlElement> {
        self.selected.as_deref().and_then(|id| {
            self.profile
                .elements
                .iter()
                .find(|element| element.id == id)
        })
    }

    fn selected_element_mut(&mut self) -> Option<&mut VirtualControlElement> {
        let id = self.selected.as_deref()?;
        self.profile
            .elements
            .iter_mut()
            .find(|element| element.id == id)
    }
}

struct CanvasDrag {
    pointer: Option<u64>,
    element: String,
    offset: (f64, f64),
    moved: bool,
}

pub struct VirtualControlsUi {
    store: VirtualControlStore,
    profiles: Vec<VirtualControlProfile>,
    screen: Screen,
    dialog: Option<AppMaterialDialogModal>,
    dialog_kind: Option<DialogKind>,
    macro_editor: Option<VirtualControlMacroEditorUi>,
    message: Option<String>,
    last_cursor: Option<(f64, f64)>,
    canvas_rect: Option<Rect>,
    element_rects: Vec<(String, Rect)>,
    dragging: Option<CanvasDrag>,
    selected_profile: Option<String>,
    profile_switch: crate::game_launcher_layout::ContentSwitcher,
}

enum Screen {
    Profiles,
    Editor(EditorState),
}

impl VirtualControlsUi {
    pub fn new() -> Self {
        Self::with_store(VirtualControlStore::new())
    }

    pub fn with_store(store: VirtualControlStore) -> Self {
        let mut ui = Self {
            store,
            profiles: Vec::new(),
            screen: Screen::Profiles,
            dialog: None,
            dialog_kind: None,
            macro_editor: None,
            message: None,
            last_cursor: None,
            canvas_rect: None,
            element_rects: Vec::new(),
            dragging: None,
            selected_profile: None,
            profile_switch: crate::game_launcher_layout::ContentSwitcher::section(),
        };
        ui.reload();
        ui.sync_selected_profile();
        ui
    }

    fn sync_selected_profile(&mut self) {
        if self
            .selected_profile
            .as_ref()
            .is_some_and(|id| self.profiles.iter().any(|profile| &profile.id == id))
        {
            return;
        }
        self.selected_profile = self
            .profiles
            .iter()
            .find(|profile| profile.is_applied)
            .or_else(|| self.profiles.first())
            .map(|profile| profile.id.clone());
    }

    fn reload(&mut self) {
        match self.store.load() {
            Ok(profiles) => {
                self.profiles = profiles;
                if let Some(message) = self.message.take() {
                    self.message = Some(message);
                }
            }
            Err(error) => {
                self.message = Some(format!("读取虚拟控制方案失败：{error}"));
            }
        }
    }

    fn refresh_profiles(&mut self, profiles: Vec<VirtualControlProfile>, message: Option<String>) {
        self.profiles = profiles;
        if message.is_some() {
            self.message = message;
        }
        self.sync_selected_profile();
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn sync_geometry(&mut self, snapshot: &Snapshot) -> bool {
        self.canvas_rect = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "virtual-controls.editor.canvas")
            .map(|node| {
                Rect::new(
                    f64::from(node.bounds.x),
                    f64::from(node.bounds.y),
                    f64::from(node.bounds.x + node.bounds.width),
                    f64::from(node.bounds.y + node.bounds.height),
                )
            });
        self.element_rects.clear();
        let Screen::Editor(editor) = &self.screen else {
            return false;
        };
        for element in &editor.profile.elements {
            let key = format!("virtual-controls.editor.canvas.{}", element.id);
            if let Some(node) = snapshot.nodes.iter().find(|node| node.key == key) {
                self.element_rects.push((
                    element.id.clone(),
                    Rect::new(
                        f64::from(node.bounds.x),
                        f64::from(node.bounds.y),
                        f64::from(node.bounds.x + node.bounds.width),
                        f64::from(node.bounds.y + node.bounds.height),
                    ),
                ));
            }
        }
        self.macro_editor
            .as_mut()
            .is_some_and(|editor| editor.sync_overlay_snapshot(snapshot))
    }

    pub fn handle_pointer_event(&mut self, event: &AppEvent) -> bool {
        if self.dialog.is_some() || self.macro_editor.is_some() {
            return false;
        }
        match *event {
            AppEvent::CursorMoved { x, y } => {
                self.last_cursor = Some((x, y));
                self.drag_to(None, x, y)
            }
            AppEvent::CursorLeft => {
                self.last_cursor = None;
                self.finish_drag(None)
            }
            AppEvent::MouseInput { button: MouseButton::Left, state: ButtonState::Pressed } => {
                self.last_cursor.is_some_and(|(x, y)| self.begin_drag(None, x, y))
            }
            AppEvent::MouseInput { button: MouseButton::Left, state: ButtonState::Released } => {
                self.finish_drag(None)
            }
            AppEvent::Touch { id, phase, x, y, .. } => match phase {
                TouchPhase::Started => self.begin_drag(Some(id), x, y),
                TouchPhase::Moved => self.drag_to(Some(id), x, y),
                TouchPhase::Ended | TouchPhase::Cancelled => self.finish_drag(Some(id)),
            },
            _ => false,
        }
    }

    fn begin_drag(&mut self, pointer: Option<u64>, x: f64, y: f64) -> bool {
        if self.dragging.is_some() {
            return false;
        }
        let Screen::Editor(editor) = &mut self.screen else {
            return false;
        };
        let Some((id, rect)) = self.element_rects.iter().rev().find(|(_, rect)| {
            x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1
        }) else {
            return false;
        };
        editor.selected = Some(id.clone());
        self.dragging = Some(CanvasDrag {
            pointer,
            element: id.clone(),
            offset: (x - rect.x0, y - rect.y0),
            moved: false,
        });
        true
    }

    fn drag_to(&mut self, pointer: Option<u64>, x: f64, y: f64) -> bool {
        let Some(drag) = self.dragging.as_mut().filter(|drag| drag.pointer == pointer) else {
            return false;
        };
        let Some(canvas) = self.canvas_rect.filter(|rect| rect.width() > 0.0 && rect.height() > 0.0) else {
            return false;
        };
        let Screen::Editor(editor) = &mut self.screen else {
            return false;
        };
        let Some(index) = editor.profile.elements.iter().position(|e| e.id == drag.element) else {
            self.dragging = None;
            return false;
        };
        if !drag.moved {
            editor.record(None);
            drag.moved = true;
        }
        let element = &mut editor.profile.elements[index];
        element.x = (x - canvas.x0 - drag.offset.0) / canvas.width();
        element.y = (y - canvas.y0 - drag.offset.1) / canvas.height();
        element.normalize();
        true
    }

    fn finish_drag(&mut self, pointer: Option<u64>) -> bool {
        self.dragging.take_if(|drag| drag.pointer == pointer).is_some()
    }

    pub fn update(
        &mut self,
        command: &Command,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> VirtualControlsOutcome {
        if self.macro_editor.is_some() {
            let outcome = self
                .macro_editor
                .as_mut()
                .map(|editor| editor.update(command, reduce_motion))
                .unwrap_or(MacroEditorOutcome::Cancelled);
            return match outcome {
                MacroEditorOutcome::Unchanged => VirtualControlsOutcome::Unchanged,
                MacroEditorOutcome::Changed => VirtualControlsOutcome::Changed,
                MacroEditorOutcome::Cancelled => {
                    self.macro_editor = None;
                    VirtualControlsOutcome::Changed
                }
                MacroEditorOutcome::Saved(macro_) => {
                    let target = self
                        .macro_editor
                        .take()
                        .map(|editor| editor.target_element_id().to_owned());
                    if let (Some(target), Screen::Editor(editor)) = (target, &mut self.screen) {
                        editor.record(None);
                        if let Some(element) = editor
                            .profile
                            .elements
                            .iter_mut()
                            .find(|element| element.id == target)
                        {
                            element.r#macro = Some(macro_.normalized());
                        }
                    }
                    VirtualControlsOutcome::Changed
                }
            };
        }
        if self.dialog.is_some() {
            return self.update_dialog(command);
        }
        if matches!(command, Command::Click { key } if key == "virtual-controls.editor.icon")
            && let Screen::Editor(editor) = &self.screen
            && let Some(element) = editor.selected_element()
        {
            let selected = element.icon_id.clone();
            self.open_dialog(DialogKind::Icon { selected }, reduce_motion, dialog_motion);
            return VirtualControlsOutcome::Changed;
        }
        match &mut self.screen {
            Screen::Profiles => self.update_profiles(command, reduce_motion, dialog_motion),
            Screen::Editor(_) => self.update_editor(command),
        }
    }

    fn update_profiles(
        &mut self,
        command: &Command,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> VirtualControlsOutcome {
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "virtual-controls.header.back")
        {
            return VirtualControlsOutcome::Back;
        }
        let Command::Click { key } = command else {
            return VirtualControlsOutcome::Unchanged;
        };
        if key == "virtual-controls.create" {
            self.open_dialog(
                DialogKind::Create {
                    draft: String::new(),
                },
                reduce_motion,
                dialog_motion,
            );
            return VirtualControlsOutcome::Changed;
        }
        if key == "virtual-controls.import" {
            let source = match crate::clipboard::get_text() {
                Ok(text) if !text.trim().is_empty() => text,
                Ok(_) => {
                    self.message = Some("剪贴板没有可导入的虚拟控制方案".into());
                    return VirtualControlsOutcome::Changed;
                }
                Err(error) => {
                    self.message = Some(format!("导入失败：{error}"));
                    return VirtualControlsOutcome::Changed;
                }
            };
            match self.store.import_profile(source.trim()) {
                Ok(profiles) => {
                    let imported = profiles.last().cloned();
                    self.refresh_profiles(profiles, Some("已导入虚拟控制方案".into()));
                    if let Some(imported) = imported {
                        self.enter_editor(imported);
                    }
                }
                Err(error) => self.message = Some(format!("导入失败：{error}")),
            }
            return VirtualControlsOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("virtual-controls.select.") {
            if self.profiles.iter().any(|profile| profile.id == id) {
                self.selected_profile = Some(id.to_owned());
                return VirtualControlsOutcome::Changed;
            }
        }
        if let Some(id) = key.strip_prefix("virtual-controls.edit.") {
            if let Some(profile) = self
                .profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
            {
                self.enter_editor(profile);
                return VirtualControlsOutcome::Changed;
            }
        }
        if let Some(id) = key.strip_prefix("virtual-controls.apply.") {
            match self.store.apply(id) {
                Ok(profiles) => {
                    let name = profiles
                        .iter()
                        .find(|profile| profile.id == id)
                        .map(|profile| profile.name.clone());
                    self.refresh_profiles(profiles, name.map(|name| format!("已应用“{name}”")));
                    if self.profiles.iter().any(|profile| profile.id == id) {
                        self.selected_profile = Some(id.to_owned());
                    }
                }
                Err(error) => self.message = Some(format!("应用失败：{error}")),
            }
            return VirtualControlsOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("virtual-controls.duplicate.") {
            match self.store.duplicate(id) {
                Ok(profiles) => {
                    let duplicate_id = profiles.last().map(|profile| profile.id.clone());
                    self.refresh_profiles(profiles, Some("已复制方案".into()));
                    self.selected_profile = duplicate_id;
                }
                Err(error) => self.message = Some(format!("复制失败：{error}")),
            }
            return VirtualControlsOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("virtual-controls.export.") {
            if let Some(profile) = self.profiles.iter().find(|profile| profile.id == id) {
                let encoded = self.store.export_profile(profile);
                self.message = Some(match crate::clipboard::set_text(&encoded) {
                    Ok(()) => "已导出到剪贴板".into(),
                    Err(error) => format!("导出失败：{error}"),
                });
            }
            return VirtualControlsOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("virtual-controls.delete.") {
            if let Some(profile) = self.profiles.iter().find(|profile| profile.id == id) {
                self.open_dialog(
                    DialogKind::Delete {
                        id: profile.id.clone(),
                        name: profile.name.clone(),
                    },
                    reduce_motion,
                    dialog_motion,
                );
                return VirtualControlsOutcome::Changed;
            }
        }
        VirtualControlsOutcome::Unchanged
    }

    fn enter_editor(&mut self, profile: VirtualControlProfile) {
        self.message = None;
        self.macro_editor = None;
        self.canvas_rect = None;
        self.element_rects.clear();
        self.dragging = None;
        self.screen = Screen::Editor(EditorState::new(profile));
    }

    fn update_dialog(&mut self, command: &Command) -> VirtualControlsOutcome {
        let background = matches!(command, Command::Back);
        let Some(kind) = self.dialog_kind.clone() else {
            return VirtualControlsOutcome::Unchanged;
        };
        match kind {
            DialogKind::Create { mut draft } => {
                if background
                    || matches!(command, Command::Click { key } if key == "virtual-controls.create.cancel")
                {
                    self.dismiss_dialog(background);
                    return VirtualControlsOutcome::Changed;
                }
                if let Command::ChangeText { key, value } = command
                    && key == "virtual-controls.create.name"
                {
                    draft.clone_from(value);
                    self.dialog_kind = Some(DialogKind::Create { draft });
                    return VirtualControlsOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "virtual-controls.create.confirm")
                {
                    match self.store.create(draft.trim()) {
                        Ok(profiles) => {
                            let created = profiles.last().cloned();
                            self.refresh_profiles(profiles, None);
                            self.dismiss_dialog(false);
                            if let Some(created) = created {
                                self.enter_editor(created);
                            }
                        }
                        Err(error) => {
                            self.dismiss_dialog(false);
                            self.message = Some(format!("新建失败：{error}"));
                        }
                    }
                    return VirtualControlsOutcome::Changed;
                }
                VirtualControlsOutcome::Unchanged
            }
            DialogKind::Icon { selected } => {
                if background || matches!(command, Command::Click { key } if key == "virtual-controls.icons.cancel") {
                    self.dismiss_dialog(background);
                    return VirtualControlsOutcome::Changed;
                }
                let Command::Click { key } = command else {
                    return VirtualControlsOutcome::Unchanged;
                };
                let Some(id) = key.strip_prefix("virtual-controls.icons.pick.") else {
                    return VirtualControlsOutcome::Unchanged;
                };
                let next = (id != "__none__").then(|| id.to_owned());
                if selected != next && let Screen::Editor(editor) = &mut self.screen {
                    editor.record(None);
                    if let Some(element) = editor.selected_element_mut() {
                        element.icon_id = next;
                    }
                }
                self.dismiss_dialog(false);
                VirtualControlsOutcome::Changed
            }
            DialogKind::Delete { id, name: _ } => {
                if background
                    || matches!(command, Command::Click { key } if key == "virtual-controls.delete.cancel")
                {
                    self.dismiss_dialog(background);
                    return VirtualControlsOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "virtual-controls.delete.confirm")
                {
                    match self.store.delete(&id) {
                        Ok(profiles) => {
                            self.refresh_profiles(profiles, Some("已删除方案".into()));
                            self.selected_profile =
                                self.profiles.first().map(|profile| profile.id.clone());
                        }
                        Err(error) => self.message = Some(format!("删除失败：{error}")),
                    }
                    self.dismiss_dialog(false);
                    return VirtualControlsOutcome::Changed;
                }
                VirtualControlsOutcome::Unchanged
            }
        }
    }

    fn open_dialog(
        &mut self,
        kind: DialogKind,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        let anchor = match &kind {
            DialogKind::Create { .. } => "virtual-controls.create",
            DialogKind::Delete { .. } => "virtual-controls.delete",
            DialogKind::Icon { .. } => "virtual-controls.editor.icon",
        };
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            Some(anchor.into()),
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        self.dialog = Some(modal);
        self.dialog_kind = Some(kind);
    }

    fn dismiss_dialog(&mut self, system_back: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let events = if system_back {
            dialog.system_back()
        } else {
            dialog.dismiss()
        };
        if events.contains(&AppMaterialModalEvent::Closed) {
            self.dialog = None;
            self.dialog_kind = None;
        }
    }

    pub fn advance(&mut self, elapsed: std::time::Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            std::time::Duration::ZERO
        } else {
            elapsed
        };
        self.profile_switch.advance(elapsed, reduce_motion);
        let mut closed = false;
        if let Some(dialog) = &mut self.dialog {
            dialog.reduce_motion = reduce_motion;
            closed = dialog
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if closed {
            self.dialog = None;
            self.dialog_kind = None;
        }
        if let Some(editor) = self.macro_editor.as_mut() {
            editor.advance(elapsed, reduce_motion);
        }
        self.is_animating()
    }

    pub fn is_animating(&self) -> bool {
        self.profile_switch.is_animating()
            || self.dialog.as_ref().is_some_and(AppMaterialDialogModal::is_animating)
            || self
                .macro_editor
                .as_ref()
                .is_some_and(VirtualControlMacroEditorUi::is_animating)
    }

    fn update_editor(&mut self, command: &Command) -> VirtualControlsOutcome {
        if matches!(
            command,
            Command::Click { key }
                if key == "edit-one-key-macro" || key == "edit-one-key-macro.open"
        ) {
            if let Screen::Editor(editor) = &self.screen
                && let Some(element) = editor.selected_element()
                && let Some(initial) = element.r#macro.clone()
            {
                self.macro_editor = Some(VirtualControlMacroEditorUi::new(
                    element.id.clone(),
                    initial,
                ));
                return VirtualControlsOutcome::Changed;
            }
            return VirtualControlsOutcome::Unchanged;
        }
        let Screen::Editor(editor) = &mut self.screen else {
            return VirtualControlsOutcome::Unchanged;
        };
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "virtual-controls.editor.header.back")
        {
            self.screen = Screen::Profiles;
            self.message = None;
            self.canvas_rect = None;
            self.element_rects.clear();
            self.dragging = None;
            return VirtualControlsOutcome::Changed;
        }
        match command {
            Command::Click { key } if key == "virtual-controls.editor.undo" => {
                if let Some(previous) = editor.undo.pop() {
                    editor.redo.push(editor.profile.clone());
                    editor.profile = previous;
                    editor.history_key = None;
                    if !editor
                        .profile
                        .elements
                        .iter()
                        .any(|element| Some(element.id.as_str()) == editor.selected.as_deref())
                    {
                        editor.selected = editor
                            .profile
                            .elements
                            .first()
                            .map(|element| element.id.clone());
                    }
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key == "virtual-controls.editor.redo" => {
                if let Some(next) = editor.redo.pop() {
                    editor.undo.push(editor.profile.clone());
                    editor.profile = next;
                    editor.history_key = None;
                    if !editor
                        .profile
                        .elements
                        .iter()
                        .any(|element| Some(element.id.as_str()) == editor.selected.as_deref())
                    {
                        editor.selected = editor
                            .profile
                            .elements
                            .first()
                            .map(|element| element.id.clone());
                    }
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key == "virtual-controls.editor.save" => {
                if let Err(error) = editor.profile.validate_actions() {
                    self.message = Some(format!("保存失败：{error}"));
                    return VirtualControlsOutcome::Changed;
                }
                let profile = editor.profile.clone();
                match self.store.update(profile.clone()) {
                    Ok(profiles) => {
                        self.refresh_profiles(profiles, Some("布局已保存".into()));
                        self.screen = Screen::Profiles;
                    }
                    Err(error) => {
                        self.message = Some(format!("保存失败：{error}"));
                    }
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key == "virtual-controls.editor.delete" => {
                if let Some(id) = editor.selected.clone() {
                    editor.record(None);
                    editor.profile.elements.retain(|element| element.id != id);
                    editor.selected = editor
                        .profile
                        .elements
                        .first()
                        .map(|element| element.id.clone());
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key == "virtual-controls.editor.layer.down" => {
                if let Some(element) = editor.selected_element_mut() {
                    element.layer = (element.layer - 1).max(0);
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key == "virtual-controls.editor.layer.up" => {
                if let Some(element) = editor.selected_element_mut() {
                    element.layer = (element.layer + 1).min(99);
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key.starts_with("virtual-controls.editor.select.") => {
                let id = key.trim_start_matches("virtual-controls.editor.select.");
                if editor
                    .profile
                    .elements
                    .iter()
                    .any(|element| element.id == id)
                {
                    editor.selected = Some(id.to_owned());
                    editor.history_key = None;
                }
                VirtualControlsOutcome::Changed
            }
            Command::Click { key } if key.starts_with("virtual-controls.editor.add.") => {
                let kind = key.trim_start_matches("virtual-controls.editor.add.");
                let is_macro = kind == "macro";
                let element_type = if is_macro {
                    VirtualControlElementType::Button
                } else {
                    VirtualControlElementType::ALL
                        .into_iter()
                        .find(|value| value.as_str() == kind)
                        .unwrap_or(VirtualControlElementType::Button)
                };
                editor.record(None);
                let id = unique_element_id(&editor.profile);
                let (width, height) = default_size(element_type);
                let layer = editor
                    .profile
                    .elements
                    .iter()
                    .map(|element| element.layer)
                    .max()
                    .map_or(0, |value| value + 1);
                let element = VirtualControlElement {
                    id: id.clone(),
                    r#type: element_type,
                    label: if is_macro {
                        "一键宏".into()
                    } else {
                        element_type.label().into()
                    },
                    action: default_action(element_type).into(),
                    x: 0.39,
                    y: 0.36,
                    width,
                    height,
                    layer,
                    corner_radius_ratio: element_type.default_corner_radius_ratio(),
                    r#macro: is_macro.then(|| VirtualControlMacro::quick_tap("space")),
                    ..VirtualControlElement::default()
                }
                .normalized();
                editor.profile.elements.push(element);
                editor.selected = Some(id);
                VirtualControlsOutcome::Changed
            }
            Command::ChangeText { key, value } if key == "virtual-controls.editor.label" => {
                editor.record(Some("label"));
                if let Some(element) = editor.selected_element_mut() {
                    element.label = value.clone();
                }
                VirtualControlsOutcome::Changed
            }
            Command::ChangeText { key, value } if key == "virtual-controls.editor.action" => {
                editor.record(Some("action"));
                if let Some(element) = editor.selected_element_mut() {
                    element.action = value.clone();
                }
                VirtualControlsOutcome::Changed
            }
            Command::ChangeNumber { key, value } if key.starts_with("virtual-controls.editor.") => {
                let field = key
                    .trim_start_matches("virtual-controls.editor.")
                    .trim_end_matches(".slider")
                    .to_owned();
                editor.record(Some(&field));
                if let Some(element) = editor.selected_element_mut() {
                    let value = f64::from(*value);
                    match field.as_str() {
                        "width" => element.width = value,
                        "height" => element.height = value,
                        "opacity" => element.opacity = value,
                        "corner_radius" => element.corner_radius_ratio = value,
                        _ => return VirtualControlsOutcome::Unchanged,
                    }
                    element.normalize();
                }
                VirtualControlsOutcome::Changed
            }
            _ => VirtualControlsOutcome::Unchanged,
        }
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        if let Some(editor) = self.macro_editor.as_mut() {
            editor.set_viewport(width, height);
        }
        let (header, body) = match &self.screen {
            Screen::Profiles => {
                let mut header = AppPageHeader::new("虚拟控制方案");
                header.actions = vec![
                    MaterialIconButton::new(
                        "virtual-controls.import",
                        "导入方案",
                        MaterialIcon::FileDownloadOutlined,
                    )
                    .view(),
                    MaterialIconButton::new(
                        "virtual-controls.create",
                        "新建方案",
                        MaterialIcon::Add,
                    )
                    .view(),
                ];
                (
                    header.view(PROFILE_HEADER_KEY, crate::game_launcher_layout::DESKTOP_LAYOUT, 0.0, true),
                    self.profiles_view(width, height, theme, font, reduce_motion),
                )
            }
            Screen::Editor(editor) => (
                AppPageHeader::new(editor.profile.name.clone()).view(
                    EDITOR_HEADER_KEY,
                    crate::game_launcher_layout::DESKTOP_LAYOUT,
                    0.0,
                    true,
                ),
                self.editor_view(editor, width, height, theme, font),
            ),
        };
        let scroll = View::new("virtual-controls.scroll", Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([body]);
        View::new(
            PROFILE_PAGE_KEY,
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([header, scroll])
    }

    fn profiles_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let horizontal = if width < 600.0 {
            16.0
        } else if width < 840.0 {
            24.0
        } else if width < 1200.0 {
            32.0
        } else {
            40.0
        };
        let content_width = (width - horizontal * 2.0).max(280.0).min(1200.0);
        let mut children = Vec::new();
        if let Some(message) = &self.message {
            children.push(message_banner("virtual-controls.message", message));
        }
        if content_width >= 840.0 {
            let selected = self
                .profiles
                .iter()
                .find(|profile| Some(profile.id.as_str()) == self.selected_profile.as_deref())
                .or_else(|| self.profiles.first());
            let mut tiles = Vec::new();
            for profile in &self.profiles {
                let active = selected.is_some_and(|item| item.id == profile.id);
                tiles.push(profile_tile(profile, active, reduce_motion));
            }
            let list = View::new(
                "virtual-profiles-landscape-list",
                Widget::Surface {
                    color: ColorRole::SurfaceContainerLow,
                    radius: 16.0,
                },
            )
            .with_layout(Layout {
                width: Some(340.0),
                padding: 8.0,
                gap: 4.0,
                ..Layout::default()
            })
            .with_children(tiles);
            let detail_width = (content_width - 340.0 - 24.0).max(1.0);
            let detail = match selected {
                Some(profile) => self.profile_detail(profile, detail_width),
                None => {
                    let empty = GameLauncherStateView::new(
                        "virtual-profiles-empty",
                        MaterialIcon::GamepadOutlined,
                        "没有可用方案",
                        "创建或导入一个虚拟控制方案后，可在这里预览并应用。",
                    )
                    .view(detail_width, (height - 160.0).max(240.0), theme, font);
                    empty
                }
            };
            let id = selected.map_or("virtual-profiles-empty", |profile| profile.id.as_str());
            let detail = self.profile_switch.intrinsic(
                "virtual-profiles-switch", id, detail, detail_width, reduce_motion,
            );
            children.push(
                View::group("virtual-profiles-landscape", [list, detail]).with_layout(Layout {
                    width: Some(content_width),
                    direction: Direction::Row,
                    gap: 24.0,
                    stretch_children: true,
                    ..Layout::default()
                }),
            );
        } else if self.profiles.is_empty() {
            children.push(GameLauncherStateView::new(
                "virtual-profiles-empty",
                MaterialIcon::GamepadOutlined,
                "没有可用方案",
                "创建或导入一个虚拟控制方案后，可在这里预览并应用。",
            )
            .view(content_width, (height - 160.0).max(240.0), theme, font));
        } else {
            for profile in &self.profiles {
                children.push(profile_card(profile, &self.profiles, content_width));
            }
        }
        let content = View::group("virtual-controls.content", children).with_layout(Layout {
            width: Some(content_width),
            gap: 16.0,
            padding: 8.0,
            ..Layout::default()
        });
        let side = ((width - content_width) * 0.5).max(0.0);
        View::group(
            "virtual-controls.centered",
            [
                View::group("virtual-controls.side-start", []).with_layout(Layout {
                    width: Some(side),
                    ..Layout::default()
                }),
                content,
                View::group("virtual-controls.side-end", []).with_layout(Layout {
                    width: Some(side),
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 0.0,
            padding: 8.0,
            ..Layout::default()
        })
    }

    fn profile_detail(&self, profile: &VirtualControlProfile, width: f32) -> View {
        let inner_width = (width - 48.0).max(1.0);
        let title_column = View::group(
            format!("virtual-controls.profile.{}.summary", profile.id),
            [
                text(
                    &format!("virtual-controls.profile.{}.title", profile.id),
                    &profile.name,
                    24.0,
                    ColorRole::OnSurface,
                    true,
                )
                .with_text_format(TextFormat {
                    weight: 400.0,
                    line_height: Some(32.0 / 24.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                }),
                text(
                    &format!("virtual-controls.profile.{}.status", profile.id),
                    if profile.is_applied {
                        "当前运行方案"
                    } else {
                        "未应用"
                    },
                    14.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                ),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            gap: 4.0,
            ..Layout::default()
        });
        let edit = MaterialButton::new(
            format!("virtual-controls.edit.{}", profile.id),
            "编辑布局",
            ButtonStyle::Filled,
        )
        .icon(MaterialIcon::EditOutlined)
        .view();
        let header_row = View::group(
            format!("virtual-controls.profile.{}.header", profile.id),
            [title_column, edit],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        });
        let preview = profile_preview(profile, inner_width);
        let actions = View::group(
            format!("virtual-controls.profile.{}.actions", profile.id),
            [
                MaterialButton::new(
                    format!("virtual-controls.apply.{}", profile.id),
                    if profile.is_applied {
                        "已应用"
                    } else {
                        "应用"
                    },
                    ButtonStyle::Tonal,
                )
                .icon(MaterialIcon::DownloadDone)
                .disabled(profile.is_applied)
                .view(),
                MaterialButton::new(
                    format!("virtual-controls.duplicate.{}", profile.id),
                    "复制",
                    ButtonStyle::Outlined,
                )
                .icon(MaterialIcon::CopyOutlined)
                .view(),
                MaterialButton::new(
                    format!("virtual-controls.export.{}", profile.id),
                    "导出",
                    ButtonStyle::Outlined,
                )
                .icon(MaterialIcon::IosShareOutlined)
                .view(),
                MaterialButton::new(
                    format!("virtual-controls.delete.{}", profile.id),
                    "删除",
                    ButtonStyle::Text,
                )
                .icon(MaterialIcon::DeleteOutline)
                .disabled(self.profiles.len() <= 1)
                .view(),
            ],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            direction: Direction::Wrap,
            gap: 8.0,
            ..Layout::default()
        });
        View::group(
            format!("virtual-controls.profile.{}", profile.id),
            [header_row, preview, actions],
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            padding: 24.0,
            gap: 20.0,
            ..Layout::default()
        })
    }

    fn editor_view(
        &self,
        editor: &EditorState,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let horizontal = if width < 600.0 { 12.0 } else { 24.0 };
        let inner_width = (width - horizontal * 2.0).max(300.0);
        let wide = inner_width >= 960.0;
        let toolbar = View::group(
            "virtual-controls.editor.toolbar",
            [
                text_action(
                    "virtual-controls.editor.undo",
                    "撤销",
                    MaterialIcon::Undo,
                    ColorRole::Primary,
                    !editor.undo.is_empty(),
                ),
                text_action(
                    "virtual-controls.editor.redo",
                    "重做",
                    MaterialIcon::Redo,
                    ColorRole::Primary,
                    !editor.redo.is_empty(),
                ),
                text_action(
                    "virtual-controls.editor.save",
                    "保存",
                    MaterialIcon::Check,
                    ColorRole::Primary,
                    true,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 6.0,
            ..Layout::default()
        });
        let add_actions = View::group(
            "virtual-controls.editor.add-actions",
            std::iter::once(("macro", "一键宏", MaterialIcon::PlaylistPlayRounded))
                .chain(
                    VirtualControlElementType::ALL
                        .into_iter()
                        .map(|kind| (kind.as_str(), kind.label(), element_icon(kind))),
                )
                .map(|(id, label, icon)| {
                    text_action(
                        &format!("virtual-controls.editor.add.{id}"),
                        label,
                        icon,
                        ColorRole::Primary,
                        true,
                    )
                }),
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 4.0,
            ..Layout::default()
        });
        let mut add_section = vec![add_actions];
        if let Some(message) = &self.message {
            add_section.push(message_banner("virtual-controls.editor.message", message));
        }
        let add_card = AppSettingsSectionCard::new("添加控件", add_section)
            .view("virtual-controls.editor.add-section");
        let canvas = self.canvas_view(
            editor,
            if wide {
                inner_width - 368.0
            } else {
                inner_width
            },
        );
        let properties = self.properties_view(
            editor, if wide { 344.0 } else { inner_width }, theme, font,
        );
        let workspace = if wide {
            View::group("virtual-controls.editor.workspace", [canvas, properties]).with_layout(
                Layout {
                    direction: Direction::Row,
                    gap: 12.0,
                    stretch_children: true,
                    ..Layout::default()
                },
            )
        } else {
            View::group("virtual-controls.editor.workspace", [canvas, properties]).with_layout(
                Layout {
                    gap: 12.0,
                    stretch_children: true,
                    ..Layout::default()
                },
            )
        };
        let content = View::group(
            "virtual-controls.editor.content",
            [toolbar, add_card, workspace],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            gap: 12.0,
            padding: 8.0,
            ..Layout::default()
        });
        View::group("virtual-controls.editor.centered", [content]).with_layout(Layout {
            width: Some(width),
            direction: Direction::Column,
            padding: horizontal,
            ..Layout::default()
        })
    }

    fn canvas_view(&self, editor: &EditorState, available_width: f32) -> View {
        let canvas_width = (available_width - 16.0).clamp(300.0, 920.0);
        let canvas_height = (canvas_width * 9.0 / 16.0).max(220.0);
        let mut children = vec![
            View::new(
                "virtual-controls.editor.canvas.hint",
                Widget::Text {
                    text: "拖动控件调整位置".into(),
                    size: 13.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
            .with_layout(Layout {
                absolute: Some(AbsolutePosition {
                    left: 16.0,
                    top: 12.0,
                }),
                ..Layout::default()
            }),
        ];
        for element in &editor.profile.elements {
            let selected = editor.selected.as_deref() == Some(element.id.as_str());
            let left = element.x as f32 * canvas_width;
            let top = element.y as f32 * canvas_height;
            let element_width = element.width as f32 * canvas_width;
            let element_height = element.height as f32 * canvas_height;
            let radius =
                (element.corner_radius_ratio as f32 * element_width.min(element_height) * 0.5)
                    .max(4.0);
            let color = if selected {
                ColorRole::PrimaryContainer
            } else {
                ColorRole::SecondaryContainer
            };
            let label_color = if selected {
                ColorRole::OnPrimaryContainer
            } else {
                ColorRole::OnSecondaryContainer
            };
            let hit = View::new(
                format!("virtual-controls.editor.canvas.{}", element.id),
                Widget::HitTarget {
                    label: format!("{} {}", element.label, element.action),
                },
            )
            .with_hit_target_style(HitTargetStyle::new(
                ColorRole::OnSurface,
                radius,
                0.08,
                0.10,
                0.10,
            ))
            .with_layout(Layout {
                width: Some(element_width),
                height: Some(element_height),
                gap: 0.0,
                ..Layout::default()
            })
            .with_children(icons::preview_content(
                &format!("virtual-controls.editor.canvas.{}", element.id),
                element,
                element_width,
                element_height,
                label_color,
            ));
            let surface = View::new(
                format!("virtual-controls.editor.canvas.{}.surface", element.id),
                Widget::Surface { color, radius },
            )
            .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.8)
            .with_layout(Layout {
                width: Some(element_width),
                height: Some(element_height),
                absolute: Some(AbsolutePosition { left, top }),
                ..Layout::default()
            })
            .with_children([hit]);
            children.push(surface);
        }
        View::new(
            "virtual-controls.editor.canvas",
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius: 18.0,
            },
        )
        .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.9)
        .with_clip_radii(CornerRadii {
            top_left: 18.0,
            top_right: 18.0,
            bottom_right: 18.0,
            bottom_left: 18.0,
        })
        .with_layout(Layout {
            width: Some(canvas_width),
            height: Some(canvas_height),
            direction: Direction::Column,
            stretch_children: true,
            ..Layout::default()
        })
        .with_children(children)
    }

    fn properties_view(
        &self,
        editor: &EditorState,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let mut rows = Vec::new();
        if editor.profile.elements.is_empty() {
            rows.push(
                AppEmptyState::new("尚未添加控件", "从上方添加一个控件后即可调整标签和动作。")
                    .icon(MaterialIcon::GamepadOutlined)
                    .view("virtual-controls.editor.properties-empty"),
            );
        } else {
            for element in &editor.profile.elements {
                let selected = editor.selected.as_deref() == Some(element.id.as_str());
                rows.push(element_row(element, selected));
            }
        }
        if let Some(element) = editor.selected_element() {
            let option = icons::lookup(element.icon_id.as_deref());
            let (kind, detail, fallback) = if let Some(macro_) = &element.r#macro {
                ("一键宏", format!("{} 个动作", macro_.steps.len()), MaterialIcon::PlaylistPlayRounded)
            } else {
                (element.r#type.label(), element.action.clone(), element_icon(element.r#type))
            };
            rows.push(
                SettingsLabel::new(kind)
                    .subtitle(format!("层级 {} · {detail}", element.layer))
                    .icon(option.map_or(fallback, |(_, icon)| icon))
                    .row("virtual-controls.editor.kind", None),
            );
            rows.push(input(
                "virtual-controls.editor.label",
                "标签",
                &element.label,
                "请输入控件标签",
            ));
            rows.push(icon_choice(
                "virtual-controls.editor.icon", "内置图标",
                Some(option.map_or("使用控件类型图标", |(label, _)| label)),
                MaterialIcon::AppsOutlined, false,
            ));
            if let Some(macro_) = &element.r#macro {
                rows.push(
                    SettingsLabel::new("编辑一键宏")
                        .subtitle(format!(
                            "{} 个动作 · {}",
                            macro_.steps.len(),
                            if macro_.infinite_loop {
                                "无限循环".to_owned()
                            } else {
                                format!("循环 {} 次", macro_.loop_count)
                            }
                        ))
                        .icon(MaterialIcon::PlaylistPlayRounded)
                        .row("edit-one-key-macro", crate::game_launcher_layout::settings_action(
                            "edit-one-key-macro", "编辑",
                        )),
                );
            } else {
                rows.push(input(
                    "virtual-controls.editor.action",
                    "动作",
                    &element.action,
                    "enter / space / ctrl+c / mouse_relative",
                ));
            }
            // The Flutter editor positions controls by dragging on the canvas.
            let mut property = |title: &str, name: &str, value: f64, min: f64, max: f64, divisions| {
                rows.push(crate::settings_ui::slider_row_with_divisions(
                    width,
                    theme,
                    font,
                    title,
                    &format!("virtual-controls.editor.{name}"),
                    value.clamp(min, max) as f32,
                    min as f32,
                    max as f32,
                    format!("{}%", (value * 100.0).round()),
                    divisions,
                ));
            };
            property("宽度", "width", element.width, 0.06, 0.6, None);
            property("高度", "height", element.height, 0.06, 0.6, None);
            property("透明度", "opacity", element.opacity, 0.15, 1.0, None);
            if element.r#type == VirtualControlElementType::Touchpad {
                property("圆角", "corner_radius", element.corner_radius_ratio, 0.0, 1.0, Some(20));
            }
            rows.push(
                View::group(
                    "virtual-controls.editor.layer-actions",
                    [
                        text_action(
                            "virtual-controls.editor.layer.down",
                            "下移层级",
                            MaterialIcon::ArrowDownward,
                            ColorRole::Primary,
                            element.layer > 0,
                        ),
                        text_action(
                            "virtual-controls.editor.layer.up",
                            "上移层级",
                            MaterialIcon::ArrowUpward,
                            ColorRole::Primary,
                            element.layer < 99,
                        ),
                        text_action(
                            "virtual-controls.editor.delete",
                            "删除控件",
                            MaterialIcon::DeleteOutline,
                            ColorRole::Error,
                            true,
                        ),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    gap: 2.0,
                    ..Layout::default()
                }),
            );
        }
        let card = AppSettingsSectionCard::new("控件属性", rows)
            .view("virtual-controls.editor.properties");
        View::new("virtual-controls.editor.properties-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([
                View::group("virtual-controls.editor.properties-body", [card]).with_layout(
                    Layout {
                        width: Some(width),
                        ..Layout::default()
                    },
                ),
            ])
    }

    pub fn mount_overlays(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        if let Some(editor) = self.macro_editor.as_mut() {
            editor.set_viewport(width, height);
            return editor.mount(host, width, height, theme, font, reduce_motion);
        }
        self.mount_dialog(host, width, height, theme, font)
    }

    pub fn mount_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(kind) = &self.dialog_kind else {
            return host;
        };
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        match kind {
            DialogKind::Create { draft } => {
                self.mount_create_dialog(modal, host, width, height, theme, font, draft)
            }
            DialogKind::Delete { name, .. } => {
                self.mount_delete_dialog(modal, host, width, height, theme, font, name)
            }
            DialogKind::Icon { selected } => {
                mount_icon_picker(modal, host, width, height, selected.as_deref())
            }
        }
    }

    fn mount_create_dialog(
        &self,
        modal: &AppMaterialDialogModal,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        draft: &str,
    ) -> View {
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(380.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = (probe.body.width() - 48.0).max(220.0) as f32;
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            (measure_styled(font, theme, caption, 14.0, None, Some(format)).width + 48.0).max(64.0)
        };
        let cancel_width = action_width("取消", font);
        let confirm_width = action_width("确定", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "virtual-controls.create.cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "virtual-controls.create.confirm",
                    "确定",
                    ColorRole::Primary,
                    confirm_width,
                ),
                width: confirm_width,
            },
        ];
        let input_view = input_with_width(
            "virtual-controls.create.name",
            draft,
            "方案名称",
            content_width,
        );
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height: 62.0,
            actions_height: 48.0,
        };
        let intrinsic = DrawSize::new(
            380.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let dialog = AppMaterialDialog {
            semantic_title: "新建方案".into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "virtual-controls.create.title",
            "新建方案",
            20.0,
            ColorRole::OnSurface,
            true,
        );
        let child = dialog.view(
            "virtual-controls.create.dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            input_view,
            actions,
        );
        modal.mount_at_width(
            "virtual-controls.create.dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    fn mount_delete_dialog(
        &self,
        modal: &AppMaterialDialogModal,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        name: &str,
    ) -> View {
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(380.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let body_text = format!("删除“{name}”？删除后无法撤销。至少会保留一个方案。");
        let body_format = TextFormat {
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let body_height = measure_styled(
            font,
            theme,
            &body_text,
            13.0,
            Some((probe.body.width() - 48.0).max(0.0) as f32),
            Some(body_format),
        )
        .height
        .max(18.0);
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            (measure_styled(font, theme, caption, 14.0, None, Some(format)).width + 48.0).max(64.0)
        };
        let cancel_width = action_width("取消", font);
        let delete_width = action_width("删除", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "virtual-controls.delete.cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "virtual-controls.delete.confirm",
                    "删除",
                    ColorRole::Error,
                    delete_width,
                ),
                width: delete_width,
            },
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height: f64::from(body_height),
            actions_height: 48.0,
        };
        let intrinsic = DrawSize::new(
            380.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body = text(
            "virtual-controls.delete.body",
            &body_text,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let dialog = AppMaterialDialog {
            semantic_title: "删除方案？".into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "virtual-controls.delete.title",
            "删除方案？",
            20.0,
            ColorRole::OnSurface,
            true,
        );
        let child = dialog.view(
            "virtual-controls.delete.dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            body,
            actions,
        );
        modal.mount_at_width(
            "virtual-controls.delete.dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }
}

fn icon_choice(
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    icon: MaterialIcon,
    selected: bool,
) -> View {
    let glyph = View::new(
        format!("{key}.glyph"),
        Widget::Icon {
            icon,
            size: 24.0,
            color: if selected { ColorRole::Primary } else { ColorRole::OnSurfaceVariant },
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let mut tile = AppMasterDetailSelectionTile::new(title).leading(glyph);
    if let Some(subtitle) = subtitle {
        tile = tile.subtitle(subtitle);
    }
    tile.min_tile_height(if subtitle.is_some() { 72.0 } else { 56.0 })
        .view(key, &AppMasterDetailSelectionTransition::new(selected, true), false)
}

fn mount_icon_picker(
    modal: &AppMaterialDialogModal,
    host: View,
    width: f32,
    height: f32,
    selected: Option<&str>,
) -> View {
    const KEY: &str = "virtual-controls.icons";
    const TITLE: &str = "选择内置键位图标";
    let viewport = AppDialogViewport::new(Size::new(width, height));
    let mut rows = vec![
        text("virtual-controls.icons.note", "使用 Material 图标，适配亮色与暗色主题。", 14.0,
            ColorRole::OnSurfaceVariant, false),
        icon_choice(
            "virtual-controls.icons.pick.__none__", "使用控件类型图标", None,
            MaterialIcon::HideImageOutlined, selected.is_none(),
        ),
    ];
    for (id, label, icon) in icons::OPTIONS {
        rows.push(icon_choice(
            &format!("{KEY}.pick.{id}"), label, Some(id), icon, selected == Some(id),
        ));
    }
    let actions = vec![AppDialogAction {
        view: dialog_action("virtual-controls.icons.cancel", "取消", ColorRole::Primary, 76.0),
        width: 76.0,
    }];
    let metrics = DialogChildMetrics {
        icon_height: None,
        title_height: 28.0,
        content_height: 40.0 + 56.0 + 72.0 * icons::OPTIONS.len() as f64,
        actions_height: 48.0,
    };
    let intrinsic = DrawSize::new(420.0, AppMaterialDialog::intrinsic_height(420.0, metrics, &actions));
    let Some(frame) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
        return host;
    };
    let content = View::group("virtual-controls.icons.options", rows).with_layout(Layout {
        stretch_children: true,
        ..Layout::default()
    });
    let dialog = AppMaterialDialog {
        semantic_title: TITLE.into(),
        ..Default::default()
    };
    let child = dialog.view(
        KEY, Size::new(frame.body.width() as f32, frame.body.height() as f32), metrics, None,
        text("virtual-controls.icons.title", TITLE, 20.0, ColorRole::OnSurface, true),
        content, actions,
    );
    modal.mount_at_width(KEY, host, child, viewport, intrinsic, f64::from(width))
}

fn profile_tile(profile: &VirtualControlProfile, selected: bool, reduce_motion: bool) -> View {
    let icon = if profile.is_applied {
        MaterialIcon::CheckCircle
    } else {
        MaterialIcon::GamepadOutlined
    };
    let leading = View::new(
        format!("virtual-controls.profile.{}.leading", profile.id),
        Widget::Icon {
            icon,
            size: 24.0,
            color: if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let trailing = View::new(
        format!("virtual-controls.profile.{}.chevron", profile.id),
        Widget::Icon {
            icon: MaterialIcon::ChevronRight,
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let subtitle = format!(
        "{} 个控件{}",
        profile.elements.len(),
        if profile.is_applied { " · 应用中" } else { "" }
    );
    AppMasterDetailSelectionTile::new(profile.name.clone())
        .subtitle(subtitle)
        .leading(leading)
        .trailing(trailing)
        .view(
            &format!("virtual-controls.select.{}", profile.id),
            &AppMasterDetailSelectionTransition::new(selected, reduce_motion),
            true,
        )
}

fn profile_preview(profile: &VirtualControlProfile, width: f32) -> View {
    let preview_width = width.max(1.0);
    let preview_height = (preview_width * 9.0 / 16.0).max(1.0);
    let mut children = Vec::new();
    for element in &profile.elements {
        let element_width = (element.width as f32 * preview_width).max(1.0);
        let element_height = (element.height as f32 * preview_height).max(1.0);
        let left = element.x as f32 * preview_width;
        let top = element.y as f32 * preview_height;
        let radius = (element.corner_radius_ratio as f32
            * element_width.min(element_height)
            * 0.5)
            .max(4.0);
        let surface = View::new(
            format!("virtual-profile-preview-{}.{}", profile.id, element.id),
            Widget::Surface {
                color: ColorRole::SecondaryContainer,
                radius,
            },
        )
        .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.8)
        .with_layout(Layout {
            width: Some(element_width),
            height: Some(element_height),
            absolute: Some(AbsolutePosition { left, top }),
            ..Layout::default()
        })
        .with_children(icons::preview_content(
            &format!("virtual-profile-preview-{}.{}", profile.id, element.id),
            element,
            element_width,
            element_height,
            ColorRole::OnSecondaryContainer,
        ))
        .with_opacity(element.opacity.clamp(0.0, 1.0) as f32);
        children.push(surface);
    }
    View::new(
        format!("virtual-profile-preview-{}", profile.id),
        Widget::Surface {
            color: ColorRole::SurfaceContainerHigh,
            radius: 18.0,
        },
    )
    .with_clip_radii(CornerRadii {
        top_left: 18.0,
        top_right: 18.0,
        bottom_right: 18.0,
        bottom_left: 18.0,
    })
    .with_layout(Layout {
        width: Some(preview_width),
        height: Some(preview_height),
        ..Layout::default()
    })
    .with_children(children)
}

fn profile_card(
    profile: &VirtualControlProfile,
    profiles: &[VirtualControlProfile],
    width: f32,
) -> View {
    let subtitle = format!(
        "{} 个控件{}",
        profile.elements.len(),
        if profile.is_applied {
            " · 应用中"
        } else {
            ""
        }
    );
    let actions = [
        text_action(
            &format!("virtual-controls.edit.{}", profile.id),
            "编辑布局",
            MaterialIcon::EditOutlined,
            ColorRole::Primary,
            true,
        ),
        text_action(
            &format!("virtual-controls.apply.{}", profile.id),
            if profile.is_applied {
                "已应用"
            } else {
                "应用"
            },
            MaterialIcon::DownloadDone,
            ColorRole::Primary,
            !profile.is_applied,
        ),
        text_action(
            &format!("virtual-controls.duplicate.{}", profile.id),
            "复制",
            MaterialIcon::CopyOutlined,
            ColorRole::Primary,
            true,
        ),
        text_action(
            &format!("virtual-controls.export.{}", profile.id),
            "导出",
            MaterialIcon::IosShareOutlined,
            ColorRole::Primary,
            true,
        ),
        text_action(
            &format!("virtual-controls.delete.{}", profile.id),
            "删除",
            MaterialIcon::DeleteOutline,
            ColorRole::Error,
            profiles.len() > 1,
        ),
    ];
    let children = vec![
        settings_info_row(
            AppConsistentSize::default(),
            &format!("virtual-controls.profile.{}.summary", profile.id),
            &profile.name,
            Some(&subtitle),
            None,
            Some(if profile.is_applied {
                MaterialIcon::CheckCircle
            } else {
                MaterialIcon::GamepadOutlined
            }),
        ),
        View::group(
            format!("virtual-controls.profile.{}.actions", profile.id),
            actions,
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 2.0,
            padding: 4.0,
            ..Layout::default()
        }),
        text(
            &format!("virtual-controls.profile.{}.status", profile.id),
            if profile.is_applied {
                "当前运行方案"
            } else {
                "未应用"
            },
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        ),
    ];
    View::new(
        format!("virtual-controls.profile.{}", profile.id),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 16.0,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.75)
    .with_layout(Layout {
        width: Some(width),
        gap: 4.0,
        padding: 8.0,
        ..Layout::default()
    })
    .with_children(children)
}

fn element_row(element: &VirtualControlElement, selected: bool) -> View {
    View::new(
        format!("virtual-controls.editor.select.{}", element.id),
        Widget::HitTarget {
            label: format!(
                "{} {}，动作 {}",
                element.r#type.label(),
                element.label,
                element.action
            ),
        },
    )
    .with_hit_target_style(HitTargetStyle::new(
        if selected {
            ColorRole::Primary
        } else {
            ColorRole::OnSurface
        },
        8.0,
        0.08,
        0.10,
        0.10,
    ))
    .with_layout(Layout {
        padding: 8.0,
        gap: 2.0,
        width: Some(312.0),
        ..Layout::default()
    })
    .with_children([
        text(
            &format!("virtual-controls.editor.row.{}.title", element.id),
            &format!(
                "{} {}",
                element.r#type.label(),
                if element.has_macro() {
                    "一键宏".into()
                } else {
                    element.label.clone()
                }
            ),
            14.0,
            if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurface
            },
            false,
        ),
        text(
            &format!("virtual-controls.editor.row.{}.subtitle", element.id),
            &format!("{} · 层级 {}", element.action, element.layer),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        ),
    ])
}

fn message_banner(key: &str, message: &str) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SecondaryContainer,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        padding: 12.0,
        ..Layout::default()
    })
    .with_children([text(
        &format!("{key}.text"),
        message,
        13.0,
        ColorRole::OnSecondaryContainer,
        false,
    )])
}

fn text_action(
    key: &str,
    label: &str,
    icon: MaterialIcon,
    color: ColorRole,
    enabled: bool,
) -> View {
    AppTextButtonIcon {
        label: label.into(),
        icon,
        icon_size: 18.0,
        font_size: 14.0,
        line_height: 20.0 / 14.0,
        weight: 500.0,
        color,
        icon_gap: 6.0,
        horizontal_padding: 10.0,
        min_height: 36.0,
        rtl: false,
    }
    .view(key)
    .disabled(!enabled)
}

fn input(key: &str, label: &str, value: &str, hint: &str) -> View {
    View::new(
        key,
        Widget::Input {
            label: label.into(),
            value: value.into(),
            hint: hint.into(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        width: Some(312.0),
        height: Some(56.0),
        ..Layout::default()
    })
}

fn input_with_width(key: &str, value: &str, hint: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Input {
            label: "方案名称".into(),
            value: value.into(),
            hint: hint.into(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(56.0),
        ..Layout::default()
    })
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

fn dialog_action(key: &str, caption: &str, _color: ColorRole, width: f32) -> View {
    AppExpressiveButton::new(caption, ButtonStyle::Text)
        .width(width)
        .view(key)
}

fn element_icon(kind: VirtualControlElementType) -> MaterialIcon {
    match kind {
        VirtualControlElementType::Button => MaterialIcon::RadioButtonChecked,
        VirtualControlElementType::Dpad => MaterialIcon::ControlCameraOutlined,
        VirtualControlElementType::Joystick => MaterialIcon::SportsEsportsOutlined,
        VirtualControlElementType::Touchpad => MaterialIcon::TouchAppOutlined,
        VirtualControlElementType::Group => MaterialIcon::JoinInner,
    }
}

fn default_size(kind: VirtualControlElementType) -> (f64, f64) {
    match kind {
        VirtualControlElementType::Button => (0.12, 0.12),
        VirtualControlElementType::Joystick => (0.20, 0.28),
        VirtualControlElementType::Touchpad => (0.34, 0.28),
        VirtualControlElementType::Dpad => (0.22, 0.30),
        VirtualControlElementType::Group => (0.22, 0.14),
    }
}

fn default_action(kind: VirtualControlElementType) -> &'static str {
    match kind {
        VirtualControlElementType::Button => "enter",
        VirtualControlElementType::Dpad | VirtualControlElementType::Joystick => "wasd",
        VirtualControlElementType::Touchpad => "mouse_relative",
        VirtualControlElementType::Group => "ctrl+c",
    }
}

fn unique_element_id(profile: &VirtualControlProfile) -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_micros());
    let mut suffix = 0;
    loop {
        let candidate = format!("control_{stamp:x}_{suffix}");
        if profile
            .elements
            .iter()
            .all(|element| element.id != candidate)
        {
            return candidate;
        }
        suffix += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::material::{Density, ThemeConfig};

    fn temp_store(name: &str) -> (VirtualControlStore, std::path::PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-virtual-controls-{name}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        (VirtualControlStore::at(root.clone()), root)
    }

    fn has_key(root: &View, key: &str) -> bool {
        root.key == key || root.children.iter().any(|child| has_key(child, key))
    }

    fn theme() -> Theme {
        Theme::new(ThemeConfig {
            density: Density::Standard,
            reduce_motion: true,
            ..ThemeConfig::default()
        })
    }

    #[test]
    fn touch_drag_and_icon_choice_update_only_the_selected_control() {
        let temporary = tempfile::tempdir().unwrap();
        let store = VirtualControlStore::at(temporary.path().to_owned());
        let mut ui = VirtualControlsUi::with_store(store.clone());
        ui.enter_editor(VirtualControlProfile::default_profile());
        ui.canvas_rect = Some(Rect::new(0.0, 0.0, 1000.0, 500.0));
        ui.element_rects.push(("confirm".into(), Rect::new(840.0, 330.0, 960.0, 390.0)));
        let touch = |id, phase, x, y| AppEvent::Touch { id, phase, x, y, force: None };
        assert!(ui.handle_pointer_event(&touch(1, TouchPhase::Started, 850.0, 340.0)));
        assert!(!ui.handle_pointer_event(&touch(2, TouchPhase::Moved, 80.0, 60.0)));
        assert!(ui.handle_pointer_event(&touch(1, TouchPhase::Moved, 510.0, 210.0)));
        assert!(ui.handle_pointer_event(&touch(1, TouchPhase::Ended, 510.0, 210.0)));
        let click = |ui: &mut VirtualControlsUi, key: &str| {
            ui.update(&Command::Click { key: key.into() }, true, AppMaterialDialogMotion::default())
        };
        click(&mut ui, "virtual-controls.editor.icon");
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let dialog = ui.mount_dialog(View::group("host", []), 320.0, 640.0, &theme(), &mut font);
        for (id, _, _) in icons::OPTIONS {
            assert!(has_key(&dialog, &format!("virtual-controls.icons.pick.{id}")));
        }
        click(&mut ui, "virtual-controls.icons.pick.fire");
        assert!(!ui.has_dialog());
        click(&mut ui, "virtual-controls.editor.undo");
        let Screen::Editor(editor) = &ui.screen else { panic!("editor closed") };
        assert!(editor.selected_element().unwrap().icon_id.is_none());
        click(&mut ui, "virtual-controls.editor.redo");
        click(&mut ui, "virtual-controls.editor.save");
        let profiles = store.load().unwrap();
        // Profiles are sorted by layer when saved. Identity survives sorting.
        let elements = &profiles[0].elements;
        let control = elements.iter().find(|element| element.id == "confirm").unwrap();
        assert_eq!((control.x, control.y), (0.5, 0.4));
        assert_eq!(control.icon_id.as_deref(), Some("fire"));
        assert_eq!(icons::surface_icon(control), Some(MaterialIcon::LocalFireDepartmentOutlined));
        assert!(elements.iter().filter(|e| e.id != "confirm").all(|e| e.icon_id.is_none()));
    }

    #[test]
    fn profile_list_create_dialog_and_editor_use_shared_controls_and_persist() {
        let (store, root) = temp_store("create");
        let mut ui = VirtualControlsUi::with_store(store.clone());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(1280.0, 820.0, &theme(), &mut font, true);
        for key in [
            "virtual-controls.header",
            "virtual-controls.import",
            "virtual-controls.create",
            "virtual-controls.profile.default.summary",
            "virtual-controls.edit.default",
            "virtual-controls.apply.default",
            "virtual-controls.duplicate.default",
            "virtual-controls.export.default",
            "virtual-controls.delete.default",
        ] {
            assert!(has_key(&view, key), "missing shared component key {key}");
        }

        assert_eq!(
            ui.update(
                &Command::Click {
                    key: "virtual-controls.create".into(),
                },
                true,
                AppMaterialDialogMotion::default(),
            ),
            VirtualControlsOutcome::Changed
        );
        assert!(ui.has_dialog());
        let dialog = ui.mount_dialog(View::group("host", []), 1280.0, 820.0, &theme(), &mut font);
        for key in [
            "virtual-controls.create.dialog/dialog",
            "virtual-controls.create.name",
            "virtual-controls.create.cancel",
            "virtual-controls.create.confirm",
        ] {
            assert!(has_key(&dialog, key), "missing dialog component key {key}");
        }
        ui.update(
            &Command::ChangeText {
                key: "virtual-controls.create.name".into(),
                value: "动作方案".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::Click {
                key: "virtual-controls.create.confirm".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(!ui.has_dialog());
        let editor = ui.view(1280.0, 820.0, &theme(), &mut font, true);
        for key in [
            "virtual-controls.editor.header",
            "virtual-controls.editor.undo",
            "virtual-controls.editor.redo",
            "virtual-controls.editor.save",
            "virtual-controls.editor.add.button",
            "virtual-controls.editor.add.group",
            "virtual-controls.editor.add.macro",
            "virtual-controls.editor.canvas",
            "virtual-controls.editor.properties",
        ] {
            assert!(has_key(&editor, key), "missing editor component key {key}");
        }
        let stored = store.load().unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored.last().unwrap().name, "动作方案");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn editor_adds_edits_validates_undoes_and_saves_to_v2_store() {
        let (store, root) = temp_store("edit");
        let mut ui = VirtualControlsUi::with_store(store.clone());
        ui.enter_editor(store.load_applied().unwrap());
        assert_eq!(
            ui.update(
                &Command::Click {
                    key: "virtual-controls.editor.add.group".into(),
                },
                true,
                AppMaterialDialogMotion::default(),
            ),
            VirtualControlsOutcome::Changed
        );
        {
            let Screen::Editor(editor) = &ui.screen else {
                panic!("editor stays active");
            };
            assert_eq!(editor.profile.elements.len(), 5);
            let added = editor.profile.elements.last().unwrap();
            assert_eq!(added.r#type, VirtualControlElementType::Group);
            assert_eq!(added.action, "ctrl+c");
            assert_eq!(editor.undo.len(), 1);
        }
        ui.update(
            &Command::Click {
                key: "virtual-controls.editor.undo".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        {
            let Screen::Editor(editor) = &ui.screen else {
                panic!("editor stays active");
            };
            assert_eq!(editor.profile.elements.len(), 4);
        }
        ui.update(
            &Command::Click {
                key: "virtual-controls.editor.redo".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        let Screen::Editor(editor) = &ui.screen else {
            panic!("editor stays active");
        };
        let added_id = editor.profile.elements.last().unwrap().id.clone();
        ui.update(
            &Command::Click {
                key: format!("virtual-controls.editor.select.{added_id}"),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::ChangeText {
                key: "virtual-controls.editor.action".into(),
                value: "not_a_real_action".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::Click {
                key: "virtual-controls.editor.save".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(matches!(ui.screen, Screen::Editor(_)));
        assert!(
            ui.message
                .as_deref()
                .is_some_and(|message| message.contains("保存失败"))
        );
        assert_eq!(store.load().unwrap()[0].elements.len(), 4);

        ui.update(
            &Command::ChangeText {
                key: "virtual-controls.editor.label".into(),
                value: "复制".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::ChangeText {
                key: "virtual-controls.editor.action".into(),
                value: "ctrl+v".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::ChangeNumber {
                key: "virtual-controls.editor.opacity.slider".into(),
                value: 0.55,
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::Click {
                key: "virtual-controls.editor.save".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(matches!(ui.screen, Screen::Profiles));
        let stored = store.load().unwrap();
        let saved = stored[0]
            .elements
            .iter()
            .find(|element| element.id == added_id)
            .unwrap();
        assert_eq!(saved.label, "复制");
        assert_eq!(saved.action, "ctrl+v");
        assert!((saved.opacity - 0.55).abs() < 1e-6);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn apply_duplicate_and_confirmed_delete_update_real_store() {
        let (store, root) = temp_store("actions");
        let profiles = store.create("第二方案").unwrap();
        let second_id = profiles.last().unwrap().id.clone();
        let mut ui = VirtualControlsUi::with_store(store.clone());
        ui.update(
            &Command::Click {
                key: format!("virtual-controls.apply.{second_id}"),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(
            store
                .load()
                .unwrap()
                .iter()
                .any(|profile| profile.id == second_id && profile.is_applied)
        );
        ui.update(
            &Command::Click {
                key: format!("virtual-controls.duplicate.{second_id}"),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(store.load().unwrap().len(), 3);
        let duplicate_id = store.load().unwrap().last().unwrap().id.clone();
        ui.update(
            &Command::Click {
                key: format!("virtual-controls.delete.{duplicate_id}"),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let dialog = ui.mount_dialog(View::group("host", []), 1280.0, 820.0, &theme(), &mut font);
        assert!(has_key(&dialog, "virtual-controls.delete.dialog/dialog"));
        assert!(has_key(&dialog, "virtual-controls.delete.cancel"));
        assert!(has_key(&dialog, "virtual-controls.delete.confirm"));
        ui.update(
            &Command::Click {
                key: "virtual-controls.delete.confirm".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(store.load().unwrap().len(), 2);
        assert!(
            store
                .load()
                .unwrap()
                .iter()
                .all(|profile| profile.id != duplicate_id)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn macro_editor_round_trip_updates_selected_element_and_undo_history() {
        let (store, root) = temp_store("macro-round-trip");
        let mut ui = VirtualControlsUi::with_store(store);
        ui.update(
            &Command::Click {
                key: "virtual-controls.edit.default".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        ui.update(
            &Command::Click {
                key: "virtual-controls.editor.add.macro".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        let added_id = match &ui.screen {
            Screen::Editor(editor) => editor.selected.clone().expect("macro selected"),
            Screen::Profiles => panic!("editor expected"),
        };
        ui.update(
            &Command::Click {
                key: "edit-one-key-macro.open".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(ui.macro_editor.is_some());
        let outcome = ui.update(
            &Command::ChangeText {
                key: "macro-keys-step_1".into(),
                value: "enter + a".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(matches!(outcome, VirtualControlsOutcome::Changed));
        ui.update(
            &Command::Click {
                key: "save-macro".into(),
            },
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(ui.macro_editor.is_none());
        let Screen::Editor(editor) = &ui.screen else {
            panic!("editor expected");
        };
        assert!(!editor.undo.is_empty());
        let element = editor
            .profile
            .elements
            .iter()
            .find(|element| element.id == added_id)
            .unwrap();
        let macro_ = element.r#macro.as_ref().expect("macro updated");
        assert_eq!(macro_.steps[0].keys, vec!["enter", "a"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn landscape_profiles_master_detail_selects_and_previews_profiles() {
        let (store, root) = temp_store("landscape");
        let profiles = store.create("第二方案").unwrap();
        let second_id = profiles.last().unwrap().id.clone();
        let mut ui = VirtualControlsUi::with_store(store);
        let mut font = CpuRenderer::new().with_windows_ui_fonts();

        let view = ui.view(1280.0, 820.0, &theme(), &mut font, true);
        let second_select = format!("virtual-controls.select.{second_id}");
        let second_preview = format!("virtual-profile-preview-{second_id}");
        for key in [
            "virtual-profiles-landscape",
            "virtual-controls.select.default",
            second_select.as_str(),
            "virtual-profile-preview-default",
        ] {
            assert!(has_key(&view, key), "missing landscape key {key}");
        }
        assert_eq!(
            ui.update(
                &Command::Click {
                    key: second_select.clone(),
                },
                true,
                AppMaterialDialogMotion::default(),
            ),
            VirtualControlsOutcome::Changed
        );
        assert_eq!(ui.selected_profile.as_deref(), Some(second_id.as_str()));
        let selected = ui.view(1280.0, 820.0, &theme(), &mut font, true);
        assert!(has_key(&selected, &second_preview));

        let compact = ui.view(700.0, 820.0, &theme(), &mut font, true);
        assert!(!has_key(&compact, "virtual-profiles-landscape"));
        assert!(has_key(&compact, "virtual-controls.profile.default.summary"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
