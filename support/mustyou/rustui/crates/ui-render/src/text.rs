use crate::RenderError;
use parley::fontique::{Collection, CollectionOptions, SourceCache};
use parley::{
    Alignment, AlignmentOptions, BaseDirection, FontContext, FontFamily, FontFamilyName,
    FontWeight, GenericFamily, Layout, LayoutContext, LineHeight, StyleProperty,
};
use std::{
    cell::RefCell,
    sync::{Arc, OnceLock},
};
use vello_common::peniko::Blob;

thread_local! {
    // Parley's layout context is reusable scratch; keep one per thread across renderers.
    static LAYOUT_CONTEXT: RefCell<LayoutContext<()>> = RefCell::new(LayoutContext::new());
}

#[cfg(shared_web_text)]
fn shared_faces() -> std::io::Result<&'static [u8]> {
    static DATA: OnceLock<std::io::Result<Vec<u8>>> = OnceLock::new();
    let len = include!(concat!(env!("OUT_DIR"), "/roboto.len"));
    DATA.get_or_init(|| {
        let mut block = crate::web_dictionary::read(5, len)?;
        restore_faces(&mut block);
        Ok(block)
    })
    .as_ref()
    .map(Vec::as_slice)
    .map_err(std::io::Error::other)
}

#[cfg(any(shared_web_text, combined_web_fonts))]
fn restore_faces(data: &mut [u8]) {
    for byte in data {
        *byte = !*byte;
    }
}

#[cfg(combined_web_fonts)]
fn web_faces() -> &'static [u8] {
    const LEN: usize = include!(concat!(env!("OUT_DIR"), "/roboto.len"));
    static mut BLOCK: [u8; LEN] = *include_bytes!(concat!(env!("OUT_DIR"), "/roboto"));
    static READY: std::sync::Once = std::sync::Once::new();
    // SAFETY: BLOCK is private to this function. Only the non-reentrant
    // Once initializer writes it. Every shared borrow follows successful
    // completion of that initializer, so no mutable borrow can overlap it.
    READY.call_once(|| unsafe { restore_faces(&mut *(&raw mut BLOCK)) });
    unsafe { &*(&raw const BLOCK) }
}

/// Resolve the native font block before opening a bundled desktop window.
/// Standalone applications carry their own faces and require no files.
pub fn prepare_bundled_fonts() -> std::io::Result<()> {
    #[cfg(shared_web_text)]
    shared_faces()?;
    Ok(())
}

#[cfg(any(shared_web_text, combined_web_fonts))]
pub(crate) fn bundled_faces() -> [&'static [u8]; 3] {
    #[cfg(shared_web_text)]
    let block = shared_faces().expect("missing native font block in bundled WebAssembly");
    #[cfg(combined_web_fonts)]
    let block = web_faces();
    let [regular, medium, bold]: [usize; 3] = include!(concat!(env!("OUT_DIR"), "/face_sizes.rs"));
    let (first, rest) = block.split_at(regular);
    let (second, third) = rest.split_at(medium);
    debug_assert_eq!(third.len(), bold);
    [first, second, third]
}

fn shared_font_context() -> &'static FontContext {
    static FONTS: OnceLock<FontContext> = OnceLock::new();
    FONTS.get_or_init(|| {
        // Collection clones share system discovery and these bundled faces. Each engine
        // clones this base so its own register_font calls stay isolated and ordered.
        let mut collection = Collection::new(CollectionOptions::default());
        #[cfg(any(shared_web_text, combined_web_fonts))]
        let faces = bundled_faces();
        #[cfg(any(
            all(packed_text, not(shared_web_text)),
            all(web_text_assets, feature = "web-dom-metrics")
        ))]
        let faces = [
            include_bytes!(concat!(env!("OUT_DIR"), "/Roboto-Regular.ttf")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/Roboto-Medium.ttf")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/Roboto-Bold.ttf")).as_slice(),
        ];
        #[cfg(not(any(
            packed_text,
            combined_web_fonts,
            all(web_text_assets, feature = "web-dom-metrics")
        )))]
        let faces = [
            include_bytes!("../assets/Roboto-Regular.ttf").as_slice(),
            include_bytes!("../assets/Roboto-Medium.ttf").as_slice(),
            include_bytes!("../assets/Roboto-Bold.ttf").as_slice(),
        ];
        // On Android the bundled static Roboto faces would shadow the
        // platform's variable family and change advances in mixed labels.
        if !cfg!(target_os = "android") || collection.family_by_name("Roboto").is_none() {
            for data in faces {
                #[cfg(all(packed_text, not(shared_web_text)))]
                let data = crate::packed_text::unpack(data);
                collection.register_fonts(Blob::new(Arc::new(data)), None);
            }
        }
        FontContext {
            collection,
            source_cache: SourceCache::new_shared(),
        }
    })
}

