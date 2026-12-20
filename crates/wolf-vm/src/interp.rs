//! Threads of event commands and the interpreter that runs them.

use std::collections::HashMap;
use std::sync::Arc;

use wolf_data::{CeTrigger, Command, CommonEvent, Project};

use crate::host::Host;
use crate::vars::{Ctx, Dbs, Vars};

/// A list of commands (a page or a common event), shared between threads.
pub type Script = Arc<[Command]>;

/// What a thread did in one `run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Stopped for this tick; call `run` again next tick.
    Waiting,
    /// Finished.
    Done,
}

/// Commands one thread may run in a tick before it is forced to yield.
pub const BUDGET: usize = 100_000;
/// Deepest common event call stack.
pub const MAX_DEPTH: usize = 256;

/// One call level: a script, where it is, and who "this event" is.
pub(crate) struct Frame {
    script: Script,
    pc: usize,
    /// Remaining iterations of counted loops, keyed by the loop command's index.
    loops: HashMap<usize, i32>,
    ctx: Ctx,
    /// Where the caller wants the return value: (target reference, caller context).
    ret: Option<(u32, Ctx)>,
}

impl Frame {
    fn new(script: Script, ctx: Ctx) -> Self {
        Self { script, pc: 0, loops: HashMap::new(), ctx, ret: None }
    }

    /// Advance past the next command at `indent` matching `pred`; stop early at a lower indent.
    fn skip_to(&mut self, indent: u8, mut pred: impl FnMut(&Command) -> bool) {
        while let Some(c) = self.script.get(self.pc) {
            if c.indent < indent {
                return;
            }
            self.pc += 1;
            if c.indent == indent && pred(c) {
                return;
            }
        }
    }

    /// Index of the loop start enclosing `pc - 1`, by bracket matching.
    fn enclosing_loop(&self) -> Option<usize> {
        let mut depth = 0usize;
        for i in (0..self.pc.saturating_sub(1)).rev() {
            match self.script[i].code {
                LOOP_END => depth += 1,
                LOOP | LOOP_TIMES if depth == 0 => return Some(i),
                LOOP | LOOP_TIMES => depth -= 1,
                _ => {}
            }
        }
        None
    }

    /// Next iteration of the loop starting at `start`, or leave it when a counted loop is spent.
    fn continue_loop(&mut self, start: usize, at_end: bool) {
        if self.script[start].code == LOOP_TIMES {
            let left = self.loops.get(&start).copied().unwrap_or(1) - 1;
            if left <= 0 {
                self.loops.remove(&start);
                if !at_end {
                    let indent = self.script[start].indent;
                    self.skip_to(indent, |c| c.code == LOOP_END);
                }
                return;
            }
            self.loops.insert(start, left);
        }
        self.pc = start + 1;
    }
}

/// What a thread is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    None,
    Frames(u32),
    Message,
    Choice { indent: u8, cancel_as: Option<usize> },
    Key { target: u32, opts: u32 },
}

/// One running script with its call stack.
pub struct Thread {
    frames: Vec<Frame>,
    pub(crate) wait: Wait,
}

impl Thread {
    pub fn new(script: Script, ctx: Ctx) -> Self {
        Self { frames: vec![Frame::new(script, ctx)], wait: Wait::None }
    }
    pub fn is_done(&self) -> bool {
        self.frames.is_empty()
    }
}

/// What a command asks of the run loop.
pub(crate) enum Flow {
    Next,
    Yield,
}

const LOOP: u32 = 170;
const BREAK_LOOP: u32 = 171;
const BREAK_EVENT: u32 = 172;
const CONTINUE_LOOP: u32 = 176;
const LOOP_TIMES: u32 = 179;
const LOOP_END: u32 = 498;
const BRANCH_END: u32 = 499;
const CASE: u32 = 401;
const SPECIAL_CASE: u32 = 402;
const ELSE_CASE: u32 = 420;
const CANCEL_CASE: u32 = 421;

/// Wolf comparison operators.
pub fn compare(op: u8, lhs: i32, rhs: i32) -> bool {
    match op & 0x0F {
        0 => lhs > rhs,
        1 => lhs >= rhs,
        2 => lhs == rhs,
        3 => lhs <= rhs,
        4 => lhs < rhs,
        5 => lhs != rhs,
        6 => lhs & rhs != 0,
        _ => false,
    }
}

