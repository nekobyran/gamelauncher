//! Flutter InkSparkle shader, adapted from Flutter 3.47.8.
//!
//! Copyright 2014 The Flutter Authors. BSD-3-Clause.
//! See assets/Flutter-Framework-LICENSE.txt.
//! https://github.com/flutter/flutter/blob/737ba8f885dc774b53b442759999a312c9461e4e/packages/flutter/lib/src/material/shaders/ink_sparkle.frag
use kurbo::Point;
use std::f64::consts::PI;

use crate::{FragmentShader, Shader, ShaderSource};

/// Current animation values of the Flutter InkSparkle fragment program.
/// Coordinates, size and radius use local logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct InkSparkleUniforms {
    pub color: [f32; 4],
    pub alpha: f32,
    pub sparkle_alpha: f32,
    pub radius_scale: f32,
    pub center: [f32; 2],
    pub max_radius: f32,
    pub size: [f32; 2],
    pub turbulence_seed: f32,
}

/// Create a reusable shader for one animation frame.
pub fn ink_sparkle_shader(values: InkSparkleUniforms) -> Shader {
    Shader::new(InkSparkle::new(values))
}

#[derive(Debug)]
struct InkSparkle {
    v: InkSparkleUniforms,
    circle: [[f32; 2]; 3],
    rotation: [[f32; 2]; 3],
    phase: f32,
}

impl InkSparkle {
    fn new(v: InkSparkleUniforms) -> Self {
        let phase = f64::from(v.turbulence_seed) + f64::from(v.radius_scale);
        let offset = |base: f64, speed: f64, angle: f64| {
            [
                (base + phase * speed * angle.cos()) as f32,
                (base + phase * speed * angle.sin()) as f32,
            ]
        };
        let rotation = |angle: f64| [angle.cos() as f32, angle.sin() as f32];
        Self {
            v,
            circle: [
                offset(0.75, 0.01, 1.5 * 0.55),
                offset(0.3, -0.0066, 1.5 * 0.45),
                offset(1.5, -0.0066, 1.5 * 0.35),
            ],
            rotation: [
                rotation(phase * PI * 0.0078125 + 1.7 * PI),
                rotation(-phase * PI * 0.0078125 + 2.0 * PI),
                rotation(phase * PI * 0.0078125 + 2.75 * PI),
            ],
            phase: (phase / 1000.0) as f32,
        }
    }

    fn grid(&self, uv: [f32; 2], index: usize, diameter: f32) -> f32 {
        let [x, y] = [uv[0] * 0.8, uv[1] * 0.8];
        let [cx, cy] = self.circle[index];
        let [cos, sin] = self.rotation[index];
        let (x, y) = (cx - x, cy - y);
        // GLSL mat2 columns make the y sine negative in matrix multiplication.
        let (x, y) = (cos * x + sin * y + cx, -sin * x + cos * y + cy);
        let p = [glsl_mod(x, diameter) / 0.8, glsl_mod(y, diameter) / 0.8];
        let cell = diameter / 0.8 * 0.5;
        let radius = 0.65 * cell;
        soft_circle(p, [cell, cell], radius, radius * 50.0)
    }
}

fn glsl_mod(value: f32, divisor: f32) -> f32 {
    value - divisor * (value / divisor).floor()
}

fn fract(value: f32) -> f32 {
    value - value.floor()
}

fn soft_circle(uv: [f32; 2], center: [f32; 2], radius: f32, blur: f32) -> f32 {
    if radius <= 0.0 {
        return 0.0;
    }
    let distance = (uv[0] - center[0]).hypot(uv[1] - center[1]);
    let t = ((distance / radius - (1.0 - blur * 0.5)) / blur).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn triangle_noise(uv: [f32; 2]) -> f32 {
    let (x, y) = (fract(uv[0] * 5.3987), fract(uv[1] * 5.4421));
    let dot = y * (x + 21.5351) + x * (y + 14.3137);
    let xy = (x + dot) * (y + dot);
    fract(xy * 95.4307) + fract(xy * 75.04961) - 1.0
}

fn threshold(value: f32, low: f32, high: f32) -> f32 {
    if value >= low && value < high {
        1.0
    } else {
        0.0
    }
}

impl FragmentShader for InkSparkle {
    fn shade(&self, point: Point) -> [f32; 4] {
        let v = &self.v;
        let p = [point.x as f32, point.y as f32];
        let uv = [p[0] * v.size[0].recip(), p[1] * v.size[1].recip()];
        let density_uv = [
            uv[0] - glsl_mod(p[0], 2.1 / v.size[0]),
            uv[1] - glsl_mod(p[1], 2.1 / v.size[1]),
        ];
        let noise = triangle_noise(density_uv);
        let sine = |offset: f32| (std::f32::consts::PI * (self.phase + offset)).sin();
        let sparkle = (threshold(noise, 0.0, 0.05)
            + threshold(noise + sine(0.35), 0.1, 0.15)
            + threshold(noise + sine(0.7), 0.2, 0.25)
            + threshold(noise + sine(1.05), 0.3, 0.35))
        .clamp(0.0, 1.0)
            * 0.55;
        let (g1, g2, g3) = (
            self.grid(uv, 0, 0.17),
            self.grid(uv, 1, 0.2),
            self.grid(uv, 2, 0.275),
        );
        let turbulence = (0.45 + 0.8 * (g1 * g1 + g2 - g3) * 0.5).clamp(0.0, 1.0);
        let radius = v.max_radius * v.radius_scale;
        let ring = (soft_circle(p, v.center, radius + 0.05 * v.max_radius, 1.0)
            - soft_circle(p, v.center, (radius - 0.05 * v.max_radius).max(0.0), 1.0))
        .clamp(0.0, 1.0);
        let sparkle = sparkle * ring * turbulence * v.sparkle_alpha;
        let alpha = soft_circle(p, v.center, radius, 1.0) * v.alpha * v.color[3];
        [
            v.color[0] * alpha * (1.0 - sparkle) + sparkle,
            v.color[1] * alpha * (1.0 - sparkle) + sparkle,
            v.color[2] * alpha * (1.0 - sparkle) + sparkle,
            alpha * (1.0 - sparkle) + sparkle,
        ]
    }

    fn sksl(&self) -> Option<ShaderSource> {
        let v = &self.v;
        Some(ShaderSource {
            source: include_str!("../assets/ink_sparkle.sksl"),
            uniforms: vec![
                ("u_color", v.color.to_vec()),
                (
                    "u_composite_1",
                    vec![v.alpha, v.sparkle_alpha, 1.0, v.radius_scale],
                ),
                ("u_center", v.center.to_vec()),
                ("u_max_radius", vec![v.max_radius]),
                ("u_resolution_scale", vec![1.0 / v.size[0], 1.0 / v.size[1]]),
                ("u_noise_scale", vec![2.1 / v.size[0], 2.1 / v.size[1]]),
                ("u_noise_phase", vec![self.phase]),
                ("u_circle1", self.circle[0].to_vec()),
                ("u_circle2", self.circle[1].to_vec()),
                ("u_circle3", self.circle[2].to_vec()),
                ("u_rotation1", self.rotation[0].to_vec()),
                ("u_rotation2", self.rotation[1].to_vec()),
                ("u_rotation3", self.rotation[2].to_vec()),
            ],
        })
    }
}
