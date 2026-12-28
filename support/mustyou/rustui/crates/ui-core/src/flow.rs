use std::cell::{Cell, Ref, RefCell};
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;

#[derive(Debug)]
pub struct Signal<T>(Rc<SignalInner<T>>);

#[derive(Debug)]
struct SignalInner<T> {
    value: RefCell<T>,
    version: Cell<u64>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Signal<T> {
    pub fn new(value: T) -> Self {
        Self(Rc::new(SignalInner {
            value: RefCell::new(value),
            version: Cell::new(0),
        }))
    }

    pub fn read(&self) -> Ref<'_, T> {
        self.0.value.borrow()
    }

    pub fn revision(&self) -> u64 {
        self.0.version.get()
    }

    pub fn update<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let result = change(&mut self.0.value.borrow_mut());
        self.0.version.set(self.0.version.get().wrapping_add(1));
        result
    }

    pub fn set(&self, next: T)
    where
        T: PartialEq,
    {
        if *self.read() != next {
            self.update(|value| *value = next);
        }
    }
}

/// An entry belongs to the router that created it, even while another route
/// is on top. The host can use this identifier to handle removal effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalHistoryId(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
struct LocalHistoryEntry {
    id: LocalHistoryId,
    implies_app_bar_dismissal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RouteState<R> {
    route: R,
    history: Vec<LocalHistoryEntry>,
    pop_allowed: bool,
}

impl<R> RouteState<R> {
    fn new(route: R) -> Self {
        Self {
            route,
            history: Vec::new(),
            pop_allowed: true,
        }
    }
}

/// A back request either removes local UI, pops a page, is consumed by a
/// route veto, or bubbles to the containing navigator or system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopOutcome<R> {
    LocalHistory(LocalHistoryId),
    Route(R),
    Blocked,
    Bubble,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Router<R> {
    stack: Vec<RouteState<R>>,
    next_history_id: u64,
}

impl<R> Router<R> {
    pub fn new(home: R) -> Self {
        Self {
            stack: vec![RouteState::new(home)],
            next_history_id: 0,
        }
    }

    pub fn current(&self) -> &R {
        &self.active().route
    }

    pub fn push(&mut self, route: R) {
        self.stack.push(RouteState::new(route));
    }

    fn active(&self) -> &RouteState<R> {
        self.stack.last().expect("a router always has a home route")
    }

    fn active_mut(&mut self) -> &mut RouteState<R> {
        self.stack
            .last_mut()
            .expect("a router always has a home route")
    }

    /// Like Flutter's LocalHistoryEntry, an entry can consume Back without
    /// asking the app bar to display a back button.
    pub fn add_local_history_entry(&mut self, implies_app_bar_dismissal: bool) -> LocalHistoryId {
        let id = LocalHistoryId(self.next_history_id);
        self.next_history_id += 1;
        self.active_mut().history.push(LocalHistoryEntry {
            id,
            implies_app_bar_dismissal,
        });
        id
    }

    /// Remove a specific entry when the host closes its associated UI.
    pub fn remove_local_history_entry(&mut self, id: LocalHistoryId) -> bool {
        for state in self.stack.iter_mut().rev() {
            if let Some(index) = state.history.iter().position(|entry| entry.id == id) {
                state.history.remove(index);
                return true;
            }
        }
        false
    }

    pub fn implies_app_bar_dismissal(&self) -> bool {
        self.stack.len() > 1
            || self
                .active()
                .history
                .iter()
                .any(|entry| entry.implies_app_bar_dismissal)
    }

    pub fn set_pop_allowed(&mut self, allowed: bool) {
        self.active_mut().pop_allowed = allowed;
    }

    /// ModalRoute checks PopScope before delegating to LocalHistoryRoute.
    /// Once permitted, a request removes local history before popping a page.
    pub fn maybe_pop(&mut self) -> PopOutcome<R> {
        if !self.active().pop_allowed {
            return PopOutcome::Blocked;
        }
        if let Some(entry) = self.active_mut().history.pop() {
            return PopOutcome::LocalHistory(entry.id);
        }
        if self.stack.len() == 1 {
            return PopOutcome::Bubble;
        }
        PopOutcome::Route(self.stack.pop().expect("active route").route)
    }

