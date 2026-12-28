//! Name and text composers mounted over the shared Material dialog route.

use std::{
    cell::{Cell, RefCell},
    fmt,
};

use ui_core::{
    ButtonStyle, ColorRole, Command, CornerRadii, Direction, Input, KeyInput, Layout, MaterialIcon,
    Size, TextEditor, TextFormat, UiError, UiTree, View, Widget,
};
use ui_render::{CpuRenderer, Size as DrawSize, TextStyle};

use super::mount::{
    AppDialogAction, AppDialogViewport, AppMaterialDialogModal, AppMaterialModalEvent,
    show_app_material_dialog_with_motion,
};
use super::{
    AppMaterialDialog, AppMaterialDialogMotion, AppMaterialNameDialog, AppMaterialTextInputDialog,
    DialogChildMetrics, DialogPresentation,
};

thread_local! {
    static PROMPT_TEXT_RENDERER: RefCell<CpuRenderer> = RefCell::new({
        let renderer = CpuRenderer::new();
        if cfg!(target_os = "windows") { renderer.with_windows_ui_fonts() } else { renderer }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMaterialPromptConfigError {
    /// Flutter TextField requires a single line when obscureText is enabled.
    ObscuredMultiline,
    /// Flutter TextField requires a positive maxLength when it is specified.
    ZeroMaxLength,
}

impl fmt::Display for AppMaterialPromptConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ObscuredMultiline => "obscured fields cannot be multiline",
            Self::ZeroMaxLength => "max_length must be greater than zero",
        })
    }
}

impl std::error::Error for AppMaterialPromptConfigError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMaterialInputAction {
    Done,
    Newline,
}

/// The host uses this when configuring the platform keyboard and IME.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppMaterialInputConfig {
    pub multiline: bool,
    pub obscure_text: bool,
    pub max_length: Option<usize>,
    pub enable_suggestions: bool,
    pub autocorrect: bool,
    pub action: AppMaterialInputAction,
}

#[derive(Clone)]
pub enum AppMaterialPrompt {
    Name(AppMaterialNameDialog),
    Text(AppMaterialTextInputDialog),
}

#[derive(Clone)]
pub struct AppMaterialPromptModal {
    pub modal: AppMaterialDialogModal,
    pub prompt: AppMaterialPrompt,
}

// Flutter 3.47.8 input_decorator.dart transitions the floating label separately
// from the editor, and keeps the outgoing error while the helper fades in.
const DECORATION_SECONDS: f64 = 0.167;

#[derive(Clone, Debug, Default)]
pub(super) struct InputMotion {
    focus_elapsed: Cell<Option<f64>>,
    outgoing_error: Option<(String, f64)>,
}

impl InputMotion {
    fn label_blend(&self) -> Option<(ColorRole, f32)> {
        let (role, elapsed) = if let Some((_, elapsed)) = &self.outgoing_error {
            (ColorRole::Error, *elapsed)
        } else {
            (ColorRole::OnSurfaceVariant, self.focus_elapsed.get()?)
        };
        if elapsed >= DECORATION_SECONDS {
            return None;
        }
        let progress =
            crate::motion::flutter_cubic(elapsed / DECORATION_SECONDS, 0.4, 0.0, 0.2, 1.0);
        Some((role, (1.0 - progress) as f32))
    }

    fn advance(&mut self, seconds: f64) {
        let elapsed = seconds.max(0.0);
        if let Some(t) = self.focus_elapsed.get() {
            self.focus_elapsed
                .set(Some((t + elapsed).min(DECORATION_SECONDS)));
        }
        if let Some((_, t)) = &mut self.outgoing_error {
            *t += elapsed;
            if *t >= DECORATION_SECONDS {
                self.outgoing_error = None;
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum AppMaterialPromptEvent {
    Changed,
    Submitted(String),
    Cancelled,
    Opened,
    Closed,
    /// Clipboard and other commands that the application host must execute.
    Host(Command),
}

// Submitted and clipboard values can be sensitive; Debug never prints them.
impl fmt::Debug for AppMaterialPromptEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => f.write_str("Changed"),
            Self::Submitted(_) => f.write_str("Submitted(..)"),
            Self::Cancelled => f.write_str("Cancelled"),
            Self::Opened => f.write_str("Opened"),
            Self::Closed => f.write_str("Closed"),
            Self::Host(_) => f.write_str("Host(..)"),
        }
    }
}

impl fmt::Debug for AppMaterialPromptModal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppMaterialPromptModal")
            .field("modal", &self.modal)
            .finish_non_exhaustive()
    }
}

impl AppMaterialNameDialog {
    pub const PREFERRED_WIDTH: f64 = 328.0;

    pub fn into_modal(
        self,
        presentation: DialogPresentation,
        reduce_motion: bool,
        previous_focus: Option<String>,
    ) -> AppMaterialPromptModal {
        self.into_modal_with_motion(
            presentation,
            reduce_motion,
            previous_focus,
            AppMaterialDialogMotion::Spatial,
        )
    }

    /// Opens a name prompt with the requested shared dialog motion.
    pub fn into_modal_with_motion(
        self,
        presentation: DialogPresentation,
        reduce_motion: bool,
        previous_focus: Option<String>,
        motion: AppMaterialDialogMotion,
    ) -> AppMaterialPromptModal {
        let mut modal = show_app_material_dialog_with_motion(
            presentation,
            reduce_motion,
            previous_focus,
            motion,
        );
        if !reduce_motion {
            modal.input_motion = Some(Box::default());
        }
        AppMaterialPromptModal {
            modal,
            prompt: AppMaterialPrompt::Name(self),
        }
    }
}

impl AppMaterialTextInputDialog {
    pub const PREFERRED_WIDTH: f64 = 280.0;

    pub fn try_into_modal(
        self,
        presentation: DialogPresentation,
        reduce_motion: bool,
        previous_focus: Option<String>,
    ) -> Result<AppMaterialPromptModal, AppMaterialPromptConfigError> {
        self.try_into_modal_with_motion(
            presentation,
            reduce_motion,
            previous_focus,
            AppMaterialDialogMotion::Spatial,
        )
    }

    /// Capture the host's dialog preference at presentation, just like name prompts.
    pub fn try_into_modal_with_motion(
        self,
        presentation: DialogPresentation,
        reduce_motion: bool,
        previous_focus: Option<String>,
        motion: AppMaterialDialogMotion,
    ) -> Result<AppMaterialPromptModal, AppMaterialPromptConfigError> {
        if self.obscure_text && self.multiline {
            return Err(AppMaterialPromptConfigError::ObscuredMultiline);
        }
        if self.max_length == Some(0) {
            return Err(AppMaterialPromptConfigError::ZeroMaxLength);
        }
        let mut modal = show_app_material_dialog_with_motion(
            presentation,
            reduce_motion,
            previous_focus,
            motion,
        );
        if !reduce_motion {
            modal.input_motion = Some(Box::default());
        }
        Ok(AppMaterialPromptModal {
            modal,
            prompt: AppMaterialPrompt::Text(self),
        })
    }
}