const WINDOWS_PRIMARY: &str = "Segoe UI";
const WINDOWS_FALLBACK: &str = "Microsoft YaHei UI";

#[cfg(target_os = "windows")]
fn windows_weight_ranges(
    fonts: &mut FontContext,
    text: &str,
    requested: f32,
) -> Option<(FontWeight, Vec<std::ops::Range<usize>>)> {
    use parley::fontique::{FontStyle, FontWidth, SourceKind};
    use skrifa::{FontRef, MetadataProvider};

    // At 500, DirectWrite breaks a 400/600 tie toward the heavier Segoe
    // face. The Chinese fallback has a different set of available weights
    // and must be matched independently.
    let match_primary = requested == 500.0;
    if requested == 400.0 || requested == 700.0 || (!match_primary && text.is_ascii()) {
        return None;
    }
    let weight = FontWeight::new(requested);
    let family = fonts.collection.family_by_name(if match_primary {
        WINDOWS_PRIMARY
    } else {
        WINDOWS_FALLBACK
    })?;
    let normal = FontStyle::Normal;
    let width = FontWidth::NORMAL;
    let css = family.match_font(width, normal, weight, false)?;
    if css.has_weight_axis() || css.weight() == weight {
        return None;
    }
    // Windows' static WWS families choose the nearest face. CSS prefers a
    // heavier face above 500 even if the regular face is closer. On ties,
    // DirectWrite favours the lighter side below 500 and the heavier above.
    let nearest = family
        .fonts()
        .iter()
        .filter(|f| f.width() == width && f.style() == normal)
        .min_by_key(|f| {
            let w = f.weight().value() as i32;
            (
                w.abs_diff(requested.round() as i32),
                if requested >= 500.0 { -w } else { w },
            )
        })?;
    if nearest.weight() == css.weight()
        || nearest.has_weight_axis()
        || !matches!(nearest.source().kind(), SourceKind::Path(_))
    {
        return None;
    }
    let primary = fonts.collection.family_by_name(WINDOWS_PRIMARY)?;
    let latin = primary.match_font(width, normal, weight, false)?;
    let latin_data = latin.load(Some(&mut fonts.source_cache))?;
    let selected_data = nearest.load(Some(&mut fonts.source_cache))?;
    let latin_face = FontRef::from_index(latin_data.as_ref(), latin.index()).ok()?;
    let selected_face = FontRef::from_index(selected_data.as_ref(), nearest.index()).ok()?;
    let latin_map = latin_face.charmap();
    let selected_map = selected_face.charmap();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for (start, ch) in text.char_indices() {
        if latin_map.map(ch).is_some() != match_primary || selected_map.map(ch).is_none() {
            continue;
        }
        let end = start + ch.len_utf8();
        if let Some(last) = ranges.last_mut().filter(|last| last.end == start) {
            last.end = end;
        } else {
            ranges.push(start..end);
        }
    }
    Some((nearest.weight(), ranges))
}

fn family_stack(extra_families: &[String], windows_ui_fonts: bool) -> Vec<FontFamilyName<'static>> {
    let mut families =
        Vec::with_capacity(extra_families.len() + if windows_ui_fonts { 5 } else { 2 });
    if windows_ui_fonts {
        families.push(FontFamilyName::named(WINDOWS_PRIMARY));
        families.push(FontFamilyName::named(WINDOWS_FALLBACK));
    }
    families.push(FontFamilyName::named("Roboto"));
    families.extend(
        extra_families
            .iter()
            .map(|family| FontFamilyName::named(family).into_owned()),
    );
    // Must You uses Simplified Chinese. Android can list several TTC indices
    // under one PostScript name. Select the SC family before script fallback
    // so Han variants and full-width punctuation use the same face as Flutter.
    #[cfg(target_os = "android")]
    families.push(FontFamilyName::named("Noto Sans CJK SC"));
    families.push(FontFamilyName::Generic(GenericFamily::SansSerif));
    families
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
}

