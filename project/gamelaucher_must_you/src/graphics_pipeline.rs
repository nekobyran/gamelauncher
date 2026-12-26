//! Real Windows Graphics Capture / D3D11 upscale and frame-interpolation
//! pipeline used by the runtime overlay HUD. The native implementation is the
//! launcher's existing C++ pipeline, linked through the C ABI bridge in
//! `native/runtime_graphics_pipeline_bridge.cpp`.

#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsPipelineState {
    pub supported: bool,
    pub upscale_capable: bool,
    pub frame_interpolation_capable: bool,
    pub running: bool,
    pub active: bool,
    pub upscale_active: bool,
    pub frame_interpolation_active: bool,
    pub input_passthrough: bool,
    pub backend: String,
    pub requested_upscale_mode: String,
    pub requested_frame_interpolation_mode: String,
    pub upscale_algorithm: String,
    pub frame_interpolation_algorithm: String,
    pub reason: String,
    pub process_id: u32,
    pub source_window: u64,
    pub output_window: u64,
    pub source_width: u32,
    pub source_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub display_hz: f64,
    pub capture_fps: f64,
    pub present_fps: f64,
    pub average_present_ms: f64,
    pub start_to_first_capture_ms: f64,
    pub start_to_first_present_ms: f64,
    pub captured_frames: u64,
    pub actual_presented_frames: u64,
    pub synthetic_presented_frames: u64,
    pub duplicate_presents_prevented: u64,
    pub dropped_source_frames: u64,
    pub last_actual_source_generation: u64,
    pub last_synthetic_from_generation: u64,
    pub last_synthetic_to_generation: u64,
    pub resize_count: u64,
    pub background_pause_count: u64,
    pub device_loss_count: u64,
    pub source_pixel_checksum: u64,
    pub output_pixel_checksum: u64,
    pub pixel_change_count: u64,
}

impl Default for GraphicsPipelineState {
    fn default() -> Self {
        Self {
            supported: false,
            upscale_capable: false,
            frame_interpolation_capable: false,
            running: false,
            active: false,
            upscale_active: false,
            frame_interpolation_active: false,
            input_passthrough: true,
            backend: "windows-graphics-capture-d3d11".into(),
            requested_upscale_mode: "off".into(),
            requested_frame_interpolation_mode: "off".into(),
            upscale_algorithm: "off".into(),
            frame_interpolation_algorithm: "off".into(),
            reason: String::new(),
            process_id: 0,
            source_window: 0,
            output_window: 0,
            source_width: 0,
            source_height: 0,
            output_width: 0,
            output_height: 0,
            display_hz: 0.0,
            capture_fps: 0.0,
            present_fps: 0.0,
            average_present_ms: 0.0,
            start_to_first_capture_ms: 0.0,
            start_to_first_present_ms: 0.0,
            captured_frames: 0,
            actual_presented_frames: 0,
            synthetic_presented_frames: 0,
            duplicate_presents_prevented: 0,
            dropped_source_frames: 0,
            last_actual_source_generation: 0,
            last_synthetic_from_generation: 0,
            last_synthetic_to_generation: 0,
            resize_count: 0,
            background_pause_count: 0,
            device_loss_count: 0,
            source_pixel_checksum: 0,
            output_pixel_checksum: 0,
            pixel_change_count: 0,
        }
    }
}

impl GraphicsPipelineState {
    pub fn output_verified(&self) -> bool {
        self.active
            && self.captured_frames > 0
            && self.actual_presented_frames > 0
            && self.source_pixel_checksum != 0
            && self.output_pixel_checksum != 0
            && self.source_pixel_checksum != self.output_pixel_checksum
    }

    pub fn compact_evidence_label(&self) -> String {
        let status = if self.output_verified() {
            "GFX 已验真"
        } else {
            "GFX 采样中"
        };
        format!(
            "{status} · 实 {} / 合成 {} · {:.1} FPS",
            self.actual_presented_frames, self.synthetic_presented_frames, self.present_fps
        )
    }

    pub fn source_checksum_hex(&self) -> String {
        checksum_hex(self.source_pixel_checksum)
    }

    pub fn output_checksum_hex(&self) -> String {
        checksum_hex(self.output_pixel_checksum)
    }

    pub fn evidence_title(&self) -> &'static str {
        if self.output_verified() {
            "真实图形处理已验真"
        } else {
            "真实图形处理正在采样"
        }
    }
}

