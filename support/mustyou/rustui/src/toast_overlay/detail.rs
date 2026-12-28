use super::*;
use ui_core::{KeyInput, Phase};
use ui_flutterdesign::controls::{
    AppSeamlessCard, AppToastData, BackdropStatus, SeamlessColors, SeamlessEvent, ToastAction,
    ToastDetailIcon, ToastLayout, paint_toast_detail_icon, paint_toast_icon,
};
use ui_flutterdesign::theme::AppDesktopDensity;
use ui_render::{
    ParagraphLayout, ParagraphSelection, Point, SelectionMotion, TextDirection, TextStyle,
};

const DETAIL_ROOT: u64 = (1 << 46) | 1;
const DETAIL_CLOSE: u64 = (1 << 46) | 2;
const DETAIL_MESSAGE: u64 = (1 << 46) | 3;
const DETAIL_COPY: u64 = (1 << 46) | 4;
const DETAIL_COPY_SELECTION: u64 = (1 << 46) | 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailTarget {
    Close,
    Message,
    Copy,
    CopySelection,
    Barrier,
}

#[derive(Clone, Copy)]
enum TextGesture {
    Mouse,
    TouchPending { at: Instant, start: Point },
    TouchScroll { previous_y: f64 },
    TouchSelection,
    AnchorHandle,
    FocusHandle,
}

fn detail_text_style(theme: &Theme, (size, line_height): (f32, f32), weight: f32) -> TextStyle {
    TextStyle {
        size: theme.text_dp(size),
        weight,
        letter_spacing: 0.0,
        line_height: Some(line_height / size),
    }
}

#[derive(Clone, Copy)]
struct DetailTypography {
    title: TextStyle,
    body: TextStyle,
    label: TextStyle,
}

fn detail_typography(theme: &Theme, desktop_layout: bool) -> DetailTypography {
    if desktop_layout {
        DetailTypography {
            title: detail_text_style(theme, AppDesktopDensity::HEADING, 700.0),
            body: detail_text_style(theme, AppDesktopDensity::BODY_LARGE, 400.0),
            label: detail_text_style(theme, AppDesktopDensity::BODY, 400.0),
        }
    } else {
        let title = detail_text_style(theme, (24.0, 32.0), 700.0);
        let mut body = detail_text_style(theme, (16.0, 24.0), 400.0);
        let mut label = detail_text_style(theme, (14.0, 20.0), 500.0);
        body.letter_spacing = 0.5;
        label.letter_spacing = 0.1;
        DetailTypography { title, body, label }
    }
}

#[derive(Clone, Copy)]
struct ToastDetailMeasurements {
    width: f64,
    text_scale: f32,
    desktop_layout: bool,
    title_height: f64,
    message_width: f64,
    label_width: f64,
    label_height: f64,
}

#[derive(Clone, Copy)]
struct ToastDetailGeometry {
    surface: Rect,
    content: Rect,
    placement_icon: Rect,
    title: Rect,
    close: Rect,
    close_icon: Rect,
    message: Rect,
    copy: Rect,
    copy_hit: Rect,
    copy_icon: Rect,
    copy_label: Rect,
}

