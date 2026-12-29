#[cfg(all(feature = "gpu", not(gpu_surface)))]
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(target_os = "android"))]
use std::num::NonZeroU32;
#[cfg(all(feature = "gpu", not(gpu_surface)))]
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

#[cfg(not(target_os = "android"))]
use softbuffer::{Context, Surface};
use ui_render::{CpuRenderer, PixelBuffer, Scene};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::Key as WinitKey;
use winit::window::{Window, WindowId as WinitWindowId};

#[cfg(target_os = "android")]
mod android_surface;
#[cfg(target_os = "android")]
use android_surface::{configure_android_window, render_android_surface};

use crate::{
    App, AppContext, AppEvent, ButtonState, ClipboardWriteId, Command, FrameRequest, ImeEvent, Key,
    Modifiers, MouseButton, PRIMARY_WINDOW, PlatformError, RendererAutoPolicy, RendererKind,
    RendererSelection, RunOptions, ScrollUnit, TouchPhase, WindowId,
};

#[cfg(not(target_os = "android"))]
type SurfaceHandle = Surface<Arc<Window>, Arc<Window>>;

const IDLE_RELEASE_DELAY: Duration = Duration::from_millis(500);
// Win32 wait timers and event-loop dispatch wake a little after the requested
// deadline. Software frames with slack schedule this much early so the next
// frame starts near the display interval instead of after it. Full frames
// already exceed the interval and are unaffected.
const SOFTWARE_FRAME_WAKE_LEAD: Duration = Duration::from_micros(550);

#[cfg(gpu_surface)]
type SharedGpuSlot = Option<ui_render::SharedGpuDevice>;
#[cfg(all(feature = "gpu", not(gpu_surface)))]
type SharedGpuSlot = Option<Rc<RefCell<ui_render::GpuRenderer>>>;

#[derive(Debug)]
pub(crate) enum Wake {
    #[cfg(feature = "external-redraw")]
    Redraw(WindowId),
    WebView,
    #[cfg(target_family = "wasm")]
    ClipboardWrite(
        WindowId,
        ClipboardWriteId,
        Result<(), crate::ClipboardWriteError>,
    ),
    #[cfg(target_os = "android")]
    AndroidIme(crate::android_ime::AndroidImeMessage),
    #[cfg(target_os = "android")]
    AndroidAccessibility(crate::android_accessibility::AndroidAccessibilityMessage),
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    Accessibility(accesskit_winit::Event),
}

#[cfg(all(
    feature = "accessibility",
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
impl From<accesskit_winit::Event> for Wake {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Accessibility(event)
    }
}

#[cfg(test)]
mod renderer_switch_tests {
    use super::renderer_request_is_active;
    use crate::{RendererAutoPolicy, RendererKind, RendererSelection};

    fn selection(
        requested: RendererKind,
        policy: RendererAutoPolicy,
        selected: RendererKind,
        fallback_reason: Option<&str>,
    ) -> RendererSelection {
        RendererSelection {
            requested,
            policy,
            selected,
            fallback_reason: fallback_reason.map(str::to_owned),
        }
    }

    #[test]
    fn active_renderer_request_is_idempotent() {
        assert!(renderer_request_is_active(
            &selection(
                RendererKind::Gpu,
                RendererAutoPolicy::LowMemory,
                RendererKind::Gpu,
                None,
            ),
            RendererKind::Gpu,
            RendererAutoPolicy::LowMemory,
        ));
        assert!(renderer_request_is_active(
            &selection(
                RendererKind::Cpu,
                RendererAutoPolicy::LowMemory,
                RendererKind::Cpu,
                None,
            ),
            RendererKind::Cpu,
            RendererAutoPolicy::LowMemory,
        ));
        assert!(renderer_request_is_active(
            &selection(
                RendererKind::Auto,
                RendererAutoPolicy::Continuous,
                RendererKind::Gpu,
                None,
            ),
            RendererKind::Auto,
            RendererAutoPolicy::Continuous,
        ));
    }

    #[test]
    fn fallback_different_request_or_policy_is_not_treated_as_active() {
        let fallback = selection(
            RendererKind::Auto,
            RendererAutoPolicy::Continuous,
            RendererKind::Cpu,
            Some("GPU unavailable"),
        );
        assert!(!renderer_request_is_active(
            &fallback,
            RendererKind::Auto,
            RendererAutoPolicy::Continuous,
        ));
        let gpu = selection(
            RendererKind::Gpu,
            RendererAutoPolicy::LowMemory,
            RendererKind::Gpu,
            None,
        );
        assert!(!renderer_request_is_active(
            &gpu,
            RendererKind::Cpu,
            RendererAutoPolicy::LowMemory,
        ));
        assert!(!renderer_request_is_active(
            &gpu,
            RendererKind::Gpu,
            RendererAutoPolicy::Continuous,
        ));
    }
}

enum Renderer {
    Cpu(CpuRenderer),
    #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
    Skia(ui_render::NativeSkiaRenderer),
    #[cfg(gpu_surface)]
    GpuSurface(ui_render::GpuSurfaceRenderer<'static>),
    #[cfg(all(feature = "gpu", not(gpu_surface)))]
    Gpu(Rc<RefCell<ui_render::GpuRenderer>>),
}

impl Renderer {
    fn new(
        kind: RendererKind,
        #[cfg(feature = "gpu")] gpu_backend: ui_render::GpuBackend,
        #[cfg(feature = "gpu")] shared_gpu: &mut SharedGpuSlot,
        policy: RendererAutoPolicy,
        _window: Arc<Window>,
        _width: u32,
        _height: u32,
    ) -> Result<(Self, RendererSelection), PlatformError> {
        let resolved = |selected, fallback_reason| RendererSelection {
            requested: kind,
            policy,
            selected,
            fallback_reason,
        };
        match kind {
            RendererKind::Cpu => Ok((
                Self::Cpu(CpuRenderer::new()),
                resolved(RendererKind::Cpu, None),
            )),
            RendererKind::Auto => match policy {
                RendererAutoPolicy::LowMemory => Ok((
                    Self::Cpu(CpuRenderer::new()),
                    resolved(RendererKind::Cpu, None),
                )),
                RendererAutoPolicy::Continuous => {
                    #[cfg(feature = "gpu")]
                    match Self::new_gpu(gpu_backend, shared_gpu, _window, _width, _height) {
                        Ok(renderer) => Ok((renderer, resolved(RendererKind::Gpu, None))),
                        Err(error) => Ok((
                            Self::Cpu(CpuRenderer::new()),
                            resolved(RendererKind::Cpu, Some(error.0)),
                        )),
                    }
                    #[cfg(not(feature = "gpu"))]
                    {
                        Ok((
                            Self::Cpu(CpuRenderer::new()),
                            resolved(
                                RendererKind::Cpu,
                                Some("GPU renderer is not compiled into this build".into()),
                            ),
                        ))
                    }
                }
            },
            #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
            RendererKind::Skia => Ok((
                Self::Skia(ui_render::NativeSkiaRenderer::new()),
                resolved(RendererKind::Skia, None),
            )),
            RendererKind::Gpu => {
                #[cfg(feature = "gpu")]
                {
                    Ok((
                        Self::new_gpu(gpu_backend, shared_gpu, _window, _width, _height)?,
                        resolved(RendererKind::Gpu, None),
                    ))
                }
                #[cfg(not(feature = "gpu"))]
                {
                    Err(PlatformError(
                        "GPU renderer is unavailable; enable the gpu feature".into(),
                    ))
                }
            }
        }
    }

    #[cfg(feature = "gpu")]
    fn new_gpu(
        backend: ui_render::GpuBackend,
        shared: &mut SharedGpuSlot,
        window: Arc<Window>,
        width: u32,
        height: u32,
    ) -> Result<Self, PlatformError> {
        #[cfg(all(gpu_surface, target_os = "android"))]
        {
            // A NativeActivity hosts one window. Do not create a second
            // temporary surface just to probe a shared desktop device.
            let _ = shared;
            ui_render::GpuSurfaceRenderer::new_with_backend(window, width, height, backend)
                .map(Self::GpuSurface)
                .map_err(|error| PlatformError(error.to_string()))
        }
        #[cfg(all(gpu_surface, not(target_os = "android")))]
        {
            if shared.is_none() {
                let device = ui_render::SharedGpuDevice::new(window.clone(), backend)
                    .map_err(|error| PlatformError(error.to_string()))?;
                let presenter = ui_render::GpuSurfaceRenderer::new_with_shared_device(
                    window, width, height, &device,
                )
                .map_err(|error| PlatformError(error.to_string()))?;
                *shared = Some(device);
                return Ok(Self::GpuSurface(presenter));
            }
            if let Some(device) = shared.as_ref() {
                match ui_render::GpuSurfaceRenderer::new_with_shared_device(
                    window.clone(),
                    width,
                    height,
                    device,
                ) {
                    Ok(presenter) => return Ok(Self::GpuSurface(presenter)),
                    Err(error) => {
                        eprintln!(
                            "rustui shared GPU presenter unavailable for this window, using an independent device: {error}"
                        );
                    }
                }
            }
            Ok(Self::GpuSurface(
                ui_render::GpuSurfaceRenderer::new_with_backend(window, width, height, backend)
                    .map_err(|error| PlatformError(error.to_string()))?,
            ))
        }
        #[cfg(not(gpu_surface))]
        {
            let _ = (window, width, height);
            if let Some(renderer) = shared.as_ref() {
                return Ok(Self::Gpu(renderer.clone()));
            }
            let renderer = Rc::new(RefCell::new(
                ui_render::GpuRenderer::new_with_backend(backend)
                    .map_err(|error| PlatformError(error.to_string()))?,
            ));
            *shared = Some(renderer.clone());
            Ok(Self::Gpu(renderer))
        }
    }

    #[cfg(any(
        all(target_os = "android", feature = "native-skia"),
        all(feature = "gpu", not(gpu_surface))
    ))]
    fn render_into(
        &mut self,
        output: &mut PixelBuffer,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), PlatformError> {
        match self {
            Self::Cpu(renderer) => renderer
                .render_into(output, scene, width, height, scale)
                .map_err(|error| PlatformError(error.to_string())),
            #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
            Self::Skia(renderer) => {
                *output = renderer
                    .render_with_premultiplied_compositing(scene, width, height, scale)
                    .map_err(|error| PlatformError(error.to_string()))?;
                Ok(())
            }
            #[cfg(all(feature = "gpu", not(gpu_surface)))]
            Self::Gpu(renderer) => {
                *output = renderer
                    .borrow_mut()
                    .render(scene, width, height, scale)
                    .map_err(|error| PlatformError(error.to_string()))?;
                Ok(())
            }
            #[cfg(gpu_surface)]
            Self::GpuSurface(_) => unreachable!("window GPU renderer presents directly"),
        }
    }

    fn release_idle_resources(&mut self) {
        match self {
            Self::Cpu(renderer) => renderer.release_idle_resources(),
            #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
            Self::Skia(renderer) => renderer.release_idle_resources(),
            #[cfg(feature = "gpu")]
            _ => {}
        }
    }

    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    fn uses_software_surface(&self) -> bool {
        match self {
            #[cfg(gpu_surface)]
            Self::GpuSurface(_) => false,
            _ => true,
        }
    }
}

