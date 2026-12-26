//! Composition for the navigable `ResourceDetailPage`.
//!
//! Cover, metadata, description, walkthroughs and characters come from the
//! native services. The aggregated source-search section and in-app browser
//! actions still need the host browser/download services and are intentionally
//! not replaced by fabricated results.

use std::time::Duration;

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
    },
    flutterdesign::{
        layouts::{AppResponsiveGrid, AppResponsiveGridConfig},
        settings::{AppAutoPageBackButton, AppHeaderEnvironment, AppPageHeader},
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

use crate::{
    cover_loader::CoverLoader,
    game_launcher_layout::{MaterialButton, MaterialIconButton},
    resource_catalog_service::{
        CatalogRecord, CatalogService, ResourceCharacter, ResourceSourceCatalog,
    },
    resource_detail::{CharactersState, ResourceDetailController},
    resource_guides_ui,
};

pub const GUIDE_PREFIX: &str = "resource-detail-guides-list";

pub enum ResourceDetailOutcome {
    Unchanged,
    Changed,
    Close,
    ScrollTop,
    ScrollToSearch,
    SelectTag { label: String, id: String },
    OpenUrl(String),
}

pub struct ResourceDetailUi {
    controller: ResourceDetailController,
    covers: CoverLoader,
    show_guides_first: bool,
}

impl ResourceDetailUi {
    pub fn new(record: CatalogRecord, show_guides_first: bool, service: CatalogService) -> Self {
        Self::new_with_context(record, show_guides_first, String::new(), service, None)
    }

    pub fn new_with_context(
        record: CatalogRecord,
        show_guides_first: bool,
        initial_query: String,
        service: CatalogService,
        sources: Option<ResourceSourceCatalog>,
    ) -> Self {
        Self {
            controller: ResourceDetailController::new_with_context(
                record,
                show_guides_first,
                initial_query,
                service,
                sources,
            ),
            covers: CoverLoader::new(),
            show_guides_first,
        }
    }

    pub fn activate(&mut self) {
        self.controller.activate();
    }

    pub fn shutdown(&mut self) {
        self.controller.shutdown();
    }

    pub fn controller(&self) -> &ResourceDetailController {
        &self.controller
    }

    pub fn is_busy(&self) -> bool {
        self.controller.is_busy() || self.covers.is_busy()
    }

    pub fn poll(&mut self, wall_elapsed: Duration) -> bool {
        let controller_changed = self.controller.poll(wall_elapsed);
        let covers_changed = self.covers.poll();
        controller_changed || covers_changed
    }

    pub fn handle_command(&mut self, command: &Command) -> ResourceDetailOutcome {
        match command {
            Command::Back => {
                self.controller.shutdown();
                return ResourceDetailOutcome::Close;
            }
            Command::Click { key } if key == "resource-detail-close" => {
                self.controller.shutdown();
                return ResourceDetailOutcome::Close;
            }
            Command::Click { key } if key == "resource-detail-back-top" => {
                return ResourceDetailOutcome::ScrollTop;
            }
            Command::Click { key } if key == "resource-detail-search-jump" => {
                return ResourceDetailOutcome::ScrollToSearch;
            }
            Command::Click { key } if key == "resource-detail-characters-load" => {
                if self.controller.characters_open {
                    self.controller.load_characters();
                    return ResourceDetailOutcome::Changed;
                }
            }
            Command::Click { key } if key == "resource-detail-source" => {
                let url = self.controller.record().source_url.clone();
                if crate::browser_ui::is_browsable_url(&url) {
                    return ResourceDetailOutcome::OpenUrl(url);
                }
            }
            Command::Click { key } if key.starts_with("resource-detail-link-") => {
                let Some(index) = key
                    .strip_prefix("resource-detail-link-")
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return ResourceDetailOutcome::Unchanged;
                };
                let record = self.controller.record();
                if let Some(url) = record.links.get(index).map(|link| link.url.clone())
                    && crate::browser_ui::is_browsable_url(&url)
                {
                    return ResourceDetailOutcome::OpenUrl(url);
                }
            }
            Command::Click { key } if key.starts_with("resource-detail-source-") => {
                let record = self.controller.record();
                if let Some(url) = record
                    .references()
                    .into_iter()
                    .find(|reference| {
                        format!(
                            "resource-detail-source-{}-{}",
                            reference.provider, reference.id
                        ) == *key
                            && crate::browser_ui::is_browsable_url(&reference.source_url)
                    })
                    .map(|reference| reference.source_url)
                {
                    return ResourceDetailOutcome::OpenUrl(url);
                }
            }
            Command::Click { key } if key.starts_with("resource-open-") => {
                let url = key
                    .strip_prefix("resource-open-")
                    .unwrap_or_default()
                    .to_string();
                let search = self.controller.search();
                let found = search.ordered_sources().into_iter().any(|source_id| {
                    search
                        .group(source_id)
                        .is_some_and(|group| group.items.iter().any(|item| item.url == url))
                });
                if found && crate::browser_ui::is_browsable_url(&url) {
                    return ResourceDetailOutcome::OpenUrl(url);
                }
            }
            Command::Click { key } if key == &format!("{GUIDE_PREFIX}.source") => {
                if let Some(url) = self
                    .controller
                    .guides()
                    .and_then(|guides| guides.selected())
                    .map(|guide| guide.source_url.clone())
                    && crate::browser_ui::is_browsable_url(&url)
                {
                    return ResourceDetailOutcome::OpenUrl(url);
                }
            }
            Command::Click { key } if key == "resource-detail-description" => {
                self.controller.toggle_description();
                return ResourceDetailOutcome::Changed;
            }
            Command::Click { key } if key == "resource-detail-tags-toggle" => {
                self.controller.toggle_tags();
                return ResourceDetailOutcome::Changed;
            }
            Command::Click { key } if key == "resource-detail-guides" => {
                self.controller.toggle_guides();
                return ResourceDetailOutcome::Changed;
            }
            Command::Click { key } if key == "resource-detail-characters" => {
                self.controller.toggle_characters();
                return ResourceDetailOutcome::Changed;
            }
            Command::Click { key }
                if key == "resource-detail-start-search"
                    || key == "resource-detail-search-refresh" =>
            {
                if !self.controller.search().is_searching() {
                    self.controller.restart_search();
                    return ResourceDetailOutcome::Changed;
                }
            }
            Command::Click { key } if key.starts_with("resource-download-") => {
                let search = self.controller.search();
                let target = search.ordered_sources().into_iter().find_map(|source_id| {
                    let group = search.group(source_id)?;
                    group
                        .items
                        .iter()
                        .find(|item| {
                            format!("resource-download-{source_id}-{}", item.url) == *key
                                && search.is_direct_download(source_id, item)
                                && !search.is_pending_download(source_id, item)
                        })
                        .cloned()
                        .map(|item| (source_id.to_string(), item))
                });
                if let Some((source_id, item)) = target {
                    if self.controller.start_search_download(&source_id, &item) {
                        return ResourceDetailOutcome::Changed;
                    }
                }
            }
            Command::Click { key } if key == "resource-detail-characters-retry" => {
                if self.controller.characters_open {
                    self.controller.load_characters();
                    return ResourceDetailOutcome::Changed;
                }
            }
            Command::Click { key } if key.starts_with("resource-detail-tag-") => {
                let Some(index) = key
                    .strip_prefix("resource-detail-tag-")
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return ResourceDetailOutcome::Unchanged;
                };
                let record = self.controller.record();
                if let Some(label) = record.tags.get(index)
                    && let Some(id) = record.tag_ids.get(label)
                {
                    return ResourceDetailOutcome::SelectTag {
                        label: label.clone(),
                        id: id.clone(),
                    };
                }
            }
            _ => {}
        }
        if let Some(guides) = self.controller.guides_mut()
            && resource_guides_ui::handle_command(guides, command, GUIDE_PREFIX)
        {
            return ResourceDetailOutcome::Changed;
        }
        ResourceDetailOutcome::Unchanged
    }

    pub fn view_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        scale_factor: f64,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let record = self.controller.record().clone();
        let mut header = AppPageHeader::new(record.title.clone());
        header.leading = Some(AppAutoPageBackButton.view_for_route(
            "resource-detail-close",
            32.0,
            true,
            "返回",
            false,
        ));
        header.automatically_imply_leading = false;
        let header = header.view_with_options(
            "resource-detail-header",
            AppHeaderEnvironment {
                desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
                ..AppHeaderEnvironment::default()
            },
        );

        let body_width = width.min(1440.0);
        let inner_width = (body_width - 32.0).max(1.0);
        let mut children =
            vec![self.header_content(&record, inner_width, theme, scale_factor, font)];
        if let Some(error) = self.controller.detail_error() {
            children.push(notice("resource-detail-error", error, true, inner_width));
        } else if !self.controller.detail_failures().is_empty() {
            children.push(notice(
                "resource-detail-partial-failure",
                &format!(
                    "部分来源资料加载失败：{}",
                    self.controller.detail_failures().join("；")
                ),
                false,
                inner_width,
            ));
        }
        if self.controller.detail_loading() {
            children.push(
                View::new(
                    "resource-detail-progress",
                    Widget::ProgressBar {
                        label: "正在加载来源资料".into(),
                        value: None,
                        track: ColorRole::SurfaceContainerHighest,
                        thickness: 4.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(4.0),
                    ..Layout::default()
                }),
            );
        }
        children.push(metadata(&record, inner_width));
        if let Some(description) = &record.description {
            children.push(self.description_section(&record, description, inner_width));
        }
        let nextmoe = self.controller.nextmoe_work_id().is_some();
        if nextmoe {
            if self.show_guides_first {
                children.push(self.guides_section(inner_width));
                children.push(self.characters_section(inner_width, theme, font, scale_factor));
            } else {
                children.push(self.characters_section(inner_width, theme, font, scale_factor));
                children.push(self.guides_section(inner_width));
            }
        }
        children.push(self.search_section(inner_width, theme));

        let content = View::group("resource-detail-content", children).with_layout(Layout {
            width: Some(body_width),
            padding: 16.0,
            gap: 16.0,
            ..Layout::default()
        });
        let scroll = View::new("resource-detail-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(body_width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([content]);
        View::new(
            "resource-detail-page",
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
        .with_children([header, scroll])
    }

    fn search_section(&self, width: f32, theme: &Theme) -> View {
        let search = self.controller.search();
        let heading = View::group(
            "resource-detail-search-heading",
            [
                text(
                    "resource-detail-search-title",
                    "资源搜索",
                    22.0,
                    ColorRole::OnSurface,
                    true,
                )
                .with_text_format(TextFormat {
                    weight: 400.0,
                    line_height: Some(28.0 / 22.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
                icon_action(
                    "resource-detail-search-refresh",
                    "重新搜索全部名称",
                    MaterialIcon::Refresh,
                    search.is_searching(),
                ),
                icon_action(
                    "resource-detail-back-top",
                    "回到顶部",
                    MaterialIcon::VerticalAlignTop,
                    false,
                ),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        });
        let mut children = vec![
            heading,
            text(
                "resource-detail-search-description",
                "按作品名称和全部别名搜索所有来源，优先展示 OpenList 网盘资源。",
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ];
        if !search.has_started() {
            children.push(
                View::new(
                    "resource-detail-search-not-started-surface",
                    Widget::Surface {
                        color: ColorRole::SurfaceContainerLow,
                        radius: 20.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    padding: 16.0,
                    gap: 8.0,
                    ..Layout::default()
                })
                .with_children([
                    text(
                        "resource-detail-search-not-started-title",
                        "尚未开始资源搜索",
                        14.0,
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_text_format(TextFormat {
                        weight: 500.0,
                        line_height: Some(20.0 / 14.0),
                        platform_even_leading: true,
                        ..TextFormat::default()
                    }),
                    text(
                        "resource-detail-search-not-started-description",
                        "将按游戏名称与别名搜索全部来源，并合并重复的下载链接。",
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                    AppExpressiveButton::new("搜索资源", ButtonStyle::Filled)
                        .icon(MaterialIcon::Search)
                        .width(180.0)
                        .view("resource-detail-start-search"),
                ]),
            );
        } else {
            if search.is_searching() {
                children.push(text(
                    "resource-detail-search-progress-text",
                    &format!("来源进度：{} / {}", search.answered(), search.expected()),
                    12.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                ));
                children.push(
                    View::new(
                        "resource-detail-search-progress",
                        Widget::ProgressBar {
                            label: "正在搜索资源".into(),
                            value: None,
                            track: ColorRole::SurfaceContainerHighest,
                            thickness: 4.0,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(4.0),
                        ..Layout::default()
                    }),
                );
            }
            if let Some(error) = search.error() {
                children.push(text(
                    "resource-detail-search-error",
                    error,
                    12.0,
                    ColorRole::Error,
                    false,
                ));
            }
            let sources = search.ordered_sources();
            if sources.is_empty() && !search.is_searching() {
                children.push(
                    text(
                        "resource-detail-search-empty",
                        "暂未找到匹配的资源。",
                        14.0,
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_layout(Layout {
                        padding: 12.0,
                        ..Layout::default()
                    }),
                );
            }
            for source_id in sources {
                if let Some(group) = search.group(source_id) {
                    let display_name = search.source_name(source_id, &group.name);
                    children.push(search_source_card(
                        search,
                        source_id,
                        &display_name,
                        &group.items,
                        width,
                        theme,
                    ));
                }
            }
        }
        View::group("resource-detail-search", children).with_layout(Layout {
            width: Some(width),
            gap: 12.0,
            stretch_children: true,
            ..Layout::default()
        })
    }

    fn header_content(
        &self,
        record: &CatalogRecord,
        width: f32,
        theme: &Theme,
        scale_factor: f64,
        font: &mut CpuRenderer,
    ) -> View {
        let cover = self.cover(
            "resource-detail-cover",
            &record.cover_url,
            &record.title,
            92.0,
            124.0,
            16.0,
            scale_factor,
        );
        let right_width = (width - 92.0 - 16.0).max(1.0);
        let mut right = vec![
            View::group(
                "resource-detail-title-row",
                [
                    text(
                        "resource-detail-title",
                        &record.title,
                        24.0,
                        ColorRole::OnSurface,
                        true,
                    )
                    .with_text_format(TextFormat {
                        weight: 400.0,
                        line_height: Some(32.0 / 24.0),
                        platform_even_leading: true,
                        ..TextFormat::default()
                    })
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                    icon_action(
                        "resource-detail-search-jump",
                        "跳到资源搜索",
                        MaterialIcon::Search,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                width: Some(right_width),
                direction: Direction::Row,
                ..Layout::default()
            }),
            text(
                "resource-detail-provider",
                provider_label(&record.provider),
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ];
        let mut tag_children = Vec::new();
        if let Some(developer) = &record.developer {
            tag_children.push(chip("resource-detail-chip-developer", developer, false, None));
        }
        if let Some(released) = &record.released {
            tag_children.push(chip("resource-detail-chip-released", released, false, None));
        }
        if let Some(rating) = &record.rating {
            tag_children.push(chip(
                "resource-detail-chip-rating",
                &format!("评分 {rating}"),
                false,
                None,
            ));
        }
        let tag_limit = if self.controller.show_all_tags {
            record.tags.len()
        } else {
            record.tags.len().min(8)
        };
        for (index, tag) in record.tags.iter().take(tag_limit).enumerate() {
            tag_children.push(chip(
                &format!("resource-detail-tag-{index}"),
                tag,
                record.tag_ids.contains_key(tag),
                None,
            ));
        }
        if !tag_children.is_empty() {
            right.push(
                View::group("resource-detail-tags", tag_children).with_layout(Layout {
                    width: Some(right_width),
                    direction: Direction::Wrap,
                    ..Layout::default()
                }),
            );
        }
        let mut actions = Vec::new();
        if !record.source_url.is_empty() {
            actions.push(link_button(
                "resource-detail-source",
                "访问来源页",
                MaterialIcon::OpenInNew,
            ));
        }
        for (index, link) in record.links.iter().enumerate() {
            actions.push(link_button(
                &format!("resource-detail-link-{index}"),
                &link.label,
                MaterialIcon::OpenInNew,
            ));
        }
        if record.tags.len() > 8 {
            let tags_label = if self.controller.show_all_tags {
                "收起标签".to_string()
            } else {
                format!("查看全部 {} 个标签", record.tags.len())
            };
            actions.push(link_button(
                "resource-detail-tags-toggle",
                &tags_label,
                if self.controller.show_all_tags {
                    MaterialIcon::ExpandLess
                } else {
                    MaterialIcon::ExpandMore
                },
            ));
        }
        if !actions.is_empty() {
            right.push(
                View::group("resource-detail-actions", actions).with_layout(Layout {
                    direction: Direction::Wrap,
                    width: Some(right_width),
                    ..Layout::default()
                }),
            );
        }
        let _ = (theme, font);
        let right = View::group("resource-detail-heading", right).with_layout(Layout {
            width: Some(right_width),
            grow: 1.0,
            gap: 4.0,
            ..Layout::default()
        });
        View::group("resource-detail-cover-row", [cover, right]).with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            gap: 16.0,
            ..Layout::default()
        })
    }

    fn cover(
        &self,
        key: &str,
        url: &str,
        label: &str,
        width: f32,
        height: f32,
        radius: f32,
        scale_factor: f64,
    ) -> View {
        self.covers.request(url);
        let preview = self.covers.preview(url, width, height, scale_factor);
        let frame = View::new(
            format!("{key}.frame"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHighest,
                radius,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        });
        if let Some(preview) = preview {
            frame.with_children([View::new(
                key,
                Widget::RasterImage {
                    width: preview.width,
                    height: preview.height,
                    rgba: preview.rgba,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            })
            .with_semantic_value(label.to_string())])
        } else {
            frame.with_children([View::new(
                format!("{key}.placeholder"),
                Widget::Icon {
                    icon: MaterialIcon::ImageNotSupportedOutlined,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            })
            .with_semantics_excluded()])
        }
    }

    fn description_section(&self, record: &CatalogRecord, description: &str, width: f32) -> View {
        let inner = (width - 32.0).max(1.0);
        let header = View::group(
            "resource-detail-description-header",
            [
                View::group(
                    "resource-detail-description-labels",
                    [
                        text(
                            "resource-detail-description-title",
                            "简介",
                            16.0,
                            ColorRole::OnSurface,
                            false,
                        ),
                        text(
                            "resource-detail-description-preview",
                            description,
                            14.0,
                            ColorRole::OnSurfaceVariant,
                            false,
                        )
                        .with_text_format(TextFormat {
                            overflow: rustui::core::model::TextOverflow::Ellipsis,
                            ..TextFormat::default()
                        }),
                    ],
                )
                .with_layout(Layout {
                    grow: 1.0,
                    gap: 2.0,
                    ..Layout::default()
                }),
                View::new(
                    "resource-detail-description-chevron",
                    Widget::Icon {
                        icon: if self.controller.description_open {
                            MaterialIcon::ExpandLess
                        } else {
                            MaterialIcon::ExpandMore
                        },
                        size: 24.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_layout(Layout {
                    width: Some(24.0),
                    height: Some(24.0),
                    ..Layout::default()
                })
                .with_semantics_excluded(),
            ],
        )
        .with_layout(Layout {
            width: Some(inner),
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        });
        let header = View::new(
            "resource-detail-description",
            Widget::HitTarget {
                label: "展开或收起简介".into(),
            },
        )
        .with_layout(Layout {
            width: Some(inner),
            ..Layout::default()
        })
        .with_children([header]);
        let mut surface_children = vec![header];
        if self.controller.description_open {
            surface_children.push(
                text(
                    "resource-detail-description-full",
                    description,
                    14.0,
                    ColorRole::OnSurface,
                    false,
                )
                .with_layout(Layout {
                    width: Some(inner),
                    ..Layout::default()
                }),
            );
        }
        let _ = record;
        View::new(
            "resource-detail-description-surface",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 20.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            padding: 16.0,
            gap: 12.0,
            ..Layout::default()
        })
        .with_children(surface_children)
    }

    fn guides_section(&self, width: f32) -> View {
        let surface_width = width;
        let inner = (surface_width - 32.0).max(1.0);
        let header = section_header(
            "resource-detail-guides",
            "攻略",
            if self.controller.guides_open {
                "来自 NextMoe"
            } else {
                "按需展开，来源 NextMoe"
            },
            self.controller.guides_open,
            inner,
        );
        let mut surface_children = vec![header];
        if self.controller.guides_open
            && let Some(guides) = self.controller.guides()
        {
            surface_children.push(resource_guides_ui::view(guides, inner, GUIDE_PREFIX));
        }
        View::new(
            "resource-detail-guides-surface",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 20.0,
            },
        )
        .with_layout(Layout {
            width: Some(surface_width),
            padding: 16.0,
            gap: 12.0,
            ..Layout::default()
        })
        .with_children(surface_children)
    }

    fn characters_section(
        &self,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        scale_factor: f64,
    ) -> View {
        let inner = (width - 32.0).max(1.0);
        let surface_children = {
            let header = section_header(
                "resource-detail-characters",
                "角色",
                if self.controller.characters_open {
                    "来自 NextMoe"
                } else {
                    "按需展开，来源 NextMoe"
                },
                self.controller.characters_open,
                inner,
            );
            let mut children = vec![header];
            if self.controller.characters_open {
                children.push(self.character_content(inner, theme, font, scale_factor));
            }
            children
        };
        View::new(
            "resource-detail-characters-surface",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 20.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            padding: 16.0,
            gap: 12.0,
            ..Layout::default()
        })
        .with_children(surface_children)
    }

    fn character_content(
        &self,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        scale_factor: f64,
    ) -> View {
        match self.controller.characters() {
            CharactersState::NotRequested => {
                let button = MaterialButton::new(
                    "resource-detail-characters-load",
                    "加载角色",
                    ButtonStyle::Text,
                )
                .icon(MaterialIcon::PeopleOutline)
                .view();
                View::group("resource-characters-load-row", [button]).with_layout(Layout {
                    width: Some(width),
                    direction: Direction::Row,
                    ..Layout::default()
                })
            }
            CharactersState::Loading(_) => View::new(
                "resource-characters-progress",
                Widget::ProgressBar {
                    label: "正在加载角色".into(),
                    value: None,
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(4.0),
                ..Layout::default()
            }),
            CharactersState::Failed => View::button(
                "resource-detail-characters-retry",
                "角色加载失败，重试",
                ButtonStyle::Text,
            ),
            CharactersState::Ready(items) if items.is_empty() => text(
                "resource-characters-empty-text",
                "暂无角色信息。",
                14.0,
                ColorRole::OnSurface,
                false,
            ),
            CharactersState::Ready(items) => {
                let cards = items
                    .iter()
                    .map(|character| {
                        character_card(character, &self.covers, theme, font, scale_factor)
                    })
                    .collect::<Vec<_>>();
                View::group("resource-characters", cards).with_layout(Layout {
                    width: Some(width),
                    direction: Direction::Wrap,
                    gap: 12.0,
                    ..Layout::default()
                })
            }
        }
    }
}

fn notice(key: &str, message: &str, is_error: bool, width: f32) -> View {
    View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        padding: 16.0,
        direction: Direction::Row,
        gap: 12.0,
        ..Layout::default()
    })
    .with_children([
        View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon: if is_error {
                    MaterialIcon::ErrorOutline
                } else {
                    MaterialIcon::InfoOutline
                },
                size: 24.0,
                color: if is_error {
                    ColorRole::Error
                } else {
                    ColorRole::OnSurfaceVariant
                },
            },
        )
        .with_layout(Layout {
            width: Some(24.0),
            height: Some(24.0),
            ..Layout::default()
        }),
        text(key, message, 14.0, ColorRole::OnSurface, false).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        }),
    ])
}

