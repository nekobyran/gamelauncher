//! Composition of the Flutter merged catalogue page from shared components.
//!
//! Remote cover decoding and the independent detail/browser routes are not yet
//! available in this host. The list therefore uses the source placeholder for
//! covers and keeps entry cards display-only instead of inventing detail data.

use std::time::Duration;

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::TextOverflow,
    },
    flutterdesign::{
        layouts::{
            AppCategory, AppCategoryBar, AppCategoryBarViewOptions, AppResponsiveGrid,
            AppResponsiveGridConfig, GridPadding,
        },
        settings::{AppHeaderEnvironment, AppPageHeader},
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

use crate::{
    cover_loader::{CoverLoader, CoverPreview},
    game_launcher_layout::{
        GameLauncherStateView, MaterialButton, MaterialIconButton, adaptive_horizontal_padding,
        adaptive_vertical_padding,
    },
    resource_catalog_service::{CatalogRecord, ResourceCatalogSourcePage},
    resources_controller::ResourcesController,
};

const CATALOG_BAR: &str = "gamelauncher.resources-categories";
const CATALOG_GRID: &str = "resources-grid";
const PAGE_MAX_WIDTH: f32 = 1440.0;
const HEADER_HEIGHT: f32 = 70.0;

pub struct ResourcesUi {
    bar: AppCategoryBar,
    grid: AppResponsiveGrid,
    covers: CoverLoader,
    open_request: Option<(CatalogRecord, String)>,
}

impl ResourcesUi {
    pub fn new() -> Self {
        Self {
            bar: AppCategoryBar::new(
                CATALOG_BAR,
                vec![
                    AppCategory {
                        key: "works".into(),
                        label: "作品".into(),
                    },
                    AppCategory {
                        key: "guides".into(),
                        label: "攻略".into(),
                    },
                ],
                0,
            ),
            grid: AppResponsiveGrid::new(AppResponsiveGridConfig {
                min_item_width: 160.0,
                max_item_width: 220.0,
                hysteresis: 48.0,
                min_columns: 1,
                max_columns: 8,
                cross_axis_spacing: 14.0,
                main_axis_spacing: 14.0,
                padding: GridPadding::new(16.0, 8.0, 16.0, 16.0),
                item_extent: 236.0,
                scale_with_text: false,
                ..AppResponsiveGridConfig::default()
            }),
            covers: CoverLoader::new(),
            open_request: None,
        }
    }

    pub fn take_open_request(&mut self) -> Option<(CatalogRecord, String)> {
        self.open_request.take()
    }

    pub fn poll_covers(&mut self) -> bool {
        self.covers.poll()
    }

    pub fn covers_busy(&self) -> bool {
        self.covers.is_busy()
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        controller: &mut ResourcesController,
        reduce_motion: bool,
    ) -> bool {
        if let Command::Click { key } = command
            && key.starts_with("resource-card-")
            && let Some(record) = controller
                .records()
                .iter()
                .find(|record| format!("resource-card-{}-{}", record.provider, record.id) == *key)
        {
            self.open_request = Some((record.clone(), controller.query().to_string()));
            return true;
        }
        if let Some(index) = self.bar.handle_command(command) {
            controller.select_mode(index);
            self.bar.set_selected(index, reduce_motion);
            return true;
        }
        match command {
            Command::ChangeText { key, value } if key == "resources-search-field" => {
                controller.on_query_changed(value.clone());
                true
            }
            Command::Click { key } if key == "resources-refresh" => {
                if !controller.loading() {
                    controller.reload();
                    return true;
                }
                false
            }
            Command::Click { key } if key == "resources-clear-search" => {
                controller.clear_query();
                true
            }
            Command::Click { key } if key == "resources-clear-tag" => {
                controller.clear_tag();
                true
            }
            Command::Click { key } if key == "resources-retry" => {
                controller.reload();
                true
            }
            Command::Click { key } if key == "resources-load-more" => {
                if controller.has_more() && !controller.loading_more() {
                    controller.load_more();
                    return true;
                }
                false
            }
            Command::Click { key } if key == "resources-retry-failed" => {
                if !controller.is_retrying_any() {
                    controller.retry_failed();
                    return true;
                }
                false
            }
            Command::Click { key } if key.starts_with("resources-retry-") => {
                let provider = key.trim_start_matches("resources-retry-");
                if !provider.is_empty() && !provider.contains('-') && !controller.is_retrying_any()
                {
                    controller.retry_source(provider);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.bar.needs_animation() || self.grid.is_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let was_animating = self.is_animating();
        self.bar.advance(elapsed, reduce_motion);
        self.grid.advance(elapsed);
        was_animating || self.is_animating()
    }

    pub fn view_page(
        &mut self,
        controller: &ResourcesController,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
        scale_factor: f64,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let selected = usize::from(controller.guide_mode());
        if self.bar.selected_index != selected {
            self.bar.set_selected(selected, reduce_motion);
        }

        let mut header = AppPageHeader::new("资源");
        header.actions = vec![
            MaterialButton::new("resources-downloads", "下载管理", ButtonStyle::Text)
                .icon(MaterialIcon::DownloadOutlined)
                .view(),
            MaterialIconButton::new("resources-refresh", "重新读取资源库", MaterialIcon::Refresh)
                .disabled(controller.loading())
                .view(),
        ];
        let header = header.view_with_options(
            "resources-header",
            AppHeaderEnvironment {
                desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
                ..AppHeaderEnvironment::default()
            },
        );

        let outer_padding = adaptive_horizontal_padding(width);
        let body_width = width.min(PAGE_MAX_WIDTH);
        let inner_width = (body_width - 2.0 * outer_padding).max(1.0);
        let body_height = (height - HEADER_HEIGHT).max(1.0);
        let top_padding = adaptive_vertical_padding(width);
        let inner_height = (body_height - top_padding - 32.0).max(1.0);

        let format = AppCategoryBar::label_format(true);
        let label_size = AppCategoryBar::label_size(true);
        let mut max_label_height = 0.0_f32;
        let label_widths: Vec<f64> = self
            .bar
            .categories
            .iter()
            .map(|category| {
                let measured =
                    measure_styled(font, theme, &category.label, label_size, None, Some(format));
                max_label_height = max_label_height.max(measured.height);
                f64::from(measured.width)
            })
            .collect();
        let bar_height = AppCategoryBar::bar_height(true, f64::from(max_label_height)) as f32;
        let bar = self.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: f64::from(inner_width),
                label_widths: &label_widths,
                max_label_height: f64::from(max_label_height),
                desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
                rtl: false,
                actions_width: 0.0,
                transparent_window: false,
            },
            Vec::new(),
        );

        let search = search_row(controller, inner_width);
        let search_height = 64.0;
        let tag_height = if controller.tag_label().is_some() {
            32.0
        } else {
            0.0
        };
        let after_header = (inner_height - bar_height - search_height - tag_height).max(0.0);
        let status = if !controller.loading() && controller.error().is_none() {
            Some(status_bar(controller, inner_width))
        } else {
            None
        };
        let status_height = status.as_ref().map_or(0.0, |(_, height)| *height);
        let content_height = (after_header - status_height).max(1.0);
        let body = if controller.loading() {
            loading_view(inner_width, content_height)
        } else if let Some(error) = controller.error() {
            GameLauncherStateView::new(
                "resources-state",
                MaterialIcon::CloudOff,
                "资源库不可用",
                error,
            )
            .action(
                MaterialButton::new(
                    "resources-retry",
                    "重试全部来源",
                    ButtonStyle::Filled,
                )
                .icon(MaterialIcon::Refresh)
                .view(),
            )
            .view(inner_width, content_height, theme, font)
        } else if controller.records().is_empty() {
            let guide_empty = controller.guide_mode() && controller.query().is_empty();
            let title = if guide_empty {
                "暂无攻略作品"
            } else {
                "没有匹配的条目"
            };
            let description = if guide_empty {
                if controller.has_more() {
                    "本页没有可显示的作品，可继续加载下一页攻略。".to_string()
                } else {
                    "攻略库当前没有返回带攻略的作品，请稍后重试或按作品名搜索。".to_string()
                }
            } else if controller.query().is_empty() {
                "三个作品索引都没有返回条目，请切换分类或刷新。".to_string()
            } else {
                format!("没有匹配“{}”的作品，请换个关键字。", controller.query())
            };
            let mut state = GameLauncherStateView::new(
                "resources-state",
                if guide_empty {
                    MaterialIcon::MenuBookOutlined
                } else {
                    MaterialIcon::SearchOff
                },
                title,
                &description,
            );
            if controller.has_more() {
                state = state.action(
                    MaterialButton::new("resources-load-more", "加载更多", ButtonStyle::Filled)
                        .icon(MaterialIcon::ExpandMore)
                        .view(),
                );
            }
            state.view(inner_width, content_height, theme, font)
        } else {
            self.grid_view(
                controller,
                inner_width,
                content_height,
                theme,
                reduce_motion,
                scale_factor,
            )
        };

        let mut inner_children = vec![bar, search];
        if let Some(label) = controller.tag_label() {
            inner_children.push(tag_row(label, inner_width));
        }
        inner_children.push(
            View::new("resources-body-slot", Widget::Group)
                .with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(content_height),
                    ..Layout::default()
                })
                .with_children([body]),
        );
        if let Some((view, status_height)) = status {
            inner_children.push(
                View::group("resources-status-slot", [view]).with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(status_height),
                    ..Layout::default()
                }),
            );
        }
        let inner = View::group("resources-body-content", inner_children).with_layout(Layout {
            width: Some(inner_width),
            height: Some(inner_height),
            ..Layout::default()
        });
        let body = View::group(
            "resources.body",
            [
                vertical_gap("resources.body.padding-top", top_padding),
                centered_row(
                    "resources.body.center",
                    width,
                    body_width,
                    inner,
                ),
                vertical_gap("resources.body.padding-bottom", 32.0),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(body_height),
            grow: 1.0,
            ..Layout::default()
        });

        View::new(
            "resources.surface",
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
        .with_children([header, body])
    }

    fn grid_view(
        &mut self,
        controller: &ResourcesController,
        width: f32,
        height: f32,
        theme: &Theme,
        reduce_motion: bool,
        scale_factor: f64,
    ) -> View {
        let records = controller.records();
        let keys: Vec<String> = records
            .iter()
            .map(|record| format!("resource-card-{}-{}", record.provider, record.id))
            .collect();
        let layout = self.grid.layout_keyed(
            f64::from(width),
            &keys,
            None,
            f64::from(theme.config.text_scale),
            false,
            reduce_motion,
        );
        let item_width = layout.item_width as f32;
        for record in records {
            self.covers.request(&record.cover_url);
        }
        let children = records
            .iter()
            .map(|record| {
                let preview =
                    self.covers
                        .preview(&record.cover_url, item_width, 160.0, scale_factor);
                catalog_card(record, item_width, preview)
            })
            .collect();
        self.grid.view(
            CATALOG_GRID,
            children,
            None,
            rustui::flutterdesign::layouts::AppResponsiveGridViewOptions {
                viewport: rustui::core::Size::new(width, height),
                text_scale: f64::from(theme.config.text_scale),
                rtl: false,
                reduce_motion,
            },
        )
    }
}

