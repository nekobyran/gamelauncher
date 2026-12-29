//! Settings composition shared by the FlutterDesign settings page and the
//! Material Plus / Compose Settings extension batch.
//!
//! Every tile is a real `View` tree with stable keys and a typed command
//! mapping, so the runtime, semantics, focus and keyboard paths are the same as
//! any other component. Tiles never own business state.

use crate::controls::{AppSlider, AppSwitch};
use crate::theme::{AppDesktopDensity, AppDesktopSettingsList};
use ui_core::{
    ButtonStyle, ColorRole, Command, Direction, Key, Layout, MaterialIcon, View, Widget,
};
mod tri_state;
pub use tri_state::AppSettingsTriStateCheckbox;

const TOUCH: bool = cfg!(any(target_os = "android", target_os = "ios"));

#[derive(Clone, Debug, PartialEq)]
pub struct AppSettingsTile {
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<MaterialIcon>,
    pub disabled: bool,
    pub error: bool,
}

/// Controlled settings row using the shared AppSwitch implementation.
#[derive(Clone, Debug, PartialEq)]
pub struct AppSettingsSwitchListTile {
    pub tile: AppSettingsTile,
    pub checked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppSettingsSwitchOptions {
    pub touch: bool,
    pub leading: bool,
    pub rtl: bool,
}

impl Default for AppSettingsSwitchOptions {
    fn default() -> Self {
        Self {
            touch: TOUCH,
            leading: false,
            rtl: false,
        }
    }
}

impl AppSettingsSwitchListTile {
    pub fn new(tile: AppSettingsTile, checked: bool) -> Self {
        Self { tile, checked }
    }

    pub fn view(self, key: &str) -> View {
        self.view_with_options(key, Default::default())
    }

    pub fn view_with_options(self, key: &str, options: AppSettingsSwitchOptions) -> View {
        self.build_row(key, 1.0, options)
    }

    /// Match Material ListTile's two-line baselines with the host's actual fonts.
    /// Flutter 3.47.8 packages/flutter/lib/src/material/list_tile.dart (BSD-3-Clause).
    pub fn view_measured(
        self,
        key: &str,
        options: AppSettingsSwitchOptions,
        width: f32,
        text_scale: f32,
        font: &mut ui_render::CpuRenderer,
    ) -> View {
        self.view_measured_with_subtitle(key, options, width, text_scale, font, None)
    }

    /// Apply the subtitle's explicit Text style before calculating the two
    /// baselines. A smaller caption can change both the gap and tile height.
    pub fn view_measured_with_subtitle(
        self,
        key: &str,
        options: AppSettingsSwitchOptions,
        width: f32,
        text_scale: f32,
        font: &mut ui_render::CpuRenderer,
        subtitle: Option<(ui_core::TextFormat, ColorRole)>,
    ) -> View {
        let icon_space = if self.tile.icon.is_some() {
            24.0 + 16.0
        } else {
            0.0
        };
        let mut row = self.view_with_options(key, options);
        if !options.touch {
            return row;
        }
        let [.., labels, _] = row.children.as_mut_slice() else {
            unreachable!()
        };
        if let Some((format, foreground)) = subtitle
            && let Some(line) = labels.children.get_mut(1)
            && let Widget::Text { size, color, .. } = &mut line.widget
        {
            *size = format.font_size.unwrap_or(*size);
            *color = foreground;
            line.text_format = Some(format);
        }
        let available = (width - 16.0 - 24.0 - 60.0 - 16.0 - icon_space).max(1.0);
        let mut measure = |line: &View| {
            let Widget::Text { text, size, .. } = &line.widget else {
                unreachable!()
            };
            let format = line.text_format.expect("switch row label style");
            let style = ui_render::TextStyle {
                letter_spacing: format.letter_spacing,
                line_height: format.line_height,
                ..ui_render::TextStyle::new(*size * text_scale)
            };
            let (metrics, _) = font.measure_even_paragraph(
                text,
                style,
                Some(available),
                ui_render::TextDirection::Auto,
            );
            (metrics.height, metrics.baseline)
        };
        let (title_height, title_baseline) = measure(&labels.children[0]);
        let Some(subtitle) = labels.children.get(1) else {
            row.layout.min_height = 56.0_f32.max(title_height + 16.0);
            return row;
        };
        let (subtitle_height, subtitle_baseline) = measure(subtitle);
        let upper = 32.0 - title_baseline;
        let lower = 52.0 - subtitle_baseline;
        let overlap = (upper + title_height - lower).max(0.0) * 0.5;
        let top = upper - overlap;
        let bottom = lower + overlap + subtitle_height;
        if top < 8.0 || bottom + 8.0 > 72.0 {
            row.layout.min_height = title_height + subtitle_height + 16.0;
        } else {
            labels.layout.gap = (lower + overlap - top - title_height).max(0.0);
            labels.translation = Some(ui_core::Translation {
                x: 0.0,
                y: (top + bottom - 72.0) * 0.5,
            });
        }
        row
    }

