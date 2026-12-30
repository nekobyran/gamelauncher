//! Controlled master-list selection. The host retains one transition per
//! stable row key and applies selection changes before building the row.
use std::time::Duration;

use super::header_spacer;
use crate::motion::{AppMotionController, AppMotionSpeed, AppMotionTokens};
use crate::theme::AppDesktopDensity;
use ui_core::{ColorRole, Direction, Layout, TextFormat, View, Widget, model::HitTargetStyle};

#[derive(Clone, Debug)]
pub struct AppMasterDetailSelectionTransition {
    selected: bool,
    fade: AppMotionController,
}

impl AppMasterDetailSelectionTransition {
    pub fn new(selected: bool, reduce_motion: bool) -> Self {
        Self {
            selected,
            fade: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                if selected { 1.0 } else { 0.0 },
                reduce_motion,
            ),
        }
    }

    /// Keep selection semantics current even while the old fill is fading.
    pub fn selected(&self) -> bool {
        self.selected
    }

    pub fn select(&mut self, selected: bool, reduce_motion: bool) {
        self.fade.set_reduce_motion(reduce_motion);
        if self.selected != selected {
            self.selected = selected;
            self.fade.animate_to(if selected { 1.0 } else { 0.0 });
        }
    }

    pub fn progress(&self) -> f32 {
        self.fade.channels().effects.value as f32
    }

    pub fn is_animating(&self) -> bool {
        self.fade.is_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) {
        self.fade.set_reduce_motion(reduce_motion);
        self.fade.advance(elapsed);
    }

    pub fn view(&self, child: View, builder: impl FnOnce(f32, View) -> View) -> View {
        builder(self.progress(), child)
    }
}

/// Standard master-list item. Handle `Command::Click` using the supplied key.
/// Custom desktop settings lists keep their own denser presentation.
#[derive(Clone)]
pub struct AppMasterDetailSelectionTile {
    pub title: String,
    pub subtitle: Option<String>,
    pub leading: Option<View>,
    pub trailing: Option<View>,
    pub min_tile_height: Option<f32>,
}

#[derive(serde::Serialize)]
pub(crate) struct SelectionMetrics {
    radius_dp: f32,
    min_height_dp: f32,
    start_dp: f32,
    end_dp: f32,
    vertical_padding_dp: f32,
    title_size_and_height: (f32, f32),
    subtitle_size_and_height: (f32, f32),
    title_spacing: f32,
    subtitle_spacing: f32,
}

impl AppMasterDetailSelectionTile {
    pub(crate) fn metrics(desktop: bool) -> SelectionMetrics {
        if desktop {
            SelectionMetrics {
                radius_dp: Self::DESKTOP_RADIUS,
                min_height_dp: Self::DESKTOP_MIN_HEIGHT,
                start_dp: 10.,
                end_dp: 10.,
                vertical_padding_dp: 4.,
                title_size_and_height: AppDesktopDensity::BODY_LARGE,
                subtitle_size_and_height: AppDesktopDensity::BODY,
                title_spacing: 0.,
                subtitle_spacing: 0.,
            }
        } else {
            SelectionMetrics {
                radius_dp: Self::TOUCH_RADIUS,
                min_height_dp: Self::TOUCH_MIN_HEIGHT,
                start_dp: 16.,
                end_dp: 24.,
                vertical_padding_dp: 8.,
                title_size_and_height: (16., 24.),
                subtitle_size_and_height: (14., 20.),
                title_spacing: 0.5,
                subtitle_spacing: 0.25,
            }
        }
    }

