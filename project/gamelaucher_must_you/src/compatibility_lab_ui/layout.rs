use super::*;
use crate::game_launcher_layout::{DESKTOP_LAYOUT, pane_header_view, vertical_spacer};
use rustui::{
    flutterdesign::sidebar::{AppSidebarMasterDetailEvent, AppSidebarMasterDetailLayout},
    material::measure_styled,
};

const BREAKPOINT: f64 = 840.0;
pub(super) const TOGGLE: &str = "compatibility-lab-sidebar-toggle";

pub(super) fn layout_state() -> AppSidebarMasterDetailLayout {
    let mut sidebar = AppSidebarMasterDetailLayout::new(false, true, false);
    sidebar.breakpoint = Some(BREAKPOINT);
    sidebar
}

pub(super) fn format(size: f32, line: f32) -> TextFormat {
    TextFormat {
        line_height: Some(line / size),
        platform_even_leading: true,
        weight: 400.0,
        ..TextFormat::default()
    }
}

pub(super) fn adapt_header(view: &mut View) {
    if !DESKTOP_LAYOUT {
        return;
    }
    if view.key.ends_with(".title") {
        if let Widget::Text { size, .. } = &mut view.widget {
            *size = 18.0;
            let style = view.text_format.get_or_insert_with(TextFormat::default);
            style.font_size = Some(18.0);
            style.line_height = Some(24.0 / 18.0);
        }
    }
    for child in &mut view.children {
        adapt_header(child);
    }
}

pub(super) fn header_height(
    header: &AppPageHeader,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> f32 {
    if DESKTOP_LAYOUT {
        return 56.0;
    }
    // Page header insets, back slot, leading gap and two action slots.
    let available = (width - 40.0 - 48.0 - 12.0 - 48.0 * header.actions.len() as f32).max(1.0);
    let title = measure_styled(
        font,
        theme,
        &header.title,
        28.0,
        Some(available),
        Some(TextFormat {
            weight: 700.0,
            ..format(28.0, 36.0)
        }),
    );
    let subtitle = measure_styled(
        font,
        theme,
        header.subtitle.as_deref().unwrap_or_default(),
        14.0,
        Some(available),
        Some(TextFormat {
            letter_spacing: 0.25,
            ..format(14.0, 20.0)
        }),
    );
    16.0 + (title.height + 4.0 + subtitle.height).max(48.0) + 18.0
}

impl CompatibilityLabUi {
    pub(super) fn handle_sidebar(&mut self, command: &Command, reduced: bool) -> bool {
        let width = self.viewport.width();
        self.sidebar.set_reduce_motion(reduced);
        if matches!(command, Command::Click { key } if key == TOGGLE) {
            if width < BREAKPOINT {
                self.sidebar
                    .set_compact_sidebar_open(!self.sidebar.compact_sidebar_open());
            } else {
                self.sidebar
                    .set_wide_sidebar_expanded(!self.sidebar.wide_sidebar_expanded());
            }
            return true;
        }
        if width < BREAKPOINT
            && self.sidebar.compact_sidebar_open()
            && matches!(command, Command::Back)
        {
            self.sidebar.set_compact_sidebar_open(false);
            return true;
        }
        for event in self.sidebar.handle_command(
            command,
            width,
            width,
            self.viewport.height(),
            DESKTOP_LAYOUT,
        ) {
            if let AppSidebarMasterDetailEvent::CompactSidebarChanged(open) = event {
                self.sidebar.set_compact_sidebar_open(open);
                return true;
            }
        }
        false
    }

    pub(super) fn workspace(
        &mut self,
        state: &AppState,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduced: bool,
    ) -> View {
        self.sidebar.set_reduce_motion(reduced);
        let w = f64::from(width);
        let h = f64::from(height);
        let geometry = self.sidebar.geometry(w, w, h, DESKTOP_LAYOUT);
        let sidebar = self.sidebar_view(state, geometry.sidebar_width as f32, theme, font, reduced);
        let detail_width = geometry.detail.width as f32;
        let header = AppMasterDetailPaneHeader {
            title: "运行工作区".into(),
            subtitle: Some(
                self.current_run()
                    .map_or_else(|| "尚未开始运行".into(), |run| format!("运行 {}", run.id)),
            ),
            leading: Some(
                MaterialIconButton::new(TOGGLE, "显示或隐藏测试上下文", MaterialIcon::MenuOpen)
                    .page_action(),
            ),
            actions: vec![],
        };
        let mut header = pane_header_view(&header, "compatibility-lab-detail-header", 0.0);
        adapt_header(&mut header);
        let mut children = vec![header];
        if let Some(message) = &self.message {
            children.push(message_banner("compatibility-lab-message", message));
        }
        if let Some(run) = self.current_run().cloned() {
            let body = self.detail_view(run, (detail_width - 32.0).max(1.0), theme, font, reduced);
            children.push(scroll("compatibility-lab-detail-scroll", body, 16.0));
        } else {
            let message = "请选择或添加一个游戏以开始真实兼容性运行。";
            let style = TextFormat {
                letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.4 },
                ..format(12.0, 16.0)
            };
            let available = (detail_width - 48.0).max(1.0);
            let measured = measure_styled(font, theme, message, 12.0, Some(available), Some(style));
            let hint_width = measured.width.min(available);
            let hint = hint("compatibility-lab-empty", message)
                .with_text_format(style)
                .with_layout(Layout {
                    width: Some(hint_width),
                    ..Layout::default()
                });
            let center = crate::game_launcher_layout::centered_row(
                "compatibility-lab-empty-row",
                hint,
                detail_width,
            );
            let gap = |key| {
                View::group(key, []).with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                })
            };
            children.extend([
                gap("compatibility-lab-empty-top"),
                center,
                gap("compatibility-lab-empty-bottom"),
            ]);
        }
        let detail = View::group("compatibility-lab-detail", children).with_layout(Layout {
            width: Some(detail_width),
            height: Some(height),
            stretch_children: true,
            ..Layout::default()
        });
        self.sidebar.view(sidebar, detail, w, w, h, DESKTOP_LAYOUT)
    }
}

