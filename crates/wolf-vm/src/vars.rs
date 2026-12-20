//! Every piece of game state an event can read or write through a value reference.

use std::collections::{HashMap, HashSet};

use wolf_data::{Database, DbValue};

use crate::value::{DbKind, Ref};

/// Who "this event" is while a command runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ctx {
    /// The common event running, if any.
    pub ce: Option<u32>,
    /// The current map id.
    pub map: u32,
    /// The map event running, if any.
    pub event: Option<u32>,
}

/// Common event self variables: 100 slots, of which 5..=9 hold text.
#[derive(Debug, Clone)]
pub struct SelfBank {
    nums: [i32; 100],
    texts: [String; 5],
}

impl Default for SelfBank {
    fn default() -> Self {
        Self { nums: [0; 100], texts: Default::default() }
    }
}

impl SelfBank {
    pub fn is_text(slot: u32) -> bool {
        (5..=9).contains(&slot)
    }
    pub fn num(&self, slot: u32) -> i32 {
        self.nums.get(slot as usize).copied().unwrap_or(0)
    }
    pub fn set_num(&mut self, slot: u32, v: i32) {
        if let Some(n) = self.nums.get_mut(slot as usize) {
            *n = v;
        }
    }
    pub fn text(&self, slot: u32) -> &str {
        slot.checked_sub(5).and_then(|i| self.texts.get(i as usize)).map_or("", String::as_str)
    }
    pub fn set_text(&mut self, slot: u32, v: String) {
        if let Some(t) = slot.checked_sub(5).and_then(|i| self.texts.get_mut(i as usize)) {
            *t = v;
        }
    }
}

/// The three databases, mutable while the game runs.
#[derive(Debug, Clone)]
pub struct Dbs {
    pub user: Database,
    pub changeable: Database,
    pub system: Database,
}

impl Dbs {
    fn db(&self, kind: DbKind) -> &Database {
        match kind {
            DbKind::User => &self.user,
            DbKind::Changeable => &self.changeable,
            DbKind::System => &self.system,
        }
    }
    fn db_mut(&mut self, kind: DbKind) -> &mut Database {
        match kind {
            DbKind::User => &mut self.user,
            DbKind::Changeable => &mut self.changeable,
            DbKind::System => &mut self.system,
        }
    }
    /// The cell, if the type, row and field exist.
    pub fn get(&self, kind: DbKind, ty: u32, row: u32, field: u32) -> Option<&DbValue> {
        self.db(kind).types.get(ty as usize)?.rows.get(row as usize)?.values.get(field as usize)
    }
    pub fn get_mut(&mut self, kind: DbKind, ty: u32, row: u32, field: u32) -> Option<&mut DbValue> {
        self.db_mut(kind).types.get_mut(ty as usize)?.rows.get_mut(row as usize)?.values.get_mut(field as usize)
    }
    /// Whether the field holds text.
    pub fn is_text(&self, kind: DbKind, ty: u32, field: u32) -> bool {
        self.db(kind).types.get(ty as usize).and_then(|t| t.fields.get(field as usize)).is_some_and(|f| f.is_string)
    }
}

/// The variable store.
pub struct Vars {
    vars: HashMap<u32, i32>,
    strs: HashMap<u32, String>,
    sys_vars: HashMap<u32, i32>,
    sys_strs: HashMap<u32, String>,
    map_self: HashMap<(u32, u32), [i32; 10]>,
    ce_self: HashMap<u32, SelfBank>,
    pub dbs: Dbs,
    rng: fastrand::Rng,
    logged: HashSet<String>,
}

impl Vars {
    pub fn new(dbs: Dbs) -> Self {
        Self::with_seed(dbs, fastrand::u64(..))
    }
    pub fn with_seed(dbs: Dbs, seed: u64) -> Self {
        Self {
            vars: HashMap::new(),
            strs: HashMap::new(),
            // Volume corrections (BGM, BGS, SE) start at 100%.
            sys_vars: HashMap::from([(100, 100), (101, 100), (102, 100)]),
            sys_strs: HashMap::new(),
            map_self: HashMap::new(),
            ce_self: HashMap::new(),
            dbs,
            rng: fastrand::Rng::with_seed(seed),
            logged: HashSet::new(),
        }
    }

    /// Resolve "this event" references against `ctx`; `None` when there is no such event.
    fn resolve(ctx: &Ctx, r: Ref) -> Option<Ref> {
        match r {
            Ref::ThisCeSelf(slot) => ctx.ce.map(|ce| Ref::CeSelf { ce, slot }),
            Ref::ThisMapSelf(slot) => ctx.event.map(|event| Ref::MapSelf { event, slot }),
            other => Some(other),
        }
    }

    fn unresolved(&mut self, raw: u32) {
        self.log_once(format!("ref-{raw}"), || format!("value reference {raw} has no target here; using 0"));
    }

