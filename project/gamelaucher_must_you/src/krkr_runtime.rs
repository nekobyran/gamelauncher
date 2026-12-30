//! In-process KRKR `engine_api` game page mirrored from Flutter `GamePage`.
//!
//! The engine ticks on the RustUI event thread, renders RGBA frames into the
//! retained `RasterImage` widget and receives pointer/keyboard events through
//! the same logical-key ids and pointer semantics as Flutter's `EngineSurface`.

#[cfg(target_os = "android")]
mod mobile;
#[cfg(target_os = "android")]
mod mobile_controls;
#[cfg(target_os = "android")]
mod mobile_menu;
mod touch;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{self, TryRecvError},
    time::{Duration, Instant},
};

use rustui::{
    core::{
        AbsolutePosition, ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon,
        TextFormat, View, Widget, model::TextOverflow,
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    platform::{AppEvent, ButtonState, Key, MouseButton, ScrollUnit},
    render::CpuRenderer,
};

use crate::{
    game_launch::{EmbeddedEngineConfig, GameLaunchConfig},
    krkr_engine::{
        self, EngineError, EngineFrame, EngineSession, INPUT_BACK, INPUT_KEY_DOWN, INPUT_KEY_UP,
        INPUT_POINTER_DOWN, INPUT_POINTER_MOVE, INPUT_POINTER_SCROLL, INPUT_POINTER_UP,
        PressedInputs, key_input, pointer_input,
    },
    runtime_media_control::RuntimeMediaControl,
    runtime_overlay::{
        RuntimeOverlayAction, RuntimeOverlayInfo, RuntimeOverlayMetrics, RuntimeOverlayState,
        RuntimeTranslationResult,
    },
    screen_translation::TranslationOutcome,
    state::AppSettings,
};

const HEALTHY_GAME_NOTICE: [&str; 2] = [
    "抵制不良游戏，拒绝盗版游戏。注意自我保护，谨防受骗上当。",
    "适度游戏益脑，沉迷游戏伤身。合理安排时间，享受健康生活。",
];
const STARTUP_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KrkrRuntimePhase {
    Initializing,
    Creating,
    Opening,
    Running,
    Failed,
    Exited,
}

impl KrkrRuntimePhase {
    pub fn is_loading(self) -> bool {
        matches!(self, Self::Initializing | Self::Creating | Self::Opening)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Failed | Self::Exited)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KrkrUiOutcome {
    Unchanged,
    Changed,
    Back,
    Fullscreen,
}

pub struct KrkrRuntimeUi {
    config: EmbeddedEngineConfig,
    display_path: String,
    settings: AppSettings,
    phase: KrkrRuntimePhase,
    session: Option<EngineSession>,
    logs: Vec<String>,
    error: Option<String>,
    started_at: Instant,
    last_tick_at: Option<Instant>,
    viewport: (u32, u32),
    #[cfg(target_os = "android")]
    android_surface_size: (u32, u32),
    surface_size: Option<(u32, u32)>,
    frame: Option<EngineFrame>,
    renderer_info: String,
    overlay: RuntimeOverlayState,
    media_control: RuntimeMediaControl,
    translation_receiver: Option<mpsc::Receiver<Result<(String, TranslationOutcome), String>>>,
    last_translation_hash: Option<String>,
    last_translation_result: Option<RuntimeTranslationResult>,
    auto_translate_last_at: Instant,
    pressed: PressedInputs,
    touch: touch::TouchInput,
    #[cfg(target_os = "android")]
    mobile: mobile::MobileRuntime,
    cursor_logical: (f64, f64),
    last_surface_error: Option<String>,
}

impl KrkrRuntimeUi {
    pub fn new(
        config: &GameLaunchConfig,
        embedded: EmbeddedEngineConfig,
        settings: AppSettings,
        overlay_info: RuntimeOverlayInfo,
        viewport: (u32, u32),
    ) -> Self {
        let viewport = if viewport.0 > 0 && viewport.1 > 0 {
            viewport
        } else {
            (1280, 820)
        };
        let display_path = embedded.game_input.to_string_lossy().into_owned();
        let overlay = RuntimeOverlayState::with_settings(overlay_info, settings.clone());
        let mut ui = Self {
            config: embedded,
            display_path,
            #[cfg(target_os = "android")]
            mobile: mobile::MobileRuntime::new(&settings),
            settings,
            phase: KrkrRuntimePhase::Creating,
            session: None,
            logs: Vec::new(),
            error: None,
            started_at: Instant::now(),
            last_tick_at: None,
            viewport,
            #[cfg(target_os = "android")]
            android_surface_size: viewport,
            surface_size: None,
            frame: None,
            renderer_info: String::new(),
            overlay,
            media_control: RuntimeMediaControl::default(),
            translation_receiver: None,
            last_translation_hash: None,
            last_translation_result: None,
            auto_translate_last_at: Instant::now(),
            touch: Default::default(),
            pressed: PressedInputs {
                keys: HashSet::new(),
                buttons: HashSet::new(),
            },
            cursor_logical: (0.0, 0.0),
            last_surface_error: None,
        };
        ui.log(format!("Initializing engine for: {}", config.game_path));
        ui.start_engine();
        ui
    }

    pub fn phase(&self) -> KrkrRuntimePhase {
        self.phase
    }

    pub fn initial_error(&self) -> Option<String> {
        (self.phase == KrkrRuntimePhase::Failed)
            .then(|| self.error.clone())
            .flatten()
    }

    pub fn wants_continuous_frames(&self) -> bool {
        #[cfg(target_os = "android")]
        if self.mobile.paused && self.mobile.editor.is_none() {
            return self.mobile.feedback.is_some();
        }
        matches!(
            self.phase,
            KrkrRuntimePhase::Initializing
                | KrkrRuntimePhase::Creating
                | KrkrRuntimePhase::Opening
                | KrkrRuntimePhase::Running
        )
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.viewport = (width, height);
        }
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.overlay.set_game_fullscreen(fullscreen);
    }

    fn log(&mut self, message: impl Into<String>) {
        let now =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        self.logs.push(format!(
            "[{:02}:{:02}:{:02}] {}",
            now.hour(),
            now.minute(),
            now.second(),
            message.into()
        ));
        if self.logs.len() > 2000 {
            self.logs.drain(..self.logs.len() - 2000);
        }
    }

    fn phase_label(&self) -> &'static str {
        match self.phase {
            KrkrRuntimePhase::Initializing => "INITIALIZING",
            KrkrRuntimePhase::Creating => "CREATING ENGINE",
            KrkrRuntimePhase::Opening => "LOADING GAME",
            KrkrRuntimePhase::Running => "RUNNING",
            KrkrRuntimePhase::Failed => "ERROR",
            KrkrRuntimePhase::Exited => "EXITED",
        }
    }

    fn fail(&mut self, message: String) {
        self.log(format!("ERROR: {message}"));
        self.phase = KrkrRuntimePhase::Failed;
        self.error = Some(message);
    }

    #[cfg(target_os = "android")]
    fn uses_window_surface(&self) -> bool {
        self.settings
            .client_angle_backend
            .trim()
            .eq_ignore_ascii_case("vulkan")
    }

    fn start_engine(&mut self) {
        self.session = None;
        #[cfg(target_os = "android")]
        let _ = crate::android_host::release_krkr_surface();
        self.error = None;
        self.phase = KrkrRuntimePhase::Creating;
        self.started_at = Instant::now();
        self.last_tick_at = None;
        self.surface_size = None;
        self.frame = None;
        self.renderer_info.clear();
        self.last_surface_error = None;
        self.pressed.keys.clear();
        self.pressed.buttons.clear();
        self.touch = Default::default();

        let session = match EngineSession::create(&self.config.library_path) {
            Ok(session) => session,
            Err(error) => {
                let message = if error.result.is_some() {
                    error.message
                } else {
                    format!("engine startup failed during 创建引擎: {}", error.message)
                };
                self.fail(message);
                return;
            }
        };
        self.log("engine_create => OK");
        #[cfg(target_os = "android")]
        {
            let (width, height) = self.android_surface_size;
            if self.uses_window_surface() {
                if let Err(error) = crate::android_host::prepare_krkr_surface(width, height) {
                    self.fail(format!("Android KRKR surface unavailable: {error}"));
                    return;
                }
                self.log(format!("Android ImageReader surface: {width}x{height}"));
            } else {
                // Some GLES producers expose stale gralloc memory through ImageReader.
                // Size the EGL Pbuffer before the startup worker creates its context.
                if let Err(error) = session.set_surface_size(width, height) {
                    self.fail(engine_call_message(&error, "engine_set_surface_size"));
                    return;
                }
                self.log(format!("Android GLES Pbuffer: {width}x{height}"));
            }
        }
        let renderer = normalized_choice(
            &self.settings.client_renderer,
            &["opengl", "vulkan", "angle", "skia", "impeller", "software"],
            "opengl",
        );
        self.log(format!("Setting renderer={renderer}"));
        if let Err(error) = session.set_option("renderer", &renderer) {
            self.log(format!("renderer: {}", error.message));
        }
        #[cfg(target_os = "android")]
        {
            let backend = if self.uses_window_surface() {
                "vulkan"
            } else {
                "gles"
            };
            self.log(format!("Setting angle_backend={backend}"));
            if let Err(error) = session.set_option("angle_backend", backend) {
                self.fail(format!("无法设置 Android 图形后端。{}", error.message));
                return;
            }
        }

        for (key, value) in runtime_option_pairs(&self.settings) {
            let _ = session.set_option(key, &value);
        }

        self.phase = KrkrRuntimePhase::Opening;
        self.log(format!("engine_open_game({})...", self.display_path));
        self.log("Starting application — this may take a moment...");
        let result = session.open_game_async(&self.config.game_input);
        self.session = Some(session);
        match result {
            Ok(()) => self.log("engine_open_game_async => queued"),
            Err(error) => {
                let message = engine_call_message(&error, "engine_open_game_async");
                self.fail(message);
            }
        }
    }

    fn restart(&mut self) {
        self.start_engine();
    }

    fn ensure_surface_size(&mut self) {
        #[cfg(target_os = "android")]
        {
            // The surface is sized before startup, either by set_surface_size
            // for GLES or the ImageReader attached on Vulkan's first tick.
            let (width, height) = self.android_surface_size;
            if self.surface_size == Some((width, height)) {
                return;
            }
            self.surface_size = Some((width, height));
            self.log(format!("Android surface ready: {width}x{height}"));
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            let (width, height) = self.viewport;
            if width == 0 || height == 0 || self.surface_size == Some((width, height)) {
                return;
            }
            let Some(session) = self.session.as_ref() else {
                return;
            };
            self.surface_size = Some((width, height));
            if let Err(error) = session.set_surface_size(width, height) {
                let message = format!(
                    "surface: engine_set_surface_size failed: result={}, error={}",
                    error.result.unwrap_or(-5),
                    session.last_error()
                );
                if self.last_surface_error.as_deref() != Some(message.as_str()) {
                    self.last_surface_error = Some(message.clone());
                    self.log(message);
                }
            } else {
                self.last_surface_error = None;
                self.log(format!("surface resized: {width}x{height} (dpr=1.00)"));
            }
        }
    }

    fn drain_logs(&mut self) -> bool {
        let mut chunks = Vec::new();
        if let Some(session) = self.session.as_ref() {
            for _ in 0..8 {
                let raw = session.drain_startup_logs();
                if raw.is_empty() {
                    break;
                }
                chunks.push(raw);
            }
        }
        let mut changed = false;
        for raw in chunks {
            for line in raw.split('\n') {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    self.log(trimmed);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self.phase.is_loading() && self.started_at.elapsed() > STARTUP_TIMEOUT {
            let waited = STARTUP_TIMEOUT.as_secs();
            let phase = match self.phase {
                KrkrRuntimePhase::Initializing => "准备运行环境",
                KrkrRuntimePhase::Creating => "创建引擎",
                _ => "打开游戏",
            };
            self.fail(format!(
                "游戏启动超时：引擎在 {waited} 秒内未完成{phase}。请查看上方启动日志后重试或返回。"
            ));
            return true;
        }
        match self.phase {
            KrkrRuntimePhase::Opening => {
                changed |= self.drain_logs();
                let action = self.session.as_ref().and_then(|session| {
                    session.startup_state().map(|state| {
                        if EngineSession::is_startup_succeeded(state) {
                            2_u8
                        } else if EngineSession::is_startup_failed(state) {
                            3_u8
                        } else {
                            0_u8
                        }
                    })
                });
                let Some(action) = action else {
                    return changed;
                };
                if action == 2 {
                    self.log("engine_open_game => OK");
                    let fps_value = if self.settings.fps_limit_enabled {
                        self.settings.target_fps.clamp(1, 360)
                    } else {
                        0
                    };
                    self.log(format!(
                        "Setting fps_limit={fps_value} (enabled={}, target={})",
                        self.settings.fps_limit_enabled, self.settings.target_fps
                    ));
                    if let Some(session) = self.session.as_ref() {
                        let _ = session.set_option("fps_limit", &fps_value.to_string());
                        let _ = session.resume();
                    }
                    self.phase = KrkrRuntimePhase::Running;
                    self.last_tick_at = Some(now);
                    self.ensure_surface_size();
                    #[cfg(not(target_os = "android"))]
                    self.refresh_embedded_media_state();
                    return true;
                }
                if action == 3 {
                    let message = format!(
                        "engine_open_game failed: error={}",
                        self.session
                            .as_ref()
                            .map(EngineSession::last_error)
                            .unwrap_or_default()
                    );
                    self.fail(message);
                    return true;
                }
            }
            KrkrRuntimePhase::Running => {
                #[cfg(target_os = "android")]
                {
                    changed |= self.poll_mobile(now);
                    if self.mobile.paused {
                        return changed;
                    }
                }
                changed |= self.step_runtime(now);
                changed |= self.poll_embedded_translation();
                let auto_enabled = self
                    .overlay
                    .settings
                    .screen_translation
                    .auto_translate_enabled
                    && self
                        .overlay
                        .settings
                        .screen_translation
                        .active_profile()
                        .is_some();
                if !auto_enabled {
                    self.auto_translate_last_at = now;
                } else if self.translation_receiver.is_none() {
                    let interval = self
                        .overlay
                        .settings
                        .screen_translation
                        .auto_translate_interval_seconds
                        .clamp(1, 15) as u64;
                    if now.duration_since(self.auto_translate_last_at)
                        >= Duration::from_secs(interval)
                    {
                        self.auto_translate_last_at = now;
                        let had_error = self.overlay.translation_error.is_some();
                        self.start_embedded_translation(false);
                        changed |= had_error != self.overlay.translation_error.is_some();
                    }
                }
            }
            KrkrRuntimePhase::Initializing | KrkrRuntimePhase::Creating => {
                changed |= self.drain_logs();
            }
            KrkrRuntimePhase::Failed | KrkrRuntimePhase::Exited => {}
        }
        changed
    }

    fn step_runtime(&mut self, now: Instant) -> bool {
        self.ensure_surface_size();
        let delta_ms = self
            .last_tick_at
            .map(|last| now.duration_since(last).as_millis().clamp(1, 100) as u32)
            .unwrap_or(16);
        self.last_tick_at = Some(now);
        let Some(tick_result) = self.session.as_ref().map(|session| session.tick(delta_ms)) else {
            return false;
        };
        if let Err(error) = tick_result {
            let last_error = self
                .session
                .as_ref()
                .map(|session| session.last_error())
                .unwrap_or_default();
            if krkr_engine::is_termination_error(&last_error) {
                self.log(format!(
                    "Tick ended: result={}, error={last_error}",
                    error.result.unwrap_or(-5)
                ));
                self.phase = KrkrRuntimePhase::Exited;
                return true;
            }
            self.fail(format!(
                "engine_tick failed: {} ({last_error})",
                error.result.unwrap_or(-5)
            ));
            return true;
        }
        let Some(rendered) = self.session.as_ref().map(EngineSession::frame_rendered) else {
            return false;
        };
        if !rendered {
            return false;
        }
        if self.renderer_info.is_empty() {
            self.renderer_info = self
                .session
                .as_ref()
                .map(EngineSession::renderer_info)
                .unwrap_or_default();
            if !self.renderer_info.is_empty() {
                self.log(format!("Renderer: {}", self.renderer_info));
            }
        }
        let previous_serial = self.frame.as_ref().map(|frame| frame.frame_serial);
        match self.read_engine_frame() {
            Ok(Some(frame)) if previous_serial != Some(frame.frame_serial) => {
                #[cfg(target_os = "android")]
                self.mobile.present(now);
                self.frame = Some(frame);
                let mut metrics = RuntimeOverlayMetrics::default();
                metrics.running = true;
                self.overlay.update_metrics(metrics);
                true
            }
            Ok(_) => false,
            Err(error) => {
                let message = format!(
                    "surface: engine_read_frame_rgba failed: result={}, error={}",
                    error.result.unwrap_or(-5),
                    error.message
                );
                if self.last_surface_error.as_deref() != Some(message.as_str()) {
                    self.last_surface_error = Some(message.clone());
                    self.log(message);
                }
                false
            }
        }
    }

    fn read_engine_frame(&mut self) -> Result<Option<EngineFrame>, EngineError> {
        #[cfg(target_os = "android")]
        if self.uses_window_surface() {
            return self.read_android_frame().map_err(|message| EngineError {
                result: None,
                message,
            });
        }
        self.session
            .as_mut()
            .map(EngineSession::read_frame)
            .unwrap_or(Ok(None))
    }

    #[cfg(target_os = "android")]
    fn read_android_frame(&self) -> Result<Option<EngineFrame>, String> {
        let (width, height) = self.android_surface_size;
        let byte_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "Android KRKR frame size overflow".to_owned())?;
        let mut pixels = vec![0_u8; byte_len];
        if !crate::android_host::read_krkr_frame(&mut pixels)? {
            return Ok(None);
        }
        let frame_serial = self
            .frame
            .as_ref()
            .map_or(1, |frame| frame.frame_serial.saturating_add(1));
        Ok(Some(EngineFrame {
            width: u16::try_from(width).map_err(|_| "Android KRKR frame width overflow")?,
            height: u16::try_from(height).map_err(|_| "Android KRKR frame height overflow")?,
            frame_serial,
            rgba: std::sync::Arc::from(pixels),
        }))
    }

    fn embedded_window_handle(&self) -> isize {
        #[cfg(windows)]
        {
            return crate::windows_runtime_targets::find_main_window_for_process(
                std::process::id(),
                false,
                &std::collections::HashMap::new(),
            )
            .unwrap_or(0);
        }
        #[cfg(not(windows))]
        {
            return 0;
        }
    }

    fn refresh_embedded_media_state(&mut self) {
        self.overlay.media_controls_loading = true;
        let process_id = std::process::id();
        let window = self.embedded_window_handle();
        let audio = self.media_control.read_audio(process_id);
        let brightness = self.media_control.read_brightness(window);
        let mut failure = None;
        match audio {
            Ok(audio) => self.overlay.audio_state = audio,
            Err(error) => failure = Some(error),
        }
        match brightness {
            Ok(brightness) => self.overlay.brightness_state = brightness,
            Err(error) => {
                if failure.is_none() {
                    failure = Some(error);
                }
            }
        }
        self.overlay.media_controls_loading = false;
        if let Some(error) = failure {
            self.overlay.set_error(error);
        }
    }

    fn start_embedded_translation(&mut self, force: bool) {
        if self.translation_receiver.is_some() {
            return;
        }
        let Some(profile) = self
            .overlay
            .settings
            .screen_translation
            .active_profile()
            .cloned()
        else {
            self.overlay
                .set_translation_error("请先在启动器设置中添加并启用屏幕翻译 API。");
            return;
        };
        let needs_api_key = profile.provider != "luna-http";
        let api_key = if needs_api_key {
            match crate::translation_secret_store::TranslationSecretStore::default_store()
                .read_api_key(&profile.id)
            {
                Ok(key) => key,
                Err(error) => {
                    self.overlay.set_translation_error(error);
                    return;
                }
            }
        } else {
            None
        };
        if needs_api_key
            && api_key
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
        {
            self.overlay.set_translation_error("尚未保存 API 密钥。");
            return;
        }
        let Some(frame) = self.frame.as_ref() else {
            self.overlay
                .set_translation_error("当前没有可翻译的引擎帧。");
            return;
        };
        let width = u32::from(frame.width);
        let height = u32::from(frame.height);
        let rgba = frame.rgba.to_vec();
        self.overlay.set_translation_loading();
        let profile_name = profile.display_name();
        let last_hash = self.last_translation_hash.clone();
        let last_result = self.last_translation_result.clone();
        let (sender, receiver) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("must-you-embedded-screen-translation".into())
            .spawn(move || {
                let outcome = crate::screen_translation::translate_screen_rgba(
                    &profile,
                    api_key.as_deref(),
                    rgba,
                    width,
                    height,
                    force,
                    last_hash.as_deref(),
                    last_result.as_ref(),
                )
                .map(|outcome| (profile_name, outcome));
                let _ = sender.send(outcome);
            });
        match spawn {
            Ok(_) => self.translation_receiver = Some(receiver),
            Err(error) => self
                .overlay
                .set_translation_error(format!("无法启动屏幕翻译：{error}")),
        }
    }

    fn apply_embedded_translation(&mut self, profile_name: &str, result: RuntimeTranslationResult) {
        self.overlay.set_translation_result(result);
        self.overlay
            .set_feedback(format!("屏幕翻译完成 · {profile_name}"));
    }

    fn poll_embedded_translation(&mut self) -> bool {
        let Some(receiver) = self.translation_receiver.take() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok((profile_name, TranslationOutcome::Fresh { image_hash, result }))) => {
                self.last_translation_hash = Some(image_hash);
                self.last_translation_result = Some(result.clone());
                self.apply_embedded_translation(&profile_name, result);
                true
            }
            Ok(Ok((profile_name, TranslationOutcome::Deduped))) => {
                if let Some(result) = self.last_translation_result.clone() {
                    self.apply_embedded_translation(&profile_name, result);
                    true
                } else {
                    false
                }
            }
            Ok(Err(error)) => {
                self.overlay.set_translation_error(error);
                true
            }
            Err(TryRecvError::Empty) => {
                self.translation_receiver = Some(receiver);
                false
            }
            Err(TryRecvError::Disconnected) => {
                self.overlay.set_translation_error("屏幕翻译线程提前退出。");
                true
            }
        }
    }

    pub fn handle_command(&mut self, command: &Command) -> KrkrUiOutcome {
        #[cfg(target_os = "android")]
        if self.phase == KrkrRuntimePhase::Running
            && let Some(outcome) = self.mobile_command(command)
        {
            return outcome;
        }
        match command {
            Command::Back => {
                if self.phase == KrkrRuntimePhase::Running
                    && let Err(error) = self.media_control.restore_all()
                {
                    self.overlay.set_error(error);
                    return KrkrUiOutcome::Changed;
                }
                return KrkrUiOutcome::Back;
            }
            Command::Click { key } if key == "game-launch-cancel" && self.phase.is_loading() => {
                return KrkrUiOutcome::Back;
            }
            Command::Click { key } if key == "game-launch-back" => {
                return KrkrUiOutcome::Back;
            }
            Command::Click { key } if key == "game-launch-retry" && self.phase.is_terminal() => {
                self.restart();
                return KrkrUiOutcome::Changed;
            }
            _ => {}
        }
        if self.phase != KrkrRuntimePhase::Running {
            return KrkrUiOutcome::Unchanged;
        }
        let action = self.overlay.handle_command(command);
        match action {
            RuntimeOverlayAction::None => KrkrUiOutcome::Unchanged,
            RuntimeOverlayAction::Resize => KrkrUiOutcome::Changed,
            RuntimeOverlayAction::FocusGame => {
                self.overlay.expanded = false;
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::CloseSession => {
                if let Err(error) = self.media_control.restore_all() {
                    self.overlay.set_error(error);
                    KrkrUiOutcome::Changed
                } else {
                    KrkrUiOutcome::Back
                }
            }
            RuntimeOverlayAction::ToggleFullscreen => KrkrUiOutcome::Fullscreen,
            RuntimeOverlayAction::SendKeys(keys) => {
                let result = dispatch_virtual_chord(&keys, |code, pressed| {
                    let session = self.session.as_ref().ok_or("游戏会话未启动")?;
                    let kind = if pressed { INPUT_KEY_DOWN } else { INPUT_KEY_UP };
                    session
                        .send_input(key_input(kind, code, 0))
                        .map_err(|error| error.message)
                });
                match result {
                    Ok(()) => self.overlay.set_feedback("已发送虚拟按键"),
                    Err(message) => self.overlay.set_error(message),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::SaveScreenshot => {
                match self.save_screenshot() {
                    Ok(path) => self
                        .overlay
                        .set_feedback(format!("截图已保存：{}", path.display())),
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::SetPriority(priority) => {
                match set_process_priority(std::process::id(), &priority) {
                    Ok(()) => self.overlay.set_feedback(format!(
                        "游戏进程优先级已设为 {}",
                        priority_label(&priority)
                    )),
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::CopyText(text) => {
                match crate::clipboard::set_text(&text) {
                    Ok(()) => self.overlay.set_feedback("译文已复制"),
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::RefreshMedia => {
                self.refresh_embedded_media_state();
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::CommitAudioVolume(volume) => {
                let process_id = std::process::id();
                match self.media_control.set_audio_volume(process_id, volume) {
                    Ok(applied) if applied.available => {
                        let percent = (applied.volume * 100.0).round() as i32;
                        self.overlay.audio_state = applied;
                        self.overlay
                            .set_feedback(format!("游戏音量已设为 {percent}%"));
                    }
                    Ok(applied) => {
                        let reason = if applied.reason.is_empty() {
                            "未检测到游戏音频会话".to_owned()
                        } else {
                            applied.reason.clone()
                        };
                        self.overlay.audio_state = applied;
                        self.overlay.set_error(reason);
                    }
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::CommitBrightness(brightness) => {
                let window = self.embedded_window_handle();
                match self.media_control.set_brightness(window, brightness) {
                    Ok(applied) if applied.available => {
                        let percent = (applied.brightness * 100.0).round() as i32;
                        self.overlay.brightness_state = applied;
                        self.overlay
                            .set_feedback(format!("显示器亮度已设为 {percent}%"));
                    }
                    Ok(applied) => {
                        let reason = if applied.reason.is_empty() {
                            "当前游戏显示器不支持亮度控制".to_owned()
                        } else {
                            applied.reason.clone()
                        };
                        self.overlay.brightness_state = applied;
                        self.overlay.set_error(reason);
                    }
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::RestoreMedia => {
                match self.media_control.restore_all() {
                    Ok(()) => {
                        self.overlay.set_feedback("会话音量与显示器亮度已恢复");
                        self.refresh_embedded_media_state();
                    }
                    Err(error) => self.overlay.set_error(error),
                }
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::TranslateScreen { .. } => {
                self.start_embedded_translation(true);
                KrkrUiOutcome::Changed
            }
            RuntimeOverlayAction::FocusLauncher => {
                self.overlay.expanded = false;
                KrkrUiOutcome::Changed
            }
        }
    }

    pub fn sync_paint(&mut self, snapshot: &rustui::core::Snapshot) -> bool {
        #[cfg(target_os = "android")]
        if let Some(editor) = &mut self.mobile.editor {
            return editor.sync_geometry(snapshot);
        }
        if self.phase == KrkrRuntimePhase::Running {
            self.overlay.sync_priority_trigger(snapshot)
        } else {
            false
        }
    }

    fn overlay_contains_cursor(&self, logical_width: f32, logical_height: f32) -> bool {
        #[cfg(target_os = "android")]
        {
            self.mobile_contains_pointer(logical_width, logical_height)
        }
        #[cfg(not(target_os = "android"))]
        {
            if self.overlay.expanded || self.overlay.priority_menu.overlay_visible() {
                return true;
            }
            let (overlay_width, overlay_height) = self.overlay.logical_size();
            let left = if self.settings.runtime_menu_dock_side == "left" {
                16.0
            } else {
                (logical_width - overlay_width - 16.0).max(0.0)
            };
            let top = 16.0;
            let (x, y) = self.cursor_logical;
            x >= f64::from(left)
                && x <= f64::from(left + overlay_width)
                && y >= f64::from(top)
                && y <= f64::from(top + overlay_height)
                && y <= f64::from(logical_height)
        }
    }

    fn overlay_can_capture_pointer(&self, logical_width: f32, logical_height: f32) -> bool {
        self.overlay.expanded
            || self.overlay.priority_menu.overlay_visible()
            || self.overlay_contains_cursor(logical_width, logical_height)
    }

    fn current_surface_size(&self) -> Option<(u32, u32)> {
        self.frame
            .as_ref()
            .map(|frame| (u32::from(frame.width), u32::from(frame.height)))
            .or(self.surface_size)
    }

    fn map_pointer_to_surface(
        &self,
        local_x: f64,
        local_y: f64,
        output_logical_width: f32,
        output_logical_height: f32,
        dpr: f64,
    ) -> (f64, f64, f64, f64) {
        let dpr = dpr.max(0.01);
        let Some((physical_width, physical_height)) = self.current_surface_size() else {
            return (local_x * dpr, local_y * dpr, dpr, dpr);
        };
        if physical_width == 0
            || physical_height == 0
            || output_logical_width <= 0.0
            || output_logical_height <= 0.0
        {
            return (local_x * dpr, local_y * dpr, dpr, dpr);
        }
        let physical_width = f64::from(physical_width);
        let physical_height = f64::from(physical_height);
        let source_logical_width = physical_width / dpr;
        let source_logical_height = physical_height / dpr;
        let (destination_width, destination_height) = if self.settings.screen_adaptive_enabled {
            let scale = (f64::from(output_logical_width) / source_logical_width)
                .min(f64::from(output_logical_height) / source_logical_height);
            (source_logical_width * scale, source_logical_height * scale)
        } else {
            (
                f64::from(output_logical_width),
                f64::from(output_logical_height),
            )
        };
        if destination_width <= 0.0 || destination_height <= 0.0 {
            return (local_x * dpr, local_y * dpr, dpr, dpr);
        }
        let destination_left = (f64::from(output_logical_width) - destination_width) * 0.5;
        let destination_top = (f64::from(output_logical_height) - destination_height) * 0.5;
        let destination_right = destination_left + destination_width;
        let destination_bottom = destination_top + destination_height;
        let clamped_x = local_x.clamp(destination_left, destination_right);
        let clamped_y = local_y.clamp(destination_top, destination_bottom);
        let delta_scale_x = physical_width / destination_width;
        let delta_scale_y = physical_height / destination_height;
        let max_x = (physical_width - 1.0).max(0.0);
        let max_y = (physical_height - 1.0).max(0.0);
        (
            ((clamped_x - destination_left) * delta_scale_x).clamp(0.0, max_x),
            ((clamped_y - destination_top) * delta_scale_y).clamp(0.0, max_y),
            delta_scale_x,
            delta_scale_y,
        )
    }

    pub fn handle_event(&mut self, event: &AppEvent, scale: f64) -> bool {
        let logical_width = self.viewport.0 as f32 / scale.max(0.01) as f32;
        let logical_height = self.viewport.1 as f32 / scale.max(0.01) as f32;
        #[cfg(target_os = "android")]
        if let Some(changed) = self.mobile_event(event, logical_width, logical_height, scale) {
            return changed;
        }
        match event {
            AppEvent::Opened { width, height, .. } | AppEvent::Resized { width, height } => {
                self.set_viewport(*width, *height);
                false
            }
            AppEvent::CursorMoved { x, y } => {
                let previous = self.cursor_logical;
                self.cursor_logical = (*x, *y);
                if self.phase == KrkrRuntimePhase::Running
                    && !self.overlay_can_capture_pointer(logical_width, logical_height)
                {
                    let modifiers = self.pressed.modifiers();
                    let (pointer_x, pointer_y, delta_scale_x, delta_scale_y) =
                        self.map_pointer_to_surface(*x, *y, logical_width, logical_height, scale);
                    let event = pointer_input(
                        INPUT_POINTER_MOVE,
                        pointer_x,
                        pointer_y,
                        (x - previous.0) * delta_scale_x,
                        (y - previous.1) * delta_scale_y,
                        0,
                        0,
                        modifiers,
                    );
                    self.send_input(event);
                }
                false
            }
            AppEvent::MouseInput { button, state } => {
                if self.phase != KrkrRuntimePhase::Running
                    || self.overlay_can_capture_pointer(logical_width, logical_height)
                {
                    return false;
                }
                let index = mouse_button_index(*button);
                let (x, y, _, _) = self.map_pointer_to_surface(
                    self.cursor_logical.0,
                    self.cursor_logical.1,
                    logical_width,
                    logical_height,
                    scale,
                );
                match state {
                    ButtonState::Pressed => {
                        self.pressed.buttons.insert(index);
                        let modifiers = self.pressed.modifiers();
                        let event =
                            pointer_input(INPUT_POINTER_DOWN, x, y, 0.0, 0.0, 0, index, modifiers);
                        self.send_input(event);
                    }
                    ButtonState::Released => {
                        self.pressed.buttons.remove(&index);
                        let modifiers = self.pressed.modifiers();
                        let event =
                            pointer_input(INPUT_POINTER_UP, x, y, 0.0, 0.0, 0, index, modifiers);
                        self.send_input(event);
                    }
                }
                false
            }
            AppEvent::MouseWheel {
                delta_x,
                delta_y,
                unit,
                ..
            } => {
                if self.phase != KrkrRuntimePhase::Running
                    || self.overlay_can_capture_pointer(logical_width, logical_height)
                {
                    return false;
                }
                let factor = if *unit == ScrollUnit::Lines {
                    40.0
                } else {
                    1.0
                };
                let (pointer_x, pointer_y, delta_scale_x, delta_scale_y) = self
                    .map_pointer_to_surface(
                        self.cursor_logical.0,
                        self.cursor_logical.1,
                        logical_width,
                        logical_height,
                        scale,
                    );
                let event = pointer_input(
                    INPUT_POINTER_SCROLL,
                    pointer_x,
                    pointer_y,
                    *delta_x * factor * delta_scale_x,
                    -*delta_y * factor * delta_scale_y,
                    0,
                    0,
                    self.pressed.modifiers(),
                );
                self.send_input(event);
                false
            }
            AppEvent::Touch {
                id, phase, x, y, ..
            } => {
                self.on_surface_touch(
                    *id,
                    *phase,
                    (*x, *y),
                    (logical_width, logical_height),
                    scale,
                );
                false
            }
            AppEvent::KeyboardInput {
                key,
                physical_key,
                is_synthetic,
                state,
                text,
                ..
            } => {
                if self.phase != KrkrRuntimePhase::Running
                    || *is_synthetic
                    || self.overlay.expanded
                    || self.overlay.priority_menu.overlay_visible()
                {
                    return false;
                }
                let code = key_code_for_event(key, physical_key, text.as_deref());
                if code == 0 {
                    return false;
                }
                let pressed = *state == ButtonState::Pressed;
                let changed = if pressed {
                    self.pressed.keys.insert(code)
                } else {
                    self.pressed.keys.remove(&code)
                };
                if !changed {
                    return false;
                }
                self.send_logical_key(code, pressed);
                if pressed && key == &Key::Named("Escape".into()) {
                    self.send_input(key_input(INPUT_BACK, code, 0));
                }
                false
            }
            AppEvent::Focused(false) => {
                self.release_inputs();
                false
            }
            _ => false,
        }
    }

    fn send_logical_key(&self, code: i32, pressed: bool) {
        let event_type = if pressed {
            INPUT_KEY_DOWN
        } else {
            INPUT_KEY_UP
        };
        self.send_input(key_input(event_type, code, 0));
    }

    fn send_input(&self, event: krkr_engine::EngineInputEvent) {
        if let Some(session) = self.session.as_ref() {
            if let Err(error) = session.send_input(event) {
                eprintln!("KRKR input dispatch failed: {}", error.message);
            }
        }
    }

    fn release_inputs(&mut self) {
        #[cfg(target_os = "android")]
        self.release_controls();
        self.release_touches();
        let keys: Vec<i32> = self.pressed.keys.drain().collect();
        for code in keys {
            self.send_logical_key(code, false);
        }
        let buttons: Vec<i32> = self.pressed.buttons.drain().collect();
        for button in buttons {
            self.send_input(pointer_input(
                INPUT_POINTER_UP,
                0.0,
                0.0,
                0.0,
                0.0,
                0,
                button,
                0,
            ));
        }
    }

    fn save_screenshot(&self) -> Result<PathBuf, String> {
        let frame = self.frame.as_ref().ok_or("当前没有可保存的引擎帧")?;
        let directory = screenshot_directory()?;
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("无法创建截图目录：{error}"))?;
        let now =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let filename = format!(
            "gamelaucher-windows-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}-{}.png",
            now.year(),
            now.month() as u8,
            now.day(),
            now.hour(),
            now.minute(),
            now.second(),
            now.millisecond(),
            std::process::id()
        );
        let path = directory.join(filename);
        image::save_buffer_with_format(
            &path,
            &frame.rgba,
            u32::from(frame.width),
            u32::from(frame.height),
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|error| format!("保存截图失败：{error}"))?;
        Ok(path)
    }

    pub fn view(&mut self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        match self.phase {
            KrkrRuntimePhase::Running => self.running_view(width, height, theme, font),
            KrkrRuntimePhase::Failed | KrkrRuntimePhase::Exited => {
                let mut dark_config = theme.config.clone();
                dark_config.dark = true;
                let dark_theme = Theme::new(dark_config);
                self.error_view(width, height, &dark_theme, font)
            }
            _ => {
                let mut dark_config = theme.config.clone();
                dark_config.dark = true;
                let dark_theme = Theme::new(dark_config);
                self.boot_log_view(width, height, &dark_theme, font)
            }
        }
    }

    fn boot_log_view(
        &self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let header_row = View::group(
            "game-boot-header-row",
            [
                View::new(
                    "game-boot-header-dot",
                    Widget::Surface {
                        color: ColorRole::Surface,
                        radius: 5.0,
                    },
                )
                .with_surface_color(if self.phase == KrkrRuntimePhase::Opening {
                    [255, 171, 64, 255]
                } else {
                    [105, 240, 174, 255]
                })
                .with_layout(Layout {
                    width: Some(10.0),
                    height: Some(10.0),
                    ..Layout::default()
                }),
                spacer("game-boot-header-gap", 10.0),
                measured_text(
                    "game-boot-phase-label",
                    self.phase_label(),
                    14.0,
                    ColorRole::OnSurface,
                    700.0,
                    1.0,
                    width - 190.0,
                    false,
                    false,
                    theme,
                    font,
                ),
                flex_spacer("game-boot-header-spacer"),
                measured_text(
                    "game-boot-native-runtime",
                    "native runtime",
                    12.0,
                    ColorRole::OnSurface,
                    400.0,
                    1.0,
                    120.0,
                    false,
                    true,
                    theme,
                    font,
                ),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            padding: 0.0,
            gap: 0.0,
            ..Layout::default()
        });
        let header = View::new(
            "game-boot-header",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([0, 0, 0, 255])
        .with_layout(Layout {
            width: Some(width),
            padding: 12.0,
            ..Layout::default()
        })
        .with_children([header_row]);
        let header_border = View::new(
            "game-boot-header-border",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([255, 255, 255, 26])
        .with_layout(Layout {
            width: Some(width),
            height: Some(1.0),
            ..Layout::default()
        });
        let game_path = View::new(
            "game-boot-path",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([255, 255, 255, 8])
        .with_layout(Layout {
            width: Some(width),
            padding: 8.0,
            ..Layout::default()
        })
        .with_children([measured_text(
            "game-boot-path-text",
            &self.display_path,
            12.0,
            ColorRole::OnSurface,
            400.0,
            1.0,
            (width - 32.0).max(1.0),
            false,
            true,
            theme,
            font,
        )]);

        let mut log_rows = Vec::new();
        let visible_start = self.logs.len().saturating_sub(40);
        for (index, line) in self.logs[visible_start..].iter().enumerate() {
            let is_error = line.contains("ERROR");
            let is_ok = line.contains("=> OK");
            let mut row = measured_text(
                &format!("game-boot-log-{index}"),
                line,
                12.0,
                if is_error {
                    ColorRole::Error
                } else if is_ok {
                    ColorRole::Tertiary
                } else {
                    ColorRole::OnSurface
                },
                400.0,
                1.4,
                (width - 24.0).max(1.0),
                false,
                !is_error && !is_ok,
                theme,
                font,
            );
            if !is_error && !is_ok {
                row = row.with_opacity(0.6);
            }
            log_rows.push(row);
        }
        if log_rows.is_empty() {
            log_rows.push(measured_text(
                "game-boot-waiting",
                "Waiting...",
                14.0,
                ColorRole::OnSurface,
                400.0,
                1.0,
                width - 24.0,
                false,
                true,
                theme,
                font,
            ));
        }
        let log_content = View::group("game-boot-log-content", log_rows).with_layout(Layout {
            width: Some((width - 24.0).max(1.0)),
            gap: 2.0,
            ..Layout::default()
        });
        let log_scroll = View::new("game-boot-log-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                padding: 12.0,
                ..Layout::default()
            })
            .with_children([log_content]);

        let notice_rows: Vec<View> = HEALTHY_GAME_NOTICE
            .iter()
            .enumerate()
            .map(|(index, line)| {
                centered(
                    &format!("game-boot-notice-row-{index}"),
                    measured_text(
                        &format!("game-boot-notice-{index}"),
                        line,
                        12.0,
                        ColorRole::OnSurface,
                        400.0,
                        1.45,
                        (width - 36.0).max(1.0),
                        false,
                        false,
                        theme,
                        font,
                    ),
                    width - 36.0,
                )
            })
            .collect();
        let notice = View::new(
            "game-boot-notice",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([30, 30, 34, 255])
        .with_layout(Layout {
            width: Some(width),
            padding: 12.0,
            gap: 6.0,
            ..Layout::default()
        })
        .with_children(notice_rows);

        let status_row = View::group(
            "game-boot-status-row",
            [
                measured_text(
                    "game-boot-cursor",
                    "█",
                    14.0,
                    ColorRole::Tertiary,
                    400.0,
                    1.0,
                    20.0,
                    false,
                    false,
                    theme,
                    font,
                ),
                spacer("game-boot-status-gap", 8.0),
                measured_text(
                    "game-boot-status",
                    if self.phase == KrkrRuntimePhase::Opening {
                        "Engine is loading game resources..."
                    } else {
                        "Preparing engine..."
                    },
                    12.0,
                    ColorRole::OnSurface,
                    400.0,
                    1.0,
                    (width - 180.0).max(1.0),
                    false,
                    true,
                    theme,
                    font,
                ),
                flex_spacer("game-boot-status-spacer"),
                View::new(
                    "game-launch-cancel",
                    Widget::HitTarget {
                        label: "Cancel".into(),
                    },
                )
                .with_layout(Layout {
                    width: Some(60.0),
                    height: Some(24.0),
                    ..Layout::default()
                })
                .with_children([measured_text(
                    "game-boot-cancel-label",
                    "Cancel",
                    12.0,
                    ColorRole::OnSurface,
                    400.0,
                    1.0,
                    56.0,
                    false,
                    true,
                    theme,
                    font,
                )]),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            padding: 0.0,
            gap: 0.0,
            ..Layout::default()
        });
        let status_border = View::new(
            "game-boot-status-border",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([255, 255, 255, 26])
        .with_layout(Layout {
            width: Some(width),
            height: Some(1.0),
            ..Layout::default()
        });
        let status = View::group("game-boot-status-footer", [status_border, status_row])
            .with_layout(Layout {
                width: Some(width),
                padding: 10.0,
                gap: 0.0,
                ..Layout::default()
            });

        View::new(
            "game-boot-page",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([0, 0, 0, 255])
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([header, header_border, game_path, log_scroll, notice, status])
    }

    fn error_view(&self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let error = self.error.as_deref().unwrap_or("Unknown error");
        let box_width = (width - 64.0).clamp(220.0, 720.0);
        let error_text = measured_text(
            "game-engine-error-message",
            error,
            13.0,
            ColorRole::OnSurface,
            400.0,
            1.0,
            (box_width - 32.0).max(1.0),
            false,
            true,
            theme,
            font,
        );
        let error_box = View::new(
            "game-engine-error-box",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 8.0,
            },
        )
        .with_surface_color([255, 255, 255, 26])
        .with_layout(Layout {
            width: Some(box_width),
            padding: 16.0,
            ..Layout::default()
        })
        .with_children([error_text]);
        let buttons = View::group(
            "game-engine-error-actions",
            [
                AppExpressiveButton::new("Back", ButtonStyle::Outlined)
                    .icon(MaterialIcon::ArrowBackRounded)
                    .view("game-launch-back"),
                AppExpressiveButton::new("Retry", ButtonStyle::Filled)
                    .icon(MaterialIcon::RefreshRounded)
                    .view("game-launch-retry"),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 16.0,
            ..Layout::default()
        });
        let column = View::group(
            "game-engine-error-column",
            [
                View::new(
                    "game-engine-error-icon",
                    Widget::Icon {
                        icon: MaterialIcon::ErrorOutline,
                        size: 64.0,
                        color: ColorRole::Error,
                    },
                ),
                spacer("game-engine-error-title-gap", 16.0),
                measured_text(
                    "game-engine-error-title",
                    "Engine Error",
                    20.0,
                    ColorRole::OnSurface,
                    700.0,
                    1.2,
                    box_width,
                    false,
                    false,
                    theme,
                    font,
                ),
                spacer("game-engine-error-box-gap", 12.0),
                error_box,
                spacer("game-engine-error-actions-gap", 24.0),
                buttons,
            ],
        )
        .with_layout(Layout {
            width: Some(box_width),
            gap: 0.0,
            ..Layout::default()
        });
        View::new(
            "game-engine-error-page",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([0, 0, 0, 255])
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            padding: 32.0,
            ..Layout::default()
        })
        .with_children([centered("game-engine-error-center", column, width)])
    }

    fn running_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let background = View::new(
            "game-engine-frame-background",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_surface_color([0, 0, 0, 255])
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        });
        let dpr = f64::from(self.viewport.0.max(1)) / f64::from(width.max(1.0));
        let placement = self.frame.as_ref().map(|frame| {
            surface_placement(
                width,
                height,
                frame.width,
                frame.height,
                self.settings.screen_adaptive_enabled,
                dpr,
            )
        });
        let frame_child = if let (Some(frame), Some(placement)) = (self.frame.as_ref(), placement) {
            View::new(
                "game-engine-frame",
                Widget::RasterImage {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba.clone(),
                },
            )
            .with_layout(Layout {
                width: Some(placement.width),
                height: Some(placement.height),
                absolute: Some(AbsolutePosition {
                    left: placement.left,
                    top: placement.top,
                }),
                ..Layout::default()
            })
        } else {
            View::new("game-engine-frame-waiting", Widget::Group).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            })
        };
        let surface = View::group("game-engine-frame-stage", [background, frame_child])
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            });
        let translation_layer = placement.and_then(|placement| {
            self.translation_overlay_view(placement, width, height, theme, font)
        });
        let mut children = vec![surface];
        if let Some(translation) = translation_layer {
            children.push(translation);
        }
        #[cfg(target_os = "android")]
        {
            self.mobile_running_view(children, width, height, theme, font)
        }
        #[cfg(not(target_os = "android"))]
        {
            let (overlay_width, overlay_height) = self.overlay.logical_size();
            let left = if self.settings.runtime_menu_dock_side == "left" {
                16.0
            } else {
                (width - overlay_width - 16.0).max(0.0)
            };
            let overlay_view = self
                .overlay
                .view(overlay_width, overlay_height, theme, font);
            let overlay_layer = View::new("game-engine-runtime-overlay-layer", Widget::Group)
                .with_layout(Layout {
                    width: Some(overlay_width),
                    height: Some(overlay_height),
                    absolute: Some(AbsolutePosition { left, top: 16.0 }),
                    ..Layout::default()
                })
                .with_children([overlay_view]);
            children.push(overlay_layer);
            let root = View::group("game-engine-running-page", children).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                direction: Direction::Column,
                gap: 0.0,
                ..Layout::default()
            });
            self.overlay
                .mount_priority_overlay(root, width, height, theme, font)
        }
    }

    fn translation_overlay_view(
        &self,
        placement: SurfacePlacement,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> Option<View> {
        if !self
            .overlay
            .settings
            .screen_translation
            .replace_text_regions_enabled
        {
            return None;
        }
        let result = self.overlay.translation_result.as_ref()?;
        let max_regions = self
            .overlay
            .settings
            .screen_translation
            .max_overlay_regions
            .clamp(1, 32) as usize;
        let mut children = Vec::new();
        for (index, region) in result
            .regions
            .iter()
            .filter(|region| {
                matches!(
                    region.coordinate_source.as_str(),
                    "local-ocr" | "provider-bbox"
                ) && !region.source_text.is_empty()
                    && !region.translated_text.is_empty()
            })
            .take(max_regions)
            .enumerate()
        {
            let x = if region.x.is_finite() {
                region.x.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let y = if region.y.is_finite() {
                region.y.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let normalized_width = if region.width.is_finite() {
                region.width.clamp(0.000_001, (1.0 - x).max(0.000_001))
            } else {
                0.000_001
            };
            let normalized_height = if region.height.is_finite() {
                region.height.clamp(0.000_001, (1.0 - y).max(0.000_001))
            } else {
                0.000_001
            };
            let left = placement.left + x as f32 * placement.width;
            let top = placement.top + y as f32 * placement.height;
            let region_width = (normalized_width as f32 * placement.width).max(1.0);
            let region_height = (normalized_height as f32 * placement.height).max(1.0);
            let font_size = (region_height * 0.50).clamp(11.0, 24.0);
            let text = measured_text(
                &format!("game-engine-translation-text-{index}"),
                &region.translated_text,
                font_size,
                ColorRole::OnSurface,
                500.0,
                1.15,
                (region_width - 12.0).max(1.0),
                true,
                false,
                theme,
                font,
            );
            let box_view = View::new(
                format!("game-engine-translation-region-{index}"),
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 4.0,
                },
            )
            .with_surface_color([18, 19, 23, 236])
            .with_layout(Layout {
                width: Some(region_width),
                height: Some(region_height),
                padding: 6.0,
                absolute: Some(AbsolutePosition { left, top }),
                ..Layout::default()
            })
            .with_children([text]);
            children.push(box_view);
        }
        if children.is_empty() {
            return None;
        }
        Some(
            View::group("game-engine-translation-layer", children).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            }),
        )
    }
}

impl Drop for KrkrRuntimeUi {
    fn drop(&mut self) {
        let _ = self.media_control.restore_all();
        self.session = None;
        #[cfg(target_os = "android")]
        let _ = crate::android_host::release_krkr_surface();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SurfacePlacement {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

fn surface_placement(
    output_width: f32,
    output_height: f32,
    source_width: u16,
    source_height: u16,
    screen_adaptive: bool,
    dpr: f64,
) -> SurfacePlacement {
    if !screen_adaptive {
        return SurfacePlacement {
            left: 0.0,
            top: 0.0,
            width: output_width,
            height: output_height,
        };
    }
    if source_width == 0 || source_height == 0 {
        return SurfacePlacement {
            left: 0.0,
            top: 0.0,
            width: output_width,
            height: output_height,
        };
    }
    let dpr = dpr.max(0.01);
    let source_logical_width = f64::from(source_width) / dpr;
    let source_logical_height = f64::from(source_height) / dpr;
    let scale = (f64::from(output_width) / source_logical_width)
        .min(f64::from(output_height) / source_logical_height);
    let width = (source_logical_width * scale) as f32;
    let height = (source_logical_height * scale) as f32;
    SurfacePlacement {
        left: ((output_width - width) * 0.5).max(0.0),
        top: ((output_height - height) * 0.5).max(0.0),
        width,
        height,
    }
}

fn runtime_option_pairs(settings: &AppSettings) -> Vec<(&'static str, String)> {
    let render_queue_mode = normalized_choice(
        &settings.render_queue_mode,
        &["auto", "low-latency", "throughput"],
        "auto",
    );
    let thread_policy = normalized_choice(
        &settings.thread_policy,
        &["auto", "performance", "balanced", "efficiency"],
        "auto",
    );
    let cpu_affinity_mode = normalized_choice(
        &settings.cpu_affinity_mode,
        &["auto", "big-cores", "all-cores", "little-cores"],
        "auto",
    );
    let texture_cache_mode = normalized_choice(
        &settings.texture_cache_mode,
        &["balanced", "aggressive", "conservative"],
        "balanced",
    );
    let profile = if settings.low_memory_mode || settings.battery_saver_mode {
        "balanced"
    } else {
        "aggressive"
    };
    let log_interval_ms = if settings.low_memory_mode {
        45_000
    } else if settings.battery_saver_mode {
        30_000
    } else {
        12_000
    };
    let psb_cache_mb = if settings.low_memory_mode {
        48
    } else if texture_cache_mode == "conservative" {
        64
    } else if texture_cache_mode == "aggressive" {
        192
    } else if settings.low_latency_mode {
        160
    } else {
        128
    };
    let psb_cache_entries = if settings.low_memory_mode {
        384
    } else if texture_cache_mode == "conservative" {
        512
    } else if texture_cache_mode == "aggressive" {
        1536
    } else if settings.low_latency_mode {
        1280
    } else {
        1024
    };
    let archive_cache_count = if settings.low_memory_mode {
        8
    } else if settings.battery_saver_mode {
        10
    } else if settings.low_latency_mode {
        24
    } else {
        20
    };
    let autopath_cache_count = if settings.low_memory_mode {
        64
    } else if settings.battery_saver_mode {
        96
    } else if settings.low_latency_mode {
        224
    } else {
        192
    };
    let upscale = normalized_choice(
        &settings.upscale_mode,
        &[
            "off",
            "fsr1",
            "nearest",
            "bilinear",
            "sharp3x3",
            "edge-adaptive",
            "lanczos2",
        ],
        "off",
    );
    let interpolation = normalized_choice(
        &settings.frame_interpolation_mode,
        &[
            "off",
            "frame-blend",
            "motion-adaptive",
            "block-motion",
            "motion-2x",
        ],
        "off",
    );
    let synthetic = synthetic_frame_policy(settings);
    vec![
        ("render_queue_mode", render_queue_mode),
        ("thread_policy", thread_policy),
        ("cpu_affinity_mode", cpu_affinity_mode),
        ("texture_cache_mode", texture_cache_mode),
        (
            "low_memory_mode",
            if settings.low_memory_mode { "1" } else { "0" }.into(),
        ),
        (
            "package_size_optimization",
            if settings.package_size_optimization_enabled {
                "1"
            } else {
                "0"
            }
            .into(),
        ),
        ("memory_profile", profile.into()),
        ("memory_budget_mb", "0".into()),
        ("memory_log_interval_ms", log_interval_ms.to_string()),
        ("psb_cache_mb", psb_cache_mb.to_string()),
        ("psb_cache_entries", psb_cache_entries.to_string()),
        ("archive_cache_count", archive_cache_count.to_string()),
        ("autopath_cache_count", autopath_cache_count.to_string()),
        ("upscale_mode", upscale),
        ("frame_interpolation_mode", interpolation),
        (
            "frame_interpolation_target_fps",
            synthetic.target_fps.to_string(),
        ),
        (
            "frame_interpolation_synthetic_budget",
            synthetic.synthetic_per_real.to_string(),
        ),
        (
            "frame_interpolation_max_source_gap",
            synthetic.max_serial_gap.to_string(),
        ),
        (
            "frame_interpolation_drop_late",
            if synthetic.drop_late { "1" } else { "0" }.into(),
        ),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyntheticFramePolicy {
    target_fps: i32,
    synthetic_per_real: i32,
    max_serial_gap: i32,
    drop_late: bool,
}

fn synthetic_frame_policy(settings: &AppSettings) -> SyntheticFramePolicy {
    let interpolation = normalized_choice(
        &settings.frame_interpolation_mode,
        &[
            "off",
            "frame-blend",
            "motion-adaptive",
            "block-motion",
            "motion-2x",
        ],
        "off",
    );
    // Flutter's enhancement profile has a synthetic alpha profile only for
    // `frame-blend`; the remaining modes are forwarded to the native engine
    // while its overlay pipeline publishes zero synthetic slots.
    if interpolation != "frame-blend" {
        return SyntheticFramePolicy {
            target_fps: 0,
            synthetic_per_real: 0,
            max_serial_gap: 2,
            drop_late: false,
        };
    }
    let target_override =
        if [0, 60, 90, 120, 144, 165, 240].contains(&settings.frame_interpolation_target_fps) {
            settings.frame_interpolation_target_fps
        } else {
            0
        };
    let target_fps = if target_override > 0 {
        target_override.clamp(30, 240)
    } else {
        60
    };
    let normalized_budget = if settings.frame_interpolation_synthetic_budget < -1 {
        -1
    } else {
        settings.frame_interpolation_synthetic_budget.clamp(-1, 4)
    };
    let max_gap_override = if [0, 1, 2, 3, 4].contains(&settings.frame_interpolation_max_source_gap)
        && settings.frame_interpolation_max_source_gap > 0
    {
        settings.frame_interpolation_max_source_gap.clamp(1, 4)
    } else {
        0
    };
    let drop_override = match settings
        .frame_interpolation_drop_late_mode
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "drop" => Some(true),
        "keep" => Some(false),
        _ => None,
    };
    let drop_late = drop_override.unwrap_or(settings.low_latency_mode);
    let enabled = normalized_budget != 0;
    let synthetic_per_real = if !enabled {
        0
    } else if normalized_budget >= 0 {
        normalized_budget
    } else {
        // frame-blend has interpolationMultiplier = 2.
        1
    };
    let max_serial_gap = if max_gap_override > 0 {
        max_gap_override
    } else if drop_late && target_fps > 60 {
        1
    } else {
        2
    };
    SyntheticFramePolicy {
        target_fps,
        synthetic_per_real,
        max_serial_gap,
        drop_late,
    }
}

fn normalized_choice(value: &str, allowed: &[&str], fallback: &str) -> String {
    let lower = value.trim().to_ascii_lowercase();
    if allowed.contains(&lower.as_str()) {
        lower
    } else {
        fallback.to_owned()
    }
}

fn dispatch_virtual_chord(
    keys: &[i32],
    mut send: impl FnMut(i32, bool) -> Result<(), String>,
) -> Result<(), String> {
    let mut logical = Vec::with_capacity(keys.len());
    for &vk in keys {
        let code = krkr_engine::logical_key_from_virtual_key(vk);
        if code != 0 && !logical.contains(&code) {
            logical.push(code);
        }
    }
    if logical.is_empty() {
        return Err("当前虚拟控制动作尚未映射到目标按键".into());
    }
    let mut pressed = 0;
    let mut result = Ok(());
    for &code in &logical {
        result = send(code, true);
        if result.is_err() {
            break;
        }
        pressed += 1;
    }
    for &code in logical[..pressed].iter().rev() {
        result = result.and(send(code, false));
    }
    result
}

fn key_code_for_event(key: &Key, physical_key: &str, text: Option<&str>) -> i32 {
    let code = krkr_engine::logical_key_from_physical_name(physical_key);
    if code != 0 {
        return code;
    }
    if let Key::Character(value) = key {
        let mut chars = value.chars();
        if let (Some(character), None) = (chars.next(), chars.next()) {
            if character.is_ascii() {
                let code = character.to_ascii_lowercase() as i32;
                if character.is_ascii_alphanumeric() || character.is_ascii_punctuation() {
                    return code;
                }
            }
        }
    }
    text.and_then(|value| {
        let mut chars = value.chars();
        match (chars.next(), chars.next()) {
            (Some(character), None) if character.is_ascii() => Some(character as i32),
            _ => None,
        }
    })
    .unwrap_or(0)
}

fn engine_call_message(error: &EngineError, _operation: &str) -> String {
    if error.message.contains("failed:") {
        error.message.clone()
    } else {
        error.message.clone()
    }
}

fn mouse_button_index(button: MouseButton) -> i32 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        MouseButton::Other(value) => 5 + i32::from(value),
    }
}

fn priority_label(value: &str) -> &'static str {
    match value {
        "idle" => "低",
        "below_normal" => "低于普通",
        "above_normal" => "高于普通",
        "high" => "高",
        _ => "普通",
    }
}

#[cfg(windows)]
fn set_process_priority(process_id: u32, priority: &str) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError},
        System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess,
            HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
            PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
        },
    };
    let class = match priority {
        "idle" => IDLE_PRIORITY_CLASS,
        "below_normal" => BELOW_NORMAL_PRIORITY_CLASS,
        "normal" => NORMAL_PRIORITY_CLASS,
        "above_normal" => ABOVE_NORMAL_PRIORITY_CLASS,
        "high" => HIGH_PRIORITY_CLASS,
        _ => return Err("Unsupported process priority value".into()),
    };
    if process_id == 0 {
        return Err("游戏进程不可用".into());
    }
    unsafe {
        let process = if process_id == std::process::id() {
            GetCurrentProcess()
        } else {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION,
                0,
                process_id,
            )
        };
        if process.is_null() {
            return Err(format!("OpenProcess failed: {}", GetLastError()));
        }
        let ok = SetPriorityClass(process, class) != 0;
        let error = GetLastError();
        if process_id != std::process::id() {
            CloseHandle(process);
        }
        if !ok {
            return Err(format!("SetPriorityClass failed: {error}"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn set_process_priority(_process_id: u32, _priority: &str) -> Result<(), String> {
    Err("当前宿主不支持进程优先级调整".into())
}

#[cfg(windows)]
fn screenshot_directory() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    use std::{ffi::OsString, ptr};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath},
    };
    let mut raw = ptr::null_mut();
    let result =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, 0x0000_8000, ptr::null_mut(), &mut raw) };
    if result < 0 || raw.is_null() {
        return Err("Windows Pictures folder is unavailable".into());
    }
    let mut length = 0_usize;
    unsafe {
        while *raw.add(length) != 0 {
            length += 1;
        }
        let wide = std::slice::from_raw_parts(raw, length);
        let value = OsString::from_wide(wide);
        CoTaskMemFree(raw.cast());
        Ok(PathBuf::from(value).join("GameLaucher"))
    }
}

#[cfg(not(windows))]
fn screenshot_directory() -> Result<PathBuf, String> {
    Err("当前宿主不支持 Windows 截图目录".into())
}

fn spacer(key: &str, height: f32) -> View {
    View::new(key.to_owned(), Widget::Group).with_layout(Layout {
        width: Some(1.0),
        height: Some(height),
        ..Layout::default()
    })
}

fn flex_spacer(key: &str) -> View {
    View::new(key.to_owned(), Widget::Group).with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
}

fn centered(key: &str, child: View, width: f32) -> View {
    View::group(
        key.to_owned(),
        [
            flex_spacer(&format!("{key}.leading")),
            child,
            flex_spacer(&format!("{key}.trailing")),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

#[allow(clippy::too_many_arguments)]
fn measured_text(
    key: &str,
    text: &str,
    size: f32,
    color: ColorRole,
    weight: f32,
    line_height: f32,
    max_width: f32,
    wrap: bool,
    fade: bool,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let format = TextFormat {
        weight,
        line_height: Some(line_height),
        overflow: if wrap {
            TextOverflow::Wrap
        } else {
            TextOverflow::Ellipsis
        },
        platform_even_leading: true,
        color_blend: if fade {
            Some((ColorRole::Surface, 0.7))
        } else {
            None
        },
        ..TextFormat::default()
    };
    let measured = measure_styled(font, theme, text, size, Some(max_width), Some(format));
    let measured_width = if wrap {
        max_width.max(1.0)
    } else {
        (f32::from(measured.width) + 4.0).min(max_width).max(1.0)
    };
    View::new(
        key.to_owned(),
        Widget::Text {
            text: text.to_owned(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(format)
    .with_layout(Layout {
        width: Some(measured_width),
        ..Layout::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::core::{Size, UiTree};
    use rustui::{material::ThemeConfig, render::CpuRenderer};

    #[test]
    fn virtual_chord_releases_in_reverse_order() {
        let mut events = Vec::new();
        dispatch_virtual_chord(&[0x11, 0x43, 0x43], |code, pressed| {
            events.push((code, pressed));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            events,
            [(0x100, true), (0x63, true), (0x63, false), (0x100, false)]
        );
    }

    #[test]
    fn virtual_chord_releases_pressed_keys_after_failure() {
        let mut events = Vec::new();
        let result = dispatch_virtual_chord(&[0x11, 0x43], |code, pressed| {
            events.push((code, pressed));
            if code == 0x63 {
                return Err("发送失败".into());
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err(), "发送失败");
        assert_eq!(events, [(0x100, true), (0x63, true), (0x100, false)]);
    }

    fn settings() -> AppSettings {
        AppSettings::default()
    }

    fn runtime_config() -> GameLaunchConfig {
        GameLaunchConfig {
            title: "KRKR Fixture".into(),
            game_path: r"C:\Games\krkr-demo".into(),
            executable: PathBuf::from(r"C:\runtime\engine_api.dll"),
            working_directory: PathBuf::from(r"C:\Games\krkr-demo"),
            arguments: Vec::new(),
            environment: Default::default(),
            validation_error: None,
            embedded_engine: Some(EmbeddedEngineConfig {
                library_path: PathBuf::from(r"C:\runtime\engine_api.dll"),
                game_input: PathBuf::from(r"C:\Games\krkr-demo\data.xp3"),
            }),
        }
    }

    #[test]
    fn runtime_option_pairs_match_flutter_memory_and_enhancement_keys() {
        let mut value = settings();
        value.low_memory_mode = true;
        value.upscale_mode = "bilinear".into();
        value.frame_interpolation_mode = "frame-blend".into();
        let pairs = runtime_option_pairs(&value);
        let lookup = |key: &str| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(lookup("memory_profile"), Some("balanced"));
        assert_eq!(lookup("psb_cache_mb"), Some("48"));
        assert_eq!(lookup("upscale_mode"), Some("bilinear"));
        assert_eq!(lookup("frame_interpolation_mode"), Some("frame-blend"));
        assert_eq!(lookup("frame_interpolation_target_fps"), Some("60"));
        assert_eq!(lookup("frame_interpolation_synthetic_budget"), Some("1"));
        assert_eq!(lookup("frame_interpolation_max_source_gap"), Some("2"));
        assert_eq!(lookup("frame_interpolation_drop_late"), Some("1"));
    }

    #[test]
    fn synthetic_frame_policy_matches_flutter_modes_and_overrides() {
        let mut value = settings();
        let default_off = synthetic_frame_policy(&value);
        assert_eq!(
            default_off,
            SyntheticFramePolicy {
                target_fps: 0,
                synthetic_per_real: 0,
                max_serial_gap: 2,
                drop_late: false,
            }
        );
        value.frame_interpolation_mode = "motion-adaptive".into();
        assert_eq!(synthetic_frame_policy(&value), default_off);

        let mut value = settings();
        value.frame_interpolation_mode = "frame-blend".into();
        value.frame_interpolation_target_fps = 90;
        assert_eq!(
            synthetic_frame_policy(&value),
            SyntheticFramePolicy {
                target_fps: 90,
                synthetic_per_real: 1,
                max_serial_gap: 1,
                drop_late: true,
            }
        );
        value.frame_interpolation_synthetic_budget = 2;
        value.frame_interpolation_drop_late_mode = "keep".into();
        assert_eq!(
            synthetic_frame_policy(&value),
            SyntheticFramePolicy {
                target_fps: 90,
                synthetic_per_real: 2,
                max_serial_gap: 2,
                drop_late: false,
            }
        );
        value.frame_interpolation_synthetic_budget = 0;
        assert_eq!(synthetic_frame_policy(&value).synthetic_per_real, 0);
    }

    #[test]
    fn surface_placement_and_pointer_mapping_follow_screen_adaptive_fit() {
        let contained = surface_placement(1280.0, 820.0, 1280, 720, true, 1.0);
        assert_eq!(
            contained,
            SurfacePlacement {
                left: 0.0,
                top: 50.0,
                width: 1280.0,
                height: 720.0,
            }
        );
        let filled = surface_placement(1280.0, 820.0, 1280, 720, false, 1.0);
        assert_eq!(
            filled,
            SurfacePlacement {
                left: 0.0,
                top: 0.0,
                width: 1280.0,
                height: 820.0,
            }
        );

        let config = runtime_config();
        let embedded = config.embedded_engine.clone().unwrap();
        let info = RuntimeOverlayInfo {
            title: "KRKR Fixture".into(),
            ..RuntimeOverlayInfo::default()
        };
        let mut ui = KrkrRuntimeUi::new(&config, embedded, settings(), info, (1280, 820));
        ui.settings.screen_adaptive_enabled = true;
        ui.frame = Some(EngineFrame {
            width: 1280,
            height: 720,
            frame_serial: 1,
            rgba: std::sync::Arc::from(vec![0_u8; 1280 * 720 * 4]),
        });
        let (x, y, sx, sy) = ui.map_pointer_to_surface(640.0, 410.0, 1280.0, 820.0, 1.0);
        assert!((x - 640.0).abs() < 0.01);
        assert!((y - 360.0).abs() < 0.01);
        assert!((sx - 1.0).abs() < 0.01);
        assert!((sy - 1.0).abs() < 0.01);
        let (_, top_y, _, _) = ui.map_pointer_to_surface(640.0, 0.0, 1280.0, 820.0, 1.0);
        assert_eq!(top_y, 0.0);
        let (_, bottom_y, _, _) = ui.map_pointer_to_surface(640.0, 820.0, 1280.0, 820.0, 1.0);
        assert_eq!(bottom_y, 719.0);
    }

    #[test]
    fn boot_log_view_contains_terminal_labels_and_controls() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let config = runtime_config();
        let embedded = config.embedded_engine.clone().unwrap();
        let info = RuntimeOverlayInfo {
            title: "KRKR Fixture".into(),
            ..RuntimeOverlayInfo::default()
        };
        let mut ui = KrkrRuntimeUi::new(&config, embedded, settings(), info, (1280, 820));
        ui.phase = KrkrRuntimePhase::Opening;
        ui.error = None;
        ui.logs.clear();
        ui.log("engine_open_game_async => queued");
        let view = ui.boot_log_view(1280.0, 820.0, &theme, &mut font);
        fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
            if view.key == key {
                return Some(view);
            }
            view.children.iter().find_map(|child| find(child, key))
        }
        assert!(find(&view, "game-boot-phase-label").is_some());
        assert!(find(&view, "game-launch-cancel").is_some());
        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        tree.layout_styled(Size::new(1280.0, 820.0), |text, size, width, format| {
            measure_styled(&mut font, &theme, text, size, width, format)
        })
        .unwrap();
    }

    #[test]
    fn running_view_uses_raster_frame_and_embedded_runtime_overlay() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let config = runtime_config();
        let embedded = config.embedded_engine.clone().unwrap();
        let info = RuntimeOverlayInfo {
            title: "KRKR Fixture".into(),
            ..RuntimeOverlayInfo::default()
        };
        let mut ui = KrkrRuntimeUi::new(&config, embedded, settings(), info, (1280, 820));
        ui.phase = KrkrRuntimePhase::Running;
        ui.error = None;
        ui.session = None;
        ui.frame = Some(EngineFrame {
            width: 2,
            height: 2,
            frame_serial: 1,
            rgba: std::sync::Arc::from([
                255_u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ]),
        });
        let view = ui.running_view(1280.0, 820.0, &theme, &mut font);
        fn contains_raster(view: &View) -> bool {
            matches!(view.widget, Widget::RasterImage { .. })
                || view.children.iter().any(contains_raster)
        }
        assert!(contains_raster(&view));
        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        tree.layout_styled(Size::new(1280.0, 820.0), |text, size, width, format| {
            measure_styled(&mut font, &theme, text, size, width, format)
        })
        .unwrap();
    }

    #[test]
    fn embedded_translation_regions_follow_contained_frame_placement() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let config = runtime_config();
        let embedded = config.embedded_engine.clone().unwrap();
        let info = RuntimeOverlayInfo {
            title: "KRKR Fixture".into(),
            ..RuntimeOverlayInfo::default()
        };
        let mut ui = KrkrRuntimeUi::new(&config, embedded, settings(), info, (1280, 820));
        ui.overlay.translation_result = Some(RuntimeTranslationResult {
            source_text: "KAGとは".into(),
            translated_text: "什么是 KAG".into(),
            image_hash: "fixture".into(),
            regions: vec![crate::runtime_overlay::RuntimeTranslationRegion {
                x: 0.25,
                y: 0.5,
                width: 0.5,
                height: 0.125,
                source_text: "KAGとは".into(),
                translated_text: "什么是 KAG".into(),
                confidence: 0.99,
                coordinate_source: "local-ocr".into(),
            }],
        });
        let placement = surface_placement(1280.0, 820.0, 1093, 820, true, 1.0);
        let view = ui
            .translation_overlay_view(placement, 1280.0, 820.0, &theme, &mut font)
            .expect("translated overlay view");
        fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
            if view.key == key {
                return Some(view);
            }
            view.children.iter().find_map(|child| find(child, key))
        }
        let region =
            find(&view, "game-engine-translation-region-0").expect("translated region node");
        let absolute = region.layout.absolute.expect("absolute region position");
        let expected_left = placement.left + placement.width * 0.25;
        let expected_top = placement.top + placement.height * 0.5;
        assert!((absolute.left - expected_left).abs() < 0.01);
        assert!((absolute.top - expected_top).abs() < 0.01);
        assert!(find(&view, "game-engine-translation-text-0").is_some());
    }
}
