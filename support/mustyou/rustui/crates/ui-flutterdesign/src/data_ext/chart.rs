//! Interactive plots. Reference: Material Plus Flutter 1.14, chart_frame,
//! chart_line, sparkline, gauge_chart, pie_chart and heatmap_chart.
//! Samples, summary, keyboard stops and pointer hits share one projection.
mod axes;
mod legend;
use std::f64::consts::{FRAC_PI_2, TAU};
use ui_core::{ButtonStyle, Command, Direction, KeyInput, Layout, View, Widget};
use ui_render::{BezPath, Color, Point, Rect, Scene};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppPlotKind {
    Line,
    Area,
    Bar,
    Scatter,
    Sparkline,
    Heatmap,
    Pie,
    Gauge { min: f64, max: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppPlotGaps {
    #[default]
    Break,
    Connect,
    Zero,
}

#[derive(Debug, Clone)]
pub struct AppPlotSeries {
    pub name: String,
    pub color: Color,
    pub values: Vec<Option<f64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppPlotIndex {
    pub series: usize,
    pub column: usize,
}

pub struct AppChart {
    title: String,
    kind: AppPlotKind,
    labels: Vec<String>,
    data: Vec<AppPlotSeries>,
    visible: Vec<bool>,
    active: Option<AppPlotIndex>,
    x: Vec<f64>,
    pub gaps: AppPlotGaps,
    pub on_surface: Color,
    pub grid: Color,
    pub outline: Color,
    pub surface: Color,
    pub on_surface_variant: Color,
    pub ramp: [Color; 5],
}

impl AppChart {
    /// Columns share category labels. For a pie each series is one slice;
    /// a gauge has just one reading. Colors come from the caller's theme.
    pub fn new(
        title: impl Into<String>,
        kind: AppPlotKind,
        labels: Vec<String>,
        data: Vec<AppPlotSeries>,
    ) -> Result<Self, &'static str> {
        if data.iter().any(|s| s.values.len() != labels.len()) {
            return Err("expected a value per label");
        }
        match kind {
            AppPlotKind::Gauge { min, max }
                if !min.is_finite()
                    || !max.is_finite()
                    || max <= min
                    || labels.len() != 1
                    || data.len() != 1 =>
            {
                return Err("expected one reading and a positive gauge range");
            }
            AppPlotKind::Pie if labels.len() != 1 => {
                return Err("expected one column of slice weights");
            }
            AppPlotKind::Sparkline if data.len() != 1 => {
                return Err("expected a single sparkline series");
            }
            _ => {}
        }
        let x = (0..labels.len()).map(|i| i as f64).collect();
        Ok(Self {
            title: title.into(),
            kind,
            labels,
            visible: vec![true; data.len()],
            data,
            active: None,
            x,
            gaps: AppPlotGaps::Break,
            on_surface: Color::rgb(29, 27, 32),
            grid: Color::rgb(202, 196, 208),
            outline: Color::rgb(121, 116, 126),
            surface: Color::rgb(254, 247, 255),
            on_surface_variant: Color::rgb(73, 69, 79),
            ramp: Self::heat_palette(false),
        })
    }

    pub fn with_x(mut self, values: Vec<f64>) -> Result<Self, &'static str> {
        if self.kind != AppPlotKind::Scatter
            || values.len() != self.labels.len()
            || values.iter().any(|x| !x.is_finite())
        {
            return Err("scatter requires a finite X per column");
        }
        self.x = values;
        Ok(self)
    }

    fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.visible
            .iter()
            .enumerate()
            .filter_map(|(i, on)| on.then_some(i))
    }

    fn value(&self, index: AppPlotIndex) -> Option<f64> {
        let v = self.data[index.series].values[index.column].filter(|n| n.is_finite());
        v.or_else(|| (self.gaps == AppPlotGaps::Zero).then_some(0.0))
    }

    fn marks(&self) -> impl Iterator<Item = (AppPlotIndex, f64)> + '_ {
        self.rows().flat_map(move |series| {
            (0..self.labels.len()).filter_map(move |column| {
                let index = AppPlotIndex { series, column };
                let value = self.value(index)?;
                (self.kind != AppPlotKind::Pie || value > 0.0).then_some((index, value))
            })
        })
    }

    /// Material Plus 1.14.0 chart and chartScale tokens, resolved from OKLCH.
    pub fn series_palette(dark: bool) -> [Color; 8] {
        let colors = if dark {
            [
                0x007ac5, 0xc26300, 0x00a890, 0x7c7fe5, 0xb74771, 0x819808, 0xae6dca, 0x36a558,
            ]
        } else {
            [
                0x007ac5, 0x8d3200, 0x00a28a, 0x4642a2, 0xcc5a82, 0x495c00, 0xa867c3, 0x00792f,
            ]
        };
        colors.map(rgb_token)
    }

    pub fn heat_palette(dark: bool) -> [Color; 5] {
        let colors = if dark {
            [0x2c4c67, 0x2f6590, 0x347fb8, 0x3d99df, 0x4cb4ff]
        } else {
            [0x90b4d4, 0x6a9eca, 0x4288bf, 0x0a71b1, 0x0058a1]
        };
        colors.map(rgb_token)
    }

    pub fn use_pie_palette(&mut self, dark: bool) {
        if self.kind == AppPlotKind::Pie {
            let colors = Self::series_palette(dark);
            for (index, row) in self.data.iter_mut().enumerate() {
                row.color = colors[index % colors.len()];
            }
        }
    }

    fn heat_bounds(&self, b: Rect) -> Rect {
        let width = self
            .data
            .iter()
            .map(|row| {
                row.name
                    .chars()
                    .map(|c| match c {
                        'ᄀ'..='ᇿ' | '⺀'..='꓏' | '가'..='퟿' | '豈'..='﫿' | '︰'..='﹏' => {
                            12.
                        }
                        _ => 7.2,
                    })
                    .sum::<f64>()
            })
            .fold(0., f64::max);
        let left = (width + 10.).min(140.).min(b.width() * 0.5);
        Rect::new(b.x0 + left, b.y0, b.x1, b.y1 - 24_f64.min(b.height() * 0.5))
    }

    pub fn active(&self) -> Option<AppPlotIndex> {
        self.active
    }
    pub fn tooltip(&self) -> Option<String> {
        let index = self.active?;
        let reading = self
            .value(index)
            .map_or_else(|| "无数据".to_string(), |v| v.to_string());
        Some(format!(
            "{}  {}  {}",
            self.data[index.series].name, self.labels[index.column], reading
        ))
    }

    pub fn summary(&self) -> String {
        let mut points = self.marks().map(|(_, v)| v);
        let Some(first) = points.next() else {
            return format!("{}，无数据", self.title);
        };
        let (count, min, max) = points.fold((1, first, first), |(n, a, b), v| {
            (n + 1, a.min(v), b.max(v))
        });
        format!(
            "{}，{} 个读数，最低 {}，最高 {}",
            self.title, count, min, max
        )
    }

    pub fn event(&mut self, base: &str, command: &Command) -> bool {
        let Command::Click { key } = command else {
            return false;
        };
        if key.strip_prefix(base) == Some(".plot") {
            return self.key(KeyInput::Home);
        }
        let Some(i) = key
            .strip_prefix(base)
            .and_then(|s| s.strip_prefix(".legend."))
            .and_then(|s| s.parse::<usize>().ok())
        else {
            return false;
        };
        let Some(visible) = self.visible.get_mut(i) else {
            return false;
        };
        *visible = !*visible;
        if self.active.is_some_and(|index| index.series == i) {
            self.active = None;
        }
        true
    }

    /// A heatmap keeps empty cells navigable. A pie cycles through positive
    /// slices only. Cartesian ends stop instead of wrapping.
    pub fn key(&mut self, key: KeyInput) -> bool {
        if key == KeyInput::Escape {
            return self.active.take().is_some();
        }
        let next = if self.kind == AppPlotKind::Heatmap {
            let rows = self.rows().collect::<Vec<_>>();
            if rows.is_empty() || self.labels.is_empty() {
                return false;
            }
            let mut row = self
                .active
                .and_then(|index| rows.iter().position(|i| *i == index.series))
                .unwrap_or(0);
            let mut column = self.active.map_or(0, |index| index.column);
            let delta = usize::from(self.active.is_some());
            match key {
                KeyInput::Up => row = row.saturating_sub(delta),
                KeyInput::Down => row = (row + delta).min(rows.len() - 1),
                KeyInput::Left => column = column.saturating_sub(delta),
                KeyInput::Right => column = (column + delta).min(self.labels.len() - 1),
                KeyInput::Home => column = 0,
                KeyInput::End => column = self.labels.len() - 1,
                _ => return false,
            }
            AppPlotIndex {
                series: rows[row],
                column,
            }
        } else {
            let mut stops = self.marks().map(|(index, _)| index).collect::<Vec<_>>();
            stops.sort_by_key(|i| i.column);
            let Some(last) = stops.len().checked_sub(1) else {
                return false;
            };
            let current = stops.iter().position(|p| Some(*p) == self.active);
            let wrap = self.kind == AppPlotKind::Pie;
            let i = match key {
                KeyInput::Home => 0,
                KeyInput::End => last,
                KeyInput::Down | KeyInput::Right => current.map_or(0, |i| {
                    if wrap {
                        (i + 1) % stops.len()
                    } else {
                        (i + 1).min(last)
                    }
                }),
                KeyInput::Up | KeyInput::Left => current.map_or(last, |i| {
                    if wrap && i == 0 {
                        last
                    } else {
                        i.saturating_sub(1)
                    }
                }),
                _ => return false,
            };
            stops[i]
        };
        self.active.replace(next) != Some(next)
    }

    /// The host paints into the plot node and forwards local pointer positions.
    /// Legend and reading use the same ordinary controls as the rest of the page.
    pub fn view(&self, base: &str, width: f32, height: f32) -> View {
        let mut plot = View::new(
            format!("{base}.plot"),
            Widget::HitTarget {
                label: self.summary(),
            },
        )
        .with_hit_target_style(
            ui_core::model::HitTargetStyle::new(ui_core::ColorRole::Primary, 4.0, 0.0, 0.0, 0.1)
                .with_keyboard_focus_only(),
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        });
        let tooltip = self.tooltip();
        if let Some(label) = &tooltip {
            plot = plot.with_semantic_value(label);
        }
        let mut children = vec![plot];
        if self.marks().next().is_none() {
            children.push(View::text(format!("{base}.empty"), "无数据", 14.0));
        }
        if !matches!(
            self.kind,
            AppPlotKind::Sparkline | AppPlotKind::Gauge { .. }
        ) {
            let keys = self.data.iter().enumerate().map(|(i, s)| {
                View::button(
                    format!("{base}.legend.{i}"),
                    &s.name,
                    if self.visible[i] {
                        ButtonStyle::Tonal
                    } else {
                        ButtonStyle::Text
                    },
                )
                .with_semantic_selected(self.visible[i])
            });
            children.push(
                View::group(format!("{base}.legend"), keys).with_layout(Layout {
                    direction: Direction::Row,
                    gap: 4.0,
                    ..Default::default()
                }),
            );
        }
        if let Some(text) = tooltip {
            children.push(View::text(format!("{base}.value"), text, 14.0));
        }
        View::group(base, children)
    }

    pub fn point(&mut self, bounds: Rect, pointer: Point) -> bool {
        let previous = self.active;
        self.active = if bounds.contains(pointer) {
            self.project(bounds)
                .into_iter()
                .filter_map(|(id, mark)| mark.hit(pointer).map(|d| (id, d)))
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(id, _)| id)
        } else {
            None
        };
        self.active != previous
    }

    fn project(&self, b: Rect) -> Vec<(AppPlotIndex, Mark)> {
        let mut result = Vec::new();
        if b.width() <= 0.0 || b.height() <= 0.0 || self.labels.is_empty() {
            return result;
        }
        let series = self.rows().collect::<Vec<_>>();
        if series.is_empty() {
            return result;
        }
        let center = b.center();
        let radius = (b.width().min(b.height()) * 0.5 - 2.).max(0.);
        let b = if self.kind == AppPlotKind::Heatmap {
            self.heat_bounds(b)
        } else {
            b
        };
        match self.kind {
            AppPlotKind::Pie => {
                let total = self.marks().map(|(_, v)| v).sum::<f64>();
                let mut angle = 0.0;
                for (id, value) in self.marks() {
                    let span = value / total * TAU;
                    result.push((
                        id,
                        Mark::Sector {
                            center,
                            radius,
                            inner: 0.0,
                            start: angle,
                            span,
                        },
                    ));
                    angle += span;
                }
                return result;
            }
            AppPlotKind::Gauge { min, max } => {
                let span = 240_f64.to_radians();
                // The lower ends of a 240 degree arc extend half a radius below center.
                let radius = ((b.width() * 0.5).min(b.height() / 1.5) - 2.).max(0.);
                let center = Point::new(b.center().x, b.y0 + radius + 2.);
                if radius == 0. {
                    return result;
                }
                if let Some((id, value)) = self.marks().next() {
                    let fraction = ((value - min) / (max - min)).clamp(0.0, 1.0);
                    result.push((
                        id,
                        Mark::Sector {
                            center,
                            radius,
                            inner: radius * 0.78,
                            start: -span * 0.5,
                            span: span * fraction,
                        },
                    ));
                }
                return result;
            }
            _ => {}
        }
        let (mut lo, mut hi) = extent(self.marks().map(|(_, v)| v));
        let mut b = b;
        let (mut x0, mut x1) = extent(self.x.iter().copied());
        if let Some(frame) = axes::Frame::new(self, b, (lo, hi)) {
            b = frame.plot;
            (lo, hi) = (frame.y.lo, frame.y.hi);
            if self.kind == AppPlotKind::Scatter {
                (x0, x1) = (frame.x.lo, frame.x.hi);
            }
        }
        let n = self.labels.len();
        let cell = b.width() / n as f64;
        let band = b.height() / series.len() as f64;
        let inset = if self.kind == AppPlotKind::Sparkline {
            1_f64
        } else {
            0.
        };
        let inset = inset.min(b.height() / 2.0).min(b.width() / 2.0);
        let y = |v: f64| b.y1 - inset - (v - lo) / (hi - lo) * (b.height() - 2.0 * inset);
        for (rank, &series_id) in series.iter().enumerate() {
            for column in 0..n {
                let index = AppPlotIndex {
                    series: series_id,
                    column,
                };
                let left = b.x0 + column as f64 * cell;
                if self.kind == AppPlotKind::Heatmap {
                    let top = b.y0 + rank as f64 * band;
                    let gap = 1.0_f64.min(cell * 0.2).min(band * 0.2);
                    let bounds =
                        Rect::new(left + gap, top + gap, left + cell - gap, top + band - gap);
                    let step = self
                        .value(index)
                        .map(|v| (((v - lo) / (hi - lo) * 5.).floor() as usize).min(4));
                    result.push((index, Mark::Box(bounds, step.map(|i| self.ramp[i]))));
                    continue;
                }
                let Some(value) = self.value(index) else {
                    continue;
                };
                let t = (self.x[column] - x0) / (x1 - x0);
                let mark = match self.kind {
                    AppPlotKind::Bar => {
                        let w = cell * 0.72 / series.len() as f64;
                        let x = left + cell * 0.14 + rank as f64 * w;
                        let gap = (w - (w - 2.).clamp(0., 40.)) * 0.5;
                        Mark::Box(
                            Rect::new(x + gap, y(value.max(0.0)), x + w - gap, y(value.min(0.0))),
                            Some(self.data[series_id].color),
                        )
                    }
                    AppPlotKind::Scatter => Mark::Dot(Point::new(
                        b.x0 + inset + t * (b.width() - 2.0 * inset),
                        y(value),
                    )),
                    _ => Mark::Line(Point::new(b.x0 + t * b.width(), y(value)), y(0.0)),
                };
                result.push((index, mark));
            }
        }
        result
    }

    /// Paint before the ordinary target painter so keyboard focus stays on top.
    pub fn paint_node(&self, base: &str, scene: &mut Scene, node: &ui_core::NodeSnapshot) {
        if node.key.strip_prefix(base) != Some(".plot") {
            return;
        }
        let b = node.bounds;
        self.paint(
            scene,
            Rect::new(
                b.x as f64,
                b.y as f64,
                (b.x + b.width) as f64,
                (b.y + b.height) as f64,
            ),
        );
    }

    /// Paint measured labels separately from the interactive shapes.
    pub fn paint_reading(
        &self,
        scene: &mut Scene,
        b: Rect,
        font: &mut ui_render::CpuRenderer,
        scale: f32,
    ) {
        if let Some(frame) = axes::Frame::new(self, b, extent(self.marks().map(|(_, v)| v))) {
            scene.push_clip(b);
            frame.labels(self, scene, font, scale);
            scene.pop_clip();
            return;
        }
        if self.kind == AppPlotKind::Heatmap {
            let plot = self.heat_bounds(b);
            let style = ui_render::TextStyle {
                line_height: Some(1.),
                letter_spacing: 0.25,
                ..ui_render::TextStyle::new(12. * scale)
            };
            let rows = self.rows().collect::<Vec<_>>();
            scene.push_clip(b);
            for (i, &row) in rows.iter().enumerate() {
                let name = &self.data[row].name;
                let metrics = font.measure_styled_text(name, style);
                let y = plot.y0 + plot.height() * (i as f64 + 0.5) / rows.len() as f64;
                scene.styled_text_in_direction_with_platform_even_leading(
                    Point::new(
                        plot.x0 - 8. - f64::from(metrics.width),
                        y - f64::from(metrics.height) / 2.,
                    ),
                    name,
                    style,
                    None,
                    ui_render::TextDirection::Auto,
                    self.on_surface_variant,
                );
            }
            for (i, name) in self.labels.iter().enumerate() {
                let metrics = font.measure_styled_text(name, style);
                let width = plot.width() / self.labels.len() as f64;
                let x = plot.x0 + width * (i as f64 + 0.5);
                if f64::from(metrics.width) <= width {
                    scene.styled_text_in_direction_with_platform_even_leading(
                        Point::new(
                            x - f64::from(metrics.width) / 2.,
                            plot.y1 + 16. - f64::from(metrics.baseline),
                        ),
                        name,
                        style,
                        None,
                        ui_render::TextDirection::Auto,
                        self.on_surface_variant,
                    );
                }
            }
            scene.pop_clip();
            return;
        }
        if !matches!(self.kind, AppPlotKind::Gauge { .. }) {
            return;
        }
        let Some((_, value)) = self.marks().next() else {
            return;
        };
        let Some((_, Mark::Sector { center, inner, .. })) = self.project(b).into_iter().next()
        else {
            return;
        };
        let label = value.to_string();
        let style = ui_render::TextStyle {
            weight: 500.,
            line_height: Some(32. / 24.),
            ..ui_render::TextStyle::new(24. * scale)
        };
        let metrics = font.measure_styled_text(&label, style);
        let origin = Point::new(
            center.x - f64::from(metrics.width) * 0.5,
            center.y - inner * 0.45,
        );
        scene.push_clip(b);
        scene.styled_text(origin, &label, style, self.on_surface);
        scene.pop_clip();
    }

    pub fn paint(&self, scene: &mut Scene, b: Rect) {
        if let Some(frame) = axes::Frame::new(self, b, extent(self.marks().map(|(_, v)| v))) {
            frame.grid(self, scene);
        }
        let projected = self.project(b);
        if self.kind == AppPlotKind::Sparkline {
            let mut path = BezPath::new();
            let mut previous = None;
            let mut last = None;
            let mut active = None;
            for (id, mark) in projected {
                let Mark::Line(point, _) = mark else { continue };
                if previous == Some(id.column) {
                    path.line_to(point);
                } else {
                    if self.gaps == AppPlotGaps::Connect
                        && let Some(start) = last
                    {
                        dashed(
                            scene,
                            start,
                            point,
                            self.data[0]
                                .color
                                .with_alpha(0.55 * self.data[0].color.alpha()),
                        );
                    }
                    path.move_to(point);
                }
                previous = Some(id.column + 1);
                last = Some(point);
                if self.active == Some(id) {
                    active = Some(point);
                }
            }
            if let Some(end) = last {
                let color = self.data[0].color;
                scene.stroke_path_rounded(path, color.with_alpha(color.alpha() * 0.55), 2.);
                scene.fill_circle(end, 2.5, color);
                if let Some(point) = active {
                    scene.fill_circle(point, 4., color);
                }
            }
            return;
        }
        scene.push_clip(b);
        // Paint uninterrupted runs once. Painting a segment after its endpoint
        // would cover the surface ring and introduce a seam in the area.
        if matches!(self.kind, AppPlotKind::Line | AppPlotKind::Area) {
            let mut start = 0;
            while start < projected.len() {
                let (first, Mark::Line(origin, base)) = projected[start] else {
                    break;
                };
                let color = self.data[first.series].color;
                let mut end = start + 1;
                let mut last = origin;
                let mut path = BezPath::new();
                path.move_to(origin);
                while let Some((id, Mark::Line(point, _))) = projected.get(end) {
                    if id.series != first.series
                        || (self.gaps != AppPlotGaps::Connect
                            && id.column != projected[end - 1].0.column + 1)
                    {
                        break;
                    }
                    last = *point;
                    path.line_to(last);
                    end += 1;
                }
                if end > start + 1 {
                    if self.kind == AppPlotKind::Area {
                        let mut fill = path.clone();
                        fill.line_to((last.x, base));
                        fill.line_to((origin.x, base));
                        fill.close_path();
                        scene.fill_path(fill, color.with_alpha(0.18 * color.alpha()));
                    }
                    scene.stroke_path_rounded(path, color, 2.);
                }
                start = end;
            }
        }
        for (id, mark) in projected {
            let color = self.data[id.series].color;
            let active = self.active == Some(id);
            match mark {
                Mark::Box(rect, fill) => {
                    if let Some(ink) = fill {
                        if self.kind == AppPlotKind::Bar {
                            let r = 4_f64.min(rect.width() / 2.).min(rect.height());
                            let radii = if self.value(id).is_some_and(|v| v < 0.) {
                                [0., 0., r, r]
                            } else {
                                [r, r, 0., 0.]
                            };
                            scene
                                .fill_path(ui_render::Path::rounded_rect_corners(rect, radii), ink);
                        } else {
                            scene.fill_rounded_rect(rect, 2.0, ink);
                        }
                    } else {
                        scene.stroke_rounded_rect(rect, 2., self.outline, 1.);
                    }
                    if active {
                        scene.stroke_rounded_rect(rect, 2.0, color, 2.0);
                    }
                }
                Mark::Sector {
                    center,
                    radius,
                    inner,
                    start,
                    span,
                } => {
                    if inner > 0.0 {
                        scene.fill_path(
                            sector(center, radius, inner, start, -2.0 * start),
                            self.on_surface.with_alpha(0.12),
                        );
                    }
                    if span > 0.0 {
                        let pie = inner == 0.;
                        let outer = if pie && active { radius + 3. } else { radius };
                        let path = sector(center, outer, inner, start, span);
                        scene.fill_path(path.clone(), color);
                        if pie {
                            scene.stroke_path_rounded(path, self.surface, 2.);
                        } else if active {
                            scene.stroke_path(path, color, 2.0);
                        }
                    }
                    if inner > 0. {
                        let tick = -2. * start * 0.004;
                        for angle in [start, -start - tick] {
                            scene.fill_path(
                                sector(center, radius, inner, angle, tick),
                                self.outline,
                            );
                        }
                    }
                }
                Mark::Dot(p) => {
                    let radius = if active { 6.5 } else { 5. };
                    if !active {
                        scene.push_opacity(0.85);
                    }
                    scene.fill_circle(p, radius, color);
                    scene.stroke_circle(p, radius, self.surface, 1.5);
                    if !active {
                        scene.pop_opacity();
                    }
                }
                Mark::Line(p, _) => {
                    let radius = if active { 6. } else { 4. };
                    scene.fill_circle(p, radius, color);
                    scene.stroke_circle(p, radius, self.surface, 2.);
                }
            }
        }
        if self.kind == AppPlotKind::Bar
            && let Some(frame) = axes::Frame::new(self, b, extent(self.marks().map(|(_, v)| v)))
        {
            frame.baseline(self, scene);
        }
        scene.pop_clip();
    }
}

