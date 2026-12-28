//! PC engine preferences and installed components.
use super::*;
use rustui::flutterdesign::{consistent_size::AppConsistentSize, settings::settings_info_row};

impl SettingsUi {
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
                    if let Some(id) = key.strip_prefix("pc.components.").filter(|id| {
                        PC_RUNTIME_COMPONENTS
                            .iter()
                            .any(|(known, _, _)| known == id)
                    }) {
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
                if !self.pc_maintenance_busy
                    && !self.restore_picker_pending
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
                        let field = key.strip_suffix(".switch").unwrap_or(key);
                        settings_model::apply_bool(settings, field, *value)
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
        let row_width = settings_row_width(width);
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
                f64::from(measured.width)
            })
            .collect();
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

    pub(super) fn pc_categories(
        &mut self,
        settings: &AppSettings,
        row_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Vec<AppSettingsKeyedCategory> {
        let pc = &settings.pc_engine;
        let maintenance_available = PcEngineMaintenanceService::from_environment().is_available();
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
                        row_width,
                        theme,
                        font,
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
                        let can_install = status.is_some_and(|status| status.installable) && !busy;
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
                            let generated_subtitle =
                                format!("ABI {} · 已验证 ABI：{}", catalog.selected_abi, verified);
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
}
