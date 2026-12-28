//! Retained, controlled file-picker modal and its host request/response bridge.

use std::fmt;

use ui_core::{
    AbsolutePosition, AttachedSurface, ButtonStyle, ButtonVisual, ColorRole, Command, CornerRadii,
    Direction, Input, KeyInput, Layout, MaterialIcon, PhysicalShadow, Size, TextFormat,
    TextOverflow, UiTree, View, Widget, model::HitTargetStyle,
};
use ui_render::Rect;

use super::{
    AppFileBrowserPlatform, AppFileEntry, AppFilePickerButton, AppFilePickerDialog,
    AppFilePickerMotion, DESKTOP, ENTRY_HEIGHT, FileBrowserRequest, FileBrowserResponse,
    ROOT_HEADER, ROOT_HEIGHT, file_metadata,
};
use crate::controls::geometry::ViewportInsets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PickerMenu {
    Root,
    Filter,
}

/// Execute this on a host worker; it carries a modal-session generation.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePickerWork {
    pub session_id: u64,
    pub request: FileBrowserRequest,
}

/// Return this to `AppFilePickerButton::apply_reply` on the UI thread.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePickerReply {
    pub session_id: u64,
    pub response: FileBrowserResponse,
}

#[derive(Clone, PartialEq)]
pub enum FilePickerEvent {
    Request(FilePickerWork),
    Selected(AppFileEntry),
    Cancelled,
    /// An unrelated command from the uncovered host tree.
    Host(Command),
}

// The host may log events; do not include a file path in their Debug output.
impl fmt::Debug for FilePickerWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePickerWork")
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for FilePickerReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePickerReply")
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for FilePickerEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(work) => f.debug_tuple("Request").field(work).finish(),
            Self::Selected(_) => f.write_str("Selected(..)"),
            Self::Cancelled => f.write_str("Cancelled"),
            Self::Host(_) => f.write_str("Host(..)"),
        }
    }
}

impl FilePickerWork {
    pub fn execute(self, platform: &mut impl AppFileBrowserPlatform) -> FilePickerReply {
        FilePickerReply {
            session_id: self.session_id,
            response: self.request.execute(platform),
        }
    }
}

impl AppFilePickerButton {
    /// Source trigger: its selection remains controlled by the host.
    pub fn trigger_view(&self, base: &str) -> View {
        self.trigger_view_with_motion(base, None)
    }

    /// Retain the confirmed tap under the route as the modal slides in.
    pub fn trigger_view_with_motion(
        &self,
        base: &str,
        motion: Option<&AppFilePickerMotion>,
    ) -> View {
        let value = self
            .value
            .as_ref()
            .map_or(self.empty_label.as_str(), |entry| entry.name.as_str());
        let opening = self.dialog.is_some() && motion.is_none_or(AppFilePickerMotion::visible);
        let disabled = !self.enabled || opening;
        let transition = motion.filter(|m| m.trigger_animating());
        let mut ink = HitTargetStyle::new(
            ColorRole::Primary,
            if DESKTOP { 24.0 } else { 28.0 },
            0.08,
            0.1,
            0.1,
        )
        .with_keyboard_focus_only()
        .with_ink_overlay(ColorRole::Primary, 26);
        if let Some(m) = transition
            && let Some((point, size)) = m.tap.or_else(|| {
                self.dialog
                    .as_ref()
                    .filter(|_| m.visible())
                    .and_then(|d| d.trigger_tap)
            })
        {
            let elapsed = if m.tap.is_some() {
                m.ripple_elapsed.as_secs_f64()
            } else {
                m.trigger_elapsed.as_secs_f64()
            };
            ink.ink_ripple = crate::motion::confirmed_ripple(
                point,
                elapsed,
                f64::from(size.width),
                f64::from(size.height),
            );
        }
        let height = if DESKTOP { 48.0 } else { 56.0 };
        let mut action = View::new(
            format!("{base}/trigger"),
            Widget::HitTarget {
                label: self.browse_label.clone(),
            },
        )
        .with_layout(Layout {
            height: Some(height),
            ..Default::default()
        })
        .with_hit_target_style(ink)
        .disabled(!self.enabled);
        if opening {
            action = action.with_input_excluded();
        }
        if let Some(entry) = &self.value {
            action = action.with_semantic_value(entry.path.clone());
        }
        let spacer = |name: &str, width| {
            View::group(format!("{base}/{name}"), []).with_layout(Layout {
                width: Some(width),
                ..Default::default()
            })
        };
        let glyph = |name: &str, data, size| {
            icon(
                format!("{base}/{name}"),
                data,
                size,
                if disabled {
                    ColorRole::OnSurface
                } else {
                    ColorRole::Primary
                },
            )
            .disabled(disabled)
        };
        let title = if DESKTOP { 13.0 } else { 14.0 };
        let labels = View::group(
            format!("{base}/trigger-labels"),
            [
                text(
                    format!("{base}/trigger-title"),
                    &self.browse_label,
                    title,
                    ColorRole::OnSurface,
                )
                .with_layout(Layout {
                    height: Some(if DESKTOP { 18.0 } else { 20.0 }),
                    ..Default::default()
                }),
                text(
                    format!("{base}/trigger-value"),
                    value,
                    12.0,
                    ColorRole::OnSurfaceVariant,
                )
                .with_layout(Layout {
                    height: Some(16.0),
                    ..Default::default()
                }),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            gap: 2.0,
            height: Some(if DESKTOP { 36.0 } else { 38.0 }),
            ..Default::default()
        });
        let contents = View::group(
            format!("{base}/trigger-content"),
            [
                spacer("leading-space", 16.0),
                glyph("trigger-icon", MaterialIcon::FolderOpenRounded, 20.0),
                spacer("icon-gap", 12.0),
                labels,
                spacer("arrow-gap", 8.0),
                glyph("trigger-arrow", MaterialIcon::ChevronRightRounded, 18.0),
                spacer("trailing-space", 16.0),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(height),
            ..Default::default()
        })
        .with_semantics_excluded()
        .with_input_excluded();
        // Only an inactive trigger can be removed from flex layout. Keep
        // its explicitly styled labels outside the inherited disabled tint.
        let children = if !self.enabled {
            action.layout.absolute = Some(AbsolutePosition::default());
            vec![action, contents]
        } else {
            vec![action.with_children([contents])]
        };
        View::new(
            format!("{base}/trigger-surface"),
            Widget::Surface {
                color: ColorRole::Surface,
                radius: height / 2.0,
            },
        )
        .with_layout(Layout {
            height: Some(height),
            ..Default::default()
        })
        .with_surface_alpha(0.0)
        .with_surface_border(
            if disabled {
                ColorRole::OnSurface
            } else {
                ColorRole::Outline
            },
            1.0,
            if disabled { 0.12 } else { 1.0 },
        )
        .with_children(children)
    }