struct PendingRendererSwitch {
    previous: Renderer,
    selection: RendererSelection,
}

fn renderer_request_is_active(
    selection: &RendererSelection,
    request: RendererKind,
    policy: RendererAutoPolicy,
) -> bool {
    if selection.requested != request
        || selection.policy != policy
        || selection.fallback_reason.is_some()
    {
        return false;
    }
    match (request, policy) {
        (RendererKind::Auto, RendererAutoPolicy::LowMemory) => {
            selection.selected == RendererKind::Cpu
        }
        (RendererKind::Auto, RendererAutoPolicy::Continuous) => {
            selection.selected == RendererKind::Gpu
        }
        (kind, _) => selection.selected == kind,
    }
}

struct FrameStats {
    started: Instant,
    tick: Duration,
    delay_min: Duration,
    delay_max: Duration,
    delay_total: Duration,
    delay_samples: u32,
    last_report: Option<Instant>,
    first_attempt: Option<Instant>,
    last_attempt: Option<Instant>,
    attempts: u32,
    presented: u32,
    skipped: u32,
    wait_requests: u32,
    redraw_requests: u32,
    after_requests: u32,
    interval_total: Duration,
    interval_max: Duration,
    interval_max_at: Duration,
    intervals: Vec<Duration>,
    intervals_over_8ms: u32,
    intervals_over_16ms: u32,
    intervals_over_32ms: u32,
    app_total: Duration,
    app_max: Duration,
    present_total: Duration,
    present_max: Duration,
    frame_cost_max: Duration,
    frame_cost_max_at: Duration,
    first_cost: Duration,
    trace: [(Duration, Duration, u8); 23],
    trace_len: u8,
    previous_request: u8,
    accessibility_active: bool,
    accessibility_total: Duration,
    accessibility_max: Duration,
    input_total: Duration,
    input_max: Duration,
    input_samples: u32,
}