impl AppMaterialPromptModal {
    pub fn input_config(&self) -> AppMaterialInputConfig {
        let (multiline, obscure_text, max_length) = match &self.prompt {
            AppMaterialPrompt::Name(_) => (false, false, None),
            AppMaterialPrompt::Text(dialog) => {
                (dialog.multiline, dialog.obscure_text, dialog.max_length)
            }
        };
        AppMaterialInputConfig {
            multiline,
            obscure_text,
            max_length,
            enable_suggestions: !obscure_text,
            autocorrect: !obscure_text,
            action: if multiline {
                AppMaterialInputAction::Newline
            } else {
                AppMaterialInputAction::Done
            },
        }
    }

    /// Reconcile this view after every event and animation frame.
    pub fn mount(&self, base: &str, host: View, viewport: AppDialogViewport) -> View {
        PROMPT_TEXT_RENDERER.with(|renderer| {
            self.mount_measured(base, host, viewport, &mut renderer.borrow_mut(), 1.0)
        })
    }

    /// Use the host's retained renderer and text scale for the same typography as painting.
    pub fn mount_measured(
        &self,
        base: &str,
        host: View,
        viewport: AppDialogViewport,
        renderer: &mut CpuRenderer,
        text_scale: f32,
    ) -> View {
        let desktop = self.modal.route.presentation == DialogPresentation::Desktop;
        let (title, label, value, error, multiline, obscure, limit, cancel, confirm, is_name) =
            match &self.prompt {
                AppMaterialPrompt::Name(dialog) => (
                    dialog.title.as_str(),
                    dialog.label.as_str(),
                    dialog.text.as_str(),
                    dialog.error.as_deref(),
                    false,
                    false,
                    None,
                    dialog.cancel_label.as_str(),
                    dialog.confirm_label.as_str(),
                    true,
                ),
                AppMaterialPrompt::Text(dialog) => (
                    dialog.title.as_str(),
                    dialog.label.as_str(),
                    dialog.text.as_str(),
                    dialog.error.as_deref(),
                    dialog.multiline,
                    dialog.obscure_text,
                    dialog.max_length,
                    dialog.cancel_label.as_str(),
                    dialog.confirm_label.as_str(),
                    false,
                ),
            };
        let preferred_width = if is_name {
            AppMaterialNameDialog::PREFERRED_WIDTH
        } else {
            AppMaterialTextInputDialog::PREFERRED_WIDTH
        };
        let probe = DrawSize::new(preferred_width, 0.0);
        let Some(width_snapshot) = self.modal.geometry(viewport, probe) else {
            return self.modal.mount(
                base,
                host,
                View::group(format!("{base}/dialog"), []),
                viewport,
                probe,
            );
        };
        let base_field_height = if desktop { 32.0 } else { 56.0 };
        let field_height = if multiline {
            let font_size = if desktop { 14.0 } else { 16.0 };
            let line_height_dp = if desktop { 20.0 } else { 24.0 };
            let horizontal = if desktop {
                (10.0 + 4.0) * 2.0
            } else {
                (12.0 + 4.0) * 2.0
            };
            let width = (width_snapshot.body.width() - 48.0 - horizontal).max(1.0) as f32;
            let size = font_size * text_scale;
            let style = TextStyle {
                line_height: Some(line_height_dp / font_size),
                ..TextStyle::new(size)
            };
            let line_height = f64::from(line_height_dp * text_scale);
            let measured = renderer
                .measure_styled_paragraph(value, style, width)
                .height;
            base_field_height
                + (f64::from(measured).clamp(line_height * 2.0, line_height * 4.0) - line_height)
        } else {
            base_field_height
        };
        let helper = if let Some(error) = error {
            Some((error, ColorRole::Error))
        } else if is_name {
            Some((
                "确认前在弹窗内完成校验，错误时保持打开。",
                ColorRole::OnSurfaceVariant,
            ))
        } else {
            None
        };
        let subtext_line = 16.0 * f64::from(text_scale);
        let extra = if helper.is_some() || limit.is_some() {
            subtext_line + 4.0
        } else {
            0.0
        };
        let content_height = field_height + extra;
        let icon_height = if is_name && !desktop {
            Some(24.0)
        } else {
            None
        };
        let title_height = if desktop { 28.0 } else { 32.0 };
        let action_height = if desktop { 32.0 } else { 40.0 };
        let title_format = if desktop {
            TextFormat {
                font_size: Some(20.0),
                weight: 600.0,
                line_height: Some(28.0 / 20.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }
        } else {
            TextFormat {
                font_size: Some(24.0),
                line_height: Some(32.0 / 24.0),
                ..TextFormat::default()
            }
        };
        let subtext_format = TextFormat {
            font_size: Some(12.0),
            line_height: Some(16.0 / 12.0),
            ..TextFormat::default()
        };
        let button_format = if desktop {
            TextFormat {
                font_size: Some(13.0),
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }
        } else {
            TextFormat {
                font_size: Some(14.0),
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                ..TextFormat::default()
            }
        };
        let metrics = DialogChildMetrics {
            icon_height,
            title_height,
            content_height,
            actions_height: action_height,
        };
        let actions = vec![
            AppDialogAction {
                view: View::button(format!("{base}/cancel"), cancel, ButtonStyle::Text)
                    .with_text_format(button_format),
                width: button_width(renderer, cancel, text_scale, desktop, ButtonStyle::Text),
            },
            AppDialogAction {
                view: View::button(format!("{base}/confirm"), confirm, ButtonStyle::Filled)
                    .with_text_format(button_format),
                width: button_width(renderer, confirm, text_scale, desktop, ButtonStyle::Filled),
            },
        ];
        let height = AppMaterialDialog::intrinsic_height(
            width_snapshot.body.width() as f32,
            metrics,
            &actions,
        );
        let intrinsic = DrawSize::new(preferred_width, height);
        let Some(snapshot) = self.modal.geometry(viewport, intrinsic) else {
            return self.modal.mount(
                base,
                host,
                View::group(format!("{base}/dialog"), []),
                viewport,
                intrinsic,
            );
        };
        let size = Size::new(
            snapshot.body.width().max(0.0) as f32,
            snapshot.body.height().max(0.0) as f32,
        );
        let icon = icon_height.map(|_| {
            View::group(
                format!("{base}/icon-row"),
                [
                    View::group(format!("{base}/icon-start"), [])
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Layout::default()
                        })
                        .with_semantics_excluded(),
                    folder_icon(format!("{base}/icon"), ColorRole::Secondary),
                    View::group(format!("{base}/icon-end"), [])
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Layout::default()
                        })
                        .with_semantics_excluded(),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                ..Layout::default()
            })
        });
        let title_view = if is_name && desktop {
            View::group(
                format!("{base}/title-row"),
                [
                    folder_icon(format!("{base}/title-icon"), ColorRole::DefaultIcon),
                    styled_text(
                        format!("{base}/title-text"),
                        title,
                        20.0,
                        ColorRole::OnSurface,
                        title_format,
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                ..Layout::default()
            })
        } else {
            styled_text(
                format!("{base}/title-text"),
                title,
                if desktop { 20.0 } else { 24.0 },
                ColorRole::OnSurface,
                title_format,
            )
        };
        let shown = if obscure {
            mask(value)
        } else {
            value.to_owned()
        };
        let field_format = TextFormat {
            font_size: Some(if desktop { 14.0 } else { 16.0 }),
            weight: 400.0,
            line_height: Some(if desktop { 20.0 / 14.0 } else { 24.0 / 16.0 }),
            platform_even_leading: true,
            color_blend: error.map(|_| (ColorRole::Error, 1.0)),
            input_label_blend: self
                .modal
                .input_motion
                .as_deref()
                .and_then(InputMotion::label_blend),
            ..TextFormat::default()
        };
        let field_radii = CornerRadii {
            top_left: 16.0,
            top_right: 16.0,
            bottom_right: 16.0,
            bottom_left: 16.0,
        };
        let field_children = vec![
            View::new(
                format!("{base}/field"),
                Widget::Input {
                    label: label.into(),
                    value: shown,
                    hint: String::new(),
                    multiline,
                },
            )
            .with_layout(Layout {
                height: Some(field_height as f32),
                ..Layout::default()
            })
            .with_text_format(field_format)
            .with_filled_input(field_radii),
        ];
        let mut content = vec![
            View::group(format!("{base}/field-frame"), field_children).with_layout(Layout {
                height: Some(field_height as f32),
                ..Layout::default()
            }),
        ];
        if helper.is_some() || limit.is_some() {
            let input_inset = if desktop { 14.0 } else { 16.0 };
            let mut bottom = vec![spacer(format!("{base}/bottom-start"), input_inset)];
            let has_helper = helper.is_some();
            if let Some((message, color)) = helper {
                let mut current = styled_text(
                    format!("{base}/helper"),
                    message,
                    12.0,
                    color,
                    subtext_format,
                );
                if let Some(max_length) = limit {
                    // InputDecorator aligns the helper and counter baselines,
                    // including when they use different fallback fonts.
                    let style = TextStyle {
                        line_height: subtext_format.line_height,
                        ..TextStyle::new(12.0 * text_scale)
                    };
                    let counter = format!("{}/{}", grapheme_count(value), max_length);
                    let delta = renderer.measure_even_baseline(&counter, style)
                        - renderer.measure_even_baseline(message, style);
                    current = current.with_translation(0.0, delta);
                }
                if color != ColorRole::Error
                    && let Some((previous, elapsed)) = self
                        .modal
                        .input_motion
                        .as_deref()
                        .and_then(|motion| motion.outgoing_error.as_ref())
                {
                    let t = (*elapsed / DECORATION_SECONDS) as f32;
                    let old = styled_text(
                        format!("{base}/outgoing-error"),
                        previous,
                        12.0,
                        ColorRole::Error,
                        subtext_format,
                    )
                    .with_layout(Layout {
                        absolute: Some(ui_core::AbsolutePosition::default()),
                        ..Layout::default()
                    })
                    .with_translation(0.0, -0.25 * t * subtext_line as f32)
                    .with_semantics_excluded();
                    // A fully opaque child is painted directly by Flutter.
                    let old = if t == 0.0 {
                        old
                    } else {
                        old.with_opacity(1.0 - t)
                    };
                    current = View::group(
                        format!("{base}/helper-stack"),
                        [current.with_opacity(t), old],
                    );
                }
                bottom.push(current.with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }));
            } else {
                bottom.push(
                    View::group(format!("{base}/helper-spacer"), [])
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Layout::default()
                        })
                        .with_semantics_excluded(),
                );
            }
            if has_helper && limit.is_some() {
                bottom.push(spacer(format!("{base}/bottom-gap"), 16.0));
            }
            if let Some(limit) = limit {
                bottom.push(styled_text(
                    format!("{base}/counter"),
                    &format!("{}/{}", grapheme_count(value), limit),
                    12.0,
                    ColorRole::OnSurfaceVariant,
                    subtext_format,
                ));
            }
            bottom.push(spacer(format!("{base}/bottom-end"), input_inset));
            content.push(
                View::group(format!("{base}/field-bottom"), bottom).with_layout(Layout {
                    direction: Direction::Row,
                    height: Some(subtext_line as f32),
                    ..Layout::default()
                }),
            );
        }
        let content = View::group(format!("{base}/input-content"), content).with_layout(Layout {
            gap: 4.0,
            ..Layout::default()
        });
        let dialog = AppMaterialDialog {
            semantic_title: title.into(),
            scroll_offset: 0.0,
        }
        .view(base, size, metrics, icon, title_view, content, actions);
        self.modal.mount(base, host, dialog, viewport, intrinsic)
    }

    pub fn focus_initial(&self, tree: &mut UiTree, base: &str) -> Result<(), UiError> {
        self.modal
            .focus_initial(tree, base, Some(&format!("{base}/field")))?;
        if let Some(motion) = &self.modal.input_motion
            && motion.focus_elapsed.get().is_none()
        {
            motion.focus_elapsed.set(Some(0.0));
        }
        Ok(())
    }

    /// After `Cancelled` or `Submitted`, reconcile the exiting route before
    /// restoring focus. If already closed, reconcile the host without it first.
    pub fn restore_focus(&self, tree: &mut UiTree) -> Result<(), UiError> {
        self.modal.restore_focus(tree)
    }

    pub fn advance(&mut self, seconds: f64) -> Vec<AppMaterialPromptEvent> {
        if let Some(motion) = &mut self.modal.input_motion {
            motion.advance(seconds);
        }
        translate(self.modal.advance(seconds), false)
    }

    pub fn is_animating(&self) -> bool {
        self.modal.is_animating()
            || (self.modal.blocks_host_input()
                && self
                    .modal
                    .input_motion
                    .as_deref()
                    .is_some_and(|motion| motion.label_blend().is_some()))
    }

    pub fn system_back(&mut self) -> Vec<AppMaterialPromptEvent> {
        translate(self.modal.system_back(), true)
    }

    pub fn dispatch_input(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        input: Input,
    ) -> Result<Vec<AppMaterialPromptEvent>, UiError> {
        if !self.modal.blocks_host_input() {
            let events = self.modal.dispatch_input(tree, base, input)?;
            return Ok(translate(events, false));
        }
        if !self.modal.has_modal_focus(tree, base) {
            self.focus_initial(tree, base)?;
        }
        let field = format!("{base}/field");
        let snapshot = tree.snapshot(0);
        let focused = snapshot
            .nodes
            .iter()
            .find(|node| node.key == field && node.focused);
        let multiline = matches!(&self.prompt, AppMaterialPrompt::Text(dialog) if dialog.multiline);
        if focused.is_some_and(|node| node.preedit.as_deref().is_none_or(str::is_empty))
            && !multiline
            && matches!(
                &input,
                Input::Key {
                    key: KeyInput::Enter,
                    ..
                }
            )
        {
            return self.submit_with_tree(tree, &field);
        }
        let obscure =
            matches!(&self.prompt, AppMaterialPrompt::Text(dialog) if dialog.obscure_text);
        if obscure && focused.is_some() {
            let old = self.error_message().cloned();
            if let Some(result) = self.dispatch_obscured(tree, base, input.clone()) {
                self.remember_cleared_error(old);
                return result;
            }
        }
        if let (Some(node), AppMaterialPrompt::Text(dialog)) = (focused, &self.prompt) {
            if let Some(limit) = dialog.max_length {
                if rejects_full_edit(&dialog.text, node.selection, &input, limit, multiline) {
                    return Ok(Vec::new());
                }
            }
        }
        let events = self.modal.dispatch_input(tree, base, input)?;
        let mut output = Vec::new();
        for event in events {
            match event {
                AppMaterialModalEvent::Command(Command::ChangeText { key, value })
                    if key == field =>
                {
                    self.set_text(value);
                    output.push(AppMaterialPromptEvent::Changed);
                }
                AppMaterialModalEvent::Command(Command::Cut { key, text, value })
                    if key == field =>
                {
                    self.set_text(value.clone());
                    output.push(AppMaterialPromptEvent::Changed);
                    output.push(AppMaterialPromptEvent::Host(Command::Cut {
                        key,
                        text,
                        value,
                    }));
                }
                AppMaterialModalEvent::Command(Command::Click { key })
                    if key == format!("{base}/confirm") =>
                {
                    output.extend(self.submit_with_tree(tree, &field)?)
                }
                AppMaterialModalEvent::Command(Command::Click { key })
                    if key == format!("{base}/cancel") =>
                {
                    output.extend(translate(self.modal.dismiss(), true))
                }
                AppMaterialModalEvent::Command(command) => {
                    output.push(AppMaterialPromptEvent::Host(command))
                }
                event => output.extend(translate(vec![event], true)),
            }
        }
        Ok(output)
    }

    fn submit_with_tree(
        &mut self,
        tree: &mut UiTree,
        field: &str,
    ) -> Result<Vec<AppMaterialPromptEvent>, UiError> {
        let events = self.submit();
        if self.modal.blocks_host_input()
            && events
                .iter()
                .all(|event| matches!(event, AppMaterialPromptEvent::Changed))
        {
            tree.focus(field)?;
        }
        Ok(events)
    }

    fn error_message(&self) -> Option<&String> {
        match &self.prompt {
            AppMaterialPrompt::Name(dialog) => dialog.error.as_ref(),
            AppMaterialPrompt::Text(dialog) => dialog.error.as_ref(),
        }
    }

    fn remember_cleared_error(&mut self, previous: Option<String>) {
        if let Some(message) = previous
            && self.error_message().is_none()
            && let Some(motion) = &mut self.modal.input_motion
        {
            motion.outgoing_error = Some((message, 0.0));
        }
    }

    fn set_text(&mut self, value: String) {
        let old = self.error_message().cloned();
        match &mut self.prompt {
            AppMaterialPrompt::Name(dialog) => dialog.set_text(value),
            AppMaterialPrompt::Text(dialog) => {
                let value = dialog
                    .max_length
                    .map_or(value.clone(), |limit| truncate(&value, limit));
                dialog.set_text(value);
            }
        }
        self.remember_cleared_error(old);
    }

    /// 辅助技术写入必须经弹窗处理，避免密码明文进入界面树。
    pub fn semantic_set_text(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        value: String,
    ) -> Result<Vec<AppMaterialPromptEvent>, UiError> {
        if !self.modal.blocks_host_input() {
            return Ok(Vec::new());
        }
        tree.focus(&format!("{base}/field"))?;
        tree.input(Input::Key {
            key: KeyInput::A,
            shift: false,
            shortcut: true,
        });
        let input = if value.is_empty() {
            Input::Key {
                key: KeyInput::Delete,
                shift: false,
                shortcut: false,
            }
        } else {
            Input::Text(value)
        };
        self.dispatch_input(tree, base, input)
    }

    /// 将辅助技术触发的确认或取消操作交给同一弹窗状态机。
    pub fn semantic_activate(
        &mut self,
        base: &str,
        key: &str,
    ) -> Option<Vec<AppMaterialPromptEvent>> {
        if !self.modal.blocks_host_input() {
            return None;
        }
        if key == format!("{base}/confirm") {
            Some(self.submit())
        } else if key == format!("{base}/cancel") {
            Some(translate(self.modal.dismiss(), true))
        } else {
            None
        }
    }

    /// Accessibility activation with the retained tree, so an invalid confirm
    /// restores focus to the editor just like the IME and button paths.
    pub fn semantic_activate_with_tree(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        key: &str,
    ) -> Option<Result<Vec<AppMaterialPromptEvent>, UiError>> {
        if !self.modal.blocks_host_input() {
            return None;
        }
        if key == format!("{base}/confirm") {
            Some(self.submit_with_tree(tree, &format!("{base}/field")))
        } else if key == format!("{base}/cancel") {
            Some(Ok(translate(self.modal.dismiss(), true)))
        } else {
            None
        }
    }

    fn submit(&mut self) -> Vec<AppMaterialPromptEvent> {
        if let Some(motion) = &mut self.modal.input_motion {
            motion.outgoing_error = None;
        }
        let value = match &mut self.prompt {
            AppMaterialPrompt::Name(dialog) => dialog.submit(),
            AppMaterialPrompt::Text(dialog) => dialog.submit(),
        };
        match value {
            Some(value) => {
                let mut events = vec![AppMaterialPromptEvent::Submitted(value)];
                events.extend(translate(self.modal.dismiss(), false));
                events
            }
            None => vec![AppMaterialPromptEvent::Changed],
        }
    }

    /// Mask the retained UiTree value, selection, IME preedit, and clipboard.
    fn dispatch_obscured(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        input: Input,
    ) -> Option<Result<Vec<AppMaterialPromptEvent>, UiError>> {
        let field = format!("{base}/field");
        let frame = tree.snapshot(0);
        let node = frame
            .nodes
            .iter()
            .find(|node| node.key == field && node.focused)?;
        let AppMaterialPrompt::Text(dialog) = &mut self.prompt else {
            return None;
        };
        let boundaries = grapheme_boundaries(&dialog.text);
        let [start, end] = node.selection.unwrap_or([node.caret.unwrap_or(0); 2]);
        let start = (start / '•'.len_utf8()).min(boundaries.len() - 1);
        let end = (end / '•'.len_utf8()).min(boundaries.len() - 1);
        match input {
            Input::Composition(value) => {
                tree.input(Input::Composition(mask(&value)));
                Some(Ok(Vec::new()))
            }
            Input::Key {
                key: KeyInput::C | KeyInput::X,
                shortcut: true,
                ..
            } => Some(Ok(Vec::new())),
            Input::Text(value) => {
                let filtered: String = value
                    .chars()
                    .filter(|c| !c.is_control() || (dialog.multiline && *c == '\n'))
                    .collect();
                if filtered.is_empty() {
                    return Some(Ok(Vec::new()));
                }
                let selection_collapsed = start == end;
                let begin = start * '•'.len_utf8();
                let end = end * '•'.len_utf8();
                let caret = begin + filtered.len();
                Some(apply_obscured_edit(
                    dialog,
                    tree,
                    &field,
                    begin,
                    end,
                    &filtered,
                    caret,
                    caret,
                    selection_collapsed,
                ))
            }
            Input::ReplaceTextRange {
                start: begin,
                end: finish,
                text,
                anchor,
                caret,
            } => Some(apply_obscured_edit(
                dialog,
                tree,
                &field,
                begin,
                finish,
                &text,
                anchor,
                caret,
                start == end,
            )),
            Input::Key {
                key: key @ (KeyInput::Backspace | KeyInput::Delete),
                ..
            } => {
                let (from, to) = if start != end {
                    (start, end)
                } else if key == KeyInput::Backspace {
                    (start.saturating_sub(1), end)
                } else {
                    (start, (end + 1).min(boundaries.len() - 1))
                };
                if from == to {
                    return Some(Ok(Vec::new()));
                }
                let begin = from * '•'.len_utf8();
                let finish = to * '•'.len_utf8();
                Some(apply_obscured_edit(
                    dialog,
                    tree,
                    &field,
                    begin,
                    finish,
                    "",
                    begin,
                    begin,
                    start == end,
                ))
            }
            _ => None,
        }
    }
}

