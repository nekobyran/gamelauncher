use rustui::{
    core::{ColorRole, View, Widget},
    flutterdesign::backdrop::{
        AppWindowsBackdropController, BackdropNativeAction, BackdropNativeReceipt,
        BackdropPresentation,
    },
    platform::{
        AppContext, WindowId,
        window_backdrop::{
            WindowBackdrop, WindowBackdropError, WindowBackdropKind, WindowBackdropPresentation,
            WindowBackdropReceipt, WindowBackdropUnavailable,
        },
    },
};

pub(crate) struct Acrylic {
    controller: AppWindowsBackdropController,
    blocked: Option<WindowBackdropError>,
    pub(crate) dpi: u32,
}

impl Acrylic {
    pub(super) fn new() -> Self {
        // DWM owns the transition. Switch the client alpha with its receipt.
        let mut state = Self {
            controller: AppWindowsBackdropController::new(false, false, true),
            blocked: None,
            dpi: 96,
        };
        state.refresh(false);
        state
    }

    pub(crate) fn refresh(&mut self, reset: bool) {
        self.blocked = WindowBackdrop::probe_environment().err();
        self.controller.set_available(self.blocked.is_none());
        if reset {
            self.controller.invalidate_material();
        }
        self.controller.retry();
    }

    pub(crate) fn sync(
        &mut self,
        window: WindowId,
        ctx: &mut AppContext,
        enabled: bool,
        dark: bool,
    ) -> bool {
        self.controller.set_enabled(enabled);
        self.controller.set_dark(dark);
        let Some(request) = self.controller.next_request() else {
            return false;
        };
        let (enabled, dark) = match request.action {
            BackdropNativeAction::Configure { dark } => (true, dark),
            BackdropNativeAction::Release { dark } => (false, dark),
        };
        ctx.set_window_backdrop(window, enabled, dark, WindowBackdropKind::SystemTransient);
        true
    }

    pub(crate) fn receive(&mut self, result: Result<WindowBackdropReceipt, WindowBackdropError>) {
        let Some(request) = self.controller.pending_request() else {
            eprintln!("收到未请求的窗口背景结果 {result:?}");
            return;
        };
        let reply = result
            .map(|receipt| BackdropNativeReceipt {
                configured: receipt.configured,
                presentation: match receipt.presentation {
                    WindowBackdropPresentation::AlphaComposited => {
                        BackdropPresentation::AlphaComposited
                    }
                    WindowBackdropPresentation::OpaqueSurface => {
                        BackdropPresentation::OpaqueSurface
                    }
                    WindowBackdropPresentation::Unverified => BackdropPresentation::Unverified,
                },
            })
            .map_err(|error| error.to_string());
        self.controller
            .respond(request.id, reply)
            .expect("current backdrop request");
    }

    pub(crate) fn active(&self) -> bool {
        self.controller.native_active() && self.controller.enabled()
    }

    pub(super) fn pending(&self) -> bool {
        self.controller.pending_request().is_some()
    }

    pub(super) fn available(&self) -> bool {
        self.controller.available()
    }

    pub(super) fn status(&self) -> String {
        use WindowBackdropUnavailable::*;
        if self.pending() {
            return "正在等待 Windows DWM 确认实际状态…".into();
        }
        if let Some(error) = &self.blocked {
            return match error {
                WindowBackdropError::Unavailable(reason) => match reason {
                    OsVersion { build } => {
                        format!("需要 Windows 11 build 22621 或更新版本。当前为 {build}。")
                    }
                    HighContrast => "高对比度已启用。关闭后可恢复亚克力背景。".into(),
                    TransparencyDisabled => "系统已关闭透明效果。开启后可恢复亚克力背景。".into(),
                    CompositionDisabled => "DWM 桌面合成不可用，当前使用普通背景。".into(),
                    RemoteSession => "远程桌面会话使用普通背景。".into(),
                    NonWindows | FeatureDisabled => "此版本不支持 Windows 亚克力背景。".into(),
                },
                _ => format!("无法检查窗口背景。{error}"),
            };
        }
        if let Some(error) = self.controller.last_error() {
            return format!("窗口背景设置失败。{error}");
        }
        if self.active() {
            return format!(
                "DWM Desktop Acrylic 已应用 · 整个客户端区域 · {} DPI",
                self.dpi
            );
        }
        if self.controller.configured() {
            return "窗口未启用透明合成，当前使用普通背景。".into();
        }
        "使用 Windows 11 原生 DWM Desktop Acrylic；关闭时恢复普通外观。".into()
    }
}

/// Only adjust the page underlay. Cards, dialogs and menus retain their fills.
pub(crate) fn page_background(view: &mut View) {
    match view.widget {
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        } => {
            view.surface_alpha = Some(0.0);
        }
        Widget::Group => {
            for child in &mut view.children {
                if child.layout.width == view.layout.width
                    && child.layout.height == view.layout.height
                {
                    page_background(child);
                }
            }
        }
        _ => {}
    }
}
