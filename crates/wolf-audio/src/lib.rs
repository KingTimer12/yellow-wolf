//! Audio output: plays the sound commands of the game with kira (decoding through
//! symphonia: OGG, MP3, WAV; output through cpal).

mod mixer;

pub use mixer::{AudioError, Mixer};
