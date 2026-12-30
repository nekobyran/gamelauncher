//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_file_picker.dart`. The platform
//! contract matches `app_file_picker_platform.dart` (Apache-2.0 upstream
//! revision 9f282bf034600a51b8f2a01bbfef5c231a0c6e96).
use std::time::Duration;

use super::dialog::{
    AppMaterialDialogMotion, DialogResponse, flutter_barrier_curve, flutter_fade_opacity,
};
use super::dropdown::{AppAnchoredDropdown, AppDropdownItem};
use super::geometry::{TextMeasure, ellipsize};
use ui_render::{Color, Point, Rect, Scene};

mod explorer;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod view;
pub use explorer::{AppExplorerEvent, AppFileExplorer};

#[cfg(not(target_arch = "wasm32"))]
pub use native::IoAppFileBrowserPlatform;
pub use view::{FilePickerEvent, FilePickerReply, FilePickerWork};

/// Retargetable file-picker transition. The host advances it on frame ticks.
#[derive(Clone, Debug)]
pub struct AppFilePickerMotion {
    motion: AppMaterialDialogMotion,
    // The route, ButtonStyleButton and InkRipple use separate clocks.
    trigger_elapsed: Duration,
    ripple_elapsed: Duration,
    refresh_level: f64,
    refresh_ready: bool,
    tap: Option<(Point, ui_core::Size)>,
    icon_start: f64,
    outline_start: f64,
    response: DialogResponse,
    position: Duration,
    at_dismissal: bool,
    desktop: bool,
    visible: bool,
    reduce_motion: bool,
}

impl AppFilePickerMotion {
    pub fn new(reduce_motion: bool) -> Self {
        Self::new_for_presentation(true, reduce_motion)
    }

    pub fn new_for_presentation(desktop: bool, reduce_motion: bool) -> Self {
        Self {
            motion: AppMaterialDialogMotion::default(),
            trigger_elapsed: Duration::from_millis(375),
            ripple_elapsed: Duration::ZERO,
            refresh_level: 1.0,
            refresh_ready: false,
            tap: None,
            icon_start: 0.0,
            outline_start: 0.0,
            response: DialogResponse::new(desktop),
            position: Duration::ZERO,
            at_dismissal: false,
            desktop,
            visible: false,
            reduce_motion,
        }
    }

    /// Sample the preference between routes. An interrupted transition keeps
    /// its original timing, even when another window changes the preference.
    pub fn set_motion(&mut self, motion: AppMaterialDialogMotion) {
        if !self.route_mounted() {
            self.motion = motion;
        }
    }

    /// Capture a pointer activation before the route takes ownership of input.
    /// The ink belongs to the button, so dismissing the dialog cannot erase it.
    pub fn sync_picker(&mut self, picker: &AppFilePickerButton, reduce_motion: bool) {
        let opening = !self.visible && picker.dialog.is_some();
        self.set_visible(picker.dialog.is_some(), reduce_motion);
        if opening {
            self.refresh_level = 0.0;
        }
        if let Some(dialog) = &picker.dialog {
            self.refresh_ready = dialog.current_path.is_some() || !dialog.loading;
        }
        if opening && !reduce_motion {
            self.tap = picker.dialog.as_ref().and_then(|dialog| dialog.trigger_tap);
        }
    }