impl ToastDetailGeometry {
    fn measure(
        card: &AppSeamlessCard,
        title: &str,
        message: &str,
        theme: &Theme,
        desktop_layout: bool,
        text: &mut CpuRenderer,
        cached: &mut Option<ToastDetailMeasurements>,
    ) -> Self {
        let target = card.target_rect();
        let snapshot = card.snapshot().expect("open toast detail has a snapshot");
        let surface = snapshot.rect;
        let content = Rect::new(
            surface.x0,
            surface.y0 + snapshot.detail_offset_y,
            surface.x0 + target.width(),
            surface.y0 + snapshot.detail_offset_y + target.height(),
        );
        let content_width = target.width();
        let title_width = (content_width - if desktop_layout { 116.0 } else { 132.0 }).max(0.0);
        let measured = match *cached {
            Some(measured)
                if measured.width == content_width
                    && measured.text_scale == theme.config.text_scale
                    && measured.desktop_layout == desktop_layout =>
            {
                measured
            }
            _ => {
                let typography = detail_typography(theme, desktop_layout);
                let title_height = f64::from(
                    text.measure_styled_paragraph(title, typography.title, title_width as f32)
                        .height,
                );
                let label = text.measure_styled_text("一键复制", typography.label);
                let max_message_width = (content_width - 48.0).max(0.0);
                let message_width = f64::from(
                    text.measure_parent_width_paragraph(
                        message,
                        typography.body,
                        max_message_width as f32,
                        TextDirection::Auto,
                    )
                    .width,
                );
                let measured = ToastDetailMeasurements {
                    width: content_width,
                    text_scale: theme.config.text_scale,
                    desktop_layout,
                    title_height,
                    message_width,
                    label_width: f64::from(label.width),
                    label_height: f64::from(label.height),
                };
                *cached = Some(measured);
                measured
            }
        };
        let title_height = measured.title_height;
        let row_top = content.y0 + 24.0;
        let close_size = if desktop_layout { 32.0 } else { 48.0 };
        let row_height = title_height.max(close_size);
        let row_center = row_top + row_height / 2.0;
        let placement_icon = Rect::new(
            content.x0 + 24.0,
            row_center - 12.0,
            content.x0 + 48.0,
            row_center + 12.0,
        );
        let title = Rect::new(
            content.x0 + 60.0,
            row_center - title_height / 2.0,
            content.x0 + 60.0 + title_width,
            row_center + title_height / 2.0,
        );
        let close = if desktop_layout {
            Rect::new(
                content.x1 - 56.0,
                row_center - 16.0,
                content.x1 - 24.0,
                row_center + 16.0,
            )
        } else {
            Rect::new(
                content.x1 - 24.0 - close_size,
                row_center - close_size / 2.0,
                content.x1 - 24.0,
                row_center + close_size / 2.0,
            )
        };
        let close_icon = if desktop_layout {
            Rect::new(
                close.x0 + 4.0,
                close.y0 + 4.0,
                close.x1 - 4.0,
                close.y1 - 4.0,
            )
        } else {
            let inset = (close_size - 24.0) / 2.0;
            Rect::new(
                close.x0 + inset,
                close.y0 + inset,
                close.x1 - inset,
                close.y1 - inset,
            )
        };

        let label_width = measured.label_width;
        let label_height = measured.label_height;
        let (start_padding, end_padding, icon_gap) = if desktop_layout {
            (12.0, 12.0, 8.0)
        } else {
            let scale = f64::from(theme.text_dp(14.0) / 14.0).clamp(1.0, 3.0);
            let interpolate = |one: f64, two: f64, three: f64| {
                if scale <= 2.0 {
                    one + (two - one) * (scale - 1.0)
                } else {
                    two + (three - two) * (scale - 2.0)
                }
            };
            (
                interpolate(16.0, 8.0, 4.0),
                interpolate(24.0, 12.0, 6.0),
                8.0 - 4.0 * (scale - 1.0).min(1.0),
            )
        };
        let content_copy_width = start_padding + 18.0 + icon_gap + label_width + end_padding;
        let copy_width = if desktop_layout {
            content_copy_width
        } else {
            content_copy_width.max(64.0)
        };
        let copy_height = if desktop_layout {
            (label_height.max(18.0) + 8.0).max(32.0)
        } else {
            label_height.max(18.0).max(40.0)
        };
        let hit_height = if desktop_layout {
            copy_height
        } else {
            copy_height.max(48.0)
        };
        let copy_hit = Rect::new(
            content.x1 - 24.0 - copy_width,
            content.y1 - 24.0 - hit_height,
            content.x1 - 24.0,
            content.y1 - 24.0,
        );
        let copy = if desktop_layout {
            copy_hit
        } else {
            Rect::new(
                copy_hit.x0,
                copy_hit.center().y - copy_height / 2.0,
                copy_hit.x1,
                copy_hit.center().y + copy_height / 2.0,
            )
        };
        let copy_icon = if desktop_layout {
            Rect::new(
                copy.x0 + 12.0,
                copy.center().y - 9.0,
                copy.x0 + 30.0,
                copy.center().y + 9.0,
            )
        } else {
            let start = copy.x0 + (copy_width - content_copy_width) / 2.0 + start_padding;
            Rect::new(
                start,
                copy.center().y - 9.0,
                start + 18.0,
                copy.center().y + 9.0,
            )
        };
        let copy_label = Rect::new(
            copy_icon.x1 + icon_gap,
            copy.center().y - label_height / 2.0,
            copy_icon.x1 + icon_gap + label_width,
            copy.center().y + label_height / 2.0,
        );
        let message_top = row_top + row_height + 20.0;
        let message = Rect::new(
            content.x0 + 24.0,
            message_top,
            content.x0 + 24.0 + measured.message_width,
            (copy_hit.y0 - 16.0).max(message_top),
        );
        Self {
            surface,
            content,
            placement_icon,
            title,
            close,
            close_icon,
            message,
            copy,
            copy_hit,
            copy_icon,
            copy_label,
        }
    }
}

pub(super) struct ToastDetail {
    data: AppToastData,
    card: AppSeamlessCard,
    geometry: ToastDetailGeometry,
    measurements: Option<ToastDetailMeasurements>,
    pressed: Option<DetailTarget>,
    focus: DetailTarget,
    selection: Option<ParagraphSelection>,
    text_layout: Option<ParagraphLayout>,
    layout_key: Option<(TextStyle, f32)>,
    text_gesture: Option<TextGesture>,
    selection_handles: bool,
    last_mouse_click: Option<(Instant, Point)>,
    scroll: f64,
    max_scroll: f64,
    copy_pending: bool,
    backdrop_status: BackdropStatus,
}

impl ToastDetail {
    pub(super) fn is_animating(&self) -> bool {
        self.card.is_animating()
            || matches!(self.text_gesture, Some(TextGesture::TouchPending { .. }))
    }

    fn detail_interactive(&self) -> bool {
        self.card
            .snapshot()
            .is_some_and(|frame| frame.detail_interactive)
    }

    pub(super) fn id(&self) -> u64 {
        self.data.id
    }
    pub(super) fn backdrop_status(&self) -> BackdropStatus {
        self.backdrop_status
    }
    pub(super) fn focus_id(&self) -> u64 {
        if !self.detail_interactive() {
            return DETAIL_ROOT;
        }
        match self.focus {
            DetailTarget::Close | DetailTarget::Barrier => DETAIL_CLOSE,
            DetailTarget::Message => DETAIL_MESSAGE,
            DetailTarget::Copy => DETAIL_COPY,
            DetailTarget::CopySelection => DETAIL_COPY_SELECTION,
        }
    }

