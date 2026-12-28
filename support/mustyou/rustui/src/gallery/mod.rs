mod appearance;
#[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
pub(crate) use appearance::{arranged_editor, paint_editor_widget};
mod category;
mod dropdown;
#[cfg(test)]
#[path = "../../test/longterm/gallery_loading.rs"]
mod gallery_loading;
mod material_dialog;
#[cfg(feature = "editor")]
mod preview;
#[cfg(feature = "editor")]
pub use preview::PreviewSource;
mod reference;
mod sidebar;
mod toast;
mod view;
pub use view::{SettingsSyntax, settings_page};

use std::{cell::LazyCell, path::Path, time::Duration};

use crate::plugins::{Preferences, PreferencesError};
use crate::toast_overlay::{ToastCopyRequest, ToastOverlay, ToastOverlayAction};
use appearance::{AppearanceController, AppearanceOutcome, ModalInput};
use category::CategoryPreview;
use dropdown::DropdownPreview;
use material_dialog::{BASE as MATERIAL_DIALOG_BASE, DialogPreview};
use reference::References;
use serde::{Deserialize, Serialize};
use sidebar::SidebarPreview;
use thiserror::Error;
use ui_core::{
    Command, Input, KeyInput, PointerDevice, Router, ScrollbarProfile, Signal, Size, Snapshot,
    UiError, UiTree, View, Widget, WindowClass,
};
use ui_flutterdesign::appearance::{AppDialogMotionPreference, PALETTE_PRESETS, ScreenColorError};
use ui_flutterdesign::consistent_size::AppConsistentSize;
use ui_flutterdesign::controls::{
    AppMaterialDialogModal, AppMaterialModalEvent, DialogPresentation,
};
use ui_flutterdesign::controls::{
    AppToastPlacement, AppToastScope, SliderColors, SliderOutput, ToastOptions,
};
use ui_flutterdesign::theme::{
    AppAppearancePalette, AppAppearancePaletteSource, AppTextScaleSetting,
    AppTextScaleSettingMotion,
};
use ui_material3::{AppMaterialColorSchemeStrip, ColorStripLayout, Density, Theme, ThemeConfig};
use ui_render::{CpuRenderer, Scene};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub theme: ThemeConfig,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<AppAppearancePalette>,
    #[serde(default)]
    pub dialog_motion: AppDialogMotionPreference,
}

impl Settings {
    pub(crate) fn switch_mut(&mut self, key: &str) -> Option<&mut bool> {
        match key {
            "settings.dark_mode" => Some(&mut self.theme.dark),
            "settings.reduce_motion" => Some(&mut self.theme.reduce_motion),
            _ => None,
        }
    }

    pub(crate) fn select_density(&mut self, key: &str) -> bool {
        if let Some(density) = key.strip_prefix("density.")
            && let Some((value, _)) = Density::CHOICES
                .iter()
                .find(|(_, label)| label.eq_ignore_ascii_case(density))
        {
            self.theme.density = *value;
            return true;
        }
        false
    }

