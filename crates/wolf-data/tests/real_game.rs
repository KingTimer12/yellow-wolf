//! Tests against a real game, enabled by `WOLF_TEST_EXTRACTED=<extracted game folder (loose Data/)>`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

fn basic_data(name: &str) -> Option<Vec<u8>> {
    let root = PathBuf::from(std::env::var_os("WOLF_TEST_EXTRACTED")?);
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

#[test]
fn all_maps_load() {
    let Some(root) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let dir = PathBuf::from(root).join("Data").join("MapData");
    let mut count = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mps")) {
            continue;
        }
        let map = wolf_data::Map::from_bytes(&std::fs::read(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!map.layers.is_empty(), "{}", path.display());
        for layer in &map.layers {
            assert_eq!(layer.len(), (map.width * map.height) as usize);
        }
        count += 1;
    }
    assert_eq!(count, 31);
}

#[test]
fn tilesets_load() {
    let Some(bytes) = basic_data("TileSetData.dat") else { return };
    let sets = wolf_data::TileSet::list_from_bytes(&bytes).unwrap();
    assert_eq!(sets.len(), 10);
    assert_eq!(sets[0].name, "Maou_Castle");
    assert_eq!(sets[0].base_image, "MapChip/maou_castle00.png");
    assert_eq!(sets[0].autotiles.len(), 31);
    for set in &sets {
        assert_eq!(set.tags.len(), set.flags.len());
    }
}

#[test]
fn project_loads() {
    let Some(root) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let data = PathBuf::from(root).join("Data");
    let project = wolf_data::Project::load(|path| std::fs::read(data.join(path)).ok()).unwrap();
    assert_eq!(project.info.title, "Monmusu Dice Board");
    assert_eq!(project.common_events.len(), 684);
    assert_eq!(project.sysdatabase.types.len(), 28);
    assert_eq!(project.tilesets.len(), 10);
}

#[test]
fn project_exposes_screen_and_start() {
    let Some(root) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let data = PathBuf::from(root).join("Data");
    let project = wolf_data::Project::load(|path| std::fs::read(data.join(path)).ok()).unwrap();
    assert_eq!(project.info.screen, (1280, 720));
    assert_eq!(project.info.hero_graphic, "");
    assert_eq!(project.start(), Some(wolf_data::StartPos { map: 17, x: 0, y: 0 }));
    let file = project.map_file(17).unwrap();
    assert!(file.ends_with(".mps"), "{file}");
    assert_eq!(project.map_file(9999), None);
}

#[test]
fn title_events_carry_triggers() {
    let Some(bytes) = basic_data("CommonEvent.dat") else { return };
    let events = wolf_data::CommonEvent::list_from_bytes(&bytes).unwrap();
    let title = events.iter().find(|e| e.id == 551).unwrap();
    assert_eq!(title.name, "タイトル画面");
    assert_eq!(title.trigger, wolf_data::CeTrigger::Call);

    let root = PathBuf::from(std::env::var_os("WOLF_TEST_EXTRACTED").unwrap());
    let read = |p: &str| std::fs::read(root.join("Data").join(p)).ok();
    let project = wolf_data::Project::load(read).unwrap();
    let file = project.map_file(17).unwrap();
    let map = wolf_data::Map::from_bytes(&read(file).unwrap()).unwrap();
    let page = &map.events[0].pages[0];
    assert_eq!(page.trigger, wolf_data::PageTrigger::Auto);
    assert!(page.conditions.is_empty());
    assert_eq!(page.commands[0].code, 210);
    assert_eq!(page.commands[0].args[0], 500_551);
}
