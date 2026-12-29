//! Composition of the Flutter merged catalogue page from shared components.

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
    material::{AppButtonSize, AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

use crate::{
    cover_loader::CoverLoader,
    game_launcher_layout::{
        DESKTOP_LAYOUT, GameLauncherStateView, MaterialButton, MaterialIconButton,
        adaptive_horizontal_padding, adaptive_vertical_padding, circular_progress,
    },
    resource_catalog_service::{CatalogRecord, ResourceCatalogSourcePage},
    resources_controller::ResourcesController,
};

mod cards;

const CATALOG_BAR: &str = "gamelauncher.resources-categories";
const CATALOG_GRID: &str = "resources-grid";
const PAGE_MAX_WIDTH: f32 = 1440.0;
const ACTION_HEIGHT: f32 = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };

pub struct ResourcesUi {
    bar: AppCategoryBar,
    grid: AppResponsiveGrid,
    grid_scroll: f64,
    cover_range_changed: bool,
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
            grid_scroll: 0.0,
            cover_range_changed: false,
            open_request: None,
        }
    }

    pub fn take_open_request(&mut self) -> Option<(CatalogRecord, String)> {
        self.open_request.take()
    }

    pub fn poll_covers(&mut self) -> bool {
        let range_changed = std::mem::take(&mut self.cover_range_changed);
        self.covers.poll() || range_changed
    }

    pub fn covers_busy(&self) -> bool {
        self.covers.is_busy()
    }

    // Keep a row of images on either side of the viewport, as Flutter's
    // scrolling grid does. Retain all card nodes for focus and hit testing.
    fn cover_range(
        &self,
        layout: &rustui::flutterdesign::layouts::AppResponsiveGridLayout,
        offset: f64,
        height: f64,
    ) -> std::ops::RangeInclusive<usize> {
        let top = offset - self.grid.config.padding.top;
        let margin = self.grid.config.item_extent + self.grid.config.main_axis_spacing;
        layout.min_child_for_scroll_offset(top - margin)
            ..=layout.max_child_for_scroll_offset(top + height + margin)
    }

    pub fn sync_grid_scroll(&mut self, snapshot: &rustui::core::Snapshot) -> bool {
        let Some(grid) = snapshot.nodes.iter().find(|node| node.key == CATALOG_GRID) else {
            return false;
        };
        let offset = f64::from(grid.scroll_dp);
        let previous = std::mem::replace(&mut self.grid_scroll, offset);
        let height = f64::from(grid.bounds.height);
        let changed = previous != offset
            && self.grid.target_layout().is_some_and(|layout| {
                self.cover_range(layout, previous, height) != self.cover_range(layout, offset, height)
            });
        self.cover_range_changed |= changed;
        changed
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
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "resources-load-more" | "resources-empty-load-more"
                ) =>
            {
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
            resource_action(
                theme,
                font,
                "resources-downloads",
                "下载管理",
                ButtonStyle::Text,
                Some(MaterialIcon::DownloadOutlined),
                false,
            ),
            MaterialIconButton::new("resources-refresh", "重新读取资源库", MaterialIcon::Refresh)
                .disabled(controller.loading())
                .page_action(),
        ];
        let header = header.view_with_options(
            "resources-header",
            AppHeaderEnvironment {
                desktop: DESKTOP_LAYOUT,
                ..AppHeaderEnvironment::default()
            },
        );

        let outer_padding = adaptive_horizontal_padding(width);
        let body_width = width.min(PAGE_MAX_WIDTH);
        let inner_width = (body_width - 2.0 * outer_padding).max(1.0);
        // The shared page header uses compact icon buttons on desktop.
        let header_height = if DESKTOP_LAYOUT {
            8.0 + theme.text_dp(24.0).max(32.0)
        } else {
            34.0 + theme.text_dp(36.0).max(48.0)
        };
        let body_height = (height - header_height).max(1.0);
        let top_padding = adaptive_vertical_padding(width);
        let inner_height = (body_height - top_padding - 32.0).max(1.0);

        let (label_widths, max_label_height) =
            crate::game_launcher_layout::measure_category_labels(&mut self.bar, font, theme);
        let bar_height =
            AppCategoryBar::bar_height(DESKTOP_LAYOUT, f64::from(max_label_height)) as f32;
        let bar = self.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: f64::from(inner_width),
                label_widths: &label_widths,
                max_label_height: f64::from(max_label_height),
                desktop: DESKTOP_LAYOUT,
                rtl: false,
                actions_width: 0.0,
                transparent_window: false,
            },
            Vec::new(),
        );

        let field_height = if DESKTOP_LAYOUT {
            20.0 + theme.text_dp(20.0)
        } else {
            32.0 + theme.text_dp(26.0)
        };
        let search = search_row(controller, inner_width, field_height);
        let search_height = field_height + 16.0;
        let tag_height = if controller.tag_label().is_some() {
            ACTION_HEIGHT
        } else {
            0.0
        };
        let after_header = (inner_height - bar_height - search_height - tag_height).max(0.0);
        let status = if !controller.loading() && controller.error().is_none() {
            let (view, natural) = status_bar(controller, inner_width, theme, font);
            let limit = (after_header * 0.5).max(ACTION_HEIGHT);
            if natural > limit {
                let scroll = View::new("resources-status-scroll", Widget::Scroll)
                    .with_layout(Layout {
                        width: Some(inner_width),
                        height: Some(limit),
                        ..Default::default()
                    })
                    .with_children([view]);
                Some((scroll, limit))
            } else {
                Some((view, natural))
            }
        } else {
            None
        };
        let status_height = status.as_ref().map_or(0.0, |(_, height)| *height);
        let content_height = (after_header - status_height).max(1.0);
        let state_height = |description: &str, with_action: bool, font: &mut CpuRenderer| {
            let (size, line) = if DESKTOP_LAYOUT {
                (13.0, 18.0)
            } else {
                (14.0, 20.0)
            };
            let body_width = (inner_width - 48.0).clamp(1.0, 680.0);
            let description_height = measure_styled(
                font,
                theme,
                description,
                size,
                Some(body_width),
                Some(TextFormat {
                    line_height: Some(line / size),
                    platform_even_leading: true,
                    ..Default::default()
                }),
            )
            .height;
            let heading = theme.text_dp(if DESKTOP_LAYOUT { 28.0 } else { 32.0 });
            let actions = if with_action {
                24.0 + ACTION_HEIGHT
            } else {
                0.0
            };
            content_height.max(48.0 + 72.0 + 24.0 + heading + 8.0 + description_height + actions)
        };
        let body = if controller.loading() {
            loading_view(inner_width, content_height)
        } else if let Some(error) = controller.error() {
            GameLauncherStateView::new(
                "resources-state",
                MaterialIcon::CloudOff,
                "资源库不可用",
                error,
            )
            .action(resource_action(
                theme,
                font,
                "resources-retry",
                "重试全部来源",
                ButtonStyle::Filled,
                Some(MaterialIcon::Refresh),
                false,
            ))
            .view(inner_width, state_height(error, true, font), theme, font)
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
                state = state.action(resource_action(
                    theme,
                    font,
                    "resources-empty-load-more",
                    "加载更多",
                    ButtonStyle::Filled,
                    Some(MaterialIcon::ExpandMore),
                    controller.loading_more(),
                ));
            }
            state.view(
                inner_width,
                state_height(&description, controller.has_more(), font),
                theme,
                font,
            )
        } else {
            self.grid_view(
                controller,
                inner_width,
                content_height,
                theme,
                font,
                reduce_motion,
                scale_factor,
            )
        };

        let body = if !controller.loading()
            && (controller.error().is_some() || controller.records().is_empty())
        {
            View::new("resources-state-scroll", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(content_height),
                    ..Layout::default()
                })
                .with_children([body])
        } else {
            body
        };
        let mut inner_children = vec![bar, search];
        if let Some(label) = controller.tag_label() {
            inner_children.push(tag_row(label, inner_width, theme, font));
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
                centered_row("resources.body.center", width, body_width, inner),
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
        font: &mut CpuRenderer,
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
        // Use final dimensions for the cached raster during a grid reflow.
        let preview_width = self
            .grid
            .target_layout()
            .map_or(layout.item_width, |grid| grid.item_width);
        let visible = self.cover_range(&layout, self.grid_scroll, f64::from(height));
        let children = records
            .iter()
            .zip(&layout.item_rects)
            .enumerate()
            .map(|(index, (record, rect))| {
                cards::catalog_card(
                    record,
                    rect.width as f32,
                    rect.height as f32,
                    theme,
                    font,
                    visible.contains(&index).then_some(&self.covers),
                    scale_factor,
                    preview_width as f32,
                )
            })
            .collect();
        let content = self
            .grid
            .content_view(CATALOG_GRID, children, &layout, width);
        View::new(CATALOG_GRID, Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            })
            .with_children([content])
    }
}

