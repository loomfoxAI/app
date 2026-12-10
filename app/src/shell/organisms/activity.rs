//! The bell opens Activity in the sidebar, as Orca's does: one live row per agent tab, with its
//! status, its last message, whether it is unread and when it last changed. Its options menu
//! (filters, Group by, Compact mode, search, Mark all read, Clear completed) and each row's
//! menu follow Orca's. Events come from what the app already watches (each tab's session
//! status, exit and bell, task statuses as they are read, the Merge dialog's result); they
//! mark rows unread and post the system notifications Settings › Notifications allows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, App, ClipboardItem, Context, Entity, EntityId, FontWeight, SharedString, Window, div, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_core::task::TaskStatus;

use crate::activity::{self, Badge, Event, Filter, Kind, Log, Notice, Thread};
use crate::data::CompanyView;
use crate::panes::PaneId;
use crate::shell::Shell;
use crate::shell::organisms::terminal_view::{Launch, TerminalView};
use crate::tokens::brand;
use crate::tokens::icons::{BELL, ELLIPSIS, SEARCH, SLIDERS_HORIZONTAL, icon};
use crate::tokens::theme::Theme;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem, Submenu};
use crate::ui::input::TextInput;
use crate::ui::popover::{Align, Side};
use crate::ui::tooltip::Tooltip;
use crate::ui_state::{ActivityGroup, ActivityOptions};

pub(in crate::shell) struct ActivityUi {
    /// The sidebar shows Activity instead of the projects.
    pub showing: bool,
    pub log: Log,
    pub filter: Filter,
    /// Each tab's last seen status; a tab seen for the first time only seeds it, so sessions
    /// restored at startup don't fill the inbox.
    pub seen: HashMap<EntityId, (SessionStatus, bool)>,
    /// When each tab's status last changed (Unix seconds): its row's time.
    pub changed: HashMap<EntityId, i64>,
    /// Show search's box.
    pub search: Entity<TextInput>,
    pub options_open: bool,
    /// The row whose menu is open, by [`Thread::key`].
    pub menu: Option<String>,
    /// The Dock's count as last set, so it is set only when it changes.
    pub dock: Option<Option<usize>>,
}

impl ActivityUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            showing: false,
            log: Log::load(),
            filter: Filter::All,
            seen: HashMap::new(),
            changed: HashMap::new(),
            search: cx.new(|cx| TextInput::new(cx).bare().placeholder("Filter...")),
            options_open: false,
            menu: None,
            dock: None,
        }
    }
}

/// A row's key: its session file (which outlives the app), else the tab.
fn thread_key(view: &TerminalView, path: &Path, id: EntityId) -> String {
    match view.session_path() {
        Some(session) => session.to_string_lossy().to_string(),
        None => format!("{}#tab-{}", path.display(), id.as_u64()),
    }
}

/// The agent a tab is: its own, or the one running in front in a shell.
fn tab_agent(view: &TerminalView) -> Option<(String, String)> {
    match view.launch() {
        Launch::Agent(spec) => Some((spec.id.clone(), spec.name.clone())),
        Launch::Shell => view.front_agent().map(|spec| (spec.id.clone(), spec.name.clone())),
    }
}

impl Shell {
    fn company_path_key(&self) -> String {
        self.current_company().map(|company| company.path.to_string_lossy().to_string()).unwrap_or_default()
    }

    pub(in crate::shell) fn toggle_activity(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.activity.showing = !self.activity.showing;
        cx.notify();
    }