    pub(super) fn append_semantics(&self, nodes: &mut Vec<ToastOverlayNode>) {
        let interactive = self.detail_interactive();
        let mut append = |id, parent, role, name: String, bounds: Rect| {
            nodes.push(ToastOverlayNode {
                id,
                parent,
                role,
                name,
                bounds,
                disabled: id != DETAIL_ROOT && !interactive,
            });
        };
        append(
            DETAIL_ROOT,
            None,
            ToastOverlayRole::Dialog,
            self.data.title.clone(),
            self.bounds(),
        );
        append(
            DETAIL_CLOSE,
            Some(DETAIL_ROOT),
            ToastOverlayRole::Button,
            "关闭".into(),
            self.geometry.close,
        );
        append(
            DETAIL_MESSAGE,
            Some(DETAIL_ROOT),
            ToastOverlayRole::Text,
            self.data.message.clone(),
            self.geometry.message,
        );
        append(
            DETAIL_COPY,
            Some(DETAIL_ROOT),
            ToastOverlayRole::Button,
            "一键复制".into(),
            self.geometry.copy_hit,
        );
        if let Some(bounds) = self.selection_copy_bounds() {
            append(
                DETAIL_COPY_SELECTION,
                Some(DETAIL_ROOT),
                ToastOverlayRole::Button,
                "复制选区".into(),
                bounds,
            );
        }
    }

    fn bounds(&self) -> Rect {
        self.geometry.surface
    }

    fn target(&self, point: Point) -> DetailTarget {
        let rect = self.bounds();
        let on_handle = self.handle_points().is_some_and(|(anchor, focus)| {
            [anchor, focus]
                .into_iter()
                .any(|handle| (handle.x - point.x).hypot(handle.y - point.y) <= 24.0)
        });
        if self
            .selection_copy_bounds()
            .is_some_and(|bounds| bounds.contains(point))
        {
            DetailTarget::CopySelection
        } else if on_handle {
            DetailTarget::Message
        } else if !rect.contains(point) {
            DetailTarget::Barrier
        } else if self.geometry.close.contains(point) {
            DetailTarget::Close
        } else if self.geometry.copy_hit.contains(point) {
            DetailTarget::Copy
        } else {
            DetailTarget::Message
        }
    }

    fn text_point(&self, point: Point) -> (f32, f32) {
        let body = self.geometry.message;
        (
            (point.x - body.x0) as f32,
            (point.y - body.y0 + self.scroll) as f32,
        )
    }

    fn handle_points(&self) -> Option<(Point, Point)> {
        let selection = self.selection?;
        if !self.selection_handles || selection.range().is_empty() {
            return None;
        }
        let (anchor, focus) = self.text_layout.as_ref()?.selection_handles(selection);
        let body = self.geometry.message;
        Some((
            Point::new(body.x0 + anchor.x0, body.y0 + anchor.y1 - self.scroll),
            Point::new(body.x0 + focus.x0, body.y0 + focus.y1 - self.scroll),
        ))
    }

    fn selection_copy_bounds(&self) -> Option<Rect> {
        if !self.selection_handles
            || matches!(
                self.text_gesture,
                Some(
                    TextGesture::TouchSelection
                        | TextGesture::AnchorHandle
                        | TextGesture::FocusHandle
                )
            )
        {
            return None;
        }
        let selection = self.selection?;
        if selection.range().is_empty() {
            return None;
        }
        let body = self.geometry.message;
        let first = self
            .text_layout
            .as_ref()?
            .selection_rects(selection)
            .into_iter()
            .find(|rect| {
                body.y0 + rect.y1 - self.scroll >= body.y0
                    && body.y0 + rect.y0 - self.scroll <= body.y1
            })?;
        let left = (body.x0 + (first.x0 + first.x1) * 0.5 - 42.0)
            .clamp(body.x0, (body.x1 - 84.0).max(body.x0));
        let top = (body.y0 + first.y0 - self.scroll - 44.0).max(self.bounds().y0 + 48.0);
        Some(Rect::new(left, top, left + 84.0, top + 36.0))
    }

    fn start_text_pointer(&mut self, point: Point, touch: bool) {
        if touch {
            if let Some((anchor, focus)) = self.handle_points() {
                let close = |p: Point| (p.x - point.x).hypot(p.y - point.y) <= 24.0;
                if close(anchor) {
                    self.text_gesture = Some(TextGesture::AnchorHandle);
                    return;
                }
                if close(focus) {
                    self.text_gesture = Some(TextGesture::FocusHandle);
                    return;
                }
            }
            if !self.geometry.message.contains(point) {
                return;
            }
            self.text_gesture = Some(TextGesture::TouchPending {
                at: Instant::now(),
                start: point,
            });
        } else if let Some(layout) = &self.text_layout {
            if !self.geometry.message.contains(point) {
                return;
            }
            let (x, y) = self.text_point(point);
            let double_click = self.last_mouse_click.is_some_and(|(at, previous)| {
                at.elapsed() <= Duration::from_millis(500)
                    && (point.x - previous.x).hypot(point.y - previous.y) <= 5.0
            });
            self.selection = Some(if double_click {
                layout.select_word_at(x, y)
            } else {
                layout.select_at(x, y)
            });
            self.last_mouse_click = Some((Instant::now(), point));
            self.selection_handles = false;
            self.text_gesture = Some(TextGesture::Mouse);
        }
    }

