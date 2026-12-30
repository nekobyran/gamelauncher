use super::*;
use crate::game_launcher_layout::{DIALOG_PRESENTATION, vertical_spacer};
use rustui::{
    core::{Size, TextFormat},
    flutterdesign::controls::{
        AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
        AppMaterialDialogMotion, AppSlider, DialogChildMetrics,
        show_app_material_dialog_with_motion,
    },
    material::{AppButtonSize, measure_styled},
    render::Size as DrawSize,
};

const BASE: &str = "ai-config";
const TITLE: &str = "配置 AI API";
const NOTE: &str = "密钥通过 Android Keystore / Windows DPAPI 的现有安全通道保存；远程地址仅接受 HTTPS，本机回环地址可使用 HTTP。";

pub(super) struct ConfigDialog {
    modal: AppMaterialDialogModal,
    draft: AiWorkbenchConfig,
    credential: String,
    delete: bool,
    error: Option<String>,
}

impl AiWorkbenchUi {
    pub(super) fn handle_config(&mut self, command: &Command) -> AiWorkbenchOutcome {
        let Some(dialog) = self.config_dialog.as_mut() else {
            return AiWorkbenchOutcome::Unchanged;
        };
        if !dialog.modal.blocks_host_input() {
            return AiWorkbenchOutcome::Unchanged;
        }
        match command {
            Command::Back => {
                dialog.modal.dismiss();
            }
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "ai-config-back" | "ai-config-cancel" | "ai-config-dismiss"
                ) =>
            {
                dialog.modal.dismiss();
            }
            Command::ChangeText { key, value } => {
                match key.as_str() {
                    "ai-config-endpoint" => dialog.draft.endpoint.clone_from(value),
                    "ai-config-model" => dialog.draft.model.clone_from(value),
                    "ai-config-credential" if !dialog.delete => dialog.credential.clone_from(value),
                    _ => return AiWorkbenchOutcome::Unchanged,
                }
                dialog.error = None;
            }
            Command::ChangeNumber { key, value } if key == "ai-config-temperature.slider" => {
                dialog.draft.temperature =
                    (f64::from(*value).clamp(0.0, 1.0) * 10.0).round() / 10.0;
            }
            Command::ChangeBool { key, value }
                if key == "ai-config-credential-delete" && self.credential_saved =>
            {
                dialog.delete = *value;
                if *value {
                    dialog.credential.clear();
                }
                dialog.error = None;
            }
            Command::Click { key } if key == "ai-config-save" => {
                match dialog.save(&self.config, &self.config_path, self.client.secret_store()) {
                    Ok(config) => {
                        self.config = config;
                        let status = if dialog.delete {
                            self.credential_saved = false;
                            "配置已保存，已删除 API 密钥"
                        } else if !dialog.credential.trim().is_empty() {
                            let saved = self.credential_saved;
                            self.credential_saved = true;
                            if saved {
                                "配置已保存，已更新 API 密钥"
                            } else {
                                "配置与 API 密钥已安全保存"
                            }
                        } else if self.credential_saved {
                            "配置已保存，已保留原有 API 密钥"
                        } else {
                            "API 配置已保存"
                        };
                        self.message_is_error = false;
                        self.message = Some(status.into());
                        dialog.modal.dismiss();
                    }
                    Err(error) => dialog.error = Some(error),
                }
            }
            _ => return AiWorkbenchOutcome::Unchanged,
        }
        if !dialog.modal.route.is_mounted() {
            self.config_dialog = None;
        }
        AiWorkbenchOutcome::Changed
    }

    pub(super) fn advance_config(
        &mut self,
        elapsed: std::time::Duration,
        reduced: bool,
    ) -> (bool, bool) {
        let Some(dialog) = self.config_dialog.as_mut() else {
            return (false, false);
        };
        let changed = dialog.modal.is_animating();
        dialog.modal.reduce_motion = reduced;
        dialog.modal.advance(elapsed.as_secs_f64());
        let busy = dialog.modal.is_animating();
        if !dialog.modal.route.is_mounted() {
            self.config_dialog = None;
        }
        (changed, busy)
    }
}

