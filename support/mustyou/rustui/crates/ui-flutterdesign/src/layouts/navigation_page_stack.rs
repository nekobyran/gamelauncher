//! Retained, keyed pages shared with AppAdaptiveNavigationView.
use super::{
    AppMotionController, AppMotionSpeed, AppMotionTokens, AppNavigationError,
    AppNavigationPageTransition, Bounds, CornerRadii, Duration, HashMap, HashSet,
    REFERENCE_NAVIGATION_CONTENT, View, place,
};

#[derive(Clone, Debug)]
pub(super) struct PageMotion {
    pub(super) opacity: AppMotionController,
    pub(super) offset_x: AppMotionController,
    pub(super) offset_y: AppMotionController,
    opacity_target: f64,
    offset_x_target: f64,
    offset_y_target: f64,
    pub(super) visited: bool,
}

/// Retain this stack across navigation updates. Only visited pages are mounted.
/// A page's key, not its current index, owns its animation and identity.
#[derive(Clone, Debug, Default)]
pub struct AppNavigationPageStack {
    pub(super) rows: HashMap<String, PageMotion>,
    pub page_transition: AppNavigationPageTransition,
}

impl AppNavigationPageStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn page_needs_content(&self, key: &str) -> bool {
        self.rows.get(key).is_some_and(|page| {
            page.visited
                && (page.opacity_target > 0.0
                    || page.opacity.progress().value > 0.0
                    || page.opacity.is_animating()
                    || page.offset_x.is_animating()
                    || page.offset_y.is_animating())
        })
    }

    pub fn is_animating(&self) -> bool {
        self.rows.values().any(|page| {
            page.opacity.is_animating()
                || page.offset_x.is_animating()
                || page.offset_y.is_animating()
        })
    }

    pub fn advance(&mut self, elapsed: Duration) {
        for page in self.rows.values_mut() {
            page.opacity.advance(elapsed);
            page.offset_x.advance(elapsed);
            page.offset_y.advance(elapsed);
        }
    }

    pub(super) fn update_pages(
        &mut self,
        pages: &[View],
        selected: usize,
        vertical: bool,
        reduce_motion: bool,
    ) {
        let keys: HashSet<_> = pages.iter().map(|page| page.key.clone()).collect();
        self.rows.retain(|key, _| keys.contains(key));
        let slide = self.page_transition == AppNavigationPageTransition::FlutterDesignReference;
        let fade = if slide {
            REFERENCE_NAVIGATION_CONTENT
        } else {
            AppMotionTokens::fade_for(AppMotionSpeed::Standard)
        };
        for (index, page) in pages.iter().enumerate() {
            let opacity_target = if index == selected { 1.0 } else { 0.0 };
            let travel_target = if !slide {
                0.5
            } else if index < selected {
                0.0
            } else if index > selected {
                1.0
            } else {
                0.5
            };
            let (offset_x_target, offset_y_target) = if vertical {
                (0.5, travel_target)
            } else {
                (travel_target, 0.5)
            };
            let entry = self
                .rows
                .entry(page.key.clone())
                .or_insert_with(|| PageMotion {
                    opacity: AppMotionController::new(fade, opacity_target, reduce_motion),
                    offset_x: AppMotionController::new(
                        REFERENCE_NAVIGATION_CONTENT,
                        offset_x_target,
                        reduce_motion,
                    ),
                    offset_y: AppMotionController::new(
                        REFERENCE_NAVIGATION_CONTENT,
                        offset_y_target,
                        reduce_motion,
                    ),
                    opacity_target,
                    offset_x_target,
                    offset_y_target,
                    visited: index == selected,
                });
            entry.opacity.spec = fade;
            entry.opacity.set_reduce_motion(reduce_motion);
            entry.offset_x.set_reduce_motion(reduce_motion);
            entry.offset_y.set_reduce_motion(reduce_motion);
            if index == selected {
                entry.visited = true;
            }
            if entry.opacity_target != opacity_target {
                entry.opacity_target = opacity_target;
                entry.opacity.animate_to(opacity_target);
            }
            if !slide {
                entry.offset_x_target = 0.5;
                entry.offset_y_target = 0.5;
                entry.offset_x.jump_to(0.5);
                entry.offset_y.jump_to(0.5);
            } else {
                if entry.offset_x_target != offset_x_target {
                    entry.offset_x_target = offset_x_target;
                    entry.offset_x.animate_to(offset_x_target);
                }
                if entry.offset_y_target != offset_y_target {
                    entry.offset_y_target = offset_y_target;
                    entry.offset_y.animate_to(offset_y_target);
                }
            }
        }
    }

    pub(super) fn page_opacity(&self, motion: &PageMotion) -> f32 {
        let opacity = motion.opacity.progress().value;
        // RenderAnimatedOpacity stores an 8-bit alpha. Once the rounded
        // endpoint reaches fully transparent or opaque, paint direct/hidden
        // instead of keeping a near-zero or near-one full-page layer alive.
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.page_transition == AppNavigationPageTransition::FlutterDesignReference {
            // Flutter's DlColor::toOpacity restores 8-bit alpha using a f32 reciprocal.
            f32::from(alpha) * (1.0_f32 / 255.0)
        } else if alpha == 0 {
            0.0
        } else if alpha == 255 {
            1.0
        } else {
            opacity as f32
        }
    }

    pub(super) fn layers(
        &self,
        key: &str,
        pages: &[View],
        selected: usize,
        width: f64,
        height: f64,
        lazy: bool,
    ) -> Vec<View> {
        let mut children = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            let Some(motion) = self.rows.get(&page.key) else {
                continue;
            };
            if !motion.visited || (lazy && !self.page_needs_content(&page.key)) {
                continue;
            }
            let mut child = page.clone();
            child.layout.width = None;
            child.layout.height = None;
            child.layout.grow = 1.0;
            let opacity = self.page_opacity(motion);
            let mut page_view = place(
                View::group(format!("{}:page:{}", key, page.key), [child]),
                0.0,
                0.0,
                width,
                height,
            )
            .with_opacity(opacity)
            .with_opacity_layer_bounds(Bounds::new(
                0.0,
                0.0,
                width as f32,
                height as f32,
            ));
            if self.page_transition == AppNavigationPageTransition::FlutterDesignReference {
                let dx = (motion.offset_x.progress().value - 0.5) * 24.0;
                let dy = (motion.offset_y.progress().value - 0.5) * 24.0;
                page_view = page_view.with_translation(dx as f32, dy as f32);
            } else if self.page_transition == AppNavigationPageTransition::Scale && opacity < 1.0 {
                let scale = 0.96 + 0.04 * opacity;
                page_view = page_view.with_scale(
                    scale, scale, width as f32 * 0.5, height as f32 * 0.5,
                );
            }
            if index != selected {
                page_view = page_view
                    .with_input_excluded()
                    .with_semantics_excluded();
            }
            children.push(page_view);
        }
        children
    }

    /// Update controlled inputs and compose the current frame. Horizontal
    /// versus vertical travel only applies to the explicit reference profile.
    pub fn view(
        &mut self,
        key: &str,
        pages: &[View],
        selected: usize,
        width: f64,
        height: f64,
        vertical: bool,
        reduce_motion: bool,
    ) -> Result<View, AppNavigationError> {
        if pages.is_empty() {
            return Err(AppNavigationError::EmptyDestinations);
        }
        if selected >= pages.len() {
            return Err(AppNavigationError::InvalidSelection);
        }
        let mut keys = HashSet::new();
        if pages
            .iter()
            .any(|page| page.key.is_empty() || !keys.insert(&page.key))
        {
            return Err(AppNavigationError::DuplicateKey);
        }
        self.update_pages(pages, selected, vertical, reduce_motion);
        let layers = self.layers(key, pages, selected, width, height, false);
        Ok(place(View::group(key, layers), 0.0, 0.0, width, height)
            .with_clip_radii(CornerRadii::default()))
    }

    pub fn view_or_else(
        &mut self,
        key: &str,
        pages: &[View],
        selected: usize,
        width: f64,
        height: f64,
        vertical: bool,
        reduce_motion: bool,
        on_error: impl FnOnce(AppNavigationError) -> View,
    ) -> View {
        self.view(key, pages, selected, width, height, vertical, reduce_motion)
            .unwrap_or_else(on_error)
    }
}

