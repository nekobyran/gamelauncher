use super::{AppMotionSpeed, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON};
use std::time::Duration;
use ui_core::motion::sample_spring;

/// Default Effects stiffness (AndroidX ExpressiveMotionTokens Default).
pub const APP_MOTION_EFFECTS_STIFFNESS: f64 = 1600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppMotionDamping {
    #[default]
    Underdamped,
    Critical,
    Overdamped,
}

impl AppMotionDamping {
    pub const fn ratio(self) -> f64 {
        match self {
            Self::Underdamped => 0.8,
            Self::Critical => 1.0,
            Self::Overdamped => 1.5,
        }
    }
}

/// Offsets are logical pixels; rotation is radians. Painting clamps opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionValues {
    pub opacity: f64,
    pub offset: (f64, f64),
    pub border_radius: f64,
    pub scale: f64,
    pub rotation: f64,
}

impl Default for AppMotionValues {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            offset: (0.0, 0.0),
            border_radius: 0.0,
            scale: 1.0,
            rotation: 0.0,
        }
    }
}

impl AppMotionValues {
    const fn zero() -> Self {
        Self {
            opacity: 0.0,
            offset: (0.0, 0.0),
            border_radius: 0.0,
            scale: 0.0,
            rotation: 0.0,
        }
    }
    fn channels(self) -> [f64; 6] {
        [
            self.opacity,
            self.offset.0,
            self.offset.1,
            self.border_radius,
            self.scale,
            self.rotation,
        ]
    }
    fn from_channels(v: [f64; 6]) -> Self {
        Self {
            opacity: v[0],
            offset: (v[1], v[2]),
            border_radius: v[3],
            scale: v[4],
            rotation: v[5],
        }
    }
    fn bounded(self) -> Self {
        let mut channels = self.channels();
        for (index, value) in channels.iter_mut().enumerate() {
            *value = bounded_channel(index, *value);
        }
        Self::from_channels(channels)
    }
    pub fn paint_opacity(self) -> f64 {
        self.opacity.clamp(0.0, 1.0)
    }
    pub fn ignores_pointer(self) -> bool {
        self.paint_opacity() == 0.0
    }
}

/// Paint inputs for AppMotionEffects, in the upstream composition order:
/// translate, rotate, scale, opacity, rounded clip. Layout size is unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionEffectsFrame {
    pub opacity: f64,
    pub offset: (f64, f64),
    pub border_radius: f64,
    pub scale: f64,
    pub rotation: f64,
    pub ignores_pointer: bool,
}
pub struct AppMotionEffects;
impl AppMotionEffects {
    pub fn frame(values: AppMotionValues) -> AppMotionEffectsFrame {
        let opacity = values.paint_opacity();
        AppMotionEffectsFrame {
            opacity,
            offset: values.offset,
            border_radius: values.border_radius.max(0.0),
            scale: values.scale.max(0.0),
            rotation: values.rotation,
            ignores_pointer: opacity == 0.0,
        }
    }
}

/// 可中断的六通道动效。宿主按帧推进，重定向保留当前值与速度。
#[derive(Debug, Clone)]
pub struct AppMotionEffectController {
    value: AppMotionValues,
    velocity: AppMotionValues,
    target: AppMotionValues,
    reduce_motion: bool,
    speed: AppMotionSpeed,
    explicit_stiffness: Option<f64>,
    explicit_damping_ratio: Option<f64>,
    animating: bool,
    spring_position: [f64; 6],
    spring_velocity: [f64; 6],
}