fn metadata(record: &CatalogRecord, width: f32) -> View {
    let mut rows: Vec<View> = Vec::new();
    let names: Vec<&str> = std::iter::once(record.title.as_str())
        .chain(record.aliases.iter().map(String::as_str))
        .collect();
    if names.len() > 1 {
        rows.push(metadata_row(
            "resource-detail-names",
            width,
            MaterialIcon::Translate,
            "名称",
            &names.join(" · "),
        ));
    }
    if let Some(developer) = &record.developer {
        rows.push(metadata_row(
            "resource-detail-developer",
            width,
            MaterialIcon::BusinessOutlined,
            "开发商",
            developer,
        ));
    }
    if let Some(released) = &record.released {
        rows.push(metadata_row(
            "resource-detail-released",
            width,
            MaterialIcon::EventOutlined,
            "发售日期",
            released,
        ));
    }
    rows.push(identity_row(record, width));
    let mut separated = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            separated.push(
                View::new(
                    format!("resource-detail-metadata-divider-{index}"),
                    Widget::Divider,
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(1.0),
                    ..Layout::default()
                }),
            );
        }
        separated.push(row);
    }
    View::new(
        "resource-detail-metadata",
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        gap: 0.0,
        ..Layout::default()
    })
    .with_children(separated)
}