/// The interpreter: variables, common events and the threads they run in.
pub struct Vm {
    pub vars: Vars,
    commons: HashMap<u32, (Arc<CommonEvent>, Script)>,
    by_name: HashMap<String, u32>,
    /// Running auto / parallel common events, by id.
    running: HashMap<u32, Thread>,
    /// Threads started by "reserve" calls.
    background: Vec<Thread>,
    /// Sound list rows playing on BGM and BGS; -1 when none (or a file plays).
    pub(crate) playing: [i32; 2],
}

impl Vm {
    pub fn new(project: &Project) -> Self {
        let dbs = Dbs {
            user: project.database.clone(),
            changeable: project.cdatabase.clone(),
            system: project.sysdatabase.clone(),
        };
        Self::with_parts(Vars::new(dbs), project.common_events.clone())
    }

    pub fn with_parts(vars: Vars, commons: Vec<CommonEvent>) -> Self {
        let by_name = commons.iter().map(|c| (c.name.clone(), c.id)).collect();
        let commons = commons
            .into_iter()
            .map(|c| {
                let script: Script = c.commands.clone().into();
                (c.id, (Arc::new(c), script))
            })
            .collect();
        Self { vars, commons, by_name, running: HashMap::new(), background: Vec::new(), playing: [-1, -1] }
    }

    /// A thread running common event `id` with no arguments.
    pub fn common_thread(&self, id: u32, ctx: Ctx) -> Option<Thread> {
        let (_, script) = self.commons.get(&id)?;
        Some(Thread::new(script.clone(), Ctx { ce: Some(id), ..ctx }))
    }

    /// One tick of auto / parallel common events and reserved calls. Returns whether an
    /// auto common event is running (which freezes the hero).
    pub fn tick_common(&mut self, host: &mut dyn Host, map: u32) -> bool {
        let mut ids: Vec<u32> = self
            .commons
            .values()
            .filter(|(c, _)| c.trigger != CeTrigger::Call)
            .map(|(c, _)| c.id)
            .collect();
        ids.sort_unstable();
        let mut blocking = false;
        for id in ids {
            let Some((ce, _)) = self.commons.get(&id) else { continue };
            let (trigger, cond) = (ce.trigger, ce.condition);
            if !self.running.contains_key(&id) {
                let ctx = Ctx { ce: Some(id), map, event: None };
                let holds = compare(cond.op, self.vars.num(&ctx, cond.var), self.vars.num(&ctx, cond.value));
                if !holds {
                    continue;
                }
                if let Some(th) = self.common_thread(id, ctx) {
                    self.running.insert(id, th);
                }
            }
            if let Some(mut th) = self.running.remove(&id)
                && self.run(&mut th, host) == Step::Waiting
            {
                blocking |= trigger == CeTrigger::Auto;
                self.running.insert(id, th);
            }
        }
        let mut background = std::mem::take(&mut self.background);
        background.retain_mut(|th| self.run(th, host) == Step::Waiting);
        background.append(&mut self.background);
        self.background = background;
        blocking
    }

    /// Run `th` until it waits or ends.
    pub fn run(&mut self, th: &mut Thread, host: &mut dyn Host) -> Step {
        if !self.resume(th, host) {
            return Step::Waiting;
        }
        let mut budget = BUDGET;
        loop {
            let Some(frame) = th.frames.last_mut() else { return Step::Done };
            let Some(cmd) = frame.script.get(frame.pc).cloned() else {
                self.pop_frame(th);
                continue;
            };
            frame.pc += 1;
            if budget == 0 {
                tracing::warn!("event ran {BUDGET} commands without waiting; yielding");
                return Step::Waiting;
            }
            budget -= 1;
            if let Flow::Yield = self.exec(th, &cmd, host) {
                return if th.is_done() { Step::Done } else { Step::Waiting };
            }
        }
    }

