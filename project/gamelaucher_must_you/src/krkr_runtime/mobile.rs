//! Android GamePage session controls. The native engine stays on its owner thread.
use super::*;
use crate::{
    virtual_controls::VirtualControlStore,
    virtual_controls_ui::{VirtualControlsOutcome, VirtualControlsUi},
};
use rustui::platform::TouchPhase;

struct Drag {
    id: u64,
    origin: (f32, f32),
    ball: (f32, f32),
    moving: bool,
}

pub(super) struct MobileRuntime {
    pub(super) paused: bool,
    pub(super) show_hud: bool,
    pub(super) ball: Option<(f32, f32)>,
    pub(super) feedback: Option<String>,
    pub(super) editor: Option<Box<VirtualControlsUi>>,
    pub(super) controls: super::mobile_controls::Controls,
    drag: Option<Drag>,
    feedback_at: Instant,
    updated: Instant,
    sampled: Instant,
    frames: u32,
    fps: Option<f32>,
}

impl MobileRuntime {
    pub(super) fn new(settings: &AppSettings) -> Self {
        let now = Instant::now();
        Self {
            paused: false,
            show_hud: settings.perf_overlay,
            ball: None,
            drag: None,
            feedback: None,
            editor: None,
            controls: Default::default(),
            feedback_at: now,
            updated: now,
            sampled: now,
            frames: 0,
            fps: None,
        }
    }

    pub(super) fn present(&mut self, now: Instant) {
        self.frames += 1;
        let elapsed = now.saturating_duration_since(self.sampled);
        if elapsed >= Duration::from_secs(1) {
            self.fps = Some(self.frames as f32 / elapsed.as_secs_f32());
            self.sampled = now;
            self.frames = 0;
        }
    }
}

impl KrkrRuntimeUi {
    pub(super) fn mobile_command(&mut self, command: &Command) -> Option<KrkrUiOutcome> {
        use KrkrUiOutcome::*;
        if let Some(editor) = &mut self.mobile.editor {
            return Some(
                match editor.update(command, self.settings.reduce_motion, Default::default()) {
                    VirtualControlsOutcome::Unchanged => Unchanged,
                    VirtualControlsOutcome::Changed => Changed,
                    VirtualControlsOutcome::Back => {
                        self.mobile.editor = None;
                        match VirtualControlStore::new().load_applied() {
                            Ok(profile) => self.overlay.virtual_profile = profile,
                            Err(error) => self.mobile_error(error.to_string()),
                        }
                        Changed
                    }
                },
            );
        }
        if matches!(command, Command::Back) {
            self.release_inputs();
            self.overlay.expanded = !self.overlay.expanded;
            self.mobile.feedback = None;
            return Some(Changed);
        }
        let Command::Click { key } = command else {
            return None;
        };
        let action = key.strip_prefix("krkr.mobile.")?;
        match action {
            "open" => {
                self.release_inputs();
                self.overlay.expanded = true;
                self.mobile.feedback = None;
            }
            "close" | "collapse" => self.overlay.expanded = false,
            "exit" => return Some(Back),
            "edit-virtual-controls" => {
                self.overlay.expanded = false;
                self.mobile.editor = Some(Box::new(VirtualControlsUi::new()));
            }
            "pause-resume" => {
                self.release_inputs();
                let session = self.session.as_ref()?;
                let result = if self.mobile.paused {
                    session.resume()
                } else {
                    session.pause()
                };
                match result {
                    Ok(()) => {
                        self.mobile.paused = !self.mobile.paused;
                        self.last_tick_at = None;
                        self.mobile.frames = 0;
                        self.mobile.sampled = Instant::now();
                        self.mobile.feedback = Some(
                            if self.mobile.paused {
                                "游戏已暂停"
                            } else {
                                "游戏已继续"
                            }
                            .into(),
                        );
                    }
                    Err(error) => self.mobile_error(error.message),
                }
            }
            "virtual-controls" | "performance-hud" | "touch-mode" | "screen-adaptive" => {
                let mut settings = self.settings.clone();
                let message = match action {
                    "virtual-controls" => {
                        settings.virtual_controls_enabled = !settings.virtual_controls_enabled;
                        if settings.virtual_controls_enabled {
                            "已显示虚拟键"
                        } else {
                            "已关闭虚拟键"
                        }
                        .to_owned()
                    }
                    "performance-hud" => {
                        settings.perf_overlay = !settings.perf_overlay;
                        if settings.perf_overlay {
                            "已显示性能 HUD"
                        } else {
                            "已关闭性能 HUD"
                        }
                        .to_owned()
                    }
                    "touch-mode" => {
                        let modes = crate::settings_model::TOUCH_MODES;
                        let index = modes
                            .iter()
                            .position(|(id, _)| *id == settings.touch_mode)
                            .unwrap_or(0);
                        settings.touch_mode = modes[(index + 1) % modes.len()].0.to_owned();
                        format!("输入模式：{}", settings.touch_mode_label())
                    }
                    _ => {
                        settings.screen_adaptive_enabled = !settings.screen_adaptive_enabled;
                        if settings.screen_adaptive_enabled {
                            "已启用自适应全屏"
                        } else {
                            "已使用铺满全屏"
                        }
                        .to_owned()
                    }
                };
                match settings.save_to(&crate::state::settings_path()) {
                    Ok(()) => {
                        self.release_inputs();
                        self.mobile.show_hud = settings.perf_overlay;
                        self.settings = settings;
                        self.mobile.feedback = Some(message);
                    }
                    Err(error) => self.mobile_error(format!("游戏设置保存失败。{error}")),
                }
            }
            _ => return Some(Unchanged),
        }
        self.mobile.feedback_at = Instant::now();
        Some(Changed)
    }

