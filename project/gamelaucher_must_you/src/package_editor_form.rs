//! PackageGameEditorDialog content and route. The surrounding page stays mounted.
use super::*;
use fields::{FIELD_HEIGHT, text_field};
use rustui::{
    core::model::HitTargetStyle, flutterdesign::controls::AppSwitch, material::measure_styled,
};

const TITLE_HEIGHT: f64 = if DESKTOP_LAYOUT { 28.0 } else { 32.0 };
const BUTTON_HEIGHT: f32 = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
pub(super) const TILE_GAP: f32 = if DESKTOP_LAYOUT { 6.0 } else { 16.0 };
const TILE_PADDING: f32 = if DESKTOP_LAYOUT { 4.0 } else { 8.0 };

fn title_view(key: &str, value: &str) -> View {
    let size = if DESKTOP_LAYOUT {
        AppDesktopDensity::HEADING.0
    } else {
        24.0
    };
    text(key, value, size, ColorRole::OnSurface, true).with_text_format(TextFormat {
        font_size: Some(size),
        weight: if DESKTOP_LAYOUT { 600.0 } else { 400.0 },
        line_height: Some(TITLE_HEIGHT as f32 / size),
        platform_even_leading: true,
        ..TextFormat::default()
    })
}

pub(super) struct Form<'a> {
    pub width: f32,
    pub theme: &'a Theme,
    pub font: &'a mut CpuRenderer,
    pub reduce_motion: bool,
    children: Vec<View>,
    height: f32,
}

impl<'a> Form<'a> {
    pub(super) fn new(
        width: f32,
        theme: &'a Theme,
        font: &'a mut CpuRenderer,
        reduce_motion: bool,
    ) -> Self {
        Self {
            width,
            theme,
            font,
            reduce_motion,
            children: Vec::new(),
            height: 0.0,
        }
    }

    pub fn push(&mut self, mut view: View, height: f32) {
        view.layout.height = Some(height);
        view.layout.width = Some(self.width);
        self.children.push(view);
        self.height += height;
    }

    pub(super) fn finish(mut self, key: &str) -> View {
        for node in &mut self.children {
            if node.key.starts_with("package-gap-") {
                node.key = format!("{key}-{}", node.key);
            }
        }
        View::group(key, self.children).with_layout(Layout {
            width: Some(self.width),
            height: Some(self.height),
            ..Layout::default()
        })
    }

    pub fn space(&mut self, pixels: f32) {
        self.push(
            View::group(
                format!("package-gap-{}-{}", self.width, self.children.len()),
                [],
            ),
            pixels,
        );
    }

    pub fn divider(&mut self, key: &str, height: f32) {
        self.rule(key, height, ColorRole::OutlineVariant);
    }

    fn expansion_border(&mut self, key: &str) {
        // ExpansionTile uses ThemeData.dividerColor (M3 outline), while
        // a regular Divider uses ColorScheme.outlineVariant.
        self.rule(key, 1.0, ColorRole::Outline);
    }

    fn rule(&mut self, key: &str, height: f32, color: ColorRole) {
        let rule = View::new(
            format!("{key}-rule"),
            Widget::Surface { color, radius: 0.0 },
        )
        .with_layout(Layout {
            width: Some(self.width),
            height: Some(1.0),
            ..Layout::default()
        });
        let rule = if color == ColorRole::OutlineVariant {
            // Skia on desktop covers both rows at a half-pixel boundary.
            // Android snaps the top edge to the physical pixel grid.
            let rule = rule.with_surface_alpha(0.7);
            if DESKTOP_LAYOUT {
                rule
            } else {
                let scale = self.theme.device_pixel_ratio;
                let top = f64::from(height - 1.0) * 0.5;
                let offset = (top * scale).round() / scale - top;
                rule.with_visual_offset(0.0, offset as f32)
            }
        } else {
            rule
        };
        self.push(row(key, [rule], 0.0), height);
    }

    pub fn line(&mut self, key: &str, value: &str, heading: bool) {
        let (size, lh) = if heading { (14.0, 20.0) } else { (12.0, 16.0) };
        let (view, h) = label(
            self.font, self.theme, key, value, self.width, size, lh, heading,
        );
        self.push(view, h);
    }

