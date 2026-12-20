use fenriir::rpg::coder::{Decoded, FileType};
use fenriir::rpg::map as fmap;

use crate::command::{RouteStep, route_steps};
use crate::event_meta::decode_page_conditions;
use crate::text::decode;
use crate::{Command, Condition, DataError, PageTrigger};

/// A map from `MapData/*.mps`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    pub tileset_id: u32,
    pub width: u32,
    pub height: u32,
    /// One entry per tile layer, each `width * height` tile ids in file order:
    /// column by column, so tile `(x, y)` is at `x * height + y`.
    pub layers: Vec<Vec<u32>>,
    pub events: Vec<MapEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapEvent {
    pub id: u32,
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub pages: Vec<EventPage>,
}

/// One page of a map event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPage {
    pub graphic: String,
    pub direction: u8,
    pub frame: u8,
    pub opacity: u8,
    pub render_mode: u8,
    pub trigger: PageTrigger,
    /// Enabled start conditions; all must hold for the page to be active.
    pub conditions: Vec<Condition>,
    pub anim_speed: u8,
    pub move_speed: u8,
    pub move_freq: u8,
    pub move_type: u8,
    /// Option bits (0x08 slip through, 0x10 above hero, ...).
    pub flags: u8,
    pub route_flags: u8,
    pub route: Vec<RouteStep>,
    pub commands: Vec<Command>,
    pub collision: (u8, u8),
}

impl Map {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DataError> {
        let decoded = Decoded::load(bytes, FileType::Map, None)?;
        let map = fmap::Map::parse(&mut decoded.cursor())?;
        let utf8 = map.is_utf8;
        Ok(Self {
            tileset_id: map.tileset_id,
            width: map.width,
            height: map.height,
            layers: split_layers(&map)?,
            events: map.events.iter().map(|e| convert_event(e, utf8)).collect(),
        })
    }
}

fn split_layers(map: &fmap::Map<'_>) -> Result<Vec<Vec<u32>>, DataError> {
    let cells = (map.width as usize)
        .checked_mul(map.height as usize)
        .ok_or(DataError::Malformed("map size overflows"))?;
    let layers = map.layers as usize;
    // A map that stores no tile data draws nothing: every layer is empty (tile 0).
    if map.tiles.is_empty() {
        return Ok(vec![vec![0; cells]; layers]);
    }
    let ids: Vec<u32> = map.tiles.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
    if map.tiles.len() % 4 != 0 || Some(ids.len()) != cells.checked_mul(layers) {
        return Err(DataError::Malformed("map tile data does not match its size"));
    }
    if cells == 0 {
        return Ok(vec![Vec::new(); layers]);
    }
    Ok(ids.chunks(cells).map(<[u32]>::to_vec).collect())
}

fn convert_event(event: &fmap::Event<'_>, utf8: bool) -> MapEvent {
    MapEvent {
        id: event.id,
        name: decode(&event.name, utf8),
        x: event.x,
        y: event.y,
        pages: event
            .pages
            .iter()
            .map(|p| convert_page(p, utf8))
            .collect(),
    }
}

fn convert_page(p: &fmap::Page<'_>, utf8: bool) -> EventPage {
    let (trigger, conditions) = decode_page_conditions(&p.conditions);
    let movement = |i: usize| p.movement.get(i).copied().unwrap_or(0);
    EventPage {
        graphic: decode(&p.graphic_name, utf8),
        direction: p.graphic_direction,
        frame: p.graphic_frame,
        opacity: p.graphic_opacity,
        render_mode: p.graphic_render_mode,
        trigger,
        conditions,
        anim_speed: movement(0),
        move_speed: movement(1),
        move_freq: movement(2),
        move_type: movement(3),
        flags: p.flags,
        route_flags: p.route_flags,
        route: route_steps(&p.route),
        commands: p.commands.iter().map(|c| Command::from_fenriir(c, utf8)).collect(),
        collision: (p.collision_width, p.collision_height),
    }
}

#[cfg(test)]
mod tests {
    use super::Map;

    #[test]
    fn map_rejects_garbage() {
        assert!(Map::from_bytes(&[1, 2, 3]).is_err());
    }
}
