//! Paint-only visual offsets, local layout rectangles, and transform geometry.

use super::*;

impl UiTree {
    /// Translate a mounted subtree for painting and hit testing without changing
    /// layout constraints, stored bounds, clips or descendant geometry.
    pub fn set_visual_offset(&mut self, key: &str, x: f32, y: f32) -> Result<(), UiError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(UiError::InvalidProperty {
                key: key.to_owned(),
                property: "visual_offset",
            });
        }
        let node = self
            .nodes
            .get_mut(key)
            .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?;
        let next = (x != 0.0 || y != 0.0).then_some(Translation { x, y });
        if node.visual_offset == next {
            return Ok(());
        }
        node.visual_offset = next;
        self.refresh_transformed_subtree(key);
        Ok(())
    }

    /// `set_surface_paint_frame` pairs a local surface rectangle with the
    /// origin of the frame that records it. Flutter's sliver items record
    /// their picture in local coordinates and composite it at the item
    /// offset; the native rasterizer needs the same split to keep fractional
    /// edge coverage identical.
    pub fn set_surface_paint_frame(
        &mut self,
        key: &str,
        origin: Option<(f32, f32)>,
        bounds: Option<Bounds>,
    ) -> Result<(), UiError> {
        let valid_origin = origin.is_none_or(|(x, y)| x.is_finite() && y.is_finite());
        let valid_bounds = bounds.is_none_or(|value| {
            value.x.is_finite()
                && value.y.is_finite()
                && value.width.is_finite()
                && value.height.is_finite()
                && value.width >= 0.0
                && value.height >= 0.0
        });
        if !valid_origin || !valid_bounds {
            return Err(UiError::InvalidProperty {
                key: key.to_owned(),
                property: "surface_paint_frame",
            });
        }
        let node = self
            .nodes
            .get_mut(key)
            .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?;
        node.surface_fill_origin = origin;
        node.surface_fill_bounds = bounds;
        Ok(())
    }

    /// Change one mounted node's placement and size constraints in place without
    /// rebuilding its View subtree. Descendants are measured again by layout.
    pub fn set_node_layout_rect(
        &mut self,
        key: &str,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
    ) -> Result<(), UiError> {
        if !left.is_finite()
            || !top.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width < 0.0
            || height < 0.0
        {
            return Err(UiError::InvalidProperty {
                key: key.to_owned(),
                property: "layout_rect",
            });
        }
        let node = self
            .nodes
            .get_mut(key)
            .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?;
        let absolute = AbsolutePosition { left, top };
        if node.layout.absolute == Some(absolute)
            && node.layout.width == Some(width)
            && node.layout.height == Some(height)
        {
            return Ok(());
        }
        node.layout.absolute = Some(absolute);
        node.layout.width = Some(width);
        node.layout.height = Some(height);
        let style = engine_style(&node.layout, &node.widget);
        if self.taffy.style(node.engine)? != &style {
            self.taffy.set_style(node.engine, style)?;
            self.layout_dirty = true;
        }
        Ok(())
    }

    fn refresh_transformed_subtree(&mut self, root_key: &str) {
        let root_index = self.nodes[root_key].order_index;
        let root_parent = self.nodes[root_key].parent_key.clone();
        let parent_transformed = root_parent
            .as_ref()
            .is_some_and(|key| self.nodes[key].transformed);
        {
            let node = self.nodes.get_mut(root_key).expect("mounted visual root");
            node.transformed = node.rotation.is_some_and(|value| value.radians != 0.0)
                || node.scale.is_some_and(|value| !value.is_identity())
                || node.visual_offset.is_some()
                || parent_transformed;
        }
        for index in root_index + 1..self.order.len() {
            let key = &self.order[index];
            let mut parent = self.nodes[key].parent_key.as_deref();
            let mut descendant = false;
            while let Some(ancestor) = parent {
                if ancestor == root_key {
                    descendant = true;
                    break;
                }
                parent = self.nodes[ancestor].parent_key.as_deref();
            }
            if !descendant {
                break;
            }
            let parent_transformed = self.nodes[key]
                .parent_key
                .as_ref()
                .is_some_and(|parent| self.nodes[parent].transformed);
            let node = self.nodes.get_mut(key).expect("mounted visual descendant");
            node.transformed = node.rotation.is_some_and(|value| value.radians != 0.0)
                || node.scale.is_some_and(|value| !value.is_identity())
                || node.visual_offset.is_some()
                || parent_transformed;
        }
    }
}

