//! Adaptive action menus independently implemented from the current local
//! `verification/nav-motion-rebased` FlutterDesign behavior and geometry.
//! The local source has its own all-rights-reserved license; the public
//! <https://github.com/nekobyran/flutter-design> repository has Apache-2.0 terms
//! for its published source. Menu transition timing also references Flutter's
//! BSD-3-Clause `packages/flutter/lib/src/material/menu_anchor.dart`.
//!
//! `overlay_view` composes the panels and outside-tap barrier into the host's
//! view tree. The host forwards commands, pointer hover, scrolling and keys,
//! advances animations, and restores focus when the overlay closes. `paint`
//! remains available for hosts that draw the menu on a custom canvas. The
//! current view-tree semantics expose menu rows as buttons.

use std::time::Duration;

use ui_core::{
    AbsolutePosition, Bounds, ColorRole, Command, CornerRadii, KeyInput, Layout, MaterialIcon,
    PhysicalShadow, SurfaceTint, TextFormat, View, Widget,
    model::{ButtonStyle, HitTargetStyle},
};
use ui_render::{BezPath, Color, Point, Rect, Scene, TextStyle};

use crate::controls::{StyledTextMeasure, TextMeasure, ViewportInsets};
use crate::motion::flutter_cubic;
use crate::theme::AppDesktopDensity;

mod menubar;
pub use menubar::{
    AppMenubar, AppMenubarChange, AppMenubarChoice, AppMenubarMenu, AppMenubarPalette,
};

#[derive(Clone, Debug, PartialEq)]
pub struct AppActionMenuItem {
    /// Stable identifier returned to the host when the item is activated.
    pub id: String,
    pub label: String,
    /// A glyph in a font registered with the renderer, if the host uses one.
    pub icon: Option<String>,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub destructive: bool,
}

