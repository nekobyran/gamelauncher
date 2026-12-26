//! Flutter `PcEngineFileManagerPage` using shared FlutterDesign controls.

use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use rustui::{
    core::{
        AbsolutePosition, ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size,
        Snapshot,
        TextFormat, View, Widget,
        model::{HitTargetStyle, PhysicalShadow, TextOverflow},
    },
    flutterdesign::{
        action_menu::{
            AppActionMenuEntry, AppActionMenuEvent, AppActionMenuItem, AppAdaptiveActionMenu,
            AppMenuPlatform, AppMenuTrigger,
        },
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
            show_app_material_dialog_with_motion,
        },
        feedback::AppEmptyState,
        settings::AppPageHeader,
        settings_tiles::AppSettingsTile,
    },
    material::{
        AppButtonSize, AppExpressiveButton, AppFabSize, AppFabVariant, AppFloatingActionButton,
        Theme, measure_styled,
    },
    render::{CpuRenderer, Rect, Size as DrawSize},
};

use crate::pc_engine_file_service::{
    PcEngineFileEntry, PcEngineFileOperationResult, PcEngineFileService,
};

const HEADER_KEY: &str = "pc-files-header";
const PAGE_MAX_WIDTH: f32 = 960.0;
const MENU_BASE: &str = "pc-files-action-menu";
const DIALOG_BASE: &str = "pc-files-dialog";
const DIALOG_INPUT: &str = "pc-files-dialog/input";
const MESSAGE_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcEngineFilesOutcome {
    Unchanged,
    Changed,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferKind {
    Copy,
    Move,
}

#[derive(Clone)]
enum DialogKind {
    CreateDirectory {
        draft: String,
        error: Option<String>,
    },
    Rename {
        entry: PcEngineFileEntry,
        draft: String,
        error: Option<String>,
    },
    ConfirmDelete {
        entry: PcEngineFileEntry,
    },
    PickDirectory {
        action: TransferKind,
        source: PcEngineFileEntry,
        current: String,
        entries: Vec<PcEngineFileEntry>,
        error: Option<String>,
    },
}

struct OperationReply {
    success: &'static str,
    result: Result<PcEngineFileOperationResult, String>,
}

pub struct PcEngineFileManagerUi {
    service: PcEngineFileService,
    relative_path: String,
    entries: Vec<PcEngineFileEntry>,
    error: Option<String>,
    message: Option<String>,
    message_remaining: Duration,
    operation_receiver: Option<Receiver<OperationReply>>,
    dialog: Option<AppMaterialDialogModal>,
    dialog_kind: Option<DialogKind>,
    menu: AppAdaptiveActionMenu,
    menu_target: Option<PcEngineFileEntry>,
    menu_trigger: Rect,
    row_triggers: HashMap<usize, Rect>,
}

impl PcEngineFileManagerUi {
    pub fn new(service: PcEngineFileService) -> Self {
        let mut ui = Self {
            service,
            relative_path: String::new(),
            entries: Vec::new(),
            error: None,
            message: None,
            message_remaining: Duration::ZERO,
            operation_receiver: None,
            dialog: None,
            dialog_kind: None,
            menu: AppAdaptiveActionMenu::new(Vec::new(), AppMenuPlatform::Windows),
            menu_target: None,
            menu_trigger: Rect::new(0.0, 0.0, 0.0, 0.0),
            row_triggers: HashMap::new(),
        };
        ui.refresh();
        ui
    }

    pub fn is_busy(&self) -> bool {
        self.operation_receiver.is_some() || self.is_animating() || self.menu.is_visible()
    }

    pub fn is_animating(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(AppMaterialDialogModal::is_animating)
            || self.menu.needs_animation()
            || !self.message_remaining.is_zero()
    }

    pub fn poll(&mut self) -> bool {
        let reply = match self.operation_receiver.as_ref() {
            Some(receiver) => match receiver.try_recv() {
                Ok(reply) => Some(reply),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.operation_receiver = None;
                    self.message = Some("文件操作线程已结束，但没有返回结果".into());
                    self.message_remaining = MESSAGE_DURATION;
                    self.refresh();
                    return true;
                }
            },
            None => None,
        };
        let Some(reply) = reply else {
            return false;
        };
        self.operation_receiver = None;
        match reply.result {
            Ok(result) => {
                self.message = Some(format!(
                    "{} · {} 个条目",
                    reply.success, result.changed_entries
                ));
            }
            Err(error) => self.message = Some(format!("文件操作失败：{error}")),
        }
        self.message_remaining = MESSAGE_DURATION;
        self.refresh();
        true
    }

    pub fn advance(
        &mut self,
        elapsed: Duration,
        wall_elapsed: Duration,
        reduce_motion: bool,
    ) -> bool {
        let mut message_expired = false;
        if !self.message_remaining.is_zero() {
            self.message_remaining = self.message_remaining.saturating_sub(wall_elapsed);
            if self.message_remaining.is_zero() {
                self.message = None;
                message_expired = true;
            }
        }
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        let mut closed = false;
        if let Some(dialog) = &mut self.dialog {
            dialog.reduce_motion = reduce_motion;
            closed = dialog
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if closed {
            self.dialog = None;
            self.dialog_kind = None;
        }
        let menu_was_visible = self.menu.is_visible();
        self.menu.advance(elapsed, reduce_motion);
        let menu_closed = menu_was_visible && !self.menu.is_visible();
        closed || menu_closed || message_expired || self.is_animating()
    }

    pub fn update(
        &mut self,
        command: &Command,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> PcEngineFilesOutcome {
        if self.dialog.is_some() {
            return self.update_dialog(command);
        }
        if self.menu.is_visible() {
            let event = self
                .menu
                .handle_command(MENU_BASE, command, reduce_motion);
            let changed = self.handle_menu_event(event, reduce_motion);
            if changed
                || self.menu.is_open()
                || matches!(command, Command::Click { .. } | Command::Back)
            {
                return PcEngineFilesOutcome::Changed;
            }
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "pc-files-header.back")
        {
            return PcEngineFilesOutcome::Back;
        }
        let Command::Click { key } = command else {
            return PcEngineFilesOutcome::Unchanged;
        };
        if self.operation_receiver.is_some() {
            return PcEngineFilesOutcome::Unchanged;
        }
        if key == "pc-files-refresh" || key == "pc-files-retry" {
            self.refresh();
            return PcEngineFilesOutcome::Changed;
        }
        if key == "pc-files-create-dir" {
            self.open_dialog(
                DialogKind::CreateDirectory {
                    draft: String::new(),
                    error: None,
                },
                "pc-files-create-dir",
                reduce_motion,
                dialog_motion,
            );
            return PcEngineFilesOutcome::Changed;
        }
        if key == "pc-files-up" {
            if !self.relative_path.is_empty() {
                self.relative_path = self
                    .relative_path
                    .rsplit_once('/')
                    .map(|(parent, _)| parent.to_owned())
                    .unwrap_or_default();
                self.refresh();
            }
            return PcEngineFilesOutcome::Changed;
        }
        if let Some(index) = key
            .strip_prefix("pc-files-row-")
            .or_else(|| key.strip_prefix("pc-files-open-"))
            .and_then(|value| value.parse::<usize>().ok())
            && let Some(entry) = self.entries.get(index)
            && entry.is_directory
        {
            self.relative_path = entry.relative_path.clone();
            self.refresh();
            return PcEngineFilesOutcome::Changed;
        }
        if let Some(index) = key
            .strip_prefix("pc-files-menu-")
            .and_then(|value| value.parse::<usize>().ok())
            && let Some(entry) = self.entries.get(index).cloned()
        {
            self.open_entry_menu(index, &entry, reduce_motion);
            return PcEngineFilesOutcome::Changed;
        }
        PcEngineFilesOutcome::Unchanged
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        let mut changed = false;
        for (index, _) in self.entries.iter().enumerate() {
            let key = format!("pc-files-menu-{index}");
            let Some(node) = snapshot.nodes.iter().find(|node| node.key == key) else {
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
            let previous = self.row_triggers.get(&index).copied();
            if previous.is_none_or(|previous| {
                (previous.x0 - next.x0).abs() > 0.25
                    || (previous.y0 - next.y0).abs() > 0.25
                    || (previous.width() - next.width()).abs() > 0.25
                    || (previous.height() - next.height()).abs() > 0.25
            }) {
                self.row_triggers.insert(index, next);
                changed = true;
            }
        }
        changed
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        _theme: &Theme,
        _font: &mut CpuRenderer,
        _reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let busy = self.operation_receiver.is_some();
        let mut header = AppPageHeader::new("Wine 容器文件");
        header.actions = vec![icon_action(
            "pc-files-refresh",
            "刷新",
            MaterialIcon::RefreshRounded,
            busy,
        )];
        let header = header.view(HEADER_KEY, true, 0.0, true);

        let horizontal_padding = if width < 600.0 {
            16.0
        } else if width < 840.0 {
            24.0
        } else if width < 1200.0 {
            32.0
        } else {
            40.0
        };
        let vertical_padding = if width < 840.0 { 16.0 } else { 24.0 };
        let side = ((width - PAGE_MAX_WIDTH).max(0.0) * 0.5) + horizontal_padding;
        let content_width = (width - side * 2.0).max(1.0);
        let prefix = if self.relative_path.is_empty() {
            "prefix/".to_owned()
        } else {
            format!("prefix/{}/", self.relative_path)
        };
        let path_labels = View::group(
            "pc-files-path-labels",
            [
                text(
                    "pc-files-path",
                    &prefix,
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
                })
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
                text(
                    "pc-files-safety",
                    "所有操作限制在当前 Wine 容器根目录内，不覆盖同名文件",
                    12.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                )
                .with_text_format(TextFormat {
                    line_height: Some(18.0 / 12.0),
                    platform_even_leading: true,
                    overflow: TextOverflow::Wrap,
                    ..TextFormat::default()
                }),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            gap: 2.0,
            ..Layout::default()
        });
        let path_row = View::group(
            "pc-files-path-row",
            [
                icon_action(
                    "pc-files-up",
                    "上一级",
                    MaterialIcon::ArrowUpwardRounded,
                    self.relative_path.is_empty() || busy,
                ),
                path_labels,
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 12.0,
            padding: 12.0,
            ..Layout::default()
        });
        let breadcrumb = View::new(
            "pc-files-breadcrumb",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 12.0,
            },
        )
        .with_layout(Layout {
            width: Some(content_width),
            ..Layout::default()
        })
        .with_children([path_row]);

        let mut column_children = vec![
            spacer("pc-files-top-padding", 0.0, vertical_padding),
            breadcrumb,
        ];
        if busy {
            column_children.push(spacer("pc-files-progress-gap", 0.0, 8.0));
            column_children.push(
                View::new(
                    "pc-files-busy-progress",
                    Widget::ProgressBar {
                        label: "正在执行容器文件操作".into(),
                        value: None,
                        track: ColorRole::SurfaceContainerHighest,
                        thickness: 4.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(content_width),
                    height: Some(4.0),
                    ..Layout::default()
                }),
            );
        }
        column_children.push(spacer("pc-files-body-gap", 0.0, 12.0));
        column_children.push(if let Some(error) = &self.error {
            View::group(
                "pc-files-state",
                [AppEmptyState::new("无法读取 Wine 容器", error.clone())
                    .icon(MaterialIcon::FolderOutlined)
                    .action(
                        AppExpressiveButton::new("重试", ButtonStyle::Filled)
                            .icon(MaterialIcon::RefreshRounded)
                            .disabled(busy)
                            .view("pc-files-retry"),
                    )
                    .view("pc-files-error")],
            )
            .with_layout(Layout {
                width: Some(content_width),
                grow: 1.0,
                ..Layout::default()
            })
        } else if self.entries.is_empty() {
            View::group(
                "pc-files-state",
                [AppEmptyState::new(
                    "此目录为空",
                    "可使用“新建目录”整理容器文件，所有操作都限制在当前 Wine prefix 内。",
                )
                .icon(MaterialIcon::FolderOpenRounded)
                .view("pc-files-empty")],
            )
            .with_layout(Layout {
                width: Some(content_width),
                grow: 1.0,
                ..Layout::default()
            })
        } else {
            self.entries_view(content_width, busy)
        });
        column_children.push(spacer(
            "pc-files-bottom-padding",
            0.0,
            vertical_padding,
        ));
        let column = View::group("pc-files-column", column_children).with_layout(Layout {
            width: Some(content_width),
            grow: 1.0,
            ..Layout::default()
        });
        let body = View::group(
            "pc-files-body",
            [
                spacer("pc-files-side-start", side, 0.0),
                column,
                spacer("pc-files-side-end", side, 0.0),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            direction: Direction::Row,
            stretch_children: true,
            ..Layout::default()
        });
        let surface = View::new(
            "pc-files-surface",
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
        .with_children([header, body]);

        let fab_width = 148.0_f32;
        let fab_height = 56.0_f32;
        let mut fab_spec = AppFloatingActionButton::new(
            "新建目录",
            MaterialIcon::CreateNewFolderOutlined,
        )
        .variant(AppFabVariant::Primary)
        .size(AppFabSize::Extended);
        fab_spec.disabled = busy;
        let mut fab = fab_spec.view("pc-files-create-dir");
        fab.layout.width = Some(fab_width);
        fab.layout.height = Some(fab_height);
        fab.layout.absolute = Some(AbsolutePosition {
            left: (width - 16.0 - fab_width).max(16.0),
            top: (height - 16.0 - fab_height).max(16.0),
        });
        let base = View::group("pc-files-root", [surface, fab]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        });
        base
    }
    fn entries_view(&self, width: f32, busy: bool) -> View {
        let mut rows = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            if index > 0 {
                rows.push(
                    View::group(
                        format!("pc-files-divider-{index}"),
                        [
                            spacer(&format!("pc-files-divider-{index}.indent"), 56.0, 0.0),
                            View::new(
                                format!("pc-files-divider-{index}.line"),
                                Widget::Divider,
                            )
                            .with_layout(Layout {
                                grow: 1.0,
                                height: Some(1.0),
                                ..Layout::default()
                            }),
                        ],
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        direction: Direction::Row,
                        ..Layout::default()
                    }),
                );
            }
            rows.push(self.entry_row(index, entry, width, busy));
        }
        rows.push(spacer("pc-files-list-bottom", 0.0, 96.0));
        let list = View::group("pc-files-list", rows)
            .with_layout(Layout {
                width: Some(width),
                gap: 0.0,
                stretch_children: true,
                ..Layout::default()
            })
            .with_semantic_value(format!("容器文件列表，共 {} 个条目", self.entries.len()));
        View::new("pc-files-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([list])
    }

    fn entry_row(
        &self,
        index: usize,
        entry: &PcEngineFileEntry,
        width: f32,
        busy: bool,
    ) -> View {
        let subtitle = if entry.is_directory {
            format!("目录 · {}", format_time(&entry.modified_at))
        } else {
            format!(
                "{} · {}",
                format_bytes(entry.size_bytes),
                format_time(&entry.modified_at)
            )
        };
        let row_key = format!("pc-files-row-{index}");
        let menu_key = format!("pc-files-menu-{index}");
        let mut row = AppSettingsTile::new(entry.name.clone())
            .subtitle(subtitle)
            .icon(if entry.is_directory {
                MaterialIcon::FolderOutlined
            } else {
                MaterialIcon::InsertDriveFileOutlined
            })
            .open(&row_key, "文件操作");
        let _ = row.children.pop();
        row.children.push(more_action(&menu_key, "文件操作", busy));
        row.layout.width = Some(width);
        if entry.is_directory && !busy {
            row.widget = Widget::HitTarget {
                label: format!("打开 {}", entry.name),
            };
            row.hit_target_style = Some(
                HitTargetStyle::new(ColorRole::OnSurface, 12.0, 0.08, 0.10, 0.10)
                    .with_keyboard_focus_only(),
            );
            row.animated_button_hover = true;
        }
        row
    }

    pub fn mount_overlays(
        &mut self,
        mut host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        if let Some(message) = &self.message {
            let width = width.max(1.0);
            let height = height.max(1.0);
            let toast_width = (width - 32.0).clamp(240.0, 480.0);
            let mut toast = message_banner("pc-files-message", message, toast_width);
            toast.layout.absolute = Some(AbsolutePosition {
                left: ((width - toast_width) * 0.5).max(0.0),
                top: (height - 72.0).max(16.0),
            });
            host = View::group("pc-files-message-layer", [host, toast]).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            });
        }
        if let Some(dialog) = self.dialog.as_ref() {
            return self.mount_dialog(dialog, host, width, height, theme, font);
        }
        if self.menu.is_visible() {
            let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
            let text_scale = f64::from(theme.config.text_scale);
            let geometry = {
                let mut measure = |value: &str, size: f32| {
                    let measured = measure_styled(font, theme, value, size, None, None);
                    DrawSize::new(f64::from(measured.width), f64::from(measured.height))
                };
                self.menu.geometry(
                    self.menu_trigger,
                    viewport,
                    Default::default(),
                    true,
                    text_scale,
                    &mut measure,
                )
            };
            let overlay = {
                let mut measure = |value: &str, size: f32| {
                    let measured = measure_styled(font, theme, value, size, None, None);
                    DrawSize::new(f64::from(measured.width), f64::from(measured.height))
                };
                self.menu
                    .overlay_view(MENU_BASE, viewport, &geometry, &mut measure)
            };
            if let Some(overlay) = overlay {
                return View::group("pc-files-menu-root", [host, overlay]).with_layout(Layout {
                    width: Some(width),
                    height: Some(height),
                    ..Layout::default()
                });
            }
        }
        host
    }
    fn mount_dialog(
        &self,
        modal: &AppMaterialDialogModal,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(kind) = self.dialog_kind.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let desired_width = if matches!(kind, DialogKind::PickDirectory { .. }) {
            508.0
        } else {
            420.0
        };
        let Some(probe) = modal.geometry_at_width(
            viewport,
            DrawSize::new(desired_width, 0.0),
            f64::from(width),
        ) else {
            return host;
        };
        let content_width = (probe.body.width() - 48.0).max(240.0) as f32;
        let action_width = |caption: &str, style: ButtonStyle, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            let label = measure_styled(font, theme, caption, 14.0, None, Some(format)).width;
            let horizontal = if style == ButtonStyle::Text { 24.0 } else { 48.0 };
            (label + horizontal).max(64.0)
        };
        let cancel_width = action_width("取消", ButtonStyle::Text, font);
        let (title, confirm_label, confirm_style, content_height, content) = match kind {
            DialogKind::CreateDirectory { draft, error } => (
                "新建目录".to_owned(),
                "创建",
                ButtonStyle::Filled,
                92.0,
                name_dialog_content("名称", draft, error.as_deref(), content_width),
            ),
            DialogKind::Rename { draft, error, .. } => (
                "重命名".to_owned(),
                "保存",
                ButtonStyle::Filled,
                92.0,
                name_dialog_content("名称", draft, error.as_deref(), content_width),
            ),
            DialogKind::ConfirmDelete { entry } => (
                format!("删除“{}”？", entry.name),
                "删除",
                ButtonStyle::Filled,
                72.0,
                confirm_delete_content(entry, content_width),
            ),
            DialogKind::PickDirectory {
                current,
                entries,
                error,
                ..
            } => (
                "选择容器内目标目录".to_owned(),
                "选择此目录",
                ButtonStyle::Filled,
                380.0,
                picker_content(current, entries, error.as_deref(), content_width),
            ),
        };
        let confirm_width = action_width(confirm_label, confirm_style, font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    &format!("{DIALOG_BASE}/cancel"),
                    "取消",
                    ButtonStyle::Text,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    &format!("{DIALOG_BASE}/confirm"),
                    confirm_label,
                    confirm_style,
                    confirm_width,
                ),
                width: confirm_width,
            },
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height,
            actions_height: 48.0,
        };
        let intrinsic = DrawSize::new(
            desired_width,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let dialog = AppMaterialDialog {
            semantic_title: title.clone(),
            ..AppMaterialDialog::default()
        };
        let title_view = text(
            &format!("{DIALOG_BASE}/title"),
            &title,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(TextFormat {
            weight: 500.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
        });
        let child = dialog.view(
            DIALOG_BASE,
            Size::new(
                snapshot.body.width() as f32,
                snapshot.body.height() as f32,
            ),
            metrics,
            None,
            title_view,
            content,
            actions,
        );
        modal.mount_at_width(
            DIALOG_BASE,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    fn refresh(&mut self) {
        match self.service.list(&self.relative_path) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
                self.row_triggers.clear();
            }
            Err(error) => {
                self.entries.clear();
                self.error = Some(error);
                self.row_triggers.clear();
            }
        }
    }

    fn open_entry_menu(
        &mut self,
        index: usize,
        entry: &PcEngineFileEntry,
        reduce_motion: bool,
    ) {
        let ids = [
            ("pc-files-action-copy", "复制到", MaterialIcon::ContentCopyRounded),
            ("pc-files-action-move", "移动到", MaterialIcon::SwapHorizRounded),
            (
                "pc-files-action-rename",
                "重命名",
                MaterialIcon::DriveFileRenameOutline,
            ),
            (
                "pc-files-action-delete",
                "删除",
                MaterialIcon::DeleteSweepOutlined,
            ),
        ];
        self.menu = AppAdaptiveActionMenu::new(
            ids.iter()
                .map(|(id, label, _)| {
                    AppActionMenuEntry::Item(AppActionMenuItem {
                        id: (*id).into(),
                        label: (*label).into(),
                        icon: None,
                        shortcut: None,
                        enabled: true,
                        destructive: *id == "pc-files-action-delete",
                    })
                })
                .collect(),
            AppMenuPlatform::Windows,
        );
        self.menu.semantic_label = Some(format!("{} 文件操作", entry.name));
        for (id, _, icon) in ids {
            self.menu.set_view_icon(id, icon);
        }
        self.menu_target = Some(entry.clone());
        self.menu_trigger = self.row_triggers.get(&index).copied().unwrap_or(Rect::new(
            0.0,
            0.0,
            0.0,
            0.0,
        ));
        self.menu.trigger(AppMenuTrigger::Keyboard, reduce_motion);
    }

    fn handle_menu_event(
        &mut self,
        event: Option<AppActionMenuEvent>,
        reduce_motion: bool,
    ) -> bool {
        match event {
            Some(AppActionMenuEvent::Selected(id)) => {
                let Some(entry) = self.menu_target.clone() else {
                    return false;
                };
                if id == "pc-files-action-copy" {
                    self.open_directory_picker(TransferKind::Copy, entry, reduce_motion);
                    true
                } else if id == "pc-files-action-move" {
                    self.open_directory_picker(TransferKind::Move, entry, reduce_motion);
                    true
                } else if id == "pc-files-action-rename" {
                    let draft = entry.name.clone();
                    self.open_dialog(
                        DialogKind::Rename {
                            entry,
                            draft,
                            error: None,
                        },
                        "pc-files-action-rename",
                        reduce_motion,
                        AppMaterialDialogMotion::Spatial,
                    );
                    true
                } else if id == "pc-files-action-delete" {
                    self.open_dialog(
                        DialogKind::ConfirmDelete { entry },
                        "pc-files-action-delete",
                        reduce_motion,
                        AppMaterialDialogMotion::Spatial,
                    );
                    true
                } else {
                    false
                }
            }
            Some(AppActionMenuEvent::Closed) => {
                if !self.menu.is_visible() {
                    self.menu_target = None;
                }
                true
            }
            Some(
                AppActionMenuEvent::Opened
                | AppActionMenuEvent::SubmenuOpened
                | AppActionMenuEvent::SubmenuClosed,
            ) => true,
            None => false,
        }
    }

    fn open_directory_picker(
        &mut self,
        action: TransferKind,
        source: PcEngineFileEntry,
        reduce_motion: bool,
    ) {
        let (entries, error) = match self.service.list("") {
            Ok(entries) => (
                entries
                    .into_iter()
                    .filter(|entry| entry.is_directory)
                    .collect(),
                None,
            ),
            Err(error) => (Vec::new(), Some(error)),
        };
        self.open_dialog(
            DialogKind::PickDirectory {
                action,
                source,
                current: String::new(),
                entries,
                error,
            },
            "pc-files-pick-directory",
            reduce_motion,
            AppMaterialDialogMotion::Spatial,
        );
    }

    fn open_dialog(
        &mut self,
        kind: DialogKind,
        anchor: &str,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        let mut modal = show_app_material_dialog_with_motion(
            DialogPresentation::Desktop,
            reduce_motion,
            Some(anchor.into()),
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        self.dialog = Some(modal);
        self.dialog_kind = Some(kind);
    }

    fn dismiss_dialog(&mut self, system_back: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let events = if system_back {
            dialog.system_back()
        } else {
            dialog.dismiss()
        };
        if events.contains(&AppMaterialModalEvent::Closed) {
            self.dialog = None;
            self.dialog_kind = None;
        }
    }

    fn update_dialog(&mut self, command: &Command) -> PcEngineFilesOutcome {
        if matches!(command, Command::Back) {
            self.dismiss_dialog(true);
            return PcEngineFilesOutcome::Changed;
        }
        match command {
            Command::ChangeText { key, value } if key == DIALOG_INPUT => {
                match self.dialog_kind.as_mut() {
                    Some(DialogKind::CreateDirectory { draft, error })
                    | Some(DialogKind::Rename { draft, error, .. }) => {
                        *draft = value.clone();
                        *error = None;
                    }
                    _ => {}
                }
                PcEngineFilesOutcome::Changed
            }
            Command::Click { key } if key == &format!("{DIALOG_BASE}/cancel") => {
                self.dismiss_dialog(false);
                PcEngineFilesOutcome::Changed
            }
            Command::Click { key } if key == &format!("{DIALOG_BASE}/confirm") => {
                self.confirm_dialog();
                PcEngineFilesOutcome::Changed
            }
            Command::Click { key } if key == "pc-files-picker-up" => {
                if let Some(DialogKind::PickDirectory {
                    current,
                    entries,
                    error,
                    ..
                }) = self.dialog_kind.as_mut()
                {
                    if !current.is_empty() {
                        *current = current
                            .rsplit_once('/')
                            .map(|(parent, _)| parent.to_owned())
                            .unwrap_or_default();
                    }
                    let next = current.clone();
                    match self.service.list(&next) {
                        Ok(values) => {
                            *entries = values
                                .into_iter()
                                .filter(|entry| entry.is_directory)
                                .collect();
                            *error = None;
                        }
                        Err(caught) => {
                            entries.clear();
                            *error = Some(caught);
                        }
                    }
                }
                PcEngineFilesOutcome::Changed
            }
            Command::Click { key } if key.starts_with("pc-files-picker-dir-") => {
                let key = key.trim_end_matches(".open");
                if let Some(index) = key
                    .strip_prefix("pc-files-picker-dir-")
                    .and_then(|value| value.parse::<usize>().ok())
                    && let Some(DialogKind::PickDirectory {
                        current,
                        entries,
                        error,
                        ..
                    }) = self.dialog_kind.as_mut()
                    && let Some(entry) = entries.get(index).cloned()
                {
                    *current = entry.relative_path;
                    let next = current.clone();
                    match self.service.list(&next) {
                        Ok(values) => {
                            *entries = values
                                .into_iter()
                                .filter(|entry| entry.is_directory)
                                .collect();
                            *error = None;
                        }
                        Err(caught) => {
                            entries.clear();
                            *error = Some(caught);
                        }
                    }
                }
                PcEngineFilesOutcome::Changed
            }
            _ => PcEngineFilesOutcome::Unchanged,
        }
    }

    fn confirm_dialog(&mut self) {
        let Some(kind) = self.dialog_kind.clone() else {
            return;
        };
        match kind {
            DialogKind::CreateDirectory { draft, .. } => {
                let value = draft.trim().to_owned();
                if value.is_empty() {
                    if let Some(DialogKind::CreateDirectory { error, .. }) =
                        self.dialog_kind.as_mut()
                    {
                        *error = Some("名称不能为空".into());
                    }
                    return;
                }
                let parent = self.relative_path.clone();
                self.dismiss_dialog(false);
                self.start_operation("目录已创建", move |service| {
                    service.create_directory(&parent, &value)
                });
            }
            DialogKind::Rename { entry, draft, .. } => {
                let source = entry.relative_path.clone();
                let value = draft.trim().to_owned();
                if value.is_empty() {
                    if let Some(DialogKind::Rename { error, .. }) = self.dialog_kind.as_mut() {
                        *error = Some("名称不能为空".into());
                    }
                    return;
                }
                self.dismiss_dialog(false);
                self.start_operation("重命名完成", move |service| {
                    service.rename(&source, &value)
                });
            }
            DialogKind::ConfirmDelete { entry } => {
                let source = entry.relative_path.clone();
                self.dismiss_dialog(false);
                self.start_operation("删除完成", move |service| {
                    service.delete(&source, true)
                });
            }
            DialogKind::PickDirectory {
                action,
                source,
                current,
                ..
            } => {
                let source_path = source.relative_path.clone();
                let destination = current.clone();
                self.dismiss_dialog(false);
                self.start_operation(
                    if matches!(action, TransferKind::Copy) {
                        "复制完成"
                    } else {
                        "移动完成"
                    },
                    move |service| match action {
                        TransferKind::Copy => service.copy(&source_path, &destination, None),
                        TransferKind::Move => service.move_entry(&source_path, &destination, None),
                    },
                );
            }
        }
    }

    fn start_operation<F>(&mut self, success: &'static str, work: F)
    where
        F: FnOnce(PcEngineFileService) -> Result<PcEngineFileOperationResult, String>
            + Send
            + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let service = self.service.clone();
        let spawned = thread::Builder::new()
            .name("must-you-pc-files".into())
            .spawn(move || {
                let _ = sender.send(OperationReply {
                    success,
                    result: work(service),
                });
            });
        match spawned {
            Ok(_) => self.operation_receiver = Some(receiver),
            Err(error) => {
                self.message = Some(format!("无法启动文件操作线程：{error}"));
                self.message_remaining = MESSAGE_DURATION;
            }
        }
    }
}

fn name_dialog_content(
    label: &str,
    draft: &str,
    error: Option<&str>,
    width: f32,
) -> View {
    let mut children = vec![
        View::new(
            DIALOG_INPUT,
            Widget::Input {
                label: label.into(),
                value: draft.into(),
                hint: String::new(),
                multiline: false,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(56.0),
            ..Layout::default()
        }),
    ];
    if let Some(error) = error {
        children.push(text(
            "pc-files-dialog-error",
            error,
            12.0,
            ColorRole::Error,
            false,
        ));
    }
    View::group("pc-files-dialog-name-content", children).with_layout(Layout {
        width: Some(width),
        gap: 8.0,
        ..Layout::default()
    })
}

fn confirm_delete_content(entry: &PcEngineFileEntry, width: f32) -> View {
    text(
        "pc-files-dialog-delete-message",
        if entry.is_directory {
            "将递归删除此目录及其中全部容器文件。该操作不可撤销。"
        } else {
            "将删除此容器文件。该操作不可撤销。"
        },
        14.0,
        ColorRole::OnSurfaceVariant,
        false,
    )
    .with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
}

fn picker_content(
    current: &str,
    entries: &[PcEngineFileEntry],
    error: Option<&str>,
    width: f32,
) -> View {
    let path = if current.is_empty() {
        "prefix/".to_owned()
    } else {
        format!("prefix/{current}/")
    };
    let navigation = View::group(
        "pc-files-picker-navigation",
        [
            icon_action(
                "pc-files-picker-up",
                "上一级",
                MaterialIcon::ArrowUpwardRounded,
                current.is_empty(),
            ),
            text(
                "pc-files-picker-path",
                &path,
                14.0,
                ColorRole::OnSurface,
                false,
            )
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 12.0,
        padding: 4.0,
        ..Layout::default()
    });
    let mut list_children = Vec::new();
    if let Some(error) = error {
        list_children.push(text(
            "pc-files-picker-error",
            &format!("读取失败：{error}"),
            13.0,
            ColorRole::Error,
            false,
        ));
    } else if entries.is_empty() {
        list_children.push(text(
            "pc-files-picker-empty",
            "此目录没有子目录",
            13.0,
            ColorRole::OnSurfaceVariant,
            false,
        ));
    } else {
        for (index, entry) in entries.iter().enumerate() {
            list_children.push(picker_row(
                &format!("pc-files-picker-dir-{index}"),
                &entry.name,
            ));
        }
    }
    let list = View::new("pc-files-picker-scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(316.0),
            ..Layout::default()
        })
        .with_children([View::group("pc-files-picker-list", list_children).with_layout(
            Layout {
                width: Some(width),
                gap: 2.0,
                ..Layout::default()
            },
        )]);
    View::group("pc-files-picker-content", [navigation, list]).with_layout(Layout {
        width: Some(width),
        gap: 8.0,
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

fn dialog_action(key: &str, caption: &str, style: ButtonStyle, width: f32) -> View {
    AppExpressiveButton::new(caption, style)
        .size(AppButtonSize::Small)
        .width(width)
        .view(key)
}

fn message_banner(key: &str, message: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::InverseSurface,
            radius: 12.0,
        },
    )
    .with_physical_shadow(PhysicalShadow {
        elevation: 6.0,
        color: ColorRole::Shadow,
        alpha: 1.0,
        transparent_occluder: false,
    })
    .with_layout(Layout {
        width: Some(width),
        padding: 14.0,
        ..Layout::default()
    })
    .with_children([text(
        &format!("{key}.text"),
        message,
        14.0,
        ColorRole::InverseOnSurface,
        false,
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })])
}