fn rotate_point(x: f32, y: f32, bounds: Bounds, rotation: Rotation, inverse: bool) -> (f32, f32) {
    let angle = if inverse {
        -rotation.radians
    } else {
        rotation.radians
    };
    let (sin, cos) = angle.sin_cos();
    let pivot_x = bounds.x + rotation.pivot_x;
    let pivot_y = bounds.y + rotation.pivot_y;
    let dx = f64::from(x) - f64::from(pivot_x);
    let dy = f64::from(y) - f64::from(pivot_y);
    (
        (f64::from(pivot_x) + cos * dx - sin * dy) as f32,
        (f64::from(pivot_y) + sin * dx + cos * dy) as f32,
    )
}

pub(super) fn transform_point(node: &Node, mut x: f32, mut y: f32, inverse: bool) -> (f32, f32) {
    if inverse && !node.keep_hit_test_position {
        (x, y) = map_visual_offset(node, x, y, true);
    }
    if inverse && let Some(rotation) = node.rotation {
        (x, y) = rotate_point(x, y, node.bounds, rotation, true);
    }
    if let Some(scale) = node.scale.filter(|scale| !scale.is_identity()) {
        let sx = if inverse { 1.0 / scale.x } else { scale.x };
        let sy = if inverse { 1.0 / scale.y } else { scale.y };
        let pivot_x = node.bounds.x + scale.pivot_x;
        let pivot_y = node.bounds.y + scale.pivot_y;
        x = pivot_x + (x - pivot_x) * sx;
        y = pivot_y + (y - pivot_y) * sy;
    }
    if !inverse && let Some(rotation) = node.rotation {
        (x, y) = rotate_point(x, y, node.bounds, rotation, false);
    }
    if !inverse {
        (x, y) = map_visual_offset(node, x, y, false);
    }
    (x, y)
}

fn map_visual_offset(node: &Node, x: f32, y: f32, inverse: bool) -> (f32, f32) {
    let Some(offset) = node.visual_offset else {
        return (x, y);
    };
    if inverse {
        (x - offset.x, y - offset.y)
    } else {
        (x + offset.x, y + offset.y)
    }
}