    pub(super) fn section_title(&mut self, key: &str, value: &str) {
        let (size, lh) = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY
        } else {
            (14.0, 20.0)
        };
        let width = measure_styled(self.font, self.theme, value, size, None, None)
            .width
            .ceil()
            .min(self.width);
        let (node, h) = label(self.font, self.theme, key, value, width, size, lh, true);
        let inset = View::group(format!("{key}-start"), []).with_layout(Layout {
            width: Some((self.width - width) / 2.0),
            ..Layout::default()
        });
        self.push(row(&format!("{key}-center"), [inset, node], 0.0), h);
    }

    pub fn tile(
        &mut self,
        key: &str,
        title: &str,
        subtitle: &str,
        leading: MaterialIcon,
        avatar: bool,
        expand: Option<bool>,
    ) {
        let (tile, height) = self.list_tile(key, title, subtitle, leading, avatar, expand, None);
        self.push(tile, height);
    }

    fn list_tile(
        &mut self,
        key: &str,
        title: &str,
        subtitle: &str,
        leading: MaterialIcon,
        avatar: bool,
        expand: Option<bool>,
        checked: Option<bool>,
    ) -> (View, f32) {
        let start = if avatar { 40.0 } else { 24.0 } + TILE_GAP;
        let end = if checked.is_some() {
            if DESKTOP_LAYOUT {
                52.0 + TILE_GAP
            } else {
                60.0 + TILE_GAP
            }
        } else if expand.is_some() {
            // ExpansionTile reserves the desktop trailing inset separately.
            24.0 + if DESKTOP_LAYOUT { 8.0 } else { TILE_GAP }
        } else {
            0.0
        };
        let label_width = (self.width - start - end).max(1.0);
        let (title_size, title_line) = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY_LARGE
        } else {
            (16.0, 24.0)
        };
        let (body_size, body_line) = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY
        } else {
            (14.0, 20.0)
        };
        let (heading, th) = label(
            self.font,
            self.theme,
            &format!("{key}-title"),
            title,
            label_width,
            title_size,
            title_line,
            false,
        );
        let (mut description, mut sh) = label(
            self.font,
            self.theme,
            &format!("{key}-subtitle"),
            subtitle,
            label_width,
            body_size,
            body_line,
            false,
        );
        // Material 3 ExpansionTile provides onSurface for both text states.
        if expand.is_some()
            && let Widget::Text { color, .. } = &mut description.widget
        {
            *color = ColorRole::OnSurface;
        }
        if avatar && sh > 2.0 * body_line * self.theme.config.text_scale {
            let (fitted, height) = crate::game_launcher_layout::fit_two_line_text(
                self.font,
                self.theme,
                subtitle,
                body_size,
                label_width,
                description.text_format.unwrap_or_default(),
            );
            if let Widget::Text { text, .. } = &mut description.widget {
                *text = fitted;
            }
            sh = height.ceil();
            description.layout.height = Some(sh);
        }
        let labels =
            View::group(format!("{key}-labels"), [heading, description]).with_layout(Layout {
                width: Some(label_width),
                height: Some(th + sh),
                ..Layout::default()
            });
        let mut icon = icon(
            &format!("{key}-leading"),
            leading,
            24.0,
            if avatar {
                ColorRole::OnPrimaryContainer
            } else if expand == Some(true) {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
        );
        if avatar {
            icon = View::new(
                format!("{key}-avatar"),
                Widget::Surface {
                    color: ColorRole::PrimaryContainer,
                    radius: 20.0,
                },
            )
            .with_layout(Layout {
                width: Some(40.0),
                height: Some(40.0),
                padding: 8.0,
                ..Layout::default()
            })
            .with_children([icon]);
        }
        let mut children = vec![icon, labels];
        if let Some(open) = expand {
            let is_link = key == "package-editor-runtime-summary";
            let arrow = self::icon(
                &format!("{key}-arrow"),
                if is_link {
                    MaterialIcon::ArrowForwardRounded
                } else {
                    MaterialIcon::ExpandMore
                },
                24.0,
                if open {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurfaceVariant
                },
            );
            // ExpansionTile rotates the original glyph around its center.
            let arrow = if open && !is_link {
                arrow.with_rotation(std::f64::consts::PI, 12.0, 12.0)
            } else {
                arrow
            };
            children.push(arrow.with_visual_offset(end - 24.0 - TILE_GAP, 0.0));
        }
        if let Some(value) = checked {
            children.push(
                AppSwitch::new(title, value)
                    .view(format!("{key}.switch"))
                    .with_semantics_excluded(),
            );
        }
        let mut tile = row(key, children, TILE_GAP);
        if let Some(open) = expand {
            tile = tile.with_semantic_expanded(open);
        }
        if let Some(value) = checked {
            tile = tile
                .with_semantic_selected(value)
                .with_semantic_value(subtitle);
        }
        if expand.is_some() || checked.is_some() {
            tile.widget = Widget::HitTarget {
                label: title.into(),
            };
            tile = tile.with_hit_target_style(HitTargetStyle::new(
                ColorRole::OnSurface,
                12.0,
                0.08,
                0.10,
                0.10,
            ));
        }
        let minimum = if DESKTOP_LAYOUT { 32.0 } else { 72.0 };
        (tile, (th + sh + 2.0 * TILE_PADDING).max(minimum))
    }

    pub fn toggle(
        &mut self,
        key: &str,
        title: &str,
        subtitle: &str,
        icon: MaterialIcon,
        checked: bool,
    ) {
        let (tile, height) = self.list_tile(key, title, subtitle, icon, false, None, Some(checked));
        self.push(tile, height);
    }

    pub fn button(&mut self, key: &str, label: &str, icon: MaterialIcon, enabled: bool) {
        self.push(outline_action(key, label, icon, enabled), BUTTON_HEIGHT);
    }

    pub fn dropdown(
        &mut self,
        editor: &mut PackageEditorUi,
        key: &str,
        label: &str,
        items: Vec<(String, String)>,
        selected: Option<&str>,
        empty: &str,
        enabled: bool,
    ) {
        let frame = fields::DropdownField::for_key(key);
        let width = frame
            .as_ref()
            .map_or(self.width, |v| (self.width - v.inset - v.end).max(1.0));
        let control = editor.dropdown_view(
            key,
            items,
            selected,
            label,
            empty,
            enabled,
            width,
            self.theme,
            self.font,
            self.reduce_motion,
        );
        let control = match frame {
            Some(frame) => frame.view(key, label, control, self.width),
            None => control,
        };
        let height = control.layout.height.unwrap_or(52.0);
        self.push(control, height);
    }

    pub fn pair(&mut self, key: &str, left: (&str, &str, &str), right: (&str, &str, &str)) {
        let w = (self.width - 10.0) / 2.0;
        let make = |(key, label, value)| text_field(key, label, value, "", None, w, true);
        self.push(row(key, [make(left), make(right)], 10.0), FIELD_HEIGHT);
    }
}