/// 密码替换只把掩码交给 UiTree。范围和选区均以当前掩码的 UTF-8 字节计。
fn apply_obscured_edit(
    dialog: &mut AppMaterialTextInputDialog,
    tree: &mut UiTree,
    field: &str,
    start: usize,
    end: usize,
    replacement: &str,
    anchor: usize,
    caret: usize,
    selection_collapsed: bool,
) -> Result<Vec<AppMaterialPromptEvent>, UiError> {
    let invalid = || UiError::InvalidProperty {
        key: field.to_owned(),
        property: "obscured text range or selection",
    };
    let old_mask = mask(&dialog.text);
    let bullet_bytes = '•'.len_utf8();
    let boundaries = grapheme_boundaries(&dialog.text);
    if start > end || end > old_mask.len() || start % bullet_bytes != 0 || end % bullet_bytes != 0 {
        return Err(invalid());
    }
    if replacement
        .chars()
        .any(|ch| ch.is_control() && !(dialog.multiline && ch == '\n'))
    {
        return Err(invalid());
    }
    let mut candidate = dialog.text.clone();
    candidate.replace_range(
        boundaries[start / bullet_bytes]..boundaries[end / bullet_bytes],
        replacement,
    );
    let mut proposed_display = old_mask.clone();
    proposed_display.replace_range(start..end, replacement);
    let anchor_index = grapheme_count(proposed_display.get(..anchor).ok_or_else(invalid)?);
    let caret_index = grapheme_count(proposed_display.get(..caret).ok_or_else(invalid)?);
    if let Some(limit) = dialog.max_length {
        if grapheme_count(&candidate) > limit {
            if grapheme_count(&dialog.text) == limit && selection_collapsed {
                tree.input(Input::Composition(String::new()));
                return Ok(Vec::new());
            }
            candidate = truncate(&candidate, limit);
        }
    }
    let count = grapheme_count(&candidate);
    let shown = mask(&candidate);
    let masked_anchor = anchor_index.min(count) * bullet_bytes;
    let masked_caret = caret_index.min(count) * bullet_bytes;
    // 更新编辑器选区与预编辑状态，返回命令只含掩码。
    tree.input(Input::ReplaceTextRange {
        start: 0,
        end: old_mask.len(),
        text: shown,
        anchor: masked_anchor,
        caret: masked_caret,
    });
    if candidate == dialog.text {
        return Ok(Vec::new());
    }
    dialog.set_text(candidate);
    Ok(vec![AppMaterialPromptEvent::Changed])
}

