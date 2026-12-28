use super::{GridPadding, GridRect};
use crate::motion::{
    AppMotionSpeed, AppMotionTokens, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON,
    sample_spring,
};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use ui_core::{
    AbsolutePosition, Bounds, Input, Key, Layout, Phase, Role, Size, UiError, UiTree, View, Widget,
};

/// 可由宿主接入的触摸滚动，保留未超过手势阈值的卡片点击。
/// 手势竞争参考 Flutter Scrollable 和 DragGestureRecognizer。
/// https://github.com/flutter/flutter/blob/master/packages/flutter/lib/src/widgets/scrollable.dart
#[derive(Debug, Clone, Default)]
pub struct AppGridTouchScroll {
    start: Option<(f32, f32)>,
    last_y: f32,
    dragging: bool,
    samples: VecDeque<(Instant, f64)>,
    fling: Option<GridFling>,
}

/// ClampingScrollSimulation, Flutter SDK（BSD-3-Clause）。
/// https://github.com/flutter/flutter/blob/master/packages/flutter/lib/src/widgets/scroll_simulation.dart
#[derive(Debug, Clone)]
struct GridFling {
    elapsed: f64,
    duration: f64,
    distance: f64,
    last_distance: f64,
}

impl GridFling {
    fn new(velocity: f64) -> Self {
        let rate = 0.78_f64.ln() / 0.9_f64.ln();
        let reference = 0.015 * 9.80665 * 39.37 * 160.0 * 0.84 / 0.35;
        let duration = rate * 0.35 * (velocity.abs() / reference).powf(1.0 / (rate - 1.0));
        Self {
            elapsed: 0.0,
            duration,
            distance: velocity * duration / rate,
            last_distance: 0.0,
        }
    }

    fn step(&mut self, elapsed: Duration) -> (f64, bool) {
        self.elapsed = (self.elapsed + elapsed.as_secs_f64()).min(self.duration);
        let rate = 0.78_f64.ln() / 0.9_f64.ln();
        let progress = self.elapsed / self.duration;
        let distance = self.distance * (1.0 - (1.0 - progress).powf(rate));
        let delta = distance - self.last_distance;
        self.last_distance = distance;
        (delta, self.elapsed >= self.duration)
    }
}

impl AppGridTouchScroll {
    fn sample(&mut self, time: Instant, y: f32) {
        if self.samples.len() == 20 {
            self.samples.pop_front();
        }
        self.samples.push_back((time, f64::from(y)));
    }

    // Flutter VelocityTracker 使用最近 100 ms 的二次最小二乘拟合。
    // https://github.com/flutter/flutter/blob/master/packages/flutter/lib/src/gestures/velocity_tracker.dart
    fn release_velocity(&self, now: Instant) -> f64 {
        let Some(&(latest, _)) = self.samples.back() else {
            return 0.0;
        };
        if now.duration_since(latest) > Duration::from_millis(40) {
            return 0.0;
        }
        let mut rows = Vec::new();
        let mut previous = latest;
        for &(time, y) in self.samples.iter().rev() {
            if latest.duration_since(time) > Duration::from_millis(100)
                || previous.duration_since(time) > Duration::from_millis(40)
            {
                break;
            }
            previous = time;
            rows.push((-(latest.duration_since(time).as_secs_f64() * 10.0), y));
        }
        if rows.len() < 3 || (rows[0].1 - rows[rows.len() - 1].1).abs() <= 18.0 {
            return 0.0;
        }
        let mut matrix = [[0.0_f64; 4]; 3];
        for (time, y) in rows {
            let basis = [1.0, time, time * time];
            for i in 0..3 {
                for j in 0..3 {
                    matrix[i][j] += basis[i] * basis[j];
                }
                matrix[i][3] += basis[i] * y;
            }
        }
        for i in 0..3 {
            let pivot = (i..3)
                .max_by(|&a, &b| matrix[a][i].abs().total_cmp(&matrix[b][i].abs()))
                .unwrap();
            matrix.swap(i, pivot);
            if matrix[i][i].abs() < 1e-12 {
                return 0.0;
            }
            let divisor = matrix[i][i];
            for j in i..4 {
                matrix[i][j] /= divisor;
            }
            let pivot_row = matrix[i];
            for row in 0..3 {
                if row == i {
                    continue;
                }
                let factor = matrix[row][i];
                for col in i..4 {
                    matrix[row][col] -= factor * pivot_row[col];
                }
            }
        }
        let velocity = -matrix[1][3] * 10.0;
        if velocity.abs() < 50.0 {
            0.0
        } else {
            velocity.clamp(-8000.0, 8000.0)
        }
    }

    pub fn is_animating(&self) -> bool {
        self.fling.is_some()
    }

    /// 返回本帧是否改变滚动位置，`is_animating` 指示是否还需帧。
    pub fn advance(
        &mut self,
        tree: &mut UiTree,
        key: &str,
        elapsed: Duration,
        reduce_motion: bool,
    ) -> Result<bool, UiError> {
        if reduce_motion {
            self.fling = None;
            return Ok(false);
        }
        let Some(fling) = self.fling.as_mut() else {
            return Ok(false);
        };
        let Some((offset, extent)) = tree.scroll_metrics(key) else {
            self.fling = None;
            return Ok(false);
        };
        let (delta, done) = fling.step(elapsed);
        let next = (f64::from(offset) + delta).clamp(0.0, f64::from(extent));
        let applied = next as f32 - offset;
        if applied != 0.0 {
            tree.scroll_node(key, applied)?;
        }
        if done
            || extent <= 0.0
            || (delta < 0.0 && next <= 0.0)
            || (delta > 0.0 && next >= f64::from(extent))
        {
            self.fling = None;
        }
        Ok(applied != 0.0)
    }

    /// 在 UiTree 输入之前调用。返回 true 时宿主不应再次转发该事件。
    pub fn input(
        &mut self,
        tree: &mut UiTree,
        key: &str,
        input: &Input,
        touch: bool,
    ) -> Result<bool, UiError> {
        if !touch {
            *self = Self::default();
            return Ok(false);
        }
        self.drag_input(tree, key, input, 18.0)
    }