    /// Wrap the host tree to create a modal. Reconcile after every event/reply.
    /// Route input through `dispatch_input` so wheel events cannot reach the
    /// covered host and keyboard traversal remains in an open dropdown.
    pub fn mount(&self, base: &str, host: View, viewport: Size, desktop: bool) -> View {
        self.mount_with_motion(base, host, viewport, desktop, None)
    }

    /// Keep the modal mounted until a closing transition reaches its endpoint.
    pub fn mount_with_motion(
        &self,
        base: &str,
        host: View,
        viewport: Size,
        desktop: bool,
        motion: Option<&AppFilePickerMotion>,
    ) -> View {
        self.mount_in_window(base, host, viewport, desktop, motion, false)
    }

    /// Set transparent_window only while the host actually presents a native backdrop.
    pub fn mount_in_window(
        &self,
        base: &str,
        mut host: View,
        viewport: Size,
        desktop: bool,
        motion: Option<&AppFilePickerMotion>,
        transparent_window: bool,
    ) -> View {
        host.layout.width = Some(viewport.width);
        host.layout.height = Some(viewport.height);
        host.layout.absolute = Some(AbsolutePosition {
            left: 0.0,
            top: 0.0,
        });
        if self.dialog.is_some() {
            host = host.with_semantics_excluded().with_input_excluded();
        }
        let mut children = vec![host];
        if let Some(dialog) = &self.dialog {
            let screen = Rect::new(
                0.0,
                0.0,
                f64::from(viewport.width),
                f64::from(viewport.height),
            );
            let body = dialog_bounds(screen, desktop);
            let layout = dialog.layout(body, screen);
            let opacity = motion.map_or(1.0, AppFilePickerMotion::opacity);
            let barrier =
                crate::controls::AppMaterialDialogModal::app_barrier_color(transparent_window);
            let dim = motion.map_or(1.0, AppFilePickerMotion::barrier_opacity);
            children.push(
                surface_at(format!("{base}/barrier"), ColorRole::Scrim, 0.0, screen)
                    .with_surface_color(barrier)
                    .with_surface_alpha(dim * (f32::from(barrier[3]) / 255.0)),
            );
            let mut content = dialog_view(dialog, base, screen, body, desktop, motion);
            if desktop {
                content.layout.absolute = Some(AbsolutePosition::default());
                let slide = motion.map_or(0.0, |m| (m.spatial() - 1.0) * screen.height());
                let mut chrome = surface_at(
                    format!("{base}/chrome"),
                    ColorRole::Surface,
                    28.0,
                    Rect::from_origin_size((0.0, 0.0), body.size()),
                )
                .with_physical_shadow(PhysicalShadow {
                    elevation: 6.0,
                    color: ColorRole::Shadow,
                    alpha: 1.0,
                    transparent_occluder: false,
                })
                .with_attached_surface(AttachedSurface {
                    connection_radius: 23.0_f64.min(screen.width() / 4.0),
                    bottom_radius: 28.0,
                    connect_left: true,
                    connect_right: true,
                })
                // RenderPhysicalShape shifts its local path before drawing the shadow.
                .with_attached_recording_offset(-body.x0 as f32, -slide as f32)
                .with_children([content]);
                let remainder = (slide - f64::from(slide as f32)) as f32;
                if remainder != 0.0 {
                    chrome = chrome.with_translation(0.0, remainder);
                }
                content = View::group(format!("{base}/route-body"), [chrome]).with_layout(at(body));
            }
            let mut foreground = vec![content];
            if let Some(menu) = dialog.menu {
                // The menu's outside tap only closes the dropdown, not the dialog.
                foreground.push(
                    View::new(
                        format!("{base}/menu-dismiss"),
                        Widget::HitTarget {
                            label: "关闭菜单".into(),
                        },
                    )
                    .with_layout(at(screen)),
                );
                if let Some((rect, items)) = menu_items(dialog, base, menu, layout, screen) {
                    let list = View::new(format!("{base}/menu-scroll"), Widget::Scroll)
                        .with_layout(Layout {
                            width: Some(rect.width() as f32),
                            height: Some(rect.height() as f32),
                            padding: 4.0,
                            ..Layout::default()
                        })
                        .with_children(items);
                    foreground.push(
                        surface_at(
                            format!("{base}/menu-surface"),
                            ColorRole::SurfaceContainerHigh,
                            3.0,
                            rect,
                        )
                        .with_clip_radii(CornerRadii {
                            top_left: 3.0,
                            top_right: 3.0,
                            bottom_right: 3.0,
                            bottom_left: 3.0,
                        })
                        .with_children([list]),
                    );
                }
            }
            let mut layer =
                View::group(format!("{base}/motion"), foreground).with_layout(at(screen));
            if let Some(motion) = motion {
                let spatial = motion.spatial();
                if desktop {
                    layer =
                        layer.with_translation(0.0, (-(1.0 - spatial) * screen.height()) as f32);
                } else {
                    let scale = (0.8 + 0.2 * spatial) as f32;
                    layer =
                        layer.with_scale(scale, scale, viewport.width / 2.0, viewport.height / 2.0);
                }
                if opacity < 1.0 {
                    layer = layer.with_opacity(opacity);
                }
                if !motion.visible() {
                    layer = layer.with_input_excluded().with_semantics_excluded();
                }
            }
            children.push(layer);
        }
        View::group(format!("{base}/modal-root"), children)
            .with_layout(Layout {
                width: Some(viewport.width),
                height: Some(viewport.height),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }

    /// Apply after first mounting the dialog or opening a dropdown, not on
    /// every rebuild; ordinary focus remains owned by UiTree.
    pub fn desired_focus_key(&self, base: &str) -> Option<String> {
        let dialog = self.dialog.as_ref()?;
        Some(match dialog.menu {
            Some(PickerMenu::Root) => format!("{base}/menu-root/{}", dialog.menu_focus),
            Some(PickerMenu::Filter) => format!("{base}/menu-filter/{}", dialog.menu_focus),
            None => format!("{base}/cancel"),
        })
    }

    fn work(&self, request: FileBrowserRequest) -> FilePickerEvent {
        FilePickerEvent::Request(FilePickerWork {
            session_id: self.dialog.as_ref().expect("open picker").session_id,
            request,
        })
    }

    pub fn apply_reply(&mut self, reply: FilePickerReply) -> Vec<FilePickerEvent> {
        let Some(dialog) = self
            .dialog
            .as_mut()
            .filter(|dialog| dialog.session_id == reply.session_id)
        else {
            return Vec::new();
        };
        let next = dialog.apply(reply.response);
        next.into_iter().map(|request| self.work(request)).collect()
    }

    /// System navigation may pop the route even though its barrier is not dismissible.
    /// `Some` means the route consumed the platform back request, even when
    /// it only closed a dropdown and produced no application event.
    pub fn handle_system_back(&mut self) -> Option<Vec<FilePickerEvent>> {
        let dialog = self.dialog.as_mut()?;
        if dialog.menu.take().is_some() {
            return Some(Vec::new());
        }
        self.cancel();
        Some(vec![FilePickerEvent::Cancelled])
    }

    /// Consume a UiTree activation and return platform work or the final result.
    pub fn handle_command(&mut self, base: &str, command: &Command) -> Vec<FilePickerEvent> {
        let Command::Click { key } = command else {
            return if self.dialog.is_none() {
                vec![FilePickerEvent::Host(command.clone())]
            } else {
                Vec::new()
            };
        };
        if key == &format!("{base}/trigger") {
            let requests = self.open();
            return requests
                .into_iter()
                .map(|request| self.work(request))
                .collect();
        }
        let Some(dialog) = self.dialog.as_mut() else {
            return vec![FilePickerEvent::Host(command.clone())];
        };
        if key == &format!("{base}/cancel") || key == &format!("{base}/close") {
            self.cancel();
            return vec![FilePickerEvent::Cancelled];
        }
        if key == &format!("{base}/select") {
            return self
                .confirm()
                .map(FilePickerEvent::Selected)
                .into_iter()
                .collect();
        }
        if key == &format!("{base}/menu-dismiss") {
            dialog.menu = None;
            return Vec::new();
        }
        if key == &format!("{base}/root-trigger") {
            dialog.menu = Some(PickerMenu::Root);
            dialog.menu_focus = dialog
                .roots
                .iter()
                .position(|root| Some(root) == dialog.current_path.as_ref())
                .unwrap_or(0);
            return Vec::new();
        }
        if key == &format!("{base}/filter-trigger") {
            dialog.menu = Some(PickerMenu::Filter);
            dialog.menu_focus = dialog.filter_index;
            return Vec::new();
        }
        if key == &format!("{base}/up") {
            let request = dialog.go_up();
            return request
                .into_iter()
                .map(|request| self.work(request))
                .collect();
        }
        if key == &format!("{base}/refresh") {
            let request = dialog.refresh();
            return request
                .into_iter()
                .map(|request| self.work(request))
                .collect();
        }
        if let Some(index) = index_after(key, &format!("{base}/menu-filter/")) {
            if dialog.menu == Some(PickerMenu::Filter) {
                dialog.set_filter(index);
                dialog.menu = None;
            }
            return Vec::new();
        }
        let root = index_after(key, &format!("{base}/root/"))
            .or_else(|| index_after(key, &format!("{base}/menu-root/")))
            .or_else(|| index_after(key, &format!("{base}/error-root/")));
        if let Some(path) = root.and_then(|index| dialog.roots.get(index)).cloned() {
            let request = dialog.open_directory(path);
            return vec![self.work(request)];
        }
        let prefix = format!("{base}/entry/{}/", dialog.request_id);
        if let Some(index) = index_after(key, &prefix) {
            let entry = dialog
                .entries
                .get(index)
                .filter(|entry| accepts(dialog, entry))
                .cloned();
            if let Some(entry) = entry {
                if entry.is_directory {
                    let request = dialog.open_directory(entry.path);
                    return vec![self.work(request)];
                }
                dialog.selected = Some(entry);
            }
        }
        Vec::new()
    }

    /// `Some` consumes the key; `None` lets UiTree handle the focused widget.
    pub fn handle_key(&mut self, base: &str, key: KeyInput) -> Option<Vec<FilePickerEvent>> {
        let dialog = self.dialog.as_mut()?;
        if let Some(menu) = dialog.menu {
            let count = match menu {
                PickerMenu::Root => dialog.roots.len(),
                PickerMenu::Filter => dialog.filters.len(),
            };
            return match key {
                KeyInput::Escape => {
                    dialog.menu = None;
                    Some(Vec::new())
                }
                KeyInput::Up | KeyInput::Down | KeyInput::Tab if count > 0 => {
                    dialog.menu_focus = if key == KeyInput::Up {
                        (dialog.menu_focus + count - 1) % count
                    } else {
                        (dialog.menu_focus + 1) % count
                    };
                    Some(Vec::new())
                }
                KeyInput::Enter | KeyInput::Space if count > 0 => {
                    let kind = if menu == PickerMenu::Root {
                        "root"
                    } else {
                        "filter"
                    };
                    let key = format!("{base}/menu-{kind}/{}", dialog.menu_focus);
                    Some(self.handle_command(base, &Command::Click { key }))
                }
                _ => None,
            };
        }
        match key {
            KeyInput::Escape => Some(Vec::new()), // non-dismissible modal barrier
            KeyInput::Backspace => {
                let request = dialog.go_up();
                Some(
                    request
                        .into_iter()
                        .map(|request| self.work(request))
                        .collect(),
                )
            }
            KeyInput::Enter => Some(
                self.confirm()
                    .map(FilePickerEvent::Selected)
                    .into_iter()
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Route one input into the mounted modal and its typed events.
    pub fn dispatch_input(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        input: Input,
    ) -> Vec<FilePickerEvent> {
        let open_menu = self.dialog.as_ref().and_then(|dialog| dialog.menu);
        if self.dialog.is_some() {
            if let Input::Key {
                key,
                shift,
                shortcut,
            } = &input
            {
                if open_menu.is_some() && *key == KeyInput::Tab && *shift {
                    if let Some(dialog) = self.dialog.as_mut() {
                        let count = match dialog.menu {
                            Some(PickerMenu::Root) => dialog.roots.len(),
                            Some(PickerMenu::Filter) => dialog.filters.len(),
                            None => 0,
                        };
                        if count > 0 {
                            dialog.menu_focus = (dialog.menu_focus + count - 1) % count;
                        }
                    }
                    if let Some(key) = self.desired_focus_key(base) {
                        let _ = tree.focus(&key);
                    }
                    return Vec::new();
                }
                let previous_menu = open_menu;
                let intercept = open_menu.is_some()
                    || matches!(key, KeyInput::Escape)
                    || (!*shift
                        && !*shortcut
                        && matches!(key, KeyInput::Backspace | KeyInput::Enter));
                if intercept {
                    if let Some(events) = self.handle_key(base, *key) {
                        let restored = previous_menu.and_then(|menu| {
                            if self
                                .dialog
                                .as_ref()
                                .is_some_and(|dialog| dialog.menu.is_none())
                            {
                                Some(format!(
                                    "{base}/{}-trigger",
                                    if menu == PickerMenu::Root {
                                        "root"
                                    } else {
                                        "filter"
                                    }
                                ))
                            } else {
                                None
                            }
                        });
                        if let Some(key) = restored.or_else(|| {
                            self.dialog
                                .as_ref()
                                .and_then(|dialog| dialog.menu)
                                .and_then(|_| self.desired_focus_key(base))
                        }) {
                            let _ = tree.focus(&key);
                        }
                        return events;
                    }
                }
            }
            if let Input::Scroll { x, y, delta } = &input {
                let prefix = format!("{base}/");
                let can_scroll = tree.snapshot(0).nodes.iter().rev().any(|node| {
                    node.key.starts_with(&prefix)
                        && (open_menu.is_none() || node.key == format!("{base}/menu-scroll"))
                        && !node.disabled
                        && matches!(node.widget, Widget::Scroll)
                        && node.bounds.contains(*x, *y)
                        && node.clip.contains(*x, *y)
                        && if delta.is_sign_positive() {
                            node.scroll_dp < node.max_scroll_dp
                        } else {
                            node.scroll_dp > 0.0
                        }
                });
                if !can_scroll {
                    return Vec::new();
                }
            }
        }
        let release = match &input {
            Input::PointerButton {
                x,
                y,
                phase: ui_core::Phase::Up,
            } => Some((*x, *y)),
            _ => None,
        };
        if let Some(command) = tree.input(input) {
            if let Some((x, y)) = release
                && let Command::Click { key } = &command
                && key == &format!("{base}/cancel")
                && let Some(dialog) = self.dialog.as_ref()
                && let Some(button) = tree.snapshot(0).nodes.iter().find(|node| &node.key == key)
            {
                let bounds = button.visual_bounds.unwrap_or(button.bounds);
                dialog.cancel_tap.get_or_init(|| {
                    ui_render::Point::new(
                        f64::from(x - bounds.x) * f64::from(button.bounds.width / bounds.width),
                        f64::from(y - bounds.y) * f64::from(button.bounds.height / bounds.height),
                    )
                });
            }
            let events = self.handle_command(base, &command);
            if let Some((x, y)) = release
                && matches!(&command, Command::Click { key } if key == &format!("{base}/trigger"))
                && let Some(dialog) = self.dialog.as_mut()
                && let Some(trigger) = tree
                    .snapshot(0)
                    .nodes
                    .iter()
                    .find(|n| n.key == format!("{base}/trigger"))
            {
                let b = trigger.bounds;
                dialog.trigger_tap = Some((
                    ui_render::Point::new(f64::from(x - b.x), f64::from(y - b.y)),
                    Size::new(b.width, b.height),
                ));
            }
            return events;
        }
        Vec::new()
    }
}

fn index_after(key: &str, prefix: &str) -> Option<usize> {
    key.strip_prefix(prefix)?.parse().ok()
}

fn accepts(dialog: &AppFilePickerDialog, entry: &AppFileEntry) -> bool {
    entry.is_directory
        || dialog.filters.is_empty()
        || dialog
            .filters
            .get(dialog.filter_index)
            .is_some_and(|filter| filter.accepts(&entry.name))
}

fn dialog_bounds(viewport: Rect, desktop: bool) -> Rect {
    let width = viewport.width().max(0.0);
    let height = viewport.height().max(0.0);
    if desktop {
        let shoulder = 23.0_f64.min(width / 4.0);
        let w = width
            .min(900.0)
            .min((width - 2.0 * shoulder).max(0.0))
            .min(720.0);
        return Rect::new((width - w) / 2.0, 0.0, (width + w) / 2.0, height.min(640.0));
    }
    if width < 720.0 || height < 620.0 {
        return viewport;
    }
    let w = 900.0_f64.min((width - 48.0).max(0.0));
    let h = 640.0_f64.min((height - 48.0).max(0.0));
    Rect::new(
        (width - w) / 2.0,
        (height - h) / 2.0,
        (width + w) / 2.0,
        (height + h) / 2.0,
    )
}

fn at(rect: Rect) -> Layout {
    Layout {
        absolute: Some(AbsolutePosition {
            left: rect.x0 as f32,
            top: rect.y0 as f32,
        }),
        width: Some(rect.width().max(0.0) as f32),
        height: Some(rect.height().max(0.0) as f32),
        ..Layout::default()
    }
}

fn local(rect: Rect, parent: Rect) -> Rect {
    Rect::new(
        rect.x0 - parent.x0,
        rect.y0 - parent.y0,
        rect.x1 - parent.x0,
        rect.y1 - parent.y0,
    )
}

fn surface_at(key: String, color: ColorRole, radius: f32, rect: Rect) -> View {
    View::new(key, Widget::Surface { color, radius }).with_layout(at(rect))
}

fn typography(size: f32) -> TextFormat {
    let line = match size {
        12.0 => 16.0,
        13.0 => 18.0,
        14.0 => 20.0,
        18.0 => 24.0,
        _ => size * 1.4,
    };
    TextFormat {
        line_height: Some(line / size),
        weight: if size == 18.0 { 600.0 } else { 400.0 },
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..Default::default()
    }
}

fn text(key: String, value: &str, size: f32, color: ColorRole) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(typography(size))
}

fn text_at(key: String, value: &str, size: f32, color: ColorRole, rect: Rect) -> View {
    text(key, value, size, color)
        .with_layout(at(rect))
        .with_clip_radii(CornerRadii::default())
}

fn icon(key: String, icon: MaterialIcon, size: f32, color: ColorRole) -> View {
    View::new(key, Widget::Icon { icon, size, color })
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

fn icon_at(key: String, icon_data: MaterialIcon, size: f32, color: ColorRole, rect: Rect) -> View {
    icon(key, icon_data, size, color).with_layout(at(rect))
}

fn button_at(key: String, label: &str, style: ButtonStyle, rect: Rect, disabled: bool) -> View {
    let label_size = if DESKTOP { 13.0 } else { 14.0 };
    View::button(key, label, style)
        .with_button_visual(ButtonVisual {
            leading_bias: 0.0,
            size: Size::new(rect.width() as f32, rect.height() as f32),
            label_size,
            outline_width: 1.0,
            device_pixel_ratio: 1.0,
        })
        .with_text_format(typography(label_size))
        .with_layout(at(rect))
        .disabled(disabled)
}

// The disabled fill is a translucent PhysicalShape, not an opaque preblend.
// Keep the shape in the route's coordinate space during a fractional slide.
fn select_button(base: &str, label: &str, rect: Rect, disabled: bool) -> View {
    let radius = rect.height() as f32 / 2.0;
    let role = if disabled {
        ColorRole::OnSurface
    } else {
        ColorRole::Primary
    };
    let label_role = if disabled {
        ColorRole::OnSurface
    } else {
        ColorRole::OnPrimary
    };
    let size = if DESKTOP { 13.0 } else { 14.0 };
    let line = if DESKTOP { 18.0 } else { 20.0 };
    let left = (rect.width() - super::label_width(label, size)) / 2.0;
    let top = (rect.height() - line) / 2.0;
    let title = text_at(
        format!("{base}/select-label"),
        label,
        size,
        label_role,
        Rect::new(left, top, rect.width() - left, top + line),
    )
    .with_semantics_excluded();
    let target = View::new(
        format!("{base}/select"),
        Widget::HitTarget {
            label: label.into(),
        },
    )
    .with_layout(at(Rect::from_origin_size((0.0, 0.0), rect.size())))
    .with_hit_target_style(
        HitTargetStyle::new(label_role, radius, 0.08, 0.1, 0.1)
            .with_keyboard_focus_only()
            .with_rounded_ink(),
    )
    .disabled(disabled)
    .with_children([title]);
    surface_at(format!("{base}/select-fill"), role, radius, rect)
        .with_surface_alpha(if disabled { 31.0 / 255.0 } else { 1.0 })
        .with_physical_shadow(PhysicalShadow {
            elevation: 0.0,
            color: ColorRole::Shadow,
            alpha: 0.0,
            transparent_occluder: disabled,
        })
        .with_children([target])
}

fn dropdown_trigger(
    key: String,
    semantic_label: &str,
    display: &str,
    leading: Option<MaterialIcon>,
    rect: Rect,
) -> View {
    let width = rect.width();
    let height = rect.height();
    let icon_top = (height - 20.0) / 2.0;
    let mut content = vec![
        View::new(
            key.clone(),
            Widget::HitTarget {
                label: semantic_label.into(),
            },
        )
        .with_layout(at(Rect::new(0.0, 0.0, width, height)))
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            3.0,
            0.04,
            0.12,
            0.12,
        )),
        text_at(
            format!("{key}/label"),
            display,
            if DESKTOP { 13.0 } else { 14.0 },
            ColorRole::OnSurface,
            Rect::new(
                if leading.is_some() { 40.0 } else { 12.0 },
                (height - 18.0) / 2.0,
                (width - 40.0).max(12.0),
                (height + 18.0) / 2.0,
            ),
        )
        .with_semantics_excluded(),
        icon_at(
            format!("{key}/arrow"),
            MaterialIcon::ArrowDropDown,
            20.0,
            ColorRole::OnSurfaceVariant,
            Rect::new(
                (width - 32.0).max(0.0),
                icon_top,
                (width - 12.0).max(20.0),
                icon_top + 20.0,
            ),
        ),
    ];
    if let Some(data) = leading {
        content.push(icon_at(
            format!("{key}/icon"),
            data,
            20.0,
            ColorRole::OnSurfaceVariant,
            Rect::new(12.0, icon_top, 32.0, icon_top + 20.0),
        ));
    }
    surface_at(
        format!("{key}/surface"),
        ColorRole::SurfaceContainer,
        3.0,
        rect,
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_children(content)
}

fn file_icon(name: &str) -> MaterialIcon {
    let lower = name.to_lowercase();
    if [".png", ".jpg", ".jpeg"]
        .iter()
        .any(|suffix| lower.ends_with(*suffix))
    {
        MaterialIcon::ImageOutlined
    } else if [".mp4", ".mkv"]
        .iter()
        .any(|suffix| lower.ends_with(*suffix))
    {
        MaterialIcon::MovieOutlined
    } else if [".mp3", ".flac"]
        .iter()
        .any(|suffix| lower.ends_with(*suffix))
    {
        MaterialIcon::AudioFileOutlined
    } else if [".zip", ".7z"]
        .iter()
        .any(|suffix| lower.ends_with(*suffix))
    {
        MaterialIcon::ArchiveOutlined
    } else if [".md", ".txt"]
        .iter()
        .any(|suffix| lower.ends_with(*suffix))
    {
        MaterialIcon::DescriptionOutlined
    } else {
        MaterialIcon::InsertDriveFileOutlined
    }
}

fn glyph_at(key: String, label: &str, glyph: MaterialIcon, rect: Rect, disabled: bool) -> View {
    let size = 24.0;
    let x = (rect.width() - size) / 2.0;
    let y = (rect.height() - size) / 2.0;
    let child = icon_at(
        format!("{key}/glyph"),
        glyph,
        size as f32,
        if disabled {
            ColorRole::OnSurface
        } else {
            ColorRole::OnSurfaceVariant
        },
        Rect::new(x, y, x + size, y + size),
    );
    View::new(
        key,
        Widget::HitTarget {
            label: label.into(),
        },
    )
    .with_layout(at(rect))
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurfaceVariant,
        16.0,
        0.08,
        0.12,
        0.12,
    ))
    .with_children([child])
    .disabled(disabled)
}

fn row(
    key: String,
    title: &str,
    subtitle: Option<&str>,
    width: f64,
    height: f64,
    selected: bool,
    leading: Option<(MaterialIcon, f32)>,
    trailing: Option<(MaterialIcon, f32)>,
    menu: bool,
) -> View {
    let mut children = Vec::new();
    if selected && menu {
        children.push(
            surface_at(
                format!("{key}/selected"),
                ColorRole::PrimaryContainer,
                0.0,
                Rect::new(0.0, 0.0, width, height),
            )
            .with_surface_alpha(0.42),
        );
    }
    let inset = if menu {
        12.0
    } else if DESKTOP {
        10.0
    } else {
        16.0
    };
    if let Some((glyph, size)) = leading {
        let size = f64::from(size);
        children.push(icon_at(
            format!("{key}/icon"),
            glyph,
            size as f32,
            if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
            Rect::new(
                inset,
                (height - size) / 2.0,
                inset + size,
                (height + size) / 2.0,
            ),
        ));
    }
    if let Some((glyph, size)) = trailing {
        let size = f64::from(size);
        let x = (width - inset - size).max(0.0);
        children.push(icon_at(
            format!("{key}/trailing"),
            glyph,
            size as f32,
            if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
            Rect::new(x, (height - size) / 2.0, x + size, (height + size) / 2.0),
        ));
    }
    let title_x = leading.map_or(inset, |(_, size)| {
        inset
            + f64::from(size)
            + if menu {
                8.0
            } else if DESKTOP {
                6.0
            } else {
                16.0
            }
    });
    let title_right = trailing
        .map_or(width - inset, |(_, size)| {
            width
                - inset
                - f64::from(size)
                - if menu {
                    0.0
                } else if DESKTOP {
                    8.0
                } else {
                    16.0
                }
        })
        .max(title_x);
    let root = !menu && subtitle.is_none() && DESKTOP;
    let line = if root { 19.0 } else { 20.0 };
    let title_y = if subtitle.is_some() {
        (height - 38.0) / 2.0
    } else {
        (height - line) / 2.0
    };
    let mut title_view = text_at(
        format!("{key}/title"),
        title,
        if root { 13.0 } else { 14.0 },
        if selected {
            ColorRole::Primary
        } else {
            ColorRole::OnSurface
        },
        Rect::new(title_x, title_y, title_right, title_y + line),
    );
    if root {
        title_view = title_view.with_text_format(TextFormat {
            line_height: Some(20.0 / 14.0),
            ..typography(13.0)
        });
    }
    children.push(title_view);
    if let Some(subtitle) = subtitle {
        children.push(text_at(
            format!("{key}/subtitle"),
            subtitle,
            if DESKTOP { 13.0 } else { 12.0 },
            if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            },
            Rect::new(title_x, title_y + line, title_right, title_y + line + 18.0),
        ));
    }
    let label = if selected {
        format!("{title}，已选择")
    } else {
        title.to_owned()
    };
    View::new(key, Widget::HitTarget { label })
        .with_semantic_selected(selected)
        .with_hit_target_style(
            HitTargetStyle::new(ColorRole::OnSurface, 0.0, 0.08, 0.12, 0.12)
                .with_keyboard_focus_only()
                .with_ink_only_focus(),
        )
        .with_layout(Layout {
            width: Some(width.max(0.0) as f32),
            height: Some(height as f32),
            ..Layout::default()
        })
        .with_children(children)
}

fn dialog_view(
    dialog: &AppFilePickerDialog,
    base: &str,
    viewport: Rect,
    body: Rect,
    desktop: bool,
    motion: Option<&AppFilePickerMotion>,
) -> View {
    let layout = dialog.layout(body, viewport);
    let w = body.width().max(0.0);
    let h = body.height().max(0.0);
    let toolbar = local(layout.toolbar, body);
    let entries = local(layout.entries, body);
    let footer = local(layout.footer, body);
    let mut children = vec![
        icon_at(
            format!("{base}/header-icon"),
            MaterialIcon::FolderOpenRounded,
            24.0,
            ColorRole::DefaultIcon,
            Rect::new(20.0, 20.0, 44.0, 44.0),
        ),
        text_at(
            format!("{base}/title"),
            &dialog.title,
            18.0,
            ColorRole::OnSurface,
            Rect::new(56.0, 20.0, (w - 40.0).max(56.0), 44.0),
        ),
        glyph_at(
            format!("{base}/close"),
            &dialog.cancel_label,
            MaterialIcon::CloseRounded,
            Rect::new((w - 40.0).max(0.0), 16.0, w - 8.0, 48.0),
            false,
        ),
    ];
    if !desktop {
        children.insert(
            0,
            surface_at(
                format!("{base}/dialog-background"),
                ColorRole::Surface,
                0.0,
                Rect::new(0.0, 0.0, w, h),
            ),
        );
    }
    let divider = |index: usize, y: f64| {
        surface_at(
            format!("{base}/divider/{index}"),
            ColorRole::OutlineVariant,
            0.0,
            Rect::new(0.0, y, w, y + 1.0),
        )
        .with_surface_alpha(0.7)
    };
    children.push(divider(0, layout.header.y1 - body.y0));
    let path = dialog.current_path.as_deref().unwrap_or("—");
    let side = if DESKTOP { 32.0 } else { 40.0 };
    let top = toolbar.y0 + (56.0 - side) / 2.0;
    children.push(glyph_at(
        format!("{base}/up"),
        "上一级",
        MaterialIcon::ArrowUpwardRounded,
        Rect::new(12.0, top, 12.0 + side, top + side),
        matches!(&dialog.parent_path, Some(None)) || dialog.current_path.is_none(),
    ));
    children.push(glyph_at(
        format!("{base}/refresh"),
        "刷新",
        MaterialIcon::RefreshRounded,
        Rect::new(12.0 + side, top, 12.0 + 2.0 * side, top + side),
        dialog.current_path.is_none() && dialog.loading,
    ));
    let right = if viewport.width() >= 680.0 {
        layout
            .filter_menu
            .map_or(w - 12.0, |rect| rect.x0 - body.x0 - 12.0)
    } else {
        w - 12.0
    };
    let left = 20.0 + 2.0 * side;
    let path_rect = Rect::new(left, toolbar.y0 + 8.0, right.max(left), toolbar.y0 + 48.0);
    children.push(surface_at(
        format!("{base}/path-bg"),
        ColorRole::SurfaceContainerLow,
        8.0,
        path_rect,
    ));
    children.push(text_at(
        format!("{base}/path"),
        path,
        if DESKTOP { 13.0 } else { 14.0 },
        ColorRole::OnSurface,
        Rect::new(
            path_rect.x0 + 12.0,
            path_rect.y0 + 9.0,
            (path_rect.x1 - 12.0).max(path_rect.x0 + 12.0),
            path_rect.y1,
        ),
    ));
    if let Some(rect) = layout.root_menu {
        let current = dialog
            .current_path
            .as_deref()
            .filter(|path| dialog.roots.iter().any(|root| root.as_str() == *path))
            .unwrap_or("请选择");
        let selected_root = dialog
            .current_path
            .as_deref()
            .is_some_and(|path| dialog.roots.iter().any(|root| root.as_str() == path));
        children.push(dropdown_trigger(
            format!("{base}/root-trigger"),
            &format!("位置 {current}"),
            if selected_root { current } else { "位置" },
            Some(if selected_root {
                MaterialIcon::FolderOutlined
            } else {
                MaterialIcon::StorageRounded
            }),
            local(rect, body),
        ));
    }
    if let Some(rect) = layout.filter_menu {
        let name = dialog
            .filters
            .get(dialog.filter_index)
            .map_or("类型", |filter| filter.label.as_str());
        children.push(dropdown_trigger(
            format!("{base}/filter-trigger"),
            &format!("类型 {name}"),
            name,
            None,
            local(rect, body),
        ));
    }
    children.push(divider(1, toolbar.y1));
    if let Some(rect) = layout.roots {
        let r = local(rect, body);
        let mut rows = vec![
            View::group(
                format!("{base}/roots-heading"),
                [text_at(
                    format!("{base}/roots-title"),
                    "位置",
                    if DESKTOP { 13.0 } else { 14.0 },
                    ColorRole::OnSurface,
                    Rect::new(16.0, 16.0, r.width() - 16.0, ROOT_HEADER - 6.0),
                )],
            )
            .with_layout(Layout {
                height: Some(ROOT_HEADER as f32),
                ..Default::default()
            }),
        ];
        rows.extend(dialog.roots.iter().enumerate().map(|(i, root)| {
            row(
                format!("{base}/root/{i}"),
                root,
                None,
                r.width(),
                ROOT_HEIGHT,
                dialog.current_path.as_deref() == Some(root.as_str()),
                Some((MaterialIcon::StorageRounded, 24.0)),
                None,
                false,
            )
        }));
        children.push(
            View::new(format!("{base}/roots-scroll"), Widget::Scroll)
                .with_layout(at(r))
                .with_children(rows),
        );
        children.push(
            surface_at(
                format!("{base}/roots-divider"),
                ColorRole::OutlineVariant,
                0.0,
                Rect::new(r.x1, r.y0, r.x1 + 1.0, r.y1),
            )
            .with_surface_alpha(0.7),
        );
    }
    children.push(directory_body(dialog, base, entries));
    children.push(divider(2, footer.y0 - 1.0));
    let selected = dialog
        .selected
        .as_ref()
        .map_or("未选择文件", |entry| entry.path.as_str());
    let (cancel, select) = dialog.footer_actions(footer);
    let center = footer.center().y;
    children.push(text_at(
        format!("{base}/selection"),
        selected,
        12.0,
        ColorRole::OnSurface,
        Rect::new(
            20.0,
            center - 8.0,
            (cancel.x0 - 12.0).max(20.0),
            center + 8.0,
        ),
    ));
    let mut cancel_button = button_at(
        format!("{base}/cancel"),
        &dialog.cancel_label,
        ButtonStyle::Text,
        cancel,
        false,
    );
    if let Some(motion) = motion.filter(|motion| !motion.visible() && !motion.reduce_motion)
        && let Some(point) = dialog.cancel_tap.get()
        && let Some(ripple) = crate::motion::confirmed_ripple(
            *point,
            motion.trigger_elapsed.as_secs_f64(),
            cancel.width(),
            cancel.height(),
        )
    {
        let mut style = HitTargetStyle::new(
            ColorRole::Primary,
            cancel.height() as f32 / 2.0,
            0.08,
            0.10,
            0.10,
        );
        style.ink_ripple = Some(ripple);
        cancel_button = cancel_button.with_hit_target_style(style);
    }
    children.push(cancel_button);
    children.push(select_button(
        base,
        &dialog.select_label,
        select,
        dialog.selected.is_none(),
    ));
    let radius = if desktop {
        CornerRadii::default()
    } else if viewport.width() < 720.0 || viewport.height() < 620.0 {
        CornerRadii::default()
    } else {
        CornerRadii {
            top_left: 28.0,
            top_right: 28.0,
            bottom_right: 28.0,
            bottom_left: 28.0,
        }
    };
    View::new(
        format!("{base}/dialog"),
        Widget::Dialog {
            title: dialog.title.clone(),
        },
    )
    .with_layout(at(body))
    .with_clip_radii(radius)
    .with_children(children)
}

#[test]
fn picker_initial_failure_allows_retry_and_ignores_stale_startup() {
    let mut dialog = AppFilePickerDialog::new(vec![], "选择文件".into());
    let refresh_disabled = |dialog: &AppFilePickerDialog| {
        let viewport = Rect::new(0.0, 0.0, 1024.0, 768.0);
        dialog_view(
            dialog,
            "files",
            viewport,
            dialog_bounds(viewport, true),
            true,
            None,
        )
        .children
        .iter()
        .find(|child| child.key == "files/refresh")
        .unwrap()
        .disabled
    };
    let error = super::AppPlatformError {
        code: "denied".into(),
        message: "无法访问目录".into(),
    };
    assert!(refresh_disabled(&dialog));
    dialog.apply(FileBrowserResponse::Roots(Err(error.clone())));
    assert!(!refresh_disabled(&dialog));
    assert_eq!(dialog.refresh(), Some(FileBrowserRequest::Roots));
    assert_eq!(dialog.refresh(), None);
    assert!(refresh_disabled(&dialog));
    let roots = FileBrowserResponse::Roots(Ok(vec!["D:/".into()]));
    assert_eq!(
        dialog.apply(roots),
        Some(FileBrowserRequest::InitialDirectory)
    );
    dialog.open_directory("D:/".into());
    dialog.apply(FileBrowserResponse::InitialDirectory(Err(error)));
    assert!(dialog.loading && dialog.error.is_none());
    assert_eq!(dialog.current_path.as_deref(), Some("D:/"));
}

fn directory_body(dialog: &AppFilePickerDialog, base: &str, rect: Rect) -> View {
    let width = rect.width().max(0.0);
    let rows: Vec<View> = if dialog.loading {
        vec![
            text(
                format!("{base}/loading"),
                "正在加载…",
                14.0,
                ColorRole::OnSurfaceVariant,
            )
            .with_layout(Layout {
                height: Some(48.0),
                padding: 16.0,
                ..Layout::default()
            }),
            View::new(
                format!("{base}/progress"),
                Widget::ProgressBar {
                    label: "正在加载".into(),
                    value: None,
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            ),
        ]
    } else if let Some(error) = &dialog.error {
        let mut views = vec![
            View::group(
                format!("{base}/error-icon-wrap"),
                [icon_at(
                    format!("{base}/error-icon"),
                    MaterialIcon::LockOutlineRounded,
                    36.0,
                    ColorRole::OnSurfaceVariant,
                    Rect::new((width - 36.0) / 2.0, 0.0, (width + 36.0) / 2.0, 36.0),
                )],
            )
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(48.0),
                ..Layout::default()
            }),
            text(
                format!("{base}/error-title"),
                "当前目录不可访问",
                16.0,
                ColorRole::OnSurface,
            ),
            text(
                format!("{base}/error-message"),
                &error.message,
                12.0,
                ColorRole::OnSurfaceVariant,
            ),
        ];
        views.extend(dialog.roots.iter().enumerate().map(|(i, root)| {
            View::button(
                format!("{base}/error-root/{i}"),
                root,
                ButtonStyle::Outlined,
            )
        }));
        views
    } else {
        let rows: Vec<_> = dialog
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| accepts(dialog, entry))
            .map(|(index, entry)| {
                let selected = dialog
                    .selected
                    .as_ref()
                    .is_some_and(|selected| selected.path == entry.path);
                row(
                    format!("{base}/entry/{}/{index}", dialog.request_id),
                    &entry.name,
                    Some(&file_metadata(entry)),
                    width,
                    ENTRY_HEIGHT,
                    selected,
                    Some((
                        if entry.is_directory {
                            MaterialIcon::FolderRounded
                        } else {
                            file_icon(&entry.name)
                        },
                        24.0,
                    )),
                    if entry.is_directory {
                        Some((MaterialIcon::ChevronRightRounded, 24.0))
                    } else if selected {
                        Some((MaterialIcon::CheckCircleRounded, 24.0))
                    } else {
                        None
                    },
                    false,
                )
            })
            .collect();
        if rows.is_empty() {
            vec![
                text(
                    format!("{base}/empty"),
                    "此位置没有可显示的文件",
                    14.0,
                    ColorRole::OnSurfaceVariant,
                )
                .with_layout(Layout {
                    padding: 16.0,
                    ..Layout::default()
                }),
            ]
        } else {
            rows
        }
    };
    View::new(format!("{base}/entries-scroll"), Widget::Scroll)
        .with_layout(at(rect))
        .with_children(rows)
}

