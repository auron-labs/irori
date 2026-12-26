//! The sources whose games may be missing, from the quick menu: each says
//! why in plain words, and Confirm takes its one-click fix. The entry and the
//! list only show while something is wrong.

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
    div, relative, rems,
};
use irori_core::{ImportSource, Runner, SourceFix};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;
use irori_ui::source_problems::{
    Source, SourceProblem, SourceProblems, checked_line, choose_folder, fix_label, source_problems,
};
use irori_ui::{hooks, models};

use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;

pub(super) struct SourcesState {
    pub problems: Entity<SourceProblems>,
    /// Sources being read again.
    fixing: Vec<Source>,
    scroll: ScrollHandle,
}

impl SourcesState {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            problems: source_problems(cx),
            fixing: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl BigPictureView {
    pub(super) fn open_sources(&mut self, cx: &App) {
        self.sources.scroll.scroll_to_item(0);
        let first = self.sources.problems.read(cx).list().first();
        self.overlay = Some(Overlay::Sources {
            focused: first.map(|p| p.source.clone()),
        });
    }

    pub(super) fn sources_input(
        &mut self,
        focused: Option<Source>,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let problems = self.sources.problems.read(cx).list();
        let last = problems.len().saturating_sub(1);
        let ix = row_of(problems, focused.as_ref());
        let focused = problems.get(ix).cloned();
        let next = match input {
            GamepadInput::Up => ix.saturating_sub(1),
            GamepadInput::Down => (ix + 1).min(last),
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(problem) = focused {
                    self.fix_source(problem, window, cx);
                }
                return;
            }
            GamepadInput::Back | GamepadInput::Search | GamepadInput::Menu => {
                self.overlay = None;
                return;
            }
            _ => return,
        };
        self.sources.scroll.scroll_to_item(next);
        self.overlay = Some(Overlay::Sources {
            focused: problems.get(next).map(|p| p.source.clone()),
        });
    }

