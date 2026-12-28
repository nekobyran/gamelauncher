//! Must You composition for the Flutter `ResourceSearchSettingsPage`.
//!
//! The outer page, tabs, section surfaces, buttons, input fields, slider and
//! restore dialog come from Must You. This file only maps source content and
//! controlled values; persistence remains in `resource_settings`.

use std::time::Duration;

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::HitTargetStyle,
    },
    flutterdesign::{
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, AppSlider, DialogChildMetrics,
            DialogPresentation, show_app_material_dialog_with_motion,
        },
        layouts::AppCategoryBar,
        settings::{
            AppSettingsCategory, AppSettingsEvent, AppSettingsKeyedCategory, AppSettingsPage,
            AppSettingsPageViewOptions, AppSettingsSection,
        },
    },
    material::{Theme, measure_styled},
    render::{CpuRenderer, Size as DrawSize},
};

use crate::game_launcher_layout::{MaterialButton, MaterialIconButton};
use crate::resource_settings::{
    CHARLOTTE_CLEAR_KEY, CHARLOTTE_KEY_KEY, CHARLOTTE_SHOW_KEY, CHARLOTTE_URL_KEY, CONCURRENCY_KEY,
    JIULI_CLEAR_KEY, JIULI_KEY_KEY, JIULI_SHOW_KEY, JIULI_URL_KEY, MAX_MAX_PARALLEL,
    MIN_MAX_PARALLEL, RELOAD_KEY, RELOAD_TOUCHGAL_KEY, ResourceSettingsController,
    TOUCHGAL_CLEAR_KEY, TOUCHGAL_OPEN_KEY, TOUCHGAL_SHOW_KEY, TOUCHGAL_TOKEN_KEY,
};

const PAGE: &str = "gamelauncher.resource-search";
const DIALOG: &str = "gamelauncher.resource-search.restore";
const DIALOG_CANCEL: &str = "gamelauncher.resource-search.restore/cancel";
const DIALOG_CONFIRM: &str = "gamelauncher.resource-search.restore/confirm";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceUiOutcome {
    Unchanged,
    Changed,
    Back,
}

pub struct ResourceSettingsUi {
    page: AppSettingsPage,
    dialog: Option<AppMaterialDialogModal>,
    page_animating: bool,
}

impl ResourceSettingsUi {
    pub fn new() -> Self {
        let empty = |key: &str, label: &str| {
            AppSettingsKeyedCategory::new(
                key,
                AppSettingsCategory {
                    label: label.into(),
                    sections: Vec::new(),
                },
            )
        };
        let mut page = AppSettingsPage::new_keyed(
            PAGE,
            vec![
                empty("performance", "搜索性能"),
                empty("authorization", "站点授权"),
            ],
            0,
        );
        page.title = "资源搜索".into();
        page.subtitle = Some("搜索并发与站点授权".into());
        Self {
            page,
            dialog: None,
            page_animating: false,
        }
    }

