//! Responsive start and end columns. Source: Material Plus UI 1.14.0,
//! MPPageLayout, MPSidebar, MPSidebarTrigger and sidebar_drawer.dart (MIT).
use super::{
    AppIconButton, AppSurfaceVariant, FeedbackSize, footer,
    surface::{at, sized, tone},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{
    ColorRole, Command, CornerRadii, KeyInput, Layout, MaterialIcon, Role, Size, View, Widget,
    model::VectorIcon,
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSidebarSide {
    #[default]
    Start,
    End,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPageSpan {
    #[default]
    Full,
    Content,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPageCollapse {
    None,
    Compact,
    Medium,
    #[default]
    Expanded,
    Large,
    ExtraLarge,
}
impl AppPageCollapse {
    pub fn threshold(self) -> f32 {
        match self {
            Self::None | Self::Compact => 0.,
            Self::Medium => 600.,
            Self::Expanded => 840.,
            Self::Large => 1200.,
            Self::ExtraLarge => 1600.,
        }
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub enum AppPageEvent {
    #[default]
    None,
    Sidebar {
        side: AppSidebarSide,
        open: bool,
    },
    Resize {
        side: AppSidebarSide,
        width: f32,
        settled: bool,
    },
    FocusMain,
}

pub struct AppSidebarTrigger {
    pub side: AppSidebarSide,
    pub collapse_below: Option<AppPageCollapse>,
    pub button: AppIconButton,
    pub open_label: String,
    pub close_label: String,
    pub default_glyph: bool,
}
impl AppSidebarTrigger {
    pub fn new(side: AppSidebarSide) -> Self {
        Self {
            side,
            collapse_below: None,
            button: AppIconButton::new("", MaterialIcon::MenuOpenRounded),
            open_label: "Open sidebar".into(),
            close_label: "Close sidebar".into(),
            default_glyph: true,
        }
    }
    pub fn view(&self, key: &str, host: Option<&AppPageLayout>, width: f32) -> View {
        let collapsed = host.is_some_and(|page| {
            width
                < self
                    .collapse_below
                    .unwrap_or(page.collapse_below)
                    .threshold()
        });
        if !collapsed {
            return sized(View::group(key.to_owned(), []), 0., 0.).with_semantics_excluded();
        }
        let open = host.unwrap().is_open(self.side);
        let mut button = self
            .button
            .mount(key, self.default_glyph.then_some(VectorIcon::SidebarMenu));
        if let Some(hit) = button.children.iter_mut().find(|v| v.key == key) {
            hit.semantic_expanded = Some(open);
            if let Widget::HitTarget { label } = &mut hit.widget
                && label.is_empty()
            {
                *label = if open {
                    self.close_label.clone()
                } else {
                    self.open_label.clone()
                };
            }
        }
        button
    }
}

pub struct AppPageSidebar {
    pub child: View,
    pub title: Option<View>,
    pub label: String,
    pub size: FeedbackSize,
    pub density: i8,
    pub padded: bool,
    pub variant: AppSurfaceVariant,
    pub elevation: Option<u8>,
    pub width: Option<f32>,
    pub min_width: f32,
    pub max_width: f32,
    pub resizable: bool,
    pub collapse_below: Option<AppPageCollapse>,
}
impl AppPageSidebar {
    pub fn new(child: View) -> Self {
        Self {
            child,
            title: None,
            label: "Sidebar".into(),
            size: FeedbackSize::Md,
            density: 0,
            padded: true,
            variant: AppSurfaceVariant::Outlined,
            elevation: None,
            width: None,
            min_width: 160.,
            max_width: 480.,
            resizable: false,
            collapse_below: None,
        }
    }
    pub fn extent(&self) -> f32 {
        self.width
            .unwrap_or([240., 288., 360., 416., 480.][self.size as usize])
            .clamp(self.min_width, self.max_width)
    }
    fn column(&self, key: &str, w: f32, h: f32, left: bool) -> View {
        use AppSurfaceVariant::*;
        let pad = if self.padded {
            self.size.sheet_padding(self.density)
        } else {
            0.
        };
        let mut children = vec![at(
            View::new(format!("{key}.scroll"), Widget::Scroll)
                .with_layout(Layout {
                    padding: pad,
                    ..Default::default()
                })
                .with_children([self.child.clone()]),
            0.,
            0.,
            w,
            h,
        )];
        let x = if left { w - 1. } else { 0. };
        if self.variant == Outlined {
            let edge = View::new(
                format!("{key}.edge"),
                Widget::Surface {
                    color: ColorRole::OutlineVariant,
                    radius: 0.,
                },
            )
            .with_input_excluded()
            .with_semantics_excluded();
            // The decoration paints behind the scroll child. Unpadded
            // content can cover the divider along the inside of the panel.
            children.insert(0, at(edge, x, 0., 1., h));
        }
        if self.resizable {
            let grip = View::new(
                format!("{key}.resize"),
                Widget::HitTarget {
                    label: self.label.clone(),
                },
            )
            .with_split_handle(0.)
            .with_semantic_value(w.round().to_string());
            children.push(at(grip, if left { w - 4. } else { -4. }, 0., 8., h));
        }
        let (color, level) = if let Some(level) = self.elevation {
            (tone(level), level.min(5))
        } else {
            match self.variant {
                Text | Outlined => (ColorRole::Surface, 0),
                Filled => (ColorRole::SurfaceContainerHighest, 0),
                Tonal => (ColorRole::SurfaceContainer, 0),
                Elevated => (ColorRole::SurfaceContainerLow, 2),
            }
        };
        let mut panel = View::new(key.to_owned(), Widget::Surface { color, radius: 0. })
            .with_children(children)
            .with_semantic_role(Role::Region)
            .with_semantic_value(self.label.clone());
        if self.variant == Text && self.elevation.is_none() {
            panel = panel.with_surface_alpha(0.);
        }
        if level > 0 {
            panel = panel.with_box_shadows(footer::shadows(level));
        }
        panel
    }
    fn drawer(&self, key: &str, w: f32, h: f32, left: bool) -> View {
        let pad = self.size.sheet_padding(0);
        let active = if left { 16. } else { 0. };
        let corners = CornerRadii {
            top_left: 16. - active,
            bottom_left: 16. - active,
            top_right: active,
            bottom_right: active,
        };
        let mut close = AppIconButton::new("Close", MaterialIcon::CloseRounded);
        close.size = FeedbackSize::Sm;
        close.autofocus = true;
        let close = close.mount(&format!("{key}.close"), Some(VectorIcon::PickerClear));
        let mut children = vec![at(close, w - pad - 40., pad, 40., 40.)];
        if let Some(title) = &self.title {
            children.push(at(
                title.clone(),
                pad,
                pad,
                (w - 2. * pad - 48.).max(0.),
                40.,
            ));
        }
        let top = pad + 40. + self.size.sheet_gap();
        let scroll =
            View::new(format!("{key}.scroll"), Widget::Scroll).with_children([self.child.clone()]);
        children.push(at(
            scroll,
            pad,
            top,
            (w - 2. * pad).max(0.),
            (h - top - pad).max(0.),
        ));
        View::new(
            key.to_owned(),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 0.,
            },
        )
        .with_surface_radii(corners)
        .with_clip_radii(corners)
        .with_box_shadows(footer::shadows(1))
        .with_children(children)
        .with_semantic_role(Role::Dialog)
        .with_semantic_value(self.label.clone())
        .with_pointer_barrier()
    }
}

#[derive(Clone, Copy)]
struct PanelState {
    open: bool,
    controlled: bool,
}
pub struct AppPageLayout {
    pub main: View,
    pub header: Option<View>,
    pub footer: Option<View>,
    pub sidebar: Option<AppPageSidebar>,
    pub end_sidebar: Option<AppPageSidebar>,
    pub header_span: AppPageSpan,
    pub footer_span: AppPageSpan,
    pub collapse_below: AppPageCollapse,
    pub rtl: bool,
    pub nested: bool,
    pub skip_link: bool,
    pub skip_focused: bool,
    pub skip_label: String,
    pub main_label: String,
    states: [PanelState; 2],
    transitions: [AppMotionController; 2],
}
const SIDES: [AppSidebarSide; 2] = [AppSidebarSide::Start, AppSidebarSide::End];
fn suffix(side: AppSidebarSide) -> &'static str {
    if side == AppSidebarSide::Start {
        "start"
    } else {
        "end"
    }
}
impl AppPageLayout {
    pub fn new(main: View) -> Self {
        let slide = AppMotionSpec::new(
            Duration::from_millis(400),
            AppMotionCurve::Cubic(0.05, 0.7, 0.1, 1.),
        )
        .with_reverse(
            Duration::from_millis(200),
            Some(AppMotionCurve::Cubic(0.3, 0., 0.8, 0.15)),
        );
        Self {
            main,
            header: None,
            footer: None,
            sidebar: None,
            end_sidebar: None,
            rtl: false,
            nested: false,
            header_span: AppPageSpan::Full,
            footer_span: AppPageSpan::Full,
            collapse_below: AppPageCollapse::Expanded,
            skip_link: true,
            skip_focused: false,
            skip_label: "Skip to content".into(),
            main_label: String::new(),
            states: [PanelState {
                open: false,
                controlled: false,
            }; 2],
            transitions: std::array::from_fn(|_| AppMotionController::new(slide, 0., false)),
        }
    }
    fn panel(&self, side: AppSidebarSide) -> Option<&AppPageSidebar> {
        match side {
            AppSidebarSide::Start => self.sidebar.as_ref(),
            AppSidebarSide::End => self.end_sidebar.as_ref(),
        }
    }
    fn left(&self, side: AppSidebarSide) -> bool {
        (side == AppSidebarSide::Start) != self.rtl
    }
    pub fn is_collapsed(&self, side: AppSidebarSide, width: f32) -> bool {
        width
            < self
                .panel(side)
                .and_then(|s| s.collapse_below)
                .unwrap_or(self.collapse_below)
                .threshold()
    }
    pub fn is_open(&self, side: AppSidebarSide) -> bool {
        self.states[side as usize].open
    }
    pub fn set_controlled(&mut self, side: AppSidebarSide, controlled: bool) {
        self.states[side as usize].controlled = controlled;
    }
    pub fn set_open(&mut self, side: AppSidebarSide, open: bool, reduced: bool) {
        self.states[side as usize].open = open;
        let motion = &mut self.transitions[side as usize];
        motion.set_reduce_motion(reduced);
        motion.animate_to(if open { 1. } else { 0. });
    }
    pub fn request(&mut self, side: AppSidebarSide, open: bool, reduced: bool) -> AppPageEvent {
        if !self.states[side as usize].controlled {
            self.set_open(side, open, reduced);
        }
        AppPageEvent::Sidebar { side, open }
    }
    pub fn resize(&mut self, side: AppSidebarSide, width: f32, settled: bool) -> AppPageEvent {
        let target = match side {
            AppSidebarSide::Start => &mut self.sidebar,
            AppSidebarSide::End => &mut self.end_sidebar,
        };
        let Some(panel) = target else {
            return AppPageEvent::None;
        };
        if !panel.resizable {
            return AppPageEvent::None;
        }
        let width = width.clamp(panel.min_width, panel.max_width).round();
        if width == panel.extent() {
            return AppPageEvent::None;
        }
        panel.width = Some(width);
        AppPageEvent::Resize {
            side,
            width,
            settled,
        }
    }
    pub fn key(
        &mut self,
        focused: Option<AppSidebarSide>,
        key: KeyInput,
        reduced: bool,
    ) -> AppPageEvent {
        if key == KeyInput::Escape {
            for side in SIDES.into_iter().rev() {
                if self.is_open(side) {
                    return self.request(side, false, reduced);
                }
            }
        }
        if let Some(side) = focused
            && matches!(key, KeyInput::Left | KeyInput::Right)
            && let Some(panel) = self.panel(side)
        {
            let outward = self.left(side) == (key == KeyInput::Right);
            return self.resize(
                side,
                panel.extent() + if outward { 16. } else { -16. },
                true,
            );
        }
        AppPageEvent::None
    }
    pub fn command(&mut self, key: &str, command: &Command, reduced: bool) -> AppPageEvent {
        let Command::Click { key: id } = command else {
            return AppPageEvent::None;
        };
        if id == &format!("{key}.skip") && self.skip_link {
            return AppPageEvent::FocusMain;
        }
        for side in SIDES {
            let base = format!("{key}.{}", suffix(side));
            if id == &format!("{base}.trigger") {
                return self.request(side, !self.is_open(side), reduced);
            }
            if id == &format!("{base}.close") || id == &format!("{base}.dismiss") {
                return self.request(side, false, reduced);
            }
        }
        AppPageEvent::None
    }
    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let mut active = false;
        for slide in &mut self.transitions {
            slide.set_reduce_motion(reduced);
            active |= slide.is_animating();
            slide.advance_reference_tween(elapsed);
        }
        active
    }
    pub fn view(&self, key: &str, size: Size) -> View {
        let (w, h) = (size.width, size.height);
        let height = |v: &Option<View>| v.as_ref().and_then(|v| v.layout.height).unwrap_or(0.);
        let top = height(&self.header).min(h);
        let bottom = height(&self.footer).min(h - top);
        let start = if self.header_span == AppPageSpan::Full {
            top
        } else {
            0.
        };
        let end = if self.footer_span == AppPageSpan::Full {
            bottom
        } else {
            0.
        };
        let mut cols = [0_f32; 2];
        let mut layers = Vec::new();
        let mut modals = Vec::new();
        for side in SIDES {
            let Some(panel) = self.panel(side) else {
                continue;
            };
            let left = self.left(side);
            let prefix = format!("{key}.{}", suffix(side));
            let width = panel.extent().min(w);
            if !self.is_collapsed(side, w) {
                let width = width.min((w - cols.iter().sum::<f32>()).max(0.));
                cols[usize::from(!left)] = width;
                let col = panel.column(&prefix, width, h - start - end, left);
                layers.push(at(
                    col,
                    if left { 0. } else { w - width },
                    start,
                    width,
                    h - start - end,
                ));
                continue;
            }
            let t = self.transitions[side as usize].progress().clamped() as f32;
            if t == 0. {
                continue;
            }
            let scrim = View::new(
                format!("{prefix}.scrim"),
                Widget::Surface {
                    color: ColorRole::Scrim,
                    radius: 0.,
                },
            )
            .with_surface_alpha(0.32)
            .with_input_excluded()
            .with_semantics_excluded();
            let dismiss = View::new(
                format!("{prefix}.dismiss"),
                Widget::HitTarget {
                    label: "Dismiss".into(),
                },
            );
            let x = if left {
                -width * (1. - t)
            } else {
                w - width * t
            };
            let body = panel.drawer(&prefix, width, h, left);
            let modal = View::group(
                format!("{prefix}.modal"),
                [
                    at(scrim, 0., 0., w, h),
                    at(dismiss, 0., 0., w, h),
                    at(body, x, 0., width, h),
                ],
            )
            .with_opacity(t)
            .with_hard_clip_rect();
            modals.push(at(modal, 0., 0., w, h));
        }
        let center = (w - cols[0] - cols[1]).max(0.);
        for (v, span, y, extent) in [
            (&self.header, self.header_span, 0., top),
            (&self.footer, self.footer_span, h - bottom, bottom),
        ] {
            if let Some(item) = v {
                let (x, width) = if span == AppPageSpan::Full {
                    (0., w)
                } else {
                    (cols[0], center)
                };
                layers.push(at(item.clone(), x, y, width, extent));
            }
        }
        let mut main = self.main.clone();
        if !self.nested {
            main = main
                .with_semantic_role(Role::Region)
                .with_semantic_value(self.main_label.clone());
        }
        layers.push(at(main, cols[0], top, center, h - top - bottom));
        if self.skip_link && !self.nested {
            let mut skip = View::new(
                format!("{key}.skip"),
                Widget::HitTarget {
                    label: self.skip_label.clone(),
                },
            );
            let (width, height) = if self.skip_focused {
                let text = View::new(
                    format!("{key}.skip.label"),
                    Widget::Text {
                        text: self.skip_label.clone(),
                        size: 14.,
                        color: ColorRole::OnPrimary,
                        heading: false,
                    },
                );
                let face = View::new(
                    format!("{key}.skip.face"),
                    Widget::Surface {
                        color: ColorRole::Primary,
                        radius: 20.,
                    },
                )
                .with_children([at(text, 16., 10., 144., 20.)])
                .with_box_shadows(footer::shadows(2))
                .with_semantics_excluded()
                .with_input_excluded();
                skip = skip.with_children([at(face, 0., 0., 176., 40.)]);
                (176., 40.)
            } else {
                (1., 1.)
            };
            layers.push(at(skip, 8., 8., width, height));
        }
        let mut base = View::group(format!("{key}.columns"), layers);
        if !modals.is_empty() {
            base = base.with_input_excluded().with_semantics_excluded();
        }
        sized(
            View::group(
                key.to_owned(),
                std::iter::once(at(base, 0., 0., w, h)).chain(modals),
            ),
            w,
            h,
        )
    }
}
