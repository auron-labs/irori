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
    AnyElement, App, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion};
use irori_ui::components::{art_img, clamped_modal_width, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash, icon_halo, surface_inset};

use crate::common::notify_info;

use super::price_chart::render_price_history_chart;
use super::{
    DealsSection, deal_effective_steam_id, display_money, open_deal_url, open_external_url,
    render_proton_badge, render_steam_review_badge, store_label, tonal_badge,
};

fn render_coupon_pill(
    id: impl Into<ElementId>,
    code: String,
    label: SharedString,
    stop_propagation: bool,
    cx: &App,
) -> AnyElement {
    let warning = cx.theme().warning;
    tonal_badge(warning, cx)
        .id(id)
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            if stop_propagation {
                cx.stop_propagation();
            }
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
            notify_info(
                t_args("manage.deals.coupon_copied", &[("code", &code)]),
                window,
                cx,
            );
        })
        .child(label)
        .into_any_element()
}

impl DealsSection {
    fn render_panel_hero(
        p: &CatalogProduct,
        proton_badge: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, warning, secondary, radius) =
            (theme.primary, theme.warning, theme.secondary, theme.radius);
        let art = p
            .cover_horizontal
            .as_deref()
            .or(p.cover_vertical.as_deref())
            .and_then(|url| art_img(url, physical_width(rems(4.2), window).min(240), false, cx));

        h_flex()
            .gap_3()
            .items_center()
            .min_w_0()
            .child(
                div()
                    .w(rems(3.8))
                    .h(rems(3.8))
                    .flex_shrink_0()
                    .rounded(radius)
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
            )
            .into_any_element()
    }

    fn render_offer_rows(
        best_offer: &CatalogProduct,
        secondary_offers: &[CatalogProduct],
        eff_steam_id: Option<&str>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, muted, secondary, radius, mono) = (
            theme.primary,
            theme.muted_foreground,
            theme.secondary,
            theme.radius,
            theme.mono_font_family.clone(),
        );
        let hover = hover_wash(cx);
        let primary_fg = legible(primary, &[theme.background, secondary], TEXT_CONTRAST, cx);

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
            .or_else(|| eff_steam_id.map(str::to_string));

        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .rounded(radius)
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
                            .when_some(best_offer.voucher.as_ref(), |col, code| {
                                let label = t_args("manage.deals.coupon_label", &[("code", code)]);
                                col.child(render_coupon_pill(
                                    "deals-best-coupon",
                                    code.clone(),
                                    label,
                                    false,
                                    cx,
                                ))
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
            .children(secondary_offers.iter().enumerate().map(|(ix, o)| {
                let s_name = store_label(o.store, o.store_name.as_deref());
                let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
                let url = o.store_link.clone();
                let store = o.store;
                let sid = o
                    .steam_app_id
                    .clone()
                    .or_else(|| eff_steam_id.map(str::to_string));
                h_flex()
                    .id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(radius)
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
                            .when_some(o.voucher.as_ref(), |r, code| {
                                r.child(render_coupon_pill(
                                    ElementId::Name(format!("deals-alt-coupon-{ix}").into()),
                                    code.clone(),
                                    code.clone().into(),
                                    true,
                                    cx,
                                ))
                            })
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .font_bold()
                                    .child(price),
                            )
                            .child(Icon::new(IconName::ExternalLink).xsmall().text_color(muted)),
                    )
            }))
            .into_any_element()
    }

    /// Render the pinned right-hand Price Comparison panel for `p`.
    pub(super) fn render_comparison_panel(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let alt_slice = self
            .alt_offers
            .get(&p.id)
            .map(Vec::as_slice)
            .filter(|v| !v.is_empty());
        let best_offer = alt_slice.and_then(|s| s.first()).unwrap_or(p);
        let secondary_offers = alt_slice.map(|s| &s[1..]).unwrap_or(&[]);

        let chart_currency = best_offer
            .price
            .final_money
            .as_ref()
            .map(|m| m.currency.as_str())
            .filter(|c| !c.is_empty())
            .unwrap_or(region.currency_code);

        let (eff_steam_id, proton_badge, chart_el) = {
            let cache = self.cache.read(cx);
            let eff_steam_id =
                deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
            let proton_badge = eff_steam_id
                .as_deref()
                .and_then(|id| cache.protondb.get(id).copied())
                .and_then(|tier| render_proton_badge(tier, cx));
            let history = p
                .itad_id
                .as_deref()
                .and_then(|id| cache.history.get(id))
                .or_else(|| {
                    eff_steam_id
                        .as_deref()
                        .and_then(|sid| cache.history.get(&format!("steam:{sid}")))
                })
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let chart_el =
                render_price_history_chart(history, chart_currency, p.is_historical_low, cx);
            (eff_steam_id, proton_badge, chart_el)
        };

        let (primary, muted, radius_lg) = {
            let theme = cx.theme();
            (theme.primary, theme.muted_foreground, theme.radius_lg)
        };
        let hover = hover_wash(cx);
        let itad_fallback_url = discounts::itad_search_url(&p.title);

        let watch = self.watch_toggle("panel", p, cx);

        let hero = Self::render_panel_hero(p, proton_badge, window, cx);
        let offers_el =
            Self::render_offer_rows(best_offer, secondary_offers, eff_steam_id.as_deref(), cx);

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
            .child(hero)
            .child(offers_el)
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
    /// narrow (`< 1040px`) for a side-by-side right panel.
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
        let width = clamped_modal_width(24., window);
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
                .w(width)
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
