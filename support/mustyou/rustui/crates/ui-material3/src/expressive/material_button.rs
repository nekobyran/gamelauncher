//! Official sizing and state rules from Flutter packages/material_ui 1.14.0.
//! Copyright The Flutter Authors, BSD-3-Clause. See main/docs/third-party/material-ui-LICENSE.txt.
//! The older FlutterDesign constructor keeps its original compact button scale.
use super::{AppButtonSize, AppExpressiveButton};
use crate::motion::{MotionCurve, MotionValue};
use std::time::Duration;
use ui_core::{
    AbsolutePosition, Bounds, ColorRole, Layout, MaterialIcon, PhysicalShadow, TextFormat,
    TextOverflow, View, Widget, model::HitTargetStyle,
};
use ui_render::{CpuRenderer, TextDirection, TextStyle};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppMaterialButtonVariant {
    #[default]
    Filled,
    Tonal,
    Outlined,
    Elevated,
    Text,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppMaterialButtonShape {
    #[default]
    Round,
    Square,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppIconButtonVariant {
    #[default]
    Standard,
    Filled,
    Tonal,
    Outlined,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppIconButtonWidth {
    Narrow,
    #[default]
    Standard,
    Wide,
}

#[derive(Debug, Clone)]
pub struct AppMaterialButton {
    pub label: String,
    pub icon: Option<MaterialIcon>,
    pub size: AppButtonSize,
    pub variant: AppMaterialButtonVariant,
    pub shape: AppMaterialButtonShape,
    /// None is a momentary action. Some(false) is an unselected toggle.
    pub selected: Option<bool>,
    pub disabled: bool,
    pub rtl: bool,
    pub autofocus: bool,
    pub text_scale: f32,
    press: MotionValue,
}
#[derive(Debug, Clone)]
pub struct AppExpressiveIconButton {
    pub label: String,
    pub icon: MaterialIcon,
    pub selected_icon: Option<MaterialIcon>,
    pub size: AppButtonSize,
    pub variant: AppIconButtonVariant,
    pub shape: AppMaterialButtonShape,
    pub width: AppIconButtonWidth,
    pub selected: Option<bool>,
    pub disabled: bool,
    pub autofocus: bool,
    press: MotionValue,
}
#[derive(Clone, Copy)]
struct Tokens {
    height: f32,
    glyph: f32,
    pad: f32,
    gap: f32,
    square: f32,
    pressed: f32,
    stroke: f32,
    style: TextStyle,
}
impl Tokens {
    fn for_size(size: AppButtonSize, icon_only: bool) -> Self {
        let i = size as usize;
        let scale = [14., 14., 16., 24., 32.][i];
        let height = [32., 40., 56., 96., 136.][i];
        Self {
            height,
            glyph: if icon_only {
                [20., 24., 24., 32., 40.][i]
            } else {
                [20., 20., 24., 32., 40.][i]
            },
            pad: [12., 16., 24., 48., 64.][i],
            gap: [4., 8., 8., 12., 16.][i],
            square: [12., 12., 16., 28., 28.][i],
            pressed: [8., 8., 12., 16., 16.][i],
            stroke: [1., 1., 1., 2., 3.][i],
            style: TextStyle {
                size: scale,
                weight: if i < 3 { 500. } else { 400. },
                line_height: Some([20., 20., 24., 32., 40.][i] / scale),
                letter_spacing: [0.1, 0.1, 0.15, 0., 0.][i],
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Face {
    fill: ColorRole,
    foreground: ColorRole,
    opacity: f32,
    stroke: bool,
    elevation: f32,
}
impl Face {
    fn from_variant(
        variant: AppMaterialButtonVariant,
        selected: Option<bool>,
        disabled: bool,
        plain_icon: bool,
    ) -> Self {
        use AppMaterialButtonVariant::*;
        use ColorRole::*;
        let active = selected == Some(true);
        let stroke = variant == Outlined && !active;
        let (fill, foreground) = match variant {
            Filled if selected == Some(false) => (SurfaceContainer, OnSurfaceVariant),
            Filled => (Primary, OnPrimary),
            Tonal if active => (Secondary, OnSecondary),
            Tonal => (SecondaryContainer, OnSecondaryContainer),
            Elevated if active => (Primary, OnPrimary),
            Elevated => (SurfaceContainerLow, Primary),
            Outlined if active => (InverseSurface, InverseOnSurface),
            Outlined => (Surface, OnSurfaceVariant),
            Text if plain_icon && !active => (Surface, OnSurfaceVariant),
            Text => (Surface, Primary),
        };
        let opacity = if stroke || plain_icon {
            0.
        } else if disabled {
            0.1
        } else if variant == Text {
            0.
        } else {
            1.
        };
        Self {
            fill: if disabled { OnSurface } else { fill },
            foreground: if disabled { OnSurface } else { foreground },
            opacity,
            stroke,
            elevation: if !disabled && variant == Elevated {
                1.
            } else {
                0.
            },
        }
    }
}
fn position(mut v: View, x: f32, y: f32, w: f32, h: f32) -> View {
    v.layout.absolute = Some(AbsolutePosition { left: x, top: y });
    v.layout.width = Some(w);
    v.layout.height = Some(h);
    v
}
struct Shell<'a> {
    key: &'a str,
    label: &'a str,
    width: f32,
    height: f32,
    shape: AppMaterialButtonShape,
    selected: Option<bool>,
    disabled: bool,
    autofocus: bool,
    face: Face,
    tokens: Tokens,
    pressed: f32,
}
impl Shell<'_> {
    fn mount(&self, items: Vec<View>) -> View {
        let Self {
            key,
            label,
            width,
            height,
            shape,
            selected,
            disabled,
            autofocus,
            face,
            tokens,
            pressed,
        } = *self;
        let (w, h) = (width.max(48.), height.max(48.));
        let (left, top) = ((w - width) * 0.5, (h - height) * 0.5);
        let square = (shape == AppMaterialButtonShape::Square) ^ (selected == Some(true));
        let rest = if square {
            tokens.square
        } else {
            width.min(height) / 2.
        };
        let radius = rest + (tokens.pressed - rest) * pressed;
        let mut surface = View::new(
            format!("{key}.face"),
            Widget::Surface {
                color: face.fill,
                radius,
            },
        )
        .with_surface_alpha(face.opacity)
        .with_input_excluded()
        .with_semantics_excluded();
        if face.stroke {
            surface = surface.with_surface_border(ColorRole::OutlineVariant, tokens.stroke, 1.);
        }
        if face.elevation > 0. {
            surface = surface.with_physical_shadow(PhysicalShadow {
                elevation: face.elevation,
                color: ColorRole::Shadow,
                alpha: 1.,
                transparent_occluder: false,
            });
        }
        let mut ink = HitTargetStyle::new(face.foreground, radius, 0.08, 0.1, 0.1)
            .with_keyboard_focus_only()
            .with_composited_focus()
            .with_bounds(Bounds {
                x: left,
                y: top,
                width,
                height,
            });
        ink.autofocus = autofocus;
        let mut hit = View::new(
            key.to_owned(),
            Widget::HitTarget {
                label: label.into(),
            },
        )
        .with_hit_target_style(ink)
        .disabled(disabled);
        if let Some(value) = selected {
            hit = hit.with_semantic_selected(value);
        }
        let content = View::group(format!("{key}.content"), items)
            .with_semantics_excluded()
            .with_input_excluded();
        View::group(
            format!("{key}.touch"),
            [
                position(surface, left, top, width, height),
                position(hit, 0., 0., w, h),
                position(content, left, top, width, height),
            ],
        )
        .with_layout(Layout {
            width: Some(w),
            height: Some(h),
            ..Default::default()
        })
    }
}
fn glyph(key: &str, icon: MaterialIcon, side: f32, ink: ColorRole, disabled: bool) -> View {
    View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: side,
            color: ink,
        },
    )
    .with_input_excluded()
    .with_semantics_excluded()
    .disabled(disabled)
}

macro_rules! state_layer {
    () => {
        pub fn set_pressed(&mut self, pressed: bool, reduced: bool) {
            let target = if pressed && !self.disabled { 1. } else { 0. };
            self.press.retarget(
                target,
                Duration::from_millis(200),
                MotionCurve::FastOutSlowIn,
                reduced,
            );
        }
        pub fn advance(&mut self, elapsed: Duration) -> bool {
            self.press.advance(elapsed)
        }
        pub fn is_animating(&self) -> bool {
            self.press.is_animating()
        }
    };
}
impl AppExpressiveButton {
    /// Select the official scale without changing the compact constructor.
    pub fn material(
        label: impl Into<String>,
        variant: AppMaterialButtonVariant,
    ) -> AppMaterialButton {
        AppMaterialButton {
            label: label.into(),
            variant,
            icon: None,
            size: AppButtonSize::Small,
            shape: AppMaterialButtonShape::Round,
            selected: None,
            disabled: false,
            autofocus: false,
            rtl: false,
            text_scale: 1.,
            press: MotionValue::new(0.),
        }
    }
}
impl AppMaterialButton {
    state_layer!();
    pub fn view(&self, key: &str, font: &mut CpuRenderer) -> View {
        let t = Tokens::for_size(self.size, false);
        let label = &self.label;
        let selected = if self.variant == AppMaterialButtonVariant::Text {
            None
        } else {
            self.selected
        };
        let face = Face::from_variant(self.variant, selected, self.disabled, false);
        let dir = if self.rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let style = TextStyle {
            size: t.style.size * self.text_scale,
            ..t.style
        };
        let text = font.measure_styled_text_in_direction(label, style, None, dir);
        let tw = text.width;
        let th = (style.size * style.line_height.unwrap()).round();
        let leading = if self.icon.is_some() {
            t.glyph + t.gap
        } else {
            0.
        };
        let width = (tw + leading + 2. * t.pad).max(64.);
        let height = t.height.max(th);
        let x = (width - tw - leading) * 0.5;
        let mut items = Vec::new();
        if let Some(icon) = self.icon {
            let v = glyph(key, icon, t.glyph, face.foreground, self.disabled);
            items.push(position(
                v,
                if self.rtl { width - x - t.glyph } else { x },
                (height - t.glyph) / 2.,
                t.glyph,
                t.glyph,
            ));
        }
        let text = View::new(
            format!("{key}.label"),
            Widget::Text {
                text: label.clone(),
                size: t.style.size,
                color: face.foreground,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: t.style.weight,
            letter_spacing: t.style.letter_spacing,
            line_height: t.style.line_height,
            rtl: Some(self.rtl),
            overflow: TextOverflow::Ellipsis,
            platform_even_leading: true,
            ..Default::default()
        })
        .with_input_excluded()
        .with_semantics_excluded()
        .disabled(self.disabled);
        items.push(position(
            text,
            if self.rtl { x } else { x + leading },
            (height - th) * 0.5,
            tw,
            th,
        ));
        Shell {
            key,
            label,
            width,
            height,
            shape: self.shape,
            selected,
            disabled: self.disabled,
            autofocus: self.autofocus,
            face,
            tokens: t,
            pressed: self.press.value(),
        }
        .mount(items)
    }
}
impl AppExpressiveIconButton {
    state_layer!();
    pub fn new(label: impl Into<String>, icon: MaterialIcon) -> Self {
        Self {
            label: label.into(),
            icon,
            selected_icon: None,
            size: AppButtonSize::Small,
            variant: AppIconButtonVariant::Standard,
            shape: AppMaterialButtonShape::Round,
            width: AppIconButtonWidth::Standard,
            selected: None,
            disabled: false,
            autofocus: false,
            press: MotionValue::new(0.),
        }
    }
    pub fn view(&self, key: &str) -> View {
        let t = Tokens::for_size(self.size, true);
        let height = t.height;
        let width = match self.width {
            AppIconButtonWidth::Standard => height,
            AppIconButtonWidth::Narrow => [28., 32., 48., 64., 104.][self.size as usize],
            AppIconButtonWidth::Wide => [40., 52., 72., 128., 184.][self.size as usize],
        };
        let variant = match self.variant {
            AppIconButtonVariant::Standard => AppMaterialButtonVariant::Text,
            AppIconButtonVariant::Filled => AppMaterialButtonVariant::Filled,
            AppIconButtonVariant::Tonal => AppMaterialButtonVariant::Tonal,
            AppIconButtonVariant::Outlined => AppMaterialButtonVariant::Outlined,
        };
        let face = Face::from_variant(
            variant,
            self.selected,
            self.disabled,
            self.variant == AppIconButtonVariant::Standard,
        );
        let icon = if self.selected == Some(true) {
            self.selected_icon.unwrap_or(self.icon)
        } else {
            self.icon
        };
        let item = glyph(key, icon, t.glyph, face.foreground, self.disabled);
        Shell {
            key,
            label: &self.label,
            width,
            height,
            shape: self.shape,
            selected: self.selected,
            disabled: self.disabled,
            autofocus: self.autofocus,
            face,
            tokens: t,
            pressed: self.press.value(),
        }
        .mount(vec![position(
            item,
            (width - t.glyph) / 2.,
            (height - t.glyph) / 2.,
            t.glyph,
            t.glyph,
        )])
    }
}

impl super::AppFloatingActionButton {
    /// Native material_ui 1.14.0 FAB. The label is not dimmed when the
    /// action is unavailable. Pointer hover raises the surface to level 8.
    pub fn material_view(
        &self,
        key: &str,
        font: &mut CpuRenderer,
        text_scale: f32,
        rtl: bool,
        hovered: bool,
    ) -> View {
        use super::{AppFabSize, AppFabVariant};
        use ColorRole::*;
        let (fill, foreground) = match self.variant {
            AppFabVariant::Primary => (PrimaryContainer, OnPrimaryContainer),
            AppFabVariant::Secondary => (SecondaryContainer, OnSecondaryContainer),
            AppFabVariant::Tertiary => (TertiaryContainer, OnTertiaryContainer),
            AppFabVariant::Surface => (SurfaceContainerHigh, Primary),
        };
        let height = self.size.height();
        let side = if self.size == AppFabSize::Large {
            36.
        } else {
            24.
        };
        let mut items = Vec::new();
        let mut width = height;
        let mut inset = (height - side) / 2.;
        if self.size == AppFabSize::Extended {
            let style = TextStyle {
                size: 16. * text_scale,
                weight: 500.,
                line_height: Some(1.5),
                letter_spacing: 0.15,
            };
            let dir = if rtl {
                TextDirection::RightToLeft
            } else {
                TextDirection::LeftToRight
            };
            let tw = font
                .measure_styled_text_in_direction(&self.label, style, None, dir)
                .width;
            let th = (24. * text_scale).round();
            width = 16. + side + 8. + tw + 16.;
            inset = if rtl { width - side - 16. } else { 16. };
            let text = View::new(
                format!("{key}.label"),
                Widget::Text {
                    text: self.label.clone(),
                    size: 16.,
                    heading: false,
                    color: foreground,
                },
            )
            .with_text_format(TextFormat {
                weight: style.weight,
                letter_spacing: style.letter_spacing,
                line_height: style.line_height,
                rtl: Some(rtl),
                platform_even_leading: true,
                overflow: TextOverflow::Ellipsis,
                ..Default::default()
            })
            .with_semantics_excluded()
            .with_input_excluded();
            items.push(position(
                text,
                if rtl { 16. } else { 16. + side + 8. },
                (height - th) / 2.,
                tw,
                th,
            ));
        }
        items.push(position(
            glyph(key, self.icon, side, foreground, false),
            inset,
            (height - side) / 2.,
            side,
            side,
        ));
        let mut tokens = Tokens::for_size(AppButtonSize::Medium, true);
        tokens.square = self.size.radius() as f32;
        let face = Face {
            fill,
            foreground,
            opacity: 1.,
            stroke: false,
            elevation: if hovered && !self.disabled { 8. } else { 6. },
        };
        Shell {
            key,
            label: &self.label,
            width,
            height,
            shape: AppMaterialButtonShape::Square,
            selected: None,
            disabled: self.disabled,
            autofocus: false,
            face,
            tokens,
            pressed: 0.,
        }
        .mount(items)
    }
}
