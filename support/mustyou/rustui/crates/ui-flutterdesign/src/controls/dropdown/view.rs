//! UiTree mounting for the controlled anchored dropdown.
//!
//! Trigger bounds are measured in the host after layout. The overlay must be
//! appended at the root, after the ordinary host content. Reconcile it after
//! state/animation changes and apply the focus request returned by dispatch.
use super::{AppAnchoredDropdown, DropdownInkSparkle, DropdownLayout, DropdownOutput};
use crate::controls::geometry::{StyledTextMeasure, TextMeasure, ViewportInsets, ellipsize_styled};
use crate::motion::confirmed_ripple;
use ui_core::model::HitTargetStyle;
use ui_core::{
    AbsolutePosition, Bounds, ColorRole, Command, CornerRadii, Input, KeyInput, Layout,
    MaterialIcon, Phase, PhysicalShadow, TextFormat, UiTree, View, Widget,
};
use ui_render::{Point, Rect, TextStyle};

/// Geometry and identity supplied by the embedding host, in logical pixels.
///
/// `base` must be unique in the combined tree. `trigger` is the latest
/// measured global trigger rectangle, not a guessed
/// row position. `viewport` is the global rectangle occupied by the overlay
/// root. Supply one unique, stable item ID per row when order can change;
/// missing IDs fall back to their positional indices.
#[derive(Clone, Copy, Debug)]
pub struct DropdownUiOptions<'a> {
    pub base: &'a str,
    pub trigger: Rect,
    pub viewport: Rect,
    pub insets: ViewportInsets,
    pub rtl: bool,
    pub reduced_motion: bool,
    pub item_ids: &'a [String],
    /// The current theme's body-medium typography. None uses Material 3 defaults.
    pub text_format: Option<TextFormat>,
    /// Use the standard Flutter InkRipple for confirmed taps.
    pub use_ink_ripple: bool,
    /// Android InkSparkle. When present it replaces the simple ink ripple.
    pub ink_sparkle: Option<DropdownInkSparkle>,
}

impl<'a> DropdownUiOptions<'a> {
    pub fn new(base: &'a str, trigger: Rect, viewport: Rect) -> Self {
        Self {
            base,
            trigger,
            viewport,
            insets: ViewportInsets::default(),
            rtl: false,
            reduced_motion: false,
            item_ids: &[],
            text_format: None,
            use_ink_ripple: !cfg!(target_os = "android"),
            ink_sparkle: cfg!(target_os = "android").then_some(DropdownInkSparkle::Random),
        }
    }

    pub fn trigger_key(self) -> String {
        format!("{}/trigger", self.base)
    }

    pub fn barrier_key(self) -> String {
        format!("{}/barrier", self.base)
    }

    pub fn menu_guard_key(self) -> String {
        format!("{}/menu/guard", self.base)
    }

    pub fn item_key(self, index: usize) -> String {
        match self.item_ids.get(index) {
            Some(id) => format!("{}/item/id/{id}", self.base),
            None => format!("{}/item/index/{index}", self.base),
        }
    }
}

/// Optional caller-owned leading widgets. Their keys must be unique in the
/// combined host tree; the dropdown supplies their 18 dp slot geometry.
#[derive(Clone, Debug, Default)]
pub struct DropdownUiContent {
    pub trigger_leading: Option<View>,
    pub item_leading: Vec<Option<View>>,
    /// Flutter's optional surfaceColor; None resolves to SurfaceContainer.
    pub surface_color: Option<[u8; 4]>,
}

/// A routed input may produce a controlled value and/or a host command.
/// Rebuild the combined tree first, then call `UiTree::focus` for `focus`.
#[derive(Clone, Debug)]
pub struct DropdownUiDispatch<T> {
    pub handled: bool,
    pub output: Option<DropdownOutput<T>>,
    pub host_command: Option<Command>,
    pub focus: Option<String>,
}

impl<T> Default for DropdownUiDispatch<T> {
    fn default() -> Self {
        Self {
            handled: false,
            output: None,
            host_command: None,
            focus: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropdownTouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Clone, Debug)]
pub(super) struct DropdownTouch {
    id: u64,
    start: Point,
    last: Point,
    inside_menu: bool,
    scrolling: bool,
    cancelled: bool,
}

impl<T: Clone + PartialEq> AppAnchoredDropdown<T> {
    /// The ordinary-flow trigger; its measured bounds are passed back through
    /// `DropdownUiOptions::trigger` before positioning the overlay.
    pub fn trigger_view(
        &self,
        options: DropdownUiOptions<'_>,
        content: &DropdownUiContent,
        measure: &mut TextMeasure<'_>,
    ) -> View {
        self.trigger_view_styled(options, content, &mut |label, style| {
            measure(label, style.size)
        })
    }

