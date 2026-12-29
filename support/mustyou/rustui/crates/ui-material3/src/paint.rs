use crate::{
    Density, Theme, blend,
    motion::{FilledInputMotion, InkFrame},
    rect,
};
use std::borrow::Borrow;
use ui_core::{
    Bounds, ColorRole, CornerRadii, NodeSnapshot, ShapeClipBehavior, Size, Snapshot, TextFormat,
    TextOverflow, Widget, WidgetKind,
    model::{ButtonStyle, snap_to_device_pixel},
    text::ellipsize_line,
};
use ui_render::{
    Affine, BezPath, Color, CpuRenderer, Path as RenderPath, Point, Rect, RoundedRect, Scene,
    Shape, TextDirection, TextStyle,
};

/// 对齐 Flutter Cubic 的横坐标二分和端点处理。
fn flutter_cubic(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let axis = |u: f64, a: f64, b: f64| {
        3.0 * a * (1.0 - u) * (1.0 - u) * u + 3.0 * b * (1.0 - u) * u * u + u * u * u
    };
    let (mut low, mut high) = (0.0, 1.0);
    loop {
        let mid = (low + high) * 0.5;
        let x = axis(mid, x1, x2);
        if (t - x).abs() < 0.001 {
            return axis(mid, y1, y2);
        }
        if x < t {
            low = mid;
        } else {
            high = mid;
        }
    }
}

mod button;
mod progress;

use button::draw_button;
pub use button::{paint_button_with_motion, paint_hit_target_with_motion};
use progress::paint_progress_bar;

pub fn measure(
    renderer: &mut CpuRenderer,
    theme: &Theme,
    text: &str,
    size: f32,
    width: Option<f32>,
) -> Size {
    measure_styled(renderer, theme, text, size, width, None)
}

fn display_ellipsis<'a>(
    renderer: &mut CpuRenderer,
    text: &'a str,
    width: Option<f32>,
    style: TextStyle,
    direction: TextDirection,
) -> std::borrow::Cow<'a, str> {
    let mut line = ellipsize_line(text, width, |candidate| {
        renderer
            .measure_styled_text_in_direction(candidate, style, None, direction)
            .width
    });
    // This mark belongs only to the shaped copy. The source and accessibility
    // label still contain the complete text, without a mark or ellipsis.
    if let std::borrow::Cow::Owned(value) = &mut line {
        if let Some(prefix) = value.strip_suffix('…') {
            if let Some(mark) = renderer.ellipsis_direction_mark(prefix, style, direction) {
                value.insert(prefix.len(), mark);
            }
        }
    }
    line
}

pub fn measure_styled(
    renderer: &mut CpuRenderer,
    theme: &Theme,
    text: &str,
    size: f32,
    width: Option<f32>,
    format: Option<TextFormat>,
) -> Size {
    let (style, overflow) = text_style(theme, size, format);
    let direction = text_direction(format);
    #[cfg(target_os = "android")]
    if format.is_some_and(|f| f.platform_even_leading)
        && style.line_height.is_some_and(|h| h > 0.0)
        && overflow == TextOverflow::Wrap
    {
        let (metrics, _) = renderer.measure_even_paragraph(text, style, width, direction);
        return Size::new(metrics.width, metrics.height);
    }
    let metrics = match overflow {
        TextOverflow::ScaleDownRight => {
            let natural = renderer.measure_styled_text_in_direction(text, style, None, direction);
            if let Some(limit) = width.filter(|limit| *limit < natural.width && natural.width > 0.0)
            {
                return Size::new(limit, natural.height * (limit / natural.width));
            }
            natural
        }
        TextOverflow::Wrap => {
            renderer.measure_styled_text_in_direction(text, style, width, direction)
        }
        TextOverflow::Ellipsis => {
            let line = display_ellipsis(renderer, text, width, style, direction);
            renderer.measure_styled_text_in_direction(&line, style, None, direction)
        }
    };
    let height = if format.is_some_and(|f| f.platform_even_leading)
        && let Some(line) = style
            .line_height
            .map(|h| h * style.size)
            .filter(|h| *h > 0.)
    {
        // SkParagraph advances by the rounded height of each line.
        (metrics.height / line).round() * line.round()
    } else {
        metrics.height
    };
    Size::new(metrics.width, height)
}

fn text_direction(format: Option<TextFormat>) -> TextDirection {
    match format.and_then(|format| format.rtl) {
        Some(true) => TextDirection::RightToLeft,
        Some(false) => TextDirection::LeftToRight,
        None => TextDirection::Auto,
    }
}

fn text_style(theme: &Theme, size: f32, format: Option<TextFormat>) -> (TextStyle, TextOverflow) {
    let format = format.unwrap_or_default();
    (
        TextStyle {
            size: theme.text_dp(format.font_size.unwrap_or(size)),
            weight: format.weight,
            letter_spacing: format.letter_spacing,
            line_height: format.line_height,
        },
        format.overflow,
    )
}

pub fn paint(snapshot: &Snapshot, theme: &Theme, renderer: &mut CpuRenderer) -> Scene {
    paint_with(snapshot, theme, renderer, |_, _, _, _| false)
}

pub fn paint_with(
    snapshot: &Snapshot,
    theme: &Theme,
    renderer: &mut CpuRenderer,
    custom: impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
) -> Scene {
    paint_selected::<{ u32::MAX }>(snapshot, theme, renderer, custom)
}

/// The host validates the view against MASK before handing it to this painter.
pub fn paint_selected<const MASK: u32>(
    snapshot: &Snapshot,
    theme: &Theme,
    renderer: &mut CpuRenderer,
    custom: impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
) -> Scene {
    let mut scene = Scene::default();
    let viewport = Bounds::new(0.0, 0.0, snapshot.viewport.width, snapshot.viewport.height);
    scene.fill_rect(rect(viewport), 0.0, theme.color(ColorRole::Surface));
    let nodes: Vec<_> = snapshot.nodes.iter().collect();
    paint_widget_refs::<MASK>(&mut scene, &nodes, theme, renderer, custom);
    scene
}

pub fn paint_widgets<N: Borrow<NodeSnapshot>>(
    scene: &mut Scene,
    nodes: &[N],
    theme: &Theme,
    renderer: &mut CpuRenderer,
    mut custom: impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
) {
    let nodes: Vec<&NodeSnapshot> = nodes.iter().map(Borrow::borrow).collect();
    paint_widget_refs::<{ u32::MAX }>(scene, &nodes, theme, renderer, &mut custom);
}

fn paint_widget_refs<const MASK: u32>(
    scene: &mut Scene,
    nodes: &[&NodeSnapshot],
    theme: &Theme,
    renderer: &mut CpuRenderer,
    mut custom: impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
) {
    if nodes.iter().any(|node| {
        node.rotation
            .is_some_and(|rotation| rotation.radians != 0.0)
            || node.scale.is_some_and(|scale| !scale.is_identity())
            || node.visual_offset.is_some()
    }) {
        paint_transformed_widgets::<MASK>(scene, nodes, theme, renderer, &mut custom);
        return;
    }
    if nodes.iter().all(|node| {
        node.image_blur_sigma.is_none()
            && !node.opacity.is_some_and(|opacity| opacity < 1.0)
            && node.clip_radii.is_none()
            && node.attached_surface.is_none()
            && !node.hard_clip_rect
            && node.scrollbar.is_none()
            && node.physical_shadow.is_none()
            && node.box_shadows.is_none()
            && !(matches!(node.widget, Widget::Scroll) && node.max_scroll_dp > 0.0)
    }) {
        for node in nodes {
            paint_clipped_node::<MASK>(scene, node, theme, renderer, &mut custom, None);
        }
        return;
    }
    // Snapshots are preorder. Keep each ancestor's compositing scope open
    // while its descendants paint so alpha applies once to the whole group.
    let mut stack: Vec<(&NodeSnapshot, bool, u8, Option<Bounds>)> = Vec::new();
    // A retained but fully transparent page must not rasterize its descendants.
    // Keep their identity and semantics intact in the original snapshot.
    let mut hidden = Vec::new();
    for node in nodes {
        while hidden.last().is_some_and(|id| Some(*id) != node.parent) {
            hidden.pop();
        }
        if !hidden.is_empty() || node.opacity == Some(0.0) {
            hidden.push(node.id);
            continue;
        }
        while stack
            .last()
            .is_some_and(|frame| Some(frame.0.id) != node.parent)
        {
            let (closed, opacity, clips, _) = stack.pop().expect("open layer");
            finish_node_clip::<MASK>(scene, closed, theme, clips);
            if opacity {
                scene.pop_opacity();
            }
        }
        let opacity = push_node_opacity(scene, node, None);
        if WidgetKind::Surface.included(MASK)
            && (node.physical_shadow.is_some() || node.box_shadows.is_some())
        {
            if let Some((parent, _, _, _)) = stack.last() {
                scene.push_clip(rect(parent.paint_clip.unwrap_or(parent.clip)));
                paint_physical_shadow(scene, node, theme);
                scene.pop_clip();
            } else {
                paint_physical_shadow(scene, node, theme);
            }
        }
        let parent_clip = stack.last().and_then(|frame| frame.3);
        let paint_before_clip = physical_surface_has_clip(node);
        if paint_before_clip {
            paint_clipped_node::<MASK>(scene, node, theme, renderer, &mut custom, parent_clip);
        }
        let mut clips = push_shape_clip(scene, node);
        if clips == 0 && matches!(node.widget, Widget::Scroll) && node.max_scroll_dp > 0.0 {
            scene.push_clip(rect(node.bounds));
            clips += 1;
        }
        let active_clip = if node.hard_clip_rect
            || (node.clip_radii.is_some() && node.attached_surface.is_none())
        {
            Some(parent_clip.map_or(node.bounds, |parent| parent.intersection(node.bounds)))
        } else {
            parent_clip
        };
        stack.push((node, opacity, clips, active_clip));
        if !paint_before_clip {
            paint_clipped_node::<MASK>(scene, node, theme, renderer, &mut custom, active_clip);
        }
    }
    while let Some((closed, opacity, clips, _)) = stack.pop() {
        finish_node_clip::<MASK>(scene, closed, theme, clips);
        if opacity {
            scene.pop_opacity();
        }
    }
}

