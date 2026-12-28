//! Material Plus 1.14.0 carousel. See main/docs/third-party/material-plus-ui-LICENSE.txt.
pub use super::{AppQuoteColor as AppCarouselColor, AppQuoteVariant as AppCarouselVariant};
use super::{FeedbackSize, footer};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{
    AbsolutePosition, ColorRole, Command, CornerRadii, KeyInput, Layout, Role, View, Widget,
    model::{HitTargetStyle, VectorIcon},
};
use ui_render::Color;

fn tween(ms: u64, initial: f64) -> AppMotionController {
    let spec = AppMotionSpec::new(
        Duration::from_millis(ms),
        AppMotionCurve::Cubic(0.2, 0., 0., 1.),
    );
    let mut motion = AppMotionController::new(spec, 0., false);
    motion.jump_position(initial);
    motion
}

pub struct AppCarousel {
    slides: Vec<View>,
    controlled: Option<usize>,
    local: usize,
    track: AppMotionController,
    markers: Vec<AppMotionController>,
    dragging: bool,

    paused: bool,
    reduced: bool,
    timer: Duration,
    pub size: FeedbackSize,
    pub variant: AppCarouselVariant,
    pub color: AppCarouselColor,
    pub looping: bool,
    pub auto_play: bool,
    pub interval: Duration,
    pub arrows: bool,
    pub indicators: bool,
    pub rtl: bool,
    pub label: String,
    pub previous_label: String,
    pub next_label: String,
    pub slide_label: fn(usize, usize) -> String,
}

