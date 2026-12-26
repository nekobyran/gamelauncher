//! Flutter `OfficialGamesPage` composition from shared FlutterDesign controls.
//!
//! The master/detail route uses the shared adaptive controller, pane headers,
//! selection tiles, page headers, expressive buttons and empty states. GitHub
//! searches, details, ZIP imports and task controls run off the UI thread and
//! are collected through frame polling.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use rustui::{
    core::{
        ColorRole, Command, Direction, Layout, MaterialIcon, Size, Snapshot, TextFormat, View,
        Widget, model::TextOverflow,
    },
    flutterdesign::{
        controls::{
            AppAnchoredDropdown, AppDropdownItem, DropdownOutput, DropdownUiContent,
            DropdownUiOptions,
        },
        layouts::{
            AppAdaptiveMasterDetailController, AppAdaptiveMasterDetailLayout,
            AppMasterDetailSurfaces, AppMasterDetailViewport, GridPadding,
        },
        settings::{
            AppMasterDetailPaneHeader, AppMasterDetailSelectionTile,
            AppMasterDetailSelectionTransition, AppPageHeader,
        },
    },
    material::Theme,
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};

use crate::game_launcher_layout::{
    GameLauncherStateView, MaterialButton, MaterialIconButton, circular_progress,
};
use crate::{
    game_scanner::ScannedStartFile,
    official_game_catalog::{
        OfficialGameAsset, OfficialGameCatalogError, OfficialGameCatalogService,
        OfficialGameCategory, OfficialGameDetail, OfficialGameEntry, OfficialHostRequirement,
    },
    official_game_download::{
        LAUNCH_VERIFICATION_STATE, OfficialGameDownloadError, OfficialGameDownloadService,
        OfficialGameDownloadStatus, OfficialGameDownloadTask, OfficialGameImportResult,
    },
    state::AppState,
};

const PAGE_KEY: &str = "official-games.page";
const PAGE_HEADER_KEY: &str = "official-games.header";
const DETAIL_HEADER_KEY: &str = "official-games-detail.header";
const DETAIL_BACK_KEY: &str = "official-games-detail.header.back";
const MASTER_DETAIL_KEY: &str = "official-games.master-detail";
const SEARCH_FIELD: &str = "official-games-search-field";
const CLEAR_SEARCH: &str = "official-games-clear-search";
const REFRESH: &str = "official-games-refresh";
const DETAIL_RETRY: &str = "official-games-detail-retry";
const SOURCE_PREFIX: &str = "official-games-source-";
const DOWNLOAD_PREFIX: &str = "official-games-download-";
const DOWNLOAD_ONLY_PREFIX: &str = "official-games-download-only-";
const PAUSE_PREFIX: &str = "official-games-pause-";
const RESUME_PREFIX: &str = "official-games-resume-";
const CANCEL_PREFIX: &str = "official-games-cancel-";
const RESTART_PREFIX: &str = "official-games-restart-";
const IMPORT_PREFIX: &str = "official-games-import-";
const LAUNCH_PREFIX: &str = "official-games-launch-";
const COMPACT_BREAKPOINT: f32 = 840.0;
const PAGE_HEADER_HEIGHT: f32 = 70.0;

pub enum OfficialGamesOutcome {
    Close,
    Changed,
    Unchanged,
    Launch { path: String },
}

enum Reply {
    Search {
        generation: u64,
        result: Result<Vec<OfficialGameEntry>, OfficialGameCatalogError>,
    },
    Detail {
        generation: u64,
        source_id: String,
        result: Result<OfficialGameDetail, OfficialGameCatalogError>,
    },
    Import {
        task_id: String,
        result: Result<OfficialGameImportResult, OfficialGameDownloadError>,
    },
}

pub struct OfficialGamesUi {
    catalog: Arc<OfficialGameCatalogService>,
    downloads: Arc<OfficialGameDownloadService>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    entries: Vec<OfficialGameEntry>,
    loading: bool,
    search_error: Option<String>,
    query: String,
    search_generation: u64,
    detail_generation: u64,
    selected_source_id: Option<String>,
    detail: Option<OfficialGameDetail>,
    detail_loading: bool,
    detail_error: Option<String>,
    debounce: Option<Duration>,
    pending: usize,
    busy: HashSet<String>,
    messages: HashMap<String, String>,
    start_candidates: HashMap<String, Vec<ScannedStartFile>>,
    dropdowns: HashMap<String, StartDropdownState>,
    viewport: Rect,
    controller: AppAdaptiveMasterDetailController,
    selections: HashMap<String, AppMasterDetailSelectionTransition>,
}

struct StartDropdownState {
    base: String,
    menu: AppAnchoredDropdown<String>,
    item_ids: Vec<String>,
    trigger: Rect,
}

impl OfficialGamesUi {
    pub fn new(reduce_motion: bool) -> Self {
        Self::with_services(
            Arc::new(OfficialGameCatalogService::new()),
            Arc::new(OfficialGameDownloadService::new()),
            reduce_motion,
        )
    }

    pub fn with_services(
        catalog: Arc<OfficialGameCatalogService>,
        downloads: Arc<OfficialGameDownloadService>,
        reduce_motion: bool,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let layout = AppAdaptiveMasterDetailLayout {
            gap: 12.0,
            detail_radius: Some(28.0),
            rounded_detail: true,
            outer_padding: GridPadding::new(12.0, 12.0, 12.0, 12.0),
            ..AppAdaptiveMasterDetailLayout::default()
        };
        let viewport = AppMasterDetailViewport {
            window_width: 1280.0,
            size: Size::new(1280.0, 750.0),
            desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
            rtl: false,
            device_pixel_ratio: 1.0,
            global_left: 0.0,
        };
        let controller =
            AppAdaptiveMasterDetailController::new(layout, viewport, "", reduce_motion);
        let mut ui = Self {
            catalog,
            downloads,
            sender,
            receiver,
            entries: Vec::new(),
            loading: true,
            search_error: None,
            query: String::new(),
            search_generation: 0,
            detail_generation: 0,
            selected_source_id: None,
            detail: None,
            detail_loading: false,
            detail_error: None,
            debounce: None,
            pending: 0,
            busy: HashSet::new(),
            messages: HashMap::new(),
            start_candidates: HashMap::new(),
            dropdowns: HashMap::new(),
            viewport: Rect::new(0.0, 0.0, 1280.0, 820.0),
            controller,
            selections: HashMap::new(),
        };
        if let Err(error) = ui.downloads.restore() {
            ui.messages
                .insert("restore".into(), format!("恢复下载任务失败：{error}"));
        }
        ui.begin_search(false);
        ui
    }

    pub fn is_busy(&self) -> bool {
        self.pending > 0
            || self.loading
            || self.detail_loading
            || self.debounce.is_some()
            || self.controller.is_animating()
            || self.selections.values().any(|motion| motion.is_animating())
            || self
                .dropdowns
                .values()
                .any(|state| state.menu.is_animating())
            || self
                .downloads
                .tasks()
                .iter()
                .any(|task| task.status.is_active())
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let mut active = self.controller.advance(elapsed);
        for motion in self.selections.values_mut() {
            motion.advance(elapsed, reduce_motion);
            active |= motion.is_animating();
        }
        for state in self.dropdowns.values_mut() {
            state.menu.advance(elapsed.as_secs_f64(), reduce_motion);
            active |= state.menu.is_animating();
        }
        if let Some(mut remaining) = self.debounce {
            if elapsed >= remaining {
                self.debounce = None;
                self.begin_search(false);
                active = true;
            } else {
                remaining = remaining.saturating_sub(elapsed);
                self.debounce = Some(remaining);
                active = true;
            }
        }
        active
    }

