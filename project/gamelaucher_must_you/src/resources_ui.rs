//! Composition of the Flutter merged catalogue page from shared components.
//!
//! Remote cover decoding and the independent detail/browser routes are not yet
//! available in this host. The list therefore uses the source placeholder for
//! covers and keeps entry cards display-only instead of inventing detail data.

use std::time::Duration;

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::{HitTargetStyle, TextOverflow},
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
            && let Some(record) = controller.records().iter().find(|record| {
                format!("resource-card-{}-{}", record.provider, record.id) == *key
            })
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
                if !provider.is_empty()
                    && !provider.contains('-')
                    && !controller.is_retrying_any()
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
            AppExpressiveButton::new("下载管理", ButtonStyle::Text)
                .icon(MaterialIcon::DownloadOutlined)
                .view("resources-downloads"),
            icon_button(
                "resources-refresh",
                "重新读取资源库",
                MaterialIcon::RefreshRounded,
                controller.loading(),
            ),
        ];
        let header = header.view_with_options(
            "resources-header",
            AppHeaderEnvironment {
                desktop: true,
                ..AppHeaderEnvironment::default()
            },
        );

        let outer_padding = adaptive_padding(width);
        let body_width = width.min(PAGE_MAX_WIDTH);
        let inner_width = (body_width - 2.0 * outer_padding).max(1.0);
        let body_height = (height - HEADER_HEIGHT).max(1.0);
        let inner_height = (body_height - 24.0 - 32.0).max(1.0);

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
        let bar_height =
            AppCategoryBar::bar_height(true, f64::from(max_label_height)) as f32;
        let bar = self.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: f64::from(inner_width),
                label_widths: &label_widths,
                max_label_height: f64::from(max_label_height),
                desktop: true,
                rtl: false,
                actions_width: 0.0,
                transparent_window: false,
            },
            Vec::new(),
        );

        let search = search_row(controller, inner_width);
        let search_height = 64.0;
        let tag_height = if controller.tag_label().is_some() {
            48.0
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
            state_view(
                font,
                theme,
                inner_width,
                content_height,
                MaterialIcon::ReportProblemOutlined,
                "资源库不可用",
                error,
                Some(("resources-retry", "重试全部来源", MaterialIcon::RefreshRounded)),
            )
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
            state_view(
                font,
                theme,
                inner_width,
                content_height,
                if guide_empty {
                    MaterialIcon::AutoStoriesOutlined
                } else {
                    MaterialIcon::FilterAltOutlined
                },
                title,
                &description,
                controller
                    .has_more()
                    .then_some(("resources-load-more", "加载更多", MaterialIcon::UnfoldMoreRounded)),
            )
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

        let mut body_children = vec![bar, search];
        if let Some(label) = controller.tag_label() {
            body_children.push(tag_row(label, inner_width));
        }
        body_children.push(View::new(
            "resources-body-slot",
            Widget::Group,
        ).with_layout(Layout {
            width: Some(inner_width),
            height: Some(content_height),
            ..Layout::default()
        }).with_children([body]));
        if let Some((view, status_height)) = status {
            body_children.push(View::group("resources-status-slot", [view]).with_layout(Layout {
                width: Some(inner_width),
                height: Some(status_height),
                ..Layout::default()
            }));
        }
        let body = View::group("resources.body", body_children).with_layout(Layout {
            width: Some(body_width),
            height: Some(body_height),
            padding: outer_padding,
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

fn adaptive_padding(width: f32) -> f32 {
    if width < 600.0 {
        16.0
    } else if width < 840.0 {
        24.0
    } else if width < 1200.0 {
        32.0
    } else {
        40.0
    }
}

fn icon_button(key: &str, label: &str, icon: MaterialIcon, disabled: bool) -> View {
    View::new(key, Widget::HitTarget { label: label.into() })
        .with_layout(Layout {
            width: Some(32.0),
            height: Some(32.0),
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            16.0,
            0.08,
            0.10,
            0.10,
        ))
        .disabled(disabled)
        .with_children([View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon,
                size: 18.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(32.0),
            height: Some(32.0),
            ..Layout::default()
        })
        .with_semantics_excluded()])
}

fn search_row(controller: &ResourcesController, width: f32) -> View {
    let hint = if controller.guide_mode() {
        "按作品名搜索攻略"
    } else {
        "同时搜索 VNDB、DLsite、NextMoe"
    };
    let mut children = vec![View::new(
        "resources-search-field",
        Widget::Input {
            label: "搜索资源".into(),
            value: controller.query().into(),
            hint: hint.into(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        height: Some(48.0),
        grow: 1.0,
        ..Layout::default()
    })];
    if !controller.query().is_empty() {
        children.push(
            icon_button(
                "resources-clear-search",
                "清空搜索",
                MaterialIcon::CloseRounded,
                false,
            )
            .with_layout(Layout {
                width: Some(32.0),
                height: Some(32.0),
                ..Layout::default()
            }),
        );
    }
    View::group("resources-search", children).with_layout(Layout {
        width: Some(width),
        height: Some(64.0),
        direction: Direction::Row,
        padding: 8.0,
        gap: 8.0,
        ..Layout::default()
    })
}

fn tag_row(label: &str, width: f32) -> View {
    View::group(
        "resources-tag",
        [
            text(
                "resources-tag-label",
                &format!("NextMoe 标签：{label}"),
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            View::button("resources-clear-tag", "清除", ButtonStyle::Text),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(48.0),
        direction: Direction::Row,
        padding: 8.0,
        gap: 8.0,
        ..Layout::default()
    })
}

fn loading_view(width: f32, height: f32) -> View {
    let bar_width = 40.0_f32;
    View::group(
        "resources-loading",
        [
            View::group("resources-loading.inset-top", []).with_layout(Layout {
                height: Some(((height - 4.0) / 2.0).max(0.0)),
                ..Layout::default()
            }),
            View::group(
                "resources-loading.row",
                [
                    View::group("resources-loading.inset-left", []).with_layout(Layout {
                        width: Some(((width - bar_width) / 2.0).max(0.0)),
                        ..Layout::default()
                    }),
                    View::new(
                        "resources-loading-indicator",
                        Widget::ProgressBar {
                            label: "正在读取资源库".into(),
                            value: None,
                            track: ColorRole::SurfaceContainerHighest,
                            thickness: 4.0,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(bar_width),
                        height: Some(4.0),
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                ..Layout::default()
            }),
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
    let title_format = TextFormat {
        weight: 400.0,
        line_height: Some(32.0 / 24.0),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    };
    let measured_title =
        measure_styled(font, theme, title, 24.0, Some(inner_width), Some(title_format));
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
            text("resources-state.title.text", title, 24.0, ColorRole::OnSurface, true)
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
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(20.0 / 14.0),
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
        let button = AppExpressiveButton::new(label, ButtonStyle::Filled)
            .icon(action_icon)
            .width(160.0)
            .view(key);
        children.push(centered("resources-state.action", inner_width, 160.0, button));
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

fn status_bar(controller: &ResourcesController, width: f32) -> (View, f32) {
    let failed: Vec<&ResourceCatalogSourcePage> = controller
        .sources()
        .iter()
        .filter(|source| source.failure.is_some())
        .collect();
    if failed.is_empty() && !controller.has_more() && !controller.loading_more() {
        return (View::group("resources-status", []), 0.0);
    }
    let mut children = Vec::new();
    let mut height = 0.0;
    if !failed.is_empty() {
        height += 40.0;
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
                        View::button(
                            format!("resources-retry-{}", source.provider.id),
                            if retrying { "重试中" } else { "重试" },
                            ButtonStyle::Text,
                        )
                        .disabled(retrying || controller.is_retrying_any()),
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
                View::button("resources-retry-failed", "重试全部失败来源", ButtonStyle::Text)
                    .disabled(controller.is_retrying_any()),
            );
        }
        children.push(
            View::group("resources-failed-list", failures).with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        );
    }
    if controller.loading_more() {
        height += 48.0;
        let bar_width = (width - 32.0).max(40.0);
        children.push(centered(
            "resources-loading-more",
            bar_width,
            40.0,
            View::new(
                "resources-loading-more-indicator",
                Widget::ProgressBar {
                    label: "正在加载更多资源".into(),
                    value: None,
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                width: Some(40.0),
                height: Some(4.0),
                ..Layout::default()
            }),
        ));
    } else if controller.has_more() {
        height += 48.0;
        children.push(centered(
            "resources-load-more-center",
            (width - 32.0).max(1.0),
            160.0,
            AppExpressiveButton::new("加载更多", ButtonStyle::Outlined)
                .icon(MaterialIcon::UnfoldMoreRounded)
                .width(160.0)
                .view("resources-load-more"),
        ));
    }
    let total_height = height + 16.0;
    let group = View::group("resources-status", children).with_layout(Layout {
        width: Some(width),
        height: Some(total_height),
        padding: 8.0,
        gap: 0.0,
        ..Layout::default()
    });
    (group, total_height)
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
            height: Some(160.0),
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
            height: Some(160.0),
            ..Layout::default()
        })
        .with_children([View::new(
            format!("{card_key}.cover.placeholder"),
            Widget::Icon {
                icon: MaterialIcon::ImageOutlined,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(160.0),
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
    let labels = View::group(
        format!("{card_key}.labels"),
        [title, subtitle],
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 2.0,
        grow: 1.0,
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
    if let Some(developer) = record.developer.as_deref().filter(|value| !value.is_empty()) {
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
        assert_eq!(controller.records().len(), 1, "bridge merges both shared identities");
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
        assert!(snapshot
            .nodes
            .iter()
            .any(|node| matches!(&node.widget, Widget::ProgressBar { value: None, .. })
                == false));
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
        assert!(controller.is_busy(), "the 320ms timer owns the search update");
        let view = ui.view_page(&controller, 1036.0, 820.0, &theme, &mut font, false, 1.0);
        let tree = layout_view(view, 1036.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| node.key == "resources-clear-search"));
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
        assert!(snapshot.nodes.iter().any(|node| node.key == ui.bar.tab_key(1)));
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
        assert!(snapshot.nodes.iter().any(|node| node.key == "resources-loading-indicator"));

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
        assert!(snapshot.nodes.iter().any(|node| node.key == "resources-retry"));
    }

    #[test]
    fn decoded_cover_replaces_the_placeholder_after_frame_polling() {
        let mut controller = ResourcesController::with_service(CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.providers" => json!({"ok": true, "error": null, "result": {"providers": [
                    {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
                ]}}).to_string(),
                "search.sources" => json!({"ok": true, "error": null, "result": {"sources": []}}).to_string(),
                "catalog.list" => json!({"ok": true, "error": null, "result": {
                    "provider": "nextmoe", "query": "", "page": 1, "limit": 30, "hasMore": false,
                    "items": [{"id": "cover-1", "provider": "nextmoe", "title": "Covered",
                               "coverUrl": "https://images.example/cover.png", "sourceUrl": ""}]
                }}).to_string(),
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
        assert!(snapshot.nodes.iter().any(|node| node.key == "resource-card-nextmoe-cover-1.cover.placeholder"));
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
