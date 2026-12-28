//! Compose Settings 3.5.0 standard and expressive tri-state row semantics.
use super::{AppSettingsTile, AppSettingsTileEvent, AppTriState};
use ui_core::{
    AbsolutePosition, ColorRole, Command, Layout, MaterialIcon, Role, View, Widget,
    model::HitTargetStyle,
};

/// A controlled checkbox, distinct from the explicit On / Off / Inherit selector.
/// Only the application can restore the mixed state.
pub struct AppSettingsTriStateCheckbox {
    pub tile: AppSettingsTile,
    pub state: AppTriState,
}

impl AppSettingsTriStateCheckbox {
    pub fn new(tile: AppSettingsTile, state: AppTriState) -> Self {
        Self { tile, state }
    }

    pub fn event(&self, base: &str, command: &Command) -> Option<AppSettingsTileEvent> {
        let Command::Click { key } = command else {
            return None;
        };
        if self.tile.disabled || key != base {
            return None;
        }
        let state = match self.state {
            AppTriState::On => AppTriState::Off,
            AppTriState::Inherit | AppTriState::Off => AppTriState::On,
        };
        Some(AppSettingsTileEvent::TriState {
            key: key.clone(),
            state,
        })
    }

    pub fn view(&self, base: &str, rtl: bool) -> View {
        let tile = &self.tile;
        let fill = if tile.disabled {
            ColorRole::Disabled
        } else if tile.error {
            ColorRole::Error
        } else {
            ColorRole::Primary
        };
        let mark = ColorRole::OnPrimary;
        let at = |left, top, width, height| Layout {
            absolute: Some(AbsolutePosition { left, top }),
            width: Some(width),
            height: Some(height),
            ..Default::default()
        };
        let mut control = View::new(
            format!("{base}.box"),
            Widget::Surface {
                color: fill,
                radius: 2.0,
            },
        )
        .with_layout(Layout {
            width: Some(18.0),
            height: Some(18.0),
            ..Default::default()
        });
        control = match self.state {
            AppTriState::Off => control.with_surface_alpha(0.0).with_surface_border(
                if tile.disabled || tile.error {
                    fill
                } else {
                    ColorRole::OnSurfaceVariant
                },
                2.0,
                1.0,
            ),
            AppTriState::On => control.with_children([View::new(
                format!("{base}.check"),
                Widget::Icon {
                    icon: MaterialIcon::Check,
                    size: 18.0,
                    color: mark,
                },
            )
            .with_layout(at(0.0, 0.0, 18.0, 18.0))]),
            AppTriState::Inherit => control.with_children([View::new(
                format!("{base}.mixed"),
                Widget::Surface {
                    color: mark,
                    radius: 1.0,
                },
            )
            .with_layout(at(3.0, 8.0, 12.0, 2.0))]),
        };
        let mut row = tile.row(base, control);
        let label = match &tile.subtitle {
            Some(sub) => format!("{}，{sub}", tile.title),
            None => tile.title.clone(),
        };
        row.widget = Widget::HitTarget { label };
        row.layout.rtl = rtl;
        for part in &mut row.children {
            part.semantics_excluded = true;
            for text in &mut part.children {
                if let Widget::Text { color, .. } = &mut text.widget {
                    if tile.disabled {
                        *color = ColorRole::Disabled;
                    }
                    text.text_format = Some(ui_core::TextFormat {
                        rtl: Some(rtl),
                        ..Default::default()
                    });
                }
            }
        }
        let value = match self.state {
            AppTriState::Inherit => "部分选中",
            AppTriState::On => "已选中",
            AppTriState::Off => "未选中",
        };
        row.with_semantic_role(Role::CheckBox)
            .with_semantic_value(value)
            .with_hit_target_style(
                HitTargetStyle::new(ColorRole::OnSurface, 12.0, 0.08, 0.10, 0.10)
                    .with_keyboard_focus_only(),
            )
    }
}