    /// Every agent tab as a row: the current company's (`only_current`), or every company's.
    /// A shell at its prompt is no agent and isn't listed.
    pub(in crate::shell) fn threads(&self, only_current: bool, cx: &App) -> Vec<Thread> {
        let mut out = Vec::new();
        for (path, layout) in &self.tab_sets {
            let has = |company: &&CompanyView| company.rows.iter().any(|row| &row.path == path);
            let company = if only_current { self.current_company().filter(has) } else { self.companies.iter().find(has) };
            let Some(company) = company else { continue };
            let row = company.rows.iter().find(|row| &row.path == path);
            let project = row.and_then(|row| company.projects.get(row.project));
            let worktree = match row.map(|row| (&row.task, &row.fox, row)) {
                Some((Some(task), _, _)) => task.title.clone(),
                Some((None, Some(fox), _)) => company.fox_name(fox),
                Some((None, None, row)) => row.label.clone(),
                None => path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
            };
            for tab in layout.tabs() {
                let Some(entity) = tab.terminal() else { continue };
                let view = entity.read(cx);
                let status = view.status();
                let agent = tab_agent(view);
                if view.is_one_off() || (agent.is_none() && status == SessionStatus::Idle) {
                    continue;
                }
                let (agent_id, agent) = agent.unwrap_or_else(|| ("shell".into(), "Terminal".into()));
                let id = entity.entity_id();
                let key = thread_key(view, path, id);
                let latest = self.activity.log.latest(&key, path);
                let run_title = view.session_path().and_then(|session| company.runs.get(session)).and_then(|run| run.title.clone());
                let title = crate::shell::organisms::agent_cards::session_title(view, run_title.as_deref(), tab.name.as_deref(), path);
                let detail = view
                    .status_detail()
                    .filter(|detail| status == SessionStatus::NeedsYou && !detail.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| latest.map(|event| event.text.clone()))
                    .unwrap_or_else(|| match status {
                        SessionStatus::NeedsYou => format!("{agent} needs you."),
                        SessionStatus::Failed => format!("{agent} failed."),
                        SessionStatus::Working => format!("{agent} is working."),
                        SessionStatus::Ready => format!("{agent} finished its turn."),
                        SessionStatus::Idle => format!("{agent} is idle."),
                    });
                let at = [latest.map(|event| event.at), self.activity.changed.get(&id).copied(), Some(view.opened() as i64)]
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap_or_default();
                out.push(Thread {
                    unread: self.activity.log.thread_unread(&key, path),
                    key,
                    path: path.clone(),
                    project: project.map(|project| project.name.clone()).unwrap_or_default(),
                    project_id: project.map(|project| project.id.clone()).unwrap_or_default(),
                    worktree: worktree.clone(),
                    agent_id,
                    agent,
                    title,
                    status,
                    detail,
                    at,
                });
            }
        }
        out
    }

    /// The bell's counts for the current company.
    pub(in crate::shell) fn activity_badge(&self, cx: &App) -> Badge {
        Badge::of(&self.threads(true, cx))
    }