    pub fn trigger_view_styled(
        &self,
        options: DropdownUiOptions<'_>,
        content: &DropdownUiContent,
        measure: &mut StyledTextMeasure<'_>,
    ) -> View {
        let width = options.trigger.width().max(0.0);
        let height = options.trigger.height().max(0.0);
        let radius = self.menu_border_radius.max(0.0) as f32;
        let selected = self
            .value
            .as_ref()
            .and_then(|value| self.items.iter().position(|item| &item.value == value));
        let display = selected
            .map(|index| self.items[index].label.as_str())
            .or(self.label.as_deref())
            .unwrap_or(&self.placeholder);
        let leading = content.trigger_leading.is_some()
            || self.trigger_has_leading
            || selected.is_some_and(|index| self.items[index].has_leading);
        let leading_space = if leading { 26.0 } else { 0.0 };
        let left = if options.rtl {
            40.0
        } else {
            12.0 + leading_space
        };
        let right = width
            - if options.rtl {
                12.0 + leading_space
            } else {
                40.0
            };
        let format = dropdown_text_format(options);
        let style = dropdown_text_style(format, self.font_size);
        let available = (right - left).max(0.0);
        let display_text = ellipsize_styled(display, available, style, measure);
        let text_size = measure(&display_text, style);
        // Flutter's Flexible retains the constrained paragraph width when
        // the text overflows. The shortened run can end before the arrow.
        let text_width = if display_text != display {
            available
        } else {
            text_size.width.min(available)
        };
        let text_height = text_size.height.round();
        let x = if options.rtl {
            right - text_width
        } else {
            left
        };
        let color = if !self.enabled {
            ColorRole::Disabled
        } else if selected.is_some() {
            ColorRole::OnSurface
        } else {
            ColorRole::OnSurfaceVariant
        };
        let mut children = vec![text_at(
            format!("{}/trigger/text", options.base),
            display_text,
            self.font_size,
            color,
            Rect::new(
                x,
                (height - text_height) / 2.0,
                // Reserve the same text-to-arrow gap for raster rounding.
                // The selected label has already been shaped and ellipsized.
                if options.rtl { right } else { (x + text_width + 8.0).min(right) },
                (height + text_height) / 2.0,
            ),
            format,
        )];
        if let Some(mut icon) = content.trigger_leading.clone() {
            let x = if options.rtl { width - 30.0 } else { 12.0 };
            icon.layout = at(Rect::new(
                x,
                height / 2.0 - 9.0,
                x + 18.0,
                height / 2.0 + 9.0,
            ));
            children.push(icon.with_semantics_excluded());
        }
        let arrow_x = if options.rtl {
            x - 28.0
        } else {
            x + text_width + 8.0
        };
        let arrow = View::new(
            format!("{}/trigger/arrow", options.base),
            Widget::Icon {
                icon: MaterialIcon::ArrowDropDown,
                size: 20.0,
                color: if self.enabled {
                    ColorRole::OnSurfaceVariant
                } else {
                    ColorRole::Disabled
                },
            },
        )
        .with_layout(at(Rect::new(
            arrow_x,
            height / 2.0 - 10.0,
            arrow_x + 20.0,
            height / 2.0 + 10.0,
        )))
        .with_semantics_excluded()
        .with_rotation(
            (self.arrow_progress() * std::f64::consts::PI) as f32,
            10.0,
            10.0,
        );
        children.push(arrow);
        let sparkle = options.ink_sparkle.is_some() && !options.reduced_motion;
        let mut ink = dropdown_ink(radius, sparkle);
        if options.use_ink_ripple && !sparkle && !options.reduced_motion {
            ink.ink_ripple = self
                .trigger_ripple
                .and_then(|(position, elapsed)| confirmed_ripple(position, elapsed, width, height));
        }
        let target = View::new(
            options.trigger_key(),
            Widget::HitTarget {
                label: display.to_owned(),
            },
        )
        .with_layout(at(Rect::new(0.0, 0.0, width, height)))
        .with_hit_target_style(ink)
        .with_semantic_expanded(self.open)
        .with_children(
            self.sparkle_layers(&options.trigger_key(), width, height, radius, sparkle)
                .into_iter()
                .chain(children),
        );
        let mut surface = View::new(
            format!("{}/trigger/surface", options.base),
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius,
            },
        )
        .with_layout(Layout {
            width: Some(width as f32),
            height: Some(height as f32),
            ..Layout::default()
        })
        .with_physical_shadow(PhysicalShadow {
            elevation: 0.0,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        })
        .with_children([
            target,
            dropdown_border(
                format!("{}/trigger/border", options.base),
                radius,
                width,
                height,
            ),
        ])
        .disabled(!self.enabled);
        if let Some(color) = content.surface_color {
            surface = surface.with_surface_color(color);
        }
        surface
    }

