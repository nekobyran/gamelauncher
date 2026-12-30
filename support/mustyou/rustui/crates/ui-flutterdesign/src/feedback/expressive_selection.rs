//! Standalone selection controls corresponding to the checkbox and radio_button
//! modules of material_3_expressive 1.2.5. MIT © 2026 Paa Developments.
use super::surface::{at, sized};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::motion::{STANDARD_SPATIAL_DAMPING, STANDARD_SPATIAL_STIFFNESS, sample_spring};
use ui_core::{
    Bounds, ColorRole, Command, KeyInput, MaterialIcon, Role, Size, View, Widget,
    model::HitTargetStyle,
};

/// Labels are independent slots. A custom child retains its own color.
/// The text supplied as the accessible name describes the whole target.
pub struct AppChoiceLabel {
    pub name: String,
    pub child: Option<(View, Size)>,
    pub rtl: bool,
    pub focusable: bool,
    pub autofocus: bool,
    pub disabled: bool,
    pub error: bool,
    pub hovered: bool,
    pub focused: bool,
    pub pressed: bool,
}
impl AppChoiceLabel {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            child: None,
            rtl: false,
            focusable: true,
            autofocus: false,
            disabled: false,
            error: false,
            hovered: false,
            focused: false,
            pressed: false,
        }
    }
    fn idle_ink(&self, active: bool) -> ColorRole {
        if self.disabled {
            return ColorRole::OnSurface;
        }
        if self.error {
            return ColorRole::Error;
        }
        if active {
            return ColorRole::Primary;
        }
        if self.hovered || self.focused || self.pressed {
            ColorRole::OnSurface
        } else {
            ColorRole::OnSurfaceVariant
        }
    }
    fn control(
        &self,
        key: &str,
        role: Role,
        selected: Option<bool>,
        glyph: View,
        slot: f32,
        hit: f32,
    ) -> View {
        let label_size = self.child.as_ref().map(|v| v.1);
        let width = slot + label_size.map_or(0., |s| s.width + 8.);
        let height = slot.max(label_size.map_or(0., |s| s.height));
        let x = if self.rtl { width - slot } else { 0. };
        let active = selected != Some(false);
        let err = role == Role::CheckBox && self.error;
        let base = if err {
            ColorRole::Error
        } else if active {
            ColorRole::Primary
        } else {
            ColorRole::OnSurface
        };
        let pressed = if err {
            ColorRole::Error
        } else if active {
            ColorRole::OnSurface
        } else {
            ColorRole::Primary
        };
        let mut style =
            HitTargetStyle::new(base, hit * 0.5, 0.08, 0.1, 0.1).with_keyboard_focus_only();
        style.pressed_color = pressed;
        style.autofocus = self.autofocus && self.focusable;
        style.exclude_focus = !self.focusable;
        style.bounds = Some(Bounds::new(
            x + (slot - hit) / 2.,
            (height - hit) / 2.,
            hit,
            hit,
        ));
        let mut target = View::new(
            key.to_owned(),
            Widget::HitTarget {
                label: self.name.clone(),
            },
        )
        .with_semantic_role(role)
        .with_semantic_value(match selected {
            None => "部分选中",
            Some(true) => "已选中",
            Some(false) => "未选中",
        })
        .with_hit_target_style(style)
        .disabled(self.disabled);
        if let Some(value) = selected {
            target = target.with_semantic_selected(value);
        }
        let mut children = vec![
            at(target, 0., 0., width, height),
            at(
                glyph.with_input_excluded().with_semantics_excluded(),
                x,
                (height - slot) / 2.,
                slot,
                slot,
            ),
        ];
        if let Some((item, s)) = &self.child {
            let mut label = item.clone().with_input_excluded().with_semantics_excluded();
            if let Widget::Text { color, .. } = &mut label.widget {
                *color = ColorRole::OnSurface;
                if self.disabled {
                    label = label.with_opacity(0.38);
                }
            }
            children.push(at(
                label,
                if self.rtl { 0. } else { slot + 8. },
                (height - s.height) / 2.,
                s.width,
                s.height,
            ));
        }
        sized(View::group(format!("{key}.row"), children), width, height)
    }
}

