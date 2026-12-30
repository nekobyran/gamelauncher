//! Shared download queue page, matching Flutter's downloads-only browser route.
//!
//! Rows and transitions come from `browser.download.*`; the UI never invents
//! progress, completion or import state.

use std::{collections::HashSet, time::Duration};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
    },
    flutterdesign::{feedback::AppErrorState, settings::AppPageHeader},
    material::{AppButtonSize, AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, GameLauncherStateView, MaterialButton, MaterialIconButton,
    adaptive_horizontal_padding, adaptive_vertical_padding, centered_row, flex_spacer, spacer,
    vertical_spacer,
};
use crate::resource_catalog_service::{BrowserDownloadRow, CatalogService, Pending};

pub enum DownloadsOutcome {
    Import(Option<String>),
    Unchanged,
    Changed,
    Close,
}

enum PendingAction {
    Row {
        id: String,
        pending: Pending<BrowserDownloadRow>,
    },
    Forget {
        id: String,
        pending: Pending<serde_json::Value>,
    },
}

pub struct DownloadManagerUi {
    service: CatalogService,
    rows: Vec<BrowserDownloadRow>,
    loading: bool,
    error: Option<String>,
    pending_refresh: Option<Pending<Vec<BrowserDownloadRow>>>,
    pending_actions: Vec<PendingAction>,
    busy_ids: HashSet<String>,
    active: bool,
    since_refresh: Duration,
}

impl DownloadManagerUi {
    pub fn new(service: CatalogService) -> Self {
        Self {
            service,
            rows: Vec::new(),
            loading: false,
            error: None,
            pending_refresh: None,
            pending_actions: Vec::new(),
            busy_ids: HashSet::new(),
            active: false,
            since_refresh: Duration::ZERO,
        }
    }

    pub fn activate(&mut self) {
        self.active = true;
        self.refresh();
    }

    pub fn is_busy(&self) -> bool {
        self.pending_refresh.is_some()
            || !self.pending_actions.is_empty()
            || self.rows.iter().any(|row| is_live(&row.state))
    }

    pub fn poll(&mut self, elapsed: Duration) -> bool {
        self.since_refresh = self.since_refresh.saturating_add(elapsed);
        let mut changed = false;

        let refreshed = self.pending_refresh.as_mut().and_then(Pending::try_take);
        if let Some(result) = refreshed {
            self.pending_refresh = None;
            self.loading = false;
            changed = true;
            match result {
                Ok(rows) => {
                    self.rows = rows;
                    self.error = None;
                    self.since_refresh = Duration::ZERO;
                }
                Err(error) => {
                    self.error = Some(format!("下载队列不可用：{}", error.message));
                }
            }
        }

        let actions = std::mem::take(&mut self.pending_actions);
        for action in actions {
            match action {
                PendingAction::Row { id, mut pending } => match pending.try_take() {
                    Some(result) => {
                        changed = true;
                        self.busy_ids.remove(&id);
                        match result {
                            Ok(row) => {
                                self.error = None;
                                self.upsert(row);
                                self.since_refresh = Duration::from_secs(1);
                            }
                            Err(error) => {
                                self.error = Some(format!("下载操作失败：{}", error.message));
                            }
                        }
                    }
                    None => self
                        .pending_actions
                        .push(PendingAction::Row { id, pending }),
                },
                PendingAction::Forget { id, mut pending } => match pending.try_take() {
                    Some(result) => {
                        changed = true;
                        self.busy_ids.remove(&id);
                        match result {
                            Ok(_) => {
                                self.error = None;
                                self.rows.retain(|row| row.id != id);
                            }
                            Err(error) => {
                                self.error = Some(format!("移除下载记录失败：{}", error.message));
                            }
                        }
                    }
                    None => self
                        .pending_actions
                        .push(PendingAction::Forget { id, pending }),
                },
            }
        }

        if self.active
            && self.pending_refresh.is_none()
            && self.rows.iter().any(|row| is_live(&row.state))
            && self.since_refresh >= Duration::from_millis(400)
        {
            self.refresh();
            changed = true;
        }
        changed
    }

