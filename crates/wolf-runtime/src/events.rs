//! Events placed on the current map: which page is active, where they stand,
//! and the thread each one runs.

use wolf_data::{Condition, Map, PageTrigger};
use wolf_vm::{Ctx, Script, Thread, Vars, compare};

use crate::input::Dir;

pub(crate) struct Page {
    pub(crate) trigger: PageTrigger,
    conditions: Vec<Condition>,
    pub(crate) script: Script,
    pub(crate) graphic: String,
    pub(crate) dir: Dir,
    pub(crate) frame: u32,
    /// The hero can walk through it.
    pub(crate) slip: bool,
}

pub(crate) struct Event {
    pub(crate) id: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) pages: Vec<Page>,
    pub(crate) active: Option<usize>,
    pub(crate) thread: Option<Thread>,
    /// The running thread freezes the hero (anything but a parallel page).
    pub(crate) blocking: bool,
}

impl Event {
    pub(crate) fn page(&self) -> Option<&Page> {
        self.pages.get(self.active?)
    }

    pub(crate) fn ctx(&self, map: u32) -> Ctx {
        Ctx { ce: None, map, event: Some(self.id) }
    }

    /// Starts the active page's script unless something already runs here.
    pub(crate) fn start(&mut self, map: u32) {
        if self.thread.is_some() {
            return;
        }
        let Some(page) = self.page() else { return };
        let (blocking, script) = (page.trigger != PageTrigger::Parallel, page.script.clone());
        self.blocking = blocking;
        self.thread = Some(Thread::new(script, self.ctx(map)));
    }
}

/// Wolf's numpad directions (2 down, 4 left, 6 right, 8 up; diagonals face down or up).
fn dir(code: u8) -> Dir {
    match code {
        4 => Dir::Left,
        6 => Dir::Right,
        7..=9 => Dir::Up,
        _ => Dir::Down,
    }
}

pub(crate) fn load(map: &Map) -> Vec<Event> {
    map.events
        .iter()
        .map(|ev| Event {
            id: ev.id,
            x: ev.x as i32,
            y: ev.y as i32,
            pages: ev
                .pages
                .iter()
                .map(|p| Page {
                    trigger: p.trigger,
                    conditions: p.conditions.clone(),
                    script: p.commands.clone().into(),
                    graphic: p.graphic.clone(),
                    dir: dir(p.direction),
                    frame: u32::from(p.frame.min(2)),
                    slip: p.flags & 0x08 != 0,
                })
                .collect(),
            active: None,
            thread: None,
            blocking: false,
        })
        .collect()
}

/// Picks each event's active page: the last one whose conditions all hold.
pub(crate) fn refresh(events: &mut [Event], vars: &mut Vars, map: u32) {
    for ev in events {
        let ctx = ev.ctx(map);
        ev.active = ev
            .pages
            .iter()
            .rposition(|p| p.conditions.iter().all(|c| compare(c.op, vars.num(&ctx, c.var), c.value as i32)));
    }
}

/// True when an event with a solid graphic stands on `(x, y)`.
pub(crate) fn blocks(events: &[Event], x: i32, y: i32) -> bool {
    events.iter().any(|ev| (ev.x, ev.y) == (x, y) && ev.page().is_some_and(|p| !p.graphic.is_empty() && !p.slip))
}
