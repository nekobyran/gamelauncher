use super::*;

pub(super) fn measure(
    widget: &Widget,
    format: Option<TextFormat>,
    has_button_indicator: bool,
    button_inset: Option<f32>,
) -> Option<Measure> {
    let (label, font_dp, padding, wrap) = match widget {
        Widget::Text { text, size, .. } => (text, *size, 0.0, true),
        Widget::Button { label, .. } => {
            let extra = if has_button_indicator {
                crate::model::BUTTON_LOADING_WIDTH
            } else {
                0.0
            };
            (
                label,
                14.0,
                2.0 * button_inset.unwrap_or(16.0) + extra,
                false,
            )
        }
        // AppSwitch labels are semantic. Visible row text has its own measured child.
        Widget::AppSwitch { .. } => return None,
        Widget::Checkbox { label, .. } | Widget::Radio { label, .. } => (label, 16.0, 50.0, false),
        Widget::Input { label, .. } => (label, 14.0, 28.0, false),
        Widget::Slider { label, .. } | Widget::Progress { label, .. } => (label, 14.0, 20.0, false),
        _ => return None,
    };
    Some(Measure {
        label: label.clone(),
        font_dp: format.and_then(|style| style.font_size).unwrap_or(font_dp),
        padding,
        min_width: if button_inset.is_some() { 48.0 } else { 0.0 },
        wrap,
        format,
    })
}

pub(super) fn engine_style(layout: &Layout, widget: &Widget) -> tf::Style {
    let intrinsic_size = match widget {
        Widget::Icon { size, .. } | Widget::VectorIcon { size, .. } => Some(*size),
        _ => None,
    };
    let default_min = match widget {
        // Desktop controls may request a compact height. The host's explicit
        // min_height (e.g. a larger touch target) still applies below.
        Widget::Button { .. }
        | Widget::Slider { .. }
        | Widget::AppSwitch { .. }
        | Widget::Radio { .. }
        | Widget::Checkbox { .. }
        | Widget::Input { .. }
            if layout.height.is_some() =>
        {
            0.0
        }
        Widget::Button { .. }
        | Widget::AppSwitch { .. }
        | Widget::Checkbox { .. }
        | Widget::Radio { .. } => 40.0,
        Widget::Slider { .. } => 48.0,
        Widget::Input {
            multiline: true, ..
        } => 96.0,
        Widget::Input { .. } => 56.0,
        Widget::Progress { .. } => 32.0,
        Widget::ProgressBar { thickness, .. } => *thickness,
        Widget::Divider => 1.0,
        _ => 0.0,
    };
    let direction = match (layout.direction, layout.rtl) {
        (Direction::Row | Direction::Wrap, true) => FlexDirection::RowReverse,
        (Direction::Row | Direction::Wrap, false) => FlexDirection::Row,
        _ => FlexDirection::Column,
    };
    let scroll = matches!(widget, Widget::Scroll);
    tf::Style {
        position: if layout.absolute.is_some() {
            tf::Position::Absolute
        } else {
            tf::Position::Relative
        },
        inset: tf::Rect {
            left: layout.absolute.map_or_else(auto, |p| length(p.left)),
            top: layout.absolute.map_or_else(auto, |p| length(p.top)),
            right: auto(),
            bottom: auto(),
        },
        display: if layout.direction == Direction::Grid {
            Display::Grid
        } else {
            Display::Flex
        },
        flex_direction: direction,
        flex_wrap: if layout.direction == Direction::Wrap {
            tf::FlexWrap::Wrap
        } else {
            tf::FlexWrap::NoWrap
        },
        align_items: if layout.stretch_children {
            Some(tf::AlignItems::Stretch)
        } else if matches!(direction, FlexDirection::Row | FlexDirection::RowReverse) {
            Some(tf::AlignItems::Center)
        } else {
            None
        },
        grid_row: layout
            .grid_cell
            .map(|(row, _)| tf::style_helpers::line(row))
            .unwrap_or_default(),
        grid_column: layout
            .grid_cell
            .map(|(_, col)| tf::style_helpers::line(col))
            .unwrap_or_default(),
        grid_template_columns: if layout.direction == Direction::Grid {
            vec![fr(1.0_f32); usize::from(layout.columns)]
        } else {
            Vec::new()
        },
        size: tf::Size {
            width: layout.width.or(intrinsic_size).map_or_else(auto, length),
            height: layout.height.or(intrinsic_size).map_or_else(auto, length),
        },
        min_size: tf::Size {
            width: length(0.0_f32),
            height: length(layout.min_height.max(default_min)),
        },
        max_size: tf::Size {
            width: layout.max_width.map_or_else(auto, length),
            height: auto(),
        },
        flex_grow: layout.grow,
        flex_shrink: if layout.grow > 0.0 || scroll {
            1.0
        } else {
            0.0
        },
        padding: tf::Rect {
            left: length(layout.padding),
            right: length(layout.padding),
            top: length(layout.padding),
            bottom: length(layout.padding),
        },
        gap: tf::Size {
            width: length(layout.gap),
            height: length(layout.gap),
        },
        overflow: tf::Point {
            x: if scroll {
                Overflow::Hidden
            } else {
                Overflow::Visible
            },
            y: if scroll {
                Overflow::Scroll
            } else {
                Overflow::Visible
            },
        },
        ..tf::Style::default()
    }
}
