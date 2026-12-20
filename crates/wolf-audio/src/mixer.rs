//! The mixer: one music loop, one ambient loop, any number of effects.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::time::Duration;

use kira::backend::Backend;
use kira::sound::FromFileError;
use kira::sound::static_sound::StaticSoundData;
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, PlaybackRate, Tween};
use wolf_vm::{Channel, Play, SoundCmd};

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("no audio output: {0}")]
    Device(String),
}

/// Volume percent as decibels; 0 or less is silence.
pub(crate) fn decibels(percent: i32) -> Decibels {
    if percent <= 0 { Decibels::SILENCE } else { Decibels(20.0 * (percent as f32 / 100.0).log10()) }
}

fn rate(percent: i32) -> PlaybackRate {
    PlaybackRate(f64::from(percent.max(1)) / 100.0)
}

/// A fade of `frames` sixtieths of a second (0 is the shortest click-free fade).
fn tween(frames: u32) -> Tween {
    if frames == 0 { Tween::default() } else { Tween { duration: Duration::from_secs_f64(f64::from(frames) / 60.0), ..Tween::default() } }
}

fn is_midi(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.ends_with(".mid") || lower.ends_with(".midi")
}

struct Looping {
    file: String,
    handle: StreamingSoundHandle<FromFileError>,
}

/// Plays [`SoundCmd`]s. `load` callbacks give a file's bytes from its game path.
pub struct Mixer<B: Backend = DefaultBackend> {
    manager: AudioManager<B>,
    /// BGM, BGS.
    loops: [Option<Looping>; 2],
    effects: HashMap<String, StaticSoundData>,
    warned: HashSet<String>,
    started: usize,
    decoded: usize,
}

impl Mixer {
    /// Opens the default output device.
    pub fn new() -> Result<Self, AudioError> {
        let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).map_err(|e| AudioError::Device(e.to_string()))?;
        Ok(Self::with_manager(manager))
    }
}

#[cfg(test)]
impl Mixer<kira::backend::mock::MockBackend> {
    pub(crate) fn mock() -> Self {
        Self::with_manager(AudioManager::new(AudioManagerSettings::default()).expect("mock backend"))
    }
}

impl<B: Backend> Mixer<B> {
    fn with_manager(manager: AudioManager<B>) -> Self {
        Self { manager, loops: [None, None], effects: HashMap::new(), warned: HashSet::new(), started: 0, decoded: 0 }
    }

    /// The file playing on a looping channel.
    pub fn playing(&self, channel: Channel) -> Option<&str> {
        let i = slot(channel)?;
        self.loops[i].as_ref().map(|l| l.file.as_str())
    }

    /// Sounds started so far.
    pub fn started(&self) -> usize {
        self.started
    }

    /// Effect files decoded so far (each is decoded once, then cached).
    pub fn decoded(&self) -> usize {
        self.decoded
    }

    fn warn_once(&mut self, file: &str, why: impl FnOnce() -> String) {
        if self.warned.insert(file.to_owned()) {
            tracing::warn!(file, "{}", why());
        }
    }

    /// The file's bytes, or `None` (warned once) when it is missing or MIDI.
    fn bytes(&mut self, file: &str, load: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
        if is_midi(file) {
            self.warn_once(file, || "MIDI is not supported; skipped".into());
            return None;
        }
        let bytes = load(file);
        if bytes.is_none() {
            self.warn_once(file, || "sound file not found".into());
        }
        bytes
    }

    pub fn apply(&mut self, cmd: &SoundCmd, load: &dyn Fn(&str) -> Option<Vec<u8>>) {
        match cmd {
            SoundCmd::Play(p) if p.channel == Channel::Se => self.play_effect(p, load),
            SoundCmd::Play(p) => self.play_loop(p, load),
            SoundCmd::Stop { channel, fade } => self.stop(*channel, *fade),
        }
    }

    fn stop(&mut self, channel: Channel, fade: u32) {
        if let Some(mut l) = slot(channel).and_then(|i| self.loops[i].take()) {
            l.handle.stop(tween(fade));
        }
    }

    fn play_loop(&mut self, p: &Play, load: &dyn Fn(&str) -> Option<Vec<u8>>) {
        let Some(i) = slot(p.channel) else { return };
        if let Some(l) = &mut self.loops[i]
            && l.file == p.file
        {
            l.handle.set_volume(decibels(p.volume), Tween::default());
            l.handle.set_playback_rate(rate(p.tempo), Tween::default());
            return;
        }
        self.stop(p.channel, p.fade);
        let Some(bytes) = self.bytes(&p.file, load) else { return };
        let data = match StreamingSoundData::from_cursor(Cursor::new(bytes)) {
            Ok(d) => d,
            Err(e) => return self.warn_once(&p.file, || format!("cannot decode sound: {e}")),
        };
        let mut data = data
            .volume(decibels(p.volume))
            .playback_rate(rate(p.tempo))
            .start_position(f64::from(p.start_ms.max(0)) / 1000.0)
            .loop_region(f64::from(p.loop_ms.max(0)) / 1000.0..);
        if p.fade > 0 {
            data = data.fade_in_tween(tween(p.fade));
        }
        match self.manager.play(data) {
            Ok(handle) => {
                self.started += 1;
                self.loops[i] = Some(Looping { file: p.file.clone(), handle });
            }
            Err(e) => tracing::warn!(file = p.file, "cannot play sound: {e}"),
        }
    }

