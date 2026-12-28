//! Text selection against the same shaped paragraph used by the CPU renderer.
use std::ops::Range;

use parley::{Affinity, Cursor, Layout, Selection};

use crate::Rect;

#[derive(Clone, Debug)]
pub struct ParagraphLayout {
    pub(crate) layout: Layout<()>,
    pub(crate) text_len: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct ParagraphSelection(Selection);

#[derive(Clone, Copy, Debug)]
pub enum SelectionMotion {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
}

impl ParagraphLayout {
    pub fn height(&self) -> f32 {
        self.layout.height()
    }

    /// UTF-8 byte ranges after shaping and Unicode line breaking.
    pub fn line_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.layout.lines().map(|line| line.text_range())
    }

    pub fn select_at(&self, x: f32, y: f32) -> ParagraphSelection {
        ParagraphSelection(Selection::from_point(&self.layout, x, y))
    }

    pub fn select_word_at(&self, x: f32, y: f32) -> ParagraphSelection {
        ParagraphSelection(Selection::word_from_point(&self.layout, x, y))
    }

    pub fn select_all(&self) -> ParagraphSelection {
        ParagraphSelection(Selection::new(
            Cursor::from_byte_index(&self.layout, 0, Affinity::Downstream),
            Cursor::from_byte_index(&self.layout, self.text_len, Affinity::Upstream),
        ))
    }

    /// Construct a selection from UTF-8 byte offsets in this paragraph.
    /// Parley resolves offsets inside shaped clusters to the cluster boundary.
    pub fn select_bytes(&self, anchor: usize, focus: usize) -> ParagraphSelection {
        self.select_bytes_with_affinity(anchor, focus, false)
    }

    /// Select byte offsets with the focus side at a visual boundary.
    pub fn select_bytes_with_affinity(
        &self,
        anchor: usize,
        focus: usize,
        upstream: bool,
    ) -> ParagraphSelection {
        ParagraphSelection(Selection::new(
            Cursor::from_byte_index(
                &self.layout,
                anchor.min(self.text_len),
                Affinity::Downstream,
            ),
            Cursor::from_byte_index(
                &self.layout,
                focus.min(self.text_len),
                if upstream {
                    Affinity::Upstream
                } else {
                    Affinity::Downstream
                },
            ),
        ))
    }

    pub fn extend_to(&self, selection: ParagraphSelection, x: f32, y: f32) -> ParagraphSelection {
        ParagraphSelection(
            selection
                .0
                .refresh(&self.layout)
                .extend_to_point(&self.layout, x, y),
        )
    }

    pub fn move_anchor(&self, selection: ParagraphSelection, x: f32, y: f32) -> ParagraphSelection {
        ParagraphSelection(Selection::new(
            Cursor::from_point(&self.layout, x, y),
            selection.0.focus(),
        ))
    }

    pub fn move_focus(&self, selection: ParagraphSelection, x: f32, y: f32) -> ParagraphSelection {
        ParagraphSelection(Selection::new(
            selection.0.anchor(),
            Cursor::from_point(&self.layout, x, y),
        ))
    }

    pub fn move_selection(
        &self,
        selection: ParagraphSelection,
        motion: SelectionMotion,
        extend: bool,
    ) -> ParagraphSelection {
        let selection = selection.0.refresh(&self.layout);
        ParagraphSelection(match motion {
            SelectionMotion::Left => selection.previous_visual(&self.layout, extend),
            SelectionMotion::Right => selection.next_visual(&self.layout, extend),
            SelectionMotion::Up => selection.previous_line(&self.layout, extend),
            SelectionMotion::Down => selection.next_line(&self.layout, extend),
            SelectionMotion::LineStart => selection.line_start(&self.layout, extend),
            SelectionMotion::LineEnd => selection.line_end(&self.layout, extend),
        })
    }

    pub fn selection_rects(&self, selection: ParagraphSelection) -> Vec<Rect> {
        selection
            .0
            .refresh(&self.layout)
            .geometry(&self.layout)
            .into_iter()
            .map(|(r, _)| Rect::new(r.x0, r.y0, r.x1, r.y1))
            .collect()
    }

    pub fn selection_handles(&self, selection: ParagraphSelection) -> (Rect, Rect) {
        let selection = selection.0.refresh(&self.layout);
        let rect = |cursor: Cursor| {
            let r = cursor.geometry(&self.layout, 0.0);
            Rect::new(r.x0, r.y0, r.x1, r.y1)
        };
        (rect(selection.anchor()), rect(selection.focus()))
    }
}

impl ParagraphSelection {
    pub fn range(self) -> Range<usize> {
        self.0.text_range()
    }

    pub fn focus_upstream(self) -> bool {
        self.0.focus().affinity() == Affinity::Upstream
    }
}