impl FrameStats {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            tick: Duration::ZERO,
            delay_min: Duration::MAX,
            delay_max: Duration::ZERO,
            delay_total: Duration::ZERO,
            delay_samples: 0,
            last_report: None,
            first_attempt: None,
            last_attempt: None,
            attempts: 0,
            presented: 0,
            skipped: 0,
            wait_requests: 0,
            redraw_requests: 0,
            after_requests: 0,
            interval_total: Duration::ZERO,
            interval_max: Duration::ZERO,
            interval_max_at: Duration::ZERO,
            intervals: Vec::new(),
            intervals_over_8ms: 0,
            intervals_over_16ms: 0,
            intervals_over_32ms: 0,
            app_total: Duration::ZERO,
            app_max: Duration::ZERO,
            present_total: Duration::ZERO,
            present_max: Duration::ZERO,
            frame_cost_max: Duration::ZERO,
            frame_cost_max_at: Duration::ZERO,
            first_cost: Duration::ZERO,
            trace: [(Duration::ZERO, Duration::ZERO, 0); 23],
            trace_len: 0,
            previous_request: 0,
            accessibility_active: false,
            accessibility_total: Duration::ZERO,
            accessibility_max: Duration::ZERO,
            input_total: Duration::ZERO,
            input_max: Duration::ZERO,
            input_samples: 0,
        }
    }

    fn record_accessibility(&mut self, elapsed: Duration) {
        self.accessibility_total += elapsed;
        self.accessibility_max = self.accessibility_max.max(elapsed);
    }

    fn record(
        &mut self,
        now: Instant,
        app: Duration,
        present: Duration,
        presented: bool,
        skipped: bool,
        request: FrameRequest,
        tick: Duration,
        accessibility_active: bool,
        input_latency: Option<Duration>,
    ) {
        self.tick = tick;
        self.accessibility_active = accessibility_active;
        if let Some(latency) = input_latency {
            self.input_total += latency;
            self.input_max = self.input_max.max(latency);
            self.input_samples += 1;
        }
        if let FrameRequest::After(delay) = request {
            self.delay_min = self.delay_min.min(delay);
            self.delay_max = self.delay_max.max(delay);
            self.delay_total += delay;
            self.delay_samples += 1;
        }
        self.attempts += 1;
        self.presented += u32::from(presented);
        self.skipped += u32::from(skipped);
        let request_code = match request {
            FrameRequest::Wait => 0,
            FrameRequest::Redraw => 1,
            FrameRequest::After(_) => 2,
        };
        match request {
            FrameRequest::Wait => self.wait_requests += 1,
            FrameRequest::Redraw => self.redraw_requests += 1,
            FrameRequest::After(_) => self.after_requests += 1,
        }
        let frame_cost = app.saturating_add(present);
        if let Some(previous) = self.last_attempt {
            let interval = now.saturating_duration_since(previous);
            self.interval_total += interval;
            self.intervals.push(interval);
            if interval > self.interval_max {
                self.interval_max = interval;
                self.interval_max_at = self
                    .first_attempt
                    .map_or(Duration::ZERO, |first| now.saturating_duration_since(first));
            }
            if interval > Duration::from_millis(8) {
                self.intervals_over_8ms = self.intervals_over_8ms.saturating_add(1);
            }
            if interval > Duration::from_millis(16) {
                self.intervals_over_16ms = self.intervals_over_16ms.saturating_add(1);
            }
            if interval > Duration::from_millis(32) {
                self.intervals_over_32ms = self.intervals_over_32ms.saturating_add(1);
            }
            if usize::from(self.trace_len) < self.trace.len() {
                self.trace[usize::from(self.trace_len)] =
                    (interval, frame_cost, self.previous_request);
                self.trace_len += 1;
            }
        } else {
            self.first_attempt = Some(now);
            self.first_cost = frame_cost;
        }
        if frame_cost > self.frame_cost_max {
            self.frame_cost_max = frame_cost;
            self.frame_cost_max_at = self
                .first_attempt
                .map_or(Duration::ZERO, |first| now.saturating_duration_since(first));
        }
        self.last_attempt = Some(now);
        self.previous_request = request_code;
        self.app_total += app;
        self.app_max = self.app_max.max(app);
        self.present_total += present;
        self.present_max = self.present_max.max(present);
        let report_start = self.last_report.unwrap_or(self.started);
        let elapsed = now.saturating_duration_since(report_start);
        if elapsed >= Duration::from_secs(1) {
            self.report(now, "interval");
        }
    }

    fn pending(&self) -> bool {
        self.attempts > 0
    }

    fn quiet_for(&self, now: Instant) -> Duration {
        self.last_attempt
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last))
    }

    fn report(&mut self, now: Instant, reason: &str) {
        let report_start = self.last_report.unwrap_or(self.started);
        let elapsed = now.saturating_duration_since(report_start);
        let active = self
            .first_attempt
            .zip(self.last_attempt)
            .map(|(first, last)| last.saturating_duration_since(first))
            .unwrap_or(Duration::ZERO);
        let intervals = self.attempts.saturating_sub(1) as f64;
        let mut sorted_intervals = self.intervals.clone();
        sorted_intervals.sort_unstable();
        let p95_index = sorted_intervals
            .len()
            .saturating_mul(95)
            .div_ceil(100)
            .saturating_sub(1);
        let p95 = sorted_intervals
            .get(p95_index)
            .copied()
            .unwrap_or(Duration::ZERO);
        let fps = if active.is_zero() {
            0.0
        } else {
            intervals / active.as_secs_f64()
        };
        let samples = self.attempts.max(1) as f64;
        let delay_samples = self.delay_samples.max(1) as f64;
        let delay_min = if self.delay_samples == 0 {
            Duration::ZERO
        } else {
            self.delay_min
        };
        let trace = (0..usize::from(self.trace_len))
            .map(|index| {
                let (interval, cost, request) = self.trace[index];
                format!(
                    "{:.2}:{:.2}:{}",
                    interval.as_secs_f64() * 1000.0,
                    cost.as_secs_f64() * 1000.0,
                    match request {
                        0 => "W",
                        1 => "R",
                        _ => "A",
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        eprintln!(
            "rustui frame stats reason={} tick_ms={:.3} delay_min_ms={:.3} delay_avg_ms={:.3} delay_max_ms={:.3} elapsed_ms={:.0} active_ms={:.0} attempts={} presented={} skipped={} fps={:.1} interval_avg_ms={:.2} interval_p95_ms={:.2} interval_max_ms={:.2} interval_max_at_ms={:.2} intervals_over_8ms={} intervals_over_16ms={} intervals_over_32ms={} app_avg_ms={:.2} app_max_ms={:.2} present_avg_ms={:.2} present_max_ms={:.2} frame_cost_max_ms={:.2} frame_cost_max_at_ms={:.2} first_cost_ms={:.2} input_to_present_avg_ms={:.2} input_to_present_max_ms={:.2} input_samples={} trace_interval_cost_request={} a11y_active={} a11y_avg_ms={:.2} a11y_max_ms={:.2} wait={} redraw={} after={}",
            reason,
            self.tick.as_secs_f64() * 1000.0,
            delay_min.as_secs_f64() * 1000.0,
            self.delay_total.as_secs_f64() * 1000.0 / delay_samples,
            self.delay_max.as_secs_f64() * 1000.0,
            elapsed.as_secs_f64() * 1000.0,
            active.as_secs_f64() * 1000.0,
            self.attempts,
            self.presented,
            self.skipped,
            fps,
            self.interval_total.as_secs_f64() * 1000.0 / intervals.max(1.0),
            p95.as_secs_f64() * 1000.0,
            self.interval_max.as_secs_f64() * 1000.0,
            self.interval_max_at.as_secs_f64() * 1000.0,
            self.intervals_over_8ms,
            self.intervals_over_16ms,
            self.intervals_over_32ms,
            self.app_total.as_secs_f64() * 1000.0 / samples,
            self.app_max.as_secs_f64() * 1000.0,
            self.present_total.as_secs_f64() * 1000.0 / samples,
            self.present_max.as_secs_f64() * 1000.0,
            self.frame_cost_max.as_secs_f64() * 1000.0,
            self.frame_cost_max_at.as_secs_f64() * 1000.0,
            self.first_cost.as_secs_f64() * 1000.0,
            self.input_total.as_secs_f64() * 1000.0 / f64::from(self.input_samples.max(1)),
            self.input_max.as_secs_f64() * 1000.0,
            self.input_samples,
            trace,
            self.accessibility_active,
            self.accessibility_total.as_secs_f64() * 1000.0 / samples,
            self.accessibility_max.as_secs_f64() * 1000.0,
            self.wait_requests,
            self.redraw_requests,
            self.after_requests,
        );
        self.last_report = Some(now);
        self.delay_min = Duration::MAX;
        self.delay_max = Duration::ZERO;
        self.delay_total = Duration::ZERO;
        self.delay_samples = 0;
        self.first_attempt = None;
        self.last_attempt = None;
        self.attempts = 0;
        self.presented = 0;
        self.skipped = 0;
        self.wait_requests = 0;
        self.redraw_requests = 0;
        self.after_requests = 0;
        self.interval_total = Duration::ZERO;
        self.interval_max = Duration::ZERO;
        self.interval_max_at = Duration::ZERO;
        self.intervals.clear();
        self.intervals_over_8ms = 0;
        self.intervals_over_16ms = 0;
        self.intervals_over_32ms = 0;
        self.app_total = Duration::ZERO;
        self.app_max = Duration::ZERO;
        self.present_total = Duration::ZERO;
        self.present_max = Duration::ZERO;
        self.frame_cost_max = Duration::ZERO;
        self.frame_cost_max_at = Duration::ZERO;
        self.first_cost = Duration::ZERO;
        self.trace_len = 0;
        self.previous_request = 0;
        self.accessibility_total = Duration::ZERO;
        self.accessibility_max = Duration::ZERO;
        self.input_total = Duration::ZERO;
        self.input_max = Duration::ZERO;
        self.input_samples = 0;
    }
}

struct WindowState {
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    backdrop: crate::window_backdrop::WindowBackdrop,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    adapter: accesskit_winit::Adapter,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    accessibility_active: bool,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    accessibility_dirty: bool,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    accessibility_animation_deferred: bool,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    accessibility_animation_since: Option<Instant>,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    last_accessibility_update: Option<Instant>,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    last_frame_request: FrameRequest,
    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    accessibility_priority: bool,
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    chrome: Option<crate::window_chrome::WindowChrome>,
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    chrome_state: Option<crate::window_chrome::ChromeVisualState>,
    #[cfg(not(target_os = "android"))]
    surface: Option<SurfaceHandle>,
    // Fields are dropped in declaration order: surface, context, then window.
    #[cfg(not(target_os = "android"))]
    context: Option<Context<Arc<Window>>>,
    window: Arc<Window>,
    renderer: Renderer,
    #[cfg(feature = "gpu")]
    gpu_backend: ui_render::GpuBackend,
    pending_renderer_switch: Option<PendingRendererSwitch>,
    frame: PixelBuffer,
    modifiers: Modifiers,
    deadline: Option<Instant>,
    idle_deadline: Option<Instant>,
    #[cfg(all(target_os = "windows", feature = "native"))]
    released_surface: bool,
    animation_interval: Option<Duration>,
    occluded: bool,
    ime_allowed: Option<bool>,
    frame_stats: FrameStats,
    pending_input: Option<Instant>,
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    first_frame_presented: bool,
}

impl WindowState {
    fn request_redraw(&mut self) {
        self.idle_deadline = None;
        if !self.occluded {
            self.window.request_redraw();
        }
    }

    fn is_minimized(&self) -> bool {
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        {
            self.window.is_minimized() == Some(true)
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            false
        }
    }

    fn release_idle_resources(&mut self) {
        self.idle_deadline = None;
        self.pending_input = None;
        #[cfg(all(target_os = "windows", feature = "native"))]
        {
            self.released_surface |= self.surface.is_some() || !self.frame.rgba.is_empty();
        }
        self.renderer.release_idle_resources();
        self.frame.release();
        // Win32 BitBlt copies the completed frame into the window. Its source
        // DIB can go idle too. The next software frame recreates the surface.
        #[cfg(target_os = "windows")]
        self.release_software_surface();
    }

    #[cfg(not(target_os = "android"))]
    fn release_software_surface(&mut self) {
        self.surface = None;
        self.context = None;
    }

    fn release_background_resources(&mut self) {
        self.deadline = None;
        self.release_idle_resources();
        #[cfg(not(any(target_os = "android", target_os = "windows")))]
        self.release_software_surface();
    }
}

struct Host<A: App> {
    app: A,
    context: AppContext,
    options: Option<RunOptions>,
    frame_stats_enabled: bool,
    software_frame_wake_lead: Duration,
    webviews: crate::webview::Manager,
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(any(
        target_family = "wasm",
        all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        )
    ))]
    proxy: winit::event_loop::EventLoopProxy<Wake>,
    windows: HashMap<WindowId, WindowState>,
    #[cfg(feature = "gpu")]
    shared_gpu: SharedGpuSlot,
    ids: HashMap<WinitWindowId, WindowId>,
    #[cfg(target_os = "windows")]
    pending_closes: Vec<WindowId>,
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    closing: HashMap<WinitWindowId, WindowId>,
    error: Option<PlatformError>,
    #[cfg(target_os = "android")]
    android_app: crate::AndroidApp,
    #[cfg(target_os = "android")]
    android_ime: Option<crate::android_ime::AndroidImeBridge>,
    #[cfg(target_os = "android")]
    android_ime_error: Option<String>,
    #[cfg(target_os = "android")]
    android_system_insets_px: Option<[i32; 4]>,
    #[cfg(target_os = "android")]
    android_accessibility: Option<crate::android_accessibility::AndroidAccessibilityBridge>,
    #[cfg(target_os = "android")]
    android_accessibility_error: Option<String>,
}

impl<A: App> Host<A> {
    fn emit(&mut self, window: WindowId, event: AppEvent) {
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        // Wheel input changes the accessible bounds on the next presentation.
        // Coalesce events until that frame, not until idle resource release.
        let accessibility_priority = matches!(
            &event,
            AppEvent::RendererChanged(_) | AppEvent::MouseWheel { .. }
        );
        self.app.event(window, event, &mut self.context);
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        if accessibility_priority && let Some(state) = self.windows.get_mut(&window) {
            state.accessibility_dirty = true;
            state.accessibility_animation_deferred = true;
            state.accessibility_priority = true;
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn write_clipboard_text(&mut self, window: WindowId, request: ClipboardWriteId, text: String) {
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        let result = crate::clipboard::write_desktop(&mut self.clipboard, text);
        #[cfg(target_os = "android")]
        let result = crate::clipboard::write_android(&self.android_app, &text);
        #[cfg(target_os = "ios")]
        let result = crate::clipboard::write_ios(&text);
        #[cfg(not(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos",
            target_os = "android",
            target_os = "ios"
        )))]
        let result = {
            drop(text);
            Err(crate::ClipboardWriteError::Unavailable)
        };
        self.emit(window, AppEvent::ClipboardWriteFinished { request, result });
    }

    #[cfg(target_family = "wasm")]
    fn write_clipboard_text(&mut self, window: WindowId, request: ClipboardWriteId, text: String) {
        let proxy = self.proxy.clone();
        crate::clipboard::write_web(&text, move |result| {
            // The event loop may have closed before the browser settled its promise.
            let _ = proxy.send_event(Wake::ClipboardWrite(window, request, result));
        });
    }

    #[cfg(target_os = "android")]
    fn emit_android_system_insets(&mut self) {
        let (Some([left, top, right, bottom]), Some(window)) = (
            self.android_system_insets_px,
            self.windows.get(&PRIMARY_WINDOW),
        ) else {
            return;
        };
        let scale = window.window.scale_factor();
        self.emit(
            PRIMARY_WINDOW,
            AppEvent::AndroidSystemInsets(crate::AndroidSystemInsets {
                left: f64::from(left.max(0)) / scale,
                top: f64::from(top.max(0)) / scale,
                right: f64::from(right.max(0)) / scale,
                bottom: f64::from(bottom.max(0)) / scale,
            }),
        );
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, window: WindowId, error: PlatformError) {
        self.emit(window, AppEvent::PlatformError(error.to_string()));
        self.error = Some(error);
        event_loop.exit();
    }

    fn request_close(&mut self, window: WindowId) -> bool {
        self.emit(window, AppEvent::CloseRequested);
        self.app.close_requested(window, &mut self.context) == crate::CloseDecision::Allow
    }

    fn frame_failed(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: WindowId,
        error: PlatformError,
    ) {
        self.emit(window, AppEvent::PlatformError(error.to_string()));
        if self.app.frame_error(window, &mut self.context) == crate::FrameErrorPolicy::Exit {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn create_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        options: RunOptions,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "android")]
        if !self.windows.is_empty() {
            return Err(PlatformError(
                "Android NativeActivity supports one window per activity".into(),
            ));
        }
        let minimum = options.minimum_size;
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        let minimum = minimum.or_else(|| options.window_chrome.then_some((720.0, 560.0)));
        let (min_width, min_height) = minimum.unwrap_or_default();
        let mut attributes = Window::default_attributes()
            .with_title(options.title)
            .with_active(options.active)
            .with_inner_size(LogicalSize::new(
                options.width.max(min_width),
                options.height.max(min_height),
            ));
        if let Some((width, height)) = minimum {
            attributes = attributes.with_min_inner_size(LogicalSize::new(width, height));
        }
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        if options.window_chrome {
            attributes = attributes.with_visible(false);
        }
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        {
            attributes = attributes.with_visible(false);
        }
        #[cfg(target_family = "wasm")]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            attributes = attributes.with_append(true);
        }
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|error| PlatformError(error.to_string()))?,
        );
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        let chrome = if options.window_chrome {
            let mut chrome = crate::window_chrome::WindowChrome::new(window.clone());
            chrome
                .install_native()
                .map_err(|error| PlatformError(error.to_string()))?;
            chrome.set_caption_client_left(options.caption_client_left);
            chrome
                .set_minimum_size(min_width, min_height)
                .map_err(|error| PlatformError(error.to_string()))?;
            chrome
                .size_initial_client(options.width.max(min_width), options.height.max(min_height))
                .map_err(|error| PlatformError(error.to_string()))?;
            Some(chrome)
        } else {
            None
        };
        let size = window.inner_size();
        let (renderer, selection) = Renderer::new(
            options.renderer,
            #[cfg(feature = "gpu")]
            options.gpu_backend,
            #[cfg(feature = "gpu")]
            &mut self.shared_gpu,
            options.renderer_auto_policy,
            window.clone(),
            size.width,
            size.height,
        )?;
        eprintln!(
            "rustui renderer resolved requested={} policy={} selected={} fallback_reason={}",
            selection.requested.name(),
            selection.policy.name(),
            selection.selected.name(),
            selection.fallback_reason.as_deref().unwrap_or("none"),
        );
        self.context.renderer_selections.insert(id, selection);
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        let adapter = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        );
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        window.set_visible(true);
        #[cfg(all(
            target_os = "windows",
            feature = "window-chrome",
            not(feature = "accessibility")
        ))]
        if options.window_chrome {
            window.set_visible(true);
        }
        let scale_factor = window.scale_factor();
        self.ids.insert(window.id(), id);
        self.windows.insert(
            id,
            WindowState {
                #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
                backdrop: {
                    let backdrop = crate::window_backdrop::WindowBackdrop::new(window.clone());
                    #[cfg(feature = "window-chrome")]
                    let backdrop = backdrop.with_custom_chrome(options.window_chrome);
                    backdrop
                },
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                adapter,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                accessibility_active: false,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                accessibility_dirty: false,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                accessibility_animation_deferred: false,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                accessibility_animation_since: None,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                last_accessibility_update: None,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                last_frame_request: FrameRequest::Wait,
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                accessibility_priority: false,
                #[cfg(all(target_os = "windows", feature = "window-chrome"))]
                chrome,
                #[cfg(all(target_os = "windows", feature = "window-chrome"))]
                chrome_state: None,
                window: window.clone(),
                #[cfg(not(target_os = "android"))]
                context: None,
                #[cfg(not(target_os = "android"))]
                surface: None,
                renderer,
                #[cfg(feature = "gpu")]
                gpu_backend: options.gpu_backend,
                pending_renderer_switch: None,
                frame: PixelBuffer {
                    width: 0,
                    height: 0,
                    rgba: Vec::new(),
                },
                idle_deadline: None,
                #[cfg(all(target_os = "windows", feature = "native"))]
                released_surface: false,
                animation_interval: None,
                occluded: false,
                modifiers: Modifiers::default(),
                deadline: None,
                ime_allowed: None,
                frame_stats: FrameStats::new(),
                pending_input: None,
                #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
                first_frame_presented: false,
            },
        );
        self.emit(
            id,
            AppEvent::Opened {
                width: size.width,
                height: size.height,
                scale_factor,
            },
        );
        #[cfg(target_os = "android")]
        self.emit_android_system_insets();
        if let Some(theme) = window.theme() {
            self.emit(
                id,
                AppEvent::SystemThemeChanged {
                    dark: theme == winit::window::Theme::Dark,
                },
            );
        }
        window.request_redraw();
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    fn close_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        self.webviews.close_window(id);
        if let Some(state) = self.windows.remove(&id) {
            self.ids.remove(&state.window.id());
            drop(state);
            self.emit(id, AppEvent::Destroyed);
            if self.windows.is_empty() {
                event_loop.exit();
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn close_window(&mut self, _event_loop: &ActiveEventLoop, id: WindowId) {
        self.webviews.close_window(id);
        if let Some(state) = self.windows.remove(&id) {
            self.closing.insert(state.window.id(), id);
            drop(state);
        }
    }

    #[cfg(target_os = "windows")]
    fn close_window(&mut self, _event_loop: &ActiveEventLoop, id: WindowId) {
        if self.windows.contains_key(&id) && !self.pending_closes.contains(&id) {
            self.pending_closes.push(id);
        }
    }

    #[cfg(target_os = "windows")]
    fn finish_pending_closes(&mut self, event_loop: &ActiveEventLoop) {
        for id in std::mem::take(&mut self.pending_closes) {
            self.webviews.close_window(id);
            if let Some(state) = self.windows.remove(&id) {
                self.closing.insert(state.window.id(), id);
                // Winit posts destruction to its event loop; keep the ID until
                // the native Destroyed event arrives before exiting the loop.
                drop(state);
            }
        }
        if self.windows.is_empty() && self.closing.is_empty() {
            event_loop.exit();
        }
    }

    fn commands(&mut self, event_loop: &ActiveEventLoop) {
        while !self.context.commands.is_empty() {
            let commands = std::mem::take(&mut self.context.commands);
            for command in commands {
                match command {
                    Command::Redraw(id) => {
                        if let Some(state) = self.windows.get_mut(&id) {
                            state.deadline = None;
                            state.request_redraw();
                        }
                    }
                    Command::SwitchRenderer(id, request, policy) => {
                        let has_pending = self
                            .windows
                            .get(&id)
                            .is_some_and(|state| state.pending_renderer_switch.is_some());
                        if has_pending {
                            self.emit(
                                id,
                                AppEvent::RendererChanged(Err(
                                    "renderer switch is waiting for first presentation".into(),
                                )),
                            );
                            continue;
                        }
                        let unchanged = self
                            .context
                            .renderer_selections
                            .get(&id)
                            .filter(|selection| {
                                renderer_request_is_active(selection, request, policy)
                            })
                            .cloned();
                        if let Some(selection) = unchanged {
                            eprintln!(
                                "rustui renderer switch unchanged requested={} policy={} selected={} fallback_reason=none",
                                selection.requested.name(),
                                selection.policy.name(),
                                selection.selected.name(),
                            );
                            self.emit(id, AppEvent::RendererChanged(Ok(selection)));
                            continue;
                        }
                        #[cfg(all(target_os = "android", gpu_surface))]
                        if self.windows.get(&id).is_some_and(|state| {
                            matches!(state.renderer, Renderer::GpuSurface(_))
                                || request == RendererKind::Gpu
                                || (request == RendererKind::Auto
                                    && policy == RendererAutoPolicy::Continuous)
                        }) {
                            // A CPU-locked BufferQueue cannot be reconnected to a
                            // GPU producer on the same live Android native window.
                            self.emit(id, AppEvent::RendererChanged(Err(
                                "Android requires a new native window to change the GPU producer".into()
                            )));
                            continue;
                        }
                        let created = if let Some(state) = self.windows.get(&id) {
                            let size = state.window.inner_size();
                            let window = state.window.clone();
                            #[cfg(feature = "gpu")]
                            let backend = state.gpu_backend;
                            Renderer::new(
                                request,
                                #[cfg(feature = "gpu")]
                                backend,
                                #[cfg(feature = "gpu")]
                                &mut self.shared_gpu,
                                policy,
                                window,
                                size.width,
                                size.height,
                            )
                        } else {
                            Err(PlatformError("window not found".into()))
                        };
                        match created {
                            Ok((renderer, selection)) => {
                                if let Some(state) = self.windows.get_mut(&id) {
                                    let previous = std::mem::replace(&mut state.renderer, renderer);
                                    state.pending_renderer_switch = Some(PendingRendererSwitch {
                                        previous,
                                        selection: selection.clone(),
                                    });
                                    state.deadline = None;
                                    state.request_redraw();
                                    eprintln!(
                                        "rustui renderer switch pending requested={} policy={} selected={} fallback_reason={}",
                                        selection.requested.name(),
                                        selection.policy.name(),
                                        selection.selected.name(),
                                        selection.fallback_reason.as_deref().unwrap_or("none"),
                                    );
                                } else {
                                    self.emit(
                                        id,
                                        AppEvent::RendererChanged(Err("window not found".into())),
                                    );
                                }
                            }
                            Err(error) => {
                                eprintln!("rustui renderer switch rejected error={}", error.0);
                                self.emit(id, AppEvent::RendererChanged(Err(error.0)));
                            }
                        }
                    }
                    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
                    Command::SetFullscreen(id, enabled) => {
                        if let Some(state) = self.windows.get(&id) {
                            state.window.set_fullscreen(
                                enabled.then_some(winit::window::Fullscreen::Borderless(None)),
                            );
                        }
                    }
                    Command::CreateWindow(id, options) => {
                        if let Err(error) = self.create_window(event_loop, id, options) {
                            self.emit(id, AppEvent::PlatformError(error.to_string()));
                        }
                    }
                    Command::CloseWindow(id) => self.close_window(event_loop, id),
                    Command::WriteClipboardText(id, request, text) => {
                        self.write_clipboard_text(id, request, text);
                    }
                    Command::Exit => {
                        #[cfg(target_os = "windows")]
                        {
                            let ids: Vec<_> = self.windows.keys().copied().collect();
                            for id in ids {
                                self.close_window(event_loop, id);
                            }
                            if self.windows.is_empty() && self.closing.is_empty() {
                                event_loop.exit();
                            }
                        }
                        #[cfg(not(target_os = "windows"))]
                        event_loop.exit();
                    }
                    Command::ImeAllowed(id, allowed) => {
                        #[cfg(not(target_os = "android"))]
                        if let Some(state) = self.windows.get_mut(&id) {
                            if state.ime_allowed != Some(allowed) {
                                state.window.set_ime_allowed(allowed);
                                state.ime_allowed = Some(allowed);
                            }
                        }
                        #[cfg(target_os = "android")]
                        {
                            let changed = self
                                .windows
                                .get(&id)
                                .is_some_and(|state| state.ime_allowed != Some(allowed));
                            if changed {
                                let bridge = self
                                    .android_ime
                                    .as_mut()
                                    .map(|bridge| bridge.set_enabled(allowed));
                                let fallback = match bridge {
                                    Some(Ok(())) => {
                                        self.emit(
                                            id,
                                            AppEvent::Ime(if allowed {
                                                ImeEvent::Enabled
                                            } else {
                                                ImeEvent::Disabled
                                            }),
                                        );
                                        false
                                    }
                                    Some(Err(error)) => {
                                        self.emit(
                                            id,
                                            AppEvent::PlatformError(format!(
                                                "Android IME: {error}"
                                            )),
                                        );
                                        self.android_ime.take();
                                        true
                                    }
                                    None => true,
                                };
                                if let Some(state) = self.windows.get_mut(&id) {
                                    if fallback {
                                        state.window.set_ime_allowed(allowed);
                                    }
                                    state.ime_allowed = Some(allowed);
                                }
                            }
                        }
                    }
                    #[cfg(target_os = "android")]
                    Command::ImeTextState(id, state) => {
                        if let Some(bridge) = &mut self.android_ime {
                            if let Err(error) = bridge.sync(state) {
                                self.emit(
                                    id,
                                    AppEvent::PlatformError(format!("Android IME state: {error}")),
                                );
                                self.android_ime.take();
                                if let Some(state) = self.windows.get(&id) {
                                    state
                                        .window
                                        .set_ime_allowed(state.ime_allowed.unwrap_or(false));
                                }
                                self.emit(id, AppEvent::Ime(ImeEvent::Disabled));
                            }
                        }
                    }
                    #[cfg(target_os = "android")]
                    Command::ImeShow(id) => {
                        if self.windows.contains_key(&id) {
                            let result = self
                                .android_ime
                                .as_ref()
                                .ok_or_else(|| "Android IME input view is unavailable".to_owned())
                                .and_then(|bridge| bridge.show());
                            if let Err(error) = result {
                                self.emit(
                                    id,
                                    AppEvent::PlatformError(format!("Android IME show: {error}")),
                                );
                            }
                        }
                    }
                    #[cfg(target_os = "android")]
                    Command::AndroidSystemBarIcons(id, dark_status, dark_navigation) => {
                        if self.windows.contains_key(&id) {
                            let result = crate::android_ime::with_activity(
                                &self.android_app,
                                |env, activity| {
                                    env.call_method(
                                        activity,
                                        "setRustUiSystemBarIcons",
                                        "(ZZ)V",
                                        &[
                                            jni::objects::JValue::Bool(u8::from(dark_status)),
                                            jni::objects::JValue::Bool(u8::from(dark_navigation)),
                                        ],
                                    )?;
                                    Ok(())
                                },
                            );
                            if let Err(error) = result {
                                self.emit(
                                    id,
                                    AppEvent::PlatformError(format!(
                                        "Android system bar icons: {error}"
                                    )),
                                );
                            }
                        }
                    }
                    Command::ImeCursorArea(id, x, y, width, height) => {
                        if let Some(state) = self.windows.get(&id) {
                            state.window.set_ime_cursor_area(
                                LogicalPosition::new(x, y),
                                LogicalSize::new(width, height),
                            );
                        }
                    }
                    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
                    Command::WindowChrome(id, command) => {
                        let result = self
                            .windows
                            .get(&id)
                            .and_then(|state| state.chrome.as_ref())
                            .ok_or_else(|| "window chrome is not enabled".to_owned())
                            .and_then(|chrome| {
                                chrome.execute(command).map_err(|error| error.to_string())
                            });
                        match result {
                            Ok(crate::window_chrome::WindowChromeReply::Requested) => (),
                            Ok(crate::window_chrome::WindowChromeReply::CloseViaHost) => {
                                if self.request_close(id) {
                                    self.close_window(event_loop, id);
                                }
                            }
                            Err(error) => self.emit(id, AppEvent::PlatformError(error)),
                        }
                    }
                    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
                    Command::WindowChromeTheme(id, dark) => {
                        let result = self
                            .windows
                            .get(&id)
                            .and_then(|state| state.chrome.as_ref())
                            .ok_or_else(|| "window chrome is not enabled".to_owned())
                            .and_then(|chrome| {
                                chrome
                                    .set_native_theme(dark)
                                    .map_err(|error| error.to_string())
                            });
                        if let Err(error) = result {
                            self.emit(id, AppEvent::PlatformError(error));
                        }
                    }
                    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
                    Command::WindowBackdrop(id, enabled, dark, kind) => {
                        use crate::window_backdrop::{
                            WindowBackdropError, WindowBackdropRequest, WindowSurfaceAlpha,
                        };
                        let result = self.windows.get_mut(&id)
                            .ok_or_else(|| WindowBackdropError::WindowHandle("window not found".into()))
                            .and_then(|state| {
                                let cpu = state.renderer.uses_software_surface();
                                let mut reply = state.backdrop.apply(WindowBackdropRequest {
                                    enabled, dark, kind,
                                    surface_alpha: if cpu { WindowSurfaceAlpha::AlphaComposited }
                                        else { WindowSurfaceAlpha::Opaque },
                                })?;
                                if cpu && reply.configured {
                                    reply.presentation = crate::window_backdrop::WindowBackdropPresentation::AlphaComposited;
                                }
                                Ok(reply)
                            });
                        self.emit(id, AppEvent::WindowBackdropChanged(result));
                        if let Some(state) = self.windows.get_mut(&id) {
                            state.request_redraw();
                        }
                    }
                    Command::WebView(command) => {
                        let event = self.webviews.command(
                            command,
                            &self
                                .windows
                                .iter()
                                .map(|(id, state)| (*id, state.window.clone()))
                                .collect(),
                        );
                        if let Some((id, event)) = event {
                            self.emit(id, AppEvent::WebView(event));
                        }
                    }
                }
            }
        }
    }

    fn draw(&mut self, id: WindowId) -> Result<(), PlatformError> {
        #[cfg(all(
            target_os = "windows",
            feature = "window-chrome",
            feature = "window-backdrop"
        ))]
        if let Some(reset) = self
            .windows
            .get(&id)
            .and_then(|state| state.chrome.as_ref())
            .and_then(crate::window_chrome::WindowChrome::take_backdrop_change)
        {
            self.emit(id, AppEvent::WindowBackdropEnvironmentChanged { reset });
        }
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            let (visual, error) = if let Some(state) = self.windows.get_mut(&id) {
                if let Some(chrome) = &state.chrome {
                    let visual = chrome.native_visual_state();
                    let changed = (visual != state.chrome_state).then_some(visual).flatten();
                    state.chrome_state = visual;
                    (changed, chrome.take_native_error())
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };
            if let Some(visual) = visual {
                self.emit(id, AppEvent::WindowChromeState(visual));
            }
            if let Some(error) = error {
                self.emit(id, AppEvent::PlatformError(error.to_string()));
            }
        }
        let software_frame_wake_lead = self.software_frame_wake_lead;
        let Some(state) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        if state.occluded || state.is_minimized() {
            state.release_background_resources();
            self.app.release_idle_resources(id);
            return Ok(());
        }
        state.idle_deadline = None;
        #[cfg(target_os = "android")]
        let surface = self.android_app.native_window();
        #[cfg(target_os = "android")]
        let Some(surface) = surface.as_ref() else {
            return Ok(());
        };
        #[cfg(target_os = "android")]
        let (size, mut buffer) = android_surface::frame_target(&state.renderer, surface)?;
        #[cfg(not(target_os = "android"))]
        let size = state.window.inner_size();
        let scale = state.window.scale_factor();
        if size.width == 0 || size.height == 0 {
            state.release_background_resources();
            self.app.release_idle_resources(id);
            #[cfg(gpu_surface)]
            if let Some(state) = self.windows.get_mut(&id) {
                if let Renderer::GpuSurface(renderer) = &mut state.renderer {
                    renderer
                        .resize(size.width, size.height)
                        .map_err(|error| PlatformError(error.to_string()))?;
                }
            }
            return Ok(());
        }
        // Query at most once per display change. On Windows asking for the
        // current video mode on every frame can itself block the event loop.
        self.context.animation_interval = *state.animation_interval.get_or_insert_with(|| {
            let rate = state
                .window
                .current_monitor()
                .and_then(|monitor| monitor.refresh_rate_millihertz())
                .filter(|rate| *rate != 0)
                .unwrap_or(60_000);
            Duration::from_secs_f64(1000.0 / f64::from(rate))
        });
        let frame_start = Instant::now();
        let frame = self
            .app
            .frame(id, size.width, size.height, scale, &mut self.context);
        let app_duration = frame_start.elapsed();
        let frame_interval = self.context.animation_interval;
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        let accessibility_active = self
            .windows
            .get(&id)
            .is_some_and(|state| state.accessibility_active);
        #[cfg(not(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        )))]
        let accessibility_active = false;
        let state = self
            .windows
            .get_mut(&id)
            .expect("window exists during frame callback");
        #[cfg(gpu_surface)]
        let presentation = match (|| -> Result<ui_render::SurfaceFrame, PlatformError> {
            if let Renderer::GpuSurface(renderer) = &mut state.renderer {
                renderer
                    .resize(size.width, size.height)
                    .map_err(|error| PlatformError(error.to_string()))?;
                return renderer
                    .present(&frame.scene, scale)
                    .map_err(|error| PlatformError(error.to_string()));
            }
            #[cfg(not(target_os = "android"))]
            render_software(state, frame.scene, size.width, size.height, scale)?;
            #[cfg(target_os = "android")]
            render_android_surface(state, &frame.scene, buffer.take(), scale)?;
            Ok(ui_render::SurfaceFrame::Presented)
        })() {
            Ok(presentation) => presentation,
            Err(error) => {
                if let Some(pending) = state.pending_renderer_switch.take() {
                    state.renderer = pending.previous;
                    state.deadline = None;
                    state.request_redraw();
                    #[cfg(all(
                        feature = "accessibility",
                        any(target_os = "windows", target_os = "linux", target_os = "macos")
                    ))]
                    {
                        state.accessibility_dirty = true;
                        state.accessibility_animation_deferred = true;
                        state.accessibility_priority = true;
                    }
                    self.app.event(
                        id,
                        AppEvent::RendererChanged(Err(error.0.clone())),
                        &mut self.context,
                    );
                    return Ok(());
                }
                return Err(error);
            }
        };
        #[cfg(all(not(target_os = "android"), not(gpu_surface)))]
        render_software(state, frame.scene, size.width, size.height, scale)?;
        #[cfg(all(target_os = "android", not(gpu_surface)))]
        render_android_surface(state, &frame.scene, buffer.take(), scale)?;

        #[cfg(gpu_surface)]
        let frame_presented = matches!(presentation, ui_render::SurfaceFrame::Presented);
        #[cfg(gpu_surface)]
        let frame_skipped = matches!(presentation, ui_render::SurfaceFrame::Skipped(_));
        #[cfg(not(gpu_surface))]
        let frame_presented = true;
        #[cfg(not(gpu_surface))]
        let frame_skipped = false;
        let committed_switch = if frame_presented {
            let committed = state.pending_renderer_switch.take().map(|pending| {
                let PendingRendererSwitch {
                    previous,
                    selection,
                } = pending;
                drop(previous);
                #[cfg(gpu_surface)]
                self.context.gpu_diagnostics.remove(&id);
                self.context
                    .renderer_selections
                    .insert(id, selection.clone());
                selection
            });
            #[cfg(gpu_surface)]
            if let Renderer::GpuSurface(renderer) = &state.renderer {
                let diagnostics = renderer.diagnostics();
                let stale = self
                    .context
                    .gpu_diagnostics
                    .get(&id)
                    .is_none_or(|previous| previous.generation != diagnostics.generation);
                if stale {
                    self.context.gpu_diagnostics.insert(id, diagnostics.clone());
                }
            }
            committed
        } else {
            None
        };
        if let Some(selection) = committed_switch {
            eprintln!(
                "rustui renderer switched requested={} policy={} selected={} fallback_reason={}",
                selection.requested.name(),
                selection.policy.name(),
                selection.selected.name(),
                selection.fallback_reason.as_deref().unwrap_or("none"),
            );
            #[cfg(all(
                feature = "accessibility",
                any(target_os = "windows", target_os = "linux", target_os = "macos")
            ))]
            {
                state.accessibility_dirty = true;
                state.accessibility_animation_deferred = true;
                state.accessibility_priority = true;
            }
            self.app.event(
                id,
                AppEvent::RendererChanged(Ok(selection)),
                &mut self.context,
            );
        }

        #[cfg(gpu_surface)]
        let retry = match presentation {
            ui_render::SurfaceFrame::Presented => None,
            ui_render::SurfaceFrame::Skipped(ui_render::SurfaceSkipReason::Timeout) => Some(true),
            ui_render::SurfaceFrame::Skipped(
                ui_render::SurfaceSkipReason::Occluded | ui_render::SurfaceSkipReason::ZeroSize,
            ) => Some(false),
        };
        #[cfg(not(gpu_surface))]
        let retry: Option<bool> = None;

        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        {
            state.last_frame_request = frame.next_frame;
        }
        if retry == Some(false) {
            state.deadline = None;
        } else if retry == Some(true) {
            let delay = match frame.next_frame {
                FrameRequest::After(duration) => duration.min(std::time::Duration::from_millis(16)),
                _ => std::time::Duration::from_millis(16),
            };
            state.deadline = Instant::now().checked_add(delay);
        } else {
            match frame.next_frame {
                FrameRequest::Wait => {
                    state.deadline = None;
                    #[cfg(not(target_os = "android"))]
                    let has_surface = state.surface.is_some();
                    #[cfg(target_os = "android")]
                    let has_surface = true;
                    if has_surface || !state.frame.rgba.is_empty() {
                        state.idle_deadline = Instant::now().checked_add(IDLE_RELEASE_DELAY);
                    }
                }
                FrameRequest::Redraw => {
                    state.deadline = None;
                    state.request_redraw();
                }
                FrameRequest::After(duration) => {
                    let lead = if cfg!(target_os = "windows")
                        && matches!(&state.renderer, Renderer::Cpu(_))
                        && duration == frame_interval
                    {
                        software_frame_wake_lead.min(duration)
                    } else {
                        Duration::ZERO
                    };
                    state.deadline = frame_start.checked_add(duration - lead)
                }
            }
        }
        if self.frame_stats_enabled {
            let now = Instant::now();
            let present_duration = now
                .saturating_duration_since(frame_start)
                .saturating_sub(app_duration);
            let input_latency = state
                .pending_input
                .take()
                .map(|at| now.saturating_duration_since(at));
            state.frame_stats.record(
                now,
                app_duration,
                present_duration,
                frame_presented,
                frame_skipped,
                frame.next_frame,
                frame_interval,
                accessibility_active,
                input_latency,
            );
        }
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if retry.is_none() && !state.first_frame_presented {
            state.first_frame_presented = true;
            self.emit(id, AppEvent::FirstFramePresented);
        }
        Ok(())
    }

    #[cfg(all(
        feature = "accessibility",
        any(target_os = "windows", target_os = "linux", target_os = "macos")
    ))]
    fn update_accessibility(&mut self, id: WindowId, force: bool) {
        let Some(state) = self.windows.get_mut(&id) else {
            return;
        };
        if !state.accessibility_active {
            return;
        }
        if !force && !state.accessibility_priority {
            let waiting = matches!(state.last_frame_request, FrameRequest::Wait);
            let interval = if waiting {
                Duration::from_millis(100)
            } else {
                Duration::from_millis(2000)
            };
            let due = state
                .last_accessibility_update
                .is_none_or(|updated| updated.elapsed() >= interval);
            if !waiting {
                let now = Instant::now();
                let continuing_animation = state.accessibility_animation_deferred
                    && state
                        .accessibility_animation_since
                        .is_some_and(|since| now.saturating_duration_since(since) >= interval);
                state.accessibility_dirty = true;
                state.accessibility_animation_deferred = true;
                // Anchor the interval to this continuous animation. Time spent
                // idle before it started must not cause an immediate sync.
                if state.accessibility_animation_since.is_none() {
                    state.accessibility_animation_since = Some(now);
                }
                if !continuing_animation || !due {
                    return;
                }
            } else if !state.accessibility_animation_deferred && !due {
                state.accessibility_dirty = true;
                return;
            }
        }
        let Some(semantics) = self.app.semantics(id) else {
            return;
        };
        if let Some(state) = self.windows.get_mut(&id) {
            let scale = state.window.scale_factor();
            state
                .adapter
                .update_if_active(|| crate::semantics::tree(&semantics, scale));
            state.last_accessibility_update = Some(Instant::now());
            state.accessibility_dirty = false;
            state.accessibility_priority = false;
            if matches!(state.last_frame_request, FrameRequest::Wait) {
                state.accessibility_animation_deferred = false;
                state.accessibility_animation_since = None;
            } else {
                state.accessibility_animation_since = Some(Instant::now());
            }
        }
    }

    #[cfg(target_os = "android")]
    fn update_android_accessibility(&mut self, id: WindowId) {
        if !self
            .android_accessibility
            .as_ref()
            .is_some_and(|bridge| bridge.active())
        {
            return;
        }
        let semantics = self.app.semantics(id);
        let Some(state) = self.windows.get(&id) else {
            return;
        };
        let scale = state.window.scale_factor();
        if let Some(bridge) = &mut self.android_accessibility {
            if let Err(error) = bridge.sync(semantics, scale) {
                self.emit(
                    id,
                    AppEvent::PlatformError(format!("Android accessibility: {error}")),
                );
                self.android_accessibility.take();
            }
        }
    }
}