impl AppActionMenuItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            enabled: true,
            destructive: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppActionSubmenu {
    pub label: String,
    pub icon: Option<String>,
    pub entries: Vec<AppActionMenuEntry>,
    pub wide: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppActionMenuEntry {
    Item(AppActionMenuItem),
    Submenu(AppActionSubmenu),
    Divider,
}

impl AppActionMenuEntry {
    fn enabled(&self) -> bool {
        match self {
            Self::Item(item) => item.enabled,
            Self::Submenu(menu) => !menu.entries.is_empty(),
            Self::Divider => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppActionMenuMetrics {
    /// Style minimum from `resolve`, or actual row height in mounted geometry.
    pub row_height: f64,
    pub horizontal_padding: f64,
    pub vertical_padding: f64,
    pub menu_radius: f64,
    pub item_radius: f64,
    pub icon_size: f64,
    pub icon_gap: f64,
    pub shortcut_gap: f64,
}

impl AppActionMenuMetrics {
    pub const SCREEN_EDGE_INSET: f64 = 8.0;
    const SUBMENU_CONTENT_RESERVE: f64 = 24.0;

    pub fn resolve(desktop_layout: bool, text_scale: f64) -> Self {
        let scale = text_scale.clamp(1.0, 2.0).sqrt().clamp(1.0, 1.25);
        if desktop_layout {
            Self {
                row_height: (32.0 * scale).clamp(32.0, 56.0),
                horizontal_padding: (12.0 * scale).clamp(10.0, 16.0),
                vertical_padding: (4.0 * scale).clamp(4.0, 8.0),
                menu_radius: (8.0 * scale).clamp(8.0, 14.0),
                item_radius: (6.0 * scale).clamp(6.0, 10.0),
                icon_size: (16.0 * scale).clamp(16.0, 20.0),
                icon_gap: (10.0 * scale).clamp(8.0, 14.0),
                shortcut_gap: (16.0 * scale).clamp(12.0, 20.0),
            }
        } else {
            Self {
                row_height: (36.0 * scale).clamp(36.0, 48.0),
                horizontal_padding: (28.0 * scale).clamp(24.0, 32.0),
                vertical_padding: (8.0 * scale).clamp(6.0, 10.0),
                menu_radius: (14.0 * scale).clamp(12.0, 18.0),
                item_radius: (12.0 * scale).clamp(10.0, 16.0),
                icon_size: (18.0 * scale).clamp(17.0, 20.0),
                icon_gap: (20.0 * scale).clamp(16.0, 24.0),
                shortcut_gap: (16.0 * scale).clamp(12.0, 20.0),
            }
        }
    }

    pub fn width_for(
        &self,
        entries: &[AppActionMenuEntry],
        viewport_width: f64,
        wide: bool,
        text_scale: f64,
        measure: &mut TextMeasure<'_>,
    ) -> f64 {
        self.width_for_font(
            entries,
            viewport_width,
            wide,
            (14.0 * text_scale) as f32,
            measure,
        )
    }

    fn width_for_font(
        &self,
        entries: &[AppActionMenuEntry],
        viewport_width: f64,
        wide: bool,
        font: f32,
        measure: &mut TextMeasure<'_>,
    ) -> f64 {
        let maximum = (viewport_width - 16.0)
            .max(0.0)
            .min(if wide { 420.0 } else { 360.0 });
        if maximum <= 0.0 {
            return 0.0;
        }
        let mut widest: f64 = 0.0;
        for entry in entries {
            let (label, trailing) = match entry {
                AppActionMenuEntry::Item(item) => (
                    &item.label,
                    item.shortcut
                        .as_deref()
                        .map(|s| self.shortcut_gap + measure(s, font).width)
                        .unwrap_or(0.0),
                ),
                AppActionMenuEntry::Submenu(menu) => (&menu.label, Self::SUBMENU_CONTENT_RESERVE),
                AppActionMenuEntry::Divider => continue,
            };
            widest = widest.max(
                self.horizontal_padding * 2.0
                    + self.icon_size
                    + self.icon_gap
                    + measure(label, font).width
                    + trailing,
            );
        }
        widest.clamp(176.0_f64.min(maximum), maximum)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMenuPlatform {
    Windows,
    Macos,
    Linux,
    Android,
    Ios,
    Other,
}
impl AppMenuPlatform {
    pub fn is_desktop(self) -> bool {
        matches!(self, Self::Windows | Self::Macos | Self::Linux)
    }
}

/// Pointer coordinates are in the same logical coordinate space as `geometry`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppMenuTrigger {
    Primary,
    Secondary(Point),
    LongPress(Point),
    Keyboard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppActionMenuEvent {
    Opened,
    Closed,
    Selected(String),
    SubmenuOpened,
    SubmenuClosed,
}

/// Scoped by the host window instead of process-global callbacks.
#[derive(Default, Debug)]
pub struct AppMenuLayer {
    stack: Vec<String>,
}
impl AppMenuLayer {
    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }
    pub fn opened(&mut self, key: impl Into<String>) {
        let key = key.into();
        self.closed(&key);
        self.stack.push(key);
    }
    pub fn closed(&mut self, key: &str) {
        self.stack.retain(|item| item != key);
    }

    /// Call after activation and animation ticks. Only a newly visible root
    /// changes stacking order. Closing submenus never pop their parent.
    pub fn sync(&mut self, key: &str, menu: &AppAdaptiveActionMenu) {
        if !menu.is_visible() {
            self.closed(key);
        } else if !self.stack.iter().any(|item| item == key) {
            self.opened(key);
        }
    }
    /// Returns the top menu key; the host dispatches `close` to that instance.
    pub fn top(&self) -> Option<&str> {
        self.stack.last().map(String::as_str)
    }

    /// Dispatch to the current window's topmost menu. Keep its registration
    /// until the closing animation has finished or the host unmounts it.
    pub fn close_top(&self, close: impl FnOnce(&str)) -> bool {
        let Some(key) = self.top() else { return false };
        close(key);
        true
    }
}

#[derive(Clone, Debug)]
pub struct AppActionMenuRow {
    pub index: usize,
    pub bounds: Rect,
}

#[derive(Clone, Debug)]
pub struct AppActionMenuPanel {
    pub level: usize,
    /// Intrinsic bounds of the painted Material surface.
    pub bounds: Rect,
    /// Bounds of the constrained panel used for placement and hit testing.
    pub visible_bounds: Rect,
    pub content_height: f64,
    pub scroll_offset: f64,
    pub rows: Vec<AppActionMenuRow>,
    pub opacity: f32,
    pub height_factor: f64,
    pub progress: f64,
}

impl AppActionMenuPanel {
    /// Only the part exposed by the animated sheet can receive a pointer.
    pub fn painted_bounds(&self) -> Rect {
        let b = self.visible_bounds;
        Rect::new(b.x0, b.y0, b.x1, b.y0 + b.height() * self.height_factor)
    }
}

#[derive(Clone, Debug)]
pub struct AppActionMenuGeometry {
    pub metrics: AppActionMenuMetrics,
    pub panels: Vec<AppActionMenuPanel>,
    pub text_scale: f64,
    pub label_font_size: f32,
    pub label_line_height: f64,
    pub label_letter_spacing: f32,
    pub submenu_decoration_width: f64,
    pub rtl: bool,
    pub opacity: f32,
    pub height_factor: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct AppActionMenuColors {
    pub surface: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline_variant: Color,
    pub error: Color,
    pub shadow: Color,
}

#[derive(Clone, Debug)]
pub struct AppAdaptiveActionMenu {
    pub entries: Vec<AppActionMenuEntry>,
    pub semantic_label: Option<String>,
    pub enabled: bool,
    pub platform: AppMenuPlatform,
    pub rtl: bool,
    is_open: bool,
    anchor: Option<Point>,
    path: Vec<usize>,
    focused: Vec<Option<usize>>,
    scroll: Vec<f64>,
    transition: f64,
    submenu_transitions: Vec<f64>,
    selection_ink: Option<(usize, usize, Point, f64)>,
    /// Enable when the host routes paint_with to paint_node. Otherwise
    /// retained surfaces and ink are drawn by the default Material painter.
    pub local_paint: bool,
    menubar: bool,
    column_anchor: bool,
    choice_rows: std::collections::HashMap<usize, bool>,
    view_icons: std::collections::HashMap<String, MaterialIcon>,
    reverse_fade: bool,
}

impl AppAdaptiveActionMenu {
    /// Override a text glyph with a Material icon in the retained menu tree.
    /// The direct scene painter continues to use the item's text glyph.
    pub fn set_view_icon(&mut self, id: impl Into<String>, icon: MaterialIcon) {
        self.view_icons.insert(id.into(), icon);
    }

    pub const OPEN_DURATION: Duration = Duration::from_millis(500);
    pub const CLOSE_DURATION: Duration = Duration::from_millis(150);

    pub fn new(entries: Vec<AppActionMenuEntry>, platform: AppMenuPlatform) -> Self {
        Self {
            entries,
            semantic_label: None,
            enabled: true,
            platform,
            rtl: false,
            is_open: false,
            anchor: None,
            path: Vec::new(),
            focused: vec![None],
            scroll: vec![0.0],
            transition: 0.0,
            submenu_transitions: Vec::new(),
            selection_ink: None,
            local_paint: false,
            menubar: false,
            column_anchor: false,
            choice_rows: Default::default(),
            view_icons: Default::default(),
            reverse_fade: false,
        }
    }
    pub fn is_open(&self) -> bool {
        self.is_open
    }
    pub fn is_visible(&self) -> bool {
        self.is_open || self.transition > 0.0
    }
    pub fn needs_animation(&self) -> bool {
        if self.is_open {
            self.transition < 1.0
                || self
                    .submenu_transitions
                    .iter()
                    .any(|progress| *progress < 1.0)
        } else {
            self.transition > 0.0
                || self
                    .submenu_transitions
                    .iter()
                    .any(|progress| *progress > 0.0)
        }
    }

    pub fn trigger(
        &mut self,
        trigger: AppMenuTrigger,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        if !self.enabled {
            return None;
        }
        match trigger {
            AppMenuTrigger::Secondary(_) if !self.platform.is_desktop() => return None,
            AppMenuTrigger::LongPress(_) if self.platform.is_desktop() => return None,
            _ => {}
        }
        if self.is_open {
            return self.close(reduce_motion);
        }
        self.anchor = match trigger {
            AppMenuTrigger::Secondary(p) | AppMenuTrigger::LongPress(p) => Some(p),
            _ => None,
        };
        self.is_open = true;
        if self.transition == 0.0 {
            self.reverse_fade = false;
        }
        self.selection_ink = None;
        self.path.clear();
        self.submenu_transitions.clear();
        self.focused = vec![None];
        self.scroll = vec![0.0];
        if reduce_motion {
            self.transition = 1.0;
        }
        Some(AppActionMenuEvent::Opened)
    }

    pub fn close(&mut self, reduce_motion: bool) -> Option<AppActionMenuEvent> {
        if !self.is_open {
            return None;
        }
        self.is_open = false;
        if self.transition == 1.0 {
            self.reverse_fade = true;
        }
        if reduce_motion {
            self.transition = 0.0;
            self.submenu_transitions.fill(0.0);
        }
        Some(AppActionMenuEvent::Closed)
    }

    /// Call once per frame while `needs_animation` is true.
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) {
        if let Some((_, _, _, age)) = &mut self.selection_ink {
            *age += elapsed.as_secs_f64();
            if reduce_motion || *age >= 0.375 {
                self.selection_ink = None;
            }
        }
        if reduce_motion {
            self.transition = if self.is_open { 1.0 } else { 0.0 };
            self.submenu_transitions.fill(self.transition);
            return;
        }
        if self.is_open {
            let duration = if self.menubar {
                menubar::FADE
            } else {
                Self::OPEN_DURATION
            };
            let delta = elapsed.as_secs_f64() / duration.as_secs_f64();
            self.transition = (self.transition + delta).min(1.0);
            for progress in &mut self.submenu_transitions {
                *progress = (*progress + delta).min(1.0);
            }
        } else {
            let duration = if self.menubar {
                menubar::FADE
            } else {
                Self::CLOSE_DURATION
            };
            let delta = elapsed.as_secs_f64() / duration.as_secs_f64();
            self.transition = (self.transition - delta).max(0.0);
            for progress in &mut self.submenu_transitions {
                *progress = (*progress - delta).max(0.0);
            }
        }
    }

    fn entries_at(&self, level: usize) -> Option<&[AppActionMenuEntry]> {
        if level > self.path.len() {
            return None;
        }
        let mut entries = self.entries.as_slice();
        for index in self.path.iter().take(level) {
            entries = match entries.get(*index)? {
                AppActionMenuEntry::Submenu(menu) => &menu.entries,
                _ => return None,
            };
        }
        Some(entries)
    }

    fn row_height(entry: &AppActionMenuEntry, metrics: AppActionMenuMetrics) -> f64 {
        if matches!(entry, AppActionMenuEntry::Divider) {
            metrics.vertical_padding * 2.0 + 1.0
        } else {
            metrics.row_height
        }
    }

    fn animation(&self, progress: f64) -> (f64, f32) {
        if self.menubar {
            return (1.0, menubar::fade(progress, self.reverse_fade) as f32);
        }
        let height = if self.is_open {
            flutter_cubic(progress, 0.3, 0.0, 0.0, 1.0)
        } else {
            0.35 + 0.65 * (1.0 - flutter_cubic(1.0 - progress, 0.3, 0.0, 0.8, 0.15))
        };
        let opacity =
            (progress / if self.is_open { 0.1 } else { 1.0 / 3.0 }).clamp(0.0, 1.0) as f32;
        (height, opacity)
    }

    fn item_opacity(&self, progress: f64, index: usize, count: usize) -> f32 {
        if self.menubar {
            return 1.0;
        }
        let duration = if self.is_open { 0.5 } else { 1.0 / 3.0 };
        let gap = if count > 1 {
            duration / (count - 1) as f64
        } else {
            0.0
        };
        quantized_menu_opacity(((progress - index as f64 * gap) / duration).clamp(0.0, 1.0))
    }

    /// Calculates root and submenu placement, flipping each panel at viewport edges.
    pub fn geometry(
        &self,
        trigger: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        desktop_layout: bool,
        text_scale: f64,
        measure: &mut TextMeasure<'_>,
    ) -> AppActionMenuGeometry {
        self.geometry_styled(
            trigger,
            viewport,
            insets,
            desktop_layout,
            text_scale,
            &mut |text, style| measure(text, style.size),
        )
    }

    /// Measures menu labels and shortcuts in the same style used for drawing.
    pub fn geometry_styled(
        &self,
        trigger: Rect,
        viewport: Rect,
        insets: ViewportInsets,
        desktop_layout: bool,
        text_scale: f64,
        measure: &mut StyledTextMeasure<'_>,
    ) -> AppActionMenuGeometry {
        let mut metrics = AppActionMenuMetrics::resolve(desktop_layout, text_scale);
        let (label_font_size, line_height) = if self.menubar {
            metrics = menubar::metrics();
            (14.0, 20.0)
        } else if desktop_layout {
            AppDesktopDensity::BODY
        } else {
            (14.0, 20.0)
        };
        let label_line_height = f64::from(line_height) * text_scale;
        let label_letter_spacing = if self.menubar {
            0.1
        } else if desktop_layout {
            0.0
        } else {
            0.25
        };
        let label_style = TextStyle {
            weight: if self.menubar { 500.0 } else { 400.0 },
            line_height: Some(line_height / label_font_size),
            letter_spacing: label_letter_spacing,
            ..TextStyle::new(label_font_size * text_scale as f32)
        };
        // Flutter's SubmenuButton adds a density-adjusted gap before the icon.
        // The panel's intrinsic layout can exceed FlutterDesign's 24 dp reservation.
        let submenu_decoration_width = metrics.icon_size + if desktop_layout { 8.0 } else { 12.0 };
        let minimum = if self.menubar {
            metrics.row_height
        } else if desktop_layout {
            // Flutter's compact density subtracts 8 dp, with shrink-wrap targets.
            metrics.row_height - 8.0
        } else {
            // The standard padded tap target is 48 dp on the touch layout.
            metrics.row_height.max(48.0)
        };
        metrics.row_height = minimum.max(label_line_height).max(metrics.icon_size);
        let mut panels: Vec<AppActionMenuPanel> = Vec::new();
        if self.is_visible() {
            // Flutter's reserved 8 dp padding limits the panel size; the
            // positioning rectangle itself extends to the safe-area edges.
            let left = viewport.x0;
            let right = viewport.x1.max(left);
            let top = viewport.y0 + insets.top;
            let bottom = (viewport.y1 - insets.bottom.max(insets.view_bottom)).max(top);
            for level in 0..=self.path.len() {
                let Some(entries) = self.entries_at(level) else {
                    break;
                };
                let wide = if level == 0 {
                    false
                } else {
                    matches!(self.entries_at(level - 1).and_then(|items| items.get(self.path[level - 1])), Some(AppActionMenuEntry::Submenu(menu)) if menu.wide)
                };
                let requested_width = if self.menubar {
                    menubar::popup_width(entries, viewport.width(), label_style, measure, |i| {
                        level == 0 && self.choice_rows.contains_key(&i)
                    })
                } else {
                    metrics.width_for_font(
                        entries,
                        viewport.width(),
                        wide,
                        label_style.size,
                        &mut |text, _| measure(text, label_style),
                    )
                };
                let submenu_width = if entries
                    .iter()
                    .any(|entry| matches!(entry, AppActionMenuEntry::Submenu(_)))
                {
                    let item_padding = 2.0 * metrics.horizontal_padding;
                    item_padding
                        + submenu_decoration_width
                        + (requested_width
                            - item_padding
                            - AppActionMenuMetrics::SUBMENU_CONTENT_RESERVE)
                            .max(0.0)
                } else {
                    0.0
                };
                let width = requested_width;
                let material_width = width.max(submenu_width);
                let content_height = metrics.vertical_padding * 2.0
                    + entries
                        .iter()
                        .map(|entry| Self::row_height(entry, metrics))
                        .sum::<f64>();
                let gap = if self.menubar { 4.0 } else { 8.0 };
                let height = content_height
                    .min(if self.menubar { 384.0 } else { content_height })
                    .min(
                        (viewport.height() - 2.0 * AppActionMenuMetrics::SCREEN_EDGE_INSET)
                            .max(0.0),
                    )
                    .min(bottom - top);
                let (preferred_x, preferred_y, anchor_rect, alternate_x) =
                    if level == 0 && self.column_anchor {
                        let before = trigger.x0 - gap - width;
                        let after = trigger.x1 + gap;
                        let (x, other) = if self.rtl {
                            (before, after)
                        } else {
                            (after, before)
                        };
                        (x, trigger.y0, trigger, Some(other))
                    } else if level == 0 {
                        let p = self.anchor.unwrap_or(Point::new(
                            if self.rtl {
                                trigger.x1 - width
                            } else {
                                trigger.x0
                            },
                            trigger.y1 + gap,
                        ));
                        (p.x, p.y, trigger, None)
                    } else {
                        let parent = &panels[level - 1];
                        let Some(row) = parent
                            .rows
                            .iter()
                            .find(|row| row.index == self.path[level - 1])
                        else {
                            break;
                        };
                        let preferred = if self.rtl {
                            parent.visible_bounds.x0 - width
                        } else {
                            parent.visible_bounds.x1
                        };
                        let alternate = if self.rtl {
                            parent.visible_bounds.x1
                        } else {
                            parent.visible_bounds.x0 - width
                        };
                        (
                            preferred,
                            row.bounds.y0 - metrics.vertical_padding,
                            row.bounds,
                            Some(alternate),
                        )
                    };
                let x = if width >= right - left {
                    left
                } else if preferred_x < left {
                    alternate_x.filter(|x| *x + width <= right).unwrap_or(left)
                } else if preferred_x + width > right {
                    alternate_x.filter(|x| *x >= left).unwrap_or(right - width)
                } else {
                    preferred_x
                };
                let y = if self.column_anchor
                    && level == 0
                    && (preferred_y < top || preferred_y + height > bottom)
                {
                    // MPAnchoredPortal slides along the side before opening.
                    let edge = AppActionMenuMetrics::SCREEN_EDGE_INSET;
                    preferred_y.clamp(top + edge, (bottom - edge - height).max(top + edge))
                } else if height >= bottom - top {
                    top
                } else if preferred_y < top {
                    if anchor_rect.y1 + height <= bottom {
                        anchor_rect.y1
                    } else {
                        top
                    }
                } else if preferred_y + height > bottom {
                    let above = anchor_rect.y0 - height;
                    if above >= top {
                        (above - if level == 0 { gap } else { 0.0 }).max(top)
                    } else {
                        bottom - height
                    }
                } else {
                    preferred_y
                };
                let progress = if level == 0 {
                    self.transition
                } else {
                    self.submenu_transitions[level - 1]
                };
                let (height_factor, opacity) = self.animation(progress);
                // MenuAnchor positions a growing sheet relative to the live
                // parent row. A context pointer instead supplies a fixed origin.
                let y = if level == 0 && self.anchor.is_some() {
                    y
                } else if y + height <= anchor_rect.center().y {
                    y + height * (1.0 - height_factor)
                } else {
                    anchor_rect.y1 + (y - anchor_rect.y1) * height_factor
                };
                let offset = self
                    .scroll
                    .get(level)
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(0.0, (content_height - height).max(0.0));
                let material_x = if self.rtl {
                    x + width - material_width
                } else {
                    x
                };
                let mut row_y = y + metrics.vertical_padding - offset;
                let rows = entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let h = Self::row_height(entry, metrics);
                        let bounds =
                            Rect::new(material_x, row_y, material_x + material_width, row_y + h);
                        row_y += h;
                        AppActionMenuRow { index, bounds }
                    })
                    .collect();
                panels.push(AppActionMenuPanel {
                    level,
                    bounds: Rect::new(material_x, y, material_x + material_width, y + height),
                    visible_bounds: Rect::new(x, y, x + width, y + height),
                    content_height,
                    scroll_offset: offset,
                    rows,
                    height_factor,
                    opacity,
                    progress,
                });
            }
        }
        let (height_factor, opacity) = self.animation(self.transition);
        AppActionMenuGeometry {
            metrics,
            panels,
            text_scale,
            label_font_size,
            label_line_height,
            label_letter_spacing,
            submenu_decoration_width,
            rtl: self.rtl,
            opacity,
            height_factor,
        }
    }

    fn row_key(base: &str, level: usize, index: usize) -> String {
        format!("{base}.menu.{level}.row.{index}")
    }

    /// Synchronize keyboard focus with `UiTree::focus` after `key` or
    /// `pointer_hover`, including after mounting a new submenu panel.
    pub fn focused_key(&self, base: &str) -> Option<String> {
        if !self.is_open {
            return None;
        }
        self.focused
            .iter()
            .enumerate()
            .rev()
            .find_map(|(level, index)| index.map(|index| Self::row_key(base, level, index)))
    }

    /// Synchronize an accessibility-initiated focus change with menu state.
    pub fn focus_row(&mut self, base: &str, key: &str) -> bool {
        self.focus_row_with_motion(base, key, false)
    }

    /// As `focus_row`, respecting the host's reduced-motion setting.
    pub fn focus_row_with_motion(&mut self, base: &str, key: &str, reduce_motion: bool) -> bool {
        if !self.is_open {
            return false;
        }
        for level in 0..=self.path.len() {
            let Some(entries) = self.entries_at(level) else {
                break;
            };
            let index = entries.iter().enumerate().find_map(|(index, entry)| {
                (entry.enabled() && Self::row_key(base, level, index) == key).then_some(index)
            });
            if let Some(index) = index {
                self.focus_index(level, index, reduce_motion);
                return true;
            }
        }
        false
    }

    fn focus_index(
        &mut self,
        level: usize,
        index: usize,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        let entry = self.entries_at(level)?.get(index)?;
        if !entry.enabled() {
            return None;
        }
        let submenu = matches!(entry, AppActionMenuEntry::Submenu(_));
        if submenu && self.path.get(level) == Some(&index) {
            let closed = self.path.len() > level + 1;
            self.path.truncate(level + 1);
            self.submenu_transitions.truncate(level + 1);
            self.focused.truncate(level + 2);
            self.scroll.truncate(level + 2);
            self.focused[level] = Some(index);
            self.focused[level + 1] = None;
            return closed.then_some(AppActionMenuEvent::SubmenuClosed);
        }
        let closed = self.path.len() > level;
        self.path.truncate(level);
        self.submenu_transitions.truncate(level);
        self.focused.truncate(level + 1);
        self.scroll.truncate(level + 1);
        self.focused[level] = Some(index);
        if submenu {
            self.path.push(index);
            self.submenu_transitions
                .push(if reduce_motion { 1.0 } else { 0.0 });
            self.focused.push(None);
            self.scroll.push(0.0);
            Some(AppActionMenuEvent::SubmenuOpened)
        } else if closed {
            Some(AppActionMenuEvent::SubmenuClosed)
        } else {
            None
        }
    }

    /// An optional standard trigger; custom trigger widgets can forward their
    /// click as `AppMenuTrigger::Primary` instead.
    pub fn trigger_view(&self, base: &str, label: &str) -> View {
        let format = if self.platform.is_desktop() {
            let (size, height) = AppDesktopDensity::BODY;
            TextFormat {
                font_size: Some(size),
                line_height: Some(height / size),
                ..TextFormat::default()
            }
        } else {
            TextFormat {
                font_size: Some(14.0),
                weight: 500.0,
                letter_spacing: 0.1,
                line_height: Some(1.43),
                ..TextFormat::default()
            }
        };
        View::button(
            format!("{base}.trigger"),
            self.semantic_label.as_deref().unwrap_or(label),
            ButtonStyle::Text,
        )
        .with_text_format(TextFormat {
            rtl: Some(self.rtl),
            platform_even_leading: true,
            ..format
        })
        .with_animated_button_hover()
        .disabled(!self.enabled)
    }

    /// Returns one semantic view per overlay panel, in the same order as geometry.
    /// `ui-core` currently maps these rows to buttons rather than native menu roles.
    pub fn panel_views(&self, base: &str, geometry: &AppActionMenuGeometry) -> Vec<View> {
        geometry
            .panels
            .iter()
            .filter_map(|panel| {
                let entries = self.entries_at(panel.level)?;
                let children = entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let key = Self::row_key(base, panel.level, index);
                        let mut node = match entry {
                            AppActionMenuEntry::Item(item) => {
                                View::button(key, item.label.clone(), ButtonStyle::Text)
                                    .disabled(!item.enabled || !self.is_open)
                            }
                            AppActionMenuEntry::Submenu(menu) => {
                                View::button(key, menu.label.clone(), ButtonStyle::Text)
                                    .disabled(!entry.enabled() || !self.is_open)
                                    .with_semantic_expanded(
                                        entry.enabled()
                                            && self.is_open
                                            && self.path.get(panel.level) == Some(&index),
                                    )
                            }
                            AppActionMenuEntry::Divider => View::new(key, Widget::Divider),
                        };
                        node.layout.height = Some(Self::row_height(entry, geometry.metrics) as f32);
                        node
                    })
                    .collect::<Vec<_>>();
                let layout = Layout {
                    width: Some(panel.bounds.width() as f32),
                    height: Some(panel.bounds.height() as f32),
                    padding: geometry.metrics.vertical_padding as f32,
                    rtl: geometry.rtl,
                    ..Layout::default()
                };
                Some(
                    View::new(
                        format!("{base}.menu.{}", panel.level),
                        Widget::Surface {
                            color: ColorRole::SurfaceContainerHigh,
                            radius: geometry.metrics.menu_radius as f32,
                        },
                    )
                    .with_layout(layout)
                    .with_children(children),
                )
            })
            .collect()
    }

    /// Build a positioned, interactive overlay for the same geometry used by
    /// pointer and keyboard input. Add it after the host content in the root
    /// view, forward its commands to `handle_command`, and rebuild after state
    /// changes or animation advances. Supply the host's actual text metrics.
    ///
    /// The current core exposes button rather than native menu-item semantics.
    pub fn overlay_view(
        &self,
        base: &str,
        viewport: Rect,
        geometry: &AppActionMenuGeometry,
        measure: &mut TextMeasure<'_>,
    ) -> Option<View> {
        self.overlay_view_styled(base, viewport, geometry, &mut |text, style| {
            measure(text, style.size)
        })
    }

    /// Record the shadow in sheet coordinates and the confirmed ripple in
    /// button coordinates, as RenderPhysicalShape and InkRipple do. The host
    /// still paints the surface tint, border and text in the usual order.
    pub fn paint_node(
        &self,
        base: &str,
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        color: impl Fn(ColorRole) -> Color,
    ) -> bool {
        if !self.local_paint || self.menubar {
            return false;
        }
        let Some(part) = node
            .key
            .strip_prefix(base)
            .and_then(|k| k.strip_prefix(".menu."))
        else {
            return false;
        };
        let b = node.bounds;
        let local = Rect::new(0., 0., b.width.into(), b.height.into());
        let transform = ui_render::Affine::translate((f64::from(b.x), f64::from(b.y)));
        if let Widget::Surface { radius, .. } = &node.widget
            && part.parse::<usize>().is_ok()
        {
            scene.push_transform(transform);
            scene.physical_shadow(
                ui_render::Path::rounded_rect(local, (*radius).into()),
                6.,
                color(ColorRole::Shadow).with_alpha(0.32),
                false,
            );
            scene.pop_transform();
            return false;
        }
        if let Some(style) = node.hit_target_style
            && let Some(ripple) = style.ink_ripple
            && let Some((role, alpha)) = style.ink_overlay
        {
            let [r, g, b, _] = color(role).to_rgba8();
            scene.push_transform(transform);
            // Material's ink canvas clips to its own box before the
            // contained ripple clips to the button's custom border.
            scene.push_clip(local);
            scene.push_clip_path(ui_render::Path::rounded_rect(local, style.radius.into()));
            scene.fill_circle(
                Point::new(ripple.center[0], ripple.center[1]),
                ripple.radius,
                Color::rgba(r, g, b, (f64::from(alpha) * ripple.opacity).round() as u8),
            );
            scene.pop_clip();
            scene.pop_clip();
            scene.pop_transform();
            return true;
        }
        false
    }

    /// Mounts the menu with the full text metrics provided by the host.
    pub fn overlay_view_styled(
        &self,
        base: &str,
        viewport: Rect,
        geometry: &AppActionMenuGeometry,
        measure: &mut StyledTextMeasure<'_>,
    ) -> Option<View> {
        let line_height =
            (geometry.label_line_height / geometry.text_scale) as f32 / geometry.label_font_size;
        let text_format = TextFormat {
            weight: if self.menubar { 500.0 } else { 400.0 },
            letter_spacing: geometry.label_letter_spacing,
            line_height: Some(line_height),
            rtl: Some(geometry.rtl),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let style = TextStyle {
            weight: text_format.weight,
            letter_spacing: text_format.letter_spacing,
            line_height: text_format.line_height,
            ..TextStyle::new(geometry.label_font_size * geometry.text_scale as f32)
        };
        let mut measure_text = |text: &str, _: f32| measure(text, style);
        let measure = &mut measure_text;
        if !self.is_visible() {
            return None;
        }
        let barrier = View::new(
            format!("{base}.menu.barrier"),
            Widget::HitTarget {
                label: String::new(),
            },
        )
        .with_layout(menu_at(Rect::new(
            0.0,
            0.0,
            viewport.width(),
            viewport.height(),
        )))
        .with_semantics_excluded();
        let mut layers = vec![barrier];
        let m = geometry.metrics;
        for panel in &geometry.panels {
            let Some(entries) = self.entries_at(panel.level) else {
                continue;
            };
            let width = panel.bounds.width();
            let height = panel.bounds.height();
            let guard = View::new(
                format!("{base}.menu.{}.guard", panel.level),
                Widget::HitTarget {
                    label: String::new(),
                },
            )
            .with_layout(menu_at(Rect::new(0.0, 0.0, width, height)))
            .with_semantics_excluded();
            let mut children = Vec::new();
            for row in &panel.rows {
                let Some(entry) = entries.get(row.index) else {
                    continue;
                };
                let key = Self::row_key(base, panel.level, row.index);
                let opacity = self.item_opacity(panel.progress, row.index, entries.len());
                let row_rect = Rect::new(
                    0.0,
                    row.bounds.y0 - panel.bounds.y0 - m.vertical_padding,
                    width,
                    row.bounds.y1 - panel.bounds.y0 - m.vertical_padding,
                );
                if matches!(entry, AppActionMenuEntry::Divider) {
                    let line = Rect::new(
                        0.0,
                        row_rect.y0 + m.vertical_padding,
                        width,
                        row_rect.y0 + m.vertical_padding + 1.0,
                    );
                    let divider = View::new(
                        key,
                        Widget::Surface {
                            color: ColorRole::OutlineVariant,
                            radius: 0.0,
                        },
                    )
                    .with_layout(menu_at(line))
                    .with_surface_alpha(0.45)
                    .with_semantics_excluded();
                    children.push(if opacity < 1.0 {
                        divider.with_opacity(opacity)
                    } else {
                        divider
                    });
                    continue;
                }
                let (label, icon, shortcut, destructive, submenu) = match entry {
                    AppActionMenuEntry::Item(item) => (
                        item.label.as_str(),
                        item.icon.as_deref(),
                        item.shortcut.as_deref(),
                        item.destructive,
                        false,
                    ),
                    AppActionMenuEntry::Submenu(menu) => {
                        (menu.label.as_str(), menu.icon.as_deref(), None, false, true)
                    }
                    AppActionMenuEntry::Divider => unreachable!(),
                };
                let color = if destructive && entry.enabled() {
                    ColorRole::Error
                } else {
                    ColorRole::OnSurface
                };
                let font = geometry.label_font_size * geometry.text_scale as f32;
                let row_height = row_rect.height();
                let icon_x = if geometry.rtl {
                    width - m.horizontal_padding - m.icon_size
                } else {
                    m.horizontal_padding
                };
                let trailing = shortcut
                    .map(|value| measure(value, font).width + m.shortcut_gap)
                    .unwrap_or(if submenu {
                        geometry.submenu_decoration_width
                    } else {
                        0.0
                    });
                let mark = self
                    .choice_rows
                    .get(&row.index)
                    .filter(|_| panel.level == 0);
                let leading = if self.menubar && icon.is_none() && mark.is_none() {
                    0.0
                } else {
                    m.icon_size + m.icon_gap
                };
                let text_width = (width - 2.0 * m.horizontal_padding - leading - trailing).max(0.0);
                let text_left = if geometry.rtl {
                    m.horizontal_padding + trailing
                } else {
                    icon_x + leading
                };
                let visible_label = ellipsize(label, text_width, font, measure);
                let label_width = measure(&visible_label, font).width;
                let label_x = if geometry.rtl {
                    text_left + (text_width - label_width).max(0.0)
                } else {
                    text_left
                };
                let text_y = (row_height - geometry.label_line_height) / 2.0;
                let mut content = vec![
                    menu_text(
                        format!("{key}.label"),
                        visible_label,
                        geometry.label_font_size,
                        color,
                        Rect::new(
                            label_x,
                            text_y,
                            label_x + label_width.min(text_width),
                            text_y + geometry.label_line_height,
                        ),
                    )
                    .with_text_format(text_format),
                ];
                if mark.is_some() {
                    content.push(
                        View::group(format!("{key}.mark"), [])
                            .with_layout(menu_at(Rect::new(
                                icon_x,
                                (row_height - m.icon_size) / 2.,
                                icon_x + m.icon_size,
                                (row_height + m.icon_size) / 2.,
                            )))
                            .with_semantics_excluded(),
                    );
                } else if let AppActionMenuEntry::Item(item) = entry
                    && let Some(&icon) = self.view_icons.get(&item.id)
                {
                    let y = (row_height - m.icon_size) / 2.0;
                    content.push(
                        View::new(
                            format!("{key}.icon"),
                            Widget::Icon {
                                icon,
                                size: m.icon_size as f32,
                                color,
                            },
                        )
                        .with_layout(menu_at(Rect::new(
                            icon_x,
                            y,
                            icon_x + m.icon_size,
                            y + m.icon_size,
                        )))
                        .with_semantics_excluded(),
                    );
                } else if let Some(icon) = icon {
                    content.push(
                        menu_text(
                            format!("{key}.icon"),
                            icon.to_owned(),
                            (m.icon_size / geometry.text_scale) as f32,
                            color,
                            Rect::new(
                                icon_x,
                                (row_height - m.icon_size) / 2.0,
                                icon_x + m.icon_size,
                                (row_height + m.icon_size) / 2.0,
                            ),
                        )
                        .with_text_format(TextFormat {
                            line_height: Some(1.0),
                            platform_even_leading: true,
                            ..TextFormat::default()
                        }),
                    );
                }
                if let Some(shortcut) = shortcut {
                    let size = measure(shortcut, font);
                    let x = if geometry.rtl {
                        m.horizontal_padding
                    } else {
                        width - m.horizontal_padding - size.width
                    };
                    content.push(
                        menu_text(
                            format!("{key}.shortcut"),
                            shortcut.to_owned(),
                            geometry.label_font_size,
                            if entry.enabled() {
                                ColorRole::OnSurfaceVariant
                            } else {
                                ColorRole::OnSurface
                            },
                            Rect::new(
                                x,
                                text_y,
                                x + size.width,
                                text_y + geometry.label_line_height,
                            ),
                        )
                        .with_text_format(text_format),
                    );
                } else if submenu {
                    let x = if geometry.rtl {
                        m.horizontal_padding
                    } else {
                        width - m.horizontal_padding - m.icon_size
                    };
                    content.push(
                        View::new(
                            format!("{key}.chevron"),
                            Widget::Icon {
                                icon: if geometry.rtl {
                                    MaterialIcon::ChevronLeftRounded
                                } else {
                                    MaterialIcon::ChevronRightRounded
                                },
                                size: m.icon_size as f32,
                                color: if entry.enabled() {
                                    ColorRole::OnSurfaceVariant
                                } else {
                                    ColorRole::OnSurface
                                },
                            },
                        )
                        .with_layout(menu_at(Rect::new(
                            x,
                            (row_height - m.icon_size) / 2.0,
                            x + m.icon_size,
                            (row_height + m.icon_size) / 2.0,
                        )))
                        .with_semantics_excluded(),
                    );
                }
                if self.menubar {
                    // MPStateLayer is the last child, above every glyph.
                    content.push(
                        View::group(format!("{key}.state"), [])
                            .with_layout(menu_at(Rect::new(0., 0., width, row_height)))
                            .with_semantics_excluded(),
                    );
                }
                let mut ink = HitTargetStyle::new(
                    ColorRole::OnSurface,
                    m.item_radius as f32,
                    0.08,
                    0.08,
                    0.08,
                )
                .with_composited_focus();
                if let Some((level, index, point, age)) = self.selection_ink
                    && level == panel.level
                    && index == row.index
                {
                    ink = ink.with_ink_overlay(ColorRole::OnSurface, 20);
                    ink.ink_ripple = crate::motion::confirmed_ripple(point, age, width, row_height);
                }
                let mut target = View::new(
                    key,
                    Widget::HitTarget {
                        label: label.to_owned(),
                    },
                )
                .with_layout(menu_at(row_rect))
                .with_hit_target_style(ink)
                .with_children(content)
                .disabled(!entry.enabled());
                if let Some(checked) = mark {
                    target = target.with_semantic_selected(*checked);
                }
                if !self.is_open {
                    target = target.with_input_excluded();
                }
                // Flutter records a translation rather than an opacity layer at full alpha.
                if opacity < 1.0 {
                    target = target
                        .with_opacity(opacity)
                        .with_opacity_layer_bounds(Bounds::new(
                            0.0,
                            0.0,
                            row_rect.width() as f32,
                            row_rect.height() as f32,
                        ));
                }
                if submenu {
                    target = target.with_semantic_expanded(
                        entry.enabled()
                            && self.is_open
                            && self.path.get(panel.level) == Some(&row.index),
                    );
                }
                children.push(target);
            }
            let radius = m.menu_radius as f32;
            let mut content = View::group(format!("{base}.menu.{}.content", panel.level), children)
                .with_layout(menu_at(Rect::new(
                    0.0,
                    m.vertical_padding,
                    width,
                    (height - m.vertical_padding).max(m.vertical_padding),
                )));
            // SingleChildScrollView clips only overflowing content. The
            // animated sheet already clips its own changing outer height.
            if self.menubar {
                // MPMenu's decorated container clips the row stack.
                content = content.with_clip_radii(CornerRadii::default());
            } else if panel.content_height > height || panel.scroll_offset != 0.0 {
                content = content.with_hard_clip_rect();
            }
            let bounds = Rect::new(
                panel.bounds.x0 - viewport.x0,
                panel.bounds.y0 - viewport.y0,
                panel.bounds.x1 - viewport.x0,
                panel.bounds.y0 - viewport.y0 + height * panel.height_factor,
            );
            let key = format!("{base}.menu.{}", panel.level);
            let alpha = quantized_menu_opacity(f64::from(panel.opacity));
            let surface = if self.menubar {
                menubar::sheet(key.clone(), radius, alpha).with_children([guard, content])
            } else {
                let border =
                    menu_panel_border(format!("{key}.border"), radius, width, bounds.height());
                let mut sheet = menu_panel_surface(key.clone(), radius, alpha, None);
                if self.local_paint {
                    sheet.physical_shadow = None;
                }
                sheet.with_children([guard, content, border])
            };
            if panel.bounds != panel.visible_bounds {
                // Flutter's UnconstrainedBox hard-clips the larger surface and its shadow.
                let viewport_clip = panel.visible_bounds - viewport.origin().to_vec2();
                let inside_clip = bounds - viewport_clip.origin().to_vec2();
                layers.push(
                    View::group(
                        format!("{key}.width-clip"),
                        [surface.with_layout(menu_at(inside_clip))],
                    )
                    .with_layout(menu_at(viewport_clip))
                    .with_clip_radii(CornerRadii::default()),
                );
            } else {
                layers.push(surface.with_layout(menu_at(bounds)));
            }
        }
        Some(View::group(format!("{base}.menu.overlay"), layers).with_layout(menu_at(viewport)))
    }

    fn activate(
        &mut self,
        level: usize,
        index: usize,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        if !self.is_open {
            return None;
        }
        let entry = self.entries_at(level)?.get(index)?;
        if !entry.enabled() {
            return None;
        }
        // Selecting a leaf dismisses the entire overlay. Keep the existing
        // submenu path for its exit frame, including when the leaf belongs to
        // a parent panel. The next trigger clears the path.
        if let AppActionMenuEntry::Item(item) = entry {
            let action = item.id.clone();
            self.focused[level] = Some(index);
            self.close(reduce_motion);
            return Some(AppActionMenuEvent::Selected(action));
        }
        let was_expanded = self.path.get(level) == Some(&index);
        self.path.truncate(level);
        self.submenu_transitions.truncate(level);
        self.focused.truncate(level + 1);
        self.scroll.truncate(level + 1);
        self.focused[level] = Some(index);
        if was_expanded {
            return Some(AppActionMenuEvent::SubmenuClosed);
        }
        self.path.push(index);
        self.submenu_transitions
            .push(if reduce_motion { 1.0 } else { 0.0 });
        self.focused.push(None);
        self.scroll.push(0.0);
        Some(AppActionMenuEvent::SubmenuOpened)
    }

    /// Use the split button's menu half as the anchor. The main action is
    /// deliberately left to the host, even when a popup is already visible.
    pub fn handle_split_command(
        &mut self,
        base: &str,
        command: &Command,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        if let Command::Click { key } = command {
            if key == &format!("{base}.menu") {
                if self.entries.is_empty() {
                    return self.close(reduce_motion);
                }
                return self.trigger(AppMenuTrigger::Primary, reduce_motion);
            }
            if key == &format!("{base}.main") {
                return None;
            }
        }
        self.handle_command(base, command, reduce_motion)
    }

    pub fn handle_command(
        &mut self,
        base: &str,
        command: &Command,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        self.handle_command_at(base, command, None, reduce_motion)
    }

    /// Confirm a mounted pointer activation at its row-local origin. Keyboard
    /// and semantic actions use handle_command without a synthetic pointer.
    pub fn handle_command_at(
        &mut self,
        base: &str,
        command: &Command,
        local: Option<Point>,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        let Command::Click { key } = command else {
            return if matches!(command, Command::Back) {
                self.close(reduce_motion)
            } else {
                None
            };
        };
        if key == &format!("{base}.trigger") {
            return self.trigger(AppMenuTrigger::Primary, reduce_motion);
        }
        if key == &format!("{base}.menu.barrier") {
            return self.close(reduce_motion);
        }
        for level in 0..=self.path.len() {
            let count = self.entries_at(level).map_or(0, |entries| entries.len());
            for index in 0..count {
                if *key == Self::row_key(base, level, index) {
                    let event = self.activate(level, index, reduce_motion);
                    if let Some(point) = local
                        && matches!(event, Some(AppActionMenuEvent::Selected(_)))
                        && !reduce_motion
                        && self.platform.is_desktop()
                    {
                        self.selection_ink = Some((level, index, point, 0.0));
                    }
                    return event;
                }
            }
        }
        None
    }

    /// Requests a submenu state without activating leaf actions or toggling
    /// an already matching state. Hosts can forward accessibility actions here.
    pub fn set_submenu_expanded(
        &mut self,
        base: &str,
        key: &str,
        expanded: bool,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        if !self.is_open || !self.enabled {
            return None;
        }
        let row = key.strip_prefix(base)?.strip_prefix(".menu.")?;
        let (level, index) = row.split_once(".row.")?;
        let level = level.parse::<usize>().ok()?;
        let index = index.parse::<usize>().ok()?;
        if level > self.path.len() || (self.path.get(level) == Some(&index)) == expanded {
            return None;
        }
        let entry = self.entries_at(level)?.get(index)?;
        if !matches!(entry, AppActionMenuEntry::Submenu(_)) || !entry.enabled() {
            return None;
        }
        self.activate(level, index, reduce_motion)
    }

    pub fn key(&mut self, key: KeyInput, reduce_motion: bool) -> Option<AppActionMenuEvent> {
        if !self.is_open {
            return None;
        }
        if key == KeyInput::Escape {
            return self.close(reduce_motion);
        }
        if key == KeyInput::Tab {
            return self.tab(false, reduce_motion);
        }
        let level = self.focused.iter().rposition(Option::is_some).unwrap_or(0);
        let open_key = if self.rtl {
            KeyInput::Left
        } else {
            KeyInput::Right
        };
        let close_key = if self.rtl {
            KeyInput::Right
        } else {
            KeyInput::Left
        };
        if key == close_key {
            let parent_level = level.checked_sub(1)?;
            let parent_index = *self.path.get(parent_level)?;
            return self.focus_index(parent_level, parent_index, reduce_motion);
        }
        if key == open_key {
            let index = self.focused[level]?;
            if !matches!(
                self.entries_at(level)?.get(index),
                Some(AppActionMenuEntry::Submenu(_))
            ) {
                return None;
            }
            let event = if self.path.get(level) == Some(&index) {
                None
            } else {
                self.activate(level, index, reduce_motion)
            };
            let first = self
                .entries_at(level + 1)?
                .iter()
                .position(AppActionMenuEntry::enabled);
            if let Some(first) = first {
                self.focused[level + 1] = Some(first);
            }
            return event;
        }
        if matches!(key, KeyInput::Enter | KeyInput::Space) {
            return self.activate(level, self.focused[level]?, reduce_motion);
        }
        let entries = self.entries_at(level)?;
        let enabled: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.enabled().then_some(i))
            .collect();
        if enabled.is_empty() {
            return None;
        }
        let current =
            self.focused[level].and_then(|index| enabled.iter().position(|i| *i == index));
        let next = match key {
            KeyInput::Home => Some(0),
            KeyInput::End => Some(enabled.len() - 1),
            KeyInput::Down => Some(current.map_or(0, |i| (i + 1).min(enabled.len() - 1))),
            KeyInput::Up => Some(current.map_or(enabled.len() - 1, |i| i.saturating_sub(1))),
            _ => None,
        };
        if let Some(index) = next {
            if self.focused[level] != Some(enabled[index]) {
                return self.focus_index(level, enabled[index], reduce_motion);
            }
        }
        None
    }

    /// Traverse the current menu with Tab, including reverse Shift+Tab.
    pub fn tab(&mut self, reverse: bool, reduce_motion: bool) -> Option<AppActionMenuEvent> {
        if !self.is_open {
            return None;
        }
        let level = self.focused.iter().rposition(Option::is_some).unwrap_or(0);
        let enabled: Vec<usize> = self
            .entries_at(level)?
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.enabled().then_some(index))
            .collect();
        if enabled.is_empty() {
            return None;
        }
        let current =
            self.focused[level].and_then(|index| enabled.iter().position(|item| *item == index));
        let next = if reverse {
            current.map_or(enabled.len() - 1, |index| {
                (index + enabled.len() - 1) % enabled.len()
            })
        } else {
            current.map_or(0, |index| (index + 1) % enabled.len())
        };
        self.focus_index(level, enabled[next], reduce_motion)
    }

    /// Desktop hover changes focus and opens submenus with Flutter's zero-delay
    /// default. The host should forward pointer motion only for mouse input.
    pub fn pointer_hover(
        &mut self,
        point: Point,
        geometry: &AppActionMenuGeometry,
        reduce_motion: bool,
    ) -> Option<AppActionMenuEvent> {
        if !self.is_open || !self.platform.is_desktop() {
            return None;
        }
        let panel = geometry
            .panels
            .iter()
            .rev()
            .find(|panel| panel.painted_bounds().contains(point))?;
        let row = panel.rows.iter().find(|row| row.bounds.contains(point))?;
        self.focus_index(panel.level, row.index, reduce_motion)
    }

    /// Scrolls a panel. Recalculate geometry afterwards.
    pub fn scroll_at(
        &mut self,
        point: Point,
        delta: f64,
        geometry: &AppActionMenuGeometry,
    ) -> bool {
        if !self.is_open {
            return false;
        }
        let Some(panel) = geometry
            .panels
            .iter()
            .rev()
            .find(|panel| panel.painted_bounds().contains(point))
        else {
            return false;
        };
        let Some(offset) = self.scroll.get_mut(panel.level) else {
            return false;
        };
        *offset = (panel.scroll_offset + delta)
            .clamp(0.0, (panel.content_height - panel.bounds.height()).max(0.0));
        true
    }

    /// Returns true when the tap belongs to the popup, including an outside tap
    /// that closes it. A host should not send that outside tap to content below.
    pub fn pointer_up(
        &mut self,
        point: Point,
        geometry: &AppActionMenuGeometry,
        reduce_motion: bool,
    ) -> (bool, Option<AppActionMenuEvent>) {
        if !self.is_open {
            return (self.is_visible(), None);
        }
        if let Some(panel) = geometry
            .panels
            .iter()
            .rev()
            .find(|panel| panel.painted_bounds().contains(point))
        {
            let row = panel.rows.iter().find(|row| row.bounds.contains(point));
            let event = row.and_then(|row| self.activate(panel.level, row.index, reduce_motion));
            if let Some(row) = row
                && matches!(event, Some(AppActionMenuEvent::Selected(_)))
                && !reduce_motion
                && self.platform.is_desktop()
            {
                let local = point - row.bounds.origin().to_vec2();
                self.selection_ink = Some((panel.level, row.index, local, 0.0));
            }
            return (true, event);
        }
        (true, self.close(reduce_motion))
    }

    /// Makes the focused keyboard row visible on the next layout pass.
    pub fn reveal_focus(&mut self, geometry: &AppActionMenuGeometry) {
        let Some(level) = self.focused.iter().rposition(Option::is_some) else {
            return;
        };
        let Some(panel) = geometry.panels.get(level) else {
            return;
        };
        let Some(row) =
            self.focused[level].and_then(|index| panel.rows.iter().find(|row| row.index == index))
        else {
            return;
        };
        let top = panel.bounds.y0 + geometry.metrics.vertical_padding;
        let bottom = panel.bounds.y1 - geometry.metrics.vertical_padding;
        let delta = if row.bounds.y0 < top {
            row.bounds.y0 - top
        } else if row.bounds.y1 > bottom {
            row.bounds.y1 - bottom
        } else {
            0.0
        };
        self.scroll[level] = (panel.scroll_offset + delta)
            .clamp(0.0, (panel.content_height - panel.bounds.height()).max(0.0));
    }

    /// Paints all panels; host paints the trigger separately. Icons are supplied
    /// as font glyphs and require the host to register their font.
    pub fn paint(
        &self,
        scene: &mut Scene,
        geometry: &AppActionMenuGeometry,
        colors: AppActionMenuColors,
        measure: &mut TextMeasure<'_>,
    ) {
        let m = geometry.metrics;
        for panel in &geometry.panels {
            let Some(entries) = self.entries_at(panel.level) else {
                continue;
            };
            let clip = Rect::new(
                panel.bounds.x0,
                panel.bounds.y0,
                panel.bounds.x1,
                panel.bounds.y0 + panel.bounds.height() * panel.height_factor,
            );
            let overflow = panel.bounds != panel.visible_bounds;
            if overflow {
                scene.push_clip(panel.visible_bounds);
            }
            scene.push_opacity(panel.opacity);
            scene.shadow(
                panel.bounds,
                m.menu_radius as f32,
                6.0,
                colors.shadow.with_alpha(0.32),
            );
            scene.push_clip(clip);
            scene.fill_rect(panel.bounds, m.menu_radius, colors.surface);
            scene.stroke_rect(
                panel.bounds,
                m.menu_radius,
                colors.outline_variant.with_alpha(0.36),
                1.0,
            );
            scene.push_clip(Rect::new(
                panel.bounds.x0,
                panel.bounds.y0 + m.vertical_padding,
                panel.bounds.x1,
                (panel.bounds.y1 - m.vertical_padding).max(panel.bounds.y0 + m.vertical_padding),
            ));
            for row in &panel.rows {
                let Some(entry) = entries.get(row.index) else {
                    continue;
                };
                if row.bounds.y1 < panel.bounds.y0 || row.bounds.y0 > panel.bounds.y1 {
                    continue;
                }
                let item_opacity = self.item_opacity(panel.progress, row.index, entries.len());
                scene.push_opacity(item_opacity);
                if matches!(entry, AppActionMenuEntry::Divider) {
                    let y = (row.bounds.y0 + row.bounds.y1) / 2.0;
                    scene.fill_rect(
                        Rect::new(row.bounds.x0, y, row.bounds.x1, y + 1.0),
                        0.0,
                        colors.outline_variant.with_alpha(0.45),
                    );
                    scene.pop_opacity();
                    continue;
                }
                let focused = self.focused.get(panel.level).copied().flatten() == Some(row.index);
                if focused {
                    scene.fill_rect(
                        row.bounds,
                        m.item_radius,
                        colors.on_surface.with_alpha(0.08),
                    );
                }
                let (label, icon, shortcut, destructive) = match entry {
                    AppActionMenuEntry::Item(item) => (
                        item.label.as_str(),
                        item.icon.as_deref(),
                        item.shortcut.as_deref(),
                        item.destructive,
                    ),
                    AppActionMenuEntry::Submenu(menu) => {
                        (menu.label.as_str(), menu.icon.as_deref(), None, false)
                    }
                    AppActionMenuEntry::Divider => continue,
                };
                let fg = if !entry.enabled() {
                    colors.on_surface.with_alpha(0.38)
                } else if destructive {
                    colors.error
                } else {
                    colors.on_surface
                };
                let font = geometry.label_font_size * geometry.text_scale as f32;
                let icon_x = if geometry.rtl {
                    row.bounds.x1 - m.horizontal_padding - m.icon_size
                } else {
                    row.bounds.x0 + m.horizontal_padding
                };
                if let Some(icon) = icon {
                    scene.text(
                        Point::new(
                            icon_x,
                            row.bounds.y0 + (row.bounds.height() - m.icon_size) / 2.0,
                        ),
                        icon,
                        m.icon_size as f32,
                        fg,
                    );
                }
                let trailing = shortcut
                    .map(|s| measure(s, font).width + m.shortcut_gap)
                    .unwrap_or(if matches!(entry, AppActionMenuEntry::Submenu(_)) {
                        geometry.submenu_decoration_width
                    } else {
                        0.0
                    });
                let text_width = (row.bounds.width()
                    - 2.0 * m.horizontal_padding
                    - m.icon_size
                    - m.icon_gap
                    - trailing)
                    .max(0.0);
                let text_x = if geometry.rtl {
                    row.bounds.x0 + m.horizontal_padding + trailing
                } else {
                    icon_x + m.icon_size + m.icon_gap
                };
                let label = ellipsize(label, text_width, font, measure);
                let text_y =
                    row.bounds.y0 + (row.bounds.height() - geometry.label_line_height) / 2.0;
                scene.text(Point::new(text_x, text_y), &label, font, fg);
                if let Some(shortcut) = shortcut {
                    let width = measure(shortcut, font).width;
                    let x = if geometry.rtl {
                        row.bounds.x0 + m.horizontal_padding
                    } else {
                        row.bounds.x1 - m.horizontal_padding - width
                    };
                    scene.text(
                        Point::new(x, text_y),
                        shortcut,
                        font,
                        if entry.enabled() {
                            colors.on_surface_variant
                        } else {
                            colors.on_surface.with_alpha(0.38)
                        },
                    );
                } else if matches!(entry, AppActionMenuEntry::Submenu(_)) {
                    let x = if geometry.rtl {
                        row.bounds.x0 + m.horizontal_padding + 5.0
                    } else {
                        row.bounds.x1 - m.horizontal_padding - 5.0
                    };
                    let y = (row.bounds.y0 + row.bounds.y1) / 2.0;
                    let d = if geometry.rtl { -1.0 } else { 1.0 };
                    let mut chevron = BezPath::new();
                    chevron.move_to((x - 2.5 * d, y - 4.0));
                    chevron.line_to((x + 2.0 * d, y));
                    chevron.line_to((x - 2.5 * d, y + 4.0));
                    let arrow_color = if entry.enabled() {
                        colors.on_surface_variant
                    } else {
                        fg
                    };
                    scene.stroke_path_round(chevron, arrow_color, 1.7);
                }
                scene.pop_opacity();
            }
            scene.pop_clip();
            scene.pop_clip();
            scene.pop_opacity();
            if overflow {
                scene.pop_clip();
            }
        }
    }
}