    fn move_text_pointer(&mut self, point: Point) {
        let Some(gesture) = self.text_gesture else {
            return;
        };
        match gesture {
            TextGesture::TouchPending { start, .. } => {
                if (point.x - start.x).hypot(point.y - start.y) > 18.0 {
                    self.scroll = (self.scroll + start.y - point.y).clamp(0.0, self.max_scroll);
                    self.text_gesture = Some(TextGesture::TouchScroll {
                        previous_y: point.y,
                    });
                }
            }
            TextGesture::TouchScroll { previous_y } => {
                self.scroll = (self.scroll + previous_y - point.y).clamp(0.0, self.max_scroll);
                self.text_gesture = Some(TextGesture::TouchScroll {
                    previous_y: point.y,
                });
            }
            TextGesture::Mouse
            | TextGesture::TouchSelection
            | TextGesture::AnchorHandle
            | TextGesture::FocusHandle => {
                let body = self.geometry.message;
                if point.y < body.y0 {
                    self.scroll = (self.scroll - 12.0).max(0.0);
                }
                if point.y > body.y1 {
                    self.scroll = (self.scroll + 12.0).min(self.max_scroll);
                }
                let (x, y) = self.text_point(point);
                if let (Some(layout), Some(selection)) = (&self.text_layout, self.selection) {
                    self.selection = Some(match gesture {
                        TextGesture::AnchorHandle => layout.move_anchor(selection, x, y),
                        TextGesture::FocusHandle => layout.move_focus(selection, x, y),
                        _ => layout.extend_to(selection, x, y),
                    });
                }
            }
        }
    }

    fn activate_long_press(&mut self) {
        let Some(TextGesture::TouchPending { at, start }) = self.text_gesture else {
            return;
        };
        if at.elapsed() < Duration::from_millis(500) {
            return;
        }
        let (x, y) = self.text_point(start);
        if let Some(layout) = &self.text_layout {
            self.selection = Some(layout.select_word_at(x, y));
            self.selection_handles = true;
            self.text_gesture = Some(TextGesture::TouchSelection);
        }
    }
}

impl ToastOverlay {
    #[cfg(all(target_arch = "wasm32", feature = "web-text-assets"))]
    pub(crate) fn invalidate_text_layout(&mut self) {
        if let Some(detail) = &mut self.toast_detail {
            detail.measurements = None;
            detail.layout_key = None;
            detail.text_layout = None;
        }
    }

    pub(super) fn finish_toast_copy_request(&mut self) {
        if let Some(detail) = &mut self.toast_detail {
            detail.copy_pending = false;
        }
    }

    pub(super) fn toast_detail_semantic_action(
        &mut self,
        id: u64,
        action: ToastOverlayAction,
        theme: &Theme,
    ) -> bool {
        let target = match id {
            DETAIL_CLOSE => DetailTarget::Close,
            DETAIL_MESSAGE => DetailTarget::Message,
            DETAIL_COPY => DetailTarget::Copy,
            DETAIL_COPY_SELECTION => DetailTarget::CopySelection,
            DETAIL_ROOT => return self.toast_detail.is_some(),
            _ => return self.toast_detail.is_some(),
        };
        let Some(detail) = self.toast_detail.as_mut() else {
            return false;
        };
        if !detail.detail_interactive() {
            return true;
        }
        detail.focus = target;
        if matches!(action, ToastOverlayAction::Click) {
            self.toast_detail_input(
                &Input::Key {
                    key: KeyInput::Enter,
                    shift: false,
                    shortcut: false,
                },
                false,
                theme,
            );
        }
        true
    }

