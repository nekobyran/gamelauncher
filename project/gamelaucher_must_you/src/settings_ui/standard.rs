//! Standard settings page 1. Follow the RustUI SettingsMaster example and
//! keep application-specific controls and persistence in SettingsUi.
use super::*;
use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, MaterialIconButton, centered_row, pane_header_view, text_field, vertical_spacer,
};
use rustui::flutterdesign::{
    layouts::{
        AppAdaptiveMasterDetailController, AppAdaptiveMasterDetailLayout, AppMasterDetailSurfaces,
        AppMasterDetailViewport, AppSplitRatioHandleColors,
    },
    motion::AppLocalPageSwitcher,
    settings::{
        AppAutoPageBackButton, AppMasterDetailPaneHeader, AppMasterDetailSelectionTile,
        AppMasterDetailSelectionTransition,
    },
    theme::AppDesktopSettingsList,
};

const ROOT: &str = "settings.master";
const SEARCH: &str = "settings.master.search";
const CLEAR: &str = "settings.master.clear";
const BACK: &str = "settings.master.back";
const SECTIONS: [(MaterialIcon, &str); 11] = [
    (MaterialIcon::PaletteOutlined, "主题、字号与页面动画"),
    (MaterialIcon::DisplaySettings, "横屏、渲染器与垂直同步"),
    (MaterialIcon::SpeedOutlined, "帧率限制与性能监控"),
    (MaterialIcon::AspectRatioOutlined, "空间超分与锐化"),
    (MaterialIcon::AnimationOutlined, "插帧模式和目标帧率"),
    (MaterialIcon::LayersOutlined, "悬浮球透明度与操作"),
    (MaterialIcon::TranslateOutlined, "本机 OCR 与翻译服务"),
    (MaterialIcon::GamepadOutlined, "按键布局、导入与导出"),
    (MaterialIcon::TouchAppOutlined, "触控模式与灵敏度"),
    (
        MaterialIcon::DesktopWindowsOutlined,
        "DirectX 翻译与运行环境",
    ),
    (MaterialIcon::DeveloperBoardOutlined, "容器、驱动与运行组件"),
];
const LINKS: [(&str, &str, MaterialIcon, &str); 3] = [
    (
        "settings.resource-search.open",
        "资源搜索",
        MaterialIcon::ManageSearch,
        "搜索并发与站点配置",
    ),
    (
        "settings.engine-status.open",
        "引擎与外置应用状态",
        MaterialIcon::ExtensionOutlined,
        "检查引擎与外置应用",
    ),
    (
        "settings.runtime.open",
        "运行组件",
        MaterialIcon::MemoryOutlined,
        "引擎、模型与打包壳",
    ),
];

pub(super) struct StandardSettings {
    controller: Option<AppAdaptiveMasterDetailController>,
    reduced: bool,
    fade: AppLocalPageSwitcher,
    rows: Vec<AppMasterDetailSelectionTransition>,
    query: String,
}

impl StandardSettings {
    pub fn new() -> Self {
        Self {
            controller: None,
            reduced: false,
            fade: AppLocalPageSwitcher::new(None, true),
            rows: Vec::new(),
            query: String::new(),
        }
    }

    pub fn busy(&self) -> bool {
        self.fade.is_animating()
            || self
                .rows
                .iter()
                .any(AppMasterDetailSelectionTransition::is_animating)
            || self
                .controller
                .as_ref()
                .is_some_and(AppAdaptiveMasterDetailController::is_animating)
    }

    pub fn advance(&mut self, dt: Duration, reduced: bool) {
        self.fade.set_reduce_motion(reduced);
        self.fade.advance(dt);
        for row in &mut self.rows {
            row.advance(dt, reduced);
        }
        if let Some(c) = &mut self.controller {
            c.advance(dt);
        }
    }

    pub fn pop(&mut self) -> bool {
        let Some(c) = self.controller.as_mut() else {
            return false;
        };
        if !c.is_wide()
            && let Some(route) = c.route()
        {
            return route.is_reverse() || c.back();
        }
        false
    }

