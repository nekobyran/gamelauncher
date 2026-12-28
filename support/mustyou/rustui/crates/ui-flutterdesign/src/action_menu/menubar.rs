//! Desktop menu bar. Interaction reference: Material Plus UI
//! packages/flutter/lib/src/components/{menubar,menu} at f902907a7ad84e6ec865da54fdeb30e5701bc1ea (MIT).
//! Each title opens the same FlutterDesign action-menu implementation.
use super::{
    AppActionMenuEntry, AppActionMenuEvent, AppAdaptiveActionMenu, AppMenuPlatform, AppMenuTrigger,
    ColorRole, Command, Duration, HitTargetStyle, KeyInput, Rect, StyledTextMeasure, TextFormat,
    TextStyle, View, ViewportInsets, Widget, menu_at, menu_text,
};

mod choices;
pub use choices::{AppMenubarChange, AppMenubarChoice};
mod palette;
pub use palette::AppMenubarPalette;
use ui_render::{Color, Scene, TextDirection};

// MPAnchoredPortal uses MPMotion.short4 and easeBothWays(standard).
pub(super) const FADE: Duration = Duration::from_millis(200);
pub(super) fn fade(t: f64, reverse: bool) -> f64 {
    let standard = |v| super::flutter_cubic(v, 0.2, 0.0, 0.0, 1.0);
    if reverse {
        1.0 - standard(1.0 - t)
    } else {
        standard(t)
    }
}

pub(super) fn metrics() -> super::AppActionMenuMetrics {
    super::AppActionMenuMetrics {
        row_height: 48.0,
        horizontal_padding: 12.0,
        vertical_padding: 8.0,
        menu_radius: 4.0,
        item_radius: 0.0,
        icon_size: 20.0,
        icon_gap: 12.0,
        shortcut_gap: 12.0,
    }
}

pub(super) fn popup_width(
    entries: &[AppActionMenuEntry],
    available: f64,
    style: TextStyle,
    measure: &mut StyledTextMeasure<'_>,
    marked: impl Fn(usize) -> bool,
) -> f64 {
    let m = metrics();
    let mut width = 112.0_f64;
    for (i, entry) in entries.iter().enumerate() {
        let (label, icon, end) = match entry {
            AppActionMenuEntry::Item(item) => (
                &item.label,
                item.icon.is_some(),
                item.shortcut
                    .as_ref()
                    .map_or(0.0, |s| m.shortcut_gap + measure(s, style).width),
            ),
            AppActionMenuEntry::Submenu(item) => {
                (&item.label, item.icon.is_some(), m.icon_size + m.icon_gap)
            }
            AppActionMenuEntry::Divider => continue,
        };
        let start = if icon || marked(i) {
            m.icon_size + m.icon_gap
        } else {
            0.0
        };
        width = width.max(2.0 * m.horizontal_padding + start + measure(label, style).width + end);
    }
    width.min(280.0).min((available - 16.0).max(0.0))
}

pub(super) fn sheet(key: String, radius: f32, opacity: f32) -> View {
    let sheet = View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainer,
            radius,
        },
    );
    if opacity < 1.0 {
        sheet.with_opacity(opacity)
    } else {
        sheet
    }
}

#[derive(Clone, Debug)]
pub struct AppMenubarMenu {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub entries: Vec<AppActionMenuEntry>,
}

impl AppMenubarMenu {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        entries: Vec<AppActionMenuEntry>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled: true,
            entries,
        }
    }
}

/// Mount the returned full-window overlay after content. Its titles sit above
/// the dismiss barrier, so walking across them never clicks through the page.
pub struct AppMenubar {
    base: String,
    words: Vec<AppMenubarMenu>,
    menu: AppAdaptiveActionMenu,
    owner: Option<usize>,
    stop: usize,
    typed: String,
    typed_at: Duration,
    pub rtl: bool,
    pub loop_focus: bool,
    /// Stretch titles to strip width and open on the trailing side.
    pub vertical: bool,
    title_insets: std::collections::HashMap<String, f64>,
    marks: Vec<choices::Mark>,
    change: Option<AppMenubarChange>,
}