    pub(super) fn open_toast_detail(
        &mut self,
        id: u64,
        source: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
    ) {
        let controller = self.toasts.controller().clone();
        match self.toast_host.activate(&controller.borrow(), id) {
            Some(ToastAction::OpenDetail(_)) => {}
            Some(ToastAction::Custom(_)) => {
                self.toast_custom_actions.push_back(id);
                return;
            }
            _ => return,
        }
        let Some(data) = controller
            .borrow()
            .items()
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            self.toast_host.resume(id);
            return;
        };
        let mut card = AppSeamlessCard::default();
        card.max_width = 620.0;
        card.max_height = 520.0;
        let viewport = self.viewport;
        if !card.open(
            source,
            viewport,
            ViewportInsets::default(),
            theme.config.reduce_motion,
        ) {
            self.toast_host.resume(id);
            return;
        }
        let mut measurements = None;
        let geometry = ToastDetailGeometry::measure(
            &card,
            &data.title,
            &data.message,
            theme,
            self.desktop_layout,
            text,
            &mut measurements,
        );
        self.toast_detail = Some(ToastDetail {
            data,
            card,
            geometry,
            measurements,
            pressed: None,
            focus: DetailTarget::Close,
            selection: None,
            text_layout: None,
            layout_key: None,
            text_gesture: None,
            selection_handles: false,
            last_mouse_click: None,
            scroll: 0.0,
            max_scroll: 0.0,
            copy_pending: false,
            backdrop_status: BackdropStatus::NotNeeded,
        });
    }

    pub(super) fn toast_detail_input(&mut self, input: &Input, touch: bool, theme: &Theme) -> bool {
        let Some(detail) = self.toast_detail.as_mut() else {
            return false;
        };
        let reduced = theme.config.reduce_motion;
        let detail_interactive = detail.detail_interactive();
        let mut command = None;
        match *input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                let point = Point::new(f64::from(x), f64::from(y));
                let target = detail.target(point);
                if !detail_interactive && target != DetailTarget::Barrier {
                    detail.pressed = None;
                    return true;
                }
                detail.pressed = Some(target);
                if target == DetailTarget::Message {
                    detail.focus = target;
                    detail.start_text_pointer(point, touch);
                }
            }
            Input::Pointer { x, y } if detail_interactive => {
                detail.move_text_pointer(Point::new(f64::from(x), f64::from(y)))
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            } => {
                let target = detail.target(Point::new(f64::from(x), f64::from(y)));
                if !detail_interactive && target != DetailTarget::Barrier {
                    detail.pressed = None;
                    detail.text_gesture = None;
                    return true;
                }
                detail.activate_long_press();
                let gesture = detail.text_gesture.take();
                if matches!(gesture, Some(TextGesture::TouchPending { .. })) {
                    detail.selection = None;
                    detail.selection_handles = false;
                }
                if gesture.is_none() && detail.pressed == Some(target) {
                    command = Some(target);
                }
                detail.pressed = None;
            }
            Input::PointerCancel => {
                detail.pressed = None;
                detail.text_gesture = None;
            }
            Input::LoseFocus => {
                detail.pressed = None;
                detail.text_gesture = None;
                return false;
            }
            Input::Scroll { x, y, delta } if detail_interactive => {
                if detail
                    .geometry
                    .message
                    .contains(Point::new(f64::from(x), f64::from(y)))
                {
                    detail.scroll =
                        (detail.scroll + f64::from(delta)).clamp(0.0, detail.max_scroll);
                }
            }
            Input::Key {
                key: KeyInput::Escape,
                ..
            } => command = Some(DetailTarget::Close),
            Input::Key { .. } if !detail_interactive => {}
            Input::Key {
                key: KeyInput::A,
                shortcut: true,
                ..
            } => {
                detail.focus = DetailTarget::Message;
                if let Some(layout) = &detail.text_layout {
                    detail.selection = Some(layout.select_all());
                    detail.selection_handles = touch;
                }
            }
            Input::Key {
                key: KeyInput::C,
                shortcut: true,
                ..
            } if detail.focus == DetailTarget::Message => {
                if let Some(range) = detail.selection.map(ParagraphSelection::range) {
                    if !range.is_empty() {
                        self.toast_copy_requests.push_back(ToastCopyRequest {
                            text: detail.data.message[range].to_owned(),
                            notify_on_success: false,
                        });
                        detail.copy_pending = true;
                    }
                }
            }
            Input::Key {
                key:
                    key @ (KeyInput::Left
                    | KeyInput::Right
                    | KeyInput::Up
                    | KeyInput::Down
                    | KeyInput::Home
                    | KeyInput::End),
                shift,
                ..
            } if detail.focus == DetailTarget::Message => {
                if let Some(layout) = &detail.text_layout {
                    let selection = detail
                        .selection
                        .unwrap_or_else(|| layout.select_at(0.0, 0.0));
                    let motion = match key {
                        KeyInput::Left => SelectionMotion::Left,
                        KeyInput::Right => SelectionMotion::Right,
                        KeyInput::Up => SelectionMotion::Up,
                        KeyInput::Down => SelectionMotion::Down,
                        KeyInput::Home => SelectionMotion::LineStart,
                        KeyInput::End => SelectionMotion::LineEnd,
                        _ => unreachable!(),
                    };
                    detail.selection = Some(layout.move_selection(selection, motion, shift));
                    detail.selection_handles = false;
                }
            }
            Input::Key {
                key: KeyInput::Tab,
                shift,
                ..
            } => {
                detail.focus = match (detail.focus, shift) {
                    (DetailTarget::Close, false) | (DetailTarget::Copy, true) => {
                        DetailTarget::Message
                    }
                    (DetailTarget::Message, false) | (DetailTarget::Close, true) => {
                        DetailTarget::Copy
                    }
                    _ => DetailTarget::Close,
                };
            }
            Input::Key {
                key: KeyInput::Enter | KeyInput::Space,
                ..
            } => command = Some(detail.focus),
            _ => {}
        }
        if let Some(target) = command {
            match target {
                DetailTarget::Close | DetailTarget::Barrier => {
                    if detail.card.dismiss(reduced) == Some(SeamlessEvent::Closed) {
                        let id = detail.data.id;
                        self.toast_detail = None;
                        self.toast_host.resume(id);
                    }
                }
                DetailTarget::Copy => {
                    self.toast_copy_requests.push_back(ToastCopyRequest {
                        text: detail.data.message.clone(),
                        notify_on_success: true,
                    });
                    detail.copy_pending = true;
                    detail.focus = target;
                }
                DetailTarget::CopySelection => {
                    if let Some(range) = detail.selection.map(ParagraphSelection::range) {
                        if !range.is_empty() {
                            self.toast_copy_requests.push_back(ToastCopyRequest {
                                text: detail.data.message[range].to_owned(),
                                notify_on_success: false,
                            });
                            detail.copy_pending = true;
                        }
                    }
                    detail.focus = target;
                }
                DetailTarget::Message => detail.focus = target,
            }
        }
        true
    }

    pub fn paint_detail(
        &mut self,
        scene: &mut Scene,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.update_detail(Some(scene), viewport, theme, text, elapsed);
    }

    pub(super) fn update_detail(
        &mut self,
        scene: Option<&mut Scene>,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.viewport = viewport;
        let Some(detail) = self.toast_detail.as_mut() else {
            return;
        };
        let reduced = theme.config.reduce_motion;
        let viewport = self.viewport;
        detail
            .card
            .update_viewport(viewport, ViewportInsets::default());
        if detail.card.advance(elapsed.as_secs_f64(), reduced) == Some(SeamlessEvent::Closed) {
            let id = detail.data.id;
            self.toast_detail = None;
            self.toast_host.resume(id);
            return;
        }
        detail.geometry = ToastDetailGeometry::measure(
            &detail.card,
            &detail.data.title,
            &detail.data.message,
            theme,
            self.desktop_layout,
            text,
            &mut detail.measurements,
        );
        let geometry = detail.geometry;
        let message_bounds = geometry.message;
        let typography = detail_typography(theme, self.desktop_layout);
        let body_style = typography.body;
        let title_style = typography.title;
        let label_style = typography.label;
        let layout_key = (body_style, message_bounds.width() as f32);
        if detail.layout_key != Some(layout_key) {
            detail.text_layout = Some(text.layout_selectable_paragraph(
                &detail.data.message,
                body_style,
                layout_key.1,
            ));
            detail.layout_key = Some(layout_key);
        }
        detail.activate_long_press();
        let message_height = detail
            .text_layout
            .as_ref()
            .map_or(0.0, ParagraphLayout::height);
        detail.max_scroll = (f64::from(message_height) - message_bounds.height()).max(0.0);
        detail.scroll = detail.scroll.min(detail.max_scroll);
        let Some(scene) = scene else {
            return;
        };
        let data = detail.data.clone();
        let selected_rects = detail
            .selection
            .and_then(|selection| {
                detail
                    .text_layout
                    .as_ref()
                    .map(|layout| layout.selection_rects(selection))
            })
            .unwrap_or_default();
        let handles = if detail.selection_handles {
            detail.selection.and_then(|selection| {
                if selection.range().is_empty() {
                    return None;
                }
                detail
                    .text_layout
                    .as_ref()
                    .map(|layout| layout.selection_handles(selection))
            })
        } else {
            None
        };
        let scroll = detail.scroll;
        let copy_pending = detail.copy_pending;
        let selection_copy = detail.selection_copy_bounds();
        let mut source_host = self.toast_host.clone();
        source_host.resume(data.id);
        let controller = self.toasts.controller().borrow();
        let colors = toast_colors(theme);
        let text_scale = theme.text_dp(14.0) / 14.0;
        let text_renderer = text;
        let mut measure = |text: &str, style| {
            let metrics = text_renderer.measure_styled_text(text, style);
            ui_render::Size::new(f64::from(metrics.width), f64::from(metrics.height.ceil()))
        };
        detail.backdrop_status = detail.card.paint(
            scene,
            SeamlessColors {
                surface_container_high: theme.color(ColorRole::SurfaceContainerHigh),
                scrim: theme.color(ColorRole::Scrim),
                shadow: theme.color(ColorRole::Shadow),
            },
            None,
            |scene, rect| {
                source_host.paint_styled(
                    scene,
                    &controller,
                    ToastLayout {
                        id: data.id,
                        placement: data.placement,
                        rect,
                        // The shared surface clips the source visual and its shadow.
                        clip: viewport,
                    },
                    colors,
                    false,
                    text_scale,
                    &mut measure,
                    &mut paint_toast_icon,
                );
            },
            |scene, _rect| {
                paint_toast_icon(
                    scene,
                    data.placement,
                    geometry.placement_icon,
                    theme.color(ColorRole::Primary),
                );
                // Flutter's Material 3 text roles retain even leading in the desktop ramp.
                scene.styled_text_in_direction_with_platform_even_leading(
                    Point::new(geometry.title.x0, geometry.title.y0),
                    &data.title,
                    title_style,
                    Some(geometry.title.width() as f32),
                    TextDirection::Auto,
                    theme.color(ColorRole::OnSurface),
                );
                paint_toast_detail_icon(
                    scene,
                    ToastDetailIcon::Close,
                    geometry.close_icon,
                    theme.color(ColorRole::OnSurfaceVariant),
                );
                let body = geometry.message;
                scene.push_clip(body);
                for selected in &selected_rects {
                    scene.fill_rect(
                        Rect::new(
                            body.x0 + selected.x0,
                            body.y0 + selected.y0 - scroll,
                            body.x0 + selected.x1,
                            body.y0 + selected.y1 - scroll,
                        ),
                        0.0,
                        theme.color(ColorRole::Primary).with_alpha(0.4),
                    );
                }
                scene.styled_text_in_direction_with_platform_even_leading(
                    Point::new(body.x0, body.y0 - scroll),
                    &data.message,
                    body_style,
                    Some(body.width() as f32),
                    TextDirection::Auto,
                    theme.color(ColorRole::OnSurface),
                );
                scene.pop_clip();
                if let Some((anchor, focus)) = handles {
                    for handle in [anchor, focus] {
                        let x = body.x0 + handle.x0;
                        let y = body.y0 + handle.y1 - scroll;
                        if y >= body.y0 && y <= body.y1 {
                            scene.fill_rect(
                                Rect::new(x - 1.0, y - 4.0, x + 1.0, y + 5.0),
                                0.0,
                                theme.color(ColorRole::Primary),
                            );
                            scene.fill_rect(
                                Rect::new(x - 6.0, y + 2.0, x + 6.0, y + 14.0),
                                6.0,
                                theme.color(ColorRole::Primary),
                            );
                        }
                    }
                }
                if let Some(toolbar) = selection_copy {
                    scene.fill_rect(
                        toolbar,
                        8.0,
                        theme.color(ColorRole::SurfaceContainerHighest),
                    );
                    scene.text(
                        Point::new(toolbar.x0 + 14.0, toolbar.y0 + 8.0),
                        "复制选区",
                        theme.text_dp(14.0),
                        theme.color(ColorRole::OnSurface),
                    );
                }
                let copy = geometry.copy;
                scene.fill_rounded_rect(copy, copy.height() / 2.0, theme.color(ColorRole::Primary));
                paint_toast_detail_icon(
                    scene,
                    ToastDetailIcon::CopyAll,
                    geometry.copy_icon,
                    theme.color(ColorRole::OnPrimary),
                );
                scene.styled_text_with_platform_proportional_leading(
                    Point::new(geometry.copy_label.x0, geometry.copy_label.y0),
                    "一键复制",
                    label_style,
                    theme.color(ColorRole::OnPrimary),
                );
                if copy_pending {
                    scene.text(
                        Point::new(geometry.content.x0 + 24.0, copy.y0 + 8.0),
                        "正在复制",
                        theme.text_dp(12.0),
                        theme.color(ColorRole::OnSurfaceVariant),
                    );
                }
            },
        );
    }
}