    pub fn set_visible(&mut self, visible: bool, reduce_motion: bool) {
        if visible && !self.visible {
            self.tap = None;
            self.ripple_elapsed = Duration::ZERO;
        }
        if self.visible != visible {
            if self.motion == AppMaterialDialogMotion::Spatial {
                self.response.redirect(visible, reduce_motion);
            }
            (self.icon_start, self.outline_start) = self.trigger_levels();
            self.trigger_elapsed = Duration::ZERO;
            self.at_dismissal = false;
        }
        self.visible = visible;
        self.set_reduce_motion(reduce_motion);
    }

    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
        if reduce_motion {
            self.trigger_elapsed = Duration::from_millis(375);
            self.tap = None;
            self.at_dismissal = false;
            self.response.redirect(self.visible, true);
            self.position = if self.visible {
                self.motion.duration_for(self.desktop, true)
            } else {
                Duration::ZERO
            };
        }
    }

    pub fn advance(&mut self, elapsed: Duration) {
        // The refresh IconButton starts disabled while roots are being read.
        // Each rebuilt route retargets AnimatedTheme from the displayed color.
        if self.route_mounted() && self.refresh_ready && self.refresh_level < 1.0 {
            let t = (elapsed.as_secs_f64() / 0.2).min(1.0);
            self.refresh_level += (1.0 - self.refresh_level) * t;
            if self.refresh_level >= 1.0 - 0.5 / 255.0 {
                self.refresh_level = 1.0;
            }
        }
        if self.reduce_motion {
            return;
        }
        self.trigger_elapsed = self
            .trigger_elapsed
            .saturating_add(elapsed)
            .min(Duration::from_millis(375));
        if self.tap.is_some() {
            self.ripple_elapsed += elapsed;
            if self.ripple_elapsed >= Duration::from_millis(375) {
                self.tap = None;
            }
        }
        if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.advance(elapsed);
            return;
        }
        if !elapsed.is_zero() {
            let elapsed = if self.visible {
                elapsed
            } else {
                let enter = self.motion.duration_for(self.desktop, true);
                let exit = self.motion.duration_for(self.desktop, false);
                elapsed.mul_f64(enter.as_secs_f64() / exit.as_secs_f64())
            };
            self.at_dismissal = !self.visible && elapsed == self.position;
            self.position = if self.visible {
                self.position
                    .saturating_add(elapsed)
                    .min(self.motion.duration_for(self.desktop, true))
            } else {
                self.position.saturating_sub(elapsed)
            };
        }
    }

    fn progress(&self) -> f64 {
        self.position.as_secs_f64() / self.motion.duration_for(self.desktop, true).as_secs_f64()
    }

    /// Flutter paints the zero-opacity dismissal frame and removes the route
    /// on the next tick. Reduced motion dismisses immediately.
    pub fn route_mounted(&self) -> bool {
        self.visible || self.is_animating() || self.at_dismissal
    }

    pub fn is_animating(&self) -> bool {
        if self.motion == AppMaterialDialogMotion::Spatial {
            return self.response.moving();
        }
        if self.visible {
            self.position < self.motion.duration_for(self.desktop, true)
        } else {
            !self.position.is_zero()
        }
    }

    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn spatial(&self) -> f64 {
        if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.spatial()
        } else if self.motion == AppMaterialDialogMotion::FlutterDesign {
            self.motion
                .design_frame(self.progress(), self.desktop, self.visible)
                .1
        } else {
            self.motion.spatial_at(self.progress())
        }
    }
    pub fn opacity(&self) -> f32 {
        flutter_fade_opacity(if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.opacity()
        } else if self.motion == AppMaterialDialogMotion::FlutterDesign {
            self.motion
                .design_frame(self.progress(), self.desktop, self.visible)
                .0
        } else {
            self.motion.opacity_at(self.progress(), self.desktop)
        })
    }
    /// Flutter's ButtonStyleButton animates the icon theme linearly and the
    /// Material outline with fastOutSlowIn. Both have a 200 ms duration
    /// independent of the route's spatial duration. Paint before the InkWell.
    pub fn paint_trigger(
        &self,
        base: &str,
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        color: impl Fn(ui_core::ColorRole) -> Color,
        icons: impl FnOnce() -> &'static ui_render::Font,
    ) -> bool {
        use ui_core::{ColorRole, MaterialIcon, Widget};
        use ui_render::Affine;
        let Some(suffix) = node.key.strip_prefix(base) else {
            return false;
        };
        let refresh = suffix == "/refresh/glyph";
        if refresh {
            if !self.refresh_ready || self.refresh_level == 1.0 {
                return false;
            }
        } else if !self.trigger_animating() {
            return false;
        }
        let b = node.bounds;
        let rect = Rect::from_origin_size(
            (f64::from(b.x), f64::from(b.y)),
            (f64::from(b.width), f64::from(b.height)),
        );
        let (_, outline_level) = self.trigger_levels();
        let tween = |role, alpha, amount: f64| {
            let start = color(role).to_rgba8();
            let mut end = color(ColorRole::OnSurface).to_rgba8();
            end[3] = alpha;
            Color::from_srgba(std::array::from_fn(|i| {
                let a = f64::from(start[i]);
                ((a + (f64::from(end[i]) - a) * amount) / 255.0) as f32
            }))
        };
        match (suffix, &node.widget) {
            ("/trigger-surface", Widget::Surface { radius, .. }) => {
                scene.push_transform(Affine::translate(rect.origin().to_vec2()));
                scene.fill_rounded_rect_border(
                    Rect::from_origin_size((0.0, 0.0), rect.size()),
                    f64::from(*radius),
                    1.0,
                    tween(ColorRole::Outline, 31, outline_level),
                );
                scene.pop_transform();
            }
            (
                "/trigger-icon" | "/trigger-arrow" | "/refresh/glyph",
                Widget::Icon { icon, size, .. },
            ) => {
                let code = match icon {
                    MaterialIcon::RefreshRounded => '\u{f00e9}',
                    MaterialIcon::FolderOpenRounded => '\u{f77d}',
                    MaterialIcon::ChevronRightRounded => '\u{f63b}',
                    _ => return false,
                };
                let font = icons();
                let glyph = font.glyph_id(code).expect("MaterialIcons picker glyph");
                let origin = rect.center() - (f64::from(*size) / 2.0, f64::from(*size) / 2.0);
                // Icon uses a TextSpan. dart:ui text.dart encodes color.value
                // before rasterizing glyphs, unlike the shape Paint above.
                let [r, g, b, a] = if refresh {
                    tween(ColorRole::OnSurfaceVariant, 97, 1.0 - self.refresh_level).to_rgba8()
                } else {
                    // IconTheme interpolates the interrupted color before the
                    // TextSpan converts its channels to bytes. Do not round
                    // the intermediate color through a floating-point Paint.
                    let enabled = color(ColorRole::Primary).to_rgba8();
                    let mut disabled = color(ColorRole::OnSurface).to_rgba8();
                    disabled[3] = 97;
                    let t = (self.trigger_elapsed.as_secs_f64() / 0.2).min(1.0);
                    std::array::from_fn(|i| {
                        let a = f64::from(enabled[i]) / 255.0;
                        let b = f64::from(disabled[i]) / 255.0;
                        let start = a * (1.0 - self.icon_start) + b * self.icon_start;
                        let end = if self.visible { b } else { a };
                        ((start * (1.0 - t) + end * t) * 255.0).round() as u8
                    })
                };
                scene.glyph(
                    font,
                    glyph,
                    origin + (0.0, f64::from(font.ascent(*size))),
                    *size,
                    Color::rgba(r, g, b, a),
                );
            }
            _ => return false,
        }
        true
    }

    /// A short dialog can settle before the trigger has finished painting.
    pub fn refresh_animating(&self) -> bool {
        self.route_mounted() && self.refresh_ready && self.refresh_level < 1.0
    }

    pub fn trigger_animating(&self) -> bool {
        self.tap.is_some()
            || self.trigger_elapsed < Duration::from_millis(if self.visible { 375 } else { 200 })
    }

    fn trigger_levels(&self) -> (f64, f64) {
        let t = (self.trigger_elapsed.as_secs_f64() / 0.2).min(1.0);
        let target = if self.visible { 1.0 } else { 0.0 };
        let outline_t = crate::motion::flutter_cubic(t, 0.4, 0.0, 0.2, 1.0);
        (
            self.icon_start + (target - self.icon_start) * t,
            self.outline_start + (target - self.outline_start) * outline_t,
        )
    }

    pub fn barrier_opacity(&self) -> f32 {
        flutter_barrier_curve(if self.motion == AppMaterialDialogMotion::Spatial {
            self.response.opacity()
        } else {
            self.progress()
        }) as f32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPlatformError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFileEntry {
    pub path: String,
    pub name: String,
    pub is_directory: bool,
    pub size: Option<u64>,
    /// Seconds since Unix epoch, supplied by the platform.
    pub modified: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFileFilter {
    pub label: String,
    pub extensions: Vec<String>,
}

impl AppFileFilter {
    pub fn accepts(&self, name: &str) -> bool {
        if self.extensions.is_empty() {
            return true;
        }
        let name = name.to_lowercase();
        self.extensions.iter().any(|extension| {
            let ext = extension.to_lowercase();
            let normalized = if ext.starts_with('.') {
                ext
            } else {
                format!(".{ext}")
            };
            name.ends_with(&normalized)
        })
    }
}

pub trait AppFileBrowserPlatform {
    fn initial_directory(&mut self) -> Result<String, AppPlatformError>;
    fn root_directories(&mut self) -> Result<Vec<String>, AppPlatformError>;
    fn list_directory(&mut self, path: &str) -> Result<Vec<AppFileEntry>, AppPlatformError>;
    fn parent_directory(&mut self, path: &str) -> Result<Option<String>, AppPlatformError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileBrowserRequest {
    Roots,
    InitialDirectory,
    List { id: u64, path: String },
    Parent { id: u64, path: String },
    ProbeParent { id: u64, path: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileBrowserResponse {
    Roots(Result<Vec<String>, AppPlatformError>),
    InitialDirectory(Result<String, AppPlatformError>),
    List {
        id: u64,
        result: Result<Vec<AppFileEntry>, AppPlatformError>,
    },
    Parent {
        id: u64,
        result: Result<Option<String>, AppPlatformError>,
    },
    ParentInfo {
        id: u64,
        result: Result<Option<String>, AppPlatformError>,
    },
}

impl FileBrowserRequest {
    pub fn execute(self, platform: &mut impl AppFileBrowserPlatform) -> FileBrowserResponse {
        match self {
            Self::Roots => FileBrowserResponse::Roots(platform.root_directories()),
            Self::InitialDirectory => {
                FileBrowserResponse::InitialDirectory(platform.initial_directory())
            }
            Self::List { id, path } => FileBrowserResponse::List {
                id,
                result: platform.list_directory(&path),
            },
            Self::Parent { id, path } => FileBrowserResponse::Parent {
                id,
                result: platform.parent_directory(&path),
            },
            Self::ProbeParent { id, path } => FileBrowserResponse::ParentInfo {
                id,
                result: platform.parent_directory(&path),
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FilePickerColors {
    pub surface: Color,
    pub surface_low: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub selected: Color,
    pub disabled: Color,
}

// Dialog buttons and filter triggers shrink to their labels. Share a text
// measurer across frames rather than re-opening the Windows font collection.
fn label_width(label: &str, size: f32) -> f64 {
    thread_local! {
        static FONT: std::cell::RefCell<ui_render::CpuRenderer> =
            std::cell::RefCell::new(ui_render::CpuRenderer::new().with_windows_ui_fonts());
    }
    FONT.with_borrow_mut(|font| f64::from(font.measure_text(label, size).width))
}

const DESKTOP: bool = !cfg!(any(target_os = "android", target_os = "ios"));
const ENTRY_HEIGHT: f64 = if DESKTOP { 46.0 } else { 72.0 };
const ROOT_HEIGHT: f64 = if DESKTOP { 32.0 } else { 48.0 };
const ROOT_HEADER: f64 = if DESKTOP { 40.0 } else { 42.0 };

#[derive(Clone, Copy, Debug)]
pub struct FilePickerLayout {
    pub header: Rect,
    pub toolbar: Rect,
    pub roots: Option<Rect>,
    pub entries: Rect,
    pub footer: Rect,
    pub compact: bool,
    pub root_menu: Option<Rect>,
    pub filter_menu: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePickerHit {
    Up,
    Refresh,
    Root(usize),
    Entry(usize),
    OpenRootMenu,
    OpenFilterMenu,
    Cancel,
    Confirm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilePickerIntent {
    Request(FileBrowserRequest),
    OpenRootMenu,
    OpenFilterMenu,
    Cancel,
    Confirm(AppFileEntry),
}

#[derive(Clone, Debug)]
pub struct AppFilePickerButton {
    pub value: Option<AppFileEntry>,
    pub initial_directory: Option<String>,
    pub filters: Vec<AppFileFilter>,
    pub enabled: bool,
    pub browse_label: String,
    pub empty_label: String,
    pub dialog: Option<AppFilePickerDialog>,
}

impl Default for AppFilePickerButton {
    fn default() -> Self {
        Self {
            value: None,
            initial_directory: None,
            filters: Vec::new(),
            enabled: true,
            browse_label: "选择文件".into(),
            empty_label: "未选择文件".into(),
            dialog: None,
        }
    }
}

impl AppFilePickerButton {
    pub fn open(&mut self) -> Vec<FileBrowserRequest> {
        if !self.enabled || self.dialog.is_some() {
            return Vec::new();
        }
        let mut dialog = AppFilePickerDialog::new(self.filters.clone(), self.browse_label.clone());
        dialog.pending_initial = self.initial_directory.clone();
        self.dialog = Some(dialog);
        vec![FileBrowserRequest::Roots]
    }

    pub fn cancel(&mut self) {
        self.dialog = None;
    }
    /// The host applies the returned selection to `value` and its model.
    pub fn confirm(&mut self) -> Option<AppFileEntry> {
        let selected = self.dialog.as_ref()?.selected.clone()?;
        self.dialog = None;
        Some(selected)
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: FilePickerColors,
        measure: &mut TextMeasure<'_>,
        mut icon: impl FnMut(&mut Scene, FilePickerIcon, Rect, bool),
    ) {
        scene.stroke_rect(
            bounds,
            20.0,
            if self.enabled {
                colors.outline
            } else {
                colors.disabled
            },
            1.0,
        );
        icon(
            scene,
            FilePickerIcon::Folder,
            Rect::new(
                bounds.x0 + 16.0,
                (bounds.y0 + bounds.y1) / 2.0 - 10.0,
                bounds.x0 + 36.0,
                (bounds.y0 + bounds.y1) / 2.0 + 10.0,
            ),
            self.enabled,
        );
        icon(
            scene,
            FilePickerIcon::Chevron,
            Rect::new(
                bounds.x1 - 36.0,
                (bounds.y0 + bounds.y1) / 2.0 - 12.0,
                bounds.x1 - 12.0,
                (bounds.y0 + bounds.y1) / 2.0 + 12.0,
            ),
            self.enabled,
        );
        let x = bounds.x0 + 48.0;
        let available = (bounds.x1 - x - 40.0).max(0.0);
        let label = ellipsize(&self.browse_label, available, 14.0, measure);
        let name = ellipsize(
            self.value.as_ref().map_or(&self.empty_label, |v| &v.name),
            available,
            12.0,
            measure,
        );
        scene.text(
            Point::new(x, (bounds.y0 + bounds.y1) / 2.0 - 17.0),
            &label,
            14.0,
            if self.enabled {
                colors.on_surface
            } else {
                colors.disabled
            },
        );
        scene.text(
            Point::new(x, (bounds.y0 + bounds.y1) / 2.0 + 2.0),
            &name,
            12.0,
            if self.enabled {
                colors.on_surface_variant
            } else {
                colors.disabled
            },
        );
    }
}

#[derive(Clone, Debug)]
pub struct AppFilePickerDialog {
    pub title: String,
    pub cancel_label: String,
    pub select_label: String,
    pub current_path: Option<String>,
    pub roots: Vec<String>,
    pub entries: Vec<AppFileEntry>,
    pub selected: Option<AppFileEntry>,
    pub filters: Vec<AppFileFilter>,
    pub filter_index: usize,
    pub loading: bool,
    pub error: Option<AppPlatformError>,
    pub scroll_offset: f64,
    request_id: u64,
    pending_initial: Option<String>,
    session_id: u64,
    parent_path: Option<Option<String>>,
    menu: Option<view::PickerMenu>,
    menu_focus: usize,
    trigger_tap: Option<(Point, ui_core::Size)>,
    // The host retains a route clone before dispatch. Both copies refer to
    // the same session and its single terminal pointer activation.
    cancel_tap: std::sync::Arc<std::sync::OnceLock<Point>>,
}

impl AppFilePickerDialog {
    pub fn new(filters: Vec<AppFileFilter>, title: String) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);
        Self {
            title,
            cancel_label: "取消".into(),
            select_label: "选择".into(),
            current_path: None,
            roots: Vec::new(),
            entries: Vec::new(),
            selected: None,
            filters,
            filter_index: 0,
            loading: true,
            error: None,
            scroll_offset: 0.0,
            request_id: 0,
            pending_initial: None,
            session_id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
            parent_path: None,
            menu: None,
            menu_focus: 0,
            trigger_tap: None,
            cancel_tap: Default::default(),
        }
    }

    pub fn open_directory(&mut self, path: String) -> FileBrowserRequest {
        self.request_id += 1;
        self.current_path = Some(path.clone());
        self.selected = None;
        self.loading = true;
        self.error = None;
        self.scroll_offset = 0.0;
        self.parent_path = None;
        self.menu = None;
        FileBrowserRequest::List {
            id: self.request_id,
            path,
        }
    }

    pub fn go_up(&mut self) -> Option<FileBrowserRequest> {
        if let Some(parent) = self.parent_path.clone() {
            return parent.map(|path| self.open_directory(path));
        }
        let path = self.current_path.clone()?;
        self.request_id += 1;
        Some(FileBrowserRequest::Parent {
            id: self.request_id,
            path,
        })
    }

    pub fn refresh(&mut self) -> Option<FileBrowserRequest> {
        if let Some(path) = self.current_path.clone() {
            Some(self.open_directory(path))
        } else if self.loading {
            None
        } else {
            self.loading = true;
            self.error = None;
            Some(FileBrowserRequest::Roots)
        }
    }

    /// Stale directory responses are ignored, matching the source request id.
    pub fn apply(&mut self, response: FileBrowserResponse) -> Option<FileBrowserRequest> {
        match response {
            FileBrowserResponse::Roots(Ok(roots)) if self.current_path.is_none() => {
                self.roots = roots;
                if let Some(path) = self.pending_initial.take() {
                    return Some(self.open_directory(path));
                }
                return Some(FileBrowserRequest::InitialDirectory);
            }
            FileBrowserResponse::Roots(Err(error))
            | FileBrowserResponse::InitialDirectory(Err(error))
                if self.current_path.is_none() =>
            {
                self.error = Some(error);
                self.loading = false;
            }
            FileBrowserResponse::InitialDirectory(Ok(path)) if self.current_path.is_none() => {
                return Some(self.open_directory(path));
            }
            FileBrowserResponse::List { id, result } if id == self.request_id => {
                self.loading = false;
                match result {
                    Ok(entries) => {
                        self.entries = entries;
                        self.error = None;
                        if let Some(path) = self.current_path.clone() {
                            return Some(FileBrowserRequest::ProbeParent { id, path });
                        }
                    }
                    Err(error) => {
                        self.entries.clear();
                        self.error = Some(error);
                    }
                }
            }
            FileBrowserResponse::Parent { id, result } if id == self.request_id => match result {
                Ok(Some(path)) => return Some(self.open_directory(path)),
                Ok(None) => {
                    if self.loading {
                        return self.refresh();
                    }
                }
                Err(error) => {
                    self.error = Some(error);
                    self.loading = false;
                }
            },
            FileBrowserResponse::ParentInfo { id, result } if id == self.request_id => match result
            {
                Ok(parent) => self.parent_path = Some(parent),
                Err(error) => self.error = Some(error),
            },
            _ => {}
        }
        None
    }

    pub fn visible_entries(&self) -> Vec<&AppFileEntry> {
        self.entries
            .iter()
            .filter(|entry| {
                entry.is_directory
                    || self.filters.is_empty()
                    || self
                        .filters
                        .get(self.filter_index)
                        .is_some_and(|filter| filter.accepts(&entry.name))
            })
            .collect()
    }

    pub fn set_filter(&mut self, index: usize) {
        if index >= self.filters.len() {
            return;
        }
        self.filter_index = index;
        if self
            .selected
            .as_ref()
            .is_some_and(|entry| !self.filters[index].accepts(&entry.name))
        {
            self.selected = None;
        }
    }

    pub fn activate(&mut self, visible_index: usize) -> Option<FileBrowserRequest> {
        let entry = (*self.visible_entries().get(visible_index)?).clone();
        if entry.is_directory {
            Some(self.open_directory(entry.path))
        } else {
            self.selected = Some(entry);
            None
        }
    }

    pub fn filter_dropdown(&self) -> AppAnchoredDropdown<usize> {
        let mut dropdown = AppAnchoredDropdown::new(
            self.filters
                .iter()
                .enumerate()
                .map(|(i, f)| AppDropdownItem::new(i, f.label.clone()))
                .collect(),
        );
        dropdown.value = Some(self.filter_index);
        dropdown.label = Some("类型".into());
        dropdown.menu_border_radius = 3.0;
        dropdown
    }

    pub fn root_dropdown(&self) -> AppAnchoredDropdown<String> {
        let mut dropdown = AppAnchoredDropdown::new(
            self.roots
                .iter()
                .map(|root| {
                    let mut item = AppDropdownItem::new(root.clone(), root.clone());
                    item.has_leading = true;
                    item
                })
                .collect(),
        );
        dropdown.value = self.current_path.clone();
        dropdown.label = Some("位置".into());
        dropdown.menu_border_radius = 3.0;
        dropdown.trigger_has_leading = true;
        dropdown
    }

    fn footer_actions(&self, footer: Rect) -> (Rect, Rect) {
        let size = if DESKTOP { 13.0 } else { 14.0 };
        let width = |label: &str, padding: f64| {
            let width = label_width(label, size) + padding;
            if DESKTOP { width } else { width.max(64.0) }
        };
        let right = footer.x1 - 16.0;
        let select = Rect::new(
            right - width(&self.select_label, 24.0),
            footer.y0 + 12.0,
            right,
            footer.y1 - 12.0,
        );
        let end = select.x0 - 8.0;
        let cancel = Rect::new(
            end - width(&self.cancel_label, 20.0),
            select.y0,
            end,
            select.y1,
        );
        (cancel, select)
    }

    pub fn layout(&self, bounds: Rect, viewport: Rect) -> FilePickerLayout {
        let compact = viewport.width() < 720.0 || viewport.height() < 620.0;
        let toolbar_height =
            if viewport.width() < 680.0 && (!self.roots.is_empty() || !self.filters.is_empty()) {
                104.0
            } else {
                56.0
            };
        let header = Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y0 + 64.0);
        let toolbar = Rect::new(
            bounds.x0,
            header.y1 + 1.0,
            bounds.x1,
            header.y1 + 1.0 + toolbar_height,
        );
        let footer_height = if DESKTOP { 56.0 } else { 64.0 };
        let footer = Rect::new(bounds.x0, bounds.y1 - footer_height, bounds.x1, bounds.y1);
        let top = toolbar.y1 + 1.0;
        let roots =
            (!compact).then(|| Rect::new(bounds.x0, top, bounds.x0 + 210.0, footer.y0 - 1.0));
        let entries = Rect::new(
            roots.map_or(bounds.x0, |r| r.x1 + 1.0),
            top,
            bounds.x1,
            footer.y0 - 1.0,
        );
        let compact_toolbar = viewport.width() < 680.0;
        let filter_menu = (!self.filters.is_empty()).then(|| {
            let label = self
                .filters
                .get(self.filter_index)
                .map_or("类型", |f| f.label.as_str());
            let width = (label_width(label, if DESKTOP { 13.0 } else { 14.0 }) + 52.0)
                .min((bounds.width() - if compact_toolbar { 32.0 } else { 108.0 }).max(0.0));
            let y = toolbar.y0 + if compact_toolbar { 54.0 } else { 8.0 };
            Rect::new(bounds.x1 - 12.0 - width, y, bounds.x1 - 12.0, y + 40.0)
        });
        let root_menu = (compact_toolbar && !self.roots.is_empty()).then(|| {
            let right = filter_menu.map_or(bounds.x1 - 12.0, |filter| filter.x0 - 8.0);
            Rect::new(
                (right - 220.0).max(bounds.x0 + 12.0),
                toolbar.y0 + 54.0,
                right,
                toolbar.y0 + 94.0,
            )
        });
        FilePickerLayout {
            header,
            toolbar,
            roots,
            entries,
            footer,
            compact,
            root_menu,
            filter_menu,
        }
    }

    pub fn scroll(&mut self, delta: f64, bounds: Rect, viewport: Rect) {
        let layout = self.layout(bounds, viewport);
        let height = self.visible_entries().len() as f64 * ENTRY_HEIGHT;
        self.scroll_offset =
            (self.scroll_offset + delta).clamp(0.0, (height - layout.entries.height()).max(0.0));
    }

    pub fn entry_at(&self, point: Point, layout: FilePickerLayout) -> Option<usize> {
        if point.x < layout.entries.x0
            || point.x > layout.entries.x1
            || point.y < layout.entries.y0
            || point.y > layout.entries.y1
        {
            return None;
        }
        let index =
            ((point.y - layout.entries.y0 + self.scroll_offset) / ENTRY_HEIGHT).floor() as usize;
        (index < self.visible_entries().len()).then_some(index)
    }

    pub fn hit_test(&self, point: Point, layout: FilePickerLayout) -> Option<FilePickerHit> {
        let contains =
            |r: Rect| point.x >= r.x0 && point.x <= r.x1 && point.y >= r.y0 && point.y <= r.y1;
        let (cancel, select) = self.footer_actions(layout.footer);
        if contains(select) {
            return Some(FilePickerHit::Confirm);
        }
        if contains(cancel)
            || contains(Rect::new(
                layout.header.x1 - 40.0,
                layout.header.y0 + 16.0,
                layout.header.x1 - 8.0,
                layout.header.y1 - 16.0,
            ))
        {
            return Some(FilePickerHit::Cancel);
        }
        if layout.filter_menu.is_some_and(contains) {
            return Some(FilePickerHit::OpenFilterMenu);
        }
        if layout.root_menu.is_some_and(contains) {
            return Some(FilePickerHit::OpenRootMenu);
        }
        let side = if DESKTOP { 32.0 } else { 40.0 };
        let left = layout.toolbar.x0 + 12.0;
        let y = layout.toolbar.y0 + (56.0 - side) / 2.0;
        if contains(Rect::new(left, y, left + side, y + side)) {
            return Some(FilePickerHit::Up);
        }
        if contains(Rect::new(left + side, y, left + 2.0 * side, y + side)) {
            return Some(FilePickerHit::Refresh);
        }
        if let Some(roots) = layout.roots {
            if contains(roots) && point.y >= roots.y0 + ROOT_HEADER {
                let index = ((point.y - roots.y0 - ROOT_HEADER) / ROOT_HEIGHT).floor() as usize;
                if index < self.roots.len() {
                    return Some(FilePickerHit::Root(index));
                }
            }
        }
        self.entry_at(point, layout).map(FilePickerHit::Entry)
    }

    pub fn handle_hit(&mut self, hit: FilePickerHit) -> Option<FilePickerIntent> {
        match hit {
            FilePickerHit::Up => self.go_up().map(FilePickerIntent::Request),
            FilePickerHit::Refresh => self.refresh().map(FilePickerIntent::Request),
            FilePickerHit::Root(index) => self
                .roots
                .get(index)
                .cloned()
                .map(|root| FilePickerIntent::Request(self.open_directory(root))),
            FilePickerHit::Entry(index) => self.activate(index).map(FilePickerIntent::Request),
            FilePickerHit::OpenRootMenu => Some(FilePickerIntent::OpenRootMenu),
            FilePickerHit::OpenFilterMenu => Some(FilePickerIntent::OpenFilterMenu),
            FilePickerHit::Cancel => Some(FilePickerIntent::Cancel),
            FilePickerHit::Confirm => self.selected.clone().map(FilePickerIntent::Confirm),
        }
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        viewport: Rect,
        colors: FilePickerColors,
        measure: &mut TextMeasure<'_>,
        mut icon: impl FnMut(&mut Scene, FilePickerIcon, Rect, Color),
    ) {
        let layout = self.layout(bounds, viewport);
        scene.fill_rect(bounds, 0.0, colors.surface);
        icon(
            scene,
            FilePickerIcon::Folder,
            Rect::new(
                bounds.x0 + 20.0,
                bounds.y0 + 20.0,
                bounds.x0 + 44.0,
                bounds.y0 + 44.0,
            ),
            colors.on_surface,
        );
        icon(
            scene,
            FilePickerIcon::Close,
            Rect::new(
                bounds.x1 - 44.0,
                bounds.y0 + 20.0,
                bounds.x1 - 20.0,
                bounds.y0 + 44.0,
            ),
            colors.on_surface_variant,
        );
        scene.text(
            Point::new(bounds.x0 + 56.0, bounds.y0 + 20.0),
            &self.title,
            20.0,
            colors.on_surface,
        );
        for y in [layout.header.y1, layout.toolbar.y1, layout.footer.y0 - 1.0] {
            scene.fill_rect(
                Rect::new(bounds.x0, y, bounds.x1, y + 1.0),
                0.0,
                colors.outline,
            );
        }
        let path = self.current_path.as_deref().unwrap_or("—");
        let path_right = if viewport.width() >= 680.0 {
            layout.filter_menu.map_or(bounds.x1 - 12.0, |r| r.x0 - 12.0)
        } else {
            bounds.x1 - 12.0
        };
        let path_rect = Rect::new(
            bounds.x0 + if DESKTOP { 84.0 } else { 100.0 },
            layout.toolbar.y0 + 8.0,
            path_right,
            layout.toolbar.y0 + 48.0,
        );
        scene.fill_rect(path_rect, 8.0, colors.surface_low);
        let path_text = ellipsize(path, (path_rect.width() - 24.0).max(0.0), 14.0, measure);
        scene.text(
            Point::new(path_rect.x0 + 12.0, path_rect.y0 + 10.0),
            &path_text,
            14.0,
            colors.on_surface,
        );
        icon(
            scene,
            FilePickerIcon::Up,
            Rect::new(
                bounds.x0 + 16.0,
                layout.toolbar.y0 + 16.0,
                bounds.x0 + 40.0,
                layout.toolbar.y0 + 40.0,
            ),
            colors.on_surface,
        );
        icon(
            scene,
            FilePickerIcon::Refresh,
            Rect::new(
                bounds.x0 + 48.0,
                layout.toolbar.y0 + 16.0,
                bounds.x0 + 72.0,
                layout.toolbar.y0 + 40.0,
            ),
            colors.on_surface,
        );
        if let Some(menu) = layout.root_menu {
            scene.stroke_rect(menu, 3.0, colors.outline, 1.0);
            let label = self.current_path.as_deref().unwrap_or("位置");
            let label = ellipsize(label, (menu.width() - 40.0).max(0.0), 14.0, measure);
            scene.text(
                Point::new(menu.x0 + 12.0, menu.y0 + 11.0),
                &label,
                14.0,
                colors.on_surface,
            );
        }
        if let Some(menu) = layout.filter_menu {
            scene.stroke_rect(menu, 3.0, colors.outline, 1.0);
            let label = self
                .filters
                .get(self.filter_index)
                .map_or("类型", |filter| filter.label.as_str());
            let label = ellipsize(label, (menu.width() - 40.0).max(0.0), 14.0, measure);
            scene.text(
                Point::new(menu.x0 + 12.0, menu.y0 + 11.0),
                &label,
                14.0,
                colors.on_surface,
            );
        }
        if let Some(roots) = layout.roots {
            scene.text(
                Point::new(roots.x0 + 16.0, roots.y0 + 16.0),
                "位置",
                14.0,
                colors.on_surface_variant,
            );
            for (i, root) in self.roots.iter().enumerate() {
                let y = roots.y0 + ROOT_HEADER + i as f64 * ROOT_HEIGHT;
                if y + ROOT_HEIGHT > roots.y1 {
                    break;
                }
                let selected = self.current_path.as_deref() == Some(root.as_str());
                let label = ellipsize(root, 170.0, 14.0, measure);
                scene.text(
                    Point::new(roots.x0 + 40.0, y + (ROOT_HEIGHT - 19.0) / 2.0),
                    &label,
                    13.0,
                    if selected {
                        colors.primary
                    } else {
                        colors.on_surface
                    },
                );
            }
            scene.fill_rect(
                Rect::new(roots.x1, roots.y0, roots.x1 + 1.0, roots.y1),
                0.0,
                colors.outline,
            );
        }
        scene.push_clip(layout.entries);
        if self.loading {
            scene.text(
                Point::new(layout.entries.x0 + 24.0, layout.entries.y0 + 24.0),
                "正在加载…",
                14.0,
                colors.on_surface_variant,
            );
        } else if let Some(error) = &self.error {
            scene.text(
                Point::new(layout.entries.x0 + 24.0, layout.entries.y0 + 24.0),
                "当前目录不可访问",
                14.0,
                colors.on_surface,
            );
            scene.text(
                Point::new(layout.entries.x0 + 24.0, layout.entries.y0 + 48.0),
                &error.message,
                12.0,
                colors.on_surface_variant,
            );
        } else {
            let entries = self.visible_entries();
            if entries.is_empty() {
                scene.text(
                    Point::new(layout.entries.x0 + 24.0, layout.entries.y0 + 24.0),
                    "此位置没有可显示的文件",
                    14.0,
                    colors.on_surface_variant,
                );
            }
            for (index, entry) in entries.into_iter().enumerate() {
                let y = layout.entries.y0 + index as f64 * ENTRY_HEIGHT - self.scroll_offset;
                if y + ENTRY_HEIGHT < layout.entries.y0 || y > layout.entries.y1 {
                    continue;
                }
                let selected = self
                    .selected
                    .as_ref()
                    .is_some_and(|item| item.path == entry.path);
                let icon_y = y + (ENTRY_HEIGHT - 24.0) / 2.0;
                let tint = if selected {
                    colors.primary
                } else {
                    colors.on_surface_variant
                };
                icon(
                    scene,
                    if entry.is_directory {
                        FilePickerIcon::Folder
                    } else {
                        file_icon(&entry.name)
                    },
                    Rect::new(
                        layout.entries.x0 + 10.0,
                        icon_y,
                        layout.entries.x0 + 34.0,
                        icon_y + 24.0,
                    ),
                    tint,
                );
                let title = ellipsize(
                    &entry.name,
                    (layout.entries.width() - 96.0).max(0.0),
                    14.0,
                    measure,
                );
                scene.text(
                    Point::new(layout.entries.x0 + 40.0, y + (ENTRY_HEIGHT - 38.0) / 2.0),
                    &title,
                    14.0,
                    if selected {
                        colors.primary
                    } else {
                        colors.on_surface
                    },
                );
                scene.text(
                    Point::new(layout.entries.x0 + 40.0, y + (ENTRY_HEIGHT + 2.0) / 2.0),
                    &file_metadata(entry),
                    13.0,
                    tint,
                );
                if entry.is_directory || selected {
                    icon(
                        scene,
                        if entry.is_directory {
                            FilePickerIcon::Chevron
                        } else {
                            FilePickerIcon::Selected
                        },
                        Rect::new(
                            layout.entries.x1 - 34.0,
                            icon_y,
                            layout.entries.x1 - 10.0,
                            icon_y + 24.0,
                        ),
                        tint,
                    );
                }
            }
        }
        scene.pop_clip();
        let label = self
            .selected
            .as_ref()
            .map_or("未选择文件", |entry| entry.path.as_str());
        let (cancel, select) = self.footer_actions(layout.footer);
        let label = ellipsize(
            label,
            (cancel.x0 - layout.footer.x0 - 32.0).max(0.0),
            12.0,
            measure,
        );
        scene.text(
            Point::new(layout.footer.x0 + 20.0, layout.footer.center().y - 8.0),
            &label,
            12.0,
            colors.on_surface,
        );
        let enabled = self.selected.is_some();
        scene.fill_rounded_rect(
            select,
            select.height() / 2.0,
            if enabled {
                colors.primary
            } else {
                colors.disabled
            },
        );
        for (rect, label, color) in [
            (cancel, &self.cancel_label, colors.primary),
            (
                select,
                &self.select_label,
                if enabled {
                    colors.on_primary
                } else {
                    colors.on_surface_variant
                },
            ),
        ] {
            scene.text(
                Point::new(
                    rect.center().x - label_width(label, 13.0) / 2.0,
                    rect.center().y - 9.0,
                ),
                label,
                13.0,
                color,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePickerIcon {
    Folder,
    Up,
    Refresh,
    Close,
    Chevron,
    Selected,
    Image,
    Video,
    Audio,
    Archive,
    Document,
    File,
}

fn file_icon(name: &str) -> FilePickerIcon {
    let lower = name.to_lowercase();
    let has = |extensions: &[&str]| {
        extensions
            .iter()
            .any(|extension| lower.ends_with(extension))
    };
    if has(&[".png", ".jpg", ".jpeg"]) {
        FilePickerIcon::Image
    } else if has(&[".mp4", ".mkv"]) {
        FilePickerIcon::Video
    } else if has(&[".mp3", ".flac"]) {
        FilePickerIcon::Audio
    } else if has(&[".zip", ".7z"]) {
        FilePickerIcon::Archive
    } else if has(&[".md", ".txt"]) {
        FilePickerIcon::Document
    } else {
        FilePickerIcon::File
    }
}

fn file_metadata(entry: &AppFileEntry) -> String {
    if entry.is_directory {
        return "文件夹".into();
    }
    match entry.size {
        None => "文件".into(),
        Some(size) if size < 1024 => format!("{size} B"),
        Some(size) if size < 1024 * 1024 => format!("{:.1} KB", size as f64 / 1024.0),
        Some(size) => format!("{:.1} MB", size as f64 / (1024.0 * 1024.0)),
    }
}
