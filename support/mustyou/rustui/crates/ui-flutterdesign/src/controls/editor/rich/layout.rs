//! Styling and hit testing use the same shaped runs. Positions are logical
//! coordinates relative to the first line, not window or device pixels.
use super::{AppInlineStyle, AppRichText, AppRichTextEditor};
use std::ops::Range;
use ui_core::{ColorRole, NodeSnapshot, TextEditor};
use ui_render::{Color, CpuRenderer, ParagraphLayout, Point, Rect, Scene, TextStyle};

struct Run {
    range: Range<usize>,
    bounds: Rect,
    style: AppInlineStyle,
    font: TextStyle,
    layout: ParagraphLayout,
}

pub struct AppRichLayout {
    doc: AppRichText,
    runs: Vec<Run>,
    line_height: f64,
    height: f64,
    rtl: bool,
    width: f64,
    selection: Range<usize>,
    caret: Option<usize>,
    composition: Option<Range<usize>>,
}

// Measure the advance with a final non-space glyph when the line ends in
// whitespace. Paragraph width excludes trailing whitespace by design.
fn advance(font: &mut CpuRenderer, text: &str, style: TextStyle) -> f64 {
    let w = if text.ends_with(char::is_whitespace) {
        let probe = format!("{text}|");
        font.measure_styled_text(&probe, style).width - font.measure_styled_text("|", style).width
    } else {
        font.measure_styled_text(text, style).width
    };
    f64::from(w.max(0.0))
}

// Break only at grapheme boundaries. Probe exponentially so a long paragraph
// does not shape the rest of the document again for every new line.
fn fit(font: &mut CpuRenderer, text: &str, style: TextStyle, available: f64) -> usize {
    let mut cursor = TextEditor::default();
    let mut ends = vec![0];
    let mut lower = 0;
    loop {
        let stop = ends.len() * 2;
        while cursor.caret() < text.len() && ends.len() < stop {
            let next = cursor.next(text);
            cursor.set_byte_selection(text, next, next);
            ends.push(next);
        }
        let end = cursor.caret();
        if advance(font, &text[..end], style) > available {
            break;
        }
        if end == text.len() {
            return end;
        }
        lower = ends.len() - 1;
    }
    let upper = ends.len() - 1;
    let count = ends[lower + 1..upper]
        .partition_point(|&end| advance(font, &text[..end], style) <= available);
    let n = ends[lower + count];
    let inside_word = text[..n].ends_with(|c: char| c.is_ascii_alphanumeric())
        && text[n..].starts_with(|c: char| c.is_ascii_alphanumeric());
    if inside_word
        && let Some((i, c)) = text[..n]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
    {
        return i + c.len_utf8();
    }
    n
}

impl AppRichText {
    pub fn layout(
        &self,
        font: &mut CpuRenderer,
        width: f32,
        size: f32,
        rtl: bool,
    ) -> AppRichLayout {
        AppRichLayout::build(self.clone(), font, width, size, rtl)
    }
}

impl AppRichTextEditor {
    /// Map a drag in field coordinates into a directed UTF-8 selection.
    /// A composition temporarily changes display offsets, so the input method
    /// keeps control until commit. No stale layout is allowed to edit a new value.
    pub fn select_drag(
        &mut self,
        layout: &AppRichLayout,
        anchor: Point,
        caret: Point,
        scroll: f64,
    ) -> bool {
        if !self.preedit().is_empty()
            || layout.composition.is_some()
            || self.document() != &layout.doc
        {
            return false;
        }
        let hit = |point: Point| layout.hit(Point::new(point.x - 8.0, point.y - 8.0 + scroll));
        self.select(hit(anchor), hit(caret))
    }

    pub fn layout(
        &self,
        font: &mut CpuRenderer,
        width: f32,
        size: f32,
        rtl: bool,
    ) -> AppRichLayout {
        let selected = self.selection();
        let mut doc = self.document().clone();
        let mut composition = None;
        if !self.preedit().is_empty() {
            let mut display = AppRichText::default();
            display.append_slice(&doc, 0..selected.start, |_| {});
            display.push(self.preedit(), self.typing_style());
            display.append_slice(&doc, selected.end..doc.text.len(), |_| {});
            doc = display;
            composition = Some(selected.start..selected.start + self.preedit().len());
        }
        let mut layout = AppRichLayout::build(doc, font, width, size, rtl);
        if let Some(r) = composition {
            layout.caret = Some(r.end);
            layout.composition = Some(r);
        } else {
            layout.selection = selected;
            layout.caret = Some(self.caret());
        }
        layout
    }
}

