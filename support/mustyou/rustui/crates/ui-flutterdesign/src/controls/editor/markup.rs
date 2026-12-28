//! Markdown block rendering and source editing. The host owns clipboard I/O.
//! Unsupported markup stays readable; this never loads network or HTML content.
use super::{AppTextEditor, TextEditorInput, TextEditorOutput};
use std::time::Duration;
use ui_core::{ButtonStyle, ColorRole, Command, Direction, Layout, View, Widget};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppCodeCopy {
    pub ticket: u64,
    pub text: String,
}

pub struct AppCodeBlock {
    text: String,
    pub language: String,
    pub line_numbers: bool,
    pub start_line: usize,
    raw: bool,
    next: u64,
    pending: Option<u64>,
    feedback: Option<(Result<(), String>, Duration)>,
}

impl AppCodeBlock {
    pub fn new(language: impl Into<String>, source: &str) -> Self {
        let text = source
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .trim_end()
            .to_owned();
        Self {
            text,
            language: language.into(),
            line_numbers: false,
            start_line: 1,
            raw: false,
            next: 0,
            pending: None,
            feedback: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn event(&mut self, base: &str, command: &Command) -> Option<AppCodeCopy> {
        let Command::Click { key } = command else {
            return None;
        };
        match key.strip_prefix(base)? {
            ".raw" if self.line_numbers => {
                self.raw = !self.raw;
                None
            }
            ".copy" => {
                self.next += 1;
                self.pending = Some(self.next);
                self.feedback = None;
                Some(AppCodeCopy {
                    ticket: self.next,
                    text: self.text.clone(),
                })
            }
            _ => None,
        }
    }
    pub fn complete_copy(&mut self, ticket: u64, result: Result<(), String>) -> bool {
        if self.pending != Some(ticket) {
            return false;
        }
        self.pending = None;
        self.feedback = Some((result, Duration::from_secs(2)));
        true
    }

    pub fn next_wake(&self) -> Option<Duration> {
        self.feedback.as_ref().map(|(_, time)| *time)
    }
    pub fn advance(&mut self, elapsed: Duration) {
        if let Some((_, time)) = &mut self.feedback {
            *time = time.saturating_sub(elapsed);
            if time.is_zero() {
                self.feedback = None;
            }
        }
    }

    pub fn view(&self, base: &str) -> View {
        let caption = match self.feedback.as_ref() {
            Some((Ok(()), _)) => "已复制",
            Some((Err(_), _)) => "复制失败",
            _ => "复制",
        };
        let mut controls = vec![View::text(format!("{base}.language"), &self.language, 13.0)];
        if self.line_numbers {
            controls.push(
                View::button(format!("{base}.raw"), "原文", ButtonStyle::Text)
                    .with_semantic_selected(self.raw),
            );
        }
        controls.push(View::button(
            format!("{base}.copy"),
            caption,
            ButtonStyle::Text,
        ));
        let toolbar = View::group(format!("{base}.bar"), controls).with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Default::default()
        });
        let mut children = vec![toolbar];
        if let Some((Err(error), _)) = &self.feedback {
            children.push(View::new(
                format!("{base}.error"),
                Widget::Text {
                    text: error.clone(),
                    color: ColorRole::Error,
                    heading: false,
                    size: 13.0,
                },
            ));
        }
        if self.line_numbers && !self.raw {
            for (i, line) in self.text.split('\n').enumerate() {
                children.push(
                    View::group(
                        format!("{base}.row.{i}"),
                        [
                            View::text(
                                format!("{base}.number.{i}"),
                                (self.start_line + i).to_string(),
                                13.0,
                            )
                            .with_semantics_excluded(),
                            View::text(format!("{base}.code.{i}"), line, 14.0).with_layout(
                                Layout {
                                    grow: 1.0,
                                    ..Default::default()
                                },
                            ),
                        ],
                    )
                    .with_layout(Layout {
                        direction: Direction::Row,
                        gap: 12.0,
                        ..Default::default()
                    }),
                );
            }
        } else {
            children.push(View::text(format!("{base}.source"), &self.text, 14.0));
        }
        View::new(
            base,
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: 12.0,
            },
        )
        .with_layout(Layout {
            padding: 12.0,
            gap: 4.0,
            ..Default::default()
        })
        .with_children(children)
    }
}

enum Block {
    Text { level: usize, text: String },
    Code(AppCodeBlock),
}

pub struct AppMarkdownView {
    blocks: Vec<Block>,
}

fn fence(line: &str) -> Option<(usize, &str, &str)> {
    let rest = line.trim_start_matches(' ');
    let indent = line.len() - rest.len();
    if indent > 3 {
        return None;
    }
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let info = rest.trim_start_matches(marker);
    let count = rest.len() - info.len();
    if count < 3 || (marker == '`' && info.contains(marker)) {
        return None;
    }
    Some((indent, &rest[..count], info.trim()))
}

