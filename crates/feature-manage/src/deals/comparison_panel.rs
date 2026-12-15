//! Contextual right-hand Price Comparison panel (and compact-viewport modal)
//! showing official store offers, copyable coupons, 12-month price history
//! chart, and the price watch toggle.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion, PriceHistoryPoint};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash, icon_halo, surface_inset};

use crate::common::notify_info;

use super::price_chart::render_price_history_chart;
use super::{
    DealsSection, deal_effective_steam_id, display_money, open_deal_url, open_external_url,
    render_proton_badge, render_steam_review_badge, store_label, tonal_badge,
};

impl DealsSection {
    /// Render the pinned right-hand Price Comparison panel for `p`.
    pub(super) fn render_comparison_panel(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let offers = self
            .alt_offers
            .get(&p.id)
            .cloned()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec![p.clone()]);
        let cache = self.cache.read(cx);
        let eff_steam_id =
            deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
        let proton = eff_steam_id
            .as_deref()
            .and_then(|id| cache.protondb.get(id).copied());
        let proton_badge = proton.and_then(|tier| render_proton_badge(tier, cx));
        let history: Vec<PriceHistoryPoint> = p
            .itad_id
            .as_deref()
            .and_then(|id| cache.history.get(id))
            .or_else(|| {
                eff_steam_id
                    .as_deref()
                    .and_then(|sid| cache.history.get(&format!("steam:{sid}")))
            })
            .cloned()
            .unwrap_or_default();
        let (primary, warning, muted, secondary, mono, radius_lg) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.warning,
                theme.muted_foreground,
                theme.secondary,
                theme.mono_font_family.clone(),
                theme.radius_lg,
            )
        };
        let hover = hover_wash(cx);
        let primary_fg = legible(
            primary,
            &[cx.theme().background, secondary],
            TEXT_CONTRAST,
            cx,
        );

        let art = p
            .cover_horizontal
            .as_deref()
            .or(p.cover_vertical.as_deref())
            .and_then(|url| art_img(url, physical_width(rems(4.2), window).min(240), false, cx));

        let best_offer = offers.first().cloned().unwrap_or_else(|| p.clone());
        let best_price = display_money(
            best_offer.price.final_money.as_ref(),
            &best_offer.price.r#final,
        );
        let best_store_name = store_label(best_offer.store, best_offer.store_name.as_deref());
        let best_url = best_offer.store_link.clone();
        let best_store = best_offer.store;
        let best_steam_id = best_offer
            .steam_app_id
            .clone()
            .or_else(|| eff_steam_id.clone());
        let best_coupon = best_offer.voucher.clone();

        let chart_currency = best_offer
            .price
            .final_money
            .as_ref()
            .map(|m| m.currency.as_str())
            .filter(|c| !c.is_empty())
            .unwrap_or(region.currency_code);
        let chart_el =
            render_price_history_chart(&history, chart_currency, p.is_historical_low, cx);
        let itad_fallback_url = discounts::itad_search_url(&p.title);

        let watch = self.watch_toggle("panel", p, cx);

        v_flex()
            .id("deals-comparison-panel")
            .w(rems(20.5))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .rounded(radius_lg)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(hairline_color(cx))
            .p_3p5()
            .gap_3()
            .overflow_y_scrollbar()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(muted)
                            .child(t("manage.deals.panel.title")),
                    )
                    .child(watch),
            )
            // Game hero
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .w(rems(3.8))
                            .h(rems(3.8))
                            .flex_shrink_0()
                            .rounded(cx.theme().radius)
                            .overflow_hidden()
                            .bg(secondary)
                            .border_1()
                            .border_color(hairline_color(cx))
                            .map(|el| match art {
                                Some(img) => el.child(img.size_full().object_fit(ObjectFit::Cover)),
                                None => el.child(icon_halo(IconName::Tag, primary, rems(1.8), cx)),
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .line_clamp(2)
                                    .child(p.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .flex_wrap()
                                    .when_some(p.steam_review_pct, |r, pct| {
                                        r.child(render_steam_review_badge(pct, cx))
                                    })
                                    .children(proton_badge),
                            )
                            .when(p.is_historical_low, |col| {
                                col.child(
                                    tonal_badge(warning, cx)
                                        .child(Icon::new(IconName::TrendingDown).xsmall())
                                        .child(t("manage.deals.historical_low")),
                                )
                            }),
                    ),
            )
            // Best official offer (single primary CTA)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2p5()
                            .rounded(cx.theme().radius)
                            .bg(primary.opacity(0.14))
                            .border_1()
                            .border_color(primary.opacity(0.55))
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_bold()
                                            .truncate()
                                            .child(best_store_name),
                                    )
                                    .when_some(best_coupon, |col, code| {
                                        let copy_code = code.clone();
                                        col.child(
                                            tonal_badge(warning, cx)
                                                .id("deals-best-coupon")
                                                .cursor_pointer()
                                                .on_click(move |_, window, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            copy_code.clone(),
                                                        ),
                                                    );
                                                    notify_info(
                                                        t_args(
                                                            "manage.deals.coupon_copied",
                                                            &[("code", &copy_code)],
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                })
                                                .child(t_args(
                                                    "manage.deals.coupon_label",
                                                    &[("code", &code)],
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_sm()
                                            .font_bold()
                                            .text_color(primary_fg)
                                            .child(best_price),
                                    )
                                    .child(
                                        Button::new("deals-buy-best")
                                            .debug_selector(|| "deals-buy-best".into())
                                            .primary()
                                            .xsmall()
                                            .rounded_full()
                                            .label(t("manage.deals.buy_btn"))
                                            .on_click(move |_, window, cx| {
                                                open_deal_url(
                                                    best_store,
                                                    &best_url,
                                                    best_steam_id.as_deref(),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    ),
                            ),
                    )
                    // Secondary stores as clean full-clickable rows (zero stacked buttons)
                    .children(offers.into_iter().skip(1).enumerate().map(|(ix, o)| {
                        let s_name = store_label(o.store, o.store_name.as_deref());
                        let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
                        let url = o.store_link.clone();
                        let store = o.store;
                        let sid = o.steam_app_id.clone().or_else(|| eff_steam_id.clone());
                        let coupon = o.voucher.clone();
                        h_flex()
                            .id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(cx.theme().radius)
                            .bg(secondary.opacity(0.65))
                            .border_1()
                            .border_color(hairline_color(cx))
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover).border_color(primary.opacity(0.45)))
                            .on_click(move |_, window, cx| {
                                open_deal_url(store, &url, sid.as_deref(), window, cx);
                            })
                            .child(div().text_xs().font_semibold().truncate().child(s_name))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .flex_shrink_0()
                                    .when_some(coupon, |r, code| {
                                        let copy_code = code.clone();
                                        r.child(
                                            tonal_badge(warning, cx)
                                                .id(ElementId::Name(
                                                    format!("deals-alt-coupon-{ix}").into(),
                                                ))
                                                .cursor_pointer()
                                                .on_click(move |_, window, cx| {
                                                    cx.stop_propagation();
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            copy_code.clone(),
                                                        ),
                                                    );
                                                    notify_info(
                                                        t_args(
                                                            "manage.deals.coupon_copied",
                                                            &[("code", &copy_code)],
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                })
                                                .child(code),
                                        )
                                    })
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .font_bold()
                                            .child(price),
                                    )
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .xsmall()
                                            .text_color(muted),
                                    ),
                            )
                    })),
            )
            // 12-month history chart or clean fallback link
            .child(match chart_el {
                Some(chart) => chart,
                None => surface_inset(cx)
                    .id("deals-itad-history-fallback")
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover).border_color(primary.opacity(0.45)))
                    .on_click(move |_, _, cx| open_external_url(&itad_fallback_url, cx))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.deals.chart.open_itad"))
                            .child(Icon::new(IconName::ExternalLink).xsmall()),
                    )
                    .into_any_element(),
            })
            .into_any_element()
    }

    /// Open the comparison sheet inside a dialog when the viewport is too
    /// narrow (`< 1280px`) for a side-by-side right panel.
    pub(super) fn open_compact_comparison_dialog(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let product = p.clone();
        let title: SharedString = p.title.clone().into();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = view
                .upgrade()
                .map(|entity| {
                    entity.update(cx, |this, cx| {
                        this.render_comparison_panel(&product, region, window, cx)
                    })
                })
                .unwrap_or_else(|| div().into_any_element());
            dialog
                .w(px(384.0))
                .title(title.clone())
                .child(div().w_full().child(body))
                .footer(
                    DialogFooter::new().child(
                        Button::new("deals-compact-close")
                            .ghost()
                            .rounded_full()
                            .label(t("manage.deals.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }
}