/// 已达到上限且未选择文本时，Flutter 拒绝超出上限的新增内容。
fn rejects_full_edit(
    value: &str,
    selection: Option<[usize; 2]>,
    input: &Input,
    limit: usize,
    multiline: bool,
) -> bool {
    let [selection_start, selection_end] = selection.unwrap_or([value.len(), value.len()]);
    if selection_start != selection_end || grapheme_count(value) != limit {
        return false;
    }
    let (start, end, replacement) = match input {
        Input::Text(text) => (
            selection_start,
            selection_end,
            text.chars()
                .filter(|ch| !ch.is_control() || (multiline && *ch == '\n'))
                .collect::<String>(),
        ),
        Input::ReplaceTextRange {
            start, end, text, ..
        } => (*start, *end, text.clone()),
        Input::Key {
            key: KeyInput::Enter,
            ..
        } if multiline => (selection_start, selection_end, "\n".into()),
        _ => return false,
    };
    if value.get(start..end).is_none() {
        return false;
    }
    let mut proposed = value.to_owned();
    proposed.replace_range(start..end, &replacement);
    grapheme_count(&proposed) > limit
}

fn translate(events: Vec<AppMaterialModalEvent>, cancelled: bool) -> Vec<AppMaterialPromptEvent> {
    events
        .into_iter()
        .filter_map(|event| match event {
            AppMaterialModalEvent::Command(command) => Some(AppMaterialPromptEvent::Host(command)),
            AppMaterialModalEvent::DismissStarted if cancelled => {
                Some(AppMaterialPromptEvent::Cancelled)
            }
            AppMaterialModalEvent::DismissStarted => None,
            AppMaterialModalEvent::Opened => Some(AppMaterialPromptEvent::Opened),
            AppMaterialModalEvent::Closed => Some(AppMaterialPromptEvent::Closed),
        })
        .collect()
}