fn dashed(scene: &mut Scene, start: Point, end: Point, ink: Color) {
    let vector = end - start;
    let length = vector.hypot();
    let mut offset = 0.;
    while offset < length {
        let mut dash = BezPath::new();
        dash.move_to(start + vector * (offset / length));
        dash.line_to(start + vector * ((offset + 6.).min(length) / length));
        scene.stroke_path_round(dash, ink, 2.);
        offset += 12.;
    }
}

fn rgb_token(value: u32) -> Color {
    Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (a, b) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
        (a.min(v), b.max(v))
    });
    if a > b {
        (-0.5, 0.5)
    } else if a == b {
        (a - 0.5, b + 0.5)
    } else {
        (a, b)
    }
}

#[derive(Clone, Copy)]
enum Mark {
    Dot(Point),
    Line(Point, f64),
    Box(Rect, Option<Color>),
    Sector {
        center: Point,
        radius: f64,
        inner: f64,
        start: f64,
        span: f64,
    },
}

impl Mark {
    fn hit(self, p: Point) -> Option<f64> {
        match self {
            Mark::Line(point, _) => Some(point.distance(p)),
            Mark::Dot(point) => Some(point.distance(p)).filter(|d| *d <= 12.0),
            Mark::Box(rect, _) => rect.contains(p).then_some(0.0),
            Mark::Sector {
                center,
                radius,
                inner,
                start,
                span,
            } => {
                let distance = center.distance(p);
                let angle =
                    ((p.y - center.y).atan2(p.x - center.x) + FRAC_PI_2 - start).rem_euclid(TAU);
                (distance >= inner && distance <= radius && angle < span).then_some(0.0)
            }
        }
    }
}