    pub fn poll(&mut self, state: &mut AppState) -> bool {
        let mut changed = self.downloads.poll();
        loop {
            let reply = match self.receiver.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending = self.pending.saturating_sub(1);
            changed = true;
            match reply {
                Reply::Search { generation, result } => {
                    if generation != self.search_generation {
                        continue;
                    }
                    self.loading = false;
                    match result {
                        Ok(entries) => {
                            self.entries = entries;
                            self.search_error = None;
                        }
                        Err(error) => {
                            self.entries.clear();
                            self.search_error =
                                Some(format!("搜索官方来源失败：{}", catalog_error(&error)));
                        }
                    }
                }
                Reply::Detail {
                    generation,
                    source_id,
                    result,
                } => {
                    if generation != self.detail_generation
                        || self.selected_source_id.as_deref() != Some(source_id.as_str())
                    {
                        continue;
                    }
                    self.detail_loading = false;
                    match result {
                        Ok(detail) => {
                            self.detail = Some(detail);
                            self.detail_error = None;
                        }
                        Err(error) => {
                            self.detail = None;
                            self.detail_error =
                                Some(format!("读取官方版本信息失败：{}", catalog_error(&error)));
                        }
                    }
                }
                Reply::Import { task_id, result } => {
                    self.busy.remove(&task_id);
                    match result {
                        Ok(result) => {
                            state.upsert_official_game(&result.game);
                            self.start_candidates.insert(
                                task_id.clone(),
                                self.downloads.start_file_candidates(&task_id),
                            );
                            self.messages.insert(
                                task_id,
                                format!(
                                    "已导入游戏库：{} · 引擎 {} · 启动入口 {} · 启动验证状态：{}",
                                    result.game.title,
                                    result.game.engine_label,
                                    result.launch_target.as_deref().unwrap_or("未确定"),
                                    LAUNCH_VERIFICATION_STATE
                                ),
                            );
                        }
                        Err(error) => {
                            self.messages.insert(task_id, error.to_string());
                        }
                    }
                }
            }
        }
        for task in self.downloads.tasks() {
            if task.imported() && !self.start_candidates.contains_key(&task.id) {
                self.start_candidates.insert(
                    task.id.clone(),
                    self.downloads.start_file_candidates(&task.id),
                );
            }
        }
        changed
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> OfficialGamesOutcome {
        if self.dispatch_dropdown_command(command, state, reduce_motion) {
            return OfficialGamesOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == DETAIL_BACK_KEY)
        {
            if self.controller.route().is_some() {
                self.controller.back();
                return OfficialGamesOutcome::Changed;
            }
            return OfficialGamesOutcome::Close;
        }
        match command {
            Command::ChangeText { key, value } if key == SEARCH_FIELD => {
                self.query = value.clone();
                self.debounce = Some(Duration::from_millis(300));
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key == CLEAR_SEARCH => {
                self.query.clear();
                self.debounce = None;
                self.begin_search(false);
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key == REFRESH => {
                if !self.loading {
                    self.begin_search(true);
                }
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key == DETAIL_RETRY => {
                if let Some(source_id) = self.selected_source_id.clone() {
                    self.begin_detail(source_id, false);
                    return OfficialGamesOutcome::Changed;
                }
                OfficialGamesOutcome::Unchanged
            }
            Command::Click { key } if key.starts_with(SOURCE_PREFIX) => {
                let source_id = key.trim_start_matches(SOURCE_PREFIX);
                if self
                    .entries
                    .iter()
                    .any(|entry| entry.source.id == source_id)
                {
                    self.select_source(source_id.to_owned());
                    return OfficialGamesOutcome::Changed;
                }
                OfficialGamesOutcome::Unchanged
            }
            Command::Click { key } if key.starts_with(IMPORT_PREFIX) => {
                let task_id = key.trim_start_matches(IMPORT_PREFIX);
                if self.busy.insert(task_id.to_owned()) {
                    self.begin_import(task_id.to_owned());
                }
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key.starts_with(PAUSE_PREFIX) => {
                self.task_action(key.trim_start_matches(PAUSE_PREFIX), TaskAction::Pause);
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key.starts_with(RESUME_PREFIX) => {
                self.task_action(key.trim_start_matches(RESUME_PREFIX), TaskAction::Resume);
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key.starts_with(CANCEL_PREFIX) => {
                self.task_action(key.trim_start_matches(CANCEL_PREFIX), TaskAction::Cancel);
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key.starts_with(RESTART_PREFIX) => {
                self.task_action(key.trim_start_matches(RESTART_PREFIX), TaskAction::Restart);
                OfficialGamesOutcome::Changed
            }
            Command::Click { key } if key.starts_with(LAUNCH_PREFIX) => {
                self.launch_task(key.trim_start_matches(LAUNCH_PREFIX))
            }
            Command::Click { key }
                if key.starts_with(DOWNLOAD_PREFIX) || key.starts_with(DOWNLOAD_ONLY_PREFIX) =>
            {
                let installable = key.starts_with(DOWNLOAD_PREFIX);
                let asset_name = if installable {
                    key.trim_start_matches(DOWNLOAD_PREFIX)
                } else {
                    key.trim_start_matches(DOWNLOAD_ONLY_PREFIX)
                };
                self.enqueue_asset(asset_name, installable);
                OfficialGamesOutcome::Changed
            }
            _ => OfficialGamesOutcome::Unchanged,
        }
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        self.viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let wide = width >= COMPACT_BREAKPOINT;
        // Flutter's page uses an 840 logical-pixel breakpoint, while the shared
        // controller's desktop mode owns the 720 threshold. Keep its public
        // width classification aligned with the source page without changing
        // the actual pane size.
        let effective_window_width = if wide {
            f64::from(width)
        } else {
            f64::from(width).min(719.0)
        };
        let mut route_visible = !wide && self.controller.route().is_some();
        let mut content_height = if route_visible {
            height
        } else {
            (height - PAGE_HEADER_HEIGHT).max(1.0)
        };
        let viewport = |content_height| AppMasterDetailViewport {
            window_width: effective_window_width,
            size: Size::new(width, content_height),
            desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
            rtl: false,
            device_pixel_ratio: 1.0,
            global_left: 0.0,
        };
        self.controller.update_viewport(viewport(content_height));
        let route_after_update = !wide && self.controller.route().is_some();
        if route_after_update != route_visible {
            route_visible = route_after_update;
            content_height = if route_visible {
                height
            } else {
                (height - PAGE_HEADER_HEIGHT).max(1.0)
            };
            self.controller.update_viewport(viewport(content_height));
        }
        let geometry = self.controller.geometry();
        let master_width = geometry.master.width.max(1.0) as f32;
        let detail_width = if !wide && route_visible {
            width
        } else {
            geometry.detail.width.max(1.0) as f32
        };
        let master = self.master_view(master_width, content_height, theme, font, reduce_motion);
        let detail = self.detail_view(
            detail_width,
            content_height,
            theme,
            font,
            reduce_motion,
            route_visible,
        );
        let controller_view = self.controller.view(
            MASTER_DETAIL_KEY,
            master,
            detail,
            AppMasterDetailSurfaces::default(),
        );
        let mut children = Vec::new();
        if !route_visible {
            let header = AppPageHeader::new("官方游戏").view(PAGE_HEADER_KEY, crate::game_launcher_layout::DESKTOP_LAYOUT, 0.0, false);
            children.push(header);
        }
        children.push(controller_view);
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
            gap: 0.0,
            ..Layout::default()
        })
        .with_children(children)
    }

    pub fn mount_overlay(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut overlays = Vec::new();
        for state in self.dropdowns.values_mut() {
            if !state.menu.overlay_visible() {
                continue;
            }
            let mut options = DropdownUiOptions::new(&state.base, state.trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &state.item_ids;
            options.text_format = Some(dropdown_text_format());
            let mut measure = |label: &str, mut style: TextStyle| {
                style.size = theme.text_dp(style.size);
                let metrics = font.measure_styled_text(label, style);
                DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
            };
            if let Some(overlay) =
                state
                    .menu
                    .overlay_view_styled(options, &DropdownUiContent::default(), &mut measure)
            {
                overlays.push(overlay);
            }
        }
        if overlays.is_empty() {
            return host;
        }
        let mut children = vec![host];
        children.extend(overlays);
        View::group("official-games.overlay-root", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        let mut changed = false;
        for state in self.dropdowns.values_mut() {
            let trigger_key = format!("{}/trigger", state.base);
            let Some(node) = snapshot.nodes.iter().find(|node| node.key == trigger_key) else {
                continue;
            };
            let bounds = node.bounds;
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                continue;
            }
            let next = Rect::new(
                f64::from(bounds.x),
                f64::from(bounds.y),
                f64::from(bounds.x + bounds.width),
                f64::from(bounds.y + bounds.height),
            );
            if (state.trigger.x0 - next.x0).abs() > 0.25
                || (state.trigger.y0 - next.y0).abs() > 0.25
                || (state.trigger.width() - next.width()).abs() > 0.25
                || (state.trigger.height() - next.height()).abs() > 0.25
            {
                state.trigger = next;
                changed = true;
            }
        }
        changed
    }

    fn master_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let tasks = self.downloads.tasks();
        let active_count = tasks.iter().filter(|task| task.status.is_active()).count();
        let subtitle = if active_count == 0 {
            format!("共 {} 个来源", self.entries.len())
        } else {
            format!(
                "共 {} 个来源 · {active_count} 个任务进行中",
                self.entries.len()
            )
        };
        let header = AppMasterDetailPaneHeader {
            title: "官方来源".into(),
            subtitle: Some(subtitle),
            leading: None,
            actions: vec![],
        };
        let header = crate::game_launcher_layout::pane_header_view(
            &header,
            "official-games.master.header",
            0.0,
        );
        let mut search_children = vec![View::new(
            SEARCH_FIELD,
            Widget::Input {
                label: String::new(),
                value: self.query.clone(),
                hint: "搜索官方游戏、仓库或分类".into(),
                multiline: false,
            },
        )
        .with_input_prefix_icon(MaterialIcon::Search)
        .with_layout(Layout {
            height: Some(48.0),
            grow: 1.0,
            ..Layout::default()
        })];
        if !self.query.is_empty() {
            search_children.push(
                MaterialIconButton::new(CLEAR_SEARCH, "清空搜索", MaterialIcon::Close).view(),
            );
        }
        let search = View::group("official-games.search-row", search_children).with_layout(Layout {
            width: Some((width - 24.0).max(1.0)),
            height: Some(48.0),
            direction: Direction::Row,
            ..Layout::default()
        });
        let hint_text = if self.query.is_empty() {
            "仅展示官方 GitHub Release 中真实存在的构件。".to_owned()
        } else {
            format!("搜索“{}”的结果", self.query)
        };
        let hint = View::new(
            "official-games.master.hint",
            Widget::Text {
                text: hint_text,
                size: 12.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            line_height: Some(16.0 / 12.0),
            overflow: TextOverflow::Ellipsis,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        });
        let controls = vec![
            hint,
            MaterialIconButton::new(REFRESH, "重新获取官方版本信息", MaterialIcon::Refresh)
                .disabled(self.loading)
                .view(),
        ];
        let controls =
            View::group("official-games.master.controls", controls).with_layout(Layout {
                width: Some((width - 24.0).max(1.0)),
                direction: Direction::Row,
                height: Some(48.0),
                gap: 0.0,
                ..Layout::default()
            });
        let mut body_children = vec![
            header,
            View::group(
                "official-games.search-wrap",
                [
                    spacer("official-games.search-padding-top", 0.0, 8.0),
                    View::group(
                        "official-games.search-padding",
                        [
                            spacer("official-games.search-padding-start", 12.0, 0.0),
                            search,
                            spacer("official-games.search-padding-end", 12.0, 0.0),
                        ],
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        direction: Direction::Row,
                        ..Layout::default()
                    }),
                    spacer("official-games.search-padding-bottom", 0.0, 8.0),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                ..Layout::default()
            }),
            controls,
        ];
        if let Some(error) = self.search_error.as_ref() {
            let _ = font;
            body_children.push(
                text_view(
                    "official-games.search-error",
                    error,
                    13.0,
                    ColorRole::Error,
                    false,
                    true,
                )
                .with_layout(Layout {
                    padding: 12.0,
                    width: Some(width),
                    ..Layout::default()
                }),
            );
        }
        let list: View = if self.loading {
            View::group(
                "official-games.loading",
                [
                    flex_spacer("official-games.loading.top"),
                    View::group(
                        "official-games.loading.center",
                        [
                            flex_spacer("official-games.loading.leading"),
                            circular_progress("official-games.loading.indicator", 40.0),
                            flex_spacer("official-games.loading.trailing"),
                        ],
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        direction: Direction::Row,
                        ..Layout::default()
                    }),
                    flex_spacer("official-games.loading.bottom"),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
        } else if self.entries.is_empty() {
            GameLauncherStateView::new(
                "official-games-empty",
                MaterialIcon::SearchOff,
                "没有匹配的官方来源",
                "请调整搜索关键字，或清空搜索查看全部官方来源。",
            )
            .view(width, (height - 160.0).max(200.0), theme, font)
        } else {
            let mut tiles = Vec::with_capacity(self.entries.len());
            let entries = self.entries.clone();
            for entry in entries {
                let selected = self.selected_source_id.as_deref() == Some(entry.source.id.as_str());
                let motion = self
                    .selections
                    .entry(entry.source.id.clone())
                    .or_insert_with(|| {
                        AppMasterDetailSelectionTransition::new(selected, reduce_motion)
                    });
                motion.select(selected, reduce_motion);
                let release = entry.release.as_ref();
                let subtitle = if let Some(error) = entry.release_error.as_deref() {
                    format!("官方版本获取失败：{error}")
                } else if let Some(release) = release {
                    format!(
                        "{} · {} · {} 个可用构件",
                        entry.source.slug(),
                        release.tag,
                        release.usable_assets().count()
                    )
                } else {
                    format!("{} · 上游尚未发布正式 Release", entry.source.slug())
                };
                let icon = View::new(
                    format!("{SOURCE_PREFIX}{}.icon", entry.source.id),
                    Widget::Icon {
                        icon: category_icon(entry.source.category),
                        size: 24.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                );
                let trailing_icon = if entry.release_error.is_some() {
                    MaterialIcon::ErrorOutline
                } else if entry.release.is_none() {
                    MaterialIcon::HourglassEmpty
                } else {
                    MaterialIcon::ChevronRight
                };
                let trailing = View::new(
                    format!("{SOURCE_PREFIX}{}.trailing", entry.source.id),
                    Widget::Icon {
                        icon: trailing_icon,
                        size: 24.0,
                        color: if entry.release_error.is_some() {
                            ColorRole::Error
                        } else {
                            ColorRole::OnSurfaceVariant
                        },
                    },
                );
                let tile = AppMasterDetailSelectionTile::new(entry.source.title)
                    .subtitle(subtitle)
                    .leading(icon)
                    .trailing(trailing)
                    .view(&format!("{SOURCE_PREFIX}{}", entry.source.id), motion, true);
                tiles.push(tile);
            }
            let list = View::group("official-games.master.list", tiles).with_layout(Layout {
                width: Some(width),
                gap: 0.0,
                stretch_children: true,
                padding: 4.0,
                ..Layout::default()
            });
            View::new("official-games.master.scroll", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(width),
                    grow: 1.0,
                    ..Layout::default()
                })
                .with_children([list])
        };
        body_children.push(list);
        View::group("official-games.master", body_children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            stretch_children: true,
            ..Layout::default()
        })
    }

    fn detail_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
        route_mode: bool,
    ) -> View {
        let title = self
            .detail
            .as_ref()
            .map(|detail| detail.source.title.clone())
            .unwrap_or_else(|| "官方来源详情".into());
        let subtitle = self.detail.as_ref().map(|detail| detail.source.slug());
        let header = if route_mode {
            let mut header = AppPageHeader::new(title);
            header.subtitle = subtitle;
            header.automatically_imply_leading = true;
            header.view(DETAIL_HEADER_KEY, crate::game_launcher_layout::DESKTOP_LAYOUT, 0.0, true)
        } else {
            let header = AppMasterDetailPaneHeader {
                title,
                subtitle,
                leading: None,
                actions: vec![],
            };
            crate::game_launcher_layout::pane_header_view(
                &header,
                "official-games.detail.header",
                0.0,
            )
        };
        let body = if self.detail_loading {
            View::group(
                "official-games.detail.loading",
                [
                    flex_spacer("official-games.detail.loading.top"),
                    View::group(
                        "official-games.detail.loading.center",
                        [
                            flex_spacer("official-games.detail.loading.leading"),
                            circular_progress("official-games.detail.loading.indicator", 40.0),
                            flex_spacer("official-games.detail.loading.trailing"),
                        ],
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        direction: Direction::Row,
                        ..Layout::default()
                    }),
                    flex_spacer("official-games.detail.loading.bottom"),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
        } else if let Some(error) = self.detail_error.as_ref() {
            GameLauncherStateView::new(
                "official-games.detail-error",
                MaterialIcon::CloudOff,
                "官方版本信息不可用",
                error.clone(),
            )
                .action(
                    MaterialButton::new(DETAIL_RETRY, "重试", rustui::core::ButtonStyle::Filled)
                        .icon(MaterialIcon::Refresh)
                        .disabled(self.selected_source_id.is_none())
                        .view(),
                )
                .view(width, (height - 80.0).max(200.0), theme, font)
        } else if let Some(detail) = self.detail.clone() {
            self.detail_content(&detail, width, theme, font, reduce_motion)
        } else {
            GameLauncherStateView::new(
                "official-games.detail-empty",
                MaterialIcon::TravelExplore,
                "选择一个官方来源",
                "左侧列出的是官方开源项目；选择后可查看真实版本、平台与架构构件并开始下载。",
            )
            .view(width, (height - 80.0).max(200.0), theme, font)
        };
        View::group("official-games.detail.surface", [header, body]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            grow: 1.0,
            stretch_children: true,
            ..Layout::default()
        })
    }

    fn detail_content(
        &mut self,
        detail: &OfficialGameDetail,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let mut sections = vec![source_summary(detail)];
        if !detail.source.host_requirements.is_empty() {
            sections.push(host_requirements(&detail.source.host_requirements));
        }
        sections.push(release_section(detail));
        sections.push(self.asset_section(detail));
        sections.push(self.task_section(detail, width, theme, font, reduce_motion));
        let content = View::group("official-games.detail.content", sections).with_layout(Layout {
            width: Some((width - 32.0).max(1.0)),
            gap: 16.0,
            stretch_children: true,
            ..Layout::default()
        });
        let _ = theme;
        View::new("official-games.detail", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([View::group(
                "official-games.detail.padding",
                [
                    spacer("official-games.detail.top", 0.0, 8.0),
                    content,
                    spacer("official-games.detail.bottom", 0.0, 32.0),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                padding: 16.0,
                gap: 0.0,
                ..Layout::default()
            })])
    }

    fn asset_section(&self, detail: &OfficialGameDetail) -> View {
        let release = detail.release.as_ref();
        let child = if release.is_none_or(|release| release.assets.is_empty()) {
            surface_view(
                "official-games.assets.empty-surface",
                text_view(
                    "official-games.assets.empty",
                    "当前没有官方发布的构件。",
                    14.0,
                    ColorRole::OnSurface,
                    false,
                    true,
                ),
                16.0,
            )
        } else {
            let release = release.expect("checked above");
            let cards = release
                .assets
                .iter()
                .enumerate()
                .map(|(index, asset)| {
                    View::group(
                        format!("official-games.assets.gap-{index}"),
                        [asset_card(
                            asset,
                            self.messages.get(&asset.name),
                            self.busy.contains(&asset.name),
                        )],
                    )
                })
                .collect::<Vec<_>>();
            View::group("official-games.assets", cards).with_layout(Layout {
                gap: 8.0,
                stretch_children: true,
                ..Layout::default()
            })
        };
        section_view(
            "official-games.assets.section",
            "可用构件",
            Some(
                "按官方发布内容展示平台、架构与打包格式；只有便携 ZIP 能自动导入，其他可用构件可以仅下载。",
            ),
            child,
        )
    }

    fn task_section(
        &mut self,
        detail: &OfficialGameDetail,
        detail_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let tasks: Vec<_> = self
            .downloads
            .tasks()
            .into_iter()
            .filter(|task| task.source_id == detail.source.id)
            .collect();
        if tasks.is_empty() {
            return section_view(
                "official-games.tasks.section",
                "下载任务",
                None,
                surface_view(
                    "official-games.tasks.empty-surface",
                    text_view(
                        "official-games.tasks.empty",
                        "该来源还没有下载任务。选择上方可用构件即可开始下载；只有便携 ZIP 会继续导入游戏库。",
                        14.0,
                        ColorRole::OnSurface,
                        false,
                        true,
                    ),
                    16.0,
                ),
            );
        }
        let mut cards = Vec::with_capacity(tasks.len());
        for (index, task) in tasks.iter().enumerate() {
            let candidates = self
                .start_candidates
                .get(&task.id)
                .cloned()
                .unwrap_or_default();
            let message = self
                .messages
                .get(&task.id)
                .cloned()
                .or_else(|| self.messages.get("restore").filter(|_| index == 0).cloned());
            let busy = self.busy.contains(&task.id);
            let trigger_width = (detail_width - 64.0).max(220.0);
            let dropdown = self.ensure_start_dropdown(
                task,
                &candidates,
                trigger_width,
                theme,
                font,
                reduce_motion,
            );
            cards.push(task_card(task, message.as_ref(), dropdown, busy));
        }
        section_view(
            "official-games.tasks.section",
            "下载任务",
            Some("下载、解压与导入是真实任务状态；导入不等于启动验证。"),
            View::group("official-games.tasks", cards).with_layout(Layout {
                gap: 8.0,
                stretch_children: true,
                ..Layout::default()
            }),
        )
    }

    fn ensure_start_dropdown(
        &mut self,
        task: &OfficialGameDownloadTask,
        candidates: &[ScannedStartFile],
        trigger_width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> Option<View> {
        if !task.imported() || candidates.is_empty() {
            return None;
        }
        let base = format!("official-games-start-file-{}", task.id);
        let items: Vec<AppDropdownItem<String>> = candidates
            .iter()
            .map(|candidate| {
                let label = format!(
                    "{} · {}",
                    candidate.relative_path,
                    candidate.engine_label.as_deref().unwrap_or(&candidate.kind)
                );
                AppDropdownItem::new(candidate.relative_path.clone(), label)
            })
            .collect();
        let item_ids: Vec<String> = candidates
            .iter()
            .map(|candidate| candidate.relative_path.clone())
            .collect();
        let viewport = self.viewport;
        let state = self
            .dropdowns
            .entry(task.id.clone())
            .or_insert_with(|| StartDropdownState {
                base: base.clone(),
                menu: AppAnchoredDropdown::new(items.clone()),
                item_ids: item_ids.clone(),
                trigger: Rect::new(0.0, 0.0, f64::from(trigger_width), 48.0),
            });
        state.base = base.clone();
        state.item_ids = item_ids;
        state.menu.items = items;
        state.menu.value = task.launch_target.clone();
        state.menu.label = Some("启动入口".into());
        state.menu.placeholder = "选择启动入口".into();
        state.menu.enabled = !self.busy.contains(&task.id);
        let local_trigger = Rect::new(0.0, 0.0, f64::from(trigger_width), 48.0);
        let mut options = DropdownUiOptions::new(&state.base, local_trigger, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        Some(
            state
                .menu
                .trigger_view_styled(options, &DropdownUiContent::default(), &mut measure),
        )
    }

    fn dispatch_dropdown_command(
        &mut self,
        command: &Command,
        state: &mut AppState,
        reduce_motion: bool,
    ) -> bool {
        let ids: Vec<String> = self.dropdowns.keys().cloned().collect();
        for id in ids {
            let viewport = self.viewport;
            let dispatch = {
                let Some(dropdown) = self.dropdowns.get_mut(&id) else {
                    continue;
                };
                let mut options =
                    DropdownUiOptions::new(&dropdown.base, dropdown.trigger, viewport);
                options.reduced_motion = reduce_motion;
                options.item_ids = &dropdown.item_ids;
                options.text_format = Some(dropdown_text_format());
                dropdown.menu.handle_command(options, command)
            };
            if dispatch.handled {
                if let Some(DropdownOutput::Selected(value)) = dispatch.output {
                    self.apply_launch_target(&id, &value, state);
                }
                return true;
            }
        }
        false
    }

    fn begin_search(&mut self, refresh: bool) {
        self.search_generation = self.search_generation.wrapping_add(1);
        let generation = self.search_generation;
        let query = self.query.clone();
        self.loading = true;
        self.search_error = None;
        self.pending += 1;
        let sender = self.sender.clone();
        let catalog = Arc::clone(&self.catalog);
        let _ = thread::Builder::new()
            .name("must-you-official-catalog-search".into())
            .spawn(move || {
                let result = catalog.search(&query, refresh, 32);
                let _ = sender.send(Reply::Search { generation, result });
            });
    }

    fn begin_detail(&mut self, source_id: String, refresh: bool) {
        self.detail_generation = self.detail_generation.wrapping_add(1);
        let generation = self.detail_generation;
        self.detail_loading = true;
        self.detail_error = None;
        self.detail = None;
        self.pending += 1;
        let sender = self.sender.clone();
        let catalog = Arc::clone(&self.catalog);
        let request_id = source_id.clone();
        let _ = thread::Builder::new()
            .name("must-you-official-catalog-detail".into())
            .spawn(move || {
                let result = catalog.detail(&request_id, refresh);
                let _ = sender.send(Reply::Detail {
                    generation,
                    source_id,
                    result,
                });
            });
    }

    fn select_source(&mut self, source_id: String) {
        self.selected_source_id = Some(source_id.clone());
        self.controller.select(source_id.clone());
        self.begin_detail(source_id, false);
    }

    fn begin_import(&mut self, task_id: String) {
        self.pending += 1;
        let sender = self.sender.clone();
        let downloads = Arc::clone(&self.downloads);
        let _ = thread::Builder::new()
            .name("must-you-official-import".into())
            .spawn(move || {
                let result = downloads.import_task(&task_id);
                let _ = sender.send(Reply::Import { task_id, result });
            });
    }

    fn task_action(&mut self, task_id: &str, action: TaskAction) {
        let result = match action {
            TaskAction::Pause => self.downloads.pause(task_id),
            TaskAction::Resume => self.downloads.resume(task_id),
            TaskAction::Cancel => self.downloads.cancel(task_id),
            TaskAction::Restart => self.downloads.restart(task_id),
        };
        if let Err(error) = result {
            self.messages.insert(task_id.to_owned(), error.to_string());
        }
    }

    fn enqueue_asset(&mut self, asset_name: &str, installable: bool) {
        let Some(detail) = self.detail.clone() else {
            return;
        };
        let Some(asset) = detail
            .release
            .as_ref()
            .and_then(|release| release.assets.iter().find(|asset| asset.name == asset_name))
        else {
            return;
        };
        if asset.installable_by_launcher() != installable {
            return;
        }
        self.busy.insert(asset.name.clone());
        let result = self.downloads.enqueue(
            asset,
            &detail.source.id,
            &detail.source.title,
            detail.release.as_ref().map(|release| release.tag.as_str()),
            true,
        );
        self.busy.remove(&asset.name);
        if let Err(error) = result {
            self.messages
                .insert(asset.name.clone(), format!("无法开始下载：{error}"));
        }
    }

    fn apply_launch_target(&mut self, task_id: &str, relative_path: &str, state: &mut AppState) {
        match self.downloads.select_launch_target(task_id, relative_path) {
            Ok(game) => {
                let path = game.path.to_string_lossy().into_owned();
                state.update_launch_target(&path, relative_path);
                self.messages.insert(
                    task_id.to_owned(),
                    format!("已更新启动入口：{relative_path}"),
                );
            }
            Err(error) => {
                self.messages.insert(task_id.to_owned(), error.to_string());
            }
        }
    }

    fn launch_task(&mut self, task_id: &str) -> OfficialGamesOutcome {
        let Some(game) = self.downloads.imported_game(task_id) else {
            self.messages.insert(
                task_id.to_owned(),
                "游戏库条目不可用，请重新导入后再启动。".into(),
            );
            return OfficialGamesOutcome::Changed;
        };
        let path = game.path.to_string_lossy().into_owned();
        self.messages.remove(task_id);
        OfficialGamesOutcome::Launch { path }
    }
}

#[derive(Clone, Copy)]
enum TaskAction {
    Pause,
    Resume,
    Cancel,
    Restart,
}

fn source_summary(detail: &OfficialGameDetail) -> View {
    let source = &detail.source;
    let info = detail.repository_info.as_ref();
    let mut rows = vec![
        list_tile(
            "official-games.source.category",
            category_icon(source.category),
            "分类",
            source.category.label().to_owned(),
            false,
        ),
        list_tile(
            "official-games.source.repo",
            MaterialIcon::Code,
            "官方仓库",
            source.slug(),
            true,
        ),
        list_tile(
            "official-games.source.homepage",
            MaterialIcon::Public,
            "项目主页",
            source.homepage.clone(),
            true,
        ),
        list_tile(
            "official-games.source.license",
            MaterialIcon::GavelOutlined,
            "许可证",
            info.and_then(|info| info.license_spdx_id.clone())
                .unwrap_or_else(|| "上游未在 GitHub 标注 SPDX 许可证".into()),
            false,
        ),
    ];
    if let Some(info) = info {
        let branch = info.default_branch.as_deref().unwrap_or("未知");
        rows.push(list_tile(
            "official-games.source.repo-status",
            MaterialIcon::StarOutline,
            "上游仓库状态",
            format!(
                "{} stars · 默认分支 {}{}",
                info.stars,
                branch,
                if info.archived {
                    " · 仓库已归档"
                } else {
                    ""
                }
            ),
            false,
        ));
    }
    rows.push(list_tile(
        "official-games.source.releases",
        MaterialIcon::DescriptionOutlined,
        "发布页",
        source.releases_page_uri(),
        true,
    ));
    section_view(
        "official-games.source.section",
        "来源信息",
        Some(&source.summary),
        list_group("official-games.source", rows),
    )
}

fn host_requirements(requirements: &[OfficialHostRequirement]) -> View {
    let rows = requirements
        .iter()
        .enumerate()
        .map(|(index, requirement)| {
            list_tile(
                &format!("official-games.host-requirement-{index}"),
                MaterialIcon::InfoOutline,
                requirement.platform.label(),
                requirement.detail.clone(),
                false,
            )
        })
        .collect();
    section_view(
        "official-games.hosts.section",
        "宿主前置要求",
        Some("官方来源声明的额外条件；不满足时构件无法直接游玩。"),
        list_group("official-games.hosts", rows),
    )
}

fn release_section(detail: &OfficialGameDetail) -> View {
    if detail.failed() {
        let error = detail
            .release_error
            .as_deref()
            .unwrap_or("github_unavailable");
        return section_view(
            "official-games.release.section",
            "版本信息",
            None,
            surface_view(
                "official-games.release.error-surface",
                text_view(
                    "official-games.release.error",
                    &format!(
                        "无法获取官方版本：{error}。未获取到真实发布信息前不会显示任何下载地址。"
                    ),
                    14.0,
                    ColorRole::Error,
                    false,
                    true,
                ),
                16.0,
            ),
        );
    }
    let Some(release) = detail.release.as_ref() else {
        return section_view(
            "official-games.release.section",
            "版本信息",
            None,
            surface_view(
                "official-games.release.empty-surface",
                text_view(
                    "official-games.release.empty",
                    "上游尚未发布正式 Release；暂无可下载构件。",
                    14.0,
                    ColorRole::OnSurface,
                    false,
                    true,
                ),
                16.0,
            ),
        );
    };
    let mut rows = vec![
        list_tile(
            "official-games.release.version",
            MaterialIcon::SellOutlined,
            "版本",
            release.display_version(),
            false,
        ),
        list_tile(
            "official-games.release.published",
            MaterialIcon::Schedule,
            "发布时间",
            release.published_label(),
            false,
        ),
    ];
    if release.prerelease {
        rows.push(list_tile(
            "official-games.release.prerelease",
            MaterialIcon::ScienceOutlined,
            "预发布",
            "该发布被上游标记为 pre-release。".into(),
            false,
        ));
    }
    rows.push(list_tile(
        "official-games.release.counts",
        MaterialIcon::Inventory2Outlined,
        "构件统计",
        format!(
            "共 {} 个 · 可用 {} 个 · 可自动导入 {} 个",
            release.assets.len(),
            release.usable_assets().count(),
            release.installable_assets().count()
        ),
        false,
    ));
    if !release.notes_summary.is_empty() {
        rows.push(list_tile(
            "official-games.release.notes",
            MaterialIcon::Notes,
            "发布说明摘要",
            release.notes_summary.clone(),
            true,
        ));
    }
    section_view(
        "official-games.release.section",
        "版本信息",
        Some("版本与构件来自官方 GitHub Release API，未做任何改写。"),
        list_group("official-games.release", rows),
    )
}

fn asset_card(asset: &OfficialGameAsset, message: Option<&String>, busy: bool) -> View {
    let mut children = vec![
        text_view(
            &format!("official-games-asset-{}-name", asset.name),
            &asset.name,
            14.0,
            ColorRole::OnSurface,
            false,
            true,
        ),
        View::group(
            format!("official-games-asset-{}-tags", asset.name),
            [
                tag(
                    &format!("official-games-asset-{}-platform-tag", asset.name),
                    asset.platform.label(),
                ),
                tag(
                    &format!("official-games-asset-{}-architecture-tag", asset.name),
                    asset.architecture.label(),
                ),
                tag(
                    &format!("official-games-asset-{}-kind-tag", asset.name),
                    asset.kind.label(),
                ),
                tag(
                    &format!("official-games-asset-{}-size-tag", asset.name),
                    &asset.size_label(),
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Wrap,
            gap: 8.0,
            ..Layout::default()
        }),
    ];
    if !asset.usable {
        children.push(text_view(
            &format!("official-games-asset-{}-reason", asset.name),
            asset
                .unusable_reason
                .as_deref()
                .unwrap_or("该构件当前不可用。"),
            12.0,
            ColorRole::Error,
            false,
            true,
        ));
    } else if let Some(note) = asset.install_strategy_note.as_deref() {
        children.push(text_view(
            &format!("official-games-asset-{}-note", asset.name),
            note,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
    }
    if let Some(message) = message {
        children.push(text_view(
            &format!("official-games-asset-{}-message", asset.name),
            message,
            12.0,
            ColorRole::Error,
            false,
            true,
        ));
    }
    let action = if asset.installable_by_launcher() {
        Some(
            MaterialButton::new(
                format!("{DOWNLOAD_PREFIX}{}", asset.name),
                "下载并导入",
                rustui::core::ButtonStyle::Filled,
            )
                .icon(MaterialIcon::DownloadOutlined)
                .disabled(busy)
                .view(),
        )
    } else if asset.usable && asset.kind.is_game_payload() {
        children.push(text_view(
            &format!("official-games-url-{}", asset.name),
            asset.download_url.as_str(),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
        Some(
            MaterialButton::new(
                format!("{DOWNLOAD_ONLY_PREFIX}{}", asset.name),
                "仅下载",
                rustui::core::ButtonStyle::Filled,
            )
                .icon(MaterialIcon::DownloadOutlined)
                .disabled(busy)
                .view(),
        )
    } else {
        children.push(text_view(
            &format!("official-games-url-{}", asset.name),
            asset.download_url.as_str(),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
        None
    };
    if let Some(action) = action {
        children.push(
            View::group(
                format!("official-games-asset-{}-action-row", asset.name),
                [
                    flex_spacer(&format!("official-games-asset-{}-action-start", asset.name)),
                    action,
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                ..Layout::default()
            }),
        );
    }
    surface_view(
        &format!("official-games-asset-{}", asset.name),
        View::group(
            format!("official-games-asset-{}-content", asset.name),
            children,
        )
        .with_layout(Layout {
            gap: 4.0,
            stretch_children: true,
            ..Layout::default()
        }),
        16.0,
    )
}

fn task_card(
    task: &OfficialGameDownloadTask,
    message: Option<&String>,
    start_dropdown: Option<View>,
    busy: bool,
) -> View {
    let mut children = vec![
        View::group(
            format!("official-games-task-{}-heading", task.id),
            [
                text_view(
                    &format!("official-games-task-{}-name", task.id),
                    &task.asset_name,
                    14.0,
                    ColorRole::OnSurface,
                    false,
                    true,
                )
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
                tag(
                    &format!("official-games-task-{}-status-tag", task.id),
                    task.status.label(),
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        }),
        text_view(
            &format!("official-games-task-{}-meta", task.id),
            &format!(
                "{} · {} · {}{}",
                task.platform.label(),
                task.architecture.label(),
                task.kind.label(),
                task.release_tag
                    .as_deref()
                    .map(|tag| format!(" · {tag}"))
                    .unwrap_or_default()
            ),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ),
    ];
    if matches!(
        task.status,
        OfficialGameDownloadStatus::Downloading | OfficialGameDownloadStatus::Paused
    ) {
        children.push(
            View::new(
                &format!("official-games-task-{}-progress", task.id),
                Widget::ProgressBar {
                    label: "下载进度".into(),
                    value: Some(task.progress() as f32),
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                height: Some(4.0),
                ..Layout::default()
            }),
        );
        children.push(text_view(
            &format!("official-games-task-{}-progress-label", task.id),
            &task.progress_label(),
            12.0,
            ColorRole::OnSurface,
            false,
            true,
        ));
    }
    if let Some(note) = task.resume_note.as_deref() {
        children.push(text_view(
            &format!("official-games-task-{}-resume-note", task.id),
            note,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
    }
    if let Some(error) = task.error_message.as_deref() {
        children.push(text_view(
            &format!("official-games-task-{}-error", task.id),
            &format!("{}：{error}", task.error_code.as_deref().unwrap_or("error")),
            12.0,
            ColorRole::Error,
            false,
            true,
        ));
    }
    if let Some(path) = task.imported_path.as_deref() {
        children.push(text_view(
            &format!("official-games-task-{}-imported", task.id),
            &format!(
                "游戏库条目：{} · 引擎 {}",
                task.imported_title.as_deref().unwrap_or(path),
                task.imported_engine_id.as_deref().unwrap_or("未知")
            ),
            12.0,
            ColorRole::OnSurface,
            false,
            true,
        ));
        children.push(text_view(
            &format!("official-games-task-{}-launch-state", task.id),
            &format!("启动验证状态：{LAUNCH_VERIFICATION_STATE}"),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
    }
    if let Some(message) = message {
        children.push(text_view(
            &format!("official-games-task-{}-message", task.id),
            message,
            12.0,
            ColorRole::OnSurface,
            false,
            true,
        ));
    }
    let mut actions = Vec::new();
    if task.can_pause() {
        actions.push(
            MaterialButton::new(
                format!("{PAUSE_PREFIX}{}", task.id),
                "暂停",
                rustui::core::ButtonStyle::Text,
            )
                .icon(MaterialIcon::Pause)
                .disabled(busy)
                .view(),
        );
    }
    if task.can_resume() {
        actions.push(
            MaterialButton::new(
                format!("{RESUME_PREFIX}{}", task.id),
                "继续",
                rustui::core::ButtonStyle::Text,
            )
                .icon(MaterialIcon::PlayArrow)
                .disabled(busy)
                .view(),
        );
    }
    if task.can_cancel() {
        actions.push(
            MaterialButton::new(
                format!("{CANCEL_PREFIX}{}", task.id),
                "取消",
                rustui::core::ButtonStyle::Text,
            )
                .icon(MaterialIcon::Close)
                .disabled(busy)
                .view(),
        );
    }
    if task.can_restart() {
        actions.push(
            MaterialButton::new(
                format!("{RESTART_PREFIX}{}", task.id),
                "重新下载",
                rustui::core::ButtonStyle::Text,
            )
                .icon(MaterialIcon::Refresh)
                .disabled(busy)
                .view(),
        );
    }
    if task.can_import() {
        actions.push(
            MaterialButton::new(
                format!("{IMPORT_PREFIX}{}", task.id),
                "解压并导入",
                rustui::core::ButtonStyle::Filled,
            )
                .icon(MaterialIcon::Inventory2Outlined)
                .disabled(busy)
                .view(),
        );
    }
    if !actions.is_empty() {
        children.push(
            View::group(format!("official-games-task-{}-actions", task.id), actions).with_layout(
                Layout {
                    direction: Direction::Wrap,
                    gap: 8.0,
                    ..Layout::default()
                },
            ),
        );
    }
    if let Some(trigger) = start_dropdown {
        children.push(
            View::group(
                format!("official-games-task-{}-start-wrap", task.id),
                [
                    text_view(
                        &format!("official-games-task-{}-start-label", task.id),
                        "启动入口",
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                        true,
                    ),
                    trigger,
                ],
            )
            .with_layout(Layout {
                gap: 4.0,
                stretch_children: true,
                ..Layout::default()
            }),
        );
    }
    if task.imported() {
        children.push(
            View::group(
                format!("official-games-task-{}-launch-row", task.id),
                [
                    flex_spacer(&format!("official-games-task-{}-launch-start", task.id)),
                    MaterialButton::new(
                        format!("{LAUNCH_PREFIX}{}", task.id),
                        "启动并验证",
                        rustui::core::ButtonStyle::Filled,
                    )
                        .icon(MaterialIcon::PlayCircleOutline)
                        .disabled(busy)
                        .view(),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                ..Layout::default()
            }),
        );
    }
    surface_view(
        &format!("official-games-task-{}", task.id),
        View::group(format!("official-games-task-{}-content", task.id), children).with_layout(
            Layout {
                gap: 4.0,
                stretch_children: true,
                ..Layout::default()
            },
        ),
        16.0,
    )
}

fn section_view(key: &str, title: &str, description: Option<&str>, child: View) -> View {
    let mut children = vec![text_view(
        &format!("{key}.title"),
        title,
        20.0,
        ColorRole::OnSurface,
        true,
        false,
    )];
    if let Some(description) = description {
        children.push(text_view(
            &format!("{key}.description"),
            description,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
            true,
        ));
    }
    children.push(child);
    View::group(key, children).with_layout(Layout {
        gap: 8.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn surface_view(key: &str, child: View, padding: f32) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_layout(Layout {
        padding,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children([child])
}

fn list_group(key: &str, rows: Vec<View>) -> View {
    let mut children = Vec::with_capacity(rows.len() * 2);
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            children.push(
                View::new(format!("{key}-divider-{index}"), Widget::Divider).with_layout(Layout {
                    height: Some(1.0),
                    ..Layout::default()
                }),
            );
        }
        children.push(row);
    }
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 20.0,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_layout(Layout {
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(children)
}

fn list_tile(
    key: &str,
    icon: MaterialIcon,
    title: &str,
    subtitle: String,
    selectable: bool,
) -> View {
    let icon_view = View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    );
    let title = text_view(
        &format!("{key}.title"),
        title,
        14.0,
        ColorRole::OnSurface,
        false,
        true,
    );
    let subtitle = text_view(
        &format!("{key}.subtitle"),
        &subtitle,
        12.0,
        ColorRole::OnSurfaceVariant,
        false,
        true,
    );
    if selectable {
        // The Rust UI model has no SelectableText widget; keep the real value
        // visible in a wrapping text node without adding hidden copy actions.
    }
    View::group(
        key,
        [
            icon_view,
            View::group(format!("{key}.labels"), [title, subtitle]).with_layout(Layout {
                grow: 1.0,
                gap: 0.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        padding: 12.0,
        gap: 12.0,
        min_height: 56.0,
        ..Layout::default()
    })
}

fn tag(base: &str, label: &str) -> View {
    View::new(
        format!("{base}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        padding: 4.0,
        ..Layout::default()
    })
    .with_children([text_view(
        base,
        label,
        11.0,
        ColorRole::OnSurface,
        false,
        false,
    )])
}

fn text_view(
    key: &str,
    text: &str,
    size: f32,
    color: ColorRole,
    heading: bool,
    ellipsis: bool,
) -> View {
    View::new(
        key,
        Widget::Text {
            text: text.to_owned(),
            size,
            color,
            heading,
        },
    )
    .with_text_format(TextFormat {
        line_height: Some(if heading { 1.25 } else { 1.35 }),
        overflow: if ellipsis {
            TextOverflow::Ellipsis
        } else {
            TextOverflow::Wrap
        },
        platform_even_leading: true,
        ..TextFormat::default()
    })
}

fn spacer(key: &str, width: f32, height: f32) -> View {
    View::group(key, []).with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
}

fn flex_spacer(key: &str) -> View {
    View::group(key, []).with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
}

fn category_icon(category: OfficialGameCategory) -> MaterialIcon {
    match category {
        OfficialGameCategory::Platformer => MaterialIcon::DirectionsRun,
        OfficialGameCategory::Roguelike => MaterialIcon::CasinoOutlined,
        OfficialGameCategory::Sandbox => MaterialIcon::ViewInArOutlined,
        OfficialGameCategory::Strategy => MaterialIcon::AccountTreeOutlined,
        OfficialGameCategory::Simulation => MaterialIcon::RocketLaunchOutlined,
        OfficialGameCategory::Survival => MaterialIcon::LocalFireDepartmentOutlined,
    }
}

fn catalog_error(error: &OfficialGameCatalogError) -> String {
    format!("[{}] {}", error.code, error.message)
}

fn dropdown_text_format() -> TextFormat {
    TextFormat {
        font_size: Some(14.0),
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        official_game_catalog::{
            OfficialGameCatalogError, OfficialGameRelease, OfficialGameReleaseParser,
            OfficialGameReleaseTransport, OfficialGameSourceInfo,
        },
        official_game_download::OfficialGameDownloadService,
        resource_settings::ResourceSettingsController,
        state::{AppSettings, AppState, Section},
    };
    use rustui::{
        core::UiTree,
        material::{Theme, ThemeConfig},
    };
    use serde_json::json;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TestTransport;

    impl OfficialGameReleaseTransport for TestTransport {
        fn fetch_repository_info(
            &self,
            _source: &crate::official_game_catalog::OfficialGameSource,
        ) -> Result<OfficialGameSourceInfo, OfficialGameCatalogError> {
            Ok(OfficialGameSourceInfo {
                license_spdx_id: Some("GPL-3.0".into()),
                stars: 123,
                default_branch: Some("main".into()),
                ..OfficialGameSourceInfo::default()
            })
        }

        fn fetch_latest_release(
            &self,
            source: &crate::official_game_catalog::OfficialGameSource,
        ) -> Result<Option<OfficialGameRelease>, OfficialGameCatalogError> {
            let release = OfficialGameReleaseParser::parse_release(
                source,
                &json!({
                    "tag_name": "v0.6.3",
                    "name": "Demo Release",
                    "published_at": "2026-01-02T03:04:05Z",
                    "body": "release notes",
                    "html_url": "https://github.com/SuperTux/supertux/releases/tag/v0.6.3",
                    "assets": [
                        {"name": "demo-Windows-x64.zip", "size": 1024, "browser_download_url": "https://github.com/SuperTux/supertux/releases/download/v0.6.3/demo-Windows-x64.zip"},
                        {"name": "demo-Android.apk", "size": 2048, "browser_download_url": "https://github.com/SuperTux/supertux/releases/download/v0.6.3/demo-Android.apk"}
                    ]
                }),
            )?;
            Ok(Some(release))
        }
    }

    fn temp_root(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-official-ui-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn state(root: &PathBuf) -> AppState {
        AppState {
            section: Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: Vec::new(),
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings {
                dark: false,
                reduce_motion: true,
                text_scale: 1.0,
                ..AppSettings::default()
            },
            resource_settings: ResourceSettingsController::new(root.clone()),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        }
    }

    fn wait_for_idle(ui: &mut OfficialGamesUi, state: &mut AppState) {
        for _ in 0..400 {
            ui.poll(state);
            if !ui.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("official games UI did not settle");
    }

    fn snapshot(view: View, width: f32, height: f32) -> rustui::core::Snapshot {
        let mut tree = UiTree::default();
        tree.reconcile(View::group("test-root", [view])).unwrap();
        tree.layout(Size::new(width, height), |_, size, _| {
            Size::new(size, if size >= 48.0 { 48.0 } else { 20.0 })
        })
        .unwrap();
        tree.snapshot(1)
    }

    fn assert_has(snapshot: &rustui::core::Snapshot, key: &str) {
        assert!(
            snapshot.nodes.iter().any(|node| node.key == key),
            "missing shared-component key {key}"
        );
    }

    #[test]
    fn page_uses_shared_master_detail_and_real_catalogue_controls() {
        let root = temp_root("layout");
        let mut app_state = state(&root);
        let mut sources = OfficialGameCatalogService::default_sources();
        sources.truncate(1);
        let catalog = Arc::new(OfficialGameCatalogService::with_transport(
            Arc::new(TestTransport),
            sources,
        ));
        let downloads = Arc::new(OfficialGameDownloadService::with_root(
            root.join("official"),
        ));
        let mut ui = OfficialGamesUi::with_services(catalog, downloads, true);
        wait_for_idle(&mut ui, &mut app_state);
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let first = snapshot(
            ui.view(1280.0, 820.0, &theme, &mut font, true),
            1280.0,
            820.0,
        );
        assert_has(&first, "official-games.page");
        assert_has(&first, "official-games.master-detail");
        assert_has(&first, "official-games-source-supertux");
        assert_has(&first, "official-games.detail-empty.title.text");

        let outcome = ui.handle_command(
            &Command::Click {
                key: "official-games-source-supertux".into(),
            },
            &mut app_state,
            true,
        );
        assert!(matches!(outcome, OfficialGamesOutcome::Changed));
        wait_for_idle(&mut ui, &mut app_state);
        let second = snapshot(
            ui.view(1280.0, 820.0, &theme, &mut font, true),
            1280.0,
            820.0,
        );
        assert_has(&second, "official-games.detail");
        assert_has(&second, "official-games-asset-demo-Windows-x64.zip");
        assert_has(&second, "official-games-download-demo-Windows-x64.zip");
        assert_has(&second, "official-games-download-only-demo-Android.apk");
        assert_has(&second, "official-games.source.license.subtitle");
        assert!(
            !second
                .nodes
                .iter()
                .any(|node| node.key == "official-games.detail-error.title.text")
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn compact_detail_route_keeps_source_header_and_back_returns_to_master() {
        let root = temp_root("compact");
        let mut app_state = state(&root);
        let mut sources = OfficialGameCatalogService::default_sources();
        sources.truncate(1);
        let catalog = Arc::new(OfficialGameCatalogService::with_transport(
            Arc::new(TestTransport),
            sources,
        ));
        let downloads = Arc::new(OfficialGameDownloadService::with_root(
            root.join("official"),
        ));
        let mut ui = OfficialGamesUi::with_services(catalog, downloads, true);
        wait_for_idle(&mut ui, &mut app_state);
        let _ = ui.handle_command(
            &Command::Click {
                key: "official-games-source-supertux".into(),
            },
            &mut app_state,
            true,
        );
        wait_for_idle(&mut ui, &mut app_state);
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let compact = snapshot(ui.view(640.0, 760.0, &theme, &mut font, true), 640.0, 760.0);
        assert_has(&compact, "official-games-detail.header");
        assert_has(&compact, "official-games.detail");
        let outcome = ui.handle_command(
            &Command::Click {
                key: DETAIL_BACK_KEY.into(),
            },
            &mut app_state,
            true,
        );
        assert!(matches!(outcome, OfficialGamesOutcome::Changed));
        assert!(
            ui.controller.route().is_none(),
            "reduced motion must settle route immediately"
        );
        let after = snapshot(ui.view(640.0, 760.0, &theme, &mut font, true), 640.0, 760.0);
        assert_has(&after, "official-games-source-supertux");
        assert!(
            !after
                .nodes
                .iter()
                .any(|node| node.key == "official-games-detail.header")
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn imported_task_uses_shared_anchored_dropdown_and_persists_selected_launch_target() {
        let root = temp_root("dropdown");
        let mut app_state = state(&root);
        let official_root = root.join("official");
        let extracted = official_root.join("extracted/game/Game");
        fs::create_dir_all(&extracted).unwrap();
        fs::write(extracted.join("launcher.exe"), b"MZ").unwrap();
        let tasks = json!([{
            "id": "official-dropdown",
            "sourceId": "supertux",
            "sourceTitle": "SuperTux",
            "releaseTag": "v0.6.3",
            "assetName": "demo-Windows-x64.zip",
            "downloadUrl": "https://github.com/SuperTux/supertux/releases/download/v0.6.3/demo-Windows-x64.zip",
            "expectedBytes": 1024,
            "platform": "windows",
            "architecture": "x64",
            "kind": "portable_archive",
            "status": "imported",
            "receivedBytes": 1024,
            "archivePath": official_root.join("archives/demo/demo-Windows-x64.zip").to_string_lossy(),
            "extractedPath": extracted.to_string_lossy(),
            "importedPath": official_root.join("extracted/game").to_string_lossy(),
            "importedTitle": "SuperTux",
            "importedEngineId": "windows"
        }]);
        fs::write(
            official_root.join("official-download-tasks.json"),
            serde_json::to_vec(&tasks).unwrap(),
        )
        .unwrap();
        let mut sources = OfficialGameCatalogService::default_sources();
        sources.truncate(1);
        let catalog = Arc::new(OfficialGameCatalogService::with_transport(
            Arc::new(TestTransport),
            sources,
        ));
        let downloads = Arc::new(OfficialGameDownloadService::with_root(official_root));
        let mut ui = OfficialGamesUi::with_services(catalog, downloads.clone(), true);
        wait_for_idle(&mut ui, &mut app_state);
        let _ = ui.handle_command(
            &Command::Click {
                key: "official-games-source-supertux".into(),
            },
            &mut app_state,
            true,
        );
        wait_for_idle(&mut ui, &mut app_state);
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let base = "official-games-start-file-official-dropdown";
        let before = snapshot(
            ui.view(1280.0, 820.0, &theme, &mut font, true),
            1280.0,
            820.0,
        );
        assert_has(&before, &format!("{base}/trigger"));
        assert!(ui.sync_overlay_snapshot(&before));

        let opened = ui.handle_command(
            &Command::Click {
                key: format!("{base}/trigger"),
            },
            &mut app_state,
            true,
        );
        assert!(matches!(opened, OfficialGamesOutcome::Changed));
        let host = ui.view(1280.0, 820.0, &theme, &mut font, true);
        let mounted = ui.mount_overlay(host, 1280.0, 820.0, &theme, &mut font, true);
        let overlay = snapshot(mounted, 1280.0, 820.0);
        assert_has(&overlay, &format!("{base}/menu"));
        let item_key = format!("{base}/item/id/Game/launcher.exe");
        assert_has(&overlay, &item_key);
        let selected = ui.handle_command(&Command::Click { key: item_key }, &mut app_state, true);
        assert!(matches!(selected, OfficialGamesOutcome::Changed));
        let task = ui.downloads.task_by_id("official-dropdown").unwrap();
        assert_eq!(task.launch_target.as_deref(), Some("Game/launcher.exe"));
        assert!(
            ui.dropdowns
                .get("official-dropdown")
                .is_some_and(|state| !state.menu.is_open())
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
