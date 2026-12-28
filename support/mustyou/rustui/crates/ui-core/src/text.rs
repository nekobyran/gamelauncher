use std::{borrow::Cow, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

/// Fit a single drawn line without splitting user-perceived characters.
pub fn ellipsize_line(
    text: &str,
    width: Option<f32>,
    mut measure: impl FnMut(&str) -> f32,
) -> Cow<'_, str> {
    let line_end = text
        .find(['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}'])
        .unwrap_or(text.len());
    let first_line = &text[..line_end];
    if line_end == text.len() && width.is_none_or(|limit| measure(first_line) <= limit) {
        return Cow::Borrowed(first_line);
    }
    let prefix = first_line.trim_end();
    let Some(limit) = width else {
        return Cow::Owned(format!("{prefix}…"));
    };
    if measure("…") > limit {
        return Cow::Borrowed("");
    }

    let mut buffer = String::with_capacity(prefix.len() + '…'.len_utf8());
    let ends: Vec<_> = prefix
        .grapheme_indices(true)
        .map(|(start, cluster)| start + cluster.len())
        .collect();
    let kept = ends.partition_point(|&end| {
        buffer.clear();
        // The last fitting grapheme may be a space between words. It still
        // advances the ellipsis, including when an RTL line is right aligned.
        buffer.push_str(&prefix[..end]);
        buffer.push('…');
        measure(&buffer) <= limit
    });
    let end = if kept == 0 { 0 } else { ends[kept - 1] };
    buffer.clear();
    buffer.push_str(&prefix[..end]);
    buffer.push('…');
    Cow::Owned(buffer)
}

/// Visual side of a text position at a wrap or bidirectional boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum TextAffinity {
    Upstream,
    #[default]
    Downstream,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEditor {
    caret: usize,
    anchor: usize,
    preedit: String,
    caret_affinity: TextAffinity,
}

impl TextEditor {
    pub fn at_end(value: &str) -> Self {
        Self {
            caret: value.len(),
            anchor: value.len(),
            preedit: String::new(),
            caret_affinity: TextAffinity::Downstream,
        }
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn caret_affinity(&self) -> TextAffinity {
        self.caret_affinity
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    pub fn set_preedit(&mut self, text: String) {
        self.preedit = text;
    }

    pub fn reconcile(&mut self, value: &str) {
        if !value.is_char_boundary(self.caret) {
            self.caret = snap_boundary(value, self.caret);
        }
        if !value.is_char_boundary(self.anchor) {
            self.anchor = snap_boundary(value, self.anchor);
        }
    }

    pub fn set_byte_selection(&mut self, value: &str, anchor: usize, caret: usize) -> bool {
        self.set_byte_selection_affinity(value, anchor, caret, TextAffinity::Downstream)
    }

    pub fn set_byte_selection_affinity(
        &mut self,
        value: &str,
        anchor: usize,
        caret: usize,
        affinity: TextAffinity,
    ) -> bool {
        if !value.is_char_boundary(anchor) || !value.is_char_boundary(caret) {
            return false;
        }
        self.anchor = anchor;
        self.caret = caret;
        self.caret_affinity = affinity;
        true
    }

    pub fn select_all(&mut self, value: &str) {
        self.caret = value.len();
        self.anchor = 0;
        self.caret_affinity = TextAffinity::Downstream;
    }

    pub fn move_to(&mut self, value: &str, position: usize, extend: bool) {
        self.caret = snap_boundary(value, position);
        self.caret_affinity = TextAffinity::Downstream;
        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn previous(&self, value: &str) -> usize {
        value[..self.caret]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    pub fn next(&self, value: &str) -> usize {
        value[self.caret..]
            .graphemes(true)
            .next()
            .map_or(self.caret, |g| self.caret + g.len())
    }

    pub fn replace(&mut self, value: &str, replacement: &str) -> String {
        let range = self.selection();
        let mut result = value.to_owned();
        result.replace_range(range.clone(), replacement);
        self.preedit.clear();
        let end = range.start + replacement.len();
        let next = result
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= end)
            .unwrap_or(result.len());
        self.move_to(&result, next, false);
        result
    }

    pub fn backspace(&mut self, value: &str) -> String {
        if self.selection().is_empty() {
            self.anchor = self.previous(value);
        }
        self.replace(value, "")
    }

    pub fn delete(&mut self, value: &str) -> String {
        if self.selection().is_empty() {
            self.anchor = self.next(value);
        }
        self.replace(value, "")
    }
}

fn snap_boundary(value: &str, position: usize) -> usize {
    if position >= value.len() {
        return value.len();
    }
    value
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .take_while(|&index| index <= position)
        .last()
        .unwrap_or(0)
}