    pub fn update(
        &mut self,
        command: &Command,
        business: &mut ResourceSettingsController,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> ResourceUiOutcome {
        if self.dialog.is_some() {
            return self.update_dialog(command, business);
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == &self.page.header_back_key())
        {
            return ResourceUiOutcome::Back;
        }
        match self.page.handle_controlled(command) {
            Some(AppSettingsEvent::SelectCategory(index)) => {
                if self.page.set_selected(index, reduce_motion) {
                    self.page_animating = !reduce_motion;
                }
                ResourceUiOutcome::Changed
            }
            Some(AppSettingsEvent::Save) => {
                business.save();
                ResourceUiOutcome::Changed
            }
            Some(AppSettingsEvent::RequestRestoreConfirmation) => {
                let mut modal = show_app_material_dialog_with_motion(
                    crate::game_launcher_layout::DIALOG_PRESENTATION,
                    reduce_motion,
                    Some(self.page.restore_key()),
                    dialog_motion,
                );
                modal.apply_app_barrier(false);
                self.dialog = Some(modal);
                ResourceUiOutcome::Changed
            }
            Some(AppSettingsEvent::RestoreDefaults) | None => {
                if business.apply(command) {
                    ResourceUiOutcome::Changed
                } else {
                    ResourceUiOutcome::Unchanged
                }
            }
        }
    }

    fn update_dialog(
        &mut self,
        command: &Command,
        business: &mut ResourceSettingsController,
    ) -> ResourceUiOutcome {
        let background = matches!(command, Command::Back);
        if background || matches!(command, Command::Click { key } if key == DIALOG_CANCEL) {
            self.page.confirm_restore(false);
            self.dismiss_dialog(background);
            return ResourceUiOutcome::Changed;
        }
        if matches!(command, Command::Click { key } if key == DIALOG_CONFIRM) {
            if self.page.confirm_restore(true) == Some(AppSettingsEvent::RestoreDefaults) {
                business.restore_defaults_draft();
            }
            self.dismiss_dialog(false);
            return ResourceUiOutcome::Changed;
        }
        ResourceUiOutcome::Unchanged
    }

    fn dismiss_dialog(&mut self, system_back: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let events = if system_back {
            dialog.system_back()
        } else {
            dialog.dismiss()
        };
        if events.contains(&AppMaterialModalEvent::Closed) {
            self.dialog = None;
        }
    }

    /// Advance the controlled category transition and the restore dialog from
    /// the platform frame loop. Returns whether either still needs frames.
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        self.page_animating = self.page.advance(elapsed, reduce_motion);
        let mut dialog_closed = false;
        if let Some(dialog) = &mut self.dialog {
            dialog.reduce_motion = reduce_motion;
            dialog_closed = dialog
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if dialog_closed {
            self.dialog = None;
        }
        self.is_animating()
    }

    pub fn is_animating(&self) -> bool {
        self.page_animating
            || self
                .dialog
                .as_ref()
                .is_some_and(AppMaterialDialogModal::is_animating)
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn view_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        business: &ResourceSettingsController,
        reduce_motion: bool,
    ) -> View {
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let authorization_width = (width - if desktop { 56.0 } else { 64.0 }).clamp(1.0, 760.0);
        let ready = business.is_ready();
        self.page.save_enabled = ready;
        self.page.restore_defaults_enabled = ready;
        self.page.set_categories(categories(
            business,
            authorization_width,
            ready,
            theme.config.text_scale,
        ));
        if reduce_motion {
            // Settle any transition left over from the standard-motion tier
            // before drawing, so reduced motion takes effect immediately.
            self.page.advance(Duration::ZERO, true);
            self.page_animating = false;
        }

        let format = AppCategoryBar::label_format(desktop);
        let label_size = AppCategoryBar::label_size(desktop);
        let mut label_height = 0.0_f32;
        let widths: Vec<f64> = self
            .page
            .categories
            .iter()
            .map(|category| {
                let measured =
                    measure_styled(font, theme, &category.label, label_size, None, Some(format));
                label_height = label_height.max(measured.height);
                f64::from(measured.width)
            })
            .collect();

        let title_format = TextFormat {
            weight: 700.0,
            line_height: Some(36.0 / 28.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_width = (width - 56.0).max(0.0);
        let title = measure_styled(
            font,
            theme,
            &self.page.title,
            28.0,
            Some(title_width),
            Some(title_format),
        );
        let subtitle_format = TextFormat {
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let subtitle = measure_styled(
            font,
            theme,
            self.page.subtitle.as_deref().unwrap_or_default(),
            14.0,
            Some(title_width),
            Some(subtitle_format),
        );
        let header_height = if desktop {
            56.0
        } else {
            16.0 + f64::from(title.height.max(36.0))
                + 4.0
                + f64::from(subtitle.height.max(20.0))
                + 18.0
        };
        let bar_height = f64::from(AppSettingsPage::category_bar_height(
            desktop,
            f64::from(label_height),
        ));
        let body_height = (f64::from(height) - header_height - bar_height).max(0.0) as f32;
        let mut options =
            AppSettingsPageViewOptions::new(rustui::core::Size::new(width, body_height), &widths);
        options.header.desktop = desktop;
        options.header.route_can_dismiss = true;
        options.header.max_height = None;
        options.max_label_height = f64::from(label_height);
        options.reduce_motion = reduce_motion;
        let page = self.page.view_measured_with_logical_width(
            &options,
            Default::default(),
            f64::from(width),
        );
        View::new(
            "resource-search.surface",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
        .with_children([page])
    }

    pub fn mount_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(rustui::core::Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(360.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = Some((probe.body.width() - 48.0).max(0.0) as f32);
        let title_format = TextFormat {
            weight: 600.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let body_format = TextFormat {
            weight: 400.0,
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_height = measure_styled(
            font,
            theme,
            AppSettingsPage::RESTORE_TITLE,
            20.0,
            content_width,
            Some(title_format),
        )
        .height
        .max(28.0);
        let body_height = measure_styled(
            font,
            theme,
            AppSettingsPage::RESTORE_EXPLANATION,
            13.0,
            content_width,
            Some(body_format),
        )
        .height
        .max(18.0);
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from(body_height),
            actions_height: 32.0,
        };
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            measure_styled(font, theme, caption, 13.0, None, Some(format)).width + 20.0
        };
        let cancel_width = action_width("取消", font);
        let restore_width = action_width("恢复默认", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(DIALOG_CANCEL, "取消", ColorRole::Primary, cancel_width),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(DIALOG_CONFIRM, "恢复默认", ColorRole::Error, restore_width),
                width: restore_width,
            },
        ];
        let intrinsic = DrawSize::new(
            360.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body_size =
            rustui::core::Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        let dialog = AppMaterialDialog {
            semantic_title: AppSettingsPage::RESTORE_TITLE.into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            &format!("{DIALOG}.title"),
            AppSettingsPage::RESTORE_TITLE,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(title_format);
        let explanation = text(
            &format!("{DIALOG}.explanation"),
            AppSettingsPage::RESTORE_EXPLANATION,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let child = dialog.view(
            DIALOG,
            body_size,
            metrics,
            None,
            title,
            explanation,
            actions,
        );
        modal.mount_at_width(DIALOG, host, child, viewport, intrinsic, f64::from(width))
    }
}

fn categories(
    business: &ResourceSettingsController,
    row_width: f32,
    ready: bool,
    text_scale: f32,
) -> Vec<AppSettingsKeyedCategory> {
    let parallel = business.parallel();
    // AppSettingsSection already provides the platform insets, row gap and width.
    let mut performance = Vec::new();
    if let Some(status) = business.status() {
        performance.push(performance_text(
            "resource-search-concurrency-status",
            status,
        ));
    }
    if !ready {
        performance.push(link_button(RELOAD_KEY, "重新读取", MaterialIcon::Refresh));
    }
    performance.extend([
        performance_text(
            "resource-search-parallel-text",
            &format!("同时查询 {parallel} 个来源"),
        ),
        concurrency_slider(parallel, ready, text_scale),
        performance_text(
            "resource-search-concurrency-note",
            "默认 32，保存后用于新搜索。提高并发可同时查询更多来源。",
        ),
    ]);

    let mut touchgal = status_rows(business, row_width, "touchgal", RELOAD_TOUCHGAL_KEY);
    touchgal.push(secret_field(
        business,
        row_width,
        SecretField {
            caption: "开发者令牌",
            input_key: TOUCHGAL_TOKEN_KEY,
            show_key: TOUCHGAL_SHOW_KEY,
            clear_key: TOUCHGAL_CLEAR_KEY,
            helper: business.touchgal_helper(),
            shown: business.shows_touchgal(),
        },
    ));
    touchgal.push(row(
        "resource-search.open-touchgal",
        row_width,
        vec![link_button(
            TOUCHGAL_OPEN_KEY,
            "打开 TouchGal 开发者平台",
            MaterialIcon::OpenInBrowser,
        )],
    ));

    let charlotte = vec![
        url_field(
            row_width,
            CHARLOTTE_URL_KEY,
            "站点地址",
            business.charlotte_url(),
            "https://你的站点地址",
            ready,
        ),
        secret_field(
            business,
            row_width,
            SecretField {
                caption: "搜索密钥",
                input_key: CHARLOTTE_KEY_KEY,
                show_key: CHARLOTTE_SHOW_KEY,
                clear_key: CHARLOTTE_CLEAR_KEY,
                helper: business.charlotte_key_helper(),
                shown: business.shows_charlotte_key(),
            },
        ),
        row(
            "resource-search.charlotte-note",
            row_width,
            vec![supporting(
                "resource-search-charlotte-note",
                "填写你使用的 Charlotte 站点地址与该站点提供的搜索密钥。",
            )],
        ),
    ];

    let jiuliacg = vec![
        url_field(
            row_width,
            JIULI_URL_KEY,
            "站点地址",
            business.jiuliacg_url(),
            "https://你的玖黎站点",
            ready,
        ),
        secret_field(
            business,
            row_width,
            SecretField {
                caption: "搜索密钥",
                input_key: JIULI_KEY_KEY,
                show_key: JIULI_SHOW_KEY,
                clear_key: JIULI_CLEAR_KEY,
                helper: business.jiuliacg_key_helper(),
                shown: business.shows_jiuliacg_key(),
            },
        ),
        row(
            "resource-search.jiuliacg-note",
            row_width,
            vec![supporting(
                "resource-search-jiuliacg-note",
                "填写你使用的玖黎ACG站点地址与该站点提供的专用搜索密钥。",
            )],
        ),
    ];

    vec![
        AppSettingsKeyedCategory::new(
            "performance",
            AppSettingsCategory {
                label: "搜索性能".into(),
                sections: vec![AppSettingsSection::new("资源搜索并发", performance)],
            },
        ),
        AppSettingsKeyedCategory::new(
            "authorization",
            AppSettingsCategory {
                label: "站点授权".into(),
                sections: vec![
                    AppSettingsSection::new("TouchGal", touchgal),
                    AppSettingsSection::new("Charlotte", charlotte),
                    AppSettingsSection::new("玖黎ACG", jiuliacg),
                ],
            },
        ),
    ]
}

fn performance_text(key: &str, value: &str) -> View {
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    let (size, line) = if desktop {
        rustui::flutterdesign::theme::AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    text(key, value, size, ColorRole::OnSurface, false).with_text_format(TextFormat {
        line_height: Some(line / size),
        letter_spacing: if desktop { 0.0 } else { 0.25 },
        platform_even_leading: true,
        ..TextFormat::default()
    })
}

fn concurrency_slider(parallel: usize, ready: bool, text_scale: f32) -> View {
    let mut slider = AppSlider::new(parallel as f64);
    slider.min = MIN_MAX_PARALLEL as f64;
    slider.max = MAX_MAX_PARALLEL as f64;
    slider.divisions = Some((MAX_MAX_PARALLEL - MIN_MAX_PARALLEL) as u32);
    slider.enabled = ready;
    slider.configure_flutter_design(crate::game_launcher_layout::DESKTOP_LAYOUT, text_scale);
    slider.semantic_value_override = Some(format!("{parallel} 个来源"));
    slider.view_with_display(CONCURRENCY_KEY, parallel.to_string())
}

struct SecretField<'a> {
    caption: &'a str,
    input_key: &'a str,
    show_key: &'a str,
    clear_key: &'a str,
    helper: String,
    shown: bool,
}

fn secret_field(
    business: &ResourceSettingsController,
    row_width: f32,
    field: SecretField<'_>,
) -> View {
    let ready = business.is_ready();
    let eye = if field.shown {
        MaterialIcon::VisibilityOffOutlined
    } else {
        MaterialIcon::VisibilityOutlined
    };
    row(
        &format!("{}.row", field.input_key),
        row_width,
        vec![
            View::group(
                format!("{}.field-row", field.input_key),
                [
                    View::new(
                        field.input_key,
                        Widget::Input {
                            label: field.caption.into(),
                            value: business.secret_field_view(field.input_key),
                            hint: String::new(),
                            multiline: false,
                        },
                    )
                    .disabled(!ready)
                    .with_layout(Layout {
                        height: Some(48.0),
                        grow: 1.0,
                        ..Layout::default()
                    }),
                    MaterialIconButton::new(
                        field.show_key,
                        if field.shown { "隐藏" } else { "显示" },
                        eye,
                    )
                    .view(),
                    MaterialIconButton::new(field.clear_key, "清除", MaterialIcon::Clear)
                        .disabled(!ready)
                        .view(),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(row_width - 32.0),
                ..Layout::default()
            }),
            supporting(&format!("{}.helper", field.input_key), &field.helper),
        ],
    )
}

fn url_field(row_width: f32, key: &str, label: &str, value: &str, hint: &str, ready: bool) -> View {
    row(
        &format!("{key}.row"),
        row_width,
        vec![
            View::new(
                key,
                Widget::Input {
                    label: label.into(),
                    value: value.into(),
                    hint: hint.into(),
                    multiline: false,
                },
            )
            .disabled(!ready)
            .with_layout(Layout {
                height: Some(56.0),
                ..Layout::default()
            }),
        ],
    )
}

fn status_rows(
    business: &ResourceSettingsController,
    row_width: f32,
    namespace: &str,
    reload_key: &str,
) -> Vec<View> {
    let mut rows = Vec::new();
    if let Some(status) = business.status() {
        rows.push(row(
            &format!("resource-search.{namespace}.status-row"),
            row_width,
            vec![text(
                &format!("resource-search-{namespace}-status"),
                status,
                14.0,
                ColorRole::OnSurface,
                false,
            )],
        ));
    }
    if !business.is_ready() {
        rows.push(row(
            &format!("resource-search.{namespace}.reload-row"),
            row_width,
            vec![link_button(reload_key, "重新读取", MaterialIcon::Refresh)],
        ));
    }
    rows
}

fn row(key: &str, width: f32, children: Vec<View>) -> View {
    View::group(key, children).with_layout(Layout {
        width: Some(width),
        padding: 16.0,
        gap: 8.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn supporting(key: &str, value: &str) -> View {
    text(key, value, 12.0, ColorRole::OnSurfaceVariant, false)
}

fn link_button(key: &str, label: &str, icon: MaterialIcon) -> View {
    MaterialButton::new(key, label, ButtonStyle::Text)
        .icon(icon)
        .view()
}

fn text(key: &str, value: &str, size: f32, color: ColorRole, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading,
        },
    )
}

fn dialog_action(key: &str, caption: &str, color: ColorRole, width: f32) -> View {
    let label = View::new(
        format!("{key}.label"),
        Widget::Text {
            text: caption.into(),
            size: 13.0,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(18.0 / 13.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_semantics_excluded();
    let margin = |side: &str| {
        View::group(format!("{key}.{side}"), []).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
    };
    View::new(
        key,
        Widget::HitTarget {
            label: caption.into(),
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(32.0),
        ..Layout::default()
    })
    .with_hit_target_style(
        HitTargetStyle::new(color, 16.0, 0.08, 0.10, 0.10).with_keyboard_focus_only(),
    )
    .with_children([margin("start"), label, margin("end")])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_settings::{CHARLOTTE_URL_KEY as URL_KEY, ResourceSettingsController};
    use rustui::{
        core::{Size, UiTree},
        material::{Density, ThemeConfig},
    };
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn isolated_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("test clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-resource-settings-ui-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create isolated UI settings root");
        root
    }

    fn layout_view(
        view: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> UiTree {
        let mut tree = UiTree::default();
        tree.reconcile(view)
            .expect("settings view has unique valid keys");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("settings view lays out inside the destination viewport");
        tree
    }

    #[test]
    fn must_you_page_shell_binds_source_fields_save_and_restore_confirmation() {
        let root = isolated_root();
        let mut business = ResourceSettingsController::new(root.clone());
        let mut ui = ResourceSettingsUi::new();
        let theme = Theme::new(ThemeConfig {
            dark: false,
            density: Density::Standard,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let width = 1036.0;
        let height = 820.0;

        let view = ui.view_page(width, height, &theme, &mut font, &business, false);
        let tree = layout_view(view, width, height, &theme, &mut font);
        let snapshot = tree.snapshot(1);
        for key in [
            "gamelauncher.resource-search-header.title",
            "gamelauncher.resource-search-header.subtitle",
            "resource-search-parallel-text",
            CONCURRENCY_KEY,
            ui.page.save_key().as_str(),
            ui.page.restore_key().as_str(),
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing composed component {key}"
            );
        }
        let slider = snapshot
            .nodes
            .iter()
            .find(|node| node.key == CONCURRENCY_KEY)
            .expect("concurrency slider");
        assert!(matches!(
            &slider.widget,
            Widget::Slider { min, max, step, .. }
                if (*min - 1.0).abs() < f32::EPSILON
                    && (*max - 64.0).abs() < f32::EPSILON
                    && (*step - 1.0).abs() < f32::EPSILON
        ));
        let visual = slider
            .slider_visual
            .as_deref()
            .expect("AppSlider supplies the shared Flutter slider visual");
        assert_eq!(visual.divisions, Some(63));
        assert_eq!(visual.display, "32");
        assert_eq!(slider.semantic_value.as_deref(), Some("32 个来源"));

        assert_eq!(
            ui.update(
                &Command::ChangeNumber {
                    key: CONCURRENCY_KEY.into(),
                    value: 64.0,
                },
                &mut business,
                false,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert_eq!(business.parallel(), 64);

        assert!(business.apply(&Command::ChangeText {
            key: URL_KEY.into(),
            value: "https://charlotte.example".into(),
        }));
        assert_eq!(
            ui.update(
                &Command::Click {
                    key: ui.page.save_key(),
                },
                &mut business,
                false,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert_eq!(business.status(), Some("已保存，下次搜索将使用新的配置"));

        let authorization_tab = ui.page.category_tab_key(1);
        assert_eq!(
            ui.update(
                &Command::Click {
                    key: authorization_tab
                },
                &mut business,
                false,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert_eq!(ui.page.selected_key(), "authorization");
        let view = ui.view_page(width, height, &theme, &mut font, &business, false);
        let tree = layout_view(view, width, height, &theme, &mut font);
        let snapshot = tree.snapshot(2);
        for key in [
            CHARLOTTE_URL_KEY,
            JIULI_URL_KEY,
            TOUCHGAL_TOKEN_KEY,
            CHARLOTTE_KEY_KEY,
            JIULI_KEY_KEY,
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing authorization component {key}"
            );
        }
        for title in ["TouchGal", "Charlotte", "玖黎ACG"] {
            assert!(snapshot.nodes.iter().any(|node| {
                matches!(&node.widget, Widget::Text { text, heading: true, .. } if text == title)
            }));
        }

        assert_eq!(
            ui.update(
                &Command::Click {
                    key: ui.page.restore_key(),
                },
                &mut business,
                false,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(ui.has_dialog());
        assert_eq!(business.parallel(), 64);
        let view = ui.view_page(width, height, &theme, &mut font, &business, false);
        let view = ui.mount_dialog(view, width, height, &theme, &mut font);
        let tree = layout_view(view, width, height, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CANCEL));
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CONFIRM));
        assert!(snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == AppSettingsPage::RESTORE_TITLE)
        }));

        assert_eq!(
            ui.update(
                &Command::Click {
                    key: DIALOG_CONFIRM.into(),
                },
                &mut business,
                false,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(ui.has_dialog(), "the confirmed route keeps its exit frame");
        assert_eq!(business.parallel(), 32);
        assert_eq!(business.status(), Some("保存后将清除这些站点配置"));
        assert!(business.charlotte_url().is_empty());
        let mut exit_frames = 0;
        while ui.has_dialog() {
            ui.advance(Duration::from_millis(50), false);
            exit_frames += 1;
            assert!(exit_frames < 50, "restore confirmation must finish exiting");
        }

        drop(tree);
        drop(ui);
        drop(business);
        std::fs::remove_dir_all(root).expect("remove isolated UI test root");
    }

    #[test]
    fn standard_motion_drives_category_and_restore_dialog_then_settles() {
        let root = isolated_root();
        let mut business = ResourceSettingsController::new(root.clone());
        let mut ui = ResourceSettingsUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let width = 1036.0;
        let height = 820.0;

        let _ = ui.view_page(width, height, &theme, &mut font, &business, false);
        assert!(!ui.is_animating());
        let authorization_tab = Command::Click {
            key: ui.page.category_tab_key(1),
        };
        assert_eq!(
            ui.update(
                &authorization_tab,
                &mut business,
                false,
                AppMaterialDialogMotion::MaterialReference,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(
            ui.is_animating(),
            "standard motion keeps category transitions frame-driven"
        );
        assert!(ui.advance(Duration::from_millis(16), false));
        let mut page_frames = 1;
        while ui.is_animating() {
            ui.advance(Duration::from_millis(32), false);
            page_frames += 1;
            assert!(page_frames < 200, "category transition must finish");
        }
        assert!(!ui.advance(Duration::from_millis(16), false));

        let restore = Command::Click {
            key: ui.page.restore_key(),
        };
        assert_eq!(
            ui.update(
                &restore,
                &mut business,
                false,
                AppMaterialDialogMotion::MaterialReference,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(ui.has_dialog());
        assert!(
            ui.is_animating(),
            "standard motion opens the dialog over frames"
        );
        let modal = ui.dialog.as_ref().expect("restore dialog route");
        assert_eq!(
            modal.route.motion,
            AppMaterialDialogMotion::MaterialReference
        );
        assert!(!modal.reduce_motion);
        assert!(ui.advance(Duration::from_millis(16), false));
        let mut dialog_frames = 1;
        while ui.is_animating() {
            ui.advance(Duration::from_millis(50), false);
            dialog_frames += 1;
            assert!(dialog_frames < 100, "dialog open must finish");
        }
        assert!(!ui.advance(Duration::from_millis(16), false));

        let view = ui.view_page(width, height, &theme, &mut font, &business, false);
        let view = ui.mount_dialog(view, width, height, &theme, &mut font);
        let tree = layout_view(view, width, height, &theme, &mut font);
        let snapshot = tree.snapshot(4);
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CANCEL));
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CONFIRM));

        drop(tree);
        drop(ui);
        drop(business);
        std::fs::remove_dir_all(root).expect("remove isolated UI test root");
    }

    #[test]
    fn reduced_motion_snaps_category_and_dialog_without_follow_up_frames() {
        let root = isolated_root();
        let mut business = ResourceSettingsController::new(root.clone());
        let mut ui = ResourceSettingsUi::new();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let width = 1036.0;
        let height = 820.0;

        let _ = ui.view_page(width, height, &theme, &mut font, &business, true);
        let authorization_tab = Command::Click {
            key: ui.page.category_tab_key(1),
        };
        assert_eq!(
            ui.update(
                &authorization_tab,
                &mut business,
                true,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(!ui.is_animating(), "reduced motion snaps category change");
        assert!(!ui.advance(Duration::from_millis(16), true));

        let restore = Command::Click {
            key: ui.page.restore_key(),
        };
        assert_eq!(
            ui.update(
                &restore,
                &mut business,
                true,
                AppMaterialDialogMotion::Spatial,
            ),
            ResourceUiOutcome::Changed
        );
        assert!(ui.has_dialog());
        assert!(
            !ui.is_animating(),
            "reduced motion starts the dialog fully open"
        );
        let modal = ui.dialog.as_ref().expect("restore dialog route");
        assert!(modal.reduce_motion);
        assert_eq!(modal.route.motion, AppMaterialDialogMotion::Spatial);
        assert!(!ui.advance(Duration::from_millis(16), true));

        let view = ui.view_page(width, height, &theme, &mut font, &business, true);
        let view = ui.mount_dialog(view, width, height, &theme, &mut font);
        let tree = layout_view(view, width, height, &theme, &mut font);
        let snapshot = tree.snapshot(5);
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CANCEL));
        assert!(snapshot.nodes.iter().any(|node| node.key == DIALOG_CONFIRM));

        drop(tree);
        drop(ui);
        drop(business);
        std::fs::remove_dir_all(root).expect("remove isolated UI test root");
    }
}
