use super::{AppCodeBlock, AppCodeCopy, AppTextEditor};
use ui_core::{ButtonStyle, Command, Layout, View, Widget};

/// The source editor retains its selection and undo history during preview.
pub struct AppCodeEditor {
    pub editor: AppTextEditor,
    language: String,
    preview: Option<AppCodeBlock>,
}

impl AppCodeEditor {
    pub fn new(language: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            editor: AppTextEditor::new(source),
            preview: None,
        }
    }

    pub fn preview_mut(&mut self) -> Option<&mut AppCodeBlock> {
        self.preview.as_mut()
    }

    pub fn event(&mut self, base: &str, command: &Command) -> Option<AppCodeCopy> {
        match command {
            Command::Click { key } if key.strip_prefix(base) == Some(".toggle") => {
                if self.preview.take().is_none() {
                    let mut block = AppCodeBlock::new(&self.language, self.editor.text());
                    block.line_numbers = true;
                    self.preview = Some(block);
                }
            }
            _ if self.preview.is_some() => {
                return self
                    .preview
                    .as_mut()?
                    .event(&format!("{base}.preview"), command);
            }
            Command::ChangeText { key, value } | Command::Cut { key, value, .. }
                if key.strip_prefix(base) == Some(".field") =>
            {
                self.editor.field_changed(value.clone());
            }
            _ => {}
        }
        None
    }

    pub fn view(&self, base: &str, height: f32) -> View {
        let (label, body) = match &self.preview {
            Some(block) => ("编辑", block.view(&format!("{base}.preview"))),
            None => (
                "预览",
                View::new(
                    format!("{base}.field"),
                    Widget::Input {
                        label: self.language.clone(),
                        value: self.editor.text().into(),
                        hint: String::new(),
                        multiline: true,
                    },
                )
                .with_layout(Layout {
                    height: Some(height),
                    ..Default::default()
                }),
            ),
        };
        View::group(
            base,
            [
                View::button(format!("{base}.toggle"), label, ButtonStyle::Tonal),
                body,
            ],
        )
    }
}
