use std::time::Duration;
use ui_core::{ButtonStyle, ColorRole, Input, KeyInput, Layout, NodeSnapshot, Phase, View, Widget};
use ui_flutterdesign::controls::{
    AppAttachedCardExpand, AppCircularCapacityIndicator, AppCustomPaintedSignalControl, AppSlider,
    AppWavyProgressIndicator, CapacityColors, SignalColors, SliderColors, SliderKey,
};
use ui_material3::{Density, Theme, rect};
use ui_render::{CpuRenderer, Point, Rect, Scene, Size, TextStyle};

pub(super) struct References {
    pub slider: AppSlider,
    waves: AppWavyProgressIndicator,
    capacity: AppCircularCapacityIndicator,
    signal: AppCustomPaintedSignalControl,
    attached: AppAttachedCardExpand,
    attached_activated: bool,
    slider_bounds: Rect,
    slider_clip: Rect,
}

impl Default for References {
    fn default() -> Self {
        let mut slider = AppSlider::new(0.58);
        slider.track_height = 32.0;
        slider.divisions = Some(10);
        slider.semantic_label = Some("Capsule slider".to_owned());
        let mut capacity = AppCircularCapacityIndicator::new(0.68);
        capacity.title = Some("Capacity".to_owned());
        Self {
            slider,
            capacity,
            waves: AppWavyProgressIndicator::linear(Some(0.62)),
            signal: AppCustomPaintedSignalControl::new(0.58, "Signal", "58%"),
            attached: AppAttachedCardExpand::new(false, false),
            attached_activated: false,
            slider_bounds: Rect::ZERO,
            slider_clip: Rect::ZERO,
        }
    }
}

