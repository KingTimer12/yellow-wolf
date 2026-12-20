/// Where the map's top-left corner goes on screen so that `focus` (map pixels) is
/// centered, without showing past the map's edges. A map smaller than the screen on
/// an axis is centered on that axis.
pub fn origin(focus: (i32, i32), map: (u32, u32), screen: (u32, u32)) -> (i32, i32) {
    let axis = |focus: i32, map: u32, screen: u32| {
        let (map, screen) = (map as i32, screen as i32);
        if map <= screen { (screen - map) / 2 } else { (screen / 2 - focus).clamp(screen - map, 0) }
    };
    (axis(focus.0, map.0, screen.0), axis(focus.1, map.1, screen.1))
}

#[cfg(test)]
mod tests {
    use super::origin;

    #[test]
    fn centers_on_focus_inside_big_map() {
        assert_eq!(origin((500, 400), (2000, 2000), (640, 480)), (-180, -160));
    }

    #[test]
    fn clamps_at_map_edges() {
        assert_eq!(origin((10, 10), (2000, 2000), (640, 480)), (0, 0));
        assert_eq!(origin((1990, 1990), (2000, 2000), (640, 480)), (-1360, -1520));
    }

    #[test]
    fn small_map_is_centered() {
        assert_eq!(origin((10, 10), (320, 200), (640, 480)), (160, 140));
    }
}