fn metadata_row(key: &str, width: f32, icon: MaterialIcon, title: &str, subtitle: &str) -> View {
    View::group(
        key,
        [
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
            }),
            View::group(
                format!("{key}.labels"),
                [
                    text(
                        &format!("{key}.title"),
                        title,
                        16.0,
                        ColorRole::OnSurface,
                        false,
                    ),
                    text(
                        &format!("{key}.subtitle"),
                        subtitle,
                        14.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                grow: 1.0,
                gap: 0.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        padding: 16.0,
        direction: Direction::Row,
        gap: 16.0,
        ..Layout::default()
    })
}

fn identity_row(record: &CatalogRecord, width: f32) -> View {
    let chips = record
        .references()
        .into_iter()
        .map(|reference| {
            let key = format!(
                "resource-detail-source-{}-{}",
                reference.provider, reference.id
            );
            let label = format!("{} {}", provider_label(&reference.provider), reference.id);
            chip(
                &key,
                &label,
                !reference.source_url.is_empty(),
                Some(MaterialIcon::Link),
            )
        })
        .collect::<Vec<_>>();
    let labels_width = (width - 32.0 - 24.0 - 16.0).max(1.0);
    View::group(
        "resource-detail-identity",
        [
            View::new(
                "resource-detail-identity.icon",
                Widget::Icon {
                    icon: MaterialIcon::HubOutlined,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Layout::default()
            }),
            View::group(
                "resource-detail-identity.labels",
                [
                    text(
                        "resource-detail-identity.title",
                        "来源身份",
                        16.0,
                        ColorRole::OnSurface,
                        false,
                    ),
                    View::group("resource-detail-identity-chips", chips).with_layout(Layout {
                        width: Some(labels_width),
                        direction: Direction::Wrap,
                        gap: 8.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                grow: 1.0,
                gap: 4.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        padding: 16.0,
        direction: Direction::Row,
        gap: 16.0,
        ..Layout::default()
    })
}

fn chip(key: &str, label: &str, interactive: bool, icon: Option<MaterialIcon>) -> View {
    let mut content = Vec::new();
    if let Some(icon) = icon {
        content.push(
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 16.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(16.0),
                height: Some(16.0),
                ..Layout::default()
            })
            .with_semantics_excluded(),
        );
    }
    content.push(
        text(
            &format!("{key}.label"),
            label,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        ),
    );
    let content = View::group(format!("{key}.content"), content).with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    });
    let surface = View::new(
        if interactive {
            format!("{key}.surface")
        } else {
            key.to_string()
        },
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 8.0,
        },
    )
    .with_layout(Layout {
        padding: 8.0,
        ..Layout::default()
    })
    .with_children([content]);
    if interactive {
        View::new(
            key,
            Widget::HitTarget {
                label: label.into(),
            },
        )
        .with_children([surface])
    } else {
        surface
    }
}

