//! Independent Rust implementation of the active FlutterDesign Windows
//! backdrop controller and acrylic surface contracts. The local reference is
//! copyright (c) 2026 nekobyran, all rights reserved; its owner requested this
//! port. The public repository <https://github.com/nekobyran/flutter-design>
//! separately identifies Apache-2.0 for its published source.
//!
//! Native requests are explicit and asynchronous. The software material only
//! accepts caller-supplied pixels and never reads the desktop or wallpaper.
//! `WindowsBackdropMaterial` composes its blurred background below child scene
//! content, falls back to child-only painting without a source, and owns the
//! lifecycle of its thumbnail and raster caches.

mod controller;
mod software;

pub use controller::*;
pub use software::*;