fn label(
    font: &mut CpuRenderer,
    theme: &Theme,
    key: &str,
    content: &str,
    width: f32,
    size: f32,
    lh: f32,
    heading: bool,
) -> (View, f32) {
    let style = TextFormat {
        weight: if heading && DESKTOP_LAYOUT {
            600.0
        } else if heading {
            500.0
        } else {
            400.0
        },
        letter_spacing: if DESKTOP_LAYOUT {
            0.0
        } else if size >= 16.0 {
            0.5
        } else {
            0.25
        },
        line_height: Some(lh / size),
        platform_even_leading: true,
        ..TextFormat::default()
    };
    let h = measure_styled(font, theme, content, size, Some(width), Some(style))
        .height
        .max(lh)
        .ceil();
    let role = if heading || key.ends_with("-title") || size >= 16.0 {
        ColorRole::OnSurface
    } else {
        ColorRole::OnSurfaceVariant
    };
    let node = text(key, content, size, role, heading)
        .with_text_format(style)
        .with_layout(Layout {
            width: Some(width),
            height: Some(h),
            ..Layout::default()
        });
    (node, h)
}

pub(super) fn row(key: &str, children: impl IntoIterator<Item = View>, gap: f32) -> View {
    View::group(key, children).with_layout(Layout {
        direction: Direction::Row,
        gap,
        ..Layout::default()
    })
}

pub(super) fn icon(key: &str, icon: MaterialIcon, size: f32, color: ColorRole) -> View {
    View::new(key, Widget::Icon { icon, size, color }).with_layout(Layout {
        width: Some(size),
        height: Some(size),
        ..Layout::default()
    })
}

fn action(key: &str, label: &str, filled: bool, enabled: bool) -> AppDialogAction {
    let style = if filled {
        ButtonStyle::Filled
    } else {
        ButtonStyle::Text
    };
    let (view, width) = if DESKTOP_LAYOUT {
        let width = label.chars().count() as f32 * AppDesktopDensity::BODY.0
            + if filled { 24.0 } else { 20.0 };
        (
            MaterialButton::new(key, label, style)
                .disabled(!enabled)
                .view(),
            width.max(32.0),
        )
    } else {
        let width = label.chars().count() as f32 * 14.1 + if filled { 48.0 } else { 24.0 };
        let button = AppExpressiveButton::new(label, style)
            .size(AppButtonSize::Small)
            .disabled(!enabled)
            .width(width.max(64.0))
            .view(key);
        let mut touch_row = row(&format!("{key}-touch"), [button], 0.0);
        touch_row.layout.height = Some(BUTTON_HEIGHT);
        (touch_row, width.max(64.0))
    };
    AppDialogAction { view, width }
}