fn quantized_menu_opacity(opacity: f64) -> f32 {
    (opacity * 255.0).round() as f32 / 255.0
}

pub(crate) fn menu_panel_surface(
    key: String,
    radius: f32,
    opacity: f32,
    tint: Option<[u8; 4]>,
) -> View {
    let surface = View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerHigh,
            radius,
        },
    )
    .with_surface_tint(SurfaceTint {
        color: tint,
        // Flutter quantizes the 11% tint opacity at elevation 6.
        opacity: 28,
    })
    .with_physical_shadow(PhysicalShadow {
        elevation: 6.0,
        color: ColorRole::Shadow,
        alpha: 0.32,
        transparent_occluder: false,
    })
    .with_clip_radii(CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_right: radius,
        bottom_left: radius,
    });
    // Flutter's OpacityLayer uses an offset layer when completely opaque.
    if opacity < 1.0 {
        surface.with_opacity(opacity)
    } else {
        surface
    }
}

pub(crate) fn menu_panel_border(key: String, radius: f32, width: f64, height: f64) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerHigh,
            radius,
        },
    )
    .with_layout(menu_at(Rect::new(0.0, 0.0, width, height)))
    .with_surface_alpha(0.0)
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 0.36)
    .with_semantics_excluded()
}

fn menu_at(rect: Rect) -> Layout {
    Layout {
        width: Some(rect.width().max(0.0) as f32),
        height: Some(rect.height().max(0.0) as f32),
        absolute: Some(AbsolutePosition {
            left: rect.x0 as f32,
            top: rect.y0 as f32,
        }),
        ..Layout::default()
    }
}