pub struct AppCheckbox {
    pub label: AppChoiceLabel,
    pub tristate: bool,
    pub box_size: f32,
    pub hit_size: f32,
    pub target_size: f32,
    pub checked_child: Option<View>,
    pub unchecked_child: Option<View>,
    pub check_padding: [f32; 4],
    value: Option<bool>,
    fill: AppMotionController,
    pulse: Option<Duration>,
}
impl AppCheckbox {
    pub fn new(name: impl Into<String>, value: bool) -> Self {
        let fill = AppMotionController::new(
            AppMotionSpec::new(
                Duration::from_millis(150),
                AppMotionCurve::Cubic(0.2, 0., 0., 1.),
            ),
            if value { 1. } else { 0. },
            false,
        );
        Self {
            label: AppChoiceLabel::new(name),
            tristate: false,
            box_size: 18.,
            hit_size: 40.,
            target_size: 48.,
            checked_child: None,
            unchecked_child: None,
            check_padding: [0.; 4],
            value: Some(value),
            fill,
            pulse: None,
        }
    }
    pub fn tristate(name: impl Into<String>, value: Option<bool>) -> Self {
        let mut item = Self::new(name, value != Some(false));
        item.tristate = true;
        item.value = value;
        item
    }
    pub fn value(&self) -> Option<bool> {
        self.value
    }
    /// The outer Option reports whether this event belongs to this control.
    /// The inner one is the nullable value requested from the owner.
    pub fn command(&self, key: &str, command: &Command) -> Option<Option<bool>> {
        if self.label.disabled || !matches!(command,Command::Click{key:id}if id==key) {
            return None;
        }
        Some(match self.value {
            Some(false) => Some(true),
            Some(true) if self.tristate => None,
            _ => Some(false),
        })
    }
    pub fn set_value(&mut self, value: Option<bool>, reduced: bool) {
        assert!(
            self.tristate || value.is_some(),
            "a mixed value requires tristate"
        );
        self.fill.set_reduce_motion(reduced);
        if reduced {
            self.pulse = None;
        }
        if self.value == value {
            return;
        }
        let active = value != Some(false);
        if active != (self.value != Some(false)) {
            self.fill.animate_to(if active { 1. } else { 0. });
        }
        self.value = value;
        self.pulse = (!reduced).then_some(Duration::ZERO);
    }
    fn scale(&self) -> (f64, f64) {
        self.pulse.map_or((1., 0.), |t| {
            sample_spring(
                0.88,
                1.,
                0.,
                STANDARD_SPATIAL_STIFFNESS,
                STANDARD_SPATIAL_DAMPING,
                t.as_secs_f64(),
            )
        })
    }
    pub fn advance(&mut self, dt: Duration, reduced: bool) -> bool {
        let active = self.pulse.is_some() || self.fill.is_animating();
        self.fill.set_reduce_motion(reduced);
        self.fill.advance_reference_tween(dt);
        if let Some(elapsed) = self.pulse {
            self.pulse = Some(elapsed + dt);
            let (value, velocity) = self.scale();
            if reduced || ((value - 1.).abs() < 0.001 && velocity.abs() < 0.001) {
                self.pulse = None;
            }
        }
        active
    }
    pub fn view(&self, key: &str) -> View {
        let slot = self.hit_size.max(self.target_size);
        let side = self.box_size;
        let scale = side / 18.;
        let center = (slot - side) / 2.;
        let custom = match self.value {
            Some(true) => self.checked_child.as_ref(),
            Some(false) => self.unchecked_child.as_ref(),
            None => None,
        };
        let box_view = if let Some(item) = custom {
            item.clone()
        } else {
            let t = self.fill.progress().clamped() as f32;
            let alpha = if self.label.disabled { 0.38 } else { 1. };
            let active = self.value != Some(false);
            let ink = self.label.idle_ink(true);
            let mut face = View::new(
                format!("{key}.box"),
                Widget::Surface {
                    color: ink,
                    radius: 2.,
                },
            )
            .with_surface_alpha(t * alpha);
            let border = 2. * (1. - t) * scale.clamp(0.5, 2.);
            if border > 0. {
                face = face.with_surface_border(self.label.idle_ink(active), border, alpha);
            }
            let mark = if self.label.disabled {
                ColorRole::Surface
            } else if self.label.error {
                ColorRole::OnError
            } else {
                ColorRole::OnPrimary
            };
            match self.value {
                None => face.with_children([at(
                    View::new(
                        format!("{key}.mixed"),
                        Widget::Surface {
                            color: mark,
                            radius: 0.,
                        },
                    ),
                    4. * scale,
                    8. * scale,
                    10. * scale,
                    2. * scale,
                )]),
                Some(true) => {
                    let [left, top, right, bottom] = self.check_padding;
                    let icon = View::new(
                        format!("{key}.check"),
                        Widget::Icon {
                            icon: MaterialIcon::Check,
                            size: side,
                            color: mark,
                        },
                    );
                    face.with_children([at(
                        icon,
                        (left - right) * scale,
                        (top - bottom) * scale,
                        side,
                        side,
                    )])
                }
                Some(false) => face,
            }
        };
        let growth = self.scale().0 as f32;
        let mut glyph = at(box_view, center, center, side, side);
        if growth != 1. {
            glyph = glyph.with_scale(growth, growth, side * 0.5, side * 0.5);
        }
        let frame = View::group(format!("{key}.graphic"), [glyph]);
        self.label
            .control(key, Role::CheckBox, self.value, frame, slot, self.hit_size)
    }
}
pub struct AppRadio {
    pub id: String,
    pub label: AppChoiceLabel,
    selected: bool,
    dot: AppMotionController,
}
impl AppRadio {
    pub fn new(id: impl Into<String>, label: impl Into<String>, selected: bool) -> Self {
        let dot = AppMotionController::new(
            AppMotionSpec::new(
                Duration::from_millis(200),
                AppMotionCurve::Cubic(0.05, 0.7, 0.1, 1.),
            ),
            if selected { 1. } else { 0. },
            false,
        );
        Self {
            id: id.into(),
            label: AppChoiceLabel::new(label),
            selected,
            dot,
        }
    }
    pub fn selected(&self) -> bool {
        self.selected
    }
    pub fn set_selected(&mut self, selected: bool, reduced: bool) {
        self.dot.set_reduce_motion(reduced);
        if selected != self.selected {
            self.selected = selected;
            self.dot.animate_to(if selected { 1. } else { 0. });
        }
    }
    pub fn advance(&mut self, dt: Duration, reduced: bool) -> bool {
        let active = self.dot.is_animating();
        self.dot.set_reduce_motion(reduced);
        self.dot.advance_reference_tween(dt);
        active
    }
    pub fn command(&self, key: &str, command: &Command) -> Option<&str> {
        (!self.selected
            && !self.label.disabled
            && matches!(command,Command::Click{key:id} if id==key))
        .then_some(&self.id)
    }
    pub fn view(&self, key: &str) -> View {
        let glyph = self.indicator(key, 48.0, 20.0);
        self.label
            .control(key, Role::Radio, Some(self.selected), glyph, 48., 40.)
    }