pub fn checksum_hex(value: u64) -> String {
    if value == 0 {
        "未采样".into()
    } else {
        format!("{:08x}", (value & 0xFFFF_FFFF) as u32)
    }
}

pub fn is_enabled(upscale_mode: &str, frame_interpolation_mode: &str) -> bool {
    let upscale = upscale_mode.trim().to_ascii_lowercase();
    let interpolation = frame_interpolation_mode.trim().to_ascii_lowercase();
    !matches!(upscale.as_str(), "" | "off") || !matches!(interpolation.as_str(), "" | "off")
}

#[cfg(windows)]
mod native {
    use super::GraphicsPipelineState;
    use std::ffi::{CStr, CString, c_char, c_void};

    #[repr(C)]
    struct MuyGraphicsOptions {
        process_id: u32,
        source_window: *mut c_void,
        upscale_mode: *const c_char,
        frame_interpolation_mode: *const c_char,
        sharpness: f32,
        evidence_sampling: i32,
    }

    #[repr(C)]
    struct MuyGraphicsState {
        supported: i32,
        upscale_capable: i32,
        frame_interpolation_capable: i32,
        running: i32,
        active: i32,
        upscale_active: i32,
        frame_interpolation_active: i32,
        input_passthrough: i32,
        backend: [u8; 96],
        requested_upscale_mode: [u8; 96],
        requested_frame_interpolation_mode: [u8; 96],
        upscale_algorithm: [u8; 96],
        frame_interpolation_algorithm: [u8; 96],
        reason: [u8; 256],
        process_id: u32,
        reserved: u32,
        source_window: u64,
        output_window: u64,
        source_width: u32,
        source_height: u32,
        output_width: u32,
        output_height: u32,
        display_hz: f64,
        capture_fps: f64,
        present_fps: f64,
        average_present_ms: f64,
        start_to_first_capture_ms: f64,
        start_to_first_present_ms: f64,
        captured_frames: u64,
        actual_presented_frames: u64,
        synthetic_presented_frames: u64,
        duplicate_presents_prevented: u64,
        dropped_source_frames: u64,
        last_actual_source_generation: u64,
        last_synthetic_from_generation: u64,
        last_synthetic_to_generation: u64,
        resize_count: u64,
        background_pause_count: u64,
        device_loss_count: u64,
        source_pixel_checksum: u64,
        output_pixel_checksum: u64,
        pixel_change_count: u64,
    }

    unsafe extern "C" {
        fn muy_graphics_query_capability(
            output: *mut MuyGraphicsState,
            error: *mut c_char,
            error_capacity: i32,
        ) -> i32;
        fn muy_graphics_start(
            overlay_window: *mut c_void,
            options: *const MuyGraphicsOptions,
            output: *mut MuyGraphicsState,
            error: *mut c_char,
            error_capacity: i32,
        ) -> i32;
        fn muy_graphics_configure(
            options: *const MuyGraphicsOptions,
            output: *mut MuyGraphicsState,
            error: *mut c_char,
            error_capacity: i32,
        ) -> i32;
        fn muy_graphics_stop();
        fn muy_graphics_get_state(output: *mut MuyGraphicsState);
    }

    const ERROR_CAPACITY: usize = 256;

    fn text(buffer: &[u8]) -> String {
        let length = buffer
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(buffer.len());
        String::from_utf8_lossy(&buffer[..length]).into_owned()
    }

