use kurbo::{Affine, Point, Rect, Shape};
use std::sync::Arc;
use vello_common::{
    peniko::ImageAlphaType,
    pixmap::{PixelMetadata, Pixmap},
};

use crate::{Font, Glyph, Path, RenderError, Shader, TextDirection, TextStyle};

/// Unpremultiplied sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    #[cfg(not(any(
        feature = "vello-reference",
        all(feature = "native-skia", not(target_arch = "wasm32"))
    )))]
    rgba: [u8; 4],
    #[cfg(any(
        feature = "vello-reference",
        all(feature = "native-skia", not(target_arch = "wasm32"))
    ))]
    rgba_bits: [u32; 4],
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            #[cfg(not(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            )))]
            rgba: [r, g, b, a],
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            rgba_bits: [
                (r as f32 / 255.0).to_bits(),
                (g as f32 / 255.0).to_bits(),
                (b as f32 / 255.0).to_bits(),
                (a as f32 / 255.0).to_bits(),
            ],
        }
    }
    pub const fn to_rgba8(self) -> [u8; 4] {
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            const fn component(v: u32) -> u8 {
                (f32::from_bits(v) as f64 * 255.0 + 0.5) as u8
            }
            let [r, g, b, a] = self.rgba_bits;
            [component(r), component(g), component(b), component(a)]
        }
        #[cfg(not(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )))]
        {
            self.rgba
        }
    }
    pub fn with_alpha(mut self, alpha: f32) -> Self {
        let alpha = alpha.max(0.0).min(1.0);
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            self.rgba_bits[3] = alpha.to_bits();
        }
        #[cfg(not(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )))]
        {
            self.rgba[3] = (alpha * 255.0).round() as u8;
        }
        self
    }

    /// Opacity in the color's stored precision, without an RGBA8 round trip.
    pub fn alpha(self) -> f32 {
        self.srgba()[3]
    }

    pub(crate) fn srgba(self) -> [f32; 4] {
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            self.rgba_bits.map(f32::from_bits)
        }
        #[cfg(not(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )))]
        {
            self.rgba.map(|v| f32::from(v) / 255.0)
        }
    }

    /// For byte-based paints resolve the layer before antialiasing on a known
    /// opaque surface. Floating-point paints keep coverage and alpha separate.
    pub fn layer_on_opaque(self, surface: Self) -> Self {
        if cfg!(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )) {
            self
        } else {
            self.over(surface)
        }
    }

    /// Resolve an unquantized state opacity before reducing to a byte paint.
    /// Floating-point renderers can composite directly on the destination.
    pub fn with_alpha_over(self, opacity: f32, surface: Self) -> Self {
        let [r, g, b, _] = self.srgba();
        Self::from_srgba(Self::resolve_layer(
            [r, g, b, opacity.clamp(0.0, 1.0)],
            surface,
        ))
    }

    /// Preserve interpolated channels through the final blend. On a floating
    /// point canvas the rasterizer can apply coverage to the original layer.
    pub fn resolve_layer(foreground: [f32; 4], surface: Self) -> [f32; 4] {
        if cfg!(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )) || surface.alpha() != 1.0
        {
            return foreground;
        }
        let background = surface.srgba();
        let alpha = foreground[3];
        let channel = |i: usize| background[i] + (foreground[i] - background[i]) * alpha;
        [channel(0), channel(1), channel(2), 1.0]
    }

    /// Composite two colors before painting a shape once.
    pub fn over(self, background: Self) -> Self {
        let foreground = self.srgba().map(f64::from);
        let background = background.srgba().map(f64::from);
        let back_alpha = background[3] * (1.0 - foreground[3]);
        let alpha = foreground[3] + back_alpha;
        if alpha == 0.0 {
            return Self::rgba(0, 0, 0, 0);
        }
        let channel =
            |i| ((foreground[i] * foreground[3] + background[i] * back_alpha) / alpha) as f32;
        Self::from_srgba([channel(0), channel(1), channel(2), alpha as f32])
    }

    /// Straight sRGB channels in 0..=1. Keep the original floats in reference builds
    /// until the fill is blended with the antialiased edge coverage.
    pub fn from_srgba(rgba: [f32; 4]) -> Self {
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            Self {
                rgba_bits: rgba.map(f32::to_bits),
            }
        }
        #[cfg(not(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        )))]
        {
            Self {
                rgba: rgba.map(|v| (v * 255.0).round() as u8),
            }
        }
    }
    /// Straight-channel interpolation for animated paints. Do not round the
    /// intermediate hover layer before applying the pressed state.
    pub fn lerp_srgba(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0., 1.);
        let lo = self.srgba();
        let hi = other.srgba();
        Self::from_srgba(std::array::from_fn(|i| lo[i] + (hi[i] - lo[i]) * t))
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let from = self.to_rgba8();
        let to = other.to_rgba8();
        let mut result = [0; 4];
        for (index, channel) in result.iter_mut().enumerate() {
            let from = from[index] as f32;
            let to = to[index] as f32;
            *channel = (from + (to - from) * t).round() as u8;
        }
        let [r, g, b, a] = result;
        Self::rgba(r, g, b, a)
    }
    pub(crate) fn peniko(self) -> vello_common::peniko::Color {
        #[cfg(feature = "vello-reference")]
        let channels = self.srgba();
        #[cfg(not(feature = "vello-reference"))]
        let channels = self.to_rgba8().map(|v| f32::from(v) / 255.0);
        vello_common::peniko::Color::new(channels)
    }
}

