//! The window: top bar with the mode switcher, then (in Code mode) the company rail, the
//! worktree sidebar, the session tabs with their terminal, the right panel, and the footer.
//!
//! Worktrees come from git (see `data`), reloaded off the UI thread every few seconds, when
//! the window comes to the front, when a tab's process exits and after "New worktree". Tab
//! sets are keyed by the worktree's folder, so they survive reloads.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

mod menu;

use menu::{AgentSettings, Agents, Menu};

use gpui::{
    AnyElement, App, Context, Div, Entity, Focusable, FontWeight, Hsla, SharedString, Stateful, Subscription, Window,
    div, prelude::*, px,
};
use loomfox_agents::SessionStatus;
use loomfox_agents::catalog::AgentSpec;
use loomfox_agents::session::SessionFile;
use loomfox_core::WorktreeKind;
use loomfox_core::git::{self, GitStatus};

use crate::brand;
use crate::data::{self, CompanyView, ProjectView, WorktreeRow};
use crate::fonts;
use crate::icons::{
    CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, CIRCLE_CHECK, FILE, FOLDER, FOLDER_OPEN, GIT_BRANCH, PLUS, SQUARE_TERMINAL,
    USERS, X, icon,
};
use crate::terminal_view::{Exited, Launch, Record, TerminalView};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::avatar::Avatar;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dialog::Dialog;
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::kbd::Kbd;
use crate::ui::label::Label;
use crate::ui::progress::Progress;
use crate::ui::scroll_area::ScrollArea;
use crate::ui::separator::Separator;
use crate::ui::tabs::Tabs;
use crate::ui::tooltip::Tooltip;

gpui::actions!(
    loomfox,
    [
        /// ⌘T: a terminal in the selected worktree.
        NewTerminal,
        /// ⌘⌥T: the agent last started from the + menu (Claude Code at first).
        StartLastAgent,
        /// ⌘W: close the current tab.
        CloseTab,
        ActivateTab1,
        ActivateTab2,
        ActivateTab3,
        ActivateTab4,
        ActivateTab5,
        ActivateTab6,
        ActivateTab7,
        ActivateTab8,
        ActivateTab9,
    ]
);

/// The app's shortcuts. The terminal passes ⌘-keys it doesn't use on, so these reach the shell.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-t", NewTerminal, None),
        gpui::KeyBinding::new("cmd-alt-t", StartLastAgent, None),
        gpui::KeyBinding::new("cmd-w", CloseTab, None),
        gpui::KeyBinding::new("cmd-1", ActivateTab1, None),
        gpui::KeyBinding::new("cmd-2", ActivateTab2, None),
        gpui::KeyBinding::new("cmd-3", ActivateTab3, None),
        gpui::KeyBinding::new("cmd-4", ActivateTab4, None),
        gpui::KeyBinding::new("cmd-5", ActivateTab5, None),
        gpui::KeyBinding::new("cmd-6", ActivateTab6, None),
        gpui::KeyBinding::new("cmd-7", ActivateTab7, None),
        gpui::KeyBinding::new("cmd-8", ActivateTab8, None),
        gpui::KeyBinding::new("cmd-9", ActivateTab9, None),
    ]);
}

const MODES: [&str; 3] = ["Companies", "Code", "Market"];
const CODE_MODE: usize = 1;
const TOP_BAR: f32 = 44.0;
const RAIL: f32 = 64.0;
const SIDEBAR: f32 = 260.0;
const RIGHT_PANEL: f32 = 300.0;
const FOOTER: f32 = 32.0;
/// How often worktrees and their git status are read again.
const REFRESH: Duration = Duration::from_secs(5);

/// The right panel's tabs: icon and tooltip.
const RIGHT_TABS: [(&[u8], &str); 4] =
    [(FOLDER, "Files"), (USERS, "Agents"), (GIT_BRANCH, "Source control"), (CIRCLE_CHECK, "Checks")];

/// A worktree's session tabs. Every worktree keeps its own, and switching worktrees only
/// switches which set shows: the processes keep running.
struct TabSet {
    tabs: Vec<Entity<TerminalView>>,
    active: usize,
}

/// The "New worktree" dialog.
struct NewWorktree {
    open: bool,
    /// Index into the company's projects.
    project: usize,
    fox: Option<String>,
    branch: Entity<TextInput>,
    base: Entity<TextInput>,
    error: Option<String>,
    busy: bool,
}

