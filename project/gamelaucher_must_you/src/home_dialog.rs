//! Dialog layouts for library entries, scans and confirmations.
use super::*;

impl HomeUi {
    pub(super) fn mount_material_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        state: &AppState,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport {
            safe_top: self.system_insets.top as f32,
            safe_bottom: self.system_insets.bottom as f32,
            safe_left: self.system_insets.left as f32,
            safe_right: self.system_insets.right as f32,
            ..AppDialogViewport::new(rustui::core::Size::new(width, height))
        };
        let desired_width = if matches!(self.dialog_kind, DialogKind::Scan { .. }) {
            560.0
        } else if matches!(self.dialog_kind, DialogKind::Add) {
            520.0
        } else {
            420.0
        };
        let Some(probe) = modal.geometry_at_width(
            viewport,
            DrawSize::new(desired_width, 0.0),
            f64::from(width),
        ) else {
            return host;
        };
        let dialog_inner = (probe.body.width() - 48.0).max(1.0) as f32;
        let content_width = Some(dialog_inner);
        let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
        let (title_size, title_line) = if desktop { (20.0, 28.0) } else { (24.0, 32.0) };
        let title_format = TextFormat {
            weight: if desktop { 600.0 } else { 400.0 },
            line_height: Some(title_line / title_size),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let body_format = TextFormat {
            weight: 400.0,
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let delete_format = TextFormat {
            weight: 400.0,
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let (title_text, dialog_key, cancel_key, confirm_key, confirm_label, confirm_color) =
            match &self.dialog_kind {
                DialogKind::Add => (
                    "确认游戏信息",
                    EDIT_DIALOG,
                    EDIT_CANCEL,
                    EDIT_CONFIRM,
                    "添加".to_owned(),
                    ColorRole::Primary,
                ),
                DialogKind::Rename { .. } => (
                    "重命名游戏",
                    RENAME_DIALOG,
                    RENAME_CANCEL,
                    RENAME_CONFIRM,
                    "保存".to_owned(),
                    ColorRole::Primary,
                ),
                DialogKind::Delete { .. } => (
                    "从游戏库删除？",
                    DELETE_DIALOG,
                    DELETE_CANCEL,
                    DELETE_CONFIRM,
                    "删除".to_owned(),
                    ColorRole::Error,
                ),
                DialogKind::Scan { selected, .. } => {
                    let count = selected.iter().filter(|value| **value).count();
                    (
                        "发现尚未加入的游戏",
                        SCAN_DIALOG,
                        SCAN_CANCEL,
                        SCAN_CONFIRM,
                        format!("加入 {count} 个游戏"),
                        ColorRole::Primary,
                    )
                }
            };
        let title_height = measure_styled(
            font,
            theme,
            title_text,
            title_size,
            content_width,
            Some(title_format),
        )
        .height
        .max(title_line);
        let dialog_error = match &self.dialog_kind {
            DialogKind::Add => self.edit_error.as_deref(),
            _ => None,
        };
        let error_height = dialog_error
            .map(|error| {
                measure_styled(font, theme, error, 12.0, content_width, Some(body_format))
                    .height
                    .max(18.0)
            })
            .unwrap_or(0.0);
        let delete_message = match &self.dialog_kind {
            DialogKind::Delete { path } => state
                .games
                .iter()
                .find(|game| game.path == *path)
                .map(|game| {
                    format!(
                        "将移除“{}”的游戏库条目，不会删除游戏文件。",
                        game.display_title()
                    )
                })
                .unwrap_or_else(|| "将从游戏库移除此条目，不会删除游戏文件。".into()),
            _ => String::new(),
        };
        let delete_height = if matches!(self.dialog_kind, DialogKind::Delete { .. }) {
            measure_styled(
                font,
                theme,
                &delete_message,
                14.0,
                content_width,
                Some(delete_format),
            )
            .height
            .max(20.0)
        } else {
            0.0
        };
        let content_height = match &self.dialog_kind {
            DialogKind::Add => {
                let selected = self.edit_launcher.as_deref();
                let cover_height = entry_cover_height(dialog_inner, theme, font, body_format);
                let mut height = 56.0 + 16.0 + cover_height + 16.0 + 20.0 + 4.0 + 48.0;
                if selected == Some("systemApplication") || selected == Some("customExecutable") {
                    height += 12.0 + 56.0;
                }
                if selected.is_some() && selected != Some("customExecutable") {
                    let note_height = measure_styled(
                        font,
                        theme,
                        ENTRY_LAUNCHER_NOTE,
                        12.0,
                        content_width,
                        Some(body_format),
                    )
                    .height
                    .max(18.0);
                    height += 8.0 + note_height;
                }
                if self.edit_error.is_some() {
                    height += 8.0 + error_height;
                }
                height
            }
            DialogKind::Rename { .. } => 56.0,
            DialogKind::Delete { .. } => delete_height,
            DialogKind::Scan { candidates, .. } => 48.0 + 8.0 + scan_list_height(candidates.len()),
        };
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from(content_height),
            actions_height: 48.0,
        };
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            (measure_styled(font, theme, caption, 14.0, None, Some(format)).width + 48.0).max(64.0)
        };
        let cancel_width = action_width("取消", font);
        let confirm_width = action_width(&confirm_label, font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(cancel_key, "取消", ColorRole::Primary, cancel_width),
                width: cancel_width,
            },
            AppDialogAction {
                view: if matches!(self.dialog_kind, DialogKind::Add) {
                    AppExpressiveButton::new(&confirm_label, ButtonStyle::Filled)
                        .icon(MaterialIcon::Add)
                        .width(confirm_width)
                        .view(confirm_key)
                } else {
                    dialog_action(confirm_key, &confirm_label, confirm_color, confirm_width)
                },
                width: confirm_width,
            },
        ];
        let intrinsic = DrawSize::new(
            desired_width,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body_size = Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        let dialog = AppMaterialDialog {
            semantic_title: title_text.into(),
            ..AppMaterialDialog::default()
        };
        let title = View::new(
            format!("{dialog_key}.title"),
            Widget::Text {
                text: title_text.into(),
                size: title_size,
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
        .with_text_format(title_format);
        // The modal already reserves a 24dp inset on both sides of the slot.
        let inner_width = (body_size.width - 48.0).max(1.0);
        let content = match &self.dialog_kind {
            DialogKind::Add => {
                let width = inner_width;
                let mut nodes = Vec::new();
                nodes.push(
                    View::new(
                        EDIT_TITLE_INPUT,
                        Widget::Input {
                            label: "名称".into(),
                            value: self.edit_title.clone(),
                            hint: String::new(),
                            multiline: false,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(56.0),
                        ..Layout::default()
                    }),
                );
                nodes.push(fixed_gap(format!("{EDIT_DIALOG}.gap-cover"), width, 16.0));
                nodes.push(entry_cover_row(self, width, theme, font, body_format));
                nodes.push(fixed_gap(
                    format!("{EDIT_DIALOG}.gap-launcher"),
                    width,
                    16.0,
                ));
                let launcher_label = View::new(
                    format!("{EDIT_DIALOG}.launcher-label"),
                    Widget::Text {
                        text: "启动方式".into(),
                        size: 12.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    width: Some(width),
                    height: Some(20.0),
                    ..Layout::default()
                });
                nodes.push(launcher_label);
                nodes.push(fixed_gap(format!("{EDIT_DIALOG}.gap-dropdown"), width, 4.0));
                let trigger = {
                    let mut options = DropdownUiOptions::new(
                        ENTRY_LAUNCHER,
                        Rect::new(0.0, 0.0, f64::from(width), 48.0),
                        self.viewport,
                    );
                    options.item_ids = &self.launcher_item_ids;
                    options.text_format = Some(entry_dropdown_text_format());
                    let mut measure = |label: &str, mut style: TextStyle| {
                        style.size = theme.text_dp(style.size);
                        let metrics = font.measure_styled_text(label, style);
                        DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
                    };
                    self.launcher_menu.trigger_view_styled(
                        options,
                        &DropdownUiContent::default(),
                        &mut measure,
                    )
                };
                nodes.push(trigger);
                let selected = self.edit_launcher.as_deref();
                if selected == Some("customExecutable") {
                    nodes.push(fixed_gap(
                        format!("{EDIT_DIALOG}.gap-executable"),
                        width,
                        12.0,
                    ));
                    nodes.push(
                        View::new(
                            EDIT_EXECUTABLE_INPUT,
                            Widget::Input {
                                label: "可执行文件路径".into(),
                                value: self.edit_executable.clone(),
                                hint: String::new(),
                                multiline: false,
                            },
                        )
                        .with_layout(Layout {
                            width: Some(width),
                            height: Some(56.0),
                            ..Layout::default()
                        }),
                    );
                }
                if selected == Some("systemApplication") {
                    nodes.push(fixed_gap(format!("{EDIT_DIALOG}.gap-package"), width, 12.0));
                    nodes.push(
                        View::new(
                            EDIT_PACKAGE_INPUT,
                            Widget::Input {
                                label: "Android 包名".into(),
                                value: self.edit_package.clone(),
                                hint: "例如 com.example.emulator".into(),
                                multiline: false,
                            },
                        )
                        .with_layout(Layout {
                            width: Some(width),
                            height: Some(56.0),
                            ..Layout::default()
                        }),
                    );
                }
                if selected.is_some() && selected != Some("customExecutable") {
                    nodes.push(fixed_gap(format!("{EDIT_DIALOG}.gap-note"), width, 8.0));
                    nodes.push(
                        View::new(
                            format!("{EDIT_DIALOG}.note"),
                            Widget::Text {
                                text: ENTRY_LAUNCHER_NOTE.into(),
                                size: 12.0,
                                color: ColorRole::OnSurfaceVariant,
                                heading: false,
                            },
                        )
                        .with_text_format(body_format)
                        .with_layout(Layout {
                            width: Some(width),
                            ..Layout::default()
                        }),
                    );
                }
                if let Some(error) = &self.edit_error {
                    nodes.push(fixed_gap(format!("{EDIT_DIALOG}.gap-error"), width, 8.0));
                    nodes.push(
                        View::new(
                            format!("{EDIT_DIALOG}.error"),
                            Widget::Text {
                                text: error.clone(),
                                size: 12.0,
                                color: ColorRole::Error,
                                heading: false,
                            },
                        )
                        .with_text_format(body_format),
                    );
                }
                View::group(format!("{EDIT_DIALOG}.content"), nodes).with_layout(Layout {
                    width: Some(width),
                    gap: 0.0,
                    ..Layout::default()
                })
            }
            DialogKind::Rename { .. } => {
                let input = View::new(
                    RENAME_INPUT,
                    Widget::Input {
                        label: "名称".into(),
                        value: self.rename_value.clone(),
                        hint: String::new(),
                        multiline: false,
                    },
                )
                .with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(56.0),
                    ..Layout::default()
                });
                View::group(format!("{RENAME_DIALOG}.content"), [input]).with_layout(Layout {
                    width: Some(inner_width),
                    ..Layout::default()
                })
            }
            DialogKind::Delete { .. } => {
                let message = View::new(
                    format!("{DELETE_DIALOG}.content"),
                    Widget::Text {
                        text: delete_message,
                        size: 14.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_text_format(delete_format)
                .with_layout(Layout {
                    width: Some(inner_width),
                    height: Some(delete_height),
                    ..Layout::default()
                });
                View::group(format!("{DELETE_DIALOG}.body"), [message]).with_layout(Layout {
                    width: Some(inner_width),
                    ..Layout::default()
                })
            }
            DialogKind::Scan {
                candidates,
                selected,
            } => {
                let total = candidates.len();
                let count = selected.iter().filter(|value| **value).count();
                let count_label = View::new(
                    format!("{SCAN_DIALOG}.count"),
                    Widget::Text {
                        text: format!("已选择 {count} / {total}"),
                        size: 14.0,
                        color: ColorRole::OnSurface,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                });
                let header = View::group(
                    format!("{SCAN_DIALOG}.header"),
                    [
                        count_label,
                        AppExpressiveButton::new("全选", ButtonStyle::Text)
                            .disabled(count == total)
                            .view(SCAN_SELECT_ALL),
                        AppExpressiveButton::new("清空", ButtonStyle::Text)
                            .disabled(count == 0)
                            .view(SCAN_CLEAR),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    width: Some(inner_width),
                    height: Some(48.0),
                    gap: 4.0,
                    ..Layout::default()
                });
                let tiles: Vec<View> = candidates
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        let label = SettingsLabel::new(candidate.title.clone())
                            .subtitle(candidate.path.to_string_lossy().into_owned());
                        let mut layout = AppSettingsRowLayout::new(inner_width);
                        layout.text_scale = theme.text_dp(1.0);
                        AppSettingsControl::Checkbox(selected[index]).view_measured(
                            &format!("scan-candidate-{index}"), &label, layout, font,
                        )
                    })
                    .collect();
                let list = View::new("scan-candidates-scroll", Widget::Scroll)
                    .with_layout(Layout {
                        width: Some(inner_width),
                        height: Some(scan_list_height(total)),
                        gap: 0.0,
                        ..Layout::default()
                    })
                    .with_children(tiles);
                View::group(format!("{SCAN_DIALOG}.content"), [header, list]).with_layout(Layout {
                    width: Some(inner_width),
                    gap: 8.0,
                    ..Layout::default()
                })
            }
        };
        let child = dialog.view(
            dialog_key, body_size, metrics, None, title, content, actions,
        );
        modal.mount_at_width(
            dialog_key,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }
}
