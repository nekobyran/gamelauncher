//! Top actions, empty state and game library tiles.
use super::*;
use crate::game_launcher_layout::{DESKTOP_LAYOUT, SPACING_SM};
use rustui::material::AppButtonSize;

// Flutter applies the compact desktop visual density to the 48dp constraints.
pub(super) const TOP_ACTION_SIZE: f32 = if DESKTOP_LAYOUT { 40.0 } else { 48.0 };
const ACTION_STRIP_HEIGHT: f32 = 48.0;

pub(super) fn top_bar_height(width: f32) -> f32 {
    let second_row = if wide_top_bar(width) {
        0.0
    } else {
        4.0 + ACTION_STRIP_HEIGHT
    };
    2.0 * SPACING_XS + TOP_ACTION_SIZE + second_row
}

pub(super) fn wide_top_bar(width: f32) -> bool {
    width - SPACING_MD - SPACING_SM >= 840.0
}

fn body_dimensions() -> (f32, f32) {
    if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    }
}

pub(super) fn pager_icons() -> AppPageIconSlots {
    let icon = |name: &str, icon| {
        View::new(
            name,
            Widget::Icon {
                icon,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
    };
    AppPageIconSlots {
        first: icon("home.page.first-icon", MaterialIcon::FirstPageRounded),
        previous: icon("home.page.previous-icon", MaterialIcon::ChevronLeftRounded),
        next: icon("home.page.next-icon", MaterialIcon::ChevronRightRounded),
        last: icon("home.page.last-icon", MaterialIcon::LastPageRounded),
    }
}

pub(super) fn top_action_bar(state: &AppState, width: f32, height: f32, packaging: bool) -> View {
    let selected = state.selected_game();
    let status_text = if let Some(notice) = state.launch_notice.as_deref() {
        notice.to_owned()
    } else if let Some(game) = selected {
        format!(
            "{} 个游戏 · {} · {}",
            state.games.len(),
            game.engine_label(),
            game.display_title()
        )
    } else {
        format!("{} 个游戏 · 等待添加游戏", state.games.len())
    };
    let (size, line_height) = body_dimensions();
    let status = View::new(
        "home.library-status",
        Widget::Text {
            text: status_text,
            size,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        overflow: TextOverflow::Ellipsis,
        line_height: Some(line_height / size),
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.25 },
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    });
    let actions = || {
        View::group(
            "home.top-actions",
            [
                icon_action(
                    "top-launch-game",
                    "启动已选游戏",
                    MaterialIcon::PlayArrowOutlined,
                    Some(MaterialIcon::PlayCircle),
                    selected.is_none(),
                    selected.is_some(),
                ),
                icon_action(
                    "top-add-game",
                    "添加游戏",
                    MaterialIcon::AddCircleOutline,
                    None,
                    false,
                    false,
                ),
                icon_action(
                    "top-package-game",
                    "打包游戏",
                    MaterialIcon::Inventory2Outlined,
                    Some(MaterialIcon::Inventory2),
                    packaging,
                    false,
                ),
                icon_action(
                    "top-ai-workbench",
                    "AI 工作台",
                    MaterialIcon::AutoAwesomeOutlined,
                    None,
                    false,
                    false,
                ),
                icon_action(
                    "top-settings",
                    "设置",
                    MaterialIcon::Tune,
                    None,
                    false,
                    false,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        })
    };
    let scan = || {
        icon_action(
            "scan-local-games",
            "自动识别本地游戏",
            MaterialIcon::Search,
            Some(MaterialIcon::ManageSearch),
            false,
            false,
        )
    };
    let content = if wide_top_bar(width) {
        View::group(
            "home.top-row",
            [
                status,
                spacer("home.status-gap", SPACING_XS),
                actions(),
                scan(),
            ],
        )
        .with_layout(Layout {
            height: Some(TOP_ACTION_SIZE),
            direction: Direction::Row,
            gap: 0.0,
            grow: 1.0,
            ..Layout::default()
        })
    } else {
        let row = View::group(
            "home.top-row",
            [status, spacer("home.status-gap", SPACING_XS), scan()],
        )
        .with_layout(Layout {
            height: Some(TOP_ACTION_SIZE),
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        });
        let strip_width = (width - SPACING_MD - SPACING_SM).max(1.0);
        let strip =
            centered_row("top-actions-scroll", actions(), strip_width).with_layout(Layout {
                width: Some(strip_width),
                height: Some(ACTION_STRIP_HEIGHT),
                direction: Direction::Row,
                gap: 0.0,
                ..Layout::default()
            });
        View::group(
            "home.top-compact",
            [row, vertical_spacer("home.top-action-gap", 4.0), strip],
        )
        .with_layout(Layout {
            height: Some(TOP_ACTION_SIZE + 4.0 + ACTION_STRIP_HEIGHT),
            direction: Direction::Column,
            gap: 0.0,
            grow: 1.0,
            stretch_children: true,
            ..Layout::default()
        })
    };
    let inset = View::group(
        "home.top-bar-inset",
        [
            spacer("home.top-left-inset", 16.0),
            content,
            spacer("home.top-right-inset", 12.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    });
    View::new(
        "home.top-bar",
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        gap: 0.0,
        ..Layout::default()
    })
    .with_children([inset])
}

pub(super) fn empty_library(
    width: f32,
    height: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let content_width = (width - 2.0 * SPACING_LG).clamp(1.0, 560.0);
    let action = |key: &str, label: &str, style: ButtonStyle, symbol: MaterialIcon| {
        if DESKTOP_LAYOUT {
            MaterialButton::new(key, label, style).icon(symbol).view()
        } else {
            let button = AppExpressiveButton::new(label, style)
                .size(AppButtonSize::Small)
                .icon(symbol)
                .material_icon_view(key);
            View::group(format!("{key}.touch"), [button]).with_layout(Layout {
                direction: Direction::Row,
                height: Some(48.0),
                ..Layout::default()
            })
        }
    };
    let actions = View::group(
        "home-empty-actions",
        [
            action(
                "home-empty-add",
                "添加游戏",
                ButtonStyle::Filled,
                MaterialIcon::Add,
            ),
            action(
                "home-empty-scan",
                "自动识别",
                ButtonStyle::Outlined,
                MaterialIcon::ManageSearchOutlined,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Wrap,
        gap: SPACING_SM,
        max_width: Some(content_width),
        ..Layout::default()
    });
    let (heading_size, heading_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::HEADING
    } else {
        (24.0, 32.0)
    };
    let icon = View::new(
        "home-empty.icon",
        Widget::Icon {
            icon: MaterialIcon::VideoLibraryOutlined,
            size: 56.0,
            color: ColorRole::Primary,
        },
    )
    .with_layout(Layout {
        width: Some(56.0),
        height: Some(56.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let title = View::new(
        "home-empty.title",
        Widget::Text {
            text: "未发现游戏".into(),
            size: heading_size,
            color: ColorRole::OnSurface,
            heading: true,
        },
    )
    .with_text_format(TextFormat {
        weight: if DESKTOP_LAYOUT { 600.0 } else { 400.0 },
        line_height: Some(heading_line / heading_size),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    });
    let message = crate::game_launcher_layout::centered_wrapped_body(
        "home-empty.message",
        "可把游戏放入 Download、Games、KRKR、Kirikiroid、YukiHub、JoiPlay、ONS 或 RPGMaker 等目录，或手动添加。",
        content_width,
        theme,
        font,
        body_dimensions(),
    );
    let content = View::group(
        "home-empty",
        [
            centered_row("home-empty.icon-row", icon, content_width),
            vertical_spacer("home-empty.icon-gap", SPACING_MD),
            centered_row("home-empty.title-row", title, content_width),
            vertical_spacer("home-empty.title-gap", SPACING_XS),
            message,
            vertical_spacer("home-empty.message-gap", SPACING_LG),
            centered_row("home-empty.actions-row", actions, content_width),
        ],
    )
    .with_layout(Layout {
        width: Some(content_width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    let scroll_content = View::group(
        "home-empty.scroll-content",
        [
            flex_spacer("home-empty.top-flex"),
            centered_row("home-empty.center-row", content, width),
            flex_spacer("home-empty.bottom-flex"),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        min_height: height,
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    View::new("home-empty-scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([scroll_content])
}

pub(super) struct TileMeasurements {
    pub(super) title: String,
    pub(super) title_height: f32,
    pub(super) subtitle: String,
    pub(super) subtitle_height: f32,
    pub(super) cover_width: f32,
    pub(super) cover_height: f32,
}

pub(super) fn measure_tile(
    game: &GameEntry,
    item_width: f32,
    extent: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> TileMeasurements {
    let inner_width = (item_width - 24.0).max(1.0);
    let title_size = AppDesktopDensity::BODY.0;
    let title_format = TextFormat {
        weight: 700.0,
        line_height: Some(1.2),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    };
    let display_title = game.display_title();
    let (title, title_height) = crate::game_launcher_layout::fit_two_line_text(
        font,
        theme,
        &display_title,
        title_size,
        inner_width,
        title_format,
    );
    let subtitle = game.subtitle();
    let (subtitle_size, subtitle_line) = AppDesktopDensity::SUPPORTING;
    let subtitle_format = TextFormat {
        weight: 400.0,
        line_height: Some(subtitle_line / subtitle_size),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    };
    let subtitle_height = measure_styled(
        font,
        theme,
        &subtitle,
        subtitle_size,
        Some(inner_width),
        Some(subtitle_format),
    )
    .height
    .max(1.0);
    let cover_width = inner_width;
    let cover_height = (extent - 24.0 - 8.0 - title_height - 4.0 - subtitle_height).max(1.0);
    TileMeasurements {
        title,
        title_height,
        subtitle,
        subtitle_height,
        cover_width,
        cover_height,
    }
}

pub(super) fn game_tile(
    game: &GameEntry,
    selected: bool,
    preview: Option<&CoverPreview>,
    measured: &TileMeasurements,
    theme: &Theme,
) -> View {
    let background = if selected {
        ColorRole::SecondaryContainer
    } else {
        ColorRole::SurfaceContainerLow
    };
    let foreground = if selected {
        ColorRole::OnSecondaryContainer
    } else {
        ColorRole::OnSurface
    };
    let subtitle_color = if selected {
        ColorRole::OnSecondaryContainer
    } else {
        ColorRole::OnSurfaceVariant
    };
    let cover_key = format!("game-tile-{}.cover", game.path);
    let accent = game.engine_visual().accent;
    let high = theme.color(ColorRole::SurfaceContainerHighest).to_rgba8();
    let low = theme.color(ColorRole::SurfaceContainerLow).to_rgba8();
    let cover = if let Some(preview) = preview {
        View::new(
            cover_key.clone(),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: Arc::clone(&preview.rgba),
            },
        )
        .with_layout(Layout {
            width: Some(measured.cover_width),
            height: Some(measured.cover_height),
            ..Layout::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: 6.0,
            top_right: 6.0,
            bottom_right: 6.0,
            bottom_left: 6.0,
        })
        .with_semantic_value(game.display_title())
    } else {
        let gradient = fallback_gradient(
            accent,
            [high[0], high[1], high[2]],
            [low[0], low[1], low[2]],
        );
        let icon_left = (measured.cover_width - 42.0).max(0.0) / 2.0;
        let icon_top = (measured.cover_height - 42.0).max(0.0) / 2.0;
        View::group(
            cover_key.clone(),
            [
                View::new(
                    format!("{cover_key}.background"),
                    Widget::RasterImage {
                        width: 32,
                        height: 32,
                        rgba: gradient,
                    },
                )
                .with_layout(Layout {
                    width: Some(measured.cover_width),
                    height: Some(measured.cover_height),
                    ..Layout::default()
                }),
                View::new(
                    format!("{cover_key}.icon"),
                    Widget::Icon {
                        icon: game.engine_visual().icon,
                        size: 42.0,
                        color: ColorRole::OnSurface,
                    },
                )
                .with_layout(Layout {
                    width: Some(42.0),
                    height: Some(42.0),
                    absolute: Some(AbsolutePosition {
                        left: icon_left,
                        top: icon_top,
                    }),
                    ..Layout::default()
                })
                .with_semantics_excluded(),
            ],
        )
        .with_layout(Layout {
            width: Some(measured.cover_width),
            height: Some(measured.cover_height),
            ..Layout::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: 6.0,
            top_right: 6.0,
            bottom_right: 6.0,
            bottom_left: 6.0,
        })
    };
    let card = View::new(
        format!("game-tile-{}.surface", game.path),
        Widget::Surface {
            color: background,
            radius: 20.0,
        },
    )
    .with_surface_border(
        if selected {
            ColorRole::Primary
        } else {
            ColorRole::OutlineVariant
        },
        2.0,
        1.0,
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 0.0,
        grow: 1.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children([
        cover,
        View::group(format!("game-tile-{}.gap-cover", game.path), []).with_layout(Layout {
            height: Some(8.0),
            ..Layout::default()
        }),
        View::new(
            format!("game-tile-{}.title", game.path),
            Widget::Text {
                text: measured.title.clone(),
                size: AppDesktopDensity::BODY.0,
                color: foreground,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 700.0,
            line_height: Some(1.2),
            platform_even_leading: true,
            overflow: TextOverflow::Wrap,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            height: Some(measured.title_height),
            ..Layout::default()
        }),
        View::group(format!("game-tile-{}.gap-title", game.path), []).with_layout(Layout {
            height: Some(4.0),
            ..Layout::default()
        }),
        View::new(
            format!("game-tile-{}.subtitle", game.path),
            Widget::Text {
                text: measured.subtitle.clone(),
                size: AppDesktopDensity::SUPPORTING.0,
                color: subtitle_color,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 400.0,
            line_height: Some(AppDesktopDensity::SUPPORTING.1 / AppDesktopDensity::SUPPORTING.0),
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            height: Some(measured.subtitle_height),
            ..Layout::default()
        }),
    ]);
    View::new(
        format!("game-tile-{}", game.path),
        Widget::HitTarget {
            label: game.display_title(),
        },
    )
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
    .with_semantic_selected(selected)
    .with_children([card])
}

pub(super) fn fallback_gradient(accent: [u8; 3], high: [u8; 3], low: [u8; 3]) -> Arc<[u8]> {
    type GradientKey = ([u8; 3], [u8; 3], [u8; 3]);
    static CACHE: OnceLock<Mutex<HashMap<GradientKey, Arc<[u8]>>>> = OnceLock::new();
    let key = (accent, high, low);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(existing) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .cloned()
    {
        return existing;
    }
    const SIZE: usize = 32;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let t = (x + y) as f32 / ((SIZE - 1) * 2) as f32;
            let (color, alpha) = if t <= 0.5 {
                let amount = t / 0.5;
                (
                    blend_rgb(accent, high, amount),
                    0.78 + (1.0 - 0.78) * amount,
                )
            } else {
                let amount = (t - 0.5) / 0.5;
                (blend_rgb(high, low, amount), 1.0)
            };
            rgba.extend_from_slice(&[color[0], color[1], color[2], (alpha * 255.0).round() as u8]);
        }
    }
    let rgba: Arc<[u8]> = Arc::from(rgba);
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(key, Arc::clone(&rgba));
    rgba
}

pub(super) fn blend_rgb(from: [u8; 3], to: [u8; 3], amount: f32) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|index| {
        (f32::from(from[index]) + (f32::from(to[index]) - f32::from(from[index])) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}
