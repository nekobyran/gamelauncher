use super::*;
use crate::settings_ui::SettingsCategoryInput;
use rustui::{
    core::{Bounds, Input, Snapshot},
    flutterdesign::feedback::AppScrollZone,
};

const KEY: &str = "runtime-source-selector-scroll";

use crate::game_launcher_layout::HorizontalDrag;

pub(super) struct SourceSelector {
    zone: AppScrollZone,
    geometry: Option<(RuntimeComponentSource, f32, f32)>,
    bounds: Bounds,
    drag: HorizontalDrag,
    pub(super) animating: bool,
}

impl SourceSelector {
    pub(super) fn new() -> Self {
        let mut zone = AppScrollZone::new([]);
        zone.gap = 0.0;
        zone.label = "下载来源".into();
        zone.previous_label = "向前滚动来源".into();
        zone.next_label = "向后滚动来源".into();
        Self {
            zone,
            geometry: None,
            bounds: Bounds::default(),
            drag: Default::default(),
            animating: false,
        }
    }

    pub(super) fn command(&mut self, command: &Command, reduce_motion: bool) -> bool {
        if matches!(command, Command::Click { key } if key.starts_with("runtime-source.")) {
            self.geometry = None;
        }
        if self.zone.command(KEY, command, reduce_motion) {
            self.animating = !reduce_motion;
            return true;
        }
        false
    }

    pub(super) fn advance(&mut self, elapsed: Duration, reduce_motion: bool) {
        if self.animating {
            self.animating = self.zone.advance(elapsed, reduce_motion);
        }
    }

    pub(super) fn view(
        &mut self,
        selected: RuntimeComponentSource,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let options = [
            ("project", "项目改版（默认）"),
            ("official", "官方仓库"),
            ("custom", "自定义"),
        ];
        let index = match selected {
            RuntimeComponentSource::Project => 0,
            RuntimeComponentSource::Official => 1,
            RuntimeComponentSource::Custom => 2,
        };
        let selected_key = options[index].0;
        let group = segmented("runtime-source", &options, selected_key, &[]);
        // Equal segments reserve the check icon, its gap and both horizontal insets.
        let cell = options
            .iter()
            .zip(&group.children)
            .map(|((_, label), button)| {
                let size = if DESKTOP_LAYOUT { 13.0 } else { 14.0 };
                let label_width =
                    measure_styled(font, theme, label, size, None, button.text_format).width;
                label_width.ceil() + 18.0 + 4.0 + 32.0
            })
            .fold(64.0_f32, f32::max);
        let height = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let size = Size::new(width, height);
        self.zone.children = group
            .children
            .into_iter()
            .map(|mut button| {
                button.layout.grid_cell = None;
                (button, Size::new(cell, height))
            })
            .collect();
        self.zone.layout(size);
        let geometry = (selected, width, cell);
        if self.geometry != Some(geometry) {
            self.geometry = Some(geometry);
            let start = index as f32 * cell;
            let end = start + cell;
            let left = self.zone.position();
            let viewport = self.zone.viewport();
            self.zone.jump_to(if start < left || cell > viewport {
                start
            } else if end > left + viewport {
                end - viewport
            } else {
                left
            });
            self.animating = false;
        }
        self.zone.view(KEY, size).with_hard_clip_rect()
    }
}

impl RuntimeComponentsUi {
    pub fn sync_source_snapshot(&mut self, snapshot: &Snapshot) {
        let selector = &mut self.source_selector;
        selector.bounds = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "runtime-source-selector-scroll.viewport")
            .map(|node| node.bounds.intersection(node.clip))
            .unwrap_or_default();
    }

    pub fn intercept_source_input(&mut self, input: &Input) -> SettingsCategoryInput {
        if self.import_picker.is_some() {
            self.source_selector.drag = HorizontalDrag::default();
            return if self.picker_key(input) {
                SettingsCategoryInput::Rebuild
            } else {
                SettingsCategoryInput::Pass
            };
        }
        if self.has_dialog() {
            self.source_selector.drag = HorizontalDrag::default();
            return SettingsCategoryInput::Pass;
        }
        let selector = &mut self.source_selector;
        let result = selector
            .drag
            .intercept(input, selector.bounds, &mut selector.zone);
        if !matches!(result, SettingsCategoryInput::Pass) {
            selector.animating = false;
        }
        result
    }
}