impl ConfigDialog {
    pub(super) fn new(config: &AiWorkbenchConfig, reduced: bool) -> Self {
        let mut modal = show_app_material_dialog_with_motion(
            DIALOG_PRESENTATION,
            reduced,
            Some("ai-config-open".into()),
            AppMaterialDialogMotion::FlutterDesign,
        );
        modal.apply_app_barrier(false);
        Self {
            modal,
            draft: config.clone(),
            credential: String::new(),
            delete: false,
            error: None,
        }
    }

    fn save(
        &self,
        previous: &AiWorkbenchConfig,
        path: &Path,
        store: &AiWorkbenchSecretStore,
    ) -> Result<AiWorkbenchConfig, String> {
        let config = self.draft.normalized();
        config.save(path).map_err(|error| error.to_string())?;
        let result = if self.delete {
            store.delete_api_key()
        } else if !self.credential.trim().is_empty() {
            store.write_api_key(self.credential.trim())
        } else {
            return Ok(config);
        };
        if let Err(error) = result {
            // A failed key update must not pair the old credential with a new endpoint.
            if let Err(restore) = previous.save(path) {
                return Err(format!("{error}。原配置恢复失败，请重新保存。{restore}"));
            }
            return Err(error.to_string());
        }
        Ok(config)
    }

