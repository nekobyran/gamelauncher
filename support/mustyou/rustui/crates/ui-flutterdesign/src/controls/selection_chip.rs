//! Controlled selection-chip motion shared by choice and filter chips.
use std::time::Duration;

use crate::motion::{AppMotionCurve, AppMotionEffectController, AppMotionValues};
use ui_core::{AbsolutePosition, ColorRole, Layout, MaterialIcon, Role, TextFormat, View, Widget};
use ui_render::{Color, CpuRenderer, Scene, TextStyle};

#[derive(Clone, Copy, Debug)]
pub struct AppSelectionChipColors {
    pub selected: ui_render::Color,
    pub outline: ui_render::Color,
    pub on_surface: ui_render::Color,
    pub focus: ui_render::Color,
}

/// Desktop Material chips have a canvas below the animated ink. The Material
/// shape and the ink decoration each paint their own outline. Keep both at
/// fractional display scales. Geometry follows Flutter 3.47.8 RawChip
/// (packages/flutter/lib/src/material/chip.dart, BSD-3-Clause).
pub fn paint_chip_material(
    scene: &mut ui_render::Scene,
    bounds: ui_render::Rect,
    canvas: ui_render::Color,
    ink: ui_render::Color,
    outline: ui_render::Color,
    unit: f64,
) {
    paint_chip_layers(scene, bounds, canvas, ink, outline, outline, unit);
}

fn paint_chip_layers(
    scene: &mut Scene,
    bounds: ui_render::Rect,
    canvas: Color,
    ink: Color,
    outline: Color,
    foreground: Color,
    unit: f64,
) {
    use ui_render::{Affine, Path, Point, Rect};
    let local = Rect::from_origin_size(Point::ZERO, bounds.size());
    let radius = 8.0 * unit;
    scene.push_transform(Affine::translate(bounds.origin().to_vec2()));
    scene.fill_path(Path::rounded_rect_outline(local, radius), canvas);
    // MaterialInkController clips ink to the local box, not its foreground border.
    scene.push_clip(local);
    if ink.alpha() > 0.0 {
        scene.fill_rounded_rect(local, radius, ink);
    }
    if outline.alpha() > 0.0 {
        scene.fill_rounded_rect_border(local, radius, unit, outline);
    }
    scene.pop_clip();
    if foreground.alpha() > 0.0 {
        scene.fill_rounded_rect_border(local, radius, unit, foreground);
    }
    scene.pop_transform();
}

/// Trace the short arm first, then the long arm, inside the chip avatar slot.
pub fn paint_chip_checkmark(
    scene: &mut ui_render::Scene,
    center: ui_render::Point,
    slot: f64,
    progress: f64,
    color: ui_render::Color,
) {
    use ui_render::{BezPath, Point};
    let t = progress.clamp(0.0, 1.0);
    if t == 0.0 {
        return;
    }
    let side = slot * 0.75;
    let point = |x, y| Point::new(center.x + (x - 0.5) * side, center.y + (y - 0.5) * side);
    let left = point(0.15, 0.45);
    let corner = point(0.40, 0.70);
    let right = point(0.85, 0.25);
    let mut path = BezPath::new();
    path.move_to(left);
    path.line_to(left.lerp(corner, (t * 2.0).min(1.0)));
    if t > 0.5 {
        path.line_to(corner.lerp(right, t * 2.0 - 1.0));
    }
    scene.stroke_path(path, color, slot / 12.0);
}

/// Paint the shared chip surface; the child label and checkmark remain real views.
pub fn paint_app_selection_chip(
    scene: &mut ui_render::Scene,
    node: &ui_core::NodeSnapshot,
    colors: AppSelectionChipColors,
    motion: &AppSelectionChipMotion,
) {
    paint_selection_chip_on_surface(
        scene,
        node,
        colors,
        motion,
        ui_render::Color::rgba(0, 0, 0, 0),
    );
}

/// Use the window's Material canvas underneath the ink. The hit area may have
/// extra vertical padding on touch screens.
pub fn paint_selection_chip_on_surface(
    scene: &mut ui_render::Scene,
    node: &ui_core::NodeSnapshot,
    colors: AppSelectionChipColors,
    motion: &AppSelectionChipMotion,
    canvas: ui_render::Color,
) {
    let b = node.bounds;
    let inset = f64::from((b.height - 32.0).max(0.0)) / 2.0;
    let visual = ui_render::Rect::from_origin_size(
        (f64::from(b.x), f64::from(b.y) + inset),
        (f64::from(b.width), f64::from(b.height) - 2.0 * inset),
    );
    let progress = motion.opacity() as f32;
    let fill = if node.disabled {
        colors.on_surface.with_alpha(0.12 * progress)
    } else {
        colors.selected.with_alpha(progress)
    };
    let outline = if node.disabled {
        colors.on_surface.with_alpha(0.12 * (1.0 - progress))
    } else {
        colors.outline.with_alpha(1.0 - progress)
    };
    let ink = if !node.disabled && (node.hovered || node.pressed || node.keyboard_focused) {
        colors
            .on_surface
            .with_alpha(if node.pressed { 0.12 } else { 0.08 })
            .over(fill)
    } else {
        fill
    };
    let foreground = if node.disabled {
        outline
    } else {
        colors.outline.with_alpha(motion.foreground_alpha() as f32)
    };
    paint_chip_layers(scene, visual, canvas, ink, outline, foreground, 1.0);
}

