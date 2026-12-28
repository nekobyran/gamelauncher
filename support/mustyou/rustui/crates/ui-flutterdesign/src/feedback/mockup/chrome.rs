use super::*;

pub(super) fn append(items: &mut Vec<View>, key: &str, v: AppMockupViewport) {
    use AppMockupOs::*;
    let Size {
        width: w,
        height: h,
    } = v.screen;
    let u = px(w, 0.035).max(10.);
    let g = px(u, 0.36);
    let p = px(u, 0.5);
    let (t, b) = (v.inset_top, v.inset_bottom);
    let name = |part: &str| format!("{key}.{part}");
    let mut tiles =
        |part: &str, mut x: f32, y: f32, widths: &[f32], height: f32, max_height: f32| {
            for (i, &width) in widths.iter().enumerate() {
                let tile = surface(
                    format!("{key}.{part}.{i}"),
                    ColorRole::OnSurface,
                    0.3 * height,
                )
                .with_surface_alpha(0.38);
                items.push(at(tile, x, y, width, height.min(max_height)));
                x += width + p;
            }
        };
    if t + b > 0. {
        match v.os {
            Macos => {
                let y = (t - g) / 2.;
                tiles(
                    "left",
                    3. * g + 3.9 * p,
                    y,
                    &[3. * g, 2. * g, 2.4 * g],
                    g,
                    t,
                );
                tiles("right", w - 2.5 * p - 4.6 * g, y, &[1.6 * g, 3. * g], g, t);
                let d = px(u, 1.3);
                let width = 5. * d + 6. * p;
                tiles(
                    "dock",
                    (w - width) / 2. + p,
                    h - b + p,
                    &[d; 5],
                    d,
                    b - 2. * p,
                );
                items.insert(
                    1,
                    at(
                        surface(name("menu"), ColorRole::SurfaceContainer, 0.)
                            .with_surface_alpha(0.8),
                        0.,
                        0.,
                        w,
                        t,
                    ),
                );
                items.insert(
                    3,
                    at(
                        surface(
                            name("tray"),
                            ColorRole::SurfaceContainerHigh,
                            (d + 2. * p) * 0.18,
                        )
                        .with_surface_alpha(0.8),
                        (w - width) / 2.,
                        h - b,
                        width,
                        b,
                    ),
                );
                for (i, color) in [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]]
                    .into_iter()
                    .enumerate()
                {
                    items.push(at(
                        surface(format!("{key}.light.{i}"), ColorRole::OnSurface, g / 2.)
                            .with_surface_color(color),
                        1.5 * p + i as f32 * (g + 0.7 * p),
                        y,
                        g,
                        g,
                    ));
                }
            }
            Linux => {
                let y = (t - g) / 2.;
                tiles("left", 2. * p, y, &[3. * g, 2. * g], g, t);
                tiles("center", (w - 4. * g - p) / 2., y, &[3.4 * g], g, t);
                tiles(
                    "right",
                    w - 4. * p - 5.6 * g,
                    y,
                    &[1.6 * g, 1.6 * g, 2.4 * g],
                    g,
                    t,
                );
                items.insert(
                    1,
                    at(
                        surface(name("bar"), ColorRole::SurfaceContainer, 0.)
                            .with_surface_alpha(0.85),
                        0.,
                        0.,
                        w,
                        t,
                    ),
                );
            }
            Windows => {
                let s = px(u, 0.95);
                let x = (w - 5. * s - 4.5 * p) / 2.;
                let y = h - (b + s) / 2.;
                tiles("apps", x + s + 1.5 * p, y, &[s; 4], s, b);
                items.insert(
                    1,
                    at(
                        surface(name("bar"), ColorRole::SurfaceContainer, 0.)
                            .with_surface_alpha(0.85),
                        0.,
                        h - b,
                        w,
                        b,
                    ),
                );
                for i in 0..4 {
                    items.push(at(
                        surface(format!("{key}.pane.{i}"), ColorRole::OnSurface, 1.)
                            .with_surface_alpha(0.6),
                        x + (i % 2) as f32 * s * 0.57,
                        y + (i / 2) as f32 * s * 0.57,
                        s * 0.43,
                        s * 0.43,
                    ));
                }
            }
            Ios | Ipados | Android => {
                let gap = if v.notch == AppMockupNotch::None {
                    0.
                } else {
                    px(u, 0.6)
                };
                let y = (t + gap - g) / 2.;
                tiles("clock", 2. * p, y, &[px(u, 1.4)], g, t);
                let sw = px(g, 0.18).max(1.) * 7.6 + 3.9 * g;
                items.push(at(
                    vector(name("status"), VectorIcon::DeviceStatus, g),
                    w - 2. * p - sw,
                    y,
                    sw,
                    g,
                ));
                if v.os == Android {
                    let s = g * 1.6;
                    items.push(at(
                        vector(name("nav"), VectorIcon::AndroidNavigation, s),
                        (w - 5.25 * s) / 2.,
                        h - (b + s) / 2.,
                        5.25 * s,
                        s,
                    ));
                } else {
                    let width = px(w, 0.36);
                    let height = (g * 0.28).max(3.);
                    items.push(at(
                        surface(name("indicator"), ColorRole::OnSurface, height / 2.)
                            .with_surface_alpha(0.6),
                        (w - width) / 2.,
                        h - (b + height) / 2.,
                        width,
                        height,
                    ));
                }
            }
        }
    }
    use AppMockupNotch::*;
    let (width, height, offset) = match v.notch {
        None => return,
        PunchHole => (px(w, 0.032), px(w, 0.032), 0.8),
        DynamicIsland => (px(w, 0.31), px(w, 0.09), 0.35),
        Notch => (px(w, 0.52), px(w, 0.075), 0.),
    };
    let mut camera = surface(name("camera"), ColorRole::OnSurface, height / 2.)
        .with_surface_color([0, 0, 0, 255]);
    if v.notch == Notch {
        camera = camera.with_surface_radii(CornerRadii {
            top_left: 0.,
            top_right: 0.,
            bottom_left: height * 0.6,
            bottom_right: height * 0.6,
        });
    }
    items.push(at(camera, (w - width) / 2., offset * height, width, height));
}
