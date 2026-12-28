use rustui::{
    core::{
        ButtonStyle, ColorRole, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::TextOverflow,
    },
    flutterdesign::{
        settings::{AppHeaderEnvironment, AppPageHeader},
        settings_tiles::{AppSettingsTile, settings_group},
        theme::AppDesktopDensity,
    },
    material::{AppButtonSize, AppExpressiveButton},
};

use crate::catalog::resource_catalog;
use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, GameLauncherPageHeader, MaterialButton, MaterialIconButton, SPACING_LG,
    SPACING_MD, SPACING_SM, SPACING_XS, vertical_spacer,
};
use crate::package_history_ui::{PackageTask, PackageTaskStatus};
use crate::state::{AppState, Section};

pub fn content(state: &AppState, width: f32, height: f32, package_tasks: &[PackageTask]) -> View {
    match state.section {
        Section::Projects => projects_page(state, package_tasks, width, height),
        Section::Home => simple_page(home_page(state), width, height),
        Section::Resources => simple_page(resources_page(state), width, height),
        Section::Settings => simple_page(settings_page(state), width, height),
    }
}

fn simple_page(page: View, width: f32, height: f32) -> View {
    let scroll = View::new("destination.scroll", Widget::Scroll)
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([page]);
    View::new(
        "destination.surface",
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
    .with_children([scroll])
}

fn home_page(state: &AppState) -> View {
    let query = state.search.trim().to_lowercase();
    let games: Vec<_> = state
        .games
        .iter()
        .enumerate()
        .filter(|(_, game)| {
            query.is_empty()
                || game.title.to_lowercase().contains(&query)
                || game.path.to_lowercase().contains(&query)
        })
        .collect();
    let mut children = vec![
        page_heading(
            "home.heading",
            "游戏库",
            "管理本机游戏，使用 Must You 原生控件显示列表与操作入口。",
        ),
        card(
            "home.add.card",
            vec![
                text(
                    "home.add.title",
                    "添加本机游戏",
                    16.0,
                    ColorRole::OnSurface,
                    true,
                ),
                View::new(
                    "home.path",
                    Widget::Input {
                        label: "可执行文件路径".into(),
                        value: state.game_path.clone(),
                        hint: "例如 D:\\Games\\Example\\game.exe".into(),
                        multiline: false,
                    },
                ),
                action_row(vec![
                    View::button("home.add", "加入游戏库", ButtonStyle::Filled),
                    View::button("home.clear", "清空输入", ButtonStyle::Text),
                ]),
            ],
        ),
        View::new(
            "home.search",
            Widget::Input {
                label: "搜索游戏".into(),
                value: state.search.clone(),
                hint: "按标题或路径筛选".into(),
                multiline: false,
            },
        ),
        text(
            "home.count",
            if query.is_empty() {
                format!("共 {} 项游戏", state.games.len())
            } else {
                format!(
                    "筛选结果 {} 项，共 {} 项游戏",
                    games.len(),
                    state.games.len()
                )
            },
            13.0,
            ColorRole::OnSurfaceVariant,
            false,
        ),
    ];
    if games.is_empty() {
        children.push(card(
            "home.empty",
            vec![
                text(
                    "home.empty.title",
                    "尚未找到游戏",
                    16.0,
                    ColorRole::OnSurface,
                    true,
                ),
                text(
                    "home.empty.body",
                    "填写本机可执行文件路径并加入游戏库，记录会保存到应用数据目录。",
                    14.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                ),
            ],
        ));
    } else {
        for (index, game) in games {
            children.push(game_card(index, &game.title, &game.path));
        }
    }
    page_stack("home.page", children)
}

fn game_card(index: usize, title: &str, path: &str) -> View {
    let info = View::group(
        format!("home.game.{index}.info"),
        [
            text(
                &format!("home.game.{index}.title"),
                title,
                16.0,
                ColorRole::OnSurface,
                true,
            ),
            text(
                &format!("home.game.{index}.path"),
                path,
                13.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Column,
        gap: 4.0,
        grow: 1.0,
        ..Layout::default()
    });
    let actions = View::group(
        format!("home.game.{index}.actions"),
        [
            View::button(format!("home.launch.{index}"), "启动", ButtonStyle::Filled),
            View::button(format!("home.remove.{index}"), "移除", ButtonStyle::Text),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    });
    card(
        &format!("home.game.{index}.card"),
        vec![
            View::group(format!("home.game.{index}.row"), [info, actions]).with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                stretch_children: true,
                ..Layout::default()
            }),
        ],
    )
}

