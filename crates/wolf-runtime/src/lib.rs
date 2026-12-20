//! Game state and software renderer of the player. No window, no audio device:
//! the host feeds [`Buttons`] in and presents the frames this crate draws.

mod charachip;
mod input;
mod tile;

pub use charachip::CharSheet;
pub use input::{Buttons, Dir};
pub use tile::Tile;
