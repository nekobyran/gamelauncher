//! Full-window demonstrations of the shared sidebar components.
use std::time::Duration;
use ui_core::{
    ButtonStyle, ColorRole, Command, Direction, Input, Layout, Phase, Size, UiTree, View, Widget,
};
use ui_flutterdesign::sidebar::{
    AppSidebarLayout, AppSidebarMasterDetailEvent, AppSidebarMasterDetailLayout,
    AppSidebarPresentation,
};

const OPEN_SHELL: &str = "sidebar.demo.open-shell";
const OPEN_CONTEXT: &str = "sidebar.demo.open-context";
const BACK: &str = "sidebar.demo.back";
const CONTEXT_BACK: &str = "sidebar.demo.context-back";
const TOGGLE: &str = "sidebar.demo.toggle";
const RESIZE: &str = "app-sidebar-master-detail-resize";
const ITEM_PREFIX: &str = "sidebar.demo.item.";
const LABELS: [&str; 3] = ["Remote", "Installed", "More"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Shell,
    Context,
}

pub(super) struct SidebarPreview {
    page: Option<Page>,
    shell: AppSidebarLayout,
    context: AppSidebarMasterDetailLayout,
    selected: usize,
    resize_x: Option<f32>,
}

impl Default for SidebarPreview {
    fn default() -> Self {
        let mut context = AppSidebarMasterDetailLayout::new(false, true, false);
        context.resizable = true;
        Self {
            page: None,
            shell: AppSidebarLayout::new(true, false),
            context,
            selected: 0,
            resize_x: None,
        }
    }
}

impl SidebarPreview {
    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    pub fn launcher_key(&self) -> Option<&'static str> {
        match self.page {
            Some(Page::Shell) => Some(OPEN_SHELL),
            Some(Page::Context) => Some(OPEN_CONTEXT),
            None => None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.resize_x.is_some()
    }

    pub fn dismiss(&mut self) {
        self.close();
    }

    pub fn entry(&self) -> View {
        View::group(
            "sidebar.demo.entry",
            [
                View::button(OPEN_SHELL, "Open sidebar layout", ButtonStyle::Tonal),
                View::button(OPEN_CONTEXT, "Open sidebar context", ButtonStyle::Tonal),
            ],
        )
        .with_layout(Layout {
            gap: 8.0,
            ..Layout::default()
        })
    }

    pub fn view(&self, viewport: Size, desktop: bool) -> Option<View> {
        let width = f64::from(viewport.width);
        let height = f64::from(viewport.height);
        let sidebar = self.sidebar();
        let detail = self.detail(desktop, width, height);
        Some(match self.page? {
            Page::Shell => self.shell.view(
                self.header("Sidebar layout", self.shell.expanded()),
                sidebar,
                detail,
                width,
                width,
                height,
                desktop,
                Some(48.0),
            ),
            Page::Context => self
                .context
                .view(sidebar, detail, width, width, height, desktop),
        })
    }

    fn header(&self, title: &str, expanded: bool) -> View {
        View::group(
            "sidebar.demo.header",
            [
                View::button(BACK, "Back", ButtonStyle::Text).with_layout(Layout {
                    width: Some(76.0),
                    height: Some(48.0),
                    ..Layout::default()
                }),
                View::text("sidebar.demo.title", title, 18.0).with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
                View::button(
                    TOGGLE,
                    if expanded {
                        "Close sidebar"
                    } else {
                        "Open sidebar"
                    },
                    ButtonStyle::Text,
                )
                .with_layout(Layout {
                    width: Some(136.0),
                    height: Some(48.0),
                    ..Layout::default()
                })
                .with_semantic_expanded(expanded),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(48.0),
            gap: 4.0,
            ..Layout::default()
        })
    }

    fn sidebar(&self) -> View {
        let mut children = Vec::new();
        if self.page == Some(Page::Context) {
            children.push(View::button(CONTEXT_BACK, "Back", ButtonStyle::Text));
        }
        children.push(View::text("sidebar.demo.context-title", "Projects", 16.0));
        children.extend(LABELS.iter().enumerate().map(|(index, label)| {
            View::button(
                format!("{ITEM_PREFIX}{index}"),
                *label,
                if index == self.selected {
                    ButtonStyle::Tonal
                } else {
                    ButtonStyle::Text
                },
            )
            .with_semantic_selected(index == self.selected)
        }));
        View::group("sidebar.demo.context", children).with_layout(Layout {
            padding: 12.0,
            gap: 8.0,
            ..Layout::default()
        })
    }

    fn detail(&self, desktop: bool, width: f64, height: f64) -> View {
        let is_context = self.page == Some(Page::Context);
        let expanded = if is_context {
            match self
                .context
                .geometry(width, width, height, desktop)
                .presentation
            {
                AppSidebarPresentation::Wide => self.context.wide_sidebar_expanded(),
                AppSidebarPresentation::Compact => self.context.compact_sidebar_open(),
            }
        } else {
            self.shell.expanded()
        };
        let mut children = Vec::new();
        if is_context {
            children.push(self.header("Sidebar context", expanded));
        }
        children.push(View::new(
            "sidebar.demo.selection",
            Widget::Text {
                text: format!("Selected {}", LABELS[self.selected]),
                size: 18.0,
                color: ColorRole::OnSurface,
                heading: false,
            },
        ));
        View::group("sidebar.demo.detail", children).with_layout(Layout {
            padding: 12.0,
            gap: 12.0,
            ..Layout::default()
        })
    }

