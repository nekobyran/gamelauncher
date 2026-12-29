use super::*;

/// Paint a Material button with externally clocked hover/focus/pressed state
/// layers and InkRipple. The host owns frame scheduling and pointer origin.
pub fn paint_button_with_motion(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    ink: InkFrame,
) -> bool {
    let Widget::Button { label, style } = &node.widget else {
        return false;
    };
    draw_button_with_ink(
        scene,
        rect(node.bounds),
        label,
        *style,
        node,
        theme,
        font,
        Some(ink),
    );
    true
}

pub(super) fn draw_button(
    scene: &mut Scene,
    bounds: Rect,
    label: &str,
    style: ButtonStyle,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
) {
    let ink = node
        .hit_target_style
        .filter(|_| !node.disabled)
        .and_then(|style| style.ink_ripple)
        .map(|ripple| InkFrame {
            ripple: Some(ripple),
            ..Default::default()
        });
    draw_button_with_ink(scene, bounds, label, style, node, theme, font, ink);
}

fn draw_button_with_ink(
    scene: &mut Scene,
    bounds: Rect,
    label: &str,
    style: ButtonStyle,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    ink: Option<InkFrame>,
) {
    let c = &theme.scheme;
    let background = match style {
        ButtonStyle::Filled => Some(c.primary),
        ButtonStyle::Tonal => Some(c.secondary_container),
        ButtonStyle::Elevated => Some(c.surface_container_low),
        ButtonStyle::Outlined | ButtonStyle::Text => None,
    };
    let foreground = match (node.disabled, style) {
        (true, _) => c.on_surface,
        (_, ButtonStyle::Outlined) if node.segment.is_some() => c.on_surface,
        (_, ButtonStyle::Filled) => c.on_primary,
        (_, ButtonStyle::Tonal) => c.on_secondary_container,
        _ => c.primary,
    };
    let wrap_inset = node.button_inset.filter(|_| {
        node.text_format.is_some_and(|format| format.overflow == TextOverflow::Wrap)
    });
    let visual_height = match theme.config.density {
        Density::Compact if wrap_inset.is_some() => bounds.height(),
        // FlutterDesign desktop buttons: 40dp minimum minus the 8dp
        // VisualDensity.compact adjustment.
        Density::Compact => 32.0,
        Density::Comfortable => 44.0,
        _ => 40.0,
    };
    let (width, height) = node
        .button_visual
        .map_or((bounds.width(), visual_height), |visual| {
            (f64::from(visual.size.width), f64::from(visual.size.height))
        });
    let half_width = bounds.width().min(width) * 0.5;
    let half_height = bounds.height().min(height) * 0.5;
    let centered = Rect::from_center_size(bounds.center(), (2.0 * half_width, 2.0 * half_height));
    let visual = node.button_visual.map_or(centered, |spec| {
        // Flutter Wrap places each child at the sum of preceding intrinsic
        // widths. Preserve that fractional origin for expressive outlines.
        if node.button_inset.is_some() && node.segment.is_none() {
            // A mobile Material keeps the fractional horizontal advance of
            // its siblings but paints at the device-aligned line origin.
            #[cfg(target_os = "android")]
            {
                let y = snap_to_device_pixel(centered.y0, theme.device_pixel_ratio);
                return Rect::new(centered.x0, y, centered.x1, y + centered.height());
            }
            #[cfg(not(target_os = "android"))]
            return centered;
        }
        let x = snap_to_device_pixel(centered.x0, spec.device_pixel_ratio);
        let y = snap_to_device_pixel(centered.y0, spec.device_pixel_ratio);
        Rect::new(x, y, x + 2.0 * half_width, y + 2.0 * half_height)
    });
    let base_size = node.button_visual.map_or(
        if theme.config.density == Density::Compact {
            13.0
        } else {
            14.0
        },
        |visual| visual.label_size,
    );
    let minimum_padding = if let Some(inset) = wrap_inset {
        f64::from(inset)
    } else if node.button_visual.is_some() {
        0.0
    } else {
        8.0
    };
    let (label_style, overflow) = text_style(theme, base_size, node.text_format);
    let direction = text_direction(node.text_format);
    let indicator_width = if node.animation_ms.is_some() || node.button_leading_icon.is_some() {
        f64::from(ui_core::model::BUTTON_LOADING_WIDTH).min(visual.width())
    } else {
        0.0
    };
    let visible_width = (visual.width() - 2.0 * minimum_padding - indicator_width).max(0.0) as f32;
    let fit = |font: &mut CpuRenderer, value: &str| {
        font.measure_styled_text_in_direction(value, label_style, None, direction)
    };
    let label = match overflow {
        TextOverflow::Wrap | TextOverflow::ScaleDownRight => std::borrow::Cow::Borrowed(label),
        TextOverflow::Ellipsis => {
            ellipsize_line(label, Some(visible_width), |value| fit(font, value).width)
        }
    };
    let paragraph_width = wrap_inset.map(|_| visible_width.max(1.0));
    let metrics =
        font.measure_styled_text_in_direction(&label, label_style, paragraph_width, direction);
    let content_width = f64::from(metrics.width) + indicator_width;
    // Taffy stores the final width as f32. Reconstruct intrinsic geometry
    // before computing the arc endpoints and centering the leading slot.
    let mut visual = visual;
    if let Some(inset) = node.button_inset {
        let intrinsic = content_width + 2.0 * f64::from(inset);
        if intrinsic as f32 == visual.width() as f32 {
            visual.x1 = visual.x0 + intrinsic;
        }
    }
    let segment_bounds = node.segment.map(|segment| {
        let column = if node.rtl {
            segment.count - 1 - segment.index
        } else {
            segment.index
        };
        let left = visual.x0 - column as f64 * visual.width();
        let group = Rect::new(
            left,
            visual.y0,
            left + segment.count as f64 * visual.width(),
            visual.y1,
        );
        scene.push_clip_path(RenderPath::rounded_rect(
            group.inset(-1.0),
            half_height - 1.0,
        ));
        group
    });
    let corners = node.clip_radii.map(|r| {
        let r = r.normalized(visual.width() as f32, visual.height() as f32);
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(f64::from)
    });
    let path = || match corners {
        Some(radii) => RenderPath::rounded_rect_corners_outline(visual, radii),
        None => RenderPath::rounded_rect_outline(visual, half_height),
    };
    let highlight = |scene: &mut Scene, color: Color, opacity: f32| {
        if corners.is_some() {
            scene.fill_path(path(), color.with_alpha((opacity * 255.0).round() / 255.0));
        } else {
            draw_ink_highlight(scene, visual, half_height, color, opacity);
        }
    };
    if let Some(background) = background {
        if style == ButtonStyle::Elevated && !node.disabled {
            scene.shadow(
                Rect::new(visual.x0, visual.y0 + 1.0, visual.x1, visual.y1 + 1.0),
                half_height as f32,
                2.0,
                theme.from_scheme(|s| s.shadow).with_alpha(0.22),
            );
        }
        let fill = if node.disabled && node.button_inset.is_some() {
            // FilledButton uses Color.withOpacity, rounding alpha to 8 bits.
            theme.from_scheme(|c| c.on_surface).with_alpha(31.0 / 255.0)
        } else if node.disabled {
            blend(c.surface, c.on_surface, 0.12)
        } else {
            theme.from_scheme(|_| background)
        };
        // Material paints the StadiumBorder's conic path, not a cubic
        // approximation of the button's rounded rectangle.
        if node.button_inset.is_some()
            && node.segment.is_none()
            && let Some([a, b, c, d]) = corners
        {
            let local = Rect::from_origin_size((0., 0.), visual.size());
            scene.push_transform(Affine::translate(visual.origin().to_vec2()));
            let outline = if a == b && a == c && a == d {
                RenderPath::rounded_rect_arcs(local, a)
            } else {
                RenderPath::rounded_corner_arcs(local, [a, b, c, d])
            };
            scene.fill_path(outline, fill);
            scene.pop_transform();
        } else {
            scene.fill_path(path(), fill);
        }
    }
    let text = theme.from_scheme(|_| foreground);
    if let Some(frame) = ink {
        if frame.focus > 0.0 && node.ink_focus_highlight {
            highlight(scene, text, 0.10 * frame.focus);
        }
        if frame.hover > 0.0 {
            highlight(scene, text, 0.08 * frame.hover);
        }
        if frame.press > 0.0 {
            highlight(scene, text, 0.10 * frame.press);
        }
        if let Some(ripple) = frame.ripple {
            // RenderInkFeatures clips in the moving Material's local coordinates.
            // Snapping the clip separately from the pointer shifts the ripple
            // by up to half a device pixel during a fractional slide.
            let local = Rect::from_origin_size((0.0, 0.0), centered.size());
            let center = Point::new(
                ripple.center[0] - (centered.x0 - bounds.x0),
                ripple.center[1] - (centered.y0 - bounds.y0),
            );
            scene.push_transform(Affine::translate(centered.origin().to_vec2()));
            scene.push_clip(local);
            scene.push_clip_path(match corners {
                Some(radii) => RenderPath::rounded_rect_corners_outline(local, radii),
                None => RenderPath::rounded_rect(local, half_height),
            });
            scene.fill_circle(
                center,
                ripple.radius,
                // Flutter InkRipple drives an IntTween and applies withAlpha before rasterization.
                text.with_alpha((26.0 * ripple.opacity).round() as f32 / 255.0),
            );
            scene.pop_clip();
            scene.pop_clip();
            scene.pop_transform();
        }
    } else if let Some(progress) = node.button_hover_progress {
        if node.ink_focus_highlight || node.pressed {
            highlight(scene, text, 0.10);
        }
        if progress > 0.0 {
            highlight(scene, text, progress * (20.0 / 255.0));
        }
    } else {
        let state = if node.pressed || node.ink_focus_highlight {
            0.12
        } else if node.hovered {
            0.08
        } else {
            0.0
        };
        if state > 0.0 {
            if style == ButtonStyle::Text {
                highlight(scene, text, state);
            } else {
                if corners.is_some() {
                    scene.fill_path(path(), text.with_alpha(state));
                } else {
                    scene.fill_rect(visual, half_height, text.with_alpha(state));
                }
            }
        }
    }
    if node.segment.is_none()
        && (style == ButtonStyle::Outlined
            || (node.ink_focus_highlight
                && (node.button_hover_progress.is_none() || corners.is_some())))
    {
        let stroke = theme.from_scheme(|c| {
            if node.ink_focus_highlight && corners.is_some() && style == ButtonStyle::Filled {
                c.on_primary
            } else if node.ink_focus_highlight {
                c.primary
            } else {
                c.outline
            }
        });
        let (width, inset) = node.button_visual.map_or((1.0, -0.5), |visual| {
            let width = f64::from(visual.outline_width);
            (width, width * 0.5)
        });
        let stroke = if node.disabled && node.button_inset.is_some() {
            theme.from_scheme(|c| c.on_surface).with_alpha(31.0 / 255.0)
        } else {
            stroke.with_alpha(if node.disabled { 0.12 } else { 1.0 })
        };
        let custom = node.button_visual.is_some();
        let bounds = visual.inset(if custom { -inset } else { inset });
        if let Some(radii) = corners {
            let radii = radii.map(|radius| (radius - inset).max(0.0));
            scene.stroke_path(
                RenderPath::rounded_rect_corners_outline(bounds, radii),
                stroke,
                width,
            );
        } else {
            scene.stroke_rect(
                bounds,
                if custom {
                    (half_height - inset).max(0.0)
                } else {
                    half_height
                },
                stroke,
                width,
            );
        }
    }
    let width = content_width;
    let style = label_style;
    // Material text buttons with an icon use 12 dp on the leading edge
    // and 16 dp on the trailing edge. Scaled labels reduce this asymmetry.
    let bias = if node.segment.is_some() && node.button_leading_icon.is_some() {
        let scale = f64::from(style.size) / 14.0;
        let shift = (2.0 - scale).clamp(0.0, 1.0) * 2.0;
        if node.rtl { shift } else { -shift }
    } else if let Some(spec) = node.button_visual {
        let shift = f64::from(spec.leading_bias);
        if node.rtl { shift } else { -shift }
    } else {
        0.0
    };
    let start = visual.x0 + ((visual.width() - width) * 0.5 + bias).max(minimum_padding);
    let x = start + if node.rtl { 0.0 } else { indicator_width };
    let even_leading = node
        .text_format
        .is_some_and(|format| format.platform_even_leading);
    let line_height = if even_leading {
        metrics.height.round()
    } else {
        metrics.height
    };
    let y = visual.center().y - f64::from(line_height) * 0.5;
    let origin = Point::new(x, y);
    let color = text.with_alpha(match (node.disabled, node.button_inset) {
        (true, Some(_)) => 97.0 / 255.0,
        (true, None) => 0.38,
        _ => 1.0,
    });
    if node.button_inset.is_some() && node.segment.is_none() {
        scene.push_clip_path(path());
    } else {
        scene.push_clip(visual);
    }
    if let Some(elapsed) = node.animation_ms {
        let cx = if node.rtl {
            start + width - 9.0
        } else {
            start + 9.0
        };
        // Flutter records the progress painter in its own 18 dp box. Apply
        // the parent placement after the local arc has been constructed.
        scene.push_transform(Affine::translate((cx - 9.0, visual.center().y - 9.0)));
        super::progress::paint_loading_ring(scene, Point::new(9.0, 9.0), elapsed, theme);
        scene.pop_transform();
    } else if let Some(icon) = node.button_leading_icon {
        let left = if node.rtl {
            start + width - 18.0
        } else {
            start
        };
        let top = visual.center().y - 9.0;
        crate::icons::draw(
            scene,
            Rect::new(left, top, left + 18.0, top + 18.0),
            icon,
            18.0,
            color,
            node.rtl,
        );
    }
    if even_leading {
        // Give RTL paragraphs the available label box. Right alignment consumes
        // the leading half-spacing while keeping the label and icon centered.
        let (origin, paragraph_width) =
            if node.segment.is_some() && node.rtl && visible_width > metrics.width {
                (
                    Point::new(x - f64::from(visible_width - metrics.width), y),
                    Some(visible_width),
                )
            } else {
                (origin, paragraph_width)
            };
        scene.styled_text_in_direction_with_platform_even_leading(
            origin,
            &label,
            style,
            paragraph_width,
            direction,
            color,
        );
    } else {
        scene.styled_text_in_direction(origin, &label, style, paragraph_width, direction, color);
    }
    scene.pop_clip();
    if let (Some(segment), Some(group)) = (node.segment, segment_bounds) {
        scene.pop_clip();
        let outline = theme.from_scheme(|c| c.outline);
        let disabled = theme.from_scheme(|c| c.on_surface).with_alpha(0.12);
        if segment.index > 0 {
            let x = if node.rtl { visual.x1 } else { visual.x0 };
            let mut line = RenderPath::new();
            line.move_to((x, visual.y0));
            line.line_to((x, visual.y1));
            let color = if node.disabled && segment.previous_disabled {
                disabled
            } else {
                outline
            };
            scene.stroke_path(line, color, 1.0);
        }
        scene.push_clip_hard(visual);
        scene.fill_rounded_rect_border(
            group,
            half_height,
            1.0,
            if node.disabled { disabled } else { outline },
        );
        scene.pop_clip();
    }
}

