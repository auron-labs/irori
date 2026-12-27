//! Responsive price comparison dialog
//! showing official store offers, copyable coupons, native GPUI 12-month price
//! history chart, and the price watch toggle.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion, format_money};
use irori_ui::components::{
    CapsuleBtnVariant, ModalBodyFn, ModalFooterFn, ModalShellSpec, Pill, PillTone,
    close_modal_button, modal_footer, open_modal_shell, pill_div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hover_wash, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{muted_xs, notify_info, row_between};

use super::comparison_chart::render_price_history_chart;
use super::sections::{cover_art_el, mono_xs, render_steam_review_badge};
use super::{
    DealsSection, display_money, is_deal_owned, open_deal_url, open_external_url,
    product_cover_url, store_label,
};

fn render_coupon_pill(
    id: impl Into<ElementId>,
    code: String,
    label: SharedString,
    stop_propagation: bool,
    cx: &App,
) -> AnyElement {
    pill_div(label, PillTone::Warning, Some(IconName::Copy), false, cx)
        .id(id)
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            if stop_propagation {
                cx.stop_propagation();
            }
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
            notify_info(
                t_args("manage.deals.coupon_copied", &[("code", &code)]),
                w,
                cx,
            );
        })
        .into_any_element()
}

fn store_identity(o: &CatalogProduct, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let name = store_label(o.store, o.store_name.as_deref());
    let key = super::deal_store_key(o.store, o.store_name.as_deref());
    let mark = h_flex()
        .size(rems(1.65))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.fg.opacity(0.07))
        .text_color(c.fg);
    let mark = match super::controls::store_chip_icon(&key) {
        Some(icon) => mark.child(icon),
        None => mark
            .text_xs()
            .font_bold()
            .child(name.chars().take(1).collect::<String>().to_uppercase()),
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(mark)
        .child(
            div()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .truncate()
                .child(name),
        )
}

fn render_offer_row(
    o: &CatalogProduct,
    eff_steam_id: Option<&str>,
    alt_ix: Option<usize>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
    let (store, url) = (o.store, o.store_link.clone());
    let sid = o
        .steam_app_id
        .clone()
        .or_else(|| eff_steam_id.map(str::to_string));
    let base = row_between().gap_2().px_3();

    match alt_ix {
        None => {
            let primary_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
            let mut buy = cap_btn(
                "deals-buy-best",
                CapsuleBtnVariant::Primary,
                Some(IconName::ExternalLink),
                t("manage.deals.buy_btn"),
                move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx),
            );
            buy.debug_id = Some("deals-buy-best".into());
            let price = div()
                .text_lg()
                .font_bold()
                .text_color(primary_fg)
                .child(price);
            let offer = v_flex()
                .gap_2()
                .p_3()
                .rounded(cx.theme().radius_lg)
                .bg(c.primary.opacity(0.09))
                .border_1()
                .border_color(c.primary.opacity(0.32));
            let identity = store_identity(o, cx);
            let action = row_between().gap_2().flex_wrap();
            if let Some(code) = o.voucher.as_ref().filter(|s| !s.is_empty()) {
                let coupon = render_coupon_pill(
                    "deals-best-coupon",
                    code.clone(),
                    t_args("manage.deals.coupon_label", &[("code", code)]),
                    false,
                    cx,
                );
                offer
                    .child(row_between().gap_2().child(identity).child(price))
                    .child(action.child(coupon).child(buy))
            } else {
                offer.child(identity).child(action.child(price).child(buy))
            }
            .into_any_element()
        }
        Some(ix) => {
            let hover = hover_wash(cx);
            base.id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                .debug_selector(move || format!("deals-alt-offer-{ix}"))
                .py_1p5()
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx))
                .child(store_identity(o, cx))
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .flex_shrink_0()
                        .when_some(o.voucher.as_ref(), |r, code| {
                            r.child(render_coupon_pill(
                                ElementId::Name(format!("deals-alt-coupon-{ix}").into()),
                                code.clone(),
                                code.clone().into(),
                                true,
                                cx,
                            ))
                        })
                        .child(mono_xs(price, cx).font_bold())
                        .child(
                            Icon::new(IconName::ExternalLink)
                                .xsmall()
                                .text_color(c.muted),
                        ),
                )
                .into_any_element()
        }
    }
}

