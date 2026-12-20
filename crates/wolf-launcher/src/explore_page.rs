//! The explore page: browse a source plugin's catalog and install from it.

use crate::app::Launcher;
use crate::install::Job;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use wolf_archive::KeySpec;
use wolf_library::Library;
use wolf_plugin::{File, Game};
use wolf_sources::{GameSource, Places, install_from_source, pick_file};

/// A loaded source, shared with background tasks.
pub(crate) type Shared = Arc<Mutex<Box<dyn GameSource>>>;

/// A source plugin the explore page can show; loaded on first use.
pub(crate) struct SourceEntry {
    pub id: String,
    pub name: String,
    pub loaded: Option<Shared>,
}

/// What the catalog area shows.
pub(crate) enum Catalog {
    Idle,
    Loading,
    Loaded(Vec<Game>),
    Failed(String),
}

/// State of the explore page.
pub(crate) struct Explore {
    pub sources: Vec<SourceEntry>,
    pub selected: usize,
    pub page: u32,
    pub catalog: Catalog,
    /// Cover URL → cached image file.
    pub covers: HashMap<String, PathBuf>,
    /// Bumped on every catalog load, so stale results are dropped.
    generation: u64,
}

impl Explore {
    pub(crate) fn from_places(places: &Places) -> Self {
        let sources = places
            .plugins()
            .into_iter()
            .map(|(_, m)| SourceEntry { id: m.id, name: m.name, loaded: None })
            .collect();
        Self::new(sources)
    }

    pub(crate) fn from_sources(sources: Vec<Box<dyn GameSource>>) -> Self {
        let sources = sources
            .into_iter()
            .map(|s| SourceEntry { id: s.id().to_string(), name: s.name().to_string(), loaded: Some(Arc::new(Mutex::new(s))) })
            .collect();
        Self::new(sources)
    }

    fn new(sources: Vec<SourceEntry>) -> Self {
        Self { sources, selected: 0, page: 0, catalog: Catalog::Idle, covers: HashMap::new(), generation: 0 }
    }
}

/// The loaded source, loading the plugin if needed (blocking).
fn ensure_loaded(places: &Places, id: &str, loaded: Option<Shared>) -> Result<Shared, String> {
    match loaded {
        Some(s) => Ok(s),
        None => Ok(Arc::new(Mutex::new(places.load(id)?))),
    }
}