    pub fn command(
        &mut self,
        command: &Command,
        page: &mut AppSettingsPage,
        reduced: bool,
    ) -> bool {
        if matches!(command, Command::Click { key } if key == CLEAR) {
            self.query.clear();
            return true;
        }
        if let Command::ChangeText { key, value } | Command::Cut { key, value, .. } = command
            && key == SEARCH
        {
            self.query.clone_from(value);
            return true;
        }
        if matches!(command, Command::Back) || matches!(command,Command::Click{key} if key==BACK) {
            if self.pop() {
                return true;
            }
            if !self.query.is_empty() {
                self.query.clear();
                return true;
            }
            return false;
        }
        let Some(c) = &mut self.controller else {
            return false;
        };
        if c.handle_resize_command(ROOT, command).is_some() {
            return true;
        }
        if let Command::Click { key } = command
            && let Some(index) = (0..CATEGORIES.len()).find(|&i| *key == page.category_tab_key(i))
        {
            if c.select(CATEGORIES[index].0) {
                page.set_selected(index, true);
                self.fade
                    .select(CATEGORIES[index].0, reduced || !c.is_wide());
            }
            return true;
        }
        false
    }

    fn prepare(
        &mut self,
        size: Size,
        selected: &str,
        theme: &Theme,
        reduced: bool,
        scale: f64,
    ) -> f32 {
        let viewport = AppMasterDetailViewport {
            window_width: size.width.into(),
            size,
            desktop: DESKTOP_LAYOUT,
            rtl: false,
            device_pixel_ratio: scale,
            global_left: 0.0,
        };
        if self.controller.is_none() || self.reduced != reduced {
            let old = self.controller.take();
            let layout = AppAdaptiveMasterDetailLayout {
                resizable: true,
                master_min_width: DESKTOP_LAYOUT.then_some(196.0),
                default_master_width: DESKTOP_LAYOUT.then_some(AppDesktopSettingsList::WIDTH),
                master_width: old
                    .as_ref()
                    .filter(|c| c.is_wide())
                    .map(|c| c.master_width()),
                ..Default::default()
            };
            let mut c = AppAdaptiveMasterDetailController::new(layout, viewport, selected, reduced);
            if let Some(old) = old
                && old.explicit_selection().is_some()
                && (old.is_wide() || old.route().is_some())
            {
                c.select(selected);
                c.advance(Duration::from_secs(1));
            }
            self.controller = Some(c);
            self.reduced = reduced;
        }
        let c = self.controller.as_mut().unwrap();
        c.update_viewport(viewport);
        c.split_handle_colors = AppSplitRatioHandleColors {
            outline_variant: theme.color(ColorRole::OutlineVariant).to_rgba8(),
            primary: theme.color(ColorRole::Primary).to_rgba8(),
            on_surface_variant: theme.color(ColorRole::OnSurfaceVariant).to_rgba8(),
            on_primary: theme.color(ColorRole::OnPrimary).to_rgba8(),
        };
        if c.is_wide() && c.visible_selection() != selected {
            c.select(selected);
        }
        let detail = c.is_wide() || c.route().is_some();
        self.fade.select(
            selected,
            reduced || !c.is_wide() || self.fade.current().is_none(),
        );
        for (index, (id, _)) in CATEGORIES.iter().enumerate() {
            let highlighted = detail && *id == selected;
            if let Some(row) = self.rows.get_mut(index) {
                row.select(highlighted, reduced);
            } else {
                self.rows.push(AppMasterDetailSelectionTransition::new(
                    highlighted,
                    reduced,
                ));
            }
        }
        if c.is_wide() && c.route().is_none() {
            c.geometry().detail.width as f32
        } else {
            size.width
        }
    }