impl AppMotionEffectController {
    pub fn new(initial: AppMotionValues, reduce_motion: bool) -> Self {
        let initial = initial.bounded();
        Self {
            value: initial,
            velocity: AppMotionValues::zero(),
            target: initial,
            reduce_motion,
            speed: AppMotionSpeed::Standard,
            explicit_stiffness: None,
            explicit_damping_ratio: None,
            animating: false,
            spring_position: initial.channels(),
            spring_velocity: [0.0; 6],
        }
    }
    pub fn value(&self) -> AppMotionValues {
        self.value
    }
    pub fn velocity(&self) -> AppMotionValues {
        self.velocity
    }
    pub fn target(&self) -> AppMotionValues {
        self.target
    }
    pub fn is_animating(&self) -> bool {
        self.animating
    }
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }
    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
        if reduce_motion {
            self.jump_to(self.target);
        }
    }
    /// Retargets from the current value and velocity. Opacity uses the Effects
    /// spring (critical damping by default); movement, size, radius and scale
    /// use the underdamped Spatial spring at the selected speed.
    pub fn animate_to(
        &mut self,
        target: AppMotionValues,
        speed: Option<AppMotionSpeed>,
        damping: Option<AppMotionDamping>,
        stiffness: Option<f64>,
    ) {
        let target = target.bounded();
        self.target = target;
        if self.reduce_motion {
            self.jump_to(target);
            return;
        }
        self.speed = speed.unwrap_or(AppMotionSpeed::Standard);
        self.explicit_stiffness = stiffness.filter(|value| value.is_finite() && *value > 0.0);
        self.explicit_damping_ratio = damping.map(AppMotionDamping::ratio);
        self.spring_position = self.value.channels();
        self.spring_velocity = self.velocity.channels();
        self.animating =
            self.value != target || self.spring_velocity.iter().any(|value| *value != 0.0);
    }
    pub fn jump_to(&mut self, target: AppMotionValues) {
        let target = target.bounded();
        self.value = target;
        self.target = target;
        self.velocity = AppMotionValues::zero();
        self.animating = false;
        self.spring_position = target.channels();
        self.spring_velocity = [0.0; 6];
    }
    pub fn advance(&mut self, elapsed: Duration) -> AppMotionValues {
        if !self.animating {
            return self.value;
        }
        let mut position = [0.0; 6];
        let mut velocity = [0.0; 6];
        let target = self.target.channels();
        let mut active = false;
        for i in 0..position.len() {
            let (default_stiffness, default_ratio) = if i == 0 {
                (
                    self.speed.effects_stiffness(),
                    self.speed.effects_damping_ratio(),
                )
            } else {
                (
                    self.speed.spatial_stiffness(),
                    self.speed.spatial_damping_ratio(),
                )
            };
            let stiffness = self.explicit_stiffness.unwrap_or(default_stiffness);
            let damping_ratio = self.explicit_damping_ratio.unwrap_or(default_ratio);
            let (x, dx) = sample_spring(
                self.spring_position[i],
                target[i],
                self.spring_velocity[i],
                stiffness,
                damping_ratio,
                elapsed.as_secs_f64(),
            );
            if (x - target[i]).abs() <= MOTION_DISTANCE_EPSILON
                && dx.abs() <= MOTION_VELOCITY_EPSILON
            {
                self.spring_position[i] = target[i];
                self.spring_velocity[i] = 0.0;
            } else {
                self.spring_position[i] = x;
                self.spring_velocity[i] = dx;
                active = true;
            }
            position[i] = bounded_channel(i, self.spring_position[i]);
            velocity[i] = bounded_velocity(i, position[i], self.spring_velocity[i]);
        }
        self.value = AppMotionValues::from_channels(position);
        self.velocity = AppMotionValues::from_channels(velocity);
        self.animating = active;
        self.value
    }
}

fn bounded_channel(index: usize, value: f64) -> f64 {
    match index {
        0 => value.clamp(0.0, 1.0),
        3 | 4 => value.max(0.0),
        _ => value,
    }
}

fn bounded_velocity(index: usize, position: f64, velocity: f64) -> f64 {
    if (index == 0 || index == 3 || index == 4)
        && (position < 0.0 || (position == 0.0 && velocity < 0.0))
        || index == 0 && (position > 1.0 || (position == 1.0 && velocity > 0.0))
    {
        0.0
    } else {
        velocity
    }
}

impl Default for AppMotionEffectController {
    fn default() -> Self {
        Self::new(AppMotionValues::default(), false)
    }
}
