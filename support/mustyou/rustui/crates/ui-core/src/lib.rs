#[cfg(feature = "runtime")]
mod widget_kind;
#[cfg(feature = "runtime")]
pub use widget_kind::WidgetKind;
#[cfg(feature = "runtime")]
pub mod flow;
#[cfg(feature = "runtime")]
pub mod model;
#[cfg(feature = "runtime")]
pub mod motion;
#[cfg(not(feature = "runtime"))]
#[path = "spring.rs"]
pub mod motion;
#[cfg(feature = "runtime")]
pub mod runtime;
#[cfg(feature = "runtime")]
mod scrollbar;
#[cfg(feature = "runtime")]
pub mod text;

#[cfg(feature = "runtime")]
pub use flow::{
    LocalHistoryId, PopOutcome, Router, Signal, VirtualRowCache, VirtualRows, WindowClass,
};
#[cfg(feature = "runtime")]
pub use model::{
    AbsolutePosition, AttachedSurface, Bounds, ButtonStyle, ButtonVisual, ColorRole, CornerRadii,
    Direction, Key, Layout, MaterialIcon, NodeId, PhysicalShadow, Role, Rotation, Scale,
    ShapeClipBehavior, Size, Source, SurfaceBorder, SurfaceTint, TextFormat, TextOverflow,
    Translation, View, Widget,
};
#[cfg(feature = "runtime")]
pub use motion::{
    KeyedReflow, MotionFrameRecord, ReflowEntry, SharedElementError, SharedElementFrame,
    SharedElementRegistry, SharedElementSpec,
};
#[cfg(feature = "runtime")]
pub use runtime::{Command, Input, KeyInput, NodeSnapshot, Phase, Snapshot, UiError, UiTree};
#[cfg(feature = "runtime")]
pub use scrollbar::{PointerDevice, ScrollbarProfile, ScrollbarSnapshot};
#[cfg(feature = "runtime")]
pub use text::TextEditor;
