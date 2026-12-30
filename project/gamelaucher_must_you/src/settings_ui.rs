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
        Snapshot, TextFormat, View, Widget,
    },
    flutterdesign::{
        controls::{
            AppAnchoredDropdown, AppDialogAction, AppDialogViewport, AppDropdownItem,
            AppMaterialDialog, AppMaterialDialogModal, AppMaterialDialogMotion,
            AppMaterialModalEvent, DialogChildMetrics, DropdownOutput, DropdownUiContent,
            DropdownUiOptions, show_app_material_dialog_with_motion,
        },
        settings::{
            AppSettingsCategory, AppSettingsEvent, AppSettingsKeyedCategory, AppSettingsPage,
            AppSettingsPageViewOptions, AppSettingsSection,
        },
        settings_tiles::AppSettingsTile,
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
        ScreenTranslationProfile, luna_base_uri, openai_completions_uri,
    },
    settings_model,
    state::AppSettings,
};

mod appearance;
mod category_rows;
use category_rows::{
    category_toggle, info_tile, metrics_strip, slider_row, trailing_tile, translation_help,
    translation_toggle,
};
#[path = "settings_ui_helpers.rs"]
mod helpers;
use helpers::*;
#[path = "settings_dialogs.rs"]
mod dialogs;
#[path = "settings_pc_page.rs"]
mod pc_page;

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

#[cfg(windows)]
pub(crate) mod windows_acrylic;