impl AppMenubar {
    pub fn new(
        base: impl Into<String>,
        words: Vec<AppMenubarMenu>,
        platform: AppMenuPlatform,
    ) -> Self {
        let stop = words.iter().position(|w| w.enabled).unwrap_or(0);
        let mut menu = AppAdaptiveActionMenu::new(Vec::new(), platform);
        menu.menubar = true;
        Self {
            base: base.into(),
            words,
            menu,
            owner: None,
            stop,
            typed: String::new(),
            typed_at: Duration::ZERO,
            rtl: false,
            loop_focus: true,
            vertical: false,
            title_insets: Default::default(),
            marks: Vec::new(),
            change: None,
        }
    }

    fn word_key(&self, index: usize) -> String {
        format!("{}/word/{}", self.base, self.words[index].id)
    }
    fn panel_key(&self, index: usize) -> String {
        format!("{}/popup/{}", self.base, self.words[index].id)
    }
    pub fn active(&self) -> Option<&str> {
        self.owner
            .filter(|_| self.menu.is_open())
            .map(|i| self.words[i].id.as_str())
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        let Some(i) = self.words.iter().position(|w| w.id == id) else {
            return;
        };
        self.words[i].enabled = enabled;
        if !enabled && self.owner == Some(i) {
            self.menu.close(true);
            self.owner = None;
        }
        if self.words.get(self.stop).is_none_or(|w| !w.enabled) {
            self.stop = self.words.iter().position(|w| w.enabled).unwrap_or(0);
        }
    }

    pub fn focus_key(&self) -> Option<String> {
        if let Some(i) = self.owner
            && let Some(row) = self.menu.focused[self.level()]
            && self.menu.entries_at(self.level())?.get(row)?.enabled()
            && let Some(key) = self.menu.focused_key(&self.panel_key(i))
        {
            return Some(key);
        }
        self.words
            .get(self.stop)
            .filter(|w| w.enabled)
            .map(|_| self.word_key(self.stop))
    }

    /// Use for Tab and Shift+Tab before normal traversal. The whole strip
    /// contributes just its remembered title in either direction.
    pub fn tab(
        &mut self,
        tree: &mut ui_core::UiTree,
        backwards: bool,
    ) -> Result<bool, ui_core::UiError> {
        if self.words.get(self.stop).is_none_or(|w| !w.enabled) {
            return Ok(false);
        }
        let current = tree.focused_key();
        let snap = tree.snapshot(0);
        let prefix = format!("{}/", self.base);
        let stop_key = self.word_key(self.stop);
        let keys: Vec<_> = snap
            .nodes
            .iter()
            .filter(|n| {
                n.widget.interactive()
                    && !n.disabled
                    && !n.input_excluded
                    && (!n.key.starts_with(&prefix) || n.key == stop_key)
            })
            .map(|n| n.key.as_str())
            .collect();
        if keys.is_empty() {
            return Ok(false);
        }
        let inside = current.is_some_and(|k| k.starts_with(&prefix));
        let key = if inside {
            Some(stop_key.as_str())
        } else {
            current
        };
        let at = keys.iter().position(|k| Some(*k) == key);
        let next = if backwards {
            at.unwrap_or(0).checked_sub(1).unwrap_or(keys.len() - 1)
        } else {
            at.map_or(0, |i| (i + 1) % keys.len())
        };
        if !inside && keys[next] != stop_key {
            return Ok(false);
        }
        if self.menu.is_open() {
            self.menu.close(true);
        }
        tree.focus(keys[next])?;
        Ok(true)
    }

