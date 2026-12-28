//! Data-domain extension components: virtualized rows, pagination and timeline.
//!
//! All sizes are logical dp and never scale with the screen. Callers own the
//! row/item data and their stable keys; these models only render the current
//! window and report requested changes without mutating external state.

use std::ops::Range;
mod description;
pub use description::{AppDescriptionList, DescriptionCell, DescriptionSize};
mod chart;
mod timeline_chart;
mod timeline_scale;
pub use time::UtcOffset;
pub use timeline_chart::{
    AppTimelineAxis, AppTimelineChart, AppTimelineMark, AppTimelineSeries, AppTimelineSpan,
};
pub use timeline_scale::TimelineScale;
mod grid;
mod tree_view;
pub use chart::{AppChart, AppPlotGaps, AppPlotIndex, AppPlotKind, AppPlotSeries};
#[cfg(test)]
#[path = "../../../test/longterm/c_plus_charts.rs"]
mod plus_charts;
#[cfg(test)]
#[path = "../../../test/longterm/c_plus_content.rs"]
mod plus_content;
pub use grid::{AppDataGrid, AppGridColumn, AppGridEvent, AppGridRow};
pub use tree_view::{AppTreeEvent, AppTreeItem, AppTreeSelect, AppTreeSelectEvent, AppTreeView};

#[cfg(test)]
#[path = "../../../test/longterm/c_plus_navigation.rs"]
mod plus_navigation;
use ui_core::{
    AbsolutePosition, ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, View,
    Widget,
};

/// Fixed-extent virtualizer for large data sets. `view` builds only the rows in
/// [`AppDataList::visible_range`], so 10 000 items never materialize at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppDataList {
    pub row_height: f64,
    pub overscan: usize,
}

impl AppDataList {
    pub fn new(row_height: f64, overscan: usize) -> Self {
        Self {
            row_height,
            overscan,
        }
    }

    /// Half-open index range of rows intersecting the viewport, padded by
    /// `overscan` rows on both sides and clamped to `total`.
    pub fn visible_range(&self, total: usize, scroll_dp: f64, viewport_dp: f64) -> Range<usize> {
        if total == 0 || self.row_height <= 0.0 || viewport_dp <= 0.0 {
            return 0..0;
        }
        let max_scroll = (total as f64 * self.row_height - viewport_dp).max(0.0);
        let scroll = scroll_dp.clamp(0.0, max_scroll);
        let first = (scroll / self.row_height).floor() as usize;
        let last = ((scroll + viewport_dp) / self.row_height).ceil() as usize;
        let first = first.saturating_sub(self.overscan);
        let last = last.saturating_add(self.overscan).min(total);
        first.min(last)..last
    }

    /// Scroll root with rows absolutely placed at their true scroll positions.
    /// Only visible + overscan rows are built; the caller's `build_row` owns
    /// each row's stable key.
    pub fn view(
        &self,
        key: &str,
        total: usize,
        scroll_dp: f64,
        viewport_dp: f64,
        build_row: impl Fn(usize) -> View,
    ) -> View {
        self.build(key, total, scroll_dp, viewport_dp, None, build_row)
    }

    /// Width-constrained variant for hosts that know the viewport width. Rows
    /// stretch to `width_dp` instead of inheriting intrinsic content width.
    pub fn view_sized(
        &self,
        key: &str,
        total: usize,
        scroll_dp: f64,
        viewport_dp: f64,
        width_dp: f64,
        build_row: impl Fn(usize) -> View,
    ) -> View {
        self.build(
            key,
            total,
            scroll_dp,
            viewport_dp,
            Some(width_dp),
            build_row,
        )
    }

    fn build(
        &self,
        key: &str,
        total: usize,
        scroll_dp: f64,
        viewport_dp: f64,
        width_dp: Option<f64>,
        build_row: impl Fn(usize) -> View,
    ) -> View {
        let range = self.visible_range(total, scroll_dp, viewport_dp);
        let rows: Vec<View> = range
            .clone()
            .map(|index| {
                let mut row = build_row(index);
                row.layout.height = Some(self.row_height.max(0.0) as f32);
                row.layout.width = width_dp.map(|width| width.max(0.0) as f32);
                row.layout.grow = 0.0;
                row.layout.absolute = Some(AbsolutePosition {
                    left: 0.0,
                    top: (index as f64 * self.row_height.max(0.0)) as f32,
                });
                row
            })
            .collect();
        let content = View::group(format!("{key}:content"), rows).with_layout(Layout {
            height: Some((total as f64 * self.row_height.max(0.0)) as f32),
            width: width_dp.map(|width| width.max(0.0) as f32),
            ..Layout::default()
        });
        View::new(key, Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([content])
    }
}

/// Controlled 1-based page model. Events report the requested page; the host
/// owns the authoritative `page` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPagination {
    pub page: usize,
    pub page_size: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPaginationEvent {
    PageRequested(usize),
}

impl AppPagination {
    pub fn new(page: usize, page_size: usize, total: usize) -> Self {
        Self {
            page: page.max(1),
            page_size: page_size.max(1),
            total,
        }
    }