    pub fn handles(&self, command: &Command) -> bool {
        match command {
            Command::Click { key } => {
                key.starts_with("sidebar.demo.")
                    || self.page == Some(Page::Context) && key == "app-sidebar-master-detail-scrim"
            }
            Command::ChangeNumber { key, .. } => self.page == Some(Page::Context) && key == RESIZE,
            Command::Back => self.is_open(),
            _ => false,
        }
    }

    pub fn command(
        &mut self,
        command: &Command,
        viewport: Size,
        desktop: bool,
        reduced_motion: bool,
    ) {
        self.shell.set_reduce_motion(reduced_motion);
        self.context.set_reduce_motion(reduced_motion);
        let width = f64::from(viewport.width);
        let height = f64::from(viewport.height);
        match command {
            Command::Click { key } if key == OPEN_SHELL => self.page = Some(Page::Shell),
            Command::Click { key } if key == OPEN_CONTEXT => self.page = Some(Page::Context),
            Command::Click { key } if key == BACK || key == CONTEXT_BACK => self.close(),
            Command::Back
                if self.page == Some(Page::Context)
                    && self
                        .context
                        .geometry(width, width, height, desktop)
                        .presentation
                        == AppSidebarPresentation::Compact
                    && self.context.compact_sidebar_open() =>
            {
                self.context.set_compact_sidebar_open(false)
            }
            Command::Back => self.close(),
            Command::Click { key } if key == TOGGLE => match self.page {
                Some(Page::Shell) => self.shell.set_expanded(!self.shell.expanded()),
                Some(Page::Context) => match self
                    .context
                    .geometry(width, width, height, desktop)
                    .presentation
                {
                    AppSidebarPresentation::Wide => self
                        .context
                        .set_wide_sidebar_expanded(!self.context.wide_sidebar_expanded()),
                    AppSidebarPresentation::Compact => self
                        .context
                        .set_compact_sidebar_open(!self.context.compact_sidebar_open()),
                },
                None => {}
            },
            Command::Click { key } if key.starts_with(ITEM_PREFIX) => {
                if let Ok(index) = key[ITEM_PREFIX.len()..].parse::<usize>() {
                    if index < LABELS.len() {
                        self.selected = index;
                        self.context.set_compact_sidebar_open(false);
                    }
                }
            }
            _ if self.page == Some(Page::Context) => {
                let events = self
                    .context
                    .handle_command(command, width, width, height, desktop);
                self.apply(events);
            }
            _ => {}
        }
    }

    pub fn pointer(
        &mut self,
        tree: &mut UiTree,
        input: &Input,
        viewport: Size,
        desktop: bool,
    ) -> bool {
        if self.page != Some(Page::Context) {
            return false;
        }
        let width = f64::from(viewport.width);
        let height = f64::from(viewport.height);
        match input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } if self.resize_x.is_none() => {
                let snapshot = tree.snapshot(0);
                let hit = snapshot
                    .nodes
                    .iter()
                    .find(|node| node.key == RESIZE)
                    .is_some_and(|node| {
                        node.visual_bounds
                            .unwrap_or(node.bounds)
                            .intersection(node.clip)
                            .contains(*x, *y)
                    });
                if hit && self.context.begin_resize(width, width, height, desktop) {
                    tree.input(input.clone());
                    self.resize_x = Some(*x);
                    return true;
                }
            }
            Input::Pointer { x, .. } if self.resize_x.is_some() => {
                let previous = self.resize_x.replace(*x).expect("active resize");
                let event = self.context.resize_by(f64::from(*x - previous));
                if let Some(event) = event {
                    self.apply(vec![event]);
                }
                tree.input(input.clone());
                return true;
            }
            Input::PointerButton {
                phase: Phase::Up, ..
            }
            | Input::PointerCancel
                if self.resize_x.take().is_some() =>
            {
                tree.input(input.clone());
                if let Some(event) = self.context.end_resize() {
                    self.apply(vec![event]);
                }
                return true;
            }
            _ => {}
        }
        false
    }

    fn apply(&mut self, events: Vec<AppSidebarMasterDetailEvent>) {
        for event in events {
            match event {
                AppSidebarMasterDetailEvent::CompactSidebarChanged(open) => {
                    self.context.set_compact_sidebar_open(open)
                }
                AppSidebarMasterDetailEvent::SidebarWidthChanged(width) => {
                    self.context.sidebar_width = Some(width)
                }
                AppSidebarMasterDetailEvent::SidebarResizeEnd => {}
            }
        }
    }

    fn close(&mut self) {
        self.page = None;
        self.resize_x = None;
        // A hidden example does not receive frame ticks. Finish its motions
        // before the next visit so stale intermediate geometry cannot reappear.
        self.shell.set_reduce_motion(true);
        self.shell.set_reduce_motion(false);
        self.context.set_reduce_motion(true);
        self.context.set_compact_sidebar_open(false);
        self.context.set_reduce_motion(false);
    }

    pub fn animating(&self) -> bool {
        self.is_open() && (self.shell.is_animating() || self.context.is_animating())
    }

    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) {
        self.shell.set_reduce_motion(reduced_motion);
        self.context.set_reduce_motion(reduced_motion);
        self.shell.advance(elapsed);
        self.context.advance(elapsed);
    }
}
