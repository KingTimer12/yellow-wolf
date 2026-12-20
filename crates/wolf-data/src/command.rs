use fenriir::rpg::command as fcmd;

use crate::text::decode;

/// One event command, as stored. Meaning is the VM's business.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub code: u32,
    pub args: Vec<u32>,
    pub strings: Vec<String>,
    pub indent: u8,
    pub route: Option<MoveRoute>,
}

/// The movement route a "move" command carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRoute {
    pub flags: u8,
    pub steps: Vec<RouteStep>,
}

/// One step of a movement route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteStep {
    pub id: u8,
    pub args: Vec<u32>,
}

impl Command {
    pub(crate) fn from_fenriir(cmd: &fcmd::Command<'_>, utf8: bool) -> Self {
        Self {
            code: cmd.kind.code(),
            args: cmd.args.clone(),
            strings: cmd.string_args.iter().map(|s| decode(s, utf8)).collect(),
            indent: cmd.indent,
            route: cmd.move_route.as_ref().map(|r| MoveRoute {
                flags: r.flags,
                steps: route_steps(&r.route),
            }),
        }
    }
}

pub(crate) fn route_steps(route: &[fcmd::RouteCommand]) -> Vec<RouteStep> {
    route.iter().map(|s| RouteStep { id: s.id, args: s.args.clone() }).collect()
}
