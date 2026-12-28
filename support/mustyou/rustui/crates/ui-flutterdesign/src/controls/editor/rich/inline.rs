//! Compose Rich Editor 1.3 trigger and inline interchange semantics.
//! Parses an inline subset only. Link IDs are inert, including in HTML export.
use super::{AppInlineStyle, AppRichText, AppRichTextEditor};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppTriggerQuery {
    pub trigger: char,
    pub query: String,
    pub range: Range<usize>,
}

impl AppRichTextEditor {
    /// The host can position suggestions using layout.caret_rect(query.range.end).
    /// Trigger characters inside an email or an already committed link are inert.
    pub fn trigger_query(&self) -> Option<AppTriggerQuery> {
        if self.read_only || !self.selection().is_empty() || !self.preedit().is_empty() {
            return None;
        }
        let end = self.caret();
        let before = &self.document().text()[..end];
        let mut start = 0;
        for (count, (i, c)) in before.char_indices().rev().enumerate() {
            if c.is_whitespace() {
                start = i + c.len_utf8();
                break;
            }
            if count > 50 {
                return None;
            }
        }
        let token = &before[start..];
        let trigger = token.chars().next()?;
        if !matches!(trigger, '@' | '#') || self.document().at(start)?.link.is_some() {
            return None;
        }
        Some(AppTriggerQuery {
            trigger,
            query: token[trigger.len_utf8()..].to_string(),
            range: start..end,
        })
    }

    /// Commit only if the query under the caret still matches the suggestion.
    /// The following space is outside the link. Undo restores the typed query
    /// and its original caret rather than a transient selection.
    pub fn accept_trigger(&mut self, query: &AppTriggerQuery, id: &str, label: &str) -> bool {
        if self.trigger_query().as_ref() != Some(query) || id.is_empty() || label.is_empty() {
            return false;
        }
        let kind = if query.trigger == '@' {
            "mention"
        } else {
            "hashtag"
        };
        let mut style = self.typing_style();
        style.link = Some(format!("trigger:{kind}:{id}"));
        let mut doc = AppRichText::default();
        doc.append_slice(self.document(), 0..query.range.start, |_| {});
        doc.push(&format!("{}{label}", query.trigger), style);
        let suffix = &self.document().text()[query.range.end..];
        let caret = if let Some(space) = suffix.chars().next().filter(|c| c.is_whitespace()) {
            doc.text.len() + space.len_utf8()
        } else {
            doc.push(" ", AppInlineStyle::default());
            doc.text.len()
        };
        doc.append_slice(
            self.document(),
            query.range.end..self.document().text.len(),
            |_| {},
        );
        let mut cursor = self.current.cursor.clone();
        cursor.set_byte_selection(&doc.text, caret, caret);
        self.commit(doc, cursor)
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn escape_md(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '~' | '[' | ']' | '(' | ')' | '<' | '>') {
            result.push('\\');
        }
        result.push(c);
    }
    result
}

fn split_unescaped<'a>(text: &'a str, delim: &str) -> Option<(&'a str, &'a str)> {
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if text[i..].starts_with(delim) {
            return Some((&text[..i], &text[i + delim.len()..]));
        }
    }
    None
}

fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        result.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    result
}

impl AppRichText {
    /// Inline emphasis, strikeout, underline, links and Compose trigger tokens.
    /// Unsupported blocks stay literal. No code, HTML or embedded media runs.
    pub fn from_inline_markdown(source: &str) -> Self {
        let mut doc = Self::default();
        doc.read_inline(source, AppInlineStyle::default());
        doc
    }

    fn read_inline(&mut self, mut text: &str, style: AppInlineStyle) {
        let mut plain = String::new();
        while !text.is_empty() {
            if let Some(rest) = text.strip_prefix('\\')
                && let Some(c) = rest.chars().next()
                && c.is_ascii_punctuation()
            {
                plain.push(c);
                text = &rest[c.len_utf8()..];
                continue;
            }
            let mut nested = style.clone();
            let marked = if let Some(rest) = text.strip_prefix("**").filter(|_| !style.bold) {
                nested.bold = true;
                split_unescaped(rest, "**")
            } else if let Some(rest) = text.strip_prefix("~~").filter(|_| !style.strike) {
                nested.strike = true;
                split_unescaped(rest, "~~")
            } else if let Some(rest) = text.strip_prefix("<u>").filter(|_| !style.underline) {
                nested.underline = true;
                split_unescaped(rest, "</u>")
            } else if let Some(rest) = text.strip_prefix('[').filter(|_| style.link.is_none())
                && let Some((label, dest)) = split_unescaped(rest, "](")
                && let Some((id, after)) = split_unescaped(dest, ")")
                && !id.is_empty()
            {
                nested.link = Some(unescape(id));
                Some((label, after))
            } else {
                None
            };
            if let Some((inner, after)) = marked
                && !inner.is_empty()
            {
                self.push(&plain, style.clone());
                plain.clear();
                self.read_inline(inner, nested);
                text = after;
            } else {
                let first = text.chars().next().unwrap();
                plain.push(first);
                text = &text[first.len_utf8()..];
            }
        }
        self.push(&plain, style);
    }

    /// Ink and transient highlight are not representable in plain Markdown.
    pub fn to_inline_markdown(&self) -> String {
        let mut result = String::new();
        for run in self.spans() {
            let mut text = escape_md(&self.text[run.range.clone()]);
            let style = &run.style;
            if style.underline {
                text = format!("<u>{text}</u>");
            }
            if style.strike {
                text = format!("~~{text}~~");
            }
            if style.bold {
                text = format!("**{text}**");
            }
            if let Some(link) = &style.link {
                text = format!("[{text}]({})", escape_md(link));
            }
            result.push_str(&text);
        }
        result
    }

    /// Application links are data attributes, never executable href values.
    pub fn to_html_fragment(&self) -> String {
        let mut result = String::new();
        for run in self.spans() {
            let style = &run.style;
            let mut text = escape_html(&self.text[run.range.clone()]).replace('\n', "<br>");
            for (active, tag) in [
                (style.highlight, "mark"),
                (style.underline, "u"),
                (style.strike, "s"),
                (style.bold, "strong"),
            ] {
                if active {
                    text = format!("<{tag}>{text}</{tag}>");
                }
            }
            if let Some(link) = &style.link {
                let attrs = match link
                    .strip_prefix("trigger:")
                    .and_then(|s| s.split_once(':'))
                {
                    Some((trigger, id)) => format!(
                        "data-trigger=\"{}\" data-id=\"{}\"",
                        escape_html(trigger),
                        escape_html(id)
                    ),
                    None => format!("data-link=\"{}\"", escape_html(link)),
                };
                text = format!("<span {attrs}>{text}</span>");
            }
            result.push_str(&text);
        }
        result
    }
}