impl PackageEditorUi {
    fn dialog_viewport(&self, width: f32, height: f32) -> AppDialogViewport {
        AppDialogViewport {
            safe_top: self.system_insets.top as f32,
            safe_bottom: self.system_insets.bottom as f32,
            safe_left: self.system_insets.left as f32,
            safe_right: self.system_insets.right as f32,
            ..AppDialogViewport::new(Size::new(width, height))
        }
    }

    pub fn mount(
        &mut self,
        host: View,
        _state: &AppState,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        if self.details.is_some() {
            return self.runtime_page(width, height, theme, font, reduce_motion);
        }
        if let Some(ui) = &mut self.keymap_editor {
            return ui.view(width, height, theme, font, reduce_motion);
        }
        self.viewport = Rect::new(0.0, 0.0, width.into(), height.into());
        let viewport = self.dialog_viewport(width, height);
        let preferred = 568.0;
        let Some(probe) = self.modal.geometry(viewport, DrawSize::new(preferred, 0.0)) else {
            return host;
        };
        let inner = (probe.body.width() as f32 - 48.0).max(1.0);
        let mut form = Form::new(inner, theme, font, reduce_motion);
        self.identity_fields(&mut form);
        if self.advanced {
            let mut options =
                Form::new((inner - 8.0).max(1.0), form.theme, form.font, reduce_motion);
            self.runtime_fields(&mut options);
            let h = options.height;
            let body = options.finish("package-editor-runtime");
            let indent = View::group("package-editor-runtime-indent", []).with_layout(Layout {
                width: Some(8.0),
                ..Layout::default()
            });
            form.push(
                row("package-editor-runtime-indented", [indent, body], 0.0),
                h,
            );
            form.expansion_border("package-editor-runtime-end");
        }
        self.package_fields(&mut form);
        let ready = self.application_id_error().is_none()
            && !self.source_path.is_empty()
            && !self.start_file.is_empty()
            && self.scan.is_none()
            && self.unpack.is_none()
            && (!self.runtime.virtual_controls_enabled || self.profile.is_some());
        let actions = vec![
            action("package-editor-cancel", "取消", false, true),
            action("package-editor-submit", "生成", true, ready),
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: TITLE_HEIGHT,
            content_height: form.height.into(),
            actions_height: BUTTON_HEIGHT.into(),
        };
        let intrinsic = DrawSize::new(
            preferred,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = self.modal.geometry(viewport, intrinsic) else {
            return host;
        };
        self.dialog_bounds = snapshot.body;
        let title = title_view("package-editor-header", "打包游戏编辑");
        let dialog = AppMaterialDialog {
            semantic_title: "打包游戏编辑".into(),
            ..AppMaterialDialog::default()
        };
        let child = dialog.view(
            "package-editor",
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            form.finish("package-editor-form"),
            actions,
        );
        self.modal
            .mount("package-editor", host, child, viewport, intrinsic)
    }

    fn identity_fields(&mut self, f: &mut Form<'_>) {
        f.tile(
            "package-editor-manual-engine",
            "手动选择打包引擎",
            "选择文件后不会替你更改引擎；无关文件会由内置选择器过滤",
            MaterialIcon::RuleFolderOutlined,
            false,
            None,
        );
        f.divider("package-editor-manual-divider", 24.0);
        f.push(
            text_field(
                "package-editor-game-title",
                "游戏名称",
                &self.title,
                "",
                Some(MaterialIcon::SportsEsportsOutlined),
                f.width,
                true,
            ),
            FIELD_HEIGHT,
        );
        f.space(12.0);
        f.push(
            text_field(
                "package-editor-application-id",
                "应用包名 (applicationId)",
                &self.application_id,
                "org.example.game",
                Some(MaterialIcon::BadgeOutlined),
                f.width,
                true,
            ),
            FIELD_HEIGHT,
        );
        f.space(12.0);
        if let Some(error) = self.application_id_error() {
            let h = measure_styled(f.font, f.theme, &error, 12.0, Some(f.width), None).height;
            f.push(
                text(
                    "package-editor-application-id-error",
                    &error,
                    12.0,
                    ColorRole::Error,
                    false,
                ),
                h + 8.0,
            );
        }
        let custom = !self.icon_path.is_empty();
        let description = if custom {
            self.icon_path.as_str()
        } else if cfg!(target_os = "android") {
            "Windows 游戏自动从清单内启动 EXE 提取圆角图标；其他引擎默认使用启动器图标"
        } else {
            "优先提取所选 EXE 图标；没有可用图标时使用启动器图标"
        };
        let name = Path::new(&self.icon_path)
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("自动");
        let (mut tile, height) = f.list_tile(
            "package-editor-icon",
            &format!("游戏图标：{name}"),
            description,
            if custom {
                MaterialIcon::ImageOutlined
            } else {
                MaterialIcon::AutoAwesomeOutlined
            },
            true,
            None,
            None,
        );
        tile.layout.width = Some(f.width);
        tile.layout.height = Some(height);
        let icon = self.icon_switch.intrinsic(
            "package-editor-icon-switch",
            &self.icon_path,
            tile,
            f.width,
            f.reduce_motion,
        );
        f.push(icon, height);
        let label = if self.icon_picker.is_some() { "正在选择" } else { "自定义图标" };
        let pick = if DESKTOP_LAYOUT {
            let mut view = outline_action(
                "package-editor-pick-icon",
                label,
                MaterialIcon::ImageSearchOutlined,
                self.icon_picker.is_none(),
            );
            view.layout.width = Some(115.0_f32.min(f.width));
            view
        } else {
            AppExpressiveButton::new(label, ButtonStyle::Outlined)
                .size(AppButtonSize::Small)
                .icon(MaterialIcon::ImageSearchOutlined)
                .loading(self.icon_picker.is_some())
                .measured_icon_view(
                    "package-editor-pick-icon",
                    f.font,
                    f.theme.config.text_scale,
                    f.width,
                )
        };
        let mut buttons = vec![pick];
        if custom {
            let reset = AppExpressiveButton::new("恢复自动", ButtonStyle::Text)
                .icon(MaterialIcon::RestartAlt)
                .view("package-editor-reset-icon");
            if f.width < 260.0 {
                f.push(
                    row("package-editor-icon-actions", buttons, 8.0),
                    BUTTON_HEIGHT,
                );
                f.space(8.0);
                buttons = Vec::new();
            }
            buttons.push(reset);
        }
        f.push(
            row("package-editor-icon-buttons", buttons, 8.0),
            BUTTON_HEIGHT,
        );
        if self.advanced {
            f.expansion_border("package-editor-runtime-start");
        }
        let caption = if self.engine.uses_wine_compatibility_runtime() {
            "清单与输入参数 + 21 项可编辑 Windows 运行参数；派生/固定项不伪装可编辑"
        } else {
            "清单、输入、版本、方向、图标、包名与键位只保存当前引擎真实消费的值"
        };
        f.tile(
            "package-editor-advanced-parameters",
            "Android 高级参数",
            caption,
            MaterialIcon::TuneOutlined,
            false,
            Some(self.advanced),
        );
        if let Some(message) = &self.message {
            let h = measure_styled(
                f.font,
                f.theme,
                message,
                13.0,
                Some((f.width - 24.0).max(1.0)),
                None,
            )
            .height;
            f.push(message_banner("package-editor-message", message), h + 24.0);
        }
    }
}

impl PackageEditorUi {
    fn package_fields(&mut self, f: &mut Form<'_>) {
        let plans = target_plans_for_host(PackageHost::current());
        f.space(10.0);
        let mut status = Form::new((f.width - 24.0).max(1.0), f.theme, f.font, f.reduce_motion);
        status.line("package-editor-summary", "精简版打包目标", true);
        status.space(8.0);
        status.line(
            "package-editor-summary-engine",
            &format!(
                "引擎：{} · {}",
                self.engine.label(),
                self.engine.runtime_label()
            ),
            false,
        );
        status.space(4.0);
        let entry = if self.scan.is_some() {
            "自动识别中"
        } else if self.start_file.is_empty() {
            "未识别到可启动入口"
        } else {
            &self.start_file
        };
        status.line(
            "package-editor-summary-entry",
            &format!("启动文件：{entry}"),
            false,
        );
        status.space(4.0);
        status.line(
            "package-editor-summary-platform",
            &format!("目标平台：{}", self.target_platform.display_label()),
            false,
        );
        if self.target_platform == RuntimePlatform::Android {
            status.space(4.0);
            status.line(
                "package-editor-summary-abi",
                &format!("选择 ABI：{}", self.abi.native_abi()),
                false,
            );
        }
        status.space(8.0);
        status.line("package-editor-plan", "当前主机 direct package plan", true);
        status.space(8.0);
        for plan in &plans {
            status.line(
                &format!("package-editor-plan-{}", plan.platform.id()),
                &plan.ui_line(),
                false,
            );
            status.space(4.0);
        }
        status.divider("package-editor-status-rule", 14.0);
        for (i, line) in TARGET_STATUS.iter().enumerate() {
            status.line(&format!("package-editor-status-{i}"), line, false);
            status.space(4.0);
        }
        status.divider("package-editor-abi-rule", 14.0);
        status.line("package-editor-abi-title", "Android ABI 状态", true);
        status.space(8.0);
        for (i, line) in ABI_STATUS.iter().enumerate() {
            status.line(&format!("package-editor-abi-state-{i}"), line, false);
            status.space(4.0);
        }
        let h = status.height + 24.0;
        let summary = View::new(
            "package-editor-status",
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: 12.0,
            },
        )
        .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
        .with_layout(Layout {
            padding: 12.0,
            ..Layout::default()
        })
        .with_children([status.finish("package-editor-status-lines")]);
        f.push(summary, h);
        f.space(10.0);
        let targets = plans
            .iter()
            .map(|p| {
                (
                    p.platform.id().into(),
                    format!(
                        "{} {} · {}",
                        p.target_platform(),
                        p.artifact_label,
                        if p.allowed { "可生成" } else { "wrong-host" }
                    ),
                )
            })
            .collect();
        let target_id = self.target_platform.id();
        f.dropdown(
            self,
            "package-editor-target-platform",
            "目标平台",
            targets,
            Some(target_id),
            "选择目标平台",
            true,
        );
        if self.target_platform == RuntimePlatform::Android {
            self.android_fields(f);
        }
        f.space(10.0);
        let engines = GameEngineType::ALL
            .iter()
            .map(|e| {
                (
                    e.id().into(),
                    format!("{} · {}", e.label(), e.runtime_label()),
                )
            })
            .collect();
        let engine_id = self.engine.id();
        f.dropdown(
            self,
            "package-editor-engine",
            "引擎",
            engines,
            Some(engine_id),
            "手动选择引擎",
            true,
        );
        let variants: &[(&str, &str)] = match self.engine {
            GameEngineType::Renpy => &[("renpy-7", "Ren'Py 7"), ("renpy-8", "Ren'Py 8")],
            GameEngineType::RpgRgss => &[
                ("rgss-xp", "RGSS XP"),
                ("rgss-vx", "RGSS VX"),
                ("rgss-vx-ace", "RGSS VX Ace"),
                ("mkxp-z", "mkxp-z"),
            ],
            _ => &[],
        };
        if !variants.is_empty() {
            f.space(12.0);
            let items = std::iter::once(("auto".into(), "自动识别 / 未指定".into()))
                .chain(
                    variants
                        .iter()
                        .map(|(id, label)| ((*id).into(), (*label).into())),
                )
                .collect();
            let variant_id = self.variant.map_or("auto", GameRuntimeVariant::id);
            f.dropdown(
                self,
                "package-editor-runtime-variant",
                "运行时版本",
                items,
                Some(variant_id),
                "自动识别 / 未指定",
                true,
            );
        }
        f.space(14.0);
        let source = if self.unpack.is_some() {
            "正在解压并检查游戏文件"
        } else if self.source_path.is_empty() {
            "未选择游戏文件或目录"
        } else {
            &self.source_path
        };
        let summary_format = TextFormat {
            line_height: Some(16.0 / 12.0),
            letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.4 },
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let (summary, summary_height) = crate::game_launcher_layout::fit_lines(
            f.font,
            f.theme,
            source,
            12.0,
            f.width,
            summary_format,
            3,
        );
        f.push(
            text(
                "package-editor-source-summary",
                &summary,
                12.0,
                ColorRole::OnSurface,
                false,
            )
            .with_text_format(summary_format),
            summary_height,
        );
        f.space(14.0);
        f.button(
            "package-editor-pick-source",
            "选择游戏文件或目录",
            MaterialIcon::FolderOpen,
            self.unpack.is_none() && self.source_picker.is_none(),
        );
        f.space(12.0);
        let current = self.start_file.clone();
        let mut entries = self.candidates.clone();
        if !current.is_empty() && !entries.contains(&current) {
            entries.insert(0, current.clone());
        }
        let items = entries.into_iter().map(|p| (p.clone(), p)).collect();
        let wine = self.engine.uses_wine_compatibility_runtime();
        let searching = self.scan.is_some();
        f.dropdown(
            self,
            "package-editor-start-file",
            if wine {
                "游戏入口 / EXE"
            } else {
                "游戏入口"
            },
            items,
            (!current.is_empty()).then_some(current.as_str()),
            "请选择",
            !searching,
        );
        // Material 3 InputDecorator reserves a 4 dp gap and uses the end
        // inset on both sides of the helper line, independent of its icon.
        f.space(4.0);
        let inset = if DESKTOP_LAYOUT { 14.0 } else { 16.0 };
        let (hint, height) = label(
            f.font,
            f.theme,
            "package-editor-entry-hint",
            if wine {
                if self.target_platform == RuntimePlatform::Android {
                    "Android Wine 直包仅接受真实 PE .exe；已按启动评分自动选择"
                } else {
                    "已按启动评分自动选择 .exe / .bat / .cmd / .com，可手动更换"
                }
            } else {
                "已自动选择当前引擎可消费的最佳入口，可手动更换"
            },
            (f.width - 2.0 * inset).max(1.0),
            12.0,
            16.0,
            false,
        );
        f.push(
            row(
                "package-editor-entry-helper",
                [
                    crate::game_launcher_layout::spacer("package-editor-entry-inset", inset),
                    hint,
                ],
                0.0,
            ),
            height,
        );
    }

