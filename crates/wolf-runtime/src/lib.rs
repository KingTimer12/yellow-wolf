//! Game state and software renderer of the player. No window, no audio device:
//! the host feeds [`Buttons`] in and presents the frames this crate draws.

mod camera;
mod charachip;
mod events;
mod files;
mod images;
mod input;
mod message;
mod picture;
mod player;
mod runtime;
mod scene;
mod sound;
mod text;
mod tile;
mod tilemap;

pub use charachip::CharSheet;
pub use files::{Files, normalize};
pub use images::Images;
pub use input::{Buttons, Dir};
pub use picture::Pictures;
pub use runtime::{Runtime, RuntimeError, RuntimeOptions};
pub use scene::{Blend, Draw, Region, Scene, rasterize};
pub use text::{DEFAULT_SIZE, Fonts, TextStyle};
pub use tile::Tile;
pub use tilemap::TileMap;