impl<A: App> ApplicationHandler<Wake> for Host<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Err(error) = configure_android_window(&self.android_app) {
            self.fail(event_loop, PRIMARY_WINDOW, error);
            return;
        }
        if let Some(options) = self.options.take() {
            if let Err(error) = self.create_window(event_loop, PRIMARY_WINDOW, options) {
                self.fail(event_loop, PRIMARY_WINDOW, error);
                return;
            }
        }
        #[cfg(target_os = "android")]
        if let Some(error) = self.android_ime_error.take() {
            self.emit(
                PRIMARY_WINDOW,
                AppEvent::PlatformError(format!("Android IME unavailable: {error}")),
            );
        }
        #[cfg(target_os = "android")]
        if let Some(error) = self.android_accessibility_error.take() {
            self.emit(
                PRIMARY_WINDOW,
                AppEvent::PlatformError(format!("Android accessibility unavailable: {error}")),
            );
        }
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            self.emit(id, AppEvent::Resumed);
            if let Some(state) = self.windows.get_mut(&id) {
                state.occluded = false;
                state.request_redraw();
            }
        }
        self.commands(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Some(bridge) = &mut self.android_accessibility {
            if let Err(error) = bridge.clear() {
                self.emit(
                    PRIMARY_WINDOW,
                    AppEvent::PlatformError(format!("Android accessibility: {error}")),
                );
                self.android_accessibility.take();
            }
        }
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            if let Some(state) = self.windows.get_mut(&id) {
                #[cfg(all(target_os = "android", gpu_surface))]
                if let Renderer::GpuSurface(renderer) = &mut state.renderer {
                    renderer.suspend_window();
                }
                state.occluded = true;
                state.release_background_resources();
                self.app.release_idle_resources(id);
            }
            self.emit(id, AppEvent::Suspended);
        }
        self.commands(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            #[cfg(feature = "external-redraw")]
            Wake::Redraw(id) => {
                if let Some(state) = self.windows.get_mut(&id) {
                    state.request_redraw();
                }
            }
            Wake::WebView => {
                for (id, event) in self.webviews.pending() {
                    self.emit(id, AppEvent::WebView(event));
                }
            }
            #[cfg(target_family = "wasm")]
            Wake::ClipboardWrite(window, request, result) => {
                self.emit(window, AppEvent::ClipboardWriteFinished { request, result });
            }
            #[cfg(target_os = "android")]
            Wake::AndroidIme(message) => {
                let accepted = self
                    .android_ime
                    .as_mut()
                    .is_some_and(|bridge| bridge.accept(&message));
                if accepted {
                    use crate::android_ime::AndroidImeOutput;
                    match message.output {
                        AndroidImeOutput::Ready(true) => {
                            if let Some(state) = self.windows.get(&PRIMARY_WINDOW) {
                                state.window.request_redraw();
                            }
                        }
                        AndroidImeOutput::Ready(false) => {
                            self.android_ime.take();
                            if let Some(state) = self.windows.get(&PRIMARY_WINDOW) {
                                state
                                    .window
                                    .set_ime_allowed(state.ime_allowed.unwrap_or(false));
                            }
                            self.emit(
                                PRIMARY_WINDOW,
                                AppEvent::PlatformError(
                                    "Android IME input view is unavailable".into(),
                                ),
                            );
                            self.emit(PRIMARY_WINDOW, AppEvent::Ime(ImeEvent::Disabled));
                        }
                        AndroidImeOutput::Ime(event) => {
                            self.emit(PRIMARY_WINDOW, AppEvent::Ime(event))
                        }
                        AndroidImeOutput::Insets {
                            visible,
                            visible_bottom_px,
                        } => {
                            if let Some(state) = self.windows.get(&PRIMARY_WINDOW) {
                                let scale = state.window.scale_factor();
                                let height = self
                                    .android_app
                                    .native_window()
                                    .map(|surface| surface.height().max(0) as f64)
                                    .unwrap_or_else(|| f64::from(state.window.inner_size().height));
                                let visible_bottom =
                                    f64::from(visible_bottom_px.max(0)).min(height) / scale;
                                self.emit(
                                    PRIMARY_WINDOW,
                                    AppEvent::AndroidImeInsets {
                                        visible,
                                        visible_bottom,
                                    },
                                );
                            }
                        }
                        AndroidImeOutput::SystemInsets {
                            left_px,
                            top_px,
                            right_px,
                            bottom_px,
                        } => {
                            self.android_system_insets_px =
                                Some([left_px, top_px, right_px, bottom_px]);
                            self.emit_android_system_insets();
                        }
                        AndroidImeOutput::Key { code, action, meta } => {
                            if let Some(event) = android_ime_key(code, action, meta) {
                                self.emit(PRIMARY_WINDOW, event);
                            }
                        }
                        AndroidImeOutput::Error(error) => {
                            self.emit(PRIMARY_WINDOW, AppEvent::PlatformError(error));
                            if let Some(bridge) = &mut self.android_ime {
                                if let Err(error) = bridge.resync() {
                                    self.emit(
                                        PRIMARY_WINDOW,
                                        AppEvent::PlatformError(format!(
                                            "Android IME resync: {error}"
                                        )),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            #[cfg(target_os = "android")]
            Wake::AndroidAccessibility(message) => {
                use crate::android_accessibility::AndroidAccessibilityMessage;
                match message {
                    AndroidAccessibilityMessage::Ready(true) => {
                        if let Some(bridge) = self.android_accessibility.as_mut()
                            && let Err(error) = bridge.refresh_subscription()
                        {
                            self.emit(
                                PRIMARY_WINDOW,
                                AppEvent::PlatformError(format!(
                                    "Android accessibility subscription: {error}"
                                )),
                            );
                        }
                        // The last frame already has a snapshot and need not
                        // be repainted just because a screen reader attached.
                        if self
                            .windows
                            .get(&PRIMARY_WINDOW)
                            .is_some_and(|state| !state.occluded)
                        {
                            self.update_android_accessibility(PRIMARY_WINDOW);
                        }
                    }
                    AndroidAccessibilityMessage::Ready(false) => {
                        self.android_accessibility.take();
                    }
                    AndroidAccessibilityMessage::Action { node, action } => {
                        if self
                            .android_accessibility
                            .as_ref()
                            .is_some_and(|bridge| bridge.accepts(node, &action))
                        {
                            self.emit(
                                PRIMARY_WINDOW,
                                AppEvent::AccessibilityAction { node, action },
                            );
                        }
                    }
                    AndroidAccessibilityMessage::Error(error) => {
                        self.emit(PRIMARY_WINDOW, AppEvent::PlatformError(error));
                    }
                }
            }
            #[cfg(all(
                feature = "accessibility",
                any(target_os = "windows", target_os = "linux", target_os = "macos")
            ))]
            Wake::Accessibility(event) => {
                if let Some(id) = self.ids.get(&event.window_id).copied() {
                    match event.window_event {
                        accesskit_winit::WindowEvent::InitialTreeRequested => {
                            if let Some(state) = self.windows.get_mut(&id) {
                                state.accessibility_active = true;
                                // A request can precede the first layout. Keep its
                                // priority until an actual tree reaches the adapter,
                                // even if the window starts with an animation.
                                state.accessibility_priority = true;
                            }
                            self.update_accessibility(id, true)
                        }
                        accesskit_winit::WindowEvent::ActionRequested(request) => {
                            if let Some((node, action)) = crate::semantics::action(request) {
                                self.emit(id, AppEvent::AccessibilityAction { node, action });
                                if let Some(state) = self.windows.get_mut(&id) {
                                    state.accessibility_dirty = true;
                                    state.accessibility_animation_deferred = true;
                                    state.accessibility_priority = true;
                                }
                            }
                        }
                        accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                            if let Some(state) = self.windows.get_mut(&id) {
                                state.accessibility_active = false;
                            }
                        }
                    }
                }
            }
        }
        self.commands(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WinitWindowId,
        event: WindowEvent,
    ) {
        let Some(id) = self.ids.get(&window_id).copied() else {
            return;
        };
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if matches!(event, WindowEvent::Destroyed) {
            #[cfg(target_os = "windows")]
            self.pending_closes.retain(|pending| *pending != id);
            self.closing.remove(&window_id);
            self.ids.remove(&window_id);
            self.webviews.close_window(id);
            self.windows.remove(&id);
            self.emit(id, AppEvent::Destroyed);
            self.context.renderer_selections.remove(&id);
            #[cfg(gpu_surface)]
            self.context.gpu_diagnostics.remove(&id);
            self.commands(event_loop);
            if self.windows.is_empty() && self.closing.is_empty() {
                event_loop.exit();
            }
            return;
        }
        // A close may have dropped the native window while other events were queued.
        if !self.windows.contains_key(&id) {
            return;
        }
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        if let Some(state) = self.windows.get_mut(&id) {
            state.adapter.process_event(&state.window, &event);
        }
        if matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(true)
                | WindowEvent::Occluded(false)
        ) {
            self.windows
                .get_mut(&id)
                .expect("live window")
                .animation_interval = None;
        }
        if self.frame_stats_enabled
            && matches!(
                &event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::Touch(_)
                    | WindowEvent::KeyboardInput { .. }
                    | WindowEvent::Ime(_)
            )
            && let Some(state) = self.windows.get_mut(&id)
            && state.pending_input.is_none()
        {
            state.pending_input = Some(Instant::now());
        }
        let state = &self.windows[&id];
        let scale = state.window.scale_factor();
        let modifiers = state.modifiers;
        let mut redraw = false;
        let mut close = false;
        #[cfg(target_os = "android")]
        let mut refresh_system_insets = false;
        let translated = match event {
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw(id) {
                    self.frame_failed(event_loop, id, error);
                }
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                {
                    let accessibility_start = Instant::now();
                    self.update_accessibility(id, false);
                    if self.frame_stats_enabled
                        && let Some(state) = self.windows.get_mut(&id)
                    {
                        state
                            .frame_stats
                            .record_accessibility(accessibility_start.elapsed());
                    }
                }
                #[cfg(target_os = "android")]
                self.update_android_accessibility(id);
                None
            }
            WindowEvent::Resized(size) => {
                #[cfg(all(gpu_surface, not(target_os = "android")))]
                {
                    let result =
                        self.windows
                            .get_mut(&id)
                            .and_then(|state| match &mut state.renderer {
                                Renderer::GpuSurface(renderer) => {
                                    Some(renderer.resize(size.width, size.height))
                                }
                                _ => None,
                            });
                    if let Some(Err(error)) = result {
                        self.frame_failed(event_loop, id, PlatformError(error.to_string()));
                        self.commands(event_loop);
                        return;
                    }
                }
                let state = self
                    .windows
                    .get_mut(&id)
                    .expect("window exists during resize");
                redraw = size.width != 0 && size.height != 0 && !state.is_minimized();
                if !redraw {
                    state.release_background_resources();
                    self.app.release_idle_resources(id);
                }
                Some(AppEvent::Resized {
                    width: size.width,
                    height: size.height,
                })
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                #[cfg(all(target_os = "android", feature = "android-webview"))]
                self.webviews.update_scale(id, scale_factor);
                #[cfg(target_os = "android")]
                {
                    refresh_system_insets = true;
                }
                redraw = true;
                Some(AppEvent::ScaleFactorChanged { scale_factor })
            }
            WindowEvent::ThemeChanged(theme) => Some(AppEvent::SystemThemeChanged {
                dark: theme == winit::window::Theme::Dark,
            }),
            WindowEvent::CursorMoved { position, .. } => Some(AppEvent::CursorMoved {
                x: position.x / scale,
                y: position.y / scale,
            }),
            WindowEvent::CursorLeft { .. } => Some(AppEvent::CursorLeft),
            WindowEvent::MouseInput { state, button, .. } => Some(AppEvent::MouseInput {
                button: mouse_button(button),
                state: button_state(state),
            }),
            WindowEvent::MouseWheel { delta, phase, .. } => {
                #[cfg(all(target_os = "windows", feature = "native"))]
                {
                    self.context.wheel_position = crate::wheel_position::take(&state.window, scale);
                }
                let (delta_x, delta_y, unit) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (f64::from(x), f64::from(y), ScrollUnit::Lines)
                    }
                    MouseScrollDelta::PixelDelta(position) => (
                        position.x / scale,
                        position.y / scale,
                        ScrollUnit::LogicalPixels,
                    ),
                };
                Some(AppEvent::MouseWheel {
                    delta_x,
                    delta_y,
                    unit,
                    phase: touch_phase(phase),
                })
            }
            WindowEvent::Touch(touch) => Some(AppEvent::Touch {
                id: touch.id,
                phase: touch_phase(touch.phase),
                x: touch.location.x / scale,
                y: touch.location.y / scale,
                force: touch.force.map(|force| force.normalized()),
            }),
            WindowEvent::ModifiersChanged(value) => {
                let value = value.state();
                let value = Modifiers {
                    shift: value.shift_key(),
                    control: value.control_key(),
                    alt: value.alt_key(),
                    super_key: value.super_key(),
                };
                if let Some(state) = self.windows.get_mut(&id) {
                    state.modifiers = value;
                }
                Some(AppEvent::ModifiersChanged(value))
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => Some(AppEvent::KeyboardInput {
                key: match event.logical_key {
                    WinitKey::Character(value) => Key::Character(value.to_string()),
                    WinitKey::Named(value) => Key::Named(format!("{value:?}")),
                    WinitKey::Dead(value) => Key::Dead(value),
                    WinitKey::Unidentified(_) => Key::Unidentified,
                },
                physical_key: format!("{:?}", event.physical_key),
                is_synthetic,
                state: button_state(event.state),
                repeat: event.repeat,
                text: event.text.map(|value| value.to_string()),
                modifiers,
            }),
            WindowEvent::Ime(ime) => Some(AppEvent::Ime(match ime {
                Ime::Enabled => ImeEvent::Enabled,
                Ime::Preedit(text, selection) => ImeEvent::Preedit { text, selection },
                Ime::Commit(text) => ImeEvent::Commit(text),
                Ime::Disabled => ImeEvent::Disabled,
            })),
            WindowEvent::Focused(focused) => Some(AppEvent::Focused(focused)),
            WindowEvent::Occluded(occluded) => {
                let state = self
                    .windows
                    .get_mut(&id)
                    .expect("window exists during occlusion");
                state.occluded = occluded;
                if occluded {
                    state.release_background_resources();
                    self.app.release_idle_resources(id);
                }
                redraw = !occluded;
                None
            }
            WindowEvent::CloseRequested => {
                close = self.request_close(id);
                None
            }
            WindowEvent::Destroyed => {
                close = true;
                None
            }
            _ => None,
        };
        if let Some(event) = translated {
            self.emit(id, event);
            self.context.wheel_position = None;
        }
        #[cfg(target_os = "android")]
        if refresh_system_insets {
            self.emit_android_system_insets();
        }
        if redraw {
            if let Some(state) = self.windows.get_mut(&id) {
                state.request_redraw();
            }
        }
        self.commands(event_loop);
        if close {
            self.close_window(event_loop, id);
            self.commands(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "windows")]
        self.finish_pending_closes(event_loop);
        let now = Instant::now();
        let mut redraw_due = false;
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        let mut accessibility_flush = Vec::new();
        for (&id, state) in &mut self.windows {
            if state.deadline.is_some_and(|deadline| deadline <= now) {
                state.deadline = None;
                if !state.occluded {
                    state.request_redraw();
                    redraw_due = true;
                }
            } else if state.idle_deadline.is_some_and(|deadline| deadline <= now) {
                state.release_idle_resources();
                self.app.release_idle_resources(id);
                #[cfg(all(
                    feature = "accessibility",
                    any(target_os = "windows", target_os = "linux", target_os = "macos")
                ))]
                if state.accessibility_dirty {
                    accessibility_flush.push(id);
                }
            }
        }
        #[cfg(all(
            feature = "accessibility",
            any(target_os = "windows", target_os = "linux", target_os = "macos")
        ))]
        for id in accessibility_flush {
            self.update_accessibility(id, true);
        }
        if self.frame_stats_enabled {
            for state in self.windows.values_mut() {
                if state.deadline.is_none()
                    && state.frame_stats.pending()
                    && state.frame_stats.quiet_for(now) >= Duration::from_millis(250)
                {
                    state.frame_stats.report(now, "settled");
                }
            }
        }
        let next = self
            .windows
            .values()
            .flat_map(|state| [state.deadline, state.idle_deadline])
            .flatten()
            .min();
        #[cfg(all(target_os = "windows", feature = "native"))]
        if next.is_none() && self.windows.values().any(|w| w.released_surface) {
            for window in self.windows.values_mut() {
                window.released_surface = false;
            }
            if let Err(error) = release_heap_cache() {
                eprintln!("Windows heap cache release failed: {error}");
            }
        }
        event_loop.set_control_flow(if redraw_due {
            ControlFlow::Poll
        } else {
            next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
    }
}