impl AppMarkdownView {
    /// ATX headings, bullet rows, plain paragraphs and fenced code. A closing
    /// fence must have the same marker, sufficient length and no info string.
    pub fn parse(source: &str) -> Self {
        let mut blocks = Vec::new();
        let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = normalized.lines();
        while let Some(line) = lines.next() {
            if let Some((indent, start, info)) = fence(line) {
                let mut code = String::new();
                for part in lines.by_ref() {
                    if fence(part)
                        .is_some_and(|(_, end, tail)| end.starts_with(start) && tail.is_empty())
                    {
                        break;
                    }
                    let spaces = part.len() - part.trim_start_matches(' ').len();
                    code.push_str(&part[indent.min(spaces)..]);
                    code.push('\n');
                }
                let language = info.split_whitespace().next().unwrap_or_default();
                blocks.push(Block::Code(AppCodeBlock::new(language, &code)));
                continue;
            }
            let trimmed = line.trim_start_matches(' ');
            let rest = trimmed.trim_start_matches('#');
            let level = trimmed.len() - rest.len();
            let heading = line.len() - trimmed.len() <= 3
                && (1..=6).contains(&level)
                && (rest.is_empty() || rest.starts_with([' ', '\t']));
            let text = if heading {
                let content = rest.trim_end();
                let prefix = content.trim_end_matches('#');
                if prefix.ends_with([' ', '\t']) {
                    prefix.trim().to_owned()
                } else {
                    content.trim().to_owned()
                }
            } else if let Some(item) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                format!("• {item}")
            } else {
                line.to_owned()
            };
            blocks.push(Block::Text {
                level: if heading { level } else { 0 },
                text,
            });
        }
        Self { blocks }
    }

    pub fn code_mut(&mut self, block: usize) -> Option<&mut AppCodeBlock> {
        match self.blocks.get_mut(block)? {
            Block::Code(code) => Some(code),
            _ => None,
        }
    }

    /// Open an individual prose block in the inline editor. A fenced block
    /// remains literal and belongs to the code block toolbar.
    pub fn rich_block(&self, block: usize) -> Option<super::AppRichText> {
        match self.blocks.get(block)? {
            Block::Text { text, .. } => Some(super::AppRichText::from_inline_markdown(text)),
            Block::Code(_) => None,
        }
    }

    pub fn view(&self, base: &str) -> View {
        let children = self.blocks.iter().enumerate().map(|(i, block)| {
            let key = format!("{base}.{i}");
            match block {
                Block::Code(code) => code.view(&key),
                Block::Text { level, text } => View::new(
                    key,
                    Widget::Text {
                        text: text.clone(),
                        color: ColorRole::OnSurface,
                        heading: *level > 0,
                        size: [14.0, 28.0, 24.0, 22.0, 20.0, 18.0, 16.0][*level],
                    },
                ),
            }
        });
        View::group(base, children).with_layout(Layout {
            gap: 6.0,
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy)]
pub enum AppMarkupStyle {
    Heading,
    Bullet,
    CodeBlock,
}

/// Source-mode formatting on the existing UTF-8 editor and undo stack.
/// Call set_selection on the underlying editor with the field's byte range.
pub struct AppMarkupEditor {
    pub editor: AppTextEditor,
}

impl AppMarkupEditor {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            editor: AppTextEditor::new(text),
        }
    }
    pub fn preview(&self) -> AppMarkdownView {
        AppMarkdownView::parse(self.editor.text())
    }

    pub fn format(&mut self, style: AppMarkupStyle) -> Option<TextEditorOutput> {
        if self.editor.read_only || !self.editor.editor().preedit().is_empty() {
            return None;
        }
        let range = self.editor.editor().selection();
        let text = self.editor.text();
        let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let end = if range.end > range.start && text[..range.end].ends_with('\n') {
            range.end - 1
        } else {
            text[range.end..]
                .find('\n')
                .map_or(text.len(), |n| range.end + n)
        };
        let selected = &text[start..end];
        let change = match style {
            AppMarkupStyle::CodeBlock => {
                let count = selected
                    .lines()
                    .map(|line| line.trim_start().chars().take_while(|c| *c == '`').count())
                    .max()
                    .unwrap_or(0);
                let fence = "`".repeat(3.max(count + 1));
                format!("{fence}\n{selected}\n{fence}")
            }
            _ => {
                let marker = if matches!(style, AppMarkupStyle::Heading) {
                    "## "
                } else {
                    "- "
                };
                let remove = selected.split('\n').all(|line| line.starts_with(marker));
                selected
                    .split('\n')
                    .map(|line| {
                        if remove {
                            line[marker.len()..].to_owned()
                        } else {
                            format!("{marker}{line}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        self.editor.set_selection(start, end);
        let len = change.len();
        let out = self.editor.apply(TextEditorInput::Insert(change));
        self.editor.set_selection(start, start + len);
        out
    }
}