    /// Whether a waiting thread may go on this tick.
    fn resume(&mut self, th: &mut Thread, host: &mut dyn Host) -> bool {
        match th.wait {
            Wait::None => true,
            Wait::Frames(n) if n > 1 => {
                th.wait = Wait::Frames(n - 1);
                false
            }
            Wait::Frames(_) => {
                th.wait = Wait::None;
                true
            }
            Wait::Message => {
                if host.message_open() {
                    return false;
                }
                th.wait = Wait::None;
                true
            }
            Wait::Choice { indent, cancel_as } => {
                let Some(mut result) = host.choice_result() else { return false };
                if let (crate::host::ChoiceResult::Cancel, Some(n)) = (result, cancel_as) {
                    result = crate::host::ChoiceResult::Picked(n);
                }
                th.wait = Wait::None;
                if let Some(frame) = th.frames.last_mut() {
                    choose_branch(frame, indent, result);
                }
                true
            }
            Wait::Key { target, opts } => {
                let ctx = th.frames.last().map(|f| f.ctx).unwrap_or_default();
                match crate::effects::key_code(host.keys_pressed(), opts) {
                    Some(code) => {
                        self.vars.set_num(&ctx, target, code);
                        th.wait = Wait::None;
                        true
                    }
                    None => false,
                }
            }
        }
    }

    fn pop_frame(&mut self, th: &mut Thread) {
        let Some(frame) = th.frames.pop() else { return };
        let (Some((target, caller)), Some(ce)) = (frame.ret, frame.ctx.ce) else { return };
        let Some(slot) = self.commons.get(&ce).and_then(|(c, _)| c.return_var) else { return };
        let ctx = frame.ctx;
        let raw = 1_600_000 + slot;
        if self.vars.is_text_ref(&ctx, raw) {
            let v = self.vars.text(&ctx, raw);
            self.vars.set_text(&caller, target, v);
        } else {
            let v = self.vars.num(&ctx, raw);
            self.vars.set_num(&caller, target, v);
        }
    }

    pub(crate) fn exec(&mut self, th: &mut Thread, cmd: &Command, host: &mut dyn Host) -> Flow {
        let Some(frame) = th.frames.last_mut() else { return Flow::Yield };
        let ctx = frame.ctx;
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        match cmd.code {
            0 | 99 | 103 | 212 | LOOP | BRANCH_END => {}
            106 => {
                let text = crate::text::expand(cmd.strings.first().map_or("", String::as_str), &mut self.vars, &ctx);
                tracing::debug!(target: "wolf_vm::debug_text", "{text}");
            }
            111 => {
                let count = (arg(0) & 0x0F) as usize;
                let conds: Vec<(u32, u32, u8)> =
                    (0..count).map(|i| (arg(1 + 3 * i), arg(2 + 3 * i), arg(3 + 3 * i) as u8)).collect();
                let vars = &mut self.vars;
                select_branch(frame, cmd.indent, |i| {
                    conds.get(i).is_some_and(|&(var, value, op)| compare(op, vars.num(&ctx, var), vars.num(&ctx, value)))
                });
            }
            112 => {
                let count = (arg(0) & 0x0F) as usize;
                let mut next_ref = 1 + count;
                let mut conds = Vec::new();
                for i in 0..count {
                    let packed = arg(1 + i);
                    let var = packed & 0x00FF_FFFF;
                    let top = packed >> 24;
                    let rhs = if top & 1 != 0 {
                        next_ref += 1;
                        self.vars.text(&ctx, arg(next_ref - 1))
                    } else {
                        cmd.strings.get(i).cloned().unwrap_or_default()
                    };
                    let lhs = self.vars.text(&ctx, if var < 1_000_000 { 3_000_000 + var } else { var });
                    conds.push(match top >> 4 {
                        0 => lhs == rhs,
                        1 => lhs != rhs,
                        2 => lhs.contains(&rhs),
                        3 => lhs.starts_with(&rhs),
                        _ => false,
                    });
                }
                select_branch(frame, cmd.indent, |i| conds.get(i).copied().unwrap_or(false));
            }
            CASE | SPECIAL_CASE | ELSE_CASE | CANCEL_CASE => frame.skip_to(cmd.indent, |c| c.code == BRANCH_END),
            LOOP_TIMES => {
                let start = frame.pc - 1;
                let n = self.vars.num(&ctx, arg(0));
                if n <= 0 {
                    frame.skip_to(cmd.indent, |c| c.code == LOOP_END);
                } else {
                    frame.loops.insert(start, n);
                }
            }
            LOOP_END => {
                let start = (0..frame.pc - 1)
                    .rev()
                    .find(|&i| frame.script[i].indent == cmd.indent && matches!(frame.script[i].code, LOOP | LOOP_TIMES));
                if let Some(start) = start {
                    frame.continue_loop(start, true);
                }
                // A loop end ends the tick's work for this iteration only when it waited.
            }
            BREAK_LOOP => {
                if let Some(start) = frame.enclosing_loop() {
                    frame.loops.remove(&start);
                    let indent = frame.script[start].indent;
                    frame.skip_to(indent, |c| c.code == LOOP_END);
                }
            }
            CONTINUE_LOOP => {
                if let Some(start) = frame.enclosing_loop() {
                    frame.continue_loop(start, false);
                }
            }
            213 => {
                let name = cmd.strings.first();
                match frame.script.iter().position(|c| c.code == 212 && c.strings.first() == name) {
                    Some(i) => frame.pc = i + 1,
                    None => tracing::debug!("jump to missing label {name:?}"),
                }
            }
            BREAK_EVENT => frame.pc = frame.script.len(),
            180 => {
                let n = self.vars.num(&ctx, arg(0));
                if n > 0 {
                    th.wait = Wait::Frames(n as u32);
                    return Flow::Yield;
                }
            }
            121 => self.set_variable(&ctx, &cmd.args),
            122 => self.set_string(&ctx, cmd),
            250 => self.database(&ctx, cmd),
            210 | 211 | 300 => return self.call(th, cmd, ctx),
            _ => return self.effect(th, cmd, ctx, host),
        }
        Flow::Next
    }