impl AppCarousel {
    /// Each slide supplies its measured height. A shorter slide expands to
    /// the tallest child without changing the track height during a drag.
    pub fn new(slides: impl IntoIterator<Item = View>) -> Self {
        let mut view = Self {
            slides: Vec::new(),
            controlled: None,
            local: 0,
            track: tween(400, 0.),
            markers: Vec::new(),
            dragging: false,
            paused: false,
            reduced: false,
            timer: Duration::ZERO,
            size: FeedbackSize::Md,
            variant: AppCarouselVariant::Outlined,
            color: AppCarouselColor::Primary,
            looping: true,
            auto_play: false,
            interval: Duration::from_secs(5),
            arrows: true,
            indicators: true,
            rtl: false,
            label: "Carousel".into(),
            previous_label: "Previous slide".into(),
            next_label: "Next slide".into(),
            slide_label: |i, n| format!("Slide {i} of {n}"),
        };
        view.replace_slides(slides);
        view
    }
    pub fn replace_slides(&mut self, slides: impl IntoIterator<Item = View>) {
        self.slides = slides.into_iter().collect();
        self.timer = Duration::ZERO;
        self.dragging = false;
        self.snap();
    }
    pub fn with_initial_value(mut self, value: usize) -> Self {
        self.local = value;
        self.snap();
        self
    }
    pub fn with_value(mut self, value: usize) -> Self {
        self.controlled = Some(value);
        self.snap();
        self
    }
    pub fn index(&self) -> usize {
        self.controlled
            .unwrap_or(self.local)
            .min(self.slides.len().saturating_sub(1))
    }
    pub fn position(&self) -> f64 {
        self.track.progress().value
    }
    fn snap(&mut self) {
        let current = self.index();
        self.track.jump_position(current as f64);
        self.markers = (0..self.slides.len())
            .map(|i| {
                let mut dot = tween(200, if i == current { 1. } else { 0. });
                dot.set_reduce_motion(self.reduced);
                dot
            })
            .collect();
    }
    fn travel(&mut self) {
        let page = self.index();
        self.track.animate_position(page as f64);
        for (i, mark) in self.markers.iter_mut().enumerate() {
            mark.animate_to(if i == page { 1. } else { 0. });
        }
    }
    /// A controlled request is not committed until its owner publishes a value.
    pub fn set_value(&mut self, value: Option<usize>) {
        if self.controlled == value {
            return;
        }
        self.controlled = value;
        if !self.dragging {
            self.travel();
        }
    }
    pub fn request(&mut self, to: isize) -> Option<usize> {
        let n = self.slides.len() as isize;
        if n == 0 {
            return None;
        }
        let target = if self.looping {
            to.rem_euclid(n)
        } else {
            to.clamp(0, n - 1)
        } as usize;
        let old = self.index();
        if self.controlled.is_none() {
            self.local = target;
        }
        self.travel();
        (target != old).then_some(target)
    }
    pub fn key(&mut self, key: KeyInput) -> Option<usize> {
        let page = self.index() as isize;
        let to = match key {
            KeyInput::Left | KeyInput::Right => {
                if (key == KeyInput::Right) != self.rtl {
                    page + 1
                } else {
                    page - 1
                }
            }
            KeyInput::Home => 0,
            KeyInput::End => self.slides.len() as isize - 1,
            _ => return None,
        };
        self.request(to)
    }
    pub fn command(&mut self, base: &str, command: &Command) -> Option<usize> {
        let Command::Click { key } = command else {
            return None;
        };
        let id = key.strip_prefix(base)?.strip_prefix('.')?;
        let page = self.index() as isize;
        let to = match id {
            "next" => page + 1,
            "previous" => page - 1,
            _ => id.strip_prefix("dot.")?.parse().ok()?,
        };
        self.request(to)
    }
    fn inset(&self) -> f32 {
        if self.variant == AppCarouselVariant::Outlined {
            1.
        } else {
            0.
        }
    }
    fn slide_delta(&self, dx: f64, width: f32) -> f64 {
        let width = f64::from(width - 2. * self.inset());
        (if self.rtl { dx } else { -dx }) / width.max(1.)
    }
    pub fn drag_start(&mut self) {
        if self.slides.len() > 1 {
            self.dragging = true;
            self.track.jump_position(self.position());
        }
    }
    pub fn drag_by(&mut self, dx: f64, width: f32) {
        if self.dragging {
            let next = self.position() + self.slide_delta(dx, width);
            self.track
                .jump_position(next.clamp(-0.25, self.slides.len() as f64 - 0.75));
        }
    }
    pub fn drag_end(&mut self, velocity: f64, width: f32) -> Option<usize> {
        if !self.dragging {
            return None;
        }
        self.dragging = false;
        let rate = self.slide_delta(velocity, width);
        let position = self.position();
        let target = if rate > 0.6 {
            position.floor() + 1.
        } else if rate < -0.6 {
            position.ceil() - 1.
        } else {
            position.round()
        };
        // Edge swipes always settle on the nearest valid page. Only navigation
        // commands, keyboard actions and autoplay wrap across the ends.
        self.request(target.clamp(0., self.slides.len() as f64 - 1.) as isize)
    }
    pub fn set_activity(
        &mut self,
        hovered: bool,
        focus_within: bool,
        visible: bool,
        reduce_motion: bool,
    ) {
        let paused = hovered || focus_within || !visible || reduce_motion;
        if self.paused != paused {
            self.timer = Duration::ZERO;
        }
        self.paused = paused;
        self.reduced = reduce_motion;
        self.track.set_reduce_motion(reduce_motion);
        for dot in &mut self.markers {
            dot.set_reduce_motion(reduce_motion);
        }
    }
    pub fn is_animating(&self) -> bool {
        self.track.is_animating() || self.markers.iter().any(AppMotionController::is_animating)
    }
    fn step(&mut self, delta: Duration) {
        self.track.advance_reference_tween(delta);
        for dot in &mut self.markers {
            dot.advance_reference_tween(delta);
        }
    }
    pub fn advance(&mut self, elapsed: Duration) -> Option<usize> {
        if !self.auto_play || self.slides.len() < 2 || self.paused {
            self.timer = Duration::ZERO;
            self.step(elapsed);
            return None;
        }
        if self.interval.is_zero() {
            self.step(elapsed);
            return self.request(self.index() as isize + 1);
        }
        let mut rest = elapsed;
        let mut changed = None;
        while rest + self.timer >= self.interval {
            let before = self.interval.saturating_sub(self.timer);
            self.step(before);
            rest -= before;
            self.timer = Duration::ZERO;
            changed = self.request(self.index() as isize + 1);
        }
        self.timer += rest;
        self.step(rest);
        changed
    }
}