/// Paint a styled `HitTarget` with Material InkWell state layers and ripple.
/// Unlike the immediate default state, focus/hover/press are independent and
/// fade with their own timelines, matching Flutter's InkHighlight instances.
pub fn paint_hit_target_with_motion(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    style: ui_core::model::HitTargetStyle,
    ink: InkFrame,
) -> bool {
    if node.disabled || !matches!(node.widget, Widget::HitTarget { .. }) {
        return false;
    }
    let box_ = rect(node.bounds);
    let layer = style.bounds.map_or(box_, |bounds| {
        Rect::new(
            box_.x0 + f64::from(bounds.x),
            box_.y0 + f64::from(bounds.y),
            box_.x0 + f64::from(bounds.x + bounds.width),
            box_.y0 + f64::from(bounds.y + bounds.height),
        )
    });
    let layer_color = |scene: &mut Scene, role, alpha: f32| {
        if alpha <= 0.0 {
            return;
        }
        let color = theme.color(role);
        if style.rounded_ink {
            let coverage = (alpha * 255.0).round() / 255.0;
            scene.fill_rounded_rect(layer, f64::from(style.radius), color.with_alpha(coverage));
        } else {
            draw_ink_highlight(scene, layer, f64::from(style.radius), color, alpha);
        }
    };
    if node.ink_focus_highlight {
        layer_color(scene, style.focus_color, style.focus_opacity * ink.focus);
    }
    layer_color(scene, style.hover_color, style.hover_opacity * ink.hover);
    layer_color(
        scene,
        style.pressed_color,
        style.pressed_opacity * ink.press,
    );
    if let Some(ripple) = ink.ripple {
        let [r, g, b, alpha] = match style.ink_overlay {
            Some((role, alpha)) => {
                let [r, g, b, _] = theme.color(role).to_rgba8();
                [r, g, b, alpha]
            }
            None if theme.config.dark => [204, 204, 204, 64],
            None => [200, 200, 200, 102],
        };
        let offset_x = layer.x0 - box_.x0;
        let offset_y = layer.y0 - box_.y0;
        let center = Point::new(
            layer.x0 + ripple.center[0] - offset_x,
            layer.y0 + ripple.center[1] - offset_y,
        );
        scene.push_clip_path(RenderPath::rounded_rect(layer, f64::from(style.radius)));
        scene.fill_circle(
            center,
            ripple.radius,
            Color::rgba(r, g, b, (f64::from(alpha) * ripple.opacity).round() as u8),
        );
        scene.pop_clip();
    }
    if !style.suppress_focus_outline
        && node.keyboard_focused
        && node.ink_focus_highlight
        && layer.width() > 2.0
        && layer.height() > 2.0
    {
        scene.stroke_rect(
            layer.inset(-1.0),
            f64::from((style.radius - 1.0).max(0.0)),
            theme.color(style.focus_color),
            2.0,
        );
    }
    true
}