/// Retain each parent's clip in its own coordinate space before entering any
/// descendant transform. Most nodes use the untransformed path above.
fn paint_transformed_widgets<const MASK: u32>(
    scene: &mut Scene,
    nodes: &[&NodeSnapshot],
    theme: &Theme,
    renderer: &mut CpuRenderer,
    custom: &mut impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
) {
    let Some(root) = nodes.first() else {
        return;
    };
    scene.push_clip(rect(root.clip));
    let mut stack: Vec<(&NodeSnapshot, bool, bool, u8)> = Vec::new();
    for node in nodes {
        while stack
            .last()
            .is_some_and(|frame| Some(frame.0.id) != node.parent)
        {
            let (closed, opacity, transformed, clips) = stack.pop().expect("open layer");
            finish_node_clip::<MASK>(scene, closed, theme, clips);
            if transformed {
                scene.pop_transform();
            }
            if opacity {
                scene.pop_opacity();
            }
        }
        let rotation = node.rotation.filter(|rotation| rotation.radians != 0.0);
        let scale = node.scale.filter(|scale| !scale.is_identity());
        let visual_offset = node.visual_offset;
        let transformed = rotation.is_some() || scale.is_some() || visual_offset.is_some();
        let mut transform = Affine::IDENTITY;
        if transformed {
            if let Some(rotation) = rotation {
                let x = f64::from(node.bounds.x + rotation.pivot_x);
                let y = f64::from(node.bounds.y + rotation.pivot_y);
                transform = Affine::translate((x, y))
                    * Affine::rotate(rotation.radians)
                    * Affine::translate((-x, -y));
            }
            if let Some(scale) = scale {
                let x = f64::from(node.bounds.x + scale.pivot_x);
                let y = f64::from(node.bounds.y + scale.pivot_y);
                transform = transform
                    * Affine::translate((x, y))
                    * Affine::scale_non_uniform(f64::from(scale.x), f64::from(scale.y))
                    * Affine::translate((-x, -y));
            }
            if let Some(visual) = visual_offset {
                transform =
                    Affine::translate((f64::from(visual.x), f64::from(visual.y))) * transform;
            }
        }
        let opacity = push_node_opacity(scene, node, transformed.then_some(transform));
        if transformed {
            scene.push_transform(transform);
        }
        paint_physical_shadow(scene, node, theme);
        let paint_before_clip = physical_surface_has_clip(node);
        if paint_before_clip && node.bounds.visible() && !custom(scene, node, theme, renderer) {
            paint_node::<MASK>(scene, node, theme, renderer);
        }
        let mut clips = push_shape_clip(scene, node);
        if clips == 0 && matches!(node.widget, Widget::Scroll) && node.max_scroll_dp > 0.0 {
            scene.push_clip(rect(node.bounds));
            clips += 1;
        }
        stack.push((node, opacity, transformed, clips));
        if !paint_before_clip && node.bounds.visible() && !custom(scene, node, theme, renderer) {
            paint_node::<MASK>(scene, node, theme, renderer);
        }
    }
    while let Some((closed, opacity, transformed, clips)) = stack.pop() {
        finish_node_clip::<MASK>(scene, closed, theme, clips);
        if transformed {
            scene.pop_transform();
        }
        if opacity {
            scene.pop_opacity();
        }
    }
    scene.pop_clip();
}

fn push_node_opacity(scene: &mut Scene, node: &NodeSnapshot, transform: Option<Affine>) -> bool {
    if let Some(sigma) = node.image_blur_sigma {
        scene.push_image_blur(sigma, node.opacity.unwrap_or(1.));
        return true;
    }
    let Some(opacity) = node.opacity else {
        return false;
    };
    // Flutter's RenderOpacity paints its child directly once fully opaque;
    // only fractional values (and the explicit save-layer path below) need
    // an isolated compositing layer.
    if opacity >= 1.0 {
        return false;
    }
    if let Some(bounds) = node.opacity_layer_bounds {
        let bounds = rect(Bounds::new(
            node.bounds.x + bounds.x,
            node.bounds.y + bounds.y,
            bounds.width,
            bounds.height,
        ));
        let bounds = transform.map_or(bounds, |transform| transform.transform_rect_bbox(bounds));
        scene.push_opacity_with_bounds(opacity, bounds);
    } else {
        scene.push_opacity(opacity);
    }
    true
}

fn uses_shape_layer(node: &NodeSnapshot) -> bool {
    node.shape_clip_behavior == ShapeClipBehavior::AntiAliasWithSaveLayer
        && (node.attached_surface.is_some() || node.clip_radii.is_some())
}

fn matches_surface_clip(node: &NodeSnapshot) -> bool {
    let (Widget::Surface { radius, .. }, Some(radii)) = (&node.widget, node.clip_radii) else {
        return false;
    };
    if let Some(surface) = node.surface_radii {
        return surface == radii && node.surface_fill_bounds.is_none();
    }
    *radius > 0.0
        && node.surface_fill_bounds.is_none()
        && [
            radii.top_left,
            radii.top_right,
            radii.bottom_left,
            radii.bottom_right,
        ]
        .iter()
        .all(|r| r == radius)
}

fn physical_surface_has_clip(node: &NodeSnapshot) -> bool {
    // RenderPhysicalShape paints before the clip except when it groups
    // the fill and the child in a single offscreen layer.
    !uses_shape_layer(node)
        && (node.attached_surface.is_some()
            || (node.clip_radii.is_some() && matches!(node.widget, Widget::Button { .. }))
            // A rounded fill already contributes edge coverage. Apply the identical
            // antialiased clip only to its children, never to the fill a second time.
            || (node.shape_clip_behavior == ShapeClipBehavior::AntiAlias && matches_surface_clip(node))
            || (node.clip_radii.is_some()
                && node.physical_shadow.is_some()
                && matches!(node.widget, Widget::Surface { .. })))
}

fn attached_path(node: &NodeSnapshot) -> Option<RenderPath> {
    node.attached_surface.map(|shape| {
        let origin = node.attached_recording_offset.map(|offset| {
            Point::new(
                f64::from(node.bounds.x) + f64::from(offset.x),
                f64::from(node.bounds.y) + f64::from(offset.y),
            )
        });
        RenderPath::attached_card_with_recording_origin(
            rect(node.bounds),
            shape.connection_radius,
            shape.bottom_radius,
            shape.connect_left,
            shape.connect_right,
            origin,
        )
    })
}

fn push_shape_clip(scene: &mut Scene, node: &NodeSnapshot) -> u8 {
    let mut clips = 0;
    if node.hard_clip_rect {
        scene.push_clip_hard(rect(node.bounds));
        clips += 1;
    }
    let path = attached_path(node)
        .or_else(|| {
            node.physical_shadow
                .and_then(|_| asymmetric_physical_outline(node))
        })
        .or_else(|| {
            node.clip_radii
                .map(|radii| rounded_clip(node.bounds, radii))
        });
    if let Some(path) = path {
        match node.shape_clip_behavior {
            ShapeClipBehavior::AntiAlias => scene.push_clip_path(path),
            ShapeClipBehavior::HardEdge => scene.push_clip_path_hard(path),
            ShapeClipBehavior::AntiAliasWithSaveLayer => {
                let bounds = path.as_bez_path().bounding_box();
                scene.push_clip_path(path);
                scene.push_opacity_with_bounds(1.0, bounds);
            }
        }
        clips += 1;
    }
    clips
}

fn finish_node_clip<const MASK: u32>(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    clips: u8,
) {
    if WidgetKind::Scroll.included(MASK) {
        paint_reference_scrollbar(scene, node, theme);
    }
    if uses_shape_layer(node) {
        scene.pop_opacity();
    }
    for _ in 0..clips {
        scene.pop_clip();
    }
}

fn paint_physical_shadow(scene: &mut Scene, node: &NodeSnapshot, theme: &Theme) {
    if let (Some(layers), Widget::Surface { radius, .. }) = (&node.box_shadows, &node.widget) {
        for layer in layers {
            let spread = f64::from(layer.spread);
            let offset = Point::new(layer.offset.x.into(), layer.offset.y.into()).to_vec2();
            let bounds = rect(node.bounds).inflate(spread, spread) + offset;
            let [r, g, b, a] = layer.rgba;
            let ink = Color::rgba(r, g, b, a);
            if let Some(corners) = node.surface_radii {
                let corners = corners.normalized(bounds.width() as f32, bounds.height() as f32);
                scene.shadow_corners(
                    bounds,
                    [
                        corners.top_left,
                        corners.top_right,
                        corners.bottom_right,
                        corners.bottom_left,
                    ],
                    layer.sigma,
                    ink,
                );
            } else {
                scene.shadow(bounds, *radius, layer.sigma, ink);
            }
        }
    }
    let (Some(shadow), Widget::Surface { radius, .. }) = (node.physical_shadow, &node.widget)
    else {
        return;
    };
    if shadow.elevation == 0.0 || shadow.alpha == 0.0 {
        return;
    }
    // Record custom rounded Material outlines in their local coordinate space.
    // Transparent drag materials paint directly into the overlay recording.
    let local = !shadow.transparent_occluder
        && *radius > 0.
        && node.surface_radii.is_none()
        && node.attached_surface.is_none()
        && node.clip_radii.is_none();
    let path = attached_path(node)
        .or_else(|| {
            node.surface_radii
                .map(|radii| surface_corners(node.bounds, radii, true))
        })
        .or_else(|| asymmetric_physical_outline(node))
        .unwrap_or_else(|| {
            if local {
                let bounds = rect(node.bounds);
                scene.push_transform(Affine::translate(bounds.origin().to_vec2()));
                RenderPath::rounded_rect_arcs(
                    Rect::from_origin_size(Point::ZERO, bounds.size()),
                    f64::from(*radius),
                )
            } else {
                RenderPath::rounded_rect(rect(node.bounds), f64::from(*radius))
            }
        });
    scene.physical_shadow(
        path,
        shadow.elevation,
        theme.color(shadow.color).with_alpha(shadow.alpha),
        shadow.transparent_occluder,
    );
    if local {
        scene.pop_transform();
    }
}

fn paint_reference_scrollbar(scene: &mut Scene, node: &NodeSnapshot, theme: &Theme) {
    let Some(scrollbar) = node.scrollbar else {
        return;
    };
    if scrollbar.opacity <= 0.0 || !node.bounds.intersection(node.clip).visible() {
        return;
    }
    let (idle, hover, drag) = if theme.config.dark {
        (77.0, 166.0, 191.0)
    } else {
        (26.0, 128.0, 153.0)
    };
    // Flutter's Color.opacity quantizes the interpolated color to 8 bits before
    // ScrollbarPainter applies its fade opacity.
    let base = if scrollbar.dragging {
        drag
    } else {
        let t = scrollbar.hover;
        ((idle / 255.0 * (1.0 - t) + hover / 255.0 * t) * 255.0).round()
    };
    let alpha = (base * scrollbar.opacity).round().clamp(0.0, 255.0) as u8;
    let [r, g, b, _] = theme.color(ColorRole::OnSurface).to_rgba8();
    scene.push_clip(rect(node.paint_clip.unwrap_or(node.clip)));
    scene.fill_rounded_rect(rect(scrollbar.thumb), 8.0, Color::rgba(r, g, b, alpha));
    scene.pop_clip();
}