    fn convert(raw: &MuyGraphicsState) -> GraphicsPipelineState {
        GraphicsPipelineState {
            supported: raw.supported != 0,
            upscale_capable: raw.upscale_capable != 0,
            frame_interpolation_capable: raw.frame_interpolation_capable != 0,
            running: raw.running != 0,
            active: raw.active != 0,
            upscale_active: raw.upscale_active != 0,
            frame_interpolation_active: raw.frame_interpolation_active != 0,
            input_passthrough: raw.input_passthrough != 0,
            backend: text(&raw.backend),
            requested_upscale_mode: text(&raw.requested_upscale_mode),
            requested_frame_interpolation_mode: text(&raw.requested_frame_interpolation_mode),
            upscale_algorithm: text(&raw.upscale_algorithm),
            frame_interpolation_algorithm: text(&raw.frame_interpolation_algorithm),
            reason: text(&raw.reason),
            process_id: raw.process_id,
            source_window: raw.source_window,
            output_window: raw.output_window,
            source_width: raw.source_width,
            source_height: raw.source_height,
            output_width: raw.output_width,
            output_height: raw.output_height,
            display_hz: raw.display_hz,
            capture_fps: raw.capture_fps,
            present_fps: raw.present_fps,
            average_present_ms: raw.average_present_ms,
            start_to_first_capture_ms: raw.start_to_first_capture_ms,
            start_to_first_present_ms: raw.start_to_first_present_ms,
            captured_frames: raw.captured_frames,
            actual_presented_frames: raw.actual_presented_frames,
            synthetic_presented_frames: raw.synthetic_presented_frames,
            duplicate_presents_prevented: raw.duplicate_presents_prevented,
            dropped_source_frames: raw.dropped_source_frames,
            last_actual_source_generation: raw.last_actual_source_generation,
            last_synthetic_from_generation: raw.last_synthetic_from_generation,
            last_synthetic_to_generation: raw.last_synthetic_to_generation,
            resize_count: raw.resize_count,
            background_pause_count: raw.background_pause_count,
            device_loss_count: raw.device_loss_count,
            source_pixel_checksum: raw.source_pixel_checksum,
            output_pixel_checksum: raw.output_pixel_checksum,
            pixel_change_count: raw.pixel_change_count,
        }
    }

