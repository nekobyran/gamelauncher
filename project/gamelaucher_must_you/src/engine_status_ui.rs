//! Flutter `EngineStatusDialog` host composition.
//!
//! The dialog uses the shared Material dialog, expressive actions, platform
//! probe results and a scrollable status list. Built-in engine and runtime
//! rows come from the same catalogue as Flutter; simulator readiness is a real
//! helper/manifest probe run off the UI thread.

use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use rustui::{
    core::{ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget},
    flutterdesign::controls::{
        AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
        AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
        show_app_material_dialog_with_motion,
    },
    material::{AppButtonSize, AppExpressiveButton, Theme, measure_styled},
    render::{CpuRenderer, Size as DrawSize},
};

use crate::engine_status::{
    BUILTIN_COMPATIBILITY_RUNTIMES, BUILTIN_ENGINES, ExternalAvailability,
    ExternalAvailabilityState, PROBED_EXTERNAL_LAUNCHERS, SimulatorState, SimulatorStatus,
    launch_simulator, probe_external_launcher, probe_simulator,
};

const DIALOG: &str = "engine-status-dialog";
const REFRESH: &str = "refresh-engine-status";
const CLOSE: &str = "engine-status-close";
const LAUNCH_SIMULATOR: &str = "launch-windows-android-simulator";
const SIMULATOR_ROW: &str = "windows-android-simulator-status";

pub enum EngineStatusOutcome {
    Close,
    Changed,
    Unchanged,
}

pub struct EngineStatusUi {
    modal: AppMaterialDialogModal,
    simulator: SimulatorStatus,
    sender: Sender<SimulatorStatus>,
    receiver: Receiver<SimulatorStatus>,
    pending: usize,
}

