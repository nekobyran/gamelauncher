//! Stable bits used by the AppPack exporter and the matching native painter.
use crate::{View, Widget};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WidgetKind {
    Group = 0,
    Dialog = 1,
    Surface = 2,
    Icon = 3,
    Text = 4,
    Button = 5,
    HitTarget = 6,
    AppSwitch = 7,
    Checkbox = 8,
    Radio = 9,
    Input = 10,
    Slider = 11,
    Progress = 12,
    ProgressBar = 13,
    Scroll = 14,
    Divider = 15,
    RasterImage = 16,
}

impl WidgetKind {
    /// A compile-time selection for painters and application entry points.
    pub const fn mask(kinds: &[Self]) -> u32 {
        let mut bits = 0;
        let mut index = 0;
        while index < kinds.len() {
            bits |= kinds[index].bit();
            index += 1;
        }
        bits
    }

    pub const fn bit(self) -> u32 {
        1 << (self as u8)
    }

    pub const fn included(self, mask: u32) -> bool {
        self.bit() & mask != 0
    }
}

impl Widget {
    pub fn kind(&self) -> WidgetKind {
        match self {
            Self::Group { .. } => WidgetKind::Group,
            Self::Dialog { .. } => WidgetKind::Dialog,
            Self::Surface { .. } => WidgetKind::Surface,
            Self::Icon { .. } | Self::VectorIcon { .. } => WidgetKind::Icon,
            Self::Text { .. } => WidgetKind::Text,
            Self::Button { .. } => WidgetKind::Button,
            Self::HitTarget { .. } => WidgetKind::HitTarget,
            Self::AppSwitch { .. } => WidgetKind::AppSwitch,
            Self::Checkbox { .. } => WidgetKind::Checkbox,
            Self::Radio { .. } => WidgetKind::Radio,
            Self::Input { .. } => WidgetKind::Input,
            Self::Slider { .. } => WidgetKind::Slider,
            Self::Progress { .. } => WidgetKind::Progress,
            Self::ProgressBar { .. } => WidgetKind::ProgressBar,
            Self::Scroll { .. } => WidgetKind::Scroll,
            Self::Divider { .. } => WidgetKind::Divider,
            Self::RasterImage { .. } => WidgetKind::RasterImage,
        }
    }
}

impl View {
    pub fn widget_mask(&self) -> u32 {
        self.children
            .iter()
            .fold(self.widget.kind().bit(), |mask, child| {
                mask | child.widget_mask()
            })
    }
}
