//! Terminal tabs that outlive their programs and the session host. Every terminal tab you
//! haven't closed is kept (`UiState::open_sessions`, by its session file): its row stays, with
//! its final state, until you press Close. A tab whose program went with the host is started
//! again in its place on the host answering now ([`loomfox_host::recover`]): the same session
//! and run, its agent resuming its own conversation, no prompt sent. Nothing here starts a new
//! run or a session you closed.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::{AnyElement, App, AppContext, Context, Entity, div, prelude::*, px};
use loomfox_term::GridSize;

use crate::shell::Shell;
use crate::shell::organisms::terminal_view::{Launch, TerminalView};
use crate::tabs::Tab;
use crate::tokens::brand;
use crate::tokens::theme::Theme;

impl Shell {
    /// Saves which session file each row's terminal tabs show, when that changed.
    pub(in crate::shell) fn save_open_sessions(&mut self, cx: &App) {
        let mut open: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (path, layout) in &self.tab_sets {
            let files: Vec<String> = layout
                .tabs()
                .filter_map(|tab| tab.terminal())
                .filter_map(|view| view.read(cx).session_path().map(|file| file.to_string_lossy().into_owned()))
                .collect();
            if !files.is_empty() {
                open.insert(path.to_string_lossy().into_owned(), files);
            }
        }
        if open != self.projects.state.open_sessions {
            self.projects.state.open_sessions = open;
            self.projects.state.save();
        }
    }

    /// Starts again in place every terminal tab whose program went with the host that ran it,
    /// on the host answering now. Run when a new host answers.
    pub(in crate::shell) fn recover_lost(&mut self, cx: &mut Context<Self>) {
        let Some(host) = crate::host::shared() else { return };
        let Ok(listed) = host.list() else { return };
        let mut lost = Vec::new();
        for (path, layout) in &self.tab_sets {
            for pane in layout.order() {
                let Some(tabs) = layout.pane(pane) else { continue };
                for (ix, tab) in tabs.tabs.iter().enumerate() {
                    let Some(view) = tab.terminal() else { continue };
                    let view = view.read(cx);
                    let Some(file) = view.session_path() else { continue };
                    let elsewhere = view.host_key().is_some_and(|(pid, _)| pid != host.host_pid);
                    if view.lost_with_host() && elsewhere && loomfox_host::recover::to_recover(file, &listed) {
                        lost.push((path.clone(), pane, ix, file.to_path_buf(), view.launch().clone()));
                    }
                }
            }
        }
        for (path, pane, ix, file, launch) in lost {
            let Some(view) = self.respawn(&host, &file, launch, cx) else { continue };
            self.watch_terminal(&view, cx);
            if let Some(slot) = self.tab_sets.get_mut(&path).and_then(|layout| layout.pane_mut(pane)).and_then(|pane| pane.tabs.get_mut(ix)) {
                slot.tab = Tab::Terminal(view);
            }
        }
        cx.notify();
    }

    /// At start, after the tabs the host still runs are shown: the other tabs you hadn't closed.
    /// One whose program went with the host starts again in its place; one whose program ended
    /// shows how it ended, until you close it.
    pub(in crate::shell) fn restore_saved(&mut self, cx: &mut Context<Self>) {
        let Some(host) = crate::host::shared() else { return };
        // What the host runs is shown by `pick_up`, never started again: without its word,
        // nothing is.
        let Ok(listed) = host.list() else { return };
        let shown: HashSet<PathBuf> = self
            .tab_sets
            .values()
            .flat_map(|layout| layout.tabs())
            .filter_map(|tab| tab.terminal())
            .filter_map(|view| view.read(cx).session_path().map(canonical))
            .collect();
        for (row, files) in self.projects.state.open_sessions.clone() {
            let path = PathBuf::from(row);
            if !path.is_dir() {
                continue;
            }
            for file in files.iter().map(PathBuf::from) {
                if shown.contains(&canonical(&file)) {
                    continue;
                }
                let Some(session) = loomfox_core::usage::read_session(&file, "") else { continue };
                // One you closed, and one the host still runs: not started again.
                if session.closed || (loomfox_core::run_end::exit_line(&file).is_none() && !loomfox_host::recover::to_recover(&file, &listed)) {
                    continue;
                }
                let launch = crate::shell::launch_of(Some(session.agent.as_str()), None);
                let fox = session.fox.clone().filter(|fox| !fox.is_empty());
                let view = if loomfox_host::recover::to_recover(&file, &listed) {
                    self.respawn(&host, &file, launch, cx)
                } else {
                    let name = match &launch {
                        Launch::Agent(spec) => spec.name.clone(),
                        Launch::Shell => "Terminal".to_string(),
                    };
                    let why = format!("This session {}. Close the tab, or open a new one with +.", ended_words(&session));
                    let mono = self.mono.clone();
                    Some(cx.new(|cx| TerminalView::ended(file.clone(), launch, name, why, mono, cx)))
                };
                if let Some(view) = view {
                    self.add_terminal_tab(&path, view, fox, cx);
                }
            }
        }
    }

