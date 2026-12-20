//! The launcher's root view: sidebar navigation and the current page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, px,
};
use std::path::PathBuf;
use wolf_library::{Installed, Library};
use wolf_sources::Places;

/// The page shown next to the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Library,
    Explore,
}

/// An installed game as the library page shows it.
#[derive(Debug, Clone)]
pub(crate) struct GameCard {
    pub game: Installed,
    pub dir: PathBuf,
    pub cover: Option<PathBuf>,
}

/// Root view of the launcher window.
pub struct Launcher {
    pub(crate) places: Places,
    pub(crate) explore: crate::explore_page::Explore,
    pub(crate) root: Option<PathBuf>,
    pub(crate) games: Vec<GameCard>,
    pub(crate) load_error: Option<SharedString>,
    pub(crate) host: Option<PathBuf>,
    pub(crate) installing: crate::install::Progress,
    page: Page,
}

impl Launcher {
    pub fn new(places: Places, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let explore = crate::explore_page::Explore::from_places(&places);
        Self::build(places, explore, window, cx)
    }

    /// A launcher whose explore page shows `sources` instead of the plugins found on disk.
    pub fn with_sources(
        places: Places,
        sources: Vec<Box<dyn wolf_sources::GameSource>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(places, crate::explore_page::Explore::from_sources(sources), window, cx)
    }

    fn build(places: Places, explore: crate::explore_page::Explore, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        let mut this = Self { root: places.library_root().ok(), places, explore, games: Vec::new(), load_error: None, host: crate::play::sibling_host(), installing: None, page: Page::Library };
        this.reload();
        this
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// Re-reads the library from disk, newest install first.
    pub(crate) fn reload(&mut self) {
        let Some(root) = &self.root else {
            self.load_error = Some("No data folder for the library; set WOLF_LIBRARY.".into());
            return;
        };
        match Library::open(root) {
            Ok(lib) => {
                let mut games: Vec<GameCard> = lib
                    .games()
                    .iter()
                    .map(|g| GameCard { dir: lib.game_dir(&g.id), cover: lib.cover_path(&g.id), game: g.clone() })
                    .collect();
                games.sort_by_key(|g| std::cmp::Reverse(g.game.installed_at));
                self.games = games;
                self.load_error = None;
            }
            Err(e) => {
                tracing::error!("library at {} unreadable: {e}", root.display());
                self.load_error = Some(format!("The library could not be read: {e}").into());
            }
        }
    }

    fn nav_button(&self, id: &'static str, label: &'static str, icon: IconName, page: Page, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .ghost()
            .w_full()
            .justify_start()
            .icon(icon)
            .label(label)
            .selected(self.page == page)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                if page == Page::Explore {
                    this.ensure_catalog(cx);
                }
                cx.notify();
            }))
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = v_flex()
            .w(px(200.))
            .h_full()
            .p_3()
            .gap_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(div().px_2().pb_3().text_lg().font_semibold().child("Yellow Wolf"))
            .child(self.nav_button("nav-library", "Biblioteca", IconName::LibraryBig, Page::Library, cx))
            .child(self.nav_button("nav-explore", "Explorar", IconName::Compass, Page::Explore, cx));
        let content = match self.page {
            Page::Library => self.render_library(window, cx).into_any_element(),
            Page::Explore => self.render_explore(window, cx).into_any_element(),
        };
        h_flex()
            .size_full()
            .items_start()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(sidebar)
            .child(div().flex_1().h_full().min_w_0().child(content))
    }
}