// Let the low-fragmentation heap decommit unused blocks after all windows
// finish drawing. This does not evict live pages or set a working-set limit.
// https://learn.microsoft.com/windows/win32/api/heapapi/nf-heapapi-heapsetinformation
#[cfg(all(target_os = "windows", feature = "native"))]
fn release_heap_cache() -> std::io::Result<()> {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeap, HeapOptimizeResources, HeapSetInformation},
        SystemServices::{
            HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
        },
    };
    let options = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // Only touch the default process heap used by Rust's system allocator.
    // A null handle would tell Windows to visit every heap in the application.
    let heap = unsafe { GetProcessHeap() };
    if heap.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let result = unsafe {
        HeapSetInformation(
            heap,
            HeapOptimizeResources,
            std::ptr::from_ref(&options).cast(),
            std::mem::size_of_val(&options),
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn button_state(state: ElementState) -> ButtonState {
    match state {
        ElementState::Pressed => ButtonState::Pressed,
        ElementState::Released => ButtonState::Released,
    }
}
fn mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Left,
        winit::event::MouseButton::Right => MouseButton::Right,
        winit::event::MouseButton::Middle => MouseButton::Middle,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(value) => MouseButton::Other(value),
    }
}
fn touch_phase(phase: winit::event::TouchPhase) -> TouchPhase {
    match phase {
        winit::event::TouchPhase::Started => TouchPhase::Started,
        winit::event::TouchPhase::Moved => TouchPhase::Moved,
        winit::event::TouchPhase::Ended => TouchPhase::Ended,
        winit::event::TouchPhase::Cancelled => TouchPhase::Cancelled,
    }
}

