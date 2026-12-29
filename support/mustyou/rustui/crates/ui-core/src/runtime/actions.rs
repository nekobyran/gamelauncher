use super::*;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum RangeInputError {
    #[error("slider is not available for input")]
    Inactive,
    #[error("node is not a slider")]
    NotSlider,
    #[error("slider value must be finite")]
    NonFinite,
}

impl UiTree {
    /// Pointer-like range input without changing focus. Split handles are
    /// continuous even when their keyboard adjustment uses a discrete step.
    pub fn range_command(&self, key: &str, value: f32) -> Result<Command, RangeInputError> {
        let node = self
            .nodes
            .get(key)
            .filter(|n| !n.disabled && !n.input_excluded)
            .ok_or(RangeInputError::Inactive)?;
        let Widget::Slider { min, max, step, .. } = node.widget else {
            return Err(RangeInputError::NotSlider);
        };
        if !value.is_finite() {
            return Err(RangeInputError::NonFinite);
        }
        let rounded = if !node.split_handle && step > 0.0 && value != max {
            min + ((value - min) / step).round() * step
        } else {
            value
        };
        Ok(Command::ChangeNumber {
            key: key.to_owned(),
            value: rounded.clamp(min, max),
        })
    }

    pub fn action_click(&mut self, key: &str) -> Result<Option<Command>, UiError> {
        // Accessibility activation is a tap. A preceding request for focus
        // may have come from the platform's invoke pattern, not the keyboard.
        if self
            .nodes
            .get(key)
            .and_then(|node| node.hit_target_style)
            .is_some_and(|style| style.keyboard_focus_only)
        {
            self.focus_from_pointer(key)?;
        } else {
            self.focus(key)?;
        }
        Ok(self.activate(key))
    }

    /// Accessibility changes follow the same bounds and divisions as key input.
    pub fn action_number(&mut self, key: &str, target: f64) -> Result<Option<Command>, UiError> {
        let Some(Widget::Slider {
            value,
            min,
            max,
            step,
            ..
        }) = self.nodes.get(key).map(|node| &node.widget)
        else {
            return Err(UiError::InactiveNode(key.to_owned()));
        };
        if !target.is_finite() {
            return Ok(None);
        }
        let change = number_change(key, *value, target as f32, *min, *max, *step);
        self.focus(key)?;
        Ok(change)
    }

    pub fn action_text(&mut self, key: &str, text: &str) -> Result<Option<Command>, UiError> {
        if !matches!(
            self.nodes.get(key).map(|node| &node.widget),
            Some(Widget::Input { .. })
        ) {
            return Err(UiError::InactiveNode(key.to_owned()));
        }
        self.focus(key)?;
        Ok(self.insert(text))
    }
}
