use super::*;

pub(super) fn paint_progress_bar(
    scene: &mut Scene,
    node: &NodeSnapshot,
    bounds: Rect,
    value: Option<f32>,
    track: ColorRole,
    thickness: f32,
    theme: &Theme,
) {
    let height = f64::from(thickness).min(bounds.height());
    let center = bounds.center().y;
    let rail = Rect::new(
        bounds.x0,
        center - height / 2.0,
        bounds.x1,
        center + height / 2.0,
    );
    // An explicit ClipRRect wraps both rectangular paints. Painting a
    // rounded track before that clip changes coverage at fractional y.
    if node.clip_radii.is_some() {
        scene.fill_rounded_rect(rail, 0., theme.color(track));
    } else {
        scene.fill_rect(rail, height / 2.0, theme.color(track));
        scene.push_clip_path(RoundedRect::from_rect(rail, height / 2.0).to_path(0.1));
    }

    let primary = theme.color(ColorRole::Primary);
    let mut fill = |mut start: f64, mut end: f64| {
        if end <= start {
            return;
        }
        if node.rtl {
            (start, end) = (1.0 - end, 1.0 - start);
        }
        scene.fill_rounded_rect(
            Rect::new(
                rail.x0 + start * rail.width(),
                rail.y0,
                rail.x0 + end * rail.width(),
                rail.y1,
            ),
            0.0,
            primary,
        );
    };
    if let Some(value) = value {
        fill(0.0, f64::from(value));
    } else if theme.config.reduce_motion {
        fill(0.25, 0.60);
    } else {
        // Material3's 1800ms linear indicator, as used by Flutter 3.47.8.
        let t = node.animation_ms.unwrap_or_default().rem_euclid(1800.0);
        fill(
            progress_curve(t, 333.0, 1083.0, 0.4, 1.0),
            progress_curve(t, 0.0, 750.0, 0.2, 0.8),
        );
        fill(
            progress_curve(t, 1267.0, 1800.0, 0.1, 0.45),
            progress_curve(t, 1000.0, 1567.0, 0.0, 0.65),
        );
    }
    if node.clip_radii.is_none() {
        scene.pop_clip();
    }
}

fn progress_curve(t: f64, start: f64, end: f64, x1: f64, x2: f64) -> f64 {
    if t <= start {
        return 0.0;
    }
    if t >= end {
        return 1.0;
    }
    let x = (t - start) / (end - start);
    let (mut a, mut b) = (0.0, 1.0);
    for _ in 0..18 {
        let u = (a + b) * 0.5;
        let v = 1.0 - u;
        let value = 3.0 * v * v * u * x1 + 3.0 * v * u * u * x2 + u * u * u;
        if value < x {
            a = u;
        } else {
            b = u;
        }
    }
    let u = (a + b) * 0.5;
    u * u * (3.0 - 2.0 * u)
}

/// Flutter CircularProgressIndicator uses separate sweep and rotation cycles.
pub(super) fn paint_loading_ring(scene: &mut Scene, center: Point, ms: f64, theme: &Theme) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let color = theme.color(ColorRole::Primary);
    if theme.config.reduce_motion {
        let arc = RenderPath::circular_arc(center, 9.0, -FRAC_PI_2, 0.75 * (TAU - 0.001));
        scene.stroke_path(arc, color, 2.0);
        return;
    }
    let phase = (ms / 1333.0).fract();
    let head = flutter_cubic(phase * 2.0, 0.4, 0.0, 0.2, 1.0);
    let tail = flutter_cubic(phase * 2.0 - 1.0, 0.4, 0.0, 0.2, 1.0);
    let start = (3.0 * tail + phase - 1.0) * FRAC_PI_2 + (ms / 2222.0).fract() * TAU;
    let sweep = (3.0 * (head - tail) * FRAC_PI_2).max(0.001);
    scene.stroke_path_square(
        RenderPath::circular_arc(center, 9.0, start, sweep),
        color,
        2.0,
    );
}