    pub fn page_count(&self) -> usize {
        if self.page_size == 0 {
            0
        } else {
            self.total.div_ceil(self.page_size)
        }
    }

    /// Clamp the stored page into `1..=page_count` (`0` when empty) and return it.
    pub fn clamp(&mut self) -> usize {
        self.page = self.current_page();
        self.page
    }

    fn current_page(&self) -> usize {
        match self.page_count() {
            0 => 0,
            count => self.page.clamp(1, count),
        }
    }

    /// None represents a collapsed run. A one-page gap keeps its page number.
    pub fn slots(&self, siblings: usize, boundaries: usize) -> Vec<Option<usize>> {
        let n = self.page_count();
        if n < 2 {
            return Vec::new();
        }
        let b = boundaries.min(n);
        let s = siblings.min(n);
        let page = self.current_page();
        if n <= b.saturating_add(s).saturating_mul(2).saturating_add(3) {
            return (1..=n).map(Some).collect();
        }
        let start = page.saturating_sub(s).clamp(b + 2, n - b - 2 * s - 1);
        let last = start + 2 * s;
        let mut slots: Vec<_> = (1..=b).map(Some).collect();
        slots.push((start == b + 2).then_some(b + 1));
        slots.extend((start..=last).map(Some));
        slots.push((last == n - b - 1).then_some(n - b));
        if b > 0 {
            slots.extend((n - b + 1..=n).map(Some));
        }
        slots
    }

    pub fn view(&self, key: &str) -> View {
        let count = self.page_count();
        let current = self.current_page();
        let previous =
            View::button(format!("{key}.prev"), "上一页", ButtonStyle::Text).disabled(current <= 1);
        let next = View::button(format!("{key}.next"), "下一页", ButtonStyle::Text)
            .disabled(current >= count);
        let mut children = vec![previous];
        // Keep disabled controls on the legacy empty-state surface.
        if count == 1 {
            return View::group(key, []);
        }
        for (i, slot) in self.slots(1, 1).into_iter().enumerate() {
            let cell = match slot {
                Some(page) => View::button(
                    format!("{key}.page.{page}"),
                    page.to_string(),
                    if page == current {
                        ButtonStyle::Tonal
                    } else {
                        ButtonStyle::Text
                    },
                )
                .with_semantic_selected(page == current),
                None => View::text(format!("{key}.gap.{i}"), "…", 14.).with_semantics_excluded(),
            };
            children.push(cell);
        }
        children.push(next);
        View::group(key, children).with_layout(Layout {
            direction: Direction::Wrap,
            gap: 4.,
            ..Default::default()
        })
    }