pub struct Shell {
    root: Option<PathBuf>,
    companies: Vec<CompanyView>,
    git: HashMap<PathBuf, GitStatus>,
    mono: SharedString,
    mode: usize,
    company: usize,
    /// The selected worktree's folder.
    selected: Option<PathBuf>,
    right_tab: usize,
    /// Folders open in the Files tree.
    expanded: HashSet<PathBuf>,
    tab_sets: HashMap<PathBuf, TabSet>,
    menu: Menu,
    agents: Agents,
    agent_settings: AgentSettings,
    /// The agent to start in the worktree the New worktree dialog creates.
    pending_agent: Option<AgentSpec>,
    /// A file picked in the + menu's search, marked in the Files panel.
    revealed: Option<PathBuf>,
    new_worktree: NewWorktree,
    refreshing: bool,
    /// Enter was pressed in the dialog; handled at the next render, which has the window.
    submit_new_worktree: bool,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(root: Option<PathBuf>, mono: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let companies = data::load(root.clone());
        let git = data::statuses(&companies);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh(cx);
            }
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let branch = cx.new(|cx| TextInput::new(cx).placeholder("fox/what-it-does"));
        let base = cx.new(|cx| TextInput::new(cx).placeholder("main"));
        // The dialog shows the folder the branch will get; Enter creates it.
        let input_events =
            |this: &mut Self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>| match event {
                InputEvent::Change(_) => cx.notify(),
                InputEvent::Submit(_) => this.submit_new_worktree = true,
            };
        let branch_events = cx.subscribe(&branch, input_events);
        let base_events = cx.subscribe(&base, input_events);
        let search = cx.new(|cx| TextInput::new(cx).placeholder("Search open tabs, files, agents…"));
        let search_events = cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
            if let InputEvent::Change(_) = event {
                this.menu.highlight = 0;
                this.menu.submenu = None;
                cx.notify();
            }
        });
        let agent_name = cx.new(|cx| TextInput::new(cx).placeholder("My agent"));
        let agent_command = cx.new(|cx| TextInput::new(cx).placeholder("my-agent"));
        let agent_args = cx.new(|cx| TextInput::new(cx).placeholder("--flag"));
        let mut shell = Self {
            root,
            companies,
            git,
            mono,
            mode: CODE_MODE,
            company: 0,
            selected: None,
            right_tab: 0,
            expanded: HashSet::new(),
            tab_sets: HashMap::new(),
            menu: Menu {
                open: false,
                search,
                highlight: 0,
                submenu: None,
                run_as: None,
                files: Vec::new(),
                trigger: Default::default(),
            },
            agents: Agents::new(),
            agent_settings: AgentSettings {
                open: false,
                name: agent_name,
                command: agent_command,
                args: agent_args,
                editing: None,
                error: None,
            },
            pending_agent: None,
            revealed: None,
            new_worktree: NewWorktree { open: false, project: 0, fox: None, branch, base, error: None, busy: false },
            refreshing: false,
            submit_new_worktree: false,
            _subscriptions: vec![activation, branch_events, base_events, search_events],
        };
        if !shell.companies.is_empty() {
            // Code mode opens on the first company with code to show.
            let first =
                shell.companies.iter().position(|company| company.code_projects().next().is_some()).unwrap_or(0);
            shell.select_company(first, window, cx);
        }
        shell
    }

    /// Reads the worktrees and their git status again, off the UI thread.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        let root = self.root.clone();
        let task = cx.background_executor().spawn(async move {
            let companies = data::load(root);
            let git = data::statuses(&companies);
            (companies, git)
        });
        cx.spawn(async move |this, cx| {
            let (companies, git) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                this.apply(companies, git, cx);
            });
        })
        .detach();
    }

    /// Takes newly read companies, keeping the selected company and worktree where they still exist.
    fn apply(&mut self, companies: Vec<CompanyView>, git: HashMap<PathBuf, GitStatus>, cx: &mut Context<Self>) {
        let company_path = self.current_company().map(|company| company.path.clone());
        self.companies = companies;
        self.git = git;
        self.company = company_path
            .and_then(|path| self.companies.iter().position(|company| company.path == path))
            .unwrap_or(0)
            .min(self.companies.len().saturating_sub(1));
        self.sync_agents(cx);
        let still_there = self.selected.as_ref().is_some_and(|path| self.rows().iter().any(|row| &row.path == path));
        if !still_there {
            self.selected = self.rows().first().map(|row| row.path.clone());
            self.ensure_tabs(cx);
        }
        cx.notify();
    }

    fn select_company(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.company = ix;
        self.revealed = None;
        self.sync_agents(cx);
        self.expanded.clear();
        self.expanded.insert(self.companies[ix].path.join("projects"));
        let first = self.rows().first().map(|row| row.path.clone());
        self.select_worktree(first, window, cx);
    }

    fn select_worktree(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = path;
        self.ensure_tabs(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// A worktree gets a shell tab the first time it is shown.
    fn ensure_tabs(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected.clone()
            && !self.tab_sets.contains_key(&path)
        {
            let fox = self.rows().iter().find(|row| row.path == path).and_then(|row| row.fox.clone());
            self.open_tab(&path, Launch::Shell, fox, cx);
        }
    }

    fn current_company(&self) -> Option<&CompanyView> {
        self.companies.get(self.company)
    }

    fn rows(&self) -> &[WorktreeRow] {
        self.current_company().map(|company| company.rows.as_slice()).unwrap_or_default()
    }

    fn selected_row(&self) -> Option<&WorktreeRow> {
        let path = self.selected.as_ref()?;
        self.rows().iter().find(|row| &row.path == path)
    }

    fn project_of(&self, row: &WorktreeRow) -> Option<&ProjectView> {
        self.current_company()?.projects.get(row.project)
    }

    /// The folder a worktree's tabs run in, and a note when it is not the worktree itself.
    fn cwd(&self, row: &WorktreeRow) -> (PathBuf, Option<&'static str>) {
        if row.exists {
            return (row.path.clone(), None);
        }
        match self.project_of(row) {
            Some(project) if project.path.is_dir() => {
                (project.path.clone(), Some("folder missing · running in the project folder"))
            },
            _ => (
                std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")),
                Some("folder missing · running in your home folder"),
            ),
        }
    }

    /// Opens a tab in the worktree at `path`, recorded in its project's `sessions/`.
    /// Opens a tab in the worktree at `path`, running as `fox` (`LOOMFOX_FOX` and the session
    /// record).
    fn open_tab(&mut self, path: &Path, launch: Launch, fox: Option<String>, cx: &mut Context<Self>) {
        let Some(row) = self.rows().iter().find(|row| row.path == path).cloned() else {
            return;
        };
        let Some(company) = self.current_company() else {
            return;
        };
        let Some(project) = self.project_of(&row) else {
            return;
        };
        let (cwd, _) = self.cwd(&row);
        let mut env = HashMap::new();
        env.insert("LOOMFOX_COMPANY".to_string(), company.name.clone());
        env.insert("LOOMFOX_PROJECT".to_string(), project.name.clone());
        if let Some(fox) = &fox {
            env.insert("LOOMFOX_FOX".to_string(), fox.clone());
        }
        let record = match SessionFile::new(&project.path.join("sessions")) {
            Ok(file) => {
                Some(Record { file, fox, company: Some(company.name.clone()), project: Some(project.name.clone()) })
            },
            Err(error) => {
                eprintln!("loomfox: no session record for {}: {error}", project.path.display());
                None
            },
        };
        let mono = self.mono.clone();
        let view = cx.new(|cx| TerminalView::new(launch, cwd, env, record, mono, cx));
        // Titles and statuses change the tab bar and the sidebar.
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, _, _: &Exited, cx| this.refresh(cx)).detach();
        let set = self.tab_sets.entry(path.to_path_buf()).or_insert_with(|| TabSet { tabs: Vec::new(), active: 0 });
        set.tabs.push(view);
        set.active = set.tabs.len() - 1;
    }

    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(set) = self.active_set_mut()
            && ix < set.tabs.len()
        {
            // Dropping the view drops its Terminal, which hangs up on the process.
            set.tabs.remove(ix);
            if set.active >= set.tabs.len() {
                set.active = set.tabs.len().saturating_sub(1);
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    fn active_set(&self) -> Option<&TabSet> {
        self.tab_sets.get(self.selected.as_ref()?)
    }

    fn active_set_mut(&mut self) -> Option<&mut TabSet> {
        let path = self.selected.clone()?;
        self.tab_sets.get_mut(&path)
    }

    fn active_view(&self) -> Option<&Entity<TerminalView>> {
        let set = self.active_set()?;
        set.tabs.get(set.active)
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.active_view() {
            let handle = view.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// The status a worktree shows: its most urgent tab's.
    /// Switches to tab `ix` of the selected worktree; past the end means the last tab.
    fn activate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(set) = self.active_set_mut()
            && !set.tabs.is_empty()
        {
            set.active = ix.min(set.tabs.len() - 1);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn worktree_status(&self, path: &Path, cx: &App) -> SessionStatus {
        let statuses =
            self.tab_sets.get(path).into_iter().flat_map(|set| set.tabs.iter().map(|tab| tab.read(cx).status()));
        SessionStatus::most_urgent(statuses)
    }

    /// The agent shown in a worktree's sidebar line: its first agent tab's, else the shell.
    fn worktree_agent(&self, path: &Path, cx: &App) -> String {
        self.tab_sets
            .get(path)
            .into_iter()
            .flat_map(|set| set.tabs.iter())
            .find_map(|tab| match tab.read(cx).launch() {
                Launch::Agent(agent) => Some(agent.name.clone()),
                Launch::Shell => None,
            })
            .unwrap_or_else(|| "shell".into())
    }
}

// New worktree.
impl Shell {
    /// Opens the New worktree dialog. `fox` overrides the selected worktree's fox (the + menu's
    /// Run as).
    fn open_new_worktree(&mut self, fox: Option<Option<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        let selected_project = self.selected_row().map(|row| row.project);
        let project = selected_project
            .filter(|ix| company.projects.get(*ix).is_some_and(|project| project.repo.is_some()))
            .or_else(|| company.code_projects().next().map(|(ix, _)| ix));
        let Some(project) = project else { return };
        let fox = fox.unwrap_or_else(|| {
            self.selected_row().and_then(|row| row.fox.clone()).or_else(|| company.foxes.first().cloned())
        });
        let base = company.projects[project].current_branch.clone().unwrap_or_else(|| "main".into());
        let prefix = fox.as_ref().map(|fox| format!("{fox}/")).unwrap_or_default();
        let state = &mut self.new_worktree;
        state.open = true;
        state.project = project;
        state.fox = fox;
        state.error = None;
        state.busy = false;
        state.branch.update(cx, |input, cx| input.set_text(prefix, window, cx));
        state.base.update(cx, |input, cx| input.set_text(base, window, cx));
        cx.notify();
    }

    fn set_new_worktree_project(&mut self, project: usize, window: &mut Window, cx: &mut Context<Self>) {
        let base = self.current_company().and_then(|company| company.projects.get(project)?.current_branch.clone());
        self.new_worktree.project = project;
        if let Some(base) = base {
            self.new_worktree.base.update(cx, |input, cx| input.set_text(base, window, cx));
        }
        cx.notify();
    }

    /// Picks the fox. A branch that is still just the old fox's prefix follows the new fox.
    fn set_new_worktree_fox(&mut self, fox: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let old_prefix = self.new_worktree.fox.as_ref().map(|fox| format!("{fox}/")).unwrap_or_default();
        let new_prefix = fox.as_ref().map(|fox| format!("{fox}/")).unwrap_or_default();
        let branch = self.new_worktree.branch.read(cx).text().to_string();
        if branch.is_empty() || branch == old_prefix {
            self.new_worktree.branch.update(cx, |input, cx| input.set_text(new_prefix, window, cx));
        } else if let Some(rest) = branch.strip_prefix(&old_prefix).filter(|_| !old_prefix.is_empty()) {
            let renamed = format!("{new_prefix}{rest}");
            self.new_worktree.branch.update(cx, |input, cx| input.set_text(renamed, window, cx));
        }
        self.new_worktree.fox = fox;
        cx.notify();
    }

    /// Runs `git worktree add` off the UI thread, then reloads, selects the new worktree and
    /// opens a shell in it. Git's message shows in the dialog if it fails.
    fn create_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.current_company().and_then(|company| company.projects.get(self.new_worktree.project))
        else {
            return;
        };
        let project_path = project.path.clone();
        let fox = self.new_worktree.fox.clone();
        let agent_fox = fox.clone();
        let branch = self.new_worktree.branch.read(cx).text().trim().to_string();
        let base = self.new_worktree.base.read(cx).text().trim().to_string();
        let root = self.root.clone();
        self.new_worktree.busy = true;
        self.new_worktree.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let base = if base.is_empty() { "HEAD".to_string() } else { base };
            let created = git::add_worktree(&project_path, fox.as_deref(), &branch, &base)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((created, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.new_worktree.busy = false;
                match result {
                    Ok((created, companies, git)) => {
                        this.new_worktree.open = false;
                        this.apply(companies, git, cx);
                        let created = created.canonicalize().unwrap_or(created);
                        let row = this
                            .rows()
                            .iter()
                            .find(|row| row.path.canonicalize().is_ok_and(|path| path == created))
                            .map(|row| row.path.clone());
                        match (this.pending_agent.take(), row) {
                            // Started from the + menu: the new worktree opens on the agent alone.
                            (Some(spec), Some(path)) => this.start_agent(spec, agent_fox, path, window, cx),
                            (_, row) => this.select_worktree(row, window, cx),
                        }
                    },
                    Err(error) => {
                        this.new_worktree.error = Some(error);
                        cx.notify();
                    },
                }
            });
        })
        .detach();
    }

    fn new_worktree_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let trigger = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(30.0))
            .rounded(px(6.0))
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(brand::panel_raised()).text_color(brand::apricot()))
            .child(icon(PLUS).size(px(14.0)).text_color(theme.muted_foreground))
            .child("New worktree");
        let state = &self.new_worktree;
        let Some(company) = self.current_company() else {
            return div().into_any_element();
        };
        let chip = |id: SharedString, label: String, selected: bool| {
            Button::new(id, label)
                .variant(if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost })
                .size(ButtonSize::Sm)
        };
        let projects = company.code_projects().map(|(ix, project)| {
            chip(format!("nw-project-{ix}").into(), project.name.clone(), ix == state.project)
                .on_click(cx.listener(move |this, _, window, cx| this.set_new_worktree_project(ix, window, cx)))
        });
        let mut foxes: Vec<Option<String>> = company.foxes.iter().cloned().map(Some).collect();
        foxes.push(None);
        let foxes = foxes.into_iter().enumerate().map(|(ix, fox)| {
            let label = fox.clone().unwrap_or_else(|| "none".into());
            let selected = state.fox == fox;
            chip(format!("nw-fox-{ix}").into(), label, selected)
                .on_click(cx.listener(move |this, _, window, cx| this.set_new_worktree_fox(fox.clone(), window, cx)))
        });
        let branch = state.branch.read(cx).text().to_string();
        let target = company.projects.get(state.project).map(|project| {
            let dir = git::worktree_dir(&project.path, state.fox.as_deref(), &branch);
            format!(
                "{}/worktrees/{}",
                project.name,
                dir.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()
            )
        });
        let field = |label: &'static str, input: AnyElement| {
            div().flex().flex_col().gap_2().child(Label::new(label)).child(input)
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field("Project", div().flex().flex_wrap().gap_1().children(projects).into_any_element()))
            .child(field("Fox", div().flex().flex_wrap().gap_1().children(foxes).into_any_element()))
            .child(field("Branch", state.branch.clone().into_any_element()))
            .child(field("Base branch", state.base.clone().into_any_element()))
            .when_some(target, |this, target| {
                this.child(div().text_xs().text_color(theme.muted_foreground).child(format!("Creates {target}")))
            })
            .when_some(state.error.clone(), |this, error| {
                this.child(
                    div()
                        .p_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.destructive)
                        .text_xs()
                        .font_family(self.mono.clone())
                        .text_color(theme.destructive)
                        .child(error),
                )
            });
        let footer = div()
            .flex()
            .gap_2()
            .child(Button::new("nw-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.new_worktree.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("nw-create", if state.busy { "Creating…" } else { "Create worktree" })
                    .disabled(state.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.create_worktree(window, cx))),
            );
        Dialog::new("new-worktree", state.open)
            .trigger(trigger)
            .width(px(460.0))
            .initial_focus(state.branch.read(cx).focus_handle(cx))
            .title("New worktree")
            .description("A new branch, checked out in its own folder under the project's worktrees/.")
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                if *open {
                    this.open_new_worktree(None, window, cx);
                } else {
                    this.new_worktree.open = false;
                    this.pending_agent = None;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }
}