    /// Wrap a host-painted trigger in the same stable interactive and
    /// accessible key used by the default trigger.
    pub fn custom_trigger_view(&self, options: DropdownUiOptions<'_>, child: View) -> View {
        let label = self
            .value
            .as_ref()
            .and_then(|value| self.items.iter().find(|item| &item.value == value))
            .map(|item| item.label.as_str())
            .or(self.label.as_deref())
            .unwrap_or(&self.placeholder);
        View::new(
            options.trigger_key(),
            Widget::HitTarget {
                label: label.to_owned(),
            },
        )
        .with_layout(Layout {
            width: Some(options.trigger.width().max(0.0) as f32),
            height: Some(options.trigger.height().max(0.0) as f32),
            ..Layout::default()
        })
        .with_semantic_expanded(self.open)
        .with_children([child])
        .disabled(!self.enabled)
    }

    /// A root-level overlay containing the outside barrier and animated menu.
    /// It is retained while the close animation is visible.
    pub fn overlay_view(
        &mut self,
        options: DropdownUiOptions<'_>,
        content: &DropdownUiContent,
        measure: &mut TextMeasure<'_>,
    ) -> Option<View> {
        self.overlay_view_styled(options, content, &mut |label, style| {
            measure(label, style.size)
        })
    }

    pub fn overlay_view_styled(
        &mut self,
        options: DropdownUiOptions<'_>,
        content: &DropdownUiContent,
        measure: &mut StyledTextMeasure<'_>,
    ) -> Option<View> {
        self.selection_overlay(options, content, measure, None, &mut Vec::new())
    }