fn folder_icon(key: String, color: ColorRole) -> View {
    View::new(
        key,
        Widget::Icon {
            icon: MaterialIcon::CreateNewFolderOutlined,
            size: 24.0,
            color,
        },
    )
    .with_semantics_excluded()
}

fn styled_text(key: String, value: &str, size: f32, color: ColorRole, format: TextFormat) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(format)
}

fn spacer(key: String, width: f32) -> View {
    View::group(key, [])
        .with_layout(Layout {
            width: Some(width),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

fn button_width(
    renderer: &mut CpuRenderer,
    label: &str,
    text_scale: f32,
    desktop: bool,
    style: ButtonStyle,
) -> f32 {
    let filled = style == ButtonStyle::Filled;
    let (font_size, line_height, weight, horizontal, minimum) = if desktop {
        (
            13.0,
            18.0,
            400.0_f32,
            if filled { 12.0 } else { 10.0 },
            32.0_f64,
        )
    } else {
        (
            14.0,
            20.0,
            500.0_f32,
            scaled_button_padding(if filled { 24.0 } else { 12.0 }, text_scale),
            64.0_f64,
        )
    };
    let size = font_size * text_scale;
    let format = TextStyle {
        weight,
        line_height: Some(line_height / font_size),
        ..TextStyle::new(size)
    };
    let text = renderer.measure_styled_text(label, format).width;
    (text + (2.0 * horizontal) as f32).max(minimum as f32)
}

fn scaled_button_padding(base: f64, text_scale: f32) -> f64 {
    let scale = f64::from(text_scale.max(0.0));
    if scale <= 1.0 {
        base
    } else if scale < 2.0 {
        base + (base / 2.0 - base) * (scale - 1.0)
    } else if scale < 3.0 {
        base / 2.0 + (base / 4.0 - base / 2.0) * (scale - 2.0)
    } else {
        base / 4.0
    }
}

fn grapheme_boundaries(value: &str) -> Vec<usize> {
    let mut editor = TextEditor::at_end(value);
    let mut result = vec![value.len()];
    while editor.caret() > 0 {
        let previous = editor.previous(value);
        editor.move_to(value, previous, false);
        result.push(previous);
    }
    result.reverse();
    result
}

fn grapheme_count(value: &str) -> usize {
    grapheme_boundaries(value).len() - 1
}
fn mask(value: &str) -> String {
    "•".repeat(grapheme_count(value))
}
fn truncate(value: &str, limit: usize) -> String {
    let boundaries = grapheme_boundaries(value);
    value[..boundaries[limit.min(boundaries.len() - 1)]].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_tree(viewport: AppDialogViewport) -> (View, UiTree, Option<String>) {
        let host = View::button("previous", "打开", ButtonStyle::Text);
        let mut tree = UiTree::default();
        tree.reconcile(host.clone()).unwrap();
        tree.layout(viewport.size, |_, _, _| Size::default())
            .unwrap();
        tree.focus("previous").unwrap();
        let previous = AppMaterialDialogModal::previous_focus_from(&tree);
        (host, tree, previous)
    }

    fn mount_prompt(
        prompt: &AppMaterialPromptModal,
        host: &View,
        tree: &mut UiTree,
        viewport: AppDialogViewport,
    ) {
        tree.reconcile(prompt.mount("prompt", host.clone(), viewport))
            .unwrap();
        tree.layout(viewport.size, |_, _, _| Size::default())
            .unwrap();
    }

    fn prompt_text(prompt: &AppMaterialPromptModal) -> &str {
        match &prompt.prompt {
            AppMaterialPrompt::Name(dialog) => &dialog.text,
            AppMaterialPrompt::Text(dialog) => &dialog.text,
        }
    }

    fn prompt_error(prompt: &AppMaterialPromptModal) -> Option<&str> {
        match &prompt.prompt {
            AppMaterialPrompt::Name(dialog) => dialog.error.as_deref(),
            AppMaterialPrompt::Text(dialog) => dialog.error.as_deref(),
        }
    }

    fn field_focused(tree: &UiTree) -> bool {
        tree.snapshot(0)
            .nodes
            .iter()
            .any(|node| node.key == "prompt/field" && node.focused)
    }

    fn key(key: KeyInput) -> Input {
        Input::Key {
            key,
            shift: false,
            shortcut: false,
        }
    }

    #[test]
    fn prompt_uses_actual_wrapping_and_selected_motion() {
        let viewport = AppDialogViewport::new(Size::new(400.0, 800.0));
        let mut renderer = CpuRenderer::new();
        assert!(
            button_width(&mut renderer, "WWWWWWWW", 1.0, true, ButtonStyle::Filled)
                > button_width(&mut renderer, "iiiiiiii", 1.0, true, ButtonStyle::Filled)
        );
        let mut measure = |count: usize, scale| {
            let mut field = AppMaterialTextInputDialog::new("Title", "Label");
            field.multiline = true;
            field.set_text("word ".repeat(count));
            let prompt = field
                .try_into_modal(DialogPresentation::Mobile, true, None)
                .unwrap();
            let root = prompt.mount_measured(
                "prompt",
                View::group("host", []),
                viewport,
                &mut renderer,
                scale,
            );
            let mut tree = UiTree::default();
            tree.reconcile(root).unwrap();
            tree.layout(viewport.size, |_, _, _| Size::default())
                .unwrap();
            tree.snapshot(0)
                .nodes
                .iter()
                .find(|n| n.key == "prompt/field")
                .unwrap()
                .bounds
                .height
        };
        let short = measure(1, 1.0);
        let wrapped = measure(60, 1.0);
        assert!(wrapped > short);
        assert_eq!(measure(120, 1.0), wrapped);
        assert!(measure(60, 1.5) > wrapped);
        let mut name = AppMaterialNameDialog::new("Title", "Name", "Cancel", "OK")
            .into_modal_with_motion(
                DialogPresentation::Desktop,
                false,
                None,
                AppMaterialDialogMotion::MaterialReference,
            );
        assert!(name.advance(0.149).is_empty());
        assert_eq!(name.advance(0.002), vec![AppMaterialPromptEvent::Opened]);
    }

    #[test]
    fn prompts_wrap_actions_and_return_exit_input_to_host() {
        let viewport = AppDialogViewport::new(Size::new(320.0, 800.0));
        let label = "long action label";
        let name = AppMaterialNameDialog::new("Name", "Name", label, label).into_modal(
            DialogPresentation::Mobile,
            false,
            Some("previous".into()),
        );
        let mut text = AppMaterialTextInputDialog::new("Text", "Text");
        text.cancel_label = label.into();
        text.confirm_label = label.into();
        let text = text
            .try_into_modal(DialogPresentation::Mobile, false, Some("previous".into()))
            .unwrap();
        for mut prompt in [name, text] {
            let host = View::button("previous", "Open", ButtonStyle::Text);
            let mut tree = UiTree::default();
            tree.reconcile(host.clone()).unwrap();
            tree.layout(viewport.size, |_, _, _| Size::default())
                .unwrap();
            tree.focus("previous").unwrap();
            let spatial = crate::motion::AppMotionTokens::DEFAULT_SPATIAL_DURATION.as_secs_f64();
            assert!(prompt.advance(spatial - 0.001).is_empty());
            assert_eq!(prompt.advance(0.002), vec![AppMaterialPromptEvent::Opened]);
            let reconcile = |prompt: &AppMaterialPromptModal, tree: &mut UiTree| {
                tree.reconcile(prompt.mount("prompt", host.clone(), viewport))
                    .unwrap();
                tree.layout(viewport.size, |_, _, _| Size::default())
                    .unwrap();
            };
            reconcile(&prompt, &mut tree);
            prompt.focus_initial(&mut tree, "prompt").unwrap();
            let snapshot = tree.snapshot(0);
            let node = |key: &str| snapshot.nodes.iter().find(|node| node.key == key).unwrap();
            let dialog = node("prompt/dialog");
            let scroll = node("prompt/content-scroll");
            let field = node("prompt/field");
            let cancel = node("prompt/cancel");
            let confirm = node("prompt/confirm");
            assert_eq!(dialog.bounds.width, 240.0);
            assert_eq!(scroll.max_scroll_dp, 0.0);
            assert!(field.bounds.bottom() <= cancel.bounds.y);
            assert_eq!(cancel.bounds.height, 40.0);
            assert!(cancel.bounds.bottom() <= confirm.bounds.y);
            assert!(confirm.bounds.bottom() <= dialog.bounds.bottom());

            assert_eq!(
                prompt.system_back(),
                vec![AppMaterialPromptEvent::Cancelled]
            );
            assert!(prompt.advance(0.075).is_empty());
            reconcile(&prompt, &mut tree);
            prompt.restore_focus(&mut tree).unwrap();
            assert_eq!(
                prompt
                    .dispatch_input(
                        &mut tree,
                        "prompt",
                        Input::Key {
                            key: KeyInput::Enter,
                            shift: false,
                            shortcut: false
                        },
                    )
                    .unwrap(),
                vec![AppMaterialPromptEvent::Host(Command::Click {
                    key: "previous".into()
                })],
            );
        }
    }

    #[test]
    fn obscured_prompt_transaction_keeps_snapshot_masked_and_restores_focus() {
        let viewport = AppDialogViewport::new(Size::new(800.0, 600.0));
        let host = View::button("previous", "打开", ButtonStyle::Text);
        let mut tree = UiTree::default();
        tree.reconcile(host.clone()).unwrap();
        tree.layout(viewport.size, |_, _, _| Size::default())
            .unwrap();
        tree.focus("previous").unwrap();
        let mut dialog = AppMaterialTextInputDialog::new("输入", "内容");
        dialog.obscure_text = true;
        dialog.max_length = Some(2);
        let mut modal = dialog
            .try_into_modal(
                DialogPresentation::Desktop,
                true,
                AppMaterialDialogModal::previous_focus_from(&tree),
            )
            .unwrap();
        let reconcile = |modal: &AppMaterialPromptModal, tree: &mut UiTree| {
            tree.reconcile(modal.mount("prompt", host.clone(), viewport))
                .unwrap();
            tree.layout(viewport.size, |_, _, _| Size::default())
                .unwrap();
        };
        reconcile(&modal, &mut tree);
        modal.focus_initial(&mut tree, "prompt").unwrap();
        modal
            .dispatch_input(&mut tree, "prompt", Input::Composition("雪".into()))
            .unwrap();
        assert_eq!(
            tree.snapshot(0)
                .nodes
                .iter()
                .find(|node| node.key == "prompt/field")
                .unwrap()
                .preedit
                .as_deref(),
            Some("•")
        );
        assert_eq!(
            modal
                .dispatch_input(&mut tree, "prompt", Input::Text("a👩‍💻".into()))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        reconcile(&modal, &mut tree);
        let frame = tree.snapshot(1);
        let field = frame
            .nodes
            .iter()
            .find(|node| node.key == "prompt/field")
            .unwrap();
        assert!(matches!(&field.widget, Widget::Input { value, .. } if value == "••"));
        assert!(
            modal
                .dispatch_input(&mut tree, "prompt", Input::Text("z".into()))
                .unwrap()
                .is_empty()
        );
        modal
            .dispatch_input(
                &mut tree,
                "prompt",
                Input::Key {
                    key: KeyInput::A,
                    shift: false,
                    shortcut: true,
                },
            )
            .unwrap();
        assert!(
            modal
                .dispatch_input(
                    &mut tree,
                    "prompt",
                    Input::Key {
                        key: KeyInput::C,
                        shift: false,
                        shortcut: true
                    }
                )
                .unwrap()
                .is_empty()
        );
        modal
            .dispatch_input(&mut tree, "prompt", Input::Text("xy".into()))
            .unwrap();
        reconcile(&modal, &mut tree);
        assert_eq!(
            modal
                .dispatch_input(
                    &mut tree,
                    "prompt",
                    Input::Key {
                        key: KeyInput::Enter,
                        shift: false,
                        shortcut: false
                    }
                )
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("xy".into()),
                AppMaterialPromptEvent::Closed
            ]
        );
        reconcile(&modal, &mut tree);
        modal.restore_focus(&mut tree).unwrap();
        assert!(
            tree.snapshot(2)
                .nodes
                .iter()
                .any(|node| node.key == "previous" && node.focused)
        );
    }

    #[test]
    fn enter_keeps_focus_and_value_for_both_prompts() {
        let viewport = AppDialogViewport::new(Size::new(840.0, 540.0));
        for is_name in [true, false] {
            let (host, mut tree, previous) = host_tree(viewport);
            let mut prompt = if is_name {
                AppMaterialNameDialog::new("新建项目", "项目名称", "取消", "创建").into_modal(
                    DialogPresentation::Desktop,
                    true,
                    previous,
                )
            } else {
                AppMaterialTextInputDialog::new("编辑描述", "描述")
                    .try_into_modal(DialogPresentation::Desktop, true, previous)
                    .unwrap()
            };
            let expected_error = if is_name {
                "名称不能为空"
            } else {
                "请填写描述"
            };
            mount_prompt(&prompt, &host, &mut tree, viewport);
            prompt.focus_initial(&mut tree, "prompt").unwrap();
            assert_eq!(
                prompt
                    .semantic_set_text(&mut tree, "prompt", "   ".into())
                    .unwrap(),
                vec![AppMaterialPromptEvent::Changed]
            );
            assert_eq!(
                prompt
                    .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                    .unwrap(),
                vec![AppMaterialPromptEvent::Changed]
            );
            assert!(prompt.modal.blocks_host_input());
            assert!(field_focused(&tree));
            assert_eq!(prompt_text(&prompt), "   ");
            assert_eq!(prompt_error(&prompt), Some(expected_error));

            mount_prompt(&prompt, &host, &mut tree, viewport);
            assert!(field_focused(&tree));
            assert_eq!(prompt_error(&prompt), Some(expected_error));
            assert_eq!(
                prompt
                    .dispatch_input(&mut tree, "prompt", Input::Text("新".into()))
                    .unwrap(),
                vec![AppMaterialPromptEvent::Changed]
            );
            assert_eq!(prompt_error(&prompt), None);
            assert_eq!(prompt_text(&prompt), "   新");
            assert_eq!(
                prompt
                    .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                    .unwrap(),
                vec![
                    AppMaterialPromptEvent::Submitted("新".into()),
                    AppMaterialPromptEvent::Closed,
                ]
            );
            assert!(!prompt.modal.blocks_host_input());
            mount_prompt(&prompt, &host, &mut tree, viewport);
            prompt.restore_focus(&mut tree).unwrap();
            assert!(
                tree.snapshot(0)
                    .nodes
                    .iter()
                    .any(|node| node.key == "previous" && node.focused)
            );
        }
    }

    #[test]
    fn confirm_click_and_accessibility_keep_focus_on_invalid_submit() {
        let viewport = AppDialogViewport::new(Size::new(840.0, 540.0));
        let (host, mut tree, previous) = host_tree(viewport);
        let mut prompt = AppMaterialNameDialog::new("新建项目", "项目名称", "取消", "创建")
            .into_modal(DialogPresentation::Desktop, true, previous);
        mount_prompt(&prompt, &host, &mut tree, viewport);
        prompt.focus_initial(&mut tree, "prompt").unwrap();
        prompt
            .semantic_set_text(&mut tree, "prompt", "  ".into())
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        let confirm = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "prompt/confirm")
            .unwrap()
            .bounds;
        let (x, y) = (
            confirm.x + confirm.width / 2.0,
            confirm.y + confirm.height / 2.0,
        );
        assert!(
            prompt
                .dispatch_input(
                    &mut tree,
                    "prompt",
                    Input::PointerButton {
                        x,
                        y,
                        phase: ui_core::Phase::Down,
                    },
                )
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            prompt
                .dispatch_input(
                    &mut tree,
                    "prompt",
                    Input::PointerButton {
                        x,
                        y,
                        phase: ui_core::Phase::Up,
                    },
                )
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert!(prompt.modal.blocks_host_input());
        assert!(field_focused(&tree));
        assert_eq!(prompt_text(&prompt), "  ");
        assert_eq!(prompt_error(&prompt), Some("名称不能为空"));
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert!(field_focused(&tree));
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", Input::Text("甲".into()))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_error(&prompt), None);
        assert_eq!(
            prompt
                .semantic_activate_with_tree(&mut tree, "prompt", "prompt/confirm")
                .unwrap()
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("甲".into()),
                AppMaterialPromptEvent::Closed,
            ]
        );

        let (host, mut tree, previous) = host_tree(viewport);
        let mut prompt = AppMaterialTextInputDialog::new("编辑描述", "描述")
            .try_into_modal(DialogPresentation::Desktop, true, previous)
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        prompt.focus_initial(&mut tree, "prompt").unwrap();
        prompt
            .semantic_set_text(&mut tree, "prompt", "  ".into())
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Tab))
                .unwrap()
                .is_empty()
        );
        assert!(
            tree.snapshot(0)
                .nodes
                .iter()
                .any(|node| node.key == "prompt/cancel" && node.focused)
        );
        assert_eq!(
            prompt
                .semantic_activate_with_tree(&mut tree, "prompt", "prompt/confirm")
                .unwrap()
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert!(prompt.modal.blocks_host_input());
        assert!(field_focused(&tree));
        assert_eq!(prompt_text(&prompt), "  ");
        assert_eq!(prompt_error(&prompt), Some("请填写描述"));
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert!(field_focused(&tree));
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", Input::Text("文".into()))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_error(&prompt), None);
        assert_eq!(
            prompt
                .semantic_activate_with_tree(&mut tree, "prompt", "prompt/confirm")
                .unwrap()
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("文".into()),
                AppMaterialPromptEvent::Closed,
            ]
        );
    }

    #[test]
    fn rejected_limit_input_keeps_error_until_an_accepted_edit() {
        let viewport = AppDialogViewport::new(Size::new(840.0, 540.0));
        let (host, mut tree, previous) = host_tree(viewport);
        let mut dialog = AppMaterialTextInputDialog::new("编辑描述", "描述");
        dialog.max_length = Some(2);
        let mut prompt = dialog
            .try_into_modal(DialogPresentation::Desktop, true, previous)
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        prompt.focus_initial(&mut tree, "prompt").unwrap();
        prompt
            .semantic_set_text(&mut tree, "prompt", "  ".into())
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_error(&prompt), Some("请填写描述"));
        assert!(field_focused(&tree));
        assert!(
            prompt
                .dispatch_input(&mut tree, "prompt", Input::Text("x".into()))
                .unwrap()
                .is_empty()
        );
        assert_eq!(prompt_text(&prompt), "  ");
        assert_eq!(prompt_error(&prompt), Some("请填写描述"));
        assert!(field_focused(&tree));
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Backspace))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_error(&prompt), None);
        assert_eq!(prompt_text(&prompt), " ");
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", Input::Text("x".into()))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_text(&prompt), " x");
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("x".into()),
                AppMaterialPromptEvent::Closed,
            ]
        );
    }

    #[test]
    fn multiline_enter_inserts_newline_until_confirm() {
        let viewport = AppDialogViewport::new(Size::new(840.0, 540.0));
        let (host, mut tree, previous) = host_tree(viewport);
        let mut dialog = AppMaterialTextInputDialog::new("编辑描述", "描述");
        dialog.multiline = true;
        dialog.trim_value = false;
        dialog.max_length = Some(6);
        let mut prompt = dialog
            .try_into_modal(DialogPresentation::Desktop, true, previous)
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        prompt.focus_initial(&mut tree, "prompt").unwrap();
        prompt
            .semantic_set_text(&mut tree, "prompt", "甲".into())
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert!(prompt.modal.blocks_host_input());
        assert!(prompt_error(&prompt).is_none());
        assert_eq!(prompt_text(&prompt), "甲\n");
        assert_eq!(
            prompt
                .semantic_activate_with_tree(&mut tree, "prompt", "prompt/confirm")
                .unwrap()
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("甲\n".into()),
                AppMaterialPromptEvent::Closed,
            ]
        );
    }

    #[test]
    fn obscured_invalid_confirm_keeps_mask_focus_and_value() {
        let viewport = AppDialogViewport::new(Size::new(840.0, 540.0));
        let (host, mut tree, previous) = host_tree(viewport);
        let mut dialog = AppMaterialTextInputDialog::new("输入确认码", "确认码");
        dialog.obscure_text = true;
        let mut prompt = dialog
            .try_into_modal(DialogPresentation::Desktop, true, previous)
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        prompt.focus_initial(&mut tree, "prompt").unwrap();
        prompt
            .semantic_set_text(&mut tree, "prompt", "   ".into())
            .unwrap();
        mount_prompt(&prompt, &host, &mut tree, viewport);
        let confirm = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "prompt/confirm")
            .unwrap()
            .bounds;
        let (x, y) = (
            confirm.x + confirm.width / 2.0,
            confirm.y + confirm.height / 2.0,
        );
        prompt
            .dispatch_input(
                &mut tree,
                "prompt",
                Input::PointerButton {
                    x,
                    y,
                    phase: ui_core::Phase::Down,
                },
            )
            .unwrap();
        assert_eq!(
            prompt
                .dispatch_input(
                    &mut tree,
                    "prompt",
                    Input::PointerButton {
                        x,
                        y,
                        phase: ui_core::Phase::Up,
                    },
                )
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert!(prompt.modal.blocks_host_input());
        assert!(field_focused(&tree));
        assert_eq!(prompt_text(&prompt), "   ");
        assert_eq!(prompt_error(&prompt), Some("请填写确认码"));
        mount_prompt(&prompt, &host, &mut tree, viewport);
        assert!(field_focused(&tree));
        let masked = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "prompt/field")
            .unwrap();
        assert!(matches!(&masked.widget, Widget::Input { value, .. } if value == "•••"));
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", Input::Text("1".into()))
                .unwrap(),
            vec![AppMaterialPromptEvent::Changed]
        );
        assert_eq!(prompt_error(&prompt), None);
        assert_eq!(prompt_text(&prompt), "   1");
        assert_eq!(
            prompt
                .dispatch_input(&mut tree, "prompt", key(KeyInput::Enter))
                .unwrap(),
            vec![
                AppMaterialPromptEvent::Submitted("1".into()),
                AppMaterialPromptEvent::Closed,
            ]
        );
    }
}

