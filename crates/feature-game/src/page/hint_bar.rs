//! The controller button hints along the bottom of the game page.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::GamePage;

impl GamePage {
    pub(super) fn render_controller_hint_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let st = irori_ui::controller_hint::current(cx);
        if !st.active || self.panel.is_some() {
            return None;
        }
        let ([ok, back, x, y, lb, rb], th) = (st.family.glyphs(), cx.theme());
        let fav = models(cx).library.read(cx).is_favourite(&self.id);
        let (a, b) = ("game.hero.favourite", "game.hero.add_favourite");
        let tabs: SharedString = format!("{lb} / {rb}").into();
        let items: [(SharedString, SharedString, Hsla); 5] = [
            (ok.into(), t("game.controller.activate"), th.success),
            (back.into(), t("game.page.back"), th.danger),
            (x.into(), t("game.hero.settings"), th.info),
            (y.into(), t(if fav { a } else { b }), th.warning),
            (tabs, t("game.controller.switch_tabs"), th.muted_foreground),
        ];
        let mut bar = h_flex().id("game-controller-hints").absolute().bottom_0();
        bar = bar.debug_selector(|| "game-controller-hints".into());
        bar = bar.left_0().right_0().px_8().py_2().gap_4().flex_wrap();
        bar = bar
            .bg(th.sidebar)
            .border_t_1()
            .border_color(irori_ui::surface::hairline_color(cx));
        for (key, lbl, acc) in items {
            let mut k = div().px_1p5().py_0p5().rounded(th.radius).bg(th.secondary);
            k = k.border_1().border_color(acc).text_xs().font_bold();
            let l = div().text_xs().font_medium().text_color(th.foreground);
            let row = h_flex().items_center().gap_1p5();
            bar = bar.child(row.child(k.text_color(acc).child(key)).child(l.child(lbl)));
        }
        Some(bar.into_any_element())
    }
}