#[cfg(target_os = "android")]
fn android_ime_key(code: i32, action: i32, meta: i32) -> Option<AppEvent> {
    let state = match action {
        0 => ButtonState::Pressed,
        1 => ButtonState::Released,
        _ => return None,
    };
    let key = match code {
        4 => Key::Named("BrowserBack".into()),
        19 => Key::Named("ArrowUp".into()),
        20 => Key::Named("ArrowDown".into()),
        21 => Key::Named("ArrowLeft".into()),
        22 => Key::Named("ArrowRight".into()),
        61 => Key::Named("Tab".into()),
        62 => Key::Named("Space".into()),
        66 => Key::Named("Enter".into()),
        67 => Key::Named("Backspace".into()),
        111 => Key::Named("Escape".into()),
        112 => Key::Named("Delete".into()),
        122 => Key::Named("Home".into()),
        123 => Key::Named("End".into()),
        29..=54 => Key::Character(char::from(b'a' + (code - 29) as u8).to_string()),
        _ => Key::Unidentified,
    };
    Some(AppEvent::KeyboardInput {
        key,
        physical_key: format!("AndroidKeyCode({code})"),
        is_synthetic: true,
        state,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            shift: meta & 1 != 0,
            alt: meta & 2 != 0,
            control: meta & 0x1000 != 0,
            super_key: meta & 0x10000 != 0,
        },
    })
}