    fn show(
        &mut self,
        i: usize,
        edge: Option<KeyInput>,
        reduced: bool,
    ) -> Option<AppActionMenuEvent> {
        if !self.words[i].enabled {
            return None;
        }
        if self.owner != Some(i) {
            self.menu.close(true);
            self.menu.entries = self.words[i].entries.clone();
            self.owner = Some(i);
        }
        self.stop = i;
        self.typed.clear();
        self.menu.rtl = self.rtl;
        let event = self.menu.trigger(
            if edge.is_some() {
                AppMenuTrigger::Keyboard
            } else {
                AppMenuTrigger::Primary
            },
            reduced,
        );
        if self.menu.is_open()
            && let Some(key) = edge
        {
            self.move_row(key);
        }
        event
    }

    /// Only a menu that is already open follows the pointer.
    pub fn hover(&mut self, key: &str, reduced: bool) -> Option<AppActionMenuEvent> {
        let owner = self.owner?;
        if !self.menu.is_open() {
            return None;
        }
        if let Some(i) = (0..self.words.len()).find(|&i| self.word_key(i) == key) {
            if owner != i {
                let stop = self.stop;
                let event = self.show(i, None, reduced);
                self.stop = stop;
                return event;
            }
        } else {
            self.menu
                .focus_row_with_motion(&self.panel_key(owner), key, reduced);
        }
        None
    }

    pub fn command(&mut self, command: &Command, reduced: bool) -> Option<AppActionMenuEvent> {
        if let Command::Click { key } = command
            && let Some(i) = (0..self.words.len()).find(|&i| self.word_key(i) == *key)
        {
            return self.show(i, None, reduced);
        }
        let owner = self.owner?;
        if let Command::Click { key } = command
            && let Some(row) = key
                .strip_prefix(&self.panel_key(owner))
                .and_then(|s| s.strip_prefix(".menu.0.row."))
                .and_then(|s| s.parse().ok())
            && let Some(result) = self.activate_choice(row, reduced)
        {
            return result;
        }
        self.menu
            .handle_command(&self.panel_key(owner), command, reduced)
    }

    fn adjacent(&self, forward: bool) -> Option<usize> {
        let n = self.words.len() as isize;
        let from = self
            .owner
            .filter(|_| self.menu.is_open())
            .unwrap_or(self.stop);
        for step in 1..n {
            let raw = from as isize + if forward { step } else { -step };
            if !self.loop_focus && !(0..n).contains(&raw) {
                break;
            }
            let i = raw.rem_euclid(n) as usize;
            if self.words[i].enabled {
                return Some(i);
            }
        }
        None
    }

    /// Raw fade progress for host-provided surfaces and accessibility previews.
    pub fn opacity(&self) -> f64 {
        fade(self.menu.transition, self.menu.reverse_fade)
    }

    fn level(&self) -> usize {
        self.menu
            .focused
            .iter()
            .rposition(Option::is_some)
            .unwrap_or(0)
    }

    /// MPMenu includes unavailable rows in keyboard discovery. Highlighting one
    /// does not grant it a click action or turn it into an enabled UiTree node.
    pub fn highlighted(&self) -> Option<&str> {
        if !self.menu.is_open() {
            return None;
        }
        let level = self.level();
        Self::title(
            self.menu
                .entries_at(level)?
                .get(self.menu.focused[level]?)?,
        )
    }

    fn title(entry: &AppActionMenuEntry) -> Option<&str> {
        match entry {
            AppActionMenuEntry::Item(item) => Some(&item.label),
            AppActionMenuEntry::Submenu(menu) => Some(&menu.label),
            AppActionMenuEntry::Divider => None,
        }
    }

    fn highlight(&mut self, level: usize, row: usize) {
        self.menu.path.truncate(level);
        self.menu.submenu_transitions.truncate(level);
        self.menu.focused.truncate(level + 1);
        self.menu.scroll.truncate(level + 1);
        self.menu.focused[level] = Some(row);
    }

