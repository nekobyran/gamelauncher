//! FlutterDesign `app_text_editor.dart`; Apache-2.0 upstream revision
//! 9f282bf034600a51b8f2a01bbfef5c231a0c6e96.
use super::geometry::TextMeasure;
use ui_core::{Input, KeyInput, TextEditor};
mod code;
pub use code::AppCodeEditor;
mod markup;
mod rich;
pub use markup::{AppCodeBlock, AppCodeCopy, AppMarkdownView, AppMarkupEditor, AppMarkupStyle};
pub use rich::{
    AppInlineStyle, AppRichFormat, AppRichLayout, AppRichSpan, AppRichText, AppRichTextEditor,
    AppTriggerQuery,
};
use ui_render::{Color, Point, Rect, Scene, TextStyle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEditorOutput {
    Changed(String),
    Save(String),
}

#[derive(Clone, Debug)]
pub enum TextEditorInput {
    Insert(String),
    Backspace,
    Delete,
    Left { extend: bool },
    Right { extend: bool },
    SelectAll,
    Undo,
    Redo,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditorButton {
    Undo,
    Redo,
    Save,
}

#[derive(Clone, Copy, Debug)]
pub struct TextEditorColors {
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline_variant: Color,
    pub save_container: Color,
    pub on_save_container: Color,
    pub disabled: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct TextEditorLayout {
    pub header: Rect,
    pub undo: Rect,
    pub redo: Rect,
    pub save: Option<Rect>,
    pub line_numbers: Rect,
    pub field: Rect,
    pub footer: Rect,
}

#[derive(Clone, Debug)]
pub struct AppTextEditor {
    pub title: String,
    pub read_only: bool,
    pub save_enabled: bool,
    pub has_save: bool,
    pub max_history: usize,
    initial_text: String,
    text: String,
    editor: TextEditor,
    undo: Vec<String>,
    redo: Vec<String>,
}

#[test]
fn editor_shortcuts_keep_nearest_history_and_respect_save_gate() {
    let mut editor = AppTextEditor::new("原文");
    editor.has_save = true;
    for text in ["甲", "乙", "丙", "丁"] {
        editor.field_changed(text.into());
    }
    editor.shortcut('z', false);
    editor.shortcut('z', false);
    editor.set_max_history(1);
    assert_eq!(
        editor.shortcut('z', true).1,
        Some(TextEditorOutput::Changed("丙".into()))
    );
    assert!(!editor.can_redo());
    assert_eq!(
        editor.shortcut('z', false).1,
        Some(TextEditorOutput::Changed("乙".into()))
    );
    assert!(!editor.can_undo());
    assert_eq!(
        editor.shortcut('s', false).1,
        Some(TextEditorOutput::Save("乙".into()))
    );
    editor.save_enabled = false;
    assert_eq!(editor.shortcut('s', false), (true, None));
}

impl AppTextEditor {
    pub(crate) const HEADER_HEIGHT: f64 = 56.0;
    pub(crate) const ACTION_SIZE: f64 = 40.0;
    pub(crate) const BODY_MAX_HEIGHT: f64 = 420.0;
    pub(crate) const GUTTER_WIDTH: f64 = 52.0;

    pub fn new(initial_text: impl Into<String>) -> Self {
        let text = initial_text.into();
        Self {
            title: "文本编辑器".into(),
            read_only: false,
            save_enabled: true,
            has_save: false,
            max_history: 100,
            initial_text: text.clone(),
            editor: TextEditor::at_end(&text),
            text,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn editor(&self) -> &TextEditor {
        &self.editor
    }
    pub fn can_undo(&self) -> bool {
        !self.read_only && self.max_history > 0 && !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.read_only && self.max_history > 0 && !self.redo.is_empty()
    }
    pub fn line_count(&self) -> usize {
        self.text.bytes().filter(|&b| b == b'\n').count() + 1
    }
    /// Flutter's String.length counts UTF-16 code units.
    pub fn character_count(&self) -> usize {
        self.text.encode_utf16().count()
    }
    pub fn status(&self) -> String {
        format!("{} 行 · {} 字符", self.line_count(), self.character_count())
    }

    pub fn update_initial_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text == self.initial_text && self.initial_text != text {
            self.text = text.clone();
            self.editor = TextEditor::at_end(&self.text);
            self.undo.clear();
            self.redo.clear();
        }
        self.initial_text = text;
    }

    /// Apply a host history limit without discarding the nearest undo or redo.
    pub fn set_max_history(&mut self, limit: usize) {
        assert!(limit > 0);
        self.max_history = limit;
        self.trim_history();
    }

    fn trim_history(&mut self) {
        for stack in [&mut self.undo, &mut self.redo] {
            if stack.len() > self.max_history {
                stack.drain(..stack.len() - self.max_history);
            }
        }
    }

    pub fn set_preedit(&mut self, text: String) {
        if !self.read_only {
            self.editor.set_preedit(text);
        }
    }
    pub fn move_to(&mut self, position: usize, extend: bool) {
        self.editor.move_to(&self.text, position, extend);
    }

    /// 同步输入控件的 UTF-8 字节选区，保留选择方向。
    pub fn set_selection(&mut self, anchor: usize, caret: usize) -> bool {
        self.editor.set_byte_selection(&self.text, anchor, caret)
    }

    /// 宿主将事件交给输入树之前调用。只读时仍允许选择和复制。
    pub fn accepts_field_input(&self, input: &Input) -> bool {
        if !self.read_only {
            return true;
        }
        !matches!(
            input,
            Input::Text(_)
                | Input::Composition(_)
                | Input::ReplaceTextRange { .. }
                | Input::Key {
                    key: KeyInput::Backspace | KeyInput::Delete | KeyInput::Enter,
                    ..
                }
                | Input::Key {
                    key: KeyInput::V | KeyInput::X,
                    shortcut: true,
                    ..
                }
        )
    }

    /// 接收输入控件已经完成的编辑，不把完整文本当成一次插入。
    pub fn field_changed(&mut self, value: String) -> Option<TextEditorOutput> {
        if self.read_only {
            return None;
        }
        let changed = self.record(value);
        self.editor.reconcile(&self.text);
        changed
    }

    /// 宿主在编辑器拥有焦点时转发平台主快捷键。
    /// 第一个返回值表示快捷键已被识别，即使当前操作不可用。
    pub fn shortcut(&mut self, key: char, shift: bool) -> (bool, Option<TextEditorOutput>) {
        let input = match (key.to_ascii_lowercase(), shift) {
            ('z', false) => TextEditorInput::Undo,
            ('z', true) | ('y', _) => TextEditorInput::Redo,
            ('s', _) => TextEditorInput::Save,
            _ => return (false, None),
        };
        (true, self.apply(input))
    }

    fn record(&mut self, next: String) -> Option<TextEditorOutput> {
        if next == self.text {
            return None;
        }
        self.undo.push(std::mem::replace(&mut self.text, next));
        self.redo.clear();
        self.trim_history();
        Some(TextEditorOutput::Changed(self.text.clone()))
    }

    pub fn apply(&mut self, input: TextEditorInput) -> Option<TextEditorOutput> {
        match input {
            TextEditorInput::Left { extend } => {
                let selection = self.editor.selection();
                let to = if !extend && !selection.is_empty() {
                    selection.start
                } else {
                    self.editor.previous(&self.text)
                };
                self.editor.move_to(&self.text, to, extend);
                None
            }
            TextEditorInput::Right { extend } => {
                let selection = self.editor.selection();
                let to = if !extend && !selection.is_empty() {
                    selection.end
                } else {
                    self.editor.next(&self.text)
                };
                self.editor.move_to(&self.text, to, extend);
                None
            }
            TextEditorInput::SelectAll => {
                self.editor.select_all(&self.text);
                None
            }
            TextEditorInput::Save => {
                if self.has_save && self.save_enabled {
                    Some(TextEditorOutput::Save(self.text.clone()))
                } else {
                    None
                }
            }
            TextEditorInput::Undo if self.can_undo() => {
                self.trim_history();
                let previous = self.undo.pop().expect("undo is nonempty");
                self.redo.push(std::mem::replace(&mut self.text, previous));
                self.editor = TextEditor::at_end(&self.text);
                Some(TextEditorOutput::Changed(self.text.clone()))
            }
            TextEditorInput::Redo if self.can_redo() => {
                self.trim_history();
                let next = self.redo.pop().expect("redo is nonempty");
                self.undo.push(std::mem::replace(&mut self.text, next));
                self.editor = TextEditor::at_end(&self.text);
                Some(TextEditorOutput::Changed(self.text.clone()))
            }
            TextEditorInput::Insert(value) if !self.read_only => {
                let next = self.editor.replace(&self.text, &value);
                self.record(next)
            }
            TextEditorInput::Backspace if !self.read_only => {
                let next = self.editor.backspace(&self.text);
                self.record(next)
            }
            TextEditorInput::Delete if !self.read_only => {
                let next = self.editor.delete(&self.text);
                self.record(next)
            }
            _ => None,
        }
    }

    pub fn layout(&self, bounds: Rect) -> TextEditorLayout {
        let header = Rect::new(
            bounds.x0,
            bounds.y0,
            bounds.x1,
            (bounds.y0 + Self::HEADER_HEIGHT).min(bounds.y1),
        );
        let button = |right: f64| {
            let top = header.y0 + (Self::HEADER_HEIGHT - Self::ACTION_SIZE) / 2.0;
            Rect::new(
                right - Self::ACTION_SIZE,
                top,
                right,
                top + Self::ACTION_SIZE,
            )
        };
        let save = self.has_save.then(|| button(bounds.x1 - 8.0));
        let redo = button(
            bounds.x1
                - 8.0
                - if self.has_save {
                    Self::ACTION_SIZE
                } else {
                    0.0
                },
        );
        let undo = button(redo.x0);
        let body_top = header.y1 + 1.0;
        let body_bottom = (body_top + Self::BODY_MAX_HEIGHT).min(bounds.y1);
        let line_numbers = Rect::new(
            bounds.x0,
            body_top,
            (bounds.x0 + Self::GUTTER_WIDTH).min(bounds.x1),
            body_bottom,
        );
        let field = Rect::new(
            (line_numbers.x1 + 1.0).min(bounds.x1),
            body_top,
            bounds.x1,
            body_bottom,
        );
        let footer = Rect::new(
            bounds.x0,
            (body_bottom + 1.0).min(bounds.y1),
            bounds.x1,
            bounds.y1,
        );
        TextEditorLayout {
            header,
            undo,
            redo,
            save,
            line_numbers,
            field,
            footer,
        }
    }

    pub fn button_at(&self, bounds: Rect, point: Point) -> Option<TextEditorButton> {
        let layout = self.layout(bounds);
        let contains =
            |r: Rect| point.x >= r.x0 && point.x <= r.x1 && point.y >= r.y0 && point.y <= r.y1;
        if contains(layout.undo) && self.can_undo() {
            Some(TextEditorButton::Undo)
        } else if contains(layout.redo) && self.can_redo() {
            Some(TextEditorButton::Redo)
        } else if self.save_enabled && layout.save.is_some_and(contains) {
            Some(TextEditorButton::Save)
        } else {
            None
        }
    }

    pub fn activate_button(&mut self, button: TextEditorButton) -> Option<TextEditorOutput> {
        self.apply(match button {
            TextEditorButton::Undo => TextEditorInput::Undo,
            TextEditorButton::Redo => TextEditorInput::Redo,
            TextEditorButton::Save => TextEditorInput::Save,
        })
    }

    /// The field callback receives the same editing state used by input/IME;
    /// the host paints shaped text, selection and caret in that rectangle.
    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: TextEditorColors,
        measure: &mut TextMeasure<'_>,
        field: impl FnOnce(&mut Scene, Rect, &str, &TextEditor),
        mut icon: impl FnMut(&mut Scene, TextEditorButton, Rect, bool),
    ) {
        let layout = self.layout(bounds);
        scene.fill_rect(bounds, 20.0, colors.surface_container_low);
        scene.push_clip_path(super::geometry::rounded_rect(bounds, 20.0));
        scene.styled_text(
            Point::new(bounds.x0 + 44.0, layout.header.y0 + 19.0),
            &self.title,
            TextStyle {
                weight: 700.0,
                ..TextStyle::new(16.0)
            },
            colors.on_surface,
        );
        icon(scene, TextEditorButton::Undo, layout.undo, self.can_undo());
        icon(scene, TextEditorButton::Redo, layout.redo, self.can_redo());
        if let Some(save) = layout.save {
            scene.fill_rect(
                save,
                20.0,
                if self.save_enabled {
                    colors.save_container
                } else {
                    colors.disabled
                },
            );
            icon(scene, TextEditorButton::Save, save, self.save_enabled);
        }
        scene.fill_rect(
            Rect::new(
                bounds.x0,
                layout.header.y1,
                bounds.x1,
                layout.header.y1 + 1.0,
            ),
            0.0,
            colors.outline_variant,
        );
        scene.fill_rect(layout.line_numbers, 0.0, colors.surface_container);
        let line_height = 21.0;
        scene.push_clip(layout.line_numbers);
        for index in 0..self.line_count() {
            let text = (index + 1).to_string();
            let size = measure(&text, 14.0);
            let y = layout.line_numbers.y0 + 18.0 + index as f64 * line_height;
            if y > layout.line_numbers.y1 {
                break;
            }
            scene.text(
                Point::new(layout.line_numbers.x1 - 10.0 - size.width, y),
                &text,
                14.0,
                colors.on_surface_variant,
            );
        }
        scene.pop_clip();
        scene.fill_rect(
            Rect::new(
                layout.line_numbers.x1,
                layout.field.y0,
                layout.line_numbers.x1 + 1.0,
                layout.field.y1,
            ),
            0.0,
            colors.outline_variant,
        );
        scene.push_clip(layout.field);
        field(scene, layout.field, &self.text, &self.editor);
        scene.pop_clip();
        scene.fill_rect(
            Rect::new(
                bounds.x0,
                layout.footer.y0 - 1.0,
                bounds.x1,
                layout.footer.y0,
            ),
            0.0,
            colors.outline_variant,
        );
        let y = layout.footer.y0 + 9.0;
        scene.text(
            Point::new(bounds.x0 + 16.0, y),
            if self.read_only {
                "只读"
            } else {
                "可编辑"
            },
            12.0,
            colors.on_surface_variant,
        );
        let status = self.status();
        let width = measure(&status, 12.0).width;
        scene.text(
            Point::new(bounds.x1 - 16.0 - width, y),
            &status,
            12.0,
            colors.on_surface_variant,
        );
        scene.pop_clip();
    }
}
