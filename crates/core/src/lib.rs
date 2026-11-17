//! Platform independent video editing engine.
//!
//! * [`model`] - the project (clips, text, audio) and timeline edits
//! * [`compose`] - renders one frame of a project
//! * [`audio`] - mixes the project's sound
//! * [`export`] - renders the project to a file
//! * [`media`] - the decoder / encoder interface a platform implements

pub mod audio;
pub mod compose;
pub mod export;
pub mod frames;
pub mod media;
pub mod model;

pub use media::{Frame, MediaBackend};
pub use model::*;
