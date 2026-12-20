//! Wolf "value references": one 32-bit number that is either a literal or the address of a
//! variable, a self variable, a database cell, a random number, ...

/// Which of the three databases a reference points into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DbKind {
    User,
    Changeable,
    System,
}

/// A decoded value reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref {
    Literal(i32),
    /// Self variable `slot` (0..=9) of map event `event` on the current map.
    MapSelf { event: u32, slot: u32 },
    /// Self variable of the map event that is running.
    ThisMapSelf(u32),
    /// Self variable (0..=99) of the common event that is running.
    ThisCeSelf(u32),
    /// Self variable of any common event.
    CeSelf { ce: u32, slot: u32 },
    Var(u32),
    Str(u32),
    /// A random number in `0..=n`.
    Random(u32),
    SysVar(u32),
    SysStr(u32),
    Db { db: DbKind, ty: u32, row: u32, field: u32 },
    /// A reference this player does not understand (yet).
    Unknown(i32),
}

impl Ref {
    pub fn decode(raw: u32) -> Ref {
        let v = raw as i32;
        if v <= 999_999 {
            return Ref::Literal(v);
        }
        let u = v as u32;
        match u {
            1_000_000..1_100_000 => Ref::MapSelf { event: (u - 1_000_000) / 10, slot: (u - 1_000_000) % 10 },
            1_100_000..1_100_010 => Ref::ThisMapSelf(u - 1_100_000),
            1_600_000..1_600_100 => Ref::ThisCeSelf(u - 1_600_000),
            2_000_000..3_000_000 => Ref::Var(u - 2_000_000),
            3_000_000..4_000_000 => Ref::Str(u - 3_000_000),
            8_000_000..9_000_000 => Ref::Random(u - 8_000_000),
            9_000_000..9_100_000 => Ref::SysVar(u - 9_000_000),
            9_900_000..10_000_000 => Ref::SysStr(u - 9_900_000),
            15_000_000..1_000_000_000 => Ref::CeSelf { ce: (u - 15_000_000) / 100, slot: (u - 15_000_000) % 100 },
            1_000_000_000..1_100_000_000 => db(DbKind::User, u - 1_000_000_000),
            1_100_000_000..1_200_000_000 => db(DbKind::Changeable, u - 1_100_000_000),
            1_300_000_000..1_400_000_000 => db(DbKind::System, u - 1_300_000_000),
            _ => Ref::Unknown(v),
        }
    }
}

fn db(db: DbKind, off: u32) -> Ref {
    Ref::Db { db, ty: off / 1_000_000, row: (off / 100) % 10_000, field: off % 100 }
}

#[cfg(test)]
mod tests {
    use super::{DbKind, Ref};

    #[test]
    fn literals() {
        assert_eq!(Ref::decode(0), Ref::Literal(0));
        assert_eq!(Ref::decode(999_999), Ref::Literal(999_999));
        assert_eq!(Ref::decode(u32::MAX), Ref::Literal(-1));
        assert_eq!(Ref::decode((-5_000_000i32) as u32), Ref::Literal(-5_000_000));
    }

    #[test]
    fn self_variables() {
        assert_eq!(Ref::decode(1_000_000), Ref::MapSelf { event: 0, slot: 0 });
        assert_eq!(Ref::decode(1_000_123), Ref::MapSelf { event: 12, slot: 3 });
        assert_eq!(Ref::decode(1_100_009), Ref::ThisMapSelf(9));
        assert_eq!(Ref::decode(1_600_005), Ref::ThisCeSelf(5));
        assert_eq!(Ref::decode(1_600_099), Ref::ThisCeSelf(99));
        assert_eq!(Ref::decode(15_000_123), Ref::CeSelf { ce: 1, slot: 23 });
    }

    #[test]
    fn variables_and_strings() {
        assert_eq!(Ref::decode(2_000_000), Ref::Var(0));
        assert_eq!(Ref::decode(2_100_005), Ref::Var(100_005));
        assert_eq!(Ref::decode(3_000_007), Ref::Str(7));
        assert_eq!(Ref::decode(8_000_010), Ref::Random(10));
        assert_eq!(Ref::decode(9_000_074), Ref::SysVar(74));
        assert_eq!(Ref::decode(9_900_003), Ref::SysStr(3));
    }

    #[test]
    fn databases() {
        assert_eq!(
            Ref::decode(1_000_000_000 + 38_000_000 + 4_100 + 5),
            Ref::Db { db: DbKind::User, ty: 38, row: 41, field: 5 }
        );
        assert_eq!(Ref::decode(1_100_000_000 + 2_000_000 + 300), Ref::Db { db: DbKind::Changeable, ty: 2, row: 3, field: 0 });
        assert_eq!(Ref::decode(1_300_000_000 + 7_000_000), Ref::Db { db: DbKind::System, ty: 7, row: 0, field: 0 });
    }

    #[test]
    fn gaps_are_unknown() {
        assert_eq!(Ref::decode(1_600_100), Ref::Unknown(1_600_100));
        assert_eq!(Ref::decode(9_150_000), Ref::Unknown(9_150_000));
        assert_eq!(Ref::decode(1_200_000_000), Ref::Unknown(1_200_000_000));
    }
}