    /// The host's word on its build, each time it lists its sessions: one of another build is
    /// swapped once nothing is working or asking, and until then the status bar offers it.
    /// `quiet`: by the host's own list, nothing it runs is working or asking
    /// ([`loomfox_host::upgrade::quiet`]); the app's view of its sessions must agree.
    pub(in crate::shell) fn note_host_build(&mut self, pid: u32, stale: bool, quiet: bool, cx: &mut Context<Self>) {
        let stale = (stale && !self.host_swapped).then_some(pid);
        if std::mem::replace(&mut self.stale_host, stale) != stale {
            cx.notify();
        }
        if stale.is_some() && quiet && crate::data::all_quiet(&self.companies) {
            self.swap_host(cx);
        }
    }

    /// Stops the stale host (off the UI thread: it can take [`STOP_GRACE`]); the next look at
    /// the host starts one of this build, and what went with the old one starts again in place
    /// ([`Self::recover_lost`]).
    ///
    /// [`STOP_GRACE`]: loomfox_host::upgrade::STOP_GRACE
    pub(in crate::shell) fn swap_host(&mut self, cx: &mut Context<Self>) {
        if self.stale_host.take().is_none() || self.host_swapped {
            return;
        }
        self.host_swapped = true;
        cx.notify();
        cx.background_executor()
            .spawn(async move {
                let (Some(dir), Some(host)) = (crate::host::dir(), crate::host::shared()) else { return };
                match loomfox_host::upgrade::retire(&dir, &host, loomfox_host::upgrade::STOP_GRACE) {
                    Ok(how) => eprintln!("loomfox: session host {} of build {:?} stopped ({how:?})", host.host_pid, host.build),
                    Err(error) => eprintln!("loomfox: the session host wasn't swapped ({error})"),
                }
            })
            .detach();
    }

    /// "Finish update: restart sessions": the host is of another build and something is working
    /// or asking, so it waits; a click swaps it now.
    pub(in crate::shell) fn restart_chip(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.stale_host?;
        Some(
            div()
                .id("restart-sessions-chip")
                .flex_none()
                .flex()
                .items_center()
                .px_2()
                .h(px(22.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .text_color(theme.foreground)
                .child("Finish update: restart sessions")
                .on_click(cx.listener(|this, _, _, cx| this.swap_host(cx)))
                .into_any_element(),
        )
    }

    /// The session in `file` started again on `host`, as a tab's view.
    fn respawn(
        &mut self,
        host: &std::sync::Arc<crate::host::client::Host>,
        file: &Path,
        launch: Launch,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        match loomfox_host::recover::respawn(host, file, &self.agents.specs, GridSize::default()) {
            Ok((terminal, info, _)) => {
                // Not ended again by a settle before the host next lists it.
                crate::data::host_session_started(file);
                let mono = self.mono.clone();
                let host = host.clone();
                Some(cx.new(|cx| TerminalView::hosted(&host, Ok(terminal), &info, launch, mono, cx)))
            },
            Err(why) => {
                eprintln!("loomfox: {} wasn't started again: {why}", file.display());
                None
            },
        }
    }
}

/// How a session ended, in a tab's words: "exited with code 2", "finished".
fn ended_words(session: &loomfox_core::usage::Session) -> String {
    match session.exit_code {
        Some(0) | None if session.exited => "finished".to_string(),
        Some(code) => format!("exited with code {code}"),
        None => "ended".to_string(),
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
