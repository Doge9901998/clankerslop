//! TP-7 core: the audio engine (varispeed, reverse, granular pitch shifter, tape motor)
//! and the player logic (playlist, loop modes, cues, A-B loop, wheel / lever / scratch).
//! No UI and no I/O in here, so everything is testable by offline rendering.
pub mod engine;
pub mod player;
pub mod shifter;

pub use engine::{Audio, Engine, Pcm};
pub use player::{LoopMode, Player, Track, WheelMode};
