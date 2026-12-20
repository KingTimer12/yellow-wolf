//! Wolf RPG project data (Game.dat, databases, CommonEvent.dat, TileSetData.dat,
//! maps `.mps`) as owned domain types with decoded text.
//!
//! Decryption, decompression and the binary formats come from the `fenriir` crate;
//! this crate converts its borrowed views into plain types. No file I/O: callers pass bytes.

mod command;
mod common_event;
mod database;
mod error;
mod event_meta;
mod game_info;
mod map;
mod project;
pub mod text;
mod tileset;

pub use command::{Command, MoveRoute, RouteStep};
pub use common_event::CommonEvent;
pub use database::{Database, DbField, DbRow, DbType, DbValue};
pub use error::DataError;
pub use event_meta::{CeTrigger, Condition, PageTrigger};
pub use game_info::GameInfo;
pub use tileset::TileSet;
pub use map::{EventPage, Map, MapEvent};
pub use project::{Project, StartPos};