    fn list(&self, page: &AppSettingsPage, width: f32, wide: bool) -> View {
        let header = pane_header_view(
            &AppMasterDetailPaneHeader {
                title: "设置".into(),
                subtitle: None,
                leading: Some(AppAutoPageBackButton.view_for_route(
                    &page.header_back_key(),
                    if DESKTOP_LAYOUT { 32.0 } else { 48.0 },
                    true,
                    "返回主页",
                    false,
                )),
                actions: vec![],
            },
            "settings.master.header",
            0.0,
        );
        let mut items = Vec::new();
        let query = self.query.trim().to_lowercase();
        let hit = |label: &str, subtitle: &str| {
            format!("{label} {subtitle}")
                .to_lowercase()
                .contains(&query)
        };
        let mut add_group = |name: &str, title: &str, rows: Vec<View>| {
            if !rows.is_empty() {
                items.push(text(
                    &format!("{ROOT}.{name}.title"),
                    title,
                    13.0,
                    ColorRole::Primary,
                    true,
                ));
                items.push(
                    View::group(format!("{ROOT}.{name}.items"), rows)
                        .with_navigation_group()
                        .with_layout(Layout {
                            stretch_children: true,
                            gap: if DESKTOP_LAYOUT { 2.0 } else { 8.0 },
                            ..Default::default()
                        }),
                );
            }
        };
        let categories = CATEGORIES
            .iter()
            .enumerate()
            .filter_map(|(index, (_, label))| {
                let (symbol, subtitle) = SECTIONS[index];
                hit(label, subtitle).then(|| {
                    tile(
                        &page.category_tab_key(index),
                        label,
                        subtitle,
                        symbol,
                        !wide,
                        &self.rows[index],
                    )
                })
            })
            .collect();
        add_group("app", "应用设置", categories);
        let links = LINKS
            .iter()
            .filter_map(|(key, label, symbol, subtitle)| {
                hit(label, subtitle).then(|| {
                    tile(
                        key,
                        label,
                        subtitle,
                        *symbol,
                        true,
                        &AppMasterDetailSelectionTransition::new(false, true),
                    )
                })
            })
            .collect();
        add_group("other", "其他", links);
        if items.is_empty() {
            items.push(supporting("settings.master.no-results", "没有匹配的设置"));
        }
        let inset = if DESKTOP_LAYOUT {
            AppDesktopSettingsList::INSET
        } else {
            20.0
        };
        let inner = (width - 2.0 * inset).max(1.0);
        items.push(vertical_spacer("settings.master.end", 16.0));
        let list = View::group("settings.master.items", items).with_layout(Layout {
            width: Some(inner),
            stretch_children: true,
            gap: 12.0,
            ..Default::default()
        });
        let scroll = View::new("settings.master.list", Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                width: Some(width),
                ..Default::default()
            })
            .with_children([centered_row("settings.master.inset", list, width)]);
        let mut children = vec![header];
        if DESKTOP_LAYOUT {
            let mut field = text_field(
                SEARCH,
                "搜索设置",
                &self.query,
                "搜索设置",
                Some(MaterialIcon::ManageSearch),
                inner,
                true,
            );
            field.layout.width = None;
            field.layout.grow = 1.0;
            let mut controls = vec![field];
            if !self.query.is_empty() {
                controls.push(
                    MaterialIconButton::new(CLEAR, "清空搜索", MaterialIcon::Close).page_action(),
                );
            }
            let row =
                View::group("settings.master.search-controls", controls).with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(inner),
                    gap: 4.0,
                    ..Default::default()
                });
            children.push(centered_row("settings.master.search-row", row, width));
        }
        children.push(vertical_spacer("settings.master.list.top", 16.0));
        children.push(scroll);
        View::group("settings.master.navigation", children).with_layout(Layout {
            stretch_children: true,
            ..Default::default()
        })
    }
}