    pub fn num(&mut self, ctx: &Ctx, raw: u32) -> i32 {
        let Some(r) = Self::resolve(ctx, Ref::decode(raw)) else {
            self.unresolved(raw);
            return 0;
        };
        match r {
            Ref::Literal(v) => v,
            Ref::Var(i) => self.vars.get(&i).copied().unwrap_or(0),
            Ref::SysVar(i) => self.sys_vars.get(&i).copied().unwrap_or(0),
            Ref::Random(n) => self.random(n as i32),
            Ref::MapSelf { event, slot } => {
                self.map_self.get(&(ctx.map, event)).and_then(|b| b.get(slot as usize)).copied().unwrap_or(0)
            }
            Ref::CeSelf { ce, slot } => self.ce_self.get(&ce).map_or(0, |b| b.num(slot)),
            Ref::Db { db, ty, row, field } => match self.dbs.get(db, ty, row, field) {
                Some(DbValue::Int(v)) => *v,
                _ => 0,
            },
            Ref::Str(_) | Ref::SysStr(_) | Ref::ThisCeSelf(_) | Ref::ThisMapSelf(_) => 0,
            Ref::Unknown(_) => {
                self.log_once(format!("unknown-{raw}"), || format!("value reference {raw} is not supported; using 0"));
                0
            }
        }
    }

    pub fn set_num(&mut self, ctx: &Ctx, raw: u32, v: i32) {
        let Some(r) = Self::resolve(ctx, Ref::decode(raw)) else {
            self.unresolved(raw);
            return;
        };
        match r {
            Ref::Var(i) => {
                self.vars.insert(i, v);
            }
            Ref::SysVar(i) => {
                self.sys_vars.insert(i, v);
            }
            Ref::MapSelf { event, slot } => {
                if let Some(cell) = self.map_self.entry((ctx.map, event)).or_default().get_mut(slot as usize) {
                    *cell = v;
                }
            }
            Ref::CeSelf { ce, slot } => self.ce_self_mut(ce).set_num(slot, v),
            Ref::Db { db, ty, row, field } => {
                if let Some(cell @ DbValue::Int(_)) = self.dbs.get_mut(db, ty, row, field) {
                    *cell = DbValue::Int(v);
                }
            }
            Ref::Str(_) | Ref::SysStr(_) => self.set_text(ctx, raw, v.to_string()),
            _ => self.log_once(format!("write-{raw}"), || format!("cannot write a number to reference {raw}")),
        }
    }

    pub fn text(&mut self, ctx: &Ctx, raw: u32) -> String {
        let Some(r) = Self::resolve(ctx, Ref::decode(raw)) else {
            self.unresolved(raw);
            return String::new();
        };
        match r {
            Ref::Str(i) => self.strs.get(&i).cloned().unwrap_or_default(),
            Ref::SysStr(i) => self.sys_strs.get(&i).cloned().unwrap_or_default(),
            Ref::CeSelf { ce, slot } if SelfBank::is_text(slot) => {
                self.ce_self.get(&ce).map(|b| b.text(slot).to_owned()).unwrap_or_default()
            }
            Ref::Db { db, ty, row, field } => match self.dbs.get(db, ty, row, field) {
                Some(DbValue::Str(s)) => s.clone(),
                Some(DbValue::Int(v)) => v.to_string(),
                None => String::new(),
            },
            _ => self.num(ctx, raw).to_string(),
        }
    }

    pub fn set_text(&mut self, ctx: &Ctx, raw: u32, v: String) {
        let Some(r) = Self::resolve(ctx, Ref::decode(raw)) else {
            self.unresolved(raw);
            return;
        };
        match r {
            Ref::Str(i) => {
                self.strs.insert(i, v);
            }
            Ref::SysStr(i) => {
                self.sys_strs.insert(i, v);
            }
            Ref::CeSelf { ce, slot } if SelfBank::is_text(slot) => self.ce_self_mut(ce).set_text(slot, v),
            Ref::Db { db, ty, row, field } => {
                if let Some(cell) = self.dbs.get_mut(db, ty, row, field) {
                    *cell = match cell {
                        DbValue::Str(_) => DbValue::Str(v),
                        DbValue::Int(_) => DbValue::Int(v.trim().parse().unwrap_or(0)),
                    };
                }
            }
            _ => self.log_once(format!("write-text-{raw}"), || format!("cannot write text to reference {raw}")),
        }
    }

