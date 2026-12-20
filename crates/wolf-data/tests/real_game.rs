//! Tests against a real game, enabled by `WOLF_TEST_GAME=<game folder with loose Data/>`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

fn basic_data(name: &str) -> Option<Vec<u8>> {
    let root = PathBuf::from(std::env::var_os("WOLF_TEST_GAME")?);
    let path = root.join("Data").join("BasicData").join(name);
    Some(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

#[test]
fn game_info_reads_title() {
    let Some(bytes) = basic_data("Game.dat") else { return };
    let info = wolf_data::GameInfo::from_bytes(&bytes).unwrap();
    assert_eq!(info.title, "Monmusu Dice Board");
    assert!(info.utf8);
}

#[test]
fn databases_load() {
    for (dat, project, types, first) in [
        ("DataBase.dat", "DataBase.project", 71, "技能"),
        ("CDataBase.dat", "CDataBase.project", 67, "主人公ステータス"),
        ("SysDatabase.dat", "SysDatabase.project", 28, "マップ設定"),
    ] {
        let (Some(dat), Some(project)) = (basic_data(dat), basic_data(project)) else { return };
        let db = wolf_data::Database::from_bytes(&dat, &project).unwrap();
        assert_eq!(db.types.len(), types);
        assert_eq!(db.types[0].name, first);
        for ty in &db.types {
            for row in &ty.rows {
                assert_eq!(row.values.len(), ty.fields.len(), "type {}", ty.name);
            }
        }
    }
}

#[test]
fn common_events_load() {
    let Some(bytes) = basic_data("CommonEvent.dat") else { return };
    let events = wolf_data::CommonEvent::list_from_bytes(&bytes).unwrap();
    assert_eq!(events.len(), 684);
    assert_eq!(events.iter().map(|e| e.commands.len()).sum::<usize>(), 84_605);
}