    fn error_text(buffer: &[c_char]) -> String {
        let bytes: Vec<u8> = buffer
            .iter()
            .take_while(|byte| **byte != 0)
            .map(|byte| *byte as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn build_options(
        process_id: u32,
        upscale_mode: &CString,
        frame_interpolation_mode: &CString,
        sharpness: f32,
        evidence_sampling: bool,
    ) -> MuyGraphicsOptions {
        MuyGraphicsOptions {
            process_id,
            source_window: std::ptr::null_mut(),
            upscale_mode: upscale_mode.as_ptr(),
            frame_interpolation_mode: frame_interpolation_mode.as_ptr(),
            sharpness,
            evidence_sampling: i32::from(evidence_sampling),
        }
    }

    pub fn query_capability() -> Result<GraphicsPipelineState, String> {
        let mut raw: MuyGraphicsState = unsafe { std::mem::zeroed() };
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let ok = unsafe {
            muy_graphics_query_capability(&mut raw, error.as_mut_ptr(), ERROR_CAPACITY as i32)
        };
        if ok == 0 {
            return Err(error_text(&error));
        }
        Ok(convert(&raw))
    }

    pub fn start(
        overlay_window: isize,
        process_id: u32,
        upscale_mode: &str,
        frame_interpolation_mode: &str,
        sharpness: f32,
        evidence_sampling: bool,
    ) -> Result<GraphicsPipelineState, String> {
        let upscale = CString::new(upscale_mode).map_err(|_| "放大模式包含无效字符".to_owned())?;
        let interpolation = CString::new(frame_interpolation_mode)
            .map_err(|_| "插帧模式包含无效字符".to_owned())?;
        let options = build_options(
            process_id,
            &upscale,
            &interpolation,
            sharpness,
            evidence_sampling,
        );
        let mut raw: MuyGraphicsState = unsafe { std::mem::zeroed() };
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let ok = unsafe {
            muy_graphics_start(
                overlay_window as *mut c_void,
                &options,
                &mut raw,
                error.as_mut_ptr(),
                ERROR_CAPACITY as i32,
            )
        };
        if ok == 0 {
            return Err(error_text(&error));
        }
        Ok(convert(&raw))
    }

    pub fn configure(
        process_id: u32,
        upscale_mode: &str,
        frame_interpolation_mode: &str,
        sharpness: f32,
        evidence_sampling: bool,
    ) -> Result<GraphicsPipelineState, String> {
        let upscale = CString::new(upscale_mode).map_err(|_| "放大模式包含无效字符".to_owned())?;
        let interpolation = CString::new(frame_interpolation_mode)
            .map_err(|_| "插帧模式包含无效字符".to_owned())?;
        let options = build_options(
            process_id,
            &upscale,
            &interpolation,
            sharpness,
            evidence_sampling,
        );
        let mut raw: MuyGraphicsState = unsafe { std::mem::zeroed() };
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let ok = unsafe {
            muy_graphics_configure(
                &options,
                &mut raw,
                error.as_mut_ptr(),
                ERROR_CAPACITY as i32,
            )
        };
        if ok == 0 {
            return Err(error_text(&error));
        }
        Ok(convert(&raw))
    }

    pub fn stop() {
        unsafe {
            muy_graphics_stop();
        }
    }

    pub fn state() -> GraphicsPipelineState {
        let mut raw: MuyGraphicsState = unsafe { std::mem::zeroed() };
        unsafe {
            muy_graphics_get_state(&mut raw);
        }
        convert(&raw)
    }
}

#[cfg(windows)]
pub fn query_capability() -> Result<GraphicsPipelineState, String> {
    native::query_capability()
}

#[cfg(not(windows))]
pub fn query_capability() -> Result<GraphicsPipelineState, String> {
    Err("图形管线仅支持 Windows".into())
}

#[cfg(windows)]
pub fn start(
    overlay_window: isize,
    process_id: u32,
    upscale_mode: &str,
    frame_interpolation_mode: &str,
    sharpness: f32,
    evidence_sampling: bool,
) -> Result<GraphicsPipelineState, String> {
    native::start(
        overlay_window,
        process_id,
        upscale_mode,
        frame_interpolation_mode,
        sharpness,
        evidence_sampling,
    )
}

#[cfg(not(windows))]
pub fn start(
    _overlay_window: isize,
    _process_id: u32,
    _upscale_mode: &str,
    _frame_interpolation_mode: &str,
    _sharpness: f32,
    _evidence_sampling: bool,
) -> Result<GraphicsPipelineState, String> {
    Err("图形管线仅支持 Windows".into())
}

#[cfg(windows)]
pub fn configure(
    process_id: u32,
    upscale_mode: &str,
    frame_interpolation_mode: &str,
    sharpness: f32,
    evidence_sampling: bool,
) -> Result<GraphicsPipelineState, String> {
    native::configure(
        process_id,
        upscale_mode,
        frame_interpolation_mode,
        sharpness,
        evidence_sampling,
    )
}

#[cfg(not(windows))]
pub fn configure(
    _process_id: u32,
    _upscale_mode: &str,
    _frame_interpolation_mode: &str,
    _sharpness: f32,
    _evidence_sampling: bool,
) -> Result<GraphicsPipelineState, String> {
    Err("图形管线仅支持 Windows".into())
}

#[cfg(windows)]
pub fn stop() {
    native::stop();
}

#[cfg(not(windows))]
pub fn stop() {}

#[cfg(windows)]
pub fn state() -> GraphicsPipelineState {
    native::state()
}

#[cfg(not(windows))]
pub fn state() -> GraphicsPipelineState {
    GraphicsPipelineState::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_requires_real_capture_and_changed_output_checksum() {
        let mut state = GraphicsPipelineState {
            active: true,
            captured_frames: 60,
            actual_presented_frames: 60,
            synthetic_presented_frames: 12,
            present_fps: 59.94,
            source_pixel_checksum: 0x1111_2222,
            output_pixel_checksum: 0x3333_4444,
            ..GraphicsPipelineState::default()
        };
        assert!(state.output_verified());
        assert_eq!(state.source_checksum_hex(), "11112222");
        assert_eq!(state.output_checksum_hex(), "33334444");
        assert_eq!(state.evidence_title(), "真实图形处理已验真");
        assert_eq!(
            state.compact_evidence_label(),
            "GFX 已验真 · 实 60 / 合成 12 · 59.9 FPS"
        );
        state.output_pixel_checksum = state.source_pixel_checksum;
        assert!(!state.output_verified());
        assert_eq!(state.evidence_title(), "真实图形处理正在采样");
        state.output_pixel_checksum = 0;
        assert!(!state.output_verified());
        assert_eq!(checksum_hex(0), "未采样");
        state.active = false;
        state.output_pixel_checksum = 0x3333_4444;
        assert!(!state.output_verified());
    }

    #[test]
    fn enhancement_modes_enable_the_pipeline() {
        assert!(!is_enabled("off", "off"));
        assert!(!is_enabled(" OFF ", ""));
        assert!(is_enabled("lanczos2", "off"));
        assert!(is_enabled("off", "motion-adaptive"));
        assert!(is_enabled("bilinear", "frame-blend"));
    }
}