#[cfg(test)]
#[test]
fn expressive_paint_sizes_and_connected_corners() {
    use crate::{
        AppButtonSize, AppConnectedButtonGroup, AppExpressiveButton, AppSizeTokens, ThemeConfig,
    };
    use ui_core::{UiTree, View};
    let theme = Theme::new(ThemeConfig::default());
    let mut renderer = CpuRenderer::new();
    let mut tree = UiTree::default();
    let mut draw = |view: View| {
        tree.reconcile(View::group("root", [view])).unwrap();
        tree.layout(Size::new(160., 80.), |_, _, _| Size::new(24., 16.))
            .unwrap();
        let snapshot = tree.snapshot(0);
        let scene = paint(&snapshot, &theme, &mut renderer);
        let pixels = renderer.render(&scene, 160, 80, 1.).unwrap().rgba;
        (snapshot, pixels)
    };
    for size in AppButtonSize::ALL {
        let button = AppExpressiveButton::new("A", ButtonStyle::Filled)
            .size(size)
            .width(128.)
            .view("action");
        let (snapshot, rgba) = draw(button);
        let b = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "action")
            .unwrap()
            .bounds;
        assert_eq!(b.height, AppSizeTokens::button(size).height.max(48.));
        let surface = &rgba[4 * 159..4 * 160];
        let rows = (0..80)
            .filter(|y| {
                let offset = 4 * (160 * y + 64);
                &rgba[offset..offset + 4] != surface
            })
            .count();
        assert_eq!(
            rows,
            AppSizeTokens::button(size).height as usize,
            "{size:?}"
        );
    }
    let mut group = AppConnectedButtonGroup::new(
        ["A", "B"].map(|name| AppExpressiveButton::new(name, ButtonStyle::Filled).width(72.)),
    );
    group.style = ButtonStyle::Filled;
    let (_, rgba) = draw(group.view("actions"));
    let pixel = |x: usize, y: usize| &rgba[4 * (160 * y + x)..4 * (160 * y + x + 1)];
    assert_eq!(pixel(2, 2), pixel(159, 2));
    assert_ne!(pixel(69, 2), pixel(159, 2));
    assert_ne!(pixel(76, 2), pixel(159, 2));
    assert_eq!(pixel(143, 2), pixel(159, 2));
}