pub struct SettingsUi {
    #[cfg(windows)]
    pub(crate) acrylic: windows_acrylic::Acrylic,
    page: AppSettingsPage,
    pc_page: AppSettingsPage,
    category_page: SettingsCategoryPage,
    category_drag: Option<SettingsCategoryDrag>,
    palette: appearance::Palette,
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
        page.use_flutter_design_content();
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
        pc_page.use_flutter_design_content();
        pc_page.title = "PC 引擎设置".into();
        pc_page.subtitle = Some("容器参数即时保存，运行组件按设备实际能力显示。".into());
        Self {
            #[cfg(windows)]
            acrylic: windows_acrylic::Acrylic::new(),
            page,
            pc_page,
            category_page: SettingsCategoryPage::Full,
            category_drag: None,
            palette: appearance::Palette::new(),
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
                    #[cfg(windows)]
                    if key == "appearance.cancel-restore" {
                        settings.windows_acrylic_enabled = false;
                        return SettingsUiOutcome::Changed;
                    }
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
                    Command::Click { key } if key == "settings.pc-engine.open" => {
                        return SettingsUiOutcome::OpenPcEngine;
                    }
                    Command::Click { key }
                        if key == "settings.virtual-controls.editor"
                            || key == "settings.virtual-controls.editor.open" =>
                    {
                        return SettingsUiOutcome::OpenVirtualControls;
                    }
                    Command::Click { key }
                        if key == rustui::flutterdesign::theme::AppTextScaleSetting::RESET_KEY =>
                    {
                        settings_model::apply_number(settings, "settings.text_scale", 1.0)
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
                        let field = key.strip_suffix(".switch").unwrap_or(key);
                        settings_model::apply_bool(settings, field, *value)
                    }
                    Command::ChangeNumber { key, value } => {
                        let field = key.strip_suffix(".slider").unwrap_or(key);
                        settings_model::apply_number(settings, field, *value)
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
                            self.pc_message = Some(format!("打开系统文件选择器失败：{error}"));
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
        let ids: Vec<&'static str> = PC_RUNTIME_COMPONENTS.iter().map(|(id, _, _)| *id).collect();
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
                        settings.pc_engine.backup_path = parent.to_string_lossy().into_owned();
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
                    self.pc_message = Some(format!("已清除 {} 个容器条目", result.deleted_entries));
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
                                self.pc_component_statuses.insert(status.id.clone(), status);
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
                PcComponentOutcome::Operation {
                    id,
                    install,
                    result,
                } => {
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

    fn category_bar_bounds(width: f32, header_height: f64, bar_height: f64, desktop: bool) -> Rect {
        let start = if desktop { 20.0 } else { 8.0 };
        let end = if desktop { 12.0 } else { 0.0 };
        let actions = AppSettingsPage::action_group_width(width, desktop, None);
        let viewport = (f64::from(width - start - end) - actions - 12.0).max(0.0);
        let top = header_height + 8.0;
        Rect::new(
            f64::from(start),
            top,
            f64::from(start) + viewport,
            header_height + bar_height - 8.0,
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
        let handled = self.palette.input(input);
        if handled != SettingsCategoryInput::Pass {
            return handled;
        }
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
                        self.category_drag = Some(SettingsCategoryDrag::Scrolling { last_x: *x });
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
                    self.category_drag = Some(SettingsCategoryDrag::Scrolling { last_x: *x });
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
        let row_width = settings_row_width(width);
        self.page.save_enabled = true;
        self.page.restore_defaults_enabled = true;
        let categories = self.categories(settings, row_width, theme, font, reduce_motion);
        self.page.set_categories(categories);
        if reduce_motion {
            self.page.advance(Duration::ZERO, true);
            self.page_animating = false;
        }
        let (widths, label_height) =
            crate::game_launcher_layout::measure_category_labels(
                self.page.category_bar_mut(),
                font,
                theme,
            );
        let title_format = TextFormat {
            weight: 700.0,
            line_height: Some(36.0 / 28.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        // AppPageHeader reserves 24 + 16 dp padding, the back slot and a 12 dp gap.
        let back_width = if desktop { 32.0 } else { 48.0 };
        let title_width = (width - 52.0 - back_width).max(0.0);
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
        let header_height = if desktop {
            56.0
        } else {
            16.0 + f64::from(title.height.max(36.0))
                + 4.0
                + f64::from(subtitle.height.max(20.0))
                + 18.0
        };
        let bar_height = f64::from(AppSettingsPage::category_bar_height(
            desktop,
            f64::from(label_height),
        ));
        self.category_bar_bounds =
            Self::category_bar_bounds(width, header_height, bar_height, desktop);
        let body_height = (f64::from(height) - header_height - bar_height).max(0.0) as f32;
        let mut options = AppSettingsPageViewOptions::new(Size::new(width, body_height), &widths);
        #[cfg(windows)]
        if self.acrylic.active() {
            options.window_fill_opacity = Some(0.0);
        }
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
                DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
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
        self.palette.sync(snapshot);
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
                    info_tile(
                        row_width,
                        theme,
                        font,
                        "settings.pc-engine",
                        "打开 PC 引擎设置",
                        "启动、容器、GPU、DirectX、兼容性、备份、运行组件、开发者与推荐方案",
                        Some(MaterialIcon::DeveloperBoard),
                        true,
                    ),
                    info_tile(
                        row_width,
                        theme,
                        font,
                        "settings.pc-engine.manifest-note",
                        "引擎文件状态以构件清单为准",
                        "缺少 DXVK、VKD3D 或启动证明时明确显示未安装/待验证，不伪装可用",
                        Some(MaterialIcon::VerifiedOutlined),
                        false,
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
                #[cfg(target_os = "android")]
                let background = if settings.android_material_you_enabled
                    && crate::android_host::wallpaper_accent().is_some()
                {
                    "Material You"
                } else {
                    "固定配色"
                };
                #[cfg(not(any(windows, target_os = "android")))]
                return format!("{preset} · {motion}");
                #[cfg(windows)]
                let background = if self.acrylic.active() {
                    "Desktop Acrylic 已应用"
                } else {
                    "普通窗口背景"
                };
                #[cfg(any(windows, target_os = "android"))]
                format!("{preset} · {motion} · {background}")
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
            "virtualControls" => settings.virtual_controls_settings_label(),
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
        let mut rows = vec![self.palette.view(settings, row_width, theme, font)];
        if crate::game_launcher_layout::DESKTOP_LAYOUT {
            rows.push(appearance::text_scale_row(settings, row_width, theme, font));
        }
        rows.push(toggle(
            row_width,
            theme,
            font,
            "appearance.follow_system_theme",
            "跟随系统主题",
            "系统切换时自动同步明暗色；关闭后使用浅色主题。",
            Some(MaterialIcon::BrightnessAutoRounded),
            settings.follow_system_theme,
        ));
        rows.push(toggle(
            row_width,
            theme,
            font,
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
        #[cfg(target_os = "windows")]
        {
            let pending = self.acrylic.pending();
            let applied = self.acrylic.active();
            rows.push(
                toggle(
                    row_width,
                    theme,
                    font,
                    "appearance.acrylic",
                    "Windows 亚克力背景",
                    self.acrylic.status(),
                    Some(MaterialIcon::BlurOnOutlined),
                    applied,
                )
                .disabled(pending || !self.acrylic.available()),
            );
            if settings.windows_acrylic_enabled && !applied && !pending {
                let cancel = View::button("appearance.cancel-restore", "取消恢复", ButtonStyle::Text)
                    .with_layout(Layout {
                        width: Some(theme.text_dp(52.0) + 20.0),
                        height: Some(32.0),
                        ..Layout::default()
                    });
                rows.push(trailing_tile(
                    "appearance.restore",
                    "亚克力背景暂未生效",
                    "已保留偏好，下次激活窗口时会重试。",
                    MaterialIcon::PolicyOutlined,
                    cancel,
                    row_width,
                    theme,
                    font,
                    true,
                ));
            }
        }
        #[cfg(target_os = "android")]
        {
            let available = crate::android_host::wallpaper_accent().is_some();
            let note = if available {
                "使用系统壁纸生成的动态配色。"
            } else {
                "当前设备不支持系统动态配色。"
            };
            rows.push(
                toggle(
                    row_width,
                    theme,
                    font,
                    "appearance.material_you",
                    "Material You",
                    note,
                    Some(MaterialIcon::ColorLensOutlined),
                    available && settings.android_material_you_enabled,
                )
                .disabled(!available),
            );
        }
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
                row_width,
                theme,
                font,
                "display.screen_adaptive",
                "屏幕自适应",
                settings.display_tuning_label(),
                None,
                settings.screen_adaptive_enabled,
            ),
            toggle(
                row_width,
                theme,
                font,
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
            settings_field(
                "settings.display.graphics-evidence-info",
                row_width,
                "客户端渲染证据",
                &settings.client_graphics_evidence(),
                None,
                theme,
                font,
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
                row_width,
                theme,
                font,
                "display.graphics_evidence",
                "图形证据导出",
                settings.graphics_policy_label(),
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
            metrics_strip(settings, row_width, theme, font),
            category_toggle(
                row_width,
                theme,
                font,
                "performance.fps_limit",
                "帧率限制",
                settings.fps_limit_label(),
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
            category_toggle(
                row_width,
                theme,
                font,
                "performance.low_latency",
                "低延迟",
                settings.performance_label(),
                settings.low_latency_mode,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "performance.battery_saver",
                "省电",
                "",
                settings.battery_saver_mode,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "performance.low_memory",
                "低内存模式",
                settings.performance_tuning_label(),
                settings.low_memory_mode,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "performance.package_size_optimization",
                "体积优化开关",
                settings.package_size_optimization_label(),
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
            slider_row(
                row_width,
                theme,
                font,
                "空间超分强度",
                "upscale.sharpness",
                settings.upscale_sharpness_percent as f32,
                0.0,
                100.0,
                format!("{}%", settings.upscale_sharpness_percent),
            ),
            info_tile(
                row_width,
                theme,
                font,
                "settings.upscale.info",
                "原生实时超分",
                &format!("{}
Windows 使用 D3D11 着色器；Android Wine 使用 PixelCopy，高级方案在 API 33+ 通过 AGSL 执行。每次运行都会记录输入/输出校验和与实际处理计数；不支持时直接关闭并报告原因。", settings.upscale_availability_reason()),
                Some(MaterialIcon::Memory),
                false,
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
            ),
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
            ),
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
            ),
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
            info_tile(
                row_width,
                theme,
                font,
                "settings.interpolation.info",
                settings_model::label(
                    settings_model::dropdown_options("interpolation.mode"),
                    &settings.frame_interpolation_mode,
                ),
                &settings.interpolation_description(),
                Some(MaterialIcon::SlowMotionVideo),
                false,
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
            slider_row(
                row_width,
                theme,
                font,
                "悬浮球透明度",
                "floating.opacity",
                settings.floating_ball_opacity as f32,
                0.45,
                1.0,
                format!("{:.2}", settings.floating_ball_opacity),
            ),
            slider_row(
                row_width,
                theme,
                font,
                "悬浮球大小",
                "floating.scale",
                settings.floating_ball_scale as f32,
                0.75,
                1.35,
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
            category_toggle(
                row_width,
                theme,
                font,
                "floating.side_bar_enabled",
                "游戏内功能栏",
                settings.runtime_side_bar_label(),
                settings.runtime_side_bar_enabled,
            ),
            slider_row(
                row_width,
                theme,
                font,
                "功能栏宽度",
                "floating.side_bar_width",
                settings.runtime_side_bar_width as f32,
                260.0,
                420.0,
                format!("{:.0}px", settings.runtime_side_bar_width),
            ),
            slider_row(
                row_width,
                theme,
                font,
                "功能栏透明度",
                "floating.side_bar_opacity",
                settings.runtime_side_bar_opacity as f32,
                0.72,
                1.0,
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
        let mut opaque = text(
            "translation.opacity",
            "不透明",
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        );
        let tone = TextFormat {
            font_size: Some(12.0),
            line_height: Some(16.0 / 12.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let size = measure_styled(font, theme, "不透明", 12.0, None, Some(tone));
        opaque.text_format = Some(tone);
        opaque.layout.width = Some(size.width.ceil());
        opaque.layout.height = Some(size.height);
        let mut add = crate::game_launcher_layout::MaterialIconButton::new(
            "translation.add",
            "添加 API",
            MaterialIcon::AddRounded,
        )
        .page_action();
        let add_size = add.layout.width.unwrap_or(48.0);
        let radius = add_size * 0.5;
        let bg = View::new(
            "translation.add.background",
            Widget::Surface {
                color: ColorRole::SecondaryContainer,
                radius,
            },
        )
        .with_layout(Layout {
            width: Some(add_size),
            height: Some(add_size),
            absolute: Some(rustui::core::AbsolutePosition {
                left: 0.0,
                top: 0.0,
            }),
            ..Layout::default()
        })
        .with_semantics_excluded()
        .with_input_excluded();
        add.children.insert(0, bg);
        let mut controls = vec![
            translation_toggle(
                "translation.auto",
                "自动翻译",
                "Windows 与 Android Wine 按间隔识别；相同画面不会重复请求。",
                MaterialIcon::Translate,
                translation.auto_translate_enabled,
                has_profiles,
                row_width,
                theme,
                font,
            ),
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
            translation_toggle(
                "translation.replace_regions",
                "覆盖原文文字",
                "只按 OCR 的真实文字框替换原像素；没有坐标时不创建伪造字幕框。",
                MaterialIcon::LayersOutlined,
                translation.replace_text_regions_enabled,
                has_profiles,
                row_width,
                theme,
                font,
            ),
            trailing_tile(
                "translation.overlay-opacity",
                "原文遮盖背景",
                "区域替换始终使用不透明背景，确保图片中的原文字像素被完整遮盖。",
                MaterialIcon::OpacityOutlined,
                opaque,
                row_width,
                theme,
                font,
                true,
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
            View::new("translation.divider", Widget::Divider)
                .with_surface_alpha(0.7)
                .with_layout(Layout {
                    width: Some(row_width),
                    height: Some(1.0),
                    ..Layout::default()
                }),
            trailing_tile(
                "translation.profiles",
                "API 配置",
                &if has_profiles {
                    format!("{} 个配置", translation.profiles.len())
                } else {
                    "尚未添加；凭据只保存在系统安全存储。".to_string()
                },
                MaterialIcon::KeyOutlined,
                add,
                row_width,
                theme,
                font,
                true,
            ),
        ];
        if !has_profiles {
            controls.push(translation_help(row_width, theme, font));
        }
        let mut rows = vec![
            View::group("screen-translation-settings-panel", controls).with_layout(Layout {
                width: Some(row_width),
                gap: 0.0,
                stretch_children: true,
                ..Layout::default()
            }),
        ];
        if has_profiles {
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
                        direction: Direction::Wrap,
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
            info_tile(
                row_width,
                theme,
                font,
                "settings.virtual-controls.editor",
                "虚拟控制方案编辑器",
                "新建、复制、导入导出并拖拽编辑按钮、摇杆、触摸板与组合键",
                Some(MaterialIcon::DashboardCustomizeOutlined),
                true,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.enabled",
                "启用虚拟按键",
                settings.virtual_controls_settings_label(),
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
            slider_row(
                row_width,
                theme,
                font,
                "按键透明度",
                "virtual.opacity",
                settings.virtual_controls_opacity as f32,
                0.35,
                1.0,
                format!("{:.2}", settings.virtual_controls_opacity),
            ),
            slider_row(
                row_width,
                theme,
                font,
                "按键大小",
                "virtual.scale",
                settings.virtual_controls_scale as f32,
                0.75,
                1.35,
                format!("{:.2}", settings.virtual_controls_scale),
            ),
            slider_row(
                row_width,
                theme,
                font,
                "安全边距",
                "virtual.safe_margin",
                settings.virtual_controls_safe_margin as f32,
                8.0,
                48.0,
                format!("{:.0}px", settings.virtual_controls_safe_margin),
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.haptic",
                "按键触感",
                "",
                settings.virtual_controls_haptic_feedback_enabled,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.edit_mode",
                "拖拽编辑布局",
                "运行时允许拖拽微调按键位置；关闭时锁定 Moonlight/阿西西预设",
                settings.virtual_controls_edit_mode_enabled,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.combo_keys",
                "组合键层",
                "保留 A+B、Start/Menu 等组合键映射入口，平台壳只负责注入",
                settings.virtual_controls_combo_keys_enabled,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.long_press",
                "长按保持",
                "按住按钮持续注入 key down，松手统一 key up，适配 Galgame 菜单与手柄动作",
                settings.virtual_controls_long_press_enabled,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "virtual.rapid_fire",
                "连发层",
                "为 A/B/确认键预留连发节奏，平台不支持时 fail-fast 记录而不伪装输入",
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
            info_tile(
                row_width,
                theme,
                font,
                "settings.touch.description",
                settings.touch_mode_label(),
                settings.touch_description(),
                Some(MaterialIcon::MouseOutlined),
                false,
            ),
            slider_row(
                row_width,
                theme,
                font,
                "触屏灵敏度",
                "touch.sensitivity",
                settings.touch_sensitivity as f32,
                0.5,
                2.0,
                format!("{:.2}", settings.touch_sensitivity),
            ),
            slider_row(
                row_width,
                theme,
                font,
                "触屏死区",
                "touch.dead_zone",
                settings.touch_dead_zone as f32,
                0.0,
                24.0,
                format!("{:.1}", settings.touch_dead_zone),
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "touch.gesture_menu",
                "边缘手势菜单",
                "",
                settings.touch_gesture_menu_enabled,
            ),
            category_toggle(
                row_width,
                theme,
                font,
                "touch.haptic",
                "触屏触感",
                "",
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
            info_tile(
                row_width,
                theme,
                font,
                "settings.wine.layer",
                "兼容层：Native Wine 11（当前构件）",
                "当前 APK 不包含可切换的 Wine Staging/Proton 载荷",
                Some(MaterialIcon::LockOutline),
                false,
            ),
            info_tile(
                row_width,
                theme,
                font,
                "settings.wine.graphics",
                "图形驱动：WineAndroid 系统图形栈（固定）",
                "未接入 Turnip/Zink、VirGL、Venus、ANGLE 或软件驱动切换",
                Some(MaterialIcon::DeveloperBoard),
                false,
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
            info_tile(
                row_width,
                theme,
                font,
                "settings.wine.config",
                "Wine 配置",
                &settings.wine_detail_label(),
                None,
                false,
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
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let start = if desktop { 10.0 } else { 16.0 };
        let end = if desktop { 10.0 } else { 24.0 };
        let leading = match field {
            "appearance.page_animation" => Some(MaterialIcon::ViewCarouselOutlined),
            "appearance.top_animation" => Some(MaterialIcon::OpenInNewOutlined),
            "translation.interval" => Some(MaterialIcon::TimerOutlined),
            "translation.max_regions" => Some(MaterialIcon::ViewQuiltOutlined),
            _ => None,
        };
        // Match the dropdown's own 12dp start, 8dp gap, 20dp arrow and 12dp
        // end padding. Keep subpixel width through text fitting: rounding the
        // label before comparing against its own space can truncate "4 s".
        let trigger_width = if leading.is_some() {
            let selected = items
                .iter()
                .find(|item| item.value == current)
                .map_or("请选择", |item| item.label.as_str());
            let label_width = measure_styled(
                font,
                theme,
                selected,
                14.0,
                None,
                Some(dropdown_text_format()),
            )
            .width;
            (f64::from(label_width) + 52.0)
                .max(66.0)
                .min((f64::from(width) * 0.45).max(1.0))
        } else {
            f64::from((width - start - end).max(1.0))
        };
        let state =
            self.dropdowns
                .entry(field.to_owned())
                .or_insert_with(|| SettingsDropdownState {
                    base: base.to_owned(),
                    menu: AppAnchoredDropdown::new(items.clone()),
                    item_ids: item_ids.clone(),
                    trigger: Rect::new(0.0, 0.0, trigger_width, 40.0),
                });
        state.base = base.to_owned();
        state.item_ids = item_ids;
        state.menu.items = items;
        state.menu.value = Some(current.to_owned());
        state.menu.label = None;
        state.menu.placeholder = "请选择".into();
        state.menu.enabled = enabled;
        let local = Rect::new(0.0, 0.0, trigger_width, 40.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        let mut trigger =
            state
                .menu
                .trigger_view_styled(options, &DropdownUiContent::default(), &mut measure);
        if let Some(icon) = leading {
            trigger.layout.width = Some(trigger_width as f32);
            trigger.layout.height = Some(40.0);
            return trailing_tile(
                base, title, helper, icon, trigger, width, theme, font, enabled,
            );
        }
        // Flutter disables the dropdown itself, not the surrounding ListTile.
        settings_field(base, width, title, helper, Some(trigger), theme, font)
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