    /// Desktop row with a single focus target for the label and the switch.
    pub fn view_with_visual_scale(self, key: &str, visual_scale: f64) -> View {
        self.build_row(key, visual_scale, AppSettingsSwitchOptions::default())
    }

    fn build_row(self, key: &str, visual_scale: f64, options: AppSettingsSwitchOptions) -> View {
        let Self { tile, checked } = self;
        let touch = options.touch;
        let scale = if touch { 1.0 } else { visual_scale as f32 };
        let mut labels = tile.text(key);
        labels.layout.gap = 0.0;
        for (i, line) in labels.children.iter_mut().enumerate() {
            let (size, height) = match (touch, i) {
                (true, 0) => (16.0, 24.0),
                (true, _) => (14.0, 20.0),
                (false, 0) => (14.0 * scale, 20.0 * scale),
                (false, _) => (12.0 * scale, 18.0 * scale),
            };
            line.layout.rtl = options.rtl;
            if let Widget::Text {
                size: text_size,
                color,
                ..
            } = &mut line.widget
            {
                *text_size = size;
                if tile.disabled {
                    // Flutter ListTile resolves disabled labels via ThemeData.disabledColor.
                    *color = ColorRole::Disabled;
                }
            }
            line.semantics_excluded = true;
            line.text_format = Some(ui_core::TextFormat {
                font_size: Some(size),
                line_height: Some(if touch && i != 0 { 1.43 } else { height / size }),
                letter_spacing: if !touch {
                    0.0
                } else if i == 0 {
                    0.5
                } else {
                    0.25
                },
                platform_even_leading: true,
                ..Default::default()
            });
        }
        // Layout has a uniform inset. Add the horizontal difference to both ends.
        let space = |suffix: &str, width: f32| {
            View::group(format!("{key}.{suffix}"), [])
                .with_layout(Layout {
                    width: Some(width * scale),
                    ..Default::default()
                })
                .with_semantics_excluded()
        };
        let (padding, start, end, slot) = if touch {
            (0.0, 16.0, 24.0, 60.0 + 16.0)
        } else {
            (10.0, 6.0, 6.0, 42.0 + 10.0)
        };
        let leading = space("inset", if options.leading { start + slot } else { start });
        let trailing = space("space", if options.leading { end } else { end + slot });
        let mut children = vec![leading];
        if let Some(icon) = tile.icon {
            let size = if touch {
                24.0
            } else {
                AppDesktopSettingsList::ICON_SIZE * scale
            };
            let color = if tile.disabled {
                ColorRole::Disabled
            } else {
                ColorRole::OnSurfaceVariant
            };
            children.push(
                View::new(format!("{key}.icon"), Widget::Icon { icon, size, color })
                    .with_semantics_excluded(),
            );
            let gap = if touch {
                16.0
            } else {
                AppDesktopSettingsList::ICON_GAP
            };
            children.push(space("icon-gap", gap));
        }
        children.extend([labels, trailing]);
        let height = match (touch, tile.subtitle.is_some()) {
            (true, true) => 72.0,
            (true, false) => 56.0,
            (false, true) => AppDesktopSettingsList::TWO_LINE_HEIGHT,
            (false, false) => AppDesktopSettingsList::SINGLE_LINE_HEIGHT,
        };
        let mut switch = AppSwitch::new(tile.title, checked)
            .view(format!("{key}.switch"))
            .with_layout(Layout {
                direction: Direction::Row,
                rtl: options.rtl,
                min_height: height * scale,
                padding: padding * scale,
                ..Default::default()
            })
            .with_children(children)
            .with_animated_button_hover()
            .disabled(tile.disabled);
        switch.switch_track_scale = Some(scale);
        // Merge the visible title and subtitle into the one interactive target.
        switch.semantic_value = tile.subtitle;
        switch.switch_layout.leading = options.leading;
        switch.switch_layout.touch = touch;
        switch
    }
}

impl AppSettingsTile {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            icon: None,
            disabled: false,
            error: false,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn icon(mut self, icon: MaterialIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    fn text(&self, key: &str) -> View {
        let color = if self.error {
            ColorRole::Error
        } else {
            ColorRole::OnSurface
        };
        let mut labels = vec![View::new(
            format!("{key}.title"),
            Widget::Text {
                text: self.title.clone(),
                size: if TOUCH {
                    15.0
                } else {
                    AppDesktopDensity::BODY_LARGE.0
                },
                color,
                heading: false,
            },
        )];
        if let Some(subtitle) = &self.subtitle {
            labels.push(View::new(
                format!("{key}.subtitle"),
                Widget::Text {
                    text: subtitle.clone(),
                    size: if TOUCH {
                        13.0
                    } else {
                        AppDesktopDensity::SUPPORTING.0
                    },
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ));
        }
        View::group(format!("{key}.labels"), labels).with_layout(Layout {
            grow: 1.0,
            gap: 3.0,
            ..Layout::default()
        })
    }

    fn row_layout(&self) -> Layout {
        Layout {
            direction: Direction::Row,
            min_height: match (TOUCH, self.subtitle.is_some()) {
                (true, _) => 56.0,
                (false, false) => AppDesktopSettingsList::SINGLE_LINE_HEIGHT,
                (false, true) => AppDesktopSettingsList::TWO_LINE_HEIGHT,
            },
            padding: if TOUCH {
                12.0
            } else {
                AppDesktopSettingsList::INSET
            },
            gap: AppDesktopSettingsList::ICON_GAP,
            ..Layout::default()
        }
    }

    fn row(&self, key: &str, control: View) -> View {
        let mut children = Vec::new();
        if let Some(icon) = self.icon {
            children.push(View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 20.0,
                    color: if self.error {
                        ColorRole::Error
                    } else {
                        ColorRole::OnSurfaceVariant
                    },
                },
            ));
        }
        children.push(self.text(key));
        children.push(control);
        View::group(key.to_owned(), children)
            .with_layout(self.row_layout())
            .disabled(self.disabled)
    }

