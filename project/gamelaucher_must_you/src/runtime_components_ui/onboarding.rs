//! First-run variant of Flutter's RuntimeComponentsPage. The catalog and
//! downloads remain owned by the launcher after this route is dismissed.
use super::*;
use crate::game_launcher_layout::flex_spacer;
use crate::runtime_components::RUNTIME_COMPONENTS;
use rustui::{core::Role, flutterdesign::layouts::AppListTile};

const SELECT_ALL: &str = "select-all-onboarding-components";
const CLEAR: &str = "clear-onboarding-components";
const SKIP: &str = "skip-onboarding-components";
const CONFIRM: &str = "confirm-onboarding-components";
const COMPONENT: &str = "onboarding-component-";

pub(super) struct Selection {
    available: Vec<&'static str>,
    selected: Vec<&'static str>,
}

impl Selection {
    fn new() -> Self {
        let mut available = Vec::new();
        let mut selected = Vec::new();
        for item in RUNTIME_COMPONENTS {
            if item.default_downloadable
                && item.blocker.is_none()
                && target_support_message(item).is_none()
            {
                available.push(item.id);
                if item.kind == RuntimeComponentKind::Engine {
                    selected.push(item.id);
                }
            }
        }
        Self {
            available,
            selected,
        }
    }

    fn change(&mut self, key: &str) -> bool {
        match key {
            SELECT_ALL => self.selected.clone_from(&self.available),
            CLEAR => self.selected.clear(),
            _ => {
                let Some(id) = key.strip_prefix(COMPONENT) else {
                    return false;
                };
                let Some(&id) = self.available.iter().find(|item| **item == id) else {
                    return false;
                };
                if let Some(index) = self.selected.iter().position(|item| *item == id) {
                    self.selected.remove(index);
                } else {
                    self.selected.push(id);
                }
            }
        }
        true
    }

    pub(super) fn view(&self, width: f32, font: &mut CpuRenderer, theme: &Theme) -> View {
        let count = self.selected.len();
        let total = self.available.len();
        let mut children = vec![row(
            "setup.selection",
            vec![
                catalog_body("setup.count", &format!("已选择 {count} / {total}")),
                flex_spacer("setup.selection.space"),
                action(SELECT_ALL, "全选", count == total, font, theme),
                action(CLEAR, "清空", count == 0, font, theme),
            ],
        )];
        for (index, item) in RUNTIME_COMPONENTS.iter().enumerate() {
            let key = format!("{COMPONENT}{}", item.id);
            if index > 0 {
                children.push(
                    View::new(
                        format!("{key}.divider"),
                        Widget::Surface {
                            color: ColorRole::OutlineVariant,
                            radius: 0.0,
                        },
                    )
                    .with_layout(Layout {
                        height: Some(1.0),
                        ..Layout::default()
                    })
                    .with_semantics_excluded(),
                );
            }
            let enabled = self.available.contains(&item.id);
            let checked = self.selected.contains(&item.id);
            let detail = if enabled {
                format!("{} · 按当前平台与 ABI 下载", item.kind.label())
            } else if item.kind == RuntimeComponentKind::Shell && item.blocker.is_none() {
                "打包时按目标 ABI 自动下载并长期缓存".to_owned()
            } else if let Some(reason) = target_support_message(item) {
                reason
            } else {
                format!(
                    "暂不可用 · {}",
                    item.blocker.expect("unsupported component reason")
                )
            };
            let mut tile = AppListTile::new(item.display_name);
            tile.subtitle = Some(detail);
            let hit_size = if DESKTOP_LAYOUT { 32.0 } else { 40.0 };
            tile.leading = Some(
                View::new(
                    format!("{key}.checkbox"),
                    Widget::Checkbox {
                        label: String::new(),
                        checked,
                    },
                )
                .with_layout(Layout {
                    width: Some(hit_size),
                    height: Some(hit_size),
                    ..Layout::default()
                })
                .disabled(!enabled)
                .with_input_excluded()
                .with_semantics_excluded(),
            );
            tile.trailing = Some(icon(&key, item.kind.icon()));
            tile.selected = Some(false);
            let tile = tile
                .view(&key, DESKTOP_LAYOUT)
                .with_semantic_role(Role::CheckBox)
                .with_semantic_selected(checked)
                .disabled(!enabled);
            children.push(tile);
        }
        children.push(vertical_spacer("setup.actions.top", 16.0));
        let skip = action(SKIP, "暂不下载", false, font, theme);
        let label = "进入主界面并后台下载";
        let size = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY.0
        } else {
            14.0
        };
        let confirm_width = measure_styled(font, theme, label, size, None, None).width
            + if DESKTOP_LAYOUT { 50.0 } else { 66.0 };
        let confirm = if DESKTOP_LAYOUT {
            desktop_action(
                MaterialButton::new(CONFIRM, label, ButtonStyle::Filled)
                    .icon(MaterialIcon::ArrowForward)
                    .disabled(count == 0),
                confirm_width,
            )
        } else {
            AppExpressiveButton::new(label, ButtonStyle::Filled)
                .icon(MaterialIcon::ArrowForward)
                .width(confirm_width.min(width))
                .disabled(count == 0)
                .view(CONFIRM)
        };
        let skip_width = measure_styled(font, theme, "暂不下载", size, None, None).width
            + if DESKTOP_LAYOUT { 20.0 } else { 24.0 };
        let mut last = vec![flex_spacer("setup.actions.space")];
        if width < skip_width + confirm_width + 8.0 {
            children.push(row(
                "setup.skip",
                vec![flex_spacer("setup.skip.space"), skip],
            ));
            children.push(vertical_spacer("setup.actions.gap", 8.0));
        } else {
            last.push(skip);
            last.push(spacer("setup.actions.gap", 8.0, 0.0));
        }
        last.push(confirm);
        children.push(row("setup.actions", last));
        column("setup.components", children)
    }
}