    pub(crate) fn select_palette(&mut self, palette: AppAppearancePalette) {
        let color = palette.seed_color();
        self.theme.seed = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        self.palette = Some(palette);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeConfig::default(),
            name: "My workspace".to_owned(),
            palette: None,
            dialog_motion: AppDialogMotionPreference::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    #[default]
    Preferences,
    Components,
    Capabilities,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    None,
    OpenHelp,
    StartScreenColor,
}

#[derive(Debug, Error)]
pub enum GalleryError {
    #[error(transparent)]
    Ui(#[from] UiError),
    #[error(transparent)]
    Preferences(#[from] PreferencesError),
    #[error(transparent)]
    Render(#[from] ui_render::RenderError),
    #[error("could not apply {path}: {error}")]
    Patch {
        path: String,
        error: Box<dyn std::error::Error + Send + Sync>,
    },
}

struct TextScaleControl {
    setting: AppTextScaleSetting,
    motion: AppTextScaleSettingMotion,
    view: View,
    committed: f32,
}

impl TextScaleControl {
    fn new(value: f32, theme: &Theme, font: &mut CpuRenderer) -> Self {
        let mut setting = AppTextScaleSetting::new(f64::from(value));
        let motion = AppTextScaleSettingMotion::new(&setting);
        let view = Self::build_view(
            &mut setting,
            view::component_card_width(960.0),
            true,
            theme,
            font,
        );
        Self {
            setting,
            motion,
            view,
            committed: value,
        }
    }

    fn prepare(&mut self, width: f32, desktop: bool, theme: &Theme, font: &mut CpuRenderer) {
        self.view = Self::build_view(&mut self.setting, width, desktop, theme, font);
    }

    fn build_view(
        setting: &mut AppTextScaleSetting,
        width: f32,
        desktop: bool,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let compact = desktop && theme.config.density != Density::Reference;
        setting
            .slider
            .configure_flutter_design(compact, theme.config.text_scale);
        let metrics = if compact {
            AppConsistentSize::new(theme.device_pixel_ratio).expect("window pixel ratio")
        } else {
            AppConsistentSize::default()
        };
        setting.slider.set_size_metrics(metrics);
        let mut measure = |text: &str, style: ui_render::TextStyle| {
            let metrics = font.measure_styled_text(text, style);
            ui_render::Size::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        setting.view(width, theme.config.text_scale, false, desktop, &mut measure)
    }

    fn paint(
        &self,
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> bool {
        if node.key != AppTextScaleSetting::SLIDER_KEY {
            return false;
        }
        let colors = SliderColors {
            active: theme.from_scheme(|scheme| scheme.primary),
            inactive: theme.from_scheme(|scheme| scheme.surface_container_highest),
            outline: theme.from_scheme(|scheme| scheme.outline),
            thumb: theme.from_scheme(|scheme| scheme.on_primary),
            thumb_text: theme.from_scheme(|scheme| scheme.primary),
            tick: theme
                .from_scheme(|scheme| scheme.on_primary)
                .with_alpha(0.62),
            overlay: theme
                .from_scheme(|scheme| scheme.on_primary)
                .with_alpha(0.18),
        };
        let mut measure = |text: &str, style: ui_render::TextStyle| {
            let metrics = font.measure_styled_text(text, style);
            ui_render::Size::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        self.setting.paint_slider_with_motion(
            scene,
            node,
            &colors,
            theme.config.text_scale,
            &mut measure,
            &self.motion,
        )
    }
}

pub struct Gallery {
    tree: UiTree,
    text: CpuRenderer,
    settings: Signal<Settings>,
    settings_syntax: SettingsSyntax,
    theme: Theme,
    route: Router<Route>,
    prefs: Option<Preferences>,
    viewport: Size,
    size_metrics: AppConsistentSize,
    touch: bool,
    pointer_device: PointerDevice,
    system_reduce_motion: bool,
    source: Option<View>,
    frame_id: u64,
    clipboard: String,
    notice: Option<String>,
    reference: LazyCell<Box<References>>,
    category: LazyCell<Box<CategoryPreview>>,
    dropdown: LazyCell<Box<DropdownPreview>>,
    sidebar: SidebarPreview,
    sidebar_return_scroll: f32,
    rendered_revision: Option<u64>,
    color_strip: LazyCell<Box<AppMaterialColorSchemeStrip>>,
    strip_layout: Option<ColorStripLayout>,
    appearance: AppearanceController,
    text_scale: TextScaleControl,
    switches: ui_material3::AppSwitchMotion,
    material_dialog: DialogPreview,
    desktop_platform: Option<bool>,
    toast: ToastOverlay,
    toast_desktop_layout: Option<bool>,
    external_toast_scope: Option<AppToastScope>,
}

pub struct Presented {
    pub scene: Scene,
    pub tree: Snapshot,
    pub next_frame: Option<Duration>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self::new(Settings::default(), None)
    }
}

impl Gallery {
    pub(crate) fn release_idle_resources(&mut self) {
        self.tree.release_idle_resources();
        self.text.release_idle_resources();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn range_command(
        &self,
        key: &str,
        value: f32,
    ) -> Result<Command, ui_core::runtime::RangeInputError> {
        self.tree.range_command(key, value)
    }

    pub fn new(settings: Settings, prefs: Option<Preferences>) -> Self {
        let appearance = AppearanceController::new(effective_palette(&settings), false);
        let mut text = CpuRenderer::new();
        let theme = Theme::new(settings.theme);
        let text_scale = TextScaleControl::new(settings.theme.text_scale, &theme, &mut text);
        Self {
            tree: UiTree::default(),
            text,
            theme,
            text_scale,
            switches: Default::default(),
            settings: Signal::new(settings),
            settings_syntax: SettingsSyntax::default(),
            route: Router::new(Route::Preferences),
            prefs,
            viewport: Size::new(960.0, 640.0),
            size_metrics: AppConsistentSize::default(),
            touch: false,
            pointer_device: PointerDevice::Mouse,
            system_reduce_motion: false,
            source: None,
            frame_id: 0,
            clipboard: String::new(),
            notice: None,
            reference: LazyCell::new(Box::default),
            category: LazyCell::new(Box::default),
            dropdown: LazyCell::new(Box::default),
            sidebar: SidebarPreview::default(),
            sidebar_return_scroll: 0.0,
            rendered_revision: None,
            color_strip: LazyCell::new(Box::default),
            strip_layout: None,
            appearance,
            material_dialog: DialogPreview::default(),
            desktop_platform: None,
            toast: ToastOverlay::new(true),
            toast_desktop_layout: None,
            external_toast_scope: None,
        }
    }

    pub fn persistent(preferences: Preferences) -> Result<Self, PreferencesError> {
        let settings = preferences.load()?.unwrap_or_default();
        Ok(Self::new(settings, Some(preferences)))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn switch_progress(&self, key: &str) -> Option<(f64, f64)> {
        self.switches.dom_progress(key)
    }

    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub(crate) fn current_theme(&self) -> &Theme {
        &self.theme
    }

    pub fn settings(&self) -> Settings {
        self.live_settings()
    }

    pub fn settings_syntax(&self) -> SettingsSyntax {
        self.settings_syntax
    }

    /// Switch the syntax used by the live Preferences page without replacing the tree or settings state.
    pub fn set_settings_syntax(&mut self, syntax: SettingsSyntax) {
        if self.settings_syntax != syntax {
            self.settings_syntax = syntax;
            self.rendered_revision = None;
        }
    }

    pub fn with_settings_syntax(mut self, syntax: SettingsSyntax) -> Self {
        self.set_settings_syntax(syntax);
        self
    }

    /// Build the real Preferences page for the current live state and viewport.
    pub fn settings_page(&self, syntax: SettingsSyntax) -> View {
        let settings = self.settings.read();
        let compact = WindowClass::from_width(self.viewport.width) == WindowClass::Compact;
        let density = settings.theme.density.effective(self.touch);
        let appearance = self.appearance.selection_view(
            (self.viewport.width
                - if self.viewport.width < 600.0 {
                    72.0
                } else {
                    314.0
                })
            .max(0.0),
        );
        view::settings_page(
            &settings,
            compact,
            density,
            appearance,
            self.text_scale.view.clone(),
            syntax,
        )
    }

    /// Settings suitable for persistence while a text-scale drag is in progress.
    pub fn committed_settings(&self) -> Settings {
        let mut settings = self.live_settings();
        settings.theme.text_scale = self.text_scale.committed;
        settings
    }

    fn live_settings(&self) -> Settings {
        self.settings.read().clone()
    }

    pub fn set_screen_picker_available(&mut self, available: bool) {
        self.appearance.set_screen_picker_available(available);
        self.rendered_revision = None;
    }

    pub fn is_picking_screen_color(&self) -> bool {
        self.appearance.is_picking()
    }

    pub fn is_dragging_appearance_color(&self) -> bool {
        self.appearance.dragging_sv()
    }

    pub fn prevents_vertical_touch_scroll(&self) -> bool {
        self.tree.is_dragging_scrollbar()
            || self.is_dragging_appearance_color()
            || (self.category_is_active() && self.category.is_dragging())
            || (self.source.is_none()
                && self.route() == Route::Preferences
                && self.text_scale.setting.slider.is_dragging())
            || (self.category_is_active() && self.dropdown.active())
            || self.sidebar.is_dragging()
            || (self.external_toast_scope.is_none()
                && (self.toast.is_modal() || self.toast.captures_pointer()))
    }

    pub fn set_pointer_device(&mut self, device: PointerDevice) {
        self.pointer_device = device;
        self.tree.set_pointer_device(device);
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn use_toast_scope(&mut self, scope: AppToastScope) {
        self.external_toast_scope = Some(scope);
    }

    pub fn is_toast_detail_open(&self) -> bool {
        self.external_toast_scope.is_none() && self.toast.is_modal()
    }

    /// Select the platform's FlutterDesign text layout independently of input devices.
    pub fn set_toast_desktop_layout(&mut self, desktop: bool) {
        self.toast_desktop_layout = Some(desktop);
        self.toast.set_desktop_layout(desktop);
    }

    /// Classify the window host independently of whichever input device was used last.
    pub fn set_desktop_platform(&mut self, desktop: bool) {
        self.desktop_platform = Some(desktop);
        self.set_toast_desktop_layout(desktop);
        self.rendered_revision = None;
    }

    pub fn take_toast_copy_request(&mut self) -> Option<ToastCopyRequest> {
        if self.external_toast_scope.is_some() {
            return None;
        }
        self.toast.take_copy_request()
    }

    pub fn complete_toast_copy_request(
        &mut self,
        notify_on_success: bool,
        succeeded: bool,
        still_pending: bool,
    ) {
        if !still_pending {
            self.toast.finish_copy_request();
        }
        let message = match (succeeded, notify_on_success) {
            (true, true) if self.toast.is_modal() => Some("已复制通知文本"),
            (false, _) => Some("无法复制通知文本"),
            _ => None,
        };
        if let Some(message) = message {
            self.toast.scope().controller().borrow_mut().show(message);
        }
    }

    /// Notify the main tree about a desktop window key or explicit key simulation.
    pub fn note_keyboard_activity(&mut self) -> bool {
        let changed = self.tree.note_keyboard_activity();
        if changed {
            self.rendered_revision = None;
        }
        changed
    }

    pub fn screen_color_result(
        &mut self,
        result: Result<Option<u32>, ScreenColorError>,
    ) -> Result<Effect, GalleryError> {
        let outcome = self.appearance.screen_color_result(result);
        self.apply_appearance(outcome)
    }

    pub fn route(&self) -> Route {
        *self.route.current()
    }

    pub fn set_route(&mut self, route: Route) {
        if !self.appearance.is_modal()
            && !self.is_toast_detail_open()
            && !self
                .material_dialog
                .modal
                .as_ref()
                .is_some_and(AppMaterialDialogModal::blocks_host_input)
            && self.route() != route
        {
            self.toast.clear_focus();
            if self.route() == Route::Components {
                self.category.cancel_gesture();
                self.dropdown.dismiss(true);
                self.sidebar.dismiss();
            }
            self.route.push(route);
            self.rendered_revision = None;
        }
    }

    pub fn set_viewport(&mut self, size: Size, touch: bool) {
        if self.viewport != size || self.touch != touch {
            self.viewport = size;
            self.touch = touch;
            self.toast
                .set_desktop_layout(self.toast_desktop_layout.unwrap_or(!touch));
            self.rendered_revision = None;
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn text_renderer(&mut self) -> &mut CpuRenderer {
        &mut self.text
    }

    pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<(), GalleryError> {
        self.text.register_font(bytes)?;
        self.tree.invalidate_text_measurements()?;
        self.rendered_revision = None;
        Ok(())
    }

    #[cfg(all(target_arch = "wasm32", feature = "web-text-assets"))]
    pub(crate) fn install_text_data(&mut self, slot: usize, data: Vec<u8>) -> Result<(), String> {
        let measured = ui_render::web_text::pending();
        ui_render::web_text::install(slot, data)?;
        if measured & (1 << slot) == 0 {
            return Ok(());
        }
        // The existing tree may have measured a paragraph before the request
        // completed. Preserve all control state, but never reuse that layout.
        self.text.release_idle_resources();
        self.tree
            .invalidate_text_measurements()
            .map_err(|e| e.to_string())?;
        self.toast.invalidate_text_layout();
        self.rendered_revision = None;
        Ok(())
    }

    pub fn set_size_metrics(&mut self, metrics: AppConsistentSize) {
        if self.size_metrics != metrics {
            self.size_metrics = metrics;
            self.rendered_revision = None;
        }
    }

    pub fn set_system_reduce_motion(&mut self, enabled: bool) {
        if self.system_reduce_motion != enabled {
            self.system_reduce_motion = enabled;
            self.rendered_revision = None;
        }
    }

    pub fn set_notice(&mut self, text: String) {
        self.notice = Some(text);
        self.rendered_revision = None;
    }

    pub fn set_ir(&mut self, view: View) -> Result<(), UiError> {
        self.tree.reconcile(view.clone())?;
        self.sidebar.dismiss();
        self.source = Some(view);
        self.rendered_revision = None;
        Ok(())
    }

    pub fn load_ir(&mut self, path: &Path) -> Result<(), GalleryError> {
        let make_error = |error: Box<dyn std::error::Error + Send + Sync>| GalleryError::Patch {
            path: path.display().to_string(),
            error,
        };
        let bytes = std::fs::read(path).map_err(|e| make_error(Box::new(e)))?;
        let view = serde_json::from_slice(&bytes).map_err(|e| make_error(Box::new(e)))?;
        self.set_ir(view).map_err(|e| make_error(Box::new(e)))?;
        Ok(())
    }

    pub fn view(&self) -> View {
        if let Some(view) = &self.source {
            return self.material_dialog.mount(view.clone(), self.viewport);
        }
        if let Some(view) = self
            .sidebar
            .view(self.viewport, self.desktop_platform.unwrap_or(!self.touch))
        {
            return self.material_dialog.mount(view, self.viewport);
        }
        let mut generated = view::build(
            &self.settings.read(),
            self.route(),
            self.viewport,
            self.touch,
            self.notice.as_deref(),
            || {
                (
                    self.appearance.selection_view(
                        (self.viewport.width
                            - if self.viewport.width < 600.0 {
                                72.0
                            } else {
                                314.0
                            })
                        .max(0.0),
                    ),
                    self.text_scale.view.clone(),
                )
            },
            self.size_metrics,
            self.settings_syntax,
        );
        if self.route() != Route::Components {
            return self.material_dialog.mount(generated, self.viewport);
        }
        self.reference.update_view(
            &mut generated,
            view::component_card_width(self.viewport.width),
        );
        if let Some(page) = find(&mut generated, "reference.page") {
            page.children.insert(1, self.dropdown.entry());
            page.children.push(self.sidebar.entry());
            page.children.push(self.material_dialog.entry());
            page.children.push(view::category_card(
                self.category.view(!self.touch),
                self.category.selected_label(),
            ));
        }
        if let Some(overlay) = self.dropdown.overlay() {
            generated.layout.width = Some(self.viewport.width);
            generated.layout.height = Some(self.viewport.height);
            generated = View::group("reference.dropdown.layer", [generated, overlay]).with_layout(
                ui_core::Layout {
                    width: Some(self.viewport.width),
                    height: Some(self.viewport.height),
                    ..ui_core::Layout::default()
                },
            );
        }
        self.material_dialog.mount(generated, self.viewport)
    }

    fn synchronize(&mut self) -> Result<(), UiError> {
        let revision = self.settings.revision();
        if self.rendered_revision != Some(revision) {
            let mut config = self.settings.read().theme;
            config.density = config.density.effective(self.touch);
            config.reduce_motion |= self.system_reduce_motion;
            if self.theme.config.text_scale != config.text_scale {
                self.tree.invalidate_text_measurements()?;
            }
            if self.theme.config != config {
                self.theme = Theme::new(config);
            }
            self.tree.set_scrollbar_profile(
                if cfg!(any(
                    target_os = "windows",
                    target_os = "linux",
                    target_os = "macos"
                )) && config.density == Density::Reference
                {
                    ScrollbarProfile::FlutterDesktopReference
                } else {
                    ScrollbarProfile::None
                },
            );
            self.tree.set_scrollbar_reduced_motion(config.reduce_motion);
            if self.source.is_none() && self.route() == Route::Preferences {
                self.text_scale.prepare(
                    view::component_card_width(self.viewport.width),
                    self.desktop_platform.unwrap_or(!self.touch),
                    &self.theme,
                    &mut self.text,
                );
            }
            if self.category_is_active() {
                self.category.mount(
                    view::component_card_width(self.viewport.width),
                    !self.touch,
                    &self.theme,
                    &mut self.text,
                );
            }
            self.material_dialog
                .measure(self.viewport, &self.theme, &mut self.text);
            if self.category_is_active() {
                self.dropdown.prepare(
                    self.viewport,
                    view::component_card_width(self.viewport.width),
                    self.desktop_platform.unwrap_or(!self.touch),
                    &self.theme,
                    &mut self.text,
                );
            }
            self.tree.reconcile(self.view())?;
            self.rendered_revision = Some(revision);
        }
        self.tree
            .layout_styled(self.viewport, |text, size, width, format| {
                ui_material3::measure_styled(&mut self.text, &self.theme, text, size, width, format)
            })?;
        if self.category_is_active() && self.dropdown.observe(&self.tree) {
            self.dropdown.prepare(
                self.viewport,
                view::component_card_width(self.viewport.width),
                self.desktop_platform.unwrap_or(!self.touch),
                &self.theme,
                &mut self.text,
            );
            self.tree.reconcile(self.view())?;
            self.tree
                .layout_styled(self.viewport, |text, size, width, format| {
                    ui_material3::measure_styled(
                        &mut self.text,
                        &self.theme,
                        text,
                        size,
                        width,
                        format,
                    )
                })?;
        }
        Ok(())
    }

    pub fn present(&mut self, elapsed: Duration) -> Result<Presented, UiError> {
        self.present_with_wall_time(elapsed, elapsed, Duration::from_millis(16))
    }

    /// Keep scrollbar deadlines on wall time while other animations use the host's capped delta.
    pub(crate) fn present_with_wall_time(
        &mut self,
        elapsed: Duration,
        wall_time: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError> {
        self.present_frame::<true>(elapsed, wall_time, interval)
    }

    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub(crate) fn present_dom(&mut self, elapsed: Duration) -> Result<Presented, UiError> {
        self.present_frame::<false>(elapsed, elapsed, Duration::from_millis(16))
    }

    fn present_frame<const PAINT: bool>(
        &mut self,
        elapsed: Duration,
        wall_time: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError> {
        self.synchronize()?;
        self.tree
            .advance_with_motion_preference(elapsed, self.theme.config.reduce_motion);
        if self.tree.advance_scrollbars(wall_time) {
            self.synchronize()?;
        }
        let transition = self
            .appearance
            .advance(elapsed, self.theme.config.reduce_motion);
        if let Some(key) = transition.restore_focus {
            self.tree.focus(&key)?;
            self.synchronize()?;
        }
        if let Some(modal) = &mut self.material_dialog.modal {
            if modal.is_animating() {
                modal.reduce_motion = self.theme.config.reduce_motion;
                let events = modal.advance(elapsed.as_secs_f64());
                self.rendered_revision = None;
                self.apply_material_dialog(events)?;
                self.synchronize()?;
            }
        }
        let categories = self.category_is_active();
        if self.sidebar.animating() {
            self.sidebar
                .advance(elapsed, self.theme.config.reduce_motion);
            self.rendered_revision = None;
            self.synchronize()?;
        }
        if categories
            && self
                .category
                .advance(elapsed, self.theme.config.reduce_motion)
        {
            self.rendered_revision = None;
            self.synchronize()?;
        }
        let active = categories;
        if active && self.dropdown.animating() {
            self.dropdown
                .advance(elapsed, self.theme.config.reduce_motion);
            self.rendered_revision = None;
            self.synchronize()?;
        }
        if active
            && self
                .reference
                .advance(elapsed, self.theme.config.reduce_motion)
        {
            self.rendered_revision = None;
            self.synchronize()?;
        }
        let text_scale_active = self.source.is_none() && self.route() == Route::Preferences;
        if text_scale_active {
            self.text_scale
                .motion
                .advance(elapsed, self.theme.config.reduce_motion);
        }
        self.frame_id += 1;
        if categories && let Some(key) = self.category.observe(&self.tree) {
            self.tree.focus(&key)?;
        }
        let background = self.tree.snapshot(self.frame_id);
        let visible_progress = background.nodes.iter().any(|node| {
            node.animation_ms.is_some() && node.bounds.intersection(node.clip).visible()
        });
        let switches =
            self.switches
                .update_nodes(&background.nodes, elapsed, self.theme.config.reduce_motion);
        let animate = !self.theme.config.reduce_motion
            && (active || visible_progress || switches || self.tree.has_animated_button_shape());
        let color_strip = self.route() == Route::Capabilities && self.source.is_none();
        let mut scene = if !PAINT {
            // Native painting also positions two custom input targets. DOM
            // retains their geometry without producing discarded draw commands.
            if active {
                if let Some(node) = background
                    .nodes
                    .iter()
                    .find(|n| n.key == "reference.capsule")
                {
                    self.reference.position_slider(
                        node,
                        !self.touch && self.theme.config.density != Density::Reference,
                    );
                }
            } else if color_strip {
                self.strip_layout = background
                    .nodes
                    .iter()
                    .find(|n| n.key == "capability.color-strip")
                    .map(|n| {
                        self.color_strip.layout(
                            ui_material3::rect(n.bounds),
                            &self.theme,
                            &mut self.text,
                            false,
                        )
                    });
            }
            Scene::default()
        } else if active {
            ui_material3::paint_with(
                &background,
                &self.theme,
                &mut self.text,
                |scene, node, theme, font| {
                    self.reference.paint(scene, node, theme, font, self.touch)
                },
            )
        } else if color_strip {
            let strip = &self.color_strip;
            let layout = &mut self.strip_layout;
            ui_material3::paint_with(
                &background,
                &self.theme,
                &mut self.text,
                |scene, node, theme, font| {
                    if node.key != "capability.color-strip" {
                        return false;
                    }
                    let bounds = ui_material3::rect(node.bounds);
                    let positioned = strip.layout(bounds, theme, font, false);
                    strip.paint(scene, &positioned, theme, font, false);
                    *layout = Some(positioned);
                    true
                },
            )
        } else if text_scale_active {
            let text_scale = &self.text_scale;
            ui_material3::paint_with(
                &background,
                &self.theme,
                &mut self.text,
                |scene, node, theme, font| {
                    if matches!(node.widget, Widget::AppSwitch { .. }) {
                        self.switches.paint_control(scene, node, theme, font);
                        return true;
                    }
                    text_scale.paint(scene, node, theme, font)
                },
            )
        } else {
            ui_material3::paint_with(
                &background,
                &self.theme,
                &mut self.text,
                |scene, node, theme, font| {
                    if !matches!(node.widget, Widget::AppSwitch { .. }) {
                        return false;
                    }
                    self.switches.paint_control(scene, node, theme, font);
                    true
                },
            )
        };
        if PAINT {
            self.appearance
                .paint_selection_swatches(&mut scene, &background);
            self.appearance
                .paint(&mut scene, self.viewport, &self.theme, &mut self.text)?;
        } else {
            self.appearance
                .layout(self.viewport, &self.theme, &mut self.text)?;
        }
        let mut tree = self.appearance.semantic_snapshot(background);
        if let Some(modal) = &self.material_dialog.modal {
            tree = modal.semantic_snapshot(MATERIAL_DIALOG_BASE, &tree);
        } else if self.external_toast_scope.is_none() {
            let viewport = ui_render::Rect::new(
                0.0,
                0.0,
                f64::from(self.viewport.width),
                f64::from(self.viewport.height),
            );
            if PAINT {
                self.toast
                    .paint(&mut scene, viewport, &self.theme, &mut self.text, elapsed);
            } else {
                self.toast
                    .layout_only(viewport, &self.theme, &mut self.text, elapsed);
            }
            tree = toast::semantic_snapshot(&self.toast, tree);
        }
        let next_frame = [
            (animate
                || self.appearance.needs_frame()
                || text_scale_active && self.text_scale.motion.is_animating()
                || active && self.dropdown.animating()
                || self.sidebar.animating()
                || self
                    .material_dialog
                    .modal
                    .as_ref()
                    .is_some_and(AppMaterialDialogModal::is_animating))
            .then_some(interval),
            (self.external_toast_scope.is_none() && self.toast.is_active()).then_some(interval),
            self.tree.scrollbar_next_frame_in(interval),
        ]
        .into_iter()
        .flatten()
        .min();
        Ok(Presented {
            scene,
            tree,
            next_frame,
        })
    }

    pub fn input(&mut self, event: Input) -> Result<Effect, GalleryError> {
        self.synchronize()?;
        if let Some(modal) = &mut self.material_dialog.modal
            && modal.blocks_host_input()
        {
            let events = modal.dispatch_input(&mut self.tree, MATERIAL_DIALOG_BASE, event)?;
            self.apply_material_dialog(events)?;
            return Ok(Effect::None);
        }
        if self.external_toast_scope.is_none()
            && self.toast.input(
                &event,
                matches!(self.pointer_device, PointerDevice::Touch),
                &self.theme,
                &mut self.text,
            )
        {
            if matches!(
                event,
                Input::PointerButton {
                    phase: ui_core::Phase::Down,
                    ..
                } | Input::PointerCancel
            ) {
                self.tree.input(Input::PointerCancel);
                if let Some(category) = LazyCell::get_mut(&mut self.category) {
                    category.cancel_gesture();
                }
            }
            return Ok(Effect::None);
        }
        if self.external_toast_scope.is_none() && self.toast.focus_id().is_some() {
            match &event {
                Input::Key {
                    key: KeyInput::Tab, ..
                } => self.toast.clear_focus(),
                Input::Key { .. }
                | Input::Text(_)
                | Input::Composition(_)
                | Input::SetTextSelection { .. }
                | Input::SetTextSelectionAffinity { .. }
                | Input::ReplaceTextRange { .. } => return Ok(Effect::None),
                _ => {}
            }
        }
        self.appearance
            .layout(self.viewport, &self.theme, &mut self.text)?;
        let event =
            match self
                .appearance
                .input(event, self.theme.config.reduce_motion, &mut self.clipboard)
            {
                ModalInput::Pass(event) => event,
                ModalInput::Consumed(outcome) => return self.apply_appearance(outcome),
            };
        if self.source.is_none()
            && self.route() == Route::Preferences
            && !self.is_toast_detail_open()
        {
            if let Some(node) = self.tree.node_snapshot(AppTextScaleSetting::SLIDER_KEY) {
                let hit = match &event {
                    Input::PointerButton {
                        x,
                        y,
                        phase: ui_core::Phase::Down,
                    } => self
                        .tree
                        .node_contains(AppTextScaleSetting::SLIDER_KEY, *x, *y),
                    _ => true,
                };
                if hit && let Some(output) = self.text_scale.setting.input(&event, &node) {
                    if matches!(
                        &event,
                        Input::PointerButton {
                            phase: ui_core::Phase::Down,
                            ..
                        }
                    ) {
                        self.tree.input(Input::PointerCancel);
                    }
                    if output.started.is_some() {
                        self.tree.focus(AppTextScaleSetting::SLIDER_KEY)?;
                    }
                    self.apply_text_scale(output)?;
                    return Ok(Effect::None);
                }
            }
        }
        if self.source.is_none()
            && self.sidebar.pointer(
                &mut self.tree,
                &event,
                self.viewport,
                self.desktop_platform.unwrap_or(!self.touch),
            )
        {
            self.rendered_revision = None;
            return Ok(Effect::None);
        }
        if self.category_is_active() {
            let needs_scroll_update = matches!(&event, Input::Scroll { .. })
                || matches!(&event, Input::Pointer { .. })
                    && matches!(
                        self.pointer_device,
                        PointerDevice::Touch | PointerDevice::Stylus
                    )
                    && self.dropdown.active();
            if let Some(result) = self.dropdown.input(
                event.clone(),
                &mut self.tree,
                self.viewport,
                self.desktop_platform.unwrap_or(!self.touch),
                self.theme.config.reduce_motion,
                self.pointer_device,
            ) {
                let rebuild =
                    result.output.is_some() || result.focus.is_some() || needs_scroll_update;
                let host = self.dropdown.apply(result);
                if rebuild {
                    self.rendered_revision = None;
                    self.synchronize()?;
                    self.dropdown.focus_after_layout(&mut self.tree)?;
                }
                if let Some(command) = host {
                    return self.dispatch(command);
                }
                return Ok(Effect::None);
            }
        }
        if self.route() == Route::Capabilities && self.source.is_none() {
            if let Input::Scroll { x, y, delta } = event {
                if let Some(layout) = &self.strip_layout {
                    if layout
                        .viewport
                        .contains(ui_render::Point::new(f64::from(x), f64::from(y)))
                    {
                        self.color_strip.scroll(f64::from(delta), layout);
                        return Ok(Effect::None);
                    }
                }
            }
        }
        if self.category_is_active() {
            if self
                .category
                .pointer(&event, self.touch, self.theme.config.reduce_motion)
            {
                if let Input::Pointer { x, y } = event {
                    self.tree.input(Input::Pointer { x, y });
                }
                self.tree.input(Input::PointerCancel);
                self.rendered_revision = None;
                return Ok(Effect::None);
            }
            let reduce_motion = self.theme.config.reduce_motion;
            let handled = match &event {
                Input::Key {
                    key: key @ (KeyInput::Left | KeyInput::Right),
                    shift: false,
                    shortcut: false,
                } => self.category.key(*key, &self.tree, reduce_motion),
                Input::Scroll { x, y, delta } if !self.touch => {
                    self.category.wheel(*x, *y, *delta, reduce_motion)
                }
                _ => false,
            };
            if handled {
                self.rendered_revision = None;
                return Ok(Effect::None);
            }
        }
        let dedicated = self.category_is_active() && self.reference.input(&event);
        let command = self.tree.input(event);
        if dedicated {
            self.rendered_revision = None;
        }
        if let Some(command) = command {
            if dedicated
                && matches!(&command, Command::ChangeNumber { key, .. } if key == "reference.capsule")
            {
                return Ok(Effect::None);
            }
            return self.dispatch(command);
        }
        Ok(Effect::None)
    }

    pub fn click(&mut self, node: &str) -> Result<Effect, GalleryError> {
        self.synchronize()?;
        self.ensure_material_dialog_key(node)?;
        if let Some(id) = toast::node_id(node) {
            if self.external_toast_scope.is_none()
                && toast::action(
                    &mut self.toast,
                    id,
                    ToastOverlayAction::Click,
                    &self.theme,
                    &mut self.text,
                )
            {
                return Ok(Effect::None);
            }
            return Err(UiError::InactiveNode(node.into()).into());
        }
        if self.is_toast_detail_open() {
            return Err(UiError::InactiveNode(node.into()).into());
        }
        self.toast.clear_focus();
        if self.appearance.is_modal() {
            self.appearance
                .layout(self.viewport, &self.theme, &mut self.text)?;
            let outcome = self.appearance.click(
                node,
                self.theme.config.reduce_motion,
                &mut self.clipboard,
            )?;
            return self.apply_appearance(outcome);
        }
        match self.tree.action_click(node)? {
            Some(command) => self.dispatch(command),
            None => Ok(Effect::None),
        }
    }

    pub fn type_text(&mut self, node: &str, text: &str) -> Result<Effect, GalleryError> {
        self.synchronize()?;
        self.ensure_material_dialog_key(node)?;
        if self.is_toast_detail_open() {
            return Err(UiError::InactiveNode(node.into()).into());
        }
        if self.appearance.is_modal() {
            self.appearance
                .layout(self.viewport, &self.theme, &mut self.text)?;
            let outcome = self.appearance.type_text(
                node,
                text,
                self.theme.config.reduce_motion,
                &mut self.clipboard,
            )?;
            return self.apply_appearance(outcome);
        }
        match self.tree.action_text(node, text)? {
            Some(command) => self.dispatch(command),
            None => Ok(Effect::None),
        }
    }

    pub fn focus(&mut self, node: &str) -> Result<(), GalleryError> {
        self.synchronize()?;
        self.ensure_material_dialog_key(node)?;
        if let Some(id) = toast::node_id(node) {
            if self.external_toast_scope.is_none()
                && toast::action(
                    &mut self.toast,
                    id,
                    ToastOverlayAction::Focus,
                    &self.theme,
                    &mut self.text,
                )
            {
                return Ok(());
            }
            return Err(UiError::InactiveNode(node.into()).into());
        }
        if self.is_toast_detail_open() {
            return Err(UiError::InactiveNode(node.into()).into());
        }
        self.toast.clear_focus();
        if self.appearance.is_modal() {
            self.appearance
                .layout(self.viewport, &self.theme, &mut self.text)?;
            self.appearance.focus(node)?;
        } else {
            self.tree.focus(node)?;
        }
        Ok(())
    }

    pub fn scroll(&mut self, node: &str, dp: f32) -> Result<(), GalleryError> {
        self.synchronize()?;
        self.ensure_material_dialog_key(node)?;
        if let Some(id) = toast::node_id(node) {
            if self.external_toast_scope.is_none() {
                if let Some(target) = self
                    .toast
                    .semantic_nodes()
                    .into_iter()
                    .find(|target| target.id == id)
                {
                    let bounds = target.bounds;
                    self.toast.input(
                        &Input::Scroll {
                            x: ((bounds.x0 + bounds.x1) * 0.5) as f32,
                            y: ((bounds.y0 + bounds.y1) * 0.5) as f32,
                            delta: dp,
                        },
                        matches!(self.pointer_device, PointerDevice::Touch),
                        &self.theme,
                        &mut self.text,
                    );
                    return Ok(());
                }
            }
            return Err(UiError::InactiveNode(node.into()).into());
        }
        if self.is_toast_detail_open() {
            return Err(UiError::InactiveNode(node.into()).into());
        }
        if self.appearance.is_modal() {
            self.appearance
                .layout(self.viewport, &self.theme, &mut self.text)?;
            self.appearance.scroll(node, dp)?;
        } else {
            self.tree.scroll_node(node, dp)?;
        }
        Ok(())
    }

    pub fn key(
        &mut self,
        key: KeyInput,
        shift: bool,
        shortcut: bool,
    ) -> Result<Effect, GalleryError> {
        self.input(Input::Key {
            key,
            shift,
            shortcut,
        })
    }

    fn ensure_material_dialog_key(&self, key: &str) -> Result<(), UiError> {
        if self
            .material_dialog
            .modal
            .as_ref()
            .is_some_and(AppMaterialDialogModal::blocks_host_input)
            && !DialogPreview::contains_key(key)
        {
            Err(UiError::InactiveNode(key.into()))
        } else {
            Ok(())
        }
    }

    fn apply_material_dialog(&mut self, events: Vec<AppMaterialModalEvent>) -> Result<(), UiError> {
        if events.is_empty() {
            return Ok(());
        }
        self.rendered_revision = None;
        let update = self.material_dialog.apply(events);
        if update.restore_focus || update.closed.is_some() {
            self.synchronize()?;
        }
        if update.restore_focus
            && let Some(modal) = update
                .closed
                .as_ref()
                .or(self.material_dialog.modal.as_ref())
        {
            modal.restore_focus(&mut self.tree)?;
        }
        Ok(())
    }

    pub fn dispatch(&mut self, command: Command) -> Result<Effect, GalleryError> {
        if self
            .material_dialog
            .modal
            .as_ref()
            .is_some_and(AppMaterialDialogModal::blocks_host_input)
        {
            self.apply_material_dialog(vec![AppMaterialModalEvent::Command(command)])?;
            return Ok(Effect::None);
        }
        if self.is_toast_detail_open() {
            return Ok(Effect::None);
        }
        if self.appearance.is_modal() {
            let outcome = self
                .appearance
                .command(
                    command,
                    self.theme.config.reduce_motion,
                    &mut self.clipboard,
                )
                .expect("modal remains active during command dispatch");
            return self.apply_appearance(outcome);
        }
        if self.source.is_none()
            && self.route() == Route::Preferences
            && let Some(output) = self.text_scale.setting.handle_command(&command)
        {
            self.apply_text_scale(output)?;
            return Ok(Effect::None);
        }
        if self.route() == Route::Components
            && self.source.is_none()
            && self.sidebar.handles(&command)
        {
            let launcher = self.sidebar.launcher_key();
            self.sidebar.command(
                &command,
                self.viewport,
                self.desktop_platform.unwrap_or(!self.touch),
                self.theme.config.reduce_motion,
            );
            if launcher.is_none() && self.sidebar.is_open() {
                self.sidebar_return_scroll = self
                    .tree
                    .scroll_metrics("content")
                    .map_or(0.0, |(offset, _)| offset);
                self.category.cancel_gesture();
                self.dropdown.dismiss(true);
            }
            self.rendered_revision = None;
            if let Some(launcher) = launcher
                && !self.sidebar.is_open()
            {
                self.synchronize()?;
                let scroll = std::mem::take(&mut self.sidebar_return_scroll);
                if scroll != 0.0 {
                    self.tree.scroll_node("content", scroll)?;
                    self.synchronize()?;
                }
                self.tree.focus(launcher)?;
            }
            return Ok(Effect::None);
        }
        if self.category_is_active() && self.dropdown.handles(&command) {
            if let Some(result) = self.dropdown.command(
                &command,
                self.viewport,
                self.desktop_platform.unwrap_or(!self.touch),
                self.theme.config.reduce_motion,
            ) {
                if result.handled {
                    let host = self.dropdown.apply(result);
                    self.rendered_revision = None;
                    self.synchronize()?;
                    self.dropdown.focus_after_layout(&mut self.tree)?;
                    if let Some(command) = host {
                        return self.dispatch(command);
                    }
                    return Ok(Effect::None);
                }
            }
        }
        if matches!(&command, Command::Click { key } if key.starts_with("appearance-palette-") || key == "appearance-screen-picker")
        {
            let focus = self.tree.focused_key().map(str::to_owned);
            let presentation = if self.touch || self.viewport.width < 600.0 {
                DialogPresentation::Mobile
            } else {
                DialogPresentation::Desktop
            };
            let outcome = self.appearance.selection_command(
                &command,
                presentation,
                self.theme.config.reduce_motion,
                focus,
            );
            return self.apply_appearance(outcome);
        }
        if self.category_is_active()
            && self
                .category
                .command(&command, self.theme.config.reduce_motion)
        {
            self.rendered_revision = None;
            return Ok(Effect::None);
        }
        let mut settings = self.live_settings();
        let original = settings.clone();
        match command {
            Command::Click { key } => match key.as_str() {
                "nav.preferences" => self.set_route(Route::Preferences),
                "nav.components" => self.set_route(Route::Components),
                "nav.capabilities" => self.set_route(Route::Capabilities),
                "capability.help" => return Ok(Effect::OpenHelp),
                material_dialog::OPEN => {
                    let presentation = if self.desktop_platform.unwrap_or(!self.touch) {
                        DialogPresentation::Desktop
                    } else {
                        DialogPresentation::Mobile
                    };
                    self.toast.clear_focus();
                    self.category.cancel_gesture();
                    let focus = AppMaterialDialogModal::previous_focus_from(&self.tree)
                        .or_else(|| Some(material_dialog::OPEN.to_owned()));
                    self.material_dialog.open(
                        presentation,
                        self.theme.config.reduce_motion,
                        focus,
                        settings.dialog_motion.into(),
                    );
                    self.rendered_revision = None;
                }
                "reference.fixed_size.button" => {
                    self.set_notice("Fixed-size button activated".to_owned())
                }
                "reference.toast.bottom" | "reference.toast.top_right" | "reference.toast.top" => {
                    let (placement, title, message) = match key.as_str() {
                        "reference.toast.bottom" => (
                            AppToastPlacement::Bottom,
                            "底部通知",
                            "从底部渐隐上移，右滑可关闭，点击可查看详情并复制文本。",
                        ),
                        "reference.toast.top_right" => (
                            AppToastPlacement::TopRight,
                            "右上通知",
                            "这是一条显示在右上方的通知，点击可查看详情。",
                        ),
                        _ => (
                            AppToastPlacement::Top,
                            "上方通知",
                            "这是一条显示在上方的通知，点击可查看详情。",
                        ),
                    };
                    let scope = self
                        .external_toast_scope
                        .clone()
                        .unwrap_or_else(|| self.toast.scope());
                    scope.controller().borrow_mut().show_with(
                        message,
                        ToastOptions {
                            title: title.into(),
                            placement,
                            ..ToastOptions::default()
                        },
                    );
                }
                "reference.expand" => {
                    self.reference
                        .toggle(settings.theme.reduce_motion || self.system_reduce_motion);
                    self.rendered_revision = None;
                }
                "reference.attached.action" => {
                    self.reference.activate_attached();
                    self.rendered_revision = None;
                }
                key => {
                    if let Some(seed) = key.strip_prefix("seed.") {
                        if let Some((_, color)) = view::SEEDS
                            .iter()
                            .find(|(name, _)| name.eq_ignore_ascii_case(seed))
                        {
                            settings.theme.seed = *color;
                            settings.palette = None;
                        }
                    }
                    settings.select_density(key);
                }
            },
            Command::ChangeBool { key, value } => match settings.switch_mut(&key) {
                Some(setting) => *setting = value,
                None => self.change_ir(&key, |widget| match widget {
                    ui_core::Widget::AppSwitch { checked, .. }
                    | ui_core::Widget::Checkbox { checked, .. } => *checked = value,
                    ui_core::Widget::Radio { selected, .. } => *selected = value,
                    _ => {}
                }),
            },
            Command::ChangeNumber { key, value } => match key.as_str() {
                "reference.capsule" => {
                    self.reference.slider.value = f64::from(value);
                    self.rendered_revision = None;
                }
                _ => self.change_ir(&key, |widget| {
                    if let ui_core::Widget::Slider {
                        value: controlled,
                        min,
                        max,
                        ..
                    } = widget
                    {
                        *controlled = value.clamp(*min, *max);
                    }
                }),
            },
            Command::ChangeText { key, value } => self.set_text(&mut settings, &key, value),
            Command::Copy { text } => self.clipboard = text,
            Command::Cut { key, text, value } => {
                self.clipboard = text;
                self.set_text(&mut settings, &key, value);
            }
            Command::Paste => {
                let text = self.clipboard.clone();
                if let Some(Command::ChangeText { key, value }) = self.tree.input(Input::Text(text))
                {
                    self.set_text(&mut settings, &key, value);
                }
            }
            Command::Back => {
                if matches!(
                    self.route.maybe_pop(),
                    ui_core::PopOutcome::Route(_) | ui_core::PopOutcome::LocalHistory(_)
                ) {
                    self.rendered_revision = None;
                }
            }
        }
        if settings != original {
            self.save_settings(&settings)?;
            self.appearance.set_palette(effective_palette(&settings));
            self.settings.set(settings);
        }
        Ok(Effect::None)
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn showcase_text_scale(
        &mut self,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let mut settings_theme = theme.clone();
        settings_theme.device_pixel_ratio = 1.0;
        self.text_scale.prepare(width, true, &settings_theme, font);
        self.text_scale.view.clone()
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn showcase_scale_input(
        &mut self,
        event: &Input,
        tree: &mut UiTree,
        node: &ui_core::NodeSnapshot,
    ) -> Result<bool, GalleryError> {
        if let Input::PointerButton {
            x,
            y,
            phase: ui_core::Phase::Down,
        } = event
            && !tree.node_contains(AppTextScaleSetting::SLIDER_KEY, *x, *y)
        {
            return Ok(false);
        }
        let Some(output) = self.text_scale.setting.input(event, node) else {
            return Ok(false);
        };
        if output.started.is_some()
            && matches!(
                event,
                Input::PointerButton {
                    phase: ui_core::Phase::Down,
                    ..
                }
            )
        {
            tree.input(Input::PointerCancel);
            tree.focus(AppTextScaleSetting::SLIDER_KEY)?;
        }
        self.apply_text_scale(output)?;
        Ok(true)
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn showcase_scale_paint(
        &self,
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> bool {
        self.text_scale.paint(scene, node, theme, font)
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn advance_showcase_scale(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let motion = &mut self.text_scale.motion;
        motion.advance(elapsed, reduced);
        motion.is_animating()
    }

    fn apply_text_scale(&mut self, output: SliderOutput) -> Result<(), GalleryError> {
        if let Some(value) = output.ended.or(output.changed) {
            let mut settings = self.live_settings();
            let value = value as f32;
            if settings.theme.text_scale != value {
                settings.theme.text_scale = value;
                self.settings.set(settings);
            }
        }
        self.text_scale
            .motion
            .retarget(&self.text_scale.setting, self.theme.config.reduce_motion);
        self.rendered_revision = None;
        if let Some(value) = output.ended.map(|value| value as f32) {
            if value != self.text_scale.committed {
                if let Some(store) = &self.prefs {
                    store.save(&self.live_settings())?;
                }
                self.text_scale.committed = value;
            }
        }
        Ok(())
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), PreferencesError> {
        if let Some(store) = &self.prefs {
            let mut persisted = settings.clone();
            persisted.theme.text_scale = self.text_scale.committed;
            store.save(&persisted)?;
        }
        Ok(())
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn appearance_palette(&self) -> AppAppearancePalette {
        effective_palette(&self.settings.read())
    }

    #[cfg(any(test, all(feature = "showcase-runtime", not(target_arch = "wasm32"))))]
    pub(crate) fn appearance_dialog_motion(&self) -> AppDialogMotionPreference {
        self.settings.read().dialog_motion
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn resolved_theme(&self, system_accent: Option<[u8; 3]>) -> ThemeConfig {
        let settings = self.settings.read();
        let mut config = settings.theme;
        if let Some(accent) = system_accent
            && effective_palette(&settings).uses_system_color()
        {
            config.seed = accent;
        }
        config
    }

    #[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
    pub(crate) fn set_appearance_palette(
        &mut self,
        palette: AppAppearancePalette,
    ) -> Result<(), GalleryError> {
        self.apply_appearance(AppearanceOutcome {
            palette: Some(palette),
            redraw: true,
            ..Default::default()
        })?;
        Ok(())
    }

    #[cfg(any(test, all(feature = "showcase-runtime", not(target_arch = "wasm32"))))]
    pub(crate) fn set_appearance_dialog_motion(
        &mut self,
        preference: AppDialogMotionPreference,
    ) -> Result<(), GalleryError> {
        if self.settings.read().dialog_motion == preference {
            return Ok(());
        }
        let mut settings = self.live_settings();
        settings.dialog_motion = preference;
        self.save_settings(&settings)?;
        self.settings.set(settings);
        self.rendered_revision = None;
        Ok(())
    }

    fn apply_appearance(&mut self, outcome: AppearanceOutcome) -> Result<Effect, GalleryError> {
        if let Some(palette) = outcome.palette {
            let mut settings = self.live_settings();
            settings.select_palette(palette);
            self.save_settings(&settings)?;
            self.appearance.set_palette(palette);
            self.settings.set(settings);
        }
        if let Some(key) = outcome.restore_focus {
            self.tree.focus(&key)?;
        }
        if let Some(error) = outcome.picker_error {
            eprintln!("screen color picker: {error}");
        }
        if outcome.redraw {
            self.rendered_revision = None;
        }
        Ok(if outcome.request_screen_color {
            Effect::StartScreenColor
        } else {
            Effect::None
        })
    }

    fn category_is_active(&self) -> bool {
        self.source.is_none() && self.route() == Route::Components && !self.sidebar.is_open()
    }

    fn set_text(&mut self, settings: &mut Settings, key: &str, value: String) {
        if key == "settings.name" {
            settings.name = value;
        } else {
            self.change_ir(key, |widget| {
                if let ui_core::Widget::Input { value: field, .. } = widget {
                    *field = value;
                }
            });
        }
    }

    fn change_ir(&mut self, key: &str, update: impl FnOnce(&mut ui_core::Widget)) {
        if let Some(node) = self.source.as_mut().and_then(|view| find(view, key)) {
            update(&mut node.widget);
            self.rendered_revision = None;
        }
    }
}

pub(crate) fn effective_palette(settings: &Settings) -> AppAppearancePalette {
    if let Some(palette) = settings.palette {
        return palette;
    }
    let [red, green, blue] = settings.theme.seed;
    let color = 0xff00_0000 | u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue);
    let mut palette = AppAppearancePalette::default();
    if color == palette.preset_color {
        return palette;
    }
    if PALETTE_PRESETS.iter().any(|preset| preset.argb == color) {
        palette.source = AppAppearancePaletteSource::Preset;
        palette.preset_color = color;
    } else {
        palette.source = AppAppearancePaletteSource::Custom;
    }
    palette.custom_color = color;
    palette
}

fn find<'a>(view: &'a mut View, key: &str) -> Option<&'a mut View> {
    if view.key == key {
        Some(view)
    } else {
        view.children.iter_mut().find_map(|child| find(child, key))
    }
}

#[cfg(test)]
mod dialog_motion_tests {
    use super::*;
    use std::fs;

    #[test]
    fn settings_accept_legacy_json_and_roundtrip_only_exact_values() {
        let legacy: Settings = serde_json::from_str(r#"{"name":"Legacy"}"#).unwrap();
        assert_eq!(legacy.dialog_motion, AppDialogMotionPreference::Spatial);
        assert_eq!(
            serde_json::to_value(&legacy).unwrap()["dialog_motion"],
            "spatial"
        );
        let reference: Settings =
            serde_json::from_str(r#"{"dialog_motion":"material_reference"}"#).unwrap();
        assert_eq!(
            reference.dialog_motion,
            AppDialogMotionPreference::MaterialReference
        );
        assert!(serde_json::from_str::<Settings>(r#"{"dialog_motion":"reference"}"#).is_err());
    }

    #[test]
    fn dialog_motion_persists_and_failed_write_keeps_committed_value() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let preferences = Preferences::new(&path);
        let mut gallery = Gallery::new(Settings::default(), Some(preferences.clone()));
        assert_eq!(
            gallery.appearance_dialog_motion(),
            AppDialogMotionPreference::Spatial
        );
        gallery
            .set_appearance_dialog_motion(AppDialogMotionPreference::MaterialReference)
            .unwrap();
        let saved: Settings = preferences.load().unwrap().unwrap();
        assert_eq!(
            saved.dialog_motion,
            AppDialogMotionPreference::MaterialReference
        );
        let restored = Gallery::persistent(preferences).unwrap();
        assert_eq!(
            restored.appearance_dialog_motion(),
            AppDialogMotionPreference::MaterialReference
        );

        fs::write(&path, r#"{"name":"Legacy"}"#).unwrap();
        let legacy = Gallery::persistent(Preferences::new(&path)).unwrap();
        assert_eq!(
            legacy.appearance_dialog_motion(),
            AppDialogMotionPreference::Spatial
        );

        let blocked_path = directory.path().join("blocked.json");
        fs::create_dir(&blocked_path).unwrap();
        let mut blocked = Gallery::new(Settings::default(), Some(Preferences::new(&blocked_path)));
        assert!(
            blocked
                .set_appearance_dialog_motion(AppDialogMotionPreference::MaterialReference)
                .is_err()
        );
        assert_eq!(
            blocked.appearance_dialog_motion(),
            AppDialogMotionPreference::Spatial
        );
    }

    #[test]
    fn gallery_dialog_uses_the_hosts_committed_motion() {
        let mut gallery = Gallery::default();
        gallery
            .set_appearance_dialog_motion(AppDialogMotionPreference::MaterialReference)
            .unwrap();
        gallery
            .dispatch(Command::Click {
                key: material_dialog::OPEN.into(),
            })
            .unwrap();
        assert_eq!(
            gallery.material_dialog.modal.as_ref().unwrap().route.motion,
            ui_flutterdesign::controls::AppMaterialDialogMotion::MaterialReference
        );
    }
}
