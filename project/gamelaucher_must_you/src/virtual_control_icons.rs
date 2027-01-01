//! The same stable IDs as Flutter's widgets/virtual_control_icon.dart.
use crate::virtual_controls::{VirtualControlElement, VirtualControlElementType as Kind};
use rustui::core::{AbsolutePosition, ColorRole, Layout, MaterialIcon, TextFormat, View, Widget};
use rustui::core::model::TextOverflow;

pub(crate) const OPTIONS: [(&str, &str, MaterialIcon); 12] = [
    ("fire", "开火", MaterialIcon::LocalFireDepartmentOutlined),
    ("jump", "跳跃", MaterialIcon::ArrowUpwardRounded),
    ("attack", "攻击", MaterialIcon::SportsMartialArtsOutlined),
    ("sprint", "冲刺", MaterialIcon::DirectionsRunOutlined),
    ("backpack", "背包", MaterialIcon::BackpackOutlined),
    ("reload", "换弹", MaterialIcon::RefreshRounded),
    ("interact", "交互", MaterialIcon::TouchAppOutlined),
    ("crouch", "蹲下", MaterialIcon::AirlineSeatReclineNormalOutlined),
    ("aim", "瞄准", MaterialIcon::CenterFocusStrongOutlined),
    ("heal", "治疗", MaterialIcon::HealthAndSafetyOutlined),
    ("map", "地图", MaterialIcon::MapOutlined),
    ("macro", "一键宏", MaterialIcon::PlaylistPlayRounded),
];

pub(crate) fn lookup(id: Option<&str>) -> Option<(&'static str, MaterialIcon)> {
    let id = id?;
    OPTIONS.iter().find(|(key, _, _)| *key == id).map(|&(_, label, icon)| (label, icon))
}

pub(crate) fn surface_icon(element: &VirtualControlElement) -> Option<MaterialIcon> {
    match element.r#type {
        Kind::Dpad => None,
        Kind::Joystick | Kind::Touchpad if element.icon_id.is_none() => {
            Some(if element.r#type == Kind::Touchpad {
                MaterialIcon::TouchAppOutlined
            } else {
                MaterialIcon::SportsEsportsOutlined
            })
        }
        _ => lookup(element.icon_id.as_deref()).map(|(_, icon)| icon),
    }
}

pub(crate) fn preview_content(
    key: &str,
    element: &VirtualControlElement,
    width: f32,
    height: f32,
    color: ColorRole,
) -> Vec<View> {
    let side = width.min(height);
    let mut items = Vec::new();
    let icon = surface_icon(element);
    let icon_size = if icon.is_some() { (side * 0.25).min(20.0) } else { 0.0 };
    let line_height = (height - icon_size).min(16.0);
    let top = (height - icon_size - line_height) / 2.0;
    if let Some(icon) = icon {
        items.push(View::new(
            format!("{key}.icon"),
            Widget::Icon { icon, size: icon_size, color },
        )
        .with_layout(Layout {
            absolute: Some(AbsolutePosition { left: (width - icon_size) / 2.0, top }),
            width: Some(icon_size),
            height: Some(icon_size),
            ..Layout::default()
        })
        .with_semantics_excluded());
    }
    let text = View::new(
        format!("{key}.text"),
        Widget::Text {
            text: element.label.clone(),
            size: line_height * 0.75,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 700.0,
        line_height: Some(16.0 / 12.0),
        overflow: TextOverflow::Ellipsis,
        ..Default::default()
    })
    .with_layout(Layout { max_width: Some(width), ..Layout::default() });
    let mut line = crate::game_launcher_layout::centered_row(format!("{key}.label"), text, width);
    line.layout.absolute = Some(AbsolutePosition { left: 0.0, top: top + icon_size });
    items.push(line.with_semantics_excluded());
    items
}