fn paint_clipped_node<const MASK: u32>(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    renderer: &mut CpuRenderer,
    custom: &mut impl FnMut(&mut Scene, &NodeSnapshot, &Theme, &mut CpuRenderer) -> bool,
    active_clip: Option<Bounds>,
) {
    let paint_bounds = node.attached_surface.map_or(node.bounds, |shape| {
        let bounds = node.bounds;
        let radius = shape
            .connection_radius
            .min(f64::from(bounds.height.min(bounds.width / 2.0))) as f32;
        let left = if shape.connect_left { radius } else { 0.0 };
        let right = if shape.connect_right { radius } else { 0.0 };
        Bounds::new(
            bounds.x - left,
            bounds.y,
            bounds.width + left + right,
            bounds.height,
        )
    });
    let clip = node.paint_clip.unwrap_or(node.clip);
    if !paint_bounds.intersection(clip).visible() {
        return;
    }
    // A matching ancestor path already clips its fractional edges. A second
    // antialiased rectangle would reduce coverage again for the same edge.
    let clipped = exceeds_clip(paint_bounds, clip)
        && !active_clip.is_some_and(|active| !exceeds_clip(active, clip));
    if clipped {
        let mut scissor = rect(clip);
        // Do not attenuate a rounded fill along an already coincident edge
        // when a viewport trims the opposite axis during scrolling.
        if matches_surface_clip(node) && node.surface_border.is_none() {
            if clip.x == paint_bounds.x {
                scissor.x0 = scissor.x0.floor();
            }
            if clip.right() == paint_bounds.right() {
                scissor.x1 = scissor.x1.ceil();
            }
            if clip.y == paint_bounds.y {
                scissor.y0 = scissor.y0.floor();
            }
            if clip.bottom() == paint_bounds.bottom() {
                scissor.y1 = scissor.y1.ceil();
            }
        }
        scene.push_clip(scissor);
    }
    if !custom(scene, node, theme, renderer) {
        paint_node::<MASK>(scene, node, theme, renderer);
    }
    if clipped {
        scene.pop_clip();
    }
}

fn exceeds_clip(bounds: Bounds, clip: Bounds) -> bool {
    // Compare edges directly, without rebuilding fractional widths or heights.
    bounds.x < clip.x
        || bounds.y < clip.y
        || bounds.right() > clip.right()
        || bounds.bottom() > clip.bottom()
}

fn rounded_clip(bounds: Bounds, radii: CornerRadii) -> RenderPath {
    let radii = radii.normalized(bounds.width, bounds.height);
    if radii.top_left == radii.top_right
        && radii.top_right == radii.bottom_right
        && radii.bottom_right == radii.bottom_left
    {
        return RenderPath::rounded_rect(rect(bounds), f64::from(radii.top_left));
    }
    if cfg!(windows) {
        surface_corners(bounds, radii, true)
    } else {
        rounded_outline(bounds, radii)
    }
}

fn asymmetric_physical_outline(node: &NodeSnapshot) -> Option<RenderPath> {
    let radii = node.clip_radii?;
    let asymmetric = radii.top_left != radii.top_right
        || radii.top_right != radii.bottom_right
        || radii.bottom_right != radii.bottom_left;
    asymmetric.then(|| surface_corners(node.bounds, radii, true))
}

fn surface_corners(bounds: Bounds, radii: CornerRadii, outline: bool) -> RenderPath {
    let radii = radii.normalized(bounds.width, bounds.height);
    let radii = [
        radii.top_left,
        radii.top_right,
        radii.bottom_right,
        radii.bottom_left,
    ]
    .map(f64::from);
    if outline {
        RenderPath::rounded_rect_corners_outline(rect(bounds), radii)
    } else {
        RenderPath::rounded_rect_corners(rect(bounds), radii)
    }
}

fn rounded_outline(bounds: Bounds, radii: CornerRadii) -> RenderPath {
    let (x0, y0, x1, y1) = (
        f64::from(bounds.x),
        f64::from(bounds.y),
        f64::from(bounds.right()),
        f64::from(bounds.bottom()),
    );
    let (tl, tr, br, bl) = (
        f64::from(radii.top_left),
        f64::from(radii.top_right),
        f64::from(radii.bottom_right),
        f64::from(radii.bottom_left),
    );
    let weight = std::f64::consts::FRAC_1_SQRT_2;
    let mut path = RenderPath::new();
    path.move_to((x0 + tl, y0));
    path.line_to((x1 - tr, y0));
    path.conic_to((x1, y0), (x1, y0 + tr), weight);
    path.line_to((x1, y1 - br));
    path.conic_to((x1, y1), (x1 - br, y1), weight);
    path.line_to((x0 + bl, y1));
    path.conic_to((x0, y1), (x0, y1 - bl), weight);
    path.line_to((x0, y0 + tl));
    path.conic_to((x0, y0), (x0 + tl, y0), weight);
    path.close_path();
    path
}

mod switch;
pub use switch::{AppSwitchMotion, SettingsSwitchMotion, paint_switch};

impl Theme {
    /// Paint one node with a scoped palette inside a paint_widgets callback.
    /// The caller's traversal owns clipping, transforms, opacity, and children.
    pub fn paint_widget_content(
        &self,
        scene: &mut Scene,
        node: &NodeSnapshot,
        renderer: &mut CpuRenderer,
    ) {
        paint_node::<{ u32::MAX }>(scene, node, self, renderer);
    }
}