#[test]
fn prompt_motion_preference_is_captured_without_bypassing_validation() {
    use crate::appearance::{AppAppearancePreferencesScope, AppDialogMotionPreference};
    let scope = AppAppearancePreferencesScope::new(Default::default());
    scope.set_dialog_motion(AppDialogMotionPreference::MaterialReference);
    let mut text = AppMaterialTextInputDialog::new("编辑", "描述")
        .try_into_modal_with_motion(
            DialogPresentation::Mobile,
            false,
            None,
            scope.dialog_motion().into(),
        )
        .unwrap();
    scope.set_dialog_motion(AppDialogMotionPreference::Spatial);
    let mut name = AppMaterialNameDialog::new("新建", "名称", "取消", "创建")
        .into_modal_with_motion(
            DialogPresentation::Desktop,
            false,
            None,
            scope.dialog_motion().into(),
        );
    assert_eq!(
        text.modal.route.motion,
        AppMaterialDialogMotion::MaterialReference
    );
    assert_eq!(name.modal.route.motion, AppMaterialDialogMotion::Spatial);
    assert_eq!(
        text.modal.route.advance(0.15, false),
        Some(super::DialogEvent::Opened)
    );
    assert_eq!(name.modal.route.advance(0.15, false), None);
    let mut invalid = AppMaterialTextInputDialog::new("输入", "文本");
    invalid.multiline = true;
    invalid.obscure_text = true;
    assert!(matches!(
        invalid.try_into_modal_with_motion(
            DialogPresentation::Desktop,
            true,
            None,
            AppMaterialDialogMotion::MaterialReference,
        ),
        Err(AppMaterialPromptConfigError::ObscuredMultiline)
    ));
    let default = AppMaterialTextInputDialog::new("输入", "文本")
        .try_into_modal(DialogPresentation::Mobile, true, None)
        .unwrap();
    assert_eq!(default.modal.route.motion, AppMaterialDialogMotion::Spatial);
    assert!(!default.modal.is_animating());
}
