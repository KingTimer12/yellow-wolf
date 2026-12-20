//! Effect commands: pictures, input, messages, transfers. Turned into `Host` calls.

use wolf_data::Command;

use crate::host::{Host, Keys};
use crate::interp::{Flow, Thread, Vm};
use crate::vars::Ctx;

/// Move the hero (or an event) to another place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    /// -1 hero, otherwise an event id.
    pub target: i32,
    /// Map id; -1 means the current map.
    pub map: i32,
    pub x: i32,
    pub y: i32,
}

/// A picture command, with every value already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureCmd {}

/// The Wolf key code for `keys` among those `opts` (an input-key command's option word)
/// listens to: down 2, left 4, right 6, up 8, confirm 10, cancel 11, sub 12.
pub(crate) fn key_code(keys: Keys, opts: u32) -> Option<i32> {
    let dirs: &[(Keys, i32)] = match opts & 0x0F {
        1 => &[(Keys::DOWN, 2), (Keys::LEFT, 4), (Keys::RIGHT, 6), (Keys::UP, 8)],
        7 => &[(Keys::DOWN, 2), (Keys::UP, 8)],
        8 => &[(Keys::LEFT, 4), (Keys::RIGHT, 6)],
        _ => &[],
    };
    let buttons = [(0x10, Keys::CONFIRM, 10), (0x20, Keys::CANCEL, 11), (0x40, Keys::SUB, 12)];
    dirs.iter()
        .copied()
        .chain(buttons.iter().filter(|(bit, ..)| opts & bit != 0).map(|&(_, k, code)| (k, code)))
        .find(|(k, _)| keys.contains(*k))
        .map(|(_, code)| code)
}

impl Vm {
    /// Commands that act on the world outside the variables.
    pub(crate) fn effect(&mut self, _th: &mut Thread, cmd: &Command, _ctx: Ctx, _host: &mut dyn Host) -> Flow {
        let code = cmd.code;
        self.vars.log_once(format!("cmd-{code}"), || format!("event command {code} not implemented; skipped"));
        Flow::Next
    }
}