fn search_row(controller: &ResourcesController, width: f32) -> View {
    let hint = if controller.guide_mode() {
        "按作品名搜索攻略"
    } else {
        "同时搜索 VNDB、DLsite、NextMoe"
    };
    let mut row_children = vec![
        View::new(
            "resources-search-field",
            Widget::Input {
                label: "搜索资源".into(),
                value: controller.query().into(),
                hint: hint.into(),
                multiline: false,
            },
        )
        .with_input_prefix_icon(MaterialIcon::Search)
        .with_layout(Layout {
            height: Some(48.0),
            grow: 1.0,
            ..Layout::default()
        }),
    ];
    if !controller.query().is_empty() {
        row_children.push(
            MaterialIconButton::new(
                "resources-clear-search",
                "清空搜索",
                MaterialIcon::Close,
            )
            .view(),
        );
    }
    let row = View::group(
        "resources-search.row",
        [
            horizontal_gap("resources-search.padding-start", 16.0),
            View::group("resources-search.controls", row_children).with_layout(Layout {
                direction: Direction::Row,
                grow: 1.0,
                ..Layout::default()
            }),
            horizontal_gap("resources-search.padding-end", 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(48.0),
        direction: Direction::Row,
        ..Layout::default()
    });
    View::group(
        "resources-search",
        [
            vertical_gap("resources-search.padding-top", 8.0),
            row,
            vertical_gap("resources-search.padding-bottom", 8.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(64.0),
        ..Layout::default()
    })
}

fn tag_row(label: &str, width: f32) -> View {
    View::group(
        "resources-tag",
        [
            horizontal_gap("resources-tag.padding-start", 16.0),
            text(
                "resources-tag-label",
                &format!("NextMoe 标签：{label}"),
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            MaterialButton::new("resources-clear-tag", "清除", ButtonStyle::Text).view(),
            horizontal_gap("resources-tag.padding-end", 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(32.0),
        direction: Direction::Row,
        ..Layout::default()
    })
}

fn loading_view(width: f32, height: f32) -> View {
    let spinner = circular_progress("resources-loading-indicator", 40.0);
    View::group(
        "resources-loading",
        [
            View::group("resources-loading.inset-top", []).with_layout(Layout {
                height: Some(((height - 40.0) / 2.0).max(0.0)),
                ..Layout::default()
            }),
            centered_row("resources-loading.center", width, 40.0, spinner),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
}

fn state_view(
    font: &mut CpuRenderer,
    theme: &Theme,
    width: f32,
    height: f32,
    icon: MaterialIcon,
    title: &str,
    description: &str,
    action: Option<(&str, &str, MaterialIcon)>,
) -> View {
    let inner_width = (width - 48.0).max(1.0);
    let (title_size, title_line) = rustui::flutterdesign::theme::AppDesktopDensity::HEADING;
    let (body_size, body_line) = rustui::flutterdesign::theme::AppDesktopDensity::BODY;
    let title_format = TextFormat {
        weight: 400.0,
        line_height: Some(title_line / title_size),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    };
    let measured_title = measure_styled(
        font,
        theme,
        title,
        title_size,
        Some(inner_width),
        Some(title_format),
    );
    let description_width = inner_width.min(680.0);
    let mut children = vec![
        centered(
            "resources-state.icon",
            inner_width,
            72.0,
            View::new(
                "resources-state.icon.surface",
                Widget::Surface {
                    color: ColorRole::SecondaryContainer,
                    radius: 36.0,
                },
            )
            .with_layout(Layout {
                width: Some(72.0),
                height: Some(72.0),
                ..Layout::default()
            })
            .with_children([View::new(
                "resources-state.icon.glyph",
                Widget::Icon {
                    icon,
                    size: 36.0,
                    color: ColorRole::OnSecondaryContainer,
                },
            )
            .with_layout(Layout {
                width: Some(72.0),
                height: Some(72.0),
                ..Layout::default()
            })
            .with_semantics_excluded()]),
        ),
        fixed_gap("resources-state.gap-icon", 24.0),
        centered(
            "resources-state.title",
            inner_width,
            f64::from(measured_title.width).clamp(1.0, f64::from(inner_width)) as f32,
            text(
                "resources-state.title.text",
                title,
                title_size,
                ColorRole::OnSurface,
                true,
            )
            .with_text_format(title_format),
        ),
        fixed_gap("resources-state.gap-title", 8.0),
        centered(
            "resources-state.description",
            inner_width,
            description_width,
            text(
                "resources-state.description.text",
                description,
                body_size,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(body_line / body_size),
                platform_even_leading: true,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                width: Some(description_width),
                ..Layout::default()
            }),
        ),
    ];
    if let Some((key, label, action_icon)) = action {
        children.push(fixed_gap("resources-state.gap-action", 24.0));
        let button = MaterialButton::new(key, label, ButtonStyle::Filled)
            .icon(action_icon)
            .view();
        children.push(centered_row(
            "resources-state.action",
            inner_width,
            0.0,
            button,
        ));
    }
    View::group("resources-state", children).with_layout(Layout {
        width: Some(width),
        height: Some(height),
        padding: 24.0,
        ..Layout::default()
    })
}

fn centered(key: &str, available: f32, child_width: f32, child: View) -> View {
    let left = ((available - child_width) / 2.0).max(0.0);
    View::group(
        key,
        [
            View::group(format!("{key}.leading-space"), []).with_layout(Layout {
                width: Some(left),
                ..Layout::default()
            }),
            child,
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(available),
        ..Layout::default()
    })
}

fn fixed_gap(key: &str, height: f32) -> View {
    View::group(key, []).with_layout(Layout {
        height: Some(height),
        ..Layout::default()
    })
}

fn vertical_gap(key: &str, height: f32) -> View {
    View::group(key, []).with_layout(Layout {
        width: Some(0.0),
        height: Some(height),
        ..Layout::default()
    })
}

fn horizontal_gap(key: &str, width: f32) -> View {
    View::group(key, []).with_layout(Layout {
        width: Some(width),
        height: Some(0.0),
        ..Layout::default()
    })
}

fn centered_row(key: &str, available: f32, _child_width: f32, child: View) -> View {
    View::group(
        key,
        [
            View::group(format!("{key}.leading"), []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            child,
            View::group(format!("{key}.trailing"), []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(available.max(1.0)),
        direction: Direction::Row,
        ..Layout::default()
    })
}

fn status_bar(controller: &ResourcesController, width: f32) -> (View, f32) {
    let failed: Vec<&ResourceCatalogSourcePage> = controller
        .sources()
        .iter()
        .filter(|source| source.failure.is_some())
        .collect();
    if failed.is_empty() && !controller.has_more() && !controller.loading_more() {
        return (View::group("resources-status", []), 0.0);
    }
    let mut rows = Vec::new();
    let mut content_height = 0.0;
    if !failed.is_empty() {
        content_height += 32.0;
        let mut failures = Vec::new();
        for source in &failed {
            let retrying = controller.is_retrying(&source.provider.id);
            failures.push(
                View::group(
                    format!("resources-failed-{}", source.provider.id),
                    [
                        text(
                            &format!("resources-failed-{}.label", source.provider.id),
                            &format!("{} 加载失败", source.provider.label),
                            12.0,
                            ColorRole::Error,
                            false,
                        ),
                        MaterialButton::new(
                            format!("resources-retry-{}", source.provider.id),
                            if retrying { "重试中" } else { "重试" },
                            ButtonStyle::Text,
                        )
                        .disabled(retrying || controller.is_retrying_any())
                        .view(),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    gap: 4.0,
                    ..Layout::default()
                }),
            );
        }
        if failed.len() > 1 {
            failures.push(
                MaterialButton::new(
                    "resources-retry-failed",
                    "重试全部失败来源",
                    ButtonStyle::Text,
                )
                .disabled(controller.is_retrying_any())
                .view(),
            );
        }
        rows.push(status_row(
            "resources-failed-row",
            width,
            32.0,
            View::group("resources-failed-list", failures).with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        ));
    }
    if controller.loading_more() {
        content_height += 64.0;
        let spinner = circular_progress("resources-loading-more-indicator", 40.0);
        let padded = View::group(
            "resources-loading-more",
            [
                vertical_gap("resources-loading-more.padding-top", 12.0),
                centered_row("resources-loading-more.center", (width - 32.0).max(1.0), 0.0, spinner),
                vertical_gap("resources-loading-more.padding-bottom", 12.0),
            ],
        )
        .with_layout(Layout {
            width: Some((width - 32.0).max(1.0)),
            height: Some(64.0),
            ..Layout::default()
        });
        rows.push(status_row("resources-loading-more-row", width, 64.0, padded));
    } else if controller.has_more() {
        content_height += 32.0;
        let button = MaterialButton::new("resources-load-more", "加载更多", ButtonStyle::Outlined)
            .icon(MaterialIcon::ExpandMore)
            .view();
        let centered = centered_row(
            "resources-load-more-center",
            (width - 32.0).max(1.0),
            0.0,
            button,
        );
        rows.push(status_row("resources-load-more-row", width, 32.0, centered));
    }
    let total_height = content_height + 16.0;
    rows.push(vertical_gap("resources-status.padding-bottom", 16.0));
    let group = View::group("resources-status", rows).with_layout(Layout {
        width: Some(width),
        height: Some(total_height),
        ..Layout::default()
    });
    (group, total_height)
}

fn status_row(key: &str, width: f32, height: f32, child: View) -> View {
    View::group(
        key,
        [
            horizontal_gap(&format!("{key}.padding-start"), 16.0),
            child,
            horizontal_gap(&format!("{key}.padding-end"), 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        ..Layout::default()
    })
}

fn circular_progress(key: &str, size: f32) -> View {
    AppExpressiveButton::new("", ButtonStyle::Text)
        .loading(true)
        .width(size)
        .view(key)
        .with_scale(size / 18.0, size / 18.0, 24.0, 24.0)
}

fn catalog_card(record: &CatalogRecord, width: f32, preview: Option<CoverPreview>) -> View {
    let card_key = format!("resource-card-{}-{}", record.provider, record.id);
    let cover = if let Some(preview) = preview {
        View::new(
            format!("{card_key}.cover"),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: preview.rgba,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            ..Layout::default()
        })
        .with_semantic_value(record.title.clone())
    } else {
        View::new(
            format!("{card_key}.cover"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHighest,
                radius: 20.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([View::new(
            format!("{card_key}.cover.placeholder"),
            Widget::Icon {
                icon: MaterialIcon::ImageNotSupportedOutlined,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            ..Layout::default()
        })
        .with_semantics_excluded()])
    };
    let title = text(
        &format!("{card_key}.title"),
        &record.title,
        14.0,
        ColorRole::OnSurface,
        false,
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    });
    let subtitle = text(
        &format!("{card_key}.subtitle"),
        &card_subtitle(record),
        12.0,
        ColorRole::OnSurfaceVariant,
        false,
    )
    .with_text_format(TextFormat {
        weight: 400.0,
        line_height: Some(16.0 / 12.0),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    });
    let content = View::group(
        format!("{card_key}.labels.content"),
        [title, fixed_gap(&format!("{card_key}.labels.gap"), 2.0), subtitle],
    )
    .with_layout(Layout {
        direction: Direction::Column,
        grow: 1.0,
        stretch_children: true,
        ..Layout::default()
    });
    let labels = View::group(
        format!("{card_key}.labels"),
        [
            fixed_gap(&format!("{card_key}.labels.padding-top"), 8.0),
            View::group(
                format!("{card_key}.labels.row"),
                [
                    horizontal_gap(&format!("{card_key}.labels.padding-start"), 12.0),
                    content,
                    horizontal_gap(&format!("{card_key}.labels.padding-end"), 12.0),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(width),
                stretch_children: false,
                ..Layout::default()
            }),
            fixed_gap(&format!("{card_key}.labels.padding-bottom"), 12.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        stretch_children: true,
        ..Layout::default()
    });
    let surface = View::new(
        format!("{card_key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_layout(Layout {
        width: Some(width),
        height: Some(236.0),
        gap: 0.0,
        ..Layout::default()
    })
    .with_children([cover, labels]);
    View::new(
        card_key,
        Widget::HitTarget {
            label: format!("打开 {} 的详情", record.title),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(236.0),
        ..Layout::default()
    })
    .with_children([surface])
}

fn card_subtitle(record: &CatalogRecord) -> String {
    let mut providers = Vec::new();
    for reference in record.references() {
        let label = provider_label(&reference.provider);
        if !providers.iter().any(|existing| existing == &label) {
            providers.push(label.to_string());
        }
    }
    let mut parts = providers;
    if let Some(developer) = record
        .developer
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        parts.push(developer.into());
    }
    if let Some(released) = record.released.as_deref().filter(|value| !value.is_empty()) {
        parts.push(released.into());
    }
    if parts.is_empty() {
        record.id.clone()
    } else {
        parts.join(" · ")
    }
}

fn provider_label(provider: &str) -> &str {
    match provider {
        "vndb" => "VNDB",
        "dlsite" => "DLsite",
        "nextmoe" => "NextMoe",
        other => other,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::{
        core::{Size, UiTree},
        material::{Density, ThemeConfig},
    };
    use serde_json::{Value, json};
    use std::thread;

    use crate::resource_catalog_service::CatalogService;

    fn service(fail: bool) -> CatalogService {
        CatalogService::from_fn(move |raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            let method = request["method"].as_str().unwrap_or_default();
            let args = &request["arguments"];
            match method {
                "catalog.providers" => json!({"ok": true, "error": null, "result": {"providers": [
                    {"id": "vndb", "label": "VNDB", "home": "https://vndb.org/"},
                    {"id": "dlsite", "label": "DLsite", "home": "https://www.dlsite.com/"},
                    {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
                ]}}).to_string(),
                "search.sources" => json!({"ok": true, "error": null, "result": {"sources": []}}).to_string(),
                "catalog.list" if fail => json!({"ok": false, "result": null, "error": {"code": "transport_network", "message": "离线"}}).to_string(),
                "catalog.list" => {
                    let provider = args["provider"].as_str().unwrap_or_default();
                    let query = args["query"].as_str().unwrap_or_default();
                    let (id, title) = match (provider, query) {
                        ("vndb", "") => ("v120", "Shared Work"),
                        ("dlsite", "") => ("RJ012345", "Shared Work"),
                        ("nextmoe", "") => ("86", "拼接测试"),
                        (_, query) => ("99", query),
                    };
                    let mut item = json!({
                        "id": id, "provider": provider, "title": title,
                        "coverUrl": "", "sourceUrl": ""
                    });
                    if provider == "nextmoe" && query.is_empty() {
                        item["links"] = json!([
                            {"label": "VNDB", "url": "https://vndb.org/v120"},
                            {"label": "DLsite", "url": "https://www.dlsite.com/maniax/fsr/=/language/jp/RJ012345"}
                        ]);
                    }
                    json!({"ok": true, "error": null, "result": {
                        "provider": provider, "query": query, "page": 1, "limit": 30,
                        "hasMore": false, "items": [item]
                    }}).to_string()
                }
                "catalog.guideWorks" => json!({"ok": true, "error": null, "result": {
                    "provider": "nextmoe", "page": 1, "hasMore": false,
                    "items": [{"id": "g1", "provider": "nextmoe", "title": "Guided Work",
                               "coverUrl": "", "sourceUrl": ""}]
                }}).to_string(),
                other => panic!("unexpected method {other}"),
            }
        })
    }

    fn ready(fail: bool) -> ResourcesController {
        let mut controller = ResourcesController::with_service(service(fail));
        controller.activate();
        for _ in 0..2000 {
            controller.poll(Duration::ZERO);
            if !controller.is_busy() {
                return controller;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("catalog did not settle");
    }

    fn layout_view(
        view: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> UiTree {
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("catalog view has unique keys");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("catalog view lays out");
        tree
    }

    #[test]
    fn shared_page_header_categories_grid_and_merged_cards_lay_out() {
        let controller = ready(false);
        assert_eq!(
            controller.records().len(),
            1,
            "bridge merges both shared identities"
        );
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut ui = ResourcesUi::new();
        let view = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(view, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        for key in [
            "resources-header.title",
            CATALOG_BAR,
            "resources-search-field",
            CATALOG_GRID,
            "resource-card-vndb-v120",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing {key}"
            );
        }
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == "VNDB · DLsite · NextMoe")
        }));
        assert!(
            snapshot
                .nodes
                .iter()
                .any(
                    |node| matches!(&node.widget, Widget::ProgressBar { value: None, .. }) == false
                )
        );
    }

    #[test]
    fn typing_and_clearing_drive_the_controlled_search_field() {
        let mut controller = ready(false);
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut ui = ResourcesUi::new();
        assert!(ui.handle_command(
            &Command::ChangeText {
                key: "resources-search-field".into(),
                value: "alpha".into(),
            },
            &mut controller,
            false,
        ));
        assert_eq!(controller.query(), "alpha");
        assert!(
            controller.is_busy(),
            "the 320ms timer owns the search update"
        );
        let view = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(view, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == "resources-clear-search")
        );
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Input { value, hint, .. }
                if value == "alpha" && hint == "同时搜索 VNDB、DLsite、NextMoe")
        }));

        assert!(ui.handle_command(
            &Command::Click {
                key: "resources-clear-search".into()
            },
            &mut controller,
            false,
        ));
        assert!(controller.query().is_empty());
        settle(&mut controller);
        assert!(!ui.handle_command(
            &Command::Click {
                key: "resources-surface-unknown".into()
            },
            &mut controller,
            false,
        ));
    }

    #[test]
    fn shared_category_bar_switches_to_walkthrough_works() {
        let mut controller = ready(false);
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut ui = ResourcesUi::new();
        let view = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(view, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == ui.bar.tab_key(1))
        );
        assert!(ui.handle_command(
            &Command::Click {
                key: ui.bar.tab_key(1)
            },
            &mut controller,
            false,
        ));
        assert!(controller.guide_mode());
        settle(&mut controller);
        assert_eq!(controller.records().len(), 1);
        assert_eq!(controller.records()[0].title, "Guided Work");
        let view = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(view, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Input { hint, .. } if hint == "按作品名搜索攻略")
        }));
    }

    #[test]
    fn loading_and_all_failed_states_are_explicit() {
        let mut controller = ResourcesController::with_service(service(false));
        let theme = Theme::new(ThemeConfig {
            dark: false,
            density: Density::Standard,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut ui = ResourcesUi::new();
        let loading = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(loading, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == "resources-loading-indicator")
        );

        controller.activate();
        for _ in 0..2000 {
            controller.poll(Duration::ZERO);
            if !controller.is_busy() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let _ = controller;
        let failed = ready(true);
        let error = ui.view_page(&failed, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(error, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == "资源库不可用")
        }));
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == "resources-retry")
        );
    }

    #[test]
    fn decoded_cover_replaces_the_placeholder_after_frame_polling() {
        let mut controller = ResourcesController::with_service(CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.providers" => json!({"ok": true, "error": null, "result": {"providers": [
                    {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
                ]}})
                .to_string(),
                "search.sources" => {
                    json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                }
                "catalog.list" => json!({"ok": true, "error": null, "result": {
                    "provider": "nextmoe", "query": "", "page": 1, "limit": 30, "hasMore": false,
                    "items": [{"id": "cover-1", "provider": "nextmoe", "title": "Covered",
                               "coverUrl": "https://images.example/cover.png", "sourceUrl": ""}]
                }})
                .to_string(),
                other => panic!("unexpected method {other}"),
            }
        }));
        controller.activate();
        settle(&mut controller);
        let fixture = image::RgbaImage::from_pixel(2, 2, image::Rgba([40, 90, 140, 255]));
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(fixture)
            .write_to(&mut encoded, image::ImageFormat::Png)
            .expect("encode fixture");
        let encoded = encoded.into_inner();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut ui = ResourcesUi::new();
        ui.covers = CoverLoader::with_fetcher(move |_| Ok(encoded.clone()));

        let pending = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(pending, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == "resource-card-nextmoe-cover-1.cover.placeholder")
        );
        assert!(ui.covers_busy());
        for _ in 0..2000 {
            if ui.poll_covers() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!ui.covers_busy());
        let ready = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(ready, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        let cover = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "resource-card-nextmoe-cover-1.cover")
            .expect("ready cover node");
        assert!(matches!(
            &cover.widget,
            Widget::RasterImage { width, height, rgba } if *width > 0 && *height > 0 && rgba.len() == usize::from(*width) * usize::from(*height) * 4
        ));
    }

    fn settle(controller: &mut ResourcesController) {
        for _ in 0..2000 {
            controller.poll(Duration::ZERO);
            if !controller.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("catalog did not settle");
    }
}
