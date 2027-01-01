//! Flutter `PackageHistoryPage` rendered with shared FlutterDesign components.

use rustui::{
    core::{
        ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::TextOverflow,
    },
    flutterdesign::settings::AppPageHeader,
    material::{Theme, measure_styled},
    render::CpuRenderer,
};

use crate::game_launcher_layout::{
    GameLauncherStateView, adaptive_horizontal_padding, adaptive_vertical_padding,
};

const PAGE_MAX_WIDTH: f32 = 960.0;
const HEADER_KEY: &str = "package-history.header";
const BACK_KEY: &str = "package-history.header.back";

pub enum PackageHistoryOutcome {
    Unchanged,
    Changed,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageTaskStatus {
    Queued,
    Running,
    Requested,
    Succeeded,
    Failed,
}

impl PackageTaskStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "排队",
            Self::Running => "进行中",
            Self::Requested => "已生成请求",
            Self::Succeeded => "已完成",
            Self::Failed => "失败",
        }
    }

    const fn icon(self) -> MaterialIcon {
        match self {
            Self::Queued => MaterialIcon::Schedule,
            Self::Running => MaterialIcon::Sync,
            Self::Requested => MaterialIcon::DescriptionOutlined,
            Self::Succeeded => MaterialIcon::CheckCircle,
            Self::Failed => MaterialIcon::Error,
        }
    }

    const fn color(self) -> ColorRole {
        match self {
            Self::Queued => ColorRole::OnSurfaceVariant,
            Self::Running => ColorRole::Primary,
            Self::Requested => ColorRole::Tertiary,
            Self::Succeeded => ColorRole::Tertiary,
            Self::Failed => ColorRole::Error,
        }
    }

    const fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackageTask {
    pub id: u64,
    pub title: String,
    pub status: PackageTaskStatus,
    pub progress: Option<f32>,
    pub detail: String,
}

pub struct PackageHistoryUi {
    tasks: Vec<PackageTask>,
}

impl PackageHistoryUi {
    pub fn new() -> Self {
        Self { tasks: Vec::new() }
    }

    pub fn with_tasks(tasks: Vec<PackageTask>) -> Self {
        Self { tasks }
    }

    pub fn handle_command(&self, command: &Command) -> PackageHistoryOutcome {
        match command {
            Command::Back => PackageHistoryOutcome::Close,
            Command::Click { key } if key == BACK_KEY => PackageHistoryOutcome::Close,
            _ => PackageHistoryOutcome::Unchanged,
        }
    }

