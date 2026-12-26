//! Must You composition for Flutter `SettingsPage` on desktop.
//!
//! Page chrome, category tabs, section cards, switches, sliders, choice chips,
//! anchored dropdowns and the restore dialog are the shared RustUI components.
//! This module maps the source controls to `AppSettings` and persists them.

use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Input, Layout, MaterialIcon, Phase, Size,
        Snapshot, TextFormat, View, Widget, model::HitTargetStyle,
    },
    flutterdesign::{
        consistent_size::AppConsistentSize,
        controls::{
            AppAnchoredDropdown, AppDialogAction, AppDialogViewport, AppDropdownItem,
            AppMaterialDialog, AppMaterialDialogModal, AppMaterialDialogMotion,
            AppMaterialModalEvent, DialogChildMetrics, DialogPresentation, DropdownOutput,
            DropdownUiContent, DropdownUiOptions, show_app_material_dialog_with_motion,
        },
        layouts::AppCategoryBar,
        settings::{
            AppSettingsCategory, AppSettingsEvent, AppSettingsKeyedCategory, AppSettingsPage,
            AppSettingsPageViewOptions, AppSettingsSection, SETTINGS_ACTION_BREAKPOINT_DP,
            settings_info_row,
        },
        settings_tiles::{AppSettingsButtonGroup, AppSettingsTile},
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};

use crate::{
    pc_engine_asset_catalog::{PcEngineAssetCatalog, PcEngineAssetState},
    pc_engine_maintenance::{
        PcEngineBackupResult, PcEngineClearResult, PcEngineMaintenanceService,
        PcEngineRestoreResult, PcRuntimeComponentOperationResult, PcRuntimeComponentStatus,
    },
    screen_translation_settings::{
        ScreenTranslationProfile, ScreenTranslationSettings, luna_base_uri, openai_completions_uri,
    },
    settings_model,
    state::AppSettings,
};

#[path = "settings_ui_helpers.rs"]
mod helpers;
use helpers::*;

const PAGE: &str = "gamelauncher.settings";
const CATEGORIES: [(&str, &str); 11] = [
    ("appearance", "外观"),
    ("display", "画面"),
    ("performance", "性能"),
    ("upscaling", "超分"),
    ("frameInterpolation", "多方案插帧"),
    ("floatingMenu", "悬浮球"),
    ("screenTranslation", "屏幕翻译"),
    ("virtualControls", "虚拟按键"),
    ("touch", "触屏"),
    ("wine", "Wine"),
    ("pcEngine", "PC 引擎"),
];
const PC_CATEGORIES: [(&str, &str); 9] = [
    ("general", "启动与通用"),
    ("container", "容器"),
    ("graphics", "图形"),
    ("compatibility", "兼容性"),
    ("backup", "备份"),
    ("components", "运行组件"),
    ("developer", "开发者"),
    ("recommended", "推荐方案"),
    ("assets", "PC 引擎文件"),
];
const RESTORE_EXPLANATION: &str =
    "运行参数和应用外观偏好将恢复默认；游戏、下载与资源登录信息保留。";
const PC_RESTORE_EXPLANATION: &str =
    "恢复容器参数与组件选择的默认值并保存；不会删除游戏或 Wine 数据。";