    fn operand(&mut self, ctx: &Ctx, raw: u32, literal: bool, indirect: bool) -> i32 {
        if literal {
            return raw as i32;
        }
        let v = self.vars.num(ctx, raw);
        if indirect { self.vars.num(ctx, v as u32) } else { v }
    }

    fn set_variable(&mut self, ctx: &Ctx, args: &[u32]) {
        let arg = |i: usize| args.get(i).copied().unwrap_or(0);
        let ops = arg(3);
        let flags = ops & 0xFF;
        let assign = (ops >> 8) & 0x0F;
        let calc = (ops >> 12) & 0x0F;
        let left = self.operand(ctx, arg(1), flags & 0x04 != 0, flags & 0x20 != 0);
        let right = self.operand(ctx, arg(2), flags & 0x08 != 0, flags & 0x40 != 0);
        let value = match calc {
            0 => left.wrapping_add(right),
            1 => left.wrapping_sub(right),
            2 => left.wrapping_mul(right),
            3 => left.checked_div(right).unwrap_or(0),
            4 => left.checked_rem(right).unwrap_or(0),
            5 => left & right,
            6 => {
                let (lo, hi) = (left.min(right), left.max(right));
                lo + self.vars.random(hi - lo)
            }
            0x0F => left,
            other => {
                self.vars.log_once(format!("calc-{other}"), || format!("set variable: calculation {other} not supported"));
                left
            }
        };
        let mut target = arg(0);
        if flags & 0x10 != 0 {
            target = self.vars.num(ctx, target) as u32;
        }
        let end = if args.len() >= 5 { arg(4).max(target) } else { target };
        for t in target..=end.min(target.saturating_add(10_000)) {
            let current = self.vars.num(ctx, t);
            let result = match assign {
                0 => value,
                1 => current.wrapping_add(value),
                2 => current.wrapping_sub(value),
                3 => current.wrapping_mul(value),
                4 => current.checked_div(value).unwrap_or(0),
                5 => current.checked_rem(value).unwrap_or(0),
                6 => current.max(value),
                7 => current.min(value),
                8 => value.wrapping_abs(),
                other => {
                    self.vars.log_once(format!("assign-{other}"), || format!("set variable: assignment {other} not supported"));
                    value
                }
            };
            self.vars.set_num(ctx, t, result);
        }
    }

    fn set_string(&mut self, ctx: &Ctx, cmd: &Command) {
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let flags = arg(1);
        let mut target = arg(0);
        if (flags >> 4) & 0x0F == 1 {
            target = self.vars.num(ctx, target) as u32;
        }
        let source = match flags & 0x0F {
            0 => crate::text::expand(cmd.strings.first().map_or("", String::as_str), &mut self.vars, ctx),
            1 => self.vars.text(ctx, arg(2)),
            2 => self.vars.num(ctx, arg(2)).to_string(),
            other => {
                self.vars.log_once(format!("setstr-{other}"), || format!("set string: content {other} not supported"));
                String::new()
            }
        };
        match (flags >> 8) & 0x0F {
            0 => self.vars.set_text(ctx, target, source),
            1 => {
                let current = self.vars.text(ctx, target);
                self.vars.set_text(ctx, target, current + &source);
            }
            other => self.vars.log_once(format!("setstr-op-{other}"), || format!("set string: operation {other} not supported")),
        }
    }