impl DealsSection {
    fn render_panel_hero(
        p: &CatalogProduct,
        is_owned: bool,
        proton_badge: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let height =
            (irori_ui::style::visible_size(window).height / window.rem_size() * 0.16).clamp(5., 9.);
        let url = product_cover_url(p);
        let art = div()
            .relative()
            .w_full()
            .h(rems(height))
            .flex_shrink_0()
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .bg(c.secondary)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(cover_art_el(
                        url,
                        (28., 960),
                        (IconName::Tag, c.primary, 1.8),
                        window,
                        cx,
                    )),
            )
            .child(crate::common::scrim_overlay(
                180.,
                gpui_kit::black().opacity(0.02),
                gpui_kit::black().opacity(0.94),
                1.,
            ))
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_3()
                    .right_3()
                    .text_lg()
                    .font_bold()
                    .text_color(gpui_kit::white())
                    .line_clamp(2)
                    .child(p.title.clone()),
            );
        let discount = super::discount_percent(p);
        let signals = h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .when(is_owned, |row| {
                row.child(
                    pill_div(
                        t("manage.deals.owned"),
                        PillTone::Success,
                        Some(IconName::CircleCheck),
                        false,
                        cx,
                    )
                    .debug_selector(|| "deals-panel-owned".into()),
                )
            })
            .when(discount > 0, |row| {
                row.child(Pill::tonal(
                    t_args(
                        "manage.deals.discount",
                        &[("percent", &discount.to_string())],
                    ),
                    PillTone::Success,
                ))
            })
            .when_some(p.steam_review_pct, |row, pct| {
                row.child(render_steam_review_badge(pct, cx))
            })
            .children(proton_badge)
            .when(p.is_historical_low, |row| {
                row.child(
                    Pill::tonal(t("manage.deals.historical_low"), PillTone::Warning)
                        .icon(IconName::TrendingDown),
                )
            });
        v_flex()
            .gap_2()
            .child(art)
            .child(signals)
            .into_any_element()
    }

    pub(super) fn render_comparison_panel(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        hover: Rc<Cell<Option<usize>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let alt_slice = self
            .alt_offers
            .get(&p.id)
            .map(Vec::as_slice)
            .filter(|v| !v.is_empty());
        let best_offer = alt_slice.and_then(|s| s.first()).unwrap_or(p);
        let secondary_offers = alt_slice.and_then(|s| s.get(1..)).unwrap_or(&[]);
        let chart_currency = best_offer
            .price
            .final_money
            .as_ref()
            .map(|m| m.currency.as_str())
            .filter(|cur| !cur.is_empty())
            .unwrap_or(region.currency_code);

        let is_owned = is_deal_owned(p, &self.owned);
        let (eff_steam_id, proton_badge) = self.deal_proton_info(p, cx);
        let chart_el = {
            let cache = self.cache.read(cx);
            let history = p
                .itad_id
                .as_deref()
                .and_then(|id| cache.history.get(id))
                .or_else(|| {
                    eff_steam_id
                        .as_deref()
                        .and_then(|id| cache.history.get(&format!("steam:{id}")))
                })
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            render_price_history_chart(history, chart_currency, p.is_historical_low, hover, cx)
        };

        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let itad_url = discounts::itad_search_url(&p.title);

        let header = h_flex()
            .justify_end()
            .flex_shrink_0()
            .child(self.watch_toggle("panel", p, cx));
        let best = render_offer_row(best_offer, eff_steam_id.as_deref(), None, cx);
        let alternatives = v_flex()
            .p_1()
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .bg(c.secondary.opacity(0.48))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(Icon::new(IconName::ShoppingBag).xsmall())
                    .child(t("manage.deals.stores_official_title"))
                    .child(Pill::neutral(secondary_offers.len().to_string().into())),
            )
            .children(
                secondary_offers
                    .iter()
                    .enumerate()
                    .map(|(ix, o)| render_offer_row(o, eff_steam_id.as_deref(), Some(ix), cx)),
            );
        let history_el = chart_el.unwrap_or_else(|| {
            surface_inset(cx)
                .id("deals-itad-history-fallback")
                .px_3()
                .py_2()
                .cursor_pointer()
                .hover(move |s| s.bg(hover).border_color(c.primary.opacity(0.45)))
                .on_click(move |_, _, cx| open_external_url(&itad_url, cx))
                .child(
                    row_between()
                        .gap_2()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("manage.deals.chart.open_itad"))
                        .child(Icon::new(IconName::ExternalLink).xsmall()),
                )
                .into_any_element()
        });

        let summary = v_flex()
            .gap_2p5()
            .child(Self::render_panel_hero(
                p,
                is_owned,
                proton_badge,
                window,
                cx,
            ))
            .child(header)
            .child(best)
            .child(history_el);
        let split = !secondary_offers.is_empty()
            && irori_ui::style::visible_size(window).width / window.rem_size() >= 50.;
        let panel = if split {
            h_flex()
                .items_start()
                .gap_4()
                .child(summary.flex_1().min_w_0())
                .child(alternatives.flex_1().min_w_0())
        } else {
            v_flex()
                .gap_2()
                .child(summary)
                .when(!secondary_offers.is_empty(), |el| el.child(alternatives))
        };
        panel
            .id("deals-comparison-panel")
            .w_full()
            .into_any_element()
    }

    pub(super) fn open_compact_comparison_dialog(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, product) = (cx.entity().downgrade(), p.clone());
        let chart_hover = Rc::new(Cell::new(None));
        let body: ModalBodyFn = Rc::new(move |window, cx| {
            view.upgrade()
                .map(|e| {
                    e.update(cx, |this, cx| {
                        this.render_comparison_panel(
                            &product,
                            region,
                            chart_hover.clone(),
                            window,
                            cx,
                        )
                    })
                })
                .unwrap_or_else(|| div().into_any_element())
        });
        let footer: ModalFooterFn = Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "deals-compact-close",
                    t("manage.deals.close"),
                )],
                cx,
            )
        });
        let spec = ModalShellSpec {
            scroll: Some(("deals-compact-scroll".into(), 52.0)),
            ..ModalShellSpec::new(
                t("manage.deals.panel.title"),
                if self
                    .alt_offers
                    .get(&p.id)
                    .is_some_and(|offers| offers.len() > 1)
                {
                    56.
                } else {
                    32.
                },
            )
        };
        open_modal_shell(spec, body, Some(footer), window, cx);
    }
}

#[cfg(test)]
mod tests;
