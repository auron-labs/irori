//! The request a deal notice's click sends to the Stores page.

use gpui_kit::{AppContext as _, Entity};

struct DealSignal(Entity<Option<String>>);
impl gpui_kit::Global for DealSignal {}

pub(super) fn deal_signal(cx: &mut gpui_kit::App) -> Entity<Option<String>> {
    if let Some(h) = cx.try_global::<DealSignal>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| None);
    cx.set_global(DealSignal(entity.clone()));
    entity
}

/// Request that [`super::StoresView`] open the Deals tab on the watched game with
/// price watch `key`, as a deal notice's click does.
pub fn request_deal(key: &str, cx: &mut gpui_kit::App) {
    let sig = deal_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(key.to_string());
        cx.notify();
    });
}