    pub fn handle_command(&mut self, command: &Command) -> DownloadsOutcome {
        match command {
            Command::Back => DownloadsOutcome::Close,
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "downloads-header.back" | "downloads-back" | "downloads-close"
                ) =>
            {
                DownloadsOutcome::Close
            }
            Command::Click { key }
                if key == "downloads-refresh" || key == "downloads-error-retry" =>
            {
                self.refresh();
                DownloadsOutcome::Changed
            }
            Command::Click { key } if key == "downloads-import" => DownloadsOutcome::Import(None),
            Command::Click { key } => {
                if let Some(id) = key.strip_prefix("downloads-import-")
                    && let Some(row) = self
                        .rows
                        .iter()
                        .find(|row| row.id == id && row.state == "succeeded")
                    && let Some(path) = row.target_path.as_ref().filter(|path| !path.is_empty())
                {
                    return DownloadsOutcome::Import(Some(path.clone()));
                }
                for (prefix, action) in [
                    ("downloads-pause-", "pause"),
                    ("downloads-resume-", "resume"),
                    ("downloads-retry-", "retry"),
                    ("downloads-cancel-", "cancel"),
                ] {
                    if let Some(id) = key.strip_prefix(prefix)
                        && !id.is_empty()
                    {
                        self.queue_action(action, id);
                        return DownloadsOutcome::Changed;
                    }
                }
                if let Some(id) = key.strip_prefix("downloads-forget-")
                    && !id.is_empty()
                {
                    self.queue_forget(id);
                    return DownloadsOutcome::Changed;
                }
                DownloadsOutcome::Unchanged
            }
            _ => DownloadsOutcome::Unchanged,
        }
    }

    pub fn view(&mut self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let header =
            AppPageHeader::new("下载管理").view("downloads-header", DESKTOP_LAYOUT, 0.0, true);
        let header_height = if DESKTOP_LAYOUT {
            8.0 + theme.text_dp(24.0).max(32.0)
        } else {
            34.0 + theme.text_dp(36.0).max(48.0)
        };
        let top = adaptive_vertical_padding(width);
        let inner_width = (width.min(1200.0) - 2.0 * adaptive_horizontal_padding(width)).max(1.0);
        let content = self.contents(inner_width, (height - header_height).max(1.0), top, 32.0, theme, font);
        View::new(
            "downloads-page",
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
        .with_children([header, centered_row("downloads-adaptive", content, width)])
    }

    pub fn panel_view(&self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        self.contents(width, height, 0.0, 0.0, theme, font)
    }

    fn contents(&self, inner_width: f32, height: f32, top: f32, bottom: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let toolbar_height = if DESKTOP_LAYOUT { 48.0 } else { 64.0 };
        let label = "导入文件或压缩包";
        let refresh = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let available = (inner_width - 32.0 - refresh).max(1.0);
        let import = if DESKTOP_LAYOUT {
            let mut view = MaterialButton::new("downloads-import", label, ButtonStyle::Text)
                .icon(MaterialIcon::CreateNewFolderOutlined)
                .view();
            let caption = measure_styled(font, theme, label, 14.0, None, view.text_format);
            view.layout.width = Some((caption.width + 46.0).min(available));
            view
        } else {
            AppExpressiveButton::new(label, ButtonStyle::Text)
                .size(AppButtonSize::Small)
                .icon(MaterialIcon::CreateNewFolderOutlined)
                .measured_icon_view("downloads-import", font, theme.config.text_scale, available)
        };
        let toolbar = View::group(
            "downloads-actions",
            [
                spacer("downloads-actions-start", 16.0),
                import,
                flex_spacer("downloads-actions-space"),
                MaterialIconButton::new(
                    "downloads-refresh",
                    "刷新下载",
                    MaterialIcon::Refresh,
                )
                .disabled(self.pending_refresh.is_some())
                .page_action(),
                spacer("downloads-actions-end", 16.0),
            ],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            height: Some(toolbar_height),
            direction: Direction::Row,
            ..Layout::default()
        });
        let remaining = (height - top - bottom - toolbar_height).max(1.0);
        let mut content = Vec::new();
        if let Some(error) = &self.error {
            if self.rows.is_empty() {
                content.push(
                    AppErrorState::new("下载队列不可用", error.clone())
                        .retry("downloads-error-retry")
                        .view("downloads-error"),
                );
            } else {
                content.push(
                    View::new(
                        "downloads-error-inline",
                        Widget::Text {
                            text: error.clone(),
                            size: 12.0,
                            color: ColorRole::Error,
                            heading: false,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(inner_width),
                        padding: 12.0,
                        ..Layout::default()
                    }),
                );
            }
        }
        if self.rows.is_empty() && self.error.is_none() {
            if self.loading || self.pending_refresh.is_some() {
                content.push(
                    View::new(
                        "downloads-loading",
                        Widget::ProgressBar {
                            label: "正在读取下载队列".into(),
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
            } else {
                content.push(
                    GameLauncherStateView::new(
                        "downloads-empty",
                        MaterialIcon::DownloadOutlined,
                        "还没有下载",
                        "页面触发的下载会出现在这里，完成后再导入启动器库。",
                    )
                    .view(inner_width, remaining, theme, font),
                );
            }
        } else {
            for row in &self.rows {
                content.push(self.task_card(row, inner_width));
            }
        }

        let list = View::group("downloads-list", content).with_layout(Layout {
            width: Some(inner_width),
            gap: 12.0,
            stretch_children: true,
            ..Layout::default()
        });
        let scroll = View::new("downloads-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(inner_width),
                height: Some(remaining),
                ..Layout::default()
            })
            .with_children([list]);
        View::group(
            "downloads-body",
            [vertical_spacer("downloads-top", top), toolbar, scroll],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            height: Some(height),
            ..Layout::default()
        })
    }

    fn refresh(&mut self) {
        if self.pending_refresh.is_some() {
            return;
        }
        self.loading = self.rows.is_empty();
        self.pending_refresh = Some(self.service.browser_downloads());
    }

    fn queue_action(&mut self, action: &'static str, id: &str) {
        if !self.busy_ids.insert(id.to_string()) {
            return;
        }
        let pending = self.service.browser_download_action(action, id);
        self.pending_actions.push(PendingAction::Row {
            id: id.to_string(),
            pending,
        });
    }

    fn queue_forget(&mut self, id: &str) {
        if !self.busy_ids.insert(id.to_string()) {
            return;
        }
        let pending = self.service.browser_download_forget(id);
        self.pending_actions.push(PendingAction::Forget {
            id: id.to_string(),
            pending,
        });
    }

    fn upsert(&mut self, row: BrowserDownloadRow) {
        if let Some(existing) = self.rows.iter_mut().find(|existing| existing.id == row.id) {
            *existing = row;
        } else {
            self.rows.insert(0, row);
        }
    }

    fn task_card(&self, row: &BrowserDownloadRow, width: f32) -> View {
        let busy = self.busy_ids.contains(&row.id);
        let inner_width = (width - 24.0).max(1.0);
        let mut title = vec![
            View::new(
                format!("downloads-icon-{}", row.id),
                Widget::Icon {
                    icon: download_icon(&row.state),
                    size: 24.0,
                    color: if matches!(row.state.as_str(), "failed" | "cancelled") {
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
            View::new(
                format!("downloads-title-{}", row.id),
                Widget::Text {
                    text: download_name(row),
                    size: 14.0,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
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
            }),
        ];
        if busy {
            title.push(View::new(
                format!("downloads-busy-{}", row.id),
                Widget::Text {
                    text: "处理中…".into(),
                    size: 12.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ));
        }
        let mut children = vec![
            View::group(format!("downloads-title-row-{}", row.id), title).with_layout(Layout {
                width: Some(inner_width),
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
            View::new(
                format!("downloads-line-{}", row.id),
                Widget::Text {
                    text: download_line(row),
                    size: 12.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                overflow: rustui::core::model::TextOverflow::Ellipsis,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                width: Some(inner_width),
                ..Layout::default()
            }),
        ];
        if row.state == "succeeded"
            && let Some(path) = row.target_path.as_deref().filter(|path| !path.is_empty())
        {
            children.push(
                View::new(
                    format!("downloads-path-{}", row.id),
                    Widget::Text {
                        text: path.to_string(),
                        size: 12.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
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
        if !row.is_terminal() && row.state != "paused" {
            children.push(
                View::new(
                    format!("downloads-progress-{}", row.id),
                    Widget::ProgressBar {
                        label: "下载进度".into(),
                        value: row.percent().map(|percent| percent as f32 / 100.0),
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

        let mut actions = Vec::new();
        if row.state == "succeeded"
            && row
                .target_path
                .as_ref()
                .is_some_and(|path| !path.is_empty())
        {
            actions.push(
                AppExpressiveButton::new("导入到游戏库", ButtonStyle::Tonal)
                    .icon(MaterialIcon::LibraryAddOutlined)
                    .disabled(busy)
                    .view(format!("downloads-import-{}", row.id)),
            );
        }
        if matches!(row.state.as_str(), "queued" | "resolving" | "downloading") {
            actions.push(
                AppExpressiveButton::new("暂停", ButtonStyle::Text)
                    .icon(MaterialIcon::Pause)
                    .disabled(busy)
                    .view(format!("downloads-pause-{}", row.id)),
            );
        }
        if row.state == "paused" {
            actions.push(
                AppExpressiveButton::new("继续", ButtonStyle::Text)
                    .icon(MaterialIcon::PlayArrow)
                    .disabled(busy)
                    .view(format!("downloads-resume-{}", row.id)),
            );
        }
        if !row.is_terminal() {
            actions.push(
                AppExpressiveButton::new("取消", ButtonStyle::Text)
                    .icon(MaterialIcon::Close)
                    .disabled(busy || row.state == "cancelling")
                    .view(format!("downloads-cancel-{}", row.id)),
            );
        }
        if matches!(row.state.as_str(), "failed" | "cancelled") {
            actions.push(
                AppExpressiveButton::new("重试", ButtonStyle::Text)
                    .icon(MaterialIcon::Refresh)
                    .disabled(busy)
                    .view(format!("downloads-retry-{}", row.id)),
            );
        }
        if row.is_terminal() {
            actions.push(
                AppExpressiveButton::new("移除记录", ButtonStyle::Text)
                    .icon(MaterialIcon::PlaylistRemove)
                    .disabled(busy)
                    .view(format!("downloads-forget-{}", row.id)),
            );
        }
        if !actions.is_empty() {
            children.push(
                View::group(format!("downloads-actions-{}", row.id), actions).with_layout(Layout {
                    width: Some(inner_width),
                    direction: Direction::Wrap,
                    gap: 8.0,
                    ..Layout::default()
                }),
            );
        }

        View::new(
            format!("downloads-task-{}", row.id),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 12.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            padding: 12.0,
            gap: 8.0,
            stretch_children: true,
            ..Layout::default()
        })
        .with_children(children)
    }
}

fn is_live(state: &str) -> bool {
    matches!(
        state,
        "queued" | "resolving" | "downloading" | "pausing" | "cancelling"
    )
}

fn download_icon(state: &str) -> MaterialIcon {
    match state {
        "succeeded" => MaterialIcon::CheckCircleOutline,
        "failed" | "cancelled" => MaterialIcon::ErrorOutline,
        _ => MaterialIcon::DownloadingOutlined,
    }
}

fn download_name(row: &BrowserDownloadRow) -> String {
    let declared = row.display_name.trim();
    if !declared.is_empty() {
        return declared.to_string();
    }
    if let Some(path) = row.target_path.as_deref()
        && !path.is_empty()
    {
        if let Some(name) = path.rsplit(['/', '\\']).next()
            && !name.is_empty()
        {
            return name.to_string();
        }
    }
    url::Url::parse(&row.url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| row.url.clone())
}

fn status_label(state: &str) -> &str {
    match state {
        "queued" => "等待下载",
        "resolving" => "正在连接",
        "downloading" => "下载中",
        "pausing" => "正在暂停",
        "paused" => "已暂停",
        "cancelling" => "正在取消",
        "succeeded" => "已完成",
        "cancelled" => "已取消",
        "failed" => "下载失败",
        other => other,
    }
}

fn format_bytes(value: u64) -> String {
    if value >= 1024 * 1024 {
        format!("{:.1} MB", value as f64 / (1024.0 * 1024.0))
    } else if value >= 1024 {
        format!("{:.0} KB", value as f64 / 1024.0)
    } else {
        format!("{value} B")
    }
}

fn rate(row: &BrowserDownloadRow) -> String {
    if row.bytes_per_second <= 0.0 {
        "—".into()
    } else {
        format!("{:.0} KB/s", row.bytes_per_second / 1024.0)
    }
}

fn download_line(row: &BrowserDownloadRow) -> String {
    if row.state == "failed" {
        return row
            .error_message
            .as_deref()
            .filter(|message| !message.is_empty())
            .or_else(|| row.error_code.as_deref().filter(|code| !code.is_empty()))
            .unwrap_or("下载失败")
            .to_string();
    }
    let status = status_label(&row.state);
    let transferred = format_bytes(row.committed_bytes);
    if row.total_bytes == 0 {
        return format!("{status} · {transferred} · {}", rate(row));
    }
    let percent = row.percent().unwrap_or_default();
    let total = format_bytes(row.total_bytes);
    if row.state == "downloading" {
        format!(
            "{status} · {percent}% · {transferred} / {total} · {}",
            rate(row)
        )
    } else {
        format!("{status} · {percent}% · {transferred} / {total}")
    }
}

impl BrowserDownloadRow {
    pub fn is_terminal(&self) -> bool {
        matches!(self.state.as_str(), "succeeded" | "cancelled" | "failed")
    }

    pub fn percent(&self) -> Option<u32> {
        if self.total_bytes == 0 {
            return None;
        }
        Some(
            ((self.committed_bytes as f64 / self.total_bytes as f64) * 100.0)
                .clamp(0.0, 100.0)
                .round() as u32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn row_json(id: &str, state: &str, committed: u64, total: u64, bps: f64) -> Value {
        json!({
            "id": id,
            "url": format!("https://downloads.example/{id}"),
            "displayName": format!("任务 {id}"),
            "state": state,
            "committedBytes": committed,
            "totalBytes": total,
            "bytesPerSecond": bps,
            "attempt": 1
        })
    }

    fn service() -> CatalogService {
        CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "browser.download.list" => json!({
                    "ok": true,
                    "error": null,
                    "result": {
                        "total": 2,
                        "tasks": [
                            row_json("d1", "downloading", 50, 100, 5120.0),
                            row_json("s1", "succeeded", 10, 10, 0.0)
                        ]
                    }
                })
                .to_string(),
                "browser.download.pause" => json!({
                    "ok": true,
                    "error": null,
                    "result": row_json("d1", "paused", 50, 100, 0.0)
                })
                .to_string(),
                "browser.download.forget" => json!({
                    "ok": true,
                    "error": null,
                    "result": { "removed": 1 }
                })
                .to_string(),
                other => panic!("unexpected method {other}"),
            }
        })
    }

    fn settle(ui: &mut DownloadManagerUi) {
        for _ in 0..2000 {
            ui.poll(Duration::ZERO);
            if ui.pending_refresh.is_none() && ui.pending_actions.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("download worker did not settle");
    }

    fn page_view(ui: &mut DownloadManagerUi) -> View {
        let theme = Theme::new(rustui::material::ThemeConfig::default());
        ui.view(1000.0, 700.0, &theme, &mut CpuRenderer::new())
    }

    fn contains_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| contains_key(child, key))
    }

    fn contains_text(view: &View, text: &str) -> bool {
        matches!(&view.widget, Widget::Text { text: value, .. } if value == text)
            || view.children.iter().any(|child| contains_text(child, text))
    }

    #[test]
    fn download_page_uses_real_queue_rows_and_transitions() {
        let mut ui = DownloadManagerUi::new(service());
        ui.activate();
        settle(&mut ui);
        let view = page_view(&mut ui);
        for key in [
            "downloads-page",
            "downloads-scroll",
            "downloads-task-d1",
            "downloads-pause-d1",
            "downloads-cancel-d1",
            "downloads-task-s1",
            "downloads-forget-s1",
        ] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(contains_text(&view, "下载中 · 50% · 50 B / 100 B · 5 KB/s"));
        assert!(contains_text(&view, "已完成 · 100% · 10 B / 10 B"));

        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "downloads-pause-d1".into()
            }),
            DownloadsOutcome::Changed
        ));
        settle(&mut ui);
        let paused = page_view(&mut ui);
        assert!(contains_key(&paused, "downloads-resume-d1"));
        assert!(!contains_key(&paused, "downloads-pause-d1"));

        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: "downloads-forget-s1".into()
            }),
            DownloadsOutcome::Changed
        ));
        settle(&mut ui);
        let removed = page_view(&mut ui);
        assert!(!contains_key(&removed, "downloads-task-s1"));
        assert!(contains_key(&removed, "downloads-task-d1"));
    }

    #[test]
    fn empty_queue_renders_shared_empty_state_and_back_closes() {
        let service = CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            assert_eq!(request["method"], "browser.download.list");
            json!({
                "ok": true,
                "error": null,
                "result": { "total": 0, "tasks": [] }
            })
            .to_string()
        });
        let mut ui = DownloadManagerUi::new(service);
        ui.activate();
        settle(&mut ui);
        let view = page_view(&mut ui);
        assert!(contains_key(&view, "downloads-empty"));
        assert!(contains_text(&view, "还没有下载"));
        assert!(matches!(
            ui.handle_command(&Command::Back),
            DownloadsOutcome::Close
        ));
    }
}
