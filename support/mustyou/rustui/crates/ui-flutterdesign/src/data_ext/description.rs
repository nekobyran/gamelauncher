//! Short label/value sheets. AppDataList remains the large collection virtualizer.
use ui_core::{AbsolutePosition, ColorRole, Layout, Size, View, Widget};

#[derive(Clone, Copy, Debug, Default)]
pub enum DescriptionSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

pub struct DescriptionCell {
    pub content: View,
    pub size: Size,
    pub baseline: Option<f32>,
}

impl DescriptionCell {
    pub fn new(content: View, size: Size) -> Self {
        Self {
            content,
            size,
            baseline: None,
        }
    }

    pub(crate) fn place(mut self, left: f32, top: f32, width: f32) -> View {
        self.content.layout.width = Some(width);
        self.content.layout.height = Some(self.size.height);
        self.content.layout.absolute = Some(AbsolutePosition { left, top });
        self.content
    }
}

#[derive(Default)]
pub struct AppDescriptionList {
    pub vertical: bool,
    pub dividers: bool,
    pub label_width: Option<f32>,
    pub size: DescriptionSize,
    pub density: i8,
    pub rtl: bool,
    pub divider_color: Option<[u8; 4]>,
}

impl AppDescriptionList {
    /// Cells carry their measured dimensions and stable keys. Baselines are
    /// relative to each cell's top, as for Flutter's alphabetic table rows.
    pub fn view(
        &self,
        key: &str,
        width: f32,
        items: Vec<(DescriptionCell, DescriptionCell)>,
    ) -> View {
        let (column, row): (f32, f32) = match self.size {
            DescriptionSize::Xs => (12., 8.),
            DescriptionSize::Sm => (16., 10.),
            DescriptionSize::Md => (20., 12.),
            DescriptionSize::Lg => (24., 14.),
            DescriptionSize::Xl => (32., 16.),
        };
        let delta = 4. * f32::from(self.density.clamp(-3, 0));
        let gap = (row + delta).max(4.);
        let gutter = (column + delta).max(8.);
        let widest = self
            .label_width
            .unwrap_or_else(|| items.iter().map(|(a, _)| a.size.width).fold(0., f32::max));
        let label_width = widest.min((width - gutter).max(0.));
        let value_width = (width - label_width - gutter).max(0.);
        let mut top = 0.;
        let mut children = Vec::new();
        for (i, (label, value)) in items.into_iter().enumerate() {
            if i != 0 {
                top += gap;
                if self.dividers {
                    let mut line = View::new(
                        format!("{key}.divider.{i}"),
                        Widget::Surface {
                            color: ColorRole::OutlineVariant,
                            radius: 0.,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(1.),
                        absolute: Some(AbsolutePosition { left: 0., top }),
                        ..Default::default()
                    })
                    .with_semantics_excluded();
                    if let Some(color) = self.divider_color {
                        line = line.with_surface_color(color);
                    }
                    children.push(line);
                    top += gap;
                }
            }
            let lh = label.size.height;
            let vh = value.size.height;
            if self.vertical {
                let w = value.size.width.min(width);
                children.push(label.place(0., top, width));
                children.push(value.place(if self.rtl { width - w } else { 0. }, top + lh, w));
                top += lh + vh;
            } else {
                let baseline = label
                    .baseline
                    .unwrap_or(0.)
                    .max(value.baseline.unwrap_or(0.));
                let offset = |cell: &DescriptionCell| cell.baseline.map_or(0., |y| baseline - y);
                let a = offset(&label);
                let b = offset(&value);
                let x = if self.rtl { width - label_width } else { 0. };
                let y = if self.rtl { 0. } else { width - value_width };
                children.push(label.place(x, top + a, label_width));
                children.push(value.place(y, top + b, value_width));
                top += (lh + a).max(vh + b);
            }
        }
        View::group(key.to_owned(), children).with_layout(Layout {
            width: Some(width),
            height: Some(top),
            ..Default::default()
        })
    }
}