    pub(super) fn selection_overlay(
        &mut self,
        options: DropdownUiOptions<'_>,
        content: &DropdownUiContent,
        measure: &mut StyledTextMeasure<'_>,
        chosen: Option<&[T]>,
        field_chips: &mut Vec<View>,
    ) -> Option<View> {
        if !self.overlay_visible() {
            return None;
        }
        let layout = self.geometry(
            options.trigger,
            options.viewport,
            options.insets,
            options.rtl,
        );
        let current = self.current_rect(&layout);
        let scroll = self.current_scroll(&layout);
        let radius = self.menu_border_radius.max(0.0) as f32;
        let barrier = View::new(
            options.barrier_key(),
            Widget::HitTarget {
                label: "关闭菜单".into(),
            },
        )
        .with_layout(at(Rect::new(
            0.0,
            0.0,
            options.viewport.width(),
            options.viewport.height(),
        )))
        .with_semantics_excluded();
        let selected = self
            .value
            .as_ref()
            .and_then(|value| self.items.iter().position(|item| &item.value == value));
        // The surface absorbs taps in padding and on disabled rows. Without
        // this region the underlying outside barrier would dismiss the menu.
        let guard = View::new(
            options.menu_guard_key(),
            Widget::HitTarget {
                label: String::new(),
            },
        )
        .with_layout(at(Rect::new(
            0.0,
            0.0,
            layout.menu.width(),
            layout.menu.height(),
        )))
        .with_semantics_excluded();
        let mut rows = vec![guard];
        let sparkle = options.ink_sparkle.is_some() && !options.reduced_motion;
        for (index, item) in self.items.iter().enumerate() {
            let top = 4.0 + index as f64 * layout.row_height - scroll;
            let row = Rect::new(0.0, top, layout.menu.width(), top + layout.row_height);
            let is_selected = chosen.map_or_else(
                || selected == Some(index),
                |values| values.contains(&item.value),
            );
            let (selection, weight) = self.row_selection(index, is_selected);
            let opacity = self.item_opacity(index).clamp(0.0, 1.0);
            let icon = content.item_leading.get(index).and_then(Clone::clone);
            let has_leading = item.has_leading || icon.is_some();
            let leading_space = if has_leading { 26.0 } else { 0.0 };
            let trailing = if is_selected { 30.0 } else { 12.0 };
            let left = if options.rtl {
                trailing
            } else {
                12.0 + leading_space
            };
            let right = row.width()
                - if options.rtl {
                    12.0 + leading_space
                } else {
                    trailing
                };
            let mut format = dropdown_text_format(options);
            format.weight = weight;
            if is_selected && item.enabled {
                format.color_blend = Some((ColorRole::Primary, selection as f32));
            }
            let style = dropdown_text_style(format, self.font_size);
            let label = ellipsize_styled(&item.label, (right - left).max(0.0), style, measure);
            let text_size = measure(&label, style);
            let text_height = text_size.height.round();
            let label_x = if options.rtl {
                right - text_size.width
            } else {
                left
            };
            let color = if item.enabled {
                ColorRole::OnSurface
            } else {
                ColorRole::Disabled
            };
            let mut row_children = Vec::new();
            if is_selected {
                row_children.push(
                    View::new(
                        format!("{}/item/{index}/selection", options.base),
                        Widget::Surface {
                            color: ColorRole::PrimaryContainer,
                            radius: 0.0,
                        },
                    )
                    .with_layout(at(Rect::new(0.0, 0.0, row.width(), row.height())))
                    // Flutter sets the Material fill color's alpha directly.
                    // Only composited Opacity children use an 8-bit layer alpha.
                    .with_surface_alpha((0.35 * selection) as f32)
                    .with_semantics_excluded(),
                );
            }
            let item_key = options.item_key(index);
            if let Some((key, position, elapsed)) = &self.item_ripple
                && key == &item_key
                && let Some(ripple) =
                    confirmed_ripple(*position, *elapsed, row.width(), row.height())
            {
                let mut ink = dropdown_ink(radius, false);
                ink.ink_ripple = Some(ripple);
                row_children.push(
                    View::new(
                        format!("{key}/ripple"),
                        Widget::HitTarget {
                            label: String::new(),
                        },
                    )
                    .with_layout(at(Rect::from_origin_size((0., 0.), row.size())))
                    .with_hit_target_style(ink)
                    .with_input_excluded()
                    .with_semantics_excluded(),
                );
            }
            row_children.extend(self.sparkle_layers(
                &item_key,
                row.width(),
                row.height(),
                radius,
                sparkle,
            ));
            row_children.push(text_at(
                format!("{}/item/{index}/label", options.base),
                label,
                self.font_size,
                color,
                Rect::new(
                    label_x,
                    (row.height() - text_height) / 2.0,
                    label_x + text_size.width.min((right - left).max(0.0)),
                    (row.height() + text_height) / 2.0,
                ),
                format,
            ));
            if let Some(mut icon) = icon {
                let x = if options.rtl {
                    row.width() - 30.0
                } else {
                    12.0
                };
                icon.layout = at(Rect::new(
                    x,
                    row.height() / 2.0 - 9.0,
                    x + 18.0,
                    row.height() / 2.0 + 9.0,
                ));
                row_children.push(icon.with_semantics_excluded());
            }
            if is_selected {
                let x = if options.rtl {
                    12.0
                } else {
                    row.width() - 30.0
                };
                let check = View::new(
                    format!("{}/item/{index}/check", options.base),
                    Widget::Icon {
                        icon: MaterialIcon::Check,
                        size: 18.0,
                        color: ColorRole::Primary,
                    },
                )
                .with_layout(at(Rect::new(
                    x,
                    row.height() / 2.0 - 9.0,
                    x + 18.0,
                    row.height() / 2.0 + 9.0,
                )))
                .with_semantics_excluded();
                row_children.push(if selection < 1.0 {
                    check
                        .with_opacity(byte_opacity(selection))
                        .with_opacity_layer_bounds(Bounds::new(0.0, 0.0, 18.0, 18.0))
                } else {
                    check
                });
            }
            let mut target = View::new(
                item_key,
                Widget::HitTarget {
                    label: item.label.clone(),
                },
            )
            .with_layout(at(row))
            .with_hit_target_style(dropdown_ink(radius, sparkle))
            .with_semantic_selected(is_selected)
            .with_children(row_children)
            .disabled(!item.enabled);
            if !self.open {
                target = target.with_input_excluded().with_semantics_excluded();
            }
            if opacity < 1.0 {
                target = target
                    .with_opacity(byte_opacity(opacity))
                    .with_opacity_layer_bounds(Bounds::new(
                        0.0,
                        0.0,
                        row.width() as f32,
                        row.height() as f32,
                    ));
            }
            rows.push(target);
        }
        // The overlay owns its scroll offset rather than a UiTree scroll node.
        // Follow Flutter desktop's 8 dp thumb, 2 dp margin, 600 ms hold and
        // 300 ms fade. On first mount the initial offset is not a scroll event.
        let height = layout.menu.height();
        if let Some(age) = self.thumb_age
            && self.desktop_scrollbar
            && height > 0.0
            && layout.content_height > height
        {
            let length = (height * height / layout.content_height)
                .max(48.0)
                .min(height);
            let y = scroll / (layout.content_height - height) * (height - length);
            let x = if options.rtl {
                2.0
            } else {
                layout.menu.width() - 10.0
            };
            let opacity = ((0.9 - age) / 0.3).clamp(0.0, 1.0);
            let alpha = if self.dark_scrollbar { 77.0 } else { 26.0 };
            rows.push(
                View::new(
                    format!("{}/menu/thumb", options.base),
                    Widget::Surface {
                        color: ColorRole::OnSurface,
                        radius: 8.0,
                    },
                )
                .with_layout(at(Rect::new(x, y, x + 8.0, y + length)))
                .with_surface_alpha((alpha * opacity).round() as f32 / 255.0)
                .with_semantics_excluded(),
            );
        }
        let menu_content = View::group(format!("{}/menu/content", options.base), rows)
            .with_layout(at(relative(layout.menu, current)))
            .with_clip_radii(CornerRadii::default());
        let mut surface = View::new(
            format!("{}/menu", options.base),
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius,
            },
        )
        .with_layout(at(relative(current, options.viewport)))
        .with_physical_shadow(PhysicalShadow {
            elevation: if current.width() <= 0.0 || current.height() <= 0.0 {
                0.0
            } else {
                self.material_elevation.value() as f32
            },
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        })
        .with_clip_radii(corners(radius))
        .with_children([
            menu_content,
            dropdown_border(
                format!("{}/menu/border", options.base),
                radius,
                current.width(),
                current.height(),
            ),
        ]);
        if let Some(color) = content.surface_color {
            surface = surface.with_surface_color(color);
        }
        // Editable tags sit over the dismiss barrier but below a menu opening
        // upwards. Convert the field's coordinates into the overlay space.
        for chip in field_chips.iter_mut() {
            if let Some(at) = chip.layout.absolute.as_mut() {
                at.left -= options.viewport.x0 as f32;
                at.top -= options.viewport.y0 as f32;
            }
        }
        let layers = std::iter::once(barrier)
            .chain(field_chips.drain(..))
            .chain([surface]);
        Some(
            View::group(format!("{}/overlay", options.base), layers)
                .with_layout(at(options.viewport)),
        )
    }

    fn sparkle_layers(
        &self,
        key: &str,
        width: f64,
        height: f64,
        radius: f32,
        enabled: bool,
    ) -> Vec<View> {
        if !enabled {
            return Vec::new();
        }
        let layer = |suffix: &str, style: HitTargetStyle| {
            View::new(
                format!("{key}/ink/{suffix}"),
                Widget::HitTarget {
                    label: String::new(),
                },
            )
            .with_layout(at(Rect::new(0.0, 0.0, width, height)))
            .with_hit_target_style(style)
            .with_input_excluded()
            .with_semantics_excluded()
        };
        let blank = HitTargetStyle::new(ColorRole::Ink, radius, 0.0, 0.0, 0.0);
        let mut out: Vec<View> = self
            .sparkle
            .frames(key, width, height)
            .map(|(id, frame)| {
                layer(
                    &id.to_string(),
                    HitTargetStyle {
                        ink_sparkle: Some(frame),
                        ..blank
                    },
                )
            })
            .collect();
        if let Some(progress) = self.sparkle.highlight(key) {
            out.push(layer(
                "pressed",
                HitTargetStyle {
                    ink_press_progress: Some(progress),
                    ..blank
                },
            ));
        }
        out
    }
}