fn menu_text(key: String, text: String, size: f32, color: ColorRole, bounds: Rect) -> View {
    View::new(
        key,
        Widget::Text {
            text,
            size,
            color,
            heading: false,
        },
    )
    .with_layout(menu_at(bounds))
    .with_semantics_excluded()
}

fn ellipsize(text: &str, max_width: f64, size: f32, measure: &mut TextMeasure<'_>) -> String {
    if measure(text, size).width <= max_width {
        return text.to_owned();
    }
    let mut prefix = text.to_owned();
    while !prefix.is_empty() {
        prefix.pop();
        let candidate = format!("{prefix}…");
        if measure(&candidate, size).width <= max_width {
            return candidate;
        }
    }
    if measure("…", size).width <= max_width {
        "…".to_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_core::{Input, Phase, Size as UiSize, UiTree};
    use ui_render::Size;

    fn measure(text: &str, size: f32) -> Size {
        Size::new(
            text.chars().count() as f64 * f64::from(size) * 0.5,
            f64::from(size),
        )
    }

    #[test]
    fn split_anchor_matches_flutter_desktop_and_touch() {
        let viewport = Rect::new(0., 0., 360., 640.);
        for (platform, desktop) in [
            (AppMenuPlatform::Windows, true),
            (AppMenuPlatform::Android, false),
        ] {
            let mut menu = AppAdaptiveActionMenu::new(
                vec![AppActionMenuEntry::Item(AppActionMenuItem::new(
                    "save-as",
                    "另存为",
                ))],
                platform,
            );
            menu.set_view_icon("save-as", MaterialIcon::SaveOutlined);
            let click = Command::Click {
                key: "save.menu".into(),
            };
            assert_eq!(
                menu.handle_split_command("save", &click, true),
                Some(AppActionMenuEvent::Opened)
            );
            for bottom in [false, true] {
                let (anchor, left, top) = if bottom {
                    (
                        Rect::new(296., 576., 344., 624.),
                        184.,
                        if desktop { 536. } else { 504. },
                    )
                } else {
                    (Rect::new(152., 24., 200., 72.), 152., 80.)
                };
                let geometry = menu.geometry(
                    anchor,
                    viewport,
                    ViewportInsets::default(),
                    desktop,
                    1.,
                    &mut measure,
                );
                let panel = &geometry.panels[0];
                let (height, padding) = if desktop { (32., 4.) } else { (64., 8.) };
                assert_eq!(
                    panel.painted_bounds(),
                    Rect::new(left, top, left + 176., top + height)
                );
                assert_eq!(
                    panel.rows[0].bounds,
                    Rect::new(left, top + padding, left + 176., top + height - padding)
                );
                let overlay = menu
                    .overlay_view("save", viewport, &geometry, &mut measure)
                    .unwrap();
                let mut tree = UiTree::default();
                tree.reconcile(overlay).unwrap();
                tree.layout(UiSize::new(360., 640.), |_, _, _| UiSize::new(40., 16.))
                    .unwrap();
                assert!(tree.snapshot(0).nodes.iter().any(|node| matches!(
                    node.widget,
                    Widget::Icon {
                        icon: MaterialIcon::SaveOutlined,
                        ..
                    }
                )));
                assert!(tree.node_contains(
                    "save.menu.0.row.0",
                    left as f32 + 88.,
                    (top + height / 2.) as f32
                ));
            }
        }
    }

    #[test]
    fn expressive_components_split_selection() {
        let mut menu = AppAdaptiveActionMenu::new(
            vec![AppActionMenuEntry::Item(AppActionMenuItem::new(
                "image", "图片",
            ))],
            AppMenuPlatform::Windows,
        );
        let click = |key: &str| Command::Click { key: key.into() };
        let toggle = click("export.menu");
        assert_eq!(
            menu.handle_split_command("export", &click("export.main"), true),
            None
        );
        assert_eq!(
            menu.handle_split_command("export", &toggle, true),
            Some(AppActionMenuEvent::Opened)
        );
        assert_eq!(
            menu.handle_split_command("export", &toggle, true),
            Some(AppActionMenuEvent::Closed)
        );
        menu.handle_split_command("export", &toggle, true);
        let row = AppAdaptiveActionMenu::row_key("export", 0, 0);
        assert_eq!(
            menu.handle_split_command("export", &click(&row), true),
            Some(AppActionMenuEvent::Selected("image".into()))
        );
        assert!(!menu.is_open());
        menu.entries.clear();
        assert_eq!(menu.handle_split_command("export", &toggle, true), None);
    }

    #[test]
    fn test_action_menu_view_interaction_and_narrow_layout() {
        let mut disabled = AppActionMenuItem::new("disabled", "Off");
        disabled.enabled = false;
        disabled.destructive = true;
        disabled.shortcut = Some("Ctrl+D".into());
        let mut delete = AppActionMenuItem::new("delete", "Delete");
        delete.destructive = true;
        let mut menu = AppAdaptiveActionMenu::new(
            vec![
                AppActionMenuEntry::Item(disabled),
                AppActionMenuEntry::Submenu(AppActionSubmenu {
                    label: "More".into(),
                    icon: None,
                    entries: vec![
                        AppActionMenuEntry::Item(AppActionMenuItem::new("child", "Child")),
                        AppActionMenuEntry::Submenu(AppActionSubmenu {
                            label: "Nested".into(),
                            icon: None,
                            entries: vec![AppActionMenuEntry::Item(AppActionMenuItem::new(
                                "grandchild",
                                "Grandchild",
                            ))],
                            wide: false,
                        }),
                    ],
                    wide: false,
                }),
                AppActionMenuEntry::Divider,
                AppActionMenuEntry::Item(delete),
                AppActionMenuEntry::Submenu(AppActionSubmenu {
                    label: "Empty".into(),
                    icon: None,
                    entries: vec![],
                    wide: false,
                }),
            ],
            AppMenuPlatform::Windows,
        );
        let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);
        let trigger = Rect::new(24.0, 10.0, 184.0, 42.0);
        assert_eq!(
            menu.trigger(AppMenuTrigger::Keyboard, true),
            Some(AppActionMenuEvent::Opened)
        );
        let geometry = menu.geometry(
            trigger,
            viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        let mut tree = UiTree::default();
        tree.reconcile(
            menu.overlay_view("actions", viewport, &geometry, &mut measure)
                .unwrap(),
        )
        .unwrap();
        tree.layout(UiSize::new(320.0, 240.0), |text, size, _| {
            let size = measure(text, size);
            UiSize::new(size.width as f32, size.height as f32)
        })
        .unwrap();
        let snapshot = tree.snapshot(0);
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.0.row.1")
                .unwrap()
                .semantic_expanded,
            Some(false)
        );
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.0.row.3")
                .unwrap()
                .semantic_expanded,
            None
        );
        let empty = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "actions.menu.0.row.4")
            .unwrap();
        assert!(empty.disabled);
        assert_eq!(empty.semantic_expanded, Some(false));
        assert_eq!(
            menu.key(KeyInput::Down, true),
            Some(AppActionMenuEvent::SubmenuOpened)
        );
        assert_eq!(
            menu.focused_key("actions").as_deref(),
            Some("actions.menu.0.row.1")
        );
        assert!(!menu.focus_row("actions", "actions.menu.0.row.0"));
        assert!(!menu.focus_row("actions", "actions.menu.0.row.4"));
        assert!(menu.focus_row_with_motion("actions", "actions.menu.0.row.1", true));
        assert_eq!(menu.key(KeyInput::Right, true), None);
        assert_eq!(
            menu.focused_key("actions").as_deref(),
            Some("actions.menu.1.row.0")
        );
        let geometry = menu.geometry(
            trigger,
            viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        assert_eq!(geometry.panels.len(), 2);
        assert_eq!(geometry.panels[0].bounds.x0, 24.0);
        assert_eq!(geometry.panels[0].bounds.x1, 200.0);
        assert_eq!(geometry.panels[1].bounds.x0, 144.0);
        assert_eq!(geometry.panels[1].bounds.x1, 320.0);
        tree.reconcile(
            menu.overlay_view("actions", viewport, &geometry, &mut measure)
                .unwrap(),
        )
        .unwrap();
        tree.layout(UiSize::new(320.0, 240.0), |text, size, _| {
            let size = measure(text, size);
            UiSize::new(size.width as f32, size.height as f32)
        })
        .unwrap();
        let snapshot = tree.snapshot(0);
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.0.row.1")
                .unwrap()
                .semantic_expanded,
            Some(true)
        );
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.1.row.0")
                .unwrap()
                .semantic_expanded,
            None
        );
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.1.row.1")
                .unwrap()
                .semantic_expanded,
            Some(false)
        );
        assert_eq!(
            menu.key(KeyInput::Down, true),
            Some(AppActionMenuEvent::SubmenuOpened)
        );
        let nested_geometry = menu.geometry(
            trigger,
            viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        tree.reconcile(
            menu.overlay_view("actions", viewport, &nested_geometry, &mut measure)
                .unwrap(),
        )
        .unwrap();
        tree.layout(UiSize::new(320.0, 240.0), |text, size, _| {
            let size = measure(text, size);
            UiSize::new(size.width as f32, size.height as f32)
        })
        .unwrap();
        assert_eq!(
            tree.snapshot(0)
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.1.row.1")
                .unwrap()
                .semantic_expanded,
            Some(true)
        );
        assert_eq!(menu.key(KeyInput::Right, true), None);
        assert_eq!(
            menu.focused_key("actions").as_deref(),
            Some("actions.menu.2.row.0")
        );
        assert_eq!(menu.key(KeyInput::Left, true), None);
        assert_eq!(
            menu.focused_key("actions").as_deref(),
            Some("actions.menu.1.row.1")
        );
        assert_eq!(
            menu.key(KeyInput::Left, true),
            Some(AppActionMenuEvent::SubmenuClosed)
        );
        assert_eq!(
            menu.focused_key("actions").as_deref(),
            Some("actions.menu.0.row.1")
        );
        assert_eq!(menu.key(KeyInput::Right, true), None);
        assert_eq!(
            menu.key(KeyInput::Escape, true),
            Some(AppActionMenuEvent::Closed)
        );
        assert!(!menu.is_open());
        menu.trigger(AppMenuTrigger::Primary, true);

        let geometry = menu.geometry(
            trigger,
            viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        let root = menu
            .overlay_view("actions", viewport, &geometry, &mut measure)
            .expect("visible menu");
        tree.reconcile(root).unwrap();
        tree.layout(UiSize::new(320.0, 240.0), |text, size, _| {
            let size = measure(text, size);
            UiSize::new(size.width as f32, size.height as f32)
        })
        .unwrap();
        let snapshot = tree.snapshot(0);
        let row = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "actions.menu.0.row.3")
            .unwrap();
        assert_eq!(row.bounds.x, geometry.panels[0].bounds.x0 as f32);
        assert_eq!(row.bounds.y, geometry.panels[0].rows[3].bounds.y0 as f32);
        assert!(
            snapshot
                .nodes
                .iter()
                .find(|node| node.key == "actions.menu.0.row.0")
                .unwrap()
                .disabled
        );
        let disabled_shortcut = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "actions.menu.0.row.0.shortcut")
            .unwrap();
        assert!(disabled_shortcut.disabled);
        assert!(matches!(
            disabled_shortcut.widget,
            Widget::Text {
                color: ColorRole::OnSurface,
                ..
            }
        ));
        let delete_label = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "actions.menu.0.row.3.label")
            .unwrap();
        assert!(matches!(
            delete_label.widget,
            Widget::Text {
                color: ColorRole::Error,
                ..
            }
        ));
        let x = row.bounds.x + row.bounds.width / 2.0;
        let y = row.bounds.y + row.bounds.height / 2.0;
        assert!(
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Down
            })
            .is_none()
        );
        let command = tree
            .input(Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            })
            .unwrap();
        assert_eq!(
            menu.handle_command("actions", &command, true),
            Some(AppActionMenuEvent::Selected("delete".into()))
        );
        assert!(!menu.is_open());

        menu.trigger(AppMenuTrigger::Primary, true);
        let short_viewport = Rect::new(0.0, 0.0, 320.0, 100.0);
        let short = menu.geometry(
            trigger,
            short_viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        assert_eq!(short.panels[0].bounds.height(), 84.0);
        let point = Point::new(
            short.panels[0].bounds.x0 + 10.0,
            short.panels[0].bounds.y0 + 10.0,
        );
        assert!(menu.scroll_at(point, 20.0, &short));
        let scrolled = menu.geometry(
            trigger,
            short_viewport,
            ViewportInsets::default(),
            true,
            1.0,
            &mut measure,
        );
        assert_eq!(scrolled.panels[0].scroll_offset, 20.0);
        tree.reconcile(
            menu.overlay_view("actions", short_viewport, &scrolled, &mut measure)
                .unwrap(),
        )
        .unwrap();
        tree.layout(UiSize::new(320.0, 100.0), |_, _, _| UiSize::new(0.0, 0.0))
            .unwrap();
        let snapshot = tree.snapshot(0);
        let clipped_row = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "actions.menu.0.row.0")
            .unwrap();
        assert!(clipped_row.bounds.y < clipped_row.clip.y);
        assert_eq!(
            clipped_row.clip.y,
            (scrolled.panels[0].bounds.y0 + scrolled.metrics.vertical_padding) as f32
        );
        menu.close(true);
        menu.trigger(AppMenuTrigger::Secondary(Point::new(30.0, 60.0)), true);
        let geometry = menu.geometry(
            trigger,
            viewport,
            ViewportInsets::default(),
            false,
            1.0,
            &mut measure,
        );
        assert_eq!(geometry.metrics.row_height, 48.0);
        // The five-row touch-density panel is 224 dp tall. A context pointer
        // at y=60 has only 180 dp below it in this 240 dp viewport, so the
        // panel flips into the available area while keeping the pointer's x.
        assert_eq!(geometry.panels[0].bounds.x0, 30.0);
        assert_eq!(geometry.panels[0].bounds.y0, 16.0);
        assert!(geometry.panels[0].bounds.y0 >= viewport.y0);
        assert!(geometry.panels[0].bounds.y1 <= viewport.y1);
        tree.reconcile(
            menu.overlay_view("actions", viewport, &geometry, &mut measure)
                .unwrap(),
        )
        .unwrap();
        tree.layout(UiSize::new(320.0, 240.0), |_, _, _| UiSize::new(0.0, 0.0))
            .unwrap();
        tree.input(Input::PointerButton {
            x: 2.0,
            y: 2.0,
            phase: Phase::Down,
        });
        let command = tree
            .input(Input::PointerButton {
                x: 2.0,
                y: 2.0,
                phase: Phase::Up,
            })
            .unwrap();
        assert_eq!(
            menu.handle_command("actions", &command, true),
            Some(AppActionMenuEvent::Closed)
        );
    }
}