#[cfg(any(
    all(target_os = "android", feature = "native-skia"),
    all(feature = "gpu", not(gpu_surface))
))]
fn render_pixels(
    state: &mut WindowState,
    scene: &Scene,
    width: u32,
    height: u32,
    scale: f64,
) -> Result<(), PlatformError> {
    state
        .renderer
        .render_into(&mut state.frame, scene, width, height, scale)?;
    let image = &state.frame;
    let expected = width as usize * height as usize * 4;
    if image.width != width || image.height != height || image.rgba.len() != expected {
        return Err(PlatformError(
            "renderer returned a pixel buffer with the wrong size".into(),
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn render_software(
    state: &mut WindowState,
    scene: Scene,
    width: u32,
    height: u32,
    scale: f64,
) -> Result<(), PlatformError> {
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    if state.backdrop.configured_kind().is_some() {
        let pixels = &mut state.frame.rgba;
        let profile = render_stats_enabled();
        let commands = scene.command_count();
        let started = profile.then(Instant::now);
        let rows = match &mut state.renderer {
            Renderer::Cpu(renderer) => renderer
                .render_premultiplied_bgra_retained(pixels, scene, width, height, scale)
                .map_err(|error| PlatformError(error.to_string()))?,
            #[cfg(feature = "native-skia")]
            Renderer::Skia(renderer) => {
                pixels.resize(width as usize * height as usize * 4, 0);
                renderer
                    .render_bgra_surface(pixels, &scene, width, height, scale)
                    .map_err(|error| PlatformError(error.to_string()))?;
                0..height as u16
            }
            #[cfg(feature = "gpu")]
            Renderer::GpuSurface(_) => unreachable!("GPU surfaces present directly"),
        };
        let rastered = profile.then(Instant::now);
        state
            .backdrop
            .present_bgra_rows(
                width,
                height,
                pixels,
                u32::from(rows.start)..u32::from(rows.end),
            )
            .map_err(|error| PlatformError(error.to_string()))?;
        if let (Some(started), Some(rastered)) = (started, rastered) {
            let presented = Instant::now();
            eprintln!(
                "rustui render stats commands={} rows={}..{} raster_us={} present_us={}",
                commands,
                rows.start,
                rows.end,
                rastered.saturating_duration_since(started).as_micros(),
                presented.saturating_duration_since(rastered).as_micros(),
            );
        }
        return Ok(());
    }
    #[cfg(all(feature = "gpu", not(gpu_surface)))]
    if matches!(state.renderer, Renderer::Gpu(_)) {
        render_pixels(state, &scene, width, height, scale)?;
    }
    if state.surface.is_none() {
        let context =
            Context::new(state.window.clone()).map_err(|error| PlatformError(error.to_string()))?;
        let surface = Surface::new(&context, state.window.clone())
            .map_err(|error| PlatformError(error.to_string()))?;
        state.context = Some(context);
        state.surface = Some(surface);
    }
    let width = NonZeroU32::new(width).expect("nonzero frame width");
    let height = NonZeroU32::new(height).expect("nonzero frame height");
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    let window_invalidated = window_update_pending(&state.window);
    let surface = state
        .surface
        .as_mut()
        .ok_or_else(|| PlatformError("software window surface is unavailable".into()))?;
    surface
        .resize(width, height)
        .map_err(|error| PlatformError(error.to_string()))?;
    let mut buffer = surface
        .buffer_mut()
        .map_err(|error| PlatformError(error.to_string()))?;
    let full_height = height.get() as u16;
    let rows = match &mut state.renderer {
        Renderer::Cpu(renderer) => {
            let age = buffer.age();
            renderer
                .render_retained_rgb_surface(
                    &mut buffer,
                    scene,
                    width.get(),
                    height.get(),
                    scale,
                    age,
                )
                .map_err(|error| PlatformError(error.to_string()))?
        }
        #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
        Renderer::Skia(renderer) => {
            renderer
                .render_rgb_surface(&mut buffer, &scene, width.get(), height.get(), scale)
                .map_err(|error| PlatformError(error.to_string()))?;
            0..full_height
        }
        #[cfg(gpu_surface)]
        Renderer::GpuSurface(_) => unreachable!("GPU surfaces present directly"),
        #[cfg(all(feature = "gpu", not(gpu_surface)))]
        Renderer::Gpu(_) => {
            for (output, rgba) in buffer.iter_mut().zip(state.frame.rgba.chunks_exact(4)) {
                let blend = |c| u32::from(c) * u32::from(rgba[3]) / 255;
                *output = (blend(rgba[0]) << 16) | (blend(rgba[1]) << 8) | blend(rgba[2]);
            }
            0..full_height
        }
    };
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    let result = if window_invalidated || rows == (0..full_height) {
        buffer.present()
    } else if rows.is_empty() {
        buffer.present_with_damage(&[])
    } else {
        let damage = softbuffer::Rect {
            x: 0,
            y: u32::from(rows.start),
            width,
            height: NonZeroU32::new(u32::from(rows.end - rows.start))
                .expect("nonempty retained rows"),
        };
        buffer.present_with_damage(&[damage])
    };
    #[cfg(not(all(target_os = "windows", feature = "window-backdrop")))]
    let result = buffer.present();
    if render_stats_enabled() {
        #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
        let invalidated = window_invalidated;
        #[cfg(not(all(target_os = "windows", feature = "window-backdrop")))]
        let invalidated = false;
        eprintln!(
            "rustui render stats surface=softbuffer rows={}..{} invalidated={}",
            rows.start, rows.end, invalidated,
        );
    }
    result.map_err(|error| PlatformError(error.to_string()))
}

fn render_stats_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RUSTUI_RENDER_STATS").is_some())
}

#[cfg(all(target_os = "windows", feature = "window-backdrop"))]
fn window_update_pending(window: &Window) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = window.window_handle() else {
        return true;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return true;
    };
    let hwnd = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let pending =
        unsafe { windows_sys::Win32::Graphics::Gdi::GetUpdateRect(hwnd, std::ptr::null_mut(), 0) };
    pending != 0
}

#[cfg(not(target_os = "android"))]
pub(crate) fn run(app: impl App + 'static, options: RunOptions) -> Result<(), PlatformError> {
    let mut builder = EventLoop::<Wake>::with_user_event();
    #[cfg(all(target_os = "windows", feature = "native"))]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_msg_hook(crate::wheel_position::observe);
    }
    let event_loop = builder
        .build()
        .map_err(|error| PlatformError(error.to_string()))?;
    run_event_loop(app, options, event_loop)
}

#[cfg(target_os = "android")]
pub(crate) fn run_android(
    app: impl App + 'static,
    android_app: crate::AndroidApp,
    options: RunOptions,
) -> Result<(), PlatformError> {
    use winit::platform::android::{EventLoopBuilderExtAndroid, activity::ndk_sys};
    let result = (|| {
        let event_loop = EventLoop::<Wake>::with_user_event()
            .with_android_app(android_app.clone())
            .build()
            .map_err(|error| PlatformError(error.to_string()))?;
        run_event_loop(app, options, event_loop, android_app)
    })();
    if let Err(error) = &result {
        if let Ok(message) = std::ffi::CString::new(error.to_string()) {
            // The tag and message are NUL-terminated and live through the native call.
            unsafe {
                ndk_sys::__android_log_write(
                    ndk_sys::android_LogPriority::ANDROID_LOG_ERROR.0 as i32,
                    c"RustUI".as_ptr(),
                    message.as_ptr(),
                );
            }
        }
    }
    result
}

fn run_event_loop(
    app: impl App + 'static,
    options: RunOptions,
    event_loop: EventLoop<Wake>,
    #[cfg(target_os = "android")] android_app: crate::AndroidApp,
) -> Result<(), PlatformError> {
    let proxy = event_loop.create_proxy();
    #[cfg(all(target_os = "android", feature = "android-webview"))]
    let webviews = crate::webview::Manager::new(proxy.clone(), android_app.clone());
    #[cfg(not(all(target_os = "android", feature = "android-webview")))]
    let webviews = crate::webview::Manager::new(proxy.clone());
    #[cfg(target_os = "android")]
    let (android_ime, android_ime_error) =
        match crate::android_ime::AndroidImeBridge::install(android_app.clone(), proxy.clone()) {
            Ok(bridge) => (Some(bridge), None),
            Err(error) => (None, Some(error)),
        };
    #[cfg(target_os = "android")]
    let (android_accessibility, android_accessibility_error) =
        match crate::android_accessibility::AndroidAccessibilityBridge::install(
            android_app.clone(),
            proxy.clone(),
        ) {
            Ok(bridge) => (Some(bridge), None),
            Err(error) => (None, Some(error)),
        };
    let mut host = Host {
        app,
        context: AppContext {
            #[cfg(feature = "external-redraw")]
            redraw_handle: Some(crate::RedrawHandle(proxy.clone())),
            ..AppContext::default()
        },
        options: Some(options),
        frame_stats_enabled: std::env::var_os("RUSTUI_FRAME_STATS").is_some(),
        software_frame_wake_lead: std::env::var("RUSTUI_FRAME_LEAD_US")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .map_or(SOFTWARE_FRAME_WAKE_LEAD, |micros| {
                Duration::from_micros(micros.min(1000))
            }),
        windows: HashMap::new(),
        #[cfg(feature = "gpu")]
        shared_gpu: None,
        ids: HashMap::new(),
        #[cfg(target_os = "windows")]
        pending_closes: Vec::new(),
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        closing: HashMap::new(),
        error: None,
        webviews,
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        clipboard: None,
        #[cfg(target_os = "android")]
        android_app,
        #[cfg(target_os = "android")]
        android_ime,
        #[cfg(target_os = "android")]
        android_ime_error,
        #[cfg(target_os = "android")]
        android_system_insets_px: None,
        #[cfg(target_os = "android")]
        android_accessibility,
        #[cfg(target_os = "android")]
        android_accessibility_error,
        #[cfg(any(
            target_family = "wasm",
            all(
                feature = "accessibility",
                any(target_os = "windows", target_os = "linux", target_os = "macos")
            )
        ))]
        proxy,
    };
    #[cfg(not(target_family = "wasm"))]
    {
        event_loop
            .run_app(&mut host)
            .map_err(|error| PlatformError(error.to_string()))?;
        match host.error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    #[cfg(target_family = "wasm")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(host);
        Ok(())
    }
}