impl References {
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let seconds = elapsed.as_secs_f64();
        self.waves.advance(seconds, reduce_motion);
        self.capacity.advance(seconds, reduce_motion);
        let before = (self.attached.height_fraction(), self.attached.opacity());
        self.attached.advance(seconds, reduce_motion);
        before != (self.attached.height_fraction(), self.attached.opacity())
    }

    pub fn toggle(&mut self, reduce_motion: bool) {
        self.attached
            .set_visible(!self.attached.visible, reduce_motion);
    }

    pub fn activate_attached(&mut self) {
        self.attached_activated = true;
    }

    pub fn update_view(&self, view: &mut View, width: f32) {
        if let Widget::Slider { value, .. } = &mut view.widget {
            if view.key == "reference.capsule" {
                *value = self.slider.value as f32;
            }
        }
        if view.key == "reference.shapes" {
            let color = ColorRole::SurfaceContainerHigh;
            let anchor = View::new(
                "reference.attached.anchor",
                Widget::Surface { color, radius: 0.0 },
            )
            .with_children([View::button(
                "reference.expand",
                "Expand attached card",
                ButtonStyle::Text,
            )
            .with_semantic_expanded(self.attached.visible)]);
            let child = View::group(
                "reference.attached.content",
                [
                    View::new(
                        "reference.attached.label",
                        Widget::Text {
                            text: if self.attached_activated {
                                "Attached action activated"
                            } else {
                                "Attached surface"
                            }
                            .to_owned(),
                            size: 14.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    ),
                    View::button(
                        "reference.attached.action",
                        "Attached action",
                        ButtonStyle::Text,
                    ),
                ],
            )
            .with_layout(Layout {
                padding: 12.0,
                gap: 6.0,
                ..Layout::default()
            });
            let expansion = self.attached.view_with_color(
                "reference.attached",
                child,
                ui_core::Size::new(width, 96.0),
                color,
            );
            view.children
                .push(View::group("reference.attached.group", [anchor, expansion]));
        }
        for child in &mut view.children {
            self.update_view(child, width);
        }
    }

    pub fn input(&mut self, input: &Input) -> bool {
        let bounds = self.slider_bounds;
        match *input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                let point = Point::new(f64::from(x), f64::from(y));
                if !self.slider_clip.contains(point) {
                    return false;
                }
                self.slider
                    .pointer_down(point.x, point.y, bounds)
                    .started
                    .is_some()
            }
            Input::Pointer { x, .. } if self.slider.is_dragging() => {
                self.slider.pointer_move(f64::from(x), bounds);
                true
            }
            Input::PointerButton {
                x,
                phase: Phase::Up,
                ..
            } if self.slider.is_dragging() => {
                self.slider.pointer_move(f64::from(x), bounds);
                self.slider.pointer_up();
                true
            }
            Input::PointerCancel | Input::LoseFocus => self.slider.pointer_up().ended.is_some(),
            Input::Key {
                key,
                shortcut: false,
                ..
            } if self.slider.focused => {
                let key = match key {
                    KeyInput::Left => SliderKey::Left,
                    KeyInput::Right => SliderKey::Right,
                    KeyInput::Up => SliderKey::Up,
                    KeyInput::Down => SliderKey::Down,
                    KeyInput::Home => SliderKey::Home,
                    KeyInput::End => SliderKey::End,
                    _ => return false,
                };
                self.slider.key(key);
                true
            }
            _ => false,
        }
    }

    pub(super) fn position_slider(&mut self, node: &NodeSnapshot, desktop: bool) {
        self.slider_bounds = rect(node.bounds);
        self.slider_clip = self.slider_bounds.intersect(rect(node.clip));
        self.slider.focused = node.focused;
        self.slider.track_height = if desktop { 32.0 } else { 40.0 };
    }

    pub fn paint(
        &mut self,
        scene: &mut Scene,
        node: &NodeSnapshot,
        theme: &Theme,
        font: &mut CpuRenderer,
        touch: bool,
    ) -> bool {
        let bounds = rect(node.bounds);
        let t = theme.config.reduce_motion;
        let desktop = !touch && theme.config.density != Density::Reference;
        let mut text_measure = |text: &str, style: TextStyle| {
            let metrics = font.measure_styled_text(text, style);
            Size::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        macro_rules! color {
            ($name:ident) => {
                theme.from_scheme(|c| c.$name)
            };
        }
        match node.key.as_str() {
            "reference.capsule" => {
                self.position_slider(node, desktop);
                let display = format!("{:.0}%", self.slider.value * 100.0);
                self.slider.semantic_value_override = Some(display.clone());
                self.slider.paint(
                    scene,
                    bounds,
                    &SliderColors {
                        active: color!(primary),
                        inactive: color!(surface_container_highest),
                        outline: color!(outline),
                        thumb: color!(on_primary),
                        thumb_text: color!(primary),
                        tick: color!(on_primary).with_alpha(0.62),
                        overlay: color!(primary),
                    },
                    Some(&display),
                    theme.config.text_scale,
                    &mut text_measure,
                );
            }
            "reference.waves" => self.waves.paint(
                scene,
                bounds,
                color!(primary),
                color!(secondary_container).with_alpha(0.72),
                t,
                false,
            ),
            "reference.capacity" => {
                self.capacity.set_desktop_typography(desktop);
                self.capacity.paint(
                    scene,
                    bounds,
                    &CapacityColors {
                        primary: color!(primary),
                        secondary: color!(secondary),
                        tertiary: color!(tertiary),
                        text: color!(on_surface),
                        title: color!(secondary),
                        container: None,
                        arc_override: None,
                    },
                    t,
                    theme.config.text_scale,
                    &mut text_measure,
                );
            }
            "reference.signal" => {
                self.signal.set_desktop_typography(desktop);
                let mut signal_measure = |text: &str, style: TextStyle, width: Option<f32>| {
                    let metrics = match width {
                        Some(width) => font.measure_styled_paragraph(text, style, width),
                        None => font.measure_styled_text(text, style),
                    };
                    Size::new(f64::from(metrics.width), f64::from(metrics.height))
                };
                self.signal.paint_with_paragraph(
                    scene,
                    bounds,
                    &SignalColors {
                        surface_high: color!(surface_container_high),
                        surface_low: color!(surface_container_low),
                        outline_variant: color!(outline_variant),
                        on_surface: color!(on_surface),
                        on_surface_variant: color!(on_surface_variant),
                        primary: color!(primary),
                        primary_container: color!(primary_container),
                        on_primary_container: color!(on_primary_container),
                    },
                    theme.config.text_scale,
                    &mut signal_measure,
                );
            }
            _ => return false,
        }
        true
    }
}
