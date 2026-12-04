//! The GOG wishlist's row in the Watched section: import it now, or keep it
//! watched on the daily check.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::super::DealsSection;
use crate::common::{backend_op, notify_error, notify_success};

impl DealsSection {
    fn import_gog_wishlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.watch.importing = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.import_gog_wishlist().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // The tab may have closed while GOG answered.
            let _ = this.update_in(cx, |this, window, cx| {
                this.watch.importing = false;
                match result {
                    Ok((0, 0)) => {
                        notify_success(t("manage.deals.watch.imported_none"), window, cx);
                    }
                    Ok((added, skipped)) => {
                        if added > 0 {
                            let count = added.to_string();
                            let args = [("count", count.as_str())];
                            let message = if added == 1 {
                                t_args("manage.deals.watch.imported_one", &args)
                            } else {
                                t_args("manage.deals.watch.imported_other", &args)
                            };
                            notify_success(message, window, cx);
                        }
                        if skipped > 0 {
                            let count = skipped.to_string();
                            let args = [("count", count.as_str())];
                            let message = if skipped == 1 {
                                t_args("manage.deals.watch.skipped_one", &args)
                            } else {
                                t_args("manage.deals.watch.skipped_other", &args)
                            };
                            window.push_notification(Notification::warning(message), cx);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("importing the GOG wishlist: {e:#}");
                        notify_error(t("manage.deals.watch.import_failed"), &e, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_gog_wishlist(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_3()
            .flex_wrap()
            .items_center()
            .child(
                Button::new("watched-import-gog")
                    .small()
                    .outline()
                    .icon(IconName::Download)
                    .label(t("manage.deals.watch.import_gog"))
                    .tooltip(t("manage.deals.watch.import_gog_tooltip"))
                    .loading(self.watch.importing)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if !this.watch.importing {
                            this.import_gog_wishlist(window, cx);
                        }
                    })),
            )
            .child(
                Switch::new("watched-keep-gog")
                    .label(t("manage.deals.watch.keep_gog"))
                    .tooltip(t("manage.deals.watch.keep_gog_tooltip"))
                    .checked(self.watch.keep_gog_wishlist)
                    .on_change(cx.listener(|_, on: &bool, _, cx| {
                        let on = *on;
                        backend_op(cx, move |b| {
                            b.settings.update_app(|s| s.watch_gog_wishlist = on);
                        });
                    })),
            )
            .into_any_element()
    }
}
