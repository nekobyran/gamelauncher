//! Browser chrome stays in AppWebPage. Only the detail panel owns its rows.
use super::{panels::*, *};
use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, GameLauncherStateView, MaterialIconButton, spacer,
};
use rustui::{
    core::{AbsolutePosition, Direction, MaterialIcon, Size, TextFormat, model::TextOverflow},
    flutterdesign::settings::{AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition},
    material::{Theme, measure_styled},
    render::{CpuRenderer, Rect, Size as DrawSize},
};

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
        ..Default::default()
    })
    .with_semantics_excluded()
}

fn tile(key: &str, label: &str, detail: Option<&str>, symbol: MaterialIcon) -> View {
    let mut row = AppMasterDetailSelectionTile::new(label).leading(icon(key, symbol));
    if let Some(detail) = detail {
        row = row.subtitle(detail);
    }
    row.view(
        key,
        &AppMasterDetailSelectionTransition::new(false, true),
        DESKTOP_LAYOUT,
    )
}

fn list(key: &str, rows: Vec<View>, width: f32, height: f32) -> View {
    View::new(key, Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        })
        .with_children([
            View::group(format!("{key}.rows"), rows).with_layout(Layout {
                width: Some(width),
                stretch_children: true,
                ..Default::default()
            }),
        ])
}

impl BrowserPanels {
    fn links(
        &mut self,
        favorites: bool,
        size: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let (entries, key, symbol, empty_title, description) = if favorites {
            (
                &self.favorites,
                "browser-bookmarks",
                MaterialIcon::Star,
                "还没有收藏",
                "用工具栏的星标把当前页面加入收藏。",
            )
        } else {
            (
                &self.history,
                "browser-history",
                MaterialIcon::Public,
                "还没有历史",
                "打开过的网页会记录在共享历史里。",
            )
        };
        let Size { width, height } = size;
        if let Some(error) = entries.error.as_deref() {
            let title = if favorites {
                "收藏不可用"
            } else {
                "历史不可用"
            };
            return GameLauncherStateView::new(key, MaterialIcon::ErrorOutline, title, error)
                .view(width, height, theme, font);
        }
        if entries.rows.is_empty() {
            if entries.loading.is_some() {
                return View::new(
                    key,
                    Widget::ProgressBar {
                        label: "正在读取".into(),
                        value: None,
                        track: ColorRole::SurfaceContainerHighest,
                        thickness: 4.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(4.0),
                    ..Default::default()
                });
            }
            return GameLauncherStateView::new(
                key,
                if favorites {
                    MaterialIcon::StarOutline
                } else {
                    MaterialIcon::History
                },
                empty_title,
                description,
            )
            .view(width, height, theme, font);
        }
        // Match the original ListView.builder. Construct only visible rows,
        // including two rows on each side for smooth scrolling.
        let row_height = if DESKTOP_LAYOUT {
            theme.text_dp(38.0) + 8.0
        } else {
            (theme.text_dp(44.0) + 16.0).max(72.0)
        };
        self.links_list.row_height = f64::from(row_height);
        self.links_list.view_sized(
            key,
            entries.rows.len(),
            self.link_scroll,
            height.into(),
            width.into(),
            |index| {
                let entry = &entries.rows[index];
                let title = if entry.title.trim().is_empty() {
                    &entry.url
                } else {
                    &entry.title
                };
                let host = if entry.host.is_empty() {
                    "本地"
                } else {
                    entry.host.as_str()
                };
                let row_key = format!("browser-open-{}", entry.id);
                let mut open = AppMasterDetailSelectionTile::new(title)
                    .subtitle(host)
                    .leading(icon(&row_key, symbol))
                    .min_tile_height(row_height)
                    .single_line_view(
                        &row_key,
                        &AppMasterDetailSelectionTransition::new(false, true),
                        DESKTOP_LAYOUT,
                    );
                if !favorites {
                    return open;
                }
                open.layout.grow = 1.0;
                let delete = MaterialIconButton::new(
                    format!("browser-remove-{}", entry.id),
                    "移除收藏",
                    MaterialIcon::DeleteOutline,
                )
                .disabled(!self.bookmark_ready())
                .page_action();
                View::group(format!("browser-favorite-{}", entry.id), [open, delete]).with_layout(
                    Layout {
                        direction: Direction::Row,
                        width: Some(width),
                        ..Default::default()
                    },
                )
            },
        )
    }

    fn storage(&self, size: Size, ready: bool) -> View {
        let mut rows = Vec::new();
        if let Some(message) = &self.notice {
            rows.push(
                View::text("browser-storage-result", message, 12.0).with_layout(Layout {
                    padding: 12.0,
                    ..Default::default()
                }),
            );
        }
        for (key, symbol, action) in STORAGE_ROWS {
            let disabled = if !action.available() {
                Some(format!("这台设备不支持{}", action.label()))
            } else if self.storage_busy() {
                Some("操作进行中".into())
            } else if matches!(action, Clear::Engine(_)) && !ready {
                Some("网页引擎尚未就绪".into())
            } else {
                None
            };
            let mut control = tile(key, action.label(), disabled.as_deref(), symbol);
            if disabled.is_some() {
                control = control.disabled(true).with_opacity(0.6);
            }
            rows.push(control);
        }
        let platform = if cfg!(target_os = "android") {
            "Android WebView"
        } else if cfg!(windows) {
            "Windows WebView2"
        } else {
            "当前平台未提供网页数据管理接口"
        };
        rows.push(
            View::text(
                "browser-engine-capabilities",
                format!("引擎能力\n{platform}"),
                13.0,
            )
            .with_layout(Layout {
                padding: 16.0,
                ..Default::default()
            }),
        );
        list("browser-storage", rows, size.width, size.height)
    }

