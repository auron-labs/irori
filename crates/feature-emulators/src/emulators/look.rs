//! A system's Look in its platform dialog, offered only while the system's
//! emulator offers Looks for it.

use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window,
};
use irori_engines::{EngineRef, Look, System};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::platform_dialog::PlatformDialog;
use crate::common::muted_xs;

/// One Look in a system's picker.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LookChoice {
    value: SharedString,
    title: SharedString,
}

impl SelectItem for LookChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// The preset's name and its plain description.
fn look_text(look: Look) -> (SharedString, SharedString) {
    match look {
        Look::Sharp => (
            t("manage.emulators.look.sharp"),
            t("manage.emulators.look.sharp_description"),
        ),
        Look::Smooth => (
            t("manage.emulators.look.smooth"),
            t("manage.emulators.look.smooth_description"),
        ),
        Look::Crt => (
            t("manage.emulators.look.crt"),
            t("manage.emulators.look.crt_description"),
        ),
        Look::HandheldLcd => (
            t("manage.emulators.look.handheld_lcd"),
            t("manage.emulators.look.handheld_lcd_description"),
        ),
    }
}

/// The Looks the system's emulator `choice` offers for it, the default first.
fn offered(system: &str, choice: Option<&EngineRef>) -> Vec<Look> {
    choice.map_or_else(Vec::new, |c| irori_engines::look::offered_by(c, system))
}

/// The system's emulator offers Looks for it.
fn applies(system: &System, choice: Option<&EngineRef>) -> bool {
    !offered(&system.id, choice).is_empty()
}

/// Every word of the lower-case `query` starts a word of `keywords`, so
/// "scan" finds "scanlines" but "nes" does not.
fn words_match(keywords: &str, query: &str) -> bool {
    let mut words = query.split_whitespace().peekable();
    words.peek().is_some() && words.all(|q| keywords.split_whitespace().any(|k| k.starts_with(q)))
}

/// The page search `query` names the Look row (shader, scanlines, CRT...).
pub(super) fn keywords_match(system: &System, choice: Option<&EngineRef>, query: &str) -> bool {
    applies(system, choice)
        && words_match(&t("manage.emulators.look.keywords").to_lowercase(), query)
}

impl PlatformDialog {
    /// The system's Looks in the select, its current Look selected and its
    /// default marked; no select while its emulator offers none.
    pub(super) fn sync_look_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let statuses = self.statuses.clone().unwrap_or_default();
        let looks = offered(
            &self.system_id,
            b.system_engine(&self.system_id, &statuses).as_ref(),
        );
        if looks.is_empty() {
            self.look_select = None;
            return;
        }
        let items: Vec<LookChoice> = looks
            .iter()
            .enumerate()
            .map(|(i, look)| {
                let name = look_text(*look).0;
                LookChoice {
                    value: look.as_str().into(),
                    title: if i == 0 {
                        t_args(
                            "manage.emulators.look.recommended",
                            &[("look", name.as_ref())],
                        )
                    } else {
                        name
                    },
                }
            })
            .collect();
        let ix = b
            .system_look(&self.system_id, &statuses)
            .and_then(|l| looks.iter().position(|x| *x == l))
            .map(|row| IndexPath::default().row(row));
        if let Some(select) = &self.look_select {
            select.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                s.set_selected_index(ix, window, cx);
            });
            return;
        }
        let select = cx.new(|cx| SelectState::new(items, ix, window, cx));
        self._subscriptions.push(cx.subscribe_in(
            &select,
            window,
            |this, _, e: &SelectEvent<Vec<LookChoice>>, _, cx| {
                let SelectEvent::Confirm(Some(value)) = e else {
                    return;
                };
                // The default (the first Look the system's emulator offers) is
                // stored as no choice, so it follows the built-in default
                // should that change.
                let statuses = this.statuses.clone().unwrap_or_default();
                let id = this.system_id.clone();
                let engine = backend(cx).system_engine(&id, &statuses);
                let default = offered(&id, engine.as_ref()).first().copied();
                let look = Look::parse(value).filter(|l| Some(*l) != default);
                let b = backend(cx);
                drop(
                    b.clone()
                        .spawn_blocking(move || b.set_system_look(&id, look)),
                );
            },
        ));
        self.look_select = Some(select);
    }

    /// The Look row, while the system's emulator applies Looks to it.
    pub(super) fn render_look(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let select = self.look_select.as_ref()?;
        let description = select
            .read(cx)
            .selected_value()
            .and_then(|v| Look::parse(v))
            .map(|l| look_text(l).1);
        Some(
            v_flex()
                .debug_selector(|| "platform-look".into())
                .gap_1()
                .child(muted_xs(t("manage.emulators.look.label"), cx))
                .child(Select::new(select).small())
                .children(description.map(|d| muted_xs(d, cx)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applies_to(system: &str, engine: &str) -> bool {
        let system = irori_engines::systems::get(system).expect("system in the catalog");
        applies(system, EngineRef::parse(engine).as_ref())
    }

    #[test]
    fn search_words_match_keyword_prefixes_only() {
        let keywords = "look shader scanlines crt filter";
        for query in ["scan", "crt", "shader", "look sh"] {
            assert!(words_match(keywords, query), "{query}");
        }
        for query in ["nes", "lines", "", "  "] {
            assert!(!words_match(keywords, query), "{query}");
        }
    }

    #[test]
    fn the_row_shows_where_the_emulator_applies_a_look_to_the_system() {
        assert!(applies_to("psx", "retroarch:swanstation"));
        assert!(applies_to("psx", "duckstation"));
        assert!(applies_to("ps2", "pcsx2"));
        assert!(!applies_to("psx", "epsxe"));
        assert!(!applies_to("scummvm", "retroarch:scummvm"));
    }
}