fn corners(radius: f32) -> CornerRadii {
    CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_right: radius,
        bottom_left: radius,
    }
}

fn at(rect: Rect) -> Layout {
    Layout {
        absolute: Some(AbsolutePosition {
            left: rect.x0 as f32,
            top: rect.y0 as f32,
        }),
        width: Some(rect.width().max(0.0) as f32),
        height: Some(rect.height().max(0.0) as f32),
        ..Layout::default()
    }
}

fn relative(rect: Rect, parent: Rect) -> Rect {
    Rect::new(
        rect.x0 - parent.x0,
        rect.y0 - parent.y0,
        rect.x1 - parent.x0,
        rect.y1 - parent.y0,
    )
}

fn dropdown_ink(radius: f32, sparkle: bool) -> HitTargetStyle {
    HitTargetStyle::new(
        ColorRole::Ink,
        radius,
        10.0 / 255.0,
        31.0 / 255.0,
        if sparkle { 0.0 } else { 31.0 / 255.0 },
    )
    .with_composited_focus()
    .with_ink_only_focus()
}

fn dropdown_border(key: String, radius: f32, width: f64, height: f64) -> View {
    let outline = View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainer,
            radius,
        },
    )
    .with_layout(at(Rect::new(0.0, 0.0, width, height)))
    .with_surface_alpha(0.0)
    .with_semantics_excluded();
    // A deflated inner rect can invert while still fitting inside the outer rect.
    if width >= 1.0 && height >= 1.0 {
        outline.with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    } else {
        outline
    }
}

fn byte_opacity(opacity: f64) -> f32 {
    (opacity * 255.0).round() as f32 / 255.0
}

fn dropdown_text_format(options: DropdownUiOptions<'_>) -> TextFormat {
    TextFormat {
        rtl: Some(options.rtl),
        platform_even_leading: true,
        ..options.text_format.unwrap_or(TextFormat {
            letter_spacing: 0.25,
            line_height: Some(1.43),
            ..TextFormat::default()
        })
    }
}

fn dropdown_text_style(format: TextFormat, size: f32) -> TextStyle {
    TextStyle {
        size: format.font_size.unwrap_or(size),
        weight: format.weight,
        letter_spacing: format.letter_spacing,
        line_height: format.line_height,
    }
}