impl RuntimeComponentsUi {
    pub fn begin_setup(&mut self) {
        self.setup = Some(Selection::new());
        self.refresh_all_files_access();
    }

    pub fn setting_up(&self) -> bool {
        self.setup.is_some()
    }

    pub(super) fn setup_command(&mut self, command: &Command) -> bool {
        if matches!(command, Command::Back) {
            self.close_setup();
            return true;
        }
        let Command::Click { key } = command else {
            return false;
        };
        let selection = self.setup.as_mut().expect("active first-run page");
        if key != SKIP && key != CONFIRM {
            return selection.change(key);
        }
        let download = key == CONFIRM;
        if download && selection.selected.is_empty() {
            return false;
        }
        let manifest_url = if download {
            let Some(url) = self.entered_manifest_url() else {
                return true;
            };
            #[cfg(target_os = "android")]
            if let Err(error) = crate::android_host::request_background_download_permissions() {
                eprintln!("通知权限未开启，下载仍会在应用内继续。{error}");
            }
            url
        } else {
            None
        };
        if let Err(error) = crate::state::complete_runtime_setup() {
            self.input_error = Some(format!("无法保存首次设置，请重试。{error}"));
            return true;
        }
        if download {
            let ids = std::mem::take(&mut self.setup.as_mut().unwrap().selected);
            for id in ids {
                let request = InstallRequest {
                    component_id: id.into(),
                    source: self.source,
                    manifest_url: manifest_url.clone(),
                    force_reinstall: false,
                };
                self.schedule(id, Transfer::Download(request), TaskPhase::Queued);
            }
        }
        self.close_setup();
        true
    }

    fn close_setup(&mut self) {
        self.setup = None;
        self.source = RuntimeComponentSource::Project;
        self.source_selector = SourceSelector::new();
        self.manifest_input.clear();
        self.input_error = None;
    }

