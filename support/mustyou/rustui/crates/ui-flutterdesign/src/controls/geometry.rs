use ui_render::{BezPath, Color, Point, Rect, Scene, Size, TextStyle};

/// The host's text engine supplies the same shaping metrics used to paint.
pub type TextMeasure<'a> = dyn FnMut(&str, f32) -> Size + 'a;

/// Measures with exactly the font style later passed to `Scene::styled_text`.
pub type StyledTextMeasure<'a> = dyn FnMut(&str, TextStyle) -> Size + 'a;

#[derive(Clone, Copy, Debug, Default)]
pub struct ViewportInsets {
    pub top: f64,
    pub bottom: f64,
    pub view_bottom: f64,
}

pub fn ellipsize(
    text: &str,
    max_width: f64,
    font_size: f32,
    measure: &mut TextMeasure<'_>,
) -> String {
    if measure(text, font_size).width <= max_width {
        return text.to_owned();
    }
    let mut prefix = text.to_owned();
    while !prefix.is_empty() {
        prefix.pop();
        let candidate = format!("{prefix}…");
        if measure(&candidate, font_size).width <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

pub fn ellipsize_styled(
    text: &str,
    max_width: f64,
    style: TextStyle,
    measure: &mut StyledTextMeasure<'_>,
) -> String {
    if measure(text, style).width <= max_width {
        return text.to_owned();
    }
    let mut prefix = text.to_owned();
    while !prefix.is_empty() {
        prefix.pop();
        let candidate = format!("{prefix}…");
        if measure(&candidate, style).width <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

pub fn circle(center: Point, radius: f64) -> BezPath {
    const K: f64 = 0.552_284_749_830_793_6;
    let mut path = BezPath::new();
    let (x, y, r) = (center.x, center.y, radius);
    path.move_to((x + r, y));
    path.curve_to((x + r, y + K * r), (x + K * r, y + r), (x, y + r));
    path.curve_to((x - K * r, y + r), (x - r, y + K * r), (x - r, y));
    path.curve_to((x - r, y - K * r), (x - K * r, y - r), (x, y - r));
    path.curve_to((x + K * r, y - r), (x + r, y - K * r), (x + r, y));
    path.close_path();
    path
}

pub fn rounded_rect(rect: Rect, radius: f64) -> BezPath {
    const K: f64 = 0.552_284_749_830_793_6;
    let r = radius
        .max(0.0)
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0);
    let mut p = BezPath::new();
    p.move_to((rect.x0 + r, rect.y0));
    p.line_to((rect.x1 - r, rect.y0));
    p.curve_to(
        (rect.x1 - r + K * r, rect.y0),
        (rect.x1, rect.y0 + r - K * r),
        (rect.x1, rect.y0 + r),
    );
    p.line_to((rect.x1, rect.y1 - r));
    p.curve_to(
        (rect.x1, rect.y1 - r + K * r),
        (rect.x1 - r + K * r, rect.y1),
        (rect.x1 - r, rect.y1),
    );
    p.line_to((rect.x0 + r, rect.y1));
    p.curve_to(
        (rect.x0 + r - K * r, rect.y1),
        (rect.x0, rect.y1 - r + K * r),
        (rect.x0, rect.y1 - r),
    );
    p.line_to((rect.x0, rect.y0 + r));
    p.curve_to(
        (rect.x0, rect.y0 + r - K * r),
        (rect.x0 + r - K * r, rect.y0),
        (rect.x0 + r, rect.y0),
    );
    p.close_path();
    p
}

pub fn dot(scene: &mut Scene, point: Point, radius: f64, color: Color) {
    if radius > 0.0 {
        scene.fill_path(circle(point, radius), color);
    }
}

pub fn line(scene: &mut Scene, from: Point, to: Point, color: Color, width: f64) {
    let mut path = BezPath::new();
    path.move_to(from);
    path.line_to(to);
    scene.stroke_path_round(path, color, width);
}

/// SkParagraph's start-aligned, uniformly styled ASCII text splits the
/// letter spacing around the line edges. Parley applies it after each cluster.
pub(super) fn start_aligned_letter_spacing(text: &str, style: TextStyle) -> f64 {
    if style.letter_spacing != 0.0 && text.is_ascii() {
        f64::from(style.letter_spacing) / 2.0
    } else {
        0.0
    }
}

pub fn centered_styled_text(
    scene: &mut Scene,
    center: Point,
    value: &str,
    style: TextStyle,
    color: Color,
    measure: &mut StyledTextMeasure<'_>,
) {
    let size = measure(value, style);
    scene.styled_text(
        Point::new(center.x - size.width / 2.0, center.y - size.height / 2.0),
        value,
        style,
        color,
    );
}
