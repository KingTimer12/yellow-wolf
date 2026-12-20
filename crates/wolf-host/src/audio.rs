//! Plays the sounds the runtime queues, through the default output device.

use wolf_audio::Mixer;
use wolf_runtime::{Files, Runtime};

/// The mixer, when there is an output device, and the files sounds are read from.
pub struct Audio {
    mixer: Option<Mixer>,
    files: Box<dyn Files>,
}

impl Audio {
    /// Opens the output device; without one (or with `mute`) the game runs silent.
    pub fn new(files: Box<dyn Files>, mute: bool) -> Audio {
        let mixer = if mute {
            None
        } else {
            match Mixer::new() {
                Ok(m) => {
                    tracing::info!("audio output open");
                    Some(m)
                }
                Err(e) => {
                    tracing::warn!("{e}; running without sound");
                    None
                }
            }
        };
        Audio { mixer, files }
    }

    /// Plays (or drops, when silent) everything the runtime queued.
    pub fn play(&mut self, runtime: &mut Runtime) {
        let sounds = runtime.drain_sounds();
        let Some(mixer) = &mut self.mixer else { return };
        let files = self.files.as_ref();
        for cmd in &sounds {
            mixer.apply(cmd, &|path| files.read(path));
        }
    }
}