    fn subtitle_view(&self, key: &str) -> Option<View> {
        self.subtitle.as_ref().map(|subtitle| {
            View::new(
                format!("{key}.subtitle"),
                Widget::Text {
                    text: subtitle.clone(),
                    size: if TOUCH {
                        13.0
                    } else {
                        AppDesktopDensity::SUPPORTING.0
                    },
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
        })
    }

    fn control_row(&self, key: &str, control: View) -> View {
        let mut body = vec![control];
        if let Some(subtitle) = self.subtitle_view(key) {
            body.push(subtitle);
        }
        let body = View::group(format!("{key}.labels"), body).with_layout(Layout {
            grow: 1.0,
            gap: 2.0,
            ..Layout::default()
        });
        self.with_body(key, body)
    }

    fn with_body(&self, key: &str, body: View) -> View {
        let mut children = Vec::new();
        if let Some(icon) = self.icon {
            children.push(View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 20.0,
                    color: if self.error {
                        ColorRole::Error
                    } else {
                        ColorRole::OnSurfaceVariant
                    },
                },
            ));
        }
        children.push(body);
        View::group(key.to_owned(), children)
            .with_layout(self.row_layout())
            .disabled(self.disabled)
    }

    /// Desktop SwitchListTile with one hit area for both labels and the switch.
    pub fn switch_list_tile(self, key: &str, checked: bool) -> View {
        self.switch_list_tile_with_visual_scale(key, checked, 1.0)
    }