    /// Map an owned command to a page request. Clicking the current page,
    /// out-of-range page keys, and bounded prev/next yield `None`.
    pub fn event(&self, base_key: &str, command: &Command) -> Option<AppPaginationEvent> {
        let Command::Click { key } = command else {
            return None;
        };
        let count = self.page_count();
        let current = self.current_page();
        if key == &format!("{base_key}.prev") {
            return (current > 1).then(|| AppPaginationEvent::PageRequested(current - 1));
        }
        if key == &format!("{base_key}.next") {
            return (count > 0 && current < count)
                .then_some(AppPaginationEvent::PageRequested(current + 1));
        }
        let page: usize = key
            .strip_prefix(base_key)?
            .strip_prefix(".page.")?
            .parse()
            .ok()?;
        (page >= 1 && page <= count && page != current)
            .then_some(AppPaginationEvent::PageRequested(page))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTimelineState {
    Normal,
    Complete,
    Error,
}

impl AppTimelineState {
    pub fn color(self) -> ColorRole {
        match self {
            Self::Normal => ColorRole::OnSurfaceVariant,
            Self::Complete => ColorRole::Primary,
            Self::Error => ColorRole::Error,
        }
    }

    fn icon(self) -> MaterialIcon {
        match self {
            Self::Normal => MaterialIcon::HourglassEmptyRounded,
            Self::Complete => MaterialIcon::CheckCircleRounded,
            Self::Error => MaterialIcon::ErrorOutlineRounded,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppTimelineEntry {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub time: String,
    pub state: AppTimelineState,
}

/// Vertical timeline built from caller-keyed entries. Every node, title,
/// detail and time key derives from the entry key, so rebuilds keep identity.
pub struct AppTimeline;

impl AppTimeline {
    pub const TITLE_SIZE: f32 = 14.0;
    pub const DETAIL_SIZE: f32 = 13.0;
    pub const TIME_SIZE: f32 = 12.0;
    pub const ROW_GAP: f32 = 16.0;

    pub fn view(key: &str, entries: &[AppTimelineEntry]) -> View {
        let rows = entries.iter().map(|entry| {
            let entry_key = format!("{key}:{}", entry.key);
            let color = entry.state.color();
            let mut texts = Vec::with_capacity(3);
            texts.push(
                View::new(
                    format!("{entry_key}:title"),
                    Widget::Text {
                        text: entry.title.clone(),
                        size: Self::TITLE_SIZE,
                        color: ColorRole::OnSurface,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    min_height: 20.0,
                    ..Layout::default()
                }),
            );
            if !entry.detail.is_empty() {
                texts.push(View::new(
                    format!("{entry_key}:detail"),
                    Widget::Text {
                        text: entry.detail.clone(),
                        size: Self::DETAIL_SIZE,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                ));
            }
            texts.push(View::new(
                format!("{entry_key}:time"),
                Widget::Text {
                    text: entry.time.clone(),
                    size: Self::TIME_SIZE,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ));
            View::group(
                entry_key,
                [
                    View::new(
                        format!("{key}:{}:node", entry.key),
                        Widget::Icon {
                            icon: entry.state.icon(),
                            size: 20.0,
                            color,
                        },
                    )
                    .with_semantics_excluded(),
                    View::group(format!("{key}:{}:body", entry.key), texts).with_layout(Layout {
                        direction: Direction::Column,
                        gap: 2.0,
                        grow: 1.0,
                        ..Layout::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                ..Layout::default()
            })
        });
        View::group(key, rows).with_layout(Layout {
            direction: Direction::Column,
            gap: Self::ROW_GAP,
            padding: 16.0,
            ..Layout::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find(child, key))
    }

    fn collect_keys(view: &View, keys: &mut Vec<String>) {
        keys.push(view.key.clone());
        for child in &view.children {
            collect_keys(child, keys);
        }
    }

    fn click(key: &str) -> Command {
        Command::Click {
            key: key.to_owned(),
        }
    }

    #[test]
    fn data_list_builds_only_bounded_visible_rows() {
        let list = AppDataList::new(40.0, 2);
        let range = list.visible_range(10_000, 50_000.0, 400.0);
        assert_eq!(range, 1248..1262);
        assert!(range.end <= 10_000);
        assert!(range.len() <= 14);

        let built = Cell::new(0);
        let view = list.view("list", 10_000, 50_000.0, 400.0, |index| {
            built.set(built.get() + 1);
            View::text(format!("list:row:{index}"), format!("row {index}"), 14.0)
        });
        assert!(matches!(view.widget, Widget::Scroll));
        assert_eq!(built.get(), range.len());
        assert!(built.get() < 20);

        let content = &view.children[0];
        assert_eq!(content.key, "list:content");
        assert_eq!(content.children.len(), range.len());
        assert_eq!(content.layout.height, Some((10_000.0 * 40.0) as f32));
        let first = &content.children[0];
        assert_eq!(first.key, format!("list:row:{}", range.start));
        assert_eq!(first.layout.height, Some(40.0));
        assert_eq!(
            first.layout.absolute,
            Some(AbsolutePosition {
                left: 0.0,
                top: (range.start as f64 * 40.0) as f32,
            })
        );

        let sized = list.view_sized("list", 10_000, 50_000.0, 400.0, 720.0, |index| {
            View::text(format!("list:row:{index}"), format!("row {index}"), 14.0)
        });
        assert_eq!(sized.children[0].layout.width, Some(720.0));
        assert_eq!(sized.children[0].children[0].layout.width, Some(720.0));

        assert_eq!(list.visible_range(10_000, 400_000.0, 400.0), 9988..10_000);
        assert_eq!(list.visible_range(5, 50_000.0, 400.0), 0..5);
        assert_eq!(list.visible_range(0, 0.0, 400.0), 0..0);
        assert_eq!(AppDataList::new(0.0, 2).visible_range(10, 0.0, 400.0), 0..0);
    }

    #[test]
    fn pagination_maps_clicks_and_stays_in_bounds() {
        assert!(AppPagination::new(1, 10, 5).view("pg").children.is_empty());
        for (current, expected) in [
            (1, [1, 2, 3, 4, 5, 0, 20]),
            (10, [1, 0, 9, 10, 11, 0, 20]),
            (20, [1, 0, 16, 17, 18, 19, 20]),
        ] {
            assert_eq!(
                AppPagination::new(current, 5, 100).slots(1, 1),
                expected.map(|page| (page != 0).then_some(page))
            );
        }
        let pagination = AppPagination::new(2, 10, 45);
        assert_eq!(pagination.page_count(), 5);
        assert_eq!(
            pagination.event("pg", &click("pg.prev")),
            Some(AppPaginationEvent::PageRequested(1))
        );
        assert_eq!(
            pagination.event("pg", &click("pg.next")),
            Some(AppPaginationEvent::PageRequested(3))
        );
        assert_eq!(
            pagination.event("pg", &click("pg.page.5")),
            Some(AppPaginationEvent::PageRequested(5))
        );
        assert_eq!(pagination.event("pg", &click("pg.page.2")), None);
        assert_eq!(pagination.event("pg", &click("pg.page.0")), None);
        assert_eq!(pagination.event("pg", &click("pg.page.9")), None);
        assert_eq!(pagination.event("pg", &click("other.page.3")), None);

        let mut first = AppPagination::new(1, 10, 45);
        assert_eq!(first.event("pg", &click("pg.prev")), None);
        assert_eq!(first.clamp(), 1);
        let mut beyond = AppPagination::new(9, 10, 45);
        assert_eq!(beyond.clamp(), 5);
        assert_eq!(beyond.event("pg", &click("pg.next")), None);
        let mut empty = AppPagination::new(3, 10, 0);
        assert_eq!(empty.page_count(), 0);
        assert_eq!(empty.clamp(), 0);
        assert_eq!(empty.event("pg", &click("pg.prev")), None);
        assert_eq!(empty.event("pg", &click("pg.next")), None);

        let view = AppPagination::new(2, 10, 45).view("pg");
        let page_button = |page: usize| {
            let key = format!("pg.page.{page}");
            find(&view, &key).unwrap()
        };
        assert_eq!(
            page_button(2).widget,
            Widget::Button {
                label: "2".to_owned(),
                style: ButtonStyle::Tonal,
            }
        );
        assert_eq!(
            page_button(1).widget,
            Widget::Button {
                label: "1".to_owned(),
                style: ButtonStyle::Text,
            }
        );
        assert!(page_button(1).semantic_selected == Some(false));
        assert!(page_button(2).semantic_selected == Some(true));
        assert!(!find(&view, "pg.prev").unwrap().disabled);
        assert!(!find(&view, "pg.next").unwrap().disabled);

        let first_view = AppPagination::new(1, 10, 45).view("pg");
        assert!(find(&first_view, "pg.prev").unwrap().disabled);
        assert!(!find(&first_view, "pg.next").unwrap().disabled);
        let last_view = AppPagination::new(5, 10, 45).view("pg");
        assert!(!find(&last_view, "pg.prev").unwrap().disabled);
        assert!(find(&last_view, "pg.next").unwrap().disabled);
        let empty_view = AppPagination::new(1, 10, 0).view("pg");
        assert!(find(&empty_view, "pg.prev").unwrap().disabled);
        assert!(find(&empty_view, "pg.next").unwrap().disabled);
        assert!(find(&empty_view, "pg.page.1").is_none());
    }

    #[test]
    fn timeline_keys_stable_and_state_colors_mapped() {
        let entries = vec![
            AppTimelineEntry {
                key: "start".to_owned(),
                title: "开始".to_owned(),
                detail: "等待构建".to_owned(),
                time: "10:00".to_owned(),
                state: AppTimelineState::Normal,
            },
            AppTimelineEntry {
                key: "done".to_owned(),
                title: "完成".to_owned(),
                detail: String::new(),
                time: "10:05".to_owned(),
                state: AppTimelineState::Complete,
            },
            AppTimelineEntry {
                key: "fail".to_owned(),
                title: "失败".to_owned(),
                detail: "退出码 1".to_owned(),
                time: "10:06".to_owned(),
                state: AppTimelineState::Error,
            },
        ];
        let first = AppTimeline::view("tl", &entries);
        let mut changed = entries.clone();
        changed[0].title = "已开始".to_owned();
        changed[1].time = "10:07".to_owned();
        let second = AppTimeline::view("tl", &changed);

        let mut first_keys = Vec::new();
        let mut second_keys = Vec::new();
        collect_keys(&first, &mut first_keys);
        collect_keys(&second, &mut second_keys);
        first_keys.sort();
        second_keys.sort();
        assert_eq!(first_keys, second_keys);

        let color = |key: &str| match &find(&first, key).unwrap().widget {
            Widget::Icon { color, .. } => *color,
            other => panic!("expected icon at {key}, got {other:?}"),
        };
        assert_eq!(color("tl:start:node"), ColorRole::OnSurfaceVariant);
        assert_eq!(color("tl:done:node"), ColorRole::Primary);
        assert_eq!(color("tl:fail:node"), ColorRole::Error);
        assert!(find(&first, "tl:start:detail").is_some());
        assert!(find(&first, "tl:done:detail").is_none());
        assert_eq!(
            find(&first, "tl:fail:time").unwrap().widget,
            Widget::Text {
                text: "10:06".to_owned(),
                size: 12.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            }
        );
    }
}
