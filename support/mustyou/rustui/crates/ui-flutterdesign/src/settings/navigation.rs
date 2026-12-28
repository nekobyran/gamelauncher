//! Navigation and wallpaper preferences. The host owns persistence, the
//! system file picker and platform-specific blur support.
use crate::settings_tiles::AppSettingsTile;
use serde::{Deserialize, Serialize};
use ui_core::{Layout, View};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppNavigationPreferences {
    pub floating: bool,
    pub navigation_blur: f64,
    pub background_blur: f64,
    pub background_image: Option<std::path::PathBuf>,
    pub width: f64,
    pub auto_collapse: bool,
    pub collapse_window_width: f64,
    pub label_below: bool,
    pub center_content: bool,
    pub highlight_height: f64,
    pub icon_padding: f64,
    pub corner_radius: f64,
}

impl Default for AppNavigationPreferences {
    fn default() -> Self {
        Self {
            floating: false,
            navigation_blur: 12.0,
            background_blur: 0.0,
            background_image: None,
            width: 224.0,
            auto_collapse: true,
            collapse_window_width: 1200.0,
            label_below: false,
            center_content: false,
            highlight_height: 28.0,
            icon_padding: 0.0,
            corner_radius: 10.0,
        }
    }
}

pub struct AppNavigationSettings;

impl AppNavigationSettings {
    /// Compose a controlled toggle and only the controls for the active mode.
    /// The supplied slider retains its gesture and focus state in its host.
    pub fn view(
        scope: &str,
        width: f32,
        visual_scale: f64,
        preferences: &AppNavigationPreferences,
        expanded_controls: Vec<View>,
        blur_control: impl FnOnce() -> View,
    ) -> View {
        let key = format!("{scope}:nav-floating");
        let floating = AppSettingsTile::new("悬浮式导航栏").switch_list_tile_with_visual_scale(
            &key,
            preferences.floating,
            visual_scale,
        );
        let mut rows = vec![floating];
        if preferences.floating {
            rows.push(blur_control());
        } else {
            rows.extend(expanded_controls);
        }
        View::group(format!("{scope}:nav-settings-body"), rows).with_layout(Layout {
            width: Some(width),
            ..Default::default()
        })
    }
}

pub struct AppBackgroundSettings;

impl AppBackgroundSettings {
    /// The image and its blur are independent of navigation-bar blur.
    pub fn view(
        scope: &str,
        width: f32,
        preferences: &AppNavigationPreferences,
        blur_control: impl FnOnce() -> View,
    ) -> View {
        let mut rows =
            vec![AppSettingsTile::new("背景图片").open(&format!("{scope}:background"), "选择图片")];
        if preferences.background_image.is_some() {
            rows.push(
                AppSettingsTile::new("窗口背景")
                    .open(&format!("{scope}:reset-background"), "移除图片"),
            );
            rows.push(blur_control());
        }
        View::group(format!("{scope}:background-settings"), rows).with_layout(Layout {
            width: Some(width),
            ..Default::default()
        })
    }
}