    fn fix_source(&mut self, problem: SourceProblem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fix) = problem.status.fix() else {
            return;
        };
        match (fix, problem.source) {
            (SourceFix::TryAgain, source) => self.read_again(source, window, cx),
            (SourceFix::SignInAgain, Source::Store(runner)) => {
                self.overlay = None;
                // A clicked row gives Big Picture the focus back, so the
                // login opens after that.
                window.defer(cx, move |window, cx| {
                    hooks::sign_in_again(runner, window, cx)
                });
            }
            (SourceFix::OpenFolder, Source::Folder(folder)) => {
                cx.reveal_path(&irori_core::paths::expand_home(&folder));
            }
            (SourceFix::ChooseFolder | SourceFix::GrantAccess, Source::Folder(folder)) => {
                let chosen = choose_folder(cx);
                cx.spawn_in(window, async move |_, cx| {
                    let Some(path) = chosen.await else {
                        return;
                    };
                    let Ok(task) = cx.update(|_, cx| {
                        let b = irori_ui::backend(cx);
                        irori_ui::run(cx, async move { b.replace_rom_folder(&folder, path).await })
                    }) else {
                        return;
                    };
                    // How the scan went shows on the folder's own line.
                    if let Err(e) = task.await {
                        tracing::warn!("replacing a ROM folder: {e:#}");
                    }
                })
                .detach();
            }
            // No other source offers these.
            (
                SourceFix::SignInAgain
                | SourceFix::OpenFolder
                | SourceFix::ChooseFolder
                | SourceFix::GrantAccess,
                _,
            ) => {}
        }
    }

    /// Refresh the store, scan the folders or import from the launcher again.
    fn read_again(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if self.sources.fixing.contains(&source) {
            return;
        }
        self.sources.fixing.push(source.clone());
        let task: Task<Result<()>> = match &source {
            Source::Store(runner) => refresh(runner.clone(), true, cx),
            Source::Folder(_) => refresh(Runner::Emulation, false, cx),
            Source::Import(launcher) => import(*launcher, cx),
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sources.fixing.retain(|s| *s != source);
                match (result, &source) {
                    (Ok(()), Source::Import(_)) => models::refresh_library(false, cx),
                    (Err(e), Source::Import(launcher)) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "bigpicture.error.import_source",
                            &[("launcher", launcher.name())],
                        )),
                        cx,
                    ),
                    // The source's own line says how it went.
                    (Err(e), _) => tracing::debug!("reading a source again: {e:#}"),
                    (Ok(()), _) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sources_dialog(
        &self,
        focused: Option<Source>,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let problems = self.sources.problems.read(cx).list().to_vec();
        let ix = row_of(&problems, focused.as_ref());
        let rows: Vec<AnyElement> = problems
            .into_iter()
            .enumerate()
            .map(|(i, problem)| self.source_row(i, problem, i == ix, c, cx))
            .collect();
        let title = t("bigpicture.sources.title");
        let dialog = v_flex()
            .id("bp-sources")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(rems(40.))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .max_h(relative(0.85))
            .p_8()
            .gap_4()
            .rounded(c.radius_lg)
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .child(div().text_2xl().font_bold().line_clamp(2).child(title))
            .child(
                v_flex()
                    .id("bp-sources-list")
                    .min_h_0()
                    .gap_2()
                    .overflow_y_scroll()
                    .track_scroll(&self.sources.scroll)
                    .children(rows),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-sources-in", dialog))
            .into_any_element()
    }

    fn source_row(
        &self,
        i: usize,
        problem: SourceProblem,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = problem.name();
        let message = problem.message().unwrap_or_default();
        let fix = problem.status.fix().map(fix_label);
        let spoken: SharedString = [Some(&name), Some(&message), fix.as_ref()]
            .into_iter()
            .flatten()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(". ")
            .into();
        let busy = self.sources.fixing.contains(&problem.source);
        h_flex()
            .id(("bp-source", i))
            .debug_selector(move || format!("bp-source-{i}"))
            .role(Role::MenuItem)
            .aria_label(spoken)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .w_full()
            .flex_shrink_0()
            .p_4()
            .gap_4()
            .items_center()
            .rounded(c.radius_lg)
            .cursor_pointer()
            .map(|d| {
                if focused {
                    d.bg(c.foreground).text_color(c.background)
                } else {
                    d.text_color(c.foreground)
                        .hover(|s| s.bg(c.foreground.opacity(0.08)))
                }
            })
            .child(Icon::new(IconName::TriangleAlert))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    // A folder's own name is at the end of its path.
                    .child(
                        div()
                            .text_lg()
                            .font_bold()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .child(name),
                    )
                    .child(div().child(message))
                    .child(
                        div()
                            .text_sm()
                            .opacity(0.7)
                            .child(checked_line(problem.status.checked_at)),
                    ),
            )
            .when(busy, |d| d.child(Spinner::new()))
            .children(fix.map(|fix| div().flex_shrink_0().font_bold().child(fix)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.overlay = Some(Overlay::Sources {
                    focused: Some(problem.source.clone()),
                });
                this.focus.focus(window, cx);
                this.fix_source(problem.clone(), window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

/// The focused source's row; the first once it has nothing left to show.
fn row_of(problems: &[SourceProblem], focused: Option<&Source>) -> usize {
    problems
        .iter()
        .position(|p| Some(&p.source) == focused)
        .unwrap_or(0)
}

fn refresh(runner: Runner, full: bool, cx: &App) -> Task<Result<()>> {
    let b = irori_ui::backend(cx);
    let task = irori_ui::run(cx, async move { b.refresh_store(&runner, full).await });
    cx.spawn(async move |_| task.await)
}

/// The import the launcher's "Try again" in Settings runs.
fn import(launcher: ImportSource, cx: &mut App) -> Task<Result<()>> {
    let summary = match launcher {
        ImportSource::Heroic => {
            let task = hooks::import_from_heroic(cx);
            return cx.spawn(async move |_| task.await.map(drop));
        }
        ImportSource::Lutris => hooks::import_from_lutris(cx),
        ImportSource::Bottles => hooks::import_from_bottles(cx),
        ImportSource::Faugus => hooks::import_from_faugus(cx),
    };
    cx.spawn(async move |_| summary.await.map(drop))
}