#[cfg(test)]
mod acceptance {
    use super::*;

    #[test]
    fn toast_detail_filters_the_showcase_backdrop_and_copies_actual_ranges() {
        let mut app = ToastOverlay::new(true);
        let mut text = CpuRenderer::new();
        let viewport = Rect::new(0.0, 0.0, 1301.0, 855.0);
        app.viewport = viewport;
        let theme = Theme::new(ui_material3::ThemeConfig {
            reduce_motion: true,
            ..Default::default()
        });
        let message = "alpha beta\n第二行";
        let id = app.toasts.controller().borrow_mut().show(message);
        app.paint_toasts(
            &mut Scene::default(),
            viewport,
            &theme,
            &mut text,
            Duration::ZERO,
        );
        let toast_id = TOAST_BIT | id;
        assert!(app.semantic_action(toast_id, ToastOverlayAction::Focus, &theme, &mut text));
        assert_eq!(app.focus_id(), Some(toast_id));
        app.clear_focus();
        assert_eq!(app.focus_id(), None);
        assert!(app.semantic_action(toast_id, ToastOverlayAction::Focus, &theme, &mut text));
        assert!(app.input(
            &Input::Key {
                key: KeyInput::Enter,
                shortcut: false,
                shift: false,
            },
            false,
            &theme,
            &mut text,
        ));
        assert!(app.is_modal());
        let mut frame = Scene::default();
        let width = viewport.width();
        let height = viewport.height();
        frame.fill_rect(
            Rect::new(0.0, 0.0, 128.0, height),
            0.0,
            ui_render::Color::rgb(255, 0, 0),
        );
        frame.fill_rect(
            Rect::new(128.0, 0.0, width, height),
            0.0,
            ui_render::Color::rgb(0, 255, 0),
        );
        let mut background = frame.clone();
        background.backdrop_blur(
            Rect::new(0.0, 0.0, width, height),
            8.0,
            theme.color(ColorRole::Scrim).with_alpha(0.30),
        );
        app.paint_detail(&mut frame, viewport, &theme, &mut text, Duration::ZERO);
        assert_eq!(app.backdrop_status(), Some(BackdropStatus::Applied));
        let rendered = text
            .render(&frame, width as u32, height as u32, 1.0)
            .unwrap();
        let reference_background = text
            .render(&background, width as u32, height as u32, 1.0)
            .unwrap();
        let panel = app.toast_detail.as_ref().unwrap().bounds();
        let panel_pixels = Rect::new(
            panel.x0.floor(),
            panel.y0.floor(),
            panel.x1.ceil(),
            panel.y1.ceil(),
        );
        for (i, (actual, expected)) in rendered
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference_background.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            let position = Point::new(
                (i % width as usize) as f64 + 0.5,
                (i / width as usize) as f64 + 0.5,
            );
            if !panel_pixels.contains(position) {
                assert_eq!(actual, expected, "outside Toast detail at {position:?}");
            }
        }
        let edge = (20 * width as usize + 127) * 4;
        assert!(rendered.rgba[edge] > 0 && rendered.rgba[edge + 1] > 0);
        let body = app.toast_detail.as_ref().unwrap().geometry.message;
        let style = detail_text_style(&theme, AppDesktopDensity::BODY_LARGE, 400.0);
        let alpha_width = f64::from(text.measure_styled_text("alpha", style).width);
        let start = (body.x0 + 1.0, body.y0 + 10.0);
        let end = (body.x0 + alpha_width, body.y0 + 10.0);
        let pointer = |point: (f64, f64), phase| Input::PointerButton {
            x: point.0 as f32,
            y: point.1 as f32,
            phase,
        };
        app.toast_detail_input(&pointer(start, Phase::Down), false, &theme);
        app.toast_detail_input(
            &Input::Pointer {
                x: end.0 as f32,
                y: end.1 as f32,
            },
            false,
            &theme,
        );
        app.toast_detail_input(&pointer(end, Phase::Up), false, &theme);
        app.toast_detail_input(
            &Input::Key {
                key: KeyInput::C,
                shortcut: true,
                shift: false,
            },
            false,
            &theme,
        );
        let copy = app.take_copy_request().expect("selected copy");
        assert_eq!(copy.text, "alpha");
        assert!(!copy.notify_on_success);
        app.finish_toast_copy_request();
        assert!(!app.toast_detail.as_ref().unwrap().copy_pending);

