//! Real external game launch session for the Windows host.
//!
//! The session owns the child process handle, captures stdout/stderr, detects
//! the process's visible top-level window and verifies that the client area
//! paints a non-empty first frame. A process id alone is never reported as a
//! verified game launch.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use crate::{pc_engine_settings::PcEngineSettings, state::GameEntry};

const MAX_LOG_LINES: usize = 2000;
const DEFAULT_FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_INTERVAL: Duration = Duration::from_millis(120);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedEngineConfig {
    pub library_path: PathBuf,
    pub game_input: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLaunchConfig {
    pub title: String,
    pub game_path: String,
    pub executable: PathBuf,
    pub working_directory: PathBuf,
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub validation_error: Option<String>,
    pub embedded_engine: Option<EmbeddedEngineConfig>,
}

impl GameLaunchConfig {
    pub fn from_game(game: &GameEntry) -> Self {
        Self::from_game_with_pc_settings(game, &PcEngineSettings::default())
    }

    pub fn from_game_with_pc_settings(game: &GameEntry, pc: &PcEngineSettings) -> Self {
        #[cfg(target_os = "android")]
        if engine_type_of(game) == Some(crate::package_editor::GameEngineType::Kr2) {
            return Self::from_android_krkr_game(game);
        }
        let game_path = PathBuf::from(&game.path);
        if let Some(engine) = engine_type_of(game)
            && !engine.uses_wine_compatibility_runtime()
        {
            let runtime_path = crate::windows_engine_launcher::resolve_runtime_path(game, engine);
            let additional = [crate::resource_settings::default_storage_root()];
            if engine == crate::package_editor::GameEngineType::Kr2 {
                if let Some(plan) = crate::windows_engine_launcher::resolve_preferred_external_krkr(
                    &runtime_path,
                    &additional,
                    true,
                ) {
                    return Self {
                        title: game.display_title(),
                        game_path: game.path.clone(),
                        executable: plan.executable,
                        working_directory: plan.working_directory,
                        arguments: plan.arguments,
                        environment: BTreeMap::new(),
                        validation_error: None,
                        embedded_engine: None,
                    };
                }
                if let Some(library_path) =
                    crate::krkr_engine::resolve_installed_krkr_engine(&additional, true)
                {
                    let game_input = crate::windows_engine_launcher::resolve_krkr_project_input(
                        &runtime_path,
                        runtime_path.is_file(),
                    );
                    let working_directory = runtime_path
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| runtime_path.clone());
                    return Self {
                        title: game.display_title(),
                        game_path: game.path.clone(),
                        executable: library_path.clone(),
                        working_directory,
                        arguments: Vec::new(),
                        environment: BTreeMap::new(),
                        validation_error: None,
                        embedded_engine: Some(EmbeddedEngineConfig {
                            library_path,
                            game_input,
                        }),
                    };
                }
            }
            let plan =
                crate::windows_engine_launcher::resolve(&runtime_path, engine, &additional, true);
            let (working_directory, executable, arguments, validation_error) = match plan {
                Ok(plan) => (
                    plan.working_directory,
                    plan.executable,
                    plan.arguments,
                    None,
                ),
                Err(error) => {
                    let working = runtime_path
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| runtime_path.clone());
                    (working, runtime_path.clone(), Vec::new(), Some(error))
                }
            };
            return Self {
                title: game.display_title(),
                game_path: game.path.clone(),
                executable,
                working_directory,
                arguments,
                environment: BTreeMap::new(),
                validation_error,
                embedded_engine: None,
            };
        }
        let (working_directory, executable) = if game_path.is_dir() {
            let executable = game
                .launch_target
                .as_deref()
                .map(str::trim)
                .filter(|target| !target.is_empty())
                .map(|target| game_path.join(target))
                .unwrap_or_else(|| game_path.clone());
            let working_directory = executable
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| game_path.clone());
            (working_directory, executable)
        } else {
            let working_directory = game_path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            (working_directory, game_path.clone())
        };
        let uses_pc_launch_settings = game
            .engine
            .as_deref()
            .map(str::trim)
            .filter(|engine| !engine.is_empty())
            .is_none_or(|engine| {
                matches!(
                    engine.to_ascii_lowercase().as_str(),
                    "windows"
                        | "wine"
                        | "rpgrgss"
                        | "renpy"
                        | "ren'py"
                        | "godot"
                        | "siglus"
                        | "siglus / sl"
                )
            });
        let (arguments, environment, validation_error) = if uses_pc_launch_settings {
            match crate::pc_engine_settings::parse_launch_arguments(&pc.launch_arguments) {
                Ok(arguments) => (arguments, pc.environment_map(), None),
                Err(error) => (Vec::new(), BTreeMap::new(), Some(error.to_owned())),
            }
        } else {
            (Vec::new(), BTreeMap::new(), None)
        };
        let (executable, arguments) = resolve_windows_launch_command(&executable, arguments);
        Self {
            title: game.display_title(),
            game_path: game.path.clone(),
            executable,
            working_directory,
            arguments,
            environment,
            validation_error,
            embedded_engine: None,
        }
    }

    #[cfg(target_os = "android")]
    fn from_android_krkr_game(game: &GameEntry) -> Self {
        let engine = crate::package_editor::GameEngineType::Kr2;
        let runtime_path = crate::windows_engine_launcher::resolve_runtime_path(game, engine);
        let game_input = crate::windows_engine_launcher::resolve_krkr_project_input(
            &runtime_path,
            runtime_path.is_file() || game.launch_target_is_file,
        );
        let working_directory = if game_input.is_dir() {
            game_input.clone()
        } else {
            game_input
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| runtime_path.clone())
        };
        let library_path = crate::krkr_engine::resolve_bundled_krkr_engine()
            .unwrap_or_else(|| PathBuf::from("libengine_api.so"));
        let validation_error = if game_input.exists() {
            None
        } else {
            Some(format!("找不到游戏文件：{}", game_input.display()))
        };
        Self {
            title: game.display_title(),
            game_path: game.path.clone(),
            executable: library_path.clone(),
            working_directory,
            arguments: Vec::new(),
            environment: BTreeMap::new(),
            validation_error,
            embedded_engine: Some(EmbeddedEngineConfig {
                library_path,
                game_input,
            }),
        }
    }
}

