//! Platform independent video editing engine.
//!
//! * [`model`] - the project (clips, text, shapes, audio) and timeline edits
//! * [`compose`] - renders one frame of a project
//! * [`look`] - filters and colour adjustments
//! * [`sdf`] - the shapes of shape layers and masks
//! * [`audio`] - mixes the project's sound
//! * [`fx`] - equaliser and sound effects
//! * [`export`] - renders the project to a video or sound file
//! * [`media`] - the decoder / encoder interface a platform implements

pub mod audio;
pub mod compose;
pub mod export;
pub mod frames;
pub mod fx;
pub mod look;
pub mod media;
pub mod model;
pub mod sdf;

pub use media::{Frame, MediaBackend};
pub use model::*;
