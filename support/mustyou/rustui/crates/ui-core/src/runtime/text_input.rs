//! Editor operations use masked offsets for obscured fields.
use super::*;
use crate::model::ObscuredInput;

impl UiTree {
    pub(super) fn insert(&mut self, string: &str) -> Option<Command> {
        let key = self.focused.as_ref()?;
        let node = self.nodes.get_mut(key)?;
        let snapshot = &node.snapshot;
        let Widget::Input {
            value, multiline, ..
        } = &snapshot.widget
        else {
            return None;
        };
        let filtered: String = string
            .chars()
            .filter(|c| !c.is_control() || (*multiline && *c == '\n'))
            .collect();
        if filtered.is_empty() {
            return None;
        }
        let edit = node.edit.as_mut()?;
        let value = if let Some(secret) = node.input_secret.as_ref() {
            let updated = secret.replace(value, edit.selection(), &filtered)?;
            edit.replace(value, &ObscuredInput::mask(&filtered));
            updated
        } else {
            edit.replace(value, &filtered)
        };
        Some(Command::ChangeText {
            key: key.clone(),
            value,
        })
    }

    pub(super) fn replace_text_range(
        &mut self,
        range: std::ops::Range<usize>,
        text: &str,
        anchor: usize,
        caret: usize,
    ) -> Option<Command> {
        let key = self.focused.as_ref()?;
        let node = self.nodes.get_mut(key)?;
        let snapshot = &node.snapshot;
        let Widget::Input {
            value, multiline, ..
        } = &snapshot.widget
        else {
            return None;
        };
        value.get(range.clone())?;
        if text
            .chars()
            .any(|ch| ch.is_control() && !(*multiline && ch == '\n'))
        {
            return None;
        }
        let mut updated = value.clone();
        updated.replace_range(range.clone(), text);
        let editor = node.edit.as_mut()?;
        if let Some(secret) = node.input_secret.as_ref() {
            let to_mask = |offset| {
                updated
                    .get(..offset)
                    .map(|part| part.chars().count() * '•'.len_utf8())
            };
            if !editor.set_byte_selection(
                &ObscuredInput::mask(&updated),
                to_mask(anchor)?,
                to_mask(caret)?,
            ) {
                return None;
            }
            editor.set_preedit(String::new());
            return Some(Command::ChangeText {
                key: key.clone(),
                value: secret.replace(value, range, text)?,
            });
        }
        if !editor.set_byte_selection(&updated, anchor, caret) {
            return None;
        }
        editor.set_preedit(String::new());
        (updated != *value).then(|| Command::ChangeText {
            key: key.clone(),
            value: updated,
        })
    }

    pub(super) fn key(&mut self, input: KeyInput, shift: bool, shortcut: bool) -> Option<Command> {
        if self
            .focused
            .as_ref()
            .and_then(|key| self.nodes.get(key))
            .is_some_and(|node| {
                matches!(
                    node.widget,
                    Widget::AppSwitch { .. } | Widget::Slider { .. }
                ) || (matches!(node.widget, Widget::HitTarget { .. })
                    && node.hit_target_style.is_some())
            })
        {
            self.focus_by_pointer = false;
        }
        if input == KeyInput::Escape {
            return Some(Command::Back);
        }
        if input == KeyInput::Tab {
            self.focus_next(shift);
            return None;
        }
        let key = self.focused.clone()?;
        let node = self.nodes.get_mut(&key)?;
        if let Widget::Slider {
            value,
            min,
            max,
            step,
            ..
        } = node.widget
        {
            if node.split_handle {
                let delta = step * if shift { 4.0 } else { 1.0 };
                let next = match input {
                    KeyInput::Left => value - delta,
                    KeyInput::Right => value + delta,
                    KeyInput::Home => min,
                    KeyInput::End => max,
                    _ => return None,
                };
                self.focus_by_pointer = false;
                return Some(Command::ChangeNumber {
                    key,
                    value: next.clamp(min, max),
                });
            }
            let increment = if step > 0.0 {
                step
            } else if let Some(spec) = &node.slider_visual {
                (max - min) * spec.continuous_step
            } else {
                (max - min) / 100.0
            };
            let sign = if node.layout.rtl { -1.0 } else { 1.0 };
            let next = match input {
                KeyInput::Left => value - sign * increment,
                KeyInput::Right => value + sign * increment,
                KeyInput::Down => value - increment,
                KeyInput::Up => value + increment,
                KeyInput::Home => min,
                KeyInput::End => max,
                _ => return None,
            };
            return number_change(&key, value, next, min, max, step);
        }
        let snapshot = &node.snapshot;
        if let Widget::Input {
            value, multiline, ..
        } = &snapshot.widget
        {
            let edit = node.edit.as_mut()?;
            let selection = edit.selection();
            let change = match input {
                KeyInput::A if shortcut => {
                    edit.select_all(value);
                    return None;
                }
                KeyInput::C | KeyInput::X if shortcut => {
                    if snapshot.obscured_input {
                        return None;
                    }
                    let selected = value[selection].to_owned();
                    if selected.is_empty() {
                        return None;
                    }
                    if input == KeyInput::X {
                        let value = edit.replace(value, "");
                        return Some(Command::Cut {
                            key,
                            text: selected,
                            value,
                        });
                    }
                    return Some(Command::Copy { text: selected });
                }
                KeyInput::V if shortcut => return Some(Command::Paste),
                KeyInput::Backspace => edit.backspace(value),
                KeyInput::Delete => edit.delete(value),
                KeyInput::Enter if *multiline => edit.replace(value, "\n"),
                KeyInput::Left | KeyInput::Right | KeyInput::Home | KeyInput::End => {
                    let position = match input {
                        KeyInput::Left if !shift && !selection.is_empty() => selection.start,
                        KeyInput::Right if !shift && !selection.is_empty() => selection.end,
                        KeyInput::Left => edit.previous(value),
                        KeyInput::Right => edit.next(value),
                        KeyInput::Home => 0,
                        KeyInput::End => value.len(),
                        _ => unreachable!(),
                    };
                    edit.move_to(value, position, shift);
                    return None;
                }
                _ => return None,
            };
            if change == *value {
                return None;
            }
            let change = if let Some(secret) = node.input_secret.as_ref() {
                let start = edit.caret();
                let removed = value.len() - change.len();
                secret.replace(value, start..start + removed, "")?
            } else {
                change
            };
            return Some(Command::ChangeText { key, value: change });
        }
        matches!(input, KeyInput::Enter | KeyInput::Space)
            .then(|| self.activate(&key))
            .flatten()
    }
}
