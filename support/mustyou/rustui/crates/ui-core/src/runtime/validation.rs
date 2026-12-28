use super::*;

pub(super) fn validate<'a>(
    view: &'a View,
    keys: &mut HashSet<&'a str>,
    retained: &mut HashSet<&'a str>,
    allowed: u32,
) -> Result<(), UiError> {
    if let Some(storage) = &view.retained_scroll_keys {
        retained.extend(storage.iter().map(String::as_str));
    }
    if view.key.trim().is_empty() || !keys.insert(&view.key) {
        return Err(UiError::InvalidKey(view.key.clone()));
    }
    let invalid = |property| UiError::InvalidProperty {
        key: view.key.clone(),
        property,
    };
    if allowed != u32::MAX && !view.widget.kind().included(allowed) {
        return Err(invalid("native template widget set"));
    }
    if let Some(radius) = view.button_press_radius
        && (!radius.is_finite()
            || radius < 0.0
            || view.clip_radii.is_none()
            || !matches!(view.widget, Widget::Button { .. }))
    {
        return Err(invalid("button press radius"));
    }
    if view.animated_button_hover
        && !matches!(
            view.widget,
            Widget::Button { .. } | Widget::AppSwitch { .. } | Widget::HitTarget { .. }
        )
    {
        return Err(invalid("animated button hover"));
    }
    if view.switch_track_scale.is_some_and(|scale| {
        !scale.is_finite() || scale <= 0.0 || !matches!(view.widget, Widget::AppSwitch { .. })
    }) {
        return Err(invalid("switch track scale"));
    }
    let numbers = [
        view.layout.width,
        view.layout.height,
        view.layout.max_width,
        Some(view.layout.min_height),
        Some(view.layout.padding),
        Some(view.layout.gap),
        Some(view.layout.grow),
    ];
    if view.layout.columns == 0
        || view
            .layout
            .pixel_grid_offset_x
            .is_some_and(|x| !x.is_finite())
        || view
            .layout
            .pixel_aligned_dpr
            .is_some_and(|dpr| !dpr.is_finite() || dpr <= 0.0)
        || numbers
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite() || n < 0.0)
    {
        return Err(invalid("layout"));
    }
    if view
        .layout
        .absolute
        .is_some_and(|p| !p.left.is_finite() || !p.top.is_finite())
        || view
            .translation
            .is_some_and(|p| !p.x.is_finite() || !p.y.is_finite())
        || view
            .fractional_translation
            .is_some_and(|p| !p.x.is_finite() || !p.y.is_finite())
        || view
            .attached_recording_offset
            .is_some_and(|p| !p.x.is_finite() || !p.y.is_finite())
        || view.rotation.is_some_and(|r| {
            !r.radians.is_finite() || !r.pivot_x.is_finite() || !r.pivot_y.is_finite()
        })
        || view.scale.is_some_and(|s| {
            !s.x.is_finite()
                || !s.y.is_finite()
                || s.x == 0.0
                || s.y == 0.0
                || !s.pivot_x.is_finite()
                || !s.pivot_y.is_finite()
        })
        || view.split_handle_offset.is_some_and(|n| !n.is_finite())
    {
        return Err(invalid("position"));
    }
    if view.opacity.is_some_and(|n| !(0.0..=1.0).contains(&n)) {
        return Err(invalid("opacity"));
    }
    let invalid_bounds = |bounds: Bounds| {
        !bounds.x.is_finite()
            || !bounds.y.is_finite()
            || !bounds.width.is_finite()
            || !bounds.height.is_finite()
            || bounds.width < 0.0
            || bounds.height < 0.0
    };
    if view
        .image_blur_sigma
        .is_some_and(|sigma| !sigma.is_finite() || sigma < 0.)
    {
        return Err(invalid("image blur sigma"));
    }
    if view.opacity_layer_bounds.is_some_and(invalid_bounds) {
        return Err(invalid("opacity layer bounds"));
    }
    if view.surface_fill_bounds.is_some_and(|bounds| {
        !matches!(view.widget, Widget::Surface { .. }) || invalid_bounds(bounds)
    }) {
        return Err(invalid("surface fill bounds"));
    }
    visual::validate_surface(view)?;
    if view.hit_target_style.is_some_and(|style| {
        !style.radius.is_finite()
            || style.radius < 0.0
            || [
                style.hover_opacity,
                style.focus_opacity,
                style.pressed_opacity,
            ]
            .into_iter()
            .any(|value| !(0.0..=1.0).contains(&value))
            || style.bounds.is_some_and(|bounds| {
                ![bounds.x, bounds.y, bounds.width, bounds.height]
                    .into_iter()
                    .all(f32::is_finite)
                    || bounds.width < 0.0
                    || bounds.height < 0.0
            })
    }) {
        return Err(invalid("hit target style"));
    }
    if let Some(spec) = &view.slider_visual
        && (!matches!(view.widget, Widget::Slider { .. })
            || !spec.track_height.is_finite()
            || spec.track_height <= 0.0
            || !spec.outline_width.is_finite()
            || spec.outline_width < 0.0
            || !spec.font_size.is_finite()
            || spec.font_size <= 0.0
            || !spec.unit.is_finite()
            || spec.unit <= 0.0
            || !spec.continuous_step.is_finite()
            || spec.continuous_step <= 0.0)
    {
        return Err(invalid("slider visual"));
    }
    if view.button_visual.is_some_and(|visual| {
        !matches!(view.widget, Widget::Button { .. })
            || !visual.device_pixel_ratio.is_finite()
            || visual.device_pixel_ratio <= 0.0
            || [
                visual.size.width,
                visual.size.height,
                visual.label_size,
                visual.outline_width,
            ]
            .into_iter()
            .any(|value| !value.is_finite() || value <= 0.0)
    }) {
        return Err(invalid("button visual"));
    }
    if view.text_format.is_some_and(|format| {
        !matches!(
            view.widget,
            Widget::Text { .. }
                | Widget::Button { .. }
                | Widget::Input { .. }
                | Widget::Icon { .. }
        ) || format
            .font_size
            .is_some_and(|size| !size.is_finite() || size <= 0.0)
            || !(1.0..=1000.0).contains(&format.weight)
            || !format.letter_spacing.is_finite()
            || format
                .line_height
                .is_some_and(|height| !height.is_finite() || height <= 0.0)
    }) {
        return Err(invalid("text format"));
    }
    match &view.widget {
        Widget::ProgressBar {
            value, thickness, ..
        } if value.is_some_and(|value| !(0.0..=1.0).contains(&value))
            || !thickness.is_finite()
            || *thickness <= 0.0 =>
        {
            return Err(invalid("progress bar"));
        }
        Widget::RasterImage {
            width,
            height,
            rgba,
        } if *width == 0
            || *height == 0
            || u64::from(*width) * u64::from(*height) * 4 != rgba.len() as u64 =>
        {
            return Err(invalid("RGBA image dimensions"));
        }
        Widget::Text { size, .. } if !size.is_finite() || *size <= 0.0 => {
            return Err(invalid("font size"));
        }
        Widget::Icon { size, .. } | Widget::VectorIcon { size, .. }
            if !size.is_finite() || *size <= 0.0 =>
        {
            return Err(invalid("icon size"));
        }
        Widget::Surface { radius, .. } if !radius.is_finite() || *radius < 0.0 => {
            return Err(invalid("radius"));
        }
        Widget::Slider {
            value,
            min,
            max,
            step,
            ..
        } if ![value, min, max, step].into_iter().all(|n| n.is_finite())
            || min > max
            || (min == max && !(view.disabled && view.slider_visual.is_some()))
            || value < min
            || value > max
            || *step < 0.0 =>
        {
            return Err(invalid("slider range"));
        }
        Widget::Progress { value, .. } if !(0.0..=1.0).contains(value) => {
            return Err(invalid("progress"));
        }
        _ => {}
    }
    for child in &view.children {
        validate(child, keys, retained, allowed)?;
    }
    Ok(())
}