impl AppRichLayout {
    fn build(doc: AppRichText, font: &mut CpuRenderer, width: f32, size: f32, rtl: bool) -> Self {
        let width = f64::from(width.max(1.0));
        let size = size.max(1.0);
        let line_height = f64::from((size * 1.5).ceil());
        let mut runs = Vec::new();
        let (mut x, mut y) = (0.0, 0.0);
        for span in doc.spans() {
            let mut start = span.range.start;
            let style = TextStyle {
                weight: if span.style.bold { 700.0 } else { 400.0 },
                line_height: Some(line_height as f32 / size),
                ..TextStyle::new(size)
            };
            while start < span.range.end {
                let rest = &doc.text()[start..span.range.end];
                if rest.starts_with('\n') {
                    start += 1;
                    x = 0.0;
                    y += line_height;
                    continue;
                }
                let line = rest.split_once('\n').map_or(rest, |(first, _)| first);
                let mut n = fit(font, line, style, width - x);
                if n == 0 {
                    if x > 0.0 {
                        x = 0.0;
                        y += line_height;
                        continue;
                    }
                    n = TextEditor::default().next(line);
                }
                let text = &line[..n];
                let w = advance(font, text, style);
                let left = if rtl { width - x - w } else { x };
                let bounds = Rect::new(left, y, left + w, y + line_height);
                runs.push(Run {
                    range: start..start + n,
                    bounds,
                    style: span.style.clone(),
                    font: style,
                    layout: font.layout_selectable_paragraph(text, style, f32::MAX),
                });
                x += w;
                start += n;
                if n < line.len() {
                    x = 0.0;
                    y += line_height;
                }
            }
        }
        Self {
            doc,
            runs,
            line_height,
            height: y + line_height,
            width,
            rtl,
            selection: 0..0,
            caret: None,
            composition: None,
        }
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn hit(&self, p: Point) -> usize {
        if p.y < 0.0 {
            return 0;
        }
        if p.y >= self.height {
            return self.doc.text.len();
        }
        let y = (p.y / self.line_height).floor() * self.line_height;
        let first = self.runs.partition_point(|r| r.bounds.y0 < y);
        let row = self.runs[first..].iter().take_while(|r| r.bounds.y0 == y);
        let distance = |r: &Run| (r.bounds.x0 - p.x).max(p.x - r.bounds.x1).max(0.0);
        if let Some(r) = row.min_by(|a, b| distance(a).total_cmp(&distance(b))) {
            let at = r
                .layout
                .select_at((p.x - r.bounds.x0) as f32, (p.y - y) as f32);
            return r.range.start + at.range().start;
        }
        let (prev, top) = if first == 0 {
            (0, 0.0)
        } else {
            let r = &self.runs[first - 1];
            (r.range.end, r.bounds.y0)
        };
        (prev + ((y - top) / self.line_height) as usize).min(self.doc.text.len())
    }

    pub fn link_at(&self, p: Point) -> Option<&str> {
        self.runs
            .iter()
            .find(|r| r.bounds.contains(p))?
            .style
            .link
            .as_deref()
    }

    pub fn caret_rect(&self, byte: usize) -> Option<Rect> {
        if !self.doc.text.is_char_boundary(byte) {
            return None;
        }
        let next = self.runs.partition_point(|r| r.range.start <= byte);
        let (x, y) = if next > 0 {
            let r = &self.runs[next - 1];
            if byte <= r.range.end {
                let i = byte - r.range.start;
                let (_, c) = r.layout.selection_handles(r.layout.select_bytes(i, i));
                (r.bounds.x0 + c.x0, r.bounds.y0)
            } else {
                (
                    if self.rtl { self.width } else { 0.0 },
                    r.bounds.y0 + (byte - r.range.end) as f64 * self.line_height,
                )
            }
        } else {
            (
                if self.rtl { self.width } else { 0.0 },
                byte as f64 * self.line_height,
            )
        };
        let left = x.clamp(0.0, self.width - 1.0);
        Some(Rect::new(left, y, left + 1.0, y + self.line_height))
    }

    pub fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let mut result = Vec::new();
        for r in &self.runs {
            let start = r.range.start.max(range.start);
            let end = r.range.end.min(range.end);
            if start >= end {
                continue;
            }
            let sel = r
                .layout
                .select_bytes(start - r.range.start, end - r.range.start);
            for rect in r.layout.selection_rects(sel) {
                result.push(rect + r.bounds.origin().to_vec2());
            }
        }
        result
    }