    pub fn measured_switch_list_tile(
        self,
        key: &str,
        checked: bool,
        width: f32,
        text_scale: f32,
        font: &mut ui_render::CpuRenderer,
    ) -> View {
        AppSettingsSwitchListTile::new(self, checked).view_measured(
            key,
            Default::default(),
            width,
            text_scale,
            font,
        )
    }

    /// `visual_scale` 与绘制入口使用相同的像素换算比例，保留整行命中区域。
    pub fn switch_list_tile_with_visual_scale(
        self,
        key: &str,
        checked: bool,
        visual_scale: f64,
    ) -> View {
        AppSettingsSwitchListTile::new(self, checked).view_with_visual_scale(key, visual_scale)
    }

    pub fn switch(self, key: &str, checked: bool) -> View {
        self.switch_list_tile(key, checked)
    }

    pub fn checkbox(self, key: &str, checked: bool) -> View {
        let title = self.title.clone();
        let control = View::new(
            format!("{key}.checkbox"),
            Widget::Checkbox {
                label: title,
                checked,
            },
        )
        .with_layout(Layout {
            grow: 1.0,
            height: Some(if TOUCH { 48.0 } else { 32.0 }),
            ..Layout::default()
        });
        self.control_row(key, control)
    }

    pub fn radio(self, key: &str, selected: bool) -> View {
        let title = self.title.clone();
        let control = View::new(
            format!("{key}.radio"),
            Widget::Radio {
                label: title,
                selected,
            },
        )
        .with_layout(Layout {
            grow: 1.0,
            height: Some(if TOUCH { 48.0 } else { 32.0 }),
            ..Layout::default()
        });
        self.control_row(key, control)
    }

    pub fn open(self, key: &str, action: impl Into<String>) -> View {
        let control =
            View::button(format!("{key}.open"), action, ButtonStyle::Text).with_layout(Layout {
                height: Some(if TOUCH { 40.0 } else { 32.0 }),
                grow: 0.0,
                ..Layout::default()
            });
        self.row(key, control)
    }

    /// The title is drawn once above the track. The thumb shows the percentage.
    pub fn slider(self, key: &str, value: f32, min: f32, max: f32, step: f32) -> View {
        let percent = if max > min {
            ((value - min) / (max - min) * 100.0).round()
        } else {
            0.0
        };
        self.slider_with_label(key, value, min, max, step, format!("{percent:.0}%"))
    }

    /// Slider with an explicit display string, for values such as text scale
    /// where the absolute value is more meaningful than range position.
    pub fn slider_with_label(
        self,
        key: &str,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        display: impl Into<String>,
    ) -> View {
        let display = display.into();
        let mut slider = AppSlider::new(value.into());
        slider.configure_flutter_design(!TOUCH, 1.0);
        slider.min = min.into();
        slider.max = max.into();
        slider.enabled = !self.disabled;
        slider.semantic_label = Some(self.title.clone());
        slider.semantic_value_override = Some(display.clone());
        if step > 0.0 {
            let count = (max - min) / step;
            if count.fract() == 0.0 {
                slider.divisions = Some(count as u32);
            }
        }
        let mut control = slider.view_with_display(format!("{key}.slider"), display);
        // Preserve the caller's step even for ranges with a shorter final interval.
        if let Widget::Slider { step: actual, .. } = &mut control.widget {
            *actual = step;
        }
        let mut labels = self.text(key).with_semantics_excluded();
        labels.layout.grow = 0.0;
        let body = View::group(format!("{key}.body"), [labels, control]).with_layout(Layout {
            grow: 1.0,
            gap: 2.0,
            ..Layout::default()
        });
        self.with_body(key, body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppTriState {
    On,
    Off,
    Inherit,
}

impl AppTriState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::On => "开",
            Self::Off => "关",
            Self::Inherit => "继承",
        }
    }
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Inherit => "inherit",
        }
    }
}