fn place(mut view: View, x: f32, y: f32, w: f32, h: f32) -> View {
    view.layout.width = Some(w);
    view.layout.height = Some(h);
    view.layout.absolute = Some(AbsolutePosition { left: x, top: y });
    view
}

impl AppCarousel {
    pub fn height(&self) -> f32 {
        let track = self
            .slides
            .iter()
            .filter_map(|s| s.layout.height)
            .fold(0., f32::max);
        track
            + 2. * self.inset()
            + if self.indicators && self.slides.len() > 1 {
                8. + self.dot_metrics().0
            } else {
                0.
            }
    }
    fn dot_metrics(&self) -> (f32, f32, f32) {
        [
            (4., 12., 4.),
            (4., 14., 4.),
            (6., 16., 6.),
            (6., 20., 8.),
            (8., 24., 8.),
        ][self.size as usize]
    }
    fn arrow(&self, key: &str, forward: bool, width: f32, height: f32) -> View {
        let size = self.size as usize;
        let inset = [4., 6., 8., 12., 16.][size];
        let extent = [32., 40., 56., 64., 72.][size];
        let mark = [16., 18., 20., 22., 24.][size];
        let right = forward != self.rtl;
        let x = if right { width - inset - extent } else { inset };
        let y = (height - extent) / 2.;
        let blocked = !self.looping
            && if forward {
                self.index() + 1 == self.slides.len()
            } else {
                self.index() == 0
            };
        let id = format!("{key}.{}", if forward { "next" } else { "previous" });
        let label = if forward {
            &self.next_label
        } else {
            &self.previous_label
        };
        let [bg, fg, ..] = self.color.roles();
        let color = if blocked { ColorRole::OnSurface } else { fg };
        let circle = View::new(
            format!("{id}.surface"),
            Widget::Surface {
                color: if blocked { ColorRole::OnSurface } else { bg },
                radius: extent / 2.,
            },
        )
        .with_surface_alpha(if blocked { 0.12 } else { 0.85 })
        .with_input_excluded()
        .with_semantics_excluded();
        let hit = View::new(
            id.clone(),
            Widget::HitTarget {
                label: label.clone(),
            },
        )
        .with_hit_target_style(HitTargetStyle::new(fg, extent / 2., 0.08, 0.1, 0.1))
        .disabled(blocked);
        let glyph = View::new(
            format!("{id}.chevron"),
            Widget::VectorIcon {
                icon: VectorIcon::CarouselChevron {
                    right,
                    disabled: blocked,
                },
                size: mark,
                color,
                alpha: 255,
            },
        )
        .with_input_excluded()
        .with_semantics_excluded();
        let pad = (extent - mark) / 2.;
        let group = View::group(
            format!("{id}.group"),
            [
                place(circle, 0., 0., extent, extent),
                place(hit, 0., 0., extent, extent),
                place(glyph, pad, pad, mark, mark),
            ],
        );
        place(group, x, y, extent, extent)
    }

