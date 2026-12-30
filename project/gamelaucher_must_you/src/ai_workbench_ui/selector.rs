use super::*;
use rustui::{
    core::{Snapshot, TextFormat},
    flutterdesign::controls::{
        AppAnchoredDropdown, AppDropdownItem, DropdownOutput, DropdownUiContent, DropdownUiOptions,
    },
    render::{Rect, Size, TextStyle},
};
const SELECTOR: &str = "ai-workbench-game-selector";

pub(super) struct GameSelector {
    menu: AppAnchoredDropdown<String>,
    trigger: Rect,
    viewport: Rect,
    ids: Vec<String>,
}

fn options<'a>(
    ids: &'a [String],
    trigger: Rect,
    viewport: Rect,
    reduce: bool,
) -> DropdownUiOptions<'a> {
    let mut options = DropdownUiOptions::new(SELECTOR, trigger, viewport);
    options.reduced_motion = reduce;
    options.item_ids = ids;
    options.text_format = Some(TextFormat {
        font_size: Some(if DESKTOP_LAYOUT { 13.0 } else { 14.0 }),
        line_height: Some(if DESKTOP_LAYOUT {
            18.0 / 13.0
        } else {
            20.0 / 14.0
        }),
        platform_even_leading: true,
        ..Default::default()
    });
    options
}

fn content() -> DropdownUiContent {
    DropdownUiContent {
        trigger_leading: Some(View::new(
            format!("{SELECTOR}/trigger-leading"),
            Widget::Icon {
                icon: MaterialIcon::SportsEsportsOutlined,
                size: 18.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )),
        ..Default::default()
    }
}
fn measure(theme: &Theme, font: &mut CpuRenderer, label: &str, mut style: TextStyle) -> Size {
    style.size = theme.text_dp(style.size);
    let metrics = font.measure_styled_text(label, style);
    Size::new(
        f64::from(metrics.width.ceil() + 1.0),
        f64::from(metrics.height),
    )
}

impl GameSelector {
    pub(super) fn new(state: &AppState, selected: Option<&GameEntry>) -> Self {
        let items = state
            .games
            .iter()
            .map(|g| AppDropdownItem::new(g.path.clone(), g.display_title()))
            .collect();
        let mut menu = AppAnchoredDropdown::new(items);
        menu.placeholder = "选择游戏".to_owned();
        menu.value = selected.map(|g| g.path.clone());
        let ids = (0..state.games.len())
            .map(|n| format!("game-{n}"))
            .collect();
        Self {
            menu,
            trigger: Rect::ZERO,
            viewport: Rect::ZERO,
            ids,
        }
    }

    pub(super) fn view(
        &mut self,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce: bool,
        enabled: bool,
    ) -> View {
        self.menu.enabled = enabled;
        let rect = Rect::new(0.0, 0.0, width.into(), 40.0);
        let opts = options(&self.ids, rect, self.viewport, reduce);
        let mut view = self
            .menu
            .trigger_view_styled(opts, &content(), &mut |s, style| {
                measure(theme, font, s, style)
            });
        view.layout.width = Some(width);
        view.layout.height = Some(40.0);
        view
    }

    pub(super) fn wrap(
        &mut self,
        host: View,
        w: f32,
        h: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce: bool,
    ) -> View {
        self.viewport = Rect::new(0.0, 0.0, w.into(), h.into());
        if !self.menu.overlay_visible() {
            return host;
        }
        let opts = options(&self.ids, self.trigger, self.viewport, reduce);
        let overlay = self
            .menu
            .overlay_view_styled(opts, &content(), &mut |s, style| {
                measure(theme, font, s, style)
            });
        match overlay {
            Some(layer) => View::group("ai-workbench-layers", [host, layer]).with_layout(Layout {
                width: Some(w),
                height: Some(h),
                gap: 0.0,
                ..Layout::default()
            }),
            None => host,
        }
    }
}

impl AiWorkbenchUi {
    pub fn sync_snapshot(&mut self, snapshot: &Snapshot) {
        self.quick.snapshot(snapshot);
        let Some(node) = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "ai-workbench-game-selector/trigger")
        else {
            return;
        };
        let b = node.bounds;
        let origin = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "ai-workbench")
            .map(|n| n.bounds)
            .unwrap_or_default();
        let (x, y) = (b.x - origin.x, b.y - origin.y);
        self.selector.trigger = Rect::new(
            x.into(),
            y.into(),
            (x + b.width).into(),
            (y + b.height).into(),
        );
    }

    pub fn advance(&mut self, elapsed: std::time::Duration, reduce: bool) -> (bool, bool) {
        let (config_changed, config_busy) = self.advance_config(elapsed, reduce);
        let menu = &mut self.selector.menu;
        let changed = menu.is_animating();
        if changed {
            menu.advance(elapsed.as_secs_f64(), reduce);
        }
        (changed || config_changed, menu.is_animating() || config_busy)
    }

    pub(super) fn handle_selector(
        &mut self,
        command: &Command,
        state: &AppState,
        reduce: bool,
    ) -> bool {
        let selector = &mut self.selector;
        if matches!(command, Command::Back) && selector.menu.is_open() {
            selector.menu.close(reduce);
            return true;
        }
        let opts = options(&selector.ids, selector.trigger, selector.viewport, reduce);
        let dispatch = selector.menu.handle_command(opts, command);
        if let Some(DropdownOutput::Selected(path)) = dispatch.output
            && let Some(game) = state.games.iter().find(|game| game.path == path)
        {
            match open_game(game) {
                Ok(workspace) => {
                    self.workspace = Some(workspace);
                    self.history.clear();
                    self.transcript.clear();
                    self.message = None;
                    self.confirm_apply_all = false;
                    selector.menu.value = Some(path);
                }
                Err(error) => self.set_message(true, error),
            }
        }
        dispatch.handled
    }
}