/// Grouped surface. `tiles` supply their own stable keys.
pub fn settings_group(key: &str, title: Option<&str>, tiles: Vec<View>) -> View {
    use crate::settings::AppSettingsSectionCard;
    // SettingsGroup exposes a flat surface and stable direct children to ui!.
    // Keep that contract while sharing the platform shape and fill tokens.
    let heading = title.filter(|text| !text.is_empty()).map(|text| {
        View::new(
            format!("{key}.title"),
            Widget::Text {
                text: text.into(),
                size: 14.,
                color: ColorRole::Primary,
                heading: true,
            },
        )
    });
    let (color, radius) = if TOUCH {
        (
            ColorRole::SurfaceContainerLow,
            AppSettingsSectionCard::TOUCH_RADIUS,
        )
    } else {
        (
            ColorRole::SurfaceContainerHigh,
            AppSettingsSectionCard::DESKTOP_RADIUS,
        )
    };
    View::new(key.to_owned(), Widget::Surface { color, radius })
        .with_layout(Layout {
            padding: 4.,
            gap: 2.,
            ..Default::default()
        })
        .with_children(heading.into_iter().chain(tiles))
}

/// Controlled, equally weighted settings buttons below the supporting text.
/// Behavior reference: alorma/Compose-Settings 3.5.0, SettingsButtonGroup (MIT).
pub struct AppSettingsButtonGroup<'a> {
    pub tile: AppSettingsTile,
    pub options: &'a [(&'a str, &'a str)],
    pub selected: Option<&'a str>,
}

impl<'a> AppSettingsButtonGroup<'a> {
    pub fn view(&self, key: &str) -> View {
        let buttons = self.options.iter().map(|&(id, label)| {
            let selected = self.selected == Some(id);
            let style = if selected {
                ButtonStyle::Tonal
            } else {
                ButtonStyle::Outlined
            };
            View::button(format!("{key}.choice.{id}"), label, style)
                .with_semantic_selected(selected)
                .disabled(self.tile.disabled)
                .with_layout(Layout {
                    grow: 1.0,
                    min_height: if TOUCH { 48.0 } else { 32.0 },
                    ..Layout::default()
                })
        });
        let controls = View::group(format!("{key}.choices"), buttons).with_layout(Layout {
            direction: Direction::Row,
            gap: 2.0,
            ..Layout::default()
        });
        let mut body = self.tile.text(key);
        body.layout.gap = 4.0;
        body.children.push(controls);
        self.tile.with_body(key, body)
    }

    /// Pressing the selected choice still reports its ID, never an implicit clear.
    pub fn event(&self, base: &str, command: &Command) -> Option<&'a str> {
        let Command::Click { key } = command else {
            return None;
        };
        if self.tile.disabled {
            return None;
        }
        let id = key.strip_prefix(base)?.strip_prefix(".choice.")?;
        self.options
            .iter()
            .find_map(|&(option, _)| (id == option).then_some(option))
    }
}

pub fn segmented_tile(
    key: &str,
    tile: AppSettingsTile,
    options: &[(&str, &str)],
    selected: &str,
) -> View {
    let buttons = options.iter().map(|(id, label)| {
        let style = if *id == selected {
            ButtonStyle::Tonal
        } else {
            ButtonStyle::Text
        };
        View::button(format!("{key}.{id}"), *label, style).with_semantic_selected(*id == selected)
    });
    let control = View::group(format!("{key}.options"), buttons).with_layout(Layout {
        direction: Direction::Row,
        gap: 4.0,
        ..Layout::default()
    });
    tile.row(key, control)
}