    /// Use the same animated indicator inside a radio list tile. The tile
    /// owns the single hit target and accessible name for the complete row.
    pub(crate) fn indicator(&self, key: &str, slot: f32, diameter: f32) -> View {
        let t = self.dot.progress().clamped() as f32;
        let ink = self.label.idle_ink(self.selected);
        let alpha = if self.label.disabled { 0.38 } else { 1. };
        let circle = View::new(
            format!("{key}.ring"),
            Widget::Surface {
                color: ink,
                radius: diameter * 0.5,
            },
        )
        .with_surface_alpha(0.)
        .with_surface_border(ink, 2., alpha);
        let inset = (slot - diameter) * 0.5;
        let mut parts = vec![at(circle, inset, inset, diameter, diameter)];
        if t > 0. {
            let mut dot = View::new(
                format!("{key}.dot"),
                Widget::Surface {
                    color: ink,
                    radius: diameter * 0.25,
                },
            )
            .with_surface_alpha(alpha);
            if t < 1. {
                dot = dot.with_scale(t, t, diameter * 0.25, diameter * 0.25);
            }
            let inset = (slot - diameter * 0.5) * 0.5;
            parts.push(at(dot, inset, inset, diameter * 0.5, diameter * 0.5));
        }
        sized(View::group(format!("{key}.graphic"), parts), slot, slot)
    }
}