/// Controlled single-selection chip input node, retaining radio semantics.
/// Use `mount` for the animated label and checkmark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppChoiceChip {
    pub label: String,
    pub selected: bool,
    pub disabled: bool,
}

impl AppChoiceChip {
    pub fn new(label: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            selected,
            disabled: false,
        }
    }
    pub fn view(self, key: impl Into<String>) -> ui_core::View {
        // ChoiceChip emits !selected even on reselection. The parent owns
        // the selection and decides whether to accept the proposed change.
        View::new(
            key,
            Widget::Checkbox {
                label: self.label,
                checked: self.selected,
            },
        )
        .with_semantic_role(Role::Radio)
        .with_semantic_selected(self.selected)
        .disabled(self.disabled)
    }

    pub fn mount(
        self,
        key: impl Into<String>,
        layout: AppChipLayout,
        motion: &AppSelectionChipMotion,
        font: &mut CpuRenderer,
    ) -> View {
        layout.content(self.view(key), motion, font)
    }
}

/// Controlled multi-selection chip input node, retaining checkbox semantics.
/// Use `mount` for the animated label and checkmark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFilterChip {
    pub label: String,
    pub selected: bool,
    pub disabled: bool,
}

impl AppFilterChip {
    pub fn new(label: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            selected,
            disabled: false,
        }
    }
    pub fn view(self, key: impl Into<String>) -> ui_core::View {
        ui_core::View::new(
            key,
            ui_core::Widget::Checkbox {
                label: self.label,
                checked: self.selected,
            },
        )
        .disabled(self.disabled)
    }

    pub fn mount(
        self,
        key: impl Into<String>,
        layout: AppChipLayout,
        motion: &AppSelectionChipMotion,
        font: &mut CpuRenderer,
    ) -> View {
        layout.content(self.view(key), motion, font)
    }
}

/// Shared intrinsic sizing for the controlled choice and filter controls.
#[derive(Clone, Copy, Debug)]
pub struct AppChipLayout {
    pub desktop: bool,
    pub max_width: f32,
    pub text_scale: f32,
}

impl AppChipLayout {
    pub fn height(self) -> f32 {
        if self.desktop { 32.0 } else { 48.0 }
    }

