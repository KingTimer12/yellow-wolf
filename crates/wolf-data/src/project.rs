use crate::{CommonEvent, DataError, Database, DbValue, GameInfo, TileSet};

/// Everything in `BasicData` the player needs up front. Maps load on demand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub info: GameInfo,
    pub database: Database,
    pub cdatabase: Database,
    pub sysdatabase: Database,
    pub common_events: Vec<CommonEvent>,
    pub tilesets: Vec<TileSet>,
}

/// Where the hero starts: a map id (row of the system "map settings" table) and a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartPos {
    pub map: u32,
    pub x: u32,
    pub y: u32,
}

/// System database tables at fixed positions in every Wolf project.
const SYS_MAPS: usize = 0;
const SYS_POSITIONS: usize = 7;

impl Project {
    /// The `.mps` path (relative to `Data/`) of map `id`, if it is set.
    pub fn map_file(&self, id: u32) -> Option<&str> {
        let row = self.sysdatabase.types.get(SYS_MAPS)?.rows.get(usize::try_from(id).ok()?)?;
        match row.values.first()? {
            DbValue::Str(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }

    /// The game's initial position (first row of the system position table).
    pub fn start(&self) -> Option<StartPos> {
        let row = self.sysdatabase.types.get(SYS_POSITIONS)?.rows.first()?;
        let int = |i: usize| match row.values.get(i)? {
            DbValue::Int(v) => u32::try_from(*v).ok(),
            DbValue::Str(_) => None,
        };
        Some(StartPos { map: int(0)?, x: int(1)?, y: int(2)? })
    }

    /// Load a project through `read`, which gets Wolf paths such as `BasicData/Game.dat`
    /// and returns the file's bytes, or `None` when it does not exist.
    pub fn load(read: impl Fn(&str) -> Option<Vec<u8>>) -> Result<Self, DataError> {
        let file = |name: &str| {
            let path = format!("BasicData/{name}");
            read(&path).ok_or(DataError::Missing(path))
        };
        let db = |name: &str| Database::from_bytes(&file(&format!("{name}.dat"))?, &file(&format!("{name}.project"))?);
        Ok(Self {
            info: GameInfo::from_bytes(&file("Game.dat")?)?,
            database: db("DataBase")?,
            cdatabase: db("CDataBase")?,
            sysdatabase: db("SysDatabase")?,
            common_events: CommonEvent::list_from_bytes(&file("CommonEvent.dat")?)?,
            tilesets: TileSet::list_from_bytes(&file("TileSetData.dat")?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Project;
    use crate::DataError;

    #[test]
    fn project_missing_file_is_error() {
        let err = Project::load(|_| None).unwrap_err();
        assert!(matches!(err, DataError::Missing(ref p) if p == "BasicData/Game.dat"), "{err}");
    }
}