pub struct AppRadioGroup {
    pub items: Vec<AppRadio>,
    pub label: String,
    pub horizontal: bool,
    pub rtl: bool,
    pub gap: f32,
}
impl AppRadioGroup {
    pub fn new(label: impl Into<String>, items: impl IntoIterator<Item = AppRadio>) -> Self {
        Self {
            items: items.into_iter().collect(),
            label: label.into(),
            horizontal: false,
            rtl: false,
            gap: 0.,
        }
    }
    pub fn set_value(&mut self, value: Option<&str>, reduced: bool) {
        for item in &mut self.items {
            item.set_selected(Some(item.id.as_str()) == value, reduced);
        }
    }
    pub fn value(&self) -> Option<&str> {
        self.items
            .iter()
            .find(|i| i.selected())
            .map(|i| i.id.as_str())
    }
    pub fn command(&self, key: &str, event: &Command) -> Option<&str> {
        self.items
            .iter()
            .find_map(|item| item.command(&format!("{key}.{}", item.id), event))
    }
    /// Resolve directional traversal in visual order, skipping disabled members.
    /// The owner applies the requested value and focus together.
    pub fn key(&self, focused: Option<&str>, key: KeyInput) -> Option<&str> {
        let mut choices = self
            .items
            .iter()
            .filter(|i| i.label.focusable && !i.label.disabled)
            .collect::<Vec<_>>();
        if choices.is_empty() {
            return None;
        }
        if self.horizontal && self.rtl {
            choices.reverse();
        }
        let cursor = choices.iter().position(|i| Some(i.id.as_str()) == focused);
        let n = choices.len();
        let next = match key {
            KeyInput::Down | KeyInput::Right => cursor.map_or(0, |i| (i + 1) % n),
            KeyInput::Up | KeyInput::Left => cursor.map_or(n - 1, |i| (i + n - 1) % n),
            _ => return None,
        };
        Some(&choices[next].id)
    }
    pub fn advance(&mut self, dt: Duration, reduced: bool) -> bool {
        let mut active = false;
        for item in &mut self.items {
            active |= item.advance(dt, reduced);
        }
        active
    }
    pub fn view(&self, key: &str) -> View {
        let mut children = Vec::with_capacity(self.items.len());
        let (mut w, mut h) = (0_f32, 0_f32);
        let mut enabled = self
            .items
            .iter()
            .filter(|item| item.label.focusable && !item.label.disabled);
        let active = enabled
            .clone()
            .find(|i| i.label.focused)
            .or_else(|| enabled.clone().find(|i| i.selected()));
        let first = enabled.next();
        let last = enabled.next_back().or(first);
        for item in &self.items {
            let mut child = item.view(&format!("{key}.{}", item.id));
            let on_tab = if let Some(current) = active {
                current.id == item.id
            } else {
                first.is_some_and(|i| i.id == item.id) || last.is_some_and(|i| i.id == item.id)
            };
            child.children[0]
                .hit_target_style
                .as_mut()
                .unwrap()
                .skip_traversal = !on_tab;
            let (width, height) = (child.layout.width.unwrap(), child.layout.height.unwrap());
            let gap = if children.is_empty() { 0. } else { self.gap };
            let (x, y) = if self.horizontal {
                (w + gap, 0.)
            } else {
                (0., h + gap)
            };
            w = w.max(x + width);
            h = h.max(y + height);
            children.push(at(child, x, y, width, height));
        }
        if self.rtl {
            for item in &mut children {
                let pos = item.layout.absolute.as_mut().unwrap();
                pos.left = w - pos.left - item.layout.width.unwrap();
            }
        }
        sized(View::group(key.to_owned(), children), w, h)
            .with_semantic_role(Role::Group)
            .with_semantic_value(self.label.clone())
    }
}