    fn content(self, input: View, motion: &AppSelectionChipMotion, font: &mut CpuRenderer) -> View {
        let key = &input.key;
        let Widget::Checkbox { label, checked } = &input.widget else {
            unreachable!()
        };
        let (size, line, inset) = if self.desktop {
            (13.0, 18.0, 17.0)
        } else {
            (14.0, 20.0, 16.0)
        };
        let height = self.height();
        let measured = font.measure_text(label, size * self.text_scale).width;
        let slot = 20.0 * motion.spatial().max(0.0) as f32;
        let width = (measured + inset * 2.0 + slot).min(self.max_width.max(0.0));
        let place = |left, h, w| Layout {
            absolute: Some(AbsolutePosition {
                left,
                top: (height - h) / 2.0,
            }),
            width: Some(w),
            height: Some(h),
            ..Layout::default()
        };
        let mut check = View::new(
            format!("{key}.check"),
            Widget::Icon {
                icon: MaterialIcon::Check,
                size: 18.0,
                color: ColorRole::DefaultIcon,
            },
        )
        .with_layout(Layout {
            absolute: Some(AbsolutePosition {
                left: 1.0,
                top: 0.0,
            }),
            width: Some(18.0),
            height: Some(18.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
        if motion.opacity() < 1.0 {
            check = check.with_opacity((motion.opacity() * 255.0).round() as f32 / 255.0);
        }
        let clip = View::group(format!("{key}.check-clip"), [check])
            .with_semantics_excluded()
            .with_hard_clip_rect()
            .with_layout(place(inset, 18.0, slot));
        let title = View::new(
            format!("{key}.label"),
            Widget::Text {
                text: label.clone(),
                size,
                heading: false,
                color: if *checked {
                    ColorRole::OnSecondaryContainer
                } else {
                    ColorRole::OnSurfaceVariant
                },
            },
        )
        .with_text_format(TextFormat {
            line_height: Some(line / size),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(place(
            inset + slot,
            line * self.text_scale,
            (width - inset * 2.0 - slot).max(0.0),
        ))
        // A glyph may extend beyond its advance. Only the check slot clips.
        .with_semantics_excluded();
        input
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            })
            .with_children([clip, title])
    }
}

/// Paint a mounted chip's surface and label. The host paints Material icons
/// normally, so the same font and semantics are used throughout the window.
pub fn paint_mounted_chip(
    scene: &mut Scene,
    node: &ui_core::NodeSnapshot,
    motion: &AppSelectionChipMotion,
    color: impl Fn(ColorRole) -> Color,
    text_scale: f32,
) -> bool {
    match &node.widget {
        Widget::Checkbox { .. } => {
            paint_selection_chip_on_surface(
                scene,
                node,
                AppSelectionChipColors {
                    selected: color(ColorRole::SecondaryContainer),
                    outline: color(ColorRole::Outline),
                    on_surface: color(ColorRole::OnSurface),
                    focus: color(ColorRole::Primary),
                },
                motion,
                color(ColorRole::Surface),
            );
        }
        Widget::Text { text, size, .. } if node.key.ends_with(".label") => {
            let label = if node.disabled {
                color(ColorRole::OnSurface).with_alpha(0.38)
            } else {
                color(ColorRole::OnSurfaceVariant).lerp(
                    color(ColorRole::OnSecondaryContainer),
                    motion.opacity() as f32,
                )
            };
            let size = *size * text_scale;
            let style = TextStyle {
                weight: 400.0,
                line_height: Some(node.bounds.height / size),
                ..TextStyle::new(size)
            };
            scene.styled_text_in_direction_with_platform_even_leading(
                (f64::from(node.bounds.x), f64::from(node.bounds.y)).into(),
                text,
                style,
                // RawChip labels are single-line even if the animated slot
                // leaves a fractional width just below the intrinsic advance.
                None,
                ui_render::TextDirection::LeftToRight,
                label,
            );
        }
        _ => return false,
    }
    true
}

/// The layout channel may overshoot. Paint opacity must use `opacity()`.
#[derive(Clone, Debug)]
pub struct AppSelectionChipMotion {
    motion: AppMotionEffectController,
    selected: bool,
    just_retargeted: bool,
    // RawChip places the current Ink border under a separately animated
    // Material shape (Flutter 3.47.8 chip.dart, pressedAnimationDuration).
    border_start: f64,
    border_elapsed: Duration,
}

impl AppSelectionChipMotion {
    pub fn new(selected: bool) -> Self {
        Self {
            motion: AppMotionEffectController::new(Self::target(selected), false),
            selected,
            just_retargeted: false,
            border_start: if selected { 0.0 } else { 1.0 },
            border_elapsed: Self::BORDER_DURATION,
        }
    }

    const BORDER_DURATION: Duration = Duration::from_millis(75);

    fn foreground_alpha(&self) -> f64 {
        let t = self.border_elapsed.as_secs_f64() / Self::BORDER_DURATION.as_secs_f64();
        let eased = AppMotionCurve::Cubic(0.4, 0.0, 0.2, 1.0).transform(t);
        self.border_start + (1.0 - self.opacity() - self.border_start) * eased
    }

    fn target(selected: bool) -> AppMotionValues {
        AppMotionValues {
            opacity: if selected { 1.0 } else { 0.0 },
            offset: (if selected { 1.0 } else { 0.0 }, 0.0),
            ..Default::default()
        }
    }

    /// Retargets from the currently visible value and velocity.
    pub fn set_selected(&mut self, selected: bool, reduced: bool) -> bool {
        self.motion.set_reduce_motion(reduced);
        if self.selected == selected {
            return false;
        }
        self.selected = selected;
        self.motion
            .animate_to(Self::target(selected), None, None, None);
        self.just_retargeted = !reduced;
        if reduced {
            self.border_elapsed = Self::BORDER_DURATION;
        }
        true
    }

    /// The first frame after a target change does not consume idle time.
    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let was_animating = self.is_animating();
        self.motion.set_reduce_motion(reduced);
        if self.just_retargeted && !reduced {
            self.just_retargeted = false;
            return was_animating;
        }
        self.just_retargeted = false;
        self.border_elapsed = (self.border_elapsed + elapsed).min(Self::BORDER_DURATION);
        let previous = self.opacity();
        let foreground = self.foreground_alpha();
        self.motion.advance(elapsed);
        if reduced {
            self.border_elapsed = Self::BORDER_DURATION;
        } else if self.opacity() != previous {
            self.border_start = foreground;
            self.border_elapsed = Duration::ZERO;
        }
        was_animating
    }

    pub fn spatial(&self) -> f64 {
        self.motion.value().offset.0
    }
    pub fn opacity(&self) -> f64 {
        self.motion.value().paint_opacity()
    }
    pub fn is_animating(&self) -> bool {
        self.motion.is_animating() || self.border_elapsed < Self::BORDER_DURATION
    }
}