fn paint_node<const MASK: u32>(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
) {
    let box_ = rect(node.bounds);
    let primary = theme.color(ColorRole::Primary);
    let on_surface = theme.color(ColorRole::OnSurface);
    let variant = theme.color(ColorRole::OnSurfaceVariant);
    let outline = theme.from_scheme(|c| c.outline);
    let sign = |color: Color| {
        if node.disabled {
            color.with_alpha(0.38)
        } else {
            color
        }
    };
    let foreground = sign(on_surface);
    let text = |scene: &mut Scene, at: Point, value: &str, size: f32, color| {
        scene.text(at, value, theme.text_dp(size), color);
    };
    match &node.widget {
        Widget::Group | Widget::Dialog { .. } => {}
        Widget::HitTarget { .. } if WidgetKind::HitTarget.included(MASK) => {
            if let Some(style) = node.hit_target_style.filter(|_| !node.disabled) {
                let layer = style.bounds.map_or(box_, |bounds| {
                    Rect::new(
                        box_.x0 + f64::from(bounds.x),
                        box_.y0 + f64::from(bounds.y),
                        box_.x0 + f64::from(bounds.x + bounds.width),
                        box_.y0 + f64::from(bounds.y + bounds.height),
                    )
                });
                let ink = |scene: &mut Scene, role, alpha: f32| {
                    let color = theme.color(role);
                    if style.rounded_ink {
                        // InkHighlight uses byte alpha and draws a single RRect
                        // for borderRadius. A second clip doubles edge coverage.
                        let coverage = (alpha * 255.0).round() / 255.0;
                        scene.fill_rounded_rect(
                            layer,
                            f64::from(style.radius),
                            color.with_alpha(coverage),
                        );
                    } else if style.composite_focus {
                        draw_ink_highlight(scene, layer, f64::from(style.radius), color, alpha);
                    } else {
                        scene.fill_rect(layer, f64::from(style.radius), color.with_alpha(alpha));
                    }
                };
                let focus_under_state = style.composite_focus
                    && node.ink_focus_highlight
                    && (node.hovered || node.pressed);
                if focus_under_state {
                    ink(scene, style.focus_color, style.focus_opacity);
                }
                let state = if node.pressed {
                    Some((style.pressed_color, style.pressed_opacity))
                } else if let Some(progress) = node.button_hover_progress.filter(|p| *p > 0.0) {
                    // InkHighlight interpolates integer alpha after resolving the role.
                    let alpha = ((style.hover_opacity * 255.0).round() * progress).round();
                    Some((style.hover_color, alpha / 255.0))
                } else if node.hovered && node.button_hover_progress.is_none() {
                    Some((style.hover_color, style.hover_opacity))
                } else if node.ink_focus_highlight {
                    Some((style.focus_color, style.focus_opacity))
                } else {
                    None
                };
                if let Some((color, alpha)) = state {
                    ink(scene, color, alpha);
                }
                let overlay = |default_gray| match style.ink_overlay {
                    Some((role, alpha)) => {
                        let [r, g, b, _] = theme.color(role).to_rgba8();
                        [r, g, b, alpha]
                    }
                    None if theme.config.dark => [204, 204, 204, 64],
                    None => [default_gray, default_gray, default_gray, 102],
                };
                if let Some(ripple) = style.ink_ripple {
                    let [r, g, b, alpha] = overlay(200);
                    let color =
                        Color::rgba(r, g, b, (f64::from(alpha) * ripple.opacity).round() as u8);
                    scene.push_clip_path(RenderPath::rounded_rect(layer, f64::from(style.radius)));
                    scene.fill_circle(
                        Point::new(layer.x0 + ripple.center[0], layer.y0 + ripple.center[1]),
                        ripple.radius,
                        color,
                    );
                    scene.pop_clip();
                }
                if let Some(sparkle) = style.ink_sparkle {
                    let shader = ui_render::ink_sparkle_shader(ui_render::InkSparkleUniforms {
                        color: overlay(200).map(|channel| f32::from(channel) / 255.0),
                        alpha: sparkle.alpha,
                        sparkle_alpha: sparkle.sparkle_alpha,
                        radius_scale: sparkle.radius_scale,
                        center: sparkle.center,
                        max_radius: sparkle.max_radius,
                        size: [layer.width() as f32, layer.height() as f32],
                        turbulence_seed: sparkle.turbulence_seed,
                    });
                    scene.push_clip_path(RenderPath::rounded_rect(layer, f64::from(style.radius)));
                    scene.fill_fragment_shader(layer, shader);
                    scene.pop_clip();
                }
                if let Some(progress) = style.ink_press_progress {
                    let [r, g, b, alpha] = overlay(188);
                    scene.fill_rounded_rect(
                        layer,
                        f64::from(style.radius),
                        Color::rgba(r, g, b, (f32::from(alpha) * progress).round() as u8),
                    );
                }
                // A stroke distinguishes keyboard focus from the equally opaque
                // hover layer. Pointer focus keeps the source state layer only.
                if !style.suppress_focus_outline
                    && node.keyboard_focused
                    && node.ink_focus_highlight
                    && layer.width() > 2.0
                    && layer.height() > 2.0
                {
                    let offset = if node.role == ui_core::Role::Link {
                        3.
                    } else {
                        -1.
                    };
                    scene.stroke_rect(
                        layer.inset(offset),
                        (f64::from(style.radius) + offset).max(0.),
                        theme.color(style.focus_color),
                        2.0,
                    );
                }
            }
        }
        Widget::Surface { color, radius } if WidgetKind::Surface.included(MASK) => {
            let base = match (node.surface_srgba, node.surface_color) {
                (Some(rgba), _) => Color::from_srgba(rgba),
                (_, Some([r, g, b, a])) => Color::rgba(r, g, b, a),
                _ => theme.color(*color),
            };
            let surface = match node.surface_tint {
                Some(tint) if tint.color != Some([0; 4]) && tint.opacity > 0 => {
                    let [r, g, b] = tint.color.map_or_else(
                        || {
                            let source = theme.scheme.surface_tint;
                            [source.red, source.green, source.blue]
                        },
                        |[r, g, b, _]| [r, g, b],
                    );
                    Color::rgba(r, g, b, tint.opacity).over(base)
                }
                _ => base,
            };
            let fill = node
                .surface_alpha
                .map_or(surface, |alpha| surface.with_alpha(alpha));
            if let Some(band) = node.surface_sweep {
                let shader = ui_render::Shader::new(ui_render::SweepBand {
                    center: Point::new(box_.width() * 0.5, box_.height() * 0.5),
                    color: fill,
                    rotation: band.rotation,
                    arc: band.arc,
                });
                scene.push_clip_path(RenderPath::rounded_rect(box_, f64::from(*radius)));
                scene.fill_fragment_shader(box_, shader);
                scene.pop_clip();
            } else if uses_shape_layer(node) && node.physical_shadow.is_some() {
                // The clip supplies the only edge coverage, as in Flutter's
                // RenderPhysicalShape.drawPaint inside antiAliasWithSaveLayer.
                scene.fill_rounded_rect(rect(node.paint_clip.unwrap_or(node.clip)), 0.0, fill);
            } else if let Some(path) = attached_path(node) {
                scene.fill_path(path, fill);
            } else if let Some(local) = node.surface_fill_bounds {
                let origin: (f64, f64) = node
                    .surface_fill_origin
                    .map_or_else(|| (box_.x0, box_.y0), |(x, y)| (f64::from(x), f64::from(y)));
                scene.push_transform(Affine::translate(origin));
                if let Some(radii) = node.surface_radii {
                    scene.fill_path(surface_corners(local, radii, false), fill);
                } else {
                    scene.fill_rounded_rect(rect(local), f64::from(*radius), fill);
                }
                scene.pop_transform();
            } else if let Some(radii) = node.surface_radii {
                scene.fill_path(
                    surface_corners(node.bounds, radii, node.physical_shadow.is_some()),
                    fill,
                );
            } else if let Some(path) = node
                .physical_shadow
                .and_then(|_| asymmetric_physical_outline(node))
            {
                scene.fill_path(path, fill);
            } else if *radius == 0.0 {
                scene.fill_rounded_rect(box_, 0.0, fill);
            } else if node.physical_shadow.is_some() {
                // Flutter's PhysicalShape paints its outline path before clipping the child.
                let boundary = Point::new(
                    f64::from(node.paint_origin.0),
                    f64::from(node.paint_origin.1),
                );
                let mut local = box_ - boundary.to_vec2();
                local.x0 += f64::from(node.local_x_residual);
                local.x1 += f64::from(node.local_x_residual);
                local.y0 += f64::from(node.local_y_residual);
                local.y1 += f64::from(node.local_y_residual);
                scene.push_transform(Affine::translate(boundary.to_vec2()));
                scene.fill_path(
                    RenderPath::rounded_rect_outline(local, f64::from(*radius)),
                    fill,
                );
                scene.pop_transform();
            } else if matches_surface_clip(node) {
                // Preserve the local extent on both sides of a centered card.
                scene.push_transform(Affine::translate(box_.origin().to_vec2()));
                scene.fill_rounded_rect(
                    Rect::from_origin_size(Point::ZERO, box_.size()),
                    f64::from(*radius),
                    fill,
                );
                scene.pop_transform();
            } else {
                scene.fill_rounded_rect(box_, f64::from(*radius), fill);
            }
            if let Some(border) = node.surface_border {
                let width = f64::from(border.width).min(box_.width().min(box_.height()));
                let ink = theme.color(border.color);
                let border_color = if node.surface_srgba.is_some()
                    && fill.alpha() == 1.0
                    && node.surface_fill_bounds.is_none()
                    && node.attached_surface.is_none()
                    && node.surface_radii.is_none_or(|r| {
                        [r.top_left, r.top_right, r.bottom_left, r.bottom_right] == [*radius; 4]
                    }) {
                    ink.with_alpha_over(border.alpha, fill)
                } else {
                    ink.with_alpha(border.alpha)
                };
                // Defer the position until after the inner and outer rounded
                // rectangles have been constructed, as in a local paint canvas.
                scene.push_transform(Affine::translate(box_.origin().to_vec2()));
                let local = Rect::from_origin_size(Point::ZERO, box_.size());
                if let Some(r) = node.surface_radii {
                    let half = width * 0.5;
                    let radii = [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                        .map(|v| (f64::from(v) - half).max(0.));
                    let shape = RenderPath::rounded_rect_corners(local.inset(-half), radii);
                    scene.stroke_path(shape, border_color, width);
                } else {
                    scene.fill_rounded_rect_border(local, f64::from(*radius), width, border_color);
                }
                scene.pop_transform();
            }
        }
        Widget::RasterImage {
            width,
            height,
            rgba,
        } if WidgetKind::RasterImage.included(MASK) => {
            let image = font
                .shared_image(*width, *height, rgba)
                .expect("UiTree validates raster dimensions and byte count");
            scene.draw_image(image, box_);
        }
        Widget::VectorIcon {
            icon,
            size,
            color,
            alpha,
        } if WidgetKind::Icon.included(MASK) => {
            let ink = theme.color(*color);
            let ink = if node.disabled {
                disabled_glyph_color(ink)
            } else {
                ink
            };
            let tint = ink.with_alpha(ink.alpha() * f32::from(*alpha) / 255.);
            crate::icons::draw_vector(scene, box_, *icon, *size, tint);
        }
        Widget::Icon { icon, size, color } if WidgetKind::Icon.included(MASK) => {
            draw_icon_node(scene, box_, node, theme, *icon, *size, *color, None);
        }
        Widget::Text {
            text, size, color, ..
        } if WidgetKind::Text.included(MASK) => {
            draw_text_node(scene, box_, node, theme, font, text, *size, *color, None);
        }
        Widget::Button { label, style } if WidgetKind::Button.included(MASK) => {
            draw_button(scene, box_, label, *style, node, theme, font)
        }
        Widget::AppSwitch { .. } if WidgetKind::AppSwitch.included(MASK) => {
            AppSwitchMotion::default().paint_control(scene, node, theme, font);
        }
        Widget::Checkbox { label, checked } if WidgetKind::Checkbox.included(MASK) => {
            let (x, y) = (box_.x0 + 11.0, box_.center().y);
            let checkbox = Rect::new(x, y - 9.0, x + 18.0, y + 9.0);
            if *checked {
                scene.fill_rect(checkbox, 2.0, sign(primary));
                let mut check = BezPath::new();
                check.move_to((x + 4.0, y));
                check.line_to((x + 8.0, y + 4.0));
                check.line_to((x + 14.0, y - 3.0));
                scene.stroke_path_round(check, theme.color(ColorRole::OnPrimary), 2.0);
            } else {
                scene.stroke_rect(checkbox.inset(-1.0), 2.0, sign(variant), 2.0);
            }
            text(
                scene,
                Point::new(x + 28.0, centered_y(font, theme, label, 16.0, box_)),
                label,
                16.0,
                foreground,
            );
        }
        Widget::Radio { label, selected } if WidgetKind::Radio.included(MASK) => {
            let center = Point::new(box_.x0 + 20.0, box_.center().y);
            let rim = Rect::from_center_size(center, (18.0, 18.0));
            let tint = sign(if *selected { primary } else { variant });
            scene.stroke_rect(rim, 9.0, tint, 2.0);
            if *selected {
                circle(scene, center, 5.0, tint);
            }
            text(
                scene,
                Point::new(center.x + 19.0, centered_y(font, theme, label, 16.0, box_)),
                label,
                16.0,
                foreground,
            );
        }
        Widget::Input {
            label,
            value,
            hint,
            multiline,
        } if WidgetKind::Input.included(MASK) => {
            draw_input(
                scene, box_, label, value, hint, *multiline, node, theme, font, false, None,
            );
        }
        Widget::Slider {
            label,
            value,
            min,
            max,
            ..
        } if WidgetKind::Slider.included(MASK) => {
            if node.split_handle {
                let active = node.pressed || node.keyboard_focused;
                let (width, height) = node.split_handle_style.bar_size(node.hovered, active);
                let center = box_.center();
                let center = Point::new(
                    center.x + f64::from(node.split_handle_offset.unwrap_or_default()),
                    center.y,
                );
                let grip = Rect::from_center_size(center, (width, height));
                let color = if active || node.hovered {
                    primary
                } else {
                    theme.color(ColorRole::OutlineVariant)
                };
                if node.split_handle_style == ui_core::model::SplitHandleStyle::Navigation {
                    scene.fill_rounded_rect(grip, width / 2.0, sign(color));
                    let dot = theme.color(if active || node.hovered {
                        ColorRole::OnPrimary
                    } else {
                        ColorRole::OnSurfaceVariant
                    });
                    for dy in [-6.0, 0.0, 6.0] {
                        scene.fill_circle(Point::new(center.x, center.y + dy), 1.0, sign(dot));
                    }
                } else {
                    scene.fill_rect(grip, width / 2.0, sign(color));
                }
                return;
            }
            if let Some(spec) = node.slider_visual.as_deref() {
                progress::paint_pill_slider(scene, node, theme, font, spec, (*value, *min, *max));
                return;
            }
            let rail = Rect::new(
                box_.x0 + 14.0,
                box_.y1 - 16.0,
                box_.x1 - 14.0,
                box_.y1 - 10.0,
            );
            let active_x = rail.x0 + f64::from((value - min) / (max - min)) * rail.width();
            scene.fill_rect(rail, 3.0, theme.from_scheme(|c| c.secondary_container));
            scene.fill_rect(
                Rect::new(rail.x0, rail.y0, active_x, rail.y1),
                3.0,
                sign(primary),
            );
            circle(
                scene,
                Point::new(active_x, rail.center().y),
                8.0,
                sign(primary),
            );
            text(scene, box_.origin(), label, 14.0, foreground);
        }
        Widget::Progress { label, value } if WidgetKind::Progress.included(MASK) => {
            let rail = Rect::new(box_.x0, box_.y1 - 8.0, box_.x1, box_.y1 - 4.0);
            scene.fill_rect(rail, 2.0, theme.from_scheme(|c| c.secondary_container));
            let extent = rail.x0 + f64::from(*value) * rail.width();
            scene.fill_rect(Rect::new(rail.x0, rail.y0, extent, rail.y1), 2.0, primary);
            text(scene, box_.origin(), label, 14.0, foreground);
        }
        Widget::ProgressBar {
            value,
            track,
            thickness,
            ..
        } if WidgetKind::ProgressBar.included(MASK) => {
            paint_progress_bar(scene, node, box_, *value, *track, *thickness, theme);
        }
        Widget::Scroll if WidgetKind::Scroll.included(MASK) => {
            if node.scrollbar.is_none()
                && node.max_scroll_dp > 0.0
                && matches!(theme.config.density, Density::Compact | Density::Auto)
            {
                let fraction = box_.height() / (box_.height() + f64::from(node.max_scroll_dp));
                let thumb_h = (fraction * box_.height()).max(24.0).min(box_.height());
                let y = box_.y0
                    + f64::from(node.scroll_dp / node.max_scroll_dp) * (box_.height() - thumb_h);
                scene.fill_rect(
                    Rect::new(box_.x1 - 5.0, y, box_.x1 - 2.0, y + thumb_h),
                    1.5,
                    outline.with_alpha(0.55),
                );
            }
        }
        Widget::Divider if WidgetKind::Divider.included(MASK) => {
            let color = theme.color(ColorRole::OutlineVariant);
            scene.fill_rect(
                box_,
                0.0,
                node.surface_alpha.map_or(color, |a| color.with_alpha(a)),
            );
        }
        _ => unreachable!("widget absent from the native template"),
    }
    if node.focused
        && !matches!(
            node.widget,
            Widget::Input { .. } | Widget::Button { .. } | Widget::HitTarget { .. }
        )
    {
        scene.stroke_rect(box_.inset(-1.0), 8.0, primary, 2.0);
    }
}

/// Paint an icon node with an explicit foreground color, for animated
/// selection/foreground transitions that move between two theme roles.
pub fn paint_icon_with_color(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    color: Color,
) -> bool {
    if let Widget::VectorIcon {
        icon, size, alpha, ..
    } = &node.widget
    {
        let tint = color.with_alpha(color.alpha() * f32::from(*alpha) / 255.);
        crate::icons::draw_vector(scene, rect(node.bounds), *icon, *size, tint);
        return true;
    }
    let Widget::Icon { icon, size, .. } = &node.widget else {
        return false;
    };
    draw_icon_node(
        scene,
        rect(node.bounds),
        node,
        theme,
        *icon,
        *size,
        ColorRole::OnSurface,
        Some(color),
    );
    true
}

/// Paint a text node with an explicit color, preserving its measured box,
/// direction, wrapping, ellipsis and platform leading.
pub fn paint_text_with_color(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    color: Color,
) -> bool {
    let Widget::Text { text, size, .. } = &node.widget else {
        return false;
    };
    draw_text_node(
        scene,
        rect(node.bounds),
        node,
        theme,
        font,
        text,
        *size,
        ColorRole::OnSurface,
        Some(color),
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_node(
    scene: &mut Scene,
    box_: Rect,
    node: &NodeSnapshot,
    theme: &Theme,
    icon: ui_core::MaterialIcon,
    size: f32,
    role: ColorRole,
    override_color: Option<Color>,
) {
    let tint = override_color.unwrap_or_else(|| {
        let tint = match (node.surface_srgba, node.surface_color) {
            (Some(rgba), _) => Color::from_srgba(rgba),
            (_, Some([r, g, b, a])) => Color::rgba(r, g, b, a),
            _ => theme.color(role),
        };
        let tint = node
            .text_format
            .and_then(|format| format.color_blend)
            .map_or(tint, |(blend_role, weight)| {
                tint.lerp(theme.color(blend_role), weight)
            });
        if node.disabled && role != ColorRole::Disabled {
            node.text_format
                .and_then(|format| format.disabled_foreground)
                .map_or_else(|| disabled_glyph_color(tint), |role| theme.color(role))
        } else {
            tint
        }
    });
    crate::icons::draw(scene, box_, icon, size, tint, node.rtl);
}

#[allow(clippy::too_many_arguments)]
fn draw_text_node(
    scene: &mut Scene,
    box_: Rect,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    text: &str,
    size: f32,
    role: ColorRole,
    override_color: Option<Color>,
) {
    let (style, overflow) = text_style(theme, size, node.text_format);
    let direction = text_direction(node.text_format);
    let width = (overflow != TextOverflow::ScaleDownRight).then_some(node.bounds.width);
    let tint = override_color.unwrap_or_else(|| {
        let base = theme.color(role);
        let tint = node
            .text_format
            .and_then(|format| format.color_blend)
            .map_or(base, |(blend_role, weight)| {
                base.lerp(theme.color(blend_role), weight)
            });
        if node.disabled && role != ColorRole::Disabled {
            node.text_format
                .and_then(|format| format.disabled_foreground)
                .map_or_else(|| disabled_glyph_color(tint), |role| theme.color(role))
        } else {
            tint
        }
    });
    let platform_even_leading = node
        .text_format
        .is_some_and(|format| format.platform_even_leading);
    let draw = |scene: &mut Scene, text: &str| {
        if platform_even_leading {
            scene.styled_text_in_direction_with_platform_even_leading(
                box_.origin(),
                text,
                style,
                width,
                direction,
                tint,
            );
        } else {
            scene.styled_text_in_direction(box_.origin(), text, style, width, direction, tint);
        }
    };
    match overflow {
        TextOverflow::ScaleDownRight => {
            let natural = font.measure_styled_text_in_direction(text, style, None, direction);
            let w = f64::from(natural.width);
            let h = f64::from(if platform_even_leading {
                natural.height.round()
            } else {
                natural.height
            });
            if w > 0.0 && h > 0.0 && box_.width() > 0.0 && box_.height() > 0.0 {
                let scale = (box_.width() / w).min(box_.height() / h).min(1.0);
                let origin = Point::new(box_.x1 - w * scale, box_.center().y - h * scale * 0.5);
                scene.push_transform(
                    Affine::translate(origin.to_vec2())
                        * Affine::scale(scale)
                        * Affine::translate(-box_.origin().to_vec2()),
                );
                draw(scene, text);
                scene.pop_transform();
            }
        }
        TextOverflow::Wrap => draw(scene, text),
        TextOverflow::Ellipsis => {
            let line = display_ellipsis(font, text, width, style, direction);
            draw(scene, &line);
        }
    }
}

fn disabled_glyph_color(color: Color) -> Color {
    color.with_alpha(97.0 / 255.0)
}

fn draw_ink_highlight(scene: &mut Scene, bounds: Rect, radius: f64, color: Color, opacity: f32) {
    // Flutter clips the ink rectangle to the button's border path and animates byte alpha.
    scene.push_clip_path(RenderPath::rounded_rect(bounds, radius));
    scene.fill_rounded_rect(
        bounds,
        0.0,
        color.with_alpha((opacity * 255.0).round() / 255.0),
    );
    scene.pop_clip();
}

/// Compact desktop search. Reuse the input's selection, composition and caret.
pub fn paint_search_input(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> bool {
    let Widget::Input {
        label,
        value,
        hint,
        multiline: false,
    } = &node.widget
    else {
        return false;
    };
    draw_input(
        scene,
        rect(node.bounds),
        label,
        value,
        hint,
        false,
        node,
        theme,
        font,
        true,
        None,
    );
    true
}

/// Paint a filled Material input with externally clocked label and hint
/// transitions. The caller owns retargeting when focus or value changes.
pub fn paint_filled_input_with_motion(
    scene: &mut Scene,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    motion: FilledInputMotion,
) -> bool {
    let Widget::Input {
        label,
        value,
        hint,
        multiline,
    } = &node.widget
    else {
        return false;
    };
    draw_input(
        scene,
        rect(node.bounds),
        label,
        value,
        hint,
        *multiline,
        node,
        theme,
        font,
        false,
        Some(motion),
    );
    true
}

fn draw_input(
    scene: &mut Scene,
    bounds: Rect,
    label: &str,
    value: &str,
    hint: &str,
    multiline: bool,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    search: bool,
    motion: Option<FilledInputMotion>,
) {
    // Hint-led searches follow FlutterDesign's filled TextField. A table
    // filter with only a floating label retains the Material Plus outline.
    let hint_search = !multiline
        && !hint.is_empty()
        && matches!(
            node.input_prefix_icon,
            Some(ui_core::MaterialIcon::Search | ui_core::MaterialIcon::SearchRounded)
        )
        && node.surface_radii.is_none();
    if !search && (node.surface_radii.is_some() || hint_search) {
        let label = if hint_search { "" } else { label };
        draw_filled_input(
            scene, bounds, label, value, hint, multiline, node, theme, font, motion,
        );
        return;
    }
    let primary = theme.color(ColorRole::Primary);
    let ink = theme.color(ColorRole::OnSurface);
    let muted = theme.color(ColorRole::OnSurfaceVariant);
    let unit = 1.0_f64;
    // Short desktop fields use an external row label. The accessible name
    // stays on the input even when the floating label is not drawn.
    let outlined_search =
        !search && !multiline && node.input_prefix_icon == Some(ui_core::MaterialIcon::Search);
    let compact = search || (!multiline && bounds.height() < 56.0);
    let edge = if node.focused {
        primary
    } else if compact {
        muted
    } else {
        theme.color(ColorRole::Outline)
    };
    let (radius, surface) = if compact {
        (4.0, ColorRole::SurfaceContainerHighest)
    } else {
        (12.0, ColorRole::SurfaceContainerLowest)
    };
    let stroke = if node.focused { 2.0 } else { 1.0 };
    if search {
        let border = if node.focused {
            primary
        } else {
            ink.with_alpha(0.16)
        };
        let weight = stroke * unit;
        scene.stroke_rounded_rect(
            bounds.inset(-weight / 2.0),
            8.0 - weight / 2.0,
            border,
            weight,
        );
        let inset = 19.0 * unit;
        let center = Point::new(
            if node.rtl {
                bounds.x1 - inset
            } else {
                bounds.x0 + inset
            },
            bounds.center().y,
        );
        let size = 18.0 * unit;
        crate::icons::draw(
            scene,
            Rect::from_center_size(center, (size, size)),
            ui_core::MaterialIcon::Search,
            size as f32,
            muted,
            node.rtl,
        );
    } else if outlined_search {
        let surface = theme.color(ColorRole::Surface);
        scene.fill_rounded_rect(bounds, 4., surface);
        scene.stroke_rounded_rect(bounds.inset(-stroke / 2.), 4., edge, stroke);
        // Material Plus 1.14.0 MPDataTable search adornment, in a 24 unit box.
        let u = 20. / 24.;
        let left = if node.rtl {
            bounds.x1 - 36.
        } else {
            bounds.x0 + 16.
        };
        let point = |v: f64| Point::new(left + u * v, bounds.center().y - 10. + u * v);
        scene.stroke_circle(point(11.), 7. * u, muted, 2. * u);
        let mut handle = ui_render::BezPath::new();
        handle.move_to(point(16.));
        handle.line_to(point(21.));
        scene.stroke_path_round(handle, muted, 2. * u);
        if !label.is_empty() {
            let style = ui_render::TextStyle {
                line_height: Some(16. / 12.),
                letter_spacing: 0.4,
                ..ui_render::TextStyle::new(theme.text_dp(12.))
            };
            let label_width = f64::from(font.measure_styled_text(label, style).width);
            let start = if node.rtl {
                bounds.x1 - 16. - label_width
            } else {
                bounds.x0 + 16.
            };
            scene.fill_rect(
                Rect::new(
                    start - 4.,
                    bounds.y0,
                    start + label_width + 4.,
                    bounds.y0 + stroke,
                ),
                0.,
                surface,
            );
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(start, bounds.y0 - 8.),
                label,
                style,
                None,
                ui_render::TextDirection::Auto,
                if node.focused { primary } else { muted },
            );
        }
    } else if compact {
        // OutlineInputBorder paints through the center of the inset RRect.
        // Deflating the outer rectangle also reduces its corner radius.
        scene.fill_rounded_rect(bounds, radius, theme.color(surface));
        scene.stroke_rounded_rect(
            bounds.inset(-stroke / 2.0),
            radius - stroke / 2.0,
            edge,
            stroke,
        );
    } else {
        scene.fill_rect(bounds, radius, theme.color(surface));
        scene.stroke_rect(bounds.inset(-stroke / 2.0), radius, edge, stroke);
    }
    let size = theme.text_dp(if compact { 14.0 } else { 16.0 });
    let x = bounds.x0
        + if outlined_search && !node.rtl {
            48.
        } else if search {
            if node.rtl { 12.0 } else { 38.0 }
        } else {
            14.0 * unit
        };
    let y = if outlined_search {
        bounds.center().y - f64::from(theme.text_dp(12.))
    } else if compact {
        bounds.center().y - f64::from(theme.text_dp(20.0)) * unit / 2.0
    } else {
        scene.text(
            Point::new(x, bounds.y0 + 6.0),
            label,
            theme.text_dp(12.0),
            if node.focused { primary } else { muted },
        );
        bounds.y0 + 24.0
    };
    let width = (bounds.width()
        - if outlined_search {
            64.
        } else if search {
            50.0 * unit
        } else {
            28.0
        })
    .max(1.0);
    let hint_visible = value.is_empty()
        && (!node.focused || search || outlined_search)
        && node.preedit.as_deref().is_none_or(str::is_empty);
    let (content, color) = if hint_visible {
        (hint, muted)
    } else {
        (value, ink)
    };
    let caret = node.caret.unwrap_or(0);
    let prefix_width =
        |font: &mut CpuRenderer, i| f64::from(font.measure_text(&value[..i], size).width);
    let preedit = node
        .preedit
        .as_deref()
        .filter(|text| node.focused && !text.is_empty());
    let [composition_start, composition_end] = node.selection.unwrap_or([caret, caret]);
    let composing_width =
        preedit.map_or(0.0, |text| f64::from(font.measure_text(text, size).width));
    let caret_extent = if preedit.is_some() {
        prefix_width(font, composition_start) + composing_width
    } else {
        prefix_width(font, caret)
    };
    let shift = if node.focused && !multiline {
        (caret_extent - width + 2.0).max(0.0)
    } else {
        0.0
    };
    // The hint has no scroll offset. Its first glyph may overhang the advance
    // box, even when x is integral in logical pixels but fractional on screen.
    let clip = if hint_visible {
        Rect::new(
            if search { x } else { bounds.x0 },
            bounds.y0,
            (x + width).ceil(),
            bounds.y1,
        )
    } else {
        Rect::new(x, y.max(bounds.y0), x + width, bounds.y1)
    };
    scene.push_clip(clip);
    if multiline {
        let composition;
        let text = if let Some(preedit) = preedit {
            composition = [
                &value[..composition_start],
                preedit,
                &value[composition_end..],
            ]
            .concat();
            &composition
        } else {
            content
        };
        // Use the same shaping and width as the paragraph below, including bidi runs.
        let layout = node.focused.then(|| {
            font.layout_selectable_paragraph(text, ui_render::TextStyle::new(size), width as f32)
        });
        if let Some(layout) = layout.as_ref() {
            if preedit.is_none() {
                if let Some([start, end]) = node.selection.filter(|[start, end]| start < end) {
                    let selection = layout.select_bytes(start, end);
                    for rect in layout.selection_rects(selection) {
                        scene.fill_rect(
                            Rect::new(x + rect.x0, y + rect.y0, x + rect.x1, y + rect.y1),
                            0.0,
                            primary.with_alpha(0.24),
                        );
                    }
                }
            }
        }
        scene.paragraph(Point::new(x, y), text, size, width as f32, color);
        if let Some(layout) = layout.as_ref() {
            let displayed_caret =
                preedit.map_or(caret, |preedit| composition_start + preedit.len());
            if let Some(preedit) = preedit {
                let composing =
                    layout.select_bytes(composition_start, composition_start + preedit.len());
                for rect in layout.selection_rects(composing) {
                    scene.fill_rect(
                        Rect::new(x + rect.x0, y + rect.y1 - 1.0, x + rect.x1, y + rect.y1),
                        0.0,
                        primary,
                    );
                }
            }
            let upstream = preedit.is_none()
                && node.caret_affinity == Some(ui_core::text::TextAffinity::Upstream);
            let (_, at) = layout.selection_handles(layout.select_bytes_with_affinity(
                displayed_caret,
                displayed_caret,
                upstream,
            ));
            let bottom = if at.y1 > at.y0 {
                at.y1
            } else {
                at.y0 + f64::from(size)
            };
            scene.fill_rect(
                Rect::new(x + at.x0, y + at.y0, x + at.x0 + 1.5, y + bottom),
                0.0,
                primary,
            );
        }
    } else if let Some(preedit) = preedit {
        let before = x - shift;
        let start = before + prefix_width(font, composition_start);
        let end = start + composing_width;
        scene.text(
            Point::new(before, y),
            &value[..composition_start],
            size,
            color,
        );
        scene.text(Point::new(start, y), preedit, size, primary);
        scene.text(Point::new(end, y), &value[composition_end..], size, color);
        scene.fill_rect(
            Rect::new(
                start,
                y + f64::from(size) + 3.0,
                end,
                y + f64::from(size) + 4.0,
            ),
            0.0,
            primary,
        );
    } else {
        if node.focused {
            if let Some([start, end]) = node.selection.filter(|[start, end]| start < end) {
                scene.fill_rect(
                    Rect::new(
                        x + prefix_width(font, start) - shift,
                        y,
                        x + prefix_width(font, end) - shift,
                        y + f64::from(size) + 4.0,
                    ),
                    2.0,
                    primary.with_alpha(0.24),
                );
            }
        }
        let origin = Point::new(x - shift, y);
        if compact {
            let style = TextStyle {
                line_height: Some(20.0 / 14.0),
                ..TextStyle::new(size)
            };
            // InputDecorator aligns the hint to the larger alphabetic baseline.
            // On Windows the empty edit line uses Segoe UI and Chinese hints use YaHei.
            let hint_offset = if hint_visible && !content.is_empty() {
                let input = font.measure_even_baseline(" ", style);
                let hint = font.measure_even_baseline(content, style);
                f64::from((input - hint).max(0.0))
            } else {
                0.0
            };
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(origin.x, origin.y + hint_offset),
                content,
                style,
                None,
                TextDirection::Auto,
                color,
            );
        } else {
            scene.text(origin, content, size, color);
        }
        if node.focused {
            let caret_x = x + caret_extent - shift;
            scene.fill_rect(
                Rect::new(caret_x, y + 1.0, caret_x + 1.5, y + f64::from(size) + 4.0),
                0.0,
                primary,
            );
        }
    }
    scene.pop_clip();
}

/// Flutter Material filled `OutlineInputBorder` without a visible side.
/// Inputs created with `View::with_filled_input` carry `surface_radii`;
/// `text_format` supplies the body typography and an Error `color_blend`
/// marks the invalid decoration state.
fn draw_filled_input(
    scene: &mut Scene,
    bounds: Rect,
    label: &str,
    value: &str,
    hint: &str,
    multiline: bool,
    node: &NodeSnapshot,
    theme: &Theme,
    font: &mut CpuRenderer,
    motion: Option<FilledInputMotion>,
) {
    let format = node.text_format.unwrap_or_default();
    let base_size = format.font_size.unwrap_or(14.0);
    // RenderEditable snaps the insertion point in global logical space.
    // Preserve the logical caret dimensions at fractional device ratios.
    let caret_rect = |left: f64, top: f64, height: f64| {
        let left = snap_to_device_pixel(left, theme.device_pixel_ratio);
        let top = snap_to_device_pixel(top, theme.device_pixel_ratio);
        Rect::new(left, top, left + 2.0, top + height)
    };
    let desktop = base_size <= 14.0;
    // Must You uses Flutter's filled OutlineInputBorder. Its four-unit gap
    // belongs to the content inset, not to the prefix icon's hit area.
    let dense_field = desktop && bounds.height() >= 40.0;
    let horizontal = if desktop { 14.0 } else { 16.0 };
    let input_top = match (desktop, dense_field) {
        (true, true) => 10.0,
        (true, false) => 6.0,
        (false, _) => 16.0,
    };
    let prefix_icon = node.input_prefix_icon;
    let prefix_slot = if desktop { 40.0 } else { 48.0 };
    let content_start = if prefix_icon.is_some() {
        prefix_slot + 4.0
    } else {
        horizontal
    };
    let width = (bounds.width() - content_start - horizontal).max(1.0);
    let line_factor = format
        .line_height
        .unwrap_or(if desktop { 20.0 / 14.0 } else { 24.0 / 16.0 });
    let font_size = theme.text_dp(base_size);
    let line_height = f64::from(font_size * line_factor);
    let style = TextStyle {
        size: font_size,
        weight: format.weight,
        letter_spacing: format.letter_spacing,
        line_height: Some(line_factor),
    };
    let primary = theme.color(ColorRole::Primary);
    let ink = theme.color(ColorRole::OnSurface);
    let muted = theme.color(ColorRole::OnSurfaceVariant);
    let error = theme.color(ColorRole::Error);
    let invalid = format
        .color_blend
        .is_some_and(|(role, amount)| role == ColorRole::Error && amount > 0.0);
    let accent = if invalid { error } else { primary };
    let foreground = if node.disabled {
        ink.with_alpha(0.38)
    } else {
        ink
    };
    let inactive_label = if node.disabled {
        ink.with_alpha(0.38)
    } else if invalid {
        error
    } else {
        muted
    };
    let active_label = if node.disabled {
        ink.with_alpha(0.38)
    } else if invalid {
        error
    } else {
        format.input_label_blend.map_or(primary, |(role, weight)| {
            primary.lerp(theme.color(role), weight)
        })
    };
    let (float_progress, label_focus_progress, hint_opacity) = motion.map_or(
        (
            f32::from(node.focused || !value.is_empty()),
            f32::from(node.focused),
            f32::from(value.is_empty() && (node.focused || label.is_empty())),
        ),
        |motion| {
            (
                motion.float_progress.clamp(0.0, 1.0),
                motion.label_focus_progress.clamp(0.0, 1.0),
                motion.hint_opacity.clamp(0.0, 1.0),
            )
        },
    );
    let label_color = inactive_label.lerp(active_label, label_focus_progress);

    let radii = node.surface_radii.unwrap_or(CornerRadii {
        top_left: 16.0,
        top_right: 16.0,
        bottom_right: 16.0,
        bottom_left: 16.0,
    });
    let normalized = radii.normalized(node.bounds.width, node.bounds.height);
    let uniform = normalized.top_left == normalized.top_right
        && normalized.top_right == normalized.bottom_right
        && normalized.bottom_right == normalized.bottom_left;
    let default_fill = if node.disabled {
        ink.with_alpha(0.04)
    } else {
        theme.color(ColorRole::SurfaceContainerHighest)
    };
    let fill = match (node.surface_srgba, node.surface_color) {
        (Some(rgba), _) => Color::from_srgba(rgba),
        (_, Some([r, g, b, a])) => Color::rgba(r, g, b, a),
        _ => default_fill,
    };
    let fill = node
        .surface_alpha
        .map_or(fill, |alpha| fill.with_alpha(alpha));
    if uniform {
        scene.fill_rounded_rect(bounds, f64::from(normalized.top_left), fill);
    } else {
        scene.fill_path(surface_corners(node.bounds, normalized, false), fill);
    }
    if let Some(border) = node
        .surface_border
        .filter(|border| border.width > 0.0 && border.alpha > 0.0)
        && uniform
    {
        scene.fill_rounded_rect_border(
            bounds,
            f64::from(normalized.top_left),
            f64::from(border.width),
            theme.color(border.color).with_alpha(border.alpha),
        );
    }

    let direction = if node.rtl {
        TextDirection::RightToLeft
    } else {
        TextDirection::Auto
    };
    if let Some(icon) = prefix_icon {
        let icon_size = if desktop { 18.0 } else { 24.0 };
        let center = Point::new(
            if node.rtl {
                bounds.x1 - prefix_slot / 2.0
            } else {
                bounds.x0 + prefix_slot / 2.0
            },
            bounds.center().y,
        );
        let tint = if node.disabled {
            ink.with_alpha(0.38)
        } else {
            muted
        };
        crate::icons::draw(
            scene,
            Rect::from_center_size(center, (icon_size, icon_size)),
            icon,
            icon_size as f32,
            tint,
            node.rtl,
        );
    }
    if !label.is_empty() {
        let label_style = TextStyle {
            size: font_size,
            weight: format.weight,
            letter_spacing: format.letter_spacing,
            line_height: Some(1.0),
        };
        let progress = f64::from(float_progress);
        let limit = (width * (1.0 + progress / 3.0)) as f32;
        let shown = display_ellipsis(font, label, Some(limit), label_style, direction);
        let label = shown.as_ref();
        let label_width = if node.rtl {
            f64::from(font.measure_styled_text(label, label_style).width)
        } else {
            0.0
        };
        let scale = 1.0 - 0.25 * f64::from(float_progress);
        // InputDecorator uses the paragraph box, which can be taller than
        // one em when a label mixes Latin and fallback glyphs.
        let label_height = if cfg!(target_os = "android") {
            let (metrics, _) = font.measure_even_paragraph(label, label_style, None, direction);
            f64::from(metrics.height)
        } else {
            f64::from(font_size)
        };
        let resting_y = bounds.center().y - label_height / 2.0;
        let floating_y = bounds.y0 - label_height * 0.75 / 2.0;
        let y = resting_y + (floating_y - resting_y) * f64::from(float_progress);
        if float_progress > 0.0 {
            let start = content_start + (horizontal - content_start) * progress;
            let x = if node.rtl {
                bounds.x1 - start - label_width * scale
            } else {
                bounds.x0 + start
            };
            scene.push_transform(Affine::translate((x, y)) * Affine::scale(scale));
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::ZERO,
                label,
                label_style,
                None,
                direction,
                label_color,
            );
            scene.pop_transform();
        } else {
            let x = if node.rtl {
                bounds.x1 - content_start - label_width
            } else {
                bounds.x0 + content_start
            };
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(x, y),
                label,
                label_style,
                None,
                direction,
                label_color,
            );
        }
    }

    let x = if node.rtl {
        bounds.x1 - content_start - width
    } else {
        bounds.x0 + content_start
    };
    let y = if !multiline && label.is_empty() && prefix_icon.is_some() {
        bounds.center().y - line_height / 2.0
    } else {
        bounds.y0 + input_top
    };
    // Hint and editable text are separate children in InputDecorator. Keeping
    // the hint independently faded lets it disappear while typed text arrives.
    let hint_visible = value.is_empty() && hint_opacity > 0.0;
    let (content, color) = (value, foreground);
    let caret = node.caret.unwrap_or(0);
    let prefix_width = |font: &mut CpuRenderer, index: usize| {
        let advance = TextStyle {
            line_height: None,
            ..style
        };
        f64::from(font.measure_styled_text(&value[..index], advance).width)
    };
    let preedit = node
        .preedit
        .as_deref()
        .filter(|text| node.focused && !text.is_empty());
    let [composition_start, composition_end] = node.selection.unwrap_or([caret, caret]);
    let composing_width = preedit.map_or(0.0, |text| {
        let advance = TextStyle {
            line_height: None,
            ..style
        };
        f64::from(font.measure_styled_text(text, advance).width)
    });
    let caret_extent = if preedit.is_some() {
        prefix_width(font, composition_start) + composing_width
    } else {
        prefix_width(font, caret)
    };
    let shift = if node.focused && !multiline {
        (caret_extent - width + 2.0).max(0.0)
    } else {
        0.0
    };
    let clip = if hint_visible {
        Rect::new(bounds.x0, bounds.y0, (x + width).ceil(), bounds.y1)
    } else {
        let top = snap_to_device_pixel(y, theme.device_pixel_ratio).min(y);
        Rect::new(x, top.max(bounds.y0), x + width, bounds.y1)
    };
    scene.push_clip(clip);
    if hint_opacity > 0.0 && !hint.is_empty() && preedit.is_none() {
        let shown;
        let caption = if multiline {
            hint
        } else {
            shown = display_ellipsis(font, hint, Some(width as f32), style, direction);
            &shown
        };
        let hint_color = if node.disabled {
            ink.with_alpha(hint_opacity * 0.38)
        } else {
            muted.with_alpha(hint_opacity)
        };
        // InputDecorator centers the full hint paragraph, including any
        // extra ascent or descent contributed by a fallback font.
        let hint_y = if cfg!(target_os = "android")
            && !multiline && label.is_empty() && prefix_icon.is_some()
        {
            let (metrics, _) = font.measure_even_paragraph(caption, style, None, direction);
            bounds.center().y - f64::from(metrics.height) / 2.0
        } else {
            y
        };
        scene.styled_text_in_direction_with_platform_even_leading(
            Point::new(x, hint_y),
            caption,
            style,
            multiline.then_some(width as f32),
            direction,
            hint_color,
        );
    }
    // Flutter EditableText forces the primary font's strut even when a
    // fallback face supplies the glyphs. Keep selection and caret in the
    // original line box, and align each IME fragment to the same baseline.
    let editable_origin = |font: &mut CpuRenderer, left: f64, text: &str| {
        let offset = if cfg!(any(windows, target_os = "android")) && !text.is_ascii() {
            font.measure_even_baseline(" ", style).round()
                - font.measure_even_baseline(text, style).round()
        } else {
            0.0
        };
        Point::new(left, y + f64::from(offset))
    };
    if multiline {
        let composition;
        let text = if let Some(preedit) = preedit {
            composition = [
                &value[..composition_start],
                preedit,
                &value[composition_end..],
            ]
            .concat();
            &composition
        } else {
            content
        };
        let layout = node
            .focused
            .then(|| font.layout_selectable_paragraph(text, style, width as f32));
        if let Some(layout) = layout.as_ref() {
            if preedit.is_none()
                && let Some([start, end]) = node.selection.filter(|[start, end]| start < end)
            {
                let selection = layout.select_bytes(start, end);
                for rect in layout.selection_rects(selection) {
                    scene.fill_rect(
                        Rect::new(x + rect.x0, y + rect.y0, x + rect.x1, y + rect.y1),
                        0.0,
                        primary.with_alpha(0.40),
                    );
                }
            }
        }
        scene.styled_text_in_direction_with_platform_even_leading(
            Point::new(x, y),
            text,
            style,
            Some(width as f32),
            direction,
            color,
        );
        if let Some(layout) = layout.as_ref() {
            let displayed_caret =
                preedit.map_or(caret, |preedit| composition_start + preedit.len());
            if let Some(preedit) = preedit {
                let composing =
                    layout.select_bytes(composition_start, composition_start + preedit.len());
                for rect in layout.selection_rects(composing) {
                    scene.fill_rect(
                        Rect::new(x + rect.x0, y + rect.y1 - 1.0, x + rect.x1, y + rect.y1),
                        0.0,
                        accent,
                    );
                }
            }
            let upstream = preedit.is_none()
                && node.caret_affinity == Some(ui_core::text::TextAffinity::Upstream);
            let (_, at) = layout.selection_handles(layout.select_bytes_with_affinity(
                displayed_caret,
                displayed_caret,
                upstream,
            ));
            let top = y + at.y0;
            let bottom = y + if at.y1 > at.y0 {
                at.y1
            } else {
                at.y0 + line_height
            };
            scene.fill_rect(caret_rect(x + at.x0, top, bottom - top), 0.0, accent);
        }
    } else if let Some(preedit) = preedit {
        let before = x - shift;
        let start = before + prefix_width(font, composition_start);
        let end = start + composing_width;
        let mut draw = |scene: &mut Scene, left: f64, text: &str, color| {
            let at = editable_origin(font, left, text);
            scene.styled_text_in_direction_with_platform_even_leading(
                at, text, style, None, direction, color,
            );
        };
        draw(scene, before, &value[..composition_start], color);
        draw(scene, start, preedit, accent);
        draw(scene, end, &value[composition_end..], color);
        scene.fill_rect(
            Rect::new(start, y + line_height - 1.0, end, y + line_height),
            0.0,
            accent,
        );
    } else {
        if node.focused
            && let Some([start, end]) = node.selection.filter(|[start, end]| start < end)
        {
            scene.fill_rect(
                Rect::new(
                    x + prefix_width(font, start) - shift,
                    y,
                    x + prefix_width(font, end) - shift,
                    y + line_height,
                ),
                0.0,
                primary.with_alpha(0.40),
            );
        }
        scene.styled_text_in_direction_with_platform_even_leading(
            editable_origin(font, x - shift, content),
            content,
            style,
            None,
            direction,
            color,
        );
        if node.focused {
            let caret_x = x + caret_extent - shift;
            scene.fill_rect(caret_rect(caret_x, y, line_height), 0.0, accent);
        }
    }
    scene.pop_clip();
}