    fn android_fields(&self, f: &mut Form<'_>) {
        f.space(8.0);
        f.line("package-editor-android-abi", "Android ABI", true);
        f.space(6.0);
        let wine = self.engine.uses_wine_compatibility_runtime();
        let mut line = Vec::new();
        let mut used = 0.0;
        for abi in [
            AndroidAbi::Arm64V8a,
            AndroidAbi::ArmeabiV7a,
            AndroidAbi::X86_64,
        ] {
            let enabled = !wine || abi.windows_runtime_min_sdk().is_some();
            let id = abi.native_abi();
            let label = if wine && enabled {
                format!(
                    "{id} · {} · API {}+",
                    if abi == AndroidAbi::Arm64V8a {
                        if self.runtime.wine_graphics_driver == "virgl" {
                            "Wine 9.2 / Box64"
                        } else {
                            "Proton 10.0 / Box64"
                        }
                    } else {
                        "Wine 9.2 / Box86"
                    },
                    abi.windows_runtime_min_sdk().unwrap()
                )
            } else {
                id.into()
            };
            let selected = abi == self.abi;
            let w = (measure_styled(f.font, f.theme, &label, 14.0, None, None).width
                + if selected { 48.0 } else { 32.0 })
            .min(f.width);
            if !line.is_empty() && used + w > f.width {
                f.push(
                    row(
                        &format!("package-editor-abi-row-{id}"),
                        std::mem::take(&mut line),
                        8.0,
                    ),
                    36.0,
                );
                f.space(6.0);
                used = 0.0;
            }
            let mut button = AppExpressiveButton::new(
                label,
                if selected {
                    ButtonStyle::Tonal
                } else {
                    ButtonStyle::Outlined
                },
            )
            .width(w)
            .selected(selected)
            .disabled(!enabled);
            if selected {
                button = button.icon(MaterialIcon::Check);
            }
            let mut chip = button.view(format!("package-editor-abi-{id}"));
            chip.layout.height = Some(36.0);
            line.push(chip);
            used += w + 8.0;
        }
        f.push(row("package-editor-abi-last", line, 8.0), 36.0);
        if wine {
            f.space(8.0);
            let (name, detail) = match self.abi {
                AndroidAbi::Arm64V8a if self.runtime.wine_graphics_driver == "virgl" => {
                    ("Wine 9.2 / Box64", "ARM64 glibc · VirGL 23.1.9 · WineD3D")
                }
                AndroidAbi::Arm64V8a => (
                    "Proton 10.0 Game Launcher Modern / Box64",
                    "ARM64 · Box64 · Vulkan",
                ),
                _ => ("Wine 9.2 Legacy / Box86", "仅支持 32 位程序"),
            };
            f.tile(
                "package-editor-wine-runtime-identity",
                name,
                detail,
                MaterialIcon::ViewInArOutlined,
                false,
                None,
            );
        }
        f.space(12.0);
        f.line("package-editor-android-title", "Android 构建参数", true);
        f.space(8.0);
        f.pair(
            "package-editor-versions",
            (
                "package-editor-version-name",
                "versionName",
                &self.version_name,
            ),
            (
                "package-editor-version-code",
                "versionCode",
                &self.version_code,
            ),
        );
        f.space(10.0);
        f.pair(
            "package-editor-sdk",
            ("package-editor-min-sdk", "minSdk", &self.min_sdk),
            ("package-editor-target-sdk", "targetSdk", &self.target_sdk),
        );
        f.space(8.0);
        f.tile("package-editor-build-capability-boundary","构建能力边界（只读）","下列值受内置工具链、签名安全或所选 ABI 模板约束；不会显示可编辑控件，也不会静默保存未实现的值。",MaterialIcon::LockOutline,false,None);
        for &(key, title, detail) in BOUNDARIES {
            let detail = if wine && key.ends_with("abi-runtime") {
                format!(
                    "{detail} 当前 ABI 的最低 minSdk 为 {}。",
                    self.abi.windows_runtime_min_sdk().unwrap_or(24)
                )
            } else {
                detail.to_owned()
            };
            f.tile(key, title, &detail, MaterialIcon::LockOutline, false, None);
        }
    }