fn text_at(
    key: String,
    text: String,
    size: f32,
    color: ColorRole,
    rect: Rect,
    format: TextFormat,
) -> View {
    View::new(
        key,
        Widget::Text {
            text,
            size,
            color,
            heading: false,
        },
    )
    .with_layout(at(rect))
    .with_text_format(format)
    .with_semantics_excluded()
}

impl<T: Clone + PartialEq> AppAnchoredDropdown<T> {
    /// Handle a command from UiTree or from an accessibility activation.
    /// Unrelated commands are returned unchanged to the host.
    pub fn handle_command(
        &mut self,
        options: DropdownUiOptions<'_>,
        command: &Command,
    ) -> DropdownUiDispatch<T> {
        self.keep_focus_enabled();
        if matches!(command, Command::Back) && self.overlay_visible() {
            let output = self.close(options.reduced_motion);
            if output.is_none() {
                return DropdownUiDispatch {
                    handled: true,
                    focus: Some(options.trigger_key()),
                    ..DropdownUiDispatch::default()
                };
            }
            return self.dispatched(options, output);
        }
        let Command::Click { key } = command else {
            return DropdownUiDispatch {
                host_command: Some(command.clone()),
                ..DropdownUiDispatch::default()
            };
        };
        if *key == options.menu_guard_key() {
            return DropdownUiDispatch {
                handled: true,
                focus: if self.open {
                    Some(options.menu_guard_key())
                } else {
                    Some(options.trigger_key())
                },
                ..DropdownUiDispatch::default()
            };
        }
        let output = if *key == options.trigger_key() {
            let was_visible = self.overlay_visible();
            let output = self.toggle(options.reduced_motion);
            if matches!(output, Some(DropdownOutput::Opened)) {
                self.mounted_restore_focus = Some(options.trigger_key());
            }
            if !was_visible
                && options.use_ink_ripple
                && options.ink_sparkle.is_none()
                && !options.reduced_motion
                && matches!(output, Some(DropdownOutput::Opened))
            {
                self.trigger_ripple = Some((
                    Point::new(
                        options.trigger.width() / 2.0,
                        options.trigger.height() / 2.0,
                    ),
                    0.0,
                ));
            }
            output
        } else if *key == options.barrier_key() {
            if !self.open {
                return DropdownUiDispatch {
                    handled: true,
                    focus: Some(options.trigger_key()),
                    ..DropdownUiDispatch::default()
                };
            }
            self.close(options.reduced_motion)
        } else if let Some(index) = self
            .items
            .iter()
            .enumerate()
            .find_map(|(index, _)| (options.item_key(index) == *key).then_some(index))
        {
            if self.item_opacity(index) <= 0.0 {
                return DropdownUiDispatch {
                    handled: true,
                    ..DropdownUiDispatch::default()
                };
            }
            self.select(index, options.reduced_motion)
        } else {
            return DropdownUiDispatch {
                host_command: Some(command.clone()),
                ..DropdownUiDispatch::default()
            };
        };
        self.dispatched(options, output)
    }

    fn dispatched(
        &mut self,
        options: DropdownUiOptions<'_>,
        output: Option<DropdownOutput<T>>,
    ) -> DropdownUiDispatch<T> {
        self.keep_focus_enabled();
        let focus = if output.is_some() {
            if self.open {
                Some(options.menu_guard_key())
            } else {
                self.mounted_restore_focus.take()
            }
        } else {
            None
        };
        DropdownUiDispatch {
            handled: true,
            output,
            host_command: None,
            focus,
        }
    }

    fn keep_focus_enabled(&mut self) {
        if self.open
            && self
                .focus_index
                .is_none_or(|index| self.items.get(index).is_none_or(|item| !item.enabled))
        {
            self.focus_index = self.items.iter().position(|item| item.enabled);
        }
    }

    fn reveal_focused_row(&mut self, layout: &DropdownLayout) {
        let Some(index) = self.focus_index else {
            return;
        };
        let top = 4.0 + index as f64 * layout.row_height;
        let bottom = top + layout.row_height;
        let current = self.current_scroll(layout);
        let next = if top < current {
            top
        } else if bottom > current + layout.menu.height() {
            bottom - layout.menu.height()
        } else {
            current
        };
        let maximum = (layout.content_height - layout.menu.height()).max(0.0);
        self.scroll(next.clamp(0.0, maximum) - current, layout);
    }

