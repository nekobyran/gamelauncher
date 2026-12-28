//! Gallery 的受控配色选择和独立模态树。
//!
//! 模态内容使用局部 UiTree 布局，绘制和命中经同一绝对坐标变换；
//! 只把模态树暴露给无障碍技术，关闭后由宿主恢复原焦点。

use std::{sync::LazyLock, time::Duration};

use ui_core::{
    Bounds, Command, Input, KeyInput, NodeId, Phase, Role, Size, Snapshot, UiError, UiTree, View,
    Widget,
};
use ui_flutterdesign::appearance::{
    AppAppearancePaletteSetting, AppearanceEffect, PALETTE_PRESETS, PaletteEditor, ScreenColorError,
};
use ui_flutterdesign::controls::{
    AppMaterialDialogRoute, AppSlider, DialogColors, DialogEvent, DialogPresentation,
    DialogSnapshot, SliderColors, SliderKey,
};
use ui_flutterdesign::theme::{
    AppAppearancePalette, AppAppearancePaletteSource, AppTheme, AppThemeOptions,
};
use ui_material3::Theme;
use ui_render::{Affine, Color, CpuRenderer, Point, Rect, Scene, Size as DrawSize, TextStyle};

// The semantic tree is serialized to JavaScript; keep IDs within its exact integer range.
const MODAL_ID_BIT: u64 = 1 << 48;

static PRESET_KEYS: LazyLock<[String; PALETTE_PRESETS.len()]> =
    LazyLock::new(|| PALETTE_PRESETS.map(|p| AppAppearancePaletteSetting::preset_key(p.argb)));

/// 在根 viewport 中定位局部内容；输入和语义均使用此变换的逆变换。
#[derive(Clone, Copy, Debug)]
pub struct AbsoluteOverlay {
    pub viewport: Rect,
    pub anchor: Rect,
    pub scale: f64,
    pub translate_y: f64,
}

impl AbsoluteOverlay {
    pub fn new(viewport: Rect, anchor: Rect, scale: f64, translate_y: f64) -> Self {
        Self {
            viewport,
            anchor,
            scale,
            translate_y,
        }
    }

    pub fn from_dialog(viewport: Rect, snapshot: DialogSnapshot) -> Self {
        Self::new(
            viewport,
            snapshot.body,
            snapshot.scale,
            snapshot.translate_y,
        )
    }

    pub fn content_bounds(&self) -> Rect {
        let center = self.anchor.center();
        Rect::new(
            center.x + (self.anchor.x0 - center.x) * self.scale,
            center.y + (self.anchor.y0 - center.y) * self.scale + self.translate_y,
            center.x + (self.anchor.x1 - center.x) * self.scale,
            center.y + (self.anchor.y1 - center.y) * self.scale + self.translate_y,
        )
    }

    pub fn local_point(&self, point: Point) -> Point {
        let center = self.anchor.center();
        Point::new(
            center.x + (point.x - center.x) / self.scale - self.anchor.x0,
            center.y + (point.y - center.y - self.translate_y) / self.scale - self.anchor.y0,
        )
    }

    pub fn screen_bounds(&self, local: Bounds) -> Bounds {
        let visible = self.content_bounds();
        Bounds::new(
            (visible.x0 + f64::from(local.x) * self.scale) as f32,
            (visible.y0 + f64::from(local.y) * self.scale) as f32,
            (f64::from(local.width) * self.scale) as f32,
            (f64::from(local.height) * self.scale) as f32,
        )
    }

    pub fn contains(&self, point: Point) -> bool {
        let area = self.content_bounds().intersect(self.viewport);
        point.x >= area.x0 && point.x < area.x1 && point.y >= area.y0 && point.y < area.y1
    }
}

#[derive(Default, Debug)]
pub struct AppearanceOutcome {
    pub palette: Option<AppAppearancePalette>,
    pub request_screen_color: bool,
    pub picker_error: Option<ScreenColorError>,
    pub restore_focus: Option<String>,
    pub redraw: bool,
}

pub enum ModalInput {
    Pass(Input),
    Consumed(AppearanceOutcome),
}

