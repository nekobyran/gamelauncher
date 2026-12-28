//! Material Plus 1.14.0 MPForm and MPFormRegistry (MIT).
//! The form owns validation state. Fields own their rendering. Submission
//! walks the current view tree in visual order, never in registration order.
use super::FeedbackSize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use ui_core::{Command, Layout, UiError, UiTree, View, Widget};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppFormValidationMode {
    #[default]
    OnSubmit,
    OnBlur,
    OnChange,
}

#[derive(Default)]
pub struct AppFormField {
    pub name: Option<String>,
    pub read_only: bool,
    pub required_message: Option<String>,
    pub validator: Option<fn(&Value) -> Option<String>>,
}

impl AppFormField {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }
    pub fn required(mut self, message: impl Into<String>) -> Self {
        self.required_message = Some(message.into());
        self
    }
    fn validate(&self, value: &Value) -> Option<String> {
        if self.read_only {
            return None;
        }
        if let Some(required) = &self.required_message
            && (value.is_null() || value == false || value == "")
        {
            return Some(required.clone());
        }
        self.validator.and_then(|validate| validate(value))
    }
}

#[derive(Debug, PartialEq)]
pub enum AppFormSubmission {
    Valid(BTreeMap<String, Value>),
    Invalid { key: String },
}

#[derive(Default)]
pub struct AppForm {
    pub children: Vec<View>,
    pub size: FeedbackSize,
    pub validation_mode: AppFormValidationMode,
    fields: BTreeMap<String, AppFormField>,
    shown: BTreeSet<String>,
    errors: BTreeMap<String, String>,
    cleared: BTreeSet<String>,
}

impl AppForm {
    pub fn new(children: impl IntoIterator<Item = View>) -> Self {
        Self {
            children: children.into_iter().collect(),
            ..Self::default()
        }
    }
    pub fn bind(&mut self, key: impl Into<String>, field: AppFormField) {
        self.fields.insert(key.into(), field);
    }
    pub fn unbind(&mut self, key: &str) {
        self.fields.remove(key);
        self.shown.remove(key);
    }
    pub fn set_errors(&mut self, errors: BTreeMap<String, String>) {
        if self.errors != errors {
            self.cleared.clear();
            self.errors = errors;
        }
    }
    pub fn changed(&mut self, key: &str) {
        if let Some(field) = self.fields.get(key) {
            if let Some(name) = &field.name
                && self.errors.contains_key(name)
            {
                self.cleared.insert(name.clone());
            }
            if self.validation_mode == AppFormValidationMode::OnChange {
                self.shown.insert(key.to_owned());
            }
        }
    }
    pub fn blurred(&mut self, key: &str) {
        if self.fields.contains_key(key) && self.validation_mode == AppFormValidationMode::OnBlur {
            self.shown.insert(key.to_owned());
        }
    }
    /// Apply a controlled field change. The host can instead update children
    /// directly and call changed after accepting a domain-specific edit.
    pub fn apply(&mut self, command: &Command) -> bool {
        fn visit(items: &mut [View], key: &str, event: &Command) -> bool {
            for item in items {
                if item.disabled {
                    continue;
                }
                if item.key == key {
                    match (&mut item.widget, event) {
                        (
                            Widget::Input { value, .. },
                            Command::ChangeText { value: text, .. }
                            | Command::Cut { value: text, .. },
                        ) => value.clone_from(text),
                        (
                            Widget::Checkbox { checked, .. }
                            | Widget::AppSwitch { checked, .. }
                            | Widget::Radio {
                                selected: checked, ..
                            },
                            Command::ChangeBool { value, .. },
                        ) => *checked = *value,
                        (Widget::Slider { value, .. }, Command::ChangeNumber { value: v, .. }) => {
                            *value = *v
                        }
                        _ => return false,
                    }
                    return true;
                }
                if visit(&mut item.children, key, event) {
                    return true;
                }
            }
            false
        }
        let key = match command {
            Command::ChangeText { key, .. }
            | Command::Cut { key, .. }
            | Command::ChangeBool { key, .. }
            | Command::ChangeNumber { key, .. } => key,
            _ => return false,
        };
        if !self.fields.get(key).is_some_and(|field| !field.read_only) {
            return false;
        }
        if !visit(&mut self.children, key, command) {
            return false;
        }
        self.changed(key);
        true
    }
    pub fn error_for(&self, key: &str) -> Option<String> {
        let field = self.fields.get(key)?;
        let mut result = None;
        visit_fields(&self.children, false, &mut |item, disabled| {
            if disabled || item.key != key {
                return;
            }
            if let Some(name) = &field.name
                && !self.cleared.contains(name)
                && let Some(message) = self.errors.get(name).filter(|s| !s.is_empty())
            {
                result = Some(message.clone());
            } else if self.shown.contains(key) {
                result = field.validate(&field_value(&item.widget));
            }
        });
        result
    }
    /// Server messages are presentation state. Only a failing local validator
    /// blocks submission, as in MPFormRegistry.submit.
    pub fn validate(&mut self) -> AppFormSubmission {
        let mut first = None;
        let mut values = BTreeMap::new();
        visit_fields(&self.children, false, &mut |item, disabled| {
            let Some(field) = self.fields.get(&item.key) else {
                return;
            };
            self.shown.insert(item.key.clone());
            if disabled {
                return;
            }
            let value = field_value(&item.widget);
            if first.is_none() && field.validate(&value).is_some() {
                first = Some(item.key.clone());
            }
            if let Some(name) = &field.name {
                values.insert(name.clone(), value);
            }
        });
        if let Some(key) = first {
            AppFormSubmission::Invalid { key }
        } else {
            AppFormSubmission::Valid(values)
        }
    }
    pub fn submit(&mut self, tree: &mut UiTree) -> Result<AppFormSubmission, UiError> {
        let result = self.validate();
        if let AppFormSubmission::Invalid { key } = &result {
            tree.focus(key)?;
        }
        Ok(result)
    }
    pub fn view(&self, key: &str) -> View {
        View::group(key.to_owned(), self.children.clone()).with_layout(Layout {
            gap: self.size.sheet_gap(),
            stretch_children: true,
            ..Default::default()
        })
    }
}
fn visit_fields(items: &[View], disabled: bool, visit: &mut impl FnMut(&View, bool)) {
    for item in items {
        let disabled = disabled || item.disabled;
        visit(item, disabled);
        visit_fields(&item.children, disabled, visit);
    }
}
fn field_value(widget: &Widget) -> Value {
    match widget {
        Widget::Input { value, .. } => Value::String(value.clone()),
        Widget::Checkbox { checked, .. }
        | Widget::AppSwitch { checked, .. }
        | Widget::Radio {
            selected: checked, ..
        } => Value::Bool(*checked),
        Widget::Slider { value, .. } => Value::from(*value),
        _ => Value::Null,
    }
}