// Screenshot check hooks.
#[cfg(feature = "screenshot")]
impl Shell {
    /// Types `text` into the active tab.
    pub fn type_into_active(&self, text: &str, cx: &App) {
        if let Some(view) = self.active_view() {
            view.read(cx).type_text(text);
        }
    }

    /// Opens a shell tab in every worktree of the current company that has none.
    pub fn open_all(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self.rows().iter().map(|row| row.path.clone()).collect();
        for path in paths {
            if !self.tab_sets.contains_key(&path) {
                let fox = self.rows().iter().find(|row| row.path == path).and_then(|row| row.fox.clone());
                self.open_tab(&path, Launch::Shell, fox, cx);
            }
        }
    }

    /// The first worktree whose label contains `text`.
    pub fn find_row(&self, text: &str) -> Option<PathBuf> {
        self.rows().iter().find(|row| row.label.contains(text)).map(|row| row.path.clone())
    }

    /// The session file of the first tab in the worktree at `path`.
    pub fn session_of(&self, path: &Path, cx: &App) -> Option<PathBuf> {
        self.tab_sets.get(path)?.tabs.first()?.read(cx).session_path().map(Path::to_path_buf)
    }

    pub fn select_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.select_worktree(Some(path), window, cx);
    }

    pub fn show_new_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_worktree(None, window, cx);
    }

    /// Opens the + menu, typing `query` into its search when given.
    pub fn show_menu(&mut self, query: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu(window, cx);
        if let Some(query) = query {
            let query = query.to_string();
            self.menu.search.update(cx, |input, cx| input.set_text(query, window, cx));
        }
        cx.notify();
    }

    /// Opens the submenu of the agent `id`.
    pub fn show_submenu(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu.submenu = None;
        self.open_submenu_for(id, cx);
    }

    pub fn show_agent_settings(&mut self, cx: &mut Context<Self>) {
        self.open_agent_settings(cx);
    }

    /// Tabs in the selected worktree: (title, fox).
    pub fn tab_summary(&self, cx: &App) -> Vec<(String, Option<String>)> {
        self.active_set()
            .map(|set| {
                set.tabs.iter().map(|view| (view.read(cx).title(), view.read(cx).fox().map(str::to_string))).collect()
            })
            .unwrap_or_default()
    }

    /// Fills in the branch and presses Create.
    pub fn create_new_worktree(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let branch = branch.to_string();
        self.new_worktree.branch.update(cx, |input, cx| input.set_text(branch, window, cx));
        self.create_worktree(window, cx);
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.submit_new_worktree) && self.new_worktree.open && !self.new_worktree.busy {
            self.create_worktree(window, cx);
        }
        let theme = cx.theme().clone();
        let body = if self.mode != CODE_MODE {
            placeholder_mode(MODES[self.mode], &theme).into_any_element()
        } else if self.companies.is_empty() {
            let root = self.root.as_deref().map(display_path).unwrap_or_else(|| "~/loomfox".into());
            empty_state(
                "No companies yet",
                &format!("Loomfox reads companies from {root}/globes/{{account}}/companies/."),
                &theme,
            )
            .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.rail(&theme, cx))
                .child(self.sidebar(&theme, cx))
                .child(self.main(&theme, cx))
                .child(self.right_panel(&theme, cx))
                .into_any_element()
        };
        let code = self.mode == CODE_MODE && !self.companies.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(code, |this| {
                this.on_action(cx.listener(|this, _: &NewTerminal, window, cx| this.new_tab(Launch::Shell, window, cx)))
                    .on_action(cx.listener(|this, _: &StartLastAgent, window, cx| this.start_last_agent(window, cx)))
                    .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                        if let Some(active) = this.active_set().map(|set| set.active) {
                            this.close_tab(active, window, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ActivateTab1, window, cx| this.activate_tab(0, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab2, window, cx| this.activate_tab(1, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab3, window, cx| this.activate_tab(2, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab4, window, cx| this.activate_tab(3, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab5, window, cx| this.activate_tab(4, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab6, window, cx| this.activate_tab(5, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab7, window, cx| this.activate_tab(6, window, cx)))
                    .on_action(cx.listener(|this, _: &ActivateTab8, window, cx| this.activate_tab(7, window, cx)))
                    // ⌘9 is the last tab, as in browsers.
                    .on_action(
                        cx.listener(|this, _: &ActivateTab9, window, cx| this.activate_tab(usize::MAX, window, cx)),
                    )
            })
            .font_family(fonts::SANS)
            .text_sm()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.top_bar(&theme, cx))
            .child(body)
            .when(code, |this| this.child(self.footer(&theme, cx)).child(self.agent_settings_dialog(&theme, cx)))
    }
}

fn empty_state(title: &str, line: &str, theme: &Theme) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(theme.background)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .child(div().text_xs().text_color(theme.muted_foreground).child(line.to_string()))
}

// Top bar and modes.
impl Shell {
    fn top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let switcher = MODES.iter().fold(Tabs::new("mode", self.mode), |tabs, mode| tabs.tab(*mode)).on_select(
            cx.listener(|this, ix: &usize, _, cx| {
                this.mode = *ix;
                cx.notify();
            }),
        );
        div()
            .flex_none()
            .h(px(TOP_BAR))
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .border_b_1()
            .border_color(theme.border)
            .bg(brand::panel())
            .child(switcher)
            .child(
                div()
                    .absolute()
                    .right(px(12.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Search")
                    .child(Kbd::new("⌘K")),
            )
    }
}

fn placeholder_mode(name: &str, theme: &Theme) -> Div {
    let line = match name {
        "Companies" => "Slack-like AI companies of foxes: channels, foxes and workflows. Coming after Code mode.",
        _ => "Publish and buy company snapshots. Coming after Companies mode.",
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(format!("{name} mode")))
        .child(div().text_color(theme.muted_foreground).child(line))
}

// Company rail and worktree sidebar.
impl Shell {
    fn rail(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let buttons = self.companies.iter().enumerate().map(|(ix, company)| {
            let selected = ix == self.company;
            let button = div()
                .id(("company", ix))
                .size(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .border_2()
                .border_color(if selected { brand::fox_orange() } else { gpui::transparent_black() })
                .cursor_pointer()
                .child(Avatar::new(company.initials.clone()).size(px(32.0)).radius(px(8.0)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_company(ix, window, cx);
                    cx.notify();
                }));
            Tooltip::new(("company-tip", ix), company.name.clone()).trigger(button)
        });
        div()
            .flex_none()
            .w(px(RAIL))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_3()
            .bg(theme.background)
            .border_r_1()
            .border_color(theme.border)
            .children(buttons)
            .child(
                Tooltip::new("add-company-tip", "New company").trigger(
                    Button::new("add-company", "")
                        .variant(ButtonVariant::Ghost)
                        .icon_only()
                        .leading(icon(PLUS).text_color(theme.muted_foreground)),
                ),
            )
    }

    fn sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(company) = self.current_company() else {
            return div();
        };
        let code_projects = company.code_projects().count();
        let linked = company.rows.iter().filter(|row| row.kind != WorktreeKind::Main).count();
        let subtitle = format!(
            "{code_projects} code project{} · {linked} worktree{}",
            if code_projects == 1 { "" } else { "s" },
            if linked == 1 { "" } else { "s" }
        );

        let mut worktrees: Vec<AnyElement> = Vec::new();
        if code_projects == 0 {
            worktrees.push(section_label("Worktrees", theme).into_any_element());
            worktrees.push(
                div()
                    .px_2()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(theme.foreground).child("No code projects yet"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("A project with a repo/ folder shows its worktrees here."),
                    )
                    .into_any_element(),
            );
        }
        for (project_ix, project) in company.code_projects() {
            worktrees.push(section_label(&project.name, theme).into_any_element());
            if let Some(error) = &project.error {
                worktrees
                    .push(div().px_2().text_xs().text_color(brand::apricot()).child(error.clone()).into_any_element());
            }
            for (ix, row) in company.rows.iter().enumerate().filter(|(_, row)| row.project == project_ix) {
                worktrees.push(self.worktree_row(ix, row, theme, cx).into_any_element());
            }
        }
        if code_projects > 0 {
            worktrees.push(self.new_worktree_dialog(theme, cx).into_any_element());
        }

        let projects = company.projects.iter().map(|project| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h(px(28.0))
                .rounded(px(6.0))
                .text_color(theme.muted_foreground)
                .hover(|style| style.bg(brand::panel_raised()))
                .child(
                    icon(if project.repo.is_some() { GIT_BRANCH } else { FOLDER })
                        .size(px(14.0))
                        .text_color(theme.muted_foreground),
                )
                .child(div().truncate().child(project.name.clone()))
        });

        div()
            .flex_none()
            .w(px(SIDEBAR))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_base().truncate().child(company.name.clone()))
                    .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(subtitle)),
            )
            .child(
                ScrollArea::new("sidebar-scroll").flex_1().min_h_0().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .pb_3()
                        .children(worktrees)
                        .child(div().h(px(8.0)))
                        .child(section_label("Projects", theme))
                        .children(projects),
                ),
            )
    }

    fn worktree_row(&self, ix: usize, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.as_ref() == Some(&row.path);
        let status = self.worktree_status(&row.path, cx);
        let agent = self.worktree_agent(&row.path, cx);
        let main = row.kind == WorktreeKind::Main;
        let line = if main {
            format!("your shell · {}", status.label())
        } else {
            format!("{} · {agent} · {}", row.fox.as_deref().unwrap_or("no fox"), status.label())
        };
        // The git line: ahead/behind and changes, or why there is none.
        let (git_line, git_color) = if row.kind == WorktreeKind::NotGit {
            ("not a git worktree".to_string(), brand::apricot())
        } else if !row.exists {
            ("folder missing".to_string(), brand::apricot())
        } else {
            match self.git.get(&row.path) {
                Some(status) => (status.summary(), theme.muted_foreground),
                None => ("…".to_string(), theme.muted_foreground),
            }
        };
        let avatar = if main {
            div()
                .flex_none()
                .size(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.secondary)
                .child(icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground))
                .into_any_element()
        } else {
            // The fox's portrait goes here once foxes have one.
            let initial: String = row.fox.as_deref().unwrap_or("?").chars().take(1).collect::<String>().to_uppercase();
            Avatar::new(initial).size(px(26.0)).into_any_element()
        };
        let path = row.path.clone();
        div()
            .id(("worktree", ix))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .border_1()
            .when(selected, |this| this.bg(brand::panel_raised()).border_color(theme.border))
            .when(!selected, |this| this.border_color(gpui::transparent_black()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(move |this, _, window, cx| this.select_worktree(Some(path.clone()), window, cx)))
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(row.label.clone()))
                    .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(line))
                    .child(div().truncate().text_size(px(11.0)).text_color(git_color).child(git_line)),
            )
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(status_color(status)))
    }
}