fn section_header(key: &str, title: &str, subtitle: &str, open: bool, width: f32) -> View {
    let row = View::group(
        format!("{key}.header"),
        [
            View::group(
                format!("{key}.labels"),
                [
                    text(
                        &format!("{key}.title"),
                        title,
                        16.0,
                        ColorRole::OnSurface,
                        false,
                    ),
                    text(
                        &format!("{key}.subtitle"),
                        subtitle,
                        14.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                grow: 1.0,
                gap: 0.0,
                ..Layout::default()
            }),
            View::new(
                format!("{key}.chevron"),
                Widget::Icon {
                    icon: if open {
                        MaterialIcon::ExpandLess
                    } else {
                        MaterialIcon::ExpandMore
                    },
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    });
    View::new(
        key,
        Widget::HitTarget {
            label: title.into(),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
    .with_children([row])
}

fn character_card(
    character: &ResourceCharacter,
    covers: &CoverLoader,
    theme: &Theme,
    font: &mut CpuRenderer,
    scale_factor: f64,
) -> View {
    let key = format!("resource-character-{}", character.id);
    covers.request(&character.image_url);
    let preview = covers.preview(&character.image_url, 96.0, 120.0, scale_factor);
    let frame = View::new(
        format!("{key}.cover-frame"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 16.0,
        },
    )
    .with_layout(Layout {
        width: Some(96.0),
        height: Some(120.0),
        ..Layout::default()
    });
    let cover = if let Some(preview) = preview {
        frame.with_children([View::new(
            format!("{key}.cover"),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: preview.rgba,
            },
        )
        .with_layout(Layout {
            width: Some(96.0),
            height: Some(120.0),
            ..Layout::default()
        })
        .with_semantic_value(character.name.clone())])
    } else {
        frame.with_children([View::new(
            format!("{key}.cover-placeholder"),
            Widget::Icon {
                icon: MaterialIcon::ImageNotSupportedOutlined,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(96.0),
            height: Some(120.0),
            ..Layout::default()
        })
        .with_semantics_excluded()])
    };
    let mut children = vec![centered(&format!("{key}.cover-center"), 120.0, 96.0, cover)];
    let name_format = TextFormat {
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        overflow: rustui::core::model::TextOverflow::Ellipsis,
        ..TextFormat::default()
    };
    let name_width = measure_styled(
        font,
        theme,
        &character.name,
        14.0,
        Some(120.0),
        Some(name_format),
    )
    .width
    .clamp(1.0, 120.0);
    children.push(centered(
        &format!("{key}.name-center"),
        120.0,
        name_width,
        text(
            &format!("{key}.name"),
            &character.name,
            14.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(name_format),
    ));
    if !character.role.is_empty() {
        let role_format = TextFormat {
            weight: 400.0,
            line_height: Some(16.0 / 12.0),
            platform_even_leading: true,
            overflow: rustui::core::model::TextOverflow::Ellipsis,
            ..TextFormat::default()
        };
        let role_width = measure_styled(
            font,
            theme,
            &character.role,
            12.0,
            Some(120.0),
            Some(role_format),
        )
        .width
        .clamp(1.0, 120.0);
        children.push(centered(
            &format!("{key}.role-center"),
            120.0,
            role_width,
            text(
                &format!("{key}.role"),
                &character.role,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(role_format),
        ));
    }
    View::group(key, children).with_layout(Layout {
        width: Some(120.0),
        gap: 0.0,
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
        width: Some(available),
        direction: Direction::Row,
        ..Layout::default()
    })
}

fn link_button(key: &str, label: &str, icon: MaterialIcon) -> View {
    View::new(
        key,
        Widget::HitTarget {
            label: label.into(),
        },
    )
    .with_layout(Layout {
        padding: 8.0,
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    })
    .with_children([
        View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon,
                size: 18.0,
                color: ColorRole::Primary,
            },
        )
        .with_layout(Layout {
            width: Some(18.0),
            height: Some(18.0),
            ..Layout::default()
        })
        .with_semantics_excluded(),
        text(
            &format!("{key}.label"),
            label,
            14.0,
            ColorRole::Primary,
            false,
        ),
    ])
}

fn icon_action(key: &str, label: &str, icon: MaterialIcon, disabled: bool) -> View {
    MaterialIconButton::new(key, label, icon)
        .disabled(disabled)
        .view()
}

fn search_source_card(
    search: &crate::resource_detail_search::DetailSearchState,
    source_id: &str,
    name: &str,
    items: &[crate::resource_catalog_service::ResourceSearchItem],
    width: f32,
    theme: &Theme,
) -> View {
    let header = View::group(
        format!("resource-source-{source_id}-heading"),
        [
            text(
                &format!("resource-source-{source_id}-name"),
                name,
                14.0,
                ColorRole::OnSurface,
                false,
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            View::new(
                format!("resource-source-{source_id}-count-surface"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHighest,
                    radius: 8.0,
                },
            )
            .with_layout(Layout {
                padding: 8.0,
                ..Layout::default()
            })
            .with_children([text(
                &format!("resource-source-{source_id}-count"),
                &format!("可用 {}", items.len()),
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            )]),
        ],
    )
    .with_layout(Layout {
        width: Some((width - 32.0).max(1.0)),
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    });
    let grid = search_grid(search, source_id, items, width - 32.0, theme);
    View::new(
        format!("resource-source-{source_id}"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        padding: 16.0,
        gap: 8.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children([header, grid])
}

fn search_grid(
    search: &crate::resource_detail_search::DetailSearchState,
    source_id: &str,
    items: &[crate::resource_catalog_service::ResourceSearchItem],
    width: f32,
    theme: &Theme,
) -> View {
    let mut grid = AppResponsiveGrid::new(AppResponsiveGridConfig {
        min_item_width: 260.0,
        max_item_width: 420.0,
        item_extent: 240.0,
        scale_with_text: true,
        ..AppResponsiveGridConfig::default()
    });
    let layout = grid.layout(
        f64::from(width),
        items.len(),
        None,
        f64::from(theme.config.text_scale),
        false,
        true,
    );
    let item_width = layout.item_width as f32;
    let children = items
        .iter()
        .enumerate()
        .map(|(index, item)| search_item_card(search, source_id, index, item, item_width))
        .collect();
    grid.content_view(
        &format!("resource-search-grid-{source_id}"),
        children,
        &layout,
        width,
    )
}

fn search_item_card(
    search: &crate::resource_detail_search::DetailSearchState,
    source_id: &str,
    index: usize,
    item: &crate::resource_catalog_service::ResourceSearchItem,
    item_width: f32,
) -> View {
    let key = format!("resource-item-{source_id}-{index}");
    let inner_width = (item_width - 24.0).max(1.0);
    let title = text(
        &format!("{key}.name"),
        &item.name,
        14.0,
        ColorRole::OnSurface,
        false,
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        overflow: rustui::core::model::TextOverflow::Ellipsis,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    });
    let mut children = vec![title];
    if !item.tags.is_empty() {
        children.push(
            text(
                &format!("{key}.tags"),
                &item.tags.join(" · "),
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(TextFormat {
                overflow: rustui::core::model::TextOverflow::Ellipsis,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                width: Some(inner_width),
                ..Layout::default()
            }),
        );
    }
    children.push(
        text(
            &format!("{key}.url"),
            &item.url,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        )
        .with_text_format(TextFormat {
            overflow: rustui::core::model::TextOverflow::Ellipsis,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            width: Some(inner_width),
            ..Layout::default()
        }),
    );
    let mut actions = Vec::new();
    if search.is_direct_download(source_id, item) {
        let pending = search.is_pending_download(source_id, item);
        let label = if pending {
            "解析中"
        } else if search.is_resolved_file(source_id, item) {
            "直接下载"
        } else {
            "下载"
        };
        actions.push(
            AppExpressiveButton::new(label, ButtonStyle::Tonal)
                .icon(MaterialIcon::DownloadOutlined)
                .loading(pending)
                .view(format!("resource-download-{source_id}-{}", item.url)),
        );
    }
    actions.push(
        AppExpressiveButton::new("浏览器打开", ButtonStyle::Text)
            .icon(MaterialIcon::OpenInBrowser)
            .view(format!("resource-open-{}", item.url)),
    );
    children.push(
        View::group(format!("{key}.actions"), actions).with_layout(Layout {
            direction: Direction::Wrap,
            width: Some(inner_width),
            gap: 8.0,
            ..Layout::default()
        }),
    );
    if let Some(message) = search.download_message(source_id, item) {
        children.push(
            text(
                &format!("{key}.download-message"),
                message,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(TextFormat {
                overflow: rustui::core::model::TextOverflow::Ellipsis,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                width: Some(inner_width),
                ..Layout::default()
            }),
        );
    }
    let surface = View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 6.0,
        stretch_children: true,
        width: Some(item_width),
        ..Layout::default()
    })
    .with_children(children);
    View::new(
        key,
        Widget::HitTarget {
            label: format!("打开 {}", item.url),
        },
    )
    .with_layout(Layout {
        width: Some(item_width),
        ..Layout::default()
    })
    .with_children([surface])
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
    use crate::resource_catalog_service::{CatalogLink, CatalogRecord};
    use rustui::{
        core::{Size, UiTree},
        material::{ThemeConfig, measure_styled},
    };
    use serde_json::{Value, json};
    use std::thread;

    fn initial_record() -> CatalogRecord {
        CatalogRecord {
            id: "86".into(),
            provider: "nextmoe".into(),
            title: "详情标题".into(),
            aliases: vec!["别名一".into(), "别名二".into()],
            cover_url: String::new(),
            source_url: "https://www.kungal.com/86".into(),
            tags: vec!["标签甲".into()],
            description: Some("完整简介正文".into()),
            released: Some("2026-01-02".into()),
            developer: Some("开发商甲".into()),
            rating: Some("8.5".into()),
            tag_ids: std::collections::BTreeMap::from([("标签甲".into(), "12".into())]),
            links: vec![CatalogLink {
                label: "官网".into(),
                url: "https://example.test/game".into(),
            }],
            source_references: Vec::new(),
        }
    }

    fn service(record: CatalogRecord) -> CatalogService {
        CatalogService::from_fn(move |raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.detail" => json!({"ok": true, "error": null, "result": record}).to_string(),
                "catalog.guides" => json!({"ok": true, "error": null, "result": {"items": [{
                    "id": "g1", "workId": "86", "source": "来源攻略",
                    "sourceUrl": "https://guides.example/86", "language": "zh-Hans",
                    "endingCount": 2, "saveCount": 4, "routes": []
                }]}}).to_string(),
                "catalog.guide" => json!({"ok": true, "error": null, "result": {
                    "id": "g1", "workId": "86", "source": "来源攻略",
                    "sourceUrl": "https://guides.example/86", "language": "zh-Hans",
                    "endingCount": 2, "saveCount": 4,
                    "routes": [{"title": "真结局路线", "segments": [{
                        "from": "分歧点", "to": "结局甲", "condition": "选择相信",
                        "steps": [{"kind": "save", "text": "保存存档", "alternatives": []}]
                    }]}]
                }}).to_string(),
                "catalog.characters" => json!({"ok": true, "error": null, "result": {"items": [{
                    "id": "c1", "name": "角色甲", "imageUrl": "", "role": "主角"
                }]}}).to_string(),
                "search.start" => json!({"ok": true, "error": null, "result": {"jobId": 9, "queries": ["详情标题", "别名一", "别名二"]}}).to_string(),
                "search.poll" => json!({"ok": true, "error": null, "result": {
                    "job_id": 9, "queries": ["详情标题", "别名一", "别名二"],
                    "status": "completed", "total": 1, "completed": 1,
                    "source_revisions": {"source-one": 1},
                    "results": [{"source_id": "source-one", "name": "来源一",
                        "outcome": "ok", "count": 1, "items": [
                            {"name": "搜索结果标题", "url": "https://results.example/1",
                             "tags": ["DirectLink"]}
                        ]}]
                }}).to_string(),
                "search.release" => json!({"ok": true, "error": null, "result": {"jobId": 9}}).to_string(),
                "search.download" => json!({"ok": true, "error": null, "result": {"id": "download-1"}}).to_string(),
                other => panic!("unexpected {other}"),
            }
        })
    }

    fn settle(ui: &mut ResourceDetailUi) {
        for _ in 0..2000 {
            ui.poll(Duration::from_millis(100));
            if !ui.is_busy() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("detail did not settle");
    }

    fn layout(
        view: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> rustui::core::UiTree {
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("detail view has unique keys");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("detail view lays out");
        tree
    }

    #[test]
    fn detail_page_composes_metadata_walkthroughs_and_characters() {
        let record = initial_record();
        let mut ui = ResourceDetailUi::new(record.clone(), false, service(record));
        ui.activate();
        settle(&mut ui);
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view_page(1280.0, 820.0, &theme, &mut font, 1.0);
        let tree = layout(view, 1280.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        for key in [
            "resource-detail-page",
            "resource-detail-close",
            "resource-detail-title",
            "resource-detail-search-jump",
            "resource-detail-names",
            "resource-detail-developer",
            "resource-detail-released",
            "resource-detail-identity",
            "resource-detail-description",
            "resource-detail-guides",
            "resource-detail-characters",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing {key}"
            );
        }
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == "完整简介正文")
        }));
        for key in [
            "resource-detail-search",
            "resource-detail-back-top",
            "resource-source-source-one",
            "resource-item-source-one-0",
            "resource-open-https://results.example/1",
            "resource-detail-source",
            "resource-detail-link-0",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing {key}"
            );
        }
        for expected in [
            "来源一",
            "可用 1",
            "搜索结果标题",
            "DirectLink",
            "https://results.example/1",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| {
                    matches!(&node.widget, Widget::Text { text, .. } if text == expected)
                }),
                "missing {text}",
                text = expected
            );
        }
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-source".into()
            }),
            ResourceDetailOutcome::OpenUrl(ref url) if url == "https://www.kungal.com/86"
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-search-jump".into()
            }),
            ResourceDetailOutcome::ScrollToSearch
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-back-top".into()
            }),
            ResourceDetailOutcome::ScrollTop
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-link-0".into()
            }),
            ResourceDetailOutcome::OpenUrl(ref url) if url == "https://example.test/game"
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-open-https://results.example/1".into()
            }),
            ResourceDetailOutcome::OpenUrl(ref url) if url == "https://results.example/1"
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-download-source-one-https://results.example/1".into()
            }),
            ResourceDetailOutcome::Changed
        ));
        settle(&mut ui);
        let downloaded = ui.view_page(1280.0, 820.0, &theme, &mut font, 1.0);
        let tree = layout(downloaded, 1280.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == "已加入下载队列")
        }));

        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-description".into()
            }),
            ResourceDetailOutcome::Changed
        ));
        let expanded = ui.view_page(1280.0, 1200.0, &theme, &mut font, 1.0);
        let tree = layout(expanded, 1280.0, 1200.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| {
            node.key == "resource-detail-description-full"
                && matches!(&node.widget, Widget::Text { text, .. } if text == "完整简介正文")
        }));

        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-guides".into()
            }),
            ResourceDetailOutcome::Changed
        ));
        settle(&mut ui);
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: format!("{GUIDE_PREFIX}.guide.g1")
            }),
            ResourceDetailOutcome::Changed
        ));
        settle(&mut ui);
        let guide_view = ui.view_page(1280.0, 1800.0, &theme, &mut font, 1.0);
        let guide_tree = layout(guide_view, 1280.0, 1800.0, &theme, &mut font);
        let guide_snapshot = guide_tree.snapshot(3);
        assert!(
            guide_snapshot
                .nodes
                .iter()
                .any(|node| { node.key == format!("{GUIDE_PREFIX}.source") })
        );
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: format!("{GUIDE_PREFIX}.source")
            }),
            ResourceDetailOutcome::OpenUrl(ref url) if url == "https://guides.example/86"
        ));
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-characters".into()
            }),
            ResourceDetailOutcome::Changed
        ));
        settle(&mut ui);
        let expanded = ui.view_page(1280.0, 1800.0, &theme, &mut font, 1.0);
        let tree = layout(expanded, 1280.0, 1800.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        for expected in [
            "来源攻略",
            "真结局路线",
            "分歧点 → 结局甲",
            "【存档】保存存档",
            "角色甲",
            "主角",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| {
                    matches!(&node.widget, Widget::Text { text, .. } if text == expected)
                }),
                "missing {expected}"
            );
        }
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-tag-0".into()
            }),
            ResourceDetailOutcome::SelectTag { label, id } if label == "标签甲" && id == "12"
        ));
        assert!(matches!(
            ui.handle_command(&Command::Back),
            ResourceDetailOutcome::Close
        ));
    }

    #[test]
    fn character_load_button_requests_characters() {
        let record = initial_record();
        let mut ui = ResourceDetailUi::new(record.clone(), false, service(record));
        ui.activate();
        settle(&mut ui);
        ui.controller.characters_open = true;
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view_page(1280.0, 820.0, &theme, &mut font, 1.0);
        let tree = layout(view, 1280.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(1);
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.key == "resource-detail-characters-load")
        );
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "resource-detail-characters-load".into()
            }),
            ResourceDetailOutcome::Changed
        ));
        assert!(matches!(
            ui.controller.characters(),
            CharactersState::Loading(_)
        ));
    }
}
