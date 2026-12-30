//! Flutter `ScrapeSelectPage` with shared FlutterDesign page header, candidate
//! selection tiles, section cards, empty states and expressive buttons.

use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, CornerRadii, Direction, Layout, MaterialIcon, TextFormat,
        View, Widget,
    },
    flutterdesign::settings::{
        AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition, AppPageHeader,
    },
    material::{AppExpressiveButton, Theme},
    render::CpuRenderer,
};

use crate::game_launcher_layout::{GameLauncherStateView, MaterialButton};
use crate::{
    cover_loader::{CoverLoader, CoverPreview},
    local_cover::covers_directory_for_app_data,
    metadata_scraper::{GameMetadataCandidate, download_cover_to_library, search_vndb},
    state::{AppState, app_data_dir},
};

const PAGE_KEY: &str = "scrape-select-page";
const HEADER_KEY: &str = "scrape-select.header";
const BACK_KEY: &str = "scrape-select.back";
const BACK_EMPTY_KEY: &str = "scrape-select.back-empty";
const CONFIRM_KEY: &str = "scrape-select.confirm";
const CANDIDATE_PREFIX: &str = "scrape-select-candidate-";
const LIST_KEY: &str = "scrape-select-candidate-list";
const PREVIEW_KEY: &str = "scrape-select-preview";

pub enum ScrapeSelectOutcome {
    Unchanged,
    Changed,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapePoll {
    None,
    Changed,
    Closed,
}

struct SearchResult {
    candidates: Vec<GameMetadataCandidate>,
}

struct ApplyResult {
    title: String,
    developer: Option<String>,
    cover_path: Option<String>,
}

pub struct ScrapeSelectUi {
    game_path: String,
    game_title: String,
    loading: bool,
    candidates: Vec<GameMetadataCandidate>,
    selected: Option<usize>,
    applying: bool,
    error: Option<String>,
    search_receiver: Receiver<SearchResult>,
    apply_sender: Sender<ApplyResult>,
    apply_receiver: Option<Receiver<ApplyResult>>,
    covers: CoverLoader,
    preview_switch: crate::game_launcher_layout::ContentSwitcher,
}

impl ScrapeSelectUi {
    pub fn open(state: &AppState, game_path: &str) -> Option<Self> {
        let game = state.games.iter().find(|game| game.path == game_path)?;
        let title = game.display_title().to_owned();
        let (search_sender, search_receiver) = mpsc::channel();
        let keyword = title.clone();
        let spawned = thread::Builder::new()
            .name("must-you-vndb-search".into())
            .spawn(move || {
                let candidates = search_vndb(&keyword).unwrap_or_default();
                let _ = search_sender.send(SearchResult { candidates });
            });
        let (apply_sender, apply_receiver) = mpsc::channel();
        Some(Self {
            game_path: game_path.to_owned(),
            game_title: title,
            loading: spawned.is_ok(),
            candidates: Vec::new(),
            selected: None,
            applying: false,
            error: spawned.err().map(|_| "无法启动 VNDB 搜索线程。".to_owned()),
            search_receiver,
            apply_sender,
            apply_receiver: None,
            covers: CoverLoader::new(),
            preview_switch: crate::game_launcher_layout::ContentSwitcher::section(),
        })
    }