    /// Route one UiTree input exactly once. The host handles `host_command`
    /// when present and applies `focus` after rebuilding the combined tree.
    /// Mouse wheel deltas are positive when scrolling down, as in UiTree.
    pub fn dispatch_input(
        &mut self,
        tree: &mut UiTree,
        options: DropdownUiOptions<'_>,
        input: Input,
    ) -> DropdownUiDispatch<T> {
        if let Input::Key { key, shift, .. } = &input {
            if self.open {
                let focused_key = tree.keyboard_focus_key();
                let focused = self.items.iter().enumerate().find_map(|(index, item)| {
                    let item_key = options.item_key(index);
                    (item.enabled && focused_key == Some(item_key.as_str())).then_some(index)
                });
                match key {
                    KeyInput::Escape => {
                        let output = self.close(options.reduced_motion);
                        return self.dispatched(options, output);
                    }
                    KeyInput::Enter | KeyInput::Space => {
                        let output =
                            focused.and_then(|index| self.select(index, options.reduced_motion));
                        return self.dispatched(options, output);
                    }
                    KeyInput::Up | KeyInput::Down | KeyInput::Tab => {
                        tree.note_keyboard_activity();
                        let backwards = *key == KeyInput::Up || (*key == KeyInput::Tab && *shift);
                        let mut eligible = self
                            .items
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| item.enabled);
                        let moved = if backwards {
                            eligible
                                .rfind(|(index, _)| focused.is_none_or(|current| *index < current))
                        } else {
                            eligible
                                .find(|(index, _)| focused.is_none_or(|current| *index > current))
                        };
                        // The scope cycles Tab, while directional focus stops at its edges.
                        let next = moved.map(|(index, _)| index).or_else(|| {
                            if *key != KeyInput::Tab {
                                return None;
                            }
                            if backwards {
                                self.items.iter().rposition(|item| item.enabled)
                            } else {
                                self.items.iter().position(|item| item.enabled)
                            }
                        });
                        if let Some(index) = next {
                            self.focus_index = Some(index);
                            let layout = self.geometry(
                                options.trigger,
                                options.viewport,
                                options.insets,
                                options.rtl,
                            );
                            self.reveal_focused_row(&layout);
                        }
                        return DropdownUiDispatch {
                            handled: true,
                            focus: next.map(|index| options.item_key(index)),
                            ..DropdownUiDispatch::default()
                        };
                    }
                    _ => {}
                }
            } else if self.overlay_visible() && matches!(key, KeyInput::Tab | KeyInput::Escape) {
                return DropdownUiDispatch {
                    handled: true,
                    ..DropdownUiDispatch::default()
                };
            }
        }
        if let Input::Scroll { x, y, delta } = &input {
            if self.overlay_visible() {
                let layout = self.geometry(
                    options.trigger,
                    options.viewport,
                    options.insets,
                    options.rtl,
                );
                let point = Point::new(f64::from(*x), f64::from(*y));
                if self.open
                    && contains(layout.menu, point)
                    && contains(self.current_rect(&layout), point)
                {
                    self.scroll(f64::from(*delta), &layout);
                }
                return DropdownUiDispatch {
                    handled: true,
                    ..DropdownUiDispatch::default()
                };
            }
        }
        let pointer = match &input {
            Input::Pointer { x, y } | Input::PointerButton { x, y, .. } => {
                Some(Point::new(f64::from(*x), f64::from(*y)))
            }
            _ => None,
        };
        let release = match &input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            } => Some(Point::new(f64::from(*x), f64::from(*y))),
            _ => None,
        };
        let was_visible = self.overlay_visible();
        if !was_visible
            && pointer.is_some_and(|point| contains(options.trigger, point))
            && matches!(
                &input,
                Input::PointerButton {
                    phase: Phase::Down,
                    ..
                }
            )
        {
            self.pointer_previous_focus = tree.keyboard_focus_key().map(str::to_owned);
        }
        let active =
            self.overlay_visible() || pointer.is_some_and(|point| contains(options.trigger, point));
        let pointer_down = matches!(
            &input,
            Input::PointerButton {
                phase: Phase::Down,
                ..
            }
        );
        let pointer_release =
            release.is_some() || matches!(&input, Input::PointerCancel | Input::LoseFocus);
        let released_row = release.and_then(|point| {
            if !self.open
                || options.reduced_motion
                || !options.use_ink_ripple
                || options.ink_sparkle.is_some()
            {
                return None;
            }
            let (key, bounds) = tree.pressed_target()?;
            Some((
                key.to_owned(),
                Point::new(point.x - f64::from(bounds.x), point.y - f64::from(bounds.y)),
                0.0,
            ))
        });
        let command = tree.input(input);
        if let Some(mode) = options.ink_sparkle.filter(|_| !options.reduced_motion) {
            if pointer_release {
                self.sparkle.release();
            }
            if pointer_down
                && let (Some(point), Some((key, bounds))) = (pointer, tree.pressed_target())
                && ((!was_visible && key == options.trigger_key())
                    || (self.open
                        && self
                            .items
                            .iter()
                            .enumerate()
                            .any(|(index, item)| item.enabled && options.item_key(index) == key)))
            {
                self.sparkle.begin(
                    key,
                    Point::new(point.x - f64::from(bounds.x), point.y - f64::from(bounds.y)),
                    mode,
                );
            }
        }
        let Some(command) = command else {
            return DropdownUiDispatch {
                handled: active,
                ..DropdownUiDispatch::default()
            };
        };
        if self.overlay_visible()
            && !self.open
            && release.is_some_and(|point| contains(options.trigger, point))
            && matches!(&command, Command::Click { key } if *key == options.barrier_key())
        {
            let output = self.open(options.reduced_motion);
            return self.dispatched(options, output);
        }
        let result = self.handle_command(options, &command);
        if matches!(result.output, Some(DropdownOutput::Selected(_))) {
            self.item_ripple = released_row;
        }
        if matches!(result.output, Some(DropdownOutput::Opened)) {
            if !was_visible && release.is_some() {
                // A tap does not promote the Flutter InkWell to keyboard focus.
                self.mounted_restore_focus = self.pointer_previous_focus.take();
            }
            if let (Some(point), Some((position, _))) = (release, &mut self.trigger_ripple) {
                *position = Point::new(point.x - options.trigger.x0, point.y - options.trigger.y0);
            }
        }
        result
    }

    /// Touch taps use UiTree's normal pressed/released state. Dragging within
    /// the menu cancels the tap and scrolls; the caller owns platform IDs.
    /// Route touches here only when they begin on the trigger or its overlay;
    /// unrelated host touches remain with the host's own gesture adapter.
    pub fn dispatch_touch(
        &mut self,
        tree: &mut UiTree,
        options: DropdownUiOptions<'_>,
        id: u64,
        phase: DropdownTouchPhase,
        x: f32,
        y: f32,
    ) -> DropdownUiDispatch<T> {
        let point = Point::new(f64::from(x), f64::from(y));
        match phase {
            DropdownTouchPhase::Started if self.touch.is_none() => {
                let layout = self.geometry(
                    options.trigger,
                    options.viewport,
                    options.insets,
                    options.rtl,
                );
                self.touch = Some(DropdownTouch {
                    id,
                    start: point,
                    last: point,
                    inside_menu: self.open
                        && contains(layout.menu, point)
                        && contains(self.current_rect(&layout), point),
                    scrolling: false,
                    cancelled: false,
                });
                self.dispatch_input(
                    tree,
                    options,
                    Input::PointerButton {
                        x,
                        y,
                        phase: Phase::Down,
                    },
                )
            }
            DropdownTouchPhase::Moved
                if self.touch.as_ref().is_some_and(|touch| touch.id == id) =>
            {
                let (scrolling, cancelled, cancelled_now, delta) = {
                    let touch = self.touch.as_mut().expect("matching touch");
                    let began = !touch.scrolling
                        && !touch.cancelled
                        && touch.inside_menu
                        && (point.y - touch.start.y).abs() > 6.0;
                    touch.scrolling |= began;
                    let cancelled_now = !touch.scrolling
                        && !touch.cancelled
                        && ((point.y - touch.start.y).abs() > 6.0
                            || (point.x - touch.start.x).abs() > 6.0);
                    touch.cancelled |= cancelled_now;
                    let delta = touch.last.y - point.y;
                    touch.last = point;
                    (
                        touch.scrolling,
                        touch.cancelled,
                        began || cancelled_now,
                        delta,
                    )
                };
                if scrolling || cancelled {
                    if cancelled_now {
                        tree.input(Input::PointerCancel);
                        self.sparkle.release();
                    }
                    if scrolling {
                        let layout = self.geometry(
                            options.trigger,
                            options.viewport,
                            options.insets,
                            options.rtl,
                        );
                        self.scroll(delta, &layout);
                    }
                    DropdownUiDispatch {
                        handled: true,
                        ..DropdownUiDispatch::default()
                    }
                } else {
                    self.dispatch_input(tree, options, Input::Pointer { x, y })
                }
            }
            DropdownTouchPhase::Ended
                if self.touch.as_ref().is_some_and(|touch| touch.id == id) =>
            {
                let touch = self.touch.take().expect("matching touch");
                if touch.scrolling || touch.cancelled {
                    tree.input(Input::PointerCancel);
                    self.sparkle.release();
                    DropdownUiDispatch {
                        handled: true,
                        ..DropdownUiDispatch::default()
                    }
                } else {
                    self.dispatch_input(
                        tree,
                        options,
                        Input::PointerButton {
                            x,
                            y,
                            phase: Phase::Up,
                        },
                    )
                }
            }
            DropdownTouchPhase::Cancelled
                if self.touch.as_ref().is_some_and(|touch| touch.id == id) =>
            {
                self.touch = None;
                tree.input(Input::PointerCancel);
                DropdownUiDispatch {
                    handled: true,
                    ..DropdownUiDispatch::default()
                }
            }
            _ => DropdownUiDispatch::default(),
        }
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x0 && point.x <= rect.x1 && point.y >= rect.y0 && point.y <= rect.y1
}
