//! Shared Material confirmation and translation profile dialogs.
use super::*;

impl SettingsUi {
    pub fn mount_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        match &self.dialog_kind {
            Some(SettingsDialog::Restore) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "settings.restore",
                AppSettingsPage::RESTORE_TITLE,
                RESTORE_EXPLANATION,
                &[
                    ("settings.restore.cancel", "取消", ColorRole::Primary),
                    ("settings.restore.confirm", "恢复默认", ColorRole::Error),
                ],
            ),
            Some(SettingsDialog::RestorePcEngine) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "settings.restore",
                AppSettingsPage::RESTORE_TITLE,
                PC_RESTORE_EXPLANATION,
                &[
                    ("settings.restore.cancel", "取消", ColorRole::Primary),
                    ("settings.restore.confirm", "恢复默认", ColorRole::Error),
                ],
            ),
            Some(SettingsDialog::ConfirmClearContainer) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "pc.clear",
                "清除 Wine 容器数据？",
                "将删除虚拟 C 盘、注册表及其中的存档。已配置的 Wine 引擎不会删除。",
                &[
                    ("pc.clear.cancel", "取消", ColorRole::Primary),
                    ("pc.clear.confirm", "清除", ColorRole::Error),
                ],
            ),
            Some(SettingsDialog::ChooseRestoreSource) => self.mount_message_dialog(
                host,
                width,
                height,
                theme,
                font,
                "pc.restore.source",
                "选择恢复来源",
                "ZIP 必须包含顶层 prefix/；目录必须包含 drive_c 与 Wine 注册表。",
                &[
                    ("pc.restore.cancel", "取消", ColorRole::Primary),
                    ("pc.restore.pick_directory", "选择目录", ColorRole::Primary),
                    ("pc.restore.pick_zip", "选择 ZIP", ColorRole::Primary),
                ],
            ),
            Some(SettingsDialog::ConfirmRestoreContainer { source }) => {
                let explanation = format!(
                    "来源：{source}\n\n恢复会先完整校验并写入临时目录，再事务替换当前 prefix。失败会回滚，不会覆盖工作区或容器外文件。"
                );
                self.mount_message_dialog(
                    host,
                    width,
                    height,
                    theme,
                    font,
                    "pc.restore.confirm-dialog",
                    "恢复并替换当前 Wine 容器？",
                    &explanation,
                    &[
                        ("pc.restore.cancel", "取消", ColorRole::Primary),
                        ("pc.restore.confirm", "确认恢复", ColorRole::Primary),
                    ],
                )
            }
            Some(SettingsDialog::ConfirmRemoveComponent { id }) => {
                let title = format!("移除 {}？", pc_component_label(id));
                self.mount_message_dialog(
                    host,
                    width,
                    height,
                    theme,
                    font,
                    "pc.component.remove",
                    &title,
                    "只会删除清单拥有且 SHA-256 仍一致的文件；修改过的文件会保留并报错。",
                    &[
                        ("pc.component.cancel", "取消", ColorRole::Primary),
                        ("pc.component.confirm", "移除", ColorRole::Error),
                    ],
                )
            }
            Some(SettingsDialog::EditProfile { draft }) => {
                self.mount_profile_dialog(host, width, height, theme, font, draft)
            }
            Some(SettingsDialog::DeleteProfile { name, error, .. }) => {
                self.mount_delete_dialog(host, width, height, theme, font, name, error.as_deref())
            }
            None => host,
        }
    }

    fn mount_message_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        dialog_key: &str,
        title_text: &str,
        body_text: &str,
        buttons: &[(&str, &str, ColorRole)],
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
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
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_height = measure_styled(
            font,
            theme,
            title_text,
            20.0,
            content_width,
            Some(title_format),
        )
        .height
        .max(28.0);
        let body_height = measure_styled(
            font,
            theme,
            body_text,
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
        let actions: Vec<AppDialogAction> = buttons
            .iter()
            .map(|(key, label, color)| {
                let width = action_width(label, font);
                AppDialogAction {
                    view: dialog_action(key, label, *color, width),
                    width,
                }
            })
            .collect();
        let intrinsic = DrawSize::new(
            360.0,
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
        let title = text(
            &format!("{dialog_key}.title"),
            title_text,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(title_format);
        let explanation = text(
            &format!("{dialog_key}.explanation"),
            body_text,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let child = dialog.view(
            dialog_key,
            body_size,
            metrics,
            None,
            title,
            explanation,
            actions,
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

    fn mount_profile_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        draft: &ProfileDraft,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(520.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = (probe.body.width() - 48.0).max(0.0) as f32;
        let title_format = TextFormat {
            weight: 600.0,
            line_height: Some(28.0 / 20.0),
            platform_even_leading: true,
            ..TextFormat::default()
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
        let save_width = action_width("保存", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.save",
                    "保存",
                    ColorRole::Primary,
                    save_width,
                ),
                width: save_width,
            },
        ];
        let mut fields: Vec<View> = vec![
            input(
                "translation.profile.name",
                "名称",
                &draft.name,
                "请输入名称",
                false,
            ),
            chip_choice(
                "translation.profile.provider",
                &draft.provider,
                &[
                    ("openai-compatible", "OpenAI 兼容"),
                    ("luna-http", "LunaTranslator 本地服务"),
                ],
                content_width,
                theme,
                font,
            ),
            chip_choice(
                "translation.profile.ocr",
                &draft.ocr_mode,
                &[
                    ("remote-provider", "服务端 OCR / 视觉模型"),
                    ("on-device", "本机离线 OCR"),
                ],
                content_width,
                theme,
                font,
            ),
            input(
                "translation.profile.endpoint",
                if draft.provider == "luna-http" {
                    "Luna 服务地址"
                } else {
                    "API 地址"
                },
                &draft.endpoint,
                if draft.provider == "luna-http" {
                    "http://127.0.0.1:"
                } else {
                    "https://api.example.com/v1"
                },
                false,
            ),
        ];
        if draft.provider == "openai-compatible" {
            fields.push(input(
                "translation.profile.model",
                "模型",
                &draft.model,
                "请输入模型名称",
                false,
            ));
            fields.push(
                input(
                    "translation.profile.credential",
                    "API 凭据",
                    &draft.credential,
                    if draft.credential_stored {
                        "已保存；留空保持不变"
                    } else {
                        "输入后保存"
                    },
                    false,
                )
                .with_obscured_input(),
            );
        } else {
            if draft.ocr_mode == "remote-provider" {
                fields.push(input(
                    "translation.profile.luna_ocr_id",
                    "OCR ID（可选）",
                    &draft.luna_ocr_id,
                    "",
                    false,
                ));
            }
            fields.push(input(
                "translation.profile.luna_translator_id",
                "翻译器 ID（可选）",
                &draft.luna_translator_id,
                "",
                false,
            ));
        }
        let language_row = View::group(
            "translation.profile.languages",
            [
                input(
                    "translation.profile.source_language",
                    "源语言",
                    &draft.source_language,
                    "auto",
                    false,
                )
                .with_layout(Layout {
                    grow: 1.0,
                    width: Some(0.0),
                    height: Some(56.0),
                    ..Layout::default()
                }),
                input(
                    "translation.profile.target_language",
                    "目标语言",
                    &draft.target_language,
                    "简体中文",
                    false,
                )
                .with_layout(Layout {
                    grow: 1.0,
                    width: Some(0.0),
                    height: Some(56.0),
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 12.0,
            width: Some(content_width),
            height: Some(56.0),
            ..Layout::default()
        });
        fields.push(language_row);
        if draft.provider == "openai-compatible" && draft.ocr_mode == "remote-provider" {
            fields.push(input(
                "translation.profile.system_prompt",
                "系统提示词",
                &draft.system_prompt,
                "",
                true,
            ));
        }
        if let Some(error) = &draft.error {
            let error_height =
                measure_styled(font, theme, error, 13.0, Some(content_width), None).height;
            fields.push(
                text(
                    "translation.profile.error",
                    error,
                    13.0,
                    ColorRole::Error,
                    false,
                )
                .with_layout(Layout {
                    min_height: error_height,
                    ..Layout::default()
                }),
            );
        }
        let gap = 12.0;
        let content_height = fields
            .iter()
            .map(|field| field.layout.height.unwrap_or(field.layout.min_height))
            .sum::<f32>()
            + gap * (fields.len() - 1) as f32;
        let content = View::group("translation.profile.form", fields).with_layout(Layout {
            width: Some(content_width),
            gap,
            stretch_children: true,
            ..Layout::default()
        });
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height: f64::from(content_height),
            actions_height: 32.0,
        };
        let intrinsic = DrawSize::new(
            520.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let title_text = if draft.editing {
            "编辑 API"
        } else {
            "添加 API"
        };
        let dialog = AppMaterialDialog {
            semantic_title: title_text.into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "translation.profile.title",
            title_text,
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(title_format);
        let child = dialog.view(
            "translation.profile.dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        modal.mount_at_width(
            "translation.profile.dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    fn mount_delete_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        name: &str,
        error: Option<&str>,
    ) -> View {
        let Some(modal) = self.dialog.as_ref() else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(360.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = Some((probe.body.width() - 48.0).max(0.0) as f32);
        let body_text = format!("“{name}”及其本机凭据将被删除。");
        let body_format = TextFormat {
            line_height: Some(18.0 / 13.0),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let body_height = measure_styled(
            font,
            theme,
            &body_text,
            13.0,
            content_width,
            Some(body_format),
        )
        .height
        .max(18.0);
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
        let delete_width = action_width("删除", font);
        let actions = vec![
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.confirm_cancel",
                    "取消",
                    ColorRole::Primary,
                    cancel_width,
                ),
                width: cancel_width,
            },
            AppDialogAction {
                view: dialog_action(
                    "translation.profile.confirm_delete",
                    "删除",
                    ColorRole::Error,
                    delete_width,
                ),
                width: delete_width,
            },
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: 28.0,
            content_height: f64::from(body_height) + if error.is_some() { 22.0 } else { 0.0 },
            actions_height: 32.0,
        };
        let intrinsic = DrawSize::new(
            360.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body = text(
            "translation.profile.delete-body",
            &body_text,
            13.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(body_format);
        let content = if let Some(error) = error {
            View::group(
                "translation.profile.delete-content",
                [
                    body,
                    text(
                        "translation.profile.delete-error",
                        error,
                        13.0,
                        ColorRole::Error,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                gap: 6.0,
                ..Layout::default()
            })
        } else {
            body
        };
        let dialog = AppMaterialDialog {
            semantic_title: "删除 API 配置？".into(),
            ..AppMaterialDialog::default()
        };
        let title = text(
            "translation.profile.delete-title",
            "删除 API 配置？",
            20.0,
            ColorRole::OnSurface,
            true,
        );
        let child = dialog.view(
            "translation.profile.delete-dialog",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        modal.mount_at_width(
            "translation.profile.delete-dialog",
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }
}