fn resource_action(
    theme: &Theme,
    font: &mut CpuRenderer,
    key: &str,
    label: &str,
    style: ButtonStyle,
    icon: Option<MaterialIcon>,
    disabled: bool,
) -> View {
    if DESKTOP_LAYOUT {
        let mut button = MaterialButton::new(key, label, style).disabled(disabled);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        button.view()
    } else {
        let mut button = AppExpressiveButton::new(label, style)
            .size(AppButtonSize::Small)
            .disabled(disabled);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        if icon.is_some() {
            button.measured_icon_view(key, font, theme.config.text_scale, f32::MAX)
        } else {
            button.view(key)
        }
    }
}

fn search_row(controller: &ResourcesController, width: f32, field_height: f32) -> View {
    let size = if DESKTOP_LAYOUT { 14.0 } else { 16.0 };
    let format = TextFormat {
        font_size: Some(size),
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.5 },
        platform_even_leading: true,
        line_height: Some(if DESKTOP_LAYOUT {
            20.0 / 14.0
        } else {
            24.0 / 16.0
        }),
        ..Default::default()
    };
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
        .with_text_format(format)
        .with_input_prefix_icon(MaterialIcon::Search)
        .with_layout(Layout {
            height: Some(field_height),
            grow: 1.0,
            ..Layout::default()
        }),
    ];
    if !controller.query().is_empty() {
        let clear =
            MaterialIconButton::new("resources-clear-search", "清空搜索", MaterialIcon::Close)
                .page_action();
        row_children.push(clear);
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
        height: Some(field_height),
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
        height: Some(field_height + 16.0),
        ..Layout::default()
    })
}