    #[cfg(test)]
    fn with_candidates(
        game_path: &str,
        game_title: &str,
        candidates: Vec<GameMetadataCandidate>,
    ) -> Self {
        let (_search_sender, search_receiver) = mpsc::channel();
        let (apply_sender, _apply_receiver) = mpsc::channel();
        Self {
            game_path: game_path.to_owned(),
            game_title: game_title.to_owned(),
            loading: false,
            candidates,
            selected: None,
            applying: false,
            error: None,
            search_receiver,
            apply_sender,
            apply_receiver: None,
            covers: CoverLoader::new(),
            preview_switch: crate::game_launcher_layout::ContentSwitcher::section(),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.loading || self.applying || self.covers.is_busy() || self.preview_switch.is_animating()
    }

    pub fn advance(&mut self, elapsed: std::time::Duration, reduced: bool) -> bool {
        self.preview_switch.advance(elapsed, reduced)
    }

    pub fn poll(&mut self, state: &mut AppState) -> ScrapePoll {
        if self.loading {
            match self.search_receiver.try_recv() {
                Ok(result) => {
                    self.loading = false;
                    self.candidates = result.candidates;
                    self.selected = None;
                    for candidate in &self.candidates {
                        let url = candidate.display_image_url();
                        if !url.is_empty() {
                            self.covers.request(url);
                        }
                    }
                    return ScrapePoll::Changed;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = false;
                    return ScrapePoll::Changed;
                }
            }
        }
        if self.applying
            && let Some(receiver) = self.apply_receiver.as_ref()
        {
            match receiver.try_recv() {
                Ok(result) => {
                    self.applying = false;
                    let applied = state.apply_game_metadata(
                        &self.game_path,
                        &result.title,
                        result.developer.as_deref(),
                        result.cover_path.as_deref(),
                    );
                    self.error = (!applied).then(|| "应用元数据失败：游戏不在游戏库中。".into());
                    self.apply_receiver = None;
                    return if applied {
                        ScrapePoll::Closed
                    } else {
                        ScrapePoll::Changed
                    };
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.applying = false;
                    self.error = Some("元数据应用线程意外结束。".into());
                    self.apply_receiver = None;
                    return ScrapePoll::Changed;
                }
            }
        }
        if self.covers.poll() {
            ScrapePoll::Changed
        } else {
            ScrapePoll::None
        }
    }

    pub fn handle_command(&mut self, command: &Command) -> ScrapeSelectOutcome {
        if matches!(command, Command::Back)
            || matches!(
                command,
                Command::Click { key }
                    if key == "scrape-select.header.back"
                        || key == BACK_KEY
                        || key == BACK_EMPTY_KEY
            )
        {
            if !self.applying {
                return ScrapeSelectOutcome::Close;
            }
            return ScrapeSelectOutcome::Unchanged;
        }
        let Command::Click { key } = command else {
            return ScrapeSelectOutcome::Unchanged;
        };
        if let Some(index) = key
            .strip_prefix(CANDIDATE_PREFIX)
            .and_then(|value| value.parse::<usize>().ok())
        {
            if !self.applying && index < self.candidates.len() {
                self.selected = Some(index);
                return ScrapeSelectOutcome::Changed;
            }
            return ScrapeSelectOutcome::Unchanged;
        }
        if key == CONFIRM_KEY {
            self.start_apply();
            return ScrapeSelectOutcome::Changed;
        }
        ScrapeSelectOutcome::Unchanged
    }

    fn start_apply(&mut self) {
        if self.applying {
            return;
        }
        let Some(candidate) = self
            .selected
            .and_then(|index| self.candidates.get(index))
            .cloned()
        else {
            self.error = Some("请选择一项作品。".into());
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let covers_directory = covers_directory_for_app_data(&app_data_dir());
        let title = candidate.title.clone();
        let developer = candidate.developer.clone();
        let spawned = thread::Builder::new()
            .name("must-you-metadata-cover".into())
            .spawn(move || {
                let cover_path =
                    download_cover_to_library(&candidate, Path::new(&covers_directory));
                let _ = sender.send(ApplyResult {
                    title,
                    developer,
                    cover_path,
                });
            });
        if spawned.is_err() {
            self.error = Some("无法启动封面下载线程。".into());
            return;
        }
        self.apply_receiver = Some(receiver);
        self.applying = true;
        self.error = None;
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        scale_factor: f64,
    ) -> View {
        let _ = font;
        let width = width.max(1.0);
        let height = height.max(1.0);
        let header = AppPageHeader::new("选择匹配作品").view(
            HEADER_KEY,
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            0.0,
            true,
        );
        let body_width = (width - 32.0).clamp(1.0, 1120.0);
        let side = ((width - body_width) * 0.5).max(0.0);
        let body_height = (height - 64.0 - 56.0).max(160.0);
        let body = if self.loading {
            View::group(
                "scrape-select-loading",
                [text(
                    "scrape-select-loading-text",
                    "正在搜索 VNDB 推荐…",
                    14.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                )],
            )
            .with_layout(Layout {
                width: Some(body_width),
                height: Some(body_height),
                padding: 24.0,
                ..Layout::default()
            })
        } else if self.candidates.is_empty() {
            GameLauncherStateView::new(
                "scrape-select-empty",
                MaterialIcon::SearchOffOutlined,
                "未找到匹配作品",
                &format!(
                    "没有找到与“{}”匹配的元数据，可返回后保留当前信息。",
                    self.game_title
                ),
            )
            .action(
                MaterialButton::new(BACK_EMPTY_KEY, "返回", ButtonStyle::Filled)
                    .icon(MaterialIcon::ArrowBack)
                    .view(),
            )
            .view(body_width, body_height, theme, font)
        } else if body_width >= 840.0 {
            self.expanded_layout(body_width, body_height, scale_factor, theme, font)
        } else {
            self.compact_layout(body_width, body_height, scale_factor)
        };
        let body_row = View::group(
            "scrape-select-body-row",
            [
                spacer("scrape-select.side-start", side),
                body,
                spacer("scrape-select.side-end", side),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            grow: 1.0,
            ..Layout::default()
        });
        let mut action_children = vec![
            AppExpressiveButton::new("返回", ButtonStyle::Text).view(BACK_KEY),
            View::group("scrape-select.actions-spacer", []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            AppExpressiveButton::new(
                if self.applying {
                    "正在应用"
                } else {
                    "确认"
                },
                ButtonStyle::Filled,
            )
            .icon(MaterialIcon::Check)
            .disabled(self.selected.is_none() || self.applying)
            .view(CONFIRM_KEY),
        ];
        if let Some(error) = &self.error {
            action_children.insert(
                0,
                text("scrape-select-error", error, 12.0, ColorRole::Error, false),
            );
        }
        let actions = View::group("scrape-select.actions", action_children).with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(56.0),
            padding: 8.0,
            gap: 8.0,
            ..Layout::default()
        });
        let divider = View::new(
            "scrape-select.divider",
            Widget::Surface {
                color: ColorRole::OutlineVariant,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(1.0),
            ..Layout::default()
        });
        let mut bottom_divider = divider.clone();
        bottom_divider.key = "scrape-select.divider-bottom".into();
        View::new(
            PAGE_KEY,
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            direction: Direction::Column,
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([header, divider, body_row, bottom_divider, actions])
    }

    fn compact_layout(&self, width: f32, height: f32, scale_factor: f64) -> View {
        let tiles: Vec<View> = self
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| self.candidate_tile(index, candidate, width, scale_factor))
            .collect();
        scroll_list(LIST_KEY, width, height, tiles)
    }

    fn expanded_layout(
        &mut self,
        width: f32,
        height: f32,
        scale_factor: f64,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let left_width = 420.0;
        let tiles: Vec<View> = self
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                self.candidate_tile(index, candidate, left_width, scale_factor)
            })
            .collect();
        let list = scroll_list("scrape-select-expanded-list", left_width, height, tiles);
        let preview_width = (width - left_width - 24.0).max(240.0);
        let preview = self.preview(preview_width, height, scale_factor, theme, font);
        let id = self.selected.and_then(|index| self.candidates.get(index))
            .map_or("scrape-preview-empty", |item| item.source_id.as_deref().unwrap_or(&item.title));
        let preview = self.preview_switch.view(
            "scrape-preview-switch", id, preview, rustui::core::Size::new(preview_width, height),
            theme.config.reduce_motion,
        );
        View::group("scrape-select-expanded-layout", [list, preview]).with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(height),
            gap: 24.0,
            ..Layout::default()
        })
    }

    fn candidate_tile(
        &self,
        index: usize,
        candidate: &GameMetadataCandidate,
        width: f32,
        scale_factor: f64,
    ) -> View {
        let selected = self.selected == Some(index);
        let image_url = candidate.display_image_url();
        let preview = self.covers.preview(image_url, 56.0, 56.0, scale_factor);
        let placeholder_icon = if image_url.is_empty() {
            MaterialIcon::ImageNotSupportedOutlined
        } else {
            MaterialIcon::BrokenImageOutlined
        };
        let leading = cover_preview_view(
            &format!("{CANDIDATE_PREFIX}{index}.cover"),
            preview,
            56.0,
            56.0,
            placeholder_icon,
        );
        let trailing = View::new(
            format!("{CANDIDATE_PREFIX}{index}.check"),
            Widget::Icon {
                icon: if selected {
                    MaterialIcon::CheckCircle
                } else {
                    MaterialIcon::CircleOutlined
                },
                size: 22.0,
                color: if selected {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurfaceVariant
                },
            },
        )
        .with_semantics_excluded();
        let mut motion = AppMasterDetailSelectionTransition::new(false, false);
        if selected {
            motion.select(true, false);
        }
        let mut tile = AppMasterDetailSelectionTile::new(candidate.title.clone())
            .subtitle(
                candidate
                    .source_label
                    .clone()
                    .unwrap_or_else(|| "VNDB".into()),
            )
            .leading(leading)
            .trailing(trailing)
            .min_tile_height(72.0);
        let mut view = tile.view(&format!("{CANDIDATE_PREFIX}{index}"), &motion, true);
        view.layout.width = Some(width);
        if self.applying {
            view = view.disabled(true);
        }
        view
    }

    fn preview(
        &self,
        width: f32,
        height: f32,
        scale_factor: f64,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(candidate) = self.selected.and_then(|index| self.candidates.get(index)) else {
            return GameLauncherStateView::new(
                PREVIEW_KEY,
                MaterialIcon::TouchAppOutlined,
                "选择一个结果",
                "左侧选择后可在这里核对标题、来源和封面，再应用到游戏库。",
            )
            .view(width, height, theme, font);
        };
        let image_url = if candidate.cover_image_url.is_empty() {
            candidate.display_image_url()
        } else {
            &candidate.cover_image_url
        };
        let inner_width = (width - 32.0).max(1.0);
        let cover_width = (inner_width * 0.42).clamp(180.0, 320.0);
        let cover_height = cover_width * 4.0 / 3.0;
        let preview = self
            .covers
            .preview(image_url, cover_width, cover_height, scale_factor);
        let placeholder_icon = if image_url.is_empty() {
            MaterialIcon::ImageNotSupportedOutlined
        } else {
            MaterialIcon::BrokenImageOutlined
        };
        let cover = cover_preview_view(
            &format!("{PREVIEW_KEY}.cover"),
            preview,
            cover_width,
            cover_height,
            placeholder_icon,
        );
        let mut details = vec![
            View::new(
                format!("{PREVIEW_KEY}.title"),
                Widget::Text {
                    text: candidate.title.clone(),
                    size: 20.0,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: 600.0,
                line_height: Some(28.0 / 20.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
        ];
        if let Some(developer) = candidate.developer.as_deref() {
            details.push(
                View::new(
                    format!("{PREVIEW_KEY}.developer"),
                    Widget::Text {
                        text: developer.into(),
                        size: 14.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    weight: 500.0,
                    line_height: Some(20.0 / 14.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    padding: 0.0,
                    ..Layout::default()
                }),
            );
        }
        let source_value = match (
            candidate.source_label.as_deref(),
            candidate.source_id.as_deref(),
        ) {
            (Some(label), Some(id)) => format!("{label} · {id}"),
            (Some(label), None) => label.to_owned(),
            (None, Some(id)) => format!("VNDB · {id}"),
            (None, None) => "未标注".to_owned(),
        };
        let cover_note = if image_url.is_empty() {
            "无可用封面"
        } else {
            "确认后下载并保存到本地"
        };
        let info_row = |key: &str, icon: MaterialIcon, title: &str, subtitle: &str| {
            View::group(
                key.to_owned(),
                [
                    View::new(
                        format!("{key}.icon"),
                        Widget::Icon {
                            icon,
                            size: 24.0,
                            color: ColorRole::OnSurfaceVariant,
                        },
                    ),
                    View::group(
                        format!("{key}.labels"),
                        [
                            text(
                                &format!("{key}.title"),
                                title,
                                14.0,
                                ColorRole::OnSurface,
                                false,
                            ),
                            text(
                                &format!("{key}.subtitle"),
                                subtitle,
                                12.0,
                                ColorRole::OnSurfaceVariant,
                                false,
                            ),
                        ],
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        gap: 2.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 16.0,
                height: Some(56.0),
                ..Layout::default()
            })
        };
        let list = View::new(
            format!("{PREVIEW_KEY}.info"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 20.0,
            },
        )
        .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
        .with_layout(Layout {
            width: Some((width - 32.0 - cover_width - 24.0).max(1.0)),
            ..Layout::default()
        })
        .with_children([
            info_row(
                &format!("{PREVIEW_KEY}.source"),
                MaterialIcon::SourceOutlined,
                "数据来源",
                &source_value,
            ),
            info_row(
                &format!("{PREVIEW_KEY}.image"),
                MaterialIcon::ImageOutlined,
                "封面",
                cover_note,
            ),
        ]);
        let _ = height;
        View::group(
            PREVIEW_KEY,
            [
                cover,
                View::group(format!("{PREVIEW_KEY}.details"), details).with_layout(Layout {
                    grow: 1.0,
                    gap: 12.0,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            gap: 24.0,
            direction: Direction::Row,
            ..Layout::default()
        })
    }
}

fn cover_preview_view(
    key: &str,
    preview: Option<CoverPreview>,
    width: f32,
    height: f32,
    placeholder_icon: MaterialIcon,
) -> View {
    if let Some(preview) = preview {
        let radius = 8.0_f32.min(width.min(height) * 0.15);
        return View::new(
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
        .with_clip_radii(CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        });
    }
    View::new(
        format!("{key}.placeholder"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 8.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
    .with_children([View::new(
        format!("{key}.placeholder-icon"),
        Widget::Icon {
            icon: placeholder_icon,
            size: 28.0_f32.min(width * 0.5),
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_semantics_excluded()])
}

fn scroll_list(key: &str, width: f32, height: f32, children: Vec<View>) -> View {
    View::new(key, Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children(children)
}

fn spacer(key: &str, width: f32) -> View {
    View::group(key, []).with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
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
    use crate::{
        package_editor::GameEngineType,
        resource_settings::ResourceSettingsController,
        state::{AppSettings, GameEntry},
    };

    fn fixture() -> (AppState, std::path::PathBuf) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("must-you-scrape-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let state = AppState {
            section: crate::state::Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: vec![GameEntry {
                title: "Old Title".into(),
                path: "D:\\Games\\Example.exe".into(),
                engine: Some(GameEngineType::Windows.id().into()),
                cover_path: None,
                play_duration_seconds: None,
                last_played: None,
                launch_target: Some("Example.exe".into()),
                launch_target_is_file: false,
                developer: None,
                platform_launch_target: None,
            }],
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings::default(),
            resource_settings: ResourceSettingsController::new(root.join("resource")),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        };
        (state, root)
    }

    fn has_key(root: &View, key: &str) -> bool {
        root.key == key || root.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn candidate_selection_and_confirmation_apply_title_developer_without_fake_cover() {
        let (mut state, root) = fixture();
        let candidate = GameMetadataCandidate {
            source_id: Some("v1".into()),
            source_label: Some("VNDB".into()),
            title: "New Title".into(),
            cover_image_url: String::new(),
            thumbnail_url: None,
            developer: Some("Studio".into()),
        };
        let mut ui =
            ScrapeSelectUi::with_candidates("D:\\Games\\Example.exe", "Old Title", vec![candidate]);
        let theme = Theme::new(Default::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(1280.0, 820.0, &theme, &mut font, 1.0);
        for key in [
            HEADER_KEY,
            "scrape-select-candidate-list",
            "scrape-select-preview",
            CANDIDATE_PREFIX,
            CONFIRM_KEY,
        ] {
            let found = if key.starts_with(CANDIDATE_PREFIX) {
                has_key(&view, &format!("{CANDIDATE_PREFIX}0"))
            } else {
                has_key(&view, key)
            };
            assert!(found, "missing {key}");
        }
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: format!("{CANDIDATE_PREFIX}0"),
            }),
            ScrapeSelectOutcome::Changed
        ));
        assert_eq!(ui.selected, Some(0));
        let view = ui.view(1280.0, 820.0, &theme, &mut font, 1.0);
        assert!(has_key(&view, "scrape-select-preview.title"));
        let _ = ui.handle_command(&Command::Click {
            key: CONFIRM_KEY.into(),
        });
        assert!(ui.applying);
        let mut closed = false;
        for _ in 0..200 {
            if matches!(ui.poll(&mut state), ScrapePoll::Closed) {
                closed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(closed, "apply completes");
        assert_eq!(state.games[0].title, "New Title");
        assert_eq!(state.games[0].developer.as_deref(), Some("Studio"));
        assert_eq!(state.games[0].cover_path, None);
        assert!(state.status.contains("封面获取失败"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_results_and_back_close_follow_source_state() {
        let (mut state, root) = fixture();
        let mut ui =
            ScrapeSelectUi::with_candidates("D:\\Games\\Example.exe", "Old Title", Vec::new());
        let theme = Theme::new(Default::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(1280.0, 820.0, &theme, &mut font, 1.0);
        assert!(has_key(&view, "scrape-select-empty"));
        assert!(has_key(&view, BACK_EMPTY_KEY));
        let _ = ui.handle_command(&Command::Click {
            key: BACK_EMPTY_KEY.into(),
        });
        assert!(matches!(ui.poll(&mut state), ScrapePoll::None));
        std::fs::remove_dir_all(root).unwrap();
    }
}
