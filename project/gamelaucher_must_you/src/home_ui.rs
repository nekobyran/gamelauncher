//! Flutter `HomePage` library destination composed from shared components.
//!
//! The page keeps Flutter's top action bar, empty-library state and 18-item
//! paged project grid. Manual path entry stays in a shared Material dialog
//! until the native directory scanner and picker services are migrated.

use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use rustui::{
    core::{
        AbsolutePosition, ButtonStyle, ColorRole, Command, CornerRadii, Direction, KeyInput,
        Layout, MaterialIcon, Size, Snapshot, TextFormat, View, Widget,
        model::{HitTargetStyle, TextOverflow},
    },
    flutterdesign::{
        action_menu::{
            AppActionMenuEntry, AppActionMenuEvent, AppActionMenuItem, AppAdaptiveActionMenu,
            AppMenuPlatform, AppMenuTrigger,
        },
        controls::{
            AppAnchoredDropdown, AppDialogAction, AppDialogViewport, AppDropdownItem,
            AppFileFilter, AppFilePickerButton, AppFilePickerMotion, AppMaterialDialog,
            AppMaterialDialogModal, AppMaterialDialogMotion, AppMaterialModalEvent,
            DialogChildMetrics, DialogPresentation, DropdownOutput, DropdownUiContent,
            DropdownUiOptions, FilePickerEvent, FilePickerReply, FilePickerWork,
            IoAppFileBrowserPlatform, show_app_material_dialog_with_motion,
        },
        layouts::{
            AppPageIconSlots, AppPagedProjectList, AppPagedProjectListViewOptions, GridPadding,
            resolve_adaptive_column_count, resolve_adaptive_item_width,
        },
        settings_tiles::AppSettingsTile,
        theme::AppDesktopDensity,
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    platform::{AppEvent, ButtonState, Key, Modifiers, MouseButton, TouchPhase},
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};

use crate::{
    cover_loader::CoverPreview,
    game_launcher_layout::{
        MaterialButton, SPACING_LG, SPACING_MD, SPACING_XS, centered_row, flex_spacer, spacer,
        vertical_spacer,
    },
    game_scanner::ScannedGame,
    local_cover::{covers_directory_for_app_data, import_local_cover},
    package_editor::GameEngineType,
    state::{AppState, GameEntry, PlatformLaunchTarget, app_data_dir},
};

const RENAME_DIALOG: &str = "home-rename-dialog";
const RENAME_INPUT: &str = "rename-game-title";
const RENAME_CANCEL: &str = "home-rename-cancel";
const RENAME_CONFIRM: &str = "home-rename-confirm";
const EDIT_DIALOG: &str = "game-entry-dialog";
const EDIT_TITLE_INPUT: &str = "game-entry-title";
const EDIT_PACKAGE_INPUT: &str = "game-entry-package";
const EDIT_EXECUTABLE_INPUT: &str = "game-entry-executable";
const EDIT_CANCEL: &str = "game-entry-cancel";
const EDIT_CONFIRM: &str = "game-entry-confirm";
const EDIT_PICK_COVER: &str = "game-entry-pick-cover";
const ENTRY_LAUNCHER: &str = "game-entry-launcher";
const ENTRY_LAUNCHER_NOTE: &str =
    "启动器未声明公开文件接收契约时，只会打开应用，并明确提示在应用内选择游戏。";
const DELETE_DIALOG: &str = "home-delete-dialog";
const DELETE_CANCEL: &str = "home-delete-cancel";
const DELETE_CONFIRM: &str = "home-delete-confirm";
const GAME_MENU_BASE: &str = "home-game-menu";
const COVER_PICKER_BASE: &str = "home-cover-picker";
const SCAN_DIALOG: &str = "scan-discovered-games-dialog";
const SCAN_SELECT_ALL: &str = "select-all-scanned-games";
const SCAN_CLEAR: &str = "clear-scanned-games";
const SCAN_CANCEL: &str = "cancel-scanned-games";
const SCAN_CONFIRM: &str = "confirm-scanned-games";
const LONG_PRESS: Duration = Duration::from_millis(500);

pub enum HomeOutcome {
    Unchanged,
    Changed,
}

#[derive(Clone, Debug, Default)]
enum DialogKind {
    #[default]
    Add,
    Rename {
        path: String,
    },
    Delete {
        path: String,
    },
    Scan {
        candidates: Vec<ScannedGame>,
        selected: Vec<bool>,
    },
}

struct CoverImportDone {
    path: String,
    result: Result<String, String>,
}

#[derive(Clone, Debug)]
enum PickerTarget {
    GameCover(String),
    EntryCover,
}

struct PressTracker {
    id: Option<u64>,
    path: String,
    start_x: f64,
    start_y: f64,
    last_x: f64,
    last_y: f64,
    started: Instant,
}

impl PressTracker {
    fn moved_too_far(&self) -> bool {
        (self.last_x - self.start_x).abs() > 12.0 || (self.last_y - self.start_y).abs() > 12.0
    }
}

pub struct HomeUi {
    pager: AppPagedProjectList,
    dialog: Option<AppMaterialDialogModal>,
    dialog_kind: DialogKind,
    rename_value: String,
    entry_path: String,
    entry_engine: GameEngineType,
    entry_cover_source: Option<String>,
    edit_title: String,
    edit_package: String,
    edit_executable: String,
    edit_launcher: Option<String>,
    edit_error: Option<String>,
    launcher_menu: AppAnchoredDropdown<String>,
    launcher_item_ids: Vec<String>,
    launcher_trigger: Rect,
    viewport: Rect,
    menu: AppAdaptiveActionMenu,
    menu_platform: AppMenuPlatform,
    menu_target: Option<String>,
    menu_trigger: Rect,
    covers: crate::cover_loader::CoverLoader,
    tile_rects: Vec<(String, Rect)>,
    content_origin: (f32, f32),
    scale_factor: f64,
    picker: Option<AppFilePickerButton>,
    picker_target: Option<PickerTarget>,
    picker_motion: AppFilePickerMotion,
    picker_sender: Sender<FilePickerReply>,
    picker_receiver: Receiver<FilePickerReply>,
    cover_sender: Sender<CoverImportDone>,
    cover_receiver: Receiver<CoverImportDone>,
    pending_picker_requests: usize,
    pending_cover_imports: usize,
    last_cursor: Option<(f64, f64)>,
    touch_press: Option<PressTracker>,
    mouse_press: Option<PressTracker>,
    added_game_path: Option<String>,
    packaging: bool,
}

impl HomeUi {
    pub fn new() -> Self {
        let mut pager = AppPagedProjectList::new("home.games");
        pager.page_size = 18;
        pager.min_item_width = 160.0;
        pager.max_item_width = 220.0;
        pager.spacing = 16.0;
        pager.child_aspect_ratio = 0.72;
        pager.padding = GridPadding::new(16.0, 8.0, 16.0, 24.0);
        let (picker_sender, picker_receiver) = mpsc::channel();
        let (cover_sender, cover_receiver) = mpsc::channel();
        let (launcher_items, launcher_item_ids) = entry_launcher_items(cfg!(target_os = "android"));
        let mut launcher_menu = AppAnchoredDropdown::new(launcher_items);
        launcher_menu.value = Some("builtin".into());
        launcher_menu.label = Some("启动方式".into());
        launcher_menu.placeholder = "启动方式".into();
        Self {
            pager,
            dialog: None,
            dialog_kind: DialogKind::Add,
            rename_value: String::new(),
            entry_path: String::new(),
            entry_engine: GameEngineType::Windows,
            entry_cover_source: None,
            edit_title: String::new(),
            edit_package: String::new(),
            edit_executable: String::new(),
            edit_launcher: None,
            edit_error: None,
            launcher_menu,
            launcher_item_ids,
            launcher_trigger: Rect::default(),
            viewport: Rect::new(0.0, 0.0, 1280.0, 820.0),
            menu: AppAdaptiveActionMenu::new(Vec::new(), platform_menu_platform()),
            menu_platform: platform_menu_platform(),
            menu_target: None,
            menu_trigger: Rect::default(),
            covers: crate::cover_loader::CoverLoader::new(),
            tile_rects: Vec::new(),
            content_origin: (0.0, 0.0),
            scale_factor: 1.0,
            picker: None,
            picker_target: None,
            picker_motion: AppFilePickerMotion::new_for_presentation(true, true),
            picker_sender,
            picker_receiver,
            cover_sender,
            cover_receiver,
            pending_picker_requests: 0,
            pending_cover_imports: 0,
            last_cursor: None,
            touch_press: None,
            mouse_press: None,
            added_game_path: None,
            packaging: false,
        }
    }

    pub fn open_entry_editor(
        &mut self,
        path: &str,
        engine: GameEngineType,
        state: &AppState,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        self.close_menu_now(reduce_motion);
        self.entry_path = path.to_owned();
        self.entry_engine = engine;
        self.entry_cover_source = None;
        self.edit_package.clear();
        self.edit_executable.clear();
        self.edit_launcher = None;
        let existing = state.games.iter().find(|game| {
            game.path.replace('\\', "/").trim_end_matches('/')
                == path.replace('\\', "/").trim_end_matches('/')
        });
        self.edit_title = existing
            .map(|game| game.display_title())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| default_entry_title(path));
        if let Some(target) = existing.and_then(|game| game.external_launch_target()) {
            self.edit_launcher = target.normalized_launcher_id().map(str::to_owned);
            if let Some(package_id) = &target.package_id {
                self.edit_package = package_id.trim().to_owned();
            }
            if let Some(executable) = &target.executable_path {
                self.edit_executable = executable.trim().to_owned();
            }
        }
        if self.edit_executable.is_empty() && is_executable_path(path) {
            self.edit_executable = path.to_owned();
        }
        self.edit_error = None;
        let _ = self.launcher_menu.close(true);
        self.launcher_menu.value = Some(
            self.edit_launcher
                .clone()
                .unwrap_or_else(|| "builtin".into()),
        );
        self.open_material_dialog(DialogKind::Add, reduce_motion, dialog_motion);
    }

    pub fn take_added_game_path(&mut self) -> Option<String> {
        self.added_game_path.take()
    }

    pub fn open_scan_dialog(
        &mut self,
        scanned: Vec<ScannedGame>,
        state: &AppState,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> bool {
        let candidates: Vec<ScannedGame> = scanned
            .into_iter()
            .filter(|candidate| {
                let path = candidate.path.to_string_lossy();
                !state.games.iter().any(|game| {
                    game.path.replace('\\', "/").trim_end_matches('/')
                        == path.replace('\\', "/").trim_end_matches('/')
                })
            })
            .collect();
        if candidates.is_empty() {
            return false;
        }
        self.close_menu_now(reduce_motion);
        let selected = vec![true; candidates.len()];
        self.open_material_dialog(
            DialogKind::Scan {
                candidates,
                selected,
            },
            reduce_motion,
            dialog_motion,
        );
        true
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn has_overlay(&self) -> bool {
        self.dialog.is_some() || self.picker.is_some() || self.menu.is_visible()
    }

    pub fn set_content_origin(&mut self, x: f32, y: f32) {
        self.content_origin = (x, y);
    }

    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.scale_factor = scale_factor;
        }
    }

    pub fn set_packaging(&mut self, packaging: bool) {
        self.packaging = packaging;
    }

    pub fn is_animating(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(AppMaterialDialogModal::is_animating)
            || self.menu.needs_animation()
            || self.launcher_menu.is_animating()
            || self
                .picker
                .as_ref()
                .is_some_and(|_| self.picker_motion.is_animating())
    }

    pub fn is_busy(&self) -> bool {
        self.is_animating()
            || self.pending_picker_requests > 0
            || self.pending_cover_imports > 0
            || self.covers.is_busy()
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        let mut closed = false;
        if let Some(dialog) = &mut self.dialog {
            dialog.reduce_motion = reduce_motion;
            closed = dialog
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if closed {
            self.dialog = None;
        }
        self.menu.advance(elapsed, reduce_motion);
        self.launcher_menu
            .advance(elapsed.as_secs_f64(), reduce_motion);
        if self.picker.is_some() {
            self.picker_motion.advance(elapsed);
        }
        self.is_animating()
    }

    pub fn poll(&mut self, state: &mut AppState) -> bool {
        let mut changed = self.covers.poll();
        loop {
            let reply = match self.picker_receiver.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending_picker_requests = self.pending_picker_requests.saturating_sub(1);
            let events = self
                .picker
                .as_mut()
                .map(|picker| picker.apply_reply(reply))
                .unwrap_or_default();
            changed |= self.process_picker_events(events, state);
        }
        loop {
            let done = match self.cover_receiver.try_recv() {
                Ok(done) => done,
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending_cover_imports = self.pending_cover_imports.saturating_sub(1);
            match done.result {
                Ok(path) => {
                    state.set_game_cover(&done.path, Some(&path));
                }
                Err(error) => state.status = error,
            }
            changed = true;
        }
        changed
    }

    pub fn handle_pointer_event(
        &mut self,
        event: &AppEvent,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> bool {
        match event {
            AppEvent::CursorMoved { x, y } => {
                self.last_cursor = Some((*x, *y));
                if let Some(press) = self.mouse_press.as_mut() {
                    press.last_x = *x;
                    press.last_y = *y;
                    if press.moved_too_far() {
                        self.mouse_press = None;
                    }
                }
                false
            }
            AppEvent::CursorLeft => {
                self.last_cursor = None;
                self.mouse_press = None;
                false
            }
            AppEvent::MouseInput {
                button: MouseButton::Left,
                state: ButtonState::Pressed,
            } if self.dialog.is_none() && self.picker.is_none() && !self.menu.is_visible() => {
                let Some((x, y)) = self.last_cursor else {
                    return false;
                };
                let Some((path, _)) = self.tile_hit(x, y) else {
                    return false;
                };
                self.mouse_press = Some(PressTracker {
                    id: None,
                    path,
                    start_x: x,
                    start_y: y,
                    last_x: x,
                    last_y: y,
                    started: Instant::now(),
                });
                false
            }
            AppEvent::MouseInput {
                button: MouseButton::Left,
                state: ButtonState::Released,
            } => {
                let Some(press) = self.mouse_press.take() else {
                    return false;
                };
                if press.moved_too_far() || press.started.elapsed() < LONG_PRESS {
                    return false;
                }
                if self.dialog.is_some() || self.picker.is_some() || self.menu.is_visible() {
                    return false;
                }
                let Some((x, y)) = self.last_cursor else {
                    return false;
                };
                let Some((path, rect)) = self.tile_hit(x, y) else {
                    return false;
                };
                if path != press.path {
                    return false;
                }
                self.activate_tile_menu(
                    &path,
                    rect,
                    rustui::render::Point::new(x, y),
                    state,
                    reduce_motion,
                )
            }
            AppEvent::MouseInput {
                button: MouseButton::Right,
                state: ButtonState::Pressed,
            } if self.dialog.is_none() && self.picker.is_none() => {
                let Some((x, y)) = self.last_cursor else {
                    return false;
                };
                if let Some((path, rect)) = self.tile_hit(x, y) {
                    self.activate_tile_menu(
                        &path,
                        rect,
                        rustui::render::Point::new(x, y),
                        state,
                        reduce_motion,
                    )
                } else if self.menu.is_open() {
                    self.close_menu_now(reduce_motion);
                    true
                } else {
                    false
                }
            }
            AppEvent::Touch {
                id, phase, x, y, ..
            } => {
                if self.dialog.is_some()
                    || self.picker.is_some()
                    || self.menu.is_visible()
                {
                    return false;
                }
                match phase {
                    TouchPhase::Started => {
                        if let Some((path, _)) = self.tile_hit(*x, *y) {
                            self.touch_press = Some(PressTracker {
                                id: Some(*id),
                                path,
                                start_x: *x,
                                start_y: *y,
                                last_x: *x,
                                last_y: *y,
                                started: Instant::now(),
                            });
                        }
                        false
                    }
                    TouchPhase::Moved => {
                        if let Some(press) =
                            self.touch_press.as_mut().filter(|press| press.id == Some(*id))
                        {
                            press.last_x = *x;
                            press.last_y = *y;
                            if press.moved_too_far() {
                                self.touch_press = None;
                            }
                        }
                        false
                    }
                    TouchPhase::Ended => {
                        let Some(press) = self
                            .touch_press
                            .take()
                            .filter(|press| press.id == Some(*id))
                        else {
                            return false;
                        };
                        if press.moved_too_far() || press.started.elapsed() < LONG_PRESS {
                            return false;
                        }
                        let Some((path, rect)) = self.tile_hit(*x, *y) else {
                            return false;
                        };
                        if path != press.path {
                            return false;
                        }
                        self.activate_tile_menu(
                            &path,
                            rect,
                            rustui::render::Point::new(*x, *y),
                            state,
                            reduce_motion,
                        )
                    }
                    TouchPhase::Cancelled => {
                        if self
                            .touch_press
                            .as_ref()
                            .is_some_and(|press| press.id == Some(*id))
                        {
                            self.touch_press = None;
                        }
                        false
                    }
                }
            }
            _ => false,
        }
    }

    fn tile_hit(&self, x: f64, y: f64) -> Option<(String, Rect)> {
        self.tile_rects
            .iter()
            .find(|(_, rect)| rect.contains(rustui::render::Point::new(x, y)))
            .map(|(path, rect)| (path.clone(), *rect))
    }

    fn activate_tile_menu(
        &mut self,
        path: &str,
        rect: Rect,
        point: rustui::render::Point,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> bool {
        state.selected_game_path = Some(path.to_owned());
        let title = state
            .games
            .iter()
            .find(|game| game.path == path)
            .map(|game| game.display_title())
            .unwrap_or_else(|| path.to_owned());
        let trigger = if self.menu_platform.is_desktop() {
            AppMenuTrigger::Secondary(point)
        } else {
            AppMenuTrigger::LongPress(point)
        };
        self.open_game_menu(path, &title, rect, trigger, reduce_motion)
    }

    pub fn handle_key_event(
        &mut self,
        key: &Key,
        modifiers: &Modifiers,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> bool {
        if self.picker.is_some() {
            let Some(input) = platform_key_input(key) else {
                return false;
            };
            let events = self
                .picker
                .as_mut()
                .and_then(|picker| picker.handle_key(COVER_PICKER_BASE, input))
                .unwrap_or_default();
            return self.process_picker_events(events, state);
        }
        if self.dialog.is_some() {
            return false;
        }
        if self.menu.is_open() {
            let Some(input) = platform_key_input(key) else {
                return false;
            };
            let event = self.menu.key(input, reduce_motion);
            return self.handle_menu_event(event, state, reduce_motion);
        }
        let context_key = matches!(key, Key::Named(name) if name == "ContextMenu")
            || matches!(key, Key::Named(name) if name == "F10" && modifiers.shift);
        if !context_key {
            return false;
        }
        let Some(path) = state
            .selected_game()
            .map(|game| game.path.clone())
            .or_else(|| self.tile_rects.first().map(|(path, _)| path.clone()))
        else {
            return false;
        };
        let Some((_, rect)) = self
            .tile_rects
            .iter()
            .find(|(candidate, _)| *candidate == path)
        else {
            return false;
        };
        let rect = *rect;
        state.selected_game_path = Some(path.clone());
        let title = state
            .games
            .iter()
            .find(|game| game.path == path)
            .map(|game| game.display_title())
            .unwrap_or_else(|| path.clone());
        self.open_game_menu(&path, &title, rect, AppMenuTrigger::Keyboard, reduce_motion)
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        state: &mut AppState,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> HomeOutcome {
        if self.picker.is_some() {
            let events = if matches!(command, Command::Back) {
                self.picker
                    .as_mut()
                    .and_then(AppFilePickerButton::handle_system_back)
                    .unwrap_or_default()
            } else {
                self.picker
                    .as_mut()
                    .map(|picker| picker.handle_command(COVER_PICKER_BASE, command))
                    .unwrap_or_default()
            };
            let changed = self.process_picker_events(events, state);
            return if changed {
                HomeOutcome::Changed
            } else {
                HomeOutcome::Unchanged
            };
        }
        if self.dialog.is_some() {
            if matches!(self.dialog_kind, DialogKind::Add)
                && self.dispatch_launcher_dropdown_command(command, reduce_motion)
            {
                return HomeOutcome::Changed;
            }
            return self.handle_dialog_command(command, state, reduce_motion);
        }
        if self.menu.is_visible() {
            let event = self
                .menu
                .handle_command(GAME_MENU_BASE, command, reduce_motion);
            let changed = self.handle_menu_event(event, state, reduce_motion);
            if changed
                || self.menu.is_open()
                || matches!(command, Command::Click { .. } | Command::Back)
            {
                return HomeOutcome::Changed;
            }
        }
        if let Command::Click { key } = command
            && let Some(path) = key.strip_prefix("game-tile-")
            && state.games.iter().any(|game| game.path == path)
        {
            state.selected_game_path = Some(path.to_owned());
            return HomeOutcome::Changed;
        }
        let _ = dialog_motion;
        if self
            .pager
            .handle_command(command, state.games.len())
            .is_some()
        {
            return HomeOutcome::Changed;
        }
        HomeOutcome::Unchanged
    }

    fn dispatch_launcher_dropdown_command(
        &mut self,
        command: &Command,
        reduce_motion: bool,
    ) -> bool {
        let options = {
            let mut options =
                DropdownUiOptions::new(ENTRY_LAUNCHER, self.launcher_trigger, self.viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &self.launcher_item_ids;
            options.text_format = Some(entry_dropdown_text_format());
            options
        };
        let dispatch = self.launcher_menu.handle_command(options, command);
        if let Some(DropdownOutput::Selected(value)) = dispatch.output {
            self.edit_launcher = (value != "builtin").then(|| value.clone());
            self.launcher_menu.value = Some(value);
            self.edit_error = None;
        }
        dispatch.handled
    }

    fn handle_dialog_command(
        &mut self,
        command: &Command,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> HomeOutcome {
        let background = matches!(command, Command::Back);
        let cancel_key = match self.dialog_kind {
            DialogKind::Add => EDIT_CANCEL,
            DialogKind::Rename { .. } => RENAME_CANCEL,
            DialogKind::Delete { .. } => DELETE_CANCEL,
            DialogKind::Scan { .. } => SCAN_CANCEL,
        };
        if background || matches!(command, Command::Click { key } if key == cancel_key) {
            self.dismiss_dialog(background);
            return HomeOutcome::Changed;
        }
        if let DialogKind::Scan { selected, .. } = &mut self.dialog_kind {
            match command {
                Command::Click { key } if key == SCAN_SELECT_ALL => {
                    selected.fill(true);
                    return HomeOutcome::Changed;
                }
                Command::Click { key } if key == SCAN_CLEAR => {
                    selected.fill(false);
                    return HomeOutcome::Changed;
                }
                Command::Click { key } => {
                    if let Some(index) = scan_candidate_index(key) {
                        if let Some(value) = selected.get_mut(index) {
                            *value = !*value;
                            return HomeOutcome::Changed;
                        }
                    }
                }
                Command::ChangeBool { key, value } => {
                    if let Some(index) = scan_candidate_index(key) {
                        if let Some(entry) = selected.get_mut(index) {
                            *entry = *value;
                            return HomeOutcome::Changed;
                        }
                    }
                }
                _ => {}
            }
        }
        if matches!(self.dialog_kind, DialogKind::Add) {
            match command {
                Command::Click { key } if key == EDIT_PICK_COVER => {
                    self.open_entry_cover_picker(reduce_motion);
                    return HomeOutcome::Changed;
                }
                Command::ChangeText { key, value } if key == EDIT_TITLE_INPUT => {
                    self.edit_title.clone_from(value);
                    self.edit_error = None;
                    return HomeOutcome::Changed;
                }
                Command::ChangeText { key, value } if key == EDIT_PACKAGE_INPUT => {
                    self.edit_package.clone_from(value);
                    return HomeOutcome::Changed;
                }
                Command::ChangeText { key, value } if key == EDIT_EXECUTABLE_INPUT => {
                    self.edit_executable.clone_from(value);
                    self.edit_error = None;
                    return HomeOutcome::Changed;
                }
                _ => {}
            }
        }
        let confirm_key = match self.dialog_kind {
            DialogKind::Add => EDIT_CONFIRM,
            DialogKind::Rename { .. } => RENAME_CONFIRM,
            DialogKind::Delete { .. } => DELETE_CONFIRM,
            DialogKind::Scan { .. } => SCAN_CONFIRM,
        };
        if matches!(command, Command::Click { key } if key == confirm_key) {
            match self.dialog_kind.clone() {
                DialogKind::Add => {
                    let title = self.edit_title.trim();
                    if title.is_empty() {
                        self.edit_error = Some("请输入游戏名称".into());
                        return HomeOutcome::Changed;
                    }
                    let target = match self.edit_launcher.as_deref() {
                        None => None,
                        Some("customExecutable") => {
                            let executable = self.edit_executable.trim();
                            if executable.is_empty() {
                                self.edit_error = Some("请选择外置可执行文件".into());
                                return HomeOutcome::Changed;
                            }
                            Some(PlatformLaunchTarget {
                                kind: "windowsExecutable".into(),
                                launcher_id: Some("customExecutable".into()),
                                executable_path: Some(executable.to_owned()),
                                ..PlatformLaunchTarget::default()
                            })
                        }
                        Some(launcher_id) => {
                            let package = self.edit_package.trim();
                            Some(PlatformLaunchTarget {
                                kind: "platformApplication".into(),
                                launcher_id: Some(launcher_id.to_owned()),
                                package_id: (!package.is_empty())
                                    .then(|| package.to_owned()),
                                ..PlatformLaunchTarget::default()
                            })
                        }
                    };
                    let cover_path = match self.entry_cover_source.as_deref() {
                        Some(source) => match import_local_cover(
                            Path::new(source),
                            &covers_directory_for_app_data(&app_data_dir()),
                        ) {
                            Ok(path) => Some(path),
                            Err(_) => {
                                self.edit_error = Some("所选封面无法读取".into());
                                return HomeOutcome::Changed;
                            }
                        },
                        None => None,
                    };
                    match state.add_game_from_source(
                        &self.entry_path,
                        self.entry_engine,
                        Some(title),
                        target,
                        cover_path.as_deref(),
                    ) {
                        Ok(added) => {
                            if added {
                                self.added_game_path = state.selected_game_path.clone();
                            }
                            self.edit_error = None;
                            self.dismiss_dialog(false);
                        }
                        Err(error) => self.edit_error = Some(error),
                    }
                    return HomeOutcome::Changed;
                }
                DialogKind::Rename { path } => {
                    state.rename_game(&path, &self.rename_value);
                    self.dismiss_dialog(false);
                    return HomeOutcome::Changed;
                }
                DialogKind::Delete { path } => {
                    state.remove_game_by_path(&path);
                    self.dismiss_dialog(false);
                    return HomeOutcome::Changed;
                }
                DialogKind::Scan {
                    candidates,
                    selected,
                } => {
                    let chosen: Vec<ScannedGame> = candidates
                        .into_iter()
                        .zip(selected)
                        .filter(|(_, selected)| *selected)
                        .map(|(candidate, _)| candidate)
                        .collect();
                    if chosen.is_empty() {
                        return HomeOutcome::Unchanged;
                    }
                    let added = state.import_scanned_games(&chosen);
                    state.status = format!("已加入 {added} / {} 个所选游戏", chosen.len());
                    self.dismiss_dialog(false);
                    return HomeOutcome::Changed;
                }
            }
        }
        if matches!(command, Command::ChangeText { key, .. } if key == RENAME_INPUT) {
            if let Command::ChangeText { value, .. } = command {
                self.rename_value.clone_from(value);
            }
            return HomeOutcome::Changed;
        }
        HomeOutcome::Unchanged
    }

    fn open_game_menu(
        &mut self,
        path: &str,
        title: &str,
        trigger_rect: Rect,
        trigger: AppMenuTrigger,
        reduce_motion: bool,
    ) -> bool {
        let rename_id = format!("game-menu-rename-{path}");
        let cover_id = format!("game-menu-cover-{path}");
        let delete_id = format!("game-menu-delete-{path}");
        let entries = vec![
            AppActionMenuEntry::Item(AppActionMenuItem {
                id: rename_id.clone(),
                label: "重命名".into(),
                icon: None,
                shortcut: None,
                enabled: true,
                destructive: false,
            }),
            AppActionMenuEntry::Item(AppActionMenuItem {
                id: cover_id.clone(),
                label: "设置封面".into(),
                icon: None,
                shortcut: None,
                enabled: true,
                destructive: false,
            }),
            AppActionMenuEntry::Item(AppActionMenuItem {
                id: delete_id.clone(),
                label: "删除".into(),
                icon: None,
                shortcut: None,
                enabled: true,
                destructive: true,
            }),
        ];
        self.menu = AppAdaptiveActionMenu::new(entries, self.menu_platform);
        self.menu.semantic_label = Some(format!("{title} 操作菜单"));
        self.menu
            .set_view_icon(rename_id, MaterialIcon::EditOutlined);
        self.menu
            .set_view_icon(cover_id, MaterialIcon::ImageOutlined);
        self.menu
            .set_view_icon(delete_id, MaterialIcon::DeleteOutline);
        self.menu_target = Some(path.to_owned());
        self.menu_trigger = trigger_rect;
        self.menu.trigger(trigger, reduce_motion).is_some()
    }

    fn close_menu_now(&mut self, reduce_motion: bool) {
        self.menu.close(reduce_motion);
        if !self.menu.is_visible() {
            self.menu_target = None;
        }
    }

    fn handle_menu_event(
        &mut self,
        event: Option<AppActionMenuEvent>,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> bool {
        let Some(event) = event else {
            return false;
        };
        match event {
            AppActionMenuEvent::Selected(id) => {
                let Some(path) = self.menu_target.clone() else {
                    return false;
                };
                if id == format!("game-menu-rename-{path}") {
                    self.open_rename_dialog(&path, state, reduce_motion);
                    true
                } else if id == format!("game-menu-cover-{path}") {
                    self.open_cover_picker(&path, reduce_motion);
                    true
                } else if id == format!("game-menu-delete-{path}") {
                    self.open_delete_dialog(&path, state, reduce_motion);
                    true
                } else {
                    false
                }
            }
            AppActionMenuEvent::Closed => {
                if !self.menu.is_visible() {
                    self.menu_target = None;
                }
                true
            }
            AppActionMenuEvent::Opened
            | AppActionMenuEvent::SubmenuOpened
            | AppActionMenuEvent::SubmenuClosed => true,
        }
    }

    fn open_rename_dialog(&mut self, path: &str, state: &AppState, reduce_motion: bool) {
        let Some(game) = state.games.iter().find(|game| game.path == path) else {
            return;
        };
        self.rename_value = game.display_title();
        self.close_menu_now(reduce_motion);
        self.open_material_dialog(
            DialogKind::Rename {
                path: path.to_owned(),
            },
            reduce_motion,
            AppMaterialDialogMotion::Spatial,
        );
    }

    fn open_delete_dialog(&mut self, path: &str, state: &AppState, reduce_motion: bool) {
        if !state.games.iter().any(|game| game.path == path) {
            return;
        }
        self.close_menu_now(reduce_motion);
        self.open_material_dialog(
            DialogKind::Delete {
                path: path.to_owned(),
            },
            reduce_motion,
            AppMaterialDialogMotion::Spatial,
        );
    }

    fn open_material_dialog(
        &mut self,
        kind: DialogKind,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        if self.dialog.is_some() {
            return;
        }
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            None,
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        self.dialog = Some(modal);
        self.dialog_kind = kind;
    }

    fn open_cover_picker(&mut self, path: &str, reduce_motion: bool) {
        self.close_menu_now(reduce_motion);
        let mut picker = AppFilePickerButton::default();
        picker.filters = vec![AppFileFilter {
            label: "图片".into(),
            extensions: vec![
                "png".into(),
                "jpg".into(),
                "jpeg".into(),
                "webp".into(),
                "bmp".into(),
                "gif".into(),
            ],
        }];
        picker.browse_label = "选择游戏封面".into();
        picker.empty_label = "未选择封面".into();
        picker.initial_directory = Path::new(path)
            .parent()
            .filter(|directory| directory.is_dir())
            .map(|directory| directory.to_string_lossy().into_owned());
        self.picker_target = Some(PickerTarget::GameCover(path.to_owned()));
        let events = picker.handle_command(
            COVER_PICKER_BASE,
            &Command::Click {
                key: format!("{COVER_PICKER_BASE}/trigger"),
            },
        );
        self.picker_motion = AppFilePickerMotion::new_for_presentation(true, reduce_motion);
        self.picker_motion.sync_picker(&picker, reduce_motion);
        self.picker = Some(picker);
        self.dispatch_picker_requests(events);
    }

    fn open_entry_cover_picker(&mut self, reduce_motion: bool) {
        if self.picker.is_some() {
            return;
        }
        let mut picker = AppFilePickerButton::default();
        picker.filters = vec![AppFileFilter {
            label: "图片".into(),
            extensions: vec![
                "png".into(),
                "jpg".into(),
                "jpeg".into(),
                "webp".into(),
                "bmp".into(),
                "gif".into(),
            ],
        }];
        picker.browse_label = "选择封面图片".into();
        picker.empty_label = "未选择封面".into();
        picker.initial_directory = Path::new(&self.entry_path)
            .parent()
            .filter(|directory| directory.is_dir())
            .map(|directory| directory.to_string_lossy().into_owned());
        self.picker_target = Some(PickerTarget::EntryCover);
        let events = picker.handle_command(
            COVER_PICKER_BASE,
            &Command::Click {
                key: format!("{COVER_PICKER_BASE}/trigger"),
            },
        );
        self.picker_motion = AppFilePickerMotion::new_for_presentation(true, reduce_motion);
        self.picker_motion.sync_picker(&picker, reduce_motion);
        self.picker = Some(picker);
        self.dispatch_picker_requests(events);
    }

    fn dispatch_picker_requests(&mut self, events: Vec<FilePickerEvent>) {
        for event in events {
            if let FilePickerEvent::Request(work) = event {
                self.queue_picker_work(work);
            }
        }
    }

    fn queue_picker_work(&mut self, work: FilePickerWork) {
        self.pending_picker_requests += 1;
        if spawn_picker_work(work, self.picker_sender.clone()).is_err() {
            self.pending_picker_requests = self.pending_picker_requests.saturating_sub(1);
        }
    }

    fn process_picker_events(
        &mut self,
        events: Vec<FilePickerEvent>,
        state: &mut AppState,
    ) -> bool {
        let mut changed = false;
        for event in events {
            match event {
                FilePickerEvent::Request(work) => {
                    self.queue_picker_work(work);
                }
                FilePickerEvent::Selected(entry) => {
                    changed = true;
                    self.picker = None;
                    match self.picker_target.take() {
                        Some(PickerTarget::GameCover(path)) => {
                            self.pending_cover_imports += 1;
                            state.status = "正在导入游戏封面".into();
                            let sender = self.cover_sender.clone();
                            let source = entry.path;
                            let spawned = thread::Builder::new()
                                .name("must-you-cover-import".into())
                                .spawn(move || {
                                    let result = import_local_cover(
                                        Path::new(&source),
                                        &covers_directory_for_app_data(&app_data_dir()),
                                    );
                                    let _ = sender.send(CoverImportDone { path, result });
                                });
                            if spawned.is_err() {
                                self.pending_cover_imports =
                                    self.pending_cover_imports.saturating_sub(1);
                                state.status = "封面导入线程启动失败".into();
                            }
                        }
                        Some(PickerTarget::EntryCover) => {
                            self.entry_cover_source = Some(entry.path);
                            self.edit_error = None;
                        }
                        None => {}
                    }
                }
                FilePickerEvent::Cancelled => {
                    changed = true;
                    self.picker = None;
                    self.picker_target = None;
                }
                FilePickerEvent::Host(_) => {}
            }
        }
        changed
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
        }
    }

    pub fn view(
        &mut self,
        state: &AppState,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let top_height = if width >= 840.0 { 64.0 } else { 116.0 };
        let body_height = (height - top_height - 1.0).max(1.0);
        let top = top_action_bar(state, width, top_height, self.packaging);
        let divider = View::new("home.top-divider", Widget::Divider).with_layout(Layout {
            width: Some(width),
            height: Some(1.0),
            ..Layout::default()
        });
        let ordered = state.sorted_game_indices();
        self.tile_rects.clear();
        let body = if ordered.is_empty() {
            empty_library(width, body_height, theme, font)
        } else {
            let options = AppPagedProjectListViewOptions {
                width: f64::from(width),
                height: Some(f64::from(body_height)),
                rtl: false,
                safe_bottom: 0.0,
                page_label_width: 0.0,
                empty_label_width: 0.0,
                page_label: None,
                tooltips: [
                    "第一页".into(),
                    "上一页".into(),
                    "下一页".into(),
                    "最后一页".into(),
                ],
                empty_placeholder: None,
                icons: pager_icons(),
            };
            let selected_path = state.selected_game().map(|game| game.path.clone());
            let scale = theme.config.text_scale;
            self.pager.update_item_count(ordered.len());
            let page_state = self.pager.state(ordered.len());
            let padding = self.pager.padding;
            let available = (f64::from(width) - padding.horizontal()).max(0.0);
            let columns = resolve_adaptive_column_count(
                available,
                self.pager.min_item_width,
                self.pager.max_item_width,
                self.pager.spacing,
                1,
                8,
            );
            let item_width =
                resolve_adaptive_item_width(available, columns, self.pager.spacing) as f32;
            let extent = self
                .pager
                .item_extent
                .unwrap_or(f64::from(item_width) / self.pager.child_aspect_ratio)
                as f32;
            let mut page_views = HashMap::new();
            for page_index in page_state.range.clone() {
                let game = &state.games[ordered[page_index]];
                if let Some(path) = game.cover_path.as_deref() {
                    self.covers.request_local(path);
                }
                let measured = measure_tile(game, item_width, extent, theme, font);
                let preview = game.cover_path.as_deref().and_then(|path| {
                    self.covers.preview_local(
                        path,
                        measured.cover_width,
                        measured.cover_height,
                        self.scale_factor,
                    )
                });
                let relative = page_index - page_state.range.start;
                let column = relative % columns;
                let row = relative / columns;
                let x = f64::from(self.content_origin.0)
                    + padding.left
                    + column as f64 * (f64::from(item_width) + self.pager.spacing);
                let y = f64::from(self.content_origin.1)
                    + f64::from(top_height)
                    + 1.0
                    + padding.top
                    + row as f64 * (f64::from(extent) + self.pager.spacing);
                self.tile_rects.push((
                    game.path.clone(),
                    Rect::new(x, y, x + f64::from(item_width), y + f64::from(extent)),
                ));
                page_views.insert(
                    page_index,
                    game_tile(
                        game,
                        selected_path.as_deref() == Some(game.path.as_str()),
                        preview.as_ref(),
                        &measured,
                        theme,
                    ),
                );
            }
            self.pager.view_measured_with_builder(
                ordered.len(),
                &options,
                font,
                scale,
                |page_index| {
                    page_views
                        .remove(&page_index)
                        .expect("pager builds only the current page")
                },
            )
        };
        View::group("home.page", [top, divider, body]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
    }

    pub fn mount_dialog(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        state: &AppState,
    ) -> View {
        self.mount_overlays(host, width, height, theme, font, state)
    }

    pub fn mount_overlays(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        state: &AppState,
    ) -> View {
        self.viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut base = if self.dialog.is_some() {
            self.mount_material_dialog(host, width, height, theme, font, state)
        } else if self.menu.is_visible() {
            let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
            let text_scale = f64::from(theme.config.text_scale);
            let geometry = {
                let mut measure = |text: &str, size: f32| {
                    let measured = measure_styled(font, theme, text, size, None, None);
                    DrawSize::new(f64::from(measured.width), f64::from(measured.height))
                };
                self.menu.geometry(
                    self.menu_trigger,
                    viewport,
                    Default::default(),
                    true,
                    text_scale,
                    &mut measure,
                )
            };
            let overlay = {
                let mut measure = |text: &str, size: f32| {
                    let measured = measure_styled(font, theme, text, size, None, None);
                    DrawSize::new(f64::from(measured.width), f64::from(measured.height))
                };
                self.menu
                    .overlay_view(GAME_MENU_BASE, viewport, &geometry, &mut measure)
            };
            if let Some(overlay) = overlay {
                View::group("home.menu-root", [host, overlay]).with_layout(Layout {
                    width: Some(width),
                    height: Some(height),
                    ..Layout::default()
                })
            } else {
                host
            }
        } else {
            host
        };
        if self.picker.is_some() {
            let reduce_motion = state.settings.reduce_motion;
            if let Some(picker) = self.picker.as_ref() {
                self.picker_motion.sync_picker(picker, reduce_motion);
            }
            if let Some(picker) = self.picker.as_ref() {
                base = picker.mount_with_motion(
                    COVER_PICKER_BASE,
                    base,
                    Size::new(width, height),
                    true,
                    Some(&self.picker_motion),
                );
            }
        }
        if self.dialog.is_some()
            && matches!(self.dialog_kind, DialogKind::Add)
            && self.launcher_menu.overlay_visible()
            && let Some(overlay) =
                self.launcher_overlay(width, height, theme, font, state.settings.reduce_motion)
        {
            return View::group("home.entry-overlay-root", [base, overlay]).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            });
        }
        base
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        if !matches!(self.dialog_kind, DialogKind::Add) || !self.launcher_menu.overlay_visible() {
            return false;
        }
        let trigger_key = format!("{ENTRY_LAUNCHER}/trigger");
        let Some(node) = snapshot.nodes.iter().find(|node| node.key == trigger_key) else {
            return false;
        };
        let bounds = node.bounds;
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return false;
        }
        let next = Rect::new(
            f64::from(bounds.x),
            f64::from(bounds.y),
            f64::from(bounds.x + bounds.width),
            f64::from(bounds.y + bounds.height),
        );
        let changed = (self.launcher_trigger.x0 - next.x0).abs() > 0.25
            || (self.launcher_trigger.y0 - next.y0).abs() > 0.25
            || (self.launcher_trigger.width() - next.width()).abs() > 0.25
            || (self.launcher_trigger.height() - next.height()).abs() > 0.25;
        if changed {
            self.launcher_trigger = next;
        }
        changed
    }

    fn launcher_overlay(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Option<View> {
        let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let options = {
            let mut options =
                DropdownUiOptions::new(ENTRY_LAUNCHER, self.launcher_trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &self.launcher_item_ids;
            options.text_format = Some(entry_dropdown_text_format());
            options
        };
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        self.launcher_menu.overlay_view_styled(
            options,
            &DropdownUiContent::default(),
            &mut measure,
        )
    }

    fn mount_material_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        state: &AppState,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(rustui::core::Size::new(width, height));
        let desired_width = if matches!(self.dialog_kind, DialogKind::Scan { .. }) {
            560.0
        } else if matches!(self.dialog_kind, DialogKind::Add) {
            520.0
        } else {
            420.0
        };
        let Some(probe) = modal.geometry_at_width(
            viewport,
            DrawSize::new(desired_width, 0.0),
            f64::from(width),
        ) else {
            return host;
        };
        let content_width = Some((probe.body.width() - 48.0).max(0.0) as f32);
        let title_format = TextFormat {
            weight: 600.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let body_format = TextFormat {
            weight: 400.0,
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let delete_format = TextFormat {
            weight: 400.0,
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let (title_text, dialog_key, cancel_key, confirm_key, confirm_label, confirm_color) =
            match &self.dialog_kind {
                DialogKind::Add => (
                    "确认游戏信息",
                    EDIT_DIALOG,
                    EDIT_CANCEL,
                    EDIT_CONFIRM,
                    "添加".to_owned(),
                    ColorRole::Primary,
                ),
                DialogKind::Rename { .. } => (
                    "重命名游戏",
                    RENAME_DIALOG,
                    RENAME_CANCEL,
                    RENAME_CONFIRM,
                    "保存".to_owned(),
                    ColorRole::Primary,
                ),
                DialogKind::Delete { .. } => (
                    "从游戏库删除？",
                    DELETE_DIALOG,
                    DELETE_CANCEL,
                    DELETE_CONFIRM,
                    "删除".to_owned(),
                    ColorRole::Error,
                ),
                DialogKind::Scan { selected, .. } => {
                    let count = selected.iter().filter(|value| **value).count();
                    (
                        "发现尚未加入的游戏",
                        SCAN_DIALOG,
                        SCAN_CANCEL,
                        SCAN_CONFIRM,
                        format!("加入 {count} 个游戏"),
                        ColorRole::Primary,
                    )
                }
            };
        let title_height = measure_styled(
            font,
            theme,
            title_text,
            20.0,
            content_width,
            Some(title_format),
        )
        .height
        .max(28.0);
        let dialog_error = match &self.dialog_kind {
            DialogKind::Add => self.edit_error.as_deref(),
            _ => None,
        };
        let error_height = dialog_error
            .map(|error| {
                measure_styled(font, theme, error, 12.0, content_width, Some(body_format))
                    .height
                    .max(18.0)
            })
            .unwrap_or(0.0);
        let delete_message = match &self.dialog_kind {
            DialogKind::Delete { path } => state
                .games
                .iter()
                .find(|game| game.path == *path)
                .map(|game| {
                    format!(
                        "将移除“{}”的游戏库条目，不会删除游戏文件。",
                        game.display_title()
                    )
                })
                .unwrap_or_else(|| "将从游戏库移除此条目，不会删除游戏文件。".into()),
            _ => String::new(),
        };
        let delete_height = if matches!(self.dialog_kind, DialogKind::Delete { .. }) {
            measure_styled(
                font,
                theme,
                &delete_message,
                14.0,
                content_width,
                Some(delete_format),
            )
            .height
            .max(20.0)
        } else {
            0.0
        };
        let content_height = match &self.dialog_kind {
            DialogKind::Add => {
                let selected = self.edit_launcher.as_deref();
                let mut height = 56.0 + 16.0 + 96.0 + 16.0 + 20.0 + 4.0 + 48.0;
                if selected == Some("systemApplication") || selected == Some("customExecutable") {
                    height += 12.0 + 56.0;
                }
                if selected.is_some() && selected != Some("customExecutable") {
                    let note_height = measure_styled(
                        font,
                        theme,
                        ENTRY_LAUNCHER_NOTE,
                        12.0,
                        content_width,
                        Some(body_format),
                    )
                    .height
                    .max(18.0);
                    height += 8.0 + note_height;
                }
                if self.edit_error.is_some() {
                    height += 8.0 + error_height;
                }
                height
            }
            DialogKind::Rename { .. } => 56.0,
            DialogKind::Delete { .. } => delete_height,
            DialogKind::Scan { candidates, .. } => 48.0 + 8.0 + scan_list_height(candidates.len()),
        };
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from(content_height),
            actions_height: 48.0,
        };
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
        let confirm_width = action_width(&confirm_label, font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(cancel_key, "取消", ColorRole::Primary, cancel_width),
                width: cancel_width,
            },
            AppDialogAction {
                view: if matches!(self.dialog_kind, DialogKind::Add) {
                    AppExpressiveButton::new(&confirm_label, ButtonStyle::Filled)
                        .icon(MaterialIcon::Add)
                        .width(confirm_width)
                        .view(confirm_key)
                } else {
                    dialog_action(confirm_key, &confirm_label, confirm_color, confirm_width)
                },
                width: confirm_width,
            },
        ];
        let intrinsic = DrawSize::new(
            desired_width,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body_size = Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        let dialog = AppMaterialDialog {
            semantic_title: title_text.into(),
            ..AppMaterialDialog::default()
        };
        let title = View::new(
            format!("{dialog_key}.title"),
            Widget::Text {
                text: title_text.into(),
                size: 20.0,
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
        .with_text_format(title_format);
        let content = match &self.dialog_kind {
            DialogKind::Add => {
                let width = body_size.width;
                let mut nodes = Vec::new();
                nodes.push(
                    View::new(
                        EDIT_TITLE_INPUT,
                        Widget::Input {
                            label: "名称".into(),
                            value: self.edit_title.clone(),
                            hint: String::new(),
                            multiline: false,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(56.0),
                        ..Layout::default()
                    }),
                );
                nodes.push(fixed_gap(
                    format!("{EDIT_DIALOG}.gap-cover"),
                    width,
                    16.0,
                ));
                nodes.push(entry_cover_row(self, width, theme, font, body_format));
                nodes.push(fixed_gap(
                    format!("{EDIT_DIALOG}.gap-launcher"),
                    width,
                    16.0,
                ));
                let launcher_label = View::new(
                    format!("{EDIT_DIALOG}.launcher-label"),
                    Widget::Text {
                        text: "启动方式".into(),
                        size: 12.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(20.0),
                    ..Layout::default()
                });
                nodes.push(launcher_label);
                nodes.push(fixed_gap(
                    format!("{EDIT_DIALOG}.gap-dropdown"),
                    width,
                    4.0,
                ));
                let trigger = {
                    let mut options = DropdownUiOptions::new(
                        ENTRY_LAUNCHER,
                        Rect::new(0.0, 0.0, f64::from(width), 48.0),
                        self.viewport,
                    );
                    options.item_ids = &self.launcher_item_ids;
                    options.text_format = Some(entry_dropdown_text_format());
                    let mut measure = |label: &str, mut style: TextStyle| {
                        style.size = theme.text_dp(style.size);
                        let metrics = font.measure_styled_text(label, style);
                        DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
                    };
                    self.launcher_menu.trigger_view_styled(
                        options,
                        &DropdownUiContent::default(),
                        &mut measure,
                    )
                };
                nodes.push(trigger);
                let selected = self.edit_launcher.as_deref();
                if selected == Some("customExecutable") {
                    nodes.push(fixed_gap(
                        format!("{EDIT_DIALOG}.gap-executable"),
                        width,
                        12.0,
                    ));
                    nodes.push(
                        View::new(
                            EDIT_EXECUTABLE_INPUT,
                            Widget::Input {
                                label: "可执行文件路径".into(),
                                value: self.edit_executable.clone(),
                                hint: String::new(),
                                multiline: false,
                            },
                        )
                        .with_layout(Layout {
                            width: Some(width),
                            height: Some(56.0),
                            ..Layout::default()
                        }),
                    );
                }
                if selected == Some("systemApplication") {
                    nodes.push(fixed_gap(
                        format!("{EDIT_DIALOG}.gap-package"),
                        width,
                        12.0,
                    ));
                    nodes.push(
                        View::new(
                            EDIT_PACKAGE_INPUT,
                            Widget::Input {
                                label: "Android 包名".into(),
                                value: self.edit_package.clone(),
                                hint: "例如 com.example.emulator".into(),
                                multiline: false,
                            },
                        )
                        .with_layout(Layout {
                            width: Some(width),
                            height: Some(56.0),
                            ..Layout::default()
                        }),
                    );
                }
                if selected.is_some() && selected != Some("customExecutable") {
                    nodes.push(fixed_gap(
                        format!("{EDIT_DIALOG}.gap-note"),
                        width,
                        8.0,
                    ));
                    nodes.push(
                        View::new(
                            format!("{EDIT_DIALOG}.note"),
                            Widget::Text {
                                text: ENTRY_LAUNCHER_NOTE.into(),
                                size: 12.0,
                                color: ColorRole::OnSurfaceVariant,
                                heading: false,
                            },
                        )
                        .with_text_format(body_format)
                        .with_layout(Layout {
                            width: Some(width),
                            ..Layout::default()
                        }),
                    );
                }
                if let Some(error) = &self.edit_error {
                    nodes.push(fixed_gap(
                        format!("{EDIT_DIALOG}.gap-error"),
                        width,
                        8.0,
                    ));
                    nodes.push(
                        View::new(
                            format!("{EDIT_DIALOG}.error"),
                            Widget::Text {
                                text: error.clone(),
                                size: 12.0,
                                color: ColorRole::Error,
                                heading: false,
                            },
                        )
                        .with_text_format(body_format),
                    );
                }
                View::group(format!("{EDIT_DIALOG}.content"), nodes).with_layout(Layout {
                    width: Some(width),
                    gap: 0.0,
                    ..Layout::default()
                })
            }
            DialogKind::Rename { .. } => {
                let input = View::new(
                    RENAME_INPUT,
                    Widget::Input {
                        label: "名称".into(),
                        value: self.rename_value.clone(),
                        hint: String::new(),
                        multiline: false,
                    },
                )
                .with_layout(Layout {
                    width: Some(body_size.width),
                    height: Some(56.0),
                    ..Layout::default()
                });
                View::group(format!("{RENAME_DIALOG}.content"), [input]).with_layout(Layout {
                    width: Some(body_size.width),
                    ..Layout::default()
                })
            }
            DialogKind::Delete { .. } => {
                let message = View::new(
                    format!("{DELETE_DIALOG}.content"),
                    Widget::Text {
                        text: delete_message,
                        size: 14.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_text_format(delete_format)
                .with_layout(Layout {
                    width: Some(body_size.width),
                    height: Some(delete_height),
                    ..Layout::default()
                });
                View::group(format!("{DELETE_DIALOG}.body"), [message]).with_layout(Layout {
                    width: Some(body_size.width),
                    ..Layout::default()
                })
            }
            DialogKind::Scan {
                candidates,
                selected,
            } => {
                let total = candidates.len();
                let count = selected.iter().filter(|value| **value).count();
                let count_label = View::new(
                    format!("{SCAN_DIALOG}.count"),
                    Widget::Text {
                        text: format!("已选择 {count} / {total}"),
                        size: 14.0,
                        color: ColorRole::OnSurface,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                });
                let header = View::group(
                    format!("{SCAN_DIALOG}.header"),
                    [
                        count_label,
                        AppExpressiveButton::new("全选", ButtonStyle::Text)
                            .disabled(count == total)
                            .view(SCAN_SELECT_ALL),
                        AppExpressiveButton::new("清空", ButtonStyle::Text)
                            .disabled(count == 0)
                            .view(SCAN_CLEAR),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(body_size.width),
                    height: Some(48.0),
                    gap: 4.0,
                    ..Layout::default()
                });
                let tiles: Vec<View> = candidates
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        let mut tile = AppSettingsTile::new(candidate.title.clone())
                            .subtitle(candidate.path.to_string_lossy().into_owned())
                            .checkbox(
                                &format!("scan-candidate-{index}"),
                                selected.get(index).copied().unwrap_or(false),
                            );
                        tile.layout.width = Some(body_size.width);
                        tile
                    })
                    .collect();
                let list = View::new("scan-candidates-scroll", Widget::Scroll)
                    .with_layout(Layout {
                        width: Some(body_size.width),
                        height: Some(scan_list_height(total)),
                        gap: 0.0,
                        ..Layout::default()
                    })
                    .with_children(tiles);
                View::group(format!("{SCAN_DIALOG}.content"), [header, list]).with_layout(Layout {
                    width: Some(body_size.width),
                    gap: 8.0,
                    ..Layout::default()
                })
            }
        };
        let child = dialog.view(
            dialog_key, body_size, metrics, None, title, content, actions,
        );
        modal.mount_at_width(
            dialog_key,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }
}

fn platform_menu_platform() -> AppMenuPlatform {
    if cfg!(target_os = "android") {
        AppMenuPlatform::Android
    } else if cfg!(target_os = "ios") {
        AppMenuPlatform::Ios
    } else if cfg!(target_os = "windows") {
        AppMenuPlatform::Windows
    } else if cfg!(target_os = "macos") {
        AppMenuPlatform::Macos
    } else if cfg!(target_os = "linux") {
        AppMenuPlatform::Linux
    } else {
        AppMenuPlatform::Other
    }
}

fn entry_launcher_items(android: bool) -> (Vec<AppDropdownItem<String>>, Vec<String>) {
    crate::platform_launcher::launcher_choices(android)
        .iter()
        .map(|choice| {
            let value = choice.id.unwrap_or("builtin").to_owned();
            (AppDropdownItem::new(value.clone(), choice.label), value)
        })
        .unzip()
}

fn entry_dropdown_text_format() -> TextFormat {
    TextFormat {
        font_size: Some(14.0),
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn default_entry_title(path: &str) -> String {
    let path_buf = Path::new(path);
    if path_buf.is_dir()
        && let Some(scanned) = crate::game_scanner::inspect_game_directory(path_buf)
        && !scanned.title.trim().is_empty()
    {
        return scanned.title;
    }
    path_buf
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("未命名游戏")
        .to_owned()
}

fn is_executable_path(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("exe" | "appimage" | "bin")
    )
}

fn fixed_gap(key: String, width: f32, height: f32) -> View {
    View::group(key, []).with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
}

fn entry_cover_row(
    ui: &HomeUi,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    body_format: TextFormat,
) -> View {
    let preview = ui.entry_cover_source.as_deref().and_then(|path| {
        ui.covers.request_local(path);
        ui.covers.preview_local(path, 72.0, 96.0, ui.scale_factor)
    });
    let preview_view = if let Some(preview) = preview {
        View::new(
            format!("{EDIT_DIALOG}.cover-preview"),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: Arc::clone(&preview.rgba),
            },
        )
        .with_layout(Layout {
            width: Some(72.0),
            height: Some(96.0),
            ..Layout::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: 10.0,
            top_right: 10.0,
            bottom_right: 10.0,
            bottom_left: 10.0,
        })
    } else {
        View::group(
            format!("{EDIT_DIALOG}.cover-placeholder"),
            [
                View::new(
                    format!("{EDIT_DIALOG}.cover-surface"),
                    Widget::Surface {
                        color: ColorRole::SurfaceContainerHighest,
                        radius: 10.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(72.0),
                    height: Some(96.0),
                    ..Layout::default()
                }),
                View::new(
                    format!("{EDIT_DIALOG}.cover-icon"),
                    Widget::Icon {
                        icon: MaterialIcon::ImageOutlined,
                        size: 24.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_layout(Layout {
                    width: Some(24.0),
                    height: Some(24.0),
                    absolute: Some(AbsolutePosition {
                        left: 24.0,
                        top: 36.0,
                    }),
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            width: Some(72.0),
            height: Some(96.0),
            ..Layout::default()
        })
    };
    let picking = ui.picker.is_some();
    let button = AppExpressiveButton::new(
        if picking { "正在选择" } else { "选择封面" },
        ButtonStyle::Text,
    )
    .icon(MaterialIcon::ImageSearchOutlined)
    .disabled(picking)
    .view(EDIT_PICK_COVER);
    let cover_note = View::new(
        format!("{EDIT_DIALOG}.cover-note"),
        Widget::Text {
            text: "未选择时会自动读取目录封面；Windows EXE 会尝试提取程序图标。".into(),
            size: 12.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
    .with_text_format(body_format);
    let _ = (theme, font);
    let actions = View::group(format!("{EDIT_DIALOG}.cover-actions"), [button, cover_note])
        .with_layout(Layout {
            grow: 1.0,
            gap: 4.0,
            ..Layout::default()
        });
    View::group(format!("{EDIT_DIALOG}.cover-row"), [preview_view, actions]).with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(96.0),
        gap: 16.0,
        ..Layout::default()
    })
}

fn pager_icons() -> AppPageIconSlots {
    let icon = |name: &str, icon| {
        View::new(
            name,
            Widget::Icon {
                icon,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
    };
    AppPageIconSlots {
        first: icon("home.page.first-icon", MaterialIcon::FirstPageRounded),
        previous: icon("home.page.previous-icon", MaterialIcon::ChevronLeftRounded),
        next: icon("home.page.next-icon", MaterialIcon::ChevronRightRounded),
        last: icon("home.page.last-icon", MaterialIcon::LastPageRounded),
    }
}

fn top_action_bar(state: &AppState, width: f32, height: f32, packaging: bool) -> View {
    let selected = state.selected_game();
    let status_text = if let Some(notice) = state.launch_notice.as_deref() {
        notice.to_owned()
    } else if let Some(game) = selected {
        format!(
            "{} 个游戏 · {} · {}",
            state.games.len(),
            game.engine_label(),
            game.display_title()
        )
    } else {
        format!("{} 个游戏 · 等待添加游戏", state.games.len())
    };
    let status = View::new(
        "home.library-status",
        Widget::Text {
            text: status_text,
            size: AppDesktopDensity::BODY.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        overflow: TextOverflow::Ellipsis,
        line_height: Some(AppDesktopDensity::BODY.1 / AppDesktopDensity::BODY.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    });
    let actions = || {
        View::group(
            "home.top-actions",
            [
                icon_action(
                    "top-launch-game",
                    "启动已选游戏",
                    MaterialIcon::PlayArrowOutlined,
                    Some(MaterialIcon::PlayCircle),
                    selected.is_none(),
                    selected.is_some(),
                ),
                icon_action(
                    "top-add-game",
                    "添加游戏",
                    MaterialIcon::AddCircleOutline,
                    None,
                    false,
                    false,
                ),
                icon_action(
                    "top-package-game",
                    "打包游戏",
                    MaterialIcon::Inventory2Outlined,
                    Some(MaterialIcon::Inventory2),
                    packaging,
                    false,
                ),
                icon_action(
                    "top-ai-workbench",
                    "AI 工作台",
                    MaterialIcon::AutoAwesomeOutlined,
                    None,
                    false,
                    false,
                ),
                icon_action(
                    "top-settings",
                    "设置",
                    MaterialIcon::Tune,
                    None,
                    false,
                    false,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        })
    };
    let scan = || {
        icon_action(
            "scan-local-games",
            "自动识别本地游戏",
            MaterialIcon::Search,
            Some(MaterialIcon::ManageSearch),
            false,
            false,
        )
    };
    let content = if width >= 840.0 {
        View::group(
            "home.top-row",
            [
                status,
                spacer("home.status-gap", SPACING_XS),
                actions(),
                scan(),
            ],
        )
        .with_layout(Layout {
            height: Some(48.0),
            direction: Direction::Row,
            gap: 0.0,
            grow: 1.0,
            ..Layout::default()
        })
    } else {
        let row = View::group(
            "home.top-row",
            [status, spacer("home.status-gap", SPACING_XS), scan()],
        )
        .with_layout(Layout {
            height: Some(48.0),
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        });
        View::group(
            "home.top-compact",
            [row, vertical_spacer("home.top-action-gap", 4.0), actions()],
        )
        .with_layout(Layout {
            height: Some(100.0),
            direction: Direction::Column,
            gap: 0.0,
            grow: 1.0,
            stretch_children: true,
            ..Layout::default()
        })
    };
    let inset = View::group(
        "home.top-bar-inset",
        [
            spacer("home.top-left-inset", 16.0),
            content,
            spacer("home.top-right-inset", 12.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    });
    View::new(
        "home.top-bar",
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
    .with_children([inset])
}

fn empty_library(width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let content_width = (width - 2.0 * SPACING_LG).clamp(1.0, 560.0);
    let actions = View::group(
        "home-empty-actions",
        [
            MaterialButton::new("home-empty-add", "添加游戏", ButtonStyle::Filled)
                .icon(MaterialIcon::Add)
                .view(),
            MaterialButton::new("home-empty-scan", "自动识别", ButtonStyle::Outlined)
                .icon(MaterialIcon::ManageSearchOutlined)
                .view(),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Wrap,
        gap: SPACING_XS,
        ..Layout::default()
    });
    let (heading_size, heading_line) = AppDesktopDensity::HEADING;
    let icon = View::new(
        "home-empty.icon",
        Widget::Icon {
            icon: MaterialIcon::VideoLibraryOutlined,
            size: 56.0,
            color: ColorRole::Primary,
        },
    )
    .with_layout(Layout {
        width: Some(56.0),
        height: Some(56.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let title = View::new(
        "home-empty.title",
        Widget::Text {
            text: "未发现游戏".into(),
            size: heading_size,
            color: ColorRole::OnSurface,
            heading: true,
        },
    )
    .with_text_format(TextFormat {
        weight: 600.0,
        line_height: Some(heading_line / heading_size),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    });
    let message = centered_wrapped_body(
        "home-empty.message",
        "可把游戏放入 Download、Games、KRKR、Kirikiroid、YukiHub、JoiPlay、ONS 或 RPGMaker 等目录，或手动添加。",
        content_width,
        theme,
        font,
    );
    let content = View::group(
        "home-empty",
        [
            centered_row("home-empty.icon-row", icon, content_width),
            vertical_spacer("home-empty.icon-gap", SPACING_MD),
            centered_row("home-empty.title-row", title, content_width),
            vertical_spacer("home-empty.title-gap", SPACING_XS),
            message,
            vertical_spacer("home-empty.message-gap", SPACING_LG),
            centered_row("home-empty.actions-row", actions, content_width),
        ],
    )
    .with_layout(Layout {
        width: Some(content_width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    let scroll_content = View::group(
        "home-empty.scroll-content",
        [
            flex_spacer("home-empty.top-flex"),
            centered_row("home-empty.center-row", content, width),
            flex_spacer("home-empty.bottom-flex"),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        min_height: height,
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    View::new("home-empty-scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([scroll_content])
}

fn centered_wrapped_body(
    key: &str,
    text: &str,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let (size, line_height) = AppDesktopDensity::BODY;
    let format = TextFormat {
        weight: 400.0,
        line_height: Some(line_height / size),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    };
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for character in paragraph.chars() {
            let mut candidate = current.clone();
            candidate.push(character);
            let measured = measure_styled(font, theme, &candidate, size, None, Some(format));
            if !current.is_empty() && f32::from(measured.width) > width {
                lines.push(current);
                current = character.to_string();
            } else {
                current = candidate;
            }
        }
        lines.push(current);
    }
    let mut rows = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        let measured = measure_styled(font, theme, &line, size, None, Some(format));
        let view = View::new(
            format!("{key}.line-{index}"),
            Widget::Text {
                text: line,
                size,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(format)
        .with_layout(Layout {
            width: Some(f32::from(measured.width).clamp(1.0, width)),
            height: Some(f32::from(measured.height).max(line_height)),
            ..Layout::default()
        });
        rows.push(centered_row(format!("{key}.row-{index}"), view, width));
    }
    View::group(key.to_owned(), rows).with_layout(Layout {
        width: Some(width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    })
}

struct TileMeasurements {
    title: String,
    title_height: f32,
    subtitle: String,
    subtitle_height: f32,
    cover_width: f32,
    cover_height: f32,
}

fn measure_tile(
    game: &GameEntry,
    item_width: f32,
    extent: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> TileMeasurements {
    let inner_width = (item_width - 24.0).max(1.0);
    let title_size = AppDesktopDensity::BODY.0;
    let title_format = TextFormat {
        weight: 700.0,
        line_height: Some(1.2),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    };
    let display_title = game.display_title();
    let (title, title_height) = fit_two_line_title(
        font,
        theme,
        &display_title,
        title_size,
        inner_width,
        title_format,
    );
    let subtitle = game.subtitle();
    let (subtitle_size, subtitle_line) = AppDesktopDensity::SUPPORTING;
    let subtitle_format = TextFormat {
        weight: 400.0,
        line_height: Some(subtitle_line / subtitle_size),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    };
    let subtitle_height = measure_styled(
        font,
        theme,
        &subtitle,
        subtitle_size,
        Some(inner_width),
        Some(subtitle_format),
    )
    .height
    .max(1.0);
    let cover_width = inner_width;
    let cover_height = (extent - 24.0 - 8.0 - title_height - 4.0 - subtitle_height).max(1.0);
    TileMeasurements {
        title,
        title_height,
        subtitle,
        subtitle_height,
        cover_width,
        cover_height,
    }
}

fn fit_two_line_title(
    font: &mut CpuRenderer,
    theme: &Theme,
    text: &str,
    size: f32,
    width: f32,
    format: TextFormat,
) -> (String, f32) {
    let single_format = TextFormat {
        overflow: TextOverflow::Ellipsis,
        ..format
    };
    let single_height = measure_styled(font, theme, "国", size, None, Some(single_format))
        .height
        .max(1.0);
    let two_line_limit = single_height * 2.0 + 0.05;
    let fitted = measure_styled(font, theme, text, size, Some(width), Some(format));
    if fitted.height <= two_line_limit {
        return (text.to_owned(), fitted.height.max(single_height));
    }
    for (index, _) in text.char_indices().rev() {
        let candidate = format!("{}…", &text[..index]);
        let measured = measure_styled(font, theme, &candidate, size, Some(width), Some(format));
        if measured.height <= two_line_limit {
            return (candidate, measured.height.max(single_height));
        }
    }
    ("…".into(), single_height)
}

fn game_tile(
    game: &GameEntry,
    selected: bool,
    preview: Option<&CoverPreview>,
    measured: &TileMeasurements,
    theme: &Theme,
) -> View {
    let background = if selected {
        ColorRole::SecondaryContainer
    } else {
        ColorRole::SurfaceContainerLow
    };
    let foreground = if selected {
        ColorRole::OnSecondaryContainer
    } else {
        ColorRole::OnSurface
    };
    let subtitle_color = if selected {
        ColorRole::OnSecondaryContainer
    } else {
        ColorRole::OnSurfaceVariant
    };
    let cover_key = format!("game-tile-{}.cover", game.path);
    let accent = game.engine_visual().accent;
    let high = theme.color(ColorRole::SurfaceContainerHighest).to_rgba8();
    let low = theme.color(ColorRole::SurfaceContainerLow).to_rgba8();
    let cover = if let Some(preview) = preview {
        View::new(
            cover_key.clone(),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: Arc::clone(&preview.rgba),
            },
        )
        .with_layout(Layout {
            width: Some(measured.cover_width),
            height: Some(measured.cover_height),
            ..Layout::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: 6.0,
            top_right: 6.0,
            bottom_right: 6.0,
            bottom_left: 6.0,
        })
        .with_semantic_value(game.display_title())
    } else {
        let gradient = fallback_gradient(
            accent,
            [high[0], high[1], high[2]],
            [low[0], low[1], low[2]],
        );
        let icon_left = (measured.cover_width - 42.0).max(0.0) / 2.0;
        let icon_top = (measured.cover_height - 42.0).max(0.0) / 2.0;
        View::group(
            cover_key.clone(),
            [
                View::new(
                    format!("{cover_key}.background"),
                    Widget::RasterImage {
                        width: 32,
                        height: 32,
                        rgba: gradient,
                    },
                )
                .with_layout(Layout {
                    width: Some(measured.cover_width),
                    height: Some(measured.cover_height),
                    ..Layout::default()
                }),
                View::new(
                    format!("{cover_key}.icon"),
                    Widget::Icon {
                        icon: game.engine_visual().icon,
                        size: 42.0,
                        color: ColorRole::OnSurface,
                    },
                )
                .with_layout(Layout {
                    width: Some(42.0),
                    height: Some(42.0),
                    absolute: Some(AbsolutePosition {
                        left: icon_left,
                        top: icon_top,
                    }),
                    ..Layout::default()
                })
                .with_semantics_excluded(),
            ],
        )
        .with_layout(Layout {
            width: Some(measured.cover_width),
            height: Some(measured.cover_height),
            ..Layout::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: 6.0,
            top_right: 6.0,
            bottom_right: 6.0,
            bottom_left: 6.0,
        })
    };
    let card = View::new(
        format!("game-tile-{}.surface", game.path),
        Widget::Surface {
            color: background,
            radius: 20.0,
        },
    )
    .with_surface_border(
        if selected {
            ColorRole::Primary
        } else {
            ColorRole::OutlineVariant
        },
        2.0,
        1.0,
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 0.0,
        grow: 1.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children([
        cover,
        View::group(format!("game-tile-{}.gap-cover", game.path), []).with_layout(Layout {
            height: Some(8.0),
            ..Layout::default()
        }),
        View::new(
            format!("game-tile-{}.title", game.path),
            Widget::Text {
                text: measured.title.clone(),
                size: AppDesktopDensity::BODY.0,
                color: foreground,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 700.0,
            line_height: Some(1.2),
            platform_even_leading: true,
            overflow: TextOverflow::Wrap,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            height: Some(measured.title_height),
            ..Layout::default()
        }),
        View::group(format!("game-tile-{}.gap-title", game.path), []).with_layout(Layout {
            height: Some(4.0),
            ..Layout::default()
        }),
        View::new(
            format!("game-tile-{}.subtitle", game.path),
            Widget::Text {
                text: measured.subtitle.clone(),
                size: AppDesktopDensity::SUPPORTING.0,
                color: subtitle_color,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 400.0,
            line_height: Some(AppDesktopDensity::SUPPORTING.1 / AppDesktopDensity::SUPPORTING.0),
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            height: Some(measured.subtitle_height),
            ..Layout::default()
        }),
    ]);
    View::new(
        format!("game-tile-{}", game.path),
        Widget::HitTarget {
            label: game.display_title(),
        },
    )
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
    .with_semantic_selected(selected)
    .with_children([card])
}

fn fallback_gradient(accent: [u8; 3], high: [u8; 3], low: [u8; 3]) -> Arc<[u8]> {
    type GradientKey = ([u8; 3], [u8; 3], [u8; 3]);
    static CACHE: OnceLock<Mutex<HashMap<GradientKey, Arc<[u8]>>>> = OnceLock::new();
    let key = (accent, high, low);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(existing) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .cloned()
    {
        return existing;
    }
    const SIZE: usize = 32;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let t = (x + y) as f32 / ((SIZE - 1) * 2) as f32;
            let (color, alpha) = if t <= 0.5 {
                let amount = t / 0.5;
                (
                    blend_rgb(accent, high, amount),
                    0.78 + (1.0 - 0.78) * amount,
                )
            } else {
                let amount = (t - 0.5) / 0.5;
                (blend_rgb(high, low, amount), 1.0)
            };
            rgba.extend_from_slice(&[color[0], color[1], color[2], (alpha * 255.0).round() as u8]);
        }
    }
    let rgba: Arc<[u8]> = Arc::from(rgba);
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(key, Arc::clone(&rgba));
    rgba
}

fn blend_rgb(from: [u8; 3], to: [u8; 3], amount: f32) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|index| {
        (f32::from(from[index]) + (f32::from(to[index]) - f32::from(from[index])) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

fn spawn_picker_work(work: FilePickerWork, sender: Sender<FilePickerReply>) -> std::io::Result<()> {
    thread::Builder::new()
        .name("must-you-cover-picker".into())
        .spawn(move || {
            let mut platform = IoAppFileBrowserPlatform;
            let reply = work.execute(&mut platform);
            let _ = sender.send(reply);
        })
        .map(|_| ())
}

fn platform_key_input(key: &Key) -> Option<KeyInput> {
    match key {
        Key::Named(name) => match name.as_str() {
            "Tab" => Some(KeyInput::Tab),
            "Enter" => Some(KeyInput::Enter),
            " " | "Space" => Some(KeyInput::Space),
            "Escape" => Some(KeyInput::Escape),
            "ArrowLeft" => Some(KeyInput::Left),
            "ArrowRight" => Some(KeyInput::Right),
            "ArrowUp" => Some(KeyInput::Up),
            "ArrowDown" => Some(KeyInput::Down),
            "Home" => Some(KeyInput::Home),
            "End" => Some(KeyInput::End),
            "Backspace" => Some(KeyInput::Backspace),
            "Delete" => Some(KeyInput::Delete),
            _ => None,
        },
        Key::Character(value) => match value.to_ascii_lowercase().as_str() {
            "a" => Some(KeyInput::A),
            "c" => Some(KeyInput::C),
            "v" => Some(KeyInput::V),
            "x" => Some(KeyInput::X),
            _ => None,
        },
        Key::Dead(_) | Key::Unidentified => None,
    }
}

fn icon_action(
    key: &str,
    tooltip: &str,
    icon: MaterialIcon,
    selected_icon: Option<MaterialIcon>,
    disabled: bool,
    selected: bool,
) -> View {
    let color = if disabled {
        ColorRole::OnSurface
    } else if selected {
        ColorRole::Primary
    } else {
        ColorRole::OnSurfaceVariant
    };
    let mut target = View::new(
        key,
        Widget::HitTarget {
            label: tooltip.to_string(),
        },
    )
    .with_layout(Layout {
        width: Some(48.0),
        height: Some(48.0),
        padding: 12.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        if selected {
            ColorRole::Primary
        } else {
            ColorRole::OnSurface
        },
        24.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon: if selected {
                selected_icon.unwrap_or(icon)
            } else {
                icon
            },
            size: 24.0,
            color,
        },
    )
    .with_semantics_excluded()]);
    if selected {
        target = target.with_semantic_selected(true);
    }
    target
}

fn dialog_action(key: &str, caption: &str, color: ColorRole, width: f32) -> View {
    let style = if color == ColorRole::Error {
        ButtonStyle::Filled
    } else {
        ButtonStyle::Text
    };
    AppExpressiveButton::new(caption, style)
        .width(width)
        .view(key)
}

fn scan_list_height(candidate_count: usize) -> f32 {
    (candidate_count as f32 * 68.0).clamp(68.0, 300.0)
}

fn scan_candidate_index(key: &str) -> Option<usize> {
    let rest = key.strip_prefix("scan-candidate-")?;
    let rest = rest.strip_suffix(".checkbox").unwrap_or(rest);
    rest.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppSettings, AppState};
    use rustui::{
        core::{Size, UiTree},
        material::{ThemeConfig, measure_styled},
    };
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_ROOT: AtomicU64 = AtomicU64::new(1);

    fn test_root(label: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "must-you-home-{label}-{}-{nonce}-{}",
            std::process::id(),
            NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn state_with_games(count: usize) -> AppState {
        let root = test_root("state");
        let mut state = AppState {
            section: crate::state::Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: Vec::new(),
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings::default(),
            resource_settings: crate::resource_settings::ResourceSettingsController::new(
                root.clone(),
            ),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        };
        for index in 0..count {
            state.games.push(GameEntry {
                title: format!("Game {index:02}"),
                path: format!("D:\\Games\\Game{index:02}.exe"),
                ..GameEntry::default()
            });
        }
        state
    }

    fn contains_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| contains_key(child, key))
    }

    fn contains_text(view: &View, value: &str) -> bool {
        matches!(&view.widget, Widget::Text { text, .. } if text == value)
            || view
                .children
                .iter()
                .any(|child| contains_text(child, value))
    }

    fn find_view<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find_view(child, key))
    }

    fn layout(view: View, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) {
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("home view keys are unique");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("home view lays out");
    }

    #[test]
    fn empty_library_uses_shared_empty_state_and_top_bar() {
        let state = state_with_games(0);
        let mut ui = HomeUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 1000.0, 700.0, &theme, &mut font);
        for key in [
            "home.top-bar",
            "home.library-status",
            "top-launch-game",
            "top-add-game",
            "scan-local-games",
            "home-empty",
            "home-empty-add",
        ] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(contains_text(&view, "未发现游戏"));
        assert!(contains_text(&view, "0 个游戏 · 等待添加游戏"));
        layout(view, 1000.0, 700.0, &theme, &mut font);
    }

    #[test]
    fn library_uses_paged_project_grid_and_selection_state() {
        let state = state_with_games(21);
        let mut ui = HomeUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 1280.0, 820.0, &theme, &mut font);
        for key in [
            "home.games",
            "home.games:pagination",
            "home.games:page-label",
            "game-tile-D:\\Games\\Game00.exe",
        ] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(!contains_key(&view, "game-tile-D:\\Games\\Game20.exe"));
        assert!(contains_text(&view, "第 1 页 / 共 2 页"));
        assert!(contains_text(&view, "21 个游戏 · 本机游戏 · Game 00"));
        layout(view, 1280.0, 820.0, &theme, &mut font);

        let outcome = ui.handle_command(
            &Command::Click {
                key: "home.games:page:next".into(),
            },
            &mut state_with_games(21),
            false,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        let page_two = ui.view(&state_with_games(21), 1280.0, 820.0, &theme, &mut font);
        assert!(contains_key(&page_two, "game-tile-D:\\Games\\Game20.exe"));
    }

    fn use_android_launcher_choices(ui: &mut HomeUi) {
        let (items, ids) = entry_launcher_items(true);
        ui.menu_platform = AppMenuPlatform::Android;
        ui.launcher_item_ids = ids;
        ui.launcher_menu.items = items;
    }

    #[test]
    fn entry_editor_adds_game_with_platform_launcher_through_shared_dropdown() {
        let root = test_root("entry-add");
        std::fs::create_dir_all(&root).unwrap();
        let rom = root.join("PSP Example.iso");
        std::fs::write(&rom, b"rom").unwrap();
        let path = rom.to_string_lossy().into_owned();
        let mut state = state_with_games(0);
        let mut ui = HomeUi::new();
        use_android_launcher_choices(&mut ui);
        ui.open_entry_editor(
            &path,
            GameEngineType::Windows,
            &state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(ui.dialog_kind, DialogKind::Add));
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let host = View::group("host", []).with_layout(Layout {
            width: Some(1120.0),
            height: Some(760.0),
            ..Layout::default()
        });
        let mounted = ui.mount_dialog(host, 1120.0, 760.0, &theme, &mut font, &state);
        assert!(contains_key(&mounted, "game-entry-dialog/dialog"));
        assert!(contains_key(&mounted, EDIT_CONFIRM));
        assert!(contains_key(&mounted, EDIT_PICK_COVER));
        assert!(contains_key(&mounted, "game-entry-launcher/trigger"));
        assert!(contains_text(&mounted, "确认游戏信息"));
        assert!(contains_text(&mounted, "启动方式"));
        layout(mounted, 1120.0, 760.0, &theme, &mut font);

        ui.handle_command(
            &Command::ChangeText {
                key: EDIT_TITLE_INPUT.into(),
                value: "   ".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        let outcome = ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert!(ui.has_dialog());
        assert_eq!(ui.edit_error.as_deref(), Some("请输入游戏名称"));
        assert_eq!(state.games.len(), 0);

        let outcome = ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/trigger".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert!(ui.launcher_menu.is_open());
        let outcome = ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/item/id/ppsspp".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert_eq!(ui.edit_launcher.as_deref(), Some("ppsspp"));
        assert_eq!(ui.launcher_menu.value.as_deref(), Some("ppsspp"));
        assert_eq!(ui.edit_error, None);

        ui.handle_command(
            &Command::ChangeText {
                key: EDIT_TITLE_INPUT.into(),
                value: "  PSP Game  ".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(!ui.has_dialog());
        assert_eq!(state.games.len(), 1);
        let game = &state.games[0];
        assert_eq!(game.title, "PSP Game");
        assert_eq!(game.path, path);
        let target = game.external_launch_target().unwrap();
        assert_eq!(target.kind, "platformApplication");
        assert_eq!(target.normalized_launcher_id(), Some("ppsspp"));
        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&state.library_path).unwrap()).unwrap();
        assert_eq!(
            stored["games"][0]["platformLaunchTarget"]["launcherId"],
            "ppsspp"
        );
        assert_eq!(ui.take_added_game_path().as_deref(), Some(path.as_str()));
    }

    #[test]
    fn entry_editor_updates_existing_game_and_can_clear_launcher() {
        let root = test_root("entry-update");
        std::fs::create_dir_all(&root).unwrap();
        let rom = root.join("Existing.iso");
        std::fs::write(&rom, b"rom").unwrap();
        let path = rom.to_string_lossy().into_owned();
        let mut state = state_with_games(0);
        state.games.push(GameEntry {
            title: "Old".into(),
            path: path.clone(),
            ..GameEntry::default()
        });
        let mut ui = HomeUi::new();
        use_android_launcher_choices(&mut ui);
        ui.open_entry_editor(
            &path,
            GameEngineType::Windows,
            &state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.edit_title, "Old");
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/trigger".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/item/id/systemApplication".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.edit_launcher.as_deref(), Some("systemApplication"));
        ui.handle_command(
            &Command::ChangeText {
                key: EDIT_PACKAGE_INPUT.into(),
                value: " com.example.emulator ".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::ChangeText {
                key: EDIT_TITLE_INPUT.into(),
                value: "New Name".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].title, "New Name");
        let target = state.games[0].external_launch_target().unwrap();
        assert_eq!(
            target.normalized_launcher_id(),
            Some("systemApplication")
        );
        assert_eq!(
            target.normalized_package_id(),
            Some("com.example.emulator")
        );
        assert_eq!(ui.take_added_game_path(), None);

        ui.open_entry_editor(
            &path,
            GameEngineType::Windows,
            &state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.edit_package, "com.example.emulator");
        assert_eq!(ui.edit_launcher.as_deref(), Some("systemApplication"));
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/trigger".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/item/id/builtin".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].title, "New Name");
        assert!(state.games[0].platform_launch_target.is_none());
    }

    #[test]
    fn entry_editor_validates_and_saves_desktop_custom_executable() {
        let root = test_root("entry-desktop");
        std::fs::create_dir_all(&root).unwrap();
        let rom = root.join("Desktop.iso");
        let exe = root.join("Runner.exe");
        std::fs::write(&rom, b"rom").unwrap();
        std::fs::write(&exe, b"exe").unwrap();
        let path = rom.to_string_lossy().into_owned();
        let executable = exe.to_string_lossy().into_owned();
        let mut state = state_with_games(0);
        let mut ui = HomeUi::new();
        ui.open_entry_editor(
            &path,
            GameEngineType::Windows,
            &state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/trigger".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: "game-entry-launcher/item/id/customExecutable".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.edit_launcher.as_deref(), Some("customExecutable"));
        let outcome = ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert_eq!(ui.edit_error.as_deref(), Some("请选择外置可执行文件"));
        assert_eq!(state.games.len(), 0);
        ui.handle_command(
            &Command::ChangeText {
                key: EDIT_EXECUTABLE_INPUT.into(),
                value: executable.clone(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: EDIT_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(state.games.len(), 1);
        let target = state.games[0].external_launch_target().unwrap();
        assert_eq!(target.kind, "windowsExecutable");
        assert_eq!(target.executable_path.as_deref(), Some(executable.as_str()));
    }

    #[test]
    fn scan_dialog_filters_existing_games_and_imports_only_checked_candidates() {
        let mut state = state_with_games(0);
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let scanned = vec![
            ScannedGame {
                path: std::path::PathBuf::from("D:\\Games\\Alpha"),
                title: "Alpha".into(),
                engine_id: "windows".into(),
                engine_label: "Wine".into(),
                launch_target: Some("Alpha.exe".into()),
                developer: "Auto scan".into(),
            },
            ScannedGame {
                path: std::path::PathBuf::from("D:\\Games\\Beta"),
                title: "Beta".into(),
                engine_id: "windows".into(),
                engine_label: "Wine".into(),
                launch_target: Some("Beta.exe".into()),
                developer: "Auto scan".into(),
            },
        ];
        let mut ui = HomeUi::new();
        assert!(ui.open_scan_dialog(scanned, &state, true, AppMaterialDialogMotion::Spatial,));
        let mounted = ui.mount_overlays(
            View::group("host", []),
            1280.0,
            820.0,
            &theme,
            &mut font,
            &state,
        );
        assert!(contains_text(&mounted, "已选择 2 / 2"));
        assert!(contains_key(&mounted, SCAN_CONFIRM));
        assert!(contains_key(&mounted, "scan-candidate-0.checkbox"));
        assert!(contains_key(&mounted, SCAN_SELECT_ALL));
        layout(mounted, 1280.0, 820.0, &theme, &mut font);

        let changed = ui.handle_command(
            &Command::ChangeBool {
                key: "scan-candidate-0.checkbox".into(),
                value: false,
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(changed, HomeOutcome::Changed));
        let mounted = ui.mount_overlays(
            View::group("host", []),
            1280.0,
            820.0,
            &theme,
            &mut font,
            &state,
        );
        assert!(contains_text(&mounted, "已选择 1 / 2"));
        assert!(contains_key(&mounted, SCAN_CONFIRM));

        let _ = ui.handle_command(
            &Command::Click {
                key: SCAN_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(!ui.has_dialog());
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].title, "Beta");
        assert_eq!(state.games[0].launch_target.as_deref(), Some("Beta.exe"));
    }

    #[test]
    fn game_cards_match_source_border_spacing_duration_and_fallback_cover() {
        let mut state = state_with_games(2);
        let first_path = state.games[0].path.clone();
        let second_path = state.games[1].path.clone();
        state.games[0].title =
            "这是一个很长的游戏标题用于检查两行省略和卡片封面剩余高度是否保持稳定".into();
        state.games[0].engine = Some("ONS".into());
        state.games[0].play_duration_seconds = Some(7500);
        state.selected_game_path = Some(first_path.clone());
        let mut ui = HomeUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);

        let selected = find_view(&view, &format!("game-tile-{first_path}.surface"))
            .expect("selected card surface");
        assert_eq!(selected.surface_border.expect("selected border").width, 2.0);
        assert_eq!(
            selected.surface_border.expect("selected border").color,
            ColorRole::Primary
        );
        assert_eq!(selected.layout.padding, 12.0);
        assert!(matches!(
            selected.widget,
            Widget::Surface { radius: 20.0, .. }
        ));
        let unselected = find_view(&view, &format!("game-tile-{second_path}.surface"))
            .expect("unselected card surface");
        let border = unselected.surface_border.expect("unselected border");
        assert_eq!(border.width, 2.0);
        assert_eq!(border.color, ColorRole::OutlineVariant);

        let title =
            find_view(&view, &format!("game-tile-{first_path}.title")).expect("two-line title");
        assert!(title.layout.height.is_some_and(|height| height > 18.0));
        assert!(matches!(
            &title.widget,
            Widget::Text { text, .. } if text.ends_with('…')
        ));
        assert!(contains_text(&view, "ONS · 2h 5m"));

        let fallback = find_view(&view, &format!("game-tile-{first_path}.cover.background"))
            .expect("gradient fallback");
        assert!(matches!(
            &fallback.widget,
            Widget::RasterImage {
                width: 32,
                height: 32,
                rgba,
            } if rgba.len() == 32 * 32 * 4
        ));
        let icon =
            find_view(&view, &format!("game-tile-{first_path}.cover.icon")).expect("engine icon");
        assert!(matches!(
            icon.widget,
            Widget::Icon {
                size: 42.0,
                color: ColorRole::OnSurface,
                ..
            }
        ));
        layout(view, 900.0, 760.0, &theme, &mut font);
    }

    #[test]
    fn right_click_menu_renames_a_game_through_the_shared_dialog() {
        let mut state = state_with_games(1);
        let path = state.games[0].path.clone();
        let mut ui = HomeUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        ui.set_content_origin(220.0, 0.0);
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        layout(view.clone(), 1120.0, 760.0, &theme, &mut font);
        let rect = ui.tile_rects[0].1;
        let center = rect.center();
        assert!(!ui.handle_pointer_event(
            &AppEvent::CursorMoved {
                x: center.x,
                y: center.y,
            },
            &mut state,
            true,
        ));
        assert!(ui.handle_pointer_event(
            &AppEvent::MouseInput {
                button: MouseButton::Right,
                state: ButtonState::Pressed,
            },
            &mut state,
            true,
        ));
        assert!(ui.menu.is_open());
        assert_eq!(state.selected_game_path.as_deref(), Some(path.as_str()));

        let mounted = ui.mount_overlays(view, 1120.0, 760.0, &theme, &mut font, &state);
        assert!(contains_key(&mounted, "home-game-menu.menu.0.row.0"));
        assert!(contains_key(&mounted, "home-game-menu.menu.0.row.0.icon"));
        assert!(contains_key(&mounted, "home-game-menu.menu.0.row.2"));
        assert!(contains_text(&mounted, "重命名"));
        assert!(contains_text(&mounted, "设置封面"));
        assert!(contains_text(&mounted, "删除"));
        assert!(!contains_key(&mounted, "home-game-menu.menu.0.row.3"));
        assert!(!contains_text(&mounted, "编辑"));

        let outcome = ui.handle_command(
            &Command::Click {
                key: "home-game-menu.menu.0.row.0".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert!(matches!(ui.dialog_kind, DialogKind::Rename { .. }));
        assert_eq!(ui.rename_value, "Game 00");
        let _ = ui.handle_command(
            &Command::ChangeText {
                key: RENAME_INPUT.into(),
                value: "  新名称  ".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        let mounted = ui.mount_overlays(
            View::group("host", []),
            1120.0,
            760.0,
            &theme,
            &mut font,
            &state,
        );
        assert!(contains_key(&mounted, RENAME_INPUT));
        assert!(contains_text(&mounted, "重命名游戏"));
        let _ = ui.handle_command(
            &Command::Click {
                key: RENAME_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(state.games[0].title, "新名称");
        assert!(!ui.has_dialog());
        assert!(state.library_path.is_file());
    }

    #[test]
    fn keyboard_context_menu_confirms_removal_and_persists_the_library() {
        let mut state = state_with_games(2);
        state.selected_game_path = Some(state.games[1].path.clone());
        let mut ui = HomeUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let _ = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        assert!(ui.handle_key_event(
            &Key::Named("ContextMenu".into()),
            &Modifiers::default(),
            &mut state,
            true,
        ));
        assert!(ui.menu.is_open());
        let _ = ui.handle_command(
            &Command::Click {
                key: "home-game-menu.menu.0.row.2".into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(ui.dialog_kind, DialogKind::Delete { .. }));
        let mounted = ui.mount_overlays(
            View::group("host", []),
            1120.0,
            760.0,
            &theme,
            &mut font,
            &state,
        );
        assert!(contains_text(
            &mounted,
            "将移除“Game 01”的游戏库条目，不会删除游戏文件。"
        ));
        let _ = ui.handle_command(
            &Command::Click {
                key: DELETE_CONFIRM.into(),
            },
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(state.games.len(), 1);
        assert_eq!(
            state.selected_game_path.as_deref(),
            Some(state.games[0].path.as_str())
        );
        assert!(state.library_path.is_file());
    }

    #[test]
    fn touch_long_press_opens_source_aligned_game_menu() {
        let mut state = state_with_games(1);
        let path = state.games[0].path.clone();
        let mut ui = HomeUi::new();
        ui.menu_platform = AppMenuPlatform::Android;
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        layout(view, 900.0, 760.0, &theme, &mut font);
        let center = ui.tile_rects[0].1.center();
        assert!(!ui.handle_pointer_event(
            &AppEvent::Touch {
                id: 7,
                phase: TouchPhase::Started,
                x: center.x,
                y: center.y,
                force: None,
            },
            &mut state,
            true,
        ));
        assert!(!ui.menu.is_open());
        std::thread::sleep(Duration::from_millis(560));
        assert!(ui.handle_pointer_event(
            &AppEvent::Touch {
                id: 7,
                phase: TouchPhase::Ended,
                x: center.x,
                y: center.y,
                force: None,
            },
            &mut state,
            true,
        ));
        assert!(ui.menu.is_open());
        assert_eq!(state.selected_game_path.as_deref(), Some(path.as_str()));
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        let mounted = ui.mount_overlays(view, 900.0, 760.0, &theme, &mut font, &state);
        assert!(contains_key(&mounted, "home-game-menu.menu.0.row.0"));
        assert!(contains_key(&mounted, "home-game-menu.menu.0.row.2"));
        assert!(!contains_key(&mounted, "home-game-menu.menu.0.row.3"));
    }

    #[test]
    fn touch_short_tap_does_not_open_game_menu_and_movement_cancels_press() {
        let mut state = state_with_games(1);
        let mut ui = HomeUi::new();
        ui.menu_platform = AppMenuPlatform::Android;
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        layout(view, 900.0, 760.0, &theme, &mut font);
        let center = ui.tile_rects[0].1.center();
        for (index, hold) in [0_u64, 560].into_iter().enumerate() {
            let id = 20 + index as u64;
            assert!(!ui.handle_pointer_event(
                &AppEvent::Touch {
                    id,
                    phase: TouchPhase::Started,
                    x: center.x,
                    y: center.y,
                    force: None,
                },
                &mut state,
                true,
            ));
            if index == 0 {
                assert!(!ui.handle_pointer_event(
                    &AppEvent::Touch {
                        id,
                        phase: TouchPhase::Ended,
                        x: center.x,
                        y: center.y,
                        force: None,
                    },
                    &mut state,
                    true,
                ));
                assert!(!ui.menu.is_open());
                continue;
            }
            assert!(!ui.handle_pointer_event(
                &AppEvent::Touch {
                    id,
                    phase: TouchPhase::Moved,
                    x: center.x + 40.0,
                    y: center.y,
                    force: None,
                },
                &mut state,
                true,
            ));
            assert!(!ui.handle_pointer_event(
                &AppEvent::Touch {
                    id,
                    phase: TouchPhase::Ended,
                    x: center.x + 40.0,
                    y: center.y,
                    force: None,
                },
                &mut state,
                true,
            ));
            assert!(!ui.menu.is_open());
        }
    }

    #[test]
    fn cover_picker_bridge_completes_shared_directory_requests_and_cancels() {
        let mut state = state_with_games(1);
        let mut ui = HomeUi::new();
        ui.open_cover_picker(&state.games[0].path, true);
        for _ in 0..2000 {
            ui.poll(&mut state);
            ui.advance(Duration::from_millis(16), true);
            if ui.pending_picker_requests == 0
                && ui
                    .picker
                    .as_ref()
                    .and_then(|picker| picker.dialog.as_ref())
                    .is_some_and(|dialog| !dialog.loading && dialog.current_path.is_some())
            {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let picker = ui.picker.as_ref().expect("picker is open");
        assert_eq!(picker.browse_label, "选择游戏封面");
        assert_eq!(
            picker.filters[0].extensions,
            ["png", "jpg", "jpeg", "webp", "bmp", "gif"]
        );
        let dialog = picker.dialog.as_ref().expect("picker dialog");
        assert!(dialog.current_path.is_some());
        assert!(!dialog.loading);

        let outcome = ui.handle_command(
            &Command::Back,
            &mut state,
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(outcome, HomeOutcome::Changed));
        assert!(ui.picker.is_none());
    }

    #[test]
    fn imported_cover_work_result_updates_the_game_and_rendered_cover_raster() {
        let mut state = state_with_games(1);
        let path = state.games[0].path.clone();
        let root = test_root("cover");
        std::fs::create_dir_all(&root).expect("temp cover root");
        let image_path = root.join("cover.png");
        image::RgbaImage::from_pixel(48, 80, image::Rgba([24, 120, 210, 255]))
            .save(&image_path)
            .expect("write cover fixture");
        let cover_path = image_path.to_string_lossy().into_owned();
        let mut ui = HomeUi::new();
        ui.pending_cover_imports = 1;
        ui.cover_sender
            .send(CoverImportDone {
                path: path.clone(),
                result: Ok(cover_path.clone()),
            })
            .expect("send cover result");
        assert!(ui.poll(&mut state));
        assert_eq!(
            state.games[0].cover_path.as_deref(),
            Some(cover_path.as_str())
        );
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let _ = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        for _ in 0..2000 {
            ui.poll(&mut state);
            if !ui.covers.is_busy() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let view = ui.view(&state, 900.0, 760.0, &theme, &mut font);
        let cover =
            find_view(&view, &format!("game-tile-{path}.cover")).expect("ready cover raster");
        assert!(matches!(
            &cover.widget,
            Widget::RasterImage { width, height, rgba }
                if *width > 0
                    && *height > 0
                    && rgba.len() == usize::from(*width) * usize::from(*height) * 4
        ));
        let _ = std::fs::remove_dir_all(root);
    }
}
