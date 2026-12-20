//! Wolf RPG event interpreter: variables, common-event call stack, parallel
//! threads and wait/yield. Emits effects through traits; no rendering.

mod text;
mod value;
mod vars;

pub use text::expand;
pub use value::{DbKind, Ref};
pub use vars::{Ctx, Dbs, SelfBank, Vars};