    /// Use Flutter's precise-pointer threshold for mouse drags, while keeping
    /// the larger slop for direct touch.
    pub fn drag_input(
        &mut self,
        tree: &mut UiTree,
        key: &str,
        input: &Input,
        slop: f32,
    ) -> Result<bool, UiError> {
        match *input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                let scrollable = tree
                    .scroll_metrics(key)
                    .is_some_and(|(_, extent)| extent > 0.0);
                if scrollable && tree.node_contains(key, x, y) {
                    self.fling = None;
                    self.samples.clear();
                    self.sample(Instant::now(), y);
                    self.start = Some((x, y));
                    self.last_y = y;
                    self.dragging = false;
                }
                Ok(false)
            }
            Input::Pointer { x, y } if self.start.is_some() => {
                if tree.is_dragging_scrollbar() || tree.is_dragging_switch() {
                    *self = Self::default();
                    return Ok(false);
                }
                let (start_x, start_y) = self.start.expect("active touch");
                self.sample(Instant::now(), y);
                if !self.dragging {
                    let dy = y - start_y;
                    if dy.abs() <= slop || dy.abs() <= (x - start_x).abs() {
                        return Ok(false);
                    }
                    self.dragging = true;
                    // Flutter DragStartBehavior.start uses the winning event as its origin.
                    self.last_y = y;
                    tree.input(Input::PointerCancel);
                    return Ok(true);
                }
                tree.scroll_node(key, self.last_y - y)?;
                self.last_y = y;
                Ok(true)
            }
            Input::PointerButton {
                phase: Phase::Up, ..
            } => {
                let consumed = self.dragging;
                if consumed {
                    let velocity = self.release_velocity(Instant::now());
                    self.fling = (velocity != 0.0).then(|| GridFling::new(velocity));
                }
                self.start = None;
                self.dragging = false;
                self.samples.clear();
                Ok(consumed)
            }
            Input::PointerCancel | Input::PointerLeft | Input::LoseFocus => {
                let consumed = self.dragging;
                *self = Self::default();
                Ok(consumed)
            }
            _ => Ok(false),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppResponsiveGridItemSizing {
    pub min_width: f64,
    pub preferred_width: f64,
    pub max_width: f64,
    pub height: Option<f64>,
    pub aspect_ratio: Option<f64>,
    pub flex: f64,
}
impl Default for AppResponsiveGridItemSizing {
    fn default() -> Self {
        Self {
            min_width: 180.0,
            preferred_width: 260.0,
            max_width: 520.0,
            height: None,
            aspect_ratio: None,
            flex: 1.0,
        }
    }
}
impl AppResponsiveGridItemSizing {
    fn scaled(self, factor: f64) -> Self {
        Self {
            min_width: self.min_width * factor,
            preferred_width: self.preferred_width * factor,
            max_width: self.max_width * factor,
            height: self.height.map(|h| h * factor),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppResponsiveGridDensity {
    pub min_item_width: f64,
    pub max_item_width: f64,
    pub item_extent: f64,
    pub cross_axis_spacing: f64,
    pub main_axis_spacing: f64,
    pub padding: GridPadding,
    pub max_columns: usize,
}
impl AppResponsiveGridDensity {
    pub const STANDARD: Self = Self {
        min_item_width: 260.0,
        max_item_width: 320.0,
        item_extent: 240.0,
        cross_axis_spacing: 14.0,
        main_axis_spacing: 14.0,
        padding: GridPadding::new(20.0, 12.0, 20.0, 32.0),
        max_columns: 8,
    };
    pub const DESKTOP: Self = Self {
        min_item_width: 240.0,
        max_item_width: 320.0,
        item_extent: 128.0,
        cross_axis_spacing: 12.0,
        main_axis_spacing: 12.0,
        padding: GridPadding::new(16.0, 16.0, 16.0, 16.0),
        max_columns: 8,
    };
    pub const fn of(desktop: bool) -> Self {
        if desktop {
            Self::DESKTOP
        } else {
            Self::STANDARD
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppResponsiveGridLayout {
    pub columns: usize,
    pub item_width: f64,
    pub item_rects: Vec<GridRect>,
    pub row_starts: Vec<usize>,
    pub scroll_extent: f64,
}
impl AppResponsiveGridLayout {
    pub fn min_child_for_scroll_offset(&self, offset: f64) -> usize {
        if self.row_starts.is_empty() {
            return 0;
        }
        let mut low = 0;
        let mut high = self.row_starts.len();
        while low < high {
            let mid = (low + high) / 2;
            let end = if mid + 1 < self.row_starts.len() {
                self.item_rects[self.row_starts[mid + 1]].top
            } else {
                self.scroll_extent
            };
            if end <= offset {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        self.row_starts[low.min(self.row_starts.len() - 1)]
    }
    pub fn max_child_for_scroll_offset(&self, offset: f64) -> usize {
        if self.row_starts.is_empty() {
            return 0;
        }
        let mut low = 0;
        let mut high = self.row_starts.len();
        while low < high {
            let mid = (low + high) / 2;
            if self.item_rects[self.row_starts[mid]].top <= offset {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let row = low.saturating_sub(1);
        if row + 1 < self.row_starts.len() {
            self.row_starts[row + 1] - 1
        } else {
            self.item_rects.len() - 1
        }
    }
}

pub fn resolve_adaptive_item_width(available_width: f64, columns: usize, spacing: f64) -> f64 {
    if columns == 0 {
        return 0.0;
    }
    ((available_width - spacing * (columns - 1) as f64) / columns as f64).max(0.0)
}
pub fn resolve_adaptive_switch_width(
    columns: usize,
    min_item_width: f64,
    max_item_width: f64,
    spacing: f64,
) -> f64 {
    if columns == 0 {
        return 0.0;
    }
    if columns == 1 {
        return max_item_width;
    }
    let n = columns as f64;
    let balanced = (n * (n + 1.0) * (min_item_width + max_item_width)
        + spacing * (2.0 * n * n - 1.0))
        / (2.0 * n + 1.0);
    balanced.max(max_item_width * n + spacing * (n - 1.0))
}
pub fn resolve_adaptive_column_count(
    available_width: f64,
    min_item_width: f64,
    max_item_width: f64,
    spacing: f64,
    min_columns: usize,
    max_columns: usize,
) -> usize {
    if available_width <= 0.0 || !available_width.is_finite() {
        return min_columns;
    }
    let mut columns = ((available_width + spacing) / (min_item_width + spacing))
        .floor()
        .max(0.0) as usize;
    while columns < max_columns
        && resolve_adaptive_item_width(available_width, columns, spacing) > max_item_width
    {
        columns += 1;
    }
    columns.clamp(min_columns, max_columns)
}
pub fn resolve_adaptive_column_count_from(
    available_width: f64,
    previous_columns: usize,
    min_item_width: f64,
    max_item_width: f64,
    hysteresis: f64,
    spacing: f64,
    min_columns: usize,
    max_columns: usize,
) -> usize {
    let floor = min_columns.max(1);
    let mut columns = previous_columns.clamp(floor, max_columns);
    if available_width <= 0.0 || !available_width.is_finite() {
        return columns;
    }
    let band = hysteresis / 2.0;
    while columns < max_columns
        && available_width
            > resolve_adaptive_switch_width(columns, min_item_width, max_item_width, spacing) + band
    {
        columns += 1;
    }
    while columns > floor
        && available_width
            < resolve_adaptive_switch_width(columns - 1, min_item_width, max_item_width, spacing)
                - band
    {
        columns -= 1;
    }
    columns
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppResponsiveGridConfig {
    pub min_item_width: f64,
    pub max_item_width: f64,
    pub hysteresis: f64,
    pub min_columns: usize,
    pub max_columns: usize,
    pub cross_axis_spacing: f64,
    pub main_axis_spacing: f64,
    pub padding: GridPadding,
    pub item_extent: f64,
    pub scale_with_text: bool,
    pub reflow_duration: Duration,
}
impl Default for AppResponsiveGridConfig {
    fn default() -> Self {
        Self {
            min_item_width: 260.0,
            max_item_width: 320.0,
            hysteresis: 48.0,
            min_columns: 1,
            max_columns: 8,
            cross_axis_spacing: 14.0,
            main_axis_spacing: 14.0,
            padding: GridPadding::default(),
            item_extent: 184.0,
            scale_with_text: false,
            reflow_duration: AppMotionTokens::GRID_REFLOW_DURATION,
        }
    }
}
impl AppResponsiveGridConfig {
    pub fn with_density(density: AppResponsiveGridDensity) -> Self {
        Self {
            min_item_width: density.min_item_width,
            max_item_width: density.max_item_width,
            max_columns: density.max_columns,
            cross_axis_spacing: density.cross_axis_spacing,
            main_axis_spacing: density.main_axis_spacing,
            padding: density.padding,
            item_extent: density.item_extent,
            ..Self::default()
        }
    }
}

/// Viewport and accessibility settings supplied by the host for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppResponsiveGridViewOptions {
    pub viewport: Size,
    pub text_scale: f64,
    pub rtl: bool,
    pub reduce_motion: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ColumnInputs {
    width: f64,
    min_item_width: f64,
    max_item_width: f64,
    spacing: f64,
    min_columns: usize,
    max_columns: usize,
    hysteresis: f64,
}

/// Retain velocity in logical pixels, not fractions of a possibly changing row.
#[derive(Clone, Copy, Debug)]
struct ReflowItem {
    rect: GridRect,
    velocity: [f64; 4],
}

impl ReflowItem {
    fn stationary(rect: GridRect) -> Self {
        Self {
            rect,
            velocity: [0.0; 4],
        }
    }

    fn advance(&mut self, target: GridRect, seconds: f64) -> bool {
        let speed = AppMotionSpeed::Standard;
        let mut moving = false;
        let rect = &mut self.rect;
        for ((value, end), velocity) in [
            (&mut rect.left, target.left),
            (&mut rect.top, target.top),
            (&mut rect.width, target.width),
            (&mut rect.height, target.height),
        ]
        .into_iter()
        .zip(&mut self.velocity)
        {
            if *value == end && *velocity == 0.0 {
                continue;
            }
            let (position, rate) = sample_spring(
                *value,
                end,
                *velocity,
                speed.spatial_stiffness(),
                speed.spatial_damping_ratio(),
                seconds,
            );
            if (position - end).abs() <= MOTION_DISTANCE_EPSILON
                && rate.abs() <= MOTION_VELOCITY_EPSILON
            {
                *value = end;
                *velocity = 0.0;
            } else {
                *value = position;
                *velocity = rate;
                moving = true;
            }
        }
        moving
    }

    fn visible(self) -> GridRect {
        GridRect {
            width: self.rect.width.max(0.0),
            height: self.rect.height.max(0.0),
            ..self.rect
        }
    }
}

/// Controlled grid retaining keyed item geometry across layout changes.
/// Call `advance` on animation ticks and remount `view` in the same UiTree.
#[derive(Debug, Clone)]
pub struct AppResponsiveGrid {
    pub config: AppResponsiveGridConfig,
    pub touch_scroll: AppGridTouchScroll,
    /// Keep fixed-duration sampling for historical captures.
    pub reference_motion: bool,
    motion: Vec<ReflowItem>,
    from: Option<AppResponsiveGridLayout>,
    to: Option<AppResponsiveGridLayout>,
    column_inputs: Option<ColumnInputs>,
    keyed_from: Option<HashMap<Key, GridRect>>,
    keys: Vec<Key>,
    sized: bool,
    text_scale: Option<f64>,
    progress: f64,
    elapsed: Duration,
}
impl AppResponsiveGrid {
    pub fn new(config: AppResponsiveGridConfig) -> Self {
        let reflow_duration = config.reflow_duration;
        Self {
            config,
            touch_scroll: AppGridTouchScroll::default(),
            reference_motion: false,
            motion: Vec::new(),
            from: None,
            to: None,
            column_inputs: None,
            keyed_from: None,
            keys: Vec::new(),
            sized: false,
            text_scale: None,
            progress: 1.0,
            elapsed: reflow_duration,
        }
    }
    /// `item_sizing` supplies one entry per child when individually sized.
    pub fn layout(
        &mut self,
        available_width: f64,
        item_count: usize,
        item_sizing: Option<&[AppResponsiveGridItemSizing]>,
        text_scale: f64,
        rtl: bool,
        reduce_motion: bool,
    ) -> AppResponsiveGridLayout {
        self.reflow(
            available_width,
            item_count,
            item_sizing,
            text_scale,
            rtl,
            reduce_motion,
            None,
        )
    }

    /// Keyed variant: sorting, filtering and insertion move the same identity
    /// instead of assigning item A's animation to item B by index.
    pub fn layout_keyed(
        &mut self,
        available_width: f64,
        keys: &[Key],
        item_sizing: Option<&[AppResponsiveGridItemSizing]>,
        text_scale: f64,
        rtl: bool,
        reduce_motion: bool,
    ) -> AppResponsiveGridLayout {
        let keys = keys.to_vec();
        self.reflow(
            available_width,
            keys.len(),
            item_sizing,
            text_scale,
            rtl,
            reduce_motion,
            Some(keys),
        )
    }

    /// Mount all supplied children under a scrollable viewport. Each child's
    /// existing key is its stable identity and must remain unique in the tree.
    /// The host supplies the actual available viewport and schedules ticks.
    pub fn view(
        &mut self,
        key: impl Into<Key>,
        children: Vec<View>,
        item_sizing: Option<&[AppResponsiveGridItemSizing]>,
        options: AppResponsiveGridViewOptions,
    ) -> View {
        let key = key.into();
        let keys = children
            .iter()
            .map(|child| child.key.clone())
            .collect::<Vec<_>>();
        let layout = self.layout_keyed(
            f64::from(options.viewport.width),
            &keys,
            item_sizing,
            options.text_scale,
            options.rtl,
            options.reduce_motion,
        );
        let content = self.content_view(&key, children, &layout, options.viewport.width);
        View::new(key, Widget::Scroll)
            .with_semantic_role(Role::ScrollView)
            .with_layout(Layout {
                width: Some(options.viewport.width),
                height: Some(options.viewport.height),
                ..Layout::default()
            })
            .with_children([content])
    }

    /// Reuse a measured layout when the enclosing page owns the scrollbar.
    /// Mounting must not retarget an in-flight reflow or change item identities.
    pub fn content_view(
        &self,
        key: &str,
        children: Vec<View>,
        layout: &AppResponsiveGridLayout,
        width: f32,
    ) -> View {
        let padding = self.config.padding;
        let content_height = padding.top + layout.scroll_extent + padding.bottom;
        let items = children
            .into_iter()
            .zip(&layout.item_rects)
            .map(|(mut child, rect)| {
                child.layout.width = Some(rect.width as f32);
                child.layout.height = Some(rect.height as f32);
                child.layout.grow = 0.0;
                child.layout.absolute = Some(AbsolutePosition {
                    left: (padding.left + rect.left) as f32,
                    top: (padding.top + rect.top) as f32,
                });
                child
            });
        View::group(format!("{key}:content"), items).with_layout(Layout {
            width: Some(width),
            height: Some(content_height as f32),
            ..Layout::default()
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn reflow(
        &mut self,
        available_width: f64,
        item_count: usize,
        item_sizing: Option<&[AppResponsiveGridItemSizing]>,
        text_scale: f64,
        rtl: bool,
        reduce_motion: bool,
        keys: Option<Vec<Key>>,
    ) -> AppResponsiveGridLayout {
        let c = &self.config;
        assert!(
            c.min_columns >= 1
                && c.max_columns >= c.min_columns
                && c.min_item_width > 0.0
                && c.max_item_width >= c.min_item_width
                && c.hysteresis >= 0.0
        );
        if let Some(sizes) = item_sizing {
            assert_eq!(sizes.len(), item_count);
        }
        let width = (available_width - c.padding.horizontal()).max(0.0);
        let scale = if c.scale_with_text {
            text_scale.max(1.0)
        } else {
            1.0
        };
        let layout = if let Some(sizes) = item_sizing {
            self.column_inputs = None;
            let scaled: Vec<_> = sizes.iter().map(|item| item.scaled(scale)).collect();
            sized_layout(
                width,
                &scaled,
                c.item_extent * scale,
                c.cross_axis_spacing,
                c.main_axis_spacing,
                c.max_columns,
                rtl,
            )
        } else {
            let inputs = ColumnInputs {
                width,
                min_item_width: c.min_item_width * scale,
                max_item_width: c.max_item_width * scale,
                spacing: c.cross_axis_spacing,
                min_columns: c.min_columns,
                max_columns: c.max_columns,
                hysteresis: c.hysteresis,
            };
            // A retained page can rebuild without a resize. Applying the
            // transition thresholds then can undo the initial column count.
            let columns = match (&self.to, self.column_inputs) {
                (Some(previous), Some(old)) if old == inputs => previous.columns,
                (Some(previous), Some(_)) => resolve_adaptive_column_count_from(
                    width,
                    previous.columns,
                    inputs.min_item_width,
                    inputs.max_item_width,
                    c.hysteresis,
                    c.cross_axis_spacing,
                    c.min_columns,
                    c.max_columns,
                ),
                _ => resolve_adaptive_column_count(
                    width,
                    inputs.min_item_width,
                    inputs.max_item_width,
                    c.cross_axis_spacing,
                    c.min_columns,
                    c.max_columns,
                ),
            };
            self.column_inputs = Some(inputs);
            uniform_layout(
                width,
                item_count,
                columns,
                c.item_extent * scale,
                c.cross_axis_spacing,
                c.main_axis_spacing,
                rtl,
            )
        };
        let keyed = keys.is_some();
        let keyed_changed = keys.as_ref().is_some_and(|next| self.keys != *next);
        let rearranged = keyed_changed
            || self.to.as_ref().is_some_and(|old| {
                old.columns != layout.columns
                    || old.row_starts != layout.row_starts
                    || self.sized != item_sizing.is_some()
            });
        let text_changed = self.text_scale.is_some_and(|old| old != scale);
        let physical =
            !self.reference_motion && c.reflow_duration == AppMotionTokens::GRID_REFLOW_DURATION;
        if text_changed || reduce_motion || c.reflow_duration.is_zero() {
            self.motion.clear();
            self.from = None;
            self.keyed_from = None;
            self.progress = 1.0;
            self.elapsed = c.reflow_duration;
        } else if physical && (rearranged || self.progress < 1.0) {
            if let Some(visible) = self.visible_layout() {
                let old_indices: HashMap<_, _> = self
                    .keys
                    .iter()
                    .enumerate()
                    .map(|(i, key)| (key, i))
                    .collect();
                self.motion = layout
                    .item_rects
                    .iter()
                    .enumerate()
                    .map(|(index, target)| {
                        let old = match &keys {
                            Some(keys) => old_indices.get(&keys[index]).copied(),
                            None => Some(index),
                        };
                        old.and_then(|i| {
                            self.motion.get(i).copied().or_else(|| {
                                visible
                                    .item_rects
                                    .get(i)
                                    .copied()
                                    .map(ReflowItem::stationary)
                            })
                        })
                        .unwrap_or_else(|| ReflowItem::stationary(*target))
                    })
                    .collect();
                if self
                    .motion
                    .iter()
                    .zip(&layout.item_rects)
                    .all(|(item, target)| item.rect == *target && item.velocity == [0.0; 4])
                {
                    self.motion.clear();
                }
            }
            self.progress = 1.0;
            self.from = None;
            self.keyed_from = None;
        } else if !physical && (rearranged || !self.motion.is_empty()) {
            if keyed {
                self.keyed_from = self.keyed_visible();
                self.from = None;
                self.progress = if self.keyed_from.is_some() { 0.0 } else { 1.0 };
                self.elapsed = if self.keyed_from.is_some() {
                    Duration::ZERO
                } else {
                    c.reflow_duration
                };
            } else {
                self.from = self.visible_layout();
                self.keyed_from = None;
                self.progress = 0.0;
                self.elapsed = Duration::ZERO;
            }
        }
        if !physical {
            self.motion.clear();
        }
        self.to = Some(layout.clone());
        match keys {
            Some(keys) => self.keys = keys,
            None => self.keys.clear(),
        }
        self.sized = item_sizing.is_some();
        self.text_scale = Some(scale);
        layout
    }
    fn keyed_visible(&self) -> Option<HashMap<Key, GridRect>> {
        let layout = self.visible_layout()?;
        if self.keys.len() != layout.item_rects.len() {
            return None;
        }
        Some(
            self.keys
                .iter()
                .cloned()
                .zip(layout.item_rects.iter().copied())
                .collect(),
        )
    }
    pub fn advance(&mut self, elapsed: Duration) -> Option<AppResponsiveGridLayout> {
        if !self.motion.is_empty() {
            let targets = &self.to.as_ref()?.item_rects;
            let mut moving = false;
            for (item, target) in self.motion.iter_mut().zip(targets) {
                moving |= item.advance(*target, elapsed.as_secs_f64());
            }
            if !moving {
                self.motion.clear();
            }
        } else if self.progress < 1.0 {
            let duration = self.config.reflow_duration;
            if duration.is_zero() {
                self.progress = 1.0;
                self.elapsed = Duration::ZERO;
            } else {
                self.elapsed = self.elapsed.saturating_add(elapsed);
                self.progress =
                    (self.elapsed.as_micros() as f64 / 1_000_000.0) / duration.as_secs_f64();
                if self.elapsed >= duration {
                    self.progress = 1.0;
                }
            }
        }
        self.visible_layout()
    }
    pub fn target_layout(&self) -> Option<&AppResponsiveGridLayout> {
        self.to.as_ref()
    }
    pub fn is_animating(&self) -> bool {
        !self.motion.is_empty() || self.progress < 1.0
    }
    pub fn visible_layout(&self) -> Option<AppResponsiveGridLayout> {
        let mut to = self.to.clone()?;
        if !self.motion.is_empty() {
            for (rect, item) in to.item_rects.iter_mut().zip(&self.motion) {
                *rect = item.visible();
            }
            to.item_width = to.item_rects.first().map_or(0.0, |rect| rect.width);
            return Some(to);
        }
        if self.progress >= 1.0 {
            return Some(to);
        }
        let t = AppMotionTokens::grid_reflow()
            .curve
            .transform(self.progress);
        if let Some(from) = &self.keyed_from {
            for (index, key) in self.keys.iter().enumerate() {
                if let (Some(old), Some(rect)) = (from.get(key), to.item_rects.get_mut(index)) {
                    *rect = old.lerp(*rect, t);
                }
            }
        } else if let Some(from) = &self.from {
            for (index, rect) in to.item_rects.iter_mut().enumerate() {
                if let Some(old) = from.item_rects.get(index) {
                    *rect = old.lerp(*rect, t);
                }
            }
        }
        to.item_width = to.item_rects.first().map_or(0.0, |r| r.width);
        Some(to)
    }

    /// Target geometry and current visible geometry for each keyed item.
    /// Callers lay out at the target rect and apply the visual geometry locally.
    pub fn visual_items(&self) -> impl Iterator<Item = (&Key, GridRect, GridRect)> {
        let to = self.to.as_ref();
        let animated = self.progress < 1.0;
        let t = if animated {
            AppMotionTokens::grid_reflow()
                .curve
                .transform(self.progress)
        } else {
            1.0
        };
        self.keys
            .iter()
            .enumerate()
            .filter_map(move |(index, key)| {
                let target = *to?.item_rects.get(index)?;
                let visual = if let Some(item) = self.motion.get(index) {
                    item.visible()
                } else if !animated {
                    target
                } else if let Some(from) = self.keyed_from.as_ref().and_then(|from| from.get(key)) {
                    from.lerp(target, t)
                } else {
                    target
                };
                Some((key, target, visual))
            })
    }

    /// Keep target View geometry stable. Width or height changes update only the
    /// affected item's layout constraint so text is measured again; equal-size
    /// position changes use a paint-only offset.
    pub fn apply_visual_geometry(&self, tree: &mut UiTree) -> Result<(), UiError> {
        let padding = self.config.padding;
        for (key, target, visual) in self.visual_items() {
            if visual.width == target.width && visual.height == target.height {
                tree.set_surface_paint_frame(key, None, None)?;
                tree.set_visual_offset(
                    key,
                    (visual.left - target.left) as f32,
                    (visual.top - target.top) as f32,
                )?;
                tree.set_node_layout_rect(
                    key,
                    (padding.left + target.left) as f32,
                    (padding.top + target.top) as f32,
                    target.width as f32,
                    target.height as f32,
                )?;
            } else {
                tree.set_visual_offset(key, 0.0, 0.0)?;
                // Flutter keeps the sliver item at its target slot and records
                // the card in that item's paint layer: Transform.translate
                // shifts the child offset by the reflow delta, while the fill
                // uses the animated size. Painting the surface in that local
                // frame preserves the fractional edge coverage of the layer.
                let origin_x = (padding.left + target.left) as f32;
                let origin_y = (padding.top + target.top) as f32;
                let delta_x = (visual.left - target.left) as f32;
                let delta_y = (visual.top - target.top) as f32;
                let width = visual.width as f32;
                let height = visual.height as f32;
                tree.set_node_layout_rect(
                    key,
                    origin_x + delta_x,
                    origin_y + delta_y,
                    width,
                    height,
                )?;
                tree.set_surface_paint_frame(
                    key,
                    Some((origin_x, origin_y)),
                    Some(Bounds::new(delta_x, delta_y, width, height)),
                )?;
            }
        }
        Ok(())
    }
}

fn uniform_layout(
    width: f64,
    count: usize,
    columns: usize,
    extent: f64,
    cross: f64,
    main: f64,
    rtl: bool,
) -> AppResponsiveGridLayout {
    let item_width = resolve_adaptive_item_width(width, columns, cross);
    let item_rects: Vec<_> = (0..count)
        .map(|i| {
            let x = (i % columns) as f64 * (item_width + cross);
            GridRect::new(
                if rtl { width - item_width - x } else { x },
                (i / columns) as f64 * (extent + main),
                item_width,
                extent,
            )
        })
        .collect();
    let scroll_extent = item_rects.last().map_or(0.0, |r| r.bottom());
    AppResponsiveGridLayout {
        columns,
        item_width,
        item_rects,
        row_starts: (0..count).step_by(columns).collect(),
        scroll_extent,
    }
}

fn fit_row(row: &[AppResponsiveGridItemSizing], space: f64, viewport: f64) -> Vec<f64> {
    let mins: Vec<_> = row
        .iter()
        .map(|item| item.min_width.min(viewport))
        .collect();
    let maxs: Vec<_> = row
        .iter()
        .map(|item| item.max_width.min(viewport))
        .collect();
    let mut widths: Vec<_> = row
        .iter()
        .enumerate()
        .map(|(i, item)| item.preferred_width.min(viewport).clamp(mins[i], maxs[i]))
        .collect();
    for _ in 0..=row.len() {
        let delta = space - widths.iter().sum::<f64>();
        if delta.abs() < 0.0001 {
            break;
        }
        let active: Vec<_> = (0..row.len())
            .filter(|&i| {
                if delta > 0.0 {
                    widths[i] < maxs[i]
                } else {
                    widths[i] > mins[i]
                }
            })
            .collect();
        if active.is_empty() {
            break;
        }
        let total_flex: f64 = active.iter().map(|&i| row[i].flex).sum();
        for i in active {
            widths[i] = (widths[i] + delta * row[i].flex / total_flex).clamp(mins[i], maxs[i]);
        }
    }
    widths
}

fn sized_layout(
    width: f64,
    sizes: &[AppResponsiveGridItemSizing],
    extent: f64,
    cross: f64,
    main: f64,
    max_columns: usize,
    rtl: bool,
) -> AppResponsiveGridLayout {
    let mut rects = Vec::with_capacity(sizes.len());
    let mut starts = Vec::new();
    let (mut y, mut start, mut max_count) = (0.0, 0, 1);
    while start < sizes.len() {
        let (mut count, mut best_score, mut selected) = (1, f64::INFINITY, Vec::new());
        for n in 1..=max_columns.min(sizes.len() - start) {
            let row = &sizes[start..start + n];
            let space = (width - cross * (n - 1) as f64).max(0.0);
            let minimum: f64 = row.iter().map(|item| item.min_width.min(width)).sum();
            if n > 1 && minimum > space {
                break;
            }
            let widths = fit_row(row, space, width);
            let score: f64 = row
                .iter()
                .zip(&widths)
                .map(|(item, value)| {
                    let preferred = item.preferred_width.min(width);
                    if preferred == 0.0 {
                        0.0
                    } else {
                        (value - preferred).abs() / preferred
                    }
                })
                .sum();
            let score = score / n as f64
                + if width == 0.0 {
                    0.0
                } else {
                    (space - widths.iter().sum::<f64>()) / width
                };
            if score < best_score {
                best_score = score;
                count = n;
                selected = widths;
            }
        }
        starts.push(start);
        max_count = max_count.max(count);
        let (mut x, mut row_height): (f64, f64) = (0.0, 0.0);
        for i in 0..count {
            let spec = sizes[start + i];
            let card_width = selected[i];
            let height = spec
                .height
                .unwrap_or_else(|| spec.aspect_ratio.map_or(extent, |ratio| card_width / ratio));
            rects.push(GridRect::new(
                if rtl { width - x - card_width } else { x },
                y,
                card_width,
                height,
            ));
            x += card_width + cross;
            row_height = row_height.max(height);
        }
        y += row_height + main;
        start += count;
    }
    AppResponsiveGridLayout {
        columns: max_count,
        item_width: rects.first().map_or(0.0, |r| r.width),
        scroll_extent: if rects.is_empty() { 0.0 } else { y - main },
        item_rects: rects,
        row_starts: starts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> AppResponsiveGridConfig {
        AppResponsiveGridConfig {
            min_item_width: 100.0,
            max_item_width: 100.0,
            min_columns: 3,
            max_columns: 3,
            cross_axis_spacing: 0.0,
            main_axis_spacing: 0.0,
            padding: GridPadding::default(),
            item_extent: 50.0,
            ..AppResponsiveGridConfig::default()
        }
    }

    fn keys(order: &[&str]) -> Vec<Key> {
        order.iter().map(|key| Key::from(*key)).collect()
    }

    #[test]
    fn keyed_reflow_reversal_preserves_screen_velocity() {
        let mut grid = AppResponsiveGrid::new(config());
        let original = keys(&["a", "b", "c"]);
        grid.layout_keyed(300.0, &original, None, 1.0, false, false);
        grid.layout_keyed(300.0, &keys(&["c", "a", "b"]), None, 1.0, false, false);
        let before = grid.advance(Duration::from_millis(70)).unwrap().item_rects[0];
        grid.layout_keyed(300.0, &original, None, 1.0, false, false);
        assert_eq!(grid.visible_layout().unwrap().item_rects[2], before);
        let next = grid.advance(Duration::from_millis(4)).unwrap().item_rects[2];
        assert!(next.left < before.left);
        grid.layout_keyed(300.0, &original, None, 1.0, false, true);
        assert!(!grid.is_animating());
        assert_eq!(grid.visible_layout().unwrap().item_rects[2].left, 200.0);
    }

    #[test]
    fn keyed_reflow_moves_the_same_item_after_sorting() {
        let mut grid = AppResponsiveGrid::new(config());

        grid.layout_keyed(300.0, &keys(&["a", "b", "c"]), None, 1.0, false, false);
        assert_eq!(grid.visible_layout().unwrap().item_rects[2].left, 200.0);

        grid.layout_keyed(300.0, &keys(&["c", "a", "b"]), None, 1.0, false, false);
        let midway = grid.advance(Duration::from_millis(130)).unwrap();
        assert!(
            midway.item_rects[0].left > 0.0,
            "c keeps moving from its real bounds"
        );
        assert!(
            midway.item_rects[2].left > 0.0,
            "b keeps moving from its real bounds"
        );
        let settled = grid.advance(Duration::from_secs(2)).unwrap();
        assert_eq!(settled.item_rects[0].left, 0.0);
        assert_eq!(settled.item_rects[2].left, 200.0);

        grid.layout_keyed(300.0, &keys(&["c", "a", "d"]), None, 1.0, false, false);
        let entering = grid.visible_layout().unwrap();
        assert_eq!(
            entering.item_rects[2].left, 200.0,
            "new key starts at its layout target"
        );
    }

    #[test]
    fn responsive_view_keeps_keyed_state_during_interrupted_resize() {
        use ui_core::{ButtonStyle, Command, Input, Phase, Size, UiTree, View, Widget};

        let mut grid = AppResponsiveGrid::new(AppResponsiveGridConfig {
            min_item_width: 100.0,
            max_item_width: 140.0,
            hysteresis: 0.0,
            min_columns: 1,
            max_columns: 4,
            cross_axis_spacing: 10.0,
            main_axis_spacing: 10.0,
            padding: GridPadding::new(10.0, 10.0, 10.0, 10.0),
            item_extent: 80.0,
            ..AppResponsiveGridConfig::default()
        });
        let mut tree = UiTree::default();
        let mut order: Vec<_> = (0..12).collect();
        let mount = |grid: &mut AppResponsiveGrid,
                     tree: &mut UiTree,
                     width: f32,
                     order: &[usize],
                     value: &str,
                     reduce_motion: bool| {
            let items = order
                .iter()
                .map(|index| {
                    let key = format!("grid-item-{index}");
                    if *index == 2 {
                        View::new(
                            key,
                            Widget::Input {
                                label: "Draft".into(),
                                value: value.into(),
                                hint: String::new(),
                                multiline: false,
                            },
                        )
                    } else {
                        View::button(key, format!("Item {index}"), ButtonStyle::Filled)
                    }
                })
                .collect::<Vec<_>>();
            let options = AppResponsiveGridViewOptions {
                viewport: Size::new(width, 160.0),
                text_scale: 1.0,
                rtl: false,
                reduce_motion,
            };
            tree.reconcile(View::group(
                "host",
                [grid.view("grid", items, None, options)],
            ))
            .unwrap();
            grid.apply_visual_geometry(tree).unwrap();
            tree.layout(Size::new(width, 160.0), |_, _, _| Size::new(32.0, 18.0))
                .unwrap();
            tree.snapshot(0)
        };
        let initial = mount(&mut grid, &mut tree, 600.0, &order, "draft", false);
        assert_eq!(grid.target_layout().unwrap().columns, 4);
        let field = initial
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        let field_id = field.id;
        tree.input(Input::PointerButton {
            x: field.bounds.x + 5.0,
            y: field.bounds.y + 5.0,
            phase: Phase::Down,
        });
        tree.input(Input::PointerButton {
            x: field.bounds.x + 5.0,
            y: field.bounds.y + 5.0,
            phase: Phase::Up,
        });
        assert_eq!(
            tree.input(Input::Text("!".into())),
            Some(Command::ChangeText {
                key: "grid-item-2".into(),
                value: "draft!".into(),
            })
        );
        mount(&mut grid, &mut tree, 600.0, &order, "draft!", false);
        tree.input(Input::SetTextSelection {
            anchor: 1,
            caret: 3,
        });
        tree.scroll_node("grid", 20.0).unwrap();
        tree.layout(Size::new(600.0, 160.0), |_, _, _| Size::new(32.0, 18.0))
            .unwrap();
        let before = tree.snapshot(0);
        let before_item = before
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        assert!(before_item.focused);
        assert_eq!(before_item.selection, Some([1, 3]));
        assert_eq!(
            before
                .nodes
                .iter()
                .find(|node| node.key == "grid")
                .unwrap()
                .scroll_dp,
            20.0
        );
        let original_bounds = before_item.bounds;

        let start = mount(&mut grid, &mut tree, 420.0, &order, "draft!", false);
        assert_eq!(grid.target_layout().unwrap().columns, 3);
        assert_eq!(
            start
                .nodes
                .iter()
                .find(|node| node.key == "grid-item-2")
                .unwrap()
                .bounds,
            original_bounds
        );
        grid.advance(Duration::from_millis(65));
        let moving = mount(&mut grid, &mut tree, 420.0, &order, "draft!", false);
        let moving_bounds = moving
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap()
            .bounds;
        let moving_node = moving
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        let (_, moving_target, moving_visual) = grid
            .visual_items()
            .find(|(key, _, _)| key.as_str() == "grid-item-2")
            .unwrap();
        assert_eq!(
            moving_node.surface_fill_origin,
            Some((
                (10.0 + moving_target.left) as f32,
                (10.0 + moving_target.top) as f32
            )),
            "the surface records in the item's target-slot layer"
        );
        assert_eq!(
            moving_node.surface_fill_bounds,
            Some(Bounds::new(
                (moving_visual.left - moving_target.left) as f32,
                (moving_visual.top - moving_target.top) as f32,
                moving_visual.width as f32,
                moving_visual.height as f32,
            )),
            "the local surface rectangle uses the reflow delta and animated size"
        );
        let moving_rect = grid.visible_layout().unwrap().item_rects[2];
        assert_ne!(moving_bounds, original_bounds);
        let interrupted = mount(&mut grid, &mut tree, 280.0, &order, "draft!", false);
        assert_eq!(grid.target_layout().unwrap().columns, 2);
        assert_eq!(
            grid.visible_layout().unwrap().item_rects[2],
            moving_rect,
            "retargeting preserves the exact visual rect at progress zero"
        );
        assert_eq!(
            interrupted
                .nodes
                .iter()
                .find(|node| node.key == "grid-item-2")
                .unwrap()
                .id,
            field_id
        );

        order.rotate_left(1);
        let sorted = mount(&mut grid, &mut tree, 280.0, &order, "draft!", false);
        let field = sorted
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        assert_eq!(field.id, field_id);
        assert_eq!(
            grid.visual_items()
                .find(|(key, _, _)| key.as_str() == "grid-item-2")
                .unwrap()
                .2,
            moving_rect
        );
        assert!(field.focused);
        assert_eq!(field.selection, Some([1, 3]));
        assert_eq!(
            sorted
                .nodes
                .iter()
                .find(|node| node.key == "grid")
                .unwrap()
                .scroll_dp,
            20.0
        );

        let reduced = mount(&mut grid, &mut tree, 600.0, &order, "draft!", true);
        assert_eq!(grid.target_layout().unwrap().columns, 4);
        let field = reduced
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        assert_eq!(field.id, field_id);
        assert!(field.focused);
        assert_eq!(field.selection, Some([1, 3]));
        assert_eq!(field.surface_fill_origin, None);
        assert_eq!(field.surface_fill_bounds, None);
        assert_eq!(grid.visible_layout(), grid.target_layout().cloned());
    }

    #[test]
    fn same_size_keyed_reorder_uses_paint_offsets_and_standard_overshoot() {
        use ui_core::{ButtonStyle, Size, UiTree, View};

        let mut grid = AppResponsiveGrid::new(config());
        let mut tree = UiTree::default();
        let mount = |grid: &mut AppResponsiveGrid, tree: &mut UiTree, order: &[&str]| {
            let children = order
                .iter()
                .map(|key| View::button(*key, *key, ButtonStyle::Filled))
                .collect();
            tree.reconcile(View::group(
                "host",
                [grid.view(
                    "grid",
                    children,
                    None,
                    AppResponsiveGridViewOptions {
                        viewport: Size::new(300.0, 120.0),
                        text_scale: 1.0,
                        rtl: false,
                        reduce_motion: false,
                    },
                )],
            ))
            .unwrap();
            grid.apply_visual_geometry(tree).unwrap();
            tree.layout(Size::new(300.0, 120.0), |_, _, _| Size::new(20.0, 16.0))
                .unwrap();
        };
        mount(&mut grid, &mut tree, &["a", "b", "c"]);
        mount(&mut grid, &mut tree, &["c", "a", "b"]);

        let initial = tree.snapshot(1);
        let node = |frame: &ui_core::Snapshot, key: &str| {
            frame
                .nodes
                .iter()
                .find(|node| node.key == key)
                .unwrap()
                .clone()
        };
        let c = node(&initial, "c");
        let a = node(&initial, "a");
        assert_eq!(c.bounds.x, 0.0, "layout stays at sorted target");
        assert_eq!(
            c.visual_bounds.unwrap().x,
            200.0,
            "paint remains at old position"
        );
        assert_eq!(a.bounds.x, 100.0);
        assert_eq!(a.visual_bounds.unwrap().x, 0.0);
        assert!(tree.node_contains("c", 205.0, 25.0));
        assert!(!tree.node_contains("a", 205.0, 25.0));
        assert!(tree.node_contains("a", 5.0, 25.0));
        let c_id = c.id;

        grid.advance(Duration::from_millis(316));
        grid.apply_visual_geometry(&mut tree).unwrap();
        tree.layout(Size::new(300.0, 120.0), |_, _, _| Size::new(20.0, 16.0))
            .unwrap();
        let overshoot = tree.snapshot(2);
        let c_peak = node(&overshoot, "c");
        assert_eq!(c_peak.id, c_id);
        assert_eq!(c_peak.bounds.x, 0.0);
        assert!(
            c_peak.visual_offset.unwrap().x < 0.0,
            "standard spatial curve overshoots the target"
        );

        grid.advance(Duration::from_secs(2));
        grid.apply_visual_geometry(&mut tree).unwrap();
        tree.layout(Size::new(300.0, 120.0), |_, _, _| Size::new(20.0, 16.0))
            .unwrap();
        let settled = tree.snapshot(3);
        let c_done = node(&settled, "c");
        assert_eq!(c_done.id, c_id);
        assert_eq!(c_done.bounds.x, 0.0);
        assert_eq!(c_done.visual_bounds, None);
        assert_eq!(c_done.visual_offset, None);
        assert!(!grid.is_animating());
    }

    #[test]
    fn responsive_view_paints_overflow_without_hitting_outside_viewport() {
        use ui_core::{ButtonStyle, Command, Input, Phase, Size, UiTree, View};

        let mut grid = AppResponsiveGrid::new(AppResponsiveGridConfig {
            min_item_width: 100.0,
            max_item_width: 140.0,
            hysteresis: 0.0,
            max_columns: 4,
            cross_axis_spacing: 10.0,
            main_axis_spacing: 10.0,
            padding: GridPadding::new(10.0, 10.0, 10.0, 10.0),
            item_extent: 80.0,
            ..AppResponsiveGridConfig::default()
        });
        let mut tree = UiTree::default();
        let mount = |grid: &mut AppResponsiveGrid, tree: &mut UiTree, width: f32| {
            let children = (0..6)
                .map(|index| {
                    View::button(
                        format!("grid-item-{index}"),
                        format!("Item {index}"),
                        ButtonStyle::Filled,
                    )
                })
                .collect();
            let options = AppResponsiveGridViewOptions {
                viewport: Size::new(width, 300.0),
                text_scale: 1.0,
                rtl: false,
                reduce_motion: false,
            };
            tree.reconcile(View::group(
                "host",
                [grid.view("grid", children, None, options)],
            ))
            .unwrap();
            grid.apply_visual_geometry(tree).unwrap();
            tree.layout(Size::new(600.0, 300.0), |_, _, _| Size::new(32.0, 18.0))
                .unwrap();
            tree.snapshot(0)
        };
        mount(&mut grid, &mut tree, 600.0);
        mount(&mut grid, &mut tree, 420.0);
        grid.advance(Duration::from_millis(65));
        let frame = mount(&mut grid, &mut tree, 420.0);
        let item = frame
            .nodes
            .iter()
            .find(|node| node.key == "grid-item-2")
            .unwrap();
        assert!(item.bounds.x < 419.0 && item.bounds.right() > 421.0);
        assert_eq!(
            item.clip.right(),
            420.0,
            "the scroll viewport keeps clipping"
        );
        tree.input(Input::PointerButton {
            x: 419.0,
            y: 20.0,
            phase: Phase::Down,
        });
        assert_eq!(
            tree.input(Input::PointerButton {
                x: 419.0,
                y: 20.0,
                phase: Phase::Up
            }),
            Some(Command::Click {
                key: "grid-item-2".into()
            })
        );
        tree.input(Input::PointerButton {
            x: 421.0,
            y: 20.0,
            phase: Phase::Down,
        });
        assert_eq!(
            tree.input(Input::PointerButton {
                x: 421.0,
                y: 20.0,
                phase: Phase::Up
            }),
            None
        );
    }
}
