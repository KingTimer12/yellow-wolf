use crate::{CommonEvent, DataError, Database, GameInfo, TileSet};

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

impl Project {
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