fn lock(src: &Shared) -> std::sync::MutexGuard<'_, Box<dyn GameSource>> {
    src.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Launcher {
    /// Loads the current catalog page if nothing is shown yet or the last load failed.
    pub(crate) fn ensure_catalog(&mut self, cx: &mut Context<Self>) {
        if matches!(self.explore.catalog, Catalog::Idle | Catalog::Failed(_)) {
            self.load_catalog(cx);
        }
    }

    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.explore.sources.get(self.explore.selected) else { return };
        self.explore.generation += 1;
        let generation = self.explore.generation;
        self.explore.catalog = Catalog::Loading;
        cx.notify();
        let (places, id, loaded, page) = (self.places.clone(), entry.id.clone(), entry.loaded.clone(), self.explore.page);
        let work = cx.background_spawn(async move {
            let src = ensure_loaded(&places, &id, loaded)?;
            let games = lock(&src).catalog(page)?;
            Ok::<(Shared, Vec<Game>), String>((src, games))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.explore.generation != generation {
                    return;
                }
                match result {
                    Ok((src, games)) => {
                        if let Some(entry) = this.explore.sources.get_mut(this.explore.selected) {
                            entry.loaded = Some(src);
                        }
                        this.fetch_covers(&games, cx);
                        this.explore.catalog = Catalog::Loaded(games);
                    }
                    Err(e) => {
                        tracing::warn!("catalog failed: {e}");
                        this.explore.catalog = Catalog::Failed(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the covers not cached yet, one by one, updating the grid as each arrives.
    fn fetch_covers(&mut self, games: &[Game], cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let urls: Vec<String> =
            games.iter().filter_map(|g| g.cover.clone()).filter(|u| !self.explore.covers.contains_key(u)).collect();
        if urls.is_empty() {
            return;
        }
        let (tx, rx) = async_channel::unbounded::<(String, PathBuf)>();
        cx.background_spawn(async move {
            let Ok(lib) = Library::open(&root) else { return };
            for url in urls {
                match lib.cached_image(&url) {
                    Ok(path) => {
                        if tx.send_blocking((url, path)).is_err() {
                            return;
                        }
                    }
                    Err(e) => tracing::debug!("catalog cover skipped: {e}"),
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((url, path)) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.explore.covers.insert(url, path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn select_source(&mut self, index: usize, cx: &mut Context<Self>) {
        if index != self.explore.selected {
            self.explore.selected = index;
            self.explore.page = 0;
            self.load_catalog(cx);
        }
    }

    fn turn_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.explore.page = if forward { self.explore.page + 1 } else { self.explore.page.saturating_sub(1) };
        self.load_catalog(cx);
    }

    /// Lists the game's files, then installs the one `pick_file` chooses or asks the user.
    fn install_from_catalog(&mut self, game: Game, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_installing() {
            return;
        }
        let Some(src) = self.explore.sources.get(self.explore.selected).and_then(|e| e.loaded.clone()) else { return };
        self.installing = Some("Buscando arquivos…".into());
        cx.notify();
        let work = {
            let (src, id) = (src.clone(), game.id.clone());
            cx.background_spawn(async move { lock(&src).files(&id) })
        };
        cx.spawn_in(window, async move |this, cx| {
            let files = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = None;
                cx.notify();
                match files {
                    Ok(files) => match pick_file(&files) {
                        Ok(file) => this.install_file(src, game, file.id.clone(), window, cx),
                        Err(_) => this.ask_file(src, game, files, window, cx),
                    },
                    Err(e) => window.push_notification(Notification::error(format!("Não foi possível listar os arquivos: {e}")), cx),
                }
            });
        })
        .detach();
    }

    fn install_file(&mut self, src: Shared, game: Game, file: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let job: Job = Arc::new(move |key: &KeySpec, progress: &mut dyn FnMut(&str)| {
            let mut lib = Library::open(&root)?;
            let mut guard = lock(&src);
            install_from_source(&mut lib, guard.as_mut(), &game.id, &file, game.cover.clone(), Some(game.title.clone()), key, progress)
        });
        self.start_job(job, KeySpec::Auto, window, cx);
    }

    /// No file fits the automatic pick: let the user choose one.
    fn ask_file(&mut self, src: Shared, game: Game, files: Vec<File>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let list = files.iter().map(|f| {
                let (this, src, game, id) = (this.clone(), src.clone(), game.clone(), f.id.clone());
                Button::new(format!("file-{}", f.id))
                    .ghost()
                    .w_full()
                    .justify_start()
                    .icon(IconName::File)
                    .label(format!("{} ({})", f.name, size_text(f.size)))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let (src, game, id) = (src.clone(), game.clone(), id.clone());
                        let _ = this.update(cx, |this, cx| this.install_file(src, game, id, window, cx));
                    })
            });
            dialog
                .title(format!("Qual arquivo de “{}”?", game.title))
                .w(px(480.))
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("Nenhum arquivo para Windows ou .zip/.7z encontrado. Escolha um."),
                        )
                        .children(list),
                )
        });
    }

    pub(crate) fn render_explore(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.is_installing();
        let tabs = h_flex().gap_1().children(self.explore.sources.iter().enumerate().map(|(i, s)| {
            Button::new(format!("source-{}", s.id))
                .ghost()
                .small()
                .label(s.name.clone())
                .selected(i == self.explore.selected)
                .on_click(cx.listener(move |this, _, _, cx| this.select_source(i, cx)))
        }));
        let header = v_flex()
            .gap_2()
            .pb_4()
            .child(div().text_xl().font_semibold().child("Explorar"))
            .child(tabs);
        let body = if self.explore.sources.is_empty() {
            message("explore-empty", IconName::Puzzle, "Nenhuma fonte instalada", cx).into_any_element()
        } else {
            match &self.explore.catalog {
                Catalog::Idle | Catalog::Loading => h_flex()
                    .id("catalog-loading")
                    .gap_2()
                    .child(Spinner::new())
                    .child("Carregando catálogo…")
                    .test_support()
                    .into_any_element(),
                Catalog::Failed(e) => message("catalog-error", IconName::TriangleAlert, e.clone(), cx).into_any_element(),
                Catalog::Loaded(games) if games.is_empty() => {
                    message("catalog-empty", IconName::Inbox, "Nenhum jogo nesta página", cx).into_any_element()
                }
                Catalog::Loaded(games) => h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .children(games.iter().map(|g| self.catalog_card(g, busy, cx)))
                    .into_any_element(),
            }
        };
        let last_page = matches!(&self.explore.catalog, Catalog::Loaded(g) if g.is_empty());
        let pager = h_flex()
            .gap_2()
            .pt_4()
            .items_center()
            .child(
                Button::new("page-prev")
                    .outline()
                    .small()
                    .icon(IconName::ChevronLeft)
                    .disabled(self.explore.page == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(false, cx))),
            )
            .child(div().text_sm().child(format!("Página {}", self.explore.page + 1)))
            .child(
                Button::new("page-next")
                    .outline()
                    .small()
                    .icon(IconName::ChevronRight)
                    .disabled(last_page)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(true, cx))),
            );
        v_flex()
            .id("explore-page")
            .size_full()
            .p_6()
            .overflow_y_scroll()
            .child(header)
            .children(self.render_progress(cx))
            .child(body)
            .when(!self.explore.sources.is_empty(), |el| el.child(pager))
            .test_support()
    }

    fn catalog_card(&self, g: &Game, busy: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let cover = g.cover.as_ref().and_then(|u| self.explore.covers.get(u)).cloned();
        let game = g.clone();
        v_flex()
            .id(format!("catalog-{}", g.id))
            .aria_label(g.title.clone())
            .w(px(180.))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(div().w_full().h(px(144.)).child(crate::library_page::cover_or_placeholder(cover.as_deref(), 32., cx)))
            .child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .child(div().text_sm().font_semibold().truncate().child(g.title.clone()))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(g.author.clone()))
                    .child(
                        Button::new(format!("catalog-install-{}", g.id))
                            .small()
                            .primary()
                            .icon(IconName::Download)
                            .label("Instalar")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| this.install_from_catalog(game.clone(), window, cx))),
                    ),
            )
            .test_support()
    }
}

fn message(id: &'static str, icon: IconName, text: impl Into<gpui_kit::SharedString>, cx: &gpui_kit::App) -> impl IntoElement {
    v_flex()
        .id(id)
        .w_full()
        .py_16()
        .items_center()
        .gap_2()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).size(px(40.)))
        .child(text.into())
        .test_support()
}

fn size_text(size: Option<u64>) -> String {
    size.map_or_else(|| "tamanho ?".into(), |b| format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)))
}