const PC_RUNTIME_COMPONENTS: [(&str, &str, &str); 12] = [
    ("mono", "Wine Mono", ".NET Framework 兼容运行时"),
    ("cjk_fonts", "中日韩字体", "改善中文、日文与韩文显示"),
    ("physx", "NVIDIA PhysX", "旧游戏物理运行库"),
    ("gecko", "Wine Gecko", "HTML 与内嵌网页运行时"),
    ("openal", "OpenAL", "跨平台 3D 音频运行库"),
    ("k_lite", "K-Lite Codec", "旧式媒体解码兼容组件"),
    (
        "vulkan_rt",
        "Vulkan Runtime",
        "DXVK 与 VKD3D 所需 Vulkan 接口",
    ),
    ("xlive", "Games for Windows Live", "旧版 XLive 游戏兼容组件"),
    (
        "windows_xp_profile",
        "Windows XP 配置",
        "面向旧游戏的注册表与版本配置",
    ),
    (
        "windows_7_profile",
        "Windows 7 配置",
        "面向 DirectX 9/11 游戏的兼容配置",
    ),
    ("xaudio", "XAudio / XACT", "XAudio2 与 XACT 音频组件"),
    (
        "vcredist_2005_2022",
        "Visual C++ 2005–2022",
        "常用 Microsoft Visual C++ 运行库集合",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsUiOutcome {
    Unchanged,
    Changed,
    Back,
    Save,
    OpenVirtualControls,
    ExportVirtualControls,
    ImportVirtualControls,
    OpenPcEngine,
    OpenPcFiles,
}

struct SettingsDropdownState {
    base: String,
    menu: AppAnchoredDropdown<String>,
    item_ids: Vec<String>,
    trigger: Rect,
}

#[derive(Clone)]
struct ProfileDraft {
    id: String,
    name: String,
    provider: String,
    endpoint: String,
    ocr_mode: String,
    model: String,
    source_language: String,
    target_language: String,
    system_prompt: String,
    luna_ocr_id: String,
    luna_translator_id: String,
    credential: String,
    credential_stored: bool,
    error: Option<String>,
    editing: bool,
}

impl ProfileDraft {
    fn new() -> Self {
        let profile = ScreenTranslationProfile::default().normalized();
        Self::from_profile(profile, false, false)
    }

    fn from_profile(
        profile: ScreenTranslationProfile,
        credential_stored: bool,
        editing: bool,
    ) -> Self {
        Self {
            id: profile.id,
            name: profile.name,
            provider: profile.provider,
            endpoint: profile.endpoint,
            ocr_mode: profile.ocr_mode,
            model: profile.model,
            source_language: profile.source_language,
            target_language: profile.target_language,
            system_prompt: profile.system_prompt,
            luna_ocr_id: profile.luna_ocr_id,
            luna_translator_id: profile.luna_translator_id,
            credential: String::new(),
            credential_stored,
            error: None,
            editing,
        }
    }

    fn to_profile(&self) -> ScreenTranslationProfile {
        ScreenTranslationProfile {
            id: self.id.clone(),
            name: self.name.trim().into(),
            provider: self.provider.clone(),
            endpoint: self.endpoint.trim().into(),
            ocr_mode: self.ocr_mode.clone(),
            model: self.model.trim().into(),
            source_language: self.source_language.trim().into(),
            target_language: self.target_language.trim().into(),
            system_prompt: self.system_prompt.trim().into(),
            luna_ocr_id: self.luna_ocr_id.trim().into(),
            luna_translator_id: self.luna_translator_id.trim().into(),
        }
        .normalized()
    }
}

#[derive(Clone)]
enum SettingsDialog {
    Restore,
    RestorePcEngine,
    ConfirmClearContainer,
    ChooseRestoreSource,
    ConfirmRestoreContainer {
        source: String,
    },
    ConfirmRemoveComponent {
        id: String,
    },
    EditProfile {
        draft: ProfileDraft,
    },
    DeleteProfile {
        id: String,
        name: String,
        error: Option<String>,
    },
}

pub struct SettingsUi {
    page: AppSettingsPage,
    pc_page: AppSettingsPage,
    category_page: SettingsCategoryPage,
    category_drag: Option<SettingsCategoryDrag>,
    category_bar_bounds: Rect,
    category_reduce_motion: bool,
    dialog: Option<AppMaterialDialogModal>,
    dialog_kind: Option<SettingsDialog>,
    dropdowns: HashMap<String, SettingsDropdownState>,
    page_animating: bool,
    viewport: Rect,
    secret_store: crate::translation_secret_store::TranslationSecretStore,
    message: Option<String>,
    translation_tests: crate::translation_connection_controller::TranslationConnectionController,
    pc_message: Option<String>,
    pc_maintenance_busy: bool,
    pc_maintenance_job: Option<Receiver<PcMaintenanceOutcome>>,
    restore_picker_pending: bool,
    pc_component_statuses: HashMap<String, PcRuntimeComponentStatus>,
    pc_components_loading: bool,
    pc_component_error: Option<String>,
    pc_component_busy: bool,
    pc_component_job: Option<Receiver<PcComponentOutcome>>,
    pc_catalog: Option<PcEngineAssetCatalog>,
    pc_catalog_error: Option<String>,
    last_reduce_motion: bool,
    last_dialog_motion: AppMaterialDialogMotion,
}

enum PcMaintenanceOutcome {
    Backup(Result<PcEngineBackupResult, String>),
    Clear(Result<PcEngineClearResult, String>),
    Restore(Result<PcEngineRestoreResult, String>),
}

enum PcComponentOutcome {
    Refresh {
        statuses: Result<Vec<PcRuntimeComponentStatus>, String>,
        catalog: Result<PcEngineAssetCatalog, String>,
    },
    Operation {
        id: String,
        install: bool,
        result: Result<PcRuntimeComponentOperationResult, String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsCategoryPage {
    Full,
    PcEngine,
}

#[derive(Clone, Copy, Debug)]
enum SettingsCategoryDrag {
    Pending { start_x: f32, start_y: f32 },
    Scrolling { last_x: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsCategoryInput {
    Pass,
    Consumed,
    Rebuild,
    CancelPointer,
    CancelPointerAndRebuild,
}

impl SettingsUi {
    pub fn new() -> Self {
        let categories = CATEGORIES
            .iter()
            .map(|(key, label)| {
                AppSettingsKeyedCategory::new(
                    *key,
                    AppSettingsCategory {
                        label: (*label).into(),
                        sections: Vec::new(),
                    },
                )
            })
            .collect();
        let mut page = AppSettingsPage::new_keyed(PAGE, categories, 1);
        page.title = "设置".into();
        page.subtitle = Some("运行与外观参数即时应用；保存后返回。".into());
        let pc_categories = PC_CATEGORIES
            .iter()
            .map(|(key, label)| {
                AppSettingsKeyedCategory::new(
                    *key,
                    AppSettingsCategory {
                        label: (*label).into(),
                        sections: Vec::new(),
                    },
                )
            })
            .collect();
        let mut pc_page = AppSettingsPage::new_keyed("gamelauncher-pc-engine", pc_categories, 0);
        pc_page.title = "PC 引擎设置".into();
        pc_page.subtitle = Some("容器参数即时保存，运行组件按设备实际能力显示。".into());
        Self {
            page,
            pc_page,
            category_page: SettingsCategoryPage::Full,
            category_drag: None,
            category_bar_bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
            category_reduce_motion: false,
            dialog: None,
            dialog_kind: None,
            dropdowns: HashMap::new(),
            page_animating: false,
            viewport: Rect::new(0.0, 0.0, 1280.0, 820.0),
            secret_store: crate::translation_secret_store::TranslationSecretStore::default_store(),
            message: None,
            translation_tests:
                crate::translation_connection_controller::TranslationConnectionController::new(),
            pc_message: None,
            pc_maintenance_busy: false,
            pc_maintenance_job: None,
            restore_picker_pending: false,
            pc_component_statuses: HashMap::new(),
            pc_components_loading: false,
            pc_component_error: None,
            pc_component_busy: false,
            pc_component_job: None,
            pc_catalog: None,
            pc_catalog_error: None,
            last_reduce_motion: false,
            last_dialog_motion: AppMaterialDialogMotion::default(),
        }
    }

    pub fn update(
        &mut self,
        command: &Command,
        settings: &mut AppSettings,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> SettingsUiOutcome {
        if self.dialog.is_some() {
            return self.update_dialog(command, settings);
        }
        if self.dispatch_dropdown(command, settings, reduce_motion) {
            return SettingsUiOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == &self.page.header_back_key())
        {
            return SettingsUiOutcome::Back;
        }
        match self.page.handle_controlled(command) {
            Some(AppSettingsEvent::SelectCategory(index)) => {
                if self.page.set_selected(index, reduce_motion) {
                    self.page_animating = !reduce_motion;
                }
                SettingsUiOutcome::Changed
            }
            Some(AppSettingsEvent::Save) => SettingsUiOutcome::Save,
            Some(AppSettingsEvent::RequestRestoreConfirmation) => {
                let mut modal = show_app_material_dialog_with_motion(
                    crate::game_launcher_layout::DIALOG_PRESENTATION,
                    reduce_motion,
                    Some(self.page.restore_key()),
                    dialog_motion,
                );
                modal.apply_app_barrier(false);
                self.dialog = Some(modal);
                self.dialog_kind = Some(SettingsDialog::Restore);
                SettingsUiOutcome::Changed
            }
            Some(AppSettingsEvent::RestoreDefaults) | None => {
                if let Command::Click { key } = command {
                    if key == "translation.add" || key == "translation.add.open" {
                        self.open_profile_dialog(None, reduce_motion, dialog_motion);
                        return SettingsUiOutcome::Changed;
                    }
                    if let Some(id) = key.strip_prefix("translation.profile.edit.") {
                        let profile = settings
                            .screen_translation
                            .profiles
                            .iter()
                            .find(|profile| profile.id == id)
                            .cloned();
                        if let Some(profile) = profile {
                            self.open_profile_dialog(Some(profile), reduce_motion, dialog_motion);
                            return SettingsUiOutcome::Changed;
                        }
                    }
                    if let Some(id) = key.strip_prefix("translation.profile.delete.") {
                        if let Some(profile) = settings
                            .screen_translation
                            .profiles
                            .iter()
                            .find(|profile| profile.id == id)
                        {
                            self.open_dialog(
                                SettingsDialog::DeleteProfile {
                                    id: profile.id.clone(),
                                    name: profile.display_name(),
                                    error: None,
                                },
                                reduce_motion,
                                dialog_motion,
                            );
                            return SettingsUiOutcome::Changed;
                        }
                    }
                    if let Some(id) = key.strip_prefix("translation.profile.test.") {
                        if let Some(profile) = settings
                            .screen_translation
                            .profiles
                            .iter()
                            .find(|profile| profile.id == id)
                            .cloned()
                        {
                            self.translation_tests.start(profile, &self.secret_store);
                            return SettingsUiOutcome::Changed;
                        }
                    }
                    if let Some(id) = key
                        .strip_prefix("translation.profile.select.")
                        .and_then(|value| value.strip_suffix(".radio"))
                    {
                        if settings.screen_translation.active_profile_id.as_deref() != Some(id)
                            && settings
                                .screen_translation
                                .profiles
                                .iter()
                                .any(|profile| profile.id == id)
                        {
                            settings.screen_translation.active_profile_id = Some(id.to_owned());
                            settings.screen_translation.normalize();
                            return SettingsUiOutcome::Changed;
                        }
                    }
                    if key == "settings.virtual-controls.export"
                        || key == "settings.virtual-controls.export.open"
                    {
                        let encoded = settings_model::virtual_controls_profile_export(settings);
                        self.message = Some(match crate::clipboard::set_text(&encoded) {
                            Ok(()) => "已导出虚拟按键/触屏配置到剪贴板".into(),
                            Err(error) => format!("导出失败：{error}"),
                        });
                        return SettingsUiOutcome::Changed;
                    }
                    if key == "settings.virtual-controls.import" {
                        self.message = Some(match crate::clipboard::get_text() {
                            Ok(source) if source.trim().is_empty() => {
                                "剪贴板没有可导入的配置".into()
                            }
                            Ok(source) => {
                                match settings_model::apply_virtual_controls_profile_text(
                                    settings,
                                    source.trim(),
                                ) {
                                    Ok(_) => "已导入虚拟按键/触屏配置".into(),
                                    Err(error) => format!("导入失败：{error}"),
                                }
                            }
                            Err(error) => format!("导入失败：{error}"),
                        });
                        return SettingsUiOutcome::Changed;
                    }
                }
                let changed = match command {
                    Command::Click { key }
                        if key == "settings.pc-engine.open"
                            || key == "settings.pc-engine.open.open" =>
                    {
                        return SettingsUiOutcome::OpenPcEngine;
                    }
                    Command::Click { key }
                        if key == "settings.virtual-controls.editor"
                            || key == "settings.virtual-controls.editor.open" =>
                    {
                        return SettingsUiOutcome::OpenVirtualControls;
                    }
                    Command::Click { key } if key.starts_with("settings.color.") => {
                        let value = key
                            .rsplit_once(".choice.")
                            .map_or_else(
                                || key.trim_start_matches("settings.color."),
                                |pair| pair.1,
                            )
                            .to_owned();
                        settings_model::apply_string(settings, "color_preset", value)
                    }
                    Command::ChangeBool { key, value } => {
                        settings_model::apply_bool(settings, key, *value)
                    }
                    Command::ChangeNumber { key, value } => {
                        settings_model::apply_number(settings, key, *value)
                    }
                    _ => false,
                };
                if changed {
                    SettingsUiOutcome::Changed
                } else {
                    SettingsUiOutcome::Unchanged
                }
            }
        }
    }

    fn update_dialog(
        &mut self,
        command: &Command,
        settings: &mut AppSettings,
    ) -> SettingsUiOutcome {
        let background = matches!(command, Command::Back);
        let Some(kind) = self.dialog_kind.clone() else {
            return SettingsUiOutcome::Unchanged;
        };
        match kind {
            SettingsDialog::Restore => {
                if background
                    || matches!(command, Command::Click { key } if key == "settings.restore.cancel")
                {
                    self.page.confirm_restore(false);
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "settings.restore.confirm") {
                    if self.page.confirm_restore(true) == Some(AppSettingsEvent::RestoreDefaults) {
                        let screen_translation = settings.screen_translation.clone();
                        let pc_engine = settings.pc_engine.clone();
                        *settings = AppSettings::default();
                        settings.screen_translation = screen_translation;
                        settings.pc_engine = pc_engine;
                    }
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::RestorePcEngine => {
                if background
                    || matches!(command, Command::Click { key } if key == "settings.restore.cancel")
                {
                    self.pc_page.confirm_restore(false);
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "settings.restore.confirm") {
                    if self.pc_page.confirm_restore(true) == Some(AppSettingsEvent::RestoreDefaults)
                    {
                        settings.pc_engine = crate::pc_engine_settings::PcEngineSettings::default();
                    }
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::ConfirmClearContainer => {
                if background
                    || matches!(command, Command::Click { key } if key == "pc.clear.cancel")
                {
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "pc.clear.confirm") {
                    self.start_pc_clear();
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::ChooseRestoreSource => {
                if background
                    || matches!(command, Command::Click { key } if key == "pc.restore.cancel")
                {
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if let Command::Click { key } = command
                    && matches!(
                        key.as_str(),
                        "pc.restore.pick_directory" | "pc.restore.pick_zip"
                    )
                {
                    let directory = key == "pc.restore.pick_directory";
                    match start_container_restore_picker(directory) {
                        Ok(()) => {
                            self.restore_picker_pending = true;
                            self.dismiss_dialog(false);
                        }
                        Err(error) => {
                            self.pc_message =
                                Some(format!("打开系统文件选择器失败：{error}"));
                            self.dismiss_dialog(false);
                        }
                    }
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::ConfirmRestoreContainer { source } => {
                if background
                    || matches!(command, Command::Click { key } if key == "pc.restore.cancel")
                {
                    discard_container_restore_source(&source);
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "pc.restore.confirm") {
                    self.start_pc_restore(source);
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::ConfirmRemoveComponent { id } => {
                if background
                    || matches!(command, Command::Click { key } if key == "pc.component.cancel")
                {
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "pc.component.confirm") {
                    self.start_pc_component_operation(id, false);
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
            SettingsDialog::EditProfile { mut draft } => {
                if background
                    || matches!(command, Command::Click { key } if key == "translation.profile.cancel")
                {
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                match command {
                    Command::ChangeText { key, value }
                        if key.starts_with("translation.profile.") =>
                    {
                        let field = key.trim_start_matches("translation.profile.");
                        if field != "credential" {
                            draft.error = None;
                        }
                        match field {
                            "name" => draft.name = value.clone(),
                            "endpoint" => draft.endpoint = value.clone(),
                            "model" => draft.model = value.clone(),
                            "source_language" => draft.source_language = value.clone(),
                            "target_language" => draft.target_language = value.clone(),
                            "system_prompt" => draft.system_prompt = value.clone(),
                            "luna_ocr_id" => draft.luna_ocr_id = value.clone(),
                            "luna_translator_id" => draft.luna_translator_id = value.clone(),
                            "credential" => draft.credential = value.clone(),
                            _ => return SettingsUiOutcome::Unchanged,
                        }
                        self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                        SettingsUiOutcome::Changed
                    }
                    Command::Click { key } if key.starts_with("translation.profile.provider.") => {
                        draft.provider = key
                            .trim_start_matches("translation.profile.provider.")
                            .trim_start_matches("choice.")
                            .to_owned();
                        draft.error = None;
                        self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                        SettingsUiOutcome::Changed
                    }
                    Command::Click { key } if key.starts_with("translation.profile.ocr.") => {
                        draft.ocr_mode = key
                            .trim_start_matches("translation.profile.ocr.")
                            .trim_start_matches("choice.")
                            .to_owned();
                        draft.error = None;
                        self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                        SettingsUiOutcome::Changed
                    }
                    Command::Click { key } if key == "translation.profile.save" => {
                        let profile = draft.to_profile();
                        let validation = if draft.name.trim().is_empty() {
                            Err("请输入名称")
                        } else if draft.endpoint.trim().is_empty() {
                            Err("请输入服务地址")
                        } else if profile.provider == "luna-http" {
                            luna_base_uri(&profile.endpoint).map(|_| ())
                        } else if profile.model.trim().is_empty() {
                            Err("请输入模型名称")
                        } else {
                            openai_completions_uri(&profile.endpoint).map(|_| ())
                        };
                        if let Err(message) = validation {
                            draft.error = Some(message.into());
                            self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                            return SettingsUiOutcome::Changed;
                        }
                        if profile.provider == "openai-compatible"
                            && draft.credential.trim().is_empty()
                            && !draft.credential_stored
                        {
                            draft.error = Some("请输入 API 凭据".into());
                            self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                            return SettingsUiOutcome::Changed;
                        }
                        if profile.provider == "openai-compatible"
                            && !draft.credential.is_empty()
                            && let Err(error) = self
                                .secret_store
                                .write_api_key(&profile.id, &draft.credential)
                        {
                            draft.error = Some(error);
                            self.dialog_kind = Some(SettingsDialog::EditProfile { draft });
                            return SettingsUiOutcome::Changed;
                        }
                        settings.screen_translation.upsert_profile(profile);
                        self.dismiss_dialog(false);
                        SettingsUiOutcome::Changed
                    }
                    _ => SettingsUiOutcome::Unchanged,
                }
            }
            SettingsDialog::DeleteProfile { id, name, error: _ } => {
                if background
                    || matches!(command, Command::Click { key } if key == "translation.profile.confirm_cancel")
                {
                    self.dismiss_dialog(background);
                    return SettingsUiOutcome::Changed;
                }
                if matches!(command, Command::Click { key } if key == "translation.profile.confirm_delete")
                {
                    let uses_secret = settings
                        .screen_translation
                        .profiles
                        .iter()
                        .find(|profile| profile.id == id)
                        .is_some_and(|profile| profile.provider == "openai-compatible");
                    if uses_secret && let Err(error) = self.secret_store.delete_api_key(&id) {
                        self.dialog_kind = Some(SettingsDialog::DeleteProfile {
                            id,
                            name,
                            error: Some(error),
                        });
                        return SettingsUiOutcome::Changed;
                    }
                    settings.screen_translation.remove_profile(&id);
                    self.dismiss_dialog(false);
                    return SettingsUiOutcome::Changed;
                }
                SettingsUiOutcome::Unchanged
            }
        }
    }

    fn open_dialog(
        &mut self,
        kind: SettingsDialog,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            Some(self.page.restore_key()),
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        self.dialog = Some(modal);
        self.dialog_kind = Some(kind);
    }

    fn open_profile_dialog(
        &mut self,
        profile: Option<ScreenTranslationProfile>,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        let draft = if let Some(profile) = profile {
            let stored = self.secret_store.read_api_key(&profile.id);
            let mut draft = ProfileDraft::from_profile(
                profile,
                stored
                    .as_ref()
                    .ok()
                    .and_then(|value| value.as_ref())
                    .is_some(),
                true,
            );
            if let Err(error) = stored {
                draft.error = Some(error);
            }
            draft
        } else {
            ProfileDraft::new()
        };
        self.open_dialog(
            SettingsDialog::EditProfile { draft },
            reduce_motion,
            dialog_motion,
        );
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

    fn start_pc_backup(&mut self, output_directory: String) {
        let service = PcEngineMaintenanceService::from_environment();
        let output = (!output_directory.trim().is_empty()).then_some(output_directory);
        let (sender, receiver) = mpsc::channel();
        self.pc_maintenance_busy = true;
        self.pc_maintenance_job = Some(receiver);
        self.pc_message = Some("正在备份 Wine 容器…".into());
        std::thread::spawn(move || {
            let _ = sender.send(PcMaintenanceOutcome::Backup(
                service.backup_container(output.as_deref()),
            ));
        });
    }

    fn start_pc_clear(&mut self) {
        let service = PcEngineMaintenanceService::from_environment();
        let (sender, receiver) = mpsc::channel();
        self.pc_maintenance_busy = true;
        self.pc_maintenance_job = Some(receiver);
        self.pc_message = Some("正在清除 Wine 容器…".into());
        std::thread::spawn(move || {
            let _ = sender.send(PcMaintenanceOutcome::Clear(service.clear_container_data()));
        });
    }

    fn start_pc_restore(&mut self, source: String) {
        let service = PcEngineMaintenanceService::from_environment();
        let (sender, receiver) = mpsc::channel();
        self.pc_maintenance_busy = true;
        self.pc_maintenance_job = Some(receiver);
        self.pc_message = Some("正在恢复 Wine 容器…".into());
        std::thread::spawn(move || {
            let result = service.restore_container(&source);
            discard_container_restore_source(&source);
            let _ = sender.send(PcMaintenanceOutcome::Restore(result));
        });
    }

    pub fn refresh_pc_engine(&mut self) {
        if self.pc_component_job.is_some() {
            return;
        }
        let service = PcEngineMaintenanceService::from_environment();
        let ids: Vec<&'static str> = PC_RUNTIME_COMPONENTS
            .iter()
            .map(|(id, _, _)| *id)
            .collect();
        let (sender, receiver) = mpsc::channel();
        self.pc_components_loading = true;
        self.pc_component_error = None;
        self.pc_catalog_error = None;
        self.pc_component_job = Some(receiver);
        std::thread::spawn(move || {
            let statuses = service.list_runtime_components(&ids);
            let catalog = service.load_asset_catalog("x86_64");
            let _ = sender.send(PcComponentOutcome::Refresh { statuses, catalog });
        });
    }

    fn start_pc_component_operation(&mut self, id: String, install: bool) {
        let service = PcEngineMaintenanceService::from_environment();
        let (sender, receiver) = mpsc::channel();
        self.pc_component_busy = true;
        self.pc_component_job = Some(receiver);
        let worker_id = id.clone();
        std::thread::spawn(move || {
            let result = if install {
                service.install_runtime_component(&worker_id)
            } else {
                service.remove_runtime_component(&worker_id)
            };
            let _ = sender.send(PcComponentOutcome::Operation {
                id,
                install,
                result,
            });
        });
    }

    pub fn poll(&mut self, settings: &mut AppSettings) -> bool {
        let mut changed = self.translation_tests.poll();
        if self.restore_picker_pending {
            match poll_container_restore_picker() {
                Ok(None) => {}
                Ok(Some(None)) => {
                    self.restore_picker_pending = false;
                    changed = true;
                }
                Ok(Some(Some(path))) => {
                    self.restore_picker_pending = false;
                    self.open_dialog(
                        SettingsDialog::ConfirmRestoreContainer {
                            source: path.to_string_lossy().into_owned(),
                        },
                        self.last_reduce_motion,
                        self.last_dialog_motion,
                    );
                    changed = true;
                }
                Err(error) => {
                    self.restore_picker_pending = false;
                    self.pc_message = Some(format!("文件选择失败：{error}"));
                    changed = true;
                }
            }
        }
        let mut outcome = None;
        let mut disconnected = false;
        if let Some(receiver) = self.pc_maintenance_job.as_ref() {
            match receiver.try_recv() {
                Ok(value) => outcome = Some(value),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => disconnected = true,
            }
        }
        if let Some(outcome) = outcome {
            self.pc_maintenance_job = None;
            self.pc_maintenance_busy = false;
            changed = true;
            match outcome {
                PcMaintenanceOutcome::Backup(Ok(result)) => {
                    if let Some(parent) = Path::new(&result.path).parent() {
                        settings.pc_engine.backup_path =
                            parent.to_string_lossy().into_owned();
                    }
                    settings.pc_engine.last_backup_iso = Some(result.created_at);
                    self.pc_message = Some(format!(
                        "备份完成：{} 个文件，{}",
                        result.file_count,
                        format_maintenance_size(result.size_bytes)
                    ));
                }
                PcMaintenanceOutcome::Backup(Err(error)) => {
                    self.pc_message = Some(format!("备份失败：{error}"));
                }
                PcMaintenanceOutcome::Clear(Ok(result)) => {
                    settings.pc_engine.last_backup_iso = None;
                    self.pc_message =
                        Some(format!("已清除 {} 个容器条目", result.deleted_entries));
                }
                PcMaintenanceOutcome::Clear(Err(error)) => {
                    self.pc_message = Some(format!("清除失败：{error}"));
                }
                PcMaintenanceOutcome::Restore(Ok(result)) => {
                    self.pc_message = Some(format!(
                        "恢复完成：{} 个文件，{}",
                        result.file_count,
                        format_maintenance_size(result.size_bytes)
                    ));
                }
                PcMaintenanceOutcome::Restore(Err(error)) => {
                    self.pc_message = Some(format!("恢复失败：{error}"));
                }
            }
        } else if disconnected {
            self.pc_maintenance_job = None;
            self.pc_maintenance_busy = false;
            self.pc_message = Some("容器维护线程意外结束，未返回结果".into());
            changed = true;
        }
        let mut component_outcome = None;
        let mut component_disconnected = false;
        if let Some(receiver) = self.pc_component_job.as_ref() {
            match receiver.try_recv() {
                Ok(value) => component_outcome = Some(value),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => component_disconnected = true,
            }
        }
        if let Some(outcome) = component_outcome {
            self.pc_component_job = None;
            changed = true;
            match outcome {
                PcComponentOutcome::Refresh { statuses, catalog } => {
                    self.pc_components_loading = false;
                    match statuses {
                        Ok(list) => {
                            self.pc_component_error = None;
                            self.pc_component_statuses.clear();
                            for status in list {
                                settings.pc_engine.component_states.insert(
                                    status.id.clone(),
                                    if status.installed {
                                        "installed".into()
                                    } else {
                                        "missing".into()
                                    },
                                );
                                self.pc_component_statuses
                                    .insert(status.id.clone(), status);
                            }
                        }
                        Err(error) => {
                            self.pc_component_error = Some(error);
                        }
                    }
                    match catalog {
                        Ok(value) => {
                            self.pc_catalog = Some(value);
                            self.pc_catalog_error = None;
                        }
                        Err(error) => {
                            self.pc_catalog = None;
                            self.pc_catalog_error = Some(error);
                        }
                    }
                }
                PcComponentOutcome::Operation { id, install, result } => {
                    self.pc_component_busy = false;
                    let label = pc_component_label(&id);
                    let action = if install { "安装" } else { "移除" };
                    match result {
                        Ok(result) => {
                            self.pc_message = Some(format!(
                                "{label}{action}完成 · {} 个文件",
                                result.changed_files
                            ));
                            self.refresh_pc_engine();
                        }
                        Err(error) => {
                            self.pc_message = Some(format!("{label}{action}失败：{error}"));
                        }
                    }
                }
            }
        } else if component_disconnected {
            self.pc_component_job = None;
            self.pc_components_loading = false;
            self.pc_component_busy = false;
            self.pc_component_error = Some("容器组件校验线程意外结束，未返回结果".into());
            changed = true;
        }
        changed
    }

    pub fn is_busy(&self) -> bool {
        self.is_animating()
            || self.translation_tests.is_busy()
            || self.pc_maintenance_busy
            || self.restore_picker_pending
            || self.pc_components_loading
            || self.pc_component_busy
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        let page_animating = self.page.advance(elapsed, reduce_motion);
        let pc_animating = self.pc_page.advance(elapsed, reduce_motion);
        self.page_animating = page_animating || pc_animating;
        for state in self.dropdowns.values_mut() {
            state.menu.advance(elapsed.as_secs_f64(), reduce_motion);
        }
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
        self.is_animating()
    }

    pub fn is_animating(&self) -> bool {
        self.page_animating
            || self
                .dialog
                .as_ref()
                .is_some_and(AppMaterialDialogModal::is_animating)
            || self
                .dropdowns
                .values()
                .any(|state| state.menu.is_animating())
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn reset_category_input(&mut self) {
        self.category_drag = None;
    }

    fn category_bar_bounds(
        width: f32,
        header_height: f64,
        bar_height: f64,
        desktop: bool,
    ) -> Rect {
        let start = if desktop { 20.0 } else { 8.0 };
        let end = if desktop { 12.0 } else { 0.0 };
        let actions = if width >= SETTINGS_ACTION_BREAKPOINT_DP {
            200.0
        } else if desktop {
            64.0
        } else {
            96.0
        };
        let viewport = (f64::from(width - start - end) - f64::from(actions) - 12.0).max(0.0);
        let top = header_height + 8.0;
        Rect::new(
            f64::from(start),
            top,
            f64::from(start) + viewport,
            top + bar_height,
        )
    }

    fn active_category_page(&mut self) -> &mut AppSettingsPage {
        match self.category_page {
            SettingsCategoryPage::Full => &mut self.page,
            SettingsCategoryPage::PcEngine => &mut self.pc_page,
        }
    }

    fn point_in_category_bar(&self, x: f32, y: f32) -> bool {
        let x = f64::from(x);
        let y = f64::from(y);
        x >= self.category_bar_bounds.x0
            && x <= self.category_bar_bounds.x1
            && y >= self.category_bar_bounds.y0
            && y <= self.category_bar_bounds.y1
    }

    pub fn intercept_input(&mut self, input: &Input) -> SettingsCategoryInput {
        match input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } if self.point_in_category_bar(*x, *y) => {
                self.category_drag = Some(SettingsCategoryDrag::Pending {
                    start_x: *x,
                    start_y: *y,
                });
                SettingsCategoryInput::Pass
            }
            Input::Pointer { x, y } => match self.category_drag {
                Some(SettingsCategoryDrag::Pending { start_x, start_y }) => {
                    let dx = *x - start_x;
                    let dy = *y - start_y;
                    if dx.abs() >= 8.0 && dx.abs() > dy.abs() {
                        let changed = self
                            .active_category_page()
                            .category_bar_mut()
                            .scroll_by_drag(f64::from(dx));
                        self.category_drag =
                            Some(SettingsCategoryDrag::Scrolling { last_x: *x });
                        if changed {
                            SettingsCategoryInput::CancelPointerAndRebuild
                        } else {
                            SettingsCategoryInput::CancelPointer
                        }
                    } else {
                        SettingsCategoryInput::Pass
                    }
                }
                Some(SettingsCategoryDrag::Scrolling { last_x }) => {
                    let dx = *x - last_x;
                    self.category_drag =
                        Some(SettingsCategoryDrag::Scrolling { last_x: *x });
                    if self
                        .active_category_page()
                        .category_bar_mut()
                        .scroll_by_drag(f64::from(dx))
                    {
                        SettingsCategoryInput::Rebuild
                    } else {
                        SettingsCategoryInput::Consumed
                    }
                }
                None => SettingsCategoryInput::Pass,
            },
            Input::PointerButton {
                phase: Phase::Up, ..
            } => match self.category_drag.take() {
                Some(SettingsCategoryDrag::Scrolling { .. }) => SettingsCategoryInput::Consumed,
                _ => SettingsCategoryInput::Pass,
            },
            Input::PointerCancel | Input::LoseFocus => {
                self.category_drag = None;
                SettingsCategoryInput::Pass
            }
            Input::Scroll { x, y, delta } if self.point_in_category_bar(*x, *y) => {
                let reduce_motion = self.category_reduce_motion;
                let page = self.active_category_page();
                let current = page.selected();
                let count = page.categories.len();
                let next = if *delta > 0.0 {
                    (current + 1).min(count.saturating_sub(1))
                } else if *delta < 0.0 {
                    current.saturating_sub(1)
                } else {
                    current
                };
                if next != current && page.set_selected(next, reduce_motion) {
                    self.page_animating = !reduce_motion;
                    SettingsCategoryInput::Rebuild
                } else {
                    SettingsCategoryInput::Consumed
                }
            }
            _ => SettingsCategoryInput::Pass,
        }
    }

    pub fn view_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        settings: &AppSettings,
        reduce_motion: bool,
    ) -> View {
        self.viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        if self.category_page != SettingsCategoryPage::Full {
            self.category_drag = None;
        }
        self.category_page = SettingsCategoryPage::Full;
        self.category_reduce_motion = reduce_motion;
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let row_width = (width - if desktop { 56.0 } else { 64.0 }).clamp(1.0, 760.0);
        self.page.save_enabled = true;
        self.page.restore_defaults_enabled = true;
        let categories = self.categories(settings, row_width, theme, font, reduce_motion);
        self.page.set_categories(categories);
        if reduce_motion {
            self.page.advance(Duration::ZERO, true);
            self.page_animating = false;
        }
        let format = AppCategoryBar::label_format(desktop);
        let label_size = AppCategoryBar::label_size(desktop);
        let mut label_height = 0.0_f32;
        let widths: Vec<f64> = self
            .page
            .categories
            .iter()
            .map(|category| {
                let measured =
                    measure_styled(font, theme, &category.label, label_size, None, Some(format));
                label_height = label_height.max(measured.height);
                f64::from(measured.width) + 2.0
            })
            .collect();
        let title_format = TextFormat {
            weight: 700.0,
            line_height: Some(36.0 / 28.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_width = (width - 56.0).max(0.0);
        let title = measure_styled(
            font,
            theme,
            &self.page.title,
            28.0,
            Some(title_width),
            Some(title_format),
        );
        let subtitle_format = TextFormat {
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let subtitle = measure_styled(
            font,
            theme,
            self.page.subtitle.as_deref().unwrap_or_default(),
            14.0,
            Some(title_width),
            Some(subtitle_format),
        );
        let header_height = 16.0
            + f64::from(title.height.max(36.0))
            + 4.0
            + f64::from(subtitle.height.max(20.0))
            + 18.0;
        let bar_height = f64::from(AppSettingsPage::category_bar_height(
            desktop,
            f64::from(label_height),
        ));
        self.category_bar_bounds =
            Self::category_bar_bounds(width, header_height, bar_height, desktop);
        let body_height = (f64::from(height) - header_height - bar_height).max(0.0) as f32;
        let mut options = AppSettingsPageViewOptions::new(Size::new(width, body_height), &widths);
        options.header.desktop = desktop;
        options.header.route_can_dismiss = true;
        options.header.max_height = None;
        options.max_label_height = f64::from(label_height);
        options.reduce_motion = reduce_motion;
        let page = self.page.view_measured_with_logical_width(
            &options,
            Default::default(),
            f64::from(width),
        );
        View::new(
            "settings.surface",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
        .with_children([page])
    }

    pub fn update_pc(
        &mut self,
        command: &Command,
        settings: &mut AppSettings,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> SettingsUiOutcome {
        self.last_reduce_motion = reduce_motion;
        self.last_dialog_motion = dialog_motion;
        if self.dialog.is_some() {
            return self.update_dialog(command, settings);
        }
        if self.dispatch_dropdown(command, settings, reduce_motion) {
            return SettingsUiOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == &self.pc_page.header_back_key())
        {
            return SettingsUiOutcome::Back;
        }
        match self.pc_page.handle_controlled(command) {
            Some(AppSettingsEvent::SelectCategory(index)) => {
                if self.pc_page.set_selected(index, reduce_motion) {
                    self.page_animating = !reduce_motion;
                }
                SettingsUiOutcome::Changed
            }
            Some(AppSettingsEvent::Save) => SettingsUiOutcome::Save,
            Some(AppSettingsEvent::RequestRestoreConfirmation) => {
                self.open_dialog(
                    SettingsDialog::RestorePcEngine,
                    reduce_motion,
                    dialog_motion,
                );
                SettingsUiOutcome::Changed
            }
            Some(AppSettingsEvent::RestoreDefaults) | None => {
                if matches!(
                    command,
                    Command::Click { key }
                        if key == "pc.assets.manage" || key == "pc.assets.manage.open"
                ) {
                    return SettingsUiOutcome::OpenPcFiles;
                }
                if let Command::Click { key } = command {
                    if key == "pc.components.retry" || key == "pc.assets.catalog" {
                        self.refresh_pc_engine();
                        return SettingsUiOutcome::Changed;
                    }
                    if let Some(id) = key
                        .strip_prefix("pc.components.")
                        .filter(|id| PC_RUNTIME_COMPONENTS.iter().any(|(known, _, _)| known == id))
                    {
                        if !self.pc_component_busy && !self.pc_components_loading {
                            let status = self.pc_component_statuses.get(id);
                            if status.is_some_and(|status| status.removable) {
                                self.open_dialog(
                                    SettingsDialog::ConfirmRemoveComponent { id: id.to_owned() },
                                    reduce_motion,
                                    dialog_motion,
                                );
                                return SettingsUiOutcome::Changed;
                            }
                            if status.is_some_and(|status| status.installable) {
                                self.start_pc_component_operation(id.to_owned(), true);
                                return SettingsUiOutcome::Changed;
                            }
                        }
                    }
                }
                if !self.pc_maintenance_busy && !self.restore_picker_pending
                    && let Command::Click { key } = command
                {
                    match key.as_str() {
                        "pc.backup.now" | "pc.backup.now.open" => {
                            self.start_pc_backup(settings.pc_engine.backup_path.clone());
                            return SettingsUiOutcome::Changed;
                        }
                        "pc.backup.restore" | "pc.backup.restore.open" => {
                            self.open_dialog(
                                SettingsDialog::ChooseRestoreSource,
                                reduce_motion,
                                dialog_motion,
                            );
                            return SettingsUiOutcome::Changed;
                        }
                        "pc.assets.clear" | "pc.assets.clear.open" => {
                            self.open_dialog(
                                SettingsDialog::ConfirmClearContainer,
                                reduce_motion,
                                dialog_motion,
                            );
                            return SettingsUiOutcome::Changed;
                        }
                        _ => {}
                    }
                }
                let changed = match command {
                    Command::Click { key } if key.starts_with("pc.preset.") => {
                        let value = key
                            .trim_start_matches("pc.preset.")
                            .trim_end_matches(".radio");
                        settings.pc_engine.apply_preset(value)
                    }
                    Command::ChangeBool { key, value } => {
                        settings_model::apply_bool(settings, key, *value)
                    }
                    Command::ChangeText { key, value } if key.starts_with("pc.field.") => {
                        let field = key.trim_start_matches("pc.field.");
                        let target = match field {
                            "launch_path" => &mut settings.pc_engine.launch_path,
                            "environment" => &mut settings.pc_engine.environment,
                            "launch_arguments" => &mut settings.pc_engine.launch_arguments,
                            "backup_path" => &mut settings.pc_engine.backup_path,
                            "wine_debug_channels" => &mut settings.pc_engine.wine_debug_channels,
                            _ => return SettingsUiOutcome::Unchanged,
                        };
                        if *target == *value {
                            false
                        } else {
                            *target = value.clone();
                            settings.pc_engine.normalize();
                            true
                        }
                    }
                    _ => false,
                };
                if changed {
                    SettingsUiOutcome::Changed
                } else {
                    SettingsUiOutcome::Unchanged
                }
            }
        }
    }

    pub fn view_pc_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        settings: &AppSettings,
        reduce_motion: bool,
    ) -> View {
        self.viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        if self.category_page != SettingsCategoryPage::PcEngine {
            self.category_drag = None;
        }
        self.category_page = SettingsCategoryPage::PcEngine;
        self.category_reduce_motion = reduce_motion;
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let row_width = (width - if desktop { 56.0 } else { 64.0 }).clamp(1.0, 760.0);
        self.pc_page.save_enabled = true;
        self.pc_page.restore_defaults_enabled = true;
        let categories = self.pc_categories(settings, row_width, theme, font, reduce_motion);
        self.pc_page.set_categories(categories);
        if reduce_motion {
            self.pc_page.advance(Duration::ZERO, true);
            self.page_animating = false;
        }
        let format = AppCategoryBar::label_format(desktop);
        let label_size = AppCategoryBar::label_size(desktop);
        let mut label_height = 0.0_f32;
        let widths: Vec<f64> = self
            .pc_page
            .categories
            .iter()
            .map(|category| {
                let measured =
                    measure_styled(font, theme, &category.label, label_size, None, Some(format));
                label_height = label_height.max(measured.height);
                f64::from(measured.width) + 2.0
            })
            .collect();
        let title_format = TextFormat {
            weight: 700.0,
            line_height: Some(36.0 / 28.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_width = (width - 56.0).max(0.0);
        let title = measure_styled(
            font,
            theme,
            &self.pc_page.title,
            28.0,
            Some(title_width),
            Some(title_format),
        );
        let subtitle_format = TextFormat {
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let subtitle = measure_styled(
            font,
            theme,
            self.pc_page.subtitle.as_deref().unwrap_or_default(),
            14.0,
            Some(title_width),
            Some(subtitle_format),
        );
        let header_height = 16.0
            + f64::from(title.height.max(36.0))
            + 4.0
            + f64::from(subtitle.height.max(20.0))
            + 18.0;
        let bar_height = f64::from(AppSettingsPage::category_bar_height(
            desktop,
            f64::from(label_height),
        ));
        self.category_bar_bounds =
            Self::category_bar_bounds(width, header_height, bar_height, desktop);
        let body_height = (f64::from(height) - header_height - bar_height).max(0.0) as f32;
        let mut options = AppSettingsPageViewOptions::new(Size::new(width, body_height), &widths);
        options.header.desktop = desktop;
        options.header.route_can_dismiss = true;
        options.header.max_height = None;
        options.max_label_height = f64::from(label_height);
        options.reduce_motion = reduce_motion;
        let page = self.pc_page.view_measured_with_logical_width(
            &options,
            Default::default(),
            f64::from(width),
        );
        View::new(
            "pc-engine-settings.surface",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
        .with_children([page])
    }

    fn pc_categories(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<AppSettingsKeyedCategory> {
        let pc = &settings.pc_engine;
        let maintenance_available =
            PcEngineMaintenanceService::from_environment().is_available();
        let mut categories = Vec::new();
        for (key, label) in PC_CATEGORIES {
            let mut controls = Vec::new();
            let summary = match key {
                "general" => {
                    controls.push(editable_row(
                        "launch_path",
                        "启动文件",
                        &pc.launch_path,
                        "尚未指定，由游戏包入口决定",
                        false,
                        true,
                    ));
                    controls.push(self.dropdown_row_choices(
                        "pc.language",
                        "settings.field.pc.language",
                        "语言环境",
                        "",
                        &pc.language,
                        true,
                        row_width,
                        theme,
                        font,
                        reduce_motion,
                        vec![
                            ("system".into(), "跟随系统".into()),
                            ("zh_CN".into(), "简体中文".into()),
                            ("ja_JP".into(), "日本語".into()),
                            ("en_US".into(), "English".into()),
                        ],
                    ));
                    controls.push(editable_row(
                        "environment",
                        "环境变量",
                        &pc.environment,
                        "每行 KEY=VALUE",
                        true,
                        true,
                    ));
                    controls.push(editable_row(
                        "launch_arguments",
                        "启动参数",
                        &pc.launch_arguments,
                        "没有额外参数",
                        false,
                        true,
                    ));
                    controls.push(unsupported_row(
                        "pc.general.soft-keyboard",
                        "允许软键盘",
                        "当前 Wine 宿主没有可靠的自动输入法调用接口；运行时可使用真实虚拟键位",
                    ));
                    controls.push(unsupported_row(
                        "pc.general.auto-fullscreen",
                        "自动全屏",
                        "当前 Android Wine 路径固定使用沉浸式全屏；不提供无效开关",
                    ));
                    controls.push(toggle(
                        "pc.auto_orientation",
                        "自动横竖屏",
                        "按游戏窗口宽高自动选择方向",
                        None,
                        pc.auto_orientation,
                    ));
                    controls.push(unsupported_row(
                        "pc.general.run-executable",
                        "运行启动文件",
                        "当前宿主没有提供直接运行接口，不会伪造成功",
                    ));
                    if pc.launch_path.is_empty() {
                        "使用游戏包入口".into()
                    } else {
                        pc.launch_path.clone()
                    }
                }
                "container" => {
                    controls.push(unsupported_row(
                        "pc.container.name",
                        "容器名称",
                        "当前运行后端只有一个 app-private prefix，尚未实现多容器切换",
                    ));
                    controls.push(self.dropdown_row_choices(
                        "pc.resolution",
                        "settings.field.pc.resolution",
                        "屏幕分辨率",
                        "",
                        &pc.resolution_value(),
                        true,
                        row_width,
                        theme,
                        font,
                        reduce_motion,
                        vec![
                            ("960x540".into(), "960 × 540".into()),
                            ("1280x720".into(), "1280 × 720".into()),
                            ("1600x900".into(), "1600 × 900".into()),
                            ("1920x1080".into(), "1920 × 1080".into()),
                            ("2560x1440".into(), "2560 × 1440".into()),
                        ],
                    ));
                    for (id, title, reason) in [
                        (
                            "dpi",
                            "DPI",
                            "运行时悬浮菜单会按设备 DPI 自适应；Wine 逻辑 DPI 尚无可靠启动后端",
                        ),
                        (
                            "windows",
                            "Windows 版本",
                            "尚未接通 winecfg/注册表事务，不会只保存一个无效版本值",
                        ),
                        (
                            "wm",
                            "窗口管理器",
                            "当前已验证路径固定为 Android 原生窗口 + 隐藏 Wine 桌面",
                        ),
                        (
                            "virtual-desktop",
                            "虚拟桌面",
                            "当前宿主只使用为游戏服务的隐藏桌面；没有可验证的可见桌面入口",
                        ),
                        ("enter-desktop", "进入虚拟桌面", "当前宿主未开放桌面入口"),
                    ] {
                        controls.push(unsupported_row(
                            &format!("pc.container.{id}"),
                            title,
                            reason,
                        ));
                    }
                    pc.resolution_label()
                }
                "graphics" => {
                    for (id, title, reason) in [
                        (
                            "gpu-driver",
                            "GPU 驱动",
                            "固定使用 WineAndroid 与设备系统图形栈；当前没有可切换的 Turnip、VirGL、ANGLE 或软件驱动载荷",
                        ),
                        (
                            "gpu-vendor",
                            "GPU 厂商伪装",
                            "当前 WineD3D 后端没有安全的设备伪装消费者",
                        ),
                        (
                            "gpu-device",
                            "GPU 设备 ID",
                            "当前渲染后端不接受设备 ID 覆盖，避免伪装为已应用",
                        ),
                    ] {
                        controls.push(unsupported_row(&format!("pc.graphics.{id}"), title, reason));
                    }
                    controls.push(self.dropdown_row_choices(
                        "pc.directx",
                        "settings.field.pc.directx",
                        "DirectX 路径",
                        "",
                        &pc.direct_x_mode,
                        true,
                        row_width,
                        theme,
                        font,
                        reduce_motion,
                        vec![
                            ("wined3d".into(), "WineD3D / OpenGL".into()),
                            ("dxvk".into(), "DXVK / Vulkan".into()),
                            ("vkd3d".into(), "VKD3D-Proton / Vulkan".into()),
                        ],
                    ));
                    if pc.direct_x_mode == "dxvk" {
                        controls.push(self.dropdown_row_choices(
                            "pc.dxvk_version",
                            "settings.field.pc.dxvk_version",
                            "DXVK 版本",
                            "",
                            &pc.dxvk_version,
                            true,
                            row_width,
                            theme,
                            font,
                            reduce_motion,
                            vec![
                                ("default".into(), "随包默认版本".into()),
                                ("2.6.2".into(), "DXVK 2.6.2".into()),
                                ("3.0.1".into(), "DXVK 3.0.1".into()),
                            ],
                        ));
                    } else {
                        controls.push(unsupported_row(
                            "pc.graphics.dxvk",
                            "DXVK 版本",
                            "仅在 DirectX 路径选择 DXVK 时生效",
                        ));
                    }
                    if pc.direct_x_mode == "vkd3d" {
                        controls.push(self.dropdown_row_choices(
                            "pc.vkd3d_version",
                            "settings.field.pc.vkd3d_version",
                            "VKD3D 版本",
                            "",
                            &pc.vkd3d_version,
                            true,
                            row_width,
                            theme,
                            font,
                            reduce_motion,
                            vec![
                                ("default".into(), "随包默认版本".into()),
                                ("2.14.1".into(), "VKD3D-Proton 2.14.1".into()),
                                ("3.0.1".into(), "VKD3D-Proton 3.0.1".into()),
                            ],
                        ));
                    } else {
                        controls.push(unsupported_row(
                            "pc.graphics.vkd3d",
                            "VKD3D 版本",
                            "仅在 DirectX 路径选择 VKD3D-Proton 时生效",
                        ));
                    }
                    controls.push(unsupported_row(
                        "pc.graphics.vram",
                        "显存容量",
                        "尚未接通 Wine 注册表显存覆盖；由运行时真实驱动报告",
                    ));
                    controls.push(unsupported_row(
                        "pc.graphics.mangohud",
                        "MangoHUD 性能指标",
                        "当前包未提供 MangoHUD 载荷；可使用游戏悬浮菜单的真实进程 HUD",
                    ));
                    if matches!(pc.direct_x_mode.as_str(), "dxvk" | "vkd3d") {
                        controls.push(self.dropdown_row_choices(
                            "pc.fps",
                            "settings.field.pc.fps",
                            "帧率限制",
                            "",
                            &pc.effective_fps_limit().to_string(),
                            true,
                            row_width,
                            theme,
                            font,
                            reduce_motion,
                            vec![
                                ("0".into(), "不限制".into()),
                                ("30".into(), "30 FPS".into()),
                                ("60".into(), "60 FPS".into()),
                                ("90".into(), "90 FPS".into()),
                                ("120".into(), "120 FPS".into()),
                                ("144".into(), "144 FPS".into()),
                            ],
                        ));
                    } else {
                        controls.push(unsupported_row("pc.graphics.fps", "帧率限制", "WineD3D 当前只能提示显示刷新率；真实 DXVK_FRAME_RATE/VKD3D_FRAME_RATE 限制仅对 DXVK/VKD3D 可用"));
                    }
                    for (id, title, reason) in [
                        (
                            "hdr",
                            "HDR 色调映射",
                            "请在游戏悬浮菜单中即时启用真实画面效果；此页不保存无消费者值",
                        ),
                        (
                            "crt",
                            "CRT 显示效果",
                            "请在游戏悬浮菜单中即时启用真实扫描线层；此页不保存无消费者值",
                        ),
                        (
                            "upscale",
                            "超分辨率",
                            "由上一级“超分”共享运行设置管理；支持 PixelCopy 最近邻、双线性与 API 33+ 3x3 锐化",
                        ),
                        (
                            "sharpness",
                            "清晰度",
                            "由上一级“超分”页保存 3x3 锐化强度，并传入 Native Wine 运行时",
                        ),
                        (
                            "interpolation",
                            "插帧策略",
                            "由上一级“多方案插帧”页管理真实前后帧 alpha 混合；不冒充光流或模型插帧",
                        ),
                    ] {
                        controls.push(unsupported_row(&format!("pc.graphics.{id}"), title, reason));
                    }
                    pc.performance_summary()
                }
                "compatibility" => {
                    for (id, title, reason) in [
                        (
                            "layer",
                            "兼容层",
                            "当前包仅提供已校验的原生 Wine 11 路径，未提供 Staging/Proton 载荷",
                        ),
                        (
                            "translator",
                            "CPU 转译器",
                            "当前仅支持包内同 ABI 原生路径；Box64/Box86/FEX 载荷未随包提供",
                        ),
                        (
                            "parameters",
                            "转译器参数",
                            "当前包未提供 Box/FEX 转译载荷，参数入口已禁用",
                        ),
                        (
                            "dinput",
                            "DInput DLL 顺序",
                            "当前宿主未实现事务化 DLL override，使用 Wine 内置稳定顺序",
                        ),
                        (
                            "skip-videos",
                            "跳过不兼容视频",
                            "没有通用且安全的视频跳过后端，不会用配置值伪装成功",
                        ),
                        (
                            "audio",
                            "音频驱动",
                            "Wine Android 驱动由当前构件固定选择；Pulse/ALSA 未随包提供",
                        ),
                        (
                            "cores",
                            "CPU 核心限制",
                            "当前 Android 宿主未提供可靠的进程亲和性后端；系统调度保持自动",
                        ),
                    ] {
                        controls.push(unsupported_row(
                            &format!("pc.compatibility.{id}"),
                            title,
                            reason,
                        ));
                    }
                    "wine-11.11 · auto".into()
                }
                "backup" => {
                    controls.push(unsupported_row(
                        "pc.backup.auto",
                        "自动容器备份",
                        "当前没有后台调度器；请使用下方真实的立即备份与恢复操作",
                    ));
                    controls.push(editable_row(
                        "backup_path",
                        "备份目录",
                        &pc.backup_path,
                        "使用应用默认备份目录",
                        false,
                        maintenance_available,
                    ));
                    controls.push(settings_info_row(
                        AppConsistentSize::default(),
                        "pc.backup.last",
                        "上次备份",
                        Some(pc.last_backup_iso.as_deref().unwrap_or("尚无实际备份记录")),
                        None,
                        Some(MaterialIcon::History),
                    ));
                    controls.push(action_row(
                        "pc.backup.now",
                        "立即备份 Wine 容器",
                        "保存注册表、虚拟 C 盘与游戏存档；跳过外部盘符链接",
                        MaterialIcon::ArchiveOutlined,
                        maintenance_available,
                        "当前宿主没有 Android Wine 容器",
                        false,
                    ));
                    controls.push(action_row(
                        "pc.backup.restore",
                        "从备份恢复 Wine 容器",
                        "选择 ZIP 或 prefix 目录；校验通过后事务替换，拒绝路径穿越",
                        MaterialIcon::SettingsBackupRestore,
                        maintenance_available,
                        "当前宿主没有 Android Wine 容器恢复后端",
                        false,
                    ));
                    if let Some(message) = &self.pc_message {
                        controls.push(supporting("pc.backup.message", message));
                    }
                    if maintenance_available {
                        "手动备份与事务恢复".into()
                    } else {
                        "当前宿主不可用".into()
                    }
                }
                "components" => {
                    let busy = self.pc_component_busy || self.pc_components_loading;
                    if self.pc_components_loading {
                        controls.push(settings_info_row(
                            AppConsistentSize::default(),
                            "pc.components.loading",
                            "正在校验随包组件与容器文件",
                            None,
                            None,
                            Some(MaterialIcon::HourglassEmptyRounded),
                        ));
                    }
                    if let Some(error) = self.pc_component_error.as_deref() {
                        controls.push(action_row_label(
                            "pc.components.retry",
                            "组件校验失败",
                            error,
                            MaterialIcon::ErrorOutline,
                            "重试",
                            !self.pc_components_loading,
                            "",
                            false,
                        ));
                    }
                    if let Some(message) = &self.pc_message {
                        controls.push(supporting("pc.components.message", message));
                    }
                    for (id, title, description) in PC_RUNTIME_COMPONENTS {
                        let status = self.pc_component_statuses.get(id);
                        let state_label = match status {
                            None => "尚未校验",
                            Some(status) if status.installed => "已校验安装",
                            Some(status) if status.installable => "随包可安装",
                            _ => "不可用",
                        };
                        let installed = status.is_some_and(|status| status.installed);
                        let can_install =
                            status.is_some_and(|status| status.installable) && !busy;
                        let can_remove = status.is_some_and(|status| status.removable) && !busy;
                        let detail = status
                            .map(|status| status.detail.as_str())
                            .unwrap_or("正在等待真实组件清单校验");
                        let subtitle = format!("{description} · {state_label}\n{detail}");
                        let icon = if installed {
                            MaterialIcon::VerifiedOutlined
                        } else if status.is_some_and(|status| status.available) {
                            MaterialIcon::Inventory2Outlined
                        } else {
                            MaterialIcon::BlockOutlined
                        };
                        let action_label = if installed { "移除" } else { "安装" };
                        controls.push(component_action_row(
                            &format!("pc.components.{id}"),
                            title,
                            &subtitle,
                            icon,
                            action_label,
                            can_install || can_remove,
                        ));
                    }
                    controls.push(settings_info_row(
                        AppConsistentSize::default(),
                        "pc.components.verified",
                        "真实组件状态",
                        Some("仅随包资产与容器目标 SHA-256 校验一致才显示已安装；未提供的组件不可操作"),
                        None,
                        Some(MaterialIcon::VerifiedUserOutlined),
                    ));
                    let installed = self
                        .pc_component_statuses
                        .values()
                        .filter(|status| status.installed)
                        .count();
                    let available = self
                        .pc_component_statuses
                        .values()
                        .filter(|status| status.installable)
                        .count();
                    format!("{installed} 个已校验 · {available} 个可安装")
                }
                "developer" => {
                    controls.push(unsupported_row(
                        "pc.developer.log-server",
                        "日志服务器",
                        "未内置网络日志服务，入口已禁用；下方 WINEDEBUG 仍会真实写入 Wine 日志",
                    ));
                    controls.push(editable_row(
                        "wine_debug_channels",
                        "WINEDEBUG 通道",
                        &pc.wine_debug_channels,
                        "-all 或 +relay,+seh",
                        false,
                        true,
                    ));
                    controls.push(unsupported_row(
                        "pc.developer.performance-hint",
                        "性能提示",
                        "relay 等高频调试通道会显著降低游戏性能，仅排错时启用",
                    ));
                    "发布默认".into()
                }
                "recommended" => {
                    for (id, title, description) in [
                        ("balanced", "均衡", "兼顾兼容性、耗电与延迟"),
                        ("compatibility", "兼容优先", "保守图形路径与完整兼容组件"),
                        ("performance", "性能优先", "降低队列延迟并提高帧率上限"),
                        ("battery_saver", "省电", "限制帧率与 CPU 核心数"),
                    ] {
                        controls.push(
                            AppSettingsTile::new(title)
                                .subtitle(description)
                                .icon(if pc.preset == id {
                                    MaterialIcon::RadioButtonChecked
                                } else {
                                    MaterialIcon::RadioButtonUnchecked
                                })
                                .radio(&format!("pc.preset.{id}"), pc.preset == id),
                        );
                    }
                    controls.push(unsupported_row(
                        "pc.recommended.note",
                        "方案会修改实际参数",
                        "应用后仍可逐项调整；缺少载荷的 DXVK/VKD3D 不会被伪装成可用",
                    ));
                    "方案会修改实际参数".into()
                }
                "assets" => {
                    match &self.pc_catalog {
                        None => {
                            let reason = self
                                .pc_catalog_error
                                .as_deref()
                                .unwrap_or("正在读取 PC 引擎清单");
                            controls.push(action_row_label(
                                "pc.assets.catalog",
                                "无法读取 PC 引擎清单",
                                reason,
                                MaterialIcon::ErrorOutline,
                                "重试",
                                !self.pc_components_loading,
                                "",
                                false,
                            ));
                        }
                        Some(catalog) => {
                            for entry in &catalog.entries {
                                let subtitle = format!("{}\n{}", entry.label, entry.detail);
                                let trailing = format!(
                                    "{} · {}\n{}",
                                    entry.state.label(),
                                    entry.size_label(),
                                    entry.version
                                );
                                let icon = match entry.state {
                                    PcEngineAssetState::Ready => MaterialIcon::CheckCircleOutline,
                                    PcEngineAssetState::ProofRequired => {
                                        MaterialIcon::FactCheckOutlined
                                    }
                                    PcEngineAssetState::ManifestOnly => {
                                        MaterialIcon::DescriptionOutlined
                                    }
                                    PcEngineAssetState::Missing => MaterialIcon::ErrorOutline,
                                };
                                controls.push(settings_info_row(
                                    AppConsistentSize::default(),
                                    &format!("pc.assets.{}", entry.id),
                                    &entry.category,
                                    Some(&subtitle),
                                    Some(&trailing),
                                    Some(icon),
                                ));
                            }
                            let verified = if catalog.runnable_abis.is_empty() {
                                "无".to_owned()
                            } else {
                                catalog.runnable_abis.join(", ")
                            };
                            let generated_subtitle = format!(
                                "ABI {} · 已验证 ABI：{}",
                                catalog.selected_abi, verified
                            );
                            controls.push(settings_info_row(
                                AppConsistentSize::default(),
                                "pc.assets.generated",
                                &format!("清单生成时间：{}", catalog.generated_at),
                                Some(&generated_subtitle),
                                None,
                                Some(MaterialIcon::Fingerprint),
                            ));
                        }
                    }
                    controls.push(wine_file_manager_row(
                        crate::pc_engine_file_service::PcEngineFileService::from_environment()
                            .is_available(),
                    ));
                    controls.push(action_row(
                        "pc.assets.clear",
                        "清除 Wine 容器数据",
                        "删除虚拟 C 盘与注册表；保留已配置引擎，下一次启动会重建容器",
                        MaterialIcon::DeleteForeverOutlined,
                        maintenance_available,
                        "当前宿主没有 Android Wine 容器，入口已禁用",
                        true,
                    ));
                    if let Some(message) = &self.pc_message {
                        controls.push(supporting("pc.assets.message", message));
                    }
                    match &self.pc_catalog {
                        None => "清单不可用".into(),
                        Some(catalog) => {
                            if catalog.has_verified_runtime() {
                                format!("{} 已验证", catalog.selected_abi)
                            } else {
                                format!("{} 待验证", catalog.selected_abi)
                            }
                        }
                    }
                }
                _ => String::new(),
            };
            let description = match key {
                "general" => "启动文件、语言、环境变量与输入",
                "container" => "分辨率、DPI、系统版本与窗口管理",
                "graphics" => "GPU、DirectX、帧率与画质增强",
                "compatibility" => "Wine、CPU 转译、输入与音频",
                "backup" => "容器数据与存档备份",
                "components" => "Mono、Gecko、字体与游戏运行库",
                "developer" => "日志服务与 Wine 调试通道",
                "recommended" => "均衡、兼容、性能与省电预设",
                "assets" => "显示构件载荷与真实验证状态",
                _ => "",
            };
            let mut children = vec![supporting(
                &format!("pc.{key}.summary"),
                &format!("{description}\n{summary}"),
            )];
            children.extend(controls);
            categories.push(AppSettingsKeyedCategory::new(
                key,
                AppSettingsCategory {
                    label: label.into(),
                    sections: vec![AppSettingsSection::new(label, children)],
                },
            ));
        }
        categories
    }

    pub fn mount_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        match &self.dialog_kind {
            Some(SettingsDialog::Restore) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "settings.restore",
                AppSettingsPage::RESTORE_TITLE,
                RESTORE_EXPLANATION,
                &[
                    ("settings.restore.cancel", "取消", ColorRole::Primary),
                    (
                        "settings.restore.confirm",
                        "恢复默认",
                        ColorRole::Error,
                    ),
                ],
            ),
            Some(SettingsDialog::RestorePcEngine) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "settings.restore",
                AppSettingsPage::RESTORE_TITLE,
                PC_RESTORE_EXPLANATION,
                &[
                    ("settings.restore.cancel", "取消", ColorRole::Primary),
                    (
                        "settings.restore.confirm",
                        "恢复默认",
                        ColorRole::Error,
                    ),
                ],
            ),
            Some(SettingsDialog::ConfirmClearContainer) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "pc.clear",
                "清除 Wine 容器数据？",
                "将删除虚拟 C 盘、注册表及其中的存档。已配置的 Wine 引擎不会删除。",
                &[
                    ("pc.clear.cancel", "取消", ColorRole::Primary),
                    ("pc.clear.confirm", "清除", ColorRole::Error),
                ],
            ),
            Some(SettingsDialog::ChooseRestoreSource) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "pc.restore.source",
                "选择恢复来源",
                "ZIP 必须包含顶层 prefix/；目录必须包含 drive_c 与 Wine 注册表。",
                &[
                    ("pc.restore.cancel", "取消", ColorRole::Primary),
                    (
                        "pc.restore.pick_directory",
                        "选择目录",
                        ColorRole::Primary,
                    ),
                    ("pc.restore.pick_zip", "选择 ZIP", ColorRole::Primary),
                ],
            ),
            Some(SettingsDialog::ConfirmRestoreContainer { source }) => {
                let explanation = format!(
                    "来源：{source}\n\n恢复会先完整校验并写入临时目录，再事务替换当前 prefix。失败会回滚，不会覆盖工作区或容器外文件。"
                );
                self.mount_message_dialog(
                    host,
                    width,
                    height,
                    theme,
                    font,
                    "pc.restore.confirm-dialog",
                    "恢复并替换当前 Wine 容器？",
                    &explanation,
                    &[
                        ("pc.restore.cancel", "取消", ColorRole::Primary),
                        ("pc.restore.confirm", "确认恢复", ColorRole::Primary),
                    ],
                )
            }
            Some(SettingsDialog::ConfirmRemoveComponent { id }) => {
                let title = format!("移除 {}？", pc_component_label(id));
                self.mount_message_dialog(
                    host,
                    width,
                    height,
                    theme,
                    font,
                    "pc.component.remove",
                    &title,
                    "只会删除清单拥有且 SHA-256 仍一致的文件；修改过的文件会保留并报错。",
                    &[
                        ("pc.component.cancel", "取消", ColorRole::Primary),
                        ("pc.component.confirm", "移除", ColorRole::Error),
                    ],
                )
            }
            Some(SettingsDialog::EditProfile { draft }) => {
                self.mount_profile_dialog(host, width, height, theme, font, draft)
            }
            Some(SettingsDialog::DeleteProfile { name, error, .. }) => {
                self.mount_delete_dialog(host, width, height, theme, font, name, error.as_deref())
            }
            None => host,
        }
    }

    fn mount_message_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        dialog_key: &str,
        title_text: &str,
        body_text: &str,
        buttons: &[(&str, &str, ColorRole)],
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(360.0, 0.0), f64::from(width))
        else {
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
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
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
        let body_height = measure_styled(
            font,
            theme,
            body_text,
            13.0,
            content_width,
            Some(body_format),
        )
        .height
        .max(18.0);
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from(body_height),
            actions_height: 32.0,
        };
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            measure_styled(font, theme, caption, 13.0, None, Some(format)).width + 20.0
        };
        let actions: Vec<AppDialogAction> = buttons
            .iter()
            .map(|(key, label, color)| {
                let width = action_width(label, font);
                AppDialogAction {
                    view: dialog_action(key, label, *color, width),
                    width,
                }
            })
            .collect();
        let intrinsic = DrawSize::new(
            360.0,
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
        let title = text(
            &format!("{dialog_key}.title"),
            title_text,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(title_format);
        let explanation = text(
            &format!("{dialog_key}.explanation"),
            body_text,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let child = dialog.view(
            dialog_key,
            body_size,
            metrics,
            None,
            title,
            explanation,
            actions,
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

    fn mount_profile_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        draft: &ProfileDraft,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(520.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = (probe.body.width() - 48.0).max(200.0) as f32;
        let title_format = TextFormat {
            weight: 600.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            measure_styled(font, theme, caption, 13.0, None, Some(format)).width + 20.0
        };
        let cancel_width = action_width("取消", font);
        let save_width = action_width("保存", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.save",
                    "保存",
                    ColorRole::Primary,
                    save_width,
                ),
                width: save_width,
            },
        ];
        let mut fields: Vec<View> = vec![
            input(
                "translation.profile.name",
                "名称",
                &draft.name,
                "请输入名称",
                false,
            ),
            chip_choice(
                "translation.profile.provider",
                &draft.provider,
                &[
                    ("openai-compatible", "OpenAI 兼容"),
                    ("luna-http", "LunaTranslator 本地服务"),
                ],
                font,
            ),
            supporting("translation.profile.ocr-helper", "文字识别方式"),
            chip_choice(
                "translation.profile.ocr",
                &draft.ocr_mode,
                &[
                    ("remote-provider", "服务端 OCR / 视觉模型"),
                    ("on-device", "本机离线 OCR"),
                ],
                font,
            ),
            input(
                "translation.profile.endpoint",
                if draft.provider == "luna-http" {
                    "Luna 服务地址"
                } else {
                    "API 地址"
                },
                &draft.endpoint,
                if draft.provider == "luna-http" {
                    "http://127.0.0.1:"
                } else {
                    "https://api.example.com/v1"
                },
                false,
            ),
        ];
        if draft.provider == "openai-compatible" {
            fields.push(input(
                "translation.profile.model",
                "模型",
                &draft.model,
                "请输入模型名称",
                false,
            ));
            fields.push(input(
                "translation.profile.credential",
                "API 凭据",
                &draft.credential,
                if draft.credential_stored {
                    "已保存；留空保持不变"
                } else {
                    "输入后保存"
                },
                false,
            ));
        } else {
            if draft.ocr_mode == "remote-provider" {
                fields.push(input(
                    "translation.profile.luna_ocr_id",
                    "OCR ID（可选）",
                    &draft.luna_ocr_id,
                    "",
                    false,
                ));
            }
            fields.push(input(
                "translation.profile.luna_translator_id",
                "翻译器 ID（可选）",
                &draft.luna_translator_id,
                "",
                false,
            ));
        }
        let language_row = View::group(
            "translation.profile.languages",
            [
                input(
                    "translation.profile.source_language",
                    "源语言",
                    &draft.source_language,
                    "auto",
                    false,
                )
                .with_layout(Layout {
                    grow: 1.0,
                    width: None,
                    ..Layout::default()
                }),
                input(
                    "translation.profile.target_language",
                    "目标语言",
                    &draft.target_language,
                    "简体中文",
                    false,
                )
                .with_layout(Layout {
                    grow: 1.0,
                    width: None,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 12.0,
            width: Some(content_width),
            ..Layout::default()
        });
        fields.push(language_row);
        let mut content_height = 500.0;
        if draft.provider == "openai-compatible" && draft.ocr_mode == "remote-provider" {
            fields.push(input(
                "translation.profile.system_prompt",
                "系统提示词",
                &draft.system_prompt,
                "",
                true,
            ));
            content_height += 112.0;
        }
        if let Some(error) = &draft.error {
            fields.push(text(
                "translation.profile.error",
                error,
                13.0,
                ColorRole::Error,
                false,
            ));
            content_height += 24.0;
        }
        let content = View::group("translation.profile.form", fields).with_layout(Layout {
            width: Some(content_width),
            gap: 12.0,
            stretch_children: true,
            ..Layout::default()
        });
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height,
            actions_height: 32.0,
        };
        let intrinsic = DrawSize::new(
            520.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let title_text = if draft.editing {
            "编辑 API"
        } else {
            "添加 API"
        };
        let dialog = AppMaterialDialog {
            semantic_title: title_text.into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "translation.profile.title",
            title_text,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(title_format);
        let child = dialog.view(
            "translation.profile.dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        modal.mount_at_width(
            "translation.profile.dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    fn mount_delete_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        name: &str,
        error: Option<&str>,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(360.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = Some((probe.body.width() - 48.0).max(0.0) as f32);
        let body_text = format!("“{name}”及其本机凭据将被删除。");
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
            content_width,
            Some(body_format),
        )
        .height
        .max(18.0);
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            measure_styled(font, theme, caption, 13.0, None, Some(format)).width + 20.0
        };
        let cancel_width = action_width("取消", font);
        let delete_width = action_width("删除", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.confirm_cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.confirm_delete",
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
            content_height: f64::from(body_height) + if error.is_some() { 22.0 } else { 0.0 },
            actions_height: 32.0,
        };
        let intrinsic = DrawSize::new(
            360.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body = text(
            "translation.profile.delete-body",
            &body_text,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let content = if let Some(error) = error {
            View::group(
                "translation.profile.delete-content",
                [
                    body,
                    text(
                        "translation.profile.delete-error",
                        error,
                        13.0,
                        ColorRole::Error,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                gap: 6.0,
                ..Layout::default()
            })
        } else {
            body
        };
        let dialog = AppMaterialDialog {
            semantic_title: "删除 API 配置？".into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "translation.profile.delete-title",
            "删除 API 配置？",
            20.0,
            ColorRole::OnSurface,
            true,
        );
        let child = dialog.view(
            "translation.profile.delete-dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        modal.mount_at_width(
            "translation.profile.delete-dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    pub fn mount_overlay(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut overlays = Vec::new();
        for state in self.dropdowns.values_mut() {
            if !state.menu.overlay_visible() {
                continue;
            }
            let mut options = DropdownUiOptions::new(&state.base, state.trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &state.item_ids;
            options.text_format = Some(dropdown_text_format());
            let mut measure = |label: &str, mut style: TextStyle| {
                style.size = theme.text_dp(style.size);
                let metrics = font.measure_styled_text(label, style);
                DrawSize::new(f64::from(metrics.width) * 1.35, f64::from(metrics.height))
            };
            if let Some(overlay) =
                state
                    .menu
                    .overlay_view_styled(options, &DropdownUiContent::default(), &mut measure)
            {
                overlays.push(overlay);
            }
        }
        if overlays.is_empty() {
            return host;
        }
        let mut children = vec![host];
        children.extend(overlays);
        View::group("settings.overlay-root", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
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
            let next = Rect::new(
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

    fn dispatch_dropdown(
        &mut self,
        command: &Command,
        settings: &mut AppSettings,
        reduce_motion: bool,
    ) -> bool {
        let fields: Vec<String> = self.dropdowns.keys().cloned().collect();
        for field in fields {
            let viewport = self.viewport;
            let dispatch = {
                let Some(state) = self.dropdowns.get_mut(&field) else {
                    continue;
                };
                let mut options = DropdownUiOptions::new(&state.base, state.trigger, viewport);
                options.reduced_motion = reduce_motion;
                options.item_ids = &state.item_ids;
                options.text_format = Some(dropdown_text_format());
                state.menu.handle_command(options, command)
            };
            if dispatch.handled {
                if let Some(DropdownOutput::Selected(value)) = dispatch.output {
                    settings_model::apply_string(settings, &field, value);
                }
                return true;
            }
        }
        false
    }

    fn categories(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<AppSettingsKeyedCategory> {
        let mut categories = Vec::new();
        for (key, label) in CATEGORIES {
            let children = match key {
                "appearance" => self.appearance(settings, row_width, theme, font, reduce_motion),
                "display" => self.display(settings, row_width, theme, font, reduce_motion),
                "performance" => self.performance(settings, row_width, theme, font, reduce_motion),
                "upscaling" => self.upscaling(settings, row_width, theme, font, reduce_motion),
                "frameInterpolation" => {
                    self.interpolation(settings, row_width, theme, font, reduce_motion)
                }
                "floatingMenu" => {
                    self.floating_menu(settings, row_width, theme, font, reduce_motion)
                }
                "screenTranslation" => {
                    self.translation(settings, row_width, theme, font, reduce_motion)
                }
                "virtualControls" => {
                    self.virtual_controls(settings, row_width, theme, font, reduce_motion)
                }
                "touch" => self.touch(settings, row_width, theme, font, reduce_motion),
                "wine" => self.wine(settings, row_width, theme, font, reduce_motion),
                "pcEngine" => vec![
                    AppSettingsTile::new("打开 PC 引擎设置")
                        .subtitle(
                            "启动、容器、GPU、DirectX、兼容性、备份、运行组件、开发者与推荐方案",
                        )
                        .icon(MaterialIcon::DeveloperBoard)
                        .open("settings.pc-engine.open", "打开"),
                    settings_info_row(
                        AppConsistentSize::default(),
                        "settings.pc-engine.manifest-note",
                        "引擎文件状态以构件清单为准",
                        Some("缺少 DXVK、VKD3D 或启动证明时明确显示未安装/待验证，不伪装可用"),
                        None,
                        Some(MaterialIcon::VerifiedOutlined),
                    ),
                ],
                _ => Vec::new(),
            };
            let mut section_children = vec![supporting(
                &format!("settings.{key}.summary"),
                &self.summary(key, settings),
            )];
            section_children.extend(children);
            categories.push(AppSettingsKeyedCategory::new(
                key,
                AppSettingsCategory {
                    label: label.into(),
                    sections: vec![AppSettingsSection::new(label, section_children)],
                },
            ));
        }
        categories
    }

    fn summary(&self, key: &str, settings: &AppSettings) -> String {
        match key {
            "appearance" => {
                let preset = settings_model::label(
                    settings_model::dropdown_options("color_preset"),
                    &settings.color_preset,
                );
                let motion = if settings.reduce_motion {
                    "减少动画"
                } else {
                    "动画开启"
                };
                let acrylic = if settings.windows_acrylic_enabled {
                    "Desktop Acrylic 偏好已保存"
                } else {
                    "普通窗口背景"
                };
                format!("{preset} · {motion} · {acrylic}")
            }
            "display" => format!(
                "{} · {}",
                if settings.auto_landscape_enabled {
                    "自动横屏"
                } else {
                    "跟随系统"
                },
                settings_model::label(
                    settings_model::dropdown_options("display.renderer"),
                    &settings.client_renderer,
                )
            ),
            "performance" => format!(
                "{} · {}",
                settings.fps_limit_label(),
                settings.performance_label()
            ),
            "upscaling" => settings_model::label(
                settings_model::dropdown_options("upscale.mode"),
                &settings.upscale_mode,
            )
            .into(),
            "frameInterpolation" => settings_model::label(
                settings_model::dropdown_options("interpolation.mode"),
                &settings.frame_interpolation_mode,
            )
            .into(),
            "floatingMenu" => settings.floating_ball_label(),
            "screenTranslation" => "OpenAI 兼容 API · LunaTranslator 本地服务".into(),
            "virtualControls" => settings.virtual_controls_label(),
            "touch" => settings.touch_label(),
            "wine" => format!(
                "Native Wine 11 / WineAndroid 系统图形栈 · {}",
                settings_model::label(
                    settings_model::dropdown_options("wine.directx"),
                    &settings.wine_direct_x_mode,
                )
            ),
            "pcEngine" => "容器、图形、兼容组件与引擎文件".into(),
            _ => String::new(),
        }
    }

    fn appearance(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        let mut rows = vec![color_preset_row(settings, row_width, font)];
        rows.push(AppSettingsTile::new("界面文字缩放").slider_with_label(
            "settings.text_scale",
            settings.text_scale,
            0.85,
            1.5,
            0.05,
            format!("{:.0}%", settings.text_scale * 100.0),
        ));
        rows.push(toggle(
            "appearance.follow_system_theme",
            "跟随系统主题",
            "系统切换时自动同步明暗色；关闭后使用浅色主题。",
            Some(MaterialIcon::BrightnessAutoRounded),
            settings.follow_system_theme,
        ));
        rows.push(toggle(
            "appearance.reduce_motion",
            "减少动画",
            if settings.reduce_motion {
                "页面立即切换，文字、图标与选中状态仍会表达结果。"
            } else {
                "使用所选页面与顶层路由过渡。"
            },
            Some(MaterialIcon::MotionPhotosOffOutlined),
            settings.reduce_motion,
        ));
        rows.push(self.dropdown_row(
            "appearance.page_animation",
            "页面切换动画",
            settings.animation_subtitle(false),
            &settings.page_switch_animation_style,
            !settings.reduce_motion,
            row_width,
            theme,
            font,
            reduce_motion,
        ));
        rows.push(self.dropdown_row(
            "appearance.top_animation",
            "顶层页面动画",
            settings.animation_subtitle(true),
            &settings.top_route_animation_style,
            !settings.reduce_motion,
            row_width,
            theme,
            font,
            reduce_motion,
        ));
        rows.push(toggle(
            "appearance.acrylic",
            "Windows 亚克力背景",
            "保留偏好；当前使用 CPU 渲染表面，需窗口合成确认后才显示为已应用。",
            Some(MaterialIcon::BlurOnOutlined),
            settings.windows_acrylic_enabled,
        ));
        rows
    }

    fn display(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        let renderer = settings_model::label(
            settings_model::dropdown_options("display.renderer"),
            &settings.client_renderer,
        );
        let angle = settings_model::label(
            settings_model::dropdown_options("display.angle_backend"),
            &settings.client_angle_backend,
        );
        vec![
            toggle(
                "display.screen_adaptive",
                "屏幕自适应",
                settings.display_tuning_label(),
                None,
                settings.screen_adaptive_enabled,
            ),
            toggle(
                "display.auto_landscape",
                "自动横屏",
                format!(
                    "{renderer} / ANGLE {angle} / {}",
                    settings.fps_limit_label()
                ),
                None,
                settings.auto_landscape_enabled,
            ),
            self.dropdown_row(
                "display.renderer",
                "客户端渲染器",
                "",
                &settings.client_renderer,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "display.angle_backend",
                "ANGLE 后端",
                "",
                &settings.client_angle_backend,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.display.graphics-evidence-info",
                "客户端渲染证据",
                Some("平台能力与运行证明由实际引擎启动日志提供；本页只保存用户偏好。"),
                None,
                None,
            ),
            self.dropdown_row(
                "display.vsync",
                "VSync",
                "",
                &settings.graphics_vsync_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            toggle(
                "display.graphics_evidence",
                "图形证据导出",
                settings.keyboard_policy_label(),
                None,
                settings.graphics_evidence_export_enabled,
            ),
        ]
    }

    fn performance(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        vec![
            metrics_strip(settings),
            toggle(
                "performance.fps_limit",
                "帧率限制",
                settings.fps_limit_label(),
                None,
                settings.fps_limit_enabled,
            ),
            self.dropdown_row(
                "performance.target_fps",
                "目标 FPS",
                "",
                &settings.target_fps.to_string(),
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "performance.render_queue",
                "渲染队列",
                "",
                &settings.render_queue_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "performance.thread_policy",
                "线程策略",
                "",
                &settings.thread_policy,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "performance.cpu_affinity",
                "CPU 亲和",
                "",
                &settings.cpu_affinity_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "performance.texture_cache",
                "纹理缓存",
                "",
                &settings.texture_cache_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            toggle(
                "performance.low_latency",
                "低延迟",
                settings.performance_label(),
                None,
                settings.low_latency_mode,
            ),
            toggle(
                "performance.battery_saver",
                "省电",
                "",
                None,
                settings.battery_saver_mode,
            ),
            toggle(
                "performance.low_memory",
                "低内存模式",
                settings.performance_tuning_label(),
                None,
                settings.low_memory_mode,
            ),
            toggle(
                "performance.package_size_optimization",
                "体积优化开关",
                settings.package_size_optimization_label(),
                None,
                settings.package_size_optimization_enabled,
            ),
        ]
    }

    fn upscaling(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        vec![
            self.dropdown_row(
                "upscale.mode",
                "方案",
                "",
                &settings.upscale_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            AppSettingsTile::new("空间超分强度").slider_with_label(
                "upscale.sharpness",
                settings.upscale_sharpness_percent as f32,
                0.0,
                100.0,
                1.0,
                format!("{}%", settings.upscale_sharpness_percent),
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.upscale.info",
                "原生实时超分",
                Some(
                    "Windows 使用 D3D11 着色器；Android Wine 使用 PixelCopy，高级方案在 API 33+ 通过 AGSL 执行。每次运行都会记录输入/输出校验和与实际处理计数；不支持时直接关闭并报告原因。",
                ),
                None,
                Some(MaterialIcon::Memory),
            ),
        ]
    }

    fn interpolation(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        let enabled = settings.frame_interpolation_mode != "off";
        vec![
            self.dropdown_row(
                "interpolation.mode",
                "方案",
                "",
                &settings.frame_interpolation_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "interpolation.target_fps",
                "目标 FPS",
                "",
                &settings.frame_interpolation_target_fps.to_string(),
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            )
            .disabled(!enabled),
            self.dropdown_row(
                "interpolation.synthetic_budget",
                "合成帧预算",
                "",
                &settings.frame_interpolation_synthetic_budget.to_string(),
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            )
            .disabled(!enabled),
            self.dropdown_row(
                "interpolation.max_source_gap",
                "最大源帧间隔",
                "",
                &settings.frame_interpolation_max_source_gap.to_string(),
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            )
            .disabled(!enabled),
            self.dropdown_row(
                "interpolation.drop_late",
                "晚帧策略",
                "",
                &settings.frame_interpolation_drop_late_mode,
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.interpolation.info",
                settings_model::label(
                    settings_model::dropdown_options("interpolation.mode"),
                    &settings.frame_interpolation_mode,
                ),
                Some(
                    "帧混合、运动自适应与块运动补偿都会生成新的中间帧，并用原生合成帧计数和校验和验真；不可用平台失败关闭。RIFE 本地模型属于运行组件的离线文件插帧工具，不冒充实时驱动插帧。",
                ),
                None,
                Some(MaterialIcon::SlowMotionVideo),
            ),
        ]
    }

    fn floating_menu(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        vec![
            AppSettingsTile::new("悬浮球透明度").slider_with_label(
                "floating.opacity",
                settings.floating_ball_opacity as f32,
                0.45,
                1.0,
                0.01,
                format!("{:.2}", settings.floating_ball_opacity),
            ),
            AppSettingsTile::new("悬浮球大小").slider_with_label(
                "floating.scale",
                settings.floating_ball_scale as f32,
                0.75,
                1.35,
                0.01,
                format!("{:.2}", settings.floating_ball_scale),
            ),
            self.dropdown_row(
                "floating.dock_side",
                "功能栏位置",
                "",
                &settings.runtime_menu_dock_side,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            toggle(
                "floating.side_bar_enabled",
                "游戏内功能栏",
                settings.runtime_side_bar_label(),
                None,
                settings.runtime_side_bar_enabled,
            ),
            AppSettingsTile::new("功能栏宽度").slider_with_label(
                "floating.side_bar_width",
                settings.runtime_side_bar_width as f32,
                260.0,
                420.0,
                1.0,
                format!("{:.0}px", settings.runtime_side_bar_width),
            ),
            AppSettingsTile::new("功能栏透明度").slider_with_label(
                "floating.side_bar_opacity",
                settings.runtime_side_bar_opacity as f32,
                0.72,
                1.0,
                0.01,
                format!("{:.2}", settings.runtime_side_bar_opacity),
            ),
            self.dropdown_row(
                "floating.icon",
                "悬浮球图标",
                "",
                &settings.floating_ball_icon_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
        ]
    }

    fn translation(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        let translation = &settings.screen_translation;
        let has_profiles = !translation.profiles.is_empty();
        let interval_choices: Vec<(String, String)> = translation
            .interval_options()
            .into_iter()
            .map(|value| (value.to_string(), format!("{value} s")))
            .collect();
        let region_choices: Vec<(String, String)> = translation
            .region_options()
            .into_iter()
            .map(|value| (value.to_string(), value.to_string()))
            .collect();
        let mut rows = vec![
            AppSettingsTile::new("自动翻译")
                .subtitle("Windows 与 Android Wine 按间隔识别；相同画面不会重复请求。")
                .icon(MaterialIcon::Translate)
                .disabled(!has_profiles)
                .switch_list_tile("translation.auto", translation.auto_translate_enabled),
            self.dropdown_row_choices(
                "translation.interval",
                "settings.field.translation.interval",
                "自动翻译间隔",
                &format!("{} 秒", translation.auto_translate_interval_seconds),
                &translation.auto_translate_interval_seconds.to_string(),
                true,
                row_width,
                theme,
                font,
                reduce_motion,
                interval_choices,
            ),
            AppSettingsTile::new("覆盖原文文字")
                .subtitle("只按 OCR 的真实文字框替换原像素；没有坐标时不创建伪造字幕框。")
                .icon(MaterialIcon::LayersOutlined)
                .disabled(!has_profiles)
                .switch_list_tile(
                    "translation.replace_regions",
                    translation.replace_text_regions_enabled,
                ),
            settings_info_row(
                AppConsistentSize::default(),
                "translation.overlay-opacity",
                "原文遮盖背景",
                Some("区域替换始终使用不透明背景，确保图片中的原文字像素被完整遮盖。"),
                Some("不透明"),
                Some(MaterialIcon::OpacityOutlined),
            ),
            self.dropdown_row_choices(
                "translation.max_regions",
                "settings.field.translation.max_regions",
                "最多覆盖区域",
                "限制单帧文字框数量，避免密集 UI 误识别占满画面。",
                &translation.max_overlay_regions.to_string(),
                translation.replace_text_regions_enabled,
                row_width,
                theme,
                font,
                reduce_motion,
                region_choices,
            ),
            AppSettingsTile::new("API 配置")
                .subtitle(if has_profiles {
                    format!("{} 个配置", translation.profiles.len())
                } else {
                    "尚未添加；凭据只保存在系统安全存储。".into()
                })
                .icon(MaterialIcon::KeyOutlined)
                .open("translation.add", "添加 API"),
        ];
        if translation.profiles.is_empty() {
            rows.push(supporting(
                "translation.empty",
                "可连接 OpenAI 兼容视觉模型，或本机 LunaTranslator HTTP 服务。",
            ));
        } else {
            for profile in &translation.profiles {
                let selected = translation.active_profile_id.as_deref() == Some(&profile.id);
                rows.push(
                    AppSettingsTile::new(profile.display_name())
                        .subtitle(format!(
                            "{} · {} · {}",
                            profile.provider_label(),
                            profile.ocr_mode_label(),
                            profile.endpoint_label(),
                        ))
                        .icon(if profile.provider == "luna-http" {
                            MaterialIcon::ComputerOutlined
                        } else {
                            MaterialIcon::CloudOutlined
                        })
                        .radio(
                            &format!("translation.profile.select.{}", profile.id),
                            selected,
                        ),
                );
                rows.push(
                    View::group(
                        format!("translation.profile.actions.{}", profile.id),
                        [
                            AppExpressiveButton::new("测试", ButtonStyle::Text)
                                .icon(MaterialIcon::WifiTethering)
                                .view(&format!("translation.profile.test.{}", profile.id)),
                            AppExpressiveButton::new("编辑", ButtonStyle::Text)
                                .icon(MaterialIcon::EditOutlined)
                                .view(&format!("translation.profile.edit.{}", profile.id)),
                            AppExpressiveButton::new("删除", ButtonStyle::Text)
                                .icon(MaterialIcon::DeleteOutline)
                                .view(&format!("translation.profile.delete.{}", profile.id)),
                        ],
                    )
                    .with_layout(Layout {
                        direction: Direction::Row,
                        padding: 6.0,
                        gap: 8.0,
                        ..Layout::default()
                    }),
                );
                if let Some(status) = self.translation_tests.message(&profile.id) {
                    rows.push(supporting(
                        &format!("translation.profile.test-status.{}", profile.id),
                        status,
                    ));
                }
            }
        }
        rows
    }

    fn virtual_controls(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        let enabled = settings.virtual_controls_enabled;
        let mut rows = vec![
            AppSettingsTile::new("虚拟控制方案编辑器")
                .subtitle("打开方案列表，编辑布局、控件、手势与保存状态")
                .icon(MaterialIcon::DashboardCustomizeOutlined)
                .open("settings.virtual-controls.editor", "打开"),
            toggle(
                "virtual.enabled",
                "启用虚拟按键",
                settings.virtual_controls_label(),
                None,
                enabled,
            ),
            self.dropdown_row(
                "virtual.layout",
                "布局",
                "",
                &settings.virtual_controls_layout,
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "virtual.handedness",
                "按键侧",
                "",
                &settings.virtual_controls_handedness,
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            AppSettingsTile::new("按键透明度").slider_with_label(
                "virtual.opacity",
                settings.virtual_controls_opacity as f32,
                0.35,
                1.0,
                0.01,
                format!("{:.2}", settings.virtual_controls_opacity),
            ),
            AppSettingsTile::new("按键大小").slider_with_label(
                "virtual.scale",
                settings.virtual_controls_scale as f32,
                0.75,
                1.35,
                0.01,
                format!("{:.2}", settings.virtual_controls_scale),
            ),
            AppSettingsTile::new("安全边距").slider_with_label(
                "virtual.safe_margin",
                settings.virtual_controls_safe_margin as f32,
                8.0,
                48.0,
                1.0,
                format!("{:.0}px", settings.virtual_controls_safe_margin),
            ),
            toggle(
                "virtual.haptic",
                "按键触感",
                "",
                None,
                settings.virtual_controls_haptic_feedback_enabled,
            ),
            toggle(
                "virtual.edit_mode",
                "拖拽编辑布局",
                "运行时允许拖拽微调按键位置；关闭时锁定 Moonlight/阿西西预设",
                None,
                settings.virtual_controls_edit_mode_enabled,
            ),
            toggle(
                "virtual.combo_keys",
                "组合键层",
                "保留 A+B、Start/Menu 等组合键映射入口，平台壳只负责注入",
                None,
                settings.virtual_controls_combo_keys_enabled,
            ),
            toggle(
                "virtual.long_press",
                "长按保持",
                "按住按钮持续注入 key down，松手统一 key up，适配 Galgame 菜单与手柄动作",
                None,
                settings.virtual_controls_long_press_enabled,
            ),
            toggle(
                "virtual.rapid_fire",
                "连发层",
                "为 A/B/确认键预留连发节奏，平台不支持时 fail-fast 记录而不伪装输入",
                None,
                settings.virtual_controls_rapid_fire_enabled,
            ),
            self.dropdown_row(
                "virtual.joystick",
                "摇杆/十字键",
                "",
                &settings.virtual_controls_joystick_mode,
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            self.dropdown_row(
                "virtual.mapping",
                "键鼠/手柄映射",
                "",
                &settings.virtual_controls_key_mouse_mapping,
                enabled,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            AppSettingsTile::new("导入 / 导出配置")
                .subtitle("gamelaucher.virtual-controls.v1 · 导出到剪贴板或从剪贴板导入")
                .icon(MaterialIcon::SyncAlt)
                .open("settings.virtual-controls.export", "导出"),
            View::group(
                "settings.virtual-controls.actions",
                [View::button(
                    "settings.virtual-controls.import",
                    "导入",
                    rustui::core::ButtonStyle::Tonal,
                )],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                padding: 8.0,
                gap: 8.0,
                ..Layout::default()
            }),
        ];
        if let Some(message) = &self.message {
            rows.push(supporting("settings.virtual-controls.message", message));
        }
        rows
    }

    fn touch(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        vec![
            self.dropdown_row(
                "touch.mode",
                "触屏模式",
                "",
                &settings.touch_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.touch.description",
                settings.touch_mode_label(),
                Some(settings.touch_description()),
                None,
                Some(MaterialIcon::MouseOutlined),
            ),
            AppSettingsTile::new("触屏灵敏度").slider_with_label(
                "touch.sensitivity",
                settings.touch_sensitivity as f32,
                0.5,
                2.0,
                0.01,
                format!("{:.2}", settings.touch_sensitivity),
            ),
            AppSettingsTile::new("触屏死区").slider_with_label(
                "touch.dead_zone",
                settings.touch_dead_zone as f32,
                0.0,
                24.0,
                0.1,
                format!("{:.1}", settings.touch_dead_zone),
            ),
            toggle(
                "touch.gesture_menu",
                "边缘手势菜单",
                "",
                None,
                settings.touch_gesture_menu_enabled,
            ),
            toggle(
                "touch.haptic",
                "触屏触感",
                "",
                None,
                settings.touch_haptic_feedback_enabled,
            ),
        ]
    }

    fn wine(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<View> {
        vec![
            settings_info_row(
                AppConsistentSize::default(),
                "settings.wine.layer",
                "兼容层：Native Wine 11（当前构件）",
                Some("当前 APK 不包含可切换的 Wine Staging/Proton 载荷"),
                None,
                Some(MaterialIcon::LockOutline),
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.wine.graphics",
                "图形驱动：WineAndroid 系统图形栈（固定）",
                Some("未接入 Turnip/Zink、VirGL、Venus、ANGLE 或软件驱动切换"),
                None,
                Some(MaterialIcon::DeveloperBoard),
            ),
            self.dropdown_row(
                "wine.directx",
                "DirectX 翻译",
                "",
                &settings.wine_direct_x_mode,
                true,
                row_width,
                theme,
                font,
                reduce_motion,
            ),
            settings_info_row(
                AppConsistentSize::default(),
                "settings.wine.config",
                "Wine 配置",
                Some(&settings.wine_detail_label()),
                None,
                None,
            ),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn dropdown_row(
        &mut self,
        field: &str,
        title: &str,
        helper: &str,
        current: &str,
        enabled: bool,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let base = format!("settings.field.{field}");
        let choices: Vec<(String, String)> = settings_model::dropdown_options(field)
            .iter()
            .map(|(value, label)| ((*value).to_owned(), (*label).to_owned()))
            .collect();
        self.dropdown_row_choices(
            field,
            &base,
            title,
            helper,
            current,
            enabled,
            width,
            theme,
            font,
            reduce_motion,
            choices,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn dropdown_row_choices(
        &mut self,
        field: &str,
        base: &str,
        title: &str,
        helper: &str,
        current: &str,
        enabled: bool,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
        choices: Vec<(String, String)>,
    ) -> View {
        let items: Vec<AppDropdownItem<String>> = choices
            .into_iter()
            .map(|(value, label)| AppDropdownItem::new(value, label))
            .collect();
        let item_ids: Vec<String> = items.iter().map(|item| item.value.clone()).collect();
        let viewport = self.viewport;
        let state =
            self.dropdowns
                .entry(field.to_owned())
                .or_insert_with(|| SettingsDropdownState {
                    base: base.to_owned(),
                    menu: AppAnchoredDropdown::new(items.clone()),
                    item_ids: item_ids.clone(),
                    trigger: Rect::new(0.0, 0.0, f64::from(width), 48.0),
                });
        state.base = base.to_owned();
        state.item_ids = item_ids;
        state.menu.items = items;
        state.menu.value = Some(current.to_owned());
        state.menu.label = None;
        state.menu.placeholder = "请选择".into();
        state.menu.enabled = enabled;
        let local = Rect::new(0.0, 0.0, f64::from(width), 48.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width) * 1.35, f64::from(metrics.height))
        };
        let trigger =
            state
                .menu
                .trigger_view_styled(options, &DropdownUiContent::default(), &mut measure);
        let mut labels = vec![text(
            &format!("settings.field.{field}.title"),
            title,
            14.0,
            ColorRole::OnSurface,
            false,
        )];
        if !helper.is_empty() {
            labels.push(supporting(
                &format!("settings.field.{field}.helper"),
                helper,
            ));
        }
        View::group(
            &format!("settings.field.{field}.row"),
            [
                View::group(format!("settings.field.{field}.labels"), labels).with_layout(Layout {
                    gap: 2.0,
                    ..Layout::default()
                }),
                trigger,
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            padding: 12.0,
            gap: 6.0,
            ..Layout::default()
        })
        .disabled(!enabled)
    }
}

fn start_container_restore_picker(directory: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android_host::start_restore_picker(directory)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = directory;
        Err("当前宿主没有可用的系统文件选择器".into())
    }
}

fn poll_container_restore_picker() -> Result<Option<Option<std::path::PathBuf>>, String> {
    #[cfg(target_os = "android")]
    {
        crate::android_host::poll_restore_picker()
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(Some(None))
    }
}

fn discard_container_restore_source(source: &str) {
    #[cfg(target_os = "android")]
    {
        let _ = crate::android_host::discard_restore_source(source);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = source;
    }
}

fn pc_component_label(id: &str) -> String {
    PC_RUNTIME_COMPONENTS
        .iter()
        .find(|(known, _, _)| *known == id)
        .map(|(_, label, _)| (*label).to_owned())
        .unwrap_or_else(|| id.to_owned())
}

fn format_maintenance_size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
}

#[cfg(test)]
#[path = "settings_ui_tests.rs"]
mod tests;