fn tag_row(label: &str, width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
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
            )
            .with_text_format(TextFormat {
                overflow: TextOverflow::Ellipsis,
                ..Default::default()
            })
            .with_layout(Layout {
                grow: 1.0,
                ..Default::default()
            }),
            resource_action(
                theme,
                font,
                "resources-clear-tag",
                "清除",
                ButtonStyle::Text,
                None,
                false,
            ),
            horizontal_gap("resources-tag.padding-end", 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(ACTION_HEIGHT),
        direction: Direction::Row,
        ..Layout::default()
    })
}

fn progress_indicator(key: &str) -> View {
    let mut spinner = circular_progress(key, 36.0);
    spinner.layout.width = Some(48.0);
    spinner.layout.height = Some(48.0);
    spinner
}

fn loading_view(width: f32, height: f32) -> View {
    let spinner = progress_indicator("resources-loading-indicator");
    View::group(
        "resources-loading",
        [
            View::group("resources-loading.inset-top", []).with_layout(Layout {
                height: Some(((height - 48.0) / 2.0).max(0.0)),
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

fn status_bar(
    controller: &ResourcesController,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (View, f32) {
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
        let available = (width - 32.0).max(1.0);
        let mut failures = Vec::new();
        let mut widths = Vec::new();
        let label_format = TextFormat {
            line_height: Some(16.0 / 12.0),
            letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.4 },
            overflow: TextOverflow::Ellipsis,
            platform_even_leading: true,
            ..Default::default()
        };
        let button_width = |caption: &str, font: &mut CpuRenderer| {
            let size = if DESKTOP_LAYOUT { 13.0 } else { 14.0 };
            let measured = measure_styled(font, theme, caption, size, None, None);
            (measured.width + if DESKTOP_LAYOUT { 20.0 } else { 24.0 }).max(if DESKTOP_LAYOUT {
                48.0
            } else {
                64.0
            })
        };
        for source in &failed {
            let retrying = controller.is_retrying(&source.provider.id);
            let label = format!("{} 加载失败", source.provider.label);
            let caption = if retrying { "重试中" } else { "重试" };
            let mut retry = resource_action(
                theme,
                font,
                &format!("resources-retry-{}", source.provider.id),
                caption,
                ButtonStyle::Text,
                None,
                controller.is_retrying_any(),
            );
            let retry_width = button_width(caption, font);
            retry.layout.width = Some(retry_width);
            let label_width = measure_styled(font, theme, &label, 12.0, None, Some(label_format))
                .width
                .ceil();
            let item_width = (label_width + retry_width).min(available);
            widths.push(item_width);
            failures.push(
                View::group(
                    format!("resources-failed-{}", source.provider.id),
                    [
                        text(
                            &format!("resources-failed-{}.label", source.provider.id),
                            &label,
                            12.0,
                            ColorRole::Error,
                            false,
                        )
                        .with_text_format(label_format)
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Default::default()
                        }),
                        retry,
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(item_width),
                    height: Some(ACTION_HEIGHT),
                    ..Layout::default()
                }),
            );
        }
        if failed.len() > 1 {
            let mut retry_all = resource_action(
                theme,
                font,
                "resources-retry-failed",
                "重试全部失败来源",
                ButtonStyle::Text,
                None,
                controller.is_retrying_any(),
            );
            let item_width = button_width("重试全部失败来源", font).min(available);
            widths.push(item_width);
            retry_all.layout.width = Some(item_width);
            failures.push(retry_all);
        }
        let mut lines = Vec::new();
        let mut line = Vec::new();
        let mut occupied = 0.0;
        for (button, item_width) in failures.into_iter().zip(widths) {
            if !line.is_empty() && occupied + 8.0 + item_width > available {
                lines.push(std::mem::take(&mut line));
                occupied = 0.0;
            }
            occupied += item_width + if line.is_empty() { 0.0 } else { 8.0 };
            line.push(button);
        }
        lines.push(line);
        let failed_height = lines.len() as f32 * (ACTION_HEIGHT + 4.0) - 4.0;
        content_height += failed_height;
        let lines = lines.into_iter().enumerate().map(|(index, items)| {
            View::group(format!("resources-failed-line-{index}"), items).with_layout(Layout {
                direction: Direction::Row,
                width: Some(available),
                height: Some(ACTION_HEIGHT),
                gap: 8.0,
                ..Layout::default()
            })
        });
        rows.push(status_row(
            "resources-failed-row",
            width,
            failed_height,
            View::group("resources-failed-list", lines).with_layout(Layout {
                width: Some(available),
                height: Some(failed_height),
                gap: 4.0,
                ..Layout::default()
            }),
        ));
    }
    if controller.loading_more() {
        content_height += 64.0;
        let spinner = progress_indicator("resources-loading-more-indicator");
        let padded = View::group(
            "resources-loading-more",
            [
                vertical_gap("resources-loading-more.padding-top", 8.0),
                centered_row(
                    "resources-loading-more.center",
                    (width - 32.0).max(1.0),
                    0.0,
                    spinner,
                ),
                vertical_gap("resources-loading-more.padding-bottom", 8.0),
            ],
        )
        .with_layout(Layout {
            width: Some((width - 32.0).max(1.0)),
            height: Some(64.0),
            ..Layout::default()
        });
        rows.push(status_row(
            "resources-loading-more-row",
            width,
            64.0,
            padded,
        ));
    } else if controller.has_more() {
        content_height += ACTION_HEIGHT;
        let button = resource_action(
            theme,
            font,
            "resources-load-more",
            "加载更多",
            ButtonStyle::Outlined,
            Some(MaterialIcon::ExpandMore),
            false,
        );
        let centered = centered_row(
            "resources-load-more-center",
            (width - 32.0).max(1.0),
            0.0,
            button,
        );
        rows.push(status_row(
            "resources-load-more-row",
            width,
            ACTION_HEIGHT,
            centered,
        ));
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