#[test]
fn navigation_stack_preserves_identity_and_reversal() {
    let mut stack = AppNavigationPageStack::new();
    let mut pages = [View::group("a", []), View::group("b", [])];
    let compose = |stack: &mut AppNavigationPageStack, pages: &[View], selected, reduced| {
        stack
            .view("stack", pages, selected, 360.0, 640.0, false, reduced)
            .unwrap()
    };
    assert_eq!(compose(&mut stack, &pages, 0, false).children.len(), 1);
    compose(&mut stack, &pages, 1, false);
    stack.advance(Duration::from_millis(80));
    let mid = compose(&mut stack, &pages, 1, false);
    let before = mid.children[1].opacity.unwrap();
    assert!(mid.children[0].semantics_excluded && mid.children[0].input_excluded);
    pages.reverse();
    let reversed = compose(&mut stack, &pages, 1, false);
    assert_eq!(reversed.children[0].key, "stack:page:b");
    assert_eq!(reversed.children[0].opacity.unwrap(), before);
    stack.advance(Duration::from_millis(2));
    assert!(
        compose(&mut stack, &pages, 1, false).children[0]
            .opacity
            .unwrap()
            > before
    );
    let settled = compose(&mut stack, &pages, 1, true);
    assert_eq!(settled.children[0].opacity, Some(0.0));
    assert!(!stack.is_animating());
    assert!(matches!(
        stack.view(
            "stack",
            &[pages[0].clone(), pages[0].clone()],
            1,
            360.0,
            640.0,
            true,
            false
        ),
        Err(AppNavigationError::DuplicateKey)
    ));
    compose(&mut stack, &pages[..1], 0, true);
    assert!(!stack.page_needs_content("a"));
}