fn centered_y(font: &mut CpuRenderer, theme: &Theme, label: &str, size: f32, bounds: Rect) -> f64 {
    bounds.center().y - f64::from(font.measure_text(label, theme.text_dp(size)).height) * 0.5
}

fn circle(scene: &mut Scene, center: Point, radius: f64, color: Color) {
    scene.fill_rect(
        Rect::from_center_size(center, (2.0 * radius, 2.0 * radius)),
        radius,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use ui_core::{UiTree, View};

    mod search_field {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test/longterm/search_field_render.rs"
        ));
    }

    #[test]
    fn page_header_rtl_aligns_each_line_to_the_start_edge() {
        let theme = Theme::new(crate::ThemeConfig::default());
        let mut renderer = CpuRenderer::new();
        let format = TextFormat {
            line_height: Some(1.5),
            weight: 700.0,
            ..TextFormat::default()
        };
        let label = View::text("title", "Settings\nUI", 18.0)
            .with_text_format(format)
            .with_layout(ui_core::Layout {
                width: Some(120.0),
                rtl: true,
                ..ui_core::Layout::default()
            });
        let mut tree = UiTree::default();
        tree.reconcile(View::group("root", [label])).unwrap();
        tree.layout_styled(Size::new(128.0, 72.0), |text, size, width, format| {
            measure_styled(&mut renderer, &theme, text, size, width, format)
        })
        .unwrap();
        let snapshot = tree.snapshot(1);
        let node = snapshot
            .semantic_nodes()
            .find(|node| node.key == "title")
            .unwrap();
        assert_eq!(node.widget.label(), Some("Settings\nUI"));
        let scene = paint(&snapshot, &theme, &mut renderer);

        let (style, _) = text_style(&theme, 18.0, Some(format));
        let mut expected = Scene::default();
        expected.fill_rect(
            Rect::new(0.0, 0.0, 128.0, 72.0),
            0.0,
            theme.color(ColorRole::Surface),
        );
        let mut y = f64::from(node.bounds.y);
        for line in ["Settings", "UI"] {
            let metrics = renderer.measure_styled_text(line, style);
            expected.styled_text(
                Point::new(f64::from(node.bounds.right()) - f64::from(metrics.width), y),
                line,
                style,
                theme.color(ColorRole::OnSurface),
            );
            y += f64::from(metrics.height);
        }
        let rgba = renderer.render(&scene, 128, 72, 1.0).unwrap().rgba;
        let expected_rgba = renderer.render(&expected, 128, 72, 1.0).unwrap().rgba;
        let diff_bytes = rgba
            .iter()
            .zip(&expected_rgba)
            .filter(|(actual, expected)| actual != expected)
            .count();
        assert_eq!(diff_bytes, 0, "both lines must align with the right edge");
    }

    #[test]
    fn page_header_text_ellipsis_keeps_graphemes_and_full_semantics() {
        let theme = Theme::new(crate::ThemeConfig::default());
        let mut renderer = CpuRenderer::new();
        let format = TextFormat {
            weight: 700.0,
            letter_spacing: 0.4,
            line_height: Some(1.25),
            overflow: TextOverflow::Ellipsis,
            rtl: Some(true),
            ..TextFormat::default()
        };
        let (style, _) = text_style(&theme, 18.0, Some(format));
        let text = "A\u{0308}WWWWWW";
        let displayed = "A\u{0308}…";
        let metrics = renderer.measure_styled_text(displayed, style);
        let next_width = renderer.measure_styled_text("A\u{0308}W…", style).width;
        let width = (metrics.width + next_width) / 2.0;
        let viewport = Size::new(128.0, 40.0);
        let label = View::text("title", text, 18.0)
            .with_text_format(format)
            .with_layout(ui_core::Layout {
                width: Some(width),
                rtl: true,
                ..ui_core::Layout::default()
            });
        let mut tree = UiTree::default();
        tree.reconcile(View::group("root", [label])).unwrap();
        tree.layout_styled(viewport, |label, size, width, format| {
            measure_styled(&mut renderer, &theme, label, size, width, format)
        })
        .unwrap();
        let snapshot = tree.snapshot(1);
        let node = snapshot
            .semantic_nodes()
            .find(|node| node.key == "title")
            .unwrap();
        assert_eq!(node.widget.label(), Some(text));
        assert!((node.bounds.height - metrics.height).abs() < 0.001);

        let scene = paint(&snapshot, &theme, &mut renderer);
        let mut expected = Scene::default();
        expected.fill_rect(
            Rect::new(0.0, 0.0, 128.0, 40.0),
            0.0,
            theme.color(ColorRole::Surface),
        );
        expected.styled_text_in_direction(
            Point::ORIGIN,
            displayed,
            style,
            Some(width),
            TextDirection::RightToLeft,
            theme.color(ColorRole::OnSurface),
        );
        assert_eq!(
            renderer.render(&scene, 128, 40, 1.0).unwrap().rgba,
            renderer.render(&expected, 128, 40, 1.0).unwrap().rgba
        );
    }

    #[test]
    fn opaque_node_opacity_paints_directly_while_fractional_opacity_keeps_its_layer() {
        use ui_core::Layout;

        let snapshot = |opacity: f32| {
            View::new(
                "surface",
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 0.0,
                },
            )
            .with_surface_color([10, 20, 30, 255])
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(16.0),
                ..Layout::default()
            })
            .with_opacity(opacity)
        };
        let layer = |opacity: f32| {
            let mut tree = UiTree::default();
            tree.reconcile(snapshot(opacity)).unwrap();
            tree.layout(ui_core::Size::new(24.0, 16.0), |_, _, _| {
                ui_core::Size::default()
            })
            .unwrap();
            let snapshot = tree.snapshot(1);
            let node = snapshot
                .nodes
                .iter()
                .find(|node| node.key == "surface")
                .unwrap();
            push_node_opacity(&mut Scene::default(), node, None)
        };
        assert!(
            !layer(1.0),
            "an opaque node should paint directly, without an isolated layer"
        );
        assert!(
            layer(0.5),
            "fractional opacity should keep its isolated layer"
        );
    }

    #[test]
    fn scroll_without_overflow_paints_an_animated_child_outside_its_viewport() {
        use ui_core::{AbsolutePosition, Layout};

        let card = View::new(
            "card",
            Widget::Surface {
                color: ColorRole::Primary,
                radius: 0.0,
            },
        )
        .with_surface_color([0, 0, 255, 255])
        .with_layout(Layout {
            absolute: Some(AbsolutePosition {
                left: 452.5,
                top: 10.0,
            }),
            width: Some(137.5),
            height: Some(80.0),
            ..Layout::default()
        });
        let mut tree = UiTree::default();
        tree.reconcile(View::group(
            "root",
            [View::new("grid", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(420.0),
                    height: Some(300.0),
                    ..Layout::default()
                })
                .with_children([card])],
        ))
        .unwrap();
        tree.layout(Size::new(600.0, 300.0), |_, _, _| Size::default())
            .unwrap();
        let frame = tree.snapshot(1);
        let card = frame.nodes.iter().find(|node| node.key == "card").unwrap();
        assert_eq!(card.clip.right(), 420.0);
        assert_eq!(card.paint_clip.unwrap().right(), 600.0);

        let mut renderer = CpuRenderer::new();
        let scene = paint(
            &frame,
            &Theme::new(crate::ThemeConfig::default()),
            &mut renderer,
        );
        let pixels = renderer.render(&scene, 600, 300, 1.0).unwrap().rgba;
        let offset = (40 * 600 + 500) * 4;
        assert_eq!(&pixels[offset..offset + 4], &[0, 0, 255, 255]);
    }

    #[test]
    fn composed_layers_share_alpha_clip_and_hit_geometry() {
        use ui_core::{AbsolutePosition, Command, Input, Layout, Phase};

        let positioned = |x, y, width, height| Layout {
            absolute: Some(AbsolutePosition { left: x, top: y }),
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        };
        let surface = |key, color, layout| {
            View::new(
                key,
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 0.0,
                },
            )
            .with_surface_color(color)
            .with_layout(layout)
        };
        let target = |key: &str, layout| {
            View::new(
                key,
                Widget::HitTarget {
                    label: key.to_owned(),
                },
            )
            .with_layout(layout)
        };
        let group = View::group(
            "moving",
            [
                surface("red", [255, 0, 0, 255], positioned(0.0, 0.0, 60.0, 60.0)),
                surface("blue", [0, 0, 255, 255], positioned(30.0, 0.0, 30.0, 60.0)),
                target("inside", positioned(0.0, 0.0, 60.0, 60.0)),
            ],
        )
        .with_layout(positioned(10.0, 10.0, 60.0, 60.0))
        .with_translation(10.0, 0.0)
        .with_opacity(0.5)
        .with_clip_radii(CornerRadii {
            top_left: 20.0,
            ..CornerRadii::default()
        });
        let root = View::group(
            "root",
            [
                surface(
                    "background",
                    [0, 0, 0, 255],
                    positioned(0.0, 0.0, 100.0, 100.0),
                ),
                target("backdrop", positioned(0.0, 0.0, 100.0, 100.0)),
                group,
            ],
        );
        let mut shifted = root.clone();
        shifted.children[2] = shifted.children[2].clone().with_translation(20.0, 0.0);
        let mut tree = UiTree::default();
        tree.reconcile(root).unwrap();
        tree.layout(Size::new(100.0, 100.0), |_, _, _| Size::default())
            .unwrap();
        let frame = tree.snapshot(1);
        assert_eq!(
            frame
                .nodes
                .iter()
                .find(|node| node.key == "moving")
                .unwrap()
                .bounds,
            Bounds::new(20.0, 10.0, 60.0, 60.0)
        );
        let mut renderer = CpuRenderer::new();
        let scene = paint(
            &frame,
            &Theme::new(crate::ThemeConfig::default()),
            &mut renderer,
        );
        let pixels = renderer.render(&scene, 100, 100, 1.0).unwrap().rgba;
        let pixel = |x: usize, y: usize| &pixels[(y * 100 + x) * 4..(y * 100 + x) * 4 + 4];
        assert_eq!(&pixel(21, 11)[..3], &[0, 0, 0]);
        assert!((100..200).contains(&pixel(30, 40)[0]) && pixel(30, 40)[2] == 0);
        assert!((100..200).contains(&pixel(65, 40)[2]) && pixel(65, 40)[0] == 0);
        for (x, y, key) in [(21.0, 11.0, "backdrop"), (35.0, 35.0, "inside")] {
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            });
            assert_eq!(
                tree.input(Input::PointerButton {
                    x,
                    y,
                    phase: Phase::Up
                }),
                Some(Command::Click { key: key.into() })
            );
        }
        tree.reconcile(shifted).unwrap();
        tree.layout(Size::new(100.0, 100.0), |_, _, _| Size::default())
            .unwrap();
        assert_eq!(
            tree.snapshot(2)
                .nodes
                .iter()
                .find(|node| node.key == "moving")
                .unwrap()
                .bounds
                .x,
            30.0
        );
    }

    #[test]
    fn indeterminate_progress_uses_the_ui_clock_and_respects_reduced_motion() {
        let mut tree = UiTree::default();
        tree.reconcile(View::new(
            "download",
            Widget::ProgressBar {
                label: "Downloading".to_owned(),
                value: None,
                track: ColorRole::SurfaceContainerHighest,
                thickness: 4.0,
            },
        ))
        .unwrap();
        tree.layout(Size::new(100.0, 4.0), |_, _, _| Size::default())
            .unwrap();

        let mut renderer = CpuRenderer::new();
        let theme = Theme::new(crate::ThemeConfig::default());
        let draw = |tree: &UiTree, theme: &Theme, renderer: &mut CpuRenderer| {
            let frame = tree.snapshot(1);
            let scene = paint(&frame, theme, renderer);
            renderer.render(&scene, 100, 4, 1.0).unwrap().rgba
        };
        let initial = draw(&tree, &theme, &mut renderer);
        tree.advance_animations(Duration::from_millis(300));
        let moving = draw(&tree, &theme, &mut renderer);
        let sample = (2 * 100 + 12) * 4;
        assert_ne!(initial[sample..sample + 4], moving[sample..sample + 4]);

        let reduced = Theme::new(crate::ThemeConfig {
            reduce_motion: true,
            ..Default::default()
        });
        let stable = draw(&tree, &reduced, &mut renderer);
        tree.advance_animations(Duration::from_millis(500));
        assert_eq!(stable, draw(&tree, &reduced, &mut renderer));
    }
}