    pub fn is_text_ref(&self, ctx: &Ctx, raw: u32) -> bool {
        match Self::resolve(ctx, Ref::decode(raw)) {
            Some(Ref::Str(_) | Ref::SysStr(_)) => true,
            Some(Ref::CeSelf { slot, .. }) => SelfBank::is_text(slot),
            Some(Ref::Db { db, ty, field, .. }) => self.dbs.is_text(db, ty, field),
            _ => false,
        }
    }
    pub fn ce_self_mut(&mut self, ce: u32) -> &mut SelfBank {
        self.ce_self.entry(ce).or_default()
    }
    /// A random number in `0..=max` (0 when `max <= 0`).
    pub fn random(&mut self, max: i32) -> i32 {
        if max <= 0 { 0 } else { self.rng.i32(0..=max) }
    }
    /// Log `msg` at debug level the first time `key` is seen.
    pub fn log_once(&mut self, key: String, msg: impl FnOnce() -> String) {
        if self.logged.insert(key) {
            tracing::debug!("{}", msg());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use wolf_data::{Database, DbField, DbRow, DbType, DbValue};

    use super::{Ctx, Dbs, Vars};

    /// One database with type 0: fields (num, text), rows ("a", 7) and ("b", 8).
    pub(crate) fn db() -> Database {
        let fields = vec![DbField { name: "n".into(), is_string: false }, DbField { name: "s".into(), is_string: true }];
        let rows = vec![
            DbRow { name: "r0".into(), values: vec![DbValue::Int(7), DbValue::Str("a".into())] },
            DbRow { name: "r1".into(), values: vec![DbValue::Int(8), DbValue::Str("b".into())] },
        ];
        Database { types: vec![DbType { name: "t".into(), description: String::new(), fields, rows }] }
    }

    pub(crate) fn vars() -> Vars {
        Vars::with_seed(Dbs { user: db(), changeable: db(), system: db() }, 1)
    }

    const CE: Ctx = Ctx { ce: Some(3), map: 1, event: Some(2) };

    #[test]
    fn literal_reads_itself_and_ignores_writes() {
        let mut v = vars();
        assert_eq!(v.num(&CE, 42), 42);
        v.set_num(&CE, 42, 5);
        assert_eq!(v.num(&CE, 42), 42);
    }

    #[test]
    fn normal_and_system_variables_round_trip() {
        let mut v = vars();
        v.set_num(&CE, 2_000_010, -3);
        v.set_num(&CE, 9_000_074, 1);
        assert_eq!(v.num(&CE, 2_000_010), -3);
        assert_eq!(v.num(&CE, 9_000_074), 1);
        assert_eq!(v.num(&CE, 2_000_011), 0);
    }

    #[test]
    fn strings_round_trip_and_numbers_read_as_text() {
        let mut v = vars();
        v.set_text(&CE, 3_000_001, "hey".into());
        assert_eq!(v.text(&CE, 3_000_001), "hey");
        assert!(v.is_text_ref(&CE, 3_000_001));
        v.set_num(&CE, 2_000_000, 12);
        assert_eq!(v.text(&CE, 2_000_000), "12");
        assert!(!v.is_text_ref(&CE, 2_000_000));
    }

    #[test]
    fn common_event_self_slots_5_to_9_are_text() {
        let mut v = vars();
        v.set_text(&CE, 1_600_005, "five".into());
        v.set_num(&CE, 1_600_010, 10);
        assert_eq!(v.text(&CE, 1_600_005), "five");
        assert_eq!(v.num(&CE, 1_600_010), 10);
        assert!(v.is_text_ref(&CE, 1_600_009));
        assert!(!v.is_text_ref(&CE, 1_600_004));
        // The same bank seen from outside: common event 3, slot 10.
        assert_eq!(v.num(&CE, 15_000_310), 10);
    }

    #[test]
    fn this_common_event_outside_one_reads_zero() {
        let mut v = vars();
        let none = Ctx { ce: None, map: 1, event: None };
        v.set_num(&none, 1_600_010, 4);
        assert_eq!(v.num(&none, 1_600_010), 0);
    }

    #[test]
    fn map_self_variables_are_per_map_and_event() {
        let mut v = vars();
        v.set_num(&CE, 1_100_003, 9); // this event (2) slot 3
        assert_eq!(v.num(&CE, 1_000_023), 9);
        let other_map = Ctx { map: 2, ..CE };
        assert_eq!(v.num(&other_map, 1_000_023), 0);
    }

    #[test]
    fn database_cells_read_and_write() {
        let mut v = vars();
        let user = |row: u32, field: u32| 1_000_000_000 + row * 100 + field;
        assert_eq!(v.num(&CE, user(1, 0)), 8);
        assert_eq!(v.text(&CE, user(0, 1)), "a");
        assert!(v.is_text_ref(&CE, user(0, 1)));
        v.set_num(&CE, 1_100_000_000 + 100, 55);
        assert_eq!(v.num(&CE, 1_100_000_000 + 100), 55);
        assert_eq!(v.num(&CE, user(9, 0)), 0, "missing row reads 0");
        v.set_num(&CE, user(9, 0), 1);
    }

    #[test]
    fn random_stays_in_range() {
        let mut v = vars();
        for _ in 0..100 {
            let r = v.num(&CE, 8_000_003);
            assert!((0..=3).contains(&r));
        }
    }
}