    pub(super) fn mount(
        &self,
        host: View,
        viewport: AppDialogViewport,
        theme: &Theme,
        font: &mut CpuRenderer,
        saved: bool,
    ) -> View {
        let modal = &self.modal;
        let Size { width, height } = viewport.size;
        let preferred = 560.0 + 48.0;
        let probe = modal
            .geometry(viewport, DrawSize::new(preferred, 0.0))
            .expect("mounted configuration dialog");
        let inner = (probe.body.width() as f32 - 48.0).max(1.0);
        let (content, content_height) = self.form(inner, theme, font, saved);
        let (size, line) = if DESKTOP_LAYOUT {
            // Use the same 28 dp heading as the package dialog. The mixed
            // Segoe UI / YaHei paragraph can still occupy a taller slot.
            (20.0, 28.0)
        } else {
            (24.0, 32.0)
        };
        let title_style = TextFormat {
            weight: if DESKTOP_LAYOUT { 600.0 } else { 400.0 },
            ..style(size, line)
        };
        let title_height = measure_styled(font, theme, TITLE, size, Some(inner), Some(title_style))
            .height
            .max(if DESKTOP_LAYOUT { 29.0 } else { line });
        let title = text("ai-config-title", TITLE, size, ColorRole::OnSurface, true)
            .with_text_format(title_style);
        let actions = vec![
            action("ai-config-cancel", "取消", ButtonStyle::Text, 64.0),
            action("ai-config-save", "保存", ButtonStyle::Filled, 76.0),
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from(content_height),
            actions_height: if DESKTOP_LAYOUT { 32.0 } else { 48.0 },
        };
        let intrinsic = DrawSize::new(
            preferred,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let bounds = modal
            .geometry(viewport, intrinsic)
            .expect("mounted configuration dialog")
            .body;
        let dialog = AppMaterialDialog {
            semantic_title: TITLE.into(),
            ..AppMaterialDialog::default()
        };
        let child = dialog.view(
            BASE,
            Size::new(bounds.width() as f32, bounds.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        let mut route = modal.mount(
            BASE,
            host,
            child.with_pointer_barrier(),
            viewport,
            intrinsic,
        );
        if let Some(barrier) = route
            .children
            .iter_mut()
            .find(|view| view.key == "ai-config/barrier-paint")
        {
            barrier.children.push(
                View::new(
                    "ai-config-dismiss",
                    Widget::HitTarget {
                        label: "关闭".into(),
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(height),
                    ..Layout::default()
                }),
            );
        }
        route
    }

    fn form(&self, width: f32, theme: &Theme, font: &mut CpuRenderer, saved: bool) -> (View, f32) {
        let field_height = crate::game_launcher_layout::FIELD_HEIGHT;
        let field = |key: &str, label: &str, value: &str, hint: &str, icon| {
            crate::game_launcher_layout::text_field(
                key,
                label,
                value,
                hint,
                Some(icon),
                width,
                true,
            )
        };
        let credential_label = if saved {
            "API 密钥（留空保持现有密钥）"
        } else {
            "API 密钥"
        };
        let mut rows = vec![
            field(
                "ai-config-endpoint",
                "OpenAI 兼容 API 地址",
                &self.draft.endpoint,
                "https://api.example.com",
                MaterialIcon::Link,
            ),
            vertical_spacer("ai-config-endpoint-gap", 14.0),
            field(
                "ai-config-model",
                "模型",
                &self.draft.model,
                "deepseek-chat",
                MaterialIcon::PsychologyOutlined,
            ),
            vertical_spacer("ai-config-model-gap", 14.0),
            field(
                "ai-config-credential",
                credential_label,
                &self.credential,
                "",
                MaterialIcon::KeyOutlined,
            )
            .with_obscured_input()
            .disabled(self.delete),
            vertical_spacer("ai-config-credential-gap", 14.0),
        ];
        let mut total = 3.0 * (field_height + 14.0);
        let body = if DESKTOP_LAYOUT {
            style(13.0, 18.0)
        } else {
            style(14.0, 20.0)
        };
        let size = if DESKTOP_LAYOUT { 13.0 } else { 14.0 };
        let display = format!("{:.1}", self.draft.temperature);
        let label_width = measure_styled(font, theme, "创造性", size, None, Some(body)).width;
        let value_width = measure_styled(font, theme, &display, size, None, Some(body)).width;
        let mut slider = AppSlider::new(self.draft.temperature);
        slider.configure_flutter_design(DESKTOP_LAYOUT, theme.config.text_scale);
        slider.divisions = Some(10);
        slider.semantic_label = Some("创造性".into());
        slider.semantic_value_override = Some(display.clone());
        let mut track = slider.view_with_display("ai-config-temperature.slider", &display);
        let height = track
            .layout
            .height
            .expect("AppSlider supplies its track height");
        track.layout.grow = 1.0;
        rows.push(
            View::group(
                "ai-config-temperature",
                [
                    text(
                        "ai-config-temperature-label",
                        "创造性",
                        size,
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_text_format(body)
                    .with_layout(Layout {
                        width: Some(label_width),
                        ..Layout::default()
                    }),
                    track,
                    text(
                        "ai-config-temperature-value",
                        &display,
                        size,
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_text_format(body)
                    .with_layout(Layout {
                        width: Some(value_width),
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            }),
        );
        total += height;
        if saved {
            let height = if DESKTOP_LAYOUT { 40.0 } else { 56.0 };
            rows.push(
                View::new(
                    "ai-config-credential-delete",
                    Widget::Checkbox {
                        label: "删除已保存的 API 密钥".into(),
                        checked: self.delete,
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(height),
                    ..Layout::default()
                }),
            );
            total += height;
        }
        let mut paragraph = |key: &str, value: &str, color| {
            let height = measure_styled(font, theme, value, size, Some(width), Some(body)).height;
            rows.push(vertical_spacer(format!("{key}.gap"), 4.0));
            rows.push(
                text(key, value, size, color, false)
                    .with_text_format(body)
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(height),
                        ..Layout::default()
                    }),
            );
            total += height + 4.0;
        };
        if let Some(error) = self.error.as_deref() {
            paragraph("ai-config-error", error, ColorRole::Error);
        }
        paragraph("ai-config-credential-hint", NOTE, ColorRole::OnSurface);
        let form = View::group("ai-config-form", rows).with_layout(Layout {
            width: Some(width),
            height: Some(total),
            stretch_children: true,
            ..Layout::default()
        });
        (form, total)
    }
}

fn style(size: f32, line: f32) -> TextFormat {
    TextFormat {
        font_size: Some(size),
        weight: 400.0,
        line_height: Some(line / size),
        letter_spacing: if !DESKTOP_LAYOUT && size == 14.0 {
            0.25
        } else {
            0.0
        },
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn action(key: &str, label: &str, style: ButtonStyle, width: f32) -> AppDialogAction {
    let width = if DESKTOP_LAYOUT {
        label.chars().count() as f32 * 13.0
            + if matches!(style, ButtonStyle::Filled) {
                24.0
            } else {
                20.0
            }
    } else {
        width
    };
    let mut view = if DESKTOP_LAYOUT {
        MaterialButton::new(key, label, style).view()
    } else {
        AppExpressiveButton::new(label, style)
            .size(AppButtonSize::Small)
            .view(key)
    };
    view.layout.width = Some(width);
    AppDialogAction { view, width }
}