fn menu_items(
    dialog: &AppFilePickerDialog,
    base: &str,
    menu: PickerMenu,
    layout: super::FilePickerLayout,
    viewport: Rect,
) -> Option<(Rect, Vec<View>)> {
    let (rect, width, labels): (Rect, f64, Vec<(usize, String, bool)>) = match menu {
        PickerMenu::Root => {
            let trigger = layout.root_menu?;
            let mut dropdown = dialog.root_dropdown();
            dropdown.open(true);
            let bounds = dropdown
                .geometry(trigger, viewport, ViewportInsets::default(), false)
                .menu;
            let values = dialog
                .roots
                .iter()
                .enumerate()
                .map(|(index, root)| {
                    (
                        index,
                        root.clone(),
                        dialog.current_path.as_deref() == Some(root.as_str()),
                    )
                })
                .collect();
            (bounds, bounds.width(), values)
        }
        PickerMenu::Filter => {
            let trigger = layout.filter_menu?;
            let mut dropdown = dialog.filter_dropdown();
            dropdown.open(true);
            let bounds = dropdown
                .geometry(trigger, viewport, ViewportInsets::default(), false)
                .menu;
            let values = dialog
                .filters
                .iter()
                .enumerate()
                .map(|(index, filter)| (index, filter.label.clone(), index == dialog.filter_index))
                .collect();
            (bounds, bounds.width(), values)
        }
    };
    let kind = if menu == PickerMenu::Root {
        "root"
    } else {
        "filter"
    };
    let items = labels
        .into_iter()
        .map(|(index, label, selected)| {
            row(
                format!("{base}/menu-{kind}/{index}"),
                &label,
                None,
                (width - 8.0).max(0.0),
                40.0,
                selected || index == dialog.menu_focus,
                (menu == PickerMenu::Root).then_some((MaterialIcon::FolderOutlined, 20.0)),
                selected.then_some((MaterialIcon::Check, 18.0)),
                true,
            )
        })
        .collect();
    Some((rect, items))
}