/// Owner-tagged statistics for the reusable text paint cache.
///
/// `label_text_bytes` is the exact owned string payload and
/// `label_store_bytes` is the retained `Vec<PaintedLabel>` storage. Parley's
/// per-layout internal allocations are released with each `Layout`; they are
/// not included in these two retained-cache fields. `layout_context_resets`
/// counts completed resets of the thread-local Parley scratch shared by every
/// renderer on this thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextCacheStats {
    pub label_entries: usize,
    pub label_text_bytes: usize,
    pub label_store_bytes: usize,
    pub font_source_prunes: u64,
    pub layout_context_resets: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextDirection {
    #[default]
    Auto,
    LeftToRight,
    RightToLeft,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: f32,
    pub letter_spacing: f32,
    /// A multiple of the font size. Omit to use the font's metrics.
    pub line_height: Option<f32>,
}

impl TextStyle {
    /// Optical size follows the scaled font size, as in AppTypographyScale.
    pub fn optical_size(self) -> f32 {
        self.size.clamp(6.0, 144.0)
    }

    pub const fn new(size: f32) -> Self {
        Self {
            size,
            weight: 400.0,
            letter_spacing: 0.0,
            line_height: None,
        }
    }
}

// A scroll or transform normally keeps label order. Look up by paint order,
// then compare every shaping input. Position and paint color do not affect a run.
struct PaintedLabel {
    text: Box<str>,
    style: TextStyle,
    width: Option<f32>,
    direction: TextDirection,
    windows_ui_fonts: bool,
    layout: Layout<()>,
}

pub(crate) struct TextEngine {
    labels: Vec<PaintedLabel>,
    fonts: FontContext,
    font_source_prunes: u64,
    layout_context_resets: u64,
    extra_families: Vec<String>,
    families: Vec<FontFamilyName<'static>>,
    windows_families: Vec<FontFamilyName<'static>>,
    pub(crate) windows_ui_fonts: bool,
}

impl Default for TextEngine {
    fn default() -> Self {
        let extra_families = Vec::new();
        Self {
            labels: Vec::new(),
            fonts: FontContext::clone(shared_font_context()),
            font_source_prunes: 0,
            layout_context_resets: 0,
            families: family_stack(&extra_families, false),
            windows_families: family_stack(&extra_families, true),
            extra_families,
            windows_ui_fonts: false,
        }
    }
}

impl TextEngine {
    pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<(), RenderError> {
        let added = self
            .fonts
            .collection
            .register_fonts(Blob::new(Arc::new(bytes)), None);
        if added.is_empty() {
            return Err(RenderError::InvalidFont);
        }
        self.labels.clear();
        let extra_count = self.extra_families.len();
        for (family_id, _) in added {
            if let Some(name) = self.fonts.collection.family_name(family_id) {
                if name != "Roboto" && !self.extra_families.iter().any(|family| family == name) {
                    self.extra_families.push(name.to_owned());
                }
            }
        }
        if self.extra_families.len() != extra_count {
            self.families = family_stack(&self.extra_families, false);
            self.windows_families = family_stack(&self.extra_families, true);
        }
        Ok(())
    }
    pub(crate) fn finish_paint(&mut self, labels_used: usize) {
        self.labels.truncate(labels_used);
    }

    pub fn release_paint_cache(&mut self) {
        self.labels = Vec::new();
        // System font faces are memory-mapped through fontique's per-engine
        // source cache. Dropping only the shaped labels leaves those mappings
        // alive for the process lifetime; prune strong local references so the
        // next shaping pass reloads on demand and the idle owner releases its
        // mapped font bytes. Failed lookups remain cached for retry policy.
        self.fonts.source_cache.prune(0, false);
        self.font_source_prunes = self.font_source_prunes.saturating_add(1);
        // The thread-local layout context is shared by all TextEngine instances
        // on this thread. Its shaper LRU keeps strong font data alive and its
        // scratch vectors retain peak shaping capacity, neither of which the
        // per-engine source cache prune above can drop. Reset it only when no
        // layout builder currently borrows it; the next shaping pass recreates
        // scratch lazily while existing Layout values remain self-contained.
        let reset = LAYOUT_CONTEXT.with(|context| match context.try_borrow_mut() {
            Ok(mut context) => {
                *context = LayoutContext::new();
                true
            }
            Err(_) => false,
        });
        if reset {
            self.layout_context_resets = self.layout_context_resets.saturating_add(1);
        }
    }