pub(super) fn transformed_bounds(bounds: Bounds, path: &[&Node]) -> Bounds {
    let mut corners = [
        (bounds.x, bounds.y),
        (bounds.right(), bounds.y),
        (bounds.right(), bounds.bottom()),
        (bounds.x, bounds.bottom()),
    ];
    for node in path {
        if node.rotation.is_some() || node.scale.is_some() || node.visual_offset.is_some() {
            for point in &mut corners {
                *point = transform_point(node, point.0, point.1, false);
            }
        }
    }
    let min_x = corners
        .iter()
        .map(|point| point.0)
        .fold(f32::INFINITY, f32::min);
    let min_y = corners
        .iter()
        .map(|point| point.1)
        .fold(f32::INFINITY, f32::min);
    let max_x = corners
        .iter()
        .map(|point| point.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = corners
        .iter()
        .map(|point| point.1)
        .fold(f32::NEG_INFINITY, f32::max);
    Bounds::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_offset_moves_paint_hit_and_semantics_bounds_without_layout() -> Result<(), UiError> {
        let mut tree = UiTree::default();
        let item = View::group("item", []).with_layout(Layout {
            absolute: Some(AbsolutePosition {
                left: 10.0,
                top: 20.0,
            }),
            width: Some(120.0),
            height: Some(40.0),
            ..Layout::default()
        });
        tree.reconcile(View::group("root", [item]))?;
        let viewport = Size::new(320.0, 200.0);
        tree.layout(viewport, |_, _, _| Size::new(0.0, 0.0))?;
        let before = tree.snapshot(1);
        let item_before = before.nodes.iter().find(|node| node.key == "item").unwrap();
        assert_eq!(
            (
                item_before.bounds.x,
                item_before.bounds.y,
                item_before.bounds.width,
                item_before.bounds.height
            ),
            (10.0, 20.0, 120.0, 40.0)
        );
        assert!(tree.node_contains("item", 12.0, 22.0));

        tree.set_visual_offset("item", 45.0, -8.0)?;
        let after = tree.snapshot(2);
        let item_after = after.nodes.iter().find(|node| node.key == "item").unwrap();
        assert_eq!(item_after.bounds, item_before.bounds);
        assert_eq!(
            item_after.visual_bounds,
            Some(Bounds::new(55.0, 12.0, 120.0, 40.0))
        );
        assert_eq!(
            item_after.visual_offset,
            Some(Translation { x: 45.0, y: -8.0 })
        );
        assert!(!tree.node_contains("item", 12.0, 22.0));
        assert!(tree.node_contains("item", 100.0, 30.0));

        tree.set_visual_offset("item", 0.0, 0.0)?;
        assert!(tree.node_contains("item", 12.0, 22.0));
        assert!(
            tree.snapshot(3)
                .nodes
                .iter()
                .find(|node| node.key == "item")
                .unwrap()
                .visual_bounds
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn local_layout_rect_remeasures_item_without_view_rebuild() -> Result<(), UiError> {
        let mut tree = UiTree::default();
        let item = View::group("item", []).with_layout(Layout {
            absolute: Some(AbsolutePosition {
                left: 10.0,
                top: 20.0,
            }),
            width: Some(120.0),
            height: Some(40.0),
            ..Layout::default()
        });
        tree.reconcile(View::group("root", [item]))?;
        let viewport = Size::new(320.0, 200.0);
        tree.layout(viewport, |_, _, _| Size::new(0.0, 0.0))?;

        tree.set_node_layout_rect("item", 30.0, 44.0, 180.0, 64.0)?;
        tree.layout(viewport, |_, _, _| Size::new(0.0, 0.0))?;
        let frame = tree.snapshot(2);
        let bounds = frame
            .nodes
            .iter()
            .find(|node| node.key == "item")
            .unwrap()
            .bounds;
        assert_eq!(
            (bounds.x, bounds.y, bounds.width, bounds.height),
            (30.0, 44.0, 180.0, 64.0)
        );
        assert!(!tree.node_contains("item", 12.0, 22.0));
        assert!(tree.node_contains("item", 100.0, 70.0));
        Ok(())
    }
}

pub(super) fn validate_surface(view: &View) -> Result<(), UiError> {
    let invalid = |property| UiError::InvalidProperty {
        key: view.key.clone(),
        property,
    };
    if view.box_shadows.as_deref().is_some_and(|layers| {
        !matches!(view.widget, Widget::Surface { .. })
            || layers.iter().any(|layer| {
                !layer.offset.x.is_finite()
                    || !layer.offset.y.is_finite()
                    || !layer.spread.is_finite()
                    || !layer.sigma.is_finite()
                    || layer.sigma < 0.
            })
    }) {
        return Err(invalid("box shadow"));
    }
    if view.physical_shadow.is_some_and(|shadow| {
        !matches!(view.widget, Widget::Surface { .. })
            || !shadow.elevation.is_finite()
            || shadow.elevation < 0.0
            || !(0.0..=1.0).contains(&shadow.alpha)
    }) {
        return Err(invalid("physical shadow"));
    }
    if view.attached_surface.is_some_and(|shape| {
        !matches!(view.widget, Widget::Surface { .. })
            || !shape.connection_radius.is_finite()
            || shape.connection_radius < 0.0
            || !shape.bottom_radius.is_finite()
            || shape.bottom_radius < 0.0
    }) {
        return Err(invalid("attached surface"));
    }
    let invalid_radii = |r: CornerRadii| {
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
            .into_iter()
            .any(|n| !n.is_finite() || n < 0.0)
    };
    if view.clip_radii.is_some_and(invalid_radii) {
        return Err(invalid("clip radii"));
    }
    if view.surface_radii.is_some_and(|r| {
        !matches!(view.widget, Widget::Surface { .. } | Widget::Input { .. }) || invalid_radii(r)
    }) {
        return Err(invalid("surface radii"));
    }
    if view
        .surface_alpha
        .is_some_and(|alpha| !(0.0..=1.0).contains(&alpha))
    {
        return Err(invalid("surface alpha"));
    }
    if view.surface_srgba.is_some_and(|rgba| {
        view.surface_color.is_some() || rgba.iter().any(|channel| !(0.0..=1.0).contains(channel))
    }) {
        return Err(invalid("surface sRGB"));
    }
    if view.surface_border.is_some_and(|border| {
        !border.width.is_finite() || border.width <= 0.0 || !(0.0..=1.0).contains(&border.alpha)
    }) {
        return Err(invalid("surface border"));
    }
    Ok(())
}