    /// Returns the removed page only. Use maybe_pop to distinguish a local
    /// dismissal from an unhandled or vetoed back request.
    pub fn back(&mut self) -> Option<R> {
        match self.maybe_pop() {
            PopOutcome::Route(route) => Some(route),
            _ => None,
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.stack.len() > 1 || !self.active().history.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowClass {
    Compact,
    Medium,
    Expanded,
    Large,
    ExtraLarge,
}

impl WindowClass {
    pub fn from_width(dp: f32) -> Self {
        if dp < 600.0 {
            Self::Compact
        } else if dp < 840.0 {
            Self::Medium
        } else if dp < 1200.0 {
            Self::Expanded
        } else if dp < 1600.0 {
            Self::Large
        } else {
            Self::ExtraLarge
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualRows {
    pub indices: Range<usize>,
    pub before_dp: f32,
    pub after_dp: f32,
}

impl VirtualRows {
    pub fn visible(
        total: usize,
        row_dp: f32,
        scroll_dp: f32,
        viewport_dp: f32,
        overscan: usize,
    ) -> Self {
        assert!(row_dp.is_finite() && row_dp > 0.0);
        let start = ((scroll_dp.max(0.0) / row_dp) as usize).min(total);
        let end =
            (((scroll_dp.max(0.0) + viewport_dp.max(0.0)) / row_dp).ceil() as usize).min(total);
        let start = start.saturating_sub(overscan);
        let end = end.saturating_add(overscan).min(total);
        Self {
            indices: start..end,
            before_dp: start as f32 * row_dp,
            after_dp: (total - end) as f32 * row_dp,
        }
    }
}

/// Row state for one fixed-height list, keyed by source index. Only visible
/// rows and the caller's overscan are retained. Clear after reordering or
/// replacing the source, or update a single visible item with `get_mut`.
#[derive(Debug)]
pub struct VirtualRowCache<T> {
    first: usize,
    rows: VecDeque<T>,
}

impl<T> Default for VirtualRowCache<T> {
    fn default() -> Self {
        Self {
            first: 0,
            rows: VecDeque::new(),
        }
    }
}

impl<T> VirtualRowCache<T> {
    /// Iterate in display order without cloning the row model or its resources.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (usize, &T)> + DoubleEndedIterator {
        let indices = self.first..self.first + self.rows.len();
        indices.zip(&self.rows)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.rows.get_mut(index.checked_sub(self.first)?)
    }

    /// Release the current window and its allocation.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn update(&mut self, window: &VirtualRows, mut build: impl FnMut(usize) -> T) {
        let Ok(()) = self.try_update(window, |i| Ok::<T, std::convert::Infallible>(build(i)));
    }

    /// Build only incoming rows. A failed load keeps every row in the
    /// previous window, so a caller can display it and retry without holes.
    pub fn try_update<E>(
        &mut self,
        window: &VirtualRows,
        mut build: impl FnMut(usize) -> Result<T, E>,
    ) -> Result<(), E> {
        let next = &window.indices;
        let old_end = self.first + self.rows.len();
        if next.start == self.first && next.end == old_end {
            return Ok(());
        }
        let start = next.start.max(self.first);
        let end = next.end.min(old_end);
        if start >= end {
            let replacement = next
                .clone()
                .map(build)
                .collect::<Result<VecDeque<_>, E>>()?;
            self.rows = replacement;
        } else {
            // Scrolling by one row should not allocate a temporary vector.
            // Stage the first row inline on each edge. Finish both edges
            // before releasing anything from the old window.
            let mut load = |mut indices: Range<usize>| {
                let first = indices.next().map(&mut build).transpose()?;
                let rest = indices.map(&mut build).collect::<Result<Vec<_>, E>>()?;
                Ok::<_, E>(first.into_iter().chain(rest))
            };
            let before = load(next.start..start)?;
            let after = load(end..next.end)?;
            self.rows.truncate(end - self.first);
            self.rows.drain(..start - self.first);
            for item in before.rev() {
                self.rows.push_front(item);
            }
            self.rows.extend(after);
        }
        self.first = next.start;
        Ok(())
    }
}

impl VirtualRows {
    /// Use the part of a scroll viewport visible through its ancestor clips.
    /// The content starts at row zero, with spacing included in `row_dp`.
    pub fn mounted(
        tree: &crate::UiTree,
        key: &str,
        total: usize,
        row_dp: f32,
        overscan: usize,
    ) -> Option<Self> {
        let (offset, _) = tree.scroll_metrics(key)?;
        let (bounds, clip) = tree.bounds_and_clip(key)?;
        let visible = bounds.intersection(clip);
        if !visible.visible() {
            return Some(Self::visible(total, row_dp, 0.0, 0.0, 0));
        }
        let start = offset + (visible.y - bounds.y).max(0.0);
        Some(Self::visible(
            total,
            row_dp,
            start,
            visible.height,
            overscan,
        ))
    }
}
