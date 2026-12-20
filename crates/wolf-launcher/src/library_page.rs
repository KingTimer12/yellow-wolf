//! The library page: a grid of installed games.

use crate::app::{GameCard, Launcher};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Disableable as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, StatefulInteractiveElement as _, ObjectFit, ParentElement as _, Styled as _, StyledImage as _,
    TestSupportExt as _, Window, div, img, px,
};

const CARD_W: f32 = 180.;
const COVER_H: f32 = 144.;

impl Launcher {
    pub(crate) fn render_library(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.is_installing();
        let header = h_flex()
            .justify_between()
            .pb_4()
            .child(div().text_xl().font_semibold().child("Biblioteca"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("install-file")
                            .outline()
                            .icon(IconName::FileArchive)
                            .label("Arquivo…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.pick_and_install(false, window, cx))),
                    )
                    .child(
                        Button::new("install-folder")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label("Pasta…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.pick_and_install(true, window, cx))),
                    )
                    .child(
                        Button::new("install-url")
                            .primary()
                            .icon(IconName::Link)
                            .label("URL…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.ask_url(window, cx))),
                    ),
            );
        let body = if let Some(err) = &self.load_error {
            div().id("library-error").text_color(cx.theme().danger).child(err.clone()).test_support().into_any_element()
        } else if self.games.is_empty() {
            v_flex()
                .id("library-empty")
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::Gamepad2).size(px(40.)))
                .child("Nenhum jogo instalado")
                .child(div().text_sm().child("Instale de um arquivo, pasta ou URL, ou pelo Explorar."))
                .test_support()
                .into_any_element()
        } else {
            h_flex()
                .flex_wrap()
                .items_start()
                .gap_4()
                .children(self.games.iter().map(|g| card(g, cx)))
                .into_any_element()
        };
        v_flex().id("library-page").size_full().p_6().overflow_y_scroll().child(header).children(self.render_progress(cx)).child(body)
    }
}

fn card(g: &GameCard, cx: &mut Context<Launcher>) -> impl IntoElement + use<> {
    let cover = cover_or_placeholder(g.cover.as_deref(), 32., cx);
    v_flex()
        .id(format!("game-{}", g.game.id))
        .aria_label(g.game.title.clone())
        .w(px(CARD_W))
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .cursor_pointer()
        .hover(|s| s.border_color(cx.theme().ring))
        .on_click({
            let g = g.clone();
            cx.listener(move |this, _, window, cx| this.open_game_panel(g.clone(), window, cx))
        })
        .child(div().w_full().h(px(COVER_H)).child(cover))
        .child(
            v_flex()
                .p_2()
                .gap_0p5()
                .child(div().text_sm().font_semibold().truncate().child(g.game.title.clone()))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(origin_label(&g.game.source))),
        )
        .test_support()
}

/// `itch:<game>` → `itch`, `local:<path>` → `local`, `url:<url>` → `url`.
pub(crate) fn origin_label(source: &str) -> String {
    source.split_once(':').map_or(source, |(kind, _)| kind).to_string()
}

pub(crate) fn cover_or_placeholder(cover: Option<&std::path::Path>, icon_size: f32, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
    match cover {
        Some(path) => img(path.to_path_buf()).size_full().object_fit(ObjectFit::Cover).into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().muted)
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::Gamepad2).size(px(icon_size)))
            .into_any_element(),
    }
}

impl Launcher {
    /// The install progress row, while an install runs.
    pub(crate) fn render_progress(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.installing.clone().map(|msg| {
            h_flex()
                .id("install-progress")
                .gap_2()
                .mb_4()
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(Spinner::new())
                .child(div().text_sm().child(msg))
                .test_support()
        })
    }

    /// Side panel with the game's details, Play and Remove.
    fn open_game_panel(&mut self, g: GameCard, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.open_sheet(cx, move |sheet, _, cx| {
            let play_this = this.clone();
            let remove_this = this.clone();
            let dir = g.dir.clone();
            let (id, title) = (g.game.id.clone(), g.game.title.clone());
            sheet
                .title(g.game.title.clone())
                .size(px(360.))
                .child(
                    v_flex()
                        .gap_3()
                        .child(div().w_full().h(px(220.)).rounded(cx.theme().radius).overflow_hidden().child(
                            cover_or_placeholder(g.cover.as_deref(), 48., cx),
                        ))
                        .child(detail("Origem", g.game.source.clone(), cx))
                        .child(detail("Versão", g.game.version.clone().unwrap_or_else(|| "—".into()), cx))
                        .child(detail("Pasta", g.dir.display().to_string(), cx))
                        .child(
                            h_flex()
                                .gap_2()
                                .pt_2()
                                .child(Button::new("play").primary().icon(IconName::Play).label("Jogar").on_click(
                                    move |_, window, cx| {
                                        let _ = play_this.update(cx, |this, cx| this.play_game(&dir, window, cx));
                                    },
                                ))
                                .child(Button::new("remove").danger().icon(IconName::Trash).label("Remover").on_click(
                                    move |_, window, cx| confirm_remove(remove_this.clone(), id.clone(), title.clone(), window, cx),
                                )),
                        ),
                )
        });
    }

    fn play_game(&mut self, dir: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = &self.host else {
            window.push_notification(Notification::error("wolf-host não encontrado ao lado do launcher."), cx);
            return;
        };
        match crate::play::play(host, dir) {
            Ok(_) => tracing::info!("started {} on {}", host.display(), dir.display()),
            Err(e) => window.push_notification(Notification::error(format!("Não foi possível iniciar o jogo: {e}")), cx),
        }
    }

    fn remove_game(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let result = self
            .root
            .as_deref()
            .ok_or_else(|| "no library".to_string())
            .and_then(|root| wolf_library::Library::open(root).and_then(|mut lib| lib.remove(id)).map_err(|e| e.to_string()));
        if let Err(e) = result {
            window.push_notification(Notification::error(format!("Não foi possível remover: {e}")), cx);
        }
        window.close_sheet(cx);
        self.reload();
        cx.notify();
    }
}

fn confirm_remove(
    this: gpui_kit::WeakEntity<Launcher>,
    id: String,
    title: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        let this = this.clone();
        let id = id.clone();
        alert
            .title(format!("Remover “{title}”?"))
            .description("A pasta do jogo e a capa serão apagadas do disco.")
            .confirm()
            .ok_text("Remover")
            .ok_variant(ButtonVariant::Danger)
            .cancel_text("Cancelar")
            .on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.remove_game(&id, window, cx));
                true
            })
    });
}

fn detail(label: &'static str, value: String, cx: &gpui_kit::App) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label))
        .child(div().text_sm().child(value))
}
