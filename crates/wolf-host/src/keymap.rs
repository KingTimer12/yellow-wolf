use winit::keyboard::KeyCode;
use wolf_runtime::Buttons;

/// Keyboard layout of the Wolf RPG player: arrows, Z/Enter/Space, X/Esc, Shift; C opens the menu.
pub fn buttons_for(key: KeyCode) -> Buttons {
    match key {
        KeyCode::ArrowUp => Buttons::UP,
        KeyCode::ArrowDown => Buttons::DOWN,
        KeyCode::ArrowLeft => Buttons::LEFT,
        KeyCode::ArrowRight => Buttons::RIGHT,
        KeyCode::KeyZ | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => Buttons::CONFIRM,
        KeyCode::KeyX | KeyCode::Escape => Buttons::CANCEL,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Buttons::SHIFT,
        KeyCode::KeyC => Buttons::MENU,
        _ => Buttons::empty(),
    }
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;
    use wolf_runtime::Buttons;

    use super::buttons_for;

    #[test]
    fn maps_keys() {
        assert_eq!(buttons_for(KeyCode::ArrowUp), Buttons::UP);
        assert_eq!(buttons_for(KeyCode::ArrowLeft), Buttons::LEFT);
        assert_eq!(buttons_for(KeyCode::KeyZ), Buttons::CONFIRM);
        assert_eq!(buttons_for(KeyCode::Enter), Buttons::CONFIRM);
        assert_eq!(buttons_for(KeyCode::Space), Buttons::CONFIRM);
        assert_eq!(buttons_for(KeyCode::KeyX), Buttons::CANCEL);
        assert_eq!(buttons_for(KeyCode::Escape), Buttons::CANCEL);
        assert_eq!(buttons_for(KeyCode::ShiftLeft), Buttons::SHIFT);
        assert_eq!(buttons_for(KeyCode::KeyC), Buttons::MENU);
        assert_eq!(buttons_for(KeyCode::KeyQ), Buttons::empty());
    }
}
