//! The Activity button: the sidebar switches to Activity, as Orca's does. Events come from what the app
//! already watches (each tab's session status and exit, task statuses as they are read, the
//! Merge dialog's result); nothing new is detected.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, EntityId, FontWeight, Window, div, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_core::task::TaskStatus;

use crate::shell::Shell;
use crate::shell::molecules::foxes::fox_badge;
use crate::activity::{self, Event, Filter, Kind, Log};
use crate::tokens::brand;
use crate::data::CompanyView;
use crate::tokens::icons::{CIRCLE_ALERT, GALLERY_VERTICAL_END, GIT_BRANCH, icon};
use crate::shell::organisms::terminal_view::Launch;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

pub(in crate::shell) struct ActivityUi {
    /// The sidebar shows Activity instead of the projects.
    pub showing: bool,
    pub log: Log,
    pub filter: Filter,
    /// Each tab's last seen status; a tab seen for the first time only seeds it, so sessions
    /// restored at startup don't fill the inbox.
    pub seen: HashMap<EntityId, (SessionStatus, bool)>,
}

impl ActivityUi {
    pub fn new() -> Self {
        Self { showing: false, log: Log::load(), filter: Filter::All, seen: HashMap::new() }
    }
}

impl Shell {
    fn company_path_key(&self) -> String {
        self.current_company().map(|company| company.path.to_string_lossy().to_string()).unwrap_or_default()
    }

    pub(in crate::shell) fn activity_unread(&self) -> usize {
        self.activity.log.unread(&self.company_path_key())
    }

    pub(in crate::shell) fn toggle_activity(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.activity.showing = !self.activity.showing;
        cx.notify();
    }

    /// Logs an event for the row at `path` in the current company.
    pub(in crate::shell) fn log_activity(&mut self, path: &Path, kind: Kind, text: String, agent: Option<String>) {
        // The company the folder is in: tabs of every company are watched, not only the one shown.
        let company = self.companies.iter().find(|company| company.rows.iter().any(|row| row.path == path));
        let Some(company) = company.or_else(|| self.current_company()) else { return };
        let row = company.rows.iter().find(|row| row.path == path);
        let project = row
            .and_then(|row| company.projects.get(row.project))
            .map(|project| project.name.clone())
            .unwrap_or_default();
        let event = Event {
            id: 0,
            at: 0,
            kind,
            company: company.path.to_string_lossy().to_string(),
            path: path.to_path_buf(),
            project,
            task: row.and_then(|row| row.task.as_ref()).map(|task| task.title.clone()),
            fox: row.and_then(|row| row.fox.clone()),
            agent,
            text,
            read: false,
        };
        self.activity.log.push(event);
        self.activity.log.save();
    }