    pub(super) fn mobile_error(&mut self, message: String) {
        self.overlay.expanded = true;
        self.mobile.feedback_at = Instant::now();
        self.mobile.feedback = Some(message);
    }

    pub(super) fn poll_mobile(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.mobile.updated);
        self.mobile.updated = now;
        if let Some(editor) = &mut self.mobile.editor {
            return editor.advance(elapsed, self.settings.reduce_motion);
        }
        let mut changed = self.poll_controls(now);
        if self.mobile.feedback.is_some()
            && now.saturating_duration_since(self.mobile.feedback_at) >= Duration::from_secs(3)
        {
            self.mobile.feedback = None;
            changed = true;
        }
        changed
    }

    pub(super) fn mobile_contains_pointer(&self, w: f32, h: f32) -> bool {
        let (x, y) = self.cursor_logical;
        self.mobile.paused
            || self.mobile.editor.is_some()
            || self.mobile_ball_bounds(w, h).contains(x as f32, y as f32)
    }

    pub(super) fn mobile_event(
        &mut self,
        event: &AppEvent,
        w: f32,
        h: f32,
        scale: f64,
    ) -> Option<bool> {
        if self.phase != KrkrRuntimePhase::Running {
            return None;
        }
        if let Some(editor) = &mut self.mobile.editor
            && !matches!(event, AppEvent::Resized { .. } | AppEvent::Opened { .. })
        {
            return Some(editor.handle_pointer_event(event));
        }
        let AppEvent::Touch {
            id, phase, x, y, ..
        } = event
        else {
            return None;
        };
        let (x, y) = (*x as f32, *y as f32);
        if self.overlay.expanded {
            return Some(false);
        }
        let bounds = self.mobile_ball_bounds(w, h);
        if *phase == TouchPhase::Started && bounds.contains(x, y) {
            self.mobile.drag = Some(Drag {
                id: *id,
                origin: (x, y),
                ball: (bounds.x, bounds.y),
                moving: false,
            });
            return Some(false);
        }
        if let Some(drag) = &mut self.mobile.drag
            && drag.id == *id
        {
            let dx = x - drag.origin.0;
            let dy = y - drag.origin.1;
            if dx.hypot(dy) > 8.0 {
                drag.moving = true;
            }
            let moved = drag.moving;
            if moved {
                self.mobile.ball = Some((drag.ball.0 + dx, drag.ball.1 + dy));
            }
            if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                if moved {
                    let edge = if x < w / 2.0 {
                        8.0
                    } else {
                        (w - bounds.width - 8.0).max(8.0)
                    };
                    self.mobile.ball = Some((edge, drag.ball.1 + dy));
                }
                self.mobile.drag = None;
            }
            return Some(moved);
        }
        if self.mobile.paused {
            return Some(false);
        }
        self.control_contact(*id, *phase, (x, y), (w, h), scale)
    }

    pub(super) fn mobile_running_view(
        &mut self,
        mut layers: Vec<View>,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        if let Some(editor) = &mut self.mobile.editor {
            return editor.view(width, height, theme, font, self.settings.reduce_motion);
        }
        if self.mobile.show_hud {
            let rate = self
                .mobile
                .fps
                .map(|fps| format!("{fps:.1} FPS"))
                .unwrap_or_else(|| "采样中".into());
            let caption = if self.mobile.paused {
                "游戏已暂停".to_owned()
            } else {
                rate
            };
            let backend = if self.renderer_info.is_empty() {
                self.settings.client_angle_backend.clone()
            } else {
                self.renderer_info.clone()
            };
            let text = View::text(
                "krkr.mobile.hud.text",
                format!("{caption}\n{backend}"),
                12.0,
            );
            layers.push(
                View::new(
                    "krkr.mobile.hud",
                    Widget::Surface {
                        color: ColorRole::SurfaceContainerHigh,
                        radius: 8.0,
                    },
                )
                .with_layout(Layout {
                    width: Some((width - 16.0).clamp(1.0, 250.0)),
                    padding: 8.0,
                    absolute: Some(AbsolutePosition {
                        left: 8.0,
                        top: 8.0,
                    }),
                    ..Layout::default()
                })
                .with_opacity(0.88)
                .with_children([text]),
            );
        }
        if self.settings.virtual_controls_enabled {
            self.render_controls(&mut layers, width, height, theme, font);
        }
        layers.push(self.mobile_menu(width, height, theme, font));
        View::group("game-engine-running-page", layers).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
    }
}
