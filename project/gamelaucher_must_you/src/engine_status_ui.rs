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
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
    },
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
use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, MaterialButton, centered_row, spacer, vertical_spacer,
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
    pub fn new(reduce_motion: bool, dialog_motion: AppMaterialDialogMotion) -> Self {
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            None,
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        modal.route.mobile_radius = 20.0;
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

    pub fn closed(&self) -> bool {
        !self.modal.route.is_mounted()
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
        if self.closed() {
            return EngineStatusOutcome::Close;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == CLOSE || key == "engine-status-dismiss")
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
            self.simulator = SimulatorStatus::invalid("无法启动模拟器状态检查线程。", None);
        }
    }

    pub fn mount(
        &self,
        host: View,
        viewport: AppDialogViewport,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let rustui::core::Size { width, height } = viewport.size;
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
        let (title, title_height) = centered_title(body_width, theme, font);
        let desired_height = (height * 0.62).clamp(320.0, 640.0);
        let actions = vec![
            dialog_action(
                REFRESH,
                "重新检查",
                Some(MaterialIcon::Refresh),
                font,
                theme,
            ),
            dialog_action(CLOSE, "关闭", None, font, theme),
        ];
        let metrics = DialogChildMetrics {
            icon_height: Some(24.0),
            title_height: f64::from(title_height),
            content_height: f64::from(desired_height),
            actions_height: if DESKTOP_LAYOUT { 32.0 } else { 48.0 },
        };
        let intrinsic = DrawSize::new(
            f64::from(preferred_width),
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = self
            .modal
            .geometry_at_width(viewport, intrinsic, f64::from(width))
        else {
            return host;
        };
        let body_size =
            rustui::core::Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        // Keep the list as the only scrolling region when the route is height-constrained.
        let chrome_height = intrinsic.height - metrics.content_height;
        let dialog_height = (snapshot.body.height() - chrome_height).max(1.0) as f32;
        let metrics = DialogChildMetrics {
            content_height: f64::from(dialog_height),
            ..metrics
        };
        let content = status_content(body_width, dialog_height, &self.simulator, theme, font);
        let dialog = AppMaterialDialog {
            semantic_title: "引擎与外置应用状态".into(),
            ..AppMaterialDialog::default()
        };
        let icon = View::new(
            "engine-status-icon",
            Widget::Icon {
                icon: MaterialIcon::ExtensionOutlined,
                size: 24.0,
                color: ColorRole::Secondary,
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
            Some(centered_row("engine-status-icon-center", icon, body_width)),
            title,
            content,
            actions,
        );
        let mut route = self.modal.mount_at_width(
            DIALOG,
            host,
            child.with_pointer_barrier(),
            viewport,
            intrinsic,
            f64::from(width),
        );
        if self.modal.blocks_host_input()
            && let Some(barrier) = route
                .children
                .iter_mut()
                .find(|node| node.key == "engine-status-dialog/barrier-paint")
        {
            barrier.children.push(
                View::new(
                    "engine-status-dismiss",
                    Widget::HitTarget {
                        label: "关闭".into(),
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(height),
                    ..Layout::default()
                }),
            );
        }
        route
    }
}

fn status_content(
    width: f32,
    height: f32,
    simulator: &SimulatorStatus,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let (note, note_height) = measured_text(
        "engine-status-platform-note",
        "设备实装状态只在当前平台本机探测",
        width,
        body_style(),
        ColorRole::OnSurface,
        theme,
        font,
    );
    let mut rows = Vec::new();
    rows.push(section_header(
        "engine-status-native-heading",
        "原生内置引擎",
        width,
        theme,
        font,
    ));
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
                MaterialIcon::CheckCircleOutline
            } else {
                MaterialIcon::ErrorOutline
            },
            if available {
                ColorRole::Primary
            } else {
                ColorRole::Error
            },
            engine.label,
            &subtitle,
            text_trailing(
                &format!("engine-status-engine-{}.state", engine.id),
                status,
                width,
                theme,
                font,
            ),
            width,
            theme,
            font,
        ));
    }
    rows.push(section_header(
        "engine-status-compat-heading",
        "平台内置兼容运行时",
        width,
        theme,
        font,
    ));
    for runtime in BUILTIN_COMPATIBILITY_RUNTIMES {
        let subtitle = format!("{}\n{}", runtime.summary, runtime.evidence);
        rows.push(info_row(
            &format!("engine-status-runtime-{}", runtime.id),
            MaterialIcon::LanguageOutlined,
            ColorRole::Tertiary,
            runtime.label,
            &subtitle,
            text_trailing(
                &format!("engine-status-runtime-{}.state", runtime.id),
                "已内置",
                width,
                theme,
                font,
            ),
            width,
            theme,
            font,
        ));
    }
    rows.push(divider_row("engine-status-platform-divider", width));
    rows.push(section_header(
        "engine-status-platform-heading",
        "平台启动方式",
        width,
        theme,
        font,
    ));
    rows.push(info_row(
        "engine-status-custom-executable",
        MaterialIcon::TerminalOutlined,
        ColorRole::OnSurfaceVariant,
        "外置 EXE / 可执行程序",
        "Windows、Linux 与 macOS 按每个游戏条目检查实际可执行文件；启动时不经过 Shell。",
        text_trailing(
            "engine-status-custom-executable.state",
            "按条目检查",
            width,
            theme,
            font,
        ),
        width,
        theme,
        font,
    ));
    rows.push(simulator_row(simulator, width, theme, font));
    rows.push(divider_row("engine-status-android-divider", width));
    rows.push(section_header(
        "engine-status-android-heading",
        "Android 外置应用",
        width,
        theme,
        font,
    ));
    for descriptor in PROBED_EXTERNAL_LAUNCHERS {
        let availability = probe_external_launcher(descriptor.id);
        rows.push(external_launcher_row(
            descriptor,
            &availability,
            width,
            theme,
            font,
        ));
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

fn section_header(
    key: &str,
    label: &str,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let style = if DESKTOP_LAYOUT {
        style(13.0, 18.0, 600.0, 0.0)
    } else {
        style(16.0, 24.0, 500.0, 0.15)
    };
    let (heading, height) = measured_text(
        key,
        label,
        (width - 40.0).max(1.0),
        style,
        ColorRole::OnSurface,
        theme,
        font,
    );
    let line = View::group(
        format!("{key}.line"),
        [spacer(format!("{key}.start"), 20.0), heading],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    });
    View::group(
        format!("{key}.section"),
        [
            vertical_spacer(format!("{key}.top"), 18.0),
            line,
            vertical_spacer(format!("{key}.bottom"), 8.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height + 26.0),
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

fn style(size: f32, line: f32, weight: f32, tracking: f32) -> TextFormat {
    TextFormat {
        font_size: Some(size),
        weight,
        line_height: Some(line / size),
        letter_spacing: tracking,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn body_style() -> TextFormat {
    if DESKTOP_LAYOUT {
        style(13.0, 18.0, 400.0, 0.0)
    } else {
        style(14.0, 20.0, 400.0, 0.25)
    }
}

fn measured_text(
    key: &str,
    text: &str,
    width: f32,
    style: TextFormat,
    color: ColorRole,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (View, f32) {
    let size = style.font_size.expect("explicit dialog type size");
    let height = measure_styled(font, theme, text, size, Some(width), Some(style)).height;
    let view = View::new(
        key,
        Widget::Text {
            text: text.into(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(style)
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    });
    (view, height)
}

fn centered_title(width: f32, theme: &Theme, font: &mut CpuRenderer) -> (View, f32) {
    let title = "引擎与外置应用状态";
    let (size, line, weight) = if DESKTOP_LAYOUT {
        (20.0, 28.0, 600.0)
    } else {
        (24.0, 32.0, 400.0)
    };
    let format = style(size, line, weight, 0.0);
    let paragraph = font.layout_selectable_paragraph(
        title,
        rustui::render::TextStyle {
            size: theme.text_dp(size),
            weight,
            letter_spacing: 0.0,
            line_height: format.line_height,
        },
        width,
    );
    let mut lines = Vec::new();
    let mut height = 0.0;
    for (index, range) in paragraph.line_ranges().enumerate() {
        let value = &title[range];
        let metrics = measure_styled(font, theme, value, size, None, Some(format));
        let text = View::new(
            format!("{DIALOG}.title.line-{index}"),
            Widget::Text {
                text: value.into(),
                size,
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
        .with_text_format(TextFormat {
            overflow: rustui::core::model::TextOverflow::Ellipsis,
            ..format
        })
        .with_layout(Layout {
            width: Some(metrics.width.min(width)),
            height: Some(metrics.height),
            ..Layout::default()
        });
        lines.push(centered_row(
            format!("{DIALOG}.title.row-{index}"),
            text,
            width,
        ));
        height += metrics.height;
    }
    (
        View::group(format!("{DIALOG}.title"), lines).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        }),
        height,
    )
}

fn info_row(
    key: &str,
    icon: MaterialIcon,
    icon_color: ColorRole,
    title: &str,
    subtitle: &str,
    mut trailing: View,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let (left, right, icon_gap, tail_gap, pad) = if DESKTOP_LAYOUT {
        (10.0, 10.0, 6.0, 6.0, 4.0)
    } else {
        (16.0, 24.0, 16.0, 16.0, 8.0)
    };
    let label_left = left + 24.0 + icon_gap;
    let title_style = if DESKTOP_LAYOUT {
        style(14.0, 20.0, 400.0, 0.0)
    } else {
        style(16.0, 24.0, 400.0, 0.5)
    };
    let available = (width - label_left - right).max(1.0);
    let tail_width = trailing.layout.width.unwrap_or(0.0);
    // Keep controls usable when a translated status leaves less than two glyphs for text.
    let stacked = available - tail_width - tail_gap < theme.text_dp(32.0);
    let inner = if stacked {
        available
    } else {
        available - tail_width - tail_gap
    };
    let (heading, heading_height) = measured_text(
        &format!("{key}.title"),
        title,
        inner,
        title_style,
        ColorRole::OnSurface,
        theme,
        font,
    );
    let (description, description_height) = measured_text(
        &format!("{key}.subtitle"),
        subtitle,
        inner,
        body_style(),
        ColorRole::OnSurfaceVariant,
        theme,
        font,
    );
    let labels_height = heading_height + description_height;
    let position = |left, top| Some(rustui::core::AbsolutePosition { left, top });
    let labels = View::group(format!("{key}.labels"), [heading, description]).with_layout(Layout {
        width: Some(inner),
        height: Some(labels_height),
        absolute: position(label_left, pad),
        ..Layout::default()
    });
    let symbol = View::new(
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
        absolute: position(left, pad),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let tail_top = if stacked {
        pad + labels_height + 4.0
    } else {
        pad
    };
    trailing.layout.absolute = position((width - right - tail_width).max(left), tail_top);
    let height = (pad + labels_height).max(tail_top + trailing.layout.height.unwrap_or(0.0)) + pad;
    View::group(key, [symbol, labels, trailing]).with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
}

fn text_trailing(
    key: &str,
    label: &str,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    // Material 3 ListTile uses labelSmall for leading and trailing text.
    let format = if DESKTOP_LAYOUT {
        style(12.0, 16.0, 400.0, 0.0)
    } else {
        style(11.0, 16.0, 500.0, 0.5)
    };
    let measure = measure_styled(font, theme, label, 11.0, None, Some(format));
    let max_width = (width - if DESKTOP_LAYOUT { 20.0 } else { 40.0 }).max(1.0);
    measured_text(
        key,
        label,
        measure.width.ceil().min(max_width),
        format,
        ColorRole::OnSurfaceVariant,
        theme,
        font,
    )
    .0
}

fn simulator_row(
    status: &SimulatorStatus,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let running = status.state == SimulatorState::Running;
    let icon = if running {
        MaterialIcon::PhoneAndroid
    } else {
        MaterialIcon::DeveloperModeOutlined
    };
    let color = match status.state {
        SimulatorState::Ready | SimulatorState::Running => ColorRole::Primary,
        SimulatorState::Unsupported => ColorRole::Outline,
        _ => ColorRole::Error,
    };
    let trailing = if status.can_launch() || status.state == SimulatorState::Launching {
        let loading = status.state == SimulatorState::Launching;
        let label = if loading { "启动中" } else { "启动" };
        let mut button = if DESKTOP_LAYOUT {
            MaterialButton::new(LAUNCH_SIMULATOR, label, ButtonStyle::Tonal)
                .icon(MaterialIcon::PlayArrow)
                .loading(loading)
                .disabled(loading)
                .view()
        } else {
            AppExpressiveButton::new(label, ButtonStyle::Tonal)
                .icon(MaterialIcon::PlayArrow)
                .size(AppButtonSize::Small)
                .loading(loading)
                .disabled(loading)
                .view(LAUNCH_SIMULATOR)
        };
        let measured = measure_styled(font, theme, label, 14.0, None, button.text_format);
        button.layout.width =
            Some((measured.width + if DESKTOP_LAYOUT { 50.0 } else { 66.0 }).min(width));
        button
    } else {
        text_trailing(
            "windows-android-simulator-status.state",
            if running { "运行中" } else { "不可用" },
            width,
            theme,
            font,
        )
    };
    info_row(
        SIMULATOR_ROW,
        icon,
        color,
        "Windows Android 模拟器",
        &status.message,
        trailing,
        width,
        theme,
        font,
    )
}

fn external_launcher_row(
    descriptor: &crate::engine_status::ExternalLauncherStatusDescriptor,
    availability: &ExternalAvailability,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let (icon, color) = match availability.state {
        ExternalAvailabilityState::Available => {
            (MaterialIcon::CheckCircleOutline, ColorRole::Primary)
        }
        ExternalAvailabilityState::Degraded => {
            (MaterialIcon::WarningAmberOutlined, ColorRole::Tertiary)
        }
        ExternalAvailabilityState::Unsupported => (MaterialIcon::BlockOutlined, ColorRole::Outline),
        ExternalAvailabilityState::Unavailable => (MaterialIcon::CancelOutlined, ColorRole::Error),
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
        text_trailing(
            &format!("engine-status-external-{}.state", descriptor.id),
            availability.label(),
            width,
            theme,
            font,
        ),
        width,
        theme,
        font,
    )
}

fn dialog_action(
    key: &str,
    label: &str,
    icon: Option<MaterialIcon>,
    font: &mut CpuRenderer,
    theme: &Theme,
) -> AppDialogAction {
    let mut view = if DESKTOP_LAYOUT {
        let mut button = MaterialButton::new(key, label, ButtonStyle::Text);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        button.view()
    } else {
        let mut button =
            AppExpressiveButton::new(label, ButtonStyle::Text).size(AppButtonSize::Small);
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        button.material_icon_view(key)
    };
    let measured = measure_styled(font, theme, label, 14.0, None, view.text_format);
    let width = if DESKTOP_LAYOUT {
        measured.width + if icon.is_some() { 46.0 } else { 20.0 }
    } else {
        (measured.width + if icon.is_some() { 54.0 } else { 24.0 }).max(64.0)
    };
    view.layout.width = Some(width);
    AppDialogAction { view, width }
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
            || view
                .children
                .iter()
                .any(|child| contains_text(child, value))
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
        let viewport = AppDialogViewport::new(rustui::core::Size::new(1280.0, 820.0));
        let mounted = ui.mount(host, viewport, &theme, &mut font);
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
        assert!(contains_text(
            &mounted,
            "模拟器运行时未随当前 Windows 发行版安装。"
        ));
        assert!(contains_text(&mounted, "当前平台不支持"));
        let mut tree = UiTree::default();
        tree.reconcile(mounted).expect("dialog keys are unique");
        tree.layout(Size::new(1280.0, 820.0), |_, size, _| Size::new(size, 24.0))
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
            ui.handle_command(&Command::Click { key: CLOSE.into() }),
            EngineStatusOutcome::Close
        ));
    }

    fn find_key<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find_key(child, key))
    }
}
