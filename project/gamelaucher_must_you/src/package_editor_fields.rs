use super::{DESKTOP_LAYOUT, text};
use rustui::core::{
    AbsolutePosition, ColorRole, Layout, MaterialIcon, TextFormat, View, Widget,
    model::TextOverflow,
};

pub(super) use crate::game_launcher_layout::{FIELD_HEIGHT, text_field};

/// The Flutter editor wraps the anchored menu in an InputDecorator, unlike
/// the plain target, engine and runtime-variant menus.
pub(super) struct DropdownField {
    icon: Option<MaterialIcon>,
    pub inset: f32,
    pub end: f32,
    pub height: f32,
}

impl DropdownField {
    pub fn for_key(key: &str) -> Option<Self> {
        let icon = match key.strip_prefix("package-editor-")? {
            "start-file" => Some(MaterialIcon::PlayCircleOutline),
            "target-fps" => Some(MaterialIcon::AvTimerOutlined),
            "cpu-affinity" | "wine-graphics-driver" => Some(MaterialIcon::MemoryOutlined),
            "wine-screen-size" => Some(MaterialIcon::AspectRatioOutlined),
            "wine-renderer" => Some(MaterialIcon::LayersOutlined),
            "wine-present-mode" => Some(MaterialIcon::AnimationOutlined),
            "wine-directx" => Some(MaterialIcon::ViewInArOutlined),
            "wine-dxvk-version" | "wine-vkd3d-version" => Some(MaterialIcon::ExtensionOutlined),
            "wine-audio" => Some(MaterialIcon::VolumeUpOutlined),
            "wine-dinput" => Some(MaterialIcon::GamepadOutlined),
            "menu-dock-side" => Some(MaterialIcon::DockOutlined),
            "virtual-controls-layout" => Some(MaterialIcon::DashboardCustomizeOutlined),
            "keymap" => Some(MaterialIcon::SportsEsportsOutlined),
            "touch-mode" => Some(MaterialIcon::TouchAppOutlined),
            "frame-mode" | "upscale-mode" => None,
            _ => return None,
        };
        let end = if DESKTOP_LAYOUT { 14.0 } else { 16.0 };
        let inset = if icon.is_none() {
            end
        } else if DESKTOP_LAYOUT {
            44.0
        } else {
            48.0
        };
        Some(Self {
            icon,
            inset,
            end,
            height: if DESKTOP_LAYOUT { 52.0 } else { 72.0 },
        })
    }

    pub fn view(&self, key: &str, label: &str, mut trigger: View, width: f32) -> View {
        let mut content = Vec::with_capacity(3);
        if let Some(symbol) = self.icon {
            let size = if DESKTOP_LAYOUT { 18.0 } else { 24.0 };
            let mut prefix = super::form::icon(
                &format!("{key}-prefix"),
                symbol,
                size,
                ColorRole::OnSurfaceVariant,
            );
            prefix.layout.absolute = Some(AbsolutePosition {
                left: (self.inset - size) / 2.0 - if DESKTOP_LAYOUT { 2.0 } else { 0.0 },
                top: (self.height - size) / 2.0,
            });
            content.push(prefix.with_semantics_excluded());
        }
        let top = (self.height - trigger.layout.height.unwrap_or(40.0)) / 2.0;
        trigger.layout.absolute = Some(AbsolutePosition {
            left: self.inset,
            top,
        });
        content.push(trigger);
        let size = if DESKTOP_LAYOUT { 10.5 } else { 12.0 };
        let h = if DESKTOP_LAYOUT { 15.0 } else { 16.0 };
        let floating = text(
            &format!("{key}-label"),
            label,
            size,
            ColorRole::OnSurfaceVariant,
            false,
        )
        .with_text_format(TextFormat {
            font_size: Some(size),
            line_height: Some(h / size),
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            width: Some((width - 2.0 * self.end).max(1.0)),
            height: Some(h),
            absolute: Some(AbsolutePosition {
                left: self.end,
                top: -h / 2.0,
            }),
            ..Layout::default()
        });
        content.push(floating);
        View::new(
            format!("{key}-decoration"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHighest,
                radius: 16.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(self.height),
            ..Layout::default()
        })
        .with_children(content)
    }
}
