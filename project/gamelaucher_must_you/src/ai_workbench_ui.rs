//! Flutter `AiWorkbenchPage` using shared FlutterDesign cards, inputs,
//! sliders, switches and action controls. Network, secret storage, staged
//! patches and apply/discard operations are delegated to `ai_workbench`.

use std::path::{Path, PathBuf};

mod config;
mod layout;
mod selector;
use crate::game_launcher_layout::DESKTOP_LAYOUT;
use selector::GameSelector;

use rustui::{
    core::{ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, View, Widget},
    flutterdesign::settings::{AppPageHeader, AppSettingsSectionCard},
    material::{AppExpressiveButton, Theme},
    render::CpuRenderer,
};
use serde_json::{Value, json};

use crate::game_launcher_layout::{MaterialButton, MaterialIconButton};
use crate::{
    ai_workbench::{
        AiWorkbenchClient, AiWorkbenchConfig, AiWorkbenchGame, AiWorkbenchSecretStore,
        AiWorkbenchWorkspace, StagedChangeKind,
    },
    state::{AppState, GameEntry},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiWorkbenchOutcome {
    Unchanged,
    Changed,
    Close,
}

struct ChatEntry {
    user: bool,
    text: String,
}

pub struct AiWorkbenchUi {
    config: AiWorkbenchConfig,
    config_path: PathBuf,
    client: AiWorkbenchClient,
    workspace: Option<AiWorkbenchWorkspace>,
    config_dialog: Option<config::ConfigDialog>,
    prompt: String,
    transcript: Vec<ChatEntry>,
    history: Vec<Value>,
    confirm_apply_all: bool,
    message: Option<String>,
    message_is_error: bool,
    credential_saved: bool,
    selector: GameSelector,
    quick: layout::QuickActions,
}

impl AiWorkbenchUi {
    pub fn new(state: &AppState) -> Self {
        Self::with_paths(
            AiWorkbenchConfig::default_path(),
            AiWorkbenchSecretStore::default_store(),
            state,
        )
    }

    pub fn with_paths(
        config_path: PathBuf,
        secret_store: AiWorkbenchSecretStore,
        state: &AppState,
    ) -> Self {
        let mut message = None;
        let config = match AiWorkbenchConfig::load(&config_path) {
            Ok(config) => config,
            Err(error) => {
                message = Some(format!("读取 AI 配置失败：{error}"));
                AiWorkbenchConfig::default()
            }
        };
        let credential_saved = match secret_store.read_api_key() {
            Ok(key) => key.is_some(),
            Err(error) => {
                message = Some(error.to_string());
                false
            }
        };
        let client = AiWorkbenchClient::new(secret_store);
        let game = selected_game(state);
        let workspace = game.and_then(|game| match open_game(game) {
            Ok(workspace) => Some(workspace),
            Err(error) => {
                message = Some(error);
                None
            }
        });
        Self {
            config,
            config_path,
            client,
            workspace,
            config_dialog: None,
            prompt: String::new(),
            transcript: Vec::new(),
            history: Vec::new(),
            confirm_apply_all: false,
            message_is_error: message.is_some(),
            message,
            credential_saved,
            selector: GameSelector::new(state, game),
            quick: layout::QuickActions::new(),
        }
    }

    fn set_message(&mut self, error: bool, message: String) {
        self.message_is_error = error;
        self.message = Some(message);
    }

    pub fn has_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        state: &AppState,
        reduce_motion: bool,
    ) -> AiWorkbenchOutcome {
        if self.config_dialog.is_some() {
            return self.handle_config(command);
        }
        if self.handle_selector(command, state, reduce_motion) {
            return AiWorkbenchOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "ai-workbench-header.back" || key == "ai-workbench-close")
        {
            if self.confirm_apply_all {
                self.confirm_apply_all = false;
                return AiWorkbenchOutcome::Changed;
            }
            return AiWorkbenchOutcome::Close;
        }
        match command {
            Command::ChangeText { key, value } if key == "ai-prompt" => {
                self.prompt.clone_from(value);
                AiWorkbenchOutcome::Changed
            }
            Command::Click { key } => self.handle_click(key, reduce_motion),
            _ => AiWorkbenchOutcome::Unchanged,
        }
    }

    fn handle_click(&mut self, key: &str, reduce_motion: bool) -> AiWorkbenchOutcome {
        if key == "ai-config-open" {
            self.config_dialog = Some(config::ConfigDialog::new(&self.config, reduce_motion));
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-test-connection" {
            match self.client.test_connection(&self.config) {
                Ok(()) => self.set_message(false, "AI API 连接测试成功。".into()),
                Err(error) => self.set_message(true, format!("AI API 连接测试失败：{error}")),
            }
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-dismiss-status" {
            self.message = None;
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-analyze" {
            self.analyze_project();
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-send" {
            let prompt = self.prompt.clone();
            self.send_prompt(&prompt);
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-prompt-virtual-controls" {
            self.send_prompt(
                "先检查当前游戏工程和引擎结构，然后为常用操作生成一套可触屏使用的键位布局，调用键位工具并保存工程说明。",
            );
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-prompt-translation" {
            self.send_prompt(
                "检查工程中的可翻译 UTF-8 文本文件，选择一个最适合的文件，把可见剧情文本翻译为简体中文并暂存修改；保留代码、变量和占位符。",
            );
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-prompt-save" {
            self.send_prompt("汇总当前工作，并调用保存工程工具写入简洁说明。");
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-apply-all" {
            self.confirm_apply_all = true;
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-apply-all-cancel" {
            self.confirm_apply_all = false;
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-apply-all-confirm" {
            self.apply_all();
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-discard-all" {
            if let Some(workspace) = self.workspace.as_mut() {
                match workspace.discard_all() {
                    Ok(count) => self.set_message(false, format!("已放弃 {count} 项待应用修改。")),
                    Err(error) => self.set_message(true, format!("放弃修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("ai-apply-change-") {
            if let Some(workspace) = self.workspace.as_mut() {
                match workspace.apply_change(id, &self.config) {
                    Ok(report) => self.set_message(
                        false,
                        format!(
                            "已应用 {} 项修改并写入工程；备份目录：{}",
                            report.applied_count, report.backup_directory
                        ),
                    ),
                    Err(error) => self.set_message(true, format!("应用修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("ai-discard-change-") {
            if let Some(workspace) = self.workspace.as_mut() {
                match workspace.discard_change(id) {
                    Ok(true) => self.set_message(false, "已放弃该待应用修改。".into()),
                    Ok(false) => self.set_message(false, "该修改已不存在。".into()),
                    Err(error) => self.set_message(true, format!("放弃修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        AiWorkbenchOutcome::Unchanged
    }

    fn analyze_project(&mut self) {
        let Some(workspace) = self.workspace.as_mut() else {
            self.set_message(true, "没有可分析的当前游戏。".into());
            return;
        };
        match workspace.inspect_project(&json!({"max_files": 30})) {
            Ok(value) => {
                let files = value
                    .get("files")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.get("relative_path").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("、")
                    })
                    .unwrap_or_default();
                let text = if files.is_empty() {
                    format!(
                        "项目检查完成：{}（{}），没有发现可编辑文本文件。",
                        workspace.game().display_title(),
                        workspace.game().engine_id()
                    )
                } else {
                    format!(
                        "项目检查完成：{}（{}）。可编辑文件：{}",
                        workspace.game().display_title(),
                        workspace.game().engine_id(),
                        files
                    )
                };
                self.transcript.push(ChatEntry {
                    user: false,
                    text: text.clone(),
                });
                self.set_message(false, text);
            }
            Err(error) => self.set_message(true, format!("分析当前游戏失败：{error}")),
        }
    }

    fn send_prompt(&mut self, prompt: &str) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            self.set_message(true, "请输入工作台任务。".into());
            return;
        }
        let Some(workspace) = self.workspace.as_mut() else {
            self.set_message(true, "没有可用的当前游戏工作区。".into());
            return;
        };
        self.transcript.push(ChatEntry {
            user: true,
            text: trimmed.to_owned(),
        });
        match self
            .client
            .run(&self.config, trimmed, workspace, &self.history)
        {
            Ok(result) => {
                let answer = result.answer.trim().to_owned();
                self.transcript.push(ChatEntry {
                    user: false,
                    text: answer.clone(),
                });
                for event in &result.tool_events {
                    self.transcript.push(ChatEntry {
                        user: false,
                        text: format!("工具执行：{event}"),
                    });
                }
                self.history
                    .push(json!({"role": "user", "content": trimmed}));
                self.history
                    .push(json!({"role": "assistant", "content": answer}));
                if self.history.len() > 40 {
                    let drain = self.history.len() - 40;
                    self.history.drain(0..drain);
                }
                self.prompt.clear();
                self.set_message(false, format!("AI 回复完成（{} 轮）。", result.rounds));
            }
            Err(error) => {
                let text = format!("AI 请求失败：{error}");
                self.transcript.push(ChatEntry {
                    user: false,
                    text: text.clone(),
                });
                self.set_message(true, text);
            }
        }
    }

    fn apply_all(&mut self) {
        self.confirm_apply_all = false;
        let Some(workspace) = self.workspace.as_mut() else {
            self.set_message(true, "没有可应用修改的工作区。".into());
            return;
        };
        match workspace.apply_all(&self.config) {
            Ok(report) => self.set_message(
                false,
                format!(
                    "已应用 {} 项修改并保存工程；备份目录：{}",
                    report.applied_count, report.backup_directory
                ),
            ),
            Err(error) => self.set_message(true, format!("应用全部修改失败：{error}")),
        }
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let mut header = AppPageHeader::new("AI 工作台");
        header.actions = vec![
            View::group(
                "ai-workbench-test-api",
                [MaterialIconButton::new(
                    "ai-test-connection",
                    "测试 API",
                    MaterialIcon::NetworkCheckOutlined,
                )
                .page_action()],
            ),
            View::group(
                "ai-workbench-configure",
                [
                    MaterialIconButton::new("ai-config-open", "API 配置", MaterialIcon::Tune)
                        .page_action(),
                ],
            ),
        ];
        let header = header.view(
            "ai-workbench-header",
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            0.0,
            true,
        );
        let body = self.workbench_view(width, height, theme, font, reduce_motion);
        let host = View::new(
            "ai-workbench",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([header, body]);
        self.selector
            .wrap(host, width, height, theme, font, reduce_motion)
    }

    pub fn mount_dialog(
        &self,
        host: View,
        viewport: rustui::flutterdesign::controls::AppDialogViewport,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        match &self.config_dialog {
            Some(dialog) => dialog.mount(host, viewport, theme, font, self.credential_saved),
            None => host,
        }
    }

    fn workbench_view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let wide = width >= 920.0;
        let chat_width = if wide { width - 341.0 } else { width };
        let (conversation, reserved) = self.conversation_panel(chat_width, theme, font);
        if wide {
            let divider = View::new(
                "ai-workbench-divider",
                Widget::Surface {
                    color: ColorRole::OutlineVariant,
                    radius: 0.0,
                },
            )
            .with_layout(Layout {
                width: Some(1.0),
                ..Layout::default()
            });
            View::group(
                "ai-workbench-body",
                [
                    self.side_panel(340.0, None, theme, font, reduce_motion),
                    divider,
                    conversation,
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                direction: Direction::Row,
                gap: 0.0,
                stretch_children: true,
                ..Layout::default()
            })
        } else {
            let divider = View::new(
                "ai-workbench-divider",
                Widget::Surface {
                    color: ColorRole::OutlineVariant,
                    radius: 0.0,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(1.0),
                ..Layout::default()
            });
            let header = if DESKTOP_LAYOUT { 40.0 } else { 82.0 };
            let visible_message = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
            let side_height =
                (height - header - 1.0 - reserved - visible_message).clamp(0.0, 300.0);
            View::group(
                "ai-workbench-body",
                [
                    self.side_panel(width, Some(side_height), theme, font, reduce_motion),
                    divider,
                    conversation,
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                direction: Direction::Column,
                gap: 0.0,
                ..Layout::default()
            })
        }
    }

    fn side_panel(
        &mut self,
        width: f32,
        height: Option<f32>,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        use crate::game_launcher_layout::vertical_spacer;
        let inner_width = (width - 40.0).max(1.0);
        let row_width = (inner_width - 24.0).max(1.0);
        let enabled = self
            .workspace
            .as_ref()
            .is_none_or(|workspace| workspace.staged_changes().is_empty());
        let game = self
            .selector
            .view(inner_width, theme, font, reduce_motion, enabled);
        let credential = View::new(
            "ai-credential-icon",
            Widget::Icon {
                icon: if self.credential_saved {
                    MaterialIcon::VerifiedUserOutlined
                } else {
                    MaterialIcon::KeyOffOutlined
                },
                size: 20.0,
                color: if self.credential_saved {
                    ColorRole::Primary
                } else {
                    ColorRole::Error
                },
            },
        )
        .with_layout(Layout {
            width: Some(20.0),
            height: Some(20.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
        let summary = text(
            "ai-credential-text",
            &format!(
                "{} · {}",
                self.config.model,
                if self.credential_saved {
                    "凭据已保存"
                } else {
                    "等待 API 凭据"
                }
            ),
            if DESKTOP_LAYOUT { 13.0 } else { 14.0 },
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(rustui::core::TextFormat {
            line_height: Some(if DESKTOP_LAYOUT { 18.0 / 13.0 } else { 20.0 / 14.0 }),
            letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.25 },
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some((inner_width - 30.0).max(1.0)),
            ..Layout::default()
        });
        let mut content = vec![
            vertical_spacer("ai-side-top", 16.0),
            layout::section_title("ai-current-game-section", "当前游戏", inner_width),
            vertical_spacer("ai-game-gap", 8.0),
            game,
            vertical_spacer("ai-model-gap", 18.0),
            View::group("ai-credential-state", [credential, summary]).with_layout(Layout {
                width: Some(inner_width),
                direction: Direction::Row,
                gap: 10.0,
                ..Layout::default()
            }),
            vertical_spacer("ai-tool-gap", 20.0),
            layout::section_title("ai-tools-title", "官方函数工具", inner_width),
            vertical_spacer("ai-tools-before", 8.0),
            layout::tool_list(inner_width),
        ];
        let pending = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.staged_changes())
            .unwrap_or(&[]);
        if pending.is_empty() {
            content.push(View::group("ai-changes", []));
        } else {
            let mut change_rows = vec![
                View::group(
                    "ai-changes-summary",
                    [
                        text(
                            "ai-changes-count",
                            &format!("待应用修改 {}", pending.len()),
                            14.0,
                            ColorRole::OnSurface,
                            false,
                        )
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Layout::default()
                        }),
                        MaterialButton::new("ai-discard-all", "全部放弃", ButtonStyle::Text).view(),
                    ],
                )
                .with_layout(Layout {
                    width: Some(row_width),
                    direction: Direction::Row,
                    gap: 8.0,
                    ..Layout::default()
                }),
                View::group(
                    "ai-workbench-apply-changes",
                    [
                        MaterialButton::new("ai-apply-all", "应用并保存工程", ButtonStyle::Filled)
                            .icon(MaterialIcon::SaveOutlined)
                            .view(),
                    ],
                )
                .with_layout(Layout {
                    width: Some(row_width),
                    direction: Direction::Row,
                    ..Layout::default()
                }),
            ];
            if self.confirm_apply_all {
                change_rows.push(
                    View::new(
                        "ai-apply-all-banner",
                        Widget::Surface {
                            color: ColorRole::SurfaceContainerHighest,
                            radius: 12.0,
                        },
                    )
                    .with_layout(Layout {
                        gap: 8.0,
                        padding: 12.0,
                        width: Some(row_width),
                        ..Layout::default()
                    })
                    .with_children([
                        text(
                            "ai-apply-all-question",
                            &format!(
                                "应用 {} 项修改？写入前会为已有文件保存备份。",
                                pending.len()
                            ),
                            13.0,
                            ColorRole::OnSurface,
                            false,
                        ),
                        View::group(
                            "ai-apply-all-buttons",
                            [
                                outline_action(
                                    "ai-apply-all-cancel",
                                    "取消",
                                    MaterialIcon::Close,
                                    true,
                                ),
                                filled_action(
                                    "ai-apply-all-confirm",
                                    "应用并保存工程",
                                    MaterialIcon::Check,
                                    true,
                                ),
                            ],
                        )
                        .with_layout(Layout {
                            direction: Direction::Row,
                            gap: 8.0,
                            ..Layout::default()
                        }),
                    ]),
                );
            }
            for change in pending {
                change_rows.push(change_row(change, row_width));
            }
            content.push(AppSettingsSectionCard::new("待应用修改", change_rows).view("ai-changes"));
        }

        content.push(vertical_spacer("ai-side-bottom", 24.0));
        let list = View::group("ai-workbench-side-content", content).with_layout(Layout {
            width: Some(inner_width),
            gap: 0.0,
            ..Layout::default()
        });
        let scroll = View::new("ai-workbench-side-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([crate::game_launcher_layout::centered_row(
                "ai-side-center",
                list,
                width,
            )]);
        let mut layout = Layout {
            width: Some(width),
            direction: Direction::Column,
            gap: 0.0,
            ..Layout::default()
        };
        if let Some(height) = height {
            layout.height = Some(height);
        } else {
            layout.grow = 1.0;
        }
        View::new(
            "ai-workbench-side",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(layout)
        .with_children([scroll])
    }

    fn conversation_panel(
        &mut self,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> (View, f32) {
        let enabled = self.workspace.is_some();
        let mut children = Vec::new();
        if let Some(message) = &self.message {
            children.push(layout::status(
                message,
                self.message_is_error,
                width,
                theme,
                font,
            ));
        }

        let messages = if self.transcript.is_empty() {
            self.welcome_view(width, enabled, theme, font)
        } else {
            let mut rows = Vec::new();
            for (index, entry) in self.transcript.iter().enumerate() {
                rows.push(
                    View::new(
                        format!("ai-chat-message-{index}"),
                        Widget::Surface {
                            color: if entry.user {
                                ColorRole::PrimaryContainer
                            } else {
                                ColorRole::SurfaceContainerHigh
                            },
                            radius: 12.0,
                        },
                    )
                    .with_layout(Layout {
                        width: Some((width - 48.0).max(1.0)),
                        padding: 12.0,
                        gap: 4.0,
                        ..Layout::default()
                    })
                    .with_children([
                        text(
                            &format!("ai-chat-role-{index}"),
                            if entry.user { "我" } else { "AI 工作台" },
                            11.0,
                            ColorRole::OnSurfaceVariant,
                            false,
                        ),
                        text(
                            &format!("ai-chat-text-{index}"),
                            &entry.text,
                            14.0,
                            ColorRole::OnSurface,
                            false,
                        ),
                    ]),
                );
            }
            View::new("ai-workbench-messages-scroll", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(width),
                    grow: 1.0,
                    ..Layout::default()
                })
                .with_children([
                    View::group("ai-workbench-messages", rows).with_layout(Layout {
                        width: Some(width),
                        padding: 24.0,
                        gap: 14.0,
                        ..Layout::default()
                    }),
                ])
        };
        children.push(View::group("ai-chat", [messages]).with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            direction: Direction::Column,
            ..Layout::default()
        }));

        children.push(layout::composer(
            &mut self.quick,
            &self.prompt,
            width,
            enabled,
            theme,
            font,
        ));
        let reserved = children
            .iter()
            .filter_map(|child| child.layout.height)
            .sum();
        let conversation = View::group("ai-workbench-conversation", children).with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            direction: Direction::Column,
            gap: 0.0,
            ..Layout::default()
        });
        (conversation, reserved)
    }

    fn welcome_view(
        &self,
        width: f32,
        enabled: bool,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        use crate::game_launcher_layout::{centered_row, flex_spacer, vertical_spacer};
        let inner = (width - 56.0).clamp(1.0, 620.0);
        let icon = View::new(
            "ai-workbench-welcome-icon",
            Widget::Icon {
                icon: MaterialIcon::AutoAwesomeOutlined,
                size: 58.0,
                color: ColorRole::Primary,
            },
        )
        .with_layout(Layout {
            width: Some(58.0),
            height: Some(58.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
        let (size, lh) = if DESKTOP_LAYOUT {
            (20.0, 28.0)
        } else {
            (24.0, 32.0)
        };
        let title = text(
            "ai-workbench-welcome-title",
            "直接改造已添加游戏",
            size,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(rustui::core::TextFormat {
            line_height: Some(lh / size),
            weight: if DESKTOP_LAYOUT { 600.0 } else { 400.0 },
            platform_even_leading: true,
            ..Default::default()
        });
        let body = crate::game_launcher_layout::centered_wrapped_body(
            "ai-workbench-welcome-description",
            "AI 只能通过页面列出的受控工具读取当前游戏；键位、翻译与工程文件先生成预览，确认后原子写入并保留备份。",
            inner,
            theme,
            font,
            if DESKTOP_LAYOUT {
                (14.0, 20.0)
            } else {
                (16.0, 24.0)
            },
        );
        let action = if DESKTOP_LAYOUT {
            MaterialButton::new("ai-analyze", "先分析当前游戏", ButtonStyle::Filled)
                .icon(MaterialIcon::Search)
                .disabled(!enabled)
                .view()
        } else {
            AppExpressiveButton::new("先分析当前游戏", ButtonStyle::Filled)
                .icon(MaterialIcon::Search)
                .size(rustui::material::AppButtonSize::Small)
                .disabled(!enabled)
                .view("ai-analyze")
        };
        let content = View::group(
            "ai-workbench-welcome",
            [
                vertical_spacer("ai-welcome-top", 28.0),
                centered_row("ai-welcome-icon-center", icon, inner),
                vertical_spacer("ai-welcome-icon-gap", 18.0),
                centered_row("ai-welcome-title-center", title, inner),
                vertical_spacer("ai-welcome-title-gap", 8.0),
                body,
                vertical_spacer("ai-welcome-action-gap", 22.0),
                centered_row("ai-welcome-action-center", action, inner),
                vertical_spacer("ai-welcome-bottom", 28.0),
            ],
        )
        .with_layout(Layout {
            width: Some(inner),
            gap: 0.0,
            ..Layout::default()
        });
        let column = View::group(
            "ai-welcome-column",
            [
                flex_spacer("ai-welcome-leading"),
                centered_row("ai-welcome-center", content, width),
                flex_spacer("ai-welcome-trailing"),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            gap: 0.0,
            ..Layout::default()
        });
        View::new("ai-workbench-welcome-area", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                gap: 0.0,
                ..Layout::default()
            })
            .with_children([column])
    }
}

fn open_game(game: &GameEntry) -> Result<AiWorkbenchWorkspace, String> {
    let root = game_root(game).ok_or_else(|| "当前游戏路径没有可用的工程目录。".to_owned())?;
    AiWorkbenchWorkspace::open(
        AiWorkbenchGame::new(
            root,
            game.display_title(),
            game.engine.clone().unwrap_or_else(|| "unknown".into()),
        )
        .with_launch_target(game.launch_target.clone()),
    )
    .map_err(|error| format!("无法打开 AI 工作区。{error}"))
}

fn selected_game(state: &AppState) -> Option<&GameEntry> {
    state
        .selected_game_path
        .as_deref()
        .and_then(|path| state.games.iter().find(|game| game.path == path))
        .or_else(|| state.games.first())
}

fn game_root(game: &GameEntry) -> Option<PathBuf> {
    let path = PathBuf::from(&game.path);
    if path.is_dir() {
        Some(path)
    } else {
        path.parent().map(Path::to_path_buf)
    }
}

fn change_row(change: &crate::ai_workbench::StagedPatch, width: f32) -> View {
    let _ = (change, width);
    let kind = match change.kind {
        StagedChangeKind::VirtualControls => "虚拟键位",
        StagedChangeKind::Translation => "翻译",
        StagedChangeKind::ProjectMetadata => "工程元数据",
    };
    let preview: String = change.preview.chars().take(800).collect();
    View::group(
        format!("ai-change-{}", change.id),
        [
            text(
                &format!("ai-change-{}-title", change.id),
                &format!("{kind} · {}", change.summary),
                14.0,
                ColorRole::OnSurface,
                false,
            ),
            text(
                &format!("ai-change-{}-path", change.id),
                &change.relative_path,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            text(
                &format!("ai-change-{}-preview", change.id),
                &preview,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            View::group(
                format!("ai-change-{}-actions", change.id),
                [
                    outline_action(
                        &format!("ai-discard-change-{}", change.id),
                        "放弃",
                        MaterialIcon::DeleteOutline,
                        true,
                    ),
                    filled_action(
                        &format!("ai-apply-change-{}", change.id),
                        "应用此修改",
                        MaterialIcon::Check,
                        true,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 6.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        gap: 4.0,
        padding: 8.0,
        ..Layout::default()
    })
}

fn key_value(key: &str, label: &str, value: &str) -> View {
    View::group(
        key,
        [
            text(
                &format!("{key}-label"),
                label,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            text(
                &format!("{key}-value"),
                value,
                13.0,
                ColorRole::OnSurface,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        min_height: 24.0,
        ..Layout::default()
    })
}

fn message_banner(key: &str, message: &str) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SecondaryContainer,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        padding: 12.0,
        ..Layout::default()
    })
    .with_children([text(
        &format!("{key}-text"),
        message,
        13.0,
        ColorRole::OnSecondaryContainer,
        false,
    )])
}

fn filled_action(key: &str, label: &str, icon: MaterialIcon, enabled: bool) -> View {
    AppExpressiveButton::new(label, ButtonStyle::Filled)
        .icon(icon)
        .disabled(!enabled)
        .view(key)
}

fn outline_action(key: &str, label: &str, icon: MaterialIcon, enabled: bool) -> View {
    AppExpressiveButton::new(label, ButtonStyle::Outlined)
        .icon(icon)
        .disabled(!enabled)
        .view(key)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ai_workbench::SECRET_FILE_NAME,
        resource_settings::ResourceSettingsController,
        state::{AppSettings, GameEntry, Section},
    };
    use rustui::material::{Theme, ThemeConfig};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture(name: &str) -> (AppState, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-ai-workbench-ui-{name}-{}-{nonce}",
            std::process::id()
        ));
        let game_dir = root.join("SampleGame");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("story.txt"), "hello world").unwrap();
        let state = AppState {
            section: Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: vec![GameEntry {
                title: "示例游戏".into(),
                path: game_dir.to_string_lossy().into_owned(),
                engine: Some("krkr".into()),
                cover_path: None,
                play_duration_seconds: None,
                last_played: None,
                launch_target: Some("Game.exe".into()),
                launch_target_is_file: false,
                developer: None,
                platform_launch_target: None,
            }],
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings::default(),
            resource_settings: ResourceSettingsController::new(root.join("resource")),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        };
        (state, root)
    }

    fn has_key(root: &View, key: &str) -> bool {
        root.key == key || root.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn workbench_uses_shared_sections_analyzes_project_and_applies_staged_change() {
        let (state, root) = fixture("apply");
        let mut ui = AiWorkbenchUi::with_paths(
            root.join("ai-workbench.json"),
            AiWorkbenchSecretStore::at(root.join(SECRET_FILE_NAME)),
            &state,
        );
        assert!(ui.has_workspace());
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(1280.0, 900.0, &theme, &mut font, true);
        for key in [
            "ai-workbench-header",
            "ai-workbench-test-api",
            "ai-workbench-configure",
            "ai-workbench-side",
            "ai-workbench-conversation",
            "ai-workbench-welcome",
            "ai-workbench-prompt",
            "ai-workbench-send",
            "ai-test-connection",
            "ai-config-open",
            "ai-current-game-section",
            "ai-tool-catalog",
            "ai-tool-inspect_game_project",
            "ai-changes",
            "ai-analyze",
            "ai-prompt-virtual-controls",
            "ai-prompt-translation",
            "ai-prompt-save",
            "ai-chat",
            "ai-prompt-section",
            "ai-prompt",
            "ai-send",
        ] {
            assert!(has_key(&view, key), "missing shared AI component key {key}");
        }
        ui.handle_command(
            &Command::Click {
                key: "ai-analyze".into(),
            },
            &state,
            true,
        );
        assert!(
            ui.transcript
                .last()
                .is_some_and(|entry| entry.text.contains("story.txt"))
        );
        let change_id = ui
            .workspace
            .as_mut()
            .unwrap()
            .execute_tool(
                "stage_translation",
                &json!({
                    "relative_path": "story.txt",
                    "replacements": [{"source": "world", "target": "世界"}]
                }),
            )
            .unwrap()
            .get("change_id")
            .and_then(Value::as_str)
            .unwrap()
            .to_owned();
        let pending_view = ui.view(1280.0, 900.0, &theme, &mut font, true);
        assert!(has_key(&pending_view, &format!("ai-change-{change_id}")));
        assert!(has_key(
            &pending_view,
            &format!("ai-apply-change-{change_id}")
        ));
        assert!(has_key(
            &pending_view,
            &format!("ai-discard-change-{change_id}")
        ));
        ui.handle_command(
            &Command::Click {
                key: format!("ai-apply-change-{change_id}"),
            },
            &state,
            true,
        );
        assert_eq!(
            std::fs::read_to_string(root.join("SampleGame").join("story.txt")).unwrap(),
            "hello 世界"
        );
        assert!(ui.workspace.as_ref().unwrap().staged_changes().is_empty());
        assert!(
            ui.message
                .as_deref()
                .is_some_and(|message| message.contains("已应用 1 项修改"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn config_dialog_saves_settings_and_requires_confirmation_to_delete_credential() {
        let (state, root) = fixture("config");
        let config_path = root.join("ai-workbench.json");
        let secret_path = root.join(SECRET_FILE_NAME);
        let mut ui = AiWorkbenchUi::with_paths(
            config_path.clone(),
            AiWorkbenchSecretStore::at(secret_path.clone()),
            &state,
        );
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        ui.handle_command(
            &Command::Click {
                key: "ai-config-open".into(),
            },
            &state,
            true,
        );
        let view = ui.view(1280.0, 900.0, &theme, &mut font, true);
        let viewport = rustui::flutterdesign::controls::AppDialogViewport::new(
            rustui::core::Size::new(1280.0, 900.0),
        );
        let view = ui.mount_dialog(view, viewport, &theme, &mut font);
        for key in [
            "ai-config-form",
            "ai-config-endpoint",
            "ai-config-model",
            "ai-config-credential",
            "ai-config-temperature.slider",
            "ai-config-save",
            "ai-config/dialog",
            "ai-config/content-scroll",
            "ai-workbench",
            "ai-config-cancel",
        ] {
            assert!(
                has_key(&view, key),
                "missing shared config component key {key}"
            );
        }
        assert!(!has_key(&view, "ai-config-credential-delete"));
        let initial_rounds = ui.config.max_tool_rounds;
        for (key, value) in [
            ("ai-config-endpoint", "https://example.test/v1"),
            ("ai-config-model", "test-model"),
            ("ai-config-credential", "sk-ui-test-not-real"),
        ] {
            ui.handle_command(
                &Command::ChangeText {
                    key: key.into(),
                    value: value.into(),
                },
                &state,
                true,
            );
        }
        ui.handle_command(
            &Command::ChangeNumber {
                key: "ai-config-temperature.slider".into(),
                value: 0.7,
            },
            &state,
            true,
        );
        let click = |ui: &mut AiWorkbenchUi, key: &str| {
            ui.handle_command(&Command::Click { key: key.into() }, &state, true);
        };
        click(&mut ui, "ai-config-save");
        assert!(ui.config_dialog.is_none());
        let loaded = AiWorkbenchConfig::load(&config_path).unwrap();
        assert_eq!(loaded.endpoint, "https://example.test/v1");
        assert_eq!(loaded.model, "test-model");
        assert!((loaded.temperature - 0.7).abs() < 1e-6);
        assert_eq!(loaded.max_tool_rounds, initial_rounds);
        assert_eq!(
            ui.client.secret_store().read_api_key().unwrap().as_deref(),
            Some("sk-ui-test-not-real")
        );
        let raw = std::fs::read_to_string(secret_path).unwrap();
        assert!(!raw.contains("sk-ui-test-not-real"));
        click(&mut ui, "ai-config-open");
        let view = ui.view(1280.0, 900.0, &theme, &mut font, true);
        let view = ui.mount_dialog(view, viewport, &theme, &mut font);
        assert!(has_key(&view, "ai-config-credential-delete"));
        click(&mut ui, "ai-config-save");
        assert_eq!(
            ui.client.secret_store().read_api_key().unwrap().as_deref(),
            Some("sk-ui-test-not-real")
        );
        let delete = Command::ChangeBool {
            key: "ai-config-credential-delete".into(),
            value: true,
        };
        click(&mut ui, "ai-config-open");
        ui.handle_command(&delete, &state, true);
        click(&mut ui, "ai-config-cancel");
        assert!(ui.client.secret_store().read_api_key().unwrap().is_some());
        click(&mut ui, "ai-config-open");
        ui.handle_command(&delete, &state, true);
        click(&mut ui, "ai-config-save");
        assert_eq!(ui.client.secret_store().read_api_key().unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
