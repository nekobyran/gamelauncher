//! Labels and backend scopes from Flutter RuntimeSettings. A configured
//! backend is not proof that a particular game successfully used it.
use super::{ANGLE_BACKENDS, RENDERERS, VSYNC, label};
use crate::state::AppSettings;

impl AppSettings {
    pub(crate) fn graphics_policy_label(&self) -> String {
        let sync = label(VSYNC, &self.graphics_vsync_mode);
        let state = if self.graphics_evidence_export_enabled {
            "on"
        } else {
            "off"
        };
        format!("{sync} / runtime evidence export {state}")
    }

    pub(crate) fn client_graphics_evidence(&self) -> String {
        let renderer = label(RENDERERS, &self.client_renderer);
        let angle = label(ANGLE_BACKENDS, &self.client_angle_backend);
        let (angle_api, angle_scope) = match self.client_angle_backend.as_str() {
            "vulkan" => (
                "angle-vulkan",
                concat!(
                    "android=angle-vulkan proof-required;",
                    "windows=angle-vulkan proof-required;",
                    "linux=angle-vulkan proof-required;",
                    "macos=blocked-moltenvk-not-bundled;",
                    "ios=blocked-moltenvk-not-bundled",
                ),
            ),
            "metal" => (
                "angle-metal",
                concat!(
                    "macos=angle-metal platform-backend;",
                    "ios=angle-metal platform-backend;",
                    "android=blocked-non-apple;",
                    "windows=blocked-non-apple;",
                    "linux=blocked-non-apple",
                ),
            ),
            "d3d" => (
                "angle-d3d",
                concat!(
                    "windows=angle-d3d11-d3d12 platform-backend;",
                    "android=blocked-non-windows;",
                    "linux=blocked-non-windows;",
                    "macos=blocked-non-windows;",
                    "ios=blocked-non-windows",
                ),
            ),
            _ => (
                "angle-gles",
                concat!(
                    "android=angle-gles proof-required;",
                    "windows=angle-gles proof-required;",
                    "linux=angle-gles proof-required;",
                    "macos=blocked-use-angle-metal;",
                    "ios=blocked-use-angle-metal",
                ),
            ),
        };
        let angle_backend = format!("client-{angle_api}");
        let (api, support, blocker, backend, scope) = match self.client_renderer.as_str() {
            "vulkan" => (
                "vulkan",
                "platform-vulkan-requires-runtime-proof",
                "vulkan_runtime_probe_required",
                "client-vulkan",
                concat!(
                    "android=vulkan proof-required;",
                    "windows=vulkan proof-required;",
                    "linux=vulkan proof-required;",
                    "macos=blocked-moltenvk-not-bundled;",
                    "ios=blocked-moltenvk-not-bundled",
                ),
            ),
            "angle" => (
                "gles-via-angle",
                "platform-angle-requires-runtime-proof",
                "angle_runtime_probe_required",
                angle_backend.as_str(),
                concat!(
                    "android=angle-gles-or-vulkan proof-required;",
                    "windows=angle-d3d11-d3d12-or-vulkan proof-required;",
                    "linux=angle-vulkan experimental-proof-required;",
                    "macos=angle-metal platform-gated;",
                    "ios=angle-metal platform-gated",
                ),
            ),
            "skia" => (
                "flutter-skia",
                "flutter-skia-configurable-runtime-proof",
                "flutter_renderer_runtime_probe_required",
                "flutter-skia-raster",
                concat!(
                    "android=flutter-skia host-renderer-proof-required;",
                    "windows=flutter-skia host-renderer-proof-required;",
                    "linux=flutter-skia host-renderer-proof-required;",
                    "macos=flutter-skia host-renderer-proof-required;",
                    "ios=flutter-skia host-renderer-proof-required",
                ),
            ),
            "impeller" => (
                "flutter-impeller",
                "flutter-impeller-platform-dependent",
                "impeller_platform_support_required",
                "flutter-impeller",
                concat!(
                    "android=impeller-vulkan-or-gles platform-dependent;",
                    "windows=impeller-platform-dependent proof-required;",
                    "linux=impeller-platform-dependent proof-required;",
                    "macos=impeller-metal platform-backend;",
                    "ios=impeller-metal platform-backend",
                ),
            ),
            "software" => (
                "software-raster",
                "configurable-software-raster-fail-fast",
                "cpu_fallback_explicit_user_choice",
                "client-software-raster",
                concat!(
                    "android=cpu-software-fallback explicit-user-choice;",
                    "windows=cpu-software-fallback explicit-user-choice;",
                    "linux=cpu-software-fallback explicit-user-choice;",
                    "macos=cpu-software-fallback explicit-user-choice;",
                    "ios=cpu-software-fallback explicit-user-choice",
                ),
            ),
            _ => (
                "opengl-es",
                "configurable-opengl-requires-runtime-proof",
                "runtime_proof_missing",
                "client-opengl-gles",
                concat!(
                    "android=opengl-es configurable proof-required;",
                    "windows=desktop-opengl-or-angle-d3d11-d3d12 proof-required;",
                    "linux=opengl proof-required;",
                    "macos=blocked-opengl-deprecated-use-metal;",
                    "ios=blocked-use-metal-impeller",
                ),
            ),
        };
        format!(
            "{renderer} / {api} / {support} / ANGLE {angle} / {blocker}
backend={backend}; scope={scope}
ANGLE backend={angle_api}; scope={angle_scope}"
        )
    }
}