    /// Compares every tab's status with the last seen one and logs what changed: an agent that
    /// needs you, one that finished its turn, a program that ended with an error.
    pub(in crate::shell) fn watch_sessions(&mut self, cx: &mut Context<Self>) {
        let mut found = Vec::new();
        for (path, set) in &self.tab_sets {
            for tab in set.tabs() {
                let Some(view) = tab.terminal() else { continue };
                let view = view.read(cx);
                let agent = match view.launch() {
                    Launch::Agent(agent) => Some(agent.name.clone()),
                    Launch::Shell => None,
                };
                found.push((
                    tab.terminal().map(|view| view.entity_id()),
                    path.clone(),
                    view.status(),
                    view.exit(),
                    agent,
                    view.status_detail().map(str::to_string),
                ));
            }
        }
        let mut events = Vec::new();
        let mut live = std::collections::HashSet::new();
        for (id, path, status, exit, agent, detail) in found {
            let Some(id) = id else { continue };
            live.insert(id);
            let Some((before, exited)) = self.activity.seen.insert(id, (status, exit.is_some())) else { continue };
            if before == status && exited == exit.is_some() {
                continue;
            }
            let who = agent.clone().unwrap_or_else(|| "The shell".into());
            match (status, exit) {
                // Exit 0 reads as Ready, any other end as NeedsYou (even one already waiting).
                (SessionStatus::NeedsYou, Some(code)) if !exited => {
                    let how = code.map(|code| format!("code {code}")).unwrap_or_else(|| "a signal".into());
                    events.push((path, Kind::Failed, format!("{who} ended with {how}."), agent));
                },
                (SessionStatus::NeedsYou, None) if agent.is_some() => {
                    let text = detail.filter(|detail| !detail.trim().is_empty()).unwrap_or(format!("{who} needs you."));
                    events.push((path, Kind::NeedsYou, text, agent));
                },
                (SessionStatus::Ready, None) if agent.is_some() && before == SessionStatus::Working => {
                    let changes = self.git.get(&path).map(|status| status.changed).unwrap_or(0);
                    let text = match changes {
                        0 => format!("{who} finished its turn."),
                        1 => format!("{who} finished its turn with 1 file changed."),
                        n => format!("{who} finished its turn with {n} files changed."),
                    };
                    events.push((path, Kind::Finished, text, agent));
                },
                _ => {},
            }
        }
        // Closed tabs are forgotten (closing is never an event).
        self.activity.seen.retain(|id, _| live.contains(id));
        if !events.is_empty() {
            for (path, kind, text, agent) in events {
                self.log_activity(&path, kind, text, agent);
            }
            cx.notify();
        }
    }

    /// Tasks that moved to Review since the last read (by the CLI, an agent or the app).
    pub(in crate::shell) fn note_reviews(&mut self, before: &[CompanyView]) {
        let Some(company) = self.current_company() else { return };
        let Some(old) = before.iter().find(|old| old.path == company.path) else { return };
        let moved: Vec<(PathBuf, String)> = company
            .rows
            .iter()
            .filter_map(|row| {
                let task = row.task.as_ref()?;
                let was = old.rows.iter().filter_map(|old| old.task.as_ref().filter(|_| old.project == row.project));
                let was = was.into_iter().find(|old| old.key == task.key)?;
                (task.status == TaskStatus::Review && was.status != TaskStatus::Review)
                    .then(|| (row.path.clone(), format!("\"{}\" is ready for review.", task.title)))
            })
            .collect();
        for (path, text) in moved {
            self.log_activity(&path, Kind::Review, text, None);
        }
    }

    fn open_activity(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        self.activity.log.mark_read(event.id);
        self.activity.log.save();
        let path = self.row_path(&event.path).unwrap_or(event.path.clone());
        if self.rows().iter().any(|row| row.path == path) {
            self.select_worktree(Some(path), window, cx);
        }
        cx.notify();
    }

