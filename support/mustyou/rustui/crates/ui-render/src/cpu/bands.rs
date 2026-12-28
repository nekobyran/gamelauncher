//! Restrict rasterization to rows affected by a change in a retained surface.
//! Coordinates stay in the original scene so antialiasing and text hinting do
//! not depend on where the updated rows start.
use crate::scene::{Command, Scene};
use crate::text::TextEngine;
use kurbo::{Affine, Rect};
use skrifa::raw::TableProvider;
use std::ops::Range;
use std::sync::OnceLock;

pub(super) fn retain_trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RUSTUI_RENDER_STATS").is_some())
}

pub(super) fn variant_name(command: &Command) -> &'static str {
    match command {
        Command::Fill(..) => "Fill",
        Command::Stroke(..) => "Stroke",
        Command::LinearGradient(..) => "LinearGradient",
        Command::FragmentShader(..) => "FragmentShader",
        Command::Text { .. } => "Text",
        Command::Glyphs { .. } => "Glyphs",
        Command::Image(..) => "Image",
        Command::Shadow(..) => "Shadow",
        Command::BackdropBlur { .. } => "BackdropBlur",
        Command::PhysicalShadow(..) => "PhysicalShadow",
        Command::PushClip(..) => "PushClip",
        Command::PushClipPath(..) => "PushClipPath",
        Command::PopClip => "PopClip",
        Command::PushTransform(..) => "PushTransform",
        Command::PopTransform => "PopTransform",
        Command::PushOpacity(..) => "PushOpacity",
        Command::PushImageBlur(..) => "PushImageBlur",
        Command::PopOpacity => "PopOpacity",
    }
}

fn text_ink(
    engine: &mut TextEngine,
    command: &Command,
    mut index: usize,
    windows_ui_fonts: bool,
) -> Option<Rect> {
    let Command::Text {
        origin,
        value,
        style,
        width,
        direction,
        platform_leading,
        ..
    } = command
    else {
        return None;
    };
    if !TextEngine::cacheable_label(index, value) || super::validate_text_size(style.size).is_err()
    {
        return None;
    }
    // Reuse the old shaped line and prepare the replacement at its actual cache slot.
    let layout = engine.paint_layout(
        &mut index,
        value,
        *style,
        *width,
        *direction,
        windows_ui_fonts,
    );
    let mut bounds: Option<Rect> = None;
    let mut supported = true;
    super::draw_glyphs(
        &layout,
        *origin,
        *platform_leading,
        |font, size, coords, glyphs| {
            let face = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok();
            // Only static outline fonts have a single conservative head box.
            // Do not infer bounds from advances for fallback, emoji or variable runs.
            if !coords.is_empty()
                || !face.is_some_and(|f| {
                    f.glyf().is_ok()
                        && f.fvar().is_err()
                        && f.colr().is_err()
                        && f.cbdt().is_err()
                        && f.ebdt().is_err()
                        && f.sbix().is_err()
                        && f.svg().is_err()
                })
            {
                supported = false;
                return Ok(());
            }
            let Some(ink) = (crate::Font { data: font.clone() }).ink_bounds(size) else {
                supported = false;
                return Ok(());
            };
            for glyph in glyphs {
                let rect = ink + kurbo::Vec2::new(glyph.x.into(), glyph.y.into());
                bounds = Some(bounds.map_or(rect, |old| old.union(rect)));
            }
            Ok(())
        },
    )
    .ok()?;
    bounds.filter(|_| supported)
}

fn text_layout_bounds(
    engine: &mut TextEngine,
    command: &Command,
    mut index: usize,
    windows_ui_fonts: bool,
) -> Option<Rect> {
    let Command::Text {
        origin,
        value,
        style,
        width,
        direction,
        ..
    } = command
    else {
        return None;
    };
    if super::validate_text_size(style.size).is_err() {
        return None;
    }
    let layout = engine.paint_layout(
        &mut index,
        value,
        *style,
        *width,
        *direction,
        windows_ui_fonts,
    );
    let size = f64::from(style.size);
    let width = f64::from(layout.width());
    let height = f64::from(layout.height());
    if !width.is_finite() || !height.is_finite() {
        return None;
    }
    // Variable, colour and fallback fonts do not expose one static outline
    // box. Their shaped line box plus one em of overhang still covers glyph
    // ink, bearings and combining marks without giving up row locality.
    Some(Rect::new(
        origin.x - size,
        origin.y - size,
        origin.x + width + size,
        origin.y + height + size,
    ))
}