fn project_button(
    key: &str,
    label: &str,
    style: ButtonStyle,
    icon: Option<MaterialIcon>,
    disabled: bool,
    loading: bool,
) -> View {
    if DESKTOP_LAYOUT {
        let mut button = MaterialButton::new(key, label, style)
            .disabled(disabled)
            .loading(loading);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        button.view()
    } else {
        let mut button = AppExpressiveButton::new(label, style)
            .size(AppButtonSize::Small)
            .disabled(disabled)
            .loading(loading);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        let mut view = button.material_icon_view(key);
        if style == ButtonStyle::Text {
            view.button_inset = Some(12.0);
        }
        view
    }
}

fn projects_page(state: &AppState, package_tasks: &[PackageTask], width: f32, height: f32) -> View {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let selected = state.selected_game();
    let packaging = package_tasks.iter().any(|task| {
        matches!(
            task.status,
            PackageTaskStatus::Queued | PackageTaskStatus::Running
        )
    });
    let mut header = AppPageHeader::new("工程");
    header.actions = vec![
        MaterialIconButton::new(
            "open-compatibility-lab",
            "兼容性测试中心",
            MaterialIcon::ScienceOutlined,
        )
        .page_action(),
        MaterialIconButton::new("open-package-history", "打包记录", MaterialIcon::History)
            .page_action(),
    ];
    let header = header.view_with_options(
        "projects.header",
        AppHeaderEnvironment {
            desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
            ..AppHeaderEnvironment::default()
        },
    );
    let section_header = GameLauncherPageHeader::new("可打包游戏")
        .description("选择游戏后打包为独立发行包；打包记录与兼容性测试在右上角。")
        .icon(MaterialIcon::Inventory2Outlined)
        .top_aligned_view("projects-section-header");

    let (body_size, body_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    let (small_size, small_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::SUPPORTING
    } else {
        (12.0, 16.0)
    };
    let (title_size, title_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (16.0, 24.0)
    };
    let mut target = vec![
        project_text(
            "projects-target-caption",
            "打包目标",
            body_size,
            body_line,
            600.0,
            ColorRole::OnSurface,
            TextOverflow::Ellipsis,
        ),
        vertical_spacer("projects-target-caption-gap", SPACING_XS),
        project_text(
            "projects-target-title",
            &selected
                .map(|game| game.display_title())
                .unwrap_or_else(|| "先添加或选择游戏".into()),
            title_size,
            title_line,
            600.0,
            ColorRole::OnSurface,
            TextOverflow::Wrap,
        ),
    ];
    if let Some(game) = selected {
        target.push(vertical_spacer("projects-target-detail-gap", 4.0));
        target.push(project_text(
            "projects-target-detail",
            &format!("{} · {}", game.engine_label(), game.path),
            small_size,
            small_line,
            400.0,
            ColorRole::OnSurfaceVariant,
            TextOverflow::Wrap,
        ));
    }
    target.push(vertical_spacer("projects-target-actions-gap", SPACING_MD));
    target.push(
        View::group(
            "projects-target-actions",
            [
                project_button(
                    "projects-package-game",
                    if packaging {
                        "正在打包"
                    } else {
                        "打包选中游戏"
                    },
                    ButtonStyle::Filled,
                    Some(MaterialIcon::ArchiveOutlined),
                    selected.is_none(),
                    packaging,
                ),
                project_button(
                    "projects-add-game",
                    "添加游戏",
                    ButtonStyle::Outlined,
                    Some(MaterialIcon::Add),
                    false,
                    false,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Wrap,
            gap: SPACING_SM,
            ..Layout::default()
        }),
    );
    let target_card = View::new(
        "projects-target-card",
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 24.0,
        },
    )
    .with_layout(Layout {
        padding: SPACING_MD,
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(target);

    // Flutter Card reserves 4dp on each edge, outside the painted surface.
    let target_card = View::group("projects-target-margin", [target_card]).with_layout(Layout {
        padding: 4.0,
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    });
    let task_header = View::group(
        "projects-task-header",
        [
            project_text(
                "projects-task-title",
                "打包任务",
                title_size,
                title_line,
                600.0,
                ColorRole::OnSurface,
                TextOverflow::Ellipsis,
            )
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            project_button(
                "projects-task-history",
                "查看全部",
                ButtonStyle::Text,
                None,
                false,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: SPACING_XS,
        ..Layout::default()
    });
    let mut task_children = vec![task_header];
    if package_tasks.is_empty() {
        task_children.push(project_text(
            "projects-task-empty",
            "暂无打包任务。选择游戏后开始打包。",
            body_size,
            body_line,
            400.0,
            ColorRole::OnSurfaceVariant,
            TextOverflow::Wrap,
        ));
    } else {
        let start = package_tasks.len().saturating_sub(3);
        for task in &package_tasks[start..] {
            task_children.push(project_package_task_row(task));
        }
    }
    let task_section = View::group("projects-package-tasks", task_children).with_layout(Layout {
        direction: Direction::Column,
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    });

    let mut children = vec![
        section_header,
        vertical_spacer("projects-section-gap", SPACING_LG),
        target_card,
        vertical_spacer("projects-target-gap", SPACING_LG),
        task_section,
        vertical_spacer("projects-task-gap", SPACING_LG),
    ];
    children.push(project_text(
        "projects-library-title",
        "游戏库",
        title_size,
        title_line,
        600.0,
        ColorRole::OnSurface,
        TextOverflow::Ellipsis,
    ));
    children.push(vertical_spacer("projects-library-gap", SPACING_SM));
    let ordered = state.sorted_game_indices();
    if ordered.is_empty() {
        children.push(project_text(
            "projects.empty",
            "游戏库为空。先在主页添加游戏，再来打包。",
            body_size,
            body_line,
            400.0,
            ColorRole::OnSurfaceVariant,
            TextOverflow::Wrap,
        ));
    } else {
        for index in ordered {
            let game = &state.games[index];
            children.push(project_game_tile(
                game,
                state.selected_game_path.as_deref() == Some(game.path.as_str()),
            ));
        }
    }
    let body = View::group("projects.page", children).with_layout(Layout {
        direction: Direction::Column,
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    });
    let horizontal_padding = crate::game_launcher_layout::adaptive_horizontal_padding(width);
    let body_max_width = width.min(1200.0);
    let content_width = (body_max_width - 2.0 * horizontal_padding).max(1.0);
    let outer = ((width - body_max_width) * 0.5).max(0.0) + horizontal_padding;
    let padded = View::group(
        "projects.page-padding",
        [
            vertical_spacer(
                "projects.top-padding",
                crate::game_launcher_layout::adaptive_vertical_padding(width),
            ),
            View::group(
                "projects.page-row",
                [
                    crate::game_launcher_layout::spacer("projects.left-padding", outer),
                    body.with_layout(Layout {
                        width: Some(content_width),
                        direction: Direction::Column,
                        gap: 0.0,
                        stretch_children: true,
                        ..Layout::default()
                    }),
                    crate::game_launcher_layout::spacer("projects.right-padding", outer),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                direction: Direction::Row,
                gap: 0.0,
                ..Layout::default()
            }),
            vertical_spacer("projects.bottom-padding", 32.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    let scroll = View::new("destination.scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([padded]);
    View::new(
        "destination.surface",
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children([header, scroll])
}

fn project_package_task_row(task: &PackageTask) -> View {
    let icon = match task.status {
        PackageTaskStatus::Queued => MaterialIcon::Schedule,
        PackageTaskStatus::Running => MaterialIcon::Autorenew,
        PackageTaskStatus::Requested => MaterialIcon::DescriptionOutlined,
        PackageTaskStatus::Succeeded => MaterialIcon::CheckCircleOutline,
        PackageTaskStatus::Failed => MaterialIcon::ErrorOutline,
    };
    let (body_size, body_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY_LARGE
    } else {
        (16.0, 24.0)
    };
    let (subtitle_size, subtitle_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    let mut children = vec![
        View::new(
            format!("projects-package-task-{}.icon", task.id),
            Widget::Icon {
                icon,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_semantics_excluded(),
        View::group(
            format!("projects-package-task-{}.labels", task.id),
            [
                project_text(
                    &format!("projects-package-task-{}.title", task.id),
                    &task.title,
                    body_size,
                    body_line,
                    400.0,
                    ColorRole::OnSurface,
                    TextOverflow::Ellipsis,
                ),
                project_text(
                    &format!("projects-package-task-{}.detail", task.id),
                    &task.detail,
                    subtitle_size,
                    subtitle_line,
                    400.0,
                    ColorRole::OnSurfaceVariant,
                    TextOverflow::Wrap,
                ),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            gap: 0.0,
            ..Layout::default()
        }),
    ];
    if task.status == PackageTaskStatus::Running {
        children.push(
            View::new(
                format!("projects-package-task-{}.progress", task.id),
                Widget::Progress {
                    label: task.title.clone(),
                    value: task.progress.unwrap_or(0.0).clamp(0.0, 1.0),
                },
            )
            .with_layout(Layout {
                width: Some(22.0),
                height: Some(22.0),
                ..Layout::default()
            }),
        );
    }
    View::group(format!("projects-package-task-{}", task.id), children).with_layout(Layout {
        min_height: if DESKTOP_LAYOUT { 46.0 } else { 72.0 },
        direction: Direction::Row,
        gap: if DESKTOP_LAYOUT { 10.0 } else { 16.0 },
        stretch_children: false,
        ..Layout::default()
    })
}

fn project_game_tile(game: &crate::state::GameEntry, selected: bool) -> View {
    let (title_size, title_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY_LARGE
    } else {
        (16.0, 24.0)
    };
    let (subtitle_size, subtitle_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    let foreground = if selected {
        ColorRole::Primary
    } else {
        ColorRole::OnSurface
    };
    let secondary = if selected {
        ColorRole::Primary
    } else {
        ColorRole::OnSurfaceVariant
    };
    let row = View::group(
        format!("projects-game-{}-row", game.path),
        [
            View::new(
                format!("projects-game-{}-icon", game.path),
                Widget::Icon {
                    icon: MaterialIcon::FolderOutlined,
                    size: 24.0,
                    color: secondary,
                },
            )
            .with_semantics_excluded(),
            View::group(
                format!("projects-game-{}-labels", game.path),
                [
                    project_text(
                        &format!("projects-game-{}-title", game.path),
                        &game.display_title(),
                        title_size,
                        title_line,
                        400.0,
                        foreground,
                        TextOverflow::Ellipsis,
                    ),
                    project_text(
                        &format!("projects-game-{}-subtitle", game.path),
                        &format!("{} · {}", game.engine_label(), game.path),
                        subtitle_size,
                        subtitle_line,
                        400.0,
                        secondary,
                        TextOverflow::Ellipsis,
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
        min_height: if DESKTOP_LAYOUT { 46.0 } else { 72.0 },
        direction: Direction::Row,
        gap: if DESKTOP_LAYOUT { 10.0 } else { 16.0 },
        ..Layout::default()
    });
    View::new(
        format!("projects-game-{}", game.path),
        Widget::HitTarget {
            label: format!("选择 {}", game.display_title()),
        },
    )
    .with_layout(Layout {
        stretch_children: true,
        ..Layout::default()
    })
    .with_semantic_selected(selected)
    .with_children([row])
}

#[allow(clippy::too_many_arguments)]
fn project_text(
    key: &str,
    value: &str,
    size: f32,
    line: f32,
    weight: f32,
    color: ColorRole,
    overflow: TextOverflow,
) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.to_owned(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight,
        line_height: Some(line / size),
        platform_even_leading: true,
        overflow,
        ..TextFormat::default()
    })
}

fn resources_page(state: &AppState) -> View {
    let catalog = resource_catalog();
    let total: usize = catalog
        .categories
        .iter()
        .map(|category| category.sites.len())
        .sum();
    let query = state.resource_query.trim().to_lowercase();
    let mut filter_row = vec![View::button(
        "resources.filter.0",
        "全部",
        filter_style(state.resource_category == 0),
    )];
    for (index, category) in catalog.categories.iter().enumerate() {
        filter_row.push(View::button(
            format!("resources.filter.{}", index + 1),
            format!("{} ({})", category.name, category.sites.len()),
            filter_style(state.resource_category == index + 1),
        ));
    }
    filter_row.push(View::button(
        "resources.clear",
        "清空筛选",
        ButtonStyle::Text,
    ));
    let mut children = vec![
        page_heading(
            "resources.heading",
            "资源",
            "浏览随启动器维护的多览资源源目录。",
        ),
        summary_card(
            "resources.summary",
            &catalog.name,
            &format!(
                "共 {} 个分类、{} 个站点条目。完整作品搜索由 Rust 共享核心提供。",
                catalog.categories.len(),
                total
            ),
        ),
        View::new(
            "resources.query",
            Widget::Input {
                label: "筛选资源源".into(),
                value: state.resource_query.clone(),
                hint: "输入站点名称或域名".into(),
                multiline: false,
            },
        ),
        View::group("resources.filters", filter_row).with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        }),
    ];
    let mut visible = 0usize;
    for (category_index, category) in catalog.categories.iter().enumerate() {
        if state.resource_category > 0 && state.resource_category != category_index + 1 {
            continue;
        }
        for (site_index, site) in category.sites.iter().enumerate() {
            if !query.is_empty()
                && !site.name.to_lowercase().contains(&query)
                && !site.url.to_lowercase().contains(&query)
                && !category.name.to_lowercase().contains(&query)
            {
                continue;
            }
            visible += 1;
            if visible > 24 {
                continue;
            }
            let mut flags = Vec::new();
            if site.requires_login {
                flags.push("需要登录");
            }
            if site.requires_shared_password {
                flags.push("需要共享密码");
            }
            if site.duplicate {
                flags.push("重复条目");
            }
            let detail = if flags.is_empty() {
                site.url.clone()
            } else {
                format!("{} · {}", site.url, flags.join("、"))
            };
            children.push(card(
                &format!("resources.site.{category_index}.{site_index}"),
                vec![
                    text(
                        &format!("resources.site.{category_index}.{site_index}.title"),
                        &site.name,
                        15.0,
                        ColorRole::OnSurface,
                        true,
                    ),
                    text(
                        &format!("resources.site.{category_index}.{site_index}.detail"),
                        &detail,
                        13.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            ));
        }
    }
    children.push(text(
        "resources.result_count",
        if visible == 0 {
            "没有匹配的资源源".to_string()
        } else if visible > 24 {
            format!("匹配 {visible} 项，当前显示前 24 项")
        } else {
            format!("匹配 {visible} 项")
        },
        13.0,
        ColorRole::OnSurfaceVariant,
        false,
    ));
    page_stack("resources.page", children)
}

fn settings_page(_state: &AppState) -> View {
    page_stack(
        "settings.page",
        vec![
            AppPageHeader::new("引擎、模型与打包壳").view(
                "settings.header",
                crate::game_launcher_layout::DESKTOP_LAYOUT,
                0.0,
                false,
            ),
            settings_entry_card(
                "settings.full",
                "完整设置",
                "外观、显示、性能、翻译与虚拟按键",
                MaterialIcon::SettingsOutlined,
                "打开",
                false,
            ),
            settings_entry_card(
                "settings.resource-search",
                "资源搜索",
                "搜索并发、TouchGal 令牌与 Charlotte 站点配置",
                MaterialIcon::TravelExploreRounded,
                "配置",
                false,
            ),
            settings_entry_card(
                "settings.engine-status",
                "引擎与外置应用状态",
                "检查已安装引擎、运行库与外置应用的可用性",
                MaterialIcon::ExtensionOutlined,
                "检查",
                true,
            ),
            text(
                "settings.runtime.heading",
                "运行组件",
                20.0,
                ColorRole::OnSurface,
                true,
            ),
            text(
                "settings.runtime.description",
                "统一管理游戏引擎、本地视觉模型与打包壳的下载、导入和校验。",
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            text(
                "settings.runtime.hint",
                "下载任务在后台继续运行，可随时返回查看状态或重试。",
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ],
    )
}

fn settings_entry_card(
    key: &str,
    title: &str,
    subtitle: &str,
    icon: MaterialIcon,
    action: &str,
    disabled: bool,
) -> View {
    let tile = AppSettingsTile::new(title)
        .subtitle(subtitle)
        .icon(icon)
        .disabled(disabled)
        .open(key, action);
    settings_group(&format!("{key}.group"), None, vec![tile])
}

fn filter_style(selected: bool) -> ButtonStyle {
    if selected {
        ButtonStyle::Tonal
    } else {
        ButtonStyle::Outlined
    }
}

fn page_stack(key: &str, children: Vec<View>) -> View {
    View::group(key, children).with_layout(Layout {
        padding: 24.0,
        gap: 16.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn page_heading(key: &str, title: &str, subtitle: &str) -> View {
    View::group(
        format!("{key}.group"),
        [
            text(
                &format!("{key}.title"),
                title,
                28.0,
                ColorRole::OnSurface,
                true,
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
        gap: 6.0,
        ..Layout::default()
    })
}

fn summary_card(key: &str, title: &str, body: &str) -> View {
    card(
        key,
        vec![
            text(
                &format!("{key}.title"),
                title,
                16.0,
                ColorRole::OnSurface,
                true,
            ),
            text(
                &format!("{key}.body"),
                body,
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ],
    )
}

fn card(key: &str, children: Vec<View>) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 16.0,
        },
    )
    .with_layout(Layout {
        padding: 18.0,
        gap: 10.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(children)
}

fn action_row(children: Vec<View>) -> View {
    View::group("action.row", children).with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    })
}

fn text(key: &str, value: impl Into<String>, size: f32, color: ColorRole, heading: bool) -> View {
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
    use crate::{
        resource_settings::ResourceSettingsController,
        state::{AppSettings, GameEntry},
    };
    use rustui::{
        core::{Size, UiTree},
        material::{Theme, ThemeConfig, measure_styled},
        render::CpuRenderer,
    };

    fn state() -> AppState {
        AppState {
            section: Section::Projects,
            search: String::new(),
            game_path: String::new(),
            games: vec![
                GameEntry {
                    title: "Beta".into(),
                    path: "D:\\Games\\Beta.exe".into(),
                    ..GameEntry::default()
                },
                GameEntry {
                    title: "Alpha".into(),
                    path: "D:\\Games\\Alpha.exe".into(),
                    last_played: Some(5),
                    ..GameEntry::default()
                },
            ],
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings::default(),
            resource_settings: ResourceSettingsController::new(
                std::env::temp_dir().join("must-you-ui-projects-test"),
            ),
            status: String::new(),
            launch_notice: None,
            library_path: std::env::temp_dir()
                .join("must-you-ui-projects-test")
                .join("library.json"),
        }
    }

    fn contains_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| contains_key(child, key))
    }

    #[test]
    fn projects_page_uses_source_sections_and_real_game_entries() {
        let state = state();
        let view = content(&state, 1000.0, 700.0, &[]);
        for key in [
            "destination.scroll",
            "projects.header",
            "projects-target-card",
            "projects-task-header",
            "projects-task-empty",
            "projects-game-D:\\Games\\Alpha.exe",
            "projects-game-D:\\Games\\Beta.exe",
        ] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(contains_key(&view, "projects-target-actions"));
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("projects view keys are unique");
        tree.layout_styled(Size::new(1000.0, 700.0), |text, size, width, format| {
            measure_styled(&mut font, &theme, text, size, width, format)
        })
        .expect("projects view lays out");
    }
}
