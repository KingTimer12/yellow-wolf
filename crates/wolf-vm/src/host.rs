//! What the interpreter needs from the game around it.

use bitflags::bitflags;

use crate::effects::{PictureCmd, Transfer};
use crate::sound::{Channel, SoundCmd};

bitflags! {
    /// Keys as events see them.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct Keys: u8 {
        const UP = 1;
        const DOWN = 1 << 1;
        const LEFT = 1 << 2;
        const RIGHT = 1 << 3;
        const CONFIRM = 1 << 4;
        const CANCEL = 1 << 5;
        const SUB = 1 << 6;
    }
}

/// How a choice window closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceResult {
    Picked(usize),
    Cancel,
}

/// Effects and queries the interpreter sends to the runtime. Every method has a do-nothing
/// default so tests implement only what they observe.
pub trait Host {
    /// Keys held down now.
    fn keys(&self) -> Keys {
        Keys::empty()
    }
    /// Keys that went down this tick.
    fn keys_pressed(&self) -> Keys {
        Keys::empty()
    }
    fn picture(&mut self, _cmd: PictureCmd) {}
    /// Picture property for `SetVariable+` (0 x, 1 y, 2 width, 3 height, ...).
    fn picture_info(&self, _num: i32, _field: u32) -> i32 {
        0
    }
    fn message(&mut self, _text: String) {}
    fn message_open(&self) -> bool {
        false
    }
    fn choices(&mut self, _items: Vec<String>, _cancel: bool) {}
    fn choice_result(&mut self) -> Option<ChoiceResult> {
        None
    }
    fn transfer(&mut self, _t: Transfer) {}
    fn sound(&mut self, _cmd: SoundCmd) {}
    /// Playback position of the BGM or BGS, in milliseconds.
    fn sound_position(&self, _channel: Channel) -> i32 {
        0
    }
    fn quit(&mut self) {}
}