struct Modal {
    route: AppMaterialDialogRoute,
    tree: UiTree,
    snapshot: Option<Snapshot>,
    view: View,
    editor: PaletteEditor,
    placement: Option<AbsoluteOverlay>,
    restore_focus: Option<String>,
    closing: bool,
    animating: bool,
    needs_initial_focus: bool,
    sv_dragging: bool,
    slider_dragging: Option<&'static str>,
}

pub struct AppearanceController {
    setting: AppAppearancePaletteSetting,
    modal: Option<Modal>,
}

impl AppearanceController {
    pub fn new(palette: AppAppearancePalette, screen_picker_available: bool) -> Self {
        Self {
            setting: AppAppearancePaletteSetting::new(palette, screen_picker_available),
            modal: None,
        }
    }

    pub fn set_palette(&mut self, palette: AppAppearancePalette) {
        self.setting.set_palette(palette);
    }
    pub fn set_screen_picker_available(&mut self, available: bool) {
        self.setting.screen_picker_available = available;
    }
    pub fn selection_view(&self, width: f32) -> View {
        let mut view = self.setting.selection_view(width);
        if self.setting.palette().uses_system_color() {
            view.children.push(View::text(
                "appearance-system-fallback",
                "尚未读取系统强调色，当前使用备选主题色",
                12.0,
            ));
        }
        view
    }
    pub fn is_modal(&self) -> bool {
        self.modal.is_some()
    }
    pub fn is_picking(&self) -> bool {
        self.setting.picking
    }
    /// 触摸宿主用此状态让 SV 拖动优先于滚动手势。
    pub fn dragging_sv(&self) -> bool {
        self.modal
            .as_ref()
            .is_some_and(|modal| modal.sv_dragging || modal.slider_dragging.is_some())
    }

    /// 模态打开前传入背景树当前的焦点键，关闭结束后返回以供宿主恢复。
    pub fn selection_command(
        &mut self,
        command: &Command,
        presentation: DialogPresentation,
        reduced_motion: bool,
        previous_focus: Option<String>,
    ) -> AppearanceOutcome {
        if self.modal.is_some() {
            return AppearanceOutcome::default();
        }
        let effect = self.setting.handle(command);
        let mut outcome = effect_outcome(effect);
        if let (Some(editor), Some(view)) =
            (self.setting.editor.clone(), self.setting.editor_view())
        {
            self.modal = Some(Modal {
                route: AppMaterialDialogRoute::new(presentation, reduced_motion),
                tree: UiTree::default(),
                snapshot: None,
                view: arranged_editor(view, &editor, f32::INFINITY),
                editor,
                placement: None,
                restore_focus: previous_focus,
                closing: false,
                animating: !reduced_motion,
                needs_initial_focus: true,
                sv_dragging: false,
                slider_dragging: None,
            });
            outcome.redraw = true;
        }
        outcome
    }

    pub fn screen_color_result(
        &mut self,
        result: Result<Option<u32>, ScreenColorError>,
    ) -> AppearanceOutcome {
        let effect = self.setting.screen_color_result(result);
        let mut outcome = effect_outcome(effect);
        outcome.redraw = true;
        outcome
    }

