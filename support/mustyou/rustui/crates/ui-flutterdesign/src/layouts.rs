//! Layout models adapted from FlutterDesign's public grid and adaptive layout
//! APIs. The released baseline is <https://github.com/nekobyran/flutter-design>
//! revision `9f282bf034600a51b8f2a01bbfef5c231a0c6e96` (Apache-2.0); current
//! component behavior is checked against `verification/nav-motion-rebased`.
//! Hosts retain child keys, scrolling, focus and rendering across layout changes.

mod aspect;
pub use aspect::{AppAspectFit, AppAspectRatio};
mod adaptive;
mod collections;
mod grid;
mod selection;

pub use adaptive::*;
pub use collections::*;
pub use grid::*;
pub use selection::*;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GridRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}
impl GridRect {
    pub const fn new(left: f64, top: f64, width: f64, height: f64) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }
    pub fn bottom(self) -> f64 {
        self.top + self.height
    }
    fn lerp(self, other: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self::new(
            mix(self.left, other.left),
            mix(self.top, other.top),
            mix(self.width, other.width),
            mix(self.height, other.height),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GridPadding {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}
impl GridPadding {
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn horizontal(self) -> f64 {
        self.left + self.right
    }
}

mod adaptive_nav_view;
pub use adaptive_nav_view::*;
