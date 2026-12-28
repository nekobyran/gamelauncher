//! SettingsPage.packageRuntime. Editing is local to the export; Back discards
//! the draft, Save applies it to the parent editor, never to app preferences.
use super::form::Form;
use super::runtime::{RuntimeSlider, option};
use super::*;
use crate::settings_model::dropdown_options;
use rustui::{
    flutterdesign::{
        layouts::AppCategoryBar,
        settings::{
            AppSettingsCategory, AppSettingsEvent, AppSettingsKeyedCategory, AppSettingsPage,
            AppSettingsPageViewOptions, AppSettingsSection,
        },
    },
    material::measure_styled,
};
use std::time::Duration;

#[path = "package_runtime_sections.rs"]
mod runtime_sections;

const WINE_SECTIONS: &[(&str, &str)] = &[
    ("display", "画面"),
    ("performance", "性能"),
    ("floating", "悬浮球"),
    ("controls", "虚拟按键"),
    ("touch", "触屏"),
    ("wine", "Wine"),
];
const GAME_SECTIONS: &[(&str, &str)] = &[
    ("display", "画面"),
    ("performance", "性能"),
    ("upscale", "超分"),
    ("interpolation", "多方案插帧"),
    ("floating", "悬浮球"),
    ("controls", "虚拟按键"),
    ("touch", "触屏"),
    ("wine", "Wine"),
];

fn sections(wine: bool) -> &'static [(&'static str, &'static str)] {
    if wine { WINE_SECTIONS } else { GAME_SECTIONS }
}

pub(super) struct RuntimePage {
    page: AppSettingsPage,
    previous: RuntimeSettingsData,
    pub confirming: bool,
    pub animating: bool,
}

impl RuntimePage {
    pub fn new(previous: &RuntimeSettingsData, wine: bool) -> Self {
        let categories = sections(wine)
            .iter()
            .map(|&(key, name)| {
                AppSettingsKeyedCategory::new(
                    key,
                    AppSettingsCategory {
                        label: name.into(),
                        sections: Vec::new(),
                    },
                )
            })
            .collect();
        let mut page = AppSettingsPage::new_keyed("package-runtime", categories, 0);
        page.title = "包内运行设置".into();
        page.subtitle = Some("包内运行参数暂存在当前页面，保存后应用。".into());
        Self {
            page,
            previous: previous.clone(),
            confirming: false,
            animating: false,
        }
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let was = self.animating;
        self.animating = self.page.advance(elapsed, reduce_motion);
        was || self.animating
    }
}

impl PackageEditorUi {
    fn restore_runtime_draft(&mut self) {
        self.runtime = RuntimeSettingsData::default();
        if self.engine.uses_wine_compatibility_runtime() {
            // The default WineD3D route uses VirGL on both supported ABIs.
            // sync_target also changes the parent editor's SDK and application ID.
            self.choose_runtime("package-editor-wine-graphics-driver", "virgl".into());
        }
    }

    pub(super) fn handle_runtime_page(
        &mut self,
        command: &Command,
        reduce_motion: bool,
    ) -> Option<PackageEditorOutcome> {
        let active = self.details.as_mut()?;
        let changed = PackageEditorOutcome::Changed;
        if active.confirming {
            let confirm =
                matches!(command,Command::Click{key} if key=="package-runtime-restore-confirm");
            if confirm
                || matches!(command, Command::Back)
                || matches!(command,Command::Click{key} if key=="package-runtime-restore-cancel")
            {
                active.confirming = false;
                if active.page.confirm_restore(confirm) == Some(AppSettingsEvent::RestoreDefaults) {
                    self.restore_runtime_draft();
                }
            }
            return Some(changed);
        }
        if matches!(command, Command::Back)
            || matches!(command,Command::Click{key} if key==&active.page.header_back_key())
        {
            self.runtime = active.previous.clone();
            self.details = None;
            self.sync_identity();
            return Some(changed);
        }
        match active.page.handle_controlled(command) {
            Some(AppSettingsEvent::SelectCategory(index)) => {
                active.animating = active.page.set_selected(index, reduce_motion) && !reduce_motion;
            }
            Some(AppSettingsEvent::Save) => {
                self.details = None;
                self.sync_identity();
            }
            Some(AppSettingsEvent::RequestRestoreConfirmation) => active.confirming = true,
            Some(AppSettingsEvent::RestoreDefaults) => {
                self.restore_runtime_draft();
            }
            None => return self.runtime_detail_command(command).then_some(changed),
        }
        Some(changed)
    }