    /// 在每次绘制及输入之前同步局部布局。
    pub fn layout(
        &mut self,
        viewport: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> Result<(), UiError> {
        let Some(modal) = self.modal.as_mut() else {
            return Ok(());
        };
        let viewport_rect = Rect::new(
            0.0,
            0.0,
            f64::from(viewport.width),
            f64::from(viewport.height),
        );
        let Some(dialog) =
            modal
                .route
                .snapshot(viewport_rect, DrawSize::new(428.0, 620.0), (0.0, 0.0), 0.0)
        else {
            return Ok(());
        };
        let placement = AbsoluteOverlay::from_dialog(viewport_rect, dialog);
        let local = Size::new(
            dialog.body.width().max(0.0) as f32,
            dialog.body.height().max(0.0) as f32,
        );
        if !modal.closing {
            if let Some(editor) = self.setting.editor.as_mut() {
                let desktop = theme.config.density != ui_material3::Density::Reference;
                for slider in [
                    &mut editor.hue_slider,
                    &mut editor.saturation_slider,
                    &mut editor.value_slider,
                ] {
                    slider.configure_flutter_design(desktop, theme.config.text_scale);
                }
            }
            if let (Some(editor), Some(view)) =
                (self.setting.editor.clone(), self.setting.editor_view())
            {
                modal.view = arranged_editor(view, &editor, local.height);
                modal.editor = editor;
            }
        }
        modal.tree.reconcile(modal.view.clone())?;
        modal
            .tree
            .layout_styled(local, |text, size, width, format| {
                ui_material3::measure_styled(font, theme, text, size, width, format)
            })?;
        if modal.needs_initial_focus {
            modal.tree.focus(AppAppearancePaletteSetting::SV_KEY)?;
            modal.needs_initial_focus = false;
        }
        modal.snapshot = Some(modal.tree.snapshot(0));
        modal.placement = Some(placement);
        Ok(())
    }

    /// 前景模态打开时始终消费输入，不向背景传播。
    pub fn input(
        &mut self,
        input: Input,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> ModalInput {
        let Some(modal) = self.modal.as_mut() else {
            return ModalInput::Pass(input);
        };
        if modal.closing {
            return ModalInput::Consumed(AppearanceOutcome::default());
        }
        if matches!(
            input,
            Input::Key {
                key: KeyInput::Escape,
                ..
            }
        ) {
            return ModalInput::Consumed(self.cancel_modal(reduced_motion));
        }
        let Some(placement) = modal.placement else {
            return ModalInput::Consumed(AppearanceOutcome::default());
        };
        let sv_bounds = modal
            .snapshot
            .as_ref()
            .and_then(|tree| {
                tree.nodes
                    .iter()
                    .find(|node| node.key == AppAppearancePaletteSetting::SV_KEY)
            })
            .map(|node| (node.bounds, node.clip));
        let sliders = modal
            .snapshot
            .as_ref()
            .map(|tree| {
                tree.nodes
                    .iter()
                    .filter_map(|node| {
                        slider_key(&node.key).map(|key| (key, node.bounds, node.clip))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        if let Input::PointerButton {
            x,
            y,
            phase: Phase::Down,
        } = input
        {
            let point = Point::new(f64::from(x), f64::from(y));
            if !placement.contains(point) {
                return ModalInput::Consumed(self.cancel_modal(reduced_motion));
            }
            let local = placement.local_point(point);
            if let Some((bounds, clip)) = sv_bounds {
                if bounds.contains(local.x as f32, local.y as f32)
                    && clip.contains(local.x as f32, local.y as f32)
                {
                    if modal
                        .tree
                        .focus(AppAppearancePaletteSetting::SV_KEY)
                        .is_ok()
                    {
                        modal.sv_dragging = true;
                        if let Some(editor) = self.setting.editor.as_mut() {
                            editor.set_sv_from_point(ui_material3::rect(bounds), local);
                        }
                        return ModalInput::Consumed(AppearanceOutcome {
                            redraw: true,
                            ..Default::default()
                        });
                    }
                }
            }
            if let Some((key, bounds, _)) = sliders.iter().copied().find(|(_, bounds, clip)| {
                bounds.contains(local.x as f32, local.y as f32)
                    && clip.contains(local.x as f32, local.y as f32)
            }) {
                if let Some(editor) = self.setting.editor.as_mut() {
                    modal
                        .tree
                        .focus(key)
                        .expect("slider from active modal snapshot");
                    let changed = slider(editor, key)
                        .pointer_down(local.x, local.y, ui_material3::rect(bounds))
                        .changed;
                    if let Some(value) = changed {
                        set_slider(editor, key, value);
                    }
                    modal.slider_dragging = Some(key);
                    return ModalInput::Consumed(AppearanceOutcome {
                        redraw: true,
                        ..Default::default()
                    });
                }
            }
        }
        if modal.sv_dragging {
            let point = match input {
                Input::Pointer { x, y }
                | Input::PointerButton {
                    x,
                    y,
                    phase: Phase::Up,
                } => Some(Point::new(f64::from(x), f64::from(y))),
                Input::PointerCancel | Input::PointerLeft => {
                    modal.sv_dragging = false;
                    None
                }
                _ => None,
            };
            if let (Some(point), Some((bounds, _)), Some(editor)) =
                (point, sv_bounds, self.setting.editor.as_mut())
            {
                editor.set_sv_from_point(ui_material3::rect(bounds), placement.local_point(point));
                if matches!(
                    input,
                    Input::PointerButton {
                        phase: Phase::Up,
                        ..
                    }
                ) {
                    modal.sv_dragging = false;
                }
                return ModalInput::Consumed(AppearanceOutcome {
                    redraw: true,
                    ..Default::default()
                });
            }
        }

        if let Some(key) = modal.slider_dragging {
            let point = match input {
                Input::Pointer { x, y }
                | Input::PointerButton {
                    x,
                    y,
                    phase: Phase::Up,
                } => Some(placement.local_point(Point::new(f64::from(x), f64::from(y)))),
                _ => None,
            };
            if let Some(editor) = self.setting.editor.as_mut() {
                if let (Some(point), Some((_, bounds, _))) =
                    (point, sliders.iter().find(|(item, _, _)| *item == key))
                {
                    let changed = slider(editor, key)
                        .pointer_move(point.x, ui_material3::rect(*bounds))
                        .changed;
                    if let Some(value) = changed {
                        set_slider(editor, key, value);
                    }
                }
                if matches!(
                    input,
                    Input::PointerButton {
                        phase: Phase::Up,
                        ..
                    } | Input::PointerCancel
                        | Input::PointerLeft
                ) {
                    slider(editor, key).pointer_up();
                    modal.slider_dragging = None;
                }
            }
            if point.is_some() || matches!(input, Input::PointerCancel | Input::PointerLeft) {
                return ModalInput::Consumed(AppearanceOutcome {
                    redraw: true,
                    ..Default::default()
                });
            }
        }

        let sv_focused = modal.snapshot.as_ref().is_some_and(|tree| {
            tree.nodes
                .iter()
                .any(|node| node.key == AppAppearancePaletteSetting::SV_KEY && node.focused)
        });
        if sv_focused {
            if let Input::Key { key, .. } = input {
                if let Some(editor) = self.setting.editor.as_mut() {
                    match key {
                        KeyInput::Left => {
                            editor.set_saturation(editor.hsv.saturation * 100.0 - 1.0)
                        }
                        KeyInput::Right => {
                            editor.set_saturation(editor.hsv.saturation * 100.0 + 1.0)
                        }
                        KeyInput::Up => editor.set_value(editor.hsv.value * 100.0 + 1.0),
                        KeyInput::Down => editor.set_value(editor.hsv.value * 100.0 - 1.0),
                        _ => return self.input_tree(input, placement, reduced_motion, clipboard),
                    }
                    return ModalInput::Consumed(AppearanceOutcome {
                        redraw: true,
                        ..Default::default()
                    });
                }
            }
        }
        let focused_slider = modal.snapshot.as_ref().and_then(|tree| {
            tree.nodes
                .iter()
                .find(|node| node.focused)
                .and_then(|node| slider_key(&node.key))
        });
        if let (Some(name), Input::Key { key, .. }) = (focused_slider, &input) {
            let direction = match key {
                KeyInput::Left => Some(SliderKey::Left),
                KeyInput::Right => Some(SliderKey::Right),
                KeyInput::Up => Some(SliderKey::Up),
                KeyInput::Down => Some(SliderKey::Down),
                KeyInput::Home => Some(SliderKey::Home),
                KeyInput::End => Some(SliderKey::End),
                _ => None,
            };
            if let (Some(direction), Some(editor)) = (direction, self.setting.editor.as_mut()) {
                if let Some(value) = slider(editor, name).key(direction) {
                    set_slider(editor, name, value);
                }
                return ModalInput::Consumed(AppearanceOutcome {
                    redraw: true,
                    ..Default::default()
                });
            }
        }
        self.input_tree(input, placement, reduced_motion, clipboard)
    }

    fn input_tree(
        &mut self,
        input: Input,
        placement: AbsoluteOverlay,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> ModalInput {
        let mapped = local_input(input, placement);
        let command = self
            .modal
            .as_mut()
            .and_then(|modal| modal.tree.input(mapped));
        let mut outcome = self.modal_command(command, reduced_motion, clipboard);
        outcome.redraw = true;
        ModalInput::Consumed(outcome)
    }

    fn modal_command(
        &mut self,
        command: Option<Command>,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> AppearanceOutcome {
        let Some(command) = command else {
            return AppearanceOutcome::default();
        };
        match command {
            Command::Back => self.cancel_modal(reduced_motion),
            Command::Copy { text } => {
                *clipboard = text;
                AppearanceOutcome::default()
            }
            Command::Cut { key, text, value } => {
                *clipboard = text;
                self.apply_modal_command(&Command::ChangeText { key, value }, reduced_motion)
            }
            Command::Paste => {
                let paste = self
                    .modal
                    .as_mut()
                    .and_then(|modal| modal.tree.input(Input::Text(clipboard.clone())));
                self.modal_command(paste, reduced_motion, clipboard)
            }
            other => self.apply_modal_command(&other, reduced_motion),
        }
    }

    /// 接收无障碍适配器生成的直接设置值等命令；模态关闭时返回 None。
    pub fn command(
        &mut self,
        command: Command,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> Option<AppearanceOutcome> {
        let modal = self.modal.as_ref()?;
        if modal.closing {
            return Some(AppearanceOutcome::default());
        }
        Some(self.modal_command(Some(command), reduced_motion, clipboard))
    }

    fn apply_modal_command(
        &mut self,
        command: &Command,
        reduced_motion: bool,
    ) -> AppearanceOutcome {
        let effect = self.setting.handle(command);
        let mut outcome = effect_outcome(effect);
        if self.setting.editor.is_none() {
            outcome.restore_focus = self.begin_dismiss(reduced_motion);
        }
        outcome.redraw = true;
        outcome
    }

    fn cancel_modal(&mut self, reduced_motion: bool) -> AppearanceOutcome {
        self.apply_modal_command(
            &Command::Click {
                key: AppAppearancePaletteSetting::CANCEL_KEY.into(),
            },
            reduced_motion,
        )
    }

    fn begin_dismiss(&mut self, reduced_motion: bool) -> Option<String> {
        let modal = self.modal.as_mut()?;
        modal.closing = true;
        modal.animating = !reduced_motion;
        if modal.route.dismiss(reduced_motion) == Some(DialogEvent::Dismissed) {
            return self.modal.take().and_then(|modal| modal.restore_focus);
        }
        None
    }

    /// 模态路由仅在开合期间请求下一帧，减少动态效果时立即完成。
    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) -> AppearanceOutcome {
        let Some(modal) = self.modal.as_mut() else {
            return AppearanceOutcome::default();
        };
        modal.tree.advance_animations(if reduced_motion {
            Duration::ZERO
        } else {
            elapsed
        });
        match modal.route.advance(elapsed.as_secs_f64(), reduced_motion) {
            Some(DialogEvent::Opened) => modal.animating = false,
            Some(DialogEvent::Dismissed) => {
                let restore_focus = self.modal.take().and_then(|modal| modal.restore_focus);
                return AppearanceOutcome {
                    restore_focus,
                    redraw: true,
                    ..Default::default()
                };
            }
            None => (),
        }
        AppearanceOutcome {
            redraw: modal.animating,
            ..Default::default()
        }
    }

    pub fn needs_frame(&self) -> bool {
        self.modal.as_ref().is_some_and(|modal| modal.animating) || self.setting.picking
    }

    /// `paint_widgets` 直接写入当前路由的变换和裁剪，避免覆盖背景。
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        viewport: Size,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> Result<(), UiError> {
        self.layout(viewport, theme, font)?;
        let Some(modal) = self.modal.as_ref() else {
            return Ok(());
        };
        let Some(snapshot) = modal.snapshot.as_ref() else {
            return Ok(());
        };
        let viewport = Rect::new(
            0.0,
            0.0,
            f64::from(viewport.width),
            f64::from(viewport.height),
        );
        let app_theme = AppTheme::create(
            AppThemeOptions {
                dark: theme.config.dark,
                ..AppThemeOptions::default()
            },
            |role| theme.color(role),
        );
        let colors = DialogColors {
            surface: app_theme.surfaces.overlay_surface,
            barrier: Color::rgba(0, 0, 0, 100),
            shadow: theme.from_scheme(|scheme| scheme.shadow),
        };
        modal.route.paint(
            scene,
            viewport,
            DrawSize::new(428.0, 620.0),
            (0.0, 0.0),
            0.0,
            colors,
            |scene, body| {
                scene.push_transform(Affine::translate((body.x0, body.y0)));
                ui_material3::paint_widgets(
                    scene,
                    &snapshot.nodes,
                    theme,
                    font,
                    |scene, node, theme, font| {
                        paint_editor_widget(scene, node, &node.key, &modal.editor, theme, font)
                    },
                );
                scene.pop_transform();
            },
        );
        Ok(())
    }

    pub fn paint_selection_swatches(&self, scene: &mut Scene, snapshot: &Snapshot) {
        for (key, preset) in PRESET_KEYS.iter().zip(PALETTE_PRESETS) {
            if let Some(node) = snapshot.nodes.iter().find(|node| node.key == *key) {
                let bounds = ui_material3::rect(node.bounds);
                scene.push_clip(ui_material3::rect(node.clip));
                AppAppearancePaletteSetting::paint_preset_swatch(scene, bounds, preset);
                scene.pop_clip();
            }
        }
    }

    /// 模态打开时只保留背景根节点和模态子树，屏幕阅读器不会访问背景控件。
    pub fn semantic_snapshot(&self, mut background: Snapshot) -> Snapshot {
        let Some(modal) = self.modal.as_ref() else {
            let palette = self.setting.palette();
            for node in &mut background.nodes {
                let Widget::Button { label, .. } = &mut node.widget else {
                    continue;
                };
                let selected = if node.key == AppAppearancePaletteSetting::SYSTEM_KEY {
                    palette.source == AppAppearancePaletteSource::System
                } else if node.key == AppAppearancePaletteSetting::CUSTOM_KEY {
                    palette.source == AppAppearancePaletteSource::Custom
                } else if let Some(i) = PRESET_KEYS.iter().position(|key| node.key == *key) {
                    palette.source == AppAppearancePaletteSource::Preset
                        && palette.preset_color == PALETTE_PRESETS[i].argb
                } else {
                    continue;
                };
                node.widget = Widget::Radio {
                    label: std::mem::take(label),
                    selected,
                };
                node.role = Role::Radio;
            }
            return background;
        };
        let (Some(snapshot), Some(placement), Some(root)) = (
            &modal.snapshot,
            modal.placement,
            background.nodes.first_mut(),
        ) else {
            return background;
        };
        root.focused = false;
        let root_id = root.id;
        background.nodes.truncate(1);
        let viewport = Bounds::new(
            0.0,
            0.0,
            background.viewport.width,
            background.viewport.height,
        );
        background
            .nodes
            .extend(snapshot.nodes.iter().cloned().map(|mut node| {
                node.id = NodeId(node.id.0 | MODAL_ID_BIT);
                node.parent = Some(
                    node.parent
                        .map_or(root_id, |id| NodeId(id.0 | MODAL_ID_BIT)),
                );
                node.bounds = placement.screen_bounds(node.bounds);
                node.clip = placement.screen_bounds(node.clip).intersection(viewport);
                node
            }));
        background
    }

    pub fn focus(&mut self, key: &str) -> Result<(), UiError> {
        self.modal
            .as_mut()
            .ok_or_else(|| UiError::InactiveNode(key.into()))?
            .tree
            .focus(key)
    }

    pub fn click(
        &mut self,
        key: &str,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> Result<AppearanceOutcome, UiError> {
        let modal = self
            .modal
            .as_mut()
            .ok_or_else(|| UiError::InactiveNode(key.into()))?;
        let command = modal.tree.action_click(key)?;
        Ok(self.modal_command(command, reduced_motion, clipboard))
    }

    pub fn type_text(
        &mut self,
        key: &str,
        text: &str,
        reduced_motion: bool,
        clipboard: &mut String,
    ) -> Result<AppearanceOutcome, UiError> {
        let modal = self
            .modal
            .as_mut()
            .ok_or_else(|| UiError::InactiveNode(key.into()))?;
        let command = modal.tree.action_text(key, text)?;
        Ok(self.modal_command(command, reduced_motion, clipboard))
    }

    pub fn scroll(&mut self, key: &str, delta: f32) -> Result<(), UiError> {
        self.modal
            .as_mut()
            .ok_or_else(|| UiError::InactiveNode(key.into()))?
            .tree
            .scroll_node(key, delta)
    }
}

fn effect_outcome(effect: Option<AppearanceEffect>) -> AppearanceOutcome {
    match effect {
        Some(AppearanceEffect::Changed(palette)) => AppearanceOutcome {
            palette: Some(palette),
            redraw: true,
            ..Default::default()
        },
        Some(AppearanceEffect::RequestScreenColor) => AppearanceOutcome {
            request_screen_color: true,
            redraw: true,
            ..Default::default()
        },
        Some(AppearanceEffect::PickerFailed(error)) => AppearanceOutcome {
            picker_error: Some(error),
            redraw: true,
            ..Default::default()
        },
        None => AppearanceOutcome::default(),
    }
}

fn slider_key(key: &str) -> Option<&'static str> {
    match key {
        AppAppearancePaletteSetting::HUE_KEY => Some(AppAppearancePaletteSetting::HUE_KEY),
        AppAppearancePaletteSetting::SATURATION_KEY => {
            Some(AppAppearancePaletteSetting::SATURATION_KEY)
        }
        AppAppearancePaletteSetting::VALUE_KEY => Some(AppAppearancePaletteSetting::VALUE_KEY),
        _ => None,
    }
}

fn slider<'a>(editor: &'a mut PaletteEditor, key: &str) -> &'a mut AppSlider {
    match key {
        AppAppearancePaletteSetting::HUE_KEY => &mut editor.hue_slider,
        AppAppearancePaletteSetting::SATURATION_KEY => &mut editor.saturation_slider,
        AppAppearancePaletteSetting::VALUE_KEY => &mut editor.value_slider,
        _ => unreachable!("validated slider key"),
    }
}

fn set_slider(editor: &mut PaletteEditor, key: &str, value: f64) {
    match key {
        AppAppearancePaletteSetting::HUE_KEY => editor.set_hue(value),
        AppAppearancePaletteSetting::SATURATION_KEY => editor.set_saturation(value),
        AppAppearancePaletteSetting::VALUE_KEY => editor.set_value(value),
        _ => unreachable!("validated slider key"),
    }
}

fn local_input(input: Input, placement: AbsoluteOverlay) -> Input {
    let local = |x: f32, y: f32| placement.local_point(Point::new(f64::from(x), f64::from(y)));
    match input {
        Input::Pointer { x, y } => {
            let point = local(x, y);
            Input::Pointer {
                x: point.x as f32,
                y: point.y as f32,
            }
        }
        Input::PointerButton { x, y, phase } => {
            let point = local(x, y);
            Input::PointerButton {
                x: point.x as f32,
                y: point.y as f32,
                phase,
            }
        }
        Input::Scroll { x, y, delta } => {
            let point = local(x, y);
            Input::Scroll {
                x: point.x as f32,
                y: point.y as f32,
                delta: delta / placement.scale as f32,
            }
        }
        other => other,
    }
}

pub(crate) fn paint_editor_widget(
    scene: &mut Scene,
    node: &ui_core::NodeSnapshot,
    key: &str,
    editor: &PaletteEditor,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> bool {
    if key == AppAppearancePaletteSetting::SV_KEY {
        editor.paint_sv_field(scene, ui_material3::rect(node.bounds));
        if node.focused {
            scene.stroke_rect(
                ui_material3::rect(node.bounds).inset(-1.0),
                8.0,
                theme.from_scheme(|scheme| scheme.primary),
                2.0,
            );
        }
        return true;
    }
    let slider = match key {
        AppAppearancePaletteSetting::HUE_KEY => Some(&editor.hue_slider),
        AppAppearancePaletteSetting::SATURATION_KEY => Some(&editor.saturation_slider),
        AppAppearancePaletteSetting::VALUE_KEY => Some(&editor.value_slider),
        _ => None,
    };
    if let Some(slider) = slider {
        let mut slider = slider.clone();
        slider.focused = node.focused;
        let colors = SliderColors {
            active: theme.from_scheme(|scheme| scheme.primary),
            inactive: theme.from_scheme(|scheme| scheme.surface_container_highest),
            outline: theme.from_scheme(|scheme| scheme.outline),
            thumb: theme.from_scheme(|scheme| scheme.on_primary),
            thumb_text: theme.from_scheme(|scheme| scheme.primary),
            tick: theme
                .from_scheme(|scheme| scheme.on_primary)
                .with_alpha(0.62),
            overlay: theme.from_scheme(|scheme| scheme.primary),
        };
        let display = slider.semantics_value();
        let mut measure = |text: &str, style: TextStyle| {
            let metrics = font.measure_styled_text(text, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        slider.paint(
            scene,
            ui_material3::rect(node.bounds),
            &colors,
            Some(&display),
            theme.config.text_scale,
            &mut measure,
        );
        return true;
    }
    false
}

pub(crate) fn arranged_editor(mut view: View, editor: &PaletteEditor, height: f32) -> View {
    // Leave room for a full text field when the soft keyboard limits the dialog.
    // The actions scroll with the content when a fixed footer would hide the field.
    let scroll_actions = height < 2.0 * view.layout.padding + view.layout.gap + 40.0 + 56.0;
    if scroll_actions {
        view.layout.padding = view.layout.padding.min(8.0);
    }
    view.widget = Widget::Dialog {
        title: "自定义配色".into(),
    };
    view.layout.max_width = None;
    if let Some(scroll) = view.children.first_mut() {
        let actions = scroll.children.pop();
        scroll.layout.grow = 1.0;
        let mut content = Vec::new();
        for mut child in std::mem::take(&mut scroll.children) {
            if child.key == "appearance-editor-title" {
                if let Widget::Text { heading, .. } = &mut child.widget {
                    *heading = true;
                }
            }
            if child.key == AppAppearancePaletteSetting::SV_KEY {
                if let Widget::Button { label, .. } = &mut child.widget {
                    *label = format!(
                        "饱和度 {:.0}%，明度 {:.0}%，使用方向键调整",
                        editor.hsv.saturation * 100.0,
                        editor.hsv.value * 100.0
                    );
                }
            }
            let label = match child.key.as_str() {
                AppAppearancePaletteSetting::HUE_KEY => Some(("appearance-hue-label", "色相")),
                AppAppearancePaletteSetting::SATURATION_KEY => {
                    Some(("appearance-saturation-label", "饱和度"))
                }
                AppAppearancePaletteSetting::VALUE_KEY => Some(("appearance-value-label", "明度")),
                _ => None,
            };
            if let Some((key, text)) = label {
                content.push(View::text(key, text, 14.0));
                child.layout.height = Some(48.0);
                if let Widget::Slider { step, .. } = &mut child.widget {
                    *step = 0.0;
                }
            }
            if child.key == AppAppearancePaletteSetting::HEX_KEY {
                child.layout.grow = 1.0;
                let [a, r, g, b] = editor.hsv.to_argb().to_be_bytes();
                let preview = View::new(
                    "appearance-hex-preview",
                    Widget::Surface {
                        color: ui_core::ColorRole::Primary,
                        radius: 14.0,
                    },
                )
                .with_surface_color([r, g, b, a])
                .with_layout(ui_core::Layout {
                    width: Some(28.0),
                    height: Some(28.0),
                    ..Default::default()
                })
                .with_semantics_excluded();
                child = View::group("appearance-hex-row", [preview, child]).with_layout(
                    ui_core::Layout {
                        direction: ui_core::Direction::Row,
                        gap: 12.0,
                        ..Default::default()
                    },
                );
            }
            content.push(child);
        }
        scroll.children = content;
        if scroll_actions {
            scroll.children.extend(actions);
        } else if let Some(actions) = actions {
            view.children.push(actions);
        }
    }
    view
}