pub(super) fn scroll(key: &str, body: View, inset: f32) -> View {
    let row = View::group(
        format!("{key}.row"),
        [
            crate::game_launcher_layout::spacer(format!("{key}.start"), inset),
            body,
            crate::game_launcher_layout::spacer(format!("{key}.end"), inset),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        ..Layout::default()
    });
    View::new(key, Widget::Scroll)
        .with_layout(Layout {
            grow: 1.0,
            stretch_children: true,
            ..Layout::default()
        })
        .with_children([row, vertical_spacer(format!("{key}.bottom"), 24.0)])
}

pub(super) fn section(key: &str, title: &str, subtitle: &str, rows: Vec<View>) -> View {
    let (size, line) = if DESKTOP_LAYOUT {
        (13.0, 18.0)
    } else {
        (14.0, 20.0)
    };
    let mut children = vec![
        text(
            &format!("{key}.title"),
            title,
            size,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(TextFormat {
            weight: if DESKTOP_LAYOUT { 600.0 } else { 500.0 },
            ..format(size, line)
        }),
        vertical_spacer(format!("{key}.subtitle-gap"), 2.0),
        hint(&format!("{key}.subtitle"), subtitle),
        vertical_spacer(format!("{key}.body-gap"), 8.0),
    ];
    children.extend(rows);
    let card = crate::game_launcher_layout::card(key, children);
    View::group(format!("{key}.margin"), [card]).with_layout(Layout {
        padding: 4.0,
        stretch_children: true,
        ..Layout::default()
    })
}

pub(super) fn runtime_action(
    key: &str,
    label: &str,
    style: ButtonStyle,
    icon: MaterialIcon,
    enabled: bool,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let mut button = if DESKTOP_LAYOUT {
        MaterialButton::new(key, label, style)
            .icon(icon)
            .disabled(!enabled)
            .view()
    } else {
        AppExpressiveButton::new(label, style)
            .icon(icon)
            .disabled(!enabled)
            .view(key)
    };
    let available = (width - 2.0 * button.button_inset.unwrap_or(12.0) - 26.0).max(1.0);
    let text_format = button.text_format.get_or_insert_with(TextFormat::default);
    text_format.overflow = TextOverflow::Wrap;
    let lines = measure_styled(
        font,
        theme,
        label,
        14.0,
        Some(available),
        Some(*text_format),
    );
    let height = lines.height.max(button.layout.min_height);
    button.layout.width = Some(width);
    button.layout.height = Some(height);
    if let Some(visual) = &mut button.button_visual {
        visual.size.height = height;
    }
    button
}
