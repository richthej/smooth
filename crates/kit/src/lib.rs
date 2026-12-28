//! What the programs around the bar are made of: a window of glass, controls, text fields, lists
//! that scroll, menus, and pictures that load in the background.
//!
//! A program implements `App`: it draws itself, says what can be clicked, and reacts. Painting
//! happens only when something changes; whatever moves is handed to the compositor.
pub mod ask;
pub mod drag;
pub mod look;
pub mod menu;
pub mod pics;
pub mod ui;
pub mod win;

pub use look::Look;
pub use menu::Item;
pub use smooth_compose::{Align, Bitmap, Painter, TextStyle};
pub use smooth_core::color::{Color, Palette};
pub use smooth_core::edit::TextBox;
pub use smooth_core::{rect, Rect};
pub use ui::{g, Role, Spot, Ui};
pub use win::{App, Cx, Key, Kind, Mouse, MouseKind, Spec, Waker};
