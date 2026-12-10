//! Changes made outside the app show up in it: the Loomfox folder is watched (tasks, foxes,
//! projects, companies), and the session host is asked for new sessions, so a task created and
//! an agent launched from the `loomfox` CLI appear as a sidebar row and a tab in it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::Context;
use notify::{RecursiveMode, Watcher};

use super::Shell;

/// How often the app looks for folder changes (batched) and for new host sessions.
const TICK: Duration = Duration::from_millis(500);
const SESSIONS_EVERY: u32 = 3;
/// How often task states are worked out again from the clock alone (every 60s), so one that
/// goes quiet reads "No update in 1h" without a file changing.
const REDERIVE_EVERY: u32 = 120;

/// Whether a change at `path` can change what the app shows. The code in repositories and task
/// folders, git's files and session logs change all the time and don't.
pub(super) fn relevant(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else { return false };
    let parts: Vec<&str> = rel.iter().filter_map(|part| part.to_str()).collect();
    if parts.contains(&".git") {
        return false;
    }
    match parts.iter().position(|part| *part == "projects") {
        // Inside a project: only its task files and project.toml (and the project folder itself).
        Some(ix) => matches!(&parts[ix + 1..], [] | [_] | [_, "project.toml"] | [_, "tasks", ..]),
        None => true,
    }
}

impl Shell {
    /// Task states again from the clock, without a reload; redrawn while any run is listed, as
    /// its "No update in 1h" and "Interrupted 2h ago" read the clock too.
    fn rederive(&mut self, cx: &mut Context<Self>) {
        let changed = crate::data::rederive(&mut self.companies);
        if changed || self.companies.iter().any(|company| !company.home.runs.is_empty()) {
            cx.notify();
        }
    }

    pub(super) fn follow_changes(&mut self, cx: &mut Context<Self>) {
        let dirty = Arc::new(AtomicBool::new(false));
        if let Some(root) = self.root.clone() {
            let flag = dirty.clone();
            let watch_root = root.clone();
            let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event
                    && event.paths.iter().any(|path| relevant(&watch_root, path))
                {
                    flag.store(true, Ordering::Relaxed);
                }
            });
            match watcher {
                Ok(mut watcher) => match watcher.watch(&root, RecursiveMode::Recursive) {
                    Ok(()) => self._watcher = Some(watcher),
                    Err(error) => eprintln!("loomfox: not watching {} ({error})", root.display()),
                },
                Err(error) => eprintln!("loomfox: no folder watcher ({error})"),
            }
        }
        cx.spawn(async move |this, cx| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(TICK).await;
                tick = tick.wrapping_add(1);
                if this.update(cx, |this, cx| this.watch_sessions(cx)).is_err() {
                    return;
                }
                if dirty.swap(false, Ordering::Relaxed) && this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    return;
                }
                if tick.is_multiple_of(REDERIVE_EVERY) && this.update(cx, |this, cx| this.rederive(cx)).is_err() {
                    return;
                }
                if !tick.is_multiple_of(SESSIONS_EVERY) {
                    continue;
                }
                let Some(host) = crate::host::shared() else { continue };
                let Ok(sessions) = cx.background_executor().spawn(async move { host.list() }).await else { continue };
                let gone = this
                    .update(cx, |this, cx| {
                        // A program the host stopped running changes where its task stands.
                        let changed = crate::data::set_host_sessions(&sessions);
                        let new = sessions.iter().any(|info| !this.seen_sessions.contains(&info.id));
                        if changed && !new {
                            this.refresh(cx);
                        }
                        if new {
                            // Its task row may be new too.
                            this.refresh(cx);
                            this.pick_up(sessions, false, cx);
                            cx.notify();
                        }
                    })
                    .is_err();
                if gone {
                    return;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::relevant;

    #[test]
    fn only_changes_that_show_count() {
        let root = Path::new("/l");
        let project = "/l/globes/demo/companies/kitsune_studio/projects/booking";
        for path in [
            "/l/globes/demo/companies/kitsune_studio/company.toml".to_string(),
            "/l/globes/demo/companies/kitsune_studio/foxes/ren/fox.toml".into(),
            "/l/globes/demo/companies/kitsune_studio/projects/payments".into(),
            format!("{project}/project.toml"),
            format!("{project}/tasks/5-add-sms-reminders.md"),
        ] {
            assert!(relevant(root, Path::new(&path)), "{path}");
        }
        for path in [
            format!("{project}/repo/src/server.js"),
            format!("{project}/work/5-add-sms-reminders/reminders.js"),
            format!("{project}/sessions/2026-12-04-101500-a1b2c3.jsonl"),
            format!("{project}/worktrees/kit-booking-calendar/calendar.js"),
            "/l/globes/demo/companies/kitsune_studio/foxes/ren/.git/index".into(),
            "/elsewhere/project.toml".into(),
        ] {
            assert!(!relevant(root, Path::new(&path)), "{path}");
        }
    }
}