    fn play_effect(&mut self, p: &Play, load: &dyn Fn(&str) -> Option<Vec<u8>>) {
        let data = match self.effects.get(&p.file) {
            Some(d) => d.clone(),
            None => {
                if self.warned.contains(&p.file) {
                    return;
                }
                let Some(bytes) = self.bytes(&p.file, load) else { return };
                match StaticSoundData::from_cursor(Cursor::new(bytes)) {
                    Ok(d) => {
                        self.decoded += 1;
                        self.effects.insert(p.file.clone(), d.clone());
                        d
                    }
                    Err(e) => return self.warn_once(&p.file, || format!("cannot decode sound: {e}")),
                }
            }
        };
        match self.manager.play(data.volume(decibels(p.volume)).playback_rate(rate(p.tempo))) {
            Ok(_) => self.started += 1,
            Err(e) => tracing::warn!(file = p.file, "cannot play sound: {e}"),
        }
    }
}

fn slot(channel: Channel) -> Option<usize> {
    match channel {
        Channel::Bgm => Some(0),
        Channel::Bgs => Some(1),
        Channel::Se => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Cursor;

    use kira::Decibels;
    use wolf_vm::{Channel, Play, SoundCmd};

    use super::{Mixer, decibels};

    /// A short mono 16-bit WAV.
    fn wav() -> Vec<u8> {
        let spec = hound::WavSpec { channels: 1, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut bytes = Vec::new();
        let mut w = hound::WavWriter::new(Cursor::new(&mut bytes), spec).expect("writer");
        for i in 0..800 {
            w.write_sample(((i % 40) * 500) as i16).expect("sample");
        }
        w.finalize().expect("finalize");
        bytes
    }

    fn files() -> HashMap<String, Vec<u8>> {
        HashMap::from([
            ("BGM/a.wav".to_string(), wav()),
            ("BGM/b.wav".to_string(), wav()),
            ("SE/s.wav".to_string(), wav()),
            ("BGM/bad.ogg".to_string(), b"not audio".to_vec()),
            ("BGM/m.mid".to_string(), b"MThd".to_vec()),
        ])
    }

    fn play(channel: Channel, file: &str) -> SoundCmd {
        SoundCmd::Play(Play { channel, file: file.into(), volume: 100, tempo: 100, loop_ms: 0, start_ms: 0, fade: 0, delay: 0 })
    }

    fn apply(m: &mut Mixer<kira::backend::mock::MockBackend>, cmd: SoundCmd) {
        let files = files();
        m.apply(&cmd, &|p: &str| files.get(p).cloned());
    }

    #[test]
    fn db_from_percent() {
        assert_eq!(decibels(100), Decibels(0.0));
        assert!((decibels(50).0 + 6.02).abs() < 0.01);
        assert!((decibels(200).0 - 6.02).abs() < 0.01);
        assert_eq!(decibels(0), Decibels::SILENCE);
        assert_eq!(decibels(-5), Decibels::SILENCE);
    }

    #[test]
    fn bgm_play_sets_playing_and_stop_clears_it() {
        let mut m = Mixer::mock();
        apply(&mut m, play(Channel::Bgm, "BGM/a.wav"));
        assert_eq!(m.playing(Channel::Bgm), Some("BGM/a.wav"));
        assert_eq!(m.playing(Channel::Bgs), None);
        apply(&mut m, play(Channel::Bgm, "BGM/b.wav"));
        assert_eq!(m.playing(Channel::Bgm), Some("BGM/b.wav"));
        apply(&mut m, SoundCmd::Stop { channel: Channel::Bgm, fade: 30 });
        assert_eq!(m.playing(Channel::Bgm), None);
    }

    #[test]
    fn same_bgm_does_not_restart() {
        let mut m = Mixer::mock();
        apply(&mut m, play(Channel::Bgm, "BGM/a.wav"));
        apply(&mut m, play(Channel::Bgm, "BGM/a.wav"));
        assert_eq!(m.started(), 1);
    }

    #[test]
    fn missing_bad_and_midi_files_are_skipped() {
        let mut m = Mixer::mock();
        for file in ["BGM/none.ogg", "BGM/bad.ogg", "BGM/m.mid"] {
            apply(&mut m, play(Channel::Bgm, file));
            assert_eq!(m.playing(Channel::Bgm), None, "{file}");
        }
        assert_eq!(m.started(), 0);
    }

    #[test]
    fn se_cache_decodes_once() {
        let mut m = Mixer::mock();
        for _ in 0..3 {
            apply(&mut m, play(Channel::Se, "SE/s.wav"));
        }
        assert_eq!((m.started(), m.decoded()), (3, 1));
    }
}