    pub(super) fn mount_confirmation(
        &self,
        host: View,
        width: f32,
        height: f32,
        route: &AppMaterialDialogModal,
    ) -> View {
        let viewport = self.dialog_viewport(width, height);
        let name = self
            .archive
            .as_ref()
            .and_then(|(path, _)| path.file_name())
            .unwrap_or_default()
            .to_string_lossy();
        let actions = vec![
            action("package-editor-skip-extract", "取消", false, true),
            action("package-editor-extract", "解压", true, true),
        ];
        let metrics = DialogChildMetrics {
            icon_height: None,
            title_height: TITLE_HEIGHT,
            content_height: 92.0,
            actions_height: BUTTON_HEIGHT.into(),
        };
        let desired = DrawSize::new(
            560.0,
            AppMaterialDialog::intrinsic_height(560.0, metrics, &actions),
        );
        let Some(bounds) = route.geometry(viewport, desired) else {
            return host;
        };
        let title = title_view("package-zip-title", "解压游戏压缩包");
        let note = text(
            "package-zip-note",
            &format!("将 {name} 解压到独立目录，再选择游戏入口。原压缩包会保留。"),
            14.0,
            ColorRole::OnSurfaceVariant,
            false,
        );
        let dialog = AppMaterialDialog {
            semantic_title: "解压游戏压缩包".into(),
            ..AppMaterialDialog::default()
        };
        let child = dialog.view(
            "package-zip",
            Size::new(bounds.body.width() as f32, bounds.body.height() as f32),
            metrics,
            None,
            title,
            note,
            actions,
        );
        route.mount("package-zip", host, child, viewport, desired)
    }
}

