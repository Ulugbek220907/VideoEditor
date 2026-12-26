//! Platform independent video editing engine.
//!
//! * [`model`] - the project (clips, text, shapes, audio) and timeline edits
//! * [`compose`] - renders one frame of a project
//! * [`look`] - filters and colour adjustments
//! * [`motion`] - in / out animations and slow camera moves
//! * [`keys`] - keyframes: places set by hand at moments in time
//! * [`pace`] - speeds and speed curves
//! * [`reverse`] - plays part of a video backwards, as a file of its own
//! * [`beats`] - finds the beat of music
//! * [`sdf`] - the shapes of shape layers and masks
//! * [`split`] - several pictures side by side in one frame
//! * [`text`] - lettering of text layers
//! * [`audio`] - mixes the project's sound
//! * [`fonts`] - fonts of the app, of its users and of the system
//! * [`fx`] - equaliser and sound effects
//! * [`export`] - renders the project to a video or sound file
//! * [`subtitles`] - subtitle files and captions
//! * [`media`] - the decoder / encoder interface a platform implements

pub mod animated;
pub mod alike;
pub mod audio;
pub mod beats;
pub mod bundle;
mod clean;
pub mod compose;
pub mod effects;
pub mod export;
pub mod fonts;
pub mod follow;
pub mod frames;
pub mod fx;
pub mod gif_out;
pub mod hear;
pub mod keys;
pub mod look;
pub mod media;
pub mod mix;
pub mod model;
pub mod montage;
pub mod steady;
pub mod motion;
pub mod pace;
pub mod pauses;
pub mod person;
pub mod readings;
pub mod reverse;
pub mod sdf;
mod shape;
pub mod sounds;
pub mod split;
mod stretch;
pub mod subtitles;
pub mod text;

pub use effects::{Effect, EffectGroup, Moment, EFFECT_SPEED};
pub use keys::{Glide, Key, Keyed, Keys};
pub use mix::Mix;
pub use media::{Frame, MediaBackend};
pub use model::*;
pub use motion::{Anim, Anims, Motion};
pub use split::Split;
pub use shape::spoken_words;
pub use pace::{Curve, Pace, SpeedPoint, MAX_SPEED, MIN_SPEED};
