//! Menu roles derived from material_plus_ui 1.14.0, theme/{oklch,color_scheme}.dart.
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea
//! MIT License
//!
//! Copyright (c) 2026 CDGet (https://cdget.com).
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE

use ui_render::Color;

#[derive(Clone, Copy, Debug)]
pub struct AppMenubarPalette {
    pub primary: Color,
    pub secondary: Color,
    pub ink: Color,
    pub muted: Color,
    pub container: Color,
    pub divider: Color,
}

impl AppMenubarPalette {
    pub fn from_source(seed: [u8; 3], dark: bool) -> Self {
        let [r, g, b] = seed.map(|v| {
            let x = f64::from(v) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).powf(1. / 3.);
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).powf(1. / 3.);
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).powf(1. / 3.);
        let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
        let b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
        let (sin, cos) = b.atan2(a).sin_cos();
        let neutral = |tone, c: f64| rgb(linear(tone, c * cos, c * sin));
        let accent = |fraction: f64| {
            let tone: f64 = if dark { 0.835 } else { 0.496 };
            let grey = tone.powi(3);
            let reach = |channels: [f64; 3]| {
                channels
                    .into_iter()
                    .map(|x| (x.clamp(0., 1.) - grey + 1e-7) / (x - grey + 1e-7))
                    .fold(1., f64::min)
                    .max(0.)
            };
            let c = fraction * reach(linear(tone, a * fraction, b * fraction));
            let channels = linear(tone, a * c, b * c);
            let fit = reach(channels);
            rgb(channels.map(|x| grey + fit * (x - grey)))
        };
        if dark {
            Self {
                primary: accent(0.725),
                secondary: accent(0.287),
                ink: neutral(0.914, 0.0137),
                muted: neutral(0.829, 0.0178),
                container: neutral(0.245, 0.0134),
                divider: neutral(0.398, 0.0174),
            }
        } else {
            Self {
                primary: accent(1.),
                secondary: accent(0.274),
                ink: neutral(0.227, 0.01),
                muted: neutral(0.398, 0.0174),
                container: neutral(0.954, 0.0147),
                divider: neutral(0.829, 0.0178),
            }
        }
    }
}

fn linear(tone: f64, a: f64, b: f64) -> [f64; 3] {
    let l = (tone + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (tone - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (tone - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

fn rgb(channels: [f64; 3]) -> Color {
    let [r, g, b] = channels.map(|v| {
        let v = v.clamp(0., 1.);
        let x = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (x * 255.).round() as u8
    });
    Color::rgb(r, g, b)
}