    fn move_row(&mut self, key: KeyInput) {
        let level = self.level();
        let Some(rows) = self.menu.entries_at(level) else {
            return;
        };
        let n = rows.len();
        let forward = matches!(key, KeyInput::Home | KeyInput::Down);
        let start = match key {
            KeyInput::Up | KeyInput::Down => self.menu.focused[level].map(|i| {
                if forward {
                    (i + 1) % n
                } else {
                    (i + n - 1) % n
                }
            }),
            _ => None,
        }
        .unwrap_or(if forward { 0 } else { n.saturating_sub(1) });
        for step in 0..n {
            let i = if forward {
                (start + step) % n
            } else {
                (start + n - step) % n
            };
            if Self::title(&rows[i]).is_some() {
                self.highlight(level, i);
                return;
            }
        }
    }

    /// A run of the same character cycles through matching rows. A longer
    /// prefix keeps the current match. The host supplies monotonic input time.
    pub fn typeahead(&mut self, character: char, at: Duration) -> bool {
        if !self.menu.is_open() || character.is_whitespace() || character.is_control() {
            return false;
        }
        if at.saturating_sub(self.typed_at) > Duration::from_millis(750) {
            self.typed.clear();
        }
        self.typed_at = at;
        self.typed.extend(character.to_lowercase());
        let first = self.typed.chars().next().expect("typed character");
        let repeated = self.typed.chars().all(|c| c == first);
        let prefix = if repeated {
            &self.typed[..first.len_utf8()]
        } else {
            &self.typed
        };
        let level = self.level();
        let Some(rows) = self.menu.entries_at(level) else {
            return false;
        };
        let from = self.menu.focused[level].map_or(0, |i| i + usize::from(repeated));
        for step in 0..rows.len() {
            let i = (from + step) % rows.len();
            if Self::title(&rows[i]).is_some_and(|s| s.to_lowercase().starts_with(prefix)) {
                self.highlight(level, i);
                break;
            }
        }
        true
    }

    /// Route keys while a title or a popup owns focus. Submenu descent
    /// and ascent take precedence over switching the open root.
    pub fn key(&mut self, key: KeyInput, reduced: bool) -> Option<AppActionMenuEvent> {
        if self.words.get(self.stop).is_none_or(|w| !w.enabled) {
            return None;
        }
        self.menu.rtl = self.rtl;
        let open = self.menu.is_open();
        if open
            && matches!(
                key,
                KeyInput::Home | KeyInput::End | KeyInput::Up | KeyInput::Down
            )
        {
            self.move_row(key);
            return None;
        }
        if self.vertical && !open && matches!(key, KeyInput::Up | KeyInput::Down) {
            self.stop = self.adjacent(key == KeyInput::Down)?;
            return None;
        }
        if matches!(key, KeyInput::Left | KeyInput::Right) {
            let forward = (key == KeyInput::Right) != self.rtl;
            if open {
                let level = self
                    .menu
                    .focused
                    .iter()
                    .rposition(Option::is_some)
                    .unwrap_or(0);
                let submenu = self.menu.focused[level]
                    .and_then(|i| self.menu.entries_at(level)?.get(i))
                    .is_some_and(|e| matches!(e, AppActionMenuEntry::Submenu(_)));
                if !forward && level > 0 {
                    let parent = self.menu.path[level - 1];
                    self.highlight(level - 1, parent);
                    return Some(AppActionMenuEvent::SubmenuClosed);
                }
                if forward && submenu {
                    return self.menu.key(key, reduced);
                }
            }
            if self.vertical {
                return match (open, forward) {
                    (false, true) => self.show(self.stop, Some(KeyInput::Home), reduced),
                    (true, false) => self.menu.close(reduced),
                    _ => None,
                };
            }
            let next = self.adjacent(forward)?;
            if open {
                return self.show(next, Some(KeyInput::Home), reduced);
            }
            self.stop = next;
            return None;
        }
        if open {
            if matches!(key, KeyInput::Enter | KeyInput::Space)
                && self.level() == 0
                && let Some(row) = self.menu.focused[0]
                && let Some(result) = self.activate_choice(row, reduced)
            {
                return result;
            }
            return self.menu.key(key, reduced);
        }
        match key {
            KeyInput::Home => self.stop = self.words.iter().position(|w| w.enabled)?,
            KeyInput::End => self.stop = self.words.iter().rposition(|w| w.enabled)?,
            KeyInput::Up => return self.show(self.stop, Some(KeyInput::End), reduced),
            KeyInput::Down | KeyInput::Enter | KeyInput::Space => {
                return self.show(self.stop, Some(KeyInput::Home), reduced);
            }
            _ => {}
        }
        None
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) {
        self.menu.advance(elapsed, reduced);
        for mark in &mut self.marks {
            mark.advance(elapsed, reduced);
        }
        if !self.menu.is_visible() {
            self.owner = None;
        }
    }
    pub fn needs_animation(&self) -> bool {
        self.menu.needs_animation() || self.marks.iter().any(choices::Mark::animating)
    }

