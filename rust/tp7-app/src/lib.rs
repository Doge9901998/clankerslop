//! The TP-7 app. The desktop binary and the phone app both run `ui::App`, so they cannot drift apart.
mod audio;
pub mod fonts;
mod lyric;
pub mod platform;
mod rec;
mod store;
pub mod ui;
mod update;

pub use ui::{App, Config, Shared};