fn tile(
    key: &str,
    label: &str,
    subtitle: &str,
    icon: MaterialIcon,
    arrow: bool,
    motion: &AppMasterDetailSelectionTransition,
) -> View {
    let glyph = |suffix: &str, icon| {
        let size = if DESKTOP_LAYOUT {
            AppDesktopSettingsList::ICON_SIZE
        } else {
            24.0
        };
        View::new(
            format!("{key}.{suffix}"),
            Widget::Icon {
                icon,
                size,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Default::default()
        })
    };
    let mut item = AppMasterDetailSelectionTile::new(label).leading(glyph("symbol", icon));
    if !DESKTOP_LAYOUT {
        item = item.subtitle(subtitle).min_tile_height(68.0);
    }
    if arrow {
        item = item.trailing(glyph("chevron", MaterialIcon::ChevronRight));
    }
    if DESKTOP_LAYOUT {
        item.single_line_view(key, motion, true)
    } else {
        item.view(key, motion, false)
    }
}

impl SettingsUi {
    pub(super) fn standard_view(
        &mut self,
        size: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
        settings: &AppSettings,
        reduced: bool,
    ) -> View {
        let detail_width = self.standard.prepare(
            size,
            self.page.selected_key(),
            theme,
            reduced,
            theme.device_pixel_ratio,
        );
        let inner = (detail_width - 64.0)
            .max(1.0)
            .min(AppDesktopSettingsList::CONTENT_WIDTH);
        let c = self.standard.controller.as_ref().unwrap();
        let wide = c.is_wide();
        let width = if wide {
            c.geometry().master.width as f32
        } else {
            size.width
        };
        let list = self.standard.list(&self.page, width, wide);
        if !wide && c.route().is_none() {
            return c.view(
                ROOT,
                list,
                View::group("settings.master.closed", []),
                AppMasterDetailSurfaces::default(),
            );
        }
        let categories = self.categories(settings, inner, theme, font, reduced);
        self.page.set_categories(categories);
        let header = pane_header_view(
            &AppMasterDetailPaneHeader {
                title: CATEGORIES[self.page.selected()].1.into(),
                subtitle: None,
                leading: (!wide).then(|| {
                    AppAutoPageBackButton.view(BACK, if DESKTOP_LAYOUT { 32.0 } else { 48.0 })
                }),
                actions: vec![
                    MaterialIconButton::new(
                        self.page.restore_key(),
                        "恢复默认",
                        MaterialIcon::SettingsBackupRestoreOutlined,
                    )
                    .page_action(),
                    MaterialIconButton::new(
                        self.page.save_key(),
                        "保存",
                        MaterialIcon::SaveOutlined,
                    )
                    .page_action(),
                ],
            },
            "settings.master.detail.header",
            0.0,
        );
        let body_width = detail_width.max(1.0);
        let body_height = (size.height
            - header
                .layout
                .height
                .unwrap_or(if DESKTOP_LAYOUT { 40.0 } else { 72.0 }))
        .max(1.0);
        let body = self.standard.fade.view(
            "settings.master.content",
            Size::new(body_width, body_height),
            |key| {
                let i = CATEGORIES.iter().position(|(id, _)| *id == key).unwrap();
                let mut section = self.page.categories[i].sections[0].clone();
                section.show_title = false;
                let content = View::group(
                    format!("settings.master.{key}.content"),
                    [
                        vertical_spacer(format!("settings.master.{key}.top"), 16.0),
                        section.view(&format!("settings.master.{key}.section")),
                        vertical_spacer(format!("settings.master.{key}.bottom"), 32.0),
                    ],
                )
                .with_layout(Layout {
                    width: Some(inner),
                    stretch_children: true,
                    ..Default::default()
                });
                View::new(self.page.category_scroll_key(i), Widget::Scroll).with_children([
                    centered_row(format!("settings.master.{key}.center"), content, body_width),
                ])
            },
        );
        let detail = View::group("settings.master.detail-page", [header, body]);
        self.standard.controller.as_ref().unwrap().view(
            ROOT,
            list,
            detail,
            AppMasterDetailSurfaces::default(),
        )
    }
}
