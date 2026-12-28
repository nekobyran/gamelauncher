//! Material Plus UI 1.14.0 animate components. MIT © 2026 CDGet.
//! See main/docs/MATERIAL_PLUS_ANIMATE_SOURCES.md for the pinned source files.
//! Hosts deliver elapsed time, focus, hover and viewport intersections.
//! Layout owns the final slots, including when their current opacity is zero.
use super::{AppMotionCurve, AppMotionEffects, AppMotionValues, effect_text};
use std::time::Duration;
use ui_core::{AbsolutePosition, Bounds, ColorRole, Layout, Role, Size, TextFormat, View, Widget};
use ui_render::{Color, CpuRenderer, TextDirection, TextStyle};
mod content;
mod glow;
mod timing;
mod track;
pub use timing::{AppAnimateMode, AppAnimateTiming, AppAnimateTrigger};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAnimateSide {
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAnimateAlignment {
    Start,
    Center,
    End,
}
#[derive(Clone, Copy, Debug)]
pub struct AppAnimateFrame {
    pub values: AppMotionValues,
    pub pivot: (f32, f32),
    pub clip: Option<Bounds>,
}
impl Default for AppAnimateFrame {
    fn default() -> Self {
        Self {
            values: AppMotionValues::default(),
            pivot: (0.5, 0.5),
            clip: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppAnimateEffect {
    Appear {
        side: AppAnimateSide,
        distance: f64,
        fade: bool,
    },
    Blink {
        minimum: f64,
    },
    Fade {
        from: f64,
    },
    Float {
        distance: f64,
        sway: f64,
        tilt: f64,
    },
    Grow {
        from: f64,
        origin: (f32, f32),
        fade: bool,
    },
    Reveal {
        side: AppAnimateSide,
        fade: bool,
    },
    Rotate {
        from: f64,
        to: f64,
        origin: (f32, f32),
        fade: bool,
    },
    Shake {
        distance: f64,
    },
    Slide {
        side: AppAnimateSide,
        distance: Option<f64>,
        fade: bool,
    },
    Zoom {
        from: f64,
        fade: bool,
    },
    Counter {
        from: f64,
        to: f64,
        format: Option<fn(f64) -> String>,
    },
    Scramble {
        text: String,
        alphabet: String,
        spread: f64,
        tick: Duration,
    },
    Split {
        text: String,
        characters: bool,
        side: AppAnimateSide,
        distance: f64,
        fade: bool,
        alignment: AppAnimateAlignment,
    },
    Typing {
        text: String,
        speed: f64,
        hold: Duration,
        erase: bool,
        erase_speed: Option<f64>,
        caret: Option<String>,
    },
    Headline {
        interval: Duration,
        looping: bool,
        rise: Option<f32>,
    },
    Marquee {
        vertical: bool,
        speed: f64,
        gap: f32,
        copies: usize,
        pause_on_hover: bool,
    },
    Lighting {
        color: ColorRole,
        corner: f32,
        spread: f32,
        arc: f64,
        blur: f32,
    },
}

pub struct AppAnimate {
    pub effect: AppAnimateEffect,
    pub timing: AppAnimateTiming,
    pub rtl: bool,
    pub style: TextStyle,
    pub text_scale: f32,
    pub text_color: ColorRole,
    /// A host can unbound the text line or specify a marquee viewport.
    pub viewport: Option<Size>,
    pub horizontal: bool,
    pub gap: f32,
    pub pixel_ratio: f32,
    items: Vec<(View, Size)>,
    elapsed: Duration,
    delayed_starts: std::collections::BTreeMap<u128, u128>,
    caret_elapsed: Duration,
    visible: f64,
    hovered: bool,
    focused: bool,
    playing: bool,
    started: bool,
    reduced: bool,
    index: usize,
    controlled: bool,
    leaving: Option<usize>,
    swap: Duration,
}
use AppAnimateEffect::*;

impl AppAnimate {
    pub fn new(effect: AppAnimateEffect) -> Self {
        let timing = AppAnimateTiming::for_effect(&effect);
        Self {
            started: timing.trigger == AppAnimateTrigger::Mount,
            effect,
            timing,
            rtl: false,
            style: TextStyle {
                size: 16.,
                weight: 400.,
                letter_spacing: 0.5,
                line_height: Some(1.5),
            },
            text_color: ColorRole::OnSurface,
            text_scale: 1.,
            viewport: None,
            horizontal: false,
            gap: 0.,
            pixel_ratio: 1.,
            items: Vec::new(),
            elapsed: Duration::ZERO,
            delayed_starts: Default::default(),
            caret_elapsed: Duration::ZERO,
            visible: 1.,
            hovered: false,
            focused: false,
            playing: false,
            reduced: false,
            index: 0,
            controlled: false,
            leaving: None,
            swap: Duration::ZERO,
        }
    }
    pub fn with_child(mut self, child: View, size: Size) -> Self {
        self.items.push((child, size));
        self
    }
    pub fn with_children(mut self, children: impl IntoIterator<Item = (View, Size)>) -> Self {
        self.items = children.into_iter().collect();
        self
    }
    pub fn replace_children(&mut self, children: impl IntoIterator<Item = (View, Size)>) {
        self.items = children.into_iter().collect();
        self.index = self.index.min(self.items.len().saturating_sub(1));
        self.leaving = None;
    }
    pub fn appear() -> Self {
        Self::new(Appear {
            side: AppAnimateSide::Bottom,
            distance: 12.,
            fade: true,
        })
    }
    pub fn blink() -> Self {
        Self::new(Blink { minimum: 0. })
    }
    pub fn fade() -> Self {
        Self::new(Fade { from: 0. })
    }
    pub fn float() -> Self {
        Self::new(Float {
            distance: 10.,
            sway: 6.,
            tilt: 0.,
        })
    }
    pub fn grow() -> Self {
        Self::new(Grow {
            from: 0.8,
            origin: (0.5, 0.5),
            fade: true,
        })
    }
    pub fn reveal() -> Self {
        Self::new(Reveal {
            side: AppAnimateSide::Left,
            fade: false,
        })
    }
    pub fn rotate() -> Self {
        Self::new(Rotate {
            from: -180.,
            to: 0.,
            origin: (0.5, 0.5),
            fade: true,
        })
    }
    pub fn shake() -> Self {
        Self::new(Shake { distance: 8. })
    }
    pub fn slide() -> Self {
        Self::new(Slide {
            side: AppAnimateSide::Bottom,
            distance: None,
            fade: true,
        })
    }
    pub fn zoom() -> Self {
        Self::new(Zoom {
            from: 0.4,
            fade: true,
        })
    }
    pub fn counter(value: f64) -> Self {
        Self::new(Counter {
            from: 0.,
            to: value,
            format: None,
        })
    }
    pub fn scramble(text: impl Into<String>) -> Self {
        Self::new(Scramble {
            text: text.into(),
            alphabet: "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#%&@$?!".to_owned(),
            spread: 0.4,
            tick: Duration::from_millis(50),
        })
    }
    pub fn split(text: impl Into<String>) -> Self {
        Self::new(Split {
            text: text.into(),
            characters: false,
            side: AppAnimateSide::Bottom,
            distance: 8.,
            fade: true,
            alignment: AppAnimateAlignment::Start,
        })
    }
    pub fn typing(text: impl Into<String>) -> Self {
        Self::new(Typing {
            text: text.into(),
            speed: 24.,
            hold: Duration::from_millis(1400),
            erase: false,
            erase_speed: None,
            caret: Some("|".into()),
        })
    }
    pub fn headline() -> Self {
        Self::new(Headline {
            interval: Duration::from_millis(2600),
            looping: true,
            rise: None,
        })
    }
    pub fn marquee() -> Self {
        Self::new(Marquee {
            vertical: false,
            speed: 60.,
            gap: 32.,
            copies: 2,
            pause_on_hover: true,
        })
    }
    pub fn lighting() -> Self {
        Self::new(Lighting {
            color: ColorRole::Primary,
            corner: 12.,
            spread: 3.,
            arc: 50.,
            blur: 4.,
        })
    }

    pub fn frame(&self, index: usize, count: usize, size: Size) -> AppAnimateFrame {
        let t = self.progress(index, count);
        let mut frame = AppAnimateFrame::default();
        let v = &mut frame.values;
        let ease = self.timing.easing;
        let keys = |values: &[f64]| {
            let x = t * (values.len() - 1) as f64;
            let j = (x.floor() as usize).min(values.len() - 2);
            let t = ease.transform(x - j as f64);
            values[j] * (1. - t) + values[j + 1] * t
        };
        let motion = |side, d| slide(side, d, size, 1. - t);
        let fading = match self.effect {
            Appear {
                side,
                distance,
                fade,
            }
            | Split {
                side,
                distance,
                fade,
                ..
            } => {
                v.offset = motion(side, Some(distance));
                fade
            }
            Blink { minimum } => {
                v.opacity = keys(&[1., minimum, 1.]);
                false
            }
            Fade { from } => {
                v.opacity = from * (1. - t) + t;
                false
            }
            Float {
                distance,
                sway,
                tilt,
            } => {
                v.offset = (
                    keys(&[0., sway, 0., -sway, 0.]),
                    keys(&[0., -distance, -1.5 * distance, -distance, 0.]),
                );
                v.rotation = keys(&[0., tilt, 0., -tilt, 0.]).to_radians();
                false
            }
            Grow { from, origin, fade } => {
                frame.pivot = origin;
                v.scale = from * (1. - t) + t;
                fade
            }
            Reveal { side, fade } => {
                use AppAnimateSide::*;
                let (w, h) = (size.width, size.height);
                let t = t.clamp(0., 1.) as f32;
                frame.clip = Some(match side {
                    Left | Right => Bounds {
                        x: if side == Right { w * (1. - t) } else { 0. },
                        y: 0.,
                        width: w * t,
                        height: h,
                    },
                    Top | Bottom => Bounds {
                        x: 0.,
                        y: if side == Bottom { h * (1. - t) } else { 0. },
                        width: w,
                        height: h * t,
                    },
                });
                fade
            }
            Rotate {
                from,
                to,
                origin,
                fade,
            } => {
                frame.pivot = origin;
                v.rotation = (from * (1. - t) + to * t).to_radians();
                fade
            }
            Shake { distance } => {
                v.offset.0 = keys(&[
                    0.,
                    -distance,
                    distance,
                    -0.55 * distance,
                    0.55 * distance,
                    0.,
                ]);
                false
            }
            Slide {
                side,
                distance,
                fade,
            } => {
                v.offset = motion(side, distance);
                fade
            }
            Zoom { from, fade } => {
                v.scale = from * (1. - t) + t;
                fade
            }
            _ => false,
        };
        if fading {
            v.opacity = t;
        }
        v.opacity = v.paint_opacity();
        frame
    }
    /// Build a frame from the current clock. Views keep their action keys and
    /// layout sizes as transforms change, including the initial hidden state.
    pub fn view(
        &self,
        key: &str,
        font: &mut CpuRenderer,
        resolve: impl Fn(ColorRole) -> Color,
    ) -> View {
        match &self.effect {
            Counter { .. } | Scramble { .. } | Typing { .. } | Split { .. } => {
                self.text_view(key, font)
            }
            Headline { .. } => self.headline_view(key),
            Marquee { .. } => self.marquee_view(key),
            Lighting { color, .. } => self.glow_view(key, resolve(*color)),
            _ => self.items_view(key),
        }
    }
    fn items_view(&self, key: &str) -> View {
        let count = self.items.len();
        let spread = matches!(self.effect, Appear { .. }) || !self.timing.stagger.is_zero();
        let (mut w, mut h) = (0_f32, 0_f32);
        for (_, s) in &self.items {
            if self.horizontal {
                w += s.width;
                h = h.max(s.height);
            } else {
                h += s.height;
                w = w.max(s.width);
            }
        }
        let space = self.gap * count.saturating_sub(1) as f32;
        if self.horizontal {
            w += space;
        } else {
            h += space;
        }
        let mut cursor = 0.;
        let mut children = Vec::with_capacity(count);
        for (i, (item, size)) in self.items.iter().enumerate() {
            let item = if spread {
                self.frame(i, count, *size)
                    .apply(&format!("{key}.part.{i}"), item.clone(), *size)
            } else {
                item.clone()
            };
            let (x, y) = if self.horizontal {
                let x = if self.rtl {
                    w - cursor - size.width
                } else {
                    cursor
                };
                (x, (h - size.height) / 2.)
            } else {
                (if self.rtl { w - size.width } else { 0. }, cursor)
            };
            children.push(at(item, x, y, *size));
            cursor += self.gap
                + if self.horizontal {
                    size.width
                } else {
                    size.height
                };
        }
        let size = Size::new(w, h);
        let group = layer(
            if spread {
                key.into()
            } else {
                format!("{key}.items")
            },
            children,
            size,
        );
        if spread {
            group
        } else {
            self.frame(0, 1, size).apply(key, group, size)
        }
    }
}
fn slide(side: AppAnimateSide, distance: Option<f64>, size: Size, t: f64) -> (f64, f64) {
    let x = distance.unwrap_or(f64::from(size.width)) * t;
    let y = distance.unwrap_or(f64::from(size.height)) * t;
    match side {
        AppAnimateSide::Left => (-x, 0.),
        AppAnimateSide::Right => (x, 0.),
        AppAnimateSide::Top => (0., -y),
        AppAnimateSide::Bottom => (0., y),
    }
}
fn layer(id: String, items: impl IntoIterator<Item = View>, size: Size) -> View {
    View::group(id, items).with_layout(Layout {
        width: Some(size.width),
        height: Some(size.height),
        ..Default::default()
    })
}
fn at(mut child: View, x: f32, y: f32, size: Size) -> View {
    child.layout.absolute = Some(AbsolutePosition { left: x, top: y });
    child.layout.width = Some(size.width);
    child.layout.height = Some(size.height);
    child
}
impl AppAnimateFrame {
    pub fn apply(self, key: &str, child: View, size: Size) -> View {
        let item = if let Some(clip) = self.clip {
            let mask = Size::new(clip.width, clip.height);
            let inner = at(child, -clip.x, -clip.y, size);
            at(
                layer(format!("{key}.reveal"), [inner], mask).with_hard_clip_rect(),
                clip.x,
                clip.y,
                mask,
            )
        } else {
            at(child, 0., 0., size)
        };
        let mut frame = layer(key.into(), [item], size);
        let v = AppMotionEffects::frame(self.values);
        let (px, py) = (self.pivot.0 * size.width, self.pivot.1 * size.height);
        if v.offset != (0., 0.) {
            frame = frame.with_visual_offset(v.offset.0 as f32, v.offset.1 as f32);
        }
        if v.scale != 1. {
            frame = frame.with_scale(v.scale as f32, v.scale as f32, px, py);
        }
        if v.rotation != 0. {
            frame = frame.with_rotation(v.rotation, px, py);
        }
        if v.opacity < 1. {
            // MPAnimateOpacity rounds alpha to an 8 bit saveLayer opacity.
            frame = frame.with_opacity(((v.opacity * 255.).round() / 255.) as f32);
        }
        frame
    }
}
