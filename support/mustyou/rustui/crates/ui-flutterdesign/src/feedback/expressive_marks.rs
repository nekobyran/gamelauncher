//! Compact marks from material_3_expressive 1.2.5 (MIT, Paa Developments).
//! Source paths and upstream notices are listed in EXPRESSIVE_UPSTREAM_REGISTER.
use super::{
    AppBadge, AppDivider, AppSurfaceOrientation,
    surface::{at, sized},
};
use ui_core::{ColorRole, Role, Size, TextFormat, View, Widget};
use ui_render::{CpuRenderer, TextDirection, TextStyle};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppExpressiveDividerInset {
    #[default]
    Full,
    Inset,
    Middle,
}

pub struct AppExpressiveDivider {
    pub axis: AppSurfaceOrientation,
    pub inset: AppExpressiveDividerInset,
    pub thickness: f32,
    pub indent: Option<f32>,
    pub end_indent: Option<f32>,
    pub outer_margin: bool,
    pub color: ColorRole,
    pub rtl: bool,
}
impl AppDivider {
    pub fn expressive() -> AppExpressiveDivider {
        AppExpressiveDivider::default()
    }
}
impl Default for AppExpressiveDivider {
    fn default() -> Self {
        Self {
            axis: AppSurfaceOrientation::Horizontal,
            inset: AppExpressiveDividerInset::Full,
            thickness: 1.,
            indent: None,
            end_indent: None,
            outer_margin: false,
            color: ColorRole::OutlineVariant,
            rtl: false,
        }
    }
}
impl AppExpressiveDivider {
    pub fn view(&self, key: &str, length: f32) -> View {
        use AppExpressiveDividerInset::*;
        let gap = if self.outer_margin { 8. } else { 0. };
        let start = self
            .indent
            .unwrap_or(if self.inset == Full { 0. } else { 16. });
        let end = self
            .end_indent
            .unwrap_or(if self.inset == Middle { 16. } else { 0. })
            + gap;
        let line = (length - start - end).max(0.);
        let depth = self.thickness + gap;
        let rule = View::new(
            format!("{key}.line"),
            Widget::Surface {
                color: self.color,
                radius: 0.,
            },
        )
        .with_semantics_excluded()
        .with_input_excluded();
        let (rule, width, height) = if self.axis == AppSurfaceOrientation::Horizontal {
            (
                at(
                    rule,
                    if self.rtl { end } else { start },
                    0.,
                    line,
                    self.thickness,
                ),
                length,
                depth,
            )
        } else {
            (
                at(
                    rule,
                    if self.rtl { gap } else { 0. },
                    start,
                    self.thickness,
                    line,
                ),
                depth,
                length,
            )
        };
        sized(View::group(key.to_owned(), [rule]), width, height).with_semantics_excluded()
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppExpressiveBadgeAlignment {
    TopLeft,
    TopCenter,
    #[default]
    TopRight,
}
pub struct AppExpressiveBadge {
    pub child: (View, Size),
    pub count: Option<i64>,
    pub label: Option<String>,
    pub show_dot: bool,
    pub max_count: i64,
    pub alignment: AppExpressiveBadgeAlignment,
    pub offset: Option<(f32, f32)>,
    pub background: ColorRole,
    pub foreground: ColorRole,
    pub semantic_label: Option<String>,
    pub rtl: bool,
    pub text_scale: f32,
}
impl AppBadge {
    pub fn expressive(child: View, size: Size) -> AppExpressiveBadge {
        AppExpressiveBadge {
            child: (child, size),
            count: None,
            label: None,
            show_dot: false,
            max_count: 999,
            alignment: AppExpressiveBadgeAlignment::TopRight,
            offset: None,
            background: ColorRole::Error,
            foreground: ColorRole::OnError,
            semantic_label: None,
            rtl: false,
            text_scale: 1.,
        }
    }
}
impl AppExpressiveBadge {
    pub fn text(&self) -> Option<String> {
        if self.show_dot {
            return Some(String::new());
        }
        if let Some(label) = &self.label
            && !label.is_empty()
        {
            return Some(label.clone());
        }
        self.count.map(|v| {
            if v > self.max_count {
                format!("{}+", self.max_count)
            } else {
                v.to_string()
            }
        })
    }
    fn spoken(&self) -> String {
        if let Some(text) = &self.semantic_label {
            return text.clone();
        }
        if self.show_dot {
            return "New notification".into();
        }
        if let Some(text) = &self.label
            && !text.is_empty()
        {
            return text.clone();
        }
        match self.count {
            Some(1) => "One new notification".into(),
            Some(n) => format!("{n} new notifications"),
            None => String::new(),
        }
    }
    pub fn view(&self, key: &str, font: &mut CpuRenderer) -> View {
        let (child, b) = &self.child;
        let mut children = vec![at(child.clone(), 0., 0., b.width, b.height)];
        if let Some(label) = self.text() {
            let (w, h, ink) = if self.show_dot {
                (6., 6., None)
            } else {
                let style = TextStyle {
                    size: 11. * self.text_scale,
                    weight: 500.,
                    letter_spacing: 0.5,
                    line_height: Some(16. / 11.),
                };
                let dir = if self.rtl {
                    TextDirection::RightToLeft
                } else {
                    TextDirection::LeftToRight
                };
                let d = font.measure_styled_text_in_direction(&label, style, None, dir);
                let (w, h) = ((d.width + 8.).max(16.), d.height.max(16.));
                let text = View::new(
                    format!("{key}.caption"),
                    Widget::Text {
                        text: label,
                        size: 11.,
                        color: self.foreground,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    weight: style.weight,
                    letter_spacing: style.letter_spacing,
                    line_height: style.line_height,
                    rtl: Some(self.rtl),
                    platform_even_leading: true,
                    ..Default::default()
                })
                .with_semantics_excluded()
                .with_input_excluded();
                (
                    w,
                    h,
                    Some(at(
                        text,
                        (w - d.width) / 2.,
                        (h - d.height) / 2.,
                        d.width,
                        d.height,
                    )),
                )
            };
            let (dx, dy) = self
                .offset
                .unwrap_or(if self.show_dot { (6., 6.) } else { (12., 14.) });
            let x = if self.alignment == AppExpressiveBadgeAlignment::TopCenter {
                (b.width - w) / 2.
            } else if (self.alignment == AppExpressiveBadgeAlignment::TopRight) != self.rtl {
                b.width - dx
            } else {
                dx - w
            };
            let marker = View::new(
                format!("{key}.marker"),
                Widget::Surface {
                    color: self.background,
                    radius: if self.show_dot { 3. } else { 8. },
                },
            )
            .with_children(ink)
            .with_semantic_role(Role::Text)
            .with_semantic_value(self.spoken())
            .with_input_excluded();
            children.push(at(marker, x, dy - h, w, h));
        }
        sized(View::group(key.to_owned(), children), b.width, b.height)
    }
}