    fn database(&mut self, ctx: &Ctx, cmd: &Command) {
        use crate::value::DbKind;
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let packed = arg(3);
        let assign = (packed >> 4) & 0x0F;
        let kind = match (packed >> 8) & 0x0F {
            0 => DbKind::Changeable,
            1 => DbKind::System,
            2 => DbKind::User,
            other => {
                self.vars.log_once(format!("db-kind-{other}"), || format!("database command: kind {other} not supported"));
                return;
            }
        };
        if packed & 1 != 0 {
            self.vars.log_once("db-names".into(), || "database command: lookup by name not supported".into());
            return;
        }
        let ty = self.vars.num(ctx, arg(0)).max(0) as u32;
        let row = self.vars.num(ctx, arg(1)).max(0) as u32;
        let field = self.vars.num(ctx, arg(2)).max(0) as u32;
        let base = match kind {
            DbKind::User => 1_000_000_000,
            DbKind::Changeable => 1_100_000_000,
            DbKind::System => 1_300_000_000,
        };
        if ty >= 100 || row >= 10_000 || field >= 100 {
            tracing::debug!("database command: cell {ty}/{row}/{field} out of range");
            return;
        }
        let cell = base + ty * 1_000_000 + row * 100 + field;
        let text = self.vars.dbs.is_text(kind, ty, field);
        let (src, dst) = match (packed >> 12) & 0x0F {
            1 => (cell, arg(4)),
            0 => (arg(4), cell),
            other => {
                self.vars.log_once(format!("db-op-{other}"), || format!("database command: operation {other} not supported"));
                return;
            }
        };
        if text {
            let value = if cmd.args.len() < 5 {
                crate::text::expand(cmd.strings.first().map_or("", String::as_str), &mut self.vars, ctx)
            } else {
                self.vars.text(ctx, src)
            };
            let value = if assign == 1 { self.vars.text(ctx, dst) + &value } else { value };
            self.vars.set_text(ctx, dst, value);
        } else {
            let value = self.vars.num(ctx, src);
            let current = self.vars.num(ctx, dst);
            let value = match assign {
                1 => current.wrapping_add(value),
                2 => current.wrapping_sub(value),
                3 => current.wrapping_mul(value),
                4 => current.checked_div(value).unwrap_or(0),
                5 => current.checked_rem(value).unwrap_or(0),
                6 => current.max(value),
                7 => current.min(value),
                _ => value,
            };
            self.vars.set_num(ctx, dst, value);
        }
    }

    fn call(&mut self, th: &mut Thread, cmd: &Command, ctx: Ctx) -> Flow {
        let arg = |i: usize| cmd.args.get(i).copied().unwrap_or(0);
        let (id, literal_strings) = if cmd.code == 300 {
            let name = cmd.strings.first().cloned().unwrap_or_default();
            let Some(&id) = self.by_name.get(&name) else {
                self.vars.log_once(format!("ce-name-{name}"), || format!("call to unknown common event {name:?}"));
                return Flow::Next;
            };
            (id, cmd.strings.get(1..).unwrap_or(&[]).to_vec())
        } else {
            let mut raw = arg(0);
            if !(500_000..600_000).contains(&raw) {
                raw = self.vars.num(&ctx, raw) as u32;
            }
            if !(500_000..600_000).contains(&raw) {
                self.vars.log_once(format!("call-{raw}"), || format!("call to map event {raw} not supported"));
                return Flow::Next;
            }
            (raw - 500_000, cmd.strings.clone())
        };
        let Some((_, script)) = self.commons.get(&id) else {
            self.vars.log_once(format!("ce-{id}"), || format!("call to missing common event {id}"));
            return Flow::Next;
        };
        let script = script.clone();
        let status = arg(1);
        let nums = (status & 0x0F) as usize;
        let strs = ((status >> 4) & 0x0F) as usize;
        let mut next = 2;
        let mut numbers = Vec::with_capacity(nums);
        for _ in 0..nums {
            numbers.push(self.vars.num(&ctx, arg(next)));
            next += 1;
        }
        let mut texts = Vec::with_capacity(strs);
        for k in 0..strs {
            match literal_strings.get(k).filter(|s| !s.is_empty() || cmd.args.len() <= next) {
                Some(s) => texts.push(crate::text::expand(s, &mut self.vars, &ctx)),
                None => {
                    texts.push(self.vars.text(&ctx, arg(next)));
                    next += 1;
                }
            }
        }
        let ret = (status & 0x0100_0000 != 0).then(|| (arg(cmd.args.len().saturating_sub(1).max(next)), ctx));
        let bank = self.vars.ce_self_mut(id);
        for (slot, v) in numbers.into_iter().enumerate() {
            bank.set_num(slot as u32, v);
        }
        for (k, v) in texts.into_iter().enumerate() {
            bank.set_text(5 + k as u32, v);
        }
        let callee_ctx = Ctx { ce: Some(id), ..ctx };
        if cmd.code == 211 {
            self.background.push(Thread::new(script, callee_ctx));
            return Flow::Next;
        }
        if th.frames.len() > MAX_DEPTH {
            tracing::warn!("common event call stack deeper than {MAX_DEPTH}; call to {id} skipped");
            return Flow::Next;
        }
        let mut frame = Frame::new(script, callee_ctx);
        frame.ret = ret;
        th.frames.push(frame);
        Flow::Next
    }
}