        app.toast_detail_input(&pointer(start, Phase::Down), true, &theme);
        if let Some(detail) = &mut app.toast_detail {
            detail.text_gesture = Some(TextGesture::TouchPending {
                at: Instant::now() - Duration::from_millis(600),
                start: Point::new(start.0, start.1),
            });
        }
        app.paint_detail(
            &mut Scene::default(),
            viewport,
            &theme,
            &mut text,
            Duration::ZERO,
        );
        app.toast_detail_input(&pointer(start, Phase::Up), true, &theme);
        let detail = app.toast_detail.as_ref().unwrap();
        let selected = detail.selection.unwrap().range();
        assert_eq!(&message[selected], "alpha");
        assert!(detail.selection_handles);

        let toolbar = detail
            .selection_copy_bounds()
            .expect("touch selection toolbar");
        let selection_copy = (
            (toolbar.x0 + toolbar.x1) / 2.0,
            (toolbar.y0 + toolbar.y1) / 2.0,
        );
        app.toast_detail_input(&pointer(selection_copy, Phase::Down), true, &theme);
        app.toast_detail_input(&pointer(selection_copy, Phase::Up), true, &theme);
        let copy = app.take_copy_request().expect("touch selected copy");
        assert_eq!(copy.text, "alpha");
        assert!(!copy.notify_on_success);
        app.finish_toast_copy_request();

