//! The RustUI application facade.
extern crate self as rustui;

// The native GUI and the command-line tool share argument handling and source
// resolution. The GUI enters the showcase directly, without a resident launcher.
#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
pub mod cli;
#[cfg(all(
    feature = "showcase-runtime",
    not(feature = "desktop"),
    not(target_arch = "wasm32")
))]
#[path = "cli/launch.rs"]
pub mod cli;

#[cfg(feature = "app-pack")]
pub use must_you_app_pack as app_pack;
pub use ui_core as core;
pub use ui_flutterdesign as flutterdesign;
pub use ui_macros::{component, ui};
pub use ui_material3 as material;
pub use ui_render as render;

#[cfg(all(target_arch = "wasm32", feature = "web-library"))]
pub mod browser;

#[cfg(all(feature = "editor", not(target_arch = "wasm32")))]
pub mod editor;
#[cfg(feature = "extensions")]
pub mod extensions;
pub mod gallery;
#[cfg(feature = "game")]
pub mod game;
#[cfg(feature = "native-html")]
pub mod html;
#[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
pub mod image_editor_gallery;
#[cfg(all(target_os = "windows", feature = "showcase-runtime"))]
pub mod media_gallery;
#[cfg(all(
    feature = "app-pack",
    any(
        feature = "native-runtime",
        all(target_os = "android", feature = "android")
    )
))]
pub mod packed_page;
pub mod plugins;
#[cfg(all(feature = "showcase-runtime", not(target_arch = "wasm32")))]
pub mod showcase;
pub mod toast_overlay;
#[cfg(any(
    feature = "native-runtime",
    all(target_os = "android", feature = "android")
))]
pub mod web_page_adapter;

#[cfg(any(
    feature = "native-runtime",
    all(target_os = "android", feature = "android")
))]
pub mod native;
#[cfg(any(
    feature = "native-runtime",
    all(target_os = "android", feature = "android")
))]
pub use ui_platform as platform;

pub mod prelude {
    pub use ui_core::{Bounds, ColorRole, Direction, Layout, Router, Signal, Size, View, Widget};
    pub use ui_core::{KeyedReflow, SharedElementRegistry, SharedElementSpec};
    pub use ui_core::{VirtualRowCache, VirtualRows, WidgetKind};
    pub use ui_flutterdesign::controls::AppSwitch;
    pub use ui_flutterdesign::motion::{AppIndependentPageRouteStack, AppLocalPageSwitcher};
    pub use ui_macros::{component, ui};
    pub use ui_material3::{Density, Theme, ThemeConfig};
}

#[cfg(all(
    target_arch = "wasm32",
    any(feature = "web-library", feature = "web-start", feature = "web-dom")
))]
#[path = "web/colors.rs"]
mod web_colors;

#[cfg(all(target_arch = "wasm32", not(feature = "web-library")))]
#[cfg_attr(feature = "web-start", path = "web/start.rs")]
pub mod web;

#[cfg(all(
    target_os = "android",
    feature = "android-gallery-entry",
    not(feature = "android-template")
))]
mod android;
#[cfg(all(target_os = "android", feature = "android-template"))]
mod android_pack;