fn glyphs_bounds(size: f32, glyphs: &[crate::Glyph]) -> Option<Rect> {
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    let size = f64::from(size);
    let mut bounds: Option<Rect> = None;
    for glyph in glyphs {
        let x = f64::from(glyph.x);
        let y = f64::from(glyph.y);
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let rect = Rect::new(x - size, y - size, x + size, y + size);
        bounds = Some(bounds.map_or(rect, |old| old.union(rect)));
    }
    Some(bounds.unwrap_or(Rect::new(0., 0., 0., 0.)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubtreeClose {
    PopTransform,
    PopClip,
}

fn subtree_bounds(
    scene: &Scene,
    push_index: usize,
    parent_transform: Affine,
    parent_clip: Rect,
    close: SubtreeClose,
    engine: &mut TextEngine,
    mut label_index: usize,
    windows_ui_fonts: bool,
) -> Option<Rect> {
    let (mut transform, mut clip) = match (scene.commands.get(push_index)?, close) {
        (Command::PushTransform(first), SubtreeClose::PopTransform) => {
            (parent_transform * *first, parent_clip)
        }
        (Command::PushClipPath(path, _), SubtreeClose::PopClip) => (
            parent_transform,
            parent_clip
                .intersect(parent_transform.transform_rect_bbox(path.as_bez_path().control_box())),
        ),
        _ => return None,
    };
    let mut transforms = Vec::new();
    let mut clips = Vec::new();
    let mut depth = 1_usize;
    let mut bounds: Option<Rect> = None;
    for command in &scene.commands[push_index + 1..] {
        use Command::*;
        let local = match command {
            PushTransform(next) => {
                if close == SubtreeClose::PopTransform {
                    depth += 1;
                }
                transforms.push(transform);
                transform *= *next;
                continue;
            }
            PopTransform => {
                if close == SubtreeClose::PopTransform {
                    depth -= 1;
                    if depth == 0 {
                        return Some(bounds.unwrap_or(Rect::new(0., 0., 0., 0.)));
                    }
                }
                transform = transforms.pop()?;
                continue;
            }
            PushClip(rect, _) => {
                if close == SubtreeClose::PopClip {
                    depth += 1;
                }
                clips.push(clip);
                clip = clip.intersect(transform.transform_rect_bbox(rect.abs()));
                continue;
            }
            PushClipPath(path, _) => {
                if close == SubtreeClose::PopClip {
                    depth += 1;
                }
                clips.push(clip);
                clip =
                    clip.intersect(transform.transform_rect_bbox(path.as_bez_path().control_box()));
                continue;
            }
            PopClip => {
                if close == SubtreeClose::PopClip {
                    depth -= 1;
                    if depth == 0 {
                        return Some(bounds.unwrap_or(Rect::new(0., 0., 0., 0.)));
                    }
                }
                clip = clips.pop()?;
                continue;
            }
            PushImageBlur(..) => return None,
            PushOpacity(..) | PopOpacity => continue,
            Fill(path, _) => path.as_bez_path().control_box(),
            Stroke(path, _, width, _) => path
                .as_bez_path()
                .control_box()
                .inflate(*width * 2.0 + 2.0, *width * 2.0 + 2.0),
            LinearGradient(path, ..) => path.as_bez_path().control_box(),
            FragmentShader(rect, _) => rect.inflate(2.0, 2.0),
            Text { value, .. } => {
                let index = label_index;
                if TextEngine::cacheable_label(index, value) {
                    label_index += 1;
                }
                match text_layout_bounds(engine, command, index, windows_ui_fonts) {
                    Some(bounds) => bounds,
                    None => {
                        if retain_trace_enabled() {
                            eprintln!("rustui retained reject reason=subtree_text");
                        }
                        return None;
                    }
                }
            }
            Glyphs { size, glyphs, .. } => match glyphs_bounds(*size, glyphs) {
                Some(bounds) => bounds,
                None => {
                    if retain_trace_enabled() {
                        eprintln!("rustui retained reject reason=subtree_glyphs");
                    }
                    return None;
                }
            },
            Image(_, rect) => *rect,
            Shadow(rect, _, sigma, _) => {
                rect.inflate(f64::from(*sigma) * 3.0, f64::from(*sigma) * 3.0)
            }
            BackdropBlur { bounds, .. } => *bounds,
            PhysicalShadow(..) => return None,
        };
        if !local.is_finite() {
            return None;
        }
        let mapped = transform.transform_rect_bbox(local).intersect(clip);
        if mapped.is_finite() && mapped.width() > 0.0 && mapped.height() > 0.0 {
            bounds = Some(bounds.map_or(mapped, |old| old.union(mapped)));
        }
    }
    None
}

pub(super) struct Previous {
    pub scene: Scene,
    pub scale: f64,
}

impl Previous {
    pub fn changed_rows(
        &self,
        scene: &Scene,
        scale: f64,
        height: u16,
        engine: &mut TextEngine,
    ) -> Option<Range<u16>> {
        if self.scale != scale || self.scene.windows_ui_fonts != scene.windows_ui_fonts {
            return None;
        }
        // Filters may sample pixels outside the modified rows.
        if self.scene.commands.iter().chain(&scene.commands).any(|command| {
            matches!(command, Command::BackdropBlur { .. } | Command::PushImageBlur(..))
        }) {
            return None;
        }
        self.matching_rows(scene, scale, height, engine)
            .or_else(|| super::clip_damage::rows(&self.scene, scene, scale, height))
    }

    fn matching_rows(
        &self,
        scene: &Scene,
        scale: f64,
        height: u16,
        engine: &mut TextEngine,
    ) -> Option<Range<u16>> {
        if self.scene.commands.len() != scene.commands.len() {
            if retain_trace_enabled() {
                eprintln!(
                    "rustui retained reject reason=shape old={} new={}",
                    self.scene.commands.len(),
                    scene.commands.len()
                );
            }
            return None;
        }

        let mut transform = Affine::scale(scale);
        let mut transforms = Vec::new();
        let mut clip = Rect::new(0., 0., 65535., f64::from(height));
        let mut clips = Vec::new();
        let mut rows = height..0;
        let mut label_index = 0;
        let windows_ui_fonts = scene.windows_ui_fonts;
        for (command_index, (old, new)) in
            self.scene.commands.iter().zip(&scene.commands).enumerate()
        {
            use Command::*;
            let bounds = match (old, new) {
                (Image(a, r), Image(b, s)) => {
                    if r == s && std::sync::Arc::ptr_eq(&a.pixmap, &b.pixmap) {
                        continue;
                    }
                    transform.transform_rect_bbox(r.abs().union(s.abs())).intersect(clip)
                }
                (Fill(a, c), Fill(b, d)) => {
                    if a == b && c == d {
                        continue;
                    }
                    let path = a
                        .as_bez_path()
                        .control_box()
                        .union(b.as_bez_path().control_box());
                    transform.transform_rect_bbox(path).intersect(clip)
                }
                (
                    Text {
                        origin: a,
                        value: v,
                        style: s,
                        width: w,
                        direction: dir,
                        color: c,
                        platform_leading: lead,
                    },
                    Text {
                        origin: b,
                        value: v2,
                        style: s2,
                        width: w2,
                        direction: dir2,
                        color: d,
                        platform_leading: lead2,
                    },
                ) => {
                    let index = label_index;
                    if TextEngine::cacheable_label(index, v2) {
                        label_index += 1;
                    }
                    if a == b
                        && v == v2
                        && s == s2
                        && w == w2
                        && dir == dir2
                        && c == d
                        && lead == lead2
                    {
                        continue;
                    }
                    let old_ink = text_ink(engine, old, index, windows_ui_fonts);
                    let new_ink = text_ink(engine, new, index, windows_ui_fonts);
                    match (old_ink, new_ink) {
                        (Some(a), Some(b)) => {
                            transform.transform_rect_bbox(a.union(b)).intersect(clip)
                        }
                        _ => match (
                            text_layout_bounds(engine, old, index, windows_ui_fonts),
                            text_layout_bounds(engine, new, index, windows_ui_fonts),
                        ) {
                            (Some(a), Some(b)) => {
                                transform.transform_rect_bbox(a.union(b)).intersect(clip)
                            }
                            _ => {
                                if retain_trace_enabled() {
                                    eprintln!("rustui retained reject reason=text index={index}");
                                }
                                return None;
                            }
                        },
                    }
                }
                (PushClip(r, aa), PushClip(r2, aa2)) if r == r2 && aa == aa2 => {
                    clips.push(clip);
                    clip = clip.intersect(transform.transform_rect_bbox(r.abs()));
                    continue;
                }
                (PushClipPath(p, aa), PushClipPath(q, aa2)) if p == q && aa == aa2 => {
                    clips.push(clip);
                    clip = clip
                        .intersect(transform.transform_rect_bbox(p.as_bez_path().control_box()));
                    continue;
                }
                (PushClipPath(p, _), PushClipPath(q, _)) => {
                    let old_box = transform
                        .transform_rect_bbox(p.as_bez_path().control_box())
                        .intersect(clip);
                    let new_box = transform
                        .transform_rect_bbox(q.as_bez_path().control_box())
                        .intersect(clip);
                    let area = |rect: Rect| rect.width().max(0.0) * rect.height().max(0.0);
                    let clip_area = area(clip);
                    if clip_area > 0.0 && area(old_box).max(area(new_box)) >= clip_area * 0.25 {
                        if retain_trace_enabled() {
                            eprintln!(
                                "rustui retained reject reason=clip_large index={command_index}"
                            );
                        }
                        return None;
                    }
                    let old_bounds = match subtree_bounds(
                        &self.scene,
                        command_index,
                        transform,
                        clip,
                        SubtreeClose::PopClip,
                        engine,
                        label_index,
                        windows_ui_fonts,
                    ) {
                        Some(bounds) => bounds,
                        None => {
                            if retain_trace_enabled() {
                                eprintln!(
                                    "rustui retained reject reason=clip_old index={command_index}"
                                );
                            }
                            return None;
                        }
                    };
                    let new_bounds = match subtree_bounds(
                        scene,
                        command_index,
                        transform,
                        clip,
                        SubtreeClose::PopClip,
                        engine,
                        label_index,
                        windows_ui_fonts,
                    ) {
                        Some(bounds) => bounds,
                        None => {
                            if retain_trace_enabled() {
                                eprintln!(
                                    "rustui retained reject reason=clip_new index={command_index}"
                                );
                            }
                            return None;
                        }
                    };
                    if retain_trace_enabled() {
                        eprintln!(
                            "rustui retained clip index={command_index} old={old_bounds:?} new={new_bounds:?}"
                        );
                    }
                    clips.push(clip);
                    clip = clip
                        .intersect(transform.transform_rect_bbox(q.as_bez_path().control_box()));
                    old_bounds.union(new_bounds)
                }
                (PopClip, PopClip) => {
                    clip = clips.pop()?;
                    continue;
                }
                (PushTransform(t), PushTransform(u)) if t == u => {
                    transforms.push(transform);
                    transform *= *t;
                    continue;
                }
                (PushTransform(_), PushTransform(u)) => {
                    let old_bounds = match subtree_bounds(
                        &self.scene,
                        command_index,
                        transform,
                        clip,
                        SubtreeClose::PopTransform,
                        engine,
                        label_index,
                        windows_ui_fonts,
                    ) {
                        Some(bounds) => bounds,
                        None => {
                            if retain_trace_enabled() {
                                eprintln!(
                                    "rustui retained reject reason=subtree_old index={command_index}"
                                );
                            }
                            return None;
                        }
                    };
                    let new_bounds = match subtree_bounds(
                        scene,
                        command_index,
                        transform,
                        clip,
                        SubtreeClose::PopTransform,
                        engine,
                        label_index,
                        windows_ui_fonts,
                    ) {
                        Some(bounds) => bounds,
                        None => {
                            if retain_trace_enabled() {
                                eprintln!(
                                    "rustui retained reject reason=subtree_new index={command_index}"
                                );
                            }
                            return None;
                        }
                    };
                    if retain_trace_enabled() {
                        eprintln!(
                            "rustui retained subtree index={command_index} old={old_bounds:?} new={new_bounds:?}"
                        );
                    }
                    transforms.push(transform);
                    transform *= *u;
                    old_bounds.union(new_bounds)
                }
                (PopTransform, PopTransform) => {
                    transform = transforms.pop()?;
                    continue;
                }
                (PushOpacity(a, b), PushOpacity(c, d)) if a == c && b == d => continue,
                (PushOpacity(a, b), PushOpacity(c, d)) => match (b, d) {
                    (Some(a), Some(b)) if a.is_finite() && b.is_finite() => {
                        transform.transform_rect_bbox(a.union(*b)).intersect(clip)
                    }
                    _ => {
                        if retain_trace_enabled() {
                            eprintln!(
                                "rustui retained reject reason=opacity index={command_index} old={a} new={c} old_bounds={b:?} new_bounds={d:?}"
                            );
                        }
                        return None;
                    }
                },
                // Expanded filter output can cover several dirty bands.
                (PushImageBlur(..), _) | (_, PushImageBlur(..)) => return None,
                (PopOpacity, PopOpacity) => continue,
                (Stroke(a, c, w, s), Stroke(b, d, v, t))
                    if a == b && c == d && w == v && s == t =>
                {
                    continue;
                }
                (
                    LinearGradient(a, s, e, stops, blend),
                    LinearGradient(b, s2, e2, stops2, blend2),
                ) => {
                    if a == b && s == s2 && e == e2 && stops == stops2 && blend == blend2 {
                        continue;
                    }
                    let path = a
                        .as_bez_path()
                        .control_box()
                        .union(b.as_bez_path().control_box());
                    transform.transform_rect_bbox(path).intersect(clip)
                }
                (FragmentShader(a, sa), FragmentShader(b, sb)) => {
                    if a == b && std::sync::Arc::ptr_eq(&sa.0, &sb.0) {
                        continue;
                    }
                    transform
                        .transform_rect_bbox(a.union(*b))
                        .inflate(2.0, 2.0)
                        .intersect(clip)
                }
                (
                    Glyphs {
                        font: a,
                        size: sa,
                        glyphs: ga,
                        color: ca,
                    },
                    Glyphs {
                        font: b,
                        size: sb,
                        glyphs: gb,
                        color: cb,
                    },
                ) => {
                    if a.data == b.data && sa == sb && ga == gb && ca == cb {
                        continue;
                    }
                    let (Some(ra), Some(rb)) = (glyphs_bounds(*sa, ga), glyphs_bounds(*sb, gb))
                    else {
                        return None;
                    };
                    transform.transform_rect_bbox(ra.union(rb)).intersect(clip)
                }
                (Shadow(a, ra, sigma, c), Shadow(b, rb, sigma2, c2))
                    if a == b && ra == rb && sigma == sigma2 && c == c2 =>
                {
                    continue;
                }
                (PhysicalShadow(a, e, c, aa), PhysicalShadow(b, e2, c2, aa2))
                    if a == b && e == e2 && c == c2 && aa == aa2 =>
                {
                    continue;
                }
                (
                    BackdropBlur {
                        bounds: a,
                        sigma,
                        tint,
                    },
                    BackdropBlur {
                        bounds: b,
                        sigma: sigma2,
                        tint: tint2,
                    },
                ) if a == b && sigma == sigma2 && tint == tint2 => continue,
                // Includes filters sampling the old and new neighbourhoods,
                // dynamic shaders, changing scopes and insertions/removals.
                _ => {
                    if retain_trace_enabled() {
                        eprintln!(
                            "rustui retained reject reason=command index={command_index} old={} new={}",
                            variant_name(old),
                            variant_name(new)
                        );
                    }
                    return None;
                }
            };
            if !bounds.is_finite() {
                if retain_trace_enabled() {
                    eprintln!("rustui retained reject reason=nonfinite");
                }
                return None;
            }
            // Cover snapped hard clips, edge coverage and complete Vello tile rows.
            let was_full = rows.start == 0 && rows.end == height;
            let top = (bounds.y0.floor() as u16).saturating_sub(2) & !3;
            let bottom = (bounds.y1.ceil() as u32).saturating_add(5) & !3;
            rows.start = rows.start.min(top);
            rows.end = rows.end.max(bottom.min(u32::from(height)) as u16);
            if retain_trace_enabled() && !was_full && rows.start == 0 && rows.end == height {
                eprintln!(
                    "rustui retained full index={command_index} variant={} bounds={bounds:?}",
                    variant_name(new)
                );
            }
            if rows == (0..height) {
                return None;
            }
        }
        Some(rows.start.min(rows.end)..rows.end)
    }
}