    /// Scroll the caret into view without losing the user's manual scroll
    /// when the caret already lies inside the viewport.
    pub fn reveal_caret(&self, scroll: f64, height: f64) -> f64 {
        let max = (self.height - height).max(0.0);
        let Some(c) = self.caret.and_then(|pos| self.caret_rect(pos)) else {
            return scroll.clamp(0.0, max);
        };
        scroll.max(c.y1 - height).min(c.y0).clamp(0.0, max)
    }

    pub fn paint_node(
        &self,
        base: &str,
        node: &NodeSnapshot,
        scene: &mut Scene,
        scroll: f64,
        ink: impl Fn(ColorRole) -> Color,
    ) -> bool {
        if node.key.strip_prefix(base) != Some(".field") {
            return false;
        }
        let b = node.bounds;
        let rect = Rect::new(b.x as f64, b.y as f64, b.right() as f64, b.bottom() as f64);
        scene.fill_rounded_rect(rect, 12.0, ink(ColorRole::SurfaceContainerLow));
        if node.focused {
            scene.stroke_rounded_rect(rect, 12.0, ink(ColorRole::Primary), 1.5);
        }
        self.paint(scene, rect.inset(-8.0), scroll, node.focused, ink);
        true
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        viewport: Rect,
        scroll: f64,
        focused: bool,
        ink: impl Fn(ColorRole) -> Color,
    ) {
        let scroll = scroll.clamp(0.0, (self.height - viewport.height()).max(0.0));
        let origin = Point::new(viewport.x0, viewport.y0 - scroll).to_vec2();
        scene.push_clip(viewport);
        let visible =
            |run: &&Run| run.bounds.y1 > scroll && run.bounds.y0 < scroll + viewport.height();
        for run in self.runs.iter().filter(visible) {
            if run.style.highlight {
                scene.fill_rect(run.bounds + origin, 0.0, ink(ColorRole::Tertiary));
            }
        }
        for rect in self.selection_rects(self.selection.clone()) {
            scene.fill_rect(rect + origin, 0.0, ink(ColorRole::Primary).with_alpha(0.24));
        }
        for run in self.runs.iter().filter(visible) {
            let bounds = run.bounds + origin;
            let s = &run.style;
            let color = ink(s.ink.unwrap_or(if s.highlight {
                ColorRole::OnTertiary
            } else if s.link.is_some() {
                ColorRole::Primary
            } else {
                ColorRole::OnSurface
            }));
            scene.styled_text(
                bounds.origin(),
                &self.doc.text[run.range.clone()],
                run.font,
                color,
            );
            let mut rule = |f: f64| {
                let y = bounds.y0 + self.line_height * f;
                scene.fill_rect(
                    Rect::new(
                        bounds.x0,
                        y,
                        bounds.x1,
                        y + (run.font.size as f64 / 14.0).max(1.0),
                    ),
                    0.0,
                    color,
                );
            };
            if s.underline || s.link.is_some() {
                rule(0.88);
            }
            if s.strike {
                rule(0.54);
            }
        }
        if let Some(range) = &self.composition {
            for rect in self.selection_rects(range.clone()) {
                let rect = rect + origin;
                scene.fill_rect(
                    Rect::new(rect.x0, rect.y1 - 1.0, rect.x1, rect.y1),
                    0.0,
                    ink(ColorRole::Primary),
                );
            }
        }
        if focused
            && self.selection.is_empty()
            && let Some(c) = self.caret.and_then(|byte| self.caret_rect(byte))
        {
            scene.fill_rect(c + origin, 0.0, ink(ColorRole::Primary));
        }
        scene.pop_clip();
    }
}