// The read-only descriptions come from android_direct_package_parameter_schema.dart.
const BOUNDARIES: &[(&str, &str, &str)] = &[
    (
        "package-editor-boundary-compile-sdk",
        "compileSdk 36",
        "由当前内置 Android 构建工具链固定。",
    ),
    (
        "package-editor-boundary-output-format",
        "APK 输出格式",
        "设备内直接打包当前只生成 APK；AAB/APKS 未实现，必须 fail-closed。",
    ),
    (
        "package-editor-boundary-signing-certificate",
        "当前构建/本机签名证书",
        "私钥不进入编辑器；设备内不能任意替换证书，换机后无法用不同证书覆盖更新。",
    ),
    (
        "package-editor-boundary-output-directory",
        "安全输出目录",
        "设备内先写入应用自有临时目录，签名并校验后再原子发布，不能改为任意路径。",
    ),
    (
        "package-editor-boundary-screen-transform",
        "真实输出自适应",
        "当前 Windows 模板固定启用，避免保存未接入的拉伸模式。",
    ),
    (
        "package-editor-boundary-floating-icon",
        "悬浮球跟随应用图标",
        "由直包运行时固定，并按设备 DPI 圆角裁切。",
    ),
    (
        "package-editor-boundary-abi-runtime",
        "ABI 对应运行时/图形栈/翻译器",
        "由所选 ABI 的内置模板决定，不能组合成不存在的运行时。",
    ),
];