pub(crate) fn engine_type_of(game: &GameEntry) -> Option<crate::package_editor::GameEngineType> {
    use crate::package_editor::GameEngineType;
    let raw = game.engine.as_deref()?.trim();
    if raw.is_empty() {
        return None;
    }
    GameEngineType::from_id(raw).or_else(|| match raw.to_ascii_lowercase().as_str() {
        "krkr" | "kirikiri" => Some(GameEngineType::Kr2),
        "wine" => Some(GameEngineType::Windows),
        "ren'py" => Some(GameEngineType::Renpy),
        "siglus / sl" => Some(GameEngineType::Siglus),
        _ => None,
    })
}

pub(crate) fn resolve_windows_launch_command(
    executable: &Path,
    extra_arguments: Vec<String>,
) -> (PathBuf, Vec<String>) {
    let extension = executable
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    let absolute = if executable.is_absolute() {
        executable.to_path_buf()
    } else if executable.components().count() > 1 {
        std::env::current_dir()
            .map(|current| current.join(executable))
            .unwrap_or_else(|_| executable.to_path_buf())
    } else {
        executable.to_path_buf()
    };
    match extension.as_deref() {
        Some("bat" | "cmd") => {
            let mut arguments = vec![
                "/d".into(),
                "/c".into(),
                "call".into(),
                absolute.to_string_lossy().into_owned(),
            ];
            arguments.extend(extra_arguments);
            (PathBuf::from("cmd.exe"), arguments)
        }
        Some("msi") => {
            let mut arguments = vec!["/i".into(), absolute.to_string_lossy().into_owned()];
            arguments.extend(extra_arguments);
            (PathBuf::from("msiexec.exe"), arguments)
        }
        _ => (executable.to_path_buf(), extra_arguments),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameLaunchPhase {
    Launching,
    WaitingForWindow,
    WindowDetected,
    Running,
    Failed,
    Exited,
}

impl GameLaunchPhase {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Running | Self::Failed | Self::Exited)
    }

    pub const fn is_loading(self) -> bool {
        matches!(
            self,
            Self::Launching | Self::WaitingForWindow | Self::WindowDetected
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLaunchLogLine {
    pub stream: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameFirstFrameEvidence {
    pub window_handle: isize,
    pub window_title: String,
    pub width: u32,
    pub height: u32,
    pub distinct_colors: u32,
    pub non_black_pixels: u32,
    pub elapsed_milliseconds: u64,
}

#[derive(Clone, Debug)]
pub struct GameLaunchSnapshot {
    pub title: String,
    pub executable: PathBuf,
    pub phase: GameLaunchPhase,
    pub progress: Option<f32>,
    pub status_text: String,
    pub error: Option<String>,
    pub process_id: Option<u32>,
    pub exit_code: Option<i32>,
    pub first_frame: Option<GameFirstFrameEvidence>,
    pub logs: Vec<GameLaunchLogLine>,
}

struct LogLine {
    stream: &'static str,
    text: String,
}

#[cfg(windows)]
struct WindowCandidate {
    handle: isize,
    title: String,
    width: u32,
    height: u32,
    score: u64,
}

#[cfg(windows)]
struct WindowEnumeration {
    process_id: u32,
    best: Option<WindowCandidate>,
}

pub struct GameLaunchSession {
    config: GameLaunchConfig,
    child: Option<Child>,
    log_receiver: Option<Receiver<LogLine>>,
    log_sender: Option<mpsc::Sender<LogLine>>,
    logs: Vec<GameLaunchLogLine>,
    phase: GameLaunchPhase,
    error: Option<String>,
    exit_code: Option<i32>,
    process_id: Option<u32>,
    started_at: Instant,
    last_probe_at: Option<Instant>,
    first_frame: Option<GameFirstFrameEvidence>,
    window_handle: Option<isize>,
    window_title: Option<String>,
    last_probe_error: Option<String>,
    first_frame_timeout: Duration,
}

impl GameLaunchSession {
    pub fn start(config: GameLaunchConfig) -> Self {
        Self::start_with_timeout(config, DEFAULT_FIRST_FRAME_TIMEOUT)
    }

    fn start_with_timeout(config: GameLaunchConfig, first_frame_timeout: Duration) -> Self {
        let mut session = Self {
            config,
            child: None,
            log_receiver: None,
            log_sender: None,
            logs: Vec::new(),
            phase: GameLaunchPhase::Launching,
            error: None,
            exit_code: None,
            process_id: None,
            started_at: Instant::now(),
            last_probe_at: None,
            first_frame: None,
            window_handle: None,
            window_title: None,
            last_probe_error: None,
            first_frame_timeout,
        };
        session.spawn();
        session
    }

    fn spawn(&mut self) {
        self.terminate_child();
        self.log_receiver = None;
        self.log_sender = None;
        self.logs.clear();
        self.phase = GameLaunchPhase::Launching;
        self.error = None;
        self.exit_code = None;
        self.process_id = None;
        self.started_at = Instant::now();
        self.last_probe_at = None;
        self.first_frame = None;
        self.window_handle = None;
        self.window_title = None;
        self.last_probe_error = None;

        if let Some(error) = self.config.validation_error.clone() {
            self.fail(error);
            return;
        }
        let executable_is_bare_name = self.config.executable.is_relative()
            && self.config.executable.components().count() == 1;
        if !executable_is_bare_name && !self.config.executable.is_file() {
            self.fail(format!(
                "找不到游戏启动文件：{}",
                self.config.executable.display()
            ));
            return;
        }
        if !self.config.working_directory.is_dir() {
            self.fail(format!(
                "找不到游戏工作目录：{}",
                self.config.working_directory.display()
            ));
            return;
        }

        let mut command = Command::new(&self.config.executable);
        command
            .current_dir(&self.config.working_directory)
            .args(&self.config.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !self.config.environment.is_empty() {
            command.envs(&self.config.environment);
        }
        match command.spawn() {
            Ok(mut child) => {
                self.process_id = Some(child.id());
                self.phase = GameLaunchPhase::WaitingForWindow;
                self.push_log(
                    "session",
                    format!("Initializing engine for: {}", self.config.game_path),
                );
                let (sender, receiver) = mpsc::channel();
                self.log_sender = Some(sender);
                self.log_receiver = Some(receiver);
                if let Some(stdout) = child.stdout.take() {
                    self.attach_reader(stdout, "stdout");
                }
                if let Some(stderr) = child.stderr.take() {
                    self.attach_reader(stderr, "stderr");
                }
                self.child = Some(child);
            }
            Err(error) => self.fail(format!("启动失败：{error}")),
        }
    }

    fn attach_reader<R>(&mut self, reader: R, stream: &'static str)
    where
        R: Read + Send + 'static,
    {
        if let Some(sender) = self.log_sender.as_ref() {
            spawn_log_reader(reader, stream, sender.clone());
        }
    }

    fn push_log(&mut self, stream: &'static str, text: String) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.remove(0);
        }
        self.logs.push(GameLaunchLogLine { stream, text });
    }

    fn fail(&mut self, message: String) {
        self.phase = GameLaunchPhase::Failed;
        self.error = Some(message);
    }

    pub fn snapshot(&self) -> GameLaunchSnapshot {
        let (progress, status_text) = match self.phase {
            GameLaunchPhase::Launching => (Some(0.06), "正在检查游戏".to_owned()),
            GameLaunchPhase::WaitingForWindow => {
                (Some(0.42), format!("正在启动 {}", self.config.title))
            }
            GameLaunchPhase::WindowDetected => {
                (Some(0.72), "游戏窗口已出现，正在验证首帧".to_owned())
            }
            GameLaunchPhase::Running => {
                let elapsed = self
                    .first_frame
                    .as_ref()
                    .map(|evidence| evidence.elapsed_milliseconds)
                    .unwrap_or_default();
                (Some(1.0), format!("已确认游戏首帧（{elapsed} ms）"))
            }
            GameLaunchPhase::Failed => (Some(1.0), "启动失败".to_owned()),
            GameLaunchPhase::Exited => (Some(1.0), "游戏进程已退出".to_owned()),
        };
        GameLaunchSnapshot {
            title: self.config.title.clone(),
            executable: self.config.executable.clone(),
            phase: self.phase,
            progress,
            status_text,
            error: self.error.clone(),
            process_id: self.process_id,
            exit_code: self.exit_code,
            first_frame: self.first_frame.clone(),
            logs: self.logs.clone(),
        }
    }

    pub fn title(&self) -> &str {
        &self.config.title
    }

    pub fn phase(&self) -> GameLaunchPhase {
        self.phase
    }

    pub fn is_loading(&self) -> bool {
        self.phase.is_loading()
    }

    pub fn is_terminal(&self) -> bool {
        self.phase.is_terminal()
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut received = Vec::new();
        if let Some(receiver) = self.log_receiver.take() {
            let mut disconnected = false;
            loop {
                match receiver.try_recv() {
                    Ok(line) => {
                        received.push(line);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if !disconnected {
                self.log_receiver = Some(receiver);
            }
        }
        for line in received {
            self.push_log(line.stream, line.text);
            changed = true;
        }
        if self.phase.is_terminal() {
            return changed;
        }
        let process_status = match self.child.as_mut() {
            Some(child) => Some(child.try_wait()),
            None => None,
        };
        match process_status {
            Some(Ok(Some(status))) => {
                self.child = None;
                self.exit_code = Some(status.code().unwrap_or(-1));
                if self.first_frame.is_some() {
                    self.phase = GameLaunchPhase::Exited;
                    return true;
                }
                #[cfg(windows)]
                let has_live_descendants =
                    !crate::windows_runtime_targets::live_descendant_process_ids(
                        self.process_id.unwrap_or_default(),
                    )
                    .is_empty();
                #[cfg(not(windows))]
                let has_live_descendants = false;
                if !has_live_descendants {
                    self.fail(format!(
                        "游戏在确认首帧前退出（退出码 {}）",
                        status.code().unwrap_or(-1)
                    ));
                    return true;
                }
                changed = true;
            }
            Some(Ok(None)) => {}
            Some(Err(error)) => {
                self.fail(format!("无法读取游戏进程状态：{error}"));
                return true;
            }
            None => {}
        }
        if matches!(
            self.phase,
            GameLaunchPhase::Failed | GameLaunchPhase::Exited
        ) {
            return changed;
        }
        if self.child.is_none() && self.first_frame.is_none() {
            #[cfg(windows)]
            if crate::windows_runtime_targets::live_descendant_process_ids(
                self.process_id.unwrap_or_default(),
            )
            .is_empty()
            {
                self.fail(format!(
                    "游戏在确认首帧前退出（退出码 {}）",
                    self.exit_code.unwrap_or(-1)
                ));
                return true;
            }
        }

        let since_start = self.started_at.elapsed();
        if since_start > self.first_frame_timeout && self.phase != GameLaunchPhase::Running {
            let detail = self
                .last_probe_error
                .clone()
                .unwrap_or_else(|| "未发现可见游戏窗口".into());
            self.terminate_child();
            self.fail(format!(
                "首帧验证超时（{} 秒），已结束游戏进程：{detail}",
                self.first_frame_timeout.as_secs(),
            ));
            return true;
        }
        let should_probe = self
            .last_probe_at
            .is_none_or(|last| last.elapsed() >= PROBE_INTERVAL);
        if !should_probe || self.process_id.is_none() {
            return changed;
        }
        self.last_probe_at = Some(Instant::now());
        let process_id = self.process_id.unwrap_or_default();
        #[cfg(windows)]
        if let Some(candidate) = find_best_window(process_id) {
            let window_changed = self.window_handle != Some(candidate.handle);
            self.window_handle = Some(candidate.handle);
            if self.window_title.as_deref() != Some(candidate.title.as_str()) {
                self.window_title = Some(candidate.title.clone());
                changed = true;
            }
            if self.phase == GameLaunchPhase::WaitingForWindow || window_changed {
                self.phase = GameLaunchPhase::WindowDetected;
                changed = true;
            }
            match probe_first_frame(candidate.handle) {
                Ok(Some(frame)) => {
                    self.last_probe_error = None;
                    self.first_frame = Some(GameFirstFrameEvidence {
                        window_handle: candidate.handle,
                        window_title: candidate.title,
                        width: frame.width,
                        height: frame.height,
                        distinct_colors: frame.distinct_colors,
                        non_black_pixels: frame.non_black_pixels,
                        elapsed_milliseconds: self.started_at.elapsed().as_millis() as u64,
                    });
                    self.phase = GameLaunchPhase::Running;
                    changed = true;
                }
                Ok(None) => {
                    self.last_probe_error = Some("游戏窗口客户区尚未产生有效画面".into());
                }
                Err(error) => {
                    self.last_probe_error = Some(error);
                }
            }
        }
        changed
    }

    pub fn cancel(&mut self) {
        self.terminate_child();
        if !matches!(
            self.phase,
            GameLaunchPhase::Failed | GameLaunchPhase::Exited
        ) {
            self.fail("已取消启动".to_owned());
        }
    }

    pub fn restart(&mut self) {
        self.spawn();
    }

    fn terminate_child(&mut self) {
        if let Some(mut child) = self.child.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        #[cfg(windows)]
        if let Some(process_id) = self.process_id {
            crate::windows_runtime_targets::terminate_process_tree(process_id);
        }
    }

    pub fn focus_game_window(&self) -> bool {
        #[cfg(windows)]
        if let Some(handle) = self.window_handle {
            return focus_window(handle);
        }
        false
    }

    /// Closes the launch page: cancel an unfinished launch, or keep a verified
    /// game's stdout/stderr pipes drained for as long as the game runs.
    pub fn finish(mut self) {
        if self.phase.is_loading() {
            self.cancel();
        } else if self.phase == GameLaunchPhase::Running
            && let Some(receiver) = self.log_receiver.take()
        {
            let _ = thread::Builder::new()
                .name("must-you-game-log-drain".into())
                .spawn(move || while receiver.recv().is_ok() {});
        }
    }
}

impl Drop for GameLaunchSession {
    fn drop(&mut self) {
        if self.phase.is_loading() {
            self.terminate_child();
        }
    }
}

fn spawn_log_reader<R>(reader: R, stream: &'static str, sender: mpsc::Sender<LogLine>)
where
    R: Read + Send + 'static,
{
    let name = format!("must-you-game-{stream}");
    let _ = thread::Builder::new().name(name).spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match reader.read_until(b'\n', &mut bytes) {
                Ok(0) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&bytes)
                        .trim_end_matches(['\r', '\n'])
                        .to_owned();
                    if sender.send(LogLine { stream, text }).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

#[cfg(windows)]
fn find_best_window(process_id: u32) -> Option<WindowCandidate> {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
        },
    };

    let handle = crate::windows_runtime_targets::find_main_window_for_process(
        process_id,
        false,
        &std::collections::HashMap::new(),
    )?;
    let hwnd = handle as windows_sys::Win32::Foundation::HWND;
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return None;
    }
    let title_length = unsafe { GetWindowTextLengthW(hwnd) };
    let mut title = vec![0_u16; title_length.max(0) as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let width = (rect.right - rect.left).max(0) as u32;
    let height = (rect.bottom - rect.top).max(0) as u32;
    if width < 16 || height < 16 {
        return None;
    }
    Some(WindowCandidate {
        handle,
        title: String::from_utf16_lossy(&title[..copied.max(0) as usize]),
        width,
        height,
        score: u64::from(width) * u64::from(height),
    })
}

#[cfg(windows)]
unsafe extern "system" fn enum_window(
    hwnd: windows_sys::Win32::Foundation::HWND,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::core::BOOL {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetClassNameW, GetClientRect, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsWindowVisible,
        },
    };

    let enumeration = unsafe { &mut *(lparam as *mut WindowEnumeration) };
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return 1;
    }
    let mut process_id = 0_u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut process_id);
    }
    if process_id != enumeration.process_id {
        return 1;
    }
    let mut class_name = [0_u16; 128];
    let class_length =
        unsafe { GetClassNameW(hwnd, class_name.as_mut_ptr(), class_name.len() as i32) };
    if class_length > 0 {
        let class = String::from_utf16_lossy(&class_name[..class_length as usize]);
        if matches!(
            class.as_str(),
            "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "PseudoConsoleWindow"
        ) {
            return 1;
        }
    }
    let title_length = unsafe { GetWindowTextLengthW(hwnd) };
    if title_length <= 0 {
        return 1;
    }
    let mut title = vec![0_u16; title_length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
    if copied <= 0 {
        return 1;
    }
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return 1;
    }
    let width = (rect.right - rect.left).max(0) as u32;
    let height = (rect.bottom - rect.top).max(0) as u32;
    if width < 16 || height < 16 {
        return 1;
    }
    let area = u64::from(width) * u64::from(height);
    let score = area.saturating_add(1_000_000_000);
    if enumeration
        .best
        .as_ref()
        .is_none_or(|current| score > current.score)
    {
        enumeration.best = Some(WindowCandidate {
            handle: hwnd as isize,
            title: String::from_utf16_lossy(&title[..copied as usize]),
            width,
            height,
            score,
        });
    }
    1
}

#[cfg(windows)]
struct PaintedFrame {
    width: u32,
    height: u32,
    distinct_colors: u32,
    non_black_pixels: u32,
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(
        hwnd: windows_sys::Win32::Foundation::HWND,
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        flags: u32,
    ) -> i32;
}

#[cfg(windows)]
fn probe_first_frame(handle: isize) -> Result<Option<PaintedFrame>, String> {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetWindowDC, ReleaseDC,
            SelectObject,
        },
        UI::WindowsAndMessaging::PW_RENDERFULLCONTENT,
    };

    const PW_CLIENT_ONLY: u32 = 0x1;
    let hwnd = handle as windows_sys::Win32::Foundation::HWND;
    let mut client = RECT::default();
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) } == 0
    {
        return Err("GetClientRect failed".into());
    }
    let width = (client.right - client.left).max(0) as u32;
    let height = (client.bottom - client.top).max(0) as u32;
    if width < 8 || height < 8 {
        return Ok(None);
    }

    let window_dc = unsafe { GetWindowDC(hwnd) };
    if window_dc.is_null() {
        return Err("GetWindowDC failed".into());
    }
    let memory_dc = unsafe { CreateCompatibleDC(window_dc) };
    if memory_dc.is_null() {
        unsafe {
            ReleaseDC(hwnd, window_dc);
        }
        return Err("CreateCompatibleDC failed".into());
    }
    let bitmap = unsafe { CreateCompatibleBitmap(window_dc, width as i32, height as i32) };
    if bitmap.is_null() {
        unsafe {
            DeleteDC(memory_dc);
            ReleaseDC(hwnd, window_dc);
        }
        return Err("CreateCompatibleBitmap failed".into());
    }
    let previous = unsafe { SelectObject(memory_dc, bitmap) };
    let mut decoded = None;
    let mut printed =
        unsafe { PrintWindow(hwnd, memory_dc, PW_CLIENT_ONLY | PW_RENDERFULLCONTENT) };
    if printed == 0 {
        printed = unsafe { PrintWindow(hwnd, memory_dc, PW_CLIENT_ONLY) };
    }
    if !previous.is_null() {
        // GetDIBits requires the bitmap to be deselected from the memory DC.
        unsafe {
            SelectObject(memory_dc, previous);
        }
    }
    if printed != 0 {
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        };
        let mut pixels = vec![
            0_u8;
            (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4)
        ];
        let lines = unsafe {
            GetDIBits(
                memory_dc,
                bitmap,
                0,
                height,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        if lines > 0 {
            decoded = Some(analyze_bgra(&pixels, width, height));
        }
    }
    unsafe {
        DeleteObject(bitmap);
        DeleteDC(memory_dc);
        ReleaseDC(hwnd, window_dc);
    }
    match decoded {
        None => Err("PrintWindow produced no pixels".into()),
        Some(frame) if frame.distinct_colors >= 2 && frame.non_black_pixels >= 8 => Ok(Some(frame)),
        Some(frame) => Err(format!(
            "窗口客户区画面无效（{}×{}，{} 种颜色，{} 个非黑色采样点）",
            frame.width, frame.height, frame.distinct_colors, frame.non_black_pixels
        )),
    }
}

#[cfg(windows)]
fn analyze_bgra(pixels: &[u8], width: u32, height: u32) -> PaintedFrame {
    let step_x = (width / 80).max(1) as usize;
    let step_y = (height / 80).max(1) as usize;
    let mut colors = HashSet::new();
    let mut non_black_pixels = 0_u32;
    let row_stride = width as usize * 4;
    let mut y = 0_usize;
    while y < height as usize {
        let mut x = 0_usize;
        while x < width as usize {
            let offset = y * row_stride + x * 4;
            let Some(pixel) = pixels.get(offset..offset + 4) else {
                break;
            };
            let (blue, green, red) = (pixel[0], pixel[1], pixel[2]);
            if u32::from(blue) + u32::from(green) + u32::from(red) > 24 {
                non_black_pixels = non_black_pixels.saturating_add(1);
            }
            let quantized =
                (u32::from(red) >> 4) << 8 | (u32::from(green) >> 4) << 4 | (u32::from(blue) >> 4);
            colors.insert(quantized);
            x += step_x;
        }
        y += step_y;
    }
    PaintedFrame {
        width,
        height,
        distinct_colors: colors.len() as u32,
        non_black_pixels,
    }
}

#[cfg(windows)]
fn focus_window(handle: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    let hwnd = handle as windows_sys::Win32::Foundation::HWND;
    let shown = unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd)
    };
    shown != 0
}