/// Enter the first branch of the construct at `indent` whose case index satisfies `pick`, or
/// its else branch, or leave it.
fn select_branch(frame: &mut Frame, indent: u8, mut pick: impl FnMut(usize) -> bool) {
    let mut case = 0;
    loop {
        let mut landed = None;
        frame.skip_to(indent, |c| {
            let hit = matches!(c.code, CASE | SPECIAL_CASE | ELSE_CASE | CANCEL_CASE | BRANCH_END);
            if hit {
                landed = Some(c.code);
            }
            hit
        });
        match landed {
            None | Some(BRANCH_END) | Some(ELSE_CASE) | Some(CANCEL_CASE) => return,
            Some(_) if pick(case) => return,
            Some(_) => case += 1,
        }
    }
}

/// After a choice window: enter case `n` (401 with arg n+1) or the cancel branch.
pub(crate) fn choose_branch(frame: &mut Frame, indent: u8, result: crate::host::ChoiceResult) {
    use crate::host::ChoiceResult;
    let start = frame.pc;
    let wanted = |c: &Command| match result {
        ChoiceResult::Picked(n) => c.code == CASE && c.args.first().copied() == Some(n as u32 + 1),
        ChoiceResult::Cancel => c.code == CANCEL_CASE,
    };
    while let Some(c) = frame.script.get(frame.pc) {
        if c.indent < indent {
            break;
        }
        frame.pc += 1;
        if c.indent == indent && wanted(c) {
            return;
        }
        if c.indent == indent && c.code == BRANCH_END {
            return;
        }
    }
    frame.pc = start.min(frame.script.len());
}

#[cfg(test)]
pub(crate) mod tests {
    use wolf_data::{CeTrigger, Command, CommonEvent, Condition};

    use super::*;
    use crate::host::Host;
    use crate::vars::tests::db;

    pub(crate) fn c(code: u32, args: &[u32], indent: u8) -> Command {
        Command { code, args: args.to_vec(), strings: vec![], indent, route: None }
    }
    pub(crate) fn cs(code: u32, args: &[u32], strings: &[&str], indent: u8) -> Command {
        Command { code, args: args.to_vec(), strings: strings.iter().map(|s| s.to_string()).collect(), indent, route: None }
    }
    pub(crate) fn ce(id: u32, commands: Vec<Command>) -> CommonEvent {
        let condition = Condition { op: 0, var: 0, value: 0 };
        CommonEvent { id, name: format!("ce{id}"), commands, trigger: CeTrigger::Call, condition, num_args: 0, str_args: 0, return_var: None }
    }
    pub(crate) fn vm(commons: Vec<CommonEvent>) -> Vm {
        Vm::with_parts(Vars::with_seed(Dbs { user: db(), changeable: db(), system: db() }, 1), commons)
    }
    pub(crate) struct NullHost;
    impl Host for NullHost {}

    pub(crate) const CTX: Ctx = Ctx { ce: Some(0), map: 1, event: None };
    const V0: u32 = 2_000_000;
    const V1: u32 = 2_000_001;
    const V2: u32 = 2_000_002;

