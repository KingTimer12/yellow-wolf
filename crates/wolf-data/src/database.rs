use fenriir::rpg::coder::{Decoded, FileType};
use fenriir::rpg::database::{self as fdb, Value};

use crate::DataError;
use crate::text::decode;

/// A database (`DataBase`, `CDataBase` or `SysDatabase`): the `.project` plus its `.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    pub types: Vec<DbType>,
}

/// One table of a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbType {
    pub name: String,
    pub description: String,
    pub fields: Vec<DbField>,
    pub rows: Vec<DbRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbField {
    pub name: String,
    pub is_string: bool,
}

/// One row; `values` lines up with the type's `fields`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbRow {
    pub name: String,
    pub values: Vec<DbValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbValue {
    Int(i32),
    Str(String),
}

impl Database {
    pub fn from_bytes(dat: &[u8], project: &[u8]) -> Result<Self, DataError> {
        let dat = Decoded::load(dat, FileType::DataBase, None)?;
        let project = Decoded::load(project, FileType::Project, None)?;
        let mut dat_cursor = dat.cursor();
        let db = fdb::Database::parse(&mut dat_cursor, &mut project.cursor(), dat.was_encrypted())?;
        let utf8 = dat_cursor.is_utf8();
        Ok(Self { types: db.types.iter().map(|ty| convert_type(ty, utf8)).collect() })
    }
}

fn convert_type(ty: &fdb::Type<'_>, utf8: bool) -> DbType {
    DbType {
        name: decode(&ty.name, utf8),
        description: decode(&ty.description, utf8),
        fields: ty
            .fields
            .iter()
            .map(|f| DbField { name: decode(&f.name, utf8), is_string: f.is_string() })
            .collect(),
        rows: ty
            .rows
            .iter()
            .map(|row| DbRow {
                name: decode(&row.name, utf8),
                // Wolf reads a disabled field as 0.
                values: ty
                    .fields
                    .iter()
                    .map(|f| match row.get(f) {
                        Some(Value::Int(v)) => DbValue::Int(v.cast_signed()),
                        Some(Value::Str(s)) => DbValue::Str(decode(&s, utf8)),
                        None => DbValue::Int(0),
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::Database;

    #[test]
    fn database_rejects_garbage() {
        assert!(Database::from_bytes(&[1, 2, 3], &[4, 5, 6]).is_err());
    }
}