fn section_label(label: &str, theme: &Theme) -> Div {
    div()
        .px_2()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .child(label.to_uppercase())
}

fn status_color(status: SessionStatus) -> Hsla {
    match status {
        SessionStatus::NeedsYou => brand::fox_orange(),
        SessionStatus::Working => brand::success(),
        SessionStatus::Ready => brand::ready(),
        SessionStatus::Idle => brand::idle(),
    }
}

// Main column: header, session tabs, terminal.
impl Shell {
    fn main(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(row) = self.selected_row() else {
            return div().flex_1().min_w_0().h_full().flex().flex_col().child(empty_state(
                "No code projects yet",
                "Give a project a repo/ folder (a git repository) and its worktrees show up here.",
                theme,
            ));
        };
        let (cwd, note) = self.cwd(row);
        let project = self.project_of(row).map(|project| project.name.clone()).unwrap_or_default();
        let title = match row.kind {
            WorktreeKind::Main => format!("{project} · {} · your shell", row.label),
            _ => format!("{project} · {}", row.label),
        };
        // What the agent said with its last status, such as Claude's permission prompt.
        let detail = self.active_view().and_then(|view| {
            let view = view.read(cx);
            (view.status() == SessionStatus::NeedsYou).then(|| view.status_detail().map(str::to_string)).flatten()
        });
        let note = note.map(str::to_string).or(detail);
        let header = div()
            .flex_none()
            .h(px(48.0))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .border_b_1()
            .border_color(theme.border)
            .child(icon(GIT_BRANCH).text_color(brand::fox_orange()))
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(display_path(&cwd)),
            )
            .when_some(note, |this, note| {
                this.child(
                    div().flex_none().max_w(px(280.0)).truncate().text_xs().text_color(brand::apricot()).child(note),
                )
            })
            .child(
                Button::new("ide", "IDE")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .trailing(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.foreground)),
            );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(self.tab_bar(theme, cx))
            .child(self.terminal(theme))
    }

    fn new_tab(&mut self, launch: Launch, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(cx);
        if let Some(path) = self.selected.clone() {
            let fox = self.selected_row().and_then(|row| row.fox.clone());
            self.open_tab(&path, launch, fox, cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    fn tab_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (views, active) = match self.active_set() {
            Some(set) => (set.tabs.clone(), set.active),
            None => (Vec::new(), 0),
        };
        let tabs: Vec<_> = views
            .iter()
            .enumerate()
            .map(|(ix, view)| {
                let selected = ix == active;
                let (title, status, launch, fox) = {
                    let view = view.read(cx);
                    (view.title(), view.status(), view.launch().clone(), view.fox().map(str::to_string))
                };
                let fox = matches!(launch, Launch::Agent(_)).then_some(fox).flatten();
                div()
                    .id(("session-tab", ix))
                    .flex_none()
                    .max_w(px(240.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_3()
                    .pr_2()
                    .border_r_1()
                    .border_color(theme.border)
                    .cursor_pointer()
                    .when(selected, |this| this.bg(theme.background).border_t_2().border_color(brand::fox_orange()))
                    .when(!selected, |this| {
                        this.text_color(theme.muted_foreground).hover(|style| style.bg(brand::panel_raised()))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(set) = this.active_set_mut() {
                            set.active = ix;
                        }
                        this.focus_active(window, cx);
                        cx.notify();
                    }))
                    .child(status_icon(status))
                    .child(agent_mark(&launch, theme))
                    .when_some(fox, |this, fox| {
                        this.child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if selected { theme.foreground } else { theme.muted_foreground })
                                .child(fox),
                        )
                    })
                    .child(div().min_w_0().truncate().text_xs().child(title))
                    .child(
                        div()
                            .id(("close-tab", ix))
                            .flex_none()
                            .size(px(18.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .hover(|style| style.bg(theme.accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(ix, window, cx);
                            }))
                            .child(icon(X).size(px(12.0)).text_color(theme.muted_foreground)),
                    )
            })
            .collect();
        div()
            .flex_none()
            .h(px(38.0))
            .flex()
            .items_center()
            .bg(brand::panel())
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_shrink(1.0).min_w_0().h_full().flex().overflow_hidden().children(tabs))
            .child(self.new_tab_button(theme, cx))
    }

    fn terminal(&self, theme: &Theme) -> AnyElement {
        match self.active_view() {
            Some(view) => div().flex_1().min_h_0().flex().child(view.clone()).into_any_element(),
            None => div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.background)
                .text_color(theme.muted_foreground)
                .child("No tabs. Open one with +.")
                .into_any_element(),
        }
    }
}