    pub const DESKTOP_RADIUS: f32 = 10.0;
    pub const TOUCH_RADIUS: f32 = 20.0;
    pub const DESKTOP_MIN_HEIGHT: f32 = 32.0;
    pub const TOUCH_MIN_HEIGHT: f32 = 56.0;

    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            leading: None,
            trailing: None,
            min_tile_height: None,
        }
    }

    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    pub fn leading(mut self, child: View) -> Self {
        self.leading = Some(child);
        self
    }

    pub fn trailing(mut self, child: View) -> Self {
        self.trailing = Some(child);
        self
    }

    pub fn min_tile_height(mut self, height: f32) -> Self {
        self.min_tile_height = Some(height);
        self
    }

    pub fn view(
        self,
        key: &str,
        motion: &AppMasterDetailSelectionTransition,
        desktop: bool,
    ) -> View {
        self.build(key, motion, desktop, None, ui_core::model::TextOverflow::Wrap)
    }

    /// Fixed-extent master lists keep each label on one line. The complete
    /// title and subtitle remain available through the semantic label.
    pub fn single_line_view(
        self,
        key: &str,
        motion: &AppMasterDetailSelectionTransition,
        desktop: bool,
    ) -> View {
        self.build(key, motion, desktop, None, ui_core::model::TextOverflow::Ellipsis)
    }

    pub fn radio_view(self, key: &str, radio: &crate::feedback::AppRadio, desktop: bool) -> View {
        let slot = if desktop { 32.0 } else { 40.0 };
        let motion = AppMasterDetailSelectionTransition::new(false, true);
        self.leading(radio.indicator(key, slot, 18.0)).build(
            key,
            &motion,
            desktop,
            Some(radio.selected()),
            ui_core::model::TextOverflow::Wrap,
        )
    }

    fn build(
        self,
        key: &str,
        motion: &AppMasterDetailSelectionTransition,
        desktop: bool,
        checked: Option<bool>,
        overflow: ui_core::model::TextOverflow,
    ) -> View {
        let selected = motion.selected();
        let metrics = Self::metrics(desktop);
        let radius = metrics.radius_dp;
        let min_height = self.min_tile_height.unwrap_or(metrics.min_height_dp);
        let label = match &self.subtitle {
            Some(detail) => format!("{}，{}", self.title, detail),
            None => self.title.clone(),
        };
        let text = |id: &str, text: String, (size, line_height), spacing, color| {
            View::new(
                format!("{key}.{id}"),
                Widget::Text {
                    text,
                    size,
                    heading: false,
                    color: if checked == Some(true) {
                        ColorRole::Primary
                    } else {
                        color
                    },
                },
            )
            .with_text_format(TextFormat {
                color_blend: Some((ColorRole::OnSecondaryContainer, motion.progress())),
                line_height: Some(line_height / size),
                letter_spacing: spacing,
                overflow,
                platform_even_leading: true,
                ..Default::default()
            })
        };
        let padding = metrics.vertical_padding_dp;
        let mut labels = vec![
            header_spacer(&format!("{key}.top"), None, Some(padding)),
            text(
                "title",
                self.title,
                metrics.title_size_and_height,
                metrics.title_spacing,
                ColorRole::OnSurface,
            ),
        ];
        if let Some(detail) = self.subtitle {
            labels.push(text(
                "subtitle",
                detail,
                metrics.subtitle_size_and_height,
                metrics.subtitle_spacing,
                ColorRole::OnSurfaceVariant,
            ));
        }
        labels.push(header_spacer(&format!("{key}.bottom"), None, Some(padding)));
        let gap =
            |suffix: &str, width| header_spacer(&format!("{key}.{suffix}"), Some(width), None);
        // Flutter ListTile applies compact density to the title gap only.
        // The outside content padding remains unchanged.
        let title_gap = if desktop { 10.0 - 2.0 * 2.0 } else { 16.0 };
        let mut row = vec![gap("left", metrics.start_dp)];
        if let Some(leading) = self.leading {
            let min_width = 24.0;
            let width = leading.layout.width.unwrap_or(min_width);
            let spacing = title_gap + (min_width - width).max(0.0);
            row.extend([leading, gap("icon-gap", spacing)]);
        }
        row.push(
            View::group(format!("{key}.labels"), labels).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        );
        if let Some(trailing) = self.trailing {
            let width = trailing.layout.width.unwrap_or(24.0);
            let spacing = (32.0 - width).max(title_gap);
            row.extend([gap("arrow-gap", spacing), trailing]);
        }
        row.push(gap("right", metrics.end_dp));
        let target = View::new(key, Widget::HitTarget { label });
        let target = if let Some(checked) = checked {
            target
                .with_semantic_role(ui_core::Role::Radio)
                .with_semantic_selected(checked)
                .with_semantic_value(if checked { "已选中" } else { "未选中" })
        } else {
            target.with_navigation_destination(selected)
        };
        let target = target
            .with_hit_target_style(
                HitTargetStyle::new(ColorRole::OnSurface, radius, 0.08, 0.10, 0.10)
                    .with_keyboard_focus_only(),
            )
            .with_layout(Layout {
                direction: Direction::Row,
                min_height,
                ..Layout::default()
            })
            .with_children(row.into_iter().map(View::with_semantics_excluded));
        motion.view(target, |opacity, target| {
            View::new(
                format!("{key}.surface"),
                Widget::Surface {
                    color: ColorRole::SecondaryContainer,
                    radius,
                },
            )
            .with_surface_alpha(opacity)
            .with_children([target])
        })
    }
}

#[test]
fn selection_tile_uses_live_state_and_one_keyboard_target() {
    use ui_core::{Command, Input, KeyInput, UiTree};
    let mut motion = AppMasterDetailSelectionTransition::new(false, false);
    motion.select(true, false);
    motion.advance(Duration::from_millis(30), false);
    let progress = motion.progress();
    let mut tree = UiTree::default();
    for desktop in [false, true] {
        let tile = AppMasterDetailSelectionTile::new("外观")
            .subtitle("主题")
            .leading(View::text("icon", "色", 14.0))
            .trailing(View::text("arrow", "›", 14.0))
            .view("appearance", &motion, desktop);
        assert_eq!(tile.surface_alpha, Some(progress));
        assert_eq!(
            tile.children[0].layout.min_height,
            if desktop { 32.0 } else { 56.0 }
        );
        assert!(matches!(tile.widget, Widget::Surface { radius, .. }
            if radius == if desktop { 10.0 } else { 20.0 }));
        tree.reconcile(tile).unwrap();
        let snapshot = tree.snapshot(0);
        let node = snapshot
            .semantic_nodes()
            .find(|n| n.key == "appearance")
            .unwrap();
        assert_eq!(node.semantic_selected, Some(true));
        assert!(
            !snapshot
                .semantic_nodes()
                .any(|n| n.key == "icon" || n.key == "arrow")
        );
        tree.focus("appearance").unwrap();
        let action = tree.input(Input::Key {
            key: KeyInput::Space,
            shift: false,
            shortcut: false,
        });
        assert!(matches!(action, Some(Command::Click { key }) if key == "appearance"));
    }
}
