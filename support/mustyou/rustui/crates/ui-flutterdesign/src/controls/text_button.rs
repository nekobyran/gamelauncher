//! Labeled text-button composition matching Flutter's `TextButton.icon`.
//!
//! The reference for the migrated settings return action is
//! `settings_page.dart` in the active FlutterDesign source. Material's
//! `TextButton.icon` is a single button semantics node containing a leading
//! icon and its label, with an 8dp gap and start-aligned content.

use ui_core::{
    ColorRole, Direction, Layout, MaterialIcon, TextFormat, View, Widget, model::HitTargetStyle,
};

/// A text button with a leading icon, matching `TextButton.icon` composition.
#[derive(Clone, Debug)]
pub struct AppTextButtonIcon {
    pub label: String,
    pub icon: MaterialIcon,
    pub icon_size: f32,
    pub font_size: f32,
    /// Line-height multiplier, matching Flutter's `TextStyle.height`.
    pub line_height: f32,
    pub weight: f32,
    pub color: ColorRole,
    pub icon_gap: f32,
    pub horizontal_padding: f32,
    pub min_height: f32,
    pub rtl: bool,
}

impl AppTextButtonIcon {
    pub fn view(&self, key: impl Into<String>) -> View {
        let key = key.into();
        let space = |suffix: &str, width: f32| {
            View::new(format!("{key}.{suffix}"), Widget::Group).with_layout(Layout {
                width: Some(width),
                ..Layout::default()
            })
        };
        let icon = View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon: self.icon,
                size: self.icon_size,
                color: self.color,
            },
        )
        .with_layout(Layout {
            rtl: self.rtl,
            ..Layout::default()
        });
        let label = View::new(
            format!("{key}.label"),
            Widget::Text {
                text: self.label.clone(),
                size: self.font_size,
                color: self.color,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: self.weight,
            rtl: Some(self.rtl),
            line_height: Some(self.line_height),
            platform_even_leading: true,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        });
        View::new(
            key.clone(),
            Widget::HitTarget {
                label: self.label.clone(),
            },
        )
        .with_hit_target_style(HitTargetStyle::new(
            self.color,
            self.min_height * 0.5,
            0.08,
            0.10,
            0.10,
        ))
        .with_layout(Layout {
            min_height: self.min_height,
            direction: Direction::Row,
            rtl: self.rtl,
            ..Layout::default()
        })
        .with_children(
            [
                space("start", self.horizontal_padding),
                icon,
                space("gap", self.icon_gap),
                label,
                space("end", self.horizontal_padding),
            ]
            .map(View::with_semantics_excluded),
        )
    }
}
