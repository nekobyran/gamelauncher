//! Flutter `AiWorkbenchPage` using shared FlutterDesign cards, inputs,
//! sliders, switches and action controls. Network, secret storage, staged
//! patches and apply/discard operations are delegated to `ai_workbench`.

use std::path::{Path, PathBuf};

use rustui::{
    core::{ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, View, Widget},
    flutterdesign::{
        settings::{AppPageHeader, AppSettingsSectionCard},
        settings_tiles::AppSettingsTile,
    },
    material::{AppExpressiveButton, Theme},
    render::CpuRenderer,
};
use serde_json::{Value, json};

use crate::game_launcher_layout::{MaterialButton, MaterialIconButton};
use crate::{
    ai_workbench::{
        AiWorkbenchClient, AiWorkbenchConfig, AiWorkbenchGame, AiWorkbenchSecretStore,
        AiWorkbenchToolCatalog, AiWorkbenchWorkspace, StagedChangeKind,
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
    show_config: bool,
    endpoint_draft: String,
    model_draft: String,
    credential_draft: String,
    prompt: String,
    transcript: Vec<ChatEntry>,
    history: Vec<Value>,
    confirm_apply_all: bool,
    message: Option<String>,
    credential_saved: bool,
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
        let credential_saved = secret_store.read_api_key().ok().flatten().is_some();
        let client = AiWorkbenchClient::new(secret_store);
        let workspace = match selected_game(state) {
            Some(game) => match game_root(game) {
                Some(root) => match AiWorkbenchWorkspace::open(
                    AiWorkbenchGame::new(
                        root,
                        game.title.clone(),
                        game.engine.clone().unwrap_or_else(|| "unknown".into()),
                    )
                    .with_launch_target(game.launch_target.clone()),
                ) {
                    Ok(workspace) => Some(workspace),
                    Err(error) => {
                        message = Some(format!("无法打开 AI 工作区：{error}"));
                        None
                    }
                },
                None => {
                    message = Some("当前游戏路径没有可用的工程目录。".into());
                    None
                }
            },
            None => {
                message = Some("请先在主页选择或添加一个本地游戏。".into());
                None
            }
        };
        Self {
            endpoint_draft: config.endpoint.clone(),
            model_draft: config.model.clone(),
            config,
            config_path,
            client,
            workspace,
            show_config: false,
            credential_draft: String::new(),
            prompt: String::new(),
            transcript: Vec::new(),
            history: Vec::new(),
            confirm_apply_all: false,
            message,
            credential_saved,
        }
    }

    pub fn has_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        state: &AppState,
        _reduce_motion: bool,
    ) -> AiWorkbenchOutcome {
        let _ = state;
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "ai-workbench-header.back" || key == "ai-workbench-close")
        {
            if self.show_config {
                self.show_config = false;
                return AiWorkbenchOutcome::Changed;
            }
            if self.confirm_apply_all {
                self.confirm_apply_all = false;
                return AiWorkbenchOutcome::Changed;
            }
            return AiWorkbenchOutcome::Close;
        }
        match command {
            Command::ChangeText { key, value } => match key.as_str() {
                "ai-prompt" => {
                    self.prompt.clone_from(value);
                    AiWorkbenchOutcome::Changed
                }
                "ai-config-endpoint" => {
                    self.endpoint_draft.clone_from(value);
                    AiWorkbenchOutcome::Changed
                }
                "ai-config-model" => {
                    self.model_draft.clone_from(value);
                    AiWorkbenchOutcome::Changed
                }
                "ai-config-credential" => {
                    self.credential_draft.clone_from(value);
                    AiWorkbenchOutcome::Changed
                }
                _ => AiWorkbenchOutcome::Unchanged,
            },
            Command::ChangeNumber { key, value } => match key.as_str() {
                "ai-config-temperature" | "ai-config-temperature.slider" => {
                    self.config.temperature = f64::from(*value);
                    AiWorkbenchOutcome::Changed
                }
                "ai-config-max-rounds" | "ai-config-max-rounds.slider" => {
                    self.config.max_tool_rounds = (*value).round().clamp(1.0, 12.0) as u32;
                    AiWorkbenchOutcome::Changed
                }
                _ => AiWorkbenchOutcome::Unchanged,
            },
            Command::Click { key } => self.handle_click(key),
            _ => AiWorkbenchOutcome::Unchanged,
        }
    }

    fn handle_click(&mut self, key: &str) -> AiWorkbenchOutcome {
        if key == "ai-config-open" {
            self.endpoint_draft = self.config.endpoint.clone();
            self.model_draft = self.config.model.clone();
            self.credential_draft.clear();
            self.show_config = true;
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-config-back" || key == "ai-config-cancel" {
            self.show_config = false;
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-config-save" {
            self.save_config();
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-config-credential-save" {
            let credential = self.credential_draft.trim();
            if credential.is_empty() {
                self.message = Some("请输入要保存的 API 密钥。".into());
            } else {
                match self.client.secret_store().write_api_key(credential) {
                    Ok(()) => {
                        self.credential_draft.clear();
                        self.credential_saved = true;
                        self.message = Some("API 密钥已使用 Windows DPAPI 加密保存。".into());
                    }
                    Err(error) => self.message = Some(format!("保存 API 密钥失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-config-credential-delete" {
            match self.client.secret_store().delete_api_key() {
                Ok(()) => {
                    self.credential_saved = false;
                    self.credential_draft.clear();
                    self.message = Some("已删除保存的 API 密钥。".into());
                }
                Err(error) => self.message = Some(format!("删除 API 密钥失败：{error}")),
            }
            return AiWorkbenchOutcome::Changed;
        }
        if key == "ai-test-connection" {
            match self.client.test_connection(&self.config) {
                Ok(()) => self.message = Some("AI API 连接测试成功。".into()),
                Err(error) => self.message = Some(format!("AI API 连接测试失败：{error}")),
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
                    Ok(count) => self.message = Some(format!("已放弃 {count} 项待应用修改。")),
                    Err(error) => self.message = Some(format!("放弃修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("ai-apply-change-") {
            if let Some(workspace) = self.workspace.as_mut() {
                match workspace.apply_change(id, &self.config) {
                    Ok(report) => {
                        self.message = Some(format!(
                            "已应用 {} 项修改并写入工程；备份目录：{}",
                            report.applied_count, report.backup_directory
                        ))
                    }
                    Err(error) => self.message = Some(format!("应用修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        if let Some(id) = key.strip_prefix("ai-discard-change-") {
            if let Some(workspace) = self.workspace.as_mut() {
                match workspace.discard_change(id) {
                    Ok(true) => self.message = Some("已放弃该待应用修改。".into()),
                    Ok(false) => self.message = Some("该修改已不存在。".into()),
                    Err(error) => self.message = Some(format!("放弃修改失败：{error}")),
                }
            }
            return AiWorkbenchOutcome::Changed;
        }
        AiWorkbenchOutcome::Unchanged
    }

    fn save_config(&mut self) {
        let candidate = AiWorkbenchConfig {
            endpoint: self.endpoint_draft.trim().into(),
            model: self.model_draft.trim().into(),
            temperature: self.config.temperature,
            max_tool_rounds: self.config.max_tool_rounds,
        }
        .normalized();
        match candidate.save(&self.config_path) {
            Ok(()) => {
                self.config = candidate;
                self.endpoint_draft = self.config.endpoint.clone();
                self.model_draft = self.config.model.clone();
                self.message = Some("AI API 配置已保存。".into());
            }
            Err(error) => self.message = Some(format!("保存 AI 配置失败：{error}")),
        }
    }

    fn analyze_project(&mut self) {
        let Some(workspace) = self.workspace.as_mut() else {
            self.message = Some("没有可分析的当前游戏。".into());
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
                self.message = Some(text);
            }
            Err(error) => self.message = Some(format!("分析当前游戏失败：{error}")),
        }
    }

    fn send_prompt(&mut self, prompt: &str) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            self.message = Some("请输入工作台任务。".into());
            return;
        }
        let Some(workspace) = self.workspace.as_mut() else {
            self.message = Some("没有可用的当前游戏工作区。".into());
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
                self.message = Some(format!("AI 回复完成（{} 轮）。", result.rounds));
            }
            Err(error) => {
                let text = format!("AI 请求失败：{error}");
                self.transcript.push(ChatEntry {
                    user: false,
                    text: text.clone(),
                });
                self.message = Some(text);
            }
        }
    }

    fn apply_all(&mut self) {
        self.confirm_apply_all = false;
        let Some(workspace) = self.workspace.as_mut() else {
            self.message = Some("没有可应用修改的工作区。".into());
            return;
        };
        match workspace.apply_all(&self.config) {
            Ok(report) => {
                self.message = Some(format!(
                    "已应用 {} 项修改并保存工程；备份目录：{}",
                    report.applied_count, report.backup_directory
                ))
            }
            Err(error) => self.message = Some(format!("应用全部修改失败：{error}")),
        }
    }

    pub fn view(
        &self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let _ = (theme, font);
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
                .view()],
            ),
            View::group(
                "ai-workbench-configure",
                [MaterialIconButton::new(
                    "ai-config-open",
                    "API 配置",
                    MaterialIcon::Tune,
                )
                .view()],
            ),
        ];
        let header = header.view("ai-workbench-header", crate::game_launcher_layout::DESKTOP_LAYOUT, 0.0, true);
        let body = if self.show_config {
            let horizontal = if width < 600.0 { 12.0 } else { 24.0 };
            let inner = (width - horizontal * 2.0).max(300.0).min(1040.0);
            let mut children = Vec::new();
            if let Some(message) = &self.message {
                children.push(message_banner("ai-workbench-message", message));
            }
            children.push(self.config_view(inner));
            let content = View::group("ai-workbench-content", children).with_layout(Layout {
                width: Some(inner),
                gap: 12.0,
                padding: 8.0,
                ..Layout::default()
            });
            let side = ((width - inner) * 0.5).max(0.0);
            let spacer = |id: &str| {
                View::group(id, []).with_layout(Layout {
                    width: Some(side),
                    ..Layout::default()
                })
            };
            let centered = View::group(
                "ai-workbench-centered",
                [
                    spacer("ai-workbench-side-start"),
                    content,
                    spacer("ai-workbench-side-end"),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                direction: Direction::Row,
                ..Layout::default()
            });
            View::new("ai-workbench-scroll", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(width),
                    grow: 1.0,
                    ..Layout::default()
                })
                .with_children([centered])
        } else {
            self.workbench_view(width, reduce_motion)
        };
        View::new(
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
        .with_children([header, body])
    }

    fn config_view(&self, width: f32) -> View {
        let credential_hint = if self.credential_saved {
            "已保存；留空保持不变"
        } else {
            "输入后使用 Windows DPAPI 保存"
        };
        let children = vec![
            text(
                "ai-config-title",
                "配置 AI API",
                20.0,
                ColorRole::OnSurface,
                true,
            ),
            input(
                "ai-config-endpoint",
                "OpenAI 兼容 API 地址",
                &self.endpoint_draft,
                width - 24.0,
            ),
            input("ai-config-model", "模型", &self.model_draft, width - 24.0),
            input(
                "ai-config-credential",
                "API 密钥",
                &self.credential_draft,
                width - 24.0,
            ),
            hint("ai-config-credential-hint", credential_hint),
            AppSettingsTile::new("创造性").slider_with_label(
                "ai-config-temperature",
                self.config.temperature as f32,
                0.0,
                2.0,
                0.1,
                format!("{:.1}", self.config.temperature),
            ),
            AppSettingsTile::new("最大工具轮数").slider_with_label(
                "ai-config-max-rounds",
                self.config.max_tool_rounds as f32,
                1.0,
                12.0,
                1.0,
                self.config.max_tool_rounds.to_string(),
            ),
            View::group(
                "ai-config-actions",
                [
                    outline_action("ai-config-cancel", "取消", MaterialIcon::Close, true),
                    filled_action(
                        "ai-config-credential-save",
                        "保存密钥",
                        MaterialIcon::KeyOutlined,
                        true,
                    ),
                    filled_action(
                        "ai-config-credential-delete",
                        "删除已保存密钥",
                        MaterialIcon::DeleteOutline,
                        self.credential_saved,
                    ),
                    filled_action(
                        "ai-config-save",
                        "保存配置",
                        MaterialIcon::SaveOutlined,
                        true,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        ];
        AppSettingsSectionCard::new("AI API 配置", children).view("ai-config-form")
    }

    fn workbench_view(&self, width: f32, reduce_motion: bool) -> View {
        if width >= 920.0 {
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
                    self.side_panel(340.0, None, reduce_motion),
                    divider,
                    self.conversation_panel((width - 341.0).max(1.0), reduce_motion),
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
            View::group(
                "ai-workbench-body",
                [
                    self.side_panel(width, Some(300.0), reduce_motion),
                    divider,
                    self.conversation_panel(width, reduce_motion),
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

    fn side_panel(&self, width: f32, height: Option<f32>, reduce_motion: bool) -> View {
        let _ = reduce_motion;
        let inner_width = (width - 40.0).max(1.0);
        let row_width = (inner_width - 24.0).max(1.0);
        let game = self.workspace.as_ref().map(|workspace| workspace.game());
        let mut content = Vec::new();

        let game_rows = if let Some(game) = game {
            vec![
                text(
                    "ai-current-game-title",
                    &game.display_title(),
                    16.0,
                    ColorRole::OnSurface,
                    true,
                ),
                key_value("ai-current-game-engine", "引擎", game.engine_id()),
                key_value(
                    "ai-current-game-root",
                    "工程目录",
                    &game.root.to_string_lossy(),
                ),
                key_value(
                    "ai-current-game-entry",
                    "启动入口",
                    game.launch_target.as_deref().unwrap_or("未指定"),
                ),
            ]
        } else {
            vec![hint(
                "ai-current-game-empty",
                "请先在主页选择或添加一个本地游戏。",
            )]
        };
        content.push(
            AppSettingsSectionCard::new("当前游戏", game_rows).view("ai-current-game-section"),
        );

        let (credential_icon, credential_color) = if self.credential_saved {
            (MaterialIcon::VerifiedUserOutlined, ColorRole::Primary)
        } else {
            (MaterialIcon::KeyOffOutlined, ColorRole::Error)
        };
        content.push(
            View::group(
                "ai-credential-status",
                [
                    View::new(
                        "ai-credential-icon",
                        Widget::Icon {
                            icon: credential_icon,
                            size: 20.0,
                            color: credential_color,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(20.0),
                        height: Some(20.0),
                        ..Layout::default()
                    })
                    .with_semantics_excluded(),
                    text(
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
                        14.0,
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                width: Some(inner_width),
                direction: Direction::Row,
                gap: 10.0,
                ..Layout::default()
            }),
        );

        let tool_entries = [
            (
                "inspect_game_project",
                "检查工程",
                MaterialIcon::FolderOpenOutlined,
            ),
            (
                "stage_virtual_controls",
                "生成键位",
                MaterialIcon::GamepadOutlined,
            ),
            (
                "stage_translation",
                "写入翻译",
                MaterialIcon::TranslateOutlined,
            ),
            ("save_game_project", "保存工程", MaterialIcon::SaveOutlined),
        ];
        let tool_rows = tool_entries
            .iter()
            .enumerate()
            .map(|(index, (name, label, icon))| {
                View::group(
                    format!("ai-tool-{name}"),
                    [
                        View::new(
                            format!("ai-tool-{index}-icon"),
                            Widget::Icon {
                                icon: *icon,
                                size: 21.0,
                                color: ColorRole::OnSurface,
                            },
                        )
                        .with_layout(Layout {
                            width: Some(21.0),
                            height: Some(21.0),
                            ..Layout::default()
                        })
                        .with_semantics_excluded(),
                        View::group(
                            format!("ai-tool-{index}-labels"),
                            [
                                text(
                                    &format!("ai-tool-{index}-name"),
                                    label,
                                    14.0,
                                    ColorRole::OnSurface,
                                    false,
                                ),
                                text(
                                    &format!("ai-tool-{index}-detail"),
                                    name,
                                    12.0,
                                    ColorRole::OnSurfaceVariant,
                                    false,
                                ),
                            ],
                        )
                        .with_layout(Layout {
                            grow: 1.0,
                            gap: 0.0,
                            ..Layout::default()
                        }),
                    ],
                )
                .with_layout(Layout {
                    width: Some(row_width),
                    direction: Direction::Row,
                    gap: 12.0,
                    padding: 4.0,
                    ..Layout::default()
                })
            })
            .collect::<Vec<_>>();
        if AiWorkbenchToolCatalog::names().is_empty() {
            content.push(hint("ai-tool-catalog-empty", "没有可用的官方函数工具。"));
        } else {
            content.push(
                AppSettingsSectionCard::new("官方函数工具", tool_rows).view("ai-tool-catalog"),
            );
        }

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
                    [MaterialButton::new(
                        "ai-apply-all",
                        "应用并保存工程",
                        ButtonStyle::Filled,
                    )
                    .icon(MaterialIcon::SaveOutlined)
                    .view()],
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
                                outline_action("ai-apply-all-cancel", "取消", MaterialIcon::Close, true),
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

        let scroll = View::new("ai-workbench-side-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([View::group("ai-workbench-side-content", content).with_layout(
                Layout {
                    width: Some(width),
                    padding: 20.0,
                    gap: 16.0,
                    stretch_children: true,
                    ..Layout::default()
                },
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

    fn conversation_panel(&self, width: f32, reduce_motion: bool) -> View {
        let _ = reduce_motion;
        let enabled = self.workspace.is_some();
        let mut children = Vec::new();
        if let Some(message) = &self.message {
            children.push(
                View::group(
                    "ai-workbench-message",
                    [View::new(
                        "ai-workbench-status",
                        Widget::Surface {
                            color: ColorRole::SecondaryContainer,
                            radius: 0.0,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        direction: Direction::Row,
                        gap: 12.0,
                        padding: 16.0,
                        ..Layout::default()
                    })
                    .with_children([
                    View::new(
                        "ai-workbench-status-icon",
                        Widget::Icon {
                            icon: MaterialIcon::InfoOutline,
                            size: 24.0,
                            color: ColorRole::OnSecondaryContainer,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(24.0),
                        height: Some(24.0),
                        ..Layout::default()
                    })
                    .with_semantics_excluded(),
                    text(
                        "ai-workbench-status-text",
                        message,
                        14.0,
                        ColorRole::OnSecondaryContainer,
                        false,
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                        MaterialIconButton::new("ai-dismiss-status", "关闭状态", MaterialIcon::Close)
                            .view(),
                    ])],
                ),
            );
        }

        let messages = if self.transcript.is_empty() {
            self.welcome_view(width, enabled)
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
                .with_children([View::group("ai-workbench-messages", rows).with_layout(Layout {
                    width: Some(width),
                    padding: 24.0,
                    gap: 14.0,
                    ..Layout::default()
                })])
        };
        children.push(
            View::group("ai-chat", [messages]).with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                direction: Direction::Column,
                ..Layout::default()
            }),
        );

        let quick_actions = View::group(
            "ai-workbench-quick-actions",
            [
                MaterialButton::new(
                    "ai-prompt-virtual-controls",
                    "一键添加键位",
                    ButtonStyle::Outlined,
                )
                .icon(MaterialIcon::GamepadOutlined)
                .disabled(!enabled)
                .view(),
                MaterialButton::new(
                    "ai-prompt-translation",
                    "翻译游戏文本",
                    ButtonStyle::Outlined,
                )
                .icon(MaterialIcon::TranslateOutlined)
                .disabled(!enabled)
                .view(),
                MaterialButton::new("ai-prompt-save", "保存 AI 工程", ButtonStyle::Outlined)
                    .icon(MaterialIcon::SaveOutlined)
                    .disabled(!enabled)
                    .view(),
            ],
        )
        .with_layout(Layout {
            width: Some((width - 32.0).max(1.0)),
            direction: Direction::Wrap,
            gap: 8.0,
            ..Layout::default()
        });
        let prompt_input = View::group(
            "ai-workbench-prompt",
            [View::new(
                "ai-prompt",
                Widget::Input {
                    label: "描述要对当前游戏执行的修改".into(),
                    value: self.prompt.clone(),
                    hint: "告诉 AI 要为当前游戏添加什么能力…".into(),
                    multiline: true,
                },
            )
            .with_layout(Layout {
                grow: 1.0,
                height: Some(56.0),
                ..Layout::default()
            })
            .disabled(!enabled)],
        )
        .with_layout(Layout {
            grow: 1.0,
            height: Some(56.0),
            direction: Direction::Row,
            ..Layout::default()
        });
        let input_row = View::group(
            "ai-send-row",
            [
                prompt_input,
                View::group(
                    "ai-workbench-send",
                    [MaterialButton::new("ai-send", "发送", ButtonStyle::Filled)
                        .icon(MaterialIcon::ArrowUpward)
                        .disabled(!enabled)
                        .view()],
                ),
            ],
        )
        .with_layout(Layout {
            width: Some((width - 32.0).max(1.0)),
            direction: Direction::Row,
            gap: 10.0,
            ..Layout::default()
        });
        children.push(
            View::new(
                "ai-prompt-section",
                Widget::Surface {
                    color: ColorRole::SurfaceContainer,
                    radius: 0.0,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                padding: 16.0,
                gap: 10.0,
                ..Layout::default()
            })
            .with_children([quick_actions, input_row]),
        );

        View::group("ai-workbench-conversation", children).with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            direction: Direction::Column,
            gap: 0.0,
            ..Layout::default()
        })
    }

    fn welcome_view(&self, width: f32, enabled: bool) -> View {
        let welcome_width = (width - 56.0).clamp(1.0, 620.0);
        let content = View::group(
            "ai-workbench-welcome",
            [
                View::new(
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
                .with_semantics_excluded(),
                text(
                    "ai-workbench-welcome-title",
                    "直接改造已添加游戏",
                    24.0,
                    ColorRole::OnSurface,
                    true,
                ),
                text(
                    "ai-workbench-welcome-description",
                    "AI 只能通过页面列出的受控工具读取当前游戏；键位、翻译与工程文件先生成预览，确认后原子写入并保留备份。",
                    16.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                )
                .with_layout(Layout {
                    width: Some(welcome_width),
                    ..Layout::default()
                }),
                MaterialButton::new("ai-analyze", "先分析当前游戏", ButtonStyle::Filled)
                    .icon(MaterialIcon::Search)
                    .disabled(!enabled)
                    .view(),
            ],
        )
        .with_layout(Layout {
            width: Some(welcome_width),
            gap: 16.0,
            ..Layout::default()
        });
        View::group("ai-workbench-welcome-area", [content]).with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            direction: Direction::Column,
            padding: 28.0,
            ..Layout::default()
        })
    }}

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

fn hint(key: &str, value: &str) -> View {
    text(key, value, 12.0, ColorRole::OnSurfaceVariant, false)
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

fn input(key: &str, label: &str, value: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Input {
            label: label.into(),
            value: value.into(),
            hint: String::new(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(56.0),
        ..Layout::default()
    })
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
    fn config_page_edits_sliders_saves_config_and_protects_credential() {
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
        for key in [
            "ai-config-form",
            "ai-config-endpoint",
            "ai-config-model",
            "ai-config-credential",
            "ai-config-temperature.slider",
            "ai-config-max-rounds.slider",
            "ai-config-save",
            "ai-config-credential-save",
            "ai-config-credential-delete",
            "ai-config-cancel",
        ] {
            assert!(
                has_key(&view, key),
                "missing shared config component key {key}"
            );
        }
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
        ui.handle_command(
            &Command::ChangeNumber {
                key: "ai-config-max-rounds.slider".into(),
                value: 4.0,
            },
            &state,
            true,
        );
        ui.handle_command(
            &Command::Click {
                key: "ai-config-save".into(),
            },
            &state,
            true,
        );
        ui.handle_command(
            &Command::Click {
                key: "ai-config-credential-save".into(),
            },
            &state,
            true,
        );
        let loaded = AiWorkbenchConfig::load(&config_path).unwrap();
        assert_eq!(loaded.endpoint, "https://example.test/v1");
        assert_eq!(loaded.model, "test-model");
        assert!((loaded.temperature - 0.7).abs() < 1e-6);
        assert_eq!(loaded.max_tool_rounds, 4);
        assert_eq!(
            ui.client.secret_store().read_api_key().unwrap().as_deref(),
            Some("sk-ui-test-not-real")
        );
        let raw = std::fs::read_to_string(secret_path).unwrap();
        assert!(!raw.contains("sk-ui-test-not-real"));
        ui.handle_command(
            &Command::Click {
                key: "ai-config-credential-delete".into(),
            },
            &state,
            true,
        );
        assert_eq!(ui.client.secret_store().read_api_key().unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
