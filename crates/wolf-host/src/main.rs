//! Game window: runs a Wolf RPG game with winit + pixels, with an on-screen gamepad.

mod app;
mod audio;
mod keymap;
mod controls;
mod gpu;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use winit::event_loop::EventLoop;
use wolf_data::{Project, StartPos};
use wolf_runtime::{Buttons, Files, Fonts, Runtime, RuntimeOptions};

use crate::controls::{Controls, Layout};

#[derive(Parser)]
#[command(name = "wolf-host", about = "Play an extracted Wolf RPG Editor game")]
struct Args {
    /// Folder of an extracted game (contains Data/).
    game: PathBuf,
    /// Start on this map id instead of the game's initial position.
    #[arg(long)]
    map: Option<u32>,
    /// Start tile, as X,Y.
    #[arg(long, value_parser = parse_pos)]
    at: Option<(u32, u32)>,
    /// Hero chip under Data/ (e.g. CharaChip/hero.png), when the game sets none.
    #[arg(long)]
    hero: Option<String>,
    /// Hide the on-screen gamepad.
    #[arg(long)]
    no_touch_overlay: bool,
    /// Run without a window for `--ticks` ticks and save the last frame to this PNG.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Ticks (1/60 s) to run before a snapshot.
    #[arg(long, default_value_t = 600)]
    ticks: u32,
    /// Hold a button during a snapshot run: `TICK[-END][:BUTTON]`, e.g. `600`,
    /// `700-760:up`; the button defaults to confirm (repeatable).
    #[arg(long, value_parser = parse_press)]
    press: Vec<Press>,
    /// Draw the on-screen controls over the snapshot, as the window shows them.
    #[arg(long)]
    snapshot_controls: bool,
    /// Play no sound.
    #[arg(long)]
    mute: bool,
}

fn parse_pos(s: &str) -> Result<(u32, u32), String> {
    let (x, y) = s.split_once(',').ok_or("expected X,Y")?;
    let num = |v: &str| v.trim().parse::<u32>().map_err(|e| format!("{v:?}: {e}"));
    Ok((num(x)?, num(y)?))
}

/// A button held from tick `from` to `to`, inclusive.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    from: u32,
    to: u32,
    button: Buttons,
}

fn parse_press(s: &str) -> Result<Press, String> {
    let (ticks, button) = match s.split_once(':') {
        Some((t, b)) => (t, Buttons::from_name(&b.trim().to_ascii_uppercase()).ok_or_else(|| format!("unknown button {b:?}"))?),
        None => (s, Buttons::CONFIRM),
    };
    let num = |v: &str| v.trim().parse::<u32>().map_err(|e| format!("{v:?}: {e}"));
    let (from, to) = match ticks.split_once('-') {
        Some((a, b)) => (num(a)?, num(b)?),
        None => (num(ticks)?, num(ticks)?),
    };
    Ok(Press { from, to, button })
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    let fs = wolf_vfs::GameFs::open(&args.game).with_context(|| format!("opening {}", args.game.display()))?;
    let project = Project::load(|path| Files::read(&fs, path)).context("loading project data")?;
    let initial = project.start().unwrap_or(StartPos { map: 0, x: 0, y: 0 });
    let (x, y) = args.at.unwrap_or(if args.map.is_some() { (0, 0) } else { (initial.x, initial.y) });
    let opts = RuntimeOptions {
        start: StartPos { map: args.map.unwrap_or(initial.map), x, y },
        hero: args.hero.or_else(|| Some(project.info.hero_graphic.clone()).filter(|h| !h.is_empty())),
        screen: project.info.screen,
    };
    tracing::info!(title = %project.info.title, ?opts, "starting");
    let mut runtime = Runtime::new(Box::new(fs), &project, &opts).context("starting game")?;
    let font_dirs = [args.game.as_path(), &args.game.join("Data")];
    runtime.set_fonts(Fonts::load(&font_dirs.each_ref().map(|p| p.as_ref()), &project.info.font));
    if let Some(path) = &args.snapshot {
        let controls = args.snapshot_controls.then(|| Controls::new(Layout::new(runtime.screen(), true)));
        return snapshot(&mut runtime, args.ticks, &args.press, controls.as_ref(), path);
    }
    let sound_fs = wolf_vfs::GameFs::open(&args.game).with_context(|| format!("opening {}", args.game.display()))?;
    let audio = audio::Audio::new(Box::new(sound_fs), args.mute);
    let controls = Controls::new(Layout::new(runtime.screen(), !args.no_touch_overlay));
    let mut app = app::App::new(project.info.title.clone(), runtime, controls, audio)?;
    EventLoop::new()?.run_app(&mut app)?;
    Ok(())
}

/// Runs `ticks` ticks headless, holding the `press` buttons, and saves the frame.
fn snapshot(runtime: &mut Runtime, ticks: u32, press: &[Press], controls: Option<&Controls>, path: &std::path::Path) -> Result<()> {
    let mut sounds = 0;
    for tick in 0..ticks {
        let buttons = press.iter().filter(|p| (p.from..=p.to).contains(&tick)).fold(Buttons::empty(), |b, p| b | p.button);
        runtime.update(buttons);
        for cmd in runtime.drain_sounds() {
            tracing::debug!(tick, ?cmd, "sound");
            sounds += 1;
        }
        if runtime.quit_requested() {
            tracing::info!(tick, "game asked to quit");
            break;
        }
    }
    let (w, h) = runtime.screen();
    let mut frame = tiny_skia::Pixmap::new(w, h).context("screen size")?;
    runtime.render(&mut frame);
    if let Some(controls) = controls {
        let (cw, ch) = controls.layout().canvas_size();
        let mut canvas = tiny_skia::Pixmap::new(cw, ch).context("canvas size")?;
        canvas.fill(tiny_skia::Color::BLACK);
        let (gx, gy) = controls.layout().game_origin();
        canvas.draw_pixmap(gx as i32, gy as i32, frame.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        controls.draw(&mut canvas);
        frame = canvas;
    }
    frame.save_png(path).with_context(|| format!("writing {}", path.display()))?;
    tracing::info!(path = %path.display(), pictures = runtime.pictures().len(), sounds, "snapshot saved");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Press, parse_pos, parse_press};
    use wolf_runtime::Buttons;

    #[test]
    fn parses_presses() {
        assert_eq!(parse_press("600"), Ok(Press { from: 600, to: 600, button: Buttons::CONFIRM }));
        assert_eq!(parse_press("700-760:up"), Ok(Press { from: 700, to: 760, button: Buttons::UP }));
        assert!(parse_press("7:jump").is_err());
    }

    #[test]
    fn parses_positions() {
        assert_eq!(parse_pos("3,4"), Ok((3, 4)));
        assert_eq!(parse_pos(" 3 , 4 "), Ok((3, 4)));
        assert!(parse_pos("3").is_err());
        assert!(parse_pos("a,4").is_err());
    }
}
