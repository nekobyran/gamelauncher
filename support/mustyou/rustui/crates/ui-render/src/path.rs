use kurbo::{BezPath, PathEl, Point, Rect, Shape};

#[cfg(any(
    feature = "vello-reference",
    all(feature = "native-skia", not(target_arch = "wasm32"))
))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ShapePrimitive {
    RoundedRect {
        rect: Rect,
        radius: f64,
        endpoint_arcs: bool,
        draw_as_path: bool,
    },
    RoundedRectCorners {
        endpoint_arcs: bool,
        rect: Rect,
        radii: [f64; 4],
        draw_as_path: bool,
    },
    RoundedRectBorder {
        outer: Rect,
        inner: Rect,
        outer_radius: f64,
        inner_radius: f64,
    },
    Circle {
        center: Point,
        radius: f64,
    },
    PieSlice {
        center: Point,
        radius: f64,
        start: f64,
        sweep: f64,
    },
    Arc {
        center: Point,
        radius: f64,
        start: f64,
        sweep: f64,
    },
    #[cfg(feature = "vello-reference")]
    RoundSuperellipse,
    AttachedCard {
        rect: Rect,
        connection_radius: f64,
        bottom_radius: f64,
        connect_left: bool,
        connect_right: bool,
        recording_origin: Point,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathElement {
    MoveTo(Point),
    LineTo(Point),
    QuadTo(Point, Point),
    CurveTo(Point, Point, Point),
    ConicTo {
        control: Point,
        to: Point,
        weight: f64,
    },
    ClosePath,
}

impl From<PathEl> for PathElement {
    fn from(value: PathEl) -> Self {
        match value {
            PathEl::MoveTo(point) => Self::MoveTo(point),
            PathEl::LineTo(point) => Self::LineTo(point),
            PathEl::QuadTo(control, to) => Self::QuadTo(control, to),
            PathEl::CurveTo(first, second, to) => Self::CurveTo(first, second, to),
            PathEl::ClosePath => Self::ClosePath,
        }
    }
}

/// A drawing path with optional rational quadratic segments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    bezier: BezPath,
    conics: Vec<(usize, PathElement)>,
    #[cfg(any(
        feature = "vello-reference",
        all(feature = "native-skia", not(target_arch = "wasm32"))
    ))]
    primitive: Option<ShapePrimitive>,
}

impl Path {
    pub fn new() -> Self {
        Self::default()
    }

    /// The body and enabled concave connections of an attached surface.
    /// The connections extend outside the body along its upper edge.
    pub fn attached_card(
        rect: Rect,
        connection_radius: f64,
        bottom_radius: f64,
        connect_left: bool,
        connect_right: bool,
    ) -> Self {
        let connection = connection_radius
            .max(0.0)
            .min(rect.height())
            .min(rect.width() / 2.0);
        let left = if connect_left { connection } else { 0.0 };
        let right = if connect_right { connection } else { 0.0 };
        let bottom = bottom_radius
            .max(0.0)
            .min(rect.width() / 2.0)
            .min(rect.height() / 2.0);
        // The two tangent cubics follow FlutterDesign's AppAttachedCardShape.
        const MID: f64 = 0.292_893_218_813_452_4;
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        let mut path = Self::new();
        path.move_to((rect.x0 - left, rect.y0));
        path.line_to((rect.x1 + right, rect.y0));
        if right > 0.0 {
            path.curve_to(
                (rect.x1 + right * 0.8, rect.y0),
                (rect.x1 + right * MID * 2.0, rect.y0),
                (rect.x1 + right * MID, rect.y0 + right * MID),
            );
            path.curve_to(
                (rect.x1, rect.y0 + right * MID * 2.0),
                (rect.x1, rect.y0 + right * 0.8),
                (rect.x1, rect.y0 + right),
            );
        }
        path.line_to((rect.x1, rect.y1 - bottom));
        path.conic_to((rect.x1, rect.y1), (rect.x1 - bottom, rect.y1), weight);
        path.line_to((rect.x0 + bottom, rect.y1));
        path.conic_to((rect.x0, rect.y1), (rect.x0, rect.y1 - bottom), weight);
        path.line_to((rect.x0, rect.y0 + left));
        if left > 0.0 {
            path.curve_to(
                (rect.x0, rect.y0 + left * 0.8),
                (rect.x0, rect.y0 + left * MID * 2.0),
                (rect.x0 - left * MID, rect.y0 + left * MID),
            );
            path.curve_to(
                (rect.x0 - left * MID * 2.0, rect.y0),
                (rect.x0 - left * 0.8, rect.y0),
                (rect.x0 - left, rect.y0),
            );
        }
        path.close_path();
        path
    }

