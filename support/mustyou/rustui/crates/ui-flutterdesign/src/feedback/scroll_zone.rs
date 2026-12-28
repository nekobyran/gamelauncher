//! MPScrollZone, Material Plus UI 1.14.0, MIT © 2026 CDGet.
use super::{
    AppIconButton, AppSurfaceColor, AppSurfaceOrientation, AppSurfaceVariant, FeedbackSize,
    surface::{at, sized},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{
    ColorRole, Command, KeyInput, MaterialIcon, Role, Size, View, Widget,
    model::{HitTargetStyle, VectorIcon},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppScrollZoneButtons {
    #[default]
    Auto,
    Always,
    None,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppScrollZoneButtonPlacement {
    #[default]
    Inline,
    Overlay,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppScrollZoneMode {
    #[default]
    Item,
    Page,
    Hold,
}

#[derive(Default, Clone)]
struct Track {
    stops: Vec<f32>,
    viewport: f32,
    max: f32,
    inset: f32,
    controls: bool,
}
pub struct AppScrollZone {
    pub children: Vec<(View, Size)>,
    pub orientation: AppSurfaceOrientation,
    pub lines: usize,
    pub gap: f32,
    pub buttons: AppScrollZoneButtons,
    pub button_placement: AppScrollZoneButtonPlacement,
    pub mode: AppScrollZoneMode,
    pub step: usize,
    pub speed: f32,
    pub snap: bool,
    pub drag: bool,
    pub wheel: bool,
    pub scrollbar: bool,
    pub size: FeedbackSize,
    pub variant: AppSurfaceVariant,
    pub color: AppSurfaceColor,
    pub label: String,
    pub next_label: String,
    pub previous_label: String,
    pub rtl: bool,
    position: f32,
    origin: f32,
    target: f32,
    track: Track,
    tween: AppMotionController,
    hold: Option<(bool, Duration)>,
    thumb: Duration,
    suppress_tap: bool,
}
impl AppScrollZone {
    pub fn new(children: impl IntoIterator<Item = (View, Size)>) -> Self {
        Self {
            children: children.into_iter().collect(),
            orientation: AppSurfaceOrientation::Horizontal,
            lines: 1,
            gap: 8.,
            buttons: AppScrollZoneButtons::Auto,
            button_placement: AppScrollZoneButtonPlacement::Inline,
            mode: AppScrollZoneMode::Item,
            step: 1,
            speed: 900.,
            snap: false,
            drag: true,
            wheel: false,
            scrollbar: false,
            size: FeedbackSize::Md,
            variant: AppSurfaceVariant::Filled,
            color: AppSurfaceColor::Primary,
            label: "Scrollable content".into(),
            next_label: "Next".into(),
            previous_label: "Previous".into(),
            rtl: false,
            position: 0.,
            origin: 0.,
            target: 0.,
            track: Track::default(),
            tween: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(300),
                    AppMotionCurve::Cubic(0.2, 0., 0., 1.),
                ),
                1.,
                false,
            ),
            hold: None,
            thumb: Duration::ZERO,
            suppress_tap: false,
        }
    }
    fn horizontal(&self) -> bool {
        self.orientation == AppSurfaceOrientation::Horizontal
    }
    fn spacing(&self) -> f32 {
        [4., 6., 8., 12., 16.][self.size as usize]
    }
    pub fn position(&self) -> f32 {
        self.position
    }
    pub fn maximum(&self) -> f32 {
        self.track.max
    }
    pub fn viewport(&self) -> f32 {
        self.track.viewport
    }
    pub fn available(&self, forward: bool) -> bool {
        if forward {
            self.position < self.maximum() - 1.
        } else {
            self.position > 1.
        }
    }
    /// Update the viewport after a resize or a change to the list. The first
    /// overflow decision does not subtract the space of hidden buttons.
    pub fn layout(&mut self, size: Size) {
        let across = self.horizontal();
        let extent = if across { size.width } else { size.height };
        let mut stops = Vec::new();
        let mut content = 0.;
        for group in self.children.chunks(self.lines) {
            if !stops.is_empty() {
                content += self.gap;
            }
            stops.push(content);
            content += group
                .iter()
                .map(|(_, s)| if across { s.width } else { s.height })
                .fold(0_f32, f32::max);
        }
        let controls = match self.buttons {
            AppScrollZoneButtons::Auto => content > extent + 1.,
            AppScrollZoneButtons::Always => true,
            AppScrollZoneButtons::None => false,
        };
        let inset = if controls && self.button_placement == AppScrollZoneButtonPlacement::Inline {
            self.spacing() + self.size.control_height()
        } else {
            0.
        };
        let viewport = (extent - 2. * inset).max(0.);
        self.track = Track {
            stops,
            viewport,
            max: (content - viewport).max(0.),
            inset,
            controls,
        };
        self.position = self.position.min(self.track.max);
        self.target = self.target.min(self.track.max);
    }
    fn update(&mut self, value: f32) {
        self.position = value.clamp(0., self.maximum());
        if self.scrollbar {
            self.thumb = Duration::from_millis(900);
        }
    }
    pub fn jump_to(&mut self, value: f32) {
        self.tween.jump_to(1.);
        self.update(value);
        self.target = self.position;
    }
    fn scroll_to(&mut self, value: f32, reduced: bool) -> bool {
        let end = value.clamp(0., self.maximum());
        if end == self.position {
            return false;
        }
        if reduced {
            self.jump_to(end);
        } else {
            self.origin = self.position;
            self.target = end;
            self.tween.set_reduce_motion(false);
            self.tween.jump_to(0.);
            self.tween.animate_to(1.);
        }
        true
    }
    pub fn page(&mut self, forward: bool, reduced: bool) -> bool {
        let delta = if forward {
            self.track.viewport
        } else {
            -self.track.viewport
        };
        self.scroll_to(self.position + delta, reduced)
    }
    pub fn step(&mut self, forward: bool, reduced: bool) -> bool {
        if !self.available(forward) {
            return false;
        }
        if self.mode == AppScrollZoneMode::Page {
            return self.page(forward, reduced);
        }
        let index = self.step - 1;
        let target = if forward {
            self.track
                .stops
                .iter()
                .filter(|x| **x > self.position + 1.)
                .nth(index)
        } else {
            self.track
                .stops
                .iter()
                .rev()
                .filter(|x| **x < self.position - 1.)
                .nth(index)
        }
        .copied();
        match target {
            Some(x) => self.scroll_to(x, reduced),
            None => self.page(forward, reduced),
        }
    }
    pub fn command(&mut self, key: &str, command: &Command, reduced: bool) -> bool {
        let Command::Click { key: id } = command else {
            return false;
        };
        let forward = if id == &format!("{key}.next") {
            true
        } else if id == &format!("{key}.previous") {
            false
        } else {
            return false;
        };
        if std::mem::take(&mut self.suppress_tap) {
            return true;
        }
        self.step(forward, reduced)
    }
    pub fn press(&mut self, forward: bool) {
        self.suppress_tap = false;
        if self.mode == AppScrollZoneMode::Hold && self.available(forward) {
            self.tween.jump_to(1.);
            self.hold = Some((forward, Duration::ZERO));
        }
    }
    pub fn release(&mut self, cancel: bool, reduced: bool) {
        if let Some((_, age)) = self.hold.take() {
            self.suppress_tap = !cancel && age >= Duration::from_millis(140);
            if self.suppress_tap || cancel {
                self.end_scroll(reduced);
            }
        }
    }
    pub fn delta(&mut self, dx: f32, dy: f32, wheel: bool) -> bool {
        if !wheel && !self.drag {
            return false;
        }
        let amount = if self.horizontal() {
            let amount = if wheel && self.wheel && dx == 0. {
                dy
            } else {
                dx
            };
            if self.rtl { -amount } else { amount }
        } else {
            dy
        };
        let start = self.position;
        self.jump_to(start + if wheel { amount } else { -amount });
        self.position != start
    }
    pub fn end_scroll(&mut self, reduced: bool) -> bool {
        if !self.snap {
            return false;
        }
        let distance = |v: f32| (v - self.position).abs();
        let nearest = self
            .track
            .stops
            .iter()
            .copied()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
        if let Some(stop) = nearest
            && distance(stop) > 1.
        {
            return self.scroll_to(stop, reduced);
        }
        false
    }
    pub fn key(&mut self, input: KeyInput, reduced: bool) -> bool {
        let end = match input {
            KeyInput::Home => 0.,
            KeyInput::End => self.maximum(),
            KeyInput::Left | KeyInput::Right if self.horizontal() => {
                self.position
                    + if (input == KeyInput::Right) != self.rtl {
                        40.
                    } else {
                        -40.
                    }
            }
            KeyInput::Up | KeyInput::Down if !self.horizontal() => {
                self.position + if input == KeyInput::Down { 40. } else { -40. }
            }
            _ => return false,
        };
        self.scroll_to(end, reduced)
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        let mut active = !self.thumb.is_zero();
        self.thumb = self.thumb.saturating_sub(delta);
        if let Some((forward, age)) = self.hold {
            self.hold = Some((forward, age + delta));
            let amount = self.speed * delta.as_secs_f32();
            self.update(self.position + if forward { amount } else { -amount });
            active = true;
        } else if self.tween.is_animating() {
            self.tween.set_reduce_motion(reduced);
            self.tween.advance_reference_tween(delta);
            self.update(
                self.origin + (self.target - self.origin) * self.tween.progress().clamped() as f32,
            );
            if !self.tween.is_animating() {
                self.end_scroll(reduced);
            }
            active = true;
        }
        active
    }
    fn button(&self, id: &str, forward: bool) -> View {
        let mut button = AppIconButton::new(
            if forward {
                &self.next_label
            } else {
                &self.previous_label
            },
            MaterialIcon::ChevronRightRounded,
        );
        button.size = self.size;
        button.variant = self.variant;
        button.color = self.color;
        button.disabled = !self.available(forward);
        let vertical = !self.horizontal();
        let mut view = button.mount(
            id,
            Some(VectorIcon::CarouselChevron {
                right: vertical || forward != self.rtl,
                disabled: false,
            }),
        );
        if vertical {
            let icon = self.size.control_icon();
            let glyph = view.children.pop().unwrap();
            let angle = if forward {
                std::f64::consts::FRAC_PI_2
            } else {
                -std::f64::consts::FRAC_PI_2
            };
            view.children
                .push(glyph.with_rotation(angle, icon / 2., icon / 2.));
        }
        view
    }
    pub fn view(&mut self, key: &str, size: Size) -> View {
        self.layout(size);
        let (w, h) = (size.width, size.height);
        let across = self.horizontal();
        let (axis, cross) = if across { (w, h) } else { (h, w) };
        let delta = self.track.inset;
        let viewport = self.track.viewport;
        let extent = self.size.control_height();
        let place = |child: View, at_axis: f32, at_cross: f32, len: f32, depth: f32| {
            let x = if across { at_axis } else { at_cross };
            let y = if across { at_cross } else { at_axis };
            let (cw, ch) = if across { (len, depth) } else { (depth, len) };
            at(child, if self.rtl { w - x - cw } else { x }, y, cw, ch)
        };
        let group_width = if across {
            0.
        } else {
            ((cross - self.gap * (self.lines - 1) as f32) / self.lines as f32).max(0.)
        };
        let strip_height = if across {
            self.children
                .chunks(self.lines)
                .map(|group| {
                    group.iter().map(|(_, s)| s.height).sum::<f32>()
                        + self.gap * (group.len() - 1) as f32
                })
                .fold(0_f32, f32::max)
                .min(cross)
        } else {
            cross
        };
        let overlay =
            self.track.controls && self.button_placement == AppScrollZoneButtonPlacement::Overlay;
        let center = if self.track.controls && !overlay {
            (cross - strip_height) * 0.5
        } else {
            0.
        };
        let mut tiles = Vec::new();
        for (i, group) in self.children.chunks(self.lines).enumerate() {
            let primary = self.track.stops[i] - self.position;
            let mut secondary = 0.;
            for (child, s) in group {
                let x = if across { primary } else { secondary };
                let y = if across { secondary } else { primary };
                let tw = if across { s.width } else { group_width };
                let sx = if self.rtl {
                    (if across { viewport } else { w }) - x - tw
                } else {
                    x
                };
                tiles.push(at(child.clone(), sx + 4., y + 4., tw, s.height));
                secondary += (if across { s.height } else { group_width }) + self.gap;
            }
        }
        let body = View::group(format!("{key}.items"), tiles).with_hard_clip_rect();
        let mut layers = vec![place(
            body,
            delta - 4.,
            center - 4.,
            viewport + 8.,
            strip_height + 8.,
        )];
        if self.maximum() > 0. {
            let focus = View::new(
                format!("{key}.viewport"),
                Widget::HitTarget {
                    label: self.label.clone(),
                },
            )
            .with_semantic_role(Role::ScrollView)
            .with_hit_target_style(
                HitTargetStyle::new(ColorRole::Secondary, 0., 0., 0., 0.)
                    .with_keyboard_focus_only(),
            );
            layers.insert(0, place(focus, delta, center, viewport, strip_height));
        }
        if self.scrollbar && !self.thumb.is_zero() && self.maximum() > 0. {
            let len = (viewport * viewport / (self.maximum() + viewport))
                .max(18.)
                .min(viewport);
            let x = delta + (viewport - len) * self.position / self.maximum();
            let bar = View::new(
                format!("{key}.thumb"),
                Widget::Surface {
                    color: ColorRole::OnSurface,
                    radius: 2.,
                },
            )
            .with_surface_alpha(0.38 * (self.thumb.as_secs_f32() / 0.3).min(1.))
            .with_semantics_excluded()
            .with_input_excluded();
            layers.push(place(bar, x, center + strip_height - 4., len, 4.));
        }
        if self.track.controls {
            for forward in [false, true] {
                if overlay && self.buttons == AppScrollZoneButtons::Auto && !self.available(forward)
                {
                    continue;
                }
                let id = format!("{key}.{}", if forward { "next" } else { "previous" });
                let inset = if overlay { self.spacing() } else { 0. };
                let x = if forward {
                    axis - inset - extent
                } else {
                    inset
                };
                // Positioned.directional stretches the overlay lane to
                // both sides of the stack, even when its strip is shorter.
                let y = (cross - extent) / 2.;
                layers.push(place(self.button(&id, forward), x, y, extent, extent));
            }
        }
        sized(View::group(key.to_owned(), layers), w, h)
            .with_semantic_role(Role::Region)
            .with_semantic_value(self.label.clone())
    }
}
