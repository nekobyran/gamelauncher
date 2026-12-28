//! Inline editing on a UTF-8 document. Style ranges are sorted, adjacent and
//! coalesced. The plain UiTree input remains the keyboard, IME and accessibility
//! target. The public layout supplies its styled pixels and pointer mapping.
mod inline;
mod layout;
pub use inline::AppTriggerQuery;
pub use layout::AppRichLayout;
use std::{collections::VecDeque, ops::Range};
use ui_core::{
    ButtonStyle, ColorRole, Command, Direction, Input, Layout, NodeSnapshot, TextEditor, UiError,
    UiTree, View, Widget,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppInlineStyle {
    pub bold: bool,
    pub underline: bool,
    pub strike: bool,
    pub highlight: bool,
    pub ink: Option<ColorRole>,
    /// Opaque application ID. No URL or command is executed here.
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRichSpan {
    pub range: Range<usize>,
    pub style: AppInlineStyle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppRichText {
    text: String,
    spans: Vec<AppRichSpan>,
}

impl AppRichText {
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        let spans = if text.is_empty() {
            Vec::new()
        } else {
            vec![AppRichSpan {
                range: 0..text.len(),
                style: AppInlineStyle::default(),
            }]
        };
        Self { text, spans }
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn spans(&self) -> &[AppRichSpan] {
        &self.spans
    }

    pub fn push(&mut self, text: &str, style: AppInlineStyle) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if let Some(last) = self.spans.last_mut()
            && last.style == style
        {
            last.range.end = self.text.len();
        } else {
            self.spans.push(AppRichSpan {
                range: start..self.text.len(),
                style,
            });
        }
    }

    fn append_slice(
        &mut self,
        other: &Self,
        range: Range<usize>,
        mut change: impl FnMut(&mut AppInlineStyle),
    ) {
        let start = other.spans.partition_point(|s| s.range.end <= range.start);
        for span in &other.spans[start..] {
            if span.range.start >= range.end {
                break;
            }
            let from = span.range.start.max(range.start);
            let to = span.range.end.min(range.end);
            if from < to {
                let mut style = span.style.clone();
                change(&mut style);
                self.push(&other.text[from..to], style);
            }
        }
    }
    pub fn at(&self, byte: usize) -> Option<&AppInlineStyle> {
        self.spans
            .get(self.spans.partition_point(|s| s.range.end <= byte))
            .map(|s| &s.style)
    }
    pub fn slice(&self, range: Range<usize>) -> Option<Self> {
        self.text.get(range.clone())?;
        let mut part = Self::default();
        part.append_slice(self, range, |_| {});
        Some(part)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppRichFormat {
    Bold,
    Underline,
    Strike,
    Highlight,
    Ink(Option<ColorRole>),
    Link(Option<String>),
    Clear,
}

impl AppRichFormat {
    fn matches(&self, s: &AppInlineStyle) -> bool {
        match self {
            Self::Bold => s.bold,
            Self::Underline => s.underline,
            Self::Strike => s.strike,
            Self::Highlight => s.highlight,
            Self::Ink(ink) => s.ink == *ink,
            Self::Link(link) => s.link == *link,
            Self::Clear => *s == AppInlineStyle::default(),
        }
    }
    fn set(&self, s: &mut AppInlineStyle, on: bool) {
        match self {
            Self::Bold => s.bold = on,
            Self::Underline => s.underline = on,
            Self::Strike => s.strike = on,
            Self::Highlight => s.highlight = on,
            Self::Ink(ink) => s.ink = *ink,
            Self::Link(link) => s.link = link.clone(),
            Self::Clear => *s = AppInlineStyle::default(),
        }
    }
}

#[derive(Clone)]
struct Revision {
    doc: AppRichText,
    cursor: TextEditor,
    typing: Option<AppInlineStyle>,
}

pub struct AppRichTextEditor {
    current: Revision,
    undo: VecDeque<Revision>,
    redo: Vec<Revision>,
    pub read_only: bool,
}

impl AppRichTextEditor {
    pub fn new(doc: AppRichText) -> Self {
        let cursor = TextEditor::at_end(doc.text());
        Self {
            current: Revision {
                doc,
                cursor,
                typing: None,
            },
            undo: VecDeque::new(),
            redo: Vec::new(),
            read_only: false,
        }
    }
    pub fn document(&self) -> &AppRichText {
        &self.current.doc
    }
    pub fn selection(&self) -> Range<usize> {
        self.current.cursor.selection()
    }
    pub fn caret(&self) -> usize {
        self.current.cursor.caret()
    }
    pub fn preedit(&self) -> &str {
        self.current.cursor.preedit()
    }
    pub fn set_preedit(&mut self, text: String) {
        if !self.read_only {
            self.current.cursor.set_preedit(text);
        }
    }
    pub fn select(&mut self, anchor: usize, caret: usize) -> bool {
        let previous = (self.selection(), self.caret());
        if !self
            .current
            .cursor
            .set_byte_selection(self.current.doc.text(), anchor, caret)
        {
            return false;
        }
        if previous != (self.selection(), self.caret()) {
            self.current.typing = None;
        }
        true
    }
    fn typing_style(&self) -> AppInlineStyle {
        if let Some(style) = &self.current.typing {
            return style.clone();
        }
        let r = self.selection();
        let byte = if r.is_empty() {
            r.start.saturating_sub(1)
        } else {
            r.start
        };
        self.document().at(byte).cloned().unwrap_or_default()
    }
    pub fn active(&self, format: &AppRichFormat) -> bool {
        let range = self.selection();
        if range.is_empty() {
            return format.matches(&self.typing_style());
        }
        self.document()
            .spans()
            .iter()
            .filter(|s| s.range.start < range.end && range.start < s.range.end)
            .all(|s| format.matches(&s.style))
    }
    fn commit(&mut self, doc: AppRichText, cursor: TextEditor) -> bool {
        if self.current.doc == doc {
            self.current.cursor = cursor;
            return false;
        }
        self.current.cursor.set_preedit(String::new());
        let prior = std::mem::replace(
            &mut self.current,
            Revision {
                doc,
                cursor,
                typing: None,
            },
        );
        if self.undo.len() == 100 {
            self.undo.pop_front();
        }
        self.undo.push_back(prior);
        self.redo.clear();
        true
    }
    pub fn format(&mut self, format: AppRichFormat) -> bool {
        if self.read_only || !self.preedit().is_empty() {
            return false;
        }
        let on = !self.active(&format);
        let range = self.selection();
        if range.is_empty() {
            let mut style = self.typing_style();
            format.set(&mut style, on);
            self.current.typing = Some(style);
            return true;
        }
        let doc = self.document();
        let mut next = AppRichText::default();
        next.append_slice(doc, 0..range.start, |_| {});
        next.append_slice(doc, range.clone(), |s| format.set(s, on));
        next.append_slice(doc, range.end..doc.text.len(), |_| {});
        self.commit(next, self.current.cursor.clone())
    }
    pub fn copy(&self) -> Option<AppRichText> {
        let r = self.selection();
        if r.is_empty() {
            None
        } else {
            self.document().slice(r)
        }
    }
    pub fn paste(&mut self, part: &AppRichText) -> bool {
        if self.read_only {
            return false;
        }
        let range = self.selection();
        let mut next = AppRichText::default();
        next.append_slice(self.document(), 0..range.start, |_| {});
        next.append_slice(part, 0..part.text.len(), |_| {});
        next.append_slice(
            self.document(),
            range.end..self.document().text.len(),
            |_| {},
        );
        let mut cursor = TextEditor::default();
        let end = range.start + part.text.len();
        cursor.set_byte_selection(&next.text, end, end);
        self.commit(next, cursor)
    }
    pub fn insert(&mut self, text: &str) -> bool {
        let mut part = AppRichText::default();
        part.push(text, self.typing_style());
        self.paste(&part)
    }
    /// Delete exactly one grapheme when collapsed. Recording the intention
    /// avoids deleting the wrong style when adjacent characters are identical.
    pub fn delete(&mut self, backward: bool) -> bool {
        if self.read_only || !self.preedit().is_empty() {
            return false;
        }
        let mut cursor = self.current.cursor.clone();
        if self.selection().is_empty() {
            let pos = if backward {
                cursor.previous(self.document().text())
            } else {
                cursor.next(self.document().text())
            };
            cursor.move_to(self.document().text(), pos, true);
        }
        let range = cursor.selection();
        if range.is_empty() {
            return false;
        }
        let mut next = AppRichText::default();
        next.append_slice(self.document(), 0..range.start, |_| {});
        next.append_slice(
            self.document(),
            range.end..self.document().text.len(),
            |_| {},
        );
        cursor.set_byte_selection(&next.text, range.start, range.start);
        self.commit(next, cursor)
    }
    pub fn undo(&mut self) -> bool {
        if self.read_only || !self.preedit().is_empty() {
            return false;
        }
        let Some(prev) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, prev));
        true
    }
    pub fn redo(&mut self) -> bool {
        if self.read_only || !self.preedit().is_empty() {
            return false;
        }
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push_back(std::mem::replace(&mut self.current, next));
        true
    }

    /// Map a committed field edit back onto runs. Prefer the original selection
    /// when repeated characters would make a prefix/suffix diff ambiguous.
    fn changed(&mut self, value: &str) -> bool {
        if self.read_only {
            return false;
        }
        let old = self.document().text();
        let r = self.selection();
        let (start, end) = if value.len() >= old.len() - r.len()
            && value.starts_with(&old[..r.start])
            && value.ends_with(&old[r.end..])
        {
            (r.start, r.end)
        } else {
            let start = old
                .chars()
                .zip(value.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum::<usize>();
            let tail = old[start..]
                .chars()
                .rev()
                .zip(value[start..].chars().rev())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum::<usize>();
            (start, old.len() - tail)
        };
        let add = &value[start..value.len() - (old.len() - end)];
        let mut next = AppRichText::default();
        next.append_slice(self.document(), 0..start, |_| {});
        let style = if start == r.start {
            self.typing_style()
        } else {
            self.document().at(start).cloned().unwrap_or_default()
        };
        next.push(add, style);
        next.append_slice(self.document(), end..old.len(), |_| {});
        let mut cursor = TextEditor::default();
        cursor.set_byte_selection(value, start + add.len(), start + add.len());
        self.commit(next, cursor)
    }

    pub fn event(&mut self, base: &str, command: &Command) -> bool {
        match command {
            Command::ChangeText { key, value } | Command::Cut { key, value, .. }
                if key.strip_prefix(base) == Some(".field") =>
            {
                self.changed(value)
            }
            Command::Click { key } => match key.strip_prefix(base) {
                Some(".bold") => self.format(AppRichFormat::Bold),
                Some(".underline") => self.format(AppRichFormat::Underline),
                Some(".strike") => self.format(AppRichFormat::Strike),
                Some(".highlight") => self.format(AppRichFormat::Highlight),
                Some(".clear") => self.format(AppRichFormat::Clear),
                Some(".undo") => self.undo(),
                Some(".redo") => self.redo(),
                _ => false,
            },
            _ => false,
        }
    }

    /// Call after field input. Never import a stale selection after undo.
    pub fn observe_field(&mut self, base: &str, node: &NodeSnapshot) -> bool {
        if node.key.strip_prefix(base) != Some(".field")
            || !matches!(&node.widget,Widget::Input{value,..} if value==self.document().text())
        {
            return false;
        }
        let (Some([start, end]), Some(caret)) = (node.selection, node.caret) else {
            return false;
        };
        self.set_preedit(node.preedit.clone().unwrap_or_default());
        self.select(if caret == start { end } else { start }, caret)
    }
    pub fn restore_focus(&self, base: &str, tree: &mut UiTree) -> Result<(), UiError> {
        tree.focus(&format!("{base}.field"))?;
        let r = self.selection();
        let caret = self.caret();
        tree.input(Input::SetTextSelection {
            anchor: if caret == r.start { r.end } else { r.start },
            caret,
        });
        Ok(())
    }

    pub fn view(&self, base: &str, label: &str, height: f32) -> View {
        self.view_sized(base, label, f32::INFINITY, height, 1.0)
    }

    /// Let the toolbar wrap before reducing any hit area. Height refers to
    /// the editable field, independent of how many toolbar rows are needed.
    pub fn view_sized(
        &self,
        base: &str,
        label: &str,
        width: f32,
        height: f32,
        text_scale: f32,
    ) -> View {
        let blocked = self.read_only || !self.preedit().is_empty();
        let mut tools = Vec::new();
        for (id, title, format) in [
            ("bold", "粗体", AppRichFormat::Bold),
            ("underline", "下划线", AppRichFormat::Underline),
            ("strike", "删除线", AppRichFormat::Strike),
            ("highlight", "高亮", AppRichFormat::Highlight),
        ] {
            let active = self.active(&format);
            tools.push(
                View::button(
                    format!("{base}.{id}"),
                    title,
                    if active {
                        ButtonStyle::Tonal
                    } else {
                        ButtonStyle::Text
                    },
                )
                .with_semantic_selected(active)
                .disabled(blocked),
            );
        }
        tools.push(
            View::button(format!("{base}.clear"), "清除格式", ButtonStyle::Text).disabled(blocked),
        );
        tools.push(
            View::button(format!("{base}.undo"), "撤销", ButtonStyle::Text)
                .disabled(blocked || self.undo.is_empty()),
        );
        tools.push(
            View::button(format!("{base}.redo"), "重做", ButtonStyle::Text)
                .disabled(blocked || self.redo.is_empty()),
        );
        let columns = ((width + 4.0) / (36.0 + 56.0 * text_scale.max(1.0)))
            .floor()
            .clamp(1.0, 7.0) as u16;
        let toolbar = View::group(format!("{base}.tools"), tools).with_layout(Layout {
            direction: if columns == 7 {
                Direction::Row
            } else {
                Direction::Grid
            },
            columns,
            gap: 4.0,
            ..Default::default()
        });
        let field = View::new(
            format!("{base}.field"),
            Widget::Input {
                label: label.into(),
                value: self.document().text.clone(),
                hint: String::new(),
                multiline: true,
            },
        )
        .with_layout(Layout {
            height: Some(height),
            ..Default::default()
        })
        .disabled(self.read_only);
        View::group(base, [toolbar, field]).with_layout(Layout {
            gap: 8.0,
            ..Default::default()
        })
    }
}
