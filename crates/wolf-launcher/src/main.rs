//! Launcher binary: opens the library window.

use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use std::path::PathBuf;
use wolf_launcher::Launcher;
use wolf_sources::Places;

fn places() -> Places {
    Places {
        library: std::env::var_os("WOLF_LIBRARY").map(PathBuf::from),
        plugins: std::env::var_os("WOLF_PLUGINS").map(PathBuf::from).into_iter().collect(),
    }
}

fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    let places = places();
    gpui_kit::application().with_assets(wolf_launcher::LauncherAssets).run(move |cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui_kit::TitlebarOptions { title: Some("Yellow Wolf".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Launcher::new(places, window, cx)))
            .detach();
    });
}