    /// An attached card with an optional native path-recording origin.
    /// Its geometric path remains in the supplied coordinate space.
    pub fn attached_card_with_recording_origin(
        rect: Rect,
        connection_radius: f64,
        bottom_radius: f64,
        connect_left: bool,
        connect_right: bool,
        recording_origin: Option<Point>,
    ) -> Self {
        #[allow(unused_mut)]
        let mut path = Self::attached_card(
            rect,
            connection_radius,
            bottom_radius,
            connect_left,
            connect_right,
        );
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        if recording_origin.is_some() || cfg!(feature = "vello-reference") {
            // A path recorded directly in scene coordinates needs no
            // offset, but still needs its concave contour classification.
            let recording_origin = recording_origin.unwrap_or(Point::ORIGIN);
            path.primitive = Some(ShapePrimitive::AttachedCard {
                rect,
                connection_radius,
                bottom_radius,
                connect_left,
                connect_right,
                recording_origin,
            });
        }
        #[cfg(not(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )))]
        let _ = recording_origin;
        path
    }

    /// Preserve the convex contour classification for a closed round
    /// superellipse traced with weighted conics and tangent cubic arcs.
    pub fn mark_round_superellipse(&mut self) {
        #[cfg(feature = "vello-reference")]
        {
            self.primitive = Some(ShapePrimitive::RoundSuperellipse);
        }
    }

