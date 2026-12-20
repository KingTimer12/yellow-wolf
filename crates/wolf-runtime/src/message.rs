//! The message window and the choice list events open, drawn as dark
//! translucent boxes (the game's window skin is not used yet).

use tiny_skia::{Paint, Pixmap, PixmapPaint, Rect, Transform};
use wolf_vm::{ChoiceResult, Keys};

use crate::text::{Fonts, TextStyle};

const PAD: f32 = 12.0;

/// A sound the windows make, played from the SE list rows system variables 17..=19 name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiSound {
    Confirm,
    Cursor,
    Cancel,
}

impl UiSound {
    /// The system variable holding the SE list row.
    pub(crate) fn system_var(self) -> u32 {
        match self {
            UiSound::Confirm => 17,
            UiSound::Cursor => 18,
            UiSound::Cancel => 19,
        }
    }
}

struct Choices {
    items: Vec<Option<Pixmap>>,
    cursor: usize,
    cancel: bool,
}

/// Open message and choice windows; the player answers them with keys.
#[derive(Default)]
pub(crate) struct Dialog {
    /// `Some` while a message is open; the inner value is the drawn text.
    message: Option<Option<Pixmap>>,
    choices: Option<Choices>,
    result: Option<ChoiceResult>,
    sound: Option<UiSound>,
}

impl Dialog {
    pub(crate) fn open_message(&mut self, text: &str, fonts: &Fonts) {
        self.message = Some(fonts.render(text, TextStyle::default()));
    }

    pub(crate) fn open_choices(&mut self, items: &[String], cancel: bool, fonts: &Fonts) {
        let items = items.iter().map(|t| fonts.render(t, TextStyle::default())).collect();
        self.choices = Some(Choices { items, cursor: 0, cancel });
        self.result = None;
    }

    pub(crate) fn message_open(&self) -> bool {
        self.message.is_some()
    }

    /// True while the hero has to wait for the player to answer.
    pub(crate) fn is_open(&self) -> bool {
        self.message.is_some() || self.choices.is_some()
    }

    /// The sound the last input made, if any.
    pub(crate) fn take_sound(&mut self) -> Option<UiSound> {
        self.sound.take()
    }

    pub(crate) fn take_result(&mut self) -> Option<ChoiceResult> {
        self.result.take()
    }

    /// Handles keys that went down this tick; returns whether a window used them.
    pub(crate) fn input(&mut self, pressed: Keys) -> bool {
        if let Some(choices) = &mut self.choices {
            let n = choices.items.len().max(1);
            if pressed.contains(Keys::DOWN) {
                choices.cursor = (choices.cursor + 1) % n;
                self.sound = Some(UiSound::Cursor);
            }
            if pressed.contains(Keys::UP) {
                choices.cursor = (choices.cursor + n - 1) % n;
                self.sound = Some(UiSound::Cursor);
            }
            if pressed.contains(Keys::CONFIRM) {
                self.result = Some(ChoiceResult::Picked(choices.cursor));
                self.sound = Some(UiSound::Confirm);
            } else if pressed.contains(Keys::CANCEL) && choices.cancel {
                self.result = Some(ChoiceResult::Cancel);
                self.sound = Some(UiSound::Cancel);
            }
            if self.result.is_some() {
                self.choices = None;
                self.message = None;
            }
            return !pressed.is_empty();
        }
        if self.message.is_some() && pressed.intersects(Keys::CONFIRM | Keys::CANCEL) {
            self.message = None;
            return true;
        }
        false
    }

    pub(crate) fn draw(&self, target: &mut Pixmap) {
        let (w, h) = (target.width() as f32, target.height() as f32);
        if let Some(text) = &self.message {
            let box_h = (h / 4.0).max(PAD * 4.0);
            let top = h - box_h - PAD;
            panel(target, PAD, top, w - PAD * 2.0, box_h);
            if let Some(text) = text {
                blit(target, text, PAD * 2.0, top + PAD);
            }
        }
        if let Some(choices) = &self.choices {
            let line = choices.items.iter().flatten().map(|p| p.height() as f32).fold(24.0, f32::max);
            let width = choices.items.iter().flatten().map(|p| p.width() as f32).fold(64.0, f32::max) + PAD * 2.0;
            let height = line * choices.items.len() as f32 + PAD * 2.0;
            let (left, top) = (w - width - PAD, (h - height) / 2.0);
            panel(target, left, top, width, height);
            let cursor_top = top + PAD + line * choices.cursor as f32;
            highlight(target, left + PAD / 2.0, cursor_top, width - PAD, line);
            for (i, item) in choices.items.iter().enumerate() {
                if let Some(item) = item {
                    blit(target, item, left + PAD, top + PAD + line * i as f32);
                }
            }
        }
    }
}

fn fill(target: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgba: [u8; 4]) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        target.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

fn panel(target: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
    fill(target, x, y, w, h, [16, 16, 32, 200]);
}

fn highlight(target: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
    fill(target, x, y, w, h, [255, 255, 255, 48]);
}

fn blit(target: &mut Pixmap, image: &Pixmap, x: f32, y: f32) {
    target.draw_pixmap(x as i32, y as i32, image.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_move_and_pick() {
        let mut d = Dialog::default();
        d.open_choices(&["a".into(), "b".into(), "c".into()], false, &Fonts::empty());
        assert!(d.input(Keys::UP));
        assert!(!d.input(Keys::CANCEL) || d.take_result().is_none());
        d.input(Keys::CONFIRM);
        assert_eq!(d.take_result(), Some(ChoiceResult::Picked(2)));
        assert!(!d.is_open());
    }

    #[test]
    fn cancel_only_when_allowed() {
        let mut d = Dialog::default();
        d.open_choices(&["a".into()], true, &Fonts::empty());
        d.input(Keys::CANCEL);
        assert_eq!(d.take_result(), Some(ChoiceResult::Cancel));
    }
}