pub fn resolved_executable_for_game(game: &GameEntry) -> PathBuf {
    let config = GameLaunchConfig::from_game(game);
    fs::canonicalize(&config.executable).unwrap_or(config.executable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameEntry;

    fn wait_until_terminal(
        session: &mut GameLaunchSession,
        timeout: Duration,
    ) -> GameLaunchSnapshot {
        let started = Instant::now();
        loop {
            session.poll();
            if session.is_terminal() {
                return session.snapshot();
            }
            assert!(
                started.elapsed() < timeout,
                "launch session did not reach a terminal state"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn missing_executable_is_a_real_failed_launch() {
        let root =
            std::env::temp_dir().join(format!("must-you-launch-missing-{}", std::process::id()));
        let config = GameLaunchConfig {
            title: "Missing Game".into(),
            game_path: root.join("missing.exe").to_string_lossy().into_owned(),
            executable: root.join("missing.exe"),
            working_directory: root,
            arguments: Vec::new(),
            environment: BTreeMap::new(),
            validation_error: None,
            embedded_engine: None,
        };
        let session = GameLaunchSession::start_with_timeout(config, Duration::from_millis(100));
        let snapshot = session.snapshot();
        assert_eq!(snapshot.phase, GameLaunchPhase::Failed);
        assert!(
            snapshot
                .error
                .unwrap_or_default()
                .contains("找不到游戏启动文件")
        );
    }

    #[test]
    fn directory_game_resolves_relative_launch_target_and_working_directory() {
        let root =
            std::env::temp_dir().join(format!("must-you-launch-config-{}", std::process::id()));
        fs::create_dir_all(&root).expect("create config fixture directory");
        let game = GameEntry {
            title: "Config".into(),
            path: root.to_string_lossy().into_owned(),
            launch_target: Some("bin/game.exe".into()),
            ..GameEntry::default()
        };
        let config = GameLaunchConfig::from_game(&game);
        assert_eq!(config.working_directory, root.join("bin"));
        assert_eq!(config.executable, root.join("bin/game.exe"));
        assert_eq!(config.title, "Config");
    }

    #[cfg(windows)]
    #[test]
    fn real_process_logs_and_nonzero_exit_are_reported() {
        let config = GameLaunchConfig {
            title: "Exit Fixture".into(),
            game_path: "cmd.exe".into(),
            executable: PathBuf::from("cmd.exe"),
            working_directory: std::env::temp_dir(),
            arguments: vec![
                "/C".into(),
                "echo launch-ok & echo launch-warning 1>&2 & exit /b 7".into(),
            ],
            environment: BTreeMap::new(),
            validation_error: None,
            embedded_engine: None,
        };
        let mut session = GameLaunchSession::start_with_timeout(config, Duration::from_secs(3));
        let snapshot = wait_until_terminal(&mut session, Duration::from_secs(5));
        assert!(snapshot.process_id.is_some());
        assert_eq!(snapshot.phase, GameLaunchPhase::Failed);
        assert!(snapshot.error.unwrap_or_default().contains("退出码 7"));
        assert!(
            snapshot
                .logs
                .iter()
                .any(|line| { line.stream == "stdout" && line.text.contains("launch-ok") })
        );
        assert!(
            snapshot
                .logs
                .iter()
                .any(|line| { line.stream == "stderr" && line.text.contains("launch-warning") })
        );
    }

    #[cfg(windows)]
    #[test]
    fn cancel_kills_a_live_child_and_marks_the_session_failed() {
        let config = GameLaunchConfig {
            title: "Cancel Fixture".into(),
            game_path: "cmd.exe".into(),
            executable: PathBuf::from("cmd.exe"),
            working_directory: std::env::temp_dir(),
            arguments: vec!["/C".into(), "ping -n 30 127.0.0.1 >nul".into()],
            environment: BTreeMap::new(),
            validation_error: None,
            embedded_engine: None,
        };
        let mut session = GameLaunchSession::start_with_timeout(config, Duration::from_secs(30));
        assert!(session.process_id.is_some());
        session.cancel();
        let snapshot = session.snapshot();
        assert_eq!(snapshot.phase, GameLaunchPhase::Failed);
        assert_eq!(snapshot.error.as_deref(), Some("已取消启动"));
    }

    #[cfg(windows)]
    #[test]
    fn real_visible_colored_window_reaches_running_with_first_frame_evidence() {
        let script_path =
            std::env::temp_dir().join(format!("must-you-launch-window-{}.ps1", std::process::id()));
        fs::write(
            &script_path,
            r#"Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = 'Must You First Frame Fixture'
$form.ClientSize = New-Object System.Drawing.Size(320, 180)
$form.StartPosition = 'CenterScreen'
$form.BackColor = [System.Drawing.Color]::FromArgb(48, 140, 220)
$panel = New-Object System.Windows.Forms.Panel
$panel.BackColor = [System.Drawing.Color]::FromArgb(240, 180, 60)
$panel.Dock = 'Left'
$panel.Width = 96
$form.Controls.Add($panel)
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 20000
$timer.Add_Tick({ $timer.Stop(); $form.Close() })
$timer.Start()
[System.Windows.Forms.Application]::Run($form)
"#,
        )
        .expect("write visible window fixture");
        let powershell =
            PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        assert!(
            powershell.is_file(),
            "Windows PowerShell fixture host exists"
        );
        let config = GameLaunchConfig {
            title: "Visible Fixture".into(),
            game_path: script_path.to_string_lossy().into_owned(),
            executable: powershell,
            working_directory: std::env::temp_dir(),
            arguments: vec![
                "-NoProfile".into(),
                "-STA".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                script_path.to_string_lossy().into_owned(),
            ],
            environment: BTreeMap::new(),
            validation_error: None,
            embedded_engine: None,
        };
        let mut session = GameLaunchSession::start_with_timeout(config, Duration::from_secs(20));
        let snapshot = wait_until_terminal(&mut session, Duration::from_secs(25));
        session.cancel();
        let _ = fs::remove_file(&script_path);
        assert_eq!(snapshot.phase, GameLaunchPhase::Running, "{snapshot:?}");
        let evidence = snapshot.first_frame.expect("verified client-area frame");
        assert!(
            evidence.width >= 300 && evidence.height >= 160,
            "{evidence:?}"
        );
        assert!(evidence.distinct_colors >= 2, "{evidence:?}");
        assert!(evidence.non_black_pixels >= 8, "{evidence:?}");
        assert!(evidence.window_title.contains("Fixture"), "{evidence:?}");
    }

    #[cfg(windows)]
    #[test]
    fn wine_compatibility_game_receives_pc_arguments_and_environment() {
        let root = std::env::temp_dir().join(format!(
            "must-you-launch-pc-settings-{}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("create PC settings fixture directory");
        let game = GameEntry {
            title: "PC Settings Fixture".into(),
            path: root.to_string_lossy().into_owned(),
            engine: Some("windows".into()),
            launch_target: Some(r"C:\Windows\System32\cmd.exe".into()),
            ..GameEntry::default()
        };
        let pc = PcEngineSettings {
            launch_arguments: r#"/C "echo env=%MUST_YOU_ENV% & exit /b 0""#.into(),
            environment: "MUST_YOU_ENV=probe-value".into(),
            ..PcEngineSettings::default()
        };
        let config = GameLaunchConfig::from_game_with_pc_settings(&game, &pc);
        assert_eq!(
            config.working_directory,
            PathBuf::from(r"C:\Windows\System32")
        );
        assert_eq!(
            config.environment.get("MUST_YOU_ENV").map(String::as_str),
            Some("probe-value")
        );
        assert_eq!(config.arguments.first().map(String::as_str), Some("/C"));
        let mut session = GameLaunchSession::start_with_timeout(config, Duration::from_secs(3));
        let snapshot = wait_until_terminal(&mut session, Duration::from_secs(5));
        assert!(
            snapshot
                .logs
                .iter()
                .any(|line| { line.stream == "stdout" && line.text.contains("env=probe-value") }),
            "{snapshot:?}"
        );
    }

    #[test]
    fn invalid_pc_launch_arguments_fail_before_spawn() {
        let root = std::env::temp_dir().join(format!(
            "must-you-launch-invalid-args-{}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("create invalid args fixture directory");
        let game = GameEntry {
            title: "Invalid Args".into(),
            path: root.to_string_lossy().into_owned(),
            engine: Some("windows".into()),
            launch_target: Some(r"C:\Windows\System32\cmd.exe".into()),
            ..GameEntry::default()
        };
        let pc = PcEngineSettings {
            launch_arguments: r#""unclosed"#.into(),
            ..PcEngineSettings::default()
        };
        let session =
            GameLaunchSession::start(GameLaunchConfig::from_game_with_pc_settings(&game, &pc));
        let snapshot = session.snapshot();
        assert_eq!(snapshot.phase, GameLaunchPhase::Failed);
        assert!(snapshot.process_id.is_none());
        assert!(snapshot.error.unwrap_or_default().contains("未闭合的引号"));
    }

    #[test]
    fn windows_script_and_msi_commands_match_flutter_launcher() {
        let root =
            std::env::temp_dir().join(format!("must-you-launch-command-{}", std::process::id()));
        fs::create_dir_all(&root).expect("create command fixture directory");
        let script = root.join("start.cmd");
        let script_game = GameEntry {
            title: "Script".into(),
            path: script.to_string_lossy().into_owned(),
            engine: Some("windows".into()),
            ..GameEntry::default()
        };
        let pc = PcEngineSettings {
            launch_arguments: r#"--flag "two words""#.into(),
            environment: "ONLY_WINDOWS=1".into(),
            ..PcEngineSettings::default()
        };
        let config = GameLaunchConfig::from_game_with_pc_settings(&script_game, &pc);
        assert_eq!(config.executable, PathBuf::from("cmd.exe"));
        assert_eq!(
            config.arguments,
            vec![
                "/d".to_owned(),
                "/c".to_owned(),
                "call".to_owned(),
                script.to_string_lossy().into_owned(),
                "--flag".to_owned(),
                "two words".to_owned(),
            ]
        );

        let msi = root.join("installer.msi");
        let msi_game = GameEntry {
            title: "MSI".into(),
            path: msi.to_string_lossy().into_owned(),
            engine: Some("windows".into()),
            ..GameEntry::default()
        };
        let config = GameLaunchConfig::from_game_with_pc_settings(&msi_game, &pc);
        assert_eq!(config.executable, PathBuf::from("msiexec.exe"));
        assert_eq!(
            config.arguments,
            vec![
                "/i".to_owned(),
                msi.to_string_lossy().into_owned(),
                "--flag".to_owned(),
                "two words".to_owned(),
            ]
        );

        let native_engine = GameEntry {
            engine: Some("ons".into()),
            ..script_game.clone()
        };
        let config = GameLaunchConfig::from_game_with_pc_settings(&native_engine, &pc);
        assert!(!config.arguments.iter().any(|argument| argument == "--flag"));
        assert!(
            !config
                .arguments
                .iter()
                .any(|argument| argument == "two words")
        );
        assert!(config.environment.is_empty());
    }

    #[test]
    fn native_engine_game_uses_windows_engine_launcher_plan() {
        let root = std::env::temp_dir().join(format!(
            "must-you-launch-native-engine-{}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("create native engine fixture directory");
        fs::write(root.join("krkr.exe"), b"fixture").expect("write bundled krkr launcher");
        fs::write(root.join("data.xp3"), b"fixture").expect("write data.xp3");
        let game = GameEntry {
            title: "Native KRKR".into(),
            path: root.to_string_lossy().into_owned(),
            engine: Some("kr2".into()),
            launch_target: Some("data.xp3".into()),
            ..GameEntry::default()
        };
        let config = GameLaunchConfig::from_game(&game);
        assert_eq!(config.executable, root.join("krkr.exe"));
        assert_eq!(config.working_directory, root);
        assert!(config.arguments.is_empty());
        assert!(config.validation_error.is_none());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn web_engine_game_resolves_index_html_protocol_handler() {
        let root =
            std::env::temp_dir().join(format!("must-you-launch-web-engine-{}", std::process::id()));
        let entry = root.join("www").join("index.html");
        fs::create_dir_all(entry.parent().expect("www parent")).expect("create web fixture");
        fs::write(&entry, b"<html></html>").expect("write index.html");
        let game = GameEntry {
            title: "Web Engine".into(),
            path: root.to_string_lossy().into_owned(),
            engine: Some("tyrano".into()),
            ..GameEntry::default()
        };
        let config = GameLaunchConfig::from_game(&game);
        assert_eq!(config.executable, PathBuf::from("rundll32.exe"));
        assert_eq!(config.arguments[0], "url.dll,FileProtocolHandler");
        assert_eq!(config.arguments[1], entry.to_string_lossy());
        assert_eq!(config.working_directory, root.join("www"));
        assert!(config.validation_error.is_none());
        fs::remove_dir_all(&root).ok();
    }
}