    pub fn view(&self, key: &str, width: f32, resolve: impl Fn(ColorRole) -> Color) -> View {
        let count = self.slides.len();
        let selected = self.index();
        let describe = |i: usize| (self.slide_label)(i + 1, count);
        let height = self.height();
        let show_dots = self.indicators && count > 1;
        let (size, grown, gap) = self.dot_metrics();
        let frame_height = height - if show_dots { size + 8. } else { 0. };
        let inset = self.inset();
        let inner = (width - 2. * inset).max(0.);
        let h = frame_height - 2. * inset;
        let mut parts = Vec::new();
        let background = match self.variant {
            AppCarouselVariant::Text | AppCarouselVariant::Outlined => None,
            AppCarouselVariant::Tonal => Some(ColorRole::SurfaceContainer),
            AppCarouselVariant::Filled => Some(ColorRole::SurfaceContainerHighest),
            AppCarouselVariant::Elevated => Some(ColorRole::SurfaceContainerLow),
        };
        if self.variant != AppCarouselVariant::Text {
            let mut frame = View::new(
                format!("{key}.border"),
                Widget::Surface {
                    color: background.unwrap_or(ColorRole::Surface),
                    radius: 12.,
                },
            )
            .with_input_excluded()
            .with_semantics_excluded();
            if background.is_none() {
                frame = frame.with_surface_alpha(0.).with_surface_border(
                    ColorRole::OutlineVariant,
                    1.,
                    1.,
                );
            }
            if self.variant == AppCarouselVariant::Elevated {
                frame = frame.with_box_shadows(footer::shadows(1));
            }
            parts.push(place(frame, 0., 0., width, frame_height));
        }
        let radius = 12. - inset;
        let radii = CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_left: radius,
            bottom_right: radius,
        };
        let mut slides = Vec::new();
        for (i, slide) in self.slides.iter().enumerate() {
            let offset =
                (i as f64 - self.position()) * f64::from(inner) * if self.rtl { -1. } else { 1. };
            let child = place(slide.clone(), 0., 0., inner, h);
            let mut slot = View::group(format!("{key}.slide.{}", slide.key), [child])
                .with_semantic_value(describe(i));
            if offset.abs() >= f64::from(inner) {
                slot = slot.with_input_excluded().with_semantics_excluded();
            }
            slides.push(place(slot, offset as f32, 0., inner, h));
        }
        let track = View::new(
            format!("{key}.track"),
            Widget::HitTarget {
                label: self.label.clone(),
            },
        )
        .with_hit_target_style(
            HitTargetStyle::new(ColorRole::Secondary, radius, 0., 0., 0.)
                .with_keyboard_focus_only(),
        )
        .with_children(slides)
        .with_clip_radii(radii)
        .with_hard_clip_rect();
        parts.push(place(track, inset, inset, inner, h));
        if self.arrows && count > 1 {
            for forward in [false, true] {
                parts.push(self.arrow(key, forward, width, frame_height));
            }
        }
        if show_dots {
            let active = self.color.roles()[0];
            let quiet = resolve(ColorRole::OutlineVariant).to_rgba8();
            let accent = resolve(active).to_rgba8();
            let measure = |v: f64| f64::from(size) + f64::from(grown - size) * v;
            let span = self
                .markers
                .iter()
                .map(|m| measure(m.progress().value))
                .sum::<f64>()
                + f64::from(gap) * (count - 1) as f64;
            let mut x = (f64::from(width) - span) / 2.;
            for (i, mark) in self.markers.iter().enumerate() {
                let id = format!("{key}.dot.{i}");
                let value = mark.progress().value;
                let dot_width = measure(value);
                let left = if self.rtl {
                    f64::from(width) - x - dot_width
                } else {
                    x
                };
                let color = std::array::from_fn(|j| {
                    ((f64::from(quiet[j]) * (1. - value) + f64::from(accent[j]) * value) / 255.)
                        as f32
                });
                let tint = View::new(
                    format!("{id}.color"),
                    Widget::Surface {
                        color: active,
                        radius: size / 2.,
                    },
                )
                .with_surface_srgba(color)
                .with_input_excluded()
                .with_semantics_excluded();
                let hit = View::new(id, Widget::HitTarget { label: describe(i) })
                    .with_hit_target_style(HitTargetStyle::new(
                        ColorRole::Secondary,
                        size / 2.,
                        0.,
                        0.,
                        0.,
                    ))
                    .with_semantic_selected(i == selected);
                for v in [tint, hit] {
                    parts.push(place(
                        v,
                        left as f32,
                        frame_height + 8.,
                        dot_width as f32,
                        size,
                    ));
                }
                x += dot_width + f64::from(gap);
            }
        }
        if count != 0 {
            parts.push(place(
                View::group(format!("{key}.status"), [])
                    .with_semantic_role(Role::ContentInfo)
                    .with_semantic_value(describe(selected)),
                0.,
                height,
                1.,
                0.,
            ));
        }
        View::group(key.to_owned(), parts)
            .with_semantic_role(Role::Region)
            .with_semantic_value(self.label.clone())
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Default::default()
            })
    }
}