    /// Clockwise sector in radians measured from the positive x axis.
    /// A full turn has no radial seam when stroked.
    pub fn pie_slice(center: Point, radius: f64, start: f64, sweep: f64) -> Self {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let mut path = Self::new();
        if radius <= 0. || sweep.abs() < 1e-9 {
            return path;
        }
        let full = sweep.abs() >= TAU - 1e-9;
        let sweep = if full { TAU.copysign(sweep) } else { sweep };
        let at = |a: f64, r: f64| Point::new(center.x + r * a.cos(), center.y + r * a.sin());
        if full {
            path.move_to(at(start, radius));
        } else {
            path.move_to(center);
            path.line_to(at(start, radius));
        }
        for i in 0..(sweep.abs() / FRAC_PI_2).ceil() as usize {
            let covered = i as f64 * FRAC_PI_2;
            let from = start + covered.copysign(sweep);
            let delta = (sweep.abs() - covered).min(FRAC_PI_2).copysign(sweep);
            let w = (delta * 0.5).cos();
            path.conic_to(
                at(from + delta * 0.5, radius / w),
                at(from + delta, radius),
                w,
            );
        }
        path.close_path();
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            path.primitive = Some(ShapePrimitive::PieSlice {
                center,
                radius,
                start,
                sweep,
            });
        }
        path
    }

    fn clear_primitive(&mut self) {
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            self.primitive = None;
        }
    }

    pub fn move_to(&mut self, point: impl Into<Point>) {
        self.clear_primitive();
        self.bezier.move_to(point);
    }

    pub fn line_to(&mut self, point: impl Into<Point>) {
        self.clear_primitive();
        self.bezier.line_to(point);
    }

    pub fn quad_to(&mut self, control: impl Into<Point>, to: impl Into<Point>) {
        self.clear_primitive();
        self.bezier.quad_to(control.into(), to.into());
    }

    pub fn curve_to(
        &mut self,
        first: impl Into<Point>,
        second: impl Into<Point>,
        to: impl Into<Point>,
    ) {
        self.clear_primitive();
        self.bezier.curve_to(first.into(), second.into(), to.into());
    }

    /// Append a rational quadratic to the active subpath.
    ///
    /// Backends without conics receive a cubic with the same endpoints,
    /// tangent directions and midpoint.
    pub fn conic_to(&mut self, control: impl Into<Point>, to: impl Into<Point>, weight: f64) {
        assert!(weight.is_finite() && weight > 0.0, "invalid conic weight");
        self.clear_primitive();
        let from = self
            .bezier
            .current_position()
            .expect("conic requires an active subpath");
        let control = control.into();
        let to = to.into();
        let factor = (4.0 / 3.0) * (weight / (1.0 + weight));
        self.conics.push((
            self.bezier.elements().len(),
            PathElement::ConicTo {
                control,
                to,
                weight,
            },
        ));
        self.bezier.curve_to(
            from + (control - from) * factor,
            to + (control - to) * factor,
            to,
        );
    }

    pub fn close_path(&mut self) {
        self.clear_primitive();
        self.bezier.close_path();
    }

    /// A rounded rectangle that retains its native shape for capable backends.
    pub fn rounded_rect(rect: Rect, radius: f64) -> Self {
        Self::rounded_rect_with_mode(rect, radius, false)
    }

    /// A rounded rectangle for painting with the backend's path operation.
    pub fn rounded_rect_outline(rect: Rect, radius: f64) -> Self {
        Self::rounded_rect_with_mode(rect, radius, true)
    }

    /// Preserve endpoint-defined quarter arcs used by Flutter ShapeBorder paths.
    pub fn rounded_rect_arcs(rect: Rect, radius: f64) -> Self {
        let radius = radius.max(0.).min(rect.width().min(rect.height()) * 0.5);
        let path = Self::rounded_rect_corners_outline(rect, [radius; 4]);
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        let path = Self {
            primitive: Some(ShapePrimitive::RoundedRect {
                rect,
                radius,
                endpoint_arcs: true,
                draw_as_path: true,
            }),
            ..path
        };
        path
    }

    /// A rounded rectangle with nonnegative, fitting radii in order
    /// from the top left clockwise.
    pub fn rounded_rect_corners(rect: Rect, radii: [f64; 4]) -> Self {
        Self::rounded_rect_corners_with_mode(rect, radii, false)
    }

    /// The same shape recorded as an outline for path-based drawing.
    pub fn rounded_rect_corners_outline(rect: Rect, radii: [f64; 4]) -> Self {
        Self::rounded_rect_corners_with_mode(rect, radii, true)
    }

    /// Clockwise endpoint arcs with independent ShapeBorder corner radii.
    pub fn rounded_corner_arcs(rect: Rect, radii: [f64; 4]) -> Self {
        let path = Self::rounded_rect_corners_outline(rect, radii);
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        let path = Self {
            primitive: Some(ShapePrimitive::RoundedRectCorners {
                rect,
                radii,
                endpoint_arcs: true,
                draw_as_path: true,
            }),
            ..path
        };
        path
    }

    fn rounded_rect_corners_with_mode(rect: Rect, radii: [f64; 4], _draw_as_path: bool) -> Self {
        let Rect { x0, y0, x1, y1 } = rect;
        let [tl, tr, br, bl] = radii;
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        let mut path = Self::new();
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
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            path.primitive = Some(ShapePrimitive::RoundedRectCorners {
                rect,
                radii,
                endpoint_arcs: false,
                draw_as_path: _draw_as_path,
            });
        }
        path
    }

    fn rounded_rect_with_mode(rect: Rect, radius: f64, _draw_as_path: bool) -> Self {
        let rounded = rect.to_rounded_rect(radius.max(0.0));
        Self {
            bezier: rounded.to_path(0.1),
            conics: Vec::new(),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            primitive: Some(ShapePrimitive::RoundedRect {
                rect: rounded.rect(),
                radius: rounded.radii().top_left,
                endpoint_arcs: false,
                draw_as_path: _draw_as_path,
            }),
        }
    }

    pub(crate) fn rounded_rect_border(rect: Rect, radius: f64, width: f64) -> Self {
        let outer = rect.to_rounded_rect(radius.max(0.0));
        // Flutter passes the deflated RRect to drawDRRect. Skia sorts its
        // edges even when the two inside strokes overlap during collapse.
        let inner = rect.inset(-width).abs();
        if inner.width() <= 0.0
            || inner.height() <= 0.0
            || inner.width() > rect.width()
            || inner.height() > rect.height()
        {
            return Self::rounded_rect(rect, radius);
        }
        let inner = inner.to_rounded_rect((radius - width).max(0.0));
        let mut bezier = outer.to_path(0.1);
        bezier.extend(inner.to_path(0.1).reverse_subpaths());
        Self {
            bezier,
            conics: Vec::new(),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            primitive: Some(ShapePrimitive::RoundedRectBorder {
                outer: outer.rect(),
                inner: inner.rect(),
                outer_radius: outer.radii().top_left,
                inner_radius: inner.radii().top_left,
            }),
        }
    }

    /// Closed clockwise circle, beginning at the rightmost tangent.
    pub fn circle(center: Point, radius: f64) -> Self {
        const K: f64 = 0.552_284_749_830_793_6;
        let (x, y, r) = (center.x, center.y, radius);
        let mut bezier = BezPath::new();
        bezier.move_to((x + r, y));
        bezier.curve_to((x + r, y + K * r), (x + K * r, y + r), (x, y + r));
        bezier.curve_to((x - K * r, y + r), (x - r, y + K * r), (x - r, y));
        bezier.curve_to((x - r, y - K * r), (x - K * r, y - r), (x, y - r));
        bezier.curve_to((x + K * r, y - r), (x + r, y - K * r), (x + r, y));
        bezier.close_path();
        Self {
            bezier,
            conics: Vec::new(),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            primitive: Some(ShapePrimitive::Circle { center, radius }),
        }
    }

    /// An open circular arc with angles in radians measured clockwise from the right.
    pub fn circular_arc(center: Point, radius: f64, start: f64, sweep: f64) -> Self {
        let segment_count = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
        let step = sweep / segment_count as f64;
        let tangent = 4.0 / 3.0 * (step / 4.0).tan() * radius;
        let point = |angle: f64| center + kurbo::Vec2::new(angle.cos(), angle.sin()) * radius;
        let mut bezier = BezPath::new();
        bezier.move_to(point(start));
        for i in 0..segment_count {
            let a = start + step * i as f64;
            let b = a + step;
            let from = point(a);
            let to = point(b);
            bezier.curve_to(
                from + kurbo::Vec2::new(-a.sin(), a.cos()) * tangent,
                to + kurbo::Vec2::new(b.sin(), -b.cos()) * tangent,
                to,
            );
        }
        Self {
            bezier,
            conics: Vec::new(),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            primitive: Some(ShapePrimitive::Arc {
                center,
                radius,
                start,
                sweep,
            }),
        }
    }

    #[cfg(any(
        feature = "vello-reference",
        all(feature = "native-skia", not(target_arch = "wasm32"))
    ))]
    pub(crate) fn primitive(&self) -> Option<ShapePrimitive> {
        self.primitive
    }

    pub fn elements(&self) -> impl Iterator<Item = PathElement> + '_ {
        let mut conics = self.conics.iter().peekable();
        self.bezier
            .elements()
            .iter()
            .copied()
            .enumerate()
            .map(move |(index, element)| {
                if conics.peek().is_some_and(|entry| entry.0 == index) {
                    conics.next().expect("next conic exists").1
                } else {
                    element.into()
                }
            })
    }

    /// Return the same path using cubic approximations for conics.
    pub fn as_bez_path(&self) -> &BezPath {
        &self.bezier
    }

    pub fn into_bez_path(self) -> BezPath {
        self.bezier
    }
}

impl From<BezPath> for Path {
    fn from(bezier: BezPath) -> Self {
        Self {
            bezier,
            conics: Vec::new(),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            primitive: None,
        }
    }
}