    /// Logs an event for the row at `path` (`thread`: the agent's row; none for the worktree).
    pub(in crate::shell) fn log_activity(&mut self, path: &Path, kind: Kind, text: String, agent: Option<String>, thread: Option<String>) {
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
            thread,
        };
        self.activity.log.push(event);
        self.activity.log.save();
    }

    /// Compares every tab's status with the last seen one and logs what changed (an agent that
    /// needs you, one that finished its turn, one that failed), posts the notifications
    /// allowed, drains each tab's bell and keeps the Dock's count. Runs on the poll's tick and
    /// whenever a tab announces a status change.
    pub(in crate::shell) fn watch_sessions(&mut self, cx: &mut Context<Self>) {
        let mut found = Vec::new();
        for (path, set) in &self.tab_sets {
            for tab in set.tabs() {
                let Some(entity) = tab.terminal() else { continue };
                let view = entity.read(cx);
                found.push((
                    entity.clone(),
                    path.clone(),
                    view.status(),
                    view.exit(),
                    tab_agent(view).map(|(_, name)| name),
                    view.status_detail().map(str::to_string),
                    view.failed_exit_code(),
                    thread_key(view, path, entity.entity_id()),
                ));
            }
        }
        let now = activity::now();
        let mut events = Vec::new();
        let mut bells = Vec::new();
        let mut live = std::collections::HashSet::new();
        for (entity, path, status, exit, agent, detail, code, key) in found {
            let id = entity.entity_id();
            live.insert(id);
            let rang = entity.update(cx, |view, _| view.take_bell());
            let Some((before, exited)) = self.activity.seen.insert(id, (status, exit.is_some())) else {
                // Seen for the first time: a bell replayed with it doesn't count.
                self.activity.changed.insert(id, now);
                continue;
            };
            let who = agent.clone().unwrap_or_else(|| "The shell".into());
            if rang {
                bells.push((path.clone(), key.clone(), id, format!("{who} rang the bell.")));
            }
            if before == status && exited == exit.is_some() {
                continue;
            }
            self.activity.changed.insert(id, now);
            match (status, exit) {
                // Exit 0 reads as Ready, any other end as Failed.
                (SessionStatus::Failed, Some(code)) if !exited => {
                    let how = code.map(|code| format!("exit code {code}")).unwrap_or_else(|| "a signal".into());
                    events.push((path, Kind::Failed, format!("{who} ended with {how}."), agent, key, id));
                },
                // An agent's turn failed while it runs on (or one in front of a shell left).
                (SessionStatus::Failed, None) if agent.is_some() && before != SessionStatus::Failed => {
                    let text = match code {
                        Some(code) => format!("{who} failed with exit code {code}."),
                        None => format!("{who}'s turn failed."),
                    };
                    events.push((path, Kind::Failed, text, agent, key, id));
                },
                (SessionStatus::NeedsYou, None) if agent.is_some() => {
                    let text = detail.filter(|detail| !detail.trim().is_empty()).unwrap_or(format!("{who} needs you."));
                    events.push((path, Kind::NeedsYou, text, agent, key, id));
                },
                (SessionStatus::Ready, None) if agent.is_some() && before == SessionStatus::Working => {
                    let changes = self.git.get(&path).map(|status| status.changed).unwrap_or(0);
                    let text = match changes {
                        0 => format!("{who} finished its turn."),
                        1 => format!("{who} finished its turn with 1 file changed."),
                        n => format!("{who} finished its turn with {n} files changed."),
                    };
                    events.push((path, Kind::Finished, text, agent, key, id));
                },
                _ => {},
            }
        }
        // Closed tabs are forgotten (closing is never an event).
        self.activity.seen.retain(|id, _| live.contains(id));
        self.activity.changed.retain(|id, _| live.contains(id));
        let changed = !events.is_empty();
        for (path, kind, text, agent, key, id) in events {
            let notice = match kind {
                Kind::NeedsYou => Notice::NeedsInput,
                Kind::Failed => Notice::Failed,
                _ => Notice::Complete,
            };
            let body = format!("{}: {text}", self.worktree_name(&path));
            self.post_notice(notice, &key, &body, &path, id, cx);
            self.log_activity(&path, kind, text, agent, Some(key));
        }
        for (path, key, id, text) in bells {
            let body = format!("{}: {text}", self.worktree_name(&path));
            self.post_notice(Notice::Bell, &format!("{key}#bell"), &body, &path, id, cx);
        }
        self.update_dock(cx);
        if changed {
            cx.notify();
        }
    }

    /// A worktree's name in a notification: its task, its worker, or its folder.
    fn worktree_name(&self, path: &Path) -> String {
        let company = self.companies.iter().find(|company| company.rows.iter().any(|row| row.path == path));
        let row = company.and_then(|company| company.rows.iter().find(|row| row.path == path).map(|row| (company, row)));
        match row {
            Some((_, row)) if row.task.is_some() => row.task.as_ref().map(|task| task.title.clone()).unwrap_or_default(),
            Some((company, row)) if row.fox.is_some() => company.fox_name(row.fox.as_deref().unwrap_or_default()),
            Some((company, row)) => {
                let project = company.projects.get(row.project).map(|project| project.name.clone()).unwrap_or_default();
                format!("{project} · {}", row.label)
            },
            None => path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
        }
    }

    /// Sets the Dock's count when it changed.
    fn update_dock(&mut self, cx: &App) {
        let count = activity::dock_count(self.notification_settings(), &self.threads(false, cx));
        if self.activity.dock != Some(count) {
            self.activity.dock = Some(count);
            crate::platform::set_dock_badge(count);
        }
    }

    /// Tasks that moved to Review since the last read (by the CLI, an agent or the app): an
    /// unread event for every agent in that worktree.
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
            self.log_activity(&path, Kind::Review, text, None, None);
        }
    }

    /// Where row `key` is now: its worktree, pane and place in the pane.
    fn find_thread(&self, key: &str, cx: &App) -> Option<(PathBuf, PaneId, usize)> {
        self.tab_sets.iter().find_map(|(path, layout)| {
            layout.order().into_iter().find_map(|pane| {
                let tabs = &layout.pane(pane)?.tabs;
                tabs.iter().position(|tab| {
                    tab.terminal().is_some_and(|entity| thread_key(entity.read(cx), path, entity.entity_id()) == key)
                })
                .map(|ix| (path.clone(), pane, ix))
            })
        })
    }

    /// A row's click (and Open): its worktree and tab, read.
    fn open_thread(&mut self, thread: &Thread, window: &mut Window, cx: &mut Context<Self>) {
        self.activity.menu = None;
        self.activity.log.mark_thread_read(&thread.key, &thread.path);
        self.activity.log.save();
        if let Some((path, pane, ix)) = self.find_thread(&thread.key, cx) {
            self.select_worktree(Some(path), window, cx);
            self.activate_in(pane, ix, window, cx);
        }
        cx.notify();
    }

    /// The bell, in the Projects header and (pressed) in Activity's: opens and closes
    /// Activity. Its dot: something needs you or is unread; its tooltip counts them, as Orca's.
    pub(in crate::shell) fn notify_bell(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.activity.showing;
        let badge = self.activity_badge(cx);
        let button = div()
            .id("code-bell")
            .relative()
            .flex_none()
            .size(px(24.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .cursor_pointer()
            .when(on, |this| this.bg(theme.foreground.opacity(0.1)))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_activity(window, cx)))
            .child(icon(BELL).size(px(14.0)).text_color(if on { theme.foreground } else { theme.muted_foreground }))
            .when(badge.dot(), |this| {
                this.child(crate::shell::pages::onboarding::probed(
                    "code-bell-dot",
                    div()
                        .absolute()
                        .top(px(3.0))
                        .right(px(3.0))
                        .size(px(6.0))
                        .rounded_full()
                        .bg(if badge.needs > 0 { brand::fox_orange() } else { brand::ready() })
                        .border_1()
                        .border_color(brand::panel()),
                ))
            });
        let label = if on { "Turn off activity view" } else { "View activity" };
        let tip = match badge.summary() {
            Some(summary) => format!("{label}\n{summary}"),
            None => label.to_string(),
        };
        Tooltip::new("code-bell-tip", tip)
            .trigger(crate::shell::pages::onboarding::probed("code-bell", button))
            .into_any_element()
    }

    /// The Activity header: its title, Activity options and the bell (pressed).
    pub(in crate::shell) fn activity_header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
                    .child(self.activity_options_menu(theme, cx))
                    .child(self.notify_bell(theme, cx)),
            )
            .into_any_element()
    }

    /// Activity options, as Orca's: Filters, View, then Mark all read and Clear completed.
    fn activity_options_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let options = self.company_ui().activity;
        let filters = options.filters();
        let tip = match filters {
            0 => "Activity options".to_string(),
            1 => "Activity options (1 filter)".to_string(),
            n => format!("Activity options ({n} filters)"),
        };
        let trigger = crate::shell::organisms::projects::dot_button(
            "activity-options-button",
            "hdr-activity-options",
            SLIDERS_HORIZONTAL,
            tip,
            filters > 0,
            theme,
        );
        let threads = self.threads(true, cx);
        let unread = threads.iter().any(|thread| thread.unread);
        let completed = threads
            .iter()
            .any(|thread| activity::completed(thread) && !self.activity.log.is_cleared(&thread.key, thread.at));
        let menu = DropdownMenu::new("activity-options", self.activity.options_open)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(240.0))
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.activity.options_open = *open;
                cx.notify();
            }))
            .label("Filters")
            .item(MenuItem::new("Show unread only").checked(options.unread_only).close_on_select(false).on_select(
                cx.listener(|this, _, _, cx| this.update_company_ui(|ui| ui.activity.unread_only = !ui.activity.unread_only, cx)),
            ));
        let mut group = Submenu::new(format!("Group by · {}", options.group.label())).width(px(180.0));
        for choice in ActivityGroup::ALL {
            group = group.item(MenuItem::new(choice.label()).radio(options.group == choice).on_select(
                cx.listener(move |this, _, _, cx| this.update_company_ui(move |ui| ui.activity.group = choice, cx)),
            ));
        }
        menu.separator()
            .label("View")
            .submenu(group)
            .item(MenuItem::new("Compact mode").checked(options.compact).close_on_select(false).on_select(cx.listener(
                |this, _, _, cx| this.update_company_ui(|ui| ui.activity.compact = !ui.activity.compact, cx),
            )))
            .item(MenuItem::new("Show search").checked(options.show_search).close_on_select(false).on_select(
                cx.listener(|this, _, _, cx| this.update_company_ui(|ui| ui.activity.show_search = !ui.activity.show_search, cx)),
            ))
            .separator()
            .item(MenuItem::new("Mark all read").disabled(!unread).on_select(cx.listener(|this, _, _, cx| {
                let company = this.company_path_key();
                for thread in this.threads(true, cx) {
                    this.activity.log.mark_thread_read(&thread.key, &thread.path);
                }
                this.activity.log.mark_all_read(&company);
                this.activity.log.save();
                cx.notify();
            })))
            .item(MenuItem::new("Clear completed").disabled(!completed).on_select(cx.listener(|this, _, _, cx| {
                for thread in this.threads(true, cx).iter().filter(|thread| activity::completed(thread)) {
                    this.activity.log.clear_thread(&thread.key, &thread.path, thread.at);
                }
                this.activity.log.save();
                cx.notify();
            })))
            .into_any_element()
    }

    /// Activity's body: the chips, the search when shown, then a row per agent, grouped.
    pub(in crate::shell) fn activity_body(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let filter = self.activity.filter;
        let options = self.company_ui().activity;
        let query_now = if options.show_search { self.activity.search.read(cx).text().to_string() } else { String::new() };
        let threads = self.threads(true, cx);
        // Project tabs: all, then each project with agents here; the one picked is underlined,
        // one with anything needing you has an orange dot. Kept as the options' project.
        let picked = options.projects.first().cloned();
        let everywhere = ActivityOptions { projects: Vec::new(), ..options.clone() };
        let in_any = activity::visible(&threads, Filter::All, &everywhere, &query_now, &self.activity.log);
        let mut tabs: Vec<(Option<String>, String, usize, bool)> =
            vec![(None, "All projects".to_string(), in_any.len(), in_any.iter().any(|thread| thread.status == SessionStatus::NeedsYou))];
        if let Some(company) = self.current_company() {
            for project in company.projects.iter().filter(|project| !project.hidden) {
                let here: Vec<&Thread> = in_any.iter().filter(|thread| thread.project_id == project.id).collect();
                if here.is_empty() && picked.as_deref() != Some(project.id.as_str()) {
                    continue;
                }
                let needs = here.iter().any(|thread| thread.status == SessionStatus::NeedsYou);
                tabs.push((Some(project.id.clone()), project.name.clone(), here.len(), needs));
            }
        }
        let project_tabs = div().flex().flex_wrap().gap(px(12.0)).px_1().pb_1().children(tabs.into_iter().enumerate().map(
            |(ix, (id, name, count, needs))| {
                let on = id == picked;
                let probe = format!("activity-project-{}{}", id.as_deref().unwrap_or("all"), if on { "-on" } else { "" });
                crate::shell::pages::onboarding::probed(
                    probe,
                    div()
                        .id(("activity-project", ix))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .pb(px(3.0))
                        .border_b_2()
                        .border_color(if on { brand::fox_orange() } else { gpui::transparent_black() })
                        .text_xs()
                        .cursor_pointer()
                        .text_color(if on { theme.foreground } else { theme.muted_foreground })
                        .hover(|style| style.text_color(theme.foreground))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.update_company_ui(move |ui| ui.activity.projects = id.into_iter().collect(), cx)
                        }))
                        .child(name)
                        .child(div().font_family(self.mono.clone()).child(count.to_string()))
                        .when(needs, |this| this.child(div().size(px(6.0)).rounded_full().bg(brand::fox_orange()))),
                )
            },
        ));
        // State chips, each with its state's shape and count; an empty one hides (All stays).
        let chips = div().flex().flex_wrap().gap_1().px_1().pb_1().children(Filter::ALL.into_iter().filter_map(|choice| {
            let count = activity::visible(&threads, choice, &options, &query_now, &self.activity.log).len();
            if count == 0 && choice != Filter::All {
                return None;
            }
            let on = choice == filter;
            let glyph = crate::shell::atoms::glyphs::Glyph::of_filter(choice);
            Some(crate::shell::pages::onboarding::probed(
                format!("activity-filter-{}", choice.label().to_lowercase().replace(' ', "-")),
                div()
                    .id(("activity-filter", choice as usize))
                    .px_2()
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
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
                    .children(glyph.map(|glyph| crate::shell::glyph_mark(glyph, 12.0, format!("activity-chip-{}", choice as usize), theme, cx)))
                    .child(choice.label())
                    .child(div().font_family(self.mono.clone()).child(count.to_string())),
            ))
        }));
        let mut out = vec![project_tabs.into_any_element(), chips.into_any_element()];
        let query = if options.show_search {
            out.push(
                div()
                    .mx_1()
                    .mb_1()
                    .px_2()
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(theme.border)
                    .child(icon(SEARCH).size(px(13.0)).text_color(theme.muted_foreground))
                    .child(crate::shell::templates::companies::probed_wide(
                        "activity-search",
                        div().w_full().min_w_0().text_sm().child(self.activity.search.clone()),
                    ))
                    .into_any_element(),
            );
            self.activity.search.read(cx).text().to_string()
        } else {
            String::new()
        };
        let shown = activity::visible(&self.threads(true, cx), filter, &options, &query, &self.activity.log);
        if shown.is_empty() {
            let nothing = filter == Filter::All && !options.unread_only && options.projects.is_empty() && query.trim().is_empty();
            out.push(
                div()
                    .px_2()
                    .py_4()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(if nothing {
                        "You’re all caught up"
                    } else {
                        "No matching activity"
                    }))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Each agent you start shows here with what it is doing: waiting on you, working, done or failed.",
                    ))
                    .into_any_element(),
            );
            return out;
        }
        let now = activity::now();
        let mut n = 0;
        for (heading, threads) in activity::group(shown, options.group) {
            if !heading.is_empty() {
                out.push(
                    div()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .flex()
                        .gap_1()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.muted_foreground)
                        .child(div().truncate().child(heading))
                        .child(threads.len().to_string())
                        .into_any_element(),
                );
            }
            for thread in threads {
                out.push(self.activity_row(n, thread, options.compact, now, theme, cx));
                n += 1;
            }
        }
        out
    }

    /// One agent: its status, logo and title, unread dot and time; under it (unless compact)
    /// its last message and where it runs. Right-click (or ⋯) opens its menu.
    fn activity_row(&self, n: usize, thread: Thread, compact: bool, now: i64, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let unread = thread.unread;
        let place = format!("{} · {}", thread.project, thread.worktree);
        let menu_open = self.activity.menu.as_deref() == Some(thread.key.as_str());
        let open = thread.clone();
        let right = thread.key.clone();
        // Its pill: a task's session shows its task's state, a tab's status over it while it
        // works or asks; the shape, then the word.
        let run = self
            .task_run(&thread.path)
            .filter(|run| run.file.to_string_lossy() == thread.key)
            .filter(|_| !matches!(thread.status, SessionStatus::Working | SessionStatus::NeedsYou));
        let glyph = match run {
            Some(run) => Some(crate::shell::atoms::glyphs::Glyph::of(&run.state)),
            None => crate::shell::atoms::glyphs::Glyph::of_status(thread.status),
        };
        let mut pill = Some(crate::shell::pages::onboarding::probed(
            format!("activity-pill-{n}-{}", glyph.map_or("idle", |glyph| glyph.name())),
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .h(px(18.0))
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .text_size(px(11.0))
                .text_color(glyph.map_or(theme.muted_foreground, |glyph| glyph.color(theme)))
                .children(glyph.map(|glyph| crate::shell::glyph_mark(glyph, 12.0, format!("activity-{n}"), theme, cx)))
                .child(glyph.map_or("idle", |glyph| glyph.word())),
        ));
        let logo = crate::shell::atoms::logos::agent_mark(&thread.agent_id, &thread.agent, 13.0);
        let title_color = if unread { theme.foreground } else { theme.foreground.opacity(0.85) };
        let first = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .child(div().flex_none().child(logo))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(if unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(title_color)
                    .child(if compact { format!("{} — {}", thread.title, thread.detail) } else { thread.title.clone() }),
            )
            // Compact rows have no second line: the pill stays on the first.
            .children(if compact { pill.take() } else { None })
            .when(unread, |this| {
                this.child(crate::shell::pages::onboarding::probed(
                    format!("activity-unread-{n}"),
                    div().flex_none().size(px(6.0)).rounded_full().bg(brand::fox_orange()),
                ))
            })
            .child(div().flex_none().text_xs().text_color(theme.muted_foreground).child(activity::ago(thread.at, now)))
            .child(self.activity_row_menu(n, &thread, menu_open, theme, cx));
        let row = div()
            .id(("activity-row", n))
            .w_full()
            .min_w_0()
            .group(SharedString::from(format!("activity-row-{n}")))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(6.0))
            .py(px(if compact { 3.0 } else { 6.0 }))
            .rounded(px(8.0))
            .cursor_pointer()
            .when(menu_open, |this| this.bg(brand::panel_raised()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The ⋯ inside the row just opened this row's menu.
                if this.activity.menu.as_deref() != Some(open.key.as_str()) {
                    this.open_thread(&open, window, cx);
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                    this.activity.menu = Some(right.clone());
                    cx.notify();
                }),
            )
            .child(first)
            .when(!compact, |this| {
                // Line 2: the state's pill, then the last message.
                this.child(
                    div()
                        .pl(px(19.0))
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .min_w_0()
                        .children(pill)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pt(px(1.0))
                                .text_xs()
                                .line_clamp(2)
                                .text_color(if unread { theme.foreground } else { theme.muted_foreground })
                                .child(thread.detail.clone()),
                        ),
                )
                .child(div().pl(px(19.0)).truncate().text_xs().text_color(theme.muted_foreground).child(place))
            });
        crate::shell::templates::companies::probed_wide(format!("activity-row-{n}"), row)
    }

    /// A row's menu, as Orca's: Open, Go to Workspace, Copy Title, Copy Path, Mark Read (or
    /// Mark Unread) and Clear from List.
    fn activity_row_menu(&self, n: usize, thread: &Thread, open: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let trigger = crate::shell::pages::onboarding::probed(
            format!("activity-menu-{n}"),
            div()
                .id(("activity-menu-trigger", n))
                .size(px(18.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel()))
                .when(!open, |this| this.invisible().group_hover(format!("activity-row-{n}"), |style| style.visible()))
                .child(icon(ELLIPSIS).size(px(13.0)).text_color(theme.muted_foreground)),
        );
        let key = thread.key.clone();
        let (go, read_path, copy_title, copy_path, clear) =
            (thread.path.clone(), thread.path.clone(), thread.title.clone(), thread.path.clone(), thread.clone());
        let open_thread = thread.clone();
        let unread = thread.unread;
        let toggle = thread.clone();
        DropdownMenu::new(("activity-menu", n), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(208.0))
            .trigger(trigger)
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.activity.menu = open.then(|| key.clone());
                cx.notify();
            }))
            .label("Agent")
            .item(MenuItem::new("Open").on_select(cx.listener(move |this, _, window, cx| this.open_thread(&open_thread, window, cx))))
            .item(MenuItem::new("Go to Workspace").on_select(cx.listener(move |this, _, window, cx| {
                this.activity.menu = None;
                this.activity.showing = false;
                this.select_worktree(Some(go.clone()), window, cx);
            })))
            .separator()
            .item(MenuItem::new("Copy Title").on_select(cx.listener(move |this, _, _, cx| {
                this.activity.menu = None;
                cx.write_to_clipboard(ClipboardItem::new_string(copy_title.clone()));
                cx.notify();
            })))
            .item(MenuItem::new("Copy Path").on_select(cx.listener(move |this, _, _, cx| {
                this.activity.menu = None;
                cx.write_to_clipboard(ClipboardItem::new_string(copy_path.to_string_lossy().to_string()));
                cx.notify();
            })))
            .separator()
            .item(MenuItem::new(if unread { "Mark Read" } else { "Mark Unread" }).on_select(cx.listener(move |this, _, _, cx| {
                this.activity.menu = None;
                if unread {
                    this.activity.log.mark_thread_read(&toggle.key, &read_path);
                } else {
                    this.activity.log.mark_thread_unread(&toggle.key);
                }
                this.activity.log.save();
                cx.notify();
            })))
            .separator()
            .item(MenuItem::new("Clear from List").on_select(cx.listener(move |this, _, _, cx| {
                this.activity.menu = None;
                this.activity.log.clear_thread(&clear.key, &clear.path, clear.at);
                this.activity.log.save();
                cx.notify();
            })))
            .into_any_element()
    }
}
