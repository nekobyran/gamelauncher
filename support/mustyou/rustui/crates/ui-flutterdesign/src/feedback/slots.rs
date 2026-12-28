use super::{AppEmptyState, AppStatistic};
use crate::data_ext::DescriptionCell as Slot;
use ui_core::{Layout, View};

#[derive(Default, Clone, Copy)]
pub enum FeedbackSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl FeedbackSize {
    pub(crate) fn sheet_gap(self) -> f32 {
        [6., 8., 12., 14., 16.][self as usize]
    }
}

/// Material Plus fieldset. Keep the same keyed subtree when toggling disabled.
/// UiTree propagates the group flag to its descendants and clears their focus.
#[derive(Default)]
pub struct AppFieldset {
    pub legend: Option<View>,
    pub description: Option<View>,
    pub children: Vec<View>,
    pub disabled: bool,
    pub size: FeedbackSize,
}

impl AppFieldset {
    pub fn new(children: impl IntoIterator<Item = View>) -> Self {
        Self {
            children: children.into_iter().collect(),
            ..Self::default()
        }
    }

    pub fn view(&self, key: &str) -> View {
        use ui_core::{ColorRole, Widget};
        let gap = self.size.sheet_gap();
        let (stack, title) = match self.size {
            FeedbackSize::Xs | FeedbackSize::Sm => (2., 14.),
            FeedbackSize::Md => (4., 16.),
            FeedbackSize::Lg => (4., 22.),
            FeedbackSize::Xl => (6., 24.),
        };
        let mut fields = Vec::new();
        let mut header = Vec::new();
        for (slot, font_size, ink, is_title) in [
            (&self.legend, title, ColorRole::OnSurface, true),
            (&self.description, 12., ColorRole::OnSurfaceVariant, false),
        ] {
            if let Some(mut view) = slot.clone() {
                if let Widget::Text {
                    size,
                    color,
                    heading,
                    ..
                } = &mut view.widget
                {
                    *size = font_size;
                    *color = ink;
                    *heading = is_title;
                }
                header.push(view);
            }
        }
        if !header.is_empty() {
            fields.push(
                View::group(format!("{key}.header"), header).with_layout(Layout {
                    gap: stack,
                    ..Layout::default()
                }),
            );
        }
        fields.extend(self.children.iter().cloned());
        View::group(key, fields)
            .disabled(self.disabled)
            .with_layout(Layout {
                gap,
                stretch_children: true,
                ..Layout::default()
            })
    }
}

pub struct EmptySlots {
    pub icon: Option<Slot>,
    pub title: Option<Slot>,
    pub message: Option<Slot>,
    pub action: Option<Slot>,
}

impl AppEmptyState {
    /// Slot widths are measured by the host at the current text scale.
    pub fn with_slots(key: &str, width: f32, size: FeedbackSize, slots: EmptySlots) -> View {
        let (inset, pad, gap) = match size {
            FeedbackSize::Xs => (10., 20., 6.),
            FeedbackSize::Sm => (12., 24., 8.),
            FeedbackSize::Md => (16., 32., 12.),
            FeedbackSize::Lg => (20., 40., 14.),
            FeedbackSize::Xl => (24., 48., 16.),
        };
        let mut items = Vec::new();
        let mut top = pad;
        for slot in [slots.icon, slots.title, slots.message, slots.action]
            .into_iter()
            .flatten()
        {
            if !items.is_empty() {
                top += gap;
            }
            let w = slot.size.width.min((width - 2. * inset).max(0.));
            let h = slot.size.height;
            items.push(slot.place((width - w) / 2., top, w));
            top += h;
        }
        View::group(key, items).with_layout(Layout {
            width: Some(width),
            height: Some(top + pad),
            ..Default::default()
        })
    }
}

pub struct StatisticSlots {
    pub label: Option<Slot>,
    pub prefix: Option<Slot>,
    pub value: Slot,
    pub unit: Option<Slot>,
    pub delta: Option<Slot>,
    pub caption: Option<Slot>,
    pub trend: Option<Slot>,
}

impl AppStatistic {
    pub fn with_slots(key: &str, width: f32, slots: StatisticSlots) -> View {
        let mut items = Vec::new();
        let mut top = 0.;
        if let Some(label) = slots.label {
            let w = label.size.width.min(width);
            top = label.size.height + 4.;
            items.push(label.place(0., 0., w));
        }
        let baseline = [&slots.prefix, &slots.unit]
            .into_iter()
            .filter_map(|s| s.as_ref()?.baseline)
            .fold(slots.value.baseline.unwrap_or(0.), f32::max);
        let mut left = 0.;
        let mut height: f32 = 0.;
        let suffix = slots.unit.as_ref().map_or(0., |s| s.size.width + 4.);
        for (i, slot) in [slots.prefix, Some(slots.value), slots.unit]
            .into_iter()
            .enumerate()
        {
            let Some(cell) = slot else { continue };
            let limit = width - left - if i == 1 { suffix } else { 0. };
            let w = cell.size.width.min(limit.max(0.));
            let offset = cell.baseline.map_or(0., |y| baseline - y);
            height = height.max(cell.size.height + offset);
            items.push(cell.place(left, top + offset, w));
            left += w + 4.;
        }
        top += height;
        for (i, slot) in [slots.delta, slots.caption, slots.trend]
            .into_iter()
            .enumerate()
        {
            let Some(cell) = slot else { continue };
            let w = if i == 2 {
                width
            } else {
                cell.size.width.min(width)
            };
            let h = cell.size.height;
            items.push(cell.place(0., top + 4., w));
            top += 4. + h;
        }
        View::group(key, items).with_layout(Layout {
            width: Some(width),
            height: Some(top),
            ..Default::default()
        })
    }
}