    fn title_style(scale: f32) -> TextStyle {
        TextStyle {
            line_height: Some(20. / 14.),
            weight: 500.0,
            letter_spacing: 0.1,
            ..TextStyle::new(14. * scale)
        }
    }

    /// Use from the host's paint_with closure. Compute the palette once per
    /// theme change. Return false for siblings outside this menu's namespace.
    pub fn painter(
        &self,
        palette: AppMenubarPalette,
        text_scale: f32,
    ) -> impl FnMut(&mut Scene, &ui_core::NodeSnapshot) -> bool + '_ {
        let mut row_layer = None;
        let prefix = format!("{}/popup/", self.base);
        move |scene, node| {
            if let Some((_, part)) = node
                .key
                .strip_prefix(&prefix)
                .and_then(|k| k.split_once(".menu."))
                && let Some((level, row)) = part.split_once(".row.")
            {
                if matches!(&node.widget, Widget::HitTarget { .. })
                    && let (Ok(level), Ok(row)) = (level.parse::<usize>(), row.parse::<usize>())
                {
                    let lit = self.menu.focused.get(level) == Some(&Some(row))
                        || self.menu.path.get(level) == Some(&row);
                    let opacity = if node.disabled {
                        0.
                    } else if node.pressed {
                        0.10
                    } else if lit || node.hovered {
                        0.08
                    } else {
                        0.
                    };
                    row_layer = Some((node.id, opacity));
                    return true;
                }
                if row.ends_with(".state")
                    && let Some((id, alpha)) = row_layer.take()
                    && node.parent == Some(id)
                {
                    if alpha > 0. {
                        let b = node.bounds;
                        let rect = Rect::from_origin_size(
                            (f64::from(b.x), f64::from(b.y)),
                            (f64::from(b.width), f64::from(b.height)),
                        );
                        scene.fill_rect(rect, 0., palette.ink.with_alpha(alpha));
                    }
                    return true;
                }
            }
            self.paint_node(scene, node, &palette, text_scale)
        }
    }

    fn paint_node(
        &self,
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        palette: &AppMenubarPalette,
        text_scale: f32,
    ) -> bool {
        let Some(key) = node
            .key
            .strip_prefix(&self.base)
            .and_then(|k| k.strip_prefix('/'))
        else {
            return false;
        };
        let b = node.bounds;
        let rect = Rect::from_origin_size(
            (f64::from(b.x), f64::from(b.y)),
            (f64::from(b.width), f64::from(b.height)),
        );
        let word = key
            .strip_prefix("word/")
            .map(|k| k.strip_suffix("/label").unwrap_or(k));
        let popup = key
            .strip_prefix("popup/")
            .and_then(|k| k.split_once(".menu."));
        if word.is_none() && popup.is_none() {
            return false;
        }
        let active = word.is_some() && word == self.active();
        let ink = if active { palette.primary } else { palette.ink };
        match &node.widget {
            Widget::Surface { .. } if word.is_some() => {
                // The title hit target paints the stronger of focus and hover.
                return key.ends_with("/active");
            }
            Widget::Surface { radius, .. }
                if popup.is_some_and(|(_, k)| k.parse::<usize>().is_ok()) =>
            {
                // BoxDecoration paints both uncut shadows before its fill.
                for (dy, spread, blur, alpha) in [(1., 0., 2., 0x4d), (2., 2., 6., 0x26)] {
                    let bounds = Rect::new(
                        rect.x0 - spread,
                        rect.y0 + dy - spread,
                        rect.x1 + spread,
                        rect.y1 + dy + spread,
                    );
                    scene.shadow(
                        bounds,
                        *radius,
                        0.57735 * blur + 0.5,
                        Color::rgba(0, 0, 0, alpha),
                    );
                }
                scene.fill_rounded_rect(rect, f64::from(*radius), palette.container);
            }
            Widget::Surface {
                color: ColorRole::OutlineVariant,
                ..
            } => scene.fill_rect(rect, 0., palette.divider),
            Widget::Text { .. } if word.is_some() => return true,
            Widget::HitTarget { label } if word.is_some() => {
                // MPStateLayer is a foreground wash. Paint text before the
                // wash and the ring, including the disabled paragraph.
                let origin = ui_render::Point::new(
                    rect.x0 + self.title_insets.get(&node.key).copied().unwrap_or(10.),
                    rect.center().y - 10. * f64::from(text_scale),
                );
                scene.styled_text_in_direction_with_platform_even_leading(
                    origin,
                    label,
                    Self::title_style(text_scale),
                    None,
                    if self.rtl {
                        TextDirection::RightToLeft
                    } else {
                        TextDirection::LeftToRight
                    },
                    if node.disabled {
                        ink.with_alpha(97. / 255.)
                    } else {
                        ink
                    },
                );
                if node.disabled {
                    return true;
                }
                let focus = node.keyboard_focused && node.ink_focus_highlight;
                let opacity = if node.pressed || focus {
                    0.10
                } else if active || node.hovered {
                    0.08
                } else {
                    0.
                };
                if opacity > 0. {
                    scene.fill_rounded_rect(rect, 4., ink.with_alpha(opacity));
                }
                if focus {
                    scene.stroke_rounded_rect(rect.inset(-1.), 3., palette.secondary, 2.);
                }
            }
            Widget::Group if key.ends_with(".mark") => {
                if let Some(row) = key
                    .strip_suffix(".mark")
                    .and_then(|s| s.rsplit_once(".row."))
                    .and_then(|(_, s)| s.parse::<usize>().ok())
                    && let Some(mark) = self
                        .marks
                        .iter()
                        .find(|m| Some(m.menu) == self.owner && m.row == row)
                {
                    mark.draw(scene, rect, palette.primary);
                }
            }
            Widget::Text {
                text, size, color, ..
            } => {
                let format = node.text_format.unwrap_or_default();
                let style = TextStyle {
                    weight: format.weight,
                    line_height: format.line_height,
                    letter_spacing: format.letter_spacing,
                    ..TextStyle::new(*size * text_scale)
                };
                let tint = if node.disabled || *color == ColorRole::Disabled {
                    palette.ink.with_alpha(97. / 255.)
                } else if *color == ColorRole::Error {
                    return false;
                } else if key.ends_with(".shortcut") || key.ends_with(".icon") {
                    palette.muted
                } else {
                    ink
                };
                scene.styled_text_in_direction_with_platform_even_leading(
                    rect.origin(),
                    text,
                    style,
                    Some(b.width),
                    if self.rtl {
                        TextDirection::RightToLeft
                    } else {
                        TextDirection::LeftToRight
                    },
                    tint,
                );
            }
            _ => return false,
        }
        true
    }

    pub fn view(
        &mut self,
        strip: Rect,
        viewport: Rect,
        text_scale: f64,
        measure: &mut StyledTextMeasure<'_>,
    ) -> View {
        let font = Self::title_style(text_scale as f32);
        let h = (20. * text_scale + 12.).max(32.);
        let mut x = if self.rtl { strip.x1 } else { strip.x0 };
        let mut children = Vec::new();
        let mut anchor = None;
        self.menu.column_anchor = self.vertical;
        self.title_insets.clear();
        for (i, word) in self.words.iter().enumerate() {
            let measured = measure(&word.label, font).width;
            let w = if self.vertical {
                strip.width()
            } else {
                measured + 20.
            };
            let left = if self.vertical {
                strip.x0
            } else if self.rtl {
                x - w
            } else {
                x
            };
            let y = strip.y0
                + if self.vertical {
                    i as f64 * (h + 8.)
                } else {
                    0.
                };
            let bounds = Rect::new(left, y, left + w, y + h);
            let key = self.word_key(i);
            let inset = ((w - measured) * 0.5).max(10.);
            if self.vertical {
                self.title_insets.insert(key.clone(), inset);
            }
            if self.owner == Some(i) {
                anchor = Some((i, bounds));
            }
            let active = self.owner == Some(i) && self.menu.is_open();
            let top = (h - 20. * text_scale) / 2.;
            let label = menu_text(
                format!("{key}/label"),
                word.label.clone(),
                14.,
                if active {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurface
                },
                Rect::new(inset, top, (w - inset).max(inset), h - top),
            )
            .with_text_format(TextFormat {
                line_height: font.line_height,
                weight: font.weight,
                letter_spacing: font.letter_spacing,
                rtl: Some(self.rtl),
                platform_even_leading: true,
                ..Default::default()
            });
            let mut ink = Vec::new();
            if active {
                ink.push(
                    View::new(
                        format!("{key}/active"),
                        Widget::Surface {
                            color: ColorRole::Primary,
                            radius: 4.,
                        },
                    )
                    .with_surface_alpha(0.08)
                    .with_layout(menu_at(Rect::new(0., 0., w, h)))
                    .with_semantics_excluded(),
                );
            }
            ink.push(label);
            children.push(
                View::new(
                    key,
                    Widget::HitTarget {
                        label: word.label.clone(),
                    },
                )
                .with_layout(menu_at(bounds - viewport.origin().to_vec2()))
                .with_hit_target_style(
                    HitTargetStyle::new(
                        ColorRole::Primary,
                        4.,
                        if active { 0.0 } else { 0.08 },
                        0.12,
                        0.12,
                    )
                    .with_keyboard_focus_only(),
                )
                .with_semantic_expanded(active)
                .disabled(!word.enabled)
                .with_children(ink),
            );
            x += if self.rtl { -(w + 8.) } else { w + 8. };
        }
        if let Some((i, rect)) = anchor {
            self.menu.choice_rows.clear();
            self.menu.choice_rows.extend(
                self.marks
                    .iter()
                    .filter(|m| m.menu == i)
                    .map(|m| (m.row, m.checked)),
            );
            self.menu.rtl = self.rtl;
            let layout = self.menu.geometry_styled(
                rect,
                viewport,
                ViewportInsets::default(),
                true,
                text_scale,
                measure,
            );
            let previous = self.menu.scroll.clone();
            self.menu.reveal_focus(&layout);
            let updated = if previous == self.menu.scroll {
                layout
            } else {
                self.menu.geometry_styled(
                    rect,
                    viewport,
                    ViewportInsets::default(),
                    true,
                    text_scale,
                    measure,
                )
            };
            if let Some(mut popup) =
                self.menu
                    .overlay_view_styled(&self.panel_key(i), viewport, &updated, measure)
            {
                popup.layout.absolute = Some(super::AbsolutePosition::default());
                // The barrier sits below the strip, but the portal's shadow
                // covers the strip where its blur extends above the popup.
                popup.children.splice(1..1, children);
                children = vec![popup];
            }
        }
        View::group(&self.base, children).with_layout(menu_at(viewport))
    }
}