        let detail = app.toast_detail.as_ref().unwrap();
        let copy_bounds = detail.geometry.copy;
        let copy_point = (
            (copy_bounds.x0 + copy_bounds.x1) / 2.0,
            (copy_bounds.y0 + copy_bounds.y1) / 2.0,
        );
        app.toast_detail_input(&pointer(copy_point, Phase::Down), true, &theme);
        app.toast_detail_input(&pointer(copy_point, Phase::Up), true, &theme);
        let copy = app.take_copy_request().expect("copy all");
        assert_eq!(copy.text, message);
        assert!(copy.notify_on_success);

        let original_body = app.toast_detail.as_ref().unwrap().geometry.message;
        let detail = app.toast_detail.as_mut().unwrap();
        detail.data.title = "A longer title ".repeat(24);
        detail.data.message = "Scrollable notification content.\n".repeat(64);
        detail.measurements = None;
        detail.layout_key = None;
        app.paint_detail(
            &mut Scene::default(),
            viewport,
            &theme,
            &mut text,
            Duration::ZERO,
        );
        let detail = app.toast_detail.as_ref().unwrap();
        assert!(detail.geometry.title.height() > 32.0);
        assert!(detail.geometry.message.y0 > original_body.y0);
        let mut nodes = Vec::new();
        detail.append_semantics(&mut nodes);
        let message_node = nodes.iter().find(|node| node.id == DETAIL_MESSAGE).unwrap();
        assert_eq!(message_node.bounds.x0, detail.geometry.message.x0);
        assert_eq!(message_node.bounds.y0, detail.geometry.message.y0);
        assert_eq!(message_node.bounds.width(), detail.geometry.message.width());
        assert_eq!(
            message_node.bounds.height(),
            detail.geometry.message.height()
        );
        assert!(matches!(
            detail.target(detail.geometry.copy.center()),
            DetailTarget::Copy
        ));
        assert!(detail.max_scroll > 48.0);
        let close = detail.geometry.close.center();
        let scroll_point = detail.geometry.message.center();
        app.toast_detail_input(
            &Input::Scroll {
                x: close.x as f32,
                y: close.y as f32,
                delta: 48.0,
            },
            false,
            &theme,
        );
        assert_eq!(app.toast_detail.as_ref().unwrap().scroll, 0.0);
        app.toast_detail_input(
            &Input::Scroll {
                x: scroll_point.x as f32,
                y: scroll_point.y as f32,
                delta: 48.0,
            },
            false,
            &theme,
        );
        assert_eq!(app.toast_detail.as_ref().unwrap().scroll, 48.0);
        app.set_desktop_layout(false);
        app.paint_detail(
            &mut Scene::default(),
            viewport,
            &theme,
            &mut text,
            Duration::ZERO,
        );
        let detail = app.toast_detail.as_ref().unwrap();
        assert!(!detail.measurements.unwrap().desktop_layout);
        assert_eq!(
            detail.layout_key.unwrap().0,
            detail_typography(&theme, false).body
        );
        let geometry = detail.geometry;
        assert_eq!(geometry.close.width(), 48.0);
        assert_eq!(geometry.close.height(), 48.0);
        assert_eq!(geometry.close_icon.width(), 24.0);
        assert_eq!(geometry.copy.height(), 40.0);
        assert_eq!(geometry.copy_hit.height(), 48.0);
        assert!(matches!(
            detail.target(Point::new(geometry.close.x0 + 1.0, geometry.close.y0 + 1.0)),
            DetailTarget::Close
        ));
        assert!(matches!(
            detail.target(Point::new(
                geometry.copy_hit.x0 + 1.0,
                geometry.copy_hit.y0 + 1.0
            )),
            DetailTarget::Copy
        ));
    }
}