    pub fn view(&self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let header = AppPageHeader::new("打包记录").view(
            HEADER_KEY,
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            0.0,
            true,
        );
        let page_width = width.min(PAGE_MAX_WIDTH);
        let horizontal = adaptive_horizontal_padding(width);
        let vertical = adaptive_vertical_padding(width);
        let inner_width = (page_width - horizontal * 2.0).max(1.0);
        let side = (width - inner_width) * 0.5;
        let body = if self.tasks.is_empty() {
            let header_height = if crate::game_launcher_layout::DESKTOP_LAYOUT {
                8.0 + theme.text_dp(24.0).max(32.0)
            } else {
                34.0 + theme.text_dp(36.0).max(48.0)
            };
            let remaining = (height - header_height - vertical - 32.0).max(220.0);
            GameLauncherStateView::new(
                "package-history-empty",
                MaterialIcon::Inventory2Outlined,
                "暂无打包记录",
                "打包任务开始后，会在这里持续显示进度、结果与失败原因。",
            )
            .semantic_label("打包记录为空")
            .view(inner_width, remaining, theme, font)
        } else {
            task_list(&self.tasks, inner_width, theme, font)
        };
        let content = View::group(
            "package-history.content",
            [
                spacer("package-history.top", inner_width, vertical),
                body,
                spacer("package-history.bottom", inner_width, 32.0),
            ],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            gap: 0.0,
            ..Layout::default()
        });
        let centered = View::group(
            "package-history.centered",
            [
                spacer("package-history.side-start", side, 0.0),
                content,
                spacer("package-history.side-end", side, 0.0),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            ..Layout::default()
        });
        let scroll = View::new("package-history.scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([centered]);
        View::new(
            "package-history.surface",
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
        .with_children([header, scroll])
    }
}

fn task_list(tasks: &[PackageTask], width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let mut children = Vec::new();
    for (index, task) in tasks.iter().enumerate() {
        if index > 0 {
            children.push(
                View::new(format!("package-history-divider-{index}"), Widget::Divider).with_layout(
                    Layout {
                        width: Some(width),
                        height: Some(1.0),
                        ..Layout::default()
                    },
                ),
            );
        }
        children.push(task_row(task, width, theme, font));
    }
    View::group("package-history-list", children).with_layout(Layout {
        width: Some(width),
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn task_row(task: &PackageTask, width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let status_width = 26.0
        + measure_styled(
            font,
            theme,
            task.status.label(),
            14.0,
            None,
            Some(TextFormat {
                weight: 500.0,
                ..Default::default()
            }),
        )
        .width
        .ceil();
    let narrow = width < 600.0;
    let summary = if narrow {
        let top = View::group(
            format!("package-history-{}-top", task.id),
            [
                task_title(task, (width - 12.0 - status_width).max(1.0)),
                task_status(task, status_width),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 12.0,
            ..Layout::default()
        });
        View::group(
            format!("package-history-{}-summary", task.id),
            [top, task_detail(task, width, theme, font)],
        )
        .with_layout(Layout {
            gap: 8.0,
            stretch_children: true,
            ..Layout::default()
        })
    } else {
        let fixed = (width - 48.0 - status_width).max(1.0);
        View::group(
            format!("package-history-{}-summary", task.id),
            [
                task_title(task, fixed * 5.0 / 9.0),
                task_detail(task, fixed * 4.0 / 9.0, theme, font),
                task_status(task, status_width),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 24.0,
            ..Layout::default()
        })
    };
    let mut children = vec![
        spacer(
            &format!("package-history-{}-padding-top", task.id),
            width,
            12.0,
        ),
        summary,
    ];
    if task.status.active() {
        children.push(spacer(
            &format!("package-history-{}-gap-progress", task.id),
            width,
            8.0,
        ));
        children.push(
            View::new(
                format!("package-history-{}-progress", task.id),
                Widget::ProgressBar {
                    label: format!("{} 打包进度", task.title),
                    value: task.progress.map(|value| value.clamp(0.0, 1.0)),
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
    children.push(spacer(
        &format!("package-history-{}-padding-bottom", task.id),
        width,
        12.0,
    ));
    View::group(
        format!("package-history-row-{}", task.id),
        children.into_iter().map(View::with_semantics_excluded),
    )
    .with_semantic_role(rustui::core::Role::Status)
    .with_semantic_value(task_semantics(task))
    .with_layout(Layout {
        width: Some(width),
        gap: 0.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn task_title(task: &PackageTask, width: f32) -> View {
    View::group(
        format!("package-history-{}-title-slot", task.id),
        [View::new(
            format!("package-history-{}-title", task.id),
            Widget::Text {
                text: task.title.clone(),
                size: 14.0,
                color: ColorRole::OnSurface,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 500.0,
            line_height: Some(20.0 / 14.0),
            overflow: TextOverflow::Ellipsis,
            ..TextFormat::default()
        })],
    )
    .with_layout(Layout {
        width: Some(width),
        stretch_children: true,
        ..Layout::default()
    })
}

fn task_detail(task: &PackageTask, width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let format = TextFormat {
        line_height: Some(16.0 / 12.0),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..TextFormat::default()
    };
    // RustUI's Ellipsis mode is single-line. Fit the two-line Flutter summary
    // with the same shaping and scale used by the renderer.
    let mut height =
        |text: &str| measure_styled(font, theme, text, 12.0, Some(width), Some(format)).height;
    let limit = 2.0 * height("文");
    let detail = if height(&task.detail) > limit {
        let boundaries: Vec<_> = task.detail.char_indices().map(|(i, _)| i).collect();
        let end =
            boundaries.partition_point(|&i| height(&format!("{}…", &task.detail[..i])) <= limit);
        format!("{}…", &task.detail[..boundaries[end.saturating_sub(1)]])
    } else {
        task.detail.clone()
    };
    View::new(
        format!("package-history-{}-detail", task.id),
        Widget::Text {
            text: detail,
            size: 12.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
    .with_text_format(format)
    .with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
}

fn task_status(task: &PackageTask, width: f32) -> View {
    let status = task.status;
    let color = status.color();
    View::group(
        format!("package-history-status-{}", task.id),
        [
            View::new(
                format!("package-history-status-icon-{}", task.id),
                Widget::Icon {
                    icon: status.icon(),
                    size: 18.0,
                    color,
                },
            ),
            View::new(
                format!("package-history-status-label-{}", task.id),
                Widget::Text {
                    text: status.label().into(),
                    size: 14.0,
                    color,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                ..TextFormat::default()
            }),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        gap: 8.0,
        ..Layout::default()
    })
}

fn task_semantics(task: &PackageTask) -> String {
    let mut label = format!("{}，{}，{}", task.title, task.status.label(), task.detail);
    if let Some(value) = task.progress {
        let percent = (value.clamp(0.0, 1.0) * 100.0).round();
        label.push_str(&format!("，进度 {percent}%"));
    }
    label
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::core::{Size, UiTree};
    use rustui::material::ThemeConfig;

    fn page_view(ui: &PackageHistoryUi, width: f32, height: f32) -> View {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        ui.view(width, height, &theme, &mut font)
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

    #[test]
    fn empty_page_uses_shared_page_header_and_empty_state() {
        let ui = PackageHistoryUi::new();
        let snapshot = snapshot(page_view(&ui, 960.0, 700.0), 960.0, 700.0);
        let labels: Vec<_> = snapshot
            .semantic_nodes()
            .filter(|node| node.key.starts_with("package-history-empty"))
            .map(|node| (node.role, node.semantic_value.as_deref()))
            .collect();
        assert_eq!(labels, [(rustui::core::Role::Region, Some("打包记录为空"))]);
        for key in [
            "package-history.header.title",
            "package-history.header.back",
            "package-history-empty.title.text",
            "package-history-empty.description.text",
        ] {
            assert!(snapshot.nodes.iter().any(|node| node.key == key), "{key}");
        }
    }

    #[test]
    fn rows_preserve_source_status_progress_and_narrow_layout() {
        let tasks = vec![
            PackageTask {
                id: 1,
                title: "KRKR 直装包".into(),
                status: PackageTaskStatus::Running,
                progress: Some(0.42),
                detail: "正在复制游戏资源".into(),
            },
            PackageTask {
                id: 2,
                title: "失败任务".into(),
                status: PackageTaskStatus::Failed,
                progress: None,
                detail: "打包器返回错误".into(),
            },
        ];
        let ui = PackageHistoryUi::with_tasks(tasks);
        let wide = snapshot(page_view(&ui, 960.0, 700.0), 960.0, 700.0);
        let native = rustui::native::semantics(&wide).unwrap();
        let announcements: Vec<_> = native
            .nodes
            .iter()
            .filter(|node| node.role == rustui::platform::SemanticRole::Status)
            .map(|node| node.name.as_str())
            .collect();
        assert_eq!(
            announcements,
            [
                "KRKR 直装包，进行中，正在复制游戏资源，进度 42%",
                "失败任务，失败，打包器返回错误",
            ]
        );
        assert!(
            wide.nodes
                .iter()
                .any(|node| node.key == "package-history-1-progress")
        );
        assert!(
            !wide
                .nodes
                .iter()
                .any(|node| node.key == "package-history-2-progress")
        );
        let narrow = snapshot(page_view(&ui, 520.0, 700.0), 520.0, 700.0);
        assert!(
            narrow
                .nodes
                .iter()
                .any(|node| node.key == "package-history-1-top")
        );
    }

    #[test]
    fn back_requests_close_route() {
        let ui = PackageHistoryUi::new();
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: BACK_KEY.into()
            }),
            PackageHistoryOutcome::Close
        ));
        assert!(matches!(
            ui.handle_command(&Command::Back),
            PackageHistoryOutcome::Close
        ));
    }
}
