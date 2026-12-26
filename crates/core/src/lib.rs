//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod agents;
pub mod calc;
pub mod codes;
pub mod config;
pub mod convert;
pub mod date;
pub mod edit;
pub mod feeds;
pub mod genie;
pub mod i18n;
pub mod ics;
pub mod layout;
pub mod lyrics;
pub mod mouse;
pub mod quickadd;
pub mod release;
pub mod removal;
pub mod search;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod toast;
pub mod tokens;
pub mod usage;
pub mod voice;
pub mod widgets;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Smooth";