    pub(super) fn permission_explanation(
        &self,
        width: f32,
        font: &mut CpuRenderer,
        theme: &Theme,
    ) -> View {
        let mut permission = |key: &str, glyph, title: &str, detail: &str, action: Option<View>| {
            let trailing = action
                .as_ref()
                .and_then(|v| v.layout.width)
                .map_or(0.0, |w| w + 16.0);
            let mut tile = AppListTile::new(title);
            tile.leading = Some(icon(key, glyph));
            tile.subtitle = Some(detail.to_owned());
            tile.trailing = action;
            let mut row = tile.view_with_insets(key, DESKTOP_LAYOUT, 0.0, 0.0);
            if !DESKTOP_LAYOUT {
                // Flutter ListTile reserves 40 + 16 for the leading slot. When
                // the baselines collide it keeps 8 dp above and below the text.
                let room = (width - 56.0 - trailing).max(1.0);
                let title_height =
                    measure_text_height(font, theme, title, 16.0, room, 400.0, 24.0 / 16.0);
                let detail_height =
                    measure_text_height(font, theme, detail, 14.0, room, 400.0, 20.0 / 14.0);
                row.layout.min_height = row
                    .layout
                    .min_height
                    .max((title_height + detail_height) as f32 + 16.0);
            }
            row
        };
        let mut items = vec![
            catalog_body(
                "setup.intro",
                "选择首次需要的运行引擎。确认后立即进入主界面，下载任务会在后台继续。",
            ),
            vertical_spacer("setup.intro.gap", 8.0),
            permission(
                "setup.network",
                MaterialIcon::Public,
                "网络访问",
                "用于从所选仓库下载并校验引擎与打包壳。",
                None,
            ),
            permission(
                "setup.storage",
                MaterialIcon::FolderOutlined,
                "组件存储",
                "仅把按平台与 ABI 获取的组件写入应用数据目录。",
                None,
            ),
        ];
        #[cfg(target_os = "android")]
        {
            let granted = self.all_files_access == Some(true);
            let detail = if let Some(error) = &self.all_files_error {
                format!("无法检查授权。{error}")
            } else if granted {
                "已授权，可直接识别和启动公共存储中的游戏。".to_owned()
            } else {
                "用于识别和启动你选择的公共存储游戏目录。".to_owned()
            };
            let grant = AppExpressiveButton::new(
                if granted { "已授权" } else { "去授权" },
                ButtonStyle::Filled,
            )
            .icon(if granted {
                MaterialIcon::Check
            } else {
                MaterialIcon::OpenInNewOutlined
            })
            .disabled(granted)
            .size(AppButtonSize::Small)
            .width(108.0)
            .view("grant-all-files-access");
            items.push(permission(
                "setup.files",
                MaterialIcon::FolderOpenOutlined,
                "所有文件访问",
                &detail,
                Some(grant),
            ));
        }
        items.push(permission(
            "setup.install",
            MaterialIcon::SecurityOutlined,
            "应用安装",
            "安装打包应用时仍由 Android 系统单独确认。",
            None,
        ));
        items.push(vertical_spacer("setup.permission.gap", 16.0));
        column("setup.permissions", items)
    }
}

fn column(key: &str, children: Vec<View>) -> View {
    View::group(key, children).with_layout(Layout {
        stretch_children: true,
        ..Layout::default()
    })
}

fn row(key: &str, children: Vec<View>) -> View {
    View::group(key, children).with_layout(Layout {
        direction: Direction::Row,
        min_height: if DESKTOP_LAYOUT { 40.0 } else { 48.0 },
        ..Layout::default()
    })
}

fn action(key: &str, label: &str, disabled: bool, font: &mut CpuRenderer, theme: &Theme) -> View {
    if DESKTOP_LAYOUT {
        let width = measure_styled(font, theme, label, AppDesktopDensity::BODY.0, None, None).width;
        return desktop_action(
            MaterialButton::new(key, label, ButtonStyle::Text).disabled(disabled),
            width + 20.0,
        );
    }
    AppExpressiveButton::new(label, ButtonStyle::Text)
        .disabled(disabled)
        .view(key)
}

fn desktop_action(button: MaterialButton, width: f32) -> View {
    let mut view = button.view();
    view.layout.height = Some(40.0);
    view.layout.min_height = 40.0;
    view.layout.width = Some(width.max(40.0));
    view
}

fn icon(key: &str, icon: MaterialIcon) -> View {
    View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Layout::default()
    })
    .with_semantics_excluded()
}