/// Rational quadratic circular arcs, at most a quadrant per conic.
fn sector(center: Point, radius: f64, inner: f64, start: f64, span: f64) -> ui_render::Path {
    if inner == 0. {
        return ui_render::Path::pie_slice(center, radius, start - FRAC_PI_2, span);
    }
    let mut path = ui_render::Path::new();
    if span < 1e-9 || radius <= 0. {
        return path;
    }
    let pos =
        |angle: f64, r: f64| Point::new(center.x + angle.sin() * r, center.y - angle.cos() * r);
    // Canvas arcTo emits complete quarter turns first, followed by the
    // remainder. The return arc starts at the opposite end of the sector.
    let arc = |path: &mut ui_render::Path, from: f64, direction: f64, r: f64| {
        let mut offset = 0.;
        while offset < span {
            let step = (span - offset).min(FRAC_PI_2);
            let weight = (step * 0.5).cos();
            path.conic_to(
                pos(from + direction * (offset + step * 0.5), r / weight),
                pos(from + direction * (offset + step), r),
                weight,
            );
            offset += step;
        }
    };
    path.move_to(pos(start, radius));
    arc(&mut path, start, 1., radius);
    path.line_to(pos(start + span, inner));
    arc(&mut path, start + span, -1., inner);
    path.close_path();
    path
}
