//! Unrounded font metrics for intrinsic sizing and platform line layout.
use super::{
    CpuRenderer, PlatformLeading, TextDirection, TextMetrics, TextStyle, platform_baseline,
};

impl CpuRenderer {
    /// Intrinsic single-line advance for a control whose size is not fixed.
    /// Keep FreeType's full-em precision until Android rounds its bounds.
    pub fn intrinsic_label_width(&mut self, text: &str, style: TextStyle) -> f32 {
        let layout = self.text.shape(text, style, None, TextDirection::Auto);
        let width = layout.width();
        #[cfg(all(target_os = "android", feature = "native-skia"))]
        if let Some(line) = layout.lines().next() {
            use skrifa::{
                FontRef, MetadataProvider,
                instance::{LocationRef, Size},
            };
            let mut advance = f64::from(width);
            for run in line.runs() {
                let em = run.font_size();
                let count = run
                    .clusters()
                    .filter(|cluster| cluster.advance() == em + style.letter_spacing)
                    .count();
                if count == 0 {
                    continue;
                }
                let font = run.font();
                let face = FontRef::from_index(font.data.as_ref(), font.index)
                    .expect("shaped face is valid");
                let units = f64::from(
                    face.metrics(Size::unscaled(), LocationRef::default())
                        .units_per_em,
                );
                // FT_Request_Metrics scales 26.6 ppem by a 16.16 ratio.
                // https://github.com/freetype/freetype/blob/master/src/base/ftobjs.c
                let ppem = (f64::from(em) * 64.0).round();
                let scale = (ppem * 65536.0 / units).round();
                let scaled = (scale * units / 64.0).round() / 65536.0;
                advance += (scaled - f64::from(em)) * count as f64;
            }
            return advance as f32;
        }
        width
    }

    /// Unrounded alphabetic baseline of the actual glyph runs. Paragraph
    /// struts can otherwise hide differences between the input and its hint.
    pub fn measure_even_baseline(&mut self, text: &str, style: TextStyle) -> f32 {
        let layout = self.text.shape(text, style, None, TextDirection::Auto);
        layout
            .lines()
            .next()
            .map_or(0.0, |line| platform_baseline(&line, PlatformLeading::Even))
    }

    /// Measure the same rounded lines that draw_platform_runs paints. Fallback
    /// faces share a baseline, but may contribute opposite edges of the line.
    pub fn measure_even_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
    ) -> (TextMetrics, usize) {
        let layout = self.text.shape(text, style, width, direction);
        let mut metrics = TextMetrics {
            width: layout.width(),
            height: 0.0,
            baseline: 0.0,
        };
        let mut count = 0;
        for line in layout.lines() {
            let height = line.metrics().line_height;
            let (above, below) = line
                .runs()
                .map(|run| {
                    let face = run.font_metrics();
                    let advance = style.line_height.map_or(height, |h| h * run.font_size());
                    let top = (advance + face.ascent - face.descent) * 0.5;
                    (top, advance - top)
                })
                .reduce(|(a, b), (c, d)| (a.max(c), b.max(d)))
                .unwrap_or_else(|| {
                    let top = line.metrics().baseline - line.metrics().block_min_coord;
                    (top, height - top)
                });
            if count == 0 {
                metrics.baseline = above;
            }
            metrics.height += if cfg!(target_os = "android") {
                (above + below).round()
            } else {
                height.round()
            };
            count += 1;
        }
        (metrics, count)
    }
}