/// Three-state setting with explicit On / Off / Inherit buttons.
pub fn tri_state_tile(key: &str, tile: AppSettingsTile, state: AppTriState) -> View {
    let buttons = [AppTriState::On, AppTriState::Off, AppTriState::Inherit]
        .into_iter()
        .map(|option| {
            let style = if option == state {
                ButtonStyle::Tonal
            } else {
                ButtonStyle::Text
            };
            View::button(format!("{key}.{}", option.suffix()), option.label(), style)
                .with_semantic_selected(option == state)
        });
    let control = View::group(format!("{key}.options"), buttons).with_layout(Layout {
        direction: Direction::Row,
        gap: 4.0,
        ..Layout::default()
    });
    tile.row(key, control)
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppSettingsTileEvent {
    Toggle { key: Key, value: bool },
    Number { key: Key, value: f32 },
    Click { key: Key },
    TriState { key: Key, state: AppTriState },
}

impl AppSettingsTileEvent {
    /// Map a runtime command to the typed settings event. `base` is the tile key
    /// passed to the tile constructor.
    pub fn from_command(base: &str, command: &Command) -> Option<Self> {
        let suffix = |key: &str| key.strip_prefix(base).is_some_and(|s| s.starts_with('.'));
        match command {
            Command::ChangeBool { key, value } if suffix(key) => Some(Self::Toggle {
                key: key.clone(),
                value: *value,
            }),
            Command::ChangeNumber { key, value } if suffix(key) => Some(Self::Number {
                key: key.clone(),
                value: *value,
            }),
            Command::Click { key } => {
                let id = key.strip_prefix(base)?.strip_prefix('.')?;
                let state = [AppTriState::On, AppTriState::Off, AppTriState::Inherit]
                    .into_iter()
                    .find(|state| id == state.suffix());
                Some(match state {
                    Some(state) => Self::TriState {
                        key: base.to_owned(),
                        state,
                    },
                    None => Self::Click { key: key.clone() },
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_core::{Input, Phase, Size, UiTree};

    fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find(child, key))
    }

    #[test]
    fn settings_button_group_uses_stable_choice_ids_and_controlled_selection() {
        let mut group = AppSettingsButtonGroup {
            tile: AppSettingsTile::new("外观").subtitle("应用主题"),
            options: &[
                ("system.default", "系统"),
                ("light", "浅色"),
                ("dark", "深色"),
            ],
            selected: Some("system.default"),
        };
        let click = |id: &str| Command::Click {
            key: format!("theme.choice.{id}"),
        };
        let view = group.view("theme");
        let row = find(&view, "theme.choices").unwrap();
        assert_eq!(row.children.len(), 3);
        assert!(row.children.iter().all(|child| child.layout.grow == 1.0));
        assert_eq!(row.children[0].semantic_selected, Some(true));
        assert_eq!(
            group.event("theme", &click("system.default")),
            Some("system.default")
        );
        assert_eq!(group.event("theme", &click("dark")), Some("dark"));
        assert_eq!(group.selected, Some("system.default"));
        assert_eq!(group.event("theme", &click("other")), None);
        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        group.tile.disabled = true;
        let view = group.view("theme");
        assert!(find(&view, "theme.choice.dark").unwrap().disabled);
        assert_eq!(group.event("theme", &click("dark")), None);
        tree.reconcile(view).unwrap();
    }

    #[test]
    fn switch_drag_snapshot_release_and_cancel() {
        let mut tree = UiTree::default();
        let make_view = |disabled| {
            AppSettingsTile::new("开关")
                .disabled(disabled)
                .switch_list_tile("row", false)
        };
        tree.reconcile(make_view(false)).unwrap();
        tree.layout(Size::new(300.0, 52.0), |_, _, _| Size::new(40.0, 20.0))
            .unwrap();
        let node = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "row.switch")
            .unwrap();
        let x = node.bounds.x + node.bounds.width - 37.0;
        let y = node.bounds.y + node.bounds.height / 2.0;
        let down = || Input::PointerButton {
            x,
            y,
            phase: Phase::Down,
        };
        tree.input(down());
        tree.input(Input::Pointer { x: x + 2.0, y });
        assert!(tree.is_dragging_switch());
        tree.input(Input::Pointer { x: x + 15.0, y });
        let node = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "row.switch")
            .unwrap();
        assert!(node.switch_drag_fraction.unwrap() > 0.5);
        assert!(matches!(
            tree.input(Input::PointerButton {
                x: x + 15.0,
                y,
                phase: Phase::Up
            }),
            Some(Command::ChangeBool { value: true, .. })
        ));
        assert!(!tree.is_dragging_switch());

        tree.input(down());
        tree.input(Input::Pointer { x: x + 2.0, y });
        tree.input(Input::PointerCancel);
        assert!(!tree.is_dragging_switch());
        assert!(
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Up
            })
            .is_none()
        );

        tree.input(down());
        tree.input(Input::Pointer { x: x + 2.0, y });
        tree.reconcile(make_view(true)).unwrap();
        assert!(!tree.is_dragging_switch());
        assert!(
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Up
            })
            .is_none()
        );
    }

    #[test]
    fn settings_switch_click_rtl_drag_and_vertical_rejection() {
        let mut view = AppSettingsTile::new("开关").switch_list_tile("row", false);
        view.layout.rtl = true;
        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        tree.layout(Size::new(300.0, 52.0), |_, _, _| Size::new(40.0, 20.0))
            .unwrap();
        let node = tree
            .snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.key == "row.switch")
            .unwrap();
        let y = node.bounds.y + node.bounds.height / 2.0;
        let click_x = node.bounds.x + node.bounds.width - 30.0;
        tree.input(Input::PointerButton {
            x: click_x,
            y,
            phase: Phase::Down,
        });
        assert!(matches!(
            tree.input(Input::PointerButton {
                x: click_x,
                y,
                phase: Phase::Up
            }),
            Some(Command::ChangeBool { value: true, .. })
        ));

        let x = node.bounds.x + 37.0;
        tree.input(Input::PointerButton {
            x,
            y,
            phase: Phase::Down,
        });
        tree.input(Input::Pointer { x: x - 2.0, y });
        tree.input(Input::Pointer { x: x - 15.0, y });
        let snapshot = tree.snapshot(0);
        let fraction = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "row.switch")
            .unwrap()
            .switch_drag_fraction
            .unwrap();
        assert!(fraction > 0.5);
        assert!(matches!(
            tree.input(Input::PointerButton {
                x: x - 15.0,
                y,
                phase: Phase::Up
            }),
            Some(Command::ChangeBool { value: true, .. })
        ));

        tree.input(Input::PointerButton {
            x,
            y,
            phase: Phase::Down,
        });
        tree.input(Input::Pointer { x, y: y + 5.0 });
        assert!(!tree.is_dragging_switch());
        assert!(
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Up
            })
            .is_none()
        );
    }

    #[test]
    fn switch_release_velocity_uses_pointer_time() {
        use std::time::Duration;
        let mut tree = UiTree::default();
        tree.reconcile(AppSwitch::new("开关", false).view("switch"))
            .unwrap();
        tree.layout(Size::new(120.0, 48.0), |_, _, _| Size::new(40.0, 20.0))
            .unwrap();
        let button = |x, phase| Input::PointerButton { x, y: 24.0, phase };
        tree.input_at(button(50.0, Phase::Down), Duration::ZERO);
        tree.input_at(
            Input::Pointer { x: 52.0, y: 24.0 },
            Duration::from_millis(20),
        );
        tree.input_at(
            Input::Pointer { x: 54.0, y: 24.0 },
            Duration::from_millis(40),
        );
        assert!(tree.snapshot(0).nodes[0].switch_drag_fraction.unwrap() < 0.5);
        assert!(matches!(
            tree.input_at(button(54.0, Phase::Up), Duration::from_millis(40)),
            Some(Command::ChangeBool { value: true, .. })
        ));

        tree.input_at(button(50.0, Phase::Down), Duration::from_secs(1));
        tree.input_at(
            Input::Pointer { x: 52.0, y: 24.0 },
            Duration::from_millis(1300),
        );
        tree.input_at(
            Input::Pointer { x: 54.0, y: 24.0 },
            Duration::from_millis(1600),
        );
        assert!(
            tree.input_at(button(54.0, Phase::Up), Duration::from_millis(1600))
                .is_none()
        );
    }

    #[test]
    fn settings_switch_hover_covers_the_row() {
        use std::time::Duration;
        let mut tree = UiTree::default();
        tree.reconcile(AppSettingsTile::new("开关").switch_list_tile("row", false))
            .unwrap();
        tree.layout(Size::new(300.0, 52.0), |_, _, _| Size::new(40.0, 20.0))
            .unwrap();
        tree.input(Input::Pointer { x: 24.0, y: 26.0 });
        assert!(tree.has_animated_button_hover());
        tree.advance_animations(Duration::from_millis(50));
        let snapshot = tree.snapshot(0);
        let row = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "row.switch")
            .unwrap();
        assert_eq!(row.button_hover_progress, Some(1.0));
        tree.input(Input::PointerLeft);
        tree.advance_animations(Duration::from_millis(50));
        let snapshot = tree.snapshot(0);
        let row = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "row.switch")
            .unwrap();
        assert_eq!(row.button_hover_progress, Some(0.0));
    }

    #[test]
    fn settings_tiles_render_real_keyed_controls() {
        let view = settings_group(
            "settings.network",
            Some("网络"),
            vec![
                AppSettingsTile::new("Wi-Fi")
                    .subtitle("保持连接")
                    .icon(MaterialIcon::Check)
                    .switch("settings.wifi", true),
                AppSettingsTile::new("飞行模式").checkbox("settings.airplane", false),
                AppSettingsTile::new("同步间隔").slider("settings.sync", 0.5, 0.0, 1.0, 0.1),
                segmented_tile(
                    "settings.theme",
                    AppSettingsTile::new("主题"),
                    &[("system", "系统"), ("light", "浅色"), ("dark", "深色")],
                    "dark",
                ),
                tri_state_tile(
                    "settings.permission",
                    AppSettingsTile::new("权限"),
                    AppTriState::Inherit,
                ),
            ],
        );
        assert!(matches!(
            find(&view, "settings.wifi.switch").map(|view| &view.widget),
            Some(Widget::AppSwitch { checked: true, .. })
        ));
        assert!(matches!(
            find(&view, "settings.airplane.checkbox").map(|view| &view.widget),
            Some(Widget::Checkbox { checked: false, .. })
        ));
        assert!(find(&view, "settings.sync.slider").is_some());
        if TOUCH {
            assert!(matches!(view.widget, Widget::Surface { radius: 20., .. }));
        }
        let dark = find(&view, "settings.theme.dark").unwrap();
        assert_eq!(dark.semantic_selected, Some(true));
        assert_eq!(
            find(&view, "settings.theme.light")
                .unwrap()
                .semantic_selected,
            Some(false)
        );
        assert_eq!(
            find(&view, "settings.permission.inherit")
                .unwrap()
                .semantic_selected,
            Some(true)
        );
        let wifi = find(&view, "settings.wifi.switch").unwrap();
        assert_eq!(wifi.semantic_value.as_deref(), Some("保持连接"));
        assert!(find(wifi, "settings.wifi.icon").unwrap().semantics_excluded);
        if !TOUCH {
            assert_eq!(wifi.layout.min_height, 68.0);
            assert_eq!(
                find(&view, "settings.airplane").unwrap().layout.min_height,
                52.0
            );
            assert!(matches!(view.widget, Widget::Surface { radius: 12.0, .. }));
        }
        for command in [
            Command::Click {
                key: "settings.wifi2.open".into(),
            },
            Command::ChangeBool {
                key: "settings.airplane.checkbox".into(),
                value: false,
            },
            Command::ChangeNumber {
                key: "settings.sync.slider".into(),
                value: 0.3,
            },
        ] {
            assert_eq!(
                AppSettingsTileEvent::from_command("settings.wifi", &command),
                None
            );
        }
        assert!(matches!(
            dark.widget,
            Widget::Button {
                style: ButtonStyle::Tonal,
                ..
            }
        ));
        assert!(find(&view, "settings.permission.inherit").is_some());

        assert_eq!(
            AppSettingsTileEvent::from_command(
                "settings.wifi",
                &Command::ChangeBool {
                    key: "settings.wifi.switch".to_owned(),
                    value: false
                }
            ),
            Some(AppSettingsTileEvent::Toggle {
                key: "settings.wifi.switch".to_owned(),
                value: false
            })
        );
        assert_eq!(
            AppSettingsTileEvent::from_command(
                "settings.permission",
                &Command::Click {
                    key: "settings.permission.off".to_owned()
                }
            ),
            Some(AppSettingsTileEvent::TriState {
                key: "settings.permission".to_owned(),
                state: AppTriState::Off
            })
        );
        assert_eq!(
            AppSettingsTileEvent::from_command(
                "settings.theme",
                &Command::Click {
                    key: "settings.theme.dark".to_owned()
                }
            ),
            Some(AppSettingsTileEvent::Click {
                key: "settings.theme.dark".to_owned()
            })
        );
    }
}