impl EngineStatusUi {
    pub fn new(
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> Self {
        let mut modal = show_app_material_dialog_with_motion(
            DialogPresentation::Desktop,
            reduce_motion,
            None,
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        let (sender, receiver) = mpsc::channel();
        let mut ui = Self {
            modal,
            simulator: SimulatorStatus::checking(),
            sender,
            receiver,
            pending: 0,
        };
        ui.begin_probe();
        ui
    }

    pub fn is_animating(&self) -> bool {
        self.modal.is_animating()
    }

    pub fn is_busy(&self) -> bool {
        self.is_animating() || self.pending > 0
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        self.modal.reduce_motion = reduce_motion;
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        self.modal.advance(elapsed.as_secs_f64());
        self.is_animating()
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            let status = match self.receiver.try_recv() {
                Ok(status) => status,
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending = self.pending.saturating_sub(1);
            self.simulator = status;
            changed = true;
        }
        changed
    }

    pub fn handle_command(&mut self, command: &Command) -> EngineStatusOutcome {
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == CLOSE)
        {
            let events = if matches!(command, Command::Back) {
                self.modal.system_back()
            } else {
                self.modal.dismiss()
            };
            if events.contains(&AppMaterialModalEvent::Closed) {
                return EngineStatusOutcome::Close;
            }
            return EngineStatusOutcome::Changed;
        }
        if matches!(command, Command::Click { key } if key == REFRESH) {
            if self.pending == 0 {
                self.simulator = SimulatorStatus::checking();
                self.begin_probe();
                return EngineStatusOutcome::Changed;
            }
            return EngineStatusOutcome::Unchanged;
        }
        if matches!(command, Command::Click { key } if key == LAUNCH_SIMULATOR)
            && self.pending == 0
            && self.simulator.can_launch()
        {
            let Some(root) = self.simulator.runtime_root.clone() else {
                return EngineStatusOutcome::Unchanged;
            };
            self.simulator = SimulatorStatus {
                state: SimulatorState::Launching,
                message: "正在启动 Android 模拟器…".into(),
                runtime_root: Some(root.clone()),
            };
            self.pending += 1;
            let sender = self.sender.clone();
            let launch_root = root.clone();
            let spawned = thread::Builder::new()
                .name("must-you-simulator-launch".into())
                .spawn(move || {
                    let _ = sender.send(launch_simulator(&launch_root));
                });
            if spawned.is_err() {
                self.pending = self.pending.saturating_sub(1);
                self.simulator =
                    SimulatorStatus::invalid("Android 模拟器启动线程不可用。", Some(root));
            }
            return EngineStatusOutcome::Changed;
        }
        EngineStatusOutcome::Unchanged
    }

    fn begin_probe(&mut self) {
        self.pending += 1;
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("must-you-simulator-probe".into())
            .spawn(move || {
                let _ = sender.send(probe_simulator());
            });
        if spawned.is_err() {
            self.pending = self.pending.saturating_sub(1);
            self.simulator =
                SimulatorStatus::invalid("无法启动模拟器状态检查线程。", None);
        }
    }

    pub fn mount(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let viewport = AppDialogViewport::new(rustui::core::Size::new(width, height));
        let preferred_width = if width < 700.0 {
            (width - 32.0).max(240.0)
        } else {
            720.0
        };
        let Some(probe) = self.modal.geometry_at_width(
            viewport,
            DrawSize::new(f64::from(preferred_width), 0.0),
            f64::from(width),
        ) else {
            return host;
        };
        let body_width = (probe.body.width() - 48.0).max(1.0) as f32;
        let dialog_height = (height * 0.62).clamp(320.0, 640.0);
        let title_format = TextFormat {
            weight: 600.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_height = measure_styled(
            font,
            theme,
            "引擎与外置应用状态",
            20.0,
            Some(body_width),
            Some(title_format),
        )
        .height
        .max(28.0);
        let actions = vec![
            dialog_action(
                REFRESH,
                "重新检查",
                Some(MaterialIcon::RefreshRounded),
                font,
                theme,
            ),
            dialog_action(CLOSE, "关闭", None, font, theme),
        ];
        let metrics = DialogChildMetrics {
            icon_height: Some(24.0),
            title_height: f64::from(title_height),
            content_height: f64::from(dialog_height),
            actions_height: 48.0,
        };
        let intrinsic = DrawSize::new(
            f64::from(preferred_width),
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) =
            self.modal
                .geometry_at_width(viewport, intrinsic, f64::from(width))
        else {
            return host;
        };
        let body_size = rustui::core::Size::new(
            snapshot.body.width() as f32,
            snapshot.body.height() as f32,
        );
        let content = status_content(
            body_width,
            dialog_height,
            &self.simulator,
            theme,
            font,
        );
        let dialog = AppMaterialDialog {
            semantic_title: "引擎与外置应用状态".into(),
            ..AppMaterialDialog::default()
        };
        let title = View::new(
            format!("{DIALOG}.title"),
            Widget::Text {
                text: "引擎与外置应用状态".into(),
                size: 20.0,
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
        .with_text_format(title_format);
        let icon = View::new(
            "engine-status-icon",
            Widget::Icon {
                icon: MaterialIcon::ExtensionOutlined,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(24.0),
            height: Some(24.0),
            ..Layout::default()
        });
        let child = dialog.view(
            DIALOG,
            body_size,
            metrics,
            Some(icon),
            title,
            content,
            actions,
        );
        self.modal.mount_at_width(
            DIALOG,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }
}

fn status_content(
    width: f32,
    height: f32,
    simulator: &SimulatorStatus,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let note_format = TextFormat {
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        ..TextFormat::default()
    };
    let note_height = measure_styled(
        font,
        theme,
        "设备实装状态只在当前平台本机探测",
        14.0,
        Some(width),
        Some(note_format),
    )
    .height
    .max(20.0);
    let note = View::new(
        "engine-status-platform-note",
        Widget::Text {
            text: "设备实装状态只在当前平台本机探测".into(),
            size: 14.0,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(note_format)
    .with_layout(Layout {
        width: Some(width),
        height: Some(note_height),
        ..Layout::default()
    });
    let mut rows = Vec::new();
    rows.push(section_header("engine-status-native-heading", "原生内置引擎", width));
    for engine in BUILTIN_ENGINES {
        let available = engine.available();
        let targets = if engine.verified_targets.is_empty() {
            "无".to_owned()
        } else {
            engine.verified_targets.join(", ")
        };
        let subtitle = format!(
            "{}\n已验证目标：{}\n{}",
            engine.summary, targets, engine.evidence
        );
        let status = if available {
            "原生可用"
        } else {
            "缺少实机启动证据"
        };
        rows.push(info_row(
            &format!("engine-status-engine-{}", engine.id),
            if available {
                MaterialIcon::CheckCircleOutlineRounded
            } else {
                MaterialIcon::ErrorOutlineRounded
            },
            if available {
                ColorRole::Primary
            } else {
                ColorRole::Error
            },
            engine.label,
            &subtitle,
            Some(text_trailing(
                &format!("engine-status-engine-{}.state", engine.id),
                status,
                if available {
                    ColorRole::Primary
                } else {
                    ColorRole::Error
                },
                width,
            )),
            width,
        ));
    }
    rows.push(section_header(
        "engine-status-compat-heading",
        "平台内置兼容运行时",
        width,
    ));
    for runtime in BUILTIN_COMPATIBILITY_RUNTIMES {
        let subtitle = format!("{}\n{}", runtime.summary, runtime.evidence);
        rows.push(info_row(
            &format!("engine-status-runtime-{}", runtime.id),
            MaterialIcon::LanguageRounded,
            ColorRole::Primary,
            runtime.label,
            &subtitle,
            Some(text_trailing(
                &format!("engine-status-runtime-{}.state", runtime.id),
                "已内置",
                ColorRole::Primary,
                width,
            )),
            width,
        ));
    }
    rows.push(divider_row("engine-status-platform-divider", width));
    rows.push(section_header(
        "engine-status-platform-heading",
        "平台启动方式",
        width,
    ));
    rows.push(info_row(
        "engine-status-custom-executable",
        MaterialIcon::DescriptionOutlined,
        ColorRole::OnSurfaceVariant,
        "外置 EXE / 可执行程序",
        "Windows、Linux 与 macOS 按每个游戏条目检查实际可执行文件；启动时不经过 Shell。",
        Some(text_trailing(
            "engine-status-custom-executable.state",
            "按条目检查",
            ColorRole::OnSurfaceVariant,
            width,
        )),
        width,
    ));
    rows.push(simulator_row(simulator, width));
    rows.push(divider_row("engine-status-android-divider", width));
    rows.push(section_header(
        "engine-status-android-heading",
        "Android 外置应用",
        width,
    ));
    for descriptor in PROBED_EXTERNAL_LAUNCHERS {
        let availability = probe_external_launcher(descriptor.id);
        rows.push(external_launcher_row(descriptor, &availability, width));
    }
    let list = View::group("engine-status-list", rows).with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    });
    let scroll_height = (height - note_height - 8.0).max(1.0);
    let scroll = View::new("engine-status-scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(scroll_height),
            ..Layout::default()
        })
        .with_children([list]);
    View::group("engine-status-content", [note, scroll]).with_layout(Layout {
        width: Some(width),
        height: Some(height),
        gap: 8.0,
        ..Layout::default()
    })
}

fn section_header(key: &str, label: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Text {
            text: label.into(),
            size: 16.0,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(24.0 / 16.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        width: Some(width),
        min_height: 48.0,
        padding: 12.0,
        ..Layout::default()
    })
}

fn divider_row(key: &str, width: f32) -> View {
    View::new(key, Widget::Divider).with_layout(Layout {
        width: Some(width),
        height: Some(1.0),
        ..Layout::default()
    })
}

fn info_row(
    key: &str,
    icon: MaterialIcon,
    icon_color: ColorRole,
    title: &str,
    subtitle: &str,
    trailing: Option<View>,
    width: f32,
) -> View {
    let labels = View::group(
        format!("{key}.labels"),
        [
            View::new(
                format!("{key}.title"),
                Widget::Text {
                    text: title.into(),
                    size: 14.0,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
            View::new(
                format!("{key}.subtitle"),
                Widget::Text {
                    text: subtitle.into(),
                    size: 12.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(18.0 / 12.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
        ],
    )
    .with_layout(Layout {
        grow: 1.0,
        gap: 3.0,
        ..Layout::default()
    });
    let mut children = vec![
        View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon,
                size: 24.0,
                color: icon_color,
            },
        )
        .with_layout(Layout {
            width: Some(24.0),
            height: Some(24.0),
            ..Layout::default()
        })
        .with_semantics_excluded(),
        labels,
    ];
    if let Some(trailing) = trailing {
        children.push(trailing);
    }
    View::group(key, children).with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        min_height: 72.0,
        padding: 12.0,
        gap: 12.0,
        ..Layout::default()
    })
}

fn text_trailing(key: &str, label: &str, color: ColorRole, width: f32) -> View {
    View::new(
        key,
        Widget::Text {
            text: label.into(),
            size: 12.0,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(16.0 / 12.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        width: Some((width * 0.22).clamp(72.0, 132.0)),
        ..Layout::default()
    })
}

fn simulator_row(status: &SimulatorStatus, width: f32) -> View {
    let (icon, color) = match status.state {
        SimulatorState::Ready | SimulatorState::Running => {
            (MaterialIcon::CheckCircleOutlineRounded, ColorRole::Primary)
        }
        SimulatorState::Unsupported => (MaterialIcon::BlockRounded, ColorRole::OutlineVariant),
        SimulatorState::Unavailable | SimulatorState::Invalid => {
            (MaterialIcon::ErrorOutlineRounded, ColorRole::Error)
        }
        SimulatorState::Checking | SimulatorState::Launching => {
            (MaterialIcon::BuildCircleOutlined, ColorRole::OnSurfaceVariant)
        }
    };
    let trailing = if status.can_launch() {
        let label = "启动";
        AppExpressiveButton::new(label, ButtonStyle::Tonal)
            .icon(MaterialIcon::PlayArrowRounded)
            .size(AppButtonSize::Small)
            .view(LAUNCH_SIMULATOR)
    } else if status.state == SimulatorState::Launching {
        AppExpressiveButton::new("启动中", ButtonStyle::Tonal)
            .icon(MaterialIcon::PlayArrowRounded)
            .size(AppButtonSize::Small)
            .loading(true)
            .view(LAUNCH_SIMULATOR)
    } else {
        text_trailing(
            "windows-android-simulator-status.state",
            if status.state == SimulatorState::Running {
                "运行中"
            } else {
                "不可用"
            },
            if status.state == SimulatorState::Running {
                ColorRole::Primary
            } else if status.state == SimulatorState::Unsupported {
                ColorRole::OutlineVariant
            } else {
                ColorRole::Error
            },
            width,
        )
    };
    info_row(
        SIMULATOR_ROW,
        icon,
        color,
        "Windows Android 模拟器",
        &status.message,
        Some(trailing),
        width,
    )
}

fn external_launcher_row(
    descriptor: &crate::engine_status::ExternalLauncherStatusDescriptor,
    availability: &ExternalAvailability,
    width: f32,
) -> View {
    let (icon, color) = match availability.state {
        ExternalAvailabilityState::Available => {
            (MaterialIcon::CheckCircleOutlineRounded, ColorRole::Primary)
        }
        ExternalAvailabilityState::Degraded => {
            (MaterialIcon::WarningAmberRounded, ColorRole::Primary)
        }
        ExternalAvailabilityState::Unsupported => {
            (MaterialIcon::BlockRounded, ColorRole::OutlineVariant)
        }
        ExternalAvailabilityState::Unavailable => {
            (MaterialIcon::CancelOutlined, ColorRole::Error)
        }
    };
    let mut subtitle = String::new();
    if let Some(version) = &availability.resolved_version_name {
        if !version.is_empty() {
            subtitle.push_str(&format!("版本 {version}\n"));
        }
    }
    subtitle.push_str(&availability.reason);
    subtitle.push('\n');
    subtitle.push_str(descriptor.summary);
    info_row(
        &format!("engine-status-external-{}", descriptor.id),
        icon,
        color,
        descriptor.label,
        &subtitle,
        Some(text_trailing(
            &format!("engine-status-external-{}.state", descriptor.id),
            availability.label(),
            color,
            width,
        )),
        width,
    )
}

fn dialog_action(
    key: &str,
    label: &str,
    icon: Option<MaterialIcon>,
    font: &mut CpuRenderer,
    theme: &Theme,
) -> AppDialogAction {
    let label_width = measure_styled(
        font,
        theme,
        label,
        14.0,
        None,
        Some(TextFormat {
            weight: 500.0,
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        }),
    )
    .width;
    let width = (label_width + if icon.is_some() { 52.0 } else { 28.0 }).max(64.0);
    let mut button = AppExpressiveButton::new(label, ButtonStyle::Text)
        .size(AppButtonSize::Small)
        .width(width);
    if let Some(icon) = icon {
        button = button.icon(icon);
    }
    AppDialogAction {
        view: button.view(key),
        width,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::{
        core::{Size, UiTree},
        material::{Density, ThemeConfig},
    };

    fn settle(ui: &mut EngineStatusUi) {
        for _ in 0..2000 {
            ui.poll();
            ui.advance(Duration::from_millis(16), true);
            if ui.pending == 0 {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("simulator probe did not settle");
    }

    fn contains_text(view: &View, value: &str) -> bool {
        matches!(&view.widget, Widget::Text { text, .. } if text == value)
            || view.children.iter().any(|child| contains_text(child, value))
    }

    #[test]
    fn dialog_composes_source_sections_status_and_platform_unsupported_rows() {
        let mut ui = EngineStatusUi::new(true, AppMaterialDialogMotion::Spatial);
        settle(&mut ui);
        assert_eq!(ui.simulator.state, SimulatorState::Unavailable);
        let theme = Theme::new(ThemeConfig {
            density: Density::Standard,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let host = View::group("host", []).with_layout(Layout {
            width: Some(1280.0),
            height: Some(820.0),
            ..Layout::default()
        });
        let mounted = ui.mount(host, 1280.0, 820.0, &theme, &mut font);
        for key in [
            "engine-status-dialog/dialog",
            "engine-status-scroll",
            "engine-status-engine-kr2",
            "engine-status-runtime-artemis",
            "windows-android-simulator-status",
            "engine-status-external-ppsspp",
            "refresh-engine-status",
            CLOSE,
        ] {
            assert!(
                find_key(&mounted, key).is_some(),
                "missing dialog key {key}"
            );
        }
        assert!(contains_text(&mounted, "原生可用"));
        assert!(contains_text(&mounted, "缺少实机启动证据"));
        assert!(contains_text(&mounted, "模拟器运行时未随当前 Windows 发行版安装。"));
        assert!(contains_text(&mounted, "当前平台不支持"));
        let mut tree = UiTree::default();
        tree.reconcile(mounted).expect("dialog keys are unique");
        tree.layout(Size::new(1280.0, 820.0), |_, size, _| {
            Size::new(size, 24.0)
        })
        .expect("dialog lays out");
    }

    #[test]
    fn refresh_and_close_use_shared_dialog_lifecycle() {
        let mut ui = EngineStatusUi::new(true, AppMaterialDialogMotion::Spatial);
        settle(&mut ui);
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: REFRESH.into()
            }),
            EngineStatusOutcome::Changed
        ));
        settle(&mut ui);
        assert!(matches!(
            ui.handle_command(&Command::Click {
                key: CLOSE.into()
            }),
            EngineStatusOutcome::Close
        ));
    }

    fn find_key<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children
            .iter()
            .find_map(|child| find_key(child, key))
    }
}
