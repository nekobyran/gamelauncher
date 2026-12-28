//! Dependency-free physical channels shared by compact and retained hosts.
/// AndroidX ExpressiveMotionTokens 41.1.19, fast spatial response.
pub const FAST_SPATIAL_STIFFNESS: f64 = 800.0;
pub const FAST_SPATIAL_DAMPING: f64 = 0.6;
/// Default spatial and color channels shared by retained controls and tokens.
pub const STANDARD_SPATIAL_STIFFNESS: f64 = 380.0;
pub const STANDARD_SPATIAL_DAMPING: f64 = 0.8;
pub const STANDARD_EFFECTS_STIFFNESS: f64 = 1600.0;
/// Fast state-layer response, shared with the public Effects speed ladder.
pub const FAST_EFFECTS_STIFFNESS: f64 = 3800.0;
pub const EFFECTS_DAMPING: f64 = 1.0;
pub const MOTION_DISTANCE_EPSILON: f64 = 0.0001;
pub const MOTION_VELOCITY_EPSILON: f64 = 0.0001;

/// Analytic mass-one spring, equivalent to Flutter SpringSimulation equations.
pub fn sample_spring(
    start: f64,
    end: f64,
    velocity: f64,
    stiffness: f64,
    ratio: f64,
    time: f64,
) -> (f64, f64) {
    // Retargeting can emit a zero-time frame. Preserve the exact input,
    // avoiding round-off from converting velocity to spring coefficients.
    if time <= 0.0 {
        return (start, velocity);
    }
    let distance = start - end;
    let omega = stiffness.sqrt();
    let r = -ratio * omega;
    let t = time;
    let (x, dx) = if ratio > 1.0 {
        let root = omega * (ratio * ratio - 1.0).sqrt();
        let r1 = r - root;
        let r2 = r + root;
        let c2 = (velocity - r1 * distance) / (r2 - r1);
        let c1 = distance - c2;
        let a = (r1 * t).exp();
        let b = (r2 * t).exp();
        (c1 * a + c2 * b, c1 * r1 * a + c2 * r2 * b)
    } else if ratio < 1.0 {
        let w = omega * (1.0 - ratio * ratio).sqrt();
        let c2 = (velocity - r * distance) / w;
        let (sin, cos) = (w * t).sin_cos();
        let exp = (r * t).exp();
        let wave = distance * cos + c2 * sin;
        (
            exp * wave,
            exp * (c2 * w * cos - distance * w * sin + r * wave),
        )
    } else {
        let c2 = velocity - r * distance;
        let exp = (r * t).exp();
        (
            (distance + c2 * t) * exp,
            (r * (distance + c2 * t) + c2) * exp,
        )
    };
    (end + x, dx)
}
