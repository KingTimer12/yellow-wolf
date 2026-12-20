//! Sounds the events asked for, waiting for the host to play them. No audio device here.

use wolf_vm::{Channel, SoundCmd};

/// Where a looping channel started: tick, start offset (ms) and tempo (%).
#[derive(Debug, Clone, Copy)]
struct Started {
    tick: u64,
    start_ms: i32,
    tempo: i32,
}

/// Sound commands in the order they were given; effects with a delay wait their turn.
#[derive(Debug, Default)]
pub(crate) struct SoundQueue {
    ready: Vec<SoundCmd>,
    /// Ticks left, command.
    delayed: Vec<(u32, SoundCmd)>,
    tick: u64,
    started: [Option<Started>; 2],
}

fn slot(channel: Channel) -> Option<usize> {
    match channel {
        Channel::Bgm => Some(0),
        Channel::Bgs => Some(1),
        Channel::Se => None,
    }
}

impl SoundQueue {
    pub(crate) fn push(&mut self, cmd: SoundCmd) {
        match &cmd {
            SoundCmd::Play(p) => {
                if let Some(i) = slot(p.channel) {
                    self.started[i] = Some(Started { tick: self.tick, start_ms: p.start_ms, tempo: p.tempo });
                }
                if p.delay > 0 {
                    self.delayed.push((p.delay, cmd));
                    return;
                }
            }
            SoundCmd::Stop { channel, .. } => {
                if let Some(i) = slot(*channel) {
                    self.started[i] = None;
                }
            }
        }
        self.ready.push(cmd);
    }

    /// One tick passes: delays count down, the play clock moves.
    pub(crate) fn tick(&mut self) {
        self.tick += 1;
        let mut waiting = Vec::with_capacity(self.delayed.len());
        for (left, cmd) in self.delayed.drain(..) {
            if left <= 1 {
                self.ready.push(cmd);
            } else {
                waiting.push((left - 1, cmd));
            }
        }
        self.delayed = waiting;
    }

    pub(crate) fn drain(&mut self) -> Vec<SoundCmd> {
        std::mem::take(&mut self.ready)
    }

    /// Milliseconds played on a looping channel, counted from ticks and tempo; 0 when idle.
    pub(crate) fn position(&self, channel: Channel) -> i32 {
        let Some(s) = slot(channel).and_then(|i| self.started[i]) else { return 0 };
        let ms = (self.tick - s.tick) as i64 * 1000 / 60 * i64::from(s.tempo) / 100;
        i32::try_from(i64::from(s.start_ms) + ms).unwrap_or(i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use wolf_vm::{Channel, Play, SoundCmd};

    use super::SoundQueue;

    fn play(channel: Channel, delay: u32, start_ms: i32, tempo: i32) -> SoundCmd {
        SoundCmd::Play(Play { channel, file: "f.ogg".into(), volume: 100, tempo, loop_ms: 0, start_ms, fade: 0, delay })
    }

    #[test]
    fn se_delay_waits_ticks() {
        let mut q = SoundQueue::default();
        q.push(play(Channel::Se, 2, 0, 100));
        q.push(play(Channel::Se, 0, 0, 100));
        assert_eq!(q.drain().len(), 1);
        q.tick();
        assert!(q.drain().is_empty());
        q.tick();
        assert_eq!(q.drain().len(), 1);
    }

    #[test]
    fn position_counts_ticks_at_tempo() {
        let mut q = SoundQueue::default();
        assert_eq!(q.position(Channel::Bgm), 0);
        q.push(play(Channel::Bgm, 0, 500, 200));
        for _ in 0..60 {
            q.tick();
        }
        assert_eq!(q.position(Channel::Bgm), 2500);
        assert_eq!(q.position(Channel::Bgs), 0);
        q.push(SoundCmd::Stop { channel: Channel::Bgm, fade: 0 });
        assert_eq!(q.position(Channel::Bgm), 0);
    }
}