#[test]
fn expressive_press_retargets_shared_geometry_and_stops_when_reduced() {
    use std::time::Duration;
    use ui_core::{Input, Phase, UiTree};
    let action = crate::AppExpressiveButton::new("保存", ButtonStyle::Filled).width(120.0);
    let mut tree = UiTree::default();
    let mount = |tree: &mut UiTree| {
        tree.reconcile(action.view("save")).unwrap();
        tree.layout(Size::new(120., 48.), |_, _, _| Size::new(32., 20.))
            .unwrap();
    };
    let radius = |tree: &UiTree| tree.snapshot(0).nodes[0].clip_radii.unwrap().top_left;
    let down = || Input::PointerButton {
        x: 60.,
        y: 24.,
        phase: Phase::Down,
    };
    mount(&mut tree);
    assert_eq!(radius(&tree), 24.);
    assert!(!tree.node_contains("save", 4., 4.));
    tree.input(down());
    tree.advance_animations(Duration::from_millis(40));
    let moving = radius(&tree);
    assert!(moving < 24. && moving > 8.);
    mount(&mut tree);
    assert_eq!(radius(&tree), moving);
    tree.input(Input::PointerCancel);
    tree.advance_animations(Duration::from_millis(4));
    assert!(radius(&tree) < moving);
    tree.advance_animations(Duration::from_secs(1));
    assert_eq!(radius(&tree), 24.);
    assert!(!tree.has_animated_button_shape());
    tree.input(down());
    tree.advance_animations(Duration::from_millis(140));
    assert!(radius(&tree) < 8.);
    assert!(tree.node_contains("save", 4., 4.));
    let mut renderer = CpuRenderer::new();
    let theme = Theme::new(crate::ThemeConfig::default());
    let draw = |tree: &UiTree, renderer: &mut CpuRenderer| {
        let scene = super::paint(&tree.snapshot(0), &theme, renderer);
        let frame = renderer.render(&scene, 120, 48, 1.).unwrap();
        let i = (4 * 120 + 4) * 4;
        frame.rgba[i..i + 4].to_vec()
    };
    let pressed = draw(&tree, &mut renderer);
    tree.advance_with_motion_preference(Duration::ZERO, true);
    assert_eq!(radius(&tree), 8.);
    assert!(!tree.has_animated_button_shape());
    tree.input(Input::PointerCancel);
    assert_eq!(radius(&tree), 24.);
    assert_ne!(draw(&tree, &mut renderer), pressed);
    tree.advance_with_motion_preference(Duration::ZERO, false);
    tree.input(down());
    tree.advance_animations(Duration::from_millis(20));
    tree.reconcile(ui_core::View::group("empty", [])).unwrap();
    assert!(!tree.has_animated_button_shape());
}