    /// The Activity header's actions: the Activity button (pressed) and Mark all read.
    pub(in crate::shell) fn activity_header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let unread = self.activity_unread();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .mt_1()
            .h(px(32.0))
            .child(
                div()
                    .pl_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child("Activity"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, _| {
                                if let Some(bounds) = bounds.first() {
                                    crate::probe::record("hdr-markread", *bounds);
                                }
                            })
                            .child(
                                Button::new("mark-all-read", "Mark all read")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Xs)
                                    .disabled(unread == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let company = this.company_path_key();
                                        this.activity.log.mark_all_read(&company);
                                        this.activity.log.save();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("activity-close")
                            .rounded(px(6.0))
                            .bg(brand::panel_raised())
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_activity(window, cx)))
                            .child(crate::shell::organisms::tasks::icon_button(
                                "activity-button-on",
                                "hdr-activity".into(),
                                GALLERY_VERTICAL_END,
                                "Close Activity".into(),
                                theme,
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The inbox: filter chips, then the company's events, newest first.
    pub(in crate::shell) fn activity_body(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let company = self.company_path_key();
        let filter = self.activity.filter;
        let chips = div()
            .flex()
            .gap_1()
            .px_1()
            .pb_1()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("activity-filter-", &bounds))
            .children(Filter::ALL.into_iter().map(|choice| {
                let on = choice == filter;
                div()
                    .id(("activity-filter", choice as usize))
                    .px_2()
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .text_xs()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { theme.border } else { gpui::transparent_black() })
                    .when(on, |this| this.bg(brand::panel_raised()).text_color(theme.foreground))
                    .when(!on, |this| this.text_color(theme.muted_foreground))
                    .hover(|style| style.text_color(theme.foreground))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activity.filter = choice;
                        cx.notify();
                    }))
                    .child(choice.label())
            }));
        let now = activity::now();
        let events: Vec<Event> = self
            .activity
            .log
            .events
            .iter()
            .rev()
            .filter(|event| event.company == company && filter.shows(event.kind))
            .cloned()
            .collect();
        let mut out = vec![chips.into_any_element()];
        if events.is_empty() {
            out.push(
                div()
                    .px_2()
                    .py_4()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(if filter == Filter::All {
                        "You’re all caught up"
                    } else {
                        "No matching activity"
                    }))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Agents waiting on you, finished turns, tasks ready for review and failures show up here.",
                    ))
                    .into_any_element(),
            );
            return out;
        }
        let profiles = self.current_company().map(|company| company.profiles.clone()).unwrap_or_default();
        for (n, event) in events.into_iter().enumerate() {
            let read = event.read;
            let profile = event.fox.as_deref().and_then(|fox| profiles.iter().find(|p| p.id == fox));
            let who = match (&event.fox, &event.agent) {
                (Some(fox), Some(agent)) => {
                    format!("{} · {agent}", profile.map(|p| p.name.clone()).unwrap_or(fox.clone()))
                },
                (Some(fox), None) => profile.map(|p| p.name.clone()).unwrap_or(fox.clone()),
                (None, Some(agent)) => agent.clone(),
                (None, None) => event.project.clone(),
            };
            let avatar = match (&event.fox, event.kind) {
                (_, Kind::Failed | Kind::MergeFailed) => {
                    icon(CIRCLE_ALERT).size(px(16.0)).text_color(brand::fox_orange()).into_any_element()
                },
                (Some(fox), _) => {
                    let name = profile.map(|p| p.name.clone()).unwrap_or(fox.clone());
                    fox_badge(&name, profile.and_then(|p| p.portrait.as_ref()), 16.0)
                },
                (None, _) => icon(GIT_BRANCH).size(px(16.0)).text_color(theme.muted_foreground).into_any_element(),
            };
            let context = match &event.task {
                Some(task) => format!("{} · {task}", event.project),
                None => event.project.clone(),
            };
            let open = event.clone();
            out.push(
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record(format!("activity-row-{n}"), *bounds);
                        }
                    })
                    .child(
                        div()
                            .id(("activity-row", event.id as usize))
                            .flex()
                            .items_start()
                            .gap_2()
                            .px(px(6.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(brand::panel_raised()))
                            .on_click(cx.listener(move |this, _, window, cx| this.open_activity(&open, window, cx)))
                            .child(div().mt(px(2.0)).flex_none().when(read, |this| this.opacity(0.6)).child(avatar))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_sm()
                                                    .font_weight(if read {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::SEMIBOLD
                                                    })
                                                    .text_color(if read {
                                                        theme.muted_foreground
                                                    } else {
                                                        theme.foreground
                                                    })
                                                    .child(who),
                                            )
                                            .when(!read, |this| {
                                                this.child(
                                                    div().flex_none().size(px(6.0)).rounded_full().bg(brand::ready()),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(activity::ago(event.at, now)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .line_clamp(2)
                                            .text_color(if read { theme.muted_foreground } else { theme.foreground })
                                            .child(event.text.clone()),
                                    )
                                    .child(
                                        div().truncate().text_xs().text_color(theme.muted_foreground).child(context),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}