    pub(super) fn status_view(&mut self, message: Option<&str>, width: f32) -> View {
        let child = match message {
            None => View::group("browser-status-none", []).with_layout(Layout {
                width: Some(width),
                height: Some(0.0),
                ..Default::default()
            }),
            Some(text) => {
                let label = View::text(
                    "browser-notice",
                    text,
                    if DESKTOP_LAYOUT { 13.0 } else { 14.0 },
                )
                .with_text_format(TextFormat {
                    overflow: TextOverflow::Ellipsis,
                    ..Default::default()
                })
                .with_layout(Layout {
                    grow: 1.0,
                    ..Default::default()
                });
                let close = MaterialIconButton::new(
                    "browser-close-notice",
                    "关闭提示",
                    MaterialIcon::Close,
                )
                .page_action();
                let strip = View::new(
                    "browser-status",
                    Widget::Surface {
                        color: ColorRole::SurfaceContainerHighest,
                        radius: 12.0,
                    },
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some((width - 32.0).max(1.0)),
                    gap: 8.0,
                    padding: 8.0,
                    ..Default::default()
                })
                .with_children([
                    icon("browser-info", MaterialIcon::InfoOutline),
                    label,
                    close,
                ]);
                View::group(
                    "browser-status-strip",
                    [spacer("browser-status-indent", 16.0), strip],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(width),
                    ..Default::default()
                })
            }
        };
        self.status.intrinsic(
            "browser-status-switch",
            message.unwrap_or_default(),
            child,
            width,
            self.reduced,
        )
    }

    pub(super) fn overlay(
        &mut self,
        panel: Panel,
        area: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
        ready: bool,
    ) -> View {
        let width = (area.width * 0.92).min(420.0);
        let title_height = if DESKTOP_LAYOUT { 48.0 } else { 64.0 };
        let size = Size::new(width, (area.height - title_height - 1.0).max(1.0));
        let content = match panel {
            Panel::History | Panel::Favorites => {
                self.links(panel == Panel::Favorites, size, theme, font)
            }
            Panel::Downloads => self
                .downloads
                .panel_view(size.width, size.height, theme, font),
            Panel::Storage => self.storage(size, ready),
        };
        let details = self.detail.view(
            "browser-panel-switch",
            panel.title(),
            content,
            size,
            self.reduced,
        );
        let title = View::text(
            "browser-panel-title",
            panel.title(),
            if DESKTOP_LAYOUT { 14.0 } else { 16.0 },
        )
        .with_text_format(TextFormat {
            weight: 500.0,
            ..Default::default()
        })
        .with_layout(Layout {
            grow: 1.0,
            ..Default::default()
        });
        let close = MaterialIconButton::new(CLOSE, "关闭", MaterialIcon::Close).page_action();
        let header = View::group(
            "browser-panel-header",
            [
                spacer("browser-panel-start", 16.0),
                title,
                close,
                spacer("browser-panel-end", 8.0),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(title_height),
            width: Some(width),
            ..Default::default()
        });
        let line = View::new(
            "browser-panel-rule",
            Widget::Surface {
                color: ColorRole::OutlineVariant,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            height: Some(1.0),
            width: Some(width),
            ..Default::default()
        });
        let surface = View::new(
            "browser-panel",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(area.height),
            absolute: Some(AbsolutePosition {
                left: area.width - width,
                top: 0.0,
            }),
            ..Default::default()
        })
        .with_children([header, line, details]);
        let fill = Layout {
            width: Some(area.width),
            height: Some(area.height),
            absolute: Some(AbsolutePosition::default()),
            ..Default::default()
        };
        let veil = View::new(
            "browser-panel-scrim",
            Widget::Surface {
                color: ColorRole::Scrim,
                radius: 0.0,
            },
        )
        .with_surface_alpha(0.24)
        .with_layout(fill.clone());
        let dismiss = View::new(
            SCRIM,
            Widget::HitTarget {
                label: "关闭面板".into(),
            },
        )
        .with_layout(Layout {
            width: Some(area.width - width),
            ..fill.clone()
        });
        let t = self.open.channels().effects.value as f32;
        let panel =
            View::group("browser-panel-overlay", [veil, dismiss, surface]).with_layout(fill);
        if t >= 1.0 {
            panel
        } else {
            panel
                .with_opacity(t)
                .with_visual_offset(0.0, area.height * 0.04 * (1.0 - t))
        }
    }

    pub(super) fn mount_menu(
        &mut self,
        base: View,
        size: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        if !self.menu.is_visible() {
            return base;
        }
        let window = Rect::new(0.0, 0.0, size.width.into(), size.height.into());
        let mut measure = |label: &str, size: f32| {
            let s = measure_styled(font, theme, label, size, None, None);
            DrawSize::new(s.width.into(), s.height.into())
        };
        let layout = self.menu.geometry(
            self.anchor,
            window,
            Default::default(),
            DESKTOP_LAYOUT,
            theme.config.text_scale.into(),
            &mut measure,
        );
        match self.menu.overlay_view(MENU, window, &layout, &mut measure) {
            Some(menu) => View::group("browser-menu-root", [base, menu]).with_layout(Layout {
                width: Some(size.width),
                height: Some(size.height),
                ..Default::default()
            }),
            None => base,
        }
    }
}