const TARGET_STATUS: &[&str] = &[
    "精简版目标: APK / EXE / Linux bundle / macOS app / iOS app 共用同一 selected game + start-file manifest",
    "Windows host: 可构建 Android 直装 APK 与 Windows EXE; Linux/macOS/iOS 必须 fail-fast 或转到目标主机",
    "Android APK: UI 暴露 arm64-v8a / armeabi-v7a / x86 / x86_64 ABI 合同，实际可运行性按下方引擎资产与 launch evidence 判定",
    "Linux/macOS/iOS: 只允许本端真实工具链打包；macOS/iOS 需要 macOS + Xcode/signing，不生成 placeholder artifact",
    "真实 Windows 游戏：必须由用户选择合法 ZIP/目录或设置测试夹具环境变量；缺少 payload 时 fail-fast，不生成假包",
];

const ABI_STATUS: &[&str] = &[
    "Web/Flutter shell: arm64-v8a 已验证; x86_64 有资产待实测; armeabi-v7a 待 shell 产物; x86 当前工具链无目标产物",
    "KRKR/ONS: 按 APK 实际 ABI 校验; 缺 native 资产时不会伪造可用",
    "EasyRPG: bridge APK 已禁用; 四个 ABI 都需要应用内 native runtime 产物; 当前一键打包只写入 build-slot 状态，不标记为稳定可运行",
    "Native Wine: source route only; Android runtime assets are build slots until native Wine ABI packages are produced; launch evidence is required before stable runnable support",
];