    pub(crate) fn cache_stats(&self) -> TextCacheStats {
        TextCacheStats {
            label_entries: self.labels.len(),
            label_text_bytes: self.labels.iter().map(|entry| entry.text.len()).sum(),
            label_store_bytes: self.labels.capacity() * std::mem::size_of::<PaintedLabel>(),
            font_source_prunes: self.font_source_prunes,
            layout_context_resets: self.layout_context_resets,
        }
    }

    pub(crate) fn cacheable_label(index: usize, text: &str) -> bool {
        // A crossfade paints two complete catalog pages in one scene. Keep
        // their bounded set of visible labels shaped across frames instead of
        // re-running Parley for every label after the first 64 paint slots.
        index < 256 && text.len() <= 192
    }

    pub(crate) fn paint_layout(
        &mut self,
        cursor: &mut usize,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        windows_ui_fonts: bool,
    ) -> std::borrow::Cow<'_, Layout<()>> {
        use std::borrow::Cow;
        // Avoid retaining documents and unbounded lists in a frame cache.
        if !Self::cacheable_label(*cursor, text) {
            return Cow::Owned(self.shape_with_fonts(
                text,
                style,
                width,
                direction,
                windows_ui_fonts,
            ));
        }
        let index = *cursor;
        *cursor += 1;
        let hit = self.labels.get(index).is_some_and(|entry| {
            entry.text.as_ref() == text
                && entry.style == style
                && entry.width == width
                && entry.direction == direction
                && entry.windows_ui_fonts == windows_ui_fonts
        });
        if !hit {
            let layout = self.shape_with_fonts(text, style, width, direction, windows_ui_fonts);
            if index > self.labels.len() {
                return Cow::Owned(layout);
            }
            let entry = PaintedLabel {
                text: text.into(),
                style,
                width,
                direction,
                windows_ui_fonts,
                layout,
            };
            if index == self.labels.len() {
                self.labels.push(entry);
            } else {
                self.labels[index] = entry;
            }
        }
        Cow::Borrowed(&self.labels[index].layout)
    }

    pub fn shape(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
    ) -> Layout<()> {
        self.shape_with_fonts(text, style, width, direction, self.windows_ui_fonts)
    }

    pub(crate) fn shape_with_fonts(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        windows_ui_fonts: bool,
    ) -> Layout<()> {
        self.layout::<false>(text, style, width, direction, windows_ui_fonts)
    }

    pub fn selectable(&mut self, text: &str, style: TextStyle, width: f32) -> Layout<()> {
        self.layout::<true>(
            text,
            style,
            Some(width),
            TextDirection::Auto,
            self.windows_ui_fonts,
        )
    }

    fn layout<const WORDS: bool>(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        windows_ui_fonts: bool,
    ) -> Layout<()> {
        // Specialize only the provider, keeping the shaping pipeline shared.
        #[cfg(any(packed_text, web_text_assets))]
        let provider = (!text.is_ascii())
            .then(|| crate::packed_text::ScriptDictionaries::<WORDS>::for_text(text, WORDS));
        #[cfg(not(any(packed_text, web_text_assets)))]
        let provider = (!text.is_ascii()).then_some(icu_segmenter::provider::Baked);
        self.layout_with_provider(
            text,
            style,
            width,
            direction,
            windows_ui_fonts,
            provider
                .as_ref()
                .map(|d| d as &dyn parley::DictionaryProvider),
        )
    }

    fn layout_with_provider(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
        windows_ui_fonts: bool,
        provider: Option<&dyn parley::DictionaryProvider>,
    ) -> Layout<()> {
        let families = if windows_ui_fonts {
            &self.windows_families
        } else {
            &self.families
        };
        let fonts = &mut self.fonts;
        #[cfg(target_os = "windows")]
        let fallback = if windows_ui_fonts {
            windows_weight_ranges(fonts, text, style.weight)
        } else {
            None
        };
        LAYOUT_CONTEXT.with(|context| {
            let mut context = context.borrow_mut();
            let optical = [parley::FontVariation::new(
                parley::setting::Tag::new(b"opsz"),
                style.optical_size(),
            )];
            let mut builder = context.ranged_builder(fonts, text, 1.0, false);
            builder.push_default(parley::FontVariations::from(&optical));
            builder.set_dictionary_provider(provider);
            builder.set_base_direction(match direction {
                TextDirection::Auto => BaseDirection::Auto,
                TextDirection::LeftToRight => BaseDirection::Ltr,
                TextDirection::RightToLeft => BaseDirection::Rtl,
            });
            builder.push_default(StyleProperty::FontFamily(FontFamily::from(
                families.as_slice(),
            )));
            // SkParagraph shapes the overflow marker with the preceding run.
            // Keep a Han label and its ellipsis on the same Windows fallback
            // face, so that Segoe UI cannot change the baseline or advance.
            #[cfg(all(windows, any(feature = "native-skia", feature = "vello-reference")))]
            if windows_ui_fonts
                && let Some(prefix) = text.strip_suffix('…')
                && let Some(last) = prefix.chars().next_back()
                && icu_properties::CodePointMapData::<icu_properties::props::Script>::new()
                    .get(last) == icu_properties::props::Script::Han
            {
                builder.push(
                    StyleProperty::FontFamily(FontFamily::from(&families[1..])),
                    prefix.len()..text.len(),
                );
            }
            builder.push_default(StyleProperty::FontSize(style.size));
            builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
            builder.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
            // SkParagraph breaks an overlong word at cluster boundaries
            // instead of allowing it to overlap the next control.
            // https://github.com/google/skia/blob/main/modules/skparagraph/src/TextWrapper.cpp
            if width.is_some() {
                builder.push_default(StyleProperty::OverflowWrap(parley::OverflowWrap::BreakWord));
            }
            if let Some(height) = style.line_height {
                builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
                    height,
                )));
            }
            #[cfg(target_os = "windows")]
            if let Some((weight, ranges)) = fallback {
                for range in ranges {
                    builder.push(StyleProperty::FontWeight(weight), range);
                }
            }
            let mut layout = builder.build(text);
            layout.break_all_lines(width);
            if direction != TextDirection::Auto {
                layout.set_alignment(Alignment::Start, AlignmentOptions::default());
            }
            layout
        })
    }
    pub fn measure(&mut self, text: &str, size: f32, width: Option<f32>) -> TextMetrics {
        self.measure_styled(text, TextStyle::new(size), width)
    }

    pub fn measure_styled(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
    ) -> TextMetrics {
        self.measure_styled_in_direction(text, style, width, TextDirection::Auto)
    }

    pub fn measure_styled_in_direction(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
    ) -> TextMetrics {
        let layout = self.shape(text, style, width, direction);
        TextMetrics {
            width: layout.width(),
            height: layout.height(),
            baseline: layout
                .lines()
                .next()
                .map_or(0.0, |line| line.metrics().baseline),
        }
    }

    pub fn measure_parent_width_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        direction: TextDirection,
    ) -> TextMetrics {
        let layout = self.shape(text, style, Some(max_width), direction);
        TextMetrics {
            width: layout.calculate_content_widths().max.min(max_width),
            height: layout
                .lines()
                .map(|line| line.metrics().line_height.round())
                .sum(),
            baseline: layout
                .lines()
                .next()
                .map_or(0.0, |line| line.metrics().baseline),
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn variable_test_engine() -> TextEngine {
    let mut engine = TextEngine::default();
    let bytes = std::fs::read(r"C:\Windows\Fonts\SegUIVar.ttf").unwrap();
    engine.register_font(bytes).unwrap();
    engine.families = vec![FontFamilyName::named(&engine.extra_families[0]).into_owned()];
    engine
}

#[cfg(all(test, target_os = "windows"))]
#[test]
#[ignore = "requires Windows Segoe UI Variable for optical-size acceptance"]
fn variable_face_receives_weight_and_scaled_optical_size() {
    use skrifa::MetadataProvider;
    let mut engine = variable_test_engine();
    for (size, weight) in [(12.0, 400.0), (20.0, 700.0), (48.0, 500.0)] {
        let layout = engine.shape(
            "Axis",
            TextStyle {
                weight,
                ..TextStyle::new(size)
            },
            None,
            TextDirection::LeftToRight,
        );
        let line = layout.lines().next().unwrap();
        let run = line.runs().next().unwrap();
        let face = skrifa::FontRef::from_index(run.font().data.as_ref(), run.font().index).unwrap();
        let axes = face.axes();
        assert!(axes.get_by_tag(skrifa::Tag::new(b"opsz")).is_some());
        let expected = axes.location([("opsz", size), ("wght", weight)]);
        assert_eq!(
            bytemuck::cast_slice::<_, i16>(run.normalized_coords()),
            bytemuck::cast_slice::<_, i16>(expected.coords())
        );
    }
}