/// A shared immutable image created from straight RGBA8 pixels.
#[derive(Clone, Debug)]
pub struct Image {
    pub(crate) pixmap: Arc<Pixmap>,
    #[cfg(any(
        feature = "vello-reference",
        all(feature = "native-skia", not(target_arch = "wasm32"))
    ))]
    pub(crate) fragments: Option<Arc<[[f32; 4]]>>,
}

impl Image {
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, RenderError> {
        Self::from_rgba_slice(width, height, &rgba)
    }

    pub fn from_rgba_slice(width: u32, height: u32, rgba: &[u8]) -> Result<Self, RenderError> {
        let (width, height) = crate::cpu::dimensions(width, height)?;
        if rgba.len() != usize::from(width) * usize::from(height) * 4 {
            return Err(RenderError::InvalidImage);
        }
        // Vello casts this allocation to RGBA pixels and requires 4-byte capacity.
        let mut data = Vec::with_capacity(rgba.len());
        data.extend_from_slice(rgba);
        let pixmap = Pixmap::from_parts(
            data,
            width,
            height,
            PixelMetadata::new(ImageAlphaType::Alpha, true),
        );
        Ok(Self::from_pixmap(pixmap))
    }

    pub(crate) fn from_pixmap(pixmap: Pixmap) -> Self {
        Self {
            pixmap: Arc::new(pixmap),
            #[cfg(any(
                feature = "vello-reference",
                all(feature = "native-skia", not(target_arch = "wasm32"))
            ))]
            fragments: None,
        }
    }

    /// Keep premultiplied shader output in floating point through edge
    /// coverage on reference renderers. Byte backends use straight RGBA8.
    pub fn from_fragments(
        width: u32,
        height: u32,
        pixels: Vec<[f32; 4]>,
    ) -> Result<Self, RenderError> {
        let mut rgba = Vec::with_capacity(pixels.len() * 4);
        for pixel in &pixels {
            let a = pixel[3];
            for channel in &pixel[..3] {
                let v = if a > 0. { *channel / a } else { 0. };
                rgba.push((v * 255.).round() as u8);
            }
            rgba.push((a * 255.).round() as u8);
        }
        #[allow(unused_mut)]
        let mut image = Self::from_rgba(width, height, rgba)?;
        #[cfg(any(
            feature = "vello-reference",
            all(feature = "native-skia", not(target_arch = "wasm32"))
        ))]
        {
            image.fragments = Some(pixels.into());
        }
        Ok(image)
    }
    pub fn width(&self) -> u32 {
        self.pixmap.width().into()
    }
    pub fn height(&self) -> u32 {
        self.pixmap.height().into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StrokeStyle {
    Default,
    Square,
    RoundCaps,
    Rounded,
}

impl StrokeStyle {
    pub(crate) const fn round_caps(self) -> bool {
        matches!(self, Self::RoundCaps | Self::Rounded)
    }

    pub(crate) const fn square_caps(self) -> bool {
        matches!(self, Self::Square)
    }

    pub(crate) const fn round_joins(self) -> bool {
        matches!(self, Self::Rounded)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientBlend {
    Backdrop,
    SourceOver,
    AlphaMask,
}

#[derive(Clone, Debug)]
pub(crate) enum Command {
    Fill(Path, Color),
    Stroke(Path, Color, f64, StrokeStyle),
    LinearGradient(Path, Point, Point, Vec<(f32, Color)>, GradientBlend),
    FragmentShader(Rect, Shader),
    Text {
        origin: Point,
        value: String,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        color: Color,
        platform_leading: Option<PlatformLeading>,
    },
    Glyphs {
        font: Font,
        size: f32,
        glyphs: Vec<Glyph>,
        color: Color,
    },
    Image(Image, Rect),
    Shadow(Rect, [f32; 4], f32, Color),
    BackdropBlur {
        bounds: Rect,
        sigma: f32,
        tint: Color,
    },
    PhysicalShadow(
        Path,
        f32,
        Color,
        #[cfg_attr(
            not(all(feature = "native-skia", not(target_arch = "wasm32"))),
            allow(dead_code)
        )]
        bool,
    ),
    PushClip(Rect, bool),
    PushClipPath(Path, bool),
    PopClip,
    PushTransform(Affine),
    PopTransform,
    PushOpacity(f32, Option<Rect>),
    PushImageBlur(f32, f32),
    PopOpacity,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PlatformLeading {
    Even,
    Proportional,
}

/// Commands are retained in drawing order, with coordinates in logical pixels.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub(crate) commands: Vec<Command>,
    pub(crate) windows_ui_fonts: bool,
}

impl Scene {
    /// Number of recorded drawing commands. Diagnostic callers use this to
    /// attribute retained-scene eligibility without accessing the command list.
    pub fn command_count(&self) -> usize {
        self.commands.len()
    }

    /// Make the initial Material viewport fill transparent for a composited window.
    #[cfg(windows)]
    pub fn clear_window_underlay(&mut self) {
        if let Some(Command::Fill(_, color)) = self.commands.first_mut() {
            *color = Color::rgba(0, 0, 0, 0);
        }
    }

    /// Match FlutterDesign's Windows desktop font stack for this frame.
    pub fn with_windows_ui_fonts(mut self) -> Self {
        self.windows_ui_fonts = true;
        self
    }

    /// Paint a procedural shader in a rectangle, respecting the current
    /// transform, clip, and opacity. Coordinates supplied to the shader are
    /// relative to the rectangle's top-left corner.
    pub fn fill_fragment_shader(&mut self, bounds: Rect, shader: Shader) {
        if bounds.width() > 0.0 && bounds.height() > 0.0 {
            self.commands.push(Command::FragmentShader(bounds, shader));
        }
    }
    pub fn fill_rect(&mut self, rect: Rect, radius: f64, color: Color) {
        if cfg!(all(windows, feature = "native-skia")) && radius > 0.0 {
            self.fill_rounded_rect(rect, radius, color);
        } else if radius == 0.0 && !cfg!(all(feature = "native-skia", not(target_arch = "wasm32"))) {
            self.fill_path(rect.abs().to_path(0.1), color);
        } else {
            self.fill_path(rect.to_rounded_rect(radius.max(0.0)).to_path(0.1), color);
        }
    }

    /// The first fill alone must cover the requested rectangle. Callers
    /// still have to account for the commands painted over that fill.
    pub(crate) fn opaque_base(&self, bounds: Rect) -> Option<(Color, &[Command])> {
        use kurbo::PathEl::{ClosePath, LineTo, MoveTo};
        if cfg!(all(feature = "native-skia", not(target_arch = "wasm32"))) {
            return None;
        }
        let (first, rest) = self.commands.split_first()?;
        let Command::Fill(path, color) = first else {
            return None;
        };
        let [MoveTo(a), LineTo(b), LineTo(c), LineTo(d), ClosePath] = path.as_bez_path().elements()
        else {
            return None;
        };
        if color.alpha() != 1.0
            || a.y != b.y
            || b.x != c.x
            || c.y != d.y
            || d.x != a.x
            || !Rect::from_points(*a, *c).contains_rect(bounds)
        {
            return None;
        }
        Some((*color, rest))
    }

    /// Identify an unobstructed solid canvas behind a state layer. Never
    /// assume a theme surface when the scene contains an unknown backdrop.
    pub fn solid_background(&self, bounds: Rect) -> Option<Color> {
        let (color, rest) = self.opaque_base(bounds)?;
        for command in rest {
            match command {
                Command::Fill(path, _) if !bounds.overlaps(path.as_bez_path().control_box()) => {}
                Command::Glyphs {
                    font, size, glyphs, ..
                } => {
                    let ink = font.ink_bounds(*size)?;
                    if glyphs
                        .iter()
                        .any(|g| bounds.overlaps(ink + kurbo::Vec2::new(g.x.into(), g.y.into())))
                    {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        Some(color)
    }
    pub fn stroke_rect(&mut self, rect: Rect, radius: f64, color: Color, width: f64) {
        if cfg!(all(windows, feature = "native-skia")) && radius > 0.0 {
            self.stroke_rounded_rect(rect, radius, color, width);
            return;
        }
        self.stroke_path(
            rect.to_rounded_rect(radius.max(0.0)).to_path(0.1),
            color,
            width,
        );
    }

    /// Fill a rounded rectangle, preserving its primitive for capable backends.
    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: f64, color: Color) {
        self.fill_path(Path::rounded_rect(rect, radius), color);
    }

    /// Fill the band inside the outer rounded rectangle's perimeter.
    pub fn fill_rounded_rect_border(&mut self, rect: Rect, radius: f64, width: f64, color: Color) {
        if width > 0.0 {
            self.fill_path(Path::rounded_rect_border(rect, radius, width), color);
        }
    }

    /// Stroke a rounded rectangle, preserving its primitive for capable backends.
    pub fn stroke_rounded_rect(&mut self, rect: Rect, radius: f64, color: Color, width: f64) {
        self.stroke_path(Path::rounded_rect(rect, radius), color, width);
    }

    /// Fill a circle, preserving its primitive for capable backends.
    pub fn fill_circle(&mut self, center: Point, radius: f64, color: Color) {
        if radius > 0.0 {
            self.fill_path(Path::circle(center, radius), color);
        }
    }
    /// Stroke a circle, preserving its primitive for capable backends.
    pub fn stroke_circle(&mut self, center: Point, radius: f64, color: Color, width: f64) {
        if radius > 0.0 {
            self.stroke_path(Path::circle(center, radius), color, width);
        }
    }

    pub fn fill_path(&mut self, path: impl Into<Path>, color: Color) {
        self.commands.push(Command::Fill(path.into(), color));
    }
    pub fn stroke_path(&mut self, path: impl Into<Path>, color: Color, width: f64) {
        self.commands.push(Command::Stroke(
            path.into(),
            color,
            width,
            StrokeStyle::Default,
        ));
    }
    /// Extend the path by half a stroke width at each endpoint.
    pub fn stroke_path_square(&mut self, path: impl Into<Path>, color: Color, width: f64) {
        self.commands.push(Command::Stroke(
            path.into(),
            color,
            width,
            StrokeStyle::Square,
        ));
    }

    /// Stroke an open path with round endpoints and the backend's usual joins.
    pub fn stroke_path_round(&mut self, path: impl Into<Path>, color: Color, width: f64) {
        self.commands.push(Command::Stroke(
            path.into(),
            color,
            width,
            StrokeStyle::RoundCaps,
        ));
    }

    /// Stroke a path with both round endpoints and round joins.
    pub fn stroke_path_rounded(&mut self, path: impl Into<Path>, color: Color, width: f64) {
        self.commands.push(Command::Stroke(
            path.into(),
            color,
            width,
            StrokeStyle::Rounded,
        ));
    }
    pub fn fill_linear_gradient(
        &mut self,
        path: impl Into<Path>,
        start: Point,
        end: Point,
        stops: &[(f32, Color)],
    ) {
        self.commands.push(Command::LinearGradient(
            path.into(),
            start,
            end,
            stops.to_vec(),
            GradientBlend::SourceOver,
        ));
    }
    /// Paint the tint in the blur layer. The parent clip is applied
    /// once when the filtered layer is restored.
    pub fn backdrop_gradient(
        &mut self,
        bounds: Rect,
        sigma: f32,
        path: Path,
        start: Point,
        end: Point,
        stops: &[(f32, Color)],
    ) {
        self.backdrop_blur(bounds, sigma, Color::rgba(0, 0, 0, 0));
        self.commands.push(Command::LinearGradient(
            path,
            start,
            end,
            stops.to_vec(),
            GradientBlend::Backdrop,
        ));
    }

    /// Fade the current layer inside `bounds`, from opaque at `start` to
    /// transparent at `end`. The points are relative to the bounds' origin.
    /// Isolate content first to leave its background untouched.
    pub fn fade_linear(&mut self, bounds: Rect, start: Point, end: Point) {
        let white = Color::rgb(255, 255, 255);
        self.push_transform(Affine::translate(bounds.origin().to_vec2()));
        self.commands.push(Command::LinearGradient(
            Path::rounded_rect(bounds.size().to_rect(), 0.0),
            start,
            end,
            vec![(0.0, white), (1.0, white.with_alpha(0.0))],
            GradientBlend::AlphaMask,
        ));
        self.pop_transform();
    }
    /// Draw text at the upper-left of its layout box.
    pub fn text(&mut self, origin: Point, text: &str, size: f32, color: Color) {
        self.styled_text(origin, text, TextStyle::new(size), color);
    }
    pub fn styled_text(&mut self, origin: Point, text: &str, style: TextStyle, color: Color) {
        self.styled_text_in_direction(origin, text, style, None, TextDirection::Auto, color);
    }
    /// Draw a styled paragraph with line breaking at the supplied width.
    pub fn styled_paragraph(
        &mut self,
        origin: Point,
        text: &str,
        style: TextStyle,
        width: f32,
        color: Color,
    ) {
        self.styled_text_in_direction(origin, text, style, Some(width), TextDirection::Auto, color);
    }
    /// Lay out text from the paragraph's leading edge. Width constrains wrapping and alignment.
    pub fn styled_text_in_direction(
        &mut self,
        origin: Point,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        color: Color,
    ) {
        self.commands.push(Command::Text {
            origin,
            value: text.to_owned(),
            style,
            width,
            direction,
            color,
            platform_leading: None,
        });
    }
    /// Lay out text using platform font metrics and even leading where supported.
    /// Backends without platform line metrics retain their normal text rendering.
    pub fn styled_text_in_direction_with_platform_even_leading(
        &mut self,
        origin: Point,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        color: Color,
    ) {
        self.commands.push(Command::Text {
            origin,
            value: text.to_owned(),
            style,
            width,
            direction,
            color,
            platform_leading: Some(PlatformLeading::Even),
        });
    }

    /// Draw text with leading apportioned to the platform font's ascent and descent.
    /// Backends without platform line metrics retain their normal text rendering.
    pub fn styled_text_with_platform_proportional_leading(
        &mut self,
        origin: Point,
        text: &str,
        style: TextStyle,
        color: Color,
    ) {
        self.commands.push(Command::Text {
            origin,
            value: text.to_owned(),
            style,
            width: None,
            direction: TextDirection::Auto,
            color,
            platform_leading: Some(PlatformLeading::Proportional),
        });
    }
    pub fn paragraph(&mut self, origin: Point, text: &str, size: f32, width: f32, color: Color) {
        self.styled_paragraph(origin, text, TextStyle::new(size), width, color);
    }
    /// Draw positioned glyphs using their font-specific IDs and baseline coordinates.
    pub fn glyphs(&mut self, font: &Font, size: f32, glyphs: &[Glyph], color: Color) {
        self.commands.push(Command::Glyphs {
            font: font.clone(),
            size,
            glyphs: glyphs.to_vec(),
            color,
        });
    }
    /// Draw a single glyph at its baseline position.
    pub fn glyph(&mut self, font: &Font, id: u32, baseline: Point, size: f32, color: Color) {
        self.glyphs(
            font,
            size,
            &[Glyph {
                id,
                x: baseline.x as f32,
                y: baseline.y as f32,
            }],
            color,
        );
    }
    pub fn draw_image(&mut self, image: Image, destination: Rect) {
        self.commands.push(Command::Image(image, destination));
    }
    /// Draw a Gaussian blurred rounded rectangle in logical pixels.
    pub fn shadow(&mut self, rect: Rect, radius: f32, std_dev: f32, color: Color) {
        self.shadow_corners(rect, [radius; 4], std_dev, color);
    }
    /// Clockwise corner radii starting at the upper left.
    pub fn shadow_corners(&mut self, rect: Rect, radii: [f32; 4], sigma: f32, color: Color) {
        self.commands
            .push(Command::Shadow(rect, radii, sigma, color));
    }
    /// Blurs the pixels already painted in the current compositing layer.
    /// The result and tint are composited within the bounds and current clip.
    /// Sigma is measured in logical pixels, with mirror sampling at the edge.
    pub fn backdrop_blur(&mut self, bounds: Rect, sigma: f32, tint: Color) {
        self.commands.push(Command::BackdropBlur {
            bounds,
            sigma,
            tint,
        });
    }
    /// Draw a physical path shadow. Non-native backends use a Gaussian approximation.
    pub fn physical_shadow(
        &mut self,
        path: impl Into<Path>,
        elevation: f32,
        color: Color,
        transparent_occluder: bool,
    ) {
        self.commands.push(Command::PhysicalShadow(
            path.into(),
            elevation,
            color,
            transparent_occluder,
        ));
    }
    pub fn push_clip(&mut self, rect: Rect) {
        self.commands.push(Command::PushClip(rect, true));
    }
    /// Clip on hard pixel edges. Vello aligns axis-aligned rectangles in
    /// device coordinates and retains coverage clipping when transformed off axis.
    pub fn push_clip_hard(&mut self, rect: Rect) {
        self.commands.push(Command::PushClip(rect, false));
    }
    pub fn push_clip_path(&mut self, path: impl Into<Path>) {
        self.commands.push(Command::PushClipPath(path.into(), true));
    }
    /// Clip a path without antialiased coverage.
    ///
    /// The matching `pop_clip` restores the previous clip. Vello uses its
    /// binary coverage threshold, which can differ from Skia's edge sampling.
    pub fn push_clip_path_hard(&mut self, path: impl Into<Path>) {
        self.commands
            .push(Command::PushClipPath(path.into(), false));
    }
    pub fn pop_clip(&mut self) {
        self.commands.push(Command::PopClip);
    }
    pub fn push_transform(&mut self, transform: Affine) {
        self.commands.push(Command::PushTransform(transform));
    }
    pub fn transform_contents(&mut self, transform: Affine) {
        self.commands.insert(0, Command::PushTransform(transform));
        self.pop_transform();
    }
    /// Place the existing commands on a window background. Move the two
    /// prefix commands in one pass without cloning paths, labels or images.
    pub fn place_on_background(&mut self, viewport: Rect, color: Color, offset: Affine) {
        self.commands.reserve(3);
        self.fill_rect(viewport, 0.0, color);
        self.push_transform(offset);
        self.commands.rotate_right(2);
        self.pop_transform();
    }
    pub fn append(&mut self, scene: &Self) {
        self.commands.extend_from_slice(&scene.commands);
    }
    pub fn pop_transform(&mut self) {
        self.commands.push(Command::PopTransform);
    }
    pub fn push_opacity(&mut self, opacity: f32) {
        self.commands.push(Command::PushOpacity(opacity, None));
    }
    /// Push an isolated group opacity layer with a paint-bounds hint in the
    /// current coordinate space. This hint does not clip layer contents.
    /// A value of 1.0 still creates a layer for compositing purposes.
    pub fn push_opacity_with_bounds(&mut self, opacity: f32, bounds: Rect) {
        self.commands
            .push(Command::PushOpacity(opacity, Some(bounds)));
    }
    /// Filter the following subtree independently of its background.
    /// Like an opacity layer, this scope ends with pop_opacity.
    pub fn push_image_blur(&mut self, sigma: f32, opacity: f32) {
        self.commands.push(Command::PushImageBlur(sigma, opacity));
    }

    pub fn pop_opacity(&mut self) {
        self.commands.push(Command::PopOpacity);
    }
}