#[test]
fn loading_button_keeps_label_and_stops_ring_on_reduce_or_completion() {
    use std::time::Duration;
    use ui_core::UiTree;
    let mut tree = UiTree::default();
    let button = crate::AppExpressiveButton::new("保存", ButtonStyle::Filled).width(140.0);
    tree.reconcile(button.clone().loading(true).view("save"))
        .unwrap();
    tree.layout(Size::new(140.0, 48.0), |_, _, _| Size::new(30.0, 18.0))
        .unwrap();
    let mut renderer = CpuRenderer::new();
    let mut draw = |tree: &UiTree, reduced: bool| {
        let theme = Theme::new(crate::ThemeConfig {
            reduce_motion: reduced,
            ..Default::default()
        });
        let frame = tree.snapshot(1);
        let node = &frame.nodes[0];
        assert!(matches!(&node.widget, Widget::Button { label, .. } if label == "保存"));
        assert!(node.disabled && node.animation_ms.is_some());
        let scene = super::paint(&frame, &theme, &mut renderer);
        renderer.render(&scene, 140, 48, 1.0).unwrap().rgba
    };
    let initial = draw(&tree, false);
    let stable = draw(&tree, true);
    tree.advance_animations(Duration::from_millis(330));
    assert_ne!(initial, draw(&tree, false));
    assert_eq!(stable, draw(&tree, true));
    tree.reconcile(button.view("save")).unwrap();
    let frame = tree.snapshot(2);
    assert!(frame.nodes[0].animation_ms.is_none());
    assert!(!frame.nodes[0].disabled);
}

pub(super) fn paint_pill_slider(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    spec: &ui_core::model::SliderVisual,
    range: (f32, f32, f32),
) {
    let (value, min, max) = range;
    let raw = if min == max {
        0.0
    } else {
        (f64::from(value) - f64::from(min)) / (f64::from(max) - f64::from(min))
    };
    let fraction = match spec.divisions {
        Some(n) if n > 0 => (raw * f64::from(n)).round() / f64::from(n),
        _ => raw,
    };
    let colors = pill_slider_colors(theme, node.disabled);
    ui_render::PillSlider {
        track_height: spec.track_height,
        outline_width: spec.outline_width,
        unit: spec.unit,
        label_size: (spec.font_size * theme.config.text_scale).min(20.0) * spec.unit,
        tracking: spec.tracking,
        fraction,
        divisions: spec.divisions,
        rtl: node.rtl,
        highlighted: node.keyboard_focused || node.pressed,
    }
    .paint(
        scene,
        rect(node.bounds),
        &colors,
        &spec.display,
        &mut |label, style| {
            let size = font.measure_styled_text(label, style);
            ui_render::Size::new(size.width.into(), size.height.into())
        },
    );
}

// Flutter FilledButton uses byte-rounded opacity for disabled background and foreground.
// AppSlider sets the remaining track and tick alphas with Color.withValues.
fn pill_slider_colors(theme: &Theme, disabled: bool) -> ui_render::SliderColors {
    let primary = theme.color(ColorRole::Primary);
    let on_primary = theme.color(ColorRole::OnPrimary);
    let on_surface = theme.color(ColorRole::OnSurface);
    if disabled {
        ui_render::SliderColors {
            active: on_surface.with_alpha(31.0 / 255.0),
            inactive: theme
                .color(ColorRole::SurfaceContainerHighest)
                .with_alpha(0.12),
            outline: on_surface.with_alpha(0.12),
            thumb: on_surface.with_alpha(97.0 / 255.0),
            thumb_text: if theme.config.dark {
                theme.color(ColorRole::Surface)
            } else {
                on_surface
            },
            tick: on_surface.with_alpha(0.38),
            overlay: on_surface.with_alpha(0.0),
        }
    } else {
        ui_render::SliderColors {
            active: primary,
            inactive: theme.color(ColorRole::SurfaceContainerHighest),
            outline: theme.color(ColorRole::Outline),
            thumb: on_primary,
            thumb_text: primary,
            tick: on_primary.with_alpha(0.62),
            overlay: on_primary.with_alpha(0.18),
        }
    }
}

#[test]
fn disabled_slider_uses_button_and_switch_roles() {
    for dark in [false, true] {
        let theme = Theme::new(crate::ThemeConfig {
            dark,
            ..Default::default()
        });
        let colors = pill_slider_colors(&theme, true);
        let on_surface = theme.color(ColorRole::OnSurface);
        assert_eq!(colors.active, on_surface.with_alpha(31.0 / 255.0));
        assert_eq!(colors.thumb, on_surface.with_alpha(97.0 / 255.0));
        assert_eq!(
            colors.inactive,
            theme
                .color(ColorRole::SurfaceContainerHighest)
                .with_alpha(0.12)
        );
        assert_eq!(
            colors.thumb_text,
            theme.color(if dark {
                ColorRole::Surface
            } else {
                ColorRole::OnSurface
            })
        );
        assert_eq!(colors.tick, on_surface.with_alpha(0.38));
    }
}
