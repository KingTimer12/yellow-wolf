//! The library page: a grid of installed games.

use crate::app::{GameCard, Launcher};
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
        let header = h_flex()
            .justify_between()
            .pb_4()
            .child(div().text_xl().font_semibold().child("Biblioteca"));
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
        v_flex().id("library-page").size_full().p_6().overflow_y_scroll().child(header).child(body)
    }
}

fn card(g: &GameCard, cx: &mut Context<Launcher>) -> impl IntoElement + use<> {
    let cover = match &g.cover {
        Some(path) => img(path.clone()).size_full().object_fit(ObjectFit::Cover).into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().muted)
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::Gamepad2).size(px(32.)))
            .into_any_element(),
    };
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