    /// Run `cmds` as common event 0 until it ends (at most 100 ticks).
    pub(crate) fn run_all(vm: &mut Vm, cmds: Vec<Command>, host: &mut dyn Host) -> usize {
        let mut th = Thread::new(cmds.into(), CTX);
        for tick in 1..=100 {
            if vm.run(&mut th, host) == Step::Done {
                return tick;
            }
        }
        panic!("did not finish");
    }
    fn set(target: u32, v: u32) -> Command {
        c(121, &[target, v, 0, 0], 0)
    }
    fn get(vm: &mut Vm, raw: u32) -> i32 {
        vm.vars.num(&CTX, raw)
    }

    #[test]
    fn if_else_picks_the_matching_branch() {
        let mut vm = vm(vec![]);
        let cmds = vec![
            set(V0, 2),
            c(111, &[0x12, V0, 1, 2, V0, 2, 2], 0), // two cases + else
            c(401, &[1], 0),
            set(V1, 10),
            c(0, &[], 1),
            c(401, &[2], 0),
            set(V1, 20),
            c(0, &[], 1),
            c(420, &[], 0),
            set(V1, 30),
            c(0, &[], 1),
            c(499, &[], 0),
            set(V2, 1),
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!(get(&mut vm, V1), 20);
        assert_eq!(get(&mut vm, V2), 1);
    }

    #[test]
    fn no_case_and_no_else_falls_through() {
        let mut vm = vm(vec![]);
        let cmds = vec![c(111, &[1, V0, 5, 2], 0), c(401, &[1], 0), set(V1, 1), c(499, &[], 0), set(V2, 1)];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!((get(&mut vm, V1), get(&mut vm, V2)), (0, 1));
    }

    #[test]
    fn counted_loop_runs_n_times_and_break_leaves() {
        let mut vm = vm(vec![]);
        let add = |t: u32| c(121, &[t, 1, 0, 0x100], 1); // t += 1
        let cmds = vec![c(179, &[3], 0), add(V0), c(498, &[], 0), c(170, &[], 0), add(V1), c(111, &[1, V1, 4, 2], 1), c(401, &[1], 1), c(171, &[], 2), c(499, &[], 1), c(498, &[], 0)];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!((get(&mut vm, V0), get(&mut vm, V1)), (3, 4));
    }

    #[test]
    fn continue_restarts_the_loop() {
        let mut vm = vm(vec![]);
        let cmds = vec![
            c(179, &[3], 0),
            c(121, &[V0, 1, 0, 0x100], 1),
            c(176, &[], 1),
            c(121, &[V1, 1, 0, 0x100], 1),
            c(498, &[], 0),
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!((get(&mut vm, V0), get(&mut vm, V1)), (3, 0));
    }

    #[test]
    fn jump_to_label() {
        let mut vm = vm(vec![]);
        let cmds = vec![cs(213, &[], &["end"], 0), set(V0, 1), cs(212, &[], &["end"], 0), set(V1, 1)];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!((get(&mut vm, V0), get(&mut vm, V1)), (0, 1));
    }

    #[test]
    fn wait_spends_ticks() {
        let mut vm = vm(vec![]);
        assert_eq!(run_all(&mut vm, vec![c(180, &[3], 0), set(V0, 1)], &mut NullHost), 4);
        assert_eq!(run_all(&mut vm, vec![c(180, &[0], 0)], &mut NullHost), 1);
    }

    #[test]
    fn break_event_ends_the_script() {
        let mut vm = vm(vec![]);
        run_all(&mut vm, vec![c(172, &[], 0), set(V0, 1)], &mut NullHost);
        assert_eq!(get(&mut vm, V0), 0);
    }

    #[test]
    fn set_variable_operators() {
        let mut vm = vm(vec![]);
        let op = |assign: u32, calc: u32| (calc << 12) | (assign << 8);
        let cmds = vec![
            c(121, &[V0, 7, 2, op(0, 0)], 0),  // 9
            c(121, &[V0, 3, 0, op(2, 0)], 0),  // 6
            c(121, &[V0, 4, 0, op(3, 0)], 0),  // 24
            c(121, &[V0, 5, 0, op(5, 0)], 0),  // 4
            c(121, &[V0, 9, 0, op(7, 0)], 0),  // max-bound: min(4, 9)? -> see docs: upper bound 9 keeps 4
            c(121, &[V1, 7, 2, op(0, 1)], 0),  // 5
            c(121, &[V1, 7, 2, op(1, 2)], 0),  // += 14 -> 19
            c(121, &[V1, 7, 0, op(4, 3)], 0),  // /= (7/0 = 0) -> 0
            c(121, &[V2, 1600, 3, op(0, 3)], 0), // 533
            c(121, &[V2, 0xFFFF_FFF6, 0, op(8, 0)], 0), // abs(-10)
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!((get(&mut vm, V0), get(&mut vm, V1), get(&mut vm, V2)), (4, 0, 10));
    }

    #[test]
    fn set_variable_reads_references_and_ranges() {
        let mut vm = vm(vec![]);
        let cmds = vec![set(V0, 5), c(121, &[V1, V0, 1, 0], 0), c(121, &[2_000_010, 7, 0, 0, 2_000_012], 0)];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!(get(&mut vm, V1), 6);
        assert_eq!((get(&mut vm, 2_000_010), get(&mut vm, 2_000_012), get(&mut vm, 2_000_013)), (7, 7, 0));
    }

    #[test]
    fn set_string_literal_append_and_number() {
        let mut vm = vm(vec![]);
        let cmds = vec![
            set(V0, 42),
            cs(122, &[3_000_000, 0], &["ab"], 0),
            cs(122, &[3_000_000, 0x100], &["\\v[0]"], 0),
            c(122, &[3_000_001, 2, V0], 0),
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!(vm.vars.text(&CTX, 3_000_000), "ab42");
        assert_eq!(vm.vars.text(&CTX, 3_000_001), "42");
    }

    #[test]
    fn database_read_and_write() {
        let mut vm = vm(vec![]);
        let cmds = vec![
            c(250, &[0, 1, 1, 0x1200, 1_600_005], 0), // read user 0/1/1 -> cself5
            c(250, &[0, 0, 0, 0x0000, 77], 0),        // write changeable 0/0/0 = 77
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!(vm.vars.text(&CTX, 1_600_005), "b");
        assert_eq!(vm.vars.num(&CTX, 1_100_000_000), 77);
    }

    #[test]
    fn call_passes_arguments_and_returns() {
        let mut callee = ce(5, vec![c(121, &[1_600_020, 1_600_000, 1_600_001, 0], 0), cs(122, &[1_600_006, 1, 1_600_005], &[], 0)]);
        callee.return_var = Some(20);
        let mut vm = vm(vec![ce(0, vec![]), callee]);
        let cmds = vec![
            cs(122, &[3_000_000, 0], &["txt"], 0),
            c(210, &[500_005, 0x0100_0012, 3, 4, 3_000_000, V0], 0),
        ];
        run_all(&mut vm, cmds, &mut NullHost);
        assert_eq!(get(&mut vm, V0), 7);
        assert_eq!(vm.vars.text(&Ctx { ce: Some(5), ..CTX }, 1_600_006), "txt");
    }

    #[test]
    fn call_by_name_with_literal_string() {
        let callee = ce(5, vec![cs(122, &[3_000_009, 1, 1_600_005], &[], 0)]);
        let mut vm = vm(vec![callee]);
        run_all(&mut vm, vec![cs(300, &[0, 0x10], &["ce5", "lit"], 0)], &mut NullHost);
        assert_eq!(vm.vars.text(&CTX, 3_000_009), "lit");
    }

    #[test]
    fn recursion_is_capped() {
        let mut vm = vm(vec![ce(1, vec![c(121, &[V0, 1, 0, 0x100], 0), c(210, &[500_001, 0], 0)])]);
        run_all(&mut vm, vec![c(210, &[500_001, 0], 0)], &mut NullHost);
        assert_eq!(get(&mut vm, V0), MAX_DEPTH as i32);
    }

    #[test]
    fn endless_loop_yields() {
        let mut vm = vm(vec![]);
        let mut th = Thread::new(vec![c(170, &[], 0), c(498, &[], 0)].into(), CTX);
        assert_eq!(vm.run(&mut th, &mut NullHost), Step::Waiting);
    }

    #[test]
    fn auto_common_event_runs_when_its_condition_holds() {
        let mut auto = ce(2, vec![c(121, &[V1, 1, 0, 0x100], 0), set(V0, 0)]);
        auto.trigger = CeTrigger::Auto;
        auto.condition = Condition { op: 2 /* == */, var: V0, value: 1 };
        let mut vm = vm(vec![auto]);
        vm.tick_common(&mut NullHost, 1);
        assert_eq!(get(&mut vm, V1), 0);
        vm.vars.set_num(&CTX, V0, 1);
        vm.tick_common(&mut NullHost, 1);
        vm.tick_common(&mut NullHost, 1);
        assert_eq!(get(&mut vm, V1), 1);
    }
}