fn status_icon(status: SessionStatus) -> AnyElement {
    let color = status_color(status);
    let ring = || div().flex_none().size(px(10.0)).rounded_full().border_color(color);
    match status {
        SessionStatus::Ready => icon(CHECK).size(px(13.0)).text_color(color).into_any_element(),
        SessionStatus::Working => ring().border_2().into_any_element(),
        // A shell at its prompt, or an agent waiting for its first prompt.
        SessionStatus::Idle => ring().border_1().border_dashed().into_any_element(),
        SessionStatus::NeedsYou => div().flex_none().size(px(8.0)).rounded_full().bg(color).into_any_element(),
    }
}

/// The tab's mark: a terminal icon for shells, the agent's letter tile for agents.
fn agent_mark(launch: &Launch, theme: &Theme) -> Div {
    match launch {
        Launch::Shell => {
            div().flex_none().child(icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground))
        },
        Launch::Agent(agent) => menu::agent_mark(&agent.id, &agent.name, 16.0),
    }
}

fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if text.starts_with(&home) => format!("~{}", &text[home.len()..]),
        _ => text,
    }
}

// Right panel: Files, Agents, Source control, Checks.
impl Shell {
    fn right_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let tabs = RIGHT_TABS
            .iter()
            .enumerate()
            .map(|(ix, (glyph, label))| {
                let selected = ix == self.right_tab;
                Tooltip::new(("right-tab-tip", ix), *label).trigger(
                    Button::new(("right-tab", ix), "")
                        .variant(if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost })
                        .size(ButtonSize::Sm)
                        .icon_only()
                        .leading(icon(glyph).size(px(15.0)).text_color(if selected {
                            brand::fox_orange()
                        } else {
                            theme.muted_foreground
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.right_tab = ix;
                            cx.notify();
                        })),
                )
            })
            .collect::<Vec<_>>();
        let title = RIGHT_TABS[self.right_tab].1;
        let content = if self.right_tab == 0 {
            self.files(theme, cx).into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .p_6()
                .text_color(theme.muted_foreground)
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(title))
                .child(div().text_xs().child("Not built yet."))
                .into_any_element()
        };
        div()
            .flex_none()
            .w(px(RIGHT_PANEL))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .children(tabs)
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).pr_1().child(title)),
            )
            .child(content)
    }

    fn files(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else {
            return div().into_any_element();
        };
        let root = company.path.clone();
        let mut rows = Vec::new();
        self.tree_rows(&root, 0, theme, cx, &mut rows);
        let root_name = root.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        ScrollArea::new("files")
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .py_2()
                    .child(
                        div()
                            .px_3()
                            .pb_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(div().flex_1().truncate().child(root_name.to_uppercase())),
                    )
                    .children(rows),
            )
            .into_any_element()
    }

    /// Appends one row per entry of `dir`, and the rows of open folders under them. Folders are
    /// listed when drawn, so only open ones touch the disk.
    fn tree_rows(&self, dir: &Path, depth: usize, theme: &Theme, cx: &mut Context<Self>, rows: &mut Vec<AnyElement>) {
        for entry in loomfox_core::list_dir(dir) {
            let open = entry.is_dir && self.expanded.contains(&entry.path);
            let indent = px(12.0 + depth as f32 * 14.0);
            let path = entry.path.clone();
            let (chevron, glyph): (Option<&'static [u8]>, &'static [u8]) = if entry.is_dir {
                (Some(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT }), if open { FOLDER_OPEN } else { FOLDER })
            } else {
                (None, FILE)
            };
            let row = div()
                .id(SharedString::from(entry.path.display().to_string()))
                .flex()
                .items_center()
                .gap_1()
                .h(px(24.0))
                .pl(indent)
                .pr_3()
                .cursor_pointer()
                .when(self.revealed.as_ref() == Some(&entry.path), |this| this.bg(theme.accent))
                .hover(|style| style.bg(brand::panel_raised()))
                .child(match chevron {
                    Some(chevron) => icon(chevron).size(px(12.0)).text_color(theme.muted_foreground).into_any_element(),
                    None => div().w(px(12.0)).flex_none().into_any_element(),
                })
                .child(icon(glyph).size(px(14.0)).text_color(if entry.is_dir {
                    brand::apricot()
                } else {
                    theme.muted_foreground
                }))
                .child(
                    div().flex_1().min_w_0().truncate().ml_1().text_color(theme.foreground).child(entry.name.clone()),
                )
                .when(entry.is_dir, |this| {
                    this.on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded.remove(&path) {
                            this.expanded.insert(path.clone());
                        }
                        cx.notify();
                    }))
                });
            rows.push(row.into_any_element());
            // A code project's repo and worktrees can be huge; they open in the IDE, not here.
            let checkout = entry.name == "repo" || dir.file_name().is_some_and(|name| name == "worktrees");
            if open && !checkout {
                self.tree_rows(&entry.path, depth + 1, theme, cx, rows);
            }
        }
    }

    fn footer(&self, theme: &Theme, cx: &App) -> Div {
        let Some(company) = self.current_company() else {
            return div();
        };
        let needs: Vec<String> = company
            .rows
            .iter()
            .filter(|row| self.worktree_status(&row.path, cx) == SessionStatus::NeedsYou)
            .map(|row| match row.kind {
                WorktreeKind::Main => format!("{} · your shell", row.label),
                _ => row.label.clone(),
            })
            .collect();
        let needs = if needs.is_empty() { "nothing".to_string() } else { needs.join(", ") };
        let foxes = company.foxes.len();
        let meter = |id: &'static str, value: f32| div().w(px(44.0)).child(Progress::new(value).id(id));
        let label = |text: &str| div().flex_none().text_color(theme.muted_foreground).child(text.to_string());
        div()
            .flex_none()
            .h(px(FOOTER))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .text_xs()
            .bg(brand::panel())
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).child("Plans"))
            .child(label("Claude 23%"))
            .child(meter("meter-claude", 23.0))
            .child(label("Codex 2%"))
            .child(meter("meter-codex", 2.0))
            .child(div().h(px(14.0)).child(Separator::vertical()))
            .child(label("den-labs 13.1M / 40M this week"))
            .child(meter("meter-tokens", 32.75))
            .child(div().h(px(14.0)).child(Separator::vertical()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap_1()
                    .overflow_hidden()
                    .child(div().flex_none().text_color(theme.muted_foreground).child("Needs a look:"))
                    .child(div().min_w_0().truncate().text_color(brand::fox_orange()).child(needs)),
            )
            .child(
                Button::new("all-foxes", format!("All {foxes} fox{}", if foxes == 1 { "" } else { "es" }))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .trailing(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.foreground)),
            )
    }
}
