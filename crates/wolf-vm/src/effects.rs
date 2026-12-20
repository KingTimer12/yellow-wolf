//! Effect commands: pictures, input, messages, transfers. Turned into `Host` calls.

use wolf_data::Command;

use crate::host::{Host, Keys};
use crate::interp::{Flow, Thread, Vm, Wait};
use crate::text::expand;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicOp {
    Show,
    Move,
    Erase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicKind {
    /// An image file; `size` splits it into `size.0 x size.1` cells, `pattern` picks one (1-based).
    File,
    /// Text drawn with the game font; `source` keeps the formatting escapes.
    Text,
    /// A window skin stretched to `size` pixels.
    Window,
}

/// Where `pos` sits on the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Center,
    BottomLeft,
    TopRight,
    BottomRight,
}

/// A picture command, with every value already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureCmd {
    pub op: PicOp,
    pub num: i32,
    /// The command applies to pictures `num..=range_end`.
    pub range_end: Option<i32>,
    /// Frames the change takes.
    pub time: u32,
    pub kind: PicKind,
    pub source: String,
    pub size: (i32, i32),
    pub pattern: i32,
    pub opacity: i32,
    pub pos: (i32, i32),
    /// Percent.
    pub zoom: i32,
    pub anchor: Anchor,
    /// 0 normal, 1 add, 2 subtract, 3 multiply, 15 keep.
    pub blend: u8,
}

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
    pub(crate) fn effect(&mut self, th: &mut Thread, cmd: &Command, ctx: Ctx, host: &mut dyn Host) -> Flow {
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let text = |vm: &mut Vm, i: usize| expand(cmd.strings.get(i).map_or("", String::as_str), &mut vm.vars, &ctx);
        match cmd.code {
            101 => {
                let message = text(self, 0);
                host.message(message);
                th.wait = Wait::Message;
                return Flow::Yield;
            }
            102 => {
                let opts = arg(0);
                let count = (opts & 0x0F) as usize;
                let cancel = (opts >> 4) & 0x0F;
                let items = (0..count).map(|i| text(self, i)).collect();
                host.choices(items, cancel != 1);
                let cancel_as = (cancel >= 2).then(|| cancel as usize - 2);
                th.wait = Wait::Choice { indent: cmd.indent, cancel_as };
                return Flow::Yield;
            }
            123 => {
                let (target, opts) = (arg(0), arg(1));
                if cmd.args.len() != 2 {
                    self.vars.log_once("key-modes".into(), || "input key: keyboard / pad modes not supported".into());
                    self.vars.set_num(&ctx, target, 0);
                } else if opts & 0x80 != 0 {
                    // Answered by a press on a later tick: this tick's press may
                    // already have answered another wait (a menu loops back to its
                    // own wait within the tick).
                    th.wait = Wait::Key { target, opts };
                    return Flow::Yield;
                } else {
                    let code = key_code(host.keys(), opts).unwrap_or(0);
                    self.vars.set_num(&ctx, target, code);
                }
            }
            124 => {
                let header = arg(1);
                let value = match (header >> 12) & 0x0F {
                    3 => Some(self.sound_info(arg(2), &ctx, host)),
                    4 => {
                        let num = self.vars.num(&ctx, arg(2));
                        Some(host.picture_info(num, arg(3)))
                    }
                    kind => {
                        self.vars.log_once(format!("setvar+-{kind}"), || format!("set variable+: kind {kind} not supported"));
                        None
                    }
                };
                if let Some(value) = value {
                    let current = self.vars.num(&ctx, arg(0));
                    let value = match (header >> 8) & 0x0F {
                        1 => current.wrapping_add(value),
                        2 => current.wrapping_sub(value),
                        _ => value,
                    };
                    self.vars.set_num(&ctx, arg(0), value);
                }
            }
            140 => self.sound_command(cmd, &ctx, host),
            130 => {
                let target = arg(0) as i32;
                let t = match target {
                    -10_001 => {
                        let row = self.vars.num(&ctx, arg(1)).max(0) as u32;
                        let cell = |f: u32| 1_300_000_000 + 7_000_000 + row * 100 + f;
                        let (map, x, y) = (self.vars.num(&ctx, cell(0)), self.vars.num(&ctx, cell(1)), self.vars.num(&ctx, cell(2)));
                        Transfer { target: -1, map, x, y }
                    }
                    -1 => Transfer { target, map: self.vars.num(&ctx, arg(3)), x: self.vars.num(&ctx, arg(1)), y: self.vars.num(&ctx, arg(2)) },
                    _ => Transfer { target: self.vars.num(&ctx, arg(0)), map: -1, x: self.vars.num(&ctx, arg(1)), y: self.vars.num(&ctx, arg(2)) },
                };
                host.transfer(t);
            }
            150 => {
                if let Some(pic) = self.picture(cmd, &ctx) {
                    host.picture(pic);
                }
            }
            174 | 175 => host.quit(),
            221 => {
                // No saves yet: every value loads as empty.
                if self.vars.is_text_ref(&ctx, arg(0)) {
                    self.vars.set_text(&ctx, arg(0), String::new());
                } else {
                    self.vars.set_num(&ctx, arg(0), 0);
                }
            }
            code => self.vars.log_once(format!("cmd-{code}"), || format!("event command {code} not implemented; skipped")),
        }
        Flow::Next
    }

    fn picture(&mut self, cmd: &Command, ctx: &Ctx) -> Option<PictureCmd> {
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let opts = arg(0);
        let op = match opts & 0x0F {
            0 => PicOp::Show,
            1 => PicOp::Move,
            2 => PicOp::Erase,
            other => {
                self.vars.log_once(format!("pic-op-{other}"), || format!("picture: operation {other} not supported"));
                return None;
            }
        };
        let num = self.vars.num(ctx, arg(1));
        let ranged = (opts >> 24) & 1 != 0;
        let range_end = (ranged && op == PicOp::Erase).then(|| self.vars.num(ctx, arg(cmd.args.len().saturating_sub(1))));
        let (kind, source) = match opts & 0xF0 {
            0x00 => (PicKind::File, cmd.strings.first().cloned().unwrap_or_default()),
            0x10 => (PicKind::File, self.vars.text(ctx, arg(11))),
            0x20 => (PicKind::Text, expand(cmd.strings.first().map_or("", String::as_str), &mut self.vars, ctx)),
            0x30 => (PicKind::Window, cmd.strings.first().cloned().unwrap_or_default()),
            _ => (PicKind::Window, self.vars.text(ctx, arg(11))),
        };
        let anchor = match (opts >> 12) & 0x0F {
            1 => Anchor::Center,
            2 => Anchor::BottomLeft,
            3 => Anchor::TopRight,
            4 => Anchor::BottomRight,
            _ => Anchor::TopLeft,
        };
        let mut n = |i: usize| self.vars.num(ctx, arg(i));
        Some(PictureCmd {
            op,
            num,
            range_end,
            time: n(2).max(0) as u32,
            kind,
            source,
            size: (n(3), n(4)),
            pattern: n(5),
            opacity: n(6),
            pos: (n(7), n(8)),
            zoom: n(9),
            anchor,
            blend: ((opts >> 8) & 0x0F) as u8,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::ChoiceResult;
    use crate::interp::Step;
    use crate::interp::tests::{CTX, c, cs, run_all, vm};

    #[derive(Default)]
    struct Rec {
        pics: Vec<PictureCmd>,
        pressed: Keys,
        messages: Vec<String>,
        open: bool,
        choice: Option<ChoiceResult>,
        transfers: Vec<Transfer>,
        quit: bool,
    }
    impl Host for Rec {
        fn keys_pressed(&self) -> Keys {
            self.pressed
        }
        fn picture(&mut self, cmd: PictureCmd) {
            self.pics.push(cmd);
        }
        fn picture_info(&self, num: i32, field: u32) -> i32 {
            num * 100 + field as i32
        }
        fn message(&mut self, text: String) {
            self.messages.push(text);
            self.open = true;
        }
        fn message_open(&self) -> bool {
            self.open
        }
        fn choice_result(&mut self) -> Option<ChoiceResult> {
            self.choice
        }
        fn transfer(&mut self, t: Transfer) {
            self.transfers.push(t);
        }
        fn quit(&mut self) {
            self.quit = true;
        }
    }

    #[test]
    fn text_picture_is_expanded_and_anchored() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        let cmds = vec![
            c(121, &[1_600_019, 24, 0, 0], 0),
            cs(150, &[0x3020, 5, 30, 1, 1, 1, 255, 1270, 10, 100, 0], &["\\f[\\cself[19]]ab"], 0),
        ];
        run_all(&mut vm, cmds, &mut host);
        let p = &host.pics[0];
        assert_eq!((p.op, p.kind, p.anchor, p.num, p.time), (PicOp::Show, PicKind::Text, Anchor::TopRight, 5, 30));
        assert_eq!((p.source.as_str(), p.pos, p.opacity, p.zoom), ("\\f[24]ab", (1270, 10), 255, 100));
    }

    #[test]
    fn erase_range_uses_last_argument() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        run_all(&mut vm, vec![c(150, &[0x0100_0002, 3, 0, 0, 0, 9], 0)], &mut host);
        assert_eq!((host.pics[0].op, host.pics[0].num, host.pics[0].range_end), (PicOp::Erase, 3, Some(9)));
    }

    #[test]
    fn picture_info_feeds_set_variable_plus() {
        let mut vm = vm(vec![]);
        run_all(&mut vm, vec![c(124, &[2_000_000, 0x4000, 7, 2], 0)], &mut Rec::default());
        assert_eq!(vm.vars.num(&CTX, 2_000_000), 702);
    }

    #[test]
    fn input_key_waits_for_a_press() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        let mut th = Thread::new(vec![c(123, &[2_000_000, 0xF1], 0)].into(), CTX);
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        host.pressed = Keys::CONFIRM;
        assert_eq!(vm.run(&mut th, &mut host), Step::Done);
        assert_eq!(vm.vars.num(&CTX, 2_000_000), 10);
    }

    #[test]
    fn one_press_satisfies_one_key_wait() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        let wait = |var: u32| c(123, &[var, 0xF1], 0);
        let mut th = Thread::new(vec![wait(2_000_000), wait(2_000_001)].into(), CTX);
        host.pressed = Keys::CONFIRM;
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        assert_eq!(vm.vars.num(&CTX, 2_000_000), 10);
        assert_eq!(vm.vars.num(&CTX, 2_000_001), 0, "the same press answered the second wait");
        host.pressed = Keys::CANCEL;
        assert_eq!(vm.run(&mut th, &mut host), Step::Done);
        assert_eq!(vm.vars.num(&CTX, 2_000_001), 11);
    }

    #[test]
    fn message_blocks_until_closed() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        let mut th = Thread::new(vec![cs(101, &[], &["hi \\v[0]"], 0), c(121, &[2_000_001, 1, 0, 0], 0)].into(), CTX);
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        assert_eq!(vm.run(&mut th, &mut host), Step::Waiting);
        host.open = false;
        assert_eq!(vm.run(&mut th, &mut host), Step::Done);
        assert_eq!(host.messages, ["hi 0"]);
        assert_eq!(vm.vars.num(&CTX, 2_000_001), 1);
    }

    fn choice_script() -> Vec<Command> {
        let set = |v: u32| c(121, &[2_000_000, v, 0, 0], 1);
        vec![
            cs(102, &[0x03], &["a", "b", "c"], 0),
            c(401, &[1], 0),
            set(1),
            c(401, &[2], 0),
            set(2),
            c(401, &[3], 0),
            set(3),
            c(421, &[], 0),
            set(9),
            c(499, &[], 0),
        ]
    }

    #[test]
    fn choices_enter_the_picked_branch() {
        for (result, want) in [(ChoiceResult::Picked(1), 2), (ChoiceResult::Cancel, 9)] {
            let mut vm = vm(vec![]);
            let mut host = Rec { choice: Some(result), ..Rec::default() };
            run_all(&mut vm, choice_script(), &mut host);
            assert_eq!(vm.vars.num(&CTX, 2_000_000), want);
        }
    }

    #[test]
    fn transfer_and_quit() {
        let mut vm = vm(vec![]);
        let mut host = Rec::default();
        run_all(&mut vm, vec![c(130, &[u32::MAX, 3, 4, 2, 0], 0), c(175, &[], 0)], &mut host);
        assert_eq!(host.transfers, [Transfer { target: -1, map: 2, x: 3, y: 4 }]);
        assert!(host.quit);
    }

    #[test]
    fn key_codes() {
        assert_eq!(key_code(Keys::UP, 1), Some(8));
        assert_eq!(key_code(Keys::CONFIRM, 1), None);
        assert_eq!(key_code(Keys::CANCEL, 0x20), Some(11));
        assert_eq!(key_code(Keys::LEFT, 7), None);
    }
}