#[test]
fn expressive_hover_reverses_with_velocity_and_remains_bounded() {
    use std::time::Duration;
    use ui_core::{Input, UiTree};
    let mut tree = UiTree::default();
    tree.reconcile(crate::AppExpressiveButton::new("编辑", ButtonStyle::Tonal).view("edit"))
        .unwrap();
    tree.layout(Size::new(120., 48.), |_, _, _| Size::new(32., 20.))
        .unwrap();
    let alpha = |tree: &UiTree| tree.snapshot(0).nodes[0].button_hover_progress.unwrap();
    tree.input(Input::Pointer { x: 60., y: 24. });
    tree.advance_animations(Duration::from_millis(16));
    let rising = alpha(&tree);
    assert!(rising > 0.0 && rising < 1.0);
    tree.input(Input::PointerLeft);
    assert_eq!(alpha(&tree), rising);
    tree.advance_animations(Duration::from_millis(2));
    assert!(alpha(&tree) > rising && alpha(&tree) <= 1.0);
    tree.advance_with_motion_preference(Duration::ZERO, true);
    assert_eq!(alpha(&tree), 0.0);
    tree.input(Input::Pointer { x: 60., y: 24. });
    assert_eq!(alpha(&tree), 1.0);
    assert!(!tree.has_animated_button_hover());
}