fn icon_action(key: &str, tooltip: &str, icon: MaterialIcon, disabled: bool) -> View {
    let color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    View::new(
        key,
        Widget::HitTarget {
            label: tooltip.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(48.0),
        height: Some(48.0),
        padding: 12.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        24.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color,
        },
    )
    .with_semantics_excluded()])
}

fn more_action(key: &str, tooltip: &str, disabled: bool) -> View {
    let color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    let dot = |index: usize| {
        View::new(
            format!("{key}.dot.{index}"),
            Widget::Surface {
                color,
                radius: 2.0,
            },
        )
        .with_layout(Layout {
            width: Some(4.0),
            height: Some(4.0),
            ..Layout::default()
        })
        .with_semantics_excluded()
    };
    let dots = View::group(
        format!("{key}.dots"),
        [dot(0), dot(1), dot(2)],
    )
    .with_layout(Layout {
        width: Some(4.0),
        height: Some(20.0),
        gap: 4.0,
        ..Layout::default()
    })
    .with_semantics_excluded();
    let glyph = View::group(
        format!("{key}.glyph"),
        [
            spacer(&format!("{key}.glyph.start"), 10.0, 0.0),
            dots,
            spacer(&format!("{key}.glyph.end"), 10.0, 0.0),
        ],
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        direction: Direction::Row,
        ..Layout::default()
    })
    .with_semantics_excluded();
    View::new(
        key,
        Widget::HitTarget {
            label: tooltip.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(48.0),
        height: Some(48.0),
        padding: 12.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        24.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([glyph])
}

fn picker_row(key: &str, name: &str) -> View {
    let mut row = AppSettingsTile::new(name.to_owned())
        .icon(MaterialIcon::FolderOutlined)
        .open(key, "进入");
    let _ = row.children.pop();
    row.widget = Widget::HitTarget {
        label: format!("进入 {name}"),
    };
    row.hit_target_style = Some(
        HitTargetStyle::new(ColorRole::OnSurface, 12.0, 0.08, 0.10, 0.10)
            .with_keyboard_focus_only(),
    );
    row.animated_button_hover = true;
    row
}

fn spacer(key: &str, width: f32, height: f32) -> View {
    View::group(key, [])
        .with_layout(Layout {
            width: Some(width),
            height: (height > 0.0).then_some(height),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn format_time(value: &str) -> String {
    let Ok(parsed) = time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
    else {
        return "时间未知".into();
    };
    let local = parsed.to_offset(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        local.year(),
        u8::from(local.month()),
        local.day(),
        local.hour(),
        local.minute()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pc_engine_file_service::PcEngineFileService;
    use rustui::material::ThemeConfig;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::SystemTime,
    };

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn fixture(name: &str) -> (PcEngineFileManagerUi, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-pc-files-ui-{name}-{}-{nonce}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("Folder")).unwrap();
        fs::write(root.join("note.txt"), b"hello").unwrap();
        let ui = PcEngineFileManagerUi::new(PcEngineFileService::new(&root));
        (ui, root)
    }

    fn wait_poll(ui: &mut PcEngineFileManagerUi) {
        for _ in 0..200 {
            ui.poll();
            if ui.operation_receiver.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("operation did not finish");
    }

    fn has_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn renders_shared_page_rows_and_safety_copy() {
        let (mut ui, root) = fixture("render");
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(1280.0, 820.0, &theme, &mut font, true);
        for key in [
            "pc-files-header",
            "pc-files-breadcrumb",
            "pc-files-create-dir",
            "pc-files-row-0",
            "pc-files-row-1",
            "pc-files-menu-0",
        ] {
            assert!(has_key(&view, key), "missing {key}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn create_and_open_directory_commands_update_real_listing() {
        let (mut ui, root) = fixture("create");
        let mut outcome = ui.update(
            &Command::Click {
                key: "pc-files-create-dir".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(outcome, PcEngineFilesOutcome::Changed);
        assert!(ui.dialog.is_some());
        ui.update(
            &Command::ChangeText {
                key: DIALOG_INPUT.into(),
                value: "NewFolder".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        outcome = ui.update(
            &Command::Click {
                key: format!("{DIALOG_BASE}/confirm"),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(outcome, PcEngineFilesOutcome::Changed);
        wait_poll(&mut ui);
        assert!(root.join("NewFolder").is_dir());
        assert!(ui.entries.iter().any(|entry| entry.name == "NewFolder"));

        let index = ui
            .entries
            .iter()
            .position(|entry| entry.name == "Folder")
            .unwrap();
        ui.update(
            &Command::Click {
                key: format!("pc-files-row-{index}"),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.relative_path, "Folder");
        assert_eq!(ui.service.list(&ui.relative_path).unwrap().len(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_name_keeps_dialog_open_with_error() {
        let (mut ui, root) = fixture("invalid-name");
        ui.update(
            &Command::Click {
                key: "pc-files-create-dir".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.update(
            &Command::Click {
                key: format!("{DIALOG_BASE}/confirm"),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(ui.dialog.is_some());
        assert!(matches!(
            ui.dialog_kind,
            Some(DialogKind::CreateDirectory {
                error: Some(_),
                ..
            })
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mounted_dialog_reconciles_without_duplicate_route_keys() {
        let (mut ui, root) = fixture("mounted-dialog");
        ui.update(
            &Command::Click {
                key: "pc-files-create-dir".into(),
            },
            false,
            AppMaterialDialogMotion::Spatial,
        );
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let base = ui.view(1280.0, 820.0, &theme, &mut font, false);
        let mounted = ui.mount_overlays(base, 1280.0, 820.0, &theme, &mut font);
        let mut tree = rustui::core::UiTree::default();
        tree.reconcile(mounted).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn toast_remaining_time_expires_on_wall_clock_even_with_reduced_motion() {
        let (mut ui, root) = fixture("toast-expiry");
        ui.message = Some("目录已创建 · 1 个条目".into());
        ui.message_remaining = MESSAGE_DURATION;
        assert!(ui.advance(Duration::ZERO, MESSAGE_DURATION, true));
        assert!(ui.message.is_none());
        assert!(!ui.advance(Duration::ZERO, Duration::ZERO, true));
        fs::remove_dir_all(root).unwrap();
    }
}