    pub(super) fn runtime_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        if let Some(editor) = &mut self.keymap_editor {
            return editor.view(width, height, theme, font, reduce_motion);
        }
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let wine = self.engine.uses_wine_compatibility_runtime();
        let mut controls = Vec::new();
        let inner = (width - if desktop { 56.0 } else { 64.0 }).clamp(1.0, 760.0);
        let scale = self.runtime.clone();
        self.viewport = Rect::new(0., 0., width.into(), height.into());
        for &(key, label) in sections(wine) {
            let mut form = Form::new(inner, theme, font, reduce_motion);
            self.page_section(&mut form, key, &scale, wine);
            let content = form.finish(&format!("package-runtime-{key}-content"));
            controls.push(AppSettingsKeyedCategory::new(
                key,
                AppSettingsCategory {
                    label: label.into(),
                    sections: vec![AppSettingsSection::new(label, [content])],
                },
            ));
        }
        let Some(active) = self.details.as_mut() else {
            unreachable!("runtime settings page is open")
        };
        active.page.set_categories(controls);
        let mut max_height = 0.0_f32;
        let widths: Vec<f64> = active
            .page
            .categories
            .iter()
            .map(|category| {
                let size = measure_styled(
                    font,
                    theme,
                    &category.label,
                    AppCategoryBar::label_size(desktop),
                    None,
                    Some(AppCategoryBar::label_format(desktop)),
                );
                max_height = max_height.max(size.height);
                f64::from(size.width) + 2.0
            })
            .collect();
        let subtitle = measure_styled(
            font,
            theme,
            active.page.subtitle.as_deref().unwrap_or_default(),
            14.0,
            Some((width - 56.0).max(1.0)),
            Some(TextFormat {
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..Default::default()
            }),
        );
        let header = 74.0 + subtitle.height.max(20.0);
        let bar = AppSettingsPage::category_bar_height(desktop, max_height.into());
        let mut options = AppSettingsPageViewOptions::new(
            Size::new(width, (height - header - bar).max(0.0)),
            &widths,
        );
        options.header.desktop = desktop;
        options.header.route_can_dismiss = true;
        options.header.max_height = None;
        options.max_label_height = max_height.into();
        options.reduce_motion = reduce_motion;
        let page = active.page.view_measured(&options);
        View::new(
            "package-runtime-surface",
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

    fn page_section(
        &mut self,
        f: &mut Form<'_>,
        section: &str,
        s: &RuntimeSettingsData,
        wine: bool,
    ) {
        let summary = self.runtime_summary(section, s, wine);
        f.line(
            &format!("package-runtime-{section}-summary"),
            &summary,
            false,
        );
        f.space(8.0);
        if !wine && !matches!(section, "performance" | "floating" | "controls") {
            self.game_section(f, section, s);
            return;
        }
        match section {
            "display" => {
                let orientation = if s.auto_landscape_enabled {
                    "传感器横屏"
                } else {
                    "跟随系统"
                };
                f.tile(
                    "package-runtime-orientation-note",
                    "屏幕适配与初始方向",
                    &format!("屏幕自适应始终开启。Android 清单将初始方向设为{orientation}。"),
                    MaterialIcon::ScreenRotationAltOutlined,
                    false,
                    None,
                );
                f.toggle(
                    "package-editor-auto-landscape",
                    "启动时传感器横屏",
                    "关闭后写入 unspecified，由系统与设备当前方向决定。",
                    MaterialIcon::ScreenRotationAltOutlined,
                    s.auto_landscape_enabled,
                );
                let sizes = [
                    "800x600",
                    "1024x768",
                    "1280x720",
                    "1280x800",
                    "1600x900",
                    "1920x1080",
                ]
                .map(|v| (v, v));
                option(
                    f,
                    self,
                    "runtime-desktop-size",
                    "Wine 桌面分辨率",
                    &sizes,
                    &s.wine_screen_size,
                    true,
                );
            }
            "performance" => {
                if wine {
                    f.tile(
                        "package-runtime-performance-note","真实初始性能参数",
                        "GameNative 从包内读取 FPS 限制与 CPU 亲和策略。在游戏内菜单可调整性能 HUD 和全屏模式。",
                        MaterialIcon::SpeedOutlined,false,None,
                    );
                }
                let rate = if s.fps_limit_enabled {
                    format!("{} FPS", s.target_fps)
                } else {
                    "不限制帧率".into()
                };
                f.toggle(
                    "package-editor-fps-limit",
                    if wine {
                        "启动时限制帧率"
                    } else {
                        "帧率限制"
                    },
                    &rate,
                    MaterialIcon::SpeedOutlined,
                    s.fps_limit_enabled,
                );
                option(
                    f,
                    self,
                    "target-fps",
                    "目标 FPS",
                    dropdown_options("performance.target_fps"),
                    &s.target_fps.to_string(),
                    true,
                );
                if !wine {
                    self.game_section(f, section, s);
                    return;
                }
                option(
                    f,
                    self,
                    "cpu-affinity",
                    "CPU 亲和策略",
                    dropdown_options("performance.cpu_affinity"),
                    &s.cpu_affinity_mode,
                    true,
                );
            }
            "floating" => {
                if wine {
                    f.tile(
                        "package-runtime-ball-note",
                        "悬浮球始终使用打包应用图标",
                        "圆角、DPI 自适应、拖动吸边和功能菜单均由包内运行时真实实现。",
                        MaterialIcon::InfoOutline,
                        false,
                        None,
                    );
                }
                f.slider(
                    "package-editor-floating-ball-opacity",
                    "悬浮球透明度",
                    MaterialIcon::OpacityOutlined,
                    s.floating_ball_opacity,
                    RuntimeSlider::BallOpacity,
                );
                f.slider(
                    "package-editor-floating-ball-scale",
                    "悬浮球大小",
                    MaterialIcon::OpenInFullOutlined,
                    s.floating_ball_scale,
                    RuntimeSlider::Scale { enabled: true },
                );
                option(
                    f,
                    self,
                    "menu-dock-side",
                    if wine {
                        "初始停靠侧"
                    } else {
                        "功能栏位置"
                    },
                    dropdown_options("floating.dock_side"),
                    &s.runtime_menu_dock_side,
                    true,
                );
                if !wine {
                    self.game_section(f, section, s);
                }
            }
            "controls" => {
                if wine {
                    f.tile(
                        "package-runtime-controls-note",
                        "内置键位由打包编辑页选择",
                        "所选方案会转换为 Winlator ICP 并随包安装。",
                        MaterialIcon::GamepadOutlined,
                        false,
                        None,
                    );
                } else {
                    f.button(
                        "package-editor-edit-keymap",
                        "虚拟控制方案编辑器",
                        MaterialIcon::GamepadOutlined,
                        true,
                    );
                    f.toggle(
                        "package-editor-virtual-controls-enabled",
                        "启用虚拟按键",
                        "在游戏画面上显示虚拟按键。",
                        MaterialIcon::GamepadOutlined,
                        s.virtual_controls_enabled,
                    );
                    option(
                        f,
                        self,
                        "virtual-controls-layout",
                        "布局",
                        dropdown_options("virtual.layout"),
                        &s.virtual_controls_layout,
                        true,
                    );
                    option(
                        f,
                        self,
                        "runtime-handedness",
                        "按键侧",
                        dropdown_options("virtual.handedness"),
                        &s.virtual_controls_handedness,
                        true,
                    );
                }
                f.slider(
                    "package-editor-virtual-controls-opacity",
                    "按键透明度",
                    MaterialIcon::OpacityOutlined,
                    s.virtual_controls_opacity,
                    RuntimeSlider::ControlOpacity { enabled: true },
                );
                f.slider(
                    "package-editor-virtual-controls-scale",
                    "按键大小",
                    MaterialIcon::OpenInFullOutlined,
                    s.virtual_controls_scale,
                    RuntimeSlider::Scale { enabled: true },
                );
                if !wine {
                    self.game_section(f, section, s);
                }
            }
            "touch" => {
                option(
                    f,
                    self,
                    "touch-mode",
                    "触屏模式",
                    &[("direct", "直接触屏"), ("relative", "相对鼠标（按住拖动）")],
                    &s.touch_mode,
                    true,
                );
                f.tile(
                    "package-runtime-touch-note",
                    "触控坐标使用运行时输出变换",
                    "全屏、拉伸和窗口模式统一采用实际渲染变换，避免固定分辨率触控偏差。",
                    MaterialIcon::InfoOutline,
                    false,
                    None,
                );
            }
            "wine" => self.wine_detail_fields(f, s),
            _ => unreachable!("unknown runtime section"),
        }
    }

    pub(super) fn mount_restore(&self, host: View, width: f32, height: f32) -> View {
        let mut route = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            true,
            None,
            self.motion,
        );
        route.apply_app_barrier(false);
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let actions = vec![
            AppDialogAction {
                width: 64.0,
                view: AppExpressiveButton::new("取消", ButtonStyle::Text)
                    .view("package-runtime-restore-cancel"),
            },
            AppDialogAction {
                width: 92.0,
                view: AppExpressiveButton::new("恢复默认", ButtonStyle::Filled)
                    .view("package-runtime-restore-confirm"),
            },
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 32.0,
            content_height: 76.0,
            actions_height: 40.0,
        };
        let desired = DrawSize::new(
            560.0,
            AppMaterialDialog::intrinsic_height(560.0, metrics, &actions),
        );
        let Some(bounds) = route.geometry(viewport, desired) else {
            return host;
        };
        let title = text(
            "package-runtime-restore-title",
            AppSettingsPage::RESTORE_TITLE,
            22.0,
            ColorRole::OnSurface,
            true,
        );
        let note = text(
            "package-runtime-restore-note",
            "恢复当前包内运行参数的默认值，保存后应用。",
            14.0,
            ColorRole::OnSurfaceVariant,
            false,
        );
        let dialog = AppMaterialDialog {
            semantic_title: AppSettingsPage::RESTORE_TITLE.into(),
            ..AppMaterialDialog::default()
        };
        let child = dialog.view(
            "package-runtime-restore",
            Size::new(bounds.body.width() as f32, bounds.body.height() as f32),
            metrics,
            None,
            title,
            note,
            actions,
        );
        route.mount("package-runtime-restore", host, child, viewport, desired)
    }
}
