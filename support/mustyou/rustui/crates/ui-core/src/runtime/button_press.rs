use super::*;
use crate::motion::{
    FAST_SPATIAL_DAMPING, FAST_SPATIAL_STIFFNESS, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON,
    sample_spring,
};

/// Only pressed or returning buttons need retained spring state.
pub(super) struct Press {
    rest: CornerRadii,
    position: f64,
    velocity: f64,
    moving: bool,
}

impl UiTree {
    pub fn advance_with_motion_preference(&mut self, elapsed: Duration, reduced: bool) {
        if reduced && !self.reduce_button_motion {
            for hover in self
                .nodes
                .values_mut()
                .filter_map(|node| node.button_hover.as_mut())
            {
                hover.settle();
            }
        }
        self.reduce_button_motion = reduced;
        if !reduced {
            self.animation_time = self.animation_time.saturating_add(elapsed);
        }
        self.sync_button_presses(elapsed, false);
    }

    pub fn has_animated_button_shape(&self) -> bool {
        self.button_presses.values().any(|state| state.moving)
    }

    pub(super) fn sync_button_presses(&mut self, elapsed: Duration, remounted: bool) {
        if let Some(key) = self.pressed.as_ref()
            && let Some(node) = self.nodes.get(key)
            && node.button_press_radius.is_some()
            && let Some(rest) = node.clip_radii
            && !self.button_presses.contains_key(key)
        {
            self.button_presses.insert(
                key.clone(),
                Press {
                    rest,
                    position: 0.0,
                    velocity: 0.0,
                    moving: false,
                },
            );
        }
        self.button_presses.retain(|key, state| {
            let Some(node) = self.nodes.get_mut(key) else {
                return false;
            };
            let Some(radius) = node.button_press_radius else {
                return false;
            };
            if remounted {
                state.rest = node.clip_radii.expect("validated button clip");
            }
            let pressed = self.pressed.as_ref() == Some(key);
            let target = if pressed { 1.0 } else { 0.0 };
            if !self.reduce_button_motion && !node.disabled && !node.input_excluded {
                (state.position, state.velocity) = sample_spring(
                    state.position,
                    target,
                    state.velocity,
                    FAST_SPATIAL_STIFFNESS,
                    FAST_SPATIAL_DAMPING,
                    elapsed.as_secs_f64(),
                );
                state.moving = (state.position - target).abs() > MOTION_DISTANCE_EPSILON
                    || state.velocity.abs() > MOTION_VELOCITY_EPSILON;
            } else {
                state.moving = false;
            }
            if !state.moving {
                state.position = target;
                state.velocity = 0.0;
            }
            let corner = |rest: f32| (rest + (radius - rest) * state.position as f32).max(0.0);
            node.clip_radii = Some(CornerRadii {
                top_left: corner(state.rest.top_left),
                top_right: corner(state.rest.top_right),
                bottom_right: corner(state.rest.bottom_right),
                bottom_left: corner(state.rest.bottom_left),
            });
            pressed || state.moving
        });
    }
}
