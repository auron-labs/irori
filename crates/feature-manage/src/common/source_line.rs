//! A store card's line about its last refresh, and the sign-in it offers.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window,
};
use irori_core::{Runner, SourceFix, SourceState, SourceStatus, StoreAccount};
use irori_ui::components::source_warning;
use irori_ui::source_problems::{Source, fix_label, store_message};

use crate::accounts::StoreCard;
use crate::login::open_account_login_dialog;

/// Why a store's last refresh left games out, with the one-click fix, for its
/// card. Nothing for a store that read cleanly.
pub(crate) fn store_source_line(
    data: &StoreCard,
    status: SourceStatus,
    retrying: bool,
    retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let runner = &data.runner;
    let id = move |part: &str| format!("store-{part}-{}", runner.id());
    let line = v_flex().debug_selector(move || id("source")).gap_2();
    let message = store_message(runner.clone(), status.state)?;
    if status.state == SourceState::NotChecked {
        return Some(
            line.text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(message)
                .into_any_element(),
        );
    }
    let fix = status.fix().and_then(|fix| match fix {
        SourceFix::SignInAgain => {
            let slot = expired_slot(&data.accounts);
            let runner = data.runner.clone();
            Some(
                Button::new("source-sign-in")
                    .debug_selector(move || id("sign-in"))
                    .small()
                    .label(fix_label(SourceFix::SignInAgain))
                    .on_click(move |_, window, cx| {
                        open_account_login_dialog(runner.clone(), slot.clone(), window, cx);
                    }),
            )
        }
        SourceFix::TryAgain => Some(
            Button::new("source-retry")
                .debug_selector(move || id("retry"))
                .small()
                .outline()
                .label(fix_label(SourceFix::TryAgain))
                .loading(retrying)
                .on_click(retry),
        ),
        SourceFix::ChooseFolder | SourceFix::GrantAccess | SourceFix::OpenFolder => None,
    });
    Some(
        source_warning(
            line,
            ElementId::Name(format!("store-alert-{}", runner.id()).into()),
            message,
            Some(status.checked_at),
            fix,
            Some(Source::Store(runner.clone())),
            cx,
        )
        .into_any_element(),
    )
}

/// The account "Sign in again" logs in to: the refused one, else the one in
/// use.
fn expired_slot(accounts: &[StoreAccount]) -> Option<String> {
    accounts
        .iter()
        .find(|a| a.expired.is_some())
        .or_else(|| accounts.iter().find(|a| a.signed_in))
        .map(|a| a.slot.clone())
}

/// Open the login dialog for a store whose saved login was refused.
pub fn sign_in_again(runner: Runner, window: &mut Window, cx: &mut App) {
    let slot = expired_slot(irori_ui::models(cx).accounts.read(cx).accounts(&runner));
    open_account_login_dialog(runner, slot, window, cx);
}
