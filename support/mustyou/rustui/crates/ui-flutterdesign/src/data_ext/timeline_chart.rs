//! MPTimelineChart and horizontal CartesianFrame, Material Plus 1.14.0.
//! MIT © 2026 CDGet. Marks, pointer hits, labels and the accessible table
//! share normalized time intervals. All times are UTC milliseconds.
use super::{AppPlotIndex, timeline_scale::TimelineScale};
use crate::feedback::{DateLocale, FeedbackSize};
use ui_core::{ColorRole, KeyInput, Layout, Role, View, Widget, model::HitTargetStyle};
use ui_render::{BezPath, Color, CpuRenderer, Point, Rect, Scene, TextDirection, TextStyle};

#[derive(Clone, Debug)]
pub struct AppTimelineSpan {
    pub start: f64,
    pub end: f64,
    pub label: Option<String>,
    pub color: Option<Color>,
}
impl AppTimelineSpan {
    pub fn new(start: f64, end: f64) -> Self {
        let (start, end) = if start > end {
            (end, start)
        } else {
            (start, end)
        };
        Self {
            start,
            end,
            label: None,
            color: None,
        }
    }
    pub fn labelled(mut self, value: impl Into<String>) -> Self {
        self.label = Some(value.into());
        self
    }
}
#[derive(Clone, Debug)]
pub struct AppTimelineSeries {
    pub name: String,
    pub color: Option<Color>,
    pub data: Vec<AppTimelineSpan>,
}
impl AppTimelineSeries {
    pub fn new(name: impl Into<String>, data: impl IntoIterator<Item = AppTimelineSpan>) -> Self {
        Self {
            name: name.into(),
            color: None,
            data: data.into_iter().collect(),
        }
    }
}
#[derive(Default, Clone)]
pub struct AppTimelineAxis {
    pub hidden: bool,
    pub label: Option<String>,
    pub grid: Option<bool>,
    pub thickness: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub tick_count: Option<usize>,
    pub tick_format: Option<fn(f64, usize) -> String>,
}
#[derive(Clone, Copy, Debug)]
pub struct AppTimelineMark {
    pub index: AppPlotIndex,
    pub rect: Rect,
    pub hit: Rect,
}
pub struct AppTimelineChart {
    series: Vec<AppTimelineSeries>,
    scale: TimelineScale,
    utc_offset_ms: f64,
    x_axis: AppTimelineAxis,
    active: Option<AppPlotIndex>,
    pub y_axis: AppTimelineAxis,
    pub label: String,
    pub names: DateLocale,
    pub span_labels: bool,
    pub size: FeedbackSize,
    pub height: Option<f32>,
    pub rtl: bool,
    pub autofocus: bool,
    pub palette: [ColorRole; 5],
    pub empty: Option<View>,
    pub empty_label: String,
}
fn estimated(text: &str, font: f64) -> f64 {
    text.chars().map(|c|if matches!(c as u32,0x1100..=0x11ff|0x2e80..=0xa4cf|0xac00..=0xd7a3|0xf900..=0xfaff|0xfe30..=0xfe4f){1.}else{0.6}).sum::<f64>()*font
}
fn line(scene: &mut Scene, from: (f64, f64), to: (f64, f64), ink: Color) {
    let mut path = BezPath::new();
    path.move_to(from);
    path.line_to(to);
    scene.stroke_path(path, ink, 1.);
}
impl AppTimelineChart {
    pub fn new(series: impl IntoIterator<Item = AppTimelineSeries>) -> Self {
        let series = series
            .into_iter()
            .enumerate()
            .map(|(i, mut row)| {
                if row.name.is_empty() {
                    row.name = (i + 1).to_string();
                }
                row.data
                    .retain(|v| v.start.is_finite() && v.end.is_finite());
                for item in &mut row.data {
                    if item.start > item.end {
                        std::mem::swap(&mut item.start, &mut item.end);
                    }
                }
                row
            })
            .collect::<Vec<_>>();
        let axis = AppTimelineAxis::default();
        let scale = Self::scale(&series, &axis, 0.);
        Self {
            series,
            scale,
            utc_offset_ms: 0.,
            x_axis: axis,
            y_axis: Default::default(),
            active: None,
            label: "Timeline".into(),
            names: DateLocale::for_tag("en"),
            span_labels: true,
            size: FeedbackSize::Md,
            height: None,
            rtl: false,
            autofocus: false,
            palette: [
                ColorRole::Primary,
                ColorRole::Secondary,
                ColorRole::Tertiary,
                ColorRole::Error,
                ColorRole::Outline,
            ],
            empty: None,
            empty_label: "No data".into(),
        }
    }
    fn scale(rows: &[AppTimelineSeries], axis: &AppTimelineAxis, offset: f64) -> TimelineScale {
        let extent = rows
            .iter()
            .flat_map(|r| r.data.iter())
            .map(|s| (s.start, s.end))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)));
        // Calendar boundaries are local. Keep the resulting coordinates
        // in epoch milliseconds so selection and custom formatters are stable.
        let mut scale = TimelineScale::new(
            extent.map(|(lo, hi)| (lo + offset, hi + offset)),
            axis.min.map(|n| n + offset),
            axis.max.map(|n| n + offset),
            axis.tick_count,
        );
        scale.min -= offset;
        scale.max -= offset;
        for tick in &mut scale.ticks {
            *tick -= offset;
        }
        scale
    }
    /// Offset in effect for the displayed interval, supplied by the host.
    /// The default UTC keeps headless rendering independent of machine settings.
    pub fn set_utc_offset(&mut self, offset: time::UtcOffset) {
        self.utc_offset_ms = f64::from(offset.whole_seconds()) * 1000.;
        self.scale = Self::scale(&self.series, &self.x_axis, self.utc_offset_ms);
    }
    pub fn set_time_axis(&mut self, axis: AppTimelineAxis) {
        self.scale = Self::scale(&self.series, &axis, self.utc_offset_ms);
        self.x_axis = axis;
    }
    pub fn time_axis(&self) -> &AppTimelineAxis {
        &self.x_axis
    }
    pub fn series(&self) -> &[AppTimelineSeries] {
        &self.series
    }
    pub fn active(&self) -> Option<AppPlotIndex> {
        self.active
    }
    pub fn height(&self) -> f32 {
        self.height
            .unwrap_or([120., 160., 220., 280., 360.][self.size as usize])
    }
    fn font_size(&self) -> f64 {
        10. + self.size as usize as f64
    }
    fn row_label(&self, row: usize) -> String {
        let label = &self.series[row].name;
        let size = self.font_size();
        if estimated(label, size) <= 150. {
            return label.clone();
        }
        let mut out = String::new();
        for c in label.chars() {
            if estimated(&out, size) + estimated(&c.to_string(), size) + 0.6 * size > 150. {
                break;
            }
            out.push(c);
        }
        format!("{}…", out.trim_end())
    }
    pub fn plot(&self, b: Rect) -> Rect {
        let fs = self.font_size();
        let left = self.y_axis.thickness.unwrap_or_else(|| {
            if self.y_axis.hidden {
                0.
            } else {
                (0..self.series.len())
                    .map(|row| estimated(&self.row_label(row), fs))
                    .fold(0., f64::max)
                    + 10.
                    + if self.y_axis.label.is_some() {
                        fs + 6.
                    } else {
                        0.
                    }
            }
        });
        let bottom = self.x_axis.thickness.unwrap_or_else(|| {
            if self.x_axis.hidden {
                0.
            } else {
                fs + 12.
                    + if self.x_axis.label.is_some() {
                        fs + 6.
                    } else {
                        0.
                    }
            }
        });
        let top = 7. + self.size as usize as f64 * 0.5;
        let x = b.x0 + left;
        let y = b.y0 + top;
        Rect::new(x, y, (b.x1 - 12.).max(x), (b.y1 - bottom).max(y))
    }
    fn x(&self, p: Rect, v: f64) -> f64 {
        let range = self.scale.max - self.scale.min;
        p.x0 + (v - self.scale.min) / (if range == 0. { 1. } else { range }) * p.width()
    }
    pub fn marks(&self, b: Rect) -> Vec<AppTimelineMark> {
        let p = self.plot(b);
        let step = p.height() / self.series.len().max(1) as f64;
        let band = step * 0.62;
        let h = (band - 2.).max(2.);
        let mut marks = Vec::new();
        for (row, series) in self.series.iter().enumerate() {
            let y = p.y0 + step * (row as f64 + 0.5);
            for (column, item) in series.data.iter().enumerate() {
                let x = self.x(p, item.start);
                let to = self.x(p, item.end);
                let center = (x + to) * 0.5;
                let r = ((to - x) * 0.5).max(1.);
                marks.push(AppTimelineMark {
                    index: AppPlotIndex {
                        series: row,
                        column,
                    },
                    rect: Rect::new(x, y - h * 0.5, x + (to - x).max(1.), y + h * 0.5),
                    hit: Rect::new(center - r, y - band * 0.5, center + r, y + band * 0.5),
                });
            }
        }
        marks
    }
    pub fn pointer(&mut self, b: Rect, point: Option<Point>) -> bool {
        let next = point
            .and_then(|point| self.marks(b).into_iter().find(|m| m.hit.contains(point)))
            .map(|m| m.index);
        let changed = self.active != next;
        self.active = next;
        changed
    }
    pub fn key(&mut self, key: KeyInput) -> bool {
        let items = self
            .series
            .iter()
            .enumerate()
            .flat_map(|(series, row)| {
                (0..row.data.len()).map(move |column| AppPlotIndex { series, column })
            })
            .collect::<Vec<_>>();
        if items.is_empty() {
            return false;
        }
        let index = items.iter().position(|p| Some(*p) == self.active);
        let next = match key {
            KeyInput::Escape => None,
            KeyInput::Home => items.first().copied(),
            KeyInput::End => items.last().copied(),
            KeyInput::Right | KeyInput::Down => {
                Some(items[index.map_or(0, |i| (i + 1).min(items.len() - 1))])
            }
            KeyInput::Left | KeyInput::Up => {
                Some(items[index.map_or(items.len() - 1, |i| i.saturating_sub(1))])
            }
            _ => return false,
        };
        let changed = next != self.active;
        self.active = next;
        changed
    }
    fn interval(&self, s: &AppTimelineSpan) -> String {
        format!(
            "{} – {}",
            self.scale.label(s.start + self.utc_offset_ms, &self.names),
            self.scale.label(s.end + self.utc_offset_ms, &self.names)
        )
    }
    pub fn tooltip(&self) -> Option<String> {
        let i = self.active?;
        let row = &self.series[i.series];
        let span = &row.data[i.column];
        let title = span
            .label
            .as_ref()
            .map_or_else(|| row.name.clone(), |l| format!("{} · {l}", row.name));
        Some(format!("{title}\n{}", self.interval(span)))
    }
    pub fn table(&self) -> String {
        self.series
            .iter()
            .map(|r| {
                let cells = if r.data.is_empty() {
                    self.empty_label.clone()
                } else {
                    r.data
                        .iter()
                        .map(|s| self.interval(s))
                        .collect::<Vec<_>>()
                        .join("; ")
                };
                format!("{}  {cells}", r.name)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn view(&self, key: &str, width: f32) -> View {
        let size = Layout {
            width: Some(width),
            height: Some(self.height()),
            ..Default::default()
        };
        if self.series.is_empty() {
            return self
                .empty
                .clone()
                .unwrap_or_else(|| View::text(format!("{key}.empty"), &self.empty_label, 14.))
                .with_layout(size);
        }
        let mut style =
            HitTargetStyle::new(ColorRole::Primary, 4., 0., 0.1, 0.).with_keyboard_focus_only();
        style.autofocus = self.autofocus;
        View::new(
            key.to_string(),
            Widget::HitTarget {
                label: self.label.clone(),
            },
        )
        .with_layout(size)
        .with_hit_target_style(style)
        .with_semantic_role(Role::Region)
        .with_semantic_value(self.tooltip().unwrap_or_else(|| self.table()))
    }
    pub fn paint(
        &self,
        scene: &mut Scene,
        b: Rect,
        font: &mut CpuRenderer,
        resolve: impl Fn(ColorRole) -> Color,
    ) {
        if self.series.is_empty() {
            return;
        }
        let p = self.plot(b);
        let fs = self.font_size();
        let label_ink = resolve(ColorRole::OnSurfaceVariant);
        let grid = resolve(ColorRole::OutlineVariant);
        let rule = resolve(ColorRole::Outline);
        let direction = if self.rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let mut label = |scene: &mut Scene,
                         text: &str,
                         size: f64,
                         point: Point,
                         align: f64,
                         central: bool,
                         ink: Color| {
            if text.is_empty() {
                return;
            }
            let style = TextStyle {
                line_height: Some(1.),
                letter_spacing: 0.25,
                ..TextStyle::new(size as f32)
            };
            let m = font.measure_styled_text_in_direction(text, style, None, direction);
            let origin = Point::new(
                point.x - f64::from(m.width) * align,
                point.y - f64::from(if central { m.height * 0.5 } else { m.baseline }),
            );
            scene.styled_text_in_direction_with_platform_even_leading(
                origin, text, style, None, direction, ink,
            );
        };
        let ticks = &self.scale.ticks;
        let texts: Vec<_> = ticks
            .iter()
            .enumerate()
            .map(|(i, v)| {
                self.x_axis.tick_format.map_or_else(
                    || self.scale.label(*v + self.utc_offset_ms, &self.names),
                    |format| format(*v, i),
                )
            })
            .collect();
        let room = texts.iter().map(|t| estimated(t, fs)).fold(1., f64::max) + 16.;
        let step = if ticks.len() > 1 {
            self.x(p, ticks[1]) - self.x(p, ticks[0])
        } else {
            p.width()
        };
        let last = texts.last().map_or(0., |t| estimated(t, fs));
        let show = |i: usize, count: usize, length: f64, room: f64, step: f64, width: f64| {
            let stride = count
                .div_ceil((length / room).floor().max(1.) as usize)
                .max(1);
            i % stride == 0 || (i + 1 == count && (i % stride) as f64 * step >= width + 8.)
        };
        if !self.x_axis.hidden {
            for (index, &v) in ticks.iter().enumerate() {
                let x = self.x(p, v);
                if self.x_axis.grid != Some(false) {
                    line(
                        scene,
                        (x, p.y0),
                        (x, p.y1),
                        if v.abs() < 1e-9 && self.scale.min < 0. {
                            rule
                        } else {
                            grid
                        },
                    );
                }
                if show(index, ticks.len(), p.width(), room, step, last) {
                    label(
                        scene,
                        &texts[index],
                        fs,
                        Point::new(x, p.y1 + fs + 6.),
                        0.5,
                        false,
                        label_ink,
                    );
                }
            }
        }
        let step = p.height() / self.series.len() as f64;
        if !self.y_axis.hidden {
            for i in 0..self.series.len() {
                let y = p.y0 + (i as f64 + 0.5) * step;
                if self.y_axis.grid == Some(true) {
                    line(scene, (p.x0, y), (p.x1, y), grid);
                }
                if show(i, self.series.len(), p.height(), fs * 1.8, step, fs * 1.8) {
                    label(
                        scene,
                        &self.row_label(i),
                        fs,
                        Point::new(p.x0 - 8., y),
                        1.,
                        true,
                        label_ink,
                    );
                }
            }
        }
        let zero = self.x(p, 0_f64.clamp(self.scale.min, self.scale.max));
        line(scene, (zero, p.y0), (zero, p.y1), rule);
        if let Some(text) = &self.x_axis.label
            && !self.x_axis.hidden
        {
            label(
                scene,
                text,
                fs,
                Point::new(p.center().x, p.y1 + fs * 2. + 12.),
                0.5,
                false,
                label_ink,
            );
        }
        if let Some(text) = &self.y_axis.label
            && !self.y_axis.hidden
        {
            scene.push_transform(
                ui_render::Affine::translate((b.x0 + fs, p.center().y))
                    * ui_render::Affine::rotate(-std::f64::consts::FRAC_PI_2),
            );
            label(scene, text, fs, Point::new(0., 0.), 0.5, true, label_ink);
            scene.pop_transform();
        }
        for mark in self.marks(b) {
            let i = mark.index;
            let row = &self.series[i.series];
            let span = &row.data[i.column];
            let color = span
                .color
                .or(row.color)
                .unwrap_or_else(|| resolve(self.palette[i.series % self.palette.len()]));
            let r = mark.rect;
            let radius = 4_f64.min(r.width() / 2.).min(r.height() / 2.);
            let on = Some(i) == self.active;
            scene.fill_rounded_rect(
                r,
                radius,
                if on {
                    color
                } else {
                    color.with_alpha(color.alpha() * 0.85)
                },
            );
            if on {
                scene.stroke_rounded_rect(r, radius, resolve(ColorRole::OnSurface), 1.5);
            }
            if self.span_labels
                && let Some(text) = &span.label
                && r.width() >= estimated(text, fs - 1.) + 16.
            {
                label(
                    scene,
                    text,
                    fs - 1.,
                    Point::new(r.x0 + 8., r.center().y),
                    0.,
                    true,
                    resolve(ColorRole::Surface),
                );
            }
        }
    }
}
